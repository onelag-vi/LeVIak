use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::dirty::{self, Faults, Method};
use super::super::os::Section;
use super::super::space;
use super::{
    Access, PAGE, RESERVED, Refused, Row, Run, Source, State, Table, anywhere, pages, transact,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Store(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ram,
    Card,
}

#[derive(Clone, Debug)]
pub struct Pages {
    pub kind: Kind,
    pub section: Arc<Section>,
    pub bytes: usize,
    pub grain: usize,
    pub offsets: Vec<Option<u64>>,
    pub window: bool,
}

pub(super) struct Stored {
    pages: Pages,
    window: usize,
    shown: Vec<usize>,
    views: Views,
}

const SHORT: usize = 2 << 20;

#[derive(Default)]
struct Views {
    short: BTreeMap<(u64, usize), usize>,
    long: Vec<(u64, usize, usize)>,
}

impl Views {
    fn show(&mut self, offset: u64, at: usize, len: usize) {
        if len <= SHORT {
            self.short.insert((offset, at), len);
        } else {
            self.long.push((offset, at, len));
        }
    }

    fn over(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, usize, usize)> + '_ {
        let short = self
            .short
            .range((from.saturating_sub(SHORT as u64), 0)..(to, 0))
            .map(|(&(offset, at), &len)| (offset, at, len));
        short
            .chain(self.long.iter().copied())
            .filter(move |&(offset, _, len)| offset < to && offset + len as u64 > from)
    }

    fn hide(&mut self, offset: u64, at: usize, len: usize) {
        let to = offset + len as u64;
        let delta = at.wrapping_sub(offset as usize);
        let hit: Vec<(u64, usize, usize)> = self
            .over(offset, to)
            .filter(|&(o, a, _)| a.wrapping_sub(o as usize) == delta)
            .collect();
        for (o, a, l) in hit {
            if l <= SHORT {
                self.short.remove(&(o, a));
            } else {
                self.long.retain(|&(lo, la, _)| (lo, la) != (o, a));
            }
            if o < offset {
                self.show(o, a, (offset - o) as usize);
            }
            let end = o + l as u64;
            if end > to {
                self.show(to, a + (to - o) as usize, (end - to) as usize);
            }
        }
    }
}

struct Piece {
    at: usize,
    len: usize,
    page: u64,
    within: usize,
}

impl Stored {
    fn page_len(&self, page: usize) -> usize {
        self.pages
            .grain
            .min(self.pages.bytes - page * self.pages.grain)
    }

    fn pieces(&self, at: usize, len: usize, offset: u64) -> Result<Vec<Piece>, Refused> {
        let mut pieces = Vec::new();
        let mut done = 0;
        while done < len {
            let from = offset as usize + done;
            let (page, within) = (from / self.pages.grain, from % self.pages.grain);
            let n = (self.pages.grain - within).min(len - done);
            let first = self.pages.offsets[page].ok_or(Refused::Gone)?;
            pieces.push(Piece {
                at: at + done,
                len: n,
                page: first,
                within,
            });
            done += n;
        }
        Ok(pieces)
    }

    fn reach(&self, piece: &Piece, access: Access) -> Result<(), Refused> {
        let from = piece.page + piece.within as u64;
        space::show(&(piece.at..piece.at + piece.len), &self.pages.section, from, access)
            .map_err(Refused::kernel)
    }

    fn count(&mut self, offset: u64, at: usize, len: usize, shown: bool) {
        if shown {
            self.views.show(offset, at, len);
        } else {
            self.views.hide(offset, at, len);
        }
        let mut done = 0;
        while done < len {
            let from = offset as usize + done;
            let (page, within) = (from / self.pages.grain, from % self.pages.grain);
            let n = (self.pages.grain - within).min(len - done);
            if shown {
                self.shown[page] += n;
            } else {
                self.shown[page] -= n;
            }
            done += n;
        }
    }

    fn window_page(&self, page: usize) -> Result<(), Refused> {
        if self.window == 0 {
            return Ok(());
        }
        let at = self.window + page * self.pages.grain;
        let len = self.page_len(page);
        match self.pages.offsets[page] {
            Some(first) => self.reach(
                &Piece {
                    at,
                    len,
                    page: first,
                    within: 0,
                },
                Access::ReadWrite,
            ),
            None => space::clear(&(at..at + len)).map_err(Refused::kernel),
        }
    }
}

static STORE_GENERATION: AtomicU64 = AtomicU64::new(0);

impl Table {
    /// Changes after each store mapping is installed, replaced or removed.
    pub fn store_generation() -> u64 {
        STORE_GENERATION.load(Ordering::Acquire)
    }

    fn stored(&self, store: Store) -> Result<&Stored, Refused> {
        self.stores
            .get(store.0 as usize)
            .and_then(Option::as_ref)
            .ok_or(Refused::Asked)
    }

    fn stored_mut(&mut self, store: Store) -> Result<&mut Stored, Refused> {
        self.stores
            .get_mut(store.0 as usize)
            .and_then(Option::as_mut)
            .ok_or(Refused::Asked)
    }

    pub fn store(&mut self, pages: Pages) -> Result<Store, Refused> {
        let count = pages.bytes.div_ceil(pages.grain.max(1));
        if pages.bytes == 0
            || !pages.bytes.is_multiple_of(PAGE)
            || !pages.grain.is_power_of_two()
            || pages.grain < PAGE
            || pages.offsets.len() != count
        {
            return Err(Refused::Asked);
        }
        let mut stored = Stored {
            shown: vec![0; count],
            window: 0,
            views: Views::default(),
            pages,
        };
        if stored.pages.window {
            let grain = stored.pages.grain;
            stored.window = anywhere(stored.pages.bytes, grain.min(2 << 20))?;
            if let Err(refused) = (0..count).try_for_each(|page| stored.window_page(page)) {
                let _ = space::give(&(stored.window..stored.window + stored.pages.bytes));
                return Err(refused);
            }
        }
        let free = self.stores.iter().position(Option::is_none);
        let id = free.unwrap_or(self.stores.len());
        if id == self.stores.len() {
            self.stores.push(Some(stored));
        } else {
            self.stores[id] = Some(stored);
        }
        Ok(Store(id as u32))
    }

    pub fn close(&mut self, store: Store) -> Result<(), Refused> {
        let stored = self.stored(store)?;
        if stored.shown.iter().any(|&bytes| bytes != 0) {
            return Err(Refused::Stores);
        }
        if stored.window != 0 {
            space::give(&(stored.window..stored.window + stored.pages.bytes))
                .map_err(Refused::kernel)?;
        }
        self.stores[store.0 as usize] = None;
        Ok(())
    }

    pub fn showing(
        &self,
        store: Store,
        offset: u64,
        len: usize,
    ) -> Result<Vec<Range<usize>>, Refused> {
        let mut shown: Vec<_> = self.views(store, offset, len)?.collect();
        shown.sort_unstable_by_key(|range| range.start);
        Ok(shown)
    }

    fn views(&self, store: Store, offset: u64, len: usize) -> Result<impl Iterator<Item = Range<usize>> + '_, Refused> {
        let stored = self.stored(store)?;
        let to = offset.checked_add(len as u64).ok_or(Refused::Asked)?;
        Ok(stored.views.over(offset, to).map(move |(o, a, l)| {
            let (lo, hi) = (o.max(offset), (o + l as u64).min(to));
            a + (lo - o) as usize..a + (hi - o) as usize
        }))
    }

    pub fn aliases(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        for row in self.rows_over(range) {
            if let Source::Store { store, offset } = row.source
                && let Ok(views) = self.views(store, offset, row.range.len())
            {
                out.extend(views.filter(|v| !row.range.contains(&v.start)));
            }
        }
        out
    }

    pub fn shown_bytes(&self, store: Store) -> Result<usize, Refused> {
        Ok(self.stored(store)?.shown.iter().sum())
    }

    pub fn window(&self, store: Store) -> Option<usize> {
        self.stored(store)
            .ok()
            .map(|stored| stored.window)
            .filter(|&window| window != 0)
    }

    pub fn page_gone(&mut self, store: Store, page: usize) -> Result<(), Refused> {
        let stored = self.stored_mut(store)?;
        if page >= stored.shown.len() {
            return Err(Refused::Asked);
        }
        if stored.shown[page] != 0 {
            return Err(Refused::Stores);
        }
        stored.pages.offsets[page] = None;
        stored.window_page(page)
    }

    pub fn page_back(&mut self, store: Store, page: usize, offset: u64) -> Result<(), Refused> {
        let stored = self.stored_mut(store)?;
        if page >= stored.shown.len() {
            return Err(Refused::Asked);
        }
        stored.pages.offsets[page] = Some(offset);
        stored.window_page(page)
    }

    fn uncount(&mut self, rows: &[Row]) {
        for row in rows {
            if let Source::Store { store, offset } = row.source
                && let Ok(stored) = self.stored_mut(store)
            {
                stored.count(offset, row.range.start, row.range.len(), false);
            }
        }
    }

    fn store_change(&self, at: usize) -> u64 {
        let (_, &generation) = self.store_changes.range(..=at).next_back().expect("inside a reservation");
        generation
    }

    pub(super) fn cut_store_change(&mut self, at: usize) {
        self.store_changes.insert(at, self.store_change(at));
    }

    /// The longest prefix either entirely newer than the snapshot or entirely unchanged.
    pub(in crate::mem) fn store_span(
        &self,
        at: usize,
        end: usize,
        snapshot: Option<u64>,
    ) -> (usize, bool) {
        let Some(snapshot) = snapshot.filter(|&s| s != Self::store_generation()) else {
            return (end, false);
        };
        let changed = self.store_change(at) > snapshot;
        let stop = self
            .store_changes
            .range(at + 1..end)
            .find(|&(_, &generation)| (generation > snapshot) != changed)
            .map_or(end, |(&start, _)| start);
        (stop, changed)
    }

    fn record(&mut self, range: &std::ops::Range<usize>, run: Run) -> Result<(), Refused> {
        let generation = Self::store_generation() + 1;
        for part in self.covering(range)? {
            let (start, end) = (range.start.max(part.start), range.end.min(part.end));
            let source = run.source.skip(start - range.start);
            let watched = run.state == State::Committed && self.watch_at(part.start).is_some();
            let method = if watched { Method::Faults } else { Method::Kernel };
            self.set(start, end, Run { source, method, ..run }, &part);
            if end < part.end {
                self.cut_store_change(end);
            }
            self.store_changes
                .extract_if(start + 1..end, |_, _| true)
                .for_each(drop);
            self.store_changes.insert(start, generation);
            if watched {
                dirty::committed(start, end, run.access);
            }
        }
        STORE_GENERATION.store(generation, Ordering::Release);
        Ok(())
    }

    fn gone(rows: &[Row]) {
        for row in rows {
            if row.state == State::Committed {
                dirty::gone(row.range.start, row.range.end);
            }
        }
    }

    pub fn map(
        &mut self,
        at: usize,
        len: usize,
        store: Store,
        offset: u64,
        access: Access,
    ) -> Result<(), Refused> {
        self.map_as(at, len, store, offset, access, true)
    }

    pub fn map_unpublished(
        &mut self,
        at: usize,
        len: usize,
        store: Store,
        offset: u64,
        access: Access,
    ) -> Result<(), Refused> {
        self.map_as(at, len, store, offset, access, false)
    }

    pub fn publish(&mut self, at: usize, len: usize) -> Result<(), Refused> {
        let range = pages(at, len)?;
        let first = self.runs.range(..=range.start).next_back();
        let unpublished: Vec<Range<usize>> = first
            .into_iter()
            .chain(self.runs.range(range.start + 1..range.end))
            .filter(|(_, run)| run.end > range.start && run.shows() && !run.published)
            .map(|(&start, run)| start.max(range.start)..run.end.min(range.end))
            .collect();
        for piece in unpublished {
            self.cut(piece.start);
            self.cut(piece.end);
            let Some(run) = self.runs.get_mut(&piece.start) else {
                continue;
            };
            run.published = true;
            super::bits::shown_on(piece.clone());
            if let Some((&base, held)) = self.reservations.range(..=piece.start).next_back() {
                let inside = base..held.end;
                self.merge_around(piece.start, piece.end, &inside);
            }
        }
        Ok(())
    }

    fn map_as(
        &mut self,
        at: usize,
        len: usize,
        store: Store,
        offset: u64,
        access: Access,
        publish: bool,
    ) -> Result<(), Refused> {
        let range = pages(at, len)?;
        if range.start != at || range.len() != len || !(offset as usize).is_multiple_of(PAGE) {
            return Err(Refused::Asked);
        }
        let _parts = self.covering(&range)?;
        self.unpinned(&range, None)?;
        let before = self.over(range.clone());
        let stored = self.stored(store)?;
        if (offset as usize)
            .checked_add(len)
            .is_none_or(|end| end > stored.pages.bytes)
        {
            return Err(Refused::Asked);
        }
        let pieces = stored.pieces(at, len, offset)?;
        let mut done = 0;
        let mut refused = None;
        super::bits::gone(range.clone());
        if access == Access::None {
            let mapped = before
                .iter()
                .any(|row| row.state == State::Committed && row.access != Access::None);
            let held = dirty::replace(at, at + len, || {
                if mapped { space::clear(&range) } else { Ok(()) }
            });
            if let Err(error) = held {
                self.rebit(range);
                return Err(Refused::kernel(error));
            }
            done = len;
        } else {
            dirty::replace(at, at + len, || {
                for piece in &pieces {
                    if let Err(kernel) = stored.reach(piece, access) {
                        refused = Some(kernel);
                        break;
                    }
                    done += piece.len;
                }
            });
        }
        let shown = at..at + done;
        if done != 0 {
            let replaced: Vec<Row> = before
                .into_iter()
                .filter(|row| row.range.start < shown.end)
                .map(|row| Row {
                    range: row.range.start..row.range.end.min(shown.end),
                    ..row
                })
                .collect();
            // Their marks stay until `record` puts the new ones over them, all at once.
            self.uncount(&replaced);
            self.stored_mut(store)?.count(offset, at, done, true);
            let run = Run {
                end: shown.end,
                state: State::Committed,
                access,
                source: Source::Store { store, offset },
                method: Method::Kernel,
                published: publish,
            };
            self.record(&shown, run)?;
        }
        if done != len {
            self.rebit(at + done..at + len);
        }
        refused.map_or(Ok(()), Err)
    }

    pub fn unmap(&mut self, at: usize, len: usize) -> Result<(), Refused> {
        let range = pages(at, len)?;
        self.covering(&range)?;
        self.unpinned(&range, None)?;
        let before = self.over(range.clone());
        let mapped = before.iter().any(|row| match row.source {
            Source::Nothing => false,
            Source::Store { .. } => row.access != Access::None,
            Source::Anonymous => true,
        });
        super::bits::gone(range.clone());
        let held = dirty::replace(range.start, range.end, || {
            if mapped { space::clear(&range) } else { Ok(()) }
        });
        if let Err(error) = held {
            self.rebit(range);
            return Err(Refused::kernel(error));
        }
        Self::gone(&before);
        self.uncount(&before);
        self.record(&range, RESERVED)
    }

    pub(super) fn reprotect(
        &self,
        start: usize,
        run: &Run,
        access: Access,
        watch: Option<Faults>,
    ) -> Result<(), Refused> {
        let range = start..run.end;
        let protected = || {
            dirty::protect(start, run.end, watch.is_some(), access).map_err(Refused::kernel)
        };
        let Source::Store { store, offset } = run.source else {
            return protected();
        };
        if run.access != Access::None && access != Access::None {
            return protected();
        }
        if access == Access::None {
            dirty::replace(start, run.end, || {
                if run.mapped() { space::clear(&range) } else { Ok(()) }
            })
            .map_err(Refused::kernel)?;
        } else {
            let stored = self.stored(store)?;
            let pieces = stored.pieces(start, range.len(), offset)?;
            pieces.iter().try_for_each(|piece| stored.reach(piece, access))?;
        }
        if watch.is_some() {
            dirty::committed(start, run.end, access);
        }
        Ok(())
    }
}

pub fn store(pages: Pages) -> Result<Store, Refused> {
    let mut pages = Some(pages);
    transact(|table| {
        pages
            .take()
            .map_or(Err(Refused::Asked), |pages| table.store(pages))
    })
}

pub fn ram(bytes: usize, window: bool) -> Result<Store, Refused> {
    let section = Section::new(bytes).map_err(Refused::kernel)?;
    store(Pages {
        kind: Kind::Ram,
        section: Arc::new(section),
        bytes,
        grain: bytes.next_power_of_two().max(PAGE),
        offsets: vec![Some(0)],
        window,
    })
}

pub fn close(store: Store) -> Result<(), Refused> {
    transact(|table| table.close(store))
}

pub fn window(store: Store) -> Option<usize> {
    transact(|table| table.window(store))
}

pub fn showing(store: Store, offset: u64, len: usize) -> Result<Vec<Range<usize>>, Refused> {
    transact(|table| table.showing(store, offset, len))
}

pub fn shown_bytes(store: Store) -> Result<usize, Refused> {
    transact(|table| table.shown_bytes(store))
}

pub fn page_gone(store: Store, page: usize) -> Result<(), Refused> {
    transact(|table| table.page_gone(store, page))
}

pub fn page_back(store: Store, page: usize, offset: u64) -> Result<(), Refused> {
    transact(|table| table.page_back(store, page, offset))
}

pub fn map(
    at: usize,
    len: usize,
    store: Store,
    offset: u64,
    access: Access,
) -> Result<(), Refused> {
    transact(|table| table.map(at, len, store, offset, access))
}

pub fn map_unpublished(
    at: usize,
    len: usize,
    store: Store,
    offset: u64,
    access: Access,
) -> Result<(), Refused> {
    transact(|table| table.map_unpublished(at, len, store, offset, access))
}

pub fn publish(at: usize, len: usize) -> Result<(), Refused> {
    transact(|table| table.publish(at, len))
}

pub fn unmap(at: usize, len: usize) -> Result<(), Refused> {
    transact(|table| table.unmap(at, len))
}
