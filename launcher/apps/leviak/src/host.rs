//! What a run and its files ask of the system.

use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicI32, Ordering};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

/// An open file as one process names it to another that inherits it.
pub type Raw = RawFd;

pub fn raw(of: &impl AsRawFd) -> Raw {
    of.as_raw_fd()
}

/// # Safety
/// `raw` was inherited for this process to own, and is adopted once.
pub unsafe fn adopt(raw: Raw) -> File {
    // SAFETY: as this function's contract.
    File::from(unsafe { OwnedFd::from_raw_fd(raw) })
}

/// A file of no name that holds `bytes`.
pub fn nameless(bytes: &[u8]) -> io::Result<File> {
    // SAFETY: a NUL-terminated name.
    let fd = unsafe { libc::memfd_create(c"leviak-handoff".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor made above, owned from here on.
    let mut file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.write_all(bytes)?;
    Ok(file)
}

/// The two ends of what the host and the title's benchmark tell each other over.
pub type Ack = UnixStream;

pub fn ack_pair() -> io::Result<(Ack, Ack)> {
    UnixStream::pair()
}

/// # Safety
/// As for [`adopt`].
pub unsafe fn adopt_ack(raw: Raw) -> io::Result<Ack> {
    // SAFETY: as this function's contract.
    let ack = UnixStream::from(unsafe { OwnedFd::from_raw_fd(raw) });
    // SAFETY: no pointers, and the descriptor is open.
    if unsafe { libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(ack)
}

pub const WATCHED: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

static TRACKED: AtomicI32 = AtomicI32::new(0);

/// A child and what it starts in turn.
#[derive(Debug, Clone)]
pub struct Group(i32);

impl Group {
    /// Asks it to end.
    pub fn end(&self) {
        // SAFETY: no pointers.
        unsafe { libc::kill(-self.0, libc::SIGTERM) };
    }

    pub fn kill(&self) {
        // SAFETY: no pointers.
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
    }

    /// Asks it to end by its window: here a signal says the same.
    pub fn close_windows(&self) {
        self.end();
    }

    /// One of these that has a window on the screen: here nothing tells.
    pub fn shown(&self) -> Option<Shown> {
        None
    }
}

/// A process of a group's with a window of its own.
pub struct Shown;

impl Shown {
    /// Its exit code, once it has ended.
    pub fn ended(&self) -> Option<i32> {
        Some(0)
    }
}

/// Has `command` start without a console of its own: none has one here.
pub fn quiet(_command: &mut Command) {}

/// [`spawn`], for a program that would otherwise open a console: none does here.
pub fn spawn_unseen(command: &mut Command) -> io::Result<(Child, Group)> {
    spawn(command, &[])
}

/// Starts `command` in a group of its own, which inherits `inherited`.
pub fn spawn(command: &mut Command, inherited: &[Raw]) -> io::Result<(Child, Group)> {
    command.process_group(0);
    if !inherited.is_empty() {
        let inherited = inherited.to_vec();
        // SAFETY: `fcntl` is async-signal-safe and touches only descriptors.
        unsafe {
            command.pre_exec(move || {
                for fd in &inherited {
                    if libc::fcntl(*fd, libc::F_SETFD, 0) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
    }
    let child = command.spawn()?;
    let group = Group(child.id() as i32);
    Ok((child, group))
}

/// The group a stop goes to.
pub fn track(group: &Group) {
    TRACKED.store(group.0, Ordering::SeqCst);
}

pub fn untrack() {
    TRACKED.store(0, Ordering::SeqCst);
}

/// Async-signal-safe.
pub fn stop_tracked(kill: bool) {
    let tracked = TRACKED.load(Ordering::SeqCst);
    if tracked > 0 {
        let group = Group(tracked);
        if kill { group.kill() } else { group.end() }
    }
}

extern "C" fn on_signal(_: libc::c_int) {
    crate::run::child::end_asked();
}

/// Whether the system's asking this process to end is for [`crate::run::child::end_asked`].
pub fn watch(on: bool) {
    let handler = if on { on_signal as extern "C" fn(libc::c_int) as usize } else { libc::SIG_DFL };
    for signal in WATCHED {
        // SAFETY: a zeroed action is a valid one, and its handler is async-signal-safe.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler;
            action.sa_flags = libc::SA_RESTART;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// Keeps this thread's stop signals waiting until the child to send them on to is known.
pub struct Held(libc::sigset_t);

impl Held {
    pub fn signals() -> Self {
        // SAFETY: zeroed sets are valid ones, and every pointer is to a live one.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            let mut old: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for signal in WATCHED {
                libc::sigaddset(&mut set, signal);
            }
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut old);
            Self(old)
        }
    }

    /// The child needs its original mask at exec.
    pub fn not_in(&self, command: &mut Command) {
        let original_mask = self.0;
        // SAFETY: sigprocmask is async-signal-safe and the mask is owned by this closure.
        unsafe {
            command.pre_exec(move || {
                if libc::sigprocmask(libc::SIG_SETMASK, &original_mask, std::ptr::null_mut()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: the mask `signals` took.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut()) };
    }
}

/// The end of a child, which stays to be reaped.
pub struct Ending(OwnedFd);

impl Ending {
    pub fn of(child: &Child) -> io::Result<Self> {
        // SAFETY: no pointers.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the descriptor made above, owned from here on.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd as i32) }))
    }

    /// Whether it ended, after waiting for it that long.
    pub fn within(&self, ms: i32) -> io::Result<bool> {
        let mut poll = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid entry.
        let ready = unsafe { libc::poll(&mut poll, 1, ms) };
        if ready >= 0 {
            return Ok(ready > 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() == ErrorKind::Interrupted { Ok(false) } else { Err(error) }
    }
}

/// The signal that ended it.
pub fn signal(status: &ExitStatus) -> Option<i32> {
    status.signal()
}

/// Takes the file's lock for as long as it is open, unless another holds it.
pub fn lock(file: &File) -> bool {
    // SAFETY: no pointers, and the descriptor is open.
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Moves `from` to `to` where nothing is.
pub fn rename_new(from: &Path, to: &Path) -> bool {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Err(Errno::INVAL) if to.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) => {
            std::fs::rename(from, to).is_ok()
        }
        result => result.is_ok(),
    }
}

/// Opens what may be a pipe or a device without waiting for it.
pub fn open_at_once(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)
}

/// Makes `link` another name of `file`, which is beside it.
pub fn link_beside(file: &OsStr, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(file, link)
}

pub fn link_folder(folder: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(folder, link)
}

/// Every user may read the file.
pub fn share(file: &File) -> io::Result<()> {
    file.set_permissions(std::fs::Permissions::from_mode(0o644))
}

/// Differs when the file was changed or is another one.
#[derive(PartialEq)]
pub struct Identity(u64, u64, i64, i64, u64);

pub fn identity(_path: &Path, m: &Metadata) -> Option<Identity> {
    Some(Identity(m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
}

/// The most memory a child of ours had, in bytes; 0 where the system does not say.
pub fn children_peak() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: `usage` is writable, and read only once filled.
    unsafe {
        if libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) == 0 {
            (usage.assume_init().ru_maxrss as u64).saturating_mul(1024)
        } else {
            0
        }
    }
}

/// A user's own start through `sudo`.
pub fn under_sudo() -> bool {
    // SAFETY: takes nothing.
    unsafe { libc::geteuid() == 0 && std::env::var_os("SUDO_UID").is_some() }
}

/// The files this process may have open, and its memory mappings.
pub fn limits() -> (Option<u64>, Option<u64>) {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes the one struct it is given.
    let fds = (unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0).then_some(limit.rlim_cur);
    let maps = std::fs::read_to_string("/proc/sys/vm/max_map_count").ok().and_then(|text| text.trim().parse().ok());
    (fds, maps)
}

/// Whether a library preloaded into this process exports `name`.
pub fn preloaded(name: &std::ffi::CStr) -> bool {
    // SAFETY: a NUL-terminated name.
    !unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }.is_null()
}

/// This thread's stack: its lowest address and its end.
pub fn stack_bounds() -> (usize, usize) {
    // SAFETY: reads this thread's own attributes into a zeroed struct, then frees them.
    unsafe {
        let mut attr: libc::pthread_attr_t = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
            return (0, 0);
        }
        let (mut addr, mut size) = (std::ptr::null_mut(), 0);
        libc::pthread_attr_getstack(&attr, &mut addr, &mut size);
        libc::pthread_attr_destroy(&mut attr);
        (addr as usize, addr as usize + size)
    }
}

/// A time of day where the user is.
pub struct Local {
    pub year: i64,
    pub month: usize,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Seconds it is ahead of UTC.
    pub ahead: i64,
}

pub fn local(at: i64) -> Local {
    // SAFETY: a zeroed `tm` is a valid one, and localtime_r fills it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut tm);
        tm
    };
    Local {
        year: i64::from(tm.tm_year) + 1900,
        month: tm.tm_mon as usize + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        ahead: tm.tm_gmtoff,
    }
}
