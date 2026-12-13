// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Browser tab sleep through the browsers' own policies (verified on a non-domain PC, see
//! specs/001-smart-rest-modes/research.md). Written to HKCU, so no admin is needed; every
//! previous value is recorded in tab-sleep-backup.json before the first write.
use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

struct Policy {
    browser: &'static str,
    key: &'static str,
    values: &'static [(&'static str, u32)],
    /// Folder under Program Files that shows the browser is installed.
    install_dir: &'static str,
    /// Subkey holding the never-sleep site list.
    exceptions: &'static str,
}

const POLICIES: &[Policy] = &[
    Policy {
        browser: "Chrome",
        key: r"SOFTWARE\Policies\Google\Chrome",
        values: &[
            ("HighEfficiencyModeEnabled", 1),
            ("MemorySaverModeSavings", 1),
        ],
        install_dir: r"Google\Chrome\Application",
        exceptions: "TabDiscardingExceptions",
    },
    Policy {
        browser: "Edge",
        key: r"SOFTWARE\Policies\Microsoft\Edge",
        values: &[("SleepingTabsEnabled", 1), ("SleepingTabsTimeout", 900)],
        install_dir: r"Microsoft\Edge\Application",
        exceptions: "SleepingTabsBlockedForUrls",
    },
    Policy {
        browser: "Brave",
        key: r"SOFTWARE\Policies\BraveSoftware\Brave",
        values: &[
            ("HighEfficiencyModeEnabled", 1),
            ("MemorySaverModeSavings", 1),
        ],
        install_dir: r"BraveSoftware\Brave-Browser\Application",
        exceptions: "TabDiscardingExceptions",
    },
];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Saved {
    key: String,
    name: String,
    /// None: the value did not exist before. A name of "*" marks a list key Rustle created.
    old: Option<u32>,
}

const CREATED_LIST: &str = "*";

fn backup_path() -> std::path::PathBuf {
    crate::config::data_dir().join("tab-sleep-backup.json")
}

fn installed(p: &Policy) -> bool {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|base| std::path::Path::new(&base).join(p.install_dir).exists())
}

pub fn is_on() -> bool {
    backup_path().exists()
}

/// Turn tab sleep on for every installed browser, keeping `never_sleep` sites awake. Returns
/// the browsers it reached.
pub fn enable(never_sleep: &[String]) -> Vec<&'static str> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut saved: Vec<Saved> = std::fs::read_to_string(backup_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut done = Vec::new();
    for p in POLICIES.iter().filter(|p| installed(p)) {
        let Ok((key, _)) = hkcu.create_subkey(p.key) else {
            continue;
        };
        for (name, value) in p.values {
            if !saved.iter().any(|s| s.key == p.key && s.name == *name) {
                saved.push(Saved {
                    key: p.key.into(),
                    name: (*name).into(),
                    old: key.get_value::<u32, _>(name).ok(),
                });
                // record before the change, so a crash right after can still be undone
                crate::engine::status::write_atomic(
                    &backup_path(),
                    &serde_json::to_string_pretty(&saved).unwrap_or_default(),
                );
            }
            let _ = key.set_value(name, value);
        }
        // the never-sleep list: only when the browser has none yet (never touch someone's own)
        let list = format!(r"{}\{}", p.key, p.exceptions);
        if !never_sleep.is_empty() && hkcu.open_subkey(&list).is_err() {
            saved.push(Saved {
                key: list.clone(),
                name: CREATED_LIST.into(),
                old: None,
            });
            crate::engine::status::write_atomic(
                &backup_path(),
                &serde_json::to_string_pretty(&saved).unwrap_or_default(),
            );
            if let Ok((lk, _)) = hkcu.create_subkey(&list) {
                for (i, site) in never_sleep.iter().enumerate() {
                    let _ = lk.set_value((i + 1).to_string(), site);
                }
            }
        }
        done.push(p.browser);
    }
    done
}

/// Put every recorded value back the way it was.
pub fn disable() {
    let Some(saved) = std::fs::read_to_string(backup_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Saved>>(&t).ok())
    else {
        return;
    };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for s in &saved {
        if s.name == CREATED_LIST {
            let _ = hkcu.delete_subkey_all(&s.key);
            continue;
        }
        if let Ok(key) = hkcu.open_subkey_with_flags(&s.key, KEY_READ | KEY_WRITE) {
            let _ = match s.old {
                Some(v) => key.set_value(&s.name, &v),
                None => key.delete_value(&s.name),
            };
        }
    }
    let _ = std::fs::remove_file(backup_path());
}

/// Open a browser's own performance settings, for people who would rather switch it there.
pub fn open_settings(browser: &str) {
    let (exe, page) = match browser {
        "Edge" => ("msedge", "edge://settings/system"),
        _ => ("chrome", "chrome://settings/performance"),
    };
    // `start` finds the browser through App Paths, so no install path is guessed
    let _ = crate::sys::system::run("cmd.exe", &["/c", "start", "", exe, page]);
}
