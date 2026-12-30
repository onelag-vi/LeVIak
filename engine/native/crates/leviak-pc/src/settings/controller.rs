//! A pad's buttons bound anew and the macros, as `settings.ini` keeps them: its section `[controller]`, which Darner has too. What they do is
//! [`leviak_input::pad_bindings`]'s.

use leviak_input::pad_bindings::{self, Action, Combo};
use leviak_input::program_keys;

const SECTION: &str = "controller";

/// A button, or one with another held, does `action` from now on, and the file keeps it. An error says why not, or that it only counts until the game
/// ends.
pub fn bind_pad(c: Combo, action: Action) -> Result<(), String> {
    if let Some(why) = pad_bindings::refusal(c).filter(|_| c.modifier.is_some()) {
        return Err(why.into());
    }
    pad_bindings::set(c, action);
    keep(&c.key(), &action.text())
}

/// Macro `m` (from 0) is `text` from now on, and the file keeps it. An error says what is wrong with it.
pub fn keep_macro(m: usize, text: &str) -> Result<(), String> {
    // (What follows one of these would be a comment.)
    if text.contains([';', '#', '\n', '\r']) {
        return Err("it has a character that no macro has".into());
    }
    pad_bindings::set_macro(m, text)?;
    keep(&format!("macro_{}", m + 1), text.trim())
}

/// Row `row` of [`pad_bindings::STICK_ROWS`] is `value` from now on, and the file keeps it.
pub fn keep_stick(row: usize, value: &str) -> Result<(), String> {
    pad_bindings::set_stick(row, value.parse().map_err(|_| "it is no number")?);
    keep(pad_bindings::STICK_ROWS[row].0, value)
}

/// Why a key of the program's was not changed.
#[derive(Debug)]
pub enum NoKey {
    Refused(program_keys::Refused),
    NotKept(String),
}

/// A function of the program's has this key from now on (0: none), and the file keeps it.
pub fn keep_program_key(row: usize, vk: u8) -> Result<(), NoKey> {
    program_keys::set(row, vk).map_err(NoKey::Refused)?;
    program_keys::publish();
    if row == program_keys::SCREENSHOT {
        // (The other menu's list shows it from there.)
        let _ = leviak_input::keep_in_controls_ini(&[("screenshot", &program_keys::text(row))]);
    }
    keep(&program_keys::line_of(row), &program_keys::text(row)).map_err(NoKey::NotKept)
}

/// All of the program's keys as they usually are.
pub fn reset_program_keys() -> Result<(), String> {
    let lines: Vec<_> = (0..program_keys::ROWS.len()).map(|row| (program_keys::line_of(row), "default".to_owned())).collect();
    keep_all(&lines)?;
    follow_controls();
    Ok(())
}

/// The pad's buttons, sticks and macros are these from now on, and everything of them that is not said here is as usual.
pub fn give_pad(these: &[(String, String)]) -> Result<(), String> {
    let usual = |name: &str| match pad_bindings::STICK_ROWS.iter().find(|(row, _)| *row == name) {
        Some((_, values)) => values[0],
        None if name.starts_with("macro_") => "",
        None => "default",
    };
    let gone = pad_bindings::listed().into_iter().filter(|(name, _)| !these.iter().any(|(new, _)| new.eq_ignore_ascii_case(name)));
    let mut lines: Vec<_> = gone.map(|(name, _)| { let value = usual(&name).to_owned(); (name, value) }).collect();
    lines.extend(these.iter().filter(|(name, value)| pad_bindings::entry_ok(name, value)).cloned());
    keep_all(&lines)?;
    follow_controls();
    Ok(())
}

fn keep_all(lines: &[(String, String)]) -> Result<(), String> {
    lines.iter().try_for_each(|(name, value)| keep(name, value))
}

/// The program's keys are those of the file. Who is left without one is told why.
pub(super) fn keys_of_the_program(file: &super::file::File) {
    let lost = program_keys::load(file.entries().map(|e| (e.key, e.value)));
    crate::panels::tell_lost_keys(lost);
}

/// The file was written, here or by the launcher: what it says of the pad and of the program's keys by now counts.
pub(crate) fn follow_controls() {
    let Some(path) = super::state().as_ref().map(|s| s.path.clone()) else { return };
    let Ok(Some(text)) = super::read(&path) else { return };
    let file = super::file::File::parse(&text);
    pad_bindings::follow(file.entries().map(|e| (e.key, e.value)));
    keys_of_the_program(&file);
}

fn keep(key: &str, value: &str) -> Result<(), String> {
    let path = super::state().as_ref().map(|s| s.path.clone()).ok_or("there are no settings")?;
    let _one = super::one_writes();
    super::keep_line(&path, key, value, SECTION).map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::{file::File, keep_line};
    use super::*;

    #[test]
    fn a_binding_is_kept_in_its_section_and_nothing_else_changes() {
        let path = std::env::temp_dir().join(format!("hustler-controller-{}.ini", std::process::id()));
        let before = "; mine\r\n[controller]\r\nbind_a = pad:b ; swapped\r\nmacro_1 = a 50, wait 20, b\r\n\r\n[picture]\r\nunknown = 3\r\n";
        std::fs::write(&path, before).unwrap();
        for (key, value) in [("bind_a", "default"), ("bind_create_x", "screenshot")] {
            keep_line(&path, key, value, SECTION).unwrap();
        }
        let after = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let want = before.replace("bind_a = pad:b ; swapped", "bind_a = default").replace("20, b\r\n", "20, b\r\nbind_create_x = screenshot\r\n");
        assert_eq!(after, want);
        let file = File::parse(&after);
        let (_, warnings) = pad_bindings::parse_config(file.entries().filter(|e| pad_bindings::is_key(e.key)).map(|e| (e.key, e.value)));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn what_is_taken_or_wrong_is_refused_before_anything_changes() {
        let menu = pad_bindings::button_index("menu").unwrap();
        assert!(bind_pad(Combo { modifier: Some(0), button: menu }, Action::Off).is_err());
        assert!(keep_macro(0, "nonsense").is_err() && keep_macro(0, "a ; b").is_err());
        assert_eq!(pad_bindings::macro_text(0), None);
    }
}
