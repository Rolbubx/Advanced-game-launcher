# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Features

**Games**

- Import installed games from Steam, Epic Games and GOG, with covers; Steam playtime comes along
- Add any program, with launch options and "run as administrator", or drop its `.exe` onto the window
- Custom games: launch a web page in the browser you choose, or run your own commands
- Your own libraries, each with a name and an icon; a game can be in several
- Favorites, play status (want to play, playing, completed, dropped), notes and hidden games
- Search, sorting and filtering by status

**Playing**

- Playtime per session, also for games that restart themselves or are started by their store
- Stop a game that hangs, and desktop shortcuts for single games
- Statistics: playtime per day and most played games
- A page per game with its Steam description, screenshots and system requirements
- Mouse, keyboard or controller (Settings lists the keys)

**The launcher**

- Offers to update itself when a newer release is published on GitHub
- Start menu entry on first launch, and a desktop shortcut or start with Windows if you like
- Six accent colors, adjustable cover size, fullscreen with F11
- Cover art from Steam, or your own image; generated art otherwise
- Daily backups for the last week, plus save and restore in Settings

Adding a game, or importing one from Epic Games or GOG, searches Steam for its name to find a cover; that sends the name to Steam. Pictures are kept next to the library, in `covers\`.

`--demo` opens the app with made-up games and saves nothing. The library lives in `%APPDATA%\AdvancedGameLauncher\library.db`, daily copies in `backups\`, and details of a crash in `crash.log`.

Playtime is counted while the launcher is open, minimized included. Games run as administrator cannot be stopped from the launcher, and Steam games are stopped in Steam.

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

The bundled Inter font is under the SIL Open Font License (`assets/fonts/LICENSE.txt`).

Data is stored in SQLite; a `library.json` from an earlier version is imported once and kept as a backup. Icons are from [Lucide](https://lucide.dev), under the ISC license (`assets/icons/LICENSE.txt`).
