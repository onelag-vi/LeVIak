//! The Windows side of `leviak-linux`. A module here keeps the name and signatures of its Linux
//! counterpart, so that callers can pick one by target.
#![cfg(windows)]
#![warn(clippy::undocumented_unsafe_blocks)]

pub mod clock;
pub mod com;
pub mod cpu;
pub mod crash;
pub mod dl;
pub mod drm;
pub mod fault;
pub mod fs;
pub mod futex;
pub mod input;
pub mod launch;
pub mod mem;
pub mod sys;
pub mod thread;
pub mod title;
pub mod usage;
/// Objects are one word each, slept on with [`futex`]: the Linux crate's own file.
#[path = "../../leviak-linux/src/wait.rs"]
pub mod wait;
/// Nothing in it is of one system: the Linux crate's own file.
#[path = "../../leviak-linux/src/work_pool.rs"]
pub mod work_pool;
