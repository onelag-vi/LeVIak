//! Static thread-local storage for images Windows did not load.
//!
//! Their code finds its variables at `gs:[0x58][index]`: an array Windows owns, and grows and
//! frees as it sees fit. So each image gets a library of its own, written here, with no code and
//! the image's template for its own. Windows loads it like any other and gives every thread, those
//! running and those to come, a copy of the template under the library's index.
//!
//! A program's own code may be built to find its variables at index 0 without looking, as Windows
//! gives that to the program it starts, which here is this one. Such an image needs
//! [`leave_first`], then [`add_first`].

use std::cell::Cell;
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread: *mut c_void,
        what: u32,
        out: *mut c_void,
        len: u32,
        written: *mut u32,
    ) -> i32;
}

/// An image's TLS directory.
#[repr(C)]
struct Directory {
    start: usize,
    end: usize,
    index: usize,
    callbacks: usize,
    zero_fill: u32,
    characteristics: u32,
}

unsafe extern "C" {
    /// This program's own directory, and the index its compiled code reads before each access.
    static _tls_used: Directory;
    static mut _tls_index: u32;
}

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

/// What a thread's copy starts as: `data`, then `zero_fill` zeroes, at a multiple of `align`.
#[derive(Clone, Copy, Debug)]
pub struct Template<'a> {
    pub data: &'a [u8],
    pub zero_fill: usize,
    pub align: usize,
}

const PREFIX: &str = "leviak-tls-";

/// Gives every thread a copy of `template` and returns its index, to be stored where the image's
/// TLS directory says before any of its code runs. It lasts as long as the process.
pub fn add(template: Template) -> io::Result<u32> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let library = library(template)?;
    static SWEPT: Once = Once::new();
    let folder = std::env::temp_dir();
    SWEPT.call_once(|| sweep(&folder));
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{PREFIX}{}-{number}.dll", std::process::id()));
    std::fs::write(&path, library)?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a path that ends in a zero, to a library with no code to run.
    let base = unsafe {
        LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
    };
    if base.is_null() {
        let error = io::Error::last_os_error();
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    // SAFETY: the index's place in the library just loaded, which is never unloaded.
    let index = unsafe { base.cast::<u8>().add(DATA + INDEX).cast::<u32>().read() };
    // An index Windows did not give is zero, which is some other library's.
    let given = block(index).is_some_and(|block| {
        // Another library's block may be shorter than this one's template.
        let mut copy = vec![0; template.data.len()];
        crate::fault::read(block, &mut copy) && copy == template.data
    });
    if !given {
        return Err(io::Error::other("Windows gave the library no thread-local storage"));
    }
    Ok(index)
}

/// Room in this program's own template for that of the image given index 0: Windows sizes every
/// thread's copy by the program's file. The title's takes 0x1480 bytes, aligned to 16.
/// Mutable, as the linker keeps what is not apart from the rest of the template.
#[repr(C, align(64))]
struct Room([u8; 0x2000]);

#[used]
#[unsafe(link_section = ".tls$PVN")]
static mut ROOM: Room = Room([0; 0x2000]);

/// Whether [`leave_first`] has run.
static LEFT: AtomicBool = AtomicBool::new(false);

/// This program's own template, from which Windows makes each new thread's copy under index 0.
fn own_template() -> (*mut u8, usize) {
    // SAFETY: the linker's, constant once the program is loaded. Read as Windows did, as the
    // compiler cannot know the addresses in it.
    let own = unsafe { (&raw const _tls_used).read_volatile() };
    (own.start as *mut u8, own.end - own.start)
}

/// Writes `data`, then zeroes, over this program's own template.
fn rewrite_own_template(data: &[u8]) -> io::Result<()> {
    let (start, len) = own_template();
    let first = start as usize & !(crate::mem::PAGE - 1);
    let pages = first..(start as usize + len).next_multiple_of(crate::mem::PAGE);
    // SAFETY: the pages stay readable.
    unsafe { crate::mem::os::protect(&pages, crate::mem::os::PAGE_READWRITE)? };
    // SAFETY: the template's own bytes, writable now, which only Windows reads, for new threads.
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), start, data.len());
        start.add(data.len()).write_bytes(0, len - data.len());
    }
    Ok(())
}

/// Moves this program's own thread-local storage from index 0 to another, so that [`add_first`]
/// can give 0 to an image. This thread's variables stay where they are, with their values.
///
/// # Safety
/// No other thread of this program has run or runs its code: it would go on at index 0.
#[inline(never)]
pub unsafe fn leave_first() -> io::Result<()> {
    thread_local!(static KEPT: Cell<u32> = const { Cell::new(0) });
    const MARK: u32 = 0x7e57_ab1e;
    if LEFT.load(Ordering::Acquire) {
        return Ok(());
    }
    // SAFETY: this program's index, which Windows wrote before any of its code ran.
    if unsafe { (&raw const _tls_index).read_volatile() } != 0 {
        return Err(io::Error::other("this program's own thread-local storage is not at index 0"));
    }
    let (start, len) = own_template();
    // SAFETY: the directory, as above.
    let own = unsafe { (&raw const _tls_used).read_volatile() };
    // SAFETY: this program's template, which nothing writes but `rewrite_own_template`, later.
    let data = unsafe { std::slice::from_raw_parts(start, len) };
    let align = 1 << ((own.characteristics >> 20) & 0xf).saturating_sub(1);
    let index = add(Template { data, zero_fill: own.zero_fill as usize, align })?;
    KEPT.set(MARK);
    // SAFETY: this thread's array, with a slot for 0 and for `index`, both filled. Windows frees
    // what each slot holds as the thread ends, whichever of the two it made it for.
    unsafe {
        let array: *mut usize;
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
        let (first, other) = (array, array.add(index as usize));
        let (ours, fresh) = (first.read_volatile(), other.read_volatile());
        other.write_volatile(ours);
        (&raw mut _tls_index).write_volatile(index);
        first.write_volatile(fresh);
        (fresh as *mut u8).write_bytes(0, len);
    }
    rewrite_own_template(&[])?;
    if std::hint::black_box(&KEPT).get() != MARK {
        // Code of ours that does not read the index would share the image's variables.
        crate::sys::abort_now();
    }
    LEFT.store(true, Ordering::Release);
    Ok(())
}

/// Whether index 0 is free for an image.
pub fn first_is_free() -> bool {
    LEFT.load(Ordering::Acquire)
}

/// As [`add`], under index 0. Fails if [`leave_first`] has not made room there, or not enough.
///
/// # Safety
/// Nothing uses index 0 yet, and it is given once.
pub unsafe fn add_first(template: Template) -> io::Result<u32> {
    let (_, room) = own_template();
    // SAFETY: the linker's, as in `own_template`.
    let own = unsafe { (&raw const _tls_used).read_volatile() };
    let align = 1_usize << ((own.characteristics >> 20) & 0xf).saturating_sub(1);
    if !first_is_free() {
        return Err(io::Error::other("index 0 is this program's own"));
    }
    if template.data.len().checked_add(template.zero_fill).is_none_or(|len| len > room)
        || template.align > align
    {
        return Err(io::Error::other(format!(
            "{} bytes of thread-local storage, aligned to {}, where there is room for {room}, aligned to {align}",
            template.data.len().saturating_add(template.zero_fill),
            template.align
        )));
    }
    // New threads first, so that one started meanwhile is either made from it or listed below.
    rewrite_own_template(template.data)?;
    let me = super::tid();
    for tid in super::collect::tids()? {
        if tid == me {
            continue;
        }
        // One that has ended needs none. Stopped, it cannot end while its copy is written.
        if super::suspend(tid).is_ok() {
            // It may hold the heap, so nothing is allocated until it runs on.
            if let Some(block) = first_block_of(tid) {
                // SAFETY: the stopped thread's own copy, of `room` bytes, which nothing uses yet.
                unsafe { std::ptr::copy_nonoverlapping(template.data.as_ptr(), block as *mut u8, template.data.len()) };
            }
            super::resume(tid)?;
        }
    }
    let Some(block) = block(0) else {
        return Err(io::Error::other("this thread has no thread-local storage"));
    };
    // SAFETY: as above, this thread's.
    unsafe { std::ptr::copy_nonoverlapping(template.data.as_ptr(), block as *mut u8, template.data.len()) };
    Ok(0)
}

/// What the stopped thread `tid` has under index 0. Allocates nothing.
fn first_block_of(tid: u32) -> Option<usize> {
    const BASIC: u32 = 0;
    const ARRAY: usize = 0x58;
    // Its exit status, TEB, process and thread ids, affinity and priorities.
    let mut about = [0_usize; 6];
    let teb = super::opened(tid, super::QUERY_INFORMATION, |thread| {
        // SAFETY: a live handle, and room of the length given.
        let status = unsafe {
            NtQueryInformationThread(thread, BASIC, about.as_mut_ptr().cast(), 48, std::ptr::null_mut())
        };
        if status < 0 { Err(io::Error::from_raw_os_error(status)) } else { Ok(about[1]) }
    });
    let word = |at: usize| {
        let mut out = [0; 8];
        (at != 0 && crate::fault::read(at, &mut out)).then(|| usize::from_le_bytes(out)).filter(|&word| word != 0)
    };
    word(word(teb.ok()? + ARRAY)?)
}

/// Windows keeps a loaded library's file until its process ends: those left by earlier runs go
/// here. Those in use refuse to, and one just written may be about to be loaded.
fn sweep(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let ours = |name: &str| name.starts_with(PREFIX) && name.ends_with(".dll");
        let old = || {
            let written = entry.metadata().and_then(|about| about.modified()).ok();
            written.and_then(|at| at.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(60))
        };
        if entry.file_name().to_str().is_some_and(ours) && old() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The calling thread's copy under `index`, found as the image's own code finds it.
pub fn block(index: u32) -> Option<usize> {
    let array: *const usize;
    // SAFETY: reads this thread's `ThreadLocalStoragePointer`.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
    }
    if array.is_null() {
        return None;
    }
    // SAFETY: Windows keeps a slot for every index it has given out, as `index` was by `add`.
    let block = unsafe { array.add(index as usize).read() };
    (block != 0).then_some(block)
}

const BASE: u64 = 0x1_8000_0000;
const SECTION: usize = 0x1000;
const FILE: usize = 0x200;
/// The first section: the relocations, then an import, without which Windows passes over a
/// library's TLS directory.
const RELOCATIONS: usize = SECTION;
const IMPORTS: usize = SECTION + 64;
const DATA: usize = 2 * SECTION;
/// In the data: the directory, the index, then the template.
const INDEX: usize = 40;
const MAX_ALIGN: usize = SECTION;

/// The library's file.
fn library(template: Template) -> io::Result<Vec<u8>> {
    let align = template.align.max(16);
    let start = 64_usize.next_multiple_of(align);
    let end = template
        .data
        .len()
        .checked_add(template.zero_fill)
        .and_then(|len| len.max(1).checked_add(start))
        .filter(|&end| end < 1 << 30 && template.align.is_power_of_two() && align <= MAX_ALIGN)
        .ok_or(io::ErrorKind::InvalidInput)?;

    let mut data = vec![0; start];
    for (slot, at) in [start, end, INDEX].into_iter().enumerate() {
        data[slot * 8..][..8].copy_from_slice(&(BASE + (DATA + at) as u64).to_le_bytes());
    }
    // The directory's last field: the alignment, as a section's characteristics give it.
    data[36..40].copy_from_slice(&((align.trailing_zeros() + 1) << 20).to_le_bytes());
    data.extend_from_slice(template.data);
    data.resize(data.len().next_multiple_of(FILE), 0);

    // The directory's three addresses, each a 64-bit one; the fourth entry is padding.
    let mut relocations = Vec::new();
    for word in [DATA as u32, 16] {
        relocations.extend_from_slice(&word.to_le_bytes());
    }
    for entry in [0xa000_u16, 0xa008, 0xa010, 0] {
        relocations.extend_from_slice(&entry.to_le_bytes());
    }
    let relocations_len = relocations.len();
    relocations.resize(IMPORTS - RELOCATIONS, 0);
    // One library and the end of the list, its two lists of names, the name, the library's.
    let (names, places, name, from) = (IMPORTS + 40, IMPORTS + 56, IMPORTS + 72, IMPORTS + 88);
    for word in [names, 0, 0, from, places, 0, 0, 0, 0, 0, name, 0, 0, 0, name, 0, 0, 0] {
        relocations.extend_from_slice(&(word as u32).to_le_bytes());
    }
    relocations.extend_from_slice(b"\0\0NtClose\0\0\0\0\0\0\0ntdll.dll");
    relocations.resize(FILE, 0);

    let mut out = Vec::new();
    let mut put = |bytes: &[u8]| out.extend_from_slice(bytes);
    let word = u32::to_le_bytes;
    let half = u16::to_le_bytes;
    put(b"MZ");
    put(&[0; 58]);
    put(&word(64));
    put(b"PE\0\0");
    // x86-64, two sections, no symbols, 240 bytes of optional header.
    put(&half(0x8664));
    put(&half(2));
    put(&[0; 12]);
    put(&half(240));
    // Executable, large addresses, library.
    put(&half(0x2022));
    // PE32+, no code and no entry.
    put(&half(0x20b));
    put(&[0; 22]);
    put(&BASE.to_le_bytes());
    put(&word(SECTION as u32));
    put(&word(FILE as u32));
    // Windows 6.0 for the system and the subsystem.
    for version in [6, 0, 0, 0, 6, 0, 0, 0] {
        put(&half(version));
    }
    put(&word((DATA + end).next_multiple_of(SECTION) as u32));
    put(&word(2 * FILE as u32));
    put(&word(0));
    // Console; may be placed anywhere, at high addresses too, and holds no code.
    put(&half(3));
    put(&half(0x0160));
    for size in [1_u64 << 20, 1 << 12, 1 << 20, 1 << 12] {
        put(&size.to_le_bytes());
    }
    put(&word(0));
    put(&word(16));
    for directory in 0..16 {
        let (at, len) = match directory {
            1 => (IMPORTS, 40),
            5 => (RELOCATIONS, relocations_len),
            9 => (DATA, INDEX),
            _ => (0, 0),
        };
        put(&word(at as u32));
        put(&word(len as u32));
    }
    for (name, size, at, raw, file, what) in [
        (b".reloc\0\0", FILE, RELOCATIONS, FILE, 2 * FILE, 0xc000_0040_u32),
        (b".tls\0\0\0\0", end, DATA, data.len(), 3 * FILE, 0xc000_0040),
    ] {
        put(name);
        for field in [size, at, raw, file] {
            put(&word(field as u32));
        }
        put(&[0; 12]);
        put(&word(what));
    }
    out.resize(2 * FILE, 0);
    out.extend_from_slice(&relocations);
    out.extend_from_slice(&data);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    /// This thread's copy, whole.
    fn copy(index: u32, len: usize) -> &'static mut [u8] {
        // SAFETY: this thread's own block of `len` bytes, which lasts as long as the thread, in
        // which the tests keep what they borrow.
        unsafe { std::slice::from_raw_parts_mut(block(index).unwrap() as *mut u8, len) }
    }

    #[test]
    fn threads_before_and_after_get_their_own_copy_of_the_template() {
        let data: Vec<u8> = (0..5_000).map(|i| (i * 7) as u8).collect();
        let len = data.len() + 70_000;
        let whole = {
            let mut whole = data.clone();
            whole.resize(len, 0);
            whole
        };
        let (added, checked) = (Arc::new(Barrier::new(2)), Arc::new(AtomicU32::new(0)));
        let before = {
            let (added, checked, whole) = (added.clone(), checked.clone(), whole.clone());
            std::thread::spawn(move || {
                added.wait();
                added.wait();
                assert_eq!(copy(checked.load(Ordering::Acquire), len), whole);
            })
        };
        added.wait();
        let index = add(Template { data: &data, zero_fill: 70_000, align: 64 }).unwrap();
        checked.store(index, Ordering::Release);
        assert_eq!(copy(index, len), whole);
        copy(index, len).fill(9);
        added.wait();
        before.join().unwrap();
        let after = move || {
            assert!(block(index).unwrap().is_multiple_of(64));
            assert_eq!(copy(index, len), whole);
        };
        std::thread::spawn(after).join().unwrap();
        assert!(copy(index, len).iter().all(|&b| b == 9), "another thread's writes came here");
    }

    #[test]
    fn many_images_have_an_index_each_and_threads_come_and_go_meanwhile() {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let churn = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    std::thread::spawn(|| ()).join().unwrap();
                }
            })
        };
        let all: Vec<(u32, u8)> = (1..=40)
            .map(|n| (add(Template { data: &[n; 24], zero_fill: 0, align: 1 }).unwrap(), n))
            .collect();
        stop.store(true, Ordering::Release);
        churn.join().unwrap();
        let check = move || {
            for &(index, n) in &all {
                assert_eq!(copy(index, 24), [n; 24]);
            }
        };
        check();
        std::thread::spawn(check).join().unwrap();
    }

    #[test]
    fn a_template_windows_could_not_place_is_refused() {
        for align in [3, 2 * MAX_ALIGN] {
            assert!(add(Template { data: &[1], zero_fill: 0, align }).is_err());
        }
        assert!(add(Template { data: &[], zero_fill: usize::MAX, align: 8 }).is_err());
        let empty = add(Template { data: &[], zero_fill: 0, align: 4096 }).unwrap();
        assert!(block(empty).unwrap().is_multiple_of(4096));
    }
}
