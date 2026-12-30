//! Which pages of a reservation were written. Windows tells that of private memory only, so every
//! watch here works by a fault on the first write to each page since its reset.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use super::table::{State, Table, transact};
use super::{Access, PAGE, router, space};

pub use super::router::Opened;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faults {
    Afforded,
    /// Always refused on Windows.
    NotAfforded,
    Every,
}

/// How a page's writes are found: `Faults` in a watched reservation. `Kernel` is what rows say of
/// every other page, as on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Kernel,
    Faults,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Asked,
    NotWatched,
    NotAfforded { at: usize },
    Watched(Faults),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Asked => write!(f, "not a range of whole pages in one reservation"),
            Refusal::NotWatched => write!(f, "no watched reservation holds the range"),
            Refusal::NotAfforded { at } => write!(
                f,
                "{at:#x}: writes are seen only by a fault on the first write to each page, and this watch cannot afford one"
            ),
            Refusal::Watched(faults) => {
                write!(f, "the reservation is already watched as {faults:?}")
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub pages: Vec<usize>,
    pub stopped: usize,
    pub blind: usize,
    /// Ranges skipped by a drain because they changed since the CPU view was read.
    pub remapped: Vec<Range<usize>>,
}

/// Watches the whole reservation at `base`. Every page committed there counts as written.
pub fn watch(base: usize, faults: Faults) -> Result<(), Refusal> {
    if faults == Faults::NotAfforded {
        return Err(Refusal::NotAfforded { at: base });
    }
    router::install();
    transact(|table| {
        let held = table
            .reservation(base)
            .filter(|held| held.range.start == base)
            .ok_or(Refusal::NotWatched)?;
        let already = table.watched(base).map(|(_, watching)| watching);
        if let Some(watching) = already.filter(|&watching| watching != faults) {
            return Err(Refusal::Watched(watching));
        }
        table.set_watch(base, faults).map_err(|_gone| Refusal::NotWatched)?;
        rearm(table, held.range);
        released();
        Ok(())
    })
}

/// Makes every committed page of `range`, in a watched reservation, count as written.
fn rearm(table: &Table, range: Range<usize>) {
    for row in table.over(range) {
        if row.state == State::Committed {
            router::rearm(row.range.start, row.range.end, row.access);
        }
    }
}

/// Tells the watch that something other than the table changed what `[at, at + len)` shows.
pub fn remapped(at: usize, len: usize) {
    let Ok(range) = pages(at, len) else { return };
    transact(|table| {
        let mut next = range.start;
        while next < range.end {
            let Some(held) = table.reservation(next).map(|held| held.range) else {
                match table.next_reservation(next) {
                    Some(start) => next = start,
                    None => break,
                }
                continue;
            };
            let end = held.end.min(range.end);
            if table.watched(next).is_some() {
                rearm(table, next..end);
            }
            next = end;
        }
    });
}

pub fn method(at: usize) -> Option<Method> {
    let info = super::table::query(at)?;
    (info.state == State::Committed).then_some(info.method)
}

fn pages(at: usize, len: usize) -> Result<Range<usize>, Refusal> {
    let end = at
        .checked_add(len)
        .and_then(|end| end.checked_next_multiple_of(PAGE))
        .filter(|_| len > 0)
        .ok_or(Refusal::Asked)?;
    Ok(at - at % PAGE..end)
}

#[derive(Debug)]
pub enum DrainItem {
    Ok(Written),
    Fallback,
}

/// Lists the pages of `range` written since their reset, at most `max`. With `snapshot`, the store
/// generation its views were read at, what was mapped since is told apart and keeps its writes.
fn list(table: &Table, range: Range<usize>, reset: bool, max: usize, snapshot: Option<u64>) -> Written {
    let mut found = Written { stopped: range.end, ..Written::default() };
    'rows: for row in table.rows_over(range.clone()) {
        let mut from = row.range.start;
        while from < row.range.end {
            if found.pages.len() >= max {
                break 'rows;
            }
            let (stop, remapped) = table.store_span(from, row.range.end, snapshot);
            if remapped {
                found.remapped.push(from..stop);
            } else if row.state == State::Committed {
                router::listed(from, stop, reset, max, &mut found.pages);
            }
            from = stop;
        }
    }
    if found.pages.len() >= max {
        found.stopped = found.pages.last().map_or(range.start, |&last| last + PAGE);
    }
    found
}

/// Drains many `(at, end, store_generation)` page ranges under one hold of the table. A range not covered by watched
/// reservations that `accept` takes comes back as [`DrainItem::Fallback`], with nothing reset.
pub fn drain_many(
    requests: &[(usize, usize, u64)],
    accept: impl Fn(usize, u64) -> bool,
) -> Vec<DrainItem> {
    let covered = |table: &Table, at: usize, end: usize| {
        let mut next = at;
        while next < end {
            match table.watched_with_shell(next) {
                Some((held, _, shell)) if accept(held.start, shell) => next = held.end,
                _ => return false,
            }
        }
        end > at && at.is_multiple_of(PAGE) && end.is_multiple_of(PAGE)
    };
    transact(|table| {
        requests
            .iter()
            .map(|&(at, end, stores)| {
                if !covered(table, at, end) {
                    return DrainItem::Fallback;
                }
                DrainItem::Ok(list(table, at..end, true, usize::MAX, Some(stores)))
            })
            .collect()
    })
}

/// The pages of one watched reservation written since their reset, at most `max`; `stopped` is
/// where a call for the rest begins.
pub fn written(at: usize, len: usize, reset: bool, max: usize) -> Result<Written, Refusal> {
    written_since(at, len, reset, max, None)
}

fn written_since(at: usize, len: usize, reset: bool, max: usize, snapshot: Option<u64>) -> Result<Written, Refusal> {
    let range = pages(at, len)?;
    transact(|table| {
        let (held, _) = table.watched(range.start).ok_or(Refusal::NotWatched)?;
        if range.end > held.end {
            return Err(Refusal::NotWatched);
        }
        Ok(list(table, range.clone(), reset, max, snapshot))
    })
}

/// Drain written pages and report whether [`maybe_written`] covers the watch: here it always does.
/// `stores` is the store generation sampled before walking the CPU views: a newer mapping keeps
/// its writes for the next walk.
pub fn drain(at: usize, len: usize, stores: u64) -> Result<(Written, bool), Refusal> {
    written_since(at, len, true, usize::MAX, Some(stores)).map(|found| (found, true))
}

/// Whether a listing of `[at, at + len)`, all of it committed in a watched reservation, could list
/// a page: false only where none was written since its reset. No lock and no system call.
pub fn maybe_written(at: usize, len: usize) -> bool {
    pages(at, len).is_ok_and(|range| router::any_written(range.start, range.end))
}

static WATCHES: AtomicU64 = AtomicU64::new(0);

/// Changes when a watch begins or a watched reservation is released, split or joined.
pub fn watches() -> u64 {
    WATCHES.load(Ordering::Acquire)
}

pub(super) fn released() {
    WATCHES.fetch_add(1, Ordering::AcqRel);
}

pub fn reset(at: usize, len: usize) -> Result<(), Refusal> {
    written(at, len, true, usize::MAX).map(|_| ())
}

/// Gives `[at, at + len)` write access until the value drops, for a system call about to write it.
pub fn open(at: usize, len: usize) -> Opened {
    pages(at, len).map_or_else(|_| Opened::default(), |range| router::open(range.start, range.end))
}

/// Runs `replace`, which maps over `at..end`, with the faults there held back until it is done.
pub(super) fn replace<R>(at: usize, end: usize, replace: impl FnOnce() -> R) -> R {
    router::REPLACE.closed(&(at..end), replace)
}

pub(super) fn committed(at: usize, end: usize, access: Access) {
    router::watched(at, end, access);
}

pub(super) fn gone(at: usize, end: usize) {
    router::gone(at, end);
}

pub(super) fn protect(at: usize, end: usize, watched: bool, access: Access) -> std::io::Result<()> {
    if watched {
        router::protect(at, end, access)
    } else {
        space::protect(&(at..end), access.bits())
    }
}

#[cfg(test)]
mod tests;
