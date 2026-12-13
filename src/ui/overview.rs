// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Overview: live CPU, memory and GPU, the process table that replaces Task Manager,
//! and a side column with what is resting, the drives and this week.
use super::monitor::{AppRow, Kind, Snapshot};
use super::theme::*;
use super::{App, page_title};
use crate::engine::brain::Phase;
use crate::engine::command::Command;
use crate::engine::status::Status;
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Layout, Margin, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};

const RANGES: [&str; 4] = ["15m", "1h", "6h", "24h"];
const FILTERS: [&str; 5] = ["All", "Apps", "Agents", "Games", "Windows"];
const ROWS: usize = 12;

pub fn show(app: &mut App, ui: &mut Ui) {
    let st = app.live_status().cloned();
    let resting = st.as_ref().map_or(0, |s| {
        s.units
            .iter()
            .filter(|u| u.phase != Some(Phase::Working))
            .count()
    });
    ui.horizontal(|ui| {
        let chip = if st.is_none() {
            ("Watcher starting", FAINT)
        } else if resting == 0 {
            ("Nothing needs you", REST)
        } else {
            ("Resting apps are on hold", REST)
        };
        page_title(ui, "Overview", Some(chip));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(i) = segmented(ui, &RANGES, app.range) {
                app.range = i;
            }
        });
    });
    ui.add_space(16.0);

    let Some(live) = app.live.clone() else {
        card(ui, |ui| {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.label(dim("Reading your PC...")));
            ui.add_space(40.0);
        });
        return;
    };

    metrics(app, ui, &live, st.as_ref());
    ui.add_space(14.0);

    let side = side_width(ui.available_width(), 300.0);
    let gap = 14.0;
    // card borders sit outside the set width: keep two pixels of slack per column
    let main_w = ui.available_width() - side - gap - 4.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.vertical(|ui| {
            ui.set_width(main_w);
            processes(app, ui, &live, st.as_ref());
        });
        ui.vertical(|ui| {
            ui.set_width(side - 2.0);
            side_column(app, ui, st.as_ref());
        });
    });
}

fn series(app: &App, live: &Snapshot, st: Option<&Status>, which: usize) -> Vec<f32> {
    if app.range == 0 || which == 2 {
        return match which {
            0 => live.cpu_hist.clone(),
            1 => live.ram_hist.clone(),
            _ => live.gpu_hist.clone(),
        };
    }
    let want = [15, 60, 360, 1440][app.range];
    let hist = st.map(|s| if which == 0 { &s.cpu_hist } else { &s.ram_hist });
    match hist {
        Some(h) if h.len() >= 2 => h.iter().rev().take(want).rev().map(|v| *v as f32).collect(),
        _ => match which {
            0 => live.cpu_hist.clone(),
            _ => live.ram_hist.clone(),
        },
    }
}

fn metrics(app: &App, ui: &mut Ui, live: &Snapshot, st: Option<&Status>) {
    let gap = 14.0;
    let w = (ui.available_width() - gap * 2.0) / 3.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let cores_busy = live.cpu / 100.0 * live.cores as f32;
        metric(
            ui,
            w,
            Icon::Cpu,
            "CPU",
            &format!("{:.0}", live.cpu),
            "%",
            &format!("{cores_busy:.1} of {} cores", live.cores),
            &series(app, live, st, 0),
            100.0,
            ACCENT,
        );
        let pct = live.ram_used_gb / live.ram_total_gb.max(0.1) * 100.0;
        metric(
            ui,
            w,
            Icon::Chip,
            "Memory",
            &format!("{:.1}", live.ram_used_gb),
            "GB",
            &format!("{pct:.0}% of {:.0} GB", live.ram_total_gb),
            &series(app, live, st, 1),
            100.0,
            REST,
        );
        match live.gpu {
            Some(g) => metric(
                ui,
                w,
                Icon::Gpu,
                "GPU",
                &format!("{g:.0}"),
                "%",
                if app.range == 0 {
                    "busiest engine"
                } else {
                    "since this window opened"
                },
                &series(app, live, st, 2),
                100.0,
                GAME,
            ),
            None => metric(
                ui,
                w,
                Icon::Gpu,
                "GPU",
                "--",
                "",
                "counters unavailable",
                &[],
                100.0,
                GAME,
            ),
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn metric(
    ui: &mut Ui,
    w: f32,
    icon: Icon,
    label: &str,
    value: &str,
    unit: &str,
    sub: &str,
    hist: &[f32],
    max: f32,
    color: Color32,
) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(14)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            // frame border included: the three cards and two gaps fill the row exactly
            ui.set_width(w - 38.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    draw_icon(ui.painter(), r.center(), 14.0, icon, DIM);
                    eyebrow(ui, label);
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    big_number(ui, value, unit, 30.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let sub = RichText::new(sub).size(12.0).color(FAINT);
                        ui.add(egui::Label::new(sub).truncate());
                    });
                });
                ui.add_space(6.0);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                if hist.len() >= 2 {
                    sparkline(ui, rect, hist, max, color);
                } else {
                    ui.painter().line_segment(
                        [rect.left_bottom(), rect.right_bottom()],
                        Stroke::new(1.0, BORDER),
                    );
                }
            });
        });
}

/// What Rustle is doing with this app, from the watcher's units.
fn row_phase(row: &AppRow, st: Option<&Status>) -> Option<Phase> {
    let st = st?;
    let mut phases = st
        .units
        .iter()
        .filter(|u| u.process == row.name)
        .filter_map(|u| u.phase);
    let first = phases.next()?;
    Some(phases.fold(first, |a, b| {
        if a == Phase::Working || b == Phase::Working {
            Phase::Working
        } else if a == Phase::Resting || b == Phase::Resting {
            Phase::Resting
        } else {
            Phase::Trimmed
        }
    }))
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Which sessions a Rest press on a grouped row reaches: all of them when there is one, else
/// those quiet for 15 s or more (or already resting).
pub fn rest_target(phase: Option<Phase>, quiet_secs: u64, sessions: usize) -> bool {
    sessions == 1 || phase != Some(Phase::Working) || quiet_secs >= 15
}

/// A background helper of some app (updater, notifier...) that nothing needs right now: worth
/// closing. Only a hint; End task stays behind the right-click and its confirmation.
pub fn can_close(name: &str, kind: Kind, cpu: f32) -> bool {
    let n = name.to_ascii_lowercase();
    kind == Kind::App
        && cpu < 1.0
        && crate::debloat::looks_noisy(&n)
        // drivers' helpers and Rustle's own processes stay
        && !["nvidia", "nvcontainer", "amd", "intel", "realtek", "rustle", "crashpad"]
            .iter()
            .any(|k| n.contains(k))
}

fn status_of(row: &AppRow, st: Option<&Status>) -> (&'static str, Color32) {
    let phase = row_phase(row, st);
    let asleep = st.is_some_and(|s| {
        let mine: Vec<_> = s.units.iter().filter(|u| u.process == row.name).collect();
        !mine.is_empty() && mine.iter().all(|u| u.asleep)
    });
    if asleep && phase != Some(Phase::Working) {
        return ("Asleep", REST);
    }
    match (row.kind, phase) {
        (Kind::Game, _) => ("Game", GAME),
        (_, Some(Phase::Working)) => ("Working", ACCENT),
        (_, Some(Phase::Resting)) => ("Resting", REST),
        (_, Some(Phase::Trimmed)) => ("Trimmed", REST),
        (Kind::Windows, None) => ("Windows", FAINT),
        _ if can_close(&row.name, row.kind, row.cpu) => ("Can close", WARN),
        _ => ("", FAINT),
    }
}

fn processes(app: &mut App, ui: &mut Ui, live: &Snapshot, st: Option<&Status>) {
    card(ui, |ui| {
        let mut filters = |ui: &mut Ui| {
            if let Some(i) = segmented(ui, &FILTERS, app.filter) {
                app.filter = i;
                app.expanded = None;
            }
        };
        let mut beside = false;
        ui.horizontal(|ui| {
            title(ui, "Top processes");
            ui.label(RichText::new(live.process_count.to_string()).color(FAINT));
            // no room next to the title: the filters get their own line
            beside = ui.available_width() >= segmented_width(ui, &FILTERS);
            if beside {
                ui.with_layout(Layout::right_to_left(Align::Center), &mut filters);
            }
        });
        if !beside {
            filters(ui);
        }
        ui.add_space(10.0);

        let w = ui.available_width();
        let cols = Cols::new(w);
        header(app, ui, &cols);

        let rows: Vec<&AppRow> = live
            .apps
            .iter()
            .filter(|a| match app.filter {
                1 => a.kind == Kind::App,
                2 => a.kind == Kind::Agent,
                3 => a.kind == Kind::Game,
                4 => a.kind == Kind::Windows,
                _ => true,
            })
            .collect();
        // Calm order: rows keep their place while the pointer is over the table, and only
        // swap when one clearly overtakes another. Swaps glide instead of jumping.
        let frozen = app
            .table_rect
            .is_some_and(|r| ui.ctx().pointer_hover_pos().is_some_and(|p| r.contains(p)));
        let items: Vec<(String, f64)> = rows
            .iter()
            .map(|r| {
                let v = if app.sort_ram { r.ram_mb } else { r.cpu as f64 };
                (r.name.clone(), v)
            })
            .collect();
        let threshold = if app.sort_ram { 0.10 } else { 0.5 };
        let order: Vec<String> = app.table_order.update(&items, threshold, frozen).to_vec();
        let shown: Vec<&AppRow> = order
            .iter()
            .filter_map(|k| rows.iter().find(|r| &r.name == k).copied())
            .take(ROWS)
            .collect();

        let heights: Vec<f32> = shown.iter().map(|r| row_height(app, r)).collect();
        let total_h: f32 = heights.iter().sum();
        let (area, _) = ui.allocate_exact_size(vec2(cols.w, total_h), Sense::hover());
        app.table_rect = Some(area.expand2(vec2(0.0, 30.0)));
        let mut y = area.top();
        for (row, h) in shown.iter().zip(&heights) {
            let id = ui.scope_id().with(("row", &row.name));
            // only the place in the list glides; scrolling moves the table in one piece
            let ay = glide(ui.ctx(), id, area.top(), y - area.top(), 0.28);
            let rect = Rect::from_min_size(pos2(area.left(), ay), vec2(cols.w, 38.0));
            process_row(app, ui, &cols, row, st, rect);
            y += h;
        }
        let total = rows.len();
        if total > ROWS {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("{} more", total - ROWS))
                    .size(12.0)
                    .color(FAINT),
            );
        }
    });
}

/// Column places, from the left of the table. CPU is where its number column starts, memory
/// where its right-aligned number ends.
struct Cols {
    status: f32,
    cpu: f32,
    cpu_bar: f32,
    ram: f32,
    w: f32,
}

const STATUS_W: f32 = 80.0;
const CPU_NUM_W: f32 = 40.0;
const RAM_W: f32 = 60.0;

impl Cols {
    /// GPU, memory, CPU and Status keep their widths from the right edge; the name takes the
    /// rest. A narrow table drops CPU's little bar before it squeezes any number.
    fn new(w: f32) -> Cols {
        let spare = ((w - 460.0) * 0.4).min(120.0);
        let cpu_bar = if spare >= 30.0 { spare } else { 0.0 };
        let ram = w - 64.0;
        let bar_room = if cpu_bar > 0.0 { cpu_bar + 8.0 } else { 0.0 };
        let cpu = ram - RAM_W - 14.0 - CPU_NUM_W - bar_room;
        Cols {
            status: cpu - STATUS_W,
            cpu,
            cpu_bar,
            ram,
            w,
        }
    }
}

fn header(app: &mut App, ui: &mut Ui, c: &Cols) {
    let (rect, _) = ui.allocate_exact_size(vec2(c.w, 24.0), Sense::hover());
    let font = FontId::new(11.5, medium());
    let p = ui.painter();
    let y = rect.center().y;
    p.text(
        pos2(rect.left() + 12.0, y),
        Align2::LEFT_CENTER,
        "Process",
        font.clone(),
        FAINT,
    );
    p.text(
        pos2(rect.left() + c.status, y),
        Align2::LEFT_CENTER,
        "Status",
        font.clone(),
        FAINT,
    );
    for (label, x, ram) in [("CPU", c.cpu, false), ("Memory", c.ram, true)] {
        let on = app.sort_ram == ram;
        let text = if on {
            format!("{label} ↓")
        } else {
            label.to_string()
        };
        let align = if ram {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        let r = p.text(
            pos2(rect.left() + x, y),
            align,
            text,
            font.clone(),
            if on { DIM } else { FAINT },
        );
        let resp = ui
            .interact(r.expand(4.0), ui.scope_id().with(label), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            app.sort_ram = ram;
        }
    }
    ui.painter().text(
        pos2(rect.right() - 12.0, y),
        Align2::RIGHT_CENTER,
        "GPU",
        font,
        FAINT,
    );
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, BORDER),
    );
}

fn row_height(app: &App, row: &AppRow) -> f32 {
    if app.expanded.as_deref() != Some(row.name.as_str()) {
        return 38.0;
    }
    let sub = row.procs.len().min(8) as f32 * 24.0;
    let more = if row.procs.len() > 8 { 20.0 } else { 0.0 };
    38.0 + sub + more + 6.0
}

fn process_row(
    app: &mut App,
    ui: &mut Ui,
    c: &Cols,
    row: &AppRow,
    st: Option<&Status>,
    rect: Rect,
) {
    let open = app.expanded.as_deref() == Some(row.name.as_str());
    let resp = ui.interact(rect, ui.scope_id().with(("hit", &row.name)), Sense::click());
    // The pointer being inside the row, not the row widget being on top: over the Rest/Trim
    // buttons the row is no longer "hovered", and the buttons would vanish and come back.
    let hovered = ui.rect_contains_pointer(rect);
    if hovered || open {
        ui.painter()
            .rect(rect, 8.0, SURFACE_HI, Stroke::NONE, StrokeKind::Inside);
    }
    let (status, scolor) = status_of(row, st);
    let tint = match row.kind {
        Kind::Game => GAME,
        Kind::Agent => ACCENT,
        Kind::Windows => FAINT,
        Kind::App => REST,
    };
    // icon and name; the name makes room for the hover actions
    let has_units = st.is_some_and(|s| s.units.iter().any(|u| u.process == row.name));
    let actions = hovered && has_units;
    // a narrow name column cannot hold them: they take Status' place while hovered
    let over_status = actions && c.status < 220.0;
    let name_end = rect.left()
        + match (actions, over_status) {
            (true, true) => c.cpu - 118.0,
            (true, false) => c.status - 126.0,
            _ => c.status - 14.0,
        };
    let icon_r = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.center().y - 11.0),
        vec2(22.0, 22.0),
    );
    if let Some(tex) = app.icons.get(&row.name) {
        egui::Image::from_texture(tex)
            .fit_to_exact_size(vec2(20.0, 20.0))
            .paint_at(ui, icon_r.shrink(1.0));
    } else {
        avatar_at(ui, icon_r, &row.display, tint);
    }
    let name_x = icon_r.right() + 10.0;
    let name_w = (name_end - name_x).max(20.0);
    let name_g = elide(
        ui,
        &row.display,
        FontId::new(13.5, FontFamily::Proportional),
        name_w,
        TEXT,
    );
    let used = name_g.size().x;
    let mut cut = name_g.text() != row.display;
    ui.painter().galley(
        pos2(name_x, rect.center().y - name_g.size().y / 2.0),
        name_g,
        TEXT,
    );
    let count_x = name_x + used + 8.0;
    let count = format!("{} processes", row.procs.len());
    if row.procs.len() > 1 && !actions {
        let room = name_end - count_x;
        let g = elide(
            ui,
            &count,
            FontId::new(12.0, FontFamily::Proportional),
            room,
            FAINT,
        );
        cut |= room <= 50.0 || g.text() != count;
        if room > 50.0 {
            ui.painter()
                .galley(pos2(count_x, rect.center().y - g.size().y / 2.0), g, FAINT);
        }
    }
    let p = ui.painter();
    let y = rect.center().y;
    if !status.is_empty() && !over_status {
        p.circle_filled(pos2(rect.left() + c.status + 3.0, y), 3.0, scolor);
        p.text(
            pos2(rect.left() + c.status + 12.0, y),
            Align2::LEFT_CENTER,
            status,
            FontId::new(12.5, FontFamily::Proportional),
            scolor,
        );
    }
    // CPU: number and a short bar
    let cx = rect.left() + c.cpu;
    p.text(
        pos2(cx + CPU_NUM_W, y),
        Align2::RIGHT_CENTER,
        format!("{:.1}%", row.cpu),
        FontId::new(12.5, medium()),
        TEXT,
    );
    if c.cpu_bar > 0.0 {
        let bar = Rect::from_min_size(pos2(cx + 48.0, y - 2.0), vec2(c.cpu_bar, 4.0));
        p.rect_filled(bar, 2.0, BORDER);
        let frac = (row.cpu / 100.0)
            .clamp(0.0, 1.0)
            .max(if row.cpu > 0.05 { 0.03 } else { 0.0 });
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(c.cpu_bar * frac, 4.0)),
            2.0,
            ACCENT,
        );
    }

    // hover: actions sit at the end of the name column, where the name made room
    if hovered && has_units {
        let phase = row_phase(row, st);
        let mut x = name_end + 116.0;
        let labels: &[&str] = match phase {
            Some(Phase::Working) => &["Rest", "Trim"],
            _ => &["Wake", "Trim"],
        };
        for label in labels.iter().rev() {
            let r = Rect::from_min_size(pos2(x - 52.0, y - 12.0), vec2(48.0, 24.0));
            x -= 54.0;
            let b = ui
                .interact(r, ui.scope_id().with((label, &row.name)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect(
                r,
                7.0,
                if b.hovered() { BORDER_HI } else { BORDER },
                Stroke::NONE,
                StrokeKind::Inside,
            );
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                *label,
                FontId::new(12.0, medium()),
                TEXT,
            );
            if b.clicked() {
                let mine: Vec<&crate::engine::status::UnitStatus> = st
                    .map(|s| s.units.iter().filter(|u| u.process == row.name).collect())
                    .unwrap_or_default();
                // Rest on a row of many sessions rests the idle ones: the one you are typing in
                // would wake straight back up
                let picked: Vec<String> = mine
                    .iter()
                    .filter(|u| *label != "Rest" || rest_target(u.phase, u.quiet_secs, mine.len()))
                    .map(|u| u.label.clone())
                    .collect();
                for l in &picked {
                    app.send(match *label {
                        "Rest" => Command::Rest(l.clone()),
                        "Wake" => Command::Wake(l.clone()),
                        _ => Command::Trim(l.clone()),
                    });
                }
                let skipped = mine.len() - picked.len();
                app.toast(match (*label, picked.len(), skipped) {
                    ("Rest", 0, _) => {
                        format!("{}: every session is working right now", row.display)
                    }
                    ("Rest", n, 0) => format!("{}: resting {n} session{}", row.display, plural(n)),
                    ("Rest", n, k) => format!(
                        "{}: resting {n} idle session{}, {k} still working",
                        row.display,
                        plural(n)
                    ),
                    _ => format!("{}: {}", row.display, label.to_lowercase()),
                });
            }
        }
    }
    let p = ui.painter();
    p.text(
        pos2(rect.left() + c.ram, y),
        Align2::RIGHT_CENTER,
        fmt_mb(row.ram_mb),
        FontId::new(12.5, medium()),
        TEXT,
    );
    p.text(
        pos2(rect.right() - 12.0, y),
        Align2::RIGHT_CENTER,
        if row.gpu >= 0.5 {
            format!("{:.0}%", row.gpu)
        } else {
            "-".into()
        },
        FontId::new(12.5, FontFamily::Proportional),
        if row.gpu >= 0.5 { TEXT } else { FAINT },
    );

    let mut resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if cut && !actions {
        resp = resp.on_hover_text(format!("{} · {count}", row.display));
    }
    if resp.clicked() {
        app.expanded = if open { None } else { Some(row.name.clone()) };
    }
    let protected = !super::monitor::can_end(row.kind, &row.name, &app.cfg);
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        if ui
            .add_enabled(!protected, egui::Button::new("End task..."))
            .clicked()
        {
            ask_end(app, super::monitor::EndTarget::of_row(row));
            ui.close();
        }
        let entry = super::lists::listed_entry(app, &row.name);
        if let Some(entry) = &entry {
            if ui.button("Remove from Games").clicked() {
                super::lists::remove_game(app, entry);
                ui.close();
            }
        } else if row.kind != super::monitor::Kind::Game && ui.button("Add to Games").clicked() {
            super::lists::add_game(app, &row.name);
            ui.close();
        }
        if ui.button("Never rest this app").clicked() {
            app.send(Command::NeverRest(row.name.clone()));
            app.toast(format!("{} will never rest", row.display));
            ui.close();
        }
        if protected {
            ui.label(
                RichText::new("Windows and protected apps can't be ended here.")
                    .size(11.5)
                    .color(FAINT),
            );
        }
    });

    if open {
        let mut y = rect.bottom();
        for p in row.procs.iter().take(8) {
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(c.w, 24.0));
            y += 24.0;
            let cy = r.center().y;
            let painter = ui.painter();
            painter.text(
                pos2(r.left() + 42.0, cy),
                Align2::LEFT_CENTER,
                format!("pid {}", p.pid),
                FontId::new(12.0, FontFamily::Monospace),
                FAINT,
            );
            painter.text(
                pos2(r.left() + c.cpu + CPU_NUM_W, cy),
                Align2::RIGHT_CENTER,
                format!("{:.1}%", p.cpu),
                FontId::new(12.0, FontFamily::Proportional),
                DIM,
            );
            painter.text(
                pos2(r.left() + c.ram, cy),
                Align2::RIGHT_CENTER,
                fmt_mb(p.ram_mb),
                FontId::new(12.0, FontFamily::Proportional),
                DIM,
            );
            if p.gpu >= 0.5 {
                painter.text(
                    pos2(r.right() - 12.0, cy),
                    Align2::RIGHT_CENTER,
                    format!("{:.0}%", p.gpu),
                    FontId::new(12.0, FontFamily::Proportional),
                    DIM,
                );
            }
        }
        if row.procs.len() > 8 {
            ui.painter().text(
                pos2(rect.left() + 42.0, y + 10.0),
                Align2::LEFT_CENTER,
                format!("+ {} more", row.procs.len() - 8),
                FontId::new(11.5, FontFamily::Proportional),
                FAINT,
            );
        }
    }
}

/// Ask before ending: count once what would close, then show the confirmation.
pub fn ask_end(app: &mut App, target: super::monitor::EndTarget) {
    let n = super::monitor::end_plan(&target, &app.cfg).len();
    if n == 0 {
        app.toast(format!("{} already closed", target.display));
        return;
    }
    app.confirm_end = Some((target, n));
}

pub fn end_task_modal(app: &mut App, ctx: &egui::Context) {
    let Some((target, n)) = app.confirm_end.clone() else {
        return;
    };
    let mut close = false;
    egui::Modal::new(egui::Id::unique("end-task")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(
            RichText::new(format!("End {}?", target.display))
                .size(18.0)
                .family(semibold()),
        );
        ui.add_space(4.0);
        let what = if target.tree && n > 1 {
            format!(
                "This closes it and the {} process{} it started, right away.",
                n - 1,
                if n == 2 { "" } else { "es" }
            )
        } else {
            format!(
                "This closes {n} process{} right away.",
                if n == 1 { "" } else { "es" }
            )
        };
        ui.label(dim(format!(
            "{what} Anything unsaved in it is lost. Resting it instead keeps your work."
        )));
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if button(ui, "End task", Tone::Danger, true).clicked() {
                let done = super::monitor::end(&target, &app.cfg);
                app.toast(if done == 0 {
                    format!("Could not end {}: Windows refused", target.display)
                } else {
                    format!(
                        "Ended {} ({done} process{})",
                        target.display,
                        if done == 1 { "" } else { "es" }
                    )
                });
                close = true;
            }
            if button(ui, "Keep it", Tone::Quiet, true).clicked() {
                close = true;
            }
        });
    });
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.confirm_end = None;
    }
}

fn side_column(app: &mut App, ui: &mut Ui, st: Option<&Status>) {
    // Is this a game? Only the Games list starts game mode; Rustle asks about the rest.
    let hints = super::lists::pending_hints(app);
    if !hints.is_empty() {
        let mut answer: Option<(String, bool)> = None;
        card(ui, |ui| {
            title(ui, "Is this a game?");
            ui.label(dim("Game mode starts only for apps in your Games list."));
            for h in hints.iter().rev().take(2) {
                ui.add_space(10.0);
                if let Some(yes) = super::lists::hint_row(ui, h) {
                    answer = Some((h.name.clone(), yes));
                }
            }
            if hints.len() > 2 {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "+ {} more in Settings › App lists",
                        hints.len() - 2
                    ))
                    .size(12.0)
                    .color(FAINT),
                );
            }
        });
        match answer {
            Some((name, true)) => super::lists::add_game(app, &name),
            Some((name, false)) => super::lists::not_a_game(app, &name),
            None => {}
        }
        ui.add_space(14.0);
    }

    // Resting
    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Resting");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Trim all", Tone::Quiet, st.is_some()).clicked() {
                    app.send(Command::TrimIdleNow);
                    app.toast("Trimming every resting app");
                }
            });
        });
        ui.add_space(6.0);
        let mut units: Vec<_> = st
            .map(|s| {
                s.units
                    .iter()
                    .filter(|u| u.phase != Some(Phase::Working))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        units.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb));
        if units.is_empty() {
            ui.label(dim("Nothing is resting. Apps rest after they go quiet."));
        }
        for u in units.iter().take(6) {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0, REST);
                // the numbers take their width first, the name gets what is left
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_mb(u.ram_mb)).size(12.5).family(medium()));
                    ui.label(RichText::new(fmt_dur(u.quiet_secs)).size(12.0).color(FAINT));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&u.label).size(13.0)).truncate());
                    });
                });
            });
        }
        if units.len() > 6 {
            ui.label(
                RichText::new(format!("+ {} more", units.len() - 6))
                    .size(12.0)
                    .color(FAINT),
            );
        }
    });
    ui.add_space(14.0);

    // Drives
    card(ui, |ui| {
        title(ui, "Drives");
        ui.add_space(6.0);
        app.drives.poll(ui.ctx());
        for d in &app.drives.drives {
            let (letter, free, total) = (&d.root, d.free, d.total);
            const GB: f64 = 1024.0 * 1024.0 * 1024.0;
            let used = 1.0 - free as f64 / total as f64;
            ui.horizontal(|ui| {
                ui.label(RichText::new(letter).family(medium()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{:.0} GB free of {:.0} GB",
                            free as f64 / GB,
                            total as f64 / GB
                        ))
                        .size(12.0)
                        .color(FAINT),
                    );
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(r, 3.0, SURFACE_HI);
            let c = if used > 0.9 { WARN } else { REST };
            ui.painter().rect_filled(
                Rect::from_min_size(r.min, vec2(r.width() * used as f32, 6.0)),
                3.0,
                c,
            );
            ui.add_space(8.0);
        }
    });
    ui.add_space(14.0);

    // This week
    card(ui, |ui| {
        title(ui, "This week");
        ui.add_space(6.0);
        let week = app.history.last_days(7);
        let sessions = app
            .history
            .sessions
            .iter()
            .filter(|s| crate::engine::status::unix_now().saturating_sub(s.ended) < 7 * 86400)
            .count();
        for (k, v) in [
            ("Most held back at once", fmt_mb(week.peak_held_mb)),
            ("Apps rested", week.rests.to_string()),
            ("Game sessions", sessions.to_string()),
        ] {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(v).family(medium()));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(dim(k)).truncate());
                    });
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Rect, Sense, pos2, vec2};

    /// A row that shows a button while hovered, the way the process table does. Returns, per
    /// frame, whether the row counted as hovered with the pointer resting on the button.
    fn hover_frames(by_pointer: bool) -> Vec<bool> {
        let ctx = egui::Context::default();
        let row = Rect::from_min_size(pos2(10.0, 10.0), vec2(300.0, 40.0));
        let button = Rect::from_min_size(pos2(200.0, 18.0), vec2(48.0, 24.0));
        let mut got = Vec::new();
        for f in 0..6 {
            let raw = egui::RawInput {
                time: Some(f as f64 * 0.016),
                events: vec![egui::Event::PointerMoved(button.center())],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let resp = ui.interact(row, ui.scope_id().with("row"), Sense::click());
                let hovered = if by_pointer {
                    ui.rect_contains_pointer(row)
                } else {
                    resp.hovered()
                };
                if hovered {
                    ui.interact(button, ui.scope_id().with("rest"), Sense::click());
                }
                got.push(hovered);
            });
            out.textures_delta.clear();
        }
        got
    }

    #[test]
    fn row_actions_stay_put_under_the_pointer() {
        // the old way: the button covers the row, the row loses hover, the button goes, repeat
        assert!(hover_frames(false).windows(2).any(|w| w[0] != w[1]));
        // the fix: the pointer is inside the row, so the buttons stay
        assert!(hover_frames(true).iter().skip(1).all(|&h| h));
    }

    #[test]
    fn table_columns_never_collide() {
        use super::{CPU_NUM_W, Cols, RAM_W, STATUS_W};
        // 376: the table at the smallest window; 1100: wider than a 1920 window gives it
        for w in (376..=1100).step_by(4) {
            let c = Cols::new(w as f32);
            let cpu_end = if c.cpu_bar > 0.0 {
                c.cpu + 48.0 + c.cpu_bar
            } else {
                c.cpu + CPU_NUM_W
            };
            assert!(c.status >= 90.0, "name column at {w}: {}", c.status);
            assert!(c.status + STATUS_W <= c.cpu, "status into CPU at {w}");
            assert!(cpu_end <= c.ram - RAM_W, "CPU into memory at {w}");
        }
    }

    #[test]
    fn can_close_only_idle_app_helpers() {
        use super::can_close;
        use crate::ui::monitor::Kind;
        assert!(can_close("braveupdate", Kind::App, 0.0));
        assert!(can_close("ituneshelper", Kind::App, 0.1));
        assert!(!can_close("braveupdate", Kind::App, 5.0), "busy right now");
        assert!(
            !can_close("nvidia web helper", Kind::App, 0.0),
            "driver helper"
        );
        assert!(!can_close("chrome", Kind::App, 0.0));
        assert!(!can_close("searchhost", Kind::Windows, 0.0));
    }

    #[test]
    fn rest_on_a_group_skips_the_working_session() {
        use super::rest_target;
        use crate::engine::brain::Phase;
        assert!(!rest_target(Some(Phase::Working), 2, 6), "typing in it");
        assert!(rest_target(Some(Phase::Working), 40, 6), "quiet");
        assert!(
            rest_target(Some(Phase::Working), 0, 1),
            "only one: do as asked"
        );
        assert!(rest_target(Some(Phase::Resting), 0, 6));
    }
}
