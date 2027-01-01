//! The statistics page: totals, the last two weeks and the most played games.

use chrono::{Days, NaiveDate};
use eframe::egui::{
    self, Align2, CornerRadius, Rect, RichText, Sense, Stroke, Ui, pos2, text::LayoutJob,
    text::TextFormat, vec2,
};

use crate::library::{self, Game, Library, Status, playtime_label};
use crate::page::{note, panel};
use crate::theme::{self, display, regular, semibold};

const DAYS: usize = 14;

/// Seconds played on each of the last `DAYS` days, oldest first.
fn per_day(library: &Library, today: NaiveDate) -> [u64; DAYS] {
    let mut days = [0; DAYS];
    for session in library.sessions.iter().rev() {
        let age = (today - library::day_of(session.started)).num_days();
        if let Ok(age) = usize::try_from(age)
            && age < DAYS
        {
            days[DAYS - 1 - age] += session.seconds;
        }
    }
    days
}

/// A short duration; unlike a game's label, zero is just zero.
fn duration(seconds: u64) -> String {
    match seconds {
        0 => "0 min".into(),
        _ => playtime_label(seconds),
    }
}

/// Returns the game that was clicked.
pub fn show(ui: &mut Ui, library: &Library) -> Option<u64> {
    let today = library::day_of(library::now());
    let days = per_day(library, today);
    let total: u64 = library.games.iter().map(|g| g.play_seconds).sum();
    let played = library.games.iter().filter(|g| g.play_seconds > 0).count();
    let completed = library
        .games
        .iter()
        .filter(|g| g.status == Status::Completed)
        .count();
    let tiles = [
        ("Total playtime", duration(total)),
        ("Last 7 days", duration(days[DAYS - 7..].iter().sum())),
        (
            "Games played",
            format!("{played} of {}", library.games.len()),
        ),
        ("Completed", completed.to_string()),
    ];
    ui.columns(tiles.len(), |columns| {
        for (ui, (label, value)) in columns.iter_mut().zip(tiles) {
            tile(ui, label, &value);
        }
    });
    ui.add_space(8.0);
    panel(ui, "Playtime per day, last two weeks", |ui| {
        if days.iter().all(|&s| s == 0) {
            note(
                ui,
                "Nothing yet. Days fill in as you play from the launcher.",
            );
        } else {
            daily_chart(ui, &days, today);
        }
    });

    let mut games: Vec<&Game> = library
        .games
        .iter()
        .filter(|g| g.play_seconds > 0 && !g.hidden)
        .collect();
    games.sort_by_key(|g| std::cmp::Reverse(g.play_seconds));
    games.truncate(8);
    let mut clicked = None;
    panel(ui, "Most played", |ui| {
        let Some(most) = games.first().map(|g| g.play_seconds) else {
            note(ui, "Play something first.");
            return;
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        for game in games {
            if ranked(ui, game, most) {
                clicked = Some(game.id);
            }
        }
    });
    clicked
}

fn tile(ui: &mut Ui, label: &str, value: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 78.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 14, theme::SIDEBAR);
    painter.rect_stroke(
        rect,
        14,
        Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.min + vec2(16.0, 15.0),
        Align2::LEFT_TOP,
        label,
        regular(12.5),
        theme::MUTED,
    );
    painter.text(
        rect.min + vec2(16.0, 36.0),
        Align2::LEFT_TOP,
        value,
        display(22.0),
        theme::TEXT,
    );
}

/// Round hours (or minutes) for the top of the axis, at least `seconds`.
fn axis_top(seconds: u64) -> u64 {
    const STEPS: [u64; 10] = [10, 30, 60, 120, 240, 480, 720, 960, 1200, 1440];
    let minutes = seconds.div_ceil(60);
    let step = STEPS.into_iter().find(|&s| s >= minutes);
    step.unwrap_or(minutes.next_multiple_of(240)) * 60
}

fn axis_label(seconds: u64) -> String {
    match seconds {
        0 => "0".into(),
        s if s % 3600 == 0 => format!("{} h", s / 3600),
        s => format!("{} min", s / 60),
    }
}

fn daily_chart(ui: &mut Ui, days: &[u64; DAYS], today: NaiveDate) {
    const AXIS: f32 = 48.0;
    const FOOT: f32 = 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), Sense::hover());
    let plot = Rect::from_min_max(
        rect.min + vec2(AXIS, 18.0),
        pos2(rect.right(), rect.bottom() - FOOT),
    );
    let painter = ui.painter().clone();
    let top = axis_top(days.iter().copied().max().unwrap_or(0));
    for part in [0, 1, 2] {
        let y = egui::lerp(plot.bottom()..=plot.top(), part as f32 / 2.0);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, theme::LINE));
        painter.text(
            pos2(plot.left() - 10.0, y),
            Align2::RIGHT_CENTER,
            axis_label(top * part / 2),
            regular(11.0),
            theme::MUTED,
        );
    }

    let slot = plot.width() / DAYS as f32;
    let peak = (0..DAYS).rev().max_by_key(|&i| days[i]);
    for (i, &seconds) in days.iter().enumerate() {
        let date = today
            .checked_sub_days(Days::new((DAYS - 1 - i) as u64))
            .unwrap_or(today);
        let area = Rect::from_min_max(
            pos2(plot.left() + slot * i as f32, rect.top()),
            pos2(plot.left() + slot * (i + 1) as f32, rect.bottom()),
        );
        // The whole column reacts, so that small bars are easy to hit.
        let response = ui.interact(area, ui.scope_id().with(("day", i)), Sense::hover());
        let height = plot.height() * seconds as f32 / top as f32;
        let bar = Rect::from_min_max(
            pos2(
                area.center().x - (slot * 0.3).min(12.0),
                plot.bottom() - height,
            ),
            pos2(area.center().x + (slot * 0.3).min(12.0), plot.bottom()),
        );
        if seconds > 0 {
            let fill = if response.hovered() {
                theme::accent_hover()
            } else {
                theme::accent()
            };
            let rounding = CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            };
            painter.rect_filled(bar, rounding, fill);
        }
        if peak == Some(i) {
            painter.text(
                bar.center_top() - vec2(0.0, 4.0),
                Align2::CENTER_BOTTOM,
                duration(seconds),
                semibold(11.5),
                theme::TEXT,
            );
        }
        // Every other day, always including today.
        if (DAYS - 1 - i).is_multiple_of(2) {
            let label = if i == DAYS - 1 {
                "Today".to_owned()
            } else {
                date.format("%b %-d").to_string()
            };
            painter.text(
                pos2(area.center().x, rect.bottom()),
                Align2::CENTER_BOTTOM,
                label,
                regular(11.0),
                theme::MUTED,
            );
        }
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(duration(seconds)).font(semibold(14.0)));
            note(ui, &date.format("%A, %B %-d").to_string());
        });
    }
}

/// One line of the ranking: name, bar and playtime.
fn ranked(ui: &mut Ui, game: &Game, most: u64) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 8, theme::SURFACE);
    }
    let name_width = (rect.width() * 0.3).min(220.0);
    let mut job = LayoutJob::single_section(
        game.name.clone(),
        TextFormat::simple(regular(13.0), theme::TEXT),
    );
    job.wrap.max_width = name_width - 16.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let name = painter.layout_job(job);
    let middle = rect.center().y;
    painter.galley(
        pos2(rect.left() + 8.0, middle - name.size().y / 2.0),
        name,
        theme::TEXT,
    );
    let room = rect.width() - name_width - 80.0;
    let width = (room * game.play_seconds as f32 / most as f32).max(3.0);
    let bar = Rect::from_min_size(
        pos2(rect.left() + name_width, middle - 6.0),
        vec2(width, 12.0),
    );
    let rounding = CornerRadius {
        nw: 0,
        sw: 0,
        ne: 4,
        se: 4,
    };
    painter.rect_filled(bar, rounding, theme::accent());
    painter.text(
        pos2(bar.right() + 10.0, middle),
        Align2::LEFT_CENTER,
        playtime_label(game.play_seconds),
        regular(12.5),
        theme::MUTED,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_fall_on_their_day() {
        let mut library = Library::default();
        let id = library.add("A".into(), "a".into());
        library.record(id, 60);
        library.record(id, 30);
        let today = library::day_of(library.sessions[0].started);
        let days = per_day(&library, today);
        assert_eq!(days[DAYS - 1], 90);
        assert_eq!(days[..DAYS - 1], [0; DAYS - 1]);
        // Old enough to fall off, or dated in the future by a wrong clock.
        let later = today.checked_add_days(Days::new(DAYS as u64)).unwrap();
        assert_eq!(per_day(&library, later), [0; DAYS]);
        let earlier = today.checked_sub_days(Days::new(1)).unwrap();
        assert_eq!(per_day(&library, earlier), [0; DAYS]);
    }

    #[test]
    fn axis_is_round_and_covers_the_data() {
        assert_eq!(axis_label(axis_top(1)), "10 min");
        assert_eq!(axis_label(axis_top(3 * 3600)), "4 h");
        assert_eq!(axis_label(axis_top(25 * 3600)), "28 h");
    }
}
