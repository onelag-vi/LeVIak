//! `settings.schema.json` of this edition, for the launcher: the rows F10 shows that are kept in `settings.ini`, with F10's own words in
//! English, Spanish and Portuguese, and those of the F9 panel, which the menu's own file (`menu_style.ini`) keeps. Written where `LEVIAK_SCHEMA_OUT` says; checked either way.
use std::collections::BTreeSet;

use leviak_game::{generation, settings as game};

use super::*;
use crate::panels::f1::base::game::settings::Target;
use crate::panels::f1::base::ours;
use crate::panels::f1::{Opt, SETTINGS, display_choice, file, menu::Menu};

const ENGINE: &str = "0.3.1";
/// The groups, one for each category of F10.
const GROUPS: [&str; CONTROLS] = ["display", "upscaling", "performance", "image", "ray_tracing", "textures", "game", "untested"];
const LANGUAGES: [&str; 3] = ["en", "es", "pt-BR"];
/// The section of the rows `menu_style.ini` keeps. (That file has none.)
const MENUS_OWN: &str = "menu_style";

pub(super) fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

pub(super) fn list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

pub(super) fn object(pairs: &[(&str, String)]) -> String {
    format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}: {v}", text(k))).collect::<Vec<_>>().join(", "))
}

fn or_null(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_owned(), text)
}

/// One row of the schema, and everything in it a player reads.
struct Made {
    key: &'static str,
    json: String,
    read: Vec<String>,
}

/// The rows of a category of F10 whether or not anything here can say yet that they are ready, in its order.
fn rows(s: &State, page: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = (0..s.opts.len()).filter(|&o| !LEFT_OUT.contains(&s.opts[o].def.key) && page_of(s.opts[o].def) == page).map(Row::Option).collect();
    if let Some(order) = ROWS.get(page) {
        rows.extend(order.iter().filter(|key| !s.opts.iter().any(|o| o.def.key == **key)).filter_map(|key| extra::start(key)).map(Row::Start));
        rows.sort_by_key(|&row| order.iter().position(|&key| key == key_of(s, row)).unwrap_or(usize::MAX));
    }
    rows
}

/// The row, if it is one `settings.ini` keeps.
fn made(s: &State, page: usize, row: Row) -> Option<Made> {
    let of = match row {
        Row::Option(o) => game::SETTINGS.iter().find(|d| d.key == s.opts[o].def.key),
        Row::Start(i) => ours::setting_of(extra::STARTS[i].key),
        _ => None,
    }?;
    // (NVIDIA's neural rendering: F10 still has its rows, the launcher of an AMD edition is not to offer them.)
    if of.key.starts_with("neural_rendering") {
        return None;
    }
    let scaler = of.key == "upscaler";
    // (This edition is for AMD's cards: 3x and 4x are Leviak FG's, more is DLSS's alone.)
    let offered = |word: &str| word != "dlss" && !(of.key == generation::TIMES && !matches!(word, "off" | "2x" | "3x" | "4x"));
    let choices: Vec<(usize, &str)> = of.choices.iter().enumerate().filter(|(_, c)| offered(c.text)).map(|(i, c)| (i, c.text)).collect();
    let word = |i: usize, value: &str| match row {
        // (Not the screens of the PC the file is made on.)
        _ if of.key == "monitor" => format!("Monitor {}", value.trim_start_matches('#')),
        // (Nor who makes them in the menu this is made with: the launcher says it of the player's own file.)
        _ if of.key == generation::TIMES => display_choice(Target::Other(""), value),
        Row::Option(_) => text_of(s, row, i + 1),
        Row::Start(n) => {
            let start = &extra::STARTS[n];
            let named = start.values.iter().position(|v| ours::choice_of(start.key, v.0, of) == Some(Some(i)));
            named.map_or_else(|| display_choice(Target::Other(""), value), |at| text_of(s, row, at))
        }
        _ => String::new(),
    };
    let [en, es, pt] = LANGUAGES.map(|tag| i18n::in_language(tag, || (label_of(s, row), about_of(s, row), choices.iter().map(|&(i, v)| word(i, v)).collect::<Vec<_>>())));
    let values = list(&choices.iter().map(|&(_, v)| text(v)).collect::<Vec<_>>());
    // (There is one way to trace: the other word is only good in a file.)
    let amds = list(&choices.iter().filter(|&&(_, v)| !(of.key == "ray_tracing" && v == "software")).map(|&(_, v)| text(v)).collect::<Vec<_>>());
    // A ray-tracing mode puts its rows back to default, as F10 does.
    let implies = if of.key == RT_MODE {
        let rows = object(&leviak_game::presets::RT_MODES.map(|(key, _)| (key, text("default"))));
        object(&std::iter::once("default").chain(choices.iter().map(|&(_, v)| v)).map(|v| (v, rows.clone())).collect::<Vec<_>>())
    } else {
        "{}".to_owned()
    };
    let labels = |words: &[String]| object(&choices.iter().zip(words).map(|(&(_, v), w)| (v, text(w))).collect::<Vec<_>>());
    let layer_default = if scaler { Some("fsr") } else { of.target.layer_default() };
    let (apply, reason) = match of.when {
        game::When::Start(why) => ("restart", Some(why)),
        game::When::Now | game::When::Reset => ("live", None),
    };
    let rays = matches!(of.key, "ray_tracing" | "rt_preset" | "bvh_quality" | "distant_rt_shadows" | "steady_light" | "path_tracing") || of.key.starts_with("rt_");
    let json = object(&[
        ("key", text(of.key)),
        ("group", text(GROUPS.get(page).copied().unwrap_or("overlay"))),
        ("section", text(crate::settings::section_of(of))),
        ("label", object(&[("en", text(&en.0)), ("es", text(&es.0)), ("pt", text(&pt.0))])),
        ("about", object(&[("en", text(&en.1)), ("es", text(&es.1)), ("pt", text(&pt.1))])),
        ("type", text("choice")),
        ("values", values.clone()),
        ("value_labels", object(&[("en", labels(&en.2)), ("es", labels(&es.2)), ("pt", labels(&pt.2))])),
        ("offers", object(&[("amd", amds)])),
        ("default", text("default")),
        ("layer_default", or_null(layer_default)),
        ("apply", text(apply)),
        ("restart_reason", or_null(reason)),
        ("prepare", "false".into()),
        ("requires", object(&[("vendor", "null".into()), ("rt", rays.to_string())])),
        ("force_env", or_null(of.env)),
        ("alias_env", "null".into()),
        ("views", list(&[text("launcher"), text("f10")])),
        // (How many generated pictures there are is one row, and who makes the 2x is for the view with everything: here as there.)
        ("level", text(if of.page == game::Page::Untested || of.key == generation::BY { "advanced" } else { "basic" })),
        ("read_only", "false".into()),
        ("implies", implies),
    ]);
    let mut read = vec![en.0, en.1, es.0, es.1, pt.0, pt.1];
    read.extend(en.2.into_iter().chain(es.2).chain(pt.2));
    read.extend(choices.iter().map(|&(_, v)| v.to_owned()));
    read.extend(layer_default.into_iter().chain(reason).map(str::to_owned));
    Some(Made { key: of.key, json, read })
}

/// A row the menu's own file keeps: those of the F9 panel, and the filter of the textures.
fn menus(s: &State, n: usize, group: &str) -> Made {
    let start = &extra::STARTS[n];
    let row = Row::Start(n);
    // (An empty value is the default's, as a line that is not there.)
    let choices: Vec<(usize, &str)> = start.values.iter().enumerate().map(|(i, v)| (i, v.0)).filter(|(_, v)| !v.is_empty()).collect();
    let said = LANGUAGES.map(|tag| i18n::in_language(tag, || (label_of(s, row), about_of(s, row), choices.iter().map(|&(i, _)| text_of(s, row, i)).collect::<Vec<_>>())));
    let values = list(&choices.iter().map(|&(_, v)| text(v)).collect::<Vec<_>>());
    let in_each = |of: &dyn Fn(usize) -> String| object(&[("en", of(0)), ("es", of(1)), ("pt", of(2))]);
    let labels = |i: usize| object(&choices.iter().zip(&said[i].2).map(|(&(_, v), w)| (v, text(w))).collect::<Vec<_>>());
    let layer_default = Some(start.values[0].0).filter(|v| !v.is_empty());
    let json = object(&[
        ("key", text(start.key)),
        ("group", text(group)),
        ("section", text(MENUS_OWN)),
        ("label", in_each(&|i| text(&said[i].0))),
        ("about", in_each(&|i| text(&said[i].1))),
        ("type", text("choice")),
        ("values", values.clone()),
        ("value_labels", in_each(&labels)),
        ("offers", object(&[("amd", values)])),
        ("default", text("default")),
        ("layer_default", or_null(layer_default)),
        ("apply", text(if start.key == "aniso" { "restart" } else { "live" })),
        ("restart_reason", "null".into()),
        ("prepare", "false".into()),
        ("requires", object(&[("vendor", "null".into()), ("rt", "false".into())])),
        ("force_env", or_null(start.first)),
        ("alias_env", "null".into()),
        ("views", list(&[text("launcher"), text("f10")])),
        ("level", text("basic")),
        ("read_only", "false".into()),
        ("implies", "{}".into()),
    ]);
    let mut read: Vec<String> = said.iter().flat_map(|w| [w.0.clone(), w.1.clone()]).collect();
    read.extend(said.into_iter().flat_map(|w| w.2));
    Made { key: start.key, json, read }
}

/// The schema, its rows, and the rows of F10 that are kept in neither file.
fn schema() -> (String, Vec<Made>, Vec<&'static str>) {
    let opts = SETTINGS.iter().map(|def| Opt { def, wanted: None, running: None, title: None, env: None, ready: true }).collect();
    let s = State { path: std::env::temp_dir().join("no-such-settings.ini"), file: file::File::parse(""), opts, menu: Menu::default(), live: true };
    let (mut all, mut left, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
    for page in 0..CONTROLS {
        for row in rows(&s, page) {
            let made = match row {
                Row::Start(n) if extra::STARTS[n].key == "aniso" => Some(menus(&s, n, GROUPS[page])),
                _ => made(&s, page, row),
            };
            match made {
                Some(made) if seen.insert(made.key) => all.push(made),
                Some(_) => {}
                None => left.push(key_of(&s, row)),
            }
        }
    }
    // The F9 panel's, in F10's order.
    for key in MORE.iter().find(|(page, _)| *page == PANEL).map_or(&[][..], |(_, keys)| keys) {
        let Some(n) = extra::start(key) else { continue };
        let row = Row::Start(n);
        let made = if ours::setting_of(key).is_some() { made(&s, PANEL, row) } else { Some(menus(&s, n, "overlay")) };
        all.extend(made.filter(|made| seen.insert(made.key)));
    }
    let groups: Vec<String> = (0..CONTROLS)
        .chain([PANEL])
        .map(|page| {
            let [key, english, ..] = CATEGORIES[page];
            let [en, es, pt] = LANGUAGES.map(|tag| i18n::in_language(tag, || text(tr(key, english))));
            format!("    {}", object(&[("id", text(GROUPS.get(page).copied().unwrap_or("overlay"))), ("label", object(&[("en", en), ("es", es), ("pt", pt)]))]))
        })
        .collect();
    let settings: Vec<String> = all.iter().map(|m| format!("    {}", m.json)).collect();
    let json = format!(
        "{{\n  \"schema\": 1,\n  \"engine\": {},\n  \"file\": \"settings.ini\",\n  \"groups\": [\n{}\n  ],\n  \"settings\": [\n{}\n  ]\n}}\n",
        text(ENGINE),
        groups.join(",\n"),
        settings.join(",\n")
    );
    (json, all, left)
}

#[test]
fn the_launcher_gets_what_f10_keeps_in_settings_ini() {
    let (json, all, left) = schema();
    let keys: BTreeSet<&str> = all.iter().map(|m| m.key).collect();
    for key in ["image_preset", "rt_preset", "fps_mode", "ray_tracing", "upscaler", "resolution", "hdr", "hdr_paper_white", "hdr_max_nits", "monitor", "stay_under_screen", "steady_light", "lighting_quality"] {
        assert!(keys.contains(key), "{key}");
    }
    let generation = &all.iter().find(|m| m.key == "frame_generation").unwrap().json;
    assert!(generation.contains(r#""values": ["off", "2x", "3x", "4x"]"#), "{generation}");
    let generator = &all.iter().find(|m| m.key == "frame_generator").unwrap().json;
    assert!(generator.contains(r#""values": ["fsr", "xess", "leviak"]"#), "{generator}");
    // (The launcher makes one row of the two where a Radeon is offered these.)
    assert!(generation.contains(r#""offers": {"amd": ["off", "2x", "3x", "4x"]}"#) && generation.contains(r#""level": "basic""#), "{generation}");
    assert!(generation.contains(r#""en": {"off": "off", "2x": "2x", "3x": "3x", "4x": "4x"}"#), "{generation}");
    assert!(generator.contains(r#""offers": {"amd": ["fsr", "xess", "leviak"]}"#) && generator.contains(r#""level": "advanced""#), "{generator}");
    assert!(!keys.contains(generation::NOTE), "a note is no row");
    let mode = &all.iter().find(|m| m.key == "rt_preset").unwrap().json;
    assert!(mode.contains(r#""values": ["off", "lite", "full", "high", "max"]"#) && mode.contains(r#""max": {"ray_tracing": "default", "#), "{mode}");
    assert!(leviak_game::presets::RT_MODES.iter().all(|(key, _)| keys.contains(key)), "every row of the mode is there");
    let rays = &all.iter().find(|m| m.key == "ray_tracing").unwrap().json;
    assert!(rays.contains(r#""offers": {"amd": ["hardware", "off"]}"#), "{rays}");
    for key in ["language", "reflex", "dlss_preset", "frame_warp", "nvapi_cvv", "neural_rendering", "neural_rendering_scale"] {
        assert!(!keys.contains(key), "{key}");
    }
    // Nothing a player reads names what this edition has none of.
    let mut wrong = Vec::new();
    for m in &all {
        for said in &m.read {
            let low = said.to_lowercase();
            let word = low.split(|c: char| !c.is_alphanumeric()).any(|w| ["nvidia", "dlss", "dlaa", "reflex", "darner", "rtx", "nvapi", "nis", "streamline"].contains(&w));
            if word || low.contains("ray reconstruction") || low.contains("frame warp") {
                wrong.push(format!("{}: {said}", m.key));
            }
        }
        assert!(m.read[..6].iter().all(|said| !said.trim().is_empty() && said != "?"), "{}: a text is missing", m.key);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    println!("schema: {} rows; rows of F10 not kept in settings.ini: {left:?}", all.len());
    let same: Vec<&str> = all.iter().filter(|m| m.read[1] == m.read[3]).map(|m| m.key).collect();
    println!("rows whose Spanish description is the English one: {same:?}");
    if let Some(out) = std::env::var_os("LEVIAK_SCHEMA_OUT") {
        std::fs::write(&out, &json).unwrap();
        println!("schema written: {}", std::path::Path::new(&out).display());
    }
}
