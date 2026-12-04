//! User settings, stored as TOML in %APPDATA%\Lullaram\config.toml.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Lullaram");
    let _ = std::fs::create_dir_all(&dir);
    dir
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
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Games get High priority and are never trimmed or closed.
    pub games: Vec<String>,
    /// Never closed, never lowered, never trimmed.
    pub never_touch: Vec<String>,
    /// Closed when gaming mode starts; reopened on restore if they had a window.
    pub close_apps: Vec<String>,
    /// Closed only by the MAX boost.
    pub max_close: Vec<String>,
    pub workers: Vec<WorkerGroup>,
    /// Child processes that mean "this worker is building or testing": the unit stays busy.
    pub busy_markers: Vec<String>,
    /// Services paused during gaming mode and started again on restore.
    pub services: Vec<String>,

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
    /// Ask to restore after every game has been closed this long.
    pub game_gone_prompt_secs: u64,
    /// Create the elevated scheduled task so launches skip UAC.
    pub skip_uac: bool,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            games: strings(&[
                "RobloxPlayerBeta",
                "javaw",
                "MuMuPlayer",
                "MuMuNxDevice",
                "MuMuVMMHeadless",
                "MuMuVMMSVC",
            ]),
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
                "Lullaram",
            ]),
            close_apps: strings(&[
                "Zalo",
                "ZaloCall",
                "Sideloadly*",
                "MCHOSE*",
                "iTunesHelper",
                "BraveUpdate",
                "OneDrive",
                "Wispr*",
                "Teams",
                "ms-teams",
            ]),
            max_close: strings(&[
                "claude",
                "codex",
                "agy",
                "Orca",
                "node",
                "codebase-memory-mcp",
                "chrome-headless-shell",
                "OpenConsole",
                "python",
            ]),
            workers: vec![
                WorkerGroup {
                    name: "AI agents".into(),
                    processes: strings(&["claude", "codex", "agy", "gemini", "opencode"]),
                    per_process: true,
                    idle_secs: 180,
                    enabled: true,
                },
                WorkerGroup {
                    name: "Orca".into(),
                    processes: strings(&["Orca"]),
                    per_process: false,
                    idle_secs: 180,
                    enabled: true,
                },
                WorkerGroup {
                    name: "Browsers".into(),
                    processes: strings(&["chrome", "brave", "msedge"]),
                    per_process: false,
                    idle_secs: 120,
                    enabled: true,
                },
                WorkerGroup {
                    name: "Editors".into(),
                    processes: strings(&["Zed", "Code", "Cursor"]),
                    per_process: false,
                    idle_secs: 180,
                    enabled: true,
                },
            ],
            busy_markers: strings(&[
                "cargo", "rustc", "msbuild", "cl", "link", "dotnet", "go", "make", "cmake",
                "ninja", "gradle", "pytest", "vitest", "jest", "tsc", "esbuild", "vite",
            ]),
            services: strings(&["WSearch", "SysMain", "Spooler"]),
            free_ram_floor_gb: 3.0,
            busy_cpu_ms_per_sec: 10.0,
            tick_secs: 5,
            switch_power_plan: true,
            block_sleep: true,
            close_idle_language_servers: true,
            trim_background_on_start: true,
            game_gone_prompt_secs: 120,
            skip_uac: true,
        }
    }
}

impl Config {
    pub fn load() -> Config {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => toml::from_str(&text).unwrap_or_default(),
            Err(_) => {
                let c = Config::default();
                let _ = c.save();
                c
            }
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::write(config_path(), toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// Case-insensitive name match with a trailing or leading `*` wildcard.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let p = crate::sys::process::normalize_name(pattern);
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
    fn wildcards() {
        assert!(name_matches("Sideloadly*", "sideloadly daemon"));
        assert!(name_matches("chrome.exe", "chrome"));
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
}
