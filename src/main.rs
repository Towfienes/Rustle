// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Rustle: a gaming mode for Windows that rests idle apps instead of killing your work.
//!
//! One executable, four roles:
//!   Rustle.exe            the window (opened on demand)
//!   Rustle.exe --watch    gaming mode: tray icon + watcher, a few MB
//!   Rustle.exe --restore  end gaming mode from a script or shortcut
//!   Rustle.exe --uninstall  the farewell window (Windows' "Installed apps" runs this)
//!   Rustle.exe --agent-event  run by a Claude Code hook: tells the watcher what the agent does
//!   Rustle.exe --peek-console <pid>  run by the watcher: is a key waiting in that terminal?
//!   Rustle.exe --update     download, check and install the newer version GitHub offers
//!
//! Run from anywhere else (a download), it first installs itself to
//! %LOCALAPPDATA%\Programs\Rustle and lists itself in "Installed apps".
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod art;
mod config;
mod debloat;
mod engine;
mod sys;
mod ui;
mod watcher;

use config::{Config, data_dir};
use sys::ffi::{
    CloseHandle, CreateMutexW, ERROR_ALREADY_EXISTS, FindWindowW, GetLastError, MB_ICONWARNING,
    SW_RESTORE, SetForegroundWindow, ShowWindow, wide,
};
use sys::system;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Window,
    Watch,
    Restore,
    Uninstall,
}

impl Mode {
    fn from_args(args: &[String]) -> Mode {
        if args.iter().any(|a| a == "--watch") {
            Mode::Watch
        } else if args.iter().any(|a| a == "--restore") {
            Mode::Restore
        } else if args.iter().any(|a| a == engine::install::UNINSTALL_ARG) {
            Mode::Uninstall
        } else {
            Mode::Window
        }
    }

    fn arg(self) -> &'static str {
        match self {
            Mode::Window => "",
            Mode::Watch => "--watch",
            Mode::Restore => "--restore",
            Mode::Uninstall => engine::install::UNINSTALL_ARG,
        }
    }
}

/// The scheduled task always starts the exe with `--from-task`; the mode it should
/// run in is handed over through this file.
fn launch_file() -> std::path::PathBuf {
    data_dir().join("launch.txt")
}

fn take_launch_mode() -> Mode {
    let text = std::fs::read_to_string(launch_file()).unwrap_or_default();
    let _ = std::fs::remove_file(launch_file());
    Mode::from_args(&[text.trim().to_string()])
}

/// Bring an already-open window to the front instead of opening a second one.
fn focus_existing_window() -> bool {
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide(ui::WINDOW_TITLE).as_ptr());
        if hwnd == 0 {
            return false;
        }
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        true
    }
}

/// Take the one-window lock for the life of this process. The window needs a second or
/// two to show, and clicking Open again in that time used to start one more window per
/// click, since none of them could see the others yet. A window that finds the lock taken
/// waits for the other one to show, brings it to the front and returns false.
fn claim_window(dev: bool) -> bool {
    let name = if dev {
        r"Local\Rustle.Window.Dev"
    } else {
        r"Local\Rustle.Window"
    };
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr());
        // A lock made by an elevated window answers a plain one with "access denied".
        if h != 0 && GetLastError() != ERROR_ALREADY_EXISTS {
            return true; // kept open on purpose: Windows lets go when the process ends
        }
        if h != 0 {
            CloseHandle(h);
        }
    }
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(3) {
        if focus_existing_window() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // first, before any role: a launch that never shows a window must not leave the pointer spinning
    sys::system::end_launch_cursor();
    // Started by a Claude Code hook: hand the event to the watcher and leave at once. Never
    // installs, elevates or opens anything.
    if args.iter().any(|a| a == engine::hooks::HOOK_ARG) {
        sys::claude::run_agent_event();
        return;
    }
    // Started by the watcher to look at a sleeping agent's terminal: attach, peek, report in
    // the exit code. Nothing else may run first (it must stay quick and quiet).
    if let Some(i) = args.iter().position(|a| a == sys::console::PEEK_ARG) {
        let pid = args.get(i + 1).and_then(|p| p.parse().ok());
        std::process::exit(pid.map_or(sys::console::COULD_NOT_LOOK, sys::console::peek));
    }
    // started by the watcher or the window, so already elevated; never through the task
    if args.iter().any(|a| a == engine::install::UPDATE_ARG) {
        sys::update::run();
        return;
    }
    let mode = if args.iter().any(|a| a == "--from-task") {
        take_launch_mode()
    } else {
        Mode::from_args(&args)
    };

    // Development: look at the UI without elevating (system changes will fail). It may run
    // next to an installed, open Rustle, so it does not hand over to that window.
    let no_elevate = std::env::var_os("RUSTLE_NO_ELEVATE").is_some();

    if mode == Mode::Window && !no_elevate {
        sys::install::cleanup_old();
        // First run from a download: install, then carry on from the installed copy.
        if let Some(installed) = sys::install::install_if_needed()
            && std::process::Command::new(&installed).spawn().is_ok()
        {
            return;
        }
        if focus_existing_window() {
            return;
        }
    }

    if !system::is_admin() && !no_elevate {
        // Elevated path without UAC: hand the mode to the scheduled task.
        if Config::load().skip_uac && system::task_matches_exe() {
            let _ = std::fs::write(launch_file(), mode.arg());
            if system::run_task() {
                return;
            }
        }
        if !system::relaunch_elevated(mode.arg()) {
            let text = if mode == Mode::Uninstall {
                "Removing Rustle needs administrator rights to put back what it changed.\n\
                 Try again and choose Yes on the Windows prompt."
            } else {
                "Rustle needs administrator rights to manage other apps' memory and priority.\n\
                 Start it again and choose Yes on the Windows prompt."
            };
            system::message_box(text, "Rustle", MB_ICONWARNING);
        }
        return;
    }

    if system::is_admin()
        && matches!(mode, Mode::Window | Mode::Watch)
        && Config::load().skip_uac
        && !system::task_matches_exe()
    {
        // First elevated run, or the exe moved: (re)register the task so later launches skip UAC.
        std::thread::spawn(system::install_task);
    }

    match mode {
        Mode::Window => {
            if claim_window(no_elevate) {
                ui::run();
            }
        }
        Mode::Watch => watcher::run(),
        Mode::Restore => {
            if !watcher::signal_stop() {
                engine::session::restore_orphaned();
            }
        }
        Mode::Uninstall => ui::farewell::run(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modes() {
        assert_eq!(Mode::from_args(&[]), Mode::Window);
        assert_eq!(Mode::from_args(&["--watch".into()]), Mode::Watch);
        assert_eq!(Mode::from_args(&["--restore".into()]), Mode::Restore);
        assert_eq!(Mode::from_args(&[Mode::Watch.arg().into()]), Mode::Watch);
        assert_eq!(
            Mode::from_args(&[Mode::Uninstall.arg().into()]),
            Mode::Uninstall,
            "the Installed apps entry and the task hand-over must agree"
        );
    }
}
