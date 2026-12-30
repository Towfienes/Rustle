// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Rustle's background process: tray icon, a tick every few seconds, game mode on and off,
//! and two named events from the window (stop, and "a command is waiting").
use crate::config::Config;
use crate::engine::command::{self, Command};
use crate::engine::games::Mode;
use crate::engine::session::{Notice, Session};
use crate::engine::update::{Release, UpdateState};
use crate::sys::ffi::*;
use crate::sys::tray::{MenuModel, Tray, TrayEvent};
use crate::sys::{events, system};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const STOP_EVENT: &str = r"Local\Rustle.Stop";
const MUTEX: &str = r"Local\Rustle.Watcher";

/// Ask a running watcher to restore and exit. False if none is running.
pub fn signal_stop() -> bool {
    events::signal(STOP_EVENT)
}

pub fn is_running() -> bool {
    unsafe {
        let h = Handle(OpenEventW(EVENT_MODIFY_STATE, 0, wide(STOP_EVENT).as_ptr()));
        h.is_valid()
    }
}

/// Clicks on the tray icon this soon after the last one start nothing new: the window
/// from that click is still starting and shows on its own.
const OPEN_AGAIN_AFTER: Duration = Duration::from_millis(1500);

fn open_window(last: &mut Option<Instant>) {
    if last.is_some_and(|t| t.elapsed() < OPEN_AGAIN_AFTER) {
        return;
    }
    *last = Some(Instant::now());
    let _ = std::process::Command::new(system::exe_path()).spawn();
}

fn tell(tray: &Option<Tray>, notice: &Notice) {
    let Some(t) = tray else { return };
    match notice {
        Notice::GameOn(name) => t.balloon(
            &format!("Game mode: {name}"),
            "Your game gets the room. Other apps rest until you're done.",
        ),
        Notice::GameOff(summary) => t.balloon("Game mode off", summary),
        Notice::Weekly(text) => t.balloon("Your week with Rustle", text),
    }
}

/// Once a day, ask GitHub for a newer Rustle on a thread of its own (it can take 20 s), and
/// take its answer when it comes. With the check off in Settings, a day passes quietly.
fn check_for_update(upd: &mut UpdateState, checking: &mut Option<mpsc::Receiver<Option<Release>>>) {
    let now = crate::engine::status::unix_now();
    if checking.is_none() && upd.check_due(now) {
        if Config::load().check_updates {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::sys::update::fetch_latest());
            });
            *checking = Some(rx);
        } else {
            upd.last_check = now;
            upd.last_ok = true;
        }
    }
    if let Some(rx) = checking
        && let Ok(found) = rx.try_recv()
    {
        upd.last_check = now;
        upd.last_ok = found.is_some();
        if found.is_some() {
            upd.latest = found;
        }
        crate::sys::update::save_state(upd);
        *checking = None;
    }
}

pub fn run() {
    // One watcher at a time.
    let _mutex = unsafe {
        let m = Handle(CreateMutexW(std::ptr::null(), 1, wide(MUTEX).as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        m
    };
    let stop = events::create(STOP_EVENT);
    let cmd_event = events::create(command::EVENT);
    let handles = [stop.0, cmd_event.0];

    let cfg = Config::load();
    let tick = Duration::from_secs(cfg.tick_secs.max(2));
    let mut tray = Tray::new("Rustle");
    let mut session = Session::start(cfg);
    // commands sent while no watcher ran are stale
    let _ = command::take();

    let ours = env!("CARGO_PKG_VERSION");
    let mut upd = crate::sys::update::load_state();
    let mut checking = None;

    let mut next = Instant::now();
    let mut next_console = next;
    let mut opened_at = None;
    let mut why = "the stop signal (Rustle --restore)";
    'outer: loop {
        // Tray messages must not consume the four half-second polls after a peek.
        let deadline = if session.has_sleepers() {
            next.min(next_console)
        } else {
            next
        };
        let wait = deadline.saturating_duration_since(Instant::now());
        let wait = wait.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { MsgWaitForMultipleObjects(2, handles.as_ptr(), 0, wait, QS_ALLINPUT) };
        if r == WAIT_OBJECT_0 {
            break;
        }
        let mut notices = Vec::new();
        if r == WAIT_OBJECT_0 + 1 {
            for c in command::take() {
                notices.extend(session.handle(c));
            }
            // show the result right away
            next = Instant::now();
        }
        if let Some(t) = &tray {
            for e in t.pump() {
                match e {
                    TrayEvent::Open | TrayEvent::BalloonClicked => open_window(&mut opened_at),
                    TrayEvent::Restore => {
                        // Quit means all of Rustle: the window goes too
                        system::close_rustle_window();
                        why = "Quit in the tray menu";
                        break 'outer;
                    }
                    TrayEvent::Wake(label) => {
                        notices.extend(session.handle(Command::Wake(label)));
                        next = Instant::now();
                    }
                    TrayEvent::OptimizeRam => {
                        notices.extend(session.handle(Command::OptimizeRam));
                        next = Instant::now();
                    }
                    TrayEvent::Update => {
                        crate::sys::update::start();
                    }
                    TrayEvent::ToggleGame => {
                        let to = match session.mode() {
                            Mode::Game => Mode::Everyday,
                            Mode::Everyday => Mode::Game,
                        };
                        notices.extend(session.handle(Command::SetMode(to)));
                        next = Instant::now();
                    }
                }
            }
        }
        if session.has_sleepers() && Instant::now() >= next_console {
            if session.poll_consoles() {
                next = Instant::now();
            }
            next_console = Instant::now() + Duration::from_millis(500);
        }
        if Instant::now() >= next {
            next = Instant::now() + tick;
            notices.extend(session.tick());
            check_for_update(&mut upd, &mut checking);
            let gaming = session.mode() == Mode::Game;
            // marked as told only when there is a tray to show it in
            if let Some(t) = &tray
                && let Some((title, text)) = upd.toast(ours, gaming)
            {
                crate::sys::update::save_state(&upd);
                t.balloon(&title, &text);
            }
            let update = upd.available(ours).map(|r| r.version.clone());
            if let Some(t) = &mut tray {
                let mut view = session.tray_view();
                t.set_look(
                    match session.mode() {
                        Mode::Game => crate::art::Look::Game,
                        _ if view.resting > 0 => crate::art::Look::Resting,
                        _ => crate::art::Look::Awake,
                    },
                    update.is_some(),
                );
                view.update = update.clone();
                t.set_tip(&crate::engine::status::tray_tip(&view));
                t.set_menu(MenuModel {
                    resting: session.resting_for_menu(),
                    update,
                });
            }
        }
        for n in &notices {
            tell(&tray, n);
        }
    }
    drop(tray.take());
    session.restore();
    log_exit(why);
}

/// One line per exit, so an unexpected stop can be traced later.
fn log_exit(why: &str) {
    use std::io::Write;
    let path = crate::config::data_dir().join("watcher-exit.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{} stopped by {why}", crate::engine::status::unix_now());
    }
}
