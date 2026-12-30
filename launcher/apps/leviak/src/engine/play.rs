//! One run of the title on the engine: its start script, followed until the title ends.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use super::Engine;
use super::achievements::Service;
use crate::host::{self, Group};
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

/// The engine's word for the run's log, on the script's output.
const LOG: &str = "Log: ";

/// PowerShell 7, which the engine's scripts are written for.
pub fn powershell() -> Option<PathBuf> {
    let named = std::env::var_os("PATH").into_iter().flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>());
    let folder = |variable: &str, within: &str| std::env::var_os(variable).map(|base| Path::new(&base).join(within));
    let usual = [folder("ProgramFiles", r"PowerShell\7"), folder("LOCALAPPDATA", r"Microsoft\WindowsApps")];
    // The Microsoft Store's is a link only the system follows: it is there, and reading what it names is refused.
    named.chain(usual.into_iter().flatten()).map(|folder| folder.join("pwsh.exe")).find(|file| file.symlink_metadata().is_ok())
}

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
    if powershell().is_none() {
        problems.push(Failure::Requirement("The engine needs PowerShell 7.".to_owned()));
    }
    problems
}

/// What the title ends with once the card is lost (`DXGI_ERROR_DEVICE_REMOVED`).
const CARD_LOST: i32 = 0x887A_0005_u32 as i32;

/// What an exit code of the engine's own means.
fn meaning(code: i32) -> Option<&'static str> {
    Some(match code {
        30 => "The engine is missing files. Install it again.",
        31 => "game_scarlett_master.exe is not in the title's folder.",
        32 => "The saves, the cache or the logs cannot be written where they are kept.",
        CARD_LOST => "The graphics card or its driver stopped answering. Restart the PC, then start the title again.",
        _ => return None,
    })
}

struct Ended {
    code: i32,
    outcome: Outcome,
    log: Option<PathBuf>,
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
    if ended.outcome == Outcome::Failed
        && let Some(why) = meaning(ended.code)
    {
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
    super::sessions::keep(super::sessions::Session { started, profile, setup, ..session })
}

fn command(engine: &Engine, settings: &Settings, safe: bool) -> Result<Command, Failure> {
    let shell = powershell().ok_or_else(|| Failure::Requirement("The engine needs PowerShell 7.".to_owned()))?;
    let game = settings.game.as_deref().ok_or_else(|| Failure::Game("no title folder is chosen".to_owned()))?;
    let cache = settings.paths.cache.join("engine");
    let mods = leviak_core::paths::mods();
    for folder in [&cache, &settings.paths.logs.to_path_buf(), &settings.paths.saves.to_path_buf()] {
        std::fs::create_dir_all(folder).at(folder.display())?;
    }
    let console = leviak_core::config::name(&settings.title.console);
    let mut command = Command::new(shell);
    command
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"])
        .arg(engine.root().join("scripts").join("PLAY_AMD.ps1"))
        .arg("-GameDirectory")
        .arg(game)
        .arg("-DataDirectory")
        .arg(settings.paths.saves.as_os_str())
        .arg("-CacheDirectory")
        .arg(&cache)
        .arg("-LogDirectory")
        .arg(settings.paths.logs.as_os_str())
        .arg("-Console")
        .arg(console)
        .current_dir(engine.root())
        .stdin(Stdio::null())
        .env("LEVIAK_MODS_DIR", &mods)
        // Where the Photos page looks.
        .env("LEVIAK_PHOTOS_DIR", leviak_core::paths::photos())
        // The player's keys, kept where a new engine does not replace them.
        .env("LEVIAK_MNK_BINDINGS", leviak_core::paths::config_home().join("bindings.ini"));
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
    let (mut output, sink) = std::io::pipe().at("a pipe")?;
    command.stdout(sink.try_clone().at("a pipe")?).stderr(sink);
    if child::stopped() {
        return Ok(Ended { code: 130, outcome: Outcome::Interrupted, log: None });
    }
    let (mut child, group) = host::spawn_unseen(&mut command).at("starting the engine")?;
    // The command holds the pipe's other end: with it gone, the pipe ends as the title does.
    drop(command);
    reporter.event(Event::Phase { phase: Phase::Title, state: Stage::Started, code: None });
    let counting = crate::playtime::Counting::start(profile.map(str::to_owned));
    let (status, log) = std::thread::scope(|scope| {
        let said = scope.spawn(move || listen(&mut output, reporter));
        let status = follow(&mut child, &group);
        // The script is gone; whatever it left behind goes with it, and the pipe closes.
        group.kill();
        (status, said.join().unwrap_or_default())
    });
    drop(counting);
    drop(achievements);
    let status = status.at("waiting for the title")?;
    let code = status.code().unwrap_or(1);
    reporter.event(Event::Phase { phase: Phase::Title, state: Stage::Finished, code: Some(code) });
    let outcome = match code {
        0 => Outcome::Exited,
        _ if child::stopped() => Outcome::Interrupted,
        CARD_LOST => Outcome::DeviceLost,
        _ if log.as_deref().is_some_and(lost) => Outcome::DeviceLost,
        _ => Outcome::Failed,
    };
    Ok(Ended { code, outcome, log })
}

/// Passes the script's output on, and returns the log it names.
fn listen(output: &mut impl Read, reporter: &Reporter) -> Option<PathBuf> {
    let (mut log, mut line, mut chunk) = (None, Vec::new(), [0u8; 4096]);
    while let Ok(read @ 1..) = output.read(&mut chunk) {
        reporter.output(&chunk[..read]);
        line.extend_from_slice(&chunk[..read]);
        while let Some(end) = line.iter().position(|&byte| byte == b'\n') {
            let text = String::from_utf8_lossy(&line[..end]).trim().to_owned();
            line.drain(..=end);
            // The getting ready names one of its own before the game's.
            if let Some(path) = text.strip_prefix(LOG) {
                log = Some(PathBuf::from(path));
            }
        }
    }
    log
}

/// Waits for the script. A stop first closes the title's window, as its own close button does, so that it saves and
/// lets go of the card in order; only a second stop, after that did not work, ends it at once.
fn follow(child: &mut std::process::Child, group: &Group) -> std::io::Result<std::process::ExitStatus> {
    let mut asked: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if child::forced() {
            group.kill();
            return child.wait();
        }
        // Asked again now and then: early in a start there is no window to close yet.
        if child::stopped() && asked.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
            group.close_windows();
            asked = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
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
    fn the_log_the_script_names_is_the_runs() {
        let text = b"Log: E:\\LeVIak\\state\\runs\\1-preload.log\r\nLog: E:\\LeVIak\\state\\runs\\1-runtime.log\r\nexit 0\r\n";
        let reporter = Reporter::to(|_| {});
        assert_eq!(listen(&mut &text[..], &reporter), Some(PathBuf::from("E:\\LeVIak\\state\\runs\\1-runtime.log")));
        assert_eq!(listen(&mut &b"no log\n"[..], &reporter), None);
    }

    #[test]
    fn powershell_is_found_where_it_starts() {
        if let Some(shell) = powershell() {
            let said = Command::new(&shell).args(["-NoProfile", "-Command", "$PSVersionTable.PSVersion.Major"]).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "7", "{}", shell.display());
        }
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
