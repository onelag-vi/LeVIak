// The interface's number, its structures, its flags and the order of its calls follow AMD's `ffx_antilag2_dx12.h` (Anti-Lag 2 SDK), which carries this
// notice:
//
// Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

//! AMD Radeon Anti-Lag 2: the driver itself holds a tick of the game back. Which of ours runs, and when, is for [`super::low_latency`].
//!
//! `AmdExtD3DCreateInterface` of the driver's `amdxc64.dll`, which it has loaded already, gives `IAmdExtAntiLagApi`. Its one function takes a structure of
//! version 1 (the mode, and a limit of frames that is not used here), nothing (the wait, once a frame and right before the game reads its pads), or a
//! structure of version 2 (what is said of generated pictures). It needs an RX 5000 or newer, and Adrenalin 24.7.1 or newer for Direct3D 12.
//!
//! With generated pictures AMD asks for two more calls: where a frame's own work was handed over ([`frame_is_whole`]), and before each present whether its
//! picture is a generated one ([`picture`]).
//!
//! Written for VIctory Bogdy's earlier engine; the rules beside generated pictures are after pull request 110 there, by arthur-beelen (GPL-3.0),
//! which names iceboerg00 and eikkapine besides.
use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{GUID, Interface, s, w};

const IID_ANTILAG_API: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// `IAmdExtAntiLagApi`: `IUnknown`'s three functions, and its own.
#[repr(C)]
struct Vtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    update: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

/// `APIData_v1`.
#[repr(C)]
struct Mode {
    size: u32,
    version: u32,
    /// 1: on, 2: off.
    mode: u32,
    control: *const u8,
    control_length: u32,
    /// 0: none.
    most_frames: u32,
}

/// `APIData_v2`.
#[repr(C)]
struct Signals {
    size: u32,
    version: u32,
    flags: u32,
    frame: u64,
    rest: [u64; 19],
}

const _: () = assert!(size_of::<Mode>() == 32 && size_of::<Signals>() == 176);

const ON: u32 = 1;
const OFF: u32 = 2;
// `APIData_v2::Flags`, from the lowest bit: two that are not used, and these. (The fifth is for games that read their pads on another thread.)
const FRAME_TYPE: u32 = 1 << 2;
const INTERPOLATED: u32 = 1 << 3;
const END_OF_FRAME: u32 = 1 << 5;

/// The driver's object. It lives as long as the process, as the device does.
struct Api(usize);

impl Api {
    fn update(&self, data: *mut c_void) -> i32 {
        let this = self.0 as *mut c_void;
        // SAFETY: the driver's object, which begins with its table; nothing, or a structure of a version it takes.
        unsafe { ((*(*this.cast::<*const Vtbl>())).update)(this, data) }
    }

    fn mode(&self, on: bool) -> i32 {
        let mut mode = Mode { size: size_of::<Mode>() as u32, version: 1, mode: if on { ON } else { OFF }, control: std::ptr::null(), control_length: 0, most_frames: 0 };
        self.update((&raw mut mode).cast())
    }

    fn signal(&self, flags: u32) -> i32 {
        let mut signals = Signals { size: size_of::<Signals>() as u32, version: 2, flags, frame: 0, rest: [0; 19] };
        self.update((&raw mut signals).cast())
    }
}

/// Looked for when it is first to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api() -> Option<&'static Api> {
    API.get()?.as_ref().ok()
}

fn load() -> Result<Api, String> {
    if super::card::radeon().is_none() {
        return Err("the card is not one of AMD's".into());
    }
    of(&super::card::get().ok_or("there is no device")?.device)
}

fn of(device: &ID3D12Device) -> Result<Api, String> {
    // SAFETY: the names end in nought, and nothing is loaded: where the driver has not loaded it, it is not there.
    let create = unsafe {
        let driver = GetModuleHandleW(w!("amdxc64.dll")).map_err(|_| "the driver's amdxc64.dll is not loaded")?;
        GetProcAddress(driver, s!("AmdExtD3DCreateInterface")).ok_or("this driver is too old")?
    };
    // SAFETY: its signature in AMD's header (`PFNAmdExtD3DCreateInterface`).
    let create: unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = unsafe { std::mem::transmute(create) };
    let mut object = std::ptr::null_mut();
    // SAFETY: the renderer's device, the interface's number, a place for the answer.
    let answer = unsafe { create(device.as_raw(), &IID_ANTILAG_API, &mut object) };
    if answer != 0 || object.is_null() {
        return Err(format!("this driver does not offer it ({answer:#010x}); it needs an RX 5000 or newer, and Adrenalin 24.7.1 or newer"));
    }
    let api = Api(object as usize);
    // (As AMD's own `Initialize` does: it begins switched off, and one that does not take that is let go.)
    let answer = api.mode(false);
    if answer != 0 {
        // SAFETY: the object made above, which nobody else has.
        unsafe { ((*(*object.cast::<*const Vtbl>())).release)(object) };
        return Err(format!("the driver refused its first state ({answer:#010x})"));
    }
    Ok(api)
}

/// Switches it on, if the driver has it; the reason if not.
pub(super) fn begins() -> Result<(), String> {
    let api = API.get_or_init(load).as_ref().map_err(String::clone)?;
    match api.mode(true) {
        0.. => Ok(()),
        answer => Err(format!("the driver refused it ({answer:#010x})")),
    }
}

/// It is known that it can never run here.
pub(super) fn never() -> bool {
    API.get().is_some_and(Result::is_err)
}

/// Switches it off. Without an object there is nobody to tell.
pub(super) fn ends() {
    let answer = api().map_or(0, |api| api.mode(false));
    if answer < 0 {
        tracing::warn!("Anti-Lag 2: the driver did not take that it is to be off ({answer:#010x})");
    }
}

/// Right before the game reads its pads: returns once the driver says so. `false`: it refused.
pub(super) fn waits() -> bool {
    api().is_none_or(|api| api.update(std::ptr::null_mut()) >= 0)
}

/// All of a frame's own work was handed over, and its present comes.
pub(super) fn frame_is_whole() -> bool {
    api().is_none_or(|api| api.signal(END_OF_FRAME) >= 0)
}

/// The next present of the window's is of a generated picture, or of the game's own.
pub(super) fn picture(generated: bool) -> bool {
    api().is_none_or(|api| api.signal(FRAME_TYPE | if generated { INTERPOLATED } else { 0 }) >= 0)
}

/// The driver's, for a test's device; why not, if it has none.
#[cfg(test)]
pub(super) fn is_of(device: &ID3D12Device) -> Result<(), String> {
    API.get_or_init(|| of(device)).as_ref().map(|_| ()).map_err(String::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_lie_as_in_amds_header() {
        assert_eq!((std::mem::offset_of!(Mode, mode), std::mem::offset_of!(Mode, control), std::mem::offset_of!(Mode, most_frames)), (8, 16, 28));
        assert_eq!((std::mem::offset_of!(Signals, flags), std::mem::offset_of!(Signals, frame), std::mem::offset_of!(Signals, rest)), (8, 16, 24));
        assert_eq!((FRAME_TYPE, INTERPOLATED, END_OF_FRAME), (4, 8, 32));
        assert_eq!(std::mem::offset_of!(Vtbl, update), 3 * size_of::<usize>());
    }
}
