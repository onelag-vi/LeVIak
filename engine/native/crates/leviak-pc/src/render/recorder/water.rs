//! (From VODKA Continued #943, `0b6fcab`, adapted there from Nerr/larp-nerr `f73e22b` by way of aqu1nex, VODKA #533; GPL-3.0-or-later.)
//!
//! The water's reflections at full detail (Ultra global illumination, or `full_reflections`).
//!
//! `CS_TemporalResolve2_Water` puts the traced reflections together for the water to show. The title keeps two records of
//! how many groups that takes, one for reflections traced at half the size and one, 64 bytes before it, for the full size.
//! It names the first even when only the second has been filled. The program then runs for no group at all, and the water
//! has no reflections to show. Its shader is already corrected for the full size (leviak-shader, `emit/by_hash/code.rs`).
//! `LEVIAK_PC_WATER_FULL_RECORD=0`: by the record the title names, as before.
use std::sync::OnceLock;

use super::*;

/// `CS_TemporalResolve2_Water`.
const RESOLVE: u64 = 0x9a33_a94e_2820_9a2f;
/// The full size's record lies so many bytes before the half size's.
const RECORD_DISTANCE: u64 = 64;
/// D3D12 runs no more groups than these in one dimension.
const GROUPS: u64 = 65_535;
/// Table and entry (32 bytes each) of the traced reflections, which are read, and of the pictures that are written: the
/// program chooses one of the two by its constants, and they have one size.
const TRACED: (u8, u32) = (1, 104 / 8);
const WRITTEN: [(u8, u32); 2] = [(1, 128 / 8), (1, 144 / 8)];

type Extent = (u32, u32);
type Layout = (Option<Extent>, Option<Extent>, bool, bool);
/// Three numbers of groups.
const RECORD_BYTES: u64 = 12;

/// The size of the level a view shows, if it is of a flat texture. `shape` and `view` are D3D12's descriptions as words.
fn level(shape: &[u32; 14], view: Option<&[u32; 10]>, write: bool) -> Option<Extent> {
    const RESOURCE_2D: u32 = 3;
    const VIEW_2D: u32 = 4;
    if shape[0] != RESOURCE_2D || shape[5] != 0 || shape[4] == 0 || shape[6] == 0 {
        return None;
    }
    let mip = match view {
        None => 0,
        Some(v) if v[1] == VIEW_2D => v[if write { 2 } else { 4 }],
        Some(_) => return None,
    };
    // (No count at all stands for every level there can be.)
    let levels = shape[7] >> 16;
    if levels != 0 && mip >= levels {
        return None;
    }
    let of = |n: u32| n.checked_shr(mip).map(|n| n.max(1));
    Some((of(shape[4])?, of(shape[6])?))
}

fn extent(says: Says, write: bool) -> Option<Extent> {
    let texture = |name: Name| match name.what()? {
        What::Texture { desc, .. } => Some(desc),
        What::Buffer { .. } => None,
    };
    match says {
        Says::Shader { resource, desc } if !write => {
            level(&texture(resource)?, desc.as_ref(), write)
        }
        Says::Unordered { resource, desc } if write => {
            level(&texture(resource)?, desc.as_ref(), write)
        }
        Says::Placed {
            unordered,
            resource,
            desc,
        } if unordered == write => level(&resource, Some(desc[..10].try_into().ok()?), write),
        _ => None,
    }
}

/// Four groups of 8x8 for each tile of 16x16.
fn groups((width, height): Extent) -> u64 {
    u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16)) * 4
}

/// Where the record of the full size is, if the reflections were traced at the size they are written in. `None` as well if
/// it would lie before the buffer the engine named.
fn full_record(record: Record, traced: Extent, written: Extent) -> Option<u64> {
    let at = record.address.checked_sub(RECORD_DISTANCE)?;
    let inside = record.offset.is_none_or(|offset| u64::from(offset) >= RECORD_DISTANCE);
    (traced == written && inside && at != 0 && at.is_multiple_of(4)).then_some(at)
}

/// Whether nobody has told of this layout yet. No more are told of than there is room for.
fn first(seen: &[OnceLock<Layout>], layout: Layout) -> bool {
    for slot in seen {
        let mut new = false;
        let saved = slot.get_or_init(|| {
            new = true;
            layout
        });
        if *saved == layout {
            return new;
        }
    }
    false
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LEVIAK_PC_WATER_FULL_RECORD").map_or(true, |v| v.trim() != "0"))
}

impl Recorder {
    /// The record to dispatch by instead of `record`. `None`: that one is right, or the other cannot be used.
    ///
    /// # Safety
    /// See [`Self::begin`]; the program's arguments were bound just now.
    pub(super) unsafe fn water_record(&mut self, pipe: Pipe, record: Record) -> Option<u64> {
        if self.hashes()[0] != Some(RESOLVE) || !on() {
            return None;
        }
        // SAFETY: the caller's.
        let mut size = |(slot, entry): (u8, u32), write: bool| unsafe { self.says(pipe, slot, entry) }.and_then(|says| extent(says, write));
        let traced = size(TRACED, false);
        let written = size(WRITTEN[0], true).or_else(|| size(WRITTEN[1], true));
        let record = Record { address: self.r.space.title_address(record.address), ..record };
        let candidate = traced
            .zip(written)
            .and_then(|(traced, written)| full_record(record, traced, written))
            .filter(|&at| self.can_dispatch_by(at, record));
        let fits = written.is_some_and(|size| groups(size) <= GROUPS);
        let selected = candidate.filter(|_| fits);
        static SEEN: [OnceLock<Layout>; 16] = [const { OnceLock::new() }; 16];
        if first(&SEEN, (traced, written, candidate.is_some(), selected.is_some())) {
            tracing::info!(
                ?traced,
                ?written,
                candidate = candidate.is_some(),
                full_record = selected.is_some(),
                fits,
                offset = ?record.offset,
                "water reflections: temporal resolve"
            );
        }
        if traced.is_none() || written.is_none() {
            self.r.why("the water's reflections, whose sizes could not be read");
        }
        if candidate.is_some() && !fits {
            self.r.why("the water's reflections at a size that takes more groups than one dispatch has");
        }
        selected
    }

    /// Whether the record at `at` may stand in for `record`: it has memory, and is in the same buffer. Where the engine
    /// named only an address, that is the card's buffer: nothing says where the engine's own begins in it.
    fn can_dispatch_by(&self, at: u64, record: Record) -> bool {
        const WHO: &str = "arguments of the card's";
        self.reach(WHO, record.address, RECORD_BYTES);
        if record.offset.is_some() {
            self.reach(WHO, at, RECORD_BYTES);
            return self.r.space.backed(at, RECORD_BYTES);
        }
        self.r.space.in_one_buffer(at, record.address, RECORD_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(width: u32, height: u32) -> [u32; 14] {
        let mut shape = [0; 14];
        (shape[0], shape[4], shape[6], shape[7]) = (3, width, height, 1 | 4 << 16);
        shape
    }

    #[test]
    fn a_view_shows_the_size_of_its_own_level() {
        let shape = texture(1120, 624);
        assert_eq!(level(&shape, None, false), Some((1120, 624)));
        for write in [false, true] {
            let mut view = [0; 10];
            view[1] = 4;
            assert_eq!(level(&shape, Some(&view), write), Some((1120, 624)));
            view[if write { 2 } else { 4 }] = 1;
            assert_eq!(level(&shape, Some(&view), write), Some((560, 312)));
            for missing in [4, 32] {
                view[if write { 2 } else { 4 }] = missing;
                assert_eq!(level(&shape, Some(&view), write), None);
            }
            view[1] = 5;
            assert_eq!(level(&shape, Some(&view), write), None);
        }
        assert_eq!(level(&[0; 14], None, false), None);
    }

    #[test]
    fn a_placed_texture_is_read_only_as_what_it_is_bound_as() {
        let mut desc = [0; 16];
        desc[1] = 4;
        let says = |unordered| Says::Placed {
            unordered,
            resource: texture(960, 544),
            desc,
        };
        for write in [false, true] {
            assert_eq!(extent(says(write), write), Some((960, 544)));
            assert_eq!(extent(says(!write), write), None);
        }
        assert_eq!(
            extent(
                Says::Constant {
                    address: 1,
                    size: 1
                },
                false
            ),
            None
        );
    }

    #[test]
    fn only_the_full_size_takes_the_record_in_front() {
        let full = (1120, 624);
        let at = |address, offset| Record { address, offset };
        assert_eq!(full_record(at(4096 + 64, None), full, full), Some(4096));
        for traced in [(560, 312), (560, 624), (1120, 312)] {
            assert_eq!(full_record(at(4096 + 64, None), traced, full), None);
        }
        for address in [0, 63, 64, 4096 + 65] {
            assert_eq!(full_record(at(address, None), full, full), None);
        }
    }

    #[test]
    fn the_record_in_front_belongs_to_the_buffer_the_engine_named() {
        let full = (1120, 624);
        // A buffer that begins at 4096, right behind another one in the same memory.
        for (offset, record) in [(0, None), (32, None), (60, None), (64, Some(4096)), (128, Some(4160))] {
            let named = Record {
                address: 4096 + u64::from(offset),
                offset: Some(offset),
            };
            assert_eq!(full_record(named, full, full), record, "{offset}");
        }
    }

    #[test]
    fn one_dispatch_has_room_for_every_size_up_to_1440p() {
        for size in [(960, 544), (1120, 624), (1920, 1080), (2560, 1440)] {
            assert!(groups(size) <= GROUPS, "{size:?}");
        }
        assert!(groups((127 * 16, 129 * 16)) <= GROUPS);
        assert!(groups((2048, 2048)) > GROUPS);
        assert!(groups((3840, 2160)) > GROUPS);
    }

    #[test]
    fn each_layout_is_told_of_once() {
        let seen = [const { OnceLock::new() }; 2];
        let (half, full) = (Some((560, 312)), Some((1120, 624)));
        assert!(first(&seen, (half, full, false, false)));
        assert!(!first(&seen, (half, full, false, false)));
        assert!(first(&seen, (full, full, true, true)));
        assert!(!first(&seen, (None, full, false, false)));
    }
}
