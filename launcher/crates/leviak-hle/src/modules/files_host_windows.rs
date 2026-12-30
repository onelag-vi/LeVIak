//! What the CRT's file calls ask of Windows: its own CRT, for the streams and the descriptors.
//!
//! All are opened binary, whatever the title asks: our calls on them (`leviak_win32::stdio`) do
//! what text needs themselves.

use std::ffi::c_int;
use std::fs::{File as HostFile, FileTimes, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{
    File, Stat, WIN_O_APPEND, WIN_O_CREAT, WIN_O_EXCL, WIN_O_RDWR, WIN_O_TRUNC, WIN_O_WRONLY, WIN_S_IWRITE,
    win32_to_errno,
};

type InvalidParameter = extern "C" fn(*const u16, *const u16, *const u16, u32, usize);

unsafe extern "C" {
    fn _wfopen(path: *const u16, mode: *const u16) -> File;
    fn _wopen(path: *const u16, flags: c_int, ...) -> c_int;
    fn _get_errno(out: *mut c_int) -> c_int;
    fn _set_thread_local_invalid_parameter_handler(handler: Option<InvalidParameter>) -> Option<InvalidParameter>;
}

/// The errno the CRT left.
pub(super) fn errno() -> c_int {
    let mut errno = 0;
    // SAFETY: a valid out-pointer.
    unsafe { _get_errno(&mut errno) };
    errno
}

/// The errno of a failed host call made through `std`.
pub(super) fn io_errno(err: std::io::Error) -> c_int {
    err.raw_os_error().map_or(libc::EIO, |code| win32_to_errno(code as u32))
}

/// Runs `f` with a mode or flag the CRT knows nothing of being an error, not the end of the process.
fn unkilled<R>(f: impl FnOnce() -> R) -> R {
    extern "C" fn go_on(_: *const u16, _: *const u16, _: *const u16, _: u32, _: usize) {}
    // SAFETY: the handler does nothing, and this thread's own is put back.
    unsafe {
        let before = _set_thread_local_invalid_parameter_handler(Some(go_on));
        let result = f();
        _set_thread_local_invalid_parameter_handler(before);
        result
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// `fopen`, with a mode of C's own letters.
pub(super) fn open_stream(path: &Path, mode: &str) -> Result<File, c_int> {
    let path = wide(path);
    let mode = mode.replace('b', "") + "b";
    let mode: Vec<u16> = mode.encode_utf16().chain([0]).collect();
    // SAFETY: NUL-terminated UTF-16.
    let fp = unkilled(|| unsafe { _wfopen(path.as_ptr(), mode.as_ptr()) });
    if fp.is_null() { Err(errno()) } else { Ok(fp) }
}

/// `open`, with `flags` as the title's CRT has them. A file made is read-only unless `writable`.
pub(super) fn open(path: &Path, flags: i32, writable: bool) -> Result<c_int, c_int> {
    const BINARY: i32 = 0x8000;
    const READABLE: i32 = 0x100;
    let path = wide(path);
    let taken = WIN_O_WRONLY | WIN_O_RDWR | WIN_O_APPEND | WIN_O_CREAT | WIN_O_TRUNC | WIN_O_EXCL;
    let flags = flags & taken | BINARY;
    let mode = if writable { READABLE | WIN_S_IWRITE } else { READABLE };
    // SAFETY: NUL-terminated UTF-16; the third argument is an integer.
    let fd = unkilled(|| unsafe { _wopen(path.as_ptr(), flags, mode) });
    if fd < 0 { Err(errno()) } else { Ok(fd) }
}

/// As the CRT's own, which knows neither a file's number nor its owner.
pub(super) fn stat(path: &Path) -> std::io::Result<Stat> {
    let st = std::fs::metadata(path)?;
    let seconds = |time: std::io::Result<SystemTime>| {
        time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
    };
    let kind = if st.is_dir() { 0x4000 | 0o111 } else { 0x8000 };
    let write = if st.permissions().readonly() { 0 } else { 0o222 };
    Ok(Stat {
        dev: 0,
        ino: 0,
        mode: kind | 0o444 | write,
        links: 1,
        rdev: 0,
        size: st.len(),
        accessed: seconds(st.accessed()),
        modified: seconds(st.modified()),
        changed: seconds(st.created()),
    })
}

pub(super) fn set_writable(path: &Path, writable: bool) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(!writable);
    std::fs::set_permissions(path, permissions)
}

/// When the file was last read and written, in seconds since 1970: `None` is now.
pub(super) fn set_times(path: &Path, times: Option<(i64, i64)>) -> Result<(), c_int> {
    const WRITE_ATTRIBUTES: u32 = 0x100;
    /// Opens a directory too.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let at = |seconds: i64| {
        let span = Duration::from_secs(seconds.unsigned_abs());
        if seconds < 0 { UNIX_EPOCH.checked_sub(span) } else { UNIX_EPOCH.checked_add(span) }
    };
    let (read, written) = match times {
        None => (SystemTime::now(), SystemTime::now()),
        Some((read, written)) => at(read).zip(at(written)).ok_or(libc::EINVAL)?,
    };
    OpenOptions::new()
        .access_mode(WRITE_ATTRIBUTES)
        .custom_flags(BACKUP_SEMANTICS)
        .open(path)
        .and_then(|file: HostFile| file.set_times(FileTimes::new().set_accessed(read).set_modified(written)))
        .map_err(io_errno)
}
