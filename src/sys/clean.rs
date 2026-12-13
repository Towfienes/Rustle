// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Find what Clean can offer, and delete what the user picked. Every single path is checked
//! with `engine::clean::allowed` right before it is removed, and written to deletions.log.

use super::ffi::*;
use crate::engine::clean::{self, Places, Tier};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub enum What {
    /// Everything inside `root` last changed more than `days` ago; the folder itself stays.
    Contents {
        root: PathBuf,
        days: u64,
    },
    /// These files or folders, each inside one of `roots`.
    Paths {
        paths: Vec<PathBuf>,
        roots: Vec<PathBuf>,
    },
    RecycleBin,
}

#[derive(Clone, Debug)]
pub struct Target {
    pub id: String,
    pub tier: Tier,
    pub group: &'static str,
    pub title: String,
    pub detail: String,
    pub bytes: u64,
    pub files: u64,
    /// Set when it cannot be cleaned right now (a browser is open).
    pub blocked: Option<String>,
    pub what: What,
}

impl Target {
    /// Ticked before the user touches it: Safe junk, never the Recycle Bin, which holds the
    /// user's own deleted files.
    pub fn pre_ticked(&self) -> bool {
        self.tier == Tier::Safe && !matches!(self.what, What::RecycleBin)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    RecycleBin,
    Forever,
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub bytes: u64,
    pub items: u64,
    pub skipped: u64,
    /// Left alone because the Recycle Bin would not keep them (too big, or off for that
    /// drive): Windows would have deleted them for good. Not counted in `skipped`.
    pub too_big: u64,
}

fn env(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The path as Windows really names it: long names (no "TOWFIE~1"), links followed. The rules
/// compare names, so a short or linked spelling must never slip past them. None if it is gone.
fn real(p: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    let s = c.to_string_lossy();
    Some(match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(s.trim_start_matches(r"\\?\")),
    })
}

pub fn places() -> Places {
    let mut system = vec![
        env("ProgramFiles"),
        env("ProgramFiles(x86)"),
        env("ProgramData"),
    ];
    system.retain(|p| !p.as_os_str().is_empty());
    // spelled the way `real` spells the paths they are compared with
    let long = |p: PathBuf| real(&p).unwrap_or(p);
    Places {
        windows: long(env("WINDIR")),
        system: system.into_iter().map(long).collect(),
        profile: long(env("USERPROFILE")),
        ..Places::default()
    }
}

/// `places` with what only Disk needs: where installed apps live and which drives are sticks.
/// Reads the registry, so the window asks once per visit, and deleting asks again.
pub fn disk_places() -> Places {
    Places {
        apps: super::installed::folders(),
        sticks: super::drives::list()
            .iter()
            .filter(|d| d.kind == super::drives::Kind::Stick)
            .filter_map(|d| d.root.chars().next())
            .map(|c| c.to_ascii_lowercase())
            .collect(),
        ..places()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn mtime(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

const REPARSE_POINT: u32 = 0x400;

/// Only a placeholder of a file kept in the cloud: deleting it deletes the cloud copy.
fn cloud_only(attrs: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x40000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attrs & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

/// Why a picked file or folder must stay, from what is inside it: a git repo with changes not
/// committed (anywhere below, not only at the top), or a file that lives only in the cloud.
/// Never walks through a link.
fn inside_refusal(path: &Path) -> Option<&'static str> {
    use std::os::windows::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path).ok()?;
    if cloud_only(m.file_attributes()) {
        return Some("cloud");
    }
    if !m.is_dir() || is_link(&m) {
        return None;
    }
    let mut stack = vec![path.to_path_buf()];
    while let Some(d) = stack.pop() {
        if d.join(".git").exists() && git_dirty(&d) {
            return Some("repo");
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if cloud_only(m.file_attributes()) {
                return Some("cloud");
            }
            let name = e.file_name();
            let skip = name == ".git" || name == "node_modules";
            if m.is_dir() && !is_link(&m) && !skip {
                stack.push(e.path());
            }
        }
    }
    None
}

fn is_link(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & REPARSE_POINT != 0
}

/// Bytes, files and the newest change time under `path`, never through a junction or link.
fn measure(path: &Path) -> (u64, u64, u64) {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return (0, 0, 0);
    };
    if !m.is_dir() {
        return (m.len(), 1, mtime(&m));
    }
    if is_link(&m) {
        return (0, 0, mtime(&m));
    }
    let (mut b, mut f, mut newest) = (0, 0, mtime(&m));
    let mut stack = vec![path.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            newest = newest.max(mtime(&m));
            if m.is_dir() {
                if !is_link(&m) {
                    stack.push(e.path());
                }
            } else {
                b += m.len();
                f += 1;
            }
        }
    }
    (b, f, newest)
}

fn size_of(path: &Path) -> (u64, u64) {
    let (b, f, _) = measure(path);
    (b, f)
}

/// Entries directly inside `root` where nothing changed for `days`: a folder counts as old only
/// when everything inside it is old, so a folder some running app still writes to is left alone.
fn old_entries(root: &Path, days: u64) -> Vec<(PathBuf, u64, u64)> {
    let now = now_secs();
    let Ok(rd) = std::fs::read_dir(root) else {
        return vec![];
    };
    rd.flatten()
        .filter_map(|e| {
            let (b, f, newest) = measure(&e.path());
            (clean::days_since(newest, now) >= days).then(|| (e.path(), b, f))
        })
        .collect()
}

fn running(names: &[&str]) -> bool {
    super::process::snapshot()
        .iter()
        .any(|p| names.iter().any(|n| p.name.eq_ignore_ascii_case(n)))
}

fn contents(
    id: &str,
    tier: Tier,
    group: &'static str,
    title: &str,
    detail: &str,
    root: PathBuf,
    days: u64,
) -> Option<Target> {
    let entries = old_entries(&root, days);
    let bytes: u64 = entries.iter().map(|e| e.1).sum();
    (bytes > 0).then(|| Target {
        id: id.into(),
        tier,
        group,
        title: title.into(),
        detail: detail.into(),
        bytes,
        files: entries.iter().map(|e| e.2).sum(),
        blocked: None,
        what: What::Contents { root, days },
    })
}

fn paths(
    id: &str,
    tier: Tier,
    group: &'static str,
    title: &str,
    detail: String,
    list: Vec<PathBuf>,
    roots: Vec<PathBuf>,
) -> Option<Target> {
    let (mut bytes, mut files) = (0, 0);
    for p in &list {
        let (b, f) = size_of(p);
        bytes += b;
        files += f;
    }
    (bytes > 0).then(|| Target {
        id: id.into(),
        tier,
        group,
        title: title.into(),
        detail,
        bytes,
        files,
        blocked: None,
        what: What::Paths { paths: list, roots },
    })
}

fn recycle_bin_size() -> (u64, u64) {
    let mut info = SHQUERYRBINFO {
        size: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        bytes: 0,
        items: 0,
    };
    let ok = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) } == 0;
    if ok {
        (info.bytes.max(0) as u64, info.items.max(0) as u64)
    } else {
        (0, 0)
    }
}

struct Browser {
    id: &'static str,
    name: &'static str,
    data: &'static str,
    procs: &'static [&'static str],
}

const BROWSERS: &[Browser] = &[
    Browser {
        id: "chrome",
        name: "Chrome",
        data: r"Google\Chrome\User Data",
        procs: &["chrome"],
    },
    Browser {
        id: "edge",
        name: "Edge",
        data: r"Microsoft\Edge\User Data",
        procs: &["msedge"],
    },
    Browser {
        id: "brave",
        name: "Brave",
        data: r"BraveSoftware\Brave-Browser\User Data",
        procs: &["brave"],
    },
];

fn browser_caches(local: &Path, out: &mut Vec<Target>) {
    for b in BROWSERS {
        let base = local.join(b.data);
        let Ok(rd) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut list = Vec::new();
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != "Default" && !n.starts_with("Profile ") {
                continue;
            }
            for c in [r"Cache\Cache_Data", "Code Cache", "GPUCache"] {
                let p = e.path().join(c);
                if p.is_dir() {
                    list.push(p);
                }
            }
        }
        // the cache folders' contents, never the folders (the browser expects them)
        let mut items = Vec::new();
        for dir in &list {
            if let Ok(rd) = std::fs::read_dir(dir) {
                items.extend(rd.flatten().map(|e| e.path()));
            }
        }
        if let Some(mut t) = paths(
            &format!("cache:{}", b.id),
            Tier::Safe,
            "Browsers",
            &format!("{} cache", b.name),
            "Pages and images it saved to load sites faster. It saves them again as you browse; logins and history stay.".into(),
            items,
            list,
        ) {
            if running(b.procs) {
                t.blocked = Some(format!("Close {} to clean this", b.name));
            }
            out.push(t);
        }
    }
}

/// Folders of build output in projects not touched for `days`, grouped by project.
fn projects(profile: &Path, days: u64, out: &mut Vec<Target>) {
    let now = now_secs();
    let mut stack = vec![(profile.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let entries: Vec<_> = rd.flatten().collect();
        let names: Vec<String> = entries
            .iter()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let mut outputs = Vec::new();
        let mut newest = 0;
        for (e, n) in entries.iter().zip(&names) {
            let Ok(m) = e.metadata() else { continue };
            if is_link(&m) {
                continue;
            }
            let output = m.is_dir() && clean::rebuildable_output(n, &names).is_some();
            if output {
                outputs.push(e.path());
                continue;
            }
            newest = newest.max(mtime(&m));
            let skip = n.starts_with('.') || n == "AppData" || n == "node_modules";
            if m.is_dir() && !skip && depth < 6 {
                stack.push((e.path(), depth + 1));
            }
        }
        if outputs.is_empty() || clean::days_since(newest, now) < days || git_dirty(&dir) {
            continue;
        }
        let name = dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let detail = format!(
            "{} · untouched {} days · {}",
            outputs
                .iter()
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" + "),
            clean::days_since(newest, now),
            dir.display()
        );
        if let Some(t) = paths(
            &format!("project:{}", dir.display()),
            Tier::Review,
            "Old projects",
            &name,
            detail,
            outputs,
            vec![dir.clone()],
        ) {
            out.push(t);
        }
    }
}

/// A project inside a git repository with changes not committed yet is left alone.
fn git_dirty(dir: &Path) -> bool {
    let mut d = Some(dir);
    while let Some(x) = d {
        if x.join(".git").exists() {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["status", "--porcelain"])
                .output();
            // no git to ask: be careful and treat it as changed
            return out.map_or(true, |o| !o.status.success() || !o.stdout.is_empty());
        }
        d = x.parent();
    }
    false
}

/// Everything Clean can offer, measured. Slow (walks folders): run it on its own thread.
pub fn find() -> Vec<Target> {
    let local = env("LOCALAPPDATA");
    let windows = env("WINDIR");
    let program_data = env("ProgramData");
    let profile = env("USERPROFILE");
    let mut out = Vec::new();
    let mut push = |t: Option<Target>| out.extend(t);

    // Safe: rebuilt by Windows and apps
    push(contents(
        "temp",
        Tier::Safe,
        "Windows and apps",
        "Temporary files",
        "Leftovers from installers and apps. Only files older than a day, so nothing running needs them.",
        env("TEMP"),
        1,
    ));
    push(contents(
        "wintemp",
        Tier::Safe,
        "Windows and apps",
        "Windows temporary files",
        "Windows' own leftovers, older than a day.",
        windows.join("Temp"),
        1,
    ));
    push(contents(
        "wu",
        Tier::Safe,
        "Windows and apps",
        "Windows Update downloads",
        "Update files already installed. Windows downloads them again if it ever needs them.",
        windows.join(r"SoftwareDistribution\Download"),
        1,
    ));
    for (id, title, root) in [
        ("dumps", "Crash dumps", local.join("CrashDumps")),
        (
            "wer",
            "Error reports",
            local.join(r"Microsoft\Windows\WER\ReportArchive"),
        ),
        (
            "wer2",
            "Error reports (waiting)",
            local.join(r"Microsoft\Windows\WER\ReportQueue"),
        ),
        (
            "werall",
            "Error reports (all users)",
            program_data.join(r"Microsoft\Windows\WER\ReportArchive"),
        ),
        ("minidump", "Blue-screen dumps", windows.join("Minidump")),
    ] {
        push(contents(
            id,
            Tier::Safe,
            "Windows and apps",
            title,
            "Records of crashes that were already reported or never will be.",
            root,
            0,
        ));
    }
    let explorer = local.join(r"Microsoft\Windows\Explorer");
    let thumbs: Vec<PathBuf> = std::fs::read_dir(&explorer)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("thumbcache_"))
                })
                .collect()
        })
        .unwrap_or_default();
    push(paths(
        "thumbs",
        Tier::Safe,
        "Windows and apps",
        "Thumbnail cache",
        "Small previews of your pictures and videos. Explorer draws them again; files it is using are skipped.".into(),
        thumbs,
        vec![explorer],
    ));
    let (rb, rn) = recycle_bin_size();
    if rb > 0 {
        out.push(Target {
            id: "recycle".into(),
            tier: Tier::Safe,
            group: "Windows and apps",
            title: "Recycle Bin".into(),
            detail: "Your deleted files. Emptying is for good.".into(),
            bytes: rb,
            files: rn,
            blocked: None,
            what: What::RecycleBin,
        });
    }
    browser_caches(&local, &mut out);

    // Review: yours to decide, nothing ticked for you
    projects(&profile, 30, &mut out);
    let downloads = profile.join("Downloads");
    let now = now_secs();
    let mut installers = Vec::new();
    let mut old = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&downloads) {
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if is_link(&m) {
                continue;
            }
            let age = clean::days_since(mtime(&m), now);
            let n = e.file_name().to_string_lossy().into_owned();
            if m.is_file() && clean::is_installer(&n) && age >= 14 {
                installers.push(e.path());
            } else if age >= 90 {
                old.push(e.path());
            }
        }
    }
    let mut push = |t: Option<Target>| out.extend(t);
    push(paths(
        "installers",
        Tier::Review,
        "Downloads",
        "Installers and archives",
        format!(
            "{} setup files and zips in Downloads, older than two weeks.",
            installers.len()
        ),
        installers,
        vec![downloads.clone()],
    ));
    push(paths(
        "old-downloads",
        Tier::Review,
        "Downloads",
        "Old downloads",
        format!(
            "{} items in Downloads not changed for three months.",
            old.len()
        ),
        old,
        vec![downloads.clone()],
    ));
    for (id, title, root) in [
        ("npm", "npm cache", local.join("npm-cache")),
        ("pip", "pip cache", local.join(r"pip\cache")),
        ("yarn", "Yarn cache", local.join(r"Yarn\Cache")),
        ("gradle", "Gradle caches", profile.join(r".gradle\caches")),
        (
            "cargo",
            "Cargo downloads",
            profile.join(r".cargo\registry\cache"),
        ),
    ] {
        push(contents(
            id,
            Tier::Review,
            "Developer caches",
            title,
            "Packages your tools downloaded. They download them again on the next build, which then takes longer.",
            root,
            0,
        ));
    }
    out.sort_by(|a, b| a.tier.cmp(&b.tier).then(b.bytes.cmp(&a.bytes)));
    out
}

fn log(how: How, path: &Path, bytes: u64) {
    let line = format!(
        "{}\t{}\t{}\t{}\n",
        now_secs(),
        match how {
            How::RecycleBin => "recycle",
            How::Forever => "forever",
        },
        bytes,
        path.display()
    );
    // tests delete their own temp files: keep them out of the user's real log
    let dir = if cfg!(test) {
        std::env::temp_dir()
    } else {
        crate::config::data_dir()
    };
    let path = dir.join("deletions.log");
    rotate_if_big(&path, LOG_LIMIT);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// deletions.log only grows; past this size it becomes deletions.old.log (replacing the
/// previous one) and a new log starts, so one big clean-up never leaves a huge file and the
/// last 4-8 MB of history stay.
const LOG_LIMIT: u64 = 4 * 1024 * 1024;

fn rotate_if_big(path: &Path, limit: u64) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= limit) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
}

/// Each drive's Recycle Bin limit, read once per clean-up, and what this clean-up already put
/// there: when the bin fills up Windows empties its oldest items for good, and those could be
/// what this same delete moved there a moment ago.
#[derive(Default)]
struct Bins(std::collections::HashMap<PathBuf, (Option<clean::BinLimit>, u64)>);

impl Bins {
    fn takes(&mut self, path: &Path, bytes: u64) -> bool {
        let Some(root) = volume_root(path) else {
            return clean::bin_takes(bytes, None);
        };
        let (limit, used) = self
            .0
            .entry(root.clone())
            .or_insert_with(|| (bin_limit(&root), 0));
        let total = used.saturating_add(bytes);
        let ok = clean::bin_takes(total, *limit);
        if ok {
            *used = total;
        }
        ok
    }
}

/// The root of the volume a path lives on ("C:\\", or a folder a drive is mounted in).
fn volume_root(path: &Path) -> Option<PathBuf> {
    let p = wide(&path.to_string_lossy());
    let mut buf = [0u16; 512];
    if unsafe { GetVolumePathNameW(p.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } == 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// This user's Recycle Bin settings for the volume at `root`, kept by Explorer under the
/// volume's GUID. None when Windows has none written down (the delete then asks first).
fn bin_limit(root: &Path) -> Option<clean::BinLimit> {
    let r = wide(&root.to_string_lossy());
    let mut buf = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(r.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) }
        == 0
    {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    // like \\?\Volume{81c51e29-...}\
    let name = String::from_utf16_lossy(&buf[..n]);
    let guid = &name[name.find('{')?..=name.find('}')?];
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"
        ))
        .ok()?;
    Some(clean::BinLimit {
        off: key.get_value::<u32, _>("NukeOnDelete").unwrap_or(0) != 0,
        max_mb: key.get_value::<u32, _>("MaxCapacity").ok().map(u64::from),
    })
}

fn to_recycle_bin(path: &Path) -> bool {
    let mut from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: 0,
        func: FO_DELETE,
        from: from.as_ptr(),
        to: std::ptr::null(),
        flags: FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_SILENT
            | FOF_NOERRORUI
            | FOF_WANTNUKEWARNING,
        aborted: 0,
        name_mappings: std::ptr::null_mut(),
        progress_title: std::ptr::null(),
    };
    unsafe { SHFileOperationW(&mut op) == 0 && op.aborted == 0 }
}

/// What one delete really removed. `all` is false when something stayed (in use, say).
#[derive(Debug, Default, PartialEq)]
struct Removed {
    bytes: u64,
    files: u64,
    all: bool,
}

fn remove(path: &Path, how: How, bytes: u64, files: u64) -> Removed {
    match how {
        How::RecycleBin if to_recycle_bin(path) => Removed {
            bytes,
            files,
            all: true,
        },
        How::RecycleBin => Removed::default(),
        How::Forever => remove_tree(path),
    }
}

/// Delete for good, file by file: a file that is in use stays and the rest still goes, and
/// what went is counted. Read-only files are deleted too. A link or junction is removed
/// itself, never what it points at.
fn remove_tree(path: &Path) -> Removed {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return Removed::default();
    };
    let writable = |p: &Path, m: &std::fs::Metadata| {
        if m.permissions().readonly() {
            let mut perm = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(p, perm);
        }
    };
    // a link or junction says it is not a folder: remove it the way it was made
    if is_link(&m) {
        use std::os::windows::fs::MetadataExt;
        const DIRECTORY: u32 = 0x10;
        let ok = if m.file_attributes() & DIRECTORY != 0 {
            std::fs::remove_dir(path).is_ok()
        } else {
            std::fs::remove_file(path).is_ok()
        };
        return Removed {
            all: ok,
            ..Removed::default()
        };
    }
    if !m.is_dir() {
        writable(path, &m);
        let ok = std::fs::remove_file(path).is_ok();
        return Removed {
            bytes: if ok { m.len() } else { 0 },
            files: u64::from(ok),
            all: ok,
        };
    }
    let mut r = Removed {
        all: true,
        ..Removed::default()
    };
    match std::fs::read_dir(path) {
        Ok(rd) => {
            for e in rd.flatten() {
                let x = remove_tree(&e.path());
                r.bytes += x.bytes;
                r.files += x.files;
                r.all &= x.all;
            }
        }
        Err(_) => r.all = false,
    }
    if r.all {
        writable(path, &m);
        r.all = std::fs::remove_dir(path).is_ok();
    }
    r
}

/// Clean one target. Paths that fail the rules or are in use are skipped and counted.
#[cfg(test)]
pub fn clean(t: &Target, how: How) -> Outcome {
    clean_with(t, how, &mut |_| {})
}

/// `clean`, calling `step` with the bytes handled after every entry, for a progress bar.
pub fn clean_with(t: &Target, how: How, step: &mut dyn FnMut(u64)) -> Outcome {
    let places = places();
    let mut o = Outcome::default();
    let mut bins = Bins::default();
    let (list, roots): (Vec<(PathBuf, u64, u64)>, Vec<PathBuf>) = match &t.what {
        What::RecycleBin => {
            let (b, n) = recycle_bin_size();
            let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
            if unsafe { SHEmptyRecycleBinW(0, std::ptr::null(), flags) } == 0 {
                log(How::Forever, Path::new("Recycle Bin"), b);
                o.bytes = b;
                o.items = n;
            }
            step(b);
            return o;
        }
        What::Contents { root, days } => (old_entries(root, *days), vec![root.clone()]),
        What::Paths { paths, roots } => (
            paths
                .iter()
                .map(|p| {
                    let (b, f) = size_of(p);
                    (p.clone(), b, f)
                })
                .collect(),
            roots.clone(),
        ),
    };
    for (path, bytes, files) in list {
        let roots_real: Vec<PathBuf> = roots.iter().filter_map(|r| real(r)).collect();
        if !real(&path).is_some_and(|p| clean::allowed(&p, &roots_real, &places)) {
            o.skipped += 1;
        } else if how == How::RecycleBin && !bins.takes(&path, bytes) {
            o.too_big += 1;
        } else {
            let r = remove(&path, how, bytes, files);
            if r.files > 0 || r.all {
                log(how, &path, r.bytes);
            }
            o.bytes += r.bytes;
            o.items += r.files;
            o.skipped += u64::from(!r.all);
        }
        step(bytes);
    }
    o
}

/// Delete what the user ticked on the Disk map. Each path is checked against
/// `engine::clean::disk_refusal` again right here, anything holding a git repo with changes not
/// committed or a cloud-only file is left alone, and every deletion is logged. `step` gets the bytes handled after each one.
pub fn delete_picked(paths: &[(PathBuf, u64)], how: How, step: &mut dyn FnMut(u64)) -> Outcome {
    delete_picked_in(paths, how, step, &disk_places())
}

/// `delete_picked` against given places (tests use their own, never the real profile).
fn delete_picked_in(
    paths: &[(PathBuf, u64)],
    how: How,
    step: &mut dyn FnMut(u64),
    places: &clean::Places,
) -> Outcome {
    let mut o = Outcome::default();
    let mut bins = Bins::default();
    for (path, bytes) in paths {
        let refused = real(path).is_none_or(|p| clean::disk_refusal(&p, places).is_some())
            || inside_refusal(path).is_some();
        if refused {
            o.skipped += 1;
        } else if how == How::RecycleBin && !bins.takes(path, *bytes) {
            o.too_big += 1;
        } else {
            let r = remove(path, how, *bytes, 1);
            if r.files > 0 || r.all {
                log(how, path, r.bytes);
            }
            o.bytes += r.bytes;
            o.items += u64::from(r.all);
            o.skipped += u64::from(!r.all);
        }
        step(*bytes);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual, reads this PC's own Recycle Bin settings:
    /// `cargo test reads_this_pcs_recycle_bin -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_this_pcs_recycle_bin() {
        let temp = std::env::temp_dir();
        let root = volume_root(&temp).expect("temp has a volume");
        let limit = bin_limit(&root);
        println!("{} -> {root:?}: {limit:?}", temp.display());
        let limit = limit.expect("Explorer keeps settings for the system drive");
        let mb = limit.max_mb.expect("a size limit");
        let mut bins = Bins::default();
        assert!(bins.takes(&temp, mb * 1024 * 1024) != limit.off);
        assert!(!bins.takes(&temp, mb * 1024 * 1024 + 1));
    }

    #[test]
    fn deletions_log_rolls_over_past_its_limit() {
        let dir = std::env::temp_dir().join(format!("rustle-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("deletions.log");
        std::fs::write(&log, vec![b'x'; 10]).unwrap();
        rotate_if_big(&log, 100);
        assert!(log.exists(), "under the limit: stays");
        std::fs::write(&log, vec![b'x'; 100]).unwrap();
        rotate_if_big(&log, 100);
        assert!(!log.exists());
        assert_eq!(
            std::fs::read(dir.join("deletions.old.log")).unwrap().len(),
            100
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleans_only_inside_its_root_and_keeps_the_root() {
        let base = std::env::temp_dir().join(format!("rustle-clean-{}", std::process::id()));
        let root = base.join("cache");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.tmp"), vec![1u8; 500]).unwrap();
        std::fs::write(root.join("sub").join("b.tmp"), vec![1u8; 300]).unwrap();
        std::fs::write(base.join("keep.txt"), b"mine").unwrap();
        let t = Target {
            id: "t".into(),
            tier: Tier::Safe,
            group: "test",
            title: "t".into(),
            detail: String::new(),
            bytes: 0,
            files: 0,
            blocked: None,
            what: What::Contents {
                root: root.clone(),
                days: 0,
            },
        };
        // a.tmp and the folder sub look ten days old, but sub holds a fresh file
        let ten_days = SystemTime::now() - std::time::Duration::from_secs(10 * 86_400);
        std::fs::File::options()
            .write(true)
            .open(root.join("a.tmp"))
            .unwrap()
            .set_modified(ten_days)
            .unwrap();
        {
            use std::os::windows::fs::OpenOptionsExt;
            const BACKUP_SEMANTICS: u32 = 0x0200_0000; // lets a folder be opened
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(BACKUP_SEMANTICS)
                .open(root.join("sub"))
                .unwrap()
                .set_modified(ten_days)
                .unwrap();
        }
        let old: Vec<_> = old_entries(&root, 1).into_iter().map(|e| e.0).collect();
        assert_eq!(
            old,
            vec![root.join("a.tmp")],
            "a folder with fresh files inside is not old"
        );
        let o = clean(&t, How::Forever);
        assert_eq!(o.bytes, 800);
        assert_eq!(o.items, 2);
        assert!(root.is_dir(), "the root folder itself stays");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(
            base.join("keep.txt").exists(),
            "nothing outside the root is touched"
        );
        // a path list pointing outside its roots is refused
        let t2 = Target {
            what: What::Paths {
                paths: vec![base.join("keep.txt")],
                roots: vec![root.clone()],
            },
            ..t
        };
        let o = clean(&t2, How::Forever);
        assert_eq!(o.skipped, 1);
        assert!(base.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Manual, read-only: `cargo test --release list_targets -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn list_targets() {
        let t0 = std::time::Instant::now();
        for t in find() {
            println!(
                "{:?} {:<18} {:<28} {:>10} {:>7} files {}",
                t.tier,
                t.group,
                t.title,
                crate::engine::disk::fmt_bytes(t.bytes),
                t.files,
                t.blocked.unwrap_or_default()
            );
        }
        println!("{:.1}s", t0.elapsed().as_secs_f64());
    }

    /// Manual, read-only: the biggest old entries in %TEMP%.
    #[test]
    #[ignore]
    fn temp_breakdown() {
        let mut v = old_entries(&env("TEMP"), 1);
        v.sort_by_key(|e| std::cmp::Reverse(e.1));
        for (p, b, f) in v.iter().take(12) {
            println!(
                "{:>10} {:>7} {}",
                crate::engine::disk::fmt_bytes(*b),
                f,
                p.display()
            );
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn deletes_file_by_file_and_counts_what_went() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = scratch("tree");
        let dir = base.join("pick");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![1u8; 100]).unwrap();
        std::fs::write(dir.join(r"sub\b.bin"), vec![1u8; 50]).unwrap();
        let ro = dir.join("readonly.txt");
        std::fs::write(&ro, vec![1u8; 10]).unwrap();
        let mut p = std::fs::metadata(&ro).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&ro, p).unwrap();
        // a junction to a folder outside: removed itself, its target untouched
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), b"mine").unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(dir.join("link"))
            .arg(&outside)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok, "mklink /J");
        // a file in use: it stays, the rest still goes
        let locked = dir.join(r"sub\locked.bin");
        std::fs::write(&locked, vec![1u8; 7]).unwrap();
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let r = remove_tree(&dir);
        assert_eq!((r.bytes, r.files, r.all), (160, 3, false));
        assert!(locked.exists() && !dir.join("a.bin").exists() && !ro.exists());
        assert!(
            outside.join("keep.txt").exists(),
            "never through a junction"
        );
        drop(hold);
        let r = remove_tree(&dir);
        assert_eq!((r.bytes, r.files, r.all), (7, 1, true));
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_recycle_bin_counts_the_whole_delete() {
        let mut bins = Bins::default();
        let root = std::env::temp_dir();
        let vol = volume_root(&root).unwrap();
        let limit = Some(clean::BinLimit {
            off: false,
            max_mb: Some(1),
        });
        bins.0.insert(vol, (limit, 0));
        assert!(bins.takes(&root, 600 * 1024));
        assert!(
            !bins.takes(&root, 600 * 1024),
            "both fit alone, not together: Windows would empty the first for good"
        );
        assert!(bins.takes(&root, 400 * 1024));
    }

    #[test]
    fn knows_cloud_only_files() {
        assert!(cloud_only(0x40_0000) && cloud_only(0x1000) && cloud_only(0x40000));
        assert!(!cloud_only(0x20) && !cloud_only(0x10));
    }

    #[test]
    fn disk_delete_keeps_a_folder_holding_a_repo_with_changes() {
        let base = scratch("repo");
        let repo = base.join(r"Projects\app");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if !git(&["init", "-q"]) {
            eprintln!("no git here: skipped");
            return;
        }
        std::fs::write(repo.join("main.rs"), b"fn main() {}").unwrap();
        let projects = base.join("Projects");
        assert_eq!(inside_refusal(&projects), Some("repo"));
        let places = clean::Places {
            profile: real(&base.join("me")).unwrap_or(base.join("me")),
            ..Default::default()
        };
        let o = delete_picked_in(
            &[(projects.clone(), 12)],
            How::Forever,
            &mut |_| {},
            &places,
        );
        assert_eq!((o.items, o.skipped), (0, 1));
        assert!(repo.join("main.rs").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn disk_delete_refuses_apps_data_and_keeps_the_file() {
        // a profile of our own, so the test does not depend on where %TEMP% lives
        // (it used to assume AppData, and deleted the file for real when TEMP was elsewhere)
        let base = std::env::temp_dir().join(format!("rustle-disk-{}", std::process::id()));
        let profile = base.join("Users").join("me");
        let app_data = profile.join(r"AppData\Local\SomeApp");
        let other = base.join("Users").join("other").join("Documents");
        std::fs::create_dir_all(&app_data).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let in_app_data = app_data.join("data.bin");
        let in_other = other.join("thesis.docx");
        std::fs::write(&in_app_data, b"keep me").unwrap();
        std::fs::write(&in_other, b"keep me").unwrap();
        let places = clean::Places {
            profile: real(&profile).unwrap(),
            ..Default::default()
        };
        let o = delete_picked_in(
            &[(in_app_data.clone(), 7), (in_other.clone(), 7)],
            How::Forever,
            &mut |_| {},
            &places,
        );
        assert_eq!((o.items, o.skipped), (0, 2));
        assert!(in_app_data.exists(), "a refused path must stay");
        assert!(in_other.exists(), "another account's file must stay");
        let _ = std::fs::remove_dir_all(&base);
    }
}
