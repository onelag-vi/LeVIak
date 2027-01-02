//! LeVIak's F10 menu on this engine's settings: its categories, rows, keys and mouse. It is drawn by `crate::panels::leviak::view`, the
//! same drawing as in LeVIak 3.2. F1 has Darner's own menu, with everything this one does not show.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

pub(super) mod controls;

use super::base::core::i18n;
use super::base::game::settings::{Page, Setting, When};
use super::base::modules::gameinput::mouse;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RIGHT, UP};
use super::{State, base::{ours, ready}, extra, generated, overlay};
use crate::panels::leviak::theme::neon;
use crate::panels::leviak::view::{self, Badge, Graph, Hit, RowView, Spot, VISIBLE, View};
use crate::panels::leviak::{raster, scene::{of_glass, slashed}};

/// F10 (or a pad) opened the menu, and not F1.
static OURS: AtomicBool = AtomicBool::new(true);
/// It shows everything, and not only what most players change.
static WIDE: AtomicBool = AtomicBool::new(false);
/// The size of the picture it was painted for: width, height.
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// What was painted last: the same is not painted again.
static LAST: std::sync::Mutex<Option<crate::panels::leviak::scene::Scene>> = std::sync::Mutex::new(None);

/// Which view of the menu the next opening is: one key opens the simple one, another everything. There is one menu.
pub(crate) fn choose_view(wide: bool) {
    WIDE.store(wide, Relaxed);
    OURS.store(true, Relaxed);
}

pub(crate) fn wide() -> bool {
    WIDE.load(Relaxed)
}

/// The next picture is of the pages behind the menu: the adviser and the benchmark's results ([`super::studio`]).
pub(super) fn behind() {
    OURS.store(false, Relaxed);
}

pub(super) fn in_front() {
    OURS.store(true, Relaxed);
}

pub(crate) use controls::tell_lost;

pub(crate) fn active() -> bool {
    OURS.load(Relaxed)
}

/// Name and description of a category: key in the catalogs, English.
const CATEGORIES: [[&str; 4]; PAGES] = [
    ["menu.cat.display", "Display", "menu.about.display", "Resolution, window, HDR and the menu itself."],
    ["menu.cat.upscaling", "Upscaling & FG", "menu.about.upscaling", "The upscaler, its render size and frame generation."],
    ["menu.cat.performance", "Performance", "menu.about.performance", "Frame rate, traffic, crowds and latency."],
    ["menu.cat.image", "Image", "menu.about.image", "The finished picture and its effects."],
    ["menu.page.ray_tracing", "Ray tracing", "menu.page_about.ray_tracing", "The preset and the title's ray-tracing options."],
    ["menu.page.textures", "Textures", "menu.page_about.textures", "Texture detail and filtering; the launcher's texture room."],
    ["menu.cat.game", "Game", "menu.about.game", "Camera, start-up and other play options."],
    ["deluxe.page.advanced", "Advanced", "deluxe.page_about.advanced", "The title's own quality options."],
    ["deluxe.page.controls", "Controls", "deluxe.page_about.controls", "Button icons, keys, mouse and controller."],
    ["deluxe.page.panel", "Performance panel", "deluxe.page_about.panel", "What the performance panel shows, and how it looks."],
    ["deluxe.page.memory", "Memory", "deluxe.page_about.memory", "How much memory of the card and of the PC the game may take."],
    ["deluxe.page.tools", "Tools", "deluxe.page_about.tools", "Benchmark, sharing your settings, folders, logs and technical options."],
];
const PAGES: usize = 12;
const GAME: usize = 6;
const ADVANCED: usize = 7;
const CONTROLS: usize = 8;
const PANEL: usize = 9;
const MEMORY: usize = 10;
const TOOLS: usize = 11;
/// The categories from left to right.
const ORDER: [usize; PAGES] = [0, 1, 2, 3, 4, 5, GAME, CONTROLS, ADVANCED, PANEL, MEMORY, TOOLS];

/// The rows of the categories, in 3.2's order, then what only this engine has. What is in none of them is in "Game".
const ROWS: [&[&str]; 7] = [
    &[
        "resolution", "display_mode", "monitor", "aspect_ratio", "stretch", "hdr", "hdr_paper_white", "hdr_max_nits", "oled", "vsync", "frame_rate", "background_fps_cap", "stay_under_screen",
        "pace", "sync_interval", "game_volume", "mute_unfocused", "language",
    ],
    &["upscaler", "upscaler_mode", "fsr_version", "scaling_mode", "upscaler_sharpening", "supersampling", "fsr4_int8", "frame_generation", "frame_generator"],
    &["fps_mode", "picture_preset", "low_latency", "draw_distance", "object_detail_distance", "car_detail_distance", "crowd_density", "traffic_density", "texture_detail", "cores", "fast_sim", "preload_workers"],
    &[
        "image_preset", "exposure", "gamma", "color_temperature", "taa", "motion_blur", "motion_blur_limit", "motion_blur_scale", "depth_of_field", "directional_shadow_quality", "local_shadow_quality",
        "lighting_quality", "tree_quality", "vignette", "aim_vignette",
        "darkening_strength", "screen_gradient", "screen_overlay", "lens_flare", "heat_haze", "fog_cap", "fog_filter", "water_filter", "weather",
    ],
    &[
        "rt_preset", "path_tracing", "ray_tracing", "reflection_quality", "global_illumination_quality", "rt_directional_shadows", "rt_local_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows", "distant_rt_shadows",
        "bvh_quality", "steady_light", "shadow_lift", "water_light", "light_estimate", "probe_light", "neutral_probe", "reflection_estimate", "mirror_light",
    ],
    &[
        "texture_profile", "aniso", "texture_distance_all", "sharper_textures", "mip_bias", "texture_streaming_quality", "texture_upgrades_a_frame", "vehicle_texture_limit",
        "people_texture_limit", "people_props_texture_limit", "weapon_texture_limit",
    ],
    &[
        "first_person", "first_person_fov", "first_person_vehicle_fov", "third_person_fov", "third_person_vehicle_fov", "hud_placement", "hud_scale", "cutscene_bars",
        "pause_bars", "skip_intro", "skip_start", "keep_awake", "pause_idle", "discord_presence", "achievements", "dlc_owned", "dsp_gain",
    ],
];
/// What only the view with everything has besides, behind the rows of a category; the F9 panel's have their place in both.
const MORE: [(usize, &[&str]); 7] = [
    (0, &["ultrawide", "ultrawide_scale", "adapter", "dark_title"]),
    (1, &["cutscene_gate", "movie_gate"]),
    (3, &["sharpener", "repainted_textures", "chroma_scrub"]),
    (GAME, &["pause_entries", "view_notice", "screenshot_folder", "record_side"]),
    (
        PANEL,
        &[
            "perf_overlay", "panel_scale", "panel_corner", "panel_opacity", "stats_see", "panel_color", "panel_small_detail", "stats_picture", "stats_graphs", "stats_gpu", "stats_gpu_temp",
            "stats_cpu", "stats_memory", "fps_line", "what_limits_fps", "advisor", "building_notice",
        ],
    ),
    (
        MEMORY,
        &[
            "card_budget", "stream_budget", "texture_pass_budget", "host_cache", "ram_trim", "pipeline_release", "rebar", "rrb", "wc_no_back", "inplace_view", "soft_views", "texture_no_wait",
            "audio_heap_lock",
        ],
    ),
    (TOOLS, &["early_depth", "card_buffers_min_kb", "recording_threads", "rain_range", "record_guard", "skip_title_asserts"]),
];
/// What the simple view has. (Of the controls it has the first list.)
const SIMPLE: &[&str] = &[
    "resolution", "display_mode", "aspect_ratio", "hdr", "oled", "vsync", "frame_rate", "game_volume", "language", "upscaler", "upscaler_mode", "upscaler_sharpening", "frame_generation",
    "fps_mode", "picture_preset", "draw_distance", "crowd_density", "traffic_density", "image_preset", "exposure", "gamma", "motion_blur", "depth_of_field", "vignette", "lens_flare", "rt_preset",
    "path_tracing", "steady_light", "texture_profile", "texture_distance_all", "aniso", "first_person", "first_person_fov", "third_person_fov", "hud_scale", "skip_intro", "skip_start", "discord_presence", "achievements",
    "dlc_owned", "fast_sim", "perf_overlay", "panel_scale", "panel_corner", "stats_see", "stats_picture", "stats_graphs", "stats_gpu", "stats_cpu", "stats_memory", "fps_line",
];
/// The row that sets the rows of ray tracing together.
const RT_MODE: &str = "rt_preset";
/// Rows of NVIDIA's cards, and rows with nothing to choose. Of the last three of the first list no reader was found in the engine, nor of
/// `sharpen_intensity`; it leaves `water_quality` and `volumetrics_quality` alone and goes by two others each (`water_lighting_quality` and
/// `water_simulation_quality`, `volumetrics_lighting_quality` and `volumetrics_raymarch_quality`); and the renderer shades every pixel, whatever
/// `vrs_enabled` says. What `settings.ini` has for them stays there.
const LEFT_OUT: &[&str] = &[
    "neural_rendering", "neural_rendering_scale", "dlss_preset", "ray_reconstruction", "rr_preset", "rr_raw", "nvapi_cvv", "reflex", "frame_warp",
    "frame_warp_reach", "hw_rt_host", "hw_rt_positions", "hw_rt_compact", "leave_out", "texture_quality", "graphics_quality_preset", "desired_fps",
    "sharpen_intensity", "water_quality", "volumetrics_quality", "vrs_enabled",
];

#[derive(Default)]
pub(super) struct Place {
    page: usize,
    cursor: [usize; PAGES],
    top: [usize; PAGES],
    /// Which list the page of the controls shows, and where the cursor and the top were in the first one.
    list: controls::List,
    outer: [usize; 2],
    /// The names of the profiles, as they were when their list was opened.
    profiles: Vec<String>,
    /// What was asked for once and waits for a second time: on which row, and whether to delete.
    sure: Option<(Row, bool)>,
    /// The row whose value is being chosen.
    editing: Option<&'static str>,
    /// The mouse as it was: where, and whether its right button was down.
    last: Option<[f32; 2]>,
    right: Option<bool>,
}

fn tr(key: &str, en: &'static str) -> &'static str {
    i18n::lookup(key).unwrap_or(en)
}

/// What a reset is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Keys,
    Pad,
    Program,
}

/// A row: one of the engine's options, one of those the menu's own file keeps, or one of the controls' ([`controls`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Option(usize),
    Start(usize),
    /// A line about the mouse in `truekeys.ini`.
    Mouse(usize),
    /// Another list of the page.
    Open(controls::List),
    /// An action and its keys, in `truekeys.ini`; one of the program's own controls; a key of the program itself.
    Bind(usize),
    Own(usize),
    Program(usize),
    /// A pad's button, and what becomes of its sticks.
    Pad(usize),
    Stick(usize),
    /// Everything as it was at first.
    Reset(Of),
    /// Keeps the controls as a new profile; opens the folder of the profiles; one of them.
    Save,
    Folder,
    Profile(usize),
    /// To the other view of the menu.
    View,
    /// One of [`DEEDS`].
    Deed(usize),
}

/// What the page of tools does, and the last three on the game's own, the map first: the prefix of its texts.
const DEEDS: [&str; 11] = ["look.benchmark", "look.share.export", "look.share.import", "look.zip_logs", "look.home_folder", "look.cache_folder", "look.save_now", "look.reset_all", "look.awards", "look.quit", "look.map"];
const RESET_ALL: usize = 7;
const AWARDS: usize = 8;
const QUIT: usize = 9;
const MAP: usize = 10;

fn do_it(s: &mut State, i: usize) {
    use super::look::{Item, run_action};
    match DEEDS[i] {
        "look.benchmark" => {
            behind();
            run_action(s, Item::Benchmark, false);
        }
        "look.share.export" => run_action(s, Item::Export, false),
        "look.share.import" => run_action(s, Item::Import, false),
        "look.zip_logs" => run_action(s, Item::ZipLogs, false),
        "look.save_now" => run_action(s, Item::SaveNow, false),
        "look.reset_all" => run_action(s, Item::ResetAll, false),
        "look.awards" => {
            menu::close(s);
            crate::achievements::page::open();
        }
        "look.map" => {
            menu::close(s);
            crate::panels::map::open();
        }
        "look.quit" => crate::system::ending::end("the player leaves by the menu"),
        folder => {
            let of = super::tools::folder_in_use(folder == "look.cache_folder");
            let went = std::process::Command::new("explorer.exe").arg(&of).spawn();
            s.menu.note = Some(went.map_or_else(|why| i18n::format("deluxe.profile.not_saved", &[&why]), |_| of));
        }
    }
}

/// The menu is open, and the key of its other view went down: it goes over to that, and the key does nothing else until it is up again.
pub(crate) fn go_over() {
    let mut state = super::state();
    let Some(s) = state.as_mut().filter(|s| s.menu.open) else { return };
    s.menu.held |= menu::TOGGLE;
    s.menu.edit = None;
    if active() {
        other_view(s);
    } else {
        // (From the pages behind it.)
        choose_view(!wide());
    }
    menu::show(s);
}

fn other_view(s: &mut State) {
    WIDE.fetch_xor(true, Relaxed);
    if s.menu.leviak.list != controls::List::Main {
        open_list(s, controls::List::Main);
    }
    s.menu.leviak.sure = None;
    settle(s);
}

fn key_of(s: &State, row: Row) -> &'static str {
    match row {
        Row::Option(o) => s.opts[o].def.key,
        Row::Start(i) => extra::STARTS[i].key,
        Row::View => "view",
        Row::Deed(i) => DEEDS[i],
        _ => controls::key_of(row),
    }
}

/// How many values it has. (An option's first is its default, which is no choice of its own.)
fn values(s: &State, row: Row) -> usize {
    match row {
        Row::Option(o) => s.opts[o].def.choices.len() + 1,
        Row::Start(i) => extra::STARTS[i].values.len(),
        _ => controls::values(row),
    }
}

/// Which of them it has now.
fn value_of(s: &State, row: Row) -> usize {
    match row {
        Row::Option(o) => menu::index(generated::shown(s, o)),
        Row::Start(i) => extra::shown(s, i),
        _ => controls::value_of(row),
    }
}

fn set(s: &mut State, row: Row, to: usize) {
    match row {
        Row::Option(o) => {
            menu::change(s, o, menu::pick(to));
            if s.opts[o].def.key == RT_MODE && s.menu.note.is_none() {
                s.menu.note = Some(tr("deluxe.rt_preset.done", "Saved. The rows below follow the mode again, from the next start.").to_owned());
            }
        }
        Row::Start(i) if super::picture::is_preset(i) => super::picture::apply_preset(s, i, to),
        Row::Start(i) => extra::pick(s, i, to),
        _ => controls::set(s, row, to),
    }
}

/// A value's words. NVIDIA's names are left out: this edition has none of it.
fn text_of(s: &State, row: Row, index: usize) -> String {
    match row {
        Row::Option(o) if index == 0 && s.opts[o].def.key == "upscaler" => format!("{} (FSR)", tr("menu.value.default", "default")),
        // (The catalogs' word for the upscaler's native size is NVIDIA's.)
        Row::Option(o) if s.opts[o].def.key == "upscaler_mode" && menu::pick(index).is_some_and(|i| s.opts[o].def.choices[i].text == "native") => {
            own_words("upscaler_mode", "native").unwrap_or("native").to_owned()
        }
        Row::Option(o) if s.opts[o].def.key == RT_MODE => match menu::pick(index).map(|i| s.opts[o].def.choices[i].text) {
            Some(mode) => own_words(RT_MODE, mode).unwrap_or(mode).to_owned(),
            None => format!("{} ({})", tr("menu.value.default", "default"), own_words(RT_MODE, "full").unwrap_or("normal")),
        },
        Row::Option(o) => generated::text(s, o, menu::pick(index)).unwrap_or_else(|| {
            let text = s.opts[o].display_text(menu::pick(index));
            if s.opts[o].def.key == "upscaler" && text != tr("menu.choice.off", "off") { text.to_uppercase() } else { text }
        }),
        // (The catalogs name it after DLSS.)
        Row::Start(i) if extra::STARTS[i].key == "mip_bias" && extra::STARTS[i].values.get(index).is_some_and(|v| v.0 == "auto") => own_words("mip_bias", "auto").unwrap_or("auto").to_owned(),
        Row::Start(i) => extra::STARTS[i].values.get(index).map_or(String::new(), |v| {
            // (What a DualSense's touchpad presses, by the name that is on the button and in the player's language.)
            let button = v.1.strip_prefix("look.padbind.button.").and_then(controls::playstations_name);
            button.unwrap_or_else(|| super::picture::value_name(extra::STARTS[i].key, v.0, v.1))
        }),
        _ => controls::text_of(row, index),
    }
}

/// What the row does now, or why it does nothing.
fn status_of(s: &State, row: Row, shown: usize) -> String {
    match row {
        Row::Option(o) if pending(s, row) => format!("{} {}", tr("menu.this_run", "This run:"), text_of(s, row, menu::index(s.opts[o].running))),
        Row::Option(o) if generated::is_locked(s, o) => generated::why_locked().to_owned(),
        Row::Option(o) if matches!(s.opts[o].def.key, "frame_generation" | "frame_generator") => of_generation(&crate::render::generate::says()),
        Row::Option(o) if s.opts[o].def.key == RT_MODE => {
            let dear = menu::pick(shown).is_some_and(|i| s.opts[o].def.choices[i].value > leviak_game::presets::RT_FULL);
            // (What Windows gives a program of a card of 8 GB is a little less than that.)
            let small = crate::render::figures::memory().is_some_and(|[[_, own], _]| super::small_card(own));
            if dear && small { tr("deluxe.rt_preset.small", "This card has little memory: this mode takes more of it.").to_owned() } else { String::new() }
        }
        Row::Option(o) if s.opts[o].def.key == "path_tracing" => of_paths(&crate::render::smooth::paths::stands()),
        Row::Option(o) => super::ours_status(s.opts[o].def.target),
        Row::Start(i) if extra::STARTS[i].key == "hdr" => of_hdr(crate::render::hdr::stands()),
        Row::Start(i) => super::lighting::rays_note(s, extra::STARTS[i].key).map_or(String::new(), |note| extra::name(note).to_owned()),
        _ => String::new(),
    }
}

fn of_hdr(stands: crate::render::hdr::Stands) -> String {
    use crate::render::hdr::Stands::*;
    match stands {
        Off => String::new(),
        On(most) => i18n::format("deluxe.hdr.on", &[&(most.round() as u32)]),
        Without => tr("deluxe.hdr.without", "HDR is not on in Windows for this screen: turn it on there and start the game again.").to_owned(),
        Gone => tr("deluxe.hdr.gone", "Windows shows no HDR on this screen now: the picture is brought to ordinary colours until it does.").to_owned(),
    }
}

fn of_paths(stands: &crate::render::smooth::paths::Stands) -> String {
    use crate::render::smooth::paths::Stands::*;
    match stands {
        Off => String::new(),
        Waits => tr("deluxe.path_tracing.waits", "Waiting for the game's next lit picture.").to_owned(),
        Works([across, down]) => i18n::format("deluxe.path_tracing.works", &[across, down]),
        NoRays => tr("deluxe.path_tracing.no_rays", "Not working: ray tracing is off, or this card has none. The game's own light stays.").to_owned(),
        NoLight => tr("deluxe.path_tracing.no_light", "Not working: the game traced no light of its own for this picture. The game's own light stays.").to_owned(),
        Other => tr("deluxe.path_tracing.other", "Not working with this quality of global illumination: try another. The game's own light stays.").to_owned(),
        Memory(mib) => i18n::format("deluxe.path_tracing.memory", &[mib]),
        Not(why) => i18n::format("deluxe.path_tracing.cannot", &[why]),
    }
}

fn of_generation(stands: &crate::render::generate::Stands) -> String {
    use crate::render::generate::Stands::*;
    match stands {
        Off => tr("deluxe.fg.off", "No frames are generated.").to_owned(),
        Makes { times, by, instead: None } => i18n::format("deluxe.fg.makes", &[times, by]),
        Makes { times, by, instead: Some((who, _)) } => i18n::format("deluxe.fg.instead", &[times, by, who]),
        Rests => tr("deluxe.fg.rests", "It rests while a cutscene plays.").to_owned(),
        NoUpscaler => tr("deluxe.fg.upscaler", "It needs FSR or XeSS as the upscaler.").to_owned(),
        Cannot { who, .. } => i18n::format("deluxe.fg.cannot", &[who]),
        GaveUp { who, .. } => i18n::format("deluxe.fg.gave_up", &[who]),
    }
}

/// Text that is all in capitals, as a name among others.
fn calm(text: &str) -> String {
    const KEPT: [&str; 11] = ["HDR", "FSR", "HUD", "FPS", "AMD", "RAM", "VRAM", "FOV", "GPU", "CPU", "INT8"];
    if text.chars().any(char::is_lowercase) {
        return text.to_owned();
    }
    let word = |(n, w): (usize, &str)| {
        if KEPT.contains(&w.trim_matches(|c: char| !c.is_alphanumeric())) {
            return w.to_owned();
        }
        let low = w.to_lowercase();
        let mut letters = low.chars();
        match letters.next() {
            Some(first) if n == 0 => first.to_uppercase().chain(letters).collect(),
            _ => low,
        }
    };
    text.split(' ').enumerate().map(word).collect::<Vec<_>>().join(" ")
}

/// What the menu says of a row in words of its own, where those of the catalogs speak of NVIDIA's.
pub(super) fn own_words(key: &str, what: &str) -> Option<&'static str> {
    i18n::lookup(&format!("deluxe.{key}.{what}"))
}

fn label_of(s: &State, row: Row) -> String {
    match row {
        Row::View => return i18n::text(if wide() { "deluxe.view.simple" } else { "deluxe.view.wide" }).to_owned(),
        Row::Deed(i) => return i18n::text(&format!("{}.label", DEEDS[i])).to_owned(),
        _ => {}
    }
    if !matches!(row, Row::Option(_) | Row::Start(_)) {
        return controls::label_of(s, row);
    }
    let own = own_words(key_of(s, row), "label");
    calm(own.unwrap_or_else(|| match row {
        Row::Option(o) => menu::setting_label(s.opts[o].def),
        Row::Start(i) => extra::words(extra::STARTS[i].key, "label"),
        _ => "",
    }))
}

fn about_of(s: &State, row: Row) -> String {
    match row {
        Row::View => return i18n::text(if wide() { "deluxe.view.simple_about" } else { "deluxe.view.wide_about" }).to_owned(),
        Row::Deed(i) if DEEDS[i].ends_with("_folder") => return super::tools::folder_in_use(DEEDS[i] == "look.cache_folder"),
        Row::Deed(i) => return i18n::text(&format!("{}.about", DEEDS[i])).replace("{0}", "leviak-settings-export.ini"),
        _ => {}
    }
    if !matches!(row, Row::Option(_) | Row::Start(_)) {
        return controls::about_of(row);
    }
    let own = own_words(key_of(s, row), "about");
    calm(own.unwrap_or_else(|| match row {
        Row::Option(o) => menu::setting_about(s.opts[o].def),
        Row::Start(i) => extra::words(extra::STARTS[i].key, "about"),
        _ => "",
    }))
}

/// When a change counts.
fn when_of(s: &State, row: Row) -> When {
    match row {
        Row::Option(o) => s.opts[o].def.when,
        Row::Start(i) if extra::STARTS[i].key != "advisor" && extra::live_row(extra::STARTS[i].key) || extra::STARTS[i].store == extra::Store::Controls => When::Now,
        Row::Start(i) if extra::STARTS[i].key == "prompts" && leviak_input::truekeys::on() => When::Now,
        Row::Start(i) if extra::STARTS[i].key == "ds_haptics" && leviak_input::dualsense::haptics_change_at_once() => When::Now,
        // (Its notices are given once, when the game begins.)
        Row::Start(i) if extra::STARTS[i].key == "advisor" => When::Start(""),
        Row::Start(i) => ours::when(extra::STARTS[i].key).unwrap_or(When::Start("")),
        _ => When::Now,
    }
}

fn page_of(def: &Setting) -> usize {
    let rest = if def.page == Page::Untested { ADVANCED } else { GAME };
    ROWS.iter().position(|rows| rows.contains(&def.key)).unwrap_or(rest)
}

/// The rows of a category, in its order.
fn on_page(s: &State, page: usize) -> Vec<Row> {
    if page == CONTROLS {
        let ready = |row: &Row| !matches!(row, Row::Start(i) if ready::not_ready(s, super::look::Item::Start(*i)).is_some());
        let place = &s.menu.leviak;
        let all = controls::rows(place.list, wide(), leviak_input::truekeys::on(), leviak_input::pad_is_playstations(), place.profiles.len());
        let last = (place.list == controls::List::Main).then_some(Row::View);
        return all.into_iter().filter(ready).chain(last).collect();
    }
    let there = |def: &Setting| !LEFT_OUT.contains(&def.key);
    let mut rows: Vec<Row> = (0..s.opts.len()).filter(|&o| s.opts[o].ready && there(s.opts[o].def) && page_of(s.opts[o].def) == page).map(Row::Option).collect();
    if let Some(order) = ROWS.get(page).copied().or(Some(&[])) {
        let kept = order.iter().filter(|key| !s.opts.iter().any(|o| o.def.key == **key)).filter_map(|key| extra::start(key));
        rows.extend(kept.filter(|&i| ready::not_ready(s, super::look::Item::Start(i)).is_none()).map(Row::Start));
        rows.sort_by_key(|&row| order.iter().position(|&key| key == key_of(s, row)).unwrap_or(usize::MAX));
    }
    if wide() || page == PANEL {
        let more = MORE.iter().filter(|m| m.0 == page).flat_map(|m| m.1).filter_map(|key| extra::start(key));
        rows.extend(more.filter(|&i| ready::not_ready(s, super::look::Item::Start(i)).is_none() && !super::advanced::waiting(i)).map(Row::Start));
    }
    if !wide() {
        rows.retain(|&row| SIMPLE.contains(&key_of(s, row)));
        if page == GAME {
            rows.push(Row::Deed(RESET_ALL));
        }
    } else if page == TOOLS {
        rows.splice(0..0, (0..=RESET_ALL).map(Row::Deed));
    }
    if page == GAME {
        rows.insert(0, Row::Deed(MAP));
        rows.extend([AWARDS, QUIT].map(Row::Deed));
    }
    if !rows.is_empty() {
        rows.push(Row::View);
    }
    rows
}

fn shown_pages(s: &State) -> Vec<usize> {
    ORDER.into_iter().filter(|&page| page == CONTROLS || !on_page(s, page).is_empty()).collect()
}

fn count(s: &State, page: usize) -> usize {
    on_page(s, page).len()
}

/// The page of the controls shows another of its lists; the first one keeps its place.
fn open_list(s: &mut State, list: controls::List) {
    let place = &mut s.menu.leviak;
    if place.list == controls::List::Main {
        place.outer = [place.cursor[CONTROLS], place.top[CONTROLS]];
    }
    [place.cursor[CONTROLS], place.top[CONTROLS]] = if list == controls::List::Main { place.outer } else { [0, 0] };
    if list == controls::List::Profiles {
        place.profiles = controls::profiles();
    }
    place.list = list;
    place.sure = None;
    settle(s);
}

/// Whether the page shows a list that Back leaves.
fn in_a_list(s: &State) -> bool {
    s.menu.leviak.page == CONTROLS && s.menu.leviak.list != controls::List::Main
}

/// The second time it is asked for it is done. What the menu says of it, if it was done.
fn twice(s: &mut State, was: Option<(Row, bool)>, row: Row, gone: bool, does: impl FnOnce(&State) -> String) {
    let done = was == Some((row, gone));
    s.menu.leviak.sure = (!done).then_some((row, gone));
    s.menu.note = Some(if done { does(s) } else { i18n::text("deluxe.reset.again").to_owned() });
}

/// Enter on a row.
fn confirm(s: &mut State, row: Row, was: Option<(Row, bool)>) {
    match row {
        Row::Option(o) if generated::is_locked(s, o) => s.menu.note = Some(generated::why_locked().to_owned()),
        _ if locked(s, row) => s.menu.note = Some(tr("menu.badge.locked", "LOCKED").to_owned()),
        Row::Open(list) => open_list(s, list),
        Row::View => other_view(s),
        Row::Deed(i @ (RESET_ALL | QUIT)) => {
            let done = was == Some((row, false));
            s.menu.leviak.sure = (!done).then_some((row, false));
            if done { do_it(s, i) } else { s.menu.note = Some(i18n::text(if i == QUIT { "notice.quit.again" } else { "deluxe.reset.again" }).to_owned()) }
        }
        Row::Deed(i) => do_it(s, i),
        Row::Bind(i) => menu::start_key(s, controls::Which::Bind, i, false),
        Row::Own(i) => menu::start_key(s, controls::Which::Own, i, false),
        Row::Program(i) => menu::start_key(s, controls::Which::Program, i, false),
        Row::Reset(of) => twice(s, was, row, false, |_| controls::reset(of)),
        Row::Profile(_) => twice(s, was, row, false, |s| controls::of_profiles(s, row, false)),
        Row::Save | Row::Folder => {
            s.menu.note = Some(controls::of_profiles(s, row, false));
            s.menu.leviak.profiles = controls::profiles();
        }
        _ => {
            s.menu.leviak.editing = Some(key_of(s, row));
            s.menu.edit = Some(value_of(s, row));
        }
    }
}

/// Space, or X on a pad: one more key, or a profile away.
fn more(s: &mut State, row: Row, was: Option<(Row, bool)>) {
    match row {
        Row::Bind(i) => menu::start_key(s, controls::Which::Bind, i, true),
        Row::Own(i) => menu::start_key(s, controls::Which::Own, i, true),
        Row::Profile(_) => {
            twice(s, was, row, true, |s| controls::of_profiles(s, row, true));
            s.menu.leviak.profiles = controls::profiles();
        }
        _ => {}
    }
}

fn step_page(s: &mut State, forward: bool) {
    let shown = shown_pages(s);
    let at = shown.iter().position(|&p| p == s.menu.leviak.page).unwrap_or(0);
    s.menu.leviak.page = shown[if forward { at + 1 } else { at + shown.len() - 1 } % shown.len()];
}

/// The list goes along with the cursor.
fn settle(s: &mut State) {
    let page = s.menu.leviak.page;
    let n = count(s, page);
    let place = &mut s.menu.leviak;
    place.cursor[page] = place.cursor[page].min(n.saturating_sub(1));
    let at = place.cursor[page];
    place.top[page] = place.top[page].clamp((at + 1).saturating_sub(VISIBLE), at);
}

/// A value being chosen is given up where its row is no longer the one under the cursor: the list can change meanwhile.
pub(super) fn check_edit(s: &mut State) {
    settle(s);
    let page = s.menu.leviak.page;
    let row = on_page(s, page).get(s.menu.leviak.cursor[page]).copied();
    let holds = matches!((s.menu.edit, row), (Some(e), Some(r)) if e < values(s, r) && s.menu.leviak.editing == Some(key_of(s, r)));
    if !holds {
        s.menu.edit = None;
    }
}

/// What was pressed does what it does in 3.2's menu.
pub(super) fn act_on(s: &mut State, act: u32) {
    check_edit(s);
    let page = s.menu.leviak.page;
    let (n, at) = (count(s, page), s.menu.leviak.cursor[page]);
    s.menu.note = None;
    let sure = s.menu.leviak.sure.take();
    if let Some(edit) = s.menu.edit {
        let Some(&row) = on_page(s, page).get(at) else {
            s.menu.edit = None;
            return;
        };
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some(stepped(s, row, edit, false));
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some(stepped(s, row, edit, true));
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            set(s, row, edit);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 && n > 0 {
        s.menu.leviak.cursor[page] = (at + n - 1) % n;
    } else if act & DOWN != 0 && n > 0 {
        s.menu.leviak.cursor[page] = (at + 1) % n;
    } else if act & (LEFT | PREV_PAGE) != 0 {
        step_page(s, false);
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        step_page(s, true);
    } else if act & CONFIRM != 0 {
        if let Some(&row) = on_page(s, page).get(at) {
            confirm(s, row, sure);
        }
    } else if act & RESET != 0 && !in_a_list(s) {
        other_view(s);
    } else if act & RESET != 0 {
        if let Some(&row) = on_page(s, page).get(at) {
            more(s, row, sure);
        }
    } else if act & BACK != 0 && in_a_list(s) {
        open_list(s, controls::List::Main);
    } else if act & BACK != 0 {
        menu::close(s);
        return;
    }
    settle(s);
}

/// Whether a row of the F1 menu is of NVIDIA's cards alone.
pub(super) fn of_nvidia(s: &State, item: super::look::Item) -> bool {
    use super::look::Item;
    let key = match item {
        Item::Opt(o) => s.opts[o].def.key,
        Item::Start(i) => extra::STARTS[i].key,
        Item::Neural(_) | Item::Heap => return true,
        _ => return false,
    };
    LEFT_OUT.contains(&key) || key.starts_with("mfg_")
}

/// Whether value `index` of option `o` is offered ([`offered`]), for the F1 menu.
pub(super) fn offers(s: &State, o: usize, index: usize) -> bool {
    offered(s, Row::Option(o), index)
}

/// This edition is for AMD's cards: NVIDIA's choices are not offered. (Of generated pictures: [`generated::offers`].)
fn offered(s: &State, row: Row, index: usize) -> bool {
    match row {
        Row::Option(o) => {
            let pick = menu::pick(index);
            pick.is_none_or(|i| s.opts[o].def.choices.get(i).is_some_and(|c| c.text != "dlss")) && generated::offers(s, o, pick)
        }
        // (There is one way to trace here: the other word stays good in the file.)
        // (And the panel of F9 has two sizes: its "large" is its "medium".)
        Row::Start(i) => {
            let gone = [("ray_tracing", "software"), ("perf_overlay", "large")];
            !extra::STARTS[i].values.get(index).is_some_and(|v| gone.contains(&(extra::STARTS[i].key, v.0))) && index < extra::offered(s, i)
        }
        _ => true,
    }
}

/// The next value that is offered, or the one before.
fn stepped(s: &State, row: Row, from: usize, forward: bool) -> usize {
    let all = values(s, row);
    let by = if forward { 1 } else { all - 1 };
    (1..=all).map(|n| (from + n * by) % all).find(|&i| offered(s, row, i)).unwrap_or(from)
}

/// Whether nothing can be chosen for option `o` now: a variable says it, or Leviak FG makes 3x or 4x and it is the row of who makes the 2x.
pub(super) fn is_fixed(s: &State, o: usize) -> bool {
    s.opts[o].env.is_some() || generated::is_locked(s, o)
}

fn locked(s: &State, row: Row) -> bool {
    match row {
        Row::Option(o) => is_fixed(s, o),
        Row::Start(i) => extra::fixed(i),
        _ => false,
    }
}

fn pending(s: &State, row: Row) -> bool {
    match row {
        Row::Option(o) => !locked(s, row) && matches!(s.opts[o].def.when, When::Start(_)) && s.opts[o].wanted != s.opts[o].running,
        _ => false,
    }
}

/// What a row says of when it counts: only what waits for another start, or cannot be changed. (The rest is in the text below.)
fn badge(s: &State, row: Row) -> Option<Badge> {
    if locked(s, row) {
        return Some(Badge::Locked(tr("menu.badge.locked", "LOCKED")));
    }
    if pending(s, row) {
        return Some(Badge::Pending(tr("menu.badge.pending", "NEXT START")));
    }
    matches!(when_of(s, row), When::Start(_)).then_some(Badge::Restart)
}

/// Whether the player chose another value than the one it has by itself.
fn changed(s: &State, row: Row) -> bool {
    match row {
        Row::Option(o) => s.opts[o].wanted.is_some(),
        Row::Start(i) => extra::shown(s, i) != extra::default_of(&extra::STARTS[i]),
        _ => false,
    }
}

/// Value `shown` of a row as a drawing: yes or no as a switch, few values as steps, numbers and long lists as a bar.
fn graph_of(s: &State, row: Row, shown: usize) -> Graph {
    const FEW: usize = 9;
    if matches!(row, Row::Bind(_) | Row::Own(_) | Row::Program(_)) {
        return Graph::Key;
    }
    // (Names, of which none is more than another.)
    if matches!(key_of(s, row), "language" | "monitor" | "adapter") {
        return Graph::None;
    }
    // The values that are choices, and which of them counts: an option's default is one of the others.
    let is_option = matches!(row, Row::Option(_));
    let all: Vec<usize> = (usize::from(is_option)..values(s, row)).filter(|&i| offered(s, row, i)).collect();
    let mut at = all.iter().position(|&i| i == shown);
    if let (Row::Option(o), None) = (row, at) {
        let opt = &s.opts[o];
        let usual = |i: usize| {
            let choice = &opt.def.choices[i];
            match (opt.def.target.layer_default(), opt.title) {
                (Some(word), _) => word == choice.text,
                (None, Some(now)) => (now - choice.value).abs() < 1e-4,
                _ => false,
            }
        };
        at = all.iter().position(|&i| menu::pick(i).is_some_and(usual));
    }
    let texts: Vec<String> = all.iter().map(|&i| text_of(s, row, i)).collect();
    if let [a, b] = &texts[..] {
        let (yes, no) = (tr("menu.choice.on", "on"), tr("menu.choice.off", "off"));
        if (a == yes && b == no) || (a == no && b == yes) {
            return at.map_or(Graph::Steps(2, None), |at| Graph::Switch(texts[at] == yes));
        }
    }
    // Numbers stand in their own order, whatever the list's is.
    let number = |text: &str| text.trim_end_matches(|c: char| !c.is_ascii_digit()).trim().parse::<f64>().ok();
    let numbers: Option<Vec<f64>> = texts.iter().map(|t| number(t)).collect();
    if let (Some(numbers), Some(at)) = (&numbers, at)
        && numbers.len() > 2
    {
        let rank = numbers.iter().filter(|n| **n < numbers[at]).count();
        return if numbers.len() > FEW { Graph::Bar(rank as f32 / (numbers.len() - 1) as f32) } else { Graph::Steps(numbers.len(), Some(rank)) };
    }
    match (all.len(), at) {
        (0 | 1, _) => Graph::None,
        (n, at) if n <= FEW => Graph::Steps(n, at),
        (n, Some(at)) => Graph::Bar(at as f32 / (n - 1) as f32),
        _ => Graph::None,
    }
}

fn hints(s: &State) -> Vec<(&'static str, &'static str)> {
    if menu::rebinding(s).is_some() {
        return vec![
            (tr("menu.key.any", "Key / Mouse 1-5"), tr("menu.hint.bind", "bind")),
            ("Esc", tr("menu.hint.cancel", "cancel")),
            (tr("menu.key.delete", "Delete"), tr("menu.hint.clear", "clear")),
        ];
    }
    if s.menu.edit.is_some() {
        return vec![
            ("\u{2190} \u{2192}", tr("menu.hint.choose", "choose")),
            ("A / Enter", tr("menu.hint.set", "set")),
            ("B / Esc", tr("menu.hint.cancel", "cancel")),
        ];
    }
    let mut all = vec![
        ("\u{2191} \u{2193}", tr("menu.hint.move", "move")),
        ("\u{2190} \u{2192} / LB RB", tr("menu.hint.tab", "category")),
        ("A / Enter", tr("menu.hint.change", "change")),
    ];
    if in_a_list(s) {
        if matches!(s.menu.leviak.list, controls::List::Keys(_) | controls::List::OwnKeys) {
            all.push(("X / Space", i18n::text("deluxe.hint.add")));
        }
        all.push(("B / Esc", i18n::text("deluxe.hint.back")));
        return all;
    }
    all.push(("X / Space", i18n::text(if wide() { "deluxe.view.simple" } else { "deluxe.view.wide" })));
    all.push(("B / Esc", tr("menu.hint.close", "close")));
    all
}

fn view_of(s: &State) -> View {
    let page = s.menu.leviak.page;
    let [name_key, name, about_key, about] = CATEGORIES[page];
    let made = crate::render::figures::made(size_of(OUTPUT.load(Relaxed)));
    let mut chain = Vec::new();
    if let Some((upscaler, [w, h])) = made.upscaler {
        chain.push((format!("{w}x{h}"), neon::TEXT));
        chain.push((upscaler.to_uppercase(), neon::LINK));
    }
    if made.output[0] > 0 {
        chain.push((format!("{}x{}", made.output[0], made.output[1]), neon::IVORY));
    }
    let waiting = (0..s.opts.len()).filter(|&o| s.opts[o].ready && pending(s, Row::Option(o))).count();
    let total = count(s, page);
    let (first, at) = (s.menu.leviak.top[page], s.menu.leviak.cursor[page]);
    let mut v = View {
        subtitle: format!("{}  \u{00B7}  Xbox Series {}", tr("menu.brand.settings", "Engine settings"), if menu::series_s(s) { "S" } else { "X" }),
        chain,
        pending: (waiting > 0).then(|| format!("{}: {waiting}", tr("menu.restart_needed", "Restart to apply"))),
        categories: shown_pages(s).into_iter().map(|p| (p, tr(CATEGORIES[p][0], CATEGORIES[p][1]), p == page)).collect(),
        title: if in_a_list(s) { s.menu.leviak.list.name() } else { tr(name_key, name) },
        about_title: if in_a_list(s) { "" } else { tr(about_key, about) },
        first,
        selected: at,
        total,
        hints: hints(s),
        ..View::default()
    };
    let note = |usual: String| s.menu.note.clone().map_or((usual, neon::DIM), |note| (note, neon::IVORY));
    let list = on_page(s, page);
    if let (CONTROLS, controls::List::Keys(situation)) = (page, s.menu.leviak.list) {
        v.rows = controls::key_rows(s, situation, first);
        if let Some(&row) = list.get(at) {
            (v.name, v.about) = (label_of(s, row), about_of(s, row));
            v.effect = (i18n::text("deluxe.bind.effect").to_owned(), neon::DIM);
            v.status = (s.menu.note.clone().unwrap_or_else(|| controls::status(row)), neon::IVORY);
            v.value = v.rows.get(at - first.min(at)).map_or_else(String::new, |r| r.value.clone());
        }
        return v;
    }
    for (i, &row) in list.iter().enumerate().skip(first).take(VISIBLE) {
        let edit = s.menu.edit.filter(|_| i == at);
        let shown = edit.unwrap_or_else(|| value_of(s, row));
        let said = match row {
            Row::Option(o) => s.opts[o].env.as_ref().map(|(text, _)| text.clone()),
            _ => controls::said(s, row),
        };
        let chosen = values(s, row) > 0;
        v.rows.push(RowView {
            label: label_of(s, row),
            value: said.unwrap_or_else(|| {
                let text = text_of(s, row, shown);
                if edit.is_none() && key_of(s, row) == RT_MODE && crate::settings::rt_by_hand() { i18n::format("deluxe.rt_preset.custom", &[&text]) } else { text }
            }),
            badge: chosen.then(|| badge(s, row)).flatten(),
            arrows: chosen && !locked(s, row),
            editing: edit.is_some() || controls::waits(s, row),
            graph: if locked(s, row) { Graph::None } else { graph_of(s, row, shown) },
            changed: changed(s, row),
            quiet: edit.is_none() && (locked(s, row) || (matches!(row, Row::Option(_) | Row::Start(_)) && !changed(s, row)) || (matches!(row, Row::Pad(_)) && shown == 0)),
        });
    }
    if let Some(&row) = list.get(at) {
        v.name = label_of(s, row);
        v.about = about_of(s, row);
        if values(s, row) > 0 {
            v.value = v.rows.get(at - first.min(at)).map_or_else(String::new, |r| r.value.clone());
        }
        v.effect = match when_of(s, row) {
            When::Now => (tr("menu.effect.now", "Applies at once.").to_owned(), neon::DIM),
            When::Start(_) => (tr("deluxe.effect.start", "Saved now; applies the next time the game starts.").to_owned(), neon::AMBER),
            _ => (tr("menu.effect.reset", "Applies at once; the renderer makes its resources again.").to_owned(), neon::DIM),
        };
        v.status = note(status_of(s, row, s.menu.edit.unwrap_or_else(|| value_of(s, row))));
    }
    v
}

fn size_of(packed: u64) -> [u32; 2] {
    [(packed >> 32) as u32, packed as u32]
}

/// The menu as it stands, painted with the next picture.
pub(super) fn show(s: &State) {
    let scene = view::draw(&view_of(s));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&scene) {
        return;
    }
    *last = Some(scene.clone());
    drop(last);
    overlay::show_docked(Arc::new(move |w, h| {
        OUTPUT.store(u64::from(w) << 32 | u64::from(h), Relaxed);
        let scale = view::scale([w, h]);
        let drawn = raster(&scene, scale);
        let size = [drawn.width, drawn.height];
        let least = |colour| if glass_wanted() { of_glass(view::GLASS, colour) } else { view::COVERS };
        let covers = |i: usize, colour| (255.0 * least(colour) * slashed(size, view::CUT * scale, i as u32 % size[0], i as u32 / size[0])).round() as u8;
        Some((drawn.width, drawn.height, drawn.pixels.iter().enumerate().map(|(i, &[r, g, b])| [r, g, b, covers(i, [r, g, b])]).collect()))
    }));
}

/// The menu is of glass, unless `LEVIAK_PC_GLASS=0`.
fn glass_wanted() -> bool {
    static WANTED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LEVIAK_PC_GLASS").map_or(true, |v| v.trim() != "0"));
    *WANTED
}

/// How many pixels its corners are cut by when it is so large, if it is of glass.
pub(super) fn glass([width, _]: [u32; 2]) -> Option<f32> {
    glass_wanted().then_some(view::CUT * width as f32 / view::WIDTH)
}

/// It is open and stands where the panels of the left upper corner are.
pub(crate) fn covers_the_left() -> bool {
    overlay::docked()
}

/// A place on the picture (in parts of it) in the menu's own units.
fn on_menu([x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let [w, h] = size_of(OUTPUT.load(Relaxed));
    if w == 0 || h == 0 {
        return None;
    }
    let scale = view::scale([w, h]);
    let size = ((view::WIDTH * scale).round() as u32, (view::HEIGHT * scale).round() as u32);
    let at = overlay::docked_at(size, (w, h));
    Some([(x * w as f32 - at.0 as f32) / scale, (y * h as f32 - at.1 as f32) / scale])
}

/// The mouse over the menu: the row under it is picked, a click acts, the wheel moves, the right button goes back. Whether something changed.
pub(super) fn mouse(s: &mut State) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RBUTTON};
    let (clicks, notches) = (mouse::take_menu_clicks(), mouse::take_menu_wheel());
    if menu::rebinding(s).is_some() {
        return false;
    }
    let mut changed = false;
    for _ in 0..notches.unsigned_abs().min(8) {
        act_on(s, match (s.menu.edit.is_some(), notches > 0) {
            (false, true) => UP,
            (false, false) => DOWN,
            (true, true) => RIGHT,
            (true, false) => LEFT,
        });
        changed = true;
    }
    let hit = |s: &State, at| {
        let page = s.menu.leviak.page;
        view::hit(at, shown_pages(s).len(), (count(s, page) - s.menu.leviak.top[page].min(count(s, page))).min(VISIBLE))
    };
    let cursor = super::look::cursor_part().and_then(on_menu);
    let moved = std::mem::replace(&mut s.menu.leviak.last, cursor).is_some_and(|was| Some(was) != cursor);
    if moved
        && s.menu.edit.is_none()
        && let Some(Hit::Row(slot, _)) = cursor.and_then(|at| hit(s, at))
    {
        let page = s.menu.leviak.page;
        let row = s.menu.leviak.top[page] + slot;
        if s.menu.leviak.cursor[page] != row {
            s.menu.leviak.cursor[page] = row;
            s.menu.note = None;
            changed = true;
        }
    }
    for ((x, y), (w, h)) in clicks {
        if w <= 0 || h <= 0 {
            continue;
        }
        if let Some(what) = on_menu([x as f32 / w as f32, y as f32 / h as f32]).and_then(|at| hit(s, at)) {
            click(s, what);
            changed = true;
            if !s.menu.open {
                return true;
            }
        }
    }
    // SAFETY: a plain question.
    let down = cursor.is_some() && unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON)) } < 0;
    if s.menu.leviak.right.replace(down) == Some(true) && !down {
        act_on(s, BACK);
        changed = true;
    }
    changed
}

fn click(s: &mut State, what: Hit) {
    match what {
        Hit::Close => menu::close(s),
        Hit::Category(i) => {
            s.menu.edit = None;
            s.menu.note = None;
            if let Some(&page) = shown_pages(s).get(i) {
                // (A click on the page that is open leaves its list.)
                if page == CONTROLS && in_a_list(s) {
                    open_list(s, controls::List::Main);
                }
                s.menu.leviak.page = page;
                settle(s);
            }
        }
        Hit::Row(slot, spot) => {
            let page = s.menu.leviak.page;
            let row = s.menu.leviak.top[page] + slot;
            if s.menu.leviak.cursor[page] != row {
                s.menu.edit = None;
                s.menu.leviak.cursor[page] = row;
            }
            match spot {
                Spot::Previous | Spot::Next if on_page(s, page).get(row).is_some_and(|&row| values(s, row) > 0) => {
                    let Some(&row) = on_page(s, page).get(row) else { return };
                    // (A preset changes many rows: it is chosen first, and then set.)
                    if matches!(row, Row::Start(i) if super::picture::is_preset(i)) {
                        return act_on(s, CONFIRM);
                    }
                    if locked(s, row) {
                        return;
                    }
                    s.menu.edit = None;
                    let to = stepped(s, row, value_of(s, row), spot == Spot::Next);
                    set(s, row, to);
                }
                _ => act_on(s, CONFIRM),
            }
        }
    }
}

/// Opened anew: a button held now is no click.
pub(super) fn opened(s: &mut State) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    super::picture::set_pending(None);
    s.menu.edit = None;
    if s.menu.leviak.list != controls::List::Main {
        open_list(s, controls::List::Main);
    }
    s.menu.leviak.last = None;
    s.menu.leviak.right = None;
    settle(s);
}

#[cfg(test)]
mod schema;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::panels::f1::{Opt, SETTINGS, file, menu::Menu};

    /// Which view it is, and whether these pages or those behind them are seen, is one thing for the whole program: tests that go by it take turns.
    pub(crate) fn turn() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(in crate::panels::f1) fn state() -> State {
        let opts = SETTINGS.iter().map(|def| Opt { def, wanted: None, running: None, title: None, env: None, ready: true }).collect();
        State { path: std::env::temp_dir().join("no-such-settings.ini"), file: file::File::parse(""), opts, menu: Menu::default(), live: true }
    }

    #[test]
    fn every_row_named_is_there_and_every_option_is_somewhere() {
        let _turn = turn();
        choose_view(true);
        let s = state();
        for key in ROWS.iter().copied().flatten().chain(MORE.iter().flat_map(|m| m.1)).chain(SIMPLE) {
            assert!(SETTINGS.iter().any(|def| def.key == *key) || extra::start(key).is_some(), "{key} is no row");
        }
        let shown: Vec<_> = (0..CONTROLS).flat_map(|page| on_page(&s, page)).map(|row| key_of(&s, row)).collect();
        for def in SETTINGS.iter().filter(|def| !LEFT_OUT.contains(&def.key)) {
            assert_eq!(shown.iter().filter(|key| **key == def.key).count(), 1, "{}", def.key);
        }
    }

    #[test]
    fn nothing_of_nvidia_s_can_be_chosen() {
        i18n::initialize(Some("es"));
        let s = state();
        for key in ["upscaler", "frame_generator"] {
            let row = Row::Option(s.opts.iter().position(|o| o.def.key == key).unwrap());
            for forward in [true, false] {
                let (mut at, mut seen) = (0, Vec::new());
                loop {
                    at = stepped(&s, row, at, forward);
                    seen.push(text_of(&s, row, at));
                    if at == 0 {
                        break;
                    }
                }
                let seen = seen.join("|");
                assert!(seen.contains("FSR") && seen.to_uppercase().contains("XESS") && !seen.contains("DLSS"), "{key}: {seen}");
            }
            assert!(!label_of(&s, row).contains("DLSS") && !about_of(&s, row).contains("DLSS"), "{key}");
        }
    }

    #[test]
    fn the_ray_tracing_modes_have_names_of_their_own_and_software_is_not_offered() {
        for tag in ["es", "en"] {
            i18n::in_language(tag, || {
                let s = state();
                let row = Row::Option(s.opts.iter().position(|o| o.def.key == RT_MODE).unwrap());
                let names: std::collections::BTreeSet<_> = (0..values(&s, row)).map(|i| text_of(&s, row, i)).collect();
                assert_eq!(names.len(), 6, "{names:?}");
            });
        }
        let s = state();
        let row = Row::Start(extra::start("ray_tracing").unwrap());
        let offers: Vec<_> = (0..values(&s, row)).filter(|&i| offered(&s, row, i)).map(|i| extra::STARTS[extra::start("ray_tracing").unwrap()].values[i].0).collect();
        assert_eq!(offers, ["hardware", "off"]);
    }

    /// What the menu says of the generators and of HDR is there in every language and names what it is about.
    #[test]
    fn what_stands_is_said_in_every_language() {
        use crate::render::{generate::Stands as Fg, hdr::Stands as Hdr};
        let makes = |instead| Fg::Makes { times: 2, by: "FSR".into(), instead };
        for tag in ["cs", "de", "en", "es", "fr", "it", "pl", "pt-BR", "ru", "tr", "zh-CN", "zh-TW"] {
            i18n::in_language(tag, || {
                let gone = || ("XeSS".to_owned(), "no file".to_owned());
                let said = [makes(None), makes(Some(gone())), Fg::Cannot { who: "FSR".into(), why: String::new() }, Fg::GaveUp { who: "FSR".into(), why: String::new() }].map(|f| of_generation(&f));
                assert!(said.iter().all(|t| t.contains("FSR") && !t.contains('{')) && said[1].contains("XeSS") && said[0].contains('2'), "{tag}: {said:?}");
                let said = [Fg::Off, Fg::Rests, Fg::NoUpscaler].map(|f| of_generation(&f));
                assert!(said.iter().all(|t| !t.is_empty()), "{tag}");
                assert!(of_hdr(Hdr::On(800.0)).contains("800") && !of_hdr(Hdr::Gone).is_empty() && !of_hdr(Hdr::Without).is_empty() && of_hdr(Hdr::Off).is_empty(), "{tag}");
            });
        }
    }

    /// The rows of the page with frame generation, by their keys.
    fn row_of(s: &State, key: &str) -> Option<usize> {
        on_page(s, 1).iter().position(|&row| key_of(s, row) == key)
    }

    /// Off, 2x, 3x and 4x are one row in both views; who makes the 2x is a row of the view with everything, and stands still at 3x and 4x. Chosen with the
    /// keys as a player does, kept in the file, and there again after another start.
    #[test]
    fn frame_generation_is_one_row() {
        let _turn = turn();
        i18n::initialize(Some("en"));
        let folder = std::env::temp_dir().join(format!("leviak-one-row-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        let starts = |lines: &str| {
            std::fs::write(&path, format!("[picture]\n{lines}")).unwrap();
            let mut s = state();
            s.path = path.clone();
            crate::settings::load(path.clone());
            super::super::renew(&mut s);
            s.menu.open = true;
            s.menu.leviak.page = 1;
            s
        };
        // What the file says of the three, or `-`.
        let kept = || {
            let text = std::fs::read_to_string(&path).unwrap();
            ["frame_generation", "frame_generator", "frame_generator_2x"].map(|key| text.lines().rev().find_map(|line| line.strip_prefix(&format!("{key} = "))).unwrap_or("-").to_owned()).join(" ")
        };
        let says = |s: &State, key: &str| {
            let row = on_page(s, 1)[row_of(s, key).unwrap()];
            (text_of(s, row, value_of(s, row)), locked(s, row))
        };
        // Enter, the arrows until it is there, Enter.
        let choose = |s: &mut State, key: &str, words: &str| {
            s.menu.leviak.cursor[1] = row_of(s, key).unwrap();
            act_on(s, CONFIRM);
            let row = on_page(s, 1)[s.menu.leviak.cursor[1]];
            for _ in 0..9 {
                if s.menu.edit.is_some_and(|at| text_of(s, row, at) == words) {
                    break;
                }
                act_on(s, RIGHT);
            }
            assert_eq!(s.menu.edit.map(|at| text_of(s, row, at)).as_deref(), Some(words), "{key}");
            act_on(s, CONFIRM);
        };
        let [n2, n3, n4] = ["2x \u{00B7} FSR", "3x \u{00B7} Leviak FG", "4x \u{00B7} Leviak FG"];
        for wide in [false, true] {
            choose_view(wide);
            let s = starts("");
            assert_eq!((row_of(&s, "frame_generation").is_some(), row_of(&s, "frame_generator").is_some()), (true, wide));
            let row = on_page(&s, 1)[row_of(&s, "frame_generation").unwrap()];
            let offers: Vec<_> = (0..values(&s, row)).filter(|&i| offered(&s, row, i)).map(|i| text_of(&s, row, i)).collect();
            assert_eq!(offers, ["off", "2x \u{00B7} XeSS", n3, n4]);
            assert!(says(&s, "frame_generation").0 == offers[1] && !changed(&s, row), "nothing chosen is 2x by XeSS");
            // Whoever has nothing chosen, and 3.4.1's own first file: XeSS comes back.
            for (first, by) in [("", "default"), ("frame_generation = 2x\nframe_generator = xess\n", "xess")] {
                let mut s = starts(first);
                choose(&mut s, "frame_generation", n4);
                assert_eq!(kept(), format!("4x leviak {by}"));
                choose(&mut s, "frame_generation", offers[1].as_str());
                assert_eq!(kept(), format!("2x {by} none"));
            }
            // FSR for 2x, 4x and 3x by Leviak FG, a new start in between, and FSR again.
            let mut s = starts("frame_generation = 2x\nframe_generator = fsr\n");
            assert_eq!(says(&s, "frame_generation"), (n2.into(), false));
            choose(&mut s, "frame_generation", n4);
            assert_eq!((kept().as_str(), says(&s, "frame_generation")), ("4x leviak fsr", (n4.into(), false)));
            choose(&mut s, "frame_generation", n3);
            assert_eq!(kept(), "3x leviak fsr");
            crate::settings::load(path.clone());
            super::super::renew(&mut s);
            assert_eq!(says(&s, "frame_generation").0, n3);
            choose(&mut s, "frame_generation", n2);
            assert_eq!(kept(), "2x fsr none");
            choose(&mut s, "frame_generation", n4);
            choose(&mut s, "frame_generation", "off");
            assert_eq!((kept().as_str(), says(&s, "frame_generation").0.as_str()), ("off fsr none", "off"));
        }
        // (The view with everything.) At 4x the other row says who makes the 2x, why it stands still, and takes nothing.
        let mut s = starts("frame_generation = 2x\nframe_generator = fsr\n");
        assert_eq!(says(&s, "frame_generator"), ("FSR".into(), false));
        choose(&mut s, "frame_generation", n4);
        assert_eq!(says(&s, "frame_generator"), ("FSR".into(), true));
        let at = row_of(&s, "frame_generator").unwrap();
        s.menu.leviak.cursor[1] = at;
        for press in [CONFIRM, CONFIRM] {
            act_on(&mut s, press);
            assert!(s.menu.edit.is_none() && s.menu.note.as_deref() == Some(generated::why_locked()));
        }
        let slot = at - s.menu.leviak.top[1];
        click(&mut s, Hit::Row(slot, Spot::Next));
        assert_eq!(kept(), "4x leviak fsr");
        let row = on_page(&s, 1)[at];
        assert!(matches!(badge(&s, row), Some(Badge::Locked(_))) && status_of(&s, row, 0) == generated::why_locked());
        choose(&mut s, "frame_generation", n2);
        choose(&mut s, "frame_generator", "XeSS");
        assert_eq!((kept().as_str(), says(&s, "frame_generation").0.as_str()), ("2x xess none", "2x \u{00B7} XeSS"));
        // Leviak FG by choice, as 3.4.1 had it: it stays, at 2x too.
        for (first, then) in [("frame_generation = 3x\nframe_generator = leviak\n", "2x leviak -"), ("frame_generation = 4x\nframe_generator = leviak\n", "2x leviak -")] {
            let mut s = starts(first);
            assert_eq!((says(&s, "frame_generation").0.contains("x \u{00B7} Leviak FG"), says(&s, "frame_generator")), (true, ("Leviak FG".into(), true)));
            choose(&mut s, "frame_generation", "2x \u{00B7} Leviak FG");
            assert_eq!((kept().as_str(), says(&s, "frame_generator")), (then, ("Leviak FG".into(), false)));
        }
        // 3.4.1 made 2x of a 3x without Leviak FG, so 2x is what is shown; whoever chooses 3x now has it, with the same word in the file.
        let mut s = starts("frame_generation = 3x\nframe_generator = fsr\n");
        assert_eq!([says(&s, "frame_generation"), says(&s, "frame_generator")], [(n2.into(), false), ("FSR".into(), false)]);
        assert_eq!(kept(), "3x fsr -", "a start writes nothing");
        choose(&mut s, "frame_generation", n3);
        assert_eq!(kept(), "3x leviak fsr");
        // 3.4.1's own menu, used in between, knows no note: 2x by Leviak FG is what is made and shown then, and Enter on the same again leaves it so.
        let mut s = starts("frame_generation = 2x\nframe_generator = leviak\nframe_generator_2x = fsr\n");
        let by_leviak = "2x \u{00B7} Leviak FG";
        assert_eq!([says(&s, "frame_generation"), says(&s, "frame_generator")], [(by_leviak.into(), false), ("Leviak FG".into(), false)]);
        for (key, words) in [("frame_generation", by_leviak), ("frame_generator", "Leviak FG")] {
            choose(&mut s, key, words);
            assert_eq!((kept().as_str(), says(&s, "frame_generation").0.as_str()), ("2x leviak fsr", by_leviak), "{key}");
        }
        // "Reset all" from 4x leaves nothing of it behind, nor of the note.
        let mut s = starts("frame_generation = 4x\nframe_generator = leviak\nframe_generator_2x = fsr\n");
        let both: Vec<usize> = (0..s.opts.len()).filter(|&o| matches!(s.opts[o].def.key, "frame_generation" | "frame_generator")).collect();
        for o in both {
            menu::change(&mut s, o, None);
        }
        assert_eq!((kept().as_str(), says(&s, "frame_generation").0), ("default default none", "2x \u{00B7} XeSS".into()));
        // More than anybody makes here.
        let s = starts("frame_generation = 6x\nframe_generator = leviak\n");
        assert_eq!([says(&s, "frame_generation").0, says(&s, "frame_generator").0], [n4, "Leviak FG"]);
        // Where a variable has another make them, 3x and 4x are not offered: it goes first, and makes 2x.
        let mut s = starts("");
        let by = s.opts.iter().position(|o| o.def.key == "frame_generator").unwrap();
        for (who, most) in [("fsr", 2), ("leviak", 4)] {
            s.opts[by].env = Some((who.into(), 2.0));
            let row = on_page(&s, 1)[row_of(&s, "frame_generation").unwrap()];
            assert_eq!((0..values(&s, row)).filter(|&i| offered(&s, row, i)).count(), most, "{who}");
        }
        choose_view(false);
        crate::settings::load(folder.join("none.ini"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The two rows have a name, a help and a reason of their own in every language, and the low latency beside them says why it rests.
    #[test]
    fn the_rows_of_frame_generation_are_said_in_every_language() {
        use crate::render::low_latency::Stands as Low;
        let _turn = turn();
        choose_view(true);
        let s = state();
        let mut seen = std::collections::BTreeSet::new();
        for (tag, _) in leviak_core::i18n::languages() {
            i18n::in_language(tag, || {
                let [times, by] = ["frame_generation", "frame_generator"].map(|key| on_page(&s, 1)[row_of(&s, key).unwrap()]);
                let (label, help, why) = (label_of(&s, by), about_of(&s, by), generated::why_locked());
                assert!(label.contains("2x") && label != label_of(&s, times), "{tag}: {label}");
                assert!(["XeSS", "FSR", "Leviak FG"].iter().all(|name| help.contains(name)), "{tag}: {help}");
                assert!(["2x", "3x", "4x", "Leviak FG"].iter().all(|word| why.contains(word)), "{tag}: {why}");
                let help = about_of(&s, times).replace('\u{00D7}', "x");
                assert!(["2x", "3x", "4x", "Leviak FG", "FSR", "XeSS"].iter().all(|word| help.contains(word)), "{tag}: {help}");
                let low = [Low::Holds(3), Low::RestsForXess, Low::RestsForGenerated].map(super::super::of_latency);
                assert!(low[0].contains('3') && low[1].contains("XeSS") && low[2].contains("Anti-Lag 2") && low[2].contains("LatencyFleX 2"), "{tag}: {low:?}");
                assert!(seen.insert(label) && seen.insert(why.to_owned()), "{tag}: another language's words");
            });
        }
        choose_view(false);
    }

    #[test]
    fn capitals_are_calmed() {
        assert_eq!([calm("GPU"), calm("FSR 4 INT8 MODEL")], ["GPU", "FSR 4 INT8 model"]);
        assert_eq!([calm("TIPO DE FRAME GEN"), calm("HDR (ACTIVA EL HDR DE WINDOWS)"), calm("Escalador")], ["Tipo de frame gen", "HDR (activa el HDR de windows)", "Escalador"]);
    }

    /// Every category is drawn; as PNG files in `LEVIAK_UI_SNAPSHOT` if that says a folder.
    #[test]
    fn it_walks_edits_and_is_drawn() {
        let _turn = turn();
        choose_view(true);
        i18n::initialize(Some("es"));
        let mut s = state();
        s.menu.open = true;
        opened(&mut s);
        for page in shown_pages(&s) {
            s.menu.leviak.page = page;
            // (Another test can change which rows there are meanwhile: then once more.)
            loop {
                s.menu.leviak.cursor[page] = 0;
                let n = count(&s, page);
                for _ in 0..n {
                    act_on(&mut s, DOWN);
                    let place = &s.menu.leviak;
                    assert!((place.top[page]..place.top[page] + VISIBLE).contains(&place.cursor[page]));
                }
                if count(&s, page) == n {
                    assert_eq!(s.menu.leviak.cursor[page], 0, "all the way round");
                    break;
                }
            }
            let scene = view::draw(&view_of(&s));
            assert!(scene.texts().contains(crate::branding::PRODUCT_NAME));
            s.menu.note = None;
            if let Ok(dir) = std::env::var("LEVIAK_UI_SNAPSHOT") {
                std::fs::write(std::path::Path::new(&dir).join(format!("f10-{page}.png")), crate::panels::leviak::scene::snapshot(&scene, 1.0)).unwrap();
            }
        }
        // The lists behind the page of the controls: opened, gone through, left with Back.
        s.menu.leviak.page = CONTROLS;
        assert!(shown_pages(&s).contains(&CONTROLS), "whoever has the keyboard");
        for (n, row) in on_page(&s, CONTROLS).into_iter().enumerate() {
            let Row::Open(list) = row else { continue };
            (s.menu.leviak.cursor[CONTROLS], s.menu.edit) = (n, None);
            act_on(&mut s, CONFIRM);
            assert_eq!(s.menu.leviak.list, list);
            for (last, name) in [(false, "a"), (true, "b")] {
                if last {
                    act_on(&mut s, UP);
                }
                let scene = view::draw(&view_of(&s));
                if let Ok(dir) = std::env::var("LEVIAK_UI_SNAPSHOT") {
                    let file = format!("f10-controls-{}-{name}.png", controls::key_of(row).rsplit('.').next().unwrap());
                    std::fs::write(std::path::Path::new(&dir).join(file), crate::panels::leviak::scene::snapshot(&scene, 1.0)).unwrap();
                }
            }
            act_on(&mut s, BACK);
            assert!(s.menu.open && s.menu.leviak.list == controls::List::Main && s.menu.leviak.cursor[CONTROLS] == n);
        }
        // What cannot be taken back is asked twice.
        s.menu.leviak.cursor[CONTROLS] = count(&s, CONTROLS) - 2;
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.leviak.sure, Some((Row::Reset(Of::Keys), false)));
        act_on(&mut s, UP);
        assert!(s.menu.leviak.sure.is_none() && s.menu.note.is_none());
        s.menu.leviak.page = 0;
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.edit, Some(0));
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, Some(1));
        act_on(&mut s, BACK);
        assert!(s.menu.edit.is_none() && s.menu.open);
    }

    /// Every row of every page, in both views: each value it offers is taken, and is the one it has then; and it says what it is in every language.
    /// (`LEVIAK_AUDIT_OUT`: the list, for people.)
    #[test]
    fn every_row_takes_every_value_it_offers() {
        let _turn = turn();
        let folder = std::env::temp_dir().join(format!("leviak-menu-audit-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut s = state();
        s.path = folder.join("settings.ini");
        std::fs::write(&s.path, "").unwrap();
        crate::settings::load(s.path.clone());
        let (mut wrong, mut told, mut seen) = (Vec::new(), String::new(), std::collections::BTreeSet::new());
        for wide in [false, true] {
            choose_view(wide);
            for page in ORDER {
                let lists: Vec<controls::List> = if page == CONTROLS {
                    std::iter::once(controls::List::Main).chain(on_page(&s, page).into_iter().filter_map(|row| if let Row::Open(list) = row { Some(list) } else { None })).collect()
                } else {
                    vec![controls::List::Main]
                };
                for list in lists {
                    s.menu.leviak.list = list;
                    let rows = on_page(&s, page);
                    told.push_str(&format!("{}\t{}\t{:?}\t{}\n", if wide { "avanzada" } else { "sencilla" }, CATEGORIES[page][1], list, rows.len()));
                    // (Two rows of one name side by side: a player cannot tell which is which.)
                    for (tag, _) in leviak_core::i18n::languages() {
                        i18n::in_language(tag, || {
                            let mut names = std::collections::BTreeMap::new();
                            for &row in rows.iter().filter(|row| !matches!(row, Row::Profile(_))) {
                                if let Some(other) = names.insert(label_of(&s, row).to_lowercase(), key_of(&s, row)) {
                                    wrong.push(format!("{} and {other} ({tag}): both are {:?}", key_of(&s, row), label_of(&s, row)));
                                }
                            }
                        });
                    }
                    for row in rows {
                        let key = key_of(&s, row);
                        let [es, en] = ["es", "en"].map(|tag| i18n::in_language(tag, || label_of(&s, row)));
                        told.push_str(&format!("\t{key}\t{es}\t{en}\t{:?}\n", when_of(&s, row)));
                        // (What counts at once does not ask for another start. The shape of the picture does, on another screen.)
                        let says = i18n::in_language("en", || about_of(&s, row)).to_lowercase();
                        if !matches!(when_of(&s, row), When::Start(_)) && key != "monitor" && !matches!(row, Row::Deed(_)) && ["next start", "restart to"].iter().any(|w| says.contains(w)) {
                            wrong.push(format!("{key}: it counts at once, and its text says {says:?}"));
                        }
                        // (The panel of F9 has two sizes, small and medium: no row speaks of another.)
                        if page == PANEL && key != "panel_scale" && says.contains("large") {
                            wrong.push(format!("{key}: there is no such size: {says:?}"));
                        }
                        if wide && page != CONTROLS && !matches!(row, Row::View | Row::Deed(_)) && !seen.insert(key) {
                            wrong.push(format!("{key}: twice in the menu"));
                        }
                        for (tag, _) in leviak_core::i18n::languages() {
                            i18n::in_language(tag, || {
                                for text in [label_of(&s, row), about_of(&s, row)] {
                                    let low = text.to_lowercase();
                                    if text.trim().is_empty() || text.contains("deluxe.") || text.contains("look.start") || text.contains("setting.") || text == "?" || low.contains("darner") || low.contains("vodka") {
                                        wrong.push(format!("{key} ({tag}): {text:?}"));
                                    }
                                }
                            });
                        }
                        let n = values(&s, row);
                        // (These write into the player's own files of the controls, or make the engine another one: tests of their own.)
                        if n == 0 || locked(&s, row) || !matches!(row, Row::Option(_) | Row::Start(_)) || matches!(row, Row::Start(i) if extra::STARTS[i].store != extra::Store::Menu || super::super::picture::is_preset(i)) {
                            continue;
                        }
                        let offered: Vec<usize> = (0..n).filter(|&i| offered(&s, row, i)).collect();
                        if offered.len() < 2 {
                            wrong.push(format!("{key}: nothing to choose"));
                        }
                        let before = value_of(&s, row);
                        for &to in &offered {
                            set(&mut s, row, to);
                            if value_of(&s, row) != to {
                                wrong.push(format!("{key}: {} was chosen, {} is there", text_of(&s, row, to), text_of(&s, row, value_of(&s, row))));
                            }
                            if text_of(&s, row, to).trim().is_empty() {
                                wrong.push(format!("{key}: value {to} has no name"));
                            }
                        }
                        set(&mut s, row, before);
                        told.push_str(&format!("\t\t{}\n", offered.iter().map(|&i| text_of(&s, row, i)).collect::<Vec<_>>().join(" | ")));
                    }
                }
                s.menu.leviak.list = controls::List::Main;
            }
        }
        // (What Darner's menu has and this one does not show, and why.)
        choose_view(true);
        let shown: std::collections::BTreeSet<_> = told.lines().filter_map(|line| line.split('\t').nth(1)).filter(|key| !key.is_empty()).map(str::to_owned).collect();
        for (i, start) in extra::STARTS.iter().enumerate().filter(|(_, o)| !shown.contains(o.key)) {
            let why = ready::not_ready(&s, super::super::look::Item::Start(i)).unwrap_or(if super::super::advanced::waiting(i) { "waiting" } else { "it is in no list" });
            told.push_str(&format!("no\t{}\t{}\t{why}\n", start.key, i18n::in_language("en", || extra::words(start.key, "label").to_owned())));
        }
        choose_view(false);
        let _ = std::fs::remove_dir_all(&folder);
        if let Some(out) = std::env::var_os("LEVIAK_AUDIT_OUT") {
            std::fs::write(out, &told).unwrap();
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// Where something is drawn is where the mouse finds it, on every screen; and the whole menu is on the picture.
    #[test]
    fn a_click_lands_on_what_is_drawn() {
        let _turn = turn();
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160), (1024, 768)] {
            OUTPUT.store(u64::from(w) << 32 | u64::from(h), Relaxed);
            let scale = view::scale([w, h]);
            let size = ((view::WIDTH * scale).round() as u32, (view::HEIGHT * scale).round() as u32);
            let at = overlay::docked_at(size, (w, h));
            assert!(at.0 + size.0 <= w && at.1 + size.1 <= h, "{w}x{h}");
            let on = |x: f32, y: f32| on_menu([(at.0 as f32 + x * scale) / w as f32, (at.1 as f32 + y * scale) / h as f32]).and_then(|p| view::hit(p, 12, VISIBLE));
            assert_eq!(on(677.0, 51.0), Some(Hit::Close), "{w}x{h}");
            for i in 0..12 {
                assert_eq!(on(60.0, 141.0 + 45.0 * i as f32), Some(Hit::Category(i)), "{w}x{h}");
            }
            for i in 0..VISIBLE {
                let y = 197.0 + 54.0 * i as f32;
                assert_eq!([439.0, 655.0, 300.0].map(|x| on(x, y)), [Spot::Previous, Spot::Next, Spot::Body].map(|spot| Some(Hit::Row(i, spot))), "{w}x{h}");
            }
            assert_eq!(on(400.0, 780.0), None);
        }
    }

    /// The menu over pictures of several sizes, as raw texels in `LEVIAK_UI_LAID` (`name_x_y_w_h.raw`), and how long each takes to be drawn.
    #[test]
    #[ignore = "pictures for people, and a measurement"]
    fn pictures_of_the_menu() {
        let _turn = turn();
        let file = std::env::temp_dir().join(format!("leviak-menu-pictures-{}.ini", std::process::id()));
        std::fs::write(&file, "frame_generation = 4x\nframe_generator = leviak\nframe_generator_2x = fsr\n").unwrap();
        crate::settings::load(file.clone());
        std::fs::remove_file(&file).unwrap();
        let mut s = state();
        s.menu.open = true;
        let pages = [
            ("f10-es", "es", false, 0, 4, [2560, 1440]),
            ("f1-ru", "ru", true, 3, 11, [2560, 1440]),
            ("f1-de-controles", "de", true, CONTROLS, 2, [2560, 1440]),
            ("f10-zh", "zh-CN", false, 1, 1, [3440, 1440]),
            ("f1-tr", "tr", true, 4, 0, [1280, 720]),
            ("f10-4k", "es", false, 2, 3, [3840, 2160]),
            ("f10-fg-es", "es", false, 1, 3, [2560, 1440]),
            ("f10-fg-de", "de", false, 1, 3, [1920, 1080]),
            ("f10-fg-2x-es", "es", false, 1, 3, [2560, 1440]),
            ("f1-fg-es", "es", true, 1, 8, [2560, 1440]),
            ("f1-fg-2x-es", "es", true, 1, 8, [2560, 1440]),
            ("f10-1080", "es", false, 0, 0, [1920, 1080]),
        ];
        // (And the row of frame generation in every language.)
        let everywhere = leviak_core::i18n::languages().map(|(tag, _)| (format!("fg-{tag}"), tag, true, 1, 7, [1920, 1080]));
        for (name, tag, wide, page, down, [w, h]) in pages.map(|(name, tag, wide, page, down, size)| (name.to_owned(), tag, wide, page, down, size)).into_iter().chain(everywhere) {
            choose_view(wide);
            i18n::in_language(tag, || {
                opened(&mut s);
                for (o, i) in [("display_mode", 1), ("upscaler", 2), ("vsync", 1)] {
                    if let Some(o) = s.opts.iter().position(|x| x.def.key == o) { s.opts[o].wanted = Some(i); }
                }
                // (One who has FSR make the 2x.)
                for (o, value) in if name.contains("2x") { [("frame_generation", "2x"), ("frame_generator", "fsr")] } else { [("frame_generation", "4x"), ("frame_generator", "leviak")] } {
                    if let Some(o) = s.opts.iter_mut().find(|x| x.def.key == o) { o.wanted = o.def.choices.iter().position(|c| c.text == value); }
                }
                s.menu.leviak.page = page;
                s.menu.leviak.cursor[page] = 0;
                for _ in 0..down { act_on(&mut s, DOWN); }
                OUTPUT.store(u64::from(w) << 32 | u64::from(h), Relaxed);
                show(&s);
                let from = std::time::Instant::now();
                let _ = overlay::painted((w, h));
                let first = from.elapsed();
                let from = std::time::Instant::now();
                let pane = overlay::painted((w, h)).unwrap();
                println!("{name}: {first:.1?}, again {:.1?}", from.elapsed());
                if let Ok(dir) = std::env::var("LEVIAK_UI_LAID") {
                    let bytes: Vec<u8> = pane.texels.iter().flat_map(|t| t.to_le_bytes()).collect();
                    std::fs::write(std::path::Path::new(&dir).join(format!("{name}_{w}x{h}_{}_{}_{}_{}.raw", pane.at[0], pane.at[1], pane.size[0], pane.size[1])), bytes).unwrap();
                }
            });
        }
        overlay::hide();
        choose_view(false);
    }
}
