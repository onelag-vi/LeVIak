//! All of a player's controls under a name: a small file in `<folder of the program>\control-profiles`, to go back to and to give to others. To take one
//! over is to put it into that folder. The launcher reads and writes the same files (`deluxe/CONTROLES-FORMATO.md`).
//!
//! ```ini
//! [profile]
//! format = leviak-controls
//! version = 1
//! name = Mine
//! [keys]            ; every action (`truekeys::binds`) and its keys
//! jump = Space, Mouse4
//! [mouse]           ; lines of truekeys.ini
//! [controller]      ; lines of settings.ini
//! ```
//!
//! Such files come from strangers: only names that are known here and values that can be meant count, and everything else is left out.
use std::path::{Path, PathBuf};

use leviak_input::truekeys::{self, binds};
use leviak_input::{pad_bindings, program_keys};

use super::{i18n, keybinds, not_kept, refused};

const FOLDER: &str = "control-profiles";
const FORMAT: &str = "leviak-controls";
const VERSION: u32 = 1;
pub(super) const MOUSE: [&str; 8] =
    ["sensitivity", "aim_sensitivity", "vehicle_sensitivity", "vertical_sensitivity", "wheel_sensitivity", "invert_y", "vehicle_auto_center", "gas_rise_ms"];

type Lines = Vec<(String, String)>;

#[derive(Debug, Default, PartialEq)]
struct Profile {
    keys: Lines,
    mouse: Lines,
    controller: Lines,
}

pub(super) fn folder() -> Option<PathBuf> {
    crate::panels::f1::base::folders::home().map(|home| home.join(FOLDER))
}

fn now() -> Profile {
    Profile {
        keys: binds::listed().into_iter().map(|(id, keys)| (id.to_owned(), keys)).collect(),
        mouse: MOUSE.iter().filter_map(|name| Some(((*name).to_owned(), truekeys::mouse(name)?))).collect(),
        controller: pad_bindings::listed().into_iter().filter(|(name, value)| ours(name, value)).collect(),
    }
}

/// A line of the pad's that a profile has. (No option of the trainer's: nobody wants those from a stranger. The program's own keys stay the player's.)
fn ours(name: &str, value: &str) -> bool {
    pad_bindings::entry_ok(name, value) && !value.trim().to_ascii_lowercase().starts_with("trainer")
}

fn can_be_meant(value: &str) -> bool {
    matches!(value, "true" | "false" | "on" | "off" | "auto") || value.parse::<f32>().is_ok_and(|n| (0.0..=5000.0).contains(&n))
}

fn render(name: &str, p: &Profile) -> String {
    let mut out = format!("; LeVIak: controls\n[profile]\nformat = {FORMAT}\nversion = {VERSION}\nname = {name}\n");
    for (section, lines) in [("keys", &p.keys), ("mouse", &p.mouse), ("controller", &p.controller)] {
        out.push_str(&format!("\n[{section}]\n"));
        for (name, value) in lines {
            out.push_str(&format!("{name} = {value}\n"));
        }
    }
    out
}

/// What a file says. None: it is no such file.
fn parse(text: &str) -> Option<Profile> {
    let sane = text.len() as u64 <= keybinds::MAX_BYTES && text.lines().all(|l| l.len() <= keybinds::MAX_LINE) && !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
    if !sane {
        return None;
    }
    let mut p = Profile::default();
    let (mut section, mut format, mut version) = (String::new(), false, false);
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_ascii_lowercase();
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim().to_owned());
        match section.as_str() {
            "profile" if name == "format" => format = value.eq_ignore_ascii_case(FORMAT),
            "profile" if name == "version" => version = value.parse::<u32>().is_ok_and(|v| (1..=VERSION).contains(&v)),
            "keys" => p.keys.push((name, value)),
            "mouse" if MOUSE.contains(&name.as_str()) && can_be_meant(&value) => p.mouse.push((name, value)),
            "controller" if ours(&name, &value) => p.controller.push((name, value)),
            _ => {}
        }
    }
    (format && version && !p.keys.is_empty()).then_some(p)
}

fn write(folder: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    crate::panels::f1::base::folders::write_whole(&folder.join(format!("{name}.ini")), &render(name, &now()))
}

pub(super) fn save() -> String {
    let Some(folder) = folder() else { return i18n::format("deluxe.profile.not_saved", &[&"-"]) };
    let name = keybinds::next_name(&folder);
    match write(&folder, &name) {
        Ok(()) => i18n::format("deluxe.profile.saved", &[&name]),
        Err(why) => i18n::format("deluxe.profile.not_saved", &[&why]),
    }
}

pub(super) fn load(name: &str) -> String {
    let text = folder().filter(|_| keybinds::sanitize_name(name).as_deref() == Some(name)).and_then(|folder| std::fs::read_to_string(folder.join(format!("{name}.ini"))).ok());
    let Some(p) = text.as_deref().and_then(parse) else { return i18n::format("deluxe.profile.broken", &[&name]) };
    let mut went = binds::give(&p.keys).map(drop).map_err(refused);
    for (name, value) in &p.mouse {
        went = went.and_then(|()| truekeys::set_mouse(name, value).map(drop).map_err(|why| i18n::format("deluxe.bind.not_saved", &[&why])));
    }
    went = went.and_then(|()| crate::settings::give_pad(&p.controller).map_err(not_kept));
    program_keys::publish();
    went.map_or_else(|why| why, |()| i18n::format("deluxe.profile.loaded", &[&name]))
}

pub(super) fn delete(name: &str) -> String {
    match folder().map(|folder| keybinds::delete(&folder, name)) {
        Some(Ok(_)) => i18n::format("deluxe.profile.deleted", &[&name]),
        Some(Err(why)) => i18n::format("deluxe.profile.not_saved", &[&why]),
        None => String::new(),
    }
}

pub(super) fn show_folder() -> String {
    let Some(folder) = folder() else { return String::new() };
    let went = std::fs::create_dir_all(&folder).and_then(|()| std::process::Command::new("explorer.exe").arg(&folder).spawn());
    went.map_or_else(|why| i18n::format("deluxe.profile.not_saved", &[&why]), |_| folder.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_says_what_it_was_made_of() {
        let of = |lines: &[(&str, &str)]| lines.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect::<Lines>();
        let p = Profile { keys: of(&[("jump", "Space, Mouse4"), ("ping", "none")]), mouse: of(&[("invert_y", "true")]), controller: of(&[("bind_a", "pad:b"), ("macro_1", "lb 400, a")]) };
        assert_eq!(parse(&render("Mine", &p)), Some(p));
        assert!(now().keys.len() == binds::BINDS.len() && parse(&render("x", &now())) == Some(now()));
    }

    #[test]
    fn what_a_stranger_may_not_say_is_left_out() {
        let head = "[profile]\nformat = leviak-controls\nversion = 1\n[keys]\njump = X\n";
        let p = parse(&format!("{head}[controller]\nbind_a = trainer:heal\nkey_panel = W\nresolution = 1\nbind_b = none\n[mouse]\nsensitivity = 1e9\ncamera = off\n")).unwrap();
        assert_eq!((p.controller, p.mouse.len()), (vec![("bind_b".to_owned(), "none".to_owned())], 0));
        let long = format!("{head}{}\n", "x".repeat(2000));
        for wrong in ["", "[keys]\njump = X\n", &head.replace("version = 1", "version = 9"), &long, &format!("{head}\u{1}")] {
            assert_eq!(parse(wrong), None);
        }
    }
}