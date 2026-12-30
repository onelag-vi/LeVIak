//! What each host does its own way: the Windows half of `host.rs`.

use std::ffi::{OsStr, c_void};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use super::*;

mod os {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct Overlapped {
        pub status: usize,
        pub moved: usize,
        pub low: u32,
        pub high: u32,
        pub event: *mut c_void,
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn GetLogicalDrives() -> u32;
        pub fn GetFileInformationByHandle(file: *mut c_void, out: *mut c_void) -> i32;
        pub fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            out: *mut c_void,
            size: u32,
        ) -> i32;
        pub fn SetFileTime(
            file: *mut c_void,
            created: *const super::FILETIME,
            read: *const super::FILETIME,
            written: *const super::FILETIME,
        ) -> i32;
        pub fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
        pub fn GetFileType(file: *mut c_void) -> u32;
        pub fn GetStdHandle(which: u32) -> *mut c_void;
        pub fn GetDiskFreeSpaceExW(
            dir: *const u16,
            usable: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
        pub fn ReOpenFile(file: *mut c_void, access: u32, share: u32, flags: u32) -> *mut c_void;
        pub fn CreateEventW(
            attributes: *const c_void,
            manual: i32,
            set: i32,
            name: *const u16,
        ) -> *mut c_void;
        pub fn ReadFile(
            file: *mut c_void,
            buf: *mut u8,
            len: u32,
            moved: *mut u32,
            at: *mut Overlapped,
        ) -> i32;
        pub fn WriteFile(
            file: *mut c_void,
            buf: *const u8,
            len: u32,
            moved: *mut u32,
            at: *mut Overlapped,
        ) -> i32;
        pub fn GetOverlappedResult(
            file: *mut c_void,
            at: *mut Overlapped,
            moved: *mut u32,
            wait: i32,
        ) -> i32;
    }

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn NtQueryInformationFile(
            file: *mut c_void,
            status: *mut [usize; 2],
            out: *mut c_void,
            size: u32,
            class: i32,
        ) -> i32;
    }
}

/// What moving a file to another volume is refused with: `ERROR_NOT_SAME_DEVICE`.
pub const ANOTHER_VOLUME: i32 = 17;

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The Win32 code of a host error: itself.
pub fn win32_code(code: i32) -> u32 {
    code as u32
}

/// Every drive of the host is its own, unless remounted with [`mount_at`].
pub fn drives() -> HashMap<char, PathBuf> {
    // SAFETY: no arguments.
    let mask = unsafe { os::GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| (letter, PathBuf::from(format!(r"{letter}:\"))))
        .collect()
}

/// The root of the current drive.
pub fn root() -> PathBuf {
    std::path::absolute(r"\").unwrap_or_else(|_| PathBuf::from(r"\"))
}

pub fn trimmed_root(root: PathBuf) -> PathBuf {
    plain(&root).components().collect()
}

/// `path` without the `\\?\` that [`std::fs::canonicalize`] puts before a drive.
pub fn plain(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .map_or_else(|| path.to_owned(), PathBuf::from)
}

/// A host path under no drive.
pub fn unmounted(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

/// When the directory last changed, to tell a changed one.
pub fn changed(meta: &Metadata) -> (i64, i64) {
    (meta.last_write_time() as i64, 0)
}

/// Created, last read and last written.
pub fn times(meta: &Metadata) -> (FILETIME, FILETIME, FILETIME) {
    let time = |ticks: u64| FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    (time(meta.creation_time()), time(meta.last_access_time()), time(meta.last_write_time()))
}

pub fn attributes(meta: &Metadata, _name: Option<&OsStr>) -> u32 {
    meta.file_attributes()
}

pub fn set_attributes(path: &Path, _meta: &Metadata, attributes: u32) -> io::Result<()> {
    // SAFETY: a NUL-terminated path.
    done(unsafe { os::SetFileAttributesW(wide(path).as_ptr(), attributes) })
}

/// Sets the times that are given.
pub fn set_times(
    file: &File,
    created: Option<FILETIME>,
    read: Option<FILETIME>,
    written: Option<FILETIME>,
) -> io::Result<()> {
    let [created, read, written] =
        [&created, &read, &written].map(|at| at.as_ref().map_or(null(), std::ptr::from_ref));
    // SAFETY: an open file, and each time null or this frame's.
    done(unsafe { os::SetFileTime(file.as_raw_handle(), created, read, written) })
}

/// Which file it is, and how it lies on the disk.
pub struct Identity {
    pub volume: u64,
    pub index: u64,
    pub links: u32,
    pub allocated: u64,
}

pub fn identity(file: &File) -> io::Result<Identity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut standard = FILE_STANDARD_INFO::default();
    // SAFETY: an open file, and structures of the sizes given.
    unsafe {
        let file = file.as_raw_handle();
        done(os::GetFileInformationByHandle(file, (&raw mut info).cast()))?;
        let (out, size) = ((&raw mut standard).cast(), size_of_val(&standard) as u32);
        done(os::GetFileInformationByHandleEx(file, FileStandardInfo, out, size))?;
    }
    Ok(Identity {
        volume: info.dwVolumeSerialNumber.into(),
        index: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
        links: info.nNumberOfLinks,
        allocated: standard.AllocationSize as u64,
    })
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    let which = |path: &Path| {
        let mut options = OpenOptions::new();
        // Neither reads nor writes, so a file another program holds is told too.
        options.access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        identity(&options.open(path).ok()?).ok().map(|id| (id.volume, id.index))
    };
    matches!((which(a), which(b)), (Some(a), Some(b)) if a == b)
}

pub fn for_directory(options: &mut OpenOptions) {
    options.read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
}

pub fn write_through(options: &mut OpenOptions) {
    options.custom_flags(FILE_FLAG_WRITE_THROUGH);
}

/// Reads and writes at an offset, which leave the file's own position where it is. Windows moves
/// the position of a file opened for waiting on, and does its transfers one at a time, so these go
/// through the same file opened again, for transfers that overlap.
#[derive(Default)]
pub struct Positioned(OnceLock<File>);

impl Positioned {
    fn again(&self, file: &File) -> io::Result<&File> {
        if let Some(again) = self.0.get() {
            return Ok(again);
        }
        const ACCESS_INFORMATION: i32 = 8;
        const SHARE_ALL: u32 = 7;
        let mut access = 0u32;
        let mut status = [0usize; 2];
        // SAFETY: an open file and a word for its access. `ReOpenFile` gives what the file allows,
        // not what `file` was opened for, so it is asked for no more than that.
        let again = unsafe {
            let (out, class) = ((&raw mut access).cast(), ACCESS_INFORMATION);
            let refused =
                os::NtQueryInformationFile(file.as_raw_handle(), &mut status, out, 4, class);
            if refused != 0 {
                return Err(io::Error::from_raw_os_error(ERROR_INVALID_HANDLE as i32));
            }
            os::ReOpenFile(file.as_raw_handle(), access, SHARE_ALL, FILE_FLAG_OVERLAPPED)
        };
        if again == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: opened above, and owned by this alone.
        let again = unsafe { File::from_raw_handle(again) };
        Ok(self.0.get_or_init(|| again))
    }

    fn transfer(
        &self,
        file: &File,
        offset: u64,
        start: impl FnOnce(*mut c_void, *mut os::Overlapped) -> i32,
    ) -> io::Result<usize> {
        thread_local! {
            // SAFETY: integers and nulls only. One for each thread, closed when it ends.
            static EVENT: File = unsafe {
                File::from_raw_handle(os::CreateEventW(null(), 1, 0, null()))
            };
        }
        let file = self.again(file)?.as_raw_handle();
        EVENT.with(|event| {
            let mut at = os::Overlapped {
                status: 0,
                moved: 0,
                low: offset as u32,
                high: (offset >> 32) as u32,
                event: event.as_raw_handle(),
            };
            let mut moved = 0;
            let mut result = done(start(file, &mut at));
            let pending = ERROR_IO_PENDING as i32;
            if result.as_ref().is_err_and(|e| e.raw_os_error() == Some(pending)) {
                // SAFETY: waits until the kernel is done with `at`.
                result = done(unsafe { os::GetOverlappedResult(file, &mut at, &mut moved, 1) });
            }
            match result {
                Ok(()) => Ok(at.moved),
                Err(e) if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) => Ok(0),
                Err(e) => Err(e),
            }
        })
    }

    pub fn read(&self, file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        self.transfer(file, offset, |file, at| {
            // SAFETY: the buffer outlives the transfer, which `transfer` waits for.
            unsafe { os::ReadFile(file, buf.as_mut_ptr(), len, null_mut(), at) }
        })
    }

    pub fn write(&self, file: &File, buf: &[u8], offset: u64) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        self.transfer(file, offset, |file, at| {
            // SAFETY: as above.
            unsafe { os::WriteFile(file, buf.as_ptr(), len, null_mut(), at) }
        })
    }
}

/// One of the process's standard streams: 0, 1 or 2.
#[derive(Clone, Copy)]
pub struct Stream(pub i32);

impl Stream {
    fn handle(self) -> io::Result<*mut c_void> {
        // SAFETY: an integer only.
        let handle = unsafe { os::GetStdHandle(STD_INPUT_HANDLE.wrapping_sub(self.0 as u32)) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::from_raw_os_error(ERROR_INVALID_HANDLE as i32));
        }
        Ok(handle)
    }

    pub fn read(self, buf: &mut [u8]) -> io::Result<usize> {
        const ERROR_BROKEN_PIPE: i32 = 109;
        let stream = self.handle()?;
        let (len, mut moved) = (buf.len().min(u32::MAX as usize) as u32, 0);
        // SAFETY: the process's stream and a writable buffer.
        match done(unsafe { os::ReadFile(stream, buf.as_mut_ptr(), len, &mut moved, null_mut()) }) {
            Ok(()) => Ok(moved as usize),
            // The end of a pipe.
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE) => Ok(0),
            Err(e) => Err(e),
        }
    }

    pub fn write(self, buf: &[u8]) -> io::Result<usize> {
        let stream = self.handle()?;
        let (len, mut moved) = (buf.len().min(u32::MAX as usize) as u32, 0);
        // SAFETY: the process's stream and a readable buffer.
        done(unsafe { os::WriteFile(stream, buf.as_ptr(), len, &mut moved, null_mut()) })?;
        Ok(moved as usize)
    }

    pub fn kind(self) -> io::Result<u32> {
        Ok(kind_of(self.handle()?))
    }
}

pub fn file_type(file: &File) -> io::Result<u32> {
    Ok(kind_of(file.as_raw_handle()))
}

fn kind_of(handle: *mut c_void) -> u32 {
    // SAFETY: an open handle.
    unsafe { os::GetFileType(handle) }
}

/// The target of a link, as the host writes one that is relative.
pub fn relative_target(target: &str) -> PathBuf {
    PathBuf::from(target.replace('/', "\\"))
}

pub fn symlink(to: &Path, at: &Path, directory: bool) -> io::Result<()> {
    if directory {
        std::os::windows::fs::symlink_dir(to, at)
    } else {
        std::os::windows::fs::symlink_file(to, at)
    }
}

/// Bytes the caller may use, in all, and free.
pub fn disk_space(dir: &Path) -> Result<(u64, u64, u64), u32> {
    let (mut usable, mut total, mut free) = (0, 0, 0);
    // SAFETY: a NUL-terminated path and three words.
    let ok = unsafe {
        os::GetDiskFreeSpaceExW(wide(dir).as_ptr(), &mut usable, &mut total, &mut free)
    };
    done(ok).map_err(|e| io_error_to_win32(&e))?;
    Ok((usable, total, free))
}
