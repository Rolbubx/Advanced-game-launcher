//! Reading the local Steam installation, and starting games through it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// A game Steam has installed on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub app_id: u64,
    pub name: String,
    /// What Steam has recorded for this game; zero and `None` if unknown.
    pub play_seconds: u64,
    pub last_played: Option<u64>,
}

/// A node of Valve's text format (`.vdf` and `.acf` files), or of its binary
/// twin, whose numbers are kept as text too.
pub enum Value {
    Text(String),
    Block(BTreeMap<String, Value>),
}

impl Value {
    /// Child by key. Keys are matched ignoring case, as Steam varies it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Block(map) => map.get(&key.to_ascii_lowercase()),
            Self::Text(_) => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Self::Text(text) => Some(text),
            Self::Block(_) => None,
        }
    }

    pub fn number(&self, key: &str) -> Option<u64> {
        self.text(key)?.parse().ok()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&String, &Value)> {
        match self {
            Self::Block(map) => Some(map.iter()),
            Self::Text(_) => None,
        }
        .into_iter()
        .flatten()
    }
}

enum Token {
    Open,
    Close,
    Text(String),
}

fn tokens(input: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => text.push('\n'),
                            Some('t') => text.push('\t'),
                            Some(other) => text.push(other),
                            None => {}
                        },
                        other => text.push(other),
                    }
                }
                out.push(Token::Text(text));
            }
            '/' if chars.peek() == Some(&'/') => while chars.next().is_some_and(|c| c != '\n') {},
            _ => {}
        }
    }
    out
}

/// Parses leniently: a damaged file yields whatever could be read.
fn parse(input: &str) -> Value {
    fn block(tokens: &mut impl Iterator<Item = Token>, depth: u32) -> Value {
        let mut map = BTreeMap::new();
        let mut key = None;
        while let Some(token) = tokens.next() {
            match token {
                Token::Close => break,
                Token::Open if depth < 32 => {
                    let child = block(tokens, depth + 1);
                    if let Some(key) = key.take() {
                        map.insert(key, child);
                    }
                }
                Token::Open => break,
                Token::Text(text) => match key.take() {
                    Some(key) => {
                        map.insert(key, Value::Text(text));
                    }
                    None => key = Some(text.to_ascii_lowercase()),
                },
            }
        }
        Value::Block(map)
    }
    block(&mut tokens(input).into_iter(), 0)
}

/// Parses the binary format; `None` if it is damaged.
pub fn parse_binary(mut bytes: &[u8]) -> Option<Value> {
    fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = bytes.split_at_checked(count)?;
        *bytes = rest;
        Some(taken)
    }
    fn string(bytes: &mut &[u8]) -> Option<String> {
        let end = bytes.iter().position(|&b| b == 0)?;
        let text = String::from_utf8_lossy(take(bytes, end)?).into_owned();
        take(bytes, 1)?;
        Some(text)
    }
    fn block(bytes: &mut &[u8], depth: u32) -> Option<Value> {
        let mut map = BTreeMap::new();
        // The outermost block may simply stop.
        while let Some(&[kind]) = take(bytes, 1) {
            if matches!(kind, 0x08 | 0x0b) {
                return Some(Value::Block(map));
            }
            let key = string(bytes)?.to_ascii_lowercase();
            let value = match kind {
                0x00 if depth < 32 => block(bytes, depth + 1)?,
                0x01 => Value::Text(string(bytes)?),
                // Whole numbers, pointers and colors.
                0x02 | 0x04 | 0x06 => {
                    let number = u32::from_le_bytes(take(bytes, 4)?.try_into().ok()?);
                    Value::Text(number.to_string())
                }
                0x03 => {
                    let number = f32::from_le_bytes(take(bytes, 4)?.try_into().ok()?);
                    Value::Text(number.to_string())
                }
                0x07 | 0x0a => {
                    let number = u64::from_le_bytes(take(bytes, 8)?.try_into().ok()?);
                    Value::Text(number.to_string())
                }
                _ => return None,
            };
            map.insert(key, value);
        }
        (depth == 0).then_some(Value::Block(map))
    }
    block(&mut bytes, 0)
}

fn read(path: &Path) -> Option<Value> {
    Some(parse(&String::from_utf8_lossy(&std::fs::read(path).ok()?)))
}

/// Where Steam is installed, if it can be found.
pub fn find_root() -> Option<PathBuf> {
    candidates().into_iter().find(|dir| is_root(dir))
}

pub fn is_root(dir: &Path) -> bool {
    dir.join("steamapps").is_dir()
}

#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let registered = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|key| key.get_value::<String, _>("SteamPath"))
        .ok();
    registered
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from(r"C:\Program Files (x86)\Steam")])
        .collect()
}

#[cfg(not(windows))]
fn candidates() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    [".local/share/Steam", ".steam/steam"]
        .map(|dir| home.join(dir))
        .into()
}

/// Steam's own folder plus any extra library folders, possibly on other drives.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_owned()];
    if let Some(file) = read(&root.join("steamapps/libraryfolders.vdf"))
        && let Some(folders) = file.get("libraryfolders")
    {
        for (_, folder) in folders.entries() {
            // Current files use a block per folder, old ones a plain path.
            let path = match folder {
                Value::Block(_) => folder.text("path"),
                Value::Text(path) => path.contains(['/', '\\']).then_some(path.as_str()),
            };
            if let Some(path) = path {
                dirs.push(path.into());
            }
        }
    }
    dirs
}

/// Things Steam installs that are not games.
fn is_tool(app_id: u64, name: &str) -> bool {
    app_id == 228980
        || ["Proton ", "Steam Linux Runtime", "Steamworks "]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn manifest(path: &Path) -> Option<(u64, String)> {
    let file = read(path)?;
    let app = file.get("AppState")?;
    let (app_id, name) = (app.number("appid")?, app.text("name")?.to_owned());
    // Bit 4 means fully installed.
    let installed = app.number("StateFlags").is_none_or(|flags| flags & 4 != 0);
    (installed && !is_tool(app_id, &name)).then_some((app_id, name))
}

/// Playtime and last launch per app, from every Steam account on this PC.
fn history(root: &Path) -> BTreeMap<u64, (u64, u64)> {
    let mut history = BTreeMap::new();
    let Ok(accounts) = std::fs::read_dir(root.join("userdata")) else {
        return history;
    };
    for account in accounts.flatten() {
        let Some(file) = read(&account.path().join("config/localconfig.vdf")) else {
            continue;
        };
        let Some(apps) = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
            .iter()
            .try_fold(&file, |node, key| node.get(key))
        else {
            continue;
        };
        for (id, app) in apps.entries() {
            let Ok(id) = id.parse::<u64>() else {
                continue;
            };
            let entry: &mut (u64, u64) = history.entry(id).or_default();
            // Steam counts playtime in minutes.
            entry.0 = entry.0.max(app.number("Playtime").unwrap_or(0) * 60);
            entry.1 = entry.1.max(app.number("LastPlayed").unwrap_or(0));
        }
    }
    history
}

/// Steam's public account ids count up from here.
pub const FIRST_ACCOUNT: u64 = 76_561_197_960_265_728;

/// The number Steam's files use for the account that was signed in last.
pub fn current_account(root: &Path) -> Option<u64> {
    let file = read(&root.join("config/loginusers.vdf"))?;
    let (id, _) = file.get("users")?.entries().max_by_key(|(_, user)| {
        let latest = user.number("MostRecent").unwrap_or(0);
        (latest, user.number("Timestamp").unwrap_or(0))
    })?;
    id.parse::<u64>().ok()?.checked_sub(FIRST_ACCOUNT)
}

/// Every installed game, sorted by name.
pub fn installed(root: &Path) -> Vec<Installed> {
    let history = history(root);
    let mut games = BTreeMap::new();
    for library in libraries(root) {
        let Ok(files) = std::fs::read_dir(library.join("steamapps")) else {
            continue; // e.g. a library on a drive that is unplugged
        };
        for file in files.flatten() {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            if let Some((app_id, name)) = manifest(&file.path()) {
                let (play_seconds, last) = history.get(&app_id).copied().unwrap_or_default();
                games.insert(
                    app_id,
                    Installed {
                        app_id,
                        name,
                        play_seconds,
                        last_played: (last > 0).then_some(last),
                    },
                );
            }
        }
    }
    let mut games: Vec<_> = games.into_values().collect();
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

/// Asks Steam to start a game, starting Steam itself if needed.
pub fn start(app_id: u64) -> std::io::Result<Child> {
    open_uri(&format!("steam://rungameid/{app_id}"))
}

/// Opens an address with whatever program is registered for it.
pub fn open_uri(uri: &str) -> std::io::Result<Child> {
    if cfg!(windows) {
        // Explorer misreads addresses with "=" or "," in them.
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", uri])
            .spawn()
    } else {
        Command::new("xdg-open").arg(uri).spawn()
    }
}

/// Shows a folder in the file manager.
pub fn open_folder(dir: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program).arg(dir).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Blocks while the game runs and returns how long that was.
///
/// Steam records a `Running` flag per app in the registry. A game that has not
/// started within five minutes (an update, a cancelled launch) counts as zero.
#[cfg(windows)]
pub fn wait_until_closed(app_id: u64, handle: &crate::process::Handle) -> u64 {
    use std::time::{Duration, Instant};
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let running = || {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(format!(r"Software\Valve\Steam\Apps\{app_id}"))
            .and_then(|key| key.get_value::<u32, _>("Running"))
            .is_ok_and(|flag| flag != 0)
    };
    let asked = Instant::now();
    while !running() {
        if asked.elapsed() > Duration::from_secs(300) {
            return 0;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let started = Instant::now();
    while running() {
        handle.set_seconds(started.elapsed().as_secs());
        std::thread::sleep(Duration::from_secs(2));
    }
    started.elapsed().as_secs()
}

/// Steam's running flag is only available on Windows.
#[cfg(not(windows))]
pub fn wait_until_closed(_app_id: u64, _handle: &crate::process::Handle) -> u64 {
    0
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn entry(kind: u8, key: &str, value: &[u8]) -> Vec<u8> {
        [&[kind], key.as_bytes(), &[0], value].concat()
    }

    /// Builders for the binary format.
    pub fn text(key: &str, value: &str) -> Vec<u8> {
        entry(1, key, &[value.as_bytes(), &[0]].concat())
    }

    pub fn number(key: &str, value: u32) -> Vec<u8> {
        entry(2, key, &value.to_le_bytes())
    }

    pub fn block(key: &str, entries: &[Vec<u8>]) -> Vec<u8> {
        entry(0, key, &[entries.concat(), vec![8]].concat())
    }

    #[test]
    fn binary_files_are_read_or_refused() {
        let bytes = block("Root", &[text("Name", "é"), number("N", u32::MAX)]);
        let file = parse_binary(&bytes).unwrap();
        let root = file.get("root").unwrap();
        assert_eq!(root.text("name"), Some("é"));
        assert_eq!(root.number("n"), Some(u64::from(u32::MAX)));
        for end in 1..bytes.len() {
            assert!(parse_binary(&bytes[..end]).is_none(), "{end}");
        }
        assert!(parse_binary(&b"\0a\0".repeat(100_000)).is_none());
        assert!(parse_binary(b"\x7fa\0").is_none());
    }

    #[test]
    fn reads_games_from_every_library() {
        let root = std::env::temp_dir().join(format!("agl-steam-{}", std::process::id()));
        let other = root.join("other drive");
        let write = |path: PathBuf, text: String| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let acf = |id: u64, name: &str, flags: u64| {
            format!(
                "\"AppState\"\n{{\n \"appid\" \"{id}\"\n \"name\" \"{name}\"\n \"StateFlags\" \"{flags}\"\n}}"
            )
        };
        let escaped = other.display().to_string().replace('\\', "\\\\");
        write(
            root.join("steamapps/libraryfolders.vdf"),
            format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{escaped}\" }} }}"),
        );
        write(
            root.join("steamapps/appmanifest_620.acf"),
            acf(620, "Portal 2", 4),
        );
        write(
            root.join("steamapps/appmanifest_1.acf"),
            acf(1, "Half installed", 2),
        );
        write(
            root.join("steamapps/appmanifest_228980.acf"),
            acf(228980, "Steamworks Common Redistributables", 4),
        );
        write(
            other.join("steamapps/appmanifest_400.acf"),
            acf(400, "Portal", 4),
        );
        write(
            root.join("userdata/7/config/localconfig.vdf"),
            r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "Apps" {
                "620" { "LastPlayed" "1700000000" "Playtime" "90" } } } } } }"#
                .into(),
        );

        let games = installed(&root);
        let names: Vec<_> = games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Portal", "Portal 2"]);
        assert_eq!(games[1].play_seconds, 5400);
        assert_eq!(games[1].last_played, Some(1_700_000_000));
        assert_eq!(games[0].last_played, None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_files_do_not_panic() {
        for text in ["", "\"a\"", "{{{{", "}}}}", "\"a\" { \"b\" \"unterminated"] {
            parse(text);
        }
        parse(&"{".repeat(100_000));
    }
}
