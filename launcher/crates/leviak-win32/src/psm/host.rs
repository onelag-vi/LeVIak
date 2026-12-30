use std::sync::atomic::{AtomicBool, Ordering};

use super::Refused;

static SIGNAL_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static SIGNALLED: AtomicBool = AtomicBool::new(false);

const END_SIGNALS: [libc::c_int; 2] = [libc::SIGTERM, libc::SIGINT];

/// `SIGTERM` or `SIGINT`: the first one wakes the thread; a second one is fatal at once, so a
/// title that does not end can still be stopped. Only async-signal-safe calls.
extern "C" fn on_end_signal(sig: libc::c_int) {
    if SIGNALLED.swap(true, Ordering::SeqCst) {
        // SAFETY: async-signal-safe; the signal is blocked in this handler, so the raised one
        // arrives with the default action once it returns.
        unsafe {
            libc::signal(sig, libc::SIG_DFL);
            libc::raise(sig);
        }
        return;
    }
    let byte = sig as u8;
    // SAFETY: a write of one byte to our own pipe.
    unsafe {
        libc::write(
            SIGNAL_PIPE.load(Ordering::Acquire),
            (&raw const byte).cast(),
            1,
        )
    };
}

pub(super) fn watch_end_signals(then: fn(libc::c_int)) -> Result<(), String> {
    use std::io::Read;
    use std::os::fd::IntoRawFd;
    let (mut read, write) = std::io::pipe().map_err(|e| format!("pipe2: {e}"))?;
    SIGNAL_PIPE.store(write.into_raw_fd(), Ordering::Release);
    std::thread::Builder::new()
        .name("end signals".into())
        .spawn(move || {
            let mut byte = [0u8];
            loop {
                match read.read(&mut byte) {
                    Ok(1) => {
                        then(libc::c_int::from(byte[0]));
                        return;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    _ => return,
                }
            }
        })
        .map_err(|e| format!("no thread for the end signals: {e}"))?;
    for sig in END_SIGNALS {
        // SAFETY: a handler that makes only async-signal-safe calls.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_end_signal as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(sig, &action, std::ptr::null_mut()) != 0 {
                return Err(format!(
                    "sigaction({sig}): {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }
    Ok(())
}

struct Instance {
    file: std::fs::File,
    inherited: bool,
}

static HELD: std::sync::OnceLock<Instance> = std::sync::OnceLock::new();

pub fn reserve_instance(path: &std::path::Path) -> Result<std::fs::File, String> {
    lock_instance(path).map_err(|refused| refused.to_string())
}

pub fn hold_instance(path: &std::path::Path) -> Result<(), String> {
    let open: Vec<std::os::fd::RawFd> = std::fs::read_dir("/proc/self/fd")
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    let held = match open.into_iter().find_map(|fd| adopt_instance_lock(fd, path)) {
        Some(file) => Instance { file, inherited: true },
        None => Instance { file: reserve_instance(path)?, inherited: false },
    };
    let _ = HELD.set(held);
    Ok(())
}

fn adopt_instance_lock(fd: std::os::fd::RawFd, path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::MetadataExt;
    let wanted = std::fs::metadata(path).ok()?;
    // SAFETY: an `fstat` into a local.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0
        || st.st_dev != wanted.dev()
        || st.st_ino != wanted.ino()
    {
        return None;
    }
    // SAFETY: `fd` is open (fstat answered) and names our lock file; nothing else owns it.
    unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    Some(unsafe { std::fs::File::from_raw_fd(fd) })
}

fn pass_instance_lock() {
    use std::os::fd::AsRawFd;
    if let Some(held) = HELD.get() {
        // SAFETY: clears close-on-exec on our own descriptor, just before the exec.
        unsafe { libc::fcntl(held.file.as_raw_fd(), libc::F_SETFD, 0) };
    }
}

fn lock_instance(path: &std::path::Path) -> Result<std::fs::File, Refused> {
    use std::os::fd::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| Refused::Failed(format!("{}: {e}", path.display())))?;
    // SAFETY: an advisory lock on our own open file.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = std::io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
            Refused::Held(path.to_owned())
        } else {
            Refused::Failed(format!("{}: {error}", path.display()))
        });
    }
    Ok(file)
}

/// Returns only if it could not.
/// Whether the launcher keeps a copy of the instance lock while it replaces this process.
pub(super) fn holds_an_inherited_lock() -> bool {
    HELD.get().is_some_and(|held| held.inherited)
}

pub(super) fn relaunch(args: &[std::ffi::OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::env::current_exe()
        .map(|exe| {
            let mut command = std::process::Command::new(exe);
            command.args(args);
            // The relaunched title keeps the instance lock: no moment where another
            // `leviak` could take it.
            pass_instance_lock();
            leviak_linux::sys::flush_before_exit();
            leviak_linux::sys::write_profile();
            command.exec()
        })
        .unwrap_or_else(|e| e)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::fs::tests::TempDir;

    #[test]
    fn a_failed_suspend_or_expired_deferral_never_notifies_the_launcher() {
        fn unexpected() -> bool {
            panic!("requested a restart after a failed close")
        }
        assert_ne!(Then::Exit.status(false, Some(unexpected)), 0);
        assert_ne!(Then::Exit.status(true, Some(|| false)), 0);
        assert_eq!(Then::Exit.status(true, Some(|| true)), 0);
        assert_eq!(Then::Exit.status(true, None), 0);
    }

    #[test]
    fn a_second_instance_on_one_data_folder_is_refused_until_the_first_is_gone() {
        // A child forked while the lock is held holds it on after `drop(first)`.
        let _alone = crate::forks::alone();
        let dir = TempDir::new("psm-lock");
        let path = dir.path().join("instance.lock");
        let first = lock_instance(&path).unwrap();
        let refused = lock_instance(&path).unwrap_err();
        assert!(matches!(&refused, Refused::Held(held) if *held == path), "{refused:?}");
        drop(first);
        assert!(lock_instance(&path).is_ok(), "free once the first lets go");
    }

    #[test]
    fn a_relaunch_adopts_the_lock_it_inherits_and_no_other_file() {
        // A child forked while the lock is held holds it on after `drop(adopted)`.
        let _alone = crate::forks::alone();
        use std::os::fd::{AsRawFd, IntoRawFd};
        let dir = TempDir::new("psm-adopt");
        let path = dir.path().join("instance.lock");
        let other = dir.path().join("other.lock");
        std::fs::write(&other, b"").unwrap();
        let held = lock_instance(&path).unwrap().into_raw_fd();
        assert!(adopt_instance_lock(held, &other).is_none(), "another file");
        let adopted = adopt_instance_lock(held, &path).expect("the lock file");
        assert_eq!(adopted.as_raw_fd(), held);
        let flags = unsafe { libc::fcntl(held, libc::F_GETFD) };
        assert_eq!(
            flags & libc::FD_CLOEXEC,
            libc::FD_CLOEXEC,
            "nothing started later holds it"
        );
        assert!(
            lock_instance(&path).is_err(),
            "still locked: no window for a second leviak"
        );
        drop(adopted);
        assert!(lock_instance(&path).is_ok());
        assert!(
            adopt_instance_lock(-1, &path).is_none(),
            "no such descriptor"
        );
    }

    static GOT: std::sync::OnceLock<std::sync::mpsc::SyncSender<libc::c_int>> =
        std::sync::OnceLock::new();

    fn got(sig: libc::c_int) {
        if let Some(tx) = GOT.get() {
            let _ = tx.try_send(sig);
        }
    }

    const SIGNAL_CHILD: &str = "PSM_SIGNAL_CHILD";

    // The handlers are process-wide and a second signal is fatal, so each test raises in its own process.
    fn in_own_process(name: &str) -> std::process::Output {
        let _forking = crate::forks::starting();
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([&format!("psm::host::tests::{name}"), "--exact", "--test-threads=1"])
            .env(SIGNAL_CHILD, "1")
            .output()
            .unwrap()
    }

    #[test]
    fn the_first_end_signal_reaches_the_thread_as_a_close() {
        if std::env::var_os(SIGNAL_CHILD).is_none() {
            let out = in_own_process("the_first_end_signal_reaches_the_thread_as_a_close");
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}");
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        GOT.set(tx).unwrap();
        watch_end_signals(got).unwrap();
        // SAFETY: the handler is installed, so the signal does not end the test.
        unsafe { libc::raise(libc::SIGTERM) };
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(libc::SIGTERM));
    }

    #[test]
    fn a_second_end_signal_is_fatal() {
        if std::env::var_os(SIGNAL_CHILD).is_some() {
            watch_end_signals(|_| {}).unwrap();
            // SAFETY: the first is the handler's; the second takes the default action.
            unsafe {
                libc::raise(libc::SIGTERM);
                libc::raise(libc::SIGTERM);
            }
            std::process::exit(0);
        }
        use std::os::unix::process::ExitStatusExt;
        let status = in_own_process("a_second_end_signal_is_fatal").status;
        assert_eq!(status.signal(), Some(libc::SIGTERM), "{status:?}");
    }
}
