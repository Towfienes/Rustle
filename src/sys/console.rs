// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Look at what a terminal has queued for its program, without taking it.
//!
//! Input sent to a frozen agent costs its console host too few CPU cycles to tell from an
//! idle blip, so the watcher asks the console itself: `Rustle.exe --peek-console <pid>`.
//! It runs as a separate process because attaching to a console ties the process to it: when
//! the terminal closes meanwhile, Windows ends whoever is attached. Only the helper may die.

use super::ffi::*;
use std::time::{Duration, Instant};

pub const PEEK_ARG: &str = "--peek-console";

/// Helper exit codes.
pub const KEY_WAITING: i32 = 1;
pub const NOTHING: i32 = 0;
pub const COULD_NOT_LOOK: i32 = 2;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the watcher waits for the helper before it gives up on it.
const HELPER_WAIT: Duration = Duration::from_secs(1);
const PEEK_MAX: usize = 128;

/// Is a key being pressed among the queued records? Focus, menu, mouse and window-size events
/// are the terminal's own business, not someone typing.
pub fn key_pending(records: &[INPUT_RECORD]) -> bool {
    records
        .iter()
        .any(|r| r.event_type == KEY_EVENT && r.key_down())
}

/// The helper: attach to `pid`'s console, peek at its input queue, never read it.
/// Returns the exit code to use.
pub fn peek(pid: u32) -> i32 {
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return COULD_NOT_LOOK;
        }
        let code = peek_attached();
        FreeConsole();
        code
    }
}

unsafe fn peek_attached() -> i32 {
    let name = wide("CONIN$");
    let h = Handle(unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        )
    });
    if !h.is_valid() {
        return COULD_NOT_LOOK;
    }
    let mut count = 0u32;
    if unsafe { GetNumberOfConsoleInputEvents(h.0, &mut count) } == 0 {
        return COULD_NOT_LOOK;
    }
    if count == 0 {
        return NOTHING;
    }
    let mut buf = [INPUT_RECORD::default(); PEEK_MAX];
    let mut read = 0u32;
    if unsafe { PeekConsoleInputW(h.0, buf.as_mut_ptr(), PEEK_MAX as u32, &mut read) } == 0 {
        return COULD_NOT_LOOK;
    }
    if key_pending(&buf[..(read as usize).min(PEEK_MAX)]) {
        KEY_WAITING
    } else {
        NOTHING
    }
}

/// Watcher side: run the helper on the agent's root process (it is attached to the console;
/// the console host is not). True when a key is waiting; a helper that fails, or takes more
/// than a second, counts as "could not look" and is killed.
pub fn key_waiting(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Ok(mut child) = std::process::Command::new(exe)
        .arg(PEEK_ARG)
        .arg(pid.to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    else {
        return false;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code() == Some(KEY_WAITING),
            Ok(None) if start.elapsed() < HELPER_WAIT => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(event_type: u16, down: u32) -> INPUT_RECORD {
        let mut r = INPUT_RECORD::default();
        r.event_type = event_type;
        r.data[0] = down;
        r
    }

    #[test]
    fn a_key_down_is_input() {
        assert!(key_pending(&[rec(KEY_EVENT, 1)]));
        assert!(key_pending(&[rec(0x0010, 1), rec(KEY_EVENT, 1)]));
    }

    #[test]
    fn a_key_release_alone_is_not() {
        assert!(!key_pending(&[rec(KEY_EVENT, 0)]));
    }

    #[test]
    fn focus_menu_mouse_and_size_never_count() {
        for ev in [0x0010, 0x0008, 0x0002, 0x0004] {
            assert!(!key_pending(&[rec(ev, 1)]), "event {ev:#x}");
        }
        assert!(!key_pending(&[]));
    }
}
