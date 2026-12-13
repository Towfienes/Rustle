// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! "Patina" look: warm graphite surfaces, copper for working, verdigris for resting,
//! amber for games. Inter, embedded (OFL, see assets/fonts). Plus the handful of widgets
//! the app draws itself.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect,
    Response, RichText, Sense, Shadow, Stroke, StrokeKind, Ui, pos2, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x15, 0x13, 0x16);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x1C, 0x1A, 0x1E);
pub const SURFACE: Color32 = Color32::from_rgb(0x1E, 0x1B, 0x20);
pub const SURFACE_HI: Color32 = Color32::from_rgb(0x29, 0x26, 0x2B);
pub const BORDER: Color32 = Color32::from_rgb(0x32, 0x2E, 0x34);
pub const BORDER_HI: Color32 = Color32::from_rgb(0x4D, 0x46, 0x4F);
pub const TEXT: Color32 = Color32::from_rgb(0xF2, 0xEC, 0xE6);
pub const DIM: Color32 = Color32::from_rgb(0xAB, 0xA2, 0xA6);
pub const FAINT: Color32 = Color32::from_rgb(0x8D, 0x84, 0x89);
/// Copper: working, primary actions.
pub const ACCENT: Color32 = Color32::from_rgb(0xE5, 0x8A, 0x60);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x8C, 0x4A, 0x31);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x23, 0x14, 0x0C);
/// Verdigris: resting, saved, done.
pub const REST: Color32 = Color32::from_rgb(0x85, 0xC2, 0xAC);
/// Amber: games and caution.
pub const WARN: Color32 = Color32::from_rgb(0xEB, 0xBA, 0x6A);
pub const GAME: Color32 = WARN;
pub const WINDOWS: Color32 = Color32::from_rgb(0x5E, 0x56, 0x60);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x80);

pub const SEMIBOLD: &str = "semibold";
pub const MEDIUM: &str = "medium";

pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

pub fn medium() -> FontFamily {
    FontFamily::Name(MEDIUM.into())
}

/// Solid mix of `a` toward `b` (no alpha: cheaper to paint and matches Figma's block colours).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, key: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(key.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        &mut fonts,
        "inter",
        include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    );
    add(
        &mut fonts,
        "inter-medium",
        include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    );
    add(
        &mut fonts,
        "inter-semibold",
        include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    );
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let chain = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts
        .families
        .insert(FontFamily::Proportional, chain("inter"));
    fonts.families.insert(medium(), chain("inter-medium"));
    fonts.families.insert(semibold(), chain("inter-semibold"));

    // paths and process names: the system's Cascadia Mono, not embedded
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mono = std::fs::read(format!(r"{windir}\Fonts\CascadiaMono.ttf"))
        .or_else(|_| std::fs::read(format!(r"{windir}\Fonts\consola.ttf")));
    if let Ok(m) = mono {
        fonts
            .font_data
            .insert("mono".into(), Arc::new(FontData::from_owned(m)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "mono".into());
    }
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        use egui::TextStyle::*;
        style.text_styles = [
            (Heading, FontId::new(28.0, semibold())),
            (Body, FontId::new(13.5, FontFamily::Proportional)),
            (Button, FontId::new(13.5, medium())),
            (Small, FontId::new(12.0, FontFamily::Proportional)),
            (Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size = vec2(36.0, 26.0);
        style.spacing.slider_width = 220.0;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(TEXT);
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(16);
        v.window_shadow = Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(140),
        };
        v.popup_shadow = Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(120),
        };
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = Color32::from_rgb(0x12, 0x10, 0x13);
        v.faint_bg_color = SURFACE_HI;
        v.selection.bg_fill = ACCENT_DEEP;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;

        let w = &mut v.widgets;
        for (wv, fill) in [
            (&mut w.noninteractive, SURFACE),
            (&mut w.inactive, SURFACE_HI),
            (&mut w.hovered, Color32::from_rgb(0x31, 0x2D, 0x33)),
            (&mut w.active, Color32::from_rgb(0x3A, 0x34, 0x37)),
            (&mut w.open, SURFACE_HI),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.corner_radius = CornerRadius::same(8);
            wv.bg_stroke = Stroke::new(1.0, BORDER);
            wv.fg_stroke = Stroke::new(1.0, TEXT);
        }
        w.noninteractive.fg_stroke = Stroke::new(1.0, DIM);
        w.hovered.bg_stroke = Stroke::new(1.0, BORDER_HI);
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    });
}

/// A rounded surface with a hairline border.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(14)
        .inner_margin(Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // always stack, whatever layout the card sits in
            ui.vertical(add).inner
        })
        .inner
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(15.0)
            .family(semibold())
            .color(TEXT),
    );
}

pub fn eyebrow(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.5)
            .family(medium())
            .extra_letter_spacing(0.8)
            .color(FAINT),
    );
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(DIM)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Quiet,
    Danger,
}

/// Width of a page's side column: a third of the room, never under 232 or over `max`. The
/// main column takes exactly what is left, so the two never run past the window.
pub fn side_width(room: f32, max: f32) -> f32 {
    (room * 0.32).clamp(232.0, max)
}

/// A button's label. Stacked in a column too narrow for it, it wraps onto more lines.
fn button_label(ui: &Ui, label: &str, color: Color32) -> Arc<egui::Galley> {
    let width = if ui.layout().is_vertical() {
        (ui.available_width() - 32.0).max(40.0)
    } else {
        f32::INFINITY
    };
    let font = FontId::new(14.0, semibold());
    let mut job = egui::text::LayoutJob::simple(label.to_owned(), font, color, width);
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

fn button_size(label: &egui::Galley) -> egui::Vec2 {
    vec2(label.size().x + 32.0, (label.size().y + 18.0).max(36.0))
}

/// How wide `button` draws this label on one line.
pub fn button_width(ui: &Ui, label: &str) -> f32 {
    let font = FontId::new(14.0, semibold());
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, TEXT);
    galley.size().x + 32.0
}

/// Where a centred label goes in `rect`.
fn label_pos(rect: Rect, label: &egui::Galley) -> Pos2 {
    pos2(rect.center().x, rect.center().y - label.size().y / 2.0)
}

/// A painted button with a press state; the hit area is never smaller than 36 px tall.
pub fn button(ui: &mut Ui, label: &str, tone: Tone, enabled: bool) -> Response {
    let size = button_size(&button_label(ui, label, TEXT));
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let hover = enabled && resp.hovered();
        let press = enabled && resp.is_pointer_button_down_on();
        let (fill, text, stroke) = match tone {
            Tone::Primary => (
                if hover {
                    Color32::from_rgb(0xF0, 0xA2, 0x7E)
                } else {
                    ACCENT
                },
                ON_ACCENT,
                Stroke::NONE,
            ),
            Tone::Quiet => (
                if hover { SURFACE_HI } else { SURFACE },
                TEXT,
                Stroke::new(1.0, if hover { BORDER_HI } else { BORDER }),
            ),
            Tone::Danger => (
                if hover {
                    Color32::from_rgb(0x4A, 0x26, 0x26)
                } else {
                    Color32::from_rgb(0x36, 0x1E, 0x20)
                },
                DANGER,
                Stroke::new(1.0, DANGER.gamma_multiply(0.5)),
            ),
        };
        let fill = if enabled {
            fill
        } else {
            fill.gamma_multiply(0.4)
        };
        let r = if press { rect.shrink(1.0) } else { rect };
        ui.painter().rect(r, 10.0, fill, stroke, StrokeKind::Inside);
        let galley = button_label(
            ui,
            label,
            if enabled {
                text
            } else {
                text.gamma_multiply(0.5)
            },
        );
        ui.painter().galley(label_pos(r, &galley), galley, text);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// iOS-style switch, animated.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let track = mix(Color32::from_rgb(0x3B, 0x36, 0x3D), ACCENT, t);
        ui.painter()
            .rect(rect, 11.0, track, Stroke::NONE, StrokeKind::Inside);
        let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
        ui.painter().circle_filled(
            pos2(x, rect.center().y),
            8.0,
            if *on { ON_ACCENT } else { DIM },
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A process-name chip with a remove "x". Returns true when removed.
pub fn chip(ui: &mut Ui, text: &str) -> bool {
    let font = FontId::new(13.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT);
    let size = vec2(galley.size().x + 38.0, 28.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let x_rect =
        Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, 22.0));
    let x_resp = ui.interact(x_rect, ui.scope_id().with(("chip", text)), Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            14.0,
            SURFACE_HI,
            Stroke::new(1.0, BORDER),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
            galley,
            TEXT,
        );
        let c = if x_resp.hovered() { DANGER } else { FAINT };
        if x_resp.hovered() {
            ui.painter()
                .circle_filled(x_rect.center(), 9.0, Color32::from_rgb(0x36, 0x1E, 0x20));
        }
        let d = 3.5;
        let m = x_rect.center();
        ui.painter()
            .line_segment([m + vec2(-d, -d), m + vec2(d, d)], Stroke::new(1.5, c));
        ui.painter()
            .line_segment([m + vec2(-d, d), m + vec2(d, -d)], Stroke::new(1.5, c));
    }
    x_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// A small status pill: coloured dot plus label, cut when the room is short.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) {
    let font = FontId::new(12.0, semibold());
    let galley = elide(ui, text, font, ui.available_width() - 28.0, color);
    let size = vec2(galley.size().x + 28.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if galley.text() != text {
        resp.on_hover_text(text);
    }
    ui.painter().rect(
        rect,
        11.0,
        color.gamma_multiply(0.14),
        Stroke::NONE,
        StrokeKind::Inside,
    );
    ui.painter()
        .circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.5, color);
    ui.painter().galley(
        pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
}

/// A soft line chart filling `rect`: the line plus a faint wash under it. `max` is the top.
pub fn sparkline(ui: &Ui, rect: Rect, values: &[f32], max: f32, color: Color32) {
    if values.len() < 2 || rect.width() < 4.0 {
        return;
    }
    let p = ui.painter_at(rect);
    let n = values.len();
    let step = rect.width() / (n - 1) as f32;
    let pts: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let t = (v / max.max(0.001)).clamp(0.0, 1.0);
            pos2(
                rect.left() + i as f32 * step,
                rect.bottom() - t * rect.height(),
            )
        })
        .collect();
    // wash: one quad per segment, solid and dim (cheap, no gradients)
    let wash = mix(SURFACE, color, 0.12);
    let mut mesh = egui::Mesh::default();
    for w in pts.windows(2) {
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(w[0], wash);
        mesh.colored_vertex(w[1], wash);
        mesh.colored_vertex(pos2(w[1].x, rect.bottom()), wash);
        mesh.colored_vertex(pos2(w[0].x, rect.bottom()), wash);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }
    p.add(egui::Shape::mesh(mesh));
    p.add(egui::Shape::line(pts, Stroke::new(1.5, color)));
}

fn segment_widths(ui: &Ui, items: &[&str]) -> Vec<f32> {
    items
        .iter()
        .map(|s| {
            ui.painter()
                .layout_no_wrap(s.to_string(), FontId::new(12.5, medium()), TEXT)
                .size()
                .x
                + 22.0
        })
        .collect()
}

/// How wide `segmented` draws these.
pub fn segmented_width(ui: &Ui, items: &[&str]) -> f32 {
    segment_widths(ui, items).iter().sum::<f32>() + 6.0
}

/// Pills in a track; returns the picked index when it changes.
pub fn segmented(ui: &mut Ui, items: &[&str], selected: usize) -> Option<usize> {
    let font = FontId::new(12.5, medium());
    let widths = segment_widths(ui, items);
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let (rect, track) = ui.allocate_exact_size(vec2(total, 30.0), Sense::hover());
    ui.painter()
        .rect(rect, 15.0, SURFACE_HI, Stroke::NONE, StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut picked = None;
    for (i, (label, w)) in items.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(*w, 24.0));
        let resp = ui
            .interact(r, track.id.with(("seg", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = i == selected;
        if on {
            ui.painter()
                .rect(r, 12.0, BORDER_HI, Stroke::NONE, StrokeKind::Inside);
        }
        let c = if on || resp.hovered() { TEXT } else { DIM };
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            c,
        );
        if resp.clicked() && !on {
            picked = Some(i);
        }
        x += w;
    }
    picked
}

/// Big number with a small unit after it, baseline-aligned.
pub fn big_number(ui: &mut Ui, value: &str, unit: &str, size: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(value)
                .size(size)
                .family(semibold())
                .extra_letter_spacing(-size * 0.03)
                .color(TEXT),
        );
        ui.add(egui::Label::new(RichText::new(unit).size(13.0).color(DIM)));
    });
}

/// Line icons drawn with strokes: crisp at any DPI and nothing to load.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Grid,
    Chip,
    Disk,
    Sparkle,
    Power,
    Shield,
    Sliders,
    Moon,
    Pad,
    Cpu,
    Gpu,
}

pub fn draw_icon(p: &egui::Painter, c: Pos2, size: f32, icon: Icon, color: Color32) {
    let s = size / 16.0;
    let st = Stroke::new(1.4, color);
    let r = |x: f32, y: f32, w: f32, h: f32| {
        Rect::from_min_size(pos2(c.x + x * s, c.y + y * s), vec2(w * s, h * s))
    };
    let line = |a: (f32, f32), b: (f32, f32)| {
        p.line_segment(
            [
                pos2(c.x + a.0 * s, c.y + a.1 * s),
                pos2(c.x + b.0 * s, c.y + b.1 * s),
            ],
            st,
        );
    };
    match icon {
        Icon::Grid => {
            for (x, y) in [(-7.0, -7.0), (1.0, -7.0), (-7.0, 1.0), (1.0, 1.0)] {
                p.rect_stroke(r(x, y, 6.0, 6.0), 1.5 * s, st, StrokeKind::Inside);
            }
        }
        Icon::Chip => {
            p.rect_stroke(r(-7.0, -4.0, 14.0, 8.0), 2.0 * s, st, StrokeKind::Inside);
            for x in [-4.0, -1.0, 2.0, 5.0] {
                line((x, 4.0), (x, 6.5));
            }
        }
        Icon::Disk => {
            p.rect_stroke(r(-7.0, -2.0, 14.0, 7.0), 2.0 * s, st, StrokeKind::Inside);
            line((-5.0, -2.0), (-3.0, -6.0));
            line((5.0, -2.0), (3.0, -6.0));
            line((-3.0, -6.0), (3.0, -6.0));
            p.circle_filled(pos2(c.x + 4.0 * s, c.y + 1.5 * s), 1.0 * s, color);
        }
        Icon::Sparkle => {
            line((0.0, -7.0), (0.0, 7.0));
            line((-7.0, 0.0), (7.0, 0.0));
            line((-3.5, -3.5), (3.5, 3.5));
            line((-3.5, 3.5), (3.5, -3.5));
        }
        Icon::Power => {
            p.add(egui::Shape::circle_stroke(c, 6.0 * s, st));
            p.rect_filled(r(-2.0, -8.5, 4.0, 6.0), 0.0, SIDEBAR);
            line((0.0, -7.5), (0.0, -1.0));
        }
        Icon::Shield => {
            let pts = [
                (0.0, -7.0),
                (6.0, -4.5),
                (5.0, 3.0),
                (0.0, 7.0),
                (-5.0, 3.0),
                (-6.0, -4.5),
            ];
            let pts: Vec<Pos2> = pts
                .iter()
                .map(|(x, y)| pos2(c.x + x * s, c.y + y * s))
                .collect();
            p.add(egui::Shape::closed_line(pts, st));
        }
        Icon::Sliders => {
            line((-7.0, -3.5), (7.0, -3.5));
            line((-7.0, 3.5), (7.0, 3.5));
            p.circle_filled(pos2(c.x + 3.0 * s, c.y - 3.5 * s), 2.0 * s, color);
            p.circle_filled(pos2(c.x - 3.0 * s, c.y + 3.5 * s), 2.0 * s, color);
        }
        Icon::Moon => {
            p.circle_filled(c, 6.0 * s, color);
            p.circle_filled(pos2(c.x + 3.0 * s, c.y - 2.5 * s), 5.0 * s, SIDEBAR);
        }
        Icon::Pad => {
            p.rect_stroke(r(-8.0, -4.5, 16.0, 9.0), 4.5 * s, st, StrokeKind::Inside);
            line((-5.0, 0.0), (-2.0, 0.0));
            line((-3.5, -1.5), (-3.5, 1.5));
            p.circle_filled(pos2(c.x + 3.5 * s, c.y), 1.1 * s, color);
        }
        Icon::Cpu => {
            p.rect_stroke(r(-5.0, -5.0, 10.0, 10.0), 2.0 * s, st, StrokeKind::Inside);
            for v in [-2.5, 2.5] {
                line((v, -5.0), (v, -7.5));
                line((v, 5.0), (v, 7.5));
                line((-5.0, v), (-7.5, v));
                line((5.0, v), (7.5, v));
            }
        }
        Icon::Gpu => {
            p.rect_stroke(r(-7.5, -4.5, 15.0, 9.0), 2.0 * s, st, StrokeKind::Inside);
            p.add(egui::Shape::circle_stroke(
                pos2(c.x + 1.5 * s, c.y),
                2.5 * s,
                st,
            ));
            line((-5.0, -1.5), (-3.0, -1.5));
        }
    }
}

/// A little coloured square with the app's first letter, for apps whose exe has no icon.
pub fn avatar_at(ui: &Ui, rect: Rect, name: &str, color: Color32) {
    ui.painter().rect(
        rect,
        6.0,
        mix(SURFACE_HI, color, 0.22),
        Stroke::NONE,
        StrokeKind::Inside,
    );
    let letter: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        FontId::new(11.5, semibold()),
        mix(TEXT, color, 0.35),
    );
}

pub fn fmt_mb(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

pub fn fmt_dur(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        _ => format!("{} h {} min", secs / 3600, (secs % 3600) / 60),
    }
}

/// One line, cut with "…" when it does not fit.
pub fn elide(
    ui: &Ui,
    text: &str,
    font: FontId,
    width: f32,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= width {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let s: String = chars[..n].iter().collect::<String>() + "…";
        let g = ui.painter().layout_no_wrap(s, font.clone(), color);
        if g.size().x <= width {
            return g;
        }
    }
    ui.painter().layout_no_wrap("…".into(), font, color)
}

/// Slide something inside a list or map. Only its offset from `base` (the top of the list)
/// animates, so scrolling or resizing moves everything together instead of dragging behind.
pub fn glide(ctx: &egui::Context, id: egui::Id, base: f32, offset: f32, secs: f32) -> f32 {
    base + ctx.animate_value_with_time(id, offset, secs)
}

/// Seconds a "hold to delete forever" button must be pressed.
pub const HOLD_SECS: f64 = 1.5;

/// A danger button that fires once after HOLD_SECS of pressing, filling as it goes, so a
/// permanent delete never happens on a stray click. `held` keeps when the press began.
pub fn hold_button(ui: &mut Ui, label: &str, held: &mut Option<f64>, enabled: bool) -> bool {
    let g = button_label(ui, label, DANGER);
    let (rect, resp) = ui.allocate_exact_size(button_size(&g), Sense::click_and_drag());
    let now = ui.input(|i| i.time);
    if enabled && resp.is_pointer_button_down_on() {
        held.get_or_insert(now);
    } else {
        *held = None;
    }
    let t = held.map_or(0.0, |s| ((now - s) / HOLD_SECS).clamp(0.0, 1.0)) as f32;
    let p = ui.painter();
    let border = if enabled {
        DANGER.gamma_multiply(0.7)
    } else {
        BORDER
    };
    p.rect(
        rect,
        8.0,
        SURFACE,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    if t > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * t, rect.height()));
        p.rect(
            fill,
            8.0,
            DANGER.gamma_multiply(0.28),
            Stroke::NONE,
            StrokeKind::Inside,
        );
        ui.ctx().request_repaint();
    }
    let c = if enabled { DANGER } else { FAINT };
    p.galley(label_pos(rect, &g), g, c);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Press and hold for 1.5 s. This cannot be undone.");
    }
    if t >= 1.0 {
        *held = None;
        return true;
    }
    false
}

/// Like `elide`, but gives up when fewer than 4 characters would show: a block reading "1..."
/// says nothing, an empty one at least stays clean.
pub fn fit(
    ui: &Ui,
    text: &str,
    font: FontId,
    width: f32,
    color: Color32,
) -> Option<std::sync::Arc<egui::Galley>> {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= width {
        return Some(full);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 4 {
        n -= 1;
        let s: String = chars[..n].iter().collect::<String>() + "…";
        let g = ui.painter().layout_no_wrap(s, font.clone(), color);
        if g.size().x <= width {
            return Some(g);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run frames at the given times and bases; return what `glide` gave each frame.
    fn frames(steps: &[(f64, f32, f32)]) -> Vec<f32> {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("row");
        let mut got = Vec::new();
        for &(t, base, offset) in steps {
            let raw = egui::RawInput {
                time: Some(t),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| got.push(glide(ui.ctx(), id, base, offset, 0.28)));
            out.textures_delta.clear(); // no renderer in tests
        }
        got
    }

    #[test]
    fn glide_follows_scroll_instantly() {
        // the page scrolls up 40 px between frames; the row's place in the list is unchanged
        let got = frames(&[
            (0.0, 100.0, 40.0),
            (0.016, 100.0, 40.0),
            (0.032, 60.0, 40.0),
        ]);
        assert_eq!(got[2], 100.0, "row drags behind the scroll: {got:?}");
    }

    #[test]
    fn glide_still_animates_a_move_in_the_list() {
        let got = frames(&[
            (0.0, 100.0, 0.0),
            (0.016, 100.0, 0.0),
            (0.05, 100.0, 38.0),
            (0.12, 100.0, 38.0),
        ]);
        assert!(
            got[3] > 100.0 && got[3] < 138.0,
            "a reorder should glide: {got:?}"
        );
    }
}
