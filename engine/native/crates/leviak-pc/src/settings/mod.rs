//! What the player set (`docs/PC_SYSTEM.md`, "Settings"): `settings.ini` beside the saves, and what comes of it.
//!
//! An option is one of three kinds. Most are the engine's: fields of its own settings, for which the console's version has no menu. They go into
//! every block of settings the engine is about to make current ([`applying`]), so that already the first one has them. Some are ours, and who hears
//! of those stands in [`tell`]. The rest are options of the program that ran this game before: there is nothing for them here yet. They stay in the
//! file as they are, and the log names those that would change something.
//!
//! The file is the player's: a key is only ever replaced in its line, when the player changes it here. An environment variable that says the same
//! wins over it.
mod controller;
mod file;
mod shape;

pub use controller::{NoKey, bind_pad, give_pad, keep_macro, keep_program_key, keep_stick, reset_program_keys};
pub(crate) use controller::follow_controls;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use leviak_core::patience::Patience;
use leviak_game::hooks::SettingsManager;
use leviak_game::presets::{Profiles, RT_FULL, RT_MODES, rt_mode};
use leviak_game::settings::{BLOCK_SIZE, Kind, Light, Ours, SETTINGS, ScreenEffect, Setting, Target, When, anothers_key, anothers_value, size, size_of, value_today};

use crate::engine;

/// An option, and what the player wants of it.
struct Opt {
    def: &'static Setting,
    /// Which of its choices stands in the file; none: as the engine has it, or we.
    pick: Option<usize>,
    /// What an environment variable says.
    env: Option<f64>,
    /// The engine's own value, as its first settings have it.
    own: Option<f64>,
    /// What the image preset makes of one of our own options while nobody else says it. Never written into the file.
    preset: Option<f64>,
}

impl Opt {
    fn value(&self) -> Option<f64> {
        self.env.or_else(|| self.pick.map(|i| self.def.choices[i].value)).or(self.preset)
    }

    /// The value the engine is to have; none: its own stays. Without its temporal anti-aliasing the engine stops counting its pictures, and the grain it
    /// cuts the edges of leaves with is the same in every one: DLSS and FSR average nothing then, and what moves flickers. So 0 is for the engine's own
    /// upscaler alone (its pass for that does not run under DLSS and FSR anyway).
    fn for_engine(&self, upscaled: bool) -> Option<f64> {
        self.value().filter(|&v| !(upscaled && self.def.key == TAA && v == 0.0))
    }

    /// A value as the file would have it.
    fn text(&self, v: f64) -> String {
        match (self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4), self.def.target) {
            (Some(c), _) => c.text.into(),
            (None, Target::OutputSize { .. }) => {
                let (w, h) = size_of(v);
                format!("{w}x{h}")
            }
            _ => format!("{}", (v * 1000.0).round() / 1000.0),
        }
    }
}

/// The row of the engine's own temporal anti-aliasing ([`Opt::for_engine`]).
const TAA: &str = "taa";

/// Whether DLSS or FSR upscales, as far as the player's choice goes (nothing chosen: one of them does).
fn upscaled(opts: &[Opt]) -> bool {
    opts.iter().find(|o| o.def.target == Target::Upscaler).and_then(Opt::value) != Some(0.0)
}

struct State {
    path: PathBuf,
    /// Why nothing of what stands in the file counts.
    unread: Option<String>,
    /// What was turned off because the card was lost with it, and what to say of that.
    turned_off: Option<(Vec<&'static str>, String)>,
    opts: Vec<Opt>,
    /// The size of the pictures the engine makes, once its first settings are current.
    output: Option<(u32, u32)>,
    /// What of the engine's own the player changed, and the engine has not heard of.
    changed: Vec<&'static str>,
    /// Last `object_detail_distance` written into a settings block, restored if world LOD init resets it to `1.0`.
    applied_lod: Option<f32>,
    /// The image and ray-tracing presets and FPS mode of this run.
    profiles: Profiles,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- The file and the environment ---------------------------------------------------------------------------------------------------------

/// The choice of `of` with this text, or with this number; `Some(None)`: `default`; none: it has no such choice.
fn choice(of: &Setting, text: &str) -> Option<Option<usize>> {
    if text.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    let by_text = of.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text));
    let by_number = || text.parse::<f64>().ok().and_then(|n| of.choices.iter().position(|c| (c.value - n).abs() < 1e-4));
    by_text.or_else(by_number).map(Some)
}

/// A part of the whole: "75%", "0.75".
fn part(text: &str, from: f64, to: f64) -> Option<f64> {
    let part = match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok()? / 100.0,
        None => text.parse().ok()?,
    };
    (from..=to).contains(&part).then_some(part)
}

/// What the text of an option's environment variable means.
fn meant(of: &Setting, text: &str) -> Option<f64> {
    let text = text.trim();
    let word = text.to_ascii_lowercase();
    match of.target {
        // (Any rate, not only those of the menus.)
        Target::Field { .. } => text.parse::<u32>().ok().filter(|n| (1..=1000).contains(n)).map(f64::from).or_else(|| choice(of, text).flatten().map(|i| of.choices[i].value)),
        Target::DrawScale => part(text, 0.2, 1.5),
        Target::CrowdDensity | Target::TrafficDensity => part(text, 0.0, 1.5),
        Target::CarDetailDistance => part(text, f64::from(engine::car_detail::LEAST), f64::from(engine::car_detail::MOST)),
        // (Darner's variables take any number of these.)
        Target::Ours(Ours::Adapter | Ours::Monitor) => text.trim_start_matches('#').parse().ok().filter(|n| (1.0..=16.0).contains(n)),
        Target::Ours(Ours::Pace) if text.parse::<u32>().is_ok() => text.parse().ok().filter(|n| (0.0..=64.0).contains(n)),
        Target::Ours(Ours::PreloadWorkers) if text.parse::<u32>().is_ok() => text.parse().ok().filter(|n| (0.0..=64.0).contains(n)),
        Target::Ours(Ours::PauseIdle) if text.parse::<u32>().is_ok() => text.parse().ok(),
        Target::Light(Light::Estimate | Light::Neutral | Light::Reflections | Light::Air | Light::Mirror) if text.parse::<f64>().is_ok() => {
            text.parse().ok().filter(|n| (0.0..=16.0).contains(n))
        }
        Target::Ours(Ours::SpeakerVolume) => part(text, 0.0, 8.0),
        // (Any number of nits, within what makes sense.)
        Target::Ours(Ours::HdrWhite) => text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(80.0, 500.0)),
        Target::Ours(Ours::HdrPeak) if word != "auto" => text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(200.0, 10_000.0)),
        Target::Exposure if word != "off" => text.parse().ok().filter(|v| (-2.0..=2.0).contains(v)),
        Target::HudScale => part(text, 0.5, 1.5),
        Target::FrameWarpReach => text.trim_end_matches('°').trim().parse().ok().filter(|v| (0.5..=15.0).contains(v)),
        // (As a number: how many pictures there are then for each the engine makes.)
        Target::FrameGeneration if text.parse::<u32>().is_ok() => match text.parse().unwrap_or(0) {
            0u32 => Some(0.0),
            n @ 1..=6 => Some(f64::from(n.max(2) - 1)),
            _ => None,
        },
        // (A letter or its number, also of models the menu does not have; 0: the library's own choice.)
        Target::DlssPreset | Target::RrPreset => match (text.parse::<u32>(), word.as_bytes()) {
            (Ok(n @ 0..=15), _) => Some(f64::from(n)),
            (_, [letter @ b'a'..=b'o']) => Some(f64::from(letter - b'a' + 1)),
            _ => None,
        },
        Target::DisplayMode => match word.as_str() {
            "windowed" | "window" | "0" => Some(0.0),
            "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "exclusive" | "1" => Some(1.0),
            _ => None,
        },
        _ => match (choice(of, text).flatten(), word.as_str()) {
            (Some(i), _) => Some(of.choices[i].value),
            (None, "off" | "false" | "no") => Some(0.0),
            (None, "on" | "true" | "yes") => Some(1.0),
            _ => None,
        },
    }
}

fn environment(of: &Setting) -> Option<f64> {
    let name = of.env?;
    let text = std::env::var(name).ok()?;
    let value = meant(of, &text);
    if value.is_none() {
        tracing::warn!("settings: {name}={text} is nothing {} can be; the file counts", of.key);
    }
    value
}

/// The options as `file` has them. Of a key that stands there twice the last value counts that is one.
fn options(path: &Path, file: &file::File) -> Vec<Opt> {
    let mut opts: Vec<_> = SETTINGS.iter().map(|def| Opt { def, pick: None, env: environment(def), own: None, preset: None }).collect();
    for line in file.strays() {
        tracing::warn!("settings: {} line {line}: no `key = value`", path.display());
    }
    for e in file.entries() {
        let at = format!("{} line {}", path.display(), e.line);
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            if anothers_key(e.key) {
                tracing::debug!("settings: {at}: {} is another program's, and stays as it is", e.key);
            } else {
                tracing::warn!("settings: {at}: nobody knows `{}`", e.key);
            }
            continue;
        };
        match choice(o.def, value_today(e.key, e.value)) {
            Some(pick) => o.pick = pick,
            None if anothers_value(e.key, e.value) => {
                o.pick = None;
                tracing::info!("settings: {at}: {} = {} is another program's; here it is the default", e.key, e.value);
            }
            None => tracing::warn!("settings: {at}: {} is one of {}, not `{}`", e.key, file::values(o.def), e.value),
        }
    }
    opts
}

/// How long somebody else may have the file for himself.
const PATIENCE: Duration = Duration::from_secs(3);

fn read(path: &Path) -> std::io::Result<Option<String>> {
    match Patience::of(PATIENCE).with(|| leviak_core::text::read(path)) {
        Ok(text) if text.contains('\0') => Err(std::io::Error::other("it has bytes that are no text")),
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Puts `text` in the place of the file, which still has to say `before` (nothing: there is none). Either all of it is there afterwards or nothing
/// has changed.
fn write(path: &Path, before: Option<&str>, text: &str) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let new = path.with_extension(format!("ini.{}.{}.new", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    let mut file = std::fs::File::create_new(&new)?;
    let done = (|| {
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        Patience::of(PATIENCE).with(|| {
            if read(path)?.as_deref() != before {
                return Err(std::io::Error::other("somebody else changed it meanwhile"));
            }
            std::fs::rename(&new, path)
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Writes what is chosen for one option into the file. One after the other, and each what is chosen by then: of two changes in quick succession the last
/// one stands there.
fn keep_chosen(path: &Path, of: &'static Setting) -> Result<(), String> {
    let _one = one_writes();
    let pick = state().as_ref().and_then(|s| s.opts.iter().find(|o| o.def.key == of.key)?.pick);
    let kept = keep(path, of, pick.map_or("default", |i| of.choices[i].text));
    kept.map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

/// Changes of the file go one after the other.
fn one_writes() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes a value for one option into the file, as it is by now.
fn keep(path: &Path, of: &Setting, value: &str) -> std::io::Result<()> {
    keep_line(path, of.key, value, file::section(of.page))
}

fn keep_line(path: &Path, key: &str, value: &str, section: &str) -> std::io::Result<()> {
    let before = read(path)?;
    let mut file = file::File::parse(&before.clone().unwrap_or_else(file::default_text));
    file.set(key, value, section);
    write(path, before.as_deref(), &file.text())
}

/// Reads the player's settings (a file with every option at its default is written if there is none) and tells everybody of ours. Once, before the
/// engine is changed.
pub fn load(path: PathBuf) {
    let mut unread = None;
    let text = match read(&path) {
        Ok(Some(text)) => text,
        Ok(None) => {
            let text = file::default_text();
            if let Err(e) = write(&path, None, &text) {
                tracing::warn!("settings: {} is not written: {e}", path.display());
            }
            text
        }
        Err(e) => {
            tracing::warn!("settings: {} is not read, everything is as if nothing were set: {e}", path.display());
            unread = Some(format!("settings.ini was not read, and nothing in it counts until the next start: {e}"));
            String::new()
        }
    };
    let file = file::File::parse(&text);
    leviak_input::pad_bindings::load(file.entries().map(|e| (e.key, e.value)));
    controller::keys_of_the_program(&file);
    let mut opts = options(&path, &file);
    let turned_off = without_what_lost_the_card(&path, &mut opts);
    crate::render::crawl::beside(&path);
    // (Under Wine the record has nothing in it, and each draw takes four times as long.)
    if watched_start(&path) && !crate::panels::on_wine() {
        crate::render::watch_the_card();
        tracing::info!("the card was lost lately: this start alone writes down what it is at, and the card needs about a fifth longer for a frame; the next one is as fast as ever (LEVIAK_D3D12_DRED=0: not)");
    }
    let set = opts.iter().filter(|o| o.value().is_some());
    let (later, now): (Vec<_>, Vec<_>) = set.partition(|o| idle(o.def));
    let [now, later] = [now, later].map(|some| some.into_iter().filter_map(|o| Some((o.def.key, o.text(o.value()?)))).collect::<Vec<_>>());
    crate::session::settings(&path, &now, &later, opts.len());
    opts.iter().for_each(tell);
    let asked = opts.iter().any(|o| o.def.target == Target::ImagePreset && o.value().is_some_and(|v| v > 0.0));
    let radeon = if asked { crate::render::radeon_to_be() } else { None };
    let profiles = start_profiles(&mut opts, radeon.as_ref().map(|(name, memory)| (name.as_str(), *memory)));
    for o in opts.iter().filter(|o| o.preset.is_some() && o.env.is_none() && o.pick.is_none()) {
        tracing::info!("settings: image preset: {} = {}", o.def.key, o.text(o.preset.unwrap_or_default()));
        tell(o);
    }
    if let Some(step) = profiles.step() {
        tracing::info!(step = step.name, played = step.played, "settings: image preset highest: how far this card goes");
    }
    let (people, cars) = profiles.crowds();
    engine::crowds::set_fps(people, cars);
    *state() = Some(State { path, unread, turned_off, opts, output: None, changed: Vec::new(), applied_lod: None, profiles });
}

/// The profiles of this run from what is chosen now; what they make of our own options goes into those nobody else says.
fn start_profiles(opts: &mut [Opt], radeon: Option<(&str, u64)>) -> Profiles {
    let of = |target| opts.iter().find(|o| o.def.target == target).and_then(Opt::value);
    let profiles = Profiles::new(of(Target::ImagePreset), of(Target::RtPreset), of(Target::FpsMode), of(Target::Light(Light::Rays)), radeon);
    for o in opts {
        o.preset = profiles.own(o.def.key);
    }
    profiles
}

/// What a field of the engine's is to be: the player's, else what the draw distance makes of the engine's own value, and over either, where the
/// player left the row at default, what the profiles make of it. None: the engine's own. `from` is what stands there without any of this.
fn meant_for(o: &Opt, profiles: &Profiles, upscaled: bool, scale: Option<f64>, own: f64, from: f64) -> Option<f64> {
    let base = o.for_engine(upscaled).or_else(|| at_distance(o.def.key, own, scale?));
    if o.value().is_none()
        && let Some(v) = profiles.field(o.def.key, base.unwrap_or(from))
    {
        return Some(v);
    }
    base
}

/// For the process that only compiles, before it opens the card: tells of the options without which the card may not do there though it does in the
/// game, or another program would be made than the game runs. Writes nothing.
pub fn of_the_card(path: &Path) {
    let text = read(path).ok().flatten().unwrap_or_default();
    options(path, &file::File::parse(&text)).iter().filter(|o| matches!(o.def.target, Target::NvapiCvv | Target::Ours(Ours::SteadyLight))).for_each(tell);
}

/// What the player should know of the file.
pub(crate) fn trouble() -> Option<String> {
    let guard = state();
    let s = guard.as_ref()?;
    s.unread.clone().or_else(|| s.turned_off.as_ref().map(|(_, said)| said.clone()))
}

/// Beside the settings: the option the card was lost with, for the next start.
fn loss(path: &Path) -> PathBuf {
    path.with_file_name("lost-with.txt")
}

/// The card's device is gone, and an option that is on or raised may be why: the next start turns it off, or has it at its default where it has no
/// "off". Each of `rows` names some that go together, and only those of the first row with one that is on or raised count. (The program ends now.)
pub(crate) fn off_after_loss(rows: &[&str]) {
    // (Whoever has the settings now may never give them back.)
    let Some(path) = STATE.try_lock().ok().and_then(|s| s.as_ref().map(|s| loss(&s.path))) else { return };
    match std::fs::write(&path, rows.join("\n")) {
        Ok(()) => tracing::warn!("settings: the card was lost at something that only {} can bring: the next start is without what is on or raised of it", rows.join(", or ")),
        Err(e) => tracing::warn!("settings: the card was lost at something that only {} can bring, which the next start does not know: {e}", rows.join(", or ")),
    }
}

/// The section of the file an option is in.
#[cfg(test)]
pub(crate) fn section_of(def: &Setting) -> &'static str {
    file::section(def.page)
}

/// Whether there is an option of this name.
#[cfg(test)]
pub(crate) fn is_one(key: &str) -> bool {
    SETTINGS.iter().any(|d| d.key == key)
}

/// Beside the settings: the next start writes down what the card is at.
fn watch(path: &Path) -> PathBuf {
    path.with_file_name("watch-the-card.txt")
}

/// The card's device is gone: the next start writes down what it is at. (The program ends now.)
///
/// One start alone: the card needs about a fifth more for a frame with it (four players' runs with it and without: 8 to 50 % more, 21 in the middle). It
/// was three, and who had lost the card once had a slower game for as long, whatever was tried. A card that is lost again has the next one, too.
pub(crate) fn watch_next_start() {
    let Some(path) = STATE.try_lock().ok().and_then(|s| s.as_ref().map(|s| watch(&s.path))) else { return };
    if let Err(e) = std::fs::write(&path, "1") {
        tracing::warn!("settings: the next start does not know that the card was lost: {e}");
    }
}

/// Whether this start is that one. (Versions before wrote how many were to come: that counts as one, too.)
fn watched_start(path: &Path) -> bool {
    let path = watch(path);
    let Some(left) = std::fs::read_to_string(&path).ok().and_then(|text| text.trim().parse::<u32>().ok()) else { return false };
    // (If it can't go, no start is one: it would never end.)
    std::fs::remove_file(&path).is_ok() && left > 0
}

/// Turns off what the last run lost the card with, in the file too: which, and what to say of it.
fn without_what_lost_the_card(path: &Path, opts: &mut [Opt]) -> Option<(Vec<&'static str>, String)> {
    let rows = std::fs::read_to_string(loss(path)).ok()?;
    if let Err(e) = std::fs::remove_file(loss(path)) {
        tracing::warn!("settings: {} stays: {e}", loss(path).display());
    }
    // (A ray-tracing mode that raises one of them is as good as the row itself.)
    let by_mode = |o: &Opt, row: &str| {
        o.def.target == Target::RtPreset && o.value().is_some_and(|mode| row.split_whitespace().any(|key| rt_mode(mode, key).is_some_and(|v| v > 0.0) && key.starts_with("rt_")))
    };
    let raised = |o: &Opt, row: &str| by_mode(o, row) || row.split_whitespace().any(|key| key == o.def.key) && o.value() != Some(0.0) && o.value().is_some();
    let row = rows.lines().find(|row| opts.iter().any(|o| raised(o, row)))?;
    let (mut keys, mut said) = (Vec::new(), Vec::new());
    for o in opts.iter_mut().filter(|o| raised(o, row)) {
        // (Off would take all ray tracing with it: the mode goes back to the title's own.)
        let off = choice(o.def, "off").filter(|_| o.def.target != Target::RtPreset);
        o.pick = off.flatten();
        let (to, what) = match off {
            Some(_) => ("off", format!("{} is off: the graphics card stopped with it on in the last run. You can turn it on again here.", o.def.label)),
            None => {
                ("default", format!("{} is back at its default: the graphics card stopped with it raised in the last run. You can raise it again here.", o.def.label))
            }
        };
        tracing::warn!("settings: {what}");
        if let Err(e) = keep(path, o.def, to) {
            tracing::warn!("settings: {} = {to} is not kept: {e}", o.def.key);
        }
        keys.push(o.def.key);
        said.push(what);
    }
    Some((keys, said.join(" ")))
}

// ---- What is ours -------------------------------------------------------------------------------------------------------------------------

/// Tells who has to know of an option that is not only a field of the engine's settings.
fn tell(o: &Opt) {
    let value = o.value();
    match o.def.target {
        Target::DisplayMode => crate::system::window::covers(value != Some(0.0)),
        Target::HudPlacement => crate::render::laid::set_radar_at_edge(value.map(|v| v == 1.0)),
        Target::HudScale => crate::render::laid::set_radar_scale(value.unwrap_or(1.0) as f32),
        Target::Exposure => crate::render::laid::set_exposure(value.unwrap_or(0.0) as f32),
        Target::Warmth => crate::render::laid::set_warmth(value.unwrap_or(0.0) as f32),
        Target::NeuralRendering => crate::render::neural::ask(value == Some(1.0)),
        Target::NeuralRenderingScale => crate::render::neural::ask_part(value.unwrap_or(1.0) as f32),
        Target::FrameGeneration => crate::render::generate::ask(value.map_or(crate::render::generate::USUAL, |v| v as u32)),
        Target::FrameGenerator => crate::render::generate::ask_generator(value.map(|v| v as u32)),
        Target::UnderScreen => crate::render::frames::keep_under_screen(value == Some(1.0)),
        Target::SharperTextures => engine::finer::want(value == Some(1.0)),
        Target::TextureDetail => engine::leave_out_levels(value.unwrap_or(0.0) as u32),
        Target::FirstPerson => engine::first_person::set(value == Some(1.0)),
        Target::Fov(view) => engine::view_angle::set(view, engine::view_angle::Asked::from_setting(view, value)),
        Target::CrowdDensity => engine::crowds::set_people(value.map(|v| v as f32)),
        Target::TrafficDensity => engine::crowds::set_cars(value.map(|v| v as f32)),
        Target::CarDetailDistance => engine::car_detail::set(value.map(|v| v as f32)),
        Target::Hdr => crate::render::hdr::set(value == Some(1.0)),
        Target::Reflex => crate::render::reflex::set(value),
        Target::FrameWarp => crate::render::warp::ask(value == Some(1.0)),
        Target::FrameWarpReach => crate::render::warp::ask_reach(value),
        Target::NvapiCvv => crate::render::cvv::ask(value == Some(1.0)),
        Target::ScreenEffect(effect) => engine::effects::keep(effect, value != Some(0.0)),
        Target::Darkening => engine::effects::darken(value.map(|v| v as f32)),
        Target::Light(of) => crate::render::light::set(of, value),
        Target::MipBias => crate::render::samplers::set_bias(value),
        // (Every weather in turn is a change of the engine's code: `engine::weathers`.)
        Target::WeatherLook => engine::rain::set(value.filter(|&v| v > 0.0).map(|_| true)),
        Target::Upscaler => crate::render::upscaler::ask(value.map(|v| v as u32)),
        Target::UpscalerScale => crate::render::upscaler::ask_part(value),
        Target::DlssPreset => crate::render::dlss::ask_model(value.map(|v| v as u32)),
        Target::RrPreset => crate::render::rr::ask_model(value.map_or(0, |v| v as u32)),
        Target::RrRaw => crate::render::rr::ask_raw(value == Some(1.0)),
        Target::Fsr4Int8 => crate::render::fsr::ask_own(value == Some(1.0)),
        Target::RayReconstruction => crate::render::rr::ask(value == Some(1.0)),
        Target::Sharpening => crate::render::sharpen::ask(value),
        Target::Sharpener => crate::render::sharpen::ask_kind(value.map_or(0, |v| v as u32)),
        Target::Field { .. } if o.def.key == "sync_interval" => crate::render::refresh::set_interval(value.map(|v| v as u32)),
        Target::Field { .. } if o.def.key == "scaling_mode" => crate::scale::set(o.pick.and_then(|i| crate::scale::part(o.def.choices[i].text))),
        Target::Ours(what) => tell_ours(what, value),
        _ => {}
    }
}

/// (What is only asked for, [`wanted`], needs no word: the threads' and the pictures' folder.)
fn tell_ours(what: Ours, value: Option<f64>) {
    match what {
        Ours::Adapter => crate::render::choose_card(value.map(|v| v as usize)),
        Ours::Monitor => crate::system::screens::choose(value.map(|v| v as usize)),
        Ours::Pace => crate::render::refresh::set_pace(value.unwrap_or(0.0) as i32),
        Ours::DarkTitle => crate::system::comfort::dark_title(value.filter(|&v| v < 2.0).map(|v| v != 0.0)),
        Ours::DiscordPresence => crate::system::discord::set(value != Some(0.0)),
        Ours::KeepAwake => crate::system::comfort::keep_awake(value != Some(0.0)),
        Ours::PauseIdle => crate::render::idle::set(Duration::from_secs(value.unwrap_or(0.0) as u64)),
        Ours::TextureProfile => engine::texture_profile::want(value.unwrap_or(0.0) as u32),
        Ours::RecordSide => crate::system::hold_render_threads(value.filter(|&v| v < 2.0).map(|v| v != 0.0)),
        Ours::SkipIntro => crate::system::skip_films(value.unwrap_or(0.0) as u8),
        Ours::SkipStart => leviak_input::answer_start_screen(value == Some(1.0)),
        Ours::SpeakerVolume => leviak_sound::set_echo(value.unwrap_or(1.0) as f32),
        Ours::PreloadWorkers => crate::render::set_compile_threads(value.unwrap_or(0.0) as u32),
        Ours::Stretch => crate::render::canvas::set_stretch(value == Some(1.0)),
        Ours::PauseBars => crate::render::canvas::set_pause_bars(value != Some(0.0)),
        Ours::HdrWhite => crate::render::hdr::set_white(value.map(|v| v as f32)),
        Ours::HdrPeak => crate::render::hdr::set_peak(value.map(|v| v as f32)),
        Ours::SteadyLight => crate::render::renewed::ask(value == Some(1.0)),
        Ours::CutsceneBars => {
            // (Before the engine is there its code is not known yet: `install` asks again.)
            crate::engine::cutscene_bars::show(value != Some(0.0));
        }
        Ours::FsrVersion => crate::render::fsr::ask_version(value.unwrap_or(0.0)),
        Ours::VSync => crate::render::refresh::set_vsync(value),
        Ours::Oled => crate::render::oled::set(value == Some(1.0)),
        Ours::BackgroundRate => crate::render::frames::limit_away(value.unwrap_or(0.0) as u32),
        Ours::Volume => crate::system::volume::set_volume(value.map(|v| v as f32)),
        Ours::MuteAway => crate::system::volume::set_mute_away(value == Some(1.0)),
        Ours::ScreenshotFolder | Ours::AspectRatio | Ours::Supersampling | Ours::DlcOwned | Ours::FastSim => {}
    }
}

/// Whether what is far away is worked out less often: so it is unless the player says otherwise.
pub fn fast_sim() -> bool {
    wanted(Target::Ours(Ours::FastSim)) != Some(0.0)
}

/// Whether the player says they own the title's add-ons.
pub fn add_ons_owned() -> bool {
    wanted(Target::Ours(Ours::DlcOwned)) == Some(1.0)
}

/// Which folder pictures of the screen go to, as the file names it: `darner`, `pictures` or `captures`. (`LEVIAK_SCREENSHOT_DIR` comes before it, and may
/// name any folder.)
pub fn screenshot_folder() -> &'static str {
    match wanted(Target::Ours(Ours::ScreenshotFolder)) {
        Some(1.0) => "pictures",
        Some(2.0) => "captures",
        _ => "leviak",
    }
}

pub(crate) fn wanted(target: Target) -> Option<f64> {
    state().as_ref()?.opts.iter().find(|o| o.def.target == target)?.value()
}

/// Whether one of the engine's effects of the screen stays.
pub fn screen_effect_kept(effect: ScreenEffect) -> bool {
    wanted(Target::ScreenEffect(effect)) != Some(0.0)
}

/// The size of the picture the engine is to make, if the player chose one.
pub fn output() -> Option<(u32, u32)> {
    Some(chosen(&state().as_ref()?.opts)?.0.output)
}

/// What `resolution` comes to with `aspect_ratio` and `supersampling`, and what of it cannot be.
fn chosen(opts: &[Opt]) -> Option<(shape::Shape, Option<String>)> {
    // (The window opens there. In the tests there is none, whatever the PC has.)
    let screen = if cfg!(test) { None } else { crate::system::screens::first_size() };
    chosen_on(opts, screen)
}

/// The same on a screen of this size.
fn chosen_on(opts: &[Opt], screen: Option<(u32, u32)>) -> Option<(shape::Shape, Option<String>)> {
    /// What another shape is made of while no size is chosen.
    const USUAL: (u32, u32) = (2560, 1440);
    let size = opts.iter().find(|o| o.def.at_launch())?;
    let of = |target| opts.iter().find(|o| o.def.target == target).and_then(Opt::value);
    let aspect = match of(Target::Ours(Ours::AspectRatio)) {
        Some(n) => shape::Aspect::Chosen(n as usize),
        // (A window has any shape, and what a variable says is meant to the pixel.)
        None => shape::Aspect::Screen(screen.filter(|_| of(Target::DisplayMode) != Some(0.0) && size.env.is_none())),
    };
    let small = std::env::var("LEVIAK_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s"));
    let factor = of(Target::Ours(Ours::Supersampling)).unwrap_or(0.0);
    match size.value() {
        Some(given) => Some(shape::shape(size_of(given), aspect, factor, small)),
        // (Nothing is chosen: the engine has a size of its own, unless a shape is wanted that it has none in.)
        None => Some(shape::shape(USUAL, aspect, 0.0, small)).filter(|(shape, _)| shape.output != USUAL),
    }
}

/// An environment variable says that the engine's own upscaler stays, so no other can be chosen while the game runs either.
pub fn upscaler_kept() -> bool {
    state().as_ref().and_then(|s| s.opts.iter().find(|o| o.def.target == Target::Upscaler)?.env) == Some(0.0)
}

/// Whether the figures of how the game runs are on the left side, and how large they are.
pub(crate) fn panel_left() -> bool {
    wanted(Target::PanelSide) != Some(1.0)
}

pub(crate) fn panel_scale() -> f32 {
    wanted(Target::PanelScale).map_or(1.0, |v| v.clamp(0.25, 4.0) as f32)
}

/// An option as a menu shows it.
pub(crate) struct Shown {
    pub(crate) def: &'static Setting,
    /// What it is if nothing is chosen, if that is known.
    pub(crate) usual: String,
    pub(crate) pick: Option<usize>,
    /// An environment variable says it: the value, and which.
    pub(crate) fixed: Option<(String, &'static str)>,
}

/// All options that do something here and can be chosen while the game runs.
pub(crate) fn shown() -> Vec<Shown> {
    let guard = state();
    let output = guard.as_ref().and_then(|s| s.output);
    let there = |o: &&Opt| !(o.def.ini_only() || idle(o.def) || output.is_some_and(|size| in_vain(o.def.target, size)));
    let all = guard.iter().flat_map(|s| &s.opts).filter(there).map(|o| Shown {
        def: o.def,
        usual: match o.def.key {
            "scaling_mode" => crate::scale::unsaid(o.def.choices.iter().map(|c| c.text)).unwrap_or_default().to_owned(),
            "sync_interval" => crate::render::refresh::unsaid().to_string(),
            "vsync" => crate::render::refresh::vsync_unsaid().to_owned(),
            // (There the interface is laid out for the whole picture.)
            "hud_placement" if engine::budget::wide() => "screen edges".to_owned(),
            _ => o.def.target.layer_default().map(str::to_owned).or_else(|| o.own.map(|v| o.text(v))).unwrap_or_default(),
        },
        pick: o.pick,
        fixed: o.env.map(|v| (o.text(v), o.def.env.unwrap_or_default())),
    });
    all.collect()
}

/// It changes nothing in a picture of this size.
fn in_vain(target: Target, (width, height): (u32, u32)) -> bool {
    match target {
        // (The interface is as wide as such a picture.)
        Target::HudPlacement => u64::from(width) * 9 <= u64::from(height) * 16,
        // (It has no picture of its own then: [`interface`].)
        Target::HudScale => (width, height) == (3840, 2160) || engine::budget::narrow().is_some(),
        // (On a card that has none of it.)
        Target::FrameWarp | Target::FrameWarpReach => !crate::render::warp::offered(),
        _ => false,
    }
}

/// This program has nothing for it to change (yet).
fn idle(_of: &Setting) -> bool {
    // (Every option has something by now.)
    false
}

/// The player chooses for an option: one of its choices, or none. It counts at once where that is possible; the file keeps it. An error says why it
/// does not, or that it only counts until the game ends.
///
/// Who chooses a ray-tracing mode wants all of it: what stood in its rows by hand goes. What is changed there afterwards goes before the mode again.
pub(crate) fn choose(key: &str, pick: Option<usize>) -> Result<(), String> {
    let (path, def) = take(key, pick)?;
    let mut kept = keep_chosen(&path, def);
    if def.target == Target::RtPreset {
        for (row, _) in RT_MODES {
            let by_hand = state().as_ref().is_some_and(|s| s.opts.iter().any(|o| o.def.key == row && o.pick.is_some()));
            // (One the environment says stays.)
            if by_hand && let Ok((path, row)) = take(row, None) {
                kept = kept.and(keep_chosen(&path, row));
            }
        }
    }
    kept
}

/// Whether some row of the ray-tracing mode is by the player's hand (or a variable's) another than the mode has it.
pub(crate) fn rt_by_hand() -> bool {
    state().as_ref().is_some_and(|s| by_hand(&s.opts))
}

fn by_hand(opts: &[Opt]) -> bool {
    let mode = opts.iter().find(|o| o.def.target == Target::RtPreset).and_then(Opt::value).unwrap_or(RT_FULL);
    RT_MODES.iter().filter_map(|(key, _)| opts.iter().find(|o| o.def.key == *key)).any(|o| {
        let Some(his) = o.env.or_else(|| o.pick.map(|i| o.def.choices[i].value)) else { return false };
        // (By rays: how does not matter, there is one way.)
        let same = |v: f64| if o.def.target == Target::Light(Light::Rays) { v.min(1.0) } else { v };
        // (What is ours is on without a word.)
        let without = if o.def.target.in_block() { o.own } else { Some(1.0) };
        rt_mode(mode, o.def.key).or(without).is_none_or(|v| same(v) != same(his))
    })
}

/// An option gets another value until the game ends, as the file would name it. (For scenes.)
pub(crate) fn try_out(key: &str, value: &str) -> Result<(), String> {
    take(key, named(key, value)?).map(|_| ())
}

/// The choice of an option that the file would name so (none: its default).
pub(crate) fn named(key: &str, value: &str) -> Result<Option<usize>, String> {
    let pick = SETTINGS.iter().find(|def| def.key == key).and_then(|def| choice(def, value));
    pick.ok_or_else(|| format!("no setting is {key} = {value}"))
}

/// The choice counts, as far as that is possible at once. The file, and the option it is.
fn take(key: &str, pick: Option<usize>) -> Result<(PathBuf, &'static Setting), String> {
    let mut guard = state();
    let s = guard.as_mut().ok_or("there are no settings")?;
    let o = s.opts.iter_mut().find(|o| o.def.key == key).ok_or("nobody knows it")?;
    if let Some(by) = o.def.env.filter(|_| o.env.is_some()) {
        return Err(format!("{by} in the environment says it"));
    }
    if pick.is_some_and(|i| i >= o.def.choices.len()) {
        return Err("it has no such choice".into());
    }
    o.pick = pick;
    let def = o.def;
    s.turned_off.take_if(|(of, _)| of.contains(&key));
    tracing::info!("settings: {key} = {}", pick.map_or("default", |i| def.choices[i].text));
    tell(o);
    if def.target.in_block() && !matches!(def.when, When::Start(_)) {
        s.changed.push(def.key);
        if matches!(def.when, When::Reset) {
            *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        CHANGED.store(true, Release);
    }
    // (What the engine gets of its own anti-aliasing depends on who upscales.)
    if def.target == Target::Upscaler && s.opts.iter().any(|o| o.def.key == TAA && o.value() == Some(0.0)) {
        s.changed.push(TAA);
        *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        CHANGED.store(true, Release);
    }
    Ok((s.path.clone(), def))
}

/// Whether words over the picture name the view when it changes.
static SAYS_THE_VIEW: AtomicBool = AtomicBool::new(true);

pub(crate) fn say_the_view(on: bool) {
    SAYS_THE_VIEW.store(on, Release);
}

/// The words for the view that is on now, if the player wants them.
pub(crate) fn words_for_the_view(first: bool) -> Option<&'static str> {
    SAYS_THE_VIEW.load(Acquire).then(|| if first { "notice.view.first" } else { "notice.view.third" }).and_then(leviak_core::i18n::lookup)
}

/// Whether F7 changes the view.
static F7: AtomicBool = AtomicBool::new(true);

pub(crate) fn let_f7(on: bool) {
    F7.store(on, Release);
}

pub(crate) fn f7_counts() -> bool {
    F7.load(Acquire)
}

/// The player looks through the eyes of the person played, or does not any more; the file keeps it.
pub fn change_first_person() {
    let on = !engine::first_person::on();
    engine::first_person::set(on);
    if let Some(words) = words_for_the_view(on) {
        crate::panels::brief(words);
    }
    let path = state().as_mut().and_then(|s| {
        let o = s.opts.iter_mut().find(|o| o.def.target == Target::FirstPerson)?;
        o.pick = choice(o.def, if on { "on" } else { "off" }).flatten();
        Some((s.path.clone(), o.def))
    });
    if let Some((path, def)) = path {
        keep_aside(path, def, if on { "on" } else { "off" });
    }
}

/// Alt+Enter: the window covers its screen from now on, or is an ordinary one. The row in F1 says so, and the next start opens it like that.
/// (Where a variable says how it opens, that goes first at the next start anyway.)
pub(crate) fn window_covers(whole: bool) {
    let word = if whole { "borderless" } else { "windowed" };
    let path = state().as_mut().and_then(|s| {
        let o = s.opts.iter_mut().find(|o| o.def.target == Target::DisplayMode).filter(|o| o.env.is_none())?;
        o.pick = choice(o.def, word).flatten();
        Some((s.path.clone(), o.def))
    });
    if let Some((path, def)) = path {
        keep_aside(path, def, word);
    }
}

/// What a key changed goes to the file. (Whoever presses the key is the thread the game or its window runs on, and a disk may take its time.)
fn keep_aside(path: PathBuf, def: &'static Setting, word: &'static str) {
    let written = move || match keep_chosen(&path, def) {
        Ok(()) => tracing::info!("settings: {} = {word}", def.key),
        Err(why) => tracing::warn!("settings: {} = {word}: {why}", def.key),
    };
    if let Err(e) = std::thread::Builder::new().name("pc-settings".into()).spawn(written) {
        tracing::warn!("settings: what was changed is not kept: {e}");
    }
}

/// The title's own 1P/3P prompt switched the view (`engine::first_person`): F1's row follows it, and the words over the picture say it, as
/// for F7. The file is left as it is: the prompt is the game's own control, not a choice of the setting. False while the settings are busy on
/// another thread; the engine asks again at its next update.
pub(crate) fn follow_first_person() -> bool {
    let mut guard = match STATE.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    let Some(on) = engine::first_person::take_native_sync() else { return true };
    if let Some(o) = guard.as_mut().and_then(|s| s.opts.iter_mut().find(|o| o.def.target == Target::FirstPerson)) {
        o.pick = choice(o.def, if on { "on" } else { "off" }).flatten();
    }
    drop(guard);
    if let Some(words) = words_for_the_view(on) {
        crate::panels::brief(words);
    }
    crate::panels::changed();
    true
}

// ---- The engine's own ---------------------------------------------------------------------------------------------------------------------

/// A block of the engine's settings.
#[derive(Clone, Copy)]
struct Block(*mut u8);

impl Block {
    /// # Safety
    /// It is a block of the engine's, which nobody else is at, and has a field of `kind` at `at`.
    unsafe fn get(self, at: usize, kind: Kind) -> f64 {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => f64::from(at.read()),
                Kind::U32 => f64::from(at.cast::<u32>().read_unaligned()),
                Kind::I32 => f64::from(at.cast::<i32>().read_unaligned()),
                Kind::F32 => f64::from(at.cast::<f32>().read_unaligned()),
            }
        }
    }

    /// # Safety
    /// As for [`Self::get`].
    unsafe fn put(self, at: usize, kind: Kind, v: f64) {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => at.write((v != 0.0).into()),
                Kind::U32 => at.cast::<u32>().write_unaligned(v as u32),
                Kind::I32 => at.cast::<i32>().write_unaligned(v as i32),
                Kind::F32 => at.cast::<f32>().write_unaligned(v as f32),
            }
        }
    }

    /// The value of an option; none: it is not one of the engine's.
    ///
    /// # Safety
    /// As for [`Self::get`]: the fields are those of the table.
    unsafe fn has(self, target: Target) -> Option<f64> {
        // SAFETY: by contract.
        unsafe {
            match target {
                Target::Field { at, kind } => Some(self.get(at, kind)),
                Target::OutputSize { width_at, height_at } => Some(size(self.get(width_at, Kind::U32) as u32, self.get(height_at, Kind::U32) as u32)),
                _ => None,
            }
        }
    }

    /// # Safety
    /// As for [`Self::has`].
    unsafe fn takes(self, target: Target, v: f64) {
        // SAFETY: by contract.
        unsafe {
            match target {
                Target::Field { at, kind } => self.put(at, kind, v),
                Target::OutputSize { width_at, height_at } => {
                    let (w, h) = size_of(v);
                    self.put(width_at, Kind::U32, w.into());
                    self.put(height_at, Kind::U32, h.into());
                }
                _ => {}
            }
        }
    }
}

/// What the option for how far things are drawn makes of the engine's own value of a field; none: it does not concern this one.
fn at_distance(key: &str, own: f64, scale: f64) -> Option<f64> {
    Some(match key {
        "object_detail_distance" if own > 0.0 => (own * scale).clamp(0.15, 4.0),
        "grass_lod" if own > 0.0 => (own * scale).clamp(0.1, 4.0),
        // (From which size on something is left out: it goes the other way, and only things closer than usual are.)
        "small_cull_threshold" if scale < 1.0 && own > 0.0 => (own / scale).min(4.0),
        "small_cull_threshold" if scale < 1.0 => ((1.0 - scale) * 2.5).clamp(0.0, 4.0),
        _ => return None,
    })
}

/// The engine is about to make these settings current: the player's go in. What there is to say, the first time.
///
/// # Safety
/// `block` is a block of the engine's settings, and nobody else is at it.
unsafe fn applying(s: &mut State, block: Block) -> Option<String> {
    let first = s.output.is_none();
    let upscaled = upscaled(&s.opts);
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let mut ours = Vec::new();
    // SAFETY: by contract; the places of the fields are the table's.
    unsafe {
        for o in &mut s.opts {
            let Some(was) = block.has(o.def.target) else { continue };
            let own = *o.own.get_or_insert(was);
            let now = meant_for(o, &s.profiles, upscaled, scale, own, was);
            if now.is_none() && o.value().is_some() {
                ours.push(format!("{} stays {} ({} is only for the engine's own upscaler)", o.def.key, o.text(was), o.text(o.value().unwrap_or_default())));
            }
            if let Some(v) = now {
                block.takes(o.def.target, v);
                ours.push(format!("{} = {} (it had {})", o.def.key, o.text(v), o.text(was)));
            }
            if o.def.key == "object_detail_distance" {
                s.applied_lod = Some(now.unwrap_or(was) as f32);
            }
        }
        // The size of the picture is settled once: the engine makes its pictures once.
        if let Some(o) = s.opts.iter().find(|o| o.def.at_launch()) {
            let (w, h) = size_of(block.has(o.def.target).unwrap_or_default());
            let chosen = chosen(&s.opts).map(|(shape, _)| shape.output);
            let (w, h) = *s.output.get_or_insert_with(|| chosen.unwrap_or_else(|| shape::listed((w, h))));
            block.takes(o.def.target, size(w, h));
            interface(block, (w, h));
            ours.push(format!("the picture is {w}x{h}"));
        }
    }
    first.then(|| ours.join(", "))
}

/// What of the engine's current settings is not what the player chose, or the engine had at first where he chose nothing: a mod changed it, or the
/// game did. (Nothing in F1 shows it, and a player's "all at default" is not true then.)
///
/// # Safety
/// As for [`applying`]; it is only read.
unsafe fn otherwise(s: &State, block: Block) -> String {
    let upscaled = upscaled(&s.opts);
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let mut found = Vec::new();
    // (The size of the picture is ours to settle, and what the engine has not heard of yet is no difference.)
    for o in s.opts.iter().filter(|o| !o.def.at_launch() && !s.changed.contains(&o.def.key)) {
        // SAFETY: by contract; the places of the fields are the table's.
        let (Some(own), Some(is)) = (o.own, unsafe { block.has(o.def.target) }) else { continue };
        let meant = meant_for(o, &s.profiles, upscaled, scale, own, own).unwrap_or(own);
        if (is - meant).abs() > 1e-3 {
            found.push(format!("{} = {} (F1 has {})", o.def.key, o.text(is), o.text(meant)));
        }
    }
    found.join(", ")
}

/// How often the engine asks between two looks at what it has ([`otherwise`]): some seconds.
const LOOKS: u32 = 256;

/// Looks now and then, and writes down what is not as F1 has it whenever that is something else than before.
///
/// # Safety
/// `manager` is the engine's keeper of its settings, as `m` has it, and nobody else is at it.
unsafe fn look(manager: usize, m: &SettingsManager) {
    static ASKS: AtomicU32 = AtomicU32::new(0);
    static SAID: Mutex<(String, u32)> = Mutex::new((String::new(), 0));
    /// (What changes all the time is not to fill the log.)
    const MOST: u32 = 24;
    // SAFETY: by contract.
    if ASKS.fetch_add(1, Relaxed) % LOOKS != LOOKS - 1 || unsafe { waits(manager, m) } {
        return;
    }
    let found = {
        let guard = state();
        let Some(s) = guard.as_ref().filter(|s| s.output.is_some()) else { return };
        // SAFETY: by contract.
        unsafe { otherwise(s, Block((manager + m.current_at) as *mut u8)) }
    };
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.0 != found && said.1 < MOST {
        match found.as_str() {
            "" => tracing::info!("settings: the engine has them as F1 does again"),
            _ => tracing::info!("settings: the engine has some otherwise than F1, by a mod or the game itself: {found}"),
        }
        *said = (found, said.1 + 1);
    }
}

/// The most frames a second in these settings.
///
/// # Safety
/// As for [`applying`].
unsafe fn rate(block: Block) -> Option<u32> {
    let def = SETTINGS.iter().find(|def| def.key == "frame_rate")?;
    // SAFETY: by contract.
    unsafe { block.has(def.target) }.map(|v| v as u32)
}

/// Keep the interface dimensions in agreement with the back buffer allocation.
///
/// # Safety
/// As for [`applying`].
unsafe fn interface(block: Block, output: (u32, u32)) {
    const OWN: usize = 0x638;
    const WIDTH: usize = 0x63C;
    const HEIGHT: usize = 0x640;
    // SAFETY: by contract; read in the engine's code.
    unsafe {
        if output == (3840, 2160) {
            block.put(OWN, Kind::Bool, 0.0);
        } else {
            block.put(OWN, Kind::Bool, 1.0);
            let (w, h) = engine::budget::interface_size(output.0, output.1);
            block.put(WIDTH, Kind::U32, f64::from(w));
            block.put(HEIGHT, Kind::U32, f64::from(h));
        }
    }
}

static BASE: OnceLock<usize> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static LOD_INIT: AtomicUsize = AtomicUsize::new(0);
static WORLD_LOD: AtomicUsize = AtomicUsize::new(0);
static CHECK_DRAW: AtomicBool = AtomicBool::new(false);

/// Restores `world` from `1.0` back to the last applied `object_detail_distance` when owned by saved/live settings.
fn restore_world_lod(s: &State, world: &mut f32) -> Option<f32> {
    let owned = s.opts.iter().any(|o| matches!(o.def.key, "draw_distance" | "object_detail_distance") && o.value().is_some());
    let lod = s.applied_lod?;
    if owned && *world == 1.0 && lod != 1.0 && lod > 0.0 && lod <= 4.0 {
        *world = lod;
        Some(lod)
    } else {
        None
    }
}

/// Hooks the title's world LOD initializer (`0x1DF5040`) so a saved `draw_distance` / `object_detail_distance`
/// is not silently reset to `1.0` when the world finishes initializing.
extern "system" fn lod_init() {
    // SAFETY: the checked initializer takes no arguments.
    let original: extern "system" fn() = unsafe { std::mem::transmute(LOD_INIT.load(Acquire)) };
    original();
    let at = WORLD_LOD.load(Acquire);
    if at != 0 {
        let restored = state().as_ref().and_then(|s| {
            // SAFETY: hash-checked aligned float owned by this initializer on the startup thread.
            unsafe { restore_world_lod(s, &mut *(at as *mut f32)) }
        });
        if let Some(v) = restored {
            tracing::info!("settings: restored object_detail_distance = {v} after world LOD initialization");
        }
        CHECK_DRAW.store(true, Release);
    }
}

extern "system" fn apply(manager: usize, block: *mut u8, flag: u32) -> u64 {
    let told = state().as_mut().map(|s| {
        let given = chosen(&s.opts).is_some();
        // SAFETY: the engine's settings, which it is about to copy.
        let (said, rate) = unsafe { (applying(s, Block(block)), rate(Block(block))) };
        // (How long a frame takes is the renderer's. The engine counts its time by this field from now on, and not from when the player chose: before
        // the world is there that can be long ago, and with more frames than the field says its time would run too fast.)
        crate::render::frames::limit(rate);
        (said, s.output.filter(|_| !given))
    });
    if let Some((Some(said), output)) = told {
        tracing::info!("settings: the engine's first ones: {said}");
        // (A size it kept itself is not known before.)
        if let (Some((w, h)), Some(&base)) = (output, BASE.get()) {
            // SAFETY: the program of this build, which makes its pictures after this.
            if let Err(why) = unsafe { engine::budget::fit(base, w, h) } {
                tracing::error!("{why}");
            }
        }
    }
    // SAFETY: the engine's function, with its own arguments.
    unsafe {
        let original: extern "system" fn(usize, *mut u8, u32) -> u64 = std::mem::transmute(ORIGINAL.load(Relaxed));
        original(manager, block, flag)
    }
}

/// Something waits for the engine to hear of it.
static CHANGED: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicUsize = AtomicUsize::new(0);
/// So much memory of the card's may be in pictures the engine gave up for the change before when it hears of the next: a change may have it make
/// all of them anew, and there is not room for many sets of them.
const GIVEN_UP: u64 = 512 << 20;
/// When the player last chose something for which the engine makes its pictures anew ([`When::Reset`]).
static PICKED: Mutex<Option<Instant>> = Mutex::new(None);
/// The frame in which such a choice last went to the engine.
static TAKEN: AtomicU64 = AtomicU64::new(0);
/// Who goes through the values of such an option in a menu means the one he stops at. (A pad's or key's repeat takes a tenth of a second for each.)
const SETTLED: Duration = Duration::from_millis(400);
/// So many frames of the engine's come between two such changes: those with the pictures of the first are through by then, and what it gave up is gone.
const APART: u64 = 12;

/// Whether the engine may hear of a choice made so long ago, when it heard of the one before so many frames ago.
fn settled(picked: Option<Duration>, frames: u64) -> bool {
    picked.is_none_or(|ago| ago >= SETTLED && frames >= APART)
}
/// What the option for how far things are drawn changes ([`at_distance`]).
const BY_DISTANCE: [&str; 3] = ["object_detail_distance", "grass_lod", "small_cull_threshold"];

/// Puts what the player changed into a copy of the engine's settings. What it was, for the log.
///
/// # Safety
/// As for [`applying`].
unsafe fn changing(s: &mut State, block: Block) -> String {
    let changed = std::mem::take(&mut s.changed);
    let farther = changed.contains(&"draw_distance");
    let upscaled = upscaled(&s.opts);
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let mut given = Vec::new();
    for o in &s.opts {
        let key = o.def.key;
        let Some(own) = o.own.filter(|_| changed.contains(&key) || (farther && BY_DISTANCE.contains(&key))) else { continue };
        let v = meant_for(o, &s.profiles, upscaled, scale, own, own).unwrap_or(own);
        // SAFETY: by contract.
        unsafe { block.takes(o.def.target, v) };
        if key == "object_detail_distance" {
            s.applied_lod = Some(v as f32);
        }
        given.push(format!("{key} = {}", o.text(v)));
    }
    given.join(", ")
}

/// The engine asks once a frame whether its settings want something done. What the player changed meanwhile goes to it then, the way its own menus
/// would change it: a copy of what is current with the new values in it, given to its function for that. It makes them current when it is time.
extern "system" fn asked(manager: usize) -> u64 {
    engine::finer::frame();
    crate::system::frame();
    if CHECK_DRAW.swap(false, AcqRel) {
        let at = WORLD_LOD.load(Acquire);
        if at != 0 {
            let restored = state().as_ref().and_then(|s| {
                // SAFETY: hash-checked world LOD float in the loaded title image.
                unsafe { restore_world_lod(s, &mut *(at as *mut f32)) }
            });
            if let Some(v) = restored {
                tracing::info!("settings: restored object_detail_distance = {v} on frame check");
            }
        }
    }
    if CHANGED.load(Acquire)
        && crate::render::pictures_given_up() < GIVEN_UP
        && settled(
            PICKED.lock().unwrap_or_else(|e| e.into_inner()).map(|at| at.elapsed()),
            crate::render::frames::now().saturating_sub(TAKEN.load(Relaxed)),
        )
        && let Some(m) = engine::places().ok().and_then(|places| places.settings.as_ref())
    {
        // SAFETY: the engine's keeper of its settings, on the thread that looks after them.
        unsafe { hand_over(manager, m) };
    }
    if let Some(m) = engine::places().ok().and_then(|places| places.settings.as_ref()) {
        // SAFETY: as above.
        unsafe { look(manager, m) };
    }
    // SAFETY: the engine's function, with its own argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(ASKED.load(Relaxed)) };
    original(manager)
}

/// Whether the engine is still at the change before: what is current is not what it was given yet.
///
/// # Safety
/// As for [`hand_over`].
unsafe fn waits(manager: usize, m: &SettingsManager) -> bool {
    // SAFETY: by contract.
    [m.pending_flag_at, m.restart_flag_at].iter().any(|at| unsafe { ((manager + at) as *const u8).read() } != 0)
}

/// # Safety
/// `manager` is the engine's keeper of its settings, as `m` has it, and nobody else is at it.
unsafe fn hand_over(manager: usize, m: &SettingsManager) {
    // SAFETY: by contract.
    if unsafe { waits(manager, m) } {
        // (It is still at the change before: with the next frame, then.)
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    let given = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        CHANGED.store(false, Relaxed);
        if PICKED.lock().unwrap_or_else(|e| e.into_inner()).take().is_some() {
            TAKEN.store(crate::render::frames::now(), Relaxed);
        }
        // SAFETY: as many bytes on both sides; the copy is ours alone.
        unsafe {
            std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE);
            changing(s, Block(block))
        }
    };
    if given.is_empty() {
        return;
    }
    // SAFETY: the function in the keeper's own table; it copies the block.
    let took = unsafe {
        let table = (manager as *const usize).read();
        let take: extern "system" fn(usize, *const u8) -> u8 = std::mem::transmute(((table + m.set_slot) as *const usize).read());
        take(manager, block) & 1 != 0
    };
    tracing::info!("settings: the engine {}: {given}", if took { "changes" } else { "has already" });
}

/// Puts [`applying`] before the engine's own function that makes settings current, and [`asked`] before the one that says whether there are new ones.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; [`load`] was called.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let _ = BASE.set(base);
    let manager = engine::places()?.settings.as_ref().ok_or("the engine: its settings are not in the table for this build")?;
    let f = &manager.apply;
    // SAFETY: by contract; the bytes are compared.
    unsafe {
        let chosen = state().as_ref().and_then(|s| chosen(&s.opts));
        if let Some((shape::Shape { output: (w, h), smaller }, why)) = chosen {
            engine::budget::fit(base, w, h)?;
            engine::shapes::fit(base, w, h)?;
            if engine::budget::wide() {
                engine::wide_interface::install(base)?;
                // (A mod may have its own there. The map works without it.)
                if let Err(why) = engine::map_cursor::install(base, engine::budget::interface_size(w, h)) {
                    tracing::warn!("{why}");
                }
            }
            crate::render::canvas::set_smaller(smaller);
            if let Some((sw, sh)) = smaller {
                tracing::info!("settings: supersampling: the engine makes {w}x{h}, the window is for {sw}x{sh}");
            }
            if let Some(why) = why {
                tracing::warn!("settings: {why}: it is {w}x{h}");
            }
        }
        WORLD_LOD.store(base + manager.world_lod, Release);
        if let Err(e) = leviak_loader::detour(base + manager.lod_init.rva, manager.lod_init.entry, manager.lod_init.rip_relative, lod_init as *const () as usize, &LOD_INIT) {
            tracing::warn!("settings: world LOD initialization hook unavailable at +{:#x}: {e}", manager.lod_init.rva);
        }
        let ours = [(f, apply as *const () as usize, &ORIGINAL), (&manager.needs_update, asked as *const () as usize, &ASKED)];
        for (f, ours, original) in ours {
            leviak_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original).map_err(|e| format!("settings: the engine's at +{:#x}: {e}", f.rva))?;
        }
    }
    engine::cutscene_bars::show(wanted(Target::Ours(Ours::CutsceneBars)) != Some(0.0));
    Ok(())
}

#[cfg(test)]
mod tests {
    use leviak_game::settings::BLOCK_SIZE;

    use super::*;
    use std::os::windows::fs::OpenOptionsExt as _;

    fn opts(text: &str) -> Vec<Opt> {
        let mut all = options(Path::new("settings.ini"), &file::File::parse(text));
        // (Whoever runs the tests may have some of the variables.)
        all.iter_mut().for_each(|o| o.env = None);
        all
    }

    fn opt<'a>(all: &'a mut [Opt], key: &str) -> &'a mut Opt {
        all.iter_mut().find(|o| o.def.key == key).unwrap()
    }

    fn setting(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap()
    }

    #[test]
    fn what_somebody_else_changed_is_named() {
        let mut memory = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = Block(memory.as_mut_ptr().cast());
        let field = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => panic!("{key} is a field"),
        };
        let (shadows, kind) = field("rt_local_shadows");
        let mut s = State {
            path: PathBuf::new(),
            unread: None,
            turned_off: None,
            opts: opts("[picture]\nshadow_soft_shadows = high\n"),
            output: None,
            changed: Vec::new(),
            applied_lod: None,
            profiles: Profiles::default(),
        };
        let soft = opt(&mut s.opts, "shadow_soft_shadows").value().unwrap();
        // SAFETY: a block of our own, as large as the engine's.
        unsafe {
            block.put(shadows, kind, 1.0);
            applying(&mut s, block);
            assert_eq!(otherwise(&s, block), "", "as the engine and the player have it");
            block.put(shadows, kind, 3.0);
            let found = otherwise(&s, block);
            assert!(found.starts_with("rt_local_shadows = ") && !found.contains(','), "{found}");
            let (at, kind) = field("shadow_soft_shadows");
            block.put(at, kind, soft + 1.0);
            assert!(otherwise(&s, block).contains("shadow_soft_shadows = "));
            // The player has just chosen it, and the engine has not heard of it.
            s.changed.push("shadow_soft_shadows");
            assert_eq!(otherwise(&s, block), found);
        }
    }

    #[test]
    fn the_last_good_value_counts_and_the_environment_before_it() {
        let mut all = opts("[picture]\nframe_rate = 30\nframe_rate = 40\nframe_rate = 47\nvignette = OFF\nvignette = typo\nheat_haze = off\nheat_haze = default\nwho = 1\nstray\n");
        assert_eq!(opt(&mut all, "frame_rate").value(), Some(40.0));
        assert_eq!((opt(&mut all, "vignette").value(), opt(&mut all, "heat_haze").value()), (Some(0.0), None));
        let rate = opt(&mut all, "frame_rate");
        rate.env = Some(144.0);
        assert_eq!((rate.value(), rate.text(144.0), rate.text(40.0)), (Some(144.0), "144".into(), "40".into()));
    }

    #[test]
    fn a_variable_may_say_it_in_its_own_words() {
        let all = [
            ("frame_rate", "144", Some(144.0)),
            ("frame_rate", "0", None),
            ("frame_rate", "fast", None),
            ("traffic_density", "75%", Some(0.75)),
            ("traffic_density", "0.5", Some(0.5)),
            ("traffic_density", "9", None),
            ("display_mode", " Windowed ", Some(0.0)),
            ("display_mode", "fullscreen", Some(1.0)),
            ("resolution", "2560x1440", Some(size(2560, 1440))),
            ("resolution", "2560x1441", None),
            ("hdr", "true", Some(1.0)),
            ("upscaler", "off", Some(0.0)),
            ("first_person", "1", Some(1.0)),
            ("exposure", "-0.3", Some(-0.3)),
            ("exposure", "+0.5", Some(0.5)),
            ("exposure", "off", Some(0.0)),
            ("exposure", "3", None),
            ("hud_scale", "75%", Some(0.75)),
            ("hud_scale", "2", None),
            ("hud_placement", "Screen Edges", Some(1.0)),
            ("frame_generation", "1", Some(1.0)),
            ("frame_generation", "4", Some(3.0)),
            ("frame_generation", "6x", Some(5.0)),
            ("frame_generation", "7", None),
            ("draw_distance", "50%", Some(0.5)),
            ("adapter", "#2", Some(2.0)),
            ("adapter", "0", None),
            ("monitor", "#2", Some(2.0)),
            ("monitor", "", None),
            ("pace", "auto", Some(-1.0)),
            ("pace", "8", Some(8.0)),
            ("pause_idle", "90", Some(90.0)),
            ("dsp_gain", "150%", Some(1.5)),
            ("skip_intro", "all", Some(2.0)),
        ];
        for (key, text, want) in all {
            assert_eq!(meant(setting(key), text), want, "{key}={text}");
        }
    }

    /// Else a card that has such memory by NVIDIA's driver alone is refused where the pipelines are made, and every one is made in the game.
    #[test]
    fn who_only_compiles_hears_of_the_cards_memory_and_writes_nothing() {
        let folder = std::env::temp_dir().join(format!("hustler-compiles-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        for (text, on) in [("[picture]\nnvapi_cvv = on\n", true), ("nvapi_cvv = off\n", false), ("nvapi_cvv = on\n", true), ("frame_rate = 60\n", false)] {
            std::fs::write(&path, text).unwrap();
            of_the_card(&path);
            assert_eq!(crate::render::cvv::asked(), on, "{text}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::remove_file(&path).unwrap();
        of_the_card(&path);
        assert!(!path.exists() && !crate::render::cvv::asked());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn the_log_names_what_cannot_be_done_yet() {
        let text = "reflex = on\nhdr = off\ndepth_of_field = off\nvignette = on\naim_vignette = off\nframe_generation = 2x\nframe_generator = dlss\nray_reconstruction = off\nframe_rate = 60\npanel_scale = 100%\n";
        let missing: Vec<_> = opts(text).iter().filter(|o| o.value().is_some() && idle(o.def)).map(|o| o.def.key).collect();
        let mut want: Vec<&str> = vec![];
        want.sort_by_key(|k| SETTINGS.iter().position(|s| s.key == *k));
        assert_eq!(missing, want);
    }

    /// What Darner writes: its names of today and of before, its own values, its other sections.
    #[test]
    fn a_file_of_leviaks_is_read_and_kept() {
        let theirs = "[picture]\nresolution = 2560x1440\ndraw_distance = 70%\nupscaler = dittosr\nframe_generator = mvfg\nframe_generation = 6x\nnvapi_cvv = on\nframe_warp = on\nframe_warp_reach = 2.5°\n\
            [untested]\ntexture_distance_all = 2\n[layer]\npipeline_cache_dir = D:\\a\n[controller]\nbind_a = b\n";
        let mut all = opts(theirs);
        let mut value = |key: &str| opt(&mut all, key).value();
        assert_eq!((value("resolution"), value("draw_distance"), value("texture_distance_all")), (Some(size(2560, 1440)), Some(0.7), Some(2.0)));
        assert_eq!((value("nvapi_cvv"), value("frame_warp"), value("frame_warp_reach")), (Some(1.0), Some(1.0), Some(2.5)));
        assert_eq!((value("upscaler"), value("frame_generator"), value("frame_generation")), (None, None, Some(5.0)));
        let mut before = opts("upscaler = XeSS\nframe_generator = xess\nframe_generation = 2x\n");
        assert_eq!(["upscaler", "frame_generator", "frame_generation"].map(|key| opt(&mut before, key).value()), [Some(3.0), Some(5.0), Some(1.0)]);
        assert_eq!(opt(&mut opts("upscaler = dlss-rr\n"), "upscaler").value(), opt(&mut opts("upscaler = dlss\n"), "upscaler").value());
        assert!(opt(&mut opts("upscaler = DLSS-RR\n"), "upscaler").value().is_some());
        let mut file = file::File::parse(theirs);
        // (Nobody is warned: each key and value is known here, or known to be another's.)
        for e in file.entries() {
            let known = SETTINGS.iter().find(|s| s.key == e.key).map_or(anothers_key(e.key), |s| choice(s, e.value).is_some() || anothers_value(e.key, e.value));
            assert!(known, "{} = {}", e.key, e.value);
        }
        assert_eq!(file.strays().count(), 0);
        file.set("draw_distance", "50%", "picture");
        assert_eq!(file.text(), theirs.replace("70%", "50%"));
        // The names from before.
        let mut all = opts("lod_scale = 2\ndraw_scale = 50%\n");
        assert_eq!((opt(&mut all, "object_detail_distance").value(), opt(&mut all, "draw_distance").value()), (Some(2.0), Some(0.5)));
        assert!(!anothers_key("who") && anothers_key("language"));
    }

    #[test]
    fn a_choice_changes_one_line_of_the_players_file() {
        let folder = std::env::temp_dir().join(format!("hustler-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        // None yet: all of it is written, and reads as nothing set.
        keep(&path, setting("first_person"), "on").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let set: Vec<_> = opts(&text).iter().filter(|o| o.value().is_some()).map(|o| o.def.key).collect();
        assert_eq!(set, ["first_person"]);
        // The player's own, with notes, other line ends and keys nobody here knows.
        let theirs = "; mine\r\n[picture]\r\nhdr = on ; for the TV\r\nsync_interval_of_mine = 1\r\nfirst_person = on\r\n";
        std::fs::write(&path, theirs).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody else wrote it meanwhile: theirs stays.
        assert!(write(&path, Some("what it was"), "ours").is_err());
        assert!(write(&path, None, "ours").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Written with an editor that takes two bytes for a letter: read all the same, and written the usual way.
        let wide = |text: &str| [vec![0xFF, 0xFE], text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
        std::fs::write(&path, wide(theirs)).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody has it for himself for a moment.
        let held = std::fs::File::options().read(true).share_mode(0).open(&path).unwrap();
        assert!(std::fs::read(&path).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            keep(&path, setting("first_person"), "on").unwrap();
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing is left over");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_engines_settings_get_the_players_and_keep_the_rest() {
        let mut block = vec![0u8; BLOCK_SIZE];
        let b = Block(block.as_mut_ptr());
        let field = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => panic!("{key} is no field"),
        };
        let (rate, lod, grass, small) = (field("frame_rate"), field("object_detail_distance"), field("grass_lod"), field("small_cull_threshold"));
        let Target::OutputSize { width_at, height_at } = setting("resolution").target else { panic!() };
        // SAFETY: a block of this test's.
        unsafe {
            let fill = || {
                b.put(rate.0, rate.1, 30.0);
                b.put(lod.0, lod.1, 1.0);
                b.put(grass.0, grass.1, 0.5);
                b.put(small.0, small.1, 0.0);
                b.put(width_at, Kind::U32, 1920.0);
                b.put(height_at, Kind::U32, 1200.0);
                b.put(0x638, Kind::Bool, 0.0);
            };
            fill();
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("frame_rate = 60\ngrass_lod = default\n"), output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
            opt(&mut s.opts, "draw_distance").env = Some(0.5);
            let said = applying(&mut s, b).unwrap();
            assert!(said.contains("frame_rate = 60 (it had 30)") && said.contains("the picture is 1920x1080"), "{said}");
            let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-5, "{a} {b}");
            near(b.get(rate.0, rate.1), 60.0);
            assert_eq!(super::rate(b), Some(60));
            near(b.get(lod.0, lod.1), 0.5);
            near(b.get(grass.0, grass.1), 0.25);
            near(b.get(small.0, small.1), 1.25);
            // The size the engine does not have, and nobody chose, became one it has, and the interface has its own picture.
            assert_eq!((b.get(width_at, Kind::U32), b.get(height_at, Kind::U32)), (1920.0, 1080.0));
            assert_eq!([0x638, 0x63C, 0x640].map(|at| b.get(at, if at == 0x638 { Kind::Bool } else { Kind::U32 })), [1.0, 3840.0, 2160.0]);
            // Again: the same comes out of it, and nothing is said.
            fill();
            assert_eq!(applying(&mut s, b), None);
            near(b.get(lod.0, lod.1), 0.5);
            assert_eq!(b.get(height_at, Kind::U32), 1080.0);
            super::interface(b, (5120, 1440));
            assert_eq!([0x638, 0x63C, 0x640].map(|at| b.get(at, if at == 0x638 { Kind::Bool } else { Kind::U32 })), [1.0, 7680.0, 2160.0]);
            // As large as the interface's picture: it needs none.
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts(""), output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
            b.put(width_at, Kind::U32, 3840.0);
            b.put(height_at, Kind::U32, 2160.0);
            assert!(applying(&mut s, b).unwrap().ends_with("the picture is 3840x2160"));
            assert_eq!(b.get(0x638, Kind::Bool), 0.0);
        }
        // One the player chose stays; another shape and a larger picture come out of the options together.
        let of = |text: &str| chosen(&opts(text)).map(|(shape, _)| (shape.output, shape.smaller));
        assert_eq!(of("resolution = 3440x1440\n"), Some(((3440, 1440), None)));
        if std::env::var_os("LEVIAK_CONSOLE").is_none() {
            assert_eq!(of("resolution = 2560x1440\naspect_ratio = 21:9\n"), Some(((3440, 1440), None)));
            assert_eq!(of("aspect_ratio = 21:9\n"), Some(((3440, 1440), None)), "a shape counts without a size, too");
            assert_eq!((of(""), of("aspect_ratio = 16:9\n")), (None, None), "the engine's own");
            // By itself the picture has the shape of the screen it covers.
            let on = |text: &str, screen| chosen_on(&opts(text), Some(screen)).map(|(shape, _)| shape.output);
            assert_eq!([on("", (3440, 1440)), on("resolution = 2560x1440\n", (5120, 1440))], [Some((3440, 1440)), Some((5120, 1440))]);
            assert_eq!([on("", (2560, 1440)), on("display_mode = windowed\n", (3440, 1440)), on("aspect_ratio = 16:9\n", (3440, 1440))], [None; 3]);
            assert_eq!(of("resolution = 2560x1440\nsupersampling = 1.5\n"), Some(((3840, 2160), Some((2560, 1440)))));
        }
    }

    #[test]
    fn the_engine_keeps_counting_its_pictures_under_dlss_and_fsr() {
        let Target::Field { at, kind } = setting("taa").target else { panic!() };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let b = Block(bytes.as_mut_ptr());
        for (text, has) in [
            ("taa = 0\n", 2.0),
            ("taa = 0\nupscaler = dlss\n", 2.0),
            ("taa = 0\nupscaler = fsr\n", 2.0),
            ("taa = 0\nupscaler = off\n", 0.0),
            ("taa = 1\nupscaler = dlss\n", 1.0),
            ("upscaler = off\n", 2.0),
        ] {
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts(text), output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
            opt(&mut s.opts, "upscaler").env = None;
            // SAFETY: a block of this test's.
            unsafe {
                b.put(at, kind, 2.0);
                let said = applying(&mut s, b).unwrap();
                assert_eq!(b.get(at, kind), has, "{text}");
                assert_eq!(said.contains("taa stays 2 (0 is only for the engine's own upscaler)"), text.starts_with("taa = 0") && has == 2.0, "{said}");
                // (And what it kept is not somebody else's doing.)
                assert!(!super::otherwise(&s, b).contains("taa"), "{text}");
                // Another upscaler while the game runs: the same comes out of it.
                let off = has == 0.0;
                let o = opt(&mut s.opts, "upscaler");
                o.pick = choice(o.def, if off { "dlss" } else { "off" }).unwrap();
                s.changed.push("taa");
                changing(&mut s, b);
                let then = if !text.starts_with("taa") { 2.0 } else if text.starts_with("taa = 1") { 1.0 } else if off { 2.0 } else { 0.0 };
                assert_eq!(b.get(at, kind), then, "{text} and the other upscaler");
            }
        }
    }

    #[test]
    fn a_change_goes_into_a_copy_of_what_the_engine_has() {
        let at = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => unreachable!(),
        };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        // SAFETY: this test's own.
        let get = |key: &str| unsafe { block.get(at(key).0, at(key).1) };
        let put = |key: &str, v| unsafe { block.put(at(key).0, at(key).1, v) };
        put("frame_rate", 30.0);
        put("object_detail_distance", 1.0);
        put("small_cull_threshold", 1.0);
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("frame_rate = 60\n"), output: Some((2560, 1440)), changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
        // SAFETY: as above.
        let turn = |s: &mut State| unsafe { changing(s, block) };
        // (What the engine had by itself is known from its first settings.)
        for o in &mut s.opts {
            // SAFETY: as above.
            o.own = unsafe { block.has(o.def.target) };
        }
        assert_eq!(turn(&mut s), "");
        let pick = |s: &mut State, key: &'static str, text: &str| {
            let o = s.opts.iter_mut().find(|o| o.def.key == key).unwrap();
            o.pick = choice(o.def, text).unwrap();
            s.changed.push(key);
        };
        pick(&mut s, "frame_rate", "default");
        assert_eq!((turn(&mut s).as_str(), get("frame_rate")), ("frame_rate = 30", 30.0));
        // (Nothing chosen is a limit too: the engine's own.)
        // SAFETY: as above.
        assert_eq!(unsafe { rate(block) }, Some(30));
        // How far things are drawn is three fields, except what the player has set by itself.
        pick(&mut s, "draw_distance", "50%");
        pick(&mut s, "small_cull_threshold", "4");
        turn(&mut s);
        assert_eq!((get("object_detail_distance"), get("small_cull_threshold"), get("grass_lod")), (0.5, 4.0, 0.0));
        pick(&mut s, "draw_distance", "default");
        pick(&mut s, "small_cull_threshold", "default");
        turn(&mut s);
        assert_eq!((get("object_detail_distance"), get("small_cull_threshold")), (1.0, 1.0));
        assert!(s.changed.is_empty());
    }

    #[test]
    fn the_engine_makes_its_pictures_anew_for_the_value_the_player_stops_at() {
        let ms = |n| Some(Duration::from_millis(n));
        // What needs no new pictures goes at once, whatever was before.
        assert!(settled(None, 0));
        // The next value comes soon after; or the frames of the change before are still on their way.
        assert!(!settled(ms(100), 1000) && !settled(ms(5000), 3));
        assert!(settled(ms(400), APART));
        assert!(matches!(setting("global_illumination_quality").when, When::Reset));
    }

    #[test]
    fn a_model_is_a_letter_or_its_number() {
        let of = |key: &str| SETTINGS.iter().find(|d| d.key == key).unwrap();
        for key in ["dlss_preset", "rr_preset"] {
            assert_eq!(["E", " e ", "5", "0", "16", "p", "off"].map(|t| meant(of(key), t)), [Some(5.0), Some(5.0), Some(5.0), Some(0.0), None, None, None]);
        }
        // Each choice's word is the letter of its number.
        assert!(["dlss_preset", "rr_preset"].iter().flat_map(|k| of(k).choices.iter().map(move |c| (k, c))).all(|(k, c)| meant(of(k), c.text) == Some(c.value)));
    }

    #[test]
    fn the_start_after_a_lost_card_is_watched_and_then_no_more() {
        let at = std::env::temp_dir().join(format!("hustler-watch-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let path = at.join("settings.ini");
        assert!(!watched_start(&path));
        for left in ["1", "3"] {
            std::fs::write(watch(&path), left).unwrap();
            assert_eq!([(); 3].map(|_| watched_start(&path)), [true, false, false]);
            assert!(!watch(&path).exists());
        }
        std::fs::write(watch(&path), "what").unwrap();
        assert!(!watched_start(&path));
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn what_the_card_was_lost_with_is_off_at_the_next_start_and_only_then() {
        let at = std::env::temp_dir().join(format!("hustler-lost-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let path = at.join("settings.ini");
        std::fs::write(&path, "neural_rendering = on\nvignette = on\n").unwrap();
        let start = || {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut opts = options(&path, &file::File::parse(&text));
            let off = without_what_lost_the_card(&path, &mut opts);
            (off.map(|(key, _)| key), opts.iter().find(|o| o.def.key == "neural_rendering").unwrap().value())
        };
        assert_eq!(start(), (None, Some(1.0)));
        std::fs::write(loss(&path), "neural_rendering").unwrap();
        assert_eq!(start(), (Some(vec!["neural_rendering"]), Some(0.0)));
        // The file has it, and the player may turn it on again.
        assert_eq!(start(), (None, Some(0.0)));
        keep(&path, SETTINGS.iter().find(|d| d.key == "neural_rendering").unwrap(), "on").unwrap();
        assert_eq!(start(), (None, Some(1.0)));
        assert!(std::fs::read_to_string(&path).unwrap().contains("vignette = on"));
        // One without an "off" goes back to its default; at its default it stays, and nothing is said.
        std::fs::write(&path, "rt_local_shadows = ultra\nvignette = on\n").unwrap();
        let start = || {
            std::fs::write(loss(&path), "rt_local_shadows").unwrap();
            let mut opts = options(&path, &file::File::parse(&std::fs::read_to_string(&path).unwrap()));
            let off = without_what_lost_the_card(&path, &mut opts);
            (off, opts.iter().find(|o| o.def.key == "rt_local_shadows").unwrap().value())
        };
        let (off, value) = start();
        assert!(off.is_some_and(|(keys, said)| keys == ["rt_local_shadows"] && said.contains("back at its default")) && value.is_none());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("rt_local_shadows = default") && text.contains("vignette = on"), "{text}");
        assert_eq!(start(), (None, None));
        // Several may be why: all of the first row with one that is raised, and those of the rows behind it stay.
        let rows = ["rt_local_shadows rt_directional_shadows", "shadow_soft_shadows shadow_alpha_tinted_shadows"].join("\n");
        let start = |settings: &str| {
            std::fs::write(&path, settings).unwrap();
            std::fs::write(loss(&path), &rows).unwrap();
            let mut opts = options(&path, &file::File::parse(settings));
            let off = without_what_lost_the_card(&path, &mut opts).map(|(keys, _)| keys);
            (off, std::fs::read_to_string(&path).unwrap())
        };
        let (off, text) = start("rt_directional_shadows = medium\nrt_local_shadows = high\nshadow_soft_shadows = high\n");
        assert_eq!(off.map(|mut keys| { keys.sort(); keys }), Some(vec!["rt_directional_shadows", "rt_local_shadows"]));
        assert!(text.contains("rt_directional_shadows = default") && text.contains("rt_local_shadows = default") && text.contains("shadow_soft_shadows = high"), "{text}");
        // A mode that raises them goes back to the title's own, and not all ray tracing off.
        let (off, text) = start("rt_preset = max\nshadow_soft_shadows = high\n");
        assert_eq!(off, Some(vec!["rt_preset"]));
        assert!(text.contains("rt_preset = default") && text.contains("shadow_soft_shadows = high"), "{text}");
        let (off, text) = start("shadow_soft_shadows = high\nrt_local_shadows = default\nshadow_alpha_tinted_shadows = on\n");
        assert_eq!(off.map(|mut keys| { keys.sort(); keys }), Some(vec!["shadow_alpha_tinted_shadows", "shadow_soft_shadows"]));
        assert!(text.contains("shadow_soft_shadows = default") && text.contains("shadow_alpha_tinted_shadows = off"), "{text}");
        assert_eq!(start("vignette = on\n").0, None);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_menu_has_only_what_does_something() {
        let hidden: Vec<_> = SETTINGS.iter().filter(|d| idle(d)).map(|d| d.key).collect();
        let something = ["dark_edges", "reflex", "hdr", "ray_reconstruction", "neural_rendering", "neural_rendering_scale", "frame_generation", "frame_generator", "sync_interval", "scaling_mode", "pace"];
        assert!(something.iter().all(|key| !hidden.contains(key)), "{hidden:?}");
        assert!(choose("no such thing", None).is_err());
        assert!(in_vain(Target::HudPlacement, (2560, 1440)) && !in_vain(Target::HudPlacement, (3440, 1440)));
        assert!(in_vain(Target::HudScale, (3840, 2160)) && !in_vain(Target::HudScale, (2560, 1440)));
    }

    #[test]
    fn the_profiles_go_only_where_the_player_left_the_row_and_are_never_written() {
        let field = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => panic!("{key} is no field"),
        };
        let text = "[picture]\nimage_preset = highest\nrt_preset = lite\nupscaler_sharpening = default\n[untested]\nlighting_quality = low\n";
        let mut memory = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = Block(memory.as_mut_ptr().cast());
        let mut all = opts(text);
        let profiles = start_profiles(&mut all, Some(("AMD Radeon RX 9060 XT", 16 << 30)));
        assert_eq!(opt(&mut all, "upscaler_mode").value(), Some(0.77));
        assert_eq!(opt(&mut all, "lighting_quality").value(), Some(0.0), "the player's");
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: all, output: None, changed: Vec::new(), applied_lod: None, profiles };
        let get = |key: &str| {
            let (at, kind) = field(key);
            // SAFETY: a block of this test's.
            unsafe { block.get(at, kind) }
        };
        let title = [("lighting_quality", 1.0), ("global_illumination_quality", 1.0), ("water_quality", 3.0), ("bvh_quality", 2.0), ("rt_directional_shadows", 0.0)];
        // SAFETY: as above.
        unsafe {
            for (key, v) in title {
                let (at, kind) = field(key);
                block.put(at, kind, v);
            }
            applying(&mut s, block);
            assert_eq!(title.map(|(key, _)| get(key)), [0.0, 0.0, 3.0, 1.0, 0.0]);
            assert_eq!(otherwise(&s, block), "");
            // The player picks a value, and takes it back: what the preset made of the title's own returns.
            for (text, want) in [("high", 2.0), ("default", 0.0)] {
                let o = opt(&mut s.opts, "global_illumination_quality");
                o.pick = choice(o.def, text).unwrap();
                s.changed.push("global_illumination_quality");
                changing(&mut s, block);
                assert_eq!(get("global_illumination_quality"), want, "{text}");
            }
        }
        // Nothing of it goes into the file: only picks are written.
        assert!(s.opts.iter().filter(|o| o.preset.is_some()).all(|o| o.pick.is_none()));
        // Without the preset the row is at its own default again.
        let mut off = opts("[picture]\nimage_preset = off\n");
        start_profiles(&mut off, None);
        assert_eq!(opt(&mut off, "upscaler_mode").value(), None);
        // The player's own value of an option of ours stays.
        let mut his = opts("[picture]\nimage_preset = clarity\nvignette = on\n");
        start_profiles(&mut his, None);
        assert_eq!((opt(&mut his, "vignette").value(), opt(&mut his, "heat_haze").value()), (Some(1.0), Some(0.0)));
    }
    /// The most that F10 offers of textures and detail is what the engine's settings have then, and each of the values before it.
    #[test]
    fn the_most_of_textures_and_detail_reaches_the_engine() {
        let rows = [
            ("texture_distance_all", 4.0),
            ("texture_distance_distant", 8.0),
            ("texture_distance_far_4", 128.0),
            ("texture_streaming_quality", 3.0),
            ("texture_upgrades_a_frame", 40.0),
            ("vehicle_texture_limit", 3.0),
            ("people_texture_limit", 3.0),
            ("people_props_texture_limit", 3.0),
            ("weapon_texture_limit", 3.0),
            ("object_detail_distance", 4.0),
            ("grass_lod", 4.0),
            ("tree_quality", 3.0),
            ("imposter_quality", 3.0),
        ];
        let mut memory = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = Block(memory.as_mut_ptr().cast());
        for (key, most) in rows {
            let of = setting(key);
            assert_eq!(of.choices.iter().map(|c| c.value).fold(f64::MIN, f64::max), most, "{key}");
            for c in of.choices {
                let opts = opts(&format!("{key} = {}\n", c.text));
                let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts, output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
                // SAFETY: a block of this test's.
                let has = unsafe {
                    applying(&mut s, block);
                    block.has(of.target)
                };
                assert_eq!(has, Some(c.value), "{key} = {}", c.text);
            }
        }
        // The rows of our own say how far they go themselves.
        assert_eq!(f64::from(engine::car_detail::MOST), 1.5);
        let part = |key: &str, text: &str| meant(setting(key), text);
        assert_eq!((part("draw_distance", "150%"), part("crowd_density", "150%"), part("crowd_density", "160%")), (Some(1.5), Some(1.5), None));
    }

    #[test]
    fn the_texture_profile_goes_to_the_engine() {
        let _one = engine::texture_profile::ONE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        for (text, on) in [("extreme", true), ("off", false), ("high", true), ("default", false)] {
            let mut all = opts(&format!("texture_profile = {text}\n"));
            tell(opt(&mut all, "texture_profile"));
            assert_eq!(engine::texture_profile::on(), on, "{text}");
        }
    }

    /// Each ray-tracing mode reaches the title's block and our own switches with values of its own, and a row by hand goes before it.
    #[test]
    fn ray_tracing_modes_reach_the_engine_and_a_hand_goes_first() {
        let rows = ["rt_directional_shadows", "rt_local_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows", "bvh_quality", "reflection_quality", "global_illumination_quality"];
        let title = [0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 1.0];
        let run = |text: &str| {
            let mut memory = vec![0u128; BLOCK_SIZE.div_ceil(16)];
            let block = Block(memory.as_mut_ptr().cast());
            let mut all = opts(text);
            let profiles = start_profiles(&mut all, None);
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: all, output: None, changed: Vec::new(), applied_lod: None, profiles };
            // SAFETY: a block of this test's; the fields are the table's.
            let has = unsafe {
                rows.iter().zip(title).for_each(|(key, v)| block.takes(setting(key).target, v));
                applying(&mut s, block);
                rows.map(|key| block.has(setting(key).target).unwrap())
            };
            let rays = opt(&mut s.opts, "ray_tracing").value();
            (has, rays, by_hand(&s.opts))
        };
        let modes = ["off", "lite", "full", "high", "max"].map(|mode| run(&format!("rt_preset = {mode}\n")));
        for (i, a) in modes.iter().enumerate() {
            assert!(!a.2, "{i}: nothing by hand");
            assert!(modes[..i].iter().all(|b| b.0 != a.0 || b.1 != a.1), "{i}: {a:?}");
        }
        assert_eq!(modes[2].0, title);
        assert_eq!((modes[0].1, modes[4].1), (Some(0.0), None));
        // By hand: that value, and the menu knows.
        let his = run("rt_preset = max\nbvh_quality = low\n");
        assert_eq!((his.0[4], his.0[0], his.2), (0.0, 2.0, true));
        let his = run("rt_preset = off\nray_tracing = hardware\n");
        assert_eq!((his.1, his.2), (Some(1.0), true));
        // What the first start's file says is what the mode has anyway.
        assert!(!run("ray_tracing = hardware\n").2 && !run("rt_preset = high\nray_tracing = software\nbvh_quality = ultra\n").2);
    }

    #[test]
    fn world_lod_restores_saved_draw_distance_and_tracks_live_edits() {
        let mut raw = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = Block(raw.as_mut_ptr().cast());
        let lod_target = setting("object_detail_distance").target;
        // SAFETY: `raw` is a full-sized aligned settings block.
        unsafe { block.takes(lod_target, 1.0) };

        // 1. Default draw_distance leaves world_lod untouched.
        let mut s_def = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("draw_distance = default\n"), output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
        // SAFETY: as above.
        unsafe { applying(&mut s_def, block) };
        let mut world = 1.0f32;
        assert_eq!(restore_world_lod(&s_def, &mut world), None);
        assert_eq!(world, 1.0);

        // 2. Saved draw_distance = 60% restores world_lod when reset to 1.0 by world LOD init.
        // SAFETY: as above.
        unsafe { block.takes(lod_target, 1.0) };
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("draw_distance = 60%\n"), output: None, changed: Vec::new(), applied_lod: None, profiles: Profiles::default() };
        // SAFETY: as above.
        unsafe { applying(&mut s, block) };
        assert_eq!(s.applied_lod, Some(0.6));
        world = 1.0;
        assert_eq!(restore_world_lod(&s, &mut world), Some(0.6));
        assert_eq!(world, 0.6);
        // Second call when already restored (not 1.0) is a no-op.
        assert_eq!(restore_world_lod(&s, &mut world), None);

        // 3. Sequence: live F1 edit to 80% updates applied_lod; releasing to default stops overriding.
        let pick_80 = choice(setting("draw_distance"), "80%").unwrap();
        opt(&mut s.opts, "draw_distance").pick = pick_80;
        s.changed.push("draw_distance");
        // SAFETY: as above.
        unsafe { changing(&mut s, block) };
        assert_eq!(s.applied_lod, Some(0.8));
        world = 1.0;
        assert_eq!(restore_world_lod(&s, &mut world), Some(0.8));
        assert_eq!(world, 0.8);

        opt(&mut s.opts, "draw_distance").pick = None;
        s.changed.push("draw_distance");
        // SAFETY: as above.
        unsafe { changing(&mut s, block) };
        world = 1.0;
        assert_eq!(restore_world_lod(&s, &mut world), None);
        assert_eq!(world, 1.0);
    }
}
