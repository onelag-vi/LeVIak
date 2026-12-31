//! What the launcher asks of the system.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};

/// Why LeVIak cannot install, update or build itself here.
pub const NO_INSTALL: Option<&str> = None;

/// Why mods cannot be added here.
pub const NO_MODS: Option<&str> = None;

/// Windows' window for the virtual memory; there is none here.
pub fn virtual_memory() {}

/// Opens a folder, a file or a web page in the user's own program for it.
pub fn open(what: &str) {
    let _ = Command::new("xdg-open")
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Opens a file that is no link, without waiting for one that is a pipe or a device.
pub fn open_itself(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

/// Opens a folder that is no link, for [`beneath`].
pub fn open_folder(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path)
}

/// Opens what is at `path` inside `folder`. The kernel refuses a path that leaves it: an absolute one,
/// `..` or a link.
pub fn beneath(folder: &File, path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_MAGICLINKS;
    Ok(File::from(openat2(folder.as_fd(), path, flags, Mode::empty(), resolve)?))
}

pub fn has_display() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Runs `command` to its end, and ends it when this process ends.
/// `input` is given to it whole: it reads all of that before it answers. One that ends before
/// still has its exit waited for.
pub fn run_while_we_live(command: &mut Command, input: &str) -> io::Result<Output> {
    let us = std::process::id() as libc::pid_t;
    // SAFETY: async-signal-safe calls only, without pointers.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != us {
                libc::_exit(1);
            }
            Ok(())
        });
    }
    let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = io::Write::write_all(&mut stdin, input.as_bytes());
    }
    child.wait_with_output()
}

/// Runs `command` in this process's place. Returns only when it cannot.
pub fn replace(command: &mut Command) -> io::Error {
    command.exec()
}

/// The terminal a program gets that was not started from one.
pub fn hide_own_console() {}

/// The names people know the connected monitors by.
pub fn monitor_names() -> HashMap<String, String> {
    leviak_linux::drm::connector_display_names()
}

/// Where Steam keeps its accounts' folders.
pub fn steam_accounts(home: &Path) -> Vec<PathBuf> {
    [
        ".local/share/Steam/userdata",
        ".steam/root/userdata",
        ".steam/steam/userdata",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam/userdata",
        "snap/steam/common/.local/share/Steam/userdata",
    ]
    .map(|root| home.join(root))
    .into()
}

pub fn steam_runs() -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self")?.uid();
    for process in std::fs::read_dir("/proc")? {
        let process = process?;
        if process.metadata().is_ok_and(|m| m.uid() == uid)
            && std::fs::read(process.path().join("comm")).is_ok_and(|name| name == b"steam\n")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The one name of what is at `path`.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// An argument as Steam's launch options have it.
pub fn steam_quote(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`");
    format!("\"{text}\"")
}

/// The name of the file beside `link` that [`crate::host::link_beside`] made it another name of.
pub fn linked_beside(link: &Path) -> Option<OsString> {
    std::fs::read_link(link).ok()?.file_name().map(Into::into)
}

/// Makes a link at `at`, and tells whether this system lets a user make one to that.
#[cfg(test)]
pub fn link(to: impl AsRef<Path>, at: impl AsRef<Path>) -> bool {
    std::os::unix::fs::symlink(to, at).unwrap();
    true
}

/// Puts a folder's changed names on the disk.
pub fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}
