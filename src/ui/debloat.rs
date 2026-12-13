// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Debloat: a preset to start from, switches to adjust, junk Store apps to remove, one Apply.
//! Nothing changes until Apply; a restore point comes first and every switch can be undone.

use super::theme::*;
use super::{App, Msg};
use crate::debloat::{self, Backup, Category, Item, Preset};
use crate::sys::appx::{self, BloatApp};
use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, channel};

#[derive(Default)]
pub struct DebloatState {
    /// id -> wanted "switched off", only where the user or a preset touched it.
    want: HashMap<String, bool>,
    /// 0 Recommended, 1 Gaming, 2 Minimal, 3 Custom.
    preset: Option<usize>,
    apps: Option<Vec<BloatApp>>,
    apps_rx: Option<Receiver<Vec<BloatApp>>>,
    /// Package full names ticked for removal.
    remove: HashSet<String>,
}

impl DebloatState {
    /// After Apply: start fresh from what Windows now reports.
    pub fn applied(&mut self) {
        self.want.clear();
        self.remove.clear();
        self.preset = None;
        self.apps = None;
    }

    fn poll_apps(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.apps_rx
            && let Ok(v) = rx.try_recv()
        {
            self.apps = Some(v);
            self.apps_rx = None;
        }
        if self.apps.is_none() && self.apps_rx.is_none() {
            let (tx, rx) = channel();
            let c = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(appx::list());
                c.request_repaint();
            });
            self.apps_rx = Some(rx);
        }
    }
}

const PRESETS: [(&str, &str); 4] = [
    ("Recommended", "Privacy, ads and nags off. Safe on any PC."),
    (
        "Gaming",
        "Recommended, plus fewer background jobs and a snappier desktop.",
    ),
    ("Minimal", "Only the handful of changes nobody misses."),
    (
        "Custom",
        "Start from where you are and flip switches yourself.",
    ),
];

fn preset_of(i: usize) -> Option<Preset> {
    [Preset::Recommended, Preset::Gaming, Preset::Minimal]
        .get(i)
        .copied()
}

fn preset_card(ui: &mut Ui, name: &str, guide: &str, selected: bool, size: egui::Vec2) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let hovered = resp.hovered();
    let fill = if selected {
        mix(SURFACE, ACCENT, 0.12)
    } else if hovered {
        SURFACE_HI
    } else {
        SURFACE
    };
    let stroke = if selected { ACCENT } else { BORDER };
    p.rect(
        rect,
        12.0,
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(14.0, 12.0));
    p.text(
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::new(14.0, semibold()),
        if selected { ACCENT } else { TEXT },
    );
    let galley = p.layout(
        guide.to_string(),
        egui::FontId::proportional(12.0),
        DIM,
        inner.width(),
    );
    p.galley(inner.left_top() + vec2(0.0, 22.0), galley, DIM);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if app.items.is_none() && !app.scanning {
        app.scanning = true;
        app.spawn(&ctx, || Msg::Scan(debloat::scan()));
    }
    app.debloat.poll_apps(&ctx);
    let busy = app.scanning || app.debloat_busy;
    let items: Vec<Item> = app
        .items
        .clone()
        .unwrap_or_default()
        .into_iter()
        // startup apps have their own page
        .filter(|i| i.category != Category::Startup)
        .collect();
    // what the PC needs but is off (an older Rustle, or a hand-picked switch): offered back,
    // startup apps included, so one Apply puts everything right
    let mistakes: Vec<Item> = app
        .items
        .iter()
        .flatten()
        .filter(|i| i.needed.is_some() && i.optimized)
        .cloned()
        .collect();
    // switched off by Rustle, on again now: a Windows update or the app itself put it back.
    // Defender exclusions are left out: without admin they read as empty, and a new game
    // folder makes the list incomplete without anything having come back.
    let came_back: Vec<Item> = app
        .items
        .iter()
        .flatten()
        .filter(|i| {
            i.needed.is_none()
                && !i.optimized
                && !matches!(i.kind, crate::debloat::Kind::DefenderExclusions { .. })
                && app.backup.find(&i.id).is_some()
        })
        .cloned()
        .collect();
    let plan_items: Vec<Item> = items
        .iter()
        .chain(
            mistakes
                .iter()
                .chain(&came_back)
                .filter(|i| i.category == Category::Startup),
        )
        .cloned()
        .collect();
    let (off, on) = debloat::plan(&plan_items, &app.debloat.want);
    let (n_off, n_on) = (off.len(), on.len());
    let n_remove = app.debloat.remove.len();
    let total = n_off + n_on + n_remove;

    // header: title, then what Apply would do and the two buttons
    let label = if total == 0 {
        "Apply".to_string()
    } else {
        format!("Apply {total} change{}", if total == 1 { "" } else { "s" })
    };
    let undo_n = app.backup.changes.len();
    let undo_all = format!("Undo all ({undo_n})");
    let mut actions = |ui: &mut Ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, &label, Tone::Primary, total > 0 && !busy).clicked() {
                let off: Vec<Item> = off.iter().map(|i| (*i).clone()).collect();
                let on: Vec<Item> = on.iter().map(|i| (*i).clone()).collect();
                let remove: Vec<String> = app.debloat.remove.iter().cloned().collect();
                app.debloat_busy = true;
                app.spawn(&ctx, move || {
                    let note = apply_changes(&off, &on, &remove);
                    Msg::DebloatChanged(Some(note))
                });
            }
            ui.add_space(8.0);
            if button(ui, "Discard", Tone::Quiet, total > 0 && !busy).clicked() {
                app.debloat.want.clear();
                app.debloat.remove.clear();
                app.debloat.preset = None;
            }
            ui.add_space(8.0);
            let has_last = !app.backup.applies.is_empty();
            if button(ui, "Undo last Apply", Tone::Quiet, !busy && has_last)
                .on_hover_text("Put back only what the last Apply changed")
                .clicked()
            {
                let all = app.items.clone().unwrap_or_default();
                app.debloat_busy = true;
                app.spawn(&ctx, move || {
                    let mut b = Backup::load();
                    let (ok, failed) = debloat::undo_last(&all, &mut b);
                    Msg::DebloatChanged(Some(if failed == 0 {
                        format!("Undid the last Apply: {ok} switches put back.")
                    } else {
                        format!("Undid {ok} switches; {failed} could not be put back.")
                    }))
                });
            }
            ui.add_space(8.0);
            if button(ui, &undo_all, Tone::Quiet, !busy && undo_n > 0)
                .on_hover_text("Put back every switch Rustle has changed, startup apps included")
                .clicked()
            {
                app.debloat_busy = true;
                app.spawn(&ctx, || {
                    let mut b = Backup::load();
                    let (ok, failed) = debloat::undo_all(&mut b);
                    Msg::DebloatChanged(Some(if failed == 0 {
                        format!("Put back {ok} changes.")
                    } else {
                        format!("Put back {ok} changes; {failed} could not be undone.")
                    }))
                });
            }
            if busy {
                ui.spinner();
            }
        });
    };
    let mut beside = false;
    ui.horizontal(|ui| {
        let done = items.iter().filter(|i| i.optimized).count();
        let chip = format!("{done} of {} done", items.len());
        super::page_title(
            ui,
            "Debloat",
            (!items.is_empty()).then_some((chip.as_str(), REST)),
        );
        // four buttons, 18 px apart, and the spinner
        let buttons: f32 = [&label, "Discard", "Undo last Apply", &undo_all]
            .iter()
            .map(|l| button_width(ui, l))
            .sum();
        beside = ui.available_width() >= buttons + 54.0 + if busy { 28.0 } else { 0.0 };
        if beside {
            actions(ui);
        }
    });
    if !beside {
        ui.horizontal(|ui| actions(ui));
    }
    ui.label(dim(if total == 0 {
        "Pick a preset or flip switches. Nothing changes until you press Apply.".to_string()
    } else {
        let mut parts = Vec::new();
        if n_off > 0 {
            parts.push(format!("{n_off} switched off"));
        }
        if n_on > 0 {
            parts.push(format!("{n_on} switched back on"));
        }
        if n_remove > 0 {
            parts.push(format!(
                "{n_remove} app{} removed",
                if n_remove == 1 { "" } else { "s" }
            ));
        }
        format!(
            "Apply will make {}. A restore point is made first.",
            parts.join(", ")
        )
    }));
    ui.add_space(14.0);

    // what the last Apply measured, and anything that broke since
    if let Some(last) = app.backup.applies.last().cloned() {
        let broke = last
            .latest()
            .map(|now| debloat::problems(&last.before, now))
            .unwrap_or_default();
        if !broke.is_empty()
            && notice(
                ui,
                DANGER,
                "Something stopped working after the last Apply",
                &broke.join(". "),
                "Undo last Apply",
                !busy,
            )
        {
            let all = app.items.clone().unwrap_or_default();
            app.debloat_busy = true;
            app.spawn(&ctx, move || {
                let mut b = Backup::load();
                let (ok, _) = debloat::undo_last(&all, &mut b);
                Msg::DebloatChanged(Some(format!(
                    "Undid the last Apply: {ok} switches put back."
                )))
            });
        }
        before_after(ui, &last);
        ui.add_space(14.0);
    }

    if !mistakes.is_empty() {
        let names: Vec<String> = mistakes
            .iter()
            .map(|i| {
                format!(
                    "{} ({})",
                    debloat::friendly(&i.title),
                    i.needed.unwrap_or("")
                )
            })
            .collect();
        let queued = mistakes
            .iter()
            .all(|i| app.debloat.want.get(&i.id) == Some(&false));
        let n = mistakes.len();
        if notice(
            ui,
            WARN,
            &format!(
                "{n} thing{} your PC needs {} switched off",
                if n == 1 { "" } else { "s" },
                if n == 1 { "is" } else { "are" }
            ),
            &names.join(", "),
            if queued {
                "Queued: press Apply"
            } else {
                "Turn back on"
            },
            !queued && !busy,
        ) {
            for i in &mistakes {
                app.debloat.want.insert(i.id.clone(), false);
            }
        }
    }

    if !came_back.is_empty() {
        let names: Vec<String> = came_back
            .iter()
            .map(|i| debloat::friendly(&i.title))
            .collect();
        let queued = came_back
            .iter()
            .all(|i| app.debloat.want.get(&i.id) == Some(&true));
        let n = came_back.len();
        if notice(
            ui,
            ACCENT,
            &format!("{n} switch{} came back on", if n == 1 { "" } else { "es" }),
            &format!(
                "A Windows update or the app itself turned {} back on: {}",
                if n == 1 { "it" } else { "them" },
                names.join(", ")
            ),
            if queued {
                "Queued: press Apply"
            } else {
                "Switch off again"
            },
            !queued && !busy,
        ) {
            for i in &came_back {
                app.debloat.want.insert(i.id.clone(), true);
            }
        }
    }
    // presets
    let gap = 10.0;
    let w = ((ui.available_width() - gap * 3.0) / 4.0).max(120.0);
    // as tall as the longest guide needs at this width
    let guide_h = PRESETS
        .iter()
        .map(|(_, guide)| {
            let font = egui::FontId::proportional(12.0);
            let g = ui.painter().layout(guide.to_string(), font, DIM, w - 28.0);
            g.size().y
        })
        .fold(0.0, f32::max);
    let size = vec2(w, (guide_h + 46.0).max(84.0));
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, (name, guide)) in PRESETS.iter().enumerate() {
            if preset_card(ui, name, guide, app.debloat.preset == Some(i), size) {
                picked = Some(i);
            }
        }
    });
    if let Some(i) = picked {
        app.debloat.preset = Some(i);
        app.debloat.want.clear();
        if let Some(p) = preset_of(i) {
            for item in &items {
                if preset_picks(item, p) && !item.optimized {
                    app.debloat.want.insert(item.id.clone(), true);
                }
            }
        }
        // removing apps startles people more than a switch: always picked by hand
        app.debloat.remove = HashSet::new();
    }
    ui.add_space(16.0);

    if app.items.is_none() {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(dim("Reading what Windows is set to..."));
            });
        });
        return;
    }

    for cat in [
        Category::Privacy,
        Category::Windows,
        Category::Gaming,
        Category::Tasks,
        Category::Services,
    ] {
        let list: Vec<&Item> = items.iter().filter(|i| i.category == cat).collect();
        if list.is_empty() {
            continue;
        }
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, cat.title());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let done = list.iter().filter(|i| i.optimized).count();
                    ui.label(dim(format!("{done} of {} done", list.len())));
                });
            });
            ui.add_space(4.0);
            for item in list {
                ui.separator();
                tweak_row(app, ui, item, busy);
            }
        });
        ui.add_space(12.0);
    }

    apps_card(app, ui, busy);
    ui.add_space(12.0);
    ui.label(
        RichText::new(
            "Rustle never turns off Defender, BitLocker or Windows Update. \
             Every change is logged in %APPDATA%\\Rustle\\debloat-backup.json.",
        )
        .size(12.0)
        .color(FAINT),
    );
}

fn tweak_row(app: &mut App, ui: &mut Ui, item: &Item, busy: bool) {
    let wanted = app.debloat.want.get(&item.id).copied();
    let mut off = wanted.unwrap_or(item.optimized);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 70.0).max(100.0));
            ui.horizontal(|ui| {
                let name = debloat::friendly(&item.title);
                let g = elide(
                    ui,
                    &name,
                    egui::FontId::new(14.0, semibold()),
                    (ui.available_width() - 220.0).max(80.0),
                    TEXT,
                );
                let resp = ui.label(g);
                if name != item.title {
                    resp.on_hover_text(&item.title);
                }
                if item.needed.is_some() {
                    pill(ui, "Needed", if item.optimized { WARN } else { REST });
                } else if debloat::unknown(item) {
                    pill(ui, "Unknown", FAINT);
                } else if debloat::is_advanced(item) {
                    pill(ui, "Advanced", WARN);
                } else {
                    pill(ui, "Safe", REST);
                }
                if wanted.is_some_and(|w| w != item.optimized) {
                    pill(ui, "Pending", ACCENT);
                } else if app.backup.find(&item.id).is_some() {
                    ui.label(RichText::new("↺ undo anytime").size(11.5).color(FAINT));
                }
            });
            let (first, color) = match item.needed {
                Some(why) if item.optimized => (
                    format!("Your PC needs it for {why}. Switch it back on."),
                    WARN,
                ),
                Some(why) => (
                    format!("Your PC needs it for {why}. Rustle keeps it on."),
                    FAINT,
                ),
                None if debloat::unknown(item) && !item.optimized => (
                    format!(
                        "Rustle does not know what this does. Switch it off only if you do. ({})",
                        debloat::friendly(item.detail.lines().next().unwrap_or_default())
                    ),
                    FAINT,
                ),
                None => (
                    debloat::friendly(item.detail.lines().next().unwrap_or_default()),
                    FAINT,
                ),
            };
            let g = elide(
                ui,
                &first,
                egui::FontId::proportional(12.0),
                ui.available_width(),
                color,
            );
            let resp = ui.label(g);
            if item.detail.lines().count() > 1 || first != item.detail {
                resp.on_hover_text(&item.detail);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // something the PC needs can only be switched back on, never off
            let locked = item.needed.is_some() && !item.optimized;
            let resp = ui
                .add_enabled_ui(!busy && !locked, |ui| toggle(ui, &mut off))
                .inner;
            if resp.changed() {
                if off == item.optimized {
                    app.debloat.want.remove(&item.id);
                } else {
                    app.debloat.want.insert(item.id.clone(), off);
                }
                app.debloat.preset = Some(3);
            }
        });
    });
}

fn apps_card(app: &mut App, ui: &mut Ui, busy: bool) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Apps Windows put there");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(dim("Each comes back from the Microsoft Store"));
            });
        });
        ui.add_space(8.0);
        let Some(apps) = app.debloat.apps.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(dim("Looking for preinstalled apps..."));
            });
            return;
        };
        if apps.is_empty() {
            ui.label(dim("None left. This PC is already clean of them."));
            return;
        }
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (220.0 + gap))
            .floor()
            .max(1.0) as usize;
        let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
        for row in apps.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for a in row {
                    let ticked = app.debloat.remove.contains(&a.package);
                    if app_tile(ui, a, ticked, w, busy) {
                        if ticked {
                            app.debloat.remove.remove(&a.package);
                        } else {
                            app.debloat.remove.insert(a.package.clone());
                        }
                        app.debloat.preset = Some(3);
                    }
                }
            });
            ui.add_space(gap);
        }
    });
}

fn app_tile(ui: &mut Ui, a: &BloatApp, ticked: bool, w: f32, busy: bool) -> bool {
    let sense = if busy { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.0), sense);
    let p = ui.painter();
    let fill = if ticked {
        mix(SURFACE, ACCENT, 0.10)
    } else if resp.hovered() {
        SURFACE_HI
    } else {
        SURFACE
    };
    p.rect(
        rect,
        10.0,
        fill,
        Stroke::new(1.0, if ticked { ACCENT_DEEP } else { BORDER }),
        StrokeKind::Inside,
    );
    // tick box
    let b = egui::Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(16.0, 16.0));
    p.rect(
        b,
        4.0,
        if ticked { ACCENT } else { SURFACE_HI },
        Stroke::new(1.0, if ticked { ACCENT } else { BORDER_HI }),
        StrokeKind::Inside,
    );
    if ticked {
        let c = b.center();
        p.line_segment(
            [c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.0)],
            Stroke::new(1.8, ON_ACCENT),
        );
        p.line_segment(
            [c + vec2(-1.0, 3.0), c + vec2(4.5, -3.5)],
            Stroke::new(1.8, ON_ACCENT),
        );
    }
    let size = if a.bytes > 0 {
        fmt_mb(a.bytes as f64 / 1_048_576.0)
    } else {
        String::new()
    };
    let size_w = if size.is_empty() { 0.0 } else { 64.0 };
    let name_w = rect.width() - 40.0 - 12.0 - size_w;
    let name = elide(
        ui,
        a.display,
        egui::FontId::new(13.0, medium()),
        name_w,
        TEXT,
    );
    let h = name.size().y;
    let cut = name.text() != a.display;
    p.galley(rect.left_center() + vec2(38.0, -h / 2.0), name, TEXT);
    if !size.is_empty() {
        p.text(
            rect.right_center() - vec2(12.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            size,
            egui::FontId::new(12.0, medium()),
            FAINT,
        );
    }
    let resp = if cut {
        resp.on_hover_text(a.display)
    } else {
        resp
    };
    resp.on_hover_text(if a.junk {
        "Rarely used. Comes back from the Microsoft Store."
    } else {
        "Handy for some people, so no preset ticks it."
    })
    .clicked()
}

use debloat::preset_picks;

/// A tinted notice with one action on the right. Returns true when the action is pressed.
fn notice(
    ui: &mut Ui,
    color: egui::Color32,
    head: &str,
    body: &str,
    action: &str,
    enabled: bool,
) -> bool {
    let mut clicked = false;
    egui::Frame::new()
        .fill(mix(SURFACE, color, 0.10))
        .stroke(Stroke::new(1.0, mix(BORDER, color, 0.6)))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 210.0).max(200.0));
                    ui.label(
                        RichText::new(head)
                            .size(14.5)
                            .family(semibold())
                            .color(color),
                    );
                    ui.label(dim(body));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked = button(ui, action, Tone::Primary, enabled).clicked();
                });
            });
        });
    ui.add_space(14.0);
    clicked
}

/// The last Apply in numbers: before, and the latest measurement after (after a restart
/// once there has been one). Only what Windows can count; nothing is estimated.
fn before_after(ui: &mut Ui, last: &debloat::ApplyRecord) {
    let Some(now) = last.latest() else {
        return;
    };
    let restarted = last.after_boot.is_some();
    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Last Apply, measured");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(dim(if restarted {
                    "before → after a restart"
                } else {
                    "before → right after. Restart to measure startup."
                }));
            });
        });
        ui.add_space(8.0);
        let b = &last.before;
        let ms =
            |v: Option<u64>| v.map_or("-".to_string(), |m| format!("{:.1} s", m as f64 / 1000.0));
        let rows = [
            (
                "Apps starting with Windows",
                b.startup_on.to_string(),
                now.startup_on.to_string(),
            ),
            (
                "Processes running",
                b.processes.to_string(),
                now.processes.to_string(),
            ),
            (
                "RAM in use",
                format!("{:.1} GB", b.ram_used_gb),
                format!("{:.1} GB", now.ram_used_gb),
            ),
            (
                "Last Windows start",
                ms(b.boot_ms),
                if restarted {
                    ms(now.boot_ms)
                } else {
                    "after a restart".into()
                },
            ),
        ];
        ui.columns(rows.len(), |cols| {
            for (c, (label, was, is)) in cols.iter_mut().zip(rows) {
                // columns justify their text, which spreads a wrapped label's letters apart
                c.vertical(|c| {
                    c.label(RichText::new(label).size(12.0).color(FAINT));
                    c.label(
                        RichText::new(format!("{was} → {is}"))
                            .size(15.0)
                            .family(semibold()),
                    );
                });
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Processes and RAM move all the time; startup apps and Windows' own start time are the steady numbers.",
            )
            .size(11.5)
            .color(FAINT),
        );
    });
}

/// One Debloat Apply: a restore point, the switches, Store apps, measured before and after and
/// recorded so it can be undone on its own. Returns the line to show. Also used by the welcome.
pub fn apply_changes(off: &[Item], on: &[Item], remove: &[String]) -> String {
    let before = debloat::vitals();
    let point = crate::sys::system::restore_point("Rustle debloat");
    let mut b = Backup::load();
    let mut failed: Vec<String> = Vec::new();
    let (mut done_off, mut done_on) = (Vec::new(), Vec::new());
    for item in off {
        match debloat::optimize(item, &mut b) {
            Ok(()) => done_off.push(item.id.clone()),
            Err(_) => failed.push(item.title.clone()),
        }
    }
    for item in on {
        match debloat::revert(item, &mut b) {
            Ok(()) => done_on.push(item.id.clone()),
            Err(_) => failed.push(item.title.clone()),
        }
    }
    if !done_off.is_empty() || !done_on.is_empty() {
        let after = debloat::vitals();
        let broke = debloat::problems(&before, &after);
        b.record_apply(debloat::ApplyRecord {
            at: before.at,
            off: done_off,
            on: done_on,
            before,
            after: Some(after),
            after_boot: None,
        });
        if !broke.is_empty() {
            failed.push(format!("check: {}", broke.join("; ")));
        }
    }
    b.save();
    let tweaks_ok = off.len() + on.len() - failed.len();
    let removed = remove.iter().filter(|p| appx::remove(p)).count();
    if removed < remove.len() {
        failed.push(format!("{} app(s)", remove.len() - removed));
    }
    let done = tweaks_ok + removed;
    let mut note = format!("Done: {done} change{}.", if done == 1 { "" } else { "s" });
    if !point {
        note.push_str(" No restore point (Windows allows one a day, or it is off); every switch still has its own undo.");
    }
    if !failed.is_empty() {
        note.push_str(&format!(" Windows refused: {}.", failed.join(", ")));
    }
    note
}
