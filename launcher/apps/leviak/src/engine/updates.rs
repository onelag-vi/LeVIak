//! This project's own updates: the releases of its page (`brand::HOME`), each of which brings the launcher and the engine together. Where
//! that page does not answer, another with the same releases stands in for it (`brand::BACKUP`).
//!
//! Asking says nothing about this PC. A release is downloaded only when the player asks for it, and is put in place only when its sheet
//! carries the project's signature (`brand::RELEASE_KEY`): whoever else could write to that page cannot change this program with it. What
//! the player owns (settings, saves, mods, photos, prepared graphics) is not touched, and what was there before comes back when the new
//! one cannot be put in place. `scripts/empacotar.py` makes the files of a release.

use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use leviak_gui::brand;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The most an answer with the list of releases, a sheet and a package may weigh.
const LIST: u64 = 4 << 20;
const SHEET: u64 = 64 << 10;
const PACKAGE: u64 = 1 << 30;
/// What a package holds besides the launcher itself, each taking the place of its namesake.
const PARTS: [&str; 6] = ["engine", "licenses", "LICENSE", "NOTICE.md", "NOVIDADES.md", "LEIA-ME.md"];
/// Beside the launcher: what is being brought in, and what it took the place of until the next start.
const COMING: &str = "update.new";
const GONE: &str = "update.old";
/// What the engine made on this PC from the player's own copy, which a new engine takes over.
const MADE: &str = "native";

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    /// `0.2`, as its tag writes it.
    pub version: String,
    pub page: String,
}

/// What a release says of its package, once its signature is right.
#[derive(Debug, PartialEq, Eq)]
struct Sheet {
    size: u64,
    sha256: String,
}

/// The pages the releases come from, in the order they are asked. `LEVIAK_UPDATES` names others (a space between two), to try them out:
/// the signature is asked for there too.
fn homes() -> Vec<String> {
    let pages = std::env::var("LEVIAK_UPDATES").unwrap_or_else(|_| format!("{} {}", brand::HOME, brand::BACKUP));
    pages.split_whitespace().map(|page| page.trim_end_matches('/').to_owned()).filter(|page| page.starts_with("https://") || local(page)).collect()
}

/// Tries `what` with each of the pages until one does it. What the first of them said is what counts where none does.
fn first<T>(pages: &[String], mut what: impl FnMut(&str) -> Result<T, String>) -> Result<T, String> {
    let mut wrong = None;
    for page in pages {
        match what(page) {
            Ok(done) => return Ok(done),
            Err(why) => {
                tracing::warn!("updates: {page}: {why}");
                wrong.get_or_insert(why);
            }
        }
    }
    Err(wrong.unwrap_or_else(|| "no page to ask".into()))
}

/// Where a program reads the releases of `page`, which is `https://host/owner/name`.
fn list(page: &str) -> Option<String> {
    let (host, project) = page.split_at(page.match_indices('/').nth(2)?.0);
    Some(match host {
        "https://github.com" => format!("https://api.github.com/repos{project}/releases?per_page=20"),
        _ => format!("{host}/api/v1/repos{project}/releases?limit=20"),
    })
}

/// Only a page on this very PC may do without encryption.
fn local(address: &str) -> bool {
    address.starts_with("http://127.0.0.1:")
}

/// The folder an update changes: that of a launcher with its engine beside it.
fn folder() -> Option<&'static Path> {
    leviak_core::paths::portable()
}

/// This launcher's version as its tag writes it (`0.1` of `0.1.0`), and the page that tells of it.
pub fn own() -> (&'static str, String) {
    let version = brand::VERSION.strip_suffix(".0").filter(|short| short.contains('.')).unwrap_or(brand::VERSION);
    let page = if brand::HOME.is_empty() { String::new() } else { format!("{}/releases/tag/v{version}", brand::HOME) };
    (version, page)
}

pub fn enabled() -> bool {
    !homes().is_empty() && folder().is_some()
}

/// `0.2.0` of `0.2` and of `0.2.0`; none for anything but numbers and dots.
fn version(text: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|part| part.parse().ok().filter(|_| part.bytes().all(|b| b.is_ascii_digit())))
        .collect::<Option<_>>()?;
    match parts[..] {
        [major, minor] => Some([major, minor, 0]),
        [major, minor, patch] => Some([major, minor, patch]),
        _ => None,
    }
}

fn newest(text: &str, own: &str, page: &str) -> Result<Option<Newer>, String> {
    let releases: Vec<Release> = serde_json::from_str(text).map_err(|why| why.to_string())?;
    let own = version(own).ok_or("this launcher's own version is not known")?;
    let newest = releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| release.tag_name.strip_prefix('v'))
        // Numbers and dots only from here on: the addresses are built from it, never taken from the answer.
        .filter_map(|tag| Some((version(tag)?, tag)))
        .max_by_key(|(found, _)| *found)
        .filter(|(found, _)| *found > own);
    Ok(newest.map(|(_, tag)| Newer { version: tag.to_owned(), page: format!("{page}/releases/tag/v{tag}") }))
}

/// A tool Windows itself has, by its full path: nothing of that name beside the launcher is run in its place.
fn tool(name: &str) -> Command {
    #[cfg(windows)]
    let mut command = {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Command::new(Path::new(&windows).join("System32").join(format!("{name}.exe")))
    };
    #[cfg(not(windows))]
    let mut command = Command::new(name);
    crate::host::quiet(&mut command);
    command
}

fn ran(command: &mut Command) -> Result<Vec<u8>, String> {
    let name = Path::new(command.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let said = command.output().map_err(|why| format!("{name}: {why}"))?;
    if said.status.success() {
        return Ok(said.stdout);
    }
    let why = String::from_utf8_lossy(&said.stderr).trim().to_owned();
    Err(if why.is_empty() { format!("{name}: {}", said.status) } else { why })
}

fn curl(address: &str, most: u64) -> Command {
    let only = if local(address) { "=http" } else { "=https" };
    let mut command = tool("curl");
    command.args(["--fail", "--silent", "--show-error", "--location", "--max-redirs", "5", "--proto", only, "--proto-redir", only]);
    command.args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &most.to_string()]);
    command.args(["--user-agent", "curl", address]);
    command
}

/// Asks once whether there is a release newer than this launcher.
pub fn check() -> Result<Option<Newer>, String> {
    first(&homes(), |page| {
        let said = ran(&mut curl(&list(page).ok_or("the page of the releases has no project in it")?, LIST))?;
        newest(&String::from_utf8_lossy(&said), brand::VERSION, page)
    })
}

/// The pages to download `newer` from: the one that told of it, then the others.
fn sources(mut pages: Vec<String>, newer: &Newer) -> Vec<String> {
    pages.sort_by_key(|page| !newer.page.strip_prefix(page.as_str()).is_some_and(|rest| rest.starts_with('/')));
    pages
}

/// Reads the sheet of `of`'s package: lines `key value`, the last of them the signature of all that stands above it.
fn sheet(text: &str, of: &str, key: &str) -> Result<Sheet, String> {
    let (signed, signature) = text.rsplit_once("signature ").ok_or("the release has no signature")?;
    let key = STANDARD.decode(key).map_err(|why| why.to_string())?;
    let signature = STANDARD.decode(signature.trim()).map_err(|_| "the release's signature cannot be read")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(signed.as_bytes(), &signature)
        .map_err(|_| "the release is not signed by this project")?;
    let value = |key: &str| signed.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(' ')).map(str::trim);
    // An older release, signed in its day, does not pass for a new one.
    if value("version") != Some(of) {
        return Err("the release's sheet is of another version".into());
    }
    let size = value("size").and_then(|size| size.parse().ok()).filter(|size| *size <= PACKAGE).ok_or("the release's sheet has no size")?;
    let sha256 = value("sha256").filter(|sum| sum.len() == 64).ok_or("the release's sheet has no sum")?.to_ascii_lowercase();
    Ok(Sheet { size, sha256 })
}

fn sum(file: &Path) -> Result<String, String> {
    let mut file = fs::File::open(file).map_err(|why| why.to_string())?;
    let mut all = Sha256::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        match file.read(&mut piece).map_err(|why| why.to_string())? {
            0 => return Ok(format!("{:x}", all.finalize())),
            read => all.update(&piece[..read]),
        }
    }
}

fn remove(what: &Path) -> std::io::Result<()> {
    let done = if what.is_dir() { fs::remove_dir_all(what) } else { fs::remove_file(what) };
    done.or_else(|why| if why.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(why) })
}

/// Downloads `newer`, checks it and unpacks it beside the launcher. `progress` hears how much of how much is here.
pub fn download(newer: &Newer, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let folder = folder().ok_or("the launcher has no engine beside it")?;
    let coming = folder.join(COMING);
    first(&sources(homes(), newer), |page| {
        remove(&coming).and_then(|()| fs::create_dir(&coming)).map_err(|why| format!("{}: {why}", coming.display()))?;
        let done = fetch(page, newer, &coming, &progress);
        if done.is_err() {
            let _ = remove(&coming);
        }
        done
    })
}

fn fetch(page: &str, newer: &Newer, coming: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let tag = &newer.version;
    let of = |end: &str| format!("{page}/releases/download/v{tag}/LeVIak-v{tag}{end}");
    let text = ran(&mut curl(&of(".txt"), SHEET))?;
    let sheet = sheet(&String::from_utf8_lossy(&text), tag, brand::RELEASE_KEY)?;

    let package = coming.join("package.zip");
    let mut running = curl(&of("-windows.zip"), sheet.size)
        .arg("--output")
        .arg(&package)
        // Not this launcher's own: a program that opened it may have left it handles that mean nothing here, and then nothing starts.
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|why| format!("curl: {why}"))?;
    let ended = loop {
        if let Some(ended) = running.try_wait().map_err(|why| why.to_string())? {
            break ended;
        }
        progress(fs::metadata(&package).map_or(0, |file| file.len()), sheet.size);
        std::thread::sleep(Duration::from_millis(250));
    };
    if !ended.success() {
        let mut why = String::new();
        let _ = running.stderr.take().map(|mut said| said.read_to_string(&mut why));
        return Err(if why.trim().is_empty() { format!("curl: {ended}") } else { why.trim().to_owned() });
    }
    progress(sheet.size, sheet.size);
    if fs::metadata(&package).map(|file| file.len()).ok() != Some(sheet.size) || sum(&package)? != sheet.sha256 {
        return Err("the download is not what the release's sheet says".into());
    }
    ran(tool("tar").arg("-xf").arg(&package).arg("-C").arg(coming))?;
    fs::remove_file(&package).map_err(|why| why.to_string())?;
    let launcher = format!("{}.exe", brand::NAME);
    if !coming.join(&launcher).is_file() || !super::NEEDED.iter().all(|file| coming.join("engine").join(file).is_file()) {
        return Err("the release's package is not whole".into());
    }
    Ok(())
}

/// Puts what [`download`] brought in the place of what is there, and gives the launcher to start next.
pub fn install() -> Result<PathBuf, String> {
    let folder = folder().ok_or("the launcher has no engine beside it")?;
    let own = std::env::current_exe().map_err(|why| why.to_string())?;
    let own = own.file_name().ok_or("the launcher's own name is not known")?;
    exchange(folder, own)?;
    Ok(folder.join(own))
}

/// The parts of a package, each by its name there and the name it gets here: the launcher keeps the one the player gave it.
fn parts(own: &OsStr) -> Vec<(PathBuf, PathBuf)> {
    let mut parts: Vec<(PathBuf, PathBuf)> = PARTS.iter().map(|part| (part.into(), part.into())).collect();
    parts.push((format!("{}.exe", brand::NAME).into(), own.into()));
    parts
}

/// Moves each part of the package in. A program that is running can be moved, not overwritten, so what was there goes aside first.
fn exchange(folder: &Path, own: &OsStr) -> Result<(), String> {
    let (coming, gone) = (folder.join(COMING), folder.join(GONE));
    remove(&gone).and_then(|()| fs::create_dir(&gone)).map_err(|why| format!("{}: {why}", gone.display()))?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut done = || -> std::io::Result<()> {
        let mut go = |from: PathBuf, to: PathBuf| {
            fs::rename(&from, &to)?;
            moved.push((from, to));
            Ok::<(), std::io::Error>(())
        };
        for (there, here) in parts(own) {
            if !coming.join(&there).exists() {
                continue;
            }
            if folder.join(&here).exists() {
                go(folder.join(&here), gone.join(&here))?;
            }
            go(coming.join(&there), folder.join(&here))?;
        }
        let made = gone.join("engine").join(MADE);
        if made.exists() {
            go(made, folder.join("engine").join(MADE))?;
        }
        Ok(())
    };
    if let Err(why) = done() {
        back(&moved);
        return Err(why.to_string());
    }
    let _ = remove(&coming);
    *MOVED.lock().unwrap_or_else(|held| held.into_inner()) = moved;
    Ok(())
}

/// What the last [`install`] moved, from where to where.
static MOVED: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());

fn back(moved: &[(PathBuf, PathBuf)]) {
    for (from, to) in moved.iter().rev() {
        if let Some(folder) = from.parent() {
            let _ = fs::create_dir_all(folder);
        }
        if let Err(why) = fs::rename(to, from) {
            tracing::error!("{} could not go back to {}: {why}", to.display(), from.display());
        }
    }
}

/// Puts back what [`install`] took the place of, where the new launcher does not start.
pub fn undo() {
    back(&std::mem::take(&mut *MOVED.lock().unwrap_or_else(|held| held.into_inner())));
}

/// Before anything asks for the launcher's folder: an update the PC went off in the middle of may have left the engine aside.
pub fn mend() {
    if let Some(folder) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        put_back(folder);
    }
}

fn put_back(folder: &Path) {
    let (here, aside) = (folder.join("engine"), folder.join(GONE).join("engine"));
    if !here.exists() && aside.is_dir() {
        let _ = fs::rename(aside, here);
    }
}

/// Takes away what an update left: the version before it, once this one has opened. A launcher that is just closing still holds its own
/// file, so it is tried a few times.
pub fn tidy() {
    let Some(folder) = folder() else { return };
    let left = [folder.join(GONE), folder.join(COMING)];
    if left.iter().all(|what| !what.exists()) {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_secs(2));
            if left.iter().map(|what| remove(what)).all(|done| done.is_ok()) {
                return;
            }
        }
        tracing::warn!("what the last update replaced could not be removed");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    const PAGE: &str = "https://example.invalid/a/b";
    const ANSWER: &str = r#"[{"tag_name":"launcher-v9.9.9"},{"tag_name":"v0.2","draft":false,"prerelease":false},{"tag_name":"v0.10.0","prerelease":true},{"tag_name":"v0.1.0"},{"tag_name":"v0.3/../../x"},{"tag_name":"v0.+4"}]"#;

    #[test]
    fn only_a_newer_release_counts() {
        let found = newest(ANSWER, "0.1.0", PAGE).unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.page.as_str()), ("0.2", "https://example.invalid/a/b/releases/tag/v0.2"));
        assert_eq!(newest(ANSWER, "0.2.0", PAGE).unwrap(), None);
        assert_eq!(newest("[]", "0.1.0", PAGE).unwrap(), None);
        assert!(newest("<html>", "0.1.0", PAGE).is_err());
        assert!(newest(ANSWER, "unknown", PAGE).is_err());
        assert!(version(brand::VERSION).is_some());
    }

    #[test]
    fn each_kind_of_page_is_asked_its_own_way() {
        assert_eq!(list("https://github.com/a/b").unwrap(), "https://api.github.com/repos/a/b/releases?per_page=20");
        assert_eq!(list("https://example.invalid/a/b").unwrap(), "https://example.invalid/api/v1/repos/a/b/releases?limit=20");
        assert_eq!(list("https://example.invalid"), None);
        assert!(list(brand::HOME).is_some() && list(brand::BACKUP).is_some());
        assert_ne!(brand::HOME, brand::BACKUP);
    }

    #[test]
    fn another_page_stands_in_for_one_that_does_not_answer() {
        let pages = ["one", "two", "three"].map(str::to_owned);
        let mut asked = Vec::new();
        let mut ask = |good: &str| {
            asked.clear();
            let said = first(&pages, |page| {
                asked.push(page.to_owned());
                if page == good { Ok(page.len()) } else { Err(format!("not {page}")) }
            });
            (said, asked.len())
        };
        assert_eq!([ask("one"), ask("two"), ask("four")], [(Ok(3), 1), (Ok(3), 2), (Err("not one".into()), 3)]);
        assert!(first(&[], |_| Ok(())).is_err());
        // The one that told of a release is the first to download it from; one whose name only begins alike is not it.
        let pages = ["https://a.invalid/x/y", "https://a.invalid/x/yz"].map(str::to_owned).to_vec();
        let newer = |page: &str| Newer { version: "0.2".into(), page: page.into() };
        assert_eq!(sources(pages.clone(), &newer("https://a.invalid/x/yz/releases/tag/v0.2")), [pages[1].clone(), pages[0].clone()]);
        assert_eq!(sources(pages.clone(), &newer("https://a.invalid/x/y/releases/tag/v0.2")), pages);
    }

    fn key() -> (Ed25519KeyPair, String) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = STANDARD.encode(pair.public_key().as_ref());
        (pair, public)
    }

    fn signed(pair: &Ed25519KeyPair, text: &str) -> String {
        format!("{text}signature {}\n", STANDARD.encode(pair.sign(text.as_bytes()).as_ref()))
    }

    #[test]
    fn a_sheet_counts_only_with_this_projects_signature() {
        let (pair, public) = key();
        let text = format!("version 0.2\nsize 12\nsha256 {}\n", "aB".repeat(32));
        let good = signed(&pair, &text);
        assert_eq!(sheet(&good, "0.2", &public), Ok(Sheet { size: 12, sha256: "ab".repeat(32) }));
        // An older one, one with something changed, one without a signature and one of somebody else's.
        assert!(sheet(&good, "0.3", &public).is_err());
        assert!(sheet(&good.replace("size 12", "size 13"), "0.2", &public).is_err());
        assert!(sheet(&text, "0.2", &public).is_err());
        assert!(sheet(&good, "0.2", brand::RELEASE_KEY).is_err());
        // The project's own key is one.
        assert_eq!(STANDARD.decode(brand::RELEASE_KEY).unwrap().len(), 32);
    }

    fn write(file: PathBuf, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn folder_with_an_update() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        for (file, text) in [("Mine.exe", "old"), ("engine/run.exe", "old"), ("engine/gone.dll", "old"), ("engine/native/made", "made here"), ("saves/one", "mine")] {
            write(at.join(file), text);
        }
        let name = format!("{}.exe", brand::NAME);
        for (file, text) in [(name.as_str(), "new"), ("engine/run.exe", "new"), ("LICENSE", "new"), ("saves/one", "theirs")] {
            write(at.join(COMING).join(file), text);
        }
        folder
    }

    #[test]
    fn an_update_changes_the_launcher_and_the_engine_and_nothing_of_the_players() {
        let folder = folder_with_an_update();
        let at = folder.path();
        exchange(at, OsStr::new("Mine.exe")).unwrap();
        let read = |file: &str| fs::read_to_string(at.join(file)).unwrap();
        assert_eq!((read("Mine.exe"), read("engine/run.exe"), read("LICENSE")), ("new".into(), "new".into(), "new".into()));
        assert_eq!((read("engine/native/made"), read("saves/one")), ("made here".into(), "mine".into()));
        assert!(!at.join("engine/gone.dll").exists() && !at.join(COMING).exists());
        assert_eq!(read("update.old/Mine.exe"), "old");
        // And back, where the new one does not start.
        undo();
        assert_eq!((read("Mine.exe"), read("engine/run.exe"), read("engine/gone.dll")), ("old".into(), "old".into(), "old".into()));
        assert_eq!(read("engine/native/made"), "made here");
    }

    #[test]
    fn an_engine_left_aside_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        write(at.join("update.old/engine/run.exe"), "old");
        put_back(at);
        assert_eq!(fs::read_to_string(at.join("engine/run.exe")).unwrap(), "old");
        // One that is there stays.
        write(at.join("update.old/engine/run.exe"), "older");
        put_back(at);
        assert_eq!(fs::read_to_string(at.join("engine/run.exe")).unwrap(), "old");
    }

    #[cfg(windows)]
    #[test]
    fn an_update_that_cannot_go_in_leaves_everything_as_it_was() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = folder_with_an_update();
        let at = folder.path();
        // Held by another program that lets nobody move it: the last part, so all the others have moved by then.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(at.join("Mine.exe")).unwrap();
        assert!(exchange(at, OsStr::new("Mine.exe")).is_err());
        drop(held);
        let read = |file: &str| fs::read_to_string(at.join(file)).unwrap();
        assert_eq!((read("Mine.exe"), read("engine/run.exe"), read("engine/gone.dll")), ("old".into(), "old".into(), "old".into()));
        assert_eq!((read("engine/native/made"), read("saves/one")), ("made here".into(), "mine".into()));
        assert!(!at.join("LICENSE").exists());
    }
}
