//! Fibers: the host's own, so that the TEB, the stack's growth and what title code reads inline
//! are as on any Windows.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::LazyLock;

use leviak_probe::Mutex;

use super::*;

type Entry = unsafe extern "win64" fn(*mut c_void);

mod os {
    use std::ffi::c_void;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn ConvertThreadToFiberEx(param: *mut c_void, flags: u32) -> *mut c_void;
        pub fn ConvertFiberToThread() -> i32;
        pub fn CreateFiberEx(
            commit: usize,
            reserve: usize,
            flags: u32,
            entry: super::Entry,
            param: *mut c_void,
        ) -> *mut c_void;
        pub fn DeleteFiber(fiber: *mut c_void);
        pub fn SwitchToFiber(fiber: *mut c_void);
        pub fn IsThreadAFiber() -> i32;
    }
}

/// Keeps the rounding and exceptions of floating point for each fiber.
const FLOAT_SWITCH: u32 = 1;

struct Fiber {
    /// `None` for one a thread was made into.
    entry: Option<Entry>,
    /// The fiber that last switched to it.
    return_to: usize,
}

static FIBERS: LazyLock<Mutex<HashMap<usize, Fiber>>> = LazyLock::new(Default::default);

fn fibers() -> leviak_probe::MutexGuard<'static, HashMap<usize, Fiber>> {
    FIBERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The fiber this thread was made into, until the thread ends.
struct Own(Cell<usize>);

impl Drop for Own {
    fn drop(&mut self) {
        let own = self.0.get();
        if own != 0 {
            fibers().remove(&own);
            if current() == own {
                // SAFETY: the thread's own fiber, running, and not switched to again.
                unsafe { os::ConvertFiberToThread() };
            }
        }
    }
}

thread_local! {
    static OWN: Own = const { Own(Cell::new(0)) };
    /// The code of an `ExitThread` on another fiber, on its way to the thread's own.
    static LEAVING: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The running fiber; 0 if this thread is none.
fn current() -> usize {
    // SAFETY: no arguments.
    if unsafe { os::IsThreadAFiber() } == 0 {
        return 0;
    }
    let fiber: usize;
    // SAFETY: the TEB's `FiberData`.
    unsafe { core::arch::asm!("mov {}, gs:[0x20]", out(reg) fiber, options(nostack, readonly)) };
    fiber
}

fn converted(param: *mut c_void) -> usize {
    match current() {
        0 => {}
        fiber => return fiber,
    }
    // SAFETY: this thread is no fiber.
    let own = unsafe { os::ConvertThreadToFiberEx(param, FLOAT_SWITCH) } as usize;
    if own != 0 {
        fibers().insert(own, Fiber { entry: None, return_to: 0 });
        OWN.with(|kept| kept.0.set(own));
    }
    own
}

fn switch(target: usize) -> bool {
    let from = converted(std::ptr::null_mut());
    if from == 0 {
        return false;
    }
    if from == target {
        return true;
    }
    match fibers().get_mut(&target) {
        Some(fiber) => fiber.return_to = from,
        None => return false,
    }
    // SAFETY: a fiber of the table, which its user does not run elsewhere at once.
    unsafe { os::SwitchToFiber(target as *mut c_void) };
    if OWN.with(|own| own.0.get()) == from
        && let Some(code) = LEAVING.take()
    {
        ExitThread(code);
    }
    true
}

/// On a fiber other than the thread's own, whose stack has the frame `ExitThread` goes back to:
/// has that one exit, and does not return.
pub(super) fn leave(code: u32) {
    let own = OWN.with(|own| own.0.get());
    if own == 0 || own == current() {
        return;
    }
    LEAVING.set(Some(code));
    // SAFETY: the thread's own fiber, which waits in `switch`.
    unsafe { os::SwitchToFiber(own as *mut c_void) };
}

unsafe extern "win64" fn run(param: *mut c_void) {
    let this = current();
    let entry = fibers().get(&this).and_then(|fiber| fiber.entry);
    if let Some(entry) = entry {
        // SAFETY: what `CreateFiber` was given.
        unsafe { entry(param) };
    }
    // The entry returned: bounce back to whoever switched to us. A later
    // switch into this finished fiber resumes here; bounce again rather
    // than falling through (return_to is refreshed by each switch).
    loop {
        let back = fibers().get(&this).map_or(0, |fiber| fiber.return_to);
        if back == 0 || !switch(back) {
            ExitProcess(0);
        }
    }
}

/// # Safety
/// `entry` is a valid fiber entry point when non-null.
pub unsafe extern "win64" fn CreateFiber(
    stack_size: usize,
    entry: usize,
    param: *mut c_void,
) -> HANDLE {
    if entry == 0 {
        set_last_error(ERROR_INVALID_PARAMETER);
        return std::ptr::null_mut();
    }
    if stack_size > (256 << 20) {
        set_last_error(ERROR_NOT_ENOUGH_MEMORY);
        return std::ptr::null_mut();
    }
    let reserve = stack_size.max(STACK_RESERVE_FLOOR);
    // SAFETY: `run` ends only with the process or the fiber.
    let fiber = unsafe { os::CreateFiberEx(0, reserve, FLOAT_SWITCH, run, param) };
    if fiber.is_null() {
        set_last_error(ERROR_NOT_ENOUGH_MEMORY);
        return fiber;
    }
    // SAFETY: the caller's contract; not null.
    let entry = Some(unsafe { std::mem::transmute::<usize, Entry>(entry) });
    fibers().insert(fiber as usize, Fiber { entry, return_to: 0 });
    fiber
}

/// # Safety
/// `fiber` came from `CreateFiber`/`ConvertThreadToFiber` on this thread family.
pub unsafe extern "win64" fn DeleteFiber(fiber: HANDLE) {
    let handle = fiber as usize;
    let own = OWN.with(|own| own.0.get());
    if handle == current() || handle == own {
        // Deleting the running fiber is undefined on Windows, and the thread's own has the
        // thread's stack; refuse both.
        set_last_error(ERROR_INVALID_PARAMETER);
        return;
    }
    let known = fibers().remove(&handle);
    if known.is_some_and(|fiber| fiber.entry.is_some()) {
        // SAFETY: made by `CreateFiber`, deleted once, and not running.
        unsafe { os::DeleteFiber(fiber) };
    }
}

/// # Safety
/// `fiber` came from `CreateFiber`/`ConvertThreadToFiber`.
pub unsafe extern "win64" fn SwitchToFiber(fiber: HANDLE) {
    if !switch(fiber as usize) {
        set_last_error(ERROR_INVALID_PARAMETER);
    }
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn ConvertThreadToFiber(param: *mut c_void) -> HANDLE {
    converted(param) as HANDLE
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn GetCurrentFiber() -> HANDLE {
    current() as HANDLE
}

/// # Safety
/// None needed; `unsafe` matches `windows-sys`.
pub unsafe extern "win64" fn IsThreadAFiber() -> BOOL {
    BOOL::from(current() != 0)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// `StackBase` or `StackLimit` of the running thread or fiber.
    fn teb<const AT: usize>() -> usize {
        let word: usize;
        // SAFETY: a field of the thread's own TEB.
        unsafe { core::arch::asm!("mov {}, gs:[{}]", out(reg) word, const AT, options(nostack, readonly)) };
        word
    }

    fn fiber(entry: Entry, param: *mut c_void) -> HANDLE {
        // SAFETY: a fiber entry.
        let fiber = unsafe { CreateFiber(64 << 10, entry as *const () as usize, param) };
        assert!(!fiber.is_null());
        fiber
    }

    #[test]
    fn a_fiber_runs_on_a_stack_of_its_own_that_the_teb_tells_of() {
        static SEEN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
        unsafe extern "win64" fn entry(_: *mut c_void) {
            let here = 0u8;
            for (seen, word) in SEEN.iter().zip([current(), teb::<0x10>(), teb::<0x08>(), &raw const here as usize]) {
                seen.store(word, Ordering::Relaxed);
            }
        }
        // SAFETY: fibers of this thread only.
        unsafe {
            let own = ConvertThreadToFiber(null());
            let before = (teb::<0x10>(), teb::<0x08>());
            let other = fiber(entry, null());
            SwitchToFiber(other);
            assert_eq!(GetCurrentFiber(), own);
            assert_eq!(teb::<0x08>(), before.1);
            // It goes down as the stack grows.
            assert!(teb::<0x10>() <= before.0);
            let [current, low, high, here] = [0, 1, 2, 3].map(|at| SEEN[at].load(Ordering::Relaxed));
            assert_eq!(current, other as usize);
            assert!(low <= here && here < high, "{low:#x} {here:#x} {high:#x}");
            assert_ne!(high, before.1);
            DeleteFiber(other);
            SwitchToFiber(other);
            assert_eq!(GetCurrentFiber(), own, "a deleted fiber is not switched to");
            DeleteFiber(own);
            assert_eq!(GetCurrentFiber(), own, "nor is the thread's own deleted");
        }
    }

    const fn null() -> *mut c_void {
        std::ptr::null_mut()
    }

    #[test]
    fn exit_thread_on_a_fiber_ends_the_thread_with_its_code() {
        unsafe extern "win64" fn leaves(_: *mut c_void) {
            ExitThread(77)
        }
        unsafe extern "win64" fn start(_: *mut c_void) -> u32 {
            let other = fiber(leaves, null());
            // SAFETY: a fiber of this thread.
            unsafe { SwitchToFiber(other) };
            1
        }
        // SAFETY: a thread entry and a writable code.
        unsafe {
            let thread = CreateThread(std::ptr::null(), 0, Some(start), null(), 0, std::ptr::null_mut());
            assert_eq!(WaitForSingleObject(thread, 10_000), WAIT_OBJECT_0);
            let mut code = 0;
            assert_eq!(GetExitCodeThread(thread, &mut code), TRUE);
            assert_eq!(code, 77);
            crate::sync::CloseHandle(thread);
        }
    }
}
