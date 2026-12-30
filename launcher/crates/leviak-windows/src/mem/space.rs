//! Linux's fixed mappings over Windows's: any whole pages of a range taken here can be cleared,
//! filled or made to show a section, whatever lies there and however it was cut before.
//!
//! Windows frees part of private memory, but a view goes as a whole. One that is cut is taken away
//! and its edges shown again; a thread that touches an edge meanwhile faults, and waits at
//! [`router::SPLIT`] until it is back.

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::os::{self, GRANULARITY, PAGE, Section};
use super::{Access, router};

#[derive(Clone, Debug)]
enum What {
    Placeholder,
    /// A placeholder that was here when the process began, and that no one has taken.
    Given,
    Private,
    View { section: Arc<Section>, offset: u64 },
}

#[derive(Clone, Debug)]
struct Block {
    end: usize,
    what: What,
}

/// No view crosses a multiple of this, so that cutting one, which takes it away and shows it
/// again, costs little however much was mapped at once.
const VIEW: usize = 2 << 20;

type Blocks = BTreeMap<usize, Block>;

/// What Windows has at every range taken here, one block for each allocation.
static BLOCKS: Mutex<Blocks> = Mutex::new(BTreeMap::new());

fn blocks() -> MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidInput)
}

/// Takes `len` bytes as a placeholder at `at`, where nothing may be.
pub fn take(at: usize, len: usize) -> io::Result<()> {
    if let Some(block) = blocks().get_mut(&at)
        && matches!(block.what, What::Given)
        && block.end == at + len
    {
        block.what = What::Placeholder;
        return Ok(());
    }
    let got = os::reserve(Some(at), len)?;
    if got != at {
        // SAFETY: the placeholder just made, which no one has seen.
        let _ = unsafe { os::release(got) };
        return Err(invalid());
    }
    blocks().insert(at, Block { end: at + len, what: What::Placeholder });
    Ok(())
}

/// Takes `len` bytes as a placeholder somewhere inside `within`.
pub fn take_within(within: Range<usize>, len: usize, align: usize) -> io::Result<usize> {
    let at = os::reserve_within(within, len, align.max(GRANULARITY))?;
    blocks().insert(at, Block { end: at + len, what: What::Placeholder });
    Ok(at)
}

/// Takes note of the placeholders `parts`, made by whoever started this process. False, and
/// nothing noted, unless each is there exactly.
pub fn adopt(parts: &[Range<usize>]) -> bool {
    let there = |part: &Range<usize>| {
        os::region(part.start)
            .is_some_and(|region| region.range == *part && !region.free && !region.committed)
    };
    let mut blocks = blocks();
    if parts.is_empty() || !parts.iter().all(|part| there(part) && over(&blocks, part).is_empty()) {
        return false;
    }
    for part in parts {
        blocks.insert(part.start, Block { end: part.end, what: What::Given });
    }
    true
}

fn over(blocks: &Blocks, range: &Range<usize>) -> Vec<(usize, Block)> {
    let first = blocks.range(..=range.start).next_back().filter(|(_, b)| b.end > range.start);
    first
        .into_iter()
        .chain(blocks.range(range.start + 1..range.end.max(range.start + 1)))
        .map(|(&start, block)| (start, block.clone()))
        .collect()
}

/// Shows an edge of a view again, page protections included.
fn show_edge(
    section: &Section,
    offset: u64,
    edge: &Range<usize>,
    protections: &[(Range<usize>, u32)],
) -> io::Result<()> {
    section.show(offset, edge, Access::ReadWriteExecute)?;
    for (part, protect) in protections {
        let part = part.start.max(edge.start)..part.end.min(edge.end);
        if !part.is_empty() {
            // SAFETY: the view just shown, whose protections these were.
            unsafe { os::protect(&part, *protect) }?;
        }
    }
    Ok(())
}

/// Takes `part` out of the view `whole` and shows what is left of it again.
fn cut_view(
    whole: &Range<usize>,
    part: &Range<usize>,
    section: &Section,
    offset: u64,
) -> io::Result<()> {
    if part == whole {
        // SAFETY: the caller gives the view up.
        return unsafe { os::hide(whole.start) };
    }
    let edges = [whole.start..part.start, part.end..whole.end];
    router::SPLIT.closed(whole, || {
        let mut protections = Vec::new();
        for edge in edges.iter().filter(|edge| !edge.is_empty()) {
            protections.extend(super::protections(edge)?);
        }
        // SAFETY: the caller gives `part` up, and the edges come back before the gate opens.
        unsafe { os::hide(whole.start) }?;
        os::split(part)?;
        for edge in edges.iter().filter(|edge| !edge.is_empty()) {
            let from = offset + (edge.start - whole.start) as u64;
            if let Err(error) = show_edge(section, from, edge, &protections) {
                panic!("title memory lost at {edge:#x?}: {error}");
            }
        }
        Ok(())
    })
}

/// Leaves exactly one placeholder at `range`.
fn clear_in(blocks: &mut Blocks, range: &Range<usize>) -> io::Result<()> {
    let found = over(blocks, range);
    let mut next = range.start;
    for (start, block) in &found {
        if (*start).max(range.start) != next {
            return Err(invalid());
        }
        next = block.end;
    }
    if range.is_empty() || next < range.end {
        return Err(invalid());
    }
    for (start, block) in &found {
        let whole = *start..block.end;
        let part = whole.start.max(range.start)..whole.end.min(range.end);
        match &block.what {
            What::Placeholder | What::Given if part == whole => {}
            What::Placeholder | What::Given => os::split(&part)?,
            // SAFETY: the caller gives the range up.
            What::Private => unsafe { os::empty(&part) }?,
            What::View { section, offset } => cut_view(&whole, &part, section, *offset)?,
        }
        blocks.remove(start);
        for edge in [whole.start..part.start, part.end..whole.end] {
            if edge.is_empty() {
                continue;
            }
            let what = match &block.what {
                What::View { section, offset } => What::View {
                    section: Arc::clone(section),
                    offset: offset + (edge.start - whole.start) as u64,
                },
                other => other.clone(),
            };
            blocks.insert(edge.start, Block { end: edge.end, what });
        }
        blocks.insert(part.start, Block { end: part.end, what: What::Placeholder });
    }
    if found.len() > 1 {
        os::join(range)?;
        for (start, _) in &found[1..] {
            blocks.remove(start);
        }
        blocks.insert(range.start, Block { end: range.end, what: What::Placeholder });
    }
    Ok(())
}

/// Takes away whatever is at `range` and keeps the addresses.
pub fn clear(range: &Range<usize>) -> io::Result<()> {
    clear_in(&mut blocks(), range)
}

/// Takes away whatever is at `range` and gives the addresses back to Windows.
pub fn give(range: &Range<usize>) -> io::Result<()> {
    let mut blocks = blocks();
    clear_in(&mut blocks, range)?;
    // SAFETY: a placeholder, which holds no memory.
    unsafe { os::release(range.start) }?;
    blocks.remove(&range.start);
    Ok(())
}

/// Puts zeroed private memory at `range`.
pub fn fill(range: &Range<usize>, access: Access) -> io::Result<()> {
    let mut blocks = blocks();
    clear_in(&mut blocks, range)?;
    os::fill(range, access)?;
    blocks.insert(range.start, Block { end: range.end, what: What::Private });
    Ok(())
}

/// Shows `section` from `offset` at `range`. What was there is gone by the time Windows can refuse,
/// so a refusal over anything but a placeholder ends the process.
pub fn show(
    range: &Range<usize>,
    section: &Arc<Section>,
    offset: u64,
    access: Access,
) -> io::Result<()> {
    router::install();
    let mut blocks = blocks();
    let empty = over(&blocks, range).iter().all(|(_, b)| matches!(b.what, What::Placeholder));
    clear_in(&mut blocks, range)?;
    let mut at = range.start;
    while at < range.end {
        let part = at..(at + 1).next_multiple_of(VIEW).min(range.end);
        let from = offset + (at - range.start) as u64;
        if part.end < range.end {
            os::split(&part)?;
            blocks.insert(at, Block { end: part.end, what: What::Placeholder });
            blocks.insert(part.end, Block { end: range.end, what: What::Placeholder });
        }
        if let Err(error) = section.show(from, &part, access) {
            assert!(empty, "title memory lost at {range:#x?}: {error}");
            clear_in(&mut blocks, range)?;
            return Err(error);
        }
        let what = What::View { section: Arc::clone(section), offset: from };
        blocks.insert(at, Block { end: part.end, what });
        at = part.end;
    }
    Ok(())
}

/// Sets the protection of `range`, over as many allocations as it spans.
pub fn protect(range: &Range<usize>, protect: u32) -> io::Result<()> {
    // SAFETY: title memory, which no Rust reference covers.
    if range.is_empty() || unsafe { os::protect(range, protect) }.is_ok() {
        return Ok(());
    }
    // Windows protects within one allocation at a time, and a region never crosses two.
    let mut at = range.start;
    while at < range.end {
        let region = os::region(at).filter(|region| region.committed).ok_or_else(invalid)?;
        let end = region.range.end.min(range.end);
        // SAFETY: as above.
        unsafe { os::protect(&(at..end), protect) }?;
        at = end;
    }
    Ok(())
}

/// What is in the way of holding `space`, `ours` aside.
pub fn foreign(space: &Range<usize>, ours: &[(usize, usize)]) -> Vec<Range<usize>> {
    let blocks = blocks();
    let given = |at| matches!(blocks.get(&at), Some(Block { what: What::Given, .. }));
    let mut found = Vec::new();
    let mut at = space.start;
    while at < space.end {
        let Some(region) = os::region(at) else { break };
        let end = region.range.end.min(space.end);
        if !region.free && !given(at) && !ours.iter().any(|&(a, b)| a <= at && at < b) {
            found.push(at..end);
        }
        at = end.max(at + PAGE);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_windows_refuses_partway_leaves_one_placeholder() {
        let at = take_within(1 << 45..1 << 46, 2 * VIEW, VIEW).unwrap();
        let range = at..at + 2 * VIEW;
        let section = Arc::new(Section::new(VIEW).unwrap());
        assert!(show(&range, &section, 0, Access::ReadWrite).is_err(), "past the section's end");
        fill(&range, Access::ReadWrite).unwrap();
        give(&range).unwrap();
        assert!(os::region(at).unwrap().free);
    }
}
