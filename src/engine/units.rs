// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Group the process tree into worker units.
//!
//! A unit is a worker root plus every descendant that is not itself a worker root,
//! a game or protected. Orca hosts terminals that run Claude, so the Orca unit stops
//! where a Claude unit begins: each agent session is judged on its own activity.
use crate::config::{Config, any_matches};
use crate::sys::process::ProcInfo;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnitKey {
    pub group: usize,
    /// Root pid for per-process groups, 0 for whole-app groups.
    pub root: u32,
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub key: UnitKey,
    pub label: String,
    /// Root process name (normalized), for "never rest".
    pub process: String,
    pub roots: Vec<u32>,
    /// Roots and their descendants, minus games and protected processes.
    pub pids: Vec<u32>,
}

pub fn build_units(procs: &[ProcInfo], cfg: &Config, kids: &HashMap<u32, Vec<u32>>) -> Vec<Unit> {
    let by_pid: HashMap<u32, &ProcInfo> = procs.iter().map(|p| (p.pid, p)).collect();

    let group_of = |name: &str| {
        cfg.workers
            .iter()
            .position(|g| g.enabled && any_matches(&g.processes, name))
    };

    // A root is a worker process whose parent is not in the same group
    // (claude spawning claude stays one session).
    let mut roots: Vec<(usize, &ProcInfo)> = Vec::new();
    for p in procs {
        let Some(g) = group_of(&p.name) else { continue };
        let parent_same = by_pid
            .get(&p.ppid)
            .is_some_and(|parent| parent.pid != p.pid && group_of(&parent.name) == Some(g));
        if !parent_same {
            roots.push((g, p));
        }
    }
    let root_set: HashSet<u32> = roots.iter().map(|(_, p)| p.pid).collect();
    let excluded =
        |name: &str| any_matches(&cfg.games, name) || any_matches(&cfg.never_touch, name);

    let collect = |root: u32| -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) {
                continue;
            }
            if pid != root && root_set.contains(&pid) {
                continue; // another unit's root: its subtree belongs to that unit
            }
            if let Some(p) = by_pid.get(&pid)
                && excluded(&p.name)
            {
                continue;
            }
            out.push(pid);
            if let Some(c) = kids.get(&pid) {
                stack.extend(c.iter().copied());
            }
        }
        out
    };

    let mut units: Vec<Unit> = Vec::new();
    for (g, p) in &roots {
        let group = &cfg.workers[*g];
        let key = UnitKey {
            group: *g,
            root: if group.per_process { p.pid } else { 0 },
        };
        let pids = collect(p.pid);
        if pids.is_empty() {
            continue;
        }
        if let Some(u) = units.iter_mut().find(|u| u.key == key) {
            u.roots.push(p.pid);
            u.pids.extend(pids);
        } else {
            let label = if group.per_process {
                format!("{} #{}", p.name, p.pid)
            } else {
                group.name.clone()
            };
            units.push(Unit {
                key,
                label,
                process: p.name.clone(),
                roots: vec![p.pid],
                pids,
            });
        }
    }
    units.sort_by_key(|u| u.key);
    units
}

/// 100 ns FILETIME ticks in one second.
const SECOND: u64 = 10_000_000;

fn is_console_host(name: &str) -> bool {
    name == "openconsole" || name == "conhost"
}

/// The console an agent reads its keyboard from, so typing in its terminal can wake it.
///
/// A terminal app (Orca, Windows Terminal) makes a pseudo console and then the shell, both as
/// its own children, a few ms apart. The shell's console is the console host created just
/// before the shell and after the previous shell of the same terminal (tabs restored at once
/// still pair up). A classic console window's host is instead a child of the shell.
/// `created` gives a process's creation time; `None` when it cannot be read.
pub fn console_of(
    procs: &[ProcInfo],
    created: &dyn Fn(u32) -> Option<u64>,
    root: u32,
) -> Option<u32> {
    let by_pid: HashMap<u32, &ProcInfo> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut shell = *by_pid.get(&root)?;
    // walk up a few levels: claude <- pwsh <- Orca, or claude <- cmd <- pwsh <- Orca
    for level in 0..4 {
        let host = *by_pid.get(&shell.ppid)?;
        let born = created(shell.pid)?;
        // classic console window: the host is the shell's own child (never the agent's own
        // children: those are consoles it made for its tools)
        if let Some(c) = procs.iter().find(|p| {
            level > 0
                && p.ppid == shell.pid
                && is_console_host(&p.name)
                && created(p.pid).is_some_and(|t| t >= born && t - born < SECOND)
        }) {
            return Some(c.pid);
        }
        // terminal app: the pseudo console made just before this shell
        let siblings: Vec<(u32, u64, bool)> = procs
            .iter()
            .filter(|p| p.ppid == host.pid && p.pid != shell.pid)
            .filter_map(|p| Some((p.pid, created(p.pid)?, is_console_host(&p.name))))
            .collect();
        let prev_shell = siblings
            .iter()
            .filter(|(_, t, console)| !console && *t < born)
            .map(|(_, t, _)| *t)
            .max();
        if let Some((pid, _, _)) = siblings
            .iter()
            .filter(|(_, t, console)| {
                *console && *t <= born && prev_shell.is_none_or(|p| *t > p) && born - *t < SECOND
            })
            .max_by_key(|(_, t, _)| *t)
        {
            return Some(*pid);
        }
        shell = host;
    }
    None
}

/// `roots` and every process started under them, children before parents: ending them in this
/// order leaves no orphan (an agent's MCP servers go with it). Each pid appears once.
pub fn tree_children_first(roots: &[u32], procs: &[ProcInfo]) -> Vec<u32> {
    let mut seen: std::collections::HashSet<u32> = roots.iter().copied().collect();
    let mut order: Vec<u32> = roots.to_vec();
    let mut i = 0;
    while i < order.len() {
        let parent = order[i];
        for p in procs {
            if p.ppid == parent && p.pid != parent && seen.insert(p.pid) {
                order.push(p.pid);
            }
        }
        i += 1;
    }
    order.reverse();
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::process::children_map;

    #[test]
    fn a_tree_ends_children_first() {
        let procs = vec![
            p(1, 0, "explorer"),
            p(10, 1, "claude"),
            p(11, 10, "node"),
            p(12, 11, "python"),
            p(20, 1, "chrome"),
            p(30, 30, "loop"), // its own parent
        ];
        let order = tree_children_first(&[10], &procs);
        assert_eq!(
            order,
            vec![12, 11, 10],
            "deepest first, root last, siblings untouched"
        );
        assert_eq!(tree_children_first(&[30], &procs), vec![30]);
    }

    fn p(pid: u32, ppid: u32, name: &str) -> ProcInfo {
        ProcInfo {
            pid,
            ppid,
            name: name.into(),
        }
    }

    #[test]
    fn orca_stops_where_claude_starts() {
        let procs = vec![
            p(1, 0, "explorer"),
            p(10, 1, "orca"),
            p(11, 10, "orca"),
            p(12, 10, "pwsh"),
            p(20, 12, "claude"),
            p(21, 20, "node"),
            p(22, 21, "node"),
            p(30, 12, "claude"),
            p(40, 1, "chrome"),
            p(41, 40, "chrome"),
        ];
        let cfg = Config::default();
        let units = build_units(&procs, &cfg, &children_map(&procs));
        let find = |label: &str| units.iter().find(|u| u.label.contains(label)).unwrap();

        let orca = find("Orca");
        assert_eq!(orca.roots, vec![10]);
        let mut o = orca.pids.clone();
        o.sort();
        assert_eq!(o, vec![10, 11, 12]);

        let c20 = find("#20");
        let mut c = c20.pids.clone();
        c.sort();
        assert_eq!(c, vec![20, 21, 22]);
        assert!(find("#30").pids == vec![30]);
        assert_eq!(find("Browsers").pids.len(), 2);
    }

    #[test]
    fn games_and_protected_are_never_part_of_a_unit() {
        let procs = vec![
            p(10, 0, "chrome"),
            p(11, 10, "robloxplayerbeta"),
            p(12, 10, "discord"),
        ];
        let units = build_units(&procs, &Config::default(), &children_map(&procs));
        assert_eq!(units[0].pids, vec![10]);
    }

    #[test]
    fn whole_app_groups_merge_separate_trees() {
        let procs = vec![p(10, 0, "orca"), p(20, 5, "orca"), p(21, 20, "openconsole")];
        let units = build_units(&procs, &Config::default(), &children_map(&procs));
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].roots.len(), 2);
        assert_eq!(units[0].pids.len(), 3);
    }
    fn proc(pid: u32, ppid: u32, name: &str) -> ProcInfo {
        ProcInfo {
            pid,
            ppid,
            name: name.into(),
        }
    }

    /// Orca restoring three tabs at once: console, shell, console, shell, console, shell.
    #[test]
    fn finds_each_agents_own_console_in_a_terminal_app() {
        let ms = 10_000u64;
        let procs = vec![
            proc(1, 0, "orca"),
            proc(10, 1, "openconsole"),
            proc(11, 1, "pwsh"),
            proc(20, 1, "openconsole"),
            proc(21, 1, "pwsh"),
            proc(30, 1, "openconsole"),
            proc(31, 1, "pwsh"),
            proc(111, 11, "claude"),
            proc(211, 21, "cmd"),
            proc(212, 211, "claude"),
            proc(311, 31, "opencode"),
            // a console the agent made for its own tool: not its terminal
            proc(112, 111, "conhost"),
        ];
        let born = |pid: u32| {
            Some(match pid {
                10 => 0,
                11 => 30 * ms,
                20 => 40 * ms,
                21 => 70 * ms,
                30 => 80 * ms,
                31 => 110 * ms,
                _ => 5000 * ms,
            })
        };
        assert_eq!(console_of(&procs, &born, 111), Some(10));
        assert_eq!(console_of(&procs, &born, 212), Some(20));
        assert_eq!(console_of(&procs, &born, 311), Some(30));
    }

    #[test]
    fn finds_a_classic_console_window() {
        let procs = vec![
            proc(1, 0, "explorer"),
            proc(2, 1, "cmd"),
            proc(3, 2, "conhost"),
            proc(4, 2, "codex"),
        ];
        let born = |pid: u32| Some(if pid == 3 { 100_000 } else { 0 });
        assert_eq!(console_of(&procs, &born, 4), Some(3));
    }

    #[test]
    fn no_console_means_no_answer() {
        let procs = vec![proc(1, 0, "services"), proc(2, 1, "codex")];
        assert_eq!(console_of(&procs, &|_| Some(0), 2), None);
    }
}
