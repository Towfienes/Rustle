//! "Quiet night" look: deep navy surfaces, one moonlight-teal accent,
//! Segoe UI Variable. Plus the handful of widgets the app draws itself.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect,
    Response, RichText, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(9, 16, 36);
pub const SIDEBAR: Color32 = Color32::from_rgb(11, 20, 44);
pub const SURFACE: Color32 = Color32::from_rgb(15, 27, 56);
pub const SURFACE_HI: Color32 = Color32::from_rgb(21, 36, 72);
pub const BORDER: Color32 = Color32::from_rgb(31, 47, 86);
pub const TEXT: Color32 = Color32::from_rgb(230, 236, 247);
pub const DIM: Color32 = Color32::from_rgb(141, 155, 187);
pub const FAINT: Color32 = Color32::from_rgb(92, 106, 140);
pub const ACCENT: Color32 = Color32::from_rgb(110, 231, 214);
pub const ACCENT_DEEP: Color32 = Color32::from_rgb(56, 178, 163);
pub const ON_ACCENT: Color32 = Color32::from_rgb(6, 32, 30);
pub const REST: Color32 = Color32::from_rgb(160, 178, 255);
pub const WARN: Color32 = Color32::from_rgb(245, 186, 92);
pub const DANGER: Color32 = Color32::from_rgb(240, 122, 122);

pub const SEMIBOLD: &str = "semibold";

pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

fn load(path: &str) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let f = |name: &str| format!(r"{windir}\Fonts\{name}");

    let body = load(&f("SegUIVar.ttf")).or_else(|| load(&f("segoeui.ttf")));
    let strong = load(&f("seguisb.ttf")).or_else(|| load(&f("segoeuib.ttf")));
    let mono = load(&f("CascadiaMono.ttf")).or_else(|| load(&f("consola.ttf")));

    if let Some(b) = body {
        fonts
            .font_data
            .insert("body".into(), Arc::new(FontData::from_owned(b)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "body".into());
    }
    let mut sb = vec![];
    if let Some(s) = strong {
        fonts
            .font_data
            .insert("strong".into(), Arc::new(FontData::from_owned(s)));
        sb.push("strong".to_string());
    }
    sb.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts.families.insert(semibold(), sb);
    if let Some(m) = mono {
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
            (Heading, FontId::new(24.0, semibold())),
            (Body, FontId::new(14.0, FontFamily::Proportional)),
            (Button, FontId::new(14.0, FontFamily::Proportional)),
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
        v.extreme_bg_color = Color32::from_rgb(7, 13, 30);
        v.faint_bg_color = SURFACE_HI;
        v.selection.bg_fill = ACCENT_DEEP.gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;

        let w = &mut v.widgets;
        for (wv, fill) in [
            (&mut w.noninteractive, SURFACE),
            (&mut w.inactive, SURFACE_HI),
            (&mut w.hovered, Color32::from_rgb(28, 46, 90)),
            (&mut w.active, Color32::from_rgb(34, 56, 108)),
            (&mut w.open, SURFACE_HI),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.corner_radius = CornerRadius::same(8);
            wv.bg_stroke = Stroke::new(1.0, BORDER);
            wv.fg_stroke = Stroke::new(1.0, TEXT);
        }
        w.noninteractive.fg_stroke = Stroke::new(1.0, DIM);
        w.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DEEP);
        w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    });
}

/// A rounded surface with a hairline border.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(14)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(15.5)
            .family(semibold())
            .color(TEXT),
    );
}

pub fn eyebrow(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .family(semibold())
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

/// A painted button with a press state; the hit area is never smaller than 36 px tall.
pub fn button(ui: &mut Ui, label: &str, tone: Tone, enabled: bool) -> Response {
    let font = FontId::new(14.0, semibold());
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, TEXT);
    let size = vec2(galley.size().x + 32.0, 36.0);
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
                    Color32::from_rgb(140, 240, 226)
                } else {
                    ACCENT
                },
                ON_ACCENT,
                Stroke::NONE,
            ),
            Tone::Quiet => (
                if hover { SURFACE_HI } else { SURFACE },
                TEXT,
                Stroke::new(1.0, if hover { ACCENT_DEEP } else { BORDER }),
            ),
            Tone::Danger => (
                if hover {
                    Color32::from_rgb(70, 30, 42)
                } else {
                    Color32::from_rgb(52, 24, 36)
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
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::new(14.0, semibold()),
            if enabled {
                text
            } else {
                text.gamma_multiply(0.5)
            },
        );
        let pos = r.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, text);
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
        let track = lerp_color(Color32::from_rgb(38, 54, 92), ACCENT_DEEP, t);
        ui.painter()
            .rect(rect, 11.0, track, Stroke::NONE, StrokeKind::Inside);
        let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
        ui.painter().circle_filled(
            pos2(x, rect.center().y),
            8.0,
            if *on { Color32::WHITE } else { DIM },
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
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
                .circle_filled(x_rect.center(), 9.0, Color32::from_rgb(52, 24, 36));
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

/// A small status pill: coloured dot plus label.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) {
    let font = FontId::new(12.0, semibold());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size = vec2(galley.size().x + 28.0, 22.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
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

/// Horizontal meter: `used` of `total`, with the floor marked.
pub fn ram_bar(ui: &mut Ui, used_frac: f32, floor_frac: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5.0, Color32::from_rgb(26, 40, 78));
    let mut fill = rect;
    fill.set_width(rect.width() * used_frac.clamp(0.0, 1.0));
    let color = if used_frac > 1.0 - floor_frac {
        WARN
    } else {
        ACCENT
    };
    p.rect_filled(fill, 5.0, color);
    let x = rect.right() - rect.width() * floor_frac.clamp(0.0, 1.0);
    p.line_segment(
        [
            Pos2::new(x, rect.top() - 3.0),
            Pos2::new(x, rect.bottom() + 3.0),
        ],
        Stroke::new(1.5, TEXT.gamma_multiply(0.5)),
    );
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
    ui.painter().circle_stroke(
        rect.center(),
        7.0,
        Stroke::new(1.0, color.gamma_multiply(0.3)),
    );
}
