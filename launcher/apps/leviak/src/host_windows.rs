//! What a run and its files ask of the system.

use std::ffi::{OsStr, c_void};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        instances: u32,
        out: u32,
        into: u32,
        timeout: u32,
        security: *const c_void,
    ) -> *mut c_void;
    fn PeekNamedPipe(
        pipe: *mut c_void,
        out: *mut c_void,
        len: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: u32, information: *const c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
    fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
    fn WaitForSingleObject(object: *mut c_void, ms: u32) -> u32;
    fn LockFileEx(file: *mut c_void, flags: u32, reserved: u32, low: u32, high: u32, at: *mut Overlapped) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn FileTimeToSystemTime(time: *const u64, out: *mut [u16; 8]) -> i32;
    fn SystemTimeToFileTime(time: *const [u16; 8], out: *mut u64) -> i32;
    fn SystemTimeToTzSpecificLocalTimeEx(zone: *const c_void, utc: *const [u16; 8], out: *mut [u16; 8]) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn IsProcessInJob(process: *mut c_void, job: *mut c_void, result: *mut i32) -> i32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumWindows(each: unsafe extern "system" fn(*mut c_void, isize) -> i32, with: isize) -> i32;
    fn GetWindowThreadProcessId(window: *mut c_void, pid: *mut u32) -> u32;
    fn IsWindowVisible(window: *mut c_void) -> i32;
    fn PostMessageW(window: *mut c_void, message: u32, w: usize, l: isize) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtResumeProcess(process: *mut c_void) -> i32;
}

#[repr(C)]
struct Overlapped {
    status: [usize; 2],
    offset: [u32; 2],
    event: *mut c_void,
}

const CTRL_C: u32 = 0;
const CTRL_BREAK: u32 = 1;

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// An open file as one process names it to another that inherits it.
pub type Raw = usize;

pub fn raw(of: &impl AsRawHandle) -> Raw {
    of.as_raw_handle() as usize
}

/// # Safety
/// `raw` was inherited for this process to own, and is adopted once.
pub unsafe fn adopt(raw: Raw) -> File {
    let _ = inheritable(raw, false);
    // SAFETY: as this function's contract.
    File::from(unsafe { OwnedHandle::from_raw_handle(raw as *mut c_void) })
}

fn inheritable(raw: Raw, on: bool) -> io::Result<()> {
    const INHERIT: u32 = 1;
    // SAFETY: no pointers to memory; one that is no handle is refused.
    done(unsafe { SetHandleInformation(raw as *mut c_void, INHERIT, u32::from(on)) })
}

/// A file that is gone with its last handle and holds `bytes`.
pub fn nameless(bytes: &[u8]) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file)
}

/// The two ends of what the host and the title's benchmark tell each other over.
pub struct Ack {
    pipe: File,
    /// Milliseconds a read waits for; 0 for ever.
    patience: AtomicU64,
}

pub fn ack_pair() -> io::Result<(Ack, Ack)> {
    const DUPLEX: u32 = 3;
    const FIRST_INSTANCE: u32 = 0x8_0000;
    const REJECT_REMOTE: u32 = 8;
    const ROOM: u32 = 64 << 10;
    static MADE: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        r"\\.\pipe\leviak-ack-{}-{}-{}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed),
        leviak_linux::clock::monotonic().as_nanos()
    );
    let path = wide(OsStr::new(&name));
    // SAFETY: a name that ends in a zero, and no security attributes.
    let ours = unsafe {
        CreateNamedPipeW(path.as_ptr(), DUPLEX | FIRST_INSTANCE, REJECT_REMOTE, 1, ROOM, ROOM, 0, ptr::null())
    };
    if ours as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle made above, owned from here on.
    let ours = File::from(unsafe { OwnedHandle::from_raw_handle(ours) });
    let theirs = OpenOptions::new().read(true).write(true).open(&name)?;
    Ok((Ack::over(ours), Ack::over(theirs)))
}

/// # Safety
/// As for [`adopt`].
pub unsafe fn adopt_ack(raw: Raw) -> io::Result<Ack> {
    // SAFETY: as this function's contract.
    Ok(Ack::over(unsafe { adopt(raw) }))
}

impl Ack {
    fn over(pipe: File) -> Self {
        Self { pipe, patience: AtomicU64::new(0) }
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        let ms = timeout.map_or(0, |timeout| (timeout.as_millis() as u64).max(1));
        self.patience.store(ms, Ordering::Relaxed);
        Ok(())
    }

    /// Whether there is something to read; `None` once the other end is closed and all is read.
    fn ready(&self) -> io::Result<Option<bool>> {
        const BROKEN_PIPE: i32 = 109;
        let mut available = 0;
        // SAFETY: an open pipe; nothing is asked for but how much there is.
        let peeked = done(unsafe {
            let pipe = self.pipe.as_raw_handle();
            PeekNamedPipe(pipe, ptr::null_mut(), 0, ptr::null_mut(), &mut available, ptr::null_mut())
        });
        match peeked {
            Ok(()) => Ok(Some(available > 0)),
            Err(why) if why.raw_os_error() == Some(BROKEN_PIPE) => Ok(None),
            Err(why) => Err(why),
        }
    }
}

impl AsRawHandle for Ack {
    fn as_raw_handle(&self) -> *mut c_void {
        self.pipe.as_raw_handle()
    }
}

impl Read for Ack {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let began = Instant::now();
        let patience = Duration::from_millis(self.patience.load(Ordering::Relaxed));
        loop {
            match self.ready()? {
                Some(true) => return self.pipe.read(out),
                None => return Ok(0),
                Some(false) if !patience.is_zero() && began.elapsed() >= patience => {
                    return Err(ErrorKind::WouldBlock.into());
                }
                Some(false) => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}

impl Write for &Ack {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&self.pipe).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for Ack {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The exit code of what [`Group::kill`] ends, which [`signal`] knows.
const KILLED: u32 = 0xE000_0009;
/// The exit code of what Ctrl+C or Ctrl+Break ended.
const CONTROL_C_EXIT: u32 = 0xC000_013A;

struct Job(OwnedHandle);

impl Job {
    /// What is in it ends with this process, however this one ends.
    fn new() -> io::Result<Self> {
        const EXTENDED_LIMITS: u32 = 9;
        const KILL_ON_JOB_CLOSE: u32 = 0x2000;
        /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags are used.
        #[repr(C)]
        struct Limits {
            times: [u64; 2],
            flags: u32,
            rest: [u64; 15],
        }
        const _: () = assert!(size_of::<Limits>() == 144);
        // SAFETY: no security and no name.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle made above, owned from here on.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(job) });
        let limits = Limits { times: [0; 2], flags: KILL_ON_JOB_CLOSE, rest: [0; 15] };
        // SAFETY: `limits` is the structure the class names, of the size given.
        done(unsafe {
            let len = size_of::<Limits>() as u32;
            SetInformationJobObject(job.0.as_raw_handle(), EXTENDED_LIMITS, (&raw const limits).cast(), len)
        })?;
        Ok(job)
    }
}

static TRACKED: Mutex<Option<Group>> = Mutex::new(None);

/// A child and what it starts in turn.
#[derive(Clone)]
pub struct Group {
    job: Arc<Job>,
    pid: u32,
}

impl Group {
    /// Asks it to end: with Ctrl+Break where it has our console, the one thing a process without a
    /// window hears. Without a console nothing can be asked, and it is killed.
    pub fn end(&self) {
        // SAFETY: no pointers.
        if unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK, self.pid) } == 0 {
            self.kill();
        }
    }

    pub fn kill(&self) {
        // SAFETY: the job's own handle.
        unsafe { TerminateJobObject(self.job.0.as_raw_handle(), KILLED) };
    }

    /// Whether the process `pid` is one of these.
    fn holds(&self, pid: u32) -> bool {
        const QUERY_LIMITED: u32 = 0x1000;
        // SAFETY: a handle of our own, owned from here on, and room for the answer.
        unsafe {
            let process = OpenProcess(QUERY_LIMITED, 0, pid);
            if process.is_null() {
                return false;
            }
            let process = OwnedHandle::from_raw_handle(process);
            let mut inside = 0;
            IsProcessInJob(process.as_raw_handle(), self.job.0.as_raw_handle(), &mut inside) != 0 && inside != 0
        }
    }

    /// Asks each of their windows to close, as its own close button does.
    pub fn close_windows(&self) {
        const CLOSE: u32 = 0x10;
        unsafe extern "system" fn each(window: *mut c_void, group: isize) -> i32 {
            // SAFETY: `group` is the group `close_windows` waits with, and `window` one the system names.
            unsafe {
                let group = &*(group as *const Group);
                let mut pid = 0;
                if IsWindowVisible(window) != 0 && GetWindowThreadProcessId(window, &mut pid) != 0 && group.holds(pid) {
                    PostMessageW(window, CLOSE, 0, 0);
                }
            }
            1
        }
        // SAFETY: the callback runs before this returns, with this group alive.
        unsafe { EnumWindows(each, std::ptr::from_ref(self) as isize) };
    }

    /// One of these that has a window on the screen, if any does.
    pub fn shown(&self) -> Option<Shown> {
        struct Search<'a> {
            group: &'a Group,
            found: Option<Shown>,
        }
        unsafe extern "system" fn each(window: *mut c_void, search: isize) -> i32 {
            const SYNCHRONIZE_AND_QUERY: u32 = 0x10_1000;
            // SAFETY: `search` is what `shown` waits with, `window` one the system names, and the handle is owned from here on.
            unsafe {
                let search = &mut *(search as *mut Search);
                let mut pid = 0;
                if IsWindowVisible(window) != 0 && GetWindowThreadProcessId(window, &mut pid) != 0 && search.group.holds(pid) {
                    let process = OpenProcess(SYNCHRONIZE_AND_QUERY, 0, pid);
                    if !process.is_null() {
                        search.found = Some(Shown(OwnedHandle::from_raw_handle(process)));
                        return 0;
                    }
                }
            }
            1
        }
        let mut search = Search { group: self, found: None };
        // SAFETY: the callback runs before this returns, with the search alive.
        unsafe { EnumWindows(each, &raw mut search as isize) };
        search.found
    }
}

/// A process of a group's with a window of its own, held to learn how it ends.
pub struct Shown(OwnedHandle);

impl Shown {
    /// Its exit code, once it has ended.
    pub fn ended(&self) -> Option<i32> {
        const SIGNALED: u32 = 0;
        let (process, mut code) = (self.0.as_raw_handle(), 1);
        // SAFETY: a handle of our own, opened to wait for and to query, and room for the answer.
        (unsafe { WaitForSingleObject(process, 0) } == SIGNALED).then(|| {
            unsafe { GetExitCodeProcess(process, &mut code) };
            code as i32
        })
    }
}

const NO_WINDOW: u32 = 0x0800_0000;

/// [`spawn`], for a console program whose console nobody is to see.
pub fn spawn_unseen(command: &mut Command) -> io::Result<(Child, Group)> {
    start(command, &[], NO_WINDOW)
}

/// Has `command` start without a console of its own.
pub fn quiet(command: &mut Command) {
    command.creation_flags(NO_WINDOW);
}

/// Starts `command` in a group of its own, which inherits `inherited`.
pub fn spawn(command: &mut Command, inherited: &[Raw]) -> io::Result<(Child, Group)> {
    start(command, inherited, 0)
}

fn start(command: &mut Command, inherited: &[Raw], flags: u32) -> io::Result<(Child, Group)> {
    const SUSPENDED: u32 = 4;
    const NEW_PROCESS_GROUP: u32 = 0x200;
    // Every process started meanwhile inherits them too, so the starts here go one at a time.
    static ONE: Mutex<()> = Mutex::new(());
    struct Lent<'a>(&'a [Raw]);
    impl Drop for Lent<'_> {
        fn drop(&mut self) {
            for &raw in self.0 {
                let _ = inheritable(raw, false);
            }
        }
    }
    let job = Arc::new(Job::new()?);
    let mut child = {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _lent = Lent(inherited);
        for &raw in inherited {
            inheritable(raw, true)?;
        }
        command.creation_flags(SUSPENDED | NEW_PROCESS_GROUP | flags).spawn()?
    };
    // Suspended until it is in the job, so that all it starts is too.
    // SAFETY: both handles are live.
    let started = unsafe {
        let process = child.as_raw_handle();
        done(AssignProcessToJobObject(job.0.as_raw_handle(), process)).and_then(|()| match NtResumeProcess(process) {
            0.. => Ok(()),
            status => Err(io::Error::other(format!("the process did not start running: {status:#x}"))),
        })
    };
    if let Err(why) = started {
        let _ = child.kill();
        let _ = child.wait();
        return Err(why);
    }
    let pid = child.id();
    Ok((child, Group { job, pid }))
}

fn tracked() -> std::sync::MutexGuard<'static, Option<Group>> {
    TRACKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The group a stop goes to.
pub fn track(group: &Group) {
    *tracked() = Some(group.clone());
}

pub fn untrack() {
    *tracked() = None;
}

pub fn stop_tracked(kill: bool) {
    let group = tracked().clone();
    if let Some(group) = group {
        if kill { group.kill() } else { group.end() }
    }
}

/// Windows calls this on a thread of its own.
unsafe extern "system" fn on_end(event: u32) -> i32 {
    crate::run::child::end_asked();
    if matches!(event, CTRL_C | CTRL_BREAK) {
        return 1;
    }
    // The console closes or the session ends: Windows ends the process once this returns, and in
    // a few seconds whatever it does.
    loop {
        std::thread::park();
    }
}

/// Whether the system's asking this process to end is for [`crate::run::child::end_asked`].
pub fn watch(on: bool) {
    // SAFETY: a handler with the signature Windows asks for, which lives for the process.
    unsafe { SetConsoleCtrlHandler(on_end, i32::from(on)) };
}

/// Windows ends a child through [`track`], which sees a stop that came before it.
pub struct Held;

impl Held {
    pub fn signals() -> Self {
        Self
    }

    pub fn not_in(&self, _command: &mut Command) {}
}

impl Drop for Held {
    fn drop(&mut self) {}
}

/// The end of a child, which stays to be reaped.
pub struct Ending(OwnedHandle);

impl Ending {
    pub fn of(child: &Child) -> io::Result<Self> {
        use std::os::windows::io::AsHandle;
        child.as_handle().try_clone_to_owned().map(Self)
    }

    /// Whether it ended, after waiting for it that long.
    pub fn within(&self, ms: i32) -> io::Result<bool> {
        const ENDED: u32 = 0;
        const TIMEOUT: u32 = 258;
        // SAFETY: this value's own handle.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), ms as u32) } {
            ENDED => Ok(true),
            TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// The signal that would have ended it on Linux, by Linux's number: Windows has only exit codes.
pub fn signal(status: &ExitStatus) -> Option<i32> {
    const ILL: i32 = 4;
    const ABRT: i32 = 6;
    const FPE: i32 = 8;
    const KILL: i32 = 9;
    const SEGV: i32 = 11;
    const TERM: i32 = 15;
    Some(match status.code()? as u32 {
        KILLED => KILL,
        CONTROL_C_EXIT => TERM,
        0xC000_001D | 0xC000_0096 => ILL,
        0xC000_008C..=0xC000_0095 => FPE,
        // A fail-fast, which is how Rust aborts, and our own `abort_now`.
        0xC000_0409 | 0x4000_0015 => ABRT,
        // Other errors of the system's: an access violation, a stack overflow, a missing library.
        0xC000_0000..=0xC0FF_FFFF => SEGV,
        _ => return None,
    })
}

/// Takes the file's lock for as long as it is open, unless another holds it.
pub fn lock(file: &File) -> bool {
    const AT_ONCE: u32 = 1;
    const EXCLUSIVE: u32 = 2;
    // Nobody may read the locked bytes, so they are far past what the file says of its holder.
    let mut at = Overlapped { status: [0; 2], offset: [0, 0x4000_0000], event: ptr::null_mut() };
    // SAFETY: an open file, and a lock refused or given before the call returns.
    unsafe { LockFileEx(file.as_raw_handle(), EXCLUSIVE | AT_ONCE, 0, 1, 0, &mut at) != 0 }
}

/// Moves `from` to `to` where nothing is.
pub fn rename_new(from: &Path, to: &Path) -> bool {
    // SAFETY: two names that end in a zero.
    unsafe { MoveFileExW(wide(from.as_os_str()).as_ptr(), wide(to.as_os_str()).as_ptr(), 0) != 0 }
}

pub fn open_at_once(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// Makes `link` another name of `file`, which is beside it. A symbolic link needs a right users
/// do not have.
pub fn link_beside(file: &OsStr, link: &Path) -> io::Result<()> {
    std::fs::hard_link(link.with_file_name(file), link)
}

/// Only what `setup` builds asks for it, and it builds nothing here.
pub fn link_folder(_folder: &Path, _link: &Path) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

/// Who may read the file is what its folder says.
pub fn share(_file: &File) -> io::Result<()> {
    Ok(())
}

/// Differs when the file was changed or is another one.
#[derive(PartialEq)]
pub struct Identity((u64, u64), i128, u64);

pub fn identity(path: &Path, m: &Metadata) -> Option<Identity> {
    let path = std::fs::canonicalize(path).ok()?;
    let stat = leviak_linux::fs::stat(&path).ok()?;
    Some(Identity(stat.id, stat.modified, m.len()))
}

/// The most memory a child of ours had, in bytes; 0 where the system does not say.
pub fn children_peak() -> u64 {
    0
}

pub fn under_sudo() -> bool {
    false
}

/// The files this process may have open, and its memory mappings: Windows has no such limits.
pub fn limits() -> (Option<u64>, Option<u64>) {
    (None, None)
}

/// Whether a library preloaded into this process exports `name`: Windows preloads none.
pub fn preloaded(_name: &std::ffi::CStr) -> bool {
    false
}

/// This thread's stack: its lowest address and its end.
pub fn stack_bounds() -> (usize, usize) {
    leviak_linux::thread::stack_bounds()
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
    const SECOND: i64 = 10_000_000;
    const UNIX_EPOCH: i64 = 11_644_473_600;
    let time = at.saturating_add(UNIX_EPOCH).saturating_mul(SECOND).max(0) as u64;
    let (mut utc, mut local, mut there) = ([0; 8], [0; 8], time);
    // SAFETY: live in- and out-pointers of the kinds asked for; null is the zone in use.
    unsafe {
        FileTimeToSystemTime(&time, &mut utc);
        if SystemTimeToTzSpecificLocalTimeEx(ptr::null(), &utc, &mut local) == 0 {
            local = utc;
        }
        SystemTimeToFileTime(&local, &mut there);
    }
    let [year, month, _, day, hour, minute, second, _] = local;
    Local {
        year: year.into(),
        month: month.into(),
        day: day.into(),
        hour: hour.into(),
        minute: minute.into(),
        second: second.into(),
        ahead: (there as i64 - time as i64) / SECOND,
    }
}
