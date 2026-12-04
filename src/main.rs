//! Rustle: a gaming mode for Windows that rests idle apps instead of killing your work.
//!
//! One executable, three roles:
//!   Rustle.exe            the window (opened on demand)
//!   Rustle.exe --watch    gaming mode: tray icon + watcher, a few MB
//!   Rustle.exe --restore  end gaming mode from a script or shortcut
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod art;
mod config;
mod debloat;
mod engine;
mod sys;
mod ui;
mod watcher;

use config::{Config, data_dir};
use sys::ffi::{FindWindowW, MB_ICONWARNING, SW_RESTORE, SetForegroundWindow, ShowWindow, wide};
use sys::system;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Window,
    Watch,
    Restore,
}

impl Mode {
    fn from_args(args: &[String]) -> Mode {
        if args.iter().any(|a| a == "--watch") {
            Mode::Watch
        } else if args.iter().any(|a| a == "--restore") {
            Mode::Restore
        } else {
            Mode::Window
        }
    }

    fn arg(self) -> &'static str {
        match self {
            Mode::Window => "",
            Mode::Watch => "--watch",
            Mode::Restore => "--restore",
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = if args.iter().any(|a| a == "--from-task") {
        take_launch_mode()
    } else {
        Mode::from_args(&args)
    };

    // Development: look at the UI without elevating (system changes will fail). It may run
    // next to an installed, open Rustle, so it does not hand over to that window.
    let no_elevate = std::env::var_os("RUSTLE_NO_ELEVATE").is_some();

    if mode == Mode::Window && !no_elevate && focus_existing_window() {
        return;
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
            system::message_box(
                "Rustle needs administrator rights to manage other apps' memory and priority.\n\
                 Start it again and choose Yes on the Windows prompt.",
                "Rustle",
                MB_ICONWARNING,
            );
        }
        return;
    }

    if system::is_admin()
        && mode != Mode::Restore
        && Config::load().skip_uac
        && !system::task_matches_exe()
    {
        // First elevated run, or the exe moved: (re)register the task so later launches skip UAC.
        std::thread::spawn(system::install_task);
    }

    match mode {
        Mode::Window => ui::run(),
        Mode::Watch => watcher::run(),
        Mode::Restore => {
            if !watcher::signal_stop() {
                engine::session::restore_orphaned();
            }
        }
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
    }
}
