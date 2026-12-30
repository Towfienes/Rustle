// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! User settings, stored as TOML in %APPDATA%\Rustle\config.toml.
use crate::engine::brain::RestLevel;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Rustle");
    if !dir.exists() {
        migrate_legacy_dir(&base.join("Lullaram"), &dir);
    }
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The app was called Lullaram before 0.1.0 went public. Move its folder over once, and point
/// the old self-protection entry in `never_touch` at the new exe name.
fn migrate_legacy_dir(old: &std::path::Path, new: &std::path::Path) {
    if !old.is_dir() || std::fs::rename(old, new).is_err() {
        return;
    }
    let cfg = new.join("config.toml");
    if let Ok(text) = std::fs::read_to_string(&cfg) {
        let renamed = rename_legacy_entries(&text);
        if renamed != text {
            let _ = std::fs::write(&cfg, renamed);
        }
    }
}

fn rename_legacy_entries(toml: &str) -> String {
    toml.replace("\"Lullaram\"", "\"Rustle\"")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

/// A family of apps you work in. Each running root process (and its children)
/// is watched as one unit: left alone while busy, rested once idle.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorkerGroup {
    pub name: String,
    /// Process names (no ".exe") that start a unit.
    pub processes: Vec<String>,
    /// One unit per root process (agents) or one unit for the whole app (browsers).
    #[serde(default)]
    pub per_process: bool,
    /// Seconds of quiet before the unit counts as idle.
    pub idle_secs: u64,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Rest means asleep: the root process is frozen until you type in its terminal.
    /// Unset means yes for per-process groups (agents), no for whole apps (a frozen browser
    /// would hang its window).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<bool>,
}

impl WorkerGroup {
    pub fn sleeps(&self) -> bool {
        self.sleep.unwrap_or(self.per_process)
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DiskDelete {
    #[default]
    Ask,
    RecycleBin,
    Forever,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Saved-config format; older files are upgraded once by `load`.
    #[serde(default)]
    pub version: u32,
    /// Games: only these start game mode. High priority, never trimmed or closed.
    /// "Minecraft" means java running Minecraft (any launcher), never other Java apps.
    pub games: Vec<String>,
    /// The user said these are not games: never suggested for the Games list.
    pub not_games: Vec<String>,
    /// Never closed, never lowered, never trimmed.
    pub never_touch: Vec<String>,
    /// Closed when gaming mode starts; reopened on restore if they had a window.
    pub close_apps: Vec<String>,
    pub workers: Vec<WorkerGroup>,
    /// Child processes that mean "this worker is building or testing": the unit stays busy.
    pub busy_markers: Vec<String>,
    /// Services paused during gaming mode and started again on restore.
    pub services: Vec<String>,
    /// Never trimmed by Optimize RAM: voice, music and capture would stutter.
    pub keep_in_ram: Vec<String>,
    /// Turn off the Shift-five-times Sticky Keys shortcut while gaming.
    pub sticky_keys_off: bool,

    /// Trim idle workers only when free RAM drops below this many GB.
    pub free_ram_floor_gb: f64,
    /// A unit is busy when its 30 s CPU average is above this many ms per second (1000 = one core).
    pub busy_cpu_ms_per_sec: f64,
    pub tick_secs: u64,
    pub switch_power_plan: bool,
    pub block_sleep: bool,
    /// Close language servers (tsserver etc.) inside idle agent sessions; they restart on demand.
    pub close_idle_language_servers: bool,
    /// Trim background apps that are neither workers, games nor protected when gaming starts.
    pub trim_background_on_start: bool,
    /// When a game starts, unload the local AI models Ollama holds in VRAM (it loads them
    /// again on the next request).
    pub unload_local_ai: bool,
    /// Read Claude Code's own state through hooks Rustle adds to ~/.claude/settings.json
    /// (backed up first; off by default, the user switches it on).
    pub claude_hooks: bool,
    /// Ask GitHub once a day whether a newer Rustle is out (sends nothing about this PC).
    pub check_updates: bool,
    /// Game mode ends after every game has been gone this long.
    pub game_gone_prompt_secs: u64,
    /// Turn game mode on by itself when a game starts.
    pub game_mode_auto: bool,
    pub everyday_level: RestLevel,
    pub game_level: RestLevel,
    /// Balanced trims an app once it has been idle this long.
    pub trim_after_secs: u64,
    /// Let browsers put unused tabs to sleep (their own Memory Saver / Sleeping Tabs).
    pub tab_sleep: bool,
    /// Sites a browser must never put to sleep (calls, music).
    pub never_sleep_sites: Vec<String>,
    /// What Delete on the Disk map does: ask each time, or the choice remembered.
    pub disk_delete: DiskDelete,
    /// Create the elevated scheduled task so launches skip UAC.
    pub skip_uac: bool,
    /// Start the watcher at sign-in.
    pub start_with_windows: bool,
    /// The first-run "Tune this PC" page was shown (saved configs from before it count as done).
    #[serde(default)]
    pub welcomed: bool,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The format `Config::default` writes.
pub const CONFIG_VERSION: u32 = 4;

/// Paused while gaming: what game boosters pause, minus the ones games or sign-in need
/// (wlidsvc for Xbox/Game Pass sign-in, NgcSvc for the PIN, VaultSvc for saved logins).
pub const GAME_SERVICES: &[&str] = &[
    "WSearch",
    "SysMain",
    "Spooler",
    "StiSvc",
    "StorSvc",
    "fdPHost",
    "FDResPub",
    "QWAVE",
    "WdiSystemHost",
];

/// Background helpers that are safe to close for a game (they come back on their own or at
/// the next sign-in).
const UPDATERS: &[&str] = &[
    "GoogleUpdate",
    "MicrosoftEdgeUpdate",
    "BackgroundDownload",
    "AdobeARM",
];

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            games: strings(&[
                "RobloxPlayerBeta",
                crate::engine::games::MINECRAFT,
                "MuMuPlayer",
                "MuMuNxDevice",
                "MuMuVMMHeadless",
                "MuMuVMMSVC",
            ]),
            not_games: Vec::new(),
            never_touch: strings(&[
                "Discord",
                "UniKeyNT",
                "SwiftTunnel",
                "steam",
                "steamwebhelper",
                "obs64",
                "pythonw",
                "tailscaled",
                "tailscale-ipn",
                "audiodg",
                "Rustle",
            ]),
            // updaters, helpers and background downloaders: nobody misses them mid-game
            close_apps: strings(&[
                "GoogleUpdate",
                "MicrosoftEdgeUpdate",
                "BraveUpdate",
                "BackgroundDownload",
                "AdobeARM",
                "iTunesHelper",
                "jusched",
                "OneDriveStandaloneUpdater",
                "software_reporter_tool",
            ]),
            workers: vec![
                WorkerGroup {
                    name: "AI agents".into(),
                    processes: strings(&["claude", "codex", "agy", "gemini", "opencode"]),
                    per_process: true,
                    idle_secs: 180,
                    enabled: true,
                    sleep: None,
                },
                WorkerGroup {
                    name: "Orca".into(),
                    processes: strings(&["Orca"]),
                    per_process: false,
                    idle_secs: 180,
                    enabled: true,
                    sleep: None,
                },
                WorkerGroup {
                    name: "Browsers".into(),
                    processes: strings(&["chrome", "brave", "msedge"]),
                    per_process: false,
                    idle_secs: 120,
                    enabled: true,
                    sleep: None,
                },
                WorkerGroup {
                    name: "Editors".into(),
                    processes: strings(&["Zed", "Code", "Cursor"]),
                    per_process: false,
                    idle_secs: 180,
                    enabled: true,
                    sleep: None,
                },
            ],
            busy_markers: strings(&[
                "cargo", "rustc", "msbuild", "cl", "link", "dotnet", "go", "make", "cmake",
                "ninja", "gradle", "pytest", "vitest", "jest", "tsc", "esbuild", "vite",
            ]),
            services: strings(GAME_SERVICES),
            keep_in_ram: strings(&[
                "Discord",
                "obs64",
                "obs32",
                "Spotify",
                "Streamlabs*",
                "voicemeeter*",
                "audiodg",
            ]),
            sticky_keys_off: true,
            free_ram_floor_gb: 3.0,
            busy_cpu_ms_per_sec: 10.0,
            tick_secs: 5,
            switch_power_plan: true,
            block_sleep: true,
            close_idle_language_servers: true,
            trim_background_on_start: true,
            unload_local_ai: true,
            claude_hooks: false,
            check_updates: true,
            game_gone_prompt_secs: 120,
            game_mode_auto: true,
            everyday_level: RestLevel::Balanced,
            game_level: RestLevel::Deep,
            trim_after_secs: 600,
            tab_sleep: false,
            disk_delete: DiskDelete::Ask,
            never_sleep_sites: strings(&[
                "meet.google.com",
                "teams.microsoft.com",
                "music.youtube.com",
                "open.spotify.com",
                "discord.com",
            ]),
            skip_uac: true,
            start_with_windows: true,
            welcomed: false,
        }
    }
}

impl Config {
    pub fn load() -> Config {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => {
                let mut c: Config = toml::from_str(&text).unwrap_or_default();
                if c.upgrade() {
                    let _ = c.save();
                }
                c
            }
            Err(_) => {
                // a new install: rest as hard as this PC's RAM calls for
                let mut c = Config::default();
                c.fit_to_ram(crate::sys::memory::info().total_gb);
                let _ = c.save();
                c
            }
        }
    }

    /// Bring an older saved config up to date without undoing the user's own edits.
    /// True when something changed.
    pub fn upgrade(&mut self) -> bool {
        if self.version >= CONFIG_VERSION {
            return false;
        }
        // v2: the game boost learned from game boosters
        if self.services == strings(&["WSearch", "SysMain", "Spooler"]) {
            self.services = strings(GAME_SERVICES);
        }
        for u in UPDATERS {
            if !self.close_apps.iter().any(|a| a.eq_ignore_ascii_case(u)) {
                self.close_apps.push(u.to_string());
            }
        }
        // v3: the welcome page is for new installs, not for people already using Rustle
        if self.version < 3 {
            self.welcomed = true;
        }
        // v4: only the Games list starts game mode, and "javaw" there made every Java app a
        // game; the old default meant Minecraft, which now has its own entry
        for g in &mut self.games {
            if g.eq_ignore_ascii_case("javaw") {
                *g = crate::engine::games::MINECRAFT.to_string();
            }
        }
        let mut seen: Vec<String> = Vec::new();
        self.games.retain(|g| {
            let new = !seen.iter().any(|s| s.eq_ignore_ascii_case(g));
            seen.push(g.clone());
            new
        });
        self.version = CONFIG_VERSION;
        true
    }

    /// New-install defaults for this PC: with 16 GB or less, rest Deep every day (as on the PC
    /// Rustle was tuned on, 15 GB); the free-RAM floor is about 30% of RAM, 2-8 GB.
    pub fn fit_to_ram(&mut self, total_gb: f64) {
        if total_gb <= 0.0 {
            return;
        }
        self.free_ram_floor_gb = (total_gb * 0.3).round().clamp(2.0, 8.0);
        self.everyday_level = if total_gb <= 16.5 {
            RestLevel::Deep
        } else {
            RestLevel::Balanced
        };
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::write(config_path(), toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// Case-insensitive name match with a trailing or leading `*` wildcard.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let pattern = crate::sys::process::exe_stem(pattern);
    if !pattern.starts_with('*') && !pattern.ends_with('*') {
        return name.eq_ignore_ascii_case(pattern);
    }
    let p = pattern.to_ascii_lowercase();
    let n = name; // already normalized by the snapshot
    match (p.strip_prefix('*'), p.strip_suffix('*')) {
        (Some(rest), _) if rest.ends_with('*') => n.contains(rest.trim_end_matches('*')),
        (Some(rest), _) => n.ends_with(rest),
        (_, Some(rest)) => n.starts_with(rest),
        _ => n == p,
    }
}

pub fn any_matches(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|p| name_matches(p, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_installs_fit_the_ram() {
        let at = |gb: f64| {
            let mut c = Config::default();
            c.fit_to_ram(gb);
            (c.free_ram_floor_gb, c.everyday_level)
        };
        assert_eq!(at(7.8), (2.0, RestLevel::Deep));
        assert_eq!(at(15.7), (5.0, RestLevel::Deep));
        assert_eq!(at(31.8), (8.0, RestLevel::Balanced));
        assert_eq!(
            at(0.0),
            (3.0, RestLevel::Balanced),
            "unknown RAM keeps the defaults"
        );
    }

    #[test]
    fn only_new_installs_are_welcomed() {
        assert!(!Config::default().welcomed);
        let mut old: Config = toml::from_str("version = 2").unwrap();
        assert!(
            old.upgrade() && old.welcomed,
            "someone already using Rustle skips it"
        );
    }

    #[test]
    fn an_old_config_is_upgraded_once_and_keeps_its_edits() {
        // a v1 file: no version, the old three services, one app of the user's own
        let text = "services = [\"WSearch\", \"SysMain\", \"Spooler\"]
close_apps = [\"Zalo\"]
free_ram_floor_gb = 12.0
";
        let mut c: Config = toml::from_str(text).unwrap();
        assert_eq!(c.version, 0, "a missing version must read as old");
        assert!(c.upgrade());
        assert_eq!(c.services.len(), GAME_SERVICES.len());
        assert!(
            !c.services.iter().any(|s| s == "wlidsvc"),
            "Xbox sign-in stays"
        );
        assert!(c.close_apps.contains(&"Zalo".to_string()));
        assert!(c.close_apps.contains(&"GoogleUpdate".to_string()));
        assert_eq!(c.free_ram_floor_gb, 12.0);
        assert!(!c.upgrade(), "only once");
        // services the user chose stay theirs
        let mut d: Config = toml::from_str(
            "services = [\"WSearch\"]
",
        )
        .unwrap();
        d.upgrade();
        assert_eq!(d.services, vec!["WSearch".to_string()]);
    }

    #[test]
    fn javaw_in_games_becomes_minecraft_once() {
        let mut c: Config = toml::from_str(
            "version = 3
games = [\"Hades\", \"javaw\", \"Minecraft\"]",
        )
        .unwrap();
        assert!(c.upgrade());
        assert_eq!(c.games, vec!["Hades".to_string(), "Minecraft".to_string()]);
        // added by hand after the upgrade: the user's choice stays
        c.games.push("javaw".into());
        assert!(!c.upgrade());
        assert!(c.games.contains(&"javaw".to_string()));
    }

    #[test]
    fn wildcards() {
        assert!(name_matches("Sideloadly*", "sideloadly daemon"));
        assert!(name_matches(" Chrome.EXE ", "chrome"));
        assert!(name_matches("Chrome*.ExE", "chrome-helper"));
        assert!(name_matches("工具.exe", "工具"));
        assert!(name_matches("*update", "braveupdate"));
        assert!(name_matches("*mumu*", "nemu-mumuplayer"));
        assert!(!name_matches("chrome", "chrome-headless-shell"));
    }

    #[test]
    fn config_round_trips() {
        let c = Config::default();
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let c: Config = toml::from_str("free_ram_floor_gb = 4.5").unwrap();
        assert_eq!(c.free_ram_floor_gb, 4.5);
        assert_eq!(c.services, Config::default().services);
    }

    #[test]
    fn legacy_self_entry_follows_the_rename() {
        let old = "never_touch = [\n    \"Discord\",\n    \"Lullaram\",\n]\n";
        let new = rename_legacy_entries(old);
        let c: Config = toml::from_str(&new).unwrap();
        assert_eq!(c.never_touch, vec!["Discord", "Rustle"]);
        // A name that only contains the old word is left alone.
        assert_eq!(
            rename_legacy_entries("x = \"LullaramX\""),
            "x = \"LullaramX\""
        );
    }
}
