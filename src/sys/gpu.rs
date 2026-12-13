// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! GPU load from the "GPU Engine" performance counters, the same source Task Manager uses.
//! Only the window opens this (pdh pulls in a few MB); the watcher never does.
use super::ffi::*;
use std::collections::HashMap;

pub struct GpuSampler {
    query: isize,
    counter: isize,
    buf: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuSample {
    /// Busiest engine, 0-100.
    pub total: f32,
    /// Per process: its busiest engine type, 0-100.
    pub by_pid: HashMap<u32, f32>,
}

impl GpuSampler {
    pub fn new() -> Option<GpuSampler> {
        unsafe {
            let mut query = 0;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counter = 0;
            let path = wide(r"\GPU Engine(*)\Utilization Percentage");
            if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            // rate counters need two collections before the first value
            PdhCollectQueryData(query);
            Some(GpuSampler {
                query,
                counter,
                buf: Vec::new(),
            })
        }
    }

    pub fn sample(&mut self) -> GpuSample {
        let mut rows = Vec::new();
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return GpuSample::default();
            }
            let fmt = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
            let (mut size, mut count) = (0u32, 0u32);
            let r = PdhGetFormattedCounterArrayW(
                self.counter,
                fmt,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            );
            if r != PDH_MORE_DATA || size == 0 {
                return GpuSample::default();
            }
            self.buf.resize(size as usize, 0);
            if PdhGetFormattedCounterArrayW(
                self.counter,
                fmt,
                &mut size,
                &mut count,
                self.buf.as_mut_ptr(),
            ) != 0
            {
                return GpuSample::default();
            }
            let items = self.buf.as_ptr() as *const PdhFmtItem;
            for i in 0..count as usize {
                let it = &*items.add(i);
                if it.status > 1 || it.name.is_null() {
                    continue;
                }
                let mut n = 0;
                while *it.name.add(n) != 0 {
                    n += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.name, n));
                rows.push((name, it.value));
            }
        }
        aggregate(&rows)
    }
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Instance names look like `pid_1234_luid_0x0_0x1_phys_0_eng_3_engtype_3D`.
fn parse(name: &str) -> Option<(u32, &str, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    let (engine, kind) = rest.split_once("_engtype_")?;
    Some((pid.parse().ok()?, engine, kind))
}

/// Task Manager's rule: an engine's load is the sum over processes; the GPU's load is its
/// busiest engine. A process's load is its busiest engine type.
fn aggregate(rows: &[(String, f64)]) -> GpuSample {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    let mut per: HashMap<(u32, &str), f64> = HashMap::new();
    for (name, v) in rows {
        let Some((pid, engine, kind)) = parse(name) else {
            continue;
        };
        *engines.entry(engine).or_default() += v;
        *per.entry((pid, kind)).or_default() += v;
    }
    let mut by_pid: HashMap<u32, f32> = HashMap::new();
    for ((pid, _), v) in per {
        let e = by_pid.entry(pid).or_default();
        *e = e.max(v.min(100.0) as f32);
    }
    by_pid.retain(|_, v| *v > 0.0);
    let total = engines.values().copied().fold(0.0, f64::max).min(100.0) as f32;
    GpuSample { total, by_pid }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busiest_engine_wins_and_processes_sum_per_engine() {
        let rows = vec![
            (
                "pid_10_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(),
                30.0,
            ),
            (
                "pid_20_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(),
                25.0,
            ),
            (
                "pid_20_luid_0x0_0x1_phys_0_eng_4_engtype_VideoDecode".to_string(),
                40.0,
            ),
            ("garbage".to_string(), 99.0),
        ];
        let s = aggregate(&rows);
        assert_eq!(s.total, 55.0); // 3D engine: 30 + 25
        assert_eq!(s.by_pid[&10], 30.0);
        assert_eq!(s.by_pid[&20], 40.0); // its busiest type
    }
}
