//! A game's own page: banner, description and system requirements.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{
    self, ColorImage, Frame, Margin, RichText, Sense, TextureHandle, TextureOptions, Ui, vec2,
};

use crate::covers;
use crate::details::{self, Details, Requirement};
use crate::theme::{self, regular, semibold};

enum State {
    Loading(Receiver<Result<Details, String>>),
    Ready(Box<(Details, Gallery)>),
    Failed(String),
}

type Pictures = Receiver<(usize, ColorImage)>;

/// Screenshots, loaded in the background when a page is first shown.
struct Gallery {
    small: Vec<Option<TextureHandle>>,
    loading: Pictures,
    /// The enlarged one, with its full-size picture once that has arrived.
    open: Option<(usize, Pictures, Option<TextureHandle>)>,
}

/// Downloads `urls` one by one; pictures that fail are left out.
fn download(ctx: &egui::Context, urls: Vec<String>) -> Pictures {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for (i, url) in urls.iter().enumerate() {
            if let Ok(image) = covers::picture(url) {
                if tx.send((i, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    });
    rx
}

impl Gallery {
    fn new(ctx: &egui::Context, details: &Details) -> Self {
        let urls: Vec<_> = details
            .screenshots
            .iter()
            .map(|s| s.small.clone())
            .collect();
        Self {
            small: vec![None; urls.len()],
            loading: download(ctx, urls),
            open: None,
        }
    }

    fn show(&mut self, ui: &mut Ui, details: &Details) {
        if self.small.is_empty() {
            return;
        }
        while let Ok((i, image)) = self.loading.try_recv() {
            let texture = ui
                .ctx()
                .load_texture("screenshot", image, TextureOptions::LINEAR);
            self.small[i] = Some(texture);
        }
        let size = vec2(213.0, 120.0);
        egui::ScrollArea::horizontal()
            .id_salt("screenshots")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, texture) in self.small.iter().enumerate() {
                        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                        let Some(texture) = texture else {
                            ui.painter().rect_filled(rect, 10, theme::SURFACE);
                            continue;
                        };
                        theme::image(ui.painter(), rect, texture, 10, 0.5);
                        if response.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
                            let url = details.screenshots[i].full.clone();
                            self.open = Some((i, download(ui.ctx(), vec![url]), None));
                        }
                    }
                });
                ui.add_space(8.0);
            });
        self.enlarged(ui.ctx());
    }

    fn enlarged(&mut self, ctx: &egui::Context) {
        let Some((i, loading, full)) = &mut self.open else {
            return;
        };
        if let Ok((_, image)) = loading.try_recv() {
            *full = Some(ctx.load_texture("screenshot", image, TextureOptions::LINEAR));
        }
        // The small version stands in until the large one is there.
        let Some(texture) = full.as_ref().or(self.small[*i].as_ref()) else {
            return;
        };
        let room = ctx.content_rect().size() - vec2(80.0, 80.0);
        let have = texture.resolution_vec2();
        let size = have * (room.x / have.x).min(room.y / have.y);
        let modal = egui::Modal::new(egui::Id::unique("screenshot"))
            .frame(Frame::new())
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                theme::image(ui.painter(), rect, texture, 12, 0.5);
                response.clicked()
            });
        if modal.inner || modal.should_close() {
            self.open = None;
        }
    }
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

    /// Whether a screenshot is enlarged, which takes the Escape key.
    pub fn is_enlarged(&self) -> bool {
        self.games
            .values()
            .any(|state| matches!(state, State::Ready(ready) if ready.1.open.is_some()))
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
                Ok(details) => {
                    let gallery = Gallery::new(ui.ctx(), &details);
                    State::Ready(Box::new((details, gallery)))
                }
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
            State::Ready(ready) => {
                let (details, gallery) = &mut **ready;
                gallery.show(ui, details);
                body(ui, app_id, details);
            }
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
pub fn panel(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui)) {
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
            .color(theme::accent_hover()),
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
