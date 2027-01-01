//! Custom games: a command typed by the user, optionally opening a web page
//! in the browser of their choice.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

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
    std::fs::create_dir_all(scripts)?;
    let (file, text) = if cfg!(windows) {
        let text = batch(command, browser.program()?.as_deref());
        (scripts.join(format!("{id}.cmd")), text)
    } else {
        (scripts.join(format!("{id}.sh")), format!("{command}\n"))
    };
    std::fs::write(&file, text)?;
    let child = if cfg!(windows) {
        shell_of_batch(&file)?
    } else {
        Command::new("sh").arg(&file).spawn()?
    };
    Ok(Started::Script(child))
}

#[cfg(windows)]
fn shell_of_batch(file: &Path) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Rust runs batch files through cmd.exe and quotes the path safely.
    Command::new(file).creation_flags(CREATE_NO_WINDOW).spawn()
}

#[cfg(not(windows))]
fn shell_of_batch(file: &Path) -> io::Result<Child> {
    Command::new(file).spawn()
}

/// The user's lines as a batch file. Lines that open a web page are rewritten
/// so that `&` in an address is not read as a command separator, and so that
/// they use the chosen browser.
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
        None if cfg!(windows) => Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn(),
        None => Command::new("xdg-open").arg(url).spawn(),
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
    fn browser_names_round_trip() {
        for browser in Browser::ALL {
            assert_eq!(Browser::from_key(browser.key()), browser);
        }
        assert_eq!(Browser::from_key("netscape"), Browser::Default);
    }
}
