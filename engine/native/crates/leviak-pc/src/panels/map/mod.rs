//! The map page of the F10 menu: the title's world out of the player's own files, where the player is, and the places and marks on it, with the way
//! to be put there and the title's own mark. The launcher's Map page shows the same; what the two share is written in both.
//!
//! [`crate::panels`] gives the page the player's keys, pads and mouse, which the title does not get meanwhile. The ground ([`ground`]) is one large
//! panel of which a part is seen; what stands over it are small ones, so that moving the map paints nothing anew.

mod bends;
mod blocks;
mod draw;
mod files;
mod ground;
mod places;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use leviak_core::i18n::{self, text};
use leviak_input::pad::{self, PadState};

use super::awards::Prompts;
use super::leviak::card::laid;
use super::leviak::{raster, scene::Scene};
use super::{Pane, f1, notice};
use crate::map_link::{self, Here, Wish};
use draw::View;
use ground::{Drawn, Heard, Mark, PAST, Stamp, Work, World};
use view::{Button, Hit, Row};

/// The page is open, or what closed it is still held.
static OPEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Opens the page; the thread that has the panels does the rest.
pub(crate) fn open() {
    if super::there_are_any() {
        OPEN.store(true, Relaxed);
        super::page_changed();
    }
}

/// Without its thread there is no page.
pub(super) fn shut() {
    OPEN.store(false, Relaxed);
}

/// Units of the page a metre takes: where it opens, the least where it shows what was chosen, and the least and the most there are.
const AT_PLAYER: f64 = 0.3;
const AT_CHOSEN: f64 = 0.5;
const SCALES: [f64; 2] = [0.045, 5.0];
/// One step of the zoom.
const STEP: f64 = 1.4;
/// The world's edges: west, south, east, north.
const WORLD: [f64; 4] = [-12_500.0, -9_800.0, 5_200.0, 12_000.0];
/// Units a second the map moves by with a stick held all the way, or a key.
const SPEED: f64 = 950.0;
/// How near a place must be to the cross or to a click, in units.
const NEAR: f32 = 24.0;
/// The places listed as the nearest.
const NEAREST: usize = 60;
/// A direction that is held counts again after the first of these, and then every second one; the zoom every third.
const WAITS: Duration = Duration::from_millis(330);
const EVERY: Duration = Duration::from_millis(75);
const ZOOMS: Duration = Duration::from_millis(170);

const TABS: usize = 3;
const PLACES: usize = 0;
const KINDS: usize = 1;
const MARKS: usize = 2;
/// Shown until the launcher says what the player has chosen on its own map.
const FIRST: [&str; 6] = ["safehouses", "gun-stores", "mod-shops", "pay-n-spray", "garages", "gas-stations"];

/// What the player does at a look.
#[derive(Default)]
pub(super) struct Input<'a> {
    /// The key that went down, and all that are held.
    pub(super) key: Option<u8>,
    pub(super) keys: &'a [u8],
    pub(super) pad: PadState,
    /// Clicks, each with how large the window was; whole notches of the wheel; where the mouse is, in parts of the window, and whether its button is held.
    pub(super) clicks: Vec<((i32, i32), (i32, i32))>,
    pub(super) wheel: i32,
    pub(super) cursor: Option<[f32; 2]>,
    pub(super) pressed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Picked {
    Place(usize),
    Mark(usize),
    Point([f32; 2]),
}

/// A row of the list of kinds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Group(usize),
    Of(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    /// The place in the middle of what the list leaves free, in metres.
    at: [f64; 2],
    /// Units of the page to a metre.
    scale: f64,
}

/// What the player holds with the mouse.
#[derive(Clone, Copy)]
struct Drag {
    from: [f32; 2],
    camera: [f64; 2],
    moved: bool,
}

/// What lies over the ground, in the order it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    /// A part of the ground that is drawn, and which: where that begins, and how large it is.
    Ground { id: usize, from: [u32; 2] },
    Waypoint([i32; 2]),
    Chosen([i32; 2], &'static str),
    Arrow([i32; 2], i32),
    Cross([i32; 2]),
    /// A panel that stands still, by its number.
    Still(usize),
}

/// A panel that is painted anew only when what it shows changes.
struct Still<T> {
    shown: Option<T>,
    pane: Option<Arc<Pane>>,
}

impl<T> Default for Still<T> {
    fn default() -> Self {
        Still { shown: None, pane: None }
    }
}

impl<T: PartialEq> Still<T> {
    /// `at`: where it is in the picture, by its size.
    fn show(&mut self, what: Option<T>, unit: f32, paint: impl FnOnce(&T) -> Scene, at: impl FnOnce([u32; 2]) -> [u32; 2]) {
        if self.shown == what {
            return;
        }
        self.pane = what.as_ref().map(|what| {
            let drawn = raster(&paint(what), unit);
            let size = [drawn.width, drawn.height];
            Arc::new(Pane { at: at(size), size, texels: laid(&drawn, 0.0, view::COVERS), glass: None, part_of: None })
        });
        self.shown = what;
    }
}

/// What the launcher keeps of its own map, a line each: `K` a kind that is shown, `V` with `flat` the view from right above, `F` a place the player has been to, `M` a mark (x, y, sign, name).
#[derive(Debug, Default, PartialEq)]
struct Kept {
    kinds: Vec<String>,
    found: HashSet<String>,
    marks: Vec<Mark>,
    /// The map is seen from right above, without its buildings standing up.
    flat: bool,
}

impl Kept {
    fn read(text: &str) -> Kept {
        let mut kept = Kept::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["K", key] => kept.kinds.push(key.into()),
                ["V", "flat"] => kept.flat = true,
                ["F", key] => _ = kept.found.insert(key.into()),
                ["M", x, y, sign, name] => {
                    if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                        kept.marks.push(Mark { at: [x, y], sign: ground::sign(sign), name: name.into() });
                    }
                }
                _ => {}
            }
        }
        kept
    }

    fn load() -> Kept {
        let file = std::env::var_os("LEVIAK_MAP_KEPT").filter(|file| !file.is_empty());
        file.and_then(|file| std::fs::read_to_string(file).ok()).map_or_else(
            || Kept { kinds: FIRST.map(str::to_owned).into(), ..Kept::default() },
            |text| Kept::read(&text),
        )
    }
}

/// The places' names and notes in the player's language, where there are any: the launcher's words.
fn words() -> HashMap<&'static str, &'static str> {
    let all = if i18n::language() == "pt-BR" { include_str!("../../../data/places-pt-BR.txt") } else { "" };
    all.lines().filter_map(|line| line.split_once('\t')).collect()
}

fn away(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// `350 m`, `1.6 km`, `12 km`.
fn metres(length: f32) -> String {
    let said = match length {
        m if m < 995.0 => format!("{:.0} m", (m / 10.0).round() * 10.0),
        m if m < 9_950.0 => format!("{:.1} km", m / 1000.0),
        m => format!("{:.0} km", m / 1000.0),
    };
    if i18n::language().starts_with("en") || i18n::language().starts_with("zh") { said } else { said.replace('.', ",") }
}

/// Where to put the player who goes to a place at `at`: the title puts them on the highest thing there, which is the roof of a shop and the canopy of a
/// filling station, so on the nearest way instead, where there is one. A car needs a street and may stand farther off.
fn way_to(roads: &[files::Road], at: [f32; 2], in_vehicle: bool) -> [f32; 2] {
    let reach = if in_vehicle { 150.0 } else { 60.0 };
    roads.iter().filter(|road| !road.tunnel && (!in_vehicle || road.class <= draw::STREET))
        .map(|road| {
            let (along, off) = ([road.to[0] - road.from[0], road.to[1] - road.from[1]], [at[0] - road.from[0], at[1] - road.from[1]]);
            let part = ((off[0] * along[0] + off[1] * along[1]) / (along[0] * along[0] + along[1] * along[1]).max(1e-6)).clamp(0.0, 1.0);
            [road.from[0] + along[0] * part, road.from[1] + along[1] * part]
        })
        .map(|way| (away(way, at), way))
        .filter(|(far, _)| *far <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(at, |(_, way)| way)
}

pub(super) struct Page {
    ask: Sender<Work>,
    heard: Receiver<Heard>,
    world: Option<Arc<World>>,
    words: HashMap<&'static str, &'static str>,
    kept: Kept,
    here: Option<Here>,
    camera: Camera,
    /// Where the camera goes by itself.
    goal: Option<[f64; 2]>,
    /// Units a second it moves by now.
    moves: [f64; 2],
    drawn: Option<Drawn>,
    /// Another picture of the ground is being drawn.
    drawing: bool,
    /// What is on the ground changed since it was asked for.
    stale: bool,
    kinds: Arc<Vec<bool>>,
    found: Arc<Vec<bool>>,
    marks: Arc<Vec<Mark>>,
    tab: usize,
    at: [usize; TABS],
    top: [usize; TABS],
    /// The list was used last, not the ground.
    on_list: bool,
    /// The nearest places, for whom and when they were found.
    nearest: Vec<usize>,
    near_to: Option<([f32; 2], Instant)>,
    picked: Option<Picked>,
    prompts: Prompts,
    /// The mouse was used last: there is no cross.
    by_mouse: bool,
    drag: Option<Drag>,
    /// What the pad held, and when what is held counts again.
    held: u32,
    again: Option<Instant>,
    zooms: Option<Instant>,
    looked: Instant,
    closing: bool,
    picture: [u32; 2],
    list: Still<view::List>,
    card: Still<view::Card>,
    hints: Still<view::Hints>,
    word: Still<String>,
    stamps: HashMap<&'static str, Stamp>,
    chosen: Option<(&'static str, Stamp)>,
    arrow: Option<(i32, Stamp)>,
    pieces: Vec<Piece>,
    /// What lies over the picture now.
    pub(super) panes: Vec<Arc<Pane>>,
}

impl Page {
    /// Begins the page with what the pad holds: that was meant for what opened it.
    pub(super) fn new(pad: &PadState, now: Instant) -> std::io::Result<Page> {
        let (ask, heard) = ground::begin(crate::system::ending::folder().map(Into::into))?;
        let here = map_link::here();
        let camera = Camera {
            at: here.map_or([-3_900.0, 1_100.0], |here| here.at.map(f64::from)),
            scale: if here.is_some() { AT_PLAYER } else { SCALES[0] },
        };
        Ok(Page {
            ask,
            heard,
            world: None,
            words: words(),
            kept: Kept::load(),
            here,
            camera,
            goal: None,
            moves: [0.0; 2],
            drawn: None,
            drawing: false,
            stale: true,
            kinds: Arc::default(),
            found: Arc::default(),
            marks: Arc::default(),
            tab: PLACES,
            at: [0; TABS],
            top: [0; TABS],
            on_list: false,
            nearest: Vec::new(),
            near_to: None,
            picked: None,
            prompts: match leviak_input::last_pad_used() {
                None => Prompts::Keys,
                Some(true) => Prompts::PlayStation,
                Some(false) => Prompts::Xbox,
            },
            by_mouse: false,
            drag: None,
            held: wishes_of_pad(pad),
            again: None,
            zooms: None,
            looked: now,
            closing: false,
            picture: [0; 2],
            list: Still::default(),
            card: Still::default(),
            hints: Still::default(),
            word: Still::default(),
            stamps: HashMap::new(),
            chosen: None,
            arrow: None,
            pieces: Vec::new(),
            panes: Vec::new(),
        })
    }

    /// Does what the player wants, and gives whether the picture is another one than before.
    pub(super) fn turn(&mut self, input: Input<'_>, picture: [u32; 2], now: Instant) -> bool {
        let past = now.duration_since(self.looked).as_secs_f64().min(0.1);
        self.looked = now;
        if self.closing {
            if input.keys.is_empty() && !input.pressed && wishes_of_pad(&input.pad) == 0 {
                OPEN.store(false, Relaxed);
            }
            return false;
        }
        if picture[0] == 0 {
            return false;
        }
        if picture != self.picture {
            self.picture = picture;
            (self.drawn, self.stale, self.chosen, self.arrow) = (None, true, None, None);
            self.stamps.clear();
            (self.list, self.card, self.hints, self.word) = Default::default();
        }
        while let Ok(heard) = self.heard.try_recv() {
            match heard {
                Heard::World(world) => self.has(world),
                Heard::Drawn(drawn) => (self.drawn, self.drawing) = (Some(drawn), false),
            }
        }
        self.here = map_link::here();
        self.by_keys(&input, now);
        self.by_pad(&input.pad, now);
        self.by_mouse(&input);
        if self.closing {
            (self.pieces, self.panes) = Default::default();
            return true;
        }
        self.glide(past);
        self.find_nearest(now);
        self.ask_for_ground();
        self.show()
    }

    fn has(&mut self, world: Arc<World>) {
        let atlas = &world.atlas;
        self.kinds = Arc::new(atlas.categories.iter().map(|kind| self.kept.kinds.contains(&kind.key)).collect());
        self.found = Arc::new((0..atlas.places.len()).map(|i| !self.kept.found.is_empty() && atlas.key(i).is_some_and(|key| self.kept.found.contains(&key))).collect());
        self.marks = Arc::new(std::mem::take(&mut self.kept.marks));
        (self.world, self.stale) = (Some(world), true);
    }

    /// Pixels to a unit.
    fn unit(&self) -> f32 {
        (self.picture[1] as f32 / 1080.0).min(self.picture[0] as f32 / 1600.0)
    }

    /// The page's size in units, and the middle of what the list leaves free.
    fn size(&self) -> [f32; 2] {
        self.picture.map(|n| n as f32 / self.unit())
    }

    fn middle(&self) -> [f32; 2] {
        let [w, h] = self.size();
        [(view::LIST.x + view::LIST.w + w) / 2.0, h / 2.0]
    }

    /// How much of a metre to the north is seen, of one to the east.
    fn depth(&self) -> f64 {
        draw::depth(self.kept.flat)
    }

    /// The place at a point of the page, and the point a place is at.
    fn place_at(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        let middle = self.middle();
        [self.camera.at[0] + f64::from(x - middle[0]) / self.camera.scale, self.camera.at[1] - f64::from(y - middle[1]) / self.camera.scale / self.depth()]
    }

    fn point_of(&self, at: [f32; 2]) -> [f32; 2] {
        let middle = self.middle();
        [
            middle[0] + ((f64::from(at[0]) - self.camera.at[0]) * self.camera.scale) as f32,
            middle[1] - ((f64::from(at[1]) - self.camera.at[1]) * self.camera.scale * self.depth()) as f32,
        ]
    }

    fn close(&mut self) {
        self.closing = true;
    }

    fn by_keys(&mut self, input: &Input<'_>, now: Instant) {
        let held = |vks: &[u8]| vks.iter().any(|vk| input.keys.contains(vk));
        let way = |less: &[u8], more: &[u8]| f64::from(i8::from(held(more)) - i8::from(held(less)));
        let moves = [way(b"A", b"D"), way(b"S", b"W")];
        if let Some(vk) = input.key {
            (self.prompts, self.by_mouse) = (Prompts::Keys, self.by_mouse && !b"WASD".contains(&vk));
            match vk {
                0x26 => self.step(-1, now),
                0x28 => self.step(1, now),
                0x21 => self.step(-(view::ROWS as isize), now),
                0x22 => self.step(view::ROWS as isize, now),
                b'Q' | 0x25 => self.turn_tab(-1),
                b'E' | 0x27 | 0x09 => self.turn_tab(1),
                0x0d | b' ' => self.confirm(),
                b'M' => self.mark(),
                b'C' => self.to_the_player(),
                0xbb | 0x6b => self.zoom(1, None),
                0xbd | 0x6d => self.zoom(-1, None),
                0x1b | 0x08 => self.close(),
                _ if f1::TOGGLE & super::wanted(&[vk]) != 0 => self.close(),
                _ => {}
            }
        } else if self.again.is_some_and(|at| now >= at) {
            match [held(&[0x26]), held(&[0x28])] {
                [true, false] => self.step(-1, now),
                [false, true] => self.step(1, now),
                _ => {}
            }
            self.again = Some(now + EVERY);
        }
        if !held(&[0x26, 0x28]) && self.held & (pad::UP | pad::DOWN) == 0 {
            self.again = None;
        }
        self.moves = moves;
    }

    fn by_pad(&mut self, pad: &PadState, now: Instant) {
        let held = wishes_of_pad(pad);
        let new = held & !std::mem::replace(&mut self.held, held);
        if held != 0 {
            self.prompts = if leviak_input::last_pad_used() == Some(true) { Prompts::PlayStation } else { Prompts::Xbox };
            self.by_mouse = false;
        }
        // (A stick at rest is seldom quite in its middle.)
        let stick = |v: f32| f64::from(if v.abs() < REST { 0.0 } else { (v.abs() - REST) / (1.0 - REST) * v.signum() });
        let [x, y] = [stick(pad.left_x), stick(pad.left_y)];
        if x != 0.0 || y != 0.0 {
            self.moves = [x * x.abs().sqrt(), y * y.abs().sqrt()];
        }
        let of = |button: u32| new & button != 0;
        if of(pad::UP) {
            self.step(-1, now);
        } else if of(pad::DOWN) {
            self.step(1, now);
        } else if held & (pad::UP | pad::DOWN) != 0 && self.again.is_some_and(|at| now >= at) {
            self.step(if held & pad::UP != 0 { -1 } else { 1 }, now);
            self.again = Some(now + EVERY);
        }
        if of(pad::LEFT_SHOULDER) || of(pad::LEFT) {
            self.turn_tab(-1);
        }
        if of(pad::RIGHT_SHOULDER) || of(pad::RIGHT) {
            self.turn_tab(1);
        }
        let zoom = i32::from(held & NEARER != 0) - i32::from(held & FARTHER != 0);
        if zoom == 0 {
            self.zooms = None;
        } else if self.zooms.is_none_or(|at| now >= at) {
            self.zooms = Some(now + ZOOMS);
            self.zoom(zoom, None);
        }
        if of(pad::A) {
            self.confirm();
        }
        if of(pad::X) {
            self.mark();
        }
        if of(pad::Y) {
            self.to_the_player();
        }
        if of(pad::B) || of(pad::MENU) {
            self.close();
        }
    }

    fn by_mouse(&mut self, input: &Input<'_>) {
        let [w, h] = self.size();
        let cursor = input.cursor.map(|[x, y]| [x * w, y * h]);
        if input.wheel != 0 {
            self.by_mouse = true;
            if cursor.is_some_and(|at| view::list_hit(at, 0).is_some()) {
                let most = self.count().saturating_sub(view::ROWS);
                self.top[self.tab] = self.top[self.tab].saturating_add_signed(-3 * input.wheel as isize).min(most);
            } else {
                self.zoom(input.wheel.signum(), cursor);
            }
        }
        for &((x, y), (wide, high)) in &input.clicks {
            if wide <= 0 || high <= 0 {
                continue;
            }
            self.by_mouse = true;
            self.prompts = Prompts::Keys;
            let at = [x as f32 / wide as f32 * w, y as f32 / high as f32 * h];
            if let Some(hit) = view::list_hit(at, self.count().saturating_sub(self.top[self.tab]).min(view::ROWS)) {
                match hit {
                    Some(Hit::Close) => self.close(),
                    Some(Hit::Tab(tab)) => self.show_tab(tab),
                    Some(Hit::Row(row)) => {
                        self.at[self.tab] = self.top[self.tab] + row;
                        self.on_list = true;
                        if self.tab == KINDS { self.toggle() } else { self.pick_row() }
                    }
                    None => {}
                }
            } else if let Some(button) = self.card_button(at) {
                match button {
                    Some(Button::Confirm) => self.go(),
                    Some(Button::Mark) => self.mark(),
                    _ => {}
                }
            } else {
                self.goal = None;
                self.drag = Some(Drag { from: at, camera: self.camera.at, moved: false });
            }
        }
        let Some(mut drag) = self.drag else { return };
        if let Some(at) = cursor.filter(|_| input.pressed) {
            let off = [at[0] - drag.from[0], at[1] - drag.from[1]];
            drag.moved |= off[0].hypot(off[1]) > 5.0;
            if drag.moved {
                let scale = self.camera.scale;
                self.camera.at = within([drag.camera[0] - f64::from(off[0]) / scale, drag.camera[1] + f64::from(off[1]) / scale / self.depth()]);
            }
            self.drag = Some(drag);
        } else {
            self.drag = None;
            if !drag.moved {
                let place = self.place_at(drag.from).map(|v| v as f32);
                self.on_list = false;
                // (A click beside everything lets go of what was chosen, and only the next one takes the ground itself.)
                self.picked = self.near(drag.from).or(if self.picked.is_none() { Some(Picked::Point(place)) } else { None });
            }
        }
    }

    /// The place or the mark at a point of the page.
    fn near(&self, point: [f32; 2]) -> Option<Picked> {
        let world = self.world.as_ref()?;
        let marks = self.marks.iter().enumerate().map(|(i, mark)| (Picked::Mark(i), mark.at));
        let places = world.atlas.places.iter().enumerate().filter(|(_, place)| self.kinds[place.category]).map(|(i, place)| (Picked::Place(i), place.at));
        // (Its point is at the place, and its head, which is what one takes it by, over that.)
        let far = |at: [f32; 2]| { let [x, y] = self.point_of(at); away([x, y], point).min(away([x, y - ground::HEAD], point)) };
        marks.chain(places).map(|(picked, at)| (far(at), picked)).filter(|(far, _)| *far <= NEAR).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, picked)| picked)
    }

    fn glide(&mut self, past: f64) {
        if self.moves != [0.0; 2] {
            (self.goal, self.on_list) = (None, false);
            let by = SPEED * past / self.camera.scale;
            self.camera.at = within([self.camera.at[0] + self.moves[0] * by, self.camera.at[1] + self.moves[1] * by / self.depth()]);
            self.picked = self.near(self.middle());
        }
        let Some(goal) = self.goal else { return };
        let off = [goal[0] - self.camera.at[0], goal[1] - self.camera.at[1]];
        let far = off[0].hypot(off[1]) * self.camera.scale;
        // What is more than a page away is not flown over.
        if !(0.5..1500.0).contains(&far) {
            (self.camera.at, self.goal) = (goal, None);
        } else {
            let part = 1.0 - (-past * 11.0).exp();
            self.camera.at = [self.camera.at[0] + off[0] * part, self.camera.at[1] + off[1] * part];
        }
    }

    /// One step nearer or farther; the place at `around` stays where it is.
    fn zoom(&mut self, by: i32, around: Option<[f32; 2]>) {
        let point = around.unwrap_or_else(|| self.middle());
        let place = self.place_at(point);
        let before = self.camera.scale;
        self.camera.scale = (before * STEP.powi(by)).clamp(SCALES[0], SCALES[1]);
        let (middle, scale) = (self.middle(), self.camera.scale);
        self.camera.at = within([place[0] - f64::from(point[0] - middle[0]) / scale, place[1] + f64::from(point[1] - middle[1]) / scale / self.depth()]);
        if around.is_some() {
            self.goal = None;
        }
    }

    fn to_the_player(&mut self) {
        if let Some(here) = self.here {
            self.goal = Some(here.at.map(f64::from));
            self.camera.scale = self.camera.scale.max(AT_PLAYER);
            (self.picked, self.on_list) = (None, false);
        }
    }

    fn turn_tab(&mut self, by: isize) {
        self.show_tab((self.tab as isize + by).rem_euclid(TABS as isize) as usize);
    }

    fn show_tab(&mut self, tab: usize) {
        (self.tab, self.on_list) = (tab, true);
    }

    fn kind_rows(&self) -> Vec<Kind> {
        let Some(world) = &self.world else { return Vec::new() };
        let atlas = &world.atlas;
        (0..atlas.groups.len()).flat_map(|group| {
            let own = (0..atlas.categories.len()).filter(move |&i| atlas.categories[i].group == group).map(Kind::Of);
            std::iter::once(Kind::Group(group)).chain(own)
        }).collect()
    }

    /// Rows of the list that is open.
    fn count(&self) -> usize {
        match self.tab {
            PLACES => self.nearest.len(),
            KINDS => self.kind_rows().len(),
            _ => self.marks.len(),
        }
    }

    /// Goes `by` rows through the list.
    fn step(&mut self, by: isize, now: Instant) {
        let count = self.count();
        self.again = Some(now + WAITS);
        if count == 0 {
            return;
        }
        let tab = self.tab;
        // (The first step only shows which one is chosen.)
        if std::mem::replace(&mut self.on_list, true) || tab == KINDS {
            self.at[tab] = self.at[tab].min(count - 1).saturating_add_signed(by).min(count - 1);
        }
        let at = self.at[tab].min(count - 1);
        self.top[tab] = self.top[tab].clamp((at + 1).saturating_sub(view::ROWS), at);
        if tab != KINDS {
            self.pick_row();
        }
    }

    fn pick_row(&mut self) {
        let at = self.at[self.tab];
        let picked = match self.tab {
            PLACES => self.nearest.get(at).map(|&i| Picked::Place(i)),
            _ => (at < self.marks.len()).then_some(Picked::Mark(at)),
        };
        self.picked = picked;
        if let Some(at) = self.where_is(picked) {
            self.goal = Some(at.map(f64::from));
            self.camera.scale = self.camera.scale.max(AT_CHOSEN);
        }
    }

    fn where_is(&self, picked: Option<Picked>) -> Option<[f32; 2]> {
        match picked? {
            Picked::Place(i) => Some(self.world.as_ref()?.atlas.places.get(i)?.at),
            Picked::Mark(i) => Some(self.marks.get(i)?.at),
            Picked::Point(at) => Some(at),
        }
    }

    /// Shows the chosen kind, or a group of them, or no longer.
    fn toggle(&mut self) {
        let (Some(world), Some(&kind)) = (self.world.clone(), self.kind_rows().get(self.at[KINDS])) else { return };
        let mut kinds = (*self.kinds).clone();
        match kind {
            Kind::Of(i) => kinds[i] = !kinds[i],
            Kind::Group(group) => {
                let own: Vec<usize> = (0..kinds.len()).filter(|&i| world.atlas.categories[i].group == group).collect();
                let on = !own.iter().all(|&i| kinds[i]);
                own.iter().for_each(|&i| kinds[i] = on);
            }
        }
        (self.kinds, self.stale, self.near_to) = (Arc::new(kinds), true, None);
    }

    fn confirm(&mut self) {
        if self.on_list && self.tab == KINDS {
            self.toggle();
        } else if self.picked.is_some() {
            self.go();
        } else if self.world.is_some() {
            self.picked = Some(Picked::Point(self.camera.at.map(|v| v as f32)));
        }
    }

    /// Has the player put at what is chosen, and closes the page.
    fn go(&mut self) {
        let Some(at) = self.where_is(self.picked) else { return };
        if crate::trainer::locked() {
            return notice::brief(text("map.locked"));
        }
        // (What the player points at is exactly where they want to be.)
        let to = match (self.picked, &self.world) {
            (Some(Picked::Place(_)), Some(world)) => way_to(&world.roads, at, self.here.is_some_and(|here| here.in_vehicle)),
            _ => at,
        };
        map_link::wish(Wish::Go(to));
        self.close();
    }

    fn mark(&mut self) {
        let at = self.where_is(self.picked).unwrap_or_else(|| self.camera.at.map(|v| v as f32));
        map_link::wish(Wish::Mark(at));
        notice::brief(text("map.marked"));
    }

    /// The nearest places of the kinds that are shown, by where the player is.
    fn find_nearest(&mut self, now: Instant) {
        let Some(world) = &self.world else { return };
        let from = self.here.map_or_else(|| self.camera.at.map(|v| v as f32), |here| here.at);
        // (Rows that change places under the player's hand cannot be chosen.)
        let wait = if self.on_list && self.tab == PLACES { Duration::from_secs(15) } else { Duration::from_secs(1) };
        if self.near_to.is_some_and(|(to, when)| now < when + wait || away(to, from) < 15.0) {
            return;
        }
        let mut all: Vec<(f32, usize)> = world.atlas.places.iter().enumerate().filter(|(_, place)| self.kinds[place.category]).map(|(i, place)| (away(place.at, from), i)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.nearest = all.into_iter().take(NEAREST).map(|(_, i)| i).collect();
        self.near_to = Some((from, now));
    }

    /// Asks for another picture of the ground where the one there is ends soon, or shows something else.
    fn ask_for_ground(&mut self) {
        if self.drawing || self.world.is_none() {
            return;
        }
        let unit = f64::from(self.unit());
        let scale = self.camera.scale * unit;
        let [w, h] = self.size();
        // Where it goes it is drawn a little ahead.
        let ahead = self.moves.map(|by| by * SPEED * 0.12);
        let middle = self.place_at([w / 2.0 + ahead[0] as f32, h / 2.0 - ahead[1] as f32]);
        let side = |n: u32| (f64::from(n) * PAST).round() as u32;
        let view = View { x: middle[0], y: middle[1], scale, width: side(self.picture[0]), height: side(self.picture[1]), flat: self.kept.flat };
        let depth = self.depth();
        let fits = |drawn: &View| {
            let free = [0, 1].map(|i| f64::from(self.picture[i]) * (PAST - 1.0) / 2.0 * 0.45 / scale);
            (drawn.scale, drawn.flat) == (scale, view.flat) && (drawn.x - view.x).abs() < free[0] && (drawn.y - view.y).abs() < free[1] / depth
        };
        if !self.stale && self.drawn.as_ref().is_some_and(|drawn| fits(&drawn.view)) {
            return;
        }
        let work = Work {
            view,
            unit: unit as f32,
            kinds: self.kinds.clone(),
            found: self.found.clone(),
            marks: self.marks.clone(),
            trail: map_link::way(),
        };
        (self.drawing, self.stale) = (self.ask.send(work).is_ok(), false);
    }

    /// Which button of the card is at a point of the page. None: the card is not there.
    fn card_button(&self, at: [f32; 2]) -> Option<Option<Button>> {
        let (card, pane) = (self.card.shown.as_ref()?, self.card.pane.as_ref()?);
        let unit = self.unit();
        let at = [0, 1].map(|i| at[i] - pane.at[i] as f32 / unit);
        let inside = (0..2).all(|i| at[i] >= 0.0 && at[i] < pane.size[i] as f32 / unit);
        inside.then(|| view::card_hit(card, at, unit))
    }

    /// A text of the places in the player's language; one of several of a name has its number behind it.
    fn said(&self, of: &str) -> String {
        if let Some(said) = self.words.get(of) {
            return (*said).to_owned();
        }
        match of.rsplit_once(' ') {
            Some((head, number)) if number.bytes().all(|b| b.is_ascii_digit()) => self.words.get(head).map_or_else(|| of.to_owned(), |head| format!("{head} {number}")),
            _ => of.to_owned(),
        }
    }

    fn card_view(&self) -> Option<view::Card> {
        let (world, picked) = (self.world.as_ref()?, self.picked?);
        let at = self.where_is(Some(picked))?;
        let far = self.here.map_or_else(String::new, |here| metres(away(here.at, at)));
        let district = || world.atlas.district(at).unwrap_or_default().to_owned();
        let joined = |parts: &[&str]| parts.iter().copied().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        let plain = |sign, colour, title, note| view::Card { sign, colour, title, detail: joined(&[&district(), &far]), note, prompts: self.prompts };
        let title = crate::branding::palette().title;
        Some(match picked {
            Picked::Place(i) => {
                let place = &world.atlas.places[i];
                let (sign, colour) = ground::look(&world.atlas, place.category);
                let (name, kind) = (self.said(&place.name), self.said(&world.atlas.categories[place.category].name));
                let kind = if kind == name { String::new() } else { kind };
                let rough = if place.rough { text("map.rough") } else { "" };
                let note = [self.said(&place.note).as_str(), rough].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
                view::Card { sign, colour, title: name, detail: joined(&[&kind, &place.district, &far]), note, prompts: self.prompts }
            }
            Picked::Mark(i) => plain(self.marks[i].sign, title, self.marks[i].name.clone(), String::new()),
            Picked::Point(_) => plain(ground::sign("pin"), title, text("map.point").to_owned(), String::new()),
        })
    }

    fn list_view(&self) -> view::List {
        let (tab, count) = (self.tab, self.count());
        let top = self.top[tab].min(count.saturating_sub(view::ROWS));
        let seen = top..count.min(top + view::ROWS);
        let far = |at: [f32; 2]| self.here.map_or_else(String::new, |here| metres(away(here.at, at)));
        let detail = |kind: &str, at: [f32; 2]| match (kind, far(at)) {
            ("", far) => far,
            (kind, far) if far.is_empty() => kind.to_owned(),
            (kind, far) => format!("{far} · {kind}"),
        };
        let rows = self.world.as_ref().map_or_else(Vec::new, |world| {
            let atlas = &world.atlas;
            let of_kind = |i: usize| atlas.places.iter().filter(|place| place.category == i).count();
            match tab {
                PLACES => self.nearest[seen.clone()].iter().map(|&i| {
                    let place = &atlas.places[i];
                    let (sign, colour) = ground::look(atlas, place.category);
                    let (name, kind) = (self.said(&place.name), self.said(&atlas.categories[place.category].name));
                    let detail = detail(if kind == name { &place.district } else { &kind }, place.at);
                    Row::Place { sign, colour, name, detail, found: self.found[i] }
                }).collect(),
                KINDS => self.kind_rows()[seen.clone()].iter().map(|&kind| match kind {
                    Kind::Group(group) => {
                        let own = || (0..atlas.categories.len()).filter(|&i| atlas.categories[i].group == group);
                        Row::Group { name: self.said(&atlas.groups[group]), count: own().map(of_kind).sum(), on: own().all(|i| self.kinds[i]) }
                    }
                    Kind::Of(i) => {
                        let (sign, colour) = ground::look(atlas, i);
                        Row::Kind { sign, colour, name: self.said(&atlas.categories[i].name), count: of_kind(i), on: self.kinds[i] }
                    }
                }).collect(),
                _ => self.marks[seen.clone()].iter().map(|mark| Row::Place {
                    sign: mark.sign, colour: crate::branding::palette().title, name: mark.name.clone(),
                    detail: detail(atlas.district(mark.at).unwrap_or_default(), mark.at), found: false,
                }).collect(),
            }
        });
        let empty = match (&self.world, tab) {
            (None, _) => "map.reading",
            (_, MARKS) => "map.empty.marks",
            _ => "map.empty.near",
        };
        let at = self.at[tab].min(count.saturating_sub(1));
        let clock = self.here.and_then(|here| here.clock).map_or_else(String::new, |minutes| format!("{:02}:{:02}", minutes / 60, minutes % 60));
        view::List { tab, clock, rows, count, top, at: (self.on_list && seen.contains(&at)).then(|| at - top), empty: text(empty).to_owned() }
    }

    fn hints_view(&self) -> view::Hints {
        let length = [10_000.0, 5_000.0, 2_000.0, 1_000.0, 500.0, 200.0, 100.0, 50.0].into_iter().find(|m| m * self.camera.scale <= 130.0).unwrap_or(20.0);
        let confirm = if self.on_list && self.tab == KINDS {
            Some("map.hint.show")
        } else {
            self.picked.is_none().then_some("map.hint.pick")
        };
        view::Hints { prompts: self.prompts, confirm, length: (metres(length as f32), (length * self.camera.scale) as f32) }
    }

    /// Puts together what lies over the picture, and gives whether that is something else than before.
    fn show(&mut self) -> bool {
        let (unit, picture) = (self.unit(), self.picture);
        let px = |units: f32| (units * unit).round() as u32;
        let list = self.list_view();
        self.list.show(Some(list), unit, |list| view::list(list, unit), |_| [px(view::LIST.x), px(view::LIST.y)]);
        let card = self.card_view();
        self.card.show(card, unit, |card| view::card(card, unit), |size| [picture[0].saturating_sub(size[0] + px(view::CARD_AT[0])), px(view::CARD_AT[1])]);
        let hints = self.hints_view();
        let middle = self.middle();
        self.hints.show(Some(hints), unit, |hints| view::hints(hints, unit), |size| {
            [px(middle[0]).saturating_sub(size[0] / 2).min(picture[0].saturating_sub(size[0])), picture[1].saturating_sub(size[1] + px(24.0))]
        });
        let word = self.drawn.is_none().then(|| text("map.reading").to_owned());
        self.word.show(word, unit, |word| view::word(word, unit), |size| [px(middle[0]).saturating_sub(size[0] / 2), px(middle[1]).saturating_sub(size[1] / 2)]);

        let mut pieces = Vec::new();
        if let Some(drawn) = &self.drawn {
            let corner = self.place_at([0.0, 0.0]);
            // (One that was drawn farther or nearer is shown as it is until the next one is there, its middle where it belongs.)
            let middle_px = self.middle().map(|v| v * unit);
            let under = drawn.view.pixel(if drawn.view.scale == self.camera.scale * f64::from(unit) { corner.map(|v| v as f32) } else { self.camera.at.map(|v| v as f32) });
            let from = if drawn.view.scale == self.camera.scale * f64::from(unit) { under } else { [under[0] - middle_px[0], under[1] - middle_px[1]] };
            // (The card reads a texel beside the part it shows, too: [`crate::render::screen`]'s program goes by fours.)
            let from: [u32; 2] = std::array::from_fn(|i| (from[i].round().max(0.0) as u32).min(drawn.pane.size[i].saturating_sub(picture[i] + 1)));
            pieces.push(Piece::Ground { id: Arc::as_ptr(&drawn.pane) as usize, from });
            let on = |at: [f32; 2]| {
                let at = drawn.view.pixel(at);
                [0, 1].map(|i| at[i].round() as i32 - from[i] as i32)
            };
            pieces.extend(self.here.and_then(|here| here.mark).map(|at| Piece::Waypoint(on(at))));
            if let (Some(card), Some(at)) = (&self.card.shown, self.where_is(self.picked)) {
                pieces.push(Piece::Chosen(on(at), card.sign));
            }
            pieces.extend(self.here.map(|here| Piece::Arrow(on(here.at), (here.heading / 3.0).round() as i32 * 3)));
            // (Over the player it would only hide where they look.)
            let on_player = self.here.is_some_and(|here| away(self.point_of(here.at), middle) < 14.0);
            if !self.by_mouse && !self.on_list && !on_player && self.picked.is_none_or(|picked| !matches!(picked, Picked::Point(_))) {
                pieces.push(Piece::Cross(middle_px.map(|v| v.round() as i32)));
            }
        }
        let still = [&self.list.pane, &self.card.pane, &self.hints.pane, &self.word.pane];
        pieces.extend(still.iter().filter_map(|pane| pane.as_ref()).map(|pane| Piece::Still(Arc::as_ptr(pane) as usize)));
        if pieces == self.pieces {
            return false;
        }
        let theme = crate::branding::palette();
        let stills: Vec<Arc<Pane>> = still.into_iter().flatten().cloned().collect();
        let mut panes = Vec::with_capacity(pieces.len());
        for piece in &pieces {
            let pane = match *piece {
                Piece::Ground { from, .. } => self.drawn.as_ref().map(|drawn| Pane { at: [0, 0], size: picture, texels: Vec::new(), glass: None, part_of: Some((drawn.pane.clone(), from)) }),
                Piece::Waypoint(at) => self.stamps.entry("waypoint").or_insert_with(|| ground::waypoint(unit, theme)).pane(at.map(|v| v as f32), picture),
                Piece::Cross(at) => self.stamps.entry("cross").or_insert_with(|| ground::cross(unit)).pane(at.map(|v| v as f32), picture),
                Piece::Chosen(at, sign) => {
                    if self.chosen.as_ref().is_none_or(|(of, _)| *of != sign) {
                        self.chosen = Some((sign, ground::chosen(sign, unit, theme)));
                    }
                    self.chosen.as_ref().and_then(|(_, stamp)| stamp.pane(at.map(|v| v as f32), picture))
                }
                Piece::Arrow(at, heading) => {
                    if self.arrow.as_ref().is_none_or(|(of, _)| *of != heading) {
                        self.arrow = Some((heading, ground::arrow(heading as f32, unit, theme)));
                    }
                    self.arrow.as_ref().and_then(|(_, stamp)| stamp.pane(at.map(|v| v as f32), picture))
                }
                Piece::Still(of) => {
                    panes.extend(stills.iter().find(|pane| Arc::as_ptr(pane) as usize == of).cloned());
                    None
                }
            };
            panes.extend(pane.map(Arc::new));
        }
        (self.pieces, self.panes) = (pieces, panes);
        true
    }
}

/// So much of a stick's way is rest, and so far a trigger is pressed when it counts.
const REST: f32 = 0.16;
const PRESSED: f32 = 0.45;
/// The triggers and the sticks, as if they were buttons of the pad.
const NEARER: u32 = 1 << 14;
const FARTHER: u32 = 1 << 15;
const MOVED: u32 = 1 << 23;

fn wishes_of_pad(pad: &PadState) -> u32 {
    let as_button = |on: bool, button: u32| if on { button } else { 0 };
    pad.buttons
        | as_button(pad.right_trigger > PRESSED || pad.right_y > 0.6, NEARER)
        | as_button(pad.left_trigger > PRESSED || pad.right_y < -0.6, FARTHER)
        | as_button(pad.left_x.abs() > REST || pad.left_y.abs() > REST, MOVED)
}

fn within(at: [f64; 2]) -> [f64; 2] {
    [at[0].clamp(WORLD[0], WORLD[2]), at[1].clamp(WORLD[1], WORLD[3])]
}

#[cfg(test)]
mod tests;
