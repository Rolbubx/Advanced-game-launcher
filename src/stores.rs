//! Finding games installed by other stores: Steam, Epic Games and GOG.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::steam;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Steam,
    Epic,
    Gog,
}

impl Store {
    pub const ALL: [Self; 3] = [Self::Steam, Self::Epic, Self::Gog];

    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::Gog => "GOG",
        }
    }

    /// The store behind a key such as `epic:Fortnite`.
    pub fn of(key: &str) -> Option<Self> {
        match key.split_once(':')?.0 {
            "steam" => Some(Self::Steam),
            "epic" => Some(Self::Epic),
            "gog" => Some(Self::Gog),
            _ => None,
        }
    }
}

/// An installed game that can be imported.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Identifies the game in its store, e.g. `steam:620`.
    pub key: String,
    pub name: String,
    pub steam_id: Option<u64>,
    /// The game's program, when known.
    pub path: PathBuf,
    pub args: String,
    /// An address that makes the store start the game.
    pub uri: String,
    pub play_seconds: u64,
    pub last_played: Option<u64>,
}

pub fn steam_key(app_id: u64) -> String {
    format!("steam:{app_id}")
}

pub fn from_steam(root: &Path) -> Vec<Found> {
    steam::installed(root)
        .into_iter()
        .map(|game| Found {
            key: steam_key(game.app_id),
            name: game.name,
            steam_id: Some(game.app_id),
            play_seconds: game.play_seconds,
            last_played: game.last_played,
            ..Found::default()
        })
        .collect()
}

/// Installed games of every store but Steam.
pub fn others() -> Vec<Found> {
    let mut games = epic_folder().map(|dir| epic(&dir)).unwrap_or_default();
    games.extend(gog());
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

fn epic_folder() -> Option<PathBuf> {
    let data = PathBuf::from(std::env::var_os("ProgramData")?);
    Some(data.join("Epic/EpicGamesLauncher/Data/Manifests"))
}

fn epic(manifests: &Path) -> Vec<Found> {
    let Ok(files) = std::fs::read_dir(manifests) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "item"))
        .filter_map(|f| {
            let item = serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()?;
            epic_game(&item)
        })
        .collect()
}

fn epic_game(item: &Value) -> Option<Found> {
    let text = |key: &str| item[key].as_str().filter(|t| !t.is_empty());
    let app = text("AppName")?;
    let is_game = item["AppCategories"]
        .as_array()
        .is_none_or(|all| all.iter().any(|c| c == "games"));
    let is_addon = text("MainGameAppName").is_some_and(|main| main != app);
    if !is_game || is_addon || item["bIsIncompleteInstall"] == true {
        return None;
    }
    // The ids end up in an address, so nothing but plain ids may pass.
    let plain = |id: &str| {
        id.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let target = match (text("CatalogNamespace"), text("CatalogItemId")) {
        (Some(space), Some(id)) if plain(space) && plain(id) => format!("{space}%3A{id}%3A{app}"),
        _ => app.to_owned(),
    };
    plain(app).then(|| Found {
        key: format!("epic:{app}"),
        name: text("DisplayName").unwrap_or(app).to_owned(),
        path: text("InstallLocation")
            .map(|dir| Path::new(dir).join(text("LaunchExecutable").unwrap_or_default()))
            .unwrap_or_default(),
        uri: format!("com.epicgames.launcher://apps/{target}?action=launch&silent=true"),
        ..Found::default()
    })
}

/// GOG lists its games in the registry; they run without its launcher.
#[cfg(windows)]
fn gog() -> Vec<Found> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let Ok(games) =
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games")
    else {
        return Vec::new();
    };
    games
        .enum_keys()
        .flatten()
        .filter_map(|id| {
            let game = games.open_subkey(&id).ok()?;
            let text = |name: &str| {
                let value: Option<String> = game.get_value(name).ok();
                value.filter(|v| !v.is_empty())
            };
            // Add-ons name the game they belong to.
            if text("dependsOn").is_some() {
                return None;
            }
            Some(Found {
                key: format!("gog:{id}"),
                name: text("gameName")?,
                path: PathBuf::from(text("exe").or_else(|| text("launchCommand"))?),
                args: text("launchParam").unwrap_or_default(),
                ..Found::default()
            })
        })
        .collect()
}

#[cfg(not(windows))]
fn gog() -> Vec<Found> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_epic_manifests() {
        let dir = std::env::temp_dir().join(format!("agl-epic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(
            "a.item",
            r#"{"AppName":"Sugar","DisplayName":"Rocket League","InstallLocation":"/games/rl",
                "LaunchExecutable":"Binaries/RL.exe","CatalogNamespace":"ns","CatalogItemId":"id1",
                "AppCategories":["public","games","applications"],"MainGameAppName":"Sugar"}"#,
        );
        write(
            "dlc.item",
            r#"{"AppName":"Dlc","AppCategories":["games"],"MainGameAppName":"Sugar"}"#,
        );
        write(
            "engine.item",
            r#"{"AppName":"UE_5","AppCategories":["engines"]}"#,
        );
        write(
            "evil.item",
            r#"{"AppName":"a&b c","AppCategories":["games"]}"#,
        );
        write("broken.item", "{");
        let games = epic(&dir);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "Rocket League");
        assert_eq!(games[0].path, Path::new("/games/rl/Binaries/RL.exe"));
        assert_eq!(
            games[0].uri,
            "com.epicgames.launcher://apps/ns%3Aid1%3ASugar?action=launch&silent=true"
        );
        assert_eq!(Store::of(&games[0].key), Some(Store::Epic));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
