//! Quick save: a key (`key_quick_save` in `settings.ini`, F5) asks the title for its
//! own automatic save, where its pause menu would allow a save.
//!
//! The title's scripts ask for an automatic save through a native function that
//! refuses it while a save runs or a session loads. It writes the save's own
//! slot, which the start menu's Continue takes when it is the newest. What the
//! scripts look at before they ask is theirs, so [`Title::allows`] looks at the
//! flag they keep for the Save row of the pause menu, which is up to date in
//! play too: 0 while the character sits on a sofa, 1 once they stand.
//!
//! The key arrives on the window's thread and only leaves a request;
//! [`frame`] answers it on one of the title's, after a script update.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Code this calls, and how each begins.
const ENTRIES: [(u32, &[u8]); 4] = [
    (ASK, &[0x48, 0x83, 0xec, 0x28, 0xe8, 0x37, 0, 0, 0, 0x84, 0xc0, 0x75, 0x23]),
    (FLAG, &[0xe9, 0x2b, 0, 0, 0]),
    (LOCK, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28]),
    (UNLOCK, &[0x48, 0x8b, 0x01, 0xff, 0x49, 0x10]),
];
/// `bool()`: what the scripts' native calls; whether the save is queued.
const ASK: u32 = 0x0448_17f0;
/// The scripts' lock, which that native holds around the call.
const SCRIPT_LOCK: u32 = 0x0aad_44e0;
const LOCK: u32 = 0x0000_4b40;
const UNLOCK: u32 = 0x04d9_dab0;
/// The automatic save: a pointer to it, and where its state is in it.
const SAVE: u32 = 0x078b_2680;
const STATE_AT: usize = 8;

/// `bool(entries, count, hash)`: a flag of the scripts, and the table of them.
const FLAG: u32 = 0x0045_0900;
const FLAGS: u32 = 0x0a02_d008;
/// The flag that makes the Save row live, and one the page turns other rows off
/// with: never seen set here, no save while it is.
const MAY_SAVE: u32 = 0xa9fe_e6fc;
const NO_SAVES: u32 = 0x85fe_15e5;

/// The title's image, once its code is known to be the one expected.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// When the key asked, in ms since [`epoch`], plus one; 0 for no request.
static ASKED: AtomicU64 = AtomicU64::new(0);
static KEEPER: Mutex<Keeper> = Mutex::new(Keeper { running: None });

/// A request the title did not come for in this long (it loads) is dropped.
const FRESH: Duration = Duration::from_secs(2);
/// A save that still runs after this long is no longer waited for.
const LONGEST: Duration = Duration::from_secs(60);

fn epoch() -> Instant {
    static AT: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *AT.get_or_init(Instant::now)
}

fn now_ms() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

/// Lets the key save. Changes nothing in the title. After [`scripthook::install`](crate::scripthook::install).
///
/// # Safety
/// The title's program of this build is mapped at `base` and nothing of it runs yet.
pub(crate) unsafe fn install(base: usize) {
    // SAFETY: by contract; the places are inside the program's code.
    let as_expected = ENTRIES.iter().all(|&(rva, code)| unsafe { std::slice::from_raw_parts((base + rva as usize) as *const u8, code.len()) } == code);
    if as_expected && crate::scripthook::hooked() {
        BASE.store(base, Ordering::Release);
        crate::scripthook::each_update(frame);
        tracing::info!("quick save: ready");
    } else {
        tracing::warn!("quick save: off (not the code expected)");
    }
}

/// The key was pressed.
pub(crate) fn ask() {
    // (Where the game stands still, no script comes for the request.)
    if BASE.load(Ordering::Acquire) == 0 || leviak_input::paused() {
        Said::NotNow.say();
        return;
    }
    ASKED.store(now_ms(), Ordering::Release);
}

/// After each script update, on the thread it ran on.
fn frame() {
    // (Another of the title's threads is at it.)
    let mut keeper = match KEEPER.try_lock() {
        Ok(keeper) => keeper,
        Err(std::sync::TryLockError::Poisoned(e)) => PoisonError::into_inner(e),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    if keeper.running.is_none() && ASKED.load(Ordering::Acquire) == 0 {
        return;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let asked = match ASKED.swap(0, Ordering::AcqRel) {
        0 => false,
        at => now_ms().saturating_sub(at) <= FRESH.as_millis() as u64,
    };
    if let Some(said) = keeper.step(asked, Instant::now(), &Title { base }) {
        said.say();
    }
}

/// What the player is told.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    Saved,
    Failed,
    NotNow,
}

impl Said {
    const fn message(self) -> (&'static str, &'static str) {
        match self {
            Said::Saved => ("note.quick_save.saved", "Quick save: game saved"),
            Said::Failed => ("note.quick_save.failed", "Quick save: the game could not be saved"),
            Said::NotNow => ("note.quick_save.not_now", "Quick save: the game does not allow saving right now"),
        }
    }

    fn say(self) {
        let (key, english) = self.message();
        tracing::info!("{english}");
        let kind = if self == Said::Saved { crate::panels::Kind::Good } else { crate::panels::Kind::Warn };
        crate::panels::brief_as(kind, leviak_core::i18n::lookup(key).unwrap_or(english));
    }
}

/// How the title's automatic save stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Done,
    Running,
    Failed,
}

/// The title as [`Keeper`] sees it.
trait Game {
    /// Whether the title would let the player save now.
    fn allows(&self) -> bool;
    /// Asks for the save; whether the title takes it.
    fn save(&self) -> bool;
    fn state(&self) -> State;
}

struct Keeper {
    /// Since when a save asked for here runs.
    running: Option<Instant>,
}

impl Keeper {
    fn step(&mut self, asked: bool, now: Instant, game: &impl Game) -> Option<Said> {
        if let Some(since) = self.running {
            let said = match game.state() {
                State::Running if now.duration_since(since) < LONGEST => return None,
                State::Done => Said::Saved,
                State::Running | State::Failed => Said::Failed,
            };
            self.running = None;
            return Some(said);
        }
        if !asked {
            return None;
        }
        if !game.allows() || !game.save() {
            return Some(Said::NotNow);
        }
        self.running = Some(now);
        None
    }
}

struct Title {
    /// Of the image `install_for` checked.
    base: usize,
}

impl Title {
    fn at(&self, rva: u32) -> usize {
        self.base + rva as usize
    }

    /// # Safety
    /// `rva` is of a `T` in the image's data.
    unsafe fn read<T: Copy>(&self, rva: u32) -> T {
        // SAFETY: the caller's.
        unsafe { (self.at(rva) as *const T).read_unaligned() }
    }

    /// Runs `what` with the scripts' lock held, as their natives do.
    ///
    /// # Safety
    /// On a thread the title runs its own code on; `what` does not unwind.
    unsafe fn locked(&self, what: impl FnOnce() -> bool) -> bool {
        // SAFETY: the title's own recursive lock, by the functions it uses.
        unsafe {
            let lock: unsafe extern "system" fn(usize) = std::mem::transmute(self.at(LOCK));
            let unlock: unsafe extern "system" fn(usize) = std::mem::transmute(self.at(UNLOCK));
            lock(self.at(SCRIPT_LOCK));
            let answer = what();
            unlock(self.at(SCRIPT_LOCK));
            answer
        }
    }

    /// Whether the pause menu's Save row would be live.
    ///
    /// # Safety
    /// On a thread the title runs its own code on, in the world.
    unsafe fn save_row(&self) -> bool {
        // SAFETY: the scripts' table, read as the title reads it.
        unsafe {
            let flag: unsafe extern "system" fn(usize, u16, u32) -> bool = std::mem::transmute(self.at(FLAG));
            self.locked(|| {
                let flags: usize = self.read(FLAGS);
                if flags == 0 {
                    return false;
                }
                let (entries, count) = ((flags as *const usize).add(1).read(), ((flags + 0x10) as *const u16).read());
                flag(entries, count, MAY_SAVE) && !flag(entries, count, NO_SAVES)
            })
        }
    }
}

impl Game for Title {
    fn allows(&self) -> bool {
        // SAFETY: `frame` runs on the title's thread; the first two say that a
        // world is loaded and played.
        leviak_input::in_play() && unsafe { self.save_row() }
    }

    fn save(&self) -> bool {
        // SAFETY: called as the scripts' native calls it, its lock held.
        unsafe {
            let ask: unsafe extern "system" fn() -> bool = std::mem::transmute(self.at(ASK));
            if self.read::<usize>(SAVE) == 0 {
                return false;
            }
            self.locked(|| ask())
        }
    }

    fn state(&self) -> State {
        // SAFETY: the title's own operation, which lives until the title ends.
        unsafe {
            let save: usize = self.read(SAVE);
            if save == 0 {
                return State::Failed;
            }
            match ((save + STATE_AT) as *const u32).read_volatile() {
                0 => State::Done,
                1 => State::Running,
                _ => State::Failed,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Fake {
        allows: bool,
        takes: bool,
        state: Cell<State>,
        saves: Cell<u32>,
    }

    impl Fake {
        fn new(allows: bool, takes: bool) -> Self {
            Self { allows, takes, state: Cell::new(State::Done), saves: Cell::new(0) }
        }
    }

    impl Game for Fake {
        fn allows(&self) -> bool {
            self.allows
        }
        fn save(&self) -> bool {
            self.saves.set(self.saves.get() + 1);
            if self.takes {
                self.state.set(State::Running);
            }
            self.takes
        }
        fn state(&self) -> State {
            self.state.get()
        }
    }

    #[test]
    fn a_press_saves_once_and_says_so_when_it_is_written() {
        let (game, t, mut k) = (Fake::new(true, true), Instant::now(), Keeper { running: None });
        assert_eq!(k.step(false, t, &game), None);
        assert_eq!(game.saves.get(), 0);
        assert_eq!(k.step(true, t, &game), None);
        // Presses while it runs ask for nothing more.
        assert_eq!(k.step(true, t + Duration::from_secs(1), &game), None);
        assert_eq!(game.saves.get(), 1);
        game.state.set(State::Done);
        assert_eq!(k.step(false, t + Duration::from_secs(2), &game), Some(Said::Saved));
        assert_eq!(k.step(false, t + Duration::from_secs(3), &game), None);
    }

    #[test]
    fn a_save_that_fails_or_never_ends_is_not_called_saved() {
        let (game, t, mut k) = (Fake::new(true, true), Instant::now(), Keeper { running: None });
        k.step(true, t, &game);
        game.state.set(State::Failed);
        assert_eq!(k.step(false, t, &game), Some(Said::Failed));
        k.step(true, t, &game);
        assert_eq!(k.step(false, t + LONGEST, &game), Some(Said::Failed));
    }

    #[test]
    fn the_title_is_not_asked_where_its_menu_would_not_save() {
        let (t, mut k) = (Instant::now(), Keeper { running: None });
        let mission = Fake::new(false, true);
        assert_eq!(k.step(true, t, &mission), Some(Said::NotNow));
        assert_eq!(mission.saves.get(), 0);
        let loading = Fake::new(true, false);
        assert_eq!(k.step(true, t, &loading), Some(Said::NotNow));
        assert!(k.running.is_none());
    }

    #[test]
    fn every_note_is_in_the_catalog() {
        for said in [Said::Saved, Said::Failed, Said::NotNow] {
            let (key, english) = said.message();
            leviak_core::i18n::in_language("en", || assert_eq!(leviak_core::i18n::lookup(key), Some(english)));
            for tag in ["es", "fr", "pt-BR"] {
                leviak_core::i18n::in_language(tag, || assert!(leviak_core::i18n::lookup(key).is_some_and(|t| t != english), "{tag} {key}"));
            }
        }
    }
}
