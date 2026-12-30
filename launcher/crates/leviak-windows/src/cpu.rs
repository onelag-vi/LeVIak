
use std::ffi::c_void;
use std::{fmt, io};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLogicalProcessorInformationEx(which: u32, out: *mut u8, len: *mut u32) -> i32;
    fn GetSystemCpuSetInformation(
        out: *mut u8,
        len: u32,
        needed: *mut u32,
        process: *mut c_void,
        flags: u32,
    ) -> i32;
    fn GetActiveProcessorGroupCount() -> u16;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetProcessAffinityMask(process: *mut c_void, ours: *mut usize, all: *mut usize) -> i32;
    fn GetCurrentThread() -> *mut c_void;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetThreadGroupAffinity(thread: *mut c_void, now: *mut GroupAffinity) -> i32;
    fn SetThreadGroupAffinity(
        thread: *mut c_void,
        wanted: *const GroupAffinity,
        was: *mut GroupAffinity,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GroupAffinity {
    mask: u64,
    group: u16,
    reserved: [u16; 3],
}

const GROUP: usize = 64;

pub const MAX_CPUS: usize = 1024;
pub const MIN_TITLE_CPUS: usize = 8;
pub const MIN_WORKER_CPUS: usize = 2;
pub const IO_MAX: usize = 8;
pub const IO_MIN: usize = 2;

/// CPU `c` is number `c % 64` of Windows's processor group `c / 64`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CpuSet {
    bits: [u64; MAX_CPUS / 64],
}

impl From<GroupAffinity> for CpuSet {
    fn from(affinity: GroupAffinity) -> CpuSet {
        let mut set = CpuSet::new();
        if let Some(word) = set.bits.get_mut(usize::from(affinity.group)) {
            *word = affinity.mask;
        }
        set
    }
}

impl From<crate::sys::CpuMask> for CpuSet {
    fn from(bits: crate::sys::CpuMask) -> CpuSet {
        CpuSet { bits }
    }
}

impl From<CpuSet> for crate::sys::CpuMask {
    fn from(set: CpuSet) -> crate::sys::CpuMask {
        set.bits
    }
}

impl Default for CpuSet {
    fn default() -> CpuSet {
        CpuSet::new()
    }
}

impl CpuSet {
    pub const fn new() -> CpuSet {
        CpuSet {
            bits: [0; MAX_CPUS / 64],
        }
    }

    pub fn insert(&mut self, cpu: usize) {
        if cpu < MAX_CPUS {
            self.bits[cpu / 64] |= 1 << (cpu % 64);
        }
    }

    pub fn contains(&self, cpu: usize) -> bool {
        cpu < MAX_CPUS && self.bits[cpu / 64] >> (cpu % 64) & 1 != 0
    }

    pub fn len(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.bits.iter().all(|&w| w == 0)
    }

    pub fn first(&self) -> Option<usize> {
        self.iter().next()
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..MAX_CPUS).filter(|&c| self.contains(c))
    }

    pub fn and(&self, other: &CpuSet) -> CpuSet {
        let mut out = *self;
        for (a, b) in out.bits.iter_mut().zip(other.bits) {
            *a &= b;
        }
        out
    }

    pub fn or(&self, other: &CpuSet) -> CpuSet {
        let mut out = *self;
        for (a, b) in out.bits.iter_mut().zip(other.bits) {
            *a |= b;
        }
        out
    }

    pub fn without(&self, other: &CpuSet) -> CpuSet {
        let mut out = *self;
        for (a, b) in out.bits.iter_mut().zip(other.bits) {
            *a &= !b;
        }
        out
    }

    pub fn parse_list(text: &str) -> Option<CpuSet> {
        let mut set = CpuSet::new();
        let text = text.trim();
        if text.is_empty() {
            return Some(set);
        }
        for part in text.split(',') {
            let (lo, hi) = match part.split_once('-') {
                Some((lo, hi)) => (
                    lo.trim().parse::<usize>().ok()?,
                    hi.trim().parse::<usize>().ok()?,
                ),
                None => {
                    let n = part.trim().parse::<usize>().ok()?;
                    (n, n)
                }
            };
            if lo > hi || hi >= MAX_CPUS {
                return None;
            }
            (lo..=hi).for_each(|c| set.insert(c));
        }
        Some(set)
    }
}

impl FromIterator<usize> for CpuSet {
    fn from_iter<I: IntoIterator<Item = usize>>(iter: I) -> CpuSet {
        let mut set = CpuSet::new();
        iter.into_iter().for_each(|c| set.insert(c));
        set
    }
}

impl fmt::Display for CpuSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        let mut cpus = self.iter().peekable();
        while let Some(lo) = cpus.next() {
            let mut hi = lo;
            while cpus.peek() == Some(&(hi + 1)) {
                hi = cpus.next().unwrap_or(hi);
            }
            if !first {
                f.write_str(",")?;
            }
            first = false;
            if lo == hi {
                write!(f, "{lo}")?;
            } else {
                write!(f, "{lo}-{hi}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for CpuSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CpuSet({self})")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Only,
    Performance,
    Efficiency,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub id: usize,
    pub siblings: CpuSet,
    pub core_id: Option<u32>,
    pub cluster_id: Option<i64>,
    pub l3: Option<usize>,
    pub kind: Kind,
    pub base_khz: Option<u64>,
    /// The scheduling class, Windows's own ranking of the cores: higher is preferred. It differs
    /// between cores that are all alike, so it does not decide a kind.
    pub highest_perf: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct L3 {
    pub cpus: CpuSet,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topology {
    pub cpus: Vec<Cpu>,
    pub l3: Vec<L3>,
}

impl Topology {
    pub fn online(&self) -> CpuSet {
        self.cpus.iter().map(|c| c.id).collect()
    }

    pub fn cores_in(&self, set: &CpuSet) -> usize {
        let mut seen: Vec<CpuSet> = Vec::new();
        for cpu in self.cpus.iter().filter(|c| set.contains(c.id)) {
            if !seen.contains(&cpu.siblings) {
                seen.push(cpu.siblings);
            }
        }
        seen.len()
    }

    fn of_kind(&self, kind: Kind) -> CpuSet {
        self.cpus
            .iter()
            .filter(|c| c.kind == kind)
            .map(|c| c.id)
            .collect()
    }
}

/// The records of variable length at the start of `bytes`, whose length is the `u32` at `len_at`
/// in each.
fn records(bytes: &[u8], len_at: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = bytes;
    std::iter::from_fn(move || {
        let len = u32_at(rest, len_at)? as usize;
        if len == 0 {
            return None;
        }
        let (record, after) = rest.split_at_checked(len)?;
        rest = after;
        Some(record)
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The CPUs of a record that counts its groups at `count_at` and lists them right after. A count
/// of zero, from a Windows that knew only one, is one.
fn cpus_at(record: &[u8], count_at: usize) -> CpuSet {
    let count = usize::from(u16_at(record, count_at).unwrap_or(0)).max(1);
    let groups = record.get(count_at + 2..).unwrap_or_default().as_chunks::<16>().0;
    groups.iter().take(count).fold(CpuSet::new(), |set, at| {
        let mask = at[..8].try_into().map_or(0, u64::from_le_bytes);
        let group = u16_at(at, 8).unwrap_or(0);
        set.or(&CpuSet::from(GroupAffinity { mask, group, reserved: [0; 3] }))
    })
}

const CORE: u32 = 0;
const CACHE: u32 = 2;
const MODULE: u32 = 7;
const ALL: u32 = 0xffff;

/// `topology` as `GetLogicalProcessorInformationEx` writes it, `rankings` as
/// `GetSystemCpuSetInformation` does.
fn parse(topology: &[u8], rankings: &[u8]) -> Topology {
    const INSTRUCTION: u32 = 1;
    let mut out = Topology::default();
    let mut classes = Vec::new();
    let of = |what| records(topology, 4).filter(move |r| u32_at(r, 0) == Some(what));
    for (core, record) in of(CORE).enumerate() {
        let siblings = cpus_at(record, 30);
        for id in siblings.iter() {
            classes.push(record[9]);
            out.cpus.push(Cpu {
                id,
                siblings,
                core_id: Some(core as u32),
                cluster_id: None,
                l3: None,
                kind: Kind::Only,
                base_khz: None,
                highest_perf: None,
            });
        }
    }
    let best = classes.iter().max();
    if classes.iter().min() != best {
        for (cpu, class) in out.cpus.iter_mut().zip(&classes) {
            cpu.kind = if Some(class) == best {
                Kind::Performance
            } else {
                Kind::Efficiency
            };
        }
    }
    for record in of(CACHE) {
        if record.get(8) != Some(&3) || u32_at(record, 16) == Some(INSTRUCTION) {
            continue;
        }
        let cpus = cpus_at(record, 38);
        if cpus.is_empty() || out.l3.iter().any(|l3| l3.cpus == cpus) {
            continue;
        }
        for cpu in out.cpus.iter_mut().filter(|c| cpus.contains(c.id)) {
            cpu.l3 = Some(out.l3.len());
        }
        out.l3.push(L3 { cpus, size: u64::from(u32_at(record, 12).unwrap_or(0)) });
    }
    for (module, record) in of(MODULE).enumerate() {
        let cpus = cpus_at(record, 30);
        for cpu in out.cpus.iter_mut().filter(|c| cpus.contains(c.id)) {
            cpu.cluster_id = Some(module as i64);
        }
    }
    for record in records(rankings, 0).filter(|r| u32_at(r, 4) == Some(0)) {
        let (Some(group), Some(&number), Some(&class)) =
            (u16_at(record, 12), record.get(14), record.get(20))
        else {
            continue;
        };
        let id = usize::from(group) * GROUP + usize::from(number);
        if let Some(cpu) = out.cpus.iter_mut().find(|c| c.id == id) {
            cpu.highest_perf = Some(u64::from(class));
        }
    }
    out.cpus.sort_by_key(|c| c.id);
    out
}

/// What `fill` writes into a buffer it says the length of; empty when it refuses.
fn filled(mut fill: impl FnMut(&mut [u8], &mut u32) -> bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    // A CPU may come between asking for the length and for the rest.
    for _ in 0..8 {
        let mut len = bytes.len() as u32;
        if fill(&mut bytes, &mut len) && !bytes.is_empty() {
            bytes.truncate(len as usize);
            return bytes;
        }
        if len as usize <= bytes.len() {
            break;
        }
        bytes.resize(len as usize, 0);
    }
    Vec::new()
}

pub fn read() -> Topology {
    let topology = filled(|out, len| {
        // SAFETY: writes at most `len` bytes, the buffer's length, and the length needed to `len`.
        unsafe { GetLogicalProcessorInformationEx(ALL, out.as_mut_ptr(), len) != 0 }
    });
    let rankings = filled(|out, needed| {
        let (len, ours) = (out.len() as u32, std::ptr::null_mut());
        // SAFETY: as above, with the buffer's length apart from the one needed.
        unsafe { GetSystemCpuSetInformation(out.as_mut_ptr(), len, needed, ours, 0) != 0 }
    });
    parse(&topology, &rankings)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Domains { sim: usize, render: usize },
    Domain(usize),
    PerformanceCores,
    OneDomain,
    TooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub sim: CpuSet,
    pub render: CpuSet,
    pub workers: CpuSet,
    pub io_workers: usize,
    pub why: Why,
}

impl Placement {
    pub fn partitioned(&self) -> bool {
        self.sim != self.workers
    }

    pub fn all(&self) -> CpuSet {
        self.sim.or(&self.render).or(&self.workers)
    }
}

fn io_count(topology: &Topology, set: &CpuSet) -> usize {
    topology
        .cores_in(set)
        .clamp(1, IO_MAX)
        .max(IO_MIN.min(set.len()))
}

pub fn place(topology: &Topology, allowed: &CpuSet) -> Placement {
    let online = topology.online();
    let usable = match online.and(allowed) {
        none if none.is_empty() => online,
        some => some,
    };
    let whole = |why| Placement {
        sim: usable,
        render: usable,
        workers: usable,
        io_workers: io_count(topology, &usable),
        why,
    };
    let mut domains: Vec<(usize, CpuSet)> = Vec::new();
    for (i, d) in topology.l3.iter().enumerate() {
        let cpus = d.cpus.and(&usable);
        if !cpus.is_empty() && !domains.iter().any(|(_, c)| *c == cpus) {
            domains.push((i, cpus));
        }
    }
    if domains.len() >= 2 {
        let Some((sim_at, sim)) = largest(topology, &domains, None) else {
            return whole(Why::TooSmall);
        };
        let rest = usable.without(&sim);
        if rest.len() < MIN_WORKER_CPUS {
            return whole(Why::TooSmall);
        }
        let Some((render_at, render)) = largest(topology, &domains, Some(sim_at)) else {
            return Placement {
                sim,
                render: sim,
                workers: rest,
                io_workers: io_count(topology, &rest),
                why: Why::Domain(sim_at),
            };
        };
        let workers = match rest.without(&render) {
            apart if apart.len() >= MIN_WORKER_CPUS => apart,
            _ => rest,
        };
        return Placement {
            sim,
            render,
            workers,
            io_workers: io_count(topology, &workers),
            why: Why::Domains {
                sim: sim_at,
                render: render_at,
            },
        };
    }
    let performance = topology.of_kind(Kind::Performance).and(&usable);
    let efficiency = topology.of_kind(Kind::Efficiency).and(&usable);
    if !performance.is_empty() && !efficiency.is_empty() {
        if efficiency.len() < MIN_WORKER_CPUS {
            return whole(Why::TooSmall);
        }
        return Placement {
            sim: usable,
            render: usable,
            workers: efficiency,
            io_workers: io_count(topology, &efficiency),
            why: Why::PerformanceCores,
        };
    }
    whole(Why::OneDomain)
}

fn largest(
    topology: &Topology,
    domains: &[(usize, CpuSet)],
    besides: Option<usize>,
) -> Option<(usize, CpuSet)> {
    domains
        .iter()
        .filter(|(i, cpus)| Some(*i) != besides && cpus.len() >= MIN_TITLE_CPUS)
        .max_by_key(|(i, cpus)| {
            (
                topology.l3[*i].size,
                cpus.len(),
                std::cmp::Reverse(cpus.first()),
            )
        })
        .copied()
}

/// The CPUs this process may use, empty when Windows does not say: with more than one processor
/// group it answers for one of them only.
pub fn allowed() -> CpuSet {
    let (mut ours, mut all) = (0, 0);
    // SAFETY: the process's own pseudo-handle and two valid out-pointers.
    let told = unsafe {
        GetActiveProcessorGroupCount() == 1
            && GetProcessAffinityMask(GetCurrentProcess(), &mut ours, &mut all) != 0
    };
    if !told {
        return CpuSet::new();
    }
    CpuSet::from(GroupAffinity { mask: ours as u64, ..Default::default() })
}

/// Runs `call` on a handle to thread `tid`, or to the calling thread for zero. `call` returns
/// zero when it fails, as Windows does.
fn with_thread(tid: i32, call: impl FnOnce(*mut c_void) -> i32) -> io::Result<()> {
    const SET_AND_QUERY_INFORMATION: u32 = 0x20 | 0x40;
    let done = |ok: i32| if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) };
    if tid == 0 {
        // SAFETY: takes nothing and returns a pseudo-handle, never closed.
        return done(call(unsafe { GetCurrentThread() }));
    }
    // SAFETY: integers only.
    let thread = unsafe { OpenThread(SET_AND_QUERY_INFORMATION, 0, tid as u32) };
    if thread.is_null() {
        return Err(io::Error::last_os_error());
    }
    let result = done(call(thread));
    // SAFETY: opened above, and closed once.
    unsafe { CloseHandle(thread) };
    result
}

/// The CPUs thread `tid` may run on; zero is the calling thread.
pub fn affinity(tid: i32) -> io::Result<CpuSet> {
    let mut now = GroupAffinity::default();
    // SAFETY: a live handle and a valid out-pointer.
    with_thread(tid, |thread| unsafe { GetThreadGroupAffinity(thread, &mut now) })?;
    Ok(now.into())
}

/// Confines thread `tid`, or the calling one for zero, to `cpus`. Windows confines a thread within
/// one processor group: of a set over several, the one it has most CPUs in.
pub fn pin(tid: i32, cpus: &CpuSet) -> io::Result<()> {
    let most = cpus.bits.iter().enumerate().rev().max_by_key(|(_, mask)| mask.count_ones());
    let Some((group, &mask)) = most.filter(|&(_, &mask)| mask != 0) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let wanted = GroupAffinity { mask, group: group as u16, reserved: [0; 3] };
    // SAFETY: a live handle, a valid pointer, and a null one for what it was.
    with_thread(tid, |thread| unsafe {
        SetThreadGroupAffinity(thread, &wanted, std::ptr::null_mut())
    })
}

pub fn pin_current(cpus: &CpuSet) -> io::Result<()> {
    pin(0, cpus)
}

pub fn unpin_current() -> io::Result<()> {
    pin_current(&host().1.all())
}

pub fn host() -> &'static (Topology, Placement) {
    static HOST: std::sync::OnceLock<(Topology, Placement)> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let topology = read();
        let placement = place(&topology, &allowed());
        (topology, placement)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(list: &str) -> CpuSet {
        CpuSet::parse_list(list).unwrap()
    }

    /// A record as Windows writes it: `body` from offset 8, then, at `count_at`, the groups.
    fn record(what: u32, body: &[u8], count_at: usize, cpus: &CpuSet) -> Vec<u8> {
        let mut out = what.to_le_bytes().to_vec();
        out.extend([0; 4]);
        out.extend(body);
        out.resize(count_at + 2, 0);
        let groups = cpus.bits.iter().enumerate().filter(|&(_, &mask)| mask != 0);
        let mut count = 0_u16;
        for (group, mask) in groups {
            out.extend(mask.to_le_bytes());
            out.extend((group as u64).to_le_bytes());
            count += 1;
        }
        out[count_at..][..2].copy_from_slice(&count.to_le_bytes());
        let len = out.len() as u32;
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out
    }

    fn core(class: u8, cpus: &str) -> Vec<u8> {
        record(CORE, &[1, class], 30, &set(cpus))
    }

    fn cache(level: u8, mib: u32, cpus: &str) -> Vec<u8> {
        let mut body = vec![level, 16, 64, 0];
        body.extend((mib << 20).to_le_bytes());
        record(CACHE, &body, 38, &set(cpus))
    }

    /// Cores of two CPUs each, `first` to `last`, of one class.
    fn pairs(class: u8, first: usize, last: usize) -> Vec<Vec<u8>> {
        (first..=last).step_by(2).map(|c| core(class, &format!("{c}-{}", c + 1))).collect()
    }

    #[test]
    fn two_caches_split_the_simulation_from_the_render_and_the_larger_one_is_first() {
        let mut all = pairs(0, 0, 31);
        all.extend([cache(2, 1, "0-1"), cache(3, 32, "0-15"), cache(3, 96, "16-31")]);
        let topology = parse(&all.concat(), &[]);
        assert_eq!((topology.cpus.len(), topology.l3.len()), (32, 2));
        assert_eq!(topology.cores_in(&set("0-15")), 8);
        assert!(topology.cpus.iter().all(|c| c.kind == Kind::Only));
        let placement = place(&topology, &CpuSet::new());
        assert_eq!(placement.why, Why::Domains { sim: 1, render: 0 });
        assert_eq!((placement.sim, placement.render), (set("16-31"), set("0-15")));
        assert_eq!(placement.workers, set("0-15"));
    }

    #[test]
    fn workers_go_to_the_efficiency_cores_under_one_cache() {
        let mut all = pairs(1, 0, 15);
        all.extend((16..24).map(|c| core(0, &c.to_string())));
        all.push(cache(3, 30, "0-23"));
        let topology = parse(&all.concat(), &[]);
        assert_eq!(topology.cpus[15].kind, Kind::Performance);
        assert_eq!(topology.cpus[16].kind, Kind::Efficiency);
        let placement = place(&topology, &set("0-19"));
        assert_eq!(placement.why, Why::PerformanceCores);
        assert_eq!((placement.sim, placement.workers), (set("0-19"), set("16-19")));
    }

    #[test]
    fn cpus_past_the_first_group_and_damaged_records_are_read() {
        let mut all = [core(0, "0-1"), core(0, "64-65")].concat();
        let whole = parse(&all, &[]);
        assert_eq!(whole.online(), set("0-1,64-65"));
        all.truncate(all.len() - 1);
        assert_eq!(parse(&all, &[]).online(), set("0-1"));
        assert_eq!(parse(&[0; 64], &[0; 64]), Topology::default());
    }

    #[test]
    fn this_machine_is_read_whole() {
        let (topology, placement) = host();
        let logical = std::thread::available_parallelism().unwrap().get();
        assert_eq!(placement.all().len(), logical);
        for cpu in &topology.cpus {
            assert!(cpu.siblings.contains(cpu.id));
            assert!(cpu.highest_perf.is_some(), "CPU {} has no ranking", cpu.id);
        }
    }

    #[test]
    fn a_pinned_thread_stays_where_it_was_put_and_those_it_starts_do_not() {
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn GetCurrentProcessorNumber() -> u32;
        }
        let all = host().1.all();
        let last = all.iter().last().unwrap();
        let one: CpuSet = [last].into_iter().collect();
        std::thread::spawn(move || {
            pin_current(&one).unwrap();
            assert_eq!(affinity(0).unwrap(), one);
            for _ in 0..100 {
                std::thread::yield_now();
                // SAFETY: takes nothing.
                assert_eq!(unsafe { GetCurrentProcessorNumber() } as usize, last % GROUP);
            }
            let class = crate::thread::Class::Io;
            let born = crate::thread::spawn(class, "born", 0, || affinity(0).unwrap()).unwrap();
            assert!(all.len() == 1 || born.join().unwrap() != one, "a pin was inherited");
            unpin_current().unwrap();
            assert_ne!(affinity(0).unwrap().len(), usize::from(all.len() > 1));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn another_thread_is_pinned_by_its_tid_and_a_set_it_cannot_have_is_refused() {
        let one: CpuSet = host().1.all().iter().take(1).collect();
        let (send, get) = std::sync::mpsc::channel::<()>();
        let (told, hear) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            told.send(crate::thread::tid() as i32).unwrap();
            get.recv().unwrap();
            affinity(0).unwrap()
        });
        let tid = hear.recv().unwrap();
        pin(tid, &one).unwrap();
        assert_eq!(affinity(tid).unwrap(), one);
        assert!(pin(tid, &CpuSet::new()).is_err());
        assert!(pin(tid, &set("1023")).is_err());
        send.send(()).unwrap();
        assert_eq!(other.join().unwrap(), one);
    }
}
