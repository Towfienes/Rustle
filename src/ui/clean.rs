// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Clean: safe leftovers in one click, your own files only when you tick them.

use super::theme::*;
use super::{App, page_title};
use crate::engine::clean::Tier;
use crate::engine::disk::{fmt_bytes, group_digits};
use crate::sys::clean::{self, How, Outcome, Target, What};
use crate::sys::installed::{self, InstalledApp};
use eframe::egui::{
    self, Align2, FontFamily, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, channel};

enum Done {
    Found(Vec<Target>),
    Cleaned(Outcome, How),
}

/// Where a clean is, shared with the worker thread.
#[derive(Default)]
struct Progress {
    total: u64,
    done: u64,
    freed: u64,
    step: usize,
    steps: usize,
    current: String,
}

#[derive(Default)]
pub struct CleanState {
    progress: std::sync::Arc<std::sync::Mutex<Progress>>,
    targets: Option<Vec<Target>>,
    rx: Option<Receiver<Done>>,
    busy: Option<&'static str>,
    /// Pre-ticked targets the user unticked, and the others (review ones, the Recycle Bin)
    /// the user ticked.
    safe_off: HashSet<String>,
    opted_in: HashSet<String>,
    selected: Option<String>,
    hold_from: Option<f64>,
    result: Option<String>,
    /// Installed apps, least used first, and whether last runs are known.
    apps: Option<(Vec<InstalledApp>, bool)>,
    apps_rx: Option<Receiver<(Vec<InstalledApp>, bool)>>,
    apps_all: bool,
    /// Uninstallers Rustle started: app name -> when. The row says "Uninstalling..." until
    /// Windows drops the app from its list.
    uninstalling: std::collections::HashMap<String, f64>,
    uninstall_check: f64,
}

/// Give up waiting on an uninstaller after this long (the user may have cancelled it).
const UNINSTALL_WAIT_SECS: f64 = 30.0 * 60.0;

impl CleanState {
    pub fn badge(&self) -> String {
        match &self.targets {
            Some(t) => {
                let safe: u64 = t.iter().filter(|x| x.pre_ticked()).map(|x| x.bytes).sum();
                if safe > 0 {
                    fmt_bytes(safe)
                } else {
                    String::new()
                }
            }
            None if self.busy.is_some() => "…".into(),
            None => String::new(),
        }
    }

    fn on(&self, t: &Target) -> bool {
        if t.pre_ticked() {
            !self.safe_off.contains(&t.id)
        } else {
            self.opted_in.contains(&t.id)
        }
    }

    fn flip(&mut self, t: &Target) {
        let set = if t.pre_ticked() {
            &mut self.safe_off
        } else {
            &mut self.opted_in
        };
        if !set.remove(&t.id) {
            set.insert(t.id.clone());
        }
    }

    fn find(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Done::Found(clean::find()));
            c.request_repaint();
        });
        self.rx = Some(rx);
        self.busy = Some("Looking");
    }

    fn run(&mut self, ctx: &egui::Context, picked: Vec<Target>, how: How) {
        let (tx, rx) = channel();
        let c = ctx.clone();
        let progress = std::sync::Arc::new(std::sync::Mutex::new(Progress {
            total: picked.iter().map(|t| t.bytes).sum::<u64>().max(1),
            steps: picked.len(),
            ..Default::default()
        }));
        self.progress = progress.clone();
        std::thread::spawn(move || {
            let mut total = Outcome::default();
            for (i, t) in picked.iter().enumerate() {
                if let Ok(mut p) = progress.lock() {
                    p.step = i + 1;
                    p.current = t.title.clone();
                }
                let start = progress.lock().map_or(0, |p| p.done);
                let mut seen = 0u64;
                let o = clean::clean_with(t, how, &mut |b| {
                    seen += b;
                    if let Ok(mut p) = progress.lock() {
                        p.done = start + seen.min(t.bytes);
                    }
                });
                total.bytes += o.bytes;
                total.items += o.items;
                total.skipped += o.skipped;
                total.too_big += o.too_big;
                if let Ok(mut p) = progress.lock() {
                    p.done = start + t.bytes;
                    p.freed = total.bytes;
                }
            }
            let _ = tx.send(Done::Cleaned(total, how));
            c.request_repaint();
        });
        self.rx = Some(rx);
        self.busy = Some("Cleaning");
        self.hold_from = None;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) else {
            return;
        };
        self.rx = None;
        self.busy = None;
        match msg {
            Done::Found(t) => {
                // ticks only survive for targets that are still there
                self.opted_in.retain(|id| t.iter().any(|x| &x.id == id));
                self.targets = Some(t);
            }
            Done::Cleaned(o, how) => {
                let verb = if how == How::RecycleBin {
                    "Moved to the Recycle Bin"
                } else {
                    "Freed"
                };
                let mut msg = format!(
                    "{verb} {} · {} files",
                    fmt_bytes(o.bytes),
                    group_digits(o.items)
                );
                if o.skipped > 0 {
                    msg.push_str(&format!(
                        " · {} in use or not allowed, left alone",
                        o.skipped
                    ));
                }
                if o.too_big > 0 {
                    msg.push_str(&too_big_note(o.too_big));
                }
                self.result = Some(msg);
                self.opted_in.clear();
                self.targets = None;
                self.find(ctx);
            }
        }
    }
}

/// Said when the Recycle Bin would not keep some of what was picked: Windows would have
/// deleted it for good without asking, so it was left alone.
pub fn too_big_note(n: u64) -> String {
    format!(
        " · {n} too big for the Recycle Bin, kept: delete for good to remove {}",
        if n == 1 { "it" } else { "them" }
    )
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let st = &mut app.clean;
    st.poll(&ctx);
    if st.targets.is_none() && st.busy.is_none() {
        st.find(&ctx);
    }
    let targets = st.targets.clone().unwrap_or_default();
    let safe: Vec<&Target> = targets.iter().filter(|t| t.tier == Tier::Safe).collect();
    let review: Vec<&Target> = targets.iter().filter(|t| t.tier == Tier::Review).collect();
    let safe_ready: u64 = safe
        .iter()
        .filter(|t| t.blocked.is_none() && st.on(t))
        .map(|t| t.bytes)
        .sum();
    let chip = (safe_ready > 0).then(|| format!("{} safe to clean", fmt_bytes(safe_ready)));
    ui.horizontal(|ui| {
        page_title(ui, "Clean", chip.as_deref().map(|c| (c, REST)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, "Look again", Tone::Quiet, st.busy.is_none()).clicked() {
                st.targets = None;
                st.result = None;
                st.find(&ctx);
            }
        });
    });
    ui.add_space(6.0);
    ui.label(dim(
        "Nothing is deleted until you press a button. Every deletion is written to deletions.log.",
    ));
    ui.add_space(12.0);
    if st.busy == Some("Cleaning") {
        progress_card(ui, st);
        ui.add_space(14.0);
    } else if let Some(r) = &st.result {
        ui.label(RichText::new(r).size(13.5).color(REST));
        ui.add_space(8.0);
    }
    if let Some(what) = st.busy
        && st.targets.is_none()
    {
        card(ui, |ui| {
            ui.add_space(18.0);
            ui.label(
                RichText::new(format!("{what}…"))
                    .size(16.0)
                    .family(semibold()),
            );
            ui.label(dim(
                "Measuring temporary files, caches and old downloads. Only reading.",
            ));
            ui.add_space(18.0);
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        return;
    }

    let side_w = side_width(ui.available_width(), 320.0);
    // allocate_ui leaves item_spacing after the main column, and add_space puts the gap on top
    let main_w = ui.available_width() - side_w - 16.0 - ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(main_w, 0.0), |ui| {
            ui.vertical(|ui| {
                safe_card(ui, &mut app.clean, &safe, safe_ready);
                ui.add_space(14.0);
                review_card(ui, &mut app.clean, &review);
                ui.add_space(14.0);
                apps_card(ui, &mut app.clean);
            });
        });
        ui.add_space(16.0);
        ui.allocate_ui(vec2(side_w, 0.0), |ui| {
            ui.vertical(|ui| side(ui, &app.clean, &targets));
        });
    });
}

/// One row: tick, title and detail, size. Returns (tick toggled, row clicked).
fn row(ui: &mut Ui, t: &Target, on: bool, selected: bool) -> (bool, bool) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
    let hover = resp.hovered();
    let p = ui.painter();
    if selected || hover {
        p.rect(rect, 8.0, SURFACE_HI, Stroke::NONE, StrokeKind::Inside);
    }
    let blocked = t.blocked.is_some();
    // tick box
    let b = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
    let tick = ui
        .interact(b.expand(8.0), resp.id.with("tick"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    if on && !blocked {
        p.rect(b, 5.0, ACCENT, Stroke::NONE, StrokeKind::Inside);
        p.line_segment(
            [
                b.left_center() + vec2(4.0, 0.0),
                b.center_bottom() + vec2(-1.0, -5.0),
            ],
            Stroke::new(2.0, ON_ACCENT),
        );
        p.line_segment(
            [
                b.center_bottom() + vec2(-1.0, -5.0),
                b.right_top() + vec2(-4.0, 5.0),
            ],
            Stroke::new(2.0, ON_ACCENT),
        );
    } else {
        p.rect(
            b,
            5.0,
            egui::Color32::TRANSPARENT,
            Stroke::new(1.5, if blocked { BORDER } else { BORDER_HI }),
            StrokeKind::Inside,
        );
    }
    let x = rect.left() + 42.0;
    let text_w = (rect.width() - 42.0 - 110.0).max(60.0);
    let color = if blocked { FAINT } else { TEXT };
    let g = elide(ui, &t.title, FontId::new(13.5, semibold()), text_w, color);
    let mut cut = g.text() != t.title;
    ui.painter().galley(pos2(x, rect.top() + 9.0), g, color);
    let sub = t.blocked.clone().unwrap_or_else(|| t.detail.clone());
    let g = elide(
        ui,
        &sub,
        FontId::new(12.0, FontFamily::Proportional),
        text_w,
        if blocked { WARN } else { FAINT },
    );
    cut |= g.text() != sub;
    ui.painter().galley(pos2(x, rect.top() + 29.0), g, FAINT);
    ui.painter().text(
        pos2(rect.right() - 12.0, rect.center().y),
        Align2::RIGHT_CENTER,
        fmt_bytes(t.bytes),
        FontId::new(13.5, medium()),
        if blocked { FAINT } else { TEXT },
    );
    let resp = if cut {
        resp.on_hover_text(format!("{}\n{sub}", t.title))
    } else {
        resp
    };
    (tick.clicked() && !blocked, resp.clicked())
}

fn safe_card(ui: &mut Ui, st: &mut CleanState, safe: &[&Target], ready: u64) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            pill(ui, "Safe", REST);
            ui.add_space(4.0);
            title(ui, "Rebuilt by Windows and your apps");
        });
        ui.label(dim("Cleaned for good. Your Recycle Bin only if you tick it.").size(12.5));
        ui.add_space(8.0);
        if safe.is_empty() {
            ui.label(dim("Nothing to clean right now."));
        }
        for t in safe {
            let sel = st.selected.as_deref() == Some(t.id.as_str());
            let (toggle, clicked) = row(ui, t, st.on(t), sel);
            if toggle {
                st.flip(t);
            }
            if clicked {
                st.selected = Some(t.id.clone());
            }
        }
        ui.add_space(10.0);
        let label = format!("Clean {}", fmt_bytes(ready));
        if button(ui, &label, Tone::Primary, ready > 0 && st.busy.is_none()).clicked() {
            let picked: Vec<Target> = safe
                .iter()
                .filter(|t| t.blocked.is_none() && st.on(t))
                .map(|t| (*t).clone())
                .collect();
            let ctx = ui.ctx().clone();
            st.run(&ctx, picked, How::Forever);
        }
    });
}

fn review_card(ui: &mut Ui, st: &mut CleanState, review: &[&Target]) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            pill(ui, "Your call", WARN);
            ui.add_space(4.0);
            title(ui, "Yours to decide");
        });
        ui.label(dim("Nothing here is ticked for you. Look at each one first.").size(12.5));
        ui.add_space(8.0);
        if review.is_empty() {
            ui.label(dim("No old projects, downloads or caches worth a look."));
        }
        let mut group = "";
        for t in review {
            if t.group != group {
                group = t.group;
                ui.add_space(6.0);
                eyebrow(ui, group);
            }
            let sel = st.selected.as_deref() == Some(t.id.as_str());
            let (toggle, clicked) = row(ui, t, st.on(t), sel);
            if toggle {
                st.flip(t);
            }
            if clicked {
                st.selected = Some(t.id.clone());
            }
        }
        let picked: Vec<Target> = review
            .iter()
            .filter(|t| st.on(t))
            .map(|t| (*t).clone())
            .collect();
        let bytes: u64 = picked.iter().map(|t| t.bytes).sum();
        ui.add_space(10.0);
        let idle = st.busy.is_none();
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Move to Recycle Bin", Tone::Quiet, idle && bytes > 0).clicked() {
                let ctx = ui.ctx().clone();
                st.run(&ctx, picked.clone(), How::RecycleBin);
            }
            ui.add_space(8.0);
            if hold_button(ui, &hold_label(bytes), &mut st.hold_from, idle && bytes > 0) {
                let ctx = ui.ctx().clone();
                st.run(&ctx, picked.clone(), How::Forever);
            }
        });
        if bytes > 0 {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Recycle Bin keeps them until you empty it. Delete forever frees {} now and cannot be undone.",
                    fmt_bytes(bytes)
                ))
                .size(12.0)
                .color(FAINT),
            );
        }
    });
}

fn side(ui: &mut Ui, st: &CleanState, targets: &[Target]) {
    let sel = st
        .selected
        .as_ref()
        .and_then(|id| targets.iter().find(|t| &t.id == id));
    card(ui, |ui| {
        let Some(t) = sel else {
            eyebrow(ui, "Details");
            ui.add_space(4.0);
            ui.label(dim("Click a row to see exactly what it holds."));
            return;
        };
        eyebrow(ui, t.group);
        ui.label(RichText::new(&t.title).size(16.0).family(semibold()));
        ui.add_space(4.0);
        let s = fmt_bytes(t.bytes);
        let (v, u) = s.split_once(' ').unwrap_or((&s, ""));
        big_number(ui, v, u, 32.0);
        ui.label(dim(format!("{} files", group_digits(t.files))).size(12.5));
        ui.add_space(6.0);
        ui.label(RichText::new(&t.detail).size(12.5).color(DIM));
        ui.add_space(10.0);
        let (lines, folder): (Vec<String>, Option<String>) = match &t.what {
            What::Contents { root, days } => (
                vec![if *days > 0 {
                    format!(
                        "Inside {} (older than {days} day{})",
                        root.display(),
                        if *days == 1 { "" } else { "s" }
                    )
                } else {
                    format!("Inside {}", root.display())
                }],
                Some(root.display().to_string()),
            ),
            What::Paths { paths, roots } => (
                paths
                    .iter()
                    .take(8)
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>(),
                roots.first().map(|r| r.display().to_string()),
            ),
            What::RecycleBin => (vec!["Everything in the Recycle Bin".into()], None),
        };
        eyebrow(ui, "What goes");
        for l in &lines {
            let g = elide(
                ui,
                l,
                FontId::new(11.5, FontFamily::Monospace),
                ui.available_width(),
                DIM,
            );
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            if g.text() != l {
                resp.on_hover_text(l);
            }
            ui.painter().galley(r.min, g, DIM);
        }
        if let What::Paths { paths, .. } = &t.what
            && paths.len() > lines.len()
        {
            ui.label(
                RichText::new(format!("and {} more", paths.len() - lines.len()))
                    .size(11.5)
                    .color(FAINT),
            );
        }
        if let Some(f) = folder {
            ui.add_space(10.0);
            if button(ui, "Open folder", Tone::Quiet, true).clicked() {
                let _ = std::process::Command::new("explorer.exe").arg(f).spawn();
            }
        }
    });
    ui.add_space(14.0);
    card(ui, |ui| {
        eyebrow(ui, "Never touched");
        ui.add_space(4.0);
        for l in [
            "Windows, Program Files and ProgramData",
            "Your Desktop, Documents, Pictures, Videos and Music",
            "Git repositories and projects with changes not committed",
            "Files an app has open, and OneDrive files only in the cloud",
        ] {
            ui.add(egui::Label::new(RichText::new(format!("·  {l}")).size(12.0).color(DIM)).wrap());
            ui.add_space(2.0);
        }
        ui.add_space(8.0);
        if button(ui, "Open deletions.log", Tone::Quiet, true).clicked() {
            let log = crate::config::data_dir().join("deletions.log");
            if !log.exists() {
                let _ = std::fs::write(&log, "");
            }
            let _ = std::process::Command::new("notepad.exe").arg(log).spawn();
        }
    });
}

fn hold_label(bytes: u64) -> String {
    if bytes > 0 {
        format!("Hold to delete forever · {}", fmt_bytes(bytes))
    } else {
        "Hold to delete forever".into()
    }
}

fn ago(secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = now.saturating_sub(secs) / 86_400;
    match days {
        0 => "used today".into(),
        1 => "used yesterday".into(),
        2..60 => format!("last used {days} days ago"),
        _ => format!("last used {} months ago", days / 30),
    }
}

/// Apps you rarely open, least used first. Uninstall starts the app's own uninstaller.
fn apps_card(ui: &mut Ui, st: &mut CleanState) {
    let ctx = ui.ctx().clone();
    if let Some(rx) = &st.apps_rx
        && let Ok(v) = rx.try_recv()
    {
        st.apps = Some(v);
        st.apps_rx = None;
    }
    // follow running uninstallers: a registry read every 2 s, only while one is running
    if !st.uninstalling.is_empty() {
        let now = ctx.input(|i| i.time);
        if now - st.uninstall_check >= 2.0 {
            st.uninstall_check = now;
            if let Some((apps, _)) = &mut st.apps {
                let mut gone = Vec::new();
                apps.retain(|a| {
                    if st.uninstalling.contains_key(&a.name) && !installed::still_installed(a) {
                        gone.push(a.name.clone());
                        false
                    } else {
                        true
                    }
                });
                for name in &gone {
                    st.uninstalling.remove(name);
                }
                if !gone.is_empty() {
                    st.result = Some(format!("Removed {}.", gone.join(", ")));
                }
            }
            st.uninstalling
                .retain(|_, started| now - *started < UNINSTALL_WAIT_SECS);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
    if st.apps.is_none() && st.apps_rx.is_none() {
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(installed::list());
            c.request_repaint();
        });
        st.apps_rx = Some(rx);
    }
    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Apps you rarely open");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "Look again", Tone::Quiet, st.apps_rx.is_none()).clicked() {
                    st.apps = None;
                }
            });
        });
        ui.label(dim(
            "Uninstall opens the app's own uninstaller, so you finish it there. The row goes away by itself when it is done. Rustle never deletes an app's folder.",
        ));
        ui.add_space(8.0);
        let Some((apps, known)) = st.apps.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(dim("Reading installed apps..."));
            });
            return;
        };
        if !known {
            ui.label(
                RichText::new(
                    "Windows did not say when apps last ran (it needs admin), so this list is by size.",
                )
                .size(12.0)
                .color(WARN),
            );
            ui.add_space(6.0);
        }
        let shown = if st.apps_all {
            apps.len()
        } else {
            apps.len().min(8)
        };
        for a in &apps[..shown] {
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
            if resp.hovered() {
                ui.painter()
                    .rect(rect, 8.0, SURFACE_HI, Stroke::NONE, StrokeKind::Inside);
            }
            let x = rect.left() + 12.0;
            let text_w = (rect.width() - 12.0 - 220.0).max(60.0);
            let g = elide(ui, &a.name, FontId::new(13.5, semibold()), text_w, TEXT);
            let mut cut = g.text() != a.name;
            ui.painter().galley(pos2(x, rect.top() + 9.0), g, TEXT);
            let when = match (known, a.last_used) {
                (true, Some(t)) => ago(t),
                (true, None) => "no recent run seen".into(),
                (false, _) => String::new(),
            };
            // Inter has no CJK glyphs; a publisher written in them would draw as boxes
            let publisher = if a.publisher.chars().all(|c| (c as u32) < 0x0250) {
                a.publisher.as_str()
            } else {
                ""
            };
            let sub = [publisher, when.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ");
            let g = elide(
                ui,
                &sub,
                FontId::new(12.0, FontFamily::Proportional),
                text_w,
                FAINT,
            );
            cut |= g.text() != sub;
            ui.painter().galley(pos2(x, rect.top() + 29.0), g, FAINT);
            if cut {
                resp.on_hover_text(format!("{}\n{sub}", a.name));
            }
            if a.bytes > 0 && !st.uninstalling.contains_key(&a.name) {
                ui.painter().text(
                    pos2(rect.right() - 112.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    fmt_bytes(a.bytes),
                    FontId::new(13.5, medium()),
                    TEXT,
                );
            }
            let btn = Rect::from_min_size(
                pos2(rect.right() - 96.0, rect.center().y - 15.0),
                vec2(90.0, 30.0),
            );
            if st.uninstalling.contains_key(&a.name) {
                // waiting on the app's own uninstaller: a spinner, and a way to stop waiting
                let r = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(btn), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spinner();
                            ui.add(
                                egui::Label::new(RichText::new("Stop").size(12.5).color(FAINT))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text("Stop waiting for this uninstaller")
                            .clicked()
                        })
                        .inner
                    })
                    .inner;
                ui.painter().text(
                    pos2(rect.right() - 112.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    "Uninstalling…",
                    FontId::new(12.5, medium()),
                    ACCENT,
                );
                if r {
                    st.uninstalling.remove(&a.name);
                }
                continue;
            }
            let clicked = ui
                .scope_builder(egui::UiBuilder::new().max_rect(btn), |ui| {
                    button(ui, "Uninstall", Tone::Quiet, true).clicked()
                })
                .inner;
            if clicked {
                match installed::uninstall(a) {
                    Ok(()) => {
                        st.uninstalling
                            .insert(a.name.clone(), ctx.input(|i| i.time));
                        st.result = Some(format!(
                            "{}'s uninstaller is open. Finish it there; Rustle will notice.",
                            a.name
                        ));
                    }
                    Err(why) => {
                        st.result = Some(format!("Could not uninstall {}: {why}.", a.name));
                    }
                }
            }
        }
        if apps.len() > 8 {
            ui.add_space(6.0);
            let label = if st.apps_all {
                "Show fewer".to_string()
            } else {
                format!("Show all {}", apps.len())
            };
            if button(ui, &label, Tone::Quiet, true).clicked() {
                st.apps_all = !st.apps_all;
            }
        }
    });
}

/// While a clean runs: a bar that follows the bytes handled, the item being cleaned, and a
/// light sweep so the window plainly is not frozen even when one folder takes a while.
fn progress_card(ui: &mut Ui, st: &CleanState) {
    let (frac, step, steps, current, freed) =
        st.progress
            .lock()
            .map_or((0.0, 0, 0, String::new(), 0), |p| {
                (
                    (p.done as f64 / p.total as f64).clamp(0.0, 1.0) as f32,
                    p.step,
                    p.steps,
                    p.current.clone(),
                    p.freed,
                )
            });
    let ctx = ui.ctx().clone();
    let shown = ctx.animate_value_with_time(egui::Id::unique("clean-progress"), frac, 0.35);
    let t = ctx.input(|i| i.time) as f32;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.0}%", shown * 100.0))
                        .size(15.0)
                        .family(medium())
                        .color(ACCENT),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let doing = RichText::new(format!("Cleaning {current}"))
                        .size(15.0)
                        .family(semibold());
                    ui.add(egui::Label::new(doing).truncate());
                });
            });
        });
        ui.add_space(10.0);
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
        let p = ui.painter();
        p.rect(rect, 4.0, SURFACE_HI, Stroke::NONE, StrokeKind::Inside);
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * shown, rect.height()));
        p.rect(fill, 4.0, ACCENT, Stroke::NONE, StrokeKind::Inside);
        // a soft highlight sweeping along the filled part
        if fill.width() > 24.0 {
            let x = fill.left() + (t * 0.8).fract() * fill.width();
            let glow =
                Rect::from_center_size(pos2(x, fill.center().y), vec2(36.0, 8.0)).intersect(fill);
            p.rect(
                glow,
                4.0,
                mix(ACCENT, TEXT, 0.35),
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        ui.add_space(8.0);
        ui.label(dim(format!(
            "Step {step} of {steps} · {} freed so far · you can keep using your PC",
            fmt_bytes(freed)
        )));
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recycle_bin_starts_unticked() {
        let bin = Target {
            id: "recycle".into(),
            tier: Tier::Safe,
            group: "",
            title: "Recycle Bin".into(),
            detail: String::new(),
            bytes: 1,
            files: 1,
            blocked: None,
            what: What::RecycleBin,
        };
        let mut st = CleanState::default();
        assert!(!st.on(&bin));
        st.flip(&bin);
        assert!(st.on(&bin), "still deletable by hand");
        st.flip(&bin);
        assert!(!st.on(&bin));
    }
}
