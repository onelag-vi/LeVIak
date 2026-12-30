//! The commands come from the title's own overlay, its script and its key binds; no socket here
//! takes them from another program yet.

use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

/// Never made.
pub(super) enum Listener {}

/// Never made.
pub(super) enum Stream {}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "dev.console_socket works only on Linux; dev.console_overlay works here")
}

pub(super) fn bind(_: &Path) -> io::Result<Listener> {
    Err(missing())
}

pub(super) fn connect(_: &Path) -> io::Result<Stream> {
    Err(missing())
}

pub(super) fn hung_up(stream: &Stream) -> bool {
    match *stream {}
}

impl Listener {
    pub(super) fn incoming(&self) -> std::iter::Empty<io::Result<Stream>> {
        match *self {}
    }
}

impl Stream {
    pub(super) fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        match *self {}
    }

    pub(super) fn set_write_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        match *self {}
    }

    pub(super) fn try_clone(&self) -> io::Result<Self> {
        match *self {}
    }
}

impl Read for Stream {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        match *self {}
    }
}

impl Read for &Stream {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        match **self {}
    }
}

impl Write for Stream {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        match *self {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match *self {}
    }
}
