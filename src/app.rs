//! Application state and screens.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::library::{self, Exited, Game, Library, playtime_label};
use crate::theme::{self, bold, regular};

const MIN_CARD_W: f32 = 150.0;
const GAP: f32 = 18.0;

#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Favorites,
    Recent,
}

impl View {
    fn title(self) -> &'static str {
        match self {
            Self::All => "Library",
            Self::Favorites => "Favorites",
            Self::Recent => "Recently played",
        }
    }
}

enum Action {
    Select(u64),
    Play(u64),
    ToggleFavorite(u64),
    AskRemove(u64),
}

#[derive(Default)]
struct AddDialog {
    name: String,
    path: String,
}

impl AddDialog {
    fn for_path(path: &Path) -> Self {
        Self {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.display().to_string(),
        }
    }
}

pub struct Launcher {
    library: Library,
    /// `None` when changes must not be written (demo mode, unreadable file).
    file: Option<PathBuf>,
    view: View,
    search: String,
    selected: Option<u64>,
    running: Vec<u64>,
    add: Option<AddDialog>,
    removing: Option<u64>,
    error: Option<String>,
    done_tx: Sender<Exited>,
    done_rx: Receiver<Exited>,
}

impl Launcher {
    pub fn new(ctx: &egui::Context, demo: bool) -> Self {
        theme::apply(ctx);
        let (done_tx, done_rx) = channel();
        let mut error = None;
        let (library, file) = if demo {
            (demo_library(), None)
        } else {
            match Library::default_path() {
                Some(file) => match Library::load(&file) {
                    Ok(library) => (library, Some(file)),
                    Err(e) => {
                        error = Some(format!(
                            "Could not read {} ({e}). Changes will not be saved.",
                            file.display()
                        ));
                        (Library::default(), None)
                    }
                },
                None => (Library::default(), None),
            }
        };
        Self {
            library,
            file,
            view: View::All,
            search: String::new(),
            selected: None,
            running: Vec::new(),
            add: None,
            removing: None,
            error,
            done_tx,
            done_rx,
        }
    }

    fn save(&mut self) {
        if let Some(file) = &self.file
            && let Err(e) = self.library.save(file)
        {
            self.error = Some(format!("Could not save your library: {e}"));
        }
    }

    /// Ids shown in the current view, in display order.
    fn visible(&self) -> Vec<u64> {
        let query = self.search.trim().to_lowercase();
        let mut games: Vec<&Game> = self
            .library
            .games
            .iter()
            .filter(|g| match self.view {
                View::All => true,
                View::Favorites => g.favorite,
                View::Recent => g.last_played.is_some(),
            })
            .filter(|g| g.name.to_lowercase().contains(&query))
            .collect();
        match self.view {
            View::Recent => games.sort_by_key(|g| std::cmp::Reverse(g.last_played)),
            _ => games.sort_by_key(|g| g.name.to_lowercase()),
        }
        games.iter().map(|g| g.id).collect()
    }

    /// The selected game, else the most recently played one.
    fn featured(&self, visible: &[u64]) -> Option<Game> {
        self.selected
            .filter(|id| visible.contains(id))
            .or_else(|| {
                visible
                    .iter()
                    .copied()
                    .max_by_key(|&id| self.library.get(id).and_then(|g| g.last_played))
            })
            .and_then(|id| self.library.get(id))
            .cloned()
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Select(id) => self.selected = Some(id),
            Action::ToggleFavorite(id) => {
                if let Some(game) = self.library.get_mut(id) {
                    game.favorite = !game.favorite;
                    self.save();
                }
            }
            Action::AskRemove(id) => self.removing = Some(id),
            Action::Play(id) => {
                self.selected = Some(id);
                if self.running.contains(&id) {
                    return;
                }
                let Some(game) = self.library.get(id) else {
                    return;
                };
                let ctx = ctx.clone();
                match library::launch(game, self.done_tx.clone(), move || ctx.request_repaint()) {
                    Ok(()) => {
                        self.running.push(id);
                        if let Some(game) = self.library.get_mut(id) {
                            game.last_played = Some(library::now());
                        }
                        self.save();
                    }
                    Err(e) => {
                        self.error = Some(format!("Could not start {}: {e}", game.name));
                    }
                }
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(10), theme::ACCENT);
            theme::play_triangle(ui.painter(), rect.center(), 15.0, Color32::WHITE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Advanced").font(bold(15.0)));
                ui.label(
                    RichText::new("GAME LAUNCHER")
                        .font(regular(9.5))
                        .color(theme::MUTED),
                );
            });
        });
        ui.add_space(22.0);

        let count = |view: View| {
            let games = self.library.games.iter();
            match view {
                View::All => games.count(),
                View::Favorites => games.filter(|g| g.favorite).count(),
                View::Recent => games.filter(|g| g.last_played.is_some()).count(),
            }
        };
        let counts = [View::All, View::Favorites, View::Recent].map(|v| (v, count(v)));
        ui.spacing_mut().item_spacing.y = 4.0;
        for (view, n) in counts {
            if nav_item(ui, view.title(), n, self.view == view).clicked() {
                self.view = view;
                self.selected = None;
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            let width = ui.available_width();
            if primary_button(ui, "+  Add game", vec2(width, 42.0)).clicked() {
                self.add = Some(AddDialog::default());
            }
            let total: u64 = self.library.games.iter().map(|g| g.play_seconds).sum();
            if total > 0 {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Total playtime: {}", playtime_label(total)))
                        .font(regular(12.0))
                        .color(theme::MUTED),
                );
            }
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.view.title()).font(bold(26.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search games…")
                        .margin(Margin::symmetric(12, 8))
                        .desired_width(240.0),
                );
            });
        });
        ui.add_space(6.0);

        if let Some(error) = self.error.clone() {
            Frame::new()
                .fill(theme::DANGER.gamma_multiply(0.15))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(error).color(theme::DANGER));
                        if ui.button("Dismiss").clicked() {
                            self.error = None;
                        }
                    });
                });
        }

        let visible = self.visible();
        let mut action = None;
        if visible.is_empty() {
            self.empty_state(ui);
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    if let Some(game) = self.featured(&visible) {
                        hero(ui, &game, self.running.contains(&game.id), &mut action);
                        ui.add_space(14.0);
                    }
                    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                    // Stretch the cards so that each row fills the width.
                    let available = ui.available_width() - 12.0;
                    let columns = ((available + GAP) / (MIN_CARD_W + GAP)).floor().max(1.0);
                    let width = ((available - GAP * (columns - 1.0)) / columns).floor();
                    ui.horizontal_wrapped(|ui| {
                        for &id in &visible {
                            if let Some(game) = self.library.get(id) {
                                card(
                                    ui,
                                    game,
                                    width,
                                    self.selected == Some(id),
                                    self.running.contains(&id),
                                    &mut action,
                                );
                            }
                        }
                    });
                    ui.add_space(12.0);
                });
        }
        if let Some(action) = action {
            self.apply(action, ui.ctx());
        }
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let (title, hint) = if !self.search.trim().is_empty() {
            ("No match", "Try another search.")
        } else {
            match self.view {
                View::All => (
                    "Your library is empty",
                    "Add a game, or drop its .exe onto this window.",
                ),
                View::Favorites => ("No favorites yet", "Click the heart on a game."),
                View::Recent => ("Nothing played yet", "Games you launch show up here."),
            }
        };
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.3).max(20.0));
            ui.label(RichText::new(title).font(bold(20.0)));
            ui.label(RichText::new(hint).color(theme::MUTED));
            if self.view == View::All && self.search.trim().is_empty() {
                ui.add_space(8.0);
                if primary_button(ui, "+  Add game", vec2(160.0, 42.0)).clicked() {
                    self.add = Some(AddDialog::default());
                }
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let dialog_frame = Frame::new()
            .fill(theme::SIDEBAR)
            .stroke(Stroke::new(1.0, theme::SURFACE_HOVER))
            .corner_radius(16)
            .inner_margin(24);

        if let Some(mut dialog) = self.add.take() {
            let mut keep = true;
            let modal = egui::Modal::new(egui::Id::unique("add-game"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.label(RichText::new("Add a game").font(bold(20.0)));
                    ui.label(RichText::new("Executable").color(theme::MUTED));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dialog.path)
                                .hint_text(r"C:\Games\MyGame\game.exe")
                                .margin(Margin::symmetric(10, 8))
                                .desired_width(320.0),
                        );
                        if ui.button("Browse").clicked()
                            && let Some(file) = rfd::FileDialog::new()
                                .add_filter("Programs", &["exe"])
                                .pick_file()
                        {
                            let picked = AddDialog::for_path(&file);
                            dialog.path = picked.path;
                            if dialog.name.trim().is_empty() {
                                dialog.name = picked.name;
                            }
                        }
                    });
                    ui.label(RichText::new("Name").color(theme::MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.name)
                            .margin(Margin::symmetric(10, 8))
                            .desired_width(f32::INFINITY),
                    );
                    let path = PathBuf::from(dialog.path.trim().trim_matches('"'));
                    let valid = !dialog.name.trim().is_empty() && path.is_file();
                    if !dialog.path.is_empty() && !path.is_file() {
                        ui.label(RichText::new("File not found.").color(theme::DANGER));
                    }
                    ui.add_space(6.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(valid, |ui| {
                            if primary_button(ui, "Add to library", vec2(140.0, 36.0)).clicked() {
                                let id = self
                                    .library
                                    .add(dialog.name.trim().to_owned(), path.clone());
                                self.selected = Some(id);
                                self.view = View::All;
                                self.search.clear();
                                self.save();
                                keep = false;
                            }
                        });
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            if keep && !modal.should_close() {
                self.add = Some(dialog);
            }
        }

        if let Some(id) = self.removing {
            let name = self.library.get(id).map_or("", |g| &g.name).to_owned();
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("remove-game"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(RichText::new(format!("Remove {name}?")).font(bold(18.0)));
                    ui.label(
                        RichText::new("Its playtime is lost. The game's files stay on disk.")
                            .color(theme::MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new("Remove").color(theme::DANGER))
                            .clicked()
                        {
                            self.library.remove(id);
                            self.save();
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                });
            if close || modal.should_close() {
                self.removing = None;
            }
        }
    }
}

impl eframe::App for Launcher {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(exited) = self.done_rx.try_recv() {
            self.running.retain(|&id| id != exited.id);
            if let Some(game) = self.library.get_mut(exited.id) {
                game.play_seconds += exited.seconds;
                self.save();
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.add = Some(AddDialog::for_path(&path));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("sidebar")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(220.0)
            .frame(Frame::new().fill(theme::SIDEBAR).inner_margin(16))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG)
                    .inner_margin(Margin::symmetric(28, 20)),
            )
            .show(ui, |ui| self.content(ui));
        self.dialogs(ui.ctx());
    }
}

fn nav_item(ui: &mut Ui, label: &str, count: usize, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 9, theme::ACCENT.gamma_multiply(0.22));
        let bar = Rect::from_min_size(rect.left_top() + vec2(0.0, 9.0), vec2(3.0, 20.0));
        painter.rect_filled(bar, 2, theme::ACCENT_HOVER);
    } else if response.hovered() {
        painter.rect_filled(rect, 9, theme::SURFACE);
    }
    let color = if active { theme::TEXT } else { theme::MUTED };
    painter.text(
        rect.left_center() + vec2(14.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        if active { bold(14.0) } else { regular(14.0) },
        color,
    );
    painter.text(
        rect.right_center() - vec2(12.0, 0.0),
        Align2::RIGHT_CENTER,
        count,
        regular(12.0),
        theme::MUTED,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn primary_button(ui: &mut Ui, label: &str, size: egui::Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if !ui.is_enabled() {
        theme::SURFACE
    } else if response.hovered() {
        theme::ACCENT_HOVER
    } else {
        theme::ACCENT
    };
    ui.painter().rect_filled(rect, 10, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        bold(14.0),
        Color32::WHITE,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Large banner for the featured game.
fn hero(ui: &mut Ui, game: &Game, running: bool, action: &mut Option<Action>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let (light, dark) = theme::cover_colors(&game.name);
    theme::gradient(
        &painter,
        rect,
        [dark, light.lerp_to_gamma(dark, 0.25), dark, dark],
    );
    let orb = pos2(rect.right() - 130.0, rect.top() + 70.0);
    for radius in [170.0, 115.0, 65.0] {
        painter.circle_filled(orb, radius, Color32::from_white_alpha(10));
    }
    // Round the banner's corners by painting the background over them.
    painter.rect_stroke(
        rect.expand(8.0),
        22,
        Stroke::new(8.0, theme::BG),
        StrokeKind::Inside,
    );

    let left = rect.left() + 28.0;
    painter.text(
        pos2(left, rect.top() + 46.0),
        Align2::LEFT_CENTER,
        if game.last_played.is_some() {
            "JUMP BACK IN"
        } else {
            "READY TO PLAY"
        },
        bold(11.0),
        Color32::from_white_alpha(170),
    );
    let text_painter = painter.with_clip_rect(rect.shrink(20.0));
    text_painter.text(
        pos2(left, rect.top() + 88.0),
        Align2::LEFT_CENTER,
        &game.name,
        bold(36.0),
        Color32::WHITE,
    );
    painter.text(
        pos2(left, rect.top() + 126.0),
        Align2::LEFT_CENTER,
        playtime_label(game.play_seconds),
        regular(14.0),
        Color32::from_white_alpha(180),
    );

    let button = Rect::from_min_size(pos2(left, rect.bottom() - 70.0), vec2(150.0, 44.0));
    let response = ui.interact(button, ui.scope_id().with("hero-play"), Sense::click());
    let (fill, ink) = if running {
        (Color32::from_black_alpha(110), Color32::WHITE)
    } else if response.hovered() {
        (Color32::WHITE, theme::BG)
    } else {
        (Color32::from_white_alpha(230), theme::BG)
    };
    painter.rect_filled(button, 12, fill);
    if running {
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            "Running…",
            bold(16.0),
            ink,
        );
    } else {
        theme::play_triangle(&painter, button.center() - vec2(28.0, 0.0), 16.0, ink);
        painter.text(
            button.center() + vec2(12.0, 0.0),
            Align2::CENTER_CENTER,
            "PLAY",
            bold(16.0),
            ink,
        );
    }
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *action = Some(Action::Play(game.id));
    }
}

/// A game tile: cover, name and playtime.
fn card(
    ui: &mut Ui,
    game: &Game,
    width: f32,
    selected: bool,
    running: bool,
    action: &mut Option<Action>,
) {
    let cover_h = (width * 4.0 / 3.0).floor();
    let (rect, response) = ui.allocate_exact_size(vec2(width, cover_h + 44.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let hovered = ui.rect_contains_pointer(rect);
    let lift = ui.ctx().animate_bool(response.id, hovered) * 5.0;
    let cover = Rect::from_min_size(rect.min - vec2(0.0, lift), vec2(width, cover_h));

    theme::cover(ui.painter(), cover, &game.name, 46.0);
    ui.painter().rect_stroke(
        cover.expand(6.0),
        16,
        Stroke::new(6.0, theme::BG),
        StrokeKind::Inside,
    );
    if selected {
        ui.painter().rect_stroke(
            cover,
            10,
            Stroke::new(2.0, theme::ACCENT_HOVER),
            StrokeKind::Outside,
        );
    }

    let text = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    text.text(
        pos2(rect.left() + 2.0, rect.top() + cover_h + 14.0),
        Align2::LEFT_CENTER,
        &game.name,
        bold(14.0),
        theme::TEXT,
    );
    text.text(
        pos2(rect.left() + 2.0, rect.top() + cover_h + 33.0),
        Align2::LEFT_CENTER,
        if running {
            "Running…".to_owned()
        } else {
            playtime_label(game.play_seconds)
        },
        regular(12.0),
        if running {
            theme::ACCENT_HOVER
        } else {
            theme::MUTED
        },
    );

    // Buttons drawn on top of the cover take the click before the card does.
    let mut clicked_button = false;
    if hovered || game.favorite {
        let center = cover.right_top() + vec2(-21.0, 21.0);
        let area = Rect::from_center_size(center, vec2(30.0, 30.0));
        let heart = ui.interact(area, response.id.with("fav"), Sense::click());
        ui.painter()
            .circle_filled(center, 15.0, Color32::from_black_alpha(110));
        let color = if game.favorite {
            theme::DANGER
        } else {
            Color32::WHITE
        };
        theme::heart(ui.painter(), center, 16.0, game.favorite, color);
        if heart.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *action = Some(Action::ToggleFavorite(game.id));
            clicked_button = true;
        }
    }
    if hovered && !running {
        let center = cover.right_bottom() - vec2(28.0, 28.0);
        let area = Rect::from_center_size(center, vec2(40.0, 40.0));
        let play = ui.interact(area, response.id.with("play"), Sense::click());
        let fill = if play.hovered() {
            theme::ACCENT_HOVER
        } else {
            theme::ACCENT
        };
        ui.painter().circle_filled(center, 20.0, fill);
        theme::play_triangle(ui.painter(), center, 16.0, Color32::WHITE);
        if play.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *action = Some(Action::Play(game.id));
            clicked_button = true;
        }
    }

    if !clicked_button {
        if response.double_clicked() {
            *action = Some(Action::Play(game.id));
        } else if response.clicked() {
            *action = Some(Action::Select(game.id));
        }
    }
    response.context_menu(|ui| {
        if ui.button("Play").clicked() {
            *action = Some(Action::Play(game.id));
        }
        let label = if game.favorite {
            "Remove from favorites"
        } else {
            "Add to favorites"
        };
        if ui.button(label).clicked() {
            *action = Some(Action::ToggleFavorite(game.id));
        }
        if ui.button("Remove from library").clicked() {
            *action = Some(Action::AskRemove(game.id));
        }
    });
}

/// Made-up games for `--demo`; nothing is saved.
fn demo_library() -> Library {
    let mut library = Library::default();
    let now = library::now();
    for (i, (name, seconds, favorite)) in [
        ("Starfall Odyssey", 152_000, true),
        ("Neon Drift", 20_500, false),
        ("Hollow Keep", 66_000, true),
        ("Tidebound", 2_400, false),
        ("Circuit Garden", 0, false),
        ("Ember & Ash", 9_800, false),
        ("Polar Signal", 0, false),
        ("Mossvale", 41_000, false),
    ]
    .into_iter()
    .enumerate()
    {
        let id = library.add(name.into(), format!("demo-{i}.exe").into());
        if let Some(game) = library.get_mut(id) {
            game.play_seconds = seconds;
            game.favorite = favorite;
            game.last_played = (seconds > 0).then(|| now.saturating_sub(i as u64 * 86_400));
        }
    }
    library
}
