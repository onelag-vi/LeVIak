use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

use leviak_probe::Mutex;

use super::*;

// SAFETY: fibers only ever run (and are only switched) on their owning OS
// thread; the registry mutex guards the transfer between threads.
unsafe impl Send for Fiber {}

pub(super) struct GuardedFiberStack {
    pub(super) base: *mut u8,
    total: usize,
    guard: usize,
}

// SAFETY: `GuardedFiberStack` exclusively owns a private anonymous mapping.
unsafe impl Send for GuardedFiberStack {}

impl GuardedFiberStack {
    fn new(usable: usize) -> Option<Self> {
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let guard = if page > 0 { page as usize } else { 4096 };
        let usable = usable.max(1 << 16).next_multiple_of(guard);
        let total = guard.checked_add(usable)?;
        // SAFETY: fresh private anonymous mapping for a fiber stack + low guard page.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                total,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if raw == libc::MAP_FAILED {
            return None;
        }
        // SAFETY: `raw` is page-aligned and `guard` covers the bottom page of the mapping.
        if unsafe { libc::mprotect(raw, guard, libc::PROT_NONE) } != 0 {
            let _ = unsafe { libc::munmap(raw, total) };
            return None;
        }
        Some(Self {
            base: raw.cast::<u8>(),
            total,
            guard,
        })
    }

    fn usable_ptr(&self) -> *mut u8 {
        // SAFETY: `self.guard < self.total` inside the owned mapping.
        unsafe { self.base.add(self.guard) }
    }

    fn usable_len(&self) -> usize {
        self.total - self.guard
    }
}

impl Drop for GuardedFiberStack {
    fn drop(&mut self) {
        // SAFETY: `base` and `total` came from `mmap` in `GuardedFiberStack::new`.
        let _ = unsafe { libc::munmap(self.base.cast(), self.total) };
    }
}

pub(super) struct Fiber {
    ctx: libc::ucontext_t,
    pub(super) stack: Option<GuardedFiberStack>,
    entry: usize,
    param: usize,
    return_to: usize,
    started: bool,
    pub(super) stack_lo: usize,
    pub(super) stack_hi: usize,
    // Registry ownership (1) plus one per in-flight switch.
    refs: AtomicU32,
}

pub(super) fn teb_base() -> usize {
    let mut gs = 0usize;
    // SAFETY: arch_prctl writes the current GS base through the pointer.
    // Read fresh every call: a cached base would lie forever if this OS
    // thread's GS ever changed after the first fiber operation.
    unsafe {
        libc::syscall(
            libc::SYS_arch_prctl,
            0x1004 as libc::c_long, // ARCH_GET_GS
            &mut gs as *mut usize as libc::c_ulong,
        );
    }
    gs
}

/// The GS base only counts as this thread's TEB when the stack fields read
/// back through it look like a stack (ordered, bounded, inside one mapped
/// region). Stale GS values inherited from earlier work on this OS thread
/// (test harnesses reuse threads) must never be dereferenced or written.
pub(super) fn teb_usable(teb: usize) -> bool {
    if teb == 0 {
        return false;
    }
    // Validated once per OS thread: production writers set GS once at
    // thread start and the TEB mapping outlives the thread, so a changed
    // GS base simply misses this cache and revalidates fully.
    if TEB_VALIDATED_BASE.with(|base| base.get()) == teb {
        return true;
    }
    // One 16-byte probe covers StackBase/StackLimit; a same-bytes writev
    // then proves the page writable before any direct write is trusted.
    let mut fields = [0usize; 2];
    let local = libc::iovec {
        iov_base: fields.as_mut_ptr().cast::<c_void>(),
        iov_len: 16,
    };
    let remote = libc::iovec {
        iov_base: (teb + 8) as *mut c_void,
        iov_len: 16,
    };
    // SAFETY: process_vm_readv/writev copy through the iovecs; `fields`
    // holds the same 16 bytes for the write-back probe.
    let copied = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    if copied != 16 {
        return false;
    }
    let (hi, lo) = (fields[0], fields[1]);
    if !teb_range_ok(teb, lo, hi) {
        return false;
    }
    let written = unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) };
    if written != 16 {
        return false;
    }
    TEB_VALIDATED_BASE.with(|base| base.set(teb));
    true
}

thread_local! {
    /// (teb, lo, hi) triples this thread's maps check already passed. A
    /// thread's GS base and a fiber's stack bounds never move once set, so
    /// revalidating on every switch would reparse /proc/self/maps (tens of
    /// thousands of lines once the title streams in) per switch.
    static TEB_VALIDATED: RefCell<Vec<(usize, usize, usize)>> =
        const { RefCell::new(Vec::new()) };
    static TEB_VALIDATED_BASE: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn teb_range_ok(teb: usize, lo: usize, hi: usize) -> bool {
    if !(lo < hi && hi - lo < (1 << 31)) {
        return false;
    }
    if TEB_VALIDATED.with(|ranges| ranges.borrow().contains(&(teb, lo, hi))) {
        return true;
    }
    let ok = memory_regions()
        .iter()
        .any(|(start, end, _)| lo >= *start && hi <= *end);
    if ok {
        TEB_VALIDATED.with(|ranges| {
            let mut ranges = ranges.borrow_mut();
            // Evict one, never clear-all: a clear would make every known
            // fiber reparse /proc/self/maps on its next switch.
            if ranges.len() >= 1024 {
                ranges.remove(0);
            }
            ranges.push((teb, lo, hi));
        });
    }
    ok
}

/// Point the thread's TEB NtTib at a fiber, as Windows does on fiber switch
/// and thread conversion: StackBase/StackLimit (+0x08/+0x10) so __chkstk
/// probes the fiber's stack, and FiberData (+0x20) so the SDK-inline
/// GetCurrentFiber (`mov rax, gs:[0x20]`) — which has no import to resolve —
/// returns the running fiber. `lo == 0` publishes only FiberData (conversion
/// onto the thread's existing stack).
pub(super) fn teb_set_stack(lo: usize, hi: usize, fiber: usize) {
    let teb = teb_base();
    if teb_usable(teb) {
        // SAFETY: TEB+0x08/+0x10/+0x20 are the stack and FiberData slots, and
        // teb_usable just proved the mapping readable and stack-shaped.
        unsafe {
            if lo != 0 {
                (teb as *mut usize).add(1).write(hi);
                (teb as *mut usize).add(2).write(lo);
            }
            (teb as *mut usize).add(4).write(fiber);
        }
    }
}

pub(super) fn teb_stack() -> (usize, usize) {
    let teb = teb_base();
    if !teb_usable(teb) {
        return (0, 0);
    }
    // SAFETY: the TEB fields above.
    unsafe {
        (
            (teb as *const usize).add(2).read(),
            (teb as *const usize).add(1).read(),
        )
    }
}

/// Drop one reference; reclaim the allocation at zero (removing it from the
/// registry first when it is still there).
pub(super) fn fiber_release_ref(handle: usize) {
    let fiber = unsafe { &*(handle as *const Fiber) };
    if fiber.refs.fetch_sub(1, Ordering::AcqRel) == 1 {
        let taken = locked(&FIBERS).remove(&handle);
        match taken {
            Some(boxed) => drop(boxed),
            // Orphaned by DeleteFiber: reclaim the leaked allocation.
            None => drop(unsafe { Box::from_raw(handle as *mut Fiber) }),
        }
    }
}

pub(super) static FIBERS: LazyLock<Mutex<HashMap<usize, Box<Fiber>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    static CURRENT_FIBER: Cell<usize> = const { Cell::new(0) };
}

pub(super) extern "C" fn fiber_trampoline() {
    let handle = CURRENT_FIBER.get();
    let (entry, param) = locked(&FIBERS)
        .get(&handle)
        .map_or((0, 0), |fiber| (fiber.entry, fiber.param));
    if entry != 0 {
        let entry_fn: unsafe extern "win64" fn(*mut c_void) = unsafe { std::mem::transmute(entry) };
        unsafe { entry_fn(param as *mut c_void) };
    }
    // The entry returned: bounce back to whoever switched to us. A later
    // switch into this finished fiber resumes here; bounce again rather
    // than falling through (return_to is refreshed by each switch).
    loop {
        let back = locked(&FIBERS).get(&handle).map_or(0, |fiber| fiber.return_to);
        if back == 0 || !fiber_switch(back) {
            ExitProcess(0);
        }
    }
}

pub(super) fn register_fiber(
    stack: Option<GuardedFiberStack>,
    entry: usize,
    param: usize,
    (stack_lo, stack_hi): (usize, usize),
) -> usize {
    let mut fiber = Box::new(Fiber {
        ctx: unsafe { std::mem::zeroed() },
        started: stack.is_none(),
        stack,
        entry,
        param,
        return_to: 0,
        stack_lo,
        stack_hi,
        refs: AtomicU32::new(1),
    });
    if fiber.started {
        unsafe { libc::getcontext(&mut fiber.ctx) };
    }
    let handle = &*fiber as *const Fiber as usize;
    locked(&FIBERS).insert(handle, fiber);
    handle
}

fn convert_current_thread(param: usize) -> usize {
    let handle = register_fiber(None, 0, param, teb_stack());
    CURRENT_FIBER.set(handle);
    teb_set_stack(0, 0, handle);
    handle
}

pub(super) fn fiber_switch(target: usize) -> bool {
    let current = match CURRENT_FIBER.get() {
        0 => convert_current_thread(0),
        current => current,
    };
    if current == target {
        return true;
    }
    let (cur_ctx, tgt_ctx, tgt_bounds) = {
        let mut fibers = locked(&FIBERS);
        let ((tgt_ctx, tgt_ptr), tgt_bounds) = {
            let Some(tgt) = fibers.get_mut(&target) else {
                return false;
            };
            tgt.return_to = current;
            if !tgt.started {
                unsafe { libc::getcontext(&mut tgt.ctx) };
                if let Some(stack) = tgt.stack.as_ref() {
                    tgt.ctx.uc_stack.ss_sp = stack.usable_ptr() as *mut c_void;
                    tgt.ctx.uc_stack.ss_size = stack.usable_len();
                    tgt.ctx.uc_stack.ss_flags = 0;
                }
                tgt.ctx.uc_link = std::ptr::null_mut();
                unsafe { libc::makecontext(&mut tgt.ctx, fiber_trampoline, 0) };
                tgt.started = true;
            }
            tgt.refs.fetch_add(1, Ordering::Relaxed);
            let tgt_ptr: *const Fiber = &**tgt;
            let tgt_bounds = (tgt.stack_lo, tgt.stack_hi);
            ((&raw mut tgt.ctx, tgt_ptr as usize), tgt_bounds)
        };
        let Some(cur) = fibers.get_mut(&current) else {
            unsafe { &*(tgt_ptr as *const Fiber) }
                .refs
                .fetch_sub(1, Ordering::Relaxed);
            return false;
        };
        cur.refs.fetch_add(1, Ordering::Relaxed);
        (&raw mut cur.ctx, tgt_ctx, tgt_bounds)
    };
    CURRENT_FIBER.set(target);
    teb_set_stack(tgt_bounds.0, tgt_bounds.1, target);
    unsafe { libc::swapcontext(cur_ctx, tgt_ctx) };
    fiber_release_ref(target);
    fiber_release_ref(current);
    true
}

/// # Safety
/// `entry` is a valid fiber entry point when non-null.
pub unsafe extern "win64" fn CreateFiber(
    stack_size: usize,
    entry: usize,
    param: *mut c_void,
) -> HANDLE {
    guard(ptr::null_mut(), || {
        require(entry != 0, ERROR_INVALID_PARAMETER)?;
        require(stack_size <= (256 << 20), ERROR_NOT_ENOUGH_MEMORY)?;
        let stack = GuardedFiberStack::new(stack_size).ok_or(ERROR_NOT_ENOUGH_MEMORY)?;
        let low = stack.usable_ptr() as usize;
        let bounds = (low, low + stack.usable_len());
        Ok(register_fiber(Some(stack), entry, param as usize, bounds) as HANDLE)
    })
}

/// # Safety
/// `fiber` came from `CreateFiber`/`ConvertThreadToFiber` on this thread family.
pub unsafe extern "win64" fn DeleteFiber(fiber: HANDLE) {
    let handle = fiber as usize;
    if handle != 0 && CURRENT_FIBER.get() == handle {
        // Deleting the running fiber is undefined on Windows; refuse it.
        set_last_error(ERROR_INVALID_PARAMETER);
        return;
    };
    let mut st = timer.calls.lock();
    if fCancelPendingCallbacks != 0 {
        st.disarm();
    }
    let taken = locked(&FIBERS).remove(&handle);
    if let Some(boxed) = taken {
        let ptr = Box::into_raw(boxed);
        if unsafe { &*ptr }.refs.fetch_sub(1, Ordering::AcqRel) == 1 {
            drop(unsafe { Box::from_raw(ptr) });
        }
        // Otherwise orphaned: the last in-flight switch release reclaims it.
    }
}

/// # Safety
/// `fiber` came from `CreateFiber`/`ConvertThreadToFiber`.
pub unsafe extern "win64" fn SwitchToFiber(fiber: HANDLE) {
    if !fiber_switch(fiber as usize) {
        set_last_error(ERROR_INVALID_PARAMETER);
    }
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn ConvertThreadToFiber(param: *mut c_void) -> HANDLE {
    let handle = match CURRENT_FIBER.get() {
        0 => convert_current_thread(param as usize),
        current => current,
    };
    handle as HANDLE
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn GetCurrentFiber() -> HANDLE {
    CURRENT_FIBER.get() as HANDLE
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn IsThreadAFiber() -> BOOL {
    BOOL::from(CURRENT_FIBER.get() != 0)
}
