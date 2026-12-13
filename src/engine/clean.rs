// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! What Clean may delete, decided without touching the disk. Every path is checked here
//! again right before anything is removed; the tests below are the hard rules.
//!
//! Three tiers: Safe (rebuilt by Windows and apps, one click), Review (yours to tick, nothing
//! ticked for you) and Never (refused here, whatever asks).

use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Safe,
    Review,
}

/// Folders on this PC that matter to the rules. Filled from the environment by `sys::clean`;
/// tests build their own.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// C:\Windows
    pub windows: PathBuf,
    /// Program Files, Program Files (x86), ProgramData
    pub system: Vec<PathBuf>,
    /// C:\Users\you
    pub profile: PathBuf,
    /// Folders installed apps registered as their own. Only Disk fills this in.
    pub apps: Vec<PathBuf>,
    /// Letters (lowercase) of USB sticks and memory cards: no Windows or apps live there.
    pub sticks: Vec<char>,
}

/// Folders at the top of any other built-in or external drive that belong to a Windows there:
/// a second installation, or programs the user moved off C:.
const WINDOWS_TOPS: [&str; 6] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "recovery",
];

fn norm(p: &Path) -> Option<String> {
    // a path that climbs (..) or is relative could point anywhere: refuse it
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let s = p.to_string_lossy().replace('/', "\\");
    let s = s.trim_start_matches(r"\\?\").trim_end_matches('\\');
    Some(s.to_lowercase())
}

/// `inner` is `outer` or below it.
fn under(inner: &str, outer: &str) -> bool {
    inner == outer
        || (inner.starts_with(outer) && inner.as_bytes().get(outer.len()) == Some(&b'\\'))
}

/// Places Clean never deletes, nor anything that would take them with it. Below some of them
/// a few known cache folders are allowed (see `ALLOWED_UNDER_SYSTEM`).
pub fn protected(path: &Path, places: &Places) -> bool {
    let Some(p) = norm(path) else { return true };
    // a drive root, or anything too short to be a real target
    if p.len() <= 3 || !p.contains('\\') {
        return true;
    }
    if p.split('\\').any(|part| part == ".git") {
        return true;
    }
    let profile = norm(&places.profile).unwrap_or_default();
    let mut keep: Vec<String> = vec![profile.clone()];
    for sub in [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Music",
        "OneDrive",
        "AppData",
        r"AppData\Local",
        r"AppData\Roaming",
        r"AppData\LocalLow",
    ] {
        keep.push(format!("{profile}\\{}", sub.to_lowercase()));
    }
    // these themselves, or anything containing them (deleting a parent takes them along)
    if keep.iter().any(|k| !k.is_empty() && under(k, &p)) {
        return true;
    }
    let windows = norm(&places.windows).unwrap_or_default();
    let system: Vec<String> = places.system.iter().filter_map(|s| norm(s)).collect();
    let in_system = std::iter::once(&windows)
        .chain(system.iter())
        .any(|s| !s.is_empty() && (under(&p, s) || under(s, &p)));
    if in_system {
        return !ALLOWED_UNDER_SYSTEM
            .iter()
            .any(|a| allowed_system_cache(&p, &windows, &system, a));
    }
    false
}

/// Cache folders under Windows or ProgramData that Windows rebuilds. Relative to the folder
/// named first: "windows" or "programdata".
const ALLOWED_UNDER_SYSTEM: &[(&str, &str)] = &[
    ("windows", "temp"),
    ("windows", r"softwaredistribution\download"),
    ("windows", "minidump"),
    ("windows", "prefetch"),
    ("programdata", r"microsoft\windows\wer\reportarchive"),
    ("programdata", r"microsoft\windows\wer\reportqueue"),
];

fn allowed_system_cache(p: &str, windows: &str, system: &[String], a: &(&str, &str)) -> bool {
    let base = match a.0 {
        "windows" => windows.to_string(),
        _ => match system.iter().find(|s| s.ends_with("\\programdata")) {
            Some(s) => s.clone(),
            None => return false,
        },
    };
    let root = format!("{base}\\{}", a.1);
    // strictly inside the cache folder: its contents go, the folder itself stays
    p != root && under(p, &root)
}

/// May `path` be deleted? It must sit strictly inside one of `roots` (the folders this kind of
/// cleaning is about) and not be protected.
pub fn allowed(path: &Path, roots: &[PathBuf], places: &Places) -> bool {
    let Some(p) = norm(path) else { return false };
    if protected(path, places) {
        return false;
    }
    roots
        .iter()
        .filter_map(|r| norm(r))
        .any(|r| p != r && under(&p, &r))
}

/// Why Disk will not delete `path`, or None when it may (to the Recycle Bin or for good, the
/// user's pick). Stricter than Clean's `protected`: apps' data, other accounts and Windows'
/// own hidden folders stay too, whatever the user ticks.
pub fn disk_refusal(path: &Path, places: &Places) -> Option<&'static str> {
    let Some(p) = norm(path) else {
        return Some("Not a real folder path.");
    };
    let parts: Vec<&str> = p.split('\\').collect();
    if parts
        .iter()
        .skip(1)
        .any(|c| c.starts_with('$') || *c == "system volume information")
        || parts
            .iter()
            .any(|c| matches!(*c, "pagefile.sys" | "hiberfil.sys" | "swapfile.sys"))
    {
        return Some("Windows keeps this for itself.");
    }
    let profile = norm(&places.profile).unwrap_or_default();
    if !profile.is_empty() && under(&p, &format!("{profile}\\appdata")) {
        return Some("Apps keep their data here; uninstall the app instead.");
    }
    let home_drive = norm(&places.windows).is_some_and(|w| w.get(..2) == p.get(..2));
    let stick = !home_drive && p.chars().next().is_some_and(|c| places.sticks.contains(&c));
    // C:\Users itself and other accounts' folders
    if !stick && parts.len() <= 3 && parts.get(1) == Some(&"users") {
        return Some("A user account's folder.");
    }
    // and everything inside other accounts (Public and Default too): Rustle runs as admin,
    // so Windows would let it delete another person's files
    if let Some(users) = places.profile.parent().and_then(norm)
        && !profile.is_empty()
        && under(&p, &users)
        && !under(&p, &profile)
    {
        return Some("Another account's files.");
    }
    if !stick && !home_drive && parts.get(1).is_some_and(|t| WINDOWS_TOPS.contains(t)) {
        return Some("A Windows or program folder on this drive.");
    }
    // an app's own folder, what is in it, and anything that would take it along
    if places.apps.iter().filter_map(|a| norm(a)).any(|a| {
        // "D:\" or a path with no folder in it says nothing about where the app is
        a.len() > 3 && a.contains('\\') && (under(&p, &a) || under(&a, &p))
    }) {
        return Some("An installed app lives here; uninstall it instead.");
    }
    // all of Windows and the program folders, even the caches Clean may empty
    let system = std::iter::once(&places.windows).chain(places.system.iter());
    if protected(path, places)
        || system
            .filter_map(|s| norm(s))
            .any(|s| !s.is_empty() && under(&p, &s))
    {
        return Some("Windows, your programs or a main folder of your account.");
    }
    None
}

/// A folder of build output that its project can make again, given the names of the files
/// next to it. Only these are ever offered as "rebuildable".
pub fn rebuildable_output(folder: &str, siblings: &[String]) -> Option<&'static str> {
    let has = |f: &str| siblings.iter().any(|s| s.eq_ignore_ascii_case(f));
    match folder.to_ascii_lowercase().as_str() {
        "node_modules" if has("package.json") => Some("npm/pnpm install"),
        "target" if has("Cargo.toml") => Some("cargo build"),
        ".next" if has("package.json") => Some("next build"),
        ".turbo" if has("package.json") => Some("turbo build"),
        ".gradle" | "build" if has("build.gradle") || has("build.gradle.kts") => {
            Some("gradle build")
        }
        ".venv" | "venv" if has("requirements.txt") || has("pyproject.toml") => Some("pip install"),
        _ => None,
    }
}

/// Days since a time, for "not touched in 45 days".
pub fn days_since(then_secs: u64, now_secs: u64) -> u64 {
    now_secs.saturating_sub(then_secs) / 86_400
}

/// An installer or archive left in Downloads.
pub fn is_installer(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".exe", ".msi", ".msix", ".zip", ".7z", ".rar", ".iso"]
        .iter()
        .any(|e| n.ends_with(e))
}

/// A drive's Recycle Bin, as Windows keeps it for this user: off (`NukeOnDelete`, files are
/// deleted for good) or its size limit in MB (`MaxCapacity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinLimit {
    pub off: bool,
    pub max_mb: Option<u64>,
}

/// Will the Recycle Bin keep this? Windows deletes for good, without a word under
/// NOCONFIRMATION, anything bigger than the bin, and everything when the bin is off. Unknown
/// limits say yes: the delete then asks first (FOF_WANTNUKEWARNING).
pub fn bin_takes(bytes: u64, limit: Option<BinLimit>) -> bool {
    match limit {
        Some(BinLimit { off: true, .. }) => false,
        Some(BinLimit {
            max_mb: Some(mb), ..
        }) => bytes <= mb.saturating_mul(1024 * 1024),
        _ => true,
    }
}

/// The cloud service a path is synced with, by the folders those apps make: deleting there
/// deletes it from the cloud and the user's other devices too.
pub fn synced(path: &str) -> Option<&'static str> {
    path.split(['\\', '/']).find_map(|c| {
        let c = c.to_ascii_lowercase();
        if c == "onedrive" || c.starts_with("onedrive - ") {
            Some("OneDrive")
        } else if c == "dropbox" || c.starts_with("dropbox (") {
            Some("Dropbox")
        } else if c == "google drive" || c == "my drive" {
            Some("Google Drive")
        } else if c == "iclouddrive" || c == "icloud drive" {
            Some("iCloud Drive")
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recycle_bin_only_gets_what_it_keeps() {
        const MB: u64 = 1024 * 1024;
        // measured: C: here has MaxCapacity 42281 (MB), NukeOnDelete 0
        let c = Some(BinLimit {
            off: false,
            max_mb: Some(42281),
        });
        assert!(bin_takes(42281 * MB, c));
        assert!(
            !bin_takes(42281 * MB + 1, c),
            "bigger than the bin: deleted for good"
        );
        let off = Some(BinLimit {
            off: true,
            max_mb: Some(42281),
        });
        assert!(!bin_takes(1, off), "bin switched off for this drive");
        assert!(
            bin_takes(u64::MAX, None),
            "unknown: Windows is asked to warn"
        );
        let no_max = Some(BinLimit {
            off: false,
            max_mb: None,
        });
        assert!(bin_takes(u64::MAX, no_max));
    }

    #[test]
    fn knows_synced_folders() {
        assert_eq!(
            synced(r"C:\Users\lam\OneDrive\Pictures\a.jpg"),
            Some("OneDrive")
        );
        assert_eq!(
            synced(r"C:\Users\lam\OneDrive - Contoso\x"),
            Some("OneDrive")
        );
        assert_eq!(synced(r"D:\Dropbox (Personal)\x"), Some("Dropbox"));
        assert_eq!(synced(r"G:\My Drive\notes"), Some("Google Drive"));
        assert_eq!(synced(r"C:\Users\lam\iCloudDrive"), Some("iCloud Drive"));
        assert_eq!(synced(r"C:\Users\lam\Downloads\onedrive-setup.exe"), None);
        assert_eq!(synced(r"D:\Games\Old"), None);
    }

    fn places() -> Places {
        Places {
            windows: r"C:\Windows".into(),
            system: vec![
                r"C:\Program Files".into(),
                r"C:\Program Files (x86)".into(),
                r"C:\ProgramData".into(),
            ],
            profile: r"C:\Users\lam".into(),
            ..Places::default()
        }
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn never_drive_roots_windows_or_programs() {
        let pl = places();
        for s in [
            r"C:\",
            r"C:",
            r"D:\",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\System32\drivers\etc\hosts",
            r"C:\Program Files",
            r"C:\Program Files\Steam\steamapps",
            r"C:\Program Files (x86)\Foo",
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft\Windows\Start Menu",
            r"C:\Windows\Temp",
            r"C:\Windows\SoftwareDistribution",
        ] {
            assert!(protected(&p(s), &pl), "{s} must be protected");
        }
    }

    #[test]
    fn never_the_profile_or_its_main_folders() {
        let pl = places();
        for s in [
            r"C:\Users",
            r"C:\Users\lam",
            r"C:\Users\lam\Documents",
            r"C:\Users\lam\Downloads",
            r"C:\Users\lam\AppData",
            r"C:\Users\lam\AppData\Local",
            r"c:\users\LAM\desktop",
        ] {
            assert!(protected(&p(s), &pl), "{s} must be protected");
        }
    }

    #[test]
    fn never_git_internals_or_climbing_paths() {
        let pl = places();
        assert!(protected(&p(r"C:\Users\lam\code\app\.git"), &pl));
        assert!(protected(&p(r"C:\Users\lam\code\app\.git\objects"), &pl));
        assert!(protected(
            &p(r"C:\Users\lam\AppData\Local\Temp\..\..\Documents"),
            &pl
        ));
        assert!(protected(&p(r"relative\path"), &pl));
    }

    #[test]
    fn known_windows_caches_are_allowed_inside_only() {
        let pl = places();
        assert!(!protected(&p(r"C:\Windows\Temp\setup123.log"), &pl));
        assert!(!protected(
            &p(r"C:\Windows\SoftwareDistribution\Download\abc"),
            &pl
        ));
        assert!(!protected(
            &p(r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\x"),
            &pl
        ));
        // the cache folders themselves stay
        assert!(protected(
            &p(r"C:\Windows\SoftwareDistribution\Download"),
            &pl
        ));
        // a look-alike next to them is not a cache
        assert!(protected(&p(r"C:\Windows\TempFoo\x"), &pl));
    }

    #[test]
    fn allowed_only_strictly_inside_its_roots() {
        let pl = places();
        let roots = vec![p(r"C:\Users\lam\AppData\Local\Temp")];
        assert!(allowed(
            &p(r"C:\Users\lam\AppData\Local\Temp\x.tmp"),
            &roots,
            &pl
        ));
        assert!(allowed(
            &p(r"\\?\C:\Users\lam\AppData\Local\Temp\a\b"),
            &roots,
            &pl
        ));
        // the root itself, a sibling, a look-alike, a climb out
        assert!(!allowed(
            &p(r"C:\Users\lam\AppData\Local\Temp"),
            &roots,
            &pl
        ));
        assert!(!allowed(
            &p(r"C:\Users\lam\AppData\Local\Temporary\x"),
            &roots,
            &pl
        ));
        assert!(!allowed(
            &p(r"C:\Users\lam\AppData\Local\Google"),
            &roots,
            &pl
        ));
        assert!(!allowed(
            &p(r"C:\Users\lam\AppData\Local\Temp\..\Google"),
            &roots,
            &pl
        ));
    }

    #[test]
    fn build_output_needs_its_project_file() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(rebuildable_output("node_modules", &s(&["package.json", "src"])).is_some());
        assert!(rebuildable_output("node_modules", &s(&["README.md"])).is_none());
        assert!(rebuildable_output("target", &s(&["Cargo.toml"])).is_some());
        assert!(rebuildable_output("target", &s(&["package.json"])).is_none());
        assert!(rebuildable_output("build", &s(&["CMakeLists.txt"])).is_none());
        assert!(rebuildable_output("src", &s(&["Cargo.toml"])).is_none());
    }

    #[test]
    fn installers_and_ages() {
        assert!(is_installer("Setup-1.2.EXE"));
        assert!(is_installer("photos.zip"));
        assert!(!is_installer("thesis.docx"));
        assert_eq!(days_since(0, 86_400 * 45 + 5), 45);
        assert_eq!(days_since(100, 50), 0);
    }

    #[test]
    fn disk_refuses_system_apps_data_and_accounts() {
        let pl = places();
        for s in [
            r"C:\",
            r"C:\Windows\Temp\x",
            r"C:\Program Files\Steam",
            r"C:\Users",
            r"C:\Users\other",
            r"C:\Users\other\Documents\thesis.docx",
            r"C:\Users\other\Downloads\old.iso",
            r"C:\Users\Public\Videos\clip.mp4",
            r"C:\Users\lam2\Downloads",
            r"C:\Users\lam\AppData\Local\Discord",
            r"C:\Users\lam\Documents",
            r"C:\$Recycle.Bin\S-1-5",
            r"C:\System Volume Information",
            r"C:\pagefile.sys",
            r"C:\Users\lam\Projects\app\.git",
        ] {
            assert!(disk_refusal(&p(s), &pl).is_some(), "{s} must be refused");
        }
    }

    #[test]
    fn disk_guards_windows_and_apps_on_other_drives() {
        let pl = Places {
            apps: vec![
                r"D:\Riot Games\VALORANT\live".into(),
                r"E:\".into(),
                PathBuf::new(),
            ],
            sticks: vec!['f'],
            ..places()
        };
        for s in [
            r"D:\Windows\System32",
            r"D:\Program Files",
            r"D:\Program Files (x86)\Steam\steam.exe",
            r"D:\ProgramData\x",
            r"D:\Users\old\Documents",
            r"D:\$RECYCLE.BIN\S-1",
            r"F:\System Volume Information",
            // installed: the folder, inside it, and the folder that holds it
            r"D:\Riot Games\VALORANT\live",
            r"D:\Riot Games\VALORANT\live\game.pak",
            r"D:\Riot Games",
        ] {
            assert!(disk_refusal(&p(s), &pl).is_some(), "{s} must be refused");
        }
        for s in [
            r"D:\Games\Old",
            r"D:\Backup\Windows",
            // "E:\" as an install folder must not lock the whole drive
            r"E:\Films\a.mkv",
            r"F:\Windows\setup.iso",
            r"F:\Users\photos",
        ] {
            assert_eq!(disk_refusal(&p(s), &pl), None, "{s} should be allowed");
        }
    }

    #[test]
    fn disk_allows_the_users_own_things() {
        let pl = places();
        for s in [
            r"C:\Users\lam\Downloads\old.iso",
            r"C:\Users\lam\Videos\clips",
            r"C:\Users\lam\Projects\app\node_modules",
            r"D:\Games\Old",
            r"C:\XboxGames\Halo",
        ] {
            assert_eq!(disk_refusal(&p(s), &pl), None, "{s} should be allowed");
        }
    }
}
