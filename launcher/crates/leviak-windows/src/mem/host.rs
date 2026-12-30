//! The host's own images: this executable and its DLLs. The table does not hold them, as
//! Windows mapped them.

use std::ops::Range;

use super::{Access, PAGE, Refused, os};

/// Pages of one image with one access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRun {
    pub image: Range<usize>,
    /// From the page asked about to the end of the run.
    pub run: Range<usize>,
    pub access: Access,
}

/// The committed pages of an image at `at`.
fn part(at: usize) -> Option<os::Region> {
    os::region(at).filter(|region| region.image && region.committed)
}

fn access(protect: u32) -> Access {
    match protect & 0xFF {
        os::PAGE_READONLY => Access::Read,
        // One not yet written is copied on its first write, which nothing sees.
        os::PAGE_READWRITE | os::PAGE_WRITECOPY => Access::ReadWrite,
        os::PAGE_EXECUTE_READ => Access::ReadExecute,
        os::PAGE_EXECUTE_READWRITE | os::PAGE_EXECUTE_WRITECOPY => Access::ReadWriteExecute,
        _ => Access::None,
    }
}

/// The run of a host image at `at`; `None` where none is.
pub fn host_run(at: usize) -> Option<HostRun> {
    let here = part(at)?;
    let mut end = here.range.end;
    while let Some(next) = os::region(end).filter(|next| next.allocation == here.allocation) {
        end = next.range.end;
    }
    Some(HostRun {
        image: here.allocation..end,
        run: at - at % PAGE..here.range.end,
        access: access(here.protect),
    })
}

/// The start of the first pages of a host image after `at`.
pub fn next_host_segment(at: usize) -> Option<usize> {
    let mut next = os::region(at)?.range.end;
    loop {
        let region = os::region(next)?;
        if region.image && region.committed {
            return Some(region.range.start);
        }
        next = region.range.end;
    }
}

/// Changes the access of pages of one host image, and answers the first page's before.
pub fn protect_host(at: usize, len: usize, access: Access) -> Result<Access, Refused> {
    let end = at
        .checked_add(len)
        .and_then(|end| end.checked_next_multiple_of(PAGE))
        .filter(|_| len > 0)
        .ok_or(Refused::Asked)?;
    let range = at - at % PAGE..end;
    let first = part(at).ok_or(Refused::NotReserved)?;
    let mut next = first.range.end;
    while next < range.end {
        let region = part(next).filter(|part| part.allocation == first.allocation);
        next = region.ok_or(Refused::NotReserved)?.range.end;
    }
    // SAFETY: the caller's call, as `VirtualProtect` is: the pages are of no Rust object it uses.
    unsafe { os::protect(&range, access.bits()) }.map_err(Refused::kernel)?;
    Ok(self::access(first.protect))
}

/// Where the run of pages alike that holds `at` ends: for a place in use of a stack, the stack's
/// own end.
pub(crate) fn stack_end(at: usize) -> Option<usize> {
    super::os::region(at).filter(|run| run.committed).map(|run| run.range.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_image_answers_for_its_code_and_data() {
        static TABLE: [fn(); 1] = [|| {}];
        let at = host_run as *const () as usize + 1;
        let code = host_run(at).expect("our own code");
        assert_eq!(code.access, Access::ReadExecute);
        assert!(code.run.contains(&at) && code.run.start == at - at % PAGE, "{code:x?}");
        assert!(code.image.start <= code.run.start && code.run.end <= code.image.end);

        let table = host_run(&raw const TABLE as usize).expect("our own constants");
        assert_eq!((table.image, table.access), (code.image.clone(), Access::Read));
        assert_eq!(next_host_segment(code.image.start - 1), Some(code.image.start));
        assert!(next_host_segment(at).is_some_and(|next| next > at));
        assert_eq!(host_run(&raw const at as usize), None, "a stack");
    }

    #[test]
    fn pages_of_a_host_image_change_access_and_back() {
        #[repr(align(4096))]
        struct Pages([u8; 2 * PAGE]);
        static PAGES: Pages = Pages([1; 2 * PAGE]);
        let at = &raw const PAGES as usize;
        assert_eq!(protect_host(at + 8, PAGE, Access::ReadWrite), Ok(Access::Read));
        let run = host_run(at).unwrap();
        assert_eq!((run.access, run.run.start), (Access::ReadWrite, at));
        assert_eq!(protect_host(at, 2 * PAGE, Access::Read), Ok(Access::ReadWrite));
        assert_eq!(host_run(at).unwrap().access, Access::Read);
        assert_eq!(PAGES.0[PAGE], 1);
        let end = host_run(at).unwrap().image.end;
        assert!(protect_host(at, end - at + PAGE, Access::Read).is_err());
        assert_eq!(protect_host(at, 0, Access::Read), Err(Refused::Asked));
    }
}
