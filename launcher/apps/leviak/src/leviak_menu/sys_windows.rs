#![allow(unsafe_code, non_snake_case)]

use std::ffi::c_void;
use std::path::PathBuf;

use leviak_linux::mem::{self, Access, Owner, Place};

mod system {
    use std::ffi::c_void;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void;
    }
}

pub unsafe fn VirtualAlloc(addr: *mut c_void, size: usize, ty: u32, protect: u32) -> *mut c_void {
    let access = match protect {
        0x20 => Access::ReadExecute,
        0x04 => Access::ReadWrite,
        0x02 => Access::Read,
        _ => Access::ReadWriteExecute,
    };
    const PAGE: usize = 0x1000;
    const UNIT: usize = 0x10000;
    let place = if addr.is_null() { Place::Anywhere } else { Place::At(addr as usize & !(UNIT - 1)) };
    if let Ok(base) = mem::reserve(place, size.next_multiple_of(UNIT), UNIT, Owner::Ours) {
        if mem::commit(base, size.next_multiple_of(PAGE), access).is_ok() {
            return base as *mut c_void;
        }
        let _ = mem::release(base);
    }
    // Outside the title's space.
    // SAFETY: new pages, refused where anything is.
    unsafe { system::VirtualAlloc(addr, size, ty, protect) }
}

/// Writes to `old` what a patched place is given back: code runs, data is written.
pub unsafe fn VirtualProtect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32 {
    if !old.is_null() {
        // SAFETY: the caller's out-pointer.
        unsafe { *old = if new == 0x40 { 0x20 } else { 0x04 } };
    }
    let start = addr as usize;
    // SAFETY: the caller keeps no reference the protection forbids.
    i32::from(unsafe { mem::os::protect(&(start..start + size), new) }.is_ok())
}

pub unsafe fn FlushInstructionCache(_proc: *mut c_void, base: *const c_void, size: usize) -> i32 {
    mem::os::flush_code(&(base as usize..base as usize + size));
    1
}

pub unsafe fn GetCurrentProcess() -> *mut c_void {
    std::ptr::null_mut()
}

pub fn peek(addr: usize, n: usize) -> Option<Vec<u8>> {
    if addr < 0x10000 || n == 0 {
        return None;
    }
    let mut out = vec![0; n];
    mem::read(addr, &mut out).ok()?;
    Some(out)
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|path| path.parent().map(PathBuf::from)).unwrap_or_default()
}
