// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
use super::App;
use super::theme::*;
use crate::engine::games::{self, GameHint};
use crate::sys::process;
use eframe::egui::{self, RichText, Ui};

/// Game suggestions from the watcher the user has not decided on yet.
pub fn pending_hints(app: &App) -> Vec<GameHint> {
    let mut hints = app
        .live_status()
        .map(|s| s.game_hints.clone())
        .unwrap_or_default();
    games::prune_hints(&mut hints, &app.cfg.games, &app.cfg.not_games);
    hints
}

fn remove_name(list: &mut Vec<String>, name: &str) {
    list.retain(|n| !n.eq_ignore_ascii_case(name));
}

/// Put an app in the Games list: game mode starts whenever it is in front.
pub fn add_game(app: &mut App, name: &str) {
    remove_name(&mut app.cfg.not_games, name);
    if !app.cfg.games.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        app.cfg.games.push(name.to_string());
    }
    app.save_cfg();
    app.toast(format!(
        "{} added to Games: game mode starts when you play it",
        super::monitor::display_name(name)
    ));
}

/// The user says it is not a game: never suggested again (App lists can take it back).
pub fn not_a_game(app: &mut App, name: &str) {
    remove_name(&mut app.cfg.games, name);
    if !app
        .cfg
        .not_games
        .iter()
        .any(|n| n.eq_ignore_ascii_case(name))
    {
        app.cfg.not_games.push(name.to_string());
    }
    app.save_cfg();
    app.toast(format!(
        "{} won't be suggested as a game again",
        super::monitor::display_name(name)
    ));
}

/// The plain (no wildcard) Games entry for this process, if there is one.
pub fn listed_entry(app: &App, name: &str) -> Option<String> {
    app.cfg
        .games
        .iter()
        .find(|g| !g.contains('*') && process::normalize_name(g) == name)
        .cloned()
}

pub fn remove_game(app: &mut App, entry: &str) {
    remove_name(&mut app.cfg.games, entry);
    app.save_cfg();
    app.toast(format!(
        "{} removed from Games",
        super::monitor::display_name(entry)
    ));
}

/// One suggestion: the name, why, and the two answers. Returns the answer, if any.
pub fn hint_row(ui: &mut Ui, hint: &GameHint) -> Option<bool> {
    let mut answer = None;
    ui.label(
        RichText::new(super::monitor::display_name(&hint.name))
            .size(13.5)
            .family(semibold())
            .color(TEXT),
    );
    ui.label(RichText::new(hint.reason.reason()).size(12.0).color(FAINT));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if button(ui, "Add to Games", Tone::Primary, true).clicked() {
            answer = Some(true);
        }
        if button(ui, "Not a game", Tone::Quiet, true).clicked() {
            answer = Some(false);
        }
    });
    answer
}

/// Names of running apps that own a window: the useful suggestions for every list.
fn running_app_names() -> Vec<String> {
    let windowed = process::pids_with_windows();
    let mut names: Vec<String> = process::snapshot()
        .into_iter()
        .filter(|p| windowed.contains(&p.pid))
        .filter_map(|p| process::image_path(p.pid))
        .filter_map(|path| {
            std::path::Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
        })
        .collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names
}

/// Editable list of process names. Returns true if it changed.
fn name_list(
    ui: &mut Ui,
    id: usize,
    list: &mut Vec<String>,
    entry: &mut String,
    running: &[String],
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        let mut remove = None;
        for (i, name) in list.iter().enumerate() {
            if chip(ui, name) {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            list.remove(i);
            changed = true;
        }
        if list.is_empty() {
            ui.label(dim("Empty"));
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(entry)
                .hint_text("process name, * wildcard ok")
                .desired_width(240.0),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (button(ui, "Add", Tone::Quiet, !entry.trim().is_empty()).clicked() || enter)
            && !entry.trim().is_empty()
        {
            let name = entry.trim().trim_end_matches(".exe").to_string();
            if !list.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                list.push(name);
                changed = true;
            }
            entry.clear();
        }
        egui::ComboBox::from_id_salt(("running", id))
            .selected_text("Pick a running app")
            .width(200.0)
            .show_ui(ui, |ui| {
                for name in running {
                    if ui.selectable_label(false, name).clicked()
                        && !list.iter().any(|n| n.eq_ignore_ascii_case(name))
                    {
                        list.push(name.clone());
                        changed = true;
                    }
                }
            });
    });
    changed
}

/// Games: the only apps that start game mode, what Rustle noticed, and what the user refused.
fn games_card(app: &mut App, ui: &mut Ui, running: &[String]) {
    let hints = pending_hints(app);
    let mut answer: Option<(String, bool)> = None;
    let mut changed = false;
    card(ui, |ui| {
        title(ui, "Games");
        ui.label(dim(
            "Game mode starts only when one of these is in front. They get High priority and are never trimmed or closed.",
        ));
        ui.add_space(8.0);
        changed |= name_list(
            ui,
            0,
            &mut app.cfg.games,
            app.new_entry.entry(0).or_default(),
            running,
        );
        if !hints.is_empty() {
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                RichText::new("Looks like a game")
                    .family(semibold())
                    .color(TEXT),
            );
            ui.label(dim("Seen in front, not in your list yet."));
            for h in &hints {
                ui.add_space(8.0);
                if let Some(yes) = hint_row(ui, h) {
                    answer = Some((h.name.clone(), yes));
                }
            }
        }
        if !app.cfg.not_games.is_empty() {
            ui.add_space(12.0);
            ui.label(dim(
                "Not games (never suggested). Remove one to be asked again.",
            ));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                let mut remove = None;
                for (i, name) in app.cfg.not_games.iter().enumerate() {
                    if chip(ui, name) {
                        remove = Some(i);
                    }
                }
                if let Some(i) = remove {
                    app.cfg.not_games.remove(i);
                    changed = true;
                }
            });
        }
    });
    match answer {
        Some((name, true)) => add_game(app, &name),
        Some((name, false)) => not_a_game(app, &name),
        None if changed => app.save_cfg(),
        None => {}
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.running_names.is_empty() {
        app.running_names = running_app_names();
    }

    let running = app.running_names.clone();
    let mut changed = false;
    games_card(app, ui, &running);
    ui.add_space(12.0);
    let sections: [(&str, &str, usize); 2] = [
        (
            "Never touch",
            "Left exactly as they are: not closed, not slowed, not trimmed.",
            1,
        ),
        (
            "Close when gaming starts",
            "Closed at start. The ones with a window reopen when you restore.",
            2,
        ),
    ];
    for (head, body, idx) in sections {
        card(ui, |ui| {
            title(ui, head);
            ui.label(dim(body));
            ui.add_space(8.0);
            let list = match idx {
                1 => &mut app.cfg.never_touch,
                _ => &mut app.cfg.close_apps,
            };
            changed |= name_list(
                ui,
                idx,
                list,
                app.new_entry.entry(idx).or_default(),
                &running,
            );
        });
        ui.add_space(12.0);
    }

    card(ui, |ui| {
        title(ui, "Workers");
        ui.label(dim(
            "Apps you work in. Each one keeps full speed while it is busy and only rests after staying quiet for its idle time.",
        ));
        ui.add_space(6.0);
        for gi in 0..app.cfg.workers.len() {
            ui.separator();
            ui.add_space(4.0);
            let g = &mut app.cfg.workers[gi];
            ui.horizontal(|ui| {
                changed |= toggle(ui, &mut g.enabled).changed();
                ui.label(RichText::new(&g.name).family(semibold()));
                ui.label(dim(if g.per_process {
                    "each window/session judged on its own"
                } else {
                    "judged as one app"
                }));
            });
            ui.add_enabled_ui(g.enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.label(dim("Rest after quiet for"));
                    let mut mins = g.idle_secs as f32 / 60.0;
                    if ui
                        .add(
                            egui::Slider::new(&mut mins, 1.0..=15.0)
                                .step_by(0.5)
                                .suffix(" min"),
                        )
                        .changed()
                    {
                        g.idle_secs = (mins * 60.0) as u64;
                        changed = true;
                    }
                });
                changed |= name_list(
                    ui,
                    10 + gi,
                    &mut g.processes,
                    app.new_entry.entry(10 + gi).or_default(),
                    &running,
                );
            });
            ui.add_space(4.0);
        }
    });
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if button(ui, "Refresh running apps", Tone::Quiet, true).clicked() {
            app.running_names = running_app_names();
        }
        if button(ui, "Reset lists to defaults", Tone::Quiet, true).clicked() {
            let d = crate::config::Config::default();
            app.cfg.games = d.games;
            app.cfg.never_touch = d.never_touch;
            app.cfg.close_apps = d.close_apps;
            app.cfg.workers = d.workers;
            changed = true;
        }
    });

    if changed {
        app.save_cfg();
    }
}
