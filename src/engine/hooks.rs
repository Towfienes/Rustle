// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! What Claude Code itself says about a session, through its hooks, instead of guessing from
//! CPU. An agent waiting on a timer (`/loop`), a background task or a subagent uses almost no
//! CPU, and freezing it then meant the wait never ended. The hooks tell (docs:
//! code.claude.com/docs/en/hooks):
//!
//! * `Stop` carries `background_tasks` and `session_crons`: work still pending;
//! * `Notification` with `notification_type: "idle_prompt"` fires about 60 s after Claude
//!   finished, when nobody typed and no background agent runs: waiting for the user;
//! * `UserPromptSubmit` (also for `/loop` turns and background reports), `SubagentStart`:
//!   working again.
//!
//! An agent with hooks may only be frozen when it waits for the user and its last Stop left
//! nothing pending. Without hooks (not switched on, Codex, Gemini...), or when they have been
//! silent for hours, Rustle decides by CPU as before. Pure: no Win32 here.
use crate::config::any_matches;
use crate::sys::process::ProcInfo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// One hook call, reduced to what Rustle needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookEvent {
    /// A turn starts: the user's prompt, a `/loop` iteration or a background report.
    Prompt,
    /// A turn ended. `pending`: background tasks or scheduled wakeups remain.
    Stop {
        pending: bool,
    },
    SubagentStart,
    SubagentStop,
    /// Idle at the prompt, no background agent running.
    IdlePrompt,
    SessionEnd,
}

/// Read a hook's stdin JSON. Events Rustle does not use give None.
pub fn parse(json: &str) -> Option<HookEvent> {
    let v: Value = serde_json::from_str(json).ok()?;
    let non_empty = |k: &str| {
        v.get(k)
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    Some(match v.get("hook_event_name")?.as_str()? {
        "UserPromptSubmit" => HookEvent::Prompt,
        "Stop" => HookEvent::Stop {
            pending: non_empty("background_tasks") || non_empty("session_crons"),
        },
        "SubagentStart" => HookEvent::SubagentStart,
        "SubagentStop" => HookEvent::SubagentStop,
        "Notification" if v.get("notification_type")?.as_str()? == "idle_prompt" => {
            HookEvent::IdlePrompt
        }
        "SessionEnd" => HookEvent::SessionEnd,
        _ => return None,
    })
}

/// A turn with no word from the hooks for this long no longer counts as working: a session
/// whose hooks were removed mid-turn falls back to CPU.
pub const WORKING_TTL_SECS: u64 = 15 * 60;
/// Hooks silent for this long are not trusted to forbid or allow a freeze any more.
pub const STALE_SECS: u64 = 6 * 3600;

/// What the hooks said about one agent process, latest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentHook {
    /// Unix seconds of the last event.
    pub last: u64,
    working_since: Option<u64>,
    subagents: u32,
    /// The last Stop left background tasks or scheduled wakeups.
    pending: bool,
    /// Waiting at the prompt (idle_prompt since the last turn).
    idle: bool,
    ended: bool,
}

impl AgentHook {
    pub fn apply(&mut self, e: HookEvent, now: u64) {
        self.last = now;
        match e {
            HookEvent::Prompt => {
                self.working_since = Some(now);
                self.idle = false;
                self.pending = false;
            }
            HookEvent::SubagentStart => {
                self.subagents += 1;
                self.idle = false;
            }
            HookEvent::SubagentStop => self.subagents = self.subagents.saturating_sub(1),
            HookEvent::Stop { pending } => {
                self.working_since = None;
                self.subagents = 0;
                self.pending = pending;
                self.idle = false;
            }
            // sent only when no background agent runs: whatever was counted has finished
            HookEvent::IdlePrompt => {
                self.idle = true;
                self.subagents = 0;
            }
            HookEvent::SessionEnd => self.ended = true,
        }
    }

    /// In a turn or running subagents, and heard from recently enough to believe it.
    pub fn working(&self, now: u64) -> bool {
        !self.ended
            && now.saturating_sub(self.last) < WORKING_TTL_SECS
            && (self.working_since.is_some() || self.subagents > 0)
    }

    /// May this agent be frozen? None: the hooks know nothing useful (never heard, ended, or
    /// silent for hours), so CPU decides as before. Some(true) only when it waits for the user
    /// and its last turn left nothing pending.
    pub fn sleep_verdict(&self, now: u64) -> Option<bool> {
        if self.ended || self.last == 0 || now.saturating_sub(self.last) >= STALE_SECS {
            return None;
        }
        Some(self.idle && !self.pending && !self.working(now))
    }
}

/// The agent processes above `pid` (the hook's own process), nearest first. The hook does not
/// say which process it came from; Claude Code starts it, sometimes through a shell, so the
/// agent is an ancestor. Agent names are matched like the worker lists match them.
pub fn agent_chain(procs: &[ProcInfo], pid: u32, agents: &[String]) -> Vec<u32> {
    let parent: HashMap<u32, (u32, &str)> = procs
        .iter()
        .map(|p| (p.pid, (p.ppid, p.name.as_str())))
        .collect();
    let mut out = Vec::new();
    let mut p = pid;
    for _ in 0..16 {
        let Some(&(pp, _)) = parent.get(&p) else {
            break;
        };
        if pp == 0 || pp == p || out.contains(&pp) {
            break;
        }
        if parent
            .get(&pp)
            .is_some_and(|&(_, name)| any_matches(agents, name))
        {
            out.push(pp);
        }
        p = pp;
    }
    out
}

/// The argument hooks start Rustle with.
pub const HOOK_ARG: &str = "--agent-event";

/// The hook events Rustle listens to, with their matcher.
const EVENTS: &[(&str, Option<&str>)] = &[
    ("UserPromptSubmit", None),
    ("Stop", None),
    ("SubagentStart", None),
    ("SubagentStop", None),
    ("Notification", Some("idle_prompt")),
    ("SessionEnd", None),
];

/// A hook entry Rustle wrote: its own exe with `--agent-event`, wherever the exe lives now.
pub fn is_ours(hook: &Value) -> bool {
    let exe_ok = hook
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| {
            c.trim_matches('"')
                .rsplit(['\\', '/'])
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case("rustle.exe"))
        });
    let arg_ok = hook
        .get("args")
        .and_then(Value::as_array)
        .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some(HOOK_ARG));
    exe_ok && arg_ok
}

/// Settings without any of Rustle's hook entries; the user's own hooks and every other
/// setting stay as they are. Empty groups and events left behind by the removal go too.
pub fn without_ours(mut settings: Value) -> Value {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return settings;
    };
    let mut removed = false;
    for groups in hooks.values_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        for g in groups.iter_mut() {
            if let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = list.len();
                list.retain(|h| !is_ours(h));
                removed |= list.len() != before;
            }
        }
        groups.retain(|g| {
            g.get("hooks")
                .and_then(Value::as_array)
                .is_none_or(|l| !l.is_empty())
        });
    }
    if removed {
        hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
        if hooks.is_empty()
            && let Some(o) = settings.as_object_mut()
        {
            o.remove("hooks");
        }
    }
    settings
}

/// Settings with Rustle's hooks for `exe`, once each: asynchronous (they never hold Claude
/// up), started without a shell. Anything Rustle wrote before, at any path, is replaced.
pub fn with_ours(settings: Value, exe: &str) -> Value {
    let mut settings = without_ours(settings);
    if !settings.is_object() {
        settings = json!({});
    }
    let root = settings.as_object_mut().expect("an object");
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks = hooks.as_object_mut().expect("an object");
    for (event, matcher) in EVENTS {
        let entry = json!({
            "type": "command",
            "command": exe,
            "args": [HOOK_ARG],
            "async": true,
            "timeout": 10,
        });
        let mut group = json!({ "hooks": [entry] });
        if let Some(m) = matcher {
            group["matcher"] = json!(m);
        }
        let list = hooks.entry(*event).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        list.as_array_mut().expect("an array").push(group);
    }
    settings
}

/// Whether the settings carry exactly Rustle's current hooks for `exe`.
#[cfg(test)]
pub fn has_ours(settings: &Value, exe: &str) -> bool {
    &with_ours(settings.clone(), exe) == settings
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Users\me\AppData\Local\Programs\Rustle\Rustle.exe";

    #[test]
    fn reads_the_events_rustle_needs() {
        let p = |s: &str| parse(s);
        assert_eq!(
            p(r#"{"session_id":"a","hook_event_name":"UserPromptSubmit","prompt":"hi"}"#),
            Some(HookEvent::Prompt)
        );
        assert_eq!(
            p(r#"{"hook_event_name":"Stop","background_tasks":[],"session_crons":[]}"#),
            Some(HookEvent::Stop { pending: false })
        );
        assert_eq!(
            p(r#"{"hook_event_name":"Stop","stop_hook_active":false}"#),
            Some(HookEvent::Stop { pending: false }),
            "older versions send neither array"
        );
        assert_eq!(
            p(r#"{"hook_event_name":"Stop","background_tasks":[],
                 "session_crons":[{"id":"1","schedule":"*/20 * * * *","recurring":true}]}"#),
            Some(HookEvent::Stop { pending: true }),
            "a /loop wakeup is pending work"
        );
        assert_eq!(
            p(r#"{"hook_event_name":"Stop","background_tasks":[{"id":"b1"}],"session_crons":[]}"#),
            Some(HookEvent::Stop { pending: true })
        );
        assert_eq!(
            p(
                r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","message":"x"}"#
            ),
            Some(HookEvent::IdlePrompt)
        );
        assert_eq!(
            p(r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#),
            None
        );
        assert_eq!(p(r#"{"hook_event_name":"PreToolUse"}"#), None);
        assert_eq!(p("not json"), None);
    }

    #[test]
    fn freezes_only_when_waiting_for_the_user_with_nothing_pending() {
        let mut h = AgentHook::default();
        assert_eq!(h.sleep_verdict(100), None, "never heard: CPU decides");
        h.apply(HookEvent::Prompt, 100);
        assert!(h.working(150));
        assert_eq!(h.sleep_verdict(150), Some(false));
        h.apply(HookEvent::Stop { pending: false }, 200);
        assert!(!h.working(210));
        assert_eq!(h.sleep_verdict(210), Some(false), "not idle_prompt yet");
        h.apply(HookEvent::IdlePrompt, 260);
        assert_eq!(h.sleep_verdict(300), Some(true));
    }

    #[test]
    fn a_scheduled_wakeup_or_background_task_forbids_freezing() {
        let mut h = AgentHook::default();
        h.apply(HookEvent::Prompt, 100);
        h.apply(HookEvent::Stop { pending: true }, 200);
        h.apply(HookEvent::IdlePrompt, 260);
        assert_eq!(h.sleep_verdict(1000), Some(false));
        // the /loop fires: a new turn, then it ends with nothing left
        h.apply(HookEvent::Prompt, 1300);
        h.apply(HookEvent::Stop { pending: false }, 1400);
        h.apply(HookEvent::IdlePrompt, 1460);
        assert_eq!(h.sleep_verdict(1500), Some(true));
    }

    #[test]
    fn subagents_keep_it_working() {
        let mut h = AgentHook::default();
        h.apply(HookEvent::SubagentStart, 100);
        h.apply(HookEvent::SubagentStart, 101);
        h.apply(HookEvent::SubagentStop, 200);
        assert!(h.working(210));
        h.apply(HookEvent::SubagentStop, 300);
        h.apply(HookEvent::IdlePrompt, 360);
        assert_eq!(h.sleep_verdict(400), Some(true));
    }

    #[test]
    fn silent_hooks_fall_back_to_cpu() {
        let mut h = AgentHook::default();
        h.apply(HookEvent::Prompt, 100);
        assert!(
            !h.working(100 + WORKING_TTL_SECS),
            "a turn with no Stop expires"
        );
        h.apply(HookEvent::Stop { pending: true }, 200);
        assert_eq!(h.sleep_verdict(200 + STALE_SECS), None);
        let mut e = AgentHook::default();
        e.apply(HookEvent::IdlePrompt, 100);
        e.apply(HookEvent::SessionEnd, 110);
        assert_eq!(e.sleep_verdict(120), None);
    }

    #[test]
    fn finds_the_agent_above_the_hook() {
        let p = |pid, ppid, name: &str| ProcInfo {
            pid,
            ppid,
            name: name.into(),
        };
        // measured on Windows 11: Orca -> powershell -> claude.exe -> cmd -> the hook
        let procs = vec![
            p(1, 0, "orca"),
            p(2, 1, "powershell"),
            p(3, 2, "claude"),
            p(4, 3, "cmd"),
            p(5, 4, "rustle"),
            p(9, 3, "node"),
        ];
        let agents = vec!["claude".to_string(), "codex".to_string()];
        assert_eq!(agent_chain(&procs, 5, &agents), vec![3]);
        // claude started by claude: both, nearest first
        let nested = vec![p(3, 2, "claude"), p(6, 3, "claude"), p(7, 6, "rustle")];
        assert_eq!(agent_chain(&nested, 7, &agents), vec![6, 3]);
        assert!(agent_chain(&procs, 5, &["gemini".to_string()]).is_empty());
        // a parent loop ends
        let looped = vec![p(1, 2, "claude"), p(2, 1, "claude"), p(3, 1, "rustle")];
        assert_eq!(agent_chain(&looped, 3, &agents), vec![1, 2]);
    }

    #[test]
    fn adds_its_hooks_once_and_keeps_the_users_own() {
        let user = json!({
            "model": "opus",
            "hooks": {
                "Stop": [{"hooks": [{"type": "command", "command": "notify-send done"}]}],
                "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "guard"}]}]
            },
            "permissions": {"allow": ["Bash(git *)"]}
        });
        let ours = with_ours(user.clone(), EXE);
        assert_eq!(with_ours(ours.clone(), EXE), ours, "idempotent");
        assert!(has_ours(&ours, EXE));
        assert!(!has_ours(&user, EXE));
        let stop = ours["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "the user's Stop hook and Rustle's");
        assert_eq!(stop[0]["hooks"][0]["command"], "notify-send done");
        assert_eq!(stop[1]["hooks"][0]["args"], json!([HOOK_ARG]));
        assert_eq!(stop[1]["hooks"][0]["async"], json!(true));
        assert_eq!(ours["hooks"]["Notification"][0]["matcher"], "idle_prompt");
        // keys keep their order (serde_json preserve_order): the user's file barely changes
        let keys: Vec<&String> = ours.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["model", "hooks", "permissions"]);
        // and removing gives back exactly what the user had
        assert_eq!(without_ours(ours), user);
    }

    #[test]
    fn a_moved_exe_replaces_the_old_entries() {
        let old = with_ours(json!({}), r"D:\old\Rustle.exe");
        let new = with_ours(old, EXE);
        let stop = new["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 1);
        assert_eq!(stop[0]["hooks"][0]["command"], EXE);
        assert!(!has_ours(&new, r"D:\old\Rustle.exe"));
    }

    #[test]
    fn removing_from_settings_without_hooks_changes_nothing() {
        let s = json!({"model": "sonnet"});
        assert_eq!(without_ours(s.clone()), s);
        assert_eq!(without_ours(with_ours(s.clone(), EXE)), s);
        // a user hook that merely calls some other Rustle.exe with other args stays
        let theirs = json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": EXE, "args": ["--restore"]}
        ]}]}});
        assert_eq!(without_ours(theirs.clone()), theirs);
    }
}
