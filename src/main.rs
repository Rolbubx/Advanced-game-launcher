// Hide the console window behind the app in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod achievements;
mod app;
mod art;
mod backup;
mod collections;
mod covers;
mod db;
mod details;
mod elevated;
mod finder;
mod gamepad;
mod icons;
mod import;
mod instance;
mod library;
mod page;
mod picker;
mod process;
mod recipe;
mod script;
mod settings;
mod shortcuts;
mod stats;
mod steam;
mod stores;
mod theme;
mod trophies;
mod update;
mod widgets;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui;

use instance::{Claim, Request};

pub const TITLE: &str = "Advanced Game Launcher";

/// How the program was started.
pub struct Start {
    /// Made-up games, nothing saved.
    demo: bool,
    minimized: bool,
    /// By the previous version, which may still be closing.
    updated: bool,
    request: Request,
}

fn arguments(args: impl Iterator<Item = String>) -> Start {
    let mut start = Start {
        demo: false,
        minimized: false,
        updated: false,
        request: Request::Show,
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => start.demo = true,
            "--minimized" => start.minimized = true,
            update::RESTARTED => start.updated = true,
            "--launch" => {
                if let Some(id) = args.next().and_then(|id| id.parse().ok()) {
                    start.request = Request::Launch(id);
                }
            }
            _ => {}
        }
    }
    start
}

/// Where everything is stored.
pub fn data_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("AdvancedGameLauncher"))
}

/// Windows builds have no console, so crashes are written to a file.
fn log_crashes(dir: &Path) {
    let file = dir.join("crash.log");
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log = std::fs::File::options()
            .create(true)
            .append(true)
            .open(&file);
        if let Ok(mut log) = log {
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(log, "{time} version {}\n{info}\n{trace}", update::CURRENT);
        }
        default(info);
    }));
}

fn main() -> eframe::Result {
    let start = arguments(std::env::args().skip(1));
    let dir = data_dir().filter(|_| !start.demo);
    // Held until the program ends.
    let mut _lock = None;
    if let Some(dir) = &dir {
        let patience = Duration::from_secs(if start.updated { 10 } else { 0 });
        match instance::claim(dir, start.request, patience) {
            Claim::Other => return Ok(()),
            Claim::First(lock) => _lock = lock,
        }
        log_crashes(dir);
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 780.0])
        .with_min_inner_size([880.0, 600.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Remembers the window's size and place.
        persistence_path: dir.map(|d| d.join("window.ron")),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(app::Launcher::new(&cc.egui_ctx, &start)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_arguments() {
        let read = |line: &str| arguments(line.split_whitespace().map(str::to_owned));
        assert_eq!(read("--launch 12").request, Request::Launch(12));
        assert_eq!(read("--launch x").request, Request::Show);
        assert_eq!(read("--launch").request, Request::Show);
        assert!(read("--minimized").minimized);
        assert!(!read("").demo);
    }
}
