// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Walk a drive into an `engine::disk::Dir` on several threads. Read-only: nothing is opened
//! for writing, nothing is followed through a junction or link (those would count twice).

use super::ffi::*;
use crate::engine::disk::{Dir, Touched};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const DIRECTORY: u32 = 0x10;
const REPARSE_POINT: u32 = 0x400;
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x40000;
const RECALL_ON_DATA_ACCESS: u32 = 0x400000;

/// Live counters the window reads while a scan runs.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
    /// The whole drive is being read, not only what changed.
    pub full: AtomicBool,
}

/// List one folder: its files are counted into `d`, its subfolders are returned.
/// `FindFirstFileExW` with the basic info level (no 8.3 names) and large fetches: about twice
/// as fast as `std::fs::read_dir` on a big drive.
fn list(path: &Path, d: &mut Dir, p: &Progress) -> Vec<(String, PathBuf)> {
    let mut subdirs = Vec::new();
    // the \\?\ prefix lifts the 260-character path limit
    let raw = path.as_os_str().to_string_lossy();
    let dir = raw.trim_end_matches('\\');
    let pattern = if dir.starts_with(r"\\?\") {
        format!(r"{dir}\*")
    } else {
        format!(r"\\?\{dir}\*")
    };
    let w = wide(&pattern);
    let mut fd: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let h = unsafe {
        FindFirstFileExW(
            w.as_ptr(),
            FIND_EX_INFO_BASIC,
            &mut fd,
            FIND_EX_SEARCH_NAME_MATCH,
            std::ptr::null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        d.denied += 1;
        return subdirs;
    }
    let (mut bytes, mut files) = (0, 0);
    loop {
        let len = fd
            .name
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(fd.name.len());
        let name = String::from_utf16_lossy(&fd.name[..len]);
        let attrs = fd.attributes;
        if attrs & DIRECTORY != 0 {
            if attrs & REPARSE_POINT == 0 && name != "." && name != ".." {
                let sub = path.join(&name);
                subdirs.push((name, sub));
            }
        } else {
            // cloud-only files (OneDrive "free up space") take no room on this drive
            let size = if attrs & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0 {
                0
            } else {
                ((fd.size_high as u64) << 32) | fd.size_low as u64
            };
            d.add_file(&name, size);
            bytes += size;
            files += 1;
        }
        if unsafe { FindNextFileW(h, &mut fd) } == 0 {
            break;
        }
    }
    unsafe { FindClose(h) };
    p.files.fetch_add(files, Ordering::Relaxed);
    p.bytes.fetch_add(bytes, Ordering::Relaxed);
    subdirs
}

fn walk(name: &str, path: &Path, p: &Progress) -> Dir {
    let mut d = Dir::new(name);
    if p.cancel.load(Ordering::Relaxed) {
        return d;
    }
    for (n, sub) in list(path, &mut d, p) {
        d.dirs.push(walk(&n, &sub, p));
    }
    d.finish();
    d
}

/// The top of the tree, listed on one thread; folders `SPLIT` levels down are walked in parallel.
enum Slot {
    Open(Dir, Vec<Slot>),
    Job(usize),
}

const SPLIT: usize = 3;

fn skeleton(
    name: &str,
    path: &Path,
    depth: usize,
    p: &Progress,
    jobs: &mut Vec<(String, PathBuf)>,
) -> Slot {
    let mut d = Dir::new(name);
    let subs = list(path, &mut d, p);
    let kids = subs
        .into_iter()
        .map(|(n, sub)| {
            if depth + 1 >= SPLIT {
                jobs.push((n, sub));
                Slot::Job(jobs.len() - 1)
            } else {
                skeleton(&n, &sub, depth + 1, p, jobs)
            }
        })
        .collect();
    Slot::Open(d, kids)
}

fn assemble(slot: Slot, done: &mut [Option<Dir>]) -> Dir {
    match slot {
        Slot::Job(i) => done[i].take().unwrap_or_default(),
        Slot::Open(mut d, kids) => {
            for k in kids {
                d.dirs.push(assemble(k, done));
            }
            d.finish();
            d
        }
    }
}

/// `old`, with only the `touched` folders read again. Folders that did not change keep what
/// the last scan found, so the cost follows what changed, not the size of the drive.
pub fn refresh(old: Dir, path: &Path, touched: &Touched, p: &Progress) -> Dir {
    if p.cancel.load(Ordering::Relaxed) {
        return old;
    }
    let next = |name: &str, sub: &Path, had: Option<Dir>| match (had, touched.kids.get(name)) {
        (Some(d), Some(t)) => refresh(d, sub, t, p),
        (Some(d), None) => d,
        (None, _) => walk(name, sub, p),
    };
    let mut d;
    if touched.relist(&old) {
        d = Dir::new(&old.name);
        let mut had: std::collections::HashMap<Box<str>, Dir> =
            old.dirs.into_iter().map(|c| (c.name.clone(), c)).collect();
        for (n, sub) in list(path, &mut d, p) {
            let c = next(&n, &sub, had.remove(n.as_str()));
            d.dirs.push(c);
        }
    } else {
        d = old;
        d.dirs = std::mem::take(&mut d.dirs)
            .into_iter()
            .map(|c| next(&c.name.clone(), &path.join(&*c.name), Some(c)))
            .collect();
    }
    d.finish();
    d
}

/// Walk `root` (like `C:\`). Blocks until done; run it on its own thread.
pub fn scan(root: &str, threads: usize, p: &Progress) -> Dir {
    let label = root.trim_end_matches('\\');
    let mut jobs = Vec::new();
    let top = skeleton(label, Path::new(root), 0, p, &mut jobs);
    let queue = Arc::new(Mutex::new((0..jobs.len()).rev().collect::<Vec<usize>>()));
    let results: Mutex<Vec<Option<Dir>>> = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let queue = queue.clone();
            let (jobs, results) = (&jobs, &results);
            s.spawn(move || {
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop());
                    let Some(i) = next else { break };
                    let (n, path) = &jobs[i];
                    let d = walk(n, path, p);
                    if let Ok(mut r) = results.lock() {
                        r[i] = Some(d);
                    }
                }
            });
        }
    });
    let mut done = results.into_inner().unwrap_or_default();
    assemble(top, &mut done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_a_folder_tree_and_adds_it_up() {
        let base = std::env::temp_dir().join(format!("rustle-scan-{}", std::process::id()));
        let deep = base.join("a").join("b").join("c").join("d");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(base.join("top.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(deep.join("deep.bin"), vec![0u8; 3000]).unwrap();
        let p = Progress::default();
        let d = scan(&format!("{}\\", base.display()), 4, &p);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(d.size, 4000);
        assert_eq!(d.files, 2);
        assert_eq!(p.files.load(Ordering::Relaxed), 2);
        // everything here is tiny, so it all folds into loose
        assert!(d.dirs.is_empty());
        assert_eq!(d.loose, 4000);
    }

    /// Changes, folds, new and deleted folders: a refresh must end up where a full scan does.
    #[test]
    fn a_refresh_matches_a_full_scan() {
        const MB: usize = 1 << 20;
        let base = std::env::temp_dir().join(format!("rustle-refresh-{}", std::process::id()));
        let write = |rel: &str, bytes: usize| {
            let f = base.join(rel);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, vec![0u8; bytes]).unwrap();
        };
        write("big/a.bin", 3 * MB);
        write("big/tiny/t.bin", 1000);
        write("gone/g.bin", 2 * MB);
        write("shrinks/s.bin", 2 * MB);
        write("same/x.bin", 2 * MB);
        let root = format!("{}\\", base.display());
        let full = || scan(&root, 2, &Progress::default());
        let before = full();
        // a folder too small to keep grows; one goes; one falls under the limit; one is new
        write("big/tiny/more.bin", 4 * MB);
        std::fs::remove_dir_all(base.join("gone")).unwrap();
        write("shrinks/s.bin", 10);
        write("new/deep/n.bin", 5 * MB);
        let mut t = Touched::default();
        for at in ["big/tiny", "", "shrinks", "new", "new/deep"] {
            t.add(at.split('/').filter(|s| !s.is_empty()));
        }
        let p = Progress::default();
        let got = refresh(before, &base, &t, &p);
        let want = full();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(got, want);
    }

    /// Manual, reads the real journal of C: without admin rights:
    /// `cargo test --release journal_refresh -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn journal_refresh_of_c_drive() {
        use crate::{engine::disk::fmt_bytes, sys::journal};
        let threads = crate::sys::drives::list()[0].threads();
        let secs = |t: std::time::Instant| t.elapsed().as_secs_f64();
        let pos = journal::position("C:").expect("C: has a journal");
        let t = std::time::Instant::now();
        let old = scan("C:\\", threads, &Progress::default());
        println!("full scan {:.1}s {}", secs(t), fmt_bytes(old.size));
        // something to find, in a folder of its own
        let base = std::env::temp_dir().join(format!("rustle-journal-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("found.bin"), vec![1u8; 40 << 20]).unwrap();
        let t = std::time::Instant::now();
        let (touched, _) = journal::changes("C:", pos).expect("the journal answers");
        println!("journal read {:.2}s", secs(t));
        let got = refresh(old, Path::new("C:\\"), &touched, &Progress::default());
        println!("refresh done {:.2}s {}", secs(t), fmt_bytes(got.size));
        let real = std::fs::canonicalize(&base).unwrap();
        let real = real.to_string_lossy().replace(r"\\?\C:\", "");
        let names: Vec<String> = real.split('\\').map(String::from).collect();
        let at = got.find(&names);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(at.len(), names.len(), "the new folder is in the map");
        let t = std::time::Instant::now();
        let full = scan("C:\\", threads, &Progress::default());
        println!("second full scan {:.1}s {}", secs(t), fmt_bytes(full.size));
    }

    /// Manual: `cargo test --release scan_c_drive -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn scan_c_drive() {
        fn count(d: &Dir) -> usize {
            1 + d.big_files.len() + d.dirs.iter().map(count).sum::<usize>()
        }
        let p = Progress::default();
        let t = std::time::Instant::now();
        let c = crate::sys::drives::list().remove(0);
        let d = scan("C:\\", c.threads(), &p);
        println!(
            "{:.1}s files={} scanned={} used={} nodes={} denied={}",
            t.elapsed().as_secs_f64(),
            d.files,
            crate::engine::disk::fmt_bytes(d.size),
            crate::engine::disk::fmt_bytes(c.used()),
            count(&d),
            d.denied
        );
        for c in d.dirs.iter().take(8) {
            println!("  {} {}", c.name, crate::engine::disk::fmt_bytes(c.size));
        }
    }
}
