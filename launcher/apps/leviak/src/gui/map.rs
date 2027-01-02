//! The Map page: the title's world out of the player's own files, where they are while the title runs, the places and marks on it, the
//! way each session went and where its photos were taken.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use leviak_gui::lang::{tr, tr_fill};
use leviak_gui::slint::{self, Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer};
use leviak_gui::{MapCard, MapKind, MapName, MapPhoto, MapPin, MapRow, Page};

use super::engine_pages::moment;
use super::view::{model, s, strings, t};
use super::{Activity, App, post, spoken};
use crate::engine::map_link::{Answer, Ask, Link, Told};
use crate::map::blocks::Town;
use crate::map::draw::{self, Colours, Dot, Land, Over, Rgb, STREET, View};
use crate::map::files::{self, Road};
use crate::map::marks::{self, Kept, Mark, SIGNS};
use crate::map::places::Atlas;
use crate::map::trail::{self, Trail};

/// How often the page looks where the player is, and after how many looks it does what need not be done each time.
const LOOK: Duration = Duration::from_millis(100);
const SECOND: u32 = 10;
/// How long the engine has to answer.
const PATIENCE: Duration = Duration::from_secs(4);
/// More places than this in view are drawn as dots, without their signs.
const SIGNED: usize = 120;
/// Rows of the panel's list, and how many of them are the nearest places.
const ROWS: usize = 60;
const NEAREST: usize = 12;
/// The picture reaches this much past the frame, so that a small move needs no new one.
const PAST: f64 = 1.3;
/// What the picture of the whole world covers, in metres: its middle, its width and its height. It has this many pixels a metre.
const WORLD: [f64; 4] = [-3_900.0, 1_100.0, 17_000.0, 21_000.0];
const WORLD_SCALE: f64 = 0.07;
/// The window's points a metre takes where the page shows the player, and the least where it shows what was picked.
const AT_PLAYER: f32 = 0.3;
const AT_PICKED: f32 = 0.5;

/// Each group of places, by its name in the data: its sign and its colour.
const GROUPS: [(&str, &str, u32); 10] = [
    ("Clothing and shoe stores", "shirt", 0xf29ac0),
    ("Collectibles", "gem", 0xffc65c),
    ("Collectible cards", "layers", 0xd9a6ff),
    ("Stunts and races", "flag", 0xff9166),
    ("Activities", "star", 0x7fd6a4),
    ("Crime", "lock", 0xff7a7a),
    ("Food and drink", "utensils", 0xf5b27a),
    ("Shops and services", "bag", 0x7cc4ff),
    ("Cars and travel", "car", 0x8fe0e6),
    ("Landmarks", "building", 0xb9c4cf),
];

/// A kind of place that has a sign of its own.
fn sign(category: &str, group: &'static str) -> &'static str {
    match category {
        "safehouses" => "home",
        "mod-shops" | "pay-n-spray" => "wrench",
        name if name.contains("fish") => "fish",
        name if name.contains("gun") || name.contains("weapon") => "shield",
        name if name.contains("marina") || name.contains("boat") => "send",
        _ => group,
    }
}

fn look(atlas: &Atlas, category: usize) -> (&'static str, Color) {
    let category = &atlas.categories[category];
    let (_, icon, colour) = GROUPS.iter().find(|group| group.0 == atlas.groups[category.group]).copied().unwrap_or(("", "pin", 0xb9c4cf));
    (sign(&category.key, icon), Color::from_rgb_u8((colour >> 16) as u8, (colour >> 8) as u8, colour as u8))
}

/// The title's weathers by their numbers, each under what it is: the title keeps the kind of every one beside it.
const WEATHERS: [(&str, &[u32]); 17] = [
    ("Clear", &[
        0xf5a8_7b65, 0x631a_746f, 0x6014_de95, 0xcf3a_0f21, 0x8063_d721, 0x9387_4ce2, 0x2adb_ad80, 0xe739_2360, 0x4965_bb04, 0x4c4e_fb9c,
        0x99b2_c992, 0x03b6_a39b, 0xf144_4588, 0xb6d6_09db, 0x194e_77f6, 0x66a5_c215, 0xa073_0cc0, 0x1fef_95b5, 0xc08a_a363, 0xbde8_630a,
    ]),
    ("Sunny", &[0x614a_1f91, 0x57f5_3c65, 0x065b_91ae, 0x5c46_ef51, 0x939f_de02, 0x73e2_8c8a]),
    ("Some clouds", &[
        0x4c62_4f34, 0xf54c_62ee, 0x84af_b8dc, 0xd8eb_1714, 0xa710_cc6b, 0xc180_6b5a, 0xf0d2_dfee, 0xa169_49be, 0x1cc0_21e0, 0x43f7_d610,
        0x5f20_7315, 0xaaf1_1679, 0x510b_3e60,
    ]),
    ("Partly cloudy", &[0x30fd_af5c, 0x7447_68b7, 0xa12d_089e, 0x8c06_5e51, 0xa981_634b, 0x5fc9_7822]),
    ("Cloudy", &[0xe606_165b, 0xa3b4_9346, 0x6c34_436a, 0xd544_e88c, 0x3a56_b2b2, 0xeb29_ae48, 0x7ca2_3e01, 0x5d57_71eb, 0xb6fb_e7b4]),
    ("Overcast", &[
        0xbb89_8d2d, 0x19d4_f1d9, 0xcd48_9a71, 0xbca2_f75c, 0x5ebc_0df0, 0xffc3_2da9, 0x338d_5a98, 0xcc23_0bc1, 0x1a56_2d08, 0x0f24_5231,
        0xeb89_e1ab, 0x4329_ef95, 0x8f5b_d925, 0xb5de_659a,
    ]),
    ("Misty", &[
        0x5974_e8e5, 0x600e_b461, 0x9b48_e592, 0x839e_f13c, 0x649b_7554, 0xa8ab_a221, 0x5366_16c0, 0x7556_5573, 0x098e_f45b, 0x8ae0_60c5,
        0x7cb2_c46a, 0x3a27_4b89,
    ]),
    ("Fog", &[
        0xd61b_de01, 0x9033_ff87, 0x6563_ba05, 0xaeb5_ce91, 0xc870_2166, 0xe20f_6b29, 0x8b0f_7305, 0x03f7_cf58, 0x6753_55ea, 0x5f2a_5843,
        0xe6bd_6234, 0xb2af_5041, 0x9837_eac2, 0x552c_0d4b,
    ]),
    ("Haze", &[0x1fe6_d881, 0x379a_9462, 0x5299_cda2, 0xf935_5365, 0x825b_b78a, 0xcfc8_c858, 0x39b6_473a, 0x628e_100a, 0x666c_0c6d, 0x8547_d6e5]),
    ("Drizzle", &[0x995c_7f44, 0x1a53_7e25, 0x42e1_b4e4, 0x7fd1_ed76, 0x6752_3c6f, 0x748a_55e2]),
    ("Showers", &[
        0xe726_79d5, 0x45fe_30ac, 0x4c70_f697, 0x5f16_1be1, 0x29fe_df36, 0xfb24_bc2d, 0x8a19_0ddb, 0x36b0_ae4d, 0xffd5_d8b7, 0x15e6_52cd,
        0x3300_1e02, 0x2859_1695, 0x4049_fa3a, 0xabf2_18ce, 0xc804_e97e, 0x414e_a9a1, 0xc9fd_cc1f, 0x6982_6357, 0x638b_5a04, 0x09a1_8f8e,
        0x8a3b_c54c, 0xd724_7f6a, 0x0159_6b6e, 0x4686_f736, 0x92b2_c984, 0x5888_2776, 0x3fd1_fe72,
    ]),
    ("Rain", &[0x54a6_9840, 0x2f55_e2be, 0x53c9_e2f1, 0xb277_204a, 0x2fa2_4e77]),
    ("Heavy rain", &[0xc989_b7ca, 0x2ced_daa8, 0xf5d3_6c70, 0x5048_70d9]),
    ("Thunderstorm", &[
        0xb677_829f, 0x7c1c_4a13, 0x6557_9a43, 0xd321_9601, 0xfa4d_667f, 0xcf40_f840, 0x84fd_42dc, 0x5b0f_c684, 0x770d_508e, 0xce56_f454,
        0x1270_4df4, 0x437d_dd7d, 0xcae7_fd46,
    ]),
    ("Tropical storm", &[0x0669_5aa4, 0x4827_7893, 0x0b40_af36]),
    ("Hurricane", &[0x320d_0951, 0x0365_3f47, 0x2392_c7ac]),
    ("Sandstorm", &[0xb17f_6111]),
];

/// What the weather of that number is called; a sunny one is a clear one once the sun is down.
fn weather(number: u32, clock: Option<u16>) -> Option<&'static str> {
    let (name, _) = WEATHERS.iter().find(|(_, own)| own.contains(&number))?;
    Some(if *name == "Sunny" && clock.is_some_and(|minutes| !(6 * 60..20 * 60).contains(&minutes)) { "Clear" } else { name })
}

struct World {
    land: Option<Land>,
    roads: Vec<Road>,
    atlas: Atlas,
}

/// What the worker that opens the page brings back.
struct Read {
    world: Option<Arc<World>>,
    problem: Option<String>,
    sessions: Vec<Trail>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Picked {
    Place(usize),
    Mark(u32),
    /// A mark in the making.
    New,
}

/// What a row of the list stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Place(usize),
    Mark(u32),
    District(usize),
    Session(usize),
}

#[derive(Default)]
pub(super) struct Desk {
    world: Option<Arc<World>>,
    /// The title's folder the world was read from.
    game: Option<PathBuf>,
    reading: bool,
    /// Everything is done at once, for the pictures of the pages and the tests.
    offscreen: bool,
    kept: Kept,
    file: PathBuf,
    sessions: Vec<Trail>,
    /// Which of them is shown.
    session: usize,
    /// The newest trail's file as it was last read: its length.
    followed: u64,
    link: Option<Link>,
    told: Option<Told>,
    looks: u32,
    asked: Option<(u32, Ask, Instant)>,
    picked: Option<Picked>,
    /// Where the mark being made or changed stands.
    place: [f32; 2],
    rows: Vec<Row>,
    /// Each photo whose place is known: its row among the photos.
    photos: Vec<(usize, [f32; 2])>,
    /// The places in view that are drawn as dots.
    dotted: Vec<usize>,
    drawing: bool,
    /// What is on the map changed since the picture was drawn.
    stale: bool,
    drawn: Option<View>,
    timer: slint::Timer,
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Where to put the player who goes to a place at `at`: the title puts them on the highest thing there, which is the roof of a shop and the
/// canopy of a filling station, so on the nearest way instead, where there is one. A car needs a street and may stand farther off.
fn way_to(roads: &[Road], at: [f32; 2], in_vehicle: bool) -> [f32; 2] {
    let reach = if in_vehicle { 150.0 } else { 60.0 };
    roads.iter().filter(|road| !road.tunnel && (!in_vehicle || road.class <= STREET))
        .map(|road| {
            let (along, off) = ([road.to[0] - road.from[0], road.to[1] - road.from[1]], [at[0] - road.from[0], at[1] - road.from[1]]);
            let part = ((off[0] * along[0] + off[1] * along[1]) / (along[0] * along[0] + along[1] * along[1]).max(1e-6)).clamp(0.0, 1.0);
            [road.from[0] + along[0] * part, road.from[1] + along[1] * part]
        })
        .map(|way| (distance(way, at), way))
        .filter(|(far, _)| *far <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(at, |(_, way)| way)
}

/// `350 m`, `1.6 km`, `12 km`, as it is spoken.
fn metres(length: f64) -> String {
    spoken(&match length {
        m if m < 995.0 => format!("{:.0} m", (m / 10.0).round() * 10.0),
        m if m < 9_950.0 => format!("{:.1} km", m / 1000.0),
        m => format!("{:.0} km", m / 1000.0),
    })
}

/// `text` without capitals and accents, to be searched.
fn plain(text: &str) -> String {
    text.to_lowercase().chars().map(|c| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c => c,
    }).collect()
}

/// The unix time of a photo's `2026-12-12 16:38:11`, which is this PC's own time.
fn photo_time(when: &str) -> Option<i64> {
    let mut parts = when.split(['-', ' ', ':']).map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day, hour, minute, second) = (next()?, next()?, next()?, next()?, next()?, next()?);
    // Days since 1970, with the year begun in March so that a leap day ends it.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 719_469;
    let local = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(local - crate::host::local(local).ahead)
}

fn rgb(colour: Color) -> Rgb {
    [colour.red(), colour.green(), colour.blue()].map(f32::from)
}

/// Reads what the page shows. `known` is the world where it was read already.
fn read(game: Option<PathBuf>, known: Option<Arc<World>>) -> Read {
    let sessions = trail::history(&trail::folder());
    if known.is_some() {
        return Read { world: known, problem: None, sessions };
    }
    let (mut land, mut roads, mut problem) = (None, Vec::new(), None);
    match &game {
        None => problem = Some(tr("Choose your game folder in Requirements to see its map.")),
        Some(game) => {
            let net = files::net(game).unwrap_or_else(|why| { tracing::warn!("the roads of the map: {why}"); None }).unwrap_or_default();
            roads = crate::map::bends::bend(&net.roads);
            match files::heights(game) {
                Ok(Some(maps)) => {
                    draw::lift(&mut roads, &maps.ground);
                    land = Some(Land::new(&maps.ground, Town::new(&maps.ground, &maps.top, &net), &net.roads, &net.waters));
                }
                Ok(None) => problem = Some(tr("This version of the game keeps its map elsewhere, so only the roads and places are shown.")),
                Err(why) => problem = Some(tr_fill("The game’s map can’t be read: {0}", &[&why.to_string()])),
            }
        }
    }
    Read { world: Some(Arc::new(World { land, roads, atlas: Atlas::load() })), problem, sessions }
}

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// One picture to draw, with all it needs.
struct Work {
    world: Arc<World>,
    view: View,
    trails: Vec<Vec<[f32; 2]>>,
    dots: Vec<Dot>,
    density: f32,
    threads: usize,
}

impl Work {
    fn draw(&self) -> Pixels {
        let mut picture = Pixels::new(self.view.width, self.view.height);
        let over = Over { trails: self.trails.iter().map(Vec::as_slice).collect(), dots: self.dots.clone(), density: self.density };
        draw::picture(self.world.land.as_ref(), &self.world.roads, &self.view, &Colours::TITLE, &over, self.threads, picture.make_mut_bytes().as_chunks_mut().0);
        picture
    }
}

impl App {
    fn map(&self) -> leviak_gui::Map<'_> {
        self.ui.global::<leviak_gui::Map>()
    }

    /// Opens the page: what it shows is read beside the window, and the page then follows the player.
    pub(super) fn fill_map(&self, offscreen: bool) {
        let game = self.state.borrow().snapshot.as_ref().and_then(|snapshot| snapshot.loaded.as_ref().ok())
            .and_then(|loaded| loaded.resolved.settings.game.as_ref().map(|game| game.to_path_buf()));
        self.open_map(game, marks::file(), offscreen);
    }

    fn open_map(&self, game: Option<PathBuf>, file: PathBuf, offscreen: bool) {
        let mut desk = self.map.borrow_mut();
        desk.offscreen = offscreen;
        desk.kept = Kept::load(&file);
        desk.file = file;
        (desk.followed, desk.told, desk.looks) = (0, None, 0);
        if desk.link.is_none() && !offscreen {
            desk.link = Link::open().map_err(|why| tracing::warn!("the map hears nothing of the engine: {why}")).ok();
        }
        if desk.game != game {
            desk.world = None;
        }
        desk.game.clone_from(&game);
        desk.reading = desk.world.is_none();
        let known = desk.world.clone();
        let (reading, kept) = (desk.reading, desk.kept.clone());
        drop(desk);
        let map = self.map();
        map.set_reading(reading && !offscreen);
        map.set_signs(strings(SIGNS));
        map.set_sea(Color::from_rgb_u8(Colours::TITLE.sea[0] as u8, Colours::TITLE.sea[1] as u8, Colours::TITLE.sea[2] as u8));
        map.set_solid(!kept.flat);
        map.set_show_marks(kept.show_marks);
        map.set_show_photos(kept.show_photos);
        map.set_show_trail(kept.show_trail);
        map.set_show_places(kept.show_places);
        if offscreen {
            return self.show_map(read(game, known));
        }
        self.look_after_map();
        std::thread::spawn(move || {
            let read = read(game, known);
            post(move |app| app.show_map(read));
        });
    }

    fn show_map(&self, read: Read) {
        let first = {
            let mut desk = self.map.borrow_mut();
            let first = desk.reading;
            desk.world = read.world;
            desk.sessions = read.sessions;
            (desk.session, desk.reading, desk.stale) = (0, false, true);
            first
        };
        let map = self.map();
        map.set_reading(false);
        if first {
            map.set_problem(s(read.problem.unwrap_or_default()));
        }
        self.look_at_player();
        if first {
            // Where the player is, or stopped; or the whole world.
            if let Some(at) = self.player() {
                map.set_scale(AT_PLAYER);
                map.set_follows(self.map.borrow().told.is_some());
                self.centre_map(at, false);
            } else {
                let [x, y, _, height] = WORLD;
                map.set_scale((f64::from(map.get_height()).max(600.0) / height) as f32);
                self.centre_map([x as f32, y as f32], false);
            }
        }
        self.fill_kinds();
        self.fill_map_photos();
        self.fill_map_rows();
        self.show_card();
        self.draw_map();
    }

    /// Looks where the player is for as long as the page is open.
    fn look_after_map(&self) {
        let Some(weak) = super::APP.with(|app| app.borrow().as_ref().map(Rc::downgrade)) else { return };
        self.map.borrow().timer.start(slint::TimerMode::Repeated, LOOK, move || {
            let Some(app) = weak.upgrade() else { return };
            if app.app().get_page() == Page::Map {
                app.look_at_player();
            } else {
                app.leave_map();
            }
        });
    }

    fn leave_map(&self) {
        let playing = self.state.borrow().activity == Activity::Playing;
        let mut desk = self.map.borrow_mut();
        desk.timer.stop();
        desk.link = None;
        (desk.picked, desk.asked) = (None, None);
        if playing {
            // The title can use the memory.
            (desk.world, desk.drawn) = (None, None);
        }
        drop(desk);
        let map = self.map();
        map.set_editing(false);
        map.set_query(s(""));
        map.set_kinds_open(false);
        map.set_card(MapCard::default());
        if playing {
            map.set_picture(Image::default());
            map.set_world(Image::default());
        }
    }

    /// Where the player is, or where the last session ended.
    fn player(&self) -> Option<[f32; 2]> {
        let desk = self.map.borrow();
        desk.told.map(|told| told.at).or_else(|| desk.sessions.first()?.points.last().map(|last| last.place))
    }

    fn look_at_player(&self) {
        let (told, before, looks) = {
            let mut desk = self.map.borrow_mut();
            let told = desk.link.as_ref().and_then(Link::told);
            desk.looks = desk.looks.wrapping_add(1);
            (told, std::mem::replace(&mut desk.told, told), desk.looks)
        };
        self.hear_answer();
        let map = self.map();
        map.set_live(told.is_some());
        let Some(now) = told else {
            if before.is_some() {
                map.set_follows(false);
                self.fill_map_rows();
            }
            let end = self.map.borrow().sessions.first().and_then(|last| Some((last.points.last()?.place, last.started + i64::from(last.seconds()))));
            map.set_has_player(end.is_some());
            map.set_has_waypoint(false);
            if let Some((at, when)) = end {
                map.set_player_x(at[0]);
                map.set_player_y(at[1]);
                map.set_heading(0.0);
                map.set_stopped(s(moment(when)));
            }
            return;
        };
        map.set_has_player(true);
        map.set_player_x(now.at[0]);
        map.set_player_y(now.at[1]);
        map.set_heading(now.heading);
        // The title's mark on one of the player's own that shows says nothing new.
        let covered = |at: [f32; 2]| self.map.borrow().kept.marks.iter().any(|mark| distance(mark.at, at) < 5.0) && map.get_show_marks();
        map.set_has_waypoint(now.mark.is_some_and(|mark| !covered(mark)));
        if let Some(mark) = now.mark {
            map.set_waypoint_x(mark[0]);
            map.set_waypoint_y(mark[1]);
        }
        if map.get_follows() && before.is_none_or(|before| distance(before.at, now.at) > 0.05) {
            self.centre_map(now.at, true);
        }
        let known = |told: &Told| (told.clock, told.weather, told.in_vehicle, told.paused);
        if before.as_ref().map(known) != Some(known(&now)) {
            let clock = now.clock.map(|minutes| tr_fill("{0} in the game", &[&format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)]));
            let does = now.paused.then_some("Paused").or(now.in_vehicle.then_some("Driving"));
            map.set_told(strings(clock.into_iter().chain(weather(now.weather, now.clock).map(tr)).chain(does.map(tr))));
        }
        if before.is_none() || looks.is_multiple_of(SECOND) {
            let district = self.map.borrow().world.as_ref().and_then(|world| world.atlas.district(now.at).map(str::to_owned));
            map.set_district(s(district.unwrap_or_default()));
            self.fill_map_rows();
            self.show_card();
        }
        if before.is_none() || looks.is_multiple_of(2 * SECOND) {
            self.follow_trail();
        }
    }

    /// Reads on in the trail of the session that runs.
    fn follow_trail(&self) {
        let mut desk = self.map.borrow_mut();
        let Some((path, length)) = trail::newest(&trail::folder()).filter(|(_, length)| *length != desk.followed) else { return };
        let Ok(new) = Trail::read(&path) else { return };
        desk.followed = length;
        match desk.sessions.first_mut().filter(|first| first.started == new.started) {
            Some(first) => *first = new,
            None => desk.sessions.insert(0, new),
        }
        desk.session = 0;
        desk.stale |= desk.kept.show_trail;
        drop(desk);
        self.draw_map();
    }

    fn hear_answer(&self) {
        let mut desk = self.map.borrow_mut();
        let Some((number, what, since)) = desk.asked else { return };
        let answer = desk.link.as_ref().and_then(|link| link.answer(number));
        if answer.is_none() && since.elapsed() < PATIENCE {
            return;
        }
        desk.asked = None;
        drop(desk);
        match answer {
            Some(Answer::Done) if what == Ask::Mark => self.success("Marked on the game’s map.".to_owned()),
            // A paused game hears, and goes once it runs on.
            Some(Answer::Done) if self.map().get_live() && self.map.borrow().told.is_some_and(|told| told.paused) => {
                self.app().set_message(t("The game is paused: you go there as soon as you play on."));
            }
            Some(Answer::Done) => self.app().set_message(s("")),
            Some(Answer::Refused) => self.app().set_message(t("The trainer is locked. Unlock it in the game’s F10 menu to go there.")),
            Some(Answer::Cannot) => self.app().set_message(t("The game can’t do that right now. Try again while you are free to move.")),
            None => self.app().set_message(t("The game didn’t answer. Is it paused?")),
        }
    }

    fn ask_the_title(&self, what: Ask) {
        let Some(mut at) = self.picked_at() else { return };
        let mut desk = self.map.borrow_mut();
        if what == Ask::Go && let (Some(Picked::Place(_)), Some(world)) = (desk.picked, desk.world.as_ref()) {
            at = way_to(&world.roads, at, desk.told.is_some_and(|told| told.in_vehicle));
        }
        let number = desk.link.as_ref().map(|link| link.ask(what, at));
        desk.asked = number.map(|number| (number, what, Instant::now()));
        drop(desk);
        if what == Ask::Go {
            self.map().set_follows(true);
        }
    }

    fn centre_map(&self, at: [f32; 2], glides: bool) {
        let map = self.map();
        map.set_glides(glides);
        map.set_x(at[0]);
        map.set_y(at[1]);
    }

    /// Shows `at` in the middle of what the panel leaves free.
    fn show_on_map(&self, at: [f32; 2]) {
        let map = self.map();
        map.set_follows(false);
        map.set_scale(map.get_scale().max(AT_PICKED));
        self.centre_map([at[0] - 158.0 / map.get_scale(), at[1]], true);
    }

    /// The page's other states, for their pictures: a session's whole way, a mark that is picked, and one being changed.
    pub(super) fn map_pictures(&self, surface: &leviak_gui::Offscreen, folder: &std::path::Path) -> std::io::Result<()> {
        self.app().set_page(Page::Map);
        self.fill_map(true);
        let map = self.map();
        let save = |name: &str| {
            surface.frame();
            self.draw_map_now();
            surface.save(&folder.join(name))
        };
        surface.frame();
        map.invoke_pick_row(1);
        save("map-session.png")?;
        let mark = self.map.borrow().kept.marks.first().map(|mark| mark.id);
        if let Some(mark) = mark {
            self.map.borrow_mut().rows = vec![Row::Mark(mark)];
            map.invoke_pick_row(0);
            save("map-mark.png")?;
            map.invoke_edit();
            save("map-edit.png")?;
        }
        map.invoke_close_card();
        map.set_scale(0.045);
        self.centre_map([-3_900.0 - 158.0 / 0.045, 1_100.0], false);
        save("map-world.png")?;
        if map.get_has_places() {
            map.set_kinds_open(true);
            save("map-places.png")?;
            map.set_kinds_open(false);
        }
        Ok(())
    }

    /// For a picture of the page.
    pub(super) fn draw_map_now(&self) {
        self.map.borrow_mut().stale = true;
        self.draw_map();
    }

    /// Draws the map anew where the last picture of it does not do: one at a time, and the newest wish counts.
    fn draw_map(&self) {
        let map = self.map();
        let density = self.ui.window().scale_factor();
        let (width, height) = (f64::from(map.get_width()), f64::from(map.get_height()));
        let flat = !map.get_solid();
        let depth = draw::depth(flat);
        let mut desk = self.map.borrow_mut();
        if desk.drawing || width < 1.0 || height < 1.0 {
            return;
        }
        let Some(world) = desk.world.clone() else { return };
        let side = |length: f64| (length * PAST * f64::from(density)).round() as u32;
        let scale = f64::from(map.get_scale());
        let view = View { x: f64::from(map.get_x()), y: f64::from(map.get_y()), scale: scale * f64::from(density), width: side(width), height: side(height), flat };
        let fresh = desk.drawn.is_none_or(|drawn| drawn.flat != flat);
        let near = |drawn: View| {
            let most = (PAST - 1.0) / 2.0 * 0.6 / scale;
            (drawn.scale, drawn.width, drawn.height) == (view.scale, view.width, view.height)
                && (drawn.x - view.x).abs() < width * most && (drawn.y - view.y).abs() < height * most / depth
        };
        if !desk.stale && !fresh && desk.drawn.is_some_and(near) {
            return;
        }
        (desk.drawing, desk.stale, desk.drawn) = (true, false, Some(view));
        let offscreen = desk.offscreen;
        let trails = desk.sessions.get(desk.session).filter(|_| desk.kept.show_trail).map(Trail::stretches).unwrap_or_default();
        let threads = std::thread::available_parallelism().map_or(2, usize::from);
        // While the title runs the processor is its own.
        let threads = if desk.told.is_some() { 2 } else { (threads / 2).clamp(2, 6) };
        drop(desk);
        let dots = self.fill_pins(&world.atlas, [view.x, view.y], [width * PAST / 2.0 / scale, height * PAST / 2.0 / scale / depth]);
        let near = Work { world: world.clone(), view, trails, dots, density, threads };
        let whole = fresh.then(|| {
            let [x, y, width, height] = WORLD;
            let view = View { x, y, scale: WORLD_SCALE, width: (width * WORLD_SCALE) as u32, height: (height * WORLD_SCALE * depth) as u32, flat };
            Work { world, view, trails: Vec::new(), dots: Vec::new(), density: 1.0, threads }
        });
        if offscreen {
            let (whole, near) = (whole.map(|whole| whole.draw()), (near.view, near.draw()));
            return self.show_drawn(whole, near);
        }
        std::thread::spawn(move || {
            let (whole, near) = (whole.map(|whole| whole.draw()), (near.view, near.draw()));
            post(move |app| {
                app.show_drawn(whole, near);
                app.draw_map();
            });
        });
    }

    fn show_drawn(&self, whole: Option<Pixels>, (view, near): (View, Pixels)) {
        let map = self.map();
        let density = f64::from(self.ui.window().scale_factor());
        if let Some(whole) = whole {
            let [x, y, width, height] = WORLD;
            map.set_world(Image::from_rgba8(whole));
            (map.set_world_x(x as f32), map.set_world_y(y as f32));
            (map.set_world_width(width as f32), map.set_world_height(height as f32));
        }
        map.set_picture(Image::from_rgba8(near));
        (map.set_picture_x(view.x as f32), map.set_picture_y(view.y as f32));
        map.set_picture_scale((view.scale / density) as f32);
        map.set_picture_width((f64::from(view.width) / density) as f32);
        map.set_picture_height((f64::from(view.height) / density) as f32);
        self.map.borrow_mut().drawing = false;
    }

    /// Puts the signs on the map that lie within `reach` of `middle`, and gives what is to be drawn as dots.
    fn fill_pins(&self, atlas: &Atlas, middle: [f64; 2], reach: [f64; 2]) -> Vec<Dot> {
        let map = self.map();
        let mut desk = self.map.borrow_mut();
        let inside = |at: [f32; 2]| (0..2).all(|i| (f64::from(at[i]) - middle[i]).abs() <= reach[i]);
        let on: Vec<bool> = atlas.categories.iter().map(|category| desk.kept.show_places && desk.kept.categories.contains(&category.key)).collect();
        let places: Vec<usize> = (0..atlas.places.len()).filter(|&i| on[atlas.places[i].category] && inside(atlas.places[i].at)).collect();
        let found = |i: usize| atlas.key(i).is_some_and(|key| desk.kept.found.contains(&key));
        let mut pins = Vec::new();
        let mut dots = Vec::new();
        if places.len() <= SIGNED {
            pins.extend(places.iter().map(|&i| {
                let (place, (icon, colour)) = (&atlas.places[i], look(atlas, atlas.places[i].category));
                let [r, g, b] = draw::on_land(rgb(colour)).map(|part| part as u8);
                MapPin { id: i as i32, own: false, x: place.at[0], y: place.at[1], icon: s(icon), colour: Color::from_rgb_u8(r, g, b), name: s(named(&place.name)), found: found(i) }
            }));
        } else {
            dots.extend(places.iter().map(|&i| Dot { at: atlas.places[i].at, colour: draw::on_land(rgb(look(atlas, atlas.places[i].category).1)) }));
        }
        if desk.kept.show_marks {
            pins.extend(desk.kept.marks.iter().filter(|mark| inside(mark.at)).map(|mark| MapPin {
                id: mark.id as i32, own: true, x: mark.at[0], y: mark.at[1], icon: s(&mark.sign), colour: Color::default(), name: s(&mark.name), found: false,
            }));
        }
        let (scale, depth) = (map.get_scale(), map.get_depth());
        let names = names(atlas, [f64::from(scale), f64::from(scale * depth)], inside);
        desk.dotted = if dots.is_empty() { Vec::new() } else { places };
        let photos = if desk.kept.show_photos { clusters(&desk.photos, [scale, scale * depth]) } else { Vec::new() };
        drop(desk);
        set(map.get_pins(), pins, |pins| map.set_pins(pins));
        set(map.get_names(), names, |names| map.set_names(names));
        let thumbs = self.app().get_photos();
        let photos = photos.into_iter().filter(|(_, _, at)| inside(*at)).filter_map(|(first, count, at)| {
            Some(MapPhoto { first: first as i32, count: count as i32, x: at[0], y: at[1], thumb: thumbs.row_data(first)?.thumb })
        }).collect();
        set(map.get_photos(), photos, |photos| map.set_photos(photos));
        dots
    }

    /// Finds again where each photo was taken: the photos or the sessions changed.
    pub(super) fn fill_map_photos(&self) {
        if self.app().get_page() != Page::Map {
            return;
        }
        let mut desk = self.map.borrow_mut();
        desk.photos = self.app().get_photos().iter().enumerate()
            .filter_map(|(row, photo)| {
                let when = photo_time(&photo.when)?;
                Some((row, desk.sessions.iter().find_map(|session| session.place_at(when))?))
            })
            .collect();
        desk.stale = true;
        let count = desk.photos.len();
        drop(desk);
        self.map().set_photos_count(s(count.to_string()));
        self.draw_map();
    }

    /// The kinds of places, each group under its heading.
    fn fill_kinds(&self) {
        let desk = self.map.borrow();
        let Some(world) = desk.world.clone() else { return };
        let atlas = &world.atlas;
        let mut counts = vec![0; atlas.categories.len()];
        for place in &atlas.places {
            counts[place.category] += 1;
        }
        let on = |i: usize| desk.kept.categories.contains(&atlas.categories[i].key);
        let mut kinds = Vec::new();
        for (at, group) in atlas.groups.iter().enumerate() {
            let own: Vec<usize> = (0..atlas.categories.len()).filter(|&i| atlas.categories[i].group == at && counts[i] > 0).collect();
            if own.is_empty() {
                continue;
            }
            let total: usize = own.iter().map(|&i| counts[i]).sum();
            kinds.push(MapKind { id: -1 - at as i32, heading: true, name: t(group), count: s(total.to_string()), on: own.iter().all(|&i| on(i)), ..Default::default() });
            kinds.extend(own.iter().map(|&i| {
                let (icon, colour) = look(atlas, i);
                MapKind { id: i as i32, heading: false, icon: s(icon), colour, name: t(&atlas.categories[i].name), count: s(counts[i].to_string()), on: on(i) }
            }));
        }
        let shown: usize = (0..counts.len()).filter(|&i| on(i)).map(|i| counts[i]).sum();
        let marks = desk.kept.marks.len();
        drop(desk);
        let map = self.map();
        map.set_has_places(!atlas.places.is_empty());
        map.set_places_count(s(shown.to_string()));
        map.set_marks_count(s(marks.to_string()));
        let credit = atlas.sources.iter().map(|source| format!("{} ({})", source.name, tr(&source.licence))).collect::<Vec<_>>().join(", ");
        map.set_credit(s(if credit.is_empty() { credit } else { tr_fill("Places by {0}.", &[&credit]) }));
        set(map.get_kinds(), kinds, |kinds| map.set_kinds(kinds));
    }

    /// The panel's list: what was searched for, else what is near the player, else the sessions.
    fn fill_map_rows(&self) {
        let map = self.map();
        let query = plain(map.get_query().trim());
        let desk = self.map.borrow();
        let Some(world) = desk.world.clone() else { return };
        let atlas = &world.atlas;
        let from = desk.told.map_or([map.get_x(), map.get_y()], |told| told.at);
        let chosen = |row: Row| matches!((row, desk.picked), (Row::Place(a), Some(Picked::Place(b))) if a == b)
            || matches!((row, desk.picked), (Row::Mark(a), Some(Picked::Mark(b))) if a == b);
        let show = |id: usize, row: Row| match row {
            Row::Place(i) => {
                let (place, (icon, colour)) = (&atlas.places[i], look(atlas, atlas.places[i].category));
                let kind = tr(&atlas.categories[place.category].name);
                let name = named(&place.name);
                let detail = if kind == name { place.district.clone() } else { joined([&kind, &place.district]) };
                MapRow { id: id as i32, icon: s(icon), colour, title: s(name), detail: s(detail), value: s(metres(distance(from, place.at).into())), chosen: chosen(row) }
            }
            Row::Mark(number) => desk.kept.mark(number).map(|mark| {
                let kind = tr("My mark");
                let kind = if kind == mark.name { "" } else { &kind };
                MapRow {
                    id: id as i32, icon: s(&mark.sign), colour: Color::from_rgb_u8(0xd5, 0xdb, 0xe1), title: s(&mark.name),
                    detail: s(joined([kind, atlas.district(mark.at).unwrap_or_default()])), value: s(metres(distance(from, mark.at).into())), chosen: chosen(row),
                }
            }).unwrap_or_default(),
            Row::District(i) => MapRow {
                id: id as i32, icon: s("map"), colour: Color::from_rgb_u8(0xb9, 0xc4, 0xcf), title: s(&atlas.districts[i].name),
                detail: t("District"), value: s(metres(distance(from, atlas.districts[i].at).into())), chosen: false,
            },
            Row::Session(i) => {
                let session = &desk.sessions[i];
                let minutes = session.seconds().div_ceil(60);
                let long = if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02} min", minutes / 60, minutes % 60) };
                let wher = session.points.last().and_then(|last| atlas.district(last.place)).unwrap_or_default();
                MapRow {
                    id: id as i32, icon: s("route"), colour: Color::from_rgb_u8(0xb9, 0xc4, 0xcf), title: s(moment(session.started)),
                    detail: s(joined([&long, wher])), value: s(metres(session.metres())), chosen: i == desk.session && desk.kept.show_trail,
                }
            }
        };
        let near = |rows: Vec<Row>, most: usize| {
            let mut rows: Vec<(f32, Row)> = rows.into_iter().map(|row| (match row {
                Row::Place(i) => distance(from, atlas.places[i].at),
                Row::District(_) => 0.0,
                Row::Mark(id) => desk.kept.mark(id).map_or(f32::MAX, |mark| distance(from, mark.at)),
                Row::Session(_) => 0.0,
            }, row)).collect();
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            rows.into_iter().take(most).map(|(_, row)| row).collect::<Vec<_>>()
        };
        let marks = |has: &dyn Fn(&Mark) -> bool| desk.kept.marks.iter().filter(|mark| has(mark)).map(|mark| Row::Mark(mark.id)).collect::<Vec<_>>();
        let (title, empty, rows) = if !query.is_empty() {
            let has = |texts: &[&str]| query.split_whitespace().all(|word| texts.iter().any(|text| plain(text).contains(word)));
            let kinds: Vec<String> = atlas.categories.iter().map(|category| tr(&category.name)).collect();
            let mut rows: Vec<Row> = (0..atlas.districts.len()).filter(|&i| has(&[&atlas.districts[i].name])).map(Row::District).collect();
            rows.extend(marks(&|mark| has(&[&mark.name, &mark.note])));
            rows.extend((0..atlas.places.len()).filter(|&i| {
                let place = &atlas.places[i];
                has(&[&place.name, &named(&place.name), &place.district, &kinds[place.category], &atlas.categories[place.category].name])
            }).map(Row::Place));
            (tr("Found"), tr("Nothing on the map has that name."), near(rows, ROWS))
        } else if desk.told.is_some() {
            let mut rows = if desk.kept.show_marks { marks(&|_| true) } else { Vec::new() };
            if desk.kept.show_places {
                rows.extend((0..atlas.places.len()).filter(|&i| {
                    desk.kept.categories.contains(&atlas.categories[atlas.places[i].category].key) && !atlas.key(i).is_some_and(|key| desk.kept.found.contains(&key))
                }).map(Row::Place));
            }
            (tr("Nearest to you"), tr("Mark places on the map to see here how far they are."), near(rows, NEAREST))
        } else {
            (tr("Sessions"), tr("Your next sessions appear here, each with the way you went."), (0..desk.sessions.len()).map(Row::Session).collect())
        };
        let items = rows.iter().enumerate().map(|(id, &row)| show(id, row)).collect();
        let length = desk.sessions.get(desk.session).map(|session| metres(session.metres())).unwrap_or_default();
        drop(desk);
        self.map.borrow_mut().rows = rows;
        map.set_rows_title(s(title));
        map.set_rows_empty(s(empty));
        map.set_trail_length(s(length));
        set(map.get_rows(), items, |rows| map.set_rows(rows));
    }

    fn picked_at(&self) -> Option<[f32; 2]> {
        let desk = self.map.borrow();
        if self.map().get_editing() {
            return Some(desk.place);
        }
        match desk.picked? {
            Picked::Place(i) => desk.world.as_ref()?.atlas.places.get(i).map(|place| place.at),
            Picked::Mark(id) => desk.kept.mark(id).map(|mark| mark.at),
            Picked::New => Some(desk.place),
        }
    }

    fn show_card(&self) {
        let map = self.map();
        let Some(at) = self.picked_at() else { return map.set_card(MapCard::default()) };
        let desk = self.map.borrow();
        let Some(world) = desk.world.as_ref() else { return };
        let atlas = &world.atlas;
        let away = desk.told.map(|told| tr_fill("{0} from you", &[&metres(distance(told.at, at).into())])).unwrap_or_default();
        let sign = |sign: &str| SIGNS.iter().position(|own| *own == sign).unwrap_or(0) as i32;
        let district = atlas.district(at).unwrap_or_default();
        let card = MapCard { shown: true, x: at[0], y: at[1], ..Default::default() };
        let card = match desk.picked {
            Some(Picked::Place(i)) => {
                let place = &atlas.places[i];
                let kind = tr(&atlas.categories[place.category].name);
                let found = atlas.key(i).is_some_and(|key| desk.kept.found.contains(&key));
                let name = named(&place.name);
                let kind = if kind == name { "" } else { &kind };
                let rough = if place.rough { tr("Roughly here: it may be up to a block away.") } else { String::new() };
                let note = [named(&place.note).as_str(), &rough].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
                MapCard { title: s(name), detail: s(joined([kind, &place.district, &away])), note: s(note), found, sign: -1, icon: s(look(atlas, place.category).0), ..card }
            }
            Some(Picked::Mark(id)) => {
                let Some(mark) = desk.kept.mark(id) else { return };
                MapCard { own: true, title: s(&mark.name), detail: s(joined([district, &away])), note: s(&mark.note), sign: sign(&mark.sign), ..card }
            }
            _ => MapCard { own: true, title: t("New mark"), detail: s(joined([district, &away])), ..card },
        };
        drop(desk);
        map.set_card(card);
    }

    fn pick_on_map(&self, picked: Option<Picked>) {
        self.map.borrow_mut().picked = picked;
        self.map().set_editing(false);
        self.show_card();
        self.fill_map_rows();
    }

    /// Begins a mark at `at`.
    fn begin_mark(&self, at: [f32; 2]) {
        let mut desk = self.map.borrow_mut();
        (desk.picked, desk.place) = (Some(Picked::New), at);
        drop(desk);
        let map = self.map();
        map.set_edit_name(s(""));
        map.set_edit_note(s(""));
        map.set_edit_sign(0);
        map.set_editing(true);
        self.show_card();
    }

    fn save_mark(&self) {
        let map = self.map();
        if !map.get_editing() {
            return;
        }
        let (name, note) = (map.get_edit_name().trim().to_owned(), map.get_edit_note().trim().to_owned());
        let sign = usize::try_from(map.get_edit_sign()).ok().and_then(|sign| SIGNS.get(sign)).unwrap_or(&SIGNS[0]);
        let mut desk = self.map.borrow_mut();
        let id = if let Some(Picked::Mark(id)) = desk.picked { id } else { 0 };
        let name = if name.is_empty() { tr("My mark") } else { name };
        let at = desk.place;
        let id = desk.kept.put(Mark { id, name, note, sign: (*sign).to_owned(), at });
        desk.kept.show_marks = true;
        drop(desk);
        map.set_show_marks(true);
        self.keep_map();
        self.pick_on_map(Some(Picked::Mark(id)));
    }

    /// Writes down what the player changed, and shows it.
    fn keep_map(&self) {
        let mut desk = self.map.borrow_mut();
        let saved = desk.kept.save(&desk.file);
        desk.stale = true;
        drop(desk);
        if let Err(why) = saved {
            self.app().set_message(s(tr_fill("The map’s marks can’t be saved: {0}", &[&why.to_string()])));
        }
        self.fill_kinds();
        self.fill_map_rows();
        self.draw_map();
    }

    fn pick_map_row(&self, id: i32) {
        let Some(row) = usize::try_from(id).ok().and_then(|id| self.map.borrow().rows.get(id).copied()) else { return };
        match row {
            Row::Place(i) => self.pick_on_map(Some(Picked::Place(i))),
            Row::Mark(id) => self.pick_on_map(Some(Picked::Mark(id))),
            Row::District(i) => {
                let at = self.map.borrow().world.as_ref().map(|world| world.atlas.districts[i].at);
                return at.into_iter().for_each(|at| self.show_on_map(at));
            }
            Row::Session(i) => return self.show_session(i),
        }
        if let Some(at) = self.picked_at() {
            self.show_on_map(at);
        }
    }

    /// Shows the way of a session, all of it in view.
    fn show_session(&self, index: usize) {
        let mut desk = self.map.borrow_mut();
        let Some(session) = desk.sessions.get(index) else { return };
        let side = |i: usize| session.points.iter().map(|point| point.place[i]).fold([f32::MAX, f32::MIN], |[low, high], v| [low.min(v), high.max(v)]);
        let ([west, east], [south, north]) = (side(0), side(1));
        desk.session = index;
        desk.stale = true;
        desk.kept.show_trail = true;
        drop(desk);
        let map = self.map();
        map.set_show_trail(true);
        map.set_follows(false);
        let fits = |room: f32, length: f32| (room - 120.0).max(100.0) / length.max(200.0);
        let scale = fits(map.get_width() - 316.0, east - west).min(fits(map.get_height(), (north - south) * map.get_depth()));
        map.set_scale(scale.clamp(map.get_least(), 1.0));
        self.centre_map([(west + east) / 2.0 - 158.0 / map.get_scale(), (south + north) / 2.0], true);
        self.fill_map_rows();
        self.draw_map();
    }

    pub(super) fn wire_map(self: &Rc<Self>) {
        /// Each of them does something with the window's app and gives nothing back.
        macro_rules! on {
            ($callback:ident, |$me:ident $(, $argument:ident)*| $does:expr) => {{
                let $me = self.clone();
                self.map().$callback(move |$($argument),*| { $does; });
            }};
        }
        on!(on_moved, |me| me.draw_map());
        on!(on_shown, |me| {
            let map = me.map();
            let mut desk = me.map.borrow_mut();
            desk.kept.flat = !map.get_solid();
            desk.kept.show_marks = map.get_show_marks();
            desk.kept.show_photos = map.get_show_photos();
            desk.kept.show_trail = map.get_show_trail();
            desk.kept.show_places = map.get_show_places();
            drop(desk);
            me.keep_map();
        });
        on!(on_searched, |me| me.fill_map_rows());
        on!(on_kind_set, |me, id, on| {
            let mut desk = me.map.borrow_mut();
            let Some(world) = desk.world.clone() else { return };
            let chosen = world.atlas.categories.iter().enumerate().filter(|(i, category)| *i as i32 == id || -1 - category.group as i32 == id);
            for (_, category) in chosen {
                if on { desk.kept.categories.insert(category.key.clone()); } else { desk.kept.categories.remove(&category.key); }
            }
            drop(desk);
            me.keep_map();
        });
        on!(on_picked, |me, x, y| {
            if me.map().get_editing() {
                me.map.borrow_mut().place = [x, y];
                return me.show_card();
            }
            let (scale, depth) = (me.map().get_scale(), me.map().get_depth());
            let near = {
                let desk = me.map.borrow();
                let places = desk.world.as_ref().map(|world| &world.atlas.places);
                desk.dotted.iter().filter_map(|&i| Some((apart(places?[i].at, [x, y], [scale, scale * depth]), i))).filter(|(away, _)| *away < 10.0).min_by(|a, b| a.0.total_cmp(&b.0))
            };
            me.pick_on_map(near.map(|(_, i)| Picked::Place(i)))
        });
        on!(on_begin, |me, x, y| me.begin_mark([x, y]));
        on!(on_new_mark, |me| {
            let map = me.map();
            let at = me.map.borrow().told.map_or([map.get_x() + 158.0 / map.get_scale(), map.get_y()], |told| told.at);
            me.begin_mark(at);
            me.show_on_map(at);
        });
        on!(on_pick_pin, |me, id, own| if let Ok(id) = usize::try_from(id) {
            me.pick_on_map(Some(if own { Picked::Mark(id as u32) } else { Picked::Place(id) }));
        });
        on!(on_pick_row, |me, id| me.pick_map_row(id));
        on!(on_pick_photo, |me, row| {
            me.app().invoke_navigate(Page::Photos);
            me.show_photo(row, false);
        });
        on!(on_close_card, |me| me.pick_on_map(None));
        on!(on_edit, |me| {
            let Some(Picked::Mark(id)) = me.map.borrow().picked else { return };
            let Some(mark) = me.map.borrow().kept.mark(id).cloned() else { return };
            me.map.borrow_mut().place = mark.at;
            let map = me.map();
            map.set_edit_name(s(&mark.name));
            map.set_edit_note(s(&mark.note));
            map.set_edit_sign(map.get_card().sign);
            map.set_editing(true);
            me.show_card();
        });
        on!(on_save_mark, |me| me.save_mark());
        on!(on_delete_mark, |me| {
            let mut desk = me.map.borrow_mut();
            if let Some(Picked::Mark(id)) = desk.picked { desk.kept.remove(id); }
            drop(desk);
            me.pick_on_map(None);
            me.keep_map();
        });
        on!(on_go_there, |me| me.ask_the_title(Ask::Go));
        on!(on_mark_there, |me| me.ask_the_title(Ask::Mark));
        on!(on_set_found, |me, found| {
            let mut desk = me.map.borrow_mut();
            let Some(Picked::Place(i)) = desk.picked else { return };
            let Some(key) = desk.world.as_ref().and_then(|world| world.atlas.key(i)) else { return };
            if found { desk.kept.found.insert(key); } else { desk.kept.found.remove(&key); }
            drop(desk);
            me.show_card();
            me.keep_map();
        });
        on!(on_follow, |me| {
            let map = me.map();
            let Some(at) = me.player() else { return };
            let follow = !map.get_follows() && me.map.borrow().told.is_some();
            map.set_follows(follow);
            if follow || me.map.borrow().told.is_none() {
                map.set_scale(map.get_scale().max(AT_PLAYER));
                me.centre_map(at, true);
            }
        });
    }
}

/// The parts that say something, one after the other.
/// A place's name or note in the launcher's language, where it is more than a name; a number at its end stays.
fn named(text: &str) -> String {
    let said = tr(text);
    if said == text && let Some((head, number)) = text.rsplit_once(' ') && number.bytes().all(|b| b.is_ascii_digit()) {
        return format!("{} {number}", tr(head));
    }
    said
}

fn joined<const N: usize>(parts: [&str; N]) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Gives the window a new list only where it differs from `old`: a list that is the same keeps its rows and what is done with them.
fn set<T: Clone + PartialEq + 'static>(old: ModelRc<T>, new: Vec<T>, put: impl FnOnce(ModelRc<T>)) {
    if old.row_count() != new.len() || !old.iter().eq(new.iter().cloned()) {
        put(model(new));
    }
}

/// The districts whose names have room at this scale, the ones with most in them first.
fn names(atlas: &Atlas, scale: [f64; 2], inside: impl Fn([f32; 2]) -> bool) -> Vec<MapName> {
    /// Names beyond these points a metre would only hide the streets.
    const NEAREST: f64 = 1.6;
    if scale[0] > NEAREST {
        return Vec::new();
    }
    let mut taken: Vec<[f64; 4]> = Vec::new();
    atlas.districts.iter().filter_map(|district| {
        let (x, y) = (f64::from(district.at[0]) * scale[0], f64::from(district.at[1]) * scale[1]);
        let half = district.name.chars().count() as f64 * 4.6 + 14.0;
        let free = taken.iter().all(|[tx, ty, other, _]| (x - tx).abs() > half + other || (y - ty).abs() > 34.0);
        if !free {
            return None;
        }
        taken.push([x, y, half, 0.0]);
        // What is out of view keeps its room all the same, or names would come and go while the map moves.
        inside(district.at).then(|| MapName { name: s(&district.name), x: district.at[0], y: district.at[1], large: false })
    }).take(60).collect()
}

/// How many pixels apart two places are shown.
fn apart(a: [f32; 2], b: [f32; 2], scale: [f32; 2]) -> f32 {
    ((a[0] - b[0]) * scale[0]).hypot((a[1] - b[1]) * scale[1])
}

/// The photos at `places` gathered where their pictures would lie over each other: the first's row, how many, and where.
fn clusters(places: &[(usize, [f32; 2])], scale: [f32; 2]) -> Vec<(usize, usize, [f32; 2])> {
    const APART: f32 = 46.0;
    let mut all: Vec<(usize, usize, [f32; 2])> = Vec::new();
    for &(row, at) in places {
        match all.iter_mut().find(|(.., other)| apart(*other, at, scale) < APART) {
            Some((_, count, _)) => *count += 1,
            None => all.push((row, 1, at)),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::places;
    use crate::map::trail::Recorder;

    #[test]
    fn a_photo_is_found_by_its_time_on_this_pc() {
        for when in ["2026-12-31 23:59:58", "2027-01-01 00:00:03", "2028-02-29 12:30:00", "2027-07-15 08:05:09"] {
            let at = photo_time(when).unwrap();
            assert_eq!(crate::run::clock::journal(at), when);
        }
        assert_eq!(photo_time("Yesterday"), None);
    }

    #[test]
    fn lengths_are_told_as_people_do() {
        for (length, told) in [(0.0, "0 m"), (Trail::default().metres(), "0 m"), (347.0, "350 m"), (994.0, "990 m"), (1_640.0, "1.6 km"), (12_400.0, "12 km")] {
            let _ = leviak_gui::lang::current();
            assert_eq!(metres(length).replace(',', "."), told);
        }
    }

    #[test]
    fn who_goes_to_a_place_stands_on_the_way_to_it() {
        let road = |from, to, class, tunnel| Road { from, to, class, lanes: 2, tunnel, ..Road::default() };
        let roads = [road([-500.0, 40.0], [500.0, 40.0], 4, false), road([-500.0, 20.0], [500.0, 20.0], 7, false), road([-500.0, 5.0], [500.0, 5.0], 2, true)];
        assert_eq!(way_to(&roads, [10.0, 0.0], true), [10.0, 40.0]);
        assert_eq!(way_to(&roads, [10.0, 0.0], false), [10.0, 20.0]);
        // Far from any way, the place itself.
        assert_eq!(way_to(&roads, [10.0, -70.0], false), [10.0, -70.0]);
        assert_eq!(way_to(&roads, [10.0, -300.0], true), [10.0, -300.0]);
        assert_eq!(way_to(&roads, [560.0, 20.0], true), [500.0, 40.0]);
    }

    #[test]
    fn a_word_is_found_without_its_accents_and_capitals() {
        assert_eq!(plain("Praça São João"), "praca sao joao");
    }

    #[test]
    fn the_places_kinds_and_hints_are_told_in_portuguese() {
        let atlas = Atlas::load();
        let told = |text: &str| leviak_gui::lang::translate("pt-BR", text) != text;
        let city = ["Vice City ", "Liberty City ", "Los Santos "];
        let kinds: Vec<&str> = atlas.groups.iter().map(String::as_str).chain(atlas.categories.iter().map(|category| category.name.as_str()))
            .filter(|name| !city.iter().any(|city| name.starts_with(city)) && !["Crime", "Marinas", "BASE jumps"].contains(name)).collect();
        assert_eq!(kinds.into_iter().filter(|name| !told(name)).collect::<Vec<_>>(), [""; 0]);
        let long = atlas.places.iter().map(|place| place.note.as_str()).filter(|note| note.split(' ').count() > 5 && !told(note)).collect::<Vec<_>>();
        assert_eq!(long, [""; 0]);
    }

    #[test]
    fn photos_that_would_lie_over_each_other_are_one() {
        let photos = [(0, [0.0, 0.0]), (1, [10.0, 0.0]), (2, [500.0, 0.0]), (3, [5.0, 5.0])];
        assert_eq!(clusters(&photos, [1.0; 2]), [(0, 3, [0.0, 0.0]), (2, 1, [500.0, 0.0])]);
        assert_eq!(clusters(&photos, [0.05; 2]).len(), 1);
        assert_eq!(clusters(&photos, [10.0; 2]).len(), 4);
    }

    #[test]
    fn every_sign_of_a_place_and_a_mark_is_drawn() {
        let kit = include_str!("../../../../crates/leviak-gui/ui/kit.slint");
        for icon in GROUPS.iter().map(|group| group.1).chain(SIGNS).chain(["home", "wrench", "fish", "shield", "send", "pin", "map", "route"]) {
            assert!(kit.contains(&format!("root.name == \"{icon}\"")), "{icon}");
        }
    }

    /// The page from its opening to a mark that is kept, with made-up places and a session of the player's.
    #[test]
    fn the_page_shows_what_it_has_and_keeps_what_is_made_on_it() {
        let folder = tempfile::tempdir().unwrap();
        let surface = leviak_gui::Offscreen::new(1360, 860).unwrap();
        let app = super::super::assemble(leviak_gui::AppWindow::new().unwrap(), super::super::preferences::Preferences::fresh(folder.path().join("gui.json")), None, None, None);
        app.app().set_engine(true);
        app.app().set_page(Page::Map);
        app.ui.show().unwrap();
        app.ui.invoke_skip_intro();
        surface.frame();
        let file = folder.path().join("map.json");
        {
            let mut desk = app.map.borrow_mut();
            (desk.offscreen, desk.reading, desk.file) = (true, true, file.clone());
        }
        let mut way = Recorder::new(folder.path(), 1_000);
        for (at, x) in [(0, 0.0), (30, 400.0), (60, 800.0)] { way.add(at, [x, 0.0]).unwrap(); }
        let sessions = trail::history(folder.path());
        let atlas = Atlas::read(places::tests::SAMPLE);
        app.show_map(Read { world: Some(Arc::new(World { land: None, roads: Vec::new(), atlas })), problem: None, sessions });
        surface.frame();
        let map = app.map();
        // The page opens where the last session ended.
        assert_eq!((map.get_x(), map.get_y(), map.get_has_player(), map.get_live()), (800.0, 0.0, true, false));
        assert!(map.get_picture().size().width > 0 && map.get_world().size().height > 0);
        assert_eq!(map.get_rows().iter().map(|row| row.value.replace(',', ".")).collect::<Vec<_>>(), ["800 m"]);
        // The gun stores are among what is shown at first, and both are near.
        assert_eq!(map.get_pins().iter().map(|pin| pin.name.to_string()).collect::<Vec<_>>(), ["Corner Arms", "Pier Arms"]);
        assert_eq!(map.get_kinds().iter().map(|kind| (kind.heading, kind.on)).collect::<Vec<_>>(), [(true, true), (false, true), (true, false), (false, false)]);

        // Found by a word, without its kind being shown.
        map.set_query(s("METEOR"));
        map.invoke_searched();
        assert_eq!(map.get_rows().row_count(), 1);
        map.invoke_pick_row(0);
        let card = map.get_card();
        assert_eq!((card.shown, card.own, card.title.as_str(), card.found), (true, false, "Meteorite 1", false));
        map.invoke_set_found(true);
        assert!(map.get_card().found);

        // A mark with the right button, moved by a click, named and kept.
        map.invoke_begin(10.0, 20.0);
        assert!(map.get_editing());
        map.invoke_picked(30.0, 40.0);
        assert_eq!((map.get_card().x, map.get_card().y), (30.0, 40.0));
        map.set_edit_name(s(" Cove "));
        map.set_edit_sign(3);
        map.invoke_save_mark();
        map.set_query(s(""));
        surface.frame();
        let kept = Kept::load(&file);
        assert_eq!(kept.marks, [Mark { id: 1, name: "Cove".into(), note: String::new(), sign: "wrench".into(), at: [30.0, 40.0] }]);
        assert_eq!(kept.found.iter().collect::<Vec<_>>(), ["meteorites@-4000,3000"]);
        assert_eq!((map.get_card().title.as_str(), map.get_card().sign, map.get_marks_count().as_str()), ("Cove", 3, "1"));

        // From right above a metre to the north takes as many pixels as one to the east, and the page remembers how it was seen.
        let high = map.get_world().size().height;
        map.set_solid(false);
        map.invoke_shown();
        surface.frame();
        assert!(Kept::load(&file).flat && map.get_depth() == 1.0);
        assert!(map.get_world().size().height > high, "{high}");

        // A kind turned on, and a mark gone.
        map.invoke_kind_set(-2, true);
        assert!(Kept::load(&file).categories.contains("meteorites"));
        map.invoke_edit();
        assert_eq!((map.get_edit_name().as_str(), map.get_edit_sign()), ("Cove", 3));
        map.invoke_delete_mark();
        assert!(Kept::load(&file).marks.is_empty() && !map.get_card().shown && !map.get_editing());
        // Nothing that runs can be asked to take the player anywhere.
        map.invoke_go_there();
        assert!(app.map.borrow().asked.is_none());
    }
}
