use std::io;
use std::ops::Range;

use super::{Access, PAGE, os};

#[derive(Debug)]
pub struct Mapping {
    at: usize,
    len: usize,
    readable: bool,
    writable: bool,
}

impl Mapping {
    /// `len` zeroed bytes, rounded up to whole pages. Unlike Linux's `MAP_NORESERVE` the whole
    /// length counts against the commit limit at once.
    pub fn anonymous(len: usize, access: Access) -> io::Result<Mapping> {
        let len = len
            .checked_next_multiple_of(PAGE)
            .filter(|&len| len > 0)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let at = os::reserve(None, len)?;
        if let Err(error) = os::fill(&(at..at + len), access) {
            // SAFETY: the placeholder just made, which no one has seen.
            let _ = unsafe { os::release(at) };
            return Err(error);
        }
        let (readable, writable) = slices(access);
        Ok(Mapping { at, len, readable, writable })
    }

    /// Gives the pages of `range` (offsets into the mapping; the start page-aligned) `access`.
    /// A range reaching past the mapping is refused (`InvalidInput`) before Windows is asked.
    pub fn protect(&mut self, range: Range<usize>, access: Access) -> io::Result<()> {
        if range.start > range.end || range.end > self.len || !range.start.is_multiple_of(PAGE) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if range.is_empty() {
            return Ok(());
        }
        // SAFETY: the range lies inside this mapping, whose pages only this value owns; `&mut self`
        // means no slice of it is borrowed. Windows changes all of the range or none of it.
        unsafe { os::protect(&(self.at + range.start..self.at + range.end), access.bits()) }?;
        let (readable, writable) = slices(access);
        if range == (0..self.len) {
            (self.readable, self.writable) = (readable, writable);
        } else {
            self.readable &= readable;
            self.writable &= writable;
        }
        Ok(())
    }

    pub fn addr(&self) -> usize {
        self.at
    }

    pub fn as_slice(&self) -> Option<&[u8]> {
        // SAFETY: `len` bytes from `at` are this mapping's, readable (checked), private, and
        // written through Rust only by `as_mut_slice`, which needs `&mut self`.
        self.readable
            .then(|| unsafe { std::slice::from_raw_parts(self.at as *const u8, self.len) })
    }

    pub fn as_mut_slice(&mut self) -> Option<&mut [u8]> {
        // SAFETY: as `as_slice`, writable too (checked), and `&mut self` makes this borrow the
        // only one.
        self.writable
            .then(|| unsafe { std::slice::from_raw_parts_mut(self.at as *mut u8, self.len) })
    }
}

fn slices(access: Access) -> (bool, bool) {
    (matches!(access, Access::Read | Access::ReadWrite), access == Access::ReadWrite)
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the whole of this value's allocation; `&mut self` means nothing borrows it.
        let _ = unsafe { os::release(self.at) };
    }
}
