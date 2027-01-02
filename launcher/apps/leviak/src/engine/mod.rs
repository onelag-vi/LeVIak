//! The engine that runs the title when it is a program of its own: victory-bogdy (GPL-3.0), which answers the title in
//! Direct3D 12, kept in the `engine` folder beside the launcher. The launcher keeps its settings in the engine's own
//! `settings.ini`, by the engine's schema (`docs/settings-v3.md` in its source), and starts it by itself ([`play`]).

mod achievements;
pub mod first;
pub mod ini;
pub mod levels;
pub mod machine;
pub mod map_link;
pub mod mods;
pub mod pc;
pub mod play;
pub mod saves;
pub mod schema;
pub mod sessions;
pub mod updates;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use leviak_core::config::Entry;
use leviak_gui::lang::{tr, tr_fill};
use schema::Schema;

use crate::run::failure::{At, Failure};

/// The title's id, the name of its folder under the saves.
const TITLE: &str = "7952987A";

/// The engine's file of what its own menu keeps, beside `settings.ini`: the F9 panel, the filter of the textures.
const MENU_FILE: &str = "menu_style.ini";

/// What a start needs, and the engine's words for a file that is missing.
const NEEDED: [&str; 7] = [
    "leviak-engine.exe",
    "scripts\\default-settings.ini",
    "scripts\\settings.schema.json",
    "D3D12\\D3D12Core.dll",
    "fsr\\amd_fidelityfx_loader_dx12.dll",
    "fsr\\amd_fidelityfx_upscaler_dx12.dll",
    "SDL3.dll",
];

pub struct Engine {
    root: PathBuf,
    schema: Option<Schema>,
}

/// The engine beside the launcher, or `None` where the launcher runs the title itself.
pub fn current() -> Option<&'static Engine> {
    static FOUND: OnceLock<Option<Engine>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let root = leviak_core::paths::portable()?.join("engine");
            root.is_dir().then(|| Engine::at(root))
        })
        .as_ref()
}

impl Engine {
    fn at(root: PathBuf) -> Self {
        let schema = match Schema::read(&root.join("scripts").join("settings.schema.json")) {
            Ok(schema) => Some(schema),
            Err(why) => {
                tracing::warn!("the engine's settings are not shown: {why}");
                None
            }
        };
        Self { root, schema }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn schema(&self) -> Option<&Schema> {
        self.schema.as_ref()
    }

    /// The engine's name and version, as Requirements shows them.
    pub fn name(&self) -> String {
        match &self.schema {
            Some(schema) => tr_fill("Engine {0}", &[&schema.engine]),
            None => tr("Engine"),
        }
    }

    /// The files a start needs that are not there.
    pub fn missing(&self) -> Vec<&'static str> {
        NEEDED.into_iter().filter(|file| !self.root.join(file).is_file()).collect()
    }

    /// The settings the engine ships for a first start.
    fn first_settings(&self) -> PathBuf {
        self.root.join("scripts").join("default-settings.ini")
    }

    /// The engine's settings for the profile that keeps its saves in `saves`: what its menu keeps by itself, then settings.ini, whose value
    /// counts for a key in both.
    pub fn settings(&self, saves: &Path) -> String {
        let load = |file: PathBuf, first: &Path| {
            ini::load(&file, first).unwrap_or_else(|why| {
                tracing::warn!("{}: {why}", file.display());
                String::new()
            })
        };
        load(title_folder(saves).join(MENU_FILE), Path::new("")) + "\n" + &load(settings_file(saves), &self.first_settings())
    }

    /// Writes settings of the engine's, each by its key in the launcher.
    pub fn write(&self, saves: &Path, changes: &[(&str, Option<&toml::Value>)]) -> Result<(), Failure> {
        let Some(schema) = &self.schema else { return Ok(()) };
        let changes = changes.iter().flat_map(|(key, value)| schema.changes(key, *value));
        let (menus, changes): (Vec<ini::Change>, Vec<ini::Change>) = changes.partition(|(section, ..)| section == schema::MENUS_OWN);
        if !menus.is_empty() {
            // That file has no sections.
            let menus: Vec<ini::Change> = menus.into_iter().map(|(_, key, value)| (String::new(), key, value)).collect();
            let file = title_folder(saves).join(MENU_FILE);
            ini::write(&file, Path::new(""), &menus).at(file.display())?;
        }
        if changes.is_empty() {
            return Ok(());
        }
        let file = settings_file(saves);
        ini::write(&file, &self.first_settings(), &changes).at(file.display())
    }

    /// The sizes the engine draws at.
    pub fn sizes(&self) -> Vec<(u32, u32)> {
        let size = |value: &String| value.split_once('x').and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
        let row = self.schema.as_ref().and_then(|schema| schema.row("engine.resolution"));
        row.map_or_else(Vec::new, |row| row.values().iter().filter_map(size).collect())
    }

    /// Gives a player's first start its settings, at the size `picked` or the one that suits `pc`. A file that is there is never changed.
    pub fn begin(&self, saves: &Path, pc: &first::Pc, picked: Option<(u32, u32)>) -> Result<(), Failure> {
        let file = settings_file(saves);
        if file.is_file() {
            return Ok(());
        }
        ini::write(&file, &self.first_settings(), &pc.changes(picked, &self.sizes())).at(file.display())
    }

    /// The section `key` shows under in Settings, and its place there. The launcher's own rows lead their group.
    pub fn place(&self, key: &str) -> Option<((usize, usize), &'static str)> {
        if let Some(at) = OWN.iter().position(|(own, ..)| *own == key) {
            return Some(((0, at), OWN[at].2));
        }
        self.schema.as_ref()?.place(key)
    }
}

/// The launcher's settings that still mean something with an engine of its own: each one's group and section.
const OWN: [(&str, &str, &str); 5] = [
    ("game", "General", "Title"),
    ("title.console", "General", "Title"),
    ("paths.saves", "Paths", "Paths"),
    ("paths.cache", "Paths", "Paths"),
    ("paths.logs", "Paths", "Paths"),
];

/// `entry`, one of the launcher's settings, as it shows with an engine of its own, if it does.
pub fn own(mut entry: Entry) -> Option<Entry> {
    let (_, group, _) = OWN.into_iter().find(|(key, ..)| *key == entry.key)?;
    entry.group = group;
    if entry.key == "game" {
        entry.help = "";
    }
    Some(entry)
}

/// The title's folder under a profile's saves.
pub fn title_folder(saves: &Path) -> PathBuf {
    saves.join(TITLE)
}

/// The engine's settings for the profile that keeps its saves in `saves`.
pub fn settings_file(saves: &Path) -> PathBuf {
    title_folder(saves).join("settings.ini")
}
