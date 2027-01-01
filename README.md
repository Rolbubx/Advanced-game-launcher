# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Features

- Your own libraries, each with a name and an icon, listed in the sidebar
- A page per game with its Steam description and system requirements
- Import all or some of your installed Steam games, with their covers and playtime
- Add games with the file picker or by dropping an `.exe` onto the window
- Launch games and track playtime (while the launcher stays open)
- Favorites, recently played, search and sorting
- Cover art from Steam (right-click a game, then "Change cover"), or your own image; generated art otherwise

Adding a game searches Steam for its name; that sends the name to Steam. Pictures are kept next to the library, in `covers\`.

`--demo` opens the app with made-up games and saves nothing. The library lives in `%APPDATA%\AdvancedGameLauncher\library.db`.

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

The bundled Inter font is under the SIL Open Font License (`assets\/fonts\/LICENSE.txt`).

Data is stored in SQLite; a `library.json` from an earlier version is imported once and kept as a backup. Icons are from [Lucide](https://lucide.dev), under the ISC license (`assets/icons/LICENSE.txt`).
