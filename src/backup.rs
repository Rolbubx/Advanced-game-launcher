//! Copies of the library: one a day on its own, and on request.

use std::path::{Path, PathBuf};

use crate::db;
use crate::library::Library;

const KEEP: usize = 7;

fn folder(database: &Path) -> PathBuf {
    database.with_file_name("backups")
}

/// Keeps one copy per day, for the last week it was used.
pub fn daily(database: &Path, today: &str) -> std::io::Result<()> {
    if !database.is_file() {
        return Ok(());
    }
    let dir = folder(database);
    let copy = dir.join(format!("library-{today}.db"));
    if copy.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(database, &copy)?;
    let mut copies: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .flatten()
        .map(|f| f.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("library-") && name.ends_with(".db")
        })
        .collect();
    copies.sort();
    let excess = copies.len().saturating_sub(KEEP);
    for old in &copies[..excess] {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

pub fn export(library: &Library, to: &Path) -> Result<(), String> {
    let draft = to.with_extension("part");
    let _ = std::fs::remove_file(&draft);
    db::save(&draft, library)?;
    std::fs::rename(&draft, to).map_err(|e| e.to_string())
}

/// Reads a backup, first setting aside the library it is going to replace.
pub fn restore(database: &Path, from: &Path) -> Result<Library, String> {
    let library = db::load(from)?.ok_or("that file is not a library backup")?;
    if database.is_file() {
        let dir = folder(database);
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::copy(database, dir.join("before-restore.db")))
            .map_err(|e| format!("the current library could not be set aside: {e}"))?;
    }
    Ok(library)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_week_and_restores() {
        let dir = std::env::temp_dir().join(format!("agl-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("library.db");
        daily(&file, "2027-01-01").unwrap();
        assert!(!folder(&file).exists());

        let mut library = Library::default();
        library.add("Kept".into(), "a.exe".into());
        library.save(&file).unwrap();
        for day in 1..=9 {
            daily(&file, &format!("2027-01-0{day}")).unwrap();
        }
        assert_eq!(std::fs::read_dir(folder(&file)).unwrap().count(), KEEP);
        assert!(!folder(&file).join("library-2027-01-02.db").exists());

        let out = dir.join("mine.db");
        export(&library, &out).unwrap();
        export(&library, &out).unwrap();
        assert_eq!(restore(&file, &out).unwrap().games[0].name, "Kept");
        assert!(folder(&file).join("before-restore.db").exists());

        std::fs::write(&out, b"something else entirely, not a database").unwrap();
        assert!(restore(&file, &out).is_err());
        assert!(restore(&file, &dir.join("missing.db")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
