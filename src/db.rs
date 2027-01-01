//! SQLite storage for games and libraries.

use std::path::Path;

use rusqlite::{Connection, OpenFlags, params};

use crate::library::{Collection, Game, Library};

const VERSION: i64 = 1;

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
        library_id   INTEGER REFERENCES libraries(id) ON DELETE SET NULL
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
    match version(&db)? {
        0 => return Ok(None),
        VERSION => {}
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
    let games = db
        .prepare(
            "SELECT id, name, path, steam_id, favorite, play_seconds, last_played, library_id
             FROM games ORDER BY id",
        )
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
                        library_id: row.get(7)?,
                    })
                })?
                .collect()
        })
        .map_err(text)?;
    Ok(Some(Library { games, collections }))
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
        tx.execute_batch(SCHEMA)?;
        tx.execute_batch("DELETE FROM games; DELETE FROM libraries;")?;
        for c in &library.collections {
            tx.execute(
                "INSERT INTO libraries (id, name, icon) VALUES (?1, ?2, ?3)",
                params![c.id, c.name, c.icon],
            )?;
        }
        for g in &library.games {
            tx.execute(
                "INSERT INTO games VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    g.id,
                    g.name,
                    g.path.to_string_lossy(),
                    g.steam_id,
                    g.favorite,
                    g.play_seconds,
                    g.last_played,
                    g.library_id,
                ],
            )?;
        }
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()
    };
    write(&mut db).map_err(text)
}
