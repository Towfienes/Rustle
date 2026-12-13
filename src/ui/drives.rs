// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! "This PC" on the Disk page: every drive as a card, with what it is, how full it is and when
//! its map was read. Click one to open its map. Nothing is read until then.

use super::theme::*;
use super::{App, page_title};
use crate::engine::disk::{ago, fmt_bytes};
use crate::sys::drives::{Drive, Kind};
use eframe::egui::{
    self, Align2, FontFamily, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

const CARD_H: f32 = 124.0;
const GAP: f32 = 16.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let all = &app.drives.drives;
    let n = all.len();
    let chip = (n > 0).then(|| format!("{n} drive{}", if n == 1 { "" } else { "s" }));
    page_title(ui, "Disk", chip.as_deref().map(|c| (c, REST)));
    ui.add_space(14.0);
    if let Some(note) = app.disk.note() {
        ui.label(RichText::new(note).size(12.5).color(WARN));
        ui.add_space(10.0);
    }
    if all.is_empty() {
        ui.label(dim("Looking for drives…"));
        return;
    }
    let width = ui.available_width();
    let cols = if width >= 720.0 { 2 } else { 1 };
    let w = (width - GAP * (cols - 1) as f32) / cols as f32;
    let mut open = None;
    for row in all.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for d in row {
                if drive_card(ui, d, w) {
                    open = Some(d.clone());
                }
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
    ui.add_space(8.0);
    ui.label(
        RichText::new("USB drives show up here as soon as you plug them in, and are only read when you open them.")
            .size(12.0)
            .color(FAINT),
    );
    if let Some(d) = open {
        app.disk.open(&ctx, &d);
    }
}

/// True when clicked.
fn drive_card(ui: &mut Ui, d: &Drive, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, CARD_H), Sense::click());
    let on = resp.hovered() || resp.has_focus();
    let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.12);
    let p = ui.painter();
    let edge = if resp.has_focus() {
        Stroke::new(1.5, ACCENT)
    } else {
        Stroke::new(1.0, mix(BORDER, TEXT, 0.25 * t))
    };
    p.rect(
        r,
        14.0,
        mix(SURFACE, SURFACE_HI, t),
        edge,
        StrokeKind::Inside,
    );
    let inner = r.shrink(20.0);
    let small = |size| FontId::new(size, FontFamily::Proportional);
    let name = elide(
        ui,
        &d.title(),
        FontId::new(16.0, semibold()),
        inner.width() - 150.0,
        TEXT,
    );
    p.galley(inner.min - vec2(0.0, 2.0), name, TEXT);
    let what = match d.kind {
        Kind::Internal if d.spins => "Built-in hard disk",
        Kind::Internal => "Built-in drive",
        Kind::External => "External drive",
        Kind::Stick => "USB stick or card",
    };
    p.text(
        pos2(inner.left(), inner.top() + 21.0),
        Align2::LEFT_TOP,
        format!("{what}, {}", d.fs),
        small(12.5),
        DIM,
    );
    let read = std::fs::metadata(super::disk::cache_file(d))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map_or("Not read yet".into(), |e| {
            format!("Read {}", ago(e.as_secs()))
        });
    p.text(
        inner.right_top(),
        Align2::RIGHT_TOP,
        read,
        small(12.0),
        FAINT,
    );
    let used = (d.used() as f64 / d.total as f64) as f32;
    let color = if used > 0.9 { WARN } else { REST };
    let bar = Rect::from_min_size(
        pos2(inner.left(), inner.bottom() - 28.0),
        vec2(inner.width(), 8.0),
    );
    p.rect_filled(bar, 4.0, BORDER);
    let full = Rect::from_min_size(bar.min, vec2((bar.width() * used).max(8.0), 8.0));
    p.rect_filled(full, 4.0, color);
    p.text(
        inner.left_bottom(),
        Align2::LEFT_BOTTOM,
        format!("{} free of {}", fmt_bytes(d.free), fmt_bytes(d.total)),
        small(12.5),
        TEXT,
    );
    p.text(
        inner.right_bottom(),
        Align2::RIGHT_BOTTOM,
        format!("{:.0}% full", used * 100.0),
        small(12.5),
        DIM,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
