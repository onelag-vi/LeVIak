//! Low latency for AMD's cards, by the player's choice (`low_latency` in `settings.ini`; off by itself): the driver's **Anti-Lag 2** ([`super::antilag`]) or
//! **LatencyFleX 2** ([`super::latencyflex`]). `docs/PC_RENDER.md`, "Low latency on AMD's cards".
//!
//! Both hold a tick of the game back before it reads the pads, at the place where Reflex does it on NVIDIA's ([`super::reflex`]), until the card can take
//! the frame that tick makes. One of the two at a time; and neither while somebody else holds the ticks: Reflex, or Intel's XeLL while XeSS makes pictures.
//!
//! * Anti-Lag 2 reckons in the driver, which is only asked. Beside generated pictures it rests: the window shows them at times of our own, and on the
//!   engine before this one, told which picture is a generated one, the driver held each tick for 188 ms (pull request 110 there, RX 9070 XT).
//!   `LEVIAK_ANTILAG_WITH_FG=1` has it run there all the same, with the two calls AMD asks for, to measure it.
//! * LatencyFleX 2 is told of the engine's own frames alone, so generated pictures are no matter to it.
//!
//! No tick waits longer than [`MOST`] for LatencyFleX. How long the driver takes is its own affair: if it takes too long again and again it is switched off.
//! With nothing chosen, all of this is one look at a number before each tick.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::latencyflex::{Context, MarkType, SectionId, Timestamp};
use super::{antilag, lead};

const OFF: u8 = 0;
const ANTI_LAG: u8 = 1;
const FLEX: u8 = 2;
/// Nobody holds a tick yet: how long frames take is measured first ([`BEFORE`]).
const LOOKS: u8 = 3;

/// No tick is held longer than this.
const MOST: Duration = Duration::from_millis(50);
/// The driver's wait is too long above this, and above two frames at the limit that holds; after so many in a row it is left alone.
const TOO_LONG: Duration = Duration::from_millis(60);
const IN_A_ROW: u32 = 5;
/// The same for calls it refuses.
const REFUSALS: u32 = 60;
/// Nobody ticked for so long (a menu, a load, another window in front): what was known is of another time.
const PAUSE: Duration = Duration::from_millis(500);
/// A frame the card worked on for longer than this many milliseconds says nothing of others.
const STOOD_STILL: f64 = 500.0;
/// So many frames on their way are lost ones.
const LOST: usize = 16;
/// So many frames are measured first.
const LOOKED_AT: u32 = 120;
/// The end of a wait is not slept, for Windows wakes a thread somewhat late. (LatencyFleX's own number.)
const AWAKE: Duration = Duration::from_micros(500);

/// What the player chose, and what runs.
static WANTED: AtomicU8 = AtomicU8::new(OFF);
static RUNS: AtomicU8 = AtomicU8::new(OFF);
/// The driver is left alone: until something else is chosen.
static LEFT: AtomicBool = AtomicBool::new(false);
static WHY: AtomicU8 = AtomicU8::new(Why::Nothing as u8);
/// Waits of the driver's that were too long, and calls it refused, one after the other.
static LONG: AtomicU32 = AtomicU32::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);
/// So many frames are still to be measured before anybody holds a tick; and what a frame took then, from its tick's beginning until the card was through
/// with it, in microseconds (0: not known). Only so can the log say what a choice is good for.
static TO_LOOK: AtomicU32 = AtomicU32::new(0);
static BEFORE: AtomicU64 = AtomicU64::new(0);

/// Why what was chosen does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Why {
    Nothing,
    Reflex,
    Xell,
    Generated,
    NotThere,
    LeftAlone,
}

/// How it stands, for the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// Nothing was chosen, or no tick came yet.
    Off,
    /// It runs, and holds a tick back for so many milliseconds lately.
    Holds(u32),
    RestsForXess,
    RestsForReflex,
    RestsForGenerated,
    /// The driver does not have it. (The log says why.)
    Cannot,
    /// The driver held ticks too long, or refused.
    LeftAlone,
}

pub(crate) fn set(value: Option<f64>) {
    let wanted = match value {
        Some(v) if v >= 1.5 => FLEX,
        Some(v) if v >= 0.5 => ANTI_LAG,
        _ => OFF,
    };
    let before = WANTED.swap(wanted, Relaxed);
    if before == OFF && wanted != OFF {
        TO_LOOK.store(LOOKED_AT, Relaxed);
    }
    // (The same one chosen again is another try, as the menu says.)
    LEFT.store(false, Relaxed);
    WHY.store(Why::Nothing as u8, Relaxed);
}

pub(crate) fn stands() -> Stands {
    if WANTED.load(Relaxed) == OFF {
        return Stands::Off;
    }
    let is = |why: Why| WHY.load(Relaxed) == why as u8;
    if is(Why::Xell) {
        Stands::RestsForXess
    } else if is(Why::Reflex) {
        Stands::RestsForReflex
    } else if is(Why::Generated) {
        Stands::RestsForGenerated
    } else if is(Why::NotThere) {
        Stands::Cannot
    } else if is(Why::LeftAlone) {
        Stands::LeftAlone
    } else if name().is_some() {
        Stands::Holds(super::reflex::holds().unwrap_or_default().round() as u32)
    } else {
        Stands::Off
    }
}

/// Whether one of the two runs or is about to, and so the frames have numbers.
pub(super) fn runs() -> bool {
    RUNS.load(Relaxed) != OFF
}

/// Whether frames are only measured as yet.
pub(super) fn looks() -> bool {
    RUNS.load(Relaxed) == LOOKS
}

/// Which one, by its name.
pub(crate) fn name() -> Option<&'static str> {
    named(RUNS.load(Relaxed))
}

fn named(which: u8) -> Option<&'static str> {
    match which {
        ANTI_LAG => Some("Anti-Lag 2"),
        FLEX => Some("LatencyFleX 2"),
        _ => None,
    }
}

/// Who else is there.
#[derive(Clone, Copy, Default)]
struct Around {
    /// NVIDIA's holds the ticks.
    reflex: bool,
    /// Intel's does.
    xell: bool,
    /// There are generated pictures, and nobody asked for Anti-Lag 2 beside them.
    generated: bool,
    /// The driver has no Anti-Lag 2; it was left alone.
    never: bool,
    left: bool,
}

fn chosen(wanted: u8, around: Around) -> (u8, Why) {
    match wanted {
        OFF => (OFF, Why::Nothing),
        _ if around.reflex => (OFF, Why::Reflex),
        _ if around.xell => (OFF, Why::Xell),
        ANTI_LAG if around.never => (OFF, Why::NotThere),
        ANTI_LAG if around.left => (OFF, Why::LeftAlone),
        ANTI_LAG if around.generated => (OFF, Why::Generated),
        which => (which, Why::Nothing),
    }
}

/// Who runs after this tick if `which` is to and `left` frames are still to be measured, and how many are left then.
fn after_a_look(which: u8, left: u32) -> (u8, u32) {
    if left > 1 { (LOOKS, left - 1) } else { (which, 0) }
}

/// Whether Anti-Lag 2 was asked for beside pictures of ours (`LEVIAK_ANTILAG_WITH_FG=1`).
fn beside_generated() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("LEVIAK_ANTILAG_WITH_FG").is_ok_and(|v| v.trim() == "1"))
}

/// Before each tick, on its thread: has the right one run. `reflex`: NVIDIA's holds the ticks. `xess`: Intel's makes pictures, and whether its XeLL holds them.
/// `ours`: we make pictures between the engine's. Whether that changed.
pub(super) fn settle(reflex: bool, xess: Option<bool>, ours: bool) -> bool {
    let (wanted, runs) = (WANTED.load(Relaxed), RUNS.load(Relaxed));
    if wanted == OFF && runs == OFF {
        return false;
    }
    let around = Around {
        reflex,
        xell: xess == Some(true),
        generated: xess.is_some() || ours && !beside_generated(),
        never: antilag::never(),
        left: LEFT.load(Relaxed),
    };
    let (mut to, why) = chosen(wanted, around);
    WHY.store(why as u8, Relaxed);
    let left = TO_LOOK.load(Relaxed);
    if to != OFF && left > 0 && matches!(runs, OFF | LOOKS) {
        let then;
        (to, then) = after_a_look(to, left);
        TO_LOOK.store(then, Relaxed);
        if then == 0 {
            let [frames, .., took] = lead::counted();
            BEFORE.store(took.checked_div(frames).unwrap_or(0), Relaxed);
        }
    }
    to != runs && changes(runs, to, why)
}

#[cold]
fn changes(from: u8, to: u8, why: Why) -> bool {
    if from == ANTI_LAG {
        antilag::ends();
    }
    if from == LOOKS && to == OFF {
        // (Half a measure is none.)
        TO_LOOK.store(LOOKED_AT, Relaxed);
    }
    LONG.store(0, Relaxed);
    REFUSED.store(0, Relaxed);
    let mut to = to;
    if to == ANTI_LAG
        && let Err(why) = antilag::begins()
    {
        // (The next tick says which of the two it is: there is none, or it was refused.)
        tracing::info!("low latency: no Anti-Lag 2: {why}");
        LEFT.store(true, Relaxed);
        to = OFF;
    }
    *state() = State::default();
    RUNS.store(to, Relaxed);
    lead::anew();
    // (What was counted is of who ran before.)
    lead::counted();
    HELD.iter().for_each(|c| c.store(0, Relaxed));
    match named(to) {
        Some(name) => tracing::info!("low latency: {name} holds each tick of the game until the card can take its frame"),
        None if to == LOOKS => tracing::info!("low latency: {LOOKED_AT} frames are measured first, and nobody holds their ticks"),
        None if from != OFF => tracing::info!(
            "low latency: {} {}",
            named(from).or(named(WANTED.load(Relaxed))).unwrap_or("it"),
            match why {
                Why::Xell => "rests while XeSS makes pictures: its own XeLL holds the ticks",
                Why::Reflex => "rests: Reflex holds the ticks",
                Why::Generated => "rests while pictures are generated",
                Why::LeftAlone => "is left alone until it is chosen anew",
                Why::NotThere | Why::Nothing => "is off",
            }
        ),
        None => {}
    }
    from != to
}

/// Before the tick of `frame` reads the pads: returns once it may begin.
pub(super) fn waits(frame: u64) {
    match RUNS.load(Relaxed) {
        // (Nothing of a card that is gone comes any more, and nobody is to wait for it.)
        _ if super::crash::is_gone() => {}
        ANTI_LAG => {
            let began = Instant::now();
            let well = antilag::waits();
            answered(well);
            if in_a_row(&LONG, began.elapsed() > TOO_LONG.max(2 * super::pace::now()), IN_A_ROW) {
                tracing::warn!("low latency: Anti-Lag 2 held {IN_A_ROW} ticks in a row for longer than {TOO_LONG:?}, so it is left alone");
                LEFT.store(true, Relaxed);
            }
        }
        FLEX => {
            let target = state().begins(frame, now(), super::pace::now());
            until(target);
        }
        _ => {}
    }
}

/// Whether this was the last of `most` in a row.
fn in_a_row(count: &AtomicU32, again: bool, most: u32) -> bool {
    if !again {
        count.store(0, Relaxed);
        return false;
    }
    count.fetch_add(1, Relaxed) + 1 == most
}

fn answered(well: bool) {
    if in_a_row(&REFUSED, !well, REFUSALS) {
        tracing::warn!("low latency: the driver refused Anti-Lag 2 {REFUSALS} times in a row, so it is left alone");
        LEFT.store(true, Relaxed);
    }
}

fn since() -> Instant {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    *SINCE.get_or_init(Instant::now)
}

fn now() -> Timestamp {
    since().elapsed().as_nanos() as u64
}

fn until(target: Timestamp) {
    if let Some(sleeps) = Duration::from_nanos(target.saturating_sub(now())).checked_sub(AWAKE) {
        std::thread::sleep(sleeps);
    }
    while now() < target {
        std::hint::spin_loop();
    }
}

// ---- What LatencyFleX is told -------------------------------------------------------------------------------------------------------------

// The stages of a frame, in their order. (The last two have the numbers its own library gives them.)
/// The tick, which reads the pads and builds the frame.
const TICK: SectionId = 0;
/// The thread that draws records its lists.
const DRAWS: SectionId = 400;
/// The thread that feeds the card, from its first list to the present.
const FEEDS: SectionId = 800;
const CARD: SectionId = 1000;

/// What [`lead`] knows of a frame the card is through with, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seen {
    pub(super) frame: u64,
    /// How long the card worked on it.
    pub(super) worked: f64,
    /// By how much its lists were there before the card wanted them, at the least.
    pub(super) slack: f64,
    /// It waited so long for its turn at the limit of frames a second, and that was the reason why its lists came no sooner.
    pub(super) at_limit: Option<f64>,
}

#[derive(Default)]
struct State {
    context: Context,
    /// When the last tick began, and the frame that is drawn.
    last: Option<Timestamp>,
    drawing: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The state, which is there from the first time on.
struct Held(MutexGuard<'static, Option<State>>);

impl std::ops::Deref for Held {
    type Target = State;
    fn deref(&self) -> &State {
        self.0.as_ref().expect("made below")
    }
}

impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut State {
        self.0.as_mut().expect("made below")
    }
}

fn state() -> Held {
    let mut held = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    held.get_or_insert_with(State::default);
    Held(held)
}

fn nanoseconds(ms: f64) -> u64 {
    (ms.clamp(0.0, 1000.0) * 1e6) as u64
}

impl State {
    /// The tick of `frame` could begin at `at`: when it is to. Frames are at least `limit` apart.
    fn begins(&mut self, frame: u64, at: Timestamp, limit: Duration) -> Timestamp {
        if self.last.is_some_and(|last| at.saturating_sub(last) > PAUSE.as_nanos() as u64) || self.context.in_flight() > LOST {
            self.context = Context::default();
        }
        let target = self.context.prepare_frame(frame, at, limit.as_nanos() as u64, MOST.as_nanos() as u64);
        self.context.mark(frame, TICK, MarkType::Begin, target);
        self.last = Some(target);
        target
    }

    fn built(&mut self, frame: u64, at: Timestamp) {
        self.context.mark(frame, TICK, MarkType::End, at);
        // (No tick begins before the one before is over, so how long one takes needs no wait. Counted, a game its processor holds up lost frames.)
        self.context.set_inv_throughput(frame, TICK, 0);
    }

    fn drawn(&mut self, frame: u64, at: Timestamp) {
        self.drawing = frame;
        self.context.mark(frame, DRAWS, MarkType::Begin, at);
    }

    fn ended(&mut self, at: Timestamp) {
        let frame = std::mem::take(&mut self.drawing);
        self.context.mark(frame, DRAWS, MarkType::End, at);
    }

    fn feeds(&mut self, frame: u64, kind: MarkType, at: Timestamp) {
        self.context.mark(frame, FEEDS, kind, at);
    }

    fn through(&mut self, seen: Seen, at: Timestamp) {
        // (A picture of a loading screen, or the card stood still: no measure of the frames to come.)
        if seen.worked > STOOD_STILL {
            self.context = Context::default();
            return;
        }
        let worked = nanoseconds(seen.worked);
        self.context.mark(seen.frame, CARD, MarkType::Begin, at.saturating_sub(worked));
        self.context.mark(seen.frame, CARD, MarkType::End, at);
        self.context.set_inv_throughput(seen.frame, CARD, worked);
        self.context.set_queueing_delay(seen.frame, FEEDS, nanoseconds(seen.slack));
        if let Some(waited) = seen.at_limit {
            self.context.set_queueing_delay(seen.frame, TICK, nanoseconds(waited));
        }
        self.context.release(seen.frame);
    }
}

fn told(f: impl FnOnce(&mut State, Timestamp)) {
    if RUNS.load(Relaxed) == FLEX {
        let at = now();
        f(&mut state(), at);
    }
}

pub(super) fn built(frame: u64) {
    told(|s, at| s.built(frame, at));
}

pub(super) fn drawn(frame: u64) {
    told(|s, at| s.drawn(frame, at));
}

pub(super) fn ended() {
    told(|s, at| s.ended(at));
}

/// The thread that feeds the card begins with `frame`.
pub(super) fn feeds(frame: u64) {
    told(|s, at| s.feeds(frame, MarkType::Begin, at));
}

/// Anti-Lag 2 runs, and there is a card to run it for.
fn asks_the_driver() -> bool {
    RUNS.load(Relaxed) == ANTI_LAG && !super::crash::is_gone()
}

/// It is through with it: its present comes. `ours`: we make pictures between the engine's.
pub(super) fn fed(frame: u64, ours: bool) {
    told(|s, at| s.feeds(frame, MarkType::End, at));
    if ours && asks_the_driver() {
        answered(antilag::frame_is_whole());
    }
}

/// Before each present of the window's while we make pictures between the engine's.
pub(super) fn picture(generated: bool) {
    if asks_the_driver() {
        answered(antilag::picture(generated));
    }
}

pub(super) fn through(seen: Seen) {
    told(|s, at| s.through(seen, at));
}

// ---- What it does to the delay ------------------------------------------------------------------------------------------------------------

/// Since the last line: ticks, and the microseconds they were held.
static HELD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(super) fn held(microseconds: u64) {
    HELD[0].fetch_add(1, Relaxed);
    HELD[1].fetch_add(microseconds, Relaxed);
}

/// What was counted since the last line; none while neither runs.
pub(super) fn line() -> Option<String> {
    let name = name()?;
    let [ticks, held] = HELD.each_ref().map(|c| c.swap(0, Relaxed));
    let [frames, _, stood, .., took] = lead::counted();
    let each = |us: u64, of: u64| us as f64 / 1000.0 / of as f64;
    (frames > 0 && ticks > 0).then(|| said(name, frames, each(took, frames), each(BEFORE.load(Relaxed), 1), each(held, ticks), each(stood, frames)))
}

/// `before`: what a frame took while nobody held a tick (0: not known). What a tick is held is not what is gained: without it a frame waits more than once.
fn said(name: &str, frames: u64, took: f64, before: f64, held: f64, stood: f64) -> String {
    let against = if before > 0.0 {
        format!(", {:.1} ms {} than the {before:.1} ms of the {LOOKED_AT} frames that were measured before anybody held one", (before - took).abs(), if took <= before { "less" } else { "more" })
    } else {
        String::new()
    };
    format!("low latency: {name}: {frames} frames; from a tick's beginning until the card was through with its frame: {took:.1} ms{against}; each tick was held {held:.1} ms, and the card stood {stood:.1} ms a frame")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_and_nobody_beside_another() {
        let nobody = Around::default();
        assert_eq!([OFF, ANTI_LAG, FLEX].map(|w| chosen(w, nobody).0), [OFF, ANTI_LAG, FLEX]);
        for (around, why) in [(Around { reflex: true, ..nobody }, Why::Reflex), (Around { xell: true, ..nobody }, Why::Xell)] {
            assert_eq!([OFF, ANTI_LAG, FLEX].map(|w| chosen(w, around)), [(OFF, Why::Nothing), (OFF, why), (OFF, why)]);
        }
        // What only the driver cannot do is no matter to the other.
        for (around, why) in [
            (Around { generated: true, ..nobody }, Why::Generated),
            (Around { left: true, ..nobody }, Why::LeftAlone),
            (Around { never: true, left: true, generated: true, ..nobody }, Why::NotThere),
        ] {
            assert_eq!([ANTI_LAG, FLEX].map(|w| chosen(w, around)), [(OFF, why), (FLEX, Why::Nothing)]);
        }
    }

    /// Through the one row of frame generation: 2x by XeSS, 3x and 4x by Leviak FG, back to 2x, the same for one who has FSR, and off.
    #[test]
    fn who_rests_follows_who_makes_the_pictures() {
        use leviak_game::generation::{LEVIAK, Has, besides};
        let xell = [(OFF, Why::Xell); 2];
        let ours = [(OFF, Why::Generated), (FLEX, Why::Nothing)];
        let nobody = [(ANTI_LAG, Why::Nothing), (FLEX, Why::Nothing)];
        for (first, two) in [("default", xell), ("xess", xell), ("fsr", ours), (LEVIAK, ours)] {
            let (mut was, mut by, mut note) = ("2x", first, None);
            for (times, says) in [("2x", two), ("3x", ours), ("4x", ours), ("2x", two), ("4x", ours), ("off", nobody), ("2x", two)] {
                let more = besides(Has { times: was, by, note }, Some(times), None);
                (was, by, note) = (times, more.by.unwrap_or(by), more.note.or(note));
                // (As the window has it: Intel's buffers for XeSS, a queue of our own for the others.)
                let around = Around { xell: times != "off" && matches!(by, "default" | "xess"), generated: times != "off", ..Around::default() };
                assert_eq!([ANTI_LAG, FLEX].map(|wanted| chosen(wanted, around)), says, "{first}: {times} by {by}");
            }
        }
    }

    #[test]
    fn the_driver_is_left_alone_after_so_many_in_a_row_and_not_for_one() {
        let count = AtomicU32::new(0);
        let is = |again| in_a_row(&count, again, 3);
        assert_eq!([true, true, false, true, true, true].map(is), [false, false, false, false, false, true]);
    }

    #[test]
    fn a_driver_that_was_left_alone_is_tried_again_when_the_same_is_chosen() {
        // (What is wanted stays off, so that no other test's tick has anybody hold it.)
        LEFT.store(true, Relaxed);
        set(None);
        assert!(!LEFT.load(Relaxed));
    }

    #[test]
    fn the_line_says_less_or_more() {
        assert!(said("LatencyFleX 2", 100, 30.0, 45.5, 9.0, 0.5).contains("frame: 30.0 ms, 15.5 ms less than the 45.5 ms of the 120 frames"));
        assert!(said("Anti-Lag 2", 100, 30.0, 28.0, 1.0, 3.0).contains("frame: 30.0 ms, 2.0 ms more than the 28.0 ms"));
        assert!(said("Anti-Lag 2", 100, 30.0, 0.0, 1.0, 3.0).contains("frame: 30.0 ms; each tick was held 1.0 ms"));
    }

    #[test]
    fn frames_are_measured_before_anybody_holds_one() {
        let (mut left, mut unheld) = (LOOKED_AT, 0);
        loop {
            let (who, then) = after_a_look(FLEX, left);
            left = then;
            if who == FLEX {
                break;
            }
            assert_eq!(who, LOOKS);
            unheld += 1;
        }
        assert_eq!((unheld, left), (LOOKED_AT - 1, 0));
        assert_eq!(after_a_look(ANTI_LAG, 0), (ANTI_LAG, 0));
        // Nobody is said to run meanwhile.
        assert_eq!(named(LOOKS), None);
    }

    /// What a game is made of, in milliseconds: its tick, its drawing in three parts, the card's work on each of these, how many frames the card may be
    /// behind, the limit of frames, for how long one tick stands, and how much longer the card takes for one frame in thirty and for all of the first half.
    #[derive(Clone, Copy)]
    struct Game {
        tick: f64,
        draws: f64,
        card: f64,
        behind: usize,
        limit: f64,
        stands: f64,
        now_and_then: f64,
        at_first: f64,
    }

    /// How far apart its frames are, how long one takes from its tick's beginning until the card is through with it, and the longest wait of a tick.
    fn plays(game: Game, holds: bool) -> [f64; 3] {
        const FRAMES: usize = 600;
        enum What {
            Built,
            Drawn,
            Ended,
            Feeds,
            Fed,
            Through(Seen),
        }
        let ns = |ms: f64| (ms * 1e6) as u64;
        let mut s = State::default();
        let mut to_come: Vec<(f64, u64, What)> = Vec::new();
        let (mut free, mut drawer, mut card, mut turn, mut longest) = (100.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let (mut ends, mut took) = (Vec::new(), Vec::new());
        for n in 0..FRAMES {
            let frame = n as u64 + 1;
            // (Frames are never as long as one another.)
            let uneven = |by: usize| [0.0, 1.3, -0.9, 0.6, -1.4, 0.9, -0.5][n * by % 7];
            to_come.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (at, frame, what) in to_come.drain(..to_come.partition_point(|e| e.0 <= free)).collect::<Vec<_>>() {
                let at = ns(at);
                match what {
                    What::Built => s.built(frame, at),
                    What::Drawn => s.drawn(frame, at),
                    What::Ended => s.ended(at),
                    What::Feeds => s.feeds(frame, MarkType::Begin, at),
                    What::Fed => s.feeds(frame, MarkType::End, at),
                    What::Through(seen) => s.through(seen, at),
                }
            }
            let begins = if holds { s.begins(frame, ns(free), Duration::from_secs_f64(game.limit / 1000.0)) as f64 / 1e6 } else { free };
            longest = longest.max(begins - free);
            let built = begins + game.tick + uneven(1) + if n == FRAMES / 2 { game.stands } else { 0.0 };
            // The thread that draws is still at the frame before, or the card is too many behind, or it is not yet time for another frame.
            let could = built.max(drawer).max(n.checked_sub(game.behind).map_or(0.0, |before| ends[before]));
            let draws = could.max(turn);
            turn = draws + game.limit;
            let (mut slack, mut worked, mut sent) = (f64::MAX, 0.0, 0.0);
            for part in 0..3 {
                sent = draws + (game.draws + uneven(3)) * (part + 1) as f64 / 3.0;
                slack = slack.min(card - sent);
                let work = (game.card + uneven(5) + if n % 30 == 7 { game.now_and_then } else { 0.0 } + if n < FRAMES / 2 { game.at_first } else { 0.0 }) / 3.0;
                card = card.max(sent) + work;
                worked += work;
            }
            // (As `lead.rs` has it: what a frame waited for its turn, but for the room it needs not to miss it.)
            let limited = game.limit > 0.0 && draws > could;
            let first = draws + game.draws / 3.0;
            let at_limit = limited.then(|| (first - built - (0.3 * game.limit).clamp(5.0, 10.0)).max(0.0));
            let seen = Seen { frame, worked, slack: if limited { 0.0 } else { slack.max(0.0) }, at_limit };
            to_come.extend([(built, frame, What::Built), (draws, frame, What::Drawn), (first, frame, What::Feeds), (sent, frame, What::Ended), (sent, frame, What::Fed), (card, frame, What::Through(seen))]);
            drawer = sent;
            ends.push(card);
            took.push(card - begins);
            // (No more than one built frame waits for the thread that draws.)
            free = built.max(draws);
        }
        let late = FRAMES / 2;
        [(ends[FRAMES - 1] - ends[late]) / (FRAMES - 1 - late) as f64, took[late..].iter().sum::<f64>() / (FRAMES - late) as f64, longest]
    }

    #[test]
    fn latencyflex_makes_the_way_from_the_pad_shorter_and_costs_few_frames() {
        let mut said = Vec::new();
        for (what, game, less, slower) in [
            ("the card is the slowest", Game { tick: 7.0, draws: 8.0, card: 20.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 0.0, at_first: 0.0 }, 15.0, 1.05),
            ("the card is, with a long frame now and then", Game { tick: 7.0, draws: 8.0, card: 16.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 60.0, at_first: 0.0 }, 15.0, 1.05),
            ("the card is the slowest by far", Game { tick: 7.0, draws: 8.0, card: 38.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 0.0, at_first: 0.0 }, 30.0, 1.05),
            ("the card is, and one tick stands for 300 ms", Game { tick: 7.0, draws: 8.0, card: 20.0, behind: 3, limit: 0.0, stands: 300.0, now_and_then: 0.0, at_first: 0.0 }, 15.0, 1.05),
            ("the card is, after a heavy stretch", Game { tick: 7.0, draws: 8.0, card: 14.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 0.0, at_first: 30.0 }, 8.0, 1.05),
            ("the thread that draws is", Game { tick: 7.0, draws: 18.0, card: 12.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 0.0, at_first: 0.0 }, 2.0, 1.05),
            ("the tick is", Game { tick: 18.0, draws: 8.0, card: 12.0, behind: 3, limit: 0.0, stands: 0.0, now_and_then: 0.0, at_first: 0.0 }, -0.5, 1.02),
            ("a limit of 60", Game { tick: 5.0, draws: 5.0, card: 9.0, behind: 3, limit: 1000.0 / 60.0, stands: 0.0, now_and_then: 0.0, at_first: 0.0 }, 4.0, 1.01),
        ] {
            let ([each, took, _], [held_each, held_took, longest]) = (plays(game, false), plays(game, true));
            said.push(format!(
                "{what}: {:.1} frames a second and {took:.1} ms from the tick until the card is through; with LatencyFleX 2 {:.1} and {held_took:.1}, the longest wait {longest:.1}",
                1000.0 / each,
                1000.0 / held_each
            ));
            println!("{}", said.last().unwrap());
            assert!(took - held_took > less && held_each < each * slower && longest <= 50.0, "{}", said.last().unwrap());
        }
    }

    #[test]
    fn a_pause_and_lost_frames_begin_anew() {
        let mut s = State::default();
        let ms = |ms: u64| ms * 1_000_000;
        let seen = |frame| Seen { frame, worked: 40.0, slack: 30.0, at_limit: None };
        let mut at = 0;
        for frame in 1..=4 {
            at = s.begins(frame, at, Duration::ZERO);
            s.built(frame, at);
            s.feeds(frame, MarkType::End, at);
            s.through(seen(frame), at);
        }
        assert!(s.begins(5, at, Duration::ZERO) >= at + ms(40));
        // A menu, a load, another window in front.
        assert_eq!(s.begins(6, at + ms(700), Duration::ZERO), at + ms(700));
        // The same after a frame that took the card a second.
        s.through(Seen { frame: 6, worked: 1000.0, slack: 0.0, at_limit: None }, at + ms(700));
        assert_eq!(s.context.in_flight(), 0);
        // Frames that never came: nobody waits for them.
        for frame in 7..=7 + LOST as u64 {
            s.begins(frame, at + ms(700), Duration::ZERO);
        }
        assert!(s.context.in_flight() <= LOST + 1);
        assert!(s.begins(100, at + ms(710), Duration::ZERO) <= at + ms(710));
    }
}
