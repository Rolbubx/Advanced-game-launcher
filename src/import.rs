//! The "import from Steam" dialog, and fetching covers for what was imported.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};

use crate::covers;
use crate::icons;
use crate::library::playtime_label;
use crate::steam::{self, Installed};
use crate::theme::{self, display, regular};
use crate::widgets::primary_button;

/// One message per game: its id, and whether its cover arrived.
pub type CoverResults = Receiver<(u64, Result<(), String>)>;

pub enum Outcome {
    Open,
    Close,
    Import(Vec<Installed>),
}

pub struct ImportDialog {
    /// `None` when Steam was not found.
    games: Option<Vec<Installed>>,
    chosen: HashSet<u64>,
    /// Apps already in the library.
    known: HashSet<u64>,
    error: Option<String>,
}

impl ImportDialog {
    pub fn new(known: HashSet<u64>) -> Self {
        let mut dialog = Self {
            games: None,
            chosen: HashSet::new(),
            known,
            error: None,
        };
        if let Some(root) = steam::find_root() {
            dialog.scan(root);
        }
        dialog
    }

    fn scan(&mut self, root: PathBuf) {
        let games = steam::installed(&root);
        self.chosen = games
            .iter()
            .map(|g| g.app_id)
            .filter(|id| !self.known.contains(id))
            .collect();
        self.games = Some(games);
    }

    pub fn show(&mut self, ui: &mut Ui) -> Outcome {
        let mut outcome = Outcome::Open;
        ui.set_width(460.0);
        ui.label(RichText::new("Import from Steam").font(display(20.0)));

        let mut folder = None;
        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
        match &self.games {
            None => {
                ui.label(muted("Steam was not found. Point me to its folder."));
                if ui.button("Choose Steam folder…").clicked() {
                    folder = rfd::FileDialog::new().pick_folder();
                }
            }
            Some(games) if games.is_empty() => {
                ui.label(muted("Steam has no installed games."));
            }
            Some(games) => {
                ui.horizontal(|ui| {
                    ui.label(muted(&format!("{} installed games", games.len())));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Select none").clicked() {
                            self.chosen.clear();
                        }
                        if ui.button("Select all").clicked() {
                            self.chosen = games
                                .iter()
                                .map(|g| g.app_id)
                                .filter(|id| !self.known.contains(id))
                                .collect();
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for game in games {
                            let known = self.known.contains(&game.app_id);
                            let mut ticked = known || self.chosen.contains(&game.app_id);
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!known, |ui| {
                                    if ui.checkbox(&mut ticked, &game.name).changed()
                                        && !self.chosen.remove(&game.app_id)
                                    {
                                        self.chosen.insert(game.app_id);
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let note = if known {
                                        "In your library".to_owned()
                                    } else {
                                        playtime_label(game.play_seconds)
                                    };
                                    ui.add_space(12.0);
                                    ui.label(muted(&note).font(regular(12.0)));
                                });
                            });
                        }
                    });
            }
        }
        if let Some(dir) = folder {
            if steam::is_root(&dir) {
                self.error = None;
                self.scan(dir);
            } else {
                self.error = Some("That folder has no \"steamapps\" inside.".into());
            }
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme::DANGER));
        }

        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count = self.chosen.len();
            let label = match count {
                1 => "Import 1 game".to_owned(),
                n => format!("Import {n} games"),
            };
            ui.add_enabled_ui(count > 0, |ui| {
                if primary_button(ui, icons::IMPORT, &label, vec2(180.0, 38.0)).clicked()
                    && let Some(games) = &self.games
                {
                    outcome = Outcome::Import(
                        games
                            .iter()
                            .filter(|g| self.chosen.contains(&g.app_id))
                            .cloned()
                            .collect(),
                    );
                }
            });
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Close;
            }
        });
        outcome
    }
}

/// Downloads covers one by one in the background, reporting each finished game.
/// Games that already have a picture are left alone.
pub fn fetch_covers(ctx: &egui::Context, root: PathBuf, games: Vec<(u64, u64)>) -> CoverResults {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for (id, app_id) in games {
            let result = if covers::find(&root, id, crate::art::Shape::Card).is_some() {
                Ok(())
            } else {
                covers::download(&root, id, app_id)
            };
            if tx.send((id, result)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    rx
}
