//! LeVIak's loading picture for the windows that come before the game: the same drawing the game's own window has
//! (`native/crates/leviak-pc/src/panels/leviak`), taken from there so that there is one of it.
#![allow(dead_code, clippy::all, reason = "one drawing for two programs: each uses its part")]
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/art.rs"]
mod art;
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/font.rs"]
mod font;
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/scene.rs"]
pub(crate) mod scene;
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/splash.rs"]
pub(crate) mod splash;
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/theme.rs"]
pub(crate) mod theme;
#[path = "../../../../native/crates/leviak-pc/src/panels/leviak/vector.rs"]
mod vector;

/// As in the game's own panels.
pub(crate) const VERSION: &str = "0.2.3";

/// Pixels of a drawn scene.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}
