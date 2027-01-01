//! Variables somebody set that this version does not read: out of old advice (the engine before this one had some 250 more), or misspelled. The log
//! names them, so nobody looks for what they do.

include!(concat!(env!("OUT_DIR"), "/switches.rs"));

/// Names that are put together while running, by how they begin (`render/warp.rs`).
const BEGIN: &[&str] = &["LEVIAK_FRAME_WARP_"];

/// What leviak.exe reads by the old engine's crates, which the list leaves out: while it makes the programs, and when it looks for Streamline's files.
const BEFORE: &[&str] = &["LEVIAK_EFFICIENCY_MODE", "LEVIAK_STREAMLINE_VERIFY"];

/// Which of `names` are ours and read by nobody. (To Windows a name is the same in small letters.)
fn unread(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut found: Vec<_> = names
        .map(|name| name.to_ascii_uppercase())
        .filter(|name| name.starts_with("LEVIAK_"))
        .filter(|name| READ.binary_search(&name.as_str()).is_err() && !BEFORE.contains(&name.as_str()) && !BEGIN.iter().any(|begin| name.starts_with(begin)))
        .collect();
    found.sort();
    found
}

/// Says them, without what they are set to: that can be a path.
pub fn say() {
    let found = unread(std::env::vars_os().map(|(name, _)| name.to_string_lossy().into_owned()));
    if !found.is_empty() {
        tracing::warn!("set for this program, but this version does not read it: {}", found.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(names: &[&str]) -> Vec<String> {
        unread(names.iter().map(|&name| name.to_owned()))
    }

    #[test]
    fn what_the_engine_before_read_is_named() {
        assert_eq!(of(&["PATH", "LEVIAK_SMALL_CARD_HEADROOM_MB", "LEVIAK_CARD_RESERVE"]), ["LEVIAK_CARD_RESERVE", "LEVIAK_SMALL_CARD_HEADROOM_MB"]);
        assert_eq!(of(&["LEVIAK_PC_RENDER_GPU_UPLAOD"]), ["LEVIAK_PC_RENDER_GPU_UPLAOD"]);
    }

    #[test]
    fn what_is_read_is_not() {
        let read = ["LEVIAK_PC_RENDER_GPU_UPLOAD", "LEVIAK_CARD_RESERVE_MB", "LEVIAK_D3D12_DRED", "LEVIAK_KILLS_GO_ON", "LEVIAK_FRAME_WARP_PITCH", "LEVIAK_STREAMLINE_VERIFY", "leviak_d3d12_dred"];
        assert_eq!(of(&read), [""; 0]);
        assert!(READ.is_sorted() && READ.len() > 300, "{}", READ.len());
    }
}
