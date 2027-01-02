//! How each play session ran: its frame rate and slow moments, read from the engine's own log when the title ends, and
//! kept so that one session can be told from the one before.
//!
//! What counts as played follows victory-bogdy's launcher (`launcher/src-tauri/src/perf.rs`, GPL-3.0-or-later).

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Below this many draws a frame the engine shows a menu or a loading screen.
const PLAYED_DRAWS: f64 = 500.0;
/// A frame this long is a stutter the player feels.
const LONG_MS: f64 = 100.0;
/// A change of frame rate below this share is the same: two runs of one scene differ as much.
const SAME: f64 = 0.03;
const KEPT: usize = 200;
const LONGEST_LINE: u64 = 64 << 10;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Unix time it started.
    pub started: i64,
    pub profile: Option<String>,
    pub minutes: f64,
    /// The median of the played stretches, in real frames a second.
    pub fps: f64,
    /// What nine stretches of ten stay above.
    pub low: Option<f64>,
    /// Five-second stretches of play with a frame over [`LONG_MS`].
    pub long: u32,
    /// The settings that weigh the most, in the engine's words.
    pub setup: Vec<(String, String)>,
    /// This launcher's version, the name of the level the settings stood at, and the PC: empty in sessions kept before
    /// the launcher told them. They take no part in comparing.
    pub version: String,
    pub level: String,
    pub pc: super::machine::Machine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Better,
    Same,
    Worse,
}

/// The number that ends right before `suffix`.
fn before(line: &str, suffix: &str) -> Option<f64> {
    let head = line[..line.find(suffix)?].trim_end();
    let start = head.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |at| at + 1);
    head[start..].parse().ok()
}

fn after(line: &str, prefix: &str) -> Option<f64> {
    let rest = &line[line.find(prefix)? + prefix.len()..];
    rest[..rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len())].parse().ok()
}

/// Reads the engine's five-second lines, of which there are two: `40.8 fps, 24.5 ms a frame, the longest 33.5 ms …`, then
/// `40.8 fps, 24.5 ms/frame, 5951 draws/frame`.
#[derive(Default)]
struct Reader {
    played: Vec<f64>,
    long: u32,
    waiting: u32,
}

impl Reader {
    fn line(&mut self, line: &str) {
        if let Some(longest) = after(line, " ms a frame, the longest ") {
            self.waiting = u32::from(longest > LONG_MS);
        } else if let (Some(fps), Some(draws)) = (before(line, " fps, "), before(line, " draws/frame")) {
            // The long frames of a loading screen are its own.
            let long = std::mem::take(&mut self.waiting);
            if draws >= PLAYED_DRAWS && fps > 0.0 {
                self.played.push(fps);
                self.long += long;
            }
        }
    }

    fn finish(mut self) -> Option<(f64, Option<f64>, u32, f64)> {
        self.played.sort_by(f64::total_cmp);
        let count = self.played.len();
        let median = *self.played.get(count / 2)?;
        let low = (count >= 10).then(|| self.played[count / 10]);
        Some((median, low, self.long, count as f64 * 5.0 / 60.0))
    }
}

/// The session `log` tells of; none for one that never got to the world.
pub fn read(log: &Path) -> std::io::Result<Option<Session>> {
    let mut input = BufReader::with_capacity(256 << 10, std::fs::File::open(log)?);
    let (mut reader, mut line, mut whole) = (Reader::default(), Vec::new(), true);
    loop {
        line.clear();
        if input.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        // The rest of a line cut for its length is not a line.
        let start = std::mem::replace(&mut whole, line.last() == Some(&b'\n'));
        if start {
            reader.line(&crate::logging::line(String::from_utf8_lossy(&line).trim_end()).text);
        }
    }
    Ok(reader.finish().map(|(fps, low, long, minutes)| Session { fps, low, long, minutes, ..Session::default() }))
}

fn file() -> PathBuf {
    leviak_core::paths::state_home().join("sessions.json")
}

/// Every session kept, the newest first.
pub fn history() -> Vec<Session> {
    std::fs::read(file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn keep(session: Session) -> std::io::Result<()> {
    let mut all = history();
    all.insert(0, session);
    all.truncate(KEPT);
    let path = file();
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::to_vec_pretty(&all)?)?;
    std::fs::rename(new, path)
}

/// How `now` ran against `last`; none where they were set up apart, as the settings then say why.
pub fn against(now: &Session, last: &Session) -> Option<Verdict> {
    if now.setup != last.setup || last.fps <= 0.0 {
        return None;
    }
    let change = (now.fps - last.fps) / last.fps;
    Some(if change > SAME {
        Verdict::Better
    } else if change < -SAME {
        Verdict::Worse
    } else {
        Verdict::Same
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stretch(fps: f64, draws: u32) -> String {
        format!("2026-12-22T02:12:10.0Z  INFO leviak_gpu::host: {fps:.1} fps, 25.5 ms/frame (0.1 ms preparing), {draws} draws/frame; dropped\n")
    }

    fn read_text(text: &str) -> Option<Session> {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("run.log");
        std::fs::write(&log, text).unwrap();
        read(&log).unwrap()
    }

    #[test]
    fn menus_and_loading_do_not_count_as_played() {
        let mut text = stretch(60.0, 11).repeat(50);
        assert_eq!(read_text(&text), None);
        text += &stretch(40.0, 5900).repeat(9);
        text += &stretch(20.0, 6100);
        let session = read_text(&text).unwrap();
        assert_eq!((session.fps, session.low, session.long), (40.0, Some(40.0), 0));
        assert!((session.minutes - 50.0 / 60.0).abs() < 1e-9);
    }

    #[test]
    fn long_frames_count_only_while_playing() {
        let longest = |ms: f64| format!("2026-12-29T16:10:42.5Z  INFO leviak_pc::render::frames: 39.4 fps, 25.4 ms a frame, the longest {ms:.1} ms, 2 long; 67 fps with generated ones\n");
        let text = [longest(463.4), stretch(12.0, 40), longest(130.0), stretch(38.0, 6000), longest(70.0), stretch(38.0, 6000)].concat();
        assert_eq!(read_text(&text).unwrap().long, 1);
    }

    #[test]
    fn a_session_kept_by_an_older_launcher_still_reads_and_compares() {
        let old: Session = serde_json::from_str(r#"{"started":1,"profile":null,"minutes":9.5,"fps":40.0,"low":31.0,"long":3,"setup":[["rt_preset","full"]]}"#).unwrap();
        assert_eq!((old.version.as_str(), &old.pc), ("", &crate::engine::machine::Machine::default()));
        let new = Session { version: "0.4".into(), level: "Ultra".into(), ..old.clone() };
        assert_eq!(against(&new, &old), Some(Verdict::Same));
    }

    #[test]
    fn sessions_are_compared_only_on_the_same_settings() {
        let session = |fps: f64, mode: &str| Session { fps, setup: vec![("upscaler_mode".into(), mode.into())], ..Session::default() };
        assert_eq!(against(&session(41.0, "quality"), &session(40.0, "quality")), Some(Verdict::Same));
        assert_eq!(against(&session(50.0, "quality"), &session(40.0, "quality")), Some(Verdict::Better));
        assert_eq!(against(&session(30.0, "quality"), &session(40.0, "quality")), Some(Verdict::Worse));
        assert_eq!(against(&session(50.0, "performance"), &session(40.0, "quality")), None);
    }
}
