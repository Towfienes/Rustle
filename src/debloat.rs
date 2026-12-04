//! Debloat: scan this PC for startup entries, updater tasks, auto-start services and
//! Windows nags, and let the user switch each one off (and back on).
//! Every change is recorded with its previous value in debloat-backup.json.
use crate::config::data_dir;
use crate::sys::{process, system};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use winreg::RegKey;
use winreg::enums::*;

/// Names match the old PowerShell backup format, so they stay upper case.
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hive {
    HKCU,
    HKLM,
}

impl Hive {
    fn key(self) -> RegKey {
        RegKey::predef(match self {
            Hive::HKCU => HKEY_CURRENT_USER,
            Hive::HKLM => HKEY_LOCAL_MACHINE,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Startup,
    Tasks,
    Services,
    Windows,
    Gaming,
}

impl Category {
    pub fn title(self) -> &'static str {
        match self {
            Category::Startup => "Startup apps",
            Category::Tasks => "Background updaters",
            Category::Services => "Auto-start services",
            Category::Windows => "Windows nags",
            Category::Gaming => "Gaming",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DwordSet {
    pub hive: Hive,
    pub key: String,
    pub name: String,
    pub value: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Kind {
    /// A Run-key value or Startup-folder shortcut, switched via StartupApproved like Task Manager does.
    Startup {
        hive: Hive,
        approved_key: String,
        name: String,
    },
    Task {
        path: String,
    },
    Service {
        name: String,
    },
    Dwords {
        sets: Vec<DwordSet>,
    },
    DefenderExclusions {
        paths: Vec<String>,
    },
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub category: Category,
    pub title: String,
    pub detail: String,
    pub recommended: bool,
    /// True when the item is currently in its debloated state.
    pub optimized: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Undo {
    Approved {
        hive: Hive,
        key: String,
        name: String,
        old: Option<Vec<u8>>,
    },
    Task {
        path: String,
    },
    Service {
        name: String,
        start: u32,
        delayed: bool,
    },
    Dwords {
        sets: Vec<(DwordSet, Option<u32>)>,
    },
    Defender {
        paths: Vec<String>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub title: String,
    pub undo: Undo,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Backup {
    pub changes: Vec<Change>,
}

fn backup_path() -> PathBuf {
    data_dir().join("debloat-backup.json")
}

impl Backup {
    pub fn load() -> Backup {
        let mut b: Backup = std::fs::read_to_string(backup_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        b.import_legacy();
        b
    }

    pub fn save(&self) {
        crate::engine::status::write_atomic(
            &backup_path(),
            &serde_json::to_string_pretty(self).unwrap_or_default(),
        );
    }

    pub fn find(&self, id: &str) -> Option<&Change> {
        self.changes.iter().find(|c| c.id == id)
    }

    /// Pull in the backup written by the old GameBoost PowerShell script, once.
    fn import_legacy(&mut self) {
        let Some(home) = std::env::var_os("USERPROFILE") else {
            return;
        };
        let legacy = PathBuf::from(home)
            .join("Tools")
            .join("GameBoost")
            .join("debloat-backup.json");
        let Ok(text) = std::fs::read_to_string(&legacy) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}'))
        else {
            return;
        };
        let hive = |s: &serde_json::Value| {
            if s.as_str() == Some("HKLM") {
                Hive::HKLM
            } else {
                Hive::HKCU
            }
        };
        for s in v["startup"].as_array().into_iter().flatten() {
            let key = s["Key"].as_str().unwrap_or_default().to_string();
            let name = s["Name"].as_str().unwrap_or_default().to_string();
            let id = format!("startup:{:?}:{}:{}", hive(&s["Hive"]), key, name);
            let old = s["Old"].as_array().map(|a| {
                a.iter()
                    .filter_map(|b| b.as_u64().map(|b| b as u8))
                    .collect()
            });
            self.add_if_missing(Change {
                id,
                title: format!("Startup: {name}"),
                undo: Undo::Approved {
                    hive: hive(&s["Hive"]),
                    key,
                    name,
                    old,
                },
            });
        }
        for t in v["tweaks"].as_array().into_iter().flatten() {
            let set = DwordSet {
                hive: hive(&t["Hive"]),
                key: t["Key"].as_str().unwrap_or_default().into(),
                name: t["Name"].as_str().unwrap_or_default().into(),
                value: 0,
            };
            let old = t["Old"].as_u64().map(|v| v as u32);
            self.add_if_missing(Change {
                id: format!("legacy-dword:{}:{}", set.key, set.name),
                title: format!("Setting: {}", set.name),
                undo: Undo::Dwords {
                    sets: vec![(set, old)],
                },
            });
        }
        for t in v["tasks"].as_array().into_iter().flatten() {
            let path = format!(
                "{}{}",
                t["Path"].as_str().unwrap_or("\\"),
                t["Name"].as_str().unwrap_or_default()
            );
            self.add_if_missing(Change {
                id: format!("task:{path}"),
                title: format!("Task: {}", t["Name"].as_str().unwrap_or_default()),
                undo: Undo::Task { path },
            });
        }
        for s in v["services"].as_array().into_iter().flatten() {
            let name = s["Name"].as_str().unwrap_or_default().to_string();
            self.add_if_missing(Change {
                id: format!("service:{name}"),
                title: format!("Service: {name}"),
                undo: Undo::Service {
                    name,
                    start: 2,
                    delayed: false,
                },
            });
        }
        // Imported: rename so it is not imported twice.
        let _ = std::fs::rename(&legacy, legacy.with_extension("imported-by-rustle.json"));
        self.save();
    }

    fn add_if_missing(&mut self, c: Change) {
        if self.find(&c.id).is_none() {
            self.changes.push(c);
        }
    }
}

// ---------------------------------------------------------------- scanning

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const NOISY: &[&str] = &[
    "update",
    "updater",
    "helper",
    "autolaunch",
    "auep",
    "telemetry",
    "daemon",
    "watcher",
    "crash",
    "selfupdate",
    "feedback",
    "notifier",
    "tray",
];
const KEEP_STARTUP: &[&str] = &["securityhealth", "rustle"];

fn looks_noisy(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    NOISY.iter().any(|n| s.contains(n))
}

/// StartupApproved: first byte even = enabled, odd = disabled. Missing = enabled.
fn approved_disabled(hive: Hive, key: &str, name: &str) -> bool {
    hive.key()
        .open_subkey(key)
        .ok()
        .and_then(|k| k.get_raw_value(name).ok())
        .is_some_and(|v| v.bytes.first().is_some_and(|b| b & 1 == 1))
}

pub fn scan() -> Vec<Item> {
    let mut items = Vec::new();
    scan_startup(&mut items);
    scan_tasks(&mut items);
    scan_services(&mut items);
    scan_tweaks(&mut items);
    scan_defender(&mut items);
    items.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then(b.recommended.cmp(&a.recommended))
            .then(a.title.cmp(&b.title))
    });
    items
}

/// Only what starts with Windows (Run keys and Startup folders), for the Startup page.
pub fn startup_items() -> Vec<Item> {
    let mut items = Vec::new();
    scan_startup(&mut items);
    items
}

fn scan_startup(items: &mut Vec<Item>) {
    let sources = [
        (Hive::HKCU, RUN, format!(r"{APPROVED}\Run")),
        (Hive::HKLM, RUN, format!(r"{APPROVED}\Run")),
        (Hive::HKLM, RUN32, format!(r"{APPROVED}\Run32")),
    ];
    for (hive, run, approved) in sources {
        let Ok(k) = hive.key().open_subkey(run) else {
            continue;
        };
        for (name, value) in k.enum_values().flatten() {
            if KEEP_STARTUP
                .iter()
                .any(|s| name.to_ascii_lowercase().contains(s))
            {
                continue;
            }
            let cmd = value.to_string();
            items.push(Item {
                id: format!("startup:{hive:?}:{approved}:{name}"),
                category: Category::Startup,
                title: name.clone(),
                detail: cmd.trim_matches('"').to_string(),
                recommended: looks_noisy(&name) || looks_noisy(&cmd),
                optimized: approved_disabled(hive, &approved, &name),
                kind: Kind::Startup {
                    hive,
                    approved_key: approved.clone(),
                    name,
                },
            });
        }
    }
    let folders = [
        (
            Hive::HKCU,
            std::env::var("APPDATA").unwrap_or_default()
                + r"\Microsoft\Windows\Start Menu\Programs\Startup",
        ),
        (
            Hive::HKLM,
            std::env::var("ProgramData").unwrap_or_default()
                + r"\Microsoft\Windows\Start Menu\Programs\StartUp",
        ),
    ];
    for (hive, dir) in folders {
        let approved = format!(r"{APPROVED}\StartupFolder");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            items.push(Item {
                id: format!("startup:{hive:?}:{approved}:{name}"),
                category: Category::Startup,
                title: name.trim_end_matches(".lnk").to_string(),
                detail: e.path().display().to_string(),
                recommended: looks_noisy(&name),
                optimized: approved_disabled(hive, &approved, &name),
                kind: Kind::Startup {
                    hive,
                    approved_key: approved.clone(),
                    name,
                },
            });
        }
    }
}

fn scan_tasks(items: &mut Vec<Item>) {
    // State is numeric in JSON (1 = Disabled), so this works in every Windows language.
    let script = "Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\\Microsoft\\*' } | \
                  Select-Object TaskPath,TaskName,@{n='State';e={[int]$_.State}} | ConvertTo-Json -Compress";
    let Some(out) = system::powershell(script) else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap_or_default();
    let list = match v {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(_) => vec![v],
        _ => vec![],
    };
    for t in list {
        let name = t["TaskName"].as_str().unwrap_or_default();
        let path = format!("{}{}", t["TaskPath"].as_str().unwrap_or("\\"), name);
        // Only updater-style tasks: other tasks are often things the user set up on purpose.
        if !looks_noisy(name) || name.to_ascii_lowercase().contains("rustle") {
            continue;
        }
        let short = name
            .split(['{', '_'])
            .next()
            .unwrap_or(name)
            .trim_end_matches(['-', ' '])
            .to_string();
        items.push(Item {
            id: format!("task:{path}"),
            category: Category::Tasks,
            title: short,
            detail: path.clone(),
            recommended: true,
            optimized: t["State"].as_i64() == Some(1),
            kind: Kind::Task { path },
        });
    }
}

/// Auto-start services that are safe on Manual: the app that needs them starts them.
const SERVICE_CANDIDATES: &[(&str, bool)] = &[
    ("edgeupdate", true),
    ("edgeupdatem", true),
    ("GoogleUpdaterService*", true),
    ("GoogleUpdaterInternalService*", true),
    ("gupdate", true),
    ("gupdatem", true),
    ("AdobeARMservice", true),
    ("Apple Mobile Device Service", false),
    ("MuMuPlayerRemoteService", false),
    ("GlideXService", false),
    ("GlideXServiceExt", false),
    ("GlideXRemoteService", false),
    ("MapsBroker", true),
    ("RetailDemo", true),
    ("dmwappushservice", true),
    ("DiagTrack", true),
    ("Fax", true),
];

fn service_start(name: &str) -> Option<(u32, bool, String)> {
    let k = Hive::HKLM
        .key()
        .open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{name}"))
        .ok()?;
    let start: u32 = k.get_value("Start").ok()?;
    let delayed: u32 = k.get_value("DelayedAutostart").unwrap_or(0);
    let display: String = k
        .get_value("DisplayName")
        .unwrap_or_else(|_| name.to_string());
    Some((start, delayed == 1, display))
}

fn scan_services(items: &mut Vec<Item>) {
    let Ok(services) = Hive::HKLM
        .key()
        .open_subkey(r"SYSTEM\CurrentControlSet\Services")
    else {
        return;
    };
    let names: Vec<String> = services.enum_keys().flatten().collect();
    for (pattern, recommended) in SERVICE_CANDIDATES {
        for name in names
            .iter()
            .filter(|n| crate::config::name_matches(pattern, &n.to_ascii_lowercase()))
        {
            let Some((start, _, display)) = service_start(name) else {
                continue;
            };
            if start != 2 && start != 3 {
                continue; // disabled or boot/system: leave alone
            }
            let display = if display.starts_with('@') {
                name.clone()
            } else {
                display
            };
            items.push(Item {
                id: format!("service:{name}"),
                category: Category::Services,
                title: display,
                detail: format!("{name}: start with Windows -> only when needed"),
                recommended: *recommended,
                optimized: start == 3,
                kind: Kind::Service { name: name.clone() },
            });
        }
    }
}

fn dword(hive: Hive, key: &str, name: &str) -> Option<u32> {
    hive.key().open_subkey(key).ok()?.get_value(name).ok()
}

fn tweak(id: &str, category: Category, title: &str, detail: &str, sets: Vec<DwordSet>) -> Item {
    let optimized = sets
        .iter()
        .all(|s| dword(s.hive, &s.key, &s.name) == Some(s.value));
    Item {
        id: id.into(),
        category,
        title: title.into(),
        detail: detail.into(),
        recommended: true,
        optimized,
        kind: Kind::Dwords { sets },
    }
}

fn set(hive: Hive, key: &str, name: &str, value: u32) -> DwordSet {
    DwordSet {
        hive,
        key: key.into(),
        name: name.into(),
        value,
    }
}

fn scan_tweaks(items: &mut Vec<Item>) {
    const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
    items.push(tweak(
        "tweak:gamedvr",
        Category::Gaming,
        "Xbox Game Bar background recording",
        "Stops Windows recording gameplay in the background, which costs FPS.",
        vec![
            set(Hive::HKCU, r"System\GameConfigStore", "GameDVR_Enabled", 0),
            set(
                Hive::HKCU,
                r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                "AppCaptureEnabled",
                0,
            ),
        ],
    ));
    items.push(tweak(
        "tweak:ads",
        Category::Windows,
        "Suggested apps and silent installs",
        "Stops Windows quietly installing promoted apps and showing suggestions.",
        vec![
            set(Hive::HKCU, CDM, "SilentInstalledAppsEnabled", 0),
            set(Hive::HKCU, CDM, "SystemPaneSuggestionsEnabled", 0),
            set(Hive::HKCU, CDM, "SoftLandingEnabled", 0),
            set(Hive::HKCU, CDM, "SubscribedContent-338388Enabled", 0),
            set(Hive::HKCU, CDM, "SubscribedContent-338389Enabled", 0),
            set(Hive::HKCU, CDM, "SubscribedContent-353694Enabled", 0),
        ],
    ));
    items.push(tweak(
        "tweak:websearch",
        Category::Windows,
        "Web results in Start search",
        "Start menu search stays local: faster, and no Bing results.",
        vec![set(
            Hive::HKCU,
            r"Software\Policies\Microsoft\Windows\Explorer",
            "DisableSearchBoxSuggestions",
            1,
        )],
    ));
    items.push(tweak(
        "tweak:bgapps",
        Category::Windows,
        "Store apps running in the background",
        "Store apps stop running when closed. Desktop apps are not affected.",
        vec![set(
            Hive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
            "GlobalUserDisabled",
            1,
        )],
    ));
}

fn game_folders() -> Vec<String> {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let mut paths = vec![
        format!(r"{}\Roblox", env("LOCALAPPDATA")),
        format!(r"{}\PrismLauncher", env("APPDATA")),
        format!(r"{}\.minecraft", env("APPDATA")),
        r"C:\Program Files (x86)\Steam\steamapps".to_string(),
        r"C:\Program Files\Netease\MuMuPlayer".to_string(),
        r"C:\Program Files\Netease\MuMuPlayerGlobal-12.0".to_string(),
    ];
    // folders of games that are running right now
    let cfg = crate::config::Config::load();
    for p in process::snapshot() {
        if crate::config::any_matches(&cfg.games, &p.name)
            && p.name != "javaw"
            && let Some(dir) = process::image_path(p.pid)
                .and_then(|e| PathBuf::from(e).parent().map(|d| d.display().to_string()))
        {
            paths.push(dir);
        }
    }
    paths.sort();
    paths.dedup();
    paths.retain(|p| std::path::Path::new(p).exists());
    paths
}

fn scan_defender(items: &mut Vec<Item>) {
    let paths = game_folders();
    if paths.is_empty() {
        return;
    }
    let current = system::powershell("(Get-MpPreference).ExclusionPath -join \"`n\"")
        .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
        .unwrap_or_default();
    let optimized = paths
        .iter()
        .all(|p| current.lines().any(|l| l.trim() == p.to_ascii_lowercase()));
    items.push(Item {
        id: "defender:games".into(),
        category: Category::Gaming,
        title: "Skip Defender scans in game folders".into(),
        detail: paths.join("\n"),
        recommended: true,
        optimized,
        kind: Kind::DefenderExclusions { paths },
    });
}

// ---------------------------------------------------------------- applying

fn write_dword(hive: Hive, key: &str, name: &str, value: Option<u32>) -> anyhow::Result<()> {
    let (k, _) = hive.key().create_subkey(key)?;
    match value {
        Some(v) => k.set_value(name, &v)?,
        None => {
            let _ = k.delete_value(name);
        }
    }
    Ok(())
}

fn write_approved(hive: Hive, key: &str, name: &str, bytes: Option<Vec<u8>>) -> anyhow::Result<()> {
    let (k, _) = hive.key().create_subkey(key)?;
    match bytes {
        Some(b) => k.set_raw_value(
            name,
            &winreg::RegValue {
                bytes: b.into(),
                vtype: REG_BINARY,
            },
        )?,
        None => {
            let _ = k.delete_value(name);
        }
    }
    Ok(())
}

fn ps_quote_list(paths: &[String]) -> String {
    paths
        .iter()
        .map(|p| format!("'{}'", p.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",")
}

/// Switch an item to its debloated state and record how to undo it.
pub fn optimize(item: &Item, backup: &mut Backup) -> anyhow::Result<()> {
    let undo = match &item.kind {
        Kind::Startup {
            hive,
            approved_key,
            name,
        } => {
            let old = hive
                .key()
                .open_subkey(approved_key)
                .ok()
                .and_then(|k| k.get_raw_value(name).ok())
                .map(|v| v.bytes.to_vec());
            let mut off = vec![3u8, 0, 0, 0];
            off.extend_from_slice(&[0u8; 8]);
            write_approved(*hive, approved_key, name, Some(off))?;
            Undo::Approved {
                hive: *hive,
                key: approved_key.clone(),
                name: name.clone(),
                old,
            }
        }
        Kind::Task { path } => {
            anyhow::ensure!(
                system::run_ok("schtasks.exe", &["/Change", "/TN", path, "/Disable"]),
                "schtasks refused"
            );
            Undo::Task { path: path.clone() }
        }
        Kind::Service { name } => {
            let (start, delayed, _) =
                service_start(name).ok_or_else(|| anyhow::anyhow!("service not found"))?;
            anyhow::ensure!(
                system::run_ok("sc.exe", &["config", name, "start=", "demand"]),
                "sc refused"
            );
            Undo::Service {
                name: name.clone(),
                start,
                delayed,
            }
        }
        Kind::Dwords { sets } => {
            let mut recorded = Vec::new();
            for s in sets {
                let old = dword(s.hive, &s.key, &s.name);
                write_dword(s.hive, &s.key, &s.name, Some(s.value))?;
                recorded.push((s.clone(), old));
            }
            Undo::Dwords { sets: recorded }
        }
        Kind::DefenderExclusions { paths } => {
            let out = system::powershell(&format!(
                "Add-MpPreference -ExclusionPath {}",
                ps_quote_list(paths)
            ));
            anyhow::ensure!(
                out.is_some_and(|o| o.status.success()),
                "Defender refused the exclusion"
            );
            Undo::Defender {
                paths: paths.clone(),
            }
        }
    };
    // keep the oldest record: that is the true original
    if backup.find(&item.id).is_none() {
        backup.changes.push(Change {
            id: item.id.clone(),
            title: item.title.clone(),
            undo,
        });
    }
    backup.save();
    Ok(())
}

/// Put an item back: exact previous value from the backup, or Windows' default.
pub fn revert(item: &Item, backup: &mut Backup) -> anyhow::Result<()> {
    if let Some(i) = backup.changes.iter().position(|c| c.id == item.id) {
        let change = backup.changes.remove(i);
        apply_undo(&change.undo)?;
    } else {
        let fallback = match &item.kind {
            Kind::Startup {
                hive,
                approved_key,
                name,
            } => Undo::Approved {
                hive: *hive,
                key: approved_key.clone(),
                name: name.clone(),
                old: Some(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            },
            Kind::Task { path } => Undo::Task { path: path.clone() },
            Kind::Service { name } => Undo::Service {
                name: name.clone(),
                start: 2,
                delayed: false,
            },
            Kind::Dwords { sets } => Undo::Dwords {
                sets: sets.iter().map(|s| (s.clone(), None)).collect(),
            },
            Kind::DefenderExclusions { paths } => Undo::Defender {
                paths: paths.clone(),
            },
        };
        apply_undo(&fallback)?;
    }
    backup.save();
    Ok(())
}

pub fn apply_undo(undo: &Undo) -> anyhow::Result<()> {
    match undo {
        Undo::Approved {
            hive,
            key,
            name,
            old,
        } => write_approved(*hive, key, name, old.clone()),
        Undo::Task { path } => {
            anyhow::ensure!(
                system::run_ok("schtasks.exe", &["/Change", "/TN", path, "/Enable"]),
                "schtasks refused"
            );
            Ok(())
        }
        Undo::Service {
            name,
            start,
            delayed,
        } => {
            let mode = match (start, delayed) {
                (2, true) => "delayed-auto",
                (2, false) => "auto",
                _ => "demand",
            };
            anyhow::ensure!(
                system::run_ok("sc.exe", &["config", name, "start=", mode]),
                "sc refused"
            );
            Ok(())
        }
        Undo::Dwords { sets } => {
            for (s, old) in sets {
                write_dword(s.hive, &s.key, &s.name, *old)?;
            }
            Ok(())
        }
        Undo::Defender { paths } => {
            system::powershell(&format!(
                "Remove-MpPreference -ExclusionPath {}",
                ps_quote_list(paths)
            ));
            Ok(())
        }
    }
}

/// Undo every recorded change, including ones whose item no longer shows up in a scan.
pub fn undo_all(backup: &mut Backup) -> (usize, usize) {
    let (mut ok, mut failed) = (0, 0);
    for c in std::mem::take(&mut backup.changes) {
        if apply_undo(&c.undo).is_ok() {
            ok += 1;
        } else {
            failed += 1;
            backup.changes.push(c);
        }
    }
    backup.save();
    (ok, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noisy_names() {
        assert!(looks_noisy("BraveSoftware Update"));
        assert!(looks_noisy("MicrosoftEdgeAutoLaunch_ABC"));
        assert!(!looks_noisy("UniKey"));
    }

    #[test]
    fn backup_round_trips() {
        let b = Backup {
            changes: vec![Change {
                id: "x".into(),
                title: "X".into(),
                undo: Undo::Approved {
                    hive: Hive::HKCU,
                    key: "k".into(),
                    name: "n".into(),
                    old: None,
                },
            }],
        };
        let back: Backup = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back.changes[0].undo, b.changes[0].undo);
    }
}
