//! LeVIak is not installed here: it runs from where it was built.

use std::path::Path;

use super::{Args, Installed};
use crate::run::failure::Failure;

fn refused() -> Failure {
    Failure::Requirement(crate::desktop::NO_INSTALL.unwrap_or_default().into())
}

pub fn install(_: &Args) -> Result<Installed, Failure> {
    Err(refused())
}

pub fn activate(_: &Path) -> Result<(), Failure> {
    Err(refused())
}
