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

/// "Chrome.EXE" -> "chrome". Config entries go through the same function.
pub fn normalize_name(s: &str) -> String {
    let lower = s.trim().to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .map(str::to_owned)
        .unwrap_or(lower)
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
