//! The `http` table (ABI v1.6). Its helper has no counterpart here yet, so a GET answers
//! `-ENOSYS`, as where the helper cannot start.

use leviak_mod::net::HttpGet;

/// A mod's GETs: none here.
pub(super) struct Requests {
    /// Its `mod.toml` says `network = true`.
    allowed: bool,
}

impl Requests {
    pub(super) fn new(allowed: bool) -> Self {
        Self { allowed }
    }

    fn start(&self, request: *const HttpGet) -> i64 {
        if !self.allowed {
            return -i64::from(libc::EACCES);
        }
        if request.is_null() || !request.is_aligned() {
            return -i64::from(libc::EINVAL);
        }
        -i64::from(libc::ENOSYS)
    }

    pub(super) fn close(&self) {}
}

pub(super) unsafe extern "C" fn get_ffi(ctx: usize, request: *const HttpGet) -> i64 {
    // SAFETY: `ctx` is the mod's own context, as the host gave it.
    let Some(c) = (unsafe { super::mod_ctx(ctx) }) else {
        return -i64::from(libc::EINVAL);
    };
    c.http.start(request)
}

/// No GET is under way to cancel.
pub(super) unsafe extern "C" fn cancel_ffi(_ctx: usize, _handle: i64) {}
