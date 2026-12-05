//! The window. Opened on demand; closing it frees its memory while the watcher keeps
//! running in the tray.
mod boost;
mod clean;
mod debloat;
mod disk;
mod lists;
mod memory;
pub mod monitor;
mod overview;
mod settings;
mod startup;
pub mod theme;

use crate::config::Config;
use crate::debloat::{Backup, Item};
use crate::engine::brain::RestLevel;
use crate::engine::command::{self, Command};
use crate::engine::games::Mode;
use crate::engine::history::History;
use crate::engine::status::Status;
use eframe::egui::{
    self, Align2, FontId, Margin, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    pos2, vec2,
};
use monitor::Snapshot;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::*;

pub const WINDOW_TITLE: &str = "Rustle";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Memory,
    Disk,
    Clean,
    Startup,
    Debloat,
    Settings,
    Lists,
}

/// Results from work done off the UI thread.
pub enum Msg {
    Live(Box<Snapshot>),
    Scan(Vec<Item>),
    /// A debloat change finished; optional message for the user.
    DebloatChanged(Option<String>),
}

pub struct App {
    page: Page,
    cfg: Config,
    status: Option<Status>,
    /// The game mode card while it plays, and the mode it last saw (None before the first look).
    boost: Option<boost::Boost>,
    seen_mode: Option<Mode>,
    status_at: Instant,
    /// What the user just asked for, shown at once until the watcher's status agrees (or 4 s).
    pending_mode: Option<(Mode, Instant)>,
    pending_phase: Vec<(String, crate::engine::brain::Phase, Instant)>,
    history: History,
    live: Option<Snapshot>,
    toast: Option<(String, Instant)>,
    logo: Option<TextureHandle>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    mode_menu: bool,
    // overview
    range: usize,
    filter: usize,
    sort_ram: bool,
    expanded: Option<String>,
    confirm_end: Option<monitor::AppRow>,
    table_order: crate::engine::treemap::StableOrder,
    /// Where the table was last frame: the pointer over it freezes the order.
    table_rect: Option<Rect>,
    icons: std::collections::HashMap<String, TextureHandle>,
    // memory
    /// last map layout and where it was drawn; held still while the pointer is on the map
    mem_layout: crate::engine::treemap::StableLayout,
    /// layout version last drawn, and when the blocks were last laid out again (egui time)
    mem_version: u64,
    mem_relaid_at: f64,
    mem_selected: Option<String>,
    disk: disk::DiskState,
    clean: clean::CleanState,
    startup: startup::StartupState,
    // lists page
    running_names: Vec<String>,
    new_entry: std::collections::HashMap<usize, String>,
    // debloat page
    items: Option<Vec<Item>>,
    scanning: bool,
    debloat_busy: bool,
    backup: Backup,
    debloat: debloat::DebloatState,
    // settings page
    task_installed: Option<bool>,
    title_styled: bool,
}

pub fn run() {
    let icon = crate::art::render_icon(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([980.0, 620.0])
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
            let app = App::new();
            monitor::start(app.tx.clone(), cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    );
}

/// The watcher should always be running; start it if it is not.
fn ensure_watcher(cfg: &Config) {
    if !crate::watcher::is_running() {
        let _ = std::process::Command::new(crate::sys::system::exe_path())
            .arg("--watch")
            .spawn();
    }
    if crate::sys::system::is_admin()
        && cfg.start_with_windows
        && !crate::sys::system::autostart_matches_exe()
    {
        std::thread::spawn(crate::sys::system::install_autostart);
    }
}

impl App {
    fn new() -> App {
        let (tx, rx) = channel();
        let cfg = Config::load();
        if std::env::var_os("RUSTLE_NO_ELEVATE").is_none() {
            let c = cfg.clone();
            std::thread::spawn(move || ensure_watcher(&c));
        }
        App {
            // RUSTLE_PAGE=memory|debloat|settings|lists opens on that page (handy for screenshots).
            page: match std::env::var("RUSTLE_PAGE").unwrap_or_default().as_str() {
                "memory" => Page::Memory,
                "disk" => Page::Disk,
                "clean" => Page::Clean,
                "startup" => Page::Startup,
                "lists" => Page::Lists,
                "debloat" => Page::Debloat,
                "settings" => Page::Settings,
                _ => Page::Overview,
            },
            cfg,
            status: Status::load(),
            // RUSTLE_BOOST=enter|leave plays the game mode card at start (screenshots, tuning)
            boost: match std::env::var("RUSTLE_BOOST").as_deref() {
                Ok("enter") => Some(boost::Boost::enter(
                    "Roblox",
                    boost::enter_steps(&Config::load(), &Status::load().unwrap_or_default()),
                )),
                Ok("leave") => Some(boost::Boost::leave(boost::leave_steps(&Config::load()))),
                _ => None,
            },
            seen_mode: None,
            status_at: Instant::now(),
            pending_mode: None,
            pending_phase: Vec::new(),
            history: History::load(),
            live: None,
            toast: None,
            logo: None,
            tx,
            rx,
            mode_menu: false,
            range: 0,
            filter: 0,
            sort_ram: true,
            expanded: None,
            confirm_end: None,
            table_order: Default::default(),
            table_rect: None,
            icons: Default::default(),
            mem_layout: Default::default(),
            mem_version: 0,
            mem_relaid_at: f64::MIN,
            mem_selected: None,
            disk: disk::DiskState::default(),
            clean: clean::CleanState::default(),
            startup: startup::StartupState::default(),
            running_names: Vec::new(),
            new_entry: Default::default(),
            items: None,
            scanning: false,
            debloat_busy: false,
            backup: Backup::load(),
            debloat: debloat::DebloatState::default(),
            task_installed: None,
            title_styled: false,
        }
    }

    pub fn live_status(&self) -> Option<&Status> {
        self.status.as_ref().filter(|s| s.is_live())
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// Ask the watcher to do something; tell the user if it is not running.
    pub fn send(&mut self, cmd: Command) {
        use crate::engine::brain::Phase;
        if !command::send(&cmd) {
            self.toast("Rustle's background watcher is not running. Reopen Rustle to start it.");
            return;
        }
        // show the answer right away; the watcher's status confirms it a moment later
        let now = Instant::now();
        match &cmd {
            Command::SetMode(m) => self.pending_mode = Some((*m, now)),
            Command::Rest(l) => self.pending_phase.push((l.clone(), Phase::Resting, now)),
            Command::Wake(l) => self.pending_phase.push((l.clone(), Phase::Working, now)),
            Command::Trim(l) => self.pending_phase.push((l.clone(), Phase::Trimmed, now)),
            _ => {}
        }
        self.overlay_pending();
        self.status_at = now - Duration::from_millis(800);
    }

    fn has_pending(&self) -> bool {
        self.pending_mode.is_some() || !self.pending_phase.is_empty()
    }

    fn overlay_pending(&mut self) {
        if let Some(st) = self.status.as_mut() {
            overlay(st, &mut self.pending_mode, &mut self.pending_phase);
        } else {
            self.pending_mode = None;
            self.pending_phase.clear();
        }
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
        } else {
            command::send(&Command::Reload);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Live(mut s) => {
                    for (name, px) in std::mem::take(&mut s.new_icons) {
                        let size = crate::sys::icons::SIZE as usize;
                        let tex = ctx.load_texture(
                            format!("icon-{name}"),
                            egui::ColorImage::from_rgba_unmultiplied([size, size], &px),
                            egui::TextureOptions::LINEAR,
                        );
                        self.icons.insert(name, tex);
                    }
                    self.live = Some(*s);
                }
                Msg::Scan(items) => {
                    self.items = Some(items);
                    self.scanning = false;
                }
                Msg::DebloatChanged(note) => {
                    self.debloat.applied();
                    if let Some(n) = note {
                        self.toast(n);
                    }
                    self.debloat_busy = false;
                    self.backup = Backup::load();
                    self.scanning = true;
                    self.spawn(ctx, || Msg::Scan(crate::debloat::scan()));
                }
            }
        }
        // once a second is enough; right after a click, look every 200 ms until it lands
        let every = Duration::from_millis(if self.has_pending() { 200 } else { 1000 });
        if self.status_at.elapsed() >= every {
            self.status_at = Instant::now();
            self.status = Status::load();
            self.overlay_pending();
            self.watch_mode();
        }
        ctx.request_repaint_after(every);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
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
            ui.add(egui::Image::from_texture(&logo).fit_to_exact_size(vec2(28.0, 28.0)));
            ui.add_space(4.0);
            ui.label(RichText::new("Rustle").size(17.0).family(semibold()));
        });
        ui.add_space(20.0);
        self.mode_card(ui);
        ui.add_space(22.0);

        group_label(ui, "Monitor");
        let ram = self
            .live
            .as_ref()
            .map(|l| format!("{:.1} GB", l.ram_used_gb))
            .unwrap_or_default();
        let cpu = self
            .live
            .as_ref()
            .map(|l| format!("{:.0}%", l.cpu))
            .unwrap_or_default();
        self.nav(ui, Page::Overview, Icon::Grid, "Overview", &cpu);
        self.nav(ui, Page::Memory, Icon::Chip, "Memory", &ram);
        let disk_badge = self.disk.badge();
        self.nav(ui, Page::Disk, Icon::Disk, "Disk", &disk_badge);
        ui.add_space(14.0);
        group_label(ui, "Optimize");
        let clean_badge = self.clean.badge();
        self.nav(ui, Page::Clean, Icon::Sparkle, "Clean", &clean_badge);
        let startup_badge = self.startup.badge();
        self.nav(ui, Page::Startup, Icon::Power, "Startup", &startup_badge);
        self.nav(ui, Page::Debloat, Icon::Shield, "Debloat", "");

        // Settings and the freed card sit at the bottom: settings row 38, gap 10, card ~96, margin 16
        ui.add_space((ui.available_height() - 160.0).max(12.0));
        let settings_on = matches!(self.page, Page::Settings | Page::Lists);
        if nav_item(ui, Icon::Sliders, "Settings", "", settings_on).clicked() {
            self.page = Page::Settings;
        }
        ui.add_space(10.0);
        self.freed_card(ui);
    }

    fn nav(&mut self, ui: &mut Ui, page: Page, icon: Icon, label: &str, trail: &str) {
        if nav_item(ui, icon, label, trail, self.page == page).clicked() {
            self.page = page;
        }
        ui.add_space(2.0);
    }

    /// The one place that says which mode Rustle is in. Click to change it.
    fn mode_card(&mut self, ui: &mut Ui) {
        let st = self.live_status().cloned();
        let game = st.as_ref().is_some_and(|s| s.mode == Mode::Game);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
        let color = if game { GAME } else { REST };
        let hover = resp.hovered() || self.mode_menu;
        ui.painter().rect(
            rect,
            12.0,
            mix(SIDEBAR, color, if hover { 0.12 } else { 0.08 }),
            Stroke::new(1.0, mix(SIDEBAR, color, 0.30)),
            StrokeKind::Inside,
        );
        let p = ui.painter();
        draw_icon(
            p,
            pos2(rect.left() + 22.0, rect.top() + 20.0),
            15.0,
            if game { Icon::Pad } else { Icon::Moon },
            color,
        );
        let (head, sub) = match &st {
            None => (
                "Starting".to_string(),
                "the watcher is waking up".to_string(),
            ),
            Some(s) if game => {
                let name = s
                    .games
                    .iter()
                    .max_by(|a, b| a.ram_mb.total_cmp(&b.ram_mb))
                    .map(|g| monitor::display_name(&g.name))
                    .unwrap_or_else(|| "on".into());
                let mins = crate::engine::status::unix_now().saturating_sub(s.game_since) / 60;
                let resting = s
                    .units
                    .iter()
                    .filter(|u| u.phase != Some(crate::engine::brain::Phase::Working))
                    .count();
                (
                    format!("Game · {name}"),
                    format!("{} · {mins} min · {resting} resting", s.level.label()),
                )
            }
            Some(s) => (
                "Everyday".into(),
                format!("{} · watching {} apps", s.level.label(), s.units.len()),
            ),
        };
        p.text(
            pos2(rect.left() + 38.0, rect.top() + 12.0),
            Align2::LEFT_TOP,
            head,
            FontId::new(14.0, semibold()),
            color,
        );
        p.text(
            pos2(rect.left() + 38.0, rect.top() + 32.0),
            Align2::LEFT_TOP,
            sub,
            FontId::new(12.0, egui::FontFamily::Proportional),
            DIM,
        );
        // one click switches the mode; the chevron on the right opens mode and rest level
        let more = Rect::from_min_max(pos2(rect.right() - 30.0, rect.top()), rect.max);
        let more_resp = ui
            .interact(more, ui.scope_id().with("mode-more"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Mode and rest level");
        let c = more.center();
        let chev = if more_resp.hovered() || self.mode_menu {
            TEXT
        } else {
            FAINT
        };
        ui.painter().line(
            vec![
                c + vec2(-4.0, -2.0),
                c + vec2(0.0, 2.0),
                c + vec2(4.0, -2.0),
            ],
            Stroke::new(1.5, chev),
        );
        if more_resp.clicked() {
            self.mode_menu = !self.mode_menu;
        } else if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if game {
                "Click to leave game mode"
            } else {
                "Click for game mode"
            })
            .clicked()
        {
            self.send(Command::SetMode(if game {
                Mode::Everyday
            } else {
                Mode::Game
            }));
            self.mode_menu = false;
        }
        if self.mode_menu {
            self.mode_popup(ui.ctx(), rect, st.as_ref());
        }
    }

    fn mode_popup(&mut self, ctx: &egui::Context, anchor: Rect, st: Option<&Status>) {
        let game = st.is_some_and(|s| s.mode == Mode::Game);
        let level = st.map(|s| s.level).unwrap_or_default();
        let area = egui::Area::new(egui::Id::unique("mode-menu"))
            .fixed_pos(anchor.left_bottom() + vec2(0.0, 6.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(SURFACE_HI)
                    .stroke(Stroke::new(1.0, BORDER_HI))
                    .corner_radius(12)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(anchor.width() + 40.0);
                        eyebrow(ui, "Mode");
                        if menu_row(
                            ui,
                            "Everyday",
                            "Idle apps rest, the rest of you works",
                            !game,
                        ) {
                            self.send(Command::SetMode(Mode::Everyday));
                            self.mode_menu = false;
                        }
                        if menu_row(ui, "Game mode", "Starts by itself when a game opens", game) {
                            self.send(Command::SetMode(Mode::Game));
                            self.mode_menu = false;
                        }
                        ui.add_space(6.0);
                        eyebrow(ui, "Rest level");
                        for (l, hint) in [
                            (
                                RestLevel::Light,
                                "Lower priority, keep memory: instant wake",
                            ),
                            (RestLevel::Balanced, "Trim apps idle 10 min: wake in ~1 s"),
                            (RestLevel::Deep, "Trim right away, clear cache: most RAM"),
                        ] {
                            if menu_row(ui, l.label(), hint, level == l) {
                                self.send(Command::SetLevel(l));
                                self.mode_menu = false;
                            }
                        }
                    });
            });
        // click anywhere else closes it
        if ctx.input(|i| i.pointer.any_click())
            && !area.response.contains_pointer()
            && !ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| anchor.contains(p))
        {
            self.mode_menu = false;
        }
    }

    fn freed_card(&mut self, ui: &mut Ui) {
        let today = self.live_status().map(|s| s.freed_today_mb).unwrap_or(0.0);
        if self.status_at.elapsed() < Duration::from_millis(50) {
            self.history = History::load();
        }
        egui::Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(12)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                {
                    eyebrow(ui, "Freed today");
                    ui.horizontal(|ui| {
                        let (v, u) = if today >= 1024.0 {
                            (format!("{:.1}", today / 1024.0), "GB")
                        } else {
                            (format!("{today:.0}"), "MB")
                        };
                        big_number(ui, &v, u, 26.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                            let days: Vec<f64> = self
                                .history
                                .days
                                .iter()
                                .rev()
                                .take(7)
                                .map(|d| d.freed_mb)
                                .collect();
                            bars(ui, &days);
                        });
                    });
                }
            });
    }
}

fn group_label(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        eyebrow(ui, text);
    });
    ui.add_space(4.0);
}

/// Last seven days of freed memory, newest on the right.
fn bars(ui: &mut Ui, newest_first: &[f64]) {
    let (rect, _) = ui.allocate_exact_size(vec2(52.0, 26.0), Sense::hover());
    let max = newest_first.iter().copied().fold(1.0, f64::max);
    for i in 0..7 {
        let v = newest_first.get(i).copied().unwrap_or(0.0);
        let h = (v / max) as f32 * rect.height();
        let x = rect.right() - 3.0 - i as f32 * 7.5;
        let r = Rect::from_min_max(
            pos2(x - 3.0, rect.bottom() - h.max(2.0)),
            pos2(x, rect.bottom()),
        );
        let c = if i == 0 { ACCENT } else { BORDER_HI };
        ui.painter().rect_filled(r, 1.0, c);
    }
}

fn menu_row(ui: &mut Ui, label: &str, hint: &str, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0, BORDER);
    }
    let p = ui.painter();
    let dot = pos2(rect.left() + 14.0, rect.center().y);
    if on {
        p.circle_filled(dot, 4.0, ACCENT);
    } else {
        p.circle_stroke(dot, 4.0, Stroke::new(1.2, FAINT));
    }
    p.text(
        pos2(rect.left() + 28.0, rect.top() + 6.0),
        Align2::LEFT_TOP,
        label,
        FontId::new(13.5, medium()),
        TEXT,
    );
    p.text(
        pos2(rect.left() + 28.0, rect.top() + 24.0),
        Align2::LEFT_TOP,
        hint,
        FontId::new(11.5, egui::FontFamily::Proportional),
        FAINT,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn nav_item(ui: &mut Ui, icon: Icon, label: &str, trail: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let t = ui
            .ctx()
            .animate_bool_with_time(resp.id, selected || resp.hovered(), 0.12);
        if t > 0.0 {
            let fill = if selected { SURFACE_HI } else { SURFACE };
            ui.painter().rect(
                rect,
                10.0,
                mix(SIDEBAR, fill, t),
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        let c = if selected { TEXT } else { DIM };
        let p = ui.painter();
        draw_icon(
            p,
            pos2(rect.left() + 22.0, rect.center().y),
            15.0,
            icon,
            if selected { ACCENT } else { DIM },
        );
        p.text(
            pos2(rect.left() + 42.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::new(
                14.0,
                if selected {
                    medium()
                } else {
                    egui::FontFamily::Proportional
                },
            ),
            c,
        );
        if !trail.is_empty() {
            p.text(
                pos2(rect.right() - 12.0, rect.center().y),
                Align2::RIGHT_CENTER,
                trail,
                FontId::new(12.0, egui::FontFamily::Proportional),
                FAINT,
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Honest stand-in for the pages that land in later versions.
/// Page heading with an optional status chip after it.
pub fn page_title(ui: &mut Ui, title: &str, chip: Option<(&str, egui::Color32)>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .size(28.0)
                .family(semibold())
                .extra_letter_spacing(-1.0),
        );
        if let Some((text, color)) = chip {
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(9.0);
                pill(ui, text, color);
            });
        }
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.title_styled {
            self.title_styled = crate::sys::system::style_title_bar(
                WINDOW_TITLE,
                (0x15, 0x13, 0x16),
                (0xF2, 0xEC, 0xE6),
            );
        }
        self.poll(&ctx);

        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(248.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(Margin {
                        left: 16,
                        right: 16,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| self.sidebar(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 32,
                right: 32,
                top: 26,
                bottom: 20,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Overview => overview::show(self, ui),
                        Page::Memory => memory::show(self, ui),
                        Page::Disk => disk::show(self, ui),
                        Page::Clean => clean::show(self, ui),
                        Page::Startup => startup::show(self, ui),
                        Page::Debloat => debloat::show(self, ui),
                        Page::Settings | Page::Lists => settings::show(self, ui),
                    });
            });

        if self.confirm_end.is_some() {
            overview::end_task_modal(self, &ctx);
        }
        self.show_toast(&ctx);
        if let Some(b) = &self.boost
            && !b.show(&ctx)
        {
            self.boost = None;
        }
    }
}

impl App {
    /// Play the game mode card when the mode flips (not for the mode found at start).
    fn watch_mode(&mut self) {
        let Some(st) = &self.status else { return };
        let now = st.mode;
        match self.seen_mode {
            Some(Mode::Everyday) if now == Mode::Game => {
                let game = st.games.first().map(|g| g.name.clone()).unwrap_or_default();
                self.boost = Some(boost::Boost::enter(
                    &game,
                    boost::enter_steps(&self.cfg, st),
                ));
            }
            Some(Mode::Game) if now == Mode::Everyday => {
                self.boost = Some(boost::Boost::leave(boost::leave_steps(&self.cfg)));
            }
            _ => {}
        }
        self.seen_mode = Some(now);
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = &self.toast else {
            return;
        };
        if at.elapsed() > Duration::from_secs(5) {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("rustle-toast"))
            .anchor(Align2::CENTER_BOTTOM, vec2(124.0, -24.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(SURFACE_HI)
                    .stroke(Stroke::new(1.0, BORDER_HI))
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| ui.label(RichText::new(text.as_str()).color(TEXT)));
            });
    }
}

type PendingPhase = (String, crate::engine::brain::Phase, Instant);

/// Lay the user's pending requests over a status. A request is dropped once the watcher
/// reports the same thing, or after 4 s (then the watcher's word wins).
fn overlay(st: &mut Status, mode: &mut Option<(Mode, Instant)>, phases: &mut Vec<PendingPhase>) {
    let fresh = |t: &Instant| t.elapsed() < Duration::from_secs(4);
    if mode.is_some_and(|(_, t)| !fresh(&t)) {
        *mode = None;
    }
    phases.retain(|(_, _, t)| fresh(t));
    if let Some((m, _)) = *mode {
        if st.mode == m {
            *mode = None;
        } else {
            st.mode = m;
            if m == Mode::Game {
                st.game_since = crate::engine::status::unix_now();
            }
        }
    }
    phases.retain(
        |(label, want, _)| match st.units.iter_mut().find(|u| &u.label == label) {
            Some(u) if u.phase == Some(*want) => false,
            Some(u) => {
                u.phase = Some(*want);
                true
            }
            None => false,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::brain::Phase;
    use crate::engine::status::UnitStatus;

    fn status(phase: Phase) -> Status {
        Status {
            units: vec![UnitStatus {
                label: "claude #1".into(),
                phase: Some(phase),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_click_shows_at_once_and_clears_when_the_watcher_agrees() {
        let mut mode = Some((Mode::Game, Instant::now()));
        let mut phases = vec![("claude #1".to_string(), Phase::Resting, Instant::now())];
        // old status: still Everyday and working, the click must show anyway
        let mut st = status(Phase::Working);
        overlay(&mut st, &mut mode, &mut phases);
        assert_eq!(st.mode, Mode::Game);
        assert_eq!(st.units[0].phase, Some(Phase::Resting));
        assert!(mode.is_some() && phases.len() == 1);
        // the watcher caught up: nothing pending any more
        let mut st = status(Phase::Resting);
        st.mode = Mode::Game;
        overlay(&mut st, &mut mode, &mut phases);
        assert!(mode.is_none() && phases.is_empty());
    }

    #[test]
    fn a_stale_request_gives_way_to_the_watcher() {
        let old = Instant::now() - Duration::from_secs(5);
        let mut mode = Some((Mode::Game, old));
        let mut phases = vec![("claude #1".to_string(), Phase::Resting, old)];
        let mut st = status(Phase::Working);
        overlay(&mut st, &mut mode, &mut phases);
        assert_eq!(st.mode, Mode::Everyday);
        assert_eq!(st.units[0].phase, Some(Phase::Working));
    }
}
