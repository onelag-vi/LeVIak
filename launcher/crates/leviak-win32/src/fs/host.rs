//! What each host does its own way: on Windows, `host_windows.rs` in place of this file.

use std::ffi::{CString, OsStr};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

use super::*;

// Windows FILETIME ticks (100 ns) between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// What moving a file to another volume is refused with.
pub const ANOTHER_VOLUME: i32 = libc::EXDEV;

/// The Win32 code of a host error.
pub fn win32_code(errno: i32) -> u32 {
    match errno {
        0 => ERROR_SUCCESS,
        libc::ENOENT => ERROR_FILE_NOT_FOUND,
        libc::ENOTDIR => ERROR_PATH_NOT_FOUND,
        libc::EACCES | libc::EPERM | libc::EROFS | libc::EISDIR => ERROR_ACCESS_DENIED,
        libc::EEXIST => ERROR_ALREADY_EXISTS,
        libc::EBADF => ERROR_INVALID_HANDLE,
        libc::ENOMEM => ERROR_NOT_ENOUGH_MEMORY,
        libc::EMFILE | libc::ENFILE => ERROR_TOO_MANY_OPEN_FILES,
        libc::EINVAL => ERROR_INVALID_PARAMETER,
        libc::ENOSPC | libc::EDQUOT => ERROR_DISK_FULL,
        libc::ENOTEMPTY => ERROR_DIR_NOT_EMPTY,
        libc::ENAMETOOLONG => ERROR_FILENAME_EXCED_RANGE,
        libc::ETIMEDOUT => ERROR_WAIT_TIMEOUT,
        _ => ERROR_INVALID_PARAMETER,
    }
}

/// `Z:` defaults to `/` (matching Wine) unless remounted with [`mount_at`].
pub fn drives() -> HashMap<char, PathBuf> {
    HashMap::from([('Z', PathBuf::from("/"))])
}

pub fn root() -> PathBuf {
    PathBuf::from("/")
}

pub fn trimmed_root(root: PathBuf) -> PathBuf {
    let bytes = root.as_os_str().as_bytes();
    let mut end = bytes.len();
    while end > 1 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    PathBuf::from(OsStr::from_bytes(&bytes[..end]))
}

/// A host path under no drive.
pub fn unmounted(path: &Path) -> String {
    format!("Z:{}", path.to_string_lossy().replace('/', "\\"))
}

/// When the directory last changed, to tell a changed one.
pub fn changed(meta: &Metadata) -> (i64, i64) {
    (meta.mtime(), meta.mtime_nsec())
}

/// Created, last read and last written.
pub fn times(meta: &Metadata) -> (FILETIME, FILETIME, FILETIME) {
    let ctime = unix_timespec_to_filetime(meta.ctime(), meta.ctime_nsec());
    let atime = unix_timespec_to_filetime(meta.atime(), meta.atime_nsec());
    let mtime = unix_timespec_to_filetime(meta.mtime(), meta.mtime_nsec());
    (ctime, atime, mtime)
}

pub fn attributes(meta: &Metadata, name: Option<&OsStr>) -> u32 {
    let mut attrs = 0u32;
    if meta.is_dir() {
        attrs |= FILE_ATTRIBUTE_DIRECTORY;
    }
    if meta.file_type().is_symlink() {
        attrs |= FILE_ATTRIBUTE_REPARSE_POINT;
    }
    if meta.permissions().readonly() && !meta.is_dir() {
        attrs |= FILE_ATTRIBUTE_READONLY;
    }
    if let Some(n) = name
        && n.as_bytes().starts_with(b".")
        && n != "."
        && n != ".."
    {
        attrs |= FILE_ATTRIBUTE_HIDDEN;
    }
    if attrs == 0 {
        attrs = FILE_ATTRIBUTE_NORMAL;
    }
    attrs
}

pub fn set_attributes(path: &Path, meta: &Metadata, attributes: u32) -> io::Result<()> {
    if meta.is_dir() {
        return Ok(());
    }
    let mut perms = meta.permissions();
    let mode = perms.mode();
    perms.set_mode(if attributes & FILE_ATTRIBUTE_READONLY != 0 {
        mode & !0o222
    } else {
        mode | 0o200
    });
    std::fs::set_permissions(path, perms)
}

/// Sets the times that are given. There is no setting when a file was created.
pub fn set_times(
    file: &File,
    _created: Option<FILETIME>,
    read: Option<FILETIME>,
    written: Option<FILETIME>,
) -> io::Result<()> {
    let time = |at: Option<FILETIME>| {
        at.map_or(libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT }, filetime_to_timespec)
    };
    let times = [time(read), time(written)];
    // SAFETY: valid fd and 2-element timespec array.
    if unsafe { libc::futimens(file.as_raw_fd(), times.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn unix_timespec_to_filetime(secs: i64, nsecs: i64) -> FILETIME {
    let ticks = secs
        .saturating_mul(10_000_000)
        .saturating_add(nsecs / 100)
        .saturating_add(FILETIME_UNIX_EPOCH as i64);
    FILETIME::from_ticks(ticks.max(0) as u64)
}

fn filetime_to_timespec(ft: FILETIME) -> libc::timespec {
    let ticks = ft.ticks();
    if ticks <= FILETIME_UNIX_EPOCH {
        return libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
    }
    let delta = ticks - FILETIME_UNIX_EPOCH;
    libc::timespec {
        tv_sec: (delta / 10_000_000) as libc::time_t,
        tv_nsec: ((delta % 10_000_000) * 100) as libc::c_long,
    }
}

/// Which file it is, and how it lies on the disk.
pub struct Identity {
    pub volume: u64,
    pub index: u64,
    pub links: u32,
    pub allocated: u64,
}

pub fn identity(file: &File) -> io::Result<Identity> {
    let meta = file.metadata()?;
    Ok(Identity {
        volume: meta.dev(),
        index: meta.ino(),
        links: meta.nlink() as u32,
        allocated: meta.blocks() * 512,
    })
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    matches!(
        (std::fs::metadata(a), std::fs::metadata(b)),
        (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino())
    )
}

pub fn for_directory(options: &mut OpenOptions) {
    options.read(true).custom_flags(libc::O_DIRECTORY);
}

pub fn write_through(options: &mut OpenOptions) {
    options.custom_flags(libc::O_SYNC);
}

/// Reads and writes at an offset, which leave the file's own position where it is.
#[derive(Default)]
pub struct Positioned;

impl Positioned {
    pub fn read(&self, file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        file.read_at(buf, offset)
    }

    pub fn write(&self, file: &File, buf: &[u8], offset: u64) -> io::Result<usize> {
        file.write_at(buf, offset)
    }
}

/// One of the process's standard streams.
#[derive(Clone, Copy)]
pub struct Stream(pub i32);

impl Stream {
    pub fn read(self, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: valid POSIX stdio fd and writable buffer.
        let n = unsafe { libc::read(self.0, buf.as_mut_ptr().cast(), buf.len()) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    pub fn write(self, buf: &[u8]) -> io::Result<usize> {
        // SAFETY: valid POSIX stdio fd and readable buffer.
        let n = unsafe { libc::write(self.0, buf.as_ptr().cast(), buf.len()) };
        usize::try_from(n).map_err(|_| io::Error::last_os_error())
    }

    pub fn kind(self) -> io::Result<u32> {
        kind_of(self.0)
    }
}

pub fn file_type(file: &File) -> io::Result<u32> {
    kind_of(file.as_raw_fd())
}

fn kind_of(fd: i32) -> io::Result<u32> {
    // SAFETY: valid fd and zeroed stat buffer.
    let mut st: libc::stat = unsafe { core::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(match st.st_mode & libc::S_IFMT {
        libc::S_IFREG | libc::S_IFDIR => FILE_TYPE_DISK,
        libc::S_IFCHR => FILE_TYPE_CHAR,
        libc::S_IFIFO | libc::S_IFSOCK => FILE_TYPE_PIPE,
        _ => FILE_TYPE_UNKNOWN,
    })
}

/// The target of a link, as the host writes one that is relative.
pub fn relative_target(target: &str) -> PathBuf {
    PathBuf::from(target.replace('\\', "/"))
}

/// A link has no kind here.
pub fn symlink(to: &Path, at: &Path, _directory: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

/// Bytes the caller may use, in all, and free.
pub fn disk_space(dir: &Path) -> Result<(u64, u64, u64), u32> {
    let c_path = CString::new(dir.as_os_str().as_bytes()).ok().ok_or(ERROR_INVALID_NAME)?;
    // SAFETY: NUL-terminated path and zeroed `statvfs` struct.
    let mut vfs: libc::statvfs = unsafe { core::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut vfs) } != 0 {
        return Err(last_os_error());
    }
    let frsize = if vfs.f_frsize > 0 {
        vfs.f_frsize
    } else {
        vfs.f_bsize
    };
    let avail = vfs.f_bavail.saturating_mul(frsize);
    let total = vfs.f_blocks.saturating_mul(frsize);
    let free = vfs.f_bfree.saturating_mul(frsize);
    Ok((avail, total, free))
}
