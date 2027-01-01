//! The launcher's own controls: buttons, navigation, banner and game cards.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, text::LayoutJob, text::TextFormat, vec2,
};

use crate::art::Cover;
use crate::library::{Collection, Game, last_played_label, playtime_label};
use crate::theme::{self, display, regular, semibold};

pub enum Action {
    Open(u64),
    Play(u64),
    ToggleFavorite(u64),
    AskRemove(u64),
    ChooseCover(u64),
    /// File a game in a library, or take it out of any.
    Move(u64, Option<u64>),
}

fn hand(response: Response) -> Response {
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// One line of text cut with an ellipsis at `width`.
fn line(painter: &Painter, pos: Pos2, text: &str, format: TextFormat, width: f32) {
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter.galley(pos, galley, theme::TEXT);
}

pub fn primary_button(ui: &mut Ui, symbol: char, label: &str, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let hover = ui
        .ctx()
        .animate_bool(response.id, response.hovered() && enabled);
    let fill = if enabled {
        theme::ACCENT.lerp_to_gamma(theme::ACCENT_HOVER, hover)
    } else {
        theme::SURFACE
    };
    let painter = ui.painter();
    if enabled {
        let light = theme::ACCENT.gamma_multiply(0.25 + 0.3 * hover);
        theme::shadow(painter, rect, 12, light, 22);
    }
    painter.rect_filled(rect, 12, fill);
    let ink = if enabled {
        Color32::WHITE
    } else {
        theme::MUTED
    };
    let galley = painter.layout_no_wrap(label.to_owned(), semibold(14.0), ink);
    let left = rect.center().x - (galley.size().x + 22.0) / 2.0;
    theme::icon(
        painter,
        symbol,
        pos2(left + 6.0, rect.center().y),
        13.0,
        ink,
    );
    let text = pos2(left + 22.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(text, galley, ink);
    hand(response)
}

pub fn nav_item(ui: &mut Ui, symbol: char, label: &str, count: usize, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let hover = ui.ctx().animate_bool(response.id, response.hovered());
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 10, theme::ACCENT.gamma_multiply(0.18));
    } else {
        painter.rect_filled(rect, 10, theme::SURFACE.gamma_multiply(hover));
    }
    let color = if active {
        theme::TEXT
    } else {
        theme::MUTED.lerp_to_gamma(theme::TEXT, hover)
    };
    let tint = if active { theme::ACCENT_HOVER } else { color };
    theme::icon(
        painter,
        symbol,
        rect.left_center() + vec2(20.0, 0.0),
        15.0,
        tint,
    );
    painter.text(
        rect.left_center() + vec2(40.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        if active {
            semibold(13.5)
        } else {
            regular(13.5)
        },
        color,
    );
    painter.text(
        rect.right_center() - vec2(12.0, 0.0),
        Align2::RIGHT_CENTER,
        count,
        semibold(11.5),
        theme::MUTED,
    );
    hand(response)
}

/// A favorite in the sidebar: thumbnail and name.
pub fn shortcut(ui: &mut Ui, game: &Game, art: &Cover, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let painter = ui.painter();
    if active || response.hovered() {
        painter.rect_filled(rect, 10, theme::SURFACE);
    }
    let thumb = Rect::from_min_size(rect.min + vec2(8.0, 5.0), vec2(21.0, 28.0));
    theme::image(painter, thumb, &art.texture, 5, 0.5);
    line(
        painter,
        pos2(thumb.right() + 10.0, rect.center().y - 8.0),
        &game.name,
        TextFormat::simple(regular(13.0), theme::TEXT),
        rect.right() - thumb.right() - 16.0,
    );
    hand(response)
}

fn favorite_button(ui: &mut Ui, id: egui::Id, center: Pos2, favorite: bool) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat(34.0));
    let response = ui.interact(area, id, Sense::click());
    let fill = Color32::from_black_alpha(if response.hovered() { 200 } else { 120 });
    ui.painter().circle_filled(center, 17.0, fill);
    ui.painter().circle_stroke(
        center,
        17.0,
        Stroke::new(1.0, Color32::from_white_alpha(35)),
    );
    let color = if favorite {
        theme::DANGER
    } else {
        Color32::WHITE
    };
    theme::heart(ui.painter(), center, 15.0, favorite, color);
    hand(response)
}

/// Large banner for the featured game.
pub fn hero(ui: &mut Ui, game: &Game, art: &Cover, running: bool, action: &mut Option<Action>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 264.0), Sense::hover());
    let painter = ui.painter().clone();
    theme::shadow(&painter, rect, 18, Color32::from_black_alpha(150), 30);
    theme::image(&painter, rect, &art.texture, 18, 0.35);

    let left = rect.left() + 30.0;
    let kicker = if running {
        "NOW PLAYING"
    } else if game.last_played.is_some() {
        "JUMP BACK IN"
    } else {
        "READY TO PLAY"
    };
    let galley = painter.layout_no_wrap(kicker.into(), semibold(10.5), Color32::WHITE);
    let pill = Rect::from_min_size(
        pos2(left, rect.top() + 28.0),
        galley.size() + vec2(20.0, 10.0),
    );
    painter.rect_filled(pill, 20, Color32::from_white_alpha(30));
    painter.galley(pill.min + vec2(10.0, 5.0), galley, Color32::WHITE);

    line(
        &painter,
        pos2(left - 2.0, rect.top() + 66.0),
        &game.name,
        TextFormat::simple(display(44.0), Color32::WHITE),
        rect.width() * 0.75,
    );

    let stats = [
        ("PLAYTIME", playtime_label(game.play_seconds)),
        ("LAST PLAYED", last_played_label(game.last_played)),
    ];
    for (i, (label, value)) in stats.into_iter().enumerate() {
        let x = left + i as f32 * 150.0;
        painter.text(
            pos2(x, rect.top() + 134.0),
            Align2::LEFT_TOP,
            label,
            semibold(10.0),
            Color32::from_white_alpha(130),
        );
        painter.text(
            pos2(x, rect.top() + 150.0),
            Align2::LEFT_TOP,
            value,
            semibold(15.0),
            Color32::WHITE,
        );
    }

    let button = Rect::from_min_size(pos2(left, rect.bottom() - 72.0), vec2(164.0, 46.0));
    let id = ui.scope_id().with("hero");
    let response = ui.interact(button, id.with("play"), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool(response.id, response.hovered() && !running);
    let ink = if running { Color32::WHITE } else { theme::BG };
    if running {
        painter.rect_filled(button, 13, Color32::from_black_alpha(130));
    } else {
        let light = Color32::from_white_alpha((20.0 + 40.0 * hover) as u8);
        theme::shadow(&painter, button, 13, light, 26);
        let fill = Color32::from_rgb(225, 227, 240).lerp_to_gamma(Color32::WHITE, hover);
        painter.rect_filled(button, 13, fill);
        theme::play_shape(&painter, button.center() - vec2(30.0, 0.0), 14.0, ink);
    }
    painter.text(
        button.center() + vec2(if running { 0.0 } else { 12.0 }, 0.0),
        Align2::CENTER_CENTER,
        if running { "Running…" } else { "Play" },
        semibold(16.0),
        ink,
    );
    if hand(response).clicked() {
        *action = Some(Action::Play(game.id));
    }

    let center = pos2(button.right() + 29.0, button.center().y);
    if favorite_button(ui, id.with("favorite"), center, game.favorite).clicked() {
        *action = Some(Action::ToggleFavorite(game.id));
    }
}

pub const CARD_CAPTION: f32 = 30.0;

/// A game poster with its title, and playtime underneath.
#[expect(clippy::too_many_arguments)]
pub fn card(
    ui: &mut Ui,
    game: &Game,
    art: &Cover,
    width: f32,
    selected: bool,
    running: bool,
    libraries: &[Collection],
    action: &mut Option<Action>,
) {
    let cover_h = (width * 1.5).floor();
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, cover_h + CARD_CAPTION), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let hovered = ui.rect_contains_pointer(rect);
    let t = ui.ctx().animate_bool_with_time(response.id, hovered, 0.14);
    let cover = Rect::from_min_size(rect.min, vec2(width, cover_h))
        .translate(vec2(0.0, -4.0 * t))
        .expand(3.0 * t);

    let painter = ui.painter().clone();
    let shade = Color32::from_black_alpha((90.0 + 90.0 * t) as u8);
    theme::shadow(&painter, cover, 14, shade, (14.0 + 16.0 * t) as u8);
    theme::image(&painter, cover, &art.texture, 14, 0.5);
    if selected {
        painter.rect_stroke(
            cover,
            14,
            Stroke::new(2.0, theme::ACCENT_HOVER),
            StrokeKind::Outside,
        );
    }

    // Title, bottom-aligned on the poster, at most two lines. Steam posters
    // already show their logo.
    if !art.has_title {
        let mut job = LayoutJob::single_section(
            game.name.clone(),
            TextFormat::simple(display((width * 0.11).min(21.0)), Color32::WHITE),
        );
        job.wrap.max_width = width - 24.0;
        job.wrap.max_rows = 2;
        let title = painter.layout_job(job);
        let pos = pos2(cover.left() + 12.0, cover.bottom() - 12.0 - title.size().y);
        painter.galley(pos, title, Color32::WHITE);
    }

    let (caption, color) = if running {
        ("Running…".to_owned(), theme::ACCENT_HOVER)
    } else {
        (playtime_label(game.play_seconds), theme::MUTED)
    };
    painter.text(
        pos2(rect.left() + 3.0, rect.top() + cover_h + 10.0),
        Align2::LEFT_TOP,
        caption,
        regular(12.0),
        color,
    );

    // Buttons drawn on top of the poster take the click before the card does.
    let mut clicked_button = false;
    if hovered || game.favorite {
        let center = cover.right_top() + vec2(-25.0, 25.0);
        if favorite_button(ui, response.id.with("favorite"), center, game.favorite).clicked() {
            *action = Some(Action::ToggleFavorite(game.id));
            clicked_button = true;
        }
    }
    if hovered && !running {
        let center = cover.center() - vec2(0.0, cover_h * 0.06);
        let area = Rect::from_center_size(center, Vec2::splat(56.0));
        let play = ui.interact(area, response.id.with("play"), Sense::click());
        let radius = if play.hovered() { 29.0 } else { 26.0 };
        theme::shadow(&painter, area, 28, Color32::from_black_alpha(150), 24);
        painter.circle_filled(center, radius, theme::ACCENT);
        theme::play_shape(&painter, center + vec2(1.0, 0.0), 18.0, Color32::WHITE);
        if hand(play).clicked() {
            *action = Some(Action::Play(game.id));
            clicked_button = true;
        }
    }

    let response = hand(response);
    if !clicked_button && response.clicked() {
        *action = Some(Action::Open(game.id));
    }
    response.context_menu(|ui| {
        if ui.button("View details").clicked() {
            *action = Some(Action::Open(game.id));
        }
        if ui.button("Play").clicked() {
            *action = Some(Action::Play(game.id));
        }
        let label = if game.favorite {
            "Remove from favorites"
        } else {
            "Add to favorites"
        };
        if ui.button(label).clicked() {
            *action = Some(Action::ToggleFavorite(game.id));
        }
        if ui.button("Change cover…").clicked() {
            *action = Some(Action::ChooseCover(game.id));
        }
        if !libraries.is_empty() {
            ui.menu_button("Move to library", |ui| {
                let none = std::iter::once((None, "None"));
                let named = libraries.iter().map(|c| (Some(c.id), c.name.as_str()));
                for (id, name) in none.chain(named) {
                    if ui.radio(game.library_id == id, name).clicked() {
                        *action = Some(Action::Move(game.id, id));
                        ui.close();
                    }
                }
            });
        }
        if ui.button("Remove from launcher").clicked() {
            *action = Some(Action::AskRemove(game.id));
        }
    });
}
