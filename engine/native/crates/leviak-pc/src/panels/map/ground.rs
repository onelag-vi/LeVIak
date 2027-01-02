//! What lies on the ground of the map page: the land and the roads, the places on them by their signs, and the districts' names. A thread of its own
//! draws it, a little larger than the picture, so that the page can move it under the player's hand without a new one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use super::blocks::Town;
use super::draw::{self, Colours, Dot, Land, Over, View};
use super::files::{self, Road};
use super::places::Atlas;
use crate::branding::Palette;
use crate::panels::Pane;
use crate::panels::leviak::scene::Weight;
use crate::panels::leviak::{font, vector};

/// More places than this in view are drawn as dots, without their signs.
pub(super) const SIGNED: usize = 140;
/// How much larger than the picture it is drawn.
pub(super) const PAST: f64 = 1.25;
/// Threads that draw it: the title has the others.
const THREADS: usize = 6;

pub(super) type Rgb = [u8; 3];

/// Each group of places, by its name in the data: its sign and its colour. (The launcher's own, `apps/pengvin/src/gui/map.rs`.)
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

/// The signs, each of lines in a box of 24 x 24: the launcher's (`kit.slint`). The first is for what has none.
const SIGNS: [(&str, &str); 18] = [
    ("pin", "M 12 22 C 12 22 19 15.5 19 9.5 a 7 7 0 0 0 -14 0 C 5 15.5 12 22 12 22 Z M 12 7 a 2.5 2.5 0 1 0 0 5 a 2.5 2.5 0 1 0 0 -5 Z"),
    ("shirt", "M 20.4 3.5 L 16 2 a 4 4 0 0 1 -8 0 L 3.6 3.5 a 2 2 0 0 0 -1.3 2.2 l 0.6 3.5 a 1 1 0 0 0 1 0.8 H 6 v 10 a 2 2 0 0 0 2 2 h 8 a 2 2 0 0 0 2 -2 V 10 h 2.1 a 1 1 0 0 0 1 -0.8 l 0.6 -3.5 a 2 2 0 0 0 -1.3 -2.2 Z"),
    ("gem", "M 6 3 H 18 L 22 9 L 12 22 L 2 9 Z M 11 3 L 8 9 L 12 22 L 16 9 L 13 3 M 2 9 H 22"),
    ("layers", "M 12 2 L 2 7 L 12 12 L 22 7 Z M 2 17 L 12 22 L 22 17 M 2 12 L 12 17 L 22 12"),
    ("flag", "M 5 22 V 3.5 M 5 4 H 19 L 15.5 9 L 19 14 H 5"),
    ("star", "M 12 2.5 L 15 8.6 L 21.7 9.6 L 16.9 14.3 L 18 21 L 12 17.8 L 6 21 L 7.1 14.3 L 2.3 9.6 L 9 8.6 Z"),
    ("lock", "M 5 11 H 19 a 2 2 0 0 1 2 2 V 20 a 2 2 0 0 1 -2 2 H 5 a 2 2 0 0 1 -2 -2 V 13 a 2 2 0 0 1 2 -2 Z M 7 11 V 7 a 5 5 0 0 1 10 0 V 11"),
    ("utensils", "M 3 2 V 9 a 2 2 0 0 0 2 2 H 9 a 2 2 0 0 0 2 -2 V 2 M 7 2 V 22 M 21 15 V 2 a 5 5 0 0 0 -5 5 V 13 a 2 2 0 0 0 2 2 Z M 21 15 V 22"),
    ("bag", "M 6 2 L 3 6 V 20 a 2 2 0 0 0 2 2 H 19 a 2 2 0 0 0 2 -2 V 6 L 18 2 Z M 3 6 H 21 M 16 10 a 4 4 0 0 1 -8 0"),
    ("car", "M 5 17 H 3 V 12 L 5 6.5 A 2 2 0 0 1 6.9 5 H 17.1 A 2 2 0 0 1 19 6.5 L 21 12 V 17 H 19 M 9 17 H 15 M 3.5 11.5 H 20.5 M 7 15 a 2 2 0 1 0 0 4 a 2 2 0 1 0 0 -4 Z M 17 15 a 2 2 0 1 0 0 4 a 2 2 0 1 0 0 -4 Z"),
    ("building", "M 6 22 V 4 a 2 2 0 0 1 2 -2 H 16 a 2 2 0 0 1 2 2 V 22 Z M 10 6 H 10.1 M 14 6 H 14.1 M 10 10 H 10.1 M 14 10 H 14.1 M 10 14 H 10.1 M 14 14 H 14.1 M 10 22 V 18 H 14 V 22"),
    ("home", "M 3 11 L 12 3 L 21 11 M 5.5 9 V 20 H 18.5 V 9 M 10 20 V 14 H 14 V 20"),
    ("wrench", "M 14.7 6.3 a 1 1 0 0 0 0 1.4 l 1.6 1.6 a 1 1 0 0 0 1.4 0 l 3.8 -3.8 a 6 6 0 0 1 -7.9 7.9 l -6.9 6.9 a 2.1 2.1 0 0 1 -3 -3 l 6.9 -6.9 a 6 6 0 0 1 7.9 -7.9 Z"),
    ("fish", "M 2.5 12 C 5 7.5 9 6 12.5 6 C 16 6 18 8.5 19 12 C 18 15.5 16 18 12.5 18 C 9 18 5 16.5 2.5 12 Z M 19 12 L 22.5 8 V 16 Z M 7.5 11.4 V 11.9"),
    ("shield", "M 12 2.5 L 20 5.5 V 12 c 0 5 -3.4 8.2 -8 9.5 c -4.6 -1.3 -8 -4.5 -8 -9.5 V 5.5 Z"),
    ("send", "M 22 2 L 11 13 M 22 2 L 15 22 L 11 13 L 2 9 Z"),
    ("sun", "M 12 8 a 4 4 0 1 0 0 8 a 4 4 0 1 0 0 -8 Z M 12 2 V 4 M 12 20 V 22 M 4.9 4.9 L 6.3 6.3 M 17.7 17.7 L 19.1 19.1 M 2 12 H 4 M 20 12 H 22 M 4.9 19.1 L 6.3 17.7 M 17.7 6.3 L 19.1 4.9"),
    ("heart", "M 19 14 c 1.49 -1.46 3 -3.21 3 -5.5 A 5.5 5.5 0 0 0 16.5 3 c -1.76 0 -3 0.5 -4.5 2 c -1.5 -1.5 -2.74 -2 -4.5 -2 A 5.5 5.5 0 0 0 2 8.5 c 0 2.3 1.5 4.05 3 5.5 l 7 7 Z"),
];

/// The lines of the sign of that name.
pub(super) fn sign(name: &str) -> &'static str {
    SIGNS.iter().find(|(own, _)| *own == name).unwrap_or(&SIGNS[0]).1
}

/// The sign and the colour of a kind of places.
pub(super) fn look(atlas: &Atlas, category: usize) -> (&'static str, Rgb) {
    let category = &atlas.categories[category];
    let (_, icon, colour) = GROUPS.iter().find(|group| group.0 == atlas.groups[category.group]).copied().unwrap_or(("", "pin", 0xb9c4cf));
    let icon = match category.key.as_str() {
        "safehouses" => "home",
        "mod-shops" | "pay-n-spray" => "wrench",
        name if name.contains("fish") => "fish",
        name if name.contains("gun") || name.contains("weapon") => "shield",
        name if name.contains("marina") || name.contains("boat") => "send",
        _ => icon,
    };
    (sign(icon), [16, 8, 0].map(|shift| (colour >> shift) as u8))
}

/// What is written on the map, which is light in every theme, and the edge around it.
const WORDS: Rgb = [0x26, 0x30, 0x3c];
const EDGE: Rgb = [255; 3];

/// The colour of a kind of places on the map, which is lighter than the lists: as much darker as the launcher has it there.
fn on_land(colour: Rgb) -> Rgb {
    draw::on_land(colour.map(f32::from)).map(|part| part as u8)
}

/// The title's world, read once from the player's own files.
pub(crate) struct World {
    pub(super) land: Option<Land>,
    pub(super) roads: Vec<Road>,
    pub(super) atlas: Atlas,
}

impl World {
    /// Reads it from the title in `game`, and what kept it from being read.
    pub(super) fn read(game: Option<&Path>) -> World {
        let net = game.and_then(|game| files::net(game).unwrap_or_else(|why| { tracing::warn!("map: the roads: {why}"); None })).unwrap_or_default();
        let mut roads = super::bends::bend(&net.roads);
        let land = game.and_then(|game| files::heights(game).unwrap_or_else(|why| { tracing::warn!("map: the land: {why}"); None })).map(|maps| {
            draw::lift(&mut roads, &maps.ground);
            Land::new(&maps.ground, Town::new(&maps.ground, &maps.top, &net), &net.roads, &net.waters)
        });
        World { land, roads, atlas: Atlas::load() }
    }
}

/// A mark the player made in the launcher.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mark {
    pub(super) at: [f32; 2],
    pub(super) sign: &'static str,
    pub(super) name: String,
}

/// One picture of the ground.
pub(super) struct Work {
    pub(super) view: View,
    /// Pixels to a unit of the page.
    pub(super) unit: f32,
    /// Whether the places of each kind are shown.
    pub(super) kinds: Arc<Vec<bool>>,
    /// The places the player has been to, by their number.
    pub(super) found: Arc<Vec<bool>>,
    pub(super) marks: Arc<Vec<Mark>>,
    pub(super) trail: Vec<Vec<[f32; 2]>>,
}

pub(super) struct Drawn {
    pub(super) pane: Arc<Pane>,
    pub(super) view: View,
}

/// What the thread has to say.
pub(super) enum Heard {
    World(Arc<World>),
    Drawn(Drawn),
}

/// Begins the thread: it reads the world, unless that was done before, and draws what it is asked for until nobody asks any more.
pub(super) fn begin(game: Option<PathBuf>) -> std::io::Result<(Sender<Work>, Receiver<Heard>)> {
    /// The world stays: it is some twenty megabytes, and takes a third of a second to read.
    static WORLD: Mutex<Option<Arc<World>>> = Mutex::new(None);
    let (ask, asked) = channel::<Work>();
    let (say, heard) = channel();
    std::thread::Builder::new().name("pc-map".into()).spawn(move || {
        let began = std::time::Instant::now();
        let world = WORLD.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| Arc::new(World::read(game.as_deref()))).clone();
        tracing::info!("map: {} roads, {} places, land: {}, in {} ms", world.roads.len(), world.atlas.places.len(), world.land.is_some(), began.elapsed().as_millis());
        if say.send(Heard::World(world.clone())).is_err() {
            return;
        }
        let mut stamps = Stamps::default();
        while let Ok(first) = asked.recv() {
            // (Only the last of those that wait is wanted still.)
            let work = asked.try_iter().last().unwrap_or(first);
            let began = std::time::Instant::now();
            let drawn = Drawn { pane: Arc::new(paint(&world, &work, &mut stamps)), view: work.view };
            tracing::debug!("map: {:?} drawn in {} ms", drawn.pane.size, began.elapsed().as_millis());
            if say.send(Heard::Drawn(drawn)).is_err() {
                return;
            }
        }
    })?;
    Ok((ask, heard))
}

/// The places that are shown and lie in `view`, and no more than `margin` pixels outside it.
pub(super) fn in_view(atlas: &Atlas, kinds: &[bool], view: &View, margin: f32) -> Vec<usize> {
    let inside = |at: [f32; 2]| {
        let [x, y] = view.pixel(at);
        x >= -margin && y >= -margin && x < view.width as f32 + margin && y < view.height as f32 + margin
    };
    (0..atlas.places.len()).filter(|&i| kinds[atlas.places[i].category] && inside(atlas.places[i].at)).collect()
}

pub(super) fn paint(world: &World, work: &Work, stamps: &mut Stamps) -> Pane {
    let (view, unit) = (&work.view, work.unit);
    // (Blue lies lowest in a panel's texel, and the drawing puts a colour's first part there.)
    let turned = |c: draw::Rgb| [c[2], c[1], c[0]];
    let colours = Colours::TITLE.map(turned);
    let places = in_view(&world.atlas, &work.kinds, view, 24.0 * unit);
    let signed = places.len() <= SIGNED;
    let dots = if signed {
        Vec::new()
    } else {
        places.iter().map(|&i| Dot { at: world.atlas.places[i].at, colour: turned(on_land(look(&world.atlas, world.atlas.places[i].category).1).map(f32::from)) }).collect()
    };
    let size = [view.width, view.height];
    let mut texels = vec![0u32; size[0] as usize * size[1] as usize];
    let over = Over { trails: work.trail.iter().map(Vec::as_slice).collect(), dots, density: unit };
    {
        // SAFETY: the same memory as bytes, four to a texel, for as long as `texels` is not touched; any bytes are a texel.
        let pixels = unsafe { std::slice::from_raw_parts_mut(texels.as_mut_ptr().cast::<[u8; 4]>(), texels.len()) };
        draw::picture(world.land.as_ref(), &world.roads, view, &colours, &over, THREADS, pixels);
    }
    let mut sheet = Ground { texels: &mut texels, size };
    names(&mut sheet, &world.atlas, view, unit);
    if signed {
        for &i in &places {
            let (sign, colour) = look(&world.atlas, world.atlas.places[i].category);
            let found = work.found.get(i).copied().unwrap_or(false);
            sheet.lay(stamps.pin(Pin { sign, colour: on_land(colour), own: false, found }, unit), view.pixel(world.atlas.places[i].at));
        }
    }
    for mark in work.marks.iter() {
        sheet.lay(stamps.pin(Pin { sign: mark.sign, colour: WORDS, own: true, found: false }, unit), view.pixel(mark.at));
    }
    Pane { at: [0, 0], size, texels, glass: None, part_of: None }
}

/// The districts' names where they have room, those with most places in them first.
fn names(sheet: &mut Ground, atlas: &Atlas, view: &View, unit: f32) {
    /// From so many units a metre on they would only hide the streets.
    const NEAREST: f64 = 1.6;
    let scale = view.scale / f64::from(unit);
    if scale > NEAREST {
        return;
    }
    let mut taken: Vec<[f64; 3]> = Vec::new();
    for district in &atlas.districts {
        let (x, y) = (f64::from(district.at[0]) * scale, f64::from(district.at[1]) * scale * draw::depth(view.flat));
        let half = district.name.chars().count() as f64 * 4.6 + 14.0;
        if taken.len() >= 60 || taken.iter().any(|[tx, ty, other]| (x - tx).abs() <= half + other && (y - ty).abs() <= 34.0) {
            continue;
        }
        taken.push([x, y, half]);
        let [x, y] = view.pixel(district.at);
        if x < -200.0 * unit || y < -40.0 * unit || x > view.width as f32 + 200.0 * unit || y > view.height as f32 + 40.0 * unit {
            continue;
        }
        let Some(mask) = font::rasterize_line(&district.name, 13.0 * unit, Weight::Semibold, 0.4 * unit) else { continue };
        let at = [(x - mask.width as f32 / 2.0).round() as i32, (y - mask.height as f32 / 2.0).round() as i32];
        let off = (1.2 * unit).round().max(1.0) as i32;
        for [dx, dy] in [[-off, 0], [off, 0], [0, -off], [0, off], [-off, -off], [off, off], [-off, off], [off, -off]] {
            sheet.mask([at[0] + dx, at[1] + dy], &mask, EDGE, 0.42);
        }
        sheet.mask(at, &mask, WORDS, 1.0);
    }
}

/// `colour` by `cover` over what is there.
fn laid(under: u32, colour: Rgb, cover: f32) -> u32 {
    let part = |shift: u32, own: u8| {
        let was = (under >> shift & 255) as f32;
        ((was + (f32::from(own) - was) * cover + 0.5) as u32) << shift
    };
    0xff00_0000 | part(16, colour[0]) | part(8, colour[1]) | part(0, colour[2])
}

struct Ground<'a> {
    texels: &'a mut [u32],
    size: [u32; 2],
}

impl Ground<'_> {
    fn at(&mut self, x: i32, y: i32) -> Option<&mut u32> {
        let inside = x >= 0 && y >= 0 && (x as u32) < self.size[0] && (y as u32) < self.size[1];
        inside.then(|| &mut self.texels[y as usize * self.size[0] as usize + x as usize])
    }

    fn mask(&mut self, at: [i32; 2], mask: &font::Mask, colour: Rgb, cover: f32) {
        for (i, &alpha) in mask.alpha.iter().enumerate().filter(|(_, alpha)| **alpha > 0) {
            let (x, y) = ((i as u32 % mask.width) as i32, (i as u32 / mask.width) as i32);
            if let Some(texel) = self.at(at[0] + x, at[1] + y) {
                *texel = laid(*texel, colour, f32::from(alpha) / 255.0 * cover);
            }
        }
    }

    /// Lays a stamp with its middle at `middle`.
    fn lay(&mut self, stamp: &Stamp, middle: [f32; 2]) {
        let half = stamp.side as f32 / 2.0;
        let at = middle.map(|v| (v - half).round() as i32);
        for (i, &own) in stamp.texels.iter().enumerate().filter(|(_, own)| **own >> 24 > 0) {
            let (x, y) = ((i as u32 % stamp.side) as i32, (i as u32 / stamp.side) as i32);
            if let Some(texel) = self.at(at[0] + x, at[1] + y) {
                let rest = 255 - (own >> 24);
                let part = |shift: u32| ((own >> shift & 255) + (*texel >> shift & 255) * rest / 255).min(255) << shift;
                *texel = 0xff00_0000 | part(16) | part(8) | part(0);
            }
        }
    }
}

/// How far over its point the middle of a pin's head is, in halves of the head's width.
const POINT: f32 = 1.5;

/// How far that is for a place's pin, in units.
pub(super) const HEAD: f32 = 13.0 * POINT;

/// A small square picture of its own, as a panel has it.
#[derive(Clone)]
pub(super) struct Stamp {
    pub(super) side: u32,
    pub(super) texels: Vec<u32>,
}

impl Stamp {
    pub(super) fn new(side: f32) -> Stamp {
        let side = (side.ceil() as u32).max(1);
        Stamp { side, texels: vec![0; (side * side) as usize] }
    }

    /// Lays `colour` over it, as much of each pixel as `cover` says for the pixel's middle.
    pub(super) fn shade(&mut self, colour: Rgb, cover: impl Fn([f32; 2]) -> f32) {
        for (i, texel) in self.texels.iter_mut().enumerate() {
            let cover = cover([(i as u32 % self.side) as f32 + 0.5, (i as u32 / self.side) as f32 + 0.5]).clamp(0.0, 1.0);
            if cover > 0.0 {
                let part = |shift: u32, own: f32| (((*texel >> shift & 255) as f32 * (1.0 - cover) + own * cover + 0.5) as u32).min(255) << shift;
                *texel = part(24, 255.0) | part(16, f32::from(colour[0])) | part(8, f32::from(colour[1])) | part(0, f32::from(colour[2]));
            }
        }
    }

    /// A disc around its middle.
    pub(super) fn disc(&mut self, radius: f32, colour: Rgb, cover: f32) {
        let middle = self.side as f32 / 2.0;
        self.shade(colour, |[x, y]| (radius + 0.5 - (x - middle).hypot(y - middle)).clamp(0.0, 1.0) * cover);
    }

    /// The head of a pin of `radius` whose point is in the stamp's middle, `grown` on every side and `lower` than it is.
    fn drop(&mut self, radius: f32, grown: f32, lower: f32, colour: Rgb, cover: f32) {
        let (middle, long) = (self.side as f32 / 2.0, radius * POINT);
        let (lean, along) = (radius / long, (1.0 - (radius / long).powi(2)).sqrt());
        self.shade(colour, |[x, y]| {
            // From the middle of its head, down to the point.
            let [x, y] = [(x - middle).abs(), y - middle + long - lower];
            let side = y * along - x * lean;
            let off = if side < 0.0 { x.hypot(y) - radius } else if side > along * long { x.hypot(y - long) } else { x * along + y * lean - radius };
            (grown + 0.5 - off).clamp(0.0, 1.0) * cover
        });
    }

    /// The lines of a sign, `size` pixels a side, in its middle.
    pub(super) fn sign(&mut self, path: &str, size: f32, width: f32, colour: Rgb, cover: f32) {
        self.raised(path, 0.0, size, width, colour, cover);
    }

    /// The same, `higher` than the middle.
    fn raised(&mut self, path: &str, higher: f32, size: f32, width: f32, colour: Rgb, cover: f32) {
        let (from, unit) = ((self.side as f32 - size) / 2.0, size / 24.0);
        let mut lines = vector::outlines(path);
        lines.iter_mut().flatten().for_each(|p| *p = [p[0] * unit + from, p[1] * unit + from - higher]);
        self.shade(colour, |p| (width / 2.0 + 0.5 - vector::distance(&lines, p)).clamp(0.0, 1.0) * cover);
    }

    /// As a panel with its middle at `middle`, as much of it as the picture has; nothing where that is none.
    pub(super) fn pane(&self, middle: [f32; 2], picture: [u32; 2]) -> Option<Pane> {
        let half = self.side as f32 / 2.0;
        let at = middle.map(|v| (v - half).round() as i32);
        let from: [i32; 2] = at.map(|v| (-v).max(0));
        let to: [i32; 2] = std::array::from_fn(|i| (picture[i] as i32 - at[i]).min(self.side as i32));
        if (0..2).any(|i| to[i] <= from[i]) {
            return None;
        }
        let texels = (from[1]..to[1]).flat_map(|y| &self.texels[(y as u32 * self.side) as usize..][from[0] as usize..to[0] as usize]).copied().collect();
        Some(Pane { at: std::array::from_fn(|i| (at[i] + from[i]) as u32), size: std::array::from_fn(|i| (to[i] - from[i]) as u32), texels, glass: None, part_of: None })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Pin {
    sign: &'static str,
    colour: Rgb,
    own: bool,
    found: bool,
}

/// The pins drawn so far, for pictures with so many pixels a unit.
#[derive(Default)]
pub(super) struct Stamps {
    unit: f32,
    all: HashMap<Pin, Stamp>,
}

impl Stamps {
    fn pin(&mut self, pin: Pin, unit: f32) -> &Stamp {
        if self.unit != unit {
            (self.unit, self.all) = (unit, HashMap::new());
        }
        self.all.entry(pin).or_insert_with(|| pinned(pin.sign, if pin.own { 15.0 } else { 13.0 } * unit, unit, pin.colour, EDGE, if pin.found { 0.5 } else { 1.0 }))
    }
}

/// A pin with its point in the stamp's middle: a head of `radius` in `colour`, and a sign on it.
fn pinned(sign: &str, radius: f32, unit: f32, colour: Rgb, ink: Rgb, whole: f32) -> Stamp {
    let mut stamp = Stamp::new(2.0 * radius * (1.0 + POINT) + 8.0 * unit);
    stamp.drop(radius, 1.5 * unit, 1.5 * unit, [0; 3], 0.3 * whole);
    stamp.drop(radius, 0.0, 0.0, EDGE, whole);
    stamp.drop(radius, -1.5 * unit, 0.0, colour, whole);
    stamp.raised(sign, radius * POINT, 1.08 * radius, 1.5 * unit, ink, whole);
    stamp
}

/// The pin of what is chosen, which lies over the others.
pub(super) fn chosen(sign: &str, unit: f32, theme: &Palette) -> Stamp {
    pinned(sign, 20.0 * unit, unit, theme.accent, ink_on(theme.accent), 1.0)
}

/// What is read best on a ground of `colour`.
pub(super) fn ink_on([r, g, b]: Rgb) -> Rgb {
    let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
    if light > 150.0 { [4, 24, 28] } else { [255; 3] }
}

/// The player: an arrow the way they look, `heading` degrees from north, clockwise.
pub(super) fn arrow(heading: f32, unit: f32, theme: &Palette) -> Stamp {
    let mut stamp = Stamp::new(56.0 * unit);
    let middle = stamp.side as f32 / 2.0;
    let (sin, cos) = heading.to_radians().sin_cos();
    let shape = |grown: f32| -> Vec<Vec<[f32; 2]>> {
        let points = [[0.0, -13.5 - grown], [10.0 + grown, 11.0 + grown], [0.0, 6.0 + grown * 0.6], [-10.0 - grown, 11.0 + grown], [0.0, -13.5 - grown]];
        vec![points.map(|[x, y]| [(x * cos - y * sin) * unit + middle, (x * sin + y * cos) * unit + middle]).to_vec()]
    };
    stamp.disc(25.0 * unit, theme.accent, 0.16);
    for (grown, colour) in [(2.2, [255; 3]), (0.0, theme.accent)] {
        let lines = shape(grown);
        let side = stamp.side as usize;
        let mut cover = vec![0.0; side * side];
        for (y, row) in cover.chunks_exact_mut(side).enumerate() {
            vector::fill_row(&lines, 0, y as u32, row);
        }
        stamp.shade(colour, |[x, y]| cover[y as usize * side + x as usize]);
    }
    stamp
}

/// The title's own mark.
pub(super) fn waypoint(unit: f32, theme: &Palette) -> Stamp {
    let mut stamp = Stamp::new(38.0 * unit);
    stamp.disc(17.0 * unit, [0; 3], 0.25);
    stamp.disc(15.0 * unit, [255; 3], 1.0);
    stamp.disc(13.0 * unit, theme.accent, 1.0);
    stamp.sign(sign("flag"), 15.0 * unit, 1.8 * unit, ink_on(theme.accent), 1.0);
    stamp
}

/// What is in the middle while the map is moved with a pad or the keys.
pub(super) fn cross(unit: f32) -> Stamp {
    let mut stamp = Stamp::new(44.0 * unit);
    let middle = stamp.side as f32 / 2.0;
    let ring = |radius: f32, width: f32| move |[x, y]: [f32; 2]| (width / 2.0 + 0.5 - ((x - middle).hypot(y - middle) - radius).abs()).clamp(0.0, 1.0);
    stamp.shade(WORDS, |p| ring(15.0 * unit, 5.0 * unit)(p) * 0.85);
    stamp.shade(EDGE, ring(15.0 * unit, 2.0 * unit));
    stamp.disc(3.8 * unit, WORDS, 0.85);
    stamp.disc(2.2 * unit, EDGE, 1.0);
    stamp
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::panels::map) fn world() -> World {
        let atlas = Atlas::read("G\tShops and services\nC\tgun-stores\tGun Stores\nP\t10\t20\tThe Range\tDowntown\tOpen late\nP\t300\t-40\tGuns 4 U\tDowntown\t\t~\nG\tLandmarks\nC\tmurals\tMurals\nP\t-50\t60\tMural 7\tDowntown\t\n");
        let road = |from, to| Road { from, to, class: 2, lanes: 2, ..Road::default() };
        World { land: None, roads: vec![road([-500.0, 0.0], [500.0, 0.0]), road([0.0, -500.0], [0.0, 500.0])], atlas }
    }

    #[test]
    fn signs_lie_where_their_places_do() {
        let world = world();
        let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 400, height: 300, flat: false };
        let work = Work { view, unit: 1.0, kinds: Arc::new(vec![true, false]), found: Arc::new(vec![false; 3]), marks: Arc::default(), trail: Vec::new() };
        let pane = paint(&world, &work, &mut Stamps::default());
        assert_eq!((pane.size, pane.texels.len()), ([400, 300], 120_000));
        let at = |x: f32, y: f32| { let [x, y] = view.pixel([x, y]); pane.texels[y as usize * 400 + x as usize] };
        let of = |[r, g, b]: Rgb| 0xff00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        // (Beside its sign, in the pin's head, which is over the place.)
        let head = |x: f32, y: f32| at(x - 9.5, y + HEAD / draw::depth(false) as f32);
        assert_eq!(head(10.0, 20.0), of(on_land(look(&world.atlas, 0).1)));
        assert_ne!(head(-50.0, 60.0), of(on_land(look(&world.atlas, 1).1)), "a kind that is not shown");
        assert!(pane.texels.iter().all(|t| t >> 24 == 255));
        assert_eq!(in_view(&world.atlas, &[true, true], &view, 0.0), [0, 2]);
    }

    #[test]
    fn a_stamp_at_the_edge_is_cut_there() {
        let mut stamp = Stamp::new(10.0);
        stamp.disc(5.0, [255, 0, 0], 1.0);
        let pane = stamp.pane([2.0, 50.0], [100, 52]).unwrap();
        assert_eq!((pane.at, pane.size, pane.texels.len()), ([0, 45], [7, 7], 49));
        assert!(stamp.pane([-20.0, 50.0], [100, 52]).is_none());
        assert_eq!(pane.texels[0], stamp.texels[3]);
    }

    #[test]
    fn every_group_and_kind_has_a_sign_of_its_own() {
        let atlas = Atlas::load();
        assert!(atlas.groups.iter().all(|group| GROUPS.iter().any(|own| own.0 == group)), "{:?}", atlas.groups);
        assert!(GROUPS.iter().all(|group| SIGNS.iter().any(|sign| sign.0 == group.1)));
        for (name, path) in SIGNS {
            assert!(!vector::outlines(path).is_empty(), "{name}");
        }
        assert!(atlas.places.len() > 7_000 && (0..atlas.categories.len()).all(|i| look(&atlas, i).0 != sign("pin")));
    }
}
