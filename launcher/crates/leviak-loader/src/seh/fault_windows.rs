//! The title's faults, from Windows's exception to the title's own handlers.
//!
//! Windows's context and the consumer's own frames are under the rsp that faulted, where the
//! handlers are to run. So the consumer writes the fault to a place of the thread's and sends the
//! thread to `leviak_seh_fault_return`, which copies it to the stack those frames have left, and
//! with it the extended state, which the thread has back by then.

use std::cell::UnsafeCell;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use leviak_linux::fault::{self, KINDS, Kind, Order, Tried};

use super::*;
use crate::fault_context;

const DISPATCH_ROOM: usize = 32 * 1024;

const GAP: usize = 128;

const PAGE: usize = leviak_linux::mem::PAGE;

#[repr(C, align(64))]
pub(crate) struct Fault {
    context: Context,
    record: ExceptionRecord,
    /// The xsave image beside this.
    state: *const u8,
}

/// The bytes `xsave64` writes for everything the system has enabled.
static STATE_BYTES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static RAISED: UnsafeCell<Fault> = const {
        // SAFETY: integers and null pointers, of which zero is one.
        UnsafeCell::new(unsafe { std::mem::zeroed() })
    };
}

pub fn install_signal_handlers() -> Result<()> {
    frames::register();
    stacks::register();
    crate::console_insn::install()?;
    let state = std::arch::x86_64::__cpuid_count(0xd, 0).ebx as usize;
    STATE_BYTES.store(state.next_multiple_of(64), Ordering::Relaxed);
    fault::register(Order::Title, &KINDS, on_fault).map_err(anyhow::Error::msg)
}

pub(crate) fn signal_write(msg: &[u8]) {
    // SAFETY: a plain write of our own bytes.
    unsafe { libc::write(2, msg.as_ptr().cast(), msg.len() as u32) };
}

/// # Safety
/// The router's arguments.
unsafe fn on_fault(fault: &fault::Fault, context: &mut fault_context::Context) -> bool {
    if redirect(fault, context) {
        return true;
    }
    let signal = crate::title_read::hardware_seh_code_to_signal(fault.code);
    // SAFETY: runs in `Order::Title`, after `Dirty`, `Instructions`, and `Watches`.
    let at = (fault.kind == fault::Kind::Access && fault.at != usize::MAX).then_some(fault.at as u64);
    signal.is_some_and(|signal| unsafe {
        crate::title_read::try_recover_guarded_signal(signal as i32, at, context)
    })
}

fn redirect(fault: &fault::Fault, context: &mut fault_context::Context) -> bool {
    if !table::is_title_code(context.rip) {
        return false;
    }
    let Some((low, high)) = crate::teb_peb::teb_stack() else {
        return false;
    };
    let rsp = context.rsp as usize;
    let room = GAP + STATE_BYTES.load(Ordering::Relaxed) + size_of::<Fault>() + DISPATCH_ROOM;
    // The stack's end is kept for a thread that has used up the rest.
    let kept = low + fault::ALTERNATE_STACK + 2 * PAGE;
    let Some(bottom) = rsp.checked_sub(room).filter(|&at| at >= kept && rsp <= high) else {
        return false;
    };
    touch(bottom);
    RAISED.with(|raised| {
        // SAFETY: this thread's own, read again only by `leviak_seh_fault_return`, before
        // anything else of the title's runs.
        let raised = unsafe { &mut *raised.get() };
        const { assert!(size_of::<Context>() == size_of::<fault_context::Context>()) };
        // SAFETY: both are Windows's `CONTEXT`.
        raised.context =
            unsafe { (context as *const fault_context::Context).cast::<Context>().read() };
        raised.context.flags = CONTEXT_FULL_SEGMENTS;
        raised.record = record_of(fault, raised.context.rip as usize);
        context.rdi = raised as *const Fault as u64;
    });
    context.rsp = (rsp - GAP) as u64;
    context.rip = leviak_seh_fault_return as *const () as u64;
    // No single step, and strings upward.
    context.eflags &= !0x500;
    true
}

/// Has Windows grow the stack down to `bottom`, a page at a time, as it must: the copy there may
/// not fault.
fn touch(bottom: usize) {
    let here = 0u8;
    let mut at = &raw const here as usize;
    while at > bottom {
        // SAFETY: this thread's stack, above the end it keeps.
        unsafe { (at as *const u8).read_volatile() };
        at = at.saturating_sub(PAGE);
    }
    // SAFETY: as above.
    unsafe { (bottom as *const u8).read_volatile() };
}

fn record_of(fault: &fault::Fault, rip: usize) -> ExceptionRecord {
    let tried = match fault.tried {
        Tried::Read => 0,
        Tried::Write => 1,
        Tried::Run => 8,
    };
    let code = fault.code;
    match code {
        EXCEPTION_ACCESS_VIOLATION => ExceptionRecord::new(code, 0, rip, &[tried, fault.at]),
        EXCEPTION_IN_PAGE_ERROR => {
            ExceptionRecord::new(code, 0, rip, &[tried, fault.at, code as usize])
        }
        _ if fault.kind == Kind::Breakpoint => ExceptionRecord::new(code, 0, rip, &[0]),
        _ => ExceptionRecord::new(code, 0, rip, &[]),
    }
}

core::arch::global_asm!(
    ".text",
    ".globl leviak_seh_fault_return",
    // rdi = the thread's `RAISED`, rsp = free stack; every register is saved there.
    "leviak_seh_fault_return:",
    "sub rsp, [rip + {state_bytes}]",
    "and rsp, -64",
    "mov r12, rsp",
    "mov rsi, rdi",
    // The image's header, which `xsave64` leaves as it finds it in part.
    "lea rdi, [r12 + 512]",
    "mov ecx, 8",
    "xor eax, eax",
    "rep stosq",
    "mov eax, -1",
    "mov edx, -1",
    "xsave64 [r12]",
    "sub rsp, {fault_bytes}",
    "mov rdi, rsp",
    "mov ecx, {fault_bytes} / 8",
    "rep movsq",
    "mov [rsp + {state}], r12",
    "mov rdi, rsp",
    "jmp leviak_seh_fault_entry",
    state_bytes = sym STATE_BYTES,
    fault_bytes = const size_of::<Fault>(),
    state = const offset_of!(Fault, state),
);

unsafe extern "sysv64" {
    fn leviak_seh_fault_return();
}

/// # Safety
/// Called by [`frames`]'s fault entry with the fault [`redirect`] wrote.
pub(crate) unsafe extern "sysv64" fn dispatch_fault(fault: *mut Fault) -> ! {
    // SAFETY: the caller's contract; the fault's context, on this thread's stack.
    unsafe {
        let fault = &mut *fault;
        dispatch::dispatch(&mut fault.record, &mut fault.context, Some((fault.state, true)))
    }
}

const _: () = {
    assert!(offset_of!(Fault, context) == 0);
    assert!(size_of::<FloatSave>() == 512);
};
