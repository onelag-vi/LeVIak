//! A bone is asked for only where the skeleton has it.
//!
//! A skeleton is made of up to 48 pieces, each with some of the bones, and is put together anew when its object breaks, often of fewer pieces. The
//! pieces left out are given back, but their addresses stay in the skeleton. The engine's question for the bone of a number (+0x4da1090) walks from
//! piece to piece without a look at how many there are: a number from before leads into a piece that is gone, and the game ends (0xc0000005, reading at
//! +0x4da10d5). Most callers compare the number first. The ones here do not:
//!
//! - as an object breaks in two, what was fixed to it goes over to the other half by the name of its bone. Without the bone it gets the name the engine
//!   itself has there for what is fixed to none, and a half without a skeleton knows no name;
//! - what moves one part of an object (a door, a wheel) is not made for a bone that is gone. The engine has that answer itself, for a part the object's
//!   kind does not have, and its caller goes on without it;
//! - many others with a number kept from before, or one of the object's kind. Who has a word for "none" gets that, everybody else the first bone.
//!
//! Not here: the poses of people and cars, whose skeletons do not shrink and which ask thousands of times a frame.
//!
//! `LEVIAK_GONE_BONES=0`: the engine's own. Nothing is placed unless all the code it is for is there.
//!
//! From MANDY (`apps/leonida/src/broken_halves.rs`, commits 576fd47bdf and 79f279f940; GPL-3.0-or-later).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};

/// `(skeleton, number, out) -> the bone's record`; `out` gets a number.
type Bone = unsafe extern "system" fn(*const u8, i32, *mut u32) -> *const u8;
/// `(skeleton, out, name) -> found`: `out` gets whether, then the bone's number.
type Named = unsafe extern "system" fn(*const u8, *mut u8, u32) -> u8;
/// `(part, object, number, kind) -> made`.
type Part = unsafe extern "system" fn(*mut u8, *const u8, u32, *const u8) -> u8;
/// `(the object's, its own) -> skeleton`.
type Skeleton = unsafe extern "system" fn(usize, usize) -> *const u8;

const BONE: usize = 0x04DA_1090;
const NAMED: usize = 0x0006_E840;
const PART: usize = 0x0269_1D80;
const SKELETON: usize = 0x04E2_5940;
/// Each of them whole: its length and the FNV-1a of its bytes.
const KNOWN: [(usize, usize, u64); 4] =
    [(BONE, 81, 0xee8f_c7b7_89ac_dbc1), (NAMED, 52, 0xb33b_ace0_9aa2_bb8f), (PART, 189, 0x41d5_0c05_82bf_0f84), (SKELETON, 70, 0xc652_f846_fd31_598a)];

/// The calls as an object breaks in two, and the one that makes what moves a part.
const FIRST_HALF: usize = 0x0131_A8FA;
const OTHER_HALF: usize = 0x0131_A940;
const MAKES_PART: usize = 0x0269_1D0D;
/// Other calls of [`BONE`] with a number nobody compared, whose callers have no word for "none".
const UNSURE: [usize; 63] = [
    0x0006_E9B0, 0x0006_EB00, 0x0010_A8B3, 0x0017_1691, 0x0019_3BB7, 0x0019_FF44, 0x001A_0030, 0x001A_03BA, 0x001A_04A5, 0x0037_2679, 0x009D_6E10,
    0x00A8_AF92, 0x00C3_2CC9, 0x00C3_3833, 0x00C3_3954, 0x00E4_3205, 0x00FB_0351, 0x0143_A528, 0x0152_737A, 0x0167_9098, 0x016D_0AD1, 0x017A_6B5E,
    0x017A_6B6F, 0x019D_03E0, 0x01C3_1866, 0x01C3_1942, 0x01C3_1DBF, 0x01C3_2300, 0x01C3_2637, 0x01C3_281D, 0x0245_4140, 0x0245_43D8, 0x0250_6DF5,
    0x0250_6F26, 0x0250_7208, 0x02C8_704D, 0x0300_B09C, 0x030D_E410, 0x031B_6D5A, 0x033F_9E34, 0x0350_D3A9, 0x03A0_69FD, 0x03A0_6DB6, 0x03D0_2694,
    0x03D0_2BBA, 0x040A_8FD2, 0x040A_92DF, 0x042E_2626, 0x0436_FD24, 0x04E3_5039, 0x04E3_519C, 0x04F5_2893, 0x0506_6282, 0x0512_6362, 0x0518_EB7D,
    0x0518_F931, 0x0528_AB64, 0x0532_C6DC, 0x0532_F385, 0x0532_F66A, 0x0542_B9F3, 0x05BE_7405, 0x05D8_9B1D,
];
/// Those whose callers have one: a bone without a name, or with nothing below it.
const UNSURE_OR_NONE: [usize; 5] = [0x040A_EDF2, 0x043C_02BF, 0x043C_034D, 0x0522_919C, 0x0528_A96E];

/// Where the program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Answers given here.
static GONE: AtomicU64 = AtomicU64::new(0);

/// In a skeleton: how many pieces it has, their addresses, how many bones. In a piece: how many bones, their records.
const PIECES_AT: usize = 0x14;
const PIECE_AT: usize = 0x18;
const BONES_AT: usize = 0x1D4;
const PIECE_BONES_AT: usize = 0x6C;
const PIECE_RECORDS_AT: usize = 0x28;
/// In an object: the two its skeleton is looked for with.
const OBJECTS_AT: usize = 0x170;
const OWN_AT: usize = 0x1A0;
const MOST_PIECES: u32 = 48;

/// A bone's record is 80 bytes, its name 1Ch in it. This one's name is 0, the engine's for no bone.
#[repr(C, align(16))]
struct Record([u8; 80]);
static NO_BONE: Record = Record([0; 80]);

/// Whether the skeleton has a bone of this number.
///
/// # Safety
/// `skeleton` is nothing or one of the engine's, and its pieces up to its count are there.
unsafe fn has(skeleton: *const u8, number: i32) -> bool {
    if skeleton.is_null() {
        return false;
    }
    // SAFETY: by contract.
    unsafe {
        let (pieces, bones) = (skeleton.add(PIECES_AT).cast::<u32>().read(), skeleton.add(BONES_AT).cast::<i32>().read());
        if !(1..=MOST_PIECES).contains(&pieces) || !(0..bones).contains(&number) {
            return false;
        }
        let mut left = number as u32;
        for i in 0..pieces as usize {
            let piece = skeleton.add(PIECE_AT + 8 * i).cast::<*const u8>().read();
            if piece.is_null() {
                return false;
            }
            let bones = u32::from(piece.add(PIECE_BONES_AT).cast::<u16>().read());
            if left < bones {
                return !piece.add(PIECE_RECORDS_AT).cast::<*const u8>().read().is_null();
            }
            left -= bones;
        }
    }
    false
}

fn gone() {
    let n = GONE.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("the engine: a bone was asked for that its skeleton does not have, which the game ends of at times; {n} so far (LEVIAK_GONE_BONES)");
    }
}

/// The engine's function at `rva`.
fn engines(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

/// In place of [`BONE`] where the caller has a word for "none".
///
/// # Safety
/// Called by the engine alone, with the arguments of the function it stands for.
unsafe extern "system" fn bone(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: by contract; the base is set before a call leads here.
    unsafe {
        if has(skeleton, number) {
            return std::mem::transmute::<usize, Bone>(engines(BONE))(skeleton, number, out);
        }
        gone();
        out.write(0);
    }
    NO_BONE.0.as_ptr()
}

/// In place of [`BONE`] where nobody can be told "none": then it is the first one.
///
/// # Safety
/// As [`bone`].
unsafe extern "system" fn bone_or_first(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: by contract; the first is asked for where there is one.
    unsafe {
        if has(skeleton, number) || !has(skeleton, 0) {
            return bone(skeleton, number, out);
        }
        gone();
        std::mem::transmute::<usize, Bone>(engines(BONE))(skeleton, 0, out)
    }
}

/// In place of [`NAMED`].
///
/// # Safety
/// As [`bone`].
unsafe extern "system" fn named(skeleton: *const u8, out: *mut u8, name: u32) -> u8 {
    // SAFETY: by contract; "not found" as the engine's function says it.
    unsafe {
        if !skeleton.is_null() {
            return std::mem::transmute::<usize, Named>(engines(NAMED))(skeleton, out, name);
        }
        gone();
        out.write(0);
        out.add(4).write(0);
    }
    0
}

/// In place of [`PART`]: not made if the skeleton has no such bone.
///
/// # Safety
/// As [`bone`].
unsafe extern "system" fn part(made: *mut u8, object: *const u8, number: u32, kind: *const u8) -> u8 {
    // SAFETY: by contract; `object` is one of the engine's, which reads these two of it itself.
    unsafe {
        let of = std::mem::transmute::<usize, Skeleton>(engines(SKELETON));
        let skeleton = of(object.add(OBJECTS_AT).cast::<usize>().read(), object.add(OWN_AT).cast::<usize>().read());
        if i32::try_from(number).is_ok_and(|number| has(skeleton, number)) {
            return std::mem::transmute::<usize, Part>(engines(PART))(made, object, number, kind);
        }
    }
    gone();
    0
}

/// Every call that is changed, what it calls, and what it calls from then on.
fn calls() -> impl Iterator<Item = (usize, usize, usize)> {
    [(FIRST_HALF, BONE, bone as *const () as usize), (OTHER_HALF, NAMED, named as *const () as usize), (MAKES_PART, PART, part as *const () as usize)]
        .into_iter()
        .chain(UNSURE.map(|at| (at, BONE, bone_or_first as *const () as usize)))
        .chain(UNSURE_OR_NONE.map(|at| (at, BONE, bone as *const () as usize)))
}

/// The call at `site` of the function at `target`.
fn call(site: usize, target: usize) -> [u8; 5] {
    let mut code = [0xE8; 5];
    code[1..].copy_from_slice(&(target.wrapping_sub(site + 5) as u32).to_le_bytes());
    code
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The first place where `read` has other code than this is for.
fn other<'a>(read: impl Fn(usize, usize) -> &'a [u8]) -> Option<usize> {
    let function = KNOWN.iter().find(|&&(at, long, is)| fnv1a(read(at, long)) != is).map(|&(at, ..)| at);
    function.or_else(|| calls().find(|&(at, target, _)| read(at, 5) != call(at, target)).map(|(at, ..)| at))
}

/// Places all of them, or none where the code is another (a mod's, perhaps).
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if std::env::var("LEVIAK_GONE_BONES").is_ok_and(|said| said.trim() == "0") {
        tracing::info!("the engine: a bone that is gone is asked for as ever (LEVIAK_GONE_BONES=0)");
        return Ok(());
    }
    // SAFETY: the program's own code, all of it mapped, which nobody changes meanwhile.
    if let Some(at) = other(|at, long| unsafe { std::slice::from_raw_parts((base + at) as *const u8, long) }) {
        tracing::warn!("the engine: bones that are gone: something, a mod perhaps, has changed the place at +{at:#x} before us; that stays, ours is left out");
        return Ok(());
    }
    BASE.store(base, Release);
    for (at, target, ours) in calls() {
        // SAFETY: by contract; a direct call of the function `ours` has the signature of.
        unsafe { leviak_loader::call_site(base + at, &call(at, target), ours) }.map_err(|e| format!("the engine: bones that are gone at +{at:#x}: {e}"))?;
    }
    tracing::info!("the engine: a bone is asked for only where its skeleton has it ({} places; LEVIAK_GONE_BONES=0: not)", calls().count());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room on a boundary for a skeleton, a piece or an object.
    #[repr(C, align(16))]
    struct Room([u8; 0x200]);

    impl Room {
        fn new() -> Self {
            Self([0; 0x200])
        }

        fn set(&mut self, at: usize, bytes: &[u8]) {
            self.0[at..at + bytes.len()].copy_from_slice(bytes);
        }

        fn at(&self) -> *const u8 {
            self.0.as_ptr()
        }
    }

    /// A piece of `bones` bones with its records.
    fn piece(bones: u16) -> (Box<Room>, Vec<u8>) {
        let (mut piece, records) = (Box::new(Room::new()), vec![0; 80 * usize::from(bones)]);
        piece.set(PIECE_BONES_AT, &bones.to_le_bytes());
        piece.set(PIECE_RECORDS_AT, &(records.as_ptr() as usize).to_le_bytes());
        (piece, records)
    }

    /// Of these pieces, with the address of one that is gone behind the last.
    fn skeleton(pieces: &[&Room], bones: i32) -> Room {
        let mut whole = Room::new();
        whole.set(PIECES_AT, &(pieces.len() as u32).to_le_bytes());
        for (i, piece) in pieces.iter().enumerate() {
            whole.set(PIECE_AT + 8 * i, &(piece.at() as usize).to_le_bytes());
        }
        whole.set(PIECE_AT + 8 * pieces.len(), &0x10usize.to_le_bytes());
        whole.set(BONES_AT, &bones.to_le_bytes());
        whole
    }

    #[test]
    fn a_skeleton_has_the_bones_of_its_pieces_and_no_others() {
        let ((a, _a), (b, _b)) = (piece(3), piece(2));
        let whole = skeleton(&[&a, &b], 5);
        // SAFETY: the skeleton above.
        let there = |s: &Room, n: i32| unsafe { has(s.at(), n) };
        assert_eq!([-1, 0, 2, 3, 4, 5, i32::MAX].map(|n| there(&whole, n)), [false, true, true, true, true, false, false]);
        // It says more than its pieces have: the walk ends with the last one all the same.
        assert!(!there(&skeleton(&[&a], 5), 3));
        assert!(!there(&skeleton(&[], 5), 0));
        // SAFETY: nothing is asked for in nothing.
        assert!(!unsafe { has(std::ptr::null(), 0) });
    }

    #[test]
    fn who_asks_for_a_bone_that_is_gone_hears_of_none() {
        let mut out = 7;
        // SAFETY: without a skeleton nothing of the engine's is called.
        let record = unsafe { bone(std::ptr::null(), 4, &mut out) };
        assert_eq!((record, out), (NO_BONE.0.as_ptr(), 0));
        // SAFETY: as above.
        assert_eq!(unsafe { bone_or_first(std::ptr::null(), 4, &mut out) }, NO_BONE.0.as_ptr());
        let mut found = [0xFF_u8; 8];
        // SAFETY: as above.
        assert_eq!(unsafe { named(std::ptr::null(), found.as_mut_ptr(), 1) }, 0);
        assert_eq!((found[0], found[4]), (0, 0));
    }

    #[test]
    fn a_call_is_told_from_another() {
        assert_eq!(call(0x1000, 0x2000), [0xE8, 0xFB, 0x0F, 0, 0]);
        assert_eq!(call(0x2000, 0x1000), [0xE8, 0xFB, 0xEF, 0xFF, 0xFF]);
        let mut all: Vec<_> = calls().map(|(at, ..)| at).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 71, "every place once");
    }
}
