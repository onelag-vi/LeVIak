use std::cell::Cell;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

pub(crate) use std::os::fd::RawFd;

use super::{PAGE, pool_file_error};
use crate::vk::ffi::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PagesFrom {
    pub fd: RawFd,
    /// The pages are buffers of the card driver's: one maps only from its first byte.
    pub card: bool,
}

impl PagesFrom {
    pub(super) fn driver(fd: RawFd) -> Option<Self> {
        Some(Self { fd, card: true })
    }

    pub(crate) fn store(
        self,
        bytes: usize,
        grain: usize,
        offsets: Vec<Option<u64>>,
    ) -> leviak_linux::mem::Pages {
        leviak_linux::mem::Pages {
            kind: if self.card { leviak_linux::mem::Kind::Card } else { leviak_linux::mem::Kind::Ram },
            fd: self.fd,
            ours: false,
            bytes,
            grain,
            offsets,
            whole: self.card,
            window: true,
        }
    }
}

/// The one file all pools are in.
#[derive(Debug)]
pub(in crate::vk) struct File {
    pub(super) fd: OwnedFd,
}

#[derive(Default)]
pub(super) struct Files {
    /// The file stays open while any of this arena's pools can be mapped.
    backing: Option<Arc<File>>,
    end: u64,
}

impl Files {
    /// `bytes` more of the file, and where they start in it.
    pub(super) fn make(&mut self, bytes: u64) -> Result<(Arc<File>, u64), VkResult> {
        let Some(end) = self
            .end
            .checked_add(bytes)
            .and_then(|end| libc::off_t::try_from(end).ok())
        else {
            return Err(VK_ERROR_OUT_OF_HOST_MEMORY);
        };
        if self.backing.is_none() {
            let fd = unsafe { libc::memfd_create(c"leviak-pools".as_ptr(), libc::MFD_CLOEXEC) };
            if fd < 0 {
                return Err(pool_file_error("memfd_create", VK_ERROR_OUT_OF_HOST_MEMORY));
            }
            self.backing = Some(Arc::new(File { fd: unsafe { OwnedFd::from_raw_fd(fd) } }));
        }
        let file = self.backing.as_ref().unwrap();
        if unsafe { libc::ftruncate(file.fd.as_raw_fd(), end) } != 0 {
            return Err(pool_file_error("ftruncate", VK_ERROR_OUT_OF_HOST_MEMORY));
        }
        let start = self.end;
        self.end = end as u64;
        Ok((file.clone(), start))
    }
}

impl File {
    pub(super) fn pages(&self) -> PagesFrom {
        PagesFrom { fd: self.fd.as_raw_fd(), card: false }
    }

    /// What a mapping is told of the byte `offset` into the pool at `start`.
    pub(super) fn map_offset(&self, start: u64, offset: u64) -> u64 {
        start + offset
    }

    pub(super) fn read(&self, out: &mut [u8], at: u64) -> std::io::Result<usize> {
        let at = libc::off_t::try_from(at)
            .ok()
            .ok_or_else(|| std::io::Error::from_raw_os_error(libc::EOVERFLOW))?;
        let got =
            unsafe { libc::pread(self.fd.as_raw_fd(), out.as_mut_ptr().cast(), out.len(), at) };
        if got < 0 { Err(std::io::Error::last_os_error()) } else { Ok(got as usize) }
    }

    pub(super) fn write(&self, bytes: &[u8], at: u64) -> std::io::Result<usize> {
        let at = libc::off_t::try_from(at)
            .ok()
            .ok_or_else(|| std::io::Error::from_raw_os_error(libc::EOVERFLOW))?;
        let put = unsafe { libc::pwrite(self.fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), at) };
        if put < 0 { Err(std::io::Error::last_os_error()) } else { Ok(put as usize) }
    }

    /// Whether the pool at `start` has a hole `offset` into it, and where that ends: `end` at most.
    pub(super) fn run(&self, start: u64, offset: u64, end: u64) -> (bool, u64) {
        let Ok(file_start) = libc::off_t::try_from(start + offset) else {
            return (false, end);
        };
        // SAFETY: `fd` is an open memfd; every other reader/writer on
        // this fd uses positional `pread`/`pwrite` or `mmap`, so moving the fd's file offset with
        // `lseek(SEEK_DATA/SEEK_HOLE)` while holding the `Shown` lock cannot race with them.
        let found = unsafe { libc::lseek(self.fd.as_raw_fd(), file_start, libc::SEEK_DATA) };
        if found < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENXIO) {
                return (true, end);
            }
            return (false, end);
        }
        let found = found as u64;
        if found >= start + end {
            return (true, end);
        }
        let data_at = (found.saturating_sub(start) & !(PAGE - 1)).clamp(offset, end);
        if data_at > offset {
            return (true, data_at);
        }
        // SAFETY: same as above (`fd` is valid and all other accesses are positional/`mmap`).
        let hole = unsafe { libc::lseek(self.fd.as_raw_fd(), file_start, libc::SEEK_HOLE) };
        if hole < 0 {
            return (false, end);
        }
        let hole = hole as u64;
        if hole >= start + end {
            return (false, end);
        }
        let min_end = offset.saturating_add(PAGE).min(end);
        let hole_at = (hole.saturating_sub(start) & !(PAGE - 1)).clamp(min_end, end);
        (false, hole_at)
    }

    /// Drops a pool's pages only; neighbours in the same file keep their bytes.
    pub(in crate::vk) fn discard(&self, start: u64, bytes: u64) -> Result<(), VkResult> {
        let discard = unsafe {
            libc::fallocate(
                self.fd.as_raw_fd(),
                libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE,
                start as libc::off_t,
                bytes as libc::off_t,
            )
        };
        if discard != 0 {
            return Err(pool_file_error("fallocate(PUNCH_HOLE)", VK_ERROR_MEMORY_MAP_FAILED));
        }
        Ok(())
    }

    /// Where the card can import `len` bytes of the file from `start`, until [`Self::unmap_for_card`].
    pub(in crate::vk) fn map_for_card(&self, start: u64, len: usize) -> Result<usize, VkResult> {
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.fd.as_raw_fd(),
                start as libc::off_t,
            )
        };
        if at == libc::MAP_FAILED { Err(VK_ERROR_MEMORY_MAP_FAILED) } else { Ok(at as usize) }
    }

    pub(in crate::vk) fn unmap_for_card(&self, at: usize, len: usize) {
        unsafe { libc::munmap(at as *mut std::ffi::c_void, len) };
    }

    /// Bytes of memory the file takes.
    #[cfg(test)]
    pub(super) fn held(&self) -> u64 {
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::fstat(self.fd.as_raw_fd(), &mut stat) }, 0);
        stat.st_blocks as u64 * 512
    }
}

// Pool offsets only grow, even after free. Beyond this prefix reads fall back to pread.
pub(super) const POOL_WINDOW: usize = 1 << 40;

pub(super) struct PoolWindow {
    base: usize,
    reserved: usize,
    mapped: u64,
    backed: Vec<Cell<u64>>,
}

impl PoolWindow {
    pub(super) fn reserve() -> Option<Self> {
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                POOL_WINDOW,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return None;
        }
        if (base as usize) < leviak_linux::mem::SPACE.end {
            unsafe { libc::munmap(base, POOL_WINDOW) };
            return None;
        }
        Some(Self {
            base: base as usize,
            reserved: POOL_WINDOW,
            mapped: 0,
            backed: Vec::new(),
        })
    }

    pub(super) fn extend(&mut self, file: &File, start: u64, bytes: u64) {
        let end = start + bytes;
        if start != self.mapped || end > POOL_WINDOW as u64 {
            return;
        }
        let target = (self.base + start as usize) as *mut _;
        // SAFETY: make has grown the file through end. Only replace the next page-aligned
        // part of our reservation, never a range already published to readers.
        let result = unsafe {
            libc::mmap(
                target,
                bytes as usize,
                libc::PROT_READ,
                libc::MAP_SHARED | libc::MAP_FIXED,
                file.fd.as_raw_fd(),
                start as libc::off_t,
            )
        };
        if result == target {
            self.mapped = end;
            self.backed.resize_with((end / PAGE).div_ceil(64) as usize, Default::default);
            return;
        }
        pool_file_error("mmap", VK_ERROR_MEMORY_MAP_FAILED);
        // MAP_FIXED may have removed the reservation before failing. Never replace
        // a mapping another thread acquired in that gap.
        let restored = unsafe {
            libc::mmap(
                target,
                bytes as usize,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE
                    | libc::MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if restored != target {
            // The kernel may have kept the old reservation. Release only the known tail
            // and keep Drop away from the uncertain range.
            if end < POOL_WINDOW as u64 {
                unsafe { libc::munmap((self.base + end as usize) as *mut _, POOL_WINDOW - end as usize) };
            }
            self.reserved = start as usize;
        }
    }

    pub(super) fn forget(&self, start: u64, bytes: u64) {
        let mut page = start / PAGE;
        let end = (start + bytes).min(self.mapped) / PAGE;
        while page < end {
            let bits = &self.backed[(page / 64) as usize];
            let count = (64 - page % 64).min(end - page);
            let mask = (u64::MAX >> (64 - count)) << (page % 64);
            bits.set(bits.get() & !mask);
            page += count;
        }
    }

    // Only free can punch holes. Cache positive probes until then.
    fn backed(&self, start: u64) -> bool {
        let page = start / PAGE;
        let bits = &self.backed[(page / 64) as usize];
        let bit = 1 << (page % 64);
        if bits.get() & bit == 0 {
            let at = (self.base + start as usize) as *mut _;
            let mut resident = 0;
            // SAFETY: this is one aligned page in the mapped prefix, so mincore writes one byte.
            if unsafe { libc::mincore(at, PAGE as usize, &mut resident) } != 0 || resident & 1 == 0 {
                return false;
            }
            bits.set(bits.get() | bit);
        }
        true
    }

    /// How many pages from the page `start` on can be read in place, `most` at most.
    pub(super) fn run(&self, start: u64, most: usize) -> usize {
        if start >= self.mapped || !self.backed(start) {
            return 0;
        }
        let win_avail = ((self.mapped - start) / PAGE) as usize;
        let cap = most.min(win_avail).max(1);
        let mut pages = 1usize;
        while pages < cap {
            let page_idx = (start / PAGE) + pages as u64;
            let word_idx = (page_idx / 64) as usize;
            let bit_idx = (page_idx % 64) as u32;
            let bits = self.backed[word_idx].get();
            if bit_idx == 0 && bits == u64::MAX {
                pages = (pages + 64).min(cap);
                continue;
            }
            let shifted = bits >> bit_idx;
            if shifted == 0 {
                break;
            }
            let ones = shifted.trailing_ones() as usize;
            pages = (pages + ones).min(cap);
            if bit_idx as usize + ones < 64 {
                break;
            }
        }
        pages
    }

    pub(super) fn pointer(&self, start: u64) -> *const u8 {
        (self.base + start as usize) as *const u8
    }

    /// The pages known to be readable in place.
    #[cfg(test)]
    pub(super) fn known(&self) -> u32 {
        self.backed.iter().map(|bits| bits.get().count_ones()).sum()
    }
}

// Shown can outlive Ram through ArenaMemory's second Arc. Keep the mapping until its last reader.
impl Drop for PoolWindow {
    fn drop(&mut self) {
        if self.reserved != 0 {
            unsafe { libc::munmap(self.base as *mut _, self.reserved) };
        }
    }
}
