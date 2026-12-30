//! On Windows, what the other modules use of `libc` that its Windows half does not have, over the
//! UCRT. They import this module as `libc`.

#![allow(non_camel_case_types)]

pub use std::ffi::{c_char, c_int};
use std::ffi::{CString, c_double, c_float, c_uint, c_void};
use std::ptr::{null, null_mut};

pub use ::libc::*;

pub type pid_t = c_int;
pub type locale_t = *mut c_void;

pub const LC_ALL_MASK: c_int = LC_ALL;
pub const F_GETFD: c_int = 1;
pub const RTLD_NOW: c_int = 2;
pub const RTLD_LOCAL: c_int = 0;

/// The UCRT's `tm`, with the offset from UTC glibc keeps after it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct tm {
    pub tm_sec: c_int,
    pub tm_min: c_int,
    pub tm_hour: c_int,
    pub tm_mday: c_int,
    pub tm_mon: c_int,
    pub tm_year: c_int,
    pub tm_wday: c_int,
    pub tm_yday: c_int,
    pub tm_isdst: c_int,
    pub tm_gmtoff: i64,
}

unsafe extern "C" {
    #[link_name = "_errno"]
    pub fn __errno_location() -> *mut c_int;
    #[link_name = "_stricmp"]
    pub fn strcasecmp(a: *const c_char, b: *const c_char) -> c_int;
    #[link_name = "_strnicmp"]
    pub fn strncasecmp(a: *const c_char, b: *const c_char, n: usize) -> c_int;
    #[link_name = "strtok_s"]
    pub fn strtok_r(s: *mut c_char, delim: *const c_char, context: *mut *mut c_char) -> *mut c_char;
    pub fn strnlen(s: *const c_char, max: usize) -> usize;
    #[link_name = "_strtod_l"]
    pub fn strtod_l(s: *const c_char, end: *mut *mut c_char, locale: locale_t) -> c_double;
    #[link_name = "_strtof_l"]
    pub fn strtof_l(s: *const c_char, end: *mut *mut c_char, locale: locale_t) -> c_float;
    #[link_name = "_mktime64"]
    pub fn mktime(tm: *mut tm) -> time_t;
    #[link_name = "_mkgmtime64"]
    pub fn timegm(tm: *mut tm) -> time_t;
    #[link_name = "_lseeki64"]
    pub fn lseek(fd: c_int, offset: i64, origin: c_int) -> i64;
    #[cfg(test)]
    #[link_name = "_fdopen"]
    pub fn fdopen(fd: c_int, mode: *const c_char) -> *mut FILE;
    #[link_name = "_fseeki64"]
    pub fn fseeko(file: *mut c_void, offset: i64, whence: c_int) -> c_int;
    #[link_name = "_ftelli64"]
    pub fn ftello(file: *mut c_void) -> i64;
    #[link_name = "_lock_file"]
    pub fn flockfile(file: *mut c_void);
    #[link_name = "_unlock_file"]
    pub fn funlockfile(file: *mut c_void);
    pub fn __acrt_iob_func(n: c_uint) -> *mut c_void;
    fn _msize(at: *mut c_void) -> usize;
    fn _localtime64_s(out: *mut tm, at: *const time_t) -> c_int;
    fn _gmtime64_s(out: *mut tm, at: *const time_t) -> c_int;
    #[link_name = "strftime"]
    fn ucrt_strftime(out: *mut c_char, max: usize, format: *const c_char, tm: *const tm) -> usize;
    #[link_name = "_read"]
    fn ucrt_read(fd: c_int, buf: *mut c_void, n: c_uint) -> c_int;
    #[link_name = "_write"]
    fn ucrt_write(fd: c_int, buf: *const c_void, n: c_uint) -> c_int;
    fn _open_osfhandle(handle: isize, flags: c_int) -> c_int;
    fn _get_osfhandle(fd: c_int) -> isize;
    fn _create_locale(category: c_int, name: *const c_char) -> locale_t;
    fn _configthreadlocale(per_thread: c_int) -> c_int;
    #[link_name = "setlocale"]
    fn ucrt_setlocale(category: c_int, name: *const c_char) -> *mut c_char;
    fn _set_thread_local_invalid_parameter_handler(new: Option<Handler>) -> Option<Handler>;
}

type Handler = unsafe extern "C" fn(*const u16, *const u16, *const u16, c_uint, usize);

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExA(name: *const c_char, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(code: u32);
}

/// The host's own last error, as [`std::io::Error::last_os_error`] reads it.
pub fn set_last_error(code: u32) {
    // SAFETY: an integer only.
    unsafe { SetLastError(code) };
}

/// Inaccessible memory no table knows of.
#[cfg(test)]
pub mod closed {
    use std::ffi::c_void;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn VirtualAlloc(at: *const c_void, len: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(at: *mut c_void, len: usize, kind: u32) -> i32;
    }

    /// At `at` exactly, or anywhere. Zero if taken.
    pub fn map(at: Option<usize>, len: usize) -> usize {
        const RESERVE: u32 = 0x2000;
        const NOACCESS: u32 = 1;
        // SAFETY: reserving never lands on anything.
        unsafe { VirtualAlloc(at.unwrap_or(0) as *const c_void, len, RESERVE, NOACCESS) as usize }
    }

    pub fn unmap(at: usize, _len: usize) {
        const RELEASE: u32 = 0x8000;
        // SAFETY: the test's own reservation.
        assert_ne!(unsafe { VirtualFree(at as *mut c_void, 0, RELEASE) }, 0);
    }
}

#[link(name = "bcryptprimitives", kind = "raw-dylib")]
unsafe extern "system" {
    fn ProcessPrng(out: *mut u8, len: usize) -> i32;
}

/// `call` with the UCRT reporting an invalid parameter by its result, not by ending the process.
fn lenient<R>(call: impl FnOnce() -> R) -> R {
    unsafe extern "C" fn ignore(_: *const u16, _: *const u16, _: *const u16, _: c_uint, _: usize) {}
    // SAFETY: this thread's handler only, put back below.
    let before = unsafe { _set_thread_local_invalid_parameter_handler(Some(ignore)) };
    let result = call();
    // SAFETY: what it was.
    unsafe { _set_thread_local_invalid_parameter_handler(before) };
    result
}

/// The C runtime's `errno`, which [`std::io::Error::last_os_error`] does not read here.
pub fn errno() -> c_int {
    // SAFETY: this thread's own.
    unsafe { *__errno_location() }
}

/// # Safety
/// `at` is null or an allocation of `malloc`.
pub unsafe fn malloc_usable_size(at: *mut c_void) -> usize {
    // SAFETY: the caller's contract.
    if at.is_null() { 0 } else { unsafe { _msize(at) } }
}

/// # Safety
/// `len` writable bytes at `out`.
pub unsafe fn getrandom(out: *mut c_void, len: usize, _flags: c_uint) -> isize {
    // SAFETY: the caller's contract; it cannot fail.
    unsafe { ProcessPrng(out.cast(), len) };
    len as isize
}

/// # Safety
/// As POSIX's.
pub unsafe fn localtime_r(at: *const time_t, out: *mut tm) -> *mut tm {
    // SAFETY: the caller's contract; `timegm` gets a copy, which it may normalise.
    unsafe {
        if _localtime64_s(out, at) != 0 {
            return null_mut();
        }
        let mut copy = *out;
        (*out).tm_gmtoff = timegm(&mut copy) - *at;
    }
    out
}

/// # Safety
/// As POSIX's.
pub unsafe fn gmtime_r(at: *const time_t, out: *mut tm) -> *mut tm {
    // SAFETY: the caller's contract.
    unsafe {
        if _gmtime64_s(out, at) != 0 {
            return null_mut();
        }
        (*out).tm_gmtoff = 0;
    }
    out
}

/// # Safety
/// As C's.
pub unsafe fn strftime(out: *mut c_char, max: usize, format: *const c_char, tm: *const tm) -> usize {
    // SAFETY: the caller's contract.
    lenient(|| unsafe { ucrt_strftime(out, max, format, tm) })
}

/// # Safety
/// `n` writable bytes at `buf`.
pub unsafe fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize {
    // SAFETY: the caller's contract.
    lenient(|| unsafe { ucrt_read(fd, buf, n.min(c_int::MAX as usize) as c_uint) as isize })
}

/// # Safety
/// `n` readable bytes at `buf`.
pub unsafe fn write(fd: c_int, buf: *const c_void, n: usize) -> isize {
    // SAFETY: the caller's contract.
    lenient(|| unsafe { ucrt_write(fd, buf, n.min(c_int::MAX as usize) as c_uint) as isize })
}

/// Only `F_GETFD`: -1 unless `fd` is open.
///
/// # Safety
/// None needed; `unsafe` matches `libc`.
pub unsafe fn fcntl(fd: c_int, _what: c_int) -> c_int {
    // -2 is a standard stream with nothing behind it.
    // SAFETY: an integer only.
    if matches!(lenient(|| unsafe { _get_osfhandle(fd) }), -1 | -2) { -1 } else { 0 }
}

/// # Safety
/// `name` is NUL-terminated. The base locale is not used.
pub unsafe fn newlocale(mask: c_int, name: *const c_char, _base: locale_t) -> locale_t {
    // SAFETY: the caller's contract.
    unsafe { _create_locale(mask, name) }
}

/// `f` with this thread's C runtime in the locale `name`.
pub fn in_locale<R>(name: &std::ffi::CStr, f: impl FnOnce() -> R) -> R {
    const PER_THREAD: c_int = 1;
    // SAFETY: only asks, and the answer is copied before anything changes it.
    let before = unsafe { std::ffi::CStr::from_ptr(ucrt_setlocale(LC_ALL, null())) };
    if before == name {
        return f();
    }
    let before: CString = before.to_owned();
    // SAFETY: NUL-terminated names; what it changes is this thread's, and is put back below.
    let scope = unsafe { _configthreadlocale(PER_THREAD) };
    unsafe { ucrt_setlocale(LC_ALL, name.as_ptr()) };
    let result = f();
    unsafe {
        ucrt_setlocale(LC_ALL, before.as_ptr());
        _configthreadlocale(scope);
    }
    result
}

/// # Safety
/// `name` is NUL-terminated, and loading the library runs its code.
pub unsafe fn dlopen(name: *const c_char, _flags: c_int) -> *mut c_void {
    const SYSTEM32: u32 = 0x800;
    // SAFETY: the caller's contract.
    unsafe { LoadLibraryExA(name, null_mut(), SYSTEM32) }
}

/// # Safety
/// `library` came from [`dlopen`], and `name` is NUL-terminated.
pub unsafe fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe { GetProcAddress(library, name) }
}

/// A descriptor of the C runtime for a file, which it closes with it.
#[cfg(test)]
pub trait IntoRawFd {
    fn into_raw_fd(self) -> c_int;
}

#[cfg(test)]
impl IntoRawFd for std::fs::File {
    fn into_raw_fd(self) -> c_int {
        use std::os::windows::io::IntoRawHandle;
        // SAFETY: a handle given away here.
        unsafe { _open_osfhandle(self.into_raw_handle() as isize, O_BINARY) }
    }
}
