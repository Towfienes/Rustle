// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Disk: what fills a drive, as blocks. Each folder is one solid block; click to step inside,
//! ‹ › (or the mouse's back/forward buttons, Backspace, a click on empty space) to come back.
//! The last scan is saved, so the map is there at once next time; NTFS drives then refresh from
//! their change journal in seconds. With more than one drive the page starts on "This PC"
//! (`ui::drives`). USB sticks are only read when opened, and have no Recycle Bin.

use super::theme::*;
use super::{App, page_title};
use crate::config::DiskDelete;
use crate::engine::clean::Places;
use crate::engine::disk::{
    self, Block, BlockKind, Dir, Growth, JournalPos, Snapshot, fmt_bytes, group_digits,
};
use crate::engine::treemap;
use crate::sys::clean::{How, Outcome};
use crate::sys::drives::{self, Drive, Kind};
use crate::sys::journal;
use crate::sys::scan::{self, Progress};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

/// Block colours: muted, distinct hues that read on graphite. A folder's own blocks are
/// lighter and darker steps of its hue.
const HUES: [Color32; 8] = [
    Color32::from_rgb(0x8E, 0x5B, 0x6C), // rose
    Color32::from_rgb(0x5E, 0x7A, 0x52), // moss
    Color32::from_rgb(0x9A, 0x7B, 0x3E), // amber
    Color32::from_rgb(0x4F, 0x67, 0x86), // slate blue
    Color32::from_rgb(0x7A, 0x5E, 0x8A), // plum
    Color32::from_rgb(0x4E, 0x80, 0x7A), // verdigris
    Color32::from_rgb(0x8F, 0x62, 0x4A), // copper
    Color32::from_rgb(0x6B, 0x6F, 0x52), // olive
];

/// Seconds for stepping into a block.
const ZOOM_SECS: f64 = 0.25;
/// Seconds the map takes to settle after going back, up, or a fresh scan.
const FADE_SECS: f64 = 0.2;
/// A saved scan older than this refreshes by itself in the background.
const STALE_SECS: u64 = 24 * 3600;
/// Places remembered for ‹.
const HISTORY: usize = 50;
/// With a change journal a refresh is cheap: the map never gets older than this in view.
const REFRESH_SECS: u64 = 10 * 60;
/// Automatic refreshes are at least this far apart.
const RETRY_SECS: u64 = 60;
/// "Grew since" compares with a scan at least this old, replaced after a week.
const COMPARE_MIN_SECS: u64 = 12 * 3600;
const COMPARE_MAX_SECS: u64 = 7 * 24 * 3600;
/// Rows on "Biggest files".
const FILE_ROWS: usize = 100;

/// What a delete confirmation is about.
struct Confirm {
    items: Vec<(String, u64)>,
    /// "Delete permanently" was chosen already: only the hold button and Cancel.
    forever_only: bool,
    /// Said above the buttons, like "This is in OneDrive: ...".
    warn: Option<String>,
}

/// Picked items that live in a synced folder: deleting them deletes the cloud copy too.
fn synced_note(items: &[(String, u64)]) -> Option<String> {
    let (path, cloud) = items
        .iter()
        .find_map(|(p, _)| crate::engine::clean::synced(p).map(|c| (p, c)))?;
    let name = path.rsplit('\\').next().unwrap_or(path);
    let what = if items.len() == 1 {
        format!("“{name}” is")
    } else {
        format!("Some of these, like “{name}”, are")
    };
    Some(format!(
        "{what} in {cloud}: deleting here also deletes it from {cloud} and your other devices."
    ))
}

/// A finished scan from the worker thread.
struct Scanned {
    snap: Snapshot,
    /// What grew, and since when (Unix seconds).
    grew: Option<(u64, Vec<Growth>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum View {
    #[default]
    Blocks,
    AllLevels,
    Files,
}

/// One row of "Biggest files".
struct FileRow {
    name: String,
    folder: String,
    path: String,
    bytes: u64,
    refusal: Option<&'static str>,
}

#[derive(Default)]
pub struct DiskState {
    /// The drive on the map; None on "This PC" before any was opened.
    drive: Option<Drive>,
    /// Showing "This PC".
    pub home: bool,
    root: Option<Arc<Dir>>,
    /// Unix seconds when `root` was read.
    scanned_at: u64,
    /// (free, total) when `root` was read; `drive` has them as they are now.
    scanned_space: (u64, u64),
    journal: Option<JournalPos>,
    grew: Option<(u64, Vec<Growth>)>,
    /// When a scan last started (Unix seconds), so automatic ones keep their distance.
    tried_at: u64,
    /// The rules for deleting, read once per opened drive.
    places: Option<Arc<Places>>,
    progress: Option<Arc<Progress>>,
    rx: Option<Receiver<Option<Scanned>>>,
    started: Option<Instant>,
    took: f32,
    path: Vec<usize>,
    back: Vec<Vec<String>>,
    forward: Vec<Vec<String>>,
    view: View,
    /// How many times "small items" was opened in this folder.
    more: usize,
    /// "Biggest files" for one map and folder, so it is not worked out every frame.
    files: Option<(*const Dir, Vec<usize>, Vec<FileRow>)>,
    /// The block clicked and when, so the next level grows out of it.
    zoom: Option<(Rect, f64)>,
    /// When the map last changed without a zoom (back, up, a fresh scan): it fades in.
    fade_from: Option<f64>,
    /// Selected for deletion: full path -> bytes.
    picked: BTreeMap<String, u64>,
    confirm: Option<Confirm>,
    dont_ask: bool,
    held: Option<f64>,
    side_held: Option<f64>,
    /// (bytes done, bytes total) while deleting.
    deleting: Option<Arc<std::sync::Mutex<(u64, u64)>>>,
    del_rx: Option<Receiver<(Outcome, How, Vec<String>)>>,
    note: Option<String>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The saved scan of one drive. The serial keeps two USB drives under one letter apart.
pub(super) fn cache_file(d: &Drive) -> PathBuf {
    let letter: String = d.root.chars().filter(char::is_ascii_alphanumeric).collect();
    crate::config::data_dir().join(format!("disk-{letter}-{:08X}.bin", d.serial))
}

fn load_snapshot(path: &std::path::Path, drive: &str) -> Option<Snapshot> {
    disk::decode(&std::fs::read(path).ok()?).filter(|s| s.drive == drive)
}

/// Save a scan, and say what grew since the one kept to compare with. That one is an earlier
/// scan, replaced by a newer one once it is a week old.
fn save_snapshot(d: &Drive, s: &Snapshot) -> Option<(u64, Vec<Growth>)> {
    let path = cache_file(d);
    let kept = path.with_extension("prev");
    let mut old = load_snapshot(&kept, &d.root);
    let age = |t: u64| s.scanned_at.saturating_sub(t);
    if old
        .as_ref()
        .is_none_or(|o| age(o.scanned_at) > COMPARE_MAX_SECS)
        && let Some(last) = load_snapshot(&path, &d.root)
        && (old.is_none() || age(last.scanned_at) >= COMPARE_MIN_SECS)
        && std::fs::rename(&path, &kept).is_ok()
    {
        old = Some(last);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, disk::encode(s)).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
    old.filter(|o| age(o.scanned_at) >= COMPARE_MIN_SECS)
        .map(|o| (o.scanned_at, disk::growth(&o.root, &s.root, 5)))
}

/// Saved scans of drives not seen for two months, and those from before 0.8.2, go.
fn drop_old_snapshots() {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(60 * 86_400);
    let Ok(dir) = std::fs::read_dir(crate::config::data_dir()) else {
        return;
    };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("disk-") && (name.ends_with(".bin") || name.ends_with(".prev"));
        let before_082 = name.len() == "disk-C.bin".len();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|a| a > KEEP));
        if ours && (before_082 || old) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Read a drive: only what changed since `old` when its journal can tell, else all of it.
/// None when it was cancelled or the drive went away: half a map must never be saved.
fn read_drive(d: Drive, old: Option<(Arc<Dir>, JournalPos)>, p: &Progress) -> Option<Scanned> {
    let t = Instant::now();
    let top = format!("{}\\", d.root);
    let quick = old.and_then(|(dir, at)| {
        let (touched, now) = journal::changes(&d.root, at)?;
        let dir = Arc::unwrap_or_clone(dir);
        let root = scan::refresh(dir, std::path::Path::new(&top), &touched, p);
        Some((root, Some(now)))
    });
    let (root, journal) = quick.unwrap_or_else(|| {
        p.full.store(true, Ordering::Relaxed);
        let at = journal::position(&d.root);
        (scan::scan(&top, d.threads(), p), at)
    });
    let now = drives::list()
        .into_iter()
        .find(|x| x.root == d.root && x.serial == d.serial)?;
    if p.cancel.load(Ordering::Relaxed) {
        return None;
    }
    let snap = Snapshot {
        drive: d.root.clone(),
        scanned_at: now_secs(),
        took: t.elapsed().as_secs_f32(),
        space: (now.free, now.total),
        journal,
        root,
    };
    let grew = save_snapshot(&d, &snap);
    drop_old_snapshots();
    Some(Scanned { snap, grew })
}

impl DiskState {
    /// Used share for the sidebar, once a map is in.
    pub fn badge(&self) -> String {
        match (&self.root, &self.drive) {
            (Some(_), Some(d)) => format!("{:.0}%", d.used() as f64 * 100.0 / d.total as f64),
            _ if self.progress.is_some() => "…".into(),
            _ => String::new(),
        }
    }

    pub(super) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    fn letter(&self) -> &str {
        self.drive.as_ref().map_or("", |d| d.root.as_str())
    }

    /// (free, total) bytes, as of a moment ago.
    fn space(&self) -> (u64, u64) {
        self.drive.as_ref().map_or((0, 0), |d| (d.free, d.total))
    }

    /// Nothing on this drive can go to a Recycle Bin: deleting is always for good.
    fn no_bin(&self) -> bool {
        self.drive.as_ref().is_some_and(|d| d.kind == Kind::Stick)
    }

    /// Forget the map and stop reading it.
    fn close(&mut self) {
        if let Some(p) = self.progress.take() {
            p.cancel.store(true, Ordering::Relaxed);
        }
        // a delete under way keeps its own bar and result
        let (deleting, del_rx) = (self.deleting.take(), self.del_rx.take());
        *self = DiskState {
            deleting,
            del_rx,
            view: self.view,
            note: self.note.take(),
            ..DiskState::default()
        };
    }

    /// Show `d`: the saved scan at once when there is one, refreshed behind it.
    pub(super) fn open(&mut self, ctx: &egui::Context, d: &Drive) {
        let same = self
            .drive
            .as_ref()
            .is_some_and(|x| x.root == d.root && x.serial == d.serial);
        if !same {
            self.close();
            self.note = None;
            if let Some(s) = load_snapshot(&cache_file(d), &d.root) {
                self.take(s);
            }
        }
        self.home = false;
        self.drive = Some(d.clone());
        self.places = None;
        // opened by hand: a cheap refresh runs whatever the age
        if self.progress.is_none() && (self.journal.is_some() || self.stale()) {
            self.rescan(ctx, false);
        }
    }

    fn take(&mut self, s: Snapshot) {
        self.scanned_at = s.scanned_at;
        self.scanned_space = s.space;
        self.took = s.took;
        self.journal = s.journal;
        self.root = Some(Arc::new(s.root));
    }

    /// The map no longer fits the drive: another size, over 1% more or less in use, or a day old.
    fn stale(&self) -> bool {
        let Some(d) = &self.drive else { return false };
        let (free, total) = self.scanned_space;
        self.root.is_none()
            || total != d.total
            || total.saturating_sub(free).abs_diff(d.used()) > d.total / 100
            || now_secs().saturating_sub(self.scanned_at) > STALE_SECS
    }

    /// The drives were read again: follow the one on the map, and notice when it is gone.
    fn sync(&mut self, ctx: &egui::Context, all: &[Drive]) {
        let Some(cur) = &self.drive else {
            // the first look: one drive opens by itself, more start on "This PC"
            if !self.home {
                match all {
                    [one] => self.open(ctx, one),
                    _ => self.home = true,
                }
            }
            return;
        };
        match all
            .iter()
            .find(|d| d.root == cur.root && d.serial == cur.serial)
        {
            Some(d) => self.drive = Some(d.clone()),
            None => {
                let gone = cur.title();
                self.close();
                self.home = true;
                self.confirm = None;
                self.note = Some(format!("{gone} was disconnected."));
                return;
            }
        }
        let age = now_secs().saturating_sub(self.scanned_at);
        let due = self.stale() || (self.journal.is_some() && age > REFRESH_SECS);
        if due
            && !self.home
            && self.progress.is_none()
            && self.deleting.is_none()
            && now_secs().saturating_sub(self.tried_at) > RETRY_SECS
        {
            self.rescan(ctx, false);
        }
    }

    /// Read the drive again on a worker thread. The current map stays up meanwhile. `full`
    /// reads everything even when the journal could say what changed.
    fn rescan(&mut self, ctx: &egui::Context, full: bool) {
        let Some(d) = self.drive.clone() else { return };
        if self.progress.is_some() {
            return;
        }
        let p = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let (pp, c) = (p.clone(), ctx.clone());
        let old = self.root.clone().zip(self.journal).filter(|_| !full);
        std::thread::Builder::new()
            .name("disk-scan".into())
            .spawn(move || {
                let _ = tx.send(read_drive(d, old, &pp));
                c.request_repaint();
            })
            .ok();
        self.progress = Some(p);
        self.rx = Some(rx);
        self.started = Some(Instant::now());
        self.tried_at = now_secs();
    }

    /// The map on screen is out of date and the whole drive is being read again.
    fn outdated(&self) -> bool {
        self.root.is_some()
            && self
                .progress
                .as_ref()
                .is_some_and(|p| p.full.load(Ordering::Relaxed))
            && self.stale()
    }

    fn places(&mut self) -> Arc<Places> {
        self.places
            .get_or_insert_with(|| Arc::new(crate::sys::clean::disk_places()))
            .clone()
    }

    fn delete(&mut self, ctx: &egui::Context, items: Vec<(String, u64)>, how: How) {
        let names: Vec<String> = items.iter().map(|x| x.0.clone()).collect();
        let list: Vec<(PathBuf, u64)> = items.iter().map(|(p, b)| (PathBuf::from(p), *b)).collect();
        let total: u64 = list.iter().map(|x| x.1).sum::<u64>().max(1);
        let prog = Arc::new(std::sync::Mutex::new((0u64, total)));
        let (tx, rx) = channel();
        let (pp, c) = (prog.clone(), ctx.clone());
        std::thread::spawn(move || {
            let o = crate::sys::clean::delete_picked(&list, how, &mut |b| {
                if let Ok(mut g) = pp.lock() {
                    g.0 += b;
                }
                c.request_repaint();
            });
            let _ = tx.send((o, how, names));
            c.request_repaint();
        });
        self.deleting = Some(prog);
        self.del_rx = Some(rx);
        self.confirm = None;
        self.note = None;
    }

    /// Recycle Bin goes straight ahead; "for good" asks first unless Settings says not to.
    fn request(
        &mut self,
        ctx: &egui::Context,
        items: Vec<(String, u64)>,
        how: How,
        mode: DiskDelete,
    ) {
        if items.is_empty() {
            return;
        }
        // nothing catches a mistake on a stick: always the hold, whatever Settings says
        if self.no_bin() {
            self.ask(items, true);
            return;
        }
        // a synced folder: always say so first, whatever Settings says
        if synced_note(&items).is_some() {
            self.ask(items, how == How::Forever);
            return;
        }
        match how {
            How::RecycleBin => self.delete(ctx, items, How::RecycleBin),
            How::Forever if mode == DiskDelete::Forever => self.delete(ctx, items, How::Forever),
            How::Forever => self.ask(items, true),
        }
    }

    fn ask(&mut self, items: Vec<(String, u64)>, forever_only: bool) {
        let warn = synced_note(&items);
        self.confirm = Some(Confirm {
            items,
            forever_only,
            warn,
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if let Some((o, how, paths)) = self.del_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.del_rx = None;
            self.deleting = None;
            for p in &paths {
                self.picked.remove(p);
            }
            let verb = if how == How::RecycleBin {
                "Moved to the Recycle Bin"
            } else {
                "Deleted"
            };
            let mut n = format!(
                "{verb}: {} item{} · {}",
                o.items,
                if o.items == 1 { "" } else { "s" },
                fmt_bytes(o.bytes)
            );
            if o.skipped > 0 {
                n.push_str(&format!(
                    " · {} left alone or only partly deleted (in use, protected, only in the cloud, or a repo with changes)",
                    o.skipped
                ));
            }
            if o.too_big > 0 {
                n.push_str(&super::clean::too_big_note(o.too_big));
            }
            self.note = Some(n);
            // take what is really gone out of the map now; a quiet rescan confirms it
            let top = format!("{}\\", self.letter());
            if let Some(root) = &mut self.root {
                let here = root.names(&self.path);
                let tree = Arc::make_mut(root);
                for p in paths.iter().filter(|p| !std::path::Path::new(p).exists()) {
                    let rel = p.strip_prefix(&top).unwrap_or(p.as_str());
                    let parts: Vec<&str> = rel.split('\\').filter(|s| !s.is_empty()).collect();
                    tree.remove(&parts);
                }
                self.path = tree.find(&here);
                self.fade_from = Some(now);
            }
            self.rescan(ctx, false);
        }
        if let Some(done) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.progress = None;
            // None: the drive went away meanwhile; the next look at the drives says so
            let Some(Scanned { snap, grew }) = done else {
                return;
            };
            // keep the place by name: folders reorder when sizes change
            let here = self.root.as_ref().map(|r| r.names(&self.path));
            let had = self.root.is_some();
            self.path = here.map(|h| snap.root.find(&h)).unwrap_or_default();
            self.take(snap);
            self.grew = grew;
            self.zoom = None;
            if had {
                self.fade_from = Some(now);
            }
        }
    }

    /// Go somewhere new; the place left goes on the ‹ history.
    fn go(&mut self, path: Vec<usize>) {
        let Some(root) = &self.root else { return };
        if path == self.path {
            return;
        }
        self.back.push(root.names(&self.path));
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
        self.forward.clear();
        self.path = path;
        self.more = 0;
        self.picked.clear();
    }

    fn go_back(&mut self, now: f64) {
        if self.more > 0 {
            self.more -= 1;
            self.fade_from = Some(now);
            return;
        }
        let Some(root) = &self.root else { return };
        if let Some(n) = self.back.pop() {
            self.forward.push(root.names(&self.path));
            self.path = root.find(&n);
            self.zoom = None;
            self.fade_from = Some(now);
            self.picked.clear();
        }
    }

    fn go_forward(&mut self, now: f64) {
        let Some(root) = &self.root else { return };
        if let Some(n) = self.forward.pop() {
            self.back.push(root.names(&self.path));
            self.path = root.find(&n);
            self.more = 0;
            self.zoom = None;
            self.fade_from = Some(now);
            self.picked.clear();
        }
    }

    fn go_up(&mut self, now: f64) {
        if self.more > 0 {
            return self.go_back(now);
        }
        let Some(root) = &self.root else { return };
        if self.path.is_empty() {
            return;
        }
        let up = disk::up(root, &self.path);
        self.go(up);
        self.zoom = None;
        self.fade_from = Some(now);
    }

    /// Used space the walk could not see (system files, no access).
    fn system_bytes(&self) -> u64 {
        // both from the same moment: today's space beside an old map would make this up
        let used = self.scanned_space.1.saturating_sub(self.scanned_space.0);
        let seen = self.root.as_ref().map_or(0, |r| r.size);
        let gap = used.saturating_sub(seen);
        // under 0.5% is rounding and timing, not a block worth showing
        if gap * 200 > used { gap } else { 0 }
    }

    fn full_path(&self, extra: Option<&str>) -> String {
        let mut p = format!("{}\\", self.letter());
        if let Some(root) = &self.root {
            for n in root.names(&self.path) {
                p.push_str(&n);
                p.push('\\');
            }
        }
        match extra {
            Some(e) => p.push_str(e),
            None if !self.path.is_empty() => {
                p.pop();
            }
            None => {}
        }
        p
    }
}

fn to_egui(r: treemap::Rect) -> Rect {
    Rect::from_min_size(pos2(r.x, r.y), vec2(r.w, r.h))
}

fn to_tm(r: Rect) -> treemap::Rect {
    treemap::Rect {
        x: r.left(),
        y: r.top(),
        w: r.width(),
        h: r.height(),
    }
}

fn layout(blocks: &[Block], area: Rect) -> Vec<Rect> {
    let values: Vec<f64> = blocks.iter().map(|b| b.bytes as f64).collect();
    treemap::squarify(&values, to_tm(area))
        .into_iter()
        .map(to_egui)
        .collect()
}

/// One colour per block, biggest first. A name always asks for the same hue, so a folder keeps
/// its colour when sizes change; when a bigger neighbour has that hue, it takes the next free one.
fn colors(blocks: &[Block]) -> Vec<Color32> {
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(blocks[i].bytes));
    let mut out = vec![WINDOWS; blocks.len()];
    let mut used = [0_u32; HUES.len()];
    for i in order {
        let b = &blocks[i];
        if b.kind == BlockKind::System {
            continue;
        }
        if b.name.is_empty() {
            out[i] = Color32::from_rgb(0x3A, 0x36, 0x3C);
            continue;
        }
        // FNV-1a
        let h = b.name.bytes().fold(0x811C_9DC5_u32, |h, c| {
            (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
        });
        let first = (h ^ (h >> 15)) as usize % HUES.len();
        let hue = (0..HUES.len())
            .map(|k| (first + k) % HUES.len())
            .min_by_key(|&k| used[k])
            .unwrap_or(first);
        // the second round of hues is a shade darker
        let shade = if used[hue] % 2 == 0 { 0.22 } else { 0.42 };
        used[hue] += 1;
        out[i] = mix(HUES[hue], BG, shade);
    }
    out
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let st = &mut app.disk;
    st.poll(&ctx);
    if app.drives.poll(&ctx) {
        st.sync(&ctx, &app.drives.drives);
    }
    if st.home || st.drive.is_none() {
        super::drives::show(app, ui);
        return;
    }

    // header: title, when it was read, rescan, drives
    // the free figure lives here: the map below fills its panel
    let (free, total) = st.space();
    let chip = format!("{} free of {}", fmt_bytes(free), fmt_bytes(total));
    ui.horizontal(|ui| {
        page_title(ui, "Disk", Some((&chip, REST)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, "Scan again", Tone::Quiet, st.progress.is_none()).clicked() {
                st.rescan(&ctx, true);
            }
            let all = &app.drives.drives;
            if (2..=5).contains(&all.len()) {
                ui.add_space(8.0);
                let names: Vec<&str> = all.iter().map(|d| d.root.as_str()).collect();
                let sel = names.iter().position(|n| *n == st.letter()).unwrap_or(0);
                if let Some(i) = segmented(ui, &names, sel) {
                    st.open(&ctx, &all[i]);
                }
            }
            ui.add_space(10.0);
            if let Some(p) = &st.progress
                && st.root.is_some()
            {
                // an outdated map says it above the blocks
                if !st.outdated() {
                    ui.label(dim(updating(st, p)).size(12.5));
                }
            } else if st.root.is_some() && st.scanned_at > 0 {
                ui.label(
                    dim(format!(
                        "Read {}",
                        disk::ago(now_secs().saturating_sub(st.scanned_at))
                    ))
                    .size(12.5),
                );
            }
        });
    });
    ui.add_space(14.0);

    let Some(root) = st.root.clone() else {
        if let Some(p) = st.progress.clone() {
            scanning(ui, st, &p);
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        return;
    };
    if st.progress.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    if root.at(&st.path).is_none() {
        st.path.clear();
    }

    let side_w = side_width(ui.available_width(), 300.0);
    let avail = ui.available_size();
    // allocate_ui leaves item_spacing after the map, and add_space puts the gap on top
    let map_w = avail.x - side_w - 16.0 - ui.spacing().item_spacing.x;
    // a few px short of the page, so it never grows a scrollbar
    let height = (avail.y - 12.0).max(420.0);
    let mut hovered: Option<Block> = None;
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(map_w, height), |ui| {
            card(ui, |ui| {
                ui.set_min_height(height - 40.0);
                hovered = map(ui, app, &root);
            });
        });
        ui.add_space(16.0);
        ui.allocate_ui(vec2(side_w, height), |ui| {
            ui.vertical(|ui| {
                selection_card(ui, app);
                side_panel(ui, app, &root, hovered.as_ref());
            });
        });
    });
    confirm_modal(&ctx, app);
}

/// "Updating… 40%"; a refresh from the journal is too quick to count.
fn updating(st: &DiskState, p: &Progress) -> String {
    if !p.full.load(Ordering::Relaxed) {
        return "Updating…".into();
    }
    let used = st.drive.as_ref().map_or(1, |d| d.used()).max(1);
    let frac = p.bytes.load(Ordering::Relaxed) as f64 / used as f64;
    format!("Updating… {:.0}%", (frac * 100.0).min(99.0))
}

fn scanning(ui: &mut Ui, st: &DiskState, p: &Progress) {
    card(ui, |ui| {
        ui.add_space(24.0);
        let files = p.files.load(Ordering::Relaxed);
        let bytes = p.bytes.load(Ordering::Relaxed);
        let used = st.drive.as_ref().map_or(1, |d| d.used()).max(1);
        let frac = (bytes as f64 / used as f64).clamp(0.0, 0.99) as f32;
        ui.label(
            RichText::new(format!("Reading {}", st.letter()))
                .size(18.0)
                .family(semibold()),
        );
        ui.add_space(4.0);
        ui.label(dim(format!(
            "{} files · {} of {} so far. Next time the map is there at once.",
            group_digits(files),
            fmt_bytes(bytes),
            fmt_bytes(used)
        )));
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        ui.painter().rect_filled(r, 3.0, BORDER);
        let shown = ui
            .ctx()
            .animate_value_with_time(ui.scope_id().with("scan-bar"), frac, 0.25);
        ui.painter().rect_filled(
            Rect::from_min_size(r.min, vec2(r.width() * shown, 6.0)),
            3.0,
            ACCENT,
        );
        ui.add_space(24.0);
    });
}

/// A small round ‹ or › button.
fn nav_button(ui: &mut Ui, back: bool, enabled: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let hot = enabled && resp.hovered();
    let p = ui.painter();
    if hot {
        p.rect_filled(r, 13.0, SURFACE_HI);
    }
    let c = if !enabled {
        BORDER_HI
    } else if hot {
        TEXT
    } else {
        DIM
    };
    let (cx, cy) = (r.center().x, r.center().y);
    let dx = if back { 2.5 } else { -2.5 };
    let s = Stroke::new(1.8, c);
    p.line_segment([pos2(cx + dx, cy - 5.0), pos2(cx - dx, cy)], s);
    p.line_segment([pos2(cx - dx, cy), pos2(cx + dx, cy + 5.0)], s);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked()
    } else {
        false
    }
}

/// The first breadcrumb that is shown: 0 when all fit, else the earliest one that fits after
/// "…". The folder you are in always shows.
fn first_crumb(widths: &[f32], sep: f32, dots: f32, room: f32) -> usize {
    let last = widths.len().saturating_sub(1);
    (0..last)
        .find(|&k| {
            let shown = widths[k..].iter().sum::<f32>() + sep * (last - k) as f32;
            shown + if k > 0 { dots + sep } else { 0.0 } <= room
        })
        .unwrap_or(last)
}

/// "This PC › C: › Users › …". Too long for its room, it is cut from the left: "…" stands for
/// the upper folders (hover shows the whole path, a click goes to the nearest hidden one).
fn breadcrumb(ui: &mut Ui, st: &mut DiskState, root: &Dir, now: f64) {
    ui.spacing_mut().item_spacing.x = 6.0;
    // (name, how deep in the path); "This PC" leads to the list of drives
    let mut crumbs: Vec<(String, Option<usize>)> =
        vec![("This PC".into(), None), (st.letter().to_string(), Some(0))];
    let mut d: &Dir = root;
    for (n, &i) in st.path.iter().enumerate() {
        if let Some(c) = d.dirs.get(i) {
            crumbs.push((c.name.to_string(), Some(n + 1)));
            d = c;
        }
    }
    if st.more > 0 {
        crumbs.push(("small items".into(), None));
    }
    let last = crumbs.len() - 1;
    let width = |text: &str, family: FontFamily| {
        let font = FontId::new(13.0, family);
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, TEXT)
            .size()
            .x
    };
    let widths: Vec<f32> = crumbs
        .iter()
        .enumerate()
        .map(|(k, (name, _))| {
            let family = if k == last {
                semibold()
            } else {
                FontFamily::Proportional
            };
            width(name, family)
        })
        .collect();
    let arrow = width("›", FontFamily::Proportional) + 12.0;
    let dots = width("…", FontFamily::Proportional);
    let first = first_crumb(&widths, arrow, dots, ui.available_width());

    let sep = |ui: &mut Ui| ui.label(RichText::new("›").size(13.0).color(FAINT));
    let mut to = None;
    if first > 0 {
        let text = RichText::new("…").size(13.0).color(DIM);
        let r = ui
            .add(egui::Label::new(text).sense(Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(st.full_path(None));
        if r.clicked() {
            match crumbs[first - 1].1 {
                Some(depth) => to = Some(depth),
                None => st.home = true,
            }
        }
        sep(ui);
    }
    for (k, (name, depth)) in crumbs.into_iter().enumerate().skip(first) {
        if k > first {
            sep(ui);
        }
        let here = k == last;
        let text = RichText::new(name)
            .size(13.0)
            .family(if here {
                semibold()
            } else {
                FontFamily::Proportional
            })
            .color(if here { TEXT } else { DIM });
        if here {
            ui.add(egui::Label::new(text).truncate());
        } else {
            let r = ui.add(egui::Label::new(text).sense(Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                match depth {
                    Some(_) => to = depth,
                    None => st.home = true,
                }
            }
        }
    }
    if let Some(depth) = to {
        let path = st.path[..depth].to_vec();
        st.more = 0;
        st.go(path);
        st.zoom = None;
        st.fade_from = Some(now);
    }
}

/// Back/forward, breadcrumb, mode switch and the map. Returns the block under the pointer.
fn map(ui: &mut Ui, app: &mut App, root: &Arc<Dir>) -> Option<Block> {
    let now = ui.input(|i| i.time);
    let mode = app.cfg.disk_delete;
    let st = &mut app.disk;

    // the mouse's back/forward buttons, Alt+←/→ and Backspace move through history
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    let (back_in, fwd_in) = ui.input(|i| {
        (
            i.pointer.button_pressed(egui::PointerButton::Extra1)
                || (!typing && i.key_pressed(egui::Key::Backspace))
                || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
            i.pointer.button_pressed(egui::PointerButton::Extra2)
                || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
        )
    });
    if back_in && st.confirm.is_none() {
        st.go_back(now);
    }
    if fwd_in && st.confirm.is_none() {
        st.go_forward(now);
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let can_go_back = st.more > 0 || !st.back.is_empty();
        if nav_button(ui, true, can_go_back, "Back (Backspace)") {
            st.go_back(now);
        }
        if nav_button(ui, false, !st.forward.is_empty(), "Forward") {
            st.go_forward(now);
        }
        ui.add_space(6.0);
        // the switch takes its room first; the breadcrumb gets what is left
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let views = ["Blocks", "All levels", "Biggest files"];
            if let Some(i) = segmented(ui, &views, st.view as usize) {
                st.view = [View::Blocks, View::AllLevels, View::Files][i];
                st.more = 0;
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                breadcrumb(ui, st, root, now);
            });
        });
    });
    ui.add_space(12.0);
    let outdated = st.outdated();
    if outdated && let Some(p) = &st.progress {
        let when = disk::ago(now_secs().saturating_sub(st.scanned_at));
        ui.label(
            RichText::new(format!("Old map, read {when}. {}", updating(st, p)))
                .size(12.5)
                .family(medium())
                .color(WARN),
        );
        ui.add_space(8.0);
    }
    if st.view == View::Files {
        files_list(ui, st, root, mode);
        return None;
    }
    let all_levels = st.view == View::AllLevels;

    let area = ui.available_rect_before_wrap();
    let area = Rect::from_min_size(
        area.min,
        vec2(area.width(), (area.height() - 4.0).max(200.0)),
    );
    // empty space under the blocks: a click there goes up one level
    let bg = ui.allocate_rect(area, Sense::click());
    let dir = root.at(&st.path)?;
    let at_top = st.path.is_empty();
    let system = if at_top { st.system_bytes() } else { 0 };
    let blocks = disk::blocks_in(dir, system, st.more);
    let fills = colors(&blocks);

    let mut blocks_rect = area;
    // stepping inside: the new level grows out of the clicked block
    if let Some((from, t0)) = st.zoom {
        let t = ((now - t0) / ZOOM_SECS).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - t).powi(3);
        blocks_rect = Rect::from_min_max(
            from.min.lerp(blocks_rect.min, e),
            from.max.lerp(blocks_rect.max, e),
        );
        if t >= 1.0 {
            st.zoom = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
    // after back, up or a fresh scan, the blocks settle in instead of jumping
    let settle = match st.fade_from {
        Some(t0) => {
            let t = ((now - t0) / FADE_SECS).clamp(0.0, 1.0) as f32;
            if t >= 1.0 {
                st.fade_from = None;
            } else {
                ui.ctx().request_repaint();
            }
            1.0 - (1.0 - t).powi(2)
        }
        None => 1.0,
    };

    let rects = layout(&blocks, blocks_rect);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over = pointer
        .filter(|_| st.confirm.is_none())
        .and_then(|p| rects.iter().position(|r| r.contains(p)));
    let any_hover =
        ui.ctx()
            .animate_bool_with_time(ui.scope_id().with("disk-any"), over.is_some(), 0.12);
    let ctrl = ui.input(|i| i.modifiers.command);
    let no_bin = st.no_bin();
    let mut open = None;
    let mut to_clean = false;
    let mut ask: Option<(Vec<(String, u64)>, How)> = None;
    let places = st.places();
    for (i, (b, r)) in blocks.iter().zip(&rects).enumerate() {
        let r = r.shrink(1.5);
        if r.width() < 1.0 || r.height() < 1.0 {
            continue;
        }
        let id = ui
            .scope_id()
            .with(("blk", st.path.len(), i, b.label.as_str()));
        let bin = disk::is_recycle_bin(&b.name);
        let resp = ui.interact(r, id, Sense::click());
        let opens = matches!(b.kind, BlockKind::Dir(_) | BlockKind::More);
        let full = match b.kind {
            BlockKind::Dir(_) | BlockKind::File => Some(st.full_path(Some(&b.name))),
            _ => None,
        };
        let refusal = full
            .as_ref()
            .and_then(|p| crate::engine::clean::disk_refusal(std::path::Path::new(p), &places));
        if opens || full.is_some() {
            resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let mine = over == Some(i);
        let picked = full.as_ref().is_some_and(|p| st.picked.contains_key(p));
        let mut fill = fills[i];
        if outdated {
            fill = mix(fill, BG, 0.5);
        }
        if !mine && !all_levels {
            fill = mix(fill, BG, 0.28 * any_hover);
        }
        if settle < 1.0 {
            fill = mix(BG, fill, 0.35 + 0.65 * settle);
        }
        let p = ui.painter();
        p.rect(r, 6.0, fill, Stroke::NONE, StrokeKind::Inside);

        // "All levels": every folder shows its own blocks under a small name tag
        let mut drew_children = false;
        if all_levels
            && let BlockKind::Dir(di) = b.kind
            && r.width() > 40.0
            && r.height() > 40.0
            && let Some(child) = dir.dirs.get(di)
        {
            drew_children = children(ui, r, b, child, fill);
        }
        let shown_whole = if drew_children {
            true
        } else {
            block_label(ui, r, b)
        };
        if mine || picked {
            let (w, c) = if picked {
                (2.0, ACCENT)
            } else {
                (1.5, mix(fill, TEXT, 0.6))
            };
            ui.painter().rect(
                r,
                6.0,
                Color32::TRANSPARENT,
                Stroke::new(w, c),
                StrokeKind::Inside,
            );
        }
        if !shown_whole {
            resp.clone()
                .on_hover_text(format!("{}\n{}", b.label, fmt_bytes(b.bytes)));
        }
        if resp.clicked() {
            match (&full, ctrl) {
                // Ctrl+click: add to or take from the selection
                (Some(path), true) if refusal.is_none() => {
                    if st.picked.remove(path).is_none() {
                        st.picked.insert(path.clone(), b.bytes);
                    }
                }
                (_, false) if bin => to_clean = true,
                (_, false) if opens => open = Some((i, r)),
                // a file cannot be opened: a click selects it
                (Some(path), false) if refusal.is_none() => {
                    let only = st.picked.len() == 1 && st.picked.contains_key(path);
                    st.picked.clear();
                    if !only {
                        st.picked.insert(path.clone(), b.bytes);
                    }
                }
                _ => {}
            }
        }
        if let Some(path) = full {
            let is_file = b.kind == BlockKind::File;
            if let Some(how) = item_menu(&resp, &path, is_file, refusal, no_bin) {
                ask = Some((vec![(path, b.bytes)], how));
            }
        }
    }
    if let Some((items, how)) = ask {
        st.request(ui.ctx(), items, how, mode);
    }
    if let Some((i, r)) = open
        && blocks[i].kind == BlockKind::More
    {
        st.more += 1;
        st.zoom = Some((r, now));
        st.fade_from = None;
        ui.ctx().request_repaint();
    } else if let Some((i, r)) = open
        && let BlockKind::Dir(di) = blocks[i].kind
    {
        let mut to = st.path.clone();
        to.push(di);
        if let Some(d) = dir.dirs.get(di) {
            to.extend(disk::through_single(d).0);
        }
        st.go(to);
        st.zoom = Some((r, now));
        st.fade_from = None;
        ui.ctx().request_repaint();
    } else if bg.clicked() && over.is_none() && !ctrl {
        st.go_up(now);
    }
    if to_clean {
        app.page = super::Page::Clean;
    }
    over.map(|i| blocks[i].clone())
}

/// Right-click on a file or folder. Returns how to delete it, when that was picked.
fn item_menu(
    resp: &egui::Response,
    path: &str,
    is_file: bool,
    refusal: Option<&str>,
    no_bin: bool,
) -> Option<How> {
    let mut how = None;
    resp.context_menu(|ui| {
        ui.set_min_width(210.0);
        if ui.button("Open in File Explorer").clicked() {
            open_in_explorer(path, is_file);
            ui.close();
        }
        ui.separator();
        let ok = refusal.is_none();
        if !no_bin
            && ui
                .add_enabled(ok, egui::Button::new("Move to Recycle Bin"))
                .clicked()
        {
            how = Some(How::RecycleBin);
            ui.close();
        }
        let forever = egui::Button::new(RichText::new("Delete permanently…").color(DANGER));
        if ui.add_enabled(ok, forever).clicked() {
            how = Some(How::Forever);
            ui.close();
        }
        if let Some(why) = refusal {
            ui.label(RichText::new(why).size(11.5).color(FAINT));
        }
    });
    how
}

/// "Biggest files": the biggest ones in the folder you are in and below it. Click to select,
/// double-click to show in File Explorer, right-click for more.
fn files_list(ui: &mut Ui, st: &mut DiskState, root: &Arc<Dir>, mode: DiskDelete) {
    let key = Arc::as_ptr(root);
    if st
        .files
        .as_ref()
        .is_none_or(|f| f.0 != key || f.1 != st.path)
    {
        let places = st.places();
        let here = st.full_path(None);
        let here = here.trim_end_matches('\\');
        let rows = root
            .at(&st.path)
            .map(|d| disk::biggest(d, FILE_ROWS))
            .unwrap_or_default()
            .into_iter()
            .map(|(mut names, bytes)| {
                let path = format!("{here}\\{}", names.join("\\"));
                let real = names.pop().unwrap_or_default();
                FileRow {
                    name: disk::plain_name(&real).map_or(real, |n| n.0.into()),
                    folder: match names.join(" › ") {
                        f if f.is_empty() => here.to_string(),
                        f => f,
                    },
                    refusal: crate::engine::clean::disk_refusal(
                        std::path::Path::new(&path),
                        &places,
                    ),
                    path,
                    bytes,
                }
            })
            .collect();
        st.files = Some((key, st.path.clone(), rows));
    }
    let rows = st.files.take();
    let list: &[FileRow] = rows.as_ref().map_or(&[], |f| &f.2);
    if list.is_empty() {
        ui.add_space(24.0);
        ui.label(dim("No file here is over 16 MB."));
    }
    let top = list.first().map_or(1, |f| f.bytes).max(1);
    let no_bin = st.no_bin();
    let mut ask = None;
    const ROW: f32 = 46.0;
    egui::ScrollArea::vertical()
        .id_salt(("disk-files", &st.path))
        .auto_shrink([false, false])
        .show_rows(ui, ROW, list.len(), |ui, range| {
            for f in &list[range] {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let picked = st.picked.contains_key(&f.path);
                let r = r.shrink2(vec2(2.0, 1.0));
                let p = ui.painter();
                if picked || resp.hovered() || resp.has_focus() {
                    p.rect_filled(r, 8.0, SURFACE_HI);
                }
                if picked {
                    p.rect_stroke(r, 8.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                }
                // how it compares with the biggest, under the size
                let right = r.right() - 12.0;
                let size_w = 84.0;
                p.text(
                    pos2(right, r.top() + 7.0),
                    Align2::RIGHT_TOP,
                    fmt_bytes(f.bytes),
                    FontId::new(12.5, semibold()),
                    TEXT,
                );
                let bar = Rect::from_min_max(
                    pos2(right - size_w, r.bottom() - 12.0),
                    pos2(right, r.bottom() - 9.0),
                );
                p.rect_filled(bar, 1.5, BORDER);
                let share = (f.bytes as f64 / top as f64) as f32;
                let mut full = bar;
                full.set_left(bar.right() - (bar.width() * share).max(2.0));
                p.rect_filled(full, 1.5, ACCENT);
                let w = r.width() - size_w - 40.0;
                let name = elide(ui, &f.name, FontId::new(13.0, medium()), w, TEXT);
                let at = elide(
                    ui,
                    &f.folder,
                    FontId::new(11.5, FontFamily::Proportional),
                    w,
                    DIM,
                );
                p.galley(r.min + vec2(12.0, 5.0), name, TEXT);
                p.galley(r.min + vec2(12.0, 24.0), at, DIM);
                let resp = resp.on_hover_text(&f.path);
                if resp.double_clicked() {
                    open_in_explorer(&f.path, true);
                } else if resp.clicked()
                    && f.refusal.is_none()
                    && st.picked.remove(&f.path).is_none()
                {
                    st.picked.insert(f.path.clone(), f.bytes);
                }
                if let Some(how) = item_menu(&resp, &f.path, true, f.refusal, no_bin) {
                    ask = Some((vec![(f.path.clone(), f.bytes)], how));
                }
            }
        });
    st.files = rows;
    if let Some((items, how)) = ask {
        st.request(ui.ctx(), items, how, mode);
    }
}

/// A folder's own blocks inside its block, under a name tag. False when it has nothing to show.
fn children(ui: &Ui, r: Rect, b: &Block, child: &Dir, fill: Color32) -> bool {
    let (skip, child) = disk::through_single(child);
    let kids = disk::blocks(child, 0);
    if kids.len() < 2 {
        return false;
    }
    let p = ui.painter();
    let inner = Rect::from_min_max(pos2(r.left() + 4.0, r.top() + 24.0), r.max - vec2(4.0, 4.0));
    for (j, (kb, kr)) in kids.iter().zip(layout(&kids, inner)).enumerate() {
        let kr = kr.shrink(0.75);
        if kr.width() < 1.0 || kr.height() < 1.0 {
            continue;
        }
        let step = [0.10, 0.22, 0.04, 0.30, 0.16][j % 5];
        let kc = match kb.kind {
            BlockKind::Loose | BlockKind::More => mix(fill, BG, 0.45),
            // darker steps mostly; light ones stay subtle so text keeps contrast
            _ if j % 2 == 0 => mix(fill, BG, step),
            _ => mix(fill, TEXT, step * 0.35),
        };
        p.rect(kr, 4.0, kc, Stroke::NONE, StrokeKind::Inside);
        small_label(ui, kr, kb);
    }
    let tag = if skip.is_empty() {
        format!("{} · {}", b.label, fmt_bytes(b.bytes))
    } else {
        format!("{} › {} · {}", b.label, child.name, fmt_bytes(b.bytes))
    };
    if let Some(g) = fit(
        ui,
        &tag,
        FontId::new(11.5, semibold()),
        r.width() - 20.0,
        TEXT,
    ) {
        let tr = Rect::from_min_size(r.min + vec2(4.0, 3.0), g.size() + vec2(12.0, 6.0));
        p.rect(
            tr,
            CornerRadius::same(5),
            mix(fill, BG, 0.35),
            Stroke::NONE,
            StrokeKind::Inside,
        );
        p.galley(tr.min + vec2(6.0, 3.0), g, TEXT);
    }
    true
}

/// One line inside a child block of "All levels", only when at least 4 letters fit.
fn small_label(ui: &Ui, r: Rect, b: &Block) {
    if r.height() < 18.0 {
        return;
    }
    if let Some(g) = fit(
        ui,
        &b.label,
        FontId::new(11.0, medium()),
        r.width() - 10.0,
        TEXT,
    ) {
        ui.painter().galley(r.min + vec2(5.0, 4.0), g, TEXT);
    }
}

/// Name and size inside a block, only as much as reads well: a name shows only when at least
/// 4 letters of it fit, the size only when there is room under it. True when the block shows
/// its whole name and size (no tooltip needed).
fn block_label(ui: &Ui, r: Rect, b: &Block) -> bool {
    let w = r.width() - 16.0;
    if w < 24.0 || r.height() < 22.0 {
        return false;
    }
    let p = ui.painter();
    let size = fmt_bytes(b.bytes);
    let name_font = FontId::new(12.5, semibold());
    let size_font = FontId::new(11.5, medium());
    if r.height() >= 46.0 {
        let Some(g) = fit(ui, &b.label, name_font, w, TEXT) else {
            return false;
        };
        let whole_name = g.text() == b.label;
        p.galley(r.min + vec2(8.0, 7.0), g, TEXT);
        let s = ui.painter().layout_no_wrap(size, size_font, DIM);
        if s.size().x <= w {
            p.galley(r.min + vec2(8.0, 25.0), s, DIM);
            return whole_name;
        }
        return false;
    }
    // a short block: "name · size" on one line when it all fits, else just the name
    let line = format!("{} · {}", b.label, size);
    let one = ui
        .painter()
        .layout_no_wrap(line, FontId::new(11.5, medium()), TEXT);
    let (g, whole) = if one.size().x <= w {
        (one, true)
    } else {
        match fit(ui, &b.label, FontId::new(11.5, medium()), w, TEXT) {
            Some(g) => (g, false),
            None => return false,
        }
    };
    let y = r.center().y - g.size().y / 2.0;
    p.galley(pos2(r.left() + 8.0, y), g, TEXT);
    whole
}

/// What is under the pointer, or else the folder you are in, with the way to delete it.
fn side_panel(ui: &mut Ui, app: &mut App, root: &Arc<Dir>, hovered: Option<&Block>) {
    let ctx = ui.ctx().clone();
    let mode = app.cfg.disk_delete;
    let st = &mut app.disk;
    let Some(here) = root.at(&st.path) else {
        return;
    };
    let mut ask: Option<How> = None;
    let mut go_to: Option<Vec<String>> = None;
    let no_bin = st.no_bin();
    let places = st.places();
    card(ui, |ui| {
        let (name, bytes, files, inner): (String, u64, Option<u64>, Option<&Dir>) = match hovered {
            Some(b) => match b.kind {
                BlockKind::Dir(i) => {
                    let d = &here.dirs[i];
                    (b.label.clone(), b.bytes, Some(d.files), Some(d))
                }
                _ => (b.label.clone(), b.bytes, None, None),
            },
            None => (
                if st.path.is_empty() {
                    st.drive.as_ref().map(Drive::title).unwrap_or_default()
                } else {
                    here.name.to_string()
                },
                if st.path.is_empty() {
                    here.size + st.system_bytes()
                } else {
                    here.size
                },
                Some(here.files),
                Some(here),
            ),
        };
        eyebrow(
            ui,
            if hovered.is_some() {
                "Pointing at"
            } else {
                "You are in"
            },
        );
        ui.add_space(2.0);
        let g = elide(
            ui,
            &name,
            FontId::new(16.0, semibold()),
            ui.available_width(),
            TEXT,
        );
        let cut = g.text() != name;
        let r = ui.label(g);
        if cut {
            r.on_hover_text(&name);
        }
        ui.add_space(6.0);
        let (v, u) = fmt_bytes(bytes)
            .split_once(' ')
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .unwrap_or_default();
        big_number(ui, &v, &u, 34.0);
        let total = st.space().1.max(1);
        let mut facts = format!(
            "{:.1}% of {}",
            bytes as f64 * 100.0 / total as f64,
            st.letter()
        );
        if let Some(f) = files {
            facts.push_str(&format!(" · {} files", group_digits(f)));
        }
        ui.label(dim(facts).size(12.5));
        if let Some(b) = hovered {
            ui.add_space(4.0);
            let hint = match b.kind {
                _ if let Some((_, what)) = disk::plain_name(&b.name) => what,
                BlockKind::Dir(_) => {
                    "Click to open. Right-click to delete it or show it in File Explorer."
                }
                BlockKind::File => "One file. Click to select it, right-click for more.",
                BlockKind::Loose => "Files too small to draw one by one, added up.",
                BlockKind::More => {
                    "Many small items, added up so the map stays readable. Click to open them."
                }
                BlockKind::System => {
                    "Used space Rustle cannot read: the page file, restore points and files of other accounts."
                }
            };
            ui.label(RichText::new(hint).size(12.0).color(FAINT));
        }
        if let Some(d) = inner {
            let kids = disk::blocks(d, 0);
            let grew: &[Growth] = match &st.grew {
                Some((_, g)) if hovered.is_none() && st.path.is_empty() => g,
                _ => &[],
            };
            if !kids.is_empty() {
                ui.add_space(16.0);
                eyebrow(ui, "Biggest inside");
                ui.add_space(6.0);
                let top = kids.first().map_or(1, |k| k.bytes).max(1);
                // what grew needs the room more than the fifth and sixth folder do
                let rows = if grew.is_empty() { 6 } else { 4 };
                for (k, c) in kids.iter().zip(colors(&kids)).take(rows) {
                    let (row, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    let p = ui.painter();

                    let name = elide(
                        ui,
                        &k.label,
                        FontId::new(12.5, FontFamily::Proportional),
                        row.width() - 80.0,
                        TEXT,
                    );
                    if name.text() != k.label {
                        resp.on_hover_text(&k.label);
                    }
                    p.galley(pos2(row.left(), row.top() + 2.0), name, TEXT);
                    p.text(
                        pos2(row.right(), row.top() + 2.0),
                        Align2::RIGHT_TOP,
                        fmt_bytes(k.bytes),
                        FontId::new(12.0, medium()),
                        DIM,
                    );
                    let bar = Rect::from_min_size(
                        pos2(row.left(), row.bottom() - 6.0),
                        vec2(row.width(), 3.0),
                    );
                    p.rect_filled(bar, 1.5, BORDER);
                    let w = (k.bytes as f64 / top as f64) as f32 * bar.width();
                    p.rect_filled(Rect::from_min_size(bar.min, vec2(w.max(2.0), 3.0)), 1.5, c);
                }
            }
            if let Some((since, _)) = &st.grew
                && !grew.is_empty()
            {
                ui.add_space(16.0);
                let when = disk::ago(now_secs().saturating_sub(*since));
                eyebrow(ui, &format!("Grew since the scan {when}"));
                ui.add_space(6.0);
                for g in grew {
                    if growth_row(ui, st.letter(), g) {
                        go_to = Some(g.path.clone());
                    }
                }
            }
        }
        ui.add_space(14.0);
        let path = st.full_path(None);
        if button(ui, "Open in File Explorer", Tone::Quiet, true).clicked() {
            open_in_explorer(&path, false);
        }
        // the folder you are in can go from here; a pointed-at block cannot (the pointer
        // leaves it on the way), so it uses right-click instead
        if hovered.is_none() && !st.path.is_empty() && st.deleting.is_none() {
            let refusal = crate::engine::clean::disk_refusal(std::path::Path::new(&path), &places);
            ui.add_space(10.0);
            match refusal {
                Some(why) => {
                    ui.label(RichText::new(why).size(11.5).color(FAINT));
                }
                None => {
                    if no_bin {
                        ui.label(RichText::new(NO_BIN).size(11.5).color(FAINT));
                    } else if button(ui, "Move this folder to the Recycle Bin", Tone::Quiet, true)
                        .clicked()
                    {
                        ask = Some(How::RecycleBin);
                    }
                    ui.add_space(6.0);
                    if mode == DiskDelete::Forever && !no_bin {
                        if button(ui, "Delete this folder for good", Tone::Danger, true).clicked() {
                            ask = Some(How::Forever);
                        }
                    } else if hold_button(
                        ui,
                        &format!("Hold to delete for good · {}", fmt_bytes(here.size)),
                        &mut st.side_held,
                        true,
                    ) {
                        // the hold was the confirmation
                        ask = Some(How::Forever);
                    }
                }
            }
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!(
                "Read in {:.1} s · scans only read, nothing moves until you delete",
                st.took
            ))
            .size(11.5)
            .color(FAINT),
        );
    });
    if let Some(names) = go_to {
        let to = root.find(&names);
        st.go(to);
        st.zoom = None;
        st.fade_from = Some(ctx.input(|i| i.time));
    }
    if let Some(how) = ask {
        let item = (st.full_path(None), here.size);
        // a folder deleted while you are in it: step out first
        let now = ctx.input(|i| i.time);
        st.go_up(now);
        if how == How::Forever {
            st.delete(&ctx, vec![item], How::Forever);
        } else {
            st.request(&ctx, vec![item], how, mode);
        }
    }
}

const NO_BIN: &str =
    "USB sticks and memory cards have no Recycle Bin: what you delete here is gone for good.";

/// "D: › Games › Steam   +12.0 GB". True when clicked.
fn growth_row(ui: &mut Ui, letter: &str, g: &Growth) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let on = resp.hovered() || resp.has_focus();
    let size = ui.painter().layout_no_wrap(
        format!("+{}", fmt_bytes(g.bytes)),
        FontId::new(12.0, semibold()),
        ACCENT,
    );
    // the last two names say the most; the whole path is in the tooltip
    let tail = g.path[g.path.len().saturating_sub(2)..].join(" › ");
    let name = elide(
        ui,
        &tail,
        FontId::new(12.5, FontFamily::Proportional),
        r.width() - size.size().x - 12.0,
        if on { TEXT } else { DIM },
    );
    let p = ui.painter();
    p.galley(pos2(r.left(), r.top() + 3.0), name, TEXT);
    let x = r.right() - size.size().x;
    p.galley(pos2(x, r.top() + 3.0), size, ACCENT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{letter}\\{}", g.path.join("\\")))
        .clicked()
}

fn open_in_explorer(path: &str, select: bool) {
    let mut c = std::process::Command::new("explorer.exe");
    if select {
        c.arg(format!("/select,{path}"));
    } else {
        c.arg(path);
    }
    let _ = c.spawn();
}

/// While deleting: a bar. With a selection: what is in it and one Delete button that does
/// what Settings says (ask, Recycle Bin, or for good).
fn selection_card(ui: &mut Ui, app: &mut App) {
    let ctx = ui.ctx().clone();
    if let Some(prog) = app.disk.deleting.clone() {
        let (done, total) = prog.lock().map_or((0, 1), |g| *g);
        let frac = (done as f64 / total.max(1) as f64).clamp(0.0, 1.0) as f32;
        let shown = ctx.animate_value_with_time(egui::Id::unique("disk-del"), frac, 0.3);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Deleting…").size(15.0).family(semibold()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", shown * 100.0))
                            .family(medium())
                            .color(ACCENT),
                    );
                });
            });
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, 3.0, BORDER);
            ui.painter().rect_filled(
                Rect::from_min_size(r.min, vec2(r.width() * shown, 6.0)),
                3.0,
                ACCENT,
            );
            ui.add_space(6.0);
            ui.label(dim(format!("{} of {}", fmt_bytes(done), fmt_bytes(total))));
        });
        ui.add_space(12.0);
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        return;
    }
    if let Some(n) = &app.disk.note {
        ui.label(RichText::new(n).size(12.5).color(REST));
        ui.add_space(8.0);
    }
    if app.disk.picked.is_empty() {
        return;
    }
    let n = app.disk.picked.len();
    let bytes: u64 = app.disk.picked.values().sum();
    let no_bin = app.disk.no_bin();
    let mode = if no_bin {
        DiskDelete::Ask
    } else {
        app.cfg.disk_delete
    };
    card(ui, |ui| {
        eyebrow(ui, "Selected");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            big_number(ui, &fmt_bytes(bytes), "", 26.0);
            ui.label(dim(format!("{n} item{}", if n == 1 { "" } else { "s" })));
        });
        ui.add_space(6.0);
        for path in app.disk.picked.keys().take(4) {
            let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
            let g = elide(
                ui,
                name,
                FontId::new(12.5, FontFamily::Proportional),
                ui.available_width(),
                DIM,
            );
            ui.label(g).on_hover_text(path);
        }
        if n > 4 {
            ui.label(dim(format!("and {} more", n - 4)).size(12.0));
        }
        ui.add_space(10.0);
        let label = format!("Delete {n} item{}", if n == 1 { "" } else { "s" });
        let tone = if mode == DiskDelete::Forever {
            Tone::Danger
        } else {
            Tone::Primary
        };
        ui.horizontal_wrapped(|ui| {
            if button(ui, &label, tone, true).clicked() {
                let items: Vec<(String, u64)> = app
                    .disk
                    .picked
                    .iter()
                    .map(|(p, b)| (p.clone(), *b))
                    .collect();
                match mode {
                    DiskDelete::Ask => app.disk.ask(items, no_bin),
                    _ if synced_note(&items).is_some() => app.disk.ask(items, false),
                    DiskDelete::RecycleBin => app.disk.delete(&ctx, items, How::RecycleBin),
                    DiskDelete::Forever => app.disk.delete(&ctx, items, How::Forever),
                }
            }
            if button(ui, "Clear", Tone::Quiet, true).clicked() {
                app.disk.picked.clear();
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(match mode {
                _ if no_bin => NO_BIN,
                DiskDelete::Ask => {
                    "Ctrl+click blocks to add more. You choose Recycle Bin or for good."
                }
                DiskDelete::RecycleBin => {
                    "Goes to the Recycle Bin without asking. Change it in Settings."
                }
                DiskDelete::Forever => "Deletes for good without asking. Change it in Settings.",
            })
            .size(11.5)
            .color(FAINT),
        );
    });
    ui.add_space(12.0);
}

/// Recycle Bin or for good. Deleting for good is a 1.5 s hold, never a single click.
fn confirm_modal(ctx: &egui::Context, app: &mut App) {
    let Some(c) = &app.disk.confirm else { return };
    let n = c.items.len();
    let bytes: u64 = c.items.iter().map(|x| x.1).sum();
    let forever_only = c.forever_only;
    let warn = c.warn.clone();
    let first = c
        .items
        .first()
        .map(|x| x.0.rsplit('\\').next().unwrap_or(&x.0).to_string())
        .unwrap_or_default();
    let mut go: Option<How> = None;
    let mut close = false;
    egui::Modal::new(egui::Id::unique("disk-delete")).show(ctx, |ui| {
        ui.set_width(420.0);
        let what = if n == 1 {
            format!("“{first}”")
        } else {
            format!("{n} items")
        };
        ui.label(
            RichText::new(format!("Delete {what} · {}?", fmt_bytes(bytes)))
                .size(18.0)
                .family(semibold()),
        );
        ui.add_space(4.0);
        ui.label(dim(if forever_only {
            "This frees the space now and cannot be undone. Hold the button to confirm."
        } else {
            "The Recycle Bin keeps them until you empty it. Deleting for good frees the space now and cannot be undone."
        }));
        if let Some(w) = &warn {
            ui.add_space(6.0);
            ui.label(RichText::new(w).color(WARN));
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if !forever_only && button(ui, "Move to Recycle Bin", Tone::Primary, true).clicked() {
                go = Some(How::RecycleBin);
            }
            if hold_button(ui, "Hold to delete for good", &mut app.disk.held, true) {
                go = Some(How::Forever);
            }
            if button(ui, "Cancel", Tone::Quiet, true).clicked() {
                close = true;
            }
        });
        if !forever_only {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut app.disk.dont_ask);
                ui.label(dim("Don't ask again: Delete does this every time"));
            });
        }
    });
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.disk.confirm = None;
        app.disk.held = None;
        return;
    }
    if let Some(how) = go {
        if app.disk.dont_ask && !forever_only {
            app.cfg.disk_delete = match how {
                How::RecycleBin => DiskDelete::RecycleBin,
                How::Forever => DiskDelete::Forever,
            };
            app.save_cfg();
        }
        let items = app.disk.confirm.take().map(|c| c.items).unwrap_or_default();
        app.disk.delete(ctx, items, how);
    }
}

#[cfg(test)]
mod tests {
    use super::first_crumb;

    /// A drive that comes and goes, made with `subst` (no admin, no USB needed). Writes scans to
    /// %APPDATA%\Rustle, so run it alone with APPDATA pointed at a scratch folder:
    /// `APPDATA=<scratch> cargo test --release drive_that_goes_away -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn drive_that_goes_away() {
        use super::*;
        let data = crate::config::data_dir();
        assert!(
            !data.starts_with(std::env::var("USERPROFILE").unwrap() + r"\AppData\Roaming"),
            "point APPDATA at a scratch folder"
        );
        let subst = |args: &[&str]| {
            std::process::Command::new("subst")
                .args(args)
                .status()
                .is_ok_and(|s| s.success())
        };
        let letter = "R:";
        let _ = subst(&[letter, "/d"]);
        let find = || drives::list().into_iter().find(|d| d.root == letter);

        // 1. a small drive with no journal of its own: read whole, saved under its letter
        let small = std::env::temp_dir().join(format!("rustle-stick-{}", std::process::id()));
        std::fs::create_dir_all(small.join("Photos")).unwrap();
        std::fs::write(small.join(r"Photos\a.jpg"), vec![1u8; 4096]).unwrap();
        assert!(subst(&[letter, small.to_str().unwrap()]));
        let d = find().expect("R: is listed");
        println!("listed: {} kind {:?} fs {}", d.title(), d.kind, d.fs);
        assert!(
            journal::position(&d.root).is_none(),
            "no journal through subst"
        );
        let p = Progress::default();
        let fake = Some((Arc::new(Dir::default()), disk::JournalPos { id: 1, usn: 1 }));
        let s = read_drive(d.clone(), fake, &p).expect("read");
        assert!(
            p.full.load(Ordering::Relaxed),
            "no journal: the whole drive is read"
        );
        assert_eq!(s.snap.root.size, 4096);
        assert!(cache_file(&d).exists(), "saved");
        let _ = std::fs::remove_file(cache_file(&d));
        assert!(subst(&[letter, "/d"]));

        // 2. pulled out halfway through a read: nothing is saved, the map says so
        let big = std::env::var("WINDIR").unwrap();
        assert!(subst(&[letter, &big]));
        let d = find().expect("R: again");
        let p = Arc::new(Progress::default());
        let (pp, dd) = (p.clone(), d.clone());
        let t = std::thread::spawn(move || read_drive(dd, None, &pp));
        while p.files.load(Ordering::Relaxed) < 2000 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(subst(&[letter, "/d"]), "unplug");
        let out = t.join().unwrap();
        println!(
            "files read before unplug: {}",
            p.files.load(Ordering::Relaxed)
        );
        assert!(out.is_none(), "a drive that went away gives no map");
        assert!(!cache_file(&d).exists(), "and nothing is saved");
        assert!(find().is_none(), "and it is gone from the list");
        let _ = std::fs::remove_dir_all(&small);
    }

    #[test]
    fn breadcrumb_is_cut_from_the_left() {
        let widths = [50.0, 20.0, 40.0, 60.0, 45.0];
        // arrows 18, "…" 10
        assert_eq!(first_crumb(&widths, 18.0, 10.0, 400.0), 0, "all fit");
        assert_eq!(
            first_crumb(&widths, 18.0, 10.0, 220.0),
            2,
            "… › Users › x › y"
        );
        assert_eq!(first_crumb(&widths, 18.0, 10.0, 30.0), 4, "only here");
    }
}
