//! No output reports are sent to Sony's controllers here yet.

use leviak_linux::input::report::Output;

pub(crate) fn show(_out: Output) {}

pub(crate) fn start() -> bool {
    tracing::info!("Sony pad: no output reports on this system yet");
    false
}
