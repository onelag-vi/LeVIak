//! The calls into Windows under the memory layer, over address ranges and nothing else.
//!
//! Linux maps over part of a mapping and unmaps part of one. Windows does neither to an ordinary
//! reservation, so ranges are held as placeholders: those split and join at any page, and memory
//! or a section's pages take the place of exactly one.

use std::ffi::c_void;
use std::io;
use std::ops::Range;
use std::ptr;

use super::Access;

pub const PAGE: usize = 4096;
/// What Windows aligns a new reservation to; a split placeholder may start at any page.
pub const GRANULARITY: usize = 64 << 10;

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_REPLACE_PLACEHOLDER: u32 = 0x4000;
const MEM_RESERVE_PLACEHOLDER: u32 = 0x4_0000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_FREE: u32 = 0x1_0000;
const MEM_IMAGE: u32 = 0x100_0000;
const MEM_COALESCE_PLACEHOLDERS: u32 = 1;
const MEM_PRESERVE_PLACEHOLDER: u32 = 2;

pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const SEC_RESERVE: u32 = 0x400_0000;

const ADDRESS_REQUIREMENTS: u64 = 1;

#[repr(C)]
struct Basic {
    base: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition: u16,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[repr(C)]
struct Requirements {
    lowest: usize,
    highest: usize,
    alignment: usize,
}

#[repr(C)]
struct Parameter {
    kind: u64,
    value: *const c_void,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn VirtualQuery(at: *const c_void, out: *mut Basic, len: usize) -> usize;
    fn VirtualProtect(at: *mut c_void, len: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualFree(at: *mut c_void, len: usize, kind: u32) -> i32;
    fn FlushInstructionCache(process: *mut c_void, at: *const c_void, len: usize) -> i32;
    fn CreateFileMappingW(
        file: *mut c_void,
        security: *const c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "kernelbase", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc2(
        process: *mut c_void,
        at: *mut c_void,
        len: usize,
        kind: u32,
        protect: u32,
        parameters: *mut Parameter,
        count: u32,
    ) -> *mut c_void;
    fn MapViewOfFile3(
        section: *mut c_void,
        process: *mut c_void,
        at: *mut c_void,
        offset: u64,
        len: usize,
        kind: u32,
        protect: u32,
        parameters: *mut Parameter,
        count: u32,
    ) -> *mut c_void;
    fn UnmapViewOfFile2(process: *mut c_void, at: *mut c_void, flags: u32) -> i32;
}

fn done(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn placed(got: *mut c_void) -> io::Result<usize> {
    if got.is_null() { Err(io::Error::last_os_error()) } else { Ok(got as usize) }
}

/// One run of pages alike, as Windows lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub range: Range<usize>,
    pub free: bool,
    pub committed: bool,
    /// A `PAGE_` value; 0 unless committed.
    pub protect: u32,
    /// Where what was placed there as one starts; 0 if free.
    pub allocation: usize,
    /// Of an executable or a DLL.
    pub image: bool,
}

/// The run of pages from the page of `at` on; `None` past the process's addresses.
pub fn region(at: usize) -> Option<Region> {
    let mut basic = Basic {
        base: 0,
        allocation_base: 0,
        allocation_protect: 0,
        partition: 0,
        size: 0,
        state: 0,
        protect: 0,
        kind: 0,
    };
    // SAFETY: `basic` is a valid out-pointer of the size given; any address may be asked about.
    let got = unsafe { VirtualQuery(at as *const c_void, &mut basic, size_of::<Basic>()) };
    (got != 0).then(|| Region {
        range: basic.base..basic.base + basic.size,
        free: basic.state == MEM_FREE,
        committed: basic.state == MEM_COMMIT,
        protect: basic.protect,
        allocation: basic.allocation_base,
        image: basic.state != MEM_FREE && basic.kind == MEM_IMAGE,
    })
}

/// # Safety
/// No Rust reference may be in use that the new protection forbids.
pub unsafe fn protect(range: &Range<usize>, protect: u32) -> io::Result<()> {
    let mut old = 0;
    // SAFETY: as this function's contract; `old` is a valid out-pointer.
    done(unsafe { VirtualProtect(range.start as *mut c_void, range.len(), protect, &mut old) })
}

/// Makes every processor see code just written to `range`.
pub fn flush_code(range: &Range<usize>) {
    // SAFETY: only this process's instruction cache is touched, at any range.
    unsafe { FlushInstructionCache(GetCurrentProcess(), range.start as *const c_void, range.len()) };
}

/// Holds `len` bytes as one placeholder: at `at`, refused if anything is there, or anywhere.
pub fn reserve(at: Option<usize>, len: usize) -> io::Result<usize> {
    // SAFETY: this process's own handle.
    unsafe { reserve_in(GetCurrentProcess(), at, len) }
}

/// As [`reserve`], in another process.
///
/// # Safety
/// `process` must be a live handle with the right to change the process's memory.
pub unsafe fn reserve_in(process: *mut c_void, at: Option<usize>, len: usize) -> io::Result<usize> {
    // SAFETY: a new reservation; Windows never places one over another.
    placed(unsafe {
        VirtualAlloc2(
            process,
            at.unwrap_or(0) as *mut c_void,
            len,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            PAGE_NOACCESS,
            ptr::null_mut(),
            0,
        )
    })
}

/// As [`reserve`], anywhere inside `within`, its start aligned to `align`: a power of two from
/// [`GRANULARITY`] up.
pub fn reserve_within(within: Range<usize>, len: usize, align: usize) -> io::Result<usize> {
    let requirements = Requirements {
        // Windows refuses a lowest address that is not itself aligned.
        lowest: within.start.next_multiple_of(align),
        highest: (within.end & !(GRANULARITY - 1)).saturating_sub(1),
        alignment: align,
    };
    let mut parameter =
        Parameter { kind: ADDRESS_REQUIREMENTS, value: (&raw const requirements).cast() };
    // SAFETY: as `reserve`; `parameter` and what it points at live through the call.
    placed(unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            ptr::null_mut(),
            len,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            PAGE_NOACCESS,
            &mut parameter,
            1,
        )
    })
}

/// Cuts `range` out of the placeholder around it, which must be larger than it.
pub fn split(range: &Range<usize>) -> io::Result<()> {
    // SAFETY: with this flag Windows refuses all but a placeholder, which holds no memory.
    done(unsafe {
        VirtualFree(
            range.start as *mut c_void,
            range.len(),
            MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
        )
    })
}

/// Makes the placeholders that fill `range` exactly, two or more, into one.
pub fn join(range: &Range<usize>) -> io::Result<()> {
    // SAFETY: as `split`.
    done(unsafe {
        VirtualFree(
            range.start as *mut c_void,
            range.len(),
            MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS,
        )
    })
}

/// Puts zeroed private memory in the place of the placeholder that is `range`.
pub fn fill(range: &Range<usize>, access: Access) -> io::Result<()> {
    // SAFETY: with this flag Windows refuses all but a whole placeholder, which holds no memory.
    placed(unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            range.start as *mut c_void,
            range.len(),
            MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER,
            access.bits(),
            ptr::null_mut(),
            0,
        )
    })
    .map(|_| ())
}

/// Takes the private memory of a whole [`fill`] away and leaves a placeholder.
///
/// # Safety
/// Nothing may refer to the memory.
pub unsafe fn empty(range: &Range<usize>) -> io::Result<()> {
    // SAFETY: as this function's contract.
    done(unsafe {
        VirtualFree(
            range.start as *mut c_void,
            range.len(),
            MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
        )
    })
}

/// Gives a whole placeholder or [`fill`] that starts at `at` back to Windows.
///
/// # Safety
/// Nothing may refer to the memory.
pub unsafe fn release(at: usize) -> io::Result<()> {
    // SAFETY: as this function's contract.
    done(unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) })
}

/// Pages that can be shown at several addresses at once: Linux's memfd.
#[derive(Debug)]
pub struct Section {
    handle: *mut c_void,
}

// SAFETY: a section handle belongs to the process, not to a thread.
unsafe impl Send for Section {}
// SAFETY: as above; every call on it takes the handle by value.
unsafe impl Sync for Section {}

impl Section {
    /// `bytes` of zeroed pages. Like a memfd's they cost nothing until shown, but Windows counts
    /// them against its commit limit from [`Section::show`] on.
    pub fn new(bytes: usize) -> io::Result<Section> {
        let size = bytes as u64;
        // SAFETY: no file, no security and no name: only pages of the paging file.
        let handle = unsafe {
            CreateFileMappingW(
                -1isize as *mut c_void,
                ptr::null(),
                PAGE_EXECUTE_READWRITE | SEC_RESERVE,
                (size >> 32) as u32,
                size as u32,
                ptr::null(),
            )
        };
        placed(handle).map(|_| Section { handle })
    }

    /// Shows the section's bytes from `offset`, a whole page's, in the place of the placeholder
    /// that is `range`.
    pub fn show(&self, offset: u64, range: &Range<usize>, access: Access) -> io::Result<()> {
        // Shown with every right, so that a later `protect` may grant any: what a view was mapped
        // without, no protection gives it.
        // SAFETY: with this flag Windows refuses all but a whole placeholder.
        placed(unsafe {
            MapViewOfFile3(
                self.handle,
                GetCurrentProcess(),
                range.start as *mut c_void,
                offset,
                range.len(),
                MEM_REPLACE_PLACEHOLDER,
                PAGE_EXECUTE_READWRITE,
                ptr::null_mut(),
                0,
            )
        })?;
        // SAFETY: the view just made; committing pages of a section already committed keeps them.
        let shown = placed(unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                range.start as *mut c_void,
                range.len(),
                MEM_COMMIT,
                access.bits(),
                ptr::null_mut(),
                0,
            )
        });
        if shown.is_err() {
            // SAFETY: the view just made, which no one has seen.
            let _ = unsafe { hide(range.start) };
        }
        shown.map(|_| ())
    }

    /// Maps the first `bytes` of the section for our own use at an address from `lowest` up, with
    /// no memory for a page that has none yet.
    pub(super) fn view(&self, bytes: usize, lowest: usize) -> io::Result<usize> {
        let requirements = Requirements {
            lowest: lowest.next_multiple_of(GRANULARITY),
            highest: 0,
            alignment: 0,
        };
        let mut parameter =
            Parameter { kind: ADDRESS_REQUIREMENTS, value: (&raw const requirements).cast() };
        // SAFETY: a new view, which Windows places over nothing; `parameter` and what it points at
        // live through the call.
        placed(unsafe {
            MapViewOfFile3(
                self.handle,
                GetCurrentProcess(),
                ptr::null_mut(),
                0,
                bytes,
                0,
                PAGE_READWRITE,
                &mut parameter,
                1,
            )
        })
    }
}

/// Gives memory to the pages of `range`, of one view, that have none; the others keep their bytes.
pub(super) fn commit(range: &Range<usize>) -> io::Result<()> {
    // SAFETY: committing changes no byte of a committed page.
    placed(unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            range.start as *mut c_void,
            range.len(),
            MEM_COMMIT,
            PAGE_READWRITE,
            ptr::null_mut(),
            0,
        )
    })
    .map(|_| ())
}

/// Takes away a view [`Section::view`] made.
///
/// # Safety
/// Nothing may refer to the view's memory.
pub(super) unsafe fn unview(at: usize) -> io::Result<()> {
    // SAFETY: as this function's contract.
    done(unsafe { UnmapViewOfFile2(GetCurrentProcess(), at as *mut c_void, 0) })
}

impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: this value's own handle; views keep the pages themselves alive.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Takes away the view [`Section::show`] made at `at` and leaves a placeholder.
///
/// # Safety
/// Nothing may refer to the view's memory.
pub unsafe fn hide(at: usize) -> io::Result<()> {
    // SAFETY: as this function's contract.
    done(unsafe { UnmapViewOfFile2(GetCurrentProcess(), at as *mut c_void, MEM_PRESERVE_PLACEHOLDER) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(at: usize) -> u8 {
        // SAFETY: the tests pass addresses they mapped readable.
        unsafe { (at as *const u8).read_volatile() }
    }

    fn write(at: usize, byte: u8) {
        // SAFETY: the tests pass addresses they mapped writable.
        unsafe { (at as *mut u8).write_volatile(byte) }
    }

    #[test]
    fn one_page_of_a_section_shows_at_two_places_at_any_page() {
        let section = Section::new(1 << 20).unwrap();
        let base = reserve(None, 16 * PAGE).unwrap();
        let (a, b) = (base + PAGE..base + 2 * PAGE, base + 7 * PAGE..base + 8 * PAGE);
        for view in [&a, &b] {
            split(view).unwrap();
            section.show(3 * PAGE as u64, view, Access::ReadWrite).unwrap();
        }
        write(a.start + 5, 42);
        assert_eq!(read(b.start + 5), 42);
        // SAFETY: only this test knows these views.
        unsafe {
            hide(a.start).unwrap();
            hide(b.start).unwrap();
        }
        section.show(3 * PAGE as u64, &a, Access::Read).unwrap();
        assert_eq!(read(a.start + 5), 42, "the page keeps its bytes while nothing shows it");
        // SAFETY: as above; the range is then one placeholder.
        unsafe {
            hide(a.start).unwrap();
            join(&(base..base + 16 * PAGE)).unwrap();
            release(base).unwrap();
        }
    }

    #[test]
    fn a_view_shown_to_be_read_can_later_run_and_be_written() {
        let section = Section::new(GRANULARITY).unwrap();
        let base = reserve(None, GRANULARITY).unwrap();
        let view = base..base + GRANULARITY;
        section.show(0, &view, Access::Read).unwrap();
        // SAFETY: no reference to the view exists.
        unsafe { protect(&view, PAGE_EXECUTE_READWRITE).unwrap() };
        write(base, 0xc3);
        // SAFETY: a lone `ret`, in pages that may run.
        unsafe { std::mem::transmute::<usize, extern "C" fn()>(base)() };
        // SAFETY: nothing refers to the view.
        unsafe {
            hide(base).unwrap();
            release(base).unwrap();
        }
    }

    #[test]
    fn private_memory_takes_one_page_of_a_placeholder_and_gives_it_back() {
        let base = reserve_within(1 << 32..1 << 37, 4 * PAGE, 1 << 20).unwrap();
        assert_eq!(base % (1 << 20), 0);
        assert!((1 << 32..1 << 37).contains(&base));
        assert!(reserve(Some(base), PAGE).is_err(), "taken");
        let page = base + PAGE..base + 2 * PAGE;
        split(&page).unwrap();
        fill(&page, Access::ReadWrite).unwrap();
        write(page.start, 1);
        // SAFETY: only this test knows the memory.
        unsafe {
            empty(&page).unwrap();
            join(&(base..base + 4 * PAGE)).unwrap();
            fill(&(base..base + 4 * PAGE), Access::ReadWrite).unwrap();
            assert_eq!(read(page.start), 0);
            release(base).unwrap();
        }
        assert!(region(base).unwrap().free);
    }
}
