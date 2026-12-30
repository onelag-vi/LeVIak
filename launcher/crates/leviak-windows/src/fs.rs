//! Files: access at a place, what they are on the disk, and directories held in use.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

#[repr(C)]
#[derive(Default)]
struct ByHandle {
    attributes: u32,
    created: [u32; 2],
    read: [u32; 2],
    written: [u32; 2],
    volume: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

#[repr(C)]
#[derive(Default)]
struct Standard {
    allocated: i64,
    end: i64,
    links: u32,
    deleted: u8,
    directory: u8,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFileInformationByHandle(file: *mut c_void, out: *mut ByHandle) -> i32;
    fn GetFileInformationByHandleEx(file: *mut c_void, class: i32, out: *mut Standard, size: u32) -> i32;
    fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
}

/// What one read gives, from any number of threads at once. Moves the file's own place.
pub fn read_at(file: &File, out: &mut [u8], at: u64) -> io::Result<usize> {
    const END_OF_FILE: i32 = 38;
    match file.seek_read(out, at) {
        Err(why) if why.raw_os_error() == Some(END_OF_FILE) => Ok(0),
        read => read,
    }
}

/// Windows takes no such advice for an open file; its own reading ahead follows the reads.
pub fn will_need(_file: &File, _at: i64, _len: i64) {}

/// Leaves the file's own place after what was read.
pub fn read_exact_at(file: &File, mut out: &mut [u8], mut at: u64) -> io::Result<()> {
    while !out.is_empty() {
        match file.seek_read(out, at) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = &mut out[n..];
                at += n as u64;
            }
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(why) => return Err(why),
        }
    }
    Ok(())
}

/// Leaves the file's own place after what was written.
pub fn write_all_at(file: &File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                at += n as u64;
            }
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(why) => return Err(why),
        }
    }
    Ok(())
}

pub struct Stat {
    /// The same for two names of one file.
    pub id: (u64, u64),
    /// Its names.
    pub links: u64,
    /// Bytes of the disk it takes.
    pub allocated: u64,
    /// Nanoseconds of the last write, since 1970.
    pub modified: i128,
}

/// Opens a directory too.
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Of `path` itself, if it is a link.
pub fn stat(path: &Path) -> io::Result<Stat> {
    const READ_ATTRIBUTES: u32 = 0x80;
    const STANDARD: i32 = 1;
    const UNIX_EPOCH: i128 = 116_444_736_000_000_000;
    let file = OpenOptions::new()
        .access_mode(READ_ATTRIBUTES)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(path)?;
    let (mut info, mut standard) = (ByHandle::default(), Standard::default());
    // SAFETY: an open file, and out-pointers of the kinds and the size stated.
    let ok = unsafe {
        let file = file.as_raw_handle();
        GetFileInformationByHandle(file, &mut info) != 0
            && GetFileInformationByHandleEx(file, STANDARD, &mut standard, size_of::<Standard>() as u32) != 0
    };
    if !ok {
        return Err(io::Error::last_os_error());
    }
    let [high, low] = info.index;
    let [low_time, high_time] = info.written;
    Ok(Stat {
        id: (info.volume.into(), u64::from(high) << 32 | u64::from(low)),
        links: info.links.into(),
        allocated: standard.allocated as u64,
        modified: (i128::from(u64::from(high_time) << 32 | u64::from(low_time)) - UNIX_EPOCH) * 100,
    })
}

/// Of a file or a directory.
pub fn set_modified(path: &Path, time: SystemTime) -> io::Result<()> {
    const WRITE_ATTRIBUTES: u32 = 0x100;
    OpenOptions::new().access_mode(WRITE_ATTRIBUTES).custom_flags(BACKUP_SEMANTICS).open(path)?.set_modified(time)
}

// A directory has no locks here. One open to add files to stands for a hold of it, and one that
// shares it with no such other for its removal; to list, read, write and remove what is in it asks
// for neither.
const ADD_FILE: u32 = 2;
const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const SHARE_DELETE: u32 = 4;

fn open_directory(path: &Path, share: u32) -> io::Result<File> {
    OpenOptions::new().access_mode(ADD_FILE).share_mode(share).custom_flags(BACKUP_SEMANTICS).open(path)
}

/// Makes the directory, and keeps [`idle_directory`] off it while the file lives.
pub fn hold_directory(path: &Path) -> io::Result<File> {
    const SHARING_VIOLATION: i32 = 32;
    loop {
        std::fs::create_dir_all(path)?;
        match open_directory(path, SHARE_READ | SHARE_WRITE | SHARE_DELETE) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => {}
            Err(why) if why.raw_os_error() == Some(SHARING_VIOLATION) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// The directory for one to remove, if none holds it: none can while the file lives.
pub fn idle_directory(dir: &Path) -> Option<File> {
    open_directory(dir, SHARE_READ | SHARE_DELETE).ok()
}

/// Moves the file `from` to `to`, in place of what is there. One that reads `to` keeps what it
/// opened; one that shares it with no such move, as some programs do for a moment, is waited for.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    const NORMAL: u32 = 0x80;
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const PATIENCE: Duration = Duration::from_millis(250);
    let name: Vec<u16> = from.as_os_str().encode_wide().chain([0]).collect();
    // A file made as a temporary one would stay marked so.
    // SAFETY: a name that ends in a zero.
    if unsafe { SetFileAttributesW(name.as_ptr(), NORMAL) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let began = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Err(why)
                if matches!(why.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION))
                    && began.elapsed() < PATIENCE =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            moved => return moved,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("leviak-fs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn bytes_go_where_they_are_said_to_and_a_short_file_is_an_error() {
        let dir = scratch("at");
        let path = dir.join("file");
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        write_all_at(&file, b"later", 8).unwrap();
        write_all_at(&file, b"first", 0).unwrap();
        let mut out = [0; 13];
        read_exact_at(&file, &mut out, 0).unwrap();
        assert_eq!(&out, b"first\0\0\0later");
        assert_eq!(read_exact_at(&file, &mut out, 1).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        drop(file);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_names_of_a_file_are_one_and_its_last_write_is_the_systems() {
        let dir = scratch("stat");
        let [a, b, c] = ["a", "b", "c"].map(|name| dir.join(name));
        std::fs::write(&a, vec![7; 100_000]).unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        std::fs::write(&c, b"c").unwrap();
        let [a_stat, b_stat, c_stat] = [&a, &b, &c].map(|path| stat(path).unwrap());
        assert_eq!(a_stat.id, b_stat.id);
        assert_ne!(a_stat.id, c_stat.id);
        assert_eq!([a_stat.links, c_stat.links], [2, 1]);
        assert!(a_stat.allocated > 0);
        let written = std::fs::metadata(&a).unwrap().modified().unwrap();
        let since = written.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        assert_eq!(a_stat.modified, since as i128);
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        set_modified(&dir, hour_ago).unwrap();
        let off = stat(&dir).unwrap().modified - hour_ago.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i128;
        assert!(off.abs() < 100, "a directory too: {off}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_directory_in_use_is_not_idle_and_one_being_removed_is_waited_for() {
        let dir = scratch("held").join("one");
        let first = hold_directory(&dir).unwrap();
        let second = hold_directory(&dir).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        drop(first);
        assert!(idle_directory(&dir).is_none());
        drop(second);
        let idle = idle_directory(&dir).expect("none holds it");
        assert!(idle_directory(&dir).is_none());
        let waiting = std::thread::spawn({
            let dir = dir.clone();
            move || hold_directory(&dir).map(|held| (held, dir.exists()))
        });
        std::thread::sleep(Duration::from_millis(60));
        assert!(!waiting.is_finished());
        std::fs::remove_dir_all(&dir).unwrap();
        drop(idle);
        let (held, there) = waiting.join().unwrap().unwrap();
        assert!(there, "made anew");
        assert!(!dir.join("file").exists());
        drop(held);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_file_is_replaced_while_it_is_read_and_one_held_tighter_is_waited_for() {
        const READ: u32 = 1;
        let dir = scratch("replace");
        let (from, to) = (dir.join("from"), dir.join("to"));
        let write = |text: &str| {
            std::fs::write(&from, text).unwrap();
        };
        std::fs::write(&to, "one").unwrap();

        let mut reader = File::open(&to).unwrap();
        write("two");
        replace(&from, &to).unwrap();
        let mut seen = String::new();
        io::Read::read_to_string(&mut reader, &mut seen).unwrap();
        assert_eq!((seen.as_str(), std::fs::read_to_string(&to).unwrap().as_str()), ("one", "two"));
        assert!(!from.exists());

        let held = || OpenOptions::new().read(true).share_mode(READ).open(&to).unwrap();
        let tight = held();
        write("three");
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(40));
                drop(tight);
            });
            replace(&from, &to).unwrap();
        });
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "three");

        let tight = held();
        write("four");
        replace(&from, &to).expect_err("never let go");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "three");
        assert!(from.exists(), "the new one is not lost");
        drop(tight);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
