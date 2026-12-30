//! How much of its large buffers the engine wrote (`docs/PC_RENDER.md`, "Memory").
//!
//! The engine fills some buffers of one to three MiB in every frame, from their first byte on: rows it counts, which it copies or writes there right
//! before the unlock. The lock does not say how many, so all of the buffer went to the card. The number is in the engine's own variables, and which
//! those are was read in its code for each place that unlocks such a buffer. Here is that list. What lies behind the counted rows is what
//! the last unlock left there, on both sides: the card has the same bytes as if all had been copied.
//!
//! A place counts as known only if the call came from it (the return address is where that code's frame has it) and the buffer is one of the three
//! the engine turns there. Everything else is copied whole.
//!
//! `LEVIAK_PC_RENDER_BUFFER_PARTS`: `0` copies all, `check` copies all and looks whether the engine wrote behind them, else such parts are copied.
use std::collections::HashMap;
use std::sync::OnceLock;

use windows::Win32::System::Threading::GetCurrentThreadStackLimits;

use crate::title::get;

/// What is done with what is known here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Whole,
    Parts,
    Check,
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("LEVIAK_PC_RENDER_BUFFER_PARTS").ok().as_deref()))
}

fn mode_of(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "no" | "false") => Mode::Whole,
        Some("check") => Mode::Check,
        _ => Mode::Parts,
    }
}

/// Buffers smaller than this are not looked up.
pub(super) const LARGE: u64 = 256 << 10;

/// Where the number of rows is.
enum Rows {
    /// Variables of the image; the least of them counts. Each: its address, and whether it has 16 bits (else 32).
    Counted(&'static [(usize, bool)]),
    /// A table of ranges in the image (how many there are, then its address). Each has 20 bytes, and the first row after it at 12.
    Ranges(usize),
}

/// A place that fills a buffer.
struct Place {
    /// Where the unlock returns to, and how far above the stack pointer the lock lies there. None: the lock is the image's own, at this address.
    from: Result<(usize, usize), usize>,
    /// The variable with the address of the engine's three buffers, which take turns.
    ring: usize,
    rows: Rows,
    row: u64,
}

const PLACES: [Place; 7] = [
    // 1,900,544 bytes: records that several functions add, each at the number as it is, which it then makes one more.
    Place { from: Ok((0x16F_0426, 0x150)), ring: 0x840_6368, rows: Rows::Counted(&[(0x840_D918, true)]), row: 116 },
    // 557,056 bytes.
    Place { from: Ok((0x16F_0544, 0x40)), ring: 0x840_6410, rows: Rows::Counted(&[(0x840_643C, true), (0x840_6478, true)]), row: 68 },
    // 1,179,648 bytes.
    Place { from: Ok((0x16F_0668, 0x40)), ring: 0x840_6418, rows: Rows::Counted(&[(0x840_644C, false)]), row: 48 },
    // 1,081,344 bytes.
    Place { from: Ok((0x16F_1E59, 0x40)), ring: 0x840_6370, rows: Rows::Counted(&[(0x840_C804, false)]), row: 176 },
    // 1,536,000 bytes.
    Place { from: Ok((0xB5_C87A, 0x20)), ring: 0x983_C140, rows: Rows::Counted(&[(0x983_C150, false)]), row: 64 },
    // 1,048,576 bytes.
    Place { from: Ok((0xC1_6A7E, 0x20)), ring: 0x7C8_2278, rows: Rows::Counted(&[(0x7EC_81E4, false)]), row: 16 },
    // 2,621,440 bytes: rows dealt out in ranges, which are written while the lock is open.
    Place { from: Err(0x7BE_0330), ring: 0x7BE_0328, rows: Rows::Ranges(0x7BE_02C0), row: 16 },
];

/// The instances of a ray list (2,097,152 bytes, twice a frame): a function that is given a description, and its caller, whose frame has that.
mod instances {
    /// Where the unlock returns to, and the lock above the stack pointer there.
    pub(super) const FROM: (usize, usize) = (0x7_58E8, 0x70);
    /// Where that function returns to, and how far above the lock this stands.
    pub(super) const CALLER: (usize, usize) = (0x16E_FB5D, 0x88);
    /// Above the lock: the description's address of the three buffers, and its number of instances with flags above.
    pub(super) const RING: usize = 0x1A8;
    pub(super) const COUNT: usize = 0x1B0;
    pub(super) const COUNTED: u32 = 0x3FF_FFFF;
    pub(super) const ROW: u64 = 64;
}

/// The lists of what is near each cell of a grid (2,211,840 bytes): numbers of 32 bits, one behind the other. The function that writes them returns
/// how many there are, and its caller keeps that right before the unlock.
mod lists {
    pub(super) const FROM: (usize, usize) = (0xA0_5D85, 0x20);
    /// The engine's keepers of such lists: where their addresses are, and (16 bits) how many.
    pub(super) const KEEPERS: usize = 0xAB5_6030;
    pub(super) const HOW_MANY: usize = 0xAB5_6038;
    /// In a keeper: how many numbers were written, and the buffer.
    pub(super) const COUNT: usize = 0x24;
    pub(super) const BUFFER: usize = 0x28;
    pub(super) const ROW: u64 = 4;
}

/// Whether `object` is one of the three at `ring`.
///
/// # Safety
/// `ring` is 0 or the address of three objects'.
unsafe fn turns(ring: usize, object: usize) -> bool {
    // SAFETY: the caller's.
    ring != 0 && unsafe { get::<[usize; 3]>(ring) }.contains(&object)
}

/// How many bytes from the first on the engine wrote into `object` under `lock`, at the most, if that is known.
///
/// # Safety
/// The image is the build [`crate::title::BUILD`], mapped at `base`. `lock` is a lock of the engine's on `object`, and its unlock was called by this thread
/// and has not returned.
pub(super) unsafe fn written(base: usize, lock: usize, object: usize) -> Option<u64> {
    // SAFETY: the caller's: the image's own variables, and the frames of functions that have not returned.
    unsafe {
        let stack = our_callers();
        // (The lock can lie right above our own frames. What is asked is only whether the one word below it that is read belongs to the caller's.)
        let returns = |(to, above): (usize, usize)| stack.contains(&(lock.wrapping_sub(above + 8))) && stack.contains(&(lock + ABOVE)) && get::<usize>(lock - above - 8) == base + to;
        for p in &PLACES {
            let here = match p.from {
                Ok(from) => returns(from),
                Err(own) => lock == base + own,
            };
            if !here {
                continue;
            }
            if !turns(get(base + p.ring), object) {
                return None;
            }
            let rows = match p.rows {
                Rows::Counted(all) => all.iter().map(|&(at, short)| if short { u32::from(get::<u16>(base + at)) } else { get(base + at) }).min()?,
                Rows::Ranges(at) => {
                    let (n, table) = (get::<u32>(base + at) as usize, get::<usize>(base + at + 8));
                    if table == 0 {
                        return None;
                    }
                    (0..n).map(|i| get::<u32>(table + i * 20 + 12)).max()?
                }
            };
            return Some(u64::from(rows) * p.row);
        }
        if returns(instances::FROM) && get::<usize>(lock + instances::CALLER.1) == base + instances::CALLER.0 && turns(get(lock + instances::RING), object) {
            return Some(u64::from(get::<u32>(lock + instances::COUNT) & instances::COUNTED) * instances::ROW);
        }
        if returns(lists::FROM) {
            let (keepers, n) = (get::<usize>(base + lists::KEEPERS), usize::from(get::<u16>(base + lists::HOW_MANY)));
            if keepers == 0 {
                return None;
            }
            let keeper = (0..n).map(|i| get::<usize>(keepers + i * 8)).find(|&k| k != 0 && get::<usize>(k + lists::BUFFER) == object)?;
            return Some(u64::from(get::<u32>(keeper + lists::COUNT)) * lists::ROW);
        }
        None
    }
}

/// More than any place above looks above its lock.
const ABOVE: usize = 0x200;

/// Where the frames of this thread's callers lie.
#[inline(never)]
fn our_callers() -> std::ops::Range<usize> {
    let (mut low, mut high) = (0, 0);
    // SAFETY: writes the two numbers.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    std::ptr::from_ref(&low) as usize..high
}

/// Looks whether the engine wrote behind the part that is thought to be all: what lay there at the last unlock, by the buffer's address.
#[derive(Default)]
pub(super) struct Check(HashMap<u64, Vec<u8>>);

impl Check {
    /// The buffer at `address` has these bytes now, of which the first `part` are said to be all that is new. Says where the last other one is that differs
    /// (`None`: there is none, or the buffer is new here).
    pub(super) fn look(&mut self, address: u64, now: &[u8], part: usize) -> Option<usize> {
        let before = self.0.entry(address).or_default();
        let past = if before.len() == now.len() && before[part..] != now[part..] { (part..now.len()).rev().find(|&i| before[i] != now[i]) } else { None };
        before.clear();
        before.extend_from_slice(now);
        past
    }

    pub(super) fn forget(&mut self, address: u64) {
        self.0.remove(&address);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::title::put;
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    /// Room for an image with nothing in it but the variables a test puts there.
    pub(in crate::render) fn image() -> usize {
        // SAFETY: a plain reservation of our own; its pages are zero, and take no memory until they are written.
        let base = unsafe { VirtualAlloc(None, 0xB00_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        base
    }

    /// The frame of the place that copies rows of 64 bytes, and has `rows` of them: calls `f` with its lock.
    pub(in crate::render) fn as_filled(base: usize, ring: &[usize; 3], object: usize, pointer: usize, rows: u32, f: impl FnOnce(usize)) {
        // (Nothing of the test's lies between the return address and what is called: as in the game, where the lock is close above.)
        let mut frame = [0u64; 0x300 / 8];
        let lock = frame.as_mut_ptr() as usize + 0x28;
        // SAFETY: memory of the test's.
        unsafe {
            put(base + 0x983_C140, ring.as_ptr() as usize);
            put(base + 0x983_C150, rows);
            put(lock - 0x28, base + 0xB5_C87A);
            put(lock, pointer);
            put(lock + 0x30, object);
            put(lock + 0x3c, 2u8);
        }
        f(lock);
        std::hint::black_box(&mut frame);
    }

    #[test]
    fn a_place_is_known_by_its_frame_and_its_buffers() {
        let base = image();
        let ring = [0x1000usize, 0x2000, 0x3000];
        // SAFETY: frames and an image of the test's, here and below.
        let ask = |lock, object| unsafe { written(base, lock, object) };
        as_filled(base, &ring, 0x2000, 1, 5, |lock| {
            assert_eq!((ask(lock, 0x2000), ask(lock, 0x4000)), (Some(320), None));
            unsafe { put(base + 0x983_C150, 0u32) };
            assert_eq!(ask(lock, 0x2000), Some(0));
            // Called from somewhere else.
            unsafe { put(lock - 0x28, base + 0xB5_C87B) };
            assert_eq!(ask(lock, 0x2000), None);
        });
        // The least of two numbers of 16 bits.
        let mut frame = [0u64; 0x600 / 8];
        let lock = frame.as_mut_ptr() as usize + 0x280;
        unsafe {
            put(base + 0x840_6410, ring.as_ptr() as usize);
            put(base + 0x840_643C, 0x7_0009u32);
            put(base + 0x840_6478, 7u16);
            put(lock - 0x48, base + 0x16F_0544);
        }
        assert_eq!(ask(lock, 0x1000), Some(7 * 68));
        // Instances: the number and the buffers are in the frame of the caller's caller.
        unsafe {
            put(lock - 0x48, 0usize);
            put(lock - 0x78, base + 0x7_58E8);
            put(lock + 0x1A8, ring.as_ptr() as usize);
            put(lock + 0x1B0, 0x1C00_0003u32);
        }
        assert_eq!(ask(lock, 0x3000), None);
        unsafe { put(lock + 0x88, base + 0x16E_FB5D) };
        assert_eq!((ask(lock, 0x3000), ask(lock, 0x3001)), (Some(192), None));
        std::hint::black_box(&mut frame);
        // Ranges, not in their order, under a lock of the image's.
        let table: [[u32; 5]; 3] = [[4, 0, 10, 30, 0], [0; 5], [9, 0, 0, 10, 0]];
        unsafe {
            put(base + 0x7BE_0328, ring.as_ptr() as usize);
            put(base + 0x7BE_02C0, 3u32);
        }
        assert_eq!(ask(base + 0x7BE_0330, 0x1000), None);
        unsafe { put(base + 0x7BE_02C8, table.as_ptr() as usize) };
        assert_eq!(ask(base + 0x7BE_0330, 0x1000), Some(480));
    }

    #[test]
    fn a_lock_close_above_our_own_frames_is_known() {
        // The place whose lock lies nearest to what it calls. All between the word that is read and us is the frame of `our_callers`' caller.
        let slot = 0usize;
        assert!(our_callers().contains(&(std::ptr::from_ref(&slot) as usize)));
        let elsewhere = Box::new(0usize);
        assert!(!our_callers().contains(&(std::ptr::from_ref(&*elsewhere) as usize)));
    }

    #[test]
    fn lists_are_as_long_as_their_keeper_says() {
        let base = image();
        let (mut first, mut second) = ([0u8; 0x48], [0u8; 0x48]);
        let keepers = [first.as_mut_ptr() as usize, 0, second.as_mut_ptr() as usize];
        let mut frame = [0u64; 0x300 / 8];
        let lock = frame.as_mut_ptr() as usize + 0x28;
        // SAFETY: frames, keepers and an image of the test's, here and below.
        let ask = |object| unsafe { written(base, lock, object) };
        unsafe {
            put(keepers[0] + 0x28, 0x1000usize);
            put(keepers[2] + 0x28, 0x2000usize);
            put(keepers[2] + 0x24, 700u32);
            put(lock - 0x28, base + 0xA0_5D85);
            put(base + 0xAB5_6038, 3u16);
        }
        assert_eq!(ask(0x2000), None);
        unsafe { put(base + 0xAB5_6030, keepers.as_ptr() as usize) };
        assert_eq!([0x1000, 0x2000, 0x3000].map(ask), [Some(0), Some(2800), None]);
        std::hint::black_box((&mut frame, &mut first, &mut second));
    }

    #[test]
    fn what_was_written_behind_the_part_is_found() {
        let mut c = Check::default();
        assert_eq!(c.look(1, &[1, 2, 3, 4], 0), None);
        assert_eq!(c.look(1, &[9, 9, 3, 4], 2), None);
        assert_eq!(c.look(1, &[9, 9, 5, 4], 2), Some(2));
        assert_eq!(c.look(1, &[9, 9, 5, 4], 4), None);
        c.forget(1);
        assert_eq!(c.look(1, &[0; 4], 0), None);
        assert_eq!([None, Some("0"), Some(" On "), Some("check")].map(mode_of), [Mode::Parts, Mode::Whole, Mode::Parts, Mode::Check]);
    }
}
