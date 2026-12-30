//! What the experiments ask of the system's files and processes. An experiment runs a stranger's
//! build, and Windows has none of the confinement that is run under: nothing here builds or runs one.

use anyhow::{Result, bail};
use std::{
    fs::{self, DirEntry, File, Metadata, TryLockError},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::ExitStatus,
};

pub const ONLY_LINUX: &str = "Experiments run only on Linux, which can isolate them from your files.";

/// Nothing of the experiments starts, their network included.
pub fn allowed() -> Result<()> {
    bail!(ONLY_LINUX)
}

pub fn taken(entry: &DirEntry, metadata: &Metadata) -> u64 {
    leviak_windows::fs::stat(&entry.path()).map_or(metadata.len(), |stat| stat.allocated)
}

/// Opens a file to read; a link is opened itself, and is no file.
pub fn open_plain(path: &Path) -> io::Result<File> {
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    File::options().read(true).custom_flags(OPEN_REPARSE_POINT).open(path)
}

pub fn links(path: &Path, _metadata: &Metadata) -> io::Result<u64> {
    Ok(leviak_windows::fs::stat(path)?.links)
}

/// Windows keeps no such mark.
pub fn runs(_metadata: &Metadata) -> bool {
    false
}

pub fn seal_program(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, ONLY_LINUX))
}

pub fn reclaim(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// In the user's own folders, which Windows keeps from other users.
pub fn private_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub fn private_temporary(dir: &Path) -> io::Result<tempfile::NamedTempFile> {
    tempfile::NamedTempFile::new_in(dir)
}

pub fn lock(path: &Path) -> io::Result<Option<File>> {
    let file = File::options().create(true).truncate(false).write(true).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

pub fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

pub fn signal(_status: &ExitStatus) -> Option<i32> {
    None
}

pub fn build_size(_root: &Path) -> Result<()> {
    bail!(ONLY_LINUX)
}
