use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::os::unix::ffi::OsStrExt;
use std::sync::{LazyLock, Mutex};

use super::*;
use crate::winerror::{ERROR_FILE_NOT_FOUND, ERROR_NOT_ENOUGH_MEMORY};

// SAFETY: every field is accessed only under the FILE_MAPPINGS mutex.
unsafe impl Send for FileMapping {}

struct FileMapping {
    ptr: *mut u8,
    len: usize,
    fd: i32,
    views: Vec<(usize, usize)>,
}

static FILE_MAPPINGS: LazyLock<Mutex<HashMap<usize, Box<FileMapping>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn mapping_protect(protect: PAGE_PROTECTION_FLAGS) -> Option<i32> {
    // Equality chain (not a match): PAGE_* constants overlap as bit
    // patterns, which made later match arms unreachable. First match wins,
    // in the same order as before.
    let protect = protect & 0xFF;
    if protect == PAGE_NOACCESS {
        Some(libc::PROT_NONE)
    } else if protect == PAGE_READONLY {
        Some(libc::PROT_READ)
    } else if protect == PAGE_READWRITE || protect == PAGE_WRITECOPY {
        Some(libc::PROT_READ | libc::PROT_WRITE)
    } else if protect == PAGE_EXECUTE {
        Some(libc::PROT_EXEC)
    } else if protect == PAGE_EXECUTE_READ {
        Some(libc::PROT_READ | libc::PROT_EXEC)
    } else if protect == PAGE_EXECUTE_READWRITE || protect == PAGE_EXECUTE_WRITECOPY {
        Some(libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC)
    } else {
        None
    }
}

/// # Safety
///
/// `file` is null/`INVALID_HANDLE_VALUE` (anonymous) or a file handle from
/// the fs slice. The returned handle outlives its views; closing it is not
/// tracked (mappings are reclaimed at process exit).
pub unsafe extern "win64" fn CreateFileMappingW(
    file: *mut c_void,
    _attrs: *const c_void,
    protect: PAGE_PROTECTION_FLAGS,
    max_hi: u32,
    max_lo: u32,
    _name: *const u16,
) -> *mut c_void {
    let Some(prot) = mapping_protect(protect) else {
        return fail(ERROR_INVALID_PARAMETER, std::ptr::null_mut());
    };
    let size = ((u64::from(max_hi)) << 32) | u64::from(max_lo);
    let (fd, len) = if file.is_null() || file as usize == usize::MAX {
        if size == 0 {
            return fail(ERROR_INVALID_PARAMETER, std::ptr::null_mut());
        }
        (-1, size as usize)
    } else {
        let Some(path) = crate::fs::handle_path(file) else {
            return fail(ERROR_INVALID_HANDLE, std::ptr::null_mut());
        };
        let Ok(cpath) = CString::new(path.as_os_str().as_bytes()) else {
            return fail(ERROR_INVALID_PARAMETER, std::ptr::null_mut());
        };
        let writable = prot & libc::PROT_WRITE != 0;
        // SAFETY: `cpath` is a valid C string for the call.
        let fd = unsafe { libc::open(cpath.as_ptr(), if writable { libc::O_RDWR } else { libc::O_RDONLY }) };
        if fd < 0 {
            return fail(ERROR_FILE_NOT_FOUND, std::ptr::null_mut());
        }
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `st` is a valid out-pointer.
        unsafe { libc::fstat(fd, &mut st) };
        let file_len = st.st_size.max(0) as usize;
        let len = if size == 0 { file_len } else { size as usize };
        if writable && len > file_len {
            // SAFETY: extending a writable file mapping's backing store.
            unsafe { libc::ftruncate(fd, len as _) };
        }
        (fd, len)
    };
    if len == 0 {
        return fail(ERROR_INVALID_PARAMETER, std::ptr::null_mut());
    }
    // SAFETY: `fd` is -1 (anonymous) or an owned fd from above.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            prot,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        if fd >= 0 {
            unsafe { libc::close(fd) };
        }
        return fail(ERROR_NOT_ENOUGH_MEMORY, std::ptr::null_mut());
    }
    let boxed = Box::new(FileMapping {
        ptr: ptr.cast::<u8>(),
        len,
        fd,
        views: vec![(ptr as usize, len)],
    });
    let handle = &*boxed as *const FileMapping as usize;
    FILE_MAPPINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(handle, boxed);
    handle as *mut c_void
}

fn map_view(
    handle: *mut c_void,
    access: u32,
    offset: usize,
    size: usize,
    preferred: *mut c_void,
) -> *mut c_void {
    let mut mappings = FILE_MAPPINGS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mapping) = mappings.get_mut(&(handle as usize)) else {
        return fail(ERROR_INVALID_HANDLE, std::ptr::null_mut());
    };
    let Some(remaining) = mapping.len.checked_sub(offset) else {
        return fail(ERROR_NOACCESS, std::ptr::null_mut());
    };
    let len = if size == 0 { remaining } else { size };
    if len == 0 || len > remaining {
        return fail(ERROR_NOACCESS, std::ptr::null_mut());
    }
    const FILE_MAP_READ: u32 = 1;
    const FILE_MAP_WRITE: u32 = 2;
    const FILE_MAP_EXECUTE: u32 = 4;
    const FILE_MAP_COPY: u32 = 8;
    if access & 0xF == 0 {
        return fail(ERROR_INVALID_PARAMETER, std::ptr::null_mut());
    }
    let mut prot = libc::PROT_NONE;
    if access & FILE_MAP_READ != 0 || access & FILE_MAP_COPY != 0 {
        prot |= libc::PROT_READ;
    }
    if access & FILE_MAP_WRITE != 0 || access & FILE_MAP_COPY != 0 {
        prot |= libc::PROT_WRITE;
    }
    if access & FILE_MAP_EXECUTE != 0 {
        prot |= libc::PROT_EXEC;
    }
    if mapping.fd < 0 && preferred.is_null() {
        // Anonymous views are slices of the one reservation.
        // SAFETY: bounds checked above.
        let ptr = unsafe { mapping.ptr.add(offset) };
        mapping.views.push((ptr as usize, len));
        return ptr as *mut c_void;
    }
    let flags = if access & FILE_MAP_COPY != 0 {
        libc::MAP_PRIVATE
    } else {
        libc::MAP_SHARED
    } | if mapping.fd < 0 { libc::MAP_ANONYMOUS } else { 0 };
    // SAFETY: offset/len bounds checked; fd is the mapping's own.
    let ptr = unsafe {
        libc::mmap(
            preferred,
            len,
            prot,
            flags,
            mapping.fd,
            offset as libc::off_t,
        )
    };
    if ptr == libc::MAP_FAILED {
        return fail(ERROR_NOT_ENOUGH_MEMORY, std::ptr::null_mut());
    }
    mapping.views.push((ptr as usize, len));
    ptr
}

/// # Safety
/// `handle` came from `CreateFileMappingW`.
pub unsafe extern "win64" fn MapViewOfFile(
    handle: *mut c_void,
    access: u32,
    offset_hi: u32,
    offset_lo: u32,
    size: usize,
) -> *mut c_void {
    unsafe {
        MapViewOfFileEx(
            handle,
            access,
            offset_hi,
            offset_lo,
            size,
            std::ptr::null_mut(),
        )
    }
}

/// # Safety
/// `handle` came from `CreateFileMappingW`; `preferred` is a hint only.
pub unsafe extern "win64" fn MapViewOfFileEx(
    handle: *mut c_void,
    access: u32,
    offset_hi: u32,
    offset_lo: u32,
    size: usize,
    preferred: *mut c_void,
) -> *mut c_void {
    map_view(
        handle,
        access,
        ((u64::from(offset_hi)) << 32 | u64::from(offset_lo)) as usize,
        size,
        preferred,
    )
}

/// # Safety
/// `ptr` came from `MapViewOfFile`/`MapViewOfFileEx`.
pub unsafe extern "win64" fn UnmapViewOfFile(ptr: *const c_void) -> BOOL {
    let mut mappings = FILE_MAPPINGS.lock().unwrap_or_else(|e| e.into_inner());
    for mapping in mappings.values_mut() {
        if let Some(at) = mapping
            .views
            .iter()
            .position(|&(view, _)| view == ptr as usize)
        {
            let (view, len) = mapping.views.remove(at);
            // Anonymous slice views share the base reservation; only real
            // mmap views are unmapped.
            if !(mapping.fd < 0 && view != mapping.ptr as usize) {
                // SAFETY: a registered view of exactly `len` bytes.
                unsafe { libc::munmap(view as *mut c_void, len) };
            }
            return 1;
        }
    }
    crate::thread::set_last_error(ERROR_INVALID_PARAMETER);
    0
}
