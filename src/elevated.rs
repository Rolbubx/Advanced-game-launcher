//! Running a game as administrator, which Windows confirms with the user.

use std::path::Path;

use crate::process::Handle;

/// Starts `program` and blocks until it closes. Returns the playtime.
#[cfg(windows)]
pub fn run(program: &Path, args: &str, handle: &Handle) -> Result<u64, String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::time::Instant;
    use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    let file = HSTRING::from(program);
    let args = HSTRING::from(args);
    let dir = HSTRING::from(program.parent().unwrap_or(Path::new("")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: 1, // SW_SHOWNORMAL
        ..Default::default()
    };
    // SAFETY: `info` is fully set up and its strings outlive the call.
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.message())?;
    if info.hProcess.is_invalid() {
        return Ok(0);
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS makes this handle ours to close.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) };
    let started = Instant::now();
    // SAFETY: the handle stays open until `process` is dropped.
    while unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 1000) } == WAIT_TIMEOUT {
        handle.set_seconds(started.elapsed().as_secs());
    }
    Ok(started.elapsed().as_secs())
}

#[cfg(not(windows))]
pub fn run(_program: &Path, _args: &str, _handle: &Handle) -> Result<u64, String> {
    Err("running as administrator is only supported on Windows".into())
}
