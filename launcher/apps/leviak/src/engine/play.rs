//! One run of the title on the engine: its program started with the player's folders, and the title followed until it ends. What it is
//! told is what the engine's own start script tells it (`scripts\\PLAY_AMD.ps1`), which asks for PowerShell 7 and is for a start by hand.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;

use super::Engine;
use super::achievements::Service;
use super::map_link;
use crate::host::{self, Group};
use crate::map::trail::{self, Recorder};
use crate::run::failure::{At, Failure};
use crate::run::report::{Event, Outcome, Phase, Reporter, Stage};
use crate::run::{Asked, child, clock};
use crate::settings::Settings;

/// What a safe start holds for that one start: the picture as the title makes it, with nothing on top.
const SAFE: [(&str, &str); 5] = [
    ("frame_generation", "off"),
    ("ray_tracing", "off"),
    ("upscaler", "off"),
    ("texture_detail", "1 level down"),
    ("image_preset", "off"),
];

/// The engine's program. It goes once the title has begun, which runs on by itself.
const PROGRAM: &str = "leviak-engine.exe";

/// How long there may be no title between one that starts itself anew and the next.
const BETWEEN: Duration = Duration::from_secs(4);

/// Why the title cannot start, before anything is started.
pub fn problems(engine: &Engine, settings: &Settings) -> Vec<Failure> {
    let mut problems = Vec::new();
    match settings.game.as_deref() {
        None => problems.push(Failure::Game("no title folder is chosen".to_owned())),
        Some(game) if !game.join("game_scarlett_master.exe").is_file() => {
            problems.push(Failure::Game(format!("game_scarlett_master.exe is not in {}", game.display())));
        }
        Some(_) => {}
    }
    let missing = engine.missing();
    if !missing.is_empty() {
        problems.push(Failure::Tool(format!("The engine is missing files: {}", missing.join(", "))));
    }
    problems
}

/// What the title ends with once the card is lost (`DXGI_ERROR_DEVICE_REMOVED`).
const CARD_LOST: i32 = 0x887A_0005_u32 as i32;

/// What Windows ends a program with that needs a library which is not there (`STATUS_DLL_NOT_FOUND`).
const LIBRARY_MISSING: i32 = 0xC000_0135_u32 as i32;

/// What an exit code of the engine's own means.
fn meaning(code: i32) -> Option<&'static str> {
    Some(match code {
        LIBRARY_MISSING => "Windows is missing the Visual C++ Redistributable x64. Install it from Microsoft, then start the title again.",
        CARD_LOST => "The graphics card or its driver stopped answering. Restart the PC, then start the title again.",
        _ => return None,
    })
}

/// Under this much left to commit, a title that ended by itself had no memory.
const NO_MEMORY: u64 = 1 << 30;
const NO_MEMORY_SAID: &str = "The title ran out of memory. Close other programs, or raise Windows' virtual memory (Requirements shows how), then start it again.";

struct Ended {
    code: i32,
    outcome: Outcome,
    log: Option<PathBuf>,
    /// The least there was left to commit while the title ran, in bytes.
    least: Option<u64>,
}

impl Ended {
    /// Why the title could not go on, where that is known.
    fn why(&self) -> Option<&'static str> {
        if self.outcome != Outcome::Failed {
            return None;
        }
        meaning(self.code).or_else(|| self.least.is_some_and(|least| least < NO_MEMORY).then_some(NO_MEMORY_SAID))
    }
}

/// The launcher's Play on this engine. `safe` starts once with gentler settings and no mods.
pub fn play(engine: &Engine, asked: &Asked, safe: bool, reporter: &Reporter) -> ExitCode {
    let resolved = match asked.resolve() {
        Ok(resolved) => resolved,
        Err(failure) => return crate::run::refused(reporter, &[failure]),
    };
    let settings = &resolved.settings;
    let problems = problems(engine, settings);
    if !problems.is_empty() {
        return crate::run::refused(reporter, &problems);
    }
    let _watch = child::watch();
    if let Err(why) = super::saves::Places::of(&settings.paths.saves).keep_before_play() {
        reporter.note(&format!("the saves were not copied before this start: {why}"));
    }
    let started = clock::now();
    let ended = match run(engine, settings, asked.profile.as_deref(), safe, reporter) {
        Ok(ended) => ended,
        Err(failure) => return crate::run::refused(reporter, &[failure]),
    };
    let record = settings.paths.logs.join("last.json");
    let text = json!({
        "started": clock::iso(started),
        "ended": clock::iso(clock::now()),
        "profile": asked.profile,
        "exit_code": ended.code,
        "outcome": ended.outcome,
        "log": ended.log.clone().unwrap_or_default(),
        "engine": engine.name(),
        "safe": safe,
    });
    if let Err(why) = std::fs::write(&record, format!("{text:#}\n")) {
        reporter.note(&format!("{}: {why}", record.display()));
    }
    if let Some(log) = &ended.log
        && let Err(why) = remember(engine, settings, asked.profile.clone(), started, log)
    {
        reporter.note(&format!("how this session ran is not kept: {why}"));
    }
    reporter.event(Event::Ended { code: ended.code, outcome: ended.outcome, record, xids: Vec::new(), cause: None });
    if let Some(why) = ended.why() {
        reporter.event(Event::refused(&Failure::Requirement(why.to_owned())));
    }
    ExitCode::from(u8::try_from(ended.code).unwrap_or(1))
}

/// The settings a session is remembered with: those that weigh the most on its frame rate.
const WEIGHTY: [&str; 6] = ["resolution", "upscaler", "upscaler_mode", "frame_generation", "rt_preset", "fps_mode"];

fn remember(engine: &Engine, settings: &Settings, profile: Option<String>, started: i64, log: &Path) -> std::io::Result<()> {
    let Some(session) = super::sessions::read(log)? else { return Ok(()) };
    let text = engine.settings(&settings.paths.saves);
    let value = |key: &str| super::ini::value(&text, key).unwrap_or("default").to_owned();
    let mut setup = vec![("console".to_owned(), leviak_core::config::name(&settings.title.console))];
    setup.extend(WEIGHTY.map(|key| (key.to_owned(), value(key))));
    let level = engine.schema().and_then(|schema| {
        let entries = schema.entries(&text, &leviak_core::config::Source::File);
        super::levels::now(schema, |key| entries.iter().find(|entry| entry.key == key)?.value.as_ref())
    });
    super::sessions::keep(super::sessions::Session {
        started,
        profile,
        setup,
        version: super::updates::own().0.to_owned(),
        level: level.map_or(super::levels::OWN, |level| super::levels::NAMES[level]).to_owned(),
        pc: super::machine::Machine::of(log).unwrap_or_default(),
        ..session
    })
}

/// What a first start goes by on this PC, with a screen of the size `screen`: the card with the most memory runs the title.
pub fn this_pc(screen: Option<(u32, u32)>) -> super::first::Pc {
    let card = leviak_core::gpu::gpus().iter().map(|gpu| gpu.memory).max();
    super::first::Pc { card, ram: super::pc::ram(), screen }
}

fn command(engine: &Engine, settings: &Settings, safe: bool) -> Result<Command, Failure> {
    let root = engine.root();
    let game = settings.game.as_deref().ok_or_else(|| Failure::Game("no title folder is chosen".to_owned()))?;
    let cache = settings.paths.cache.join("engine");
    let mods = leviak_core::paths::mods();
    let home = home(settings);
    let title = super::title_folder(&settings.paths.saves);
    for folder in [&cache, &home.join("logs"), &title] {
        std::fs::create_dir_all(folder).at(folder.display())?;
    }
    engine.begin(&settings.paths.saves, &this_pc(None), None)?;
    let photos = leviak_core::paths::photos();
    let mut command = Command::new(root.join(PROGRAM));
    command
        .current_dir(root)
        .stdin(Stdio::null())
        .env("LEVIAK_HOME", &home)
        .env("LEVIAK_DATA_DIR", settings.paths.saves.as_os_str())
        .env("LEVIAK_CACHE_DIR", &cache)
        .env("LEVIAK_GAME_DIR", game)
        .env("LEVIAK_CONSOLE", leviak_core::config::name(&settings.title.console))
        .env("LEVIAK_MODS_DIR", &mods)
        // The player's keys, kept where a new engine does not replace them.
        .env("LEVIAK_MNK_BINDINGS", leviak_core::paths::config_home().join("bindings.ini"));
    // One of these that is set already stays as it is.
    let (fsr, xess) = (root.join("fsr"), root.join("xess"));
    let usual: [(&str, &std::ffi::OsStr); 7] = [
        ("LEVIAK_ENGINE", "native".as_ref()),
        ("LEVIAK_FSR_PATH", fsr.as_ref()),
        ("LEVIAK_XESS_PATH", xess.as_ref()),
        // New versions come through the launcher.
        ("LEVIAK_UPDATE_CHECK", "0".as_ref()),
        // The launcher's page of keys writes bindings.ini, which this layout of the controls reads.
        ("LEVIAK_PC_CONTROLS", "leviak".as_ref()),
        // The game's own photos, and the key's, go where the Photos page looks.
        ("LEVIAK_SCREENSHOT_DIR", photos.as_ref()),
        // Without a mod that is turned on, no folder of mods is read, another program's neither.
        ("LEVIAK_NO_MODS", if super::mods::list(&mods).iter().any(|one| one.on) { "0" } else { "1" }.as_ref()),
    ];
    for (name, value) in usual {
        if std::env::var_os(name).is_none_or(|set| set.is_empty()) {
            command.env(name, value);
        }
    }
    // The game's menus take the launcher's colours.
    if let Ok(preferences) = crate::gui::preferences::Preferences::load() {
        command.env("LEVIAK_MENU_THEME", crate::gui::preferences::theme_name(preferences.theme()));
    }
    if safe {
        command.env("LEVIAK_NO_MODS", "1");
        for (key, value) in SAFE {
            if let Some(name) = engine.schema().and_then(|schema| schema.force(key)) {
                command.env(name, value);
            }
        }
    }
    Ok(command)
}

fn run(engine: &Engine, settings: &Settings, profile: Option<&str>, safe: bool, reporter: &Reporter) -> Result<Ended, Failure> {
    let mut command = command(engine, settings, safe)?;
    // The title plays on without it, and nothing it unlocks is kept.
    let portuguese = crate::gui::preferences::Preferences::load()
        .is_ok_and(|preferences| leviak_gui::lang::choose(preferences.language()) == "pt-BR");
    let achievements = Service::start(profile, settings.title.achievement_popups, portuguese).map_err(|why| reporter.note(&format!("achievements are not kept: {why}"))).ok();
    if let Some(service) = &achievements {
        command.env("LEVIAK_ACHIEVEMENTS_PORT", service.port().to_string());
    }
    // The title plays on without it too, and the map then shows only the world.
    let link = map_link::Link::open().map_err(|why| reporter.note(&format!("the map does not show where you are: {why}"))).ok();
    if let Some(link) = &link {
        link.clear();
        command.env("LEVIAK_MAP_LINK", map_link::name());
    }
    // The map in the game's menu shows the same places and marks; without this it begins with a few kinds of its own.
    let marks = crate::map::marks::file();
    let told = crate::map::marks::for_the_game(&marks);
    match crate::map::marks::Kept::load(&marks).tell(&told) {
        Ok(()) => _ = command.env("LEVIAK_MAP_KEPT", told),
        Err(why) => reporter.note(&format!("the map in the game does not show your marks: {why}")),
    }
    let (mut output, sink) = std::io::pipe().at("a pipe")?;
    let began = SystemTime::now();
    command.stdout(sink.try_clone().at("a pipe")?).stderr(sink);
    if child::stopped() {
        return Ok(Ended { code: 130, outcome: Outcome::Interrupted, log: None, least: None });
    }
    let (mut child, group) = host::spawn_unseen(&mut command).at("starting the engine")?;
    // The command holds the pipe's other end: with it gone, the pipe ends as the title does.
    drop(command);
    reporter.event(Event::Phase { phase: Phase::Title, state: Stage::Started, code: None });
    let counting = crate::playtime::Counting::start(profile.map(str::to_owned));
    let (gone, ended) = std::sync::mpsc::channel::<()>();
    let (code, least) = std::thread::scope(|scope| {
        scope.spawn(move || pass_on(&mut output, reporter));
        let least = scope.spawn(move || {
            let mut way = link.map(|link| Way { link, recorder: Recorder::new(&trail::folder(), clock::now()), since: Instant::now() });
            watch_over(&ended, || {
                if let Some(Err(why)) = way.as_mut().map(Way::look) {
                    reporter.note(&format!("the way you go is not kept: {why}"));
                    way = None;
                }
            })
        });
        let code = follow(&mut child, &group);
        drop(gone);
        // The title is gone; whatever it left behind goes with it, and the pipe closes.
        group.kill();
        (code, least.join().ok().flatten())
    });
    drop(counting);
    drop(achievements);
    let code = code.at("waiting for the title")?;
    let log = newest_log(&home(settings).join("logs"), began);
    reporter.event(Event::Phase { phase: Phase::Title, state: Stage::Finished, code: Some(code) });
    let outcome = match code {
        0 => Outcome::Exited,
        _ if child::stopped() => Outcome::Interrupted,
        CARD_LOST => Outcome::DeviceLost,
        _ if log.as_deref().is_some_and(lost) => Outcome::DeviceLost,
        _ => Outcome::Failed,
    };
    Ok(Ended { code, outcome, log, least })
}

/// The least memory there was left to commit, looked at each second until `ended` closes; `each` is called as often.
fn watch_over(ended: &std::sync::mpsc::Receiver<()>, mut each: impl FnMut()) -> Option<u64> {
    let mut least = super::pc::left();
    while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = ended.recv_timeout(Duration::from_secs(1)) {
        least = least.into_iter().chain(super::pc::left()).min();
        each();
    }
    least
}

/// Writes down the way the player goes, as the engine tells it.
struct Way {
    link: map_link::Link,
    recorder: Recorder,
    since: Instant,
}

impl Way {
    fn look(&mut self) -> std::io::Result<()> {
        match self.link.told() {
            Some(told) => self.recorder.add(u32::try_from(self.since.elapsed().as_secs()).unwrap_or(u32::MAX), told.at),
            None => Ok(()),
        }
    }
}

/// The folder the engine keeps its logs under.
fn home(settings: &Settings) -> PathBuf {
    settings.paths.logs.join("engine")
}

/// Passes on what the engine says.
fn pass_on(output: &mut impl Read, reporter: &Reporter) {
    let mut chunk = [0u8; 4096];
    while let Ok(read @ 1..) = output.read(&mut chunk) {
        reporter.output(&chunk[..read]);
    }
}

/// The newest log in `logs` written since `began`: the title's own, or the start's where it did not come to one.
fn newest_log(logs: &Path, began: SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(logs)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let written = entry.metadata().ok()?.modified().ok()?;
            let ours = name.starts_with("leviak-play-") && name.ends_with(".log") && written >= began;
            ours.then(|| ((name.ends_with("-native.log"), written), entry.path()))
        })
        .max_by_key(|(order, _)| *order)
        .map(|(_, path)| path)
}

/// Waits for the engine's program, then for the title it leaves running, and for the next where that one starts itself anew, and returns
/// what the last ended with. A stop first closes the title's window, as its own close button does, so that it saves and lets go of the card
/// in order; only a second stop, after that did not work, ends it at once.
fn follow(child: &mut std::process::Child, group: &Group) -> std::io::Result<i32> {
    let mut asked: Option<Instant> = None;
    // Whether all of it was ended at once.
    let mut pause = || {
        if child::forced() {
            group.kill();
            return true;
        }
        // Asked again now and then: early in a start there is no window to close yet.
        if child::stopped() && asked.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
            group.close_windows();
            asked = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(100));
        false
    };
    let mut code = loop {
        if let Some(status) = child.try_wait()? {
            break status.code().unwrap_or(1);
        }
        if pause() {
            return Ok(child.wait()?.code().unwrap_or(1));
        }
    };
    while code == 0 {
        let gone = Instant::now();
        let title = loop {
            match group.shown() {
                Some(title) => break Some(title),
                None if gone.elapsed() >= BETWEEN => break None,
                None if pause() => return Ok(1),
                None => {}
            }
        };
        let Some(title) = title else { break };
        code = loop {
            if let Some(code) = title.ended() {
                break code;
            }
            if pause() {
                return Ok(1);
            }
        };
    }
    Ok(code)
}

/// Whether the end of the run's log says the card was lost.
fn lost(log: &Path) -> bool {
    use std::io::{Seek, SeekFrom};
    const TAIL: u64 = 512 << 10;
    let read = || -> std::io::Result<String> {
        let mut file = std::fs::File::open(log)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().is_ok_and(|text| ["host GPU device removed", "DXGI_ERROR_DEVICE_HUNG"].iter().any(|word| text.contains(word)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runs_log_is_the_titles_own_and_of_this_start() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, age: u64| {
            let file = std::fs::File::create(folder.path().join(name)).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        let began = SystemTime::now() - Duration::from_secs(100);
        assert_eq!(newest_log(folder.path(), began), None);
        write("leviak-play-1-native.log", 200);
        write("another.log", 5);
        assert_eq!(newest_log(folder.path(), began), None, "an earlier run's, and one that is not a run's");
        write("leviak-play-2.log", 10);
        assert_eq!(newest_log(folder.path(), began), Some(folder.path().join("leviak-play-2.log")), "the start's");
        write("leviak-play-2-native.log", 50);
        write("leviak-play-3-native.log", 40);
        assert_eq!(newest_log(folder.path(), began), Some(folder.path().join("leviak-play-3-native.log")), "the title's, the newest");
        assert_eq!(newest_log(&folder.path().join("none"), began), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_program_without_a_window_is_followed_to_its_own_end() {
        let (mut child, group) = host::spawn_unseen(Command::new("cmd").args(["/c", "exit 7"])).unwrap();
        assert!(group.shown().is_none());
        assert_eq!(follow(&mut child, &group).unwrap(), 7);
    }

    #[test]
    fn a_title_without_memory_says_so() {
        let ended = |outcome, code, least| Ended { code, outcome, log: None, least };
        assert_eq!(ended(Outcome::Failed, 3, Some(NO_MEMORY / 2)).why(), Some(NO_MEMORY_SAID));
        assert_eq!(ended(Outcome::Failed, 3, Some(8 * NO_MEMORY)).why(), None);
        assert_eq!(ended(Outcome::Exited, 0, Some(0)).why(), None, "it was closed by the player");
        assert!(ended(Outcome::Failed, LIBRARY_MISSING, Some(0)).why().is_some_and(|why| why.contains("Visual C++")));
    }

    #[test]
    fn a_lost_card_is_read_from_the_logs_end() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("run.log");
        std::fs::write(&log, "x\n".repeat(600_000) + "ERROR host GPU device removed\n").unwrap();
        assert!(lost(&log));
        std::fs::write(&log, "a clean end\n").unwrap();
        assert!(!lost(&log));
        assert!(!lost(&folder.path().join("none.log")));
    }
}
