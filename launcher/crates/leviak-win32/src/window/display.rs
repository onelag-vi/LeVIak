//! What Windows knows of the displays' brightness, which only DXGI says.

use std::ffi::c_void;
use std::ptr;

use leviak_linux::com::{Guid, Object};

use super::RECT;
use crate::luminance::Luminance;

const FACTORY: Guid =
    Guid(0x770a_ae78, 0xf26f, 0x4dba, [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87]);
const OUTPUT6: Guid =
    Guid(0x0683_46e8, 0xaaec, 0x4b84, [0xad, 0xd7, 0x13, 0x7f, 0x51, 0x3f, 0x77, 0xa1]);

#[link(name = "dxgi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const Guid, out: *mut *mut c_void) -> i32;
}

/// `DXGI_OUTPUT_DESC1`.
#[repr(C)]
#[derive(Default)]
struct Description {
    name: [u16; 32],
    desktop: RECT,
    attached: i32,
    rotation: u32,
    monitor: usize,
    bits: u32,
    color_space: u32,
    primaries: [[f32; 2]; 4],
    min: f32,
    max: f32,
    full_frame: f32,
}

/// The `index`th of what the enumerating method at `slot` lists.
///
/// # Safety
/// The method at `slot` of `from` takes an index and gives an object.
unsafe fn nth(from: &Object, slot: usize, index: u32) -> Option<Object> {
    type Enum = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    let mut out = ptr::null_mut();
    // SAFETY: the caller's contract, and a valid out-pointer.
    unsafe {
        let result = from.method::<Enum>(slot)(from.this(), index, &mut out);
        Object::given(result, out).ok()
    }
}

/// `wp_color_manager_v1`'s number for PQ, which [`Luminance::transfer`] is in.
const PQ: u32 = 11;

fn luminance(display: &Description) -> Luminance {
    const PQ_BT2020: u32 = 12;
    if display.color_space != PQ_BT2020 {
        // An SDR desktop: what the panel could do with HDR on is not what it does.
        return Luminance { max: Some(80.0), reference: Some(80.0), ..Luminance::default() };
    }
    let said = |nits: f32| (nits > 0.0).then_some(nits);
    Luminance {
        target_min: Some(display.min),
        target_max: said(display.max),
        max_cll: said(display.max),
        max_fall: said(display.full_frame),
        transfer: Some(PQ),
        ..Luminance::default()
    }
}

pub(super) fn luminances() -> Result<Vec<(Luminance, String)>, String> {
    const ADAPTERS: usize = 12;
    const OUTPUTS: usize = 7;
    const DESCRIBE: usize = 27;
    let mut factory = ptr::null_mut();
    // SAFETY: an interface's id and a valid out-pointer.
    let factory = unsafe { Object::given(CreateDXGIFactory1(&FACTORY, &mut factory), factory) }
        .map_err(|why| format!("DXGI gives no factory ({why:#x})"))?;
    let mut displays = Vec::new();
    // SAFETY: IDXGIFactory1::EnumAdapters1 and IDXGIAdapter::EnumOutputs.
    let adapters = (0..).map_while(|at| unsafe { nth(&factory, ADAPTERS, at) });
    for adapter in adapters {
        // SAFETY: as above.
        for output in (0..).map_while(|at| unsafe { nth(&adapter, OUTPUTS, at) }) {
            let Ok(output) = output.cast(&OUTPUT6) else {
                continue;
            };
            let mut display = Description::default();
            type Describe = unsafe extern "system" fn(*mut c_void, *mut Description) -> i32;
            // SAFETY: IDXGIOutput6::GetDesc1, and a valid out-pointer.
            let got = unsafe { output.method::<Describe>(DESCRIBE)(output.this(), &mut display) };
            if got >= 0 && display.attached != 0 {
                let name = String::from_utf16_lossy(&display.name);
                displays.push((luminance(&display), name.trim_end_matches('\0').to_owned()));
            }
        }
    }
    if displays.is_empty() { Err("DXGI lists no display".into()) } else { Ok(displays) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_display_with_hdr_on_says_its_panels_brightness() {
        let panel = Description { color_space: 12, min: 0.01, max: 800.0, full_frame: 400.0, ..Description::default() };
        let hdr = luminance(&panel);
        assert_eq!((hdr.target_max, hdr.max_fall, hdr.transfer), (Some(800.0), Some(400.0), Some(PQ)));
        let sdr = luminance(&Description { color_space: 0, ..panel });
        assert_eq!((sdr.target_max, sdr.max, sdr.transfer), (None, Some(80.0), None));
    }

    #[test]
    fn the_displays_are_listed_by_name() {
        // A session without a desktop has none.
        for (_, name) in luminances().unwrap_or_default() {
            assert!(name.starts_with(r"\\.\"), "{name}");
        }
    }
}
