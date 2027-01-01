# Advanced Game Launcher

A Windows game launcher written in Rust (egui/eframe).

## Features

**Games**

- Import installed games from Steam, Epic Games and GOG, with covers; Steam playtime comes along
- Add any program, with launch options and "run as administrator", or drop its `.exe` onto the window
- Custom games: launch a web page in the browser you choose, or run your own commands
- Search and play: a game that asks a question, shows a list and plays the entry you pick (see below)
- Your own libraries, each with a name and an icon; a game can be in several
- Favorites, play status (want to play, playing, completed, dropped), notes and hidden games
- Search, sorting and filtering by status

**Playing**

- Playtime per session, also for games that restart themselves or are started by their store
- Stop a game that hangs, and desktop shortcuts for single games
- Statistics: playtime per day and most played games
- Achievements for playing and for filling your library, with progress bars
- Steam achievements per game, read from the files Steam keeps on your PC (no key or login; only for games Steam has loaded them for)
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

### Search and play

For platforms that hold many games, pick "Search and play" and describe what to ask, how to get a list and what to run:

```
game_name: My platform
game_question: string, game_name, Which game?

return_list: a command that prints a JSON list

on_list_play_click: start "" "platform://play/#set-variable:id#"
```

- `game_question` is `string` or `number`, a variable name and, if you like, the text to show. Repeat the line to ask more.
- `return_list` prints a JSON list of objects within 30 seconds. `name` (or `title`) becomes the heading and the other fields are shown below it, except ids.
- `#set-variable:NAME#` stands for an answer or, in `on_list_play_click`, for a field of the clicked entry.
- Commands can continue on the following lines.

Answers are inserted as plain text. Values from the list may only contain letters, digits, spaces and `-_.,:/?=+@~`; anything else is refused, so that a result cannot smuggle in a command. Lines that only open a web address are exempt, as they never reach a command interpreter.

## CI and releases

Every push is checked, tested and built on Windows by GitHub Actions; the `.exe` is attached to the run as an artifact. To publish a release, raise `version` in `Cargo.toml` and push it to the default branch: once every check passes, GitHub creates the tag and the release. Pushes that keep the version number publish nothing. Pushing a matching tag such as `v0.3.0` works too. Installed copies with an older version offer to update the next time they start.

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
