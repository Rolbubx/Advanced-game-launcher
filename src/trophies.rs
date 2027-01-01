//! Achievements of Steam games, read from the files Steam keeps on this PC.
//!
//! Steam does not document these files. Whatever cannot be understood counts
//! as not there, and the launcher then shows nothing about it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{
    self, Align2, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use crate::achievements::{Badge, Foot, GAP, bar, grid, line};
use crate::covers;
use crate::icons;
use crate::library::{Game, Library};
use crate::page::{note, panel};
use crate::steam::{self, Value};
use crate::theme::{self, regular};

const ICONS: &str = "https://shared.akamai.steamstatic.com/community_assets/images/apps";
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// How many are shown before asking for all.
const PREVIEW: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Trophy {
    name: String,
    description: String,
    /// Steam keeps it a secret until it is unlocked.
    hidden: bool,
    unlocked: bool,
    /// Unix timestamp, if Steam noted it.
    since: Option<u64>,
    /// Picture file, for the current state.
    icon: Option<String>,
}

fn read(path: &Path) -> Option<Value> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    steam::parse_binary(&std::fs::read(path).ok()?)
}

/// The only block in `file`, which wraps everything else.
fn inner(file: &Value) -> Option<&Value> {
    file.entries().map(|entry| entry.1).next()
}

/// A text, which may come in several languages.
fn localized(display: &Value, key: &str) -> String {
    let text = display.text(key).or_else(|| {
        let languages = display.get(key)?;
        languages.text("english").or_else(|| {
            let mut others = languages.entries().filter(|entry| entry.0 != "token");
            others.find_map(|entry| languages.text(entry.0))
        })
    });
    text.unwrap_or_default().trim().to_owned()
}

/// The file with the player's progress: that of the account used last, else
/// the one written last.
fn progress_file(root: &Path, app_id: u64) -> Option<PathBuf> {
    let stats = root.join("appcache/stats");
    if let Some(account) = steam::current_account(root) {
        let file = stats.join(format!("UserGameStats_{account}_{app_id}.bin"));
        return file.is_file().then_some(file);
    }
    let ending = format!("_{app_id}.bin");
    std::fs::read_dir(stats)
        .ok()?
        .flatten()
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            name.starts_with("UserGameStats_") && name.ends_with(&ending)
        })
        .max_by_key(|file| file.metadata().and_then(|m| m.modified()).ok())
        .map(|file| file.path())
}

/// The achievements of a game, or `None` if Steam has nothing about it here.
fn load(root: &Path, app_id: u64) -> Option<Vec<Trophy>> {
    let schema = root.join(format!("appcache/stats/UserGameStatsSchema_{app_id}.bin"));
    let schema = read(&schema)?;
    let progress = read(&progress_file(root, app_id)?)?;
    let progress = inner(&progress)?;

    let mut trophies = Vec::new();
    // Achievements are stored as the bits of numbers, up to 32 in each.
    for (stat, definition) in inner(&schema)?.get("stats")?.entries() {
        let Some(bits) = definition.get("bits") else {
            continue;
        };
        let state = progress.get(stat);
        let data = state.and_then(|s| s.number("data")).unwrap_or(0);
        for (bit, definition) in bits.entries() {
            let (Ok(index), Some(display)) = (bit.parse::<u32>(), definition.get("display")) else {
                continue;
            };
            let unlocked = data.checked_shr(index).is_some_and(|rest| rest & 1 == 1);
            let since = state
                .and_then(|s| s.get("AchievementTimes")?.number(bit))
                .filter(|&time| unlocked && time > 0);
            let icon = display.text(if unlocked { "icon" } else { "icon_gray" });
            let name = localized(display, "name");
            trophies.push((
                (stat.parse::<u64>().unwrap_or(u64::MAX), index),
                Trophy {
                    name: if name.is_empty() {
                        definition.text("name").unwrap_or("Achievement").to_owned()
                    } else {
                        name
                    },
                    description: localized(display, "desc"),
                    hidden: display.text("hidden").is_some_and(|flag| flag == "1"),
                    unlocked,
                    since,
                    icon: icon.filter(|name| is_file_name(name)).map(Into::into),
                },
            ));
        }
    }
    if trophies.is_empty() {
        return None;
    }
    // In the order of the game's makers, the latest unlocked ones first.
    trophies.sort_by_key(|(place, t)| (!t.unlocked, std::cmp::Reverse(t.since), *place));
    Some(trophies.into_iter().map(|(_, trophy)| trophy).collect())
}

/// Whether `name` can be put into an address as it is.
fn is_file_name(name: &str) -> bool {
    name.contains('.')
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// What is on screen, which decides what gets read.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Shown {
    #[default]
    Nothing,
    Game(u64),
    /// The achievements page, with all Steam games.
    All(Vec<u64>),
}

pub struct Trophies {
    /// What Steam knows, by app id.
    games: HashMap<u64, Vec<Trophy>>,
    shown: Shown,
    /// The game whose whole list is open.
    expanded: Option<u64>,
    results: (Sender<Found>, Receiver<Found>),
    /// Pictures by address; `None` while loading or if that failed.
    pictures: HashMap<String, Option<TextureHandle>>,
    wanted: Option<Sender<String>>,
    loaded: Option<Receiver<(String, ColorImage)>>,
}

type Found = (u64, Option<Vec<Trophy>>);

impl Trophies {
    pub fn new() -> Self {
        Self {
            games: HashMap::new(),
            shown: Shown::Nothing,
            expanded: None,
            results: channel(),
            pictures: HashMap::new(),
            wanted: None,
            loaded: None,
        }
    }

    /// Reads Steam's files again whenever something else comes on screen.
    pub fn look_at(&mut self, ctx: &egui::Context, shown: Shown) {
        while let Ok((app_id, trophies)) = self.results.1.try_recv() {
            match trophies {
                Some(trophies) => self.games.insert(app_id, trophies),
                None => self.games.remove(&app_id),
            };
        }
        if self.shown == shown {
            return;
        }
        let apps = match &shown {
            Shown::Nothing => Vec::new(),
            Shown::Game(app_id) => vec![*app_id],
            Shown::All(apps) => apps.clone(),
        };
        self.shown = shown;
        self.expanded = None;
        if apps.is_empty() {
            return;
        }
        let (tx, ctx) = (self.results.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let Some(root) = steam::find_root() else {
                return;
            };
            for app_id in apps {
                if tx.send((app_id, load(&root, app_id))).is_err() {
                    return;
                }
            }
            ctx.request_repaint();
        });
    }

    /// Makes the next look read the files again.
    pub fn refresh(&mut self) {
        self.shown = Shown::Nothing;
    }

    /// The picture at `url`, once it is there.
    fn picture(&mut self, ctx: &egui::Context, url: &str) -> Option<TextureHandle> {
        if let Some(loaded) = &self.loaded {
            while let Ok((url, image)) = loaded.try_recv() {
                let texture = ctx.load_texture("achievement", image, TextureOptions::LINEAR);
                self.pictures.insert(url, Some(texture));
            }
        }
        if let Some(known) = self.pictures.get(url) {
            return known.clone();
        }
        self.pictures.insert(url.into(), None);
        if self.wanted.is_none() {
            let (wanted, requests) = channel::<String>();
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for url in requests {
                    if let Ok(image) = covers::picture(&url) {
                        if tx.send((url, image)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            });
            self.wanted = Some(wanted);
            self.loaded = Some(rx);
        }
        if let Some(wanted) = &self.wanted {
            let _ = wanted.send(url.into());
        }
        None
    }

    /// The section on a game's page; nothing if Steam has no achievements.
    pub fn show_game(&mut self, ui: &mut Ui, app_id: u64) {
        let Some(trophies) = self.games.get(&app_id).cloned() else {
            return;
        };
        let (have, all) = (unlocked(&trophies), trophies.len());
        panel(ui, "Steam achievements", |ui| {
            note(ui, &format!("{have} of {all} unlocked"));
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
            bar(ui.painter(), rect, have as f32 / all as f32);
        });
        let expanded = self.expanded == Some(app_id);
        let count = if expanded { all } else { all.min(PREVIEW) };
        let ctx = ui.ctx().clone();
        grid(ui, &trophies[..count], |card, trophy| {
            // Only what is in sight is worth downloading.
            let picture = trophy
                .icon
                .as_ref()
                .filter(|_| card.is_visible())
                .and_then(|icon| self.picture(&ctx, &format!("{ICONS}/{app_id}/{icon}")));
            let badge = match &picture {
                Some(picture) => Badge::Picture(picture),
                None => Badge::Symbol(icons::ACHIEVEMENTS),
            };
            let (name, description) = if trophy.hidden && !trophy.unlocked {
                ("Hidden achievement", "Keep playing to find out")
            } else {
                (trophy.name.as_str(), trophy.description.as_str())
            };
            let foot = if trophy.unlocked {
                Foot::Unlocked(trophy.since)
            } else {
                Foot::Locked
            };
            card.show(badge, name, description, foot);
        });
        if all > PREVIEW {
            let label = if expanded {
                "Show fewer".to_owned()
            } else {
                format!("Show all {all}")
            };
            if ui.button(label).clicked() {
                self.expanded = (!expanded).then_some(app_id);
            }
        }
        ui.add_space(8.0);
    }

    /// The overview of all games. Returns the game that was clicked.
    pub fn show_all(&self, ui: &mut Ui, library: &Library) -> Option<u64> {
        let mut games: Vec<_> = library
            .games
            .iter()
            .filter(|game| !game.hidden)
            .filter_map(|game| Some((game, self.games.get(&game.steam_id?)?)))
            .map(|(game, trophies)| (game, unlocked(trophies), trophies.len()))
            .collect();
        if games.is_empty() {
            return None;
        }
        games.sort_by(|a, b| {
            let part = |x: &(_, usize, usize)| x.1 as f32 / x.2 as f32;
            part(b).total_cmp(&part(a))
        });
        let have: usize = games.iter().map(|g| g.1).sum();
        let all: usize = games.iter().map(|g| g.2).sum();
        let mut clicked = None;
        panel(ui, "Steam achievements", |ui| {
            let plural = if games.len() == 1 { "game" } else { "games" };
            let count = games.len();
            note(ui, &format!("{have} of {all} unlocked in {count} {plural}"));
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut list = |ui: &mut Ui, games: &[(&Game, usize, usize)]| {
                for (game, have, all) in games {
                    if row(ui, &game.name, *have, *all) {
                        clicked = Some(game.id);
                    }
                }
            };
            let (first, more) = games.split_at(games.len().min(PREVIEW));
            list(ui, first);
            if !more.is_empty() {
                egui::CollapsingHeader::new(format!("{} more", more.len()))
                    .id_salt("more steam games")
                    .show(ui, |ui| list(ui, more));
            }
        });
        ui.add_space(GAP);
        clicked
    }
}

fn unlocked(trophies: &[Trophy]) -> usize {
    trophies.iter().filter(|t| t.unlocked).count()
}

/// One game: name, bar and count.
fn row(ui: &mut Ui, name: &str, have: usize, all: usize) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 8, theme::SURFACE);
    }
    let middle = rect.center().y;
    let split = rect.left() + (rect.width() * 0.35).min(240.0);
    line(
        painter,
        pos2(rect.left() + 8.0, middle - 8.0),
        split - 16.0,
        name,
        13.0,
        theme::TEXT,
    );
    painter.text(
        pos2(rect.right() - 8.0, middle),
        Align2::RIGHT_CENTER,
        format!("{have} of {all}"),
        regular(12.5),
        theme::MUTED,
    );
    let track = Rect::from_min_max(
        pos2(split, middle - 4.0),
        pos2(rect.right() - 90.0, middle + 4.0),
    );
    bar(painter, track, have as f32 / all as f32);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::tests::{block, number, text};

    fn achievement(bit: u32, name: &str, hidden: &str) -> Vec<u8> {
        let display = [
            block("name", &[text("english", name), text("token", "T")]),
            block("desc", &[text("german", "Nur deutsch")]),
            text("hidden", hidden),
            text("icon", "on.jpg"),
            text("icon_gray", "../off.jpg"),
        ];
        let parts = [text("name", "API"), block("display", &display)];
        block(&bit.to_string(), &parts)
    }

    #[test]
    fn reads_progress_of_the_current_account() {
        let root = std::env::temp_dir().join(format!("agl-trophies-{}", std::process::id()));
        let write = |path: &str, bytes: &[u8]| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        let bits = [
            achievement(0, "First", "0"),
            achievement(1, "Second", "1"),
            achievement(31, "Last", "0"),
        ];
        let stats = [
            block("1", &[text("name", "kills"), number("type", 1)]),
            block("2", &[number("type", 4), block("bits", &bits)]),
        ];
        write(
            "appcache/stats/UserGameStatsSchema_620.bin",
            &block("620", &[block("stats", &stats)]),
        );
        let progress = |data: u32| {
            let times = [number("0", 1_600_000_000), number("31", 1_700_000_000)];
            let stat = [number("data", data), block("AchievementTimes", &times)];
            block("cache", &[number("crc", 5), block("2", &stat)])
        };
        assert_eq!(load(&root, 620), None);
        write(
            "appcache/stats/UserGameStats_7_620.bin",
            &progress(1 | 1 << 31),
        );
        let list = load(&root, 620).unwrap();
        let names: Vec<_> = list.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Last", "First", "Second"]);
        assert_eq!(unlocked(&list), 2);
        assert_eq!(list[0].since, Some(1_700_000_000));
        assert_eq!(list[0].icon.as_deref(), Some("on.jpg"));
        assert_eq!(list[0].description, "Nur deutsch");
        // Names that could lead elsewhere are not used.
        assert_eq!(list[2].icon, None);
        assert!(list[2].hidden && list[2].since.is_none());

        // Somebody else's progress is not shown once the account is known.
        let id = steam::FIRST_ACCOUNT + 9;
        let users = format!("\"users\" {{ \"{id}\" {{ \"MostRecent\" \"1\" }} }}");
        write("config/loginusers.vdf", users.as_bytes());
        assert_eq!(load(&root, 620), None);
        write("appcache/stats/UserGameStats_9_620.bin", &progress(0));
        assert_eq!(unlocked(&load(&root, 620).unwrap()), 0);

        write("appcache/stats/UserGameStatsSchema_620.bin", b"\0garbage");
        assert_eq!(load(&root, 620), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
