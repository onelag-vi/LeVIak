use crate::os::ONLY_LINUX;
use anyhow::{Result, bail};
use std::path::PathBuf;

/// Never made: see [`crate::os`].
pub struct Display {
    pub relay_socket: PathBuf,
}

impl Display {
    pub fn open() -> Result<Self> {
        bail!(ONLY_LINUX)
    }
}
