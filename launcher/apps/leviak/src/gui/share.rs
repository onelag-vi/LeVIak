//! A session's result for the player to show others: the card on screen, the text it copies and the picture it saves.
//! Only what the card shows is in either, and the launcher sends none of it anywhere.

use std::path::PathBuf;

use leviak_gui::lang::{tr, tr_fill};
use leviak_gui::slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};
use leviak_gui::{SharedFact, SharedResult, brand};

use super::view::{self, s, t};
use super::engine_pages::capital;
use super::{App, spoken};
use crate::engine::machine::{self, Machine};
use crate::engine::schema::Schema;
use crate::engine::sessions::{self, Session};
use crate::engine;
use crate::run::clock;

/// A session's setting as it was written, and as the launcher calls it; none where it is not known.
struct Setting(String, String);

impl Setting {
    fn of(session: &Session, schema: Option<&Schema>, key: &str) -> Option<Self> {
        let value = &session.setup.iter().find(|(own, _)| own == key)?.1;
        Some(Self(value.clone(), schema?.word(key, value)?))
    }

    fn is(&self, value: &str) -> bool {
        self.0 == value
    }
}

/// The parts that are there, one after the other.
fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// `session` as its card shows it and its text tells it.
fn result(session: &Session, schema: Option<&Schema>) -> SharedResult {
    let setting = |key: &str| Setting::of(session, schema, key);
    let Machine { card, card_memory, driver, processor, memory, system } = &session.pc;
    let gigabytes = |size: u32| (size > 0).then(|| format!("{size} GB"));

    let level = some(&session.level).map(|level| tr(&level));
    let rays = setting("rt_preset").map(|rays| match rays.is("off") {
        true => tr("no ray tracing"),
        false => tr_fill("{0} ray tracing", &[&rays.1.to_lowercase()]),
    });
    // What makes a run lighter than the level says.
    let small = session.setup.iter().any(|(key, value)| key == "console" && value == "series-s").then(|| tr("Series S"));
    let fast = setting("fps_mode").filter(|mode| !mode.is("off") && !mode.is("default")).map(|mode| tr_fill("FPS mode: {0}", &[&mode.1.to_lowercase()]));
    let size = session.setup.iter().find(|(key, value)| key == "resolution" && value != "default").map(|(_, size)| size.clone());
    let upscaler = setting("upscaler").filter(|upscaler| !upscaler.is("off")).map(|upscaler| match setting("upscaler_mode") {
        Some(mode) => format!("{} {}", upscaler.1, mode.1.to_lowercase()),
        None => upscaler.1,
    });
    let frames = setting("frame_generation").map(|frames| (!frames.is("off")).then_some(frames.1));

    let fact = |name: &str, value: String| (!value.is_empty()).then(|| SharedFact { name: t(name), value: s(value) });
    let facts = [
        fact("Graphics card", joined([some(card), gigabytes(*card_memory)])),
        fact("Quality", capital(&joined([level.clone(), small.clone(), rays.clone(), fast.clone()]))),
        fact("Processor", processor.clone()),
        fact("Resolution", joined([size.clone(), upscaler.clone()])),
        fact("Memory", gigabytes(*memory).unwrap_or_default()),
        fact("Frame generation", match &frames {
            Some(Some(times)) => tr_fill("{0}, not counted in the FPS", &[times]),
            Some(None) => tr("Not used"),
            None => String::new(),
        }),
        fact("Driver", driver.clone()),
        fact("System", system.clone()),
    ];

    let title = if session.version.is_empty() { brand::NAME.to_owned() } else { format!("{} v{}", brand::NAME, session.version) };
    let length = spoken(&crate::playtime::total((session.minutes * 60.0) as u64));
    let (fps, low) = (format!("{:.0}", session.fps), session.low.map(|low| format!("{low:.0}")));
    let stutters = match session.long {
        0 => tr_fill("no stutters in {0}", &[&length]),
        1 => tr_fill("1 stutter in {0}", &[&length]),
        many => tr_fill("{0} stutters in {1}", &[&many.to_string(), &length]),
    };
    let generated = frames.map(|frames| frames.map_or_else(|| tr("no generated frames"), |times| tr_fill("{0} generated frames", &[&times])));
    let line = |name: &str, told: String| (!told.is_empty()).then(|| format!("**{}:** {told}", tr(name)));
    let text = [
        Some(format!("**{title} · {}**", tr("my result"))),
        Some(joined([Some(format!("**{fps} FPS**")), low.as_ref().map(|low| tr_fill("{0} in slow moments", &[low])), Some(stutters)])),
        line(
            "PC",
            joined([
                some(&[Some(machine::short(card).to_owned()), gigabytes(*card_memory)].into_iter().flatten().collect::<Vec<_>>().join(" ")),
                some(machine::short(processor)),
                gigabytes(*memory).map(|size| tr_fill("{0} of memory", &[&size])),
            ]),
        ),
        line("Title", capital(&joined([level, small, size, upscaler, rays, fast, generated]))),
        line("System", joined([some(system), some(driver).map(|driver| tr_fill("driver {0}", &[&driver]))])),
    ];

    SharedResult {
        title: s(title),
        when: s(format!("{} · {}", clock::day(session.started), tr_fill("{0} of play", &[&length]))),
        fps: s(fps),
        low: s(low.unwrap_or_else(|| "–".to_owned())),
        stutters: s(session.long.to_string()),
        facts: view::model(facts.into_iter().flatten().collect()),
        text: s(text.into_iter().flatten().collect::<Vec<_>>().join("\n")),
    }
}

/// The part of `window` from `left` and `top`, `width` by `height` pixels of it.
fn cut(window: &SharedPixelBuffer<Rgba8Pixel>, (left, top, width, height): (u32, u32, u32, u32)) -> Option<image::RgbImage> {
    let (right, bottom) = (left.checked_add(width)?, top.checked_add(height)?);
    if width == 0 || height == 0 || right > window.width() || bottom > window.height() {
        return None;
    }
    let pixels = window.as_slice();
    Some(image::RgbImage::from_fn(width, height, |x, y| {
        let pixel = pixels[((top + y) * window.width() + left + x) as usize];
        image::Rgb([pixel.r, pixel.g, pixel.b])
    }))
}

fn with_ending(file: PathBuf) -> PathBuf {
    if file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("png")) { file } else { PathBuf::from(format!("{}.png", file.display())) }
}

impl App {
    /// Shows the session at `index` of those kept, the newest first, as others would see it.
    pub(super) fn share_result(&self, index: usize) {
        let Some(mut session) = sessions::history().into_iter().nth(index) else { return };
        if session.pc == Machine::default() {
            self.recall(&mut session);
        }
        let shown = self.engine();
        shown.set_shared(result(&session, engine::current().and_then(|engine| engine.schema())));
        shown.set_shared_file(s(format!("{}-{}.png", brand::NAME, &clock::iso(session.started)[..10])));
        shown.set_share_note(s(""));
        shown.set_share_failed(false);
        shown.set_share_open(true);
    }

    /// What `session` was kept without, as an older launcher kept it: the last run's log is still there.
    fn recall(&self, session: &mut Session) {
        let state = self.state.borrow();
        let last = state.snapshot.as_ref().and_then(|snapshot| snapshot.loaded.as_ref().ok()?.last.as_ref());
        let Some(last) = last.filter(|last| last.started == clock::iso(session.started)) else { return };
        session.pc = Machine::of(&last.log).unwrap_or_default();
        let version = last.engine.rsplit(' ').next().unwrap_or_default();
        if version.starts_with(|first: char| first.is_ascii_digit()) {
            session.version = version.to_owned();
        }
    }

    /// Saves the card, which lies at `place` of the window, where the player says.
    pub(super) fn save_result(&self, place: (f32, f32, f32, f32)) {
        let shown = self.engine();
        let Some(file) = leviak_gui::pick_picture(&tr("Save picture"), &shown.get_shared_file()) else { return };
        let (note, failed) = match self.picture(place).and_then(|picture| picture.save(with_ending(file)).map_err(|why| why.to_string())) {
            Ok(()) => (tr("Picture saved."), false),
            Err(why) => (why, true),
        };
        shown.set_share_note(s(note));
        shown.set_share_failed(failed);
    }

    /// What the window shows at `place`: left, top, width and height in the window's own units.
    pub(super) fn picture(&self, (left, top, width, height): (f32, f32, f32, f32)) -> Result<image::RgbImage, String> {
        let window = self.ui.window();
        let scale = window.scale_factor();
        let [left, top, width, height] = [left, top, width, height].map(|length| (length * scale).round() as u32);
        let whole = window.take_snapshot().map_err(|why| why.to_string())?;
        cut(&whole, (left, top, width, height)).ok_or_else(|| tr("The picture could not be taken."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played() -> Session {
        let setup = [("console", "series-x"), ("resolution", "3840x2160"), ("upscaler", "fsr"), ("upscaler_mode", "balanced"), ("frame_generation", "2x"), ("rt_preset", "full"), ("fps_mode", "off")];
        Session {
            started: 1_798_763_425,
            profile: Some("somebody".into()),
            minutes: 142.0,
            fps: 40.8,
            low: Some(34.3),
            long: 30,
            setup: setup.map(|(key, value)| (key.to_owned(), value.to_owned())).to_vec(),
            version: "0.2.3".into(),
            level: "Ultra".into(),
            pc: Machine {
                card: "AMD Radeon RX 9070 XT".into(),
                card_memory: 16,
                driver: "32.0.32031.5009".into(),
                processor: "AMD Ryzen 7 5800X".into(),
                memory: 32,
                system: "Windows 11".into(),
            },
        }
    }

    fn facts(shared: &SharedResult) -> Vec<(String, String)> {
        use leviak_gui::slint::Model;
        shared.facts.iter().map(|fact| (fact.name.to_string(), fact.value.to_string())).collect()
    }

    /// The engine's settings, where its source is beside this one's.
    fn schema() -> Option<Schema> {
        Schema::read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../engine/deluxe/scripts/settings.schema.json")).ok()
    }

    #[test]
    fn the_text_tells_the_run_the_pc_and_the_settings() {
        let Some(schema) = schema() else { return };
        let shared = result(&played(), Some(&schema));
        assert_eq!(
            shared.text.as_str(),
            "**LeVIak v0.2.3 · my result**\n\
             **41 FPS** · 34 in slow moments · 30 stutters in 2.4 hours\n\
             **PC:** Radeon RX 9070 XT 16 GB · Ryzen 7 5800X · 32 GB of memory\n\
             **Title:** Ultra · 3840x2160 · FSR balanced · normal ray tracing · 2x generated frames\n\
             **System:** Windows 11 · driver 32.0.32031.5009"
        );
        assert!(!shared.text.contains("somebody"));
        let facts = facts(&shared);
        assert_eq!(facts.len(), 8);
        assert_eq!(facts[1], ("Quality".to_owned(), "Ultra · normal ray tracing".to_owned()));
        assert_eq!(facts[5].1, "2x, not counted in the FPS");
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        let old = Session { version: String::new(), level: String::new(), pc: Machine::default(), long: 1, low: None, ..played() };
        let shared = result(&old, None);
        assert_eq!(shared.text.as_str(), "**LeVIak · my result**\n**41 FPS** · 1 stutter in 2.4 hours\n**Title:** 3840x2160");
        assert_eq!((shared.low.as_str(), facts(&shared)), ("–", vec![("Resolution".to_owned(), "3840x2160".to_owned())]));
    }

    #[test]
    fn a_lighter_console_and_the_fps_mode_are_told() {
        let Some(schema) = schema() else { return };
        let mut light = played();
        for (key, value) in &mut light.setup {
            match key.as_str() {
                "console" => *value = "series-s".into(),
                "fps_mode" => *value = "max".into(),
                "rt_preset" | "frame_generation" => *value = "off".into(),
                _ => {}
            }
        }
        let shared = result(&light, Some(&schema));
        assert!(shared.text.contains("**Title:** Ultra · Series S · 3840x2160 · FSR balanced · no ray tracing · FPS mode: max · no generated frames"), "{}", shared.text);
        assert_eq!(facts(&shared)[5].1, "Not used");
    }

    #[test]
    fn the_picture_is_the_card_alone() {
        let mut window = SharedPixelBuffer::<Rgba8Pixel>::new(8, 6);
        for (at, pixel) in window.make_mut_slice().iter_mut().enumerate() {
            *pixel = Rgba8Pixel { r: (at % 8) as u8, g: (at / 8) as u8, b: 9, a: 255 };
        }
        let card = cut(&window, (2, 1, 4, 3)).unwrap();
        assert_eq!((card.dimensions(), card.get_pixel(0, 0).0, card.get_pixel(3, 2).0), ((4, 3), [2, 1, 9], [5, 3, 9]));
        assert!(cut(&window, (6, 1, 4, 3)).is_none() && cut(&window, (0, 0, 0, 3)).is_none());
        assert_eq!(with_ending("a.b".into()), PathBuf::from("a.b.png"));
        assert_eq!(with_ending("a.PNG".into()), PathBuf::from("a.PNG"));
    }
}
