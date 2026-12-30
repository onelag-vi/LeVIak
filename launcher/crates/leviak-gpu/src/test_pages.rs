//! Pages of a test's own, from the system.

pub use host::{discard, resident};

/// Whether this process's stack or heap is among the title's addresses, where nothing but the
/// title's is read: Windows puts them there in one start of eight. The launcher starts such a
/// process again; a test that reads its own memory as the title's does not run in it.
pub fn among_the_titles() -> bool {
    let (stack, heap) = (0u8, Box::new(0u8));
    [&raw const stack, &raw const *heap].iter().any(|&at| leviak_linux::mem::SPACE.contains(&(at as usize)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Nothing,
    Read,
    Run,
}

/// Zeroed pages to read and write, none of them in memory before it is touched. Freed at the end.
pub struct Pages {
    pub at: usize,
    pub len: usize,
}

impl Pages {
    pub fn new(len: usize) -> Self {
        Self { at: host::map(len), len }
    }

    pub fn allow(&self, from: usize, len: usize, to: To) {
        assert!(from + len <= self.len);
        host::protect(self.at + from, len, to);
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        host::unmap(self.at, self.len);
    }
}

#[cfg(not(windows))]
mod host {
    use super::To;

    pub fn map(len: usize) -> usize {
        let access = libc::PROT_READ | libc::PROT_WRITE;
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        // SAFETY: a fresh mapping.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), len, access, flags, -1, 0) };
        assert_ne!(at, libc::MAP_FAILED);
        // SAFETY: the mapping just made.
        assert_eq!(unsafe { libc::madvise(at, len, libc::MADV_NOHUGEPAGE) }, 0);
        at as usize
    }

    pub fn protect(at: usize, len: usize, to: To) {
        let access = match to {
            To::Nothing => libc::PROT_NONE,
            To::Read => libc::PROT_READ,
            To::Run => libc::PROT_READ | libc::PROT_EXEC,
        };
        // SAFETY: the test's own pages.
        assert_eq!(unsafe { libc::mprotect(at as *mut _, len, access) }, 0);
    }

    pub fn unmap(at: usize, len: usize) {
        // SAFETY: as above.
        assert_eq!(unsafe { libc::munmap(at as *mut _, len) }, 0);
    }

    /// Whether the page at `at` is in memory.
    pub fn resident(at: usize) -> bool {
        let mut v = 0u8;
        // SAFETY: one page; one byte out.
        assert_eq!(unsafe { libc::mincore(at as *mut _, 4096, &mut v) }, 0);
        v & 1 != 0
    }

    /// Takes the pages out of memory: zero, when next touched.
    pub fn discard(at: usize, len: usize) {
        // SAFETY: the test's own pages.
        assert_eq!(unsafe { libc::madvise(at as *mut _, len, libc::MADV_DONTNEED) }, 0);
    }
}

#[cfg(windows)]
mod host {
    use super::To;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn VirtualAlloc(at: usize, len: usize, how: u32, access: u32) -> usize;
        fn VirtualFree(at: usize, len: usize, how: u32) -> i32;
        fn VirtualProtect(at: usize, len: usize, access: u32, before: *mut u32) -> i32;
        fn GetCurrentProcess() -> usize;
        fn K32QueryWorkingSetEx(process: usize, pages: *mut [usize; 2], size: u32) -> i32;
    }

    const COMMIT: u32 = 0x1000;
    const RESERVE: u32 = 0x2000;
    const DECOMMIT: u32 = 0x4000;
    const RELEASE: u32 = 0x8000;
    const READ_WRITE: u32 = 4;

    pub fn map(len: usize) -> usize {
        // SAFETY: a fresh region.
        let at = unsafe { VirtualAlloc(0, len, RESERVE | COMMIT, READ_WRITE) };
        assert_ne!(at, 0);
        at
    }

    pub fn protect(at: usize, len: usize, to: To) {
        let access = match to {
            To::Nothing => 1,
            To::Read => 2,
            To::Run => 0x20,
        };
        // SAFETY: the test's own pages.
        assert_ne!(unsafe { VirtualProtect(at, len, access, &mut 0) }, 0);
    }

    pub fn unmap(at: usize, _: usize) {
        // SAFETY: a region made above.
        assert_ne!(unsafe { VirtualFree(at, 0, RELEASE) }, 0);
    }

    /// Whether the page at `at` is in memory.
    pub fn resident(at: usize) -> bool {
        let mut page = [at, 0];
        // SAFETY: one page asked about, with room for its answer.
        assert_ne!(unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), &mut page, 16) }, 0);
        page[1] & 1 != 0
    }

    /// Takes the pages out of memory: zero, when next touched.
    pub fn discard(at: usize, len: usize) {
        // SAFETY: the test's own pages.
        unsafe {
            assert_ne!(VirtualFree(at, len, DECOMMIT), 0);
            assert_eq!(VirtualAlloc(at, len, COMMIT, READ_WRITE), at);
        }
    }
}
