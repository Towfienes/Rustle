//! Group the process tree into worker units.
//!
//! A unit is a worker root plus every descendant that is not itself a worker root,
//! a game or protected. Orca hosts terminals that run Claude, so the Orca unit stops
//! where a Claude unit begins: each agent session is judged on its own activity.
use crate::config::{Config, any_matches};
use crate::sys::process::{ProcInfo, children_map};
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

pub fn build_units(procs: &[ProcInfo], cfg: &Config) -> Vec<Unit> {
    let by_pid: HashMap<u32, &ProcInfo> = procs.iter().map(|p| (p.pid, p)).collect();
    let kids = children_map(procs);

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

#[cfg(test)]
mod tests {
    use super::*;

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
        let units = build_units(&procs, &cfg);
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
        let procs = vec![p(10, 0, "chrome"), p(11, 10, "javaw"), p(12, 10, "discord")];
        let units = build_units(&procs, &Config::default());
        assert_eq!(units[0].pids, vec![10]);
    }

    #[test]
    fn whole_app_groups_merge_separate_trees() {
        let procs = vec![p(10, 0, "orca"), p(20, 5, "orca"), p(21, 20, "openconsole")];
        let units = build_units(&procs, &Config::default());
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].roots.len(), 2);
        assert_eq!(units[0].pids.len(), 3);
    }
}
