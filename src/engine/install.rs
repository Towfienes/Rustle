// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Installing and removing Rustle, the parts that are only decisions: where it lives, what
//! Windows' "Installed apps" list is told about it, the goodbye line, and the command that
//! deletes the exe once the farewell window has closed. No Win32 here.
use super::history::History;

/// Folder under %LOCALAPPDATA% where Rustle installs itself (per user, no admin needed).
pub const INSTALL_SUBDIR: &str = r"Programs\Rustle";
pub const EXE_NAME: &str = "Rustle.exe";
/// The previous exe, renamed aside while it was still running during an update.
pub const OLD_EXE_NAME: &str = "Rustle.old.exe";
/// Key under HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Rustle";
pub const UNINSTALL_ARG: &str = "--uninstall";
/// The original project. GPL section 7(b) terms (NOTICE) require keeping this credit.
pub const REPO_URL: &str = "https://github.com/Towfienes/Rustle";
pub const LICENSE_URL: &str = "https://github.com/Towfienes/Rustle/blob/main/LICENSE";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Str(String),
    Dword(u32),
}

/// A build straight out of cargo (`...\target\debug\` or `...\target\release\`) never
/// installs itself or registers anything: it is someone working on Rustle.
pub fn is_dev_build(exe: &str) -> bool {
    let p = exe.replace('/', "\\").to_ascii_lowercase();
    p.contains(r"\target\debug\") || p.contains(r"\target\release\")
}

/// Same file, ignoring case and slash style (Windows paths).
pub fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// What the "Installed apps" entry says. `date` is YYYYMMDD.
pub fn uninstall_values(
    exe: &str,
    dir: &str,
    version: &str,
    size_kb: u32,
    date: &str,
) -> Vec<(&'static str, RegValue)> {
    use RegValue::*;
    vec![
        ("DisplayName", Str("Rustle".into())),
        ("DisplayVersion", Str(version.into())),
        ("Publisher", Str("Lamng".into())),
        ("DisplayIcon", Str(format!("\"{exe}\",0"))),
        ("InstallLocation", Str(dir.into())),
        ("UninstallString", Str(format!("\"{exe}\" {UNINSTALL_ARG}"))),
        ("InstallDate", Str(date.into())),
        ("URLInfoAbout", Str(REPO_URL.into())),
        ("EstimatedSize", Dword(size_kb)),
        ("NoModify", Dword(1)),
        ("NoRepair", Dword(1)),
    ]
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "Over 23 days Rustle handed back 41 GB and rested apps 1,204 times." From the measured
/// history only; None when there is nothing worth saying.
pub fn farewell_line(h: &History) -> Option<String> {
    let days = h.days.len();
    let freed_mb: f64 = h.days.iter().map(|d| d.freed_mb).sum();
    let rests: u64 = h.days.iter().map(|d| d.rests as u64).sum();
    if days == 0 || (freed_mb < 100.0 && rests == 0) {
        return None;
    }
    let span = if days == 1 {
        "Today".to_string()
    } else {
        format!("Over {days} days")
    };
    let freed = if freed_mb >= 1024.0 {
        format!("{:.0} GB", freed_mb / 1024.0)
    } else {
        format!("{:.0} MB", freed_mb)
    };
    let mut line = format!("{span} Rustle handed back {freed}");
    if rests > 0 {
        let times = if rests == 1 {
            "once".to_string()
        } else {
            format!("{} times", thousands(rests))
        };
        line.push_str(&format!(" and rested apps {times}"));
    }
    line.push('.');
    Some(line)
}

/// The command line (for `cmd.exe /c`, passed raw) that waits for this process to exit,
/// deletes Rustle's own files from its folder and removes the folder if that left it empty.
/// Only these two files: anything else someone put there stays.
pub fn self_delete_command(dir: &str) -> String {
    let dir = dir.trim_end_matches('\\');
    let wait = "ping -n 3 127.0.0.1 >nul";
    let del = format!("del /f /q \"{dir}\\{EXE_NAME}\" \"{dir}\\{OLD_EXE_NAME}\" 2>nul");
    // twice: the first try can land while the window is still closing
    format!("{wait} & {del} & {wait} & {del} & rmdir \"{dir}\" 2>nul")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::Day;

    #[test]
    fn cargo_builds_are_dev_builds() {
        assert!(is_dev_build(
            r"C:\Users\a\Projects\Rustle\target\release\Rustle.exe"
        ));
        assert!(is_dev_build("C:/x/TARGET/Debug/rustle.exe"));
        assert!(!is_dev_build(r"C:\Users\a\Downloads\Rustle.exe"));
        assert!(!is_dev_build(
            r"C:\Users\a\AppData\Local\Programs\Rustle\Rustle.exe"
        ));
        assert!(
            !is_dev_build(r"C:\games\target\Rustle.exe"),
            "a folder called target is not cargo"
        );
    }

    #[test]
    fn paths_compare_like_windows() {
        assert!(same_path(r"C:\Users\A\Rustle.exe", "c:/users/a/rustle.exe"));
        assert!(same_path(r"C:\x\", r"C:\x"));
        assert!(!same_path(r"C:\x\Rustle.exe", r"C:\y\Rustle.exe"));
    }

    #[test]
    fn uninstall_entry_runs_this_exe_with_the_uninstall_flag() {
        let v = uninstall_values(r"C:\P\Rustle.exe", r"C:\P", "0.5.0", 9000, "20261205");
        let get = |k: &str| v.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(
            get("UninstallString"),
            Some(RegValue::Str(r#""C:\P\Rustle.exe" --uninstall"#.into()))
        );
        assert_eq!(get("DisplayVersion"), Some(RegValue::Str("0.5.0".into())));
        assert_eq!(get("EstimatedSize"), Some(RegValue::Dword(9000)));
        assert_eq!(get("Publisher"), Some(RegValue::Str("Lamng".into())));
    }

    fn day(freed_mb: f64, rests: u32) -> Day {
        Day {
            date: "2026-12-01".into(),
            freed_mb,
            rests,
            ..Default::default()
        }
    }

    #[test]
    fn goodbye_line_uses_measured_history() {
        let mut h = History::default();
        assert_eq!(farewell_line(&h), None, "nothing to say yet");
        h.days = vec![day(30_000.0, 700); 23];
        h.days[0].freed_mb = 0.0;
        let line = farewell_line(&h).unwrap();
        assert!(
            line.starts_with("Over 23 days Rustle handed back"),
            "{line}"
        );
        assert!(line.contains("rested apps 16,100 times"), "{line}");
        h.days = vec![day(512.0, 0)];
        assert_eq!(
            farewell_line(&h).as_deref(),
            Some("Today Rustle handed back 512 MB.")
        );
        h.days = vec![day(10.0, 0)];
        assert_eq!(farewell_line(&h), None, "too small to mention");
    }

    #[test]
    fn self_delete_only_touches_rustles_files() {
        let c = self_delete_command(r"C:\Users\a\AppData\Local\Programs\Rustle\");
        assert!(c.contains(r#"del /f /q "C:\Users\a\AppData\Local\Programs\Rustle\Rustle.exe""#));
        assert!(c.contains(r#""C:\Users\a\AppData\Local\Programs\Rustle\Rustle.old.exe""#));
        assert!(c.contains(r#"rmdir "C:\Users\a\AppData\Local\Programs\Rustle""#));
        assert!(!c.contains("/s"), "never a recursive delete");
        assert!(!c.contains('*'), "no wildcards");
    }
}
