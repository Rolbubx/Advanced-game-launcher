//! Keeps a single launcher running: two would overwrite each other's library.
//! A second one passes its request to the first and closes.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui;

/// What a start of the program asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Show,
    Launch(u64),
}

impl Request {
    fn to_text(self) -> String {
        match self {
            Self::Show => "show".into(),
            Self::Launch(id) => format!("launch {id}"),
        }
    }

    fn from_text(text: &str) -> Option<Self> {
        match text.trim().split_once(' ') {
            None => (text.trim() == "show").then_some(Self::Show),
            Some(("launch", id)) => id.parse().ok().map(Self::Launch),
            Some(_) => None,
        }
    }
}

fn mailbox(dir: &Path) -> PathBuf {
    dir.join("request")
}

pub enum Claim {
    /// This is the one launcher, for as long as the file stays open. Without
    /// a lock file, which should not happen, it must still start.
    First(Option<File>),
    /// Another launcher runs, and was sent the request.
    Other,
}

pub fn claim(dir: &Path, request: Request, patience: Duration) -> Claim {
    let lock = std::fs::create_dir_all(dir).and_then(|()| File::create(dir.join("instance.lock")));
    let Ok(lock) = lock else {
        return Claim::First(None);
    };
    let asked = Instant::now();
    // After an update the old launcher may still be closing.
    while let Err(TryLockError::WouldBlock) = lock.try_lock() {
        if asked.elapsed() >= patience {
            let draft = dir.join("request.new");
            let _ = std::fs::write(&draft, request.to_text())
                .and_then(|()| std::fs::rename(&draft, mailbox(dir)));
            bring_to_front();
            return Claim::Other;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(mailbox(dir));
    Claim::First(Some(lock))
}

/// Requests from launchers started later.
pub fn listen(dir: PathBuf, ctx: egui::Context) -> Receiver<Request> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let file = mailbox(&dir);
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let _ = std::fs::remove_file(&file);
            if let Some(request) = Request::from_text(&text) {
                if tx.send(request).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    });
    rx
}

/// Windows only lets the program the user just started bring a window forward,
/// so the second launcher has to do it for the first.
#[cfg(windows)]
fn bring_to_front() {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows::core::HSTRING;
    // SAFETY: plain calls on a window handle that Windows validates itself.
    unsafe {
        if let Ok(window) = FindWindowW(None, &HSTRING::from(crate::TITLE)) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

#[cfg(not(windows))]
fn bring_to_front() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_hands_over_its_request() {
        let dir = std::env::temp_dir().join(format!("agl-instance-{}", std::process::id()));
        let first = claim(&dir, Request::Show, Duration::ZERO);
        assert!(matches!(first, Claim::First(Some(_))));
        let second = claim(&dir, Request::Launch(7), Duration::ZERO);
        assert!(matches!(second, Claim::Other));
        let text = std::fs::read_to_string(mailbox(&dir)).unwrap();
        assert_eq!(Request::from_text(&text), Some(Request::Launch(7)));
        drop(first);
        let third = claim(&dir, Request::Show, Duration::from_secs(2));
        assert!(matches!(third, Claim::First(Some(_))));
        assert!(!mailbox(&dir).exists());
        for text in ["", "launch", "launch x", "delete 1"] {
            assert_eq!(Request::from_text(text), None);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
