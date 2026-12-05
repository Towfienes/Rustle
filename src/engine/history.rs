// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! What Rustle did, kept across restores, restarts and crashes: memory it handed back
//! (measured as the change in system free memory), rests, trims and game sessions.
//! Stored as %APPDATA%\Rustle\history.json, 90 days, a few KB.
use serde::{Deserialize, Serialize};

pub const KEEP_DAYS: usize = 90;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// Local date, YYYY-MM-DD.
    pub date: String,
    pub freed_mb: f64,
    pub rests: u32,
    pub trims: u32,
    pub game_secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameSession {
    pub game: String,
    pub started: u64,
    pub ended: u64,
    pub freed_mb: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub days: Vec<Day>,
    pub sessions: Vec<GameSession>,
    /// Date of the last weekly notice, so there is never more than one a week.
    pub last_weekly: String,
}

impl History {
    fn day(&mut self, date: &str) -> &mut Day {
        if self.days.last().is_none_or(|d| d.date != date) {
            self.days.push(Day {
                date: date.to_string(),
                ..Default::default()
            });
            if self.days.len() > KEEP_DAYS {
                let drop = self.days.len() - KEEP_DAYS;
                self.days.drain(..drop);
            }
        }
        self.days.last_mut().expect("just pushed")
    }

    pub fn add_freed(&mut self, date: &str, mb: f64) {
        if mb > 0.0 {
            self.day(date).freed_mb += mb;
        }
    }

    pub fn add_rest(&mut self, date: &str) {
        self.day(date).rests += 1;
    }

    pub fn add_trim(&mut self, date: &str) {
        self.day(date).trims += 1;
    }

    pub fn add_session(&mut self, date: &str, s: GameSession) {
        self.day(date).game_secs += s.ended.saturating_sub(s.started);
        self.sessions.push(s);
        if self.sessions.len() > 500 {
            let drop = self.sessions.len() - 500;
            self.sessions.drain(..drop);
        }
    }

    pub fn freed_on(&self, date: &str) -> f64 {
        self.days
            .iter()
            .find(|d| d.date == date)
            .map_or(0.0, |d| d.freed_mb)
    }

    /// Totals over the last `n` recorded days (today included).
    pub fn last_days(&self, n: usize) -> Day {
        self.days
            .iter()
            .rev()
            .take(n)
            .fold(Day::default(), |mut a, d| {
                a.freed_mb += d.freed_mb;
                a.rests += d.rests;
                a.trims += d.trims;
                a.game_secs += d.game_secs;
                a
            })
    }

    /// The Sunday summary, once a week, never while gaming, and only when there is something
    /// to say. Marks itself shown.
    pub fn weekly(&mut self, today: &str, sunday: bool, gaming: bool) -> Option<String> {
        if !sunday || gaming || self.last_weekly == today {
            return None;
        }
        let w = self.last_days(7);
        if w.freed_mb < 1.0 && w.rests == 0 {
            return None;
        }
        self.last_weekly = today.to_string();
        let mut text = format!(
            "Rustle handed back {:.1} GB of memory and rested apps {} times.",
            w.freed_mb / 1024.0,
            w.rests
        );
        if w.game_secs >= 60 {
            text.push_str(&format!(" You played for {} min.", w.game_secs / 60));
        }
        Some(text)
    }

    pub fn load() -> History {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        super::status::write_atomic(&path(), &serde_json::to_string(self).unwrap_or_default());
    }
}

fn path() -> std::path::PathBuf {
    crate::config::data_dir().join("history.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_add_up_per_day_and_over_a_week() {
        let mut h = History::default();
        h.add_freed("2026-12-04", 500.0);
        h.add_freed("2026-12-05", 300.0);
        h.add_freed("2026-12-05", 200.0);
        h.add_freed("2026-12-05", -50.0); // a negative change is not "freed"
        h.add_rest("2026-12-05");
        h.add_trim("2026-12-05");
        h.add_session(
            "2026-12-05",
            GameSession {
                game: "roblox".into(),
                started: 100,
                ended: 1300,
                freed_mb: 800.0,
            },
        );
        assert_eq!(h.freed_on("2026-12-05"), 500.0);
        let w = h.last_days(7);
        assert_eq!(w.freed_mb, 1000.0);
        assert_eq!((w.rests, w.trims, w.game_secs), (1, 1, 1200));
    }

    #[test]
    fn keeps_ninety_days_and_survives_a_round_trip() {
        let mut h = History::default();
        for i in 0..100 {
            h.add_rest(&format!("day-{i:03}"));
        }
        assert_eq!(h.days.len(), KEEP_DAYS);
        assert_eq!(h.days[0].date, "day-010");
        let back: History = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back, h);
    }

    #[test]
    fn weekly_once_on_sunday_and_never_while_gaming() {
        let mut h = History::default();
        h.add_freed("2026-12-06", 2048.0);
        h.add_rest("2026-12-06");
        assert_eq!(h.weekly("2026-12-05", false, false), None, "not Sunday");
        assert_eq!(h.weekly("2026-12-06", true, true), None, "gaming");
        let t = h.weekly("2026-12-06", true, false).expect("shown");
        assert!(t.contains("2.0 GB"), "{t}");
        assert_eq!(h.weekly("2026-12-06", true, false), None, "once");
    }

    #[test]
    fn weekly_stays_quiet_with_nothing_to_say() {
        let mut h = History::default();
        assert_eq!(h.weekly("2026-12-06", true, false), None);
    }
}
