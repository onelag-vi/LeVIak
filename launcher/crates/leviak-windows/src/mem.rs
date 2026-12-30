use std::fmt;
use std::io;
use std::ops::Range;
use std::ptr::NonNull;

pub mod dirty;
mod host;
mod mapping;
pub mod os;
mod read;
mod router;
mod space;
mod table;
mod view;

pub(crate) use host::stack_end;
pub use host::{HostRun, host_run, next_host_segment, protect_host};
pub use mapping::Mapping;
pub use view::View;
#[doc(hidden)]
pub use router::write_faults;
pub use os::PAGE;
pub(crate) use read::title;
pub use read::{Unmapped, copy_from, copy_to, read, read_slots32, read_words, readable, shown, shown_any, shown_runs};
pub(crate) use table::{adopt, holdable, obstructed};
pub use table::{
    Anonymous, Around, Claim, Info, Kind, Owner, Pages, Pin, Place, Refused, Released, Reservation, Row,
    SPACE, Source, State, Store, Table, around, claim, close, commit, decommit, hold, holds, map,
    map_unpublished, next_reservation, page_back, page_gone, pin, protect, publish, query, ram,
    release, reservation, reserve, rows, showing, shown_bytes, store, transact, unmap, window, with_table_held,
};

/// The bytes of memory the system can still give.
pub fn available() -> usize {
    crate::usage::memory().map_or(0, |memory| memory.available as usize)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    None,
    Read,
    ReadWrite,
    ReadExecute,
    ReadWriteExecute,
}

impl Access {
    /// The `PAGE_` value of this access.
    pub fn bits(self) -> u32 {
        match self {
            Access::None => os::PAGE_NOACCESS,
            Access::Read => os::PAGE_READONLY,
            Access::ReadWrite => os::PAGE_READWRITE,
            Access::ReadExecute => os::PAGE_EXECUTE_READ,
            Access::ReadWriteExecute => os::PAGE_EXECUTE_READWRITE,
        }
    }

    /// One bit for each of reading, writing and running; `PAGE_` values are not such sets.
    fn rights(self) -> u8 {
        match self {
            Access::None => 0,
            Access::Read => 1,
            Access::ReadWrite => 3,
            Access::ReadExecute => 5,
            Access::ReadWriteExecute => 7,
        }
    }
}

pub fn page_size() -> usize {
    PAGE
}

/// The protections over `pages`, run by run; refused if a page there is not committed.
fn protections(pages: &Range<usize>) -> io::Result<Vec<(Range<usize>, u32)>> {
    let mut out = Vec::new();
    let mut at = pages.start;
    while at < pages.end {
        let region = os::region(at).filter(|r| r.committed).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("{at:#x} is not mapped"))
        })?;
        let end = region.range.end.min(pages.end);
        out.push((at..end, region.protect));
        at = end;
    }
    Ok(out)
}

/// What the kernel itself lets the page at `at` do; `None` where nothing is committed.
pub fn kernel_access(at: usize) -> Option<Access> {
    const KINDS: u32 = 0xff;
    let region = os::region(at).filter(|region| region.committed)?;
    Some(match region.protect & KINDS {
        os::PAGE_READONLY => Access::Read,
        os::PAGE_READWRITE | 0x08 => Access::ReadWrite, // or PAGE_WRITECOPY
        os::PAGE_EXECUTE | os::PAGE_EXECUTE_READ => Access::ReadExecute,
        os::PAGE_EXECUTE_READWRITE | os::PAGE_EXECUTE_WRITECOPY => Access::ReadWriteExecute,
        _ => Access::None,
    })
}

/// The protection that adds reading and writing to `protect` and keeps its running.
fn opened(protect: u32) -> u32 {
    let runs = os::PAGE_EXECUTE
        | os::PAGE_EXECUTE_READ
        | os::PAGE_EXECUTE_READWRITE
        | os::PAGE_EXECUTE_WRITECOPY;
    if protect & runs == 0 { os::PAGE_READWRITE } else { os::PAGE_EXECUTE_READWRITE }
}

pub type Left = Vec<(Range<usize>, u32)>;

pub fn reprotect(parts: &[(Range<usize>, u32)]) -> Result<(), (io::Error, Left)> {
    let mut first = None;
    let mut refused = Vec::new();
    for (range, protect) in parts {
        // SAFETY: the parts are what `protections` listed, given back what they had.
        if let Err(error) = unsafe { os::protect(range, *protect) } {
            first.get_or_insert(error);
            refused.push((range.clone(), *protect));
        }
    }
    first.map_or(Ok(()), |error| Err((error, refused)))
}

#[derive(Debug)]
pub struct PatchError {
    pub source: io::Error,
    pub written: bool,
    pub left: Left,
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.source)?;
        if self.written {
            f.write_str(", after the bytes went in")?;
        }
        for (range, _) in &self.left {
            write!(f, "; {:#x}..{:#x} left writable", range.start, range.end)?;
        }
        Ok(())
    }
}

impl std::error::Error for PatchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// # Safety
/// No other reference to those bytes may be in use while `f` runs, other than the code that
/// executes from them; what `f` writes is what the program will find there.
pub unsafe fn patch<R>(at: usize, len: usize, f: impl FnOnce(&mut [u8]) -> R) -> io::Result<R> {
    // SAFETY: as this function's contract.
    unsafe { patch_reporting(at, len, f) }.map_err(|error| error.source)
}

/// # Safety
/// As [`patch`].
pub unsafe fn patch_reporting<R>(
    at: usize,
    len: usize,
    f: impl FnOnce(&mut [u8]) -> R,
) -> Result<R, PatchError> {
    let refused = |source| PatchError { source, written: false, left: Vec::new() };
    if len == 0 {
        return Ok(f(&mut []));
    }
    let end = at
        .checked_add(len)
        .and_then(|end| end.checked_next_multiple_of(PAGE))
        .ok_or_else(|| refused(io::Error::from(io::ErrorKind::InvalidInput)))?;
    let before = protections(&(at & !(PAGE - 1)..end)).map_err(refused)?;
    for (i, (range, protect)) in before.iter().enumerate() {
        // SAFETY: the caller has no reference there, and this only adds rights.
        if let Err(source) = unsafe { os::protect(range, opened(*protect)) } {
            let left = reprotect(&before[..i]).err().map(|(_, left)| left).unwrap_or_default();
            return Err(PatchError { source, written: false, left });
        }
    }
    // SAFETY: the range is mapped and now readable and writable; the caller owns its bytes.
    let out = f(unsafe { std::slice::from_raw_parts_mut(at as *mut u8, len) });
    os::flush_code(&(at..at + len));
    reprotect(&before).map_err(|(source, left)| PatchError { source, written: true, left })?;
    Ok(out)
}

pub fn code(bytes: &[u8]) -> io::Result<NonNull<u8>> {
    code_with_data(bytes, 0).map(|(code, _)| code)
}

pub fn code_with_data(bytes: &[u8], data: usize) -> io::Result<(NonNull<u8>, NonNull<u8>)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    if bytes.is_empty() {
        return Err(invalid());
    }
    let code_len = bytes.len().checked_next_multiple_of(PAGE).ok_or_else(invalid)?;
    let total = data
        .checked_next_multiple_of(PAGE)
        .and_then(|data| code_len.checked_add(data))
        .ok_or_else(invalid)?;
    let mut mapping = Mapping::anonymous(total, Access::ReadWrite)?;
    mapping.as_mut_slice().ok_or_else(invalid)?[..bytes.len()].copy_from_slice(bytes);
    mapping.protect(0..code_len, Access::ReadExecute)?;
    // The code lives for the process: never unmapped.
    let code = std::mem::ManuallyDrop::new(mapping).addr();
    os::flush_code(&(code..code + code_len));
    Ok((
        NonNull::new(code as *mut u8).ok_or_else(invalid)?,
        NonNull::new((code + code_len) as *mut u8).ok_or_else(invalid)?,
    ))
}

const REACH: usize = 1 << 31;

const NEAR_ALIGN: usize = 64 << 10;

pub fn near(range: Range<usize>, len: usize) -> io::Result<NonNull<u8>> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let len = len
        .checked_next_multiple_of(PAGE)
        .filter(|&len| len > 0 && range.start <= range.end)
        .ok_or_else(invalid)?;
    let lowest = range.end.saturating_sub(REACH).max(NEAR_ALIGN);
    let highest = range.start.checked_add(REACH).ok_or_else(invalid)?;
    let refused = |refused: Refused| io::Error::from_raw_os_error(refused.errno());
    let base = reserve(
        Place::Within { lowest, highest },
        len,
        NEAR_ALIGN,
        Owner::Ours,
    )
    .map_err(refused)?;
    if let Err(error) = commit(base, len, Access::ReadWrite) {
        let _ = release(base);
        return Err(refused(error));
    }
    NonNull::new(base as *mut u8).ok_or_else(invalid)
}

/// Closes `len` bytes of a [`near`] mapping from `at` (whole pages) as code: read and execute from
/// here on, and written again only through [`patch`].
pub fn seal(at: NonNull<u8>, len: usize) -> io::Result<()> {
    let start = at.as_ptr() as usize;
    protect(start, len, Access::ReadExecute)
        .map(|_| os::flush_code(&(start..start + len)))
        .map_err(|refused| io::Error::from_raw_os_error(refused.errno()))
}

/// Gives a [`near`] mapping back, for one whose code was never built or that nothing jumps to any
/// more. Nothing may refer to it.
pub fn unmap_near(at: NonNull<u8>) {
    let _ = release(at.as_ptr() as usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_span_across_two_protections_is_written_and_both_come_back() {
        let mut mapping = Mapping::anonymous(2 * PAGE, Access::Read).unwrap();
        mapping.protect(PAGE..2 * PAGE, Access::ReadExecute).unwrap();
        let at = mapping.addr();
        // SAFETY: the mapping is ours and nothing else reads it.
        unsafe { patch(at + PAGE - 2, 4, |b| b.copy_from_slice(&[1, 2, 3, 4])) }.unwrap();
        // SAFETY: both pages are readable.
        let back = unsafe { ((at + PAGE - 2) as *const [u8; 4]).read_unaligned() };
        assert_eq!(back, [1, 2, 3, 4]);
        assert_eq!(
            protections(&(at..at + 2 * PAGE)).unwrap(),
            vec![
                (at..at + PAGE, os::PAGE_READONLY),
                (at + PAGE..at + 2 * PAGE, os::PAGE_EXECUTE_READ)
            ]
        );
    }

    #[test]
    fn a_patch_across_two_allocations_is_one_patch() {
        let base = os::reserve(None, 2 * PAGE).unwrap();
        let parts = [base..base + PAGE, base + PAGE..base + 2 * PAGE];
        os::split(&parts[0]).unwrap();
        for part in &parts {
            os::fill(part, Access::Read).unwrap();
        }
        // SAFETY: the pages are ours and nothing else reads them.
        unsafe { patch(base + PAGE - 1, 2, |b| b.fill(9)) }.unwrap();
        // SAFETY: both pages are readable, then given back with nothing referring to them.
        unsafe {
            assert_eq!(((base + PAGE - 1) as *const [u8; 2]).read_unaligned(), [9, 9]);
            for part in &parts {
                os::release(part.start).unwrap();
            }
        }
    }

    #[test]
    fn an_unmapped_address_is_refused_and_nothing_is_called() {
        let mut called = false;
        // SAFETY: the first pages are never mapped; `patch` must refuse before touching them.
        assert!(unsafe { patch(PAGE, 8, |_| called = true) }.is_err());
        assert!(!called);
    }

    #[test]
    fn code_runs_is_not_writable_and_can_be_patched() {
        // mov eax, 7; ret
        let (code, data) = code_with_data(&[0xb8, 7, 0, 0, 0, 0xc3], 10).unwrap();
        let at = code.as_ptr() as usize;
        assert_eq!(data.as_ptr() as usize, at + PAGE);
        // SAFETY: the function above, its bytes complete.
        let call = || unsafe { std::mem::transmute::<*mut u8, extern "C" fn() -> u32>(code.as_ptr())() };
        assert_eq!(call(), 7);
        // SAFETY: no one runs the code during the patch.
        unsafe { patch(at + 1, 1, |b| b[0] = 8) }.unwrap();
        assert_eq!(call(), 8);
        assert_eq!(
            protections(&(at..at + 2 * PAGE)).unwrap(),
            vec![
                (at..at + PAGE, os::PAGE_EXECUTE_READ),
                (at + PAGE..at + 2 * PAGE, os::PAGE_READWRITE)
            ]
        );
        assert!(super::code(&[]).is_err());
    }

    #[test]
    fn near_is_within_reach_of_the_whole_range_writable_first_and_sealed_never_both() {
        let page = page_size();
        let image = Mapping::anonymous(16 * PAGE, Access::Read).unwrap();
        let range = image.addr()..image.addr() + 16 * page;
        let got = near(range.clone(), 2 * page + 1).unwrap();
        let at = got.as_ptr() as usize;
        let end = at + 3 * page;
        assert_eq!(at % NEAR_ALIGN, 0);
        assert!(i32::try_from(at as i64 - range.end as i64).is_ok());
        assert!(i32::try_from(end as i64 - 1 - range.start as i64).is_ok());
        assert!(
            end <= range.start || at >= range.end,
            "not over the range itself"
        );
        assert_eq!(
            protections(&(at..end)).unwrap(),
            vec![(at..end, os::PAGE_READWRITE)]
        );
        let row = query(at).expect("a row of the table");
        assert_eq!(row.reservation.range, at..end);
        assert_eq!(row.reservation.owner, Owner::Ours);
        // SAFETY: the mapping is ours, zeroed and writable.
        unsafe {
            assert_eq!(
                std::slice::from_raw_parts(at as *const u8, 3 * page),
                vec![0; 3 * page]
            );
            got.as_ptr().write(0xc3);
        }
        seal(got, 2 * page).unwrap();
        assert_eq!(
            protections(&(at..end)).unwrap(),
            vec![
                (at..at + 2 * page, os::PAGE_EXECUTE_READ),
                (at + 2 * page..end, os::PAGE_READWRITE)
            ]
        );
        // SAFETY: sealed code of ours, a lone `ret`.
        unsafe { std::mem::transmute::<*mut u8, extern "C" fn()>(got.as_ptr())() };
        let other = near(range.clone(), 1).unwrap();
        assert_ne!(other, got);
        unmap_near(other);
        assert!(query(other.as_ptr() as usize).is_none(), "given back");
        assert_eq!(
            near(range, 0).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn near_refuses_a_range_nothing_reaches() {
        let error = near((1 << 32)..(6 << 32), 1).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(Refused::NoRoom.errno()));
    }
}
