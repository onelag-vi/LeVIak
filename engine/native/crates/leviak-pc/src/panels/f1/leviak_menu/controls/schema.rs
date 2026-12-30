//! `controls.schema.json` for the launcher: every key, button and stick that F10 can change, with F10's own words in English and Spanish, and where each
//! is kept. Written where `LEVIAK_CONTROLS_OUT` says; checked either way.
use super::*;
use crate::panels::f1::leviak_menu::schema::{list, object, text};

fn both(words: impl Fn() -> String) -> String {
    let [en, es] = ["en", "es"].map(|tag| i18n::in_language(tag, || text(&words())));
    object(&[("en", en), ("es", es)])
}

fn words(all: &[&str]) -> String {
    list(&all.iter().map(|word| text(word)).collect::<Vec<_>>())
}

fn lines(name: &str, all: Vec<String>) -> String {
    format!("  {}: [\n    {}\n  ]", text(name), all.join(",\n    "))
}

fn bind_row(i: usize) -> String {
    let (stand_ins, seconds, needed) = binds::rules(i);
    let parts: Vec<String> = binds::parts(i).map(|(section, words, same)| object(&[("section", text(section)), ("words", text(words)), ("same", text(same))])).collect();
    let keys: Vec<String> = binds::keys_of(i).into_iter().map(|key| text(&binds::name_of(key))).collect();
    object(&[
        ("id", text(binds::BINDS[i].id)),
        ("at", text(binds::BINDS[i].at.id())),
        ("label", both(|| bind_name(i))),
        ("default", list(&keys)),
        ("needed", needed.to_string()),
        ("parts", list(&parts)),
        ("stand_ins", words(stand_ins)),
        ("second_in", words(seconds)),
    ])
}

fn button_row(i: usize) -> String {
    let can: Vec<String> = offered_for(i).into_iter().map(|action| text(&action.text())).collect();
    object(&[
        ("key", text(&pad::key_of(i))),
        ("xbox", both(|| button_name(i, false))),
        ("playstation", both(|| button_name(i, true))),
        ("extra", is_extra(i).to_string()),
        ("actions", list(&can)),
    ])
}

fn made() -> String {
    let situations = SITUATIONS.iter().map(|at| object(&[("id", text(at.id())), ("label", both(|| i18n::text(situation_key(*at)).to_owned()))])).collect();
    let actions = pad::ACTIONS
        .iter()
        .map(|&action| object(&[("id", text(&action.text())), ("xbox", both(|| action_name(action, false))), ("playstation", both(|| action_name(action, true)))]))
        .collect();
    let sticks = (0..pad::STICK_ROWS.len())
        .map(|i| object(&[("key", text(pad::STICK_ROWS[i].0)), ("label", both(|| i18n::text(&format!("deluxe.{}", pad::STICK_ROWS[i].0)).to_owned())), ("values", words(pad::STICK_ROWS[i].1))]))
        .collect();
    let program = (0..program_keys::ROWS.len())
        .map(|i| {
            let row = &program_keys::ROWS[i];
            let usual = if row.usual == 0 { "none".to_owned() } else { binds::name_of(row.usual.into()) };
            object(&[("key", text(&program_keys::line_of(i))), ("label", both(|| program_name(i))), ("default", text(&usual)), ("needed", (i == program_keys::MENU).to_string())])
        })
        .collect();
    let sections = [
        lines("situations", situations),
        lines("binds", (0..binds::BINDS.len()).map(bind_row).collect()),
        lines("mouse", profile::MOUSE.iter().map(|name| text(name)).collect()),
        lines("buttons", (0..pad::BUTTONS.len()).map(button_row).collect()),
        lines("actions", actions),
        lines("sticks", sticks),
        lines("program", program),
    ];
    format!("{{\n  \"schema\": 1,\n  \"keys_file\": \"truekeys.ini\",\n  \"pad_file\": \"settings.ini\",\n  \"pad_section\": \"controller\",\n{}\n}}\n", sections.join(",\n"))
}

#[test]
fn the_launcher_gets_every_control_that_f10_can_change() {
    let json = made();
    for bind in binds::BINDS {
        assert!(json.contains(&format!("{{\"id\": {}, \"at\"", text(bind.id))), "{}", bind.id);
    }
    for i in 0..pad::BUTTONS.len() {
        assert!(json.contains(&text(&pad::key_of(i))), "{}", pad::BUTTONS[i].key);
    }
    assert!(!json.to_lowercase().contains("darner") && !json.contains("deluxe."));
    if let Some(out) = std::env::var_os("LEVIAK_CONTROLS_OUT") {
        std::fs::write(out, json).unwrap();
    }
}
