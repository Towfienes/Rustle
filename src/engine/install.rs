// SPDX-License-Identifier: LicenseRef-Rustle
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

/// Where an update puts the running exe aside: Rustle.old.exe, or Rustle.old-2.exe and on
/// when an older one is still held by a process from an earlier version.
pub fn old_exe_name(n: u32) -> String {
    if n <= 1 {
        OLD_EXE_NAME.to_string()
    } else {
        format!("Rustle.old-{n}.exe")
    }
}

/// An exe an update put aside (any of `old_exe_name`), which may be deleted once unused.
pub fn is_old_exe(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "rustle.old.exe"
        || n.strip_prefix("rustle.old-")
            .and_then(|r| r.strip_suffix(".exe"))
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}
/// Key under HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Rustle";
pub const UNINSTALL_ARG: &str = "--uninstall";
/// Download, check and install the version update.json offers (`sys::update::run`).
pub const UPDATE_ARG: &str = "--update";
/// The original project, shown in Settings > About and the Installed apps entry.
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

/// "Over 23 days Rustle rested apps 1,204 times and held back up to 2.1 GB from them at
/// once." From the measured
/// history only; None when there is nothing worth saying.
pub fn farewell_line(h: &History) -> Option<String> {
    let days = h.days.len();
    let rests: u64 = h.days.iter().map(|d| d.rests as u64).sum();
    // the most held back at one moment, never a sum (a sum grew past the PC's RAM)
    let peak_mb = h.days.iter().map(|d| d.peak_held_mb).fold(0.0, f64::max);
    if days == 0 || rests == 0 {
        return None;
    }
    let span = if days == 1 {
        "Today".to_string()
    } else {
        format!("Over {days} days")
    };
    let times = if rests == 1 {
        "once".to_string()
    } else {
        format!("{} times", thousands(rests))
    };
    let mut line = format!("{span} Rustle rested apps {times}");
    if peak_mb >= 100.0 {
        let peak = if peak_mb >= 1024.0 {
            format!("{:.1} GB", peak_mb / 1024.0)
        } else {
            format!("{peak_mb:.0} MB")
        };
        line.push_str(&format!(" and held back up to {peak} from them at once"));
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
    fn put_aside_exes_are_numbered_when_the_first_is_held() {
        assert_eq!(old_exe_name(1), "Rustle.old.exe");
        assert_eq!(old_exe_name(2), "Rustle.old-2.exe");
        for n in 1..5 {
            assert!(is_old_exe(&old_exe_name(n)));
        }
        assert!(is_old_exe("RUSTLE.OLD-12.EXE"));
        for keep in [
            "Rustle.exe",
            "Rustle.new.exe",
            "Rustle.old-.exe",
            "Rustle.old-x.exe",
            "notes.txt",
        ] {
            assert!(!is_old_exe(keep), "{keep}");
        }
    }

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

    fn day(peak_held_mb: f64, rests: u32) -> Day {
        Day {
            date: "2026-12-01".into(),
            peak_held_mb,
            rests,
            ..Default::default()
        }
    }

    #[test]
    fn goodbye_line_uses_measured_history() {
        let mut h = History::default();
        assert_eq!(farewell_line(&h), None, "nothing to say yet");
        h.days = vec![day(900.0, 700); 23];
        h.days[3].peak_held_mb = 2150.0;
        assert_eq!(
            farewell_line(&h).as_deref(),
            Some(
                "Over 23 days Rustle rested apps 16,100 times and held back up to 2.1 GB from them at once."
            ),
            "the highest day, not 23 days added up"
        );
        h.days = vec![day(512.0, 1)];
        assert_eq!(
            farewell_line(&h).as_deref(),
            Some("Today Rustle rested apps once and held back up to 512 MB from them at once.")
        );
        h.days = vec![day(10.0, 2)];
        assert_eq!(
            farewell_line(&h).as_deref(),
            Some("Today Rustle rested apps 2 times."),
            "too little held back to mention"
        );
        h.days = vec![day(4000.0, 0)];
        assert_eq!(farewell_line(&h), None, "nothing rested");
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
