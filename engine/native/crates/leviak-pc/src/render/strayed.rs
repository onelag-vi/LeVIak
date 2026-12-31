//! What Windows has moved out of the card's memory (`docs/PC_RENDER.md`, "What Windows moved out comes back").
//!
//! For a moment the programs of a PC want more of the card than it has: Windows puts some of it into ordinary memory, where the card reads it over the
//! bus, and leaves it there when there is room again. Its answer to a program that asks how much it has (DXGI's) counts that as if it still lay on the card.
//! The counters Task Manager reads know better: the PC's memory that this process has in use for the card grows by it.
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows::Win32::Foundation::LUID;
use windows_sys::Win32::System::Performance::*;

use super::card;

/// How often the counters are read.
const EVERY: Duration = Duration::from_secs(3);

/// Less than this is not spoken of: the two answers it is the difference of are not from the same moment.
pub(crate) const WORTH_A_WORD: u64 = 64 << 20;

static BYTES: AtomicU64 = AtomicU64::new(0);
/// The least of the last looks ([`Looks`]).
static LASTING: AtomicU64 = AtomicU64::new(0);

/// Bytes of ours that count as the card's and lie outside, when that was looked at last.
pub(crate) fn bytes() -> u64 {
    BYTES.load(Relaxed)
}

/// The same, but only what was outside each of the last times. The two answers are not from the same moment: whenever a large picture came back onto the
/// card, its bytes counted as moved out for a moment, and textures kept for later gave way for it.
pub(super) fn lasting() -> u64 {
    if super::margin::keeps_some() { LASTING.load(Relaxed) } else { bytes() }
}

/// What the last looks saw.
#[derive(Default)]
struct Looks([u64; 3]);

impl Looks {
    fn least_with(&mut self, now: u64) -> u64 {
        self.0.rotate_left(1);
        self.0[2] = now;
        self.0.into_iter().min().unwrap_or(0)
    }
}

/// Looks at it from now on, on a thread of its own: Windows takes its time with its counters. (Wine has none of them.)
pub(super) fn begin(card: LUID) {
    static BEGUN: Once = Once::new();
    BEGUN.call_once(|| {
        if !crate::panels::on_wine() {
            let _ = std::thread::Builder::new().name("pc-strayed".into()).spawn(move || watch(card));
        }
    });
}

fn watch(luid: LUID) {
    let (mut counter, mut usual, mut looks) = (None, None, Looks::default());
    loop {
        std::thread::sleep(EVERY);
        // (There is no counter until the card has given this process something.)
        if counter.is_none() {
            counter = Counter::of(luid);
        }
        let Some((shared, [_, _, beside])) = counter.as_ref().and_then(Counter::read).zip(card::memory()) else { continue };
        let now = outside(shared, beside, &mut usual);
        BYTES.store(now, Relaxed);
        LASTING.store(looks.least_with(now), Relaxed);
    }
}

/// The counter has `shared`, DXGI `beside`. A little more is always there, for what is none of ours to place: the least there ever was.
fn outside(shared: u64, beside: u64, usual: &mut Option<u64>) -> u64 {
    let more = shared.saturating_sub(beside);
    let least = usual.map_or(more, |u| u.min(more));
    *usual = Some(least);
    more - least
}

/// `\GPU Process Memory(..)\Shared Usage` of this process. Its query is closed with it.
struct Counter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Counter {
    fn of(card: LUID) -> Option<Counter> {
        let path = format!(
            "\\GPU Process Memory(pid_{}_luid_0x{:08X}_0x{:08X}_phys_0)\\Shared Usage\0",
            std::process::id(),
            card.HighPart,
            card.LowPart
        );
        let path: Vec<u16> = path.encode_utf16().collect();
        let mut it = Counter { query: std::ptr::null_mut(), counter: std::ptr::null_mut() };
        // SAFETY: room for both handles, and a text with an end.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut it.query) != 0 {
                return None;
            }
            (PdhAddEnglishCounterW(it.query, path.as_ptr(), 0, &mut it.counter) == 0).then_some(())?;
        }
        it.read().map(|_| it)
    }

    fn read(&self) -> Option<u64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: the query's own counter, and room for the value, asked for as a large integer.
        unsafe {
            let good = PdhCollectQueryData(self.query) == 0
                && PdhGetFormattedCounterValue(self.counter, PDH_FMT_LARGE, std::ptr::null_mut(), &mut value) == 0
                && value.CStatus <= 1;
            good.then(|| value.Anonymous.largeValue.max(0) as u64)
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        if !self.query.is_null() {
            // SAFETY: opened above, and nobody has it any more.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn what_is_always_there_does_not_count() {
        let mut usual = None;
        let seen = [(1748, 1720), (1717, 1689), (2607, 1745), (1773, 1745)].map(|(shared, beside)| outside(shared, beside, &mut usual));
        assert_eq!(seen, [0, 0, 834, 0]);
    }

    #[test]
    fn only_what_stays_outside_is_lost() {
        let mut looks = Looks::default();
        let seen = [0, 700, 0, 64, 128, 96, 96].map(|now| looks.least_with(now));
        assert_eq!(seen, [0, 0, 0, 0, 0, 64, 96]);
    }

    #[test]
    fn windows_knows_what_this_process_has() {
        let Some(gpu) = Gpu::get() else { return };
        // SAFETY: a plain question.
        let luid = unsafe { gpu.device.GetAdapterLuid() };
        let counter = Counter::of(luid).expect("the counter of this process");
        println!("{} MiB of the PC's memory for the card", counter.read().expect("its value") >> 20);
    }
}
