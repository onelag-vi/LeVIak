use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

const NANOS: u128 = 1_000_000_000;

fn frequency() -> u128 {
    static FREQUENCY: OnceLock<u128> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: a valid out-pointer.
        unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency.max(1) as u128
    })
}

fn ticks_to_duration(ticks: u128, frequency: u128) -> Duration {
    let nanos = ticks * NANOS / frequency;
    Duration::new((nanos / NANOS) as u64, (nanos % NANOS) as u32)
}

/// The performance counter, which is also the clock Vulkan's calibrated timestamps name on Windows.
pub fn monotonic() -> Duration {
    let mut ticks = 0;
    // SAFETY: a valid out-pointer.
    unsafe { QueryPerformanceCounter(&mut ticks) };
    ticks_to_duration(ticks.max(0) as u128, frequency())
}

/// Windows does not slew the performance counter, so this is [`monotonic`].
pub fn monotonic_raw() -> Duration {
    monotonic()
}

pub fn wall() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// When a wait or sleep ends: never, or at an absolute time on [`monotonic`] or [`wall`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deadline {
    Never,
    Monotonic(Duration),
    Realtime(Duration),
}

impl Deadline {
    /// The time left, zero once it has passed; `None` for [`Deadline::Never`].
    pub(crate) fn left(self) -> Option<Duration> {
        match self {
            Deadline::Never => None,
            Deadline::Monotonic(at) => Some(at.saturating_sub(monotonic())),
            Deadline::Realtime(at) => Some(at.saturating_sub(wall())),
        }
    }
}

/// Sleeps until `deadline`; [`Deadline::Never`] never returns.
pub fn sleep_until(deadline: Deadline) {
    loop {
        let left = deadline.left().unwrap_or(Duration::from_secs(3_600));
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left);
    }
}

pub fn sleep(span: Duration) {
    sleep_until(Deadline::Monotonic(monotonic().saturating_add(span)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_keep_their_precision() {
        assert_eq!(ticks_to_duration(25_000_001, 10_000_000), Duration::new(2, 500_000_100));
        assert_eq!(ticks_to_duration(i64::MAX as u128, 10_000_000).as_secs(), 922_337_203_685);
    }

    #[test]
    fn a_sleep_lasts_at_least_its_span() {
        let start = monotonic();
        sleep(Duration::from_millis(5));
        assert!(monotonic() >= start + Duration::from_millis(5));
    }
}
