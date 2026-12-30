//! The keys of the program itself: its menus, the figures, first person, a screenshot. Each key does one thing, and this is the only place that says which:
//! whoever hears a key asks here whose it is. The player's are in `settings.ini`, section `[controller]` (`key_menu = F10`).
//!
//! Two functions that ask for one key: the one that stands first in [`ROWS`] has it, and the other none ([`load`] tells). A key of the program's never
//! reaches the game. Whatever is bound, Ctrl+F10 opens the menu, and a pad's View and Menu held together.
//!
//! What is taken is written into `keys-in-use.json` ([`publish`]) for a mod with keys of its own and for the launcher.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use crate::keys::Keys;
use crate::truekeys::{self, pad};

/// A function: its name for others, and the key it has by itself (0: none).
pub struct Row {
    pub id: &'static str,
    pub usual: u8,
    /// A mod's, which reads its key from the file: the engine only keeps it free.
    pub of_a_mod: bool,
}

const fn row(id: &'static str, usual: u8) -> Row {
    Row { id, usual, of_a_mod: false }
}

pub const MENU: usize = 0;
pub const ADVANCED: usize = 1;
pub const VIEW: usize = 3;
pub const PANEL: usize = 4;
pub const SCREENSHOT: usize = 5;
pub const QUICK_SAVE: usize = 6;
/// These three are of the program's own controls, and do nothing while TrueKeys plays.
pub const DRIVING: usize = 7;
pub const CURSOR: usize = 8;
pub const AUTO_CENTER: usize = 9;

pub const ROWS: [Row; 10] = [
    row("menu", 0x79),
    row("advanced", 0x70),
    Row { id: "mod_menu", usual: 0x71, of_a_mod: true },
    row("view", 0x76),
    row("panel", 0x78),
    row("screenshot", 0x23),
    row("quick_save", 0x74),
    row("driving", 0x73),
    row("cursor", 0),
    row("auto_center", 0x77),
];

const COUNT: usize = ROWS.len();
static NOW: [AtomicU8; COUNT] = {
    let mut all = [const { AtomicU8::new(0) }; COUNT];
    let mut i = 0;
    while i < COUNT {
        all[i] = AtomicU8::new(ROWS[i].usual);
        i += 1;
    }
    all
};

/// The name of a function's line in `settings.ini`.
pub fn line_of(row: usize) -> String {
    format!("key_{}", ROWS[row].id)
}

/// The key of a function, if it has one.
pub fn key(row: usize) -> Option<u8> {
    Some(NOW[row].load(Relaxed)).filter(|&key| key != 0)
}

/// Whether this key is that function's.
pub fn is(row: usize, vk: usize) -> bool {
    key(row).is_some_and(|key| usize::from(key) == vk)
}

/// The function a key is taken by.
pub fn owner(vk: u8) -> Option<usize> {
    (0..COUNT).find(|&row| key(row) == Some(vk))
}

/// Keys the game does not get.
pub(crate) fn kept() -> Keys {
    (0..COUNT).filter_map(key).collect()
}

/// A key that the program can have at all: no button of the mouse, not Enter or Escape, and none of TrueKeys' own.
pub fn possible(vk: u8) -> bool {
    !matches!(vk, 0..=0x07 | 0x0D | 0x1B | 0x10..=0x12 | 0xA0..=0xA5 | 0x7C..=0x87 | 0xE5 | 0xE7 | 0xFF)
}

/// Why a key was not given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another function has it.
    Taken(usize),
    Impossible,
    /// The menu has to have one.
    Needed,
}

/// A function has this key from now on, 0: none.
pub fn set(row: usize, vk: u8) -> Result<(), Refused> {
    if vk == 0 && row == MENU {
        return Err(Refused::Needed);
    }
    if vk != 0 {
        if !possible(vk) {
            return Err(Refused::Impossible);
        }
        if let Some(other) = owner(vk).filter(|&other| other != row) {
            return Err(Refused::Taken(other));
        }
    }
    NOW[row].store(vk, Relaxed);
    Ok(())
}

/// The keys as the file's lines have them, and the functions that got none because another has the key they ask for: (without, with).
fn read<'a>(lines: impl IntoIterator<Item = (&'a str, &'a str)>, screenshot: Option<u8>) -> ([u8; COUNT], Vec<(usize, usize)>) {
    let mut all: [u8; COUNT] = std::array::from_fn(|i| if i == SCREENSHOT { screenshot.unwrap_or(ROWS[i].usual) } else { ROWS[i].usual });
    let mut said = [false; COUNT];
    for (name, value) in lines {
        let Some(i) = name.trim().to_ascii_lowercase().strip_prefix("key_").and_then(|id| ROWS.iter().position(|row| row.id == id)) else { continue };
        let key = match value.trim().to_ascii_lowercase().as_str() {
            "none" if i != MENU => Some(0),
            "default" | "" | "none" => None,
            _ => match pad::key(value.trim()).filter(|&vk| possible(vk)) {
                Some(vk) => Some(vk),
                None => {
                    tracing::warn!("settings: [controller] {name}: `{value}` is no key for it");
                    None
                }
            },
        };
        (all[i], said[i]) = (key.unwrap_or(ROWS[i].usual), key.is_some());
    }
    let mut without = Vec::new();
    for i in 1..COUNT {
        if let Some(first) = (0..i).find(|&o| all[i] != 0 && all[o] == all[i]) {
            // (Of a player's choice and a usual key the choice counts, but never against the menu.)
            let (loser, winner) = if said[i] && !said[first] && first != MENU { (first, i) } else { (i, first) };
            all[loser] = 0;
            without.push((loser, winner));
        }
    }
    (all, without)
}

/// The lines of `settings.ini` count from now on. Which functions are left without a key by that, and by which other.
pub fn load<'a>(lines: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(usize, usize)> {
    // (Who chose it before it had a line there has it in `controls.ini`.)
    let before = crate::controls_ini::kept("screenshot").and_then(|keys| keys.split(',').next().and_then(|name| pad::key(name.trim()))).filter(|&vk| possible(vk));
    let (all, without) = read(lines, before);
    for (now, key) in NOW.iter().zip(all) {
        now.store(key, Relaxed);
    }
    without
}

fn name(vk: u8) -> String {
    pad::name_of(vk.into())
}

/// The key of a function by its name in the files; `none` without one.
pub fn text(row: usize) -> String {
    key(row).map_or_else(|| "none".to_owned(), name)
}

fn json(game: &[u16]) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let one = |(i, row): (usize, &Row)| {
        let (key, vk) = key(i).map_or(("null".to_owned(), 0), |vk| (quoted(&name(vk)), vk));
        format!("    {{\"function\": {}, \"owner\": \"{}\", \"key\": {key}, \"vk\": {vk}}}", quoted(row.id), if row.of_a_mod { "mod" } else { "engine" })
    };
    let program: Vec<_> = ROWS.iter().enumerate().map(one).collect();
    let game: Vec<_> = game.iter().map(|&key| quoted(&pad::name_of(key))).collect();
    format!("{{\n  \"version\": 1,\n  \"program\": [\n{}\n  ],\n  \"always\": [\"Ctrl+F10\"],\n  \"game\": [{}]\n}}\n", program.join(",\n"), game.join(", "))
}

/// Where the file about them is.
pub fn file() -> Option<PathBuf> {
    truekeys::file().map(|ini| ini.with_file_name("keys-in-use.json"))
}

/// Writes that file, if it would say another thing than before.
pub fn publish() {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let text = json(&truekeys::binds::all_keys());
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(file) = file().filter(|_| *last != text) else { return };
    if std::fs::read_to_string(&file).is_ok_and(|there| there == text) || crate::mnk::save_atomic(&file, &text).is_ok() {
        *last = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_does_two_things_by_itself() {
        let (all, without) = read([], None);
        assert!(without.is_empty());
        for (i, &key) in all.iter().enumerate().filter(|(_, key)| **key != 0) {
            assert!(all[..i].iter().all(|&other| other != key), "{}", ROWS[i].id);
            assert!(possible(key), "{}", ROWS[i].id);
            // Nor does one of the usual keys for playing, nor one that TrueKeys keeps to itself.
            let game = truekeys::binds::usual_keys();
            assert!(!game.contains(&u16::from(key)), "{} is on a key for playing", ROWS[i].id);
        }
        assert_eq!([MENU, ADVANCED, 2, VIEW, PANEL, SCREENSHOT].map(|i| name(all[i])), ["F10", "F1", "F2", "F7", "F9", "End"]);
        // (Free for a mod: the engine asks for none of these.)
        for free in [0x72, 0x75, 0x7A, 0x7B] {
            assert!(!all.contains(&free), "{}", name(free));
        }
    }

    #[test]
    fn of_two_that_ask_for_one_key_one_has_it() {
        let of = |lines: &[(&str, &str)]| read(lines.iter().copied(), None);
        let (all, without) = of(&[("key_panel", "F7")]);
        assert_eq!((all[PANEL], all[VIEW], without), (0x76, 0, vec![(VIEW, PANEL)]), "what the player says comes before a usual key");
        let (all, without) = of(&[("key_view", "K"), ("KEY_PANEL", "k")]);
        assert_eq!((all[VIEW], all[PANEL], without), (b'K', 0, vec![(PANEL, VIEW)]));
        let (all, without) = of(&[("key_view", "F10")]);
        assert_eq!((all[MENU], all[VIEW], without.len()), (0x79, 0, 1), "never the menu's");
        // F10 for another once the menu has one of its own.
        let (all, without) = of(&[("key_menu", "F11"), ("key_view", "F10")]);
        assert_eq!((all[MENU], all[VIEW], without.len()), (0x7A, 0x79, 0));
        let (all, _) = of(&[("key_menu", "none"), ("key_view", "none"), ("key_panel", "Esc"), ("key_nothing", "F3"), ("bind_a", "none")]);
        assert_eq!((all[MENU], all[VIEW], all[PANEL]), (0x79, 0, 0x78));
        assert_eq!(read([], Some(0x2C)).0[SCREENSHOT], 0x2C, "from before it had a line");
    }

    #[test]
    fn the_file_for_others_says_all_of_it() {
        let text = json(&[0x57, 0xDC]);
        assert!(text.contains(r#"{"function": "mod_menu", "owner": "mod", "key": "F2", "vk": 113}"#) && text.contains(r#""key": null, "vk": 0"#), "{text}");
        assert!(text.contains(r#""game": ["W", "Backslash"]"#) && text.matches("function").count() == COUNT);
    }
}