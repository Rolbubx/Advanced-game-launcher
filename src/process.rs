//! Following a running game: how long it is open, and closing it on request.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Games that restart themselves may leave a gap this long between processes.
const HANDOVER: Duration = Duration::from_secs(10);

/// Shared between the window and the thread that watches a game.
#[derive(Default)]
pub struct Handle {
    stop: AtomicBool,
    stoppable: AtomicBool,
    seconds: AtomicU64,
}

impl Handle {
    pub fn stoppable() -> Self {
        let handle = Self::default();
        handle.stoppable.store(true, Ordering::Relaxed);
        handle
    }

    pub fn can_stop(&self) -> bool {
        self.stoppable.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Playtime so far.
    pub fn seconds(&self) -> u64 {
        self.seconds.load(Ordering::Relaxed)
    }

    pub fn set_seconds(&self, seconds: u64) {
        self.seconds.store(seconds, Ordering::Relaxed);
    }
}

fn normalized(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if cfg!(windows) {
        text.replace('/', r"\").to_lowercase()
    } else {
        text.to_owned()
    }
}

/// The folder to watch for a program's other processes, unless it is one that
/// holds unrelated programs too, such as Downloads.
pub fn game_folder(dir: &Path) -> Option<PathBuf> {
    let shared = [
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::download_dir(),
        dirs::document_dir(),
        Some(std::env::temp_dir()),
        std::env::var_os("ProgramFiles").map(PathBuf::from),
        std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
    ];
    let this = normalized(dir);
    let this = this.trim_end_matches(['/', '\\']);
    let windows = std::env::var_os("SystemRoot").map(|d| normalized(Path::new(&d)));
    let unusable = dir.parent().is_none()
        || this.is_empty()
        || windows.is_some_and(|w| this.starts_with(&w))
        || shared
            .iter()
            .flatten()
            .any(|d| normalized(d).trim_end_matches(['/', '\\']) == this);
    (!unusable).then(|| dir.to_owned())
}

fn is_inside(exe: &Path, dir: &Path) -> bool {
    let dir = normalized(dir);
    let dir = dir.trim_end_matches(['/', '\\']);
    normalized(exe)
        .strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// The processes that make up one launched game.
struct Family {
    /// `None` if the system does not let us look; then only the child counts.
    system: Option<System>,
    /// The process we started, if we started one directly.
    root: Option<Pid>,
    dir: Option<PathBuf>,
    /// Unix time of the launch: older processes are not ours.
    since: u64,
}

impl Family {
    fn new(root: Option<u32>, dir: Option<PathBuf>) -> Self {
        Self {
            system: System::new().ok(),
            root: root.map(Pid::from_u32),
            dir,
            since: crate::library::now().saturating_sub(1),
        }
    }

    fn refresh(&mut self) {
        let Some(system) = &mut self.system else {
            return;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
    }

    fn descends_from_root(&self, process: &Process) -> bool {
        let Some(root) = self.root else {
            return false;
        };
        let mut parent = process.parent();
        // Bounded, because process ids can be reused into a loop.
        for _ in 0..32 {
            match parent {
                Some(pid) if pid == root => return true,
                Some(pid) => {
                    let system = self.system.as_ref();
                    parent = system
                        .and_then(|s| s.process(pid))
                        .and_then(Process::parent);
                }
                None => return false,
            }
        }
        false
    }

    fn in_folder(&self, process: &Process) -> bool {
        let dir = self.dir.as_deref();
        dir.is_some_and(|dir| process.exe().is_some_and(|exe| is_inside(exe, dir)))
    }

    fn ours(&self) -> impl Iterator<Item = &Process> {
        let me = Pid::from_u32(std::process::id());
        let all = self.system.iter().flat_map(|s| s.processes().values());
        all.filter(move |p| {
            p.pid() != me
                && p.start_time() >= self.since
                && (self.in_folder(p) || self.descends_from_root(p))
        })
    }

    fn folder_is_busy(&mut self) -> bool {
        if self.dir.is_none() {
            return false;
        }
        self.refresh();
        self.ours().any(|p| self.in_folder(p))
    }

    fn kill(&mut self) {
        self.refresh();
        for process in self.ours() {
            process.kill();
        }
    }
}

/// Ends `child`, started at Unix time `since`, and everything it started.
pub fn kill_tree(child: &mut Child, since: u64) {
    let mut family = Family::new(Some(child.id()), None);
    // Older processes can look like children when a process id was reused.
    family.since = since.saturating_sub(1);
    family.kill();
    let _ = child.kill();
    let _ = child.wait();
}

/// Blocks until `child`, and whatever it started in `dir`, has closed.
/// Returns how long the game was open.
pub fn follow_child(mut child: Child, dir: Option<PathBuf>, handle: &Handle) -> u64 {
    let started = Instant::now();
    let mut family = Family::new(Some(child.id()), dir.clone());
    while matches!(child.try_wait(), Ok(None)) {
        if handle.stopping() {
            family.kill();
            let _ = child.kill();
            let _ = child.wait();
            return started.elapsed().as_secs();
        }
        handle.set_seconds(started.elapsed().as_secs());
        std::thread::sleep(Duration::from_millis(300));
    }
    let own = started.elapsed();
    if dir.is_none() {
        return own.as_secs();
    }
    // Many games start through a small program that hands over and exits.
    follow_family(&mut family, started, own, HANDOVER, handle)
}

/// For games another program starts: waits up to `patience` for something to
/// run in `dir`, then until it has closed. Returns how long it was open.
pub fn follow_folder(dir: PathBuf, patience: Duration, handle: &Handle) -> u64 {
    let mut family = Family::new(None, Some(dir));
    let asked = Instant::now();
    while !family.folder_is_busy() {
        if handle.stopping() || asked.elapsed() > patience {
            return 0;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    follow_family(
        &mut family,
        Instant::now(),
        Duration::ZERO,
        HANDOVER,
        handle,
    )
}

/// Returns the time from `started` until the family was last seen alive.
fn follow_family(
    family: &mut Family,
    started: Instant,
    mut seen: Duration,
    handover: Duration,
    handle: &Handle,
) -> u64 {
    loop {
        if family.folder_is_busy() {
            seen = started.elapsed();
            handle.set_seconds(seen.as_secs());
            if handle.stopping() {
                family.kill();
                return seen.as_secs();
            }
        } else if handle.stopping() || started.elapsed().saturating_sub(seen) > handover {
            return seen.as_secs();
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_matching_is_exact() {
        let sep = std::path::MAIN_SEPARATOR;
        let dir = PathBuf::from(format!("{sep}games{sep}Doom"));
        assert!(is_inside(&dir.join("bin").join("doom.exe"), &dir));
        assert!(!is_inside(
            Path::new(&format!("{sep}games{sep}Doom 2{sep}doom.exe")),
            &dir
        ));
        assert_eq!(game_folder(&dir), Some(dir));
        assert_eq!(game_folder(&std::env::temp_dir()), None);
        assert_eq!(game_folder(Path::new("/")), None);
        assert_eq!(game_folder(&dirs::home_dir().unwrap()), None);
    }

    #[test]
    #[cfg(unix)]
    fn stop_closes_the_whole_tree_and_handover_counts() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        use std::sync::Arc;

        let dir = std::env::temp_dir().join(format!("agl-process-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let game = dir.join("game");
        std::fs::copy("/bin/sleep", &game).unwrap();
        std::fs::set_permissions(&game, std::fs::Permissions::from_mode(0o755)).unwrap();

        // A starter that exits at once while the real game runs for 3 seconds.
        let start = |seconds: u32| {
            Command::new("sh")
                .arg("-c")
                .arg(format!("'{}' {seconds} &", game.display()))
                .spawn()
                .unwrap()
        };
        let mut family = Family::new(None, Some(dir.clone()));
        let begun = Instant::now();
        let mut starter = start(3);
        starter.wait().unwrap();
        let handle = Handle::stoppable();
        let played = follow_family(
            &mut family,
            begun,
            Duration::ZERO,
            Duration::from_secs(1),
            &handle,
        );
        assert!((2..=4).contains(&played), "{played}");

        let handle = Arc::new(Handle::stoppable());
        let stopper = handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            stopper.stop();
        });
        let begun = Instant::now();
        let child = Command::new("sh")
            .arg("-c")
            .arg(format!("'{}' 60; true", game.display()))
            .spawn()
            .unwrap();
        follow_child(child, Some(dir.clone()), &handle);
        assert!(begun.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!Family::new(None, Some(dir.clone())).folder_is_busy());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
