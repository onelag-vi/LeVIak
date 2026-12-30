//! Patches written while every other title thread is stopped, by Windows' own `SuspendThread`. A
//! title thread that starts meanwhile waits before it runs anything
//! ([`leviak_linux::thread::hold_title_starts`]). While the threads are stopped the writer
//! allocates nothing and takes no lock: a stopped thread may hold any.

use std::ffi::c_void;
use std::ops::Range;

use leviak_probe::Mutex;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
    #[link_name = "SuspendThread"]
    fn suspend(thread: *mut c_void) -> u32;
    #[link_name = "ResumeThread"]
    fn resume(thread: *mut c_void) -> u32;
    fn GetThreadContext(thread: *mut c_void, context: *mut Context) -> i32;
    #[link_name = "CloseHandle"]
    fn close(handle: *mut c_void) -> i32;
    fn VirtualProtect(at: *mut c_void, len: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: *mut c_void, at: *const c_void, len: usize) -> i32;
}

/// `CONTEXT` of x86-64: only its flags and `Rip` are looked at.
#[repr(C, align(16))]
struct Context([u8; 1232]);

const FLAGS_AT: usize = 0x30;
const RIP_AT: usize = 0xf8;
/// `CONTEXT_AMD64 | CONTEXT_CONTROL`.
const CONTROL: u32 = 0x10_0001;
/// `THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT`.
const ACCESS: u32 = 0x2 | 0x8;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

/// One patch, lent for the call.
#[derive(Clone, Copy, Debug)]
pub struct Patch<'a> {
    pub at: usize,
    /// What the site must hold, as long as `bytes`.
    pub expected: Option<&'a [u8]>,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No patches, an empty or wrapping one, an expected of another length, or a page not mapped.
    Invalid,
    /// An expected differs from what its site holds; nothing was written.
    Mismatch,
    /// A thread was inside a patch at every stop.
    Busy,
    /// A page refused write access; nothing was written.
    Failed,
}

/// One pause at a time: a second caller waits here.
static ONE: Mutex<()> = Mutex::new(());

/// The threads stopped, let go again when dropped.
struct Stopped(Vec<*mut c_void>);

impl Drop for Stopped {
    fn drop(&mut self) {
        for &thread in &self.0 {
            // SAFETY: a thread this value suspended once, by a handle of its own.
            unsafe {
                resume(thread);
            }
        }
        for &thread in &self.0 {
            // SAFETY: as above, no longer used.
            unsafe {
                close(thread);
            }
        }
        leviak_linux::thread::release_title_starts();
    }
}

fn stop() -> Stopped {
    leviak_linux::thread::hold_title_starts();
    let me = leviak_linux::thread::tid();
    let list: Vec<*mut c_void> = leviak_linux::thread::live()
        .filter(|info| info.tid != me && info.class.runs_title())
        // SAFETY: numbers; null for a thread that is gone.
        .map(|info| unsafe { OpenThread(ACCESS, 0, info.tid) })
        .filter(|thread| !thread.is_null())
        .collect();
    for &thread in &list {
        // SAFETY: a live handle with the right to.
        unsafe { suspend(thread) };
    }
    Stopped(list)
}

/// Writes every patch, in order, with every other title thread stopped, and gives back what each
/// site held. While a stopped thread is inside a patch's bytes the threads go on, the caller
/// yields and stops them again: `attempts` stops in all, at least one. Pages keep their
/// protection.
///
/// # Safety
/// Every patch is code or data the caller may rewrite: what the title finds there afterwards is
/// what it runs.
pub unsafe fn patch_paused(patches: &[Patch<'_>], attempts: u32) -> Result<Vec<Vec<u8>>, Refused> {
    let mut windows: Vec<Range<usize>> = Vec::with_capacity(patches.len());
    for patch in patches {
        let len = patch.bytes.len();
        let end = patch.at.checked_add(len).ok_or(Refused::Invalid)?;
        if len == 0 || patch.at == 0 || patch.expected.is_some_and(|e| e.len() != len) {
            return Err(Refused::Invalid);
        }
        windows.push(patch.at..end);
    }
    if windows.is_empty() {
        return Err(Refused::Invalid);
    }
    let mut previous: Vec<Vec<u8>> = patches.iter().map(|patch| vec![0; patch.bytes.len()]).collect();
    let mut old = vec![0u32; patches.len()];
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for attempt in 0..attempts.max(1) {
        if attempt > 0 {
            std::thread::yield_now();
        }
        let stopped = stop();
        // SAFETY: the caller's contract; the threads are stopped.
        let once = unsafe { write(patches, &windows, &mut previous, &mut old, &stopped.0) };
        drop(stopped);
        match once {
            Some(Ok(())) => return Ok(previous),
            Some(Err(why)) => return Err(why),
            None => {}
        }
    }
    Err(Refused::Busy)
}

/// With the threads stopped: allocates nothing and takes no lock. `None` while one is inside a site.
unsafe fn write(
    patches: &[Patch<'_>],
    windows: &[Range<usize>],
    previous: &mut [Vec<u8>],
    old: &mut [u32],
    stopped: &[*mut c_void],
) -> Option<Result<(), Refused>> {
    for &thread in stopped {
        let mut context = Context([0; 1232]);
        context.0[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&CONTROL.to_le_bytes());
        // SAFETY: a suspended thread and a context of the right size. The call also waits until
        // the thread really is stopped.
        if unsafe { GetThreadContext(thread, &mut context) } == 0 {
            continue; // It ended.
        }
        let rip = u64::from_le_bytes(context.0[RIP_AT..RIP_AT + 8].try_into().unwrap_or_default()) as usize;
        if windows.iter().any(|window| window.contains(&rip)) {
            return None;
        }
    }
    let protect = |window: &Range<usize>, to: u32, was: &mut u32| {
        // SAFETY: a protection change of the caller's bytes invalidates no reference.
        unsafe { VirtualProtect(window.start as *mut c_void, window.len(), to, was) != 0 }
    };
    for (k, window) in windows.iter().enumerate() {
        if !protect(window, PAGE_EXECUTE_READWRITE, &mut old[k]) {
            for back in (0..k).rev() {
                protect(&windows[back], old[back], &mut 0);
            }
            return Some(Err(Refused::Failed));
        }
    }
    // SAFETY: every site is mapped, readable and writable now, and nothing else runs over it.
    let site = |k: usize| unsafe { std::slice::from_raw_parts_mut(windows[k].start as *mut u8, windows[k].len()) };
    let matched = (0..patches.len()).all(|k| patches[k].expected.is_none_or(|expected| *site(k) == *expected));
    if matched {
        for (k, patch) in patches.iter().enumerate() {
            previous[k].copy_from_slice(site(k));
            site(k).copy_from_slice(patch.bytes);
        }
    }
    // Last first: where two sites share a page, the first one's look is the page's own protection.
    for (k, window) in windows.iter().enumerate().rev() {
        protect(window, old[k], &mut 0);
        // SAFETY: our own process.
        unsafe { FlushInstructionCache(-1isize as *mut c_void, window.start as *const c_void, window.len()) };
    }
    Some(if matched { Ok(()) } else { Err(Refused::Mismatch) })
}
