//! The window. Opened on demand; closing it frees its memory while gaming mode
//! keeps running in the tray.
mod debloat;
mod lists;
mod play;
mod settings;
pub mod theme;

use crate::config::Config;
use crate::debloat::{Backup, Item};
use crate::engine::status::Status;
use eframe::egui::{self, Margin, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, vec2};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::*;

pub const WINDOW_TITLE: &str = "Lullaram";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Play,
    Lists,
    Debloat,
    Settings,
}

/// Results from work done off the UI thread.
pub enum Msg {
    Busy(Vec<String>),
    Scan(Vec<Item>),
    Toast(String),
    /// A debloat change finished; optional message for the user.
    DebloatChanged(Option<String>),
    Restored,
}

pub struct App {
    page: Page,
    cfg: Config,
    status: Option<Status>,
    status_at: Instant,
    mem: crate::sys::memory::MemInfo,
    busy: Option<Vec<String>>,
    busy_at: Option<Instant>,
    starting: Option<Instant>,
    stopping: bool,
    confirm_max: bool,
    toast: Option<(String, Instant)>,
    logo: Option<TextureHandle>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    // lists page
    running_names: Vec<String>,
    new_entry: std::collections::HashMap<usize, String>,
    // debloat page
    items: Option<Vec<Item>>,
    scanning: bool,
    debloat_busy: bool,
    backup: Backup,
    filter_recommended: bool,
    // settings page
    task_installed: Option<bool>,
    close_at: Option<Instant>,
    title_styled: bool,
}

pub fn run() {
    let icon = crate::art::render_icon(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([1000.0, 680.0])
            .with_min_inner_size([840.0, 560.0])
            .with_icon(egui::IconData {
                rgba: icon,
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    let _ = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    );
}

impl App {
    fn new() -> App {
        let (tx, rx) = channel();
        App {
            // LULLARAM_PAGE=lists|debloat|settings opens on that page (handy for screenshots).
            page: match std::env::var("LULLARAM_PAGE").unwrap_or_default().as_str() {
                "lists" => Page::Lists,
                "debloat" => Page::Debloat,
                "settings" => Page::Settings,
                _ => Page::Play,
            },
            cfg: Config::load(),
            status: Status::load(),
            status_at: Instant::now(),
            mem: crate::sys::memory::info(),
            busy: None,
            busy_at: None,
            starting: None,
            stopping: false,
            confirm_max: false,
            toast: None,
            logo: None,
            tx,
            rx,
            running_names: Vec::new(),
            new_entry: Default::default(),
            items: None,
            scanning: false,
            debloat_busy: false,
            backup: Backup::load(),
            filter_recommended: false,
            task_installed: None,
            close_at: None,
            title_styled: false,
        }
    }

    pub fn gaming_on(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.is_live())
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// Run `job` on a thread; its message lands back here and wakes the UI.
    pub fn spawn(&self, ctx: &egui::Context, job: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    pub fn save_cfg(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.toast(format!("Could not save settings: {e}"));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Busy(b) => {
                    self.busy = Some(b);
                    self.busy_at = Some(Instant::now());
                }
                Msg::Scan(items) => {
                    self.items = Some(items);
                    self.scanning = false;
                }
                Msg::Toast(t) => self.toast(t),
                Msg::DebloatChanged(note) => {
                    if let Some(n) = note {
                        self.toast(n);
                    }
                    self.debloat_busy = false;
                    self.backup = Backup::load();
                    self.scanning = true;
                    self.spawn(ctx, || Msg::Scan(crate::debloat::scan()));
                }
                Msg::Restored => {
                    self.stopping = false;
                    self.status = Status::load();
                    self.toast("Gaming mode off. Everything is back the way it was.");
                }
            }
        }
        if self.status_at.elapsed() >= Duration::from_millis(1000) {
            self.status_at = Instant::now();
            self.status = Status::load();
            self.mem = crate::sys::memory::info();
            if self.gaming_on() && self.starting.take().is_some() {
                // Gaming mode is up: close the window so it gives its memory back too.
                self.close_at = Some(Instant::now() + Duration::from_millis(2500));
                self.toast("Gaming mode is on. Lullaram moves to the tray.");
            }
            if self.stopping && !self.gaming_on() && !crate::watcher::is_running() {
                self.stopping = false;
            }
        }
        // a quiet once-per-second refresh is enough; input repaints immediately
        ctx.request_repaint_after(Duration::from_millis(1000));
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let logo = self
                .logo
                .get_or_insert_with(|| {
                    let px = crate::art::render_icon(96);
                    ui.ctx().load_texture(
                        "logo",
                        egui::ColorImage::from_rgba_unmultiplied([96, 96], &px),
                        Default::default(),
                    )
                })
                .clone();
            ui.add(egui::Image::from_texture(&logo).fit_to_exact_size(vec2(38.0, 38.0)));
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(RichText::new("Lullaram").size(19.0).family(semibold()));
                ui.label(
                    RichText::new("A lullaby for your RAM")
                        .size(11.5)
                        .color(FAINT),
                );
            });
        });
        ui.add_space(26.0);
        for (page, label, hint) in [
            (Page::Play, "Gaming mode", "Start, watch, restore"),
            (Page::Lists, "Lists", "Games, workers, protected"),
            (Page::Debloat, "Debloat", "Startup, updaters, nags"),
            (Page::Settings, "Settings", "Thresholds and behaviour"),
        ] {
            if nav_item(ui, label, hint, self.page == page).clicked() && self.page != page {
                self.page = page;
            }
            ui.add_space(4.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(18.0);
            ui.label(
                RichText::new(format!("v{}  ·  made by Lamng", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(FAINT),
            );
            ui.add_space(6.0);
            if self.gaming_on() {
                pill(ui, "Gaming mode on", ACCENT);
            } else {
                pill(ui, "Gaming mode off", DIM);
            }
        });
    }
}

fn nav_item(ui: &mut Ui, label: &str, hint: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = resp.hovered();
        if selected || hover {
            let fill = if selected { SURFACE_HI } else { SURFACE };
            ui.painter()
                .rect(rect, 10.0, fill, Stroke::NONE, StrokeKind::Inside);
        }
        if selected {
            let bar = egui::Rect::from_min_size(rect.left_top() + vec2(0.0, 13.0), vec2(3.0, 24.0));
            ui.painter().rect_filled(bar, 2.0, ACCENT);
        }
        let x = rect.left() + 16.0;
        ui.painter().text(
            egui::pos2(x, rect.top() + 9.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::new(14.5, semibold()),
            if selected {
                TEXT
            } else {
                TEXT.gamma_multiply(0.85)
            },
        );
        ui.painter().text(
            egui::pos2(x, rect.top() + 28.0),
            egui::Align2::LEFT_TOP,
            hint,
            egui::FontId::new(11.5, egui::FontFamily::Proportional),
            FAINT,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.title_styled {
            self.title_styled =
                crate::sys::system::style_title_bar(WINDOW_TITLE, (11, 20, 44), (230, 236, 247));
        }
        self.poll(&ctx);

        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(232.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 30,
                right: 30,
                top: 26,
                bottom: 18,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Play => play::show(self, ui),
                        Page::Lists => lists::show(self, ui),
                        Page::Debloat => debloat::show(self, ui),
                        Page::Settings => settings::show(self, ui),
                    });
            });

        if self.close_at.is_some_and(|t| Instant::now() >= t) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.confirm_max {
            play::max_modal(self, &ctx);
        }
        self.show_toast(&ctx);
    }
}

impl App {
    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = &self.toast else {
            return;
        };
        if at.elapsed() > Duration::from_secs(5) {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("lullaram-toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(116.0, -24.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(SURFACE_HI)
                    .stroke(Stroke::new(1.0, ACCENT_DEEP))
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| ui.label(RichText::new(text.as_str()).color(TEXT)));
            });
    }
}
