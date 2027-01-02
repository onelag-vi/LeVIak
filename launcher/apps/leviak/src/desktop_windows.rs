//! What the launcher asks of the system.

use std::collections::HashMap;
use std::ffi::{CStr, OsString, c_void};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::ptr;

/// Why LeVIak cannot install, update or build itself here.
pub const NO_INSTALL: Option<&str> = Some("New versions come through the home page");

/// Why mods cannot be added here.
pub const NO_MODS: Option<&str> = Some("Mods are Linux programs, and LeVIak does not load them on Windows.");

const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFinalPathNameByHandleW(file: *mut c_void, out: *mut u16, len: u32, flags: u32) -> u32;
    fn GetConsoleProcessList(out: *mut u32, len: u32) -> u32;
    fn FreeConsole() -> i32;
    fn AllocConsole() -> i32;
    fn GetConsoleWindow() -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *const c_void;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, out: *mut u16, len: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ShowWindow(window: *mut c_void, how: i32) -> i32;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: *mut c_void,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegGetValueW(
        key: usize,
        sub: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        out: *mut c_void,
        len: *mut u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Opens a folder, a file or a web page in the user's own program for it. Of files, only those that
/// hold text or a picture: opening another could run it, so its folder is shown.
pub fn open(what: &str) {
    const SHOW: i32 = 1;
    const PLAIN: [&str; 10] = ["csv", "ini", "jpeg", "jpg", "json", "jsonl", "log", "md", "png", "toml"];
    let path = Path::new(what);
    let web = ["https://", "http://"].iter().any(|scheme| what.starts_with(scheme));
    let plain = path.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| {
        kind.eq_ignore_ascii_case("txt") || PLAIN.iter().any(|plain| kind.eq_ignore_ascii_case(plain))
    });
    let shown = match path.parent() {
        _ if web || path.is_dir() => what.into(),
        Some(folder) if path.is_file() => if plain { what.into() } else { folder.as_os_str().to_owned() },
        _ => return,
    };
    let run = |verb: &str, file: &[u16]| {
        // SAFETY: names that end in a zero, and nothing else.
        unsafe { ShellExecuteW(ptr::null_mut(), wide(verb).as_ptr(), file.as_ptr(), ptr::null(), ptr::null(), SHOW) }
    };
    const NO_PROGRAM: isize = 31;
    let file: Vec<u16> = shown.encode_wide().chain([0]).collect();
    // Windows has no program for some of these, `.toml` among them, until the user chooses one.
    if run("open", &file) == NO_PROGRAM {
        run("openas", &file);
    }
}

/// Opens Windows' own window for the size of the virtual memory, which only the user changes.
pub fn virtual_memory() {
    const SHOW: i32 = 1;
    let folder = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let program: Vec<u16> = Path::new(&folder).join(r"System32\SystemPropertiesPerformance.exe").as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: names that end in a zero, and nothing else.
    unsafe { ShellExecuteW(ptr::null_mut(), wide("open").as_ptr(), program.as_ptr(), wide("/pagefile").as_ptr(), ptr::null(), SHOW) };
}

/// Opens a file that is no link: one is opened as itself, which is no file.
pub fn open_itself(path: &Path) -> io::Result<File> {
    File::options().read(true).custom_flags(OPEN_REPARSE_POINT).open(path)
}

/// Opens a folder that is no link, for [`beneath`].
pub fn open_folder(path: &Path) -> io::Result<File> {
    let folder = File::options().read(true).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(path)?;
    if folder.metadata()?.is_dir() { Ok(folder) } else { Err(ErrorKind::NotADirectory.into()) }
}

/// Where an open file is, links followed.
fn place(file: &File) -> io::Result<PathBuf> {
    let mut name = vec![0; 1024];
    loop {
        // SAFETY: an open file, and room of the length given.
        let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, 0) };
        match len as usize {
            0 => return Err(io::Error::last_os_error()),
            len if len < name.len() => return Ok(OsString::from_wide(&name[..len]).into()),
            len => name.resize(len + 1, 0),
        }
    }
}

/// Opens what is at `path` inside `folder`, and refuses a path that leaves it: an absolute one, `..`
/// or a link.
pub fn beneath(folder: &File, path: &Path) -> io::Result<File> {
    let folder = place(folder)?;
    let mut within = PathBuf::new();
    for part in path.components() {
        match part {
            // A colon names another stream of a file.
            Component::Normal(name) if !name.as_encoded_bytes().contains(&b':') => within.push(name),
            Component::CurDir => {}
            Component::ParentDir if within.pop() => {}
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
    }
    // Windows has no one call for this, so where the file was found is asked once it is open. The
    // folder's name is `\\?\`, under which no part names a device.
    let file = File::options().read(true).custom_flags(BACKUP_SEMANTICS).open(folder.join(within))?;
    if place(&file)?.starts_with(&folder) { Ok(file) } else { Err(ErrorKind::InvalidInput.into()) }
}

pub fn has_display() -> bool {
    true
}

/// Runs `command` to its end, and ends it when this process ends.
/// `input` is given to it whole: it reads all of that before it answers. One that ends before
/// still has its exit waited for.
pub fn run_while_we_live(command: &mut Command, input: &str) -> io::Result<Output> {
    let (mut child, _group) = crate::host::spawn(command.stdin(Stdio::piped()).stdout(Stdio::piped()), &[])?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = io::Write::write_all(&mut stdin, input.as_bytes());
    }
    child.wait_with_output()
}

#[expect(dead_code, reason = "LeVIak does not install itself here")]
/// Runs `command` in this process's place. Returns only when it cannot.
pub fn replace(command: &mut Command) -> io::Error {
    match command.spawn() {
        Ok(_) => leviak_linux::sys::exit(0),
        Err(error) => error,
    }
}

/// Whether this Windows is Wine's, as on Linux: its ntdll then has one function more.
pub fn on_wine() -> bool {
    // SAFETY: names that end in a zero, looked up in a library every process has.
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        !ntdll.is_null() && !GetProcAddress(ntdll, c"wine_get_version".as_ptr()).is_null()
    }
}

/// The terminal a program gets that was not started from one: it is put out of sight, not closed,
/// as the programs the launcher starts share it and are asked to end through it.
pub fn hide_own_console() {
    #[repr(C)]
    struct Options {
        mode: i32,
        use_show: i32,
        show: u16,
    }
    type Alloc = unsafe extern "system" fn(*const Options, *mut i32) -> i32;
    const NO_WINDOW: i32 = 2;
    const HIDE: i32 = 0;
    const NAME: &CStr = c"AllocConsoleWithOptions";
    let mut sharing = [0; 2];
    // SAFETY: out-pointers of the lengths given, names that end in a zero, and the one function of
    // that name, which newer systems have and has this signature.
    unsafe {
        if GetConsoleProcessList(sharing.as_mut_ptr(), 2) != 1 {
            return;
        }
        let alloc = GetProcAddress(GetModuleHandleW(wide("kernel32.dll").as_ptr()), NAME.as_ptr());
        if alloc.is_null() {
            ShowWindow(GetConsoleWindow(), HIDE);
            return;
        }
        let alloc: Alloc = std::mem::transmute(alloc);
        FreeConsole();
        if alloc(&Options { mode: NO_WINDOW, use_show: 0, show: 0 }, ptr::null_mut()) < 0 && AllocConsole() != 0 {
            ShowWindow(GetConsoleWindow(), HIDE);
        }
    }
}

/// The names people know the connected monitors by.
pub fn monitor_names() -> HashMap<String, String> {
    leviak_linux::drm::connector_display_names()
}

/// A value of Steam's, of the user who runs this.
fn steam_value(sub: &str, name: &str, kinds: u32, out: &mut [u16]) -> Option<usize> {
    const CURRENT_USER: usize = 0xFFFF_FFFF_8000_0001;
    let mut len = size_of_val(out) as u32;
    // SAFETY: names that end in a zero, and room of the length given.
    let status = unsafe {
        RegGetValueW(
            CURRENT_USER,
            wide(sub).as_ptr(),
            wide(name).as_ptr(),
            kinds,
            ptr::null_mut(),
            out.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (status == 0).then_some(len as usize / 2)
}

/// Where Steam keeps its accounts' folders.
pub fn steam_accounts(_home: &Path) -> Vec<PathBuf> {
    const TEXT: u32 = 2;
    let mut text = [0; 1024];
    steam_value(r"Software\Valve\Steam", "SteamPath", TEXT, &mut text)
        .map(|len| PathBuf::from(OsString::from_wide(&text[..len.saturating_sub(1)])).join("userdata"))
        .into_iter()
        .collect()
}

/// Steam leaves its process's number when it ends badly, and another may have it since.
pub fn steam_runs() -> io::Result<bool> {
    const NUMBER: u32 = 0x10;
    const LIMITED_INFORMATION: u32 = 0x1000;
    let mut pid = [0; 2];
    if steam_value(r"Software\Valve\Steam\ActiveProcess", "pid", NUMBER, &mut pid).is_none() {
        return Ok(false);
    }
    let pid = u32::from(pid[0]) | u32::from(pid[1]) << 16;
    let mut name = [0; 1024];
    let mut len = name.len() as u32;
    // SAFETY: room of the length given, and a handle closed once.
    let known = unsafe {
        let process = OpenProcess(LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Ok(false);
        }
        let known = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        known
    };
    let file = PathBuf::from(OsString::from_wide(&name[..if known { len as usize } else { 0 }]));
    Ok(file.file_name().is_some_and(|name| name.eq_ignore_ascii_case("steam.exe")))
}

/// The one name of what is at `path`, as other programs take it: without the `\\?\` of the system.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    let plain = real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).filter(|rest| rest.as_bytes().get(1) == Some(&b':'));
    Ok(plain.map(PathBuf::from).unwrap_or(real))
}

/// An argument as a program's command line has it.
pub fn steam_quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in text.chars() {
        // Backslashes count as such but before a quotation mark.
        if c == '"' {
            quoted.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        quoted.push(c);
    }
    quoted.extend(std::iter::repeat_n('\\', slashes));
    quoted.push('"');
    quoted
}

/// The name of the file beside `link` that [`crate::host::link_beside`] made it another name of.
pub fn linked_beside(link: &Path) -> Option<OsString> {
    let id = |path: &Path| Some(leviak_linux::fs::stat(path).ok()?.id);
    let (own, name) = (id(link)?, link.file_name()?);
    let beside = std::fs::read_dir(link.parent()?).ok()?.flatten();
    beside.map(|entry| entry.file_name()).find(|other| other != name && id(&link.with_file_name(other)) == Some(own))
}

/// Makes a link at `at`, and tells whether this system lets a user make one to that: a symbolic
/// link needs a right, and a junction, which does not, leads only to a folder.
#[cfg(test)]
pub fn link(to: impl AsRef<Path>, at: impl AsRef<Path>) -> bool {
    let (to, at) = (to.as_ref(), at.as_ref());
    // `cmd` reads a slash as the start of an option.
    let plain = |path: &Path| path.to_str().unwrap().replace('/', r"\");
    to.is_dir() && Command::new("cmd").args(["/c", "mklink", "/J"]).args([at, to].map(plain)).output().unwrap().status.success()
}

/// Puts a folder's changed names on the disk, which Windows does by itself.
pub fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_beneath_a_folder_opens_and_one_outside_does_not() {
        let home = tempfile::tempdir().unwrap();
        let own = home.path().join("own");
        std::fs::create_dir_all(own.join("sub")).unwrap();
        for file in ["own/a.txt", "own/sub/b.txt", "secret.txt"] {
            std::fs::write(home.path().join(file), b"x").unwrap();
        }
        let secret = home.path().join("secret.txt");
        let folder = open_folder(&own).unwrap();
        for (path, opens) in [
            ("a.txt", true),
            ("./sub/../a.txt", true),
            (r"sub\b.txt", true),
            ("../secret.txt", false),
            ("sub/../../secret.txt", false),
            (secret.to_str().unwrap(), false),
            (r"\secret.txt", false),
            (r"\\server\share\a.txt", false),
            ("a.txt:other", false),
            ("NUL", false),
        ] {
            assert_eq!(beneath(&folder, Path::new(path)).is_ok(), opens, "{path}");
        }
    }

    /// A junction needs no right, as a symbolic link does.
    #[test]
    fn a_junction_does_not_lead_out_of_a_folder() {
        let home = tempfile::tempdir().unwrap();
        let (own, outside) = (home.path().join("own"), home.path().join("outside"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.txt"), b"x").unwrap();
        assert!(link(&outside, own.join("out")));
        let folder = open_folder(&own).unwrap();
        assert!(beneath(&folder, Path::new("out/a.txt")).is_err());
        assert!(open_folder(&own.join("out")).is_err());
        assert!(!open_itself(&own.join("out")).is_ok_and(|file| file.metadata().unwrap().is_file()));
    }

    #[test]
    fn the_real_name_of_a_file_is_one_other_programs_take() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join("Config")).unwrap();
        let real = real_path(&home.path().join("config")).unwrap();
        assert!(real.ends_with("Config"), "{}", real.display());
        assert!(!real.to_str().unwrap().starts_with(r"\\"), "{}", real.display());
        assert_eq!(real.canonicalize().unwrap(), home.path().join("Config").canonicalize().unwrap());
    }

    #[test]
    fn a_program_reads_a_quoted_argument_back() {
        for (text, quoted) in [
            (r"E:\Games\a b", r#""E:\Games\a b""#),
            (r"E:\a b\", r#""E:\a b\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(steam_quote(text), quoted);
        }
    }
}
