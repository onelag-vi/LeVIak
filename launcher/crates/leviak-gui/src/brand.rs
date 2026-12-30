//! The project's name, from marca/marca.json: written by scripts/aplicar-marca.py.

/// The name the player sees. The texts are written with [`WRITTEN`], which this takes the place of.
pub const NAME: &str = "LeVIak";
/// The name the source's own texts use.
pub const WRITTEN: &str = "LeVIak";
/// The engine this project's is made from.
pub const ENGINE: &str = "leviak-engine";
/// This project's own version, of the launcher and its engine together.
pub const VERSION: &str = "0.2.1";
/// The page its releases come from; empty where there is none, and then nothing is asked.
pub const HOME: &str = "https://github.com/onelag-vi/LeVIak";
/// The page that stands in for it, with the same releases; empty where there is none.
pub const BACKUP: &str = "https://git.gtahub.pk/Onelag/LeVIak";
/// Where the players meet; empty where there is no such place.
pub const COMMUNITY: &str = "https://discord.gg/QxQKeqNNUE";
/// The Ed25519 key each release is signed with (base64): one without that signature is not installed.
pub const RELEASE_KEY: &str = "F9dbQiAJ62U7gZrps2NW2MjsZhxQGQjv5d+J9ySqCiA=";
