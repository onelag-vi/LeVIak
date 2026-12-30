//! What on this PC can spoil a start on the engine: memory, disk space and the title's files. All of it is a warning
//! the player may play through.
//!
//! The limits follow victory-bogdy's launcher (`launcher/src-tauri/src/preplay.rs`, GPL-3.0-or-later), whose game
//! commits less than this title does at 1440p with everything loaded ahead: about 27 GB in our own runs.

use std::path::Path;

const GIB: u64 = 1 << 30;
/// The title's working set in the world, less what the system takes back from others.
const FREE_RAM: u64 = 10 * GIB;
/// What it commits in the world.
const FREE_COMMIT: u64 = 28 * GIB;
/// A first preparation needs about 12 GB for a while and leaves 3, and the page file may grow on the same drive.
const FREE_DISK: u64 = 14 * GIB;
/// Another program holding this much memory is worth naming.
const HEAVY: u64 = 2 * GIB;
/// `data\ttdb\graphics\ttdb_graphics.ttpf` in the build of the title the engine runs.
const GRAPHICS_TABLE: u64 = 34_411_776;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// Free RAM, in bytes, and the program that holds the most.
    Ram(u64, Option<(String, u64)>),
    /// What may still be committed: RAM and page file together.
    Commit(u64, Option<(String, u64)>),
    Disk(u64),
    /// A file of the title's that is missing, or not the one of the build the engine runs.
    File(&'static str),
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub free_ram: Option<u64>,
    pub free_commit: Option<u64>,
    pub free_disk: Option<u64>,
    pub heaviest: Option<(String, u64)>,
}

/// What `facts` warn of.
fn judged(facts: &Facts) -> Vec<Warning> {
    let heavy = facts.heaviest.clone().filter(|(_, bytes)| *bytes >= HEAVY);
    let mut found = Vec::new();
    // Too little to commit ends the title; too little RAM only slows it, and one warning about memory is enough.
    if let Some(free) = facts.free_commit.filter(|free| *free < FREE_COMMIT) {
        found.push(Warning::Commit(free, heavy));
    } else if let Some(free) = facts.free_ram.filter(|free| *free < FREE_RAM) {
        found.push(Warning::Ram(free, heavy));
    }
    found.extend(facts.free_disk.filter(|free| *free < FREE_DISK).map(Warning::Disk));
    found
}

fn title_files(game: &Path) -> Vec<Warning> {
    let mut found = Vec::new();
    let table = game.join("data").join("ttdb").join("graphics").join("ttdb_graphics.ttpf");
    if std::fs::metadata(table).map_or(0, |data| data.len()) != GRAPHICS_TABLE {
        found.push(Warning::File("ttdb_graphics.ttpf"));
    }
    if !game.join("appdata0.rpf").is_file() {
        found.push(Warning::File("appdata0.rpf"));
    }
    found
}

/// Everything worth a warning before a start of the title in `game`, with its caches in `cache`.
pub fn warnings(game: &Path, cache: &Path) -> Vec<Warning> {
    let mut found = judged(&facts(cache));
    found.extend(title_files(game));
    found
}

#[cfg(not(windows))]
fn facts(_cache: &Path) -> Facts {
    Facts::default()
}

#[cfg(windows)]
fn facts(cache: &Path) -> Facts {
    let (free_ram, free_commit) = system::memory().unzip();
    Facts { free_ram, free_commit, free_disk: system::disk(cache), heaviest: system::heaviest() }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    #[derive(Default)]
    struct Status {
        length: u32,
        load: u32,
        total_ram: u64,
        free_ram: u64,
        total_commit: u64,
        free_commit: u64,
        rest: [u64; 3],
    }

    /// `PROCESS_MEMORY_COUNTERS_EX`, of which only what a program committed is read.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        length: u32,
        faults: u32,
        sizes: [usize; 8],
        private: usize,
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(out: *mut Status) -> i32;
        fn GetDiskFreeSpaceExW(folder: *const u16, free: *mut u64, total: *mut u64, all: *mut u64) -> i32;
        fn K32EnumProcesses(out: *mut u32, len: u32, used: *mut u32) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, out: *mut Counters, len: u32) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, out: *mut u16, len: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    /// Free RAM, and what may still be committed.
    pub fn memory() -> Option<(u64, u64)> {
        let mut status = Status { length: size_of::<Status>() as u32, ..Status::default() };
        // SAFETY: a structure of the length it names.
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some((status.free_ram, status.free_commit))
    }

    /// Free space where `folder` is or will be.
    pub fn disk(folder: &Path) -> Option<u64> {
        let there = folder.ancestors().find(|folder| folder.is_dir())?;
        let name: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
        let (mut free, mut total, mut all) = (0, 0, 0);
        // SAFETY: a name that ends in a zero, and room for the three answers.
        (unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, &mut all) } != 0).then_some(free)
    }

    /// The program with the most memory of its own, its processes counted together: a browser is many.
    pub fn heaviest() -> Option<(String, u64)> {
        const QUERY_LIMITED: u32 = 0x1000;
        let (mut pids, mut used) = (vec![0u32; 4096], 0u32);
        // SAFETY: room for the length given.
        if unsafe { K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut used) } == 0 {
            return None;
        }
        pids.truncate(used as usize / 4);
        let mut programs = std::collections::HashMap::<String, u64>::new();
        for pid in pids.into_iter().filter(|&pid| pid != 0 && pid != std::process::id()) {
            let mut counters = Counters { length: size_of::<Counters>() as u32, ..Counters::default() };
            let (mut name, mut length) = ([0u16; 1024], 1024u32);
            // SAFETY: a handle checked and closed here, and room of the lengths given.
            let named = unsafe {
                let process = OpenProcess(QUERY_LIMITED, 0, pid);
                if process.is_null() {
                    continue;
                }
                let measured = K32GetProcessMemoryInfo(process, &mut counters, size_of::<Counters>() as u32) != 0;
                let named = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length) != 0;
                CloseHandle(process);
                measured && named
            };
            if named {
                let path = String::from_utf16_lossy(&name[..length as usize]);
                let program = Path::new(&path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                *programs.entry(program).or_default() += counters.private as u64;
            }
        }
        programs.into_iter().max_by_key(|(_, bytes)| *bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fine() -> Facts {
        Facts { free_ram: Some(20 * GIB), free_commit: Some(40 * GIB), free_disk: Some(100 * GIB), heaviest: Some(("SignalRgb".into(), 5 * GIB)) }
    }

    #[test]
    fn a_pc_with_room_gets_no_warning() {
        assert_eq!(judged(&fine()), []);
        assert_eq!(judged(&Facts::default()), [], "what could not be read is no problem");
    }

    #[test]
    fn one_warning_about_memory_names_the_program_that_holds_the_most() {
        let short = Facts { free_ram: Some(4 * GIB), free_commit: Some(9 * GIB), ..fine() };
        assert_eq!(judged(&short), [Warning::Commit(9 * GIB, Some(("SignalRgb".into(), 5 * GIB)))]);
        let light = Facts { free_ram: Some(4 * GIB), heaviest: Some(("notepad".into(), GIB)), ..fine() };
        assert_eq!(judged(&light), [Warning::Ram(4 * GIB, None)]);
    }

    #[test]
    fn a_missing_or_changed_file_of_the_title_is_named() {
        let game = tempfile::tempdir().unwrap();
        assert_eq!(title_files(game.path()).len(), 2);
        let table = game.path().join("data/ttdb/graphics");
        std::fs::create_dir_all(&table).unwrap();
        std::fs::File::create(table.join("ttdb_graphics.ttpf")).unwrap().set_len(GRAPHICS_TABLE).unwrap();
        std::fs::write(game.path().join("appdata0.rpf"), "x").unwrap();
        assert_eq!(title_files(game.path()), []);
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_answers() {
        let facts = facts(&std::env::temp_dir().join("not there yet"));
        assert!(facts.free_ram.is_some_and(|free| free > 0) && facts.free_commit.is_some() && facts.free_disk.is_some());
        assert!(facts.heaviest.is_some_and(|(name, bytes)| !name.is_empty() && bytes > 0));
    }
}
