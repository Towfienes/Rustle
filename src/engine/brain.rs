// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! When to rest, wake and trim each worker unit. Pure: time and measurements come in,
//! actions come out, so the whole policy is unit-tested.
//!
//! Policy (agreed with the user):
//! * busy = in focus, running a build/test, or using CPU on average over the last
//!   ~30 s. Busy units are never touched.
//! * quiet for `idle_secs` in a row -> Rest: below-normal priority, EcoQoS, low memory
//!   priority. Pages stay in RAM, so switching back is instant.
//! * Trim (push pages out of RAM), longest-idle unit first, one per cooldown:
//!   - Light: only while free RAM is under the floor.
//!   - Balanced: also once a unit has rested for `trim_after` seconds (default 10 min).
//!   - Deep: as soon as a unit rests. Deep (and game mode) may also clear the standby
//!     cache while under the floor, at most once per `PURGE_COOLDOWN`.
//! * Any sign of activity -> Wake: everything back the way it was.
//!
//! Why an average: measured on a real machine, an idle Claude Code session still
//! redraws now and then (single ticks up to ~15 ms/s), while a working one, even
//! one just waiting on the model with its spinner running, stays at 20-30 ms/s
//! tick after tick. A 30 s mean separates the two; a single tick does not.
use super::units::UnitKey;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    Working,
    Resting,
    Trimmed,
}

/// How hard Rustle works to hand memory back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RestLevel {
    Light,
    #[default]
    Balanced,
    Deep,
}

impl RestLevel {
    pub fn label(self) -> &'static str {
        match self {
            RestLevel::Light => "Light",
            RestLevel::Balanced => "Balanced",
            RestLevel::Deep => "Deep",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub key: UnitKey,
    pub idle_secs: u64,
    /// CPU of the root process(es), ms per second. None on the first tick (no baseline yet).
    pub root_cpu: Option<f64>,
    /// CPU of the whole unit, ms per second.
    pub tree_cpu: Option<f64>,
    pub has_busy_marker: bool,
    pub focused: bool,
    /// Root CPU above which this unit is busy, when it differs from the brain's default.
    pub busy_cpu: Option<f64>,
    /// Frozen agent: its terminal (or focus) wakes it, never the CPU of what runs under it
    /// (MCP servers, a dev server); those keep running and would wake it every minute.
    pub asleep: bool,
    /// The agent's own hooks say it is in a turn or running subagents (`engine::hooks`).
    pub hook_working: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Rest(UnitKey),
    Wake(UnitKey),
    Trim(UnitKey),
    PurgeStandby,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub phase: Phase,
    pub last_active: u64,
    recent: VecDeque<(f64, f64)>,
}

impl Track {
    fn mean(&self) -> (f64, f64) {
        if self.recent.is_empty() {
            return (0.0, 0.0);
        }
        let n = self.recent.len() as f64;
        let (r, t) = self
            .recent
            .iter()
            .fold((0.0, 0.0), |a, s| (a.0 + s.0, a.1 + s.1));
        (r / n, t / n)
    }
}

pub struct Brain {
    pub tracks: HashMap<UnitKey, Track>,
    pub busy_cpu: f64,
    pub floor_gb: f64,
    pub level: RestLevel,
    /// Balanced trims a unit after it has been quiet this long.
    pub trim_after: u64,
    last_purge: Option<u64>,
    last_trim: Option<u64>,
}

/// Seconds between standby purges and between unit trims.
pub const PURGE_COOLDOWN: u64 = 300;
pub const TRIM_COOLDOWN: u64 = 15;
/// The tree may hum (MCP servers, helpers) far more than the root before it counts.
pub const TREE_FACTOR: f64 = 10.0;
/// Ticks in the CPU average (6 x 5 s = 30 s).
pub const WINDOW: usize = 6;

/// A build or test marker this young keeps its session busy whatever its CPU: builds wait on
/// disk and network between bursts.
pub const MARKER_FRESH_SECS: u64 = 600;
/// Past that, the marker and what runs under it must be working (ms of CPU per second).
pub const MARKER_BUSY_MS: f64 = 10.0;

/// Does a running build/test marker keep its session busy? A build is new or working; a dev
/// server or watcher (`vite`, `vitest`, `tsc --watch`) that has sat idle for 10 minutes is not,
/// so the session it runs under can rest. `age_secs`: since the marker started;
/// `subtree_ms`: CPU of the marker and its children this tick. Unknown counts as busy.
pub fn marker_busy(age_secs: Option<u64>, subtree_ms: Option<f64>) -> bool {
    match (age_secs, subtree_ms) {
        (Some(age), _) if age < MARKER_FRESH_SECS => true,
        (_, Some(ms)) => ms > MARKER_BUSY_MS,
        (_, None) => true,
    }
}

/// Seconds since a process started, from its FILETIME creation time (100 ns since 1601).
pub fn age_secs(created_filetime: u64, now_unix_ms: u64) -> Option<u64> {
    const FILETIME_TO_UNIX_SECS: u64 = 11_644_473_600;
    let created = (created_filetime / 10_000_000).checked_sub(FILETIME_TO_UNIX_SECS)?;
    (now_unix_ms / 1000).checked_sub(created)
}

impl Brain {
    pub fn new(busy_cpu: f64, floor_gb: f64) -> Brain {
        Brain {
            tracks: HashMap::new(),
            busy_cpu,
            floor_gb,
            level: RestLevel::Balanced,
            trim_after: 600,
            last_purge: None,
            last_trim: None,
        }
    }

    /// One tick. `samples` covers every unit alive right now; units that vanished are forgotten.
    pub fn tick(&mut self, now: u64, samples: &[Sample], free_gb: f64) -> Vec<Action> {
        let mut actions = Vec::new();
        let alive: Vec<UnitKey> = samples.iter().map(|s| s.key).collect();
        self.tracks.retain(|k, _| alive.contains(k));
        let busy_cpu = self.busy_cpu;

        for s in samples {
            let track = self.tracks.entry(s.key).or_insert(Track {
                phase: Phase::Working,
                last_active: now,
                recent: VecDeque::with_capacity(WINDOW),
            });
            if let (Some(r), Some(t)) = (s.root_cpu, s.tree_cpu) {
                if track.recent.len() == WINDOW {
                    track.recent.pop_front();
                }
                track.recent.push_back((r, t));
            }
            let (root, tree) = track.mean();
            let cpu_busy = root > s.busy_cpu.unwrap_or(busy_cpu) || tree > busy_cpu * TREE_FACTOR;
            // focus and builds count at once; CPU by its 30 s average
            let active =
                s.focused || (!s.asleep && (s.has_busy_marker || cpu_busy || s.hook_working));
            if active {
                track.last_active = now;
                if track.phase != Phase::Working {
                    track.phase = Phase::Working;
                    actions.push(Action::Wake(s.key));
                }
            } else if track.phase == Phase::Working
                && now.saturating_sub(track.last_active) >= s.idle_secs
            {
                track.phase = Phase::Resting;
                actions.push(Action::Rest(s.key));
            }
        }

        let pressure = free_gb < self.floor_gb;
        let purge_ready = self
            .last_purge
            .is_none_or(|t| now.saturating_sub(t) >= PURGE_COOLDOWN);
        // the file cache already counts as free RAM: drop it only when RAM is truly short
        let short = free_gb < super::ram::PURGE_BELOW_GB;
        if short && self.level == RestLevel::Deep && purge_ready {
            self.last_purge = Some(now);
            actions.push(Action::PurgeStandby);
            return actions;
        }
        let trim_ready = self
            .last_trim
            .is_none_or(|t| now.saturating_sub(t) >= TRIM_COOLDOWN);
        if trim_ready {
            let (level, trim_after) = (self.level, self.trim_after);
            let due = |t: &Track| {
                pressure
                    || match level {
                        RestLevel::Light => false,
                        RestLevel::Balanced => now.saturating_sub(t.last_active) >= trim_after,
                        RestLevel::Deep => true,
                    }
            };
            // longest idle first
            let victim = self
                .tracks
                .iter()
                .filter(|(_, t)| t.phase == Phase::Resting && due(t))
                .min_by_key(|(k, t)| (t.last_active, **k))
                .map(|(k, _)| *k);
            if let Some(k) = victim {
                if let Some(t) = self.tracks.get_mut(&k) {
                    t.phase = Phase::Trimmed;
                }
                self.last_trim = Some(now);
                actions.push(Action::Trim(k));
            }
        }
        actions
    }

    /// The user asked for this from a tile or the process table.
    pub fn force(&mut self, key: UnitKey, phase: Phase, now: u64) {
        if let Some(t) = self.tracks.get_mut(&key) {
            t.phase = phase;
            if phase == Phase::Working {
                t.last_active = now;
            } else {
                // the user's call: busy samples from before the click must not undo it
                t.recent.clear();
            }
        }
    }

    pub fn phase(&self, key: &UnitKey) -> Phase {
        self.tracks
            .get(key)
            .map(|t| t.phase)
            .unwrap_or(Phase::Working)
    }

    pub fn quiet_for(&self, key: &UnitKey, now: u64) -> u64 {
        self.tracks
            .get(key)
            .map(|t| now.saturating_sub(t.last_active))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_build_is_busy_even_while_it_waits() {
        assert!(marker_busy(Some(30), Some(0.0)), "cargo fetching crates");
        assert!(marker_busy(Some(599), Some(0.0)));
    }

    #[test]
    fn an_old_marker_is_busy_only_while_it_works() {
        // vite dev server or vitest --watch, started an hour ago
        assert!(!marker_busy(Some(3600), Some(0.4)), "idle watcher");
        assert!(
            marker_busy(Some(3600), Some(250.0)),
            "the watcher rebuilding"
        );
    }

    #[test]
    fn an_unknown_marker_still_counts_as_before() {
        assert!(marker_busy(Some(3600), None), "first tick: no CPU yet");
        assert!(marker_busy(None, None));
        assert!(!marker_busy(None, Some(0.0)));
    }

    #[test]
    fn age_from_filetime() {
        // 2026-01-01 00:00:00 UTC
        let unix = 1_767_225_600u64;
        let ft = (unix + 11_644_473_600) * 10_000_000;
        assert_eq!(age_secs(ft, (unix + 90) * 1000), Some(90));
        assert_eq!(
            age_secs(ft, (unix - 5) * 1000),
            None,
            "clock behind the start"
        );
        assert_eq!(age_secs(0, unix * 1000), None, "no creation time");
    }

    const BUSY: f64 = 10.0;

    fn key(root: u32) -> UnitKey {
        UnitKey { group: 0, root }
    }

    fn cpu(root: u32, ms: f64) -> Sample {
        Sample {
            key: key(root),
            idle_secs: 180,
            root_cpu: Some(ms),
            tree_cpu: Some(ms),
            has_busy_marker: false,
            focused: false,
            busy_cpu: None,
            asleep: false,
            hook_working: false,
        }
    }

    #[test]
    fn an_agent_its_hooks_call_working_never_rests_on_low_cpu() {
        // waiting on a subagent or a long tool call: the root hums at 1 ms/s
        let mut b = Brain::new(BUSY, 3.0);
        let waiting = |_| {
            vec![Sample {
                hook_working: true,
                ..cpu(1, 1.0)
            }]
        };
        let acts = run(&mut b, 0, 900, waiting, 8.0);
        assert!(acts.is_empty(), "{acts:?}");
        assert_eq!(b.phase(&key(1)), Phase::Working);
        // the turn ends (hook_working false): quiet CPU rests it as before
        run(&mut b, 905, 1200, |_| vec![quiet(1)], 8.0);
        assert_eq!(b.phase(&key(1)), Phase::Resting);
    }

    fn quiet(root: u32) -> Sample {
        cpu(root, 0.5)
    }

    fn working(root: u32) -> Sample {
        cpu(root, 25.0)
    }

    /// Tick every 5 s from `from` to `to` inclusive; return every action.
    fn run(
        b: &mut Brain,
        from: u64,
        to: u64,
        f: impl Fn(u64) -> Vec<Sample>,
        free: f64,
    ) -> Vec<(u64, Action)> {
        let mut out = vec![];
        let mut t = from;
        while t <= to {
            for a in b.tick(t, &f(t), free) {
                out.push((t, a));
            }
            t += 5;
        }
        out
    }

    #[test]
    fn rests_once_after_the_full_quiet_window() {
        let mut b = Brain::new(BUSY, 3.0);
        let acts = run(&mut b, 0, 400, |_| vec![quiet(1)], 8.0);
        assert_eq!(acts, vec![(180, Action::Rest(key(1)))]);
    }

    #[test]
    fn a_working_agent_never_rests() {
        let mut b = Brain::new(BUSY, 3.0);
        assert!(run(&mut b, 0, 900, |_| vec![working(1)], 8.0).is_empty());
    }

    #[test]
    fn isolated_redraw_spikes_do_not_keep_an_idle_session_awake() {
        let mut b = Brain::new(BUSY, 3.0);
        // measured pattern: mostly ~2 ms/s with an occasional 15 ms/s tick
        let acts = run(
            &mut b,
            0,
            400,
            |t| {
                vec![if t % 20 == 0 {
                    cpu(1, 15.0)
                } else {
                    cpu(1, 2.0)
                }]
            },
            8.0,
        );
        assert_eq!(acts.first(), Some(&(180, Action::Rest(key(1)))));
    }

    #[test]
    fn sustained_work_wakes_a_resting_unit_within_a_few_ticks() {
        let mut b = Brain::new(BUSY, 3.0);
        run(&mut b, 0, 200, |_| vec![quiet(1)], 8.0);
        let acts = run(&mut b, 205, 240, |_| vec![working(1)], 8.0);
        let (t, a) = acts.first().cloned().unwrap();
        assert_eq!(a, Action::Wake(key(1)));
        assert!(t <= 220, "woke at {t}");
    }

    #[test]
    fn focus_and_builds_wake_immediately() {
        let mut b = Brain::new(BUSY, 3.0);
        run(&mut b, 0, 200, |_| vec![quiet(1), quiet(2)], 8.0);
        let focused = Sample {
            focused: true,
            ..quiet(1)
        };
        let building = Sample {
            has_busy_marker: true,
            ..quiet(2)
        };
        let acts = b.tick(205, &[focused, building], 8.0);
        assert_eq!(acts, vec![Action::Wake(key(1)), Action::Wake(key(2))]);
    }

    #[test]
    fn a_humming_tree_is_still_idle_below_the_tree_threshold() {
        let mut b = Brain::new(BUSY, 3.0);
        let hum = Sample {
            tree_cpu: Some(60.0),
            ..quiet(1)
        };
        let acts = run(&mut b, 0, 200, |_| vec![hum], 8.0);
        assert_eq!(acts, vec![(180, Action::Rest(key(1)))]);
    }

    fn light() -> Brain {
        let mut b = Brain::new(BUSY, 3.0);
        b.level = RestLevel::Light;
        b
    }

    #[test]
    fn deep_purges_first_then_trims_longest_idle_under_pressure() {
        let mut b = Brain::new(BUSY, 3.0);
        b.level = RestLevel::Light;
        // unit 2 works until 60, so it goes idle later than unit 1
        run(
            &mut b,
            0,
            300,
            |t| vec![quiet(1), if t <= 60 { working(2) } else { quiet(2) }],
            8.0,
        );
        assert_eq!(b.phase(&key(1)), Phase::Resting);
        assert_eq!(b.phase(&key(2)), Phase::Resting);
        // plenty of RAM: nothing is trimmed
        assert!(b.tick(305, &[quiet(1), quiet(2)], 8.0).is_empty());
        b.level = RestLevel::Deep;
        // under the floor: the longest-idle unit first, then a cooldown; the file cache stays
        assert_eq!(
            b.tick(310, &[quiet(1), quiet(2)], 2.0),
            vec![Action::Trim(key(1))]
        );
        assert!(b.tick(315, &[quiet(1), quiet(2)], 2.0).is_empty());
        assert_eq!(
            b.tick(325, &[quiet(1), quiet(2)], 2.0),
            vec![Action::Trim(key(2))]
        );
        // truly short of RAM (under 1 GB): now the file cache goes too
        assert_eq!(
            b.tick(330, &[quiet(1), quiet(2)], 0.8),
            vec![Action::PurgeStandby]
        );
    }

    #[test]
    fn light_trims_only_under_pressure_and_never_purges() {
        let mut b = light();
        assert!(
            !run(&mut b, 0, 1200, |_| vec![quiet(1)], 8.0)
                .iter()
                .any(|(_, a)| matches!(a, Action::Trim(_) | Action::PurgeStandby))
        );
        assert_eq!(b.tick(1205, &[quiet(1)], 2.0), vec![Action::Trim(key(1))]);
    }

    #[test]
    fn balanced_trims_after_ten_quiet_minutes() {
        let mut b = Brain::new(BUSY, 3.0);
        let acts = run(&mut b, 0, 900, |_| vec![quiet(1)], 8.0);
        assert_eq!(
            acts,
            vec![(180, Action::Rest(key(1))), (600, Action::Trim(key(1)))]
        );
    }

    #[test]
    fn deep_trims_as_soon_as_a_unit_rests() {
        let mut b = Brain::new(BUSY, 3.0);
        b.level = RestLevel::Deep;
        let acts = run(&mut b, 0, 300, |_| vec![quiet(1)], 8.0);
        assert_eq!(
            acts,
            vec![(180, Action::Rest(key(1))), (180, Action::Trim(key(1)))]
        );
    }

    #[test]
    fn deep_purges_at_most_once_per_cooldown() {
        let mut b = Brain::new(BUSY, 3.0);
        b.level = RestLevel::Deep;
        let acts = run(&mut b, 0, 600, |_| vec![working(1)], 0.8);
        let purges: Vec<u64> = acts
            .iter()
            .filter(|(_, a)| *a == Action::PurgeStandby)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(purges, vec![0, 300, 600]);
    }

    #[test]
    fn a_forced_wake_counts_as_activity() {
        let mut b = Brain::new(BUSY, 3.0);
        run(&mut b, 0, 200, |_| vec![quiet(1)], 8.0);
        b.force(key(1), Phase::Working, 205);
        assert_eq!(b.phase(&key(1)), Phase::Working);
        assert_eq!(b.quiet_for(&key(1), 210), 5);
    }

    #[test]
    fn busy_units_are_never_trimmed() {
        let mut b = Brain::new(BUSY, 3.0);
        b.level = RestLevel::Deep;
        let acts = run(&mut b, 0, 300, |_| vec![working(1)], 1.0);
        assert!(!acts.iter().any(|(_, a)| matches!(a, Action::Trim(_))));
    }

    #[test]
    fn the_first_tick_without_a_baseline_counts_as_nothing() {
        let mut b = Brain::new(BUSY, 3.0);
        let first = Sample {
            root_cpu: None,
            tree_cpu: None,
            ..quiet(1)
        };
        assert!(b.tick(0, &[first], 8.0).is_empty());
        assert_eq!(b.phase(&key(1)), Phase::Working);
    }

    #[test]
    fn vanished_units_are_forgotten() {
        let mut b = Brain::new(BUSY, 3.0);
        b.tick(0, &[quiet(1)], 8.0);
        b.tick(5, &[], 8.0);
        assert!(b.tracks.is_empty());
    }
    /// The user pressed Rest on something that was busy a moment ago: the 30 s average still
    /// holds the busy samples, but it must not wake straight back up.
    #[test]
    fn a_manual_rest_sticks_while_the_unit_stays_quiet() {
        let mut b = Brain::new(BUSY, 3.0);
        run(&mut b, 0, 60, |_| vec![working(1)], 8.0);
        b.force(key(1), Phase::Resting, 60);
        let acts = run(&mut b, 65, 120, |_| vec![quiet(1)], 8.0);
        assert!(
            !acts.iter().any(|(_, a)| *a == Action::Wake(key(1))),
            "woke right after a manual rest: {acts:?}"
        );
        assert_eq!(b.phase(&key(1)), Phase::Resting);
        // real work after the rest still wakes it
        let acts = run(&mut b, 125, 160, |_| vec![working(1)], 8.0);
        assert!(acts.iter().any(|(_, a)| *a == Action::Wake(key(1))));
    }

    /// An idle agent's terminal UI hums at 3-9 ms/s; working, it runs at ~40. With the agent
    /// limit (20) the hum rests, while real work still counts as busy.
    #[test]
    fn work_under_a_sleeping_agent_does_not_wake_it() {
        let mut b = Brain::new(BUSY, 3.0);
        run(&mut b, 0, 300, |_| vec![quiet(1)], 8.0);
        assert_eq!(b.phase(&key(1)), Phase::Resting);
        // its MCP server indexes: tree CPU well over the limit, root frozen at 0
        let busy_kids = |_| {
            vec![Sample {
                root_cpu: Some(0.0),
                tree_cpu: Some(500.0),
                asleep: true,
                ..cpu(1, 0.0)
            }]
        };
        let acts = run(&mut b, 305, 400, busy_kids, 8.0);
        assert!(
            !acts.iter().any(|(_, a)| *a == Action::Wake(key(1))),
            "{acts:?}"
        );
        // looking at it still wakes it
        let focused = |_| {
            vec![Sample {
                focused: true,
                asleep: true,
                ..cpu(1, 0.0)
            }]
        };
        let acts = run(&mut b, 405, 410, focused, 8.0);
        assert!(
            acts.iter().any(|(_, a)| *a == Action::Wake(key(1))),
            "{acts:?}"
        );
    }

    #[test]
    fn an_idle_agents_hum_rests_under_the_agent_limit() {
        let mut b = Brain::new(BUSY, 3.0);
        let hum = |_| {
            vec![Sample {
                busy_cpu: Some(20.0),
                ..cpu(1, 12.0)
            }]
        };
        let acts = run(&mut b, 0, 300, hum, 8.0);
        assert!(
            acts.iter().any(|(_, a)| *a == Action::Rest(key(1))),
            "{acts:?}"
        );
        let work = |_| {
            vec![Sample {
                busy_cpu: Some(20.0),
                ..cpu(1, 40.0)
            }]
        };
        let acts = run(&mut b, 305, 400, work, 8.0);
        assert!(acts.iter().any(|(_, a)| *a == Action::Wake(key(1))));
    }
}
