//! The stacks of this process's other threads. Each is stopped only while its registers and stack
//! are copied, by which nothing may be allocated: it may hold the heap.

use std::ffi::c_void;
use std::fmt::Write;

use leviak_probe::Mutex;

use super::unwind::{self, Copied, How, Objects};
pub use super::unwind::{RBP, RSP, Registers};
use crate::{clock, cpu, fault, mem};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(what: u32, process: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut Entry) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut Entry) -> i32;
    fn GetThreadDescription(thread: *mut c_void, name: *mut *mut u16) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

pub const CAP: usize = 512 * 1024;

#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    size: u32,
    usage: u32,
    tid: u32,
    process: u32,
    level: i32,
    delta: i32,
    flags: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Answered,
    Exited,
    /// It could not be stopped, or its registers not read.
    Refused(i32),
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Answered => f.write_str("answered"),
            Self::Exited => f.write_str("exited"),
            Self::Refused(error) => write!(f, "could not be stopped (error {error})"),
        }
    }
}

#[derive(Debug)]
pub struct Thread {
    pub tid: i32,
    pub name: String,
    pub state: State,
    pub registers: Registers,
    pub stack: Vec<u8>,
    pub cpus: Vec<usize>,
}

/// There is nothing to install: Windows lets a thread stop another.
pub fn install() -> Result<(), String> {
    Ok(())
}

pub fn cpu_list(cpus: &[usize]) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < cpus.len() {
        let mut end = at;
        while end + 1 < cpus.len() && cpus[end + 1] == cpus[end] + 1 {
            end += 1;
        }
        if !out.is_empty() {
            out.push(',');
        }
        let _ = if end > at {
            write!(out, "{}-{}", cpus[at], cpus[end])
        } else {
            write!(out, "{}", cpus[at])
        };
        at = end + 1;
    }
    out
}

/// This process's threads, the calling one included.
pub(crate) fn tids() -> std::io::Result<Vec<u32>> {
    const THREADS: u32 = 4;
    let mut entry = Entry { size: 28, usage: 0, tid: 0, process: 0, level: 0, delta: 0, flags: 0 };
    let me = std::process::id();
    // SAFETY: a list of our own, closed below; `entry` says its size.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(THREADS, 0);
        if snapshot as isize == -1 {
            return Err(std::io::Error::last_os_error());
        }
        let mut out = Vec::new();
        let mut more = Thread32First(snapshot, &mut entry);
        while more != 0 {
            if entry.process == me {
                out.push(entry.tid);
            }
            entry.size = size_of::<Entry>() as u32;
            more = Thread32Next(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        Ok(out)
    }
}

pub(crate) fn name(tid: u32) -> String {
    super::opened(tid, super::QUERY_LIMITED_INFORMATION, |thread| {
        let mut name = std::ptr::null_mut();
        // SAFETY: a live handle; the name is Windows's own copy, ends in a zero, and is freed once
        // read.
        unsafe {
            if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
                return Ok(String::new());
            }
            let len = (0..).take_while(|&at| *name.add(at) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
            LocalFree(name.cast());
            Ok(text)
        }
    })
    .unwrap_or_default()
}

/// The registers of the stopped thread `tid` and how much of its stack is now in `room`.
fn copy(tid: u32, room: &mut [u8]) -> std::io::Result<(Registers, usize)> {
    let context = super::registers_of(tid, fault::Context::FULL)?;
    let registers = Registers::from_context(&context);
    let at = registers.rsp() as usize;
    let end = mem::stack_end(at).unwrap_or(at);
    let len = end.saturating_sub(at).min(room.len());
    Ok((registers, mem::copy_from(at, &mut room[..len])))
}

pub fn collect() -> Result<Vec<Thread>, String> {
    static COLLECTING: Mutex<()> = Mutex::new(());
    let _one = COLLECTING.lock().unwrap_or_else(|e| e.into_inner());
    let me = super::tid();
    let mut tids = tids().map_err(|e| format!("listing the threads: {e}"))?;
    tids.retain(|&tid| tid != me);
    tids.sort_unstable();
    let mut room = vec![0; CAP];
    let one = |&tid: &u32| {
        let mut thread = Thread {
            tid: tid as i32,
            name: name(tid),
            state: State::Exited,
            registers: Registers::default(),
            stack: Vec::new(),
            cpus: cpu::affinity(tid as i32).map(|set| set.iter().collect()).unwrap_or_default(),
        };
        const NO_SUCH_THREAD: i32 = 87;
        let failed = |error: std::io::Error| match error.raw_os_error().unwrap_or(0) {
            NO_SUCH_THREAD => State::Exited,
            error => State::Refused(error),
        };
        if let Err(error) = super::suspend(tid) {
            thread.state = failed(error);
            return thread;
        }
        let copied = copy(tid, &mut room);
        let _ = super::resume(tid);
        match copied {
            Ok((registers, len)) => {
                thread.state = State::Answered;
                thread.registers = registers;
                thread.stack = room[..len].to_vec();
            }
            Err(error) => thread.state = failed(error),
        }
        thread
    };
    Ok(tids.iter().map(one).collect())
}

/// ```text
/// LeVIak: stacks of N threads, T ms[, TAG]
///   thread TID "name" class CLASS|? [cpus LIST] STATE
///     #0  module+0xoffset [(frame pointer)]
///     stack cut | no unwind data | callback table
/// ```
pub fn dump(tag: Option<&str>) {
    eprint!("{}", report(tag));
}

pub fn report(tag: Option<&str>) -> String {
    let start = clock::monotonic();
    let threads = match collect() {
        Ok(threads) => threads,
        Err(e) => return format!("LeVIak: no stacks: {e}\n"),
    };
    let took = clock::monotonic().saturating_sub(start).as_millis();
    let objects = Objects::load();
    let mut out = format!(
        "LeVIak: stacks of {} threads, {took} ms{}\n",
        threads.len(),
        tag.map(|t| format!(", {t}")).unwrap_or_default()
    );
    for t in &threads {
        let class = super::info(t.tid as u32).map_or("?", |i| i.class.name());
        let cpus = if t.cpus.is_empty() {
            String::new()
        } else {
            format!(" cpus {}", cpu_list(&t.cpus))
        };
        let _ = writeln!(out, "  thread {} \"{}\" class {class}{cpus} {}", t.tid, t.name, t.state);
        if t.state != State::Answered {
            continue;
        }
        let stack = Copied { base: t.registers.rsp(), bytes: &t.stack };
        let walk = unwind::walk(t.registers, &stack, &objects);
        for (i, f) in walk.frames.iter().enumerate() {
            let lookup = if i == 0 { f.pc } else { f.pc.wrapping_sub(1) };
            let how = if f.how == How::FramePointer { " (frame pointer)" } else { "" };
            let _ = writeln!(out, "    #{i:<3}{}{how}", objects.name(f.pc, lookup));
        }
        if let Some(why) = walk.end {
            let _ = writeln!(out, "    {why}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use super::*;
    use crate::wait::{Event, Waitable};

    #[inline(never)]
    fn waits(never: &Event, span: Duration) -> bool {
        std::hint::black_box(never.wait(Some(span)))
    }

    #[test]
    fn a_waiting_thread_s_stack_is_walked_to_its_start_and_its_wait_lasts_as_long() {
        const TIMEOUT: Duration = Duration::from_millis(60);
        let stop = Arc::new(AtomicBool::new(false));
        let never = Arc::new(Event::new(false, false));
        let (tx, rx) = mpsc::channel();
        let waiter = {
            let (stop, never) = (stop.clone(), never.clone());
            let body = move || {
                tx.send(super::super::tid()).unwrap();
                while !stop.load(Ordering::Acquire) {
                    let start = clock::monotonic();
                    assert!(!waits(&never, TIMEOUT));
                    let took = clock::monotonic().saturating_sub(start);
                    assert!(took >= TIMEOUT, "ended after {took:?}");
                }
            };
            std::thread::Builder::new().name("collected".into()).spawn(body).unwrap()
        };
        let tid = rx.recv().unwrap() as i32;
        for _ in 0..3 {
            while !crate::futex::sleeping(tid as u32).contains(&(never.word().as_ptr() as usize)) {
                std::thread::yield_now();
            }
            let threads = collect().unwrap();
            let thread = threads.iter().find(|t| t.tid == tid).unwrap();
            assert_eq!((thread.state, thread.name.as_str()), (State::Answered, "collected"));
            let stack = Copied { base: thread.registers.rsp(), bytes: &thread.stack };
            let walk = unwind::walk(thread.registers, &stack, &Objects::load());
            assert_eq!(walk.end, None, "{walk:#x?}");
            assert!(walk.frames.iter().skip(1).all(|f| f.how == How::Cfi), "{walk:#x?}");
            let names: Vec<String> =
                walk.frames.iter().map(|f| Objects::load().name(f.pc, f.pc)).collect();
            assert!(names[0].starts_with("ntdll.dll+"), "{names:?}");
            assert!(names.last().unwrap().starts_with("ntdll.dll+"), "{names:?}");
            assert!(names.iter().any(|n| n.starts_with("leviak_windows")), "{names:?}");
        }
        stop.store(true, Ordering::Release);
        waiter.join().unwrap();
    }

    #[test]
    fn a_thread_that_is_gone_is_said_to_be() {
        let tid = std::thread::spawn(super::super::tid).join().unwrap();
        assert!(super::super::suspend(tid).is_err());
        assert_eq!(cpu_list(&[0, 1, 2, 5, 7, 8]), "0-2,5,7-8");
    }
}
