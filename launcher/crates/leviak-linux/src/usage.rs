//! Processor time used.

fn read(clock: libc::clockid_t) -> Option<u64> {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out-pointer.
    (unsafe { libc::clock_gettime(clock, &mut t) } == 0)
        .then(|| t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64)
}

/// Processor time the calling thread has used, in nanoseconds.
pub fn thread_ns() -> Option<u64> {
    read(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// As [`thread_ns`], of the whole process.
pub fn process_ns() -> Option<u64> {
    read(libc::CLOCK_PROCESS_CPUTIME_ID)
}

/// Faults the calling thread has taken that read nothing from a disk; 0 if unknown.
pub fn thread_faults() -> u64 {
    // SAFETY: an all-zero `rusage` is valid, and `getrusage` only writes it.
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `u` is a valid out pointer for the call.
    if unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut u) } != 0 {
        return 0;
    }
    u.ru_minflt as u64
}

fn field(text: &str, name: &str) -> Option<u64> {
    let rest = text.lines().find_map(|line| line.strip_prefix(name))?;
    let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

/// Memory the process holds, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resident {
    pub now: u64,
    pub peak: u64,
}

fn parse_resident(status: &str) -> Option<Resident> {
    Some(Resident { now: field(status, "VmRSS:")?, peak: field(status, "VmHWM:")? })
}

pub fn resident() -> Option<Resident> {
    parse_resident(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// The next [`Resident::peak`] is the one since this call.
pub fn forget_peak() {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
}

/// The machine's memory, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What can be had without paging out.
    pub available: u64,
}

fn parse_memory(meminfo: &str) -> Option<Memory> {
    Some(Memory { total: field(meminfo, "MemTotal:")?, available: field(meminfo, "MemAvailable:")? })
}

pub fn memory() -> Option<Memory> {
    parse_memory(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// The share of the last ten seconds, in percent, in which some thread waited for a processor, and
/// for memory; 0 where the kernel does not say.
pub fn pressure() -> (f32, f32) {
    let some = |path| {
        let text = std::fs::read_to_string(path).ok()?;
        text.split_whitespace().find_map(|field| field.strip_prefix("avg10=")?.parse().ok())
    };
    (some("/proc/pressure/cpu").unwrap_or(0.), some("/proc/pressure/memory").unwrap_or(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_counts_are_in_bytes() {
        let status = "Name:\tx\nVmHWM:\t    2048 kB\nVmRSS:\t    1024 kB\n";
        assert_eq!(parse_resident(status), Some(Resident { now: 1 << 20, peak: 2 << 20 }));
        assert_eq!(parse_resident("VmRSS:\t1 kB\n"), None);
        let memory = "MemTotal:       16 kB\nMemFree:        1 kB\nMemAvailable:   8 kB\n";
        assert_eq!(parse_memory(memory), Some(Memory { total: 16 << 10, available: 8 << 10 }));
    }
}
