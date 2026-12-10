// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Disk: what fills a drive, as blocks. Each folder is one solid block; click to step inside,
//! ‹ › (or the mouse's back/forward buttons, Backspace, a click on empty space) to come back.
//! Free space wraps the used blocks as an L. The last scan is saved, so the map is there at
//! once next time and refreshes in the background.

use super::theme::*;
use super::{App, page_title};
use crate::config::DiskDelete;
use crate::engine::disk::{self, Block, BlockKind, Dir, Snapshot, fmt_bytes, group_digits};
use crate::engine::treemap;
use crate::sys::clean::{How, Outcome};
use crate::sys::scan::{self, Progress};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use std::collections::{BTreeMap, HashSet};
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

/// What a delete confirmation is about.
struct Confirm {
    items: Vec<(String, u64)>,
    /// "Delete permanently" was chosen already: only the hold button and Cancel.
    forever_only: bool,
}

/// A finished scan from the worker thread.
struct Scanned {
    root: Dir,
    at: u64,
    took: f32,
}

#[derive(Default)]
pub struct DiskState {
    drive: String,
    root: Option<Arc<Dir>>,
    /// Unix seconds when `root` was read.
    scanned_at: u64,
    /// (free, total) bytes of the drive.
    space: (u64, u64),
    progress: Option<Arc<Progress>>,
    rx: Option<Receiver<Scanned>>,
    started: Option<Instant>,
    took: f32,
    path: Vec<usize>,
    back: Vec<Vec<String>>,
    forward: Vec<Vec<String>>,
    all_levels: bool,
    /// The block clicked and when, so the next level grows out of it.
    zoom: Option<(Rect, f64)>,
    /// When the map last changed without a zoom (back, up, a fresh scan): it fades in.
    fade_from: Option<f64>,
    /// Drives whose saved scan was already looked for this session.
    tried_cache: HashSet<String>,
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

fn cache_file(drive: &str) -> PathBuf {
    let letter: String = drive
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    crate::config::data_dir().join(format!("disk-{letter}.bin"))
}

fn save_snapshot(s: &Snapshot) {
    let path = cache_file(&s.drive);
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, disk::encode(s)).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn load_snapshot(drive: &str) -> Option<Snapshot> {
    let b = std::fs::read(cache_file(drive)).ok()?;
    disk::decode(&b).filter(|s| s.drive == drive)
}

impl DiskState {
    /// Used share for the sidebar, once a map is in.
    pub fn badge(&self) -> String {
        match (&self.root, self.space) {
            (Some(_), (free, total)) if total > 0 => {
                format!("{:.0}%", (total - free) as f64 * 100.0 / total as f64)
            }
            _ if self.progress.is_some() => "…".into(),
            _ => String::new(),
        }
    }

    /// Show `drive`: the saved scan at once when there is one, and a scan in the background
    /// when there is none or it is over a day old.
    fn open(&mut self, ctx: &egui::Context, drive: &str) {
        if self.drive != drive {
            self.drive = drive.to_string();
            self.root = None;
            self.path.clear();
            self.back.clear();
            self.forward.clear();
            self.picked.clear();
        }
        self.space = drive_space(drive);
        if self.root.is_none()
            && self.tried_cache.insert(drive.to_string())
            && let Some(s) = load_snapshot(drive)
        {
            self.scanned_at = s.scanned_at;
            self.took = s.took;
            self.root = Some(Arc::new(s.root));
        }
        let stale = now_secs().saturating_sub(self.scanned_at) > STALE_SECS;
        if self.progress.is_none() && (self.root.is_none() || stale) {
            self.rescan(ctx);
        }
    }

    /// Read the drive again on a worker thread. The current map stays up meanwhile.
    fn rescan(&mut self, ctx: &egui::Context) {
        if self.progress.is_some() {
            return;
        }
        let p = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let drive = self.drive.clone();
        let (pp, c) = (p.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("disk-scan".into())
            .spawn(move || {
                let t = Instant::now();
                let root = scan::scan(&format!("{drive}\\"), &pp);
                let took = t.elapsed().as_secs_f32();
                let snap = Snapshot {
                    drive,
                    scanned_at: now_secs(),
                    took,
                    root,
                };
                save_snapshot(&snap);
                let _ = tx.send(Scanned {
                    root: snap.root,
                    at: snap.scanned_at,
                    took,
                });
                c.request_repaint();
            })
            .ok();
        self.progress = Some(p);
        self.rx = Some(rx);
        self.started = Some(Instant::now());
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
        match how {
            How::RecycleBin => self.delete(ctx, items, How::RecycleBin),
            How::Forever if mode == DiskDelete::Forever => self.delete(ctx, items, How::Forever),
            How::Forever => {
                self.confirm = Some(Confirm {
                    items,
                    forever_only: true,
                });
            }
        }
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
                    " · {} left alone (in use, protected or a repo with changes)",
                    o.skipped
                ));
            }
            if o.too_big > 0 {
                n.push_str(&super::clean::too_big_note(o.too_big));
            }
            self.note = Some(n);
            // take what is really gone out of the map now; a quiet rescan confirms it
            if let Some(root) = &mut self.root {
                let here = root.names(&self.path);
                let tree = Arc::make_mut(root);
                for p in paths.iter().filter(|p| !std::path::Path::new(p).exists()) {
                    let rel = p
                        .strip_prefix(&format!("{}\\", self.drive))
                        .unwrap_or(p.as_str());
                    let parts: Vec<&str> = rel.split('\\').filter(|s| !s.is_empty()).collect();
                    tree.remove(&parts);
                }
                self.path = tree.find(&here);
                self.fade_from = Some(now);
            }
            self.space = drive_space(&self.drive);
            self.rescan(ctx);
        }
        if let Some(s) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            // keep the place by name: folders reorder when sizes change
            let here = self.root.as_ref().map(|r| r.names(&self.path));
            let had = self.root.is_some();
            self.path = here.map(|h| s.root.find(&h)).unwrap_or_default();
            self.root = Some(Arc::new(s.root));
            self.scanned_at = s.at;
            self.took = s.took;
            self.rx = None;
            self.progress = None;
            self.zoom = None;
            self.space = drive_space(&self.drive);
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
        self.picked.clear();
    }

    fn go_back(&mut self, now: f64) {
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
            self.zoom = None;
            self.fade_from = Some(now);
            self.picked.clear();
        }
    }

    fn go_up(&mut self, now: f64) {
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
        let used = self.space.1.saturating_sub(self.space.0);
        let seen = self.root.as_ref().map_or(0, |r| r.size);
        let gap = used.saturating_sub(seen);
        // under 0.5% is rounding and timing, not a block worth showing
        if gap * 200 > used { gap } else { 0 }
    }

    fn full_path(&self, extra: Option<&str>) -> String {
        let mut p = format!("{}\\", self.drive);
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

fn drive_space(drive: &str) -> (u64, u64) {
    crate::sys::system::fixed_drives()
        .into_iter()
        .find(|d| d.0 == drive)
        .map_or((0, 0), |d| (d.1, d.2))
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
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

fn base_color(b: &Block, i: usize) -> Color32 {
    match b.kind {
        BlockKind::System => WINDOWS,
        BlockKind::Loose | BlockKind::More => Color32::from_rgb(0x3A, 0x36, 0x3C),
        _ => HUES[i % HUES.len()],
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let st = &mut app.disk;
    st.poll(&ctx);
    if st.drive.is_empty() || (st.root.is_none() && st.progress.is_none()) {
        let d = if st.drive.is_empty() {
            system_drive()
        } else {
            st.drive.clone()
        };
        st.open(&ctx, &d);
    }

    // header: title, when it was read, rescan, drives
    let used = st.space.1.saturating_sub(st.space.0);
    let chip =
        (st.space.1 > 0).then(|| format!("{} of {} used", fmt_bytes(used), fmt_bytes(st.space.1)));
    ui.horizontal(|ui| {
        page_title(ui, "Disk", chip.as_deref().map(|c| (c, REST)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let busy = st.progress.is_some();
            if button(ui, "Scan again", Tone::Quiet, !busy).clicked() {
                st.rescan(&ctx);
            }
            let drives = crate::sys::system::fixed_drives();
            if drives.len() > 1 {
                ui.add_space(8.0);
                let names: Vec<&str> = drives.iter().map(|d| d.0.as_str()).collect();
                let sel = names.iter().position(|n| *n == st.drive).unwrap_or(0);
                if let Some(i) = segmented(ui, &names, sel)
                    && !busy
                {
                    st.open(&ctx, names[i]);
                }
            }
            ui.add_space(10.0);
            if let Some(p) = &st.progress
                && st.root.is_some()
            {
                let used = st.space.1.saturating_sub(st.space.0).max(1);
                let frac = p.bytes.load(Ordering::Relaxed) as f64 / used as f64;
                ui.label(dim(format!("Updating… {:.0}%", (frac * 100.0).min(99.0))).size(12.5));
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
    let mut hovered: Option<(Block, usize)> = None;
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

fn scanning(ui: &mut Ui, st: &DiskState, p: &Progress) {
    card(ui, |ui| {
        ui.add_space(24.0);
        let files = p.files.load(Ordering::Relaxed);
        let bytes = p.bytes.load(Ordering::Relaxed);
        let used = st.space.1.saturating_sub(st.space.0).max(1);
        let frac = (bytes as f64 / used as f64).clamp(0.0, 0.99) as f32;
        ui.label(
            RichText::new(format!("Reading {}", st.drive))
                .size(18.0)
                .family(semibold()),
        );
        ui.add_space(4.0);
        ui.label(dim(format!(
            "{} files · {} of {} so far. Only the first time: after this Disk opens at once.",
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
    // (name, how deep in the path); "This PC" goes nowhere
    let mut crumbs: Vec<(String, Option<usize>)> =
        vec![("This PC".into(), None), (st.drive.clone(), Some(0))];
    let mut d: &Dir = root;
    for (n, &i) in st.path.iter().enumerate() {
        if let Some(c) = d.dirs.get(i) {
            crumbs.push((c.name.to_string(), Some(n + 1)));
            d = c;
        }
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
            to = crumbs[first - 1].1;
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
            .color(match (here, depth) {
                (true, _) => TEXT,
                (false, None) => FAINT,
                (false, Some(_)) => DIM,
            });
        if here {
            ui.add(egui::Label::new(text).truncate());
        } else if let Some(depth) = depth {
            let r = ui.add(egui::Label::new(text).sense(Sense::click()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                to = Some(depth);
            }
        } else {
            ui.label(text);
        }
    }
    if let Some(depth) = to {
        let path = st.path[..depth].to_vec();
        st.go(path);
        st.zoom = None;
        st.fade_from = Some(now);
    }
}

/// Back/forward, breadcrumb, mode switch and the map. Returns the block under the pointer.
fn map(ui: &mut Ui, app: &mut App, root: &Arc<Dir>) -> Option<(Block, usize)> {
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
        if nav_button(ui, true, !st.back.is_empty(), "Back (Backspace)") {
            st.go_back(now);
        }
        if nav_button(ui, false, !st.forward.is_empty(), "Forward") {
            st.go_forward(now);
        }
        ui.add_space(6.0);
        // the switch takes its room first; the breadcrumb gets what is left
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(i) = segmented(ui, &["Blocks", "All levels"], st.all_levels as usize) {
                st.all_levels = i == 1;
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                breadcrumb(ui, st, root, now);
            });
        });
    });
    ui.add_space(12.0);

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
    let blocks = disk::blocks(dir, system);

    // at the drive level, free space wraps the used blocks as an L
    let (total, used) = (st.space.1, st.space.1.saturating_sub(st.space.0));
    let mut used_rect = area;
    if at_top && total > 0 {
        used_rect = to_egui(disk::used_area(to_tm(area), used as f64 / total as f64));
        free_label(ui, area, used_rect, st.space.0, total, &st.drive);
    }
    // stepping inside: the new level grows out of the clicked block
    if let Some((from, t0)) = st.zoom {
        let t = ((now - t0) / ZOOM_SECS).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - t).powi(3);
        used_rect = Rect::from_min_max(
            from.min.lerp(used_rect.min, e),
            from.max.lerp(used_rect.max, e),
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

    let rects = layout(&blocks, used_rect);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over = pointer
        .filter(|_| st.confirm.is_none())
        .and_then(|p| rects.iter().position(|r| r.contains(p)));
    let any_hover =
        ui.ctx()
            .animate_bool_with_time(ui.scope_id().with("disk-any"), over.is_some(), 0.12);
    let ctrl = ui.input(|i| i.modifiers.command);
    let mut open = None;
    let mut ask: Option<(Vec<(String, u64)>, How)> = None;
    let places = crate::sys::clean::places();
    for (i, (b, r)) in blocks.iter().zip(&rects).enumerate() {
        let r = r.shrink(1.5);
        if r.width() < 1.0 || r.height() < 1.0 {
            continue;
        }
        let id = ui
            .scope_id()
            .with(("blk", st.path.len(), i, b.label.as_str()));
        let resp = ui.interact(r, id, Sense::click());
        let opens = matches!(b.kind, BlockKind::Dir(_));
        let full = match b.kind {
            BlockKind::Dir(_) | BlockKind::File => Some(st.full_path(Some(&b.label))),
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
        let mut fill = base_color(b, i);
        if !mine && !st.all_levels {
            fill = mix(fill, BG, 0.28 * any_hover);
        }
        if settle < 1.0 {
            fill = mix(BG, fill, 0.35 + 0.65 * settle);
        }
        let p = ui.painter();
        p.rect(r, 6.0, fill, Stroke::NONE, StrokeKind::Inside);

        // "All levels": every folder shows its own blocks under a small name tag
        let mut drew_children = false;
        if st.all_levels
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
            let item = (path.clone(), b.bytes);
            resp.context_menu(|ui| {
                ui.set_min_width(210.0);
                if ui.button("Open in File Explorer").clicked() {
                    open_in_explorer(&path, is_file);
                    ui.close();
                }
                ui.separator();
                let ok = refusal.is_none();
                let r1 = ui.add_enabled(ok, egui::Button::new("Move to Recycle Bin"));
                let r2 = ui.add_enabled(
                    ok,
                    egui::Button::new(RichText::new("Delete permanently…").color(DANGER)),
                );
                if let Some(why) = refusal {
                    ui.label(RichText::new(why).size(11.5).color(FAINT));
                }
                if r1.clicked() {
                    ask = Some((vec![item.clone()], How::RecycleBin));
                    ui.close();
                }
                if r2.clicked() {
                    ask = Some((vec![item.clone()], How::Forever));
                    ui.close();
                }
            });
        }
    }
    if let Some((items, how)) = ask {
        st.request(ui.ctx(), items, how, mode);
    }
    if let Some((i, r)) = open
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
    over.map(|i| (blocks[i].clone(), i))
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

/// "FREE 412.0 GB" in the corner of the L, where the free space is.
fn free_label(ui: &Ui, area: Rect, used: Rect, free: u64, total: u64, drive: &str) {
    let p = ui.painter();
    let room_x = area.right() - used.right();
    let room_y = area.bottom() - used.bottom();
    if room_x < 90.0 && room_y < 60.0 {
        return;
    }
    let corner = area.right_bottom() - vec2(6.0, 4.0);
    let big = (room_y.min(room_x * 0.35) * 0.6).clamp(18.0, 54.0);
    p.text(
        corner - vec2(0.0, 22.0),
        Align2::RIGHT_BOTTOM,
        fmt_bytes(free),
        FontId::new(big, semibold()),
        TEXT,
    );
    p.text(
        corner,
        Align2::RIGHT_BOTTOM,
        format!(
            "free · {:.0}% of {drive}",
            free as f64 * 100.0 / total.max(1) as f64
        ),
        FontId::new(12.5, FontFamily::Proportional),
        DIM,
    );
    p.text(
        corner - vec2(0.0, 22.0 + big + 2.0),
        Align2::RIGHT_BOTTOM,
        "FREE",
        FontId::new(10.5, medium()),
        FAINT,
    );
}

/// What is under the pointer, or else the folder you are in, with the way to delete it.
fn side_panel(ui: &mut Ui, app: &mut App, root: &Arc<Dir>, hovered: Option<&(Block, usize)>) {
    let ctx = ui.ctx().clone();
    let mode = app.cfg.disk_delete;
    let st = &mut app.disk;
    let Some(here) = root.at(&st.path) else {
        return;
    };
    let mut ask: Option<How> = None;
    card(ui, |ui| {
        let (name, bytes, files, inner): (String, u64, Option<u64>, Option<&Dir>) = match hovered {
            Some((b, _)) => match b.kind {
                BlockKind::Dir(i) => {
                    let d = &here.dirs[i];
                    (b.label.clone(), b.bytes, Some(d.files), Some(d))
                }
                _ => (b.label.clone(), b.bytes, None, None),
            },
            None => (
                if st.path.is_empty() {
                    format!("{} drive", st.drive)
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
        let total = st.space.1.max(1);
        let mut facts = format!(
            "{:.1}% of {}",
            bytes as f64 * 100.0 / total as f64,
            st.drive
        );
        if let Some(f) = files {
            facts.push_str(&format!(" · {} files", group_digits(f)));
        }
        ui.label(dim(facts).size(12.5));
        if let Some((b, _)) = hovered {
            ui.add_space(4.0);
            let hint = match b.kind {
                BlockKind::Dir(_) => {
                    "Click to open. Right-click to delete it or show it in File Explorer."
                }
                BlockKind::File => "One file. Click to select it, right-click for more.",
                BlockKind::Loose => "Files too small to draw one by one, added up.",
                BlockKind::More => "Many small items, added up so the map stays readable.",
                BlockKind::System => {
                    "Used space Rustle cannot read: the page file, restore points and files of other accounts."
                }
            };
            ui.label(RichText::new(hint).size(12.0).color(FAINT));
        }
        if let Some(d) = inner {
            let kids = disk::blocks(d, 0);
            if !kids.is_empty() {
                ui.add_space(16.0);
                eyebrow(ui, "Biggest inside");
                ui.add_space(6.0);
                let top = kids.first().map_or(1, |k| k.bytes).max(1);
                for (j, k) in kids.iter().take(6).enumerate() {
                    let (row, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    let p = ui.painter();
                    let c = base_color(k, j);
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
        }
        ui.add_space(14.0);
        let path = st.full_path(None);
        if button(ui, "Open in File Explorer", Tone::Quiet, true).clicked() {
            open_in_explorer(&path, false);
        }
        // the folder you are in can go from here; a pointed-at block cannot (the pointer
        // leaves it on the way), so it uses right-click instead
        if hovered.is_none() && !st.path.is_empty() && st.deleting.is_none() {
            let refusal = crate::engine::clean::disk_refusal(
                std::path::Path::new(&path),
                &crate::sys::clean::places(),
            );
            ui.add_space(10.0);
            match refusal {
                Some(why) => {
                    ui.label(RichText::new(why).size(11.5).color(FAINT));
                }
                None => {
                    if button(ui, "Move this folder to the Recycle Bin", Tone::Quiet, true)
                        .clicked()
                    {
                        ask = Some(How::RecycleBin);
                    }
                    ui.add_space(6.0);
                    if mode == DiskDelete::Forever {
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
    let mode = app.cfg.disk_delete;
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
                    DiskDelete::Ask => {
                        app.disk.confirm = Some(Confirm {
                            items,
                            forever_only: false,
                        });
                    }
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
