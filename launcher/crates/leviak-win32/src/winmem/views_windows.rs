//! File mappings: the host's own, behind handles of this crate's.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};

use super::{
    BOOL, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    PAGE_PROTECTION_FLAGS, PAGE_READWRITE,
};
use crate::thread::set_last_error;

mod host {
    use std::ffi::c_void;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn CreateFileMappingW(
            file: *mut c_void,
            attributes: *const c_void,
            protect: u32,
            high: u32,
            low: u32,
            name: *const u16,
        ) -> *mut c_void;
        pub fn MapViewOfFileEx(
            mapping: *mut c_void,
            access: u32,
            high: u32,
            low: u32,
            size: usize,
            at: *mut c_void,
        ) -> *mut c_void;
        pub fn UnmapViewOfFile(at: *const c_void) -> i32;
    }
}

/// The host's mapping by our handle: the address of a byte kept for it, which no handle of the
/// other tables is.
static MAPPINGS: LazyLock<Mutex<HashMap<usize, usize>>> = LazyLock::new(Default::default);

fn refused() {
    const ERROR_GEN_FAILURE: i32 = 31;
    let why = std::io::Error::last_os_error().raw_os_error().unwrap_or(ERROR_GEN_FAILURE);
    set_last_error(why as u32);
}

/// # Safety
///
/// `file` is null/`INVALID_HANDLE_VALUE` (anonymous) or a file handle from
/// the fs slice. The returned handle outlives its views; closing it is not
/// tracked (mappings are reclaimed at process exit).
pub unsafe fn CreateFileMappingW(
    file: *mut c_void,
    _attrs: *const c_void,
    protect: PAGE_PROTECTION_FLAGS,
    max_hi: u32,
    max_lo: u32,
    _name: *const u16,
) -> *mut c_void {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    const GENERIC_EXECUTE: u32 = 0x2000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    let protect = protect & 0xFF;
    let opened = if file.is_null() || file as usize == usize::MAX {
        None
    } else {
        let Some(path) = crate::fs::handle_path(file) else {
            set_last_error(6);
            return std::ptr::null_mut();
        };
        let writes = protect == PAGE_READWRITE || protect == PAGE_EXECUTE_READWRITE;
        let runs = [
            PAGE_EXECUTE,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ]
        .contains(&protect);
        let access = GENERIC_READ
            | if writes { GENERIC_WRITE } else { 0 }
            | if runs { GENERIC_EXECUTE } else { 0 };
        match std::fs::OpenOptions::new().access_mode(access).open(path) {
            Ok(file) => Some(file),
            Err(error) => {
                set_last_error(error.raw_os_error().unwrap_or(2) as u32);
                return std::ptr::null_mut();
            }
        }
    };
    let host = opened.as_ref().map_or(usize::MAX as *mut c_void, |file| file.as_raw_handle());
    // SAFETY: an open file or none; no attributes and no name. The mapping keeps the file open.
    let mapping = unsafe {
        host::CreateFileMappingW(host, std::ptr::null(), protect, max_hi, max_lo, std::ptr::null())
    };
    if mapping.is_null() {
        refused();
        return std::ptr::null_mut();
    }
    let handle = std::ptr::from_mut(Box::leak(Box::new(0u8))) as usize;
    MAPPINGS.lock().unwrap_or_else(|e| e.into_inner()).insert(handle, mapping as usize);
    handle as *mut c_void
}

/// # Safety
/// `handle` came from `CreateFileMappingW`.
pub unsafe fn MapViewOfFile(
    handle: *mut c_void,
    access: u32,
    offset_hi: u32,
    offset_lo: u32,
    size: usize,
) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe { MapViewOfFileEx(handle, access, offset_hi, offset_lo, size, std::ptr::null_mut()) }
}

/// # Safety
/// `handle` came from `CreateFileMappingW`.
pub unsafe fn MapViewOfFileEx(
    handle: *mut c_void,
    access: u32,
    offset_hi: u32,
    offset_lo: u32,
    size: usize,
    preferred: *mut c_void,
) -> *mut c_void {
    let known = MAPPINGS.lock().unwrap_or_else(|e| e.into_inner()).get(&(handle as usize)).copied();
    let Some(mapping) = known else {
        set_last_error(6);
        return std::ptr::null_mut();
    };
    let mapping = mapping as *mut c_void;
    // SAFETY: a mapping never closed; the view lands on free memory or nowhere.
    let at = unsafe {
        host::MapViewOfFileEx(mapping, access, offset_hi, offset_lo, size, preferred)
    };
    if at.is_null() {
        refused();
    }
    at
}

/// # Safety
/// `ptr` came from `MapViewOfFile`/`MapViewOfFileEx`.
pub unsafe fn UnmapViewOfFile(ptr: *const c_void) -> BOOL {
    // SAFETY: the caller's contract.
    let done = unsafe { host::UnmapViewOfFile(ptr) };
    if done == 0 {
        refused();
    }
    done
}
