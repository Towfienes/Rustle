//! Gaming mode's background process: tray icon, a tick every few seconds,
//! and a named event the window uses to end the session.
use crate::config::Config;
use crate::engine::session::{self, Session};
use crate::sys::ffi::*;
use crate::sys::system;
use crate::sys::tray::{Tray, TrayEvent};
use std::time::{Duration, Instant};

pub const STOP_EVENT: &str = "Local\\Lullaram.Stop";
const MUTEX: &str = "Local\\Lullaram.Watcher";

/// Ask a running watcher to restore and exit. False if none is running.
pub fn signal_stop() -> bool {
    unsafe {
        let h = Handle(OpenEventW(EVENT_MODIFY_STATE, 0, wide(STOP_EVENT).as_ptr()));
        h.is_valid() && SetEvent(h.0) != 0
    }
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

pub fn run() {
    // One watcher at a time.
    let _mutex = unsafe {
        let m = Handle(CreateMutexW(std::ptr::null(), 1, wide(MUTEX).as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        m
    };
    let stop = Handle(unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(STOP_EVENT).as_ptr()) });

    let cfg = Config::load();
    let tick = Duration::from_secs(cfg.tick_secs.max(2));
    let mut tray = Tray::new("Lullaram: gaming mode");
    let mut session = Session::start(cfg);
    if let Some(t) = &tray {
        t.balloon(
            "Gaming mode is on",
            "Busy apps keep working. Idle ones rest until you need them.",
        );
    }

    // Only the "game closed" balloon ends the session when clicked.
    let mut restore_balloon = false;
    let mut next = Instant::now();
    'outer: loop {
        let wait = next.saturating_duration_since(Instant::now()).as_millis() as u32;
        let r = unsafe { MsgWaitForMultipleObjects(1, &stop.0, 0, wait, QS_ALLINPUT) };
        if r == WAIT_OBJECT_0 {
            break;
        }
        if let Some(t) = &tray {
            for e in t.pump() {
                match e {
                    TrayEvent::Open => open_window(),
                    TrayEvent::Restore => break 'outer,
                    TrayEvent::BalloonClicked if restore_balloon => break 'outer,
                    TrayEvent::BalloonClicked => open_window(),
                    TrayEvent::Max => {
                        let ok = system::message_box(
                            "MAX boost closes every app on the MAX list, including Claude, Codex and Orca.\n\
                             Unsaved agent work will be lost.\n\nContinue?",
                            "Lullaram MAX boost",
                            MB_YESNO | MB_ICONWARNING,
                        );
                        if ok == IDYES {
                            let msg = session::max_boost(&session.cfg);
                            t.balloon("MAX boost done", &msg);
                            restore_balloon = false;
                        }
                    }
                }
            }
        }
        if Instant::now() >= next {
            next = Instant::now() + tick;
            let ask_restore = session.tick();
            if let Some(t) = &mut tray {
                let (w, r, tr) = session.phase_counts();
                t.set_tip(&format!(
                    "Lullaram: gaming mode\n{w} working, {} resting",
                    r + tr
                ));
                if ask_restore {
                    t.balloon(
                        "Your game is closed",
                        "Click here to end gaming mode and restore everything.",
                    );
                    restore_balloon = true;
                }
            }
        }
    }
    drop(tray.take());
    session.restore();
}
