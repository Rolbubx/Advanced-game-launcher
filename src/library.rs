//! Game list: data model, persistence and process launching.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::db;

use crate::steam::{self, Installed};

#[derive(Clone, Debug, Deserialize)]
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
    /// The library this game is filed in, if any.
    #[serde(default)]
    pub library_id: Option<u64>,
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
}

/// Sent once a launched game's process exits.
pub struct Exited {
    pub id: u64,
    pub seconds: u64,
}

impl Library {
    pub fn default_path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("AdvancedGameLauncher/library.db"))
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
                game.library_id = Some(id);
            } else if game.library_id == Some(id) {
                game.library_id = None;
            }
        }
    }

    /// Deletes a library. Its games stay, outside any library.
    pub fn remove_collection(&mut self, id: u64) {
        self.set_members(id, &HashSet::new());
        self.collections.retain(|c| c.id != id);
    }

    pub fn add(&mut self, name: String, path: PathBuf) -> u64 {
        let id = self.games.iter().map(|g| g.id).max().unwrap_or(0) + 1;
        self.games.push(Game {
            id,
            name,
            path,
            steam_id: None,
            favorite: false,
            play_seconds: 0,
            last_played: None,
            library_id: None,
        });
        id
    }

    /// Adds a Steam game, unless it is already there.
    pub fn add_steam(&mut self, game: &Installed) -> Option<u64> {
        if self.games.iter().any(|g| g.steam_id == Some(game.app_id)) {
            return None;
        }
        let id = self.add(game.name.clone(), PathBuf::new());
        let added = self.get_mut(id)?;
        added.steam_id = Some(game.app_id);
        added.play_seconds = game.play_seconds;
        added.last_played = game.last_played;
        Some(id)
    }

    pub fn get(&self, id: u64) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.id == id)
    }

    pub fn remove(&mut self, id: u64) {
        self.games.retain(|g| g.id != id);
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Starts the game and reports back on `done` when its process ends.
pub fn launch(
    game: &Game,
    done: Sender<Exited>,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<()> {
    let id = game.id;
    if let Some(app_id) = game.steam_id {
        let mut opener = steam::start(app_id)?;
        std::thread::spawn(move || {
            let _ = opener.wait();
            let seconds = steam::wait_until_closed(app_id);
            let _ = done.send(Exited { id, seconds });
            wake();
        });
        return Ok(());
    }
    let mut command = Command::new(&game.path);
    if let Some(dir) = game.path.parent().filter(|d| !d.as_os_str().is_empty()) {
        command.current_dir(dir);
    }
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let started = Instant::now();
        let _ = child.wait();
        let _ = done.send(Exited {
            id,
            seconds: started.elapsed().as_secs(),
        });
        wake();
    });
    Ok(())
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
    match now().saturating_sub(then) / 86_400 {
        0 => "Today".into(),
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
        assert_eq!(loaded.get(b).unwrap().library_id, Some(shelf));
        assert_eq!(loaded.collections, lib.collections);

        loaded.remove_collection(shelf);
        loaded.save(&file).unwrap();
        let loaded = Library::load(&file).unwrap();
        assert!(loaded.collections.is_empty());
        assert_eq!(loaded.get(b).unwrap().library_id, None);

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
    fn adding_steam_games_twice_is_harmless() {
        let mut lib = Library::default();
        let installed = Installed {
            app_id: 620,
            name: "Portal 2".into(),
            play_seconds: 60,
            last_played: None,
        };
        let id = lib.add_steam(&installed).unwrap();
        assert!(lib.add_steam(&installed).is_none());
        assert_eq!(lib.get(id).unwrap().steam_id, Some(620));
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
