//! Installed desktop apps, their size and when they last ran, for "apps you rarely open".
//! Rustle never deletes an app's folder: Uninstall runs the app's own uninstaller.
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY};

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledApp {
    pub name: String,
    pub publisher: String,
    pub bytes: u64,
    /// Unix seconds of the last run Windows saw (Prefetch); None when unknown.
    pub last_used: Option<u64>,
    pub uninstall: String,
}

/// Names that are parts of Windows or of other apps; removing them breaks things.
const KEEP: &[&str] = &[
    "visual c++",
    "redistributable",
    ".net",
    "runtime",
    "driver",
    "windows sdk",
    "webview2",
    "directx",
    "microsoft update health",
    "windows software development",
    "rustle",
    "vulkan",
    "physx",
    "chipset",
    "realtek",
    "intel(r)",
    "amd software",
    "nvidia app",
    "nvidia graphics",
    "nvidia hd audio",
];

pub fn is_protected(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    KEEP.iter().any(|k| n.contains(k))
}

/// "CHROME.EXE-1A2B3C4D.pf" -> "chrome.exe".
pub fn prefetch_exe(file: &str) -> Option<String> {
    let stem = file
        .strip_suffix(".pf")
        .or_else(|| file.strip_suffix(".PF"))?;
    let (exe, hash) = stem.rsplit_once('-')?;
    (hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| exe.to_ascii_lowercase())
}

/// Least-used first: apps never seen running, then the longest unused, then by size. Apps
/// whose last run is unknown go last, so a missing Prefetch never makes everything "unused".
pub fn rarely_used_order(apps: &mut [InstalledApp], prefetch_known: bool) {
    apps.sort_by(|a, b| {
        let key = |x: &InstalledApp| match (prefetch_known, x.last_used) {
            (false, _) => (2, 0),
            (true, None) => (0, 0),
            (true, Some(t)) => (1, t),
        };
        key(a).cmp(&key(b)).then(b.bytes.cmp(&a.bytes))
    });
}

fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// exe name (lowercase) -> last run, from C:\Windows\Prefetch. None without admin or with
/// Prefetch off.
fn prefetch() -> Option<HashMap<String, u64>> {
    let dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let rd = std::fs::read_dir(Path::new(&dir).join("Prefetch")).ok()?;
    let mut m: HashMap<String, u64> = HashMap::new();
    for e in rd.flatten() {
        let Some(exe) = prefetch_exe(&e.file_name().to_string_lossy()) else {
            continue;
        };
        let Ok(t) = e.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let t = unix(t);
        let slot = m.entry(exe).or_default();
        *slot = (*slot).max(t);
    }
    (!m.is_empty()).then_some(m)
}

/// Exe names an app could run as: its icon's exe and the exes in its install folder.
fn exes_of(icon: &str, location: &str) -> Vec<String> {
    let mut v = Vec::new();
    let icon = icon
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('"');
    if let Some(f) = Path::new(icon).file_name() {
        let f = f.to_string_lossy().to_ascii_lowercase();
        if f.ends_with(".exe") {
            v.push(f);
        }
    }
    let loc = location.trim().trim_matches('"');
    if !loc.is_empty()
        && let Ok(rd) = std::fs::read_dir(loc)
    {
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().to_ascii_lowercase();
            if f.ends_with(".exe") && !f.contains("unins") && !f.contains("update") {
                v.push(f);
            }
        }
    }
    v
}

/// Installed apps that have their own uninstaller, with sizes and last runs. Slow-ish (reads
/// the registry and a few folders): run off the UI thread. Second value: whether last runs are
/// known at all.
pub fn list() -> (Vec<InstalledApp>, bool) {
    let pf = prefetch();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let path = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [
        hklm.open_subkey_with_flags(path, KEY_READ),
        hklm.open_subkey_with_flags(path, KEY_READ | KEY_WOW64_32KEY),
        hkcu.open_subkey_with_flags(path, KEY_READ),
    ];
    let mut apps: Vec<InstalledApp> = Vec::new();
    for root in roots.into_iter().flatten() {
        for sub in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(&sub) else {
                continue;
            };
            let s = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
            let name = s("DisplayName");
            let uninstall = s("UninstallString");
            let system = k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1;
            let update = !s("ParentKeyName").is_empty()
                || matches!(
                    s("ReleaseType").as_str(),
                    "Update" | "Hotfix" | "Security Update"
                );
            if name.is_empty() || uninstall.is_empty() || system || update || is_protected(&name) {
                continue;
            }
            if apps.iter().any(|a| a.name == name) {
                continue;
            }
            let kb = k.get_value::<u32, _>("EstimatedSize").unwrap_or(0) as u64;
            let last_used = pf.as_ref().and_then(|pf| {
                exes_of(&s("DisplayIcon"), &s("InstallLocation"))
                    .iter()
                    .filter_map(|e| pf.get(e).copied())
                    .max()
            });
            apps.push(InstalledApp {
                name,
                publisher: s("Publisher"),
                bytes: kb * 1024,
                last_used,
                uninstall,
            });
        }
    }
    let known = pf.is_some();
    rarely_used_order(&mut apps, known);
    (apps, known)
}

/// Start the app's own uninstaller; the user finishes it in that window.
pub fn uninstall(app: &InstalledApp) -> bool {
    let cmd = app.uninstall.trim();
    if cmd.is_empty() {
        return false;
    }
    std::process::Command::new("cmd.exe")
        .args(["/c", cmd])
        .spawn()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, bytes: u64, last: Option<u64>) -> InstalledApp {
        InstalledApp {
            name: name.into(),
            publisher: String::new(),
            bytes,
            last_used: last,
            uninstall: "x".into(),
        }
    }

    #[test]
    fn prefetch_names() {
        assert_eq!(
            prefetch_exe("CHROME.EXE-1A2B3C4D.pf").as_deref(),
            Some("chrome.exe")
        );
        assert_eq!(
            prefetch_exe("MY-APP.EXE-0000ABCD.pf").as_deref(),
            Some("my-app.exe")
        );
        assert_eq!(prefetch_exe("Layout.ini"), None);
        assert_eq!(prefetch_exe("X.EXE-nothex!.pf"), None);
    }

    #[test]
    fn never_used_first_then_oldest_then_big() {
        let mut v = vec![
            app("recent", 10, Some(900)),
            app("old", 10, Some(100)),
            app("never", 5, None),
            app("old-big", 50, Some(100)),
        ];
        rarely_used_order(&mut v, true);
        let names: Vec<&str> = v.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["never", "old-big", "old", "recent"]);
    }

    #[test]
    fn unknown_last_runs_do_not_look_unused() {
        let mut v = vec![app("small", 1, None), app("big", 9, None)];
        rarely_used_order(&mut v, false);
        assert_eq!(v[0].name, "big", "without Prefetch, size decides");
    }

    #[test]
    fn runtimes_and_drivers_are_kept() {
        assert!(is_protected(
            "Microsoft Visual C++ 2015-2022 Redistributable (x64)"
        ));
        assert!(is_protected("NVIDIA Graphics Driver 566.14"));
        assert!(is_protected("Rustle"));
        assert!(!is_protected("Discord"));
    }
}
