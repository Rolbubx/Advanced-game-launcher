//! Start menu and desktop shortcuts, offered the first time the app runs.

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
                let _ = create(&link, &exe);
            }
        }
        return Ok(false);
    }
    create(&start_menu().ok_or("no Start menu folder")?, &exe)?;
    Ok(true)
}

/// Records that the first-start question was answered.
pub fn finish(marker: &Path, add_to_desktop: bool) -> Result<(), String> {
    if add_to_desktop {
        let exe = lasting_exe().ok_or("the program is in a temporary folder")?;
        create(&desktop().ok_or("no desktop folder")?, &exe)?;
    }
    std::fs::write(marker, b"").map_err(|e| e.to_string())
}

/// Writes a `.lnk` file at `link` that starts `target`.
#[cfg(windows)]
fn create(link: &Path, target: &Path) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};

    fn write(link: &Path, target: &Path) -> windows::core::Result<()> {
        // SAFETY: COM is initialized on this thread, and every string passed
        // lives until its call returns.
        unsafe {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&HSTRING::from(target))?;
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
    std::thread::spawn(move || {
        // SAFETY: balanced with CoUninitialize below, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|e| e.to_string())?;
        let result = write(&link, &target).map_err(|e| e.to_string());
        // SAFETY: all COM objects were dropped when `write` returned.
        unsafe { CoUninitialize() };
        result
    })
    .join()
    .map_err(|_| "creating the shortcut crashed".to_owned())?
}

#[cfg(not(windows))]
fn create(_link: &Path, _target: &Path) -> Result<(), String> {
    Err("shortcuts are only supported on Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn writes_a_shortcut_to_the_target() {
        let dir = std::env::temp_dir().join(format!("agl-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test é.lnk");
        let target = std::env::current_exe().unwrap();
        create(&link, &target).unwrap();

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
