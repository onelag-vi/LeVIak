//! What each host does its own way: on Windows, `host_windows.rs` in place of this file.

use std::ffi::{CString, c_void};
use std::ptr;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};

use super::*;

pub(super) const CACHE_UNIFIED: i32 = 0;
pub(super) const CACHE_INSTRUCTION: i32 = 1;
pub(super) const CACHE_DATA: i32 = 2;
pub(super) const CACHE_TRACE: i32 = 3;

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

core::arch::global_asm!(
    ".text",
    ".globl leviak_win32_thread_enter",
    ".hidden leviak_win32_thread_enter",
    ".type leviak_win32_thread_enter, @function",
    "leviak_win32_thread_enter:",
    // CFI so a stack dump walks through this frame; only the `sub`/`add` of rsp changes it.
    ".cfi_startproc",
    // SysV ABI: rdi = start_fn (extern \"win64\"), rsi = param, rdx = *mut ExitFrame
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
    // Entry rsp % 16 == 8; subtract 40 -> 16-byte aligned + 32-byte Win64 shadow space.
    "sub rsp, 40",
    ".cfi_adjust_cfa_offset 40",
    "mov rcx, rsi",
    "call rdi",
    "add rsp, 40",
    ".cfi_adjust_cfa_offset -40",
    // `ExitThread` jumps here with rsp as it was at entry: the same CFA offset as after the `add`.
    ".Lleviak_win32_thread_enter_ret:",
    "ret",
    ".cfi_endproc",
    ".size leviak_win32_thread_enter, . - leviak_win32_thread_enter",
    ".globl leviak_win32_thread_exit",
    ".hidden leviak_win32_thread_exit",
    ".type leviak_win32_thread_exit, @function",
    "leviak_win32_thread_exit:",
    // SysV ABI: rdi = *const ExitFrame, esi = exit_code (u32)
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
    ".size leviak_win32_thread_exit, . - leviak_win32_thread_exit",
);

unsafe extern "C" {
    pub(super) fn leviak_win32_thread_enter(
        start_fn: unsafe extern "win64" fn(*mut c_void) -> u32,
        param: *mut c_void,
        frame: *mut ExitFrame,
    ) -> u32;
    pub(super) fn leviak_win32_thread_exit(frame: *const ExitFrame, exit_code: u32) -> !;
}

/// Takes away what GS this thread inherited.
pub fn clear_gs() {
    unsafe {
        libc::syscall(
            libc::SYS_arch_prctl,
            0x1001 as libc::c_long,
            0 as libc::c_long,
        )
    };
}

/// Tag placed in `siginfo_t.si_value` via `SYS_rt_tgsigqueueinfo` so our
/// `SIGUSR2` handler distinguishes our suspend signal from any foreign
/// `SIGUSR2` (preventing a fast `SuspendThread`+`ResumeThread` race from
/// chaining our signal to a previous handler).
pub(super) const SUSPEND_SIG_TAG: usize = 0x5633_3253_5553_5044;

/// Linux x86-64 UAPI `siginfo_t` layout for `SI_QUEUE` (`_rt` union member).
#[repr(C)]
pub(super) struct RtSigInfo {
    si_signo: libc::c_int,
    si_errno: libc::c_int,
    si_code: libc::c_int,
    _pad0: libc::c_int,
    si_pid: libc::pid_t,
    si_uid: libc::uid_t,
    si_value: usize,
    _pad: [u8; 128 - 32],
}

const _: () = assert!(size_of::<RtSigInfo>() == size_of::<libc::siginfo_t>());

static SUSPEND_SIG_ONCE: Once = Once::new();
static PREV_SIGUSR2_HANDLER: AtomicUsize = AtomicUsize::new(0);
static PREV_SIGUSR2_FLAGS: AtomicI32 = AtomicI32::new(0);

/// Async-signal-safe `SIGUSR2` handler: saves/restores `errno`, parks the
/// signaled thread in raw `SYS_futex(FUTEX_WAIT_PRIVATE)` while its suspend
/// count is > 0 when tagged with [`SUSPEND_SIG_TAG`] or a [`pause`] tag, holds it
/// while a pause that stops it is in force, and chains only foreign `SIGUSR2`
/// signals to any previously installed handler. Either of our signals does both:
/// `SIGUSR2` is not queued twice, so one sent while the other is pending is lost.
extern "C" fn suspend_signal_handler(
    sig: libc::c_int,
    info: *mut libc::siginfo_t,
    ucontext: *mut c_void,
) {
    // SAFETY: `__errno_location` is async-signal-safe on Linux/glibc.
    let saved_errno = unsafe { *libc::__errno_location() };
    let is_ours = if !info.is_null() {
        // SAFETY: `info` is the kernel-provided `siginfo_t` for `SA_SIGINFO`.
        let rt = unsafe { &*(info as *const RtSigInfo) };
        rt.si_code == libc::SI_QUEUE
            && (rt.si_value == SUSPEND_SIG_TAG || pause::is_pause(rt.si_value))
    } else {
        false
    };

    if is_ours {
        let tid = leviak_linux::sys::tid();
        let rip = if ucontext.is_null() {
            0
        } else {
            // SAFETY: the kernel's `ucontext_t` for an `SA_SIGINFO` handler.
            let uc = unsafe { &*(ucontext as *const libc::ucontext_t) };
            uc.uc_mcontext.gregs[libc::REG_RIP as usize] as u64
        };
        let limit = SUSPEND_HIGH_WATER
            .load(Ordering::Acquire)
            .min(MAX_SUSPEND_SLOTS);
        let own = SUSPEND_SLOTS[..limit]
            .iter()
            .find(|slot| slot.tid.load(Ordering::Acquire) == tid);
        let mut waited = false;
        loop {
            if let Some(slot) = own {
                let mut c = slot.count.load(Ordering::Acquire);
                if c > 0 {
                    slot.rip.store(rip, Ordering::Relaxed);
                    slot.parked.store(1, Ordering::SeqCst);
                    pause::parked();
                    leviak_linux::wait::pass_wakes_before_suspend(tid);
                    waited = true;
                }
                while c > 0 {
                    // SAFETY: `SYS_futex` is a raw syscall (async-signal-safe)
                    // on `'static` memory.
                    unsafe {
                        libc::syscall(
                            libc::SYS_futex,
                            &slot.count as *const AtomicU32,
                            libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG,
                            c,
                            ptr::null::<libc::timespec>(),
                            ptr::null::<u32>(),
                            0u32,
                        );
                    }
                    c = slot.count.load(Ordering::Acquire);
                }
                // Before the pause looks: a pause that counted this thread parked holds it.
                slot.parked.store(0, Ordering::SeqCst);
            }
            if !pause::hold(tid, rip) {
                break;
            }
            waited = true;
        }
        if waited {
            // Code may have been rewritten while it waited: no instruction fetched before runs.
            pause::serialize();
        }
        // SAFETY: restore `errno` before returning.
        unsafe { *libc::__errno_location() = saved_errno };
        return;
    }

    // SAFETY: restore `errno` before chaining to foreign handler.
    unsafe { *libc::__errno_location() = saved_errno };
    let prev = PREV_SIGUSR2_HANDLER.load(Ordering::Acquire);
    if prev != 0 && prev != libc::SIG_DFL && prev != libc::SIG_IGN {
        let flags = PREV_SIGUSR2_FLAGS.load(Ordering::Acquire);
        if (flags & libc::SA_SIGINFO) != 0 {
            // SAFETY: `prev` was recorded from an existing `SA_SIGINFO` handler.
            let f: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut c_void) =
                unsafe { std::mem::transmute(prev) };
            f(sig, info, ucontext);
        } else {
            // SAFETY: `prev` was recorded from an existing simple signal handler.
            let f: extern "C" fn(libc::c_int) = unsafe { std::mem::transmute(prev) };
            f(sig);
        }
    }
}

fn ensure_suspend_signal_handler() {
    SUSPEND_SIG_ONCE.call_once(|| {
        // SAFETY: inspect any existing `SIGUSR2` disposition first and store it
        // for chaining before installing our `SA_SIGINFO | SA_RESTART` handler.
        unsafe {
            let mut old_sa: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(libc::SIGUSR2, ptr::null(), &mut old_sa) == 0 {
                PREV_SIGUSR2_FLAGS.store(old_sa.sa_flags, Ordering::Release);
                PREV_SIGUSR2_HANDLER.store(old_sa.sa_sigaction, Ordering::Release);
            }
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = suspend_signal_handler as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(libc::SIGUSR2, &sa, ptr::null_mut());
        }
    });
}

/// Nothing to hold here: a thread parks at any point once signalled, so it would park with this
/// held, and its slot alone says whether it is to park.
pub(super) struct Suspending;

pub(super) fn suspending() -> Suspending {
    Suspending
}

/// Has thread `tid` park itself until its slot counts no suspension, soon after this returns.
pub(super) fn stop(target_tid: u32) {
    ensure_suspend_signal_handler();
    // SAFETY: sending a tagged `SIGUSR2` via `SYS_rt_tgsigqueueinfo` to a
    // live thread in our own process; `suspend_signal_handler` checks
    // `SUSPEND_SIG_TAG` so only foreign signals chain to previous handlers.
    unsafe {
        let pid = std::process::id() as libc::pid_t;
        let info = RtSigInfo {
            si_signo: libc::SIGUSR2,
            si_errno: 0,
            si_code: libc::SI_QUEUE,
            _pad0: 0,
            si_pid: pid,
            si_uid: leviak_linux::sys::uid(),
            si_value: SUSPEND_SIG_TAG,
            _pad: [0; 128 - 32],
        };
        libc::syscall(
            libc::SYS_rt_tgsigqueueinfo,
            pid,
            target_tid as libc::c_int,
            libc::SIGUSR2,
            &info as *const RtSigInfo,
        );
    }
}

/// The parked thread watches its slot itself.
pub(super) fn release(_tid: u32) {}

/// What the host calls this thread.
pub(super) fn this_thread() -> usize {
    // SAFETY: `pthread_self` has no preconditions.
    unsafe { libc::pthread_self() as usize }
}

/// Ends the calling thread, which has no frame of ours to go back to.
pub(super) fn exit_thread(code: u32) -> ! {
    // SAFETY: terminates only the calling external thread.
    unsafe { libc::pthread_exit(code as usize as *mut c_void) }
}

/// Shows `name` for the live thread `pthread` in the host's tools.
pub(super) fn name_thread(pthread: usize, _tid: u32, name: &str) {
    // Linux `pthread_setname_np` limits names to 15 bytes + NUL.
    let trunc = &name.as_bytes()[..name.len().min(15)];
    let clean: Vec<u8> = trunc.iter().copied().filter(|&b| b != 0).collect();
    if let Ok(cstr) = CString::new(clean)
        && pthread != 0
    {
        // SAFETY: live pthread and NUL-terminated <= 15-byte string.
        let _ = unsafe { libc::pthread_setname_np(pthread as libc::pthread_t, cstr.as_ptr()) };
    }
}

const MEMBARRIER_CMD_PRIVATE_EXPEDITED: libc::c_int = 1 << 3;
const MEMBARRIER_CMD_REGISTER_PRIVATE_EXPEDITED: libc::c_int = 1 << 4;

static MEMBARRIER_INIT: Once = Once::new();
static MEMBARRIER_SUPPORTED: AtomicBool = AtomicBool::new(false);

pub(super) fn flush_write_buffers() {
    MEMBARRIER_INIT.call_once(|| {
        // SAFETY: `SYS_membarrier` registration takes no pointers.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_membarrier,
                MEMBARRIER_CMD_REGISTER_PRIVATE_EXPEDITED,
                0,
                0,
            )
        };
        if rc == 0 {
            MEMBARRIER_SUPPORTED.store(true, Ordering::Release);
        }
    });
    if MEMBARRIER_SUPPORTED.load(Ordering::Acquire) {
        // SAFETY: private expedited membarrier was successfully registered.
        let rc =
            unsafe { libc::syscall(libc::SYS_membarrier, MEMBARRIER_CMD_PRIVATE_EXPEDITED, 0, 0) };
        if rc == 0 {
            return;
        }
    }
}

/// Bytes of memory in all and free, then both with the swap counted.
pub(super) fn memory() -> Option<(u64, u64, u64, u64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let mut mem_total = None;
    let mut mem_avail = None;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let kib = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kib.saturating_mul(1024);
        match key {
            "MemTotal" => mem_total = Some(bytes),
            "MemAvailable" => mem_avail = Some(bytes),
            "SwapTotal" => swap_total = bytes,
            "SwapFree" => swap_free = bytes,
            _ => {}
        }
    }
    let total = mem_total?;
    let avail = mem_avail.unwrap_or(total);
    Some((
        total,
        avail,
        total.saturating_add(swap_total),
        avail.saturating_add(swap_free),
    ))
}

pub(super) fn cpus() -> usize {
    // SAFETY: `sysconf(_SC_NPROCESSORS_ONLN)` has no preconditions.
    unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as usize
}

pub(super) fn parse_cpu_list(text: &str) -> usize {
    let mut mask = 0usize;
    for part in text.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                for cpu in start..=end.min(usize::BITS as usize - 1) {
                    mask |= 1usize << cpu;
                }
            }
        } else if let Ok(cpu) = part.parse::<usize>()
            && cpu < usize::BITS as usize
        {
            mask |= 1usize << cpu;
        }
    }
    mask
}

pub(super) fn parse_cache_size(text: &str) -> u32 {
    let s = text.trim();
    if let Some(k) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
        k.trim().parse::<u32>().unwrap_or(0).saturating_mul(1024)
    } else if let Some(m) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
        m.trim()
            .parse::<u32>()
            .unwrap_or(0)
            .saturating_mul(1024 * 1024)
    } else {
        s.parse::<u32>().unwrap_or(0)
    }
}

pub(super) fn parse_cache_type(text: &str) -> i32 {
    match text.trim() {
        "Instruction" => CACHE_INSTRUCTION,
        "Data" => CACHE_DATA,
        "Trace" => CACHE_TRACE,
        _ => CACHE_UNIFIED,
    }
}

pub(super) fn probe_host_topology() -> HostTopology {
    let ncpus = online_cpu_count();
    let all_mask = full_cpu_mask(ncpus);
    let mut cores: Vec<usize> = Vec::new();
    let mut packages: Vec<usize> = Vec::new();
    let mut caches: Vec<CacheDesc> = Vec::new();
    let cpus = |list: Option<String>, unknown: usize| {
        list.map(|list| parse_cpu_list(&list) & all_mask)
            .filter(|&mask| mask != 0)
            .unwrap_or(unknown)
    };
    for cpu in 0..ncpus {
        let read = |file: String| {
            std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{cpu}/{file}")).ok()
        };
        let topology = |first: &str, second: &str| {
            read(format!("topology/{first}")).or_else(|| read(format!("topology/{second}")))
        };
        let core = cpus(
            topology("core_cpus_list", "thread_siblings_list"),
            1usize << cpu,
        );
        if !cores.contains(&core) {
            cores.push(core);
        }
        let package = cpus(
            topology("package_cpus_list", "core_siblings_list"),
            all_mask,
        );
        if !packages.contains(&package) {
            packages.push(package);
        }
        for idx in 0..16 {
            let field = |name: &str| read(format!("cache/index{idx}/{name}"));
            let Some(level) = field("level") else {
                break;
            };
            let level = level.trim().parse::<u8>().unwrap_or(0);
            if level == 0 {
                continue;
            }
            let cache = CacheDesc {
                level,
                associativity: field("ways_of_associativity")
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .map_or(0xFF, |ways| ways.min(0xFF) as u8),
                line_size: field("coherency_line_size")
                    .and_then(|s| s.trim().parse::<u16>().ok())
                    .unwrap_or(64),
                size_bytes: field("size").map_or(0, |s| parse_cache_size(&s)),
                cache_type: field("type").map_or(CACHE_UNIFIED, |s| parse_cache_type(&s)),
                mask: cpus(field("shared_cpu_list"), 1usize << cpu),
            };
            let known = caches.iter().any(|c| {
                c.level == level && c.cache_type == cache.cache_type && c.mask == cache.mask
            });
            if !known {
                caches.push(cache);
            }
        }
    }
    if cores.is_empty() {
        cores.extend((0..ncpus).map(|cpu| 1usize << cpu));
    }
    if packages.is_empty() {
        packages.push(all_mask);
    }
    HostTopology {
        ncpus,
        all_mask,
        cores,
        packages,
        caches,
    }
}

/// The tids of this process.
pub(super) fn threads() -> Vec<u32> {
    let mut tids: Vec<u32> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc/self/task") {
        for entry in entries.flatten() {
            if let Ok(tid) = entry.file_name().to_string_lossy().parse::<u32>() {
                tids.push(tid);
            }
        }
    }
    tids
}

fn smt_flag(mask: usize) -> u8 {
    if mask.count_ones() > 1 { LTP_PC_SMT } else { 0 }
}

unsafe fn exchange<T>(at: *mut T, value: T) -> T {
    unsafe {
        let before = at.read_unaligned();
        at.write_unaligned(value);
        before
    }
}

/// # Safety
/// 1232 writable bytes at `context`.
#[inline(never)]
pub(super) unsafe fn capture(context: *mut u8) {
    let mut uc: libc::ucontext_t = unsafe { std::mem::zeroed() };
    unsafe { libc::getcontext(&mut uc) };
    let gregs = &uc.uc_mcontext.gregs;
    // SAFETY: the caller guarantees 1232 writable bytes at `context`.
    unsafe {
        std::ptr::write_bytes(context, 0, 1232);
        let put = |offset: usize, value: u64| {
            (context.add(offset) as *mut u64).write_unaligned(value);
        };
        (context.add(48) as *mut u32).write_unaligned(0x100003);
        put(120, gregs[libc::REG_RAX as usize] as u64);
        put(128, gregs[libc::REG_RCX as usize] as u64);
        put(136, gregs[libc::REG_RDX as usize] as u64);
        put(144, gregs[libc::REG_RBX as usize] as u64);
        put(152, gregs[libc::REG_RSP as usize] as u64);
        put(160, gregs[libc::REG_RBP as usize] as u64);
        put(168, gregs[libc::REG_RSI as usize] as u64);
        put(176, gregs[libc::REG_RDI as usize] as u64);
        for slot in 0..8 {
            put(184 + slot * 8, gregs[libc::REG_R8 as usize + slot] as u64);
        }
        put(248, gregs[libc::REG_RIP as usize] as u64);
    }
}

pub(super) fn executable() -> String {
    std::fs::read_link("/proc/self/exe")
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Runs of accessible memory, in order, and the file each is of.
pub(super) fn memory_regions() -> Vec<(usize, usize, String)> {
    let mut regions = Vec::new();
    let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else {
        return regions;
    };
    for line in maps.lines() {
        let Some((range, rest)) = line.split_once(' ') else {
            continue;
        };
        let Some((start, end)) = range.split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            usize::from_str_radix(start, 16),
            usize::from_str_radix(end, 16),
        ) else {
            continue;
        };
        if rest.contains("---p") {
            continue;
        }
        let path = rest
            .rsplit_once("  ")
            .map(|(_, path)| path.trim().to_string())
            .unwrap_or_default();
        regions.push((start, end, path));
    }
    regions.sort_unstable_by_key(|&(start, _, _)| start);
    regions
}
