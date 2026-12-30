//! Libraries loaded while running, and their exports. A library loaded here stays loaded.

use std::ffi::{CStr, CString, c_void};
use std::path::Path;

fn error() -> String {
    // SAFETY: dlerror's message, NUL-terminated, or null.
    let e = unsafe { libc::dlerror() };
    if e.is_null() {
        "unknown".into()
    } else {
        // SAFETY: as above.
        unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
    }
}

/// The library at `path`.
pub fn open(path: &Path) -> Result<*mut c_void, String> {
    let c = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|why| format!("{}: {why}", path.display()))?;
    // SAFETY: a NUL-terminated path; the library stays loaded for the process.
    let library = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if library.is_null() { Err(format!("{}: {}", path.display(), error())) } else { Ok(library) }
}

/// A library of the system's, by name.
pub fn system(name: &str) -> Result<*mut c_void, String> {
    open(Path::new(name))
}

/// Where `library` exports `name`, or null.
///
/// # Safety
/// `library` came from this module.
pub unsafe fn symbol(library: *mut c_void, name: &CStr) -> *mut c_void {
    // SAFETY: a loaded library and a NUL-terminated name.
    unsafe { libc::dlsym(library, name.as_ptr()) }
}
