use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::Child;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileMappingW(file: *mut c_void, security: *const c_void, protect: u32, high: u32, low: u32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32, low: u32, len: usize) -> *mut c_void;
    fn UnmapViewOfFile(at: *const c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn WaitForSingleObject(object: *mut c_void, ms: u32) -> u32;
}

const PAGE_READONLY: u32 = 2;
const FILE_MAP_READ: u32 = 4;
const INFINITE: u32 = u32::MAX;

/// A finished recording's file, mapped to be read. While it is, Windows lets nobody cut it short.
pub struct Map {
    at: *const u8,
    len: usize,
}

// SAFETY: `at` is the map's own read-only view, never written and unmapped only on drop, so it
// may move to another thread.
unsafe impl Send for Map {}
// SAFETY: as above, `&Map` only reads the view.
unsafe impl Sync for Map {}

impl Map {
    pub fn new(file: &File, len: usize) -> io::Result<Self> {
        // SAFETY: an open file, with no security attributes and no name.
        let mapping = unsafe { CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) };
        if mapping.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the mapping made above, read where the system chooses.
        let at = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len) };
        let why = io::Error::last_os_error();
        // SAFETY: the handle made above, closed once; the view keeps the mapping.
        unsafe { CloseHandle(mapping) };
        if at.is_null() { Err(why) } else { Ok(Self { at: at.cast(), len }) }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `new` mapped `len` readable bytes that live until drop.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the view `new` made, whose slices all borrowed `self`.
        unsafe { UnmapViewOfFile(self.at.cast()) };
    }
}

/// A child to be killed from another thread than the one that waits for it: its handle, which is
/// open for as long as the `Child` is there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Running(usize);

impl Running {
    pub fn of(child: &Child) -> Self {
        Self(child.as_raw_handle() as usize)
    }

    /// # Safety
    /// The `Child` has not been dropped.
    pub unsafe fn kill(self) {
        // SAFETY: the handle is still the child's.
        unsafe { TerminateProcess(self.0 as *mut c_void, 1) };
    }

    /// Waits for the end of the child, which stays to be reaped.
    pub fn ended(self) {
        // SAFETY: a process handle, or a refusal.
        unsafe { WaitForSingleObject(self.0 as *mut c_void, INFINITE) };
    }
}
