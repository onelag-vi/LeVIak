use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use leviak_probe::Mutex;

use super::Refused;
use crate::posix as libc;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
}

static THEN: OnceLock<fn(libc::c_int)> = OnceLock::new();
static SIGNALLED: AtomicBool = AtomicBool::new(false);

/// Windows calls this on a thread of its own. The first end wakes `THEN`; a second one is left to
/// Windows, which ends the process at once, so a title that does not end can still be stopped.
unsafe extern "system" fn on_end(event: u32) -> i32 {
    const CTRL_C: u32 = 0;
    const CTRL_BREAK: u32 = 1;
    if SIGNALLED.swap(true, Ordering::SeqCst) {
        return 0;
    }
    let Some(then) = THEN.get() else { return 0 };
    if matches!(event, CTRL_C | CTRL_BREAK) {
        then(libc::SIGINT);
        return 1;
    }
    then(libc::SIGTERM);
    // The console closes or the session ends: Windows ends the process once this returns, and in
    // a few seconds whatever it does.
    loop {
        std::thread::park();
    }
}

pub(super) fn watch_end_signals(then: fn(libc::c_int)) -> Result<(), String> {
    let _ = THEN.set(then);
    // SAFETY: a handler with the signature Windows asks for, which lives for the process.
    if unsafe { SetConsoleCtrlHandler(on_end, 1) } == 0 {
        return Err(format!("no handler for Ctrl+C: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

static HELD: Mutex<Option<File>> = Mutex::new(None);

pub fn hold_instance(path: &Path) -> Result<(), String> {
    let file = lock_instance(path).map_err(|refused| refused.to_string())?;
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    Ok(())
}

fn lock_instance(path: &Path) -> Result<File, Refused> {
    let failed = |error: std::io::Error| Refused::Failed(format!("{}: {error}", path.display()));
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path);
    let file = file.map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Refused::Held(path.to_owned())),
        Err(TryLockError::Error(error)) => Err(failed(error)),
    }
}

/// The launcher cannot hand its lock on here, nor needs to: Windows lets this one go as the title
/// ends, which the launcher waits for before it starts the next.
pub(super) fn holds_an_inherited_lock() -> bool {
    true
}

/// Returns only if it could not. A process cannot become another here, nor hand it a lock: this
/// one lets go, starts the other and ends.
pub(super) fn relaunch(args: &[std::ffi::OsString]) -> std::io::Error {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let started = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args(args).spawn());
    match started {
        Ok(_) => leviak_linux::sys::exit_now(0),
        Err(error) => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_on_one_data_folder_is_refused_until_the_first_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance.lock");
        let first = lock_instance(&path).unwrap();
        let refused = lock_instance(&path).unwrap_err();
        assert!(matches!(&refused, Refused::Held(held) if *held == path), "{refused:?}");
        drop(first);
        assert!(lock_instance(&path).is_ok(), "free once the first lets go");
    }

    #[test]
    fn the_first_ctrl_c_ends_the_title_and_the_second_the_process() {
        static GOT: Mutex<Vec<libc::c_int>> = Mutex::new(Vec::new());
        THEN.set(|sig| GOT.lock().unwrap().push(sig)).unwrap();
        // SAFETY: the handler may be called on any thread.
        let answers = unsafe { [on_end(0), on_end(0)] };
        assert_eq!(answers, [1, 0], "taken, then left to Windows");
        assert_eq!(*GOT.lock().unwrap(), [libc::SIGINT]);
    }
}
