//! What is needed to call COM objects of the system's by their tables.

use std::ffi::c_void;
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoIncrementMTAUsage(cookie: *mut *mut c_void) -> i32;
    fn CoCreateInstance(
        class: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
}

pub const EVERY_CONTEXT: u32 = 0x17;

/// A COM object, released when dropped.
pub struct Object(*mut c_void);

// SAFETY: a reference may be used and released on any thread of the multithreaded apartment, which
// every thread here is in ([`create`]); DXGI's objects are free-threaded.
unsafe impl Send for Object {}

impl Object {
    /// The reference `out` was given by a call that returned `result`.
    ///
    /// # Safety
    /// `out` is null or a reference of the caller's, or the call failed.
    pub unsafe fn given(result: i32, out: *mut c_void) -> Result<Object, i32> {
        if result < 0 || out.is_null() { Err(result) } else { Ok(Object(out)) }
    }

    pub fn this(&self) -> *mut c_void {
        self.0
    }

    /// # Safety
    /// `F` is the type of the method at `slot` of the object's table.
    pub unsafe fn method<F: Copy>(&self, slot: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: a live object starts with the address of its table; the caller's contract.
        unsafe { (*self.0.cast::<*const usize>()).add(slot).cast::<F>().read() }
    }

    pub fn cast(&self, iid: &Guid) -> Result<Object, i32> {
        type Query = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
        let mut out = std::ptr::null_mut();
        // SAFETY: every object's first method is QueryInterface, which gives a reference.
        unsafe {
            let result = self.method::<Query>(0)(self.0, iid, &mut out);
            Object::given(result, out)
        }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: every object's third method is Release; this value holds one reference.
        unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}

/// An object of a registered class, from any thread.
pub fn create(class: &Guid, iid: &Guid) -> Result<Object, i32> {
    static APARTMENT: OnceLock<i32> = OnceLock::new();
    // A thread that did not ask for COM is in the multithreaded apartment while there is one.
    let ready = *APARTMENT.get_or_init(|| {
        let mut cookie = std::ptr::null_mut();
        // SAFETY: a valid out-pointer.
        unsafe { CoIncrementMTAUsage(&mut cookie) }
    });
    if ready < 0 {
        return Err(ready);
    }
    let mut out = std::ptr::null_mut();
    // SAFETY: two ids and a valid out-pointer; what it gives is a reference.
    unsafe {
        let result = CoCreateInstance(class, std::ptr::null_mut(), EVERY_CONTEXT, iid, &mut out);
        Object::given(result, out)
    }
}
