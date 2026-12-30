//! What LeVIak's stand-in for the title's hang watchdog goes by: the title's frames, and whether
//! the driver is building shaders meanwhile.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
/// Milliseconds since [`START`] of the last frame; 0 before the first.
static FRAME_MS: AtomicU64 = AtomicU64::new(0);
/// Calls into the driver that build shaders or pipelines, under way now.
static BUILDING: AtomicUsize = AtomicUsize::new(0);
/// Milliseconds since [`START`] when the last of those ended.
static BUILT_MS: AtomicU64 = AtomicU64::new(0);

/// Milliseconds since the first call.
pub fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A frame was presented: the heartbeat ours watches.
pub fn frame() {
    FRAME_MS.store(now_ms().max(1), Ordering::Relaxed);
}

/// The driver builds a shader or pipeline until this is dropped. AMD's Windows driver can take minutes over the
/// ones ray tracing brings, and the title's threads wait on its lock to record draws meanwhile: no frame comes,
/// though nothing hangs.
#[must_use]
pub fn building() -> Building {
    BUILDING.fetch_add(1, Ordering::Relaxed);
    Building(())
}

pub struct Building(());

impl Drop for Building {
    fn drop(&mut self) {
        BUILT_MS.store(now_ms(), Ordering::Relaxed);
        BUILDING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The last frame, 0 before the first, whether the driver builds now, and when it last ended doing
/// so: the times as [`now_ms`].
pub fn seen() -> (u64, bool, u64) {
    (FRAME_MS.load(Ordering::Relaxed), BUILDING.load(Ordering::Relaxed) > 0, BUILT_MS.load(Ordering::Relaxed))
}
