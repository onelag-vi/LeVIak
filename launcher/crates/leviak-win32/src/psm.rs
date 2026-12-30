#![allow(non_snake_case)]

#[cfg(windows)]
use crate::posix as libc;use leviak_linux::crash::external::{self, Stage};
use leviak_probe::{Condvar, Mutex, MutexGuard};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use crate::winerror::ERROR_INVALID_PARAMETER;

pub type Routine = unsafe extern "win64" fn(flag: u8, context: *mut c_void);

type Registration = (usize, Routine, usize);

static ROUTINES: Mutex<Vec<Registration>> = Mutex::new(Vec::new());
static CONSTRAINED: Mutex<Vec<Registration>> = Mutex::new(Vec::new());

fn routines() -> MutexGuard<'static, Vec<Registration>> {
    ROUTINES.lock().unwrap_or_else(|e| e.into_inner())
}

fn constrained() -> MutexGuard<'static, Vec<Registration>> {
    CONSTRAINED.lock().unwrap_or_else(|e| e.into_inner())
}

pub const EXIT_DEADLINE: Duration = Duration::from_secs(4);

static DEFERRALS: Mutex<Option<usize>> = Mutex::new(Some(0));
static DRAINED: Condvar = Condvar::new();

pub struct ExitDeferral(());

pub fn defer_exit() -> Option<ExitDeferral> {
    let mut pending = DEFERRALS.lock().unwrap_or_else(|e| e.into_inner());
    *pending.as_mut()? += 1;
    Some(ExitDeferral(()))
}

impl Drop for ExitDeferral {
    fn drop(&mut self) {
        let mut pending = DEFERRALS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = pending.as_mut() {
            *count -= 1;
            if *count == 0 {
                DRAINED.notify_all();
            }
        }
    }
}

fn register(
    mut list: MutexGuard<'static, Vec<Registration>>,
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    let Some(routine) = routine else {
        return ERROR_INVALID_PARAMETER;
    };
    if registration.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    list.push((id, routine, context as usize));
    // SAFETY: checked non-null; the title passes room for its registration.
    unsafe { registration.write(id) };
    0
}

/// # Safety
/// `registration` is null or writable.
pub unsafe extern "win64" fn RegisterAppStateChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    register(routines(), routine, context, registration)
}

pub extern "win64" fn UnregisterAppStateChangeNotification(registration: usize) {
    routines().retain(|&(id, ..)| id != registration);
}

/// # Safety
/// `registration` is null or writable.
pub unsafe extern "win64" fn RegisterAppConstrainedChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    register(constrained(), routine, context, registration)
}

pub extern "win64" fn UnregisterAppConstrainedChangeNotification(registration: usize) {
    constrained().retain(|&(id, ..)| id != registration);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    Exit,
    /// Ended for signal `n` (`SIGTERM`, `SIGINT`): exit `128 + n` either way, the status a
    /// process ended by that signal has, so whoever sent it still reads it as theirs.
    Signal(libc::c_int),
    Exec(Vec<std::ffi::OsString>),
}

impl Then {
    fn status(&self, done: bool, on_clean_exit: Option<fn() -> bool>) -> i32 {
        match self {
            Then::Exit if done => {
                if on_clean_exit.is_some_and(|notify| !notify()) {
                    tracing::error!("could not notify the launcher to restart");
                    return 1;
                }
                0
            }
            Then::Signal(n) => 128 + n,
            Then::Exit | Then::Exec(_) => 1,
        }
    }
}

/// How the process ends, set by the first [`end_title_then`]. Its lock is held while the process
/// ends, so whoever comes second (the routines or the deadline) waits and never ends it halfway.
static THEN: Mutex<Option<Then>> = Mutex::new(None);

static AFTER_SUSPEND: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

static SUSPENDED: AtomicBool = AtomicBool::new(false);

pub fn after_suspend(callback: fn()) {
    let _ = AFTER_SUSPEND.set(callback);
}

pub fn end_title(why: &'static str) {
    end_title_then(why, Then::Exit);
}

static ENDING: AtomicBool = AtomicBool::new(false);

pub fn ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

pub fn end_title_then(why: &'static str, then: Then) {
    begin(why, then, None);
}

/// The launcher keeps a copy of the instance lock while it replaces this process.
pub fn can_restart() -> bool {
    host::holds_an_inherited_lock() && !ENDING.load(Ordering::SeqCst)
}

/// Only the first close wins. Notify the launcher after suspension and all exit deferrals,
/// including the reply to the command that asked for the restart.
pub fn restart_title(notify: fn() -> bool) -> bool {
    can_restart() && begin("restart requested", Then::Exit, Some(notify))
}

fn begin(why: &'static str, then: Then, on_clean_exit: Option<fn() -> bool>) -> bool {
    if ENDING.swap(true, Ordering::SeqCst) {
        return false;
    }
    external::stage(Stage::Suspending);
    *THEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(then);
    let exit_by = Instant::now() + EXIT_DEADLINE;
    let constrain: Vec<_> = constrained().iter().map(|r| r.0).collect();
    let suspend: Vec<_> = routines().iter().map(|r| r.0).collect();
    tracing::info!(
        constrained = constrain.len(),
        routines = suspend.len(),
        "{why}: suspending the title"
    );
    // Not on the calling thread: titles hand the suspend to another thread
    // and wait for it inside the routine.
    let suspending = crate::thread::spawn_title_thread(
        "title suspend",
        0,
        move || {
            constrain_then_suspend(&constrain, &suspend);
            SUSPENDED.store(true, Ordering::SeqCst);
            if let Some(callback) = AFTER_SUSPEND.get() {
                callback();
            }
            finish("title suspended", true, exit_by, on_clean_exit);
        },
    );
    let suspending = match suspending {
        Ok(thread) => Some(thread),
        Err(e) => {
            tracing::error!("no thread to run the suspend routines on: {e}");
            None
        }
    };
    let deadline = leviak_linux::thread::spawn(
        leviak_linux::thread::Class::Background,
        "title suspend deadline",
        0,
        move || {
            std::thread::sleep(exit_by.saturating_duration_since(Instant::now()));
            let at_work = suspending.as_ref().is_some_and(|thread| !thread.is_finished());
            match (SUSPENDED.load(Ordering::SeqCst), at_work) {
                (true, true) => {
                    // The close itself succeeded, so a restart asked for still goes ahead.
                    finish("title suspended, the work after it did not end in time", true, exit_by, on_clean_exit);
                }
                (true, false) => {
                    finish("title suspended, the work after it stopped short", false, exit_by, None);
                }
                (false, _) => finish("title did not finish suspending in time", false, exit_by, None),
            }
        },
    );
    if let Err(e) = deadline {
        tracing::error!("no thread to keep the suspend deadline on: {e}");
    }
    true
}

fn finish(how: &str, done: bool, exit_by: Instant, on_clean_exit: Option<fn() -> bool>) {
    let mut then = THEN.lock().unwrap_or_else(|e| e.into_inner());
    let then = then.take().unwrap_or(Then::Exit);
    let pending = DEFERRALS.lock().unwrap_or_else(|e| e.into_inner());
    let (mut pending, _) = DRAINED
        .wait_timeout_while(pending, exit_by.saturating_duration_since(Instant::now()), |n| {
            *n != Some(0)
        })
        .unwrap_or_else(|e| e.into_inner());
    let remaining = pending.take().unwrap_or_default();
    drop(pending);
    if remaining != 0 {
        external::stage(Stage::SavePending);
        tracing::warn!(remaining, "the exit deadline expired with work still pending");
    }
    let complete = done && remaining == 0;
    if complete && matches!(then, Then::Signal(_)) {
        external::stage(Stage::Interrupted);
    }
    let mut status = then.status(complete, on_clean_exit);
    tracing::info!(status, "{how}; ending the title");
    if remaining == 0 && let Then::Exec(args) = &then {
        let error = host::relaunch(args);
        external::stage(Stage::RelaunchFailed);
        tracing::error!(%error, ?args, "relaunch failed; the title just ends");
        status = 1;
    }
    leviak_linux::sys::exit_now(status);
}

#[cfg_attr(windows, path = "psm/host_windows.rs")]
mod host;

pub use host::hold_instance;

pub fn end_on_signals() -> Result<(), String> {
    host::watch_end_signals(|sig| {
        let why = if sig == libc::SIGINT {
            "SIGINT"
        } else {
            "SIGTERM"
        };
        end_title_then(why, Then::Signal(sig));
    })
}

#[derive(Debug)]
enum Refused {
    Held(std::path::PathBuf),
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Held(path) => write!(
                f,
                "another leviak is running this title on the same data folder (it holds {}); \
                 two would write one save",
                path.display()
            ),
            Refused::Failed(why) => f.write_str(why),
        }
    }
}

/// console does when it suspends a title. The title's suspend routine waits
/// for a state that only its constrained routine brings about; called alone
/// it never returns.
fn constrain_then_suspend(constrain: &[usize], suspend: &[usize]) {
    notify(constrained, constrain);
    notify(routines, suspend);
}

fn notify(registered: fn() -> MutexGuard<'static, Vec<Registration>>, ids: &[usize]) {
    for id in ids {
        let current = registered().iter().find(|r| r.0 == *id).copied();
        let Some((_, routine, context)) = current else { continue };
        // SAFETY: a routine the title registered, with its own context.
        unsafe { routine(1, context as *mut c_void) };
    }
}

pub fn resolve(_dll: &str, name: &str) -> Option<usize> {
    resolve_exports! { name;
        RegisterAppStateChangeNotification, UnregisterAppStateChangeNotification,
        RegisterAppConstrainedChangeNotification, UnregisterAppConstrainedChangeNotification,
    }
}
