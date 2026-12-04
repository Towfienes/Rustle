//! Memory: where RAM goes, as tiles. Size is RAM, colour is what Rustle is doing with it.
//! Tiles keep their spot until a change is over 15%, and glide when they resize.
use super::monitor::{AppRow, Kind, Snapshot};
use super::theme::*;
use super::{App, page_title};
use crate::engine::brain::Phase;
use crate::engine::command::Command;
use crate::engine::status::Status;
use crate::engine::treemap::Rect as TRect;
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

/// Individual apps above this get their own tile; the rest share "Other apps".
const OWN_TILE_MB: f64 = 300.0;
const GAP: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Working,
    Resting,
    Trimmed,
    /// Frozen until its terminal gets input.
    Asleep,
    Game,
    Windows,
    Untouched,
    Mixed,
    /// A worker group the watcher has not reported on yet.
    Watched,
}

impl State {
    fn color(self) -> Color32 {
        match self {
            State::Working => ACCENT,
            State::Resting | State::Trimmed | State::Asleep => REST,
            State::Game => GAME,
            State::Windows | State::Untouched | State::Mixed | State::Watched => WINDOWS,
        }
    }
    fn label(self) -> &'static str {
        match self {
            State::Working => "Working",
            State::Resting => "Resting",
            State::Trimmed => "Trimmed",
            State::Asleep => "Asleep · wakes when you type",
            State::Game => "Game · gets first pick",
            State::Windows => "Windows",
            State::Untouched => "Never touched",
            State::Mixed => "Mixed",
            State::Watched => "Watched",
        }
    }
}

#[derive(Clone, Debug)]
struct Tile {
    key: String,
    title: String,
    state: State,
    ram_mb: f64,
    /// Watcher units behind this tile (for actions).
    units: Vec<String>,
    /// App rows inside, for the detail panel.
    members: Vec<(String, f64)>,
}

fn group_state(units: &[&crate::engine::status::UnitStatus]) -> State {
    if units.iter().any(|u| u.phase == Some(Phase::Working)) {
        State::Working
    } else if !units.is_empty() && units.iter().all(|u| u.asleep) {
        State::Asleep
    } else if units.iter().any(|u| u.phase == Some(Phase::Resting)) {
        State::Resting
    } else if units.is_empty() {
        State::Watched
    } else {
        State::Trimmed
    }
}

fn build_tiles(live: &Snapshot, st: Option<&Status>, cfg: &crate::config::Config) -> Vec<Tile> {
    let mut tiles: Vec<Tile> = Vec::new();
    let mut other: Vec<&AppRow> = Vec::new();
    let mut system = (0.0, Vec::new());
    let units: Vec<&crate::engine::status::UnitStatus> =
        st.map(|s| s.units.iter().collect()).unwrap_or_default();

    let add = |tiles: &mut Vec<Tile>,
               key: &str,
               title: String,
               state: State,
               row: &AppRow,
               unit_labels: Vec<String>| {
        if let Some(t) = tiles.iter_mut().find(|t| t.key == key) {
            t.ram_mb += row.ram_mb;
            t.members.push((row.display.clone(), row.ram_mb));
            for l in unit_labels {
                if !t.units.contains(&l) {
                    t.units.push(l);
                }
            }
        } else {
            tiles.push(Tile {
                key: key.to_string(),
                title,
                state,
                ram_mb: row.ram_mb,
                units: unit_labels,
                members: vec![(row.display.clone(), row.ram_mb)],
            });
        }
    };

    for row in &live.apps {
        if row.kind == Kind::Game {
            add(
                &mut tiles,
                &row.name,
                row.display.clone(),
                State::Game,
                row,
                vec![],
            );
            continue;
        }
        if let Some(g) = cfg
            .workers
            .iter()
            .find(|g| g.enabled && crate::config::any_matches(&g.processes, &row.name))
        {
            let mine: Vec<&crate::engine::status::UnitStatus> = units
                .iter()
                .copied()
                .filter(|u| u.group == g.name)
                .collect();
            let labels = mine.iter().map(|u| u.label.clone()).collect();
            add(
                &mut tiles,
                &g.name,
                g.name.clone(),
                group_state(&mine),
                row,
                labels,
            );
            continue;
        }
        match row.name.as_str() {
            "memcompression" => {
                add(
                    &mut tiles,
                    "compression",
                    "Compression".into(),
                    State::Windows,
                    row,
                    vec![],
                );
                continue;
            }
            "msmpeng" | "mpdefendercoreservice" => {
                add(
                    &mut tiles,
                    "defender",
                    "Defender".into(),
                    State::Untouched,
                    row,
                    vec![],
                );
                continue;
            }
            _ => {}
        }
        if row.kind == Kind::Windows {
            system.0 += row.ram_mb;
            system.1.push((row.display.clone(), row.ram_mb));
        } else if row.ram_mb >= OWN_TILE_MB {
            let state = if crate::config::any_matches(&cfg.never_touch, &row.name) {
                State::Untouched
            } else {
                State::Mixed
            };
            add(
                &mut tiles,
                &row.name,
                row.display.clone(),
                state,
                row,
                vec![],
            );
        } else {
            other.push(row);
        }
    }
    // Worker groups with some sessions working and some resting become two tiles, so the
    // colour tells the truth. The group's measured RAM is split by each side's unit RAM.
    let mut split = Vec::new();
    for t in &mut tiles {
        let Some(g) = cfg.workers.iter().find(|g| g.name == t.key) else {
            continue;
        };
        let mine: Vec<&crate::engine::status::UnitStatus> = units
            .iter()
            .copied()
            .filter(|u| u.group == g.name)
            .collect();
        t.state = group_state(&mine);
        let (resting, working): (Vec<_>, Vec<_>) = mine
            .iter()
            .copied()
            .partition(|u| u.phase != Some(Phase::Working));
        let r: f64 = resting.iter().map(|u| u.ram_mb).sum();
        let w: f64 = working.iter().map(|u| u.ram_mb).sum();
        if resting.is_empty() || working.is_empty() || r + w <= 0.0 {
            continue;
        }
        let share = r / (r + w);
        let rest_state = if resting.iter().all(|u| u.asleep) {
            State::Asleep
        } else if resting.iter().any(|u| u.phase == Some(Phase::Resting)) {
            State::Resting
        } else {
            State::Trimmed
        };
        split.push(Tile {
            key: format!("{}-resting", t.key),
            title: format!(
                "{} · {} {}",
                t.title,
                resting.len(),
                if rest_state == State::Asleep {
                    "asleep"
                } else {
                    "resting"
                }
            ),
            state: rest_state,
            ram_mb: t.ram_mb * share,
            units: resting.iter().map(|u| u.label.clone()).collect(),
            members: resting
                .iter()
                .map(|u| (u.label.clone(), u.ram_mb))
                .collect(),
        });
        t.ram_mb *= 1.0 - share;
        t.title = format!("{} · {} working", t.title, working.len());
        t.state = State::Working;
        t.units = working.iter().map(|u| u.label.clone()).collect();
        t.members = working
            .iter()
            .map(|u| (u.label.clone(), u.ram_mb))
            .collect();
    }
    tiles.extend(split);
    if system.0 > 0.0 {
        let mut members = system.1;
        members.sort_by(|a, b| b.1.total_cmp(&a.1));
        tiles.push(Tile {
            key: "system".into(),
            title: "System".into(),
            state: State::Windows,
            ram_mb: system.0,
            units: vec![],
            members,
        });
    }
    if !other.is_empty() {
        let mut members: Vec<(String, f64)> = other
            .iter()
            .map(|r| (r.display.clone(), r.ram_mb))
            .collect();
        members.sort_by(|a, b| b.1.total_cmp(&a.1));
        tiles.push(Tile {
            key: "other".into(),
            title: format!("Other {} apps", other.len()),
            state: State::Mixed,
            ram_mb: other.iter().map(|r| r.ram_mb).sum(),
            units: vec![],
            members,
        });
    }
    tiles.retain(|t| t.ram_mb >= 20.0);
    fold_small(&mut tiles);
    for t in &mut tiles {
        t.members.sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    tiles
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let st = app.live_status().cloned();
    let Some(live) = app.live.clone() else {
        page_title(ui, "Memory", None);
        ui.add_space(16.0);
        card(ui, |ui| {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.label(dim("Reading your PC...")));
            ui.add_space(40.0);
        });
        return;
    };
    let free = live.ram_total_gb - live.ram_used_gb;
    let floor = app.cfg.free_ram_floor_gb;
    let chip = if free < floor {
        (format!("{free:.1} GB available · under your floor"), WARN)
    } else {
        (format!("{free:.1} GB available"), REST)
    };
    page_title(ui, "Memory", Some((&chip.0, chip.1)));
    ui.add_space(16.0);

    ram_bar_card(ui, &live, floor);
    ui.add_space(14.0);

    let tiles = build_tiles(&live, st.as_ref(), &app.cfg);
    let side = if app.mem_selected.is_some() {
        300.0
    } else {
        0.0
    };
    let gap = 14.0;
    let main_w = ui.available_width() - side - gap - 4.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.vertical(|ui| {
            ui.set_width(main_w);
            tiles_card(app, ui, &tiles);
        });
        if side > 0.0 {
            ui.vertical(|ui| {
                ui.set_width(side);
                detail(app, ui, &tiles);
            });
        }
    });
}

fn ram_bar_card(ui: &mut Ui, live: &Snapshot, floor_gb: f64) {
    card(ui, |ui| {
        let total = live.ram_total_gb.max(0.1);
        let avail = total - live.ram_used_gb;
        let compressed = live.compressed_gb.min(live.ram_used_gb);
        let apps = live.ram_used_gb - compressed;
        let cache = live.cache_gb.min(avail);
        let free = (avail - cache).max(0.0);
        let parts = [
            ("In use", apps, ACCENT),
            ("Compressed", compressed, mix(ACCENT, WINDOWS, 0.6)),
            ("Cache", cache, mix(SURFACE_HI, REST, 0.35)),
            ("Free", free, SURFACE_HI),
        ];
        ui.horizontal(|ui| {
            big_number(
                ui,
                &format!("{:.1}", live.ram_used_gb),
                &format!("of {total:.0} GB in use"),
                30.0,
            );
        });
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 7.0, SURFACE_HI);
        let mut x = rect.left();
        for (i, (_, gb, color)) in parts.iter().enumerate() {
            let w = (gb / total) as f32 * rect.width();
            let target =
                ui.ctx()
                    .animate_value_with_time(ui.scope_id().with(("ram-part", i)), w, 0.3);
            if target > 0.5 {
                let r = Rect::from_min_size(pos2(x, rect.top()), vec2(target, rect.height()));
                p.rect_filled(r, 7.0, *color);
            }
            x += target;
        }
        // the floor: below this much free memory, idle apps are trimmed
        let fx = rect.right() - (floor_gb / total) as f32 * rect.width();
        p.line_segment(
            [pos2(fx, rect.top() - 5.0), pos2(fx, rect.bottom() + 5.0)],
            Stroke::new(1.5, TEXT),
        );
        p.text(
            pos2(fx, rect.bottom() + 8.0),
            Align2::CENTER_TOP,
            format!("floor {floor_gb:.0} GB"),
            FontId::new(11.0, FontFamily::Proportional),
            DIM,
        );
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            for (label, gb, color) in parts {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(r, 3.0, color);
                ui.label(RichText::new(label).size(12.5).color(DIM));
                ui.label(
                    RichText::new(format!("{gb:.1} GB"))
                        .size(12.5)
                        .family(medium()),
                );
                ui.add_space(14.0);
            }
        });
    });
}

/// Tiles too small to read (or past the twelfth) go into "Other", so every tile can show its
/// name and number and the map stays calm. Games always keep their own tile.
fn fold_small(tiles: &mut Vec<Tile>) {
    let total: f64 = tiles.iter().map(|t| t.ram_mb).sum();
    let min = (total * 0.03).max(150.0);
    tiles.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb));
    let mut keep = Vec::new();
    let mut folded = Vec::new();
    for t in tiles.drain(..) {
        let small = t.ram_mb < min || keep.len() >= 11;
        // games and what Rustle rested are the point of the map: they always keep a tile
        let keep_own = matches!(
            t.state,
            State::Game | State::Resting | State::Trimmed | State::Asleep
        );
        if t.key != "other" && !keep_own && small {
            folded.push(t);
        } else {
            keep.push(t);
        }
    }
    if !folded.is_empty() {
        let pos = keep.iter().position(|t| t.key == "other");
        let other = match pos {
            Some(i) => &mut keep[i],
            None => {
                keep.push(Tile {
                    key: "other".into(),
                    title: String::new(),
                    state: State::Mixed,
                    ram_mb: 0.0,
                    units: vec![],
                    members: vec![],
                });
                keep.last_mut().unwrap()
            }
        };
        for t in folded {
            other.ram_mb += t.ram_mb;
            other.members.push((t.title, t.ram_mb));
        }
        other.title = format!("Other {} apps", other.members.len());
    }
    *tiles = keep;
}

fn tiles_card(app: &mut App, ui: &mut Ui, tiles: &[Tile]) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "By app");
            ui.label(dim("Size is RAM. Colour is what Rustle is doing with it."));
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (label, c) in [
                ("Working", ACCENT),
                ("Resting", REST),
                ("Game", GAME),
                ("Windows", WINDOWS),
            ] {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, c);
                ui.label(RichText::new(label).size(12.0).color(FAINT));
                ui.add_space(8.0);
            }
        });
        ui.add_space(10.0);

        // fill the window, never shorter than a readable map
        let h = (ui.available_height() - 36.0).clamp(320.0, 640.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        // While the pointer is on the map the layout holds still, so a click always lands on
        // the tile under it. Small drifts never move blocks; only a real change does.
        let frozen = ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| area.contains(p));
        let items: Vec<(String, f64)> = tiles.iter().map(|t| (t.key.clone(), t.ram_mb)).collect();
        let layout = app.mem_layout.update(
            &items,
            TRect {
                x: 0.0,
                y: 0.0,
                w: area.width() + GAP,
                h: area.height() + GAP,
            },
            0.03,
            frozen,
        );
        // A new layout does not fly tiles across each other: the map dips and comes back
        // with the blocks in their new places.
        let now = ui.input(|i| i.time);
        let version = app.mem_layout.version();
        if app.mem_version != version {
            if app.mem_version != 0 {
                app.mem_relaid_at = now;
            }
            app.mem_version = version;
        }
        let since = (now - app.mem_relaid_at) as f32;
        let dip = if since < 0.25 {
            ui.ctx().request_repaint();
            0.45 + 0.55 * (since / 0.25)
        } else {
            1.0
        };
        let placed: Vec<(&Tile, TRect)> = layout
            .iter()
            .filter_map(|(k, r)| tiles.iter().find(|t| &t.key == k).map(|t| (t, *r)))
            .collect();
        for (t, r) in placed {
            // glide to the new size
            let id = ui.scope_id().with(("tile", &t.key));
            let rect = Rect::from_min_size(
                pos2(area.left() + r.x, area.top() + r.y),
                vec2((r.w - GAP).max(0.0), (r.h - GAP).max(0.0)),
            );
            if rect.width() < 2.0 || rect.height() < 2.0 {
                continue;
            }
            // a tile that was not on the map a moment ago fades in instead of popping
            // (born at, last frame drawn): missing from the previous frame counts as new
            let pass = ui.ctx().cumulative_pass_nr();
            let born = ui.ctx().data_mut(|d| {
                let slot = d.get_temp_mut_or_insert_with(id.with("life"), || (now, pass));
                if slot.1 + 1 < pass {
                    slot.0 = now;
                }
                slot.1 = pass;
                slot.0
            });
            let age = (now - born) as f32;
            let fade = (age / 0.3).clamp(0.0, 1.0);
            if fade < 1.0 {
                ui.ctx().request_repaint();
            }
            let selected = app.mem_selected.as_deref() == Some(t.key.as_str());
            let resp = ui
                .interact(rect, id, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            paint_tile(
                ui,
                rect,
                t,
                selected,
                resp.hovered(),
                age == 0.0,
                fade * dip,
            );
            if resp.clicked() {
                app.mem_selected = if selected { None } else { Some(t.key.clone()) };
            }
            resp.on_hover_text(format!("{} · {}", t.title, fmt_mb(t.ram_mb)));
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Click a tile for options · tiles hold still while your pointer is on the map",
            )
            .size(12.0)
            .color(FAINT),
        );
    });
}

fn paint_tile(ui: &Ui, rect: Rect, t: &Tile, selected: bool, hovered: bool, new: bool, fade: f32) {
    // the colour fades when the state changes: copper rusting to verdigris when an app rests
    let id = ui.scope_id().with(("tile-color", &t.key));
    if new && matches!(t.state, State::Resting | State::Trimmed | State::Asleep) {
        // a group just split off to rest: start it copper so it visibly rusts
        for (n, v) in [("r", ACCENT.r()), ("g", ACCENT.g()), ("b", ACCENT.b())] {
            ui.ctx().animate_value_with_time(id.with(n), v as f32, 0.6);
        }
    }
    let target = t.state.color();
    let c = [target.r(), target.g(), target.b()].map(|v| v as f32);
    let r = ui.ctx().animate_value_with_time(id.with("r"), c[0], 0.6);
    let g = ui.ctx().animate_value_with_time(id.with("g"), c[1], 0.6);
    let b = ui.ctx().animate_value_with_time(id.with("b"), c[2], 0.6);
    let color = Color32::from_rgb(r as u8, g as u8, b as u8);

    let fill = mix(SURFACE, color, if hovered { 0.34 } else { 0.28 });
    let stroke = if selected {
        Stroke::new(1.5, color)
    } else {
        Stroke::new(1.0, mix(SURFACE, color, 0.45))
    };
    let mut p = ui.painter_at(rect.expand(2.0));
    p.set_opacity(fade);
    p.rect(rect, 10.0, fill, stroke, StrokeKind::Inside);
    if t.state == State::Untouched {
        // dashed edge: Rustle never touches it
        dashed_rect(&p, rect.shrink(0.5), mix(SURFACE, TEXT, 0.25));
    }

    let pad = 12.0;
    let inner = rect.shrink(pad);
    let small = rect.width() < 92.0 || rect.height() < 70.0;
    let tiny = rect.width() < 56.0 || rect.height() < 44.0;
    let text_c = mix(TEXT, color, 0.15);
    let mut clip = ui.painter_at(rect.shrink(4.0));
    clip.set_opacity(fade);
    let short = !tiny && rect.height() < 72.0;
    if short {
        // name left, number right, on one line
        let (num, _) = if t.ram_mb >= 1024.0 {
            (format!("{:.1}", t.ram_mb / 1024.0), "GB")
        } else {
            (format!("{:.0}", t.ram_mb), "MB")
        };
        let ng = ui
            .painter()
            .layout_no_wrap(num, FontId::new(15.0, semibold()), TEXT);
        let nw = ng.size().x;
        clip.galley(
            pos2(inner.right() - nw, rect.center().y - ng.size().y / 2.0),
            ng,
            TEXT,
        );
        let room = inner.width() - nw - 8.0;
        if room > 24.0 {
            let title_g = elide(ui, &t.title, FontId::new(13.0, semibold()), room, text_c);
            clip.galley(
                pos2(inner.left(), rect.center().y - title_g.size().y / 2.0),
                title_g,
                text_c,
            );
        }
        return;
    }
    if !tiny {
        let title_g = elide(
            ui,
            &t.title,
            FontId::new(13.5, semibold()),
            inner.width(),
            text_c,
        );
        clip.galley(inner.left_top(), title_g, text_c);
        if !small {
            clip.text(
                inner.left_top() + vec2(0.0, 20.0),
                Align2::LEFT_TOP,
                format!("· {}", t.state.label()),
                FontId::new(12.0, FontFamily::Proportional),
                mix(DIM, color, 0.5),
            );
        }
    }
    // the number, bottom left; big tiles get a big number
    let big = rect.height() > 180.0 && rect.width() > 180.0;
    let (num, unit) = if t.ram_mb >= 1024.0 {
        (format!("{:.1}", t.ram_mb / 1024.0), "GB")
    } else {
        (format!("{:.0}", t.ram_mb), "MB")
    };
    let size = if big {
        30.0
    } else if tiny {
        11.5
    } else {
        18.0
    };
    let ng = ui
        .painter()
        .layout_no_wrap(num, FontId::new(size, semibold()), TEXT);
    let pos = if tiny {
        rect.center() - ng.size() / 2.0
    } else {
        pos2(inner.left(), inner.bottom() - ng.size().y)
    };
    let nw = ng.size().x;
    let nh = ng.size().y;
    clip.galley(pos, ng, TEXT);
    if !tiny && nw + 30.0 < inner.width() {
        clip.text(
            pos2(pos.x + nw + 4.0, pos.y + nh - 3.0),
            Align2::LEFT_BOTTOM,
            unit,
            FontId::new(11.5, FontFamily::Proportional),
            DIM,
        );
    }
}

fn dashed_rect(p: &egui::Painter, r: Rect, c: Color32) {
    let st = Stroke::new(1.0, c);
    let pts = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    for w in pts.windows(2) {
        p.extend(egui::Shape::dashed_line(&[w[0], w[1]], st, 4.0, 4.0));
    }
}

fn detail(app: &mut App, ui: &mut Ui, tiles: &[Tile]) {
    let Some(key) = app.mem_selected.clone() else {
        return;
    };
    let Some(t) = tiles.iter().find(|t| t.key == key) else {
        app.mem_selected = None;
        return;
    };
    card(ui, |ui| {
        ui.horizontal(|ui| {
            pill(ui, t.state.label(), t.state.color());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(RichText::new("✕").color(FAINT)).frame(false))
                    .clicked()
                {
                    app.mem_selected = None;
                }
            });
        });
        ui.add_space(6.0);
        ui.label(RichText::new(&t.title).size(20.0).family(semibold()));
        let (v, u) = if t.ram_mb >= 1024.0 {
            (format!("{:.1}", t.ram_mb / 1024.0), "GB")
        } else {
            (format!("{:.0}", t.ram_mb), "MB")
        };
        big_number(ui, &v, u, 40.0);
        ui.add_space(8.0);
        for (name, mb) in t.members.iter().take(8) {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(name).size(13.0).color(DIM)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(fmt_mb(*mb)).size(12.5).family(medium()));
                });
            });
        }
        ui.add_space(10.0);
        let can_act = !t.units.is_empty();
        let explain = match t.state {
            State::Game => "Your game gets the room. Rustle never trims it.",
            State::Windows => "Windows itself. Rustle leaves it alone.",
            State::Untouched => "On your never-touch list.",
            _ if !can_act => {
                "Not watched by Rustle. Add it to a worker list in Settings to let it rest."
            }
            _ => "Trim moves its memory to disk. It wakes in about a second when you use it.",
        };
        ui.label(RichText::new(explain).size(12.5).color(FAINT));
        ui.add_space(10.0);
        if can_act {
            let full = ui.available_width();
            ui.allocate_ui(vec2(full, 0.0), |ui| {
                if wide_button(ui, "Trim now", Tone::Primary) {
                    for l in &t.units {
                        app.send(Command::Trim(l.clone()));
                    }
                    app.toast(format!("Trimming {}", t.title));
                }
                ui.add_space(6.0);
                let (label, cmd): (&str, fn(String) -> Command) = if t.state == State::Working {
                    ("Rest now", Command::Rest)
                } else {
                    ("Wake", Command::Wake)
                };
                if wide_button(ui, label, Tone::Quiet) {
                    for l in &t.units {
                        app.send(cmd(l.clone()));
                    }
                }
                ui.add_space(6.0);
                if wide_button(ui, "Never rest", Tone::Quiet) {
                    let names: Vec<String> = app
                        .live_status()
                        .map(|s| {
                            s.units
                                .iter()
                                .filter(|u| t.units.contains(&u.label))
                                .map(|u| u.process.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut seen = std::collections::HashSet::new();
                    for n in names.into_iter().filter(|n| seen.insert(n.clone())) {
                        app.send(Command::NeverRest(n));
                    }
                    app.toast(format!("{} will never rest", t.title));
                }
            });
        }
    });
}

fn wide_button(ui: &mut Ui, label: &str, tone: Tone) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    let hover = resp.hovered();
    let (fill, text, stroke) = match tone {
        Tone::Primary => (
            if hover {
                mix(ACCENT, TEXT, 0.15)
            } else {
                ACCENT
            },
            ON_ACCENT,
            Stroke::NONE,
        ),
        _ => (
            if hover { SURFACE_HI } else { SURFACE },
            TEXT,
            Stroke::new(1.0, if hover { BORDER_HI } else { BORDER }),
        ),
    };
    ui.painter()
        .rect(rect, 10.0, fill, stroke, StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(13.5, semibold()),
        text,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
