//! Low, medium, high and ultra: one press for the settings that weigh the most on the frame rate. Each stays the player's to
//! change after, and everything a level does not name is left as it is.
//!
//! The idea and the rows follow victory-bogdy's launcher (`launcher/src-tauri/src/levels.rs`, GPL-3.0-or-later).

/// The names, as Quick settings shows them.
pub const NAMES: [&str; 4] = ["Low", "Medium", "High", "Ultra"];
/// What stands for a level where the settings are none's.
pub const OWN: &str = "your own settings";
/// The row of the output's size, which a level goes by.
pub const RESOLUTION: &str = "engine.resolution";

/// The row that holds the upscaler's mode.
pub const MODE: &str = "engine.upscaler_mode";
/// The upscaler's mode in Ultra: every pixel is drawn. An upscaled picture blurs what moves, faces first.
const NATIVE: &str = "native";

/// What stands for [`NATIVE`] where the output is of `resolution` ("3840x2160"): more than about 2560x1440 drawn does
/// not fit a card of 16 GB, and the engine then thins every texture, the nearest too. The larger output takes its own
/// share, so 3840x2160 draws less than that (2224x1248): at Quality it went past the card's memory while driving.
fn native_or_less(resolution: &str) -> &'static str {
    let size = resolution.split_once('x').and_then(|(width, height)| Some((width.trim().parse::<u64>().ok()?, height.trim().parse::<u64>().ok()?)));
    match size.map_or(0, |(width, height)| width * height) {
        0..4_500_000 => NATIVE,
        4_500_000..7_000_000 => "quality",
        _ => "balanced",
    }
}

/// Every row a level decides, with its value in each. The upscaler is FSR in all: a level is a rendered size.
///
/// Ultra is the best picture that fits an RX 9070 XT: some 40 frames a second at 3840x2160 while driving. What costs it
/// frames without a difference anyone saw, by day or by night, stays below its top; so does the ground's surface, and
/// the trees' tessellation is left out, as both flicker there.
const ROWS: [(&str, [&str; 4]); 62] = [
    ("engine.upscaler", ["fsr"; 4]),
    (MODE, ["performance", "balanced", "quality", NATIVE]),
    // The mode puts every row of its own back to default, so it comes before those a level sets. Full leaves them to the title.
    ("engine.rt_preset", ["off", "lite", "full", "full"]),
    ("engine.ray_tracing", ["default"; 4]),
    // The engine filters 16 times by itself.
    ("engine.aniso", ["4", "default", "default", "default"]),
    ("engine.crowd_density", ["75%", "default", "default", "default"]),
    ("engine.traffic_density", ["75%", "default", "default", "default"]),
    ("engine.draw_distance", ["80%", "default", "default", "default"]),
    // Medium is what the engine ships with.
    ("engine.directional_shadow_quality", ["medium", "medium", "medium", "ultra"]),
    // Ultra here takes 1.7 GB more of the card for no difference seen, and the textures lose it.
    ("engine.local_shadow_quality", ["medium", "medium", "medium", "high"]),
    ("engine.reflection_quality", ["medium", "medium", "medium", "ultra"]),
    // Ultra here takes 5 ms more of every 4K frame by day for no difference seen.
    ("engine.global_illumination_quality", only_ultra("high")),
    ("engine.lighting_quality", only_ultra("ultra")),
    ("engine.mirror_quality", only_ultra("ultra")),
    ("engine.particle_quality", only_ultra("ultra")),
    ("engine.subsurface_scatter_quality", only_ultra("ultra")),
    ("engine.tessellation", only_ultra("ultra")),
    ("engine.alpha_transmission", only_ultra("ultra")),
    // Ultra here takes 1.5 ms more for no difference seen.
    ("engine.bvh_quality", ["default"; 4]),
    ("engine.decal_quality", only_ultra("ultra")),
    ("engine.fur_display_quality", only_ultra("ultra")),
    ("engine.hair_gpu_memory_budget", only_ultra("ultra")),
    ("engine.hair_simulation_quality", only_ultra("ultra")),
    ("engine.texture_streaming_quality", only_ultra("ultra")),
    ("engine.people_texture_limit", only_ultra("ultra")),
    ("engine.people_props_texture_limit", only_ultra("ultra")),
    ("engine.vehicle_texture_limit", only_ultra("ultra")),
    ("engine.weapon_texture_limit", only_ultra("ultra")),
    ("engine.pom_quality", only_ultra("ultra")),
    ("engine.rt_directional_shadows", only_ultra("ultra")),
    // High is the PS5 Pro's: the lamps' shadows by rays, soft and without teeth since the engine cleans every edge
    // (`LEVIAK_SHADOW_EDGES`). It costs about 6 % at night and 2 % by day; ultra costs more.
    ("engine.rt_local_shadows", only_ultra("high")),
    ("engine.shadow_alpha_shadow_quality", only_ultra("ultra")),
    ("engine.shadow_grass_shadows", only_ultra("ultra")),
    ("engine.shadow_soft_shadows", only_ultra("ultra")),
    ("engine.tree_quality", only_ultra("ultra")),
    ("engine.imposter_quality", only_ultra("ultra")),
    // Ultra here, with the raymarch at full size, takes 0.2 ms more of every 4K frame for no difference seen, at dawn, noon,
    // dusk or night.
    ("engine.volumetrics_lighting_quality", only_ultra("high")),
    ("engine.water_lighting_quality", only_ultra("ultra")),
    ("engine.water_simulation_quality", only_ultra("ultra")),
    ("engine.water_surface_wave_sim_quality", only_ultra("ultra")),
    ("engine.water_tessellation_quality", only_ultra("ultra")),
    ("engine.timecycle_quality", only_ultra("ultra")),
    ("engine.deepsurface_quality", only_ultra("high")),
    ("engine.damage_models_enabled", only_ultra("on")),
    ("engine.decoration_texture_shift", only_ultra("0")),
    ("engine.directional_screen_space_shadow_quality", only_ultra("3")),
    ("engine.world_height_shadow_quality", only_ultra("3")),
    ("engine.grass_lod", only_ultra("2")),
    // In 4K this is 5 % faster than 1.5 and 5 % slower than the title's 1, for no difference seen (2 January 2027).
    ("engine.object_detail_distance", only_ultra("1.25")),
    ("engine.texture_upgrades_a_frame", only_ultra("20")),
    ("engine.rt_lod_light_shadows", only_ultra("on")),
    ("engine.rt_dynamic_shadows", only_ultra("on")),
    ("engine.shadow_alpha_tinted_shadows", only_ultra("on")),
    ("engine.shadow_long_shadows", only_ultra("on")),
    ("engine.shadow_particle_shadows", only_ultra("on")),
    ("engine.ssro_sample_count", only_ultra("8")),
    // Above 0 the far cars keep their detail longer; below it they lose it sooner (at -1, a tractor of plain boxes).
    ("engine.vehicle_lod_bias", only_ultra("0.5")),
    ("engine.vehicle_hd_count", only_ultra("8")),
    ("engine.volumetrics_raymarch_resolution_unclamped", only_ultra("off")),
    ("engine.water_reflection_res_x", only_ultra("2048")),
    ("engine.water_reflection_res_y", only_ultra("1024")),
    ("engine.water_reflection_ssr", only_ultra("on")),
];

/// The game's own value below Ultra.
const fn only_ultra(value: &'static str) -> [&'static str; 4] {
    ["default", "default", "default", value]
}

/// What `level` writes where the output is of `resolution`, as the settings name it.
pub fn changes(level: usize, resolution: Option<&str>) -> impl Iterator<Item = (&'static str, &'static str)> {
    let native = resolution.map_or(NATIVE, native_or_less);
    ROWS.iter().filter_map(move |(key, values)| {
        let value = *values.get(level)?;
        Some((*key, if value == NATIVE { native } else { value }))
    })
}

/// The upscaler's mode in `level` where the output is of `resolution`.
pub fn mode(level: usize, resolution: Option<&str>) -> Option<&'static str> {
    changes(level, resolution).find(|(key, _)| *key == MODE).map(|(_, mode)| mode)
}

/// The level the settings now stand at, if they are one's: `stands` tells whether a row is at a value.
pub fn current(resolution: Option<&str>, stands: impl Fn(&str, &str) -> bool) -> Option<usize> {
    (0..NAMES.len()).find(|&level| changes(level, resolution).all(|(key, wanted)| stands(key, wanted)))
}

/// [`current`] of the rows of `schema` with the values `now` gives.
pub fn now<'a>(schema: &super::schema::Schema, now: impl Fn(&str) -> Option<&'a toml::Value>) -> Option<usize> {
    let stands = |key: &str, wanted: &str| now(key).is_some_and(|now| stands(now, wanted, schema.row(key).and_then(|row| row.default())));
    current(now(RESOLUTION).and_then(|size| size.as_str()), stands)
}

/// Whether a row that now holds `value` is at `wanted`. A switch holds on or off, and its own default when it is left
/// at default: `default` gives that.
pub fn stands(value: &toml::Value, wanted: &str, default: Option<&str>) -> bool {
    match value {
        toml::Value::Boolean(on) => (if *on { "on" } else { "off" }) == if wanted == "default" { default.unwrap_or("off") } else { wanted },
        value => value.as_str() == Some(wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_told_from_what_it_wrote_and_no_other_is() {
        for level in 0..NAMES.len() {
            for resolution in [None, Some("2560x1440"), Some("3840x2160")] {
                let wrote: Vec<_> = changes(level, resolution).collect();
                let is = |key: &str, wanted: &str| wrote.iter().any(|(own, value)| *own == key && *value == wanted);
                assert_eq!(current(resolution, is), Some(level));
                assert_eq!(current(resolution, |key, wanted| key != "engine.rt_preset" && is(key, wanted)), None);
            }
        }
    }

    #[test]
    fn ultra_draws_every_pixel_up_to_1440p_and_upscales_above() {
        for resolution in [None, Some("default"), Some("1920x1080"), Some("2560x1440"), Some("2560x1600")] {
            assert_eq!(mode(3, resolution), Some("native"), "{resolution:?}");
        }
        assert_eq!(mode(3, Some("3840x2160")), Some("balanced"));
        for resolution in ["3440x1440", "3840x1600"] {
            assert_eq!(mode(3, Some(resolution)), Some("quality"));
        }
        assert_eq!(mode(0, Some("3840x2160")), Some("performance"));
    }

    #[test]
    fn a_switch_stands_at_on_off_and_its_own_default() {
        let (on, off) = (toml::Value::from(true), toml::Value::from(false));
        assert!(stands(&on, "on", Some("off")) && !stands(&on, "default", Some("off")));
        assert!(stands(&off, "default", Some("off")) && !stands(&off, "on", Some("off")));
        assert!(stands(&on, "default", Some("on")));
        assert!(stands(&toml::Value::from("default"), "default", None) && !stands(&toml::Value::from("high"), "default", None));
    }

    #[test]
    fn the_engine_takes_every_value() {
        // The schema the engine ships, where its source is beside this one's.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../engine/deluxe/scripts/settings.schema.json");
        let Ok(schema) = crate::engine::schema::Schema::read(&path) else { return };
        for (key, values) in ROWS {
            let row = schema.row(key).unwrap_or_else(|| panic!("{key} is not a setting"));
            assert!(values.iter().chain(["quality", "balanced"].iter().filter(|_| values.contains(&NATIVE))).all(|value| row.takes(value)), "{key}: {values:?}");
        }
    }
}
