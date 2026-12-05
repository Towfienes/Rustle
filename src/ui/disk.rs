//! Disk: what fills a drive, as blocks. Each folder is one solid block until you point at it,
//! then it opens into its own blocks. Click to step inside; free space wraps the used blocks.

use super::theme::*;
use super::{App, page_title};
use crate::config::DiskDelete;
use crate::engine::disk::{self, Block, BlockKind, Dir, fmt_bytes, group_digits};
use crate::engine::treemap;
use crate::sys::clean::{How, Outcome};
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
const ZOOM_SECS: f64 = 0.3;

#[derive(Default)]
pub struct DiskState {
    drive: String,
    root: Option<Arc<Dir>>,
    /// (free, total) bytes of the scanned drive.
    space: (u64, u64),
    progress: Option<Arc<Progress>>,
    rx: Option<Receiver<Dir>>,
    started: Option<Instant>,
    took: f32,
    path: Vec<usize>,
    all_levels: bool,
    /// The block clicked and when, so the next level grows out of it.
    zoom: Option<(Rect, f64)>,
    /// Ticked for deletion: full path -> bytes.
    picked: BTreeMap<String, u64>,
    /// The "how should I delete these" dialog is open.
    confirm: bool,
    dont_ask: bool,
    /// (bytes done, bytes total) while deleting.
    deleting: Option<Arc<std::sync::Mutex<(u64, u64)>>>,
    del_rx: Option<Receiver<(Outcome, How)>>,
    note: Option<String>,
}

impl DiskState {
    /// Used share for the sidebar, once a scan is in.
    pub fn badge(&self) -> String {
        match (&self.root, self.space) {
            (Some(_), (free, total)) if total > 0 => {
                format!("{:.0}%", (total - free) as f64 * 100.0 / total as f64)
            }
            _ if self.progress.is_some() => "…".into(),
            _ => String::new(),
        }
    }

    fn start(&mut self, ctx: &egui::Context, drive: &str) {
        let p = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let root = format!("{drive}\\");
        let (pp, c) = (p.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("disk-scan".into())
            .spawn(move || {
                let d = scan::scan(&root, &pp);
                let _ = tx.send(d);
                c.request_repaint();
            })
            .ok();
        self.drive = drive.to_string();
        self.progress = Some(p);
        self.rx = Some(rx);
        self.started = Some(Instant::now());
        self.path.clear();
        self.zoom = None;
        self.space = drive_space(drive);
    }

    fn delete(&mut self, ctx: &egui::Context, how: How) {
        let list: Vec<(PathBuf, u64)> = self
            .picked
            .iter()
            .map(|(p, b)| (PathBuf::from(p), *b))
            .collect();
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
            let _ = tx.send((o, how));
            c.request_repaint();
        });
        self.deleting = Some(prog);
        self.del_rx = Some(rx);
        self.confirm = false;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((o, how)) = self.del_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.del_rx = None;
            self.deleting = None;
            self.picked.clear();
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
            self.note = Some(n);
            // the map is out of date now: read the drive again
            let (drive, keep) = (self.drive.clone(), self.path.clone());
            self.start(ctx, &drive);
            self.path = keep;
        }
        if let Some(d) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.root = Some(Arc::new(d));
            self.rx = None;
            self.progress = None;
            self.took = self.started.map_or(0.0, |s| s.elapsed().as_secs_f32());
            self.space = drive_space(&self.drive);
        }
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
            let mut d: &Dir = root;
            for &i in &self.path {
                let Some(c) = d.dirs.get(i) else { break };
                p.push_str(&c.name);
                p.push('\\');
                d = c;
            }
        }
        if let Some(e) = extra {
            p.push_str(e);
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
    if st.root.is_none() && st.progress.is_none() {
        st.start(&ctx, &system_drive());
    }

    // header: title, drives, rescan
    let used = st.space.1.saturating_sub(st.space.0);
    let chip =
        (st.space.1 > 0).then(|| format!("{} of {} used", fmt_bytes(used), fmt_bytes(st.space.1)));
    ui.horizontal(|ui| {
        page_title(ui, "Disk", chip.as_deref().map(|c| (c, REST)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let busy = st.progress.is_some();
            if button(ui, "Scan again", Tone::Quiet, !busy).clicked() {
                let d = st.drive.clone();
                st.root = None;
                st.start(&ctx, &d);
            }
            let drives = crate::sys::system::fixed_drives();
            if drives.len() > 1 {
                ui.add_space(8.0);
                let names: Vec<&str> = drives.iter().map(|d| d.0.as_str()).collect();
                let sel = names.iter().position(|n| *n == st.drive).unwrap_or(0);
                if let Some(i) = segmented(ui, &names, sel)
                    && !busy
                {
                    st.root = None;
                    st.start(&ctx, names[i]);
                }
            }
        });
    });
    ui.add_space(14.0);

    if let Some(p) = st.progress.clone() {
        scanning(ui, st, &p);
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
        return;
    }
    let Some(root) = st.root.clone() else { return };
    // a rescan can leave a path that no longer exists
    if root.at(&st.path).is_none() {
        st.path.clear();
    }

    let side_w = 300.0;
    let avail = ui.available_size();
    let map_w = (avail.x - side_w - 16.0).max(360.0);
    // a few px short of the page, so it never grows a scrollbar
    let height = (avail.y - 12.0).max(420.0);
    let mut hovered: Option<(Block, usize)> = None;
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(map_w, height), |ui| {
            card(ui, |ui| {
                ui.set_min_height(height - 40.0);
                hovered = map(ui, &mut app.disk, &root);
            });
        });
        ui.add_space(16.0);
        ui.allocate_ui(vec2(side_w, height), |ui| {
            ui.vertical(|ui| {
                selection_card(ui, app);
                side_panel(ui, &app.disk, &root, hovered.as_ref());
            });
        });
    });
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
            "{} files · {} of {} so far. Rustle only reads; nothing is changed.",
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

/// Breadcrumb, mode switch and the map. Returns the block under the pointer.
fn map(ui: &mut Ui, st: &mut DiskState, root: &Arc<Dir>) -> Option<(Block, usize)> {
    // breadcrumb: This PC > C: > Users > ...
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let mut crumbs: Vec<(String, usize)> = vec![(st.drive.clone(), 0)];
        let mut d: &Dir = root;
        for (n, &i) in st.path.iter().enumerate() {
            if let Some(c) = d.dirs.get(i) {
                crumbs.push((c.name.to_string(), n + 1));
                d = c;
            }
        }
        ui.label(RichText::new("This PC").size(13.0).color(FAINT));
        let last = crumbs.len() - 1;
        for (k, (name, depth)) in crumbs.into_iter().enumerate() {
            ui.label(RichText::new("›").size(13.0).color(FAINT));
            let here = k == last;
            let text = RichText::new(name)
                .size(13.0)
                .family(if here {
                    semibold()
                } else {
                    FontFamily::Proportional
                })
                .color(if here { TEXT } else { DIM });
            let r = ui.add(egui::Label::new(text).sense(Sense::click()));
            if !here && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                st.path.truncate(depth);
                st.zoom = None;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(i) = segmented(ui, &["Blocks", "All levels"], st.all_levels as usize) {
                st.all_levels = i == 1;
            }
        });
    });
    ui.add_space(12.0);

    let area = ui.available_rect_before_wrap();
    let area = Rect::from_min_size(
        area.min,
        vec2(area.width(), (area.height() - 4.0).max(200.0)),
    );
    ui.allocate_rect(area, Sense::hover());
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
    let now = ui.input(|i| i.time);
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

    let rects = layout(&blocks, used_rect);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over = pointer.and_then(|p| rects.iter().position(|r| r.contains(p)));
    let any_hover =
        ui.ctx()
            .animate_bool_with_time(ui.scope_id().with("disk-any"), over.is_some(), 0.12);
    let mut clicked = None;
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
        if opens {
            resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let mine = over == Some(i);
        let open_t = ui
            .ctx()
            .animate_bool_with_time(id.with("open"), mine || st.all_levels, 0.2);
        let mut fill = base_color(b, i);
        if !mine && !st.all_levels {
            fill = mix(fill, BG, 0.45 * any_hover);
        }
        let p = ui.painter();
        p.rect(r, 6.0, fill, Stroke::NONE, StrokeKind::Inside);
        // open: the folder's own blocks, inset under a small name tag
        let mut drew_children = false;
        if let BlockKind::Dir(di) = b.kind
            && open_t > 0.01
            && r.width() > 40.0
            && r.height() > 40.0
            && let Some(child) = dir.dirs.get(di)
        {
            let (skip, child) = disk::through_single(child);
            let kids = disk::blocks(child, 0);
            if kids.len() > 1 {
                let inner = Rect::from_min_max(
                    pos2(r.left() + 4.0, r.top() + 24.0),
                    r.max - vec2(4.0, 4.0),
                );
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
                    let kc = mix(fill, kc, open_t);
                    p.rect(kr, 4.0, kc, Stroke::NONE, StrokeKind::Inside);
                    if open_t > 0.6 {
                        block_label(ui, kr, kb, 11.5, open_t);
                    }
                }
                // name tag on the folder
                let tag = if skip.is_empty() {
                    format!("{} · {}", b.label, fmt_bytes(b.bytes))
                } else {
                    format!("{} › {} · {}", b.label, child.name, fmt_bytes(b.bytes))
                };
                let g = elide(
                    ui,
                    &tag,
                    FontId::new(11.5, semibold()),
                    r.width() - 16.0,
                    TEXT,
                );
                let tr = Rect::from_min_size(r.min + vec2(4.0, 3.0), g.size() + vec2(12.0, 6.0));
                p.rect(
                    tr,
                    CornerRadius::same(5),
                    mix(fill, BG, 0.35),
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
                p.galley(tr.min + vec2(6.0, 3.0), g, TEXT);
                drew_children = true;
            }
        }
        if mine {
            p.rect(
                r,
                6.0,
                Color32::TRANSPARENT,
                Stroke::new(1.5, mix(fill, TEXT, 0.55)),
                StrokeKind::Inside,
            );
        }
        if !drew_children {
            block_label(ui, r, b, 12.5, 1.0);
        }
        if !drew_children && (r.width() < 70.0 || r.height() < 36.0) {
            resp.clone()
                .on_hover_text(format!("{}\n{}", b.label, fmt_bytes(b.bytes)));
        }
        let full = match b.kind {
            BlockKind::Dir(di) => dir.dirs.get(di).map(|_| st.full_path(Some(&b.label))),
            BlockKind::File => Some(st.full_path(Some(&b.label))),
            _ => None,
        };
        // a tick box in the corner: on the block you point at, or on all once one is ticked
        let mut ticked_now = false;
        if let Some(path) = &full
            && r.width() >= 30.0
            && r.height() >= 26.0
        {
            let picked = st.picked.contains_key(path);
            let refusal = crate::engine::clean::disk_refusal(std::path::Path::new(path), &places);
            // by the pointer, not the block's hover: over the box itself the block is not hovered
            let pointed = mine || ui.rect_contains_pointer(r);
            // once something is ticked, the others offer a box too, but only where it fits
            // beside the name and only when they could be ticked at all
            let show_box = picked
                || pointed
                || (!st.picked.is_empty() && refusal.is_none() && r.width() >= 110.0);
            if show_box {
                let bx =
                    Rect::from_min_size(pos2(r.right() - 24.0, r.top() + 6.0), vec2(18.0, 18.0));
                let tick = ui
                    .interact(bx.expand(4.0), id.with("tick"), Sense::click())
                    .on_hover_cursor(if refusal.is_some() {
                        egui::CursorIcon::NotAllowed
                    } else {
                        egui::CursorIcon::PointingHand
                    });
                let tick = match refusal {
                    Some(why) => tick.on_hover_text(why),
                    None => tick.on_hover_text(if picked { "Untick" } else { "Tick to delete" }),
                };
                let p = ui.painter();
                if picked {
                    p.rect(bx, 5.0, ACCENT, Stroke::NONE, StrokeKind::Inside);
                    p.line_segment(
                        [
                            bx.left_center() + vec2(4.0, 0.0),
                            bx.center_bottom() + vec2(-1.0, -5.0),
                        ],
                        Stroke::new(2.0, ON_ACCENT),
                    );
                    p.line_segment(
                        [
                            bx.center_bottom() + vec2(-1.0, -5.0),
                            bx.right_top() + vec2(-4.0, 5.0),
                        ],
                        Stroke::new(2.0, ON_ACCENT),
                    );
                } else {
                    let edge = if refusal.is_some() {
                        mix(fill, BG, 0.3)
                    } else {
                        mix(fill, TEXT, 0.6)
                    };
                    p.rect(
                        bx,
                        5.0,
                        mix(fill, BG, 0.35),
                        Stroke::new(1.5, edge),
                        StrokeKind::Inside,
                    );
                }
                if tick.clicked() && refusal.is_none() {
                    ticked_now = true;
                    if picked {
                        st.picked.remove(path);
                    } else {
                        st.picked.insert(path.clone(), b.bytes);
                    }
                }
            }
            if picked {
                ui.painter().rect(
                    r,
                    6.0,
                    Color32::TRANSPARENT,
                    Stroke::new(2.0, ACCENT),
                    StrokeKind::Inside,
                );
            }
        }
        if resp.clicked() && opens && !ticked_now {
            clicked = Some((i, r));
        }
        if let Some(path) = full {
            let is_file = b.kind == BlockKind::File;
            resp.context_menu(|ui| {
                if ui.button("Open in File Explorer").clicked() {
                    open_in_explorer(&path, is_file);
                    ui.close();
                }
            });
        }
    }
    if let Some((i, r)) = clicked
        && let BlockKind::Dir(di) = blocks[i].kind
    {
        st.path.push(di);
        if let Some(d) = dir.dirs.get(di) {
            st.path.extend(disk::through_single(d).0);
        }
        st.zoom = Some((r, now));
        ui.ctx().request_repaint();
    }
    over.map(|i| (blocks[i].clone(), i))
}

/// Name and size inside a block, only as much as fits.
fn block_label(ui: &Ui, r: Rect, b: &Block, size: f32, alpha: f32) {
    let text = TEXT.gamma_multiply(alpha);
    let dimc = DIM.gamma_multiply(alpha);
    let w = r.width() - 14.0;
    if w < 26.0 || r.height() < 20.0 {
        return;
    }
    let p = ui.painter();
    if r.height() >= 44.0 {
        // the name leaves the top-right corner to the tick box
        let g = elide(ui, &b.label, FontId::new(size, semibold()), w - 22.0, text);
        p.galley(r.min + vec2(8.0, 7.0), g, text);
        let s = elide(
            ui,
            &fmt_bytes(b.bytes),
            FontId::new(size - 1.0, medium()),
            w,
            dimc,
        );
        p.galley(r.min + vec2(8.0, 9.0 + size + 2.0), s, dimc);
    } else {
        let line = format!("{} · {}", b.label, fmt_bytes(b.bytes));
        let g = elide(ui, &line, FontId::new(size - 1.0, medium()), w, text);
        let y = r.center().y - g.size().y / 2.0;
        p.galley(pos2(r.left() + 7.0, y), g, text);
    }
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

fn side_panel(ui: &mut Ui, st: &DiskState, root: &Arc<Dir>, hovered: Option<&(Block, usize)>) {
    let Some(here) = root.at(&st.path) else {
        return;
    };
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
                "Showing"
            },
        );
        ui.add_space(2.0);
        ui.label(RichText::new(&name).size(16.0).family(semibold()));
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
                BlockKind::Dir(_) => "Click to open it. Right-click to show it in File Explorer.",
                BlockKind::File => "One file. Right-click to show it in File Explorer.",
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
                for (j, k) in kids.iter().take(7).enumerate() {
                    let (row, _) =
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
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Read in {:.1} s · only read, nothing changed",
                st.took
            ))
            .size(11.5)
            .color(FAINT),
        );
    });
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

/// What is ticked, and the one Delete button. The first Delete asks how (Recycle Bin or for
/// good) with a "don't ask again"; after that, Delete just does the remembered thing.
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
    let mut go: Option<How> = None;
    card(ui, |ui| {
        eyebrow(ui, "Ticked");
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
        ui.horizontal(|ui| {
            if button(ui, &label, tone, true).clicked() {
                match mode {
                    DiskDelete::Ask => app.disk.confirm = true,
                    DiskDelete::RecycleBin => go = Some(How::RecycleBin),
                    DiskDelete::Forever => go = Some(How::Forever),
                }
            }
            if button(ui, "Clear", Tone::Quiet, true).clicked() {
                app.disk.picked.clear();
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(match mode {
                DiskDelete::Ask => "You choose Recycle Bin or for good.",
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
    if app.disk.confirm {
        let mut close = false;
        egui::Modal::new(egui::Id::unique("disk-delete")).show(&ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new(format!(
                    "Delete {n} item{} · {}?",
                    if n == 1 { "" } else { "s" },
                    fmt_bytes(bytes)
                ))
                .size(18.0)
                .family(semibold()),
            );
            ui.add_space(4.0);
            ui.label(dim(
                "The Recycle Bin keeps them until you empty it. Deleting for good frees the space now and cannot be undone.",
            ));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if button(ui, "Move to Recycle Bin", Tone::Primary, true).clicked() {
                    go = Some(How::RecycleBin);
                }
                if button(ui, "Delete for good", Tone::Danger, true).clicked() {
                    go = Some(How::Forever);
                }
                if button(ui, "Cancel", Tone::Quiet, true).clicked() {
                    close = true;
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut app.disk.dont_ask);
                ui.label(dim("Don't ask again: Delete does this every time"));
            });
        });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            app.disk.confirm = false;
        }
        if let Some(how) = go
            && app.disk.dont_ask
        {
            app.cfg.disk_delete = match how {
                How::RecycleBin => DiskDelete::RecycleBin,
                How::Forever => DiskDelete::Forever,
            };
            app.save_cfg();
        }
    }
    if let Some(how) = go {
        app.disk.note = None;
        app.disk.delete(&ctx, how);
    }
}
