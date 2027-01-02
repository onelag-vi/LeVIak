//! Safe start after a crash: whether the last run ended in one, and the gentler settings of one run. They go only as
//! a layer over that one start, as `--set` does, so nothing the player saved changes.
//!
//! The idea follows victory-bogdy's launcher (`launcher/src-tauri/src/safemode.rs`, GPL-3.0-or-later).

use crate::run::record::Last;
use crate::run::report::Outcome;
use crate::settings::Flag;

/// The settings of a safe start: no frame generation, no ray tracing loaded, the title's own upscaler, half
/// texture detail. Mods are left out too ([`Flag::without_mods`]).
pub const SAFE: [(&str, &str); 5] = [
    ("display.frame_generation", "off"),
    ("display.ray_tracing", "off"),
    ("display.load_ray_tracing", "false"),
    ("display.upscaler", "title"),
    ("display.texture_detail", "half"),
];

/// The exit codes of a run ended by the system for an error: 128 + SIGILL, SIGABRT, SIGFPE or SIGSEGV, as the record
/// writes them.
const CRASH_CODES: [i32; 4] = [132, 134, 136, 139];

/// Whether the last run ended in a crash, a lost GPU or an error, rather than a normal exit or a stop.
pub fn crashed(last: &Last) -> bool {
    match last.outcome {
        Outcome::Failed | Outcome::DeviceLost => true,
        Outcome::Killed => CRASH_CODES.contains(&last.exit_code),
        Outcome::Exited | Outcome::Interrupted => false,
    }
}

/// The layers of one safe start.
pub fn flags() -> Vec<Flag> {
    let mut flags: Vec<Flag> = SAFE
        .iter()
        .filter_map(|(key, value)| match Flag::set(&format!("{key}={value}")) {
            Ok(flag) => Some(flag),
            Err(failure) => {
                tracing::warn!("safe start leaves out {key}: {}", failure.message());
                None
            }
        })
        .map(|mut flag| {
            flag.name = "Safe start".to_owned();
            flag
        })
        .collect();
    flags.push(Flag::without_mods());
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_safe_value_is_one_the_settings_take() {
        for (key, value) in SAFE {
            assert!(Flag::set(&format!("{key}={value}")).is_ok(), "{key}={value}");
        }
        assert_eq!(flags().len(), SAFE.len() + 1);
    }

    #[test]
    fn a_crash_is_told_from_an_exit_or_a_stop() {
        let last = |outcome, exit_code| Last { started: String::new(), profile: None, exit_code, outcome, cause: None, log: Default::default(), engine: String::new() };
        assert!(!crashed(&last(Outcome::Exited, 0)));
        assert!(!crashed(&last(Outcome::Interrupted, 143)));
        assert!(!crashed(&last(Outcome::Killed, 137)), "stopped from the launcher");
        assert!(crashed(&last(Outcome::Killed, 134)));
        assert!(crashed(&last(Outcome::Killed, 139)));
        assert!(crashed(&last(Outcome::Failed, 1)));
        assert!(crashed(&last(Outcome::DeviceLost, 1)));
    }
}
