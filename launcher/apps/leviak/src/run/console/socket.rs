use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
pub(super) use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
use std::path::{Path, PathBuf};

pub(super) fn path(dir: &Path) -> io::Result<PathBuf> {
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != leviak_linux::sys::euid() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Expected a private console directory",
        ));
    }
    Ok(dir.join("commands.sock"))
}

pub(super) fn bind(dir: &Path) -> io::Result<Listener> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let path = path(dir)?;
    // The launcher holds run.lock. An abrupt exit can leave a stale socket, never replace another file.
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_socket() || meta.uid() != leviak_linux::sys::euid() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        match Stream::connect(&path) {
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            _ => return Err(io::ErrorKind::AddrInUse.into()),
        }
    }
    let listener = Listener::bind(&path)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub(super) fn connect(dir: &Path) -> io::Result<Stream> {
    Stream::connect(path(dir)?)
}

/// Whether the other end is gone.
pub(super) fn hung_up(stream: &Stream) -> bool {
    let mut state = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: 0,
        revents: 0,
    };
    // SAFETY: the stream remains open and state describes one pollfd.
    unsafe { libc::poll(&mut state, 1, 0) > 0 && state.revents & (libc::POLLHUP | libc::POLLERR) != 0 }
}
