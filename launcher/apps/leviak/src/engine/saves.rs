//! The player's saved games and the copies kept of them. A copy is made before each start and before anything here
//! changes the saves, whole before it is named, so one cut short is never listed.
//!
//! The rules follow victory-bogdy's launcher (`launcher/src-tauri/src/saves.rs`, GPL-3.0-or-later).

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Copies made by the launcher that are kept; the player's own always are.
const AUTOMATIC_KEPT: usize = 10;
const AUTOMATIC: &str = "auto-";
const OWN: &str = "copy-";

pub struct Places {
    saves: PathBuf,
    library: PathBuf,
}

/// Unix time of the newest file, and the size of all of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measure {
    pub bytes: u64,
    pub newest: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The number in the game's own name for it (`SARC0015`).
    pub number: u32,
    pub measure: Measure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub id: String,
    pub name: String,
    pub automatic: bool,
    pub created: i64,
    pub slots: usize,
}

fn seconds(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |past| past.as_secs() as i64)
}

/// The folders in `path`, by name; links to elsewhere are none of ours.
fn folders(path: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

fn name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The containers below `saves`: `<user>\<service>\<container>`.
fn containers(saves: &Path) -> Vec<PathBuf> {
    folders(saves).iter().flat_map(|user| folders(user)).flat_map(|service| folders(&service)).collect()
}

/// 15 of `SARC0015~f3ad35e1a05a7da0`; none for the profile's and the settings' containers.
fn number(container: &str) -> Option<u32> {
    let digits = container.split_once('~')?.0.strip_prefix("SARC")?;
    if digits.len() == 4 { digits.parse().ok() } else { None }
}

pub fn measure(folder: &Path) -> Measure {
    let mut all = Measure::default();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            let within = measure(&entry.path());
            all = Measure { bytes: all.bytes + within.bytes, newest: all.newest.max(within.newest) };
        } else if let Ok(data) = entry.metadata() {
            all.bytes += data.len();
            all.newest = all.newest.max(data.modified().map_or(0, seconds));
        }
    }
    all
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err(io::Error::other("the saves folder holds a link"));
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Whether `id` is one of this library's, and nothing that leads out of it.
fn known(id: &str) -> bool {
    id.strip_prefix(AUTOMATIC).or_else(|| id.strip_prefix(OWN)).is_some_and(|rest| {
        !rest.is_empty() && rest.len() <= 24 && rest.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-')
    })
}

impl Places {
    /// Of the profile that keeps its saves in `saves`.
    pub fn of(saves: &Path) -> Self {
        let title = super::title_folder(saves);
        Self { saves: title.join("saves"), library: title.join("copies") }
    }

    pub fn library(&self) -> &Path {
        &self.library
    }

    /// The saved games, the newest first.
    pub fn slots(&self) -> Vec<Slot> {
        let mut slots: Vec<Slot> = containers(&self.saves)
            .iter()
            .filter_map(|container| Some(Slot { number: number(&name(container))?, measure: measure(container) }))
            .collect();
        slots.sort_by_key(|slot| std::cmp::Reverse((slot.measure.newest, slot.number)));
        slots
    }

    /// The copies kept, the newest first.
    pub fn copies(&self) -> Vec<Copy> {
        let mut copies: Vec<Copy> = folders(&self.library)
            .iter()
            .filter(|folder| known(&name(folder)))
            .map(|folder| {
                let id = name(folder);
                Copy {
                    name: std::fs::read_to_string(folder.join("name.txt")).unwrap_or_default(),
                    automatic: id.starts_with(AUTOMATIC),
                    created: id.split('-').nth(1).and_then(|at| at.parse().ok()).unwrap_or(0),
                    slots: containers(&folder.join("saves")).iter().filter(|container| number(&name(container)).is_some()).count(),
                    id,
                }
            })
            .collect();
        copies.sort_by(|a, b| (b.created, &b.id).cmp(&(a.created, &a.id)));
        copies
    }

    /// Copies the saves as they are now; none where there is nothing to copy.
    pub fn keep(&self, called: &str, automatic: bool) -> io::Result<Option<String>> {
        if containers(&self.saves).is_empty() {
            return Ok(None);
        }
        let now = seconds(SystemTime::now());
        let prefix = if automatic { AUTOMATIC } else { OWN };
        let id = (0..1000)
            .map(|again| format!("{prefix}{now}-{again}"))
            .find(|id| !self.library.join(id).exists())
            .ok_or(io::ErrorKind::AlreadyExists)?;
        let part = self.library.join(format!("{id}.part"));
        let made = copy_tree(&self.saves, &part.join("saves"))
            .and_then(|()| std::fs::write(part.join("name.txt"), called))
            .and_then(|()| std::fs::rename(&part, self.library.join(&id)));
        if let Err(why) = made {
            let _ = std::fs::remove_dir_all(&part);
            return Err(why);
        }
        if automatic {
            for old in self.copies().iter().filter(|copy| copy.automatic).skip(AUTOMATIC_KEPT) {
                let _ = std::fs::remove_dir_all(self.library.join(&old.id));
            }
        }
        Ok(Some(id))
    }

    /// [`Self::keep`] before a start, unless the newest copy already holds these saves.
    pub fn keep_before_play(&self) -> io::Result<Option<String>> {
        let now = measure(&self.saves);
        let same = self.copies().first().is_some_and(|copy| {
            let kept = measure(&self.library.join(&copy.id).join("saves"));
            // Copying keeps each file's own time.
            kept == now
        });
        if same { Ok(None) } else { self.keep("Before playing", true) }
    }

    /// Puts a copy in the saves' place, which are copied first.
    pub fn restore(&self, id: &str) -> io::Result<()> {
        let from = self.library.join(id).join("saves");
        if !known(id) || !from.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let (next, before) = (self.saves.with_extension("next"), self.saves.with_extension("before"));
        // Left by a restore that was cut short: `before` then holds the only saves there are.
        if before.exists() && !self.saves.exists() {
            std::fs::rename(&before, &self.saves)?;
        }
        for left in [&next, &before] {
            if left.exists() {
                std::fs::remove_dir_all(left)?;
            }
        }
        if let Err(why) = copy_tree(&from, &next) {
            let _ = std::fs::remove_dir_all(&next);
            return Err(why);
        }
        self.keep("Before restoring a copy", true)?;
        let had = self.saves.exists();
        if had {
            std::fs::rename(&self.saves, &before)?;
        }
        if let Err(why) = std::fs::rename(&next, &self.saves) {
            if had {
                let _ = std::fs::rename(&before, &self.saves);
            }
            return Err(why);
        }
        let _ = std::fs::remove_dir_all(&before);
        Ok(())
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        if !known(id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        std::fs::remove_dir_all(self.library.join(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "7952987A/saves/0009000000000001/service";

    fn write(root: &Path, slot: &str, text: &str) {
        let folder = root.join(HOME).join(slot);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("blob"), text).unwrap();
    }

    fn read(root: &Path, slot: &str) -> Option<String> {
        std::fs::read_to_string(root.join(HOME).join(slot).join("blob")).ok()
    }

    #[test]
    fn only_the_storys_containers_are_saved_games() {
        let root = tempfile::tempdir().unwrap();
        for slot in ["SARC0015~aa", "SARC0002~bb", "Player~cc", "SettingsProfileSettings~dd"] {
            write(root.path(), slot, "x");
        }
        let mut numbers: Vec<u32> = Places::of(root.path()).slots().iter().map(|slot| slot.number).collect();
        numbers.sort_unstable();
        assert_eq!(numbers, [2, 15]);
    }

    #[test]
    fn a_restored_copy_takes_the_saves_place_and_they_are_kept() {
        let root = tempfile::tempdir().unwrap();
        let places = Places::of(root.path());
        write(root.path(), "SARC0001~aa", "first");
        let id = places.keep("mine", false).unwrap().unwrap();
        write(root.path(), "SARC0001~aa", "second");
        write(root.path(), "SARC0002~bb", "later");
        places.restore(&id).unwrap();
        assert_eq!((read(root.path(), "SARC0001~aa").as_deref(), read(root.path(), "SARC0002~bb")), (Some("first"), None));
        let copies = places.copies();
        let kept = copies.iter().find(|copy| copy.automatic).expect("the saves before the restore");
        places.restore(&kept.id).unwrap();
        assert_eq!(read(root.path(), "SARC0001~aa").as_deref(), Some("second"));
        assert_eq!(read(root.path(), "SARC0002~bb").as_deref(), Some("later"));
    }

    #[test]
    fn a_start_copies_only_saves_that_changed() {
        let root = tempfile::tempdir().unwrap();
        let places = Places::of(root.path());
        assert_eq!(places.keep_before_play().unwrap(), None, "nothing to copy");
        write(root.path(), "SARC0001~aa", "first");
        assert!(places.keep_before_play().unwrap().is_some());
        assert_eq!(places.keep_before_play().unwrap(), None, "the same saves");
        write(root.path(), "SARC0001~aa", "longer than the first");
        assert!(places.keep_before_play().unwrap().is_some());
    }

    #[test]
    fn old_copies_of_the_launchers_go_and_the_players_stay() {
        let root = tempfile::tempdir().unwrap();
        let places = Places::of(root.path());
        write(root.path(), "SARC0001~aa", "x");
        places.keep("mine", false).unwrap();
        for _ in 0..AUTOMATIC_KEPT + 3 {
            places.keep("auto", true).unwrap();
        }
        let copies = places.copies();
        assert_eq!(copies.iter().filter(|copy| copy.automatic).count(), AUTOMATIC_KEPT);
        assert!(copies.iter().any(|copy| copy.name == "mine"));
    }

    #[test]
    fn an_id_never_leads_out_of_the_library() {
        let root = tempfile::tempdir().unwrap();
        let places = Places::of(root.path());
        for id in ["..", "copy-", "copy-1/../..", "saves", ""] {
            assert!(places.delete(id).is_err() && places.restore(id).is_err(), "{id:?}");
        }
    }
}
