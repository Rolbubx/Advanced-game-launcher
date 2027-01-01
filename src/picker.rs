//! The "choose a cover" dialog. Network work runs on background threads.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{
    self, Align, Layout, Margin, RichText, Sense, TextureHandle, TextureOptions, Ui, vec2,
};

use crate::covers;
use crate::theme::{self, display, regular, semibold};

struct Found {
    app_id: u64,
    name: String,
    thumbnail: Option<TextureHandle>,
}

enum State {
    Idle,
    Searching(Receiver<Result<Vec<covers::Match>, String>>),
    Results(Vec<Found>),
    Downloading(Receiver<Result<(), String>>),
}

/// What the dialog wants from the app after a frame.
pub enum Outcome {
    Open,
    Close,
    /// The game's images changed; cached textures are stale.
    Changed,
}

pub struct Picker {
    pub id: u64,
    term: String,
    state: State,
    error: Option<String>,
}

/// Runs `work` on a thread and wakes the UI when it finishes.
fn spawn<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // The dialog may have been closed meanwhile; that is fine.
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

impl Picker {
    pub fn new(ctx: &egui::Context, id: u64, name: &str) -> Self {
        let mut picker = Self {
            id,
            term: name.to_owned(),
            state: State::Idle,
            error: None,
        };
        picker.search(ctx);
        picker
    }

    fn search(&mut self, ctx: &egui::Context) {
        let term = self.term.trim().to_owned();
        if term.is_empty() {
            return;
        }
        self.error = None;
        self.state = State::Searching(spawn(ctx, move || covers::search(&term)));
    }

    fn poll(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        match &self.state {
            State::Searching(rx) => {
                let result = rx.try_recv().ok()?;
                self.state = match result {
                    Ok(matches) => State::Results(
                        matches
                            .into_iter()
                            .map(|m| Found {
                                app_id: m.app_id,
                                thumbnail: m.thumbnail.map(|image| {
                                    ctx.load_texture(&m.name, image, TextureOptions::LINEAR)
                                }),
                                name: m.name,
                            })
                            .collect(),
                    ),
                    Err(e) => {
                        self.error = Some(format!("Search failed: {e}"));
                        State::Idle
                    }
                };
            }
            State::Downloading(rx) => match rx.try_recv().ok()? {
                Ok(()) => return Some(Outcome::Changed),
                Err(e) => {
                    self.error = Some(format!("Download failed: {e}"));
                    self.state = State::Idle;
                }
            },
            State::Idle | State::Results(_) => {}
        }
        None
    }

    pub fn use_picture(&mut self, root: &Path, picture: &Path) -> Outcome {
        match covers::set_custom(root, self.id, picture) {
            Ok(()) => Outcome::Changed,
            Err(e) => {
                self.error = Some(format!("Could not use that picture: {e}"));
                Outcome::Open
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, root: &Path) -> Outcome {
        if let Some(outcome) = self.poll(ui.ctx()) {
            return outcome;
        }
        let mut outcome = Outcome::Open;
        ui.set_width(440.0);
        ui.label(RichText::new("Choose a cover").font(display(20.0)));

        let busy = matches!(self.state, State::Downloading(_));
        let mut search = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.term)
                    .hint_text("Game name")
                    .margin(Margin::symmetric(10, 8))
                    .desired_width(330.0),
            );
            search |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            search |= ui.button("Search").clicked();
        });
        if search && !busy {
            self.search(ui.ctx());
        }

        let mut chosen = None;
        match &self.state {
            State::Searching(_) => progress(ui, "Searching Steam…"),
            State::Downloading(_) => progress(ui, "Downloading cover…"),
            State::Results(found) if found.is_empty() => {
                ui.label(RichText::new("No match on Steam.").color(theme::MUTED));
            }
            State::Results(found) => {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for game in found {
                            if result_row(ui, game) {
                                chosen = Some(game.app_id);
                            }
                        }
                    });
            }
            State::Idle => {}
        }
        if let Some(app_id) = chosen {
            let (root, id): (PathBuf, u64) = (root.to_owned(), self.id);
            self.state =
                State::Downloading(spawn(ui.ctx(), move || covers::download(&root, id, app_id)));
        }

        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme::DANGER));
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button("Use my own image…").clicked()
                    && let Some(picture) = rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
                        .pick_file()
                {
                    outcome = self.use_picture(root, &picture);
                }
                if ui.button("Use generated art").clicked() {
                    match covers::remove(root, self.id) {
                        Ok(()) => outcome = Outcome::Changed,
                        Err(e) => self.error = Some(format!("Could not remove the cover: {e}")),
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
        ui.label(
            RichText::new("You can also drop a picture onto the window.")
                .font(regular(12.0))
                .color(theme::MUTED),
        );
        outcome
    }
}

fn progress(ui: &mut Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(label).color(theme::MUTED));
    });
}

fn result_row(ui: &mut Ui, game: &Found) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 10, theme::SURFACE_HOVER);
    }
    let thumb = egui::Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(106.0, 40.0));
    match &game.thumbnail {
        Some(texture) => theme::image(painter, thumb, texture, 6, 0.5),
        None => {
            painter.rect_filled(thumb, 6, theme::SURFACE);
        }
    }
    painter.with_clip_rect(rect.intersect(ui.clip_rect())).text(
        egui::pos2(thumb.right() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &game.name,
        semibold(13.5),
        theme::TEXT,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
