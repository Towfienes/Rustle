// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Elevation, the no-UAC scheduled task, services, power plans and sleep blocking.
use super::ffi::*;
use std::os::windows::process::CommandExt;
use std::process::{Command, Output};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TASK_NAME: &str = "Rustle";
/// The task the app registered while it was still called Lullaram.
const LEGACY_TASK_NAME: &str = "Lullaram";
/// Windows' built-in High performance plan.
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

/// Run a console tool without flashing a window.
pub fn run(exe: &str, args: &[&str]) -> Option<Output> {
    Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
}

pub fn run_ok(exe: &str, args: &[&str]) -> bool {
    run(exe, args).is_some_and(|o| o.status.success())
}

/// One-off PowerShell (setup actions only, never in the watcher loop).
pub fn powershell(script: &str) -> Option<Output> {
    run(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ],
    )
}

pub fn is_admin() -> bool {
    unsafe {
        let mut token: HANDLE = 0;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = Handle(token);
        let mut elevated: u32 = 0;
        let mut ret = 0;
        GetTokenInformation(
            token.0,
            TOKEN_ELEVATION_CLASS,
            (&mut elevated as *mut u32).cast(),
            4,
            &mut ret,
        ) != 0
            && elevated != 0
    }
}

/// Windows shows the "app starting" spinner next to the pointer whenever a GUI-subsystem
/// program starts, and keeps it for seconds when that program never asks for a message (a
/// first GUI call even extends it). Rustle's quiet helpers (`--peek-console`, `--agent-event`)
/// start many times a minute and never open a window, so the pointer kept spinning with
/// nothing on screen. The first GetMessage turns the spinner off, so post one message to this
/// thread and take it straight back.
pub fn end_launch_cursor() {
    // SAFETY: MSG is plain data; the posted WM_NULL makes GetMessageW return at once.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        // a thread has no message queue until its first message call; this one makes it
        PeekMessageW(&mut msg, 0, 0, 0, 0);
        if PostThreadMessageW(GetCurrentThreadId(), 0, 0, 0) != 0 {
            GetMessageW(&mut msg, 0, 0, 0);
        }
    }
}

pub fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

/// Relaunch this exe elevated (one UAC prompt). Returns false if the user said no.
pub fn relaunch_elevated(args: &str) -> bool {
    let exe = wide(&exe_path());
    let params = wide(args);
    let r = unsafe {
        ShellExecuteW(
            0,
            wide("runas").as_ptr(),
            exe.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    r > 32
}

/// ShellExecute a file or URI with a verb ("open", "runas"). True when Windows started it.
pub fn shell_open(verb: &str, file: &str, params: &str) -> bool {
    let (v, f, p) = (wide(verb), wide(file), wide(params));
    let r = unsafe {
        ShellExecuteW(
            0,
            v.as_ptr(),
            f.as_ptr(),
            if params.is_empty() {
                std::ptr::null()
            } else {
                p.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    r > 32
}

/// The task exists and starts this very exe. After the exe is moved or a new
/// version lands elsewhere, the old task would silently start the old copy.
pub fn task_matches_exe() -> bool {
    let Some(out) = run("schtasks.exe", &["/Query", "/TN", TASK_NAME, "/XML"]) else {
        return false;
    };
    out.status.success() && task_xml_runs(&String::from_utf8_lossy(&out.stdout), &exe_path())
}

fn task_xml_runs(xml: &str, exe: &str) -> bool {
    let want = format!("<command>{}</command>", exe.replace('&', "&amp;")).to_lowercase();
    xml.to_lowercase().contains(&want)
}

/// Create the "run with highest privileges" task so later launches skip UAC.
/// The task has no trigger; the unelevated exe starts it on demand.
pub fn install_task() -> bool {
    let exe = exe_path().replace('\'', "''");
    let script = format!(
        "$a = New-ScheduledTaskAction -Execute '{exe}' -Argument '--from-task'; \
         $p = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Highest; \
         $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances Parallel; \
         Register-ScheduledTask -TaskName '{TASK_NAME}' -Action $a -Principal $p -Settings $s -Description 'Starts Rustle elevated without a UAC prompt.' -Force | Out-Null;          Unregister-ScheduledTask -TaskName '{LEGACY_TASK_NAME}' -Confirm:$false -ErrorAction SilentlyContinue"
    );
    powershell(&script).is_some_and(|o| o.status.success())
}

/// Starts the watcher at sign-in, elevated, so Rustle runs with zero setup.
pub const WATCH_TASK_NAME: &str = "Rustle Watch";

pub fn autostart_matches_exe() -> bool {
    let Some(out) = run("schtasks.exe", &["/Query", "/TN", WATCH_TASK_NAME, "/XML"]) else {
        return false;
    };
    out.status.success() && task_xml_runs(&String::from_utf8_lossy(&out.stdout), &exe_path())
}

pub fn install_autostart() -> bool {
    let exe = exe_path().replace('\'', "''");
    let script = format!(
        "$a = New-ScheduledTaskAction -Execute '{exe}' -Argument '--watch';         $t = New-ScheduledTaskTrigger -AtLogOn -User ([Security.Principal.WindowsIdentity]::GetCurrent().Name);          $t.Delay = 'PT20S';          $p = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Highest;          $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew;          Register-ScheduledTask -TaskName '{WATCH_TASK_NAME}' -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Starts the Rustle watcher when you sign in.' -Force | Out-Null"
    );
    powershell(&script).is_some_and(|o| o.status.success())
}

pub fn remove_autostart() -> bool {
    run_ok("schtasks.exe", &["/Delete", "/TN", WATCH_TASK_NAME, "/F"])
}

pub fn remove_task() -> bool {
    run_ok("schtasks.exe", &["/Delete", "/TN", TASK_NAME, "/F"])
}

/// The task the app registered under its old name, if a machine still has it.
pub fn remove_legacy_task() -> bool {
    run_ok("schtasks.exe", &["/Delete", "/TN", LEGACY_TASK_NAME, "/F"])
}

pub fn run_task() -> bool {
    run_ok("schtasks.exe", &["/Run", "/TN", TASK_NAME])
}

/// Start a program as the signed-in user rather than as admin, by asking Explorer to open it.
pub fn launch_unelevated(path: &str) {
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

/// Today's local date as YYYY-MM-DD.
pub fn local_date() -> String {
    let mut t = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// Windows' "Animation effects" switch (Settings > Accessibility > Visual effects).
pub fn animations_enabled() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: BOOL = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut on as *mut BOOL).cast(),
            0,
        )
    };
    ok == 0 || on != 0
}

pub fn is_sunday() -> bool {
    let mut t = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut t) };
    t.wDayOfWeek == 0
}

/// (idle, total) CPU time since boot in 100 ns units; diff two samples for system CPU %.
pub fn cpu_times_total() -> (u64, u64) {
    let (mut i, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(&mut i, &mut k, &mut u) };
    // kernel time already includes idle time
    (i.as_u64(), k.as_u64() + u.as_u64())
}

/// Nominal CPU clock, to turn cycle counts into milliseconds.
pub fn cpu_mhz() -> f64 {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        .and_then(|k| k.get_value::<u32, _>("~MHz"))
        .map(f64::from)
        .unwrap_or(3000.0)
        .max(500.0)
}

// ---- services ----

pub fn service_running(name: &str) -> bool {
    run("sc.exe", &["query", name])
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("RUNNING"))
        .unwrap_or(false)
}

/// Each installed service with the services it depends on (`DependOnService`; load-order
/// groups, written "+Group", are left out). Read from the registry, no admin needed.
pub fn service_dependencies() -> Vec<(String, Vec<String>)> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(services) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ)
    else {
        return Vec::new();
    };
    services
        .enum_keys()
        .filter_map(Result::ok)
        .filter_map(|name| {
            let deps: Vec<String> = services
                .open_subkey_with_flags(&name, KEY_READ)
                .ok()?
                .get_value("DependOnService")
                .ok()?;
            let deps: Vec<String> = deps.into_iter().filter(|d| !d.starts_with('+')).collect();
            (!deps.is_empty()).then_some((name, deps))
        })
        .collect()
}

/// Stop and wait (net.exe waits for the service; sc.exe does not). `/y` also stops the
/// services that depend on it: find them first with `engine::games::dependents_of`.
pub fn stop_service(name: &str) -> bool {
    run_ok("net.exe", &["stop", name, "/y"])
}

pub fn start_service(name: &str) -> bool {
    run_ok("net.exe", &["start", name]) || service_running(name)
}

// ---- local AI ----

/// Models Ollama holds in memory now. Through its own CLI, so Rustle keeps no network code;
/// empty when Ollama is not installed or its server is not running.
pub fn ollama_loaded() -> Vec<crate::engine::games::LoadedModel> {
    match run("ollama", &["ps"]) {
        Some(o) if o.status.success() => {
            crate::engine::games::parse_ollama_ps(&String::from_utf8_lossy(&o.stdout))
        }
        _ => Vec::new(),
    }
}

/// Unload a model from VRAM and RAM (measured: 70 ms for 1.7 GB). Ollama loads it again by
/// itself on the next request.
pub fn ollama_stop(model: &str) -> bool {
    run_ok("ollama", &["stop", model])
}

// ---- power ----

pub fn active_power_plan() -> Option<String> {
    let o = run("powercfg.exe", &["/getactivescheme"])?;
    parse_scheme_guid(&String::from_utf8_lossy(&o.stdout))
}

pub fn parse_scheme_guid(text: &str) -> Option<String> {
    let start = text.find("GUID:")? + 5;
    let guid: String = text[start..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
        .collect();
    (guid.len() == 36).then_some(guid)
}

pub fn set_power_plan(guid: &str) -> bool {
    if run_ok("powercfg.exe", &["/setactive", guid]) {
        return true;
    }
    // Some laptops hide High performance; restoring it from the template makes it usable.
    if guid == HIGH_PERFORMANCE
        && let Some(o) = run("powercfg.exe", &["-duplicatescheme", HIGH_PERFORMANCE])
        && let Some(new) = parse_scheme_guid(&String::from_utf8_lossy(&o.stdout))
    {
        return run_ok("powercfg.exe", &["/setactive", &new]);
    }
    false
}

/// Rustle's own game plan: High performance with every core kept awake (no core parking) and
/// the CPU never clocked down, the way game boosters do it. Fixed GUID so it is made once.
pub const GAME_PLAN: &str = "7a3f1c52-5e1d-4b7e-9c2a-52757374a1e0";

/// Windows' built-in Balanced plan: every PC has it, so a restore always has somewhere to land.
pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

/// The plan to write down before game mode switches it. If Rustle's own plan is the active one
/// (a crash left it on and the record was lost), "restoring" it would keep the PC on it for
/// good (every core awake, the CPU never slowed): Balanced takes its place.
pub fn plan_to_remember(active: Option<String>) -> Option<String> {
    active.map(|g| {
        if g.eq_ignore_ascii_case(GAME_PLAN) {
            BALANCED.to_string()
        } else {
            g
        }
    })
}

/// Put the user's plan back; if Windows refuses it (the plan was deleted meanwhile), fall back
/// to Balanced rather than leave Rustle's game plan active. A record written before
/// `plan_to_remember` existed may name the game plan itself: that goes to Balanced too.
pub fn restore_power_plan(guid: &str) -> bool {
    let guid = plan_to_remember(Some(guid.to_string())).unwrap_or_default();
    set_power_plan(&guid) || (!guid.eq_ignore_ascii_case(BALANCED) && set_power_plan(BALANCED))
}

/// Make sure the game plan exists and is set up; false when powercfg refuses.
pub fn ensure_game_plan() -> bool {
    let exists = run_ok("powercfg.exe", &["/query", GAME_PLAN, "SUB_PROCESSOR"]);
    if !exists
        && !run_ok(
            "powercfg.exe",
            &["-duplicatescheme", HIGH_PERFORMANCE, GAME_PLAN],
        )
    {
        return false;
    }
    let _ = run_ok("powercfg.exe", &["/changename", GAME_PLAN, "Rustle Game"]);
    for (setting, value) in [("CPMINCORES", "100"), ("PROCTHROTTLEMIN", "100")] {
        let _ = run_ok(
            "powercfg.exe",
            &[
                "/setacvalueindex",
                GAME_PLAN,
                "SUB_PROCESSOR",
                setting,
                value,
            ],
        );
    }
    true
}

/// Plugged in (or a desktop without a battery).
pub fn on_ac_power() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
        return true;
    }
    s.ac_line_status != 0
}

const SPI_GETSTICKYKEYS: u32 = 0x003A;
const SPI_SETSTICKYKEYS: u32 = 0x003B;
/// "Press Shift five times to turn on Sticky Keys".
const SKF_HOTKEYACTIVE: u32 = 0x4;

pub fn sticky_keys_flags() -> Option<u32> {
    let mut sk = STICKYKEYS {
        cb_size: std::mem::size_of::<STICKYKEYS>() as u32,
        flags: 0,
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cb_size,
            (&mut sk as *mut STICKYKEYS).cast(),
            0,
        )
    };
    (ok != 0).then_some(sk.flags)
}

pub fn set_sticky_keys_flags(flags: u32) -> bool {
    let mut sk = STICKYKEYS {
        cb_size: std::mem::size_of::<STICKYKEYS>() as u32,
        flags,
    };
    unsafe {
        SystemParametersInfoW(
            SPI_SETSTICKYKEYS,
            sk.cb_size,
            (&mut sk as *mut STICKYKEYS).cast(),
            0,
        ) != 0
    }
}

/// Flags with the Shift-five-times shortcut off (None when it is already off).
pub fn sticky_without_shortcut(flags: u32) -> Option<u32> {
    (flags & SKF_HOTKEYACTIVE != 0).then_some(flags & !SKF_HOTKEYACTIVE)
}

/// Keep the PC and display awake for as long as the calling thread lives.
pub fn block_sleep(on: bool) {
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) };
}

pub fn message_box(text: &str, title: &str, flags: u32) -> i32 {
    unsafe {
        MessageBoxW(
            0,
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            flags | MB_TOPMOST | MB_SETFOREGROUND,
        )
    }
}

/// Whether a top-level window with exactly this title exists.
/// Rustle's own window: titled like it and run by a Rustle exe, so an Explorer folder that
/// happens to be called "Rustle" is never taken for it. 0 when none is open.
pub fn rustle_window() -> HWND {
    let title = wide(crate::ui::WINDOW_TITLE);
    let mut hwnd = 0;
    loop {
        hwnd = unsafe { FindWindowExW(0, hwnd, std::ptr::null(), title.as_ptr()) };
        if hwnd == 0 {
            return 0;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let exe = super::process::image_path(pid).unwrap_or_default();
        let name = exe
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.starts_with("rustle") && name.ends_with(".exe") {
            return hwnd;
        }
    }
}

/// Close Rustle's window and wait (up to 10 s) for it to go. False if none was open.
pub fn close_rustle_window() -> bool {
    let hwnd = rustle_window();
    if hwnd == 0 {
        return false;
    }
    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(10) && rustle_window() != 0 {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    true
}

pub fn window_open(title: &str) -> bool {
    unsafe { FindWindowW(std::ptr::null(), wide(title).as_ptr()) != 0 }
}

/// Dark, navy title bar for a top-level window (Windows 11; older builds ignore it).
pub fn style_title_bar(title: &str, rgb: (u8, u8, u8), text: (u8, u8, u8)) -> bool {
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide(title).as_ptr());
        if hwnd == 0 {
            return false;
        }
        let dark: u32 = 1;
        let colorref =
            |(r, g, b): (u8, u8, u8)| u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16);
        let caption = colorref(rgb);
        let fg = colorref(text);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const u32).cast(),
            4,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&caption as *const u32).cast(),
            4,
        );
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, (&fg as *const u32).cast(), 4);
        true
    }
}

/// Fixed drives: (letter like "C:", free bytes, total bytes).
pub fn fixed_drives() -> Vec<(String, u64, u64)> {
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let root = format!("{}:\\", (b'A' + i) as char);
            let w = wide(&root);
            if unsafe { GetDriveTypeW(w.as_ptr()) } != DRIVE_FIXED {
                return None;
            }
            let (mut free, mut total, mut tfree) = (0u64, 0u64, 0u64);
            let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut tfree) };
            (ok != 0 && total > 0).then(|| (root[..2].to_string(), tfree, total))
        })
        .collect()
}

/// A System Restore point before a batch of tweaks. Windows allows one per 24 h by default and
/// refuses when System Restore is off; both are reported as false, never as an error.
pub fn restore_point(description: &str) -> bool {
    let safe: String = description
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
        .collect();
    powershell(&format!(
        "Checkpoint-Computer -Description '{safe}' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop"
    ))
    .is_some_and(|o| o.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_shortcut_is_switched_off_only_when_on() {
        assert_eq!(sticky_without_shortcut(0x1A | 0x4), Some(0x1A));
        assert_eq!(sticky_without_shortcut(0x1A), None);
    }

    /// Manual, needs Ollama with a model loaded (`ollama run qwen3:1.7b "ok"`):
    /// `cargo test ollama_unloads_what_it_lists -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ollama_unloads_what_it_lists() {
        let models = ollama_loaded();
        println!("loaded: {models:?}");
        assert!(!models.is_empty(), "load a model first");
        for m in &models {
            assert!(ollama_stop(&m.name), "could not unload {}", m.name);
        }
        assert!(ollama_loaded().is_empty(), "everything unloaded");
    }

    #[test]
    fn reads_service_dependencies_from_the_registry() {
        let deps = service_dependencies();
        // nearly every Windows service needs the RPC service
        let rpc = crate::engine::games::dependents_of("RpcSs", &deps);
        assert!(
            rpc.len() > 10,
            "only {} services depend on RpcSs",
            rpc.len()
        );
        assert!(
            deps.iter()
                .all(|(_, d)| d.iter().all(|x| !x.starts_with('+'))),
            "load-order groups are left out"
        );
    }

    /// Manual: open a window first (`RUSTLE_NO_ELEVATE=1 target\release\Rustle.exe`), then
    /// `cargo test closes_the_rustle_window -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn closes_the_rustle_window() {
        assert_ne!(rustle_window(), 0, "open a Rustle window first");
        assert!(close_rustle_window());
        assert_eq!(rustle_window(), 0, "gone");
    }

    #[test]
    fn rustles_own_plan_is_never_the_one_to_go_back_to() {
        let remembered = |g: &str| plan_to_remember(Some(g.to_string()));
        assert_eq!(remembered(GAME_PLAN).as_deref(), Some(BALANCED));
        assert_eq!(
            remembered(&GAME_PLAN.to_uppercase()).as_deref(),
            Some(BALANCED)
        );
        assert_eq!(
            remembered(HIGH_PERFORMANCE).as_deref(),
            Some(HIGH_PERFORMANCE),
            "the user's own plan stays"
        );
        assert_eq!(plan_to_remember(None), None);
    }

    #[test]
    fn parses_powercfg_output() {
        let s = "Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\r\n";
        assert_eq!(parse_scheme_guid(s).as_deref(), Some(HIGH_PERFORMANCE));
        assert_eq!(parse_scheme_guid("nothing here"), None);
    }

    #[test]
    fn matches_task_to_exe() {
        let xml = "<Exec>\r\n  <Command>C:\\Tools\\R&amp;D\\Rustle.exe</Command>\r\n</Exec>";
        assert!(task_xml_runs(xml, r"c:\tools\r&d\Rustle.exe"));
        assert!(!task_xml_runs(xml, r"C:\Old\Rustle.exe"));
        // a longer path that merely starts the same way must not match
        assert!(!task_xml_runs(xml, r"C:\Tools\R&D\Rustle"));
    }
}
