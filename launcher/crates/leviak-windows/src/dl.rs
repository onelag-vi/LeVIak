//! Libraries loaded while running, and their exports. A library loaded here stays loaded.

use std::ffi::{CStr, OsStr, c_char, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// What the library itself needs is looked for beside it, then in the system's folder.
const BESIDE_IT: u32 = 0x100;
const DEFAULT_DIRS: u32 = 0x1000;
const SYSTEM: u32 = 0x800;

fn load(name: &OsStr, flags: u32) -> io::Result<*mut c_void> {
    let wide: Vec<u16> = name.encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated name.
    let library = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
    if library.is_null() { Err(io::Error::last_os_error()) } else { Ok(library) }
}

/// The library at `path`.
pub fn open(path: &Path) -> Result<*mut c_void, String> {
    std::path::absolute(path)
        .and_then(|path| load(path.as_os_str(), BESIDE_IT | DEFAULT_DIRS))
        .map_err(|why| format!("{}: {why}", path.display()))
}

/// A library of the system's, by name: never one from the folder the program runs in.
pub fn system(name: &str) -> Result<*mut c_void, String> {
    load(OsStr::new(name), SYSTEM).map_err(|why| format!("{name}: {why}"))
}

/// Where `library` exports `name`, or null.
///
/// # Safety
/// `library` came from this module.
pub unsafe fn symbol(library: *mut c_void, name: &CStr) -> *mut c_void {
    // SAFETY: a library that stays loaded, and a NUL-terminated name.
    unsafe { GetProcAddress(library, name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_library_gives_its_exports_and_a_missing_one_says_its_name() {
        let library = system("version.dll").unwrap();
        // SAFETY: loaded above.
        unsafe {
            assert!(!symbol(library, c"GetFileVersionInfoW").is_null());
            assert!(symbol(library, c"NoSuchExport").is_null());
        }
        assert!(system("no-such-library.dll").unwrap_err().starts_with("no-such-library.dll: "));
        assert!(open(Path::new("version.dll")).is_err(), "not in this folder");
    }
}
