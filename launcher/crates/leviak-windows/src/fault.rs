//! The exceptions a processor raises in a thread, offered in turn to whoever asked for them.
//!
//! Windows calls one handler for the process, first of all, on the stack of the thread that
//! faulted: memory such a stack may be in is never watched for writes.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use leviak_probe::Mutex;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, handler: Handler) -> *mut c_void;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn SetThreadStackGuarantee(bytes: *mut u32) -> i32;
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        bytes: *const u8,
        len: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
}

type Handler = unsafe extern "system" fn(*mut Pointers) -> i32;

#[repr(C)]
pub(crate) struct Pointers {
    pub record: *const Record,
    pub context: *mut Context,
}

#[repr(C)]
pub(crate) struct Record {
    pub code: u32,
    flags: u32,
    next: *const Record,
    address: usize,
    count: u32,
    information: [usize; 15],
}

/// The registers of the thread that faulted: Windows's `CONTEXT`. What a consumer leaves here is
/// what the thread goes on with.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct Context {
    homes: [u64; 6],
    /// Which parts are filled in.
    pub flags: u32,
    pub mxcsr: u32,
    pub segments: [u16; 6],
    pub eflags: u32,
    /// Dr0 to Dr3, Dr6 and Dr7.
    pub debug: [u64; 6],
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    /// For a breakpoint the `int3` itself, where Linux gives the instruction after it.
    pub rip: u64,
    /// What `fxsave` stores before the xmm registers, then those, then its unused end.
    pub legacy: [u128; 10],
    pub xmm: [u128; 16],
    legacy_end: [u128; 6],
    vector: [u128; 26],
    vector_control: u64,
    debug_control: u64,
    branches: [u64; 4],
}

const _: () = {
    assert!(std::mem::size_of::<Context>() == 0x4d0);
    assert!(std::mem::offset_of!(Context, rax) == 0x78);
    assert!(std::mem::offset_of!(Context, rip) == 0xf8);
    assert!(std::mem::offset_of!(Context, xmm) == 0x1a0);
};

impl Context {
    /// The flags of one with the integer, control and segment registers and the SSE ones.
    pub const FULL: u32 = 0x10_000b;
    /// The flags of one with the debug registers only.
    pub const DEBUG: u32 = 0x10_0010;

    pub fn new(flags: u32) -> Context {
        // SAFETY: integers only, of which zero is one.
        Context { flags, ..unsafe { std::mem::zeroed() } }
    }
}

/// What was raised, as Linux sorts it into signals; `Breakpoint` and `Step` are both `SIGTRAP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    /// Memory that is not there, forbids the access or could not be read in.
    Access = 1,
    Illegal = 2,
    Arithmetic = 4,
    Breakpoint = 8,
    /// A single step or a debug register.
    Step = 16,
}

pub const KINDS: [Kind; 5] =
    [Kind::Access, Kind::Illegal, Kind::Arithmetic, Kind::Breakpoint, Kind::Step];

impl Kind {
    fn of(code: u32) -> Option<Kind> {
        Some(match code {
            // Access violation, page that could not be read in, misaligned data, and `int 2ch`,
            // which Linux takes for a protection fault.
            0xc000_0005 | 0xc000_0006 | 0x8000_0002 | 0xc000_0420 => Kind::Access,
            // Illegal and privileged instruction.
            0xc000_001d | 0xc000_0096 => Kind::Illegal,
            // x87, integer, and the two SSE raises.
            0xc000_008d..=0xc000_0095 | 0xc000_02b4 | 0xc000_02b5 => Kind::Arithmetic,
            0x8000_0003 => Kind::Breakpoint,
            0x8000_0004 => Kind::Step,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tried {
    Read,
    Write,
    Run,
}

#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub kind: Kind,
    /// Windows's `STATUS_` value.
    pub code: u32,
    /// For `Access`, what was tried where; `usize::MAX` where the processor does not say, as for
    /// an address that is not canonical.
    pub at: usize,
    pub tried: Tried,
}

impl Fault {
    /// `None` for what is not the processor's: thrown exceptions, a debugger's messages, a stack
    /// at its end.
    pub(crate) fn of(record: &Record) -> Option<Fault> {
        let kind = Kind::of(record.code)?;
        let told = kind == Kind::Access && record.count >= 2;
        let tried = match record.information[0] {
            1 if told => Tried::Write,
            8 if told => Tried::Run,
            _ => Tried::Read,
        };
        let at = if told { record.information[1] } else { usize::MAX };
        Some(Fault { kind, code: record.code, at, tried })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Order {
    /// Before `Guarded`, unlike on Linux: it takes only the faults the memory layer caused and can
    /// undo, and a guarded read of a page being replaced must wait for it, not fail.
    Dirty = 0,
    Guarded = 1,
    Instructions = 2,
    Watches = 3,
    ModGuard = 4,
    Title = 5,
    Crash = 6,
}

const PLACES: usize = 7;

/// Runs while the thread is stopped at any instruction: must be lock-free and allocation-free.
/// True if the thread may go on with what is now in the context.
pub type Consumer = unsafe fn(fault: &Fault, context: &mut Context) -> bool;

static CONSUMERS: [AtomicUsize; PLACES] = [const { AtomicUsize::new(0) }; PLACES];

/// The kinds each place asked for; written before its consumer.
static ASKED: [AtomicU32; PLACES] = [const { AtomicU32::new(0) }; PLACES];

/// Registration is never in the handler: registrants take this lock, the handler reads the
/// tables without it.
static REGISTERING: Mutex<()> = Mutex::new(());

static INSTALLED: OnceLock<Result<(), String>> = OnceLock::new();

fn bits(kinds: &[Kind]) -> u32 {
    kinds.iter().fold(0, |all, &kind| all | kind as u32)
}

pub fn register(place: Order, kinds: &[Kind], consumer: Consumer) -> Result<(), String> {
    install()?;
    let _held = REGISTERING.lock().unwrap_or_else(|e| e.into_inner());
    let slot = &CONSUMERS[place as usize];
    let held = slot.load(Ordering::Acquire);
    if held != 0 {
        let same = held == consumer as usize
            && ASKED[place as usize].load(Ordering::Acquire) == bits(kinds);
        return if same {
            Ok(())
        } else {
            Err(format!("the fault router's place {place:?} is taken"))
        };
    }
    ASKED[place as usize].store(bits(kinds), Ordering::Release);
    slot.store(consumer as usize, Ordering::Release);
    Ok(())
}

pub fn install() -> Result<(), String> {
    INSTALLED.get_or_init(install_once).clone()
}

fn install_once() -> Result<(), String> {
    register_guarded_regions();
    // SAFETY: the handler has the signature Windows asks for and lives for the process.
    if unsafe { AddVectoredExceptionHandler(1, on_exception) }.is_null() {
        return Err(format!("installing the fault router: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

thread_local! {
    /// The place whose consumer runs on this thread, from 1.
    static RUNNING: Cell<usize> = const { Cell::new(0) };
}

const PLACE_NAMES: [&str; PLACES] =
    ["Dirty", "Guarded", "Instructions", "Watches", "ModGuard", "Title", "Crash"];

const GO_ON: i32 = -1;
const SEARCH_ON: i32 = 0;

unsafe extern "system" fn on_exception(pointers: *mut Pointers) -> i32 {
    // SAFETY: Windows passes live pointers, the context ours to change until we return.
    let (record, context) = unsafe { (&*(*pointers).record, &mut *(*pointers).context) };
    let Some(fault) = Fault::of(record) else { return SEARCH_ON };
    // The code that faulted may be about to ask for its last error.
    // SAFETY: reads this thread's own value.
    let error = unsafe { GetLastError() };
    let running = RUNNING.get();
    let taken = if running == 0 {
        (0..PLACES).any(|place| offer_at(place, &fault, context))
    } else {
        // A fault inside a consumer: one the memory layer caused, or a guarded region's.
        let took = [Order::Dirty, Order::Guarded]
            .into_iter()
            .any(|place| running != place as usize + 1 && offer_at(place as usize, &fault, context));
        if !took {
            ended_in_consumer(PLACE_NAMES[running - 1], fault.code);
        }
        took
    };
    // SAFETY: writes this thread's own value.
    unsafe { SetLastError(error) };
    if taken { GO_ON } else { SEARCH_ON }
}

fn offer_at(place: usize, fault: &Fault, context: &mut Context) -> bool {
    let at = CONSUMERS[place].load(Ordering::Acquire);
    if at == 0 || ASKED[place].load(Ordering::Acquire) & fault.kind as u32 == 0 {
        return false;
    }
    // SAFETY: only `register` and the guarded regions store here, and only a `Consumer`.
    let consumer: Consumer = unsafe { std::mem::transmute::<usize, Consumer>(at) };
    let outer = RUNNING.replace(place + 1);
    // SAFETY: called as `Consumer` asks: on the thread that faulted, with its context.
    let took = unsafe { consumer(fault, context) };
    RUNNING.set(outer);
    took
}

/// Ends the process, as the exception itself would have: no handler of the title's may see a
/// fault that is ours.
fn ended_in_consumer(name: &str, code: u32) -> ! {
    const STDERR: u32 = -12_i32 as u32;
    let mut line = *b"fault router: a fault inside the                 consumer; ending the process\n";
    line[33..33 + name.len()].copy_from_slice(name.as_bytes());
    let mut written = 0;
    // SAFETY: a plain write of our own bytes, then the end of this process.
    unsafe {
        WriteFile(
            GetStdHandle(STDERR),
            line.as_ptr(),
            line.len() as u32,
            &mut written,
            std::ptr::null_mut(),
        );
        TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::abort()
}

/// How much of a thread's stack [`alternate_stack`] keeps for when the rest is used up.
pub const ALTERNATE_STACK: usize = 64 * 1024;

/// Windows has no second stack for faults. This keeps the end of the thread's own for them, so
/// that a thread out of stack can still be reported.
pub fn alternate_stack() -> Result<(), String> {
    let mut bytes = ALTERNATE_STACK as u32;
    // SAFETY: changes only this thread's own stack limit; `bytes` is a valid in and out pointer.
    if unsafe { SetThreadStackGuarantee(&mut bytes) } == 0 {
        return Err(format!("keeping stack for faults: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Region {
    start: usize,
    end: usize,
    exit: usize,
}

const REGIONS: usize = 16;

static REGION_TABLE: [[AtomicUsize; 3]; REGIONS] =
    [const { [const { AtomicUsize::new(0) }; 3] }; REGIONS];

thread_local! {
    static OWN: Cell<[usize; 3]> = const { Cell::new([0; 3]) };
    static TOOK: Cell<[usize; 3]> = const { Cell::new([0; 3]) };
    static TRAPS: Cell<u64> = const { Cell::new(0) };
}

pub fn guard_thread(region: [usize; 3]) -> Result<[usize; 3], String> {
    install()?;
    Ok(OWN.replace(region))
}

/// Where this thread's region last faulted, at which address, and how: 2 for a write, 0x10 for a
/// run, as in the processor's error code.
pub fn took() -> [usize; 3] {
    TOOK.replace([0; 3])
}

pub fn traps() -> u64 {
    TRAPS.replace(0)
}

pub fn guard(start: usize, end: usize, exit: usize) -> Result<(), String> {
    install()?;
    let _held = REGISTERING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(region) = regions().find(|r| r.start == start) {
        return if region.end == end && region.exit == exit {
            Ok(())
        } else {
            Err(format!(
                "guarded region {start:#x} is held with another end or exit"
            ))
        };
    }
    let Some(slot) = REGION_TABLE
        .iter()
        .find(|slot| slot[0].load(Ordering::Acquire) == 0)
    else {
        return Err(format!(
            "the fault router holds at most {REGIONS} guarded regions"
        ));
    };
    slot[1].store(end, Ordering::Release);
    slot[2].store(exit, Ordering::Release);
    slot[0].store(start, Ordering::Release);
    Ok(())
}

fn regions() -> impl Iterator<Item = Region> {
    REGION_TABLE.iter().filter_map(|slot| {
        let start = slot[0].load(Ordering::Acquire);
        (start != 0).then(|| Region {
            start,
            end: slot[1].load(Ordering::Acquire),
            exit: slot[2].load(Ordering::Acquire),
        })
    })
}

fn guarded(fault: &Fault, context: &mut Context) -> bool {
    let at = context.rip as usize;
    let [start, end, exit] = OWN.get();
    let own = start != 0 && (start..end).contains(&at);
    if fault.kind == Kind::Breakpoint {
        if own {
            TRAPS.set(TRAPS.get() + 1);
            context.rip += 1;
        }
        return own;
    }
    if own {
        let error = match fault.tried {
            Tried::Read => 0,
            Tried::Write => 2,
            Tried::Run => 0x10,
        };
        TOOK.set([at, fault.at, error]);
        context.rip = exit as u64;
        return true;
    }
    let region = regions().find(|r| (r.start..r.end).contains(&at));
    if let Some(region) = region {
        context.rip = region.exit as u64;
    }
    region.is_some()
}

core::arch::global_asm!(
    ".text",
    ".globl leviak_windows_guarded_copy",
    // rdi: to, rsi: from, rdx: 16-byte blocks. Returns 1, or 0 from the exit after a fault.
    "leviak_windows_guarded_copy:",
    "mfence",
    "test rdx, rdx",
    "jz 3f",
    "2:",
    "movntdqa xmm0, xmmword ptr [rsi]",
    "movdqu xmmword ptr [rdi], xmm0",
    "add rsi, 16",
    "add rdi, 16",
    "dec rdx",
    "jnz 2b",
    "3:",
    "mov eax, 1",
    "ret",
    ".globl leviak_windows_guarded_slots32",
    "leviak_windows_guarded_slots32:",
    "mfence",
    "mov r8d, dword ptr [rdx]",
    "2:",
    "mov eax, dword ptr [rdx]",
    "sub eax, r8d",
    "movntdqa xmm0, xmmword ptr [rsi + rax]",
    "movntdqa xmm1, xmmword ptr [rsi + rax + 16]",
    "movdqu xmmword ptr [rdi + rax], xmm0",
    "movdqu xmmword ptr [rdi + rax + 16], xmm1",
    "add rdx, 4",
    "dec rcx",
    "jnz 2b",
    "mov eax, 1",
    "ret",
    ".globl leviak_windows_guarded_exit",
    "leviak_windows_guarded_exit:",
    "xor eax, eax",
    "ret",
);

core::arch::global_asm!(
    ".text",
    ".globl leviak_windows_guarded_zero_lines",
    // rdi: 64-byte aligned start, rsi: count of 64-byte lines.
    // Returns in rax how many 64-byte lines were zeroed before a fault (or `rsi`).
    "leviak_windows_guarded_zero_lines:",
    "xor eax, eax",
    "test rsi, rsi",
    "jz 3f",
    "xorps xmm0, xmm0",
    "2:",
    "movaps xmmword ptr [rdi], xmm0",
    "movaps xmmword ptr [rdi + 16], xmm0",
    "movaps xmmword ptr [rdi + 32], xmm0",
    "movaps xmmword ptr [rdi + 48], xmm0",
    "add rdi, 64",
    "inc rax",
    "cmp rax, rsi",
    "jb 2b",
    "3:",
    "ret",
    ".globl leviak_windows_guarded_zero_exit",
    "leviak_windows_guarded_zero_exit:",
    "ret",
);

core::arch::global_asm!(
    ".text",
    ".globl leviak_windows_guarded_write",
    // rdi: to, rsi: from, rdx: byte count. Returns 1, or 0 from the exit after a fault.
    "leviak_windows_guarded_write:",
    "test rdx, rdx",
    "jz 3f",
    "2:",
    "mov al, byte ptr [rsi]",
    "mov byte ptr [rdi], al",
    "inc rsi",
    "inc rdi",
    "dec rdx",
    "jnz 2b",
    "3:",
    "mov eax, 1",
    "ret",
    ".globl leviak_windows_guarded_write_exit",
    "leviak_windows_guarded_write_exit:",
    "xor eax, eax",
    "ret",
);

// The asm is Linux's, calling convention included.
unsafe extern "sysv64" {
    fn leviak_windows_guarded_copy(to: *mut u8, from: *const u8, blocks: usize) -> u32;
    fn leviak_windows_guarded_slots32(
        to: *mut u8,
        from: *const u8,
        offsets: *const u32,
        count: usize,
    ) -> u32;
    fn leviak_windows_guarded_exit();
    fn leviak_windows_guarded_zero_lines(at: *mut u8, lines: usize) -> usize;
    fn leviak_windows_guarded_zero_exit();
    fn leviak_windows_guarded_write(to: *mut u8, from: *const u8, len: usize) -> u32;
    fn leviak_windows_guarded_write_exit();
}

fn register_guarded_regions() {
    let slot = &REGION_TABLE[0];
    slot[1].store(
        leviak_windows_guarded_exit as *const () as usize,
        Ordering::Release,
    );
    slot[2].store(
        leviak_windows_guarded_exit as *const () as usize,
        Ordering::Release,
    );
    slot[0].store(
        leviak_windows_guarded_copy as *const () as usize,
        Ordering::Release,
    );
    let zero_slot = &REGION_TABLE[1];
    zero_slot[1].store(
        leviak_windows_guarded_zero_exit as *const () as usize,
        Ordering::Release,
    );
    zero_slot[2].store(
        leviak_windows_guarded_zero_exit as *const () as usize,
        Ordering::Release,
    );
    zero_slot[0].store(
        leviak_windows_guarded_zero_lines as *const () as usize,
        Ordering::Release,
    );
    let write_slot = &REGION_TABLE[2];
    write_slot[1].store(
        leviak_windows_guarded_write_exit as *const () as usize,
        Ordering::Release,
    );
    write_slot[2].store(
        leviak_windows_guarded_write_exit as *const () as usize,
        Ordering::Release,
    );
    write_slot[0].store(
        leviak_windows_guarded_write as *const () as usize,
        Ordering::Release,
    );
    ASKED[Order::Guarded as usize].store(bits(&[Kind::Access, Kind::Breakpoint]), Ordering::Release);
    CONSUMERS[Order::Guarded as usize].store(guarded as Consumer as usize, Ordering::Release);
}

/// The bounce buffer of an unaligned read, on the stack: small, since a consumer may read on
/// what is left of a stack.
const CHUNK: usize = 256;

fn sparse_slots32(offsets: &[u32], len: usize) -> bool {
    let [first, .., last] = offsets else {
        return false;
    };
    offsets.len() < len / 32
        && last.checked_sub(*first).map(|n| n as usize + 32) == Some(len)
        && offsets.windows(2).all(|w| {
            let step = w[1].saturating_sub(w[0]);
            step > 0 && step as usize <= crate::mem::PAGE && step.is_multiple_of(32)
        })
}

pub fn read(at: usize, out: &mut [u8]) -> bool {
    read_slots32(at, &[], out)
}

#[inline]
pub(crate) fn read_slots32(at: usize, offsets: &[u32], out: &mut [u8]) -> bool {
    if install().is_err() {
        return false;
    }
    let Some(end) = at.checked_add(out.len()) else {
        return false;
    };
    if at & 15 == 0 && out.len() & 15 == 0 {
        // SAFETY: a guarded copy into `out`, whose length it is told.
        return unsafe {
            if sparse_slots32(offsets, out.len()) {
                leviak_windows_guarded_slots32(
                    out.as_mut_ptr(),
                    at as *const u8,
                    offsets.as_ptr(),
                    offsets.len(),
                )
            } else {
                leviak_windows_guarded_copy(out.as_mut_ptr(), at as *const u8, out.len() / 16)
            }
        } != 0;
    }
    let (mut block, last) = (at & !15, end.next_multiple_of(16));
    let mut chunk = [0u8; CHUNK];
    while block < last {
        let n = (last - block).min(CHUNK);
        // SAFETY: a guarded copy of `n` bytes into a buffer of `CHUNK`.
        let copied =
            unsafe { leviak_windows_guarded_copy(chunk.as_mut_ptr(), block as *const u8, n / 16) };
        if copied == 0 {
            return false;
        }
        let (a, b) = (block.max(at), (block + n).min(end));
        out[a - at..b - at].copy_from_slice(&chunk[a - block..b - block]);
        block += n;
    }
    true
}

/// # Safety
/// The lines may hold no Rust object, nor bytes any live reference covers: a guard stops a fault,
/// not a write into memory Rust owns. The title's own memory, zeroed for an instruction of its own,
/// is.
pub unsafe fn zero_lines(at: usize, lines: usize) -> usize {
    if lines == 0 || at & 63 != 0 || install().is_err() {
        return 0;
    }
    let Some(bytes) = lines.checked_mul(64) else {
        return 0;
    };
    if at.checked_add(bytes).is_none() {
        return 0;
    }
    // SAFETY: guarded 16-byte aligned stores over 64-byte lines the caller vouches hold no Rust
    // memory; any fault exits cleanly via `leviak_windows_guarded_zero_exit` returning the lines
    // already zeroed.
    unsafe { leviak_windows_guarded_zero_lines(at as *mut u8, lines) }
}

/// # Safety
/// `at..at + bytes.len()` may hold no Rust object, nor bytes any live reference covers: a guard
/// stops a fault, not a write into memory Rust owns.
pub(crate) unsafe fn write(at: usize, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    if install().is_err() || at.checked_add(bytes.len()).is_none() {
        return false;
    }
    // SAFETY: guarded byte copy into `at`, memory the caller vouches is not Rust's; any unhandled
    // fault exits cleanly via `leviak_windows_guarded_write_exit` returning 0.
    unsafe { leviak_windows_guarded_write(at as *mut u8, bytes.as_ptr(), bytes.len()) != 0 }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    use super::*;
    use crate::mem::{Access, Mapping, os};

    const ACCESS_VIOLATION: i32 = 0xc000_0005_u32 as i32;

    fn map(pages: usize, access: Access) -> Mapping {
        Mapping::anonymous(pages * crate::mem::page_size(), access).unwrap()
    }

    #[test]
    fn eight_threads_read_pages_that_are_missing_protected_or_going_away() {
        let page = crate::mem::page_size();
        let mut readable_pages = map(2, Access::ReadWrite);
        readable_pages.as_mut_slice().unwrap().fill(0xa5);
        let readable = readable_pages.addr();
        let hidden_page = map(1, Access::None);
        let hidden = hidden_page.addr();
        let missing = page;
        let churn = os::reserve(None, 4 * page).unwrap();
        let there = churn..churn + 4 * page;
        let replace = move |mapped: bool| {
            if mapped {
                os::fill(&there, Access::ReadWrite).unwrap();
            } else {
                // SAFETY: only guarded reads reach the range.
                unsafe { os::empty(&there) }.unwrap();
            }
        };
        let straddling = churn + page - 9;
        let mut buf = [0xffu8; 3 * 16 + 5];
        assert!(!read(straddling, &mut buf), "read pages that are gone");
        replace(true);
        assert!(read(straddling, &mut buf));
        assert_eq!(buf, [0; 3 * 16 + 5]);

        const READS: usize = 1_000;
        let stop = Arc::new(AtomicBool::new(false));
        let start = Arc::new(std::sync::Barrier::new(9));
        let churner = {
            let (stop, start, replace) = (stop.clone(), start.clone(), replace.clone());
            thread::spawn(move || {
                start.wait();
                while !stop.load(Ordering::Acquire) {
                    replace(false);
                    replace(true);
                }
            })
        };
        let readers: Vec<_> = (0..8)
            .map(|k| {
                let start = start.clone();
                thread::spawn(move || {
                    start.wait();
                    let mut buf = [0u8; 3 * 16 + 5];
                    for i in 0..READS {
                        let kind = (i + k) % 4;
                        let at = [readable + 3, missing + 1, hidden + 7, straddling][kind];
                        if read(at, &mut buf) {
                            assert!(kind == 0 || kind == 3, "read {at:#x} that is not readable");
                            let byte = if kind == 0 { 0xa5 } else { 0 };
                            assert!(buf.iter().all(|&b| b == byte));
                        } else {
                            assert_ne!(kind, 0, "the readable page was refused");
                        }
                    }
                })
            })
            .collect();
        for r in readers {
            r.join().unwrap();
        }
        stop.store(true, Ordering::Release);
        churner.join().unwrap();
        // SAFETY: the range is ours and no one reads it any more.
        unsafe { os::release(churn) }.unwrap();
    }

    core::arch::global_asm!(
        ".text",
        ".globl leviak_windows_test_ud2",
        "leviak_windows_test_ud2:",
        "ud2",
        "mov eax, 7",
        "ret",
    );

    unsafe extern "sysv64" {
        fn leviak_windows_test_ud2() -> u32;
    }

    fn skip_ud2(fault: &Fault, context: &mut Context) -> bool {
        let rip = &mut context.rip;
        if fault.kind == Kind::Illegal && *rip as usize == leviak_windows_test_ud2 as *const () as usize {
            *rip += 2;
            return true;
        }
        false
    }

    #[test]
    fn a_registered_consumer_takes_its_fault_and_a_place_holds_one_consumer() {
        register(Order::Instructions, &[Kind::Illegal], skip_ud2).unwrap();
        // SAFETY: the consumer above steps over the `ud2`.
        assert_eq!(unsafe { leviak_windows_test_ud2() }, 7);
        assert!(register(Order::Instructions, &[Kind::Illegal], skip_ud2).is_ok());
        assert!(register(Order::Instructions, &[Kind::Illegal, Kind::Access], skip_ud2).is_err());
        assert!(register(Order::Instructions, &[Kind::Illegal], guarded).is_err());
    }

    core::arch::global_asm!(
        ".text",
        ".globl leviak_windows_test_ud2_late",
        "leviak_windows_test_ud2_late:",
        "ud2",
        "mov eax, 8",
        "ret",
    );

    unsafe extern "sysv64" {
        fn leviak_windows_test_ud2_late() -> u32;
    }

    fn skip_ud2_late(fault: &Fault, context: &mut Context) -> bool {
        let rip = &mut context.rip;
        if fault.kind == Kind::Illegal && *rip as usize == leviak_windows_test_ud2_late as *const () as usize {
            *rip += 2;
            return true;
        }
        false
    }

    #[test]
    fn a_consumer_is_offered_only_the_signals_it_asked_for() {
        // `Title` asked for `Step` only, and comes before `Crash` in the walk: the fault of the
        // ud2 that only `Crash` steps over is not offered to it. (`Dirty` is `mem::dirty`'s.)
        register(Order::Title, &[Kind::Step], never_called).unwrap();
        register(Order::Crash, &[Kind::Illegal], skip_ud2_late).unwrap();
        // SAFETY: the Crash consumer steps over the `ud2`.
        assert_eq!(unsafe { leviak_windows_test_ud2_late() }, 8);
    }

    fn never_called(fault: &Fault, _: &mut Context) -> bool {
        assert_eq!(
            fault.kind, Kind::Step,
            "a consumer was offered a signal it did not ask for"
        );
        false
    }

    core::arch::global_asm!(
        ".text",
        ".globl leviak_windows_test_ud2_nested",
        "leviak_windows_test_ud2_nested:",
        "ud2",
        "mov eax, 9",
        "ret",
    );

    unsafe extern "sysv64" {
        fn leviak_windows_test_ud2_nested() -> u32;
    }

    const NESTED: &str = "nested-fault";

    fn reads_a_missing_page(fault: &Fault, context: &mut Context) -> bool {
        let rip = &mut context.rip;
        if fault.kind != Kind::Illegal || *rip as usize != leviak_windows_test_ud2_nested as *const () as usize {
            return false;
        }
        let missing = 4096usize;
        let mut buf = [0u8; 16];
        if read(missing, &mut buf) {
            return false;
        }
        if std::env::args().any(|a| a == NESTED) {
            // SAFETY: none: this fault is the test.
            let _ = unsafe { std::ptr::read_volatile(missing as *const u8) };
        }
        *rip += 2;
        true
    }

    #[test]
    fn a_fault_inside_a_consumer_goes_to_the_guarded_regions_or_ends_the_run_named() {
        if std::env::args().any(|a| a == NESTED) {
            alternate_stack().unwrap();
            register(Order::Watches, &[Kind::Illegal], reads_a_missing_page).unwrap();
            // SAFETY: the consumer above handles this `ud2`, then faults on purpose.
            unsafe { leviak_windows_test_ud2_nested() };
            unreachable!("the bare read ends the process");
        }
        alternate_stack().unwrap();
        register(Order::Watches, &[Kind::Illegal], reads_a_missing_page).unwrap();
        // SAFETY: the consumer reads through the guarded region only (no marker here).
        assert_eq!(unsafe { leviak_windows_test_ud2_nested() }, 9);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "fault::tests::a_fault_inside_a_consumer_goes_to_the_guarded_regions_or_ends_the_run_named", "--nocapture", "--test-threads=1", NESTED])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(ACCESS_VIOLATION), "{stderr}");
        assert!(stderr.contains("a fault inside the Watches"), "{stderr}");
    }

    core::arch::global_asm!(
        ".text",
        ".globl leviak_windows_test_read_rdi",
        "leviak_windows_test_read_rdi:",
        "mov rax, qword ptr [rdi]",
        "ret",
        ".globl leviak_windows_test_read_rdi_exit",
        "leviak_windows_test_read_rdi_exit:",
        "mov rax, -1",
        "ret",
    );

    unsafe extern "sysv64" {
        fn leviak_windows_test_read_rdi(at: usize) -> u64;
        fn leviak_windows_test_read_rdi_exit();
    }

    fn read_rdi_region() -> [usize; 3] {
        let start = leviak_windows_test_read_rdi as *const () as usize;
        let exit = leviak_windows_test_read_rdi_exit as *const () as usize;
        [start, exit, exit]
    }

    const THREAD_REGION: &str = "thread-region";

    #[test]
    fn a_thread_region_takes_its_own_threads_fault_only() {
        let missing = 4096usize + 8;
        let region = read_rdi_region();
        if std::env::args().any(|a| a == THREAD_REGION) {
            guard_thread(region).unwrap();
            std::thread::spawn(move || {
                // SAFETY: none: this fault is the test.
                unsafe { leviak_windows_test_read_rdi(missing) }
            })
            .join()
            .unwrap();
            unreachable!("the other thread's fault ends the process");
        }
        assert_eq!(guard_thread(region).unwrap(), [0; 3]);
        let value = 0x1234_5678_9abc_def0u64;
        for _ in 0..3 {
            // SAFETY: a fault in the region resumes at its exit, which returns -1.
            assert_eq!(unsafe { leviak_windows_test_read_rdi(missing) }, u64::MAX);
            let [rip, addr, err] = took();
            assert_eq!((rip, addr), (region[0], missing));
            assert_eq!(err & 2, 0, "a read");
            assert_eq!(took(), [0; 3], "took is taken once");
            // SAFETY: a readable address.
            assert_eq!(unsafe { leviak_windows_test_read_rdi(&raw const value as usize) }, value);
            assert_eq!(took(), [0; 3]);
        }
        assert_eq!(guard_thread([0; 3]).unwrap(), region);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "fault::tests::a_thread_region_takes_its_own_threads_fault_only", "--nocapture", "--test-threads=1", THREAD_REGION])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(ACCESS_VIOLATION), "{stderr}");
    }

    #[test]
    fn a_guarded_region_is_held_once_and_not_redefined() {
        let (start, end, exit) = (0x1000_0000usize, 0x1000_0040usize, 0x1000_0080usize);
        let racers: Vec<_> = (0..8)
            .map(|k| std::thread::spawn(move || guard(start, end + 16 * (k % 2), exit)))
            .collect();
        let results: Vec<_> = racers.into_iter().map(|r| r.join().unwrap()).collect();
        let held = regions().find(|r| r.start == start).unwrap();
        for (k, r) in results.iter().enumerate() {
            assert_eq!(r.is_ok(), held.end == end + 16 * (k % 2), "{k}: {r:?}");
        }
        assert_eq!(regions().filter(|r| r.start == start).count(), 1);
    }

    #[test]
    fn zero_lines_zeroes_writable_pages_and_stops_at_unwritable_pages() {
        let page = crate::mem::page_size();
        let mut mapping = map(2, Access::ReadWrite);
        mapping.as_mut_slice().unwrap().fill(0xa5);
        mapping.protect(page..2 * page, Access::Read).unwrap();
        let at = mapping.addr();
        // SAFETY: `mapping`'s pages, or never-mapped ones; no reference to them is live while lines
        // are zeroed.
        let zero_lines = |at, lines| unsafe { zero_lines(at, lines) };
        let lines_per_page = page / 64;
        assert_eq!(zero_lines(at, lines_per_page * 2), lines_per_page);
        let (first, second) = mapping.as_slice().unwrap().split_at(page);
        assert!(first.iter().all(|&b| b == 0));
        assert!(second.iter().all(|&b| b == 0xa5));
        assert_eq!(zero_lines(at + page, 1), 0);
        assert_eq!(zero_lines(page, 1), 0);
        assert_eq!(zero_lines(at + 1, 1), 0);
    }

    #[test]
    fn guarded_write_handles_plain_readonly_and_unmapped_pages() {
        let page = crate::mem::page_size();
        let mut mapping = map(2, Access::ReadWrite);
        mapping.as_mut_slice().unwrap().fill(0x11);
        mapping.protect(page..2 * page, Access::Read).unwrap();
        let at = mapping.addr();
        // SAFETY: `mapping`'s pages, or never-mapped ones; no reference to them is live while
        // they are written.
        let write = |at, bytes: &[u8]| unsafe { write(at, bytes) };
        assert!(write(at + 3, b"poke!"));
        let mut got = [0u8; 5];
        assert!(read(at + 3, &mut got));
        assert_eq!(&got, b"poke!");

        assert!(!write(at + page + 4, b"nope"));
        let mut ro = [0u8; 4];
        assert!(read(at + page + 4, &mut ro));
        assert_eq!(ro, [0x11; 4]);

        assert!(!write(page, b"unmapped"));
        assert!(write(page, b""));
    }

    core::arch::global_asm!(
        ".text",
        ".globl leviak_windows_test_kinds",
        "leviak_windows_test_kinds:",
        "movups xmm3, xmmword ptr [rdi]",
        "xor edx, edx",
        "mov eax, 1",
        "xor ecx, ecx",
        ".globl leviak_windows_test_divides",
        "leviak_windows_test_divides:",
        "div ecx",
        "movups xmmword ptr [rdi], xmm3",
        "ret",
        ".globl leviak_windows_test_traps",
        "leviak_windows_test_traps:",
        "int3",
        "mov eax, 5",
        "int3",
        "ret",
        ".globl leviak_windows_test_traps_end",
        "leviak_windows_test_traps_end:",
    );

    unsafe extern "sysv64" {
        fn leviak_windows_test_kinds(xmm: *mut u128) -> u32;
        fn leviak_windows_test_divides();
        fn leviak_windows_test_traps() -> u32;
        fn leviak_windows_test_traps_end();
    }

    fn divides_by_four(fault: &Fault, context: &mut Context) -> bool {
        if context.rip as usize != leviak_windows_test_divides as *const () as usize {
            return false;
        }
        assert_eq!((fault.kind, fault.code), (Kind::Arithmetic, 0xc000_0094));
        context.rax = 0;
        context.rcx = 4;
        context.xmm[3] += 1;
        true
    }

    #[test]
    fn a_consumer_sees_and_changes_the_registers_the_thread_goes_on_with() {
        register(Order::ModGuard, &[Kind::Arithmetic], divides_by_four).unwrap();
        let mut xmm = u128::MAX / 3;
        // SAFETY: the consumer above gives the division a divisor.
        assert_eq!(unsafe { leviak_windows_test_kinds(&mut xmm) }, 0);
        assert_eq!(xmm, u128::MAX / 3 + 1);
    }

    #[test]
    fn a_thread_region_counts_its_breakpoints_and_goes_on_after_each() {
        let start = leviak_windows_test_traps as *const () as usize;
        let end = leviak_windows_test_traps_end as *const () as usize;
        guard_thread([start, end, end]).unwrap();
        // SAFETY: breakpoints inside this thread's region.
        assert_eq!(unsafe { leviak_windows_test_traps() }, 5);
        assert_eq!((traps(), traps()), (2, 0));
        guard_thread([0; 3]).unwrap();
    }

    #[test]
    fn a_fault_leaves_the_thread_s_last_error_as_it_was() {
        // SAFETY: this thread's own value.
        unsafe { SetLastError(1234) };
        assert!(!read(4096, &mut [0; 16]));
        // SAFETY: as above.
        assert_eq!(unsafe { GetLastError() }, 1234);
    }
}
