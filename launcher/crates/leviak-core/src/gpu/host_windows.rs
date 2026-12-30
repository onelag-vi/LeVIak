//! The graphics cards, as DXGI lists them.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use leviak_windows::com::{Guid, Object};

use super::Gpu;

const FACTORY: Guid = Guid(0x770a_ae78, 0xf26f, 0x4dba, [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87]);
const DEVICE: Guid = Guid(0x54ec_77fa, 0x1377, 0x44e6, [0x8c, 0x32, 0x88, 0xfd, 0x5f, 0x44, 0xc8, 0x4c]);
const SOFTWARE: u32 = 2;

#[link(name = "dxgi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const Guid, out: *mut *mut c_void) -> i32;
}

/// `DXGI_ADAPTER_DESC1`.
#[repr(C)]
struct Description {
    name: [u16; 128],
    vendor: u32,
    device: u32,
    subsystem: u32,
    revision: u32,
    dedicated: usize,
    dedicated_system: usize,
    shared: usize,
    luid: [u32; 2],
    flags: u32,
}

/// Each adapter once, the one of the primary display first. One card is listed again for each
/// virtual display that draws with it, so alike ones count as one: a card is asked for by its ids.
fn adapters() -> Vec<(Object, Description)> {
    type At = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type Describe = unsafe extern "system" fn(*mut c_void, *mut Description) -> i32;
    let mut out = std::ptr::null_mut();
    // SAFETY: an id and a valid out-pointer, which is given a reference.
    let Ok(factory) = (unsafe { Object::given(CreateDXGIFactory1(&FACTORY, &mut out), out) }) else {
        return Vec::new();
    };
    let mut found: Vec<(Object, Description)> = Vec::new();
    for index in 0.. {
        let mut out = std::ptr::null_mut();
        // SAFETY: `IDXGIFactory1::EnumAdapters1`, which gives a reference or fails past the last.
        let adapter = unsafe { Object::given(factory.method::<At>(12)(factory.this(), index, &mut out), out) };
        let Ok(adapter) = adapter else { break };
        // SAFETY: plain numbers.
        let mut about: Description = unsafe { std::mem::zeroed() };
        // SAFETY: `IDXGIAdapter1::GetDesc1`, with a valid out-pointer.
        if unsafe { adapter.method::<Describe>(10)(adapter.this(), &mut about) } < 0 || about.flags & SOFTWARE != 0 {
            continue;
        }
        let key = |a: &Description| (a.vendor, a.device, a.subsystem, a.revision, a.dedicated);
        if found.iter().all(|(_, other)| key(other) != key(&about)) {
            found.push((adapter, about));
        }
    }
    found
}

pub fn gpus() -> Vec<Gpu> {
    let mut found: Vec<Gpu> = adapters()
        .iter()
        .enumerate()
        .map(|(at, (_, about))| Gpu {
            sysfs: PathBuf::new(),
            vendor: about.vendor,
            device: format!("{:#06x}", about.device),
            revision: format!("{:#04x}", about.revision),
            boot: at == 0,
            memory: about.dedicated as u64,
        })
        .collect();
    // In an order that does not change with the primary display.
    found.sort_by(|a, b| (a.vendor, &a.device, &a.revision).cmp(&(b.vendor, &b.device, &b.revision)));
    found
}

/// The version of the driver of the first card of `vendor`, as the device manager shows it.
pub fn driver_version(vendor: u32) -> Option<String> {
    type Support = unsafe extern "system" fn(*mut c_void, *const Guid, *mut i64) -> i32;
    let (adapter, _) = adapters().into_iter().find(|(_, about)| about.vendor == vendor)?;
    let mut version = 0i64;
    // SAFETY: `IDXGIAdapter::CheckInterfaceSupport`, with an id and a valid out-pointer.
    let result = unsafe { adapter.method::<Support>(9)(adapter.this(), &DEVICE, &mut version) };
    let part = |at: u32| version >> at & 0xFFFF;
    (result >= 0).then(|| format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_listed_once_with_its_ids_its_memory_and_its_driver() {
        let found = gpus();
        for gpu in &found {
            assert!(gpu.vendor != 0 && gpu.device_id().is_some_and(|id| id != 0), "{gpu:?}");
            assert!(driver_version(gpu.vendor).is_some_and(|version| !version.starts_with("0.")), "{gpu:?}");
        }
        assert!(found.iter().filter(|gpu| gpu.boot).count() == usize::from(!found.is_empty()));
        eprintln!("{found:?} {:?}", found.first().and_then(|gpu| driver_version(gpu.vendor)));
    }
}

/// How much of the card's memory the CPU can reach at once. DXGI does not say.
pub fn pci_window(_: &Path) -> Option<u64> {
    None
}

/// The links between the card and the processor: DXGI does not say.
pub fn pcie_ends(_: &Path) -> Vec<(PathBuf, u32, u32)> {
    Vec::new()
}
