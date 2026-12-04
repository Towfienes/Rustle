use super::App;
use super::theme::*;
use crate::sys::process;
use eframe::egui::{self, RichText, Ui};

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

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.running_names.is_empty() {
        app.running_names = running_app_names();
    }
    ui.label(RichText::new("Lists").size(28.0).family(semibold()));
    ui.label(dim("Who gets what during gaming mode. Changes save instantly and apply the next time gaming mode starts."));
    ui.add_space(14.0);

    let running = app.running_names.clone();
    let mut changed = false;
    let sections: [(&str, &str, usize); 4] = [
        ("Games", "High priority, never trimmed, never closed.", 0),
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
        (
            "MAX boost closes",
            "Only closed when you pick MAX boost from the ··· menu.",
            3,
        ),
    ];
    for (head, body, idx) in sections {
        card(ui, |ui| {
            title(ui, head);
            ui.label(dim(body));
            ui.add_space(8.0);
            let list = match idx {
                0 => &mut app.cfg.games,
                1 => &mut app.cfg.never_touch,
                2 => &mut app.cfg.close_apps,
                _ => &mut app.cfg.max_close,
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
            app.cfg.max_close = d.max_close;
            app.cfg.workers = d.workers;
            changed = true;
        }
    });

    if changed {
        app.save_cfg();
    }
}
