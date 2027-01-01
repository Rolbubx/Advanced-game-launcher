//! A game's own page: banner, description and system requirements.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Frame, Margin, RichText, Ui, vec2};

use crate::details::{self, Details, Requirement};
use crate::theme::{self, regular, semibold};

enum State {
    Loading(Receiver<Result<Details, String>>),
    Ready(Details),
    Failed(String),
}

/// Store information fetched so far, by Steam app id.
pub struct Store {
    cache: Option<PathBuf>,
    games: HashMap<u64, State>,
}

impl Store {
    pub fn new(cache: Option<PathBuf>) -> Self {
        Self {
            cache,
            games: HashMap::new(),
        }
    }

    /// Draws what is known about `app_id`, fetching it first if needed.
    pub fn show(&mut self, ui: &mut Ui, app_id: u64) {
        let Some(cache) = self.cache.clone() else {
            note(ui, "Store information is off while nothing is being saved.");
            return;
        };
        let ctx = ui.ctx().clone();
        let state = self.games.entry(app_id).or_insert_with(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(details::load(&cache, app_id));
                ctx.request_repaint();
            });
            State::Loading(rx)
        });
        if let State::Loading(rx) = state
            && let Ok(result) = rx.try_recv()
        {
            *state = match result {
                Ok(details) => State::Ready(details),
                Err(e) => State::Failed(e),
            };
        }

        let mut retry = false;
        match state {
            State::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Getting game information…").color(theme::MUTED));
                });
            }
            State::Failed(error) => {
                note(ui, &format!("Could not get game information: {error}"));
                retry = ui.button("Try again").clicked();
            }
            State::Ready(details) => body(ui, app_id, details),
        }
        if retry {
            self.games.remove(&app_id);
        }
    }
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

fn body(ui: &mut Ui, app_id: u64, details: &Details) {
    let width = ui.available_width();
    if width < 700.0 {
        main_column(ui, details);
        side_column(ui, app_id, details);
        return;
    }
    const SIDE: f32 = 250.0;
    const GAP: f32 = 20.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.vertical(|ui| {
            ui.set_width(width - SIDE - GAP);
            main_column(ui, details);
        });
        ui.vertical(|ui| {
            ui.set_width(SIDE);
            side_column(ui, app_id, details);
        });
    });
}

/// A titled panel as wide as its column.
fn panel(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SIDEBAR)
        .stroke(egui::Stroke::new(1.0, theme::LINE))
        .corner_radius(14)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(semibold(15.0)));
            contents(ui);
        });
    ui.add_space(6.0);
}

fn paragraph(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(regular(13.5))
                .line_height(Some(21.0)),
        )
        .wrap(),
    );
}

fn main_column(ui: &mut Ui, details: &Details) {
    panel(ui, "About this game", |ui| {
        paragraph(ui, &details.summary);
        if !details.about.is_empty() {
            egui::CollapsingHeader::new("Read more")
                .id_salt("about")
                .show(ui, |ui| paragraph(ui, &details.about));
        }
    });
    panel(ui, "System requirements", |ui| {
        let levels = [
            ("MINIMUM", &details.minimum),
            ("RECOMMENDED", &details.recommended),
        ];
        let listed: Vec<_> = levels.iter().filter(|l| !l.1.is_empty()).collect();
        if listed.is_empty() {
            note(ui, "Steam lists no requirements for this game.");
        } else if listed.len() == 2 && ui.available_width() >= 520.0 {
            ui.columns(2, |columns| {
                for (column, (title, list)) in columns.iter_mut().zip(listed) {
                    requirement_list(column, title, list);
                }
            });
        } else {
            for (title, list) in listed {
                requirement_list(ui, title, list);
            }
        }
    });
}

fn requirement_list(ui: &mut Ui, title: &str, list: &[Requirement]) {
    ui.label(
        RichText::new(title)
            .font(semibold(10.5))
            .color(theme::ACCENT_HOVER),
    );
    for (label, value) in list {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if !label.is_empty() {
                fact_label(ui, label);
            }
            ui.add(egui::Label::new(RichText::new(value).font(regular(13.0))).wrap());
        });
    }
    ui.add_space(6.0);
}

fn fact_label(ui: &mut Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .font(semibold(11.0))
            .color(theme::MUTED),
    );
}

fn fact(ui: &mut Ui, label: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        fact_label(ui, label);
        ui.add(egui::Label::new(RichText::new(value).font(regular(13.0))).wrap());
    });
}

fn side_column(ui: &mut Ui, app_id: u64, details: &Details) {
    panel(ui, "Details", |ui| {
        fact(ui, "Developer", &details.developers);
        fact(ui, "Publisher", &details.publishers);
        fact(ui, "Release date", &details.release_date);
        if let Some(score) = details.metacritic {
            fact(ui, "Metacritic", &format!("{score} / 100"));
        }
        if !details.genres.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for genre in &details.genres {
                    Frame::new()
                        .fill(theme::SURFACE)
                        .corner_radius(20)
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| ui.label(RichText::new(genre).font(semibold(11.5))));
                }
            });
        }
        if ui.button("View on Steam").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                "https://store.steampowered.com/app/{app_id}/"
            )));
        }
    });
    ui.label(
        RichText::new("Information from the Steam store.")
            .font(regular(11.0))
            .color(theme::MUTED),
    );
}
