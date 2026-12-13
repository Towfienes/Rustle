// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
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
    /// Where the app is registered, to see when its uninstaller has finished.
    pub key: RegRef,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct RegRef {
    pub user: bool,
    pub wow32: bool,
    pub sub: String,
}

/// How to start an app's uninstaller, parsed from its UninstallString.
#[derive(Debug, PartialEq)]
pub enum Launch {
    /// Windows Installer: `msiexec /x {code}`. The registry often says `/I{code}`, which opens
    /// the repair screen instead of removing the app.
    Msi(String),
    /// A program and its arguments, passed on exactly as the app wrote them.
    Exe { program: String, args: String },
}

/// Parse an UninstallString. Handles quoted paths, unquoted paths with spaces up to `.exe`,
/// and MsiExec in any letter case.
pub fn parse_uninstall(s: &str) -> Option<Launch> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let msi = lower.starts_with("msiexec") || lower.contains("\\msiexec.exe");
    if msi
        && let (Some(a), Some(b)) = (s.find('{'), s.find('}'))
        && a < b
    {
        return Some(Launch::Msi(s[a..=b].to_string()));
    }
    let (program, args) = if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"')?;
        (rest[..end].to_string(), rest[end + 1..].trim().to_string())
    } else if let Some(i) = lower.find(".exe") {
        let end = i + 4;
        (s[..end].to_string(), s[end..].trim().to_string())
    } else {
        match s.split_once(' ') {
            Some((p, a)) => (p.to_string(), a.trim().to_string()),
            None => (s.to_string(), String::new()),
        }
    };
    (!program.is_empty()).then_some(Launch::Exe { program, args })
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

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// Where apps register themselves: (key, per user, 32-bit view).
fn uninstall_roots() -> [(std::io::Result<RegKey>, bool, bool); 3] {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    [
        (
            hklm.open_subkey_with_flags(UNINSTALL, KEY_READ),
            false,
            false,
        ),
        (
            hklm.open_subkey_with_flags(UNINSTALL, KEY_READ | KEY_WOW64_32KEY),
            false,
            true,
        ),
        (
            hkcu.open_subkey_with_flags(UNINSTALL, KEY_READ),
            true,
            false,
        ),
    ]
}

/// The folder every installed app says it lives in (games from Steam and others too).
pub fn folders() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for root in uninstall_roots().into_iter().filter_map(|r| r.0.ok()) {
        for k in root
            .enum_keys()
            .flatten()
            .filter_map(|s| root.open_subkey(s).ok())
        {
            let at: String = k.get_value("InstallLocation").unwrap_or_default();
            let at = at.trim().trim_matches('"');
            if !at.is_empty() {
                out.push(at.into());
            }
        }
    }
    out
}

/// Installed apps that have their own uninstaller, with sizes and last runs. Slow-ish (reads
/// the registry and a few folders): run off the UI thread. Second value: whether last runs are
/// known at all.
pub fn list() -> (Vec<InstalledApp>, bool) {
    let pf = prefetch();
    let mut apps: Vec<InstalledApp> = Vec::new();
    let path = UNINSTALL;
    for (root, user_root, wow32) in uninstall_roots() {
        let Ok(root) = root else {
            continue;
        };
        for sub in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(&sub) else {
                continue;
            };
            let s = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
            let key = RegRef {
                user: user_root,
                wow32,
                sub: format!(r"{path}\{sub}"),
            };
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
                key,
            });
        }
    }
    let known = pf.is_some();
    rarely_used_order(&mut apps, known);
    (apps, known)
}

/// Still registered as installed? Turns false once the app's uninstaller has finished.
pub fn still_installed(app: &InstalledApp) -> bool {
    let hive = RegKey::predef(if app.key.user {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    });
    let flags = if app.key.wow32 {
        KEY_READ | KEY_WOW64_32KEY
    } else {
        KEY_READ
    };
    hive.open_subkey_with_flags(&app.key.sub, flags).is_ok()
}

/// Start the app's own uninstaller; the user finishes it in that window. Err says why not.
pub fn uninstall(app: &InstalledApp) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let launch = parse_uninstall(&app.uninstall).ok_or("it has no uninstaller")?;
    // let the uninstaller's window come to the front instead of opening behind Rustle
    unsafe { crate::sys::ffi::AllowSetForegroundWindow(u32::MAX) };
    let (program, args) = match &launch {
        Launch::Msi(code) => ("msiexec.exe".to_string(), format!("/x {code}")),
        Launch::Exe { program, args } => (program.clone(), args.clone()),
    };
    let mut cmd = std::process::Command::new(&program);
    if !args.is_empty() {
        cmd.raw_arg(&args);
    }
    match cmd.spawn() {
        Ok(_) => Ok(()),
        // ERROR_ELEVATION_REQUIRED: the uninstaller asks for admin; let Windows show UAC
        Err(e) if e.raw_os_error() == Some(740) => {
            if crate::sys::system::shell_open("runas", &program, &args) {
                Ok(())
            } else {
                Err("Windows did not start its uninstaller".into())
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // the uninstaller file is gone: Windows' own list can still remove the entry
            crate::sys::system::shell_open("open", "ms-settings:appsfeatures", "");
            Err("its uninstaller is missing, so Windows Settings is open instead".into())
        }
        Err(e) => Err(format!("Windows said: {e}")),
    }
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
            key: RegRef::default(),
        }
    }

    #[test]
    fn uninstall_strings() {
        let exe = |p: &str, a: &str| {
            Some(Launch::Exe {
                program: p.into(),
                args: a.into(),
            })
        };
        assert_eq!(
            parse_uninstall(r#""C:\Program Files\MCHOSE HUB\Uninstall MCHOSE HUB.exe" /allusers"#),
            exe(
                r"C:\Program Files\MCHOSE HUB\Uninstall MCHOSE HUB.exe",
                "/allusers"
            )
        );
        assert_eq!(
            parse_uninstall(r#""C:\Program Files\Git\unins001.exe""#),
            exe(r"C:\Program Files\Git\unins001.exe", "")
        );
        // /I opens repair: Rustle always removes with /x
        assert_eq!(
            parse_uninstall("MsiExec.exe /I{576FBCF8-5890-468B-B3E8-0D127654ADAE}"),
            Some(Launch::Msi("{576FBCF8-5890-468B-B3E8-0D127654ADAE}".into()))
        );
        assert_eq!(
            parse_uninstall(
                r"C:\Windows\System32\msiexec.exe /X{BCCBDF6A-9448-4838-944B-2CB9539D572E}"
            ),
            Some(Launch::Msi("{BCCBDF6A-9448-4838-944B-2CB9539D572E}".into()))
        );
        assert_eq!(
            parse_uninstall(r"C:\Program Files\Old App\uninst.exe /S"),
            exe(r"C:\Program Files\Old App\uninst.exe", "/S")
        );
        assert_eq!(
            parse_uninstall("winget uninstall --product-code Gitleaks.Gitleaks"),
            exe("winget", "uninstall --product-code Gitleaks.Gitleaks")
        );
        assert_eq!(parse_uninstall("   "), None);
        assert_eq!(parse_uninstall(r#""C:\broken"#), None);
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
