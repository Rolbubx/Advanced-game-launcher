//! Application state and screens.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{
    self, Align, Align2, Color32, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2,
    vec2,
};

use crate::art::{Art, Shape};
use crate::collections::{self, Editor};
use crate::covers;
use crate::icons;
use crate::import::{self, ImportDialog};
use crate::library::{self, Exited, Game, Library, playtime_label};
use crate::page::{self, Store};
use crate::picker::{Outcome, Picker};
use crate::script::Browser;
use crate::shortcuts;
use crate::steam::Installed;
use crate::theme::{self, display, regular, semibold};
use crate::update::{self, Release};
use crate::widgets::{self, Action, primary_button};

const MIN_CARD_W: f32 = 160.0;
const GAP: f32 = 20.0;

#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Favorites,
    Recent,
    /// One of the user's libraries.
    Library(u64),
}

impl View {
    /// The title of a built-in view; libraries carry their own name.
    fn title(self) -> &'static str {
        match self {
            Self::Library(_) => "",
            Self::All => "All games",
            Self::Favorites => "Favorites",
            Self::Recent => "Recently played",
        }
    }

    fn icon(self) -> char {
        match self {
            Self::All => icons::ALL_GAMES,
            Self::Favorites => icons::FAVORITES,
            Self::Recent => icons::RECENT,
            Self::Library(_) => icons::library("folder"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Name,
    Recent,
    Playtime,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Recent => "Last played",
            Self::Playtime => "Most played",
        }
    }
}

/// Where the self-update stands.
enum Update {
    Idle,
    Checking(Receiver<Option<Release>>),
    /// Waiting for the user to accept or decline.
    Offered(Release),
    Installing(Release, Receiver<Result<(), String>>),
}

#[derive(Default)]
struct AddDialog {
    /// The game being edited; `None` when adding one.
    id: Option<u64>,
    /// A custom command rather than a program file.
    custom: bool,
    name: String,
    path: String,
    command: String,
    browser: Browser,
}

impl AddDialog {
    fn for_path(path: &Path) -> Self {
        Self {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.display().to_string(),
            ..Self::default()
        }
    }

    fn for_game(game: &Game) -> Self {
        Self {
            id: Some(game.id),
            custom: !game.command.is_empty(),
            name: game.name.clone(),
            path: game.path.display().to_string(),
            command: game.command.clone(),
            browser: Browser::from_key(&game.browser),
        }
    }

    fn program(&self) -> PathBuf {
        PathBuf::from(self.path.trim().trim_matches('"'))
    }

    fn is_valid(&self) -> bool {
        let runnable = if self.custom {
            !self.command.trim().is_empty()
        } else {
            self.program().is_file()
        };
        runnable && !self.name.trim().is_empty()
    }

    fn fields(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.custom, false, "Program");
            ui.selectable_value(&mut self.custom, true, "Web or command");
        });
        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
        if self.custom {
            ui.label(muted("Command to launch the game"));
            ui.add(
                egui::TextEdit::multiline(&mut self.command)
                    .hint_text("start https://mygame.com")
                    .font(egui::TextStyle::Monospace)
                    .margin(Margin::symmetric(10, 8))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                ui.label(muted("Browser for web links"));
                egui::ComboBox::from_id_salt("browser")
                    .selected_text(self.browser.label())
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        for browser in Browser::ALL {
                            ui.selectable_value(&mut self.browser, browser, browser.label());
                        }
                    });
            });
            ui.label(
                muted("Commands run as you, like in a terminal. Only paste ones you trust.")
                    .size(11.5),
            );
        } else {
            ui.label(muted("Executable"));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text(r"C:\Games\MyGame\game.exe")
                        .margin(Margin::symmetric(10, 8))
                        .desired_width(320.0),
                );
                if ui.button("Browse").clicked()
                    && let Some(file) = rfd::FileDialog::new()
                        .add_filter("Programs", &["exe"])
                        .pick_file()
                {
                    let picked = Self::for_path(&file);
                    self.path = picked.path;
                    if self.name.trim().is_empty() {
                        self.name = picked.name;
                    }
                }
            });
        }
        ui.label(muted("Name"));
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .margin(Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY),
        );
        if !self.custom && !self.path.is_empty() && !self.program().is_file() {
            ui.label(RichText::new("File not found.").color(theme::DANGER));
        }
    }
}

pub struct Launcher {
    library: Library,
    /// `None` when changes must not be written (demo mode, unreadable file).
    file: Option<PathBuf>,
    view: View,
    sort: Sort,
    art: Art,
    search: String,
    selected: Option<u64>,
    running: Vec<u64>,
    add: Option<AddDialog>,
    removing: Option<u64>,
    picker: Option<Picker>,
    /// The game whose page is shown instead of the grid.
    page: Option<u64>,
    store: Store,
    import: Option<ImportDialog>,
    update: Update,
    /// Set while the first-start desktop question is open; the file that
    /// records the answer.
    welcome: Option<PathBuf>,
    /// Where custom commands are written to be run.
    scripts: PathBuf,
    editor: Option<Editor>,
    deleting_library: Option<u64>,
    /// Covers still being downloaded after an import.
    fetching: Vec<(import::CoverResults, usize)>,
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
        let mut launcher = Self {
            library,
            file: file.clone(),
            view: View::All,
            sort: Sort::Name,
            art: Art::new(
                file.as_deref()
                    .and_then(Path::parent)
                    .map(|d| d.join("covers")),
            ),
            search: String::new(),
            selected: None,
            running: Vec::new(),
            add: None,
            removing: None,
            picker: None,
            page: None,
            store: Store::new(
                file.as_deref()
                    .and_then(Path::parent)
                    .map(|d| d.join("details")),
            ),
            import: None,
            update: Update::Idle,
            welcome: None,
            scripts: file.as_deref().and_then(Path::parent).map_or_else(
                || std::env::temp_dir().join("AdvancedGameLauncher"),
                |d| d.join("scripts"),
            ),
            editor: None,
            deleting_library: None,
            fetching: Vec::new(),
            error,
            done_tx,
            done_rx,
        };
        launcher.add_shortcuts();
        if !demo {
            launcher.check_for_update(ctx);
        }
        launcher
    }

    fn check_for_update(&mut self, ctx: &egui::Context) {
        if !update::supported() {
            return;
        }
        update::clean_up();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Being offline is no reason to bother anyone at startup.
            let _ = tx.send(update::check().ok().flatten());
            ctx.request_repaint();
        });
        self.update = Update::Checking(rx);
    }

    fn poll_update(&mut self, ctx: &egui::Context) {
        match &self.update {
            Update::Checking(rx) => {
                if let Ok(found) = rx.try_recv() {
                    self.update = found.map_or(Update::Idle, Update::Offered);
                }
            }
            Update::Installing(_, rx) => match rx.try_recv() {
                Ok(Ok(())) => {
                    self.update = Update::Idle;
                    // The new version is already starting.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Ok(Err(e)) => {
                    self.update = Update::Idle;
                    self.error = Some(format!("The update failed: {e}"));
                }
                Err(_) => {}
            },
            Update::Idle | Update::Offered(_) => {}
        }
    }

    fn update_dialog(&mut self, ctx: &egui::Context, frame: Frame) {
        // One question at a time.
        if self.welcome.is_some() || self.add.is_some() || self.picker.is_some() {
            return;
        }
        let (release, installing) = match &self.update {
            Update::Offered(release) => (release.clone(), false),
            Update::Installing(release, _) => (release.clone(), true),
            Update::Idle | Update::Checking(_) => return,
        };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("update"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new("Update available").font(display(20.0)));
                ui.label(format!(
                    "Version {} is out. You have {}.",
                    release.version,
                    update::CURRENT
                ));
                ui.add_space(6.0);
                if installing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Downloading. The launcher will restart.");
                    });
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = vec2(150.0, 38.0);
                    if primary_button(ui, icons::IMPORT, "Update now", size).clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Later").clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => {
                let (tx, rx) = channel();
                let (ctx, wanted) = (ctx.clone(), release.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(update::install(&wanted));
                    ctx.request_repaint();
                });
                self.update = Update::Installing(release, rx);
            }
            Some(false) => self.update = Update::Idle,
            None => {}
        }
    }

    fn add_shortcuts(&mut self) {
        let Some(dir) = self.file.as_deref().and_then(Path::parent) else {
            return;
        };
        let marker = dir.join("shortcuts-offered");
        let first = std::fs::create_dir_all(dir)
            .map_err(|e| e.to_string())
            .and_then(|()| shortcuts::on_start(&marker));
        match first {
            Ok(true) => self.welcome = Some(marker),
            Ok(false) => {}
            Err(e) => self.error = Some(format!("Could not add to the Start menu: {e}")),
        }
    }

    fn save(&mut self) {
        if let Some(file) = &self.file
            && let Err(e) = self.library.save(file)
        {
            self.error = Some(format!("Could not save your library: {e}"));
        }
    }

    fn choose_cover(&mut self, ctx: &egui::Context, id: u64) {
        if self.art.root.is_none() {
            self.error = Some("Covers cannot be changed while nothing is being saved.".into());
        } else if let Some(game) = self.library.get(id) {
            self.picker = Some(Picker::new(ctx, id, &game.name));
        }
    }

    /// Deletes a game's stored pictures and textures.
    fn clear_cover(&mut self, id: u64) {
        if let Some(root) = &self.art.root
            && let Err(e) = covers::remove(root, id)
        {
            self.error = Some(format!("Could not delete the old cover: {e}"));
        }
        self.art.forget(id);
    }

    fn open_import(&mut self) {
        let known = self
            .library
            .games
            .iter()
            .filter_map(|g| g.steam_id)
            .collect();
        self.import = Some(ImportDialog::new(known));
    }

    fn import_games(&mut self, ctx: &egui::Context, games: &[Installed]) {
        let mut added = Vec::new();
        for game in games {
            if let Some(id) = self.library.add_steam(game) {
                // Ids can be reused: never inherit old pictures.
                self.clear_cover(id);
                self.file_in_view(id);
                added.push((id, game.app_id));
            }
        }
        self.save();
        self.leave_filtered_view();
        self.page = None;
        self.search.clear();
        if let Some(root) = &self.art.root
            && !added.is_empty()
        {
            let count = added.len();
            self.fetching
                .push((import::fetch_covers(ctx, root.clone(), added), count));
        }
    }

    fn receive_covers(&mut self) {
        let mut finished = Vec::new();
        for (rx, left) in &mut self.fetching {
            while let Ok(result) = rx.try_recv() {
                *left = left.saturating_sub(1);
                finished.push(result);
            }
        }
        self.fetching.retain(|(_, left)| *left > 0);
        for (id, result) in finished {
            if self.library.get(id).is_none() {
                // Removed while its cover was on the way.
                self.clear_cover(id);
                continue;
            }
            match result {
                Ok(()) => self.art.forget(id),
                Err(e) => {
                    self.error = Some(format!(
                        "Some covers could not be downloaded ({e}). Right-click a game to retry."
                    ));
                }
            }
        }
    }

    /// Saves the add or edit dialog.
    fn submit(&mut self, ctx: &egui::Context, dialog: &AddDialog) {
        let name = dialog.name.trim().to_owned();
        let new = dialog.id.is_none();
        let id = match dialog.id {
            Some(id) => id,
            None => self.library.add(name.clone(), PathBuf::new()),
        };
        let Some(game) = self.library.get_mut(id) else {
            return;
        };
        game.name = name;
        if dialog.custom {
            game.path = PathBuf::new();
            game.command = dialog.command.trim().to_owned();
            game.browser = dialog.browser.key().to_owned();
        } else {
            game.path = dialog.program();
            game.command.clear();
            game.browser.clear();
        }
        if new {
            self.file_in_view(id);
            self.selected = Some(id);
            self.leave_filtered_view();
            self.page = None;
            self.search.clear();
        }
        self.save();
        // Generated art and titles depend on the name.
        self.art.forget(id);
        if new {
            // Ids can be reused: never inherit old pictures.
            self.clear_cover(id);
            if self.art.root.is_some() {
                self.choose_cover(ctx, id);
            }
        }
    }

    /// Puts a new game in the library being looked at, if one is.
    fn file_in_view(&mut self, id: u64) {
        if let View::Library(library) = self.view
            && let Some(game) = self.library.get_mut(id)
        {
            game.libraries.insert(library);
        }
    }

    /// Goes where newly added games can be seen.
    fn leave_filtered_view(&mut self) {
        if !matches!(self.view, View::Library(_)) {
            self.view = View::All;
        }
    }

    fn edit_library(&mut self, id: u64) {
        if let Some(collection) = self.library.collection(id) {
            self.editor = Some(Editor::edit(&self.library, collection));
        }
    }

    fn show_view(&mut self, view: View) {
        self.view = view;
        self.selected = None;
        self.page = None;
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
                View::Library(id) => g.libraries.contains(&id),
            })
            .filter(|g| g.name.to_lowercase().contains(&query))
            .collect();
        games.sort_by_key(|g| g.name.to_lowercase());
        match (self.view, self.sort) {
            (View::Recent, _) | (_, Sort::Recent) => {
                games.sort_by_key(|g| Reverse(g.last_played));
            }
            (_, Sort::Playtime) => games.sort_by_key(|g| Reverse(g.play_seconds)),
            (_, Sort::Name) => {}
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
            Action::Open(id) => {
                self.selected = Some(id);
                self.page = Some(id);
            }
            Action::ToggleFavorite(id) => {
                if let Some(game) = self.library.get_mut(id) {
                    game.favorite = !game.favorite;
                    self.save();
                }
            }
            Action::AskRemove(id) => self.removing = Some(id),
            Action::ChooseCover(id) => self.choose_cover(ctx, id),
            Action::ToggleLibrary(id, library) => {
                if let Some(game) = self.library.get_mut(id) {
                    if !game.libraries.remove(&library) {
                        game.libraries.insert(library);
                    }
                    self.save();
                }
            }
            Action::Edit(id) => {
                self.add = self.library.get(id).map(AddDialog::for_game);
            }
            Action::Play(id) => {
                self.selected = Some(id);
                if self.running.contains(&id) {
                    return;
                }
                let Some(game) = self.library.get(id) else {
                    return;
                };
                let ctx = ctx.clone();
                match library::launch(game, &self.scripts, self.done_tx.clone(), move || {
                    ctx.request_repaint()
                }) {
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
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            theme::shadow(
                ui.painter(),
                rect,
                11,
                theme::ACCENT.gamma_multiply(0.5),
                20,
            );
            ui.painter().rect_filled(rect, 11, theme::ACCENT);
            theme::play_shape(
                ui.painter(),
                rect.center() + vec2(1.0, 0.0),
                15.0,
                Color32::WHITE,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Advanced").font(display(16.0)));
                ui.label(
                    RichText::new("GAME LAUNCHER")
                        .font(semibold(9.0))
                        .color(theme::MUTED),
                );
            });
        });
        ui.add_space(20.0);

        let count = |view: View| {
            let games = self.library.games.iter();
            match view {
                View::All => games.count(),
                View::Favorites => games.filter(|g| g.favorite).count(),
                View::Recent => games.filter(|g| g.last_played.is_some()).count(),
                View::Library(id) => games.filter(|g| g.libraries.contains(&id)).count(),
            }
        };
        let counts = [View::All, View::Favorites, View::Recent].map(|v| (v, count(v)));
        ui.spacing_mut().item_spacing.y = 4.0;
        for (view, n) in counts {
            let active = self.view == view;
            if widgets::nav_item(ui, view.icon(), view.title(), n, active).clicked() {
                self.show_view(view);
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let width = ui.available_width();
            ui.add_space(4.0);
            if primary_button(ui, icons::ADD, "Add game", vec2(width, 44.0)).clicked() {
                self.add = Some(AddDialog::default());
            }
            let import = egui::Button::new("Import from Steam");
            if ui.add_sized(vec2(width, 40.0), import).clicked() {
                self.open_import();
            }
            let left: usize = self.fetching.iter().map(|f| f.1).sum();
            if left > 0 {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(format!("Getting covers, {left} left"))
                            .font(regular(12.0))
                            .color(theme::MUTED),
                    );
                });
            }
            let total: u64 = self.library.games.iter().map(|g| g.play_seconds).sum();
            if total > 0 {
                ui.add_space(10.0);
                let (rect, _) = ui.allocate_exact_size(vec2(width, 62.0), Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, 12, theme::SURFACE);
                painter.text(
                    rect.min + vec2(14.0, 12.0),
                    Align2::LEFT_TOP,
                    "TOTAL PLAYTIME",
                    semibold(9.5),
                    theme::MUTED,
                );
                painter.text(
                    rect.min + vec2(14.0, 28.0),
                    Align2::LEFT_TOP,
                    playtime_label(total),
                    display(20.0),
                    theme::TEXT,
                );
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    self.library_list(ui);
                    self.shortcuts(ui);
                });
            });
        });
    }

    /// The user's libraries, with a button to make one.
    fn library_list(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("LIBRARIES")
                    .font(semibold(9.5))
                    .color(theme::MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let add = RichText::new(icons::ADD).font(theme::glyph(15.0));
                if ui
                    .add(egui::Button::new(add).frame(false))
                    .on_hover_text("New library")
                    .clicked()
                {
                    self.editor = Some(Editor::create());
                }
            });
        });
        if self.library.collections.is_empty() {
            ui.label(
                RichText::new("Make one with the + button.")
                    .font(regular(12.0))
                    .color(theme::MUTED),
            );
        }
        for collection in self.library.collections.clone() {
            let id = collection.id;
            let games = self.library.games.iter();
            let count = games.filter(|g| g.libraries.contains(&id)).count();
            let response = widgets::nav_item(
                ui,
                icons::library(&collection.icon),
                &collection.name,
                count,
                self.view == View::Library(id),
            );
            if response.clicked() {
                self.show_view(View::Library(id));
            }
            response.context_menu(|ui| {
                if ui.button("Edit library…").clicked() {
                    self.edit_library(id);
                }
                if ui.button("Delete library").clicked() {
                    self.deleting_library = Some(id);
                }
            });
        }
    }

    /// Quick access to favorite games, in whatever room the sidebar has left.
    fn shortcuts(&mut self, ui: &mut Ui) {
        let mut favorites: Vec<Game> = self
            .library
            .games
            .iter()
            .filter(|g| g.favorite)
            .cloned()
            .collect();
        if favorites.is_empty() {
            return;
        }
        favorites.sort_by_key(|g| g.name.to_lowercase());
        ui.add_space(14.0);
        ui.label(
            RichText::new("PINNED")
                .font(semibold(9.5))
                .color(theme::MUTED),
        );
        for game in favorites {
            let art = self.art.cover(ui.ctx(), game.id, &game.name, Shape::Card);
            let active = self.selected == Some(game.id);
            if widgets::shortcut(ui, &game, &art, active).clicked() {
                self.view = View::All;
                self.selected = Some(game.id);
                self.page = Some(game.id);
                self.search.clear();
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, shown: usize) {
        ui.horizontal(|ui| {
            let library = match self.view {
                View::Library(id) => self.library.collection(id).cloned(),
                _ => None,
            };
            if let Some(library) = &library {
                let symbol = icons::library(&library.icon).to_string();
                ui.label(
                    RichText::new(symbol)
                        .font(theme::glyph(26.0))
                        .color(theme::ACCENT_HOVER),
                );
            }
            let title = library.as_ref().map_or(self.view.title(), |l| &l.name);
            ui.label(RichText::new(title).font(display(28.0)));
            ui.label(
                RichText::new(match shown {
                    1 => "1 game".to_owned(),
                    n => format!("{n} games"),
                })
                .font(regular(13.0))
                .color(theme::MUTED),
            );
            if let Some(library) = &library {
                let edit = RichText::new(icons::EDIT).font(theme::glyph(15.0));
                if ui.button(edit).on_hover_text("Edit library").clicked() {
                    self.edit_library(library.id);
                }
                let delete = RichText::new(icons::DELETE).font(theme::glyph(15.0));
                if ui.button(delete).on_hover_text("Delete library").clicked() {
                    self.deleting_library = Some(library.id);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.view != View::Recent {
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(self.sort.label())
                        .width(130.0)
                        .show_ui(ui, |ui| {
                            for sort in [Sort::Name, Sort::Recent, Sort::Playtime] {
                                ui.selectable_value(&mut self.sort, sort, sort.label());
                            }
                        });
                }
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search games")
                        .margin(Margin {
                            left: 34,
                            right: 12,
                            top: 9,
                            bottom: 9,
                        })
                        .desired_width(if library.is_some() { 140.0 } else { 220.0 }),
                );
                theme::icon(
                    ui.painter(),
                    icons::SEARCH,
                    pos2(search.rect.left() + 18.0, search.rect.center().y),
                    13.0,
                    theme::MUTED,
                );
            });
        });
    }

    fn game_page(&mut self, ui: &mut Ui, game: &Game) {
        let modal_open = self.add.is_some()
            || self.removing.is_some()
            || self.picker.is_some()
            || self.import.is_some()
            || self.welcome.is_some()
            || !matches!(self.update, Update::Idle | Update::Checking(_))
            || self.editor.is_some()
            || self.deleting_library.is_some();
        let escape = !modal_open && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if ui.button("←  Back").clicked() || escape {
            self.page = None;
        }
        ui.add_space(4.0);
        self.error_banner(ui);

        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("page", game.id))
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                let margin = Margin {
                    left: 6,
                    right: 14,
                    top: 6,
                    bottom: 16,
                };
                Frame::new().inner_margin(margin).show(ui, |ui| {
                    let art = self.art.cover(ui.ctx(), game.id, &game.name, Shape::Hero);
                    let running = self.running.contains(&game.id);
                    widgets::hero(ui, game, &art, running, &mut action);
                    ui.add_space(14.0);
                    ui.horizontal_wrapped(|ui| {
                        if !self.library.collections.is_empty() {
                            page::note(ui, "Libraries");
                            for c in &self.library.collections {
                                let inside = game.libraries.contains(&c.id);
                                if ui.selectable_label(inside, &c.name).clicked() {
                                    action = Some(Action::ToggleLibrary(game.id, c.id));
                                }
                            }
                        }
                        if game.steam_id.is_none() && ui.button("Edit game…").clicked() {
                            action = Some(Action::Edit(game.id));
                        }
                    });
                    let app_id = game.steam_id.or_else(|| {
                        let root = self.art.root.as_deref()?;
                        covers::app_id(root, game.id)
                    });
                    match app_id {
                        Some(app_id) => self.store.show(ui, app_id),
                        None => {
                            page::note(ui, "No store information for this game yet.");
                            if ui.button("Find it on Steam…").clicked() {
                                action = Some(Action::ChooseCover(game.id));
                            }
                        }
                    }
                });
            });
        if let Some(action) = action {
            self.apply(action, ui.ctx());
        }
    }

    fn error_banner(&mut self, ui: &mut Ui) {
        let Some(error) = self.error.clone() else {
            return;
        };
        Frame::new()
            .fill(theme::DANGER.gamma_multiply(0.15))
            .corner_radius(10)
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

    fn content(&mut self, ui: &mut Ui) {
        if let Some(game) = self.page.and_then(|id| self.library.get(id)).cloned() {
            self.game_page(ui, &game);
            return;
        }
        let visible = self.visible();
        let featured = self.featured(&visible);

        // A wash of light behind the page.
        let area = ui.max_rect();
        theme::glow(
            ui.painter(),
            pos2(area.right() - area.width() * 0.2, area.top()),
            area.width() * 0.55,
            theme::ACCENT.gamma_multiply(0.10),
        );

        self.header(ui, visible.len());
        ui.add_space(8.0);

        self.error_banner(ui);

        let mut action = None;
        if visible.is_empty() {
            self.empty_state(ui);
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    // Room for shadows and the scroll bar.
                    let margin = Margin {
                        left: 6,
                        right: 14,
                        top: 6,
                        bottom: 16,
                    };
                    Frame::new().inner_margin(margin).show(ui, |ui| {
                        self.grid(ui, &visible, featured.as_ref(), &mut action);
                    });
                });
        }
        if let Some(action) = action {
            self.apply(action, ui.ctx());
        }
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        visible: &[u64],
        featured: Option<&Game>,
        action: &mut Option<Action>,
    ) {
        if let Some(game) = featured {
            let art = self.art.cover(ui.ctx(), game.id, &game.name, Shape::Hero);
            let running = self.running.contains(&game.id);
            widgets::hero(ui, game, &art, running, action);
            ui.add_space(18.0);
        }
        ui.label(
            RichText::new(match self.view {
                View::All => "All games",
                View::Favorites => "Your favorites",
                View::Recent => "Play history",
                View::Library(_) => "Games",
            })
            .font(semibold(16.0)),
        );
        ui.add_space(4.0);

        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        // Stretch the cards so that each row fills the width.
        let available = ui.available_width();
        let columns = ((available + GAP) / (MIN_CARD_W + GAP)).floor().max(1.0);
        let width = ((available - GAP * (columns - 1.0)) / columns).floor();
        ui.horizontal_wrapped(|ui| {
            for &id in visible {
                if let Some(game) = self.library.get(id) {
                    // Only paint posters that are about to be on screen.
                    let next = Rect::from_min_size(ui.cursor().min, vec2(width, width * 1.6));
                    let art = ui
                        .is_rect_visible(next)
                        .then(|| self.art.cover(ui.ctx(), id, &game.name, Shape::Card));
                    match art {
                        Some(art) => widgets::card(
                            ui,
                            game,
                            &art,
                            width,
                            self.selected == Some(id),
                            self.running.contains(&id),
                            &self.library.collections,
                            action,
                        ),
                        None => {
                            let height = (width * 1.5).floor() + widgets::CARD_CAPTION;
                            ui.allocate_exact_size(vec2(width, height), Sense::hover());
                        }
                    }
                }
            }
        });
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
                View::Library(_) => ("This library is empty", "Pick the games it should hold."),
            }
        };
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.3).max(20.0));
            ui.label(RichText::new(title).font(display(20.0)));
            ui.label(RichText::new(hint).color(theme::MUTED));
            if self.view == View::All && self.search.trim().is_empty() {
                ui.add_space(8.0);
                if primary_button(ui, icons::ADD, "Add game", vec2(160.0, 44.0)).clicked() {
                    self.add = Some(AddDialog::default());
                }
                if ui.button("Import from Steam").clicked() {
                    self.open_import();
                }
            }
            if let View::Library(id) = self.view
                && self.search.trim().is_empty()
            {
                ui.add_space(8.0);
                if primary_button(ui, icons::ADD, "Choose games", vec2(170.0, 44.0)).clicked() {
                    self.edit_library(id);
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

        self.update_dialog(ctx, dialog_frame);

        if let Some(marker) = self.welcome.clone() {
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("welcome"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(RichText::new("Welcome!").font(display(20.0)));
                    ui.label("The launcher is now in your Start menu.");
                    ui.label("Do you want a shortcut on the desktop too?");
                    ui.add_space(6.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let size = vec2(170.0, 38.0);
                        if primary_button(ui, icons::ADD, "Add to desktop", size).clicked() {
                            answer = Some(true);
                        }
                        if ui.button("No thanks").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            if let Some(add_to_desktop) = answer {
                self.welcome = None;
                if let Err(e) = shortcuts::finish(&marker, add_to_desktop) {
                    self.error = Some(format!("Could not create the desktop shortcut: {e}"));
                }
            }
        }

        if let Some(mut dialog) = self.add.take() {
            let mut keep = true;
            let modal = egui::Modal::new(egui::Id::unique("add-game"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(420.0);
                    let (title, button) = match dialog.id {
                        Some(_) => ("Edit game", "Save"),
                        None => ("Add a game", "Add game"),
                    };
                    ui.label(RichText::new(title).font(display(20.0)));
                    dialog.fields(ui);
                    ui.add_space(6.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(dialog.is_valid(), |ui| {
                            if primary_button(ui, icons::ADD, button, vec2(140.0, 38.0)).clicked() {
                                self.submit(ui.ctx(), &dialog);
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

        if let Some(mut editor) = self.editor.take() {
            let mut outcome = collections::Outcome::Open;
            let modal = egui::Modal::new(egui::Id::unique("library"))
                .frame(dialog_frame)
                .show(ctx, |ui| outcome = editor.show(ui, &mut self.library));
            match outcome {
                collections::Outcome::Saved(id) => {
                    self.save();
                    self.search.clear();
                    self.show_view(View::Library(id));
                }
                collections::Outcome::Open if !modal.should_close() => self.editor = Some(editor),
                collections::Outcome::Open | collections::Outcome::Close => {}
            }
        }

        if let Some(id) = self.deleting_library {
            let name = self
                .library
                .collection(id)
                .map_or("", |c| &c.name)
                .to_owned();
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("delete-library"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        RichText::new(format!("Delete the library {name}?")).font(display(18.0)),
                    );
                    ui.label(
                        RichText::new("Its games stay in the launcher, under All games.")
                            .color(theme::MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new("Delete").color(theme::DANGER))
                            .clicked()
                        {
                            self.library.remove_collection(id);
                            self.save();
                            if self.view == View::Library(id) {
                                self.show_view(View::All);
                            }
                            close = true;
                        }
                        close |= ui.button("Cancel").clicked();
                    });
                });
            if close || modal.should_close() {
                self.deleting_library = None;
            }
        }

        if let Some(mut dialog) = self.import.take() {
            let mut outcome = import::Outcome::Open;
            let modal = egui::Modal::new(egui::Id::unique("import"))
                .frame(dialog_frame)
                .show(ctx, |ui| outcome = dialog.show(ui));
            match outcome {
                import::Outcome::Import(games) => self.import_games(ctx, &games),
                import::Outcome::Open if !modal.should_close() => self.import = Some(dialog),
                import::Outcome::Open | import::Outcome::Close => {}
            }
        }

        if let Some(mut picker) = self.picker.take()
            && let Some(root) = self.art.root.clone()
        {
            let mut outcome = Outcome::Open;
            let modal = egui::Modal::new(egui::Id::unique("cover"))
                .frame(dialog_frame)
                .show(ctx, |ui| outcome = picker.show(ui, &root));
            let dropped =
                ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
            if let Some(path) = dropped {
                outcome = picker.use_picture(&root, &path);
            }
            match outcome {
                Outcome::Changed => self.art.forget(picker.id),
                Outcome::Open if !modal.should_close() => self.picker = Some(picker),
                Outcome::Open | Outcome::Close => {}
            }
        }

        if let Some(id) = self.removing {
            let name = self.library.get(id).map_or("", |g| &g.name).to_owned();
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("remove-game"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(RichText::new(format!("Remove {name}?")).font(display(18.0)));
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
                            self.clear_cover(id);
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
        self.receive_covers();
        self.poll_update(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        // While the cover dialog is open, a dropped file is a picture for it.
        if self.picker.is_none()
            && let Some(path) = dropped
        {
            self.add = Some(AddDialog::for_path(&path));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("sidebar")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(232.0)
            .frame(Frame::new().fill(theme::SIDEBAR).inner_margin(16))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin {
                left: 26,
                right: 14,
                top: 20,
                bottom: 0,
            }))
            .show(ui, |ui| self.content(ui));
        self.dialogs(ui.ctx());
    }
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
    for (name, icon, members) in [
        ("Adventures", "swords", [1, 3, 8]),
        ("Arcade", "joystick", [2, 5, 7]),
    ] {
        let id = library.put_collection(None, name.into(), icon.into());
        library.set_members(id, &members.into());
    }
    library
}
