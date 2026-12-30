//! The page faults the memory layer causes itself: the first write to a watched page since its
//! reset, and any access while a range is being replaced.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::os::{self, PAGE};
use super::{Access, space};
use crate::fault::{self, Context, Fault, Kind, Order, Tried};

// What is known of a watched page. Its real protection lacks writing exactly while it has `WRITE`
// and not `DIRTY`.
const WATCHED: u8 = 1;
const DIRTY: u8 = 2;
/// Held while the page's protection and `DIRTY` change together, so that a listing made after a
/// write sees the mark of the fault that let it through.
const LOCKED: u8 = 4;
/// The title's own protection lets it write, and run.
const WRITE: u8 = 8;
const RUN: u8 = 16;

const LEAF: usize = 1 << 18;
const LEAVES: usize = 1 << 17;

static TOP: [AtomicPtr<AtomicU8>; LEAVES] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; LEAVES];

fn leaf(index: usize, make: bool) -> Option<&'static [AtomicU8]> {
    let slot = TOP.get(index)?;
    let mut at = slot.load(Ordering::Acquire);
    if at.is_null() && make {
        let new: Box<[AtomicU8]> = (0..LEAF).map(|_| AtomicU8::new(0)).collect();
        let new = Box::into_raw(new).cast::<AtomicU8>();
        at = match slot.compare_exchange(at, new, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => new,
            Err(other) => {
                // SAFETY: the box made above, which lost and which no one else has seen.
                drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(new, LEAF)) });
                other
            }
        };
    }
    // SAFETY: a leaf is `LEAF` states and is never freed once in `TOP`.
    (!at.is_null()).then(|| unsafe { std::slice::from_raw_parts(at, LEAF) })
}

fn state(page: usize) -> Option<&'static AtomicU8> {
    leaf(page / LEAF, false).map(|leaf| &leaf[page % LEAF])
}

/// The states of `pages`, a slice for each leaf that exists, with its first page.
fn states(pages: Range<usize>, make: bool) -> impl Iterator<Item = (usize, &'static [AtomicU8])> {
    (pages.start / LEAF..pages.end.div_ceil(LEAF)).filter_map(move |index| {
        let first = index * LEAF;
        let (lo, hi) = (pages.start.max(first), pages.end.min(first + LEAF));
        leaf(index, make).map(|leaf| (lo, &leaf[lo - first..hi - first]))
    })
}

fn pages(at: usize, end: usize) -> Range<usize> {
    at / PAGE..end.div_ceil(PAGE)
}

fn lock(state: &AtomicU8) -> u8 {
    loop {
        let was = state.fetch_or(LOCKED, Ordering::Acquire);
        if was & LOCKED == 0 {
            return was;
        }
        std::thread::yield_now();
    }
}

fn unlock(state: &AtomicU8) {
    state.fetch_and(!LOCKED, Ordering::Release);
}

/// The first of `states` from `from` on that is written or being changed. The title has millions
/// of pages and most are neither, so they are looked at eight at a time.
fn marked(states: &[AtomicU8], from: usize) -> Option<usize> {
    const MARKS: u64 = u64::from_ne_bytes([DIRTY | LOCKED; 8]);
    let rest = states.get(from..)?;
    let is = |state: &AtomicU8| state.load(Ordering::Acquire) & (DIRTY | LOCKED) != 0;
    // SAFETY: `AtomicU64` has the size of eight `AtomicU8`, `align_to` sees to its alignment, and
    // any bytes are a value of it. The states are only ever changed by atomic operations, and
    // x86-64, all there is on Windows here, keeps a load of eight in order with stores of one.
    let (head, words, tail) = unsafe { rest.align_to::<AtomicU64>() };
    if let Some(i) = head.iter().position(is) {
        return Some(from + i);
    }
    let mut at = from + head.len();
    let mut blocks = words.chunks_exact(8);
    let clean = blocks
        .by_ref()
        .take_while(|block| {
            block.iter().fold(0, |all, word| all | word.load(Ordering::Acquire)) & MARKS == 0
        })
        .count();
    at += clean * 64;
    for word in &words[clean * 8..] {
        let marks = word.load(Ordering::Acquire) & MARKS;
        if marks != 0 {
            return Some(at + marks.trailing_zeros() as usize / 8);
        }
        at += 8;
    }
    tail.iter().position(is).map(|i| at + i)
}

fn protection(state: u8) -> u32 {
    match (state & RUN != 0, state & WRITE != 0 && state & DIRTY != 0) {
        (false, false) => os::PAGE_READONLY,
        (false, true) => os::PAGE_READWRITE,
        (true, false) => os::PAGE_EXECUTE_READ,
        (true, true) => os::PAGE_EXECUTE_READWRITE,
    }
}

/// Faults being answered now. A gate closes, then waits for these to end.
static ANSWERING: AtomicUsize = AtomicUsize::new(0);

struct Answering;

impl Answering {
    fn begin() -> Answering {
        ANSWERING.fetch_add(1, Ordering::SeqCst);
        Answering
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        ANSWERING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A range whose faults wait while it is replaced. One thread at a time closes a gate: the one
/// with the table, or with the blocks of `space`.
pub struct Gate {
    closed: AtomicBool,
    at: AtomicUsize,
    end: AtomicUsize,
}

/// A range the table replaces or protects.
pub static REPLACE: Gate = Gate::new();
/// A view cut and shown again; inside [`REPLACE`] or on its own.
pub static SPLIT: Gate = Gate::new();

impl Gate {
    const fn new() -> Gate {
        Gate {
            closed: AtomicBool::new(false),
            at: AtomicUsize::new(0),
            end: AtomicUsize::new(0),
        }
    }

    fn holds(&self, at: usize) -> bool {
        // A range read half from one closing and half from the next is harmless: the next cannot
        // begin its work before the fault that reads it is answered.
        self.closed.load(Ordering::SeqCst)
            && (self.at.load(Ordering::SeqCst)..self.end.load(Ordering::SeqCst)).contains(&at)
    }

    pub fn closed<R>(&self, range: &Range<usize>, work: impl FnOnce() -> R) -> R {
        struct Open<'a>(&'a Gate);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                self.0.closed.store(false, Ordering::SeqCst);
            }
        }
        self.at.store(range.start, Ordering::SeqCst);
        self.end.store(range.end, Ordering::SeqCst);
        self.closed.store(true, Ordering::SeqCst);
        let _open = Open(self);
        while ANSWERING.load(Ordering::SeqCst) != 0 {
            std::thread::yield_now();
        }
        work()
    }
}

/// Begins answering a fault at `at` once no gate holds it; also says whether one did.
fn answering(at: usize) -> (Answering, bool) {
    let mut waited = false;
    loop {
        let answering = Answering::begin();
        if !REPLACE.holds(at) && !SPLIT.holds(at) {
            return (answering, waited);
        }
        drop(answering);
        waited = true;
        std::thread::yield_now();
    }
}

fn allowed(at: usize, tried: Tried) -> bool {
    use os::{
        PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READONLY,
        PAGE_READWRITE, PAGE_WRITECOPY,
    };
    let Some(region) = os::region(at).filter(|region| region.committed) else {
        return false;
    };
    // The host's own images are copied on the first write.
    let (reads, writes, runs) = match region.protect {
        PAGE_READONLY => (true, false, false),
        PAGE_READWRITE | PAGE_WRITECOPY => (true, true, false),
        PAGE_EXECUTE_READ => (true, false, true),
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => (true, true, true),
        _ => (false, false, false),
    };
    match tried {
        Tried::Write => writes,
        Tried::Run => runs,
        Tried::Read => reads,
    }
}

/// Gives a watched page that the title may write its write access, and marks it. `None` if it is
/// not such a page, else whether Windows agreed.
fn open_page(page: usize) -> Option<bool> {
    let state = state(page)?;
    let writable = |state: u8| state & (WATCHED | WRITE) == WATCHED | WRITE;
    if !writable(state.load(Ordering::Acquire)) {
        return None;
    }
    let was = lock(state);
    if !writable(was) {
        state.store(was, Ordering::Release);
        return None;
    }
    let at = page * PAGE;
    let now = was | DIRTY;
    let ok = (was & DIRTY != 0 && allowed(at, Tried::Write))
        // SAFETY: title memory, opened no further than the title itself asked for.
        || unsafe { os::protect(&(at..at + PAGE), protection(now)) }.is_ok();
    state.store(if ok { now } else { was }, Ordering::Release);
    Some(ok)
}

/// Whether the access may be tried again.
fn route(at: usize, tried: Tried) -> bool {
    let (_answering, waited) = answering(at);
    let opened = tried == Tried::Write && open_page(at / PAGE) == Some(true);
    // The page may have come back between the fault and the look at the gates.
    opened || waited || allowed(at, tried)
}

fn on_fault(fault: &Fault, _: &mut Context) -> bool {
    route(fault.at, fault.tried)
}

pub fn install() {
    fault::register(Order::Dirty, &[Kind::Access], on_fault).unwrap_or_else(|why| panic!("{why}"));
}

fn rights(access: Access) -> u8 {
    match access {
        Access::None | Access::Read => 0,
        Access::ReadWrite => WRITE,
        Access::ReadExecute => RUN,
        Access::ReadWriteExecute => WRITE | RUN,
    }
}

fn mark(at: usize, end: usize, state: u8) {
    for (_, states) in states(pages(at, end), state != 0) {
        states.iter().for_each(|s| s.store(state, Ordering::Release));
    }
}

// All but `DIRTY` and `LOCKED` changes only behind the gate: to a fault being answered, whether a
// page is watched and may be written does not change between one look and the next.

/// Puts `at..end`, just mapped with `access`, under the watch, every page as written.
pub fn watched(at: usize, end: usize, access: Access) {
    REPLACE.closed(&(at..end), || mark(at, end, WATCHED | DIRTY | rights(access)));
}

/// As [`watched`], for pages whose write access a reset may have taken.
pub fn rearm(at: usize, end: usize, access: Access) {
    REPLACE.closed(&(at..end), || {
        // A page Windows refuses to open keeps its state: its first write faults, and asks again.
        if access == Access::None || space::protect(&(at..end), access.bits()).is_ok() {
            mark(at, end, WATCHED | DIRTY | rights(access));
        }
    });
}

pub fn gone(at: usize, end: usize) {
    REPLACE.closed(&(at..end), || mark(at, end, 0));
}

/// Gives watched pages `access`, those not written since their reset without the writing.
pub fn protect(at: usize, end: usize, access: Access) -> std::io::Result<()> {
    let rights = rights(access);
    REPLACE.closed(&(at..end), || {
        for (first, states) in states(pages(at, end), true) {
            let mut page = first;
            for alike in states.chunk_by(|a, b| {
                (a.load(Ordering::Acquire) ^ b.load(Ordering::Acquire)) & DIRTY == 0
            }) {
                let range = page * PAGE..(page + alike.len()) * PAGE;
                let dirty = alike[0].load(Ordering::Acquire) & DIRTY;
                let protect = match access {
                    Access::None => os::PAGE_NOACCESS,
                    _ => protection(rights | dirty),
                };
                space::protect(&range, protect)?;
                let state = WATCHED | dirty | rights;
                alike.iter().for_each(|s| s.store(state, Ordering::Release));
                page += alike.len();
            }
        }
        Ok(())
    })
}

/// Ranges open to system calls: a listing leaves their pages writable and marked.
static OPEN: Mutex<Vec<(u64, Range<usize>)>> = Mutex::new(Vec::new());

/// Written pages with fewer clean ones than this between them are closed by one call to Windows,
/// which costs far more than the pages it passes over: those are closed already.
const BRIDGE: usize = 32;

/// Appends the pages of `at..end` written since their reset, at most until `out` has `max`, and
/// with `reset` closes them again. The caller has the table, so nothing is replaced meanwhile.
pub fn listed(at: usize, end: usize, reset: bool, max: usize, out: &mut Vec<usize>) {
    let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let is_open = |page: usize| open.iter().any(|(_, r)| r.contains(&(page * PAGE)));
    for (first, states) in states(pages(at, end), false) {
        let mut next = 0;
        while out.len() < max {
            // A page being opened is waited for: the write it lets through may be done.
            let Some(start) = marked(states, next) else { break };
            if lock(&states[start]) & DIRTY == 0 {
                unlock(&states[start]);
                next = start + 1;
                continue;
            }
            let kind = |i: usize| {
                let state = states[i].load(Ordering::Acquire);
                (reset && !is_open(first + i), state & (WATCHED | WRITE | RUN))
            };
            let alike = kind(start);
            let (closes, rights) = (alike.0, alike.1 & (WRITE | RUN));
            // Every page of `start..held` is locked; those of `start..last` are closed together.
            let (mut held, mut last, mut found) = (start + 1, start + 1, 1);
            while out.len() + found < max
                && let Some(mark) = marked(&states[..states.len().min(held + BRIDGE)], held)
            {
                while held <= mark {
                    lock(&states[held]);
                    if kind(held) != alike {
                        unlock(&states[held]);
                        break;
                    }
                    held += 1;
                    if states[held - 1].load(Ordering::Acquire) & DIRTY != 0 {
                        last = held;
                        found += 1;
                        if out.len() + found == max {
                            break;
                        }
                    }
                }
                if held <= mark {
                    break;
                }
            }
            states[last..held].iter().for_each(unlock);
            let range = (first + start) * PAGE..(first + last) * PAGE;
            let closed = closes
                && (rights & WRITE == 0 || space::protect(&range, protection(rights)).is_ok());
            for (i, state) in states[start..last].iter().enumerate() {
                let dirty = state.load(Ordering::Acquire) & DIRTY;
                if dirty != 0 {
                    out.push((first + start + i) * PAGE);
                }
                // Pages that could not be closed stay marked, and are listed again.
                let dirty = if closed { 0 } else { dirty };
                state.store(WATCHED | rights | dirty, Ordering::Release);
            }
            next = last;
        }
    }
}

pub fn any_written(at: usize, end: usize) -> bool {
    states(pages(at, end), false).any(|(_, states)| marked(states, 0).is_some())
}

#[must_use = "the pages are open only while this lives: hold it across the system call"]
#[derive(Debug, Default)]
pub struct Opened {
    id: Option<u64>,
    given: usize,
    refused: bool,
}

impl Opened {
    pub fn given(&self) -> usize {
        self.given
    }

    /// Whether Windows refused to give a page its write access back: the system call may fail.
    pub fn refused(&self) -> bool {
        self.refused
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            OPEN.lock().unwrap_or_else(PoisonError::into_inner).retain(|(other, _)| *other != id);
        }
    }
}

/// Gives the watched pages of `at..end` their write access until the value drops, for a system
/// call about to write them: Windows fails such a call instead of raising the fault.
pub fn open(at: usize, end: usize) -> Opened {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let range = pages(at, end);
    // Before any page: a listing that comes between leaves the pages already opened alone.
    OPEN.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((id, range.start * PAGE..range.end * PAGE));
    let mut opened = Opened { id: Some(id), ..Opened::default() };
    for (first, states) in states(range, false) {
        for (i, state) in states.iter().enumerate() {
            if state.load(Ordering::Acquire) & (WATCHED | WRITE | DIRTY) == WATCHED | WRITE | DIRTY
            {
                continue;
            }
            let page = first + i;
            let (_answering, _) = answering(page * PAGE);
            match open_page(page) {
                Some(true) => opened.given += 1,
                Some(false) => opened.refused = true,
                None => {}
            }
        }
    }
    opened
}

/// Whether a write to `at` would fault for good. A page it would open is open afterwards.
pub fn write_faults(at: usize) -> bool {
    !allowed(at, Tried::Write) && !route(at, Tried::Write)
}
