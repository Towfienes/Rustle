// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! System-wide memory: free RAM, privileges, and the standby-list purge
//! (the "freed 2 GB!" number every game booster shows).
use super::ffi::*;
use std::ffi::c_void;

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MemInfo {
    pub total_gb: f64,
    pub free_gb: f64,
    pub load_pct: u32,
}

pub fn info() -> MemInfo {
    let mut s = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut s) };
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    MemInfo {
        total_gb: s.ullTotalPhys as f64 / GB,
        free_gb: s.ullAvailPhys as f64 / GB,
        load_pct: s.dwMemoryLoad,
    }
}

/// File cache Windows keeps in RAM (standby and modified pages), in GB. It is counted as
/// available: Windows hands it to apps the moment they ask.
pub fn cache_gb() -> f64 {
    let mut p = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    if unsafe { K32GetPerformanceInfo(&mut p, p.cb) } == 0 {
        return 0.0;
    }
    (p.SystemCache as f64 * p.PageSize as f64) / (1024.0 * 1024.0 * 1024.0)
}

/// Enable a privilege the elevated token already holds but has switched off.
pub fn enable_privilege(name: &str) -> bool {
    unsafe {
        let mut token: HANDLE = 0;
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            return false;
        }
        let token = Handle(token);
        let mut tp = TOKEN_PRIVILEGES1 {
            PrivilegeCount: 1,
            Luid: LUID {
                LowPart: 0,
                HighPart: 0,
            },
            Attributes: SE_PRIVILEGE_ENABLED,
        };
        if LookupPrivilegeValueW(std::ptr::null(), wide(name).as_ptr(), &mut tp.Luid) == 0 {
            return false;
        }
        AdjustTokenPrivileges(
            token.0,
            0,
            &tp,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) != 0
            && GetLastError() == 0
    }
}

/// Privileges for trimming other processes and purging the standby list.
pub fn enable_boost_privileges() {
    enable_privilege("SeDebugPrivilege");
    enable_privilege("SeProfileSingleProcessPrivilege");
    enable_privilege("SeIncreaseQuotaPrivilege");
}

fn memory_list_command(cmd: i32) -> bool {
    let mut c = cmd;
    unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            (&mut c as *mut i32).cast::<c_void>(),
            4,
        ) == 0
    }
}

/// Write trimmed, dirty pages out so they count as free at once instead of trickling out
/// over the next seconds. Keeps the file cache. Needs admin.
pub fn flush_modified() -> bool {
    memory_list_command(MEMORY_FLUSH_MODIFIED_LIST)
}

/// Write dirty pages out, then drop the file cache (standby list). Needs admin.
pub fn purge_standby() -> bool {
    let a = memory_list_command(MEMORY_FLUSH_MODIFIED_LIST);
    let b = memory_list_command(MEMORY_PURGE_STANDBY_LIST);
    a && b
}
