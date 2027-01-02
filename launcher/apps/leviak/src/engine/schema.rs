//! The engine's settings, as rows of the launcher's Settings: which there are, their words, and where each one shows.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use leviak_core::config::{Choice, Entry, Shape, Source};
use leviak_gui::lang::{current, tr};
use serde::Deserialize;

use super::ini::{self, Change};

/// What the launcher puts before an engine setting's key, beside its own keys.
pub const PREFIX: &str = "engine.";
/// The value that leaves a setting to the engine, or to the title.
const DEFAULT: &str = "default";

/// The groups of Settings with this engine, in the order the sidebar lists them.
pub const GROUPS: [&str; 10] =
    ["General", "Display", "Upscaling", "Performance", "Image", "Ray tracing", "Textures", "Overlays", "Input", "Paths"];
/// The group behind "Dev options": the title's settings whose effect here the engine's authors have not measured.
pub const EXPERT: &str = "Fine tuning";

/// The section of the rows the engine's menu keeps in a file of its own.
pub const MENUS_OWN: &str = "menu_style";

type Words = BTreeMap<String, String>;

#[derive(Debug, Deserialize)]
pub struct Schema {
    pub engine: String,
    settings: Vec<Row>,
}

#[derive(Debug, Deserialize)]
pub struct Row {
    pub key: String,
    group: String,
    section: String,
    label: Words,
    about: Words,
    values: Vec<String>,
    value_labels: BTreeMap<String, Words>,
    offers: BTreeMap<String, Vec<String>>,
    layer_default: Option<String>,
    apply: String,
    prepare: bool,
    force_env: Option<String>,
    views: Vec<String>,
    read_only: bool,
    implies: BTreeMap<String, Words>,
}

/// `text` kept for as long as the launcher runs, once however often it is asked for.
fn kept(text: &str) -> &'static str {
    static KEPT: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Mutex::default);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&text) = kept.get(text) {
        return text;
    }
    let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
    kept.insert(text);
    text
}

/// The schema's name for the launcher's language.
fn language() -> &'static str {
    if current().starts_with("pt") { "pt" } else { "en" }
}

fn words(all: &Words) -> &str {
    all.get(language()).or_else(|| all.get("en")).map_or("", String::as_str)
}

impl Schema {
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
        serde_json::from_str(&text).map_err(|why| format!("{}: {why}", path.display()))
    }

    fn shown(&self) -> impl Iterator<Item = &Row> {
        self.settings.iter().filter(|row| !row.read_only && row.views.iter().any(|view| view == "launcher"))
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        let key = key.strip_prefix(PREFIX)?;
        self.settings.iter().find(|row| row.key == key)
    }

    /// The rows with the values `text`, the engine's settings.ini, gives them. `own` is the layer a value set there
    /// belongs to.
    pub fn entries(&self, text: &str, own: &Source) -> Vec<Entry> {
        // (The menu's own file has nothing after the sign for a row left alone.)
        self.shown().map(|row| row.entry(ini::value(text, &row.key).filter(|value| !value.is_empty()).unwrap_or(DEFAULT), own)).collect()
    }

    /// What the row `key`, without the launcher's prefix, calls `value`; the engine's own default where it was left alone.
    pub fn word(&self, key: &str, value: &str) -> Option<String> {
        let row = self.settings.iter().find(|row| row.key == key)?;
        Some(row.label_of(if value == DEFAULT { row.default()? } else { value }))
    }

    /// A row's section, and the places of that section in its group and of the row in the section.
    pub fn place(&self, key: &str) -> Option<((usize, usize), &'static str)> {
        let row = self.row(key)?;
        let (group, section) = row.home();
        let mut sections: Vec<&str> = Vec::new();
        for other in self.shown().map(Row::home).filter(|home| home.0 == group) {
            if !sections.contains(&other.1) {
                sections.push(other.1);
            }
        }
        let at = sections.iter().position(|name| *name == section)?;
        let within = self.shown().position(|other| other.key == row.key)?;
        // The launcher's own rows lead a group.
        Some(((at + 1, within), section))
    }

    /// What writing `value` to `key` changes in settings.ini: the row, and the rows a preset sets with it.
    pub fn changes(&self, key: &str, value: Option<&toml::Value>) -> Vec<Change> {
        let Some(row) = self.row(key) else { return Vec::new() };
        let value = match value {
            Some(toml::Value::Boolean(on)) => if *on { "on" } else { "off" }.to_owned(),
            Some(toml::Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => DEFAULT.to_owned(),
        };
        let value = if row.section == MENUS_OWN && value == DEFAULT { String::new() } else { value };
        let along = row.implies.get(&value).into_iter().flatten().filter_map(|(key, value)| {
            let row = self.settings.iter().find(|row| row.key == *key)?;
            Some((row.section.clone(), key.clone(), value.clone()))
        });
        std::iter::once((row.section.clone(), row.key.clone(), value.clone())).chain(along).collect()
    }

    /// The variable that holds `key` at a value for one start, whatever settings.ini says.
    pub fn force(&self, key: &str) -> Option<&str> {
        self.settings.iter().find(|row| row.key == key).and_then(|row| row.force_env.as_deref())
    }
}

impl Row {
    /// Whether the card is offered `value`, or it leaves the row to the engine.
    #[cfg(test)]
    pub fn takes(&self, value: &str) -> bool {
        value == DEFAULT || self.offers.get("amd").unwrap_or(&self.values).iter().any(|own| own == value)
    }

    /// The value the engine takes when the player set none, where it is one of the row's.
    pub fn default(&self) -> Option<&str> {
        self.layer_default.as_deref().filter(|value| self.values.iter().any(|own| own == value))
    }

    /// The values it may have.
    pub fn values(&self) -> &[String] {
        &self.values
    }

    fn switch(&self) -> bool {
        let mut values: Vec<&str> = self.values.iter().map(String::as_str).collect();
        values.sort_unstable();
        // Without a default of the engine's own there are three states: on, off and the title's.
        values == ["off", "on"] && matches!(self.layer_default.as_deref(), Some("on" | "off"))
    }

    fn label_of(&self, value: &str) -> String {
        let shown = self.value_labels.get(language()).and_then(|labels| labels.get(value)).map_or(value, String::as_str);
        let shown = if shown == value { tr(value) } else { shown.to_owned() };
        // The engine writes the makers' names in small letters.
        match shown.as_str() {
            "fsr" | "dlss" => return shown.to_uppercase(),
            "xess" => return "XeSS".to_owned(),
            _ => {}
        }
        let mut letters = shown.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
    }

    /// Where the row shows: its group and its section there.
    fn home(&self) -> (&'static str, &'static str) {
        let key = self.key.as_str();
        if self.group == "untested" {
            let part = |parts: &[&str]| parts.iter().any(|part| key.contains(part));
            let section = if key.starts_with("texture_") {
                "Texture distance"
            } else if part(&["shadow"]) {
                "Shadows"
            } else if part(&["water"]) {
                "Water"
            } else if part(&["people_", "vehicle", "weapon", "hair", "fur", "damage"]) {
                "People and vehicles"
            } else {
                "Rendering"
            };
            return (EXPERT, section);
        }
        match (self.section.as_str(), self.group.as_str()) {
            (_, "ray_tracing") => ("Ray tracing", "Ray tracing"),
            (_, "overlay") => ("Overlays", "Performance overlay"),
            (_, "textures") => ("Textures", "Textures"),
            (_, "display") if key.starts_with("hdr") => ("Display", "HDR"),
            (_, "display") if matches!(key, "language" | "game_volume" | "mute_unfocused") => ("General", "In the game"),
            (_, "display") => ("Display", "Window"),
            (_, "upscaling") if key.contains("frame_gen") => ("Upscaling", "Frame generation"),
            (_, "upscaling") => ("Upscaling", "Upscaling"),
            (_, "performance") => ("Performance", "Performance"),
            (_, "image") => ("Image", "Image"),
            _ => ("General", "In the game"),
        }
    }

    fn entry(&self, value: &str, own: &Source) -> Entry {
        let set = value != DEFAULT;
        let (shape, value) = if self.switch() {
            let on = if set { value } else { self.layer_default.as_deref().unwrap_or_default() } == "on";
            (Shape::Switch, toml::Value::Boolean(on))
        } else {
            let offered = self.offers.get("amd").unwrap_or(&self.values);
            let default = self.default().map_or_else(|| tr("Default"), |value| format!("{} ({})", tr("Default"), self.label_of(value).to_lowercase()));
            // A value the card is not offered stays in the list while the file holds it.
            let extra = (set && !offered.iter().any(|own| own == value)).then_some(value);
            let options = std::iter::once(Choice { value: DEFAULT.into(), label: Cow::Owned(default) })
                .chain(offered.iter().map(String::as_str).chain(extra).map(|value| Choice { value: value.into(), label: Cow::Owned(self.label_of(value)) }))
                .collect();
            (Shape::Choice { options, open: false }, toml::Value::from(value))
        };
        let mut help = words(&self.about).to_owned();
        if self.prepare {
            help = format!("{help} {}", tr("Applies at the next start, which prepares the shaders again."));
        } else if self.apply == "restart" {
            help = format!("{help} {}", tr("Applies at the next start."));
        }
        Entry {
            key: format!("{PREFIX}{}", self.key),
            value: Some(value),
            source: if set { own.clone() } else { Source::Default },
            title: words(&self.label).to_owned(),
            help: kept(help.trim()),
            group: self.home().0,
            diagnostic: self.home().0 == EXPERT,
            shape,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEMA: &str = r#"{"schema":1,"engine":"3.1.0","file":"settings.ini","groups":[],"settings":[
        {"key":"picture_mode","group":"display","section":"picture","label":{"en":"Picture mode","pt":"Modo de imagem"},"about":{"en":"The console."},"type":"choice","values":["series-s","series-x"],"value_labels":{"en":{"series-s":"Series S"}},"offers":{"amd":["series-s","series-x"]},"layer_default":"custom","apply":"restart","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_PICTURE_MODE","views":["launcher"],"level":"basic","read_only":false,"implies":{"series-s":{"upscaler":"off"}}},
        {"key":"upscaler","group":"upscaling","section":"picture","label":{"en":"Upscaler"},"about":{"en":"What upscales."},"type":"choice","values":["off","dlss","fsr"],"value_labels":{"en":{"fsr":"FSR"}},"offers":{"amd":["off","fsr"]},"layer_default":"fsr","apply":"live","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_UPSCALER","views":["launcher"],"level":"basic","read_only":false,"implies":{}},
        {"key":"vsync","group":"display","section":"picture","label":{"en":"V-Sync"},"about":{"en":"Waits."},"type":"choice","values":["off","on"],"value_labels":{},"offers":{"amd":["off","on"]},"layer_default":"off","apply":"live","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_VSYNC","views":["launcher"],"level":"basic","read_only":false,"implies":{}},
        {"key":"motion_blur","group":"image","section":"picture","label":{"en":"Motion blur"},"about":{"en":"Blurs."},"type":"choice","values":["off","on"],"value_labels":{},"offers":{"amd":["off","on"]},"layer_default":null,"apply":"live","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_MOTION_BLUR","views":["launcher"],"level":"basic","read_only":false,"implies":{}},
        {"key":"panel_opacity","group":"overlay","section":"picture","label":{"en":"Background opacity"},"about":{"en":"How solid."},"type":"choice","values":["50%","100%"],"value_labels":{},"offers":{"amd":["50%","100%"]},"layer_default":"100%","apply":"live","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_PANEL_OPACITY","views":["launcher"],"level":"basic","read_only":false,"implies":{}},
        {"key":"panel_corner","group":"overlay","section":"menu_style","label":{"en":"Corner"},"about":{"en":"Where."},"type":"choice","values":["top-left","top-right"],"value_labels":{},"offers":{"amd":["top-left","top-right"]},"layer_default":"top-left","apply":"live","prepare":false,"force_env":null,"views":["launcher"],"level":"basic","read_only":false,"implies":{}},
        {"key":"kept_mips","group":"textures","section":"textures","label":{"en":"Kept"},"about":{"en":"MB."},"type":"info","values":[],"value_labels":{},"offers":{"amd":[]},"layer_default":"launcher","apply":"restart","prepare":false,"force_env":"LEVIAKSCRIPT_FORCE_KEPT_MIPS","views":["launcher"],"level":"basic","read_only":true,"implies":{}}
    ]}"#;

    fn schema() -> Schema {
        serde_json::from_str(SCHEMA).unwrap()
    }

    fn entry(text: &str, key: &str) -> Entry {
        schema().entries(text, &Source::File).into_iter().find(|entry| entry.key == format!("{PREFIX}{key}")).unwrap()
    }

    #[test]
    fn a_row_at_default_belongs_to_no_layer_and_a_set_one_to_the_open_one() {
        assert_eq!(entry("", "upscaler").source, Source::Default);
        assert_eq!(entry("upscaler = fsr\n", "upscaler").source, Source::File);
    }

    #[test]
    fn a_choice_offers_default_and_what_the_card_takes_and_keeps_what_the_file_holds() {
        let labels = |entry: &Entry| match &entry.shape {
            Shape::Choice { options, .. } => options.iter().map(|option| option.label.to_string()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(labels(&entry("", "upscaler")), ["Default (fsr)", "Off", "FSR"]);
        assert_eq!(labels(&entry("upscaler = dlss\n", "upscaler")), ["Default (fsr)", "Off", "FSR", "DLSS"]);
    }

    #[test]
    fn on_and_off_make_a_switch_only_where_the_default_is_known() {
        assert_eq!((entry("", "vsync").shape, entry("", "vsync").value), (Shape::Switch, Some(toml::Value::Boolean(false))));
        assert_eq!(entry("vsync = on\n", "vsync").value, Some(toml::Value::Boolean(true)));
        assert!(matches!(entry("", "motion_blur").shape, Shape::Choice { .. }));
    }

    #[test]
    fn a_preset_writes_the_rows_it_stands_for() {
        let changed = schema().changes("engine.picture_mode", Some(&"series-s".into()));
        let changed: Vec<_> = changed.iter().map(|(section, key, value)| (section.as_str(), key.as_str(), value.as_str())).collect();
        assert_eq!(changed, [("picture", "picture_mode", "series-s"), ("picture", "upscaler", "off")]);
        assert_eq!(schema().changes("engine.vsync", Some(&true.into()))[0].2, "on");
        assert_eq!(schema().changes("engine.vsync", None)[0].2, DEFAULT);
        assert_eq!(schema().changes("engine.panel_corner", None), [(MENUS_OWN.to_owned(), "panel_corner".to_owned(), String::new())]);
        assert_eq!(entry("panel_corner = \n", "panel_corner").source, Source::Default);
    }

    #[test]
    fn what_the_player_cannot_change_is_not_shown() {
        assert!(schema().entries("", &Source::File).iter().all(|entry| entry.key != "engine.kept_mips"));
    }

    #[test]
    fn every_row_has_a_place_in_a_group_the_sidebar_lists() {
        let schema = schema();
        for entry in schema.entries("", &Source::File) {
            assert!(GROUPS.contains(&entry.group) || entry.group == EXPERT, "{}: {}", entry.key, entry.group);
            assert!(schema.place(&entry.key).is_some(), "{}", entry.key);
        }
        assert_eq!(entry("", "panel_opacity").group, "Overlays");
    }
}
