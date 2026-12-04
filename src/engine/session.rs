//! A gaming session: start, tick, restore. This is where the brain's decisions
//! meet the OS.
use super::brain::{Action, Brain, Phase, Sample};
use super::status::{GameStatus, SessionFile, Status, Touched, UnitStatus, unix_now};
use super::units::{Unit, UnitKey, build_units};
use crate::config::{Config, any_matches};
use crate::sys::ffi::{BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
use crate::sys::{memory, process, system};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

const MB: f64 = 1024.0 * 1024.0;
const LANGUAGE_SERVER_HINTS: &[&str] = &[
    "typescript-language-server",
    "tsserver",
    "pyright",
    "language-server",
    "langserver",
    "vscode-json-languageserver",
];
const LANGUAGE_SERVER_EXES: &[&str] = &["rust-analyzer", "gopls", "clangd", "omnisharp"];

/// Per-pid CPU bookkeeping between ticks.
#[derive(Clone, Copy)]
struct CpuMark {
    /// CPU cycles so far.
    cpu: u64,
    created: u64,
}

pub struct Session {
    pub cfg: Config,
    brain: Brain,
    file: SessionFile,
    t0: Instant,
    prev_cpu: HashMap<u32, CpuMark>,
    prev_at: Instant,
    units: HashMap<UnitKey, Unit>,
    boosted_games: HashSet<u32>,
    last_game_seen: Option<u64>,
    game_prompted: bool,
    log: VecDeque<String>,
    free_at_start_gb: f64,
    freed_at_start_gb: f64,
    self_pid: u32,
    /// Nominal CPU clock for cycle-to-time conversion.
    mhz: f64,
}

/// CPU cycles to milliseconds of CPU time at the nominal clock.
fn cycles_to_ms(cycles: u64, mhz: f64) -> f64 {
    cycles as f64 / (mhz * 1000.0)
}

/// Measure CPU (ms per second) over `window` for the given pids.
fn cpu_over(pids: &[u32], window: std::time::Duration) -> HashMap<u32, f64> {
    let mhz = system::cpu_mhz();
    let before: HashMap<u32, u64> = pids
        .iter()
        .filter_map(|&p| process::cpu_cycles(p).map(|(c, _)| (p, c)))
        .collect();
    std::thread::sleep(window);
    let secs = window.as_secs_f64();
    before
        .into_iter()
        .filter_map(|(p, c0)| {
            process::cpu_cycles(p)
                .map(|(c1, _)| (p, cycles_to_ms(c1.saturating_sub(c0), mhz) / secs))
        })
        .collect()
}

/// Units doing work right now, for the "agents still running" warning.
/// A 3 s sample: long enough to smooth over an idle session's occasional redraw.
pub fn busy_units_now(cfg: &Config) -> Vec<String> {
    let procs = process::snapshot();
    let units = build_units(&procs, cfg);
    let all: Vec<u32> = units.iter().flat_map(|u| u.pids.iter().copied()).collect();
    let cpu = cpu_over(&all, std::time::Duration::from_secs(3));
    let busy_cpu = cfg.busy_cpu_ms_per_sec;
    units
        .into_iter()
        .filter(|u| {
            let root: f64 = u.roots.iter().filter_map(|p| cpu.get(p)).sum();
            let tree: f64 = u.pids.iter().filter_map(|p| cpu.get(p)).sum();
            root > busy_cpu || tree > busy_cpu * super::brain::TREE_FACTOR
        })
        .map(|u| u.label)
        .collect()
}

impl Session {
    /// Turn gaming mode on.
    pub fn start(cfg: Config) -> Session {
        memory::enable_boost_privileges();
        let mut s = Session {
            brain: Brain::new(cfg.busy_cpu_ms_per_sec, cfg.free_ram_floor_gb),
            // A leftover file means the last session never restored: keep its originals.
            file: SessionFile::load().unwrap_or_else(|| SessionFile {
                started_at: unix_now(),
                ..Default::default()
            }),
            t0: Instant::now(),
            prev_cpu: HashMap::new(),
            prev_at: Instant::now(),
            units: HashMap::new(),
            boosted_games: HashSet::new(),
            last_game_seen: None,
            game_prompted: false,
            log: VecDeque::new(),
            free_at_start_gb: memory::info().free_gb,
            freed_at_start_gb: 0.0,
            self_pid: std::process::id(),
            mhz: system::cpu_mhz(),
            cfg,
        };
        s.note(format!(
            "Gaming mode on. Free RAM {:.1} GB.",
            s.free_at_start_gb
        ));

        // 1. Close background apps, remembering the windowed ones to reopen later.
        let procs = process::snapshot();
        let windowed = process::pids_with_windows();
        let mut closed: HashMap<String, (usize, f64)> = HashMap::new();
        for p in &procs {
            if p.pid == s.self_pid
                || !any_matches(&s.cfg.close_apps, &p.name)
                || s.protected(&p.name)
            {
                continue;
            }
            let ram = process::working_set(p.pid) as f64 / MB;
            if windowed.contains(&p.pid)
                && let Some(path) = process::image_path(p.pid)
                && !s.file.relaunch.contains(&path)
            {
                s.file.relaunch.push(path);
            }
            if process::kill(p.pid) {
                let e = closed.entry(p.name.clone()).or_default();
                e.0 += 1;
                e.1 += ram;
            }
        }
        for (name, (n, ram)) in closed {
            s.note(format!("Closed {name} x{n} ({ram:.0} MB)"));
        }

        // 2. Pause services, all at once (each stop can take seconds).
        let stopped: Vec<(String, bool)> = std::thread::scope(|scope| {
            let jobs: Vec<_> = s
                .cfg
                .services
                .iter()
                .map(|name| {
                    scope.spawn(move || {
                        let ok = system::service_running(name) && system::stop_service(name);
                        (name.clone(), ok)
                    })
                })
                .collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        });
        for (name, ok) in stopped {
            if ok {
                if !s.file.stopped_services.contains(&name) {
                    s.file.stopped_services.push(name.clone());
                }
                s.note(format!("Paused service {name}"));
            }
        }

        // 3. Power plan.
        if s.cfg.switch_power_plan {
            if s.file.prev_power_plan.is_none() {
                s.file.prev_power_plan = system::active_power_plan();
            }
            if system::set_power_plan(system::HIGH_PERFORMANCE) {
                s.note("Power plan: High performance".into());
            }
        }
        if s.cfg.block_sleep {
            system::block_sleep(true);
        }

        // 4. Trim plain background processes (never workers, games, protected or the app in front).
        if s.cfg.trim_background_on_start {
            let units = build_units(&procs, &s.cfg);
            let in_units: HashSet<u32> = units
                .iter()
                .flat_map(|u| u.roots.iter().chain(u.pids.iter()).copied())
                .collect();
            let worker_names = |n: &str| s.cfg.workers.iter().any(|g| any_matches(&g.processes, n));
            let fg = process::foreground_pid();
            let mut n = 0;
            for p in &procs {
                if p.pid <= 4
                    || p.pid == s.self_pid
                    || Some(p.pid) == fg
                    || in_units.contains(&p.pid)
                    || worker_names(&p.name)
                    || s.protected(&p.name)
                {
                    continue;
                }
                if process::trim(p.pid) {
                    n += 1;
                }
            }
            memory::purge_standby();
            s.note(format!(
                "Trimmed {n} background processes and cleared the standby cache"
            ));
        }

        let after = memory::info().free_gb;
        s.freed_at_start_gb = (after - s.free_at_start_gb).max(0.0);
        s.note(format!(
            "Free RAM now {after:.1} GB (+{:.1} GB)",
            s.freed_at_start_gb
        ));
        s.file.save();
        s
    }

    fn protected(&self, name: &str) -> bool {
        any_matches(&self.cfg.never_touch, name) || any_matches(&self.cfg.games, name)
    }

    fn note(&mut self, line: String) {
        // time since gaming mode started
        let e = self.t0.elapsed().as_secs();
        self.log
            .push_back(format!("[{:02}:{:02}] {line}", e / 60, e % 60));
        while self.log.len() > 40 {
            self.log.pop_front();
        }
    }

    fn now(&self) -> u64 {
        self.t0.elapsed().as_secs()
    }

    /// One watcher tick. Returns true when every game has been gone long enough to ask about restoring.
    pub fn tick(&mut self) -> bool {
        let now = self.now();
        let procs = process::snapshot();
        let names: HashMap<u32, &str> = procs.iter().map(|p| (p.pid, p.name.as_str())).collect();

        // CPU deltas
        let elapsed = self.prev_at.elapsed().as_secs_f64().max(0.5);
        self.prev_at = Instant::now();
        let mut cpu: HashMap<u32, f64> = HashMap::new();
        let mut next: HashMap<u32, CpuMark> = HashMap::with_capacity(procs.len());
        let units = build_units(&procs, &self.cfg);
        for u in &units {
            for &pid in &u.pids {
                if let Some((c, created)) = process::cpu_cycles(pid) {
                    if let Some(prev) = self.prev_cpu.get(&pid).filter(|m| m.created == created) {
                        cpu.insert(
                            pid,
                            cycles_to_ms(c.saturating_sub(prev.cpu), self.mhz) / elapsed,
                        );
                    }
                    next.insert(pid, CpuMark { cpu: c, created });
                }
            }
        }
        let first_tick = self.prev_cpu.is_empty();
        self.prev_cpu = next;

        // Which unit is in front?
        let fg = process::foreground_pid();
        let samples: Vec<Sample> = units
            .iter()
            .map(|u| {
                let root_cpu: f64 = u.roots.iter().filter_map(|p| cpu.get(p)).sum();
                let tree_cpu: f64 = u.pids.iter().filter_map(|p| cpu.get(p)).sum();
                Sample {
                    key: u.key,
                    idle_secs: self.cfg.workers[u.key.group].idle_secs,
                    // no baseline on the first tick: no measurement rather than a zero
                    root_cpu: (!first_tick).then_some(root_cpu),
                    tree_cpu: (!first_tick).then_some(tree_cpu),
                    has_busy_marker: u.pids.iter().any(|p| {
                        names
                            .get(p)
                            .is_some_and(|n| any_matches(&self.cfg.busy_markers, n))
                    }),
                    focused: fg.is_some_and(|f| u.pids.contains(&f)),
                }
            })
            .collect();

        let mem = memory::info();
        let actions = self.brain.tick(now, &samples, mem.free_gb);
        self.units = units.into_iter().map(|u| (u.key, u)).collect();
        let mut changed = false;
        for a in actions {
            changed = true;
            match a {
                Action::Rest(k) => self.rest(k, &names),
                Action::Wake(k) => self.wake(k),
                Action::Trim(k) => self.trim(k),
                Action::PurgeStandby => {
                    if memory::purge_standby() {
                        let free = memory::info().free_gb;
                        self.note(format!(
                            "RAM under {:.1} GB: cleared standby cache ({free:.1} GB free)",
                            self.cfg.free_ram_floor_gb
                        ));
                    }
                }
            }
        }

        // Games: High priority once per process.
        let mut games = Vec::new();
        for p in &procs {
            if !any_matches(&self.cfg.games, &p.name) {
                continue;
            }
            games.push(GameStatus {
                name: p.name.clone(),
                pid: p.pid,
                ram_mb: process::working_set(p.pid) as f64 / MB,
            });
            if self.boosted_games.insert(p.pid) {
                self.remember(p.pid);
                if process::set_priority(p.pid, HIGH_PRIORITY_CLASS) {
                    self.note(format!("Game {} -> High priority", p.name));
                    changed = true;
                }
            }
        }
        self.boosted_games.retain(|pid| names.contains_key(pid));
        let mut prompt = false;
        if !games.is_empty() {
            self.last_game_seen = Some(now);
            self.game_prompted = false;
        } else if let Some(t) = self.last_game_seen
            && !self.game_prompted
            && now.saturating_sub(t) >= self.cfg.game_gone_prompt_secs
        {
            self.game_prompted = true;
            prompt = true;
        }

        if changed {
            self.file.save();
        }
        self.write_status(mem, games, &cpu);
        prompt
    }

    /// Record a process's original priority before the first change.
    fn remember(&mut self, pid: u32) {
        if self.file.touched.iter().any(|t| t.pid == pid) {
            return;
        }
        if let (Some(priority), Some((_, created))) =
            (process::priority(pid), process::cpu_times(pid))
        {
            self.file.touched.push(Touched {
                pid,
                created,
                priority,
            });
        }
    }

    fn unit_ram(&self, k: &UnitKey) -> f64 {
        self.units
            .get(k)
            .map(|u| {
                u.pids
                    .iter()
                    .map(|&p| process::working_set(p) as f64)
                    .sum::<f64>()
                    / MB
            })
            .unwrap_or(0.0)
    }

    fn rest(&mut self, k: UnitKey, names: &HashMap<u32, &str>) {
        let Some(unit) = self.units.get(&k).cloned() else {
            return;
        };
        for &pid in &unit.pids {
            self.remember(pid);
            process::set_priority(pid, BELOW_NORMAL_PRIORITY_CLASS);
            process::set_eco_qos(pid, true);
            process::set_memory_priority(pid, true);
        }
        let mut extra = String::new();
        let group = &self.cfg.workers[k.group];
        if group.per_process && self.cfg.close_idle_language_servers {
            let freed = close_language_servers(&unit, names);
            if freed > 0.0 {
                extra = format!(", closed its language servers ({freed:.0} MB)");
            }
        }
        let ram = self.unit_ram(&k);
        self.note(format!(
            "{} is idle: resting ({ram:.0} MB){extra}",
            unit.label
        ));
    }

    fn wake(&mut self, k: UnitKey) {
        let Some(unit) = self.units.get(&k).cloned() else {
            return;
        };
        for &pid in &unit.pids {
            self.restore_pid(pid);
        }
        self.note(format!("{} is active again: back to normal", unit.label));
    }

    fn restore_pid(&mut self, pid: u32) {
        let original = self
            .file
            .touched
            .iter()
            .position(|t| t.pid == pid)
            .map(|i| self.file.touched.remove(i));
        let alive = process::cpu_times(pid);
        if let (Some(t), Some((_, created))) = (&original, alive)
            && t.created != created
        {
            return; // pid was recycled
        }
        let priority = original
            .map(|t| t.priority)
            .unwrap_or(NORMAL_PRIORITY_CLASS);
        process::set_priority(pid, priority);
        process::set_eco_qos(pid, false);
        process::set_memory_priority(pid, false);
    }

    fn trim(&mut self, k: UnitKey) {
        let Some(unit) = self.units.get(&k).cloned() else {
            return;
        };
        let before = self.unit_ram(&k);
        for &pid in &unit.pids {
            process::trim(pid);
        }
        let after = self.unit_ram(&k);
        self.note(format!(
            "RAM tight: trimmed idle {} (-{:.0} MB)",
            unit.label,
            (before - after).max(0.0)
        ));
    }

    fn write_status(&self, mem: memory::MemInfo, games: Vec<GameStatus>, cpu: &HashMap<u32, f64>) {
        let now = self.now();
        let mut units: Vec<UnitStatus> = self
            .units
            .values()
            .map(|u| UnitStatus {
                label: u.label.clone(),
                group: self.cfg.workers[u.key.group].name.clone(),
                phase: Some(self.brain.phase(&u.key)),
                quiet_secs: self.brain.quiet_for(&u.key, now),
                ram_mb: u
                    .pids
                    .iter()
                    .map(|&p| process::working_set(p) as f64)
                    .sum::<f64>()
                    / MB,
                cpu: u.pids.iter().filter_map(|p| cpu.get(p)).sum(),
                procs: u.pids.len(),
            })
            .collect();
        units.sort_by(|a, b| a.group.cmp(&b.group).then(b.ram_mb.total_cmp(&a.ram_mb)));
        Status {
            running: true,
            watcher_pid: self.self_pid,
            updated_at: unix_now(),
            started_at: self.file.started_at,
            mem,
            free_at_start_gb: self.free_at_start_gb,
            freed_at_start_gb: self.freed_at_start_gb,
            units,
            games,
            log: self.log.iter().cloned().collect(),
        }
        .save();
    }

    /// Turn gaming mode off and put everything back.
    pub fn restore(mut self) {
        let pids: Vec<u32> = self.file.touched.iter().map(|t| t.pid).collect();
        for pid in pids {
            self.restore_pid(pid);
        }
        let file = std::mem::take(&mut self.file);
        restore_rest(&file);
        if self.cfg.block_sleep {
            system::block_sleep(false);
        }
        SessionFile::delete();
        Status {
            running: false,
            updated_at: unix_now(),
            mem: memory::info(),
            ..Default::default()
        }
        .save();
    }

    pub fn phase_counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for k in self.units.keys() {
            match self.brain.phase(k) {
                Phase::Working => c.0 += 1,
                Phase::Resting => c.1 += 1,
                Phase::Trimmed => c.2 += 1,
            }
        }
        c
    }
}

/// Services, power plan and app relaunch: the parts of a restore that need no live session.
fn restore_rest(file: &SessionFile) {
    for name in &file.stopped_services {
        system::start_service(name);
    }
    if let Some(plan) = &file.prev_power_plan {
        system::set_power_plan(plan);
    }
    for path in &file.relaunch {
        if std::path::Path::new(path).exists() {
            system::launch_unelevated(path);
        }
    }
}

/// Undo a session whose watcher is gone (crash, reboot, killed).
pub fn restore_orphaned() -> bool {
    let Some(file) = SessionFile::load() else {
        return false;
    };
    for t in &file.touched {
        if process::cpu_times(t.pid).is_some_and(|(_, c)| c == t.created) {
            process::set_priority(t.pid, t.priority);
            process::set_eco_qos(t.pid, false);
            process::set_memory_priority(t.pid, false);
        }
    }
    restore_rest(&file);
    SessionFile::delete();
    Status {
        running: false,
        updated_at: unix_now(),
        mem: memory::info(),
        ..Default::default()
    }
    .save();
    true
}

/// Close language servers inside an idle agent session. They restart on the next request.
fn close_language_servers(unit: &Unit, names: &HashMap<u32, &str>) -> f64 {
    let procs = process::snapshot();
    let kids = process::children_map(&procs);
    let parent: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.ppid)).collect();
    let is_ls = |pid: u32| -> bool {
        let Some(name) = names.get(&pid) else {
            return false;
        };
        if LANGUAGE_SERVER_EXES.contains(name) {
            return true;
        }
        matches!(*name, "node" | "cmd" | "bun" | "python" | "deno")
            && process::command_line(pid).is_some_and(|c| {
                let c = c.to_ascii_lowercase();
                LANGUAGE_SERVER_HINTS.iter().any(|h| c.contains(h))
            })
    };
    let hits: Vec<u32> = unit
        .pids
        .iter()
        .copied()
        .filter(|&p| !unit.roots.contains(&p) && is_ls(p))
        .collect();
    let mut freed = 0.0;
    for &pid in &hits {
        // the topmost match takes its whole subtree with it
        if parent.get(&pid).is_some_and(|pp| hits.contains(pp)) {
            continue;
        }
        for p in process::subtree(pid, &kids).into_iter().rev() {
            freed += process::working_set(p) as f64 / MB;
            process::kill(p);
        }
    }
    freed
}

/// MAX boost: close the heavy hitters outright, then trim and purge.
pub fn max_boost(cfg: &Config) -> String {
    memory::enable_boost_privileges();
    let before = memory::info().free_gb;
    let me = std::process::id();
    let mut n = 0;
    for p in process::snapshot() {
        if p.pid != me
            && any_matches(&cfg.max_close, &p.name)
            && !any_matches(&cfg.never_touch, &p.name)
            && process::kill(p.pid)
        {
            n += 1;
        }
    }
    for p in process::snapshot() {
        if p.pid > 4 && p.pid != me && !any_matches(&cfg.games, &p.name) {
            process::trim(p.pid);
        }
    }
    memory::purge_standby();
    let after = memory::info().free_gb;
    format!("MAX: closed {n} processes, free RAM {before:.1} -> {after:.1} GB")
}
