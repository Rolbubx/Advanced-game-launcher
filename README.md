# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Features

- Add games with the file picker or by dropping an `.exe` onto the window
- Launch games and track playtime (while the launcher stays open)
- Favorites, recently played, search

`--demo` opens the app with made-up games and saves nothing. The library lives in `%APPDATA%\AdvancedGameLauncher\library.json`.

## Build

On Windows:

```
cargo run --release
```

Cross-compiling from Linux (needs `mingw-w64`):

```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```
