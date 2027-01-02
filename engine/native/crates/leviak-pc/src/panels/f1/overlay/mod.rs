//! The menu as pixels: how Darner paints it ([`dmenu`], [`dfont`]), where it lies on the picture, and what is to be painted now.
pub(in crate::panels) mod dfont;
pub(crate) mod dmenu;
mod spanish;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, PoisonError};

/// Paints a panel for a picture of that size: its size, and its pixels (red, green, blue, and how much it covers).
pub(crate) type Painter = Arc<dyn Fn(u32, u32) -> Option<(u32, u32, Vec<[u8; 4]>)> + Send + Sync>;

/// The menu stands along an edge: 1 the left one, 2 the right one.
pub(super) static MENU_DOCK: AtomicU8 = AtomicU8::new(0);
/// Its place in percent of what is free: across in the low byte, down above it.
static MENU_AT: AtomicU32 = AtomicU32::new(50 | 50 << 8);
static PAINTER: Mutex<Option<Painter>> = Mutex::new(None);
/// What is painted is the menu of F10, which has a place of its own ([`docked_at`]).
static DOCKED: AtomicBool = AtomicBool::new(false);
/// Another painter than before was given, or none.
static CHANGED: AtomicU64 = AtomicU64::new(0);

fn painter() -> std::sync::MutexGuard<'static, Option<Painter>> {
    PAINTER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn set_menu_position(x: u8, y: u8) {
    MENU_AT.store(u32::from(x.min(100)) | u32::from(y.min(100)) << 8, Relaxed);
}

pub(crate) fn menu_position() -> (u8, u8) {
    let at = MENU_AT.load(Relaxed);
    (at as u8, (at >> 8) as u8)
}

/// Where a panel of `size` begins on a picture of `output`.
pub(super) fn middle_at(size: (u32, u32), output: (u32, u32)) -> (u32, u32) {
    let free = (output.0.saturating_sub(size.0), output.1.saturating_sub(size.1));
    match MENU_DOCK.load(Relaxed) {
        1 => (0, 0),
        2 => (free.0, 0),
        _ => {
            let (x, y) = menu_position();
            (free.0 * u32::from(x) / 100, free.1 * u32::from(y) / 100)
        }
    }
}

/// Where the menu of F10 begins: along the left edge, unless the player moved it.
pub(super) fn docked_at(size: (u32, u32), output: (u32, u32)) -> (u32, u32) {
    if MENU_DOCK.load(Relaxed) == 0 && menu_position() == (50, 50) { crate::panels::leviak::view::place(size, output) } else { middle_at(size, output) }
}

/// That menu is open, at the left.
pub(super) fn docked() -> bool {
    let open = painter().is_some() && DOCKED.load(Relaxed);
    open && MENU_DOCK.load(Relaxed) != 2 && (menu_position() == (50, 50) || menu_position().0 < 30)
}

/// `new` paints the menu from now on.
pub(crate) fn show_painted(new: Painter) {
    give(new, false);
}

/// The same for the menu of F10.
pub(super) fn show_docked(new: Painter) {
    give(new, true);
}

fn give(new: Painter, docked: bool) {
    let mut now = painter();
    *now = Some(new);
    DOCKED.store(docked, Relaxed);
    drop(now);
    CHANGED.fetch_add(1, Release);
}

/// There is no menu from now on.
pub(crate) fn hide() {
    *painter() = None;
    CHANGED.fetch_add(1, Release);
}

/// A number that is another one whenever there is something else to paint.
pub(crate) fn changed() -> u64 {
    CHANGED.load(Acquire)
}

/// The menu for a picture of that size: where it lies, its size, and its pixels as [`crate::panels::Pane`] has them.
pub(crate) fn painted(output: (u32, u32)) -> Option<crate::panels::Pane> {
    let (paint, docked) = {
        let now = painter();
        (now.clone()?, DOCKED.load(Relaxed))
    };
    let (w, h, pixels) = paint(output.0, output.1)?;
    let at = if docked { docked_at((w, h), output) } else { middle_at((w, h), output) };
    let texel = |[r, g, b, a]: [u8; 4]| {
        let part = |c: u8| (u32::from(c) * u32::from(a) + 127) / 255;
        u32::from(a) << 24 | part(r) << 16 | part(g) << 8 | part(b)
    };
    Some(crate::panels::Pane { at: [at.0, at.1], size: [w, h], texels: pixels.into_iter().map(texel).collect(), glass: docked.then(|| super::leviak_menu::glass([w, h])).flatten(), part_of: None })
}
