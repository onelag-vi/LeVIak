use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

const NAME: &str = "LeVIak";

#[cfg(windows)]
pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from(r"C:\"))
}

#[cfg(not(windows))]
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

fn folder(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from).filter(|base| base.is_absolute())
}

#[cfg(not(windows))]
fn xdg(variable: &str, fallback: &str) -> PathBuf {
    folder(variable).unwrap_or_else(|| home().join(fallback)).join(NAME)
}

/// The folder that holds the launcher, the engine and everything the player owns, when they are kept together: the
/// one `LEVIAK_HOME` names, or the launcher's own when the engine is beside it.
#[cfg(windows)]
pub fn portable() -> Option<&'static Path> {
    static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        folder("LEVIAK_HOME").or_else(|| {
            let beside = std::env::current_exe().ok()?.parent()?.to_path_buf();
            beside.join("engine").is_dir().then_some(beside)
        })
    })
    .as_deref()
}

/// Only the Windows launcher is kept in one folder with its engine.
#[cfg(not(windows))]
pub fn portable() -> Option<&'static Path> {
    None
}

/// Windows has a folder for what follows the user to other computers and one for what does not.
#[cfg(windows)]
fn xdg(variable: &str, fallback: &str) -> PathBuf {
    if let Some(base) = folder(variable) {
        return base.join(NAME);
    }
    let (roams, within) = match fallback {
        ".config" => (true, ""),
        ".cache" => (false, "cache"),
        ".local/state" => (false, "state"),
        _ => (false, ""),
    };
    if let Some(home) = portable() {
        return match (roams, within) {
            (true, _) => home.join("config"),
            (false, "") => home.to_path_buf(),
            (false, within) => home.join(within),
        };
    }
    let base = if roams {
        folder("APPDATA").unwrap_or_else(|| home().join("AppData/Roaming"))
    } else {
        folder("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData/Local"))
    };
    let ours = base.join(NAME);
    if within.is_empty() { ours } else { ours.join(within) }
}

pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn data_home() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
}

pub fn mods() -> PathBuf {
    data_home().join("mods")
}

/// Where the title's photo mode saves its photos.
pub fn photos() -> PathBuf {
    data_home().join("photos")
}

pub fn cache_home() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn state_home() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}

pub fn config_file() -> PathBuf {
    config_home().join("config.toml")
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Place(PathBuf);

impl Place {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let expanded = match path.strip_prefix("~") {
            Ok(rest) => home().join(rest),
            Err(_) => path,
        };
        Self(std::path::absolute(&expanded).unwrap_or(expanded))
    }
}

impl Deref for Place {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Place {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<Place> for PathBuf {
    fn from(place: Place) -> Self {
        place.0
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.display().fmt(f)
    }
}

impl<'de> Deserialize<'de> for Place {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        PathBuf::deserialize(deserializer).map(Self::new)
    }
}

pub fn configured(key: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config_file()).ok()?;
    let mut at = &toml::Value::Table(text.parse().ok()?);
    for part in key.split('.') {
        at = at.get(part)?;
    }
    Some(Place::new(at.as_str()?).into())
}
