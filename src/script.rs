//! Custom games: a command typed by the user, optionally opening a web page
//! in the browser of their choice.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::process;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Browser {
    #[default]
    Default,
    Chrome,
    Edge,
    Firefox,
    Brave,
}

impl Browser {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Chrome,
        Self::Edge,
        Self::Firefox,
        Self::Brave,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default browser",
            Self::Chrome => "Google Chrome",
            Self::Edge => "Microsoft Edge",
            Self::Firefox => "Firefox",
            Self::Brave => "Brave",
        }
    }

    /// The stored name.
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
            Self::Brave => "brave",
        }
    }

    pub fn from_key(key: &str) -> Self {
        let found = Self::ALL.into_iter().find(|b| b.key() == key);
        found.unwrap_or_default()
    }

    fn executable(self) -> Option<&'static str> {
        let names = match self {
            Self::Default => return None,
            Self::Chrome => ("chrome.exe", "google-chrome"),
            Self::Edge => ("msedge.exe", "microsoft-edge"),
            Self::Firefox => ("firefox.exe", "firefox"),
            Self::Brave => ("brave.exe", "brave-browser"),
        };
        Some(if cfg!(windows) { names.0 } else { names.1 })
    }

    /// The program to run, or `None` for the system's default browser.
    fn program(self) -> io::Result<Option<PathBuf>> {
        let Some(name) = self.executable() else {
            return Ok(None);
        };
        locate(name).map(Some).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} was not found on this computer", self.label()),
            )
        })
    }
}

/// Browsers are not on `PATH`; Windows lists them under "App Paths".
#[cfg(windows)]
fn locate(name: &str) -> Option<PathBuf> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER, enums::HKEY_LOCAL_MACHINE};
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}");
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|hive| {
            let value: String = RegKey::predef(hive)
                .open_subkey(&key)
                .and_then(|k| k.get_value(""))
                .ok()?;
            Some(PathBuf::from(value.trim_matches('"')))
        })
        .find(|path| path.is_file())
}

#[cfg(not(windows))]
fn locate(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

/// The address if this line only opens a web page: `https://…`, optionally
/// written `start https://…` or `start "" "https://…"`.
pub fn web_address(line: &str) -> Option<&str> {
    let mut rest = line.trim();
    if let Some(start) = rest.get(..6)
        && start.eq_ignore_ascii_case("start ")
    {
        rest = rest[6..].trim_start();
        rest = rest.strip_prefix("\"\"").unwrap_or(rest).trim_start();
    }
    let rest = rest
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(rest);
    let lower = rest.to_ascii_lowercase();
    let web = lower.starts_with("https://") || lower.starts_with("http://");
    (web && !rest.contains(|c: char| c.is_whitespace() || c == '"')).then_some(rest)
}

/// How a started command should be followed.
pub enum Started {
    /// A web page: the browser says nothing about how long it was played.
    Web(Child),
    /// A script, which can be waited for.
    Script(Child),
}

pub fn start(command: &str, browser: Browser, scripts: &Path, id: u64) -> io::Result<Started> {
    let command = command.trim();
    if let Some(url) = web_address(command)
        && !command.contains('\n')
    {
        return open(url, browser).map(Started::Web);
    }
    let browser = browser.program()?;
    let mut script = write_script(command, browser.as_deref(), scripts, &id.to_string())?;
    script.spawn().map(Started::Script)
}

/// Runs a command and returns what it prints. Blocks for up to 30 seconds.
pub fn capture(command: &str, scripts: &Path, id: u64) -> Result<String, String> {
    const PATIENCE: Duration = Duration::from_secs(30);
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    let since = crate::library::now();
    let mut child = write_script(command, None, scripts, &format!("{id}-list"))
        .and_then(|mut script| {
            script
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        })
        .map_err(|e| e.to_string())?;
    // Read while it runs, or a long answer would block it forever.
    fn reader(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_BYTES).read_to_end(&mut bytes);
            }
            bytes
        })
    }
    let output = reader(child.stdout.take());
    let errors = reader(child.stderr.take());
    let started = Instant::now();
    // Done once the output ends, which also covers programs it left behind.
    while !(output.is_finished() && errors.is_finished()) {
        if started.elapsed() > PATIENCE {
            process::kill_tree(&mut child, since);
            return Err("the command took longer than 30 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    // Closing the pipe early ends most programs that print without end.
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > PATIENCE => {
                process::kill_tree(&mut child, since);
                return Err("the command took longer than 30 seconds".into());
            }
            None => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    let text = |reader: std::thread::JoinHandle<Vec<u8>>| {
        String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned()
    };
    let (output, errors) = (text(output), text(errors));
    if output.trim().is_empty() && (!status.success() || !errors.trim().is_empty()) {
        let reason: String = errors.trim().chars().take(300).collect();
        return Err(if reason.is_empty() {
            format!("the command failed ({status})")
        } else {
            reason
        });
    }
    Ok(output)
}

/// Writes the command to a file, ready to be run without a console window.
fn write_script(
    command: &str,
    browser: Option<&Path>,
    scripts: &Path,
    name: &str,
) -> io::Result<Command> {
    std::fs::create_dir_all(scripts)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let file = scripts.join(format!("{name}.cmd"));
        std::fs::write(&file, batch(command, browser))?;
        // Rust runs batch files through cmd.exe and quotes the path safely.
        let mut script = Command::new(file);
        script.creation_flags(CREATE_NO_WINDOW);
        Ok(script)
    }
    #[cfg(not(windows))]
    {
        let _ = browser;
        let file = scripts.join(format!("{name}.sh"));
        std::fs::write(&file, format!("{command}\n"))?;
        let mut script = Command::new("sh");
        script.arg(file);
        Ok(script)
    }
}

/// The user's lines as a batch file. Lines that open a web page are rewritten
/// so that `&` in an address is not read as a command separator, and so that
/// they use the chosen browser.
#[cfg(any(windows, test))]
fn batch(command: &str, browser: Option<&Path>) -> String {
    let mut out = String::from("@echo off\r\nchcp 65001 >nul\r\n");
    for line in command.lines() {
        match web_address(line) {
            Some(url) => {
                let url = url.replace('%', "%%");
                out.push_str("start \"\" ");
                if let Some(program) = browser {
                    let program = program.display().to_string().replace('%', "%%");
                    out.push_str(&format!("\"{program}\" "));
                }
                out.push_str(&format!("\"{url}\""));
            }
            None => out.push_str(line),
        }
        out.push_str("\r\n");
    }
    out
}

fn open(url: &str, browser: Browser) -> io::Result<Child> {
    match browser.program()? {
        Some(program) => Command::new(program).arg(url).spawn(),
        None => crate::steam::open_uri(url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_lines_that_only_open_a_page() {
        for line in [
            "https://mygame.com",
            "start https://mygame.com",
            "  START \"\" \"https://mygame.com\" ",
        ] {
            assert_eq!(web_address(line), Some("https://mygame.com"), "{line}");
        }
        for line in [
            "start mygame.com",
            "start https://a.com & del x",
            "curl https://a.com",
            "notepad",
            "",
            "étoile",
        ] {
            assert_eq!(web_address(line), None, "{line}");
        }
    }

    #[test]
    fn batch_protects_addresses_and_keeps_other_lines() {
        let script = "cd C:\\Games\nstart https://a.com/?x=1&y=%20\ngame.exe -fast";
        let text = batch(script, Some(Path::new("C:\\chrome.exe")));
        assert!(text.contains("\r\ncd C:\\Games\r\n"));
        assert!(text.contains("start \"\" \"C:\\chrome.exe\" \"https://a.com/?x=1&y=%%20\"\r\n"));
        assert!(text.ends_with("game.exe -fast\r\n"));
    }

    #[test]
    fn captures_output_and_reports_failure() {
        let dir = std::env::temp_dir().join(format!("agl-capture-{}", std::process::id()));
        let output = capture("echo [1]", &dir, 1).unwrap();
        assert_eq!(output.trim(), "[1]");
        assert!(capture("exit 3", &dir, 1).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A list command made with PowerShell, without the network.
    #[test]
    #[cfg(windows)]
    fn answers_reach_powershell_intact() {
        use crate::recipe::{Answers, Recipe, rows};
        let recipe = Recipe::parse(
            "game_question: string, q\n\
             return_list: set \"Q=#set-variable:q#\" && powershell -NoProfile -Command \"ConvertTo-Json -Compress @([pscustomobject]@{name=$env:Q.Trim();id=7} | where id -eq 7)\"\n\
             on_list_play_click: echo #set-variable:id#",
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("agl-recipe-{}", std::process::id()));
        for (typed, arrives) in [
            (
                "Pokémon & friends 100% (new)",
                "Pokémon & friends 100% (new)",
            ),
            ("x\" & echo hacked & \"", "x & echo hacked &"),
            ("%PATH% ^ !a!", "%PATH% ^ !a!"),
        ] {
            let answers = Answers::from([("q".into(), typed.into())]);
            let command = recipe.list_command(&answers).unwrap();
            let found = rows(&capture(&command, &dir, 1).unwrap()).unwrap();
            assert_eq!(found[0].title, arrives);
            let play = recipe.play_command(&answers, &found[0]).unwrap();
            assert_eq!(capture(&play, &dir, 2).unwrap().trim(), "7");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn browser_names_round_trip() {
        for browser in Browser::ALL {
            assert_eq!(Browser::from_key(browser.key()), browser);
        }
        assert_eq!(Browser::from_key("netscape"), Browser::Default);
    }
}
