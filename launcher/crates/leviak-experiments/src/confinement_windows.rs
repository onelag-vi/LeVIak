use crate::os::ONLY_LINUX;
use anyhow::{Result, bail};
use std::path::Path;

pub fn restrict(_root: &Path) -> Result<()> {
    bail!(ONLY_LINUX)
}
