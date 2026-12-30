// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Memory: where RAM goes, as two shelves. Awake apps on top, what Rustle rested below; a
//! row's bar is its RAM and glides when the number moves.
use super::monitor::{AppRow, EndTarget, Kind, Snapshot, can_end};
use super::theme::*;
use super::{App, page_title};
use crate::engine::brain::Phase;
use crate::engine::command::Command;
use crate::engine::status::Status;
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

/// Individual apps above this get their own tile; the rest share "Other apps".
const OWN_TILE_MB: f64 = 300.0;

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
    members: Vec<Member>,
}

/// One line in the detail panel: an app or one session, and what End would close (None:
/// Windows or protected, never ended from here).
#[derive(Clone, Debug)]
struct Member {
    name: String,
    mb: f64,
    end: Option<EndTarget>,
}

fn member_of(row: &AppRow, cfg: &crate::config::Config) -> Member {
    Member {
        name: row.display.clone(),
        mb: row.ram_mb,
        end: can_end(row.kind, &row.name, cfg).then(|| EndTarget::of_row(row)),
    }
}

/// One session of a worker group ("claude #10340"): End closes it and what it started.
fn member_of_unit(u: &crate::engine::status::UnitStatus, cfg: &crate::config::Config) -> Member {
    let pid = u
        .label
        .rsplit_once('#')
        .and_then(|(_, p)| p.trim().parse::<u32>().ok());
    Member {
        name: u.label.clone(),
        mb: u.ram_mb,
        end: pid
            .filter(|_| can_end(Kind::Agent, &u.process, cfg))
            .map(|pid| EndTarget {
                display: u.label.clone(),
                pids: vec![pid],
                tree: true,
            }),
    }
}

/// Everything in `members` as one End, if every one of them may be ended.
fn end_all(members: &[Member], display: &str) -> Option<EndTarget> {
    let mut pids = Vec::new();
    let mut tree = false;
    for m in members {
        let e = m.end.as_ref()?;
        pids.extend_from_slice(&e.pids);
        tree |= e.tree;
    }
    (!pids.is_empty()).then(|| EndTarget {
        display: display.to_string(),
        pids,
        tree,
    })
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
            t.members.push(member_of(row, cfg));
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
                members: vec![member_of(row, cfg)],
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
            system.1.push(member_of(row, cfg));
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
        if resting.is_empty() {
            continue;
        }
        let rest_state = if resting.iter().all(|u| u.asleep) {
            State::Asleep
        } else if resting.iter().any(|u| u.phase == Some(Phase::Resting)) {
            State::Resting
        } else {
            State::Trimmed
        };
        let word = if rest_state == State::Asleep {
            "asleep"
        } else {
            "resting"
        };
        let title = format!("{} · {} {word}", t.title, resting.len());
        if working.is_empty() {
            // the whole group rests: one tile, and it says how many
            if resting.len() > 1 {
                t.title = title;
            }
            continue;
        }
        let share = r / (r + w).max(f64::MIN_POSITIVE);
        split.push(Tile {
            key: format!("{}-resting", t.key),
            title,
            state: rest_state,
            ram_mb: t.ram_mb * share,
            units: resting.iter().map(|u| u.label.clone()).collect(),
            members: resting.iter().map(|u| member_of_unit(u, cfg)).collect(),
        });
        t.ram_mb *= 1.0 - share;
        t.title = format!("{} · {} working", t.title, working.len());
        t.state = State::Working;
        t.units = working.iter().map(|u| u.label.clone()).collect();
        t.members = working.iter().map(|u| member_of_unit(u, cfg)).collect();
    }
    tiles.extend(split);
    if system.0 > 0.0 {
        let mut members = system.1;
        members.sort_by(|a, b| b.mb.total_cmp(&a.mb));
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
        let mut members: Vec<Member> = other.iter().map(|r| member_of(r, cfg)).collect();
        members.sort_by(|a, b| b.mb.total_cmp(&a.mb));
        tiles.push(Tile {
            key: "other".into(),
            title: format!("Other {} apps", other.len()),
            state: State::Mixed,
            ram_mb: other.iter().map(|r| r.ram_mb).sum(),
            units: vec![],
            members,
        });
    }
    // a sleeping agent holds a few MB: whatever rests is shown, however small
    tiles.retain(|t| asleep(t.state) || t.ram_mb >= 20.0);
    fold_small(&mut tiles);
    for t in &mut tiles {
        // Windows and the never-touch list (Defender) are never ended from here
        if matches!(t.state, State::Windows | State::Untouched) {
            for m in &mut t.members {
                m.end = None;
            }
        }
        t.members.sort_by(|a, b| b.mb.total_cmp(&a.mb));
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

    let optimized = st.as_ref().and_then(|s| s.optimized.clone());
    ram_bar_card(app, ui, &live, floor, optimized);
    ui.add_space(14.0);

    let tiles = build_tiles(&live, st.as_deref(), &app.cfg);
    let side = if app.mem_selected.is_some() {
        side_width(ui.available_width(), 300.0)
    } else {
        0.0
    };
    let gap = 14.0;
    let main_w = if side > 0.0 {
        ui.available_width() - side - gap
    } else {
        ui.available_width()
    };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.vertical(|ui| {
            ui.set_width(main_w);
            shelves_card(app, ui, &tiles);
        });
        if side > 0.0 {
            ui.vertical(|ui| {
                ui.set_width(side);
                detail(app, ui, &tiles);
            });
        }
    });
}

/// How long the Optimize RAM result stays up, and how long Rustle waits for the watcher.
const RESULT_SECS: f32 = 9.0;
const WAIT_SECS: f32 = 8.0;

fn ram_bar_card(
    app: &mut App,
    ui: &mut Ui,
    live: &Snapshot,
    floor_gb: f64,
    optimized: Option<crate::engine::status::Optimized>,
) {
    let now = ui.input(|i| i.time);
    // the run in flight and, once the watcher answered, its result and when it arrived
    let last = optimized.clone();
    let result = app
        .optimize
        .and_then(|(_, unix)| optimized.filter(|o| o.at + 1 >= unix));
    let pending = app.optimize.is_some() && result.is_none();
    if let Some((clicked, _)) = app.optimize {
        let age = (now - clicked) as f32;
        if (pending && age > WAIT_SECS) || age > WAIT_SECS + RESULT_SECS {
            app.optimize = None;
        }
    }
    let result_age = result.as_ref().map(|_| {
        let id = egui::Id::unique("optimize-result-at");
        ui.ctx()
            .data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now))
    });
    if result.is_none() {
        ui.ctx()
            .data_mut(|d| d.remove::<f64>(egui::Id::unique("optimize-result-at")));
    }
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if pending { "Optimizing…" } else { "Optimize RAM" };
                if button(ui, label, Tone::Primary, !pending)
                    .on_hover_text(
                        "Idle apps hand back memory they are not using. Apps that are working, games, voice and music are left alone: trimming them only makes them read it straight back.",
                    )
                    .clicked()
                {
                    app.send(Command::OptimizeRam);
                    app.optimize = Some((now, crate::engine::status::unix_now()));
                }
            });
        });
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(rect, 7.0, SURFACE_HI);
        let mut x = rect.left();
        for (i, (_, gb, color)) in parts.iter().enumerate() {
            let fraction = (gb / total) as f32;
            let share = ui.ctx().animate_value_with_time(
                ui.scope_id().with(("ram-part", i)),
                fraction,
                0.3,
            );
            let target = (share * rect.width()).min((rect.right() - x).max(0.0));
            if target > 0.5 {
                let r = Rect::from_min_size(pos2(x, rect.top()), vec2(target, rect.height()));
                p.rect_filled(r, 7.0, *color);
            }
            x += target;
        }
        // the floor: below this much free memory, idle apps are trimmed
        let fx = rect.right() - (floor_gb / total).clamp(0.0, 1.0) as f32 * rect.width();
        p.line_segment(
            [pos2(fx, rect.top() - 5.0), pos2(fx, rect.bottom() + 5.0)],
            Stroke::new(1.5, TEXT),
        );
        let inset = 38.0_f32.min(rect.width() * 0.5);
        p.text(
            pos2(
                fx.max(rect.left() + inset).min(rect.right() - inset),
                rect.bottom() + 8.0,
            ),
            Align2::CENTER_TOP,
            format!("floor {floor_gb:.0} GB"),
            FontId::new(11.0, FontFamily::Proportional),
            DIM,
        );
        // while the watcher works: a soft band of light sweeps along the bar
        if pending {
            let t = ((now * 0.9) % 1.0) as f32;
            let band = rect.width() * 0.22;
            let x = rect.left() - band + t * (rect.width() + band * 2.0);
            let steps = 12;
            for i in 0..steps {
                let f = i as f32 / steps as f32;
                let a = (1.0 - (f * 2.0 - 1.0).abs()) * 0.35;
                let r = Rect::from_min_max(
                    pos2((x + f * band).max(rect.left()), rect.top()),
                    pos2(
                        (x + (f + 1.0 / steps as f32) * band).min(rect.right()),
                        rect.bottom(),
                    ),
                );
                if r.width() > 0.0 {
                    p.rect_filled(r, 0.0, Color32::WHITE.gamma_multiply(a * 0.5));
                }
            }
            ui.ctx().request_repaint();
        }
        // the moment it lands: a verdigris glow that breathes out
        if let Some(age) = result_age.map(|t| (now - t) as f32)
            && age < 1.2
        {
            let k = 1.0 - age / 1.2;
            p.rect_stroke(
                rect.expand(2.0 + (1.0 - k) * 4.0),
                9.0,
                Stroke::new(1.5, REST.gamma_multiply(k)),
                StrokeKind::Outside,
            );
            ui.ctx().request_repaint();
        }
        ui.add_space(22.0);
        ui.horizontal_wrapped(|ui| {
            for (label, gb, color) in parts {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, color);
                    ui.label(RichText::new(label).size(12.5).color(DIM));
                    ui.label(
                        RichText::new(format!("{gb:.1} GB"))
                            .size(12.5)
                            .family(medium()),
                    );
                    ui.add_space(14.0);
                });
            }
        });
        if let (Some(o), Some(at)) = (&result, result_age) {
            optimize_result(ui, o, (now - at) as f32);
        } else if let Some(o) = last.filter(|o| o.came_back_pct.is_some()) {
            // the honest part, once the two-minute check is in: how much stayed handed back
            let mins = crate::engine::status::unix_now().saturating_sub(o.at) / 60;
            if mins < 60 {
                let freed = (o.after_gb - o.before_gb).max(0.0);
                let back = o.came_back_pct.unwrap_or(0);
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!(
                        "Last Optimize RAM, {mins} min ago: freed {freed:.1} GB, and apps took back {back}% within 2 min. Apps that take it back are left alone next time."
                    ))
                    .size(12.0)
                    .color(DIM),
                );
            }
        }
    });
}

/// The Optimize RAM result: the number counts up, then the strip fades after a while.
fn optimize_result(ui: &mut Ui, o: &crate::engine::status::Optimized, age: f32) {
    let fade = ((RESULT_SECS - age) / 0.6).clamp(0.0, 1.0);
    let rise = ((age / 0.35).clamp(0.0, 1.0)).powf(0.5);
    if fade <= 0.0 {
        return;
    }
    let freed = (o.after_gb - o.before_gb).max(0.0);
    let count = (age / 0.9).clamp(0.0, 1.0);
    let count = 1.0 - (1.0 - count).powi(3);
    ui.add_space(14.0 - (1.0 - rise) * 6.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let p = ui.painter();
    let a = fade * rise;
    p.rect_filled(rect, 12.0, mix(SURFACE, REST, 0.10).gamma_multiply(a));
    p.rect_stroke(
        rect,
        12.0,
        Stroke::new(1.0, mix(BORDER, REST, 0.4).gamma_multiply(a)),
        StrokeKind::Inside,
    );
    let mid = rect.center().y;
    draw_icon(
        p,
        pos2(rect.left() + 26.0, mid),
        18.0,
        Icon::Sparkle,
        REST.gamma_multiply(a),
    );
    let (head, sub) = if freed < 0.05 {
        (
            "Already lean".to_string(),
            format!(
                "{} apps checked · nothing much to hand back right now",
                o.processes
            ),
        )
    } else {
        (
            format!("+{:.1} GB free", freed * count as f64),
            format!(
                "{} idle apps handed back memory · {} working left alone · free {:.1} → {:.1} GB",
                o.processes,
                o.busy + o.learned,
                o.before_gb,
                o.after_gb
            ),
        )
    };
    p.text(
        pos2(rect.left() + 50.0, mid - 9.0),
        Align2::LEFT_CENTER,
        head,
        FontId::new(17.0, semibold()),
        TEXT.gamma_multiply(a),
    );
    p.text(
        pos2(rect.left() + 50.0, mid + 12.0),
        Align2::LEFT_CENTER,
        sub,
        FontId::new(12.5, FontFamily::Proportional),
        DIM.gamma_multiply(a),
    );
    if age < RESULT_SECS {
        ui.ctx().request_repaint();
    }
}

/// Rows too small to matter (or past the fourteenth) go into "Other", so the shelves stay
/// short. Games and whatever Rustle rested always keep their own row.
fn fold_small(tiles: &mut Vec<Tile>) {
    let total: f64 = tiles.iter().map(|t| t.ram_mb).sum();
    let min = (total * 0.01).max(60.0);
    tiles.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb));
    let mut keep = Vec::new();
    let mut folded = Vec::new();
    for t in tiles.drain(..) {
        let small = t.ram_mb < min || keep.len() >= 13;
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
            let end = end_all(&t.members, &t.title);
            other.members.push(Member {
                name: t.title,
                mb: t.ram_mb,
                end,
            });
        }
        other.title = format!("Other {} apps", other.members.len());
    }
    *tiles = keep;
}

fn asleep(s: State) -> bool {
    matches!(s, State::Resting | State::Trimmed | State::Asleep)
}

const ROW: f32 = 46.0;
const SHELF_HEAD: f32 = 44.0;

fn shelves_card(app: &mut App, ui: &mut Ui, tiles: &[Tile]) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, "By app");
            ui.label(dim(
                "Length is RAM. What Rustle rests sinks to the shelf below and hands memory back.",
            ));
        });
        ui.add_space(12.0);

        let awake_n = tiles.iter().filter(|t| !asleep(t.state)).count();
        let asleep_n = tiles.len() - awake_n;
        let height = SHELF_HEAD * 2.0 + ROW * (awake_n.max(1) + asleep_n) as f32 + 6.0;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let frozen = ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| area.contains(p));
        let items: Vec<(&str, f64)> = tiles.iter().map(|t| (t.key.as_str(), t.ram_mb)).collect();
        let order = app.mem_order.update(&items, 0.12, frozen);
        let max_ram = tiles.iter().map(|t| t.ram_mb).fold(1.0, f64::max);
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();

        // where each row should sit: awake shelf first, then the asleep shelf
        let mut targets: Vec<(&Tile, f32)> = Vec::new();
        let mut y = SHELF_HEAD;
        for k in order.iter() {
            if let Some(t) = tiles.iter().find(|t| &t.key == k && !asleep(t.state)) {
                targets.push((t, y));
                y += ROW;
            }
        }
        if awake_n == 0 {
            y += ROW;
        }
        let asleep_head = y;
        y += SHELF_HEAD;
        for k in order.iter() {
            if let Some(t) = tiles.iter().find(|t| &t.key == k && asleep(t.state)) {
                targets.push((t, y));
                y += ROW;
            }
        }

        let p = ui.painter().clone();
        let resting_mb: f64 = tiles
            .iter()
            .filter(|t| asleep(t.state))
            .map(|t| t.ram_mb)
            .sum();
        shelf_head(
            ui,
            area,
            0.0,
            Icon::Sparkle,
            ACCENT,
            "Awake",
            &format!("{awake_n}"),
            "",
        );
        let head_y =
            ctx.animate_value_with_time(egui::Id::unique("mem-asleep-head"), asleep_head, 0.35);
        shelf_head(
            ui,
            area,
            head_y,
            Icon::Moon,
            REST,
            "Asleep",
            &format!("{asleep_n}"),
            &if asleep_n == 0 {
                "Nothing resting yet. Idle apps settle here by themselves.".to_string()
            } else {
                format!("holding {} in RAM", fmt_mb(resting_mb))
            },
        );

        for (t, target_y) in targets {
            let id = egui::Id::unique(("shelf-row", &t.key));
            let y = ctx.animate_value_with_time(id.with("y"), target_y, 0.35);
            let rect = Rect::from_min_size(
                pos2(area.left(), area.top() + y),
                vec2(area.width(), ROW - 6.0),
            );
            let resp = ui
                .interact(rect, id, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let selected = app.mem_selected.as_deref() == Some(t.key.as_str());
            let cut = paint_row(ui, &p, rect, t, max_ram, selected, resp.hovered(), now);
            let resp = if cut {
                resp.on_hover_text(format!("{}\n{}", t.title, t.state.label()))
            } else {
                resp
            };
            if resp.clicked() {
                app.mem_selected = if selected { None } else { Some(t.key.clone()) };
            }
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("Click a row for options · rows hold still while your pointer is here")
                .size(12.0)
                .color(FAINT),
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn shelf_head(
    ui: &Ui,
    area: Rect,
    y: f32,
    icon: Icon,
    color: Color32,
    name: &str,
    count: &str,
    note: &str,
) {
    let mid = area.top() + y + SHELF_HEAD * 0.45;
    let p = ui.painter();
    draw_icon(p, pos2(area.left() + 8.0, mid), 14.0, icon, color);
    let g = p.layout_no_wrap(name.to_uppercase(), FontId::new(11.5, semibold()), color);
    let x = area.left() + 22.0;
    p.galley(pos2(x, mid - g.size().y / 2.0), g.clone(), color);
    let x = x + g.size().x + 8.0;
    let counted = p.text(
        pos2(x, mid),
        Align2::LEFT_CENTER,
        count,
        FontId::new(11.5, medium()),
        FAINT,
    );
    let font = FontId::new(12.0, FontFamily::Proportional);
    let g = elide(ui, note, font, area.right() - counted.right() - 12.0, FAINT);
    let at = pos2(area.right() - g.size().x, mid - g.size().y / 2.0);
    if g.text() != note {
        let r = Rect::from_min_size(at, g.size());
        ui.interact(r, ui.scope_id().with(("shelf-note", name)), Sense::hover())
            .on_hover_text(note);
    }
    p.galley(at, g, FAINT);

    let line_y = area.top() + y + SHELF_HEAD - 8.0;
    p.line_segment(
        [pos2(area.left(), line_y), pos2(area.right(), line_y)],
        Stroke::new(1.0, mix(BORDER, color, 0.25)),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &Ui,
    p: &egui::Painter,
    rect: Rect,
    t: &Tile,
    max_ram: f64,
    selected: bool,
    hovered: bool,
    now: f64,
) -> bool {
    let ctx = ui.ctx();
    let id = egui::Id::unique(("shelf-row", &t.key));
    // the colour turns as the state changes: copper rusting to verdigris when an app rests
    let to_rest = if asleep(t.state) { 1.0 } else { 0.0 };
    let k = ctx.animate_value_with_time(id.with("rust"), to_rest, 0.6);
    let base = match t.state {
        State::Game => GAME,
        State::Working => ACCENT,
        _ if asleep(t.state) => REST,
        _ => WINDOWS,
    };
    let color = if matches!(t.state, State::Working) || asleep(t.state) {
        mix(ACCENT, REST, k)
    } else {
        base
    };
    if selected || hovered {
        p.rect_filled(
            rect.expand2(vec2(6.0, 0.0)),
            10.0,
            if selected {
                SURFACE_HI
            } else {
                mix(SURFACE, SURFACE_HI, 0.6)
            },
        );
    }
    if selected {
        p.rect_stroke(
            rect.expand2(vec2(6.0, 0.0)),
            10.0,
            Stroke::new(1.0, mix(BORDER_HI, color, 0.5)),
            StrokeKind::Inside,
        );
    }
    let mid = rect.center().y;
    // name and what Rustle is doing with it
    let name_w = 210.0_f32.min(rect.width() * 0.4);
    p.circle_filled(pos2(rect.left() + 6.0, mid), 4.0, color);
    let name = elide(
        ui,
        &t.title,
        FontId::new(13.5, semibold()),
        name_w - 22.0,
        TEXT,
    );
    let mut cut = name.text() != t.title;
    p.galley(pos2(rect.left() + 18.0, mid - 15.0), name, TEXT);
    let sub_color = mix(FAINT, color, 0.55);
    let sub = elide(
        ui,
        t.state.label(),
        FontId::new(11.5, FontFamily::Proportional),
        name_w - 22.0,
        sub_color,
    );
    cut |= sub.text() != t.state.label();
    p.galley(
        pos2(rect.left() + 18.0, mid + 8.0 - sub.size().y / 2.0),
        sub,
        sub_color,
    );

    // the bar: its length is RAM and it glides when the number moves
    let num_w = 78.0;
    let bar = Rect::from_min_max(
        pos2(rect.left() + name_w, mid - 4.0),
        pos2(rect.right() - num_w - 12.0, mid + 4.0),
    );
    p.rect_filled(bar, 4.0, mix(SURFACE, SURFACE_HI, 0.8));
    let frac = (t.ram_mb / max_ram).clamp(0.0, 1.0) as f32;
    let w = ctx.animate_value_with_time(id.with("w"), frac, 0.5) * bar.width();
    // memory just handed back: a ghost of the old length fades out behind the bar
    let (ghost_from, ghost_at) = ctx.data_mut(|d| {
        let slot =
            d.get_temp_mut_or_insert_with(id.with("ghost"), || (t.ram_mb, t.ram_mb, f64::MIN));
        // slot: (last seen MB, ghost MB, ghost start)
        if t.ram_mb < slot.0 * 0.8 && slot.0 - t.ram_mb > 40.0 {
            slot.1 = slot.0;
            slot.2 = now;
        }
        slot.0 = t.ram_mb;
        (slot.1, slot.2)
    });
    let ghost_age = (now - ghost_at) as f32;
    if ghost_age < 1.8 {
        let a = 1.0 - (ghost_age / 1.8);
        let gw = (ghost_from / max_ram).clamp(0.0, 1.0) as f32 * bar.width();
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(gw, bar.height())),
            4.0,
            mix(SURFACE_HI, REST, 0.35).gamma_multiply(a),
        );
        // above the bar's old end: beside it, it ran under the number
        p.text(
            pos2(bar.left() + gw.max(64.0), bar.top() - 2.0),
            Align2::RIGHT_BOTTOM,
            format!("-{}", fmt_mb(ghost_from - t.ram_mb)),
            FontId::new(12.0, medium()),
            REST.gamma_multiply(a),
        );
        ctx.request_repaint();
    }
    if w > 0.5 {
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(w.max(4.0), bar.height())),
            4.0,
            color,
        );
    }
    p.text(
        pos2(rect.right(), mid),
        Align2::RIGHT_CENTER,
        fmt_mb(t.ram_mb),
        FontId::new(14.0, medium()),
        TEXT,
    );
    cut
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
            // the close cross takes its place first; the pill gets what is left
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_filled(r, 6.0, SURFACE_HI);
                }
                paint_x(
                    ui.painter(),
                    r.center(),
                    4.5,
                    if resp.hovered() { TEXT } else { FAINT },
                );
                if resp.clicked() {
                    app.mem_selected = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    pill(ui, t.state.label(), t.state.color());
                });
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
        // room for the end button stays even while it is hidden, so numbers never jump
        let end_w = if t.members.iter().any(|m| m.end.is_some()) {
            30.0
        } else {
            0.0
        };
        let mut ask: Option<EndTarget> = None;
        for m in t.members.iter().take(8) {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
            let over = ui.rect_contains_pointer(rect);
            let cy = rect.center().y;
            if over {
                ui.painter()
                    .rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, SURFACE_HI);
            }
            let mb_right = rect.right() - end_w;
            ui.painter().text(
                pos2(mb_right, cy),
                Align2::RIGHT_CENTER,
                fmt_mb(m.mb),
                FontId::new(12.5, medium()),
                TEXT,
            );
            let name_rect =
                Rect::from_min_max(rect.left_top(), pos2(mb_right - 70.0, rect.bottom()));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(name_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&m.name).size(13.0).color(DIM))
                            .truncate()
                            .selectable(false),
                    );
                },
            );
            if let Some(end) = &m.end {
                let x_rect =
                    Rect::from_center_size(pos2(rect.right() - 13.0, cy), vec2(26.0, 26.0));
                let resp = ui
                    .interact(x_rect, ui.scope_id().with(("end", &m.name)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("End {}…", m.name));
                if over || resp.hovered() {
                    if resp.hovered() {
                        ui.painter()
                            .rect_filled(x_rect, 6.0, mix(SURFACE_HI, DANGER, 0.18));
                    }
                    let color = if resp.hovered() { DANGER } else { FAINT };
                    paint_x(ui.painter(), x_rect.center(), 4.5, color);
                }
                if resp.clicked() {
                    ask = Some(end.clone());
                }
            }
        }
        if let Some(target) = ask {
            super::overview::ask_end(app, target);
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
        // End for the whole row: not for "Other apps" or System, which mix many things
        let all = if matches!(t.key.as_str(), "other" | "system") {
            None
        } else {
            end_all(&t.members, &t.title)
        };
        if let Some(all) = all {
            ui.add_space(6.0);
            let label = if t.members.len() == 1 {
                "End process…".to_string()
            } else {
                format!("End all {}…", t.members.len())
            };
            let full = ui.available_width();
            let clicked = ui
                .allocate_ui(vec2(full, 0.0), |ui| wide_button(ui, &label, Tone::Danger))
                .inner;
            if clicked {
                super::overview::ask_end(app, all);
            }
        }
    });
}

/// A small cross drawn with lines (Inter has no "✕" glyph).
fn paint_x(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
    let s = Stroke::new(1.6, color);
    p.line_segment([c + vec2(-r, -r), c + vec2(r, r)], s);
    p.line_segment([c + vec2(-r, r), c + vec2(r, -r)], s);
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
        Tone::Danger => (
            if hover {
                mix(SURFACE, DANGER, 0.14)
            } else {
                SURFACE
            },
            DANGER,
            Stroke::new(1.0, mix(BORDER, DANGER, if hover { 0.7 } else { 0.35 })),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::status::UnitStatus;

    /// The AI agents group holding `ram_mb`, with one sleeping 3 MB unit per `asleep` and
    /// one working unit for the rest.
    fn shelves(ram_mb: f64, asleep: usize, working: usize) -> Vec<Tile> {
        let cfg = crate::config::Config::default();
        let g = cfg.workers[0].clone();
        let live = Snapshot {
            apps: vec![AppRow {
                name: g.processes[0].clone(),
                display: "Claude Code".into(),
                kind: Kind::Agent,
                cpu: 0.0,
                ram_mb,
                gpu: 0.0,
                procs: vec![],
            }],
            ..Default::default()
        };
        let units = (0..asleep + working)
            .map(|n| UnitStatus {
                label: format!("claude #{n}"),
                group: g.name.clone(),
                phase: Some(if n < asleep {
                    Phase::Resting
                } else {
                    Phase::Working
                }),
                ram_mb: if n < asleep { 3.0 } else { 400.0 },
                asleep: n < asleep,
                ..Default::default()
            })
            .collect();
        let st = Status {
            units,
            ..Default::default()
        };
        build_tiles(&live, Some(&st), &cfg)
    }

    #[test]
    fn sleeping_agents_stay_on_the_shelf_however_small() {
        // all asleep, 12 MB between them
        let t = shelves(12.0, 4, 0);
        assert_eq!(t.len(), 1);
        assert!(asleep(t[0].state));
        assert_eq!(t[0].title, "AI agents · 4 asleep");
        // one asleep beside a working one: a few MB of a big group
        let t = shelves(403.0, 1, 1);
        let rested: Vec<&Tile> = t.iter().filter(|t| asleep(t.state)).collect();
        assert_eq!(rested.len(), 1);
        assert_eq!(rested[0].units, ["claude #0"]);
        assert!(rested[0].ram_mb < 20.0);
    }
}
