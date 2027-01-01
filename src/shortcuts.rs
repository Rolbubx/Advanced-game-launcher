//! Start menu and desktop shortcuts, and starting with Windows.

use std::path::{Path, PathBuf};

const FILE: &str = "Advanced Game Launcher.lnk";

fn start_menu() -> Option<PathBuf> {
    Some(
        dirs::data_dir()?
            .join(r"Microsoft\Windows\Start Menu\Programs")
            .join(FILE),
    )
}

fn desktop() -> Option<PathBuf> {
    // Asks Windows, so a desktop moved into OneDrive is found too.
    Some(dirs::desktop_dir()?.join(FILE))
}

/// The running program, unless shortcuts to it would be useless: off Windows,
/// in development builds, or run straight from a temporary folder (such as a
/// zip that was not extracted).
fn lasting_exe() -> Option<PathBuf> {
    if !cfg!(windows) || cfg!(debug_assertions) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    (!exe.starts_with(std::env::temp_dir())).then_some(exe)
}

/// Call at each start. On the first one this adds the Start menu entry and
/// returns `Ok(true)`, meaning the user should be asked about the desktop.
/// Later starts only keep existing shortcuts pointing at this program, and
/// never bring back one the user deleted.
pub fn on_start(marker: &Path) -> Result<bool, String> {
    let Some(exe) = lasting_exe() else {
        return Ok(false);
    };
    if marker.exists() {
        for link in [start_menu(), desktop()].into_iter().flatten() {
            if link.is_file() {
                // A stale shortcut is not worth an error at every start.
                let _ = create(&link, &exe, "", None);
            }
        }
        return Ok(false);
    }
    create(&start_menu().ok_or("no Start menu folder")?, &exe, "", None)?;
    Ok(true)
}

/// Records that the first-start question was answered.
pub fn finish(marker: &Path, add_to_desktop: bool) -> Result<(), String> {
    if add_to_desktop {
        let exe = lasting_exe().ok_or("the program is in a temporary folder")?;
        create(&desktop().ok_or("no desktop folder")?, &exe, "", None)?;
    }
    std::fs::write(marker, b"").map_err(|e| e.to_string())
}

/// Puts a shortcut on the desktop that starts a game through the launcher, so
/// that its playtime counts. `icon` is a program whose icon to borrow.
pub fn for_game(id: u64, name: &str, icon: Option<&Path>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let link = dirs::desktop_dir()
        .ok_or("no desktop folder")?
        .join(format!("{}.lnk", file_name(name)));
    create(&link, &exe, &format!("--launch {id}"), icon)
}

/// `name` without what Windows forbids in file names.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(100)
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    match clean.trim_end_matches(['.', ' ']) {
        "" => "Game".into(),
        name => name.into(),
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_NAME: &str = "AdvancedGameLauncher";

pub fn autostart_supported() -> bool {
    lasting_exe().is_some()
}

/// Whether the launcher starts with Windows.
#[cfg(windows)]
pub fn autostart() -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>(RUN_NAME))
        .is_ok()
}

#[cfg(not(windows))]
pub fn autostart() -> bool {
    false
}

#[cfg(windows)]
pub fn set_autostart(on: bool) -> Result<(), String> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let exe = lasting_exe().ok_or("the program is in a temporary folder")?;
    let set = || {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
        if on {
            key.set_value(RUN_NAME, &format!("\"{}\" --minimized", exe.display()))
        } else {
            key.delete_value(RUN_NAME)
        }
    };
    set().map_err(|e: std::io::Error| e.to_string())
}

#[cfg(not(windows))]
pub fn set_autostart(_on: bool) -> Result<(), String> {
    Err("only supported on Windows".into())
}

/// Writes a `.lnk` file at `link` that starts `target` with `args`.
#[cfg(windows)]
fn create(link: &Path, target: &Path, args: &str, icon: Option<&Path>) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};

    fn write(
        link: &Path,
        target: &Path,
        args: &str,
        icon: Option<&Path>,
    ) -> windows::core::Result<()> {
        // SAFETY: COM is initialized on this thread, and every string passed
        // lives until its call returns.
        unsafe {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&HSTRING::from(target))?;
            shortcut.SetArguments(&HSTRING::from(args))?;
            if let Some(icon) = icon {
                shortcut.SetIconLocation(&HSTRING::from(icon), 0)?;
            }
            if let Some(dir) = target.parent() {
                shortcut.SetWorkingDirectory(&HSTRING::from(dir))?;
            }
            shortcut
                .cast::<IPersistFile>()?
                .Save(&HSTRING::from(link), true)
        }
    }

    // A thread of its own, so the window's COM settings do not matter.
    let (link, target) = (link.to_owned(), target.to_owned());
    let (args, icon) = (args.to_owned(), icon.map(Path::to_owned));
    std::thread::spawn(move || {
        // SAFETY: balanced with CoUninitialize below, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| e.to_string())?;
        let result = write(&link, &target, &args, icon.as_deref()).map_err(|e| e.to_string());
        // SAFETY: all COM objects were dropped when `write` returned.
        unsafe { CoUninitialize() };
        result
    })
    .join()
    .map_err(|_| "creating the shortcut crashed".to_owned())?
}

#[cfg(not(windows))]
fn create(_link: &Path, _target: &Path, _args: &str, _icon: Option<&Path>) -> Result<(), String> {
    Err("shortcuts are only supported on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_become_file_names() {
        assert_eq!(
            file_name("Half-Life 2: Episode One"),
            "Half-Life 2 Episode One"
        );
        assert_eq!(file_name("..\\..\\evil/../x"), ".. .. evil .. x");
        assert_eq!(file_name("What?..."), "What");
        assert_eq!(file_name("???"), "Game");
    }

    #[test]
    #[cfg(windows)]
    fn writes_a_shortcut_to_the_target() {
        let dir = std::env::temp_dir().join(format!("agl-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test é.lnk");
        let target = std::env::current_exe().unwrap();
        create(&link, &target, "--launch 3", Some(&target)).unwrap();

        // A .lnk starts with its header size, 0x4C, and names its target.
        let bytes = std::fs::read(&link).unwrap();
        assert_eq!(bytes[..4], [0x4C, 0, 0, 0]);
        let name: Vec<u8> = target
            .file_name()
            .unwrap()
            .to_string_lossy()
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(bytes.windows(name.len()).any(|w| w == name));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
