//! The keys of `truekeys.ini` that a menu can change: what each does in words a player knows ([`BINDS`]), which key has it, and the file with it on
//! another key.
//!
//! The file is the player's. A change moves the words of one action from its key to another one and leaves everything else as it is: comments, the other
//! actions of a key, and how a word is meant (`tap:`, `short(0-80):`, `*-1`). TrueKeys has the file within a second.

use std::path::PathBuf;

use super::{USUAL, file, pad, text_of};

/// Where the player is when a key does it. A key can do another thing in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Situation {
    Foot,
    Aim,
    Vehicle,
    Flight,
    Menu,
}

/// Words in a section of the file: those that make the action, and others that mean the same in a file of somebody's own.
struct Part(&'static str, &'static str, &'static str);

/// One thing that a key does.
pub struct Bind {
    pub id: &'static str,
    pub at: Situation,
    /// The first that is in the file says which key it is.
    parts: &'static [Part],
    /// Sections in which another key stands for this one (`Enter = key:Space`), and goes on doing so.
    stand_ins: &'static [&'static str],
}

impl Bind {
    /// Without it the game's menus could not be used.
    fn needed(&self) -> bool {
        matches!(self.id, "accept" | "back")
    }
}

const fn bind(id: &'static str, at: Situation, parts: &'static [Part], stand_ins: &'static [&'static str]) -> Bind {
    Bind { id, at, parts, stand_ins }
}

/// In a word of [`Part`]: the key that opens the weapon wheel. (To put the weapon away is a tap of it.)
const WHEEL: &str = "$wheel";

impl Situation {
    /// Its name in files that others read.
    pub fn id(self) -> &'static str {
        match self {
            Foot => "foot",
            Aim => "aim",
            Vehicle => "vehicle",
            Flight => "flight",
            Menu => "menu",
        }
    }

    /// The sections in which a second key stands for one that the game reads itself (`Q = key:Space`). (While aiming the keys on foot count too.)
    fn sections(self) -> &'static [&'static str] {
        match self {
            Foot | Aim => &["foot"],
            Vehicle => &["vehicle"],
            Flight => &["heli", "plane"],
            Menu => &["menu"],
        }
    }
}

use Situation::{Aim, Flight, Foot, Menu, Vehicle};

/// All of them, in a menu's order.
pub const BINDS: &[Bind] = &[
    bind("move_up", Foot, &[Part("foot", "@LS_UP", "MOVE_UP_ONLY MOVE_UD*-1"), Part("pool_ball", "", "MINIGAME_POOL_REPOSITION_CUE_BALL_UD*-1 MINIGAME_POOL_REPOSITION_CUE_BALL_LR*0.01"), Part("pool_cue", "", "")], &[]),
    bind("move_down", Foot, &[Part("foot", "@LS_DOWN", "MOVE_DOWN_ONLY MOVE_UD"), Part("pool_ball", "", "MINIGAME_POOL_REPOSITION_CUE_BALL_UD MINIGAME_POOL_REPOSITION_CUE_BALL_LR*0.01"), Part("pool_cue", "", "")], &[]),
    bind(
        "move_left",
        Foot,
        &[
            Part("foot", "@LS_LEFT GAME_MENU_LEFT_AXIS_X*-1", "MOVE_LEFT_ONLY MOVE_LR*-1"),
            Part("aim", "@LS_LEFT MINIGAME_POOL_ADJUST_AIM_LR*-0.35", ""),
            Part("pool_ball", "", "MINIGAME_POOL_REPOSITION_CUE_BALL_LR*-1 MINIGAME_POOL_REPOSITION_CUE_BALL_UD*0.01"),
            Part("pool_cue", "", ""),
        ],
        &[],
    ),
    bind(
        "move_right",
        Foot,
        &[
            Part("foot", "@LS_RIGHT GAME_MENU_LEFT_AXIS_X", "MOVE_RIGHT_ONLY MOVE_LR"),
            Part("aim", "@LS_RIGHT MINIGAME_POOL_ADJUST_AIM_LR*0.35", ""),
            Part("pool_ball", "", "MINIGAME_POOL_REPOSITION_CUE_BALL_LR MINIGAME_POOL_REPOSITION_CUE_BALL_UD*0.01"),
            Part("pool_cue", "", ""),
        ],
        &[],
    ),
    bind("sprint", Foot, &[Part("native", "SPRINT VEH_PUSHBIKE_SPRINT_ALT", "")], &[]),
    bind("jump", Foot, &[Part("native", "JUMP DIVE_ASCEND", "")], &[]),
    bind("crouch", Foot, &[Part("native", "DUCK DIVE", "")], &[]),
    bind("cover", Foot, &[Part("native", "COVER", "")], &[]),
    bind("interact", Foot, &[Part("foot", "short(0-80):key:F21 short(115-195):key:F22 hold:key:F22", "key:F22 key:F21 short:key:F21 short:key:F22"), Part("common", "", "key:F22")], &[]),
    bind("enter", Foot, &[Part("native", "ENTER QUICK_SWAP_WEAPON PARACHUTE_DETACH", "")], &[]),
    bind(
        "reload",
        Foot,
        &[
            Part("native", "RELOAD MELEE_FIRE MELEE_FIRE_HOLD_ON MELEE_GRAPPLE MELEE_GRAPPLE_HOLD_ON MELEE_GRAPPLE_AUTO_GRAB MELEE_GRAPPLE_RELEASE", ""),
            // (F24 hits and chokes whoever is held.)
            Part("foot", "key:F23 key:F24", ""),
            Part("melee", "short:key:F23 short:key:F24 hold:key:F24", ""),
        ],
        &[],
    ),
    bind("weapon_wheel", Foot, &[Part("native", "OPEN_WHEEL_MENU ID_34B TOGGLE_HOLSTER", ""), Part("common", "key:F13", ""), Part("foot", "", "key:F13")], &["foot"]),
    bind("holster", Foot, &[Part("foot", "tap:key:$wheel", "")], &[]),
    bind("weapon_prev", Foot, &[Part("foot", "weapon:prev", "")], &[]),
    bind("weapon_next", Foot, &[Part("foot", "weapon:next", "")], &[]),
    bind("weapon_1", Foot, &[Part("foot", "weapon:1", "")], &[]),
    bind("weapon_2", Foot, &[Part("foot", "weapon:2", "")], &[]),
    bind("weapon_3", Foot, &[Part("foot", "weapon:3", "")], &[]),
    bind("weapon_4", Foot, &[Part("foot", "weapon:4", "")], &[]),
    bind("weapon_5", Foot, &[Part("foot", "weapon:5", "")], &[]),
    bind("weapon_6", Foot, &[Part("foot", "weapon:6", "")], &[]),
    bind("throw", Foot, &[Part("native", "QUICK_THROW QUICK_THROW_AIM", "")], &[]),
    bind("detonate", Foot, &[Part("native", "DETONATE", "")], &[]),
    bind("answer_yes", Foot, &[Part("foot", "INTERACT_LOCKON_POS INTERACT_POS", "")], &[]),
    bind("answer_no", Foot, &[Part("foot", "INTERACT_LOCKON_NEG INTERACT_NEG", "")], &[]),
    bind("focus", Foot, &[Part("native", "SPECIAL_ABILITY", ""), Part("common", "key:F14", ""), Part("foot", "", "key:F14")], &[]),
    bind("phone", Foot, &[Part("native", "PHONE", "")], &[]),
    bind("map", Foot, &[Part("native", "MAP", "")], &[]),
    bind("radar", Foot, &[Part("native", "SELECT_RADAR_MODE MAINTAIN_RADAR_MODE REVEAL_HUD", "")], &[]),
    bind("camera", Foot, &[Part("common", "key:F20", ""), Part("foot", "", "key:F20")], &[]),
    bind("look_behind", Foot, &[Part("native", "LOOK_BEHIND", "")], &["foot"]),
    bind("ping", Foot, &[Part("native", "PING", "")], &[]),
    // Aiming.
    bind("aim", Aim, &[Part("native", "AIM INTERACT_LOCKON MELEE_STRAFE", ""), Part("options", "aim_key", "")], &[]),
    bind("shoot", Aim, &[Part("native", "ATTACK DRAW_WEAPON", ""), Part("melee", "key:F23 key:F24", "")], &[]),
    bind("sights", Aim, &[Part("aim", "key:F19", "")], &[]),
    bind("shoulder", Aim, &[Part("aim", "key:F16", "")], &[]),
    bind("zoom_in", Aim, &[Part("aim", "key:F17 tap:key:F19", "")], &[]),
    bind("zoom_out", Aim, &[Part("aim", "key:F18", "")], &[]),
    // Driving.
    bind(
        "gas",
        Vehicle,
        &[
            Part("vehicle", "VEH_ACCELERATE*level VEH_CAR_ACCELERATE*level LOCKPICK_LEFT_UD*-1", "VEH_ACCELERATE VEH_CAR_ACCELERATE"),
            Part("bicycle", "VEH_PUSHBIKE_PEDAL VEH_PUSHBIKE_PEDAL_ALT", ""),
            Part("native", "VEH_BOAT_ACCELERATE VEH_OAR_DRIVEN_BOAT_ACCELERATE VEH_UNDOCK_FROM_ACCELERATE", "VEH_ACCELERATE VEH_CAR_ACCELERATE"),
        ],
        &[],
    ),
    bind(
        "brake",
        Vehicle,
        &[Part("native", "VEH_BRAKE VEH_CAR_BRAKE VEH_BOAT_BRAKE VEH_PUSHBIKE_FRONT_BRAKE VEH_UNDOCK_FROM_REVERSE", ""), Part("vehicle", "LOCKPICK_LEFT_UD", "")],
        &[],
    ),
    bind(
        "steer_left",
        Vehicle,
        &[Part("vehicle", "@STEER_LEFT", ""), Part("boat", "LOCKPICK_LEFT_LR*-1 VEH_BOAT_TURN_LR*-1 VEH_BOAT_TURN_LEFT_ONLY VEH_MOVE_LR*-1", "")],
        &[],
    ),
    bind("steer_right", Vehicle, &[Part("vehicle", "@STEER_RIGHT", ""), Part("boat", "LOCKPICK_LEFT_LR VEH_BOAT_TURN_LR VEH_BOAT_TURN_RIGHT_ONLY VEH_MOVE_LR", "")], &[]),
    bind("handbrake", Vehicle, &[Part("native", "VEH_HANDBRAKE VEH_HANDBRAKE_ALT VEH_PUSHBIKE_JUMP", "")], &[]),
    bind("exit", Vehicle, &[Part("native", "VEH_EXIT", "")], &[]),
    bind("horn", Vehicle, &[Part("native", "VEH_HORN", ""), Part("vehicle", "VEH_HORN", "")], &[]),
    bind("nitro", Vehicle, &[Part("native", "VEH_CAR_BOOST", ""), Part("vehicle", "VEH_CAR_BOOST VEH_HORN", "")], &[]),
    bind("headlights", Vehicle, &[Part("native", "VEH_HEADLIGHT_NEXT", "")], &[]),
    bind("vehicle_aim", Vehicle, &[Part("native", "VEH_AIM VEH_CAR_AIM VEH_PASSENGER_AIM VEH_BOAT_AIM", "")], &[]),
    bind("vehicle_shoot", Vehicle, &[Part("native", "VEH_ATTACK VEH_CAR_ATTACK VEH_PASSENGER_ATTACK VEH_BOAT_ATTACK", "")], &[]),
    bind("vehicle_duck", Vehicle, &[Part("native", "VEH_DUCK", "")], &[]),
    bind("talk", Vehicle, &[Part("native", "INTERACT_LOCKON_VEH", ""), Part("vehicle", "key:F22 layer:talk", "")], &[]),
    bind("radio_menu", Vehicle, &[Part("vehicle", "toggle:key:F15 toggle:layer:radio", "")], &[]),
    bind("radio_prev", Vehicle, &[Part("vehicle", "tap(350-470):HUD_QUICK_SELECT_AUDIO_SELECTION_PREV tap(0-650):key:F15", "")], &[]),
    bind("radio_next", Vehicle, &[Part("vehicle", "tap(350-470):HUD_QUICK_SELECT_AUDIO_SELECTION_NEXT tap(0-650):key:F15", "")], &[]),
    bind("lean_forward", Vehicle, &[Part("vehicle", "@LEAN_FORWARD", "")], &[]),
    bind("lean_back", Vehicle, &[Part("vehicle", "@LEAN_BACK", "")], &[]),
    // Flying.
    bind("throttle_up", Flight, &[Part("native", "VEH_FLY_THROTTLE_UP VEH_PLANE_THROTTLE_UP", "")], &[]),
    bind("throttle_down", Flight, &[Part("native", "VEH_FLY_THROTTLE_DOWN VEH_PLANE_THROTTLE_DOWN", "")], &[]),
    bind("yaw_left", Flight, &[Part("native", "VEH_FLY_YAW_LEFT VEH_PLANE_YAW_LEFT", "")], &[]),
    bind("yaw_right", Flight, &[Part("native", "VEH_FLY_YAW_RIGHT VEH_PLANE_YAW_RIGHT", "")], &[]),
    bind("pitch_down", Flight, &[Part("heli", "@PITCH_DOWN", ""), Part("plane", "@PITCH_DOWN", "")], &[]),
    bind("pitch_up", Flight, &[Part("heli", "@PITCH_UP", ""), Part("plane", "@PITCH_UP", "")], &[]),
    bind("roll_left", Flight, &[Part("heli", "@ROLL_LEFT", ""), Part("plane", "@ROLL_LEFT", "")], &[]),
    bind("roll_right", Flight, &[Part("heli", "@ROLL_RIGHT", ""), Part("plane", "@ROLL_RIGHT", "")], &[]),
    bind("flight_shoot", Flight, &[Part("native", "VEH_FLY_ATTACK VEH_PLANE_ATTACK", "")], &[]),
    bind("flight_gear", Flight, &[Part("native", "VEH_FLY_VERTICAL_FLIGHT_MODE", "")], &[]),
    // The game's menus and its map.
    bind(
        "accept",
        Menu,
        &[Part("native", "FRONTEND_ACCEPT GAME_MENU_ACCEPT FRONTEND_RDOWN SKIP_CUTSCENE MAP_MENU_ACCEPT FEED_MESSAGE_ACCEPT PHONE_NOTIFICATION_ACCEPT", "")],
        &["menu"],
    ),
    bind("back", Menu, &[Part("native", "FRONTEND_CANCEL GAME_MENU_CANCEL FRONTEND_RRIGHT MAP_MENU_CANCEL FEED_MESSAGE_BACK PHONE_NOTIFICATION_REJECT", "")], &["menu"]),
    bind("menu_up", Menu, &[Part("native", "GAME_MENU_STICK_UP FRONTEND_NAV_UP", "")], &[]),
    bind("menu_down", Menu, &[Part("native", "GAME_MENU_STICK_DOWN FRONTEND_NAV_DOWN", "")], &[]),
    bind("menu_left", Menu, &[Part("native", "GAME_MENU_STICK_LEFT FRONTEND_NAV_LEFT SHOP_MENU_STICK_LEFT SHOP_MENU_LEFT", "")], &[]),
    bind("menu_right", Menu, &[Part("native", "GAME_MENU_STICK_RIGHT FRONTEND_NAV_RIGHT SHOP_MENU_STICK_RIGHT SHOP_MENU_RIGHT", "")], &[]),
    bind("tab_prev", Menu, &[Part("menu", "key:F13", "")], &[]),
    bind("tab_next", Menu, &[Part("native", "FRONTEND_RB GAME_MENU_TAB_RIGHT GAME_MENU_TAB_RIGHT_ALT", "")], &["map"]),
    bind("option", Menu, &[Part("native", "FRONTEND_X FRONTEND_RLEFT GAME_MENU_OPTION MAP_MENU_OPTION", "")], &["map"]),
    bind("option_more", Menu, &[Part("native", "FRONTEND_Y FRONTEND_RUP GAME_MENU_EXTRA_OPTION MAP_MENU_EXTRA_OPTION MAP_POI", "")], &["menu"]),
];

/// Those of one situation, as places in [`BINDS`].
pub fn of(at: Situation) -> impl Iterator<Item = usize> {
    BINDS.iter().enumerate().filter(move |(_, b)| b.at == at).map(|(i, _)| i)
}

/// Why a key was not changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is one of the program's own ([`crate::program_keys`]), or of F13 to F24, which are TrueKeys'.
    Taken,
    /// The file has no name for that key.
    Unnamed,
    /// The wheel can only be one more key of an action that the game reads itself, and this one has none.
    Wheel,
    /// Without a key for it the game's menus could not be used.
    Needed,
    File(String),
}

/// A key's name as the file has it.
pub fn name_of(key: u16) -> String {
    pad::name_of(key)
}

/// The keys no keyboard has.
fn spare(key: u16) -> bool {
    (0x7C..=0x87).contains(&key)
}

/// The wheel's notches, as keys.
pub const WHEEL_UP: u16 = 0x100;
pub const WHEEL_DOWN: u16 = 0x101;

fn is_wheel(key: u16) -> bool {
    matches!(key, WHEEL_UP | WHEEL_DOWN)
}

fn usable(key: u16) -> Result<u16, Refused> {
    if spare(key) || u8::try_from(key).is_ok_and(|vk| crate::program_keys::owner(vk).is_some()) {
        return Err(Refused::Taken);
    }
    if pad::code(&name_of(key)) == Some(key) { Ok(key) } else { Err(Refused::Unnamed) }
}

/// Of what an action is made, for the file that the launcher reads: section, words, others that mean the same.
pub fn parts(i: usize) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    BINDS[i].parts.iter().map(|part| (part.0, part.1, part.2))
}

/// Sections in which another key stands for it, those in which a second key of it goes, and whether it has to have one.
pub fn rules(i: usize) -> (&'static [&'static str], &'static [&'static str], bool) {
    let b = &BINDS[i];
    (b.stand_ins, if b.parts[0].0 == "native" { b.at.sections() } else { &[] }, b.needed())
}

/// A change of a file's text, for examples.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Set(usize, u16),
    Add(usize, u16),
    Clear(usize),
}

/// What the file says after it.
pub fn edited(text: &str, what: Change) -> Result<String, Refused> {
    let mut text = Text::of(text);
    match what {
        Change::Set(i, key) => text.set(&BINDS[i], key)?,
        Change::Add(i, key) => text.also(&BINDS[i], key)?,
        Change::Clear(i) => text.take_all(&BINDS[i]),
    }
    Ok(text.whole())
}

/// The keys that have it in the player's file, the first one before the others.
pub fn keys_of(i: usize) -> Vec<u16> {
    super::with_text(|text| Text::of(text).keys(&BINDS[i]))
}

/// The keys of each of one situation.
pub fn keys(at: Situation) -> Vec<(usize, Vec<u16>)> {
    super::with_text(|text| {
        let text = Text::of(text);
        of(at).map(|i| (i, text.keys(&BINDS[i]))).collect()
    })
}

/// Every key that the player's file has for playing.
pub(crate) fn all_keys() -> Vec<u16> {
    super::with_text(|text| played(&Text::of(text)))
}

#[cfg(test)]
pub(crate) fn usual_keys() -> Vec<u16> {
    played(&Text::of(USUAL))
}

fn played(text: &Text) -> Vec<u16> {
    let mut all: Vec<u16> = text.lines.iter().filter_map(|raw| line(raw)).filter(|l| !l.words.is_empty()).filter_map(|l| pad::code(l.key)).filter(|&key| !spare(key)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The others of the same situation on a key.
pub fn sharing(i: usize, key: u16) -> Vec<usize> {
    super::with_text(|text| shares(&Text::of(text), i, key))
}

fn shares(text: &Text, i: usize, key: u16) -> Vec<usize> {
    of(BINDS[i].at).filter(|&other| other != i && text.keys(&BINDS[other]).contains(&key)).collect()
}

/// It is on this key from now on, in the place of the first it had.
pub fn set(i: usize, key: u16) -> Result<PathBuf, Refused> {
    let key = usable(key)?;
    change(|text| text.set(&BINDS[i], key))
}

/// This key does it too from now on.
pub fn add(i: usize, key: u16) -> Result<PathBuf, Refused> {
    let key = usable(key)?;
    change(|text| text.also(&BINDS[i], key))
}

/// No key does it from now on.
pub fn clear(i: usize) -> Result<PathBuf, Refused> {
    if BINDS[i].needed() {
        return Err(Refused::Needed);
    }
    change(|text| {
        text.take_all(&BINDS[i]);
        Ok(())
    })
}

/// Every key as it usually is; what the file says of the mouse stays, and what it said is kept beside it.
pub fn reset() -> Result<PathBuf, Refused> {
    let file = file().ok_or_else(|| Refused::File("there is no folder for truekeys.ini".into()))?;
    let theirs = text_of(&file).unwrap_or_default();
    let new = usual_with_mouse_of(&theirs);
    crate::mnk::keep_old(&file, &new).map_err(|e| Refused::File(e.to_string()))?;
    super::write(&file, &new).map_err(Refused::File)?;
    Ok(file)
}

fn usual_with_mouse_of(theirs: &str) -> String {
    let within = theirs.lines().skip_while(|line| !line.trim().eq_ignore_ascii_case("[mouse]")).skip(1).take_while(|line| !line.trim().starts_with('['));
    let set = within.filter_map(|line| line.split('#').next()?.split_once('='));
    set.fold(USUAL.to_owned(), |text, (name, value)| super::with(&text, name.trim(), value.trim()))
}

/// What the player's file says at this moment: the launcher changes it too.
fn now(file: &std::path::Path) -> Result<String, Refused> {
    match text_of(file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(USUAL.to_owned()),
        // (It is not written over.)
        Err(e) => Err(Refused::File(format!("{}: {e}", file.display()))),
    }
}

fn change(what: impl Fn(&mut Text) -> Result<(), Refused>) -> Result<PathBuf, Refused> {
    let file = file().ok_or_else(|| Refused::File("there is no folder for truekeys.ini".into()))?;
    for _ in 0..5 {
        let before = now(&file)?;
        let mut text = Text::of(&before);
        what(&mut text)?;
        // (And what files from before lack: a key that has a line of its own on foot shut out half of an action.)
    for b in BINDS {
        text.reach(b);
    }
        let after = text.whole();
        // (A line that TrueKeys would not understand is never written.)
        if pad::problems(&after) > pad::problems(&before) {
            return Err(Refused::File("the new line would not be understood".into()));
        }
        // (Somebody else wrote it meanwhile: once more, from what it says by now.)
        if now(&file)? == before {
            super::write(&file, &after).map_err(Refused::File)?;
            return Ok(file);
        }
    }
    Err(Refused::File("another program keeps changing truekeys.ini".into()))
}

// ---- A player's keys as a list, to keep and to give to others --------------------------------------------------------------------------------

/// Every action and its keys, as names with commas between them; `none` without one.
pub fn listed() -> Vec<(&'static str, String)> {
    super::with_text(|text| list_of(&Text::of(text)))
}

fn list_of(text: &Text) -> Vec<(&'static str, String)> {
    let named = |b: &Bind| text.keys(b).into_iter().map(name_of).collect::<Vec<_>>();
    BINDS.iter().map(|b| (b.id, Some(named(b)).filter(|keys| !keys.is_empty()).map_or_else(|| "none".to_owned(), |keys| keys.join(", ")))).collect()
}

/// Gives the actions these keys, all at once. What is no action or no key of a keyboard is left out: lists come from strangers. How many lines counted.
pub fn give(these: &[(String, String)]) -> Result<usize, Refused> {
    let known = |id: &str| BINDS.iter().find(|b| b.id.eq_ignore_ascii_case(id));
    let all: Vec<(&Bind, Vec<u16>)> = these.iter().filter_map(|(id, keys)| Some((known(id)?, keys_in(keys)?))).collect();
    change(|text| {
        for (b, keys) in &all {
            text.assign(b, keys);
        }
        Ok(())
    })?;
    Ok(all.len())
}

/// The keys in a text of them, at most eight; nothing where one of them is none.
fn keys_in(text: &str) -> Option<Vec<u16>> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Some(Vec::new());
    }
    let keys: Option<Vec<u16>> = text.split(',').map(|name| pad::code(name.trim()).and_then(|key| usable(key).ok())).collect();
    keys.filter(|keys| (1..=8).contains(&keys.len()))
}

/// The file, line by line.
struct Text {
    lines: Vec<String>,
    end: &'static str,
    /// It ended with a line's end.
    closed: bool,
    /// The words of the action that is being moved: no section gets them from the one above it.
    moving: Vec<String>,
}

/// `Key = words # comment`, taken apart.
struct Line<'a> {
    key: &'a str,
    words: Vec<&'a str>,
    /// With the space before it.
    comment: &'a str,
}

fn line(raw: &str) -> Option<Line<'_>> {
    let (said, comment) = raw.split_at(raw.find('#').unwrap_or(raw.len()));
    let (key, words) = said.split_once('=')?;
    let space = said.len() - said.trim_end().len();
    let comment = if comment.is_empty() { "" } else { &raw[said.len() - space.min(said.len())..] };
    Some(Line { key: key.trim(), words: words.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect(), comment })
}

fn written(key: &str, words: &[String], comment: &str) -> String {
    let words = words.join(" ");
    format!("{key} ={}{words}{comment}", if words.is_empty() { "" } else { " " })
}

fn same(word: &str, other: &str) -> bool {
    let bare = |w: &str| w.strip_prefix("INPUT_").map_or_else(|| w.to_owned(), str::to_owned);
    bare(word).eq_ignore_ascii_case(&bare(other))
}

/// The section a line begins, and the one it falls back to.
fn head(raw: &str) -> Option<(String, Option<String>)> {
    let said = raw.split('#').next().unwrap_or("").trim().strip_prefix('[')?.strip_suffix(']')?;
    let (name, parent) = said.split_once(':').map_or((said.trim(), None), |(name, parent)| (name.trim(), Some(parent.trim())));
    let parent = match parent {
        Some("-" | "") => None,
        Some(parent) => Some(parent.to_owned()),
        None if matches!(name, "common" | "options" | "native" | "mouse" | "groups") => None,
        None => Some("common".to_owned()),
    };
    Some((name.to_owned(), parent))
}

impl Text {
    fn of(text: &str) -> Self {
        Self { lines: text.lines().map(str::to_owned).collect(), end: if text.contains("\r\n") { "\r\n" } else { "\n" }, closed: text.is_empty() || text.ends_with('\n'), moving: Vec::new() }
    }

    fn whole(&self) -> String {
        self.lines.join(self.end) + if self.closed { self.end } else { "" }
    }

    /// The lines of a section, by their places. (Its head can be there more than once.)
    fn within(&self, section: &str) -> Vec<usize> {
        let mut here = false;
        let mut all = Vec::new();
        for (n, raw) in self.lines.iter().enumerate() {
            if let Some((name, _)) = head(raw) {
                here = name == section;
            } else if here && line(raw).is_some() {
                all.push(n);
            }
        }
        all
    }

    fn head_of(&self, section: &str) -> Option<usize> {
        self.lines.iter().position(|raw| head(raw).is_some_and(|(name, _)| name == section))
    }

    fn parent(&self, section: &str) -> Option<String> {
        head(&self.lines[self.head_of(section)?])?.1
    }

    /// The line of a key that counts in a section: the last one. (In `[native]` all do.)
    fn of_key(&self, section: &str, key: u16) -> Option<usize> {
        self.within(section).into_iter().rev().find(|&n| line(&self.lines[n]).is_some_and(|l| pad::code(l.key) == Some(key)))
    }

    /// The words of a part, with the weapon wheel's key in its place.
    fn words(&self, words: &str) -> Vec<String> {
        let wheel = || self.find("native", "OPEN_WHEEL_MENU").map_or_else(|| "Tab".to_owned(), name_of);
        words.split(' ').filter(|w| !w.is_empty()).map(|w| if w.contains(WHEEL) { w.replace(WHEEL, &wheel()) } else { w.to_owned() }).collect()
    }

    fn find(&self, section: &str, word: &str) -> Option<u16> {
        self.within(section).into_iter().find_map(|n| {
            let l = line(&self.lines[n])?;
            let key = pad::code(l.key).filter(|&key| !spare(key))?;
            // (Of several lines of a key only the last counts, but not in `[native]`.)
            let counts = section == "native" || self.of_key(section, key) == Some(n);
            (counts && l.words.iter().any(|w| same(w, word))).then_some(key)
        })
    }

    fn option(&self, name: &str) -> Option<usize> {
        self.within("options").into_iter().find(|&n| line(&self.lines[n]).is_some_and(|l| l.key.eq_ignore_ascii_case(name)))
    }

    fn key(&self, b: &Bind) -> Option<u16> {
        // (At the pool table a key has words of its neighbour's too.
        // And where the game reads a key itself, that key alone is it: another can press one of the words besides, as the nitro does the horn.)
        let counts = if b.parts[0].0 == "native" { &b.parts[..1] } else { b.parts };
        counts.iter().filter(|part| !matches!(part.0, "pool_ball" | "pool_cue")).find_map(|Part(section, words, also)| {
            let first = self.words(words).into_iter().next();
            first.into_iter().chain(self.words(also)).find_map(|word| self.find(section, &word))
        })
    }

    /// What a second key has for an action that the game reads itself: it stands for the first.
    fn standing(main: u16) -> String {
        format!("key:{}", name_of(main))
    }

    /// The keys of a section with one of these words, in their order.
    fn all_with(&self, section: &str, words: &[String]) -> Vec<u16> {
        let with = |&n: &usize| {
            let l = line(&self.lines[n])?;
            let key = pad::code(l.key).filter(|&key| !spare(key))?;
            (self.of_key(section, key) == Some(n) && l.words.iter().any(|w| words.iter().any(|mine| same(mine, w)))).then_some(key)
        };
        self.within(section).iter().filter_map(with).collect()
    }

    fn keys(&self, b: &Bind) -> Vec<u16> {
        let Some(main) = self.key(b) else { return Vec::new() };
        let mut all = vec![main];
        let Part(section, words, also) = &b.parts[0];
        let others: Vec<u16> = if *section == "native" {
            b.at.sections().iter().flat_map(|section| self.all_with(section, &[Self::standing(main)])).collect()
        } else {
            let first = self.words(words).into_iter().take(1).chain(self.words(also)).collect::<Vec<_>>();
            self.all_with(section, &first)
        };
        for key in others {
            if !all.contains(&key) {
                all.push(key);
            }
        }
        all
    }

    /// In the place of the first key. The wheel can only be another one of an action that the game reads itself.
    fn set(&mut self, b: &Bind, new: u16) -> Result<(), Refused> {
        if b.parts[0].0 == "native" {
            if is_wheel(new) {
                return self.also(b, new);
            }
            if let Some(old) = self.key(b).filter(|&old| old != new) {
                self.no_longer_stands(b, new, old);
            }
        }
        self.put(b, new);
        Ok(())
    }

    fn also(&mut self, b: &Bind, new: u16) -> Result<(), Refused> {
        let Some(main) = self.key(b) else {
            if b.parts[0].0 == "native" && is_wheel(new) {
                return Err(Refused::Wheel);
            }
            self.put(b, new);
            return Ok(());
        };
        if self.keys(b).contains(&new) {
            return Ok(());
        }
        self.moving = Vec::new();
        if b.parts[0].0 == "native" {
            for section in b.at.sections() {
                if self.head_of(section).is_some() {
                    let words = [Self::standing(main)];
                    let after = self.all_with(section, &words).last().and_then(|&key| self.of_key(section, key)).map(|n| n + 1);
                    self.add(section, new, &words, "", after);
                }
            }
            return Ok(());
        }
        for Part(section, words, also) in b.parts {
            let all: Vec<String> = self.words(words).into_iter().chain(self.words(also)).collect();
            let Some(n) = self.of_key(section, main).filter(|_| *section != "options") else { continue };
            let mine: Vec<String> = line(&self.lines[n]).map_or(Vec::new(), |l| l.words.iter().filter(|w| all.iter().any(|m| same(m, w))).map(|w| (*w).to_owned()).collect());
            if !mine.is_empty() {
                // (Behind the keys it has: the first in the file is its first.)
                let after = self.all_with(section, &mine[..1]).last().and_then(|&key| self.of_key(section, key)).unwrap_or(n);
                self.add(section, new, &mine, "", Some(after + 1));
            }
        }
        self.reach(b);
        Ok(())
    }

    /// Key `key` does what it does itself again, and not what `main` does.
    fn no_longer_stands(&mut self, b: &Bind, key: u16, main: u16) {
        for section in b.at.sections() {
            self.moved(section, key, None, &[Self::standing(main)]);
        }
    }

    /// All its keys are gone.
    fn take_all(&mut self, b: &Bind) {
        if b.parts[0].0 == "native"
            && let [main, others @ ..] = &self.keys(b)[..]
        {
            for &key in others {
                self.no_longer_stands(b, key, *main);
            }
        }
        for _ in 0..32 {
            if self.key(b).is_none() {
                break;
            }
            self.take(b);
        }
    }

    fn assign(&mut self, b: &Bind, keys: &[u16]) {
        if self.keys(b) == keys || keys.is_empty() && b.needed() {
            return;
        }
        // (The first of an action the game reads itself is no notch of the wheel.)
        let first = keys.iter().position(|&key| b.parts[0].0 != "native" || !is_wheel(key));
        let Some(first) = first else {
            if keys.is_empty() {
                self.take_all(b);
            }
            return;
        };
        for key in self.keys(b).into_iter().skip(1) {
            if b.parts[0].0 == "native" {
                let main = self.key(b).unwrap_or(key);
                self.no_longer_stands(b, key, main);
            } else {
                self.change(b, Some(key), None);
            }
        }
        let _ = self.set(b, keys[first]);
        for &key in keys {
            let _ = self.also(b, key);
        }
    }

    fn take(&mut self, b: &Bind) {
        let Some(old) = self.key(b) else { return };
        self.change(b, Some(old), None);
    }

    fn put(&mut self, b: &Bind, new: u16) {
        let old = self.key(b);
        if old != Some(new) {
            self.change(b, old, Some(new));
        }
    }

    /// What a part with no words of its own has from the section above: that section's name and the words.
    fn handed_down(&self, b: &Bind) -> Vec<(String, Vec<String>)> {
        let mut all = Vec::new();
        for Part(section, _, also) in b.parts.iter().filter(|Part(s, words, _)| words.is_empty() && *s != "options") {
            let Some(parent) = self.parent(section) else { continue };
            let theirs: Vec<String> = b.parts.iter().filter(|o| o.0 == parent).flat_map(|o| self.words(o.1)).collect();
            let shared: Vec<String> = self.words(also).into_iter().filter(|w| theirs.iter().any(|t| same(t, w))).collect();
            if !shared.is_empty() {
                all.push((parent, shared));
            }
        }
        all
    }

    /// The sections that fall back on this one, directly or through another.
    fn below(&self, section: &str) -> Vec<String> {
        let falls = |name: &str| {
            let mut above = self.parent(name);
            for _ in 0..8 {
                match above {
                    Some(name) if name == section => return true,
                    Some(name) => above = self.parent(&name),
                    None => break,
                }
            }
            false
        };
        self.lines.iter().filter_map(|raw| head(raw)).map(|(name, _)| name).filter(|name| falls(name)).collect()
    }

    /// A key with a line of its own in one of those sections shuts out what the section above gives it: that goes on the line too.
    fn reach(&mut self, b: &Bind) {
        self.moving = Vec::new();
        for (parent, shared) in self.handed_down(b) {
            for key in self.all_with(&parent, &shared) {
                for section in self.below(&parent) {
                    let lacks = self.of_key(&section, key).and_then(|n| line(&self.lines[n])).is_some_and(|l| !shared.iter().all(|w| l.words.iter().any(|there| same(there, w))));
                    if lacks {
                        self.add(&section, key, &shared, "", None);
                    }
                }
            }
        }
    }

    fn change(&mut self, b: &Bind, old: Option<u16>, new: Option<u16>) {
        self.moving = b.parts.iter().filter(|part| part.0 != "options").flat_map(|Part(_, words, also)| [self.words(words), self.words(also)].concat()).collect();
        for Part(section, words, also) in b.parts {
            if *section == "options" {
                self.set_option(words, new);
                continue;
            }
            let mine = self.words(words);
            match old {
                Some(old) => {
                    let all: Vec<_> = mine.into_iter().chain(self.words(also)).collect();
                    self.moved(section, old, new, &all);
                }
                // It had no key: all it needs is put in anew.
                None => {
                    if let Some(new) = new.filter(|_| !mine.is_empty()) {
                        self.add(section, new, &mine, "", None);
                    }
                }
            }
        }
        if let Some(old) = old.filter(|&old| new != Some(old)) {
            // (`[foot]`, a part of the action's own, was seen to above.)
            for (parent, shared) in self.handed_down(b) {
                for section in self.below(&parent).into_iter().filter(|s| !b.parts.iter().any(|p| p.0 == *s)) {
                    self.moved(&section, old, None, &shared);
                }
            }
        }
        let was = old.or_else(|| Text::of(USUAL).key(b));
        if let (Some(old), Some(new)) = (was, new) {
            for section in b.stand_ins {
                self.stand_in(section, &name_of(old), &name_of(new), true);
            }
            if b.parts[0].0 == "native" {
                for section in b.at.sections() {
                    self.stand_in(section, &name_of(old), &name_of(new), false);
                }
            }
        }
        self.reach(b);
    }

    fn set_option(&mut self, name: &str, key: Option<u16>) {
        let value = key.map(name_of).into_iter().collect::<Vec<_>>();
        match self.option(name) {
            Some(n) => {
                let comment = line(&self.lines[n]).map_or(String::new(), |l| l.comment.to_owned());
                self.lines[n] = written(name, &value, &comment);
            }
            None => {
                let at = self.begun("options");
                self.lines.insert(at, written(name, &value, ""));
            }
        }
    }

    /// Where the lines of a section begin. One that is not there is put at the end.
    fn begun(&mut self, section: &str) -> usize {
        if let Some(n) = self.head_of(section) {
            return n + 1;
        }
        self.lines.push(format!("[{section}]"));
        self.lines.len()
    }

    /// The words among `all` go from one key of a section to another, or away.
    fn moved(&mut self, section: &str, old: u16, new: Option<u16>, all: &[String]) {
        let native = section == "native";
        let lines: Vec<usize> = if native {
            self.within(section).into_iter().rev().filter(|&n| line(&self.lines[n]).is_some_and(|l| pad::code(l.key) == Some(old))).collect()
        } else {
            self.of_key(section, old).into_iter().collect()
        };
        for n in lines {
            let raw = self.lines[n].clone();
            let Some(l) = line(&raw) else { continue };
            let (taken, left): (Vec<_>, Vec<_>) = l.words.iter().map(|w| (*w).to_owned()).partition(|w| all.iter().any(|mine| same(mine, w)));
            if taken.is_empty() {
                // (Nothing on this key here, so that a parent's does not count: so for the new one.)
                if let Some(new) = new.filter(|&new| l.words.is_empty() && self.of_key(section, new).is_none()) {
                    self.lines[n] = written(&name_of(new), &[], l.comment);
                }
                continue;
            }
            if !left.is_empty() {
                self.lines[n] = written(l.key, &left, l.comment);
                if let Some(new) = new {
                    self.add(section, new, &taken, "", Some(n + 1));
                }
                continue;
            }
            // The line had nothing else. Where a section above has something on that key it stays without words, or that would be back.
            let stays = !native && !self.above(section, old).is_empty();
            let comment = if new.is_some() { "" } else { l.comment };
            if stays || !comment.is_empty() {
                self.lines[n] = if stays { written(l.key, &[], comment) } else { comment.trim().to_owned() };
            } else {
                self.lines.remove(n);
            }
            if let Some(new) = new {
                self.add(section, new, &taken, l.comment, Some(n + usize::from(stays)));
            }
        }
        // The sections that fall back on this one and shut that key out shut out the new one.
        let Some(new) = new.filter(|_| !native) else { return };
        let names: Vec<String> = self.lines.iter().filter_map(|raw| head(raw)).filter(|(_, parent)| parent.as_deref() == Some(section)).map(|(name, _)| name).collect();
        for child in names {
            let Some(n) = self.of_key(&child, old).filter(|_| self.of_key(&child, new).is_none()) else { continue };
            let Some(comment) = line(&self.lines[n]).filter(|l| l.words.is_empty()).map(|l| l.comment.to_owned()) else { continue };
            self.lines[n] = written(&name_of(new), &[], &comment);
        }
    }

    /// What a key does by the sections this one falls back on.
    fn above(&self, section: &str, key: u16) -> Vec<String> {
        let mut above = self.parent(section);
        for _ in 0..8 {
            let Some(name) = above else { break };
            if let Some(n) = self.of_key(&name, key) {
                return line(&self.lines[n]).map_or(Vec::new(), |l| l.words.iter().map(|w| (*w).to_owned()).collect());
            }
            above = self.parent(&name);
        }
        Vec::new()
    }

    /// Words for a key of a section, besides what it does there already.
    fn add(&mut self, section: &str, key: u16, words: &[String], comment: &str, at: Option<usize>) {
        if section != "native"
            && let Some(n) = self.of_key(section, key)
        {
            let raw = self.lines[n].clone();
            let Some(l) = line(&raw) else { return };
            let mut all: Vec<String> = l.words.iter().map(|w| (*w).to_owned()).collect();
            all.extend(words.iter().filter(|w| !l.words.iter().any(|there| same(there, w))).cloned());
            self.lines[n] = written(l.key, &all, l.comment);
            return;
        }
        // What the key does by the sections this one falls back on it goes on doing.
        let mut all = if section == "native" { Vec::new() } else { self.above(section, key) };
        all.retain(|w| !self.moving.iter().any(|mine| same(mine, w)));
        all.extend(words.iter().filter(|w| !all.iter().any(|there| same(there, w))).cloned().collect::<Vec<_>>());
        let at = at.unwrap_or_else(|| self.begun(section));
        self.lines.insert(at, written(&name_of(key), &all, comment));
    }

    /// Keys of a section that stood for `old` stand for `new`, held or tapped as before; `how` is not to count: only those that are that key all the time.
    /// (A key that stands for itself goes on doing so.)
    fn stand_in(&mut self, section: &str, old: &str, new: &str, how: bool) {
        for n in self.within(section) {
            let raw = self.lines[n].clone();
            let Some(l) = line(&raw).filter(|l| !l.key.eq_ignore_ascii_case(old)) else { continue };
            let is = |w: &str| w.rsplit_once("key:").filter(|(before, key)| key.eq_ignore_ascii_case(old) && (how || before.is_empty())).map(|(how, _)| format!("{how}key:{new}"));
            if l.words.iter().any(|w| is(w).is_some()) {
                let words: Vec<String> = l.words.iter().map(|w| is(w).unwrap_or_else(|| (*w).to_owned())).collect();
                self.lines[n] = written(l.key, &words, l.comment);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The usual file as the repository has it, however this copy ends its lines.
    static LF: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| USUAL.replace("\r\n", "\n"));

    fn at(id: &str) -> usize {
        BINDS.iter().position(|b| b.id == id).expect(id)
    }

    fn code(name: &str) -> u16 {
        pad::code(name).expect(name)
    }

    fn key(text: &str, id: &str) -> Option<String> {
        Text::of(text).key(&BINDS[at(id)]).map(name_of)
    }

    fn put(text: &str, id: &str, new: &str) -> String {
        let mut t = Text::of(text);
        t.put(&BINDS[at(id)], code(new));
        t.whole()
    }

    fn take(text: &str, id: &str) -> String {
        let mut t = Text::of(text);
        t.take(&BINDS[at(id)]);
        t.whole()
    }

    /// The lines that are only in the first of two texts.
    fn only<'a>(one: &'a str, other: &str) -> Vec<&'a str> {
        one.lines().filter(|l| !other.lines().any(|o| o == *l)).collect()
    }

    #[test]
    fn everything_has_a_key_in_the_usual_file_and_can_have_another() {
        for (i, b) in BINDS.iter().enumerate() {
            let old = Text::of(&LF).key(b).unwrap_or_else(|| panic!("{} has no key", b.id));
            assert!(BINDS[..i].iter().all(|o| o.id != b.id), "{}", b.id);
            let new = put(&LF, b.id, "Insert");
            assert_eq!(key(&new, b.id).as_deref(), Some("Insert"), "{}", b.id);
            assert_eq!(pad::problems(&new), 0, "{}", b.id);
            // Every comment is still there, and back again it says what it said.
            let comments = |text: &str| text.lines().filter(|l| l.starts_with('#')).count();
            assert_eq!(comments(&new), comments(&LF), "{}", b.id);
            let back = put(&new, b.id, &name_of(old));
            assert_eq!(key(&back, b.id), Some(name_of(old)), "{}", b.id);
            let (is, was) = (meant(&back), meant(&LF));
            assert!(is == was, "{}: more {:?}, less {:?}", b.id, is.difference(&was).collect::<Vec<_>>(), was.difference(&is).collect::<Vec<_>>());
            // Without a key, and with one again.
            let without = take(&LF, b.id);
            assert_eq!((key(&without, b.id), pad::problems(&without)), (None, 0), "{}", b.id);
            assert_eq!(key(&put(&without, b.id, "Insert"), b.id).as_deref(), Some("Insert"), "{}", b.id);
        }
    }

    /// What a file says, whatever the order of its lines and words: section, key, words. A key without words is left out where nothing is above it.
    fn meant(text: &str) -> std::collections::BTreeSet<String> {
        let t = Text::of(text);
        let mut all = std::collections::BTreeSet::new();
        for (section, _) in t.lines.iter().filter_map(|l| head(l)) {
            for n in t.within(&section) {
                let l = line(&t.lines[n]).unwrap();
                if l.words.is_empty() && section != "options" {
                    let here = pad::code(l.key).and_then(|key| t.of_key(&section, key));
                    if here == Some(n) && section != "foot" && section != "common" {
                        all.insert(format!("[{section}] {} =", l.key));
                    }
                }
                all.extend(l.words.iter().map(|w| format!("[{section}] {} = {w}", l.key)));
            }
        }
        all
    }

    #[test]
    fn one_action_moves_and_the_rest_of_its_line_stays() {
        let new = put(&LF, "jump", "X");
        assert!(new.contains("\nX = JUMP\n") && !new.lines().any(|l| l.trim() == "Space = JUMP"));
        // The dive's word goes along; the other words of that line do not.
        assert!(new.contains("X = DIVE_ASCEND\n") && new.contains("Space = MINIGAME_ARCADE_BEAT_EM_UP_DEFEND "));
        let new = put(&LF, "sprint", "Mouse4");
        assert_eq!(only(&new, &LF), ["Mouse4 = SPRINT VEH_PUSHBIKE_SPRINT_ALT   # bicycle sprint too; aim down the sight is F19 ([aim] V)"]);
        assert_eq!(LF.lines().count(), new.lines().count());
    }

    #[test]
    fn prefixes_and_line_ends_stay_and_the_key_left_behind_is_shut() {
        let own = LF.replace("E = short(0-80):key:F21", "E = short(0-90):key:F21").replace('\n', "\r\n");
        let new = put(&own, "interact", "T");
        assert!(!new.replace("\r\n", "").contains('\n'));
        // (His own times are no words of the menu's: they stay where they were, with a key that does nothing else.)
        assert!(new.contains("\r\nE = short(0-90):key:F21\r\nT = short(115-195):key:F22 hold:key:F22\r\n"), "{:?}", only(&new, &own));
        let new = put(&LF, "interact", "T");
        assert!(new.contains("\nE =\nT = short(0-80):key:F21 short(115-195):key:F22 hold:key:F22\n"), "{:?}", only(&new, &LF));
        assert_eq!(key(&new, "talk").as_deref(), Some("E"), "in vehicles it is as it was");
    }

    #[test]
    fn what_belongs_together_goes_together() {
        // The aim: the game's own key for it, and the section for aiming.
        let new = put(&LF, "aim", "Mouse5");
        assert!(new.contains("\nMouse5 = AIM INTERACT_LOCKON MELEE_STRAFE\n") && new.contains("\naim_key = Mouse5\n"));
        // The wheel, with what holds it open and the tap that puts the weapon away.
        let new = put(&LF, "weapon_wheel", "Mouse4");
        assert!(new.contains("\nMouse4 = key:F13 ") && new.contains("\nX = tap:key:Mouse4 ") && new.contains("Mouse4 = OPEN_WHEEL_MENU ID_34B "));
        assert_eq!(key(&new, "holster").as_deref(), Some("X"));
        // Accepting: Enter and the click go on standing for it.
        let new = put(&LF, "accept", "Z");
        assert!(new.contains("\nEnter = key:Z ") && new.contains("\nMouse1 = key:Z ") && new.contains("\nZ = FRONTEND_ACCEPT GAME_MENU_ACCEPT FRONTEND_RDOWN SKIP_CUTSCENE\n"));
        // Focus keeps its second key behind the first.
        let new = put(&LF, "focus", "B");
        assert!(new.contains("\nB = SPECIAL_ABILITY\nF14 = SPECIAL_ABILITY\n") && new.contains("\nB = key:F14 "));
    }

    /// What hits and chokes somebody who is held (F24) stays with the punches, whichever key they get.
    #[test]
    fn hitting_whoever_is_held_goes_along_with_the_punches() {
        let on = |text: &str, section: &str, name: &str| {
            let t = Text::of(text);
            t.of_key(section, code(name)).and_then(|n| line(&t.lines[n]).map(|l| l.words.join(" "))).unwrap_or_default()
        };
        let new = put(&LF, "reload", "T");
        assert_eq!((on(&new, "foot", "T"), on(&new, "melee", "T")), ("key:F23 key:F24".into(), "short:key:F23 short:key:F24 hold:key:F24".into()));
        assert!(!on(&new, "foot", "R").contains("F24") && !on(&new, "melee", "R").contains("F24"));
        let new = put(&LF, "shoot", "X");
        assert_eq!((on(&new, "melee", "X"), on(&new, "melee", "Mouse1")), ("key:F23 key:F24".into(), String::new()));
    }

    #[test]
    fn steering_does_not_come_back_in_the_air() {
        let new = put(&put(&LF, "steer_left", "Left"), "steer_right", "Right");
        let t = Text::of(&new);
        for section in ["heli", "plane", "passenger"] {
            for name in ["Left", "Right"] {
                let n = t.of_key(section, code(name)).unwrap_or_else(|| panic!("[{section}] {name}"));
                assert!(line(&t.lines[n]).unwrap().words.is_empty(), "[{section}] {name}");
            }
        }
        assert!(new.contains("\nLeft = LOCKPICK_LEFT_LR*-1 VEH_BOAT_TURN_LR*-1 "));
    }

    #[test]
    fn a_key_goes_on_doing_what_it_did_for_the_section_above() {
        // V is the camera everywhere: on foot it does both now, and the menu says so.
        let new = put(&LF, "interact", "V");
        assert!(new.contains("\nV = key:F20 short(0-80):key:F21 "), "{:?}", only(&new, &LF));
        let t = Text::of(&new);
        assert_eq!(shares(&t, at("interact"), code("V")), [at("camera")]);
        // The camera moved off: on foot too.
        let new = put(&new, "camera", "Insert");
        assert!(!new.contains("\nV = key:F20") && key(&new, "interact").as_deref() == Some("V"), "{:?}", only(&new, &LF));
    }

    #[test]
    fn two_on_one_key_are_told_and_only_in_the_same_situation() {
        let usual = Text::of(&LF);
        for (i, b) in BINDS.iter().enumerate() {
            let with: Vec<_> = usual.key(b).map(|key| shares(&usual, i, key)).unwrap_or_default().into_iter().map(|o| BINDS[o].id).collect();
            let want: &[&str] = match b.id {
                "throw" => &["answer_yes"],
                "answer_yes" => &["throw"],
                _ => &[],
            };
            assert_eq!(with, want, "{}", b.id);
        }
        let new = put(&LF, "jump", "R");
        assert_eq!(shares(&Text::of(&new), at("jump"), code("R")), [at("reload")]);
    }

    #[test]
    fn the_programs_keys_and_those_without_a_name_are_refused() {
        assert_eq!([0x70, 0x79, 0x7C, 0x00].map(|key| usable(key).err()), [Some(Refused::Taken), Some(Refused::Taken), Some(Refused::Taken), Some(Refused::Unnamed)]);
        // Every other key has a name that is read back: those of ISO and Brazilian keyboards, the lock keys, and those only a number names.
        for key in (1..0xFFu16).chain([WHEEL_UP, WHEEL_DOWN]).filter(|&key| !matches!(key, 0x70 | 0x71 | 0x76 | 0x78 | 0x79 | 0x23) && !spare(key)) {
            assert_eq!((usable(key), pad::code(&name_of(key))), (Ok(key), Some(key)), "{key:#x}");
        }
        assert_eq!([0xE2, 0xC1, 0x90, 0xA6].map(name_of), ["Oem102", "AbntC1", "NumLock", "vk0xa6"]);
        assert!(BINDS[at("accept")].needed() && !BINDS[at("jump")].needed());
    }

    fn keys(text: &str, id: &str) -> Vec<String> {
        Text::of(text).keys(&BINDS[at(id)]).into_iter().map(name_of).collect()
    }

    fn also(text: &str, id: &str, new: &str) -> String {
        let mut t = Text::of(text);
        t.also(&BINDS[at(id)], code(new)).unwrap();
        t.whole()
    }

    #[test]
    fn an_action_can_have_several_keys() {
        assert_eq!((keys(&LF, "accept"), keys(&LF, "look_behind")), (vec!["Space".into(), "Enter".into(), "Mouse1".into()], vec!["C".into(), "Mouse3".to_owned()]));
        for b in BINDS {
            let new = also(&also(&LF, b.id, "Insert"), b.id, "WheelDown");
            let had = keys(&LF, b.id);
            let now = keys(&new, b.id);
            assert!(had.iter().chain(&["Insert".into(), "WheelDown".into()]).all(|k| now.contains(k)), "{}: {now:?}", b.id);
            assert_eq!(pad::problems(&new), 0, "{}", b.id);
            assert!(now[0] == had[0] || b.parts[0].0 != "native", "{}", b.id);
            // The first one changes, the others stay; and all go at once.
            let first = now[0].clone();
            let other = put_first(&new, b.id, "Home");
            let now = keys(&other, b.id);
            assert!(now.contains(&"Home".into()) && now.contains(&"Insert".into()) && !now.contains(&first), "{}: {now:?}", b.id);
            let mut t = Text::of(&new);
            t.take_all(&BINDS[at(b.id)]);
            assert!(t.keys(b).is_empty() && !t.whole().contains("Insert = key:"), "{}", b.id);
        }
        // One of the others becomes the first: it stands for itself no more.
        let new = put_first(&also(&LF, "jump", "Insert"), "jump", "Insert");
        assert_eq!(keys(&new, "jump"), ["Insert"]);
        assert!(!new.contains("key:Insert"));
        let mut t = Text::of(&take(&LF, "jump"));
        assert_eq!(t.also(&BINDS[at("jump")], WHEEL_UP), Err(Refused::Wheel));
    }

    fn put_first(text: &str, id: &str, new: &str) -> String {
        let mut t = Text::of(text);
        t.set(&BINDS[at(id)], code(new)).unwrap();
        t.whole()
    }

    #[test]
    fn a_list_of_keys_goes_into_any_file() {
        // What the usual file says changes nothing in it.
        let usual = list_of(&Text::of(&LF));
        let give = |text: &str, list: &[(&'static str, String)]| {
            let mut t = Text::of(text);
            for (id, keys) in list {
                t.assign(&BINDS[at(id)], &keys_in(keys).unwrap_or_else(|| panic!("{id} = {keys}")));
            }
            t.whole()
        };
        assert_eq!(give(&LF, &usual), *LF);
        // Somebody else's, and back.
        let mut own = LF.clone();
        for (id, key) in [("jump", "X"), ("move_up", "Up"), ("weapon_next", "Mouse4"), ("accept", "Z"), ("aim", "Mouse5"), ("steer_left", "Left")] {
            own = also(&put_first(&own, id, key), id, "Home");
        }
        own = take(&own, "ping");
        let list = list_of(&Text::of(&own));
        let new = give(&LF, &list);
        // (Which of several comes first can change: the file has them in its own order.)
        let sorted = |list: Vec<(&'static str, String)>| list.into_iter().map(|(id, keys)| (id, keys.split(", ").map(str::to_owned).collect::<std::collections::BTreeSet<_>>())).collect::<Vec<_>>();
        assert_eq!((sorted(list_of(&Text::of(&new))), pad::problems(&new)), (sorted(list), 0));
        assert_eq!(sorted(list_of(&Text::of(&give(&new, &usual)))), sorted(usual));
        assert_eq!((keys_in("none"), keys_in("W, Nonsense"), keys_in("F1"), keys_in("")), (Some(vec![]), None, None, None));
    }

    #[test]
    fn a_layout_of_somebodys_own_is_read_and_changed() {
        let own = "; mine\n[native]\nSpace = INPUT_JUMP # up\n[foot]\nZ = MOVE_UP_ONLY\nZ = MOVE_UP_ONLY PHONE\n";
        assert_eq!((key(own, "move_up").as_deref(), key(own, "jump").as_deref(), key(own, "map")), (Some("Z"), Some("Space"), None));
        assert_eq!(put(own, "move_up", "W"), "; mine\n[native]\nSpace = INPUT_JUMP # up\n[foot]\nZ = MOVE_UP_ONLY\nZ = PHONE\nW = MOVE_UP_ONLY\n");
        assert!(put(own, "map", "M").starts_with("; mine\n[native]\nM = MAP\nSpace"));
        // No line end at the end, and no such section.
        assert_eq!(put("[foot]\nX = PHONE", "sights", "V"), "[foot]\nX = PHONE\n[aim]\nV = key:F19");
    }

    #[test]
    fn a_reset_keeps_what_was_said_of_the_mouse() {
        let own = super::super::with(&put(&LF, "jump", "X"), "aim_sensitivity", "0.4");
        let new = usual_with_mouse_of(&own);
        assert_eq!(only(&new, &LF), ["aim_sensitivity = 0.4"]);
        assert_eq!(key(&new, "jump").as_deref(), Some("Space"));
    }
}