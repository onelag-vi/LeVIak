//! How loud the game is in Windows' volume mixer (`game_volume`), and its silence while another window is in front (`mute_unfocused`).
//!
//! Both are the program's own session at the output Windows names, whoever plays through it. With both rows at their defaults nothing runs and the
//! session is not touched. Windows keeps a session's volume for the next start, so what a run set and could not take back is taken back by the next.
//!
//! From VIctory Bogdy 3.2 (`session_volume.rs`, GPL-3.0-or-later).
use std::sync::{Mutex, Once};
use std::time::Duration;

use windows::Win32::Media::Audio::{IAudioSessionManager, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Wanted {
    /// 0 to 1; `None` leaves the mixer's own.
    volume: Option<f32>,
    mute_away: bool,
}

static WANTED: Mutex<Wanted> = Mutex::new(Wanted { volume: None, mute_away: false });

fn wanted() -> std::sync::MutexGuard<'static, Wanted> {
    WANTED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn set_volume(volume: Option<f32>) {
    wanted().volume = volume.map(|v| v.clamp(0.0, 1.0));
    start();
}

pub(crate) fn set_mute_away(on: bool) {
    wanted().mute_away = on;
    start();
}

/// What the watcher last wrote: the volume, and the mute. `None`: nothing of ours is in the session.
type Set = (Option<f32>, Option<bool>);

/// What to write to the session: the volume and the mute, each only when it differs from what was
/// last written. A volume or mute never asked for is left alone; one taken back is restored.
fn writes(want: Wanted, focused: bool, set: Set) -> Set {
    let volume = want.volume.or(set.0.map(|_| 1.0)).filter(|v| Some(*v) != set.0);
    let mute = want.mute_away && !focused;
    let mute = Some(mute).filter(|&m| (want.mute_away || set.1.is_some()) && Some(m) != set.1);
    (volume, mute)
}

/// `set` once `done` was written: what was given back is the player's again and is not written any more.
fn after(want: Wanted, set: Set, done: Set) -> Set {
    let keep = |asked: bool| asked.then_some(());
    (
        keep(want.volume.is_some() || done.0.is_none()).and(done.0.or(set.0)),
        keep(want.mute_away || done.1.is_none()).and(done.1.or(set.1)),
    )
}

/// `set` with what is asked for written again, as the default output can have changed. What only waits
/// to be given back stays as it is.
fn again(want: Wanted, set: Set) -> Set {
    (
        if want.volume.is_some() { set.0.map(|_| -1.0) } else { set.0 },
        if want.mute_away { set.1.map(|m| !m) } else { set.1 },
    )
}

/// In the user's temporary folder: Windows keeps a session's volume and mute for the next start, so what a run
/// wrote and did not take back (closed or killed while muted) is given back by the next one, though
/// the rows may be at their defaults by then.
const MARK: &str = "audio-session-touched";

/// Windows keeps the volume by the program's path: one mark for each installation.
fn mark_name(exe: &str) -> String {
    let hash = exe.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{MARK}-{hash:016x}")
}

#[cfg(test)]
#[test]
fn should_mark_each_installation_on_its_own() {
    assert_eq!(mark_name("C:\\A\\leviak-engine.exe"), mark_name("c:\\a\\VICTORY-AMD.exe"));
    assert_ne!(mark_name("C:\\A\\leviak-engine.exe"), mark_name("C:\\B\\leviak-engine.exe"));
}

fn mark() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(std::env::temp_dir().join("LeVIak").join(mark_name(&exe.to_string_lossy())))
}

/// What of `set` Windows would keep past this run: a volume of ours, a mute.
fn held(set: Set) -> (bool, bool) {
    (set.0.is_some_and(|v| v != 1.0), set.1 == Some(true))
}

fn mark_text(held: (bool, bool)) -> &'static str {
    match held {
        (true, true) => "volume mute",
        (true, false) => "volume",
        (false, true) => "mute",
        (false, false) => "",
    }
}

/// What an earlier run left, as if this one had written it.
fn left(mark: &str) -> Set {
    (mark.contains("volume").then_some(-1.0), mark.contains("mute").then_some(true))
}

fn write_mark(held: (bool, bool)) {
    let Some(path) = mark() else { return };
    if held == (false, false) {
        let _ = std::fs::remove_file(path);
    } else {
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, mark_text(held));
    }
}

/// Starts the watcher at the first row that asks for something, or to give back what an earlier run left.
fn start() {
    static STARTED: Once = Once::new();
    if cfg!(test) || (*wanted() == Wanted::default() && !mark().is_some_and(|p| p.exists())) {
        return;
    }
    STARTED.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("pc-volume".into()).spawn(watch) {
            tracing::warn!("audio: the game's volume is not set ({e})");
        }
    });
}

/// The process's session on the default output as it is now.
fn session() -> windows::core::Result<ISimpleAudioVolume> {
    // SAFETY: COM is initialized on this thread; every interface is owned by its wrapper.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let manager: IAudioSessionManager = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
        manager.GetSimpleAudioVolume(None, 0)
    }
}

fn watch() {
    // SAFETY: once, on this thread, which never leaves the apartment.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        tracing::warn!("audio: no COM: the game's volume is not set");
        return;
    }
    let mut set = left(&mark().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default());
    let mut marked = held(set);
    let mut round = 0u32;
    loop {
        round = round.wrapping_add(1);
        let want = *wanted();
        // The default output can change: written again about every two seconds.
        if round.is_multiple_of(8) {
            set = again(want, set);
        }
        let (volume, mute) = writes(want, super::window::in_front(), set);
        if (volume.is_some() || mute.is_some())
            && let Ok(session) = session()
        {
            // Before the write: a run killed in between leaves the mark, not a silent game.
            let next = held((volume.or(set.0), mute.or(set.1)));
            let both = (marked.0 || next.0, marked.1 || next.1);
            if both != marked {
                write_mark(both);
                marked = both;
            }
            // SAFETY: a live session volume; no event context.
            let done = unsafe {
                (
                    volume.filter(|&v| session.SetMasterVolume(v, std::ptr::null()).is_ok()),
                    mute.filter(|&m| session.SetMute(m, std::ptr::null()).is_ok()),
                )
            };
            set = after(want, set, done);
            if held(set) != marked {
                marked = held(set);
                write_mark(marked);
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Wanted = Wanted { volume: None, mute_away: false };
    const MUTE: Wanted = Wanted { volume: None, mute_away: true };

    /// Rounds of the watcher over a mixer: what it wrote, and what is `set` in the end.
    fn run(want: Wanted, focused: bool, mut set: Set, rounds: u32) -> (Vec<Set>, Set) {
        let mut wrote = Vec::new();
        for round in 1..=rounds {
            if round % 8 == 0 {
                set = again(want, set);
            }
            let now = writes(want, focused, set);
            if now != (None, None) {
                wrote.push(now);
                set = after(want, set, now);
            }
        }
        (wrote, set)
    }

    #[test]
    fn should_touch_only_what_was_asked_and_give_it_back() {
        assert_eq!(writes(NONE, false, (None, None)), (None, None));
        let half = Wanted { volume: Some(0.5), mute_away: true };
        assert_eq!(writes(half, true, (None, None)), (Some(0.5), Some(false)));
        assert_eq!(writes(half, false, (Some(0.5), Some(false))), (None, Some(true)));
        assert_eq!(writes(NONE, false, (Some(0.5), Some(true))), (Some(1.0), Some(false)));
    }

    #[test]
    fn should_never_write_a_volume_when_only_the_mute_is_asked_for() {
        // Muted in the background, closed, started again: the player's own volume in the mixer stays his.
        let (_, set) = run(MUTE, false, (None, None), 40);
        assert_eq!(held(set), (false, true));
        let (wrote, _) = run(MUTE, true, left(mark_text(held(set))), 40);
        assert!(wrote.iter().all(|w| w.0.is_none()), "{wrote:?}");
        assert_eq!(wrote[0], (None, Some(false)));
    }

    #[test]
    fn should_give_back_once_what_a_killed_run_left_though_the_rows_are_at_their_defaults() {
        for rounds in [1, 40] {
            let (wrote, set) = run(NONE, true, left("mute"), rounds);
            assert_eq!(wrote, [(None, Some(false))], "the silence goes, and is not touched again");
            assert_eq!((set, held(set)), ((None, None), (false, false)));
            let (wrote, set) = run(NONE, false, left("volume mute"), rounds);
            assert_eq!((wrote, set), (vec![(Some(1.0), Some(false))], (None, None)));
        }
        assert_eq!(left(""), (None, None));
    }
}
