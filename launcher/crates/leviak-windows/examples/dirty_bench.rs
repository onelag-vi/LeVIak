//! What it costs on Windows to learn which pages were written, way by way, and whether the way by
//! faults ever loses a write. Run with `--release`.

#[cfg(windows)]
fn main() {
    bench::main();
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod bench {
    use std::ffi::c_void;
    use std::ops::Range;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
    use std::thread;
    use std::time::Instant;

    use leviak_windows::mem::{Access, PAGE, os};

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: Handler) -> *mut c_void;
        fn VirtualAlloc(at: *mut c_void, len: usize, kind: u32, protect: u32) -> *mut c_void;
        fn GetWriteWatch(
            flags: u32,
            base: *mut c_void,
            len: usize,
            out: *mut usize,
            count: *mut usize,
            grain: *mut u32,
        ) -> u32;
    }
    type Handler = unsafe extern "system" fn(*mut Pointers) -> i32;

    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *mut c_void,
    }
    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const Record,
        address: usize,
        count: u32,
        /// For an access violation: 1 for a write, then the address.
        information: [usize; 15],
    }

    const PAGES: usize = 1 << 16;
    const DIRTY: u8 = 1;
    const LOCKED: u8 = 2;
    static STATE: [AtomicU8; PAGES] = [const { AtomicU8::new(0) }; PAGES];
    static BASE: AtomicUsize = AtomicUsize::new(0);
    static AROUND: AtomicUsize = AtomicUsize::new(1);
    static FAULTS: AtomicU64 = AtomicU64::new(0);

    fn lock(page: usize) -> u8 {
        loop {
            let was = STATE[page].fetch_or(LOCKED, Acquire);
            if was & LOCKED == 0 {
                return was;
            }
            std::hint::spin_loop();
        }
    }

    fn span(pages: &Range<usize>) -> Range<usize> {
        let base = BASE.load(Relaxed);
        base + pages.start * PAGE..base + pages.end * PAGE
    }

    /// Opens the faulting page and those around it. The page is marked before its lock goes, so a
    /// listing made after any write it let through waits for the mark.
    unsafe extern "system" fn on_fault(pointers: *mut Pointers) -> i32 {
        // SAFETY: Windows passes a live record.
        let record = unsafe { &*(*pointers).record };
        let at = record.information[1].wrapping_sub(BASE.load(Relaxed));
        if record.code != 0xc000_0005 || record.information[0] != 1 || at >= PAGES * PAGE {
            return 0;
        }
        let around = AROUND.load(Relaxed);
        let first = at / PAGE / around * around;
        let pages = first..first + around;
        let opened = pages.clone().fold(true, |all, page| all & (lock(page) & DIRTY != 0));
        if !opened {
            FAULTS.fetch_add(1, Relaxed);
            // SAFETY: the bench's own pages, only opened further.
            if unsafe { os::protect(&span(&pages), os::PAGE_READWRITE) }.is_err() {
                std::process::abort();
            }
        }
        for page in pages {
            STATE[page].store(DIRTY, Release);
        }
        -1
    }

    /// The pages written since the last call, closed again before they are listed.
    fn drain(out: &mut Vec<usize>) {
        out.clear();
        let mut page = 0;
        while page < PAGES {
            let start = page;
            while page < PAGES && STATE[page].load(Acquire) != 0 {
                if lock(page) & DIRTY == 0 {
                    STATE[page].store(0, Release);
                    break;
                }
                page += 1;
            }
            if page > start {
                // SAFETY: the bench's own pages; a write into one from here on faults.
                unsafe { os::protect(&span(&(start..page)), os::PAGE_READONLY) }.unwrap();
                STATE[start..page].iter().for_each(|state| state.store(0, Release));
                out.extend(start..page);
            } else {
                page += 1;
            }
        }
    }

    fn touch(page: usize) {
        // SAFETY: a page of the bench's, reached only by atomic accesses while threads run.
        unsafe { &*((BASE.load(Relaxed) + page * PAGE) as *const AtomicU64) }.fetch_add(1, Relaxed);
    }

    fn micros(since: Instant, n: usize) -> f64 {
        since.elapsed().as_secs_f64() * 1e6 / n as f64
    }

    fn median(mut runs: Vec<f64>) -> f64 {
        runs.sort_by(f64::total_cmp);
        runs[runs.len() / 2]
    }

    /// Median microseconds per written page: to write it, and to list and close it again.
    fn faults(threads: usize, step: usize, around: usize) {
        AROUND.store(around, Relaxed);
        let written: Vec<usize> = (0..PAGES).step_by(step).take(8192).collect();
        let (mut writes, mut drains, mut out) = (Vec::new(), Vec::new(), Vec::new());
        drain(&mut out);
        FAULTS.store(0, Relaxed);
        let rounds = 15;
        for _ in 0..rounds {
            let (go, end) = (Barrier::new(threads + 1), Barrier::new(threads + 1));
            let took = thread::scope(|s| {
                for part in written.chunks(written.len().div_ceil(threads)) {
                    let (go, end) = (&go, &end);
                    s.spawn(move || {
                        go.wait();
                        part.iter().for_each(|&page| touch(page));
                        end.wait();
                    });
                }
                go.wait();
                let start = Instant::now();
                end.wait();
                micros(start, written.len())
            });
            writes.push(took);
            let start = Instant::now();
            drain(&mut out);
            drains.push(micros(start, written.len()));
            assert!(written.iter().all(|p| out.binary_search(p).is_ok()), "a write was lost");
        }
        println!(
            "faults, {threads} thread(s), every {step:>2} page(s), opening {around:>2}: write {:>6.2} us, list {:>5.2} us, per page written; {:>5} faults and {:>5} pages listed a round",
            median(writes), median(drains), FAULTS.load(Relaxed) / rounds, out.len()
        );
    }

    /// Four threads write counters while one copies what is listed; the copy must end up equal.
    fn no_write_is_lost() {
        AROUND.store(1, Relaxed);
        let mut out = Vec::new();
        drain(&mut out);
        let seen: Vec<AtomicU64> = (0..PAGES).map(|_| AtomicU64::new(0)).collect();
        let read = |page: usize| {
            // SAFETY: as `touch`.
            unsafe { &*((BASE.load(Relaxed) + page * PAGE) as *const AtomicU64) }.load(Acquire)
        };
        (0..PAGES).for_each(|page| seen[page].store(read(page), Relaxed));
        let stop = AtomicBool::new(false);
        let (mut rounds, mut copied) = (0, 0);
        thread::scope(|s| {
            for seed in 1..=4u64 {
                let stop = &stop;
                s.spawn(move || {
                    let mut x = seed * 0x9e37_79b9;
                    while !stop.load(Relaxed) {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        touch(x as usize % 512);
                    }
                });
            }
            let start = Instant::now();
            while start.elapsed().as_secs() < 5 {
                drain(&mut out);
                out.iter().for_each(|&page| seen[page].store(read(page), Relaxed));
                rounds += 1;
                copied += out.len();
            }
            stop.store(true, Relaxed);
        });
        drain(&mut out);
        out.iter().for_each(|&page| seen[page].store(read(page), Relaxed));
        let wrong = (0..PAGES).filter(|&page| seen[page].load(Relaxed) != read(page)).count();
        println!("faults, 4 writers against a listing for 5 s: {rounds} listings, {copied} pages, {wrong} pages stale");
    }

    fn write_watch() {
        const RESERVE_COMMIT_WATCH: u32 = 0x2000 | 0x1000 | 0x20_0000;
        // SAFETY: a fresh allocation.
        let base = unsafe {
            VirtualAlloc(std::ptr::null_mut(), PAGES * PAGE, RESERVE_COMMIT_WATCH, os::PAGE_READWRITE)
        } as usize;
        assert_ne!(base, 0);
        let mut out = vec![0usize; PAGES];
        let mut list = || {
            let (mut count, mut grain) = (PAGES, 0);
            // SAFETY: `out` has room for `count` addresses; the range is the allocation.
            let rc = unsafe {
                GetWriteWatch(1, base as *mut c_void, PAGES * PAGE, out.as_mut_ptr(), &mut count, &mut grain)
            };
            assert_eq!(rc, 0);
            count
        };
        let write = |page: usize| {
            // SAFETY: inside the allocation, which only this thread uses.
            unsafe { ((base + page * PAGE) as *mut u64).write_volatile(1) }
        };
        (0..PAGES).for_each(write);
        list();
        let (mut writes, mut lists, mut idle) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..15 {
            let start = Instant::now();
            (0..PAGES).step_by(8).for_each(write);
            writes.push(micros(start, PAGES / 8));
            let start = Instant::now();
            assert_eq!(list(), PAGES / 8);
            lists.push(micros(start, PAGES / 8));
            let start = Instant::now();
            assert_eq!(list(), 0);
            idle.push(micros(start, 1));
        }
        println!(
            "GetWriteWatch (private memory only): write {:.2} us, list {:.2} us, per page written; listing 256 MiB with nothing written {:.0} us",
            median(writes), median(lists), median(idle)
        );
    }

    fn compare() {
        let a = vec![1u8; PAGES * PAGE];
        let b = a.clone();
        let start = Instant::now();
        let same = a.as_chunks::<PAGE>().0.iter().zip(b.as_chunks::<PAGE>().0).filter(|(a, b)| a == b).count();
        println!("comparing with a copy: {:.0} us for 256 MiB on one thread ({same} equal)", micros(start, 1));
    }

    pub fn main() {
        let len = PAGES * PAGE;
        let section = os::Section::new(len).unwrap();
        let base = os::reserve(None, len).unwrap();
        section.show(0, &(base..base + len), Access::ReadWrite).unwrap();
        BASE.store(base, Relaxed);
        (0..PAGES).for_each(touch);
        // SAFETY: the handler has the signature Windows asks for and lives for the process.
        assert!(!unsafe { AddVectoredExceptionHandler(1, on_fault) }.is_null());
        // SAFETY: the bench's own view.
        unsafe { os::protect(&(base..base + len), os::PAGE_READONLY) }.unwrap();
        for (threads, step, around) in [
            (1, 1, 1),
            (1, 8, 1),
            (4, 8, 1),
            (8, 8, 1),
            (1, 1, 4),
            (1, 1, 16),
            (1, 8, 16),
            (8, 1, 16),
        ] {
            faults(threads, step, around);
        }
        no_write_is_lost();
        write_watch();
        compare();
    }
}
