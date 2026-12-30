//! How much of the card's memory stays free of what is only kept for later (`docs/PC_RENDER.md`, "Room that stays free").
//!
//! Textures nobody shows any more fill the card up to this margin ([`super::files`]). What Windows gives a program is no promise: with 13.4 of 14.3 GiB in
//! use it moved memory of players' games out, 32 MiB at a time, and what went was not what counted least: one pass of the light took 17 ms instead of half
//! a one from there on, until the game was started again. So the margin is wider than what counts as short of memory, and each time Windows moves
//! something out the kept ones go further back ([`Yields`]).
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MIB: u64 = 1 << 20;
/// Of the card's memory, what textures nobody shows leave to everybody else at the least.
pub(super) const LEAST: u64 = 1 << 30;
/// And this part of it. (Of 14.3 GiB: 1.8. What counts as short of memory begins at 768 MiB, and so near to it heaps came and went all the time.)
const PART: u64 = 8;
/// A card that has more than this leaves a third of what is beyond it, too.
const PLENTY: u64 = 12 << 30;
/// Windows moved so much more out: that counts.
const MOVED: u64 = 32 * MIB;
/// So much more than that room is made for it, each time.
const STEP: u64 = 512 * MIB;
/// So long after the last time the kept ones may fill the card again.
const FORGETS: Duration = Duration::from_secs(600);
/// Minutes a texture nobody shows stays, unless somebody says otherwise.
const MINUTES: u64 = 3;

/// A number out of a switch; none: it is not set, or none.
fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// Whether a switch is not off.
fn is_on(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| matches!(v.trim(), "0" | "off"))
}

/// What textures nobody shows leave free of the `room` the game has on the card. (One card of 24 GB stood still for half a second every few seconds
/// once it was filled up to its last gigabyte, and hardly ever while it had more room.)
pub(super) fn reserve(room: u64) -> u64 {
    static ASKED: OnceLock<Option<u64>> = OnceLock::new();
    reserve_as(room, *ASKED.get_or_init(|| number("LEVIAK_PC_RENDER_CARD_FREE_MB")))
}

fn reserve_as(room: u64, asked: Option<u64>) -> u64 {
    match asked {
        Some(mib) => (mib.saturating_mul(MIB)).min(room / 2),
        None => LEAST.max(room / PART).max(room.saturating_sub(PLENTY) / 3),
    }
}

/// How far kept textures are back since Windows moved something out.
#[derive(Debug, Default)]
pub(super) struct Yields {
    /// The least that was outside since the last time.
    outside: u64,
    /// All we have on the card is to stay under so much, since then.
    under: Option<(u64, Duration)>,
}

impl Yields {
    /// `outside` bytes of ours lie outside the card, which counts `used` as ours. `now`: any clock. How much we are to have at the most, and whether that
    /// is a new number.
    ///
    /// `room`: what Windows gives us. It only takes memory away from a card that is nearly full: what lies outside while much is free was never on it
    /// (some hundred MiB from the start on; taken for a loss, all kept textures went for ten minutes in every run).
    pub(super) fn look(&mut self, now: Duration, outside: u64, used: u64, room: u64) -> (u64, bool) {
        if used < room / 4 * 3 {
            self.outside = outside;
        } else if outside >= self.outside + MOVED {
            let more = outside - self.outside;
            self.outside = outside;
            // (What is outside still counts as used. A second time soon after goes on from where the first one wanted it.)
            let from = self.under.map_or(used, |(under, _)| used.min(under));
            self.under = Some((from.saturating_sub(more + STEP), now));
            return (from.saturating_sub(more + STEP), true);
        }
        self.outside = self.outside.min(outside);
        if self.under.is_some_and(|(_, since)| now.saturating_sub(since) >= FORGETS) {
            self.under = None;
        }
        (self.under.map_or(u64::MAX, |(under, _)| under), false)
    }
}

/// What we may have on the card of all we have there, by what Windows moved out so far ([`Yields`]). `used` and `room` as ever, `outside` as it says.
pub(super) fn under(outside: u64, used: u64, room: u64) -> u64 {
    static ON: OnceLock<bool> = OnceLock::new();
    static YIELDS: OnceLock<(Instant, Mutex<Yields>)> = OnceLock::new();
    if !*ON.get_or_init(|| is_on("LEVIAK_PC_RENDER_YIELD")) {
        return u64::MAX;
    }
    let (began, yields) = YIELDS.get_or_init(|| (Instant::now(), Mutex::default()));
    let (under, new) = yields.lock().unwrap_or_else(|e| e.into_inner()).look(began.elapsed(), outside, used, room);
    if new {
        tracing::info!(
            "PC renderer: {} MiB of ours lie outside the card, more than before: textures kept for later give way until {} of {} MiB are in use",
            outside / MIB,
            under / MIB,
            room / MIB
        );
    }
    under
}

/// Whether textures that Windows moved out may be brought back now, into new memory ([`super::files_card`]): what is outside has room beside what we have,
/// and as much again as counts as short of memory. (With less, new heaps drove other things out: twice in players' games more was outside after it.)
pub(super) fn may_fetch(outside: u64, used: u64, room: u64) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LEVIAK_PC_RENDER_FETCH_BACK")) && has_room(outside, used, room)
}

fn has_room(outside: u64, used: u64, room: u64) -> bool {
    used.saturating_add(outside).saturating_add(LEAST) <= room
}

/// Whether the engine's buffers count as much as structures for rays when Windows chooses what goes, and heaps of the files' textures less than what
/// others make without a word (`LEVIAK_PC_RENDER_RANKS`).
pub(super) fn ranks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_on("LEVIAK_PC_RENDER_RANKS"))
}

/// So long textures nobody shows stay, once more than half of the room is in use (`LEVIAK_PC_RENDER_KEPT_MINUTES`; 0: for as long as there is room).
pub(super) fn kept_for(used: u64, room: u64) -> Option<Duration> {
    static ASKED: OnceLock<u64> = OnceLock::new();
    let minutes = *ASKED.get_or_init(|| number("LEVIAK_PC_RENDER_KEPT_MINUTES").unwrap_or(MINUTES));
    (minutes != 0 && used > room / 2).then(|| Duration::from_secs(60 * minutes))
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::{Gpu, committed};
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_NONE};

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn a_card_keeps_a_part_of_itself_free() {
        for room in [0, 6961, 8192] {
            assert_eq!(reserve_as(room * MIB, None), LEAST, "{room}");
        }
        assert_eq!([11_000, 14_312, 22_300, 30_700].map(|room| reserve_as(room * MIB, None) / MIB), [1375, 1789, 3337, 6137]);
        assert_eq!([Some(1024), Some(4096), Some(99_999)].map(|mib| reserve_as(14_000 * MIB, mib) / MIB), [1024, 4096, 7000]);
    }

    #[test]
    fn the_kept_ones_go_back_each_time_windows_moves_something_out() {
        let mut y = Yields::default();
        assert_eq!(y.look(S(0), 0, 13_500 * MIB, 14_300 * MIB), (u64::MAX, false));
        assert_eq!(y.look(S(3), 16 * MIB, 13_500 * MIB, 14_300 * MIB), (u64::MAX, false), "as good as nothing");
        let first = (13_500 - 64 - 512) * MIB;
        assert_eq!(y.look(S(6), 64 * MIB, 13_500 * MIB, 14_300 * MIB), (first, true));
        assert_eq!(y.look(S(9), 64 * MIB, 13_400 * MIB, 14_300 * MIB), (first, false), "the same again is nothing new");
        // More goes while the kept ones have not gone yet: on from there.
        assert_eq!(y.look(S(12), 128 * MIB, 13_300 * MIB, 14_300 * MIB), (first - (64 + 512) * MIB, true));
        // Some came back, and goes again.
        assert!(!y.look(S(15), 0, 12_000 * MIB, 14_300 * MIB).1);
        assert_eq!(y.look(S(18), 40 * MIB, 12_000 * MIB, 14_300 * MIB), ((12_000 - 40 - 512) * MIB, true));
        // Long after, the card may be filled again.
        assert_ne!(y.look(S(617), 40 * MIB, 11_000 * MIB, 14_300 * MIB).0, u64::MAX);
        assert_eq!(y.look(S(618), 40 * MIB, 11_000 * MIB, 14_300 * MIB), (u64::MAX, false));
        assert_eq!(y.look(S(700), 90 * MIB, 200 * MIB, 250 * MIB), (0, true), "never below nothing");
    }

    /// What lies outside from the start on is no loss, however much it is.
    #[test]
    fn nothing_gives_way_while_much_of_the_card_is_free() {
        let mut y = Yields::default();
        assert_eq!(y.look(S(0), 736 * MIB, 2_300 * MIB, 15_400 * MIB), (u64::MAX, false));
        assert_eq!(y.look(S(30), 1_500 * MIB, 9_000 * MIB, 15_400 * MIB), (u64::MAX, false));
        assert_eq!(y.look(S(60), 1_500 * MIB, 14_000 * MIB, 15_400 * MIB), (u64::MAX, false), "the same, with a full card");
        assert!(y.look(S(63), 1_600 * MIB, 14_000 * MIB, 15_400 * MIB).1, "that was a loss");
    }

    #[test]
    fn a_card_that_is_half_empty_keeps_them_for_as_long_as_it_likes() {
        assert_eq!(kept_for(4000 * MIB, 8000 * MIB), None);
        assert_eq!(kept_for(4001 * MIB, 8000 * MIB), Some(Duration::from_secs(60 * MINUTES)));
    }

    #[test]
    fn what_was_moved_out_comes_back_only_with_room_to_spare() {
        // As it was in two players' games when it went wrong, and as it should be.
        assert!(!has_room(224 * MIB, 13_499 * MIB, 14_311 * MIB) && !has_room(758 * MIB, 13_213 * MIB, 13_990 * MIB));
        assert!(has_room(224 * MIB, 12_500 * MIB, 14_311 * MIB));
    }

    /// Another program that wants the card's memory, so that Windows moves some of the game's out: `HUSTLER_TEST_FILL_MB` of it, in use the whole time,
    /// for `HUSTLER_TEST_FILL_SECONDS`. To be run beside the game.
    #[test]
    #[ignore = "fills the card beside a running game"]
    fn fills_the_card() {
        const PIECE: u64 = 64 * MIB;
        let asked = |name: &str, or: u64| number(name).unwrap_or(or);
        let Some(gpu) = Gpu::get() else { return };
        let all: Vec<_> = (0..asked("HUSTLER_TEST_FILL_MB", 4096) / 64).map(|_| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, PIECE, D3D12_RESOURCE_FLAG_NONE)).collect();
        println!("{} MiB are taken", all.len() as u64 * PIECE / MIB);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(asked("HUSTLER_TEST_FILL_SECONDS", 60)) {
            // (A little of each is enough for it to be in use.)
            // SAFETY: buffers of this test, long enough for both.
            gpu.run(|list| all.windows(2).for_each(|two| unsafe { list.CopyBufferRegion(&two[1], 0, &two[0], 0, 65536) }));
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
