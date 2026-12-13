// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Requests from the window to the background watcher. Each command is its own small file
//! in %APPDATA%\Rustle\commands, so two quick clicks never overwrite each other; a named
//! event wakes the watcher right away.
use super::brain::RestLevel;
use super::games::Mode;
use serde::{Deserialize, Serialize};

pub const EVENT: &str = "Local\\Rustle.Command";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    SetMode(Mode),
    SetLevel(RestLevel),
    /// Unit label, as in status.json.
    Rest(String),
    Wake(String),
    Trim(String),
    /// Process name to add to the never-touch list.
    NeverRest(String),
    TrimIdleNow,
    /// Trim every process but games and the keep-in-RAM list, like a game booster's Clean RAM.
    OptimizeRam,
    TabSleep(bool),
    Reload,
    /// A Claude Code hook fired (`Rustle.exe --agent-event`): the agent process it belongs
    /// to (the nearest one above the hook) as (pid, creation time), and what happened.
    AgentEvent {
        pids: Vec<(u32, u64)>,
        event: super::hooks::HookEvent,
    },
}

fn dir() -> std::path::PathBuf {
    let d = crate::config::data_dir().join("commands");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn send(cmd: &Command) -> bool {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = dir().join(format!("{nanos}.json"));
    super::status::write_atomic(&path, &serde_json::to_string(cmd).unwrap_or_default());
    crate::sys::events::signal(EVENT)
}

/// Every waiting command, oldest first. Files are removed as they are read.
pub fn take() -> Vec<Command> {
    let Ok(rd) = std::fs::read_dir(dir()) else {
        return vec![];
    };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok();
            let _ = std::fs::remove_file(&p);
            serde_json::from_str(&text?).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_as_json() {
        for c in [
            Command::SetMode(Mode::Game),
            Command::SetLevel(RestLevel::Deep),
            Command::Rest("claude #12".into()),
            Command::TabSleep(true),
            Command::AgentEvent {
                pids: vec![(42, 133_900_000_000_000_000)],
                event: crate::engine::hooks::HookEvent::Stop { pending: true },
            },
        ] {
            let back: Command = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
            assert_eq!(back, c);
        }
    }
}
