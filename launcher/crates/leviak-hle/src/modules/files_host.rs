//! What the CRT's file calls ask of Linux.

use std::ffi::{CString, c_int};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use super::{File, Stat, WIN_O_APPEND, WIN_O_CREAT, WIN_O_EXCL, WIN_O_RDWR, WIN_O_TRUNC, WIN_O_WRONLY};

/// The errno of a failed host call.
pub(super) fn errno() -> c_int {
    io_errno(std::io::Error::last_os_error())
}

/// The errno of a failed host call made through `std`.
pub(super) fn io_errno(err: std::io::Error) -> c_int {
    err.raw_os_error().unwrap_or(libc::EIO)
}

fn c_path(path: &Path) -> Result<CString, c_int> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| libc::EINVAL)
}

/// `fopen`, with a mode of C's own letters.
pub(super) fn open_stream(path: &Path, mode: &str) -> Result<File, c_int> {
    let path = c_path(path)?;
    let mode = CString::new(mode).map_err(|_| libc::EINVAL)?;
    // SAFETY: valid NUL-terminated C strings.
    let fp = unsafe { libc::fopen(path.as_ptr(), mode.as_ptr()) };
    if fp.is_null() { Err(errno()) } else { Ok(fp.cast()) }
}

/// `open`, with `flags` as the title's CRT has them. A file made is read-only unless `writable`.
pub(super) fn open(path: &Path, flags: i32, writable: bool) -> Result<c_int, c_int> {
    let path = c_path(path)?;
    let mut posix_flags = match flags & 3 {
        WIN_O_WRONLY => libc::O_WRONLY,
        WIN_O_RDWR => libc::O_RDWR,
        _ => libc::O_RDONLY,
    };
    for (win, posix) in [
        (WIN_O_APPEND, libc::O_APPEND),
        (WIN_O_CREAT, libc::O_CREAT),
        (WIN_O_TRUNC, libc::O_TRUNC),
        (WIN_O_EXCL, libc::O_EXCL),
    ] {
        if flags & win != 0 {
            posix_flags |= posix;
        }
    }
    let posix_mode: libc::c_uint = if writable { 0o644 } else { 0o444 };
    // SAFETY: a valid NUL-terminated C string.
    let fd = unsafe { libc::open(path.as_ptr(), posix_flags, posix_mode) };
    if fd < 0 { Err(errno()) } else { Ok(fd) }
}

fn unix_mode_to_win_stat_mode(mode: libc::mode_t) -> u16 {
    let file_type = match mode & libc::S_IFMT {
        libc::S_IFDIR => 0x4000u16,
        libc::S_IFCHR => 0x2000u16,
        libc::S_IFIFO => 0x1000u16,
        _ => 0x8000u16,
    };
    let perms = (mode & 0o777) as u16;
    file_type | perms
}

pub(super) fn stat(path: &Path) -> std::io::Result<Stat> {
    let st = std::fs::metadata(path)?;
    Ok(Stat {
        dev: st.dev() as u32,
        ino: st.ino() as u16,
        mode: unix_mode_to_win_stat_mode(st.mode()),
        links: st.nlink().min(i16::MAX as u64) as i16,
        rdev: st.rdev() as u32,
        size: st.size(),
        accessed: st.atime(),
        modified: st.mtime(),
        changed: st.ctime(),
    })
}

pub(super) fn set_writable(path: &Path, writable: bool) -> std::io::Result<()> {
    let current = std::fs::metadata(path)?.mode() & 0o777;
    let next = if writable { current | 0o200 } else { current & !0o222 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(next))
}

/// When the file was last read and written, in seconds since 1970: `None` is now.
pub(super) fn set_times(path: &Path, times: Option<(i64, i64)>) -> Result<(), c_int> {
    let path = c_path(path)?;
    let ts = times.map(|(read, written)| [read, written].map(|tv_sec| libc::timespec { tv_sec, tv_nsec: 0 }));
    let ts = ts.as_ref().map_or(std::ptr::null(), |ts| ts.as_ptr());
    // SAFETY: a NUL-terminated path, and null or two valid entries.
    if unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), ts, 0) } != 0 {
        return Err(errno());
    }
    Ok(())
}
