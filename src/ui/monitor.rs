// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! What the window shows live: processes grouped by app, CPU, RAM and GPU. Sampled on its
//! own thread while the window is open; closing the window ends the thread. In front it
//! looks at every process every 2 s; behind other windows every 10 s, and minimized not at
//! all. The CPU and RAM charts keep a point every 2 s either way (two cheap system reads),
//! so they have no gaps when the window comes back.
use crate::config::{Config, any_matches};
use crate::sys::{gpu::GpuSampler, memory, process, system};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub const PERIOD: Duration = Duration::from_secs(2);
/// How often the process list is read while the window is behind other windows.
const BEHIND_PERIOD: Duration = Duration::from_secs(10);

/// Where the window is, set by the UI every frame and read by the sampling thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Front = 0,
    Behind = 1,
    Minimized = 2,
}

static PACE: AtomicU8 = AtomicU8::new(Pace::Front as u8);

pub fn set_pace(p: Pace) {
    PACE.store(p as u8, Ordering::Relaxed);
}

fn pace() -> Pace {
    match PACE.load(Ordering::Relaxed) {
        1 => Pace::Behind,
        2 => Pace::Minimized,
        _ => Pace::Front,
    }
}

/// Whether this tick reads the whole process list, given where the window is and how long
/// ago the last full read was.
fn full_read_due(pace: Pace, since_full: Duration) -> bool {
    match pace {
        Pace::Front => true,
        Pace::Behind => since_full >= BEHIND_PERIOD,
        Pace::Minimized => false,
    }
}
/// 15 minutes of 2 s points.
pub const LIVE_POINTS: usize = 450;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    App,
    Agent,
    Game,
    Windows,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub cpu: f32,
    pub ram_mb: f64,
    pub gpu: f32,
}

#[derive(Clone, Debug)]
pub struct AppRow {
    /// Normalized exe name ("chrome"): the group key.
    pub name: String,
    pub display: String,
    pub kind: Kind,
    /// Percent of the whole CPU (all cores), like Task Manager.
    pub cpu: f32,
    pub ram_mb: f64,
    pub gpu: f32,
    pub procs: Vec<Proc>,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub cpu: f32,
    pub cores: usize,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub cache_gb: f64,
    pub compressed_gb: f64,
    pub gpu: Option<f32>,
    pub apps: Vec<AppRow>,
    pub process_count: usize,
    /// Live history, oldest first.
    pub cpu_hist: Vec<f32>,
    pub ram_hist: Vec<f32>,
    pub gpu_hist: Vec<f32>,
    /// Icons not sent before: (app key, 32x32 RGBA). Each app's icon is sent once.
    pub new_icons: Vec<(String, Vec<u8>)>,
}

/// Processes that belong to Windows itself.
const WINDOWS_PROCS: &[&str] = &[
    "system",
    "registry",
    "memory compression",
    "memcompression",
    "secure system",
    "idle",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "dwm",
    "fontdrvhost",
    "explorer",
    "sihost",
    "taskhostw",
    "ctfmon",
    "searchhost",
    "searchindexer",
    "startmenuexperiencehost",
    "shellexperiencehost",
    "runtimebroker",
    "textinputhost",
    "spoolsv",
    "audiodg",
    "wmiprvse",
    "dllhost",
    "conhost",
    "msmpeng",
    "nissrv",
    "securityhealthservice",
    "securityhealthsystray",
    "smartscreen",
    "lockapp",
    "systemsettings",
    "applicationframehost",
    "widgets",
    "widgetservice",
    "phoneexperiencehost",
    "msedgewebview2",
    "useroobebroker",
    "wudfhost",
    "dashost",
    "unsecapp",
    "sgrmbroker",
    "mpdefendercoreservice",
];

/// Exe names people do not recognise, and what to call them.
const FRIENDLY: &[(&str, &str)] = &[
    ("chrome", "Google Chrome"),
    ("msedge", "Microsoft Edge"),
    ("brave", "Brave"),
    ("firefox", "Firefox"),
    ("code", "Visual Studio Code"),
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("orca", "Orca"),
    ("discord", "Discord"),
    ("zalo", "Zalo"),
    ("telegram", "Telegram"),
    ("spotify", "Spotify"),
    ("steam", "Steam"),
    ("steamwebhelper", "Steam"),
    ("robloxplayerbeta", "Roblox"),
    ("windowsterminal", "Windows Terminal"),
    ("explorer", "File Explorer"),
    ("msmpeng", "Microsoft Defender"),
    ("memcompression", "Memory Compression"),
    ("memory compression", "Memory Compression"),
    ("svchost", "Service Host"),
    ("dwm", "Desktop Window Manager"),
    ("node", "Node.js"),
    ("rustle", "Rustle"),
    ("onedrive", "OneDrive"),
    ("teams", "Microsoft Teams"),
    ("ms-teams", "Microsoft Teams"),
    ("winword", "Word"),
    ("excel", "Excel"),
    ("powerpnt", "PowerPoint"),
    ("notion", "Notion"),
    ("obs64", "OBS Studio"),
    ("system", "System"),
];

/// Helpers that should count toward the app they serve.
fn group_name(name: &str) -> &str {
    match name {
        "steamwebhelper" => "steam",
        "memory compression" => "memcompression",
        _ => name,
    }
}

pub fn display_name(name: &str) -> String {
    if let Some((_, d)) = FRIENDLY.iter().find(|(n, _)| *n == name) {
        return d.to_string();
    }
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub fn is_windows(name: &str) -> bool {
    WINDOWS_PROCS.contains(&name)
}

fn kind_of(name: &str, path: Option<&str>, cfg: &Config) -> Kind {
    let agent = cfg
        .workers
        .iter()
        .any(|g| g.name.to_ascii_lowercase().contains("agent") && any_matches(&g.processes, name));
    if crate::engine::games::is_listed(name, false, &cfg.games, &cfg.not_games) {
        Kind::Game
    } else if agent {
        Kind::Agent
    } else if is_windows(name)
        || path.is_some_and(|p| {
            let p = p.to_ascii_lowercase();
            p.starts_with(r"c:\windows\")
        })
    {
        Kind::Windows
    } else {
        Kind::App
    }
}

struct Sampler {
    cfg: Config,
    gpu: Option<GpuSampler>,
    prev: HashMap<u32, (u64, u64)>, // pid -> (cpu 100ns, created)
    prev_sys: (u64, u64),
    prev_at: Instant,
    paths: HashMap<u32, Option<String>>,
    /// java processes and whether they are Minecraft (command line read once each).
    minecraft: HashMap<u32, bool>,
    cpu_hist: VecDeque<f32>,
    ram_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
    cores: usize,
    /// Smoothed CPU per app, so the numbers and the order do not flicker.
    cpu_ema: HashMap<String, f32>,
    icons_sent: std::collections::HashSet<String>,
}

impl Sampler {
    fn new() -> Sampler {
        Sampler {
            cfg: Config::load(),
            gpu: GpuSampler::new(),
            prev: HashMap::new(),
            prev_sys: system::cpu_times_total(),
            prev_at: Instant::now(),
            paths: HashMap::new(),
            minecraft: HashMap::new(),
            cpu_hist: VecDeque::with_capacity(LIVE_POINTS),
            ram_hist: VecDeque::with_capacity(LIVE_POINTS),
            gpu_hist: VecDeque::with_capacity(LIVE_POINTS),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            cpu_ema: HashMap::new(),
            icons_sent: Default::default(),
        }
    }

    /// System CPU since the last call and RAM now, added to the charts. Cheap: two system
    /// calls, so it runs every tick even while the process list is not read.
    fn totals(&mut self) -> (f32, memory::MemInfo) {
        let (idle, total) = system::cpu_times_total();
        let (pi, pt) = self.prev_sys;
        self.prev_sys = (idle, total);
        let dt = total.saturating_sub(pt);
        let cpu = if dt == 0 {
            0.0
        } else {
            (100.0 * (1.0 - idle.saturating_sub(pi) as f64 / dt as f64)).clamp(0.0, 100.0) as f32
        };
        let mem = memory::info();
        let used = mem.total_gb - mem.free_gb;
        push(&mut self.cpu_hist, cpu);
        push(
            &mut self.ram_hist,
            (used / mem.total_gb.max(0.1) * 100.0) as f32,
        );
        (cpu, mem)
    }

    /// A tick without the process list: the charts move on, GPU holds its last value so its
    /// chart stays in step with the others.
    fn tick_light(&mut self) {
        self.totals();
        if let Some(&last) = self.gpu_hist.back() {
            push(&mut self.gpu_hist, last);
        }
    }

    fn sample(&mut self) -> Snapshot {
        let elapsed_100ns = (self.prev_at.elapsed().as_secs_f64() * 1e7).max(1.0);
        self.prev_at = Instant::now();

        let (cpu, mem) = self.totals();
        let gpu = self.gpu.as_mut().map(|g| g.sample());
        let procs = process::snapshot();
        self.paths
            .retain(|pid, _| procs.iter().any(|p| p.pid == *pid));
        self.minecraft
            .retain(|pid, _| procs.iter().any(|p| p.pid == *pid));
        let mut next = HashMap::with_capacity(procs.len());
        let mut groups: HashMap<String, AppRow> = HashMap::new();
        let mut compressed = 0.0;
        for p in &procs {
            if p.pid == 0 {
                continue;
            }
            let ram_mb = process::working_set(p.pid) as f64 / (1024.0 * 1024.0);
            let mut pcpu = 0.0;
            if let Some((c, created)) = process::cpu_times(p.pid) {
                if let Some((pc, pcreated)) = self.prev.get(&p.pid)
                    && *pcreated == created
                {
                    pcpu = (c.saturating_sub(*pc) as f64 / elapsed_100ns / self.cores as f64
                        * 100.0) as f32;
                }
                next.insert(p.pid, (c, created));
            }
            let pgpu = gpu
                .as_ref()
                .and_then(|g| g.by_pid.get(&p.pid).copied())
                .unwrap_or(0.0);
            let key = group_name(&p.name).to_string();
            if key == "memcompression" {
                compressed += ram_mb / 1024.0;
            }
            let path = self
                .paths
                .entry(p.pid)
                .or_insert_with(|| process::image_path(p.pid))
                .clone();
            let row = groups.entry(key.clone()).or_insert_with(|| AppRow {
                display: display_name(&key),
                kind: kind_of(&key, path.as_deref(), &self.cfg),
                name: key,
                cpu: 0.0,
                ram_mb: 0.0,
                gpu: 0.0,
                procs: Vec::new(),
            });
            if crate::engine::games::is_java(&row.name)
                && *self.minecraft.entry(p.pid).or_insert_with(|| {
                    process::command_line(p.pid)
                        .is_some_and(|c| crate::engine::games::is_minecraft(&c))
                })
                && crate::engine::games::is_listed(
                    &row.name,
                    true,
                    &self.cfg.games,
                    &self.cfg.not_games,
                )
            {
                row.kind = Kind::Game;
            }
            row.cpu += pcpu;
            row.ram_mb += ram_mb;
            row.gpu = row.gpu.max(pgpu);
            row.procs.push(Proc {
                pid: p.pid,
                cpu: pcpu,
                ram_mb,
                gpu: pgpu,
            });
        }
        self.prev = next;
        let mut apps: Vec<AppRow> = groups.into_values().collect();
        let mut ema = HashMap::with_capacity(apps.len());
        let mut new_icons = Vec::new();
        for a in &mut apps {
            a.procs.sort_by(|x, y| y.ram_mb.total_cmp(&x.ram_mb));
            let prev = self.cpu_ema.get(&a.name).copied().unwrap_or(a.cpu);
            a.cpu = prev + (a.cpu - prev) * 0.45;
            ema.insert(a.name.clone(), a.cpu);
            if self.icons_sent.insert(a.name.clone()) {
                let icon = a
                    .procs
                    .iter()
                    .find_map(|p| self.paths.get(&p.pid).cloned().flatten())
                    .and_then(|path| crate::sys::icons::exe_icon(&path));
                if let Some(px) = icon {
                    new_icons.push((a.name.clone(), px));
                }
            }
        }
        self.cpu_ema = ema;
        apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.ram_mb.total_cmp(&a.ram_mb)));

        let used = mem.total_gb - mem.free_gb;
        if let Some(g) = &gpu {
            push(&mut self.gpu_hist, g.total);
        }
        Snapshot {
            cpu,
            cores: self.cores,
            ram_used_gb: used,
            ram_total_gb: mem.total_gb,
            cache_gb: memory::cache_gb(),
            compressed_gb: compressed,
            gpu: gpu.map(|g| g.total),
            process_count: procs.len(),
            apps,
            cpu_hist: self.cpu_hist.iter().copied().collect(),
            ram_hist: self.ram_hist.iter().copied().collect(),
            gpu_hist: self.gpu_hist.iter().copied().collect(),
            new_icons,
        }
    }
}

fn push(q: &mut VecDeque<f32>, v: f32) {
    if q.len() == LIVE_POINTS {
        q.pop_front();
    }
    q.push_back(v);
}

/// Start sampling; the thread ends as soon as the window drops its receiver.
pub fn start(tx: Sender<super::Msg>, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        let mut s = Sampler::new();
        // the first CPU numbers need a baseline; its icons still go to the window
        let mut icons = s.sample().new_icons;
        std::thread::sleep(Duration::from_millis(700));
        let mut last_full: Option<Instant> = None;
        loop {
            let since = last_full.map_or(Duration::MAX, |t| t.elapsed());
            if full_read_due(pace(), since) {
                last_full = Some(Instant::now());
                let mut snap = s.sample();
                snap.new_icons.append(&mut icons);
                if tx.send(super::Msg::Live(Box::new(snap))).is_err() {
                    break;
                }
                ctx.request_repaint();
            } else {
                s.tick_light();
            }
            wait_tick();
        }
    });
}

/// Sleep one period, but cut it short when the window comes to the front after being
/// behind or minimized, so it shows fresh numbers at once.
fn wait_tick() {
    let start = Instant::now();
    let was = pace();
    while start.elapsed() < PERIOD {
        std::thread::sleep(Duration::from_millis(100));
        if was != Pace::Front && pace() == Pace::Front {
            return;
        }
    }
}

/// What an End button closes, once the user confirms.
#[derive(Clone, Debug)]
pub struct EndTarget {
    pub display: String,
    pub pids: Vec<u32>,
    /// Also end every process started under `pids` (an agent's MCP and dev servers).
    pub tree: bool,
}

impl EndTarget {
    pub fn of_row(row: &AppRow) -> Self {
        EndTarget {
            display: row.display.clone(),
            pids: row.procs.iter().map(|p| p.pid).collect(),
            tree: false,
        }
    }
}

/// Windows itself, the never-touch list and Rustle can't be ended from Rustle.
pub fn can_end(kind: Kind, name: &str, cfg: &Config) -> bool {
    kind != Kind::Windows && name != "rustle" && !any_matches(&cfg.never_touch, name)
}

/// The pids `t` would end right now, children first. Never Rustle, never a system pid, never
/// a never-touch process that happens to sit under a tree.
pub fn end_plan(t: &EndTarget, cfg: &Config) -> Vec<u32> {
    let me = std::process::id();
    let procs = process::snapshot();
    let pids = if t.tree {
        crate::engine::units::tree_children_first(&t.pids, &procs)
    } else {
        t.pids.clone()
    };
    pids.into_iter()
        .filter(|&pid| pid > 4 && pid != me)
        .filter(|pid| {
            procs
                .iter()
                .find(|p| p.pid == *pid)
                .is_some_and(|p| p.name != "rustle" && !any_matches(&cfg.never_touch, &p.name))
        })
        .collect()
}

/// End what the user confirmed. Returns how many processes closed.
pub fn end(t: &EndTarget, cfg: &Config) -> usize {
    end_plan(t, cfg)
        .into_iter()
        .filter(|&pid| process::kill(pid))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_well() {
        assert_eq!(display_name("chrome"), "Google Chrome");
        assert_eq!(display_name("figma"), "Figma");
        assert_eq!(group_name("steamwebhelper"), "steam");
    }

    #[test]
    fn windows_protected_and_rustle_cannot_be_ended() {
        let cfg = Config::default();
        assert!(!can_end(Kind::Windows, "memcompression", &cfg));
        assert!(!can_end(Kind::App, "rustle", &cfg));
        assert!(!can_end(Kind::App, "audiodg", &cfg), "never-touch list");
        assert!(can_end(Kind::Agent, "claude", &cfg));
        assert!(can_end(Kind::App, "chrome", &cfg));
    }

    #[test]
    fn reads_the_process_list_less_when_nobody_looks() {
        let s = Duration::from_secs;
        assert!(full_read_due(Pace::Front, s(0)), "in front: every tick");
        assert!(!full_read_due(Pace::Behind, s(4)));
        assert!(full_read_due(Pace::Behind, s(10)));
        assert!(full_read_due(Pace::Behind, Duration::MAX), "first read");
        assert!(
            !full_read_due(Pace::Minimized, Duration::MAX),
            "minimized: never"
        );
    }

    #[test]
    fn kinds() {
        let cfg = Config::default();
        assert_eq!(kind_of("svchost", None, &cfg), Kind::Windows);
        assert_eq!(kind_of("claude", None, &cfg), Kind::Agent);
        // a library game is only suggested until the user lists it
        let hades = Some(r"D:\steamapps\common\Hades\Hades.exe");
        assert_eq!(kind_of("hades", hades, &cfg), Kind::App);
        let mut listed = cfg.clone();
        listed.games.push("Hades".into());
        assert_eq!(kind_of("hades", hades, &listed), Kind::Game);
        assert_eq!(
            kind_of("javaw", None, &cfg),
            Kind::App,
            "Java apps are not games"
        );
        assert_eq!(
            kind_of("figma", Some(r"C:\Users\x\Figma.exe"), &cfg),
            Kind::App
        );
    }
}
