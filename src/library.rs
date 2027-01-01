//! Game list: data model, persistence and process launching.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDate};
use serde::Deserialize;

use crate::db;
use crate::process::{self, Handle};
use crate::script::{self, Browser, Started};
use crate::settings::Settings;
use crate::steam;
use crate::stores::{self, Found, Store};

/// How far the player is with a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    None,
    Backlog,
    Playing,
    Completed,
    Dropped,
}

impl Status {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Backlog,
        Self::Playing,
        Self::Completed,
        Self::Dropped,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "No status",
            Self::Backlog => "Want to play",
            Self::Playing => "Playing",
            Self::Completed => "Completed",
            Self::Dropped => "Dropped",
        }
    }

    /// The stored name.
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Backlog => "backlog",
            Self::Playing => "playing",
            Self::Completed => "completed",
            Self::Dropped => "dropped",
        }
    }

    pub fn from_key(key: &str) -> Self {
        let found = Self::ALL.into_iter().find(|s| s.key() == key);
        found.unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Game {
    pub id: u64,
    pub name: String,
    /// The program to run; empty for Steam games.
    pub path: PathBuf,
    /// Set for games imported from Steam, which are started through it.
    #[serde(default)]
    pub steam_id: Option<u64>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub play_seconds: u64,
    /// Unix timestamp of the last launch.
    #[serde(default)]
    pub last_played: Option<u64>,
    /// The libraries this game is filed in.
    #[serde(default)]
    pub libraries: BTreeSet<u64>,
    /// For custom games: the command to run instead of `path`.
    #[serde(default)]
    pub command: String,
    /// For custom games: the browser web addresses open in (`Browser::key`).
    #[serde(default)]
    pub browser: String,
    /// For "search and play" games: what to ask, list and run (`recipe`).
    #[serde(default)]
    pub recipe: String,
    /// Arguments for the program at `path`.
    #[serde(default)]
    pub args: String,
    /// Start the program as administrator.
    #[serde(default)]
    pub admin: bool,
    #[serde(skip)]
    pub status: Status,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub notes: String,
    /// Identifies an Epic or GOG game in its store: `stores::Found::key`.
    #[serde(default)]
    pub store: String,
    /// The address that makes its store start the game, if it has to.
    #[serde(default)]
    pub uri: String,
}

/// One time a game was played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Session {
    pub game: u64,
    /// Unix timestamp.
    pub started: u64,
    pub seconds: u64,
}

/// A library the user made: a named, separate shelf of games.
#[derive(Clone, Debug, PartialEq)]
pub struct Collection {
    pub id: u64,
    pub name: String,
    /// A name from `icons::LIBRARY`.
    pub icon: String,
}

/// Everything the launcher stores.
#[derive(Default, Deserialize)]
pub struct Library {
    pub games: Vec<Game>,
    #[serde(skip)]
    pub collections: Vec<Collection>,
    /// Oldest first.
    #[serde(skip)]
    pub sessions: Vec<Session>,
    #[serde(skip)]
    pub settings: Settings,
}

impl Game {
    /// A custom game that only opens a web page, whose playtime is unknown.
    pub fn is_web(&self) -> bool {
        !self.command.contains('\n') && script::web_address(&self.command).is_some()
    }

    /// Started by its store, so there is no program or command to edit.
    pub fn is_linked(&self) -> bool {
        self.steam_id.is_some() || !self.uri.is_empty()
    }

    pub fn store_key(&self) -> Option<String> {
        match self.steam_id {
            Some(app_id) => Some(stores::steam_key(app_id)),
            None => (!self.store.is_empty()).then(|| self.store.clone()),
        }
    }

    pub fn store(&self) -> Option<Store> {
        Store::of(&self.store_key()?)
    }

    /// The folder the game is installed in, when known.
    pub fn folder(&self) -> Option<&Path> {
        self.path.parent().filter(|dir| !dir.as_os_str().is_empty())
    }

    pub fn playtime_text(&self) -> String {
        if !self.recipe.is_empty() && self.play_seconds == 0 {
            "Search and play".into()
        } else if self.is_web() && self.play_seconds == 0 {
            "Web game".into()
        } else {
            playtime_label(self.play_seconds)
        }
    }
}

/// Sent once a launched game has closed.
pub struct Exited {
    pub id: u64,
    pub seconds: u64,
    /// Why it could not be started, if that only came out later.
    pub error: Option<String>,
}

impl Library {
    pub fn default_path() -> Option<PathBuf> {
        Some(crate::data_dir()?.join("library.db"))
    }

    /// Reads the database. The first time, games are brought over from the
    /// `library.json` of earlier versions, which is left in place as a backup.
    /// An unreadable file is an error, so the caller never overwrites it.
    pub fn load(file: &Path) -> Result<Self, String> {
        if let Some(library) = db::load(file)? {
            return Ok(library);
        }
        let old = file.with_extension("json");
        let library = match std::fs::read(&old) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes)
                .map_err(|e| format!("{}: {e}", old.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{}: {e}", old.display())),
        };
        library.save(file)?;
        Ok(library)
    }

    pub fn save(&self, file: &Path) -> Result<(), String> {
        db::save(file, self)
    }

    pub fn collection(&self, id: u64) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }

    /// Creates a library, or renames the one with this `id`.
    pub fn put_collection(&mut self, id: Option<u64>, name: String, icon: String) -> u64 {
        if let Some(existing) = self.collections.iter_mut().find(|c| Some(c.id) == id) {
            existing.name = name;
            existing.icon = icon;
            return existing.id;
        }
        let id = self.collections.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        self.collections.push(Collection { id, name, icon });
        id
    }

    /// Makes exactly `members` the games of a library.
    pub fn set_members(&mut self, id: u64, members: &HashSet<u64>) {
        for game in &mut self.games {
            if members.contains(&game.id) {
                game.libraries.insert(id);
            } else {
                game.libraries.remove(&id);
            }
        }
    }

    /// Deletes a library. Its games stay, outside any library.
    pub fn remove_collection(&mut self, id: u64) {
        self.set_members(id, &HashSet::new());
        self.collections.retain(|c| c.id != id);
    }

    pub fn add(&mut self, name: String, path: PathBuf) -> u64 {
        // Never reused: desktop shortcuts refer to games by id.
        let highest = self.games.iter().map(|g| g.id).max().unwrap_or(0);
        let id = self.settings.next_id.max(highest + 1);
        self.settings.next_id = id + 1;
        self.games.push(Game {
            id,
            name,
            path,
            ..Game::default()
        });
        id
    }

    /// Adds a game from a store, unless it is already there.
    pub fn add_found(&mut self, found: &Found) -> Option<u64> {
        let known = |g: &Game| g.store_key().as_ref() == Some(&found.key);
        if self.games.iter().any(known) {
            return None;
        }
        let id = self.add(found.name.clone(), found.path.clone());
        let added = self.get_mut(id)?;
        added.steam_id = found.steam_id;
        if found.steam_id.is_none() {
            added.store = found.key.clone();
        }
        added.args = found.args.clone();
        added.uri = found.uri.clone();
        added.play_seconds = found.play_seconds;
        added.last_played = found.last_played;
        Some(id)
    }

    /// Counts playtime that just ended.
    pub fn record(&mut self, id: u64, seconds: u64) {
        let Some(game) = self.get_mut(id).filter(|_| seconds > 0) else {
            return;
        };
        game.play_seconds += seconds;
        self.sessions.push(Session {
            game: id,
            started: now().saturating_sub(seconds),
            seconds,
        });
    }

    pub fn get(&self, id: u64) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.id == id)
    }

    pub fn remove(&mut self, id: u64) {
        self.games.retain(|g| g.id != id);
        self.sessions.retain(|s| s.game != id);
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The local calendar day of a Unix timestamp.
pub fn day_of(timestamp: u64) -> NaiveDate {
    local(timestamp).date_naive()
}

/// A Unix timestamp on the user's clock.
pub fn local(timestamp: u64) -> DateTime<Local> {
    DateTime::from_timestamp(timestamp.cast_signed(), 0)
        .unwrap_or_default()
        .with_timezone(&Local)
}

/// Blocks until a game has closed and returns its playtime.
type Play = Box<dyn FnOnce(&Handle) -> Result<u64, String> + Send>;

/// Starts the game and reports back on `done` when it has closed.
pub fn launch(
    game: &Game,
    scripts: &Path,
    done: Sender<Exited>,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<Arc<Handle>> {
    let id = game.id;
    // Runs `play`, which returns the playtime, on a thread of its own.
    let watch = move |handle: Handle, play: Play| {
        let handle = Arc::new(handle);
        let shared = handle.clone();
        std::thread::spawn(move || {
            let (seconds, error) = match play(&handle) {
                Ok(seconds) => (seconds, None),
                Err(e) => (0, Some(e)),
            };
            let _ = done.send(Exited { id, seconds, error });
            wake();
        });
        shared
    };

    if let Some(app_id) = game.steam_id {
        let mut opener = steam::start(app_id)?;
        return Ok(watch(
            Handle::default(),
            Box::new(move |handle| {
                let _ = opener.wait();
                Ok(steam::wait_until_closed(app_id, handle))
            }),
        ));
    }
    if !game.uri.is_empty() {
        let mut opener = steam::open_uri(&game.uri)?;
        let dir = game.folder().and_then(process::game_folder);
        return Ok(watch(
            if dir.is_some() {
                Handle::stoppable()
            } else {
                Handle::default()
            },
            Box::new(move |handle| {
                let _ = opener.wait();
                // The store may update the game first.
                Ok(dir.map_or(0, |dir| {
                    process::follow_folder(dir, Duration::from_secs(300), handle)
                }))
            }),
        ));
    }
    if !game.command.is_empty() {
        let browser = Browser::from_key(&game.browser);
        return Ok(match script::start(&game.command, browser, scripts, id)? {
            Started::Script(child) => watch(
                Handle::stoppable(),
                Box::new(move |handle| Ok(process::follow_child(child, None, handle))),
            ),
            // Closing the browser is not closing the game, so nothing is counted.
            Started::Web(mut child) => watch(
                Handle::default(),
                Box::new(move |_| {
                    let _ = child.wait();
                    Ok(0)
                }),
            ),
        });
    }

    let elevated = || {
        let (path, args) = (game.path.clone(), game.args.clone());
        Box::new(move |handle: &Handle| crate::elevated::run(&path, &args, handle))
    };
    if game.admin {
        return Ok(watch(Handle::default(), elevated()));
    }
    match spawn(game) {
        Ok(child) => {
            let dir = game.folder().and_then(process::game_folder);
            Ok(watch(
                Handle::stoppable(),
                Box::new(move |handle| Ok(process::follow_child(child, dir, handle))),
            ))
        }
        // ERROR_ELEVATION_REQUIRED: the program itself demands administrator.
        Err(e) if cfg!(windows) && e.raw_os_error() == Some(740) => {
            Ok(watch(Handle::default(), elevated()))
        }
        Err(e) => Err(e),
    }
}

fn spawn(game: &Game) -> std::io::Result<Child> {
    let mut command = Command::new(&game.path);
    if let Some(dir) = game.folder() {
        command.current_dir(dir);
    }
    // Passed exactly as typed: Windows programs split their own arguments.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(&game.args);
    }
    #[cfg(not(windows))]
    command.args(game.args.split_whitespace());
    command.spawn()
}

pub fn playtime_label(seconds: u64) -> String {
    match seconds {
        0 => "Never played".into(),
        1..60 => "Under a minute".into(),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{:.1} h", seconds as f64 / 3600.0),
    }
}

pub fn last_played_label(last_played: Option<u64>) -> String {
    let Some(then) = last_played else {
        return "Never".into();
    };
    match (day_of(now()) - day_of(then)).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        days => format!("{days} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn database_round_trip() {
        let dir = temp("db");
        let file = dir.join("library.db");
        assert!(Library::load(&file).unwrap().games.is_empty());

        let mut lib = Library::default();
        let a = lib.add("A".into(), "a.exe".into());
        let b = lib.add("B's \"game\"".into(), "b.exe".into());
        assert_ne!(a, b);
        let shelf = lib.put_collection(None, "Co-op".into(), "users".into());
        lib.set_members(shelf, &HashSet::from([a, b]));
        lib.remove(a);
        lib.save(&file).unwrap();
        lib.save(&file).unwrap();

        let mut loaded = Library::load(&file).unwrap();
        assert_eq!(loaded.games.len(), 1);
        assert_eq!(loaded.get(b).unwrap().name, "B's \"game\"");
        assert_eq!(loaded.get(b).unwrap().libraries, BTreeSet::from([shelf]));
        assert_eq!(loaded.collections, lib.collections);

        let second = loaded.put_collection(None, "Web".into(), "globe".into());
        loaded.set_members(second, &HashSet::from([b]));
        let game = loaded.get_mut(b).unwrap();
        game.command = "start https://mygame.com".into();
        game.browser = "chrome".into();
        assert!(game.is_web());
        game.args = "-w \"x y\"".into();
        game.admin = true;
        game.recipe = crate::recipe::EXAMPLE.into();
        game.status = Status::Completed;
        game.hidden = true;
        game.notes = "Line 1\nLine 2".into();
        game.store = "gog:1".into();
        game.uri = "x://y".into();
        loaded.record(b, 42);
        loaded.settings.accent = "teal".into();
        loaded.save(&file).unwrap();
        let mut loaded = Library::load(&file).unwrap();
        let game = loaded.get(b).unwrap();
        assert_eq!(game.libraries, BTreeSet::from([shelf, second]));
        assert_eq!(
            (game.command.as_str(), game.browser.as_str()),
            ("start https://mygame.com", "chrome")
        );
        assert_eq!(game.args, "-w \"x y\"");
        assert_eq!(game.notes, "Line 1\nLine 2");
        assert_eq!(game.recipe, crate::recipe::EXAMPLE);
        assert_eq!((game.store.as_str(), game.uri.as_str()), ("gog:1", "x://y"));
        assert!(game.admin && game.hidden && game.status == Status::Completed);
        assert_eq!(loaded.sessions.len(), 1);
        assert_eq!(loaded.sessions[0].seconds, 42);
        assert_eq!(loaded.settings.accent, "teal");

        loaded.remove_collection(shelf);
        loaded.remove_collection(second);
        loaded.save(&file).unwrap();
        let loaded = Library::load(&file).unwrap();
        assert!(loaded.collections.is_empty());
        assert!(loaded.get(b).unwrap().libraries.is_empty());

        std::fs::write(&file, b"not a database, but long enough to be checked").unwrap();
        assert!(Library::load(&file).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_json_is_migrated_once() {
        let dir = temp("migrate");
        let (db, json) = (dir.join("library.db"), dir.join("library.json"));
        std::fs::write(
            &json,
            br#"{"games":[{"id":3,"name":"Old","path":"o.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(Library::load(&db).unwrap().get(3).unwrap().name, "Old");
        std::fs::write(&json, b"changed later").unwrap();
        assert_eq!(Library::load(&db).unwrap().games.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn version_1_database_is_upgraded() {
        let dir = temp("v1");
        let file = dir.join("library.db");
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute_batch(
                "CREATE TABLE libraries (id INTEGER PRIMARY KEY, name TEXT, icon TEXT);
                 CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, path TEXT,
                     steam_id INTEGER, favorite INTEGER, play_seconds INTEGER,
                     last_played INTEGER, library_id INTEGER);
                 INSERT INTO libraries VALUES (4, 'Old shelf', 'star');
                 INSERT INTO games VALUES (1, 'A', 'a.exe', NULL, 1, 9, NULL, 4);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        let library = Library::load(&file).unwrap();
        assert_eq!(library.get(1).unwrap().libraries, BTreeSet::from([4]));
        library.save(&file).unwrap();
        let again = Library::load(&file).unwrap();
        assert_eq!(again.get(1).unwrap().libraries, BTreeSet::from([4]));
        assert_eq!(again.get(1).unwrap().play_seconds, 9);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn adding_steam_games_twice_is_harmless() {
        let mut lib = Library::default();
        let found = Found {
            key: stores::steam_key(620),
            name: "Portal 2".into(),
            steam_id: Some(620),
            play_seconds: 60,
            ..Found::default()
        };
        let id = lib.add_found(&found).unwrap();
        assert!(lib.add_found(&found).is_none());
        assert_eq!(lib.get(id).unwrap().steam_id, Some(620));
        lib.record(id, 30);
        lib.record(id, 0);
        assert_eq!(lib.get(id).unwrap().play_seconds, 90);
        assert_eq!(lib.sessions.len(), 1);

        // Ids are never reused, and history goes with the game.
        lib.remove(id);
        assert!(lib.sessions.is_empty());
        assert!(lib.add_found(&found).unwrap() > id);
    }

    #[test]
    fn playtime_labels() {
        assert_eq!(playtime_label(0), "Never played");
        assert_eq!(playtime_label(59), "Under a minute");
        assert_eq!(playtime_label(120), "2 min");
        assert_eq!(playtime_label(5400), "1.5 h");
        assert_eq!(last_played_label(None), "Never");
        assert_eq!(last_played_label(Some(now())), "Today");
        assert_eq!(last_played_label(Some(now() - 3 * 86_400)), "3 days ago");
    }
}
