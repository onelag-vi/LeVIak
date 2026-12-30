//! The title scales its own effects. At zero it can still submit nonzero
//! GameInput levels, trigger effects and PadHaptics audio. Mute all three,
//! without applying a second gain curve at any other slider position.
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{haptics, playstation};

// Even generations are audible. Invalidate requests on each edge so even
// a mute/unmute between worker ticks cannot replay a held effect.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The slider, 0 to 10; anything else before the title has told it.
static STRENGTH: AtomicU32 = AtomicU32::new(u32::MAX);

/// Who wants silence. One of them is enough, and neither lifts the other's.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Silence {
    /// The title's slider is at zero.
    title: bool,
    /// The pads rest behind another window ([`crate::pads::allowed`]).
    away: bool,
}

static SILENCE: Mutex<Silence> = Mutex::new(Silence { title: false, away: false });

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Feedback(u32);

impl Feedback {
    /// Before the game says any strength.
    pub(super) const FIRST: Self = Self(0);

    pub(super) fn current() -> Self {
        Self(GENERATION.load(Ordering::Acquire))
    }

    pub(super) fn enabled(self) -> bool {
        self.0 & 1 == 0
    }

    pub(super) fn allows(self) -> bool {
        self.enabled() && self == Self::current()
    }

    fn with_strength(self, strength: u32) -> Self {
        if strength <= 10 && (strength != 0) != self.enabled() {
            Self(self.0.wrapping_add(1))
        } else {
            self
        }
    }

    pub(super) fn motors(self, low: u16, high: u16) -> Motors {
        if !self.enabled() {
            return Motors::default();
        }
        // Even generation leaves bit 32 available as a pending flag.
        Motors((u64::from(self.0 | 1) << 32) | (u64::from(low) << 16) | u64::from(high))
    }
}

/// What the title turns its pad shakes down by at `strength`; the last one is
/// its own for "off" (`0x145c90750`).
fn factor_at(strength: u32) -> f32 {
    match strength {
        0 => 1e-5,
        1..=10 => (strength as f32 * 0.1).powi(2),
        _ => 1.0,
    }
}

/// The slider's [`factor_at`].
pub(super) fn title_factor() -> f32 {
    factor_at(STRENGTH.load(Ordering::Acquire))
}

/// Only the title's settings manager publishes this value. Hardware I/O
/// stays on the output threads, even when the title stops issuing requests.
pub(crate) fn set_strength(strength: u32) {
    if strength > 10 {
        return;
    }
    STRENGTH.store(strength, Ordering::Release);
    if silence(|silence| silence.title = strength == 0) {
        tracing::info!(
            strength,
            muted = strength == 0,
            "controller feedback: applied in-game Vibration & Haptics Strength"
        );
    }
}

/// Whether the pads rest behind another window, said every frame. The edge is the slider's: motors stop once, triggers let go, and what was asked
/// for before is over, also when the window is in front again. The slider itself ([`title_factor`]) stays as the player set it.
pub(crate) fn set_away(away: bool) {
    if silence(|silence| silence.away = away) {
        tracing::debug!(away, "controller feedback: another window is in front, or no longer");
    }
}

/// Whether the pads rest behind another window.
pub(crate) fn away() -> bool {
    SILENCE.lock().unwrap_or_else(PoisonError::into_inner).away
}

/// Changes who wants silence, and tells everyone if that begins or ends one. Whether anything changed.
fn silence(change: impl FnOnce(&mut Silence)) -> bool {
    let mut silence = SILENCE.lock().unwrap_or_else(PoisonError::into_inner);
    let before = *silence;
    change(&mut silence);
    let previous = Feedback::current();
    let next = previous.with_strength(u32::from(!silence.title && !silence.away));
    if previous != next {
        GENERATION.store(next.0, Ordering::Release);
        leviak_grips::set_feedback_generation(next.0);
        if !next.enabled() {
            playstation::clear_triggers();
            haptics::clear_pending();
        }
        crate::rumble::strength_changed(next);
    }
    before != *silence
}

/// Latest motor request. Zero is an empty mailbox, distinct from an
/// explicit stop. A stale request resolves to a stop at the output device.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Motors(pub(super) u64);

impl Motors {
    pub(super) const NONE: Self = Self(0);

    pub(super) fn speeds(self) -> (u16, u16) {
        self.at(Feedback::current())
    }

    fn at(self, now: Feedback) -> (u16, u16) {
        if now.enabled() && (self.0 >> 32) as u32 == (now.0 | 1) {
            ((self.0 >> 16) as u16, self.0 as u16)
        } else {
            (0, 0)
        }
    }

    #[cfg(test)]
    pub(super) fn needs_send(self, previous: &mut Feedback, now: Feedback) -> bool {
        let changed = *previous != now;
        *previous = now;
        changed || self.0 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonzero_strength_preserves_title_levels_and_invalid_values_do_nothing() {
        let initial = Feedback::default();
        let request = initial.motors(0x9876, 0xabcd);
        for strength in 1..=10 {
            assert_eq!(
                request.at(initial.with_strength(strength)),
                (0x9876, 0xabcd)
            );
        }
        let muted = initial.with_strength(0);
        assert_eq!(muted.with_strength(0), muted);
        assert_eq!(muted.with_strength(11), muted);
        assert_eq!(initial.with_strength(u32::MAX), initial);
    }

    #[test]
    fn the_shakes_factor_is_the_titles_own() {
        assert_eq!([0, 1, 5, 10, u32::MAX].map(|s| (factor_at(s) * 100.0).round()), [0.0, 1.0, 25.0, 100.0, 100.0]);
    }

    #[test]
    fn queued_and_held_requests_cannot_replay_after_mute() {
        let initial = Feedback::default();
        let request = initial.motors(1, u16::MAX);
        let muted = initial.with_strength(0);
        let resumed = muted.with_strength(1);
        assert_eq!(request.at(muted), (0, 0));
        assert_eq!(request.at(resumed), (0, 0));
        assert_eq!(muted.motors(1, 1).at(resumed), (0, 0));
        assert_eq!(resumed.motors(1, 2).at(resumed), (1, 2));
    }

    #[test]
    fn the_slider_and_another_window_do_not_lift_each_others_silence() {
        if !crate::alone(concat!(module_path!(), "::the_slider_and_another_window_do_not_lift_each_others_silence"), &[]) {
            return;
        }
        let heard = || Feedback::current().enabled();
        set_strength(5);
        let factor = title_factor();
        set_away(true);
        assert!(!heard());
        assert_eq!(title_factor(), factor, "the player's slider is where it was");
        // The title says its strength every frame.
        set_strength(5);
        assert!(!heard(), "another window is still in front");
        set_strength(0);
        set_away(false);
        assert!(!heard(), "the slider is at zero");
        set_away(true);
        set_strength(5);
        assert!(!heard(), "another window is in front again");
        set_away(false);
        assert!(heard());
        // (Nothing changes: what is being played goes on.)
        let playing = Feedback::current();
        set_away(false);
        set_strength(7);
        set_strength(u32::MAX);
        assert_eq!(Feedback::current(), playing);
    }

    #[test]
    fn worker_sends_one_stop_even_without_another_title_request() {
        let mut seen = Feedback::default();
        let muted = seen.with_strength(0);
        let empty = Motors::default();
        assert!(empty.needs_send(&mut seen, muted));
        assert_eq!(empty.at(muted), (0, 0));
        assert!(!empty.needs_send(&mut seen, muted));
        let resumed = muted.with_strength(10);
        assert!(empty.needs_send(&mut seen, resumed));
        assert!(resumed.motors(0, 0).needs_send(&mut seen, resumed));
    }
}
