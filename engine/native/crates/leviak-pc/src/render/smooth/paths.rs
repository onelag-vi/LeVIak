//! Path tracing of the light surfaces get from others (experimental; off until the player asks, F1 or `LEVIAK_PATH_TRACING`).
//!
//! The engine traces rays from a probe for each 16 by 16 points of the picture and spreads what they bring between them. Here each point, or one of
//! four, sends a path into the engine's own structures ([`super::super::rays`]) in every frame, up to [`segments`] pieces long; what they bring is gathered
//! over frames and neighbours and takes the place of the engine's light, right behind the program that has it ready (`shaders/paths.hlsl` says how).
//!
//! It hangs on three programs of the engine's: the one whose probes trace says which structure is this frame's ([`Recorder::scene_of_paths`]); the one that
//! has the light ready ([`Recorder::trace_paths`]); and the one that keeps what the lit surfaces send out ([`Recorder::keep_for_paths`]). Whatever
//! is not as it has to be leaves the engine's light as it is, and [`status`] says why in the menu.
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::engine::Pipe;
use super::super::passes::{Is, Pass, Seen, texture, turn};
use super::super::rays::{self, own_buffer};
use super::super::recorder::Recorder;
use super::super::records::Says;
use super::super::textures::Tex;
use super::super::{card, clock, light};
use super::water::{Camera, VIEW};
use super::{held, size};

// ---- What the player wants, and how it stands ------------------------------------------------------------------------------------------------

/// 0: nothing of this runs. 1: a path for each four points. 2: one for every point.
static ASKED: AtomicU8 = AtomicU8::new(0);
/// Light of ours was in a picture of this run.
static WORKED: AtomicBool = AtomicBool::new(false);
/// Until the next start: one of the programs could not be made.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// How it stands, for the menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Stands {
    #[default]
    Off,
    /// The engine has not come to its light yet.
    Waits,
    /// So many paths a frame, across and down.
    Works([u32; 2]),
    /// Ray tracing is off, or the card has none for ordinary programs.
    NoRays,
    /// The engine has not traced its own light for this picture, so there is nothing to go by.
    NoLight,
    /// The engine has its light ready by another program than the one that is known here.
    Other,
    /// So many MiB must be free that are not.
    Memory(u64),
    /// It does not, and why.
    Not(String),
}

static STANDS: Mutex<Stands> = Mutex::new(Stands::Off);

pub(crate) fn stands() -> Stands {
    if !wanted() {
        Stands::Off
    } else if !light::rays() {
        // (The engine may not come to its light at all then, and nobody would say so.)
        Stands::NoRays
    } else {
        held(&STANDS).clone()
    }
}

/// The player wants it, by the setting's number, or not. It counts from the next frame on.
pub(crate) fn ask(value: Option<f64>) {
    let wanted = value.map_or(0, |v| v.clamp(0.0, 2.0) as u8);
    if ASKED.swap(wanted, Relaxed) == wanted {
        return;
    }
    *held(&STANDS) = if wanted == 0 { Stands::Off } else { Stands::Waits };
    let_go();
    tracing::info!("path tracing (experimental): {}", ["off", "a path for each four points", "a path for every point"][usize::from(wanted)]);
}

/// All memory of pictures goes back to the card, that of earlier sizes too: nobody would come for it any more once this is off.
fn let_go() {
    let old: Vec<History> = {
        let mut kept = held(&KEPT);
        kept.short = None;
        let left: Vec<_> = kept.left.drain(..).map(|(_, h)| h).collect();
        kept.history.take().into_iter().chain(left).collect()
    };
    if !old.is_empty() {
        // (Lists on their way may still use it.)
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            drop(old);
        });
    }
}

#[inline]
pub(super) fn wanted() -> bool {
    ASKED.load(Relaxed) != 0
}

/// The card's device is gone. If paths had a part in this run the next start is without them, unless the report names something else. (There is one
/// word for the next start: whoever else had a part, and has said so before, goes along in it.)
pub(in crate::render) fn lost() {
    if wanted() && WORKED.load(Relaxed) && !super::super::crash::blamed() {
        crate::settings::off_after_loss(&[lost_with(super::super::neural::had_a_part())], false);
    }
}

fn lost_with(neural: bool) -> &'static str {
    if neural { "path_tracing neural_rendering" } else { "path_tracing" }
}

fn number(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.trim().parse().ok().filter(|v: &f32| v.is_finite())
}

/// For tests in the game: how long a path is at most (`LEVIAK_PC_PATHS_SEGMENTS`, 1 to 8), how much of our light there is (`LEVIAK_PC_PATHS_STRENGTH`, 0
/// to 1), and whether the left half of the picture keeps the engine's (`LEVIAK_PC_PATHS_SPLIT=1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tries {
    pub(super) segments: u32,
    pub(super) strength: f32,
    pub(super) split: bool,
}

pub(super) const USUAL: Tries = Tries { segments: 4, strength: 1.0, split: false };

fn tries() -> Tries {
    static TRIES: OnceLock<Tries> = OnceLock::new();
    *TRIES.get_or_init(|| {
        let tries = Tries {
            segments: number("LEVIAK_PC_PATHS_SEGMENTS").map_or(USUAL.segments, |v| v.clamp(1.0, 8.0) as u32),
            strength: number("LEVIAK_PC_PATHS_STRENGTH").map_or(USUAL.strength, |v| v.clamp(0.0, 1.0)),
            split: number("LEVIAK_PC_PATHS_SPLIT") == Some(1.0),
        };
        if tries != USUAL {
            tracing::info!("path tracing (experimental): for a test, {tries:?}");
        }
        tries
    })
}

// ---- The engine's programs -------------------------------------------------------------------------------------------------------------------

/// Its probes trace: at which entry of the pass's table the structure of what is near is, and that of what is far, if the program goes on in one.
const TRACES: [(u64, u32, Option<u32>); 8] = [
    (0xf76a_be01_1ea6_78b3, 1, None),
    (0x0f93_82de_7390_1605, 1, None),
    (0x3adb_6fc8_6da1_1a5b, 3, None),
    (0x9ac4_b1d1_24bf_5473, 3, None),
    (0xca91_c139_2fd0_98a4, 1, Some(0)),
    (0xd5f6_125b_5272_3fc9, 1, Some(0)),
    (0x306e_8053_bb5c_7b83, 3, Some(1)),
    (0xf22a_76fc_b967_ee59, 3, Some(1)),
];
/// It has the light of surfaces from others ready (the only one of its kind whose inputs are known here: `shaders/replace/34fb51b8a0312e82`).
const RESOLVES: u64 = 0x34fb_51b8_a031_2e82;
/// Others that do the same where the engine is set otherwise: they are not followed.
const RESOLVE_TOO: [u64; 5] = [0x2fc5_d11e_ce80_c884, 0x5053_352a_c437_0ca1, 0x2bed_88a0_3a2f_5558, 0xcf76_6305_7382_2d04, 0x3b4f_6eb5_edb7_9848];
/// It keeps the light the visible surfaces send out, at entry 2 of its pass's table.
const KEEPS: u64 = 0xe6d8_226a_6870_f577;

type Place = (u8, u32);
/// Of [`RESOLVES`]: depth, the way surfaces face, what they are (with the depth), how all moved, the light of this frame's probes alone; what it writes,
/// in 9, 9, 9 and 5 bits or plainly; its scales, its camera, the constants of the pass with which of the two it is, and those of the view.
const DEPTH: Place = (0, 86);
const NORMALS: Place = (1, 2);
const KINDS: Place = (0, 58);
const MOTION: Place = (0, 65);
const THEIRS: Place = (1, 15);
const WRITTEN: [Place; 2] = [(1, 22), (1, 23)];
const SCALES: Place = (0, 23);
const CAMERA: Place = (1, 0);
const PASS: Place = (1, 28);
/// In the constants of the pass: how large the picture is (two numbers), and which of the two it writes.
const DRAWN: usize = 16;
const WHICH_WRITTEN: usize = 44;
const OF_VIEW: Place = (1, 27);
/// Of those of [`TRACES`] that go on in a far structure: the constants of the view, and in them how far from the eye that begins.
const OF_TRACE: Place = (0, 28);
const REACH: u64 = 1992;

/// The structures of a frame, on the card: what is near, where the triangles of its instances are listed, what is far, and the pool the lists are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scene {
    pub(super) near: u64,
    pub(super) places: Option<u64>,
    pub(super) far: Option<Far>,
    pub(super) pool: u64,
}

/// Rough shapes of all there is, near things too: they count only from so far off the eye on. And where in the pool their triangles are listed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Far {
    pub(super) at: u64,
    pub(super) reach: f32,
    pub(super) places: Option<u32>,
}

/// What the engine says of how far the near structure reaches, if that can be. (It takes the number without its sign.)
fn reach(said: f32) -> Option<f32> {
    let reach = said.abs();
    (reach.is_finite() && (1.0..=100_000.0).contains(&reach)).then_some(reach)
}

static SCENE: Mutex<Option<(Scene, u64)>> = Mutex::new(None);

// ---- The programs ------------------------------------------------------------------------------------------------------------------------------

const WORDS: usize = 45;
const HAS_FAR: u32 = 1;
const HAS_BEFORE: u32 = 2;
const HAS_PLACES: u32 = 4;
const HAS_KEPT: u32 = 8;
const PACKED: u32 = 16;
const SPLIT: u32 = 32;
const HAS_KINDS: u32 = 64;

#[derive(Clone, Copy, Debug)]
enum Part {
    Begin,
    Geometry,
    Trace,
    Sum,
    Solve,
    Blend,
    Even,
    Apply,
    ApplyPlain,
    Keep,
}

macro_rules! program {
    ($name:literal, $reads:literal, $writes:literal) => {
        (include_bytes!(concat!("../../../shaders/paths_", $name, ".dxil")) as &[u8], $reads, $writes)
    };
}
/// In the order of [`Part`]: each with how many textures it reads and writes.
pub(super) const PROGRAMS: [(&[u8], u32, u32); 10] = [
    program!("begin", 0, 0),
    program!("geometry", 3, 1),
    program!("trace", 4, 2),
    // (It writes no texture; a table of nothing written is none.)
    program!("sum", 3, 1),
    program!("solve", 0, 0),
    program!("blend", 7, 3),
    program!("even", 2, 1),
    program!("apply", 5, 1),
    program!("apply_plain", 5, 1),
    program!("keep", 2, 1),
];
/// Buffers read and written: the structures (2), the list of places, the pool, the scales, the camera; the cells and the state.
const BUFFERS: [u32; 2] = [6, 2];

const CELLS: u64 = 1 << 19;
/// What the programs keep of a frame: some numbers, and 336 bytes for each tile of 16 x 16 paths.
fn state_bytes(small: [u32; 2]) -> u64 {
    256 + 336 * small.map(|s| u64::from(s.div_ceil(16))).iter().product::<u64>()
}
/// What of the state is always nought, for a buffer that is not there.
const NOUGHTS: u64 = 128;
/// The most frames a light is the mean of.
const LONGEST: f32 = 48.0;
/// So many frames may lie between two pictures of which the second takes the light of the first.
const APART: u64 = 2;
/// How many times what a path brought is evened out over its neighbours, twice as far each time.
const ROUNDS: u32 = 4;

const LIGHT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const GEOMETRY: DXGI_FORMAT = DXGI_FORMAT_R32G32_UINT;
const SPREAD: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;

struct History {
    full: [u32; 2],
    small: [u32; 2],
    /// In turns: what points are, their light over the frames, and how far it spreads.
    geometry: [ID3D12Resource; 2],
    light: [ID3D12Resource; 2],
    spread: [ID3D12Resource; 2],
    /// What this frame's paths brought: what is known, and the engine's own.
    found: ID3D12Resource,
    theirs: ID3D12Resource,
    evened: [ID3D12Resource; 2],
    /// What the surfaces of the last picture sent out.
    kept: ID3D12Resource,
    kept_in: Option<u64>,
    /// The last picture's was not kept yet. (A second picture beside it, of a phone or a mirror, has light of its own that is none of this.)
    waits: bool,
    turn: usize,
    /// The camera and the words of the last picture, and its frame.
    last: Option<(Camera, [u32; WORDS], u64)>,
    cells: ID3D12Resource,
    state: ID3D12Resource,
}

impl History {
    /// The bytes of one for so many paths.
    fn bytes(small: [u32; 2]) -> u64 {
        // (Two for what points are, two for light, two for its spread, two for what was found, two evened, one kept.)
        u64::from(small[0]) * u64::from(small[1]) * (2 * 8 + 2 * 8 + 2 * 4 + 2 * 8 + 2 * 8 + 8) + 16 * CELLS + state_bytes(small)
    }

    fn new(device: &ID3D12Device, full: [u32; 2], small: [u32; 2]) -> Result<History, String> {
        let make = |format| texture(device, small, format);
        Ok(History {
            full,
            small,
            geometry: [make(GEOMETRY)?, make(GEOMETRY)?],
            light: [make(LIGHT)?, make(LIGHT)?],
            spread: [make(SPREAD)?, make(SPREAD)?],
            found: make(LIGHT)?,
            theirs: make(LIGHT)?,
            evened: [make(LIGHT)?, make(LIGHT)?],
            kept: make(LIGHT)?,
            kept_in: None,
            waits: false,
            turn: 0,
            last: None,
            // (New memory of the card's is nought, which is what the programs take for nothing.)
            cells: own_buffer(device, 16 * CELLS)?,
            state: own_buffer(device, state_bytes(small))?,
        })
    }
}

struct Kept {
    programs: Option<Vec<Pass>>,
    history: Option<History>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, History)>,
    /// When there was no memory for it: it is asked for again some seconds later.
    short: Option<(Instant, u64)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Kept {}
// SAFETY: as above (one goes to a thread that ends it).
unsafe impl Send for History {}

static KEPT: Mutex<Kept> = Mutex::new(Kept { programs: None, history: None, left: Vec::new(), short: None });

/// Why it does not run now.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum No {
    Memory(u64),
    /// A program could not be made: not again in this run.
    Broken(String),
    /// It is a second picture beside the one paths are traced for: that one goes on as it does.
    Beside,
    /// The engine has traced no light of its own for it.
    NoLight,
    /// Its light is ready by a program that is not known here.
    Other,
    Else(String),
}

impl From<&str> for No {
    fn from(why: &str) -> No {
        No::Else(why.into())
    }
}
impl From<String> for No {
    fn from(why: String) -> No {
        No::Else(why)
    }
}

/// All it takes of a picture. The textures are at home, before and after.
pub(super) struct Frame<'a> {
    pub(super) full: [u32; 2],
    /// A path for every point, not for each four.
    pub(super) every: bool,
    pub(super) depth: Seen<'a>,
    pub(super) normals: Seen<'a>,
    pub(super) kinds: Option<Seen<'a>>,
    pub(super) motion: Seen<'a>,
    pub(super) theirs: Seen<'a>,
    /// The engine's light: in 9, 9, 9 and 5 bits as whole numbers, or as it is.
    pub(super) light: Seen<'a>,
    pub(super) scene: Scene,
    /// On the card: the engine's scales, and its camera with the measure of its motion at byte 76.
    pub(super) scales: u64,
    pub(super) own_camera: u64,
    pub(super) camera: Camera,
    pub(super) frame: u64,
    pub(super) tries: Tries,
}

/// Runs one with its textures; what it writes is at home before and after.
#[allow(clippy::too_many_arguments)]
fn run(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, programs: &mut [Pass], part: Part, words: &[u32; WORDS], reads: &[Option<Seen>], writes: &[Seen], buffers: &[u64; 8], groups: [u32; 2]) {
    let writes_any = !matches!(part, Part::Sum);
    if writes_any {
        writes.iter().for_each(|t| turn(list, t.0, Is::Home, Is::Written));
    }
    programs[part as usize].run_with(device, list, words, reads, writes, buffers, groups);
    if writes_any {
        writes.iter().for_each(|t| turn(list, t.0, Is::Written, Is::Home));
    }
    rays::barrier(list);
}

fn programs_of(device: &ID3D12Device) -> Result<Vec<Pass>, No> {
    // `HUSTLER_PATHS_DXIL=<folder>`, in tests: programs made since, without a new build.
    #[cfg(test)]
    if let Ok(folder) = std::env::var("HUSTLER_PATHS_DXIL") {
        let names = ["begin", "geometry", "trace", "sum", "solve", "blend", "even", "apply", "apply_plain", "keep"];
        let made = |(name, &(_, reads, writes)): (&str, &(&[u8], u32, u32))| {
            let code = std::fs::read(format!("{folder}/paths_{name}.dxil")).expect("a program");
            Pass::with_buffers(device, &code, WORDS as u32, reads, writes, BUFFERS)
        };
        return names.into_iter().zip(&PROGRAMS).map(made).collect::<Result<_, _>>().map_err(No::Broken);
    }
    PROGRAMS.iter().map(|&(code, reads, writes)| Pass::with_buffers(device, code, WORDS as u32, reads, writes, BUFFERS)).collect::<Result<_, _>>().map_err(No::Broken)
}

/// So much stays free beside what this takes.
const SPARE: u64 = 384 << 20;

/// What has to be free for so many bytes, as the menu says it.
fn wants(bytes: u64) -> No {
    No::Memory((bytes + SPARE).div_ceil(1 << 20))
}

/// Whether so many bytes may be taken of the card's memory. (Nobody says how much there is: they may.)
fn fits(bytes: u64, memory: Option<[u64; 2]>) -> Result<(), No> {
    match memory {
        Some([used, room]) if used + bytes + SPARE > room => Err(wants(bytes)),
        _ => Ok(()),
    }
}

/// Whether a picture of another size than the last one, so many frames later, is a second one beside it (a phone's, a mirror's) and not the same one that
/// has another size now. All of this would be made anew twice a frame for the two of them. (The larger one is the scene's.)
fn is_beside(last: [u32; 2], now: [u32; 2], gap: u64) -> bool {
    let all = |s: [u32; 2]| u64::from(s[0]) * u64::from(s[1]);
    last != now && gap <= APART && all(now) <= all(last)
}

/// Records all of it: the engine's light of `f` is ours afterwards. How many paths there were, across and down.
pub(super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, f: &Frame, memory: Option<[u64; 2]>) -> Result<[u32; 2], No> {
    let mut kept = held(&KEPT);
    let kept = &mut *kept;
    kept.left.retain(|(since, _)| since.elapsed() < Duration::from_secs(5));
    let small = if f.every { f.full } else { f.full.map(|s| s.div_ceil(2)) };
    if f.full.iter().any(|s| *s < 64 || *s > 4096) || small[1] > 2304 {
        return Err(format!("a picture of {} x {}", f.full[0], f.full[1]).into());
    }
    if kept.history.as_ref().is_some_and(|h| h.last.is_some_and(|(.., of)| is_beside(h.full, f.full, f.frame.saturating_sub(of)))) {
        return Err(No::Beside);
    }
    if kept.history.as_ref().is_some_and(|h| (h.full, h.small) != (f.full, small)) {
        kept.left.extend(kept.history.take().map(|h| (Instant::now(), h)));
    }
    if kept.programs.is_none() {
        kept.programs = Some(programs_of(device)?);
    }
    if kept.history.is_none() {
        if let Some((_, mib)) = kept.short.filter(|(since, _)| since.elapsed() < Duration::from_secs(10)) {
            return Err(No::Memory(mib));
        }
        let bytes = History::bytes(small);
        let made = fits(bytes, memory).and_then(|()| History::new(device, f.full, small).map_err(|_| wants(bytes)));
        kept.short = if let Err(No::Memory(mib)) = &made { Some((Instant::now(), *mib)) } else { None };
        kept.history = Some(made?);
    }
    let (Some(programs), Some(h)) = (&mut kept.programs, &mut kept.history) else { return Err("nothing to run".into()) };

    let last = h.last.filter(|(_, _, frame)| f.frame.checked_sub(*frame).is_some_and(|gap| gap <= APART));
    let (placed, restarted) = f.camera.words(last.as_ref().map(|(c, ..)| c));
    let eye = f.camera.eye();
    if placed.iter().chain(&eye).any(|v| !v.is_finite()) {
        return Err("its camera is not one of numbers".into());
    }
    if restarted && last.is_some_and(|(.., of)| of == f.frame) {
        // (Of the same frame and size, seen from elsewhere.)
        return Err(No::Beside);
    }
    let has_kept = !restarted && h.kept_in.is_some_and(|k| f.frame.checked_sub(k).is_some_and(|gap| gap <= APART));
    let flag = |on: bool, bit: u32| if on { bit } else { 0 };
    let packed = f.light.1 == DXGI_FORMAT_R32_UINT;
    let flags = flag(f.scene.far.is_some(), HAS_FAR)
        | flag(!restarted, HAS_BEFORE)
        | flag(f.scene.places.is_some(), HAS_PLACES)
        | flag(has_kept, HAS_KEPT)
        | flag(packed, PACKED)
        | flag(f.tries.split, SPLIT)
        | flag(f.kinds.is_some(), HAS_KINDS);
    let mut words = [0u32; WORDS];
    words[..28].copy_from_slice(&placed.map(f32::to_bits));
    words[28..31].copy_from_slice(&eye.map(f32::to_bits));
    words[31..40].copy_from_slice(&[f.frame as u32, f.full[0], f.full[1], small[0], small[1], flags, f.tries.segments, f.tries.strength.to_bits(), 1]);
    words[42] = LONGEST.to_bits();
    words[43] = f.scene.far.map_or(0.0, |far| far.reach).to_bits();
    words[44] = f.scene.far.and_then(|far| far.places).unwrap_or(rays::NOWHERE);

    // SAFETY: buffers that live as long as what is kept.
    let (cells, state) = unsafe { (h.cells.GetGPUVirtualAddress(), h.state.GetGPUVirtualAddress()) };
    let buffers = [f.scene.near, f.scene.far.map_or(f.scene.near, |far| far.at), f.scene.places.unwrap_or(state + NOUGHTS), f.scene.pool, f.scales, f.own_camera, cells, state];
    let groups = small.map(|s| s.div_ceil(8));
    let [now, before] = [h.turn, 1 - h.turn];
    let seen = |t, format| Some((t, format));
    let here = seen(&h.geometry[now], GEOMETRY);

    clock::part("path tracing: what the points are");
    rays::barrier(list);
    run(device, list, programs, Part::Begin, &words, &[], &[], &buffers, [1, 1]);
    run(device, list, programs, Part::Geometry, &words, &[Some(f.depth), Some(f.normals), f.kinds], &[(&h.geometry[now], GEOMETRY)], &buffers, groups);
    clock::part("path tracing: the paths");
    let reads = [here, seen(&h.geometry[before], GEOMETRY), Some(f.theirs), seen(&h.kept, LIGHT)];
    run(device, list, programs, Part::Trace, &words, &reads, &[(&h.found, LIGHT), (&h.theirs, LIGHT)], &buffers, [small[0].div_ceil(8), small[1].div_ceil(4)]);
    clock::part("path tracing: gathered and evened out");
    let (found, theirs) = (seen(&h.found, LIGHT), seen(&h.theirs, LIGHT));
    run(device, list, programs, Part::Sum, &words, &[here, found, theirs], &[(&h.evened[1], LIGHT)], &buffers, small.map(|s| s.div_ceil(16)));
    run(device, list, programs, Part::Solve, &words, &[], &[], &buffers, [1, 1]);
    let reads = [here, found, theirs, seen(&h.geometry[before], GEOMETRY), seen(&h.light[before], LIGHT), seen(&h.spread[before], SPREAD), Some(f.motion)];
    let writes = [(&h.light[now], LIGHT), (&h.spread[now], SPREAD), (&h.evened[0], LIGHT)];
    run(device, list, programs, Part::Blend, &words, &reads, &writes, &buffers, groups);
    for round in 0..ROUNDS {
        words[39] = 1 << round;
        let [from, to] = [&h.evened[round as usize % 2], &h.evened[(round as usize + 1) % 2]];
        run(device, list, programs, Part::Even, &words, &[here, seen(from, LIGHT)], &[(to, LIGHT)], &buffers, groups);
    }
    let reads = [Some(f.depth), Some(f.normals), f.kinds, here, seen(&h.evened[ROUNDS as usize % 2], LIGHT)];
    let part = if packed { Part::Apply } else { Part::ApplyPlain };
    run(device, list, programs, part, &words, &reads, &[f.light], &buffers, f.full.map(|s| s.div_ceil(8)));

    h.turn = before;
    h.last = Some((f.camera, words, f.frame));
    h.waits = true;
    Ok(small)
}

/// Whether a lit picture can be that of one of the other size: it has the same shape.
fn is_of(lit: [u32; 2], full: [u32; 2]) -> bool {
    let [across, down] = [u64::from(lit[0]) * u64::from(full[1]), u64::from(lit[1]) * u64::from(full[0])];
    across != 0 && across.abs_diff(down) * 50 <= across
}

/// Records what is kept of a lit picture of the engine's for the paths of the next. `false`: no path was traced for it, or it is another one's.
pub(super) fn record_keep(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, lit: Seen, size: [u32; 2], frame: u64) -> bool {
    let mut kept = held(&KEPT);
    let kept = &mut *kept;
    let (Some(programs), Some(h)) = (&mut kept.programs, &mut kept.history) else { return false };
    if !h.waits || !is_of(size, h.full) {
        return false;
    }
    let Some((_, mut words, _)) = h.last.filter(|(_, _, of)| frame.checked_sub(*of).is_some_and(|gap| gap < APART)) else { return false };
    clock::part("path tracing: what surfaces send out");
    words[40..42].copy_from_slice(&size);
    // SAFETY: buffers that live as long as what is kept.
    let (cells, state) = unsafe { (h.cells.GetGPUVirtualAddress(), h.state.GetGPUVirtualAddress()) };
    let nothing = state + NOUGHTS;
    let buffers = [0, 0, nothing, nothing, nothing, nothing, cells, state];
    rays::barrier(list);
    let here = (&h.geometry[1 - h.turn], GEOMETRY);
    run(device, list, programs, Part::Keep, &words, &[Some(here), Some(lit)], &[(&h.kept, LIGHT)], &buffers, h.small.map(|s| s.div_ceil(8)));
    h.kept_in = Some(frame);
    h.waits = false;
    true
}

/// Nothing is known of a picture before.
#[cfg(test)]
pub(super) fn forget() {
    held(&KEPT).history = None;
}

/// What the state has: whether it was solved, the mean light, our light's measure, the sky, how many paths went on, and how many there were.
#[cfg(test)]
pub(super) fn state() -> Option<ID3D12Resource> {
    held(&KEPT).history.as_ref().map(|h| h.state.clone())
}

// ---- In the engine's lists ----------------------------------------------------------------------------------------------------------------------

/// Behind which of the engine's programs something of this comes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum After {
    Traces(u32, Option<u32>),
    Resolves,
    ResolvesOtherwise,
    Keeps,
}

pub(super) fn after(hash: u64) -> Option<After> {
    match hash {
        RESOLVES => Some(After::Resolves),
        KEEPS => Some(After::Keeps),
        _ if RESOLVE_TOO.contains(&hash) => Some(After::ResolvesOtherwise),
        _ => TRACES.iter().find(|t| t.0 == hash).map(|t| After::Traces(t.1, t.2)),
    }
}

/// Whether the log has not heard of it yet. (What comes and goes with every frame would fill it. Of more than so many different things it hears no more.)
fn is_new(said: &mut Vec<Stands>, stands: &Stands) -> bool {
    let new = said.len() < 24 && !said.contains(stands);
    if new {
        said.push(stands.clone());
    }
    new
}

/// How it went, for the menu, and for the log if it is something new.
fn went(done: Result<[u32; 2], No>) {
    static SAID: Mutex<Vec<Stands>> = Mutex::new(Vec::new());
    let stands = match done {
        Ok(small) => {
            WORKED.store(true, Relaxed);
            Stands::Works(small)
        }
        Err(No::Memory(mib)) => Stands::Memory(mib),
        Err(No::Broken(why)) => {
            BROKEN.store(true, Relaxed);
            Stands::Not(why)
        }
        // (The scene's own goes on as it does.)
        Err(No::Beside) => return,
        Err(No::NoLight) => Stands::NoLight,
        Err(No::Other) => Stands::Other,
        Err(No::Else(why)) => Stands::Not(why),
    };
    let mut now = held(&STANDS);
    if *now != stands {
        if is_new(&mut held(&SAID), &stands) {
            match &stands {
                Stands::Works([across, down]) => tracing::info!("path tracing (experimental): {across} x {down} paths a frame"),
                _ => tracing::warn!("path tracing (experimental): the engine's own light stays: {stands:?}"),
            }
        }
        *now = stands;
    }
}

/// How a program shows a texture: what of it, in the format it was given a view in.
fn shown<'a>(tex: &'a Tex, words: Option<&[u32; 10]>, written: bool, what: &str) -> Result<Seen<'a>, No> {
    let format = tex.view(words, written).map(|(w, _)| DXGI_FORMAT(w[0] as i32)).ok_or_else(|| format!("{what} cannot be shown"))?;
    Ok((&tex.resource, format))
}

impl Recorder {
    /// Behind a dispatch: is it one of those programs, ours follow it.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    pub(super) unsafe fn paths(&mut self, pipe: Pipe, hash: u64) {
        let Some(after) = after(hash) else { return };
        if BROKEN.load(Relaxed) {
            return;
        }
        if !light::rays() {
            *held(&STANDS) = Stands::NoRays;
            return;
        }
        // SAFETY: the caller's.
        unsafe {
            match after {
                After::Traces(near, far) => self.scene_of_paths(pipe, near, far),
                After::Resolves => {
                    let done = self.trace_paths(pipe);
                    went(done);
                    if !wanted() {
                        // (Turned off meanwhile: what was made since stays with nobody else.)
                        let_go();
                    }
                }
                After::ResolvesOtherwise => went(Err(No::Other)),
                After::Keeps => self.keep_for_paths(pipe),
            }
        }
    }

    /// The structures the engine's probes have just been traced through.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    unsafe fn scene_of_paths(&mut self, pipe: Pipe, near: u32, far: Option<u32>) {
        let r = self.shared();
        let mut there = |entry: u32| {
            // SAFETY: the caller's.
            let at = unsafe { self.structure_said(pipe, 1, entry) }?;
            r.rays.at(at).filter(|(_, built)| built.is_some())?;
            Some((r.rays.reads(at)?, r.rays.beside(at)))
        };
        // (Where nothing is built rays go through everything, and all would be sky.)
        let Some((near, places)) = there(near) else { return };
        let far = far.and_then(&mut there);
        // SAFETY: the caller's; four bytes of our own.
        let from = far.and_then(|_| unsafe {
            let (address, _) = self.bytes_said(pipe, OF_TRACE.0, OF_TRACE.1).filter(|(_, bytes)| *bytes >= REACH + 4)?;
            let mut word = [0u8; 4];
            r.space.read(address + REACH, word.as_mut_ptr(), 4).then(|| f32::from_le_bytes(word)).and_then(reach)
        });
        if far.is_some() && from.is_none() {
            r.why("path tracing: not from where on the far structure counts: rays that leave the near one see the sky");
        }
        let far = far.zip(from).map(|((at, places), reach)| Far { at, reach, places: places.and_then(|p| u32::try_from(p).ok()) });
        if let Some(far) = far {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::info!("path tracing (experimental): the near structure reaches {} m", far.reach));
        }
        let pool = r.rays.pool();
        *held(&SCENE) = Some((Scene { near, places: places.map(|p| pool + p), far, pool }, r.space.frames()));
    }

    /// The engine has its light ready: that of our paths takes its place.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    unsafe fn trace_paths(&mut self, pipe: Pipe) -> Result<[u32; 2], No> {
        let r = self.shared();
        let now = r.space.frames();
        let (scene, of) = (*held(&SCENE)).ok_or(No::NoLight)?;
        if now.wrapping_sub(of) > 1 {
            return Err(No::NoLight);
        }
        // SAFETY: the caller's, all the way down.
        unsafe {
            let mut seen = |(slot, entry): Place, what: &str| match self.says(pipe, slot, entry) {
                Some(Says::Shader { resource, desc } | Says::Unordered { resource, desc }) => r.textures.get(resource.object).map(|t| (t, desc)).ok_or_else(|| format!("{what} not found")),
                // (One the engine names by where it lies.)
                Some(Says::Placed { resource, desc, .. }) if resource[0] != D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                    let address = r.space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
                    let object = r.textures.target_at(address).or_else(|| r.textures.copied_at(address));
                    let words: Option<[u32; 10]> = desc[..10].try_into().ok();
                    object.and_then(|o| r.textures.get(o)).map(|t| (t, words)).ok_or_else(|| format!("{what} not found"))
                }
                _ => Err(format!("{what} not found")),
            };
            let depth = seen(DEPTH, "how far away things are is")?;
            let normals = seen(NORMALS, "how surfaces face is")?;
            let kinds = seen(KINDS, "what surfaces are is").ok();
            let motion = seen(MOTION, "how things moved is")?;
            let theirs = seen(THEIRS, "the light of the game's probes is")?;
            let written = WRITTEN.map(|place| seen(place, "the game's light is"));
            let said = match self.says(pipe, PASS.0, PASS.1) {
                Some(Says::Constant { address, size }) if size as usize >= WHICH_WRITTEN + 4 => {
                    let mut bytes = [0u8; WHICH_WRITTEN + 4];
                    r.space.read(r.space.title_address(address), bytes.as_mut_ptr(), bytes.len() as u64).then(|| {
                        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
                        ([word(DRAWN), word(DRAWN + 4)].map(f32::from_bits), word(WHICH_WRITTEN) != 0)
                    })
                }
                _ => None,
            };
            let (drawn, packed) = said.ok_or("the constants of the game's light are not found")?;
            let [plain, whole] = written;
            // (The one it says it writes; where that is no texture the other, as the estimate without rays has it.)
            let light = if packed { whole.or(plain) } else { plain.or(whole) }?;
            let mut constants = [0u8; VIEW];
            let camera = match self.says(pipe, OF_VIEW.0, OF_VIEW.1) {
                Some(Says::Constant { address, size }) if size as usize >= VIEW => {
                    r.space.read(r.space.title_address(address), constants.as_mut_ptr(), VIEW as u64).then(|| Camera::of(&constants)).flatten()
                }
                _ => None,
            };
            let camera = camera.ok_or("the game's camera is not found")?;
            let mut buffer = |(slot, entry): Place, bytes: u64, what: &str| -> Result<u64, No> {
                let (address, _) = self.bytes_said(pipe, slot, entry).filter(|(_, there)| *there >= bytes).ok_or_else(|| format!("{what} not found"))?;
                let at = if address % 4 == 0 && r.space.backed(address, bytes) { r.space.va(address) } else { 0 };
                if at == 0 { Err(format!("{what} not on the card").into()) } else { Ok(at) }
            };
            let scales = buffer(SCALES, 8, "by what light is scaled is")?;
            let own_camera = buffer(CAMERA, 84, "how the game's motion is counted is")?;

            let full = size(&depth.0);
            if [&normals.0, &theirs.0, &light.0].iter().any(|t| size(t) != full) {
                return Err(format!("its pictures differ in size: depth {full:?}, surfaces {:?}, probes {:?}, light {:?}", size(&normals.0), size(&theirs.0), size(&light.0)).into());
            }
            if full.map(|s| s as f32) != drawn {
                return Err(format!("the game draws {} x {} into pictures of {} x {}", drawn[0], drawn[1], full[0], full[1]).into());
            }
            let kinds = kinds.filter(|(t, _)| size(t) == full);
            let textures: Vec<_> = [Some(&depth), Some(&normals), Some(&motion), Some(&theirs), Some(&light), kinds.as_ref()]
                .into_iter()
                .flatten()
                .fold(Vec::new(), |mut all: Vec<std::sync::Arc<Tex>>, (t, _)| {
                    // (What surfaces are is a plane of the depth's own texture.)
                    if !all.iter().any(|a| std::sync::Arc::ptr_eq(a, t)) {
                        all.push(t.clone());
                    }
                    all
                });
            let as_light = match light.0.view_format(42, true, 0) {
                Some(42) => DXGI_FORMAT_R32_UINT,
                _ => match light.0.view_format(26, true, 0) {
                    Some(26) => DXGI_FORMAT_R11G11B10_FLOAT,
                    _ => return Err("the game's light is of another format".into()),
                },
            };
            let kinds_seen = kinds.as_ref().and_then(|(t, w)| shown(t, w.as_ref(), false, "").ok()).filter(|(_, f)| matches!(*f, DXGI_FORMAT_X24_TYPELESS_G8_UINT | DXGI_FORMAT_X32_TYPELESS_G8X24_UINT));
            if kinds_seen.is_none() {
                r.why("path tracing: not which surfaces are leaves: they get our light as well");
            }
            let frame = Frame {
                full,
                every: ASKED.load(Relaxed) == 2,
                depth: shown(&depth.0, depth.1.as_ref(), false, "depth")?,
                normals: shown(&normals.0, normals.1.as_ref(), false, "how surfaces face")?,
                kinds: kinds_seen,
                motion: shown(&motion.0, motion.1.as_ref(), false, "how things moved")?,
                theirs: shown(&theirs.0, theirs.1.as_ref(), false, "the light of the game's probes")?,
                light: (&light.0.resource, as_light),
                scene,
                scales,
                own_camera,
                camera,
                frame: now,
                tries: tries(),
            };
            let mut done = Err(No::from("there is no list"));
            self.aside("path tracing", &textures, |list| done = record(&r.device, list, &frame, card::memory_used()));
            done
        }
    }

    /// The engine has kept what the lit surfaces send out: so do we.
    ///
    /// # Safety
    /// As [`Recorder::smooth`].
    unsafe fn keep_for_paths(&mut self, pipe: Pipe) {
        let r = self.shared();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let lit = match self.says(pipe, 1, 2) {
                Some(Says::Shader { resource, .. } | Says::Unordered { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            };
            let Some(lit) = lit.filter(|t| t.view_format(26, false, 0) == Some(26) && !t.title.volume()) else {
                return r.why("path tracing: not where the game keeps what surfaces send out");
            };
            let (now, of) = (r.space.frames(), size(&lit));
            self.aside("path tracing", &[lit.clone()], |list| {
                record_keep(&r.device, list, (&lit.resource, DXGI_FORMAT_R11G11B10_FLOAT), of, now);
            });
        }
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
