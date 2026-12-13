// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The farewell window: what someone sees after choosing Uninstall on Rustle in Windows'
//! "Installed apps". A quiet goodbye, a line of what Rustle did for them (measured history),
//! then every clean-up step ticks off as it really finishes, and Rustle deletes itself
//! once the window closes. Nothing stays behind.

use super::boost::{check, ease_out, spinner};
use super::theme::*;
use crate::engine::status::{SessionFile, StepState};
use crate::sys::{browsers, ffi, install, system};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui,
    pos2, vec2,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TITLE: &str = "Remove Rustle";
/// The finished window closes by itself after this long.
const CLOSE_AFTER: f64 = 6.0;

#[derive(Clone)]
struct Step {
    label: &'static str,
    detail: String,
    state: StepState,
}

#[derive(Default)]
struct Work {
    steps: Vec<Step>,
    finished: bool,
}

#[derive(PartialEq)]
enum Phase {
    Ask,
    Working,
    Done,
}

struct Farewell {
    phase: Phase,
    stats: Option<String>,
    tweaks: usize,
    undo_tweaks: bool,
    work: Arc<Mutex<Work>>,
    /// egui time each step was first seen settled (drives its tick)
    settled_at: Vec<Option<f64>>,
    /// egui time of the last phase change
    phase_at: f64,
    still: bool,
    title_styled: bool,
    closing: bool,
    /// the copper coin and the patina coin, loaded on first paint
    marks: Option<[egui::TextureHandle; 2]>,
}

pub fn run() {
    let icon = crate::art::render_icon(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([460.0, 640.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(egui::IconData {
                rgba: icon,
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    let _ = eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            super::theme::install(&cc.egui_ctx);
            Ok(Box::new(Farewell::new()))
        }),
    );
}

impl Farewell {
    fn new() -> Farewell {
        let history = crate::engine::history::History::load();
        Farewell {
            phase: Phase::Ask,
            stats: crate::engine::install::farewell_line(&history),
            tweaks: crate::debloat::Backup::load().changes.len(),
            undo_tweaks: false,
            work: Arc::new(Mutex::new(Work::default())),
            settled_at: Vec::new(),
            phase_at: 0.0,
            still: !system::animations_enabled(),
            title_styled: false,
            closing: false,
            marks: None,
        }
    }

    fn start(&mut self, ctx: &egui::Context, now: f64) {
        self.phase = Phase::Working;
        self.phase_at = now;
        let labels = steps_for(self.undo_tweaks);
        self.work.lock().unwrap().steps = labels
            .iter()
            .map(|l| Step {
                label: l,
                detail: String::new(),
                state: StepState::Pending,
            })
            .collect();
        self.settled_at = vec![None; labels.len()];
        let work = self.work.clone();
        let undo = self.undo_tweaks;
        let ctx = ctx.clone();
        if std::env::var_os("RUSTLE_FAREWELL_DEMO").is_some() {
            std::thread::spawn(move || demo(&work, undo, &ctx));
        } else {
            std::thread::spawn(move || clean_up(&work, undo, &ctx));
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        if !self.closing {
            self.closing = true;
            install::schedule_self_delete();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

const STEP_WAKE: &str = "Woke every resting app";
const STEP_TABS: &str = "Turned off tab sleep";
const STEP_TWEAKS: &str = "Undid the Windows tweaks";
const STEP_TASKS: &str = "Removed the startup tasks";
const STEP_DATA: &str = "Deleted Rustle's data";
const STEP_ENTRY: &str = "Left Installed apps and Start";
const STEP_EXE: &str = "Removing the app itself";

fn steps_for(undo_tweaks: bool) -> Vec<&'static str> {
    let mut v = vec![STEP_WAKE, STEP_TABS];
    if undo_tweaks {
        v.push(STEP_TWEAKS);
    }
    v.extend([STEP_TASKS, STEP_DATA, STEP_ENTRY, STEP_EXE]);
    v
}

/// Mark one step settled; the window picks it up on its next frame.
fn settle(work: &Mutex<Work>, ctx: &egui::Context, label: &str, state: StepState, detail: String) {
    let mut w = work.lock().unwrap();
    if let Some(s) = w.steps.iter_mut().find(|s| s.label == label) {
        s.state = state;
        s.detail = detail;
    }
    drop(w);
    ctx.request_repaint();
    // let each tick land on its own, so it reads as a sequence of real work
    std::thread::sleep(Duration::from_millis(260));
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    done()
}

fn main_window() -> isize {
    unsafe { ffi::FindWindowW(std::ptr::null(), ffi::wide(super::WINDOW_TITLE).as_ptr()) }
}

/// %APPDATA%\Rustle, worked out without `config::data_dir` (which would create it again).
fn data_folder(name: &str) -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(name)
}

fn clean_up(work: &Mutex<Work>, undo_tweaks: bool, ctx: &egui::Context) {
    use StepState::*;

    // 1. Close the main window and stop the watcher: stopping puts back everything it changed
    //    (sleeping agents thawed, memory caps lifted, priorities, services, power plan).
    let resting = SessionFile::load().map_or(0, |f| f.touched.len());
    let hwnd = main_window();
    if hwnd != 0 {
        unsafe { ffi::PostMessageW(hwnd, ffi::WM_CLOSE, 0, 0) };
        wait_until(Duration::from_secs(6), || main_window() == 0);
    }
    if crate::watcher::is_running() {
        crate::watcher::signal_stop();
        wait_until(Duration::from_secs(20), || !crate::watcher::is_running());
    }
    if SessionFile::load().is_some() {
        crate::engine::session::restore_orphaned();
    }
    let detail = match resting {
        0 => "Nothing was resting".to_string(),
        1 => "1 app, services and the power plan are back".to_string(),
        n => format!("{n} apps, services and the power plan are back"),
    };
    settle(work, ctx, STEP_WAKE, Done, detail);

    // 2. Browser tab sleep policies.
    if browsers::is_on() {
        browsers::disable();
        settle(
            work,
            ctx,
            STEP_TABS,
            Done,
            "Browsers decide for themselves again".into(),
        );
    } else {
        settle(work, ctx, STEP_TABS, Skipped, "It was already off".into());
    }

    // 3. Windows tweaks, only when asked: they were the user's own choice.
    if undo_tweaks {
        let mut backup = crate::debloat::Backup::load();
        let (ok, failed) = crate::debloat::undo_all(&mut backup);
        let detail = if failed == 0 {
            format!("{ok} put back")
        } else {
            format!("{ok} put back, {failed} could not be")
        };
        settle(work, ctx, STEP_TWEAKS, Done, detail);
    }

    // 4. Scheduled tasks (the no-UAC launcher and the sign-in watcher).
    let mut tasks = 0;
    tasks += system::remove_task() as usize;
    tasks += system::remove_autostart() as usize;
    tasks += system::remove_legacy_task() as usize;
    let detail = match tasks {
        0 => "There were none".to_string(),
        1 => "1 task removed".to_string(),
        n => format!("{n} tasks removed"),
    };
    settle(work, ctx, STEP_TASKS, Done, detail);

    // 5. Settings, history, scan cache, logs. Rustle's hooks leave Claude Code's settings
    // first, whether the switch is on or not: left behind, every hook would start a missing
    // exe. The user's own hooks stay.
    let _ = crate::sys::claude::sync(false);
    let mut bytes = 0;
    let mut left = Vec::new();
    for name in ["Rustle", "Lullaram"] {
        let dir = data_folder(name);
        if dir.is_dir() {
            bytes += install::folder_size(&dir);
            if std::fs::remove_dir_all(&dir).is_err() && dir.exists() {
                left.push(dir.display().to_string());
            }
        }
    }
    if left.is_empty() {
        settle(
            work,
            ctx,
            STEP_DATA,
            Done,
            format!("{} removed", fmt_bytes(bytes)),
        );
    } else {
        settle(
            work,
            ctx,
            STEP_DATA,
            Done,
            format!("Some files were in use: {}", left.join(", ")),
        );
    }

    // 6. The Installed apps entry and shortcuts.
    let removed = install::unregister();
    let detail = if removed == 0 {
        "Nothing was listed".to_string()
    } else {
        "Entry and shortcuts removed".to_string()
    };
    settle(work, ctx, STEP_ENTRY, Done, detail);

    // 7. The exe goes once this window closes.
    if install::running_from_install_dir() {
        settle(
            work,
            ctx,
            STEP_EXE,
            Done,
            "Deleted as this window closes".into(),
        );
    } else {
        settle(
            work,
            ctx,
            STEP_EXE,
            Skipped,
            format!("This copy was not installed: {}", install::running_exe()),
        );
    }
    work.lock().unwrap().finished = true;
    ctx.request_repaint();
}

/// Development only (RUSTLE_FAREWELL_DEMO=1): the same steps, nothing touched.
fn demo(work: &Mutex<Work>, undo_tweaks: bool, ctx: &egui::Context) {
    use StepState::*;
    let pause = || std::thread::sleep(Duration::from_millis(500));
    pause();
    settle(
        work,
        ctx,
        STEP_WAKE,
        Done,
        "6 apps, services and the power plan are back".into(),
    );
    pause();
    settle(work, ctx, STEP_TABS, Skipped, "It was already off".into());
    if undo_tweaks {
        pause();
        settle(work, ctx, STEP_TWEAKS, Done, "12 put back".into());
    }
    pause();
    settle(work, ctx, STEP_TASKS, Done, "2 tasks removed".into());
    pause();
    settle(work, ctx, STEP_DATA, Done, "41 MB removed".into());
    pause();
    settle(
        work,
        ctx,
        STEP_ENTRY,
        Done,
        "Entry and shortcuts removed".into(),
    );
    settle(
        work,
        ctx,
        STEP_EXE,
        Done,
        "Deleted as this window closes".into(),
    );
    work.lock().unwrap().finished = true;
    ctx.request_repaint();
}

fn fmt_bytes(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", (b / 1024).max(1))
    }
}

impl eframe::App for Farewell {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        if !self.title_styled {
            self.title_styled =
                system::style_title_bar(TITLE, (0x15, 0x13, 0x16), (0xF2, 0xEC, 0xE6));
        }
        // half-done clean-up must finish: the window cannot be closed while it works
        if self.phase == Phase::Working && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.phase == Phase::Done && ctx.input(|i| i.viewport().close_requested()) {
            self.close(&ctx);
        }

        let (steps, finished) = {
            let w = self.work.lock().unwrap();
            (w.steps.clone(), w.finished)
        };
        for (i, s) in steps.iter().enumerate() {
            if s.state != StepState::Pending && self.settled_at.get(i).is_some_and(|t| t.is_none())
            {
                self.settled_at[i] = Some(now);
            }
        }
        if finished && self.phase == Phase::Working {
            self.phase = Phase::Done;
            self.phase_at = now;
        }
        let progress = match self.phase {
            Phase::Ask => 0.0,
            Phase::Working => {
                self.settled_at.iter().filter(|s| s.is_some()).count() as f32
                    / self.settled_at.len().max(1) as f32
            }
            Phase::Done => 1.0,
        };
        let fade = if self.still {
            progress
        } else {
            ctx.animate_value_with_time(egui::Id::unique("farewell-fade"), progress, 0.6)
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(32, 28)),
            )
            .show(ui, |ui| {
                let enter = if self.still {
                    1.0
                } else {
                    ease_out(((now - self.phase_at) as f32 / 0.4).clamp(0.0, 1.0))
                };
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                    let marks = self.marks.get_or_insert_with(|| {
                        let load = |name: &str, px: Vec<u8>| {
                            ui.ctx().load_texture(
                                name,
                                egui::ColorImage::from_rgba_unmultiplied([96, 96], &px),
                                Default::default(),
                            )
                        };
                        [
                            load("mark-awake", crate::art::render_icon(96)),
                            load("mark-resting", crate::art::resting_96()),
                        ]
                    });
                    mark(ui.painter(), r, marks, fade, now, self.still);
                    ui.add_space(18.0);
                    let (title, sub) = match self.phase {
                        Phase::Ask => (
                            "Sorry to see you go.",
                            "Thanks for letting Rustle look after your PC.",
                        ),
                        Phase::Working => {
                            ("Tidying up…", "Putting everything back the way it was.")
                        }
                        Phase::Done => (
                            "Goodbye.",
                            "Rustle is gone. Your PC is just as it was before.",
                        ),
                    };
                    ui.label(
                        RichText::new(title)
                            .size(24.0)
                            .family(semibold())
                            .color(TEXT.gamma_multiply(enter)),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new(sub).size(14.0).color(DIM));
                });
                ui.add_space(20.0);
                match self.phase {
                    Phase::Ask => self.ask(ui, &ctx, now),
                    Phase::Working | Phase::Done => self.progress(ui, &steps, now),
                }
            });

        if self.phase == Phase::Done && now - self.phase_at > CLOSE_AFTER {
            self.close(&ctx);
        }
        if self.phase != Phase::Ask || !self.still {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

impl Farewell {
    fn ask(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) {
        if let Some(line) = &self.stats {
            note(ui, line, REST);
            ui.add_space(14.0);
        }
        ui.label(
            RichText::new(
                "Removing it wakes every resting app, puts services and the power plan back, \
                 then deletes Rustle's tasks, its data and the app itself. Nothing stays behind.",
            )
            .size(13.0)
            .color(FAINT),
        );
        if self.tweaks > 0 {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut self.undo_tweaks);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Also undo the Windows tweaks Rustle applied ({})",
                            self.tweaks
                        ))
                        .size(13.5)
                        .family(medium())
                        .color(TEXT),
                    );
                    ui.label(
                        RichText::new("Off by default: you chose those, so they stay.")
                            .size(12.0)
                            .color(FAINT),
                    );
                });
            });
        }
        // buttons sit at the bottom of the window
        let room = ui.available_height() - 40.0;
        if room > 0.0 {
            ui.add_space(room);
        }
        ui.horizontal(|ui| {
            if button(ui, "Keep Rustle", Tone::Quiet, true).clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "Remove Rustle", Tone::Danger, true).clicked() {
                    self.start(ctx, now);
                }
            });
        });
    }

    fn progress(&mut self, ui: &mut Ui, steps: &[Step], now: f64) {
        let row_h = 42.0;
        let width = ui.available_width();
        for (i, step) in steps.iter().enumerate() {
            let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
            let detail = if step.state == StepState::Pending {
                "working…".to_string()
            } else {
                step.detail.clone()
            };
            let detail_font = FontId::new(12.0, egui::FontFamily::Proportional);
            let p = ui.painter();
            let c = Pos2::new(row.left() + 9.0, row.top() + 13.0);
            let tick = match self.settled_at.get(i).copied().flatten() {
                _ if self.still => 1.0,
                Some(t) => ease_out((((now - t) as f32) / 0.3).clamp(0.0, 1.0)),
                None => 0.0,
            };
            let (label_c, detail_c) = match step.state {
                StepState::Done => {
                    check(p, c, 6.0, tick, REST);
                    (TEXT, DIM)
                }
                StepState::Skipped => {
                    p.line_segment(
                        [c - vec2(4.0, 0.0), c + vec2(4.0, 0.0)],
                        Stroke::new(1.6, FAINT),
                    );
                    (DIM, FAINT)
                }
                StepState::Pending => {
                    spinner(p, c, 6.0, now, REST);
                    (DIM, FAINT)
                }
            };
            p.text(
                Pos2::new(row.left() + 26.0, row.top() + 13.0),
                Align2::LEFT_CENTER,
                step.label,
                FontId::new(13.5, medium()),
                label_c,
            );
            let galley = elide(ui, &detail, detail_font, width - 30.0, detail_c);
            ui.painter().galley(
                Pos2::new(row.left() + 26.0, row.top() + 31.0 - galley.size().y / 2.0),
                galley,
                detail_c,
            );
        }
        if self.phase == Phase::Done {
            if let Some(line) = &self.stats {
                ui.add_space(10.0);
                note(ui, line, REST);
            }
            let room = ui.available_height() - 40.0;
            if room > 0.0 {
                ui.add_space(room);
            }
            let ctx = ui.ctx().clone();
            ui.horizontal(|ui| {
                let left = (CLOSE_AFTER - (now - self.phase_at)).ceil().max(0.0);
                ui.label(
                    RichText::new(format!("Closing in {left:.0} s"))
                        .size(12.5)
                        .color(FAINT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "Close", Tone::Quiet, true).clicked() {
                        self.close(&ctx);
                    }
                });
            });
        }
    }
}

/// A soft card holding one line.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(mix(SURFACE, color, 0.06))
        .stroke(Stroke::new(1.0, mix(BORDER, color, 0.25)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.5).color(TEXT));
        });
}

/// Rustle's mark. `fade` 0..1: the copper coin greens with patina, Rustle going to rest
/// for the last time.
fn mark(
    p: &egui::Painter,
    r: Rect,
    marks: &[egui::TextureHandle; 2],
    fade: f32,
    now: f64,
    still: bool,
) {
    // a slow breath of patina while waiting for an answer
    let breath = if still || fade > 0.0 {
        0.0
    } else {
        ((now * 1.2).sin() as f32 * 0.5 + 0.5) * 0.12
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let green = ease_out((fade + breath).clamp(0.0, 1.0));
    p.image(marks[0].id(), r, uv, Color32::WHITE);
    p.image(marks[1].id(), r, uv, Color32::WHITE.gamma_multiply(green));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweaks_step_only_when_asked() {
        assert!(!steps_for(false).contains(&STEP_TWEAKS));
        assert!(steps_for(true).contains(&STEP_TWEAKS));
        // waking apps always comes first, removing the exe always last
        for undo in [false, true] {
            let s = steps_for(undo);
            assert_eq!(s.first(), Some(&STEP_WAKE));
            assert_eq!(s.last(), Some(&STEP_EXE));
        }
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(fmt_bytes(500), "1 KB");
        assert_eq!(fmt_bytes(12 * 1_048_576), "12 MB");
        assert_eq!(fmt_bytes(3 * 1_073_741_824 / 2), "1.5 GB");
    }
}
