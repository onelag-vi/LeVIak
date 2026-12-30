//! What the experiments ask of the system's files and processes.

use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    fs::{self, DirEntry, File, Metadata, OpenOptions, Permissions},
    io,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    process::ExitStatus,
};

/// Whether experiments can run on this system at all.
pub fn allowed() -> Result<()> {
    Ok(())
}

/// Bytes of the disk `entry` takes.
pub fn taken(_entry: &DirEntry, metadata: &Metadata) -> u64 {
    metadata.blocks().saturating_mul(512)
}

/// Opens a file to read, never what a link points at, and never waiting for a pipe's writer.
pub fn open_plain(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

/// How many names the file has.
pub fn links(_path: &Path, metadata: &Metadata) -> io::Result<u64> {
    Ok(metadata.nlink())
}

pub fn runs(metadata: &Metadata) -> bool {
    metadata.permissions().mode() & 0o100 != 0
}

/// Makes `path` a program only this user may run, and none may write.
pub fn seal_program(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(0o500))
}

/// Gives a folder back to this user alone.
pub fn reclaim(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(0o700))
}

pub fn private_folder(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub fn private_temporary(dir: &Path) -> io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new().permissions(Permissions::from_mode(0o600)).tempfile_in(dir)
}

/// The file locked for this process; `None` while another holds it.
pub fn lock(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().create(true).truncate(false).mode(0o600).write(true).open(path)?;
    // SAFETY: an open descriptor of ours.
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        return Ok(Some(file));
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock { Ok(None) } else { Err(error) }
}

pub fn path_of(bytes: &[u8]) -> PathBuf {
    OsStr::from_bytes(bytes).into()
}

pub fn signal(status: &ExitStatus) -> Option<i32> {
    status.signal()
}

/// Refuses a build folder too large, too deep or of too many files.
pub fn build_size(root: &Path) -> Result<()> {
    fn scan(dir: OwnedFd, budget: &mut u64, entries: &mut usize, depth: usize) -> Result<()> {
        ensure!(depth < 96, "build directory too deep");
        let path = format!("/proc/self/fd/{}", dir.as_raw_fd());
        for item in fs::read_dir(path)? {
            let item = item?;
            let md = match item.metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            *entries = entries.checked_sub(1).context("too many build files")?;
            *budget = budget
                .checked_sub(md.blocks().saturating_mul(512))
                .context("build exceeded 16 GiB")?;
            if md.is_dir() {
                match File::options()
                    .read(true)
                    .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                    .open(item.path())
                {
                    Ok(child) => scan(child.into(), budget, entries, depth + 1)?,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
    scan(File::open(root)?.into(), &mut (16 << 30), &mut 500_000, 0)
}
