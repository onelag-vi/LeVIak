#![warn(clippy::undocumented_unsafe_blocks)]

pub mod format;
pub mod lines;
pub mod names;
#[cfg_attr(windows, path = "os_windows.rs")]
mod os;
pub mod read;
/// Linux's `perf` and `/proc`.
#[cfg(all(feature = "record", not(windows)))]
pub mod record;
pub mod schema;
pub mod symbols;
pub mod unwind;

pub const EXTENSION: &str = "pvprof";
