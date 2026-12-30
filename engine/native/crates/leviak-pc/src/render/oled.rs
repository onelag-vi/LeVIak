//! For a screen of OLED (`oled`): what stands still for hours wears it, and the brighter the faster. So with this on
//!
//! - our panels have black grounds, whose pixels are off ([`black`]),
//! - the game's interface is a little dimmer while there is one and not a menu,
//! - that interface and our panel of figures move by a few pixels every few minutes ([`walk`]),
//! - and paused and not touched for a minute, all of it gets dark until something is touched.
//!
//! It makes the wear less and does not rule it out. How bright the picture itself is, is HDR's affair ([`super::hdr`]).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);

pub(crate) fn set(on: bool) {
    if ON.swap(on, Relaxed) != on {
        crate::panels::changed();
    }
}

pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// What is done to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Oled {
    /// What the light of the picture is multiplied by, and the colours of the interface.
    pub(super) dark: f32,
    pub(super) less: f32,
    /// By how many pixels the interface lies beside its place.
    pub(super) nudge: [f32; 2],
}

const NOTHING: Oled = Oled { dark: 1.0, less: 1.0, nudge: [0.0; 2] };
/// So long untouched while the game is paused.
const REST: Duration = Duration::from_secs(60);

/// `radar`: the game's interface is there, and no menu in its place.
pub(super) fn now(radar: bool) -> Oled {
    if !on() {
        return NOTHING;
    }
    let paused = || super::frames::world_drawn() && !crate::scene::bench::runs() && (crate::panels::open() || leviak_input::paused());
    of(radar, rests(leviak_input::untouched_for(), paused), here(SINCE.get_or_init(Instant::now).elapsed()))
}

fn rests(untouched: Option<Duration>, paused: impl FnOnce() -> bool) -> bool {
    untouched.is_some_and(|time| time >= REST) && paused()
}

fn of(radar: bool, rests: bool, at: [i32; 2]) -> Oled {
    match (rests, radar) {
        (true, _) => Oled { dark: 0.2, less: 0.45, ..NOTHING },
        // (Only what is there while one plays moves: in a menu the pointer would be beside what it points to.)
        (false, true) => Oled { less: 0.8, nudge: at.map(|n| n as f32), ..NOTHING },
        _ => NOTHING,
    }
}

static SINCE: OnceLock<Instant> = OnceLock::new();
/// So long at each place.
const STAYS: Duration = Duration::from_secs(180);

/// Where it is after so long, in pixels: a few from where it was, and never more than four from its own place.
fn here(gone: Duration) -> [i32; 2] {
    const WAY: [[i32; 2]; 8] = [[0, 0], [2, 0], [4, 2], [2, 4], [0, 4], [-2, 4], [-4, 2], [-2, 0]];
    WAY[(gone.as_secs() / STAYS.as_secs()) as usize % WAY.len()]
}

/// The place `at` of a panel of `size` that stands still over a picture, as it is now.
pub(crate) fn walk(at: [u32; 2], size: [u32; 2], picture: [u32; 2]) -> [u32; 2] {
    walked(at, size, picture, here(SINCE.get_or_init(Instant::now).elapsed()))
}

fn walked(at: [u32; 2], size: [u32; 2], picture: [u32; 2], by: [i32; 2]) -> [u32; 2] {
    std::array::from_fn(|i| at[i].saturating_add_signed(by[i]).min(picture[i].saturating_sub(size[i])))
}

/// A texel of a panel (`Pane::texels`): what is nearly black is black, and what is brighter stays.
pub(crate) fn black(texel: u32) -> u32 {
    /// Up to here it is a ground, and from there on something on it.
    const GROUND: u32 = 26;
    const REST: u32 = 60;
    let part = |shift: u32| texel >> shift & 255;
    let most = part(16).max(part(8)).max(part(0));
    let keeps = most.saturating_sub(GROUND).min(REST - GROUND);
    let less = |shift: u32| part(shift) * keeps / (REST - GROUND) << shift;
    if most >= REST { texel } else { texel & 0xff00_0000 | less(16) | less(8) | less(0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grounds_are_black_and_words_stay() {
        // The menu's grounds and plates, half covering ones too; its lines get darker, and its words and marks are as they were.
        for ground in [0xff07_0608, 0xff12_1014, 0xff14_1116, 0x8012_1014] {
            assert_eq!(black(ground), ground & 0xff00_0000, "{ground:#x}");
        }
        let line = black(0xff3b_2229);
        assert!(line != 0xff00_0000 && (line >> 16 & 255) <= 0x3b);
        for word in [0xfff6_f2f4, 0xffc4_0d1d, 0xff6e_1420, 0xffb0_a7b2] {
            assert_eq!(black(word), word);
        }
    }

    #[test]
    fn what_stands_still_moves_a_little_and_stays_on_the_picture() {
        let minutes = |m: u64| here(Duration::from_secs(60 * m));
        assert_eq!([minutes(0), minutes(2), minutes(3), minutes(24)], [[0, 0], [0, 0], [2, 0], [0, 0]]);
        assert!((0..60).map(minutes).all(|at| at.iter().all(|n| n.abs() <= 4)));
        assert_eq!(walked([0, 100], [50, 50], [200, 150], [-4, 4]), [0, 100], "at an edge");
        assert_eq!(walked([14, 14], [50, 50], [200, 150], [-4, 2]), [10, 16]);
    }

    #[test]
    fn it_dims_what_stands_still() {
        let of = |radar, rests| of(radar, rests, [2, 0]);
        assert_eq!(of(false, false), NOTHING, "a menu, a film");
        assert!(matches!(of(true, false), Oled { dark: 1.0, less: 0.8, nudge: [2.0, 0.0] }));
        assert!(of(true, true).dark < 0.5 && of(false, true).less < 0.5);
        assert!(rests(Some(REST), || true) && !rests(Some(REST), || false));
        assert!(!rests(Some(Duration::from_secs(59)), || unreachable!()) && !rests(None, || unreachable!()));
    }
}
