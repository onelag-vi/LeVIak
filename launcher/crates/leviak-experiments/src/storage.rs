use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub use leviak_core::paths::{data_home as data, home, state_home as state};
pub use leviak_link::key;
pub fn root() -> PathBuf {
    data().join("experiments-v1")
}
pub fn cache() -> PathBuf {
    leviak_core::paths::cache_home().join("experiments-v1")
}
pub fn folder(path: &Path) -> Result<()> {
    crate::os::private_folder(path)
        .with_context(|| path.display().to_string())
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn lock(path: &Path) -> Result<Option<fs::File>> {
    Ok(crate::os::lock(path)?)
}

pub fn experiment(text: &str) -> Result<crate::model::Experiment> {
    Ok(serde_json::from_str(text)?)
}

pub fn record(bytes: &[u8]) -> Result<crate::model::Record> {
    let raw = zstd::bulk::decompress(bytes, crate::wire::RECORD_LIMIT)?;
    Ok(serde_json::from_slice(&raw)?)
}
