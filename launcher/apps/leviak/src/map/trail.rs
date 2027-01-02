//! The way driven and walked in each session: a point now and then while the title runs, kept in a file of its own for the Map page,
//! which also finds by it where a photo was taken.

use std::io::Write;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"LVTRAIL1";
const HEAD: usize = 16;
const POINT: usize = 12;
/// Sessions kept.
const KEPT: usize = 50;
/// A point closer to the one before than this, in metres, is not kept.
const APART: f32 = 4.0;
/// Faster than this, in metres a second, the player was put there: the way breaks.
const FASTEST: f32 = 150.0;
/// Shorter than this, in metres, a session's way is not worth a row.
const SHORTEST: f64 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Seconds since the session began.
    pub at: u32,
    pub place: [f32; 2],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trail {
    /// Unix time the session began.
    pub started: i64,
    pub points: Vec<Point>,
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn jumped(a: &Point, b: &Point) -> bool {
    distance(a.place, b.place) > FASTEST * (b.at.saturating_sub(a.at).max(1)) as f32
}

impl Trail {
    /// The stretches without a break.
    pub fn stretches(&self) -> Vec<Vec<[f32; 2]>> {
        self.points.chunk_by(|a, b| !jumped(a, b)).filter(|part| part.iter().any(|point| distance(part[0].place, point.place) >= APART)).map(|part| part.iter().map(|point| point.place).collect()).collect()
    }

    pub fn metres(&self) -> f64 {
        self.points.windows(2).filter(|pair| !jumped(&pair[0], &pair[1])).map(|pair| f64::from(distance(pair[0].place, pair[1].place))).fold(0.0, |all, part| all + part)
    }

    pub fn seconds(&self) -> u32 {
        self.points.last().map_or(0, |last| last.at)
    }

    /// Where the player was at the unix time `when`, by the nearest point in time; none outside the session.
    pub fn place_at(&self, when: i64) -> Option<[f32; 2]> {
        let at = when - self.started;
        // A player who stands still for long leaves no points, and is where the last one is.
        if at < 0 || at > i64::from(self.seconds()) + 120 {
            return None;
        }
        let after = self.points.partition_point(|point| i64::from(point.at) <= at);
        after.checked_sub(1).or(Some(0)).and_then(|i| self.points.get(i)).map(|point| point.place)
    }

    pub fn read(path: &Path) -> std::io::Result<Self> {
        let data = std::fs::read(path)?;
        let wrong = || std::io::Error::from(std::io::ErrorKind::InvalidData);
        let (head, points) = data.split_at_checked(HEAD).ok_or_else(wrong)?;
        if &head[..8] != MAGIC {
            return Err(wrong());
        }
        let started = i64::from_le_bytes(head[8..].try_into().map_err(|_| wrong())?);
        let word = |point: &[u8], i: usize| u32::from_le_bytes([point[4 * i], point[4 * i + 1], point[4 * i + 2], point[4 * i + 3]]);
        // What a crash left half written at the end is no point.
        let points = points.chunks_exact(POINT)
            .map(|point| Point { at: word(point, 0), place: [f32::from_bits(word(point, 1)), f32::from_bits(word(point, 2))] })
            .filter(|point| point.place.iter().all(|v| v.is_finite()))
            .collect();
        Ok(Self { started, points })
    }
}

pub fn folder() -> PathBuf {
    leviak_core::paths::state_home().join("trails")
}

/// The trails kept in `folder`, the newest first.
fn files(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<(i64, PathBuf)> = std::fs::read_dir(folder).into_iter().flatten().flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "trail"))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.parse().ok()?, path)))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|(_, path)| path).collect()
}

/// The newest trail in `folder` and how long its file is.
pub fn newest(folder: &Path) -> Option<(PathBuf, u64)> {
    let path = files(folder).into_iter().next()?;
    let length = path.metadata().ok()?.len();
    Some((path, length))
}

/// The sessions kept in `folder` that went somewhere, the newest first.
pub fn history(folder: &Path) -> Vec<Trail> {
    files(folder).iter().filter_map(|path| Trail::read(path).ok()).filter(|trail| trail.metres() >= SHORTEST).collect()
}

/// Writes one session's trail as it goes.
pub struct Recorder {
    path: PathBuf,
    started: i64,
    file: Option<std::fs::File>,
    last: Option<Point>,
    /// Where the player was the last time, kept or not.
    seen: Option<Point>,
}

impl Recorder {
    pub fn new(folder: &Path, started: i64) -> Self {
        for old in files(folder).iter().skip(KEPT - 1) {
            let _ = std::fs::remove_file(old);
        }
        Self { path: folder.join(format!("{started}.trail")), started, file: None, last: None, seen: None }
    }

    /// The player is at `place`, `at` seconds after the start.
    pub fn add(&mut self, at: u32, place: [f32; 2]) -> std::io::Result<()> {
        if !place.iter().all(|v| v.is_finite()) {
            return Ok(());
        }
        let (now, before) = (Point { at, place }, self.seen);
        self.seen = Some(now);
        if self.last.is_some_and(|last| distance(last.place, place) < APART) {
            return Ok(());
        }
        // After standing still the way goes on from when it did, so that being put elsewhere does not look like a slow ride there.
        let stood = before.filter(|before| self.last.is_some_and(|last| last.at < before.at) && jumped(before, &now));
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                if let Some(folder) = self.path.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                let mut file = std::fs::File::create(&self.path)?;
                file.write_all(&[MAGIC.as_slice(), &self.started.to_le_bytes()].concat())?;
                self.file.insert(file)
            }
        };
        // One write, so that the page never reads half of one.
        let points: Vec<u8> = stood.into_iter().chain([now]).flat_map(|point| [point.at.to_le_bytes(), point.place[0].to_le_bytes(), point.place[1].to_le_bytes()].concat()).collect();
        file.write_all(&points)?;
        self.last = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(points: &[(u32, f32, f32)]) -> Trail {
        Trail { started: 1_000, points: points.iter().map(|&(at, x, y)| Point { at, place: [x, y] }).collect() }
    }

    #[test]
    fn a_session_is_written_as_it_goes_and_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let mut recorder = Recorder::new(folder.path(), 1_000);
        for (at, x) in [(0, 0.0), (1, 1.0), (2, 2.0), (3, 30.0), (4, 330.0), (5, f32::NAN)] {
            recorder.add(at, [x, 5.0]).unwrap();
        }
        let path = folder.path().join("1000.trail");
        let read = Trail::read(&path).unwrap();
        assert_eq!(read, trail(&[(0, 0.0, 5.0), (3, 30.0, 5.0), (4, 330.0, 5.0)]));
        // Put elsewhere after standing for long: the way breaks there.
        let mut recorder = Recorder::new(folder.path(), 3_000);
        for (at, x) in (0..400).map(|at| (at, 1.0)).chain([(400, 710.0), (401, 730.0)]) {
            recorder.add(at, [x, 5.0]).unwrap();
        }
        let stood = Trail::read(&folder.path().join("3000.trail")).unwrap();
        assert_eq!((stood.points.len(), stood.metres(), stood.stretches().len()), (4, 20.0, 1));
        // A crash in the middle of a point.
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&[1, 2, 3, 4, 5]).unwrap();
        assert_eq!(Trail::read(&path).unwrap(), read);
        std::fs::write(&path, b"something else entirely").unwrap();
        assert!(Trail::read(&path).is_err());
    }

    #[test]
    fn a_way_breaks_where_the_player_was_put_elsewhere() {
        let trail = trail(&[(0, 0.0, 0.0), (1, 30.0, 0.0), (2, 60.0, 0.0), (3, 5000.0, 0.0), (4, 5040.0, 0.0), (400, 9000.0, 0.0)]);
        assert_eq!(trail.metres(), 60.0 + 40.0 + 3960.0);
        let parts = trail.stretches();
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [3, 3]);
        assert_eq!(trail.seconds(), 400);
    }

    #[test]
    fn a_photo_is_where_the_player_last_was() {
        let trail = trail(&[(10, 1.0, 0.0), (20, 2.0, 0.0), (300, 3.0, 0.0)]);
        let at = |seconds: i64| trail.place_at(1_000 + seconds).map(|place| place[0]);
        assert_eq!([-1, 0, 10, 19, 20, 299, 300, 400, 421].map(at), [None, Some(1.0), Some(1.0), Some(1.0), Some(2.0), Some(2.0), Some(3.0), Some(3.0), None]);
        assert_eq!(Trail::default().place_at(0), None);
    }

    #[test]
    fn only_the_newest_sessions_that_went_somewhere_are_listed() {
        let folder = tempfile::tempdir().unwrap();
        for started in 1..=i64::try_from(KEPT).unwrap() + 3 {
            let mut recorder = Recorder::new(folder.path(), started);
            recorder.add(0, [0.0, 0.0]).unwrap();
            recorder.add(5, [if started % 2 == 0 { 300.0 } else { 50.0 }, 0.0]).unwrap();
        }
        std::fs::write(folder.path().join("notes.txt"), "x").unwrap();
        assert_eq!(files(folder.path()).len(), KEPT);
        let all = history(folder.path());
        assert_eq!((all.len(), all[0].started), (KEPT / 2, 52));
    }
}
