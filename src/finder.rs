//! The dialog of a "search and play" game: questions, then a list to pick from.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Align, Key, Layout, Margin, RichText, Ui, vec2};

use crate::icons;
use crate::recipe::{self, Answers, Recipe, Row};
use crate::script;
use crate::theme::{self, display, regular, semibold};
use crate::widgets::primary_button;

enum State {
    Asking,
    Loading(Receiver<Result<Vec<Row>, String>>),
    Listed(Vec<Row>),
}

pub enum Outcome {
    Open,
    Close,
    /// Run this command for the game.
    Play(String),
}

pub struct Finder {
    /// The game this belongs to.
    pub id: u64,
    name: String,
    recipe: Recipe,
    answers: Answers,
    /// The answers the shown list belongs to.
    asked: Answers,
    state: State,
    error: Option<String>,
    scripts: PathBuf,
    focus: bool,
}

impl Finder {
    pub fn new(
        ctx: &egui::Context,
        id: u64,
        name: &str,
        text: &str,
        scripts: &Path,
    ) -> Result<Self, String> {
        let recipe = Recipe::parse(text)?;
        let answers = recipe
            .questions
            .iter()
            .map(|q| (q.variable.clone(), String::new()))
            .collect();
        let mut finder = Self {
            id,
            name: name.into(),
            recipe,
            answers,
            asked: Answers::new(),
            state: State::Asking,
            error: None,
            scripts: scripts.to_owned(),
            focus: true,
        };
        if finder.recipe.questions.is_empty() {
            finder.search(ctx);
        }
        Ok(finder)
    }

    /// Every question is answered, numbers with numbers.
    fn is_ready(&self) -> bool {
        self.recipe.questions.iter().all(|q| {
            let answer = self.answers.get(&q.variable).map_or("", |a| a.trim());
            !answer.is_empty() && (!q.number || answer.parse::<f64>().is_ok_and(f64::is_finite))
        })
    }

    fn search(&mut self, ctx: &egui::Context) {
        self.error = None;
        let command = match self.recipe.list_command(&self.answers) {
            Ok(command) => command,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        self.asked = self.answers.clone();
        let (tx, rx) = channel();
        let (ctx, scripts, id) = (ctx.clone(), self.scripts.clone(), self.id);
        std::thread::spawn(move || {
            let output = script::capture(&command, &scripts, id);
            // The dialog may have been closed meanwhile; that is fine.
            let _ = tx.send(output.and_then(|text| recipe::rows(&text)));
            ctx.request_repaint();
        });
        self.state = State::Loading(rx);
    }

    pub fn show(&mut self, ui: &mut Ui) -> Outcome {
        if let State::Loading(rx) = &self.state
            && let Ok(result) = rx.try_recv()
        {
            self.state = match result {
                Ok(rows) => State::Listed(rows),
                Err(e) => {
                    self.error = Some(e);
                    State::Asking
                }
            };
        }
        let mut outcome = Outcome::Open;
        ui.set_width(520.0);
        ui.label(RichText::new(&self.name).font(display(20.0)));

        let mut search = false;
        for question in &self.recipe.questions {
            ui.label(RichText::new(&question.label).color(theme::MUTED));
            let answer = self.answers.entry(question.variable.clone()).or_default();
            let field = ui.add(
                egui::TextEdit::singleline(answer)
                    .margin(Margin::symmetric(10, 8))
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.focus) {
                field.request_focus();
            }
            search |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        }
        let loading = matches!(self.state, State::Loading(_));
        ui.add_enabled_ui(self.is_ready() && !loading, |ui| {
            let label = if self.recipe.questions.is_empty() {
                "Refresh"
            } else {
                "Search"
            };
            search |= primary_button(ui, icons::SEARCH, label, vec2(130.0, 38.0)).clicked();
        });
        if search && self.is_ready() && !loading {
            self.search(ui.ctx());
        }

        let mut chosen = None;
        match &self.state {
            State::Asking => {}
            State::Loading(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Searching…").color(theme::MUTED));
                });
            }
            State::Listed(rows) if rows.is_empty() => {
                ui.label(RichText::new("Nothing found.").color(theme::MUTED));
            }
            State::Listed(rows) => {
                egui::ScrollArea::vertical()
                    .max_height(330.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for row in rows {
                            if result(ui, row) {
                                chosen = Some(row);
                            }
                        }
                    });
            }
        }
        if let Some(row) = chosen {
            match self.recipe.play_command(&self.asked, row) {
                Ok(command) => outcome = Outcome::Play(command),
                Err(e) => self.error = Some(format!("Could not start {}: {e}.", row.title)),
            }
        }
        if let Some(error) = &self.error {
            ui.add(egui::Label::new(RichText::new(error).color(theme::DANGER)).wrap());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Close").clicked() {
                outcome = Outcome::Close;
            }
        });
        outcome
    }
}

/// One entry with its Play button. Returns whether that was clicked.
fn result(ui: &mut Ui, row: &Row) -> bool {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let size = vec2(ui.available_width(), 38.0);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                let clicked = ui.button("Play").clicked();
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = RichText::new(&row.title).font(semibold(13.5));
                    ui.add(egui::Label::new(title).truncate());
                    if !row.details.is_empty() {
                        let details = RichText::new(&row.details)
                            .font(regular(12.0))
                            .color(theme::MUTED);
                        ui.add(egui::Label::new(details).truncate());
                    }
                });
                clicked
            })
            .inner
        })
        .inner
}
