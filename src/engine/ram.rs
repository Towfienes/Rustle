// SPDX-License-Identifier: LicenseRef-Rustle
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

/// Optimize RAM leaves a process alone when it used more CPU than this in the second before:
/// it is working, and trims it only to read its memory straight back. Measured on this PC:
/// of 1.1 GB trimmed from every process, about 0.9 GB came back within 3 minutes, nearly all
/// of it from apps that were running (agents, shells, explorer, svchost, dwm).
pub const BUSY_MS_PER_SEC: f64 = 10.0;
/// Too small to be worth the page faults of reading it back.
pub const TRIM_MIN: u64 = 8 * MB;
/// When Rustle looks at what came back after an Optimize RAM.
pub const REGROW_CHECK_SECS: u64 = 120;
/// A process that took back more than this share of what was trimmed is in use...
pub const REGROW_SKIP: f64 = 0.5;
/// ...and is left out of Optimize RAM for this long.
pub const REGROW_FORGET_SECS: u64 = 30 * 60;

/// In game, under the floor: seconds between Optimize RAM passes while they are worth it.
pub const PRESSURE_EVERY_SECS: u64 = 120;
/// The longest wait when passes keep giving little back.
pub const PRESSURE_MAX_SECS: u64 = 16 * 60;
/// A pass that frees less than this (GB) is not worth its stalls: trimming, the second of CPU
/// sampling and flushing the modified list to the page file, all in the middle of a game.
pub const PRESSURE_WORTH_GB: f64 = 0.2;

/// How long to wait before the next under-the-floor pass, given the wait before the last one
/// and what that pass freed. A game that holds most of the RAM keeps free memory under the
/// floor however often Rustle trims; passes then double their wait, up to 16 minutes, and go
/// back to every 2 minutes as soon as one frees a worthwhile amount again.
pub fn pressure_wait(prev_wait_secs: u64, freed_gb: f64) -> u64 {
    if freed_gb >= PRESSURE_WORTH_GB {
        PRESSURE_EVERY_SECS
    } else {
        prev_wait_secs
            .saturating_mul(2)
            .clamp(PRESSURE_EVERY_SECS * 2, PRESSURE_MAX_SECS)
    }
}

/// What came back after earlier trims, by process name: memory that returns within minutes
/// was in use, so trimming that app again is wasted work, as Process Lasso's SmartTrim also
/// concludes (it only trims large background processes, and only under memory pressure).
#[derive(Debug, Default)]
pub struct Regrow {
    seen: std::collections::HashMap<String, (f64, u64)>,
}

impl Regrow {
    /// True while `name` recently took back most of what was trimmed.
    pub fn skip(&self, name: &str, now: u64) -> bool {
        self.seen.get(name).is_some_and(|&(share, at)| {
            share > REGROW_SKIP && now.saturating_sub(at) < REGROW_FORGET_SECS
        })
    }

    /// `before` and `after` are the working sets around the trim, `now_ws` the one at the
    /// check. Returns the share that came back, or None when too little was trimmed to tell.
    pub fn learn(
        &mut self,
        name: &str,
        before: u64,
        after: u64,
        now_ws: u64,
        now: u64,
    ) -> Option<f64> {
        let trimmed = before.saturating_sub(after);
        if trimmed < TRIM_MIN / 2 {
            return None;
        }
        let share = (now_ws.saturating_sub(after) as f64 / trimmed as f64).min(1.0);
        self.seen.insert(name.to_string(), (share, now));
        Some(share)
    }
}

/// Share (0-100) of trimmed memory that came back, over `(before, after, now)` working sets.
pub fn came_back_pct(rows: &[(u64, u64, u64)]) -> Option<u8> {
    let trimmed: u64 = rows.iter().map(|&(b, a, _)| b.saturating_sub(a)).sum();
    if trimmed < TRIM_MIN {
        return None;
    }
    let back: u64 = rows
        .iter()
        .map(|&(b, a, n)| n.saturating_sub(a).min(b.saturating_sub(a)))
        .sum();
    Some(((back as f64 / trimmed as f64) * 100.0).round() as u8)
}

/// The working-set cap for a process that held `ws` bytes before it rested.
pub fn cap_for(ws: u64) -> u64 {
    (ws / 4).clamp(CAP_MIN, CAP_MAX)
}

/// Memory held back from resting apps right now: for each capped process, what it held
/// before it rested minus what it holds now (bytes). A snapshot, never a running sum, so it
/// can never come to more than the PC has; an app that grew past its old size counts 0.
pub fn held_back(held_and_now: impl IntoIterator<Item = (u64, u64)>) -> u64 {
    held_and_now
        .into_iter()
        .map(|(held, now)| held.saturating_sub(now))
        .sum()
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

    #[test]
    fn held_back_is_what_capped_apps_left_out_now() {
        const MB: u64 = 1 << 20;
        // an editor trimmed from 800 MB to its 200 MB cap, an agent from 300 to 60,
        // and one that grew back past what it held (counts nothing, not less than nothing)
        let caps = [
            (800 * MB, 200 * MB),
            (300 * MB, 60 * MB),
            (100 * MB, 150 * MB),
        ];
        assert_eq!(held_back(caps), 840 * MB);
        assert_eq!(held_back([]), 0);
    }

    #[test]
    fn passes_that_free_little_back_off_up_to_16_minutes() {
        // the screenshot case: 15 GB PC, floor 9 GB, the game holds 8.7 GB
        let mut wait = PRESSURE_EVERY_SECS;
        let mut waits = Vec::new();
        for _ in 0..5 {
            wait = pressure_wait(wait, 0.05);
            waits.push(wait);
        }
        assert_eq!(waits, vec![240, 480, 960, 960, 960]);
    }

    #[test]
    fn a_worthwhile_pass_goes_back_to_every_2_minutes() {
        assert_eq!(pressure_wait(960, 0.8), PRESSURE_EVERY_SECS);
        assert_eq!(pressure_wait(120, PRESSURE_WORTH_GB), PRESSURE_EVERY_SECS);
    }

    #[test]
    fn an_app_that_takes_its_memory_back_is_left_alone_for_a_while() {
        let mut g = Regrow::default();
        // claude, measured: 916 MB -> 295 MB, 681 MB three minutes later
        let share = g
            .learn("claude", 916 * MB, 295 * MB, 681 * MB, 1000)
            .unwrap();
        assert!(share > REGROW_SKIP);
        assert!(g.skip("claude", 1000 + 60));
        assert!(
            !g.skip("claude", 1000 + REGROW_FORGET_SECS),
            "tried again later"
        );
        // SearchFilterHost: 28 MB -> 0, only 7 MB back: worth trimming again
        g.learn("searchfilterhost", 28 * MB, 0, 7 * MB, 1000);
        assert!(!g.skip("searchfilterhost", 1001));
        assert!(!g.skip("never-seen", 1001));
    }

    #[test]
    fn too_little_trimmed_teaches_nothing() {
        let mut g = Regrow::default();
        assert_eq!(g.learn("tiny", 5 * MB, 3 * MB, 5 * MB, 1), None);
        assert!(!g.skip("tiny", 2));
        // grew past where it started: counts as all of it back, not more
        assert_eq!(g.learn("x", 100 * MB, 20 * MB, 400 * MB, 1), Some(1.0));
    }

    #[test]
    fn came_back_share_over_all_processes() {
        let rows = [
            (100 * MB, 0, 50 * MB), // half back
            (100 * MB, 0, 0),       // stayed out
            (10 * MB, 0, 900 * MB), // grew far past: counts only its 10 MB
        ];
        assert_eq!(came_back_pct(&rows), Some(29)); // 60 of 210
        assert_eq!(
            came_back_pct(&[(4 * MB, 0, 4 * MB)]),
            None,
            "too little to say"
        );
    }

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
