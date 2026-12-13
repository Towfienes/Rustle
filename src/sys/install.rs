// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Rustle installs itself on first run: it copies its exe to %LOCALAPPDATA%\Programs\Rustle,
//! adds a Start menu shortcut and an entry in Windows' "Installed apps" list (HKCU, no admin).
//! Removing it from that list runs `Rustle.exe --uninstall`, which shows the farewell window
//! (`ui::farewell`) and calls the clean-up functions below.
use crate::engine::install::{self as plan, EXE_NAME, RegValue, UNINSTALL_KEY};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn env(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn install_dir() -> PathBuf {
    env("LOCALAPPDATA").join(plan::INSTALL_SUBDIR)
}

pub fn installed_exe() -> PathBuf {
    install_dir().join(EXE_NAME)
}

fn start_menu_link() -> PathBuf {
    env("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\Rustle.lnk")
}

/// Shortcuts Rustle (or its first hand-made install) may have left, checked before removal.
fn known_links() -> Vec<PathBuf> {
    let desktop = env("USERPROFILE").join("Desktop");
    let programs = env("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs");
    vec![
        programs.join("Rustle.lnk"),
        programs.join("Lullaram.lnk"),
        desktop.join("Rustle.lnk"),
        desktop.join("Lullaram.lnk"),
    ]
}

/// A shortcut file that points at Rustle (its target path is stored as text inside).
fn link_points_at_rustle(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let utf16: Vec<u8> = "rustle.exe"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let lower: Vec<u8> = bytes.iter().map(|b| b.to_ascii_lowercase()).collect();
    let has = |needle: &[u8]| lower.windows(needle.len()).any(|w| w == needle);
    has(b"rustle.exe") || has(&utf16) || has(b"lullaram.exe")
}

pub fn running_exe() -> String {
    super::system::exe_path()
}

pub fn running_from_install_dir() -> bool {
    plan::same_path(&running_exe(), &installed_exe().display().to_string())
}

/// Delete the exes updates renamed aside, those nothing runs any more.
pub fn cleanup_old() {
    let Ok(entries) = std::fs::read_dir(install_dir()) else {
        return;
    };
    for e in entries.flatten() {
        if plan::is_old_exe(&e.file_name().to_string_lossy()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// First run from a download (or a newer download over an installed copy): put this exe in
/// the install folder and register it. Returns the installed exe to start instead, or None
/// to carry on from here (already installed, a cargo build, or the copy failed).
pub fn install_if_needed() -> Option<PathBuf> {
    let exe = running_exe();
    if exe.is_empty() || plan::is_dev_build(&exe) {
        return None;
    }
    let target = installed_exe();
    if running_from_install_dir() {
        register();
        return None;
    }
    let dir = install_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let fresh = dir.join("Rustle.new.exe");
    std::fs::copy(&exe, &fresh).ok()?;
    if target.exists() {
        // a running exe cannot be overwritten but it can be renamed; the usual spot may be
        // held by a window or watcher from an earlier version, so take the next free one
        let aside = (1..=9).find(|&n| {
            let old = dir.join(plan::old_exe_name(n));
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&target, &old).is_ok()
        });
        if aside.is_none() {
            let _ = std::fs::remove_file(&fresh);
            return None;
        }
    }
    if std::fs::rename(&fresh, &target).is_err() {
        return None;
    }
    register();
    create_start_menu_link(&target);
    Some(target)
}

/// Write (or refresh, after an update) the "Installed apps" entry for the installed exe.
pub fn register() {
    let exe = installed_exe();
    let dir = install_dir();
    let size_kb = std::fs::metadata(&exe).map_or(0, |m| (m.len() / 1024) as u32);
    let date = super::system::local_date().replace('-', "");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok((key, _)) = hkcu.create_subkey(UNINSTALL_KEY) else {
        return;
    };
    // keep the first install date
    let first: Option<String> = key.get_value("InstallDate").ok();
    let values = plan::uninstall_values(
        &exe.display().to_string(),
        &dir.display().to_string(),
        env!("CARGO_PKG_VERSION"),
        size_kb,
        first.as_deref().unwrap_or(&date),
    );
    for (name, value) in values {
        let _ = match value {
            RegValue::Str(s) => key.set_value(name, &s),
            RegValue::Dword(d) => key.set_value(name, &d),
        };
    }
}

fn create_start_menu_link(target: &Path) {
    let link = start_menu_link();
    if link.exists() {
        return;
    }
    let esc = |p: &Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); \
         $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; \
         $s.Description = 'Rests idle apps and readies your PC for games'; $s.Save()",
        esc(&link),
        esc(target),
        esc(target.parent().unwrap_or(target)),
    );
    let _ = super::system::powershell(&script);
}

/// Remove the "Installed apps" entry and every shortcut that points at Rustle.
/// Returns how many things were removed.
pub fn unregister() -> usize {
    let mut n = 0;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if hkcu.delete_subkey_all(UNINSTALL_KEY).is_ok() {
        n += 1;
    }
    for link in known_links() {
        if link_points_at_rustle(&link) && std::fs::remove_file(&link).is_ok() {
            n += 1;
        }
    }
    n
}

/// After this process exits, delete Rustle's exe from the install folder and the folder if
/// empty. Only when running from the install folder: a copy elsewhere is the user's file.
pub fn schedule_self_delete() -> bool {
    if !running_from_install_dir() {
        return false;
    }
    // the watcher is stopped by now: older exes updates put aside can go
    cleanup_old();
    let cmd = plan::self_delete_command(&install_dir().display().to_string());
    std::process::Command::new("cmd.exe")
        .raw_arg(format!("/d /c \"{cmd}\""))
        .current_dir(env("SystemRoot"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

/// Size of a folder in bytes (for "deleted 12 MB of data").
pub fn folder_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}
