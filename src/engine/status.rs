// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Files the watcher shares with the window: a live status and a crash-safe session record.
use super::brain::{Phase, RestLevel};
use super::games::{GameSource, Mode};
use crate::config::data_dir;
use crate::sys::memory::MemInfo;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn status_path() -> PathBuf {
    data_dir().join("status.json")
}

pub fn session_path() -> PathBuf {
    data_dir().join("session.json")
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UnitStatus {
    pub label: String,
    pub group: String,
    pub phase: Option<Phase>,
    pub quiet_secs: u64,
    pub ram_mb: f64,
    pub cpu: f64,
    pub procs: usize,
    /// Root process name, for "never rest".
    #[serde(default)]
    pub process: String,
    /// Frozen until its terminal gets input.
    #[serde(default)]
    pub asleep: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GameStatus {
    pub name: String,
    pub pid: u32,
    pub ram_mb: f64,
    pub source: Option<GameSource>,
}

/// Written by the watcher every tick, read by the window.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub running: bool,
    pub watcher_pid: u32,
    pub updated_at: u64,
    pub started_at: u64,
    pub mem: MemInfo,
    pub free_at_start_gb: f64,
    pub freed_at_start_gb: f64,
    pub units: Vec<UnitStatus>,
    pub games: Vec<GameStatus>,
    pub log: Vec<String>,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub level: RestLevel,
    /// When game mode started (unix seconds), 0 in Everyday.
    #[serde(default)]
    pub game_since: u64,
    #[serde(default)]
    pub freed_today_mb: f64,
    #[serde(default)]
    pub freed_week_mb: f64,
    #[serde(default)]
    pub tab_sleep: bool,
    /// System CPU and RAM use, one point a minute for the last 24 h, oldest first (0-100).
    #[serde(default)]
    pub cpu_hist: Vec<u8>,
    #[serde(default)]
    pub ram_hist: Vec<u8>,
    /// The last Optimize RAM (by hand, at game start or under pressure in game).
    #[serde(default)]
    pub optimized: Option<Optimized>,
    /// The last few Rest / Trim / Wake clicks and what each did, newest last.
    #[serde(default)]
    pub actions: Vec<super::ram::ActionResult>,
    /// The watcher's version: after an update the window restarts an older watcher.
    #[serde(default)]
    pub version: String,
}

/// One Optimize RAM pass, measured as the change in free RAM.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Optimized {
    /// unix seconds
    pub at: u64,
    pub before_gb: f64,
    pub after_gb: f64,
    pub processes: usize,
    /// left alone because they were working in the second before
    #[serde(default)]
    pub busy: usize,
    /// left alone because they took their memory back after the last Optimize RAM
    #[serde(default)]
    pub learned: usize,
    /// filled in two minutes later: share of the trimmed memory the apps took back
    #[serde(default)]
    pub came_back_pct: Option<u8>,
}

impl Status {
    pub fn load() -> Option<Status> {
        serde_json::from_str(&std::fs::read_to_string(status_path()).ok()?).ok()
    }

    pub fn save(&self) {
        write_atomic(
            &status_path(),
            &serde_json::to_string(self).unwrap_or_default(),
        );
    }

    /// True when the watcher wrote recently (at least every `HEARTBEAT`).
    pub fn is_live(&self) -> bool {
        self.running && unix_now().saturating_sub(self.updated_at) < 30
    }
}

/// With the window closed nobody reads status.json, so the watcher writes it this often to
/// show it is alive (well inside `is_live`'s 30 s) instead of every 5 s tick.
pub const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(20);

/// Whether this tick writes status.json: always while the window is open or when something
/// changed, otherwise once per `HEARTBEAT`.
pub fn write_due(
    changed: bool,
    window_open: bool,
    since_last: Option<std::time::Duration>,
) -> bool {
    changed || window_open || since_last.is_none_or(|d| d >= HEARTBEAT)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Touched {
    pub pid: u32,
    /// Process creation time, so a recycled pid is never "restored".
    pub created: u64,
    pub priority: u32,
    /// Frozen by Rustle (an agent asleep): must be resumed exactly once.
    #[serde(default)]
    pub suspended: bool,
    /// Held to a RAM cap while resting: the (min, max) limits it had before, to put back.
    #[serde(default)]
    pub ws_cap: Option<(u64, u64)>,
}

/// What gaming mode changed, saved as it goes so a crash or reboot can still be undone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionFile {
    pub started_at: u64,
    pub prev_power_plan: Option<String>,
    pub stopped_services: Vec<String>,
    pub relaunch: Vec<String>,
    pub touched: Vec<Touched>,
    /// Sticky Keys flags before game mode turned the shortcut off.
    #[serde(default)]
    pub prev_sticky: Option<u32>,
}

impl SessionFile {
    pub fn load() -> Option<SessionFile> {
        serde_json::from_str(&std::fs::read_to_string(session_path()).ok()?).ok()
    }

    pub fn save(&self) {
        write_atomic(
            &session_path(),
            &serde_json::to_string_pretty(self).unwrap_or_default(),
        );
    }

    pub fn delete() {
        let _ = std::fs::remove_file(session_path());
    }

    /// Forget processes that have exited: nothing is left to put back, and a watcher that runs
    /// for weeks would otherwise keep every pid it ever rested (measured: 31 of 71 entries
    /// dead after 6.5 h). Returns how many were dropped.
    pub fn prune_dead(&mut self, alive: impl Fn(u32) -> bool) -> usize {
        let before = self.touched.len();
        self.touched.retain(|t| alive(t.pid));
        before - self.touched.len()
    }
}

pub fn write_atomic(path: &std::path::Path, text: &str) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// What switching game mode on or off actually did, step by step, written as each step
/// finishes so the window can tick it off live (the card shows work, not a canned list).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BoostReport {
    /// unix milliseconds when the switch started: a new id means a new switch
    pub id: u64,
    pub entering: bool,
    pub game: String,
    pub steps: Vec<BoostStep>,
    pub finished: bool,
    /// measured change in free RAM over the whole switch
    pub freed_gb: f64,
    /// things changed: apps closed, services paused, tweaks applied
    pub items: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum StepState {
    #[default]
    Pending,
    Done,
    Skipped,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BoostStep {
    pub label: String,
    pub detail: String,
    pub state: StepState,
}

pub fn boost_path() -> PathBuf {
    data_dir().join("boost.json")
}

impl BoostReport {
    pub fn begin(entering: bool, game: &str, labels: &[&str]) -> BoostReport {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let r = BoostReport {
            id,
            entering,
            game: game.to_string(),
            steps: labels
                .iter()
                .map(|l| BoostStep {
                    label: l.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        r.save();
        r
    }

    /// Mark step `i` and write the file at once.
    pub fn mark(&mut self, i: usize, state: StepState, detail: impl Into<String>) {
        if let Some(s) = self.steps.get_mut(i) {
            s.state = state;
            s.detail = detail.into();
        }
        self.save();
    }

    pub fn finish(&mut self, freed_gb: f64, items: usize) {
        for s in &mut self.steps {
            if s.state == StepState::Pending {
                s.state = StepState::Skipped;
            }
        }
        self.freed_gb = freed_gb;
        self.items = items;
        self.finished = true;
        self.save();
    }

    pub fn save(&self) {
        write_atomic(
            &boost_path(),
            &serde_json::to_string(self).unwrap_or_default(),
        );
    }

    pub fn load() -> Option<BoostReport> {
        serde_json::from_str(&std::fs::read_to_string(boost_path()).ok()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn exited_processes_leave_the_session_record() {
        let t = |pid| Touched {
            pid,
            created: 1,
            priority: 32,
            suspended: false,
            ws_cap: None,
        };
        let mut f = SessionFile {
            touched: vec![t(10), t(11), t(12)],
            ..Default::default()
        };
        assert_eq!(f.prune_dead(|pid| pid != 11), 1);
        let left: Vec<u32> = f.touched.iter().map(|t| t.pid).collect();
        assert_eq!(left, vec![10, 12]);
        assert_eq!(f.prune_dead(|_| true), 0, "nothing else goes");
    }

    #[test]
    fn writes_status_only_when_someone_may_read_it() {
        let s = Duration::from_secs;
        assert!(write_due(false, false, None), "first tick");
        assert!(
            !write_due(false, false, Some(s(5))),
            "window closed, nothing new"
        );
        assert!(write_due(false, false, Some(s(20))), "heartbeat");
        assert!(write_due(false, true, Some(s(5))), "window open");
        assert!(write_due(true, false, Some(s(5))), "something changed");
        assert!(
            HEARTBEAT < Duration::from_secs(30),
            "must stay inside is_live"
        );
    }
}
