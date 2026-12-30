use std::fmt;

use super::table::bits;
use crate::fault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unmapped {
    pub at: usize,
}

impl fmt::Display for Unmapped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x} is not readable", self.at)
    }
}

impl std::error::Error for Unmapped {}

pub fn read(at: usize, out: &mut [u8]) -> Result<(), Unmapped> {
    read_slots32(at, &[], out)
}

#[inline]
pub fn read_slots32(at: usize, offsets: &[u32], out: &mut [u8]) -> Result<(), Unmapped> {
    if out.is_empty() {
        return Ok(());
    }
    let end = at.checked_add(out.len()).ok_or(Unmapped { at })?;
    if let Some(first) = bits::first_unreadable(at..end) {
        return Err(Unmapped { at: first });
    }
    if fault::read_slots32(at, offsets, out) {
        Ok(())
    } else {
        Err(Unmapped { at })
    }
}

pub fn read_words(at: usize, out: &mut [u64]) -> Result<(), Unmapped> {
    let len = std::mem::size_of_val(out);
    // SAFETY: `out`'s initialised `u64`s viewed as their `len` bytes, borrowed exclusively for the
    // read; every byte pattern is a valid `u64`, so whatever the read leaves stays valid.
    let bytes = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), len) };
    read(at, bytes)
}

pub(crate) fn title(at: usize, len: usize) -> bool {
    bits::all(bits::Bit::Title, at, len)
}

pub fn readable(at: usize, len: usize) -> bool {
    bits::readable(at, len)
}

pub fn shown(at: usize, len: usize) -> bool {
    bits::shown(at, len)
}

pub fn shown_runs() -> Vec<std::ops::Range<usize>> {
    bits::runs(bits::Bit::Shown)
}

pub fn shown_any(at: usize, len: usize) -> bool {
    at.checked_add(len)
        .is_some_and(|end| bits::any(bits::Bit::Shown, at..end))
}

/// The bytes of `len` from `at`, page by page while `piece` can do them; how many it did.
fn by_pages(at: usize, len: usize, mut piece: impl FnMut(usize, std::ops::Range<usize>) -> bool) -> usize {
    let mut done = 0;
    while done < len {
        let Some(here) = at.checked_add(done) else {
            break;
        };
        let next = len.min(done + super::PAGE - here % super::PAGE);
        if !piece(here, done..next) {
            break;
        }
        done = next;
    }
    done
}

/// Copies our own memory at `at` into `into`, up to the first page that cannot be read. Says how
/// many bytes it copied.
pub fn copy_from(at: usize, into: &mut [u8]) -> usize {
    by_pages(at, into.len(), |at, part| crate::fault::read(at, &mut into[part]))
}

/// Copies `bytes` into our own memory at `at`, up to the first page that cannot be written. Says
/// how many bytes it copied.
///
/// # Safety
/// The memory there is the caller's to write.
pub unsafe fn copy_to(at: usize, bytes: &[u8]) -> usize {
    // SAFETY: the caller's contract.
    by_pages(at, bytes.len(), |at, part| unsafe { crate::fault::write(at, &bytes[part]) })
}
