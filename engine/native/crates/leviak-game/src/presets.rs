//! LeVIak's three profiles over the options the player leaves at default: the image preset (`image_preset`), the ray-tracing preset
//! (`rt_preset`) and FPS mode (`fps_mode`). Values and priorities are those of LeVIak 3.2 (`leviak-game`: `settings.rs`, `highest.rs`,
//! `preset_ps5.rs`), under this engine's keys. Nothing here is written into the player's file, and a row the player or the environment set is
//! never asked about.
//!
//! Order at each settings apply: the player's own, else the ray-tracing mode (all but full), then FPS mode, then the image preset, which only
//! ever raises the picture. "Highest quality" raises nothing while FPS mode is on, and leaves the rows of a ray-tracing mode to that mode.

use crate::settings::SETTINGS;

/// One of the image presets: the rows (key, choice text) it puts in.
#[derive(Debug, PartialEq, Eq)]
pub struct ImagePreset {
    /// The `image_preset` choice's text.
    pub key: &'static str,
    pub sets: &'static [(&'static str, &'static str)],
}

pub const HIGHEST: &str = "highest";

/// In the order of the `image_preset` choices after `off`. (3.2's clarity-trees also asks for 16x anisotropic filtering, which this engine
/// does by itself.)
pub const IMAGE_PRESETS: &[ImagePreset] = &[
    ImagePreset {
        key: "clarity",
        sets: &[("motion_blur", "off"), ("depth_of_field", "off"), ("vignette", "off"), ("heat_haze", "off"), ("upscaler_sharpening", "0.3")],
    },
    ImagePreset {
        key: "clarity-trees",
        sets: &[
            ("motion_blur", "off"),
            ("depth_of_field", "off"),
            ("vignette", "off"),
            ("heat_haze", "off"),
            ("upscaler_sharpening", "0.3"),
            ("tree_quality", "ultra"),
            ("imposter_quality", "ultra"),
        ],
    },
    // These as far as the card goes ([`step_of`]), and the fields of [`HIGHEST_SETS`].
    ImagePreset { key: HIGHEST, sets: &[("upscaler_mode", "ultra quality"), ("texture_distance_all", "1.5")] },
];

/// The title's fields "Highest quality" raises to at least this (`vrs_enabled`: lowers to it, full-rate shading being the better picture).
/// Left out, as in 3.2: global illumination at ultra (blue stripes on metal), reflections and mirrors at high (a crash was reported), sun
/// shadows at ultra (never tried), ray-traced sun and local shadows above the title's low (angular tree shadows, blocks on people),
/// `map_msaa` (card memory that keeps growing), object and grass detail distances and the crowds (the processor is full already), and what
/// would lower the picture: texture streaming and weapon textures, volumetrics, time of day.
pub const HIGHEST_SETS: &[(&str, f64)] = &[
    ("directional_shadow_quality", 2.0),
    ("local_shadow_quality", 2.0),
    ("shadow_soft_shadows", 2.0),
    ("shadow_alpha_shadow_quality", 2.0),
    ("shadow_alpha_tinted_shadows", 1.0),
    ("shadow_grass_shadows", 2.0),
    ("shadow_long_shadows", 1.0),
    ("shadow_particle_shadows", 1.0),
    ("directional_screen_space_shadow_quality", 2.0),
    ("global_illumination_quality", 2.0),
    ("lighting_quality", 2.0),
    ("particle_quality", 2.0),
    ("subsurface_scatter_quality", 2.0),
    ("tessellation", 2.0),
    ("decal_quality", 2.0),
    ("deepsurface_quality", 2.0),
    ("fur_display_quality", 2.0),
    ("hair_gpu_memory_budget", 2.0),
    ("hair_simulation_quality", 2.0),
    ("pom_quality", 2.0),
    ("volumetrics_raymarch_resolution_unclamped", 1.0),
    ("water_quality", 2.0),
    ("water_lighting_quality", 2.0),
    ("water_simulation_quality", 2.0),
    ("water_surface_wave_sim_quality", 2.0),
    ("vehicle_texture_limit", 3.0),
    ("people_texture_limit", 2.0),
    ("people_props_texture_limit", 2.0),
    ("vehicle_hd_count", 2.0),
    ("bvh_quality", 3.0),
    ("rt_dynamic_shadows", 1.0),
    ("rt_lod_light_shadows", 1.0),
    ("vrs_enabled", 0.0),
    ("reflection_quality", 1.0),
];

/// Texture limits and buffers of the title: left alone where memory is short.
const MEMORY_ROWS: &[&str] = &["hair_gpu_memory_budget", "vehicle_texture_limit", "people_texture_limit", "people_props_texture_limit", "vehicle_hd_count"];

/// The ray-tracing structure at ultra and the distant lights' shadows.
const RAY_ROWS: &[&str] = &["bvh_quality", "rt_lod_light_shadows"];

/// The number of the ray-tracing mode that leaves everything to the title (`full`).
pub const RT_FULL: f64 = 2.0;

/// The ray-tracing modes besides `full`: a row, and its value with off, lite, high and max (`None`: as it is without a mode). On a Series X the
/// title has, in this order: sun and local shadows low, distant lights off, moving shadows on, structures high, reflections low and indirect
/// light medium.
///
/// Left out of max, though the rows are there: indirect light at ultra (stripes on metal and in mirrors were reported). Local shadows are
/// raised by max alone: cards were lost at the program that comes with them, and after such a loss the mode goes back to `full`.
pub const RT_MODES: [(&str, [Option<f64>; 4]); 9] = [
    ("ray_tracing", [Some(0.0), None, None, None]),
    ("rt_directional_shadows", [Some(0.0), Some(0.0), Some(1.0), Some(2.0)]),
    ("rt_local_shadows", [Some(0.0), Some(0.0), Some(0.0), Some(1.0)]),
    ("rt_lod_light_shadows", [Some(0.0), Some(0.0), Some(1.0), Some(1.0)]),
    ("rt_dynamic_shadows", [Some(0.0), Some(1.0), Some(1.0), Some(1.0)]),
    ("bvh_quality", [Some(0.0), Some(1.0), Some(3.0), Some(3.0)]),
    ("reflection_quality", [None, Some(0.0), Some(1.0), Some(2.0)]),
    ("global_illumination_quality", [None, Some(0.0), Some(2.0), Some(2.0)]),
    ("distant_rt_shadows", [None, Some(0.0), None, None]),
];

/// What the ray-tracing mode `mode` makes of the row `key`; none: nothing.
pub fn rt_mode(mode: f64, key: &str) -> Option<f64> {
    let column = match mode.round() as i64 {
        0 => 0,
        1 => 1,
        3 => 2,
        4 => 3,
        _ => return None,
    };
    RT_MODES.iter().find(|(k, _)| *k == key)?.1[column]
}

/// One strength of FPS mode: the part of the people and of the cars kept, and the title's fields.
#[derive(Debug, PartialEq)]
pub struct FpsMode {
    pub people: f32,
    pub cars: f32,
    pub sets: &'static [(&'static str, f64)],
}

const FPS_SETS: &[(&str, f64)] = &[("local_shadow_quality", 0.0), ("reflection_quality", 0.0), ("mirror_quality", 0.0), ("small_cull_threshold", 1.0)];

/// `on`, then `max`.
pub const FPS_MODES: &[FpsMode] = &[FpsMode { people: 0.6, cars: 0.6, sets: FPS_SETS }, FpsMode { people: 0.35, cars: 0.4, sets: FPS_SETS }];

const GIB: u64 = 1024 * 1024 * 1024;
const HALF: u64 = GIB / 2;

/// How far a card goes with "Highest quality".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    /// Shadows, light, particles, hair and water at high, reflections medium.
    pub picture: bool,
    /// Rendered at ultra quality.
    pub upscaler: bool,
    /// [`MEMORY_ROWS`] and the texture distance.
    pub memory: bool,
    /// [`RAY_ROWS`].
    pub rays: bool,
    /// Played on such a card by this project (with 3.2).
    pub played: bool,
}

const fn step(name: &'static str, level: u8) -> Step {
    Step { name, picture: level >= 1, upscaler: level >= 2, memory: level >= 3, rays: level >= 4, played: false }
}

/// The generation of a Radeon by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    /// Before RDNA 2.
    Older,
    /// A processor's own graphics.
    Integrated,
    Rdna2,
    Rdna3,
    Rdna4,
    Unknown,
}

fn family(name: &str) -> Family {
    let upper = name.to_ascii_uppercase().replace("(TM)", " ");
    let words: Vec<&str> = upper.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let digits = |w: &str| w.bytes().take_while(u8::is_ascii_digit).count();
    let mut own = false;
    for (i, w) in words.iter().enumerate() {
        // "RX 7800 XT", "RX7800", "PRO W7900", "PRO R9700".
        let model = match *w {
            "RX" => words.get(i + 1).copied().unwrap_or(""),
            _ => w.strip_prefix("RX").or_else(|| (i > 0 && words[i - 1] == "PRO").then(|| w.trim_start_matches(['W', 'R']))).unwrap_or(""),
        };
        match (digits(model), model.as_bytes().first()) {
            (4, Some(b'9')) => return Family::Rdna4,
            (4, Some(b'7')) => return Family::Rdna3,
            (4, Some(b'6')) => return Family::Rdna2,
            (3 | 4, Some(b'4' | b'5')) => return Family::Older,
            _ => {}
        }
        own |= matches!(*w, "RX" | "PRO" | "VII");
    }
    let mobile = |w: &&str| (3..=4).contains(&digits(w)) && w.len() == digits(w) + 1 && w.ends_with(['M', 'S']);
    if words.iter().any(|w| matches!(*w, "VEGA" | "VII" | "R7" | "R9" | "HD")) {
        return Family::Older;
    }
    if !own && (words.iter().any(|w| *w == "GRAPHICS") || words.iter().any(|w| mobile(w))) {
        return Family::Integrated;
    }
    Family::Unknown
}

/// The step of the card `name` with `memory` bytes of its own (0: unknown).
pub fn step_of(name: &str, memory: u64) -> Step {
    let family = family(name);
    // No Radeon older than RDNA 2 and no processor's graphics was played.
    if memory == 0 || matches!(family, Family::Older | Family::Integrated) {
        return step("as with no preset", 0);
    }
    // Under 3.5 GiB it is what a BIOS sets aside, or a card with no room.
    if memory <= 6 * GIB + HALF {
        return step("6 GB or less", 0);
    }
    if memory <= 8 * GIB + HALF {
        // A third more pixels take memory the textures need more.
        return step("8 GB", 1);
    }
    if memory < 11 * GIB {
        return step("10 GB", 2);
    }
    if memory < 15 * GIB {
        return step("12 GB", 3);
    }
    match family {
        Family::Rdna3 | Family::Rdna4 => Step { played: family == Family::Rdna4, ..step("16 GB or more", 4) },
        // The first ray-tracing units: the title's own structure.
        _ => step("16 GB or more, RDNA 2", 3),
    }
}

/// The profiles of this run, settled at the start.
#[derive(Debug, Clone, Copy, Default)]
pub struct Profiles {
    image: Option<&'static ImagePreset>,
    /// How far the card goes, with "Highest quality" on a Radeon.
    step: Option<Step>,
    /// The ray-tracing mode, if it is another than full ([`RT_MODES`]).
    rt: Option<f64>,
    fps: Option<&'static FpsMode>,
    /// `ray_tracing = off`: nothing is traced, and nothing of rays is raised.
    rays_off: bool,
}

impl Profiles {
    /// From the values of `image_preset`, `rt_preset`, `fps_mode` and `ray_tracing` (`None`: at default). `radeon`: the name and the memory of
    /// the card, when it is AMD's.
    pub fn new(image: Option<f64>, rt: Option<f64>, fps: Option<f64>, rays: Option<f64>, radeon: Option<(&str, u64)>) -> Profiles {
        let nth = |v: Option<f64>| v.filter(|v| *v >= 0.5).map(|v| v.round() as usize - 1);
        let image = nth(image).and_then(|i| IMAGE_PRESETS.get(i));
        let step = radeon.filter(|_| image.is_some_and(|p| p.key == HIGHEST)).map(|(name, memory)| step_of(name, memory));
        Profiles { image, step, rt: rt.filter(|v| *v != RT_FULL), fps: nth(fps).and_then(|i| FPS_MODES.get(i)), rays_off: rays.or(rt) == Some(0.0) }
    }

    pub fn step(&self) -> Option<Step> {
        self.step
    }

    /// The part of the people and of the cars FPS mode keeps.
    pub fn crowds(&self) -> (f32, f32) {
        self.fps.map_or((1.0, 1.0), |f| (f.people, f.cars))
    }

    /// The image preset's row for `key`, as far as this card takes it.
    fn image_row(&self, key: &str) -> Option<f64> {
        let preset = self.image?;
        if preset.key == HIGHEST {
            let step = self.step?;
            if !(if key == "upscaler_mode" { step.upscaler } else { step.memory }) {
                return None;
            }
        }
        let &(_, text) = preset.sets.iter().find(|(k, _)| *k == key)?;
        SETTINGS.iter().find(|s| s.key == key)?.choices.iter().find(|c| c.text == text).map(|c| c.value)
    }

    /// What one of our own options (no field of the title's) is while the player leaves it at default.
    pub fn own(&self, key: &str) -> Option<f64> {
        let setting = SETTINGS.iter().find(|s| s.key == key)?;
        if setting.target.in_block() {
            return None;
        }
        self.rt.and_then(|mode| rt_mode(mode, key)).or_else(|| self.image_row(key))
    }

    /// What the field `key` of the title's, standing at `current` and left at default by the player, is to be; `None`: no profile concerns it.
    pub fn field(&self, key: &str, current: f64) -> Option<f64> {
        let mut v = current;
        let mut set = false;
        if let Some(of_mode) = self.rt.and_then(|mode| rt_mode(mode, key)) {
            (v, set) = (of_mode, true);
        }
        if let Some(&(_, x)) = self.fps.and_then(|f| f.sets.iter().find(|(k, _)| *k == key)) {
            (v, set) = (x, true);
        }
        // Raised only; a switch whose 0 is the better picture (motion blur, VRS) goes down only.
        let raise = |v: f64, to: f64| if to == 0.0 { v.min(to) } else { v.max(to) };
        if let Some(to) = self.image_row(key) {
            let new = raise(v, to);
            set |= new != v;
            v = new;
        }
        if let Some(to) = self.highest(key) {
            let new = raise(v, to);
            set |= new != v;
            v = new;
        }
        set.then_some(v)
    }

    fn highest(&self, key: &str) -> Option<f64> {
        let step = self.step?;
        let ray = key.starts_with("rt_") || key == "bvh_quality";
        if self.fps.is_some()
            || !step.picture
            || (!step.memory && MEMORY_ROWS.contains(&key))
            || (!step.rays && RAY_ROWS.contains(&key))
            || (ray && self.rays_off)
            || self.rt.is_some_and(|mode| ray || rt_mode(mode, key).is_some())
        {
            return None;
        }
        HIGHEST_SETS.iter().find(|(k, _)| *k == key).map(|&(_, v)| v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "AMD Radeon RX 9060 XT";

    fn highest(name: &str, gib: u64) -> Profiles {
        Profiles::new(Some(3.0), None, None, None, Some((name, gib * GIB)))
    }

    #[test]
    fn every_row_a_profile_names_is_a_setting_with_that_value() {
        for preset in IMAGE_PRESETS {
            for (key, text) in preset.sets {
                let s = SETTINGS.iter().find(|s| s.key == *key).expect(key);
                assert!(s.choices.iter().any(|c| c.text == *text), "{key} = {text}");
            }
        }
        let fields = HIGHEST_SETS.iter().chain(FPS_SETS).copied().chain(RT_MODES.iter().flat_map(|&(k, all)| all.into_iter().flatten().map(move |v| (k, v))));
        for (key, value) in fields {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!((s.target.in_block() || matches!(key, "ray_tracing" | "distant_rt_shadows")) && s.choices.iter().any(|c| c.value == value), "{key} = {value}");
        }
        let choices = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap().choices.iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(choices("image_preset")[1..], IMAGE_PRESETS.iter().map(|p| p.key).collect::<Vec<_>>());
        assert_eq!((choices("rt_preset"), choices("fps_mode")), (vec!["off", "lite", "full", "high", "max"], vec!["off", "on", "max"]));
    }

    #[test]
    fn nothing_chosen_changes_nothing() {
        for p in [Profiles::default(), Profiles::new(Some(0.0), Some(2.0), Some(0.0), None, Some((CARD, 16 * GIB)))] {
            for s in SETTINGS {
                assert_eq!((p.field(s.key, 1.0), p.own(s.key)), (None, None), "{}", s.key);
            }
            assert_eq!(p.crowds(), (1.0, 1.0));
        }
    }

    #[test]
    fn a_card_goes_as_far_as_its_memory_and_family() {
        for (name, mib, want) in [
            (CARD, 16304, 4),
            ("AMD Radeon RX 7900 XTX", 24560, 4),
            ("AMD Radeon RX 6800 XT", 16368, 3),
            ("AMD Radeon RX 7700 XT", 12272, 3),
            ("AMD Radeon RX 6700", 10224, 2),
            ("AMD Radeon RX 7600", 8176, 1),
            ("AMD Radeon RX 6600M", 6128, 0),
            ("AMD Radeon RX 5700 XT", 8176, 0),
            ("AMD Radeon 780M", 8192, 0),
            ("AMD Radeon(TM) Graphics", 16384, 0),
            ("AMD Radeon RX 9070 XT", 0, 0),
        ] {
            let s = step_of(name, mib << 20);
            let level = u8::from(s.picture) + u8::from(s.upscaler) + u8::from(s.memory) + u8::from(s.rays);
            assert_eq!(level, want, "{name} {mib}: {s:?}");
        }
    }

    #[test]
    fn highest_only_raises_as_far_as_the_card_goes() {
        let all = highest(CARD, 16);
        for (key, _) in HIGHEST_SETS {
            for current in [0.0, 1.0, 2.0, 3.0, 4.0] {
                if let Some(v) = all.field(key, current) {
                    assert!(if *key == "vrs_enabled" { v < current } else { v > current }, "{key}: {current} -> {v}");
                }
            }
        }
        assert_eq!((all.field("global_illumination_quality", 1.0), all.field("reflection_quality", 0.0), all.field("reflection_quality", 2.0)), (Some(2.0), Some(1.0), None));
        for key in ["mirror_quality", "map_msaa", "rt_local_shadows", "rt_directional_shadows", "object_detail_distance", "grass_lod"] {
            assert_eq!(all.field(key, 0.0), None, "{key}");
        }
        assert_eq!(all.own("upscaler_mode"), Some(0.77));
        assert_eq!(all.field("texture_distance_all", 1.0), Some(1.5));
        assert_eq!(all.field("texture_distance_all", 2.0), None);
        let eight = highest("AMD Radeon RX 7600", 8);
        assert_eq!((eight.own("upscaler_mode"), eight.field("people_texture_limit", 1.0), eight.field("directional_shadow_quality", 1.0)), (None, None, Some(2.0)));
        assert_eq!((highest("AMD Radeon RX 7700 XT", 12).field("bvh_quality", 2.0), highest("AMD Radeon RX 6600M", 6).field("lighting_quality", 0.0)), (None, None));
        // Not an AMD card: nothing at all.
        let other = Profiles::new(Some(3.0), None, None, None, None);
        assert_eq!((other.field("lighting_quality", 0.0), other.own("upscaler_mode"), other.field("texture_distance_all", 1.0)), (None, None, None));
    }

    #[test]
    fn clarity_takes_the_effects_off_and_trees_add_their_detail() {
        let clarity = Profiles::new(Some(1.0), None, None, None, None);
        assert_eq!((clarity.field("motion_blur", 1.0), clarity.field("motion_blur", 0.0)), (Some(0.0), None));
        assert_eq!((clarity.own("depth_of_field"), clarity.own("vignette"), clarity.own("heat_haze"), clarity.own("upscaler_sharpening")), (Some(0.0), Some(0.0), Some(0.0), Some(0.3)));
        assert_eq!(clarity.field("tree_quality", 1.0), None);
        let trees = Profiles::new(Some(2.0), None, None, None, None);
        assert_eq!((trees.field("tree_quality", 1.0), trees.field("imposter_quality", 3.0), trees.own("vignette")), (Some(3.0), None, Some(0.0)));
    }

    /// What the title has on a Series X, as the log of a start names it.
    const TITLE: [(&str, f64); 7] = [
        ("rt_directional_shadows", 0.0),
        ("rt_local_shadows", 0.0),
        ("rt_lod_light_shadows", 0.0),
        ("rt_dynamic_shadows", 1.0),
        ("bvh_quality", 2.0),
        ("reflection_quality", 0.0),
        ("global_illumination_quality", 1.0),
    ];

    #[test]
    fn every_ray_tracing_mode_is_another_and_none_gives_less_than_the_one_before() {
        let of = |mode: Option<f64>| {
            let p = Profiles::new(None, mode, None, None, None);
            let own = ["ray_tracing", "distant_rt_shadows"].map(|key| p.own(key).unwrap_or(1.0));
            own.into_iter().chain(TITLE.map(|(key, title)| p.field(key, title).unwrap_or(title))).collect::<Vec<_>>()
        };
        let modes = [0.0, 1.0, 2.0, 3.0, 4.0].map(|mode| of(Some(mode)));
        assert_eq!(modes[2], of(None), "full is the title's own");
        assert!(modes[1..].iter().all(|m| *m != modes[0]));
        for pair in modes[1..].windows(2) {
            assert_ne!(pair[0], pair[1]);
            assert!(pair[0].iter().zip(&pair[1]).all(|(less, more)| less <= more), "{pair:?}");
        }
        assert_eq!((modes[0][0], modes[1][0]), (0.0, 1.0), "only off traces nothing");
    }

    #[test]
    fn ray_tracing_and_fps_go_before_highest() {
        let with = |rt, fps, rays| Profiles::new(Some(3.0), rt, fps, rays, Some((CARD, 16 * GIB)));
        let lite = with(Some(1.0), None, None);
        assert_eq!((lite.field("bvh_quality", 2.0), lite.field("rt_directional_shadows", 0.0), lite.field("rt_lod_light_shadows", 1.0)), (Some(1.0), Some(0.0), Some(0.0)));
        assert_eq!((lite.field("global_illumination_quality", 1.0), lite.field("water_quality", 1.0)), (Some(0.0), Some(2.0)));
        assert_eq!(with(Some(0.0), None, None).field("rt_dynamic_shadows", 1.0), Some(0.0));
        assert_eq!((with(Some(2.0), None, None).field("bvh_quality", 2.0), with(None, None, Some(0.0)).field("bvh_quality", 2.0)), (Some(3.0), None));
        let fps = with(None, Some(1.0), None);
        assert_eq!((fps.field("local_shadow_quality", 2.0), fps.field("reflection_quality", 2.0), fps.field("small_cull_threshold", 0.0)), (Some(0.0), Some(0.0), Some(1.0)));
        assert_eq!((fps.field("global_illumination_quality", 1.0), fps.field("bvh_quality", 2.0)), (None, None));
        assert_eq!((fps.crowds(), with(None, Some(2.0), None).crowds()), ((0.6, 0.6), (0.35, 0.4)));
        // FPS mode leaves the image preset's own rows as they are.
        assert_eq!(fps.own("upscaler_mode"), Some(0.77));
    }
}
