// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! First run: "Tune this PC". Resting, game mode and the RAM-fitted level are already on;
//! this page offers, ticked, what changes Windows itself: the Recommended Debloat preset
//! (through the same Apply as the Debloat page: restore point, measured, undoable) and the
//! Safe clean. One press, and the PC is set up like the one Rustle was tuned on.

use super::theme::*;
use super::{App, Msg, Page, page_title};
use crate::config::Config;
use crate::debloat::{self, Item, Preset};
use crate::engine::command::{self, Command};
use crate::engine::disk::fmt_bytes;
use crate::sys::clean::{self, How, Target};
use eframe::egui::{self, Layout, RichText, Ui};
use std::sync::mpsc::{Receiver, channel};

pub struct WelcomeState {
    junk: Option<Vec<Target>>,
    junk_rx: Option<Receiver<Vec<Target>>>,
    debloat_on: bool,
    clean_on: bool,
    tabs_on: bool,
    done_rx: Option<Receiver<String>>,
    result: Option<String>,
}

impl Default for WelcomeState {
    fn default() -> Self {
        WelcomeState {
            junk: None,
            junk_rx: None,
            debloat_on: true,
            clean_on: true,
            // browsers may say "Managed by your organization": the user's call, not ticked
            tabs_on: false,
            done_rx: None,
            result: None,
        }
    }
}

/// What the Recommended preset would switch off on this PC, never what it needs.
fn picks(items: &[Item]) -> Vec<Item> {
    items
        .iter()
        .filter(|i| {
            !i.optimized && i.needed.is_none() && debloat::preset_picks(i, Preset::Recommended)
        })
        .cloned()
        .collect()
}

/// Safe junk only (never the Recycle Bin), and nothing the blocklist holds back.
fn safe_junk(targets: Vec<Target>) -> Vec<Target> {
    targets
        .into_iter()
        .filter(|t| t.pre_ticked() && t.blocked.is_none() && t.bytes > 0)
        .collect()
}

/// The line about what Rustle already set for this PC.
fn fitted(cfg: &Config, total_gb: f64) -> String {
    format!(
        "{total_gb:.0} GB of RAM: idle apps rest {:?} every day, and are trimmed when free RAM \
         drops under {:.0} GB. Game mode turns on by itself when a game starts.",
        cfg.everyday_level, cfg.free_ram_floor_gb
    )
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if app.items.is_none() && !app.scanning {
        app.scanning = true;
        app.spawn(&ctx, || Msg::Scan(debloat::scan()));
    }
    let st = &mut app.welcome;
    if st.junk.is_none() && st.junk_rx.is_none() {
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(safe_junk(clean::find()));
            c.request_repaint();
        });
        st.junk_rx = Some(rx);
    }
    if let Some(t) = st.junk_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.junk = Some(t);
        st.junk_rx = None;
    }
    let mut finished = false;
    if let Some(r) = st.done_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        st.result = Some(r);
        st.done_rx = None;
        finished = true;
    }
    if finished {
        // the Debloat page reads Windows again so it shows what changed
        app.backup = debloat::Backup::load();
        app.scanning = true;
        app.spawn(&ctx, || Msg::Scan(debloat::scan()));
    }
    let st = &mut app.welcome;
    let running = st.done_rx.is_some();
    let picks = app.items.as_deref().map(picks);
    let junk_bytes: Option<u64> = st.junk.as_ref().map(|j| j.iter().map(|t| t.bytes).sum());

    page_title(ui, "Tune this PC", Some(("first run", REST)));
    ui.add_space(6.0);
    ui.label(dim(
        "Rustle is already looking after this PC. One more step makes Windows itself lighter.",
    ));
    ui.add_space(16.0);

    card(ui, |ui| {
        ui.label(RichText::new("Already on").family(semibold()));
        ui.label(dim(fitted(&app.cfg, crate::sys::memory::info().total_gb)));
        ui.label(dim("Change any of it in Settings."));
    });
    ui.add_space(14.0);

    if let Some(r) = st.result.clone() {
        card(ui, |ui| {
            ui.label(
                RichText::new("Done")
                    .size(17.0)
                    .family(semibold())
                    .color(REST),
            );
            ui.add_space(4.0);
            ui.label(RichText::new(r).size(13.5));
            ui.add_space(4.0);
            ui.label(dim(
                "Debloat has an Undo for this, and Rustle checks network, sound and sign-in again after the next restart.",
            ));
            ui.add_space(12.0);
            if button(ui, "Open Overview", Tone::Primary, true).clicked() {
                app.page = Page::Overview;
            }
        });
        return;
    }

    // the buttons only decide; the decision is carried out below, once st is let go
    let (mut tabs_now, mut skip, mut welcomed) = (false, false, false);
    card(ui, |ui| {
        let (debloat_body, debloat_ready) = match &picks {
            None => ("Looking at Windows…".to_string(), false),
            Some(p) if p.is_empty() => (
                "Nothing left to switch off: Windows is already lean.".to_string(),
                false,
            ),
            Some(p) => (
                format!(
                    "{} switch{} from the Recommended preset: tracking, tips and ads, updaters that start with Windows. \
                     A restore point comes first, and the Debloat page can undo it.",
                    p.len(),
                    if p.len() == 1 { "" } else { "es" }
                ),
                true,
            ),
        };
        row(
            ui,
            "Switch off Windows ads, tracking and background updaters",
            &debloat_body,
            &mut st.debloat_on,
            debloat_ready && !running,
        );
        let (junk_body, junk_ready) = match junk_bytes {
            None => ("Measuring temporary files and caches…".to_string(), false),
            Some(0) => ("No junk worth cleaning right now.".to_string(), false),
            Some(b) => (
                format!(
                    "{}: temporary files and caches that Windows and apps make again by themselves. \
                     Every deletion is written to deletions.log.",
                    fmt_bytes(b)
                ),
                true,
            ),
        };
        row(
            ui,
            "Clean junk",
            &junk_body,
            &mut st.clean_on,
            junk_ready && !running,
        );
        row(
            ui,
            "Let unused browser tabs sleep",
            "Saves RAM in Chrome, Edge and Brave; a sleeping tab reloads when you click it. \
             The browser may show \"Managed by your organization\" while this is on.",
            &mut st.tabs_on,
            !running,
        );
        ui.add_space(10.0);
        let do_debloat = st.debloat_on && debloat_ready;
        let do_clean = st.clean_on && junk_ready;
        let any = do_debloat || do_clean || st.tabs_on;
        ui.horizontal(|ui| {
            if running {
                ui.spinner();
                ui.label(dim("Tuning… a restore point can take a minute."));
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                return;
            }
            if button(ui, "Tune this PC", Tone::Primary, any).clicked() {
                let off = if do_debloat {
                    picks.clone().unwrap_or_default()
                } else {
                    vec![]
                };
                let junk = if do_clean {
                    st.junk.clone().unwrap_or_default()
                } else {
                    vec![]
                };
                let (tx, rx) = channel();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(tune(&off, &junk));
                    c.request_repaint();
                });
                st.done_rx = Some(rx);
                tabs_now = st.tabs_on;
                welcomed = true;
            }
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "Not now", Tone::Quiet, true)
                    .on_hover_text("Debloat and Clean stay in the sidebar for later")
                    .clicked()
                {
                    skip = true;
                }
            });
        });
    });
    if tabs_now {
        app.cfg.tab_sleep = true;
        command::send(&Command::TabSleep(true));
    }
    if welcomed || skip {
        app.cfg.welcomed = true;
        app.save_cfg();
    }
    if skip {
        app.page = Page::Overview;
    }
}

/// The work behind the button, off the UI thread. Returns the line to show.
fn tune(off: &[Item], junk: &[Target]) -> String {
    let mut parts = Vec::new();
    if !off.is_empty() {
        parts.push(format!(
            "Windows: {}",
            super::debloat::apply_changes(off, &[], &[])
        ));
    }
    if !junk.is_empty() {
        let freed: u64 = junk
            .iter()
            .map(|t| clean::clean_with(t, How::Forever, &mut |_| {}).bytes)
            .sum();
        parts.push(format!("Cleaned {}.", fmt_bytes(freed)));
    }
    if parts.is_empty() {
        "Browser tabs will sleep when unused.".to_string()
    } else {
        parts.join(" ")
    }
}

/// A heading, a line under it and a switch on the right; greyed out when not `enabled`.
fn row(ui: &mut Ui, head: &str, body: &str, on: &mut bool, enabled: bool) {
    let text_width = (ui.available_width() - 64.0).max(200.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(text_width);
            ui.label(RichText::new(head).family(semibold()));
            ui.label(dim(body));
        });
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(enabled, |ui| toggle(ui, on));
        });
    });
    ui.add_space(8.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::clean::Tier;
    use crate::sys::clean::What;

    #[test]
    fn clean_junk_never_takes_the_recycle_bin() {
        let target = |id: &str, what| Target {
            id: id.into(),
            tier: Tier::Safe,
            group: "",
            title: id.into(),
            detail: String::new(),
            bytes: 1,
            files: 1,
            blocked: None,
            what,
        };
        let junk = safe_junk(vec![
            target("recycle", What::RecycleBin),
            target(
                "temp",
                What::Contents {
                    root: "x".into(),
                    days: 1,
                },
            ),
        ]);
        let ids: Vec<&str> = junk.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["temp"]);
    }

    #[test]
    fn fitted_line_names_the_level_and_floor() {
        let mut c = Config::default();
        c.fit_to_ram(15.7);
        let s = fitted(&c, 15.7);
        assert!(
            s.contains("16 GB") && s.contains("Deep") && s.contains("5 GB"),
            "{s}"
        );
    }
}
