// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! A gaming session: start, tick, restore. This is where the brain's decisions
//! meet the OS.
use super::brain::{Action, Brain, Phase, RestLevel, Sample};
use super::command::Command;
use super::games::{self, Change, FullscreenWatch, Mode, ModeCtl};
use super::history::{GameSession, History};
use super::status::{
    BoostReport, GameStatus, Optimized, SessionFile, Status, StepState, Touched, UnitStatus,
    unix_now,
};
use super::units::{Unit, UnitKey, build_units};

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
use crate::config::{Config, any_matches};
use crate::sys::ffi::{BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
use crate::sys::{browsers, console, memory, process, system};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

const MB: f64 = 1024.0 * 1024.0;
/// Game suggestions the window shows at most.
const MAX_GAME_HINTS: usize = 5;
const LANGUAGE_SERVER_HINTS: &[&str] = &[
    "typescript-language-server",
    "tsserver",
    "pyright",
    "language-server",
    "langserver",
    "vscode-json-languageserver",
];
const LANGUAGE_SERVER_EXES: &[&str] = &["rust-analyzer", "gopls", "clangd", "omnisharp"];

/// An MCP server's command line. Agents do not start a dead MCP server again on their own
/// (Claude Code needs `/mcp` to reconnect), so neither it nor anything it started is closed:
/// `mcp-language-server` matches the language-server hints, and a gopls under it is its LSP.
fn is_mcp_command(command_line: &str) -> bool {
    let c = command_line.to_ascii_lowercase();
    c.contains("mcp") || c.contains("modelcontextprotocol")
}

/// Whether `pid` or one of its ancestors up to (not including) the session root is an MCP
/// server. `parent` maps pid to parent pid; the walk stops at a root, a loop or after 32 steps.
fn under_mcp(
    pid: u32,
    parent: &HashMap<u32, u32>,
    roots: &[u32],
    is_mcp: &dyn Fn(u32) -> bool,
) -> bool {
    let mut p = pid;
    for _ in 0..32 {
        if roots.contains(&p) {
            return false;
        }
        if is_mcp(p) {
            return true;
        }
        match parent.get(&p) {
            Some(&pp) if pp != p && pp != 0 => p = pp,
            _ => return false,
        }
    }
    false
}

/// Pids Rustle has changed whose process name matches `pattern` (a "never rest" name, with the
/// config's wildcards): they are put back at once.
fn touched_named(touched: &[Touched], names: &HashMap<u32, &str>, pattern: &str) -> Vec<u32> {
    touched
        .iter()
        .map(|t| t.pid)
        .filter(|pid| {
            names
                .get(pid)
                .is_some_and(|n| crate::config::name_matches(pattern, n))
        })
        .collect()
}

/// Per-pid CPU bookkeeping between ticks.
#[derive(Clone, Copy)]
struct CpuMark {
    /// CPU cycles so far.
    cpu: u64,
    created: u64,
}

/// One process Optimize RAM trimmed: its working set before and right after.
struct Trimmed {
    pid: u32,
    created: u64,
    name: String,
    before: u64,
    after: u64,
}

/// A game mode run in progress.
struct GameRun {
    name: String,
    started: u64,
    /// The lowest free RAM seen while it ran.
    min_free_gb: f64,
}

/// What the tray should tell the user after a tick.
pub enum Notice {
    GameOn(String),
    GameOff(String),
    Weekly(String),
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
    ctl: ModeCtl,
    fullscreen: FullscreenWatch,
    game: Option<GameRun>,
    game_seen: bool,
    last_game_name: String,
    /// Pids that have been the app in front; only these can start game mode by themselves.
    seen_front: HashSet<u32>,
    paths: HashMap<u32, Option<String>>,
    /// java processes and whether their command line is Minecraft's (read once each).
    minecraft: HashMap<u32, bool>,
    /// Apps that look like games but are not in the Games list: the window offers them.
    game_hints: Vec<games::GameHint>,
    history: History,
    log: VecDeque<String>,
    /// Per-minute CPU/RAM history and the running minute's samples.
    cpu_hist: VecDeque<u8>,
    ram_hist: VecDeque<u8>,
    minute: (f64, f64, u32),
    sys_cpu_prev: (u64, u64),
    free_at_start_gb: f64,
    freed_at_start_gb: f64,
    self_pid: u32,
    /// When status.json was last written (status::write_due).
    status_at: Option<Instant>,
    /// Nominal CPU clock for cycle-to-time conversion.
    mhz: f64,
    /// Agents asleep, and the console that wakes each one when it gets input.
    consoles: HashMap<UnitKey, Console>,
    last_optimize: Option<Instant>,
    /// Seconds before the next under-the-floor pass in game (`ram::pressure_wait`).
    pressure_wait: u64,
    optimized: Option<Optimized>,
    /// Which apps took their memory back after earlier Optimize RAM passes.
    regrow: super::ram::Regrow,
    /// What the last Optimize RAM trimmed, looked at again two minutes later.
    regrow_check: Option<(Instant, Vec<Trimmed>)>,
    /// What Claude Code's hooks said about each agent process, by (pid, creation time).
    hooks: HashMap<(u32, u64), super::hooks::AgentHook>,
    /// What the last Rest / Trim / Wake clicks did, for the window to answer each click.
    actions: VecDeque<super::ram::ActionResult>,
}

// Brain marks the victim Trimmed before dispatching Rest followed by Trim in the same tick.
fn trim_on_rest(manual: bool, asleep: bool, level: RestLevel, phase: Phase) -> bool {
    manual || (asleep && level != RestLevel::Light && phase != Phase::Trimmed)
}

struct Console {
    pid: u32,
    /// The agent's frozen root: a process attached to this console, which the host is not.
    /// The peek helper attaches through it.
    root: u32,
    created: u64,
    cycles: u64,
    /// Until then the console is still flushing the agent's last output: not input.
    settles: std::time::Instant,
    /// One bit per recent poll (newest lowest) that saw console work over WAKE_CYCLES.
    recent: u8,
    gate: PeekGate,
}

/// The terminal stays busy for a moment after its agent freezes (the last frame drains);
/// that work must not count as someone typing, or the agent wakes the second it sleeps.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

/// One poll's console work this big is input for sure (a paste, a resize redraw).
const SURE_CYCLES: u64 = 1_000_000;

/// Polls (0.5 s each) looked back over when deciding someone is typing: 3 s.
const TYPING_WINDOW: u8 = 0b11_1111;

/// Did someone type into the terminal? Measured on Orca: an idle terminal shows a single
/// small blip (0.3-0.7 M cycles) about every 50 s, never two in a row; typing shows work in
/// poll after poll. So: one big burst, or work in two polls within 3 s. `recent` already
/// holds this poll (lowest bit).
fn typed(delta: u64, settling: bool, recent: u8) -> bool {
    !settling && (delta > SURE_CYCLES || (recent & TYPING_WINDOW).count_ones() >= 2)
}

/// Attaching leaves one burst in OpenConsole about a second later. Previously 130-175 K,
/// now measured up to 332 K. Only widen the allowance if Windows saw no new input.
const HOLD_POLLS: u8 = 4;
const RESIDUE_MAX: u64 = 200_000;
const IDLE_RESIDUE_MAX: u64 = 350_000;

/// What to do with this poll of a sleeping agent's console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Nothing to see, or the console is still draining the last frame.
    Idle,
    /// Re-baseline only: the helper's own residue may land here.
    Absorb,
    /// Look at the input queue.
    Peek,
}

/// When to look at the input queue. Input to a frozen raw-mode agent costs the host
/// 0.08-0.26 M cycles, no different from an idle blip, so the cycle test alone cannot see
/// it; the queue can. Only when the console did something (an idle one reads 0 in 195 of 196
/// polls), and never while the last peek's residue is landing. Queued input stays queued,
/// so two busy polls or one burst above the applicable limit get a follow-up peek.
#[derive(Default)]
struct PeekGate {
    hold: u8,
    busy: u8,
    input_at_peek: Option<u32>,
    owed: bool,
}

impl PeekGate {
    /// A helper just ran.
    fn peeked(&mut self, input: Option<u32>) {
        *self = PeekGate {
            hold: HOLD_POLLS,
            input_at_peek: input,
            ..PeekGate::default()
        };
    }

    fn poll(&mut self, delta: u64, settling: bool, input: Option<u32>) -> Look {
        if settling {
            return Look::Idle;
        }
        if self.hold > 0 {
            self.hold -= 1;
            self.busy += (delta > 0) as u8;
            let idle_burst = matches!(self.hold, 1 | 2)
                && input.is_some()
                && input == self.input_at_peek
                && delta <= IDLE_RESIDUE_MAX;
            self.owed |= self.busy >= 2 || (delta > RESIDUE_MAX && !idle_burst);
            return Look::Absorb;
        }
        if delta > 0 || std::mem::take(&mut self.owed) {
            Look::Peek
        } else {
            Look::Idle
        }
    }
}

/// Console work that means someone typed, clicked into or resized the terminal. An idle
/// console measured 0 ms of CPU over 20 s; one keystroke costs far more than this.
const WAKE_CYCLES: u64 = 300_000;

/// Root CPU (ms/s) above which an agent counts as working: measured idle 2.6-9.1, working ~40.
const AGENT_BUSY_CPU: f64 = 20.0;

/// CPU cycles to milliseconds of CPU time at the nominal clock.
fn cycles_to_ms(cycles: u64, mhz: f64) -> f64 {
    cycles as f64 / (mhz * 1000.0)
}

impl Session {
    /// Start watching in Everyday mode.
    pub fn start(cfg: Config) -> Session {
        memory::enable_boost_privileges();
        let mut brain = Brain::new(cfg.busy_cpu_ms_per_sec, cfg.free_ram_floor_gb);
        brain.level = cfg.everyday_level;
        brain.trim_after = cfg.trim_after_secs;
        let mut s = Session {
            brain,
            // A leftover file means the last run never restored: keep its originals.
            file: SessionFile::load().unwrap_or_else(|| SessionFile {
                started_at: unix_now(),
                ..Default::default()
            }),
            t0: Instant::now(),
            prev_cpu: HashMap::new(),
            prev_at: Instant::now(),
            units: HashMap::new(),
            boosted_games: HashSet::new(),
            ctl: ModeCtl::new(cfg.game_gone_prompt_secs, cfg.game_mode_auto),
            fullscreen: FullscreenWatch::default(),
            game: None,
            game_seen: false,
            last_game_name: String::new(),
            seen_front: HashSet::new(),
            paths: HashMap::new(),
            game_hints: Vec::new(),
            minecraft: HashMap::new(),
            history: History::load(),
            log: VecDeque::new(),
            cpu_hist: VecDeque::new(),
            ram_hist: VecDeque::new(),
            minute: (0.0, 0.0, 0),
            sys_cpu_prev: system::cpu_times_total(),
            free_at_start_gb: memory::info().free_gb,
            freed_at_start_gb: 0.0,
            self_pid: std::process::id(),
            status_at: None,
            mhz: system::cpu_mhz(),
            consoles: HashMap::new(),
            last_optimize: None,
            pressure_wait: super::ram::PRESSURE_EVERY_SECS,
            optimized: None,
            regrow: super::ram::Regrow::default(),
            regrow_check: None,
            hooks: HashMap::new(),
            actions: VecDeque::new(),
            cfg,
        };
        // agents left asleep by a run that never restored: wake them before anything else
        let mut woke = false;
        for t in &mut s.file.touched {
            if t.suspended {
                if process::cpu_times(t.pid).is_some_and(|(_, c)| c == t.created) {
                    process::resume(t.pid);
                }
                t.suspended = false;
                woke = true;
            }
        }
        if woke {
            s.file.save();
        }
        // game-mode leftovers from a crash: put them back before starting fresh
        if !s.file.stopped_services.is_empty()
            || s.file.prev_power_plan.is_some()
            || s.file.prev_sticky.is_some()
        {
            restore_rest(&s.file);
            s.file.stopped_services.clear();
            s.file.prev_power_plan = None;
            s.file.prev_sticky = None;
            s.file.relaunch.clear();
        }
        if s.cfg.tab_sleep && !browsers::is_on() {
            browsers::enable(&s.cfg.never_sleep_sites);
        }
        s.sync_claude_hooks();
        s.note(format!(
            "Watching. {} level, free RAM {:.1} GB.",
            s.brain.level.label(),
            s.free_at_start_gb
        ));
        s.file.save();
        s
    }

    /// Game mode on: close background apps, pause services, power plan, Sticky Keys, Clean
    /// RAM. Each step is reported as it finishes (boost.json) so the window shows real work.
    fn enter_game(&mut self, name: &str) {
        let mut report = BoostReport::begin(
            true,
            name,
            &[
                "Game gets first pick of CPU",
                "Close background apps",
                "Pause services games don't need",
                "Power plan",
                "Sticky Keys shortcut",
                "Free graphics memory from local AI",
                "Clean RAM",
            ],
        );
        let mut items = 0;
        self.free_at_start_gb = memory::info().free_gb;
        self.game = Some(GameRun {
            name: name.to_string(),
            started: unix_now(),
            min_free_gb: self.free_at_start_gb,
        });
        // a new game starts with passes every 2 minutes again
        self.pressure_wait = super::ram::PRESSURE_EVERY_SECS;
        self.brain.level = self.cfg.game_level;
        self.note(format!(
            "Game mode on for {name}. Free RAM {:.1} GB.",
            self.free_at_start_gb
        ));
        report.mark(
            0,
            StepState::Done,
            "High priority the moment it runs; other apps rest",
        );

        // 1. Close background apps, remembering the windowed ones to reopen later.
        let procs = process::snapshot();
        let windowed = process::pids_with_windows();
        let mut closed: HashMap<String, (usize, f64)> = HashMap::new();
        for p in &procs {
            if p.pid == self.self_pid
                || !any_matches(&self.cfg.close_apps, &p.name)
                || self.protected(&p.name)
            {
                continue;
            }
            let ram = process::working_set(p.pid) as f64 / MB;
            if windowed.contains(&p.pid)
                && let Some(path) = process::image_path(p.pid)
                && !self.file.relaunch.contains(&path)
            {
                self.file.relaunch.push(path);
            }
            if process::kill(p.pid) {
                let e = closed.entry(p.name.clone()).or_default();
                e.0 += 1;
                e.1 += ram;
            }
        }
        let closed_ram: f64 = closed.values().map(|(_, r)| r).sum();
        let closed_n = closed.len();
        for (name, (n, ram)) in closed {
            self.note(format!("Closed {name} x{n} ({ram:.0} MB)"));
        }
        if closed_n > 0 {
            items += closed_n;
            report.mark(
                1,
                StepState::Done,
                format!(
                    "{closed_n} app{} closed · {}, back when you finish",
                    if closed_n == 1 { "" } else { "s" },
                    mb_text(closed_ram)
                ),
            );
        } else {
            report.mark(1, StepState::Skipped, "None of your close list was running");
        }

        // 2. Pause services, all at once (each stop can take seconds).
        let services = self.cfg.services.clone();
        // `net stop /y` takes the services that depend on each one down with it: note which of
        // them were running, so they are started again too (FDResPub under fdPHost, a printer
        // helper or Fax under Spooler, WMPNetworkSvc under WSearch)
        let depends_on = system::service_dependencies();
        let depends_on = &depends_on;
        let stopped: Vec<(String, bool, Vec<String>)> = std::thread::scope(|scope| {
            let jobs: Vec<_> = services
                .iter()
                .map(|name| {
                    scope.spawn(move || {
                        if !system::service_running(name) {
                            return (name.clone(), false, Vec::new());
                        }
                        let along: Vec<String> = super::games::dependents_of(name, depends_on)
                            .into_iter()
                            .filter(|d| system::service_running(d))
                            .collect();
                        (name.clone(), system::stop_service(name), along)
                    })
                })
                .collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        });
        let mut paused = Vec::new();
        for (name, ok, along) in stopped {
            if ok {
                for s in std::iter::once(&name).chain(along.iter()) {
                    if !self
                        .file
                        .stopped_services
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(s))
                    {
                        self.file.stopped_services.push(s.clone());
                    }
                }
                if along.is_empty() {
                    self.note(format!("Paused service {name}"));
                } else {
                    self.note(format!(
                        "Paused service {name} (and {}, which depend on it)",
                        along.join(", ")
                    ));
                }
                paused.push(name);
            }
        }
        self.file.save();
        if paused.is_empty() {
            report.mark(2, StepState::Skipped, "Nothing to pause right now");
        } else {
            items += paused.len();
            report.mark(
                2,
                StepState::Done,
                format!("{} paused · {}", paused.len(), short_list(&paused)),
            );
        }

        // 3. Power plan, plugged in only.
        if !self.cfg.switch_power_plan {
            report.mark(3, StepState::Skipped, "Off in Settings");
        } else if !system::on_ac_power() {
            self.note("On battery: power plan left as it is".into());
            report.mark(3, StepState::Skipped, "On battery: your plan stays");
        } else {
            if self.file.prev_power_plan.is_none() {
                self.file.prev_power_plan = system::plan_to_remember(system::active_power_plan());
                self.file.save();
            }
            if system::ensure_game_plan() && system::set_power_plan(system::GAME_PLAN) {
                self.note("Power plan: Rustle Game (all cores awake)".into());
                items += 1;
                report.mark(3, StepState::Done, "Rustle Game · every core awake");
            } else if system::set_power_plan(system::HIGH_PERFORMANCE) {
                self.note("Power plan: High performance".into());
                items += 1;
                report.mark(3, StepState::Done, "High performance");
            } else {
                report.mark(3, StepState::Skipped, "Windows refused the change");
            }
        }
        if self.cfg.block_sleep {
            system::block_sleep(true);
        }

        // 4. Sticky Keys shortcut.
        let mut sticky_done = false;
        if self.cfg.sticky_keys_off
            && self.file.prev_sticky.is_none()
            && let Some(flags) = system::sticky_keys_flags()
            && let Some(off) = system::sticky_without_shortcut(flags)
        {
            self.file.prev_sticky = Some(flags);
            self.file.save();
            sticky_done = system::set_sticky_keys_flags(off);
        }
        if sticky_done {
            items += 1;
            report.mark(
                4,
                StepState::Done,
                "Shift five times won't pop it up mid-game",
            );
        } else {
            report.mark(4, StepState::Skipped, "Already off");
        }

        // 5. Local AI models (Ollama) hand their VRAM to the game; nothing to put back, Ollama
        // loads a model again on its next request.
        if self.cfg.unload_local_ai {
            let models = system::ollama_loaded();
            let unloaded: Vec<String> = models
                .iter()
                .filter(|m| system::ollama_stop(&m.name))
                .map(|m| format!("{} ({})", m.name, m.size))
                .collect();
            if unloaded.is_empty() {
                report.mark(5, StepState::Skipped, "No local AI model loaded");
            } else {
                items += unloaded.len();
                self.note(format!("Unloaded local AI: {}", unloaded.join(", ")));
                report.mark(5, StepState::Done, unloaded.join(", "));
            }
        } else {
            report.mark(5, StepState::Skipped, "Off in Settings");
        }

        // 6. Clean RAM: every process but the game hands its memory back; what it needs it
        // pulls back in, the rest stays out (game boosters do exactly this).
        if self.cfg.trim_background_on_start {
            self.optimize_ram();
            match &self.optimized {
                Some(o) => report.mark(
                    6,
                    StepState::Done,
                    format!(
                        "{} apps · +{:.1} GB free",
                        o.processes,
                        (o.after_gb - o.before_gb).max(0.0)
                    ),
                ),
                None => report.mark(6, StepState::Skipped, ""),
            }
        } else {
            report.mark(6, StepState::Skipped, "Off in Settings");
        }

        let after = memory::info().free_gb;
        self.freed_at_start_gb = (after - self.free_at_start_gb).max(0.0);
        self.note(format!(
            "Free RAM now {after:.1} GB (+{:.1} GB)",
            self.freed_at_start_gb
        ));
        report.finish(self.freed_at_start_gb, items);
    }

    /// Clean RAM: trim the processes that are not working right now, except games, the
    /// keep-in-RAM list (voice, music, capture), the app in front, VMs, protected ones and
    /// Rustle. A process that used CPU in the second before is skipped: trimming it only makes
    /// it read its memory straight back. So is one that took most of its memory back after
    /// the last pass (`ram::Regrow`). Trimmed pages are then written out so they count as free
    /// at once. Measured as the change in free RAM, never summed per process; two minutes
    /// later Rustle looks at how much came back (`check_regrow`).
    fn optimize_ram(&mut self) {
        use super::ram::{BUSY_MS_PER_SEC, TRIM_MIN};
        // a check still waiting from the last pass is settled now, with what it has
        self.check_regrow(true);
        let before = memory::info().free_gb;
        let front = process::foreground_pid();
        let procs = process::snapshot();
        let front_name =
            front.and_then(|f| procs.iter().find(|p| p.pid == f).map(|p| p.name.clone()));
        let candidates: Vec<&process::ProcInfo> = procs
            .iter()
            .filter(|p| {
                !(p.pid <= 4
                    || p.pid == self.self_pid
                    || front_name.as_deref() == Some(p.name.as_str())
                    || self.boosted_games.contains(&p.pid)
                    || any_matches(&self.cfg.keep_in_ram, &p.name)
                    || super::ram::is_vm_host(&p.name)
                    || self.protected(&p.name))
            })
            .collect();
        // two CPU readings a second apart tell which processes are working
        let first: HashMap<u32, (u64, u64)> = candidates
            .iter()
            .filter_map(|p| process::cpu_cycles(p.pid).map(|c| (p.pid, c)))
            .collect();
        let t0 = Instant::now();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let secs = t0.elapsed().as_secs_f64();
        let now = unix_now();
        let (mut n, mut busy, mut learned) = (0, 0, 0);
        let mut trimmed = Vec::new();
        // Focus may have changed during the one-second CPU sample.
        let current_front =
            process::foreground_pid().and_then(|pid| procs.iter().find(|p| p.pid == pid));
        for p in candidates {
            if current_front.is_some_and(|f| f.name == p.name) {
                continue;
            }
            let Some(&(c0, created)) = first.get(&p.pid) else {
                continue;
            };
            let Some((c1, _)) = process::cpu_cycles(p.pid).filter(|&(_, c)| c == created) else {
                continue;
            };
            if cycles_to_ms(c1.saturating_sub(c0), self.mhz) / secs > BUSY_MS_PER_SEC {
                busy += 1;
                continue;
            }
            if self.regrow.skip(&p.name, now) {
                learned += 1;
                continue;
            }
            let ws = process::working_set(p.pid);
            if ws < TRIM_MIN {
                continue;
            }
            if Some(p.pid) != process::foreground_pid() && process::trim(p.pid) {
                n += 1;
                trimmed.push(Trimmed {
                    pid: p.pid,
                    created,
                    name: p.name.clone(),
                    before: ws,
                    after: process::working_set(p.pid),
                });
            }
        }
        self.regrow_check = Some((Instant::now(), trimmed));
        memory::flush_modified();
        // the file cache already counts as free: drop it only when RAM is truly short
        if memory::info().free_gb < super::ram::PURGE_BELOW_GB {
            memory::purge_standby();
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        let after = memory::info().free_gb;
        self.last_optimize = Some(Instant::now());
        self.optimized = Some(Optimized {
            at: unix_now(),
            before_gb: before,
            after_gb: after,
            processes: n,
            busy,
            learned,
            came_back_pct: None,
        });
        self.note(format!(
            "Optimized RAM: {n} idle processes trimmed ({busy} working and {learned} that \
             took it back last time left alone), free {before:.1} -> {after:.1} GB"
        ));
    }

    /// Two minutes after Optimize RAM: how much of the trimmed memory each app took back.
    /// Apps that took back most of it are in use and are left out of the next passes.
    /// `now` settles a check early, when another pass starts before the two minutes.
    fn check_regrow(&mut self, now: bool) {
        let due = self
            .regrow_check
            .as_ref()
            .is_some_and(|(at, _)| now || at.elapsed().as_secs() >= super::ram::REGROW_CHECK_SECS);
        if !due {
            return;
        }
        let Some((at, trimmed)) = self.regrow_check.take() else {
            return;
        };
        // too soon to say anything
        if at.elapsed().as_secs() < 20 {
            return;
        }
        let mut by_name: HashMap<String, (u64, u64, u64)> = HashMap::new();
        for t in trimmed {
            // a pid that closed, or was reused by another process, says nothing
            if process::cpu_cycles(t.pid).is_none_or(|(_, c)| c != t.created) {
                continue;
            }
            let e = by_name.entry(t.name).or_default();
            e.0 += t.before;
            e.1 += t.after;
            e.2 += process::working_set(t.pid);
        }
        let stamp = unix_now();
        let mut in_use = Vec::new();
        for (name, &(before, after, ws)) in &by_name {
            if self
                .regrow
                .learn(name, before, after, ws, stamp)
                .is_some_and(|s| s > super::ram::REGROW_SKIP)
            {
                in_use.push(name.clone());
            }
        }
        let rows: Vec<(u64, u64, u64)> = by_name.into_values().collect();
        let Some(pct) = super::ram::came_back_pct(&rows) else {
            return;
        };
        if let Some(o) = &mut self.optimized {
            o.came_back_pct = Some(pct);
        }
        in_use.sort();
        in_use.truncate(5);
        self.note(if in_use.is_empty() {
            format!("After Optimize RAM, apps took back {pct}% of what they handed back")
        } else {
            format!(
                "After Optimize RAM, apps took back {pct}%. In use, so left alone next time: {}",
                in_use.join(", ")
            )
        });
    }

    /// In game, when free RAM falls under the floor again: optimize, at most every 2 minutes,
    /// less often while passes give little back (`ram::pressure_wait`).
    fn optimize_under_pressure(&mut self) {
        if self.game.is_none() || memory::info().free_gb >= self.cfg.free_ram_floor_gb {
            return;
        }
        let wait = std::time::Duration::from_secs(self.pressure_wait);
        if self.last_optimize.is_some_and(|t| t.elapsed() < wait) {
            return;
        }
        self.optimize_ram();
        let freed = self
            .optimized
            .as_ref()
            .map_or(0.0, |o| (o.after_gb - o.before_gb).max(0.0));
        self.pressure_wait = super::ram::pressure_wait(self.pressure_wait, freed);
        if self.pressure_wait > super::ram::PRESSURE_EVERY_SECS {
            self.note(format!(
                "Free RAM stays under the floor with the game running; next try in {} min",
                self.pressure_wait / 60
            ));
        }
    }

    /// Game mode off: services, power plan and closed apps come back; resting apps keep resting.
    fn leave_game(&mut self) -> String {
        let mut report = BoostReport::begin(
            false,
            self.game.as_ref().map_or("", |g| g.name.as_str()),
            &[
                "Start paused services again",
                "Your power plan back",
                "Sticky Keys shortcut back",
                "Reopen apps closed for the game",
                "Everyday rest level",
            ],
        );
        let mut items = 0;
        let boosted: Vec<u32> = self.boosted_games.drain().collect();
        for pid in boosted {
            self.restore_pid(pid);
        }
        // services first and all at once: each start can take a few seconds
        let services = std::mem::take(&mut self.file.stopped_services);
        let started: usize = std::thread::scope(|scope| {
            let jobs: Vec<_> = services
                .iter()
                .map(|name| scope.spawn(move || system::start_service(name)))
                .collect();
            jobs.into_iter()
                .filter_map(|j| j.join().ok())
                .filter(|ok| *ok)
                .count()
        });
        self.file.save();
        if services.is_empty() {
            report.mark(0, StepState::Skipped, "None were paused");
        } else {
            items += started;
            report.mark(
                0,
                StepState::Done,
                format!("{started} of {} running again", services.len()),
            );
        }
        match self.file.prev_power_plan.take() {
            Some(plan) => {
                let ok = system::restore_power_plan(&plan);
                items += ok as usize;
                report.mark(
                    1,
                    if ok {
                        StepState::Done
                    } else {
                        StepState::Skipped
                    },
                    if ok {
                        "Back to the plan you had"
                    } else {
                        "Windows refused the change"
                    },
                );
            }
            None => report.mark(1, StepState::Skipped, "It was never changed"),
        }
        self.file.save();
        match self.file.prev_sticky.take() {
            Some(flags) => {
                system::set_sticky_keys_flags(flags);
                items += 1;
                report.mark(2, StepState::Done, "As it was before");
            }
            None => report.mark(2, StepState::Skipped, "It was never changed"),
        }
        self.file.save();
        let relaunch = std::mem::take(&mut self.file.relaunch);
        let mut reopened = 0;
        for path in &relaunch {
            if std::path::Path::new(path).exists() {
                system::launch_unelevated(path);
                reopened += 1;
            }
        }
        self.file.save();
        if reopened > 0 {
            items += reopened;
            report.mark(
                3,
                StepState::Done,
                format!(
                    "{reopened} app{} reopened",
                    if reopened == 1 { "" } else { "s" }
                ),
            );
        } else {
            report.mark(3, StepState::Skipped, "Nothing to reopen");
        }
        if self.cfg.block_sleep {
            system::block_sleep(false);
        }
        self.brain.level = self.cfg.everyday_level;
        report.mark(
            4,
            StepState::Done,
            format!(
                "{}: idle apps keep resting until you use them",
                self.brain.level.label()
            ),
        );
        report.finish(0.0, items);
        let summary = match self.game.take() {
            Some(g) => {
                let ended = unix_now();
                let mins = ended.saturating_sub(g.started) / 60;
                let text = format!(
                    "{} for {mins} min. Free RAM never fell under {:.1} GB.",
                    g.name, g.min_free_gb
                );
                self.history.add_session(
                    &system::local_date(),
                    GameSession {
                        game: g.name,
                        started: g.started,
                        ended,
                        min_free_mb: g.min_free_gb * 1024.0,
                    },
                );
                self.history.save();
                text
            }
            None => "Everything is back the way it was.".into(),
        };
        self.note(format!("Game mode off. {summary}"));
        summary
    }

    fn apply_change(&mut self, change: Option<Change>, game_name: &str) -> Option<Notice> {
        match change? {
            Change::EnterGame => {
                let name = if game_name.is_empty() {
                    "your game"
                } else {
                    game_name
                };
                self.enter_game(name);
                Some(Notice::GameOn(name.to_string()))
            }
            Change::LeaveGame => Some(Notice::GameOff(self.leave_game())),
        }
    }

    pub fn mode(&self) -> Mode {
        self.ctl.mode
    }

    /// Run a request from the window or the tray.
    pub fn handle(&mut self, cmd: Command) -> Option<Notice> {
        let now = self.now();
        let find = |s: &Session, label: &str| {
            s.units
                .iter()
                .find(|(_, u)| u.label == label)
                .map(|(k, _)| *k)
        };
        match cmd {
            Command::SetMode(m) => {
                let change = self.ctl.user_set(m, self.game_seen);
                let name = self.current_game_name();
                return self.apply_change(change, &name);
            }
            Command::SetLevel(l) => {
                match self.ctl.mode {
                    Mode::Everyday => self.cfg.everyday_level = l,
                    Mode::Game => self.cfg.game_level = l,
                }
                self.brain.level = l;
                let _ = self.cfg.save();
                self.note(format!("Rest level: {}", l.label()));
            }
            Command::Rest(label) => match find(self, &label) {
                Some(k) => {
                    self.brain.force(k, Phase::Resting, now);
                    let names: HashMap<u32, String> = process::snapshot()
                        .into_iter()
                        .map(|p| (p.pid, p.name))
                        .collect();
                    let names: HashMap<u32, &str> =
                        names.iter().map(|(k, v)| (*k, v.as_str())).collect();
                    let (before, after, touched) = self.rest(k, &names, true);
                    self.answer(&label, "Rested", before, after, touched);
                }
                None => self.answer_gone(&label, "Rested"),
            },
            Command::Wake(label) => match find(self, &label) {
                Some(k) => {
                    self.brain.force(k, Phase::Working, now);
                    self.wake_because(k, "you woke it");
                    self.answer(&label, "Woke", 0.0, 0.0, true);
                }
                None => self.answer_gone(&label, "Woke"),
            },
            Command::Trim(label) => match find(self, &label) {
                Some(k) => {
                    self.brain.force(k, Phase::Trimmed, now);
                    let (before, after, touched) = self.trim(k);
                    memory::flush_modified();
                    self.answer(&label, "Trimmed", before, after, touched);
                }
                None => self.answer_gone(&label, "Trimmed"),
            },
            Command::TrimIdleNow => {
                let idle: Vec<UnitKey> = self
                    .units
                    .keys()
                    .copied()
                    .filter(|k| self.brain.phase(k) == Phase::Resting)
                    .collect();
                for k in idle {
                    self.brain.force(k, Phase::Trimmed, now);
                    self.trim(k);
                }
                memory::flush_modified();
            }
            Command::OptimizeRam => {
                self.optimize_ram();
            }
            Command::NeverRest(name) => {
                if !any_matches(&self.cfg.never_touch, &name) {
                    self.cfg.never_touch.push(name.clone());
                    let _ = self.cfg.save();
                }
                let keys: Vec<UnitKey> = self.units.keys().copied().collect();
                for k in keys {
                    let hit = self.units[&k].label.to_ascii_lowercase().starts_with(&name);
                    if hit {
                        self.wake(k);
                    }
                }
                // what already rests comes back now, wherever it sits: a group's label
                // ("Browsers") is not the process name, and once the name is excluded the unit
                // may be gone by the next tick, leaving the process capped until Rustle exits
                let procs = process::snapshot();
                let names: HashMap<u32, &str> =
                    procs.iter().map(|p| (p.pid, p.name.as_str())).collect();
                for pid in touched_named(&self.file.touched, &names, &name) {
                    self.restore_pid(pid);
                }
                self.note(format!("{name} will never rest"));
            }
            Command::TabSleep(on) => {
                self.cfg.tab_sleep = on;
                let _ = self.cfg.save();
                if on {
                    let b = browsers::enable(&self.cfg.never_sleep_sites);
                    self.note(format!("Tab sleep on for {}", b.join(", ")));
                } else {
                    browsers::disable();
                    self.note("Tab sleep off; browsers are back to their own settings".into());
                }
            }
            Command::Reload => {
                let keep = (self.cfg.everyday_level, self.cfg.game_level);
                self.cfg = Config::load();
                let _ = keep;
                games::prune_hints(&mut self.game_hints, &self.cfg.games, &self.cfg.not_games);
                self.brain.busy_cpu = self.cfg.busy_cpu_ms_per_sec;
                self.brain.floor_gb = self.cfg.free_ram_floor_gb;
                self.brain.trim_after = self.cfg.trim_after_secs;
                self.brain.level = match self.ctl.mode {
                    Mode::Everyday => self.cfg.everyday_level,
                    Mode::Game => self.cfg.game_level,
                };
                self.ctl.grace = self.cfg.game_gone_prompt_secs;
                self.ctl.auto = self.cfg.game_mode_auto;
                self.sync_claude_hooks();
            }
            Command::AgentEvent { pids, event } => self.agent_event(&pids, event, now),
        }
        self.file.save();
        None
    }

    /// Add or remove Rustle's hooks in Claude Code's settings to match the switch. Also run
    /// at start, so an exe that moved (a dev build, a reinstall) gets its path fixed.
    fn sync_claude_hooks(&mut self) {
        let on = self.cfg.claude_hooks;
        match crate::sys::claude::sync(on) {
            Ok(true) if on => {
                self.note("Claude Code hooks added: agents tell Rustle when they wait".into())
            }
            Ok(true) => self.note("Claude Code hooks removed".into()),
            Ok(false) => {}
            Err(e) => self.note(format!("Claude Code hooks: {e}")),
        }
    }

    /// The hooks' record for an agent root process, if its creation time still matches.
    fn hook_of(&self, root: u32) -> Option<&super::hooks::AgentHook> {
        let created = self.prev_cpu.get(&root)?.created;
        self.hooks.get(&(root, created))
    }

    /// Whether the hooks let this unit be frozen: unknown (no hooks, stale) leaves it to CPU
    /// as before; a known "not waiting for you" or "work pending" forbids it.
    fn hooks_allow_sleep(&self, unit: &Unit, now: u64) -> bool {
        unit.roots
            .iter()
            .all(|&r| self.hook_of(r).and_then(|h| h.sleep_verdict(now)) != Some(false))
    }

    /// A hook fired. Record it; an agent already resting that now waits for the user with
    /// nothing pending goes to sleep without waiting for the next rest.
    fn agent_event(&mut self, pids: &[(u32, u64)], event: super::hooks::HookEvent, now: u64) {
        for &key in pids {
            self.hooks.entry(key).or_default().apply(event, now);
        }
        if event != super::hooks::HookEvent::IdlePrompt {
            return;
        }
        let unit = self
            .units
            .values()
            .find(|u| u.roots.iter().any(|r| pids.iter().any(|(p, _)| p == r)))
            .cloned();
        let Some(unit) = unit else { return };
        let resting = self.brain.phase(&unit.key) != Phase::Working;
        let sleeps = self.cfg.workers[unit.key.group].sleeps();
        if resting
            && sleeps
            && !self.consoles.contains_key(&unit.key)
            && unit
                .roots
                .iter()
                .all(|&r| self.hook_of(r).and_then(|h| h.sleep_verdict(now)) == Some(true))
            && self.sleep_unit(&unit)
        {
            self.note(format!(
                "{} waits for you: asleep until you type in its terminal",
                unit.label
            ));
        }
    }

    fn current_game_name(&self) -> String {
        self.last_game_name.clone()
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

    /// One watcher tick. Returns a notice when game mode turned on or off.
    pub fn tick(&mut self) -> Option<Notice> {
        let notice = self.tick_inner();
        self.check_regrow(false);
        self.optimize_under_pressure();
        if notice.is_some() {
            return notice;
        }
        let gaming = self.ctl.mode == Mode::Game;
        let text = self
            .history
            .weekly(&system::local_date(), system::is_sunday(), gaming)?;
        self.history.save();
        Some(Notice::Weekly(text))
    }

    fn tick_inner(&mut self) -> Option<Notice> {
        let now = self.now();
        let procs = process::snapshot();
        // A failed snapshot must not discard the consoles needed to wake frozen agents.
        if procs.is_empty() {
            return None;
        }
        let names: HashMap<u32, &str> = procs.iter().map(|p| (p.pid, p.name.as_str())).collect();

        // CPU deltas
        let elapsed = self.prev_at.elapsed().as_secs_f64().max(0.5);
        self.prev_at = Instant::now();
        let mut cpu: HashMap<u32, f64> = HashMap::new();
        let mut next: HashMap<u32, CpuMark> = HashMap::with_capacity(procs.len());
        let kids = process::children_map(&procs);
        let units = build_units(&procs, &self.cfg, &kids);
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

        // A build/test marker keeps its unit busy while it is new or working: a dev server or
        // watcher idling for hours no longer keeps the agent above it awake.
        let now_ms = unix_ms();
        let marker_busy = |pid: u32| -> bool {
            let age = self
                .prev_cpu
                .get(&pid)
                .and_then(|m| super::brain::age_secs(m.created, now_ms));
            let subtree = (!first_tick).then(|| {
                process::subtree(pid, &kids)
                    .iter()
                    .filter_map(|q| cpu.get(q))
                    .sum::<f64>()
            });
            super::brain::marker_busy(age, subtree)
        };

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
                    has_busy_marker: u.pids.iter().any(|&p| {
                        names
                            .get(&p)
                            .is_some_and(|n| any_matches(&self.cfg.busy_markers, n))
                            && marker_busy(p)
                    }),
                    focused: fg.is_some_and(|f| u.pids.contains(&f)),
                    asleep: self.consoles.contains_key(&u.key),
                    hook_working: u
                        .roots
                        .iter()
                        .any(|&r| self.hook_of(r).is_some_and(|h| h.working(now))),
                    // agents' terminal UIs hum at 3-9 ms/s when idle and run ~40 when working
                    busy_cpu: self.cfg.workers[u.key.group]
                        .per_process
                        .then(|| self.cfg.busy_cpu_ms_per_sec.max(AGENT_BUSY_CPU)),
                }
            })
            .collect();

        let mem = memory::info();
        self.sample_history(&mem);
        let actions = self.brain.tick(now, &samples, mem.free_gb);
        self.units = units.into_iter().map(|u| (u.key, u)).collect();
        // hook records of agents that exited or ended their session go with them
        // (a stale record says nothing any more: CPU decides, as without hooks)
        self.hooks.retain(|(pid, created), h| {
            names.contains_key(pid)
                && self.prev_cpu.get(pid).is_none_or(|m| m.created == *created)
                && (h.working(now) || h.sleep_verdict(now).is_some())
        });
        // an agent that exited takes its sleep with it
        let units_now = &self.units;
        self.consoles.retain(|k, _| units_now.contains_key(k));
        let mut changed = false;
        // an exited process has nothing left to put back: without this the record of a watcher
        // that runs for weeks keeps every pid it ever rested.
        if self.file.prune_dead(|pid| names.contains_key(&pid)) > 0 {
            self.file.save();
        }
        for a in actions {
            changed = true;
            match a {
                Action::Rest(k) => {
                    self.history.add_rest(&system::local_date());
                    self.rest(k, &names, false);
                }
                Action::Wake(k) => self.wake(k),
                Action::Trim(k) => {
                    self.history.add_trim(&system::local_date());
                    self.trim(k);
                }
                Action::PurgeStandby => {
                    if memory::purge_standby() {
                        let free = memory::info().free_gb;
                        self.note(format!("Cleared standby cache ({free:.1} GB free)"));
                    }
                }
            }
        }

        // Games: only the user's list. Launcher folders, Minecraft and a long fullscreen run
        // in front only suggest a name for it (guessing started game mode for docks and tools).
        let fs_pid = self.fullscreen.update(process::foreground_fullscreen_pid());
        self.paths.retain(|pid, _| names.contains_key(pid));
        self.minecraft.retain(|pid, _| names.contains_key(pid));
        let mut games = Vec::new();
        for p in &procs {
            let fullscreen = fs_pid == Some(p.pid);
            let minecraft = games::is_java(&p.name)
                && *self.minecraft.entry(p.pid).or_insert_with(|| {
                    process::command_line(p.pid).is_some_and(|c| games::is_minecraft(&c))
                });
            if !games::is_listed(&p.name, minecraft, &self.cfg.games, &self.cfg.not_games) {
                let in_front = fg == Some(p.pid) || self.seen_front.contains(&p.pid);
                if !in_front {
                    continue;
                }
                // Only foreground candidates need a library path for suggestions.
                let path = self
                    .paths
                    .entry(p.pid)
                    .or_insert_with(|| process::image_path(p.pid));
                if let Some(hint) = games::suggest(
                    &p.name,
                    path.as_deref(),
                    minecraft,
                    fullscreen,
                    &self.cfg.games,
                    &self.cfg.not_games,
                ) {
                    let name = hint.name.clone();
                    let why = hint.reason.reason();
                    if games::add_hint(
                        &mut self.game_hints,
                        hint,
                        &self.cfg.games,
                        &self.cfg.not_games,
                        MAX_GAME_HINTS,
                    ) {
                        self.note(format!(
                            "{name} looks like a game ({why}): add it to Games to start game mode for it"
                        ));
                        changed = true;
                    }
                }
                continue;
            }
            games.push(GameStatus {
                name: p.name.clone(),
                pid: p.pid,
                ram_mb: process::working_set(p.pid) as f64 / MB,
                source: Some(games::GameSource::Listed),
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
        // A game counts once it has been in front: launchers in the tray and emulator
        // services never start game mode on their own.
        if let Some(f) = fg {
            self.seen_front.insert(f);
        }
        self.seen_front.retain(|pid| names.contains_key(pid));
        let playing: Vec<&GameStatus> = games
            .iter()
            .filter(|g| self.seen_front.contains(&g.pid))
            .collect();
        self.game_seen = !playing.is_empty();
        if let Some(g) = playing.iter().max_by(|a, b| a.ram_mb.total_cmp(&b.ram_mb)) {
            self.last_game_name = g.name.clone();
        }
        let name = self.last_game_name.clone();
        let change = self.ctl.update(now, self.game_seen);
        let notice = self.apply_change(change, &name);
        if notice.is_some() {
            changed = true;
        }

        // what resting apps' caps keep out now; the day keeps its high, never a sum
        if self
            .history
            .note_held(&system::local_date(), self.held_back_mb())
        {
            changed = true;
        }
        if let Some(g) = &mut self.game {
            g.min_free_gb = g.min_free_gb.min(mem.free_gb);
        }

        if changed {
            self.file.save();
            self.history.save();
        }
        let window = system::window_open(crate::ui::WINDOW_TITLE);
        if super::status::write_due(changed, window, self.status_at.map(|t| t.elapsed())) {
            self.write_status(memory::info(), games, &cpu);
            self.status_at = Some(Instant::now());
        }
        notice
    }

    /// Fold this tick's system CPU and RAM into the per-minute history.
    fn sample_history(&mut self, mem: &memory::MemInfo) {
        let (idle, total) = system::cpu_times_total();
        let (pi, pt) = self.sys_cpu_prev;
        self.sys_cpu_prev = (idle, total);
        let dt = total.saturating_sub(pt);
        let cpu = if dt == 0 {
            0.0
        } else {
            100.0 * (1.0 - idle.saturating_sub(pi) as f64 / dt as f64)
        };
        self.minute.0 += cpu.clamp(0.0, 100.0);
        self.minute.1 += mem.load_pct as f64;
        self.minute.2 += 1;
        let per_minute = (60 / self.cfg.tick_secs.max(1)).max(1) as u32;
        if self.minute.2 >= per_minute {
            let n = self.minute.2 as f64;
            self.cpu_hist.push_back((self.minute.0 / n).round() as u8);
            self.ram_hist.push_back((self.minute.1 / n).round() as u8);
            while self.cpu_hist.len() > 1440 {
                self.cpu_hist.pop_front();
                self.ram_hist.pop_front();
            }
            self.minute = (0.0, 0.0, 0);
        }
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
                suspended: false,
                ws_cap: None,
                held: 0,
            });
        }
    }

    /// Hold a resting process to a RAM cap (a quarter of what it held, 48-256 MB) so it
    /// cannot pull its memory straight back. The old limits are saved first; waking puts
    /// them back. Never the app in front: that one is in use.
    fn cap(&mut self, pid: u32, held: u64) {
        if Some(pid) == process::foreground_pid() {
            return;
        }
        self.remember(pid);
        let Some(limits) = process::ws_limits(pid) else {
            return;
        };
        let Some(t) = self.file.touched.iter_mut().find(|t| t.pid == pid) else {
            return;
        };
        if t.ws_cap.is_some() {
            return;
        }
        t.ws_cap = Some(limits);
        t.held = held;
        self.file.save();
        if !process::cap_ws(pid, super::ram::cap_for(held))
            && let Some(t) = self.file.touched.iter_mut().find(|t| t.pid == pid)
        {
            t.ws_cap = None;
        }
    }

    /// Record what a click did, for the window to show.
    fn answer(&mut self, label: &str, verb: &str, before: f64, after: f64, touched: bool) {
        let why = if touched {
            String::new()
        } else if !system::is_admin() {
            "Rustle needs admin for that. Open Rustle once and allow it.".into()
        } else {
            "Windows protects it.".into()
        };
        self.push_answer(super::ram::ActionResult {
            at_ms: unix_ms(),
            label: label.to_string(),
            verb: verb.into(),
            before_mb: before,
            after_mb: after,
            ok: touched,
            why,
        });
    }

    fn answer_gone(&mut self, label: &str, verb: &str) {
        self.push_answer(super::ram::ActionResult {
            at_ms: unix_ms(),
            label: label.to_string(),
            verb: verb.into(),
            ok: false,
            why: "it has closed.".into(),
            ..Default::default()
        });
    }

    fn push_answer(&mut self, a: super::ram::ActionResult) {
        if self.actions.len() >= 12 {
            self.actions.pop_front();
        }
        self.actions.push_back(a);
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

    /// Rest a unit. `manual`: the user pressed Rest, so its memory is handed back at once at any
    /// level (they asked for the RAM) and held there by a cap. Returns its RAM before and
    /// after (MB) and whether Windows let Rustle touch it at all.
    fn rest(&mut self, k: UnitKey, names: &HashMap<u32, &str>, manual: bool) -> (f64, f64, bool) {
        let Some(unit) = self.units.get(&k).cloned() else {
            return (0.0, 0.0, false);
        };
        let held: Vec<(u32, u64)> = unit
            .pids
            .iter()
            .map(|&p| (p, process::working_set(p)))
            .collect();
        let before = held.iter().map(|x| x.1 as f64).sum::<f64>() / MB;
        let mut touched = false;
        for &pid in &unit.pids {
            self.remember(pid);
            touched |= process::set_priority(pid, BELOW_NORMAL_PRIORITY_CLASS);
            process::set_eco_qos(pid, true);
            process::set_memory_priority(pid, true);
        }
        let mut extra = String::new();
        let group = &self.cfg.workers[k.group];
        // with hooks on, only an agent waiting for the user with nothing pending is frozen
        let now = self.now();
        let asleep = group.sleeps() && self.hooks_allow_sleep(&unit, now) && self.sleep_unit(&unit);
        if asleep {
            extra = ", asleep until you type in its terminal".into();
        }
        // frozen, it cannot pull its memory back: hand it over now. Pressed by hand: always,
        // and capped so it stays handed back.
        if trim_on_rest(manual, asleep, self.brain.level, self.brain.phase(&k)) {
            for &(pid, ws) in &held {
                touched |= process::trim(pid);
                self.cap(pid, ws);
            }
            if manual {
                memory::flush_modified();
            }
            // handed back and capped: mark it so the brain does not pick it to trim again
            // (asleep agents used to stay Resting and were trimmed a second time 5-20 s
            // later for 0-4 MB; frozen, they cannot take memory back anyway)
            self.brain.force(k, Phase::Trimmed, self.now());
        }
        let group = &self.cfg.workers[k.group];
        if group.per_process && self.cfg.close_idle_language_servers {
            let freed = close_language_servers(&unit, names);
            if freed > 0.0 {
                extra.push_str(&format!(", closed its language servers ({freed:.0} MB)"));
            }
        }
        let after = self.unit_ram(&k);
        let ram = if after + 1.0 < before {
            format!("{before:.0} MB -> {after:.0} MB in RAM")
        } else {
            format!("{before:.0} MB")
        };
        self.note(format!("{} is idle: resting ({ram}){extra}", unit.label));
        (before, after, touched)
    }

    /// Freeze an idle agent's root process. Only when its console is known, so typing in its
    /// terminal can always wake it; the freeze is written to session.json first.
    fn sleep_unit(&mut self, unit: &Unit) -> bool {
        if self.consoles.contains_key(&unit.key) || unit.roots.len() != 1 {
            return false;
        }
        let root = unit.roots[0];
        let procs = process::snapshot();
        let created = |pid: u32| process::cpu_times(pid).map(|(_, c)| c);
        let Some(console) = super::units::console_of(&procs, &created, root) else {
            return false;
        };
        let Some((cycles, con_created)) = process::cpu_cycles(console) else {
            return false;
        };
        // Only the root freezes: what runs under it (MCP servers, a dev server, a build) keeps
        // running, and while it sleeps that work never counts as the agent waking.
        self.remember(root);
        let Some(t) = self.file.touched.iter_mut().find(|t| t.pid == root) else {
            return false;
        };
        t.suspended = true;
        self.file.save();
        if !process::suspend(root) {
            if let Some(t) = self.file.touched.iter_mut().find(|t| t.pid == root) {
                t.suspended = false;
            }
            self.file.save();
            return false;
        }
        self.consoles.insert(
            unit.key,
            Console {
                pid: console,
                root,
                created: con_created,
                cycles,
                settles: std::time::Instant::now() + SETTLE,
                recent: 0,
                gate: PeekGate::default(),
            },
        );
        true
    }

    pub fn has_sleepers(&self) -> bool {
        !self.consoles.is_empty()
    }

    /// Wake every sleeping agent whose terminal got input. Cheap: one cycle counter per agent.
    /// True when one woke (the caller then runs a tick so the status shows it).
    pub fn poll_consoles(&mut self) -> bool {
        let mut woke = Vec::new();
        let input = console::last_input();
        for (k, c) in &mut self.consoles {
            match process::cpu_cycles(c.pid) {
                Some((cy, created)) if created == c.created => {
                    let settling = std::time::Instant::now() < c.settles;
                    let delta = cy.saturating_sub(c.cycles);
                    c.cycles = cy;
                    let look = c.gate.poll(delta, settling, input);
                    // a peek's residue is not typing, so it never counts toward `recent`
                    let work = look != Look::Absorb && delta > WAKE_CYCLES;
                    c.recent = (c.recent << 1) | work as u8;
                    if look != Look::Absorb && typed(delta, settling, c.recent) {
                        woke.push((*k, "its terminal got input"));
                    } else if look == Look::Peek {
                        if console::key_waiting(c.root) {
                            woke.push((*k, "you typed in its terminal"));
                        }
                        // attaching costs the host 0.4-1 M cycles: not input next poll
                        if let Some((cy, _)) = process::cpu_cycles(c.pid) {
                            c.cycles = cy;
                        }
                        c.gate.peeked(input);
                    }
                }
                // its terminal closed: never leave the agent frozen
                _ => woke.push((*k, "its terminal got input")),
            }
        }
        let now = self.now();
        for (k, why) in &woke {
            self.brain.force(*k, Phase::Working, now);
            self.wake_because(*k, why);
        }
        if !woke.is_empty() {
            self.file.save();
        }
        !woke.is_empty()
    }

    fn wake(&mut self, k: UnitKey) {
        self.wake_because(k, "it is busy or in front");
    }

    fn wake_because(&mut self, k: UnitKey, why: &str) {
        self.consoles.remove(&k);
        let Some(unit) = self.units.get(&k).cloned() else {
            return;
        };
        for &pid in &unit.pids {
            self.restore_pid(pid);
        }
        self.note(format!(
            "{} is active again ({why}): back to normal",
            unit.label
        ));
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
        if original.as_ref().is_some_and(|t| t.suspended) {
            process::resume(pid);
        }
        if let Some((min, max)) = original.as_ref().and_then(|t| t.ws_cap) {
            process::uncap_ws(pid, min, max);
        }
        let priority = original
            .map(|t| t.priority)
            .unwrap_or(NORMAL_PRIORITY_CLASS);
        process::set_priority(pid, priority);
        process::set_eco_qos(pid, false);
        process::set_memory_priority(pid, false);
    }

    /// Hand a unit's memory back. A resting unit is also capped so the memory stays out;
    /// one in use (trimmed by hand) only gets the one-off trim. Returns RAM before and after
    /// (MB) and whether Windows let Rustle touch it.
    fn trim(&mut self, k: UnitKey) -> (f64, f64, bool) {
        let Some(unit) = self.units.get(&k).cloned() else {
            return (0.0, 0.0, false);
        };
        let resting = self.brain.phase(&k) != Phase::Working;
        let mut before = 0.0;
        let mut touched = false;
        for &pid in &unit.pids {
            let ws = process::working_set(pid);
            before += ws as f64 / MB;
            touched |= process::trim(pid);
            if resting {
                self.cap(pid, ws);
            }
        }
        let after = self.unit_ram(&k);
        self.note(format!(
            "Trimmed idle {} (-{:.0} MB)",
            unit.label,
            (before - after).max(0.0)
        ));
        (before, after, touched)
    }

    /// Memory resting apps' RAM caps keep out right now (MB), from what each held when it
    /// was capped. A process that is gone (working set 0) counts nothing.
    fn held_back_mb(&self) -> f64 {
        let caps = self
            .file
            .touched
            .iter()
            .filter(|t| t.ws_cap.is_some())
            .map(|t| (t.held, process::working_set(t.pid)))
            .filter(|&(_, now)| now > 0);
        super::ram::held_back(caps) as f64 / MB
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
                process: u.process.clone(),
                asleep: self.consoles.contains_key(&u.key),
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
            mode: self.ctl.mode,
            level: self.brain.level,
            game_since: self.game.as_ref().map_or(0, |g| g.started),
            held_back_mb: self.held_back_mb(),
            tab_sleep: browsers::is_on(),
            cpu_hist: self.cpu_hist.iter().copied().collect(),
            ram_hist: self.ram_hist.iter().copied().collect(),
            optimized: self.optimized.clone(),
            actions: self.actions.iter().cloned().collect(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            game_hints: self.game_hints.clone(),
        }
        .save();
    }

    /// Stop watching and put everything back.
    pub fn restore(mut self) {
        if self.ctl.mode == Mode::Game {
            self.leave_game();
        }
        self.history.save();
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

    /// What the tray tooltip needs (the update line is the watcher's to add).
    pub fn tray_view(&self) -> super::status::TrayView {
        let (_, r, t) = self.phase_counts();
        let mem = memory::info();
        super::status::TrayView {
            game: self.game.as_ref().map(|g| g.name.clone()),
            resting: r + t,
            held_mb: self.held_back_mb(),
            free_gb: mem.free_gb,
            total_gb: mem.total_gb,
            update: None,
        }
    }

    /// Resting apps for the tray menu, biggest first, at most 8: (label, menu text).
    pub fn resting_for_menu(&self) -> Vec<(String, String)> {
        let mut rows: Vec<(f64, String, String)> = self
            .units
            .values()
            .filter(|u| self.brain.phase(&u.key) != Phase::Working)
            .map(|u| {
                let mb = u
                    .pids
                    .iter()
                    .map(|&p| process::working_set(p) as f64)
                    .sum::<f64>()
                    / MB;
                let asleep = if self.consoles.contains_key(&u.key) {
                    ", asleep"
                } else {
                    ""
                };
                (
                    mb,
                    u.label.clone(),
                    format!("{} · {mb:.0} MB{asleep}", u.label),
                )
            })
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        rows.into_iter().take(8).map(|(_, l, t)| (l, t)).collect()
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
    if let Some(flags) = file.prev_sticky {
        system::set_sticky_keys_flags(flags);
    }
    for name in &file.stopped_services {
        system::start_service(name);
    }
    if let Some(plan) = &file.prev_power_plan {
        system::restore_power_plan(plan);
    }
    for path in &file.relaunch {
        if std::path::Path::new(path).exists() {
            system::launch_unelevated(path);
        }
    }
}

fn mb_text(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// "WSearch, SysMain and 4 more"
fn short_list(v: &[String]) -> String {
    match v.len() {
        0 => String::new(),
        1 => v[0].clone(),
        2 => format!("{} and {}", v[0], v[1]),
        n => format!("{}, {} and {} more", v[0], v[1], n - 2),
    }
}

/// Undo a session whose watcher is gone (crash, reboot, killed).
pub fn restore_orphaned() -> bool {
    let Some(file) = SessionFile::load() else {
        return false;
    };
    for t in &file.touched {
        if process::cpu_times(t.pid).is_some_and(|(_, c)| c == t.created) {
            if t.suspended {
                process::resume(t.pid);
            }
            if let Some((min, max)) = t.ws_cap {
                process::uncap_ws(t.pid, min, max);
            }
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
    // read once per rest, only when language servers may be closed
    let mcp_now: HashSet<u32> = unit
        .pids
        .iter()
        .copied()
        .filter(|&p| process::command_line(p).is_some_and(|c| is_mcp_command(&c)))
        .collect();
    let hits: Vec<u32> = hits
        .into_iter()
        .filter(|&p| !under_mcp(p, &parent, &unit.roots, &|q| mcp_now.contains(&q)))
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

#[cfg(test)]
mod settle_tests {
    use super::*;

    #[test]
    fn mcp_servers_are_recognised_by_their_command_line() {
        assert!(is_mcp_command(
            r"node C:\npm\node_modules\mcp-language-server\dist\index.js --lsp gopls"
        ));
        assert!(is_mcp_command(
            r"npx -y @modelcontextprotocol/server-filesystem C:\code"
        ));
        assert!(is_mcp_command("uvx serena-MCP-server"));
        assert!(!is_mcp_command(
            r"node C:\npm\typescript-language-server\lib\cli.mjs --stdio"
        ));
    }

    #[test]
    fn a_language_server_under_an_mcp_server_is_left_alone() {
        // claude(1) -> node mcp-language-server(2) -> gopls(3); claude(1) -> tsserver(4)
        let parent: HashMap<u32, u32> = [(1, 100), (2, 1), (3, 2), (4, 1)].into();
        let is_mcp = |p: u32| p == 2;
        assert!(
            under_mcp(2, &parent, &[1], &is_mcp),
            "the MCP server itself"
        );
        assert!(under_mcp(3, &parent, &[1], &is_mcp), "its LSP child");
        assert!(
            !under_mcp(4, &parent, &[1], &is_mcp),
            "the agent's own tsserver"
        );
        // a parent loop or a missing parent ends the walk
        let looped: HashMap<u32, u32> = [(5, 6), (6, 5)].into();
        assert!(!under_mcp(5, &looped, &[1], &is_mcp));
    }

    #[test]
    fn never_rest_finds_rested_processes_by_name_not_by_unit_label() {
        let t = |pid| Touched {
            pid,
            created: 1,
            priority: 32,
            suspended: false,
            ws_cap: None,
            held: 0,
        };
        // two chrome processes and a node, all rested; 40 is gone from the process list
        let touched = [t(10), t(11), t(20), t(40)];
        let names: HashMap<u32, &str> = [(10, "chrome"), (11, "chrome"), (20, "node")].into();
        assert_eq!(touched_named(&touched, &names, "chrome"), vec![10, 11]);
        assert_eq!(touched_named(&touched, &names, "Chrome.exe"), vec![10, 11]);
        assert_eq!(touched_named(&touched, &names, "no*"), vec![20]);
        assert!(touched_named(&touched, &names, "firefox").is_empty());
    }

    #[test]
    fn the_last_frame_after_freezing_is_not_typing() {
        // measured: a console drains ~0.7-1.5 M cycles in the half second after its agent stops
        assert!(!typed(1_400_000, true, 1));
        assert!(typed(1_400_000, false, 1));
        assert!(!typed(0, false, 0), "an idle console measured 0 over 30 s");
    }

    /// Replays the poll pattern measured on Orca (one char per 0.5 s poll: ' ' quiet,
    /// '.' 0.3-1 M cycles, '+' 1-5 M) and says whether the agent would wake.
    fn wakes(pattern: &str) -> bool {
        let mut recent = 0u8;
        pattern.chars().any(|ch| {
            let delta = match ch {
                '.' => 600_000,
                '+' => 2_000_000,
                _ => 0,
            };
            recent = (recent << 1) | (delta > WAKE_CYCLES) as u8;
            typed(delta, false, recent)
        })
    }

    /// Feeds each delta (cycles per poll, none settling) to the gate and returns what it decided.
    fn looks(gate: &mut PeekGate, deltas: &[u64]) -> Vec<Look> {
        deltas.iter().map(|d| gate.poll(*d, false, None)).collect()
    }

    #[test]
    fn the_queue_is_only_looked_at_when_the_console_did_something() {
        let mut g = PeekGate::default();
        assert_eq!(
            g.poll(0, false, None),
            Look::Idle,
            "an idle console: no helper"
        );
        assert_eq!(
            g.poll(5_000_000, true, None),
            Look::Idle,
            "draining the last frame"
        );
        assert_eq!(
            g.poll(80_000, false, None),
            Look::Peek,
            "a key to a frozen agent"
        );
    }

    #[test]
    fn a_scheduled_trim_and_rest_never_trim_twice() {
        assert!(!trim_on_rest(false, true, RestLevel::Deep, Phase::Trimmed));
        assert!(trim_on_rest(false, true, RestLevel::Deep, Phase::Resting));
        assert!(trim_on_rest(true, false, RestLevel::Light, Phase::Resting));
        assert!(!trim_on_rest(false, true, RestLevel::Light, Phase::Resting));
    }

    #[test]
    fn a_larger_idle_console_burst_does_not_chain_helpers() {
        let mut g = PeekGate::default();
        for (input, expected) in [
            (Some(7), Look::Idle),
            (Some(8), Look::Peek),
            (None, Look::Peek),
        ] {
            g.peeked(Some(7));
            for delta in [0, 332_000, 0, 0] {
                assert_eq!(g.poll(delta, false, input), Look::Absorb);
            }
            assert_eq!(g.poll(0, false, input), expected);
        }
    }

    #[test]
    fn only_one_idle_burst_near_one_second_can_be_residue() {
        for deltas in [
            [332_000, 0, 0, 0],
            [0, 0, 390_000, 0],
            [0, 270_000, 80_000, 0],
        ] {
            let mut g = PeekGate::default();
            g.peeked(Some(1));
            for delta in deltas {
                g.poll(delta, false, Some(1));
            }
            assert_eq!(g.poll(0, false, Some(1)), Look::Peek);
        }
    }

    #[test]
    fn a_peeks_residue_does_not_cause_the_next_peek() {
        // measured on Orca: one 130-175 K burst, third poll after the helper
        let mut g = PeekGate::default();
        g.peeked(None);
        let l = looks(&mut g, &[0, 0, 175_000, 0, 0, 0]);
        assert_eq!(l[..4], [Look::Absorb; 4]);
        assert!(l[4..].iter().all(|x| *x == Look::Idle), "nothing owed");
    }

    #[test]
    fn input_during_a_hold_is_looked_at_once_the_hold_ends() {
        let mut g = PeekGate::default();
        g.peeked(None);
        // a paste lands with the residue
        let l = looks(&mut g, &[0, 0, 420_000, 0, 0]);
        assert_eq!(l[4], Look::Peek);
        // a key in a quiet slot, plus the residue
        g.peeked(None);
        let l = looks(&mut g, &[90_000, 0, 140_000, 0, 0]);
        assert_eq!(l[4], Look::Peek);
        // and only once
        g.peeked(None);
        looks(&mut g, &[0, 0, 0, 0]);
        assert_eq!(g.poll(0, false, None), Look::Idle);
    }

    #[test]
    fn a_hold_does_not_hide_later_console_work() {
        let mut g = PeekGate::default();
        g.peeked(None);
        looks(&mut g, &[0, 0, 150_000, 0]);
        assert_eq!(g.poll(130_000, false, None), Look::Peek);
    }

    #[test]
    fn an_idle_terminals_lone_blips_never_wake_it() {
        // 18296 over 90 s, and blips far denser than measured (4 s apart) still are not typing
        assert!(!wakes(
            "                   .                                       .          "
        ));
        assert!(!wakes("  .       .       .       .  "));
    }

    #[test]
    fn typing_wakes_it() {
        assert!(wakes(" . . "), "two keys within 3 s");
        assert!(wakes("   +   "), "a burst: paste or resize");
        assert!(wakes(".++++++.+++"), "a terminal in use");
    }
}
