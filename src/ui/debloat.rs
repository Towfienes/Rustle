use super::theme::*;
use super::{App, Msg};
use crate::debloat::{self, Backup, Category, Item};
use eframe::egui::{Align, Layout, RichText, Ui};

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if app.items.is_none() && !app.scanning {
        app.scanning = true;
        app.spawn(&ctx, || Msg::Scan(debloat::scan()));
    }

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Debloat").size(28.0).family(semibold()));
            ui.label(dim("Switch off what starts with Windows and runs in the background. Every switch can be flipped back."));
        });
    });
    ui.add_space(12.0);

    let busy = app.scanning || app.debloat_busy;
    ui.horizontal(|ui| {
        let pending: Vec<Item> = app
            .items
            .iter()
            .flatten()
            .filter(|i| i.recommended && !i.optimized)
            .cloned()
            .collect();
        let label = format!("Apply recommended ({})", pending.len());
        if button(ui, &label, Tone::Primary, !busy && !pending.is_empty()).clicked() {
            app.debloat_busy = true;
            app.spawn(&ctx, move || {
                let mut b = Backup::load();
                let failed: Vec<String> = pending
                    .iter()
                    .filter(|item| debloat::optimize(item, &mut b).is_err())
                    .map(|i| i.title.clone())
                    .collect();
                Msg::DebloatChanged(
                    (!failed.is_empty()).then(|| format!("Windows refused: {}", failed.join(", "))),
                )
            });
        }
        let undo_n = app.backup.changes.len();
        if button(
            ui,
            &format!("Undo all ({undo_n})"),
            Tone::Quiet,
            !busy && undo_n > 0,
        )
        .clicked()
        {
            app.debloat_busy = true;
            app.spawn(&ctx, || {
                let mut b = Backup::load();
                let (ok, failed) = debloat::undo_all(&mut b);
                Msg::DebloatChanged(Some(if failed == 0 {
                    format!("Undid {ok} changes.")
                } else {
                    format!("Undid {ok} changes, {failed} could not be undone.")
                }))
            });
        }
        if button(ui, "Rescan", Tone::Quiet, !busy).clicked() {
            app.scanning = true;
            app.spawn(&ctx, || Msg::Scan(debloat::scan()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(dim("Recommended only"));
            toggle(ui, &mut app.filter_recommended);
            if busy {
                ui.spinner();
            }
        });
    });
    ui.add_space(14.0);

    let Some(items) = app.items.clone() else {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(dim(
                    "Scanning startup entries, scheduled tasks and services...",
                ));
            });
        });
        return;
    };

    for cat in [
        Category::Gaming,
        Category::Startup,
        Category::Tasks,
        Category::Services,
        Category::Windows,
    ] {
        let list: Vec<&Item> = items
            .iter()
            .filter(|i| i.category == cat && (!app.filter_recommended || i.recommended))
            .collect();
        if list.is_empty() {
            continue;
        }
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, cat.title());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let off = list.iter().filter(|i| i.optimized).count();
                    ui.label(dim(format!("{off} of {} off", list.len())));
                });
            });
            ui.add_space(6.0);
            for item in list {
                ui.separator();
                ui.horizontal(|ui| {
                    let mut on = item.optimized;
                    let resp = ui.add_enabled_ui(!busy, |ui| toggle(ui, &mut on)).inner;
                    if resp.changed() {
                        app.debloat_busy = true;
                        let item = item.clone();
                        app.spawn(&ctx, move || {
                            let mut b = Backup::load();
                            let r = if item.optimized {
                                debloat::revert(&item, &mut b)
                            } else {
                                debloat::optimize(&item, &mut b)
                            };
                            Msg::DebloatChanged(r.err().map(|e| format!("{}: {e}", item.title)))
                        });
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&item.title).family(semibold()));
                            if item.recommended {
                                pill(ui, "Recommended", ACCENT);
                            }
                            if app.backup.find(&item.id).is_some() {
                                pill(ui, "Changed by Lullaram", REST);
                            }
                        });
                        let detail: String = item
                            .detail
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .take(110)
                            .collect();
                        let more =
                            item.detail.lines().count() > 1 || item.detail.chars().count() > 110;
                        let resp = ui.label(
                            RichText::new(if more { format!("{detail}…") } else { detail })
                                .size(12.0)
                                .color(FAINT),
                        );
                        if more {
                            resp.on_hover_text(&item.detail);
                        }
                    });
                });
            }
        });
        ui.add_space(12.0);
    }
    ui.label(
        RichText::new("Switched-off startup items are disabled the same way Task Manager does it. Changes are logged in %APPDATA%\\Lullaram\\debloat-backup.json.")
            .size(12.0)
            .color(FAINT),
    );
}
