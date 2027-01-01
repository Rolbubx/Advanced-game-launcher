//! Application state and screens.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2,
    vec2,
};

use crate::achievements::{self, Achievement};
use crate::art::{Art, Shape};
use crate::collections::{self, Editor};
use crate::covers;
use crate::finder::{self, Finder};
use crate::gamepad::{self, Nav};
use crate::icons;
use crate::import::{self, ImportDialog};
use crate::instance::{self, Request};
use crate::library::{self, Exited, Game, Library, Status};
use crate::page::{self, Store};
use crate::picker::{Outcome, Picker};
use crate::process::Handle;
use crate::recipe::Recipe;
use crate::script::Browser;
use crate::stores::Found;
use crate::theme::{self, display, regular, semibold};
use crate::trophies::{self, Trophies};
use crate::update::{self, Release};
use crate::widgets::{self, Action, Running, primary_button};
use crate::{Start, backup, settings, shortcuts, stats, steam};

const GAP: f32 = 20.0;

#[derive(Clone, Copy, PartialEq)]
enum View {
    All,
    Favorites,
    Recent,
    /// One of the user's libraries.
    Library(u64),
    Hidden,
    Stats,
    Achievements,
    Settings,
}

impl View {
    /// The title of a built-in view; libraries carry their own name.
    fn title(self) -> &'static str {
        match self {
            Self::Library(_) => "",
            Self::All => "All games",
            Self::Favorites => "Favorites",
            Self::Recent => "Recently played",
            Self::Hidden => "Hidden",
            Self::Stats => "Statistics",
            Self::Achievements => "Achievements",
            Self::Settings => "Settings",
        }
    }

    fn icon(self) -> char {
        match self {
            Self::All => icons::ALL_GAMES,
            Self::Favorites => icons::FAVORITES,
            Self::Recent => icons::RECENT,
            Self::Hidden => icons::HIDDEN,
            Self::Stats => icons::STATS,
            Self::Achievements => icons::ACHIEVEMENTS,
            Self::Settings => icons::SETTINGS,
            Self::Library(_) => icons::library("folder"),
        }
    }

    /// Whether this view lists `game`. Hidden games only show under Hidden.
    fn contains(self, game: &Game) -> bool {
        match self {
            Self::Hidden => game.hidden,
            _ if game.hidden => false,
            Self::All => true,
            Self::Favorites => game.favorite,
            Self::Recent => game.last_played.is_some(),
            Self::Library(id) => game.libraries.contains(&id),
            Self::Stats | Self::Achievements | Self::Settings => false,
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
    /// With whether the user asked, and so wants to hear the outcome.
    Checking(Receiver<Result<Option<Release>, String>>, bool),
    /// Waiting for the user to accept or decline.
    Offered(Release),
    Installing(Release, Receiver<Result<(), String>>),
}

/// How a game is started.
#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Program,
    /// A web page or the user's own command.
    Command,
    /// Asks something and plays an entry of a list: see `recipe`.
    Search,
}

#[derive(Default)]
struct AddDialog {
    /// The game being edited; `None` when adding one.
    id: Option<u64>,
    kind: Kind,
    name: String,
    path: String,
    command: String,
    recipe: String,
    browser: Browser,
    args: String,
    admin: bool,
    /// Started by its store, so only the name can be edited.
    linked: bool,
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
            kind: if !game.recipe.is_empty() {
                Kind::Search
            } else if !game.command.is_empty() {
                Kind::Command
            } else {
                Kind::Program
            },
            recipe: game.recipe.clone(),
            name: game.name.clone(),
            path: game.path.display().to_string(),
            command: game.command.clone(),
            browser: Browser::from_key(&game.browser),
            args: game.args.clone(),
            admin: game.admin,
            linked: game.is_linked(),
        }
    }

    fn program(&self) -> PathBuf {
        PathBuf::from(self.path.trim().trim_matches('"'))
    }

    fn is_valid(&self) -> bool {
        let runnable = self.linked
            || match self.kind {
                Kind::Program => self.program().is_file(),
                Kind::Command => !self.command.trim().is_empty(),
                Kind::Search => Recipe::parse(&self.recipe).is_ok(),
            };
        runnable && !self.final_name().is_empty()
    }

    /// The typed name, else the one in the recipe.
    fn final_name(&self) -> String {
        let typed = self.name.trim();
        if typed.is_empty() && self.kind == Kind::Search {
            return Recipe::parse(&self.recipe)
                .map(|recipe| recipe.name)
                .unwrap_or_default();
        }
        typed.to_owned()
    }

    fn fields(&mut self, ui: &mut Ui) {
        if self.linked {
            ui.label(
                RichText::new("Its store starts this game, so launch options are set there.")
                    .color(theme::MUTED),
            );
        } else {
            self.launch_fields(ui);
        }
        ui.label(RichText::new("Name").color(theme::MUTED));
        let hint = if self.name.is_empty() {
            self.final_name()
        } else {
            String::new()
        };
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .hint_text(hint)
                .margin(Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY),
        );
        let program = !self.linked && self.kind == Kind::Program;
        if program && !self.path.is_empty() && !self.program().is_file() {
            ui.label(RichText::new("File not found.").color(theme::DANGER));
        }
    }

    fn launch_fields(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.kind, Kind::Program, "Program");
            ui.selectable_value(&mut self.kind, Kind::Command, "Web or command");
            ui.selectable_value(&mut self.kind, Kind::Search, "Search and play");
        });
        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
        if self.kind == Kind::Search {
            ui.label(muted("What to ask, list and run"));
            egui::ScrollArea::vertical()
                .id_salt("recipe")
                .max_height(230.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.recipe)
                            .hint_text(
                                "game_name: My game\n\
                                 game_question: string, game_name\n\n\
                                 return_list: a command that prints a JSON list\n\n\
                                 on_list_play_click: start \"\" \"game://#set-variable:id#\"",
                            )
                            .font(egui::TextStyle::Monospace)
                            .margin(Margin::symmetric(10, 8))
                            .desired_rows(8)
                            .desired_width(f32::INFINITY),
                    );
                });
            if !self.recipe.trim().is_empty()
                && let Err(e) = Recipe::parse(&self.recipe)
            {
                ui.label(RichText::new(format!("Not ready: {e}.")).color(theme::DANGER));
            }
            ui.label(
                muted("Commands run as you, like in a terminal. Only paste ones you trust.")
                    .size(11.5),
            );
        } else if self.kind == Kind::Command {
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
            ui.label(muted("Launch options"));
            ui.add(
                egui::TextEdit::singleline(&mut self.args)
                    .hint_text("-windowed -nointro")
                    .margin(Margin::symmetric(10, 8))
                    .desired_width(f32::INFINITY),
            );
            if cfg!(windows) {
                ui.checkbox(&mut self.admin, "Run as administrator");
            }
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
    /// Games being played, and the threads watching them.
    running: Vec<(u64, Arc<Handle>)>,
    add: Option<AddDialog>,
    removing: Option<u64>,
    picker: Option<Picker>,
    finder: Option<Finder>,
    /// The game whose page is shown instead of the grid.
    page: Option<u64>,
    store: Store,
    trophies: Trophies,
    import: Option<ImportDialog>,
    update: Update,
    /// Set while the first-start desktop question is open; the file that
    /// records the answer.
    welcome: Option<PathBuf>,
    /// Where custom commands are written to be run.
    scripts: PathBuf,
    editor: Option<Editor>,
    deleting_library: Option<u64>,
    /// The game the user is asked about stopping.
    stopping: Option<u64>,
    /// The window was closed while a game runs, and the user is asked.
    closing: bool,
    /// Closing was confirmed.
    quitting: bool,
    /// The window was minimized for a game, and comes back after it.
    tucked_away: bool,
    /// A backup the user is asked about restoring.
    restoring: Option<PathBuf>,
    /// Only games with this status are listed.
    filter: Option<Status>,
    /// Changes that are saved once the user stops typing or dragging.
    unsaved: bool,
    autostart: bool,
    fullscreen: bool,
    minimize_first: bool,
    /// Cards per row when the grid was last drawn.
    columns: usize,
    /// The selection moved and may be out of sight.
    reveal: bool,
    requests: Option<Receiver<Request>>,
    controller: Option<Receiver<Nav>>,
    /// A short message that goes away by itself.
    notice: Option<(String, Instant)>,
    /// Achievements to announce, and since when they are on screen.
    earned: Vec<&'static Achievement>,
    earned_shown: Option<Instant>,
    /// Covers still being downloaded after an import.
    fetching: Vec<(import::CoverResults, usize)>,
    error: Option<String>,
    done_tx: Sender<Exited>,
    done_rx: Receiver<Exited>,
}

impl Launcher {
    pub fn new(ctx: &egui::Context, start: &Start) -> Self {
        let demo = start.demo;
        theme::apply(ctx);
        let (done_tx, done_rx) = channel();
        let mut error = None;
        let (library, file) = if demo {
            (demo_library(), None)
        } else {
            match Library::default_path() {
                Some(file) => match Library::load(&file) {
                    Ok(library) => {
                        let today = library::day_of(library::now()).to_string();
                        if let Err(e) = backup::daily(&file, &today) {
                            error = Some(format!("Could not back up your library: {e}"));
                        }
                        (library, Some(file))
                    }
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
        theme::set_accent(ctx, &library.settings.accent);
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
            finder: None,
            page: None,
            store: Store::new(
                file.as_deref()
                    .and_then(Path::parent)
                    .map(|d| d.join("details")),
            ),
            trophies: Trophies::new(),
            import: None,
            update: Update::Idle,
            welcome: None,
            scripts: file.as_deref().and_then(Path::parent).map_or_else(
                || std::env::temp_dir().join("AdvancedGameLauncher"),
                |d| d.join("scripts"),
            ),
            editor: None,
            deleting_library: None,
            stopping: None,
            closing: false,
            quitting: false,
            tucked_away: false,
            restoring: None,
            filter: None,
            unsaved: false,
            autostart: shortcuts::autostart(),
            fullscreen: false,
            minimize_first: start.minimized,
            columns: 1,
            reveal: false,
            requests: crate::data_dir()
                .filter(|_| !demo)
                .map(|dir| instance::listen(dir, ctx.clone())),
            controller: gamepad::listen(ctx.clone()),
            notice: None,
            earned: Vec::new(),
            earned_shown: None,
            fetching: Vec::new(),
            error,
            done_tx,
            done_rx,
        };
        launcher.add_shortcuts();
        // Also covers what was done before there were achievements.
        launcher.celebrate();
        if !launcher.earned.is_empty() {
            launcher.store_library();
        }
        if !demo {
            update::clean_up();
            if launcher.library.settings.check_updates {
                launcher.check_for_update(ctx, false);
            }
        }
        if let Request::Launch(_) = start.request {
            launcher.handle(start.request, ctx);
        }
        launcher
    }

    fn check_for_update(&mut self, ctx: &egui::Context, asked: bool) {
        if !update::supported() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
            ctx.request_repaint();
        });
        self.update = Update::Checking(rx, asked);
    }

    fn poll_update(&mut self, ctx: &egui::Context) {
        match &self.update {
            Update::Checking(rx, asked) => {
                let (Ok(found), asked) = (rx.try_recv(), *asked) else {
                    return;
                };
                self.update = Update::Idle;
                match found {
                    Ok(Some(release)) => self.update = Update::Offered(release),
                    Ok(None) if asked => self.notify("You have the latest version."),
                    Err(e) if asked => {
                        self.error = Some(format!("Could not look for updates: {e}"));
                    }
                    // Being offline is no reason to bother anyone at startup.
                    Ok(None) | Err(_) => {}
                }
            }
            Update::Installing(_, rx) => match rx.try_recv() {
                Ok(Ok(())) => {
                    self.update = Update::Idle;
                    // The new version is already starting.
                    self.quitting = true;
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
        if self.welcome.is_some()
            || self.add.is_some()
            || self.picker.is_some()
            || self.finder.is_some()
        {
            return;
        }
        let (release, installing) = match &self.update {
            Update::Offered(release) => (release.clone(), false),
            Update::Installing(release, _) => (release.clone(), true),
            Update::Idle | Update::Checking(..) => return,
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

    fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    /// Does what another start of the program asked for.
    fn handle(&mut self, request: Request, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if let Request::Launch(id) = request {
            if self.library.get(id).is_some() {
                self.apply(Action::Play(id), ctx);
            } else {
                self.error = Some("That game is no longer in the launcher.".into());
            }
        }
    }

    fn running(&self, id: u64) -> Option<Running> {
        let (_, handle) = self.running.iter().find(|r| r.0 == id)?;
        Some(Running {
            seconds: handle.seconds(),
            can_stop: handle.can_stop(),
        })
    }

    fn save(&mut self) {
        self.celebrate();
        self.store_library();
    }

    /// Unlocks the achievements that were just earned.
    fn celebrate(&mut self) {
        let earned = achievements::unlock(&mut self.library);
        if !earned.is_empty() {
            self.earned.extend(earned);
            self.earned_shown = None;
        }
    }

    fn store_library(&mut self) {
        self.unsaved = false;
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
            .filter_map(Game::store_key)
            .collect();
        self.import = Some(ImportDialog::new(known));
    }

    fn import_games(&mut self, ctx: &egui::Context, games: &[Found]) {
        let mut added = Vec::new();
        for game in games {
            if let Some(id) = self.library.add_found(game) {
                // Ids can be reused: never inherit old pictures.
                self.clear_cover(id);
                self.file_in_view(id);
                added.push(import::Wanted {
                    id,
                    app_id: game.steam_id,
                    name: game.name.clone(),
                });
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
        let name = dialog.final_name();
        let new = dialog.id.is_none();
        let id = match dialog.id {
            Some(id) => id,
            None => self.library.add(name.clone(), PathBuf::new()),
        };
        let Some(game) = self.library.get_mut(id) else {
            return;
        };
        game.name = name;
        if dialog.linked {
            // Nothing else to change.
        } else if dialog.kind == Kind::Search {
            game.path = PathBuf::new();
            game.command.clear();
            game.browser.clear();
            game.args.clear();
            game.admin = false;
            game.recipe = dialog.recipe.trim().to_owned();
        } else if dialog.kind == Kind::Command {
            game.recipe.clear();
            game.path = PathBuf::new();
            game.command = dialog.command.trim().to_owned();
            game.browser = dialog.browser.key().to_owned();
            game.args.clear();
            game.admin = false;
        } else {
            game.recipe.clear();
            game.path = dialog.program();
            game.command.clear();
            game.browser.clear();
            game.args = dialog.args.trim().to_owned();
            game.admin = dialog.admin;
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
        self.filter = None;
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
            .filter(|g| self.view.contains(g))
            .filter(|g| self.filter.is_none_or(|status| g.status == status))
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
            Action::SetStatus(id, status) => {
                if let Some(game) = self.library.get_mut(id) {
                    game.status = status;
                    self.save();
                }
            }
            Action::ToggleHidden(id) => {
                if let Some(game) = self.library.get_mut(id) {
                    game.hidden = !game.hidden;
                    let text = if game.hidden {
                        format!("{} is now under Hidden.", game.name)
                    } else {
                        format!("{} is visible again.", game.name)
                    };
                    self.notify(text);
                    self.save();
                }
                if self.view == View::Hidden && !self.library.games.iter().any(|g| g.hidden) {
                    self.view = View::All;
                }
            }
            Action::DesktopShortcut(id) => {
                let Some(game) = self.library.get(id) else {
                    return;
                };
                let icon = game.path.is_file().then_some(game.path.as_path());
                match shortcuts::for_game(id, &game.name, icon) {
                    Ok(()) => self.notify(format!("{} is on your desktop.", game.name)),
                    Err(e) => self.error = Some(format!("Could not create the shortcut: {e}")),
                }
            }
            Action::OpenFolder(id) => {
                if let Some(dir) = self.library.get(id).and_then(Game::folder)
                    && let Err(e) = steam::open_folder(dir)
                {
                    self.error = Some(format!("Could not open the folder: {e}"));
                }
            }
            Action::AskStop(id) => self.stopping = Some(id),
            Action::Play(id) => {
                self.selected = Some(id);
                if self.running(id).is_some() {
                    return;
                }
                let Some(game) = self.library.get(id).cloned() else {
                    return;
                };
                if game.recipe.is_empty() {
                    self.launch(&game, ctx);
                    return;
                }
                match Finder::new(ctx, id, &game.name, &game.recipe, &self.scripts) {
                    Ok(finder) => self.finder = Some(finder),
                    Err(e) => self.error = Some(format!("{} needs editing: {e}.", game.name)),
                }
            }
        }
    }

    fn launch(&mut self, game: &Game, ctx: &egui::Context) {
        let wake = ctx.clone();
        let launched = library::launch(game, &self.scripts, self.done_tx.clone(), move || {
            wake.request_repaint()
        });
        match launched {
            Ok(handle) => {
                self.running.push((game.id, handle));
                if self.library.settings.minimize_on_launch && !game.is_web() {
                    self.tucked_away = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                if let Some(game) = self.library.get_mut(game.id) {
                    game.last_played = Some(library::now());
                }
                self.save();
            }
            Err(e) => self.error = Some(format!("Could not start {}: {e}", game.name)),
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
                theme::accent().gamma_multiply(0.5),
                20,
            );
            ui.painter().rect_filled(rect, 11, theme::accent());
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let active = self.view == View::Settings && self.page.is_none();
                let color = if active {
                    theme::accent_hover()
                } else {
                    theme::MUTED
                };
                let gear = RichText::new(icons::SETTINGS)
                    .font(theme::glyph(17.0))
                    .color(color);
                if ui
                    .add(egui::Button::new(gear).frame(false))
                    .on_hover_text("Settings")
                    .clicked()
                {
                    self.show_view(View::Settings);
                }
            });
        });
        ui.add_space(20.0);

        ui.spacing_mut().item_spacing.y = 4.0;
        for view in [
            View::All,
            View::Favorites,
            View::Recent,
            View::Hidden,
            View::Stats,
            View::Achievements,
        ] {
            let n = self
                .library
                .games
                .iter()
                .filter(|g| view.contains(g))
                .count();
            if view == View::Hidden && n == 0 {
                continue;
            }
            let n = (!matches!(view, View::Stats | View::Achievements)).then_some(n);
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
            let import = egui::Button::new("Import games");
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
            let count = games.filter(|g| View::Library(id).contains(g)).count();
            let response = widgets::nav_item(
                ui,
                icons::library(&collection.icon),
                &collection.name,
                Some(count),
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
            .filter(|g| View::Favorites.contains(g))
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
                        .color(theme::accent_hover()),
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
                let label = match self.filter {
                    Some(status) => status.label(),
                    None if self.view == View::Recent => "All statuses",
                    None => self.sort.label(),
                };
                egui::ComboBox::from_id_salt("sort")
                    .selected_text(label)
                    .width(130.0)
                    .height(400.0)
                    .show_ui(ui, |ui| {
                        if self.view != View::Recent {
                            page::note(ui, "Sort by");
                            for sort in [Sort::Name, Sort::Recent, Sort::Playtime] {
                                ui.selectable_value(&mut self.sort, sort, sort.label());
                            }
                        }
                        page::note(ui, "Show");
                        ui.selectable_value(&mut self.filter, None, "All statuses");
                        for status in Status::ALL {
                            ui.selectable_value(&mut self.filter, Some(status), status.label());
                        }
                    });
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

    /// Whether a dialog is open, which then gets the keyboard.
    fn modal_open(&self) -> bool {
        self.add.is_some()
            || self.removing.is_some()
            || self.picker.is_some()
            || self.finder.is_some()
            || self.import.is_some()
            || self.welcome.is_some()
            || !matches!(self.update, Update::Idle | Update::Checking(..))
            || self.editor.is_some()
            || self.deleting_library.is_some()
            || self.stopping.is_some()
            || self.restoring.is_some()
            || self.closing
            || self.store.is_enlarged()
    }

    /// Moves around with the arrow keys or a controller.
    fn navigate(&mut self, ctx: &egui::Context) {
        let mut moves = Vec::new();
        if let Some(rx) = &self.controller {
            let pads: Vec<Nav> = rx.try_iter().collect();
            // A controller in use by a game must not move things here.
            if self.library.settings.controller && ctx.input(|i| i.focused) {
                moves.extend(pads);
            }
        }
        // A focused control handles the keyboard itself.
        if ctx.memory(|m| m.focused()).is_none() {
            moves.extend(gamepad::keys(ctx));
        }
        if self.modal_open() {
            return;
        }
        for nav in moves {
            self.move_by(nav, ctx);
        }
    }

    fn move_by(&mut self, nav: Nav, ctx: &egui::Context) {
        if let Some(id) = self.page {
            match nav {
                Nav::Back => self.page = None,
                Nav::Confirm | Nav::Play => self.apply(Action::Play(id), ctx),
                Nav::Favorite => self.apply(Action::ToggleFavorite(id), ctx),
                _ => {}
            }
            return;
        }
        let visible = self.visible();
        let at = visible.iter().position(|&id| Some(id) == self.selected);
        let chosen = at.map(|i| visible[i]);
        match nav {
            Nav::Left | Nav::Right | Nav::Up | Nav::Down => {
                if let Some(i) = gamepad::step(at, nav, self.columns, visible.len()) {
                    self.selected = Some(visible[i]);
                    self.reveal = true;
                }
            }
            Nav::PreviousView | Nav::NextView => {
                let mut views = vec![View::All, View::Favorites, View::Recent];
                let libraries = self.library.collections.iter();
                views.extend(libraries.map(|c| View::Library(c.id)));
                let at = views.iter().position(|&v| v == self.view).unwrap_or(0);
                let by = if nav == Nav::NextView {
                    1
                } else {
                    views.len() - 1
                };
                self.show_view(views[(at + by) % views.len()]);
            }
            Nav::Back => self.selected = None,
            Nav::Confirm => {
                if let Some(id) = chosen {
                    self.apply(Action::Open(id), ctx);
                }
            }
            Nav::Play => {
                if let Some(id) = chosen {
                    self.apply(Action::Play(id), ctx);
                }
            }
            Nav::Favorite => {
                if let Some(id) = chosen {
                    self.apply(Action::ToggleFavorite(id), ctx);
                }
            }
        }
    }

    /// The row under a game's banner: status, libraries and tools.
    fn game_tools(&mut self, ui: &mut Ui, game: &Game, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            let mut status = game.status;
            egui::ComboBox::from_id_salt("status")
                .selected_text(status.label())
                .width(130.0)
                .show_ui(ui, |ui| {
                    for choice in Status::ALL {
                        ui.selectable_value(&mut status, choice, choice.label());
                    }
                });
            if status != game.status {
                *action = Some(Action::SetStatus(game.id, status));
            }
            if ui.button("Edit game…").clicked() {
                *action = Some(Action::Edit(game.id));
            }
            if cfg!(windows) && ui.button("Desktop shortcut").clicked() {
                *action = Some(Action::DesktopShortcut(game.id));
            }
            if game.folder().is_some() && ui.button("Open folder").clicked() {
                *action = Some(Action::OpenFolder(game.id));
            }
            let hide = if game.hidden { "Unhide" } else { "Hide" };
            if ui.button(hide).clicked() {
                *action = Some(Action::ToggleHidden(game.id));
            }
        });
        if !self.library.collections.is_empty() {
            ui.horizontal_wrapped(|ui| {
                page::note(ui, "Libraries");
                for c in &self.library.collections {
                    let inside = game.libraries.contains(&c.id);
                    if ui.selectable_label(inside, &c.name).clicked() {
                        *action = Some(Action::ToggleLibrary(game.id, c.id));
                    }
                }
            });
        }
        let mut facts = Vec::new();
        if let Some(store) = game.store() {
            facts.push(format!("From {}", store.label()));
        }
        let sessions = self.library.sessions.iter();
        match sessions.filter(|s| s.game == game.id).count() {
            0 => {}
            1 => facts.push("Played once from here".into()),
            n => facts.push(format!("Played {n} times from here")),
        }
        if !facts.is_empty() {
            page::note(ui, &facts.join("  ·  "));
        }
        if let Some(stored) = self.library.get_mut(game.id) {
            let notes = egui::TextEdit::multiline(&mut stored.notes)
                .hint_text("Your notes: where you are, codes, builds…")
                .margin(Margin::symmetric(12, 10))
                .desired_rows(2)
                .desired_width(f32::INFINITY);
            self.unsaved |= ui.add(notes).changed();
        }
    }

    fn game_page(&mut self, ui: &mut Ui, game: &Game) {
        if ui.button("←  Back").clicked() {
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
                    widgets::hero(ui, game, &art, self.running(game.id), &mut action);
                    ui.add_space(14.0);
                    self.game_tools(ui, game, &mut action);
                    ui.add_space(6.0);
                    let app_id = game.steam_id.or_else(|| {
                        let root = self.art.root.as_deref()?;
                        covers::app_id(root, game.id)
                    });
                    if let Some(app_id) = game.steam_id {
                        self.trophies.show_game(ui, app_id);
                    }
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

    /// Which Steam achievements are on screen.
    fn trophies_shown(&self) -> trophies::Shown {
        if let Some(game) = self.page.and_then(|id| self.library.get(id)) {
            return game
                .steam_id
                .map_or(trophies::Shown::Nothing, trophies::Shown::Game);
        }
        if self.view != View::Achievements {
            return trophies::Shown::Nothing;
        }
        let games = self.library.games.iter();
        trophies::Shown::All(games.filter_map(|g| g.steam_id).collect())
    }

    fn content(&mut self, ui: &mut Ui) {
        let shown = self.trophies_shown();
        self.trophies.look_at(ui.ctx(), shown);
        if let Some(game) = self.page.and_then(|id| self.library.get(id)).cloned() {
            self.game_page(ui, &game);
            return;
        }
        if matches!(self.view, View::Stats | View::Achievements | View::Settings) {
            self.plain_page(ui);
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
            theme::accent().gamma_multiply(0.10),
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

    /// The pages that list no games.
    fn plain_page(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(self.view.title()).font(display(28.0)));
        ui.add_space(8.0);
        self.error_banner(ui);
        egui::ScrollArea::vertical()
            .id_salt(self.view.title())
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                let margin = Margin {
                    left: 0,
                    right: 14,
                    top: 0,
                    bottom: 16,
                };
                Frame::new().inner_margin(margin).show(ui, |ui| {
                    if self.view == View::Stats {
                        if let Some(id) = stats::show(ui, &self.library) {
                            self.page = Some(id);
                        }
                        return;
                    }
                    if self.view == View::Achievements {
                        if let Some(id) = self.trophies.show_all(ui, &self.library) {
                            self.page = Some(id);
                        }
                        achievements::show(ui, &self.library);
                        return;
                    }
                    let settings = &mut self.library.settings;
                    if let Some(request) = settings::show(ui, settings, self.autostart) {
                        self.change_settings(request, ui.ctx());
                    }
                });
            });
    }

    fn change_settings(&mut self, request: settings::Request, ctx: &egui::Context) {
        match request {
            settings::Request::Changed => {
                theme::set_accent(ctx, &self.library.settings.accent);
                self.unsaved = true;
            }
            settings::Request::CheckForUpdates => self.check_for_update(ctx, true),
            settings::Request::Autostart(on) => match shortcuts::set_autostart(on) {
                Ok(()) => self.autostart = on,
                Err(e) => self.error = Some(format!("Could not change that: {e}")),
            },
            settings::Request::ExportBackup => {
                let file = rfd::FileDialog::new()
                    .add_filter("Library backup", &["db"])
                    .set_file_name("game-launcher-backup.db")
                    .save_file();
                if let Some(file) = file {
                    match backup::export(&self.library, &file) {
                        Ok(()) => self.notify("Backup saved."),
                        Err(e) => self.error = Some(format!("Could not save the backup: {e}")),
                    }
                }
            }
            settings::Request::RestoreBackup => {
                self.restoring = rfd::FileDialog::new()
                    .add_filter("Library backup", &["db"])
                    .pick_file();
            }
            settings::Request::OpenDataFolder => {
                if let Some(dir) = self.file.as_deref().and_then(Path::parent)
                    && let Err(e) = steam::open_folder(dir)
                {
                    self.error = Some(format!("Could not open the folder: {e}"));
                }
            }
        }
    }

    fn restore(&mut self, ctx: &egui::Context, from: &Path) {
        let Some(file) = &self.file else {
            self.error = Some("Nothing is being saved, so nothing can be restored.".into());
            return;
        };
        match backup::restore(file, from) {
            Ok(library) => {
                // Ids handed out since the backup must still not be reused.
                let next_id = self.library.settings.next_id;
                self.library = library;
                let settings = &mut self.library.settings;
                settings.next_id = settings.next_id.max(next_id);
                theme::set_accent(ctx, &settings.accent);
                self.art = Art::new(self.art.root.take());
                self.show_view(View::All);
                self.save();
                self.notify("Backup restored.");
            }
            Err(e) => self.error = Some(format!("Could not restore the backup: {e}")),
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
            widgets::hero(ui, game, &art, self.running(game.id), action);
            ui.add_space(18.0);
        }
        ui.label(
            RichText::new(match self.view {
                View::All => "All games",
                View::Favorites => "Your favorites",
                View::Recent => "Play history",
                View::Hidden => "Hidden games",
                View::Library(_) | View::Stats | View::Achievements | View::Settings => "Games",
            })
            .font(semibold(16.0)),
        );
        ui.add_space(4.0);

        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        // Stretch the cards so that each row fills the width.
        let available = ui.available_width();
        let columns = ((available + GAP) / (self.library.settings.card_width + GAP))
            .floor()
            .max(1.0);
        self.columns = columns as usize;
        let width = ((available - GAP * (columns - 1.0)) / columns).floor();
        ui.horizontal_wrapped(|ui| {
            for &id in visible {
                if let Some(game) = self.library.get(id) {
                    // Only paint posters that are about to be on screen.
                    let next = Rect::from_min_size(ui.cursor().min, vec2(width, width * 1.6));
                    if self.reveal && self.selected == Some(id) {
                        self.reveal = false;
                        ui.scroll_to_rect(next.expand(GAP), None);
                    }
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
                            self.running(id).is_some(),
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
        let (title, hint) = if self.filter.is_some() {
            ("No match", "No game here has that status.")
        } else if !self.search.trim().is_empty() {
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
                View::Hidden | View::Stats | View::Achievements | View::Settings => {
                    ("Nothing here", "")
                }
            }
        };
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.3).max(20.0));
            ui.label(RichText::new(title).font(display(20.0)));
            ui.label(RichText::new(hint).color(theme::MUTED));
            if self.filter.is_some() {
                if ui.button("Show all statuses").clicked() {
                    self.filter = None;
                }
                return;
            }
            if self.view == View::All && self.search.trim().is_empty() {
                ui.add_space(8.0);
                if primary_button(ui, icons::ADD, "Add game", vec2(160.0, 44.0)).clicked() {
                    self.add = Some(AddDialog::default());
                }
                if ui.button("Import games").clicked() {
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

        if let Some(mut finder) = self.finder.take() {
            let mut outcome = finder::Outcome::Open;
            let modal = egui::Modal::new(egui::Id::unique("finder"))
                .frame(dialog_frame)
                .show(ctx, |ui| outcome = finder.show(ui));
            match outcome {
                finder::Outcome::Play(command) => {
                    if let Some(mut game) = self.library.get(finder.id).cloned() {
                        // Only for this launch; the stored game keeps its recipe.
                        game.command = command;
                        self.launch(&game, ctx);
                    }
                }
                finder::Outcome::Open if !modal.should_close() => self.finder = Some(finder),
                finder::Outcome::Open | finder::Outcome::Close => {}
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

        if let Some(id) = self.stopping {
            let name = self.library.get(id).map_or("", |g| &g.name);
            let title = format!("Stop {name}?");
            let answer = ask(ctx, dialog_frame, &title, "Stop", |ui| {
                page::note(
                    ui,
                    "It is closed at once. Progress you did not save is lost.",
                );
            });
            if let Some(stop) = answer {
                self.stopping = None;
                if stop && let Some((_, handle)) = self.running.iter().find(|r| r.0 == id) {
                    handle.stop();
                }
            }
        }

        if let Some(from) = self.restoring.clone() {
            let title = "Restore this backup?";
            let answer = ask(
                ctx,
                dialog_frame,
                title,
                "Restore",
                settings::restore_warning,
            );
            if let Some(restore) = answer {
                self.restoring = None;
                if restore {
                    self.restore(ctx, &from);
                }
            }
        }

        if self.closing {
            if self.running.is_empty() {
                // The game closed while the question was open.
                self.quit(ctx);
                return;
            }
            let mut answer = None;
            let modal = egui::Modal::new(egui::Id::unique("closing"))
                .frame(dialog_frame)
                .show(ctx, |ui| {
                    ui.set_width(400.0);
                    ui.label(RichText::new("A game is still running").font(display(18.0)));
                    page::note(
                        ui,
                        "Playtime is only counted while the launcher is open. \
                         Minimize it to keep counting.",
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let size = vec2(130.0, 38.0);
                        if primary_button(ui, icons::RECENT, "Minimize", size).clicked() {
                            answer = Some(false);
                        }
                        if ui.button("Close anyway").clicked() {
                            answer = Some(true);
                        }
                    });
                });
            match answer {
                Some(true) => self.quit(ctx),
                Some(false) => {
                    self.closing = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                None if modal.should_close() => self.closing = false,
                None => {}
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

/// A yes-or-no question about something that cannot be undone. `None` while
/// it is open.
fn ask(
    ctx: &egui::Context,
    frame: Frame,
    title: &str,
    yes: &str,
    body: impl FnOnce(&mut Ui),
) -> Option<bool> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique(title))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(title).font(display(18.0)));
            body(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(RichText::new(yes).color(theme::DANGER)).clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
    answer.or_else(|| modal.should_close().then_some(false))
}

impl Launcher {
    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn notice(&mut self, ctx: &egui::Context) {
        const SHOWN: Duration = Duration::from_secs(4);
        let Some((text, since)) = &self.notice else {
            return;
        };
        let Some(left) = SHOWN.checked_sub(since.elapsed()) else {
            self.notice = None;
            return;
        };
        egui::Area::new(egui::Id::unique("notice"))
            .anchor(Align2::CENTER_BOTTOM, vec2(116.0, -24.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::SURFACE_HOVER)
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(18, 12))
                    .show(ui, |ui| ui.label(text));
            });
        ctx.request_repaint_after(left);
    }

    /// Shows what was earned, once the user is looking.
    fn announce(&mut self, ctx: &egui::Context) {
        const SHOWN: Duration = Duration::from_secs(6);
        if self.earned.is_empty() {
            return;
        }
        if self.earned_shown.is_none() && !ctx.input(|i| i.focused) {
            return;
        }
        let since = *self.earned_shown.get_or_insert_with(Instant::now);
        let Some(left) = SHOWN.checked_sub(since.elapsed()) else {
            self.earned.clear();
            self.earned_shown = None;
            return;
        };
        egui::Area::new(egui::Id::unique("achievement"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(egui::Stroke::new(1.0, theme::accent()))
                    .corner_radius(14)
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| achievements::toast(ui, &self.earned));
            });
        ctx.request_repaint_after(left);
    }
}

impl eframe::App for Launcher {
    fn on_exit(&mut self) {
        // Playtime so far of games that outlive the launcher.
        for (id, handle) in std::mem::take(&mut self.running) {
            self.library.record(id, handle.seconds());
            self.unsaved = true;
        }
        if self.unsaved {
            // Achievements wait for the next start, when they can be seen.
            self.store_library();
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(exited) = self.done_rx.try_recv() {
            self.running.retain(|r| r.0 != exited.id);
            if self.stopping == Some(exited.id) {
                self.stopping = None;
            }
            self.library.record(exited.id, exited.seconds);
            self.trophies.refresh();
            self.save();
            if let Some(error) = exited.error {
                let name = self.library.get(exited.id).map_or("", |g| &g.name);
                self.error = Some(format!("Could not start {name}: {error}"));
            }
            if self.tucked_away && self.running.is_empty() {
                self.tucked_away = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            }
        }
        if std::mem::take(&mut self.minimize_first) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        let requests = self.requests.iter().flat_map(Receiver::try_iter);
        for request in requests.collect::<Vec<_>>() {
            self.handle(request, ctx);
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && !self.running.is_empty()
        {
            self.closing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        // Keeps the time on screen of a running game moving.
        if !self.running.is_empty() {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        if self.unsaved && !ctx.text_edit_focused() && !ctx.input(|i| i.pointer.any_down()) {
            self.save();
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
        if ui.input(|i| i.key_pressed(egui::Key::F11)) {
            self.fullscreen = !self.fullscreen;
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        self.navigate(ui.ctx());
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
        self.notice(ui.ctx());
        self.announce(ui.ctx());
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
            game.status = [Status::Playing, Status::None, Status::Completed][i % 3];
            game.last_played = (seconds > 0).then(|| now.saturating_sub(i as u64 * 86_400));
        }
    }
    for (age, minutes) in [
        (0, 75),
        (1, 130),
        (2, 40),
        (4, 95),
        (5, 160),
        (6, 20),
        (9, 110),
        (12, 55),
    ] {
        library.sessions.push(library::Session {
            game: 1,
            started: now.saturating_sub(age * 86_400),
            seconds: minutes * 60,
        });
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
