//! The one row of frame generation: off, 2x, 3x, 4x.
//!
//! 3x and 4x are Leviak FG's alone, so they put it in `frame_generator`; who made the player's 2x until then is noted beside it ([`NOTE`]) and comes back with
//! 2x or off. Without a note Leviak FG is the player's own choice, and stays. The launcher writes the same (`generation_edits` in its `gamesettings.rs`): what
//! it makes of each change is in `generation_table.txt`, and a test holds this against it.
//!
//! All of it goes by the words of `settings.ini`, in small letters; `default` where a line says so or is not there.

/// Beside `frame_generator`: who makes the 2x while Leviak FG makes 3x or 4x. No option of its own.
pub const NOTE: &str = "frame_generator_2x";
/// Nobody was put aside.
pub const NOBODY: &str = "none";
pub const TIMES: &str = "frame_generation";
pub const BY: &str = "frame_generator";
/// Who alone makes 3x and 4x.
pub const LEVIAK: &str = "leviak";
/// Who can come back: what the launcher takes for `frame_generator` on an AMD card.
const COMES_BACK: [&str; 4] = ["default", "fsr", "xess", LEVIAK];

/// What the file has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Has<'a> {
    pub times: &'a str,
    pub by: &'a str,
    /// The note, if there is such a line.
    pub note: Option<&'a str>,
}

/// What a change writes besides itself; none: that line stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Besides<'a> {
    pub by: Option<&'a str>,
    pub note: Option<&'a str>,
}

/// What goes with a change of how many pictures there are (`times`), of who makes them (`by`), or of both at once.
pub fn besides<'a>(has: Has<'a>, times: Option<&'a str>, by: Option<&'a str>) -> Besides<'a> {
    if times.is_none() && by.is_none() {
        return Besides::default();
    }
    let many = |times: &str| matches!(times, "3x" | "4x");
    let note = has.note.filter(|&who| who != NOBODY);
    if many(times.unwrap_or(has.times)) && by.is_none_or(|by| by == LEVIAK) {
        let note = if has.by != LEVIAK { Some(has.by) } else { (!many(has.times)).then_some(LEVIAK) };
        return Besides { by: Some(LEVIAK), note };
    }
    // (A note beside another generator is an old one: somebody who does not know it chose since.)
    let back = note.filter(|who| by.is_none() && has.by == LEVIAK && COMES_BACK.contains(who));
    Besides { by: back, note: note.map(|_| NOBODY) }
}

/// How often the row says each frame is shown. More than 2x without Leviak FG, from a file of an earlier version, is 2x: so many are made then.
pub fn shown<'a>(times: &'a str, by: &str) -> &'a str {
    match times {
        "default" => "2x",
        "3x" | "4x" | "5x" | "6x" if by != LEVIAK => "2x",
        "5x" | "6x" => "4x",
        _ => times,
    }
}

/// Leviak FG makes 3x or 4x, so who makes the 2x cannot be chosen now.
pub fn is_settled(times: &str, by: &str) -> bool {
    by == LEVIAK && matches!(times, "3x" | "4x" | "5x" | "6x")
}

/// Who makes the 2x, also while Leviak FG makes more.
pub fn of_two<'a>(has: Has<'a>) -> &'a str {
    has.note.filter(|who| is_settled(has.times, has.by) && COMES_BACK.contains(who)).unwrap_or(has.by)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three lines of the file; none: there is no such line.
    type Lines = [Option<String>; 3];

    fn lines(times: Option<&str>, by: Option<&str>, note: Option<&str>) -> Lines {
        [times, by, note].map(|word| word.map(str::to_owned))
    }

    fn has(file: &Lines) -> Has<'_> {
        let [times, by, note] = file.each_ref().map(Option::as_deref);
        Has { times: times.unwrap_or("default"), by: by.unwrap_or("default"), note }
    }

    /// The file after a change, as the launcher writes it: what goes with it wins over what was asked for.
    fn after(file: &Lines, times: Option<&str>, by: Option<&str>) -> Lines {
        let more = besides(has(file), times, by);
        let [was_times, was_by, was_note] = file.clone();
        [times.map(str::to_owned).or(was_times), more.by.or(by).map(str::to_owned).or(was_by), more.note.map(str::to_owned).or(was_note)]
    }

    fn word(text: &str) -> Option<&str> {
        (text != "-").then_some(text)
    }

    /// Every change of every state against what the launcher writes. (The table was printed by its own function, cut out of its source.)
    #[test]
    fn every_change_writes_what_the_launcher_writes() {
        let mut changes = 0;
        for line in include_str!("generation_table.txt").lines().filter(|line| !line.starts_with('#')) {
            let (from, to) = line.split_once(" : ").unwrap();
            let from: Vec<&str> = from.split(',').collect();
            let file = lines(word(from[0]), word(from[1]), word(from[2]));
            for change in to.split(' ') {
                let (what, then) = change.split_once('>').unwrap();
                let is_times = matches!(what, "default" | "off" | "2x" | "3x" | "4x");
                let (times, by) = if is_times { (Some(what), None) } else { (None, Some(what.strip_prefix("by-").unwrap())) };
                let then: Vec<&str> = then.split(',').collect();
                assert_eq!(after(&file, times, by), lines(word(then[0]), word(then[1]), word(then[2])), "{line}: {what}");
                changes += 1;
            }
        }
        assert_eq!(changes, 5 * 4 * 7 * 9);
    }

    /// The cases of the launcher's own tests, word for word.
    #[test]
    fn the_launchers_own_cases_hold() {
        type Change = (Option<&'static str>, Option<&'static str>);
        let run = |times, by, note, changes: &[Change]| {
            let end = changes.iter().fold(lines(times, by, note), |file, &(times, by)| after(&file, times, by));
            end.map(|word| word.unwrap_or_else(|| "-".into())).join(" ")
        };
        let [off, n2, n3, n4]: [Change; 4] = ["off", "2x", "3x", "4x"].map(|times| (Some(times), None));
        // should_put_leviak_fg_with_3x_and_4x_and_bring_back_who_made_2x
        assert_eq!(run(None, None, None, &[n3]), "3x leviak default");
        assert_eq!(run(None, None, None, &[n3, n4, n2]), "2x default none");
        let fsr = (Some("2x"), Some("fsr"));
        assert_eq!(run(fsr.0, fsr.1, None, &[n4]), "4x leviak fsr");
        assert_eq!(run(fsr.0, fsr.1, None, &[n4, n3, off]), "off fsr none");
        assert_eq!(run(fsr.0, fsr.1, None, &[off, n2]), "2x fsr -");
        assert_eq!(run(Some("2x"), Some("leviak"), None, &[n3, n2]), "2x leviak none");
        assert_eq!(run(Some("3x"), Some("leviak"), None, &[n4, n2]), "2x leviak -");
        // should_take_the_generator_that_is_named_and_forget_an_old_note
        assert_eq!(run(None, Some("xess"), None, &[(None, Some("fsr"))]), "- fsr -");
        assert_eq!(run(fsr.0, fsr.1, None, &[(Some("4x"), Some("leviak"))]), "4x leviak fsr");
        assert_eq!(run(Some("4x"), Some("leviak"), Some("fsr"), &[(Some("2x"), Some("xess"))]), "2x xess none");
        assert_eq!(run(Some("3x"), Some("fsr"), Some("xess"), &[n2]), "2x fsr none");
    }

    /// A shared file names both rows. One after the other, how many first, they come to the same as both at once: only a note that was not there may say
    /// that it is nobody's.
    #[test]
    fn both_rows_one_after_the_other_are_as_both_at_once() {
        let words = |all: &[&'static str]| all.iter().map(|&w| word(w)).collect::<Vec<_>>();
        for times in words(&["-", "default", "off", "2x", "3x", "4x", "5x"]) {
            for by in words(&["-", "default", "fsr", "xess", "leviak"]) {
                for note in words(&["-", "none", "default", "fsr", "xess", "leviak"]) {
                    let file = lines(times, by, note);
                    for (to, who) in ["default", "off", "2x", "3x", "4x"].iter().flat_map(|&to| ["default", "fsr", "xess", "leviak"].map(|who| (to, who))) {
                        let at_once = after(&file, Some(to), Some(who));
                        let [a, b, note] = after(&after(&file, Some(to), None), None, Some(who));
                        let note = note.filter(|note| note != NOBODY || at_once[2].is_some());
                        assert_eq!([a, b, note], at_once, "{file:?}: {to} by {who}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_row_says_what_is_made() {
        assert_eq!(["default", "off", "2x", "3x", "4x", "5x", "6x"].map(|times| shown(times, "leviak")), ["2x", "off", "2x", "3x", "4x", "4x", "4x"]);
        for by in ["default", "fsr", "xess"] {
            assert_eq!(["default", "off", "2x", "3x", "4x", "6x"].map(|times| shown(times, by)), ["2x", "off", "2x", "2x", "2x", "2x"]);
            assert!(!is_settled("4x", by));
        }
        assert!(is_settled("3x", "leviak") && !is_settled("2x", "leviak") && !is_settled("off", "leviak") && !is_settled("default", "leviak"));
        let two = |times, by, note| of_two(Has { times, by, note });
        assert_eq!([two("4x", "leviak", Some("fsr")), two("3x", "leviak", Some("default")), two("4x", "leviak", None), two("4x", "leviak", Some("none"))], ["fsr", "default", "leviak", "leviak"]);
        assert_eq!([two("2x", "fsr", Some("xess")), two("2x", "leviak", Some("xess")), two("4x", "fsr", Some("xess"))], ["fsr", "leviak", "fsr"], "an old note counts for nothing");
    }
}
