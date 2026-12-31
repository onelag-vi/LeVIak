//! What on this PC can spoil a start on the engine: memory, disk space and the title's files. All of it is a warning
//! the player may play through.
//!
//! The checks follow victory-bogdy's launcher (`launcher/src-tauri/src/preplay.rs`, GPL-3.0-or-later). The limits are our own
//! runs': the title keeps some 9 GB in RAM and commits 14 GB at 1920x1080, and 18 to 24 GB at 3840x2160 in Ultra. What the
//! page files may still grow by counts as there: Windows grows them by itself, up to three times the RAM.

use std::path::Path;

const GIB: u64 = 1 << 30;
/// The title's working set in the world, less what the system takes back from others.
const FREE_RAM: u64 = 9 * GIB;
/// What it commits in the world at the smaller sizes, with some room.
const FREE_COMMIT: u64 = 18 * GIB;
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
    /// What may still be committed: RAM and page files together, with what those may grow by.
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

/// The PC's RAM, in bytes.
pub fn ram() -> Option<u64> {
    #[cfg(windows)]
    return system::ram();
    #[cfg(not(windows))]
    None
}

/// What may still be committed, the page files' growth in it.
pub fn left() -> Option<u64> {
    #[cfg(windows)]
    return system::memory().map(|(_, left)| left);
    #[cfg(not(windows))]
    None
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

    /// A page file: its drive (`C:\\`), and its largest size in bytes where it is not Windows' to choose.
    #[derive(Debug, PartialEq, Eq)]
    pub struct PageFile {
        root: String,
        most: Option<u64>,
    }

    #[link(name = "advapi32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RegGetValueW(key: isize, path: *const u16, name: *const u16, flags: u32, kind: *mut u32, out: *mut c_void, len: *mut u32) -> i32;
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

    fn status() -> Option<Status> {
        let mut status = Status { length: size_of::<Status>() as u32, ..Status::default() };
        // SAFETY: a structure of the length it names.
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
    }

    pub fn ram() -> Option<u64> {
        status().map(|status| status.total_ram)
    }

    /// Free RAM, and what may still be committed, with what the page files may grow by.
    pub fn memory() -> Option<(u64, u64)> {
        let status = status()?;
        let files = page_files(&paging());
        let drives: Vec<Option<(u64, u64)>> = files.iter().map(|file| space(Path::new(&file.root))).collect();
        Some((status.free_ram, status.free_commit + growth(status.total_commit, status.total_ram, &files, &drives)))
    }

    /// What the page files may still grow by, each on a drive of the size and free space in `drives`. The rule is the engine's
    /// (`crates/leviak-gpu/src/memguard.rs`): one of Windows' own grows to three times the RAM, at least 4 GB, but to no more
    /// than an eighth of its drive, and 8 GB of the drive stay free.
    pub fn growth(commit: u64, ram: u64, files: &[PageFile], drives: &[Option<(u64, u64)>]) -> u64 {
        const GIB: u64 = 1 << 30;
        let (mut most, mut room, mut seen) = (0, 0, Vec::new());
        for (file, drive) in files.iter().zip(drives) {
            let Some((total, free)) = *drive else { continue };
            most += file.most.unwrap_or_else(|| (3 * ram).max(4 * GIB).min(total / 8));
            if !seen.contains(&&file.root) {
                seen.push(&file.root);
                room += free.saturating_sub(8 * GIB);
            }
        }
        most.saturating_sub(commit.saturating_sub(ram)).min(room)
    }

    /// The page files `lines` name, each `C:\\pagefile.sys 16384 32768`; a size of 0 leaves it to Windows. `?:` is a drive of
    /// Windows' choice, taken as `C:`.
    pub fn page_files(lines: &[String]) -> Vec<PageFile> {
        let one = |line: &String| {
            let line = line.trim();
            let drive = line.chars().next().filter(|_| line.get(1..3) == Some(":\\"))?;
            let mut numbers = line.split_whitespace().rev().map_while(|word| word.parse::<u64>().ok());
            let most = numbers.next().filter(|most| *most > 0).map(|most| most << 20);
            Some(PageFile { root: format!("{}:\\", if drive == '?' { 'C' } else { drive.to_ascii_uppercase() }), most })
        };
        lines.iter().filter_map(one).collect()
    }

    /// Windows' own list of the page files.
    fn paging() -> Vec<String> {
        const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
        const TEXTS: u32 = 0x20 | 0x02;
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (path, name) = (wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"), wide("PagingFiles"));
        let mut text = [0u16; 2048];
        let mut length = size_of_val(&text) as u32;
        // SAFETY: names that end in a zero, and room of the length given.
        let failed = unsafe { RegGetValueW(LOCAL_MACHINE, path.as_ptr(), name.as_ptr(), TEXTS, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut length) };
        if failed != 0 {
            return Vec::new();
        }
        String::from_utf16_lossy(&text[..length as usize / 2]).split('\0').filter(|line| !line.is_empty()).map(str::to_owned).collect()
    }

    /// Free space where `folder` is or will be.
    pub fn disk(folder: &Path) -> Option<u64> {
        space(folder).map(|(_, free)| free)
    }

    /// The size of the drive `folder` is on, and what is free there.
    fn space(folder: &Path) -> Option<(u64, u64)> {
        let there = folder.ancestors().find(|folder| folder.is_dir())?;
        let name: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
        let (mut free, mut total, mut all) = (0, 0, 0);
        // SAFETY: a name that ends in a zero, and room for the three answers.
        (unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, &mut all) } != 0).then_some((total, free))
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
        let small = Facts { free_ram: Some(10 * GIB), free_commit: Some(24 * GIB), ..fine() };
        assert_eq!(judged(&small), [], "a PC of 16 GB whose page file Windows may grow");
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
    fn what_the_page_files_may_grow_by_counts() {
        use super::system::{growth, page_files};
        let files = |lines: &[&str]| page_files(&lines.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>());
        let drive = Some((1000 * GIB, 100 * GIB));
        for own in [r"?:\pagefile.sys", r"c:\pagefile.sys 0 0"] {
            assert_eq!(growth(18 * GIB, 16 * GIB, &files(&[own]), &[drive]), 46 * GIB, "three times the RAM, less what is there: {own}");
        }
        assert_eq!(growth(18 * GIB, 16 * GIB, &files(&[r"C:\pagefile.sys 0 0"]), &[Some((1000 * GIB, 20 * GIB))]), 12 * GIB, "a full drive");
        assert_eq!(growth(18 * GIB, 16 * GIB, &files(&[r"D:\page file.sys 2048 4096"]), &[drive]), 2 * GIB, "one of a chosen size");
        assert_eq!(growth(16 * GIB, 16 * GIB, &files(&[]), &[]), 0, "none at all");
        assert_eq!(growth(18 * GIB, 16 * GIB, &files(&[r"C:\pagefile.sys 0 0"]), &[None]), 0, "a drive that does not answer");
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_answers() {
        let facts = facts(&std::env::temp_dir().join("not there yet"));
        assert!(facts.free_ram.is_some_and(|free| free > 0) && facts.free_commit.is_some() && facts.free_disk.is_some());
        assert!(ram().is_some_and(|ram| ram > GIB) && left().is_some_and(|left| left > 0));
        assert!(facts.heaviest.is_some_and(|(name, bytes)| !name.is_empty() && bytes > 0));
    }
}
