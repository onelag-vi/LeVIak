use anyhow::{Context, Result};
pub use iroh::{self, SecretKey};
use std::{fs, io::Write, path::Path};

use iroh::{
    Endpoint,
    address_lookup::{DnsAddressLookup, PkarrResolver},
    endpoint::presets,
};

mod access;
pub mod diagnostics;

pub use access::Access;

pub async fn anonymous() -> Result<Endpoint> {
    Access::check()?;
    Ok(Endpoint::builder(presets::N0)
        .clear_address_lookup()
        .address_lookup(PkarrResolver::n0_dns())
        .address_lookup(DnsAddressLookup::n0_dns())
        .bind()
        .await?)
}

pub fn hosts() -> impl Iterator<Item = iroh::EndpointId> {
    include_str!("../hosts")
        .lines()
        .filter_map(|s| s.split_whitespace().next())
        .map(|s| s.parse().expect("invalid experiment host"))
}
pub fn official() -> Result<iroh::EndpointId> {
    hosts().next().context("no experiments host configured")
}
pub fn key(path: &Path) -> Result<SecretKey> {
    let parent = path.parent().context("missing key directory")?;
    // On Windows the user's own folders are closed to other users already.
    let mut folders = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
    folders.recursive(true).create(parent)?;
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.trim().parse()?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            #[cfg_attr(windows, expect(unused_mut, reason = "only unix sets permissions"))]
            let mut making = tempfile::Builder::new();
            #[cfg(unix)]
            making.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
            let mut file = making.tempfile_in(parent)?;
            write!(
                &mut file,
                "{}",
                key.to_bytes()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )?;
            file.as_file().sync_all()?;
            match file.persist_noclobber(path) {
                Ok(_) => Ok(key),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    Ok(fs::read_to_string(path)?.trim().parse()?)
                }
                Err(e) => Err(e.into()),
            }
        }
        Err(e) => Err(e.into()),
    }
}
