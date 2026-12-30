//! What each host does its own way: the Windows half of `host.rs`.

use std::ffi::c_void;
use std::ptr::null_mut;

use super::*;

mod os {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct ThreadEntry {
        pub size: u32,
        pub usage: u32,
        pub tid: u32,
        pub pid: u32,
        pub priority: i32,
        pub delta: i32,
        pub flags: u32,
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn ExitThread(code: u32) -> !;
        pub fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
        pub fn SetThreadDescription(thread: *mut c_void, name: *const u16) -> i32;
        #[cfg(test)]
        pub fn GetThreadDescription(thread: *mut c_void, name: *mut *mut u16) -> i32;
        #[cfg(test)]
        pub fn LocalFree(at: *mut c_void) -> *mut c_void;
        pub fn FlushProcessWriteBuffers();
        pub fn GlobalMemoryStatusEx(out: *mut super::MEMORYSTATUSEX) -> i32;
        pub fn GetActiveProcessorCount(group: u16) -> u32;
        pub fn GetLogicalProcessorInformation(
            out: *mut super::SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
            bytes: *mut u32,
        ) -> i32;
        pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        pub fn Thread32First(snapshot: *mut c_void, out: *mut ThreadEntry) -> i32;
        pub fn Thread32Next(snapshot: *mut c_void, out: *mut ThreadEntry) -> i32;
        pub fn RtlCaptureContext(out: *mut c_void);
        pub fn VirtualQuery(at: *const c_void, out: *mut [usize; 6], size: usize) -> usize;
        pub fn GetModuleFileNameW(module: *mut c_void, out: *mut u16, len: u32) -> u32;
    }
}

#[repr(C)]
#[derive(Default)]
pub(super) struct ExitFrame {
    rbx: u64,
    rbp: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    rsp: u64,
    rip: u64,
    mxcsr: u32,
    fcw: u16,
    _pad: u16,
}

// Called by the System V convention: the caller then keeps rdi, rsi and xmm6 to xmm15, which
// Windows code expects kept, and `ExitFrame` is the same as on Linux.
core::arch::global_asm!(
    ".text",
    ".globl leviak_win32_thread_enter",
    // What Windows unwinds exceptions and stack dumps by: only the `sub`/`add` of rsp changes it.
    ".seh_proc leviak_win32_thread_enter",
    "leviak_win32_thread_enter:",
    // Entry rsp % 16 == 8; subtract 40 -> 16-byte aligned + 32-byte Win64 shadow space.
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    // rdi = start_fn (extern \"win64\"), rsi = param, rdx = *mut ExitFrame
    "mov [rdx + 0],  rbx",
    "mov [rdx + 8],  rbp",
    "mov [rdx + 16], r12",
    "mov [rdx + 24], r13",
    "mov [rdx + 32], r14",
    "mov [rdx + 40], r15",
    "mov [rdx + 48], rsp",
    "lea rax, [rip + .Lleviak_win32_thread_enter_ret]",
    "mov [rdx + 56], rax",
    "stmxcsr dword ptr [rdx + 64]",
    "fnstcw word ptr [rdx + 68]",
    "mov rcx, rsi",
    "call rdi",
    // `ExitThread` jumps here with rsp as it was at the call.
    ".Lleviak_win32_thread_enter_ret:",
    "add rsp, 40",
    "ret",
    ".seh_endproc",
    ".globl leviak_win32_thread_exit",
    "leviak_win32_thread_exit:",
    // rdi = *const ExitFrame, esi = exit_code (u32)
    "mov eax, esi",
    "ldmxcsr dword ptr [rdi + 64]",
    "fldcw word ptr [rdi + 68]",
    "mov rbx, [rdi + 0]",
    "mov rbp, [rdi + 8]",
    "mov r12, [rdi + 16]",
    "mov r13, [rdi + 24]",
    "mov r14, [rdi + 32]",
    "mov r15, [rdi + 40]",
    "mov rsp, [rdi + 48]",
    "jmp qword ptr [rdi + 56]",
);

unsafe extern "sysv64" {
    pub(super) fn leviak_win32_thread_enter(
        start_fn: unsafe extern "win64" fn(*mut c_void) -> u32,
        param: *mut c_void,
        frame: *mut ExitFrame,
    ) -> u32;
    pub(super) fn leviak_win32_thread_exit(frame: *const ExitFrame, exit_code: u32) -> !;
}

/// GS is the thread's real TEB here, and no thread inherits another's.
pub fn clear_gs() {}

/// Held while a thread is stopped or let go, and while one stops being there to stop.
static SUSPENDING: AtomicBool = AtomicBool::new(false);

pub(super) struct Suspending;

/// Nothing sleeps for it: a thread stopped in a queue would take a wake meant for the one that is
/// to resume it.
pub(super) fn suspending() -> Suspending {
    while SUSPENDING.swap(true, Ordering::Acquire) {
        std::thread::yield_now();
    }
    Suspending
}

impl Drop for Suspending {
    fn drop(&mut self) {
        SUSPENDING.store(false, Ordering::Release);
    }
}

/// Stops thread `tid`, which has stopped once this returns.
pub(super) fn stop(tid: u32) {
    if let Err(error) = leviak_linux::thread::suspend(tid) {
        tracing::error!(tid, %error, "SuspendThread: the host did not stop the thread");
    }
}

/// Lets go of a thread [`stop`] stopped.
pub(super) fn release(tid: u32) {
    if let Err(error) = leviak_linux::thread::resume(tid) {
        tracing::error!(tid, %error, "ResumeThread: the host did not let the thread go");
    }
}

/// Threads go by their tid here.
pub(super) fn this_thread() -> usize {
    0
}

/// Ends the calling thread, which has no frame of ours to go back to.
pub(super) fn exit_thread(code: u32) -> ! {
    // SAFETY: terminates only the calling external thread.
    unsafe { os::ExitThread(code) }
}

/// Shows `name` for the live thread `tid` in the host's tools.
pub(super) fn name_thread(_pthread: usize, tid: u32, name: &str) {
    const SET_LIMITED_INFORMATION: u32 = 0x400;
    let name: Vec<u16> = name.encode_utf16().filter(|&unit| unit != 0).chain([0]).collect();
    // SAFETY: a NUL-terminated name and a handle closed once.
    unsafe {
        let thread = os::OpenThread(SET_LIMITED_INFORMATION, 0, tid);
        if !thread.is_null() {
            os::SetThreadDescription(thread, name.as_ptr());
            os::CloseHandle(thread);
        }
    }
}

/// What the host's tools show for thread `tid`.
#[cfg(test)]
pub(super) fn name_of(tid: u32) -> Option<String> {
    const QUERY_LIMITED_INFORMATION: u32 = 0x800;
    let mut name = null_mut();
    // SAFETY: a handle closed once, and a NUL-terminated name read before it is freed.
    unsafe {
        let thread = os::OpenThread(QUERY_LIMITED_INFORMATION, 0, tid);
        if thread.is_null() {
            return None;
        }
        let got = os::GetThreadDescription(thread, &mut name);
        os::CloseHandle(thread);
        if got < 0 || name.is_null() {
            return None;
        }
        let len = (0..).take_while(|&at| *name.add(at) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        os::LocalFree(name.cast());
        Some(text)
    }
}

pub(super) fn flush_write_buffers() {
    // SAFETY: no arguments.
    unsafe { os::FlushProcessWriteBuffers() };
}

/// Bytes of memory in all and free, then both with the page files counted.
pub(super) fn memory() -> Option<(u64, u64, u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a structure that says its size.
    (unsafe { os::GlobalMemoryStatusEx(&mut status) } != 0).then_some((
        status.ullTotalPhys,
        status.ullAvailPhys,
        status.ullTotalPageFile,
        status.ullAvailPageFile,
    ))
}

pub(super) fn cpus() -> usize {
    const ALL_GROUPS: u16 = 0xFFFF;
    // SAFETY: an integer only.
    unsafe { os::GetActiveProcessorCount(ALL_GROUPS) }.max(1) as usize
}

pub(super) fn probe_host_topology() -> HostTopology {
    let ncpus = online_cpu_count();
    let mut bytes = 0;
    // SAFETY: only asks for the size.
    unsafe { os::GetLogicalProcessorInformation(null_mut(), &mut bytes) };
    let none = SYSTEM_LOGICAL_PROCESSOR_INFORMATION {
        ProcessorMask: 0,
        Relationship: -1,
        _pad: 0,
        Payload: [0; 2],
    };
    let mut list = vec![none; bytes as usize / size_of_val(&none)];
    // SAFETY: `bytes` of them.
    if unsafe { os::GetLogicalProcessorInformation(list.as_mut_ptr(), &mut bytes) } == 0 {
        list.clear();
    }
    let all_mask = full_cpu_mask(ncpus);
    let masks = |relation| -> Vec<usize> {
        let alike = list.iter().filter(|entry| entry.Relationship == relation);
        alike.map(|entry| entry.ProcessorMask).collect()
    };
    let mut cores = masks(RELATION_PROCESSOR_CORE);
    if cores.is_empty() {
        cores = (0..ncpus).map(|cpu| 1 << cpu).collect();
    }
    let mut packages = masks(RELATION_PROCESSOR_PACKAGE);
    if packages.is_empty() {
        packages.push(all_mask);
    }
    let caches = list.iter().filter(|entry| entry.Relationship == RELATION_CACHE).map(|entry| {
        let [about, kind] = entry.Payload;
        CacheDesc {
            level: about as u8,
            associativity: (about >> 8) as u8,
            line_size: (about >> 16) as u16,
            size_bytes: (about >> 32) as u32,
            cache_type: kind as i32,
            mask: entry.ProcessorMask,
        }
    });
    HostTopology {
        ncpus,
        all_mask,
        cores,
        packages,
        caches: caches.collect(),
    }
}

/// The tids of this process.
pub(super) fn threads() -> Vec<u32> {
    const SNAP_THREADS: u32 = 4;
    let pid = std::process::id();
    let mut tids = Vec::new();
    let mut entry = os::ThreadEntry {
        size: size_of::<os::ThreadEntry>() as u32,
        usage: 0,
        tid: 0,
        pid: 0,
        priority: 0,
        delta: 0,
        flags: 0,
    };
    // SAFETY: an entry that says its size, and a snapshot closed once.
    unsafe {
        let snapshot = os::CreateToolhelp32Snapshot(SNAP_THREADS, 0);
        if snapshot as usize == usize::MAX {
            return tids;
        }
        let mut more = os::Thread32First(snapshot, &mut entry);
        while more != 0 {
            if entry.pid == pid {
                tids.push(entry.tid);
            }
            more = os::Thread32Next(snapshot, &mut entry);
        }
        os::CloseHandle(snapshot);
    }
    tids
}

/// # Safety
/// 1232 writable bytes at `context`.
#[inline(never)]
pub(super) unsafe fn capture(context: *mut u8) {
    #[repr(C, align(16))]
    struct Context([u8; 1232]);
    const FLAGS: usize = 48;
    const CONTROL_INTEGER: u32 = 0x10_0003;
    let mut own = Context([0; 1232]);
    // SAFETY: a `CONTEXT`, aligned as it must be, and the caller's, which may not be.
    unsafe {
        os::RtlCaptureContext((&raw mut own).cast());
        own.0[FLAGS..][..4].copy_from_slice(&CONTROL_INTEGER.to_le_bytes());
        std::ptr::copy_nonoverlapping(own.0.as_ptr(), context, own.0.len());
    }
}

pub(super) fn executable() -> String {
    std::env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Runs of accessible memory, in order, and the file each is of.
pub(super) fn memory_regions() -> Vec<(usize, usize, String)> {
    const COMMITTED: u32 = 0x1000;
    const IMAGE: u32 = 0x100_0000;
    const NOACCESS_OR_GUARD: u32 = 0x101;
    let mut regions = Vec::new();
    let mut at = 0usize;
    let mut last = (0, String::new());
    loop {
        // `MEMORY_BASIC_INFORMATION`, as words.
        let mut info = [0usize; 6];
        // SAFETY: a buffer of the size given; any address may be asked about.
        if unsafe { os::VirtualQuery(at as *const c_void, &mut info, 48) } == 0 {
            return regions;
        }
        let [base, allocation, _, size, state_protect, kind] = info;
        let (state, protect) = (state_protect as u32, (state_protect >> 32) as u32);
        if state == COMMITTED && protect & NOACCESS_OR_GUARD == 0 {
            let path = if kind as u32 != IMAGE {
                String::new()
            } else {
                if last.0 != allocation {
                    last = (allocation, module_file(allocation));
                }
                last.1.clone()
            };
            regions.push((base, base + size, path));
        }
        at = base + size;
    }
}

/// The file of the host's module at `base`.
fn module_file(base: usize) -> String {
    let mut name = vec![0u16; 1 << 15];
    // SAFETY: a buffer of the length given; an address that is no module answers nothing.
    let len = unsafe {
        os::GetModuleFileNameW(base as *mut c_void, name.as_mut_ptr(), name.len() as u32)
    };
    String::from_utf16_lossy(&name[..len as usize])
}
