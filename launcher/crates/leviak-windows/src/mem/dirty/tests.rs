use std::os::windows::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::super::table::tests::{kernel_prot, serial};
use super::*;
use crate::fault;
use crate::mem::{self, Owner, Place, Released};

const N: usize = 16;

/// The generation of the stores as they are.
fn now() -> u64 {
    Table::store_generation()
}

const NONE: [usize; 0] = [];

struct Pages(usize);

impl Pages {
    fn new() -> Pages {
        let at = mem::reserve(Place::Anywhere, N * PAGE, 64 << 10, Owner::Title).unwrap();
        mem::commit(at, N * PAGE, Access::ReadWrite).unwrap();
        Pages(at)
    }

    /// Watched, and reset.
    fn watched() -> Pages {
        let pages = Pages::new();
        watch(pages.0, Faults::Every).unwrap();
        reset(pages.0, N * PAGE).unwrap();
        pages
    }

    fn at(&self, page: usize) -> usize {
        self.0 + page * PAGE
    }

    fn write(&self, pages: &[usize], value: u8) {
        for &p in pages {
            // SAFETY: committed read-write pages of the test.
            unsafe { std::ptr::write_volatile((self.at(p) + 7) as *mut u8, value) };
        }
    }

    fn read(&self, page: usize) -> u8 {
        // SAFETY: committed readable pages of the test.
        unsafe { std::ptr::read_volatile((self.at(page) + 7) as *const u8) }
    }

    fn written(&self, reset: bool) -> Vec<usize> {
        let found = written(self.0, N * PAGE, reset, usize::MAX).unwrap();
        assert_eq!(found.stopped, self.0 + N * PAGE);
        found.pages.iter().map(|p| (p - self.0) / PAGE).collect()
    }

    fn prot(&self, page: usize) -> &'static str {
        kernel_prot(self.at(page))
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        assert_eq!(mem::release(self.0), Ok(Released::Now));
    }
}

/// Has Windows write 64 bytes to `at` from a file.
fn read_into(at: usize) -> std::io::Result<usize> {
    let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    // SAFETY: 64 bytes of a committed page of the test, which nothing else refers to.
    file.seek_read(unsafe { std::slice::from_raw_parts_mut(at as *mut u8, 64) }, 0)
}

#[test]
fn a_watch_reports_the_pages_written_since_the_reset() {
    let _serial = serial();
    let pages = Pages::new();
    assert_eq!(method(pages.at(0)), Some(Method::Kernel));
    watch(pages.0, Faults::Every).unwrap();
    assert_eq!(method(pages.at(0)), Some(Method::Faults));
    assert_eq!(pages.written(false), (0..N).collect::<Vec<_>>(), "written until a reset");
    reset(pages.0, N * PAGE).unwrap();
    assert!(!maybe_written(pages.0, N * PAGE));
    assert_eq!(pages.prot(2), "r--");
    pages.write(&[2, 5, 9], 1);
    assert_eq!((pages.prot(2), pages.prot(3)), ("rw-", "r--"));
    assert_eq!(pages.read(5), 1, "the write that faulted was lost");
    assert_eq!(pages.written(false), [2, 5, 9]);
    assert_eq!(pages.written(true), [2, 5, 9]);
    assert!(!maybe_written(pages.0, N * PAGE));
    pages.write(&[5], 2);
    assert!(maybe_written(pages.0, N * PAGE));
    assert!(!maybe_written(pages.0, 5 * PAGE));
    let (found, every) = drain(pages.0, N * PAGE, now()).unwrap();
    assert_eq!((found.pages, found.blind, every), (vec![pages.at(5)], 0, true));
    pages.write(&[4, 5, 6, 7], 7);
    let first = written(pages.0, N * PAGE, true, 2).unwrap();
    assert_eq!(first.pages, [pages.at(4), pages.at(5)]);
    assert_eq!(first.stopped, pages.at(6));
    assert_eq!(pages.written(false), [6, 7], "pages past the limit were lost or reset");
}

#[test]
fn pages_committed_in_a_watched_reservation_read_as_written() {
    let _serial = serial();
    let pages = Pages::watched();
    mem::decommit(pages.at(4), 2 * PAGE).unwrap();
    assert_eq!(pages.written(false), NONE, "decommitted pages listed");
    assert_eq!(method(pages.at(4)), None);
    mem::commit(pages.at(4), 2 * PAGE, Access::ReadWrite).unwrap();
    assert_eq!(pages.written(true), [4, 5]);
    pages.write(&[5], 2);
    assert_eq!(pages.written(false), [5]);
}

#[test]
fn a_protection_change_keeps_write_access_away_from_clean_pages() {
    let _serial = serial();
    let pages = Pages::watched();
    pages.write(&[1], 1);
    mem::protect(pages.0, 4 * PAGE, Access::Read).unwrap();
    assert_eq!((pages.prot(0), pages.prot(1)), ("r--", "r--"));
    mem::protect(pages.0, 4 * PAGE, Access::ReadWriteExecute).unwrap();
    assert_eq!((pages.prot(0), pages.prot(1), pages.prot(4)), ("r-x", "rwx", "r--"));
    pages.write(&[2], 2);
    assert_eq!(pages.prot(2), "rwx");
    assert_eq!(pages.written(true), [1, 2]);
    assert_eq!(pages.prot(1), "r-x");
    mem::protect(pages.0, 4 * PAGE, Access::None).unwrap();
    assert_eq!(pages.prot(1), "---");
    mem::protect(pages.0, 4 * PAGE, Access::ReadWrite).unwrap();
    assert_eq!((pages.prot(1), pages.written(false)), ("r--", NONE.to_vec()));
}

#[test]
fn a_write_the_title_s_protection_forbids_is_not_taken() {
    const CHILD: &str = "LEVIAK_FORBIDDEN_WRITE";
    const ACCESS_VIOLATION: i32 = 0xc000_0005_u32 as i32;
    let _serial = serial();
    if std::env::var_os(CHILD).is_some() {
        let pages = Pages::watched();
        pages.write(&[0], 1);
        mem::protect(pages.0, 2 * PAGE, Access::Read).unwrap();
        println!("reached");
        pages.write(&[0], 2);
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("mem::dirty::tests::a_write_the_title_s_protection_forbids_is_not_taken")
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&child.stdout).contains("reached"), "{child:?}");
    assert_eq!(child.status.code(), Some(ACCESS_VIOLATION), "{child:?}");
}

#[test]
fn a_range_past_the_end_and_a_watch_of_another_kind_are_refused() {
    let _serial = serial();
    let pages = Pages::watched();
    assert_eq!(written(pages.0, (N + 1) * PAGE, false, usize::MAX), Err(Refusal::NotWatched));
    assert_eq!(watch(pages.0, Faults::Afforded), Err(Refusal::Watched(Faults::Every)));
    assert_eq!(watch(pages.0, Faults::NotAfforded), Err(Refusal::NotAfforded { at: pages.0 }));
    assert_eq!(watch(pages.at(1), Faults::Every), Err(Refusal::NotWatched));
    let plain = Pages::new();
    assert_eq!(written(plain.0, PAGE, false, usize::MAX), Err(Refusal::NotWatched));
    let asked = [(pages.0, pages.at(2), now()), (plain.0, plain.at(1), now()), (pages.0, pages.0 + 1, now())];
    pages.write(&[1, 3], 1);
    let got = drain_many(&asked, |_, _| true);
    assert!(
        matches!(&got[..], [DrainItem::Ok(found), DrainItem::Fallback, DrainItem::Fallback] if found.pages == [pages.at(1)]),
        "{got:?}"
    );
    assert_eq!(pages.written(false), [3]);
    assert!(matches!(drain_many(&asked[..1], |_, _| false)[..], [DrainItem::Fallback]));
}

#[test]
fn a_system_call_writing_into_a_reset_page_needs_it_opened_first() {
    let _serial = serial();
    let pages = Pages::watched();
    assert!(read_into(pages.at(1)).is_err(), "Windows wrote without write access");
    assert_eq!(pages.written(false), NONE);
    let opened = open(pages.at(1), 2 * PAGE);
    let overlapping = open(pages.at(2) + 5, 1);
    assert_eq!((opened.given(), opened.refused()), (2, false));
    assert_eq!((overlapping.given(), overlapping.refused()), (0, false));
    assert_eq!(read_into(pages.at(1)).unwrap(), 64);
    assert_eq!(pages.written(true), [1, 2]);
    assert_eq!(pages.prot(1), "rw-", "a reset closed an open page");
    assert_eq!(read_into(pages.at(2)).unwrap(), 64);
    drop(opened);
    assert_eq!(pages.written(true), [1, 2], "held pages are written until closed");
    assert_eq!((pages.prot(1), pages.prot(2)), ("r--", "rw-"));
    drop(overlapping);
    assert_eq!(pages.written(true), [2]);
    assert_eq!(pages.written(false), NONE);
    assert!(read_into(pages.at(2)).is_err());
    let plain = Pages::new();
    assert_eq!((open(plain.0, PAGE).given(), open(plain.0, PAGE).refused()), (0, false));
}

#[test]
fn a_watch_begun_again_or_a_remap_gives_reset_pages_their_write_access_back() {
    let _serial = serial();
    let pages = Pages::watched();
    let before = watches();
    watch(pages.0, Faults::Every).unwrap();
    assert_ne!(watches(), before);
    assert_eq!(pages.prot(1), "rw-");
    assert_eq!(pages.written(true), (0..N).collect::<Vec<_>>());
    remapped(pages.at(4), 2 * PAGE);
    assert_eq!((pages.prot(3), pages.prot(4)), ("r--", "rw-"));
    assert_eq!(pages.written(false), [4, 5]);
}

#[test]
fn writes_are_found_across_the_leaves_of_the_page_states() {
    const LEN: usize = 24 << 20;
    const LEAF: usize = 1 << 30;
    let _serial = serial();
    let at = (1usize << 45) + LEAF - LEN / 2;
    let base = mem::reserve(Place::At(at), LEN, 64 << 10, Owner::Title).unwrap();
    mem::commit(base, LEN, Access::ReadWrite).unwrap();
    watch(base, Faults::Every).unwrap();
    reset(base, LEN).unwrap();
    let expected = [0, PAGE, LEN / 2 - PAGE, LEN / 2, LEN / 2 + 3 * PAGE, LEN - PAGE]
        .map(|offset| base + offset);
    for at in expected {
        // SAFETY: committed read-write pages of the test.
        unsafe { (at as *mut u8).write_volatile(0x5a) };
    }
    assert_eq!(drain(base, LEN, now()).unwrap().0.pages, expected);
    assert!(drain(base, LEN, now()).unwrap().0.pages.is_empty());
    assert_eq!(mem::release(base), Ok(Released::Now));
}

#[test]
fn a_store_s_pages_are_watched_where_they_are_mapped() {
    let _serial = serial();
    let pages = Pages::watched();
    let store = mem::ram(8 * PAGE, false).unwrap();
    mem::map(pages.at(4), 4 * PAGE, store, 0, Access::ReadWrite).unwrap();
    assert_eq!(pages.written(true), [4, 5, 6, 7], "a new mapping reads as written");
    pages.write(&[5], 3);
    // Cuts the view: what is left of it keeps its bytes, its protection and its marks.
    mem::unmap(pages.at(6), PAGE).unwrap();
    assert_eq!((pages.prot(4), pages.prot(5), pages.prot(7)), ("r--", "rw-", "r--"));
    assert_eq!(pages.read(5), 3);
    assert_eq!(pages.written(true), [5]);
    pages.write(&[7], 4);
    assert_eq!(pages.written(true), [7]);
    mem::protect(pages.at(4), 2 * PAGE, Access::None).unwrap();
    mem::protect(pages.at(4), 2 * PAGE, Access::ReadWrite).unwrap();
    assert_eq!((pages.read(5), pages.written(false)), (3, vec![4, 5]));
    mem::unmap(pages.at(4), 4 * PAGE).unwrap();
    mem::close(store).unwrap();
}

/// Runs `work` again and again for a while as `hits` threads each call `hit` with their number and
/// a count that grows.
fn against(hits: usize, hit: impl Fn(usize, u64) + Sync, mut work: impl FnMut()) {
    let stop = AtomicBool::new(false);
    let ran = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for k in 0..hits {
            let (stop, ran, hit) = (&stop, &ran, &hit);
            scope.spawn(move || {
                let mut n = 1;
                while !stop.load(Ordering::Relaxed) {
                    hit(k, n);
                    n += 1;
                    ran.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        let began = Instant::now();
        let enough = || ran.load(Ordering::Relaxed) > 1000 || began.elapsed().as_secs() > 20;
        while began.elapsed() < Duration::from_secs(1) || !enough() {
            work();
        }
        stop.store(true, Ordering::Relaxed);
    });
    assert!(ran.load(Ordering::Relaxed) > 1000, "the race was not run");
}

#[test]
fn neighbours_of_a_page_mapped_again_and_again_never_fault_for_good_or_lose_a_write() {
    let _serial = serial();
    for watch_it in [false, true] {
        let pages = Pages::new();
        let store = mem::ram(N * PAGE, false).unwrap();
        mem::map(pages.0, N * PAGE, store, 0, Access::ReadWrite).unwrap();
        if watch_it {
            watch(pages.0, Faults::Every).unwrap();
        }
        let base = pages.0;
        against(
            4,
            |k, n| {
                let word = word_at(base, [0, 6, 8, 15][k], k);
                word.store(n, Ordering::Relaxed);
                assert_eq!(word.load(Ordering::Relaxed), n, "a write was lost");
            },
            || {
                mem::unmap(pages.at(7), PAGE).unwrap();
                mem::map(pages.at(7), PAGE, store, 7 * PAGE as u64, Access::ReadWrite).unwrap();
                // One view again, to be cut the next time round.
                mem::map(base, N * PAGE, store, 0, Access::ReadWrite).unwrap();
                if watch_it {
                    reset(base, N * PAGE).unwrap();
                }
            },
        );
        mem::unmap(base, N * PAGE).unwrap();
        mem::close(store).unwrap();
    }
}

#[test]
fn guarded_copies_into_and_out_of_pages_being_changed_never_fail() {
    let _serial = serial();
    let pages = Pages::new();
    let store = mem::ram(N * PAGE, false).unwrap();
    mem::map(pages.0, N * PAGE, store, 0, Access::ReadWrite).unwrap();
    watch(pages.0, Faults::Every).unwrap();
    let base = pages.0;
    against(
        4,
        |k, n| {
            let at = base + [0, 6, 8, 15][k] * PAGE + 64 * k + 5;
            let mut back = [0; 8];
            // SAFETY: committed pages of the test, which no reference covers.
            assert!(unsafe { fault::write(at, &n.to_le_bytes()) }, "a write was refused");
            assert!(fault::read(at, &mut back), "a read was refused");
            assert_eq!(u64::from_le_bytes(back), n);
        },
        || {
            mem::unmap(pages.at(7), PAGE).unwrap();
            mem::map(base, N * PAGE, store, 0, Access::ReadWrite).unwrap();
            reset(base, N * PAGE).unwrap();
        },
    );
    mem::unmap(base, N * PAGE).unwrap();
    mem::close(store).unwrap();
}

#[test]
fn a_guarded_write_marks_its_page_and_is_refused_where_the_title_may_not_write() {
    let _serial = serial();
    let pages = Pages::watched();
    // SAFETY: committed pages of the test, which no reference covers.
    let write = |at| unsafe { crate::title::write_unchecked(at, &[1, 2, 3, 4]) }.is_ok();
    assert!(write(pages.at(2) + 12));
    let mut back = [0; 4];
    mem::read(pages.at(2) + 12, &mut back).unwrap();
    assert_eq!(back, [1, 2, 3, 4]);
    // SAFETY: as above.
    assert_eq!(unsafe { fault::zero_lines(pages.at(4), 2 * PAGE / 64) }, 2 * PAGE / 64);
    assert_eq!(pages.written(true), [2, 4, 5]);
    mem::protect(pages.at(2), PAGE, Access::Read).unwrap();
    mem::decommit(pages.at(3), PAGE).unwrap();
    assert!(!write(pages.at(2)) && !write(pages.at(3)));
    assert_eq!(pages.written(false), NONE);
}

#[test]
fn a_write_to_a_page_whose_protection_changes_and_comes_back_is_never_refused() {
    let _serial = serial();
    let pages = Pages::watched();
    let base = pages.0;
    against(
        4,
        |k, n| word_at(base, k, k).store(n, Ordering::Relaxed),
        || {
            mem::protect(base, 8 * PAGE, Access::ReadWriteExecute).unwrap();
            reset(base, N * PAGE).unwrap();
            mem::protect(base, 8 * PAGE, Access::ReadWrite).unwrap();
        },
    );
}

#[test]
fn a_reset_racing_a_system_call_into_opened_pages_never_makes_it_fail() {
    let _serial = serial();
    let pages = Pages::watched();
    let base = pages.0;
    against(
        2,
        |k, n| {
            let at = base + (n as usize * 7 + k) % N * PAGE + 128 * (k + 1);
            let opened = open(at, 64);
            let read = read_into(at);
            assert!(read.is_ok(), "{read:?}");
            drop(opened);
        },
        || reset(base, N * PAGE).unwrap(),
    );
}

fn word_at(base: usize, page: usize, k: usize) -> &'static AtomicU64 {
    // SAFETY: an aligned word of a committed page of the test, only ever used as an atomic.
    unsafe { AtomicU64::from_ptr((base + page * PAGE + 8 * k) as *mut u64) }
}

#[test]
fn writers_racing_resets_lose_no_write() {
    let _serial = serial();
    let pages = Pages::watched();
    let base = pages.0;
    let stop = Arc::new(AtomicBool::new(false));
    let next = Arc::new(AtomicU64::new(1));
    let writers: Vec<_> = (0..4u64)
        .map(|k| {
            let (stop, next) = (stop.clone(), next.clone());
            std::thread::spawn(move || {
                let mut x = k.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
                while !stop.load(Ordering::Relaxed) {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let page = (x % N as u64) as usize;
                    let value = next.fetch_add(1, Ordering::Relaxed);
                    word_at(base, page, k as usize).store(value, Ordering::Relaxed);
                }
            })
        })
        .collect();
    let snapshot = || -> Vec<[u64; 4]> {
        (0..N)
            .map(|p| std::array::from_fn(|k| word_at(base, p, k).load(Ordering::Relaxed)))
            .collect()
    };
    let mut listings: Vec<Vec<usize>> = Vec::new();
    let mut snapshots = vec![snapshot()];
    reset(base, N * PAGE).unwrap();
    let mut changed = 0;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let mut stored = next.load(Ordering::Relaxed);
    while (listings.len() < 200 || changed < 200) && std::time::Instant::now() < until {
        while next.load(Ordering::Relaxed) == stored && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        stored = next.load(Ordering::Relaxed);
        let found = written(base, N * PAGE, true, usize::MAX).unwrap();
        listings.push(found.pages.iter().map(|p| (p - base) / PAGE).collect());
        let now = snapshot();
        let last = snapshots.last().unwrap();
        changed += (0..N).filter(|&p| now[p] != last[p]).count();
        snapshots.push(now);
    }
    stop.store(true, Ordering::Relaxed);
    for w in writers {
        w.join().unwrap();
    }
    listings.push(pages.written(true));
    let mut changes = 0;
    for k in 1..snapshots.len() - 1 {
        for page in 0..N {
            if snapshots[k][page] == snapshots[k + 1][page] {
                continue;
            }
            changes += 1;
            let seen = listings[k].contains(&page) || listings[k + 1].contains(&page);
            assert!(
                seen,
                "page {page} changed between snapshots {k} and {} and no listing has it",
                k + 1
            );
        }
    }
    assert!(
        changes >= 100,
        "the writers hardly wrote: the race was not run"
    );
}

#[test]
fn written_pages_near_each_other_are_closed_together_and_the_clean_between_are_not_listed() {
    let pages = Pages::watched();
    pages.written(true);
    pages.write(&[0, 2, 3, 7], 5);
    assert_eq!(pages.written(true), [0, 2, 3, 7]);
    assert!(pages.written(true).is_empty(), "closed, and the clean ones never marked");
    for page in 0..8 {
        pages.write(&[page], 6);
        assert_eq!(pages.written(true), [page], "every page faults again on its first write");
    }
    pages.write(&[1, 4, 6], 7);
    let found = written(pages.at(0), 8 * PAGE, true, 2).unwrap();
    assert_eq!(found.pages, [pages.at(1), pages.at(4)]);
    assert_eq!(pages.written(true), [6], "what a full list leaves out stays marked");
}

#[test]
fn writers_racing_drains_lose_no_write() {
    let pages = Pages::watched();
    let stop = AtomicBool::new(false);
    let mut seen = [0u64; N];
    std::thread::scope(|scope| {
        for k in 0..4 {
            let (pages, stop) = (&pages, &stop);
            scope.spawn(move || {
                let mut value = 0;
                while !stop.load(Ordering::Relaxed) {
                    value += 1;
                    for page in 0..N {
                        word_at(pages.0, page, k).store(value, Ordering::SeqCst);
                    }
                }
            });
        }
        let from = Instant::now();
        let take = |seen: &mut [u64; N]| {
            let drained = drain_many(&[(pages.at(0), pages.at(N), now())], |_, _| true);
            let [DrainItem::Ok(Written { pages: found, .. })] = &drained[..] else { panic!("{drained:?}") };
            for at in found {
                let page = (at - pages.0) / PAGE;
                seen[page] = (0..4).map(|k| word_at(pages.0, page, k).load(Ordering::SeqCst)).sum();
            }
        };
        while from.elapsed() < Duration::from_millis(700) {
            take(&mut seen);
        }
        stop.store(true, Ordering::Relaxed);
    });
    let drained = drain_many(&[(pages.at(0), pages.at(N), now())], |_, _| true);
    let [DrainItem::Ok(Written { pages: found, .. })] = &drained[..] else { panic!("{drained:?}") };
    for page in 0..N {
        let now: u64 = (0..4).map(|k| word_at(pages.0, page, k).load(Ordering::SeqCst)).sum();
        assert!(now == seen[page] || found.contains(&pages.at(page)), "page {page} lost a write");
    }
}

/// What was mapped after the views were read is told apart from what is only written, and is still
/// there to list once they are read again.
#[test]
fn a_drain_leaves_what_was_mapped_since_the_views_were_read_for_the_next() {
    const PART: usize = 64 << 10;
    let _serial = serial();
    let base = mem::reserve(Place::Anywhere, 4 * PART, PART, Owner::Title).unwrap();
    let store = mem::ram(4 * PART, false).unwrap();
    mem::map(base, 4 * PART, store, 0, Access::ReadWrite).unwrap();
    watch(base, Faults::Every).unwrap();
    reset(base, 4 * PART).unwrap();
    let read = now();
    let changed = base + 2 * PART;
    mem::map(changed, PART, store, 2 * PART as u64, Access::ReadWrite).unwrap();
    for part in 0..4 {
        // SAFETY: mapped read-write pages of the test.
        unsafe { ((base + part * PART) as *mut u8).write_volatile(1) };
    }
    let (found, _) = drain(base, 4 * PART, read).unwrap();
    assert_eq!(found.pages, [base, base + PART, base + 3 * PART]);
    assert_eq!(found.remapped, [changed..changed + PART]);
    let (fresh, _) = drain(base, 4 * PART, now()).unwrap();
    assert!(fresh.pages.contains(&changed) && fresh.remapped.is_empty(), "{fresh:?}");
    assert!(fresh.pages.iter().all(|at| (changed..changed + PART).contains(at)), "{fresh:?}");
    mem::unmap(base, 4 * PART).unwrap();
    mem::close(store).unwrap();
    mem::release(base).unwrap();
}
