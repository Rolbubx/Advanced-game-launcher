//! The user's preferences and the page to change them.

use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use serde::{Deserialize, Serialize};

use crate::achievements::Unlocked;
use crate::page::{note, panel};
use crate::theme;
use crate::{shortcuts, update};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    /// A name from `theme::ACCENTS`.
    pub accent: String,
    /// The narrowest a game card may be, in points.
    pub card_width: f32,
    pub minimize_on_launch: bool,
    pub check_updates: bool,
    pub controller: bool,
    /// The id the next added game gets.
    pub next_id: u64,
    /// Not a preference, but kept here to travel with the library.
    pub achievements: Unlocked,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            accent: "violet".into(),
            card_width: 160.0,
            minimize_on_launch: false,
            check_updates: true,
            controller: true,
            next_id: 1,
            achievements: Unlocked::new(),
        }
    }
}

pub const CARD_WIDTHS: std::ops::RangeInclusive<f32> = 120.0..=260.0;

/// What the page wants from the app after a frame.
pub enum Request {
    /// The settings changed and should be stored.
    Changed,
    CheckForUpdates,
    ExportBackup,
    RestoreBackup,
    OpenDataFolder,
    /// Start with Windows, or stop doing so.
    Autostart(bool),
}

pub fn show(ui: &mut Ui, settings: &mut Settings, autostart: bool) -> Option<Request> {
    let before = settings.clone();
    let mut request = None;
    panel(ui, "Appearance", |ui| {
        ui.horizontal(|ui| {
            ui.label("Accent color");
            for accent in &theme::ACCENTS {
                if swatch(ui, accent.color, settings.accent == accent.name)
                    .on_hover_text(accent.label)
                    .clicked()
                {
                    settings.accent = accent.name.into();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Cover size");
            ui.spacing_mut().slider_width = 200.0;
            ui.add(egui::Slider::new(&mut settings.card_width, CARD_WIDTHS).show_value(false));
        });
        note(
            ui,
            "Keyboard: arrows move, Enter opens and plays, Space plays, F marks a favorite, \
             Escape goes back, F11 is fullscreen.",
        );
    });
    panel(ui, "Playing", |ui| {
        ui.checkbox(
            &mut settings.minimize_on_launch,
            "Minimize the launcher when a game starts",
        );
        ui.checkbox(&mut settings.controller, "Navigate with a controller");
        note(
            ui,
            "A opens and plays, B goes back, X plays right away, Y marks a favorite. \
             The shoulder buttons switch views.",
        );
    });
    panel(ui, "Startup and updates", |ui| {
        if shortcuts::autostart_supported() {
            let mut on = autostart;
            if ui
                .checkbox(&mut on, "Start with Windows, minimized")
                .changed()
            {
                request = Some(Request::Autostart(on));
            }
        }
        ui.checkbox(&mut settings.check_updates, "Look for updates at startup");
        ui.horizontal(|ui| {
            ui.label(format!("Version {}", update::CURRENT));
            if update::supported() && ui.button("Check for updates").clicked() {
                request = Some(Request::CheckForUpdates);
            }
        });
    });
    panel(ui, "Your data", |ui| {
        note(
            ui,
            "A copy of your library is kept for each of the last 7 days you used the launcher.",
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Save a backup…").clicked() {
                request = Some(Request::ExportBackup);
            }
            if ui.button("Restore a backup…").clicked() {
                request = Some(Request::RestoreBackup);
            }
            if ui.button("Open data folder").clicked() {
                request = Some(Request::OpenDataFolder);
            }
        });
    });
    request.or_else(|| (*settings != before).then_some(Request::Changed))
}

fn swatch(ui: &mut Ui, color: Color32, chosen: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    ui.painter().rect_filled(rect.shrink(3.0), 8, color);
    if chosen || response.hovered() {
        let ring = if chosen { theme::TEXT } else { theme::MUTED };
        ui.painter()
            .rect_stroke(rect, 10, Stroke::new(2.0, ring), StrokeKind::Inside);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The question before replacing everything with a backup.
pub fn restore_warning(ui: &mut Ui) {
    ui.label(
        RichText::new(
            "Your games, libraries, history and settings are replaced by the backup's. \
             The current ones are set aside as backups\\before-restore.db.",
        )
        .color(theme::MUTED),
    );
}
