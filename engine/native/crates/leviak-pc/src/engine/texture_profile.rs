//! The texture profile (F10's "Texture profile"): the finest textures farther out than the engine would have them, as long as the card has room.
//!
//! The engine chooses how fine every streamed texture is wanted in one place, by its distance ([`super::small`]'s `level`): 3, the finest its file has,
//! to 0. A profile makes every distance count for less there. So nothing can become finer than the files are, what "Texture distance" does stays as it is
//! and the profile comes on top, and with it off the engine's choice is the same to the last bit.
//!
//! **It goes by the card's memory, step by step.** A profile begins with nothing and gets one of [`STEPS`] a second while the card has [`ROOM`] left
//! before it is near its limit (textures that are only kept for later count as room), so what the last step asked for has begun to come before the
//! next. Near the limit it stays where it is; over it, it gives back two steps a second, rests for [`REST`] seconds, and does not go as
//! far again for [`FORGETS`], so that it does not go up and down for ever. At nought everything is as without a profile. A texture that is to be coarser stays as it is until the engine has the coarser one:
//! nothing is ever taken away before that. The same goes for the engine's own pool of streamed memory.
//!
//! The engine lowers what matters least when all textures are over their budget, the console's. While the profile's steps last, that budget is larger too.
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// So many steps lead to a profile's whole reach.
const STEPS: u32 = 8;
/// What the card has to have left for another step.
const ROOM: i64 = 768 << 20;
/// Seconds without another step after some were given back.
const REST: u32 = 60;
/// Seconds until the step that was too much may be tried again: the player is elsewhere by then.
const FORGETS: u32 = 600;

/// What a profile is, once it has all its steps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Profile {
    name: &'static str,
    /// So many times as far as without it a texture is as fine.
    farther: f32,
    /// The engine's budget for textures gets so many eighths more.
    budget: u64,
    /// "Sharper textures" is on with it ([`super::finer`]), from half of the steps on.
    sharper: bool,
}

/// By the setting's value. (Four times is what the engine's own row for the distance ends at.)
const PROFILES: [Profile; 4] = [
    Profile { name: "off", farther: 1.0, budget: 0, sharper: false },
    Profile { name: "high", farther: 1.5, budget: 0, sharper: false },
    Profile { name: "ultra", farther: 2.0, budget: 2, sharper: true },
    Profile { name: "extreme", farther: 4.0, budget: 4, sharper: true },
];

static WANTED: AtomicU32 = AtomicU32::new(0);
/// What every squared distance is multiplied by.
static NEARER: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static GUARD: Mutex<Guard> = Mutex::new(Guard::NEW);

/// From the next second on.
pub fn want(which: u32) {
    let which = which.min(PROFILES.len() as u32 - 1);
    if WANTED.swap(which, Relaxed) != which {
        tracing::info!("the engine: texture profile: {}", PROFILES[which as usize].name);
    }
}

/// Whether [`second`] has anything to look after.
pub(crate) fn on() -> bool {
    WANTED.load(Relaxed) != 0
}

#[inline]
pub(super) fn nearer() -> f32 {
    f32::from_bits(NEARER.load(Relaxed))
}

#[derive(Debug, PartialEq)]
struct Guard {
    step: u32,
    /// Seconds until the next step up.
    rests: u32,
    /// No further than this for so many seconds.
    top: u32,
    keeps: u32,
}

impl Guard {
    const NEW: Guard = Guard { step: 0, rests: 0, top: STEPS, keeps: 0 };

    /// A second has passed. `left`: what there is before the memory is near its limit (below nought: what is over), nothing if nobody knows.
    fn second(&mut self, wanted: bool, left: Option<i64>) -> u32 {
        self.rests = self.rests.saturating_sub(1);
        self.keeps = self.keeps.saturating_sub(1);
        if self.keeps == 0 {
            self.top = STEPS;
        }
        match left {
            _ if !wanted => *self = Guard::NEW,
            None => self.step = 0,
            Some(left) if left < 0 => {
                if self.step != 0 {
                    self.top = self.top.min(self.step - 1);
                }
                *self = Guard { step: self.step.saturating_sub(2), rests: REST, keeps: FORGETS, ..*self };
            }
            Some(left) if left >= ROOM && self.rests == 0 => self.step = (self.step + 1).min(self.top).max(self.step),
            Some(_) => {}
        }
        self.step
    }
}

/// What a squared distance is multiplied by at a step.
fn reach(p: &Profile, step: u32) -> f32 {
    if step == 0 { 1.0 } else { p.farther.powf(-2.0 * step as f32 / STEPS as f32) }
}

/// The budget for textures at a step, when the engine's own is `own`.
fn budget(p: &Profile, step: u32, own: u64) -> u64 {
    own + (own / 8 * p.budget / u64::from(STEPS) * u64::from(step)) & !0xffff
}

/// Once a second, from the engine's thread. `left`: see [`Guard::second`], of the card and of the engine's pool. `own`: the engine's own budget for
/// textures. What that is to be now.
pub(crate) fn second(left: Option<i64>, own: u64) -> u64 {
    let wanted = WANTED.load(Relaxed);
    let p = &PROFILES[wanted as usize];
    let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let before = guard.step;
    let step = guard.second(wanted != 0, left);
    NEARER.store(reach(p, step).to_bits(), Relaxed);
    super::finer::with_profile(p.sharper && 2 * step >= STEPS);
    if step != before && (step == STEPS || step < before) {
        let why = if step < before && wanted != 0 { ": the card has no more room" } else { "" };
        tracing::info!("the engine: texture profile {}: {step} of {STEPS} steps{why}", p.name);
    }
    if step == 0 { own } else { budget(p, step, own) }
}

/// For the log and the figures; nothing without a profile.
pub(crate) fn line() -> Option<String> {
    let wanted = WANTED.load(Relaxed);
    let step = GUARD.lock().unwrap_or_else(|e| e.into_inner()).step;
    (wanted != 0).then(|| format!("texture profile {}: {step} of {STEPS} steps", PROFILES[wanted as usize].name))
}

/// Who chooses a profile in a test has it for himself.
#[cfg(test)]
pub(crate) static ONE_TEST: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_values_are_the_profiles() {
        let row = leviak_game::settings::SETTINGS.iter().find(|s| s.key == "texture_profile").unwrap();
        let named: Vec<_> = row.choices.iter().map(|c| (c.text, c.value as usize)).collect();
        assert_eq!(named, PROFILES.iter().enumerate().map(|(i, p)| (p.name, i)).collect::<Vec<_>>());
    }

    #[test]
    fn each_profile_reaches_farther_and_never_nearer_than_none() {
        for step in 1..=STEPS {
            for two in PROFILES.windows(2) {
                assert!(reach(&two[1], step) < reach(&two[0], step), "{} at {step}", two[1].name);
            }
            for p in &PROFILES[1..] {
                assert!(reach(p, step) < reach(p, step - 1) && budget(p, step, 1855 << 20) >= budget(p, step - 1, 1855 << 20));
            }
        }
        for p in &PROFILES {
            assert_eq!((reach(p, 0), budget(p, 0, 1855 << 20)), (1.0, 1855 << 20));
        }
        // The squared distance: 4 times as far is a sixteenth.
        assert!((reach(&PROFILES[3], STEPS) - 1.0 / 16.0).abs() < 1e-6);
        assert_eq!(budget(&PROFILES[3], STEPS, 1600 << 20), 2400 << 20);
    }

    #[test]
    fn it_grows_a_step_a_second_and_only_with_room() {
        let mut g = Guard::NEW;
        assert_eq!(g.second(true, Some(ROOM - 1)), 0);
        assert_eq!((1..=10).map(|_| g.second(true, Some(ROOM))).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6, 7, 8, 8, 8]);
        assert_eq!(g.second(true, Some(0)), 8, "near the limit it stays");
        assert_eq!(g.second(true, None), 0, "nobody knows");
        g.step = 5;
        assert_eq!((g.second(false, Some(ROOM)), g), (0, Guard::NEW));
    }

    /// A card that fills up: the steps go back before anything else would have to, and do not come and go every second.
    #[test]
    fn a_full_card_gets_it_back_and_is_left_alone_for_a_while() {
        let mut g = Guard { step: 8, ..Guard::NEW };
        assert_eq!([g.second(true, Some(-1)), g.second(true, Some(-1))], [6, 4]);
        for _ in 1..REST {
            assert_eq!(g.second(true, Some(10 * ROOM)), 4);
        }
        assert_eq!([0; 3].map(|_| g.second(true, Some(10 * ROOM))), [5; 3], "not as far as where it was too much");
        for _ in 0..FORGETS {
            g.second(true, Some(10 * ROOM));
        }
        assert_eq!(g.step, STEPS, "ten minutes later it is tried again");
        for _ in 0..5 {
            g.second(true, Some(i64::MIN));
        }
        assert_eq!(g.step, 0);
    }

    /// A made-up card whose textures take what is asked for, two seconds late: it never goes far over its limit, and comes to rest.
    #[test]
    fn a_card_that_follows_late_is_not_overrun() {
        const MIB: i64 = 1 << 20;
        for room in [500, 1500, 2500, 6000] {
            let (mut g, mut asked, mut most, mut changes) = (Guard::NEW, [0; 3], 0, 0);
            for t in 0..600 {
                let used = asked[2];
                most = most.max(used);
                let before = g.step;
                let step = g.second(true, Some((room - used) * MIB));
                changes += u32::from(t > 300 && step != before);
                asked = [350 * i64::from(step), asked[0], asked[1]];
            }
            // (What the steps already asked for still comes: a tenth of the card is free behind the line for that.)
            assert!(most <= room + 2 * 350, "{room}: {most}");
            assert!(changes <= 4, "{room}: {changes} changes in the last five minutes");
        }
    }
}
