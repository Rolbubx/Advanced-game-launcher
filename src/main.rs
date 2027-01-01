// Hide the console window behind the app in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod art;
mod collections;
mod covers;
mod db;
mod details;
mod icons;
mod import;
mod library;
mod page;
mod picker;
mod script;
mod shortcuts;
mod steam;
mod theme;
mod update;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let demo = std::env::args().any(|arg| arg == "--demo");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([880.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Advanced Game Launcher",
        options,
        Box::new(move |cc| Ok(Box::new(app::Launcher::new(&cc.egui_ctx, demo)))),
    )
}
