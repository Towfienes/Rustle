// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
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
    Privacy,
    Windows,
    Gaming,
}

impl Category {
    pub fn title(self) -> &'static str {
        match self {
            Category::Startup => "Startup apps",
            Category::Tasks => "Background updaters",
            Category::Services => "Auto-start services",
            Category::Privacy => "Privacy and telemetry",
            Category::Windows => "Ads and nags",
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
    /// What the PC needs it for (battery, mouse, typing...). Such an item is never switched
    /// off by Rustle; if it is off already, Rustle offers to switch it back on.
    pub needed: Option<&'static str>,
}

/// Software the PC relies on, by a piece of its name or path (lower case), with what it is
/// for. Learned the hard way: "GHelper" looked like a junk "helper" and Debloat switched off
/// the tool that runs an ASUS laptop's battery and fans.
const NEEDED: &[(&str, &str)] = &[
    // battery, fans, performance modes: the laptop maker's control tools
    ("ghelper", "battery and fan control"),
    ("g-helper", "battery and fan control"),
    ("armoury", "battery and fan control"),
    ("asusoptimization", "battery and fan control"),
    ("asus system control", "battery and fan control"),
    ("asussystemanalysis", "battery and fan control"),
    ("myasus", "battery and fan control"),
    ("atkex", "battery and fan control"),
    ("lenovo vantage", "battery and fan control"),
    ("lenovovantage", "battery and fan control"),
    ("legion", "battery and fan control"),
    ("dell power", "battery and fan control"),
    ("alienware", "battery and fan control"),
    ("omen command", "battery and fan control"),
    ("omencommand", "battery and fan control"),
    ("msi center", "battery and fan control"),
    ("dragon center", "battery and fan control"),
    ("throttlestop", "battery and fan control"),
    ("fancontrol", "battery and fan control"),
    ("fan control", "battery and fan control"),
    ("battery", "battery and fan control"),
    ("charge", "battery and fan control"),
    ("charging", "battery and fan control"),
    // keyboard, mouse, headset, touchpad, pen
    ("logitech", "your mouse and keyboard"),
    ("lghub", "your mouse and keyboard"),
    ("logi options", "your mouse and keyboard"),
    ("razer synapse", "your mouse and keyboard"),
    ("razer central", "your mouse and keyboard"),
    ("synapse", "your mouse and keyboard"),
    ("corsair", "your mouse and keyboard"),
    ("icue", "your mouse and keyboard"),
    ("steelseries", "your mouse and keyboard"),
    ("hyperx", "your mouse and keyboard"),
    ("ngenuity", "your mouse and keyboard"),
    ("mchose", "your mouse and keyboard"),
    ("wooting", "your mouse and keyboard"),
    ("roccat", "your mouse and keyboard"),
    ("synaptics", "the touchpad"),
    ("elantech", "the touchpad"),
    ("etdctrl", "the touchpad"),
    ("wacom", "the pen tablet"),
    // sound
    ("realtek", "sound"),
    ("rtkaud", "sound"),
    ("nahimic", "sound"),
    ("dolby", "sound"),
    ("maxxaudio", "sound"),
    ("waves", "sound"),
    ("sonic studio", "sound"),
    ("voicemeeter", "sound"),
    // typing
    ("unikey", "Vietnamese typing"),
    ("evkey", "Vietnamese typing"),
    ("openkey", "Vietnamese typing"),
    // sign-in and security
    ("authenticator", "signing in"),
    ("windows hello", "signing in"),
    ("biometric", "signing in"),
    ("fingerprint", "signing in"),
    ("securityhealth", "Windows Security"),
    ("malwarebytes", "virus protection"),
    ("kaspersky", "virus protection"),
    ("bitdefender", "virus protection"),
    ("avast", "virus protection"),
    ("norton", "virus protection"),
];

/// The user's own choices: Rustle never suggests switching these off and no preset takes
/// them, but a hand-flipped switch is respected (a VPN you start yourself is fine).
const PERSONAL: &[&str] = &[
    "vpn",
    "wireguard",
    "tailscale",
    "zerotier",
    "swifttunnel",
    "warp",
    "bitwarden",
    "1password",
    "keepass",
    "dashlane",
    "onedrive",
    "dropbox",
    "google drive",
    "googledrivefs",
    "icloud",
    "syncthing",
    "backup",
];

/// Background update tasks Rustle knows are safe to switch off: each app still updates itself
/// when you open it. Only these are ever suggested; a task that merely looks like one is shown
/// as unknown and left for the user to decide.
const KNOWN_TASKS: &[&str] = &[
    "googleupdate",
    "googleupdater",
    "microsoftedgeupdate",
    "bravesoftwareupdate",
    "nvdriverupdatecheck",
    "nvidia app selfupdate",
    "amd install manager",
    "asus update checker",
    "adobe acrobat update",
    "opera scheduled autoupdate",
    "opera gx scheduled autoupdate",
    "firefox background update",
    "windhawkupdatetask",
];

/// Startup entries Rustle knows nobody needs at sign-in (the app still opens when started).
const KNOWN_STARTUP: &[&str] = &[
    "microsoftedgeautolaunch",
    "microsoftcopilotautolaunch",
    "ituneshelper",
    "startauep",
    "bravesoftware update",
    "googleupdate",
    "googleupdater",
    "adobearm",
    "adobeaamupdater",
    "jusched",
    "opera browser assistant",
];

fn known(list: &[&str], title: &str, detail: &str) -> bool {
    let text = format!("{title} {detail}").to_ascii_lowercase();
    list.iter().any(|k| text.contains(k))
}

/// A background task Rustle found by its name but cannot vouch for: shown, never suggested.
pub fn unknown(item: &Item) -> bool {
    item.category == Category::Tasks
        && !item.recommended
        && item.needed.is_none()
        && !personal(&item.title, &item.detail)
}

/// A VPN, password manager or file sync: never suggested off.
pub fn personal(title: &str, detail: &str) -> bool {
    let text = format!("{title} {detail}").to_ascii_lowercase();
    PERSONAL.iter().any(|p| text.contains(p))
}

/// Why the PC needs the program behind `title` / `detail` (a startup command, task path or
/// service name), or None. An updater stays fair game ("ASUS Update Checker", "LGHUB
/// Updater"): the tool works without it. Battery and charging tools never are.
pub fn needed_for(title: &str, detail: &str) -> Option<&'static str> {
    let text = format!("{title} {detail}").to_ascii_lowercase();
    let (_, why) = NEEDED.iter().find(|(p, _)| text.contains(p))?;
    let updater = title.to_ascii_lowercase().contains("update");
    (!updater || *why == "battery and fan control").then_some(*why)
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
    /// Each Apply, newest last (at most 10): what it switched, and the PC before and after.
    #[serde(default)]
    pub applies: Vec<ApplyRecord>,
}

/// What can be measured about the PC, before an Apply and after it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Vitals {
    pub at: u64,
    pub processes: usize,
    pub ram_used_gb: f64,
    pub startup_on: usize,
    /// When Windows last started (unix seconds), and how long that start took (ms) by
    /// Windows' own boot log; None where it could not be read.
    pub booted_at: u64,
    pub boot_ms: Option<u64>,
    /// Health: connected network adapters, Windows Audio running, sign-in services allowed.
    pub adapters_up: Option<u32>,
    pub audio_running: Option<bool>,
    pub sign_in_ok: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApplyRecord {
    pub at: u64,
    /// Ids switched off, and switched back on.
    pub off: Vec<String>,
    pub on: Vec<String>,
    pub before: Vitals,
    pub after: Option<Vitals>,
    /// Measured once after the next restart.
    #[serde(default)]
    pub after_boot: Option<Vitals>,
}

impl ApplyRecord {
    /// The latest measurement after this Apply.
    pub fn latest(&self) -> Option<&Vitals> {
        self.after_boot.as_ref().or(self.after.as_ref())
    }
}

/// What broke since `before`, in plain words. Only what Rustle can see and could have caused.
pub fn problems(before: &Vitals, now: &Vitals) -> Vec<String> {
    let mut out = Vec::new();
    if !now.sign_in_ok {
        out.push("A Windows sign-in service (PIN, Windows Hello) is switched off".to_string());
    }
    if before.adapters_up.unwrap_or(0) > 0 && now.adapters_up == Some(0) {
        out.push("No network adapter is connected, and one was before".to_string());
    }
    if before.audio_running == Some(true) && now.audio_running == Some(false) {
        out.push("Windows Audio is not running, and it was before".to_string());
    }
    out
}

/// Services Windows needs to sign you in: Rustle reports it if any is disabled.
const SIGN_IN_SERVICES: &[&str] = &["NgcSvc", "NgcCtnrSvc", "VaultSvc", "KeyIso", "WbioSrvc"];

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Measure the PC now. Takes about a second (one PowerShell call).
pub fn vitals() -> Vitals {
    let script = "$e = Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-Diagnostics-Performance/Operational'; Id=100} -MaxEvents 1 -ErrorAction SilentlyContinue; \
         $b = $null; if ($e) { $b = ([xml]$e.ToXml()).Event.EventData.Data | Where-Object Name -eq 'BootTime' | ForEach-Object { [long]$_.'#text' } }; \
         $a = @(Get-NetAdapter -Physical -ErrorAction SilentlyContinue | Where-Object Status -eq 'Up').Count; \
         $s = (Get-Service Audiosrv -ErrorAction SilentlyContinue).Status -eq 'Running'; \
         $t = ([DateTimeOffset](Get-CimInstance Win32_OperatingSystem).LastBootUpTime).ToUnixTimeSeconds(); \
         @{boot=$b; adapters=$a; audio=$s; booted=$t} | ConvertTo-Json -Compress";
    let v: serde_json::Value = system::powershell(script)
        .and_then(|o| {
            serde_json::from_slice(String::from_utf8_lossy(&o.stdout).trim().as_bytes()).ok()
        })
        .unwrap_or_default();
    let mem = crate::sys::memory::info();
    Vitals {
        at: now_secs(),
        processes: process::snapshot().len(),
        ram_used_gb: mem.total_gb - mem.free_gb,
        startup_on: startup_items().iter().filter(|i| !i.optimized).count(),
        booted_at: v["booted"].as_u64().unwrap_or(0),
        boot_ms: v["boot"].as_u64(),
        adapters_up: v["adapters"].as_u64().map(|n| n as u32),
        audio_running: v["audio"].as_bool(),
        sign_in_ok: SIGN_IN_SERVICES
            .iter()
            .all(|s| service_start(s).is_none_or(|(start, _, _)| start != 4)),
    }
}

impl Backup {
    /// Remember one Apply; keeps the last 10.
    pub fn record_apply(&mut self, record: ApplyRecord) {
        self.applies.push(record);
        let extra = self.applies.len().saturating_sub(10);
        self.applies.drain(..extra);
    }
}

/// After a restart that came after the last Apply, measure once more. Returns what broke.
pub fn check_after_boot() -> Vec<String> {
    let mut b = Backup::load();
    let Some(last) = b.applies.last() else {
        return Vec::new();
    };
    if last.after_boot.is_some() {
        return Vec::new();
    }
    let now = vitals();
    if now.booted_at <= last.at {
        return Vec::new();
    }
    let found = problems(&last.before, &now);
    if let Some(last) = b.applies.last_mut() {
        last.after_boot = Some(now);
    }
    b.save();
    found
}

/// Put back what the last Apply changed: its switched-off items from their recorded values,
/// its switched-on items off again. `items` is a fresh scan.
pub fn undo_last(items: &[Item], backup: &mut Backup) -> (usize, usize) {
    let Some(last) = backup.applies.pop() else {
        return (0, 0);
    };
    let (mut ok, mut failed) = (0, 0);
    for id in &last.off {
        let r = match backup.changes.iter().position(|c| &c.id == id) {
            Some(i) => {
                let c = backup.changes.remove(i);
                apply_undo(&c.undo)
            }
            None => match items.iter().find(|i| &i.id == id) {
                Some(item) => revert(item, backup),
                None => Ok(()),
            },
        };
        if r.is_ok() { ok += 1 } else { failed += 1 }
    }
    for id in &last.on {
        if let Some(item) = items.iter().find(|i| &i.id == id) {
            if optimize(item, backup).is_ok() {
                ok += 1
            } else {
                failed += 1
            }
        }
    }
    backup.save();
    (ok, failed)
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

pub fn looks_noisy(s: &str) -> bool {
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
            let needed = needed_for(&name, &cmd);
            items.push(Item {
                id: format!("startup:{hive:?}:{approved}:{name}"),
                category: Category::Startup,
                title: name.clone(),
                detail: cmd.trim_matches('"').to_string(),
                recommended: needed.is_none()
                    && !personal(&name, &cmd)
                    && known(KNOWN_STARTUP, &name, &cmd),
                optimized: approved_disabled(hive, &approved, &name),
                needed,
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
            let needed = needed_for(&name, &e.path().display().to_string());
            items.push(Item {
                id: format!("startup:{hive:?}:{approved}:{name}"),
                category: Category::Startup,
                title: name.trim_end_matches(".lnk").to_string(),
                detail: e.path().display().to_string(),
                recommended: needed.is_none()
                    && !personal(&name, &e.path().display().to_string())
                    && known(KNOWN_STARTUP, &name, &e.path().display().to_string()),
                optimized: approved_disabled(hive, &approved, &name),
                needed,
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
            recommended: needed_for(name, &path).is_none()
                && !personal(name, &path)
                && known(KNOWN_TASKS, name, &path),
            optimized: t["State"].as_i64() == Some(1),
            needed: needed_for(name, &path),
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
                needed: None,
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
        // Advanced tweaks with a real cost are never suggested, only offered
        recommended: in_preset(id, Preset::Gaming),
        optimized,
        kind: Kind::Dwords { sets },
        needed: None,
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
    // From Chris Titus Tech's WinUtil (MIT): the registry-only tweaks, each one undoable.
    const POL: &str = r"SOFTWARE\Policies\Microsoft\Windows";
    let lm = Hive::HKLM;
    let cu = Hive::HKCU;
    items.push(tweak(
        "tweak:telemetry",
        Category::Privacy,
        "Telemetry and ad ID",
        "Windows sends the least diagnostic data, and apps stop getting an advertising ID.",
        vec![
            set(lm, &format!(r"{POL}\DataCollection"), "AllowTelemetry", 0),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                "Enabled",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Privacy",
                "TailoredExperiencesWithDiagnosticDataEnabled",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\Siuf\Rules",
                "NumberOfSIUFInPeriod",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitInkCollection",
                1,
            ),
            set(
                cu,
                r"Software\Microsoft\InputPersonalization",
                "RestrictImplicitTextCollection",
                1,
            ),
        ],
    ));
    items.push(tweak(
        "tweak:activity",
        Category::Privacy,
        "Activity history",
        "Windows stops keeping and uploading a timeline of what you opened.",
        vec![
            set(lm, &format!(r"{POL}\System"), "EnableActivityFeed", 0),
            set(lm, &format!(r"{POL}\System"), "PublishUserActivities", 0),
            set(lm, &format!(r"{POL}\System"), "UploadUserActivities", 0),
        ],
    ));
    items.push(tweak(
        "tweak:copilot",
        Category::Privacy,
        "Copilot and Recall",
        "Turned off by policy, not removed: one switch brings them back.",
        vec![
            set(
                cu,
                r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                "TurnOffWindowsCopilot",
                1,
            ),
            set(
                lm,
                &format!(r"{POL}\WindowsCopilot"),
                "TurnOffWindowsCopilot",
                1,
            ),
            set(lm, &format!(r"{POL}\WindowsAI"), "DisableAIDataAnalysis", 1),
        ],
    ));
    items.push(tweak(
        "tweak:consumer",
        Category::Windows,
        "Apps Windows installs on its own",
        "No more Candy Crush and friends appearing in Start after updates.",
        vec![set(
            lm,
            &format!(r"{POL}\CloudContent"),
            "DisableWindowsConsumerFeatures",
            1,
        )],
    ));
    items.push(tweak(
        "tweak:startrecs",
        Category::Windows,
        "Ads in Start and on the lock screen",
        "Start stops recommending apps, and the lock screen stops showing tips and promotions.",
        vec![
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "Start_IrisRecommendations",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "Start_AccountNotifications",
                0,
            ),
            set(cu, CDM, "RotatingLockScreenOverlayEnabled", 0),
            set(cu, CDM, "SubscribedContent-338387Enabled", 0),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
                0,
            ),
        ],
    ));
    items.push(tweak(
        "tweak:widgets",
        Category::Windows,
        "Widgets and news",
        "The news board on the taskbar goes away, and so does the process behind it.",
        vec![set(
            lm,
            r"SOFTWARE\Policies\Microsoft\Dsh",
            "AllowNewsAndInterests",
            0,
        )],
    ));
    items.push(tweak(
        "tweak:endtask",
        Category::Windows,
        "End task on the taskbar",
        "Right-click a stuck app on the taskbar and close it there. Adds a button; takes nothing away.",
        vec![set(cu, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", "TaskbarEndTask", 1)],
    ));
    items.push(tweak(
        "tweak:wpbt",
        Category::Windows,
        "Programs hidden in the firmware",
        "Stops some PC makers' firmware from installing their software into Windows by itself.",
        vec![set(
            lm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager",
            "DisableWpbtExecution",
            1,
        )],
    ));
    items.push(tweak(
        "tweak:coinstallers",
        Category::Windows,
        "Apps that come with plugged-in devices",
        "A new mouse or headset no longer installs its maker's app on its own. Drivers still install.",
        vec![set(lm, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Device Installer", "DisableCoInstallers", 1)],
    ));
    items.push(tweak(
        "tweak:delivery",
        Category::Windows,
        "Sharing updates with other PCs",
        "Your upload stops being used to send Windows updates to strangers on the internet.",
        vec![set(
            lm,
            &format!(r"{POL}\DeliveryOptimization"),
            "DODownloadMode",
            0,
        )],
    ));
    items.push(tweak(
        "tweak:gamemode",
        Category::Gaming,
        "Windows Game Mode",
        "On: Windows gives the game priority and holds back updates while you play.",
        vec![
            set(cu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1),
            set(cu, r"Software\Microsoft\GameBar", "AllowAutoGameMode", 1),
        ],
    ));
    items.push(tweak(
        "tweak:visualfx",
        Category::Gaming,
        "Animations for speed",
        "Windows drops fades and shadows for speed. Things look plainer; you can switch it back.",
        vec![set(
            cu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
            "VisualFXSetting",
            2,
        )],
    ));

    // From Raphire's Win11Debloat (MIT): the leftovers WinUtil's list does not cover.
    let adv = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    items.push(tweak(
        "tweak:moreads",
        Category::Windows,
        "More tips and offers",
        "No more \"finish setting up\" nags, Microsoft 365 offers in Settings, suggestion pop-ups or OneDrive ads in File Explorer.",
        vec![
            set(cu, CDM, "SubscribedContent-310093Enabled", 0),
            set(cu, CDM, "SubscribedContent-338393Enabled", 0),
            set(cu, CDM, "SubscribedContent-353696Enabled", 0),
            set(cu, CDM, "SubscribedContent-353698Enabled", 0),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested",
                "Enabled",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\SystemSettings\AccountNotifications",
                "EnableAccountNotifications",
                0,
            ),
            set(cu, adv, "ShowSyncProviderNotifications", 0),
            set(
                lm,
                &format!(r"{POL}\CloudContent"),
                "DisableConsumerAccountStateContent",
                1,
            ),
        ],
    ));
    const EDGE: &str = r"SOFTWARE\Policies\Microsoft\Edge";
    items.push(tweak(
        "tweak:edgeads",
        Category::Windows,
        "Ads and nags in Edge",
        "No shopping pop-ups, Rewards, sponsored news or \"make Edge your default\" prompts. Edge then says it is managed by your organization: that is these settings.",
        vec![
            set(lm, EDGE, "EdgeShoppingAssistantEnabled", 0),
            set(lm, EDGE, "ShowMicrosoftRewards", 0),
            set(lm, EDGE, "ShowRecommendationsEnabled", 0),
            set(lm, EDGE, "SpotlightExperiencesAndRecommendationsEnabled", 0),
            set(lm, EDGE, "NewTabPageContentEnabled", 0),
            set(lm, EDGE, "HideFirstRunExperience", 1),
            set(lm, EDGE, "DefaultBrowserSettingsCampaignEnabled", 0),
            set(lm, EDGE, "WalletDonationEnabled", 0),
            set(lm, EDGE, "ShowAcrobatSubscriptionButton", 0),
        ],
    ));
    // online speech stays: Windows voice typing (Win+H) needs it
    items.push(tweak(
        "tweak:typing",
        Category::Privacy,
        "Typing, contacts and Edge diagnostics",
        "What you type, your contacts and your Edge browsing stop being sent to Microsoft to train its services.",
        vec![
            set(cu, r"Software\Microsoft\Input\TIPC", "Enabled", 0),
            set(
                cu,
                r"Software\Microsoft\InputPersonalization\TrainedDataStore",
                "HarvestContacts",
                0,
            ),
            set(lm, EDGE, "DiagnosticData", 0),
            set(lm, EDGE, "PersonalizationReportingEnabled", 0),
        ],
    ));

    // Advanced: each one is a trade, explained, and no preset takes it.
    items.push(tweak(
        "tweak:faststartup",
        Category::Windows,
        "Fast Startup off",
        "Shut down really shuts down, so driver and update problems clear without a restart. Starting from off takes a few seconds longer.",
        vec![set(
            lm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
            0,
        )],
    ));
    items.push(tweak(
        "tweak:startupdelay",
        Category::Windows,
        "Startup apps without the wait",
        "Apps that start with Windows open at once instead of after a pause. The first seconds after sign-in get busier.",
        vec![
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "Startupdelayinmsec",
                0,
            ),
            set(
                cu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "WaitForIdleState",
                0,
            ),
        ],
    ));
    items.push(tweak(
        "tweak:hags",
        Category::Gaming,
        "Hardware GPU scheduling",
        "The graphics card plans its own work: smoother in many games, worse in a few. Works after a restart, on recent GPUs only.",
        vec![set(
            lm,
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
            2,
        )],
    ));
    items.push(tweak(
        "tweak:location",
        Category::Privacy,
        "Location",
        "Windows and apps stop using where you are. Weather, maps, Find my device and setting the time zone by itself stop working.",
        vec![set(
            lm,
            &format!(r"{POL}\LocationAndSensors"),
            "DisableLocation",
            1,
        )],
    ));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Recommended,
    Gaming,
    Minimal,
}

/// The few changes nobody misses (WinUtil's Minimal, plus web search in Start).
const MINIMAL: &[&str] = &[
    "tweak:ads",
    "tweak:consumer",
    "tweak:websearch",
    "tweak:endtask",
    "tweak:wpbt",
];
/// Safe for everyone: privacy, ads, nags (WinUtil's Standard, minus its temp cleanup).
const RECOMMENDED: &[&str] = &[
    "tweak:moreads",
    "tweak:edgeads",
    "tweak:typing",
    "tweak:telemetry",
    "tweak:activity",
    "tweak:copilot",
    "tweak:startrecs",
    "tweak:widgets",
    "tweak:coinstallers",
    "tweak:delivery",
];
/// Recommended plus what helps games.
const GAMING: &[&str] = &[
    "tweak:gamedvr",
    "tweak:bgapps",
    "tweak:gamemode",
    "tweak:visualfx",
];
/// Changes how the PC looks or behaves, not only what it sends or shows.
const ADVANCED: &[&str] = &[
    "tweak:visualfx",
    "tweak:bgapps",
    "tweak:faststartup",
    "tweak:startupdelay",
    "tweak:hags",
    "tweak:location",
];

pub fn in_preset(id: &str, p: Preset) -> bool {
    let minimal = MINIMAL.contains(&id);
    let recommended = minimal || RECOMMENDED.contains(&id);
    match p {
        Preset::Minimal => minimal,
        Preset::Recommended => recommended,
        Preset::Gaming => recommended || GAMING.contains(&id),
    }
}

/// Whether a preset switches an item off. Presets only add: they never switch anything back on,
/// and they leave startup apps (their own page) and services (advanced) alone; the only items
/// they take beyond the named tweaks are background updaters already marked recommended.
pub fn preset_picks(item: &Item, p: Preset) -> bool {
    if item.needed.is_some() {
        return false;
    }
    in_preset(&item.id, p)
        || (p != Preset::Minimal
            && item.recommended
            && item.category == Category::Tasks
            // only updaters: a task can also be how a tool you rely on starts (G-Helper)
            && item.title.to_ascii_lowercase().contains("update"))
}

/// A readable name for a task or entry: drops the user SID Windows glues into per-user task
/// names and any {GUID}. "BraveSoftwareUpdateTaskUserS-1-5-21-1-2-3-1001Core" ->
/// "BraveSoftwareUpdateTask Core".
pub fn friendly(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while !rest.is_empty() {
        if let Some(sid) = rest.strip_prefix("S-1-5-") {
            let skip = sid
                .find(|c: char| !(c.is_ascii_digit() || c == '-'))
                .unwrap_or(sid.len());
            if let Some(cut) = out.strip_suffix("User") {
                out.truncate(cut.len());
            }
            out.push(' ');
            rest = &sid[skip..];
        } else if rest.starts_with('{')
            && let Some(end) = rest.find('}')
        {
            rest = &rest[end + 1..];
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.trim().trim_end_matches('_').trim().to_string()
}

/// What Apply would do: items to switch off and items to switch back on, given the wanted
/// state per id (missing = leave as it is).
pub fn plan<'a>(
    items: &'a [Item],
    want: &std::collections::HashMap<String, bool>,
) -> (Vec<&'a Item>, Vec<&'a Item>) {
    let changed = |i: &&Item| want.get(&i.id).is_some_and(|w| *w != i.optimized);
    let off = items
        .iter()
        .filter(changed)
        .filter(|i| !i.optimized)
        .collect();
    let on = items
        .iter()
        .filter(changed)
        .filter(|i| i.optimized)
        .collect();
    (off, on)
}

/// Safe changes only change what Windows sends or shows; advanced ones change how it runs.
pub fn is_advanced(item: &Item) -> bool {
    matches!(item.category, Category::Services) || ADVANCED.contains(&item.id.as_str())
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
        needed: None,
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
    // the last line of defence, whatever the page or a preset asked for
    if let Some(why) = item.needed {
        anyhow::bail!("{} is needed for {why}", item.title);
    }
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
            applies: vec![],
        };
        let back: Backup = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back.changes[0].undo, b.changes[0].undo);
        // a backup written before Apply records existed still loads
        let old: Backup = serde_json::from_str(r#"{"changes":[]}"#).unwrap();
        assert!(old.applies.is_empty());
    }

    #[test]
    fn only_known_updaters_and_startup_junk_are_suggested() {
        for t in [
            "BraveSoftwareUpdateTaskUserS-1-5-21-1-2-3-1001Core{85CCEB8D}",
            "NvDriverUpdateCheckDaily_{B2FE1952}",
            "MicrosoftEdgeUpdateTaskMachineUA{8248BE96}",
            "GoogleUpdaterTaskSystem159.0.8140.0{8EBAC1AE}",
            "AMD Install Manager - Check For Updates",
            "ASUS Update Checker 2.0",
        ] {
            assert!(known(KNOWN_TASKS, t, ""), "{t}");
        }
        // looks like an updater by its name, but Rustle cannot vouch for it
        assert!(!known(
            KNOWN_TASKS,
            "ModifyLinkUpdate",
            r"\ModifyLinkUpdate"
        ));
        assert!(!known(KNOWN_TASKS, "GHelper", r"\GHelper"));
        assert!(known(
            KNOWN_STARTUP,
            "MicrosoftEdgeAutoLaunch_2104",
            "msedge.exe"
        ));
        assert!(known(
            KNOWN_STARTUP,
            "iTunesHelper",
            r"C:\iTunes\iTunesHelper.exe"
        ));
        // "watcher" and "daemon" no longer make an app look like junk
        assert!(!known(
            KNOWN_STARTUP,
            "MCHOSE HUB Watcher",
            r"C:\MCHOSE\Hub.exe"
        ));
        assert!(!known(
            KNOWN_STARTUP,
            "Sideloadly Daemon",
            r"C:\Sideloadly\daemon.exe"
        ));
    }

    #[test]
    fn unknown_tasks_are_flagged_not_suggested() {
        let mut t = item("task:\\ModifyLinkUpdate", Category::Tasks, false, false);
        t.title = "ModifyLinkUpdate".into();
        assert!(unknown(&t));
        assert!(!preset_picks(&t, Preset::Gaming));
        t.needed = Some("battery and fan control");
        assert!(!unknown(&t), "needed, not unknown");
    }

    fn vit(adapters: u32, audio: bool, sign_in: bool) -> Vitals {
        Vitals {
            adapters_up: Some(adapters),
            audio_running: Some(audio),
            sign_in_ok: sign_in,
            ..Vitals::default()
        }
    }

    #[test]
    fn problems_name_only_what_broke() {
        let ok = vit(1, true, true);
        assert!(problems(&ok, &ok).is_empty());
        assert_eq!(problems(&ok, &vit(0, true, true)).len(), 1, "network gone");
        assert_eq!(
            problems(&ok, &vit(1, false, true)).len(),
            1,
            "audio stopped"
        );
        assert_eq!(problems(&ok, &vit(1, true, false)).len(), 1, "sign-in off");
        // no network before either: nothing Rustle broke
        assert!(problems(&vit(0, false, true), &vit(0, false, true)).is_empty());
    }

    #[test]
    fn apply_history_keeps_the_last_ten() {
        let mut b = Backup::default();
        for at in 0..15 {
            b.record_apply(ApplyRecord {
                at,
                ..ApplyRecord::default()
            });
        }
        assert_eq!(b.applies.len(), 10);
        assert_eq!(b.applies[0].at, 5);
        assert_eq!(b.applies.last().unwrap().at, 14);
    }

    #[test]
    fn advanced_tweaks_are_in_no_preset() {
        for id in [
            "tweak:faststartup",
            "tweak:startupdelay",
            "tweak:hags",
            "tweak:location",
        ] {
            for p in [Preset::Minimal, Preset::Recommended, Preset::Gaming] {
                assert!(!in_preset(id, p), "{id}");
            }
        }
        assert!(in_preset("tweak:moreads", Preset::Recommended));
        assert!(in_preset("tweak:edgeads", Preset::Recommended));
    }

    #[test]
    fn presets_nest_minimal_recommended_gaming() {
        for id in MINIMAL.iter().chain(RECOMMENDED).chain(GAMING) {
            let m = in_preset(id, Preset::Minimal);
            let r = in_preset(id, Preset::Recommended);
            let g = in_preset(id, Preset::Gaming);
            assert!(!m || r, "{id}: minimal but not recommended");
            assert!(!r || g, "{id}: recommended but not gaming");
        }
        assert!(in_preset("tweak:gamedvr", Preset::Gaming));
        assert!(!in_preset("tweak:gamedvr", Preset::Recommended));
        assert!(
            !in_preset("startup:x", Preset::Gaming),
            "presets never touch startup apps"
        );
    }

    fn item(id: &str, cat: Category, recommended: bool, optimized: bool) -> Item {
        Item {
            id: id.into(),
            category: cat,
            title: id.into(),
            detail: String::new(),
            recommended,
            optimized,
            kind: Kind::Dwords { sets: vec![] },
            needed: None,
        }
    }

    #[test]
    fn presets_leave_startup_and_services_alone() {
        let startup = item("startup:x", Category::Startup, true, false);
        let service = item("svc:x", Category::Services, true, false);
        let mut updater = item("task:x", Category::Tasks, true, false);
        updater.title = "SomethingUpdate".into();
        for p in [Preset::Minimal, Preset::Recommended, Preset::Gaming] {
            assert!(!preset_picks(&startup, p));
            assert!(!preset_picks(&service, p));
        }
        assert!(preset_picks(&updater, Preset::Recommended));
        assert!(!preset_picks(&updater, Preset::Minimal));
    }

    #[test]
    fn plan_only_lists_real_changes() {
        let items = vec![
            item("a", Category::Privacy, false, false),
            item("b", Category::Privacy, false, true),
            item("c", Category::Privacy, false, false),
        ];
        let want = std::collections::HashMap::from([
            ("a".to_string(), true),  // off it goes
            ("b".to_string(), false), // back on
            ("c".to_string(), false), // already as wanted
        ]);
        let (off, on) = plan(&items, &want);
        assert_eq!(off.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(on.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn friendly_names_drop_sids_and_guids() {
        assert_eq!(
            friendly(
                "BraveSoftwareUpdateTaskUserS-1-5-21-2190942408-3868893883-377279308-1001Core"
            ),
            "BraveSoftwareUpdateTask Core"
        );
        assert_eq!(
            friendly(r"\NVIDIA App SelfUpdate_{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}"),
            r"\NVIDIA App SelfUpdate"
        );
        assert_eq!(friendly("GHelper"), "GHelper");
    }

    #[test]
    fn what_the_pc_needs_is_recognised() {
        let battery = Some("battery and fan control");
        // the tasks Debloat once switched off on an ASUS laptop
        assert_eq!(needed_for("GHelper", r"\GHelper"), battery);
        assert_eq!(needed_for("GHelperCharge", r"\GHelperCharge"), battery);
        assert_eq!(
            needed_for("GHelper", r"C:\NLT\App\GHelper.exe"),
            battery,
            "by its path too"
        );
        assert!(needed_for("MCHOSE HUB Watcher", r"C:\MCHOSE\Hub.exe").is_some());
        assert!(needed_for("UniKeyNT", r"C:\UniKey\UniKeyNT.exe").is_some());
        // a VPN or file sync is the user's call: never suggested, never locked
        assert_eq!(
            needed_for("Proton VPN", r"C:\Proton\VPN\ProtonVPN.Launcher.exe"),
            None
        );
        assert!(personal(
            "Proton VPN",
            r"C:\Proton\VPN\ProtonVPN.Launcher.exe"
        ));
        assert!(personal("OneDrive", r#""C:\x\OneDrive.exe" /background"#));
        assert!(!personal("Zalo", r"C:\Zalo\Zalo.exe"));
        // Razer Cortex is a game booster, not a mouse driver
        assert_eq!(
            needed_for("RazerCortex", r"C:\Razer\Cortex\RazerCortex.exe"),
            None
        );
        // updaters and plain apps stay fair game
        assert_eq!(
            needed_for("ASUS Update Checker 2.0", r"\ASUS Update Checker 2.0"),
            None
        );
        assert_eq!(needed_for("LGHUB Updater", r"\LGHUB Updater"), None);
        assert_eq!(
            needed_for("NvDriverUpdateCheckDaily", r"\NvDriverUpdateCheckDaily"),
            None
        );
        assert_eq!(
            needed_for("BraveSoftware Update", r"C:\Brave\update.exe"),
            None
        );
        assert_eq!(
            needed_for("Zalo", r"C:\Users\x\AppData\Local\Programs\Zalo\Zalo.exe"),
            None
        );
        // ...but never one that handles charging
        assert_eq!(
            needed_for("BatteryChargeUpdate", r"\BatteryChargeUpdate"),
            battery
        );
    }

    #[test]
    fn what_the_pc_needs_is_never_switched_off() {
        let mut g = item("task:\\GHelperUpdate", Category::Tasks, true, false);
        g.title = "GHelperUpdate".into();
        g.needed = Some("battery and fan control");
        for p in [Preset::Minimal, Preset::Recommended, Preset::Gaming] {
            assert!(
                !preset_picks(&g, p),
                "no preset takes it, not even as an updater"
            );
        }
        g.kind = Kind::Task {
            path: r"\RustleTestNoSuchTask".into(),
        };
        let mut b = Backup::default();
        let err = optimize(&g, &mut b).unwrap_err().to_string();
        assert!(err.contains("battery"), "{err}");
        assert!(b.changes.is_empty(), "refused before touching anything");
    }

    /// Debloat's own tweaks stay away from signing in, power and drivers.
    #[test]
    fn tweaks_never_touch_sign_in_or_power() {
        let mut items = Vec::new();
        scan_tweaks(&mut items);
        assert!(!items.is_empty());
        const FORBIDDEN: &[&str] = &[
            "passportforwork",
            "biometrics",
            "ngc",
            "credential provider",
            "winlogon",
            "\\lsa",
            "powerschemes",
            "powersettings",
            "battery",
            "\\services\\",
            "class\\{",
            "logon",
            "signin",
        ];
        for i in &items {
            let Kind::Dwords { sets } = &i.kind else {
                continue;
            };
            for s in sets {
                let k = format!("{}\\{}", s.key, s.name).to_ascii_lowercase();
                for f in FORBIDDEN {
                    assert!(!k.contains(f), "{} touches {k}", i.id);
                }
            }
        }
    }

    /// Manual, read-only: what this PC's scan marks as needed, and which of those are off.
    /// `cargo test --release list_needed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn list_needed() {
        for i in scan() {
            let flag = match (i.needed, i.optimized) {
                (Some(_), true) => "OFF BY MISTAKE",
                (Some(_), false) => "kept",
                (None, _) if i.recommended && !i.optimized => "suggested off",
                (None, false) if unknown(&i) => "unknown",
                _ => continue,
            };
            println!(
                "{flag:<15} {:<9?} {:<40} {}",
                i.category,
                friendly(&i.title),
                i.needed.unwrap_or("")
            );
        }
    }

    #[test]
    fn presets_only_take_updater_tasks() {
        let ghelper = item("task:g", Category::Tasks, true, false);
        let mut updater = item("task:u", Category::Tasks, true, false);
        updater.title = "NvDriverUpdateCheckDaily".into();
        assert!(!preset_picks(&ghelper, Preset::Gaming));
        assert!(preset_picks(&updater, Preset::Recommended));
    }
}
