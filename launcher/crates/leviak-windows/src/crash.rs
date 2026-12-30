//! What is written when the process is about to end for a fault nobody took: where it was, with
//! what in its registers and on its stack.

pub mod external;

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

use crate::fault::{self, Context, Fault, Order, Pointers, Tried};
use crate::mem::{self, os};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        how: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        bytes: *const u8,
        len: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn K32GetMappedFileNameW(process: *mut c_void, at: usize, name: *mut u16, len: u32) -> u32;
    fn Sleep(ms: u32);
}

type Filter = unsafe extern "system" fn(*mut Pointers) -> i32;

const STACK_DUMP_BYTES: usize = 4096;
const STACK_ROW_BYTES: usize = 32;

/// Ends in a zero. Set before anything can crash into it, and read without a lock.
static LOG_PATH: OnceLock<Vec<u16>> = OnceLock::new();

/// One report: crashes neither mix nor recurse.
static REPORTING: AtomicBool = AtomicBool::new(false);

static PREVIOUS: OnceLock<Option<Filter>> = OnceLock::new();

static LOG_PENDING: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());
static LOG_QUEUED_BYTES: AtomicPtr<AtomicUsize> = AtomicPtr::new(std::ptr::null_mut());

/// Registers the logger's flag for lines still on their way out and how many bytes they are, so
/// that a report comes after them.
pub fn register_log_pending(flag: &'static AtomicBool, queued_bytes: &'static AtomicUsize) {
    LOG_QUEUED_BYTES.store(std::ptr::from_ref(queued_bytes).cast_mut(), Ordering::Release);
    LOG_PENDING.store(std::ptr::from_ref(flag).cast_mut(), Ordering::Release);
}

/// Waits at most 50 ms for the log, and says how many bytes did not make it.
fn drain_log() -> Option<usize> {
    // SAFETY: null, or a `'static` flag stored above.
    let pending = unsafe { LOG_PENDING.load(Ordering::Acquire).as_ref() }?;
    for _ in 0..50 {
        if !pending.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: only waits.
        unsafe { Sleep(1) };
    }
    // SAFETY: null, or a `'static` count stored above.
    let queued = unsafe { LOG_QUEUED_BYTES.load(Ordering::Acquire).as_ref() };
    Some(queued.map_or(0, |bytes| bytes.load(Ordering::Acquire)))
}

pub fn install(log_path: Option<&Path>) -> Result<(), String> {
    if let Some(path) = log_path {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.is_empty() || wide.contains(&0) {
            return Err(format!("no file can be at {}", path.display()));
        }
        wide.push(0);
        let _ = LOG_PATH.set(wide);
    }
    PREVIOUS.get_or_init(|| {
        // SAFETY: a filter with the signature Windows asks for, which lives for the process.
        unsafe { SetUnhandledExceptionFilter(Some(on_unhandled)) }
    });
    fault::register(Order::Crash, &fault::KINDS, on_fault)
}

/// Windows's own libraries take some of their faults themselves, after every consumer: only those
/// of our own code, and runs of what is not code, are known to be the end already here.
fn on_fault(fault: &Fault, context: &mut Context) -> bool {
    let at = context.rip as usize;
    if ours().contains(&at) || (fault.tried == Tried::Run && fault.at == at) {
        report(fault.code, Some(fault), context);
    }
    false
}

/// Where this program's own image is.
fn ours() -> std::ops::Range<usize> {
    // SAFETY: null asks for the program, which is never unloaded.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    // SAFETY: the headers of a loaded image: where the PE header starts, and in it the size.
    let size = unsafe {
        let header = base + ((base + 0x3c) as *const u32).read() as usize;
        ((header + 0x50) as *const u32).read() as usize
    };
    base..base + size
}

unsafe extern "system" fn on_unhandled(pointers: *mut Pointers) -> i32 {
    // SAFETY: Windows passes live pointers.
    let (record, context) = unsafe { (&*(*pointers).record, &*(*pointers).context) };
    report(record.code, Fault::of(record).as_ref(), context);
    match PREVIOUS.get() {
        // SAFETY: the filter Windows had, called as Windows calls it.
        Some(Some(previous)) => unsafe { previous(pointers) },
        _ => 0,
    }
}

/// Copies up to 15 instruction bytes starting at `at` without crossing `at`'s 4 KiB page
/// boundary, using [`fault::read`] so an unreadable page returns empty safely.
pub fn instruction_bytes_in_page(at: usize) -> Vec<u8> {
    let mut buf = [0; 15];
    let n = read_instruction_bytes(at, &mut buf);
    buf[..n].to_vec()
}

fn read_instruction_bytes(at: usize, out: &mut [u8; 15]) -> usize {
    let n = (mem::PAGE - at % mem::PAGE).min(out.len());
    if at != 0 && fault::read(at, &mut out[..n]) { n } else { 0 }
}

/// The file shown at `at`, without its folders.
fn file_at(at: usize, name: &mut [u16; 512]) -> Option<&[u16]> {
    // SAFETY: `name` holds the length given; any address may be asked about.
    let len = unsafe {
        K32GetMappedFileNameW(GetCurrentProcess(), at, name.as_mut_ptr(), name.len() as u32)
    };
    name[..len as usize].rsplit(|&unit| unit == u16::from(b'\\')).next().filter(|n| !n.is_empty())
}

pub fn describe_address(address: usize) -> String {
    let Some(region) = os::region(address).filter(|r| !r.free) else {
        return "nothing mapped there".into();
    };
    let protect = match region.protect & 0xff {
        _ if !region.committed => "reserved",
        os::PAGE_READONLY => "read-only",
        os::PAGE_READWRITE | os::PAGE_WRITECOPY => "read-write",
        os::PAGE_EXECUTE => "execute-only",
        os::PAGE_EXECUTE_READ => "read-execute",
        os::PAGE_EXECUTE_READWRITE | os::PAGE_EXECUTE_WRITECOPY => "read-write-execute",
        _ => "no access",
    };
    match file_at(address, &mut [0; 512]) {
        Some(file) => {
            let file = String::from_utf16_lossy(file);
            format!("{protect}, in {file}+{:#x}", address - region.allocation)
        }
        None => protect.into(),
    }
}

/// Writes to the standard error and the log without allocating.
struct Sink {
    to: [*mut c_void; 2],
    buf: [u8; 512],
    len: usize,
}

impl Sink {
    fn flush(&mut self) {
        for file in self.to {
            let mut written = 0;
            if !file.is_null() && file as isize != -1 {
                // SAFETY: our own bytes, to a live handle.
                unsafe {
                    let overlapped = std::ptr::null_mut();
                    WriteFile(file, self.buf.as_ptr(), self.len as u32, &mut written, overlapped)
                };
            }
        }
        self.len = 0;
    }
}

impl std::fmt::Write for Sink {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for &byte in text.as_bytes() {
            if self.len == self.buf.len() {
                self.flush();
            }
            self.buf[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

fn report(code: u32, fault: Option<&Fault>, context: &Context) {
    if REPORTING.swap(true, Ordering::AcqRel) {
        return;
    }
    let left = drain_log();
    const STDERR: u32 = -12_i32 as u32;
    const APPEND: u32 = 4;
    const SHARE_ALL: u32 = 7;
    const OPEN_ALWAYS: u32 = 4;
    const NORMAL: u32 = 0x80;
    let null = std::ptr::null_mut();
    let log = LOG_PATH.get().map_or(null, |path| {
        // SAFETY: a path that ends in a zero.
        unsafe {
            CreateFileW(path.as_ptr(), APPEND, SHARE_ALL, null, OPEN_ALWAYS, NORMAL, null)
        }
    });
    // SAFETY: reads this process's own handle.
    let stderr = unsafe { GetStdHandle(STDERR) };
    let mut sink = Sink { to: [stderr, log], buf: [0; 512], len: 0 };
    let _ = describe(&mut sink, code, fault, context, left);
    sink.flush();
    if !log.is_null() && log as isize != -1 {
        // SAFETY: opened above.
        unsafe { CloseHandle(log) };
    }
}

fn describe(
    out: &mut impl std::fmt::Write,
    code: u32,
    fault: Option<&Fault>,
    c: &Context,
    left: Option<usize>,
) -> std::fmt::Result {
    let (pid, tid) = (std::process::id(), crate::thread::tid());
    write!(out, "--- leviak crash dump ---\npid={pid} tid={tid} exception={code:#010x}")?;
    if let Some(Fault { kind, tried, at, .. }) = fault {
        write!(out, " ({kind:?})")?;
        if *kind == fault::Kind::Access {
            let tried = match tried {
                Tried::Read => "read",
                Tried::Write => "write",
                Tried::Run => "run",
            };
            write!(out, " {tried} at={at:#018x}")?;
        }
    }
    writeln!(out)?;
    if let Some(bytes) = left {
        writeln!(out, "async_log: still pending ({bytes} bytes queued)")?;
    }
    let registers = [
        ("rip", c.rip), ("rsp", c.rsp), ("rbp", c.rbp), ("eflags", c.eflags.into()),
        ("rax", c.rax), ("rbx", c.rbx), ("rcx", c.rcx), ("rdx", c.rdx),
        ("rsi", c.rsi), ("rdi", c.rdi), ("r8", c.r8), ("r9", c.r9),
        ("r10", c.r10), ("r11", c.r11), ("r12", c.r12), ("r13", c.r13),
        ("r14", c.r14), ("r15", c.r15),
    ];
    for (i, (name, value)) in registers.iter().enumerate() {
        let end = if i % 8 == 7 || i + 1 == registers.len() { "\n" } else { " " };
        write!(out, "{name}={value:#018x}{end}")?;
    }
    let mut bytes = [0; 15];
    let n = read_instruction_bytes(c.rip as usize, &mut bytes);
    write!(out, "code")?;
    bytes[..n].iter().try_for_each(|byte| write!(out, " {byte:02x}"))?;
    writeln!(out, "{}", if n == 0 { " <unreadable>" } else { "" })?;
    let mut row = [0; STACK_ROW_BYTES];
    for offset in (0..STACK_DUMP_BYTES).step_by(STACK_ROW_BYTES) {
        let Some(at) = (c.rsp as usize).checked_add(offset).filter(|&at| fault::read(at, &mut row))
        else {
            break;
        };
        write!(out, "stack {at:#018x}: ")?;
        row.iter().try_for_each(|byte| write!(out, "{byte:02x}"))?;
        writeln!(out)?;
    }
    writeln!(out, "images:")?;
    let (mut at, mut last) = (0, 0);
    while let Some(region) = os::region(at) {
        if region.image && region.allocation != last {
            last = region.allocation;
            write!(out, "{last:#018x} ")?;
            let mut name = [0; 512];
            for unit in char::decode_utf16(file_at(last, &mut name).unwrap_or(&[]).iter().copied()) {
                out.write_char(unit.unwrap_or(char::REPLACEMENT_CHARACTER))?;
            }
            writeln!(out)?;
        }
        at = region.range.end;
    }
    writeln!(out, "--- end crash dump ---")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHILD: &str = "crash-child";

    #[test]
    fn a_fault_of_ours_that_nobody_takes_is_reported_to_the_log_and_ends_the_process() {
        let name = "crash::tests::a_fault_of_ours_that_nobody_takes_is_reported_to_the_log_and_ends_the_process";
        let log = |pid: u32| std::env::temp_dir().join(format!("leviak crash é {pid}.log"));
        if std::env::args().any(|a| a == CHILD) {
            install(Some(&log(std::process::id()))).unwrap();
            // SAFETY: none: this fault is the test.
            let _ = unsafe { std::ptr::read_volatile(0x1238 as *const u64) };
            unreachable!("the read ends the process");
        }
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture", "--test-threads=1", CHILD])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let log = log(child.id());
        let out = child.wait_with_output().unwrap();
        let (said, kept) = (
            String::from_utf8_lossy(&out.stderr).into_owned(),
            std::fs::read_to_string(&log).unwrap(),
        );
        std::fs::remove_file(&log).unwrap();
        assert_eq!(out.status.code(), Some(0xc000_0005_u32 as i32), "{said}");
        assert!(kept.contains("exception=0xc0000005 (Access) read at=0x0000000000001238"), "{kept}");
        assert!(kept.contains("\nstack 0x") && !kept.contains("<unreadable>"), "{kept}");
        assert!(kept.contains(" ntdll.dll\n"), "{kept}");
        assert_eq!(kept.matches("--- end crash dump ---").count(), 1, "{kept}");
        assert!(said.contains(&kept), "{said}");
    }

    #[test]
    fn an_address_is_described_by_its_access_and_its_file() {
        assert_eq!(describe_address(8), "nothing mapped there");
        let here = describe_address(describe_address as *const () as usize);
        assert!(here.starts_with("read-execute, in leviak_windows"), "{here}");
        let local = 0u8;
        assert_eq!(describe_address(&raw const local as usize), "read-write");
        assert_eq!(instruction_bytes_in_page(0), [0u8; 0]);
        assert_eq!(instruction_bytes_in_page(instruction_bytes_in_page as *const () as usize).len().min(1), 1);
    }
}
