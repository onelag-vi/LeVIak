//! Linux's futex in this process's own memory. `WaitOnAddress` waits on one address only and its
//! wakes do not say how many they woke, so neither `futex_waitv` nor [`wake`]'s answer can be built
//! on it. Waiters are listed here by the address they wait on instead.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::clock::Deadline;

#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitOnAddress(at: *const AtomicU32, expected: *const u32, size: usize, ms: u32) -> i32;
    fn WakeByAddressSingle(at: *const AtomicU32);
}

/// The most words one [`wait_any`] takes, as `futex_waitv`'s.
pub const MAX_WORDS: usize = 128;

const BUCKETS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    /// A wake came.
    Woken,
    /// The word no longer held what was expected.
    Again,
    TimedOut,
    /// A signal ended the wait: never on Windows, kept for callers shared with Linux.
    Interrupted,
}

/// Every wake is for a wait with this mask.
const ANY: u32 = u32::MAX;

struct Waiter {
    tid: u32,
    /// Only a wake whose mask shares a bit with this one ends the wait.
    mask: u32,
    woken: AtomicU32,
}

impl Waiter {
    /// Whether this wake is the one that ended the wait.
    fn end(&self) -> bool {
        let ended = self.woken.swap(1, Ordering::AcqRel) == 0;
        if ended {
            // SAFETY: an address, only compared with those slept on.
            unsafe { WakeByAddressSingle(&self.woken) };
        }
        ended
    }

    fn woken(&self) -> bool {
        self.woken.load(Ordering::Acquire) != 0
    }

    /// Sleeps until woken or `deadline`.
    fn sleep(&self, deadline: Deadline) {
        while !self.woken() {
            let left = deadline.left();
            if left.is_some_and(|left| left.is_zero()) {
                return;
            }
            // Rounded up, or the last part of a millisecond would be spun; an infinite wait is cut
            // in long ones, as `u32::MAX` is.
            let ms = left.map_or(1 << 30, |left| {
                left.saturating_add(Duration::from_nanos(999_999)).as_millis().min(1 << 30) as u32
            });
            // SAFETY: two live words of four bytes.
            unsafe { WaitOnAddress(&self.woken, &0, 4, ms) };
        }
    }
}

/// By the tid of a thread: how many are in a part of this module that holds a list, and how many
/// calls want one to stop outside of it.
struct Place {
    inside: AtomicU32,
    wanted: AtomicU32,
}

static PLACES: [Place; 4096] =
    [const { Place { inside: AtomicU32::new(0), wanted: AtomicU32::new(0) } }; 4096];

fn place(tid: u32) -> &'static Place {
    &PLACES[(tid >> 2) as usize % PLACES.len()]
}

/// Keeps thread `tid` from taking a list while it lives: stopped with one, it would hold up the
/// waits and wakes of every other thread.
pub(crate) struct Stopping(&'static Place);

impl Stopping {
    pub(crate) fn of(tid: u32) -> Stopping {
        let place = place(tid);
        place.wanted.fetch_add(1, Ordering::SeqCst);
        Stopping(place)
    }

    /// Whether the thread may hold a list. Asked of a stopped thread, for which false is certain.
    pub(crate) fn holds_a_list(&self) -> bool {
        self.0.inside.load(Ordering::SeqCst) != 0
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        self.0.wanted.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Inside(&'static Place);

impl Inside {
    fn enter(tid: u32) -> Inside {
        let place = place(tid);
        loop {
            place.inside.fetch_add(1, Ordering::SeqCst);
            if place.wanted.load(Ordering::SeqCst) == 0 {
                return Inside(place);
            }
            place.inside.fetch_sub(1, Ordering::SeqCst);
            std::thread::yield_now();
        }
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        self.0.inside.fetch_sub(1, Ordering::SeqCst);
    }
}

type Bucket = Mutex<Vec<(usize, Arc<Waiter>)>>;

static WAITING: [Bucket; BUCKETS] = [const { Mutex::new(Vec::new()) }; BUCKETS];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bucket(address: usize) -> usize {
    ((address >> 2).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 56) % BUCKETS
}

fn address(word: &AtomicU32) -> usize {
    word.as_ptr() as usize
}

/// Whether [`wait_any`] takes several words: always.
pub fn has_waitv() -> bool {
    true
}

/// Sleeps while `word` holds `expected`, until a [`wake`] or `deadline`.
pub fn wait(word: &AtomicU32, expected: u32, deadline: Deadline) -> Woke {
    wait_bitset(word, expected, deadline, ANY)
}

/// As [`wait`], but only a wake whose mask shares a bit with `mask` ends it.
pub(crate) fn wait_bitset(word: &AtomicU32, expected: u32, deadline: Deadline, mask: u32) -> Woke {
    wait_masked(1, |_| (word, expected), deadline, mask)
}

/// Sleeps while each of the `count` words holds what is expected of it, until a [`wake`] on any of
/// them or `deadline`. Words past [`MAX_WORDS`] are left out.
pub fn wait_any<'a>(
    count: usize,
    word: impl Fn(usize) -> (&'a AtomicU32, u32),
    deadline: Deadline,
) -> Woke {
    wait_masked(count, word, deadline, ANY)
}

fn wait_masked<'a>(
    count: usize,
    word: impl Fn(usize) -> (&'a AtomicU32, u32),
    deadline: Deadline,
    mask: u32,
) -> Woke {
    let count = count.min(MAX_WORDS);
    let tid = crate::thread::tid();
    let waiter = Arc::new(Waiter { tid, mask, woken: AtomicU32::new(0) });
    {
        let _inside = Inside::enter(tid);
        // Every bucket is held from the check to the listing, so a wake after a change of a word
        // either finds this waiter or happened before the check. In order, so that two waits on
        // the same words cannot hold each other up.
        let mut held: [Option<MutexGuard<'_, _>>; BUCKETS] = [const { None }; BUCKETS];
        let mut needed = [false; BUCKETS];
        for i in 0..count {
            needed[bucket(address(word(i).0))] = true;
        }
        for (i, slot) in held.iter_mut().enumerate() {
            if needed[i] {
                *slot = Some(lock(&WAITING[i]));
            }
        }
        for i in 0..count {
            let (at, expected) = word(i);
            if at.load(Ordering::SeqCst) != expected {
                return Woke::Again;
            }
        }
        for i in 0..count {
            let at = address(word(i).0);
            if let Some(list) = &mut held[bucket(at)] {
                list.push((at, Arc::clone(&waiter)));
            }
        }
    }
    waiter.sleep(deadline);
    let _inside = Inside::enter(tid);
    for i in 0..count {
        lock(&WAITING[bucket(address(word(i).0))]).retain(|(_, w)| !Arc::ptr_eq(w, &waiter));
    }
    // Read once no list holds the waiter: a wake that came as the time ran out was spent on this
    // wait, and calling it a timeout would lose it.
    if waiter.woken() { Woke::Woken } else { Woke::TimedOut }
}

/// Wakes at most `n` waiters on `word`, the longest waiting first; how many it woke.
pub fn wake(word: &AtomicU32, n: u32) -> u32 {
    wake_at(word.as_ptr(), n)
}

/// As [`wake`], of a word that may be gone: `at` is only compared with the addresses slept on.
pub(crate) fn wake_at(at: *const u32, n: u32) -> u32 {
    wake_bitset_at(at, n, ANY)
}

/// As [`wake_at`], of the waiters whose mask shares a bit with `mask`.
pub(crate) fn wake_bitset_at(at: *const u32, n: u32, mask: u32) -> u32 {
    let at = at as usize;
    let _inside = Inside::enter(crate::thread::tid());
    let mut woke = 0;
    for (_, waiter) in lock(&WAITING[bucket(at)]).iter().filter(|(a, w)| *a == at && w.mask & mask != 0) {
        if woke == n {
            break;
        }
        woke += u32::from(waiter.end());
    }
    woke
}

/// The addresses of the words thread `tid` sleeps on, none when it does not: a wake on one of them
/// from here on reaches it.
pub fn sleeping(tid: u32) -> Vec<usize> {
    let _inside = Inside::enter(crate::thread::tid());
    let mut on = Vec::new();
    for list in &WAITING {
        let list = lock(list);
        let asleep = list.iter().filter(|(_, w)| w.tid == tid && !w.woken());
        on.extend(asleep.map(|&(at, _)| at));
    }
    on
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::clock::monotonic;

    fn soon(ms: u64) -> Deadline {
        Deadline::Monotonic(monotonic() + Duration::from_millis(ms))
    }

    fn wake_when_waiting(word: &AtomicU32, n: u32) -> u32 {
        loop {
            match wake(word, n) {
                0 => thread::yield_now(),
                woke => return woke,
            }
        }
    }

    #[test]
    fn a_changed_word_does_not_sleep() {
        assert_eq!(wait(&AtomicU32::new(1), 0, Deadline::Never), Woke::Again);
    }

    #[test]
    fn a_wait_times_out_and_leaves_no_waiter() {
        let word = AtomicU32::new(0);
        assert_eq!(wait(&word, 0, soon(5)), Woke::TimedOut);
        assert_eq!(wake(&word, u32::MAX), 0);
    }

    #[test]
    fn any_word_wakes_a_wait_on_many() {
        let words: [AtomicU32; MAX_WORDS] = [const { AtomicU32::new(7) }; MAX_WORDS];
        thread::scope(|s| {
            let waiting = s.spawn(|| wait_any(MAX_WORDS, |i| (&words[i], 7), soon(10_000)));
            assert_eq!(wake_when_waiting(&words[MAX_WORDS - 1], 1), 1);
            assert_eq!(waiting.join().ok(), Some(Woke::Woken));
        });
        assert!(words.iter().all(|w| wake(w, 1) == 0));
    }

    #[test]
    fn a_wake_of_one_wakes_one() {
        let word = AtomicU32::new(0);
        thread::scope(|s| {
            let waits = [(); 2].map(|()| s.spawn(|| wait(&word, 0, soon(10_000))));
            assert_eq!(wake_when_waiting(&word, 1), 1);
            assert_eq!(wake_when_waiting(&word, 1), 1);
            for w in waits {
                assert_eq!(w.join().ok(), Some(Woke::Woken));
            }
        });
    }

    #[test]
    fn no_wake_is_lost_to_a_race() {
        let word = AtomicU32::new(0);
        thread::scope(|s| {
            s.spawn(|| {
                for turn in (0..20_000).step_by(2) {
                    while word.load(Ordering::SeqCst) == turn {
                        assert_ne!(wait(&word, turn, soon(10_000)), Woke::TimedOut);
                    }
                    word.store(turn + 2, Ordering::SeqCst);
                    wake(&word, 1);
                }
            });
            for turn in (0..20_000).step_by(2) {
                word.store(turn + 1, Ordering::SeqCst);
                wake(&word, 1);
                while word.load(Ordering::SeqCst) == turn + 1 {
                    assert_ne!(wait(&word, turn + 1, soon(10_000)), Woke::TimedOut);
                }
            }
        });
    }
}
