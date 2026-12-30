//! The engine's mods: Windows libraries (`.dll`, `.asi`) in the mods folder, each loaded with the title. One turned off
//! keeps its place under another ending, which the engine does not load.

use std::io;
use std::path::{Path, PathBuf};

const OFF: &str = ".off";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mod {
    pub name: String,
    pub path: PathBuf,
    pub on: bool,
}

fn library(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".dll") || name.ends_with(".asi")
}

/// The mods in `folder`, by name.
pub fn list(folder: &Path) -> Vec<Mod> {
    let mut mods: Vec<Mod> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let name = file.strip_suffix(OFF).unwrap_or(&file);
            library(name).then(|| Mod { name: name.to_owned(), path: entry.path(), on: name.len() == file.len() })
        })
        .collect();
    mods.sort_by_key(|one| one.name.to_lowercase());
    mods
}

/// Turns one mod on or off.
pub fn set(folder: &Path, name: &str, on: bool) -> io::Result<()> {
    let (off, live) = (folder.join(format!("{name}{OFF}")), folder.join(name));
    let (from, to) = if on { (off, live) } else { (live, off) };
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

/// Copies a mod's library into the folder, turned on.
pub fn add(folder: &Path, file: &Path) -> io::Result<String> {
    let name = file.file_name().and_then(|name| name.to_str()).filter(|name| library(name)).ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    if folder.join(name).exists() || folder.join(format!("{name}{OFF}")).exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::copy(file, folder.join(name))?;
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_turned_off_stays_listed_and_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        for file in ["B.asi", "a.dll", "readme.txt"] {
            std::fs::write(folder.path().join(file), "x").unwrap();
        }
        let shown = || list(folder.path()).into_iter().map(|one| (one.name, one.on)).collect::<Vec<_>>();
        assert_eq!(shown(), [("a.dll".to_owned(), true), ("B.asi".to_owned(), true)]);
        set(folder.path(), "a.dll", false).unwrap();
        assert_eq!(shown(), [("a.dll".to_owned(), false), ("B.asi".to_owned(), true)]);
        assert!(!folder.path().join("a.dll").exists());
        set(folder.path(), "a.dll", true).unwrap();
        assert!(shown()[0].1);
    }

    #[test]
    fn adding_takes_a_library_once_and_nothing_else() {
        let (from, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (dll, text) = (from.path().join("menu.dll"), from.path().join("menu.txt"));
        std::fs::write(&dll, "x").unwrap();
        std::fs::write(&text, "x").unwrap();
        let mods = folder.path().join("mods");
        assert_eq!(add(&mods, &dll).unwrap(), "menu.dll");
        assert_eq!(add(&mods, &dll).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(add(&mods, &text).is_err());
    }
}
