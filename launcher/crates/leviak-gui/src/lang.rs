//! The launcher's words in other languages. One catalog serves the windows, through the `Locale` global, and the texts
//! the launcher puts together in Rust, through [`tr`]. A text the catalog lacks shows in English.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use slint::ComponentHandle;

use crate::brand;
use crate::ui::Locale;

/// The languages the launcher speaks: the code kept in the preferences, and the name shown for it.
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("pt-BR", "Português (Brasil)")];

/// Lines of `English<TAB>translation`; `\n` stands for a line break and `#` starts a comment line.
const PT_BR: &str = include_str!("../lang/pt-BR.txt");

static CURRENT: RwLock<String> = RwLock::new(String::new());

fn catalog(language: &str) -> Option<&'static HashMap<String, String>> {
    static PT: OnceLock<HashMap<String, String>> = OnceLock::new();
    match language {
        "pt-BR" => Some(PT.get_or_init(|| parse(PT_BR))),
        _ => None,
    }
}

fn parse(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .map(|(english, translated)| (english.replace("\\n", "\n"), translated.replace("\\n", "\n")))
        .collect()
}

/// Texts about the LeVIak project itself, which this launcher comes from: who receives what the player shares, and
/// who looks after the mod catalog. They name it whatever this project is called.
const THEIRS: [&str; 7] = [
    ", a source you added. LeVIak has not reviewed it.",
    "Added sources are not reviewed by LeVIak. Their mods are built and run on your computer, so only add sources you trust.",
    "Each run shares your installation ID, hardware, driver, settings, progress and results with LeVIak.",
    "Starting a run sends your installation ID, hardware, driver, settings, progress and results to LeVIak.",
    "Each run sends your installation ID, hardware, driver, settings, progress and results to LeVIak, sometimes with screenshots of the test scene and memory use by category.",
    "Share with the LeVIak team",
    "LeVIak team",
];

/// `source` in `language`, with the project's name in it. Spaces around it stay as they are, so pieces of a sentence
/// joined in the interface keep their gaps.
pub fn translate(language: &str, source: &str) -> String {
    let words = spoken(language, source);
    if THEIRS.contains(&source) { words } else { named(words, brand::NAME) }
}

/// `text` with `name` where it says [`brand::WRITTEN`] as a word: a folder or file called that keeps its name.
fn named(text: String, name: &str) -> String {
    if name == brand::WRITTEN || !text.contains(brand::WRITTEN) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some((before, after)) = rest.split_once(brand::WRITTEN) {
        let path = before.ends_with(['/', '\\', '-', '_', '.'])
            || after.starts_with(['/', '\\', '-', '_'])
            || after.strip_prefix('.').is_some_and(|end| end.starts_with(char::is_alphanumeric));
        out.push_str(before);
        out.push_str(if path { brand::WRITTEN } else { name });
        rest = after;
    }
    out + rest
}

fn spoken(language: &str, source: &str) -> String {
    let Some(words) = catalog(language) else {
        return source.to_owned();
    };
    if let Some(found) = words.get(source) {
        return found.clone();
    }
    let core = source.trim();
    match words.get(core) {
        Some(found) if !core.is_empty() => {
            let start = source.len() - source.trim_start().len();
            let end = source.trim_end().len();
            format!("{}{found}{}", &source[..start], &source[end..])
        }
        _ => source.to_owned(),
    }
}

/// `source` in the launcher's language now.
pub fn tr(source: &str) -> String {
    translate(&current(), source)
}

/// [`tr`] of a text with `{0}`, `{1}`… in it, each then replaced by its part.
pub fn tr_fill(source: &str, parts: &[&str]) -> String {
    let mut text = tr(source);
    for (index, part) in parts.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), part);
    }
    text
}

/// The language the launcher speaks now: a code of [`LANGUAGES`].
pub fn current() -> String {
    let current = CURRENT.read().unwrap_or_else(|e| e.into_inner());
    if current.is_empty() { "en".to_owned() } else { current.clone() }
}

/// `chosen` is a code of [`LANGUAGES`], or empty for the system's language.
pub fn choose(chosen: &str) -> String {
    let language = if LANGUAGES.iter().any(|(code, _)| *code == chosen) { chosen } else { system() };
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = language.to_owned();
    language.to_owned()
}

/// Portuguese where Windows shows its own menus in Portuguese, English elsewhere.
pub fn system() -> &'static str {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        const PORTUGUESE: u16 = 0x16;
        // SAFETY: takes nothing and only reads the user's setting.
        if unsafe { GetUserDefaultUILanguage() } & 0x3ff == PORTUGUESE {
            return "pt-BR";
        }
    }
    #[cfg(not(windows))]
    if std::env::var("LANG").is_ok_and(|lang| lang.starts_with("pt")) {
        return "pt-BR";
    }
    "en"
}

/// Has the windows of `component` speak the language now, and ask the catalog for their words.
pub fn speak<C: ComponentHandle>(component: &C)
where
    for<'a> Locale<'a>: slint::Global<'a, C>,
{
    let locale = component.global::<Locale>();
    locale.on_lookup(|language, source| translate(&language, &source).into());
    locale.on_fill(|template, first, second| template.replace("{0}", &first).replace("{1}", &second).into());
    locale.set_language(current().into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_text_is_translated_and_an_unknown_one_stays_english() {
        assert_eq!(translate("pt-BR", "Play"), "Jogar");
        assert_eq!(translate("pt-BR", "Not a text the launcher has"), "Not a text the launcher has");
        assert_eq!(translate("en", "Play"), "Play");
    }

    #[test]
    fn a_new_name_takes_the_old_ones_place_but_not_in_paths() {
        let named = |text: &str| named(text.to_owned(), "Nome");
        assert_eq!(named("Restart LeVIak"), "Restart Nome");
        assert_eq!(named("LeVIak is up to date. Open LeVIak."), "Nome is up to date. Open Nome.");
        assert_eq!(named(r"E:\LeVIak\state and LeVIak.exe"), r"E:\LeVIak\state and LeVIak.exe");
        assert_eq!(named("Play"), "Play");
    }

    #[test]
    fn texts_about_the_leviak_project_keep_its_name() {
        for source in THEIRS {
            assert!(spoken("pt-BR", source) != source, "not a text the launcher has: {source}");
            assert!(translate("pt-BR", source).contains("LeVIak"), "{source}");
        }
        assert!(translate("pt-BR", "Restart LeVIak").contains(brand::NAME));
    }

    #[test]
    fn spaces_around_a_piece_stay() {
        assert_eq!(translate("pt-BR", "Play "), "Jogar ");
    }

    #[test]
    fn every_line_of_the_catalog_has_both_sides() {
        for line in PT_BR.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (english, translated) = line.split_once('\t').unwrap_or_else(|| panic!("no tab in {line:?}"));
            assert!(!english.is_empty() && !translated.trim().is_empty(), "{line:?}");
        }
    }
}
