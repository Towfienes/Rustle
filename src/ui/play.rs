use super::theme::*;
use super::{App, Msg};
use crate::engine::brain::Phase;
use crate::engine::session;
use crate::engine::status::{SessionFile, unix_now};
use crate::sys::system;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::time::{Duration, Instant};

fn fmt_dur(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60),
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let on = app.gaming_on();

    // Re-check who is busy every 10 s while gaming mode is off.
    if !on
        && app.starting.is_none()
        && app
            .busy_at
            .is_none_or(|t| t.elapsed() > Duration::from_secs(10))
    {
        app.busy_at = Some(Instant::now());
        let cfg = app.cfg.clone();
        app.spawn(&ctx, move || Msg::Busy(session::busy_units_now(&cfg)));
    }

    // ---- hero
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                eyebrow(ui, if on { "Running" } else { "Ready" });
                ui.add_space(2.0);
                ui.label(RichText::new("Gaming mode").size(28.0).family(semibold()));
                ui.add_space(2.0);
                let sub = if on {
                    let since = app
                        .status
                        .as_ref()
                        .map(|s| unix_now().saturating_sub(s.started_at))
                        .unwrap_or(0);
                    format!(
                        "On for {}. Busy apps keep working; idle ones rest until you need them.",
                        fmt_dur(since)
                    )
                } else if app.starting.is_some() {
                    "Starting: closing background apps and clearing the cache...".to_string()
                } else {
                    "One click frees RAM for your game without killing the work you have open."
                        .to_string()
                };
                ui.label(dim(sub));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if on {
                    let label = if app.stopping {
                        "Restoring..."
                    } else {
                        "End gaming mode"
                    };
                    if button(ui, label, Tone::Quiet, !app.stopping).clicked() {
                        stop(app, &ctx);
                    }
                } else {
                    let busy = app.starting.is_some();
                    if button(
                        ui,
                        if busy {
                            "Starting..."
                        } else {
                            "Start gaming mode"
                        },
                        Tone::Primary,
                        !busy,
                    )
                    .clicked()
                    {
                        start(app);
                    }
                }
                ui.add_space(4.0);
                let more = ui.menu_button(RichText::new("···").size(16.0).color(DIM), |ui| {
                    ui.set_min_width(220.0);
                    if ui.button("MAX boost (closes agents)...").clicked() {
                        app.confirm_max = true;
                        ui.close();
                    }
                    let orphan = !on && SessionFile::load().is_some();
                    if ui
                        .add_enabled(orphan, egui::Button::new("Restore leftover session"))
                        .clicked()
                    {
                        app.spawn(&ctx, || {
                            session::restore_orphaned();
                            Msg::Restored
                        });
                        ui.close();
                    }
                });
                more.response.on_hover_text("More");
            });
        });
    });
    ui.add_space(14.0);

    // ---- memory
    let (mem, freed) = match (&app.status, on) {
        (Some(s), true) => (s.mem, s.freed_at_start_gb),
        _ => (app.mem, 0.0),
    };
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                eyebrow(ui, "Free memory");
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:.1} GB", mem.free_gb))
                            .size(30.0)
                            .family(semibold()),
                    );
                    ui.label(dim(format!("of {:.1} GB", mem.total_gb)));
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if on && freed > 0.05 {
                    pill(ui, &format!("+{freed:.1} GB freed at start"), ACCENT);
                }
            });
        });
        ui.add_space(8.0);
        let used = 1.0 - (mem.free_gb / mem.total_gb.max(1.0)) as f32;
        let floor = (app.cfg.free_ram_floor_gb / mem.total_gb.max(1.0)) as f32;
        ram_bar(ui, used, floor);
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "Idle apps are only trimmed when free memory drops below {:.1} GB (the marker).",
                app.cfg.free_ram_floor_gb
            ))
            .size(12.0)
            .color(FAINT),
        );
    });
    ui.add_space(14.0);

    if on {
        running_view(app, ui);
    } else {
        ready_view(app, ui);
    }
}

fn ready_view(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| {
        title(ui, "Working right now");
        ui.add_space(4.0);
        match &app.busy {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(dim("Checking which apps are busy..."));
                });
            }
            Some(b) if b.is_empty() => {
                ui.label(dim(
                    "Nothing is busy. Everything can rest as soon as you start.",
                ));
            }
            Some(b) => {
                ui.label(dim(
                    "These are doing work. Gaming mode leaves them alone and only rests them once they have been quiet for a few minutes.",
                ));
                ui.add_space(6.0);
                for label in b {
                    ui.horizontal(|ui| {
                        dot(ui, WARN);
                        ui.label(label);
                    });
                }
            }
        }
    });
    ui.add_space(14.0);
    card(ui, |ui| {
        title(ui, "What happens when you start");
        ui.add_space(6.0);
        for (head, body) in [
            (
                "Background apps close",
                "Zalo, OneDrive, updaters and the rest of your close list. Windowed ones reopen on restore.",
            ),
            (
                "Services pause",
                "Search indexing, SysMain and printing, started again on restore.",
            ),
            (
                "Games go first",
                "High priority for games on your list, High performance power plan, no sleep.",
            ),
            (
                "Idle work rests",
                "Quiet agents, Orca, browsers and editors drop to low priority and efficiency mode. Busy ones are untouched.",
            ),
        ] {
            ui.horizontal_top(|ui| {
                dot(ui, ACCENT);
                ui.vertical(|ui| {
                    ui.label(RichText::new(head).family(semibold()));
                    ui.label(dim(body));
                });
            });
            ui.add_space(4.0);
        }
    });
}

fn running_view(app: &mut App, ui: &mut Ui) {
    let Some(st) = app.status.clone() else { return };
    if !st.games.is_empty() {
        card(ui, |ui| {
            title(ui, "Games");
            ui.add_space(4.0);
            for g in &st.games {
                ui.horizontal(|ui| {
                    dot(ui, ACCENT);
                    ui.label(RichText::new(&g.name).family(semibold()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pill(ui, "High priority", ACCENT);
                        ui.label(dim(format!("{:.0} MB", g.ram_mb)));
                    });
                });
            }
        });
        ui.add_space(14.0);
    }

    card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Workers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let working = st
                    .units
                    .iter()
                    .filter(|u| u.phase == Some(Phase::Working))
                    .count();
                ui.label(dim(format!(
                    "{working} working · {} resting",
                    st.units.len() - working
                )));
            });
        });
        ui.add_space(6.0);
        if st.units.is_empty() {
            ui.label(dim("No worker apps are open."));
        }
        let mut group = "";
        for u in &st.units {
            if u.group != group {
                group = &u.group;
                ui.add_space(6.0);
                eyebrow(ui, group);
            }
            ui.horizontal(|ui| {
                let (color, label) = match u.phase {
                    Some(Phase::Working) | None => (ACCENT, "Working"),
                    Some(Phase::Resting) => (REST, "Resting"),
                    Some(Phase::Trimmed) => (FAINT, "Trimmed"),
                };
                dot(ui, color);
                ui.label(&u.label);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_sized(
                        [86.0, 22.0],
                        egui::Label::new(dim(format!("{:.0} MB", u.ram_mb))),
                    );
                    pill(ui, label, color);
                    if u.phase == Some(Phase::Working) && u.quiet_secs >= 10 {
                        ui.label(
                            RichText::new(format!("quiet {}", fmt_dur(u.quiet_secs)))
                                .size(12.0)
                                .color(FAINT),
                        );
                    }
                });
            });
        }
    });
    ui.add_space(14.0);

    card(ui, |ui| {
        title(ui, "Activity");
        ui.add_space(4.0);
        for line in st.log.iter().rev().take(14) {
            ui.label(RichText::new(line).monospace().color(DIM));
        }
    });
}

fn start(app: &mut App) {
    app.starting = Some(Instant::now());
    app.busy_at = None;
    if std::process::Command::new(system::exe_path())
        .arg("--watch")
        .spawn()
        .is_err()
    {
        app.starting = None;
        app.toast("Could not start the watcher.");
    }
}

fn stop(app: &mut App, ctx: &egui::Context) {
    app.stopping = true;
    if !crate::watcher::signal_stop() {
        app.spawn(ctx, || {
            session::restore_orphaned();
            Msg::Restored
        });
    }
}

pub fn max_modal(app: &mut App, ctx: &egui::Context) {
    let modal = egui::Modal::new(egui::Id::unique("lullaram-max")).show(ctx, |ui| {
        ui.set_width(400.0);
        ui.label(RichText::new("MAX boost").size(20.0).family(semibold()));
        ui.add_space(6.0);
        ui.label(dim(
            "Closes every app on your MAX list, including Claude, Codex, Orca and their helpers. \
             Agents that are mid-task lose that work. Use it only when a game needs every last megabyte.",
        ));
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if button(ui, "Close them all", Tone::Danger, true).clicked() {
                let cfg = app.cfg.clone();
                app.spawn(ctx, move || Msg::Toast(session::max_boost(&cfg)));
                app.confirm_max = false;
            }
            if button(ui, "Cancel", Tone::Quiet, true).clicked() {
                app.confirm_max = false;
            }
        });
    });
    if modal.should_close() {
        app.confirm_max = false;
    }
}
