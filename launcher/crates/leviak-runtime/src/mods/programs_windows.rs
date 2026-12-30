//! The programs table (ABI v1.4). Its helper has no counterpart here yet, so `run` answers
//! `ENOSYS`, as where the helper cannot start.

use leviak_mod::programs::{ProgramRun, ProgramStarted};

pub(super) fn start(_network: bool) {}

pub(super) unsafe extern "C" fn run(ctx: usize, run: *const ProgramRun, started: *mut ProgramStarted) -> i32 {
    // SAFETY: the mod lends a table that starts with its `size`, for this call only.
    if run.is_null()
        || started.is_null()
        || unsafe { run.cast::<u32>().read_unaligned() } < ProgramRun::SIZE_V1_4
    {
        return libc::EINVAL;
    }
    // SAFETY: `size` says the v1.4 fields are there.
    let flags = unsafe { (&raw const (*run).flags).read_unaligned() };
    if flags & ProgramRun::NETWORK != 0 && ctx == 0 {
        return libc::EACCES;
    }
    libc::ENOSYS
}
