//! Walks a copied stack by the unwind data every Windows image carries, and by that of
//! [`Foreign`] for code Windows did not load.

use std::ffi::c_void;
use std::sync::OnceLock;

use crate::fault;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut c_void) -> *const Function;
    fn RtlCaptureContext(context: *mut fault::Context);
    fn GetModuleHandleExW(flags: u32, at: *const c_void, module: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, len: u32) -> u32;
}

/// A thread's integer registers in machine order (rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi,
/// r8..r15), and rip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registers {
    pub gpr: [u64; 16],
    pub rip: u64,
}

pub const RSP: usize = 4;
pub const RBP: usize = 5;

impl Registers {
    pub fn rsp(&self) -> u64 {
        self.gpr[RSP]
    }

    pub fn from_context(c: &fault::Context) -> Self {
        Self {
            gpr: [
                c.rax, c.rcx, c.rdx, c.rbx, c.rsp, c.rbp, c.rsi, c.rdi, c.r8, c.r9, c.r10, c.r11,
                c.r12, c.r13, c.r14, c.r15,
            ],
            rip: c.rip,
        }
    }
}

/// The calling thread's own stack, above `low`.
struct Own {
    low: u64,
    high: u64,
}

impl Stack for Own {
    fn read(&self, at: u64) -> Option<u64> {
        let inside = at >= self.low && at.checked_add(8)? <= self.high;
        // SAFETY: in use by this thread's own frames.
        inside.then(|| unsafe { (at as *const u64).read_unaligned() })
    }
}

/// The calling thread's registers in the nearest of its frames whose code `wanted` answers for,
/// walked by the unwind data of loaded images only.
#[inline(never)]
pub fn own(wanted: impl Fn(u64) -> bool) -> Option<Registers> {
    let mut context = fault::Context::new(fault::Context::FULL);
    // SAFETY: a context of our own to fill in.
    unsafe { RtlCaptureContext(&mut context) };
    let mut regs = Registers::from_context(&context);
    let stack = Own { low: regs.rsp(), high: super::stack_bounds().1 as u64 };
    let objects = Objects::load();
    while regs.rip != 0 {
        if wanted(regs.rip) {
            return Some(regs);
        }
        let below = regs.rsp();
        objects.step(&mut regs, &stack).ok()?;
        if regs.rsp() <= below {
            return None;
        }
    }
    None
}

pub trait Stack {
    fn read(&self, at: u64) -> Option<u64>;
}

pub struct Copied<'a> {
    pub base: u64,
    pub bytes: &'a [u8],
}

impl Stack for Copied<'_> {
    fn read(&self, at: u64) -> Option<u64> {
        let at = usize::try_from(at.checked_sub(self.base)?).ok()?;
        let word = self.bytes.get(at..at.checked_add(8)?)?;
        Some(u64::from_le_bytes(word.try_into().ok()?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Stepped,
    NotMine,
    End(&'static str),
}

pub struct Foreign {
    pub step: fn(&mut Registers, &dyn Stack) -> Step,
    pub name: fn(u64) -> Option<String>,
}

static FOREIGN: OnceLock<&'static Foreign> = OnceLock::new();

pub fn set_foreign(foreign: &'static Foreign) {
    let _ = FOREIGN.set(foreign);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Registers,
    /// By the unwind data of an image of Windows's.
    Cfi,
    Foreign,
    FramePointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub pc: u64,
    pub how: How,
}

#[derive(Debug)]
pub struct Walk {
    pub frames: Vec<Frame>,
    pub end: Option<&'static str>,
}

const FRAMES: usize = 64;

/// `RUNTIME_FUNCTION`: offsets into its image.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Function {
    begin: u32,
    end: u32,
    info: u32,
}

/// The images Windows has loaded. It keeps their tables itself.
pub struct Objects(());

enum Fail {
    Cut,
    NoData,
}

/// The module that holds `pc` and where it starts.
fn module(pc: u64) -> Option<(String, u64)> {
    const BY_ADDRESS_UNCOUNTED: u32 = 4 | 2;
    let mut module = std::ptr::null_mut();
    // SAFETY: any address may be asked about; `module` is a valid out-pointer.
    if unsafe { GetModuleHandleExW(BY_ADDRESS_UNCOUNTED, pc as *const c_void, &mut module) } == 0 {
        return None;
    }
    let mut name = [0u16; 512];
    // SAFETY: `name` holds the length given.
    let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
    let name = String::from_utf16_lossy(&name[..len as usize]);
    Some((name.rsplit('\\').next().unwrap_or(&name).to_owned(), module as u64))
}

fn image<const N: usize>(at: u64) -> Result<[u8; N], Fail> {
    let mut out = [0; N];
    if fault::read(at as usize, &mut out) { Ok(out) } else { Err(Fail::NoData) }
}

fn pop(regs: &mut Registers, stack: &dyn Stack) -> Result<u64, Fail> {
    let value = stack.read(regs.gpr[RSP]).ok_or(Fail::Cut)?;
    regs.gpr[RSP] = regs.gpr[RSP].wrapping_add(8);
    Ok(value)
}

const CHAINED: u8 = 4;
/// An image's chain of unwind data is one or two long.
const CHAIN: usize = 32;

/// Undoes the prologue of `function`. A pc in an epilogue, which only a thread's first frame can
/// have, is taken for one in the body.
fn undo(
    regs: &mut Registers,
    stack: &dyn Stack,
    base: u64,
    mut function: Function,
) -> Result<(), Fail> {
    let mut into = regs.rip.wrapping_sub(base + u64::from(function.begin));
    for _ in 0..CHAIN {
        let info = base + u64::from(function.info);
        let [version, _, count, frame] = image(info)?;
        let mut codes = [0u16; 256];
        for (at, code) in codes.iter_mut().enumerate().take(usize::from(count)) {
            *code = u16::from_le_bytes(image(info + 4 + 2 * at as u64)?);
        }
        let op = |code: u16| (code >> 8 & 15, usize::from(code >> 12), u64::from(code & 0xff));
        let framed = frame & 15 != 0
            && codes[..usize::from(count)].iter().any(|&c| op(c).0 == 3 && op(c).2 <= into);
        let from = match framed {
            true => regs.gpr[usize::from(frame & 15)].wrapping_sub(u64::from(frame >> 4) * 16),
            false => regs.gpr[RSP],
        };
        let mut at = 0;
        while at < usize::from(count) {
            let (what, register, offset) = op(codes[at]);
            let near = u64::from(codes[(at + 1) & 255]);
            let far = near | u64::from(codes[(at + 2) & 255]) << 16;
            at += match (what, register) {
                (0 | 2 | 3 | 10, _) => 1,
                (1, 0) | (4 | 8, _) => 2,
                (1 | 5 | 9, _) => 3,
                // Where the epilogues are.
                (6, _) if version & 7 == 2 => 1,
                _ => return Err(Fail::NoData),
            };
            if offset > into {
                continue;
            }
            let rsp = regs.gpr[RSP];
            match what {
                0 => regs.gpr[register] = pop(regs, stack)?,
                1 if register == 0 => regs.gpr[RSP] = rsp.wrapping_add(near * 8),
                1 => regs.gpr[RSP] = rsp.wrapping_add(far),
                2 => regs.gpr[RSP] = rsp.wrapping_add(register as u64 * 8 + 8),
                3 => regs.gpr[RSP] = from,
                4 => regs.gpr[register] = stack.read(from.wrapping_add(near * 8)).ok_or(Fail::Cut)?,
                5 => regs.gpr[register] = stack.read(from.wrapping_add(far)).ok_or(Fail::Cut)?,
                10 => {
                    let frame = rsp.wrapping_add(register as u64 * 8);
                    regs.rip = stack.read(frame).ok_or(Fail::Cut)?;
                    regs.gpr[RSP] = stack.read(frame.wrapping_add(24)).ok_or(Fail::Cut)?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if version >> 3 & CHAINED == 0 {
            regs.rip = pop(regs, stack)?;
            return Ok(());
        }
        let next = info + 4 + 2 * u64::from(count).next_multiple_of(2);
        let word = |bytes: [u8; 12], at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let bytes = image(next)?;
        function = Function { begin: word(bytes, 0), end: word(bytes, 4), info: word(bytes, 8) };
        // All of what it is chained to has run.
        into = u64::MAX;
    }
    Err(Fail::NoData)
}

impl Objects {
    pub fn load() -> Self {
        Self(())
    }

    pub fn name(&self, pc: u64, lookup: u64) -> String {
        if let Some(name) = FOREIGN.get().and_then(|f| (f.name)(pc)) {
            return name;
        }
        match module(lookup) {
            Some((name, base)) => format!("{name}+{:#x}", pc.wrapping_sub(base)),
            None => format!("{pc:#x}"),
        }
    }

    fn step(&self, regs: &mut Registers, stack: &dyn Stack) -> Result<(), Fail> {
        let mut base = 0;
        // SAFETY: any address may be asked about; the history is optional.
        let found = unsafe { RtlLookupFunctionEntry(regs.rip, &mut base, std::ptr::null_mut()) };
        if found.is_null() {
            // A function that changes neither the stack nor the registers it must keep has none.
            module(regs.rip).ok_or(Fail::NoData)?;
            regs.rip = pop(regs, stack)?;
            return Ok(());
        }
        // SAFETY: an entry of a loaded image's table.
        let function = unsafe { found.read_unaligned() };
        let mut next = *regs;
        undo(&mut next, stack, base, function)?;
        *regs = next;
        Ok(())
    }
}

/// Steps `regs` by the frame pointer: `[rbp]` is the caller's rbp, `[rbp + 8]` its return
/// address. False when rbp does not point into the copy above rsp.
fn frame_pointer(regs: &mut Registers, stack: &dyn Stack) -> bool {
    let rbp = regs.gpr[RBP];
    if rbp < regs.rsp() || rbp & 7 != 0 {
        return false;
    }
    let (Some(caller), Some(ret)) = (stack.read(rbp), stack.read(rbp + 8)) else {
        return false;
    };
    regs.gpr[RBP] = caller;
    regs.gpr[RSP] = rbp + 16;
    regs.rip = ret;
    true
}

pub fn walk(mut regs: Registers, stack: &dyn Stack, objects: &Objects) -> Walk {
    let foreign = FOREIGN.get();
    let mut frames = vec![Frame { pc: regs.rip, how: How::Registers }];
    let end = |frames, why| Walk { frames, end: Some(why) };
    while frames.len() < FRAMES {
        let how = match foreign.map_or(Step::NotMine, |f| (f.step)(&mut regs, stack)) {
            Step::Stepped => How::Foreign,
            Step::End(why) => return end(frames, why),
            Step::NotMine => match objects.step(&mut regs, stack) {
                Ok(()) => How::Cfi,
                Err(Fail::Cut) => return end(frames, "stack cut"),
                Err(Fail::NoData) if frame_pointer(&mut regs, stack) => How::FramePointer,
                Err(Fail::NoData) => return end(frames, "no unwind data"),
            },
        };
        if regs.rip == 0 {
            return Walk { frames, end: None };
        }
        frames.push(Frame { pc: regs.rip, how });
    }
    end(frames, "64 frames shown")
}
