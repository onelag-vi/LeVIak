//! Each title thread's own TEB, with its static TLS, under GS.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::RwLock;

use anyhow::Result;
use libc::{SYS_arch_prctl, c_int, c_long, syscall};
use leviak_probe::Mutex;

use super::{LAST_ERROR, PROCESS, TEB, TlsTemplate};

const ARCH_SET_GS: c_int = 0x1001;

const TEB_SIZE: usize = 0x2000;
const PEB_SIZE: usize = 0x2000;

struct Live {
    teb: usize,
    tls_array: usize,
    later: Vec<(usize, usize)>,
}

static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());

/// TLS index -> template, or `None` once its image is gone. Held for reading while a thread makes its blocks, for writing
/// while a later image's index is given a block in every live thread.
pub(super) static TLS: RwLock<Vec<Option<TlsTemplate>>> = RwLock::new(Vec::new());

thread_local! {
    static HOST_STACK: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

const TLS_SLOTS: usize = 512;

pub(super) fn tls_block(t: &TlsTemplate) -> Result<(*mut u8, usize)> {
    let total = t
        .len
        .checked_add(t.zero_fill)
        .ok_or_else(|| anyhow::anyhow!("TLS template size overflow (len={}, zero_fill={})", t.len, t.zero_fill))?;
    let len = total
        .max(1)
        .checked_next_multiple_of(4096)
        .ok_or_else(|| anyhow::anyhow!("TLS block size overflow ({total})"))?;
    let block = map(len, "TLS block")?;
    if t.len > 0 {
        if t.start == 0 {
            unmap(block, len);
            anyhow::bail!("TLS template has non-zero length ({}) with null start", t.len);
        }
        // SAFETY: the template lies in its live image; the block is at least `len` bytes.
        unsafe { ptr::copy_nonoverlapping(t.start as *const u8, block, t.len) };
    }
    Ok((block, len))
}

pub(super) fn map(len: usize, what: &str) -> Result<*mut u8> {
    let len = len.max(1).next_multiple_of(leviak_linux::mem::PAGE);
    if crate::SERVICES.get().is_some_and(|s| s.register_tls) {
        match leviak_linux::mem::reserve(
            leviak_linux::mem::Place::Anywhere,
            len,
            leviak_linux::mem::PAGE,
            leviak_linux::mem::Owner::Ours,
        ) {
            Ok(base) => {
                match leviak_linux::mem::commit(base, len, leviak_linux::mem::Access::ReadWrite) {
                    Ok(()) => return Ok(base as *mut u8),
                    Err(e) => {
                        let _ = leviak_linux::mem::release(base);
                        tracing::warn!(what, "committing {what} failed ({e:?}), raw mapping");
                    }
                }
            }
            Err(e) => {
                tracing::warn!(what, "reserving {what} failed ({e:?}), raw mapping");
            }
        }
    }
    // SAFETY: a fresh anonymous mapping.
    let p = unsafe {
        libc::mmap(
            ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        anyhow::bail!("failed to allocate {what}: {}", std::io::Error::last_os_error());
    }
    Ok(p.cast())
}

pub(super) fn unmap(base: *mut u8, len: usize) {
    match leviak_linux::mem::release(base as usize) {
        Ok(_) => {}
        Err(leviak_linux::mem::Refused::NotReserved) => {
            // SAFETY: not a registered reservation (raw-mapping fallback).
            unsafe { libc::munmap(base.cast::<c_void>(), len) };
        }
        Err(e) => {
            tracing::warn!(base = base as usize, "release refused ({e:?}); leaking the mapping");
        }
    }
}

pub(super) fn set_up(image_base: Option<usize>) -> Result<usize> {
    let peb = map(PEB_SIZE, "PEB")?;
    let parameters = map(size_of::<ProcessParameters>(), "process parameters")?.cast::<ProcessParameters>();
    // SAFETY: fresh zeroed mappings, as large as the fields written. Windows CRTs read
    // PEB->ProcessParameters, so it is never left null.
    unsafe {
        (*parameters).maximum_length = size_of::<ProcessParameters>() as u32;
        (*parameters).length = size_of::<ProcessParameters>() as u32;
        (*parameters).flags = 1;
        (*(peb as *mut Peb)).image_base = image_base.unwrap_or(0) as u64;
        (*(peb as *mut Peb)).process_parameters = parameters;
    };
    Ok(peb as usize)
}

/// Gives a template its index, through `name`, and every live thread its block.
pub(super) fn add_tls(t: &TlsTemplate, _executable: bool, name: impl FnOnce(u32)) -> Result<()> {
    let mut tls = TLS.write().unwrap_or_else(|e| e.into_inner());
    let index = tls.len();
    if index >= TLS_SLOTS {
        anyhow::bail!("no TLS index left: {TLS_SLOTS} images have static TLS");
    }
    name(index as u32);
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for thread in live.iter_mut() {
        let (block, len) = tls_block(t)?;
        // SAFETY: the thread's array holds `TLS_SLOTS` slots; it reads slot `index` only
        // in code of this image, which has not run.
        unsafe { (thread.tls_array as *mut usize).add(index).write(block as usize) };
        thread.later.push((block as usize, len));
    }
    tls.push(Some(*t));
    Ok(())
}

/// Leaves the index of the image at `base` empty and calls `forget`, which takes the module list's lock.
/// The table stays locked meanwhile, so a starting thread cannot skip the empty index and then still see
/// the module.
pub(super) fn forget_tls(base: usize, mut after_lock: impl FnMut(), forget: impl FnOnce()) {
    let mut tls = TLS.write().unwrap_or_else(|e| e.into_inner());
    after_lock();
    forget();
    after_lock();
    for slot in tls.iter_mut() {
        if slot.is_some_and(|t| t.base == base) {
            *slot = None;
        }
    }
}

pub(super) fn tls_count() -> usize {
    TLS.read().unwrap_or_else(|e| e.into_inner()).iter().filter(|slot| slot.is_some()).count()
}

pub(super) fn last_error() -> u32 {
    match TEB.with(Cell::get) {
        0 => LAST_ERROR.with(Cell::get),
        // SAFETY: this thread's live TEB.
        teb => unsafe { (*(teb as *const Teb)).last_error },
    }
}

pub(super) fn set_last_error(code: u32) {
    match TEB.with(Cell::get) {
        0 => LAST_ERROR.with(|e| e.set(code)),
        // SAFETY: this thread's live TEB.
        teb => unsafe { (*(teb as *mut Teb)).last_error = code },
    }
}

/// This thread's stack, low end and high end, from its TEB, if it has one. No lock and no
/// allocation, so a signal handler may ask.
pub fn teb_stack() -> Option<(usize, usize)> {
    let teb = TEB.try_with(Cell::get).ok().filter(|&t| t != 0)?;
    // SAFETY: this thread's live TEB.
    let teb = unsafe { &*(teb as *const Teb) };
    Some((teb.stack_limit as usize, teb.stack_base as usize))
}

/// Publishes `[low, high)` as this thread's TEB stack bounds and returns the previous ones, if
/// the thread has a TEB.
///
/// # Safety
/// `[low, high)` must bound the stack active while the swapped TEB bounds remain published.
pub unsafe fn swap_teb_stack(low: usize, high: usize) -> Option<(usize, usize)> {
    let teb = TEB.try_with(Cell::get).ok().filter(|&t| t != 0)?;
    // SAFETY: this thread's live TEB, exclusively owned by this OS thread.
    let teb = unsafe { &mut *(teb as *mut Teb) };
    let prev = (teb.stack_limit as usize, teb.stack_base as usize);
    teb.stack_limit = low as *mut u8;
    teb.stack_base = high as *mut u8;
    Some(prev)
}

pub(crate) fn stack_range() -> Option<(usize, usize)> {
    teb_stack().or_else(|| {
        HOST_STACK.with(|known| {
            if known.get().is_none() {
                known.set(pthread_stack());
            }
            known.get()
        })
    })
}

fn pthread_stack() -> Option<(usize, usize)> {
    leviak_linux::sys::stack().ok().map(|stack| (stack.start, stack.end))
}

#[derive(Debug)]
pub struct TebPeb {
    teb_base: *mut u8,
    tls_blocks: Vec<(*mut u8, usize)>,
    tls_array: *mut u8,
}

impl TebPeb {
    pub fn enter(stack_low: usize, stack_high: usize) -> Result<Self> {
        Self::enter_with_tid(leviak_linux::thread::tid(), stack_low, stack_high)
    }

    pub(super) fn enter_with_tid(tid: u32, stack_low: usize, stack_high: usize) -> Result<Self> {
        let Some(process) = PROCESS.get() else {
            anyhow::bail!("no native process: set_up_process first");
        };
        let teb_base = map(TEB_SIZE, "TEB")?;
        let tls_array = map(TLS_SLOTS * 8, "TLS array")?;
        let mut tls_blocks = Vec::new();
        // Held until the thread is live, so a later image's index reaches it either way.
        let tls = TLS.read().unwrap_or_else(|e| e.into_inner());
        for (index, slot) in tls.iter().enumerate() {
            let Some(t) = slot else { continue };
            let (block, len) = tls_block(t)?;
            // SAFETY: the array holds `TLS_SLOTS` slots.
            unsafe { (tls_array as *mut usize).add(index).write(block as usize) };
            tls_blocks.push((block, len));
        }
        let teb = teb_base as *mut Teb;
        // SAFETY: a fresh zeroed mapping as large as the TEB.
        unsafe {
            (*teb).stack_base = stack_high as *mut u8;
            (*teb).stack_limit = stack_low as *mut u8;
            (*teb).self_ptr = teb_base;
            (*teb).process_id = std::process::id() as usize;
            (*teb).thread_id = tid as usize;
            (*teb).tls_pointer = tls_array;
            (*teb).peb = process.peb as *mut u8;
            (*teb).last_error = 0;
        }
        // SAFETY: points GS at this thread's TEB.
        let res = unsafe { syscall(SYS_arch_prctl, ARCH_SET_GS as c_long, teb_base as c_long) };
        if res != 0 {
            anyhow::bail!("arch_prctl(ARCH_SET_GS) failed: {}", std::io::Error::last_os_error());
        }
        TEB.with(|t| t.set(teb_base as usize));
        if let Some(s) = crate::SERVICES.get() {
            (s.thread_attached)(teb_base as usize);
        }
        LIVE.lock().unwrap_or_else(|e| e.into_inner()).push(Live {
            teb: teb_base as usize,
            tls_array: tls_array as usize,
            later: Vec::new(),
        });
        drop(tls);
        Ok(Self {
            teb_base,
            tls_blocks,
            tls_array,
        })
    }

    pub fn teb_base(&self) -> *mut u8 {
        self.teb_base
    }

    pub fn peb_base(&self) -> *mut u8 {
        PROCESS.get().map_or(ptr::null_mut(), |p| p.peb as *mut u8)
    }
}

impl Drop for TebPeb {
    fn drop(&mut self) {
        TEB.with(|t| t.set(0));
        if let Some(s) = crate::SERVICES.get() {
            (s.thread_detached)(self.teb_base as usize);
        }
        let later = {
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            let at = live.iter().position(|l| l.teb == self.teb_base as usize);
            at.map(|i| live.swap_remove(i).later).unwrap_or_default()
        };
        // SAFETY: clears this thread's GS base, then frees what only this thread used.
        unsafe {
            syscall(SYS_arch_prctl, ARCH_SET_GS as c_long, 0);
        }
        unmap(self.teb_base, TEB_SIZE);
        unmap(self.tls_array, TLS_SLOTS * 8);
        for &(block, len) in &self.tls_blocks {
            unmap(block, len);
        }
        for &(block, len) in &later {
            unmap(block as *mut u8, len);
        }
    }
}

#[repr(C)]
struct Teb {
    _exception_list: *mut u8,    // 0x00 - NtTib.ExceptionList
    stack_base: *mut u8,         // 0x08 - NtTib.StackBase (the stack's high end)
    stack_limit: *mut u8,        // 0x10 - NtTib.StackLimit
    _nt_tib_rest: [u8; 0x18],    // 0x18-0x2F
    self_ptr: *mut u8,           // 0x30 - NtTib.Self pointer
    _environment: *mut u8,       // 0x38 - EnvironmentPointer
    process_id: usize,           // 0x40 - ClientId.UniqueProcess
    thread_id: usize,            // 0x48 - ClientId.UniqueThread
    _active_rpc_handle: *mut u8, // 0x50
    tls_pointer: *mut u8,        // 0x58 - ThreadLocalStoragePointer
    peb: *mut u8,                // 0x60 - ProcessEnvironmentBlock (PEB)
    last_error: u32,             // 0x68 - LastErrorValue
    _pad2: [u8; 0x4],            // 0x6C
}

#[repr(C)]
struct ProcessParameters {
    maximum_length: u32,
    length: u32,
    flags: u32,
    reserved: [u8; 0x448 - 12],
}

#[repr(C)]
struct Peb {
    _pad1: [u8; 0x10],           // 0x00-0x0F
    image_base: u64,             // 0x10 - ImageBaseAddress
    ldr: *mut u8,                // 0x18 - Ldr
    process_parameters: *mut ProcessParameters, // 0x20 - ProcessParameters
    subsystem_data: *mut u8,     // 0x28 - SubSystemData
    process_heap: *mut u8,       // 0x30 - ProcessHeap
    fast_peb_lock: *mut u8,      // 0x38 - FastPebLock
    atl_thunk_slist: *mut u8,    // 0x40 - AtlThunkSListPtr
    ifeo_key: *mut u8,           // 0x48 - IFEOKey
    cross_process_flags: u32,    // 0x50 - CrossProcessFlags
    _pad2: [u8; 4],              // 0x54
    kernel_callback_table: *mut u8, // 0x58 - KernelCallbackTable
}

const _: () = {
    assert!(std::mem::offset_of!(Teb, stack_base) == 0x08);
    assert!(std::mem::offset_of!(Teb, stack_limit) == 0x10);
    assert!(std::mem::offset_of!(Teb, process_id) == 0x40);
    assert!(std::mem::offset_of!(Teb, thread_id) == 0x48);
    assert!(std::mem::offset_of!(Teb, self_ptr) == 0x30);
    assert!(std::mem::offset_of!(Teb, tls_pointer) == 0x58);
    assert!(std::mem::offset_of!(Teb, peb) == 0x60);
    assert!(std::mem::offset_of!(Teb, last_error) == 0x68);
    assert!(std::mem::offset_of!(Peb, image_base) == 0x10);
    assert!(std::mem::offset_of!(Peb, ldr) == 0x18);
    assert!(std::mem::offset_of!(Peb, process_parameters) == 0x20);
    assert!(std::mem::offset_of!(Peb, process_heap) == 0x30);
    assert!(std::mem::offset_of!(Peb, kernel_callback_table) == 0x58);
};
