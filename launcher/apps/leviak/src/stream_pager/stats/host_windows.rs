//! The handles and memory of this process, asked of the system.

use super::MapCensus;
use leviak_windows::mem::os::{Region, region};
use std::ffi::c_void;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
}

/// Open handles of this process.
pub(super) fn open_fds() -> Option<u64> {
    let mut count = 0;
    // SAFETY: this process's own handle, and a valid out-pointer.
    let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    (ok != 0).then_some(u64::from(count))
}

/// The runs of pages in use, each of one state and protection.
fn runs() -> impl Iterator<Item = Region> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let run = region(at)?;
        at = run.range.end;
        Some(run)
    })
    .filter(|run| !run.free)
}

pub(super) fn map_count() -> Option<u64> {
    Some(runs().count() as u64)
}

/// The runs in all, those starting in each of `windows`, and how many of each name.
pub(super) fn map_census(windows: &[(usize, usize); 2]) -> Option<MapCensus> {
    let mut inside = [0u64; 2];
    let mut names = [("image", 0u64), ("committed", 0), ("reserved", 0)];
    for run in runs() {
        let name = if run.image { 0 } else if run.committed { 1 } else { 2 };
        names[name].1 += 1;
        for (n, &(from, to)) in inside.iter_mut().zip(windows) {
            *n += u64::from(from <= run.range.start && run.range.start < to);
        }
    }
    let lines = names.iter().map(|&(_, n)| n).sum();
    names.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    let top = names.map(|(name, n)| format!("{name}:{n}")).join(",");
    Some((lines, inside, top))
}

#[cfg(test)]
mod tests {
    use super::*;
    use leviak_windows::mem::{self, Access, Owner, PAGE, Place};

    #[test]
    fn the_runs_of_a_window_are_counted_by_where_they_start() {
        let len = 4 * PAGE;
        let a = mem::reserve(Place::Anywhere, len, PAGE, Owner::Title).unwrap();
        let b = mem::reserve(Place::Anywhere, len, PAGE, Owner::Title).unwrap();
        mem::commit(a + PAGE, PAGE, Access::ReadWrite).unwrap();
        let windows = [(a, a + len), (b, b + len)];
        let (lines, inside, top) = map_census(&windows).unwrap();
        assert_eq!(inside, [3, 1], "reserved, committed, reserved; and one reserved whole");
        assert!(lines > 4 && top.contains("image:") && top.contains("reserved:"), "{lines} {top}");
        assert!(map_count().unwrap() > 4);
        mem::release(a).unwrap();
        mem::release(b).unwrap();
    }

    #[test]
    fn an_opened_file_is_one_handle_more_at_least() {
        let before = open_fds().unwrap();
        let files: Vec<_> = (0..64)
            .map(|_| std::fs::File::open(std::env::current_exe().unwrap()).unwrap())
            .collect();
        assert!(open_fds().unwrap() >= before + 32);
        drop(files);
    }
}
