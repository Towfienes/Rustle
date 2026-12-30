// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Hand-written Win32 bindings. Rustle needs about forty functions; declaring them
//! here keeps the binary small and the watcher process at a few megabytes.
#![allow(
    non_snake_case,
    non_camel_case_types,
    clippy::upper_case_acronyms,
    dead_code
)]

use std::ffi::c_void;

pub type HANDLE = isize;
pub type HWND = isize;
pub type HMENU = isize;
pub type HICON = isize;
pub type HINSTANCE = isize;
pub type BOOL = i32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type WNDPROC = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub const INVALID_HANDLE_VALUE: HANDLE = -1;

// Process access rights
pub const PROCESS_TERMINATE: u32 = 0x0001;
pub const PROCESS_SET_QUOTA: u32 = 0x0100;
pub const PROCESS_SET_INFORMATION: u32 = 0x0200;
pub const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

// Priority classes
pub const IDLE_PRIORITY_CLASS: u32 = 0x40;
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
pub const NORMAL_PRIORITY_CLASS: u32 = 0x20;
pub const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x8000;
pub const HIGH_PRIORITY_CLASS: u32 = 0x80;

// SetProcessInformation classes
pub const PROCESS_MEMORY_PRIORITY: i32 = 0;
pub const PROCESS_POWER_THROTTLING: i32 = 4;
pub const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
pub const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;
pub const MEMORY_PRIORITY_LOW: u32 = 2;
pub const MEMORY_PRIORITY_NORMAL: u32 = 5;

pub const TH32CS_SNAPPROCESS: u32 = 0x2;

pub const ES_CONTINUOUS: u32 = 0x8000_0000;
pub const ES_SYSTEM_REQUIRED: u32 = 0x1;
pub const ES_DISPLAY_REQUIRED: u32 = 0x2;

pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 258;
pub const QS_ALLINPUT: u32 = 0x04FF;
pub const PM_REMOVE: u32 = 1;
pub const EVENT_MODIFY_STATE: u32 = 0x0002;

// Window messages
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_USER: u32 = 0x0400;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

// Shell_NotifyIcon
pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETVERSION: u32 = 4;
pub const NIF_MESSAGE: u32 = 0x1;
pub const NIF_ICON: u32 = 0x2;
pub const NIF_TIP: u32 = 0x4;
pub const NIF_INFO: u32 = 0x10;
pub const NIF_SHOWTIP: u32 = 0x80;
pub const NIIF_INFO: u32 = 0x1;
pub const NIIF_NOSOUND: u32 = 0x10;
pub const NOTIFYICON_VERSION_4: u32 = 4;

// Menus
pub const MF_STRING: u32 = 0x0;
pub const MF_SEPARATOR: u32 = 0x800;
pub const MF_CHECKED: u32 = 0x8;
pub const MF_GRAYED: u32 = 0x1;
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const TPM_RETURNCMD: u32 = 0x100;
pub const TPM_NONOTIFY: u32 = 0x80;

// MessageBox
pub const MB_YESNO: u32 = 0x4;
pub const MB_ICONQUESTION: u32 = 0x20;
pub const MB_ICONWARNING: u32 = 0x30;
pub const MB_TOPMOST: u32 = 0x40000;
pub const MB_SETFOREGROUND: u32 = 0x10000;
pub const IDYES: i32 = 6;

pub const SW_SHOWNORMAL: i32 = 1;
pub const SW_RESTORE: i32 = 9;
pub const SW_HIDE: i32 = 0;

pub const TOKEN_QUERY: u32 = 0x0008;
pub const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;
pub const SE_PRIVILEGE_ENABLED: u32 = 0x2;
pub const TOKEN_ELEVATION_CLASS: i32 = 20;

pub const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
pub const MEMORY_FLUSH_MODIFIED_LIST: i32 = 3;
pub const QUOTA_LIMITS_HARDWS_MIN_DISABLE: u32 = 0x2;
pub const QUOTA_LIMITS_HARDWS_MAX_ENABLE: u32 = 0x4;
pub const QUOTA_LIMITS_HARDWS_MAX_DISABLE: u32 = 0x8;
pub const MEMORY_PURGE_STANDBY_LIST: i32 = 4;
pub const PROCESS_COMMAND_LINE_INFORMATION: i32 = 60;
pub const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FILETIME {
    pub low: u32,
    pub high: u32,
}

impl FILETIME {
    pub fn as_u64(self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

#[repr(C)]
pub struct PROCESSENTRY32W {
    pub dwSize: u32,
    pub cntUsage: u32,
    pub th32ProcessID: u32,
    pub th32DefaultHeapID: usize,
    pub th32ModuleID: u32,
    pub cntThreads: u32,
    pub th32ParentProcessID: u32,
    pub pcPriClassBase: i32,
    pub dwFlags: u32,
    pub szExeFile: [u16; 260],
}

#[repr(C)]
#[derive(Default)]
pub struct MEMORYSTATUSEX {
    pub dwLength: u32,
    pub dwMemoryLoad: u32,
    pub ullTotalPhys: u64,
    pub ullAvailPhys: u64,
    pub ullTotalPageFile: u64,
    pub ullAvailPageFile: u64,
    pub ullTotalVirtual: u64,
    pub ullAvailVirtual: u64,
    pub ullAvailExtendedVirtual: u64,
}

#[repr(C)]
pub struct PROCESS_POWER_THROTTLING_STATE {
    pub Version: u32,
    pub ControlMask: u32,
    pub StateMask: u32,
}

#[repr(C)]
pub struct LUID {
    pub LowPart: u32,
    pub HighPart: i32,
}

#[repr(C)]
pub struct TOKEN_PRIVILEGES1 {
    pub PrivilegeCount: u32,
    pub Luid: LUID,
    pub Attributes: u32,
}

#[repr(C)]
pub struct UNICODE_STRING {
    pub Length: u16,
    pub MaximumLength: u16,
    pub Buffer: *const u16,
}

#[repr(C)]
#[derive(Default)]
pub struct PROCESS_MEMORY_COUNTERS {
    pub cb: u32,
    pub PageFaultCount: u32,
    pub PeakWorkingSetSize: usize,
    pub WorkingSetSize: usize,
    pub QuotaPeakPagedPoolUsage: usize,
    pub QuotaPagedPoolUsage: usize,
    pub QuotaPeakNonPagedPoolUsage: usize,
    pub QuotaNonPagedPoolUsage: usize,
    pub PagefileUsage: usize,
    pub PeakPagefileUsage: usize,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct LASTINPUTINFO {
    pub size: u32,
    pub time: u32,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: u32,
    pub pt: POINT,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: Option<WNDPROC>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HANDLE,
    pub hbrBackground: HANDLE,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct GUID {
    pub data: [u8; 16],
}

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: u32,
    pub hWnd: HWND,
    pub uID: u32,
    pub uFlags: u32,
    pub uCallbackMessage: u32,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: u32,
    pub dwStateMask: u32,
    pub szInfo: [u16; 256],
    pub uVersion: u32,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: u32,
    pub guidItem: GUID,
    pub hBalloonIcon: HICON,
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Default)]
pub struct MONITORINFO {
    pub cbSize: u32,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

#[repr(C)]
pub struct WIN32_FIND_DATAW {
    pub attributes: u32,
    pub created: FILETIME,
    pub accessed: FILETIME,
    pub written: FILETIME,
    pub size_high: u32,
    pub size_low: u32,
    pub reserved0: u32,
    pub reserved1: u32,
    pub name: [u16; 260],
    pub alt_name: [u16; 14],
    pub file_type: u32,
    pub creator_type: u32,
    pub finder_flags: u16,
}

pub const FIND_EX_INFO_BASIC: i32 = 1;
pub const FIND_EX_SEARCH_NAME_MATCH: i32 = 0;
pub const FIND_FIRST_EX_LARGE_FETCH: u32 = 2;

#[repr(C)]
pub struct FILE_ID_DESCRIPTOR {
    pub size: u32,
    /// 0: a 64-bit file id.
    pub kind: u32,
    pub id: u64,
    pub rest: u64,
}

pub const FILE_SHARE_DELETE: u32 = 4;
/// Needed to open a folder rather than a file.
pub const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// `STARTUPINFOW.flags`: never show the "app starting" pointer for this launch.
pub const STARTF_FORCEOFFFEEDBACK: u32 = 0x80;

#[repr(C)]
pub struct STARTUPINFOW {
    pub cb: u32,
    pub reserved: *mut u16,
    pub desktop: *mut u16,
    pub title: *mut u16,
    pub x: u32,
    pub y: u32,
    pub x_size: u32,
    pub y_size: u32,
    pub x_chars: u32,
    pub y_chars: u32,
    pub fill: u32,
    pub flags: u32,
    pub show: u16,
    pub cb_reserved2: u16,
    pub reserved2: *mut u8,
    pub std_input: HANDLE,
    pub std_output: HANDLE,
    pub std_error: HANDLE,
}

#[repr(C)]
pub struct PROCESS_INFORMATION {
    pub process: HANDLE,
    pub thread: HANDLE,
    pub pid: u32,
    pub tid: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    pub fn CloseHandle(h: HANDLE) -> BOOL;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetLastError() -> u32;
    pub fn GetProcessTimes(
        h: HANDLE,
        c: *mut FILETIME,
        e: *mut FILETIME,
        k: *mut FILETIME,
        u: *mut FILETIME,
    ) -> BOOL;
    pub fn GetPriorityClass(h: HANDLE) -> u32;
    pub fn SetPriorityClass(h: HANDLE, class: u32) -> BOOL;
    pub fn SetProcessInformation(h: HANDLE, class: i32, info: *const c_void, size: u32) -> BOOL;
    pub fn TerminateProcess(h: HANDLE, code: u32) -> BOOL;
    pub fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        process_attrs: *const c_void,
        thread_attrs: *const c_void,
        inherit: BOOL,
        flags: u32,
        env: *const c_void,
        dir: *const u16,
        startup: *const STARTUPINFOW,
        info: *mut PROCESS_INFORMATION,
    ) -> BOOL;
    pub fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    pub fn GetExitCodeProcess(h: HANDLE, code: *mut u32) -> BOOL;
    pub fn QueryFullProcessImageNameW(h: HANDLE, flags: u32, buf: *mut u16, size: *mut u32)
    -> BOOL;
    pub fn K32EmptyWorkingSet(h: HANDLE) -> BOOL;
    pub fn SetProcessWorkingSetSizeEx(h: HANDLE, min: usize, max: usize, flags: u32) -> BOOL;
    pub fn GetProcessWorkingSetSizeEx(
        h: HANDLE,
        min: *mut usize,
        max: *mut usize,
        flags: *mut u32,
    ) -> BOOL;
    pub fn QueryProcessCycleTime(h: HANDLE, cycles: *mut u64) -> BOOL;
    pub fn K32GetProcessMemoryInfo(
        h: HANDLE,
        counters: *mut PROCESS_MEMORY_COUNTERS,
        cb: u32,
    ) -> BOOL;
    pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
    pub fn Process32FirstW(snap: HANDLE, entry: *mut PROCESSENTRY32W) -> BOOL;
    pub fn Process32NextW(snap: HANDLE, entry: *mut PROCESSENTRY32W) -> BOOL;
    pub fn GlobalMemoryStatusEx(status: *mut MEMORYSTATUSEX) -> BOOL;
    pub fn GetLogicalDrives() -> u32;
    pub fn SetThreadErrorMode(mode: u32, old: *mut u32) -> BOOL;
    pub fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_len: u32,
        serial: *mut u32,
        max_name: *mut u32,
        flags: *mut u32,
        fs: *mut u16,
        fs_len: u32,
    ) -> BOOL;
    pub fn DeviceIoControl(
        h: HANDLE,
        code: u32,
        input: *const c_void,
        in_len: u32,
        output: *mut c_void,
        out_len: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> BOOL;
    pub fn OpenFileById(
        volume: HANDLE,
        id: *const FILE_ID_DESCRIPTOR,
        access: u32,
        share: u32,
        security: *const c_void,
        flags: u32,
    ) -> HANDLE;
    pub fn GetFinalPathNameByHandleW(h: HANDLE, path: *mut u16, len: u32, flags: u32) -> u32;
    pub fn GetDriveTypeW(root: *const u16) -> u32;
    pub fn GetDiskFreeSpaceExW(
        root: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> BOOL;
    pub fn K32GetPerformanceInfo(info: *mut PERFORMANCE_INFORMATION, size: u32) -> BOOL;
    pub fn CreateMutexW(attrs: *const c_void, owner: BOOL, name: *const u16) -> HANDLE;
    pub fn CreateEventW(
        attrs: *const c_void,
        manual: BOOL,
        initial: BOOL,
        name: *const u16,
    ) -> HANDLE;
    pub fn OpenEventW(access: u32, inherit: BOOL, name: *const u16) -> HANDLE;
    pub fn SetEvent(h: HANDLE) -> BOOL;
    pub fn ResetEvent(h: HANDLE) -> BOOL;
    pub fn SetThreadExecutionState(flags: u32) -> u32;
    pub fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    pub fn GetLocalTime(t: *mut SYSTEMTIME);
    pub fn FindFirstFileExW(
        name: *const u16,
        level: i32,
        data: *mut WIN32_FIND_DATAW,
        search: i32,
        filter: *mut c_void,
        flags: u32,
    ) -> HANDLE;
    pub fn FindNextFileW(h: HANDLE, data: *mut WIN32_FIND_DATAW) -> BOOL;
    pub fn FindClose(h: HANDLE) -> BOOL;
    pub fn GetSystemTimes(idle: *mut FILETIME, kernel: *mut FILETIME, user: *mut FILETIME) -> BOOL;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn OpenProcessToken(h: HANDLE, access: u32, token: *mut HANDLE) -> BOOL;
    pub fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut LUID) -> BOOL;
    pub fn AdjustTokenPrivileges(
        token: HANDLE,
        disable_all: BOOL,
        new: *const TOKEN_PRIVILEGES1,
        len: u32,
        prev: *mut c_void,
        ret: *mut u32,
    ) -> BOOL;
    pub fn GetTokenInformation(
        token: HANDLE,
        class: i32,
        info: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> BOOL;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn NtSetSystemInformation(class: i32, info: *mut c_void, len: u32) -> i32;
    pub fn NtQueryInformationProcess(
        h: HANDLE,
        class: i32,
        info: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> i32;
    pub fn NtSuspendProcess(h: HANDLE) -> i32;
    pub fn NtResumeProcess(h: HANDLE) -> i32;
}

pub const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

#[link(name = "user32")]
unsafe extern "system" {
    pub fn AllowSetForegroundWindow(pid: u32) -> BOOL;
    pub fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HMENU,
        inst: HINSTANCE,
        param: *const c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    pub fn DestroyWindow(hwnd: HWND) -> BOOL;
    pub fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32, remove: u32) -> BOOL;
    pub fn TranslateMessage(msg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    pub fn PostMessageW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> BOOL;
    pub fn MsgWaitForMultipleObjects(
        count: u32,
        handles: *const HANDLE,
        wait_all: BOOL,
        ms: u32,
        mask: u32,
    ) -> u32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(menu: HMENU, flags: u32, id: usize, text: *const u16) -> BOOL;
    pub fn TrackPopupMenu(
        menu: HMENU,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: HWND,
        rect: *const c_void,
    ) -> i32;
    pub fn DestroyMenu(menu: HMENU) -> BOOL;
    pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    pub fn GetLastInputInfo(info: *mut LASTINPUTINFO) -> BOOL;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
    pub fn EnumWindows(cb: unsafe extern "system" fn(HWND, LPARAM) -> BOOL, l: LPARAM) -> BOOL;
    pub fn IsWindowVisible(hwnd: HWND) -> BOOL;
    pub fn GetWindowTextLengthW(hwnd: HWND) -> i32;
    pub fn GetCursorPos(p: *mut POINT) -> BOOL;
    pub fn CreateIcon(
        inst: HINSTANCE,
        w: i32,
        h: i32,
        planes: u8,
        bpp: u8,
        and: *const u8,
        xor: *const u8,
    ) -> HICON;
    pub fn DestroyIcon(icon: HICON) -> BOOL;
    pub fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn FindWindowW(class: *const u16, title: *const u16) -> HWND;
    pub fn FindWindowExW(parent: HWND, after: HWND, class: *const u16, title: *const u16) -> HWND;
    pub fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn SystemParametersInfoW(
        action: u32,
        param: u32,
        out: *mut core::ffi::c_void,
        win_ini: u32,
    ) -> BOOL;
    pub fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    pub fn GetWindowLongW(hwnd: HWND, index: i32) -> i32;
    pub fn MonitorFromWindow(hwnd: HWND, flags: u32) -> isize;
    pub fn GetMonitorInfoW(monitor: isize, info: *mut MONITORINFO) -> BOOL;
    pub fn GetShellWindow() -> HWND;
    pub fn GetDesktopWindow() -> HWND;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
}

pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
pub const DWMWA_CAPTION_COLOR: u32 = 35;
pub const DWMWA_TEXT_COLOR: u32 = 36;

#[repr(C)]
pub struct SHFILEOPSTRUCTW {
    pub hwnd: HWND,
    pub func: u32,
    /// Paths, each NUL-terminated, the list ended by one more NUL.
    pub from: *const u16,
    pub to: *const u16,
    pub flags: u16,
    pub aborted: BOOL,
    pub name_mappings: *mut c_void,
    pub progress_title: *const u16,
}

#[repr(C)]
pub struct SHQUERYRBINFO {
    pub size: u32,
    pub bytes: i64,
    pub items: i64,
}

pub const FO_DELETE: u32 = 3;
pub const FOF_SILENT: u16 = 0x4;
pub const FOF_NOCONFIRMATION: u16 = 0x10;
pub const FOF_ALLOWUNDO: u16 = 0x40;
pub const FOF_NOERRORUI: u16 = 0x400;
/// Ask before deleting for good what the Recycle Bin will not take, even with NOCONFIRMATION.
pub const FOF_WANTNUKEWARNING: u16 = 0x4000;
pub const SHERB_NOCONFIRMATION: u32 = 1;
pub const SHERB_NOPROGRESSUI: u32 = 2;
pub const SHERB_NOSOUND: u32 = 4;

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn SHFileOperationW(op: *mut SHFILEOPSTRUCTW) -> i32;
    pub fn SHQueryRecycleBinW(root: *const u16, info: *mut SHQUERYRBINFO) -> i32;
    pub fn SHEmptyRecycleBinW(hwnd: HWND, root: *const u16, flags: u32) -> i32;
    pub fn Shell_NotifyIconW(msg: u32, data: *const NOTIFYICONDATAW) -> BOOL;
    pub fn ShellExecuteW(
        hwnd: HWND,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> HINSTANCE;
}

/// NUL-terminated UTF-16 for Win32 string parameters.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copy `s` into a fixed UTF-16 buffer, truncating and NUL-terminating.
pub fn fill_wide(buf: &mut [u16], s: &str) {
    let max = buf.len() - 1;
    let mut n = 0;
    for ch in s.encode_utf16().take(max) {
        buf[n] = ch;
        n += 1;
    }
    buf[n] = 0;
}

/// Owned process/event handle, closed on drop.
pub struct Handle(pub HANDLE);

impl Handle {
    pub fn is_valid(&self) -> bool {
        self.0 != 0 && self.0 != INVALID_HANDLE_VALUE
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.is_valid() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

// ---- pdh (performance counters: GPU engine utilization) ----
pub const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
pub const PDH_FMT_NOCAP100: u32 = 0x0000_8000;
pub const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[repr(C)]
pub struct PdhFmtItem {
    pub name: *const u16,
    pub status: u32,
    pub value: f64,
}

#[link(name = "pdh")]
unsafe extern "system" {
    pub fn PdhOpenQueryW(source: *const u16, user: usize, query: *mut isize) -> u32;
    pub fn PdhAddEnglishCounterW(
        query: isize,
        path: *const u16,
        user: usize,
        counter: *mut isize,
    ) -> u32;
    pub fn PdhCollectQueryData(query: isize) -> u32;
    pub fn PdhGetFormattedCounterArrayW(
        counter: isize,
        format: u32,
        size: *mut u32,
        count: *mut u32,
        items: *mut u8,
    ) -> u32;
    pub fn PdhCloseQuery(query: isize) -> u32;
}

#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case)]
pub struct PERFORMANCE_INFORMATION {
    pub cb: u32,
    pub CommitTotal: usize,
    pub CommitLimit: usize,
    pub CommitPeak: usize,
    pub PhysicalTotal: usize,
    pub PhysicalAvailable: usize,
    pub SystemCache: usize,
    pub KernelTotal: usize,
    pub KernelPaged: usize,
    pub KernelNonpaged: usize,
    pub PageSize: usize,
    pub HandleCount: u32,
    pub ProcessCount: u32,
    pub ThreadCount: u32,
}

pub const GWL_STYLE: i32 = -16;
pub const WS_CAPTION: u32 = 0x00C0_0000;

// ---- app icons ----
#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: u32,
    pub yHotspot: u32,
    pub hbmMask: isize,
    pub hbmColor: isize,
}

#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case)]
pub struct BITMAPINFOHEADER {
    pub biSize: u32,
    pub biWidth: i32,
    pub biHeight: i32,
    pub biPlanes: u16,
    pub biBitCount: u16,
    pub biCompression: u32,
    pub biSizeImage: u32,
    pub biXPelsPerMeter: i32,
    pub biYPelsPerMeter: i32,
    pub biClrUsed: u32,
    pub biClrImportant: u32,
}

#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [u32; 3],
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn PrivateExtractIconsW(
        file: *const u16,
        index: i32,
        cx: i32,
        cy: i32,
        icons: *mut HICON,
        ids: *mut u32,
        count: u32,
        flags: u32,
    ) -> u32;
    pub fn GetIconInfo(icon: HICON, info: *mut ICONINFO) -> BOOL;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(hdc: isize) -> isize;
    pub fn DeleteDC(hdc: isize) -> BOOL;
    pub fn DeleteObject(obj: isize) -> BOOL;
    pub fn GetDIBits(
        hdc: isize,
        bitmap: isize,
        start: u32,
        lines: u32,
        bits: *mut u8,
        info: *mut BITMAPINFO,
        usage: u32,
    ) -> i32;
}

#[repr(C)]
#[derive(Default)]
pub struct SYSTEM_POWER_STATUS {
    pub ac_line_status: u8,
    pub battery_flag: u8,
    pub battery_life_percent: u8,
    pub system_status_flag: u8,
    pub battery_life_time: u32,
    pub battery_full_life_time: u32,
}

#[repr(C)]
pub struct STICKYKEYS {
    pub cb_size: u32,
    pub flags: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetVolumePathNameW(file: *const u16, volume: *mut u16, len: u32) -> BOOL;
    pub fn GetVolumeNameForVolumeMountPointW(mount: *const u16, name: *mut u16, len: u32) -> BOOL;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetSystemPowerStatus(status: *mut SYSTEM_POWER_STATUS) -> BOOL;
}

// ---- SHA-256 (update downloads) ----

/// CNG's built-in SHA-256 algorithm handle (Windows 10 and later).
pub const BCRYPT_SHA256_ALG_HANDLE: usize = 0x41;

#[link(name = "bcrypt")]
unsafe extern "system" {
    pub fn BCryptHash(
        alg: usize,
        secret: *const u8,
        secret_len: u32,
        input: *const u8,
        input_len: u32,
        output: *mut u8,
        output_len: u32,
    ) -> i32;
}

// ---- console input (peek at what a terminal has queued, `sys::console`) ----
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 1;
pub const FILE_SHARE_WRITE: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const KEY_EVENT: u16 = 0x0001;

/// `INPUT_RECORD`: event type, 2 bytes of padding, then a 16-byte union. `data` holds the
/// union's bytes; for a key event the first 4 are `bKeyDown` (a BOOL).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct INPUT_RECORD {
    pub event_type: u16,
    _pad: u16,
    pub data: [u32; 4],
}

impl INPUT_RECORD {
    /// `Event.KeyEvent.bKeyDown`
    pub fn key_down(&self) -> bool {
        self.data[0] != 0
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn AttachConsole(pid: u32) -> BOOL;
    pub fn FreeConsole() -> BOOL;
    pub fn GetNumberOfConsoleInputEvents(h: HANDLE, count: *mut u32) -> BOOL;
    pub fn PeekConsoleInputW(h: HANDLE, buf: *mut INPUT_RECORD, len: u32, read: *mut u32) -> BOOL;
    pub fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: HANDLE,
    ) -> HANDLE;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_record_is_what_windows_expects() {
        assert_eq!(std::mem::size_of::<INPUT_RECORD>(), 20);
    }
}
