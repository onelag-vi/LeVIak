//! Signal-safe hardware fault guard for `MemoryExtApi::run_guarded`.
//!
//! Catches synchronous `SIGSEGV`, `SIGBUS`, `SIGILL`, and `SIGFPE` via
//! `leviak_linux::fault::register(Order::ModGuard, ...)` and recovers via a SysV AMD64
//! callee-saved register save/restore landing stub.

use std::cell::Cell;
use std::mem::offset_of;
use std::sync::OnceLock;

use leviak_linux::fault::{self, Order};
use leviak_loader::title_read::{GuardedFault, call_win64_guarded_at};
use leviak_mod::hooks::GuardedFn;

use leviak_loader::fault_context::{self, Context};

/// Saved SysV AMD64 callee-saved state for fault recovery.
/// Offsets: rbx 0x00, rbp 0x08, r12 0x10, r13 0x18, r14 0x20, r15 0x28, rsp 0x30, rip 0x38, mxcsr 0x40.
#[repr(C, align(16))]
struct JmpBuf {
    regs: [u64; 8],
    mxcsr: u32,
    faulted: u32,
    signal: u32,
    _pad: u32,
    rip: usize,
}

impl JmpBuf {
    fn new() -> Self {
        Self {
            regs: [0; 8],
            mxcsr: 0x1F80,
            faulted: 0,
            signal: 0,
            _pad: 0,
            rip: 0,
        }
    }
}

const _: () = {
    assert!(offset_of!(JmpBuf, regs) == 0x00);
    assert!(offset_of!(JmpBuf, mxcsr) == 0x40);
    assert!(offset_of!(JmpBuf, faulted) == 0x44);
};

thread_local! {
    static ACTIVE: Cell<*mut JmpBuf> = const { Cell::new(std::ptr::null_mut()) };
}

struct Restore(*mut JmpBuf);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

pub(crate) unsafe fn call_title(address: usize, args: &[u64; 8]) -> Result<u64, GuardedFault> {
    let _restore = Restore(ACTIVE.replace(std::ptr::null_mut()));
    unsafe { call_win64_guarded_at(address, args) }
}

core::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".globl leviak_mod_guard_enter",
    #[cfg(not(windows))]
    ".hidden leviak_mod_guard_enter",
    #[cfg(not(windows))]
    ".type leviak_mod_guard_enter, @function",
    // SysV AMD64: rdi = buf, rsi = func, rdx = arg
    "leviak_mod_guard_enter:",
    "mov [rdi + 0x00], rbx",
    "mov [rdi + 0x08], rbp",
    "mov [rdi + 0x10], r12",
    "mov [rdi + 0x18], r13",
    "mov [rdi + 0x20], r14",
    "mov [rdi + 0x28], r15",
    "lea rax, [rsp + 8]",
    "mov [rdi + 0x30], rax",
    "mov rax, [rsp]",
    "mov [rdi + 0x38], rax",
    "stmxcsr dword ptr [rdi + 0x40]",
    "mov rdi, rdx",
    "jmp rsi",
    #[cfg(not(windows))]
    ".size leviak_mod_guard_enter, . - leviak_mod_guard_enter",

    ".p2align 4",
    ".globl leviak_mod_guard_land",
    #[cfg(not(windows))]
    ".hidden leviak_mod_guard_land",
    #[cfg(not(windows))]
    ".type leviak_mod_guard_land, @function",
    // Entered via ucontext redirect with rdi = buf.
    "leviak_mod_guard_land:",
    "mov rbx, [rdi + 0x00]",
    "mov rbp, [rdi + 0x08]",
    "mov r12, [rdi + 0x10]",
    "mov r13, [rdi + 0x18]",
    "mov r14, [rdi + 0x20]",
    "mov r15, [rdi + 0x28]",
    "mov rsp, [rdi + 0x30]",
    "ldmxcsr dword ptr [rdi + 0x40]",
    "mov rax, [rdi + 0x38]",
    "jmp rax",
    #[cfg(not(windows))]
    ".size leviak_mod_guard_land, . - leviak_mod_guard_land",
);

unsafe extern "sysv64" {
    fn leviak_mod_guard_enter(buf: *mut JmpBuf, func: Entry, arg: usize);
    fn leviak_mod_guard_land();
}

type Entry = unsafe extern "sysv64" fn(usize);

/// Calls a mod's function the way mods are built, whatever the stub's own convention.
///
/// # Safety
/// `call` is the address of a live pair whose function may be called with its argument.
unsafe extern "sysv64" fn call(call: usize) {
    // SAFETY: the caller's contract.
    unsafe {
        let (func, arg) = *(call as *const (GuardedFn, usize));
        func(arg);
    }
}

#[cfg(not(windows))]
unsafe fn on_signal(sig: libc::c_int, _info: &libc::siginfo_t, uc: &mut Context) -> bool {
    land(sig as u32, uc)
}

#[cfg(windows)]
unsafe fn on_signal(fault: &fault::Fault, uc: &mut Context) -> bool {
    leviak_loader::title_read::hardware_seh_code_to_signal(fault.code).is_some_and(|sig| land(sig, uc))
}

fn land(signal: u32, uc: &mut Context) -> bool {
    let Ok(buf) = ACTIVE.try_with(Cell::get) else {
        return false;
    };
    if buf.is_null() {
        return false;
    }
    leviak_linux::crash::external::mod_fault();

    // SAFETY: `buf` points to this thread's live stack `JmpBuf`.
    unsafe {
        (*buf).faulted = 1;
        (*buf).signal = signal;
        (*buf).rip = fault_context::rip(uc) as usize;
    }
    fault_context::change_flags(uc, !0x0400, 0); // clear DF
    fault_context::set_gpr(uc, leviak_loader::seh::RDI, buf as u64);
    fault_context::set_rip(uc, leviak_mod_guard_land as *const () as u64);
    true
}

fn ensure_installed() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let _ = fault::install();
        #[cfg(windows)]
        let kinds = [fault::Kind::Access, fault::Kind::Illegal, fault::Kind::Arithmetic];
        #[cfg(not(windows))]
        let kinds = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE];
        fault::register(Order::ModGuard, &kinds, on_signal)
            .inspect_err(|why| tracing::error!(%why, "mods: cannot guard callbacks"))
            .is_ok()
    })
}

/// Executes `func(arg)` under the host's `Order::ModGuard` hardware fault handler.
///
/// Returns `Ok(())` on normal return or `Err((signal, fault_rip))` if a synchronous fault occurred.
///
/// # Safety
/// `func` must not unwind across the C ABI boundary and must be valid to call with `arg`.
pub(crate) unsafe fn run_guarded(func: GuardedFn, arg: usize) -> Result<(), (u32, usize)> {
    if !ensure_installed() {
        return Err((0, 0));
    }
    let mut buf = JmpBuf::new();
    let restore = Restore(ACTIVE.replace(&raw mut buf));
    // SAFETY: `buf` stays pinned on this thread's stack until `leviak_mod_guard_enter` returns
    // (either normally or via `leviak_mod_guard_land`).
    unsafe {
        let pair = (func, arg);
        leviak_mod_guard_enter(&raw mut buf, call, &raw const pair as usize);
    }
    drop(restore);
    if buf.faulted != 0 {
        Err((buf.signal, buf.rip))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn write_value(arg: usize) {
        let out = unsafe { &mut *(arg as *mut u64) };
        *out = 0xCAFE_BABE;
    }

    unsafe extern "C" fn null_deref(_arg: usize) {
        let p: *const u8 = std::ptr::null();
        let _ = unsafe { std::ptr::read_volatile(p) };
    }

    unsafe extern "C" fn nested_outer(arg: usize) {
        let out = unsafe { &mut *(arg as *mut (bool, u32)) };
        let inner = unsafe { run_guarded(null_deref, 0) };
        match inner {
            Err((sig, rip)) => {
                *out = (rip != 0, sig);
            }
            Ok(()) => {
                *out = (false, 0);
            }
        }
    }

    #[test]
    fn run_guarded_returns_ok_catches_sigsegv_and_supports_nesting() {
        let mut val = 0u64;
        assert_eq!(
            unsafe { run_guarded(write_value, &raw mut val as usize) },
            Ok(())
        );
        assert_eq!(val, 0xCAFE_BABE);

        let err = unsafe { run_guarded(null_deref, 0) }.unwrap_err();
        assert_eq!(err.0, libc::SIGSEGV as u32);
        assert_ne!(err.1, 0, "faulting RIP must be recorded");

        let mut nested = (false, 0u32);
        assert_eq!(
            unsafe { run_guarded(nested_outer, &raw mut nested as usize) },
            Ok(())
        );
        assert_eq!(nested, (true, libc::SIGSEGV as u32));
    }
}
