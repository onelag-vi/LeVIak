//! The one row of frame generation (off, 2x, 3x, 4x) and the one of who makes its 2x, as the menus show them. What a change of either brings with it is
//! [`leviak_game::generation`]'s, and [`crate::settings::choose`] does it.
use leviak_game::generation::{self, LEVIAK, BY, Has, TIMES};

use super::{Opt, Pick, State, i18n};

fn row<'a>(s: &'a State, key: &str) -> Option<&'a Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

/// What the player chose, as the file has it.
fn chosen(s: &State, key: &str) -> &'static str {
    row(s, key).and_then(|o| Some(o.def.choices[o.wanted?].text)).unwrap_or("default")
}

/// What counts: a variable goes before the file.
fn counts<'a>(s: &'a State, key: &str) -> &'a str {
    row(s, key).and_then(|o| o.env.as_ref()).map_or_else(|| chosen(s, key), |(said, _)| said)
}

/// Leviak FG makes 3x or 4x: who makes the 2x cannot be chosen now.
pub(super) fn is_settled(s: &State) -> bool {
    generation::is_settled(chosen(s, TIMES), chosen(s, BY))
}

/// Whether option `o` is the row of who makes the 2x, and nothing can be chosen in it now.
pub(super) fn is_locked(s: &State, o: usize) -> bool {
    s.opts[o].def.key == BY && is_settled(s)
}

/// Why it cannot be.
pub(super) fn why_locked() -> &'static str {
    i18n::text("deluxe.frame_generator.locked")
}

/// Which value of option `o` is shown: what is chosen, but of these two rows. `default` is 2x, and so is a 3x of an earlier version's file without Leviak
/// FG; and while Leviak FG makes more, the other row goes on saying who makes the 2x.
pub(super) fn shown(s: &State, o: usize) -> Pick {
    let opt = &s.opts[o];
    let at = |word: &str| opt.def.choices.iter().position(|c| c.text == word);
    match opt.def.key {
        TIMES => at(generation::shown(counts(s, TIMES), counts(s, BY))),
        BY if is_settled(s) => {
            let note = crate::settings::generation_note();
            at(generation::of_two(Has { times: chosen(s, TIMES), by: chosen(s, BY), note: note.as_deref() }))
        }
        _ => opt.wanted,
    }
}

/// Whether value `pick` of option `o` is offered, as far as it is about these rows: off, 2x, 3x and 4x, and no fifth that says "default". (3x and 4x are
/// Leviak FG's, so not where a variable has another make them.)
pub(super) fn offers(s: &State, o: usize, pick: Pick) -> bool {
    let opt = &s.opts[o];
    opt.def.key != TIMES
        || match pick.map(|i| opt.def.choices[i].text) {
            Some("off" | "2x") => true,
            Some("3x" | "4x") => row(s, BY).and_then(|by| by.env.as_ref()).is_none_or(|(said, _)| said == LEVIAK),
            _ => false,
        }
}

/// The names of those who make them.
fn name(who: &str) -> String {
    match who {
        "fsr" => "FSR".to_owned(),
        // (Nothing chosen: [`crate::render::generate`].)
        "xess" | "default" => "XeSS".to_owned(),
        LEVIAK => "Leviak FG".to_owned(),
        other => other.to_uppercase(),
    }
}

/// A value of one of these rows in words: how many, and by whom. None: it is another row's.
pub(super) fn text(s: &State, o: usize, pick: Pick) -> Option<String> {
    let opt = &s.opts[o];
    let word = pick.map(|i| opt.def.choices[i].text);
    match (opt.def.key, word) {
        (TIMES, Some("off")) => None,
        (TIMES, Some(times @ ("3x" | "4x"))) => Some(format!("{times} \u{00B7} {}", name(LEVIAK))),
        (TIMES, _) => {
            let by = row(s, BY)?;
            let who = match &by.env {
                Some((said, _)) => said,
                None => shown(s, s.opts.iter().position(|o| o.def.key == BY)?).map_or("default", |i| by.def.choices[i].text),
            };
            Some(format!("{} \u{00B7} {}", word.unwrap_or("2x"), name(who)))
        }
        (BY, None) => Some(format!("{} ({})", i18n::text("menu.value.default"), name("default"))),
        (BY, Some(who)) => Some(name(who)),
        _ => None,
    }
}
