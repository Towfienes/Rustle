// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Startup: what starts with Windows, as blocks you drag down to the sleep shelf. Nothing is
//! uninstalled: Windows' own StartupApproved switch is flipped, with a backup to undo it.

use super::theme::*;
use super::{App, page_title};
use crate::debloat::{self, Backup, Item};
use eframe::egui::{
    self, Align2, Color32, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    vec2,
};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone)]
struct App1 {
    item: Item,
    /// Memory its processes hold right now, MB (0 when it is not running).
    ram_mb: f64,
}

enum Done {
    Found(Vec<App1>),
    Applied(usize, Vec<String>),
}

#[derive(Default)]
pub struct StartupState {
    apps: Option<Vec<App1>>,
    rx: Option<Receiver<Done>>,
    busy: bool,
    /// id -> wanted "off" (on the shelf), only where it differs from now.
    pending: HashMap<String, bool>,
    dragging: Option<String>,
    shelf: Option<Rect>,
    lane: Option<Rect>,
    note: Option<String>,
}

/// The program a startup entry runs: "C:\x\Discord.exe" --flag -> "discord"; a shortcut
/// "Spotify.lnk" -> "spotify".
pub fn program_of(command: &str) -> Option<String> {
    let c = command.trim();
    let path = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?
    } else if let Some(i) = [".exe", ".lnk"]
        .iter()
        .filter_map(|e| c.to_ascii_lowercase().find(e))
        .min()
    {
        // paths with spaces are common unquoted: cut at the extension, not the first space
        &c[..i + 4]
    } else {
        c.split_whitespace().next()?
    };
    let file = path.rsplit(['\\', '/']).next()?;
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .or_else(|| file.strip_suffix(".lnk"))
        .unwrap_or(file);
    (!stem.is_empty()).then(|| stem.to_ascii_lowercase())
}

fn find() -> Vec<App1> {
    let procs = crate::sys::process::snapshot();
    let mut ram: HashMap<String, f64> = HashMap::new();
    for p in &procs {
        let mb = crate::sys::process::working_set(p.pid) as f64 / 1_048_576.0;
        *ram.entry(p.name.to_ascii_lowercase()).or_default() += mb;
    }
    let mut v: Vec<App1> = debloat::startup_items()
        .into_iter()
        .map(|item| {
            let prog = program_of(&item.detail).or_else(|| program_of(&item.title));
            let ram_mb = prog.and_then(|p| ram.get(&p).copied()).unwrap_or(0.0);
            App1 { item, ram_mb }
        })
        .collect();
    v.sort_by(|a, b| {
        b.ram_mb
            .total_cmp(&a.ram_mb)
            .then(a.item.title.cmp(&b.item.title))
    });
    v
}

impl StartupState {
    pub fn badge(&self) -> String {
        self.apps.as_ref().map_or_else(String::new, |a| {
            a.iter().filter(|x| !x.item.optimized).count().to_string()
        })
    }

    fn load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Done::Found(find()));
            c.request_repaint();
        });
        self.rx = Some(rx);
        self.busy = true;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(d) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) else {
            return;
        };
        self.rx = None;
        self.busy = false;
        match d {
            Done::Found(a) => self.apps = Some(a),
            Done::Applied(ok, failed) => {
                self.note = Some(if failed.is_empty() {
                    format!("Done: {ok} change{} saved.", if ok == 1 { "" } else { "s" })
                } else {
                    format!(
                        "{ok} saved. Could not change {} (they need administrator rights).",
                        failed.join(", ")
                    )
                });
                self.pending.clear();
                self.load(ctx);
            }
        }
    }

    fn off(&self, a: &App1) -> bool {
        self.pending
            .get(&a.item.id)
            .copied()
            .unwrap_or(a.item.optimized)
    }

    fn set(&mut self, a: &App1, off: bool) {
        if off && let Some(why) = a.item.needed {
            self.note = Some(format!(
                "{} stays: your PC needs it for {why}.",
                a.item.title
            ));
            return;
        }
        if off == a.item.optimized {
            self.pending.remove(&a.item.id);
        } else {
            self.pending.insert(a.item.id.clone(), off);
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let st = &mut app.startup;
    st.poll(&ctx);
    if st.apps.is_none() && !st.busy {
        st.load(&ctx);
    }
    let apps = st.apps.clone().unwrap_or_default();
    let on: Vec<&App1> = apps.iter().filter(|a| !st.off(a)).collect();
    let shelf: Vec<&App1> = apps.iter().filter(|a| st.off(a)).collect();
    let now_on = apps.iter().filter(|a| !a.item.optimized).count();
    let ram_now: f64 = apps
        .iter()
        .filter(|a| !a.item.optimized)
        .map(|a| a.ram_mb)
        .sum();
    let ram_after: f64 = on.iter().map(|a| a.ram_mb).sum();
    let changes = st.pending.len();

    ui.horizontal(|ui| {
        let chip = format!("{now_on} apps start with Windows");
        page_title(
            ui,
            "Startup",
            (!apps.is_empty()).then_some((chip.as_str(), ACCENT)),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = format!(
                "Apply {changes} change{}",
                if changes == 1 { "" } else { "s" }
            );
            if button(ui, &label, Tone::Primary, changes > 0 && !st.busy).clicked() {
                let picked: Vec<(Item, bool)> = apps
                    .iter()
                    .filter_map(|a| st.pending.get(&a.item.id).map(|off| (a.item.clone(), *off)))
                    .collect();
                let (tx, rx) = channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let mut b = Backup::load();
                    let mut ok = 0;
                    let mut failed = Vec::new();
                    for (item, off) in picked {
                        let r = if off {
                            debloat::optimize(&item, &mut b)
                        } else {
                            debloat::revert(&item, &mut b)
                        };
                        if r.is_ok() {
                            ok += 1;
                        } else {
                            failed.push(item.title.clone());
                        }
                    }
                    b.save();
                    let _ = tx.send(Done::Applied(ok, failed));
                    c.request_repaint();
                });
                st.rx = Some(rx);
                st.busy = true;
            }
            ui.add_space(8.0);
            if button(ui, "Undo all", Tone::Quiet, changes > 0 && !st.busy).clicked() {
                st.pending.clear();
            }
        });
    });
    ui.add_space(14.0);
    if st.apps.is_none() {
        card(ui, |ui| {
            ui.add_space(14.0);
            ui.label(dim("Reading what starts with Windows…"));
            ui.add_space(14.0);
        });
        return;
    }

    // three numbers, with what they become after the pending changes
    ui.columns(3, |c| {
        stat(
            &mut c[0],
            "Start with Windows",
            &now_on.to_string(),
            "apps",
            (on.len() != now_on).then(|| format!("→ {} after changes", on.len())),
        );
        stat(
            &mut c[1],
            "RAM they hold now",
            &fmt_mb(ram_now),
            "",
            ((ram_after - ram_now).abs() > 1.0)
                .then(|| format!("→ {} after changes", fmt_mb(ram_after))),
        );
        stat(
            &mut c[2],
            "On the sleep shelf",
            &shelf.len().to_string(),
            "apps",
            None,
        );
    });
    ui.add_space(14.0);
    if let Some(n) = &st.note {
        ui.label(RichText::new(n).size(13.0).color(REST));
        ui.add_space(8.0);
    }

    let pointer = ui.input(|i| i.pointer.hover_pos());
    let dragging = st.dragging.clone();
    // lane: starts with Windows
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "Starts with Windows");
            ui.label(dim("Width is the memory it holds now. Drag one down, or click it, to stop it starting.").size(12.5));
        });
        ui.add_space(10.0);
        let r = blocks(
            ui,
            &mut app.startup,
            &on,
            false,
            pointer,
            dragging.as_deref(),
        );
        app.startup.lane = Some(r);
    });
    ui.add_space(14.0);
    // the shelf
    let st = &mut app.startup;
    let over_shelf =
        dragging.is_some() && pointer.zip(st.shelf).is_some_and(|(p, r)| r.contains(p));
    let shelf_fill = if over_shelf {
        mix(SURFACE, REST, 0.10)
    } else {
        mix(SURFACE, REST, 0.04)
    };
    egui::Frame::new()
        .fill(shelf_fill)
        .stroke(Stroke::new(1.0, mix(BORDER, REST, if over_shelf { 0.8 } else { 0.35 })))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                draw_icon(ui.painter(), ui.cursor().min + vec2(9.0, 10.0), 16.0, Icon::Moon, REST);
                ui.add_space(24.0);
                ui.label(RichText::new("Sleep shelf").size(15.0).family(semibold()).color(REST));
                ui.label(dim("Apps here no longer start with Windows. Windows still opens them when you start them yourself.").size(12.5));
            });
            ui.add_space(10.0);
            let shelf_apps: Vec<&App1> = shelf.clone();
            let r = blocks(ui, st, &shelf_apps, true, pointer, dragging.as_deref());
            st.shelf = Some(r.expand(20.0));
        });

    // drop: where the pointer let go decides the lane
    let released = ui.input(|i| i.pointer.any_released());
    if released
        && let Some(id) = app.startup.dragging.take()
        && let Some(a) = apps.iter().find(|a| a.item.id == id)
        && let Some(p) = pointer
    {
        let st = &mut app.startup;
        if st.shelf.is_some_and(|r| r.contains(p)) {
            st.set(a, true);
        } else if st.lane.is_some_and(|r| r.expand(20.0).contains(p)) {
            st.set(a, false);
        }
    }
    // the block being dragged follows the pointer, above everything
    if let (Some(id), Some(p)) = (&app.startup.dragging, pointer)
        && let Some(a) = apps.iter().find(|a| &a.item.id == id)
    {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            ui.scope_id().with("drag"),
        ));
        let w = block_w(a.ram_mb);
        let r = Rect::from_center_size(p, vec2(w, 52.0));
        painter.rect(
            r.translate(vec2(0.0, 4.0)),
            10.0,
            Color32::from_black_alpha(90),
            Stroke::NONE,
            StrokeKind::Inside,
        );
        painter.rect(
            r,
            10.0,
            block_fill(a, false),
            Stroke::new(1.0, TEXT.gamma_multiply(0.4)),
            StrokeKind::Inside,
        );
        painter.text(
            r.left_center() + vec2(12.0, -8.0),
            Align2::LEFT_CENTER,
            &a.item.title,
            FontId::new(13.0, semibold()),
            TEXT,
        );
        painter.text(
            r.left_center() + vec2(12.0, 10.0),
            Align2::LEFT_CENTER,
            ram_label(a.ram_mb),
            FontId::new(11.5, medium()),
            DIM,
        );
        ui.ctx().request_repaint();
    }
}

fn stat(ui: &mut Ui, label: &str, value: &str, unit: &str, after: Option<String>) {
    card(ui, |ui| {
        eyebrow(ui, label);
        ui.add_space(4.0);
        let after = after.map(|a| RichText::new(a).size(13.0).color(REST));
        // beside the number when it fits, else under it
        let mut below = None;
        ui.horizontal(|ui| {
            big_number(ui, value, unit, 30.0);
            if let Some(a) = after {
                let font = FontId::new(13.0, FontFamily::Proportional);
                let w = ui.painter().layout_no_wrap(a.text().to_owned(), font, REST);
                if w.size().x <= ui.available_width() {
                    ui.label(a);
                } else {
                    below = Some(a);
                }
            }
        });
        if let Some(a) = below {
            ui.label(a);
        }
    });
}

fn ram_label(mb: f64) -> String {
    if mb < 1.0 {
        "not running now".into()
    } else {
        fmt_mb(mb)
    }
}

fn block_w(mb: f64) -> f32 {
    (120.0 + (mb.max(0.0).sqrt() as f32) * 9.0).min(340.0)
}

fn block_fill(a: &App1, shelf: bool) -> Color32 {
    if shelf && a.item.needed.is_some() {
        mix(SURFACE_HI, WARN, 0.22)
    } else if shelf {
        mix(SURFACE_HI, REST, 0.12)
    } else if a.item.recommended {
        mix(SURFACE_HI, ACCENT, 0.32)
    } else {
        SURFACE_HI
    }
}

/// Lay blocks left to right, wrapping. Returns the area they cover (for dropping).
fn blocks(
    ui: &mut Ui,
    st: &mut StartupState,
    apps: &[&App1],
    shelf: bool,
    pointer: Option<Pos2>,
    dragging: Option<&str>,
) -> Rect {
    let width = ui.available_width();
    let start = ui.cursor().min;
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (h, gap) = (52.0, 8.0);
    let mut placed = Vec::new();
    for a in apps {
        let w = block_w(a.ram_mb).min(width);
        if x > 0.0 && x + w > width {
            x = 0.0;
            y += h + gap;
        }
        placed.push((*a, Rect::from_min_size(start + vec2(x, y), vec2(w, h))));
        x += w + gap;
    }
    let total_h = if apps.is_empty() { 52.0 } else { y + h };
    let area = Rect::from_min_size(start, vec2(width, total_h));
    ui.allocate_rect(area, Sense::hover());
    if apps.is_empty() {
        let text = if shelf {
            "Drop an app here to stop it starting with Windows."
        } else {
            "Nothing starts with Windows. Nice and quiet."
        };
        ui.painter().rect(
            area,
            10.0,
            Color32::TRANSPARENT,
            Stroke::new(1.0, BORDER),
            StrokeKind::Inside,
        );
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::new(12.5, FontFamily::Proportional),
            FAINT,
        );
    }
    for (a, r) in placed {
        let id = ui.scope_id().with(("startup", &a.item.id));
        let resp = ui
            .interact(r, id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab);
        let lifted = dragging == Some(a.item.id.as_str());
        let p = ui.painter();
        if lifted {
            // where it came from, as an outline
            p.rect(
                r,
                10.0,
                Color32::TRANSPARENT,
                Stroke::new(1.0, BORDER_HI),
                StrokeKind::Inside,
            );
            continue;
        }
        let hover = resp.hovered() || pointer.is_some_and(|q| r.contains(q) && dragging.is_none());
        let mut fill = block_fill(a, shelf);
        if hover {
            fill = mix(fill, TEXT, 0.06);
        }
        let changed = st.pending.contains_key(&a.item.id);
        let stroke = if changed {
            Stroke::new(1.5, if shelf { REST } else { ACCENT })
        } else {
            Stroke::NONE
        };
        p.rect(r, 10.0, fill, stroke, StrokeKind::Inside);
        let tw = r.width() - 24.0;
        let g = elide(ui, &a.item.title, FontId::new(13.0, semibold()), tw, TEXT);
        ui.painter().galley(r.min + vec2(12.0, 9.0), g, TEXT);
        let mut sub = ram_label(a.ram_mb);
        let mut sub_color = DIM;
        if let Some(why) = a.item.needed {
            if shelf {
                sub = format!("needed for {why} · click to put back");
                sub_color = WARN;
            } else {
                sub.push_str(&format!(" · needed for {why}"));
            }
        } else if a.item.recommended && !shelf {
            sub.push_str(" · rarely needed at start");
        }
        let g = elide(ui, &sub, FontId::new(11.5, medium()), tw, sub_color);
        ui.painter().galley(r.min + vec2(12.0, 29.0), g, sub_color);
        let resp = resp.on_hover_text(format!("{}\n{}", a.item.title, a.item.detail));
        if resp.drag_started() {
            st.dragging = Some(a.item.id.clone());
        } else if resp.clicked() {
            st.set(a, !shelf);
        }
    }
    area
}

#[cfg(test)]
mod tests {
    use super::program_of;

    #[test]
    fn reads_the_program_from_a_startup_command() {
        assert_eq!(
            program_of(
                r#""C:\Users\x\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#
            )
            .as_deref(),
            Some("update")
        );
        assert_eq!(
            program_of(r"C:\Program Files\Steam\steam.exe -silent").as_deref(),
            Some("steam")
        );
        assert_eq!(
            program_of(r"C:\Program Files (x86)\Foo Bar\foo.EXE /min").as_deref(),
            Some("foo")
        );
        assert_eq!(
            program_of(r"C:\Users\x\Start Menu\Programs\Startup\Spotify.lnk").as_deref(),
            Some("spotify")
        );
        assert_eq!(program_of("   ").as_deref(), None);
    }
}
