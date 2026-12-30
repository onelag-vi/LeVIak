use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use super::os::{self, Section};
use super::{PAGE, SPACE, copy_from, copy_to};

/// All of a section's pages at one place, for our own reads and writes: what Linux does with
/// `pread` and `pwrite` on a memfd. Looking at it takes no memory for a page nothing was shown
/// or written of.
#[derive(Debug)]
pub struct View {
    range: Range<usize>,
    /// A bit for each page seen to have memory. A section's page never loses it again, so Windows,
    /// which is slow to answer, is asked only of the others.
    known: Box<[AtomicU64]>,
}

impl View {
    /// Never at an address of the title's.
    pub fn new(section: &Section, bytes: usize) -> io::Result<View> {
        let at = section.view(bytes, SPACE.end)?;
        let known = (0..bytes.div_ceil(PAGE).div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
        Ok(View { range: at..at + bytes, known })
    }

    pub fn addr(&self) -> usize {
        self.range.start
    }

    /// Whether the page of `at` has memory, and where the run of pages alike ends, `end` at most.
    pub fn run(&self, at: usize, end: usize) -> (bool, usize) {
        let end = end.min(self.range.end);
        if !self.range.contains(&at) {
            return (false, end);
        }
        if at < end && self.bits(at, end).all(|(word, bits)| word.load(Ordering::Relaxed) & bits == bits) {
            return (true, end);
        }
        let Some(region) = os::region(at) else { return (false, end) };
        let to = region.range.end.min(end);
        if region.committed && at < to {
            self.bits(at, to).for_each(|(word, bits)| {
                word.fetch_or(bits, Ordering::Relaxed);
            });
        }
        (region.committed, to)
    }

    /// The words of `known` with the bits of the pages of `at..end`, which is inside and not empty.
    fn bits(&self, at: usize, end: usize) -> impl Iterator<Item = (&AtomicU64, u64)> {
        let first = (at - self.range.start) / PAGE;
        let last = (end - 1 - self.range.start) / PAGE;
        (first / 64..=last / 64).map(move |word| {
            let low = if word == first / 64 { first % 64 } else { 0 };
            let high = if word == last / 64 { last % 64 } else { 63 };
            (&self.known[word], (u64::MAX >> (63 - high)) & (u64::MAX << low))
        })
    }

    /// Fills `out` from `at`; a page without memory reads as zeroes.
    pub fn read(&self, at: usize, out: &mut [u8]) -> io::Result<()> {
        let end = self.inside(at, out.len())?;
        let mut from = at;
        while from < end {
            let (memory, to) = self.run(from, end);
            let part = &mut out[from - at..to - at];
            if !memory {
                part.fill(0);
            } else if copy_from(from, part) != part.len() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            from = to;
        }
        Ok(())
    }

    /// Writes `bytes` at `at`, as a store of the title's to the same page would.
    pub fn write(&self, at: usize, bytes: &[u8]) -> io::Result<()> {
        let end = self.inside(at, bytes.len())?;
        if bytes.is_empty() {
            return Ok(());
        }
        os::commit(&(at & !(PAGE - 1)..end.next_multiple_of(PAGE)))?;
        // SAFETY: inside this view, whose pages the title shares and no Rust reference covers.
        let wrote = unsafe { copy_to(at, bytes) };
        if wrote == bytes.len() { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
    }

    /// Gives every page of the `len` bytes at `at` memory; those without read as zeroes as before.
    pub fn commit(&self, at: usize, len: usize) -> io::Result<()> {
        let end = self.inside(at, len)?;
        os::commit(&(at & !(PAGE - 1)..end.next_multiple_of(PAGE)))
    }

    fn inside(&self, at: usize, len: usize) -> io::Result<usize> {
        at.checked_add(len)
            .filter(|&end| at >= self.range.start && end <= self.range.end)
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: this value's own view; its users hold the value while they read.
        let _ = unsafe { os::unview(self.range.start) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Access;

    #[test]
    fn a_view_sees_what_is_shown_elsewhere_and_takes_no_memory_for_the_rest() {
        let section = Section::new(8 * PAGE).unwrap();
        let view = View::new(&section, 8 * PAGE).unwrap();
        let at = view.addr();
        assert!(at >= SPACE.end);
        assert_eq!(view.run(at, at + 8 * PAGE), (false, at + 8 * PAGE));
        let mut bytes = [1; 2 * PAGE];
        view.read(at, &mut bytes).unwrap();
        assert!(bytes.iter().all(|&b| b == 0));
        assert!(!view.run(at, at + PAGE).0, "a read takes no memory");

        let shown = os::reserve(None, 16 * PAGE).unwrap();
        let page = shown..shown + PAGE;
        os::split(&page).unwrap();
        section.show(3 * PAGE as u64, &page, Access::ReadWrite).unwrap();
        // SAFETY: the page just shown.
        unsafe { (shown as *mut u8).add(5).write_volatile(42) };
        assert_eq!(view.run(at, at + 8 * PAGE), (false, at + 3 * PAGE));
        assert_eq!(view.run(at + 3 * PAGE, at + 8 * PAGE), (true, at + 4 * PAGE));
        view.read(at + 2 * PAGE, &mut bytes).unwrap();
        assert_eq!((bytes[0], bytes[PAGE + 5]), (0, 42));

        view.write(at + 4 * PAGE - 1, &[7, 8]).unwrap();
        // SAFETY: as above.
        assert_eq!(unsafe { ((shown + PAGE - 1) as *const u8).read_volatile() }, 7);
        assert_eq!(view.run(at + 3 * PAGE, at + 8 * PAGE), (true, at + 5 * PAGE));
        assert!(view.write(at + 8 * PAGE - 1, &[0, 0]).is_err(), "past the end");
        assert!(view.read(at - 1, &mut [0]).is_err());
        // SAFETY: only this test knows the memory.
        unsafe {
            os::hide(shown).unwrap();
            os::release(shown).unwrap();
            os::release(shown + PAGE).unwrap();
        }
    }
}
