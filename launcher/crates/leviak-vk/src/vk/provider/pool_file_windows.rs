use std::cell::RefCell;
use std::sync::Arc;

use leviak_linux::mem::View;
use leviak_linux::mem::os::{self, Section};

use super::{PAGE, Ranges, pool_file_error};
use crate::vk::ffi::*;

/// The patched driver's, which Windows does not have.
pub(crate) type RawFd = i32;

#[derive(Debug, Clone)]
pub(crate) struct PagesFrom {
    section: Arc<Section>,
}

impl PagesFrom {
    pub(super) fn driver(_: RawFd) -> Option<Self> {
        None
    }

    pub(crate) fn store(
        self,
        bytes: usize,
        grain: usize,
        offsets: Vec<Option<u64>>,
    ) -> leviak_linux::mem::Pages {
        leviak_linux::mem::Pages {
            kind: leviak_linux::mem::Kind::Ram,
            section: self.section,
            bytes,
            grain,
            offsets,
            window: true,
        }
    }
}

/// A pool's own section: Windows takes memory back from a section only as a whole. A pool starts
/// at the address its view is mapped at, which is thus also where the window shows it.
#[derive(Debug)]
pub(in crate::vk) struct File {
    view: View,
    section: Arc<Section>,
    #[cfg(test)]
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Files;

impl Files {
    pub(super) fn make(&mut self, bytes: u64) -> Result<(Arc<File>, u64), VkResult> {
        let Ok(bytes) = usize::try_from(bytes) else {
            return Err(VK_ERROR_OUT_OF_HOST_MEMORY);
        };
        let refused = |_| pool_file_error("a section", VK_ERROR_OUT_OF_HOST_MEMORY);
        let section = Section::new(bytes).map_err(refused)?;
        let view = View::new(&section, bytes).map_err(refused)?;
        let start = view.addr() as u64;
        let file = File {
            view,
            section: Arc::new(section),
            #[cfg(test)]
            bytes,
        };
        Ok((Arc::new(file), start))
    }
}

impl File {
    pub(super) fn pages(&self) -> PagesFrom {
        PagesFrom { section: self.section.clone() }
    }

    pub(super) fn map_offset(&self, _start: u64, offset: u64) -> u64 {
        offset
    }

    pub(super) fn read(&self, out: &mut [u8], at: u64) -> std::io::Result<usize> {
        self.view.read(at as usize, out).map(|()| out.len())
    }

    pub(super) fn write(&self, bytes: &[u8], at: u64) -> std::io::Result<usize> {
        self.view.write(at as usize, bytes).map(|()| bytes.len())
    }

    /// As on Linux, but a page is a hole only until it is first shown or written.
    pub(super) fn run(&self, start: u64, offset: u64, end: u64) -> (bool, u64) {
        let (memory, to) = self.view.run((start + offset) as usize, (start + end) as usize);
        (!memory, to as u64 - start)
    }

    /// Nothing to do: the pages leave with the last that holds the section.
    /// Where the card can import `len` bytes of the pool from `start`: the view stays as long as the file.
    pub(in crate::vk) fn map_for_card(&self, start: u64, len: usize) -> Result<usize, VkResult> {
        self.view.commit(start as usize, len).map_err(|_| VK_ERROR_MEMORY_MAP_FAILED)?;
        Ok(start as usize)
    }

    pub(in crate::vk) fn unmap_for_card(&self, _at: usize, _len: usize) {}

    pub(in crate::vk) fn discard(&self, _start: u64, _bytes: u64) -> Result<(), VkResult> {
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> u64 {
        let (mut at, end, mut held) = (self.view.addr(), self.view.addr() + self.bytes, 0);
        while at < end {
            let (memory, to) = self.view.run(at, end);
            held += if memory { to - at } else { 0 };
            at = to;
        }
        held as u64
    }
}

/// Which pages of the pools' views have memory. A page keeps it as long as its pool lives.
#[derive(Default)]
pub(super) struct PoolWindow {
    known: RefCell<Ranges<()>>,
}

impl PoolWindow {
    pub(super) fn reserve() -> Option<Self> {
        Some(Self::default())
    }

    pub(super) fn extend(&mut self, _file: &File, start: u64, bytes: u64) {
        self.forget(start, bytes);
    }

    pub(super) fn forget(&self, start: u64, bytes: u64) {
        self.known.borrow_mut().remove(start, start + bytes);
    }

    pub(super) fn run(&self, start: u64, most: usize) -> usize {
        let mut known = self.known.borrow_mut();
        let end = match known.at(start) {
            Some((_, end, ())) => end,
            None => match os::region(start as usize) {
                Some(region) if region.committed => {
                    let end = region.range.end as u64;
                    known.insert_coalesced(region.range.start as u64, end, ());
                    end
                }
                _ => return 0,
            },
        };
        most.min(((end - start) / PAGE) as usize)
    }

    pub(super) fn pointer(&self, start: u64) -> *const u8 {
        start as *const u8
    }

    #[cfg(test)]
    pub(super) fn known(&self) -> u32 {
        self.known.borrow().0.iter().map(|(from, (to, ()))| ((to - from) / PAGE) as u32).sum()
    }
}
