//! The page "Controls" of F10: which buttons the game shows, the mouse, the vibration, and behind it lists: the keys by situation (`truekeys.ini`), those
//! of the program's own controls where TrueKeys does not play, the pad's buttons and sticks and the program's own keys (`settings.ini`,
//! `[controller]`), and what a player keeps of all that under a name ([`profile`]).
use leviak_input::pad_bindings::{self as pad, Action, Combo};
use leviak_input::program_keys;
use leviak_input::truekeys::{self, binds};
use binds::{Refused, Situation};

use super::*;
use crate::panels::f1::keybinds;

mod profile;
#[cfg(test)]
mod schema;

/// Which list the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum List {
    #[default]
    Main,
    Keys(Situation),
    /// Those of the program's own controls.
    OwnKeys,
    Pad,
    /// The keys of the program itself.
    Program,
    Profiles,
    /// Only the view with everything has these: more about the mouse and the keyboard, what a DualSense can, what shakes the pad, and other pads.
    Mouse,
    DualSense,
    Vibration,
    Pads,
}

/// Their rows.
const MORE: [(List, &[&str]); 4] = [
    (
        List::Mouse,
        &[
            "controls", "native_mouse", "mouse_linear_look", "wheel_sensitivity", "wheel_invert", "wheel_hold", "lmb_melee", "menu_mouse", "mouse_capture", "game_keyboard", "english_keyboard",
            "map_drag_sensitivity", "map_drag_invert", "map_key_speed",
        ],
    ),
    (
        List::DualSense,
        &[
            "dualsense", "ds_link", "ds_speed_limiter", "ds_aim_trigger", "ds_shoot_trigger", "ds_brake_trigger", "ds_gas_trigger", "ds_stiffness", "ds_gyro", "ds_speaker", "ds_speaker_volume", "ds_phone",
            "ds_police_radio", "ds_mute_button", "ds_lightbar", "ds_lightbar_first", "ds_lightbar_second", "ds_police_lights", "ds_wanted_stars", "ds_touchpad", "ds_touch_speed", "ds_touch_invert",
            "ds_swipe_up", "ds_swipe_down", "ds_swipe_left", "ds_swipe_right", "ds_swipe_up_hold", "ds_swipe_down_hold", "ds_swipe_left_hold", "ds_swipe_right_hold",
        ],
    ),
    (
        List::Vibration,
        &[
            "vibration_game", "vibration_braking", "vibration_traction", "vibration_shifts", "vibration_damage", "vibration_crashes", "vibration_landings", "vibration_gunfire", "lt_strength", "rt_strength", "strength_step",
        ],
    ),
    (List::Pads, &["generic_pads", "hid_pads", "sc_haptics", "sc_gyro"]),
];

const SITUATIONS: [Situation; 5] = [Situation::Foot, Situation::Aim, Situation::Vehicle, Situation::Flight, Situation::Menu];

/// The rows of the first list that the other menu has too.
const ROWS: [&str; 11] = [
    "sensitivity", "invert_y", "vehicle_auto_center", "gas_rise", "vibration_strength", "trigger_vibration_strength", "ds_triggers", "ds_trigger_strength", "ds_haptics",
    "ds_haptics_boost", "pc_controls",
];

/// Lines about the mouse in `truekeys.ini` that only this page has.
const MOUSE: [&str; 2] = ["aim_sensitivity", "vehicle_sensitivity"];
const TIMES: [&str; 12] = ["0.25", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1.0", "1.25", "1.5", "2.0", "3.0"];

/// What a key is being pressed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::panels::f1) enum Which {
    /// A row of `mouse::CONTROLS`.
    Own,
    /// One of [`binds::BINDS`].
    Bind,
    /// One of [`program_keys::ROWS`].
    Program,
}

impl List {
    fn words(self) -> (&'static str, &'static str) {
        match self {
            List::Main => ("deluxe.page.controls", "deluxe.page_about.controls"),
            List::Keys(at) => (situation_key(at), "deluxe.controls.keys_about"),
            List::OwnKeys => ("deluxe.controls.keys", "deluxe.controls.keys_about"),
            List::Pad => ("deluxe.controls.pad", "deluxe.controls.pad_about"),
            List::Program => ("deluxe.controls.program", "deluxe.controls.program_about"),
            List::Profiles => ("deluxe.controls.profiles", "deluxe.controls.profiles_about"),
            List::Mouse => ("deluxe.controls.mouse", "deluxe.controls.mouse_about"),
            List::DualSense => ("deluxe.controls.dualsense", "deluxe.controls.dualsense_about"),
            List::Vibration => ("deluxe.controls.vibration", "deluxe.controls.vibration_about"),
            List::Pads => ("deluxe.controls.pads", "deluxe.controls.pads_about"),
        }
    }

    pub(super) fn name(self) -> &'static str {
        i18n::text(self.words().0)
    }

    fn about(self) -> &'static str {
        i18n::text(self.words().1)
    }
}

fn situation_key(at: Situation) -> &'static str {
    match at {
        Situation::Foot => "deluxe.controls.foot",
        Situation::Aim => "deluxe.controls.aim",
        Situation::Vehicle => "deluxe.controls.vehicle",
        Situation::Flight => "deluxe.controls.flight",
        Situation::Menu => "deluxe.controls.menu",
    }
}

/// The rows of a list. `truekeys`: whose controls the keyboard has. `profiles`: how many there are.
pub(super) fn rows(list: List, wide: bool, truekeys: bool, playstation: bool, profiles: usize) -> Vec<Row> {
    let start = |key: &&str| extra::start(key).map(Row::Start);
    match list {
        List::Main => {
            let mut all: Vec<Row> = start(&"prompts").into_iter().collect();
            if truekeys {
                all.extend(SITUATIONS.map(|at| Row::Open(List::Keys(at))));
            } else {
                all.push(Row::Open(List::OwnKeys));
            }
            all.extend([List::Pad, List::Program].map(Row::Open));
            all.extend(truekeys.then_some(Row::Open(List::Profiles)));
            if wide {
                all.extend(MORE.map(|(list, _)| Row::Open(list)));
            }
            all.extend(start(&ROWS[0]));
            if truekeys {
                all.extend((0..MOUSE.len()).map(Row::Mouse));
            }
            all.extend(ROWS[1..].iter().filter_map(start));
            all.push(Row::Reset(Of::Keys));
            all
        }
        List::Keys(at) => binds::of(at).map(Row::Bind).collect(),
        List::OwnKeys => (0..mouse::CONTROLS.len()).filter(|&i| mouse::there_is(mouse::CONTROLS[i].key) && !mouse::is_own_hotkey(mouse::CONTROLS[i].key)).map(Row::Own).collect(),
        List::Pad => {
            let shown = |i: &usize| match pad::BUTTONS[*i].key {
                // (On these pads the touchpad's click is the View, and Create a button of its own.)
                "view" => !playstation,
                "create" | "touchpad" => playstation,
                _ => true,
            };
            (0..pad::BUTTONS.len()).filter(shown).map(Row::Pad).chain((0..pad::STICK_ROWS.len()).map(Row::Stick)).chain([Row::Reset(Of::Pad)]).collect()
        }
        List::Program => {
            // (Three of them are of the program's own controls.)
            let counts = if truekeys { program_keys::DRIVING } else { program_keys::ROWS.len() };
            (0..counts).map(Row::Program).chain([Row::Reset(Of::Program)]).collect()
        }
        List::Mouse | List::DualSense | List::Vibration | List::Pads => MORE.iter().filter(|m| m.0 == list).flat_map(|m| m.1).filter_map(start).collect(),
        List::Profiles => [Row::Save, Row::Folder].into_iter().chain((0..profiles).map(Row::Profile)).collect(),
    }
}

/// A text without what it has in brackets at its end: the button of a pad, or where it counts.
fn bare(text: &str) -> &str {
    text.split(" (").next().unwrap_or(text).split('\u{ff08}').next().unwrap_or(text).trim()
}

/// The text that names an action, and whether its brackets are left out. Many have one in the other menu's list already.
fn name_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "jump" => "look.bind.jump_on_foot",
        "sprint" => "look.bind.sprint_on_foot",
        "crouch" => "look.bind.crouch_on_foot",
        "cover" => "look.bind.take_cover",
        "interact" => "look.bind.interact",
        "enter" => "look.bind.enter_vehicle",
        "weapon_wheel" => "look.bind.weapon_wheel",
        "holster" => "look.bind.holster",
        "focus" => "look.bind.focus",
        "phone" => "look.bind.phone",
        "map" => "look.bind.map_key",
        "look_behind" => "look.bind.look_behind",
        "handbrake" => "look.bind.handbrake",
        "exit" => "look.bind.exit_vehicle",
        "horn" => "look.bind.horn",
        "nitro" => "look.bind.nitrous",
        "headlights" => "look.bind.headlights",
        "vehicle_duck" => "look.bind.vehicle_duck",
        "radio_menu" => "look.bind.radio_wheel",
        "radio_prev" => "look.bind.radio_previous",
        "radio_next" => "look.bind.radio_next",
        "throttle_up" => "look.bind.flight_throttle_up",
        "throttle_down" => "look.bind.flight_throttle_down",
        "yaw_left" => "look.bind.flight_yaw_left",
        "yaw_right" => "look.bind.flight_yaw_right",
        "pitch_down" => "look.bind.flight_pitch_down",
        "pitch_up" => "look.bind.flight_pitch_up",
        "roll_left" => "look.bind.flight_roll_left",
        "roll_right" => "look.bind.flight_roll_right",
        "flight_shoot" => "look.bind.flight_fire",
        "flight_gear" => "look.bind.flight_gear",
        "vehicle_aim" => "deluxe.bind.aim",
        "vehicle_shoot" => "deluxe.bind.shoot",
        "accept" => "look.bind.confirm",
        "back" => "look.bind.cancel",
        "menu_up" => "menu.choice.up",
        "menu_down" => "menu.choice.down",
        "menu_left" => "menu.choice.left",
        "menu_right" => "menu.choice.right",
        _ => return None,
    })
}

/// What a key does, in the player's language.
fn bind_name(i: usize) -> String {
    let id = binds::BINDS[i].id;
    if let Some(shared) = name_key(id) {
        return bare(i18n::text(shared)).to_owned();
    }
    match id.strip_prefix("weapon_").filter(|n| n.parse::<u8>().is_ok()) {
        Some(n) => i18n::format("deluxe.bind.weapon", &[&n]),
        None => i18n::text(&format!("deluxe.bind.{id}")).to_owned(),
    }
}

/// A key as a player reads it.
fn key_name(key: u16) -> String {
    let name = binds::name_of(key);
    let mouse = tr("menu.key.mouse", "Mouse");
    match name.as_str() {
        "WheelUp" => format!("{mouse} \u{2191}"),
        "WheelDown" => format!("{mouse} \u{2193}"),
        "Left" => "\u{2190}".into(),
        "Right" => "\u{2192}".into(),
        "Up" => "\u{2191}".into(),
        "Down" => "\u{2193}".into(),
        _ => match name.strip_prefix("Mouse") {
            Some(n) => format!("{mouse} {n}"),
            None => name,
        },
    }
}

fn key_names(keys: &[u16]) -> String {
    if keys.is_empty() { tr("menu.value.unbound", "(unbound)").to_owned() } else { keys.iter().map(|&key| key_name(key)).collect::<Vec<_>>().join(", ") }
}

/// A pad's button by the name that is on it.
fn button_name(i: usize, playstation: bool) -> String {
    let own = |xbox: &str, ps: &str| if playstation { i18n::text(&format!("deluxe.pad.{ps}")).to_owned() } else { xbox.to_owned() };
    let arrow = |way: &str| bare(i18n::text(&format!("look.bind.dpad_{way}"))).to_owned();
    let back = |xbox: &str, ps: &str| i18n::format("deluxe.pad.back", &[&if playstation { ps } else { xbox }]);
    match pad::BUTTONS[i].key {
        "a" => own("A", "cross"),
        "b" => own("B", "circle"),
        "x" => own("X", "square"),
        "y" => own("Y", "triangle"),
        "up" => arrow("up"),
        "down" => arrow("down"),
        "left" => arrow("left"),
        "right" => arrow("right"),
        "view" => own("View", "touchpad"),
        "menu" => if playstation { "Options" } else { "Menu" }.into(),
        "create" => "Create".into(),
        "touchpad" => i18n::text("deluxe.pad.touchpad").to_owned(),
        "guide" => if playstation { "PS" } else { "Xbox" }.into(),
        "misc" => own("Share", "mute"),
        "paddle_r1" => back("P1", "R"),
        "paddle_l1" => back("P3", "L"),
        "paddle_r2" => back("P2", "Fn R"),
        "paddle_l2" => back("P4", "Fn L"),
        _ => pad::short_name(i, playstation).to_owned(),
    }
}

/// The button with that key, as it is called on a PlayStation's pad.
pub(super) fn playstations_name(key: &str) -> Option<String> {
    pad::BUTTONS.iter().position(|b| b.key == key).map(|i| button_name(i, true))
}

/// A button that not every pad has.
fn is_extra(i: usize) -> bool {
    let key = pad::BUTTONS[i].key;
    matches!(key, "guide" | "misc") || key.starts_with("paddle_")
}

fn alone(i: usize) -> Combo {
    Combo { modifier: None, button: i }
}

/// What button `i` can be given.
fn offered_for(i: usize) -> Vec<Action> {
    pad::ACTIONS.iter().copied().filter(|&a| pad::offered(i, a) && a != Action::Pad(pad::BUTTONS[i].bit)).collect()
}

/// The same with what it has from elsewhere (an option of the trainer's).
fn actions(i: usize) -> Vec<Action> {
    let mut all = offered_for(i);
    let now = pad::bound_at(alone(i));
    if !all.contains(&now) {
        all.push(now);
    }
    all
}

fn action_name(action: Action, playstation: bool) -> String {
    let of = |what: &str| i18n::text(&format!("deluxe.pad.does.{what}")).to_owned();
    match action {
        Action::Title => of("default"),
        Action::Off => of("none"),
        Action::Menu => of("menu"),
        Action::StatsPanel => of("stats"),
        Action::FirstPerson => of("first_person"),
        Action::Screenshot => of("screenshot"),
        Action::Macro(m) => i18n::format("deluxe.pad.does.macro", &[&(m + 1)]),
        Action::Pad(bit) => {
            let name = pad::BUTTONS.iter().position(|b| b.bit == bit).map(|b| button_name(b, playstation)).unwrap_or_default();
            i18n::format("deluxe.pad.does.pad", &[&name])
        }
        Action::Trainer(option) => option.replace('_', " "),
    }
}

fn program_name(i: usize) -> String {
    match program_keys::ROWS[i].id {
        "view" => i18n::text("deluxe.pad.does.first_person").to_owned(),
        "panel" => i18n::text("deluxe.pad.does.stats").to_owned(),
        "screenshot" => i18n::text("deluxe.pad.does.screenshot").to_owned(),
        id => i18n::text(&format!("deluxe.program.{id}")).to_owned(),
    }
}

// ---- What the page asks of a row ------------------------------------------------------------------------------------------------------------

pub(super) fn key_of(row: Row) -> &'static str {
    match row {
        Row::Mouse(i) => MOUSE[i],
        Row::Bind(i) => binds::BINDS[i].id,
        Row::Own(i) => mouse::CONTROLS[i].key,
        Row::Pad(i) => pad::BUTTONS[i].key,
        Row::Stick(i) => pad::STICK_ROWS[i].0,
        Row::Program(i) => program_keys::ROWS[i].id,
        Row::Open(list) => list.words().0,
        Row::Reset(_) => "reset",
        Row::Save => "save",
        Row::Folder => "folder",
        _ => "profile",
    }
}

pub(super) fn values(row: Row) -> usize {
    match row {
        Row::Mouse(_) => TIMES.len(),
        Row::Pad(i) => actions(i).len(),
        Row::Stick(i) => pad::STICK_ROWS[i].1.len(),
        _ => 0,
    }
}

/// Which of the values, all of them numbers, is nearest.
fn nearest(values: &[&str], now: f32) -> usize {
    let far = |i: &usize| (values[*i].parse::<f32>().unwrap_or(f32::MAX) - now).abs();
    (0..values.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
}

pub(super) fn value_of(row: Row) -> usize {
    match row {
        Row::Mouse(i) => nearest(&TIMES, truekeys::mouse(MOUSE[i]).and_then(|text| text.parse().ok()).unwrap_or(1.0)),
        Row::Pad(i) => {
            let now = pad::bound_at(alone(i));
            actions(i).iter().position(|&a| a == now).unwrap_or(0)
        }
        Row::Stick(i) => nearest(pad::STICK_ROWS[i].1, pad::stick(i)),
        _ => 0,
    }
}

/// It counts, but `settings.ini` was not written.
fn not_kept(why: String) -> String {
    tracing::warn!("menu: controls: {why}");
    i18n::text("menu.note.not_saved").to_owned()
}

pub(super) fn set(s: &mut State, row: Row, to: usize) {
    let went = match row {
        Row::Mouse(i) => truekeys::set_mouse(MOUSE[i], TIMES[to]).map(drop).map_err(|why| i18n::format("deluxe.bind.not_saved", &[&why])),
        Row::Pad(i) => actions(i).get(to).map_or(Ok(()), |&action| crate::settings::bind_pad(alone(i), action).map_err(not_kept)),
        Row::Stick(i) => crate::settings::keep_stick(i, pad::STICK_ROWS[i].1[to]).map_err(not_kept),
        _ => Ok(()),
    };
    if let Err(why) = went {
        s.menu.note = Some(why);
    }
}

pub(super) fn text_of(row: Row, index: usize) -> String {
    match row {
        Row::Mouse(_) => TIMES.get(index).copied().unwrap_or("?").to_owned(),
        Row::Pad(i) => actions(i).get(index).map_or_else(String::new, |&a| action_name(a, leviak_input::pad_is_playstations())),
        Row::Stick(i) => {
            let (_, values) = pad::STICK_ROWS[i];
            match (values.len(), values.get(index)) {
                (2, Some(&"1")) => tr("menu.choice.on", "on").to_owned(),
                (2, _) => tr("menu.choice.off", "off").to_owned(),
                (_, value) => format!("{}%", value.unwrap_or(&"?")),
            }
        }
        _ => String::new(),
    }
}

/// Whether the key of a row is being pressed.
pub(super) fn waits(s: &State, row: Row) -> bool {
    match (menu::waits(s), row) {
        (Some((Which::Own, at)), Row::Own(i)) | (Some((Which::Bind, at)), Row::Bind(i)) | (Some((Which::Program, at)), Row::Program(i)) => at == i,
        _ => false,
    }
}

/// What a row says that has no values to step through.
pub(super) fn said(s: &State, row: Row) -> Option<String> {
    if waits(s, row) {
        return Some(tr("menu.value.press_key", "press a key...").to_owned());
    }
    match row {
        Row::Own(i) => Some(mouse::format_binding(mouse::CONTROLS[i].key)),
        Row::Program(i) => Some(key_names(&program_keys::key(i).map(u16::from).into_iter().collect::<Vec<_>>())),
        Row::Open(_) => Some("\u{203A}".to_owned()),
        Row::View => Some("\u{203A}".to_owned()),
        Row::Reset(_) | Row::Save | Row::Folder | Row::Profile(_) | Row::Deed(_) => Some(tr("menu.value.press_enter", "press Enter").to_owned()),
        _ => None,
    }
}

pub(super) fn label_of(s: &State, row: Row) -> String {
    match row {
        Row::Mouse(i) => i18n::text(&format!("deluxe.{}.label", MOUSE[i])).to_owned(),
        Row::Bind(i) => bind_name(i),
        Row::Own(i) => own_name(i),
        Row::Pad(i) => button_name(i, leviak_input::pad_is_playstations()),
        Row::Stick(i) => i18n::text(&format!("deluxe.{}", pad::STICK_ROWS[i].0)).to_owned(),
        Row::Program(i) => program_name(i),
        Row::Open(list) => list.name().to_owned(),
        Row::Reset(Of::Pad) => i18n::text("deluxe.reset.pad").to_owned(),
        Row::Save => i18n::text("deluxe.profile.save").to_owned(),
        Row::Folder => i18n::text("deluxe.profile.folder").to_owned(),
        Row::Profile(i) => s.menu.leviak.profiles.get(i).cloned().unwrap_or_default(),
        _ => i18n::text("deluxe.reset.keys").to_owned(),
    }
}

fn own_name(i: usize) -> String {
    i18n::lookup(&mouse::name_key(mouse::CONTROLS[i].key)).unwrap_or(mouse::CONTROLS[i].label).to_owned()
}

pub(super) fn about_of(row: Row) -> String {
    let of = |key: &str| i18n::text(key).to_owned();
    match row {
        Row::Mouse(i) => of(&format!("deluxe.{}.about", MOUSE[i])),
        Row::Bind(_) | Row::Own(_) => format!("{} {}", of("deluxe.bind.about"), of("deluxe.bind.more")),
        Row::Pad(i) => {
            let empty = match pad::bound_at(alone(i)) {
                Action::Macro(m) if pad::macro_text(m).is_none() => format!(" {}", i18n::format("deluxe.pad.macro_empty", &[&(m + 1)])),
                _ => String::new(),
            };
            let extra = if is_extra(i) { format!(" {}", of("deluxe.pad.extra")) } else { String::new() };
            format!("{}{extra}{empty}", of("deluxe.pad.about"))
        }
        Row::Stick(i) => match pad::STICK_ROWS[i].0 {
            name if name.ends_with("_deadzone") => of("deluxe.stick.deadzone_about"),
            name if name.ends_with("_range") => of("deluxe.stick.range_about"),
            _ => of("deluxe.stick.about"),
        },
        Row::Program(_) => of("deluxe.program.about"),
        Row::Open(list) => list.about().to_owned(),
        Row::Reset(Of::Keys) => of("deluxe.reset.keys_about"),
        Row::Reset(Of::Pad) => of("deluxe.reset.pad_about"),
        Row::Reset(Of::Program) => of("deluxe.reset.program_about"),
        Row::Save => of("deluxe.profile.save_about"),
        Row::Folder => of("deluxe.profile.folder_about"),
        _ => of("deluxe.profile.about"),
    }
}

/// The rows of a list of keys, those from `first` on, with what each is on.
pub(super) fn key_rows(s: &State, at: Situation, first: usize) -> Vec<RowView> {
    let all = binds::keys(at);
    let twice = |i: usize, keys: &[u16]| all.iter().any(|(other, its)| *other != i && its.iter().any(|key| keys.contains(key)));
    let row = |(i, keys): &(usize, Vec<u16>)| {
        let editing = waits(s, Row::Bind(*i));
        RowView {
            label: bind_name(*i),
            value: if editing { tr("menu.value.press_key", "press a key...").to_owned() } else { key_names(keys) },
            badge: twice(*i, keys).then(|| Badge::Note(i18n::text("deluxe.bind.shared"))),
            graph: Graph::Key,
            editing,
            quiet: keys.is_empty(),
            ..RowView::default()
        }
    };
    all.iter().skip(first).take(VISIBLE).map(row).collect()
}

/// What else the keys of the row do where the player is then.
pub(super) fn status(row: Row) -> String {
    let Row::Bind(i) = row else { return String::new() };
    let others = others_on(i, &binds::keys_of(i));
    if others.is_empty() { String::new() } else { i18n::format("deluxe.bind.shares", &[&names(&others)]) }
}

fn others_on(i: usize, keys: &[u16]) -> Vec<usize> {
    let mut all: Vec<usize> = keys.iter().flat_map(|&key| binds::sharing(i, key)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

fn names(all: &[usize]) -> String {
    all.iter().map(|&i| bind_name(i)).collect::<Vec<_>>().join(", ")
}

// ---- What the player does -------------------------------------------------------------------------------------------------------------------

fn refused(why: Refused) -> String {
    match why {
        Refused::Taken => i18n::text("deluxe.bind.taken").to_owned(),
        Refused::Unnamed => i18n::text("deluxe.bind.unnamed").to_owned(),
        Refused::Needed => i18n::text("deluxe.bind.needed").to_owned(),
        Refused::Wheel => i18n::text("deluxe.bind.wheel").to_owned(),
        Refused::File(why) => i18n::format("deluxe.bind.not_saved", &[&why]),
    }
}

const DELETE: u16 = 0x2E;

/// Key `key` was pressed for a row: what the menu says of it. (Escape gives it up before this is asked, Delete leaves the row without a key.)
pub(in crate::panels::f1) fn pressed(which: Which, i: usize, add: bool, key: u16) -> String {
    let went = match which {
        Which::Own => return pressed_own(i, add, key),
        Which::Program => return pressed_program(i, key),
        Which::Bind if key == DELETE && !add => {
            return binds::clear(i).map_or_else(refused, |path| i18n::format("menu.note.cleared", &[&bind_name(i), &file_name(&path)]));
        }
        Which::Bind if add => binds::add(i, key),
        Which::Bind => binds::set(i, key),
    };
    match went {
        Ok(path) => {
            tracing::info!("menu: {} is on {} now{}", binds::BINDS[i].id, binds::name_of(key), if add { " too" } else { "" });
            program_keys::publish();
            let (name, keys, others) = (bind_name(i), key_names(&binds::keys_of(i)), others_on(i, &[key]));
            if others.is_empty() {
                i18n::format("menu.note.bound", &[&name, &keys, &file_name(&path)])
            } else {
                i18n::format("menu.note.bound_shared", &[&name, &keys, &names(&others)])
            }
        }
        Err(why) => refused(why),
    }
}

fn pressed_own(i: usize, add: bool, key: u16) -> String {
    let (c, name) = (&mouse::CONTROLS[i], own_name(i));
    if key == DELETE && !add {
        return match mouse::clear_control(c.key) {
            Ok(path) => i18n::format("menu.note.cleared", &[&name, &file_name(&path)]),
            Err(why) => i18n::format("menu.note.cleared_not_saved", &[&name, &why]),
        };
    }
    // (Those controls have numbers of their own for the wheel's notches.)
    let vk = match key {
        binds::WHEEL_UP => mouse::WHEEL_UP,
        binds::WHEEL_DOWN => mouse::WHEEL_DOWN,
        key => key as u8,
    };
    if program_keys::owner(vk).is_some() {
        return refused(Refused::Taken);
    }
    match if add { mouse::add_control_key(c.key, vk) } else { mouse::rebind_control(c.key, vk) } {
        Ok((keys, path)) => {
            let sharing = mouse::rows_sharing_key(c.key, vk);
            let others: Vec<String> = (0..mouse::CONTROLS.len()).filter(|&o| sharing.contains(&mouse::CONTROLS[o].label)).map(own_name).collect();
            if others.is_empty() {
                i18n::format("menu.note.bound", &[&name, &keys, &file_name(&path)])
            } else {
                i18n::format("menu.note.bound_shared", &[&name, &keys, &others.join(", ")])
            }
        }
        Err(why) => i18n::format("menu.note.not_bound", &[&name, &key_name(key), &why]),
    }
}

fn pressed_program(i: usize, key: u16) -> String {
    let vk = if key == DELETE { 0 } else { u8::try_from(key).unwrap_or(1) };
    match crate::settings::keep_program_key(i, vk) {
        Ok(()) if vk == 0 => format!("{}: {}", program_name(i), key_names(&[])),
        Ok(()) => {
            // (The game does not get it any more: what it did there is said.)
            let lost: Vec<usize> = SITUATIONS.iter().flat_map(|&at| binds::keys(at)).filter(|(_, keys)| keys.contains(&key)).map(|(bind, _)| bind).collect();
            let now = format!("{}: {}", program_name(i), key_name(key));
            if lost.is_empty() { now } else { format!("{now}. {}", i18n::format("deluxe.program.lost", &[&names(&lost)])) }
        }
        Err(crate::settings::NoKey::Refused(why)) => match why {
            program_keys::Refused::Taken(other) => i18n::format("deluxe.program.taken", &[&program_name(other)]),
            program_keys::Refused::Impossible => i18n::text("deluxe.bind.unnamed").to_owned(),
            program_keys::Refused::Needed => i18n::text("deluxe.program.needed").to_owned(),
        },
        Err(crate::settings::NoKey::NotKept(why)) => not_kept(why),
    }
}

/// Functions that got no key at the start because another has it: a notice for the player.
pub(crate) fn tell_lost(lost: &[(usize, usize)]) {
    for &(without, with) in lost {
        let text = i18n::format("deluxe.program.clash", &[&program_name(without), &program_name(with)]);
        crate::panels::lasting_notice(crate::panels::Kind::Warn, i18n::text("deluxe.controls.program"), text);
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Everything of the keys, of the pad's buttons and sticks, or of the program's keys, as it was at first. What the menu says of it.
pub(super) fn reset(of: Of) -> String {
    let went = match of {
        Of::Pad => {
            // (The macros stay: they were written by hand.)
            let kept: Vec<_> = pad::listed().into_iter().filter(|(name, _)| name.starts_with("macro_")).collect();
            crate::settings::give_pad(&kept).map_err(not_kept)
        }
        Of::Program => crate::settings::reset_program_keys().map_err(not_kept),
        Of::Keys if truekeys::on() => binds::reset().map(drop).map_err(refused),
        Of::Keys => mouse::reset_defaults().map(drop),
    };
    program_keys::publish();
    went.map_or_else(|why| why, |()| i18n::text("deluxe.reset.done").to_owned())
}

/// The names of the profiles there are.
pub(super) fn profiles() -> Vec<String> {
    profile::folder().map(|folder| keybinds::list(&folder)).unwrap_or_default()
}

/// Enter on a row of the profiles, or the delete key (`gone`). What the menu says of it.
pub(super) fn of_profiles(s: &State, row: Row, gone: bool) -> String {
    match row {
        Row::Save => profile::save(),
        Row::Folder => profile::show_folder(),
        Row::Profile(i) => s.menu.leviak.profiles.get(i).map(|name| if gone { profile::delete(name) } else { profile::load(name) }).unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTS: [List; 9] = [List::Main, List::OwnKeys, List::Pad, List::Program, List::Profiles, List::Mouse, List::DualSense, List::Vibration, List::Pads];

    #[test]
    fn everything_on_the_page_has_words_in_every_language_and_none_names_where_the_engine_is_from() {
        let s = super::super::tests::state();
        for (tag, _) in leviak_core::i18n::languages() {
            i18n::in_language(tag, || {
                let mut said = Vec::new();
                for truekeys in [false, true] {
                    for list in LISTS.into_iter().chain(SITUATIONS.map(List::Keys)) {
                        said.extend([list.name().to_owned(), list.about().to_owned()]);
                        for row in rows(list, truekeys, truekeys, truekeys, 0) {
                            said.extend([super::super::label_of(&s, row), super::super::about_of(&s, row)]);
                        }
                    }
                }
                said.extend((0..pad::BUTTONS.len()).flat_map(|i| [button_name(i, true), button_name(i, false)]));
                said.extend(pad::ACTIONS.iter().map(|&a| action_name(a, true)));
                for text in said {
                    assert!(!text.trim().is_empty() && !text.contains("deluxe.") && !text.contains("look.") && !text.contains("{0}"), "{tag}: {text}");
                    assert!(!text.to_lowercase().contains("darner"), "{tag}: {text}");
                }
            });
        }
    }

    /// The program's own keys are in one list ([`List::Program`]), whose file the window goes by. Under "keys" as well they would do nothing.
    #[test]
    fn the_programs_own_keys_are_not_among_the_games() {
        for row in rows(List::OwnKeys, true, false, false, 0) {
            let Row::Own(i) = row else { continue };
            assert!(!mouse::is_own_hotkey(mouse::CONTROLS[i].key), "{}", mouse::CONTROLS[i].key);
        }
    }

    #[test]
    fn no_two_rows_of_a_list_have_the_same_name() {
        let s = super::super::tests::state();
        i18n::in_language("es", || {
            for list in [List::Main, List::Pad, List::Program].into_iter().chain(SITUATIONS.map(List::Keys)) {
                let names: Vec<_> = rows(list, true, true, true, 0).into_iter().map(|row| super::super::label_of(&s, row)).collect();
                let one: std::collections::BTreeSet<_> = names.iter().collect();
                assert_eq!(one.len(), names.len(), "{list:?}: {names:?}");
            }
            assert_eq!((button_name(0, true), button_name(0, false), button_name(11, true)), ("Cruz".into(), "A".into(), "Options".into()));
            assert_eq!(bare("Rueda de armas (LB)"), "Rueda de armas");
        });
    }

    #[test]
    fn the_buttons_that_move_about_in_the_menu_never_close_it() {
        let menu = |key: &str| actions(pad::button_index(key).unwrap()).contains(&Action::Menu);
        assert!(!menu("a") && !menu("b") && !menu("up") && menu("menu") && menu("paddle_r1"));
        // Not itself: that is the usual.
        assert!(!actions(0).contains(&Action::Pad(pad::BUTTONS[0].bit)) && actions(0).contains(&Action::Pad(pad::BUTTONS[1].bit)));
    }
}