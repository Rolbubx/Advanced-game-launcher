//! Achievements for using the launcher: what there is, when it is earned, and
//! the page that lists it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{NaiveDate, Timelike};
use eframe::egui::{
    Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, pos2,
    text::LayoutJob, text::TextFormat, vec2,
};

use crate::icons;
use crate::library::{self, Library, Status};
use crate::page::{note, panel};
use crate::theme::{self, display, regular, semibold};

/// Unix time of every achievement earned so far, by `Achievement::id`.
pub type Unlocked = BTreeMap<String, u64>;

const HOUR: u64 = 3600;
/// Space between cards.
pub const GAP: f32 = 10.0;

pub struct Achievement {
    /// What gets stored, so never change one.
    id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// A name from `icons::LIBRARY`.
    icon: &'static str,
    goal: u64,
    /// How far the player is towards `goal`.
    progress: fn(&Facts) -> u64,
}

impl Achievement {
    pub fn symbol(&self) -> char {
        icons::library(self.icon)
    }

    /// "3 of 10", with time in hours.
    fn progress_label(&self, facts: &Facts) -> String {
        let have = (self.progress)(facts).min(self.goal);
        if self.goal >= HOUR {
            // Rounded down, as rounding up would claim the goal was reached.
            let tenths = have * 10 / HOUR;
            let have = match tenths % 10 {
                0 => (tenths / 10).to_string(),
                rest => format!("{}.{rest}", tenths / 10),
            };
            format!("{have} of {} h", self.goal / HOUR)
        } else {
            format!("{have} of {}", self.goal)
        }
    }
}

#[rustfmt::skip]
pub const ALL: [Achievement; 24] = [
    new("first-launch", "Press start", "Play a game from the launcher", "gamepad-2", 1, |f| f.played),
    new("played-5", "Explorer", "Play 5 different games", "globe", 5, |f| f.played),
    new("played-25", "World tour", "Play 25 different games", "plane", 25, |f| f.played),
    new("hours-1", "Warming up", "Play for 1 hour in total", "coffee", HOUR, |f| f.total),
    new("hours-10", "Getting hooked", "Play for 10 hours in total", "zap", 10 * HOUR, |f| f.total),
    new("hours-100", "On fire", "Play for 100 hours in total", "flame", 100 * HOUR, |f| f.total),
    new("hours-1000", "Living legend", "Play for 1,000 hours in total", "crown", 1000 * HOUR, |f| f.total),
    new("one-game-50", "True love", "Play one game for 50 hours", "gem", 50 * HOUR, |f| f.longest_game),
    new("marathon", "Marathon", "Play for 4 hours in one go", "bike", 4 * HOUR, |f| f.longest_session),
    new("streak-3", "Habit forming", "Play 3 days in a row", "star", 3, |f| f.streak),
    new("streak-7", "Full week", "Play 7 days in a row", "rocket", 7, |f| f.streak),
    new("same-day-3", "Channel surfing", "Play 3 different games in one day", "dice-5", 3, |f| f.most_in_a_day),
    new("night", "Night owl", "Play between midnight and 5 AM", "ghost", 1, |f| f.night.into()),
    new("morning", "Early bird", "Start playing between 5 and 8 AM", "mountain", 1, |f| f.morning.into()),
    new("comeback", "Long time no see", "Return to a game after 30 days", "castle", 1, |f| f.comeback.into()),
    new("completed-1", "The end", "Mark a game as completed", "target", 1, |f| f.completed),
    new("completed-10", "Finisher", "Mark 10 games as completed", "swords", 10, |f| f.completed),
    new("completed-25", "Trophy hunter", "Mark 25 games as completed", "trophy", 25, |f| f.completed),
    new("games-10", "Collector", "Have 10 games in the launcher", "box", 10, |f| f.games),
    new("games-50", "Hoarder", "Have 50 games in the launcher", "skull", 50, |f| f.games),
    new("favorites-5", "High five", "Have 5 favorite games", "music", 5, |f| f.favorites),
    new("library", "Librarian", "Make your own library", "folder", 1, |f| f.libraries),
    new("notes", "Note to self", "Write a note about a game", "brain", 1, |f| f.notes),
    new("custom", "Tinkerer", "Add a web, command or search game", "bot", 1, |f| f.custom),
];

const fn new(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    icon: &'static str,
    goal: u64,
    progress: fn(&Facts) -> u64,
) -> Achievement {
    Achievement {
        id,
        name,
        description,
        icon,
        goal,
        progress,
    }
}

/// Everything about a library that achievements look at.
#[derive(Debug, Default, PartialEq)]
struct Facts {
    games: u64,
    played: u64,
    favorites: u64,
    completed: u64,
    notes: u64,
    custom: u64,
    libraries: u64,
    /// Playtimes are in seconds.
    total: u64,
    longest_game: u64,
    longest_session: u64,
    /// The most days in a row something was played.
    streak: u64,
    most_in_a_day: u64,
    night: bool,
    morning: bool,
    comeback: bool,
}

impl Facts {
    fn of(library: &Library) -> Self {
        let games = &library.games;
        let count = |test: fn(&library::Game) -> bool| games.iter().filter(|g| test(g)).count();
        let mut facts = Self {
            games: games.len() as u64,
            played: count(|g| g.last_played.is_some() || g.play_seconds > 0) as u64,
            favorites: count(|g| g.favorite) as u64,
            completed: count(|g| g.status == Status::Completed) as u64,
            notes: count(|g| !g.notes.trim().is_empty()) as u64,
            custom: count(|g| !g.command.is_empty() || !g.recipe.is_empty()) as u64,
            libraries: library.collections.len() as u64,
            total: games.iter().map(|g| g.play_seconds).sum(),
            longest_game: games.iter().map(|g| g.play_seconds).max().unwrap_or(0),
            ..Self::default()
        };

        let mut days: BTreeMap<NaiveDate, HashSet<u64>> = BTreeMap::new();
        let mut last_end: HashMap<u64, u64> = HashMap::new();
        let mut sessions: Vec<_> = library.sessions.iter().collect();
        sessions.sort_by_key(|s| s.started);
        for session in sessions {
            let end = session.started + session.seconds;
            let (first, last) = (library::local(session.started), library::local(end));
            facts.longest_session = facts.longest_session.max(session.seconds);
            facts.night |= first.hour() < 5 || last.date_naive() > first.date_naive();
            facts.morning |= (5..8).contains(&first.hour());
            for day in [first.date_naive(), last.date_naive()] {
                days.entry(day).or_default().insert(session.game);
            }
            let before = last_end.entry(session.game).or_insert(end);
            facts.comeback |= session.started.saturating_sub(*before) >= 30 * 24 * HOUR;
            *before = end.max(*before);
        }
        facts.most_in_a_day = days.values().map(HashSet::len).max().unwrap_or(0) as u64;
        facts.streak = longest_streak(&days.into_keys().collect());
        facts
    }
}

fn longest_streak(days: &BTreeSet<NaiveDate>) -> u64 {
    let (mut best, mut run, mut before) = (0, 0, None);
    for &day in days {
        run = if before == day.pred_opt() && before.is_some() {
            run + 1
        } else {
            1
        };
        best = best.max(run);
        before = Some(day);
    }
    best
}

/// Marks what was newly earned and returns it. What was earned once stays so,
/// whatever happens to the library.
pub fn unlock(library: &mut Library) -> Vec<&'static Achievement> {
    let facts = Facts::of(library);
    let unlocked = &mut library.settings.achievements;
    let mut earned = Vec::new();
    for achievement in &ALL {
        if !unlocked.contains_key(achievement.id)
            && (achievement.progress)(&facts) >= achievement.goal
        {
            unlocked.insert(achievement.id.into(), library::now());
            earned.push(achievement);
        }
    }
    earned
}

pub fn show(ui: &mut Ui, library: &Library) {
    let facts = Facts::of(library);
    let unlocked = &library.settings.achievements;
    // The latest first, then those still to get.
    let (mut earned, open): (Vec<_>, Vec<_>) = ALL
        .iter()
        .map(|a| (a, unlocked.get(a.id).copied()))
        .partition(|a| a.1.is_some());
    earned.sort_by_key(|a| std::cmp::Reverse(a.1));

    panel(ui, "Launcher achievements", |ui| {
        note(ui, &format!("{} of {} unlocked", earned.len(), ALL.len()));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
        bar(ui.painter(), rect, earned.len() as f32 / ALL.len() as f32);
        note(
            ui,
            "Playtime counts once a game is closed. Achievements are yours to keep, even if you remove a game.",
        );
    });
    let all: Vec<_> = earned.into_iter().chain(open).collect();
    grid(ui, &all, |card, (achievement, since)| {
        let foot = if since.is_some() {
            Foot::Unlocked(*since)
        } else {
            let done = (achievement.progress)(&facts) as f32 / achievement.goal as f32;
            Foot::Progress(done, achievement.progress_label(&facts))
        };
        card.show(
            Badge::Symbol(achievement.symbol()),
            achievement.name,
            achievement.description,
            foot,
        );
    });
}

/// Lays out a card per item, in two columns if there is room.
pub fn grid<T>(ui: &mut Ui, items: &[T], mut show: impl FnMut(Card, &T)) {
    let columns = if ui.available_width() < 620.0 { 1 } else { 2 };
    let width = (ui.available_width() - GAP * (columns - 1) as f32) / columns as f32;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for row in items.chunks(columns) {
            ui.horizontal(|ui| {
                for item in row {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 84.0), Sense::hover());
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    show(Card { rect, painter }, item);
                }
            });
        }
    });
}

pub enum Badge<'a> {
    Symbol(char),
    Picture(&'a TextureHandle),
}

/// The last line of a card.
pub enum Foot {
    /// With the time, if that is known.
    Unlocked(Option<u64>),
    /// From 0 to 1, and in words.
    Progress(f32, String),
    Locked,
}

/// The place for one achievement.
pub struct Card {
    rect: Rect,
    painter: Painter,
}

impl Card {
    pub fn is_visible(&self) -> bool {
        self.painter.clip_rect().is_positive()
    }

    pub fn show(self, icon: Badge, name: &str, description: &str, foot: Foot) {
        if !self.is_visible() {
            return;
        }
        let Self { rect, painter } = self;
        let earned = matches!(foot, Foot::Unlocked(_));
        let (edge, name_color) = if earned {
            (theme::accent().gamma_multiply(0.55), theme::TEXT)
        } else {
            (theme::LINE, theme::MUTED)
        };
        painter.rect_filled(rect, 14, theme::SIDEBAR);
        painter.rect_stroke(rect, 14, Stroke::new(1.0, edge), StrokeKind::Inside);
        let center = pos2(rect.left() + 42.0, rect.center().y);
        match icon {
            Badge::Symbol(symbol) => badge(&painter, center, symbol, earned),
            Badge::Picture(picture) => {
                let place = Rect::from_center_size(center, vec2(52.0, 52.0));
                theme::image(&painter, place, picture, 10, 0.5);
            }
        }

        let (left, right) = (rect.left() + 80.0, rect.right() - 16.0);
        let top = rect.top() + 13.0;
        line(&painter, pos2(left, top), right, name, 14.0, name_color);
        let below = pos2(left, top + 21.0);
        line(&painter, below, right, description, 12.5, theme::MUTED);
        let foot_at = top + 50.0;
        match foot {
            Foot::Unlocked(since) => {
                let text = since.map_or_else(
                    || "Unlocked".to_owned(),
                    |s| library::local(s).format("Unlocked %b %-d, %Y").to_string(),
                );
                painter.text(
                    pos2(left, foot_at),
                    Align2::LEFT_CENTER,
                    text,
                    regular(11.5),
                    theme::accent_hover(),
                );
            }
            Foot::Progress(done, text) => {
                let label = painter.text(
                    pos2(right, foot_at),
                    Align2::RIGHT_CENTER,
                    text,
                    regular(11.5),
                    theme::MUTED,
                );
                let track = Rect::from_min_max(
                    pos2(left, foot_at - 3.0),
                    pos2(label.left() - 12.0, foot_at + 3.0),
                );
                bar(&painter, track, done);
            }
            Foot::Locked => {
                painter.text(
                    pos2(left, foot_at),
                    Align2::LEFT_CENTER,
                    "Locked",
                    regular(11.5),
                    theme::MUTED,
                );
            }
        }
    }
}

/// One line of text that is cut off at `right`.
pub fn line(painter: &Painter, at: Pos2, right: f32, text: &str, size: f32, color: Color32) {
    let font = if size > 13.0 {
        semibold(size)
    } else {
        regular(size)
    };
    let mut job = LayoutJob::single_section(text.into(), TextFormat::simple(font, color));
    job.wrap.max_width = right - at.x;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter.galley(at, galley, color);
}

/// A bar filled from 0 to 1.
pub fn bar(painter: &Painter, track: Rect, part: f32) {
    let radius = (track.height() / 2.0) as u8;
    painter.rect_filled(track, radius, theme::SURFACE_HOVER);
    let part = part.clamp(0.0, 1.0);
    if part > 0.0 {
        let width = (track.width() * part).max(track.height());
        let filled = Rect::from_min_size(track.min, vec2(width, track.height()));
        painter.rect_filled(filled, radius, theme::accent());
    }
}

fn badge(painter: &Painter, center: Pos2, symbol: char, earned: bool) {
    let (fill, color) = if earned {
        (theme::accent(), Color32::WHITE)
    } else {
        (theme::SURFACE, theme::MUTED.gamma_multiply(0.7))
    };
    painter.circle_filled(center, 24.0, fill);
    theme::icon(painter, symbol, center, 22.0, color);
}

/// The contents of the message shown when something was earned.
pub fn toast(ui: &mut Ui, earned: &[&Achievement]) {
    let (title, text) = match earned {
        [one] => (one.name.to_owned(), one.description.to_owned()),
        many => {
            let names: Vec<_> = many.iter().map(|a| a.name).collect();
            (format!("{} achievements", many.len()), names.join(", "))
        }
    };
    let symbol = match earned {
        [one] => one.symbol(),
        _ => icons::ACHIEVEMENTS,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(320.0, 64.0), Sense::hover());
    let painter = ui.painter();
    badge(
        painter,
        pos2(rect.left() + 26.0, rect.center().y),
        symbol,
        true,
    );
    let left = rect.left() + 66.0;
    painter.text(
        pos2(left, rect.top() + 2.0),
        Align2::LEFT_TOP,
        "UNLOCKED",
        semibold(10.0),
        theme::accent_hover(),
    );
    painter.text(
        pos2(left, rect.top() + 16.0),
        Align2::LEFT_TOP,
        title,
        display(17.0),
        theme::TEXT,
    );
    line(
        painter,
        pos2(left, rect.top() + 42.0),
        rect.right(),
        &text,
        12.5,
        theme::MUTED,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Session;
    use chrono::{Local, TimeZone};

    /// A moment in January 2026, in local time.
    fn at(day: u32, hour: u32) -> u64 {
        let time = Local.with_ymd_and_hms(2026, 1, day, hour, 0, 0).unwrap();
        time.timestamp() as u64
    }

    fn played(sessions: &[(u64, u64, u64)]) -> Library {
        let mut library = Library::default();
        for &(game, started, seconds) in sessions {
            library.sessions.push(Session {
                game,
                started,
                seconds,
            });
        }
        library
    }

    fn names(earned: &[&Achievement]) -> Vec<&'static str> {
        earned.iter().map(|a| a.id).collect()
    }

    #[test]
    fn definitions_are_sound() {
        let ids: HashSet<_> = ALL.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), ALL.len());
        for a in &ALL {
            assert!(icons::LIBRARY.iter().any(|i| i.0 == a.icon), "{}", a.icon);
            // An empty library has earned nothing.
            assert!((a.progress)(&Facts::default()) < a.goal, "{}", a.id);
        }
        assert!(unlock(&mut Library::default()).is_empty());
    }

    #[test]
    fn earned_once_and_kept() {
        let mut library = Library::default();
        let id = library.add("A".into(), "a".into());
        library.get_mut(id).unwrap().status = Status::Completed;
        library.record(id, HOUR);
        let earned = names(&unlock(&mut library));
        for expected in ["first-launch", "hours-1", "completed-1"] {
            assert!(earned.contains(&expected), "{expected}");
        }
        assert!(!earned.contains(&"hours-10"));
        assert!(unlock(&mut library).is_empty());
        library.remove(id);
        assert!(unlock(&mut library).is_empty());
        assert!(library.settings.achievements.contains_key("hours-1"));
    }

    #[test]
    fn sessions_are_read_right() {
        let facts = Facts::of(&played(&[
            // Out of order, with a gap after the 3rd.
            (1, at(3, 12), 60),
            (1, at(1, 12), 60),
            (2, at(2, 12), 4 * HOUR),
            (3, at(2, 18), 60),
            (1, at(5, 12), 60),
        ]));
        assert_eq!(facts.streak, 3);
        assert_eq!(facts.most_in_a_day, 2);
        assert_eq!(facts.longest_session, 4 * HOUR);
        assert!(!facts.night && !facts.morning && !facts.comeback);

        assert!(Facts::of(&played(&[(1, at(1, 2), 60)])).night);
        assert!(Facts::of(&played(&[(1, at(1, 6), 60)])).morning);
        // Past midnight counts for the night and for both days.
        let late = Facts::of(&played(&[(1, at(1, 23), 2 * HOUR)]));
        assert!(late.night);
        assert_eq!(late.streak, 2);

        let gap = |game| Facts::of(&played(&[(1, at(1, 12), 60), (game, at(31, 13), 60)]));
        assert!(gap(1).comeback);
        assert!(!gap(2).comeback);
    }

    #[test]
    fn progress_is_readable() {
        let label = |id: &str, facts: &Facts| {
            let found = ALL.iter().find(|a| a.id == id).unwrap();
            found.progress_label(facts)
        };
        let facts = Facts {
            total: 10 * HOUR - 1,
            games: 70,
            ..Facts::default()
        };
        assert_eq!(label("hours-10", &facts), "9.9 of 10 h");
        assert_eq!(label("hours-1", &facts), "1 of 1 h");
        assert_eq!(label("games-50", &facts), "50 of 50");
    }
}
