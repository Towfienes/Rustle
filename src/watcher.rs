//! Rustle's background process: tray icon, a tick every few seconds, game mode on and off,
//! and two named events from the window (stop, and "a command is waiting").
use crate::config::Config;
use crate::engine::command::{self, Command};
use crate::engine::games::Mode;
use crate::engine::session::{self, Notice, Session};
use crate::sys::ffi::*;
use crate::sys::tray::{Tray, TrayEvent};
use crate::sys::{events, system};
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

fn open_window() {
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

    let mut next = Instant::now();
    let mut why = "the stop signal (Rustle --restore)";
    'outer: loop {
        let mut wait = next.saturating_duration_since(Instant::now());
        if session.has_sleepers() {
            // asleep agents wake the moment their terminal gets input
            wait = wait.min(Duration::from_millis(500));
        }
        let wait = wait.as_millis() as u32;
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
                    TrayEvent::Open | TrayEvent::BalloonClicked => open_window(),
                    TrayEvent::Restore => {
                        why = "Quit in the tray menu";
                        break 'outer;
                    }
                    TrayEvent::ToggleGame => {
                        let to = match session.mode() {
                            Mode::Game => Mode::Everyday,
                            Mode::Everyday => Mode::Game,
                        };
                        notices.extend(session.handle(Command::SetMode(to)));
                        next = Instant::now();
                    }
                    TrayEvent::Max => {
                        let ok = system::message_box(
                            "MAX boost closes every app on the MAX list, including Claude, Codex and Orca.\n\
                             Unsaved agent work will be lost.\n\nContinue?",
                            "Rustle MAX boost",
                            MB_YESNO | MB_ICONWARNING,
                        );
                        if ok == IDYES {
                            let msg = session::max_boost(&session.cfg);
                            t.balloon("MAX boost done", &msg);
                        }
                    }
                }
            }
        }
        if session.has_sleepers() && session.poll_consoles() {
            next = Instant::now();
        }
        if Instant::now() >= next {
            next = Instant::now() + tick;
            notices.extend(session.tick());
            if let Some(t) = &mut tray {
                let (w, r, tr) = session.phase_counts();
                let mode = match session.mode() {
                    Mode::Game => "Game mode",
                    Mode::Everyday => "Everyday",
                };
                t.set_game(session.mode() == Mode::Game);
                t.set_tip(&format!("Rustle: {mode}\n{w} working, {} resting", r + tr));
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
