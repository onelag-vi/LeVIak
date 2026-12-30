//! The registers of a thread stopped by a fault, by the numbers x86 gives them.

use libc::c_int;

pub use libc::ucontext_t as Context;

const REGISTERS: [c_int; 16] = [
    libc::REG_RAX,
    libc::REG_RCX,
    libc::REG_RDX,
    libc::REG_RBX,
    libc::REG_RSP,
    libc::REG_RBP,
    libc::REG_RSI,
    libc::REG_RDI,
    libc::REG_R8,
    libc::REG_R9,
    libc::REG_R10,
    libc::REG_R11,
    libc::REG_R12,
    libc::REG_R13,
    libc::REG_R14,
    libc::REG_R15,
];

pub fn gpr(context: &Context, n: usize) -> u64 {
    context.uc_mcontext.gregs[REGISTERS[n & 15] as usize] as u64
}

pub fn set_gpr(context: &mut Context, n: usize, value: u64) {
    context.uc_mcontext.gregs[REGISTERS[n & 15] as usize] = value as i64;
}

pub fn rip(context: &Context) -> u64 {
    context.uc_mcontext.gregs[libc::REG_RIP as usize] as u64
}

pub fn set_rip(context: &mut Context, value: u64) {
    context.uc_mcontext.gregs[libc::REG_RIP as usize] = value as i64;
}

/// Keeps the flags in `keep` and sets those in `set`.
pub fn change_flags(context: &mut Context, keep: u64, set: u64) {
    let flags = &mut context.uc_mcontext.gregs[libc::REG_EFL as usize];
    *flags = (*flags & keep as i64) | set as i64;
}

/// The low 128 bits of vector register `n`, low half first.
pub fn xmm(context: &Context, n: usize) -> Option<[u64; 2]> {
    let fp = context.uc_mcontext.fpregs;
    if fp.is_null() {
        return None;
    }
    // SAFETY: the kernel's fxsave state in the signal frame.
    let e = unsafe { &(*fp)._xmm }[n & 15].element;
    Some([0, 2].map(|i| u64::from(e[i]) | (u64::from(e[i + 1]) << 32)))
}

pub fn set_xmm(context: &mut Context, n: usize, value: [u64; 2]) {
    let fp = context.uc_mcontext.fpregs;
    if !fp.is_null() {
        let [low, high] = value;
        // SAFETY: as in `xmm`.
        unsafe { &mut (*fp)._xmm }[n & 15].element =
            [low as u32, (low >> 32) as u32, high as u32, (high >> 32) as u32];
    }
}

/// The address a page fault was at; `None` after any other fault, which leaves an earlier one's in CR2.
pub fn fault_address(context: &Context) -> Option<u64> {
    const PAGE_FAULT: i64 = 14;
    let g = &context.uc_mcontext.gregs;
    (g[libc::REG_TRAPNO as usize] == PAGE_FAULT).then(|| g[libc::REG_CR2 as usize] as u64)
}
