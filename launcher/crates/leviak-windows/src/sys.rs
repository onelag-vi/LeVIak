use std::ffi::c_void;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub use crate::thread::tid;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushProcessWriteBuffers();
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn ReadProcessMemory(process: *mut c_void, at: *const c_void, into: *mut c_void, len: usize, read: *mut usize) -> i32;
}

#[link(name = "bcryptprimitives", kind = "raw-dylib")]
unsafe extern "system" {
    fn ProcessPrng(out: *mut u8, len: usize) -> i32;
}

/// Bytes nobody can foretell.
pub fn random() -> std::io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: a buffer of the length given; it cannot fail.
    unsafe { ProcessPrng(out.as_mut_ptr(), out.len()) };
    Ok(out)
}

/// Has every processor that runs a thread of ours finish its writes. Whether it did: always.
pub fn process_barrier() -> bool {
    // SAFETY: no arguments; it cannot fail.
    unsafe { FlushProcessWriteBuffers() };
    true
}

pub fn page_size() -> usize {
    crate::mem::PAGE
}

/// Copies our own memory at `at` into `into` through the system, which refuses what is not mapped
/// readable instead of faulting. Says how many bytes it copied.
pub fn read_own(at: usize, into: &mut [u8]) -> std::io::Result<usize> {
    let mut read = 0;
    // SAFETY: writes at most the buffer's length to it; an address it cannot read is an error.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, into.as_mut_ptr().cast(), into.len(), &mut read) };
    if ok == 0 && read == 0 && !into.is_empty() { Err(std::io::Error::last_os_error()) } else { Ok(read) }
}

/// The calling thread's stack, its whole reservation.
pub fn stack() -> std::io::Result<Range<usize>> {
    let (low, high) = crate::thread::stack_bounds();
    Ok(low..high)
}

/// Windows builds gather no profile.
pub fn write_profile() {}

/// A CPU mask: bit `c % 64` of word `c / 64` for CPU `c`, as [`crate::cpu::CpuSet`] counts them.
pub type CpuMask = [u64; crate::cpu::MAX_CPUS / 64];

/// The CPUs thread `tid` may run on; zero is the calling thread.
pub fn affinity(tid: i32) -> std::io::Result<CpuMask> {
    crate::cpu::affinity(tid).map(CpuMask::from)
}

pub fn set_affinity(tid: i32, mask: &CpuMask) -> std::io::Result<()> {
    crate::cpu::pin(tid, &(*mask).into())
}

/// The nice value that stands for the priority of thread `tid`.
pub fn priority(tid: u32) -> std::io::Result<i32> {
    crate::thread::nice_of(tid)
}

pub fn set_priority(tid: u32, nice: i32) -> std::io::Result<()> {
    crate::thread::set_nice_of(tid, nice)
}

static EXIT_FLUSH: AtomicUsize = AtomicUsize::new(0);
static ALONE: AtomicBool = AtomicBool::new(false);

/// Windows calls this as the process and its threads come and go. `std::process::exit` ends the
/// process without C's `exit`, so `atexit` would miss it.
#[used]
#[unsafe(link_section = ".CRT$XLP")]
static AT_EXIT: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = at_exit;

unsafe extern "system" fn at_exit(_: *mut c_void, reason: u32, _: *mut c_void) {
    const PROCESS_DETACH: u32 = 0;
    if reason == PROCESS_DETACH {
        ALONE.store(true, Ordering::Release);
        flush_before_exit();
    }
}

/// Whether the process is past its end: every other thread is gone, and a lock one held is held for ever.
pub fn alone() -> bool {
    ALONE.load(Ordering::Acquire)
}

/// Registers a callback that drains buffered logs before [`exit_now`], [`abort_now`] and any
/// other end of the process that is not a kill. It may run with every other thread gone.
pub fn register_exit_flush(f: fn()) {
    EXIT_FLUSH.store(f as usize, Ordering::Release);
}

/// Runs the registered pre-exit flush callback, if any.
pub fn flush_before_exit() {
    let f = EXIT_FLUSH.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: stored from a valid `fn()` by [`register_exit_flush`].
        let f: fn() = unsafe { std::mem::transmute(f) };
        f();
    }
}

/// Ends the process from any of its threads, with the others still running. Windows would stop them
/// where they are and then tell each library, which could wait for what one of them held.
pub fn exit(code: i32) -> ! {
    exit_now(code)
}

/// Ends the process now with `code`, running no destructor and no library's detach: one of those
/// could wait for ever on a lock held by a thread that is gone.
pub fn exit_now(code: i32) -> ! {
    flush_before_exit();
    write_profile();
    end(code as u32)
}

/// Ends the process as a crash does, after the flush.
pub fn abort_now() -> ! {
    const STATUS_FATAL_APP_EXIT: u32 = 0x4000_0015;
    flush_before_exit();
    end(STATUS_FATAL_APP_EXIT)
}

fn end(code: u32) -> ! {
    // SAFETY: ends this process, whose pseudo-handle it is, and touches nothing.
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
    std::process::abort()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_what_is_not_mapped_is_an_error_and_not_a_fault() {
        let bytes = [1u8, 2, 3, 4];
        let mut out = [0; 4];
        assert_eq!(read_own(bytes.as_ptr() as usize, &mut out).unwrap(), 4);
        assert_eq!(out, bytes);
        assert!(read_own(8, &mut out).is_err());
    }

    #[test]
    fn registered_exit_flush_runs_on_process_exit_and_exit_now() {
        const MODES: [&str; 3] = ["child-process-exit", "child-exit-now", "child-abort-now"];
        if let Some(mode) = std::env::args().find(|a| MODES.contains(&a.as_str())) {
            register_exit_flush(|| {
                use std::io::Write;
                let _ = std::io::stderr().write_all(b"EXIT_FLUSH_RAN\n");
            });
            match mode.as_str() {
                "child-process-exit" => std::process::exit(7),
                "child-exit-now" => exit_now(7),
                _ => abort_now(),
            }
        }
        for mode in MODES {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "sys::tests::registered_exit_flush_runs_on_process_exit_and_exit_now",
                    "--test-threads=1",
                    mode,
                ])
                .output()
                .unwrap();
            let code = if mode == "child-abort-now" { 0x4000_0015 } else { 7 };
            assert_eq!(out.status.code(), Some(code), "{mode}");
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(said.contains("EXIT_FLUSH_RAN"), "{mode}: {said:?}");
        }
    }
}
