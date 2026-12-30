pub mod phase;
pub mod shadows;
pub mod streamed;

use std::path::PathBuf;

#[cfg_attr(windows, path = "gpu/host_windows.rs")]
mod host;

#[cfg(windows)]
pub use host::driver_version;
pub use host::{gpus, pci_window, pcie_ends};

pub const AMD: u32 = 0x1002;
pub const NVIDIA: u32 = 0x10de;
pub const INTEL: u32 = 0x8086;

pub fn pci_table() -> Option<String> {
    ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
}

#[derive(Debug, Clone)]
pub struct Gpu {
    /// Empty on Windows.
    pub sysfs: PathBuf,
    pub vendor: u32,
    pub device: String,
    pub revision: String,
    pub boot: bool,
    pub memory: u64,
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

impl Gpu {
    pub fn device_id(&self) -> Option<u32> {
        hex(&self.device).and_then(|id| u32::try_from(id).ok())
    }
}
