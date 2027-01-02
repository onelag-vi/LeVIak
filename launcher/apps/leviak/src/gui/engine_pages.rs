//! What the launcher shows of an engine of its own: its settings among the others, a few of them in Quick settings, the
//! player's saves and their copies, how each session ran, what is kept on disk, and mods.

use std::path::PathBuf;
use std::rc::Rc;

use leviak_core::config::Shape;
use leviak_gui::lang::{tr, tr_fill};
use leviak_gui::slint::ComponentHandle;

use super::view::{self, s, strings, t};
use super::{Activity, App, Confirmation, Page, post, spoken};
use crate::engine::pc::Warning;
use crate::engine::saves::{Measure, Places};
use crate::engine::schema::PREFIX;
use crate::engine::sessions::{self, Session, Verdict};
use crate::engine::{self, levels};
use crate::engine::levels::RESOLUTION;
use crate::run::failure::Failure;

/// The engine's settings Quick settings offers, each with the values it has room for.
const QUICK: [(&str, &[&str]); 2] = [("engine.frame_generation", &["off", "2x"]), ("engine.rt_preset", &["off", "lite", "full"])];
/// Quick settings' first choice, which is several settings at once.
const LEVEL: &str = "level";

/// What waits for the player's word.
pub(super) enum Ask {
    Restore(String),
    DeleteCopy(String),
    Clear(Kept),
}

/// What the engine keeps on disk that can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kept {
    Shaders,
    Logs,
}

impl Kept {
    const ALL: [Self; 2] = [Self::Shaders, Self::Logs];

    fn key(self) -> &'static str {
        match self {
            Self::Shaders => "shaders",
            Self::Logs => "logs",
        }
    }
}

/// `Yesterday`, `Dec 14`: a day as the launcher writes it. Portuguese writes an older day in numbers.
pub(super) fn day(at: i64) -> String {
    let portuguese = leviak_gui::lang::current() == "pt-BR";
    let date = |at: i64| {
        let local = crate::host::local(at);
        if portuguese { format!("{:02}/{:02}", local.day, local.month) } else { crate::run::clock::date(at) }
    };
    tr(&crate::playtime::day(at, crate::run::clock::now(), date))
}

/// `3840x2160` as it is spoken of: `4K`, `1440p`, or the size itself where it has no name.
fn size_name(resolution: &str) -> String {
    match resolution {
        "3840x2160" => "4K".to_owned(),
        "2560x1440" => "1440p".to_owned(),
        "1920x1080" => "1080p".to_owned(),
        "1280x720" => "720p".to_owned(),
        size => size.to_owned(),
    }
}

/// `Yesterday · 21:40`: [`day`] with the hour.
pub(super) fn moment(at: i64) -> String {
    let local = crate::host::local(at);
    format!("{} · {:02}:{:02}", day(at), local.hour, local.minute)
}

fn size(bytes: u64) -> String {
    let (value, unit) = if bytes >= 1 << 30 { (bytes as f64 / f64::from(1 << 30), "GB") } else { (bytes as f64 / f64::from(1 << 20), "MB") };
    spoken(&format!("{value:.1} {unit}"))
}

/// `text` with its first letter large.
pub(super) fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn whole(fps: f64) -> String {
    format!("{fps:.0}")
}

/// What `warning` says on Requirements: a title and what to do.
pub(super) fn told(warning: &Warning) -> (String, String) {
    let heavy = |program: &Option<(String, u64)>| {
        program.as_ref().map_or_else(
            || tr("Close other programs before playing."),
            |(name, bytes)| leviak_gui::lang::tr_fill("{0} is using {1}: close it before playing.", &[name, &size(*bytes)]),
        )
    };
    match warning {
        Warning::Commit(free, program) => (
            leviak_gui::lang::tr_fill("Memory: {0} left", &[&size(*free)]),
            format!(
                "{} {}",
                tr("The title takes 14 GB at 1080p and up to 24 GB in 4K, RAM and virtual memory together. It can still start; if it closes by itself, raise Windows' virtual memory to 32 GB."),
                heavy(program)
            ),
        ),
        Warning::Ram(free, program) => (
            leviak_gui::lang::tr_fill("Memory: {0} free", &[&size(*free)]),
            format!("{} {}", tr("The title may stutter."), heavy(program)),
        ),
        Warning::Disk(free) => (
            leviak_gui::lang::tr_fill("Disk: {0} free", &[&size(*free)]),
            tr("The first start needs about 12 GB to prepare. Free some space on this drive."),
        ),
        Warning::File(name) => (
            leviak_gui::lang::tr_fill("Title file: {0}", &[name]),
            tr("It is missing or from another version of the title, which may stop or draw wrong."),
        ),
    }
}

/// Sessions as their page lists them, each told against the one before it with the same settings.
fn rows(sessions: &[Session], label: impl Fn(&str, &str) -> Option<String>) -> Vec<leviak_gui::PlaySession> {
    let row = |(at, session): (usize, &Session)| {
        let verdict = sessions[at + 1..].iter().find_map(|last| sessions::against(session, last));
        let (note, change) = match verdict {
            Some(Verdict::Better) => (tr("Faster than before"), 1),
            Some(Verdict::Worse) => (tr("Slower than before"), -1),
            Some(Verdict::Same) | None => (String::new(), 0),
        };
        let level = (!session.level.is_empty()).then(|| tr(&session.level));
        let setup: Vec<String> = level.into_iter().chain(session.setup.iter().filter_map(|(key, value)| label(key, value))).collect();
        leviak_gui::PlaySession {
            when: s(moment(session.started)),
            length: s(spoken(&crate::playtime::total((session.minutes * 60.0) as u64))),
            fps: s(whole(session.fps)),
            low: s(session.low.map_or_else(|| "–".to_owned(), whole)),
            stutters: s(session.long.to_string()),
            setup: s(capital(&setup.join(" · "))),
            note: s(note),
            change,
        }
    };
    sessions.iter().enumerate().map(row).collect()
}

/// The run a log or a record named `name` is of, by when it began.
fn run_of(name: &str) -> Option<String> {
    if let Some((run, _)) = name.split_once("-runtime.log") {
        return Some(run.to_owned());
    }
    // `leviak-play-20261229-152548-15396-native.log`; the preparing before a run has a number of its own.
    let (kind, rest) = name.strip_suffix(".log")?.strip_prefix("leviak-")?.split_once('-')?;
    matches!(kind, "play" | "preload").then(|| rest.splitn(4, '-').take(3).collect::<Vec<_>>().join("-"))
}

/// Every log and record of a run in `folder`, and in the engine's own under it, but the newest run's.
fn old_logs(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut old = older(folder);
    old.extend(older(&folder.join("engine").join("logs")));
    old
}

/// Every log and record of a run in `folder` itself, but the newest run's.
fn older(folder: &std::path::Path) -> Vec<PathBuf> {
    let run = |path: &PathBuf| run_of(&path.file_name()?.to_string_lossy());
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && run(path).is_some())
        .collect();
    let newest = files.iter().filter_map(run).max();
    files.retain(|path| run(path) != newest);
    files
}

/// The level the settings of `snapshot` stand at.
fn level_now(snapshot: &view::Snapshot, schema: &engine::schema::Schema) -> Option<usize> {
    levels::now(schema, |key| snapshot.entry(key)?.value.as_ref())
}

impl App {
    pub(super) fn engine(&self) -> leviak_gui::Engine<'_> {
        self.ui.global::<leviak_gui::Engine>()
    }

    /// The folders of the open profile: its saves, its cache and its logs.
    fn engine_folders(&self) -> Option<(PathBuf, PathBuf, PathBuf)> {
        let state = self.state.borrow();
        let paths = &state.snapshot.as_ref()?.loaded.as_ref().ok()?.resolved.settings.paths;
        Some((paths.saves.to_path_buf(), paths.cache.join("engine"), paths.logs.to_path_buf()))
    }

    /// Writes the engine's part of `changes` to its settings.ini, and returns the rest.
    pub(super) fn save_engine<'a>(&self, changes: &[(&'a str, Option<&'a toml::Value>)]) -> Result<Vec<(&'a str, Option<&'a toml::Value>)>, Failure> {
        let (mut theirs, ours): (Vec<_>, Vec<_>) = changes.iter().copied().partition(|(key, _)| key.starts_with(PREFIX));
        if !theirs.is_empty()
            && let Some(engine) = engine::current()
            && let Some((saves, ..)) = self.engine_folders()
        {
            let mode = self.mode_for_size(&theirs).map(toml::Value::from);
            theirs.extend(mode.as_ref().map(|mode| (levels::MODE, Some(mode))));
            engine.write(&saves, &theirs)?;
        }
        Ok(ours)
    }

    /// The upscaler's mode that goes with a new output size, while the settings stand at a level that goes by the size.
    fn mode_for_size(&self, changes: &[(&str, Option<&toml::Value>)]) -> Option<&'static str> {
        let (_, size) = changes.iter().find(|(key, _)| *key == RESOLUTION)?;
        if changes.iter().any(|(key, _)| *key == levels::MODE) {
            return None;
        }
        let schema = engine::current().and_then(engine::Engine::schema)?;
        let state = self.state.borrow();
        let level = level_now(state.snapshot.as_ref()?, schema)?;
        levels::mode(level, size.and_then(|size| size.as_str()))
    }

    pub(super) fn fill_quick_engine(&self) {
        let Some(schema) = engine::current().and_then(engine::Engine::schema) else { return };
        let state = self.state.borrow();
        let Some(snapshot) = &state.snapshot else { return };
        let value = |key: &str| snapshot.entry(key)?.value.as_ref()?.as_str().map(str::to_owned);
        // At default, the one the engine takes by itself.
        let taken = |key: &str| value(key).filter(|value| value != "default").or_else(|| schema.row(key)?.default().map(str::to_owned));
        let mut items = vec![leviak_gui::QuickItem {
            key: s(LEVEL),
            title: s(tr("Quality")),
            options: strings(levels::NAMES.map(tr)),
            current: level_now(snapshot, schema).map_or(-1, |level| level as i32),
        }];
        items.extend(QUICK.iter().filter_map(|&(key, values)| {
            let entry = snapshot.entry(key)?;
            let Shape::Choice { options, .. } = &entry.shape else { return None };
            let label = |value: &str| options.iter().find(|option| option.value.as_str() == Some(value)).map(|option| option.label.to_string());
            let now = taken(key);
            Some(leviak_gui::QuickItem {
                key: s(key),
                title: s(&entry.title),
                options: strings(values.iter().map(|value| label(value).unwrap_or_else(|| (*value).to_owned()))),
                current: values.iter().position(|value| Some(*value) == now.as_deref()).map_or(-1, |at| at as i32),
            })
        }));
        let mut setup: Vec<String> = Vec::new();
        if items.first().is_some_and(|level| level.current < 0) {
            setup.push(tr("your own settings"));
        }
        setup.extend(value(RESOLUTION).filter(|size| size != "default").map(|size| size_name(&size)));
        setup.extend(taken("engine.rt_preset").and_then(|preset| {
            Some(tr(match preset.as_str() {
                "off" => "no ray tracing",
                "lite" => "light ray tracing",
                "full" => "full ray tracing",
                _ => return None,
            }))
        }));
        setup.extend(taken("engine.frame_generation").and_then(|frames| match frames.as_str() {
            "off" => Some(tr("no frame generation")),
            times if times.ends_with('x') => Some(leviak_gui::lang::tr_fill("frame generation at {0}", &[times])),
            _ => None,
        }));
        self.engine().set_quick(view::model(items));
        self.engine().set_setup(s(capital(&setup.join(", "))));
    }

    fn quick_picked(&self, key: &str, index: usize) {
        if key != LEVEL {
            let value = QUICK.iter().find(|(own, _)| *own == key).and_then(|(_, values)| values.get(index));
            if let Some(value) = value {
                self.write(key, Some(&toml::Value::from(*value)));
            }
            return;
        }
        let (file, resolution) = {
            let state = self.state.borrow();
            let Some(snapshot) = state.editable() else { return };
            let resolution = snapshot.entry(RESOLUTION).and_then(|entry| entry.value.as_ref()?.as_str().map(str::to_owned));
            (snapshot.file(), resolution)
        };
        let picked: Vec<(&str, toml::Value)> = levels::changes(index, resolution.as_deref()).map(|(key, value)| (key, toml::Value::from(value))).collect();
        let changes: Vec<(&str, Option<&toml::Value>)> = picked.iter().map(|(key, value)| (*key, Some(value))).collect();
        if !changes.is_empty() {
            self.wrote(self.save(&file, &changes));
        }
    }

    pub(super) fn fill_engine_mods(&self) {
        let folder = leviak_core::paths::mods();
        let _ = std::fs::create_dir_all(&folder);
        let mods = engine::mods::list(&folder).into_iter().map(|one| leviak_gui::EngineMod { name: s(one.name), on: one.on });
        let shown = self.engine();
        shown.set_mods(view::model(mods.collect()));
        shown.set_mods_folder(s(folder.to_string_lossy()));
    }

    pub(super) fn fill_engine_saves(&self) {
        let Some((saves, ..)) = self.engine_folders() else { return };
        let places = Places::of(&saves);
        let slots = places.slots().into_iter().map(|slot| leviak_gui::SaveSlot {
            name: s(leviak_gui::lang::tr_fill("Saved game {0}", &[&slot.number.to_string()])),
            detail: s(moment(slot.measure.newest)),
        });
        let copies = places.copies().into_iter().map(|copy| {
            let games = if copy.slots == 1 { tr("1 saved game") } else { leviak_gui::lang::tr_fill("{0} saved games", &[&copy.slots.to_string()]) };
            leviak_gui::SaveCopy {
                id: s(copy.id),
                name: t(if copy.name.is_empty() { "Copy".to_owned() } else { copy.name }),
                detail: s(format!("{} · {games}", moment(copy.created))),
                automatic: copy.automatic,
            }
        });
        let shown = self.engine();
        shown.set_slots(view::model(slots.collect()));
        shown.set_copies(view::model(copies.collect()));
        shown.set_copies_folder(s(if places.library().is_dir() { places.library().to_string_lossy() } else { "".into() }));
    }

    pub(super) fn fill_engine_sessions(&self) {
        let state = self.state.borrow();
        let label = |key: &str, value: &str| -> Option<String> {
            if key == "console" {
                return (value == "series-s").then(|| tr("Series S"));
            }
            if key == "fps_mode" && value == "off" {
                return None;
            }
            let entry = state.snapshot.as_ref()?.entry(&format!("{PREFIX}{key}"))?;
            let Shape::Choice { options, .. } = &entry.shape else { return None };
            // A setting left alone says nothing about the session.
            let option = options.iter().find(|option| option.value.as_str() == Some(value)).filter(|_| value != "default")?;
            Some(match key {
                "resolution" | "upscaler" => option.label.to_string(),
                _ => format!("{}: {}", entry.title, option.label.to_lowercase()),
            })
        };
        self.engine().set_sessions(view::model(rows(&sessions::history(), label)));
    }

    /// The newest session's figures, for Home's word on the last run.
    pub(super) fn last_session(&self) -> Option<String> {
        engine::current()?;
        let session = sessions::history().into_iter().next()?;
        let started = self.state.borrow().snapshot.as_ref()?.loaded.as_ref().ok()?.last.as_ref()?.started.clone();
        // The last run may never have got to the world.
        (started == crate::run::clock::iso(session.started)).then(|| match session.low {
            Some(low) => leviak_gui::lang::tr_fill("{0} FPS, {1} in slow moments", &[&whole(session.fps), &whole(low)]),
            None => format!("{} FPS", whole(session.fps)),
        })
    }

    pub(super) fn fill_engine_storage(&self) {
        let Some((saves, cache, logs)) = self.engine_folders() else { return };
        let row = |key: &str, name: &str, help: &str, size: String, removable: bool| leviak_gui::Stored {
            key: s(key),
            name: s(name),
            help: s(help),
            size: s(size),
            removable,
        };
        let shown = move |shaders: Option<u64>, old: Option<u64>, copies: Option<u64>| {
            let text = |bytes: Option<u64>| bytes.map(size).unwrap_or_default();
            vec![
                row("shaders", "Prepared shaders", "Without them the next start prepares every one again, which takes about 30 minutes.", text(shaders), shaders != Some(0)),
                row("logs", "Old run logs", "The newest run’s logs stay.", text(old), old != Some(0)),
                row("copies", "Copies of the saves", "Deleted one by one on the Saves page.", text(copies), false),
            ]
        };
        self.engine().set_measuring(true);
        self.engine().set_stored(view::model(shown(None, None, None)));
        std::thread::spawn(move || {
            let measure = |folder: &std::path::Path| engine::saves::measure(folder);
            let Measure { bytes: shaders, .. } = measure(&cache);
            let old = old_logs(&logs).iter().filter_map(|path| path.metadata().ok()).map(|data| data.len()).sum();
            let copies = measure(Places::of(&saves).library()).bytes;
            post(move |app| {
                app.engine().set_measuring(false);
                app.engine().set_stored(view::model(shown(Some(shaders), Some(old), Some(copies))));
            });
        });
    }

    fn ask_engine(&self, ask: Ask, action: &str, question: String) {
        self.state.borrow_mut().confirming = Some(Confirmation::Engine(ask));
        self.app().set_confirm_action(t(action));
        self.app().set_confirm(s(question));
    }

    pub(super) fn engine_confirmed(&self, ask: Ask) {
        if self.state.borrow().activity != Activity::Idle {
            return;
        }
        let Some((saves, cache, logs)) = self.engine_folders() else { return };
        let places = Places::of(&saves);
        let done = match &ask {
            Ask::Restore(id) => places.restore(id).map(|()| "Copy restored. The saves it replaced were copied first."),
            Ask::DeleteCopy(id) => places.delete(id).map(|()| "Copy deleted."),
            Ask::Clear(kept) => {
                self.clear(*kept, cache, logs);
                return;
            }
        };
        match done {
            Ok(said) => self.success(said.to_owned()),
            Err(why) => self.app().set_message(s(why.to_string())),
        }
        self.fill_engine_saves();
    }

    fn clear(&self, kept: Kept, cache: PathBuf, logs: PathBuf) {
        self.engine().set_measuring(true);
        std::thread::spawn(move || {
            let removed = match kept {
                Kept::Shaders => std::fs::remove_dir_all(&cache),
                Kept::Logs => old_logs(&logs).iter().try_for_each(std::fs::remove_file),
            };
            post(move |app| {
                match removed {
                    Ok(()) => app.success("Removed.".to_owned()),
                    Err(why) => app.app().set_message(s(why.to_string())),
                }
                app.fill_engine_storage();
                app.fill_logs();
            });
        });
    }

    /// Looks for a newer release: as the launcher opens, where the player lets it, or because they asked (`manual`).
    pub(super) fn check_engine(&self, manual: bool) {
        let shown = self.engine();
        if !shown.get_updates() || shown.get_looking() || shown.get_updating() || !(manual || self.state.borrow().preferences.notify_updates()) {
            return;
        }
        shown.set_looking(true);
        shown.set_update_state(if manual { t("Looking for a newer version…") } else { s("") });
        std::thread::spawn(move || {
            let found = engine::updates::check();
            post(move |app| {
                let shown = app.engine();
                shown.set_looking(false);
                shown.set_update_state(s(""));
                shown.set_newest(matches!(found, Ok(None)));
                match found {
                    Ok(Some(newer)) => {
                        shown.set_newer(s(newer.version));
                        shown.set_newer_page(s(newer.page));
                        if manual {
                            shown.set_newer_dismissed(s(""));
                        }
                    }
                    Ok(None) if manual => shown.set_update_state(t("This is the newest version.")),
                    Ok(None) => {}
                    // Being offline is no trouble of the player's, unless they asked.
                    Err(why) => {
                        tracing::info!("the releases could not be read: {why}");
                        if manual {
                            shown.set_update_state(s(tr_fill("The page of the releases could not be read: {0}", &[&tr(&why)])));
                        }
                    }
                }
            });
        });
    }

    /// Brings in the newer release that was found and starts it.
    fn update_engine(&self) {
        let shown = self.engine();
        let newer = engine::updates::Newer { version: shown.get_newer().into(), page: shown.get_newer_page().into() };
        if newer.version.is_empty() || !self.app().get_free() || self.state.borrow().activity != Activity::Idle || !self.flush_quick(false) {
            return;
        }
        shown.set_updating(true);
        shown.set_update_state(t("Checking the release’s signature…"));
        std::thread::spawn(move || {
            let told = std::cell::Cell::new(u64::MAX);
            let done = engine::updates::download(&newer, |here, all| {
                let part = here * 100 / all.max(1);
                if part != told.replace(part) {
                    post(move |app| {
                        app.engine().set_update_state(s(tr_fill("Downloading: {0}% of {1} MB", &[&part.to_string(), &all.div_ceil(1_000_000).to_string()])));
                    });
                }
            });
            let done = done.and_then(|()| {
                post(|app| app.engine().set_update_state(t("Putting it in place…")));
                engine::updates::install()
            });
            post(move |app| {
                let why = match done.and_then(|next| app.open_updated(&next)) {
                    Ok(()) => return,
                    Err(why) => why,
                };
                tracing::warn!("the update to {} was not made: {why}", newer.version);
                app.engine().set_updating(false);
                app.engine().set_update_state(s(tr_fill("The update was not made, and nothing changed: {0}", &[&tr(&why)])));
            });
        });
    }

    /// Starts the launcher an update brought and closes this one.
    fn open_updated(&self, next: &std::path::Path) -> Result<(), String> {
        let mut command = std::process::Command::new(next);
        command.arg("gui");
        // As in `updates::fetch`: what this launcher was given may mean nothing.
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if let Some(folder) = next.parent() {
            command.current_dir(folder);
        }
        {
            let state = self.state.borrow();
            if let Some(profile) = &state.profile {
                command.arg(format!("--profile={profile}"));
            }
            if let Some(config) = &state.config {
                command.arg("--config").arg(config);
            }
        }
        if let Err(why) = command.spawn() {
            engine::updates::undo();
            return Err(why.to_string());
        }
        let _ = leviak_gui::slint::quit_event_loop();
        Ok(())
    }

    /// Fills the page just opened, if it is one of these.
    pub(super) fn open_engine_page(&self, page: Page) -> bool {
        match page {
            Page::Mods if engine::current().is_some() => self.fill_engine_mods(),
            Page::Saves => self.fill_engine_saves(),
            Page::Storage => self.fill_engine_storage(),
            Page::Performance => self.fill_engine_sessions(),
            Page::Map => {
                self.fill_photos(false);
                self.fill_map(false);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn wire_engine(self: &Rc<Self>) {
        let shown = self.engine();
        let me = self.clone();
        shown.on_quick_pick(move |key, index| {
            if me.app().get_free() {
                me.quick_picked(&key, usize::try_from(index).unwrap_or(usize::MAX));
            }
        });
        shown.on_open(|path| super::open(&path));
        let (version, page) = engine::updates::own();
        shown.set_version(s(version));
        shown.set_version_page(s(page));
        shown.set_community(s(leviak_gui::brand::COMMUNITY));
        let me = self.clone();
        shown.on_share(move |index| me.share_result(usize::try_from(index).unwrap_or(usize::MAX)));
        let me = self.clone();
        shown.on_save_shared(move |left, top, width, height| me.save_result((left, top, width, height)));
        shown.set_updates(engine::current().is_some() && engine::updates::enabled());
        let me = self.clone();
        shown.on_look(move || me.check_engine(true));
        let me = self.clone();
        shown.on_update(move || me.update_engine());
        let me = self.clone();
        shown.on_mod_set(move |name, on| {
            if me.state.borrow().activity == Activity::Idle
                && let Err(why) = engine::mods::set(&leviak_core::paths::mods(), &name, on)
            {
                me.app().set_message(s(format!("{name}: {why}")));
            }
            me.fill_engine_mods();
        });
        let me = self.clone();
        shown.on_mod_add(move || {
            let Some(file) = leviak_gui::pick_file(&tr("Choose a mod (.dll or .asi)")) else { return };
            match engine::mods::add(&leviak_core::paths::mods(), &file) {
                Ok(_) => me.app().set_message(s("")),
                Err(why) if why.kind() == std::io::ErrorKind::InvalidInput => me.app().set_message(t("Choose a .dll or .asi file.")),
                Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => me.app().set_message(t("A mod with this name is already there.")),
                Err(why) => me.app().set_message(s(why.to_string())),
            }
            me.fill_engine_mods();
        });
        let me = self.clone();
        shown.on_copy_saves(move || {
            let Some((saves, ..)) = me.engine_folders().filter(|_| me.app().get_free()) else { return };
            match Places::of(&saves).keep("Your copy", false) {
                Ok(_) => me.success("Saves copied.".to_owned()),
                Err(why) => me.app().set_message(s(why.to_string())),
            }
            me.fill_engine_saves();
        });
        let me = self.clone();
        shown.on_restore(move |id, detail| {
            let question = leviak_gui::lang::tr_fill("Go back to the saves of {0}? The ones you have now are copied first.", &[&detail]);
            me.ask_engine(Ask::Restore(id.to_string()), "Restore", question);
        });
        let me = self.clone();
        shown.on_delete_copy(move |id, detail| {
            let question = leviak_gui::lang::tr_fill("Delete the copy of {0}? It cannot be undone.", &[&detail]);
            me.ask_engine(Ask::DeleteCopy(id.to_string()), "Delete", question);
        });
        let me = self.clone();
        shown.on_clear(move |key| {
            let Some(kept) = Kept::ALL.into_iter().find(|kept| kept.key() == key.as_str()) else { return };
            let question = match kept {
                Kept::Shaders => "Remove the prepared shaders? The next start prepares them again, which takes about 30 minutes.",
                Kept::Logs => "Remove the logs of every run but the newest?",
            };
            me.ask_engine(Ask::Clear(kept), "Remove", tr(question));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_told_against_the_last_one_with_its_settings() {
        let session = |fps: f64, mode: &str| Session { fps, minutes: 10.0, setup: vec![("mode".into(), mode.into())], ..Session::default() };
        let rows = rows(&[session(50.0, "a"), session(80.0, "b"), session(40.0, "a")], |_, value| Some(value.to_owned()));
        assert_eq!(rows.iter().map(|row| row.change).collect::<Vec<_>>(), [1, 0, 0]);
        assert_eq!((rows[0].fps.as_str(), rows[0].low.as_str(), rows[0].setup.as_str()), ("50", "–", "A"));
    }

    #[test]
    fn the_newest_runs_logs_stay() {
        let folder = tempfile::tempdir().unwrap();
        for file in ["20261221-1-a-runtime.log", "20261221-1-a-runtime.log.exit.json", "20261222-1-b-runtime.log", "20261222-1-b-runtime.log.stdout.log", "last.json"] {
            std::fs::write(folder.path().join(file), "x").unwrap();
        }
        let mut old: Vec<String> = old_logs(folder.path()).iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        old.sort();
        assert_eq!(old, ["20261221-1-a-runtime.log", "20261221-1-a-runtime.log.exit.json"]);

        let engines = folder.path().join("engine").join("logs");
        std::fs::create_dir_all(&engines).unwrap();
        for file in ["leviak-play-20261229-152548-15396.log", "leviak-play-20261229-152548-15396-native.log", "leviak-play-20261229-150433-17912-native.log", "notes.txt"] {
            std::fs::write(engines.join(file), "x").unwrap();
        }
        let old = old_logs(folder.path());
        assert_eq!(old.len(), 3, "{old:?}");
        assert!(old.iter().any(|path| path.ends_with("leviak-play-20261229-150433-17912-native.log")));
    }
}
