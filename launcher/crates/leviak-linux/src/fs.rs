//! Files: access at a place, what they are on the disk, and directories held in use.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;
use std::time::SystemTime;

/// What one read gives, from any number of threads at once.
pub fn read_at(file: &File, out: &mut [u8], at: u64) -> io::Result<usize> {
    file.read_at(out, at)
}

/// Has the system start reading what will be asked for.
pub fn will_need(file: &File, at: i64, len: i64) {
    // SAFETY: a descriptor the file holds; advice touches no memory.
    unsafe { libc::posix_fadvise(file.as_raw_fd(), at, len, libc::POSIX_FADV_WILLNEED) };
}

pub fn read_exact_at(file: &File, out: &mut [u8], at: u64) -> io::Result<()> {
    file.read_exact_at(out, at)
}

pub fn write_all_at(file: &File, bytes: &[u8], at: u64) -> io::Result<()> {
    file.write_all_at(bytes, at)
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

/// Of `path` itself, if it is a link.
pub fn stat(path: &Path) -> io::Result<Stat> {
    let meta = std::fs::symlink_metadata(path)?;
    Ok(Stat {
        id: (meta.dev(), meta.ino()),
        links: meta.nlink(),
        allocated: meta.blocks() * 512,
        modified: i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
    })
}

/// Of a file or a directory.
pub fn set_modified(path: &Path, time: SystemTime) -> io::Result<()> {
    File::open(path)?.set_modified(time)
}

/// Makes the directory, and keeps [`idle_directory`] off it while the file lives.
pub fn hold_directory(path: &Path) -> io::Result<File> {
    loop {
        std::fs::create_dir_all(path)?;
        let file = match File::open(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        file.lock_shared()?;
        if file.metadata()?.nlink() != 0 {
            return Ok(file);
        }
    }
}

/// The directory for one to remove, if none holds it: none can while the file lives.
pub fn idle_directory(dir: &Path) -> Option<File> {
    let file = File::open(dir).ok()?;
    file.try_lock().ok()?;
    (file.metadata().ok()?.nlink() != 0).then_some(file)
}
