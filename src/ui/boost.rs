//! The moment game mode switches on (or off): a card that ticks off what Rustle is doing, one
//! step after another, around an amber ring that fills. About three seconds, then it fades.
//! Only painting: it costs nothing once it is gone, and Windows' "Animation effects" off shows
//! the finished card at once.

use super::theme::*;
use crate::config::Config;
use crate::engine::brain::Phase;
use crate::engine::status::Status;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, RichText, Sense, Stroke, vec2};
use std::time::Instant;

const FIRST: f32 = 0.25;
const EACH: f32 = 0.22;
const TICK: f32 = 0.25;
const HOLD: f32 = 1.3;
const FADE: f32 = 0.3;

pub struct Boost {
    started: Instant,
    entering: bool,
    title: String,
    steps: Vec<String>,
    still: bool,
}

/// Plain names for the services Rustle pauses.
fn service_name(s: &str) -> &str {
    match s.to_ascii_lowercase().as_str() {
        "wsearch" => "Search indexing",
        "sysmain" => "SysMain",
        "spooler" => "Print spooler",
        _ => s,
    }
}

/// What game mode does on this PC, as the steps the card shows.
pub fn enter_steps(cfg: &Config, st: &Status) -> Vec<String> {
    let mut v = vec!["Game gets first pick of CPU".to_string()];
    if cfg.sticky_keys_off {
        v.push("Sticky Keys shortcut off".into());
    }
    if cfg.switch_power_plan {
        v.push("All CPU cores awake (Rustle Game plan)".into());
    }
    if !cfg.services.is_empty() {
        let names: Vec<&str> = cfg.services.iter().map(|s| service_name(s)).collect();
        v.push(match names.len() {
            1 => format!("{} paused", names[0]),
            n => format!("{} and {} more paused", names[0], n - 1),
        });
    }
    let resting = st
        .units
        .iter()
        .filter(|u| u.phase != Some(Phase::Working))
        .count();
    v.push(if resting > 0 {
        format!(
            "{resting} background app{} resting",
            if resting == 1 { "" } else { "s" }
        )
    } else {
        "Background apps rest as they go quiet".into()
    });
    if cfg.block_sleep {
        v.push("PC stays awake while you play".into());
    }
    // measured, not promised: the Clean RAM pass the watcher ran as the game started
    if let Some(o) = &st.optimized
        && st.game_since > 0
        && o.at + 5 >= st.game_since
        && o.after_gb > o.before_gb + 0.05
    {
        v.push(format!(
            "Free RAM {:.1} → {:.1} GB",
            o.before_gb, o.after_gb
        ));
    }
    v
}

pub fn leave_steps(cfg: &Config) -> Vec<String> {
    let mut v = Vec::new();
    if cfg.switch_power_plan {
        v.push("Your power plan is back".into());
    }
    if !cfg.services.is_empty() {
        v.push("Paused services started again".into());
    }
    v.push("Idle apps keep resting until you use them".into());
    v
}

impl Boost {
    pub fn enter(game: &str, steps: Vec<String>) -> Boost {
        Boost {
            started: Instant::now(),
            entering: true,
            title: if game.is_empty() {
                "Game mode".into()
            } else {
                format!("Game mode · {game}")
            },
            steps,
            still: !crate::sys::system::animations_enabled(),
        }
    }

    pub fn leave(steps: Vec<String>) -> Boost {
        Boost {
            started: Instant::now(),
            entering: false,
            title: "Game mode off".into(),
            steps,
            still: !crate::sys::system::animations_enabled(),
        }
    }

    fn done_at(&self) -> f32 {
        FIRST + EACH * self.steps.len() as f32 + TICK
    }

    /// Draw it. False once it is over and can be dropped.
    pub fn show(&self, ctx: &egui::Context) -> bool {
        let t = if self.still {
            // no motion: the finished card, a little longer
            self.done_at() + self.started.elapsed().as_secs_f32().min(HOLD + 1.0) - 1.0
        } else {
            self.started.elapsed().as_secs_f32()
        };
        let end = self.done_at() + HOLD + FADE;
        if t >= end {
            return false;
        }
        let alpha = if t > end - FADE {
            ((end - t) / FADE).clamp(0.0, 1.0)
        } else {
            (t / 0.15).clamp(0.0, 1.0)
        };
        let accent = if self.entering { GAME } else { REST };
        let rise = (1.0 - ease_out((t / 0.3).clamp(0.0, 1.0))) * 10.0;
        let mut dismissed = false;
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
                        ui.set_width(380.0);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                            let progress = ((t - FIRST) / (self.done_at() - FIRST)).clamp(0.0, 1.0);
                            ring(ui.painter(), r.center(), 19.0, ease_out(progress), accent);
                            draw_icon(
                                ui.painter(),
                                r.center(),
                                18.0,
                                if self.entering { Icon::Pad } else { Icon::Moon },
                                accent,
                            );
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(&self.title)
                                        .size(16.0)
                                        .family(semibold())
                                        .color(TEXT),
                                );
                                let sub = match (self.entering, t >= self.done_at()) {
                                    (true, false) => "Getting your PC ready…",
                                    (true, true) => "Ready. Have a good game.",
                                    (false, false) => "Putting things back…",
                                    (false, true) => "Everything is back the way it was.",
                                };
                                ui.label(dim(sub).size(12.5));
                            });
                        });
                        ui.add_space(12.0);
                        for (i, step) in self.steps.iter().enumerate() {
                            let at = FIRST + EACH * i as f32;
                            let k = ((t - at) / 0.2).clamp(0.0, 1.0);
                            let tick = ((t - at - 0.08) / TICK).clamp(0.0, 1.0);
                            let (row, _) =
                                ui.allocate_exact_size(vec2(380.0, 26.0), Sense::hover());
                            let p = ui.painter();
                            let x = row.left() + (1.0 - ease_out(k)) * 8.0;
                            let c = Pos2::new(x + 9.0, row.center().y);
                            let faint = FAINT.gamma_multiply(k);
                            if tick > 0.0 {
                                check(p, c, 6.0, ease_out(tick), accent.gamma_multiply(k));
                            } else {
                                p.circle_stroke(c, 6.0, Stroke::new(1.5, faint));
                            }
                            p.text(
                                Pos2::new(x + 26.0, row.center().y),
                                Align2::LEFT_CENTER,
                                step,
                                FontId::new(13.0, medium()),
                                if tick >= 1.0 { TEXT } else { DIM }.gamma_multiply(k),
                            );
                        }
                    })
                    .response;
                if resp.interact(Sense::click()).clicked() {
                    dismissed = true;
                }
            });
        if !self.still || t < end {
            ctx.request_repaint();
        }
        !dismissed
    }
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// A ring that fills clockwise from the top.
fn ring(p: &egui::Painter, c: Pos2, r: f32, frac: f32, color: Color32) {
    p.circle_stroke(c, r, Stroke::new(3.0, mix(SURFACE_HI, color, 0.15)));
    if frac <= 0.0 {
        return;
    }
    let n = (64.0 * frac).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a =
                -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(3.0, color)));
}

/// A tick that draws itself: short stroke first, then the long one.
fn check(p: &egui::Painter, c: Pos2, s: f32, k: f32, color: Color32) {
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

    #[test]
    fn steps_follow_the_settings() {
        let mut cfg = Config::default();
        let st = Status::default();
        cfg.switch_power_plan = false;
        cfg.services.clear();
        cfg.block_sleep = false;
        cfg.sticky_keys_off = false;
        let v = enter_steps(&cfg, &st);
        assert_eq!(v.len(), 2, "{v:?}");
        let cfg = Config::default();
        let v = enter_steps(&cfg, &st);
        assert!(v.iter().any(|s| s.contains("Search indexing")), "{v:?}");
    }
}
