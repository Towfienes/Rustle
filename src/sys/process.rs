// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Process snapshot and the per-process knobs Rustle turns.
use super::ffi::*;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    /// Lower-case image name without ".exe", e.g. "chrome".
    pub name: String,
}

/// One Toolhelp snapshot of every process.
pub fn snapshot() -> Vec<ProcInfo> {
    let mut out = Vec::with_capacity(512);
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if !snap.is_valid() {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap.0, &mut e);
        while ok != 0 {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            out.push(ProcInfo {
                pid: e.th32ProcessID,
                ppid: e.th32ParentProcessID,
                name: normalize_name(&String::from_utf16_lossy(&e.szExeFile[..len])),
            });
            ok = Process32NextW(snap.0, &mut e);
        }
    }
    out
}

/// Share extension handling with config matches, which need no lowercase copy for exact names.
pub fn exe_stem(s: &str) -> &str {
    let s = s.trim();
    match s.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => s,
    }
}

pub fn normalize_name(s: &str) -> String {
    exe_stem(s).to_ascii_lowercase()
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    let h = Handle(unsafe { OpenProcess(access, 0, pid) });
    h.is_valid().then_some(h)
}

/// Kernel + user CPU time in 100 ns units, plus the creation time (identifies pid reuse).
pub fn cpu_times(pid: u32) -> Option<(u64, u64)> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut c, mut e, mut k, mut u) = Default::default();
    let ok = unsafe { GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) };
    (ok != 0).then(|| (k.as_u64() + u.as_u64(), FILETIME::as_u64(c)))
}

/// CPU cycles spent so far plus the creation time. Cycle counts are exact, unlike
/// GetProcessTimes, which moves in 15.6 ms steps and makes idle apps look busy.
pub fn cpu_cycles(pid: u32) -> Option<(u64, u64)> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut c, mut e, mut k, mut u) = Default::default();
    let mut cycles = 0u64;
    let ok = unsafe {
        GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u) != 0
            && QueryProcessCycleTime(h.0, &mut cycles) != 0
    };
    ok.then(|| (cycles, FILETIME::as_u64(c)))
}

/// Resident memory (working set) in bytes.
pub fn working_set(pid: u32) -> u64 {
    let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return 0;
    };
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    if unsafe { K32GetProcessMemoryInfo(h.0, &mut c, c.cb) } != 0 {
        c.WorkingSetSize as u64
    } else {
        0
    }
}

pub fn image_path(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Full command line of another process (needs PROCESS_QUERY_LIMITED_INFORMATION).
pub fn command_line(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut size: u32 = 4096;
    for _ in 0..3 {
        // u64 storage keeps the UNICODE_STRING header pointer-aligned.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let mut ret = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                h.0,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                size,
                &mut ret,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            size = ret.max(size * 2);
            continue;
        }
        if status < 0 {
            return None;
        }
        let us = unsafe { &*(buf.as_ptr() as *const UNICODE_STRING) };
        if us.Buffer.is_null() {
            return Some(String::new());
        }
        let chars = unsafe { std::slice::from_raw_parts(us.Buffer, us.Length as usize / 2) };
        return Some(String::from_utf16_lossy(chars));
    }
    None
}

pub fn priority(pid: u32) -> Option<u32> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let p = unsafe { GetPriorityClass(h.0) };
    (p != 0).then_some(p)
}

pub fn set_priority(pid: u32, class: u32) -> bool {
    open(pid, PROCESS_SET_INFORMATION).is_some_and(|h| unsafe { SetPriorityClass(h.0, class) } != 0)
}

/// EcoQoS ("Efficiency mode" in Task Manager): the scheduler prefers efficient cores
/// and low clocks for this process.
pub fn set_eco_qos(pid: u32, on: bool) -> bool {
    let Some(h) = open(pid, PROCESS_SET_INFORMATION) else {
        return false;
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    unsafe {
        SetProcessInformation(
            h.0,
            PROCESS_POWER_THROTTLING,
            (&state as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        ) != 0
    }
}

/// Low memory priority: under pressure Windows evicts these pages before anyone else's.
pub fn set_memory_priority(pid: u32, low: bool) -> bool {
    let Some(h) = open(pid, PROCESS_SET_INFORMATION) else {
        return false;
    };
    let level: u32 = if low {
        MEMORY_PRIORITY_LOW
    } else {
        MEMORY_PRIORITY_NORMAL
    };
    unsafe {
        SetProcessInformation(
            h.0,
            PROCESS_MEMORY_PRIORITY,
            (&level as *const u32).cast(),
            4,
        ) != 0
    }
}

/// Move the process's pages out of RAM (to the standby list / page file).
/// The app keeps running and faults pages back as it touches them.
pub fn trim(pid: u32) -> bool {
    open(pid, PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA)
        .is_some_and(|h| unsafe { K32EmptyWorkingSet(h.0) } != 0)
}

/// The working-set limits Windows has for a process now: (min, max) bytes.
pub fn ws_limits(pid: u32) -> Option<(u64, u64)> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut min, mut max, mut flags) = (0usize, 0usize, 0u32);
    let ok = unsafe { GetProcessWorkingSetSizeEx(h.0, &mut min, &mut max, &mut flags) } != 0;
    ok.then_some((min as u64, max as u64))
}

/// Hold a resting process to at most `max` bytes of RAM: a hard cap, so it cannot pull its
/// memory straight back. Pages over the cap go to the standby list (still counted as free)
/// and come back in microseconds if the app touches them.
pub fn cap_ws(pid: u32, max: u64) -> bool {
    let Some(h) = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA) else {
        return false;
    };
    let min = (max / 8).max(1 << 20) as usize;
    unsafe {
        SetProcessWorkingSetSizeEx(
            h.0,
            min,
            max as usize,
            QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_ENABLE,
        ) != 0
    }
}

/// Lift the cap: back to the limits it had (soft, as Windows sets them by default).
pub fn uncap_ws(pid: u32, min: u64, max: u64) -> bool {
    let Some(h) = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA) else {
        return false;
    };
    unsafe {
        SetProcessWorkingSetSizeEx(
            h.0,
            min as usize,
            max as usize,
            QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
        ) != 0
    }
}

/// Freeze every thread of a process (an idle agent asleep). Each call must be paired with
/// one `resume`: Windows counts them.
pub fn suspend(pid: u32) -> bool {
    open(pid, PROCESS_SUSPEND_RESUME).is_some_and(|h| unsafe { NtSuspendProcess(h.0) } >= 0)
}

pub fn resume(pid: u32) -> bool {
    open(pid, PROCESS_SUSPEND_RESUME).is_some_and(|h| unsafe { NtResumeProcess(h.0) } >= 0)
}

pub fn kill(pid: u32) -> bool {
    open(pid, PROCESS_TERMINATE).is_some_and(|h| unsafe { TerminateProcess(h.0, 1) } != 0)
}

/// Pids that own at least one visible, titled top-level window (real apps, not helpers).
pub fn pids_with_windows() -> HashSet<u32> {
    unsafe extern "system" fn cb(hwnd: HWND, l: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                (*(l as *mut HashSet<u32>)).insert(pid);
            }
        }
        1
    }
    let mut set = HashSet::new();
    unsafe { EnumWindows(cb, &mut set as *mut _ as LPARAM) };
    set
}

pub fn foreground_pid() -> Option<u32> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd == 0 {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid != 0).then_some(pid)
}

/// The pid of the window in front when it covers its whole monitor without a title bar
/// (borderless or exclusive fullscreen: games, videos, slides). A maximized window keeps its
/// title bar, so it does not count.
pub fn foreground_fullscreen_pid() -> Option<u32> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 || hwnd == GetShellWindow() || hwnd == GetDesktopWindow() {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if style & WS_CAPTION == WS_CAPTION {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
            return None;
        }
        let m = mi.rcMonitor;
        let covers =
            r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
        if !covers {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid != 0).then_some(pid)
    }
}

/// Child lists keyed by parent pid.
pub fn children_map(procs: &[ProcInfo]) -> HashMap<u32, Vec<u32>> {
    let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs {
        if p.pid != p.ppid {
            map.entry(p.ppid).or_default().push(p.pid);
        }
    }
    map
}

/// The pid itself plus all descendants.
pub fn subtree(root: u32, kids: &HashMap<u32, Vec<u32>>) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        if let Some(c) = kids.get(&out[i]) {
            for &k in c {
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_seconds_old() {
        let (_, created) = cpu_cycles(std::process::id()).unwrap();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let age = crate::engine::brain::age_secs(created, now_ms).unwrap();
        assert!(age < 120, "the test binary started {age} s ago");
    }

    /// Manual, read-only: which processes Optimize RAM would see as working right now.
    /// `cargo test --release busy_now -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn busy_now() {
        let mhz = crate::sys::system::cpu_mhz();
        let procs = snapshot();
        let first: Vec<_> = procs.iter().map(|p| (p, cpu_cycles(p.pid))).collect();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let (mut idle_mb, mut busy_mb, mut idle_n) = (0u64, 0u64, 0);
        let mut busy = Vec::new();
        for (p, c0) in first {
            let (Some((c0, cr)), Some((c1, cr1))) = (c0, cpu_cycles(p.pid)) else {
                continue;
            };
            if cr != cr1 {
                continue;
            }
            let ms = (c1 - c0) as f64 / (mhz * 1000.0);
            let ws = working_set(p.pid) >> 20;
            if ms > crate::engine::ram::BUSY_MS_PER_SEC {
                busy_mb += ws;
                busy.push((ms, p.name.clone(), ws));
            } else if ws >= 8 {
                idle_mb += ws;
                idle_n += 1;
            }
        }
        busy.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (ms, name, ws) in &busy {
            println!("working {ms:>7.1} ms/s {ws:>6} MB  {name}");
        }
        println!(
            "{} working ({busy_mb} MB), {idle_n} idle over 8 MB ({idle_mb} MB)",
            busy.len()
        );
    }

    /// The real chain a resting app goes through, on a child of the test: freeze, trim, cap,
    /// lift the cap, thaw. Needs no admin (the test owns the child).
    #[test]
    fn rest_chain_on_a_real_process() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 30 127.0.0.1 >nul"])
            .spawn()
            .expect("start a child");
        let pid = child.id();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let before = ws_limits(pid).expect("limits readable");

        assert!(suspend(pid), "freeze");
        assert!(trim(pid), "trim");
        assert!(cap_ws(pid, 64 << 20), "cap");
        let (_, max) = ws_limits(pid).unwrap();
        assert_eq!(max, 64 << 20, "the cap is in place");
        assert!(uncap_ws(pid, before.0, before.1), "lift the cap");
        assert_eq!(
            ws_limits(pid).unwrap(),
            before,
            "limits are back as they were"
        );
        assert!(resume(pid), "thaw");
        // thawed, it still runs: it has not exited on its own yet
        assert!(child.try_wait().unwrap().is_none());
        let _ = child.kill();
        let _ = child.wait();
    }

    /// The fake agent: run by the test below as a child of the test binary. It holds 200 MB
    /// and keeps touching every page, like an app that is busy in the background.
    #[test]
    #[ignore]
    fn fake_agent_child() {
        if std::env::var_os("RUSTLE_FAKE_AGENT").is_none() {
            return;
        }
        let mut mem = vec![0u8; 200 << 20];
        loop {
            for i in (0..mem.len()).step_by(4096) {
                mem[i] = mem[i].wrapping_add(1);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Rest, sleep, wake, trim on a real process that keeps working: the cap holds its
    /// memory down, a frozen process burns no CPU, a thawed and uncapped one takes its
    /// memory back, and a trim hands it back again.
    #[test]
    fn rest_sleep_wake_trim_on_a_working_process() {
        use std::time::{Duration, Instant};
        // killed however the test ends, so a failed assert never leaves it running
        struct Guard(std::process::Child);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "sys::process::tests::fake_agent_child",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("RUSTLE_FAKE_AGENT", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("start the fake agent");
        let pid = child.id();
        let _guard = Guard(child);
        let mb = |p| working_set(p) / (1 << 20);
        let wait_for = |secs: u64, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() && t.elapsed() < Duration::from_secs(secs) {
                std::thread::sleep(Duration::from_millis(100));
            }
            ok()
        };
        assert!(
            wait_for(10, &|| mb(pid) >= 180),
            "the fake agent never filled its memory"
        );
        let limits = ws_limits(pid).unwrap();

        // Rest: trim and cap. It keeps touching all 200 MB, yet stays under the cap.
        let cap = crate::engine::ram::cap_for(working_set(pid));
        assert!(trim(pid) && cap_ws(pid, cap), "rest");
        std::thread::sleep(Duration::from_millis(1500));
        let rested = mb(pid);
        assert!(
            rested <= cap / (1 << 20) + 8,
            "capped at {} MB but holds {rested} MB",
            cap / (1 << 20)
        );

        // Sleep: frozen, its CPU cycles stop.
        assert!(suspend(pid), "freeze");
        std::thread::sleep(Duration::from_millis(200));
        // cycles, not GetProcessTimes: those move in 15.6 ms steps, and the fake agent mostly
        // sleeps, so "it runs again" below failed about half the time on a quiet PC
        let c0 = cpu_cycles(pid).unwrap().0;
        std::thread::sleep(Duration::from_millis(600));
        let c1 = cpu_cycles(pid).unwrap().0;
        assert_eq!(c0, c1, "a frozen process runs no cycles");

        // Wake: thawed and uncapped, it works again and takes its memory back.
        assert!(resume(pid) && uncap_ws(pid, limits.0, limits.1), "wake");
        assert!(
            wait_for(5, &|| mb(pid) >= 180),
            "awake again it should hold its 200 MB, has {} MB",
            mb(pid)
        );
        assert!(cpu_cycles(pid).unwrap().0 > c1, "it runs again");

        // Trim by hand: memory goes back at once.
        let before = mb(pid);
        assert!(trim(pid), "trim");
        let after = mb(pid);
        assert!(
            after < before / 2,
            "trim handed back {before} -> {after} MB"
        );
    }
}
