# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Features

- Offers to update itself when a newer release is published on GitHub
- Adds itself to the Start menu on first launch, and to the desktop if you like
- Your own libraries, each with a name and an icon; a game can be in several
- Custom games: launch a web page in the browser you choose, or run your own commands
- A page per game with its Steam description and system requirements
- Import all or some of your installed Steam games, with their covers and playtime
- Add games with the file picker or by dropping an `.exe` onto the window
- Launch games and track playtime (while the launcher stays open)
- Favorites, recently played, search and sorting
- Cover art from Steam (right-click a game, then "Change cover"), or your own image; generated art otherwise

Adding a game searches Steam for its name; that sends the name to Steam. Pictures are kept next to the library, in `covers\`.

`--demo` opens the app with made-up games and saves nothing. The library lives in `%APPDATA%\AdvancedGameLauncher\library.db`.

## Custom games

In "Add game", pick "Web or command" and type what should run, for example:

```
start https://mygame.com
```

A single web link opens in the browser you picked (default, Chrome, Edge, Firefox or Brave). Several lines are run as a batch file, where web-link lines also use that browser. Commands run with your own rights, so only paste ones you trust. Playtime is not counted for web links, or for commands that return before the game closes.

## CI and releases

Every push is checked, tested and built on Windows by GitHub Actions; the `.exe` is attached to the run as an artifact. To publish a release, set `version` in `Cargo.toml`, commit, then push a matching tag such as `v0.2.0`. Installed copies with an older version offer to update the next time they start.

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
