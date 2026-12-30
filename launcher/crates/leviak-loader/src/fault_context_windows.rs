//! As `fault_context.rs`, over Windows's `CONTEXT`.

pub use leviak_linux::fault::Context;

fn register(context: &mut Context, n: usize) -> &mut u64 {
    match n & 15 {
        0 => &mut context.rax,
        1 => &mut context.rcx,
        2 => &mut context.rdx,
        3 => &mut context.rbx,
        4 => &mut context.rsp,
        5 => &mut context.rbp,
        6 => &mut context.rsi,
        7 => &mut context.rdi,
        8 => &mut context.r8,
        9 => &mut context.r9,
        10 => &mut context.r10,
        11 => &mut context.r11,
        12 => &mut context.r12,
        13 => &mut context.r13,
        14 => &mut context.r14,
        _ => &mut context.r15,
    }
}

pub fn gprs(context: &Context) -> [u64; 16] {
    let c = context;
    [
        c.rax, c.rcx, c.rdx, c.rbx, c.rsp, c.rbp, c.rsi, c.rdi, c.r8, c.r9, c.r10, c.r11, c.r12,
        c.r13, c.r14, c.r15,
    ]
}

pub fn gpr(context: &Context, n: usize) -> u64 {
    gprs(context)[n & 15]
}

pub fn set_gpr(context: &mut Context, n: usize, value: u64) {
    *register(context, n) = value;
}

pub fn rip(context: &Context) -> u64 {
    context.rip
}

pub fn set_rip(context: &mut Context, value: u64) {
    context.rip = value;
}

pub fn change_flags(context: &mut Context, keep: u64, set: u64) {
    context.eflags = (context.eflags & keep as u32) | set as u32;
}

pub fn xmm(context: &Context, n: usize) -> Option<[u64; 2]> {
    let value = context.xmm[n & 15];
    Some([value as u64, (value >> 64) as u64])
}

pub fn set_xmm(context: &mut Context, n: usize, value: [u64; 2]) {
    context.xmm[n & 15] = u128::from(value[0]) | (u128::from(value[1]) << 64);
}
