//! The dialog that creates or edits a library: name, icon and games.

use std::collections::HashSet;

use eframe::egui::{self, Align, Align2, Layout, Margin, RichText, Sense, Ui, Vec2, vec2};

use crate::icons;
use crate::library::{Collection, Library};
use crate::theme::{self, display, glyph, semibold};
use crate::widgets::primary_button;

pub struct Editor {
    /// `None` while creating a new library.
    id: Option<u64>,
    name: String,
    icon: String,
    members: HashSet<u64>,
}

pub enum Outcome {
    Open,
    Close,
    Saved(u64),
}

impl Editor {
    pub fn create() -> Self {
        Self {
            id: None,
            name: String::new(),
            icon: icons::LIBRARY[0].0.to_owned(),
            members: HashSet::new(),
        }
    }

    pub fn edit(library: &Library, collection: &Collection) -> Self {
        Self {
            id: Some(collection.id),
            name: collection.name.clone(),
            icon: collection.icon.clone(),
            members: library
                .games
                .iter()
                .filter(|g| g.libraries.contains(&collection.id))
                .map(|g| g.id)
                .collect(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, library: &mut Library) -> Outcome {
        let mut outcome = Outcome::Open;
        ui.set_width(440.0);
        let title = if self.id.is_some() {
            "Edit library"
        } else {
            "New library"
        };
        ui.label(RichText::new(title).font(display(20.0)));

        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .hint_text("Name, e.g. Multiplayer")
                .char_limit(30)
                .margin(Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY),
        );

        ui.label(muted("Icon").font(semibold(12.0)));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for (name, symbol) in icons::LIBRARY {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(39.0), Sense::click());
                let chosen = self.icon == name;
                let fill = if chosen {
                    theme::accent()
                } else if response.hovered() {
                    theme::SURFACE_HOVER
                } else {
                    theme::SURFACE
                };
                ui.painter().rect_filled(rect, 10, fill);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    symbol,
                    glyph(19.0),
                    theme::TEXT,
                );
                if response
                    .on_hover_text(name)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.icon = name.to_owned();
                }
            }
        });

        ui.label(muted("Games (a game can be in several libraries)").font(semibold(12.0)));
        if library.games.is_empty() {
            ui.label(muted("No games yet. You can add them later."));
        }
        let mut games: Vec<_> = library.games.iter().collect();
        games.sort_by_key(|g| g.name.to_lowercase());
        egui::ScrollArea::vertical()
            .max_height(150.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for game in games {
                    let mut ticked = self.members.contains(&game.id);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut ticked, &game.name).changed()
                            && !self.members.remove(&game.id)
                        {
                            self.members.insert(game.id);
                        }
                        let others: Vec<_> = game
                            .libraries
                            .iter()
                            .filter(|&&id| Some(id) != self.id)
                            .filter_map(|&id| library.collection(id))
                            .map(|c| c.name.as_str())
                            .collect();
                        if !others.is_empty() {
                            ui.label(muted(&format!("also in {}", others.join(", "))).size(11.5));
                        }
                    });
                }
            });

        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let name = self.name.trim().to_owned();
            ui.add_enabled_ui(!name.is_empty(), |ui| {
                let label = if self.id.is_some() { "Save" } else { "Create" };
                if primary_button(ui, icons::ADD, label, vec2(130.0, 38.0)).clicked() {
                    let id = library.put_collection(self.id, name, self.icon.clone());
                    library.set_members(id, &self.members);
                    outcome = Outcome::Saved(id);
                }
            });
            if ui.button("Cancel").clicked() {
                outcome = Outcome::Close;
            }
        });
        outcome
    }
}
