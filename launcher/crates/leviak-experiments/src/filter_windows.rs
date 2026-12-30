use crate::os::ONLY_LINUX;
use anyhow::{Result, bail};
use tokio::process::Command;

pub fn install(_cmd: &mut Command, _benchmark: bool) -> Result<()> {
    bail!(ONLY_LINUX)
}
