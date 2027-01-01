//! The "import games" dialog, and fetching covers for what was imported.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};

use crate::covers;
use crate::icons;
use crate::library::playtime_label;
use crate::steam;
use crate::stores::{self, Found, Store};
use crate::theme::{self, display, regular, semibold};
use crate::widgets::primary_button;

/// One message per game: its id, and whether its cover arrived.
pub type CoverResults = Receiver<(u64, Result<(), String>)>;

pub enum Outcome {
    Open,
    Close,
    Import(Vec<Found>),
}

pub struct ImportDialog {
    games: Vec<Found>,
    steam_found: bool,
    /// Keys of the ticked games.
    chosen: HashSet<String>,
    /// Keys of games already in the library.
    known: HashSet<String>,
    error: Option<String>,
}

impl ImportDialog {
    pub fn new(known: HashSet<String>) -> Self {
        let steam = steam::find_root();
        let mut games = steam.as_deref().map(stores::from_steam).unwrap_or_default();
        games.extend(stores::others());
        let mut dialog = Self {
            games,
            steam_found: steam.is_some(),
            chosen: HashSet::new(),
            known,
            error: None,
        };
        dialog.choose_all();
        dialog
    }

    fn choose_all(&mut self) {
        let keys = self.games.iter().map(|g| &g.key);
        self.chosen = keys.filter(|k| !self.known.contains(*k)).cloned().collect();
    }

    fn add_steam(&mut self, root: PathBuf) {
        if !steam::is_root(&root) {
            self.error = Some("That folder has no \"steamapps\" inside.".into());
            return;
        }
        self.error = None;
        self.steam_found = true;
        self.games.splice(0..0, stores::from_steam(&root));
        self.choose_all();
    }

    pub fn show(&mut self, ui: &mut Ui) -> Outcome {
        let mut outcome = Outcome::Open;
        ui.set_width(460.0);
        ui.label(RichText::new("Import games").font(display(20.0)));

        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
        if self.games.is_empty() {
            ui.label(muted(
                "No installed games were found from Steam, Epic Games or GOG.",
            ));
        } else {
            ui.horizontal(|ui| {
                ui.label(muted(&match self.games.len() {
                    1 => "1 installed game".to_owned(),
                    n => format!("{n} installed games"),
                }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Select none").clicked() {
                        self.chosen.clear();
                    }
                    if ui.button("Select all").clicked() {
                        self.choose_all();
                    }
                });
            });
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for store in Store::ALL {
                        self.section(ui, store);
                    }
                });
        }
        if !self.steam_found {
            ui.horizontal(|ui| {
                ui.label(muted("Steam was not found."));
                if ui.button("Choose Steam folder…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    self.add_steam(dir);
                }
            });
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
                if primary_button(ui, icons::IMPORT, &label, vec2(180.0, 38.0)).clicked() {
                    let games = self.games.iter();
                    let chosen = games.filter(|g| self.chosen.contains(&g.key));
                    outcome = Outcome::Import(chosen.cloned().collect());
                }
            });
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Close;
            }
        });
        outcome
    }

    /// One store's games, if it has any.
    fn section(&mut self, ui: &mut Ui, store: Store) {
        let games = self.games.iter();
        let games: Vec<_> = games.filter(|g| Store::of(&g.key) == Some(store)).collect();
        if games.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new(store.label())
                .font(semibold(12.0))
                .color(theme::accent_hover()),
        );
        for game in games {
            let known = self.known.contains(&game.key);
            let mut ticked = known || self.chosen.contains(&game.key);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!known, |ui| {
                    if ui.checkbox(&mut ticked, &game.name).changed()
                        && !self.chosen.remove(&game.key)
                    {
                        self.chosen.insert(game.key.clone());
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let note = if known {
                        "In your library".to_owned()
                    } else if store == Store::Steam {
                        playtime_label(game.play_seconds)
                    } else {
                        // Only Steam tells how long a game was played.
                        String::new()
                    };
                    ui.add_space(12.0);
                    ui.label(RichText::new(note).color(theme::MUTED).font(regular(12.0)));
                });
            });
        }
    }
}

/// A game to find a cover for.
pub struct Wanted {
    pub id: u64,
    /// Looked up by `name` when unknown.
    pub app_id: Option<u64>,
    pub name: String,
}

/// Downloads covers one by one in the background, reporting each finished game.
/// Games that already have a picture are left alone, and so are those Steam
/// does not know.
pub fn fetch_covers(ctx: &egui::Context, root: PathBuf, games: Vec<Wanted>) -> CoverResults {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for Wanted { id, app_id, name } in games {
            let found = || match app_id {
                Some(app_id) => Ok(Some(app_id)),
                None => covers::find_app(&name),
            };
            let result = if covers::find(&root, id, crate::art::Shape::Card).is_some() {
                Ok(())
            } else {
                found().and_then(|app_id| {
                    app_id.map_or(Ok(()), |app_id| covers::download(&root, id, app_id))
                })
            };
            if tx.send((id, result)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    rx
}
