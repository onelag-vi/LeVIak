//! Where the player is, for the F10 menu's map (`panels/map`) and, while the title runs, for the launcher's Map page; and the two things
//! either asks for: to be put somewhere, and a mark on the title's own map.
//!
//! The launcher and the engine open one named block of memory of [`SIZE`] bytes (`LEVIAK_MAP_LINK` has its name; without it the launcher is told nothing).
//! Nothing goes to disk or over the network. The launcher's half of this is `apps/pengvin/src/engine/map_link.rs`, and the layout
//! below is the same there:
//!
//! | at   | type    | what |
//! |------|---------|------|
//! | 0x00 | u32     | [`MAGIC`] |
//! | 0x04 | u32     | [`VERSION`] |
//! | 0x08 | u32     | odd while the engine writes what follows, up to 0x40 |
//! | 0x0C | u32     | the engine's process |
//! | 0x10 | 3 x f32 | the player's place: metres, x to the east, y to the north, z up |
//! | 0x1C | f32     | where the player, or the vehicle, points: degrees from north, clockwise |
//! | 0x20 | u32     | the title's clock in minutes, [`NONE`] where it is not known |
//! | 0x24 | u32     | the weather, by the title's own number |
//! | 0x28 | u32     | bits: [`IN_VEHICLE`], [`PAUSED`], [`MARKED`] |
//! | 0x2C | 2 x f32 | the mark on the title's map |
//! | 0x34 | u32     | counts up each time the place is told |
//! | 0x40 | u32     | the number of the last thing asked for that was answered |
//! | 0x44 | u32     | the answer: [`DONE`], [`REFUSED`] or [`CANNOT`] |
//! | 0x80 | u32     | the launcher's: the number of what it asks for, written last |
//! | 0x84 | u32     | [`GO`] or [`MARK`] |
//! | 0x88 | 2 x f32 | where |
//!
//! The player's place is asked of the title's script functions after its script update, where that is safe, ten times a second.

use std::sync::atomic::{AtomicU32, Ordering, fence};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::scripthook::{self, Native};
use crate::trainer;

const SIZE: usize = 0x100;
/// `LVMP`, little-endian.
const MAGIC: u32 = 0x504D_564C;
const VERSION: u32 = 1;
const NONE: u32 = u32::MAX;

const SEQ_AT: usize = 0x08;
const ANSWERED_AT: usize = 0x40;
const ANSWER_AT: usize = 0x44;
const ASKED_AT: usize = 0x80;
const KIND_AT: usize = 0x84;
const WHERE_AT: usize = 0x88;

const IN_VEHICLE: u32 = 1;
const PAUSED: u32 = 2;
const MARKED: u32 = 4;

const GO: u32 = 1;
const MARK: u32 = 2;

const DONE: u32 = 1;
const REFUSED: u32 = 2;
const CANNOT: u32 = 3;

const EVERY: Duration = Duration::from_millis(100);
/// The title's map lies within this, in metres from its middle.
const WORLD: f32 = 16_384.0;

const PLAYER_PED_ID: Native = Native { rva: 0x450_4480, hash: 0x6471_F11F_F69D_8A77 };
const GET_ENTITY_COORDS: Native = Native { rva: 0x3C0_9D00, hash: 0x6C66_0BB2_5792_A0F9 };
const GET_OFFSET_IN_WORLD_COORDS: Native = Native { rva: 0x3C0_BD10, hash: 0x4F1E_D7B7_E766_0CD7 };
const GET_VEHICLE_PED_IS_USING: Native = Native { rva: 0x4BF_5050, hash: 0xE5D1_5782_9F6B_52FE };
const GET_CLOCK_HOURS: Native = Native { rva: 0x3CD_0E10, hash: 0x3D4E_6E66_37D3_0DF7 };
const GET_CLOCK_MINUTES: Native = Native { rva: 0x3CD_0E60, hash: 0x47DC_2440_B1E9_DDCE };
const WEATHER_NOW: Native = Native { rva: 0x3E8_6810, hash: 0x09D5_557C_AEFD_E2C9 };
const IS_WAYPOINT_ACTIVE: Native = Native { rva: 0x44C_0DE0, hash: 0x3954_A11B_DFD4_E440 };
const GET_WAYPOINT_COORDS: Native = Native { rva: 0x44B_E440, hash: 0x3C08_78C4_D64C_F2F8 };
/// `SET_NEW_WAYPOINT(x, y, z, int)`. Its name and number are the GTA VI NativeDB's (CC BY 4.0), which ViceHook lists.
const SET_NEW_WAYPOINT: Native = Native { rva: 0x44C_3730, hash: 0x43D5_F41A_ED04_7FF0 };

const TOLD: [Native; 9] = [
    PLAYER_PED_ID,
    GET_ENTITY_COORDS,
    GET_OFFSET_IN_WORLD_COORDS,
    GET_VEHICLE_PED_IS_USING,
    GET_CLOCK_HOURS,
    GET_CLOCK_MINUTES,
    WEATHER_NOW,
    IS_WAYPOINT_ACTIVE,
    GET_WAYPOINT_COORDS,
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    at: [f32; 3],
    heading: f32,
    /// Minutes since the title's midnight.
    clock: u32,
    weather: u32,
    bits: u32,
    mark: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    number: u32,
    kind: u32,
    at: [f32; 2],
}

/// The shared bytes. The other program writes them too, so they are only ever reached as atomics, never as a Rust reference to the whole.
struct Block(*mut u8);

// SAFETY: the view stays for as long as the process runs, and is reached by atomics alone.
unsafe impl Send for Block {}
// SAFETY: as above.
unsafe impl Sync for Block {}

impl Block {
    fn word(&self, at: usize) -> &AtomicU32 {
        debug_assert!(at % 4 == 0 && at + 4 <= SIZE);
        // SAFETY: inside the view, aligned, and any bits are a u32.
        unsafe { AtomicU32::from_ptr(self.0.add(at).cast()) }
    }

    fn put(&self, at: usize, value: u32) {
        self.word(at).store(value, Ordering::Relaxed);
    }

    /// A launcher that looks meanwhile sees an odd number, or another one than before, and looks again.
    fn tell(&self, told: &Told) {
        let seq = self.word(SEQ_AT).load(Ordering::Relaxed) | 1;
        self.put(SEQ_AT, seq);
        fence(Ordering::Release);
        for (i, v) in told.at.iter().enumerate() {
            self.put(0x10 + 4 * i, v.to_bits());
        }
        self.put(0x1C, told.heading.to_bits());
        self.put(0x20, told.clock);
        self.put(0x24, told.weather);
        self.put(0x28, told.bits);
        self.put(0x2C, told.mark[0].to_bits());
        self.put(0x30, told.mark[1].to_bits());
        self.put(0x34, self.word(0x34).load(Ordering::Relaxed).wrapping_add(1));
        self.word(SEQ_AT).store(seq.wrapping_add(1), Ordering::Release);
    }

    /// What is asked for and not answered yet.
    fn asked(&self) -> Option<Asked> {
        let number = self.word(ASKED_AT).load(Ordering::Acquire);
        (number != self.word(ANSWERED_AT).load(Ordering::Relaxed)).then(|| Asked {
            number,
            kind: self.word(KIND_AT).load(Ordering::Relaxed),
            at: [0, 4].map(|i| f32::from_bits(self.word(WHERE_AT + i).load(Ordering::Relaxed))),
        })
    }

    fn answer(&self, number: u32, answer: u32) {
        self.put(ANSWER_AT, answer);
        self.word(ANSWERED_AT).store(number, Ordering::Release);
    }
}

static BLOCK: OnceLock<Block> = OnceLock::new();
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
static MARKS: OnceLock<bool> = OnceLock::new();

/// Where the player was last, as the F10 menu's map shows it.
static HERE: Mutex<Option<Here>> = Mutex::new(None);
/// What that map asks for, until the title's next update.
static WISH: Mutex<Option<Wish>> = Mutex::new(None);
/// The way the player went in this run, a new stretch wherever they were put somewhere else.
static WAY: Mutex<Vec<Vec<[f32; 2]>>> = Mutex::new(Vec::new());

/// The player's place, for a map of ours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Here {
    pub(crate) at: [f32; 2],
    /// Degrees from north, clockwise.
    pub(crate) heading: f32,
    /// Minutes since the title's midnight.
    pub(crate) clock: Option<u32>,
    pub(crate) in_vehicle: bool,
    /// The mark on the title's own map.
    pub(crate) mark: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wish {
    /// To be put there, with the vehicle the player is in.
    Go([f32; 2]),
    /// The title's own mark there.
    Mark([f32; 2]),
}

/// Where the player was when the title last said so; none before it has.
pub(crate) fn here() -> Option<Here> {
    *HERE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn wish(wish: Wish) {
    *WISH.lock().unwrap_or_else(PoisonError::into_inner) = Some(wish);
}

/// The way the player went since the title began.
pub(crate) fn way() -> Vec<Vec<[f32; 2]>> {
    WAY.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Puts `at` on the way, where it is far enough from the last point.
fn went(way: &mut Vec<Vec<[f32; 2]>>, at: [f32; 2]) {
    /// Points are so many metres apart; one that is farther than the second from the last was not driven to. Ten times a second the fastest
    /// plane does a few metres a look.
    const APART: f32 = 12.0;
    const JUMP: f32 = 150.0;
    const MOST: usize = 40_000;
    let Some(last) = way.last().and_then(|stretch| stretch.last()) else { return way.push(vec![at]) };
    let far = (at[0] - last[0]).hypot(at[1] - last[1]);
    if far > JUMP {
        way.push(vec![at]);
    } else if far >= APART && way.iter().map(Vec::len).sum::<usize>() < MOST && let Some(stretch) = way.last_mut() {
        stretch.push(at);
    }
}

/// After [`scripthook::install`].
pub(crate) fn install() {
    if !scripthook::check(&TOLD) {
        return tracing::warn!("map: where the player is is not known (the script functions are not where they should be)");
    }
    let _ = MARKS.set(scripthook::check(&[SET_NEW_WAYPOINT]));
    scripthook::each_update(turn);
    let Some(name) = std::env::var_os("LEVIAK_MAP_LINK").filter(|name| !name.is_empty()) else { return };
    let view = match open(&name) {
        Ok(view) => view,
        Err(error) => return tracing::warn!("map: the launcher is not told where the player is (error {error})"),
    };
    let block = Block(view);
    // What another run left is answered, not done.
    block.answer(block.word(ASKED_AT).load(Ordering::Acquire), CANNOT);
    block.put(0x0C, std::process::id());
    block.put(0x04, VERSION);
    block.word(0x00).store(MAGIC, Ordering::Release);
    if BLOCK.set(block).is_ok() {
        tracing::info!("map: the launcher's map is told where the player is");
    }
}

/// The block named `name`, made or, where the launcher was first, opened. It stays until the process ends, and so does its handle: the
/// name goes with the last one, and a launcher that looks later would be given another block.
fn open(name: &std::ffi::OsStr) -> Result<*mut u8, u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE};
    let wide: Vec<u16> = name.encode_wide().chain(Some(0)).collect();
    // SAFETY: a name that ends in NUL; a section on the page file.
    unsafe {
        let handle = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, SIZE as u32, wide.as_ptr());
        if handle.is_null() {
            return Err(GetLastError());
        }
        let view = MapViewOfFile(handle, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, SIZE).Value.cast::<u8>();
        if view.is_null() {
            let error = GetLastError();
            CloseHandle(handle);
            return Err(error);
        }
        Ok(view)
    }
}

fn call(native: Native, args: &[u64]) -> [u64; 4] {
    // SAFETY: only from `turn`, on the title's script thread after its update, and each was checked in `install`.
    unsafe { scripthook::call(native, args) }
}

fn vector(cells: [u64; 4]) -> [f32; 3] {
    [cells[0] as u32, (cells[0] >> 32) as u32, cells[1] as u32].map(f32::from_bits)
}

/// Degrees from north, clockwise, of the way from `here` to `ahead`.
fn heading(here: [f32; 3], ahead: [f32; 3]) -> f32 {
    (ahead[0] - here[0]).atan2(ahead[1] - here[1]).to_degrees().rem_euclid(360.0)
}

fn within(at: [f32; 2]) -> bool {
    at.iter().all(|v| v.is_finite() && v.abs() <= WORLD)
}

fn look() -> Option<Told> {
    let [a, b, ..] = call(PLAYER_PED_ID, &[]);
    if [a, b] == [0, 0] {
        return None;
    }
    let [c, d, ..] = call(GET_VEHICLE_PED_IS_USING, &[a, b, 0]);
    let in_vehicle = [c, d] != [0, 0];
    let [e, f] = if in_vehicle { [c, d] } else { [a, b] };
    let at = vector(call(GET_ENTITY_COORDS, &[e, f, 0]));
    if !within([at[0], at[1]]) || !at[2].is_finite() {
        return None;
    }
    // Five metres ahead of it.
    let ahead = vector(call(GET_OFFSET_IN_WORLD_COORDS, &[e, f, u64::from(5.0f32.to_bits()) << 32, 0]));
    let [hours, minutes] = [GET_CLOCK_HOURS, GET_CLOCK_MINUTES].map(|native| call(native, &[])[0] as u32);
    let marked = call(IS_WAYPOINT_ACTIVE, &[])[0] & 0xFF != 0;
    let mark = if marked { vector(call(GET_WAYPOINT_COORDS, &[])) } else { [0.0; 3] };
    let marked = marked && within([mark[0], mark[1]]);
    let bits = [(in_vehicle, IN_VEHICLE), (leviak_input::paused(), PAUSED), (marked, MARKED)];
    Some(Told {
        at,
        heading: heading(at, ahead),
        clock: if hours < 24 && minutes < 60 { hours * 60 + minutes } else { NONE },
        weather: call(WEATHER_NOW, &[])[0] as u32,
        bits: bits.iter().filter(|(on, _)| *on).fold(0, |all, (_, bit)| all | bit),
        mark: [mark[0], mark[1]],
    })
}

fn done(asked: Asked) -> u32 {
    if !within(asked.at) {
        return CANNOT;
    }
    match asked.kind {
        // (The trainer does it at its next turn, and waits while the title's map or the pause menu is open.)
        GO if trainer::locked() => REFUSED,
        GO => {
            trainer::go_to(asked.at);
            DONE
        }
        MARK if MARKS.get() == Some(&true) => {
            let [x, y] = asked.at.map(|v| u64::from(v.to_bits()));
            call(SET_NEW_WAYPOINT, &[x, y, 0, 0]);
            DONE
        }
        _ => CANNOT,
    }
}

/// After a script update. The title runs several a frame, on whichever of its threads; one that finds another here goes on.
fn turn() {
    let Ok(mut next) = NEXT.try_lock() else { return };
    let now = Instant::now();
    if next.is_some_and(|at| now < at) {
        return;
    }
    *next = Some(now + EVERY);
    let Some(told) = look() else { return };
    let at = [told.at[0], told.at[1]];
    *HERE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Here {
        at,
        heading: told.heading,
        clock: (told.clock != NONE).then_some(told.clock),
        in_vehicle: told.bits & IN_VEHICLE != 0,
        mark: (told.bits & MARKED != 0).then_some(told.mark),
    });
    went(&mut WAY.lock().unwrap_or_else(PoisonError::into_inner), at);
    let wish = WISH.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(wish) = wish {
        let (kind, at) = match wish {
            Wish::Go(at) => (GO, at),
            Wish::Mark(at) => (MARK, at),
        };
        let answer = done(Asked { number: 0, kind, at });
        tracing::info!(kind, to = format_args!("{:.0} {:.0}", at[0], at[1]), answer, "map: the menu asked");
    }
    let Some(block) = BLOCK.get() else { return };
    block.tell(&told);
    if let Some(asked) = block.asked() {
        let answer = done(asked);
        tracing::info!(kind = asked.kind, to = format_args!("{:.0} {:.0}", asked.at[0], asked.at[1]), answer, "map: the launcher asked");
        block.answer(asked.number, answer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(bytes: &mut [u64; SIZE / 8]) -> Block {
        Block(bytes.as_mut_ptr().cast())
    }

    #[test]
    fn what_is_told_stands_where_the_launcher_reads_it() {
        let mut bytes = [0u64; SIZE / 8];
        let block = block(&mut bytes);
        let told = Told { at: [-1204.5, 388.25, 12.0], heading: 90.0, clock: 21 * 60 + 47, weather: 0x614a_1f91, bits: IN_VEHICLE | MARKED, mark: [10.0, -20.0] };
        block.tell(&told);
        let float = |at: usize| f32::from_bits(block.word(at).load(Ordering::Relaxed));
        assert_eq!([float(0x10), float(0x14), float(0x18), float(0x1C)], [-1204.5, 388.25, 12.0, 90.0]);
        assert_eq!([0x20, 0x24, 0x28].map(|at| block.word(at).load(Ordering::Relaxed)), [1307, 0x614a_1f91, 5]);
        assert_eq!([float(0x2C), float(0x30)], [10.0, -20.0]);
        assert_eq!(block.word(SEQ_AT).load(Ordering::Relaxed), 2, "even once it is written");
        block.tell(&told);
        assert_eq!([SEQ_AT, 0x34].map(|at| block.word(at).load(Ordering::Relaxed)), [4, 2]);
    }

    #[test]
    fn a_thing_asked_for_is_done_once() {
        let mut bytes = [0u64; SIZE / 8];
        let block = block(&mut bytes);
        assert_eq!(block.asked(), None);
        block.put(KIND_AT, MARK);
        block.put(WHERE_AT, 100.0f32.to_bits());
        block.put(WHERE_AT + 4, (-50.0f32).to_bits());
        block.put(ASKED_AT, 7);
        assert_eq!(block.asked(), Some(Asked { number: 7, kind: MARK, at: [100.0, -50.0] }));
        block.answer(7, DONE);
        assert_eq!(block.asked(), None);
    }

    #[test]
    fn the_way_has_no_line_where_the_player_was_put_elsewhere() {
        let mut way = Vec::new();
        for at in [[0.0, 0.0], [5.0, 0.0], [13.0, 0.0], [20.0, 0.0], [900.0, 0.0], [913.0, 0.0]] {
            went(&mut way, at);
        }
        assert_eq!(way, [vec![[0.0, 0.0], [13.0, 0.0]], vec![[900.0, 0.0], [913.0, 0.0]]]);
    }

    #[test]
    fn a_heading_goes_clockwise_from_north() {
        let of = |x: f32, y: f32| heading([1.0, 2.0, 0.0], [1.0 + x, 2.0 + y, 0.0]).round();
        assert_eq!([of(0.0, 5.0), of(5.0, 0.0), of(0.0, -5.0), of(-5.0, 0.0)], [0.0, 90.0, 180.0, 270.0]);
    }

    #[test]
    fn nowhere_is_not_gone_to() {
        for at in [[f32::NAN, 0.0], [0.0, f32::INFINITY], [20_000.0, 0.0]] {
            assert_eq!(done(Asked { number: 1, kind: GO, at }), CANNOT);
        }
        assert_eq!(done(Asked { number: 1, kind: 9, at: [0.0, 0.0] }), CANNOT);
    }

    #[test]
    fn the_block_is_the_same_memory_under_one_name() {
        let name = std::ffi::OsString::from(format!("Local\\leviak-map-test-{}", std::process::id()));
        let [one, other] = [open(&name).unwrap(), open(&name).unwrap()].map(Block);
        one.put(WHERE_AT, 42);
        assert_eq!(other.word(WHERE_AT).load(Ordering::Relaxed), 42);
    }
}
