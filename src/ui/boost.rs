// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The game mode card. It shows what the watcher is really doing as it switches game mode
//! on or off: each step from boost.json ticks off when it actually finishes, with its own
//! number ("6 paused", "+1.7 GB free"), and the card ends on the measured result. Only
//! painting: it costs nothing once it is gone. Windows' "Animation effects" off: no motion.

use super::theme::*;
use crate::engine::status::{BoostReport, StepState};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, RichText, Sense, Stroke, vec2};

/// How long the finished card stays, and the longest it waits on a switch that never ends.
const HOLD: f64 = 3.0;
const FADE: f64 = 0.35;
const GIVE_UP: f64 = 45.0;
const ROW: f32 = 40.0;

pub struct Boost {
    report: BoostReport,
    /// egui time the card appeared
    shown_at: f64,
    /// egui time each step was first seen done or skipped (drives its tick animation)
    settled_at: Vec<Option<f64>>,
    finished_at: Option<f64>,
    still: bool,
    dismissed: bool,
}

impl Boost {
    pub fn new(report: BoostReport, now: f64) -> Boost {
        let mut b = Boost {
            settled_at: vec![None; report.steps.len()],
            report: BoostReport::default(),
            shown_at: now,
            finished_at: None,
            still: !crate::sys::system::animations_enabled(),
            dismissed: false,
        };
        b.update(report, now);
        b
    }

    pub fn id(&self) -> u64 {
        self.report.id
    }

    /// A newer copy of the same report: note which steps just finished.
    pub fn update(&mut self, report: BoostReport, now: f64) {
        self.settled_at.resize(report.steps.len(), None);
        for (i, s) in report.steps.iter().enumerate() {
            if s.state != StepState::Pending && self.settled_at[i].is_none() {
                self.settled_at[i] = Some(now);
            }
        }
        if report.finished && self.finished_at.is_none() {
            self.finished_at = Some(now);
        }
        self.report = report;
    }

    /// Draw it. False once it is over and can be dropped.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.input(|i| i.time);
        let end = match self.finished_at {
            Some(f) => f + HOLD + FADE,
            None => self.shown_at + GIVE_UP,
        };
        if now >= end || self.dismissed {
            return false;
        }
        let age = (now - self.shown_at) as f32;
        let alpha = if self.still {
            1.0
        } else if now > end - FADE {
            ((end - now) / FADE).clamp(0.0, 1.0) as f32
        } else {
            (age / 0.15).clamp(0.0, 1.0)
        };
        let accent = if self.report.entering { GAME } else { REST };
        let rise = if self.still {
            0.0
        } else {
            (1.0 - ease_out((age / 0.3).clamp(0.0, 1.0))) * 10.0
        };
        let total = self.report.steps.len().max(1);
        let settled = self.settled_at.iter().filter(|s| s.is_some()).count();
        let progress = settled as f32 / total as f32;
        let ring_id = egui::Id::unique(("boost-ring", self.report.id));
        let ring = if self.still {
            progress
        } else {
            ctx.animate_value_with_time(ring_id, progress, 0.35)
        };
        let title = match (self.report.entering, self.report.game.is_empty()) {
            (true, true) => "Game mode".to_string(),
            (true, false) => format!("Game mode · {}", self.report.game),
            (false, _) => "Leaving game mode".to_string(),
        };
        let sub = match (self.report.entering, self.report.finished) {
            (true, false) => "Getting your PC ready…".to_string(),
            (true, true) => {
                let mut s = format!(
                    "{} item{} optimized",
                    self.report.items,
                    if self.report.items == 1 { "" } else { "s" }
                );
                if self.report.freed_gb >= 0.05 {
                    s = format!("Released memory: {:.1} GB · {s}", self.report.freed_gb);
                }
                s
            }
            (false, false) => "Putting things back…".to_string(),
            (false, true) => "Everything is back the way it was.".to_string(),
        };
        let mut clicked = false;
        egui::Area::new(egui::Id::unique("rustle-boost"))
            .anchor(Align2::CENTER_TOP, vec2(124.0, 70.0 + rise))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                let frame = egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, mix(BORDER_HI, accent, 0.35)))
                    .corner_radius(16)
                    .inner_margin(egui::Margin::symmetric(22, 18))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_black_alpha(110),
                    });
                let resp = frame
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                            ring_paint(ui.painter(), r.center(), 19.0, ring, accent);
                            draw_icon(
                                ui.painter(),
                                r.center(),
                                18.0,
                                if self.report.entering {
                                    Icon::Pad
                                } else {
                                    Icon::Moon
                                },
                                accent,
                            );
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&title)
                                        .size(16.0)
                                        .family(semibold())
                                        .color(TEXT),
                                );
                                let finished = self.report.finished;
                                ui.label(RichText::new(&sub).size(12.5).color(if finished {
                                    accent
                                } else {
                                    DIM
                                }));
                            });
                        });
                        ui.add_space(10.0);
                        for (i, step) in self.report.steps.iter().enumerate() {
                            let (row, _) = ui.allocate_exact_size(vec2(420.0, ROW), Sense::hover());
                            let p = ui.painter();
                            let c = Pos2::new(row.left() + 9.0, row.top() + 13.0);
                            let tick = match self.settled_at[i] {
                                _ if self.still => 1.0,
                                Some(t) => ease_out((((now - t) as f32) / 0.3).clamp(0.0, 1.0)),
                                None => 0.0,
                            };
                            let (label_c, detail_c) = match step.state {
                                StepState::Done => {
                                    check(p, c, 6.0, tick, accent);
                                    (TEXT, DIM)
                                }
                                StepState::Skipped => {
                                    p.line_segment(
                                        [c - vec2(4.0, 0.0), c + vec2(4.0, 0.0)],
                                        Stroke::new(1.6, FAINT.gamma_multiply(tick.max(0.4))),
                                    );
                                    (DIM, FAINT)
                                }
                                StepState::Pending => {
                                    spinner(p, c, 6.0, now, accent);
                                    (DIM, FAINT)
                                }
                            };
                            p.text(
                                Pos2::new(row.left() + 26.0, row.top() + 13.0),
                                Align2::LEFT_CENTER,
                                &step.label,
                                FontId::new(13.0, medium()),
                                label_c,
                            );
                            let detail = if step.state == StepState::Pending {
                                "working…"
                            } else {
                                step.detail.as_str()
                            };
                            p.text(
                                Pos2::new(row.left() + 26.0, row.top() + 30.0),
                                Align2::LEFT_CENTER,
                                detail,
                                FontId::new(11.5, egui::FontFamily::Proportional),
                                detail_c.gamma_multiply(if self.still {
                                    1.0
                                } else {
                                    tick.max(0.6)
                                }),
                            );
                        }
                    })
                    .response;
                if resp.interact(Sense::click()).clicked() {
                    clicked = true;
                }
            });
        if clicked {
            self.dismissed = true;
        }
        ctx.request_repaint();
        true
    }
}

pub(super) fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// A ring that fills clockwise from the top.
fn ring_paint(p: &egui::Painter, c: Pos2, r: f32, frac: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(3.0, mix(SURFACE_HI, color, 0.15)));
    if frac <= 0.0 {
        return;
    }
    arc(
        p,
        c,
        r,
        -std::f32::consts::FRAC_PI_2,
        frac * std::f32::consts::TAU,
        Stroke::new(3.0, color),
    );
}

fn arc(p: &egui::Painter, c: Pos2, r: f32, start: f32, sweep: f32, stroke: Stroke) {
    let n = ((48.0 * sweep / std::f32::consts::TAU).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + sweep * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, stroke));
}

/// A small arc going round while a step is still working.
pub(super) fn spinner(p: &egui::Painter, c: Pos2, r: f32, now: f64, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(1.5, mix(SURFACE_HI, color, 0.2)));
    let start = (now * 5.0) as f32;
    arc(p, c, r, start, 1.6, Stroke::new(1.6, color));
}

/// A tick that draws itself: short stroke first, then the long one.
pub(super) fn check(p: &egui::Painter, c: Pos2, s: f32, k: f32, color: Color32) {
    p.circle_filled(c, s + 1.5, mix(SURFACE, color, 0.18 * k));
    let a = c + vec2(-s * 0.55, 0.0);
    let b = c + vec2(-s * 0.15, s * 0.45);
    let d = c + vec2(s * 0.6, -s * 0.45);
    let first = (k / 0.4).clamp(0.0, 1.0);
    let second = ((k - 0.4) / 0.6).clamp(0.0, 1.0);
    let stroke = Stroke::new(1.8, color);
    p.line_segment([a, a + (b - a) * first], stroke);
    if second > 0.0 {
        p.line_segment([b, b + (d - b) * second], stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::status::BoostStep;

    fn report(states: &[StepState], finished: bool) -> BoostReport {
        BoostReport {
            id: 7,
            entering: true,
            game: "Roblox".into(),
            steps: states
                .iter()
                .map(|s| BoostStep {
                    label: "x".into(),
                    detail: String::new(),
                    state: *s,
                })
                .collect(),
            finished,
            freed_gb: 1.7,
            items: 9,
        }
    }

    #[test]
    fn steps_tick_when_the_watcher_says_so_not_before() {
        let mut b = Boost::new(
            report(&[StepState::Pending, StepState::Pending], false),
            0.0,
        );
        assert!(b.settled_at.iter().all(|s| s.is_none()));
        b.update(report(&[StepState::Done, StepState::Pending], false), 1.0);
        assert_eq!(b.settled_at, vec![Some(1.0), None]);
        b.update(report(&[StepState::Done, StepState::Skipped], true), 2.5);
        assert_eq!(
            b.settled_at,
            vec![Some(1.0), Some(2.5)],
            "first time seen is kept"
        );
        assert_eq!(b.finished_at, Some(2.5));
    }
}
