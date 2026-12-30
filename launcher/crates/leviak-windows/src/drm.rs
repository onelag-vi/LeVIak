//! What Linux's amdgpu driver says of its card, which nothing on Windows does.

/// The card's ids as its driver numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmdgpuDeviceInfo {
    pub device_id: u32,
    pub chip_rev: u32,
    pub external_rev: u32,
    pub pci_rev: u32,
    pub family: u32,
}

pub fn amdgpu_device_info_at_pci(_pci_slot: &str) -> Option<AmdgpuDeviceInfo> {
    None
}

pub fn amdgpu_shares_ram_at_pci(_pci_slot: &str) -> Option<bool> {
    None
}

/// A monitor in use.
#[derive(Clone, Debug)]
pub struct ConnectorInfo {
    /// As `display.monitor` has it: `\\.\DISPLAY1`.
    pub name: String,
    /// Windows says it of none here.
    pub vrr_capable: Option<bool>,
    pub refresh_hz: Option<u32>,
}

/// `DISPLAY_DEVICEW`.
#[repr(C)]
struct Device {
    size: u32,
    name: [u16; 32],
    text: [u16; 128],
    state: u32,
    id: [u16; 128],
    key: [u16; 128],
}

/// `DEVMODEW`, of which only the refresh rate is used.
#[repr(C)]
struct Mode {
    name: [u16; 32],
    versions: [u16; 2],
    size: u16,
    extra: u16,
    fields: [u32; 28],
    frequency: u32,
    rest: [u32; 8],
}

const _: () = assert!(size_of::<Device>() == 840 && size_of::<Mode>() == 220 && std::mem::offset_of!(Mode, frequency) == 184);

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumDisplayDevicesW(of: *const u16, number: u32, out: *mut Device, flags: u32) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, mode: u32, out: *mut Mode) -> i32;
}

pub fn connected_connectors() -> Vec<ConnectorInfo> {
    const IN_USE: u32 = 1;
    const CURRENT: u32 = u32::MAX;
    let mut all = Vec::new();
    for number in 0.. {
        // SAFETY: zeroes are valid values of plain numbers.
        let mut device: Device = unsafe { std::mem::zeroed() };
        device.size = size_of::<Device>() as u32;
        // SAFETY: an out-pointer of the size it states.
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), number, &mut device, 0) } == 0 {
            break;
        }
        if device.state & IN_USE == 0 {
            continue;
        }
        // SAFETY: as above.
        let mut mode: Mode = unsafe { std::mem::zeroed() };
        mode.size = size_of::<Mode>() as u16;
        // SAFETY: the name Windows gave, which ends in a zero, and an out-pointer of the size it states.
        let known = unsafe { EnumDisplaySettingsW(device.name.as_ptr(), CURRENT, &mut mode) } != 0;
        let len = device.name.iter().position(|&c| c == 0).unwrap_or(device.name.len());
        all.push(ConnectorInfo {
            name: String::from_utf16_lossy(&device.name[..len]),
            vrr_capable: None,
            // 0 and 1 stand for the screen's own rate, which is not told.
            refresh_hz: (known && mode.frequency > 1).then_some(mode.frequency),
        });
    }
    all
}

/// A target or a source of `DISPLAYCONFIG_PATH_INFO`: its adapter, then its number there.
#[repr(C)]
#[derive(Clone, Copy)]
struct Place {
    adapter: [u32; 2],
    id: u32,
}

/// `DISPLAYCONFIG_PATH_INFO`, of which only the two ends are used.
#[repr(C)]
#[derive(Clone, Copy)]
struct Path {
    source: Place,
    source_rest: [u32; 2],
    target: Place,
    target_rest: [u32; 10],
}

/// `DISPLAYCONFIG_SOURCE_DEVICE_NAME` and `DISPLAYCONFIG_TARGET_DEVICE_NAME`, up to the end of
/// the name: `BEFORE` numbers come between it and the header, `AFTER` characters after it.
#[repr(C)]
struct Named<const BEFORE: usize, const LEN: usize, const AFTER: usize> {
    kind: u32,
    size: u32,
    of: Place,
    before: [u32; BEFORE],
    name: [u16; LEN],
    after: [u16; AFTER],
}

const _: () = assert!(size_of::<Path>() == 72);
const _: () = assert!(size_of::<Named<0, 32, 0>>() == 84 && size_of::<Named<4, 64, 128>>() == 420);

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDisplayConfigBufferSizes(flags: u32, paths: *mut u32, modes: *mut u32) -> i32;
    fn QueryDisplayConfig(
        flags: u32,
        paths_len: *mut u32,
        paths: *mut Path,
        modes_len: *mut u32,
        modes: *mut [u64; 8],
        topology: *mut u32,
    ) -> i32;
    fn DisplayConfigGetDeviceInfo(packet: *mut u32) -> i32;
}

fn named<const BEFORE: usize, const LEN: usize, const AFTER: usize>(kind: u32, of: Place) -> Option<String> {
    let size = size_of::<Named<BEFORE, LEN, AFTER>>() as u32;
    let mut out = Named::<BEFORE, LEN, AFTER> {
        kind,
        size,
        of,
        before: [0; BEFORE],
        name: [0; LEN],
        after: [0; AFTER],
    };
    // SAFETY: the structure the kind names, of the size it states.
    if unsafe { DisplayConfigGetDeviceInfo((&raw mut out).cast()) } != 0 {
        return None;
    }
    let len = out.name.iter().position(|&c| c == 0).unwrap_or(LEN);
    (len > 0).then(|| String::from_utf16_lossy(&out.name[..len]))
}

/// What each monitor in use calls itself, by [`ConnectorInfo::name`]. Monitors that show the same
/// picture have one name there, and then none here unless they are of one kind.
pub fn connector_display_names() -> std::collections::HashMap<String, String> {
    const IN_USE: u32 = 2;
    const SOURCE_NAME: u32 = 1;
    const TARGET_NAME: u32 = 2;
    let mut names = std::collections::HashMap::<String, Option<String>>::new();
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: zeroes are valid values of plain numbers, and the rooms are of the lengths given.
    let paths = unsafe {
        if GetDisplayConfigBufferSizes(IN_USE, &mut paths, &mut modes) != 0 {
            return Default::default();
        }
        let mut found = vec![std::mem::zeroed::<Path>(); paths as usize];
        let mut other = vec![[0; 8]; modes as usize];
        let status =
            QueryDisplayConfig(IN_USE, &mut paths, found.as_mut_ptr(), &mut modes, other.as_mut_ptr(), std::ptr::null_mut());
        if status != 0 {
            return Default::default();
        }
        found.truncate(paths as usize);
        found
    };
    for path in paths {
        let Some(port) = named::<0, 32, 0>(SOURCE_NAME, path.source) else { continue };
        let Some(name) = named::<4, 64, 128>(TARGET_NAME, path.target) else { continue };
        names
            .entry(port)
            .and_modify(|known| {
                if known.as_ref() != Some(&name) {
                    *known = None;
                }
            })
            .or_insert(Some(name));
    }
    names.into_iter().filter_map(|(port, name)| Some((port, name?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_monitor_is_one_in_use() {
        let known: Vec<_> = connected_connectors().into_iter().map(|monitor| monitor.name).collect();
        for (port, name) in connector_display_names() {
            assert!(known.contains(&port), "{port}: {name}");
            assert!(!name.trim().is_empty(), "{port}");
        }
    }

    #[test]
    fn every_monitor_in_use_has_a_name_and_a_plausible_rate() {
        for monitor in connected_connectors() {
            assert!(monitor.name.starts_with(r"\\.\DISPLAY"), "{}", monitor.name);
            assert!(monitor.refresh_hz.is_none_or(|hz| (20..=1000).contains(&hz)), "{:?}", monitor.refresh_hz);
        }
    }
}
