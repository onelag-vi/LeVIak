//! A draw of the title's whose pass has no pipeline (build b99f876b), left out instead of ending the game. On by default,
//! `LEVIAK_PC_EMPTY_DRAWS=0` leaves the crash.
//!
//! The title draws a mesh pass by pass (`+0x4e7e620`): it takes the pass's pipeline from its effect's list and compares it with the bound one, to
//! see what has to be set again. Whether there is one at all it looks at for the bound one alone. An empty place in the list ended the game there
//! (`+0x4e7e9a4`, read of 0x30: our issue 741), or, with none bound either, where the draw begins (`+0x33d53`, read of 0x79: issue 738, the same
//! player and the same way there). Why the place was empty is not known. The first goes on with the next pass, as after any other; the second gives
//! the answer the title has there for a pipeline that is not compiled yet: nothing was drawn.
//!
//! Another object that may be missing: what moves a body (`+0x2021010`) adds a number of it to a height as its last step, and takes it from what the
//! object has at `+0x928` without a look whether there is anything (`+0x2021665`, read of 0x28: our issues 848 and 850). The title does look there
//! elsewhere (`+0x202bedf`). Why it is missing is not known. Nought is added then: for that moment the body may stand a little too high or too low.
use crate::script_null::read;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

/// `mov r11, [r8 + 0x30] ; test r11, r11`: the next pass's pipeline read.
const COMPARED: (usize, [u8; 7]) = (0x4e7_e9a4, [0x4d, 0x8b, 0x58, 0x30, 0x4d, 0x85, 0xdb]);
/// `mov [rsp + 0x20], rdi`: a register put away on the way to that.
const PUT_AWAY: (usize, [u8; 5]) = (0x4e7_e987, [0x48, 0x89, 0x7c, 0x24, 0x20]);
/// `inc r13 ; mov qword [rdx + 0x12748], 0 ; cmp r15d, r13d`: on to the next pass. (`al` says there that the thread's own data is ready.)
const NEXT: (usize, [u8; 17]) = (0x4e7_e8c7, [0x49, 0xff, 0xc5, 0x48, 0xc7, 0x82, 0x48, 0x27, 1, 0, 0, 0, 0, 0, 0x45, 0x39, 0xef]);
/// `mov al, [rsi + 0x79] ; cmp [rbx + 0x1237d], al`: the bound pipeline read as a draw begins.
const BOUND: (usize, [u8; 9]) = (0x3_3d53, [0x8a, 0x46, 0x79, 0x38, 0x83, 0x7d, 0x23, 1, 0]);
/// `add rsp, 0x48 ; pop rbx ; ...`: the end of that function, its answer in `eax`.
const END: (usize, [u8; 8]) = (0x3_444c, [0x48, 0x83, 0xc4, 0x48, 0x5b, 0x5d, 0x5f, 0x5e]);

/// `mov rax, [rax + 0x928] ; vfmsub213ss xmm1, xmm6, xmm0 ; vaddss xmm0, xmm1, [rax + 0x28]`: the number added to a height. Whoever calls this
/// function (`+0x3408583`, `+0x340879d`) has no use for `rax`, nor has the rest of it.
const ADDED: (usize, [u8; 17]) = (0x202_1659, [0x48, 0x8b, 0x80, 0x28, 9, 0, 0, 0xc4, 0xe2, 0x49, 0xab, 0xc8, 0xc5, 0xf2, 0x58, 0x40, 0x28]);
/// The last of those three, which reads the number.
const ADDS: usize = ADDED.0 + 12;
/// What it reads instead.
static NOUGHTS: [u64; 8] = [0; 8];

/// Where the title is mapped; nought: such a draw is left to crash.
static TITLE: AtomicUsize = AtomicUsize::new(0);
/// Where the title adds that number to a height; nought: without its object that is left to crash.
static ADDING: AtomicUsize = AtomicUsize::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static NOTHING_ADDED: AtomicU64 = AtomicU64::new(0);

/// Has such draws left out, and such heights worked out, in the title mapped at `base`, the build these places are of: whether it does each.
pub fn leave_out_empty_draws(base: usize) -> [bool; 2] {
    let wanted = std::env::var_os("LEVIAK_PC_EMPTY_DRAWS").is_none_or(|v| v != "0");
    let on = if wanted && base != 0 { known(base) } else { [false; 2] };
    TITLE.store(if on[0] { base } else { 0 }, Relaxed);
    ADDING.store(if on[1] { base + ADDS } else { 0 }, Relaxed);
    on
}

/// Whether the steps of the draws are there, and those of the height. (Each by itself: the mods are in by now, and one that changed the code of
/// either takes nothing from the other.)
fn known(base: usize) -> [bool; 2] {
    fn there<const N: usize>(base: usize, (at, bytes): (usize, [u8; N])) -> bool {
        read(base + at) == Some(bytes)
    }
    [there(base, COMPARED) && there(base, PUT_AWAY) && there(base, NEXT) && there(base, BOUND) && there(base, END), there(base, ADDED)]
}

/// Leaves such a draw out, or adds nought to such a height, and lets the thread go on: whether it did.
pub(crate) fn recover(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || record.NumberParameters != 2 {
        return false;
    }
    let access = &record.ExceptionInformation[..2];
    let (base, adds) = (TITLE.load(Relaxed), ADDING.load(Relaxed));
    if adds != 0 && add_nought(adds, access, ctx) {
        let n = NOTHING_ADDED.fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!("a body's height is worked out without an object that is missing ({n} so far; LEVIAK_PC_EMPTY_DRAWS=0 leaves the crash)");
        }
        return true;
    }
    if base == 0 || !recover_at(base, access, ctx) {
        return false;
    }
    let n = LEFT_OUT.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("a draw of the title's without a pipeline is left out ({n} so far; LEVIAK_PC_EMPTY_DRAWS=0 leaves the crash)");
    }
    true
}

fn recover_at(base: usize, access: &[usize], ctx: &mut CONTEXT) -> bool {
    match (ctx.Rip as usize).wrapping_sub(base) {
        at if at == COMPARED.0 && access == [0, 0x30] && ctx.R8 == 0 => {
            let Some(rdi) = read(ctx.Rsp as usize + 0x20) else { return false };
            ctx.Rdi = u64::from_le_bytes(rdi);
            ctx.Rax = 1;
            ctx.Rip = (base + NEXT.0) as u64;
            true
        }
        at if at == BOUND.0 && access == [0, 0x79] && ctx.Rsi == 0 => {
            ctx.Rax = 0;
            ctx.Rip = (base + END.0) as u64;
            true
        }
        _ => false,
    }
}

/// The step at `adds` that found no object is done again, with noughts to read.
fn add_nought(adds: usize, access: &[usize], ctx: &mut CONTEXT) -> bool {
    let missing = ctx.Rip as usize == adds && access == [0, 0x28] && ctx.Rax == 0;
    if missing {
        ctx.Rax = NOUGHTS.as_ptr().expose_provenance() as u64;
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draw_without_a_pipeline_is_left_out_and_nothing_else() {
        let stack = [0u64, 0, 0, 0, 0x1234, 0];
        // SAFETY: plain numbers.
        let new = || unsafe { std::mem::zeroed::<CONTEXT>() };
        let base = 0x1_0000;
        let mut ctx = CONTEXT { Rip: (base + COMPARED.0) as u64, Rsp: stack.as_ptr() as u64, Rax: 9, Rdi: 7, R13: 2, ..new() };
        assert!(!recover_at(base, &[1, 0x30], &mut ctx) && !recover_at(base, &[0, 0x38], &mut ctx));
        ctx.R8 = 8;
        assert!(!recover_at(base, &[0, 0x30], &mut ctx));
        ctx.R8 = 0;
        assert!(recover_at(base, &[0, 0x30], &mut ctx));
        assert_eq!((ctx.Rip as usize, ctx.Rdi, ctx.Rax, ctx.R13), (base + NEXT.0, 0x1234, 1, 2));
        let mut ctx = CONTEXT { Rip: (base + BOUND.0) as u64, Rax: 5, Rsi: 1, ..new() };
        assert!(!recover_at(base, &[0, 0x79], &mut ctx));
        ctx.Rsi = 0;
        assert!(recover_at(base, &[0, 0x79], &mut ctx));
        assert_eq!((ctx.Rip as usize, ctx.Rax), (base + END.0, 0));
        ctx.Rip = 0x5555;
        assert!(!recover_at(base, &[0, 0x79], &mut ctx));
    }

    #[test]
    fn a_height_without_its_object_has_nought_added_and_nothing_else_does() {
        // SAFETY: plain numbers.
        let new = || unsafe { std::mem::zeroed::<CONTEXT>() };
        let base = 0x1_0000;
        let adds = base + ADDS;
        let mut ctx = CONTEXT { Rip: adds as u64, Rax: 8, Rcx: 3, Rsi: 4, ..new() };
        assert!(!add_nought(adds, &[0, 0x28], &mut ctx));
        ctx.Rax = 0;
        assert!(!add_nought(adds, &[1, 0x28], &mut ctx) && !add_nought(adds, &[8, 0x28], &mut ctx) && !add_nought(adds, &[0, 0x30], &mut ctx));
        for at in [ADDED.0, ADDS - 1, ADDS + 5, 0x202_6fde] {
            let mut ctx = CONTEXT { Rip: (base + at) as u64, ..new() };
            assert!(!add_nought(adds, &[0, 0x28], &mut ctx));
        }
        assert_eq!((ctx.Rax, ctx.Rip as usize), (0, adds));
        assert!(add_nought(adds, &[0, 0x28], &mut ctx));
        // The same step again, with a number there to read.
        assert_eq!((ctx.Rip as usize, ctx.Rcx, ctx.Rsi), (adds, 3, 4));
        assert_eq!(read(ctx.Rax as usize + 0x28), Some(0f32.to_le_bytes()));
    }

    /// The title's own three steps, run with an object that has nothing at `+0x928` and with one that has.
    #[test]
    fn the_steps_of_the_title_go_on_without_the_object() {
        use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS, RemoveVectoredExceptionHandler};
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        if !(std::arch::is_x86_feature_detected!("avx") && std::arch::is_x86_feature_detected!("fma")) {
            return;
        }
        unsafe extern "system" fn goes_on(info: *mut EXCEPTION_POINTERS) -> i32 {
            // SAFETY: the system passes valid exception pointers.
            if unsafe { recover(&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) } { -1 } else { 0 }
        }
        // `sub rsp, 24 ; movups [rsp], xmm6 ; movaps xmm6, xmm2 ; mov rax, r9`, those steps, `movups xmm6, [rsp] ; add rsp, 24 ; ret`.
        const BEFORE: [u8; 14] = [0x48, 0x83, 0xec, 24, 0x0f, 0x11, 0x34, 0x24, 0x0f, 0x28, 0xf2, 0x4c, 0x89, 0xc8];
        const BEHIND: [u8; 9] = [0x0f, 0x10, 0x34, 0x24, 0x48, 0x83, 0xc4, 24, 0xc3];
        let code = [&BEFORE[..], &ADDED.1, &BEHIND].concat();
        // SAFETY: a page of our own that holds the code above, which keeps to the calling convention; it reads the objects below alone.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            page.copy_from_nonoverlapping(code.as_ptr(), code.len());
            let run: extern "win64" fn(f32, f32, f32, *const usize) -> f32 = std::mem::transmute(page);
            let has = [0f32, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.5, 0.];
            let mut object = vec![0usize; 0x930 / 8];
            object[0x928 / 8] = has.as_ptr().expose_provenance();
            let handler = AddVectoredExceptionHandler(1, Some(goes_on));
            ADDING.store(page as usize + BEFORE.len() + (ADDS - ADDED.0), Relaxed);
            let before = NOTHING_ADDED.load(Relaxed);
            assert_eq!(run(1., 2., 3., object.as_ptr()), 5.5);
            assert_eq!(NOTHING_ADDED.load(Relaxed), before);
            object[0x928 / 8] = 0;
            assert_eq!([run(1., 2., 3., object.as_ptr()), run(4., 2., 3., object.as_ptr())], [5., 2.]);
            assert_eq!(NOTHING_ADDED.load(Relaxed), before + 2);
            ADDING.store(0, Relaxed);
            RemoveVectoredExceptionHandler(handler);
        }
    }

    /// The places are the title's: with its program at hand (`LEVIAK_TEST_TITLE`).
    #[test]
    #[ignore = "needs the prepared program of the game"]
    fn the_places_are_in_the_title() {
        let file = std::fs::read(std::env::var_os("LEVIAK_TEST_TITLE").expect("LEVIAK_TEST_TITLE names the program")).unwrap();
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let pe = word(0x3c);
        let (count, options) = (usize::from(file[pe + 6]), usize::from(u16::from_le_bytes([file[pe + 20], file[pe + 21]])));
        let mut image = vec![0u8; 0x500_0000];
        for s in (0..count).map(|n| pe + 24 + options + 40 * n) {
            let (at, size, from) = (word(s + 12), word(s + 16), word(s + 20));
            if at < image.len() {
                let size = size.min(image.len() - at);
                image[at..at + size].copy_from_slice(&file[from..from + size]);
            }
        }
        assert_eq!(known(image.as_ptr() as usize), [true; 2]);
        // Code that a mod changed is left alone, and only that.
        for (at, left) in [(BOUND.0, [false, true]), (NEXT.0 + 16, [false, true]), (ADDED.0, [true, false]), (ADDS + 4, [true, false])] {
            image[at] ^= 1;
            assert_eq!(known(image.as_ptr() as usize), left, "{at:#x}");
            image[at] ^= 1;
        }
    }
}
