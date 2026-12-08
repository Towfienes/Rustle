// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
use super::theme::*;
use super::{App, Page};
use crate::config::Config;
use crate::engine::brain::RestLevel;
use crate::engine::command::{self, Command};
use crate::sys::system;
use eframe::egui::{self, Align, Layout, RichText, Ui};

fn row(ui: &mut Ui, head: &str, body: &str, on: &mut bool) -> bool {
    let mut changed = false;
    // leave room for the switch so long descriptions wrap instead of pushing it out
    let text_width = (ui.available_width() - 64.0).max(200.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(text_width);
            ui.label(RichText::new(head).family(semibold()));
            ui.label(dim(body));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = toggle(ui, on).changed();
        });
    });
    ui.add_space(6.0);
    changed
}

fn floor_max() -> f64 {
    let total = crate::sys::memory::info().total_gb;
    ((total - 2.0).floor()).clamp(8.0, 64.0)
}

fn level_picker(ui: &mut Ui, level: &mut RestLevel) -> bool {
    let all = [RestLevel::Light, RestLevel::Balanced, RestLevel::Deep];
    let idx = all.iter().position(|l| l == level).unwrap_or(1);
    match segmented(ui, &["Light", "Balanced", "Deep"], idx) {
        Some(i) => {
            *level = all[i];
            true
        }
        None => false,
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        super::page_title(ui, "Settings", None);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let idx = usize::from(app.page == Page::Lists);
            if let Some(i) = segmented(ui, &["General", "App lists"], idx) {
                app.page = if i == 1 { Page::Lists } else { Page::Settings };
            }
        });
    });
    ui.label(dim(
        "Saved instantly. The watcher picks changes up right away.",
    ));
    ui.add_space(14.0);
    if app.page == Page::Lists {
        super::lists::show(app, ui);
        return;
    }
    let mut changed = false;
    let c = &mut app.cfg;

    card(ui, |ui| {
        title(ui, "Resting");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Everyday");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                changed |= level_picker(ui, &mut c.everyday_level);
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("While gaming");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                changed |= level_picker(ui, &mut c.game_level);
            });
        });
        ui.add_space(6.0);
        ui.label(dim(
            "Light lowers an idle app's priority and keeps its memory, so switching back is instant. \
             Balanced also trims apps that stay idle a while; they take about a second to wake. \
             Deep trims as soon as an app rests and clears Windows' standby cache.",
        ));
        ui.add_space(10.0);
        let mut mins = (c.trim_after_secs / 60) as u32;
        ui.horizontal(|ui| {
            ui.label("Balanced trims an app after it has been idle for");
            if ui
                .add(egui::Slider::new(&mut mins, 2..=60).suffix(" min"))
                .changed()
            {
                c.trim_after_secs = mins as u64 * 60;
                changed = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Trim every idle app when free RAM drops below");
            changed |= ui
                .add(
                    // up to all but 2 GB of this PC's RAM (12 GB on a 16 GB laptop and up)
                    egui::Slider::new(&mut c.free_ram_floor_gb, 1.0..=floor_max())
                        .step_by(0.5)
                        .suffix(" GB"),
                )
                .changed();
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("An app counts as busy above");
            changed |= ui
                .add(
                    egui::Slider::new(&mut c.busy_cpu_ms_per_sec, 2.0..=60.0)
                        .logarithmic(true)
                        .suffix(" ms CPU/s"),
                )
                .changed();
        });
        ui.label(dim(
            "Averaged over 30 s. An idle Claude session sits around 0.5 to 8 ms/s; one that is thinking stays at 20 to 30.",
        ));
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "Game mode");
        ui.add_space(6.0);
        changed |= row(
            ui,
            "Turn on by itself",
            "When an app from your Games list (Settings › App lists) comes to the front. Apps that only look like games are suggested, never switched on.",
            &mut c.game_mode_auto,
        );
        let mut grace = (c.game_gone_prompt_secs / 60).max(1) as u32;
        ui.horizontal(|ui| {
            ui.label("Turn off after the game has been closed for");
            if ui
                .add(egui::Slider::new(&mut grace, 1..=15).suffix(" min"))
                .changed()
            {
                c.game_gone_prompt_secs = grace as u64 * 60;
                changed = true;
            }
        });
        ui.label(dim(
            "The wait means a crash and quick relaunch does not flip modes back and forth.",
        ));
        ui.add_space(8.0);
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "Deleting on the Disk map");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(dim("Delete does:"));
            use crate::config::DiskDelete;
            let all = [DiskDelete::Ask, DiskDelete::RecycleBin, DiskDelete::Forever];
            let idx = all.iter().position(|m| *m == c.disk_delete).unwrap_or(0);
            if let Some(i) = segmented(
                ui,
                &["Ask each time", "Recycle Bin", "Delete for good"],
                idx,
            ) {
                c.disk_delete = all[i];
                changed = true;
            }
        });
        ui.label(dim(
            "Windows, your programs, apps' data and other accounts can never be deleted from the map.",
        ));
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "Browser tabs");
        ui.add_space(6.0);
        let mut on = c.tab_sleep;
        if row(
            ui,
            "Let unused tabs sleep",
            "Turns on Chrome's Memory Saver, Edge's sleeping tabs and Brave's. A sleeping tab reloads when you click it. \
             Your browser may show \"Managed by your organization\" while this is on; turning it off removes that.",
            &mut on,
        ) {
            c.tab_sleep = on;
            command::send(&Command::TabSleep(on));
        }
        let live = app.status.as_ref().is_some_and(|s| s.tab_sleep);
        ui.label(dim(if live {
            "On. Check chrome://policy to see it applied."
        } else {
            "Off."
        }));
        ui.add_space(8.0);
        ui.label(RichText::new("Never put these sites to sleep").family(semibold()));
        ui.label(dim(
            "Calls and music keep playing. Comma-separated; used the next time tab sleep is turned on.",
        ));
        // keep the typed text between frames, or a trailing comma would vanish while typing
        let id = egui::Id::unique("never_sleep_sites");
        let mut text = ui
            .data_mut(|d| d.get_temp::<String>(id))
            .unwrap_or_else(|| c.never_sleep_sites.join(", "));
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(ui.available_width())
                .margin(egui::vec2(10.0, 7.0)),
        );
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
        if resp.changed() {
            c.never_sleep_sites = text
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            changed = true;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(dim("Rather switch it in the browser?"));
            if button(ui, "Chrome settings", Tone::Quiet, true).clicked() {
                crate::sys::browsers::open_settings("Chrome");
            }
            if button(ui, "Edge settings", Tone::Quiet, true).clicked() {
                crate::sys::browsers::open_settings("Edge");
            }
        });
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "While gaming");
        ui.add_space(6.0);
        changed |= row(
            ui,
            "High performance power plan",
            "Switched back to your plan on restore.",
            &mut c.switch_power_plan,
        );
        changed |= row(
            ui,
            "Keep the PC awake",
            "No sleep or screen-off while game mode is on.",
            &mut c.block_sleep,
        );
        changed |= row(
            ui,
            "Close language servers in idle agents",
            "tsserver and friends can hold 300+ MB each. They restart by themselves the next time the agent needs them.",
            &mut c.close_idle_language_servers,
        );
        changed |= row(
            ui,
            "Let Claude Code tell Rustle when it waits",
            "Adds Rustle's hooks to ~/.claude/settings.json (backed up first; your own hooks stay). An agent is then frozen only when it waits for you with no background task or scheduled /loop pending. Off: Rustle decides by CPU.",
            &mut c.claude_hooks,
        );
        changed |= row(
            ui,
            "Unload local AI models",
            "Ollama keeps a model in graphics memory for 5 minutes after you use it. A game started then gets it back; the model loads again on your next question.",
            &mut c.unload_local_ai,
        );
        changed |= row(
            ui,
            "Trim background apps at start",
            "The instant boost: every process that is not a worker, game or protected gives back its RAM.",
            &mut c.trim_background_on_start,
        );
        ui.add_space(4.0);
        title(ui, "Services paused while gaming");
        ui.label(dim("Started again when game mode ends."));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let mut remove = None;
            for (i, s) in c.services.iter().enumerate() {
                if chip(ui, s) {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                c.services.remove(i);
                changed = true;
            }
        });
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "Startup");
        ui.add_space(6.0);
        let before_auto = c.start_with_windows;
        if row(
            ui,
            "Start with Windows",
            "Rustle watches quietly in the tray from the moment you sign in. About 2 MB of memory.",
            &mut c.start_with_windows,
        ) {
            changed = true;
            let ok = if c.start_with_windows {
                system::install_autostart()
            } else {
                system::remove_autostart()
            };
            if !ok {
                c.start_with_windows = before_auto;
            }
        }
        changed |= row(
            ui,
            "Check for updates",
            "Once a day Rustle asks GitHub whether a newer version is out. Nothing about your PC is sent; updating is always your click.",
            &mut c.check_updates,
        );
        let before = c.skip_uac;
        if row(
            ui,
            "Skip the UAC prompt",
            "Registers a scheduled task that starts Rustle with admin rights. You approve once; later launches open straight away.",
            &mut c.skip_uac,
        ) {
            changed = true;
            let ok = if c.skip_uac {
                system::install_task()
            } else {
                system::remove_task()
            };
            if !ok {
                c.skip_uac = before;
            }
            app.task_installed = None;
        }
        let installed = *app
            .task_installed
            .get_or_insert_with(system::task_matches_exe);
        ui.label(dim(if installed {
            "Task is installed."
        } else {
            "Task is not installed."
        }));
    });
    ui.add_space(12.0);

    // who made it and under which license: the credit the MIT notice keeps with every copy
    card(ui, |ui| {
        use crate::engine::install::{LICENSE_URL, REPO_URL};
        title(ui, "About");
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Rustle {} · Made by Lamng",
                env!("CARGO_PKG_VERSION")
            ))
            .family(semibold()),
        );
        ui.label(dim(
            "Copyright (C) 2026 Lamng Ngo. Free and open source under the MIT License: anyone may \
             use, change and share it, keeping this notice. It comes with no warranty.",
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if button(ui, "Source code", Tone::Quiet, true).clicked() {
                system::shell_open("open", REPO_URL, "");
            }
            if button(ui, "License", Tone::Quiet, true).clicked() {
                system::shell_open("open", LICENSE_URL, "");
            }
        });
    });
    ui.add_space(12.0);

    ui.horizontal(|ui| {
        if button(ui, "Open data folder", Tone::Quiet, true).clicked() {
            let _ = std::process::Command::new("explorer.exe")
                .arg(crate::config::data_dir())
                .spawn();
        }
        if button(ui, "Reset everything to defaults", Tone::Quiet, true).clicked() {
            app.cfg = Config::default();
            changed = true;
        }
    });

    if changed {
        app.save_cfg();
    }
}
