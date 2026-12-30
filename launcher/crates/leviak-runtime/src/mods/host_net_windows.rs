//! The host network table (ABI v1.6). Its helper has no counterpart here yet, so listening answers
//! `-ENOSYS`, as where the helper cannot start.

pub(super) fn start() {}

/// A mod's listeners: none here.
pub(super) struct Listeners {
    /// Its `mod.toml` says `network = true`.
    allowed: bool,
}

impl Listeners {
    pub(super) fn new(allowed: bool) -> Self {
        Self { allowed }
    }

    fn listen(&self, backlog: u32, out_port: *mut u16) -> i32 {
        if backlog > i32::MAX as u32 || !out_port.is_aligned() {
            return -libc::EINVAL;
        }
        if self.allowed { -libc::ENOSYS } else { -libc::EACCES }
    }

    pub(super) fn close(&self) {}
}

pub(super) unsafe extern "C" fn listen_host_loopback_ffi(
    ctx: usize,
    _port: u16,
    backlog: u32,
    out_port: *mut u16,
) -> i32 {
    // SAFETY: `ctx` is the mod's own context, as the host gave it.
    let Some(c) = (unsafe { super::mod_ctx(ctx) }) else {
        return -libc::EINVAL;
    };
    c.host_net.listen(backlog, out_port)
}
