//! What the process has used: processor time and memory.

use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn get(self) -> u64 {
        u64::from(self.high) << 32 | u64::from(self.low)
    }
}

#[repr(C)]
#[derive(Default)]
struct Counters {
    size: u32,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    pools: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
}

#[repr(C)]
#[derive(Default)]
struct Status {
    size: u32,
    load: u32,
    total: u64,
    available: u64,
    total_commit: u64,
    available_commit: u64,
    addresses: [u64; 3],
}

type Times = unsafe extern "system" fn(*mut c_void, *mut FileTime, *mut FileTime, *mut FileTime, *mut FileTime) -> i32;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetCurrentThread() -> *mut c_void;
    fn GetProcessTimes(of: *mut c_void, made: *mut FileTime, ended: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GetThreadTimes(of: *mut c_void, made: *mut FileTime, ended: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn QueryThreadCycleTime(thread: *mut c_void, cycles: *mut u64) -> i32;
    fn QueryProcessCycleTime(process: *mut c_void, cycles: *mut u64) -> i32;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn K32GetProcessMemoryInfo(process: *mut c_void, out: *mut Counters, size: u32) -> i32;
    fn GlobalMemoryStatusEx(out: *mut Status) -> i32;
}

/// Processor time used, and when its user began; both in [`Cpu::PER_SECOND`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub used: u64,
    pub started: u64,
}

impl Cpu {
    pub const PER_SECOND: u64 = 10_000_000;
}

/// # Safety
/// `of` is a live handle of the kind `times` takes.
unsafe fn times(times: Times, of: *mut c_void) -> Option<Cpu> {
    let [mut made, mut ended, mut kernel, mut user] = [FileTime::default(); 4];
    // SAFETY: the caller's contract, and valid out-pointers.
    let ok = unsafe { times(of, &mut made, &mut ended, &mut kernel, &mut user) } != 0;
    ok.then(|| Cpu { used: kernel.get() + user.get(), started: made.get() })
}

/// Counted by the timer interrupt: good over a second, not over a frame.
pub fn process() -> Option<Cpu> {
    // SAFETY: this process's pseudo-handle.
    unsafe { times(GetProcessTimes, GetCurrentProcess()) }
}

/// As [`process`], of each live thread, with its name.
pub fn threads() -> Vec<(u32, String, Cpu)> {
    const QUERY: u32 = 0x800;
    let tids = crate::thread::collect::tids().unwrap_or_default();
    tids.into_iter()
        .filter_map(|tid| {
            // SAFETY: any number may be asked for; a thread that ended gives null.
            let thread = unsafe { OpenThread(QUERY, 0, tid) };
            if thread.is_null() {
                return None;
            }
            // SAFETY: the handle just opened, closed once.
            let cpu = unsafe {
                let cpu = times(GetThreadTimes, thread);
                CloseHandle(thread);
                cpu
            };
            Some((tid, crate::thread::collect::name(tid), cpu?))
        })
        .collect()
}

/// Cycles a second of the counter the cycle times are kept in: the time-stamp counter.
fn cycles_per_second() -> f64 {
    static RATE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *RATE.get_or_init(|| {
        // SAFETY: every x86-64 processor has the counter.
        let now = || unsafe { (std::arch::x86_64::_rdtsc(), std::time::Instant::now()) };
        let (from, began) = now();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let (to, ended) = now();
        (to.wrapping_sub(from)) as f64 / (ended - began).as_secs_f64()
    })
}

fn nanos(cycles: u64) -> u64 {
    (cycles as f64 * 1e9 / cycles_per_second()) as u64
}

/// Processor time the calling thread has used, in nanoseconds, to the cycle.
pub fn thread_ns() -> Option<u64> {
    let mut cycles = 0;
    // SAFETY: this thread's pseudo-handle and a valid out-pointer.
    (unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } != 0).then(|| nanos(cycles))
}

/// As [`thread_ns`], of the whole process.
pub fn process_ns() -> Option<u64> {
    let mut cycles = 0;
    // SAFETY: this process's pseudo-handle and a valid out-pointer.
    (unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) } != 0).then(|| nanos(cycles))
}

/// Memory the process holds, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resident {
    pub now: u64,
    pub peak: u64,
    /// What the process alone holds, in memory or in the paging file.
    pub private: u64,
}

fn counters() -> Option<Counters> {
    let mut counters = Counters { size: size_of::<Counters>() as u32, ..Counters::default() };
    // SAFETY: this process's pseudo-handle, and an out-pointer of the size given.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.size) } != 0;
    ok.then_some(counters)
}

pub fn resident() -> Option<Resident> {
    counters().map(|counters| Resident {
        now: counters.working_set as u64,
        peak: counters.peak_working_set as u64,
        private: counters.pagefile as u64,
    })
}

/// Windows keeps a process's peak for good: this does nothing.
pub fn forget_peak() {}

/// Faults taken; 0 if unknown. Windows counts them for the whole process alone.
pub fn thread_faults() -> u64 {
    counters().map_or(0, |counters| counters.faults.into())
}

/// The share of the last ten seconds in which some thread waited for a processor, and for memory:
/// Windows does not say, so 0.
pub fn pressure() -> (f32, f32) {
    (0., 0.)
}

/// The machine's memory, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What can be had without paging out: no more than Windows still lets be committed.
    pub available: u64,
}

pub fn memory() -> Option<Memory> {
    let mut status = Status { size: size_of::<Status>() as u32, ..Status::default() };
    // SAFETY: an out-pointer whose size it states.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    ok.then(|| Memory { total: status.total, available: status.available.min(status.available_commit) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_shows_in_the_threads_and_the_processs_time_and_sleep_does_not() {
        cycles_per_second();
        let before = (thread_ns().unwrap(), process_ns().unwrap());
        let began = std::time::Instant::now();
        while began.elapsed().as_millis() < 60 {
            std::hint::spin_loop();
        }
        let worked = thread_ns().unwrap() - before.0;
        assert!((5_000_000..120_000_000).contains(&worked), "{worked} ns");
        assert!(process_ns().unwrap() - before.1 >= worked / 2);
        let before = thread_ns().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(thread_ns().unwrap() - before < 25_000_000);
        let me = crate::thread::tid();
        assert!(threads().iter().any(|(tid, _, cpu)| *tid == me && cpu.started != 0));
        assert!(process().unwrap().used > 0);
    }

    #[test]
    fn memory_is_counted() {
        let (resident, memory) = (resident().unwrap(), memory().unwrap());
        assert!(resident.now > 0 && resident.peak >= resident.now && resident.private > 0);
        assert!(memory.available > 0 && memory.available < memory.total);
    }
}
