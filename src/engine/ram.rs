// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Pure rules for handing memory back: how much a resting app may keep in RAM, and the words
//! for what a Rest or Trim did, so every click gets a measured answer.
use serde::{Deserialize, Serialize};

pub const MB: u64 = 1 << 20;
/// A resting app keeps at most a quarter of what it held, within these bounds: tight enough
/// that its memory stays handed back, loose enough that a garbage collector can still run.
pub const CAP_MIN: u64 = 48 * MB;
pub const CAP_MAX: u64 = 256 * MB;
/// Only under this much free RAM is Windows' file cache worth dropping: it already counts
/// as free, and dropping it makes the next file reads slower.
pub const PURGE_BELOW_GB: f64 = 1.0;

/// Virtual machines and Android emulators. Their RAM is a whole guest OS: trimming it makes
/// the guest page from disk and stutter for minutes, so Optimize RAM never touches them.
const VM_HOSTS: &[&str] = &[
    "qemu-system-",    // Android Studio emulator, MuMu 12+, plain QEMU
    "vmmem",           // Hyper-V, WSL 2, Windows Sandbox (vmmem, vmmemwsl)
    "virtualboxvm",    // VirtualBox
    "vboxheadless",    // VirtualBox headless
    "vmware-vmx",      // VMware
    "mumuvmmheadless", // MuMu
    "hd-player",       // BlueStacks
    "dnplayer",        // LDPlayer
    "ldvboxheadless",  // LDPlayer's VM
    "noxvmhandle",     // Nox
    "memuheadless",    // MEmu
];

/// True for a VM or emulator process, by its normalized name (lowercase, no ".exe").
pub fn is_vm_host(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    VM_HOSTS.iter().any(|v| n.starts_with(v))
}

/// The working-set cap for a process that held `ws` bytes before it rested.
pub fn cap_for(ws: u64) -> u64 {
    (ws / 4).clamp(CAP_MIN, CAP_MAX)
}

/// What one Rest, Trim or Wake did, measured in the app's RAM before and after.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ActionResult {
    /// unix milliseconds, so the window can match it to its own click
    pub at_ms: u64,
    pub label: String,
    /// "Rested", "Trimmed" or "Woke"
    pub verb: String,
    pub before_mb: f64,
    pub after_mb: f64,
    pub ok: bool,
    /// why not, when `ok` is false
    pub why: String,
}

fn mb(v: f64) -> String {
    if v >= 1024.0 {
        format!("{:.1} GB", v / 1024.0)
    } else {
        format!("{v:.0} MB")
    }
}

/// One line for one click, which may have touched several apps (a group row).
pub fn summary(results: &[ActionResult]) -> String {
    let ok: Vec<&ActionResult> = results.iter().filter(|r| r.ok).collect();
    let failed: Vec<&ActionResult> = results.iter().filter(|r| !r.ok).collect();
    let mut s = match ok.as_slice() {
        [] => match failed.first() {
            Some(f) => {
                return format!("Could not {} {}: {}", verb_base(&f.verb), f.label, f.why);
            }
            None => return String::new(),
        },
        [r] if r.verb == "Woke" => format!("{} is awake", r.label),
        [r] => {
            if r.after_mb >= r.before_mb * 0.95 {
                format!(
                    "{} {} · already lean at {}",
                    r.verb,
                    r.label,
                    mb(r.after_mb)
                )
            } else {
                format!(
                    "{} {} · {} → {}",
                    r.verb,
                    r.label,
                    mb(r.before_mb),
                    mb(r.after_mb)
                )
            }
        }
        many => {
            let before: f64 = many.iter().map(|r| r.before_mb).sum();
            let after: f64 = many.iter().map(|r| r.after_mb).sum();
            if many[0].verb == "Woke" {
                format!("{} apps are awake", many.len())
            } else {
                format!(
                    "{} {} apps · {} → {}",
                    many[0].verb,
                    many.len(),
                    mb(before),
                    mb(after)
                )
            }
        }
    };
    if let Some(f) = failed.first() {
        s.push_str(&format!(
            " · {} could not: {}",
            failed.len(),
            f.why.trim_end_matches('.')
        ));
    }
    s
}

fn verb_base(verb: &str) -> &'static str {
    match verb {
        "Rested" => "rest",
        "Trimmed" => "trim",
        "Woke" => "wake",
        _ => "change",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(label: &str, verb: &str, before: f64, after: f64, ok: bool, why: &str) -> ActionResult {
        ActionResult {
            at_ms: 1,
            label: label.into(),
            verb: verb.into(),
            before_mb: before,
            after_mb: after,
            ok,
            why: why.into(),
        }
    }

    #[test]
    fn caps_keep_a_quarter_within_bounds() {
        assert_eq!(cap_for(4096 * MB), CAP_MAX);
        assert_eq!(cap_for(400 * MB), 100 * MB);
        assert_eq!(cap_for(20 * MB), CAP_MIN, "never squeezed under the floor");
    }

    #[test]
    fn virtual_machines_are_never_trimmed() {
        for vm in [
            "qemu-system-x86_64-headless",
            "qemu-system-x86_64",
            "vmmem",
            "vmmemwsl",
            "VirtualBoxVM",
            "vmware-vmx",
            "HD-Player",
            "dnplayer",
        ] {
            assert!(is_vm_host(vm), "{vm}");
        }
        for app in ["chrome", "claude", "qemu-img", "vmware", "player"] {
            assert!(!is_vm_host(app), "{app}");
        }
    }

    #[test]
    fn one_click_one_measured_line() {
        assert_eq!(
            summary(&[r("Chrome", "Rested", 1228.8, 180.0, true, "")]),
            "Rested Chrome · 1.2 GB → 180 MB"
        );
        assert_eq!(
            summary(&[r("Orca", "Trimmed", 200.0, 198.0, true, "")]),
            "Trimmed Orca · already lean at 198 MB"
        );
        assert_eq!(
            summary(&[
                r("claude #1", "Rested", 300.0, 20.0, true, ""),
                r("claude #2", "Rested", 500.0, 30.0, true, "")
            ]),
            "Rested 2 apps · 800 MB → 50 MB"
        );
        assert_eq!(
            summary(&[r("Chrome", "Woke", 0.0, 0.0, true, "")]),
            "Chrome is awake"
        );
    }

    #[test]
    fn failures_say_why() {
        assert_eq!(
            summary(&[r(
                "Defender",
                "Trimmed",
                400.0,
                400.0,
                false,
                "Windows protects it"
            )]),
            "Could not trim Defender: Windows protects it"
        );
        assert_eq!(
            summary(&[
                r("a", "Rested", 100.0, 10.0, true, ""),
                r("b", "Rested", 100.0, 100.0, false, "Rustle needs admin.")
            ]),
            "Rested a · 100 MB → 10 MB · 1 could not: Rustle needs admin"
        );
        assert_eq!(summary(&[]), "");
    }
}
