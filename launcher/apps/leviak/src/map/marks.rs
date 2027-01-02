//! What the player keeps on the Map page: the marks they made, which of the places they have been to, and what the page shows.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The signs a mark can have, by the names the window draws them under. The first is a new mark's.
pub const SIGNS: [&str; 8] = ["pin", "home", "car", "wrench", "flag", "sun", "fish", "heart"];
/// Shown until the player picks others.
const FIRST: [&str; 6] = ["safehouses", "gun-stores", "mod-shops", "pay-n-spray", "garages", "gas-stations"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub sign: String,
    pub at: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub marks: Vec<Mark>,
    /// Places the player has been to, by their keys.
    pub found: BTreeSet<String>,
    /// Whether the map is seen from right above, without its buildings standing up.
    pub flat: bool,
    pub show_marks: bool,
    pub show_photos: bool,
    pub show_trail: bool,
    pub show_places: bool,
    /// The categories of places shown, by their keys.
    pub categories: BTreeSet<String>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            marks: Vec::new(),
            found: BTreeSet::new(),
            flat: false,
            show_marks: true,
            show_photos: true,
            show_trail: true,
            show_places: true,
            categories: FIRST.map(str::to_owned).into(),
        }
    }
}

pub fn file() -> PathBuf {
    leviak_core::paths::state_home().join("map.json")
}

/// Where the game reads what `path` keeps.
pub fn for_the_game(path: &Path) -> PathBuf {
    path.with_extension("txt")
}

impl Kept {
    /// What `path` keeps. A file that cannot be read is put aside rather than written over.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read(path) else { return Self::default() };
        serde_json::from_slice(&text).unwrap_or_else(|why| {
            tracing::warn!("{}: {why}", path.display());
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            Self::default()
        })
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(new, path)?;
        self.tell(&for_the_game(path))
    }

    /// Writes what the map in the game's own menu shows: how it is seen (`V`), and a line for each kind (`K`), place the player has been to (`F`) and mark (`M`, where it is,
    /// its sign and its name). `panels/map` of the engine reads it whenever that map is opened.
    pub fn tell(&self, path: &Path) -> std::io::Result<()> {
        use std::fmt::Write;
        let mut text = String::new();
        if self.flat {
            text.push_str("V\tflat\n");
        }
        for key in self.categories.iter().filter(|_| self.show_places) {
            let _ = writeln!(text, "K\t{key}");
        }
        for key in &self.found {
            let _ = writeln!(text, "F\t{key}");
        }
        for Mark { name, sign, at: [x, y], .. } in self.marks.iter().filter(|_| self.show_marks) {
            let _ = writeln!(text, "M\t{x}\t{y}\t{sign}\t{}", name.replace(['\t', '\r', '\n'], " "));
        }
        let new = path.with_extension("txt.new");
        std::fs::write(&new, text)?;
        std::fs::rename(new, path)
    }

    pub fn mark(&self, id: u32) -> Option<&Mark> {
        self.marks.iter().find(|mark| mark.id == id)
    }

    /// Puts `mark` in the place of the one with its id, or with a new id among the others where that is 0; gives its id.
    pub fn put(&mut self, mut mark: Mark) -> u32 {
        match self.marks.iter_mut().find(|other| other.id == mark.id && mark.id != 0) {
            Some(other) => *other = mark.clone(),
            None => {
                mark.id = self.marks.iter().map(|mark| mark.id).max().unwrap_or(0) + 1;
                self.marks.push(mark.clone());
            }
        }
        mark.id
    }

    pub fn remove(&mut self, id: u32) {
        self.marks.retain(|mark| mark.id != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: u32, name: &str) -> Mark {
        Mark { id, name: name.into(), note: String::new(), sign: SIGNS[0].into(), at: [1.5, -2.0] }
    }

    #[test]
    fn marks_are_kept_changed_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state").join("map.json");
        let mut kept = Kept::load(&path);
        assert_eq!(kept, Kept::default());
        assert_eq!([kept.put(mark(0, "one")), kept.put(mark(0, "two"))], [1, 2]);
        assert_eq!(kept.put(Mark { note: "by the pier".into(), ..mark(1, "first") }), 1);
        kept.show_photos = false;
        kept.found.insert("meteorites@1,2".into());
        kept.save(&path).unwrap();
        let mut read = Kept::load(&path);
        assert_eq!(read, kept);
        assert_eq!(read.mark(1).map(|mark| (mark.name.as_str(), mark.note.as_str())), Some(("first", "by the pier")));
        read.remove(1);
        assert_eq!(read.marks, [mark(2, "two")]);
    }

    #[test]
    fn the_game_is_told_what_is_shown() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("map.json");
        let mut kept = Kept { categories: ["a".to_owned(), "b".to_owned()].into(), ..Kept::default() };
        kept.found.insert("a@1,2".into());
        kept.put(mark(0, "my\thouse"));
        kept.save(&path).unwrap();
        let told = || std::fs::read_to_string(for_the_game(&path)).unwrap();
        assert_eq!(told(), "K\ta\nK\tb\nF\ta@1,2\nM\t1.5\t-2\tpin\tmy house\n");
        (kept.show_places, kept.show_marks, kept.flat) = (false, false, true);
        kept.save(&path).unwrap();
        assert_eq!(told(), "V\tflat\nF\ta@1,2\n");
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("map.json");
        std::fs::write(&path, "{\"marks\": [").unwrap();
        assert_eq!(Kept::load(&path), Kept::default());
        assert!(!path.exists() && folder.path().join("map.json.bad").exists());
        std::fs::write(&path, "{\"show_trail\": false, \"later\": 3}").unwrap();
        assert!(!Kept::load(&path).show_trail);
    }
}
