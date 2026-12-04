use super::App;
use super::theme::*;
use crate::config::Config;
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

pub fn show(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new("Settings").size(28.0).family(semibold()));
    ui.label(dim(
        "Saved instantly. Gaming mode reads them when it starts.",
    ));
    ui.add_space(14.0);
    let mut changed = false;
    let c = &mut app.cfg;

    card(ui, |ui| {
        title(ui, "Memory");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Trim idle apps when free RAM drops below");
            changed |= ui
                .add(
                    egui::Slider::new(&mut c.free_ram_floor_gb, 1.0..=8.0)
                        .step_by(0.5)
                        .suffix(" GB"),
                )
                .changed();
        });
        ui.label(dim("Above this, idle apps only rest (instant to switch back to). Below it, the longest-idle app is trimmed first."));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Busy above");
            changed |= ui
                .add(
                    egui::Slider::new(&mut c.busy_cpu_ms_per_sec, 2.0..=60.0)
                        .logarithmic(true)
                        .suffix(" ms CPU/s"),
                )
                .changed();
        });
        ui.label(dim(
            "Averaged over 30 s. An idle Claude session sits around 0.5 to 8 ms/s; one that is thinking or writing stays at 20 to 30.",
        ));
    });
    ui.add_space(12.0);

    card(ui, |ui| {
        title(ui, "Gaming mode");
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
            "No sleep or screen-off while gaming mode is on.",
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
            "Trim background apps at start",
            "The instant boost: every process that is not a worker, game or protected gives back its RAM.",
            &mut c.trim_background_on_start,
        );
        ui.add_space(4.0);
        title(ui, "Services paused while gaming");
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
        let before = c.skip_uac;
        if row(
            ui,
            "Skip the UAC prompt",
            "Registers a scheduled task that starts Lullaram with admin rights. You approve once; later launches open straight away.",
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
