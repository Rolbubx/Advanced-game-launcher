//! SQLite storage for games and libraries.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, params};

use crate::library::{Collection, Game, Library, Session, Status};
use crate::settings::Settings;

const VERSION: i64 = 4;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS libraries (
        id   INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        icon TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS games (
        id           INTEGER PRIMARY KEY,
        name         TEXT NOT NULL,
        path         TEXT NOT NULL,
        steam_id     INTEGER,
        favorite     INTEGER NOT NULL,
        play_seconds INTEGER NOT NULL,
        last_played  INTEGER,
        command      TEXT NOT NULL,
        browser      TEXT NOT NULL,
        args         TEXT NOT NULL,
        admin        INTEGER NOT NULL,
        status       TEXT NOT NULL,
        hidden       INTEGER NOT NULL,
        notes        TEXT NOT NULL,
        store        TEXT NOT NULL,
        uri          TEXT NOT NULL,
        recipe       TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS sessions (
        game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        started INTEGER NOT NULL,
        seconds INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS game_libraries (
        game_id    INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        library_id INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
        PRIMARY KEY (game_id, library_id)
    );
";

type Result<T> = std::result::Result<T, String>;

fn text(error: rusqlite::Error) -> String {
    error.to_string()
}

fn version(db: &Connection) -> Result<i64> {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(text)
}

/// `None` when the database has never been written.
pub fn load(file: &Path) -> Result<Option<Library>> {
    if !file.exists() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(text)?;
    let format = version(&db)?;
    match format {
        0 => return Ok(None),
        1..=VERSION => {}
        other => {
            return Err(format!(
                "it was written by a newer version (format {other})"
            ));
        }
    }

    let collections = db
        .prepare("SELECT id, name, icon FROM libraries ORDER BY id")
        .and_then(|mut query| {
            query
                .query_map([], |row| {
                    Ok(Collection {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        icon: row.get(2)?,
                    })
                })?
                .collect()
        })
        .map_err(text)?;
    // Format 1 had one library per game and no custom commands.
    let custom = match format {
        1 => "'', '', '', 0, '', 0, '', '', '', ''",
        2 => "command, browser, '', 0, '', 0, '', '', '', ''",
        3 => "command, browser, args, admin, status, hidden, notes, store, uri, ''",
        _ => "command, browser, args, admin, status, hidden, notes, store, uri, recipe",
    };
    let sql = format!(
        "SELECT id, name, path, steam_id, favorite, play_seconds, last_played, {custom}
         FROM games ORDER BY id"
    );
    let mut games: Vec<Game> = db
        .prepare(&sql)
        .and_then(|mut query| {
            query
                .query_map([], |row| {
                    Ok(Game {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        path: row.get::<_, String>(2)?.into(),
                        steam_id: row.get(3)?,
                        favorite: row.get(4)?,
                        play_seconds: row.get(5)?,
                        last_played: row.get(6)?,
                        command: row.get(7)?,
                        browser: row.get(8)?,
                        args: row.get(9)?,
                        admin: row.get(10)?,
                        status: Status::from_key(&row.get::<_, String>(11)?),
                        hidden: row.get(12)?,
                        notes: row.get(13)?,
                        store: row.get(14)?,
                        uri: row.get(15)?,
                        recipe: row.get(16)?,
                        libraries: Default::default(),
                    })
                })?
                .collect()
        })
        .map_err(text)?;

    let sql = if format == 1 {
        "SELECT id, library_id FROM games WHERE library_id IS NOT NULL"
    } else {
        "SELECT game_id, library_id FROM game_libraries"
    };
    let filed: Vec<(u64, u64)> = db
        .prepare(sql)
        .and_then(|mut query| {
            query
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .map_err(text)?;
    for (game, library) in filed {
        if let Some(game) = games.iter_mut().find(|g| g.id == game) {
            game.libraries.insert(library);
        }
    }

    let (mut sessions, mut settings) = (Vec::new(), Settings::default());
    if format >= 3 {
        sessions = db
            .prepare("SELECT game_id, started, seconds FROM sessions ORDER BY started")
            .and_then(|mut query| {
                query
                    .query_map([], |row| {
                        Ok(Session {
                            game: row.get(0)?,
                            started: row.get(1)?,
                            seconds: row.get(2)?,
                        })
                    })?
                    .collect()
            })
            .map_err(text)?;
        let sql = "SELECT value FROM settings WHERE key = 'settings'";
        if let Ok(stored) = db.query_row(sql, [], |row| row.get::<_, String>(0)) {
            // Settings are not worth refusing a library over.
            settings = serde_json::from_str(&stored).unwrap_or_default();
        }
    }
    Ok(Some(Library {
        games,
        collections,
        sessions,
        settings,
    }))
}

/// Replaces the stored contents in one transaction: all of it or nothing.
pub fn save(file: &Path, library: &Library) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut db = Connection::open(file).map_err(text)?;
    if version(&db)? > VERSION {
        return Err("it was written by a newer version".into());
    }
    let write = |db: &mut Connection| -> rusqlite::Result<()> {
        db.execute_batch("PRAGMA foreign_keys = ON")?;
        let tx = db.transaction()?;
        // Rebuilt every time, which also upgrades older formats.
        tx.execute_batch(
            "DROP TABLE IF EXISTS sessions;
             DROP TABLE IF EXISTS settings;
             DROP TABLE IF EXISTS game_libraries;
             DROP TABLE IF EXISTS games;
             DROP TABLE IF EXISTS libraries;",
        )?;
        tx.execute_batch(SCHEMA)?;
        for c in &library.collections {
            tx.execute(
                "INSERT INTO libraries (id, name, icon) VALUES (?1, ?2, ?3)",
                params![c.id, c.name, c.icon],
            )?;
        }
        for g in &library.games {
            tx.execute(
                "INSERT INTO games VALUES
                 (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    g.id,
                    g.name,
                    g.path.to_string_lossy(),
                    g.steam_id,
                    g.favorite,
                    g.play_seconds,
                    g.last_played,
                    g.command,
                    g.browser,
                    g.args,
                    g.admin,
                    g.status.key(),
                    g.hidden,
                    g.notes,
                    g.store,
                    g.uri,
                    g.recipe,
                ],
            )?;
            // A library that no longer exists is simply dropped.
            for id in &g.libraries {
                if library.collection(*id).is_some() {
                    tx.execute(
                        "INSERT INTO game_libraries VALUES (?1, ?2)",
                        params![g.id, id],
                    )?;
                }
            }
        }
        {
            let mut insert = tx.prepare("INSERT INTO sessions VALUES (?1, ?2, ?3)")?;
            for s in &library.sessions {
                insert.execute(params![s.game, s.started, s.seconds])?;
            }
        }
        let settings = serde_json::to_string(&library.settings)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        tx.execute(
            "INSERT INTO settings VALUES ('settings', ?1)",
            params![settings],
        )?;
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()
    };
    write(&mut db).map_err(text)
}
