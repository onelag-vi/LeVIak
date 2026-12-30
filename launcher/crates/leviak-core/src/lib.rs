pub mod callback;
pub mod bench_stats;
pub mod gpu;
pub mod config;
pub mod diagnostics;
pub mod console;
pub mod console_overlay;
pub mod heartbeat;
pub mod hud;
pub mod measurement;
pub mod paths;
pub mod picture;
pub mod radv;

/// Puts `file` at `to`, in place of what is there, also while another reads that.
pub fn persist(file: tempfile::NamedTempFile, to: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return leviak_windows::fs::replace(&file.into_temp_path(), to);
    #[cfg(not(windows))]
    file.persist(to).map(drop).map_err(|error| error.error)
}
