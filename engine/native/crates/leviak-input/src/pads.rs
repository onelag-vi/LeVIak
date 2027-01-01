//! Where the pads that are not Sony's come from: SDL if its library is there ([`sdl`]), else Windows' Xbox pads ([`xinput`]) and, in the places
//! these leave empty, those read by ourselves ([`generic`], [`stadia`]).
//!
//! SDL keeps quiet about some pads that Windows has: the one Steam makes for Steam Link and Steam Input unless Steam itself started the program,
//! and those named in `SDL_GAMECONTROLLER_IGNORE_DEVICES`, which Steam leaves in the environment. Such a pad is read from Windows ([`Beside`]).
//!
//! `LEVIAK_GENERIC_PADS=0`: no other controllers; `LEVIAK_HID_PADS=0`: no Stadia controller; `LEVIAK_PAD_BUTTONS`: the numbers of a pad's buttons. A
//! menu changes the first two while the game runs, and sets the player's own map of the buttons. `LEVIAK_PAD_BACKGROUND=0`: the pads rest while
//! another program's window is in front ([`allowed`]).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::feedback::Motors;
use crate::pad::{PADS, PadState};
use crate::{generic, impulse, sdl, stadia, xinput};

fn asked(name: &str) -> AtomicBool {
    AtomicBool::new(std::env::var(name).map_or(true, |value| value.trim() != "0"))
}

static GENERIC: LazyLock<AtomicBool> = LazyLock::new(|| asked("LEVIAK_GENERIC_PADS"));
static STADIA: LazyLock<AtomicBool> = LazyLock::new(|| asked("LEVIAK_HID_PADS"));
/// Counts the changes of the two: who left a pad out looks at it again.
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// SDL is not there: we look for the other pads ourselves.
static OURSELVES: AtomicBool = AtomicBool::new(false);

/// Whether controllers of other makers are read.
pub fn generic() -> bool {
    GENERIC.load(Relaxed)
}

/// Whether a Stadia controller is read.
pub fn stadia() -> bool {
    STADIA.load(Relaxed)
}

pub fn set_generic(on: bool) {
    if GENERIC.swap(on, Relaxed) != on {
        CHANGES.fetch_add(1, Relaxed);
    }
}

pub fn set_stadia(on: bool) {
    if STADIA.swap(on, Relaxed) != on {
        CHANGES.fetch_add(1, Relaxed);
    }
}

pub(crate) fn generation() -> u64 {
    CHANGES.load(Relaxed)
}

/// The player's own map of a pad's buttons as it is written in `controls.ini` (`pad_buttons`): their numbers for A, B, X, Y, LB, RB, LT, RT, View,
/// Menu, LS, RS, then up, down, left, right, then the paddles R1, L1, R2, L2; 0 for none. `None`: the layout of the pad's maker.
pub fn button_map() -> Option<String> {
    generic::mapped_text()
}

/// Counts from the pads' next reading. Whoever sets it writes it down.
pub fn set_button_map(map: Option<&str>) {
    generic::set_mapped(map);
}

/// Such a map of the numbers a player pressed one after the other.
pub fn button_map_of(numbers: &[u16; 20]) -> String {
    generic::text_of(numbers)
}

/// The numbers of the buttons that are down on the pads such a map is for; `None` without such a pad (SDL needs no map).
pub fn numbers_down() -> Option<Vec<u16>> {
    (generic::count() > 0).then(generic::held)
}

/// Whether one of them has its d-pad as a hat switch, which needs no numbers.
pub fn has_hat() -> bool {
    generic::any_hat()
}

/// Begins to look for pads; `map` is the player's own of their buttons. SDL takes its time to start; until then there are the Xbox pads.
pub(crate) fn start(map: Option<&str>) {
    xinput::start();
    generic::set_mapped(map);
    let looking = std::thread::Builder::new().name("input: SDL".into()).spawn(|| {
        let why = sdl::run();
        tracing::info!("pads: read by Windows and ourselves: {why}");
        OURSELVES.store(true, Relaxed);
    });
    if let Err(why) = looking {
        tracing::warn!(%why, "pads: only Xbox and PlayStation pads");
    }
}

/// Whether there is a pad that is not Sony's (or one of Sony's that SDL reads).
pub(crate) fn connected() -> bool {
    xinput::connected() || sdl::active() && sdl::pads().iter().any(Option::is_some) || OURSELVES.load(Relaxed) && !others().is_empty()
}

/// Whether the only pad is in the first place, and may be an Xbox pad. Windows.Gaming.Input shows Nintendo's as gamepads too, says yes to levels
/// for their motors, and they stay still: only SDL turns those.
pub(crate) fn only_an_xbox_pad() -> bool {
    if !sdl::active() {
        return an_xbox_pad_alone(xinput::there(), [false; PADS]);
    }
    let (pads, nintendo) = sdl::read();
    an_xbox_pad_alone(pads.map(|pad| pad.is_some()), nintendo)
}

fn an_xbox_pad_alone(there: [bool; PADS], nintendo: [bool; PADS]) -> bool {
    there == [true, false, false, false] && !nintendo[0]
}

fn others() -> Vec<(PadState, bool)> {
    let mut pads = if generic() { generic::pads() } else { Vec::new() };
    pads.extend(stadia::latest().map(|pad| (pad, false)));
    pads
}

/// Each into the next place that is empty; more than there are places are left out.
fn fill(places: &mut [Option<PadState>; PADS], nintendo: &mut [bool; PADS], others: Vec<(PadState, bool)>) {
    for ((place, flag), (pad, is_nintendo)) in places
        .iter_mut()
        .zip(nintendo.iter_mut())
        .filter(|(place, _)| place.is_none())
        .zip(others)
    {
        *place = Some(pad);
        *flag = is_nintendo;
    }
}

/// So long has something to be pressed on one of Windows' pads, and nothing on any of SDL's, until it is one that SDL does not read.
const ALONE: Duration = Duration::from_millis(250);

/// Windows' pads that SDL does not show.
#[derive(Default)]
struct Beside {
    /// Where SDL had pads at the last reading.
    sdls: [bool; PADS],
    /// By Windows' places: since when one is pressed while none of SDL's is.
    since: [Option<Instant>; PADS],
    /// By Windows' places: that pad is read here, and has this place of ours while there is room.
    ours: [Option<usize>; PADS],
}

impl Beside {
    /// Lays them into the empty ones of `places`, which are SDL's. The answer: which pad of Windows' is in a place.
    fn lay(&mut self, places: &mut [Option<PadState>; PADS], xbox: &[Option<PadState>; PADS], now: Instant) -> [Option<usize>; PADS] {
        let sdls = places.map(|pad| pad.is_some());
        if sdls != self.sdls {
            // (What came may be one of these, found by SDL a little later. Nobody's press is to count twice.)
            *self = Self { sdls, ..Self::default() };
        }
        let none = !sdls.contains(&true);
        let used = places.iter().flatten().any(PadState::pressed);
        let mut from = [None; PADS];
        for (theirs, pad) in xbox.iter().enumerate() {
            let Some(pad) = pad else {
                (self.since[theirs], self.ours[theirs]) = (None, None);
                continue;
            };
            if self.ours[theirs].is_none() {
                self.since[theirs] = (pad.pressed() && !used).then(|| self.since[theirs].unwrap_or(now));
                let alone = self.since[theirs].is_some_and(|since| now.saturating_duration_since(since) >= ALONE);
                if !none && !alone {
                    continue;
                }
                let Some(free) = (0..PADS).find(|place| !sdls[*place] && !self.ours.contains(&Some(*place))) else { continue };
                tracing::info!(theirs, place = free, "pads: Windows has an Xbox pad that SDL does not show (Steam's, or one it was told to leave out): read from Windows");
                self.ours[theirs] = Some(free);
            }
            if let Some(place) = self.ours[theirs] {
                places[place] = Some(*pad);
                from[place] = Some(theirs);
            }
        }
        from
    }
}

static BESIDE: Mutex<Option<Beside>> = Mutex::new(None);
/// By our places: Windows' place of the pad there and one; 0 if it is none of [`Beside`]'s.
static FROM_WINDOWS: [AtomicU8; PADS] = [const { AtomicU8::new(0) }; PADS];

/// Whether a Nintendo Switch Pro Controller (or SDL's paired Joy-Con) is connected.
pub(crate) fn nintendo_present() -> bool {
    if sdl::active() {
        sdl::read().1.iter().any(|&nintendo| nintendo)
    } else {
        OURSELVES.load(Relaxed) && others().iter().any(|&(_, nintendo)| nintendo)
    }
}

/// Whether the player wants the keyboard and the mouse only (`LEVIAK_NO_PADS=1`, the menu's Controls): no pad has a say then.
pub(crate) fn left_out() -> bool {
    static OUT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LEVIAK_NO_PADS").is_ok_and(|on| on.trim() == "1"));
    *OUT
}

/// Only an off word turns it off; anything else leaves it as it is without one.
fn plays_behind(value: Option<&str>) -> bool {
    value.and_then(crate::mnk::flag).unwrap_or(true)
}

/// Whether the pads have a say while the game's window is in front or not (`focused`). They play behind another program's window too, so that a click
/// on a second screen does not stop who plays on the first; with `LEVIAK_PAD_BACKGROUND=0` they rest there, as keys and mouse do. The game still
/// has its pad then, with nothing held.
pub(crate) fn allowed(focused: bool) -> bool {
    static BEHIND: LazyLock<bool> = LazyLock::new(|| {
        let behind = plays_behind(std::env::var("LEVIAK_PAD_BACKGROUND").ok().as_deref());
        if !behind {
            tracing::info!("pads: they rest while another window is in front (LEVIAK_PAD_BACKGROUND=0)");
        }
        behind
    });
    focused || *BEHIND
}

/// What the pads read now, by their places; `xbox` is what the Xbox pads read before, and `nintendo` names the
/// places that are Nintendo's Switch Pro or paired Joy-Con. For the game's thread: nothing here waits for a pad.
pub(crate) fn read(xbox: &mut [Option<PadState>; PADS], nintendo: &mut [bool; PADS]) -> [Option<PadState>; PADS] {
    if sdl::active() {
        let (mut places, flags) = sdl::read();
        *nintendo = flags;
        xinput::read(xbox);
        let mut beside = BESIDE.lock().unwrap_or_else(PoisonError::into_inner);
        let from = beside.get_or_insert_default().lay(&mut places, xbox, Instant::now());
        for (at, from) in FROM_WINDOWS.iter().zip(from) {
            at.store(from.map_or(0, |theirs| theirs as u8 + 1), Relaxed);
        }
        return places;
    }
    xinput::read(xbox);
    let mut places = *xbox;
    nintendo.fill(false);
    if OURSELVES.load(Relaxed) {
        fill(&mut places, nintendo, others());
    }
    places
}

/// Lays the pads of a tool outside over those of the PC, in every frame.
#[cfg(feature = "bench-remote")]
pub type FromOutside = fn(&mut [Option<PadState>; PADS]);
#[cfg(feature = "bench-remote")]
static FROM_OUTSIDE: std::sync::OnceLock<FromOutside> = std::sync::OnceLock::new();

/// The bench kit has the input from now on: its pads count, and the keyboard and the mouse do not.
#[cfg(feature = "bench-remote")]
pub fn from_outside(over: FromOutside) {
    let _ = FROM_OUTSIDE.set(over);
}

#[cfg(feature = "bench-remote")]
pub(crate) fn outside() -> Option<FromOutside> {
    FROM_OUTSIDE.get().copied()
}

/// Turns the motors of the pad in a place. This can take a while.
pub(crate) fn rumble(place: usize, motors: Motors) {
    if impulse::grip(place, motors) {
        // (It turns all four motors of this pad.)
        return;
    }
    if sdl::active() {
        match FROM_WINDOWS[place].load(Relaxed) {
            0 => sdl::rumble(place, motors),
            theirs => xinput::rumble(usize::from(theirs) - 1, motors),
        }
    } else {
        // (The others have none that we know how to turn, and are not in Windows' places.)
        xinput::rumble(place, motors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{A, B, X, Y};

    #[test]
    fn other_pads_go_where_no_xbox_pad_is_and_keep_their_family() {
        let pad = |buttons| PadState { buttons, ..PadState::REST };
        let mut places = [None, Some(pad(A)), None, None];
        let mut nintendo = [false; PADS];
        fill(&mut places, &mut nintendo, vec![(pad(B), true), (pad(X), false)]);
        assert_eq!(places, [Some(pad(B)), Some(pad(A)), Some(pad(X)), None]);
        assert_eq!(nintendo, [true, false, false, false]);
        fill(&mut places, &mut nintendo, vec![(pad(Y), false), (pad(Y), true)]);
        assert_eq!(places[3], Some(pad(Y)));
        assert_eq!(nintendo, [true, false, false, false]);
    }

    const REST: PadState = PadState::REST;

    fn held(buttons: u32) -> Option<PadState> {
        Some(PadState { buttons, ..REST })
    }

    #[test]
    fn a_pad_sdl_does_not_show_is_read_from_windows_and_again_after_it_left() {
        let (mut beside, now) = (Beside::default(), Instant::now());
        let mut lay = |xbox: [Option<PadState>; PADS]| {
            let mut places = [None; PADS];
            let from = beside.lay(&mut places, &xbox, now);
            (places, from)
        };
        assert_eq!(lay([None; PADS]), ([None; PADS], [None; PADS]));
        // At once, since SDL has none at all; and wherever Windows puts it when it comes back.
        assert_eq!(lay([held(A), None, None, None]), ([held(A), None, None, None], [Some(0), None, None, None]));
        assert_eq!(lay([None; PADS]), ([None; PADS], [None; PADS]));
        assert_eq!(lay([None, None, held(B), None]), ([held(B), None, None, None], [Some(2), None, None, None]));
    }

    #[test]
    fn a_pad_beside_sdls_counts_once_it_is_used_alone() {
        let (mut beside, begin) = (Beside::default(), Instant::now());
        let mut lay = |ms, sdls: Option<PadState>, xbox| {
            let mut places = [sdls, None, None, None];
            beside.lay(&mut places, &xbox, begin + Duration::from_millis(ms));
            places
        };
        // Windows' first is SDL's own: both read the same, SDL's a moment later. It never counts twice.
        for ms in 0..2000 {
            let press = |ms: u64| held(if ms / 100 % 2 == 1 { A } else { 0 });
            assert_eq!(lay(ms, press(ms.saturating_sub(16)), [press(ms), None, None, None])[1], None, "{ms} ms");
        }
        // The second is Steam's.
        assert_eq!(lay(3000, held(0), [held(0), held(X), None, None])[1], None);
        assert_eq!(lay(3300, held(0), [held(0), held(X), None, None])[1], held(X));
        assert_eq!(lay(3316, held(A), [held(A), held(0), None, None])[1], held(0), "it stays");
        assert_eq!(lay(3332, held(0), [held(0), None, None, None])[1], None, "until it goes");
    }

    #[test]
    fn what_sdl_finds_later_is_sdls() {
        let (mut beside, now) = (Beside::default(), Instant::now());
        let mut places = [None; PADS];
        beside.lay(&mut places, &[held(A), None, None, None], now);
        assert_eq!(places[0], held(A));
        let mut places = [held(A), None, None, None];
        assert_eq!(beside.lay(&mut places, &[held(A), None, None, None], now), [None; PADS]);
        assert_eq!(places, [held(A), None, None, None]);
        // Full: nothing is pushed out.
        let mut places = [held(0); PADS];
        for ms in [0, 500] {
            beside.lay(&mut places, &[held(A); PADS], now + Duration::from_millis(ms));
        }
        assert_eq!(places, [held(0); PADS]);
    }

    /// With an Xbox pad connected and `LEVIAK_SDL_PATH` naming the folder of an `SDL3.dll`, which is told to leave that pad out, as Steam does.
    #[test]
    #[ignore = "needs SDL3.dll and an Xbox pad"]
    fn a_pad_sdl_leaves_out_reaches_the_game() {
        let name = concat!(module_path!(), "::a_pad_sdl_leaves_out_reaches_the_game");
        let sdl = std::env::var_os("LEVIAK_SDL_PATH").unwrap_or_default();
        if !crate::alone(name, &[("LEVIAK_SDL_PATH", &sdl), ("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT", &"0x0001/0x0001")]) {
            return;
        }
        start(None);
        let until = Instant::now() + Duration::from_secs(10);
        while !(sdl::active() && xinput::connected()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_secs(2));
        assert!(sdl::active() && sdl::pads().iter().all(Option::is_none), "SDL leaves it out");
        let (mut xbox, mut nintendo) = ([None; PADS], [false; PADS]);
        assert!(read(&mut xbox, &mut nintendo).iter().any(Option::is_some), "and it is read all the same");
    }

    #[test]
    fn only_an_off_word_rests_the_pads_behind_another_window() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("2"), Some("what")] {
            assert!(plays_behind(on), "{on:?}");
        }
        for off in ["0", " 0 ", "off", "OFF", "false", "False", "no", "NO"] {
            assert!(!plays_behind(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn a_nintendo_pad_is_not_taken_for_an_xbox_pad() {
        let first = [true, false, false, false];
        assert!(an_xbox_pad_alone(first, [false; PADS]));
        assert!(!an_xbox_pad_alone(first, first), "its rumble would go where it cannot be felt");
        assert!(!an_xbox_pad_alone([true, true, false, false], [false; PADS]));
        assert!(!an_xbox_pad_alone([false; PADS], [false; PADS]));
    }

    #[test]
    fn a_change_is_counted_once() {
        let before = generation();
        let was = generic();
        set_generic(!was);
        set_generic(!was);
        assert_eq!((generic(), generation()), (!was, before + 1));
        set_generic(was);
    }
}
