// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Claude Code's hooks: Rustle's entries in ~/.claude/settings.json (only when the user
//! switches them on, backed up first, only Rustle's own entries ever touched) and the
//! `--agent-event` role those entries start. The rules live in `engine::hooks`.
use crate::config::{Config, data_dir};
use crate::engine::command::{self, Command};
use crate::engine::hooks;
use crate::sys::{process, system};
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;

/// Claude Code's user settings: `%CLAUDE_CONFIG_DIR%\settings.json` when that is set,
/// otherwise `%USERPROFILE%\.claude\settings.json`.
pub fn settings_path() -> PathBuf {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".claude")
        });
    dir.join("settings.json")
}

/// The settings file as it was before Rustle's last change to it.
fn backup_path() -> PathBuf {
    data_dir().join("claude-settings-backup.json")
}

/// Make the settings carry Rustle's hooks (`on`) or none of them. Ok(true) when the file
/// changed. A file that is not valid JSON is never touched.
pub fn sync(on: bool) -> Result<bool, String> {
    sync_file(&settings_path(), &system::exe_path(), on, &backup_path())
}

fn sync_file(
    path: &std::path::Path,
    exe: &str,
    on: bool,
    backup: &std::path::Path,
) -> Result<bool, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };
    if text.is_none() && !on {
        return Ok(false);
    }
    let current: Value = match &text {
        Some(t) if !t.trim().is_empty() => serde_json::from_str(t)
            .map_err(|e| format!("{} is not valid JSON ({e}); left as it is", path.display()))?,
        _ => Value::Object(Default::default()),
    };
    let wanted = if on {
        hooks::with_ours(current.clone(), exe)
    } else {
        hooks::without_ours(current.clone())
    };
    if wanted == current {
        return Ok(false);
    }
    if let Some(t) = &text {
        std::fs::write(backup, t).map_err(|e| format!("could not back up the settings: {e}"))?;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut out = serde_json::to_string_pretty(&wanted).map_err(|e| e.to_string())?;
    out.push('\n');
    let tmp = path.with_extension("json.rustle-tmp");
    std::fs::write(&tmp, out).map_err(|e| format!("could not write the settings: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("could not write the settings: {e}"))?;
    Ok(true)
}

/// `Rustle.exe --agent-event`, run by a Claude Code hook: read the event from stdin, find the
/// agent process it came from (the hook does not say; it is an ancestor of this process),
/// and hand both to the watcher. Quiet and quick: no window, no elevation, nothing printed,
/// and nothing written when no watcher runs.
pub fn run_agent_event() {
    let mut input = String::new();
    let _ = std::io::stdin().take(4 << 20).read_to_string(&mut input);
    let Some(event) = hooks::parse(&input) else {
        return;
    };
    if !crate::watcher::is_running() {
        return;
    }
    let cfg = Config::load();
    let agents: Vec<String> = cfg
        .workers
        .iter()
        .filter(|g| g.per_process)
        .flat_map(|g| g.processes.iter().cloned())
        .collect();
    let procs = process::snapshot();
    // The nearest agent is the one whose hook this is: a `claude -p` run by another claude
    // fires its own Stop and SessionEnd, which must not end the outer session. With its
    // creation time, so a recycled pid is never mistaken for the session.
    let pids: Vec<(u32, u64)> = hooks::agent_chain(&procs, std::process::id(), &agents)
        .into_iter()
        .take(1)
        .filter_map(|pid| process::cpu_times(pid).map(|(_, created)| (pid, created)))
        .collect();
    if pids.is_empty() {
        return;
    }
    command::send(&Command::AgentEvent { pids, event });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustle-claude-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn switching_on_and_off_round_trips_the_users_file() {
        let d = temp("sync");
        let settings = d.join(".claude").join("settings.json");
        let backup = d.join("backup.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let original = "{\n  \"model\": \"opus\",\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"notify\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";
        std::fs::write(&settings, original).unwrap();
        let exe = r"C:\Programs\Rustle\Rustle.exe";

        assert_eq!(sync_file(&settings, exe, true, &backup), Ok(true));
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            original,
            "backed up first"
        );
        let on: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert!(hooks::has_ours(&on, exe));
        assert_eq!(
            sync_file(&settings, exe, true, &backup),
            Ok(false),
            "nothing to do"
        );

        assert_eq!(sync_file(&settings, exe, false, &backup), Ok(true));
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            original,
            "off gives back the user's file byte for byte"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Manual, on a copy of a real settings file (never the file itself):
    /// `$env:RUSTLE_SETTINGS_COPY="C:\tmp\settings.json"; cargo test real_settings -- --ignored`
    #[test]
    #[ignore]
    fn real_settings_round_trip() {
        let src = PathBuf::from(std::env::var_os("RUSTLE_SETTINGS_COPY").expect("set the path"));
        let d = temp("real");
        let settings = d.join("settings.json");
        std::fs::copy(&src, &settings).unwrap();
        let original = std::fs::read_to_string(&settings).unwrap();
        let before: Value = serde_json::from_str(&original).unwrap();
        let exe = r"C:\Programs\Rustle\Rustle.exe";
        assert_eq!(sync_file(&settings, exe, true, &d.join("b.json")), Ok(true));
        let on: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert!(hooks::has_ours(&on, exe));
        assert_eq!(
            hooks::without_ours(on.clone()),
            before,
            "only Rustle's entries were added"
        );
        assert_eq!(
            sync_file(&settings, exe, false, &d.join("b.json")),
            Ok(true)
        );
        let off = std::fs::read_to_string(&settings).unwrap();
        let after: Value = serde_json::from_str(&off).unwrap();
        assert_eq!(after, before, "the same settings, every key in its place");
        println!("byte for byte: {}", off == original);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn never_touches_a_broken_file_and_never_creates_one_to_switch_off() {
        let d = temp("broken");
        let settings = d.join("settings.json");
        let backup = d.join("backup.json");
        assert_eq!(
            sync_file(&settings, "Rustle.exe", false, &backup),
            Ok(false)
        );
        assert!(!settings.exists());
        std::fs::write(&settings, "{ \"model\": ").unwrap();
        assert!(sync_file(&settings, "Rustle.exe", true, &backup).is_err());
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{ \"model\": ");
        let _ = std::fs::remove_dir_all(&d);
    }
}
