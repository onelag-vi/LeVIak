use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::process::Child;

/// A finished recording's file, mapped to be read.
pub struct Map {
    at: *const u8,
    len: usize,
}

// SAFETY: `at` is the map's own private read-only mapping, never written and unmapped only
// on drop, so it may move to another thread.
unsafe impl Send for Map {}
// SAFETY: as above, `&Map` only reads the mapping.
unsafe impl Sync for Map {}

impl Map {
    pub fn new(file: &File, len: usize) -> io::Result<Self> {
        // SAFETY: a new mapping where the kernel chooses, of an open descriptor; nothing of ours
        // is replaced.
        let map = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        if map == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { at: map.cast(), len })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `new` mapped `len` readable bytes that live until drop. The recording is a
        // finished one: truncating the file under the mapping would fault the read.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the mapping `new` made, whose slices all borrowed `self`.
        unsafe { libc::munmap(self.at.cast_mut().cast(), self.len) };
    }
}

/// A child to be killed from another thread than the one that waits for it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Running(u32);

impl Running {
    pub fn of(child: &Child) -> Self {
        Self(child.id())
    }

    /// # Safety
    /// The child has not been reaped.
    pub unsafe fn kill(self) {
        // SAFETY: no pointers, and the pid is still that child's.
        unsafe { libc::kill(self.0 as i32, libc::SIGKILL) };
    }

    /// Waits for the end of the child, which stays to be reaped.
    pub fn ended(self) {
        let mut ended = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        // SAFETY: `ended` is a writable `siginfo_t`.
        while unsafe { libc::waitid(libc::P_PID, self.0, ended.as_mut_ptr(), libc::WEXITED | libc::WNOWAIT) } == -1
            && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
        {}
    }
}
