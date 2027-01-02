//! Draws the map as the title's own looks: light land with its parks, white streets and yellow motorways, and the buildings as blocks, seen
//! from the south and from above. It is drawn by the processor, in bands that several threads share, so that it looks the same with every
//! renderer of the window.

use super::blocks::{Block, Town};
use super::files::{Heights, Road};

pub type Rgb = [f32; 3];

/// Metres from the shore over which the sea grows darker.
const SHALLOWS: f32 = 260.0;
/// The height, in metres, that is drawn in the lightest tone.
const SUMMIT: f32 = 120.0;
const SLOPE: f32 = 0.5;
/// How much of a metre of the ground, and of a wall, is seen from where the map is looked at: 42 degrees off the upright.
const LEAN: [f64; 2] = [0.743_144_825_477_394_2, 0.669_130_606_358_858_2];
/// A road this far over the ground, in metres, stands on pillars.
const LIFTED: f32 = 4.0;

/// The land made ready to be drawn.
pub struct Land {
    width: usize,
    height: usize,
    west: f32,
    south: f32,
    /// Cells in a metre, across and up.
    per_metre: [f32; 2],
    /// Of each cell: how much of it is land, its tone by its height, its light, how near the shore it lies in the sea, and how much of a town
    /// is around it.
    cells: Vec<[u8; 5]>,
    solids: Vec<Solid>,
}

/// A building with what is asked of it for every picture.
struct Solid {
    block: Block,
    west: f32,
    east: f32,
    /// What lies farther south is drawn later.
    front: f32,
}

fn blur(values: &mut [f32], width: usize, kernel: &[f32]) {
    let reach = kernel.len() - 1;
    let weight = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
    let mut line = vec![0.0; width];
    for row in values.chunks_exact_mut(width) {
        for (x, out) in line.iter_mut().enumerate() {
            let at = |x: isize| row[x.clamp(0, width as isize - 1) as usize];
            *out = (1..=reach).fold(kernel[0] * row[x], |sum, i| sum + kernel[i] * (at(x as isize - i as isize) + at((x + i) as isize))) / weight;
        }
        row.copy_from_slice(&line);
    }
    let height = values.len() / width;
    let whole = values.to_vec();
    let row = |y: isize| { let y = y.clamp(0, height as isize - 1) as usize; &whole[y * width..][..width] };
    for (y, out) in values.chunks_exact_mut(width).enumerate() {
        for (out, v) in out.iter_mut().zip(row(y as isize)) { *out = kernel[0] * v; }
        for i in 1..=reach {
            for ((out, a), b) in out.iter_mut().zip(row(y as isize - i as isize)).zip(row((y + i) as isize)) { *out += kernel[i] * (a + b); }
        }
        for out in out.iter_mut() { *out /= weight; }
    }
}

/// The mean of the `2 * reach + 1` cells a side around each: a wide blur at the price of a narrow one.
pub(super) fn spread(values: &mut [f32], width: usize, reach: usize) {
    let height = values.len() / width;
    let window = (2 * reach + 1) as f32;
    let mut line = vec![0.0; width.max(height)];
    let mut run = |values: &mut [f32], from: usize, step: usize, count: usize| {
        let at = |line: &[f32], i: isize| line[i.clamp(0, count as isize - 1) as usize];
        for (i, out) in line[..count].iter_mut().enumerate() { *out = values[from + i * step]; }
        let mut sum: f32 = (-(reach as isize)..=reach as isize).map(|i| at(&line, i)).sum();
        for i in 0..count {
            values[from + i * step] = sum / window;
            sum += at(&line, (i + reach + 1) as isize) - at(&line, i as isize - reach as isize);
        }
    };
    for y in 0..height { run(values, y * width, 1, width); }
    for x in 0..width { run(values, x, width, height); }
}

/// Turns the cells of lakes and rivers, which lie above the sea, to water: from each place where boats go, all around it that is as
/// high, as water is flat.
fn flood(land: &mut [f32], from: &Heights, waters: &[[f32; 3]], cell: [f32; 2]) {
    /// What a boat passes under, such as a bridge, stands higher than the water by more than this, in metres.
    const AGREES: f32 = 3.0;
    let width = from.width;
    let mut next = Vec::new();
    for &[x, y, z] in waters {
        let (column, row) = ((x - from.bounds[0]) / cell[0], (y - from.bounds[1]) / cell[1]);
        if !(column >= 0.0 && row >= 0.0 && column < width as f32 && row < from.height as f32) {
            continue;
        }
        let start = row as usize * width + column as usize;
        let level = from.cells[start];
        if land[start] == 0.0 || (from.lowest + f32::from(level) * from.step - z).abs() > AGREES {
            continue;
        }
        land[start] = 0.0;
        next.push(start);
        while let Some(at) = next.pop() {
            let column = at % width;
            let sides = [(column > 0).then(|| at - 1), (column + 1 < width).then(|| at + 1), at.checked_sub(width), Some(at + width)];
            for side in sides.into_iter().flatten() {
                if land.get(side).is_some_and(|part| *part != 0.0) && from.cells[side] == level {
                    land[side] = 0.0;
                    next.push(side);
                }
            }
        }
    }
}

/// How high each road stands over the ground rather than over the sea; what runs on the ground or under it has nothing.
pub fn lift(roads: &mut [Road], ground: &Heights) {
    let [west, south, east, north] = ground.bounds;
    let cells = [ground.width as f32 / (east - west), ground.height as f32 / (north - south)];
    for road in roads {
        for (at, high) in [road.from, road.to].into_iter().zip(&mut road.high) {
            let (column, row) = ((at[0] - west) * cells[0], (at[1] - south) * cells[1]);
            let there = column >= 0.0 && row >= 0.0 && column < ground.width as f32 && row < ground.height as f32;
            let under = if there { ground.lowest + f32::from(ground.cells[row as usize * ground.width + column as usize]) * ground.step } else { 0.0 };
            *high = if !road.tunnel && *high - under.max(0.0) > LIFTED { *high - under.max(0.0) } else { 0.0 };
        }
    }
}

/// Puts the blocks in the order they are drawn in: from the north to the south, but a tower behind the broad foot it stands on.
fn in_order(blocks: Vec<Block>) -> Vec<Solid> {
    let mut solids: Vec<Solid> = blocks.into_iter().map(|block| {
        let edge = |i: usize, far: fn(f32, f32) -> f32| block.corners.iter().map(|at| at[i]).reduce(far).unwrap_or(0.0);
        let (west, east, front) = (edge(0, f32::min), edge(0, f32::max), edge(1, f32::min));
        Solid { block, west, east, front }
    }).collect();
    solids.sort_by(|a, b| a.west.total_cmp(&b.west));
    let mut by_height: Vec<usize> = (0..solids.len()).collect();
    by_height.sort_by(|&a, &b| solids[a].block.high.total_cmp(&solids[b].block.high));
    let widest = solids.iter().map(|solid| solid.east - solid.west).fold(0.0, f32::max);
    for foot in by_height {
        let (west, east, front) = (solids[foot].west, solids[foot].east, solids[foot].front);
        let from = solids.partition_point(|solid| solid.west < west - widest);
        for i in from..solids.len() {
            if solids[i].west > east {
                break;
            }
            let (tower, under) = (&solids[i], &solids[foot].block);
            if tower.block.high > under.high && tower.front > front && tower.block.corners.iter().filter(|at| holds(&under.corners, **at)).count() * 2 > tower.block.corners.len() {
                solids[i].front = front - 0.01;
            }
        }
    }
    solids.sort_by(|a, b| b.front.total_cmp(&a.front));
    solids
}

/// What the closed line through `corners` holds, in square metres.
fn area(corners: &[[f32; 2]]) -> f32 {
    (0..corners.len()).map(|i| (corners[i], corners[(i + 1) % corners.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>().abs() / 2.0
}

/// Whether `at` lies within the closed line through `corners`.
fn holds(corners: &[[f32; 2]], at: [f32; 2]) -> bool {
    (0..corners.len()).map(|i| (corners[i], corners[(i + 1) % corners.len()]))
        .filter(|(a, b)| (a[1] > at[1]) != (b[1] > at[1]) && at[0] < a[0] + (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1])).count() % 2 == 1
}

impl Land {
    /// `town` is what the two maps of heights say together; `waters` are the places boats go.
    pub fn new(ground: &Heights, town: Town, roads: &[Road], waters: &[[f32; 3]]) -> Self {
        let (width, height) = (ground.width, ground.height);
        let [west, south, east, north] = ground.bounds;
        let cell = [(east - west) / width as f32, (north - south) / height as f32];
        let mut land: Vec<f32> = town.land.iter().map(|&land| if land { 1.0 } else { 0.0 }).collect();
        land.resize(width * height, 0.0);
        flood(&mut land, ground, waters, cell);
        let mut shore = land.clone();
        let reach = ((SHALLOWS / cell[0] / 2.0) as usize).clamp(1, 64);
        spread(&mut shore, width, reach);
        spread(&mut shore, width, reach);
        // The cells' corners go from the coast, and little else.
        blur(&mut land, width, &[4.0, 1.0]);
        let mut high: Vec<f32> = ground.cells.iter().map(|&cell| ground.lowest + f32::from(cell) * ground.step).collect();
        blur(&mut high, width, &[1.0, 0.61, 0.14]);
        // A town is where houses stand close and streets run between them.
        let mut around = vec![0.0f32; width * height];
        let mut count = |at: [f32; 2], adds: f32| {
            let (column, row) = ((at[0] - west) / cell[0], (at[1] - south) / cell[1]);
            if column >= 0.0 && row >= 0.0 && column < width as f32 && row < height as f32 {
                around[row as usize * width + column as usize] += adds;
            }
        };
        // (A hut in the fields is no town.)
        for block in &town.blocks { count(block.corners[0], (area(&block.corners) / 500.0).min(1.5)); }
        for road in roads.iter().filter(|road| road.class <= STREET) { count(road.from, 0.35); }
        for reach in [9, 9, 3] { spread(&mut around, width, reach.min(width / 4)); }
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let cells = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                let rise = |less: usize, more: usize, span: f32| (high[more] - high[less]) / span;
                let across = rise(i - usize::from(x > 0), i + usize::from(x + 1 < width), 2.0 * cell[0]);
                let up = rise(i - if y > 0 { width } else { 0 }, i + if y + 1 < height { width } else { 0 }, 2.0 * cell[1]);
                let light = 1.0 + SLOPE * (across - up);
                [byte(land[i]), byte(high[i] / SUMMIT), byte(light / 2.0), byte(shore[i] * 2.0), byte(around[i] * 60.0 - 0.3)]
            })
            .collect();
        Self { width, height, west, south, per_metre: [1.0 / cell[0], 1.0 / cell[1]], cells, solids: in_order(town.blocks) }
    }

    /// The five values between the middles of the cells around a place, of 255.
    #[inline]
    fn at(&self, x: f32, y: f32) -> Option<[f32; 5]> {
        let (x, y) = ((x - self.west) * self.per_metre[0] - 0.5, (y - self.south) * self.per_metre[1] - 0.5);
        if !(x >= 0.0 && y >= 0.0 && x < (self.width - 1) as f32 && y < (self.height - 1) as f32) {
            return None;
        }
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let low = &self.cells[j * self.width + i..][..2];
        let up = &self.cells[(j + 1) * self.width + i..][..2];
        Some(std::array::from_fn(|k| {
            let between = |row: &[[u8; 5]]| f32::from(row[0][k]) * (1.0 - u) + f32::from(row[1][k]) * u;
            between(low) * (1.0 - v) + between(up) * v
        }))
    }
}

/// Where the picture looks: its middle in metres, and how many of its pixels a metre takes from west to east.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub width: u32,
    pub height: u32,
    /// From right above, where nothing stands up, and not from the south.
    pub flat: bool,
}

/// How many of a metre's pixels from west to east a metre from south to north takes.
pub fn depth(flat: bool) -> f64 {
    if flat { 1.0 } else { LEAN[0] }
}

impl View {
    /// The pixels a metre upwards takes.
    fn rise(&self) -> f32 {
        if self.flat { 0.0 } else { (self.scale * LEAN[1]) as f32 }
    }

    /// Where a place on the ground lies in the picture.
    pub fn pixel(&self, at: [f32; 2]) -> [f32; 2] {
        let x = (f64::from(at[0]) - self.x) * self.scale + f64::from(self.width) / 2.0;
        let y = (self.y - f64::from(at[1])) * self.scale * depth(self.flat) + f64::from(self.height) / 2.0;
        [x as f32, y as f32]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colours {
    pub sea: Rgb,
    pub shallows: Rgb,
    pub beach: Rgb,
    pub park: Rgb,
    pub hill: Rgb,
    pub town: Rgb,
    pub street: Rgb,
    pub kerb: Rgb,
    pub highway: Rgb,
    pub rail: Rgb,
    pub track: Rgb,
    pub path: Rgb,
    pub roof: Rgb,
    pub tower: Rgb,
    pub wall: Rgb,
    pub side: Rgb,
    pub shade: Rgb,
    pub trail: Rgb,
    pub halo: Rgb,
}

impl Colours {
    /// As on the title's own map, by eye.
    pub const TITLE: Self = Self {
        sea: [88.0, 170.0, 200.0], shallows: [112.0, 194.0, 216.0], beach: [236.0, 226.0, 196.0], park: [158.0, 192.0, 146.0], hill: [180.0, 200.0, 164.0],
        town: [213.0, 218.0, 223.0], street: [252.0, 252.0, 250.0], kerb: [190.0, 198.0, 208.0], highway: [246.0, 216.0, 142.0], rail: [206.0, 172.0, 104.0],
        track: [222.0, 210.0, 184.0], path: [228.0, 231.0, 234.0], roof: [172.0, 188.0, 208.0], tower: [198.0, 210.0, 226.0], wall: [128.0, 146.0, 172.0],
        side: [106.0, 124.0, 152.0], shade: [70.0, 84.0, 110.0], trail: [235.0, 60.0, 80.0], halo: [255.0, 255.0, 255.0],
    };

    /// Each of them as `to` gives it.
    #[must_use]
    #[allow(dead_code)] // the engine alone turns them
    pub fn map(self, to: impl Fn(Rgb) -> Rgb) -> Self {
        Self {
            sea: to(self.sea), shallows: to(self.shallows), beach: to(self.beach), park: to(self.park), hill: to(self.hill), town: to(self.town), street: to(self.street),
            kerb: to(self.kerb), highway: to(self.highway), rail: to(self.rail), track: to(self.track), path: to(self.path), roof: to(self.roof), tower: to(self.tower),
            wall: to(self.wall), side: to(self.side), shade: to(self.shade), trail: to(self.trail), halo: to(self.halo),
        }
    }

    /// Of a road, and of the line along either side of it.
    fn road(&self, class: u8) -> [Rgb; 2] {
        match class {
            0 | 1 => [self.highway, self.rail],
            2..=STREET => [self.street, self.kerb],
            5 => [self.track, self.track],
            _ => [self.path, self.path],
        }
    }
}

/// A mark too many of which stand there to draw each with its sign.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub at: [f32; 2],
    pub colour: Rgb,
}

/// What is drawn over the land. Lines are in metres and as wide as `bold` pixels are; so is a dot's size.
#[derive(Default)]
pub struct Over<'a> {
    /// The ways driven, each without a break.
    pub trails: Vec<&'a [[f32; 2]]>,
    pub dots: Vec<Dot>,
    /// Pixels of the picture to one of the window's.
    pub density: f32,
}

/// Of each of the classes: the fewest pixels it is wide, and the pixels a metre must take for it to show.
const CLASSES: [(f32, f64); 11] =
    [(1.9, 0.0), (1.7, 0.0), (1.4, 0.0), (1.1, 0.06), (1.0, 0.12), (1.0, 0.1), (1.0, 0.4), (1.0, 0.3), (1.0, 0.3), (1.0, 0.4), (1.0, 0.8)];
/// The last class that is a street and not a path or a yard, and how wide a lane of either is, in metres.
pub const STREET: u8 = 4;
const LANE: f32 = 3.6;
const PATH: f32 = 3.2;

/// A colour made for a dark page as it stands out on the land, which is light: fuller and darker.
pub fn on_land(colour: Rgb) -> Rgb {
    let grey = (colour[0] + colour[1] + colour[2]) / 3.0;
    colour.map(|part| ((grey + (part - grey) * 1.6) / 1.25).clamp(0.0, 255.0))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// One band of the picture, and how much of each of its pixels the shape being drawn covers.
struct Band<'a> {
    pixels: &'a mut [[u8; 4]],
    width: usize,
    top: usize,
    cover: Vec<u8>,
    /// The rows of it that something was drawn on.
    drawn: std::ops::Range<usize>,
}

impl Band<'_> {
    fn rows(&self) -> usize {
        self.pixels.len() / self.width
    }

    /// Covers a line with round ends, `half` pixels to either side.
    fn line(&mut self, a: [f32; 2], b: [f32; 2], half: f32) {
        let out = half + 0.5;
        let (top, rows) = (self.top as f32, self.rows() as f32);
        let (from, to) = (a[1].min(b[1]) - out - top, a[1].max(b[1]) + out - top);
        if to < 0.0 || from >= rows || a[0].max(b[0]) + out < 0.0 || a[0].min(b[0]) - out > self.width as f32 {
            return;
        }
        let (from, to) = (from.max(0.0) as usize, (to.ceil().min(rows)) as usize);
        let along = [b[0] - a[0], b[1] - a[1]];
        let length = along[0] * along[0] + along[1] * along[1];
        for row in from..to {
            let y = top + row as f32 + 0.5;
            // The part of the line that comes near this row.
            let (mut first, mut last) = (0.0f32, 1.0f32);
            if along[1].abs() > 0.001 {
                let [p, q] = [(y - out - a[1]) / along[1], (y + out - a[1]) / along[1]];
                (first, last) = (p.min(q).clamp(0.0, 1.0), p.max(q).clamp(0.0, 1.0));
            }
            let [p, q] = [a[0] + along[0] * first, a[0] + along[0] * last];
            let (left, right) = ((p.min(q) - out).max(0.0) as usize, ((p.max(q) + out).ceil().clamp(0.0, self.width as f32)) as usize);
            for x in left..right {
                let to = [x as f32 + 0.5 - a[0], y - a[1]];
                let t = if length > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
                let away = (to[0] - along[0] * t).hypot(to[1] - along[1] * t);
                let cover = ((out - away).clamp(0.0, 1.0) * 255.0) as u8;
                let cell = &mut self.cover[row * self.width + x];
                *cell = (*cell).max(cover);
            }
        }
        self.drawn = self.drawn.start.min(from)..self.drawn.end.max(to);
    }

    /// Covers what the closed line through `corners` holds. What is covered twice in part adds up, so shapes side by side leave no seam.
    fn shape(&mut self, corners: &[[f32; 2]]) {
        /// Lines looked at in a row of pixels, and what each of them covers.
        const LINES: usize = 4;
        const COVERS: f32 = 256.0 / LINES as f32;
        let (top, rows) = (self.top as f32, self.rows() as f32);
        let (low, high) = corners.iter().fold((f32::MAX, f32::MIN), |(low, high), at| (low.min(at[1]), high.max(at[1])));
        if !(high > top && low < top + rows) {
            return;
        }
        let (from, to) = ((low - top).max(0.0) as usize, (high - top).ceil().min(rows) as usize);
        let mut meets: Vec<f32> = Vec::with_capacity(8);
        for row in from..to {
            let cover = &mut self.cover[row * self.width..][..self.width];
            for line in 0..LINES {
                let y = top + row as f32 + (line as f32 + 0.5) / LINES as f32;
                meets.clear();
                for (i, a) in corners.iter().enumerate() {
                    let b = corners[(i + 1) % corners.len()];
                    if (a[1] > y) != (b[1] > y) {
                        meets.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
                    }
                }
                meets.sort_unstable_by(f32::total_cmp);
                for pair in meets.chunks_exact(2) {
                    let (left, right) = (pair[0].max(0.0), pair[1].min(self.width as f32));
                    if left >= right {
                        continue;
                    }
                    for x in left as usize..(right.ceil() as usize).min(self.width) {
                        let part = right.min(x as f32 + 1.0) - left.max(x as f32);
                        cover[x] = cover[x].saturating_add((part * COVERS) as u8);
                    }
                }
            }
        }
        self.drawn = self.drawn.start.min(from)..self.drawn.end.max(to);
    }

    /// Lays `colour` where the band is covered, and begins anew.
    fn lay(&mut self, colour: Rgb, strength: f32) {
        if self.drawn.is_empty() {
            return;
        }
        let range = self.drawn.start * self.width..self.drawn.end * self.width;
        for (cover, pixel) in self.cover[range.clone()].iter_mut().zip(&mut self.pixels[range]) {
            if *cover > 0 {
                let t = f32::from(std::mem::take(cover)) / 255.0 * strength;
                for (channel, colour) in pixel.iter_mut().zip(colour) {
                    *channel = (f32::from(*channel) * (1.0 - t) + colour * t + 0.5) as u8;
                }
            }
        }
        self.drawn = usize::MAX..0;
    }
}

fn ground(band: &mut Band, land: Option<&Land>, view: &View, colours: &Colours) {
    // A coast as sharp as the picture, and never sharper than the cells let it be.
    let edge = land.map_or(1.0, |land| (land.per_metre[0] / view.scale as f32 * 0.75).clamp(0.05, 0.5));
    let north = view.scale * depth(view.flat);
    let (west, top_most) = (view.x - f64::from(view.width) / 2.0 / view.scale, view.y + f64::from(view.height) / 2.0 / north);
    let (width, top) = (band.width, band.top);
    for (row, line) in band.pixels.chunks_exact_mut(width).enumerate() {
        let y = (top_most - ((top + row) as f64 + 0.5) / north) as f32;
        for (column, pixel) in line.iter_mut().enumerate() {
            let x = (west + (column as f64 + 0.5) / view.scale) as f32;
            let colour = match land.and_then(|land| land.at(x, y)) {
                None => colours.sea,
                Some([part, tone, light, shore, town]) => {
                    let part = part / 255.0;
                    let dry = ((part - 0.5 + edge) / (2.0 * edge)).clamp(0.0, 1.0);
                    let sea = if dry < 1.0 { mix(colours.sea, colours.shallows, (shore / 255.0).powi(2)) } else { colours.sea };
                    if dry > 0.0 {
                        let light = (light / 127.5).clamp(0.86, 1.06);
                        let ground = mix(mix(colours.park, colours.hill, tone / 255.0), colours.town, town / 255.0).map(|v| (v * light).min(255.0));
                        mix(sea, mix(ground, colours.beach, ((0.98 - part) / 0.3).clamp(0.0, 0.75)), dry)
                    } else {
                        sea
                    }
                }
            };
            *pixel = [colour[0] as u8, colour[1] as u8, colour[2] as u8, 255];
        }
    }
}

/// A road as it lies in the picture, half its width there, and how far over the ground its ends are.
#[derive(Clone, Copy)]
struct Stroke {
    from: [f32; 2],
    to: [f32; 2],
    half: f32,
    class: u8,
    lanes: u8,
    tunnel: bool,
    high: [f32; 2],
    /// As of a [`Solid`].
    front: f32,
    /// A pillar holds it up here.
    pillar: bool,
}

impl Stroke {
    fn new(road: &Road, view: &View, density: f32) -> Self {
        let lanes = road.lanes.clamp(1, 12);
        let metres = if road.class <= STREET { LANE * f32::from(lanes) } else { PATH };
        let half = (metres * view.scale as f32).max(CLASSES[road.class as usize].0 * density) / 2.0;
        // About one in so many metres, and the same ones in every picture.
        let post = |at: [f32; 2]| ((at[0] + at[1]) / 45.0).floor();
        Self {
            from: view.pixel(road.from), to: view.pixel(road.to), half, class: road.class, lanes, tunnel: road.tunnel,
            high: road.high.map(|high| high * view.rise()), front: road.from[1].min(road.to[1]) - 5.0, pillar: post(road.from) != post(road.to),
        }
    }

    fn lifted(&self) -> bool {
        self.high[0] > 0.0 || self.high[1] > 0.0
    }

    /// Its ends, `less` pixels below where it is.
    fn ends(&self, less: f32) -> [[f32; 2]; 2] {
        [[self.from[0], self.from[1] - self.high[0] + less], [self.to[0], self.to[1] - self.high[1] + less]]
    }
}

/// Draws roads that lie on the same level: each kind over the lesser ones, with a line along its sides.
fn roads<'a>(band: &mut Band, all: impl Iterator<Item = &'a Stroke> + Clone, view: &View, density: f32, colours: &Colours) {
    let metre = view.scale as f32;
    // A line between two lanes, in metres and the fewest pixels.
    let marked = (0.25 * metre).max(0.5 * density) / 2.0;
    for (least, last) in [(10, 5), (STREET, 2), (1, 0)] {
        for tunnel in [true, false] {
            let those = all.clone().filter(move |road| (last..=least).contains(&road.class) && road.tunnel == tunnel);
            let [_, side] = colours.road(last);
            if last <= STREET && !tunnel {
                for road in those.clone().filter(|road| road.half > 1.2 * density) {
                    let [from, to] = road.ends(0.0);
                    band.line(from, to, road.half + 0.8 * density);
                }
                band.lay(side, 1.0);
            }
            for class in (last..=least).rev() {
                for road in those.clone().filter(|road| road.class == class) {
                    let [from, to] = road.ends(0.0);
                    band.line(from, to, road.half);
                }
                // A path thinner than a pixel is drawn fainter instead.
                let strength = if class <= STREET { 1.0 } else { (PATH * metre / density).clamp(0.35, 1.0) };
                band.lay(colours.road(class)[0], strength * if tunnel { 0.35 } else { 1.0 });
            }
        }
    }
    for road in all.filter(|road| road.class <= 1 && road.half > 5.0 * density && !road.tunnel) {
        let [from, to] = road.ends(0.0);
        let along = [to[0] - from[0], to[1] - from[1]];
        let long = along[0].hypot(along[1]).max(1e-3);
        for lane in 1..road.lanes {
            let off = (f32::from(lane) / f32::from(road.lanes) * 2.0 - 1.0) * road.half;
            let off = [-along[1] / long * off, along[0] / long * off];
            band.line([from[0] + off[0], from[1] + off[1]], [to[0] + off[0], to[1] + off[1]], marked);
        }
    }
    band.lay(colours.street, 0.8);
}

/// What stands up from the ground.
enum Thing<'a> {
    Block(&'a Solid),
    Road(Stroke),
}

impl Thing<'_> {
    fn front(&self) -> f32 {
        match self {
            Thing::Block(solid) => solid.front,
            Thing::Road(road) => road.front,
        }
    }

    /// The first and the last row of the picture that it, or the shadow of it, comes near.
    fn rows(&self, view: &View) -> [f32; 2] {
        match self {
            Thing::Block(solid) => {
                let base = solid.block.corners.iter().map(|at| view.pixel(*at)[1]).fold([f32::MAX, f32::MIN], |[low, high], y| [low.min(y), high.max(y)]);
                [base[0] - solid.block.high * view.rise() - 2.0, base[1] + 0.4 * solid.block.high.min(60.0) * view.scale as f32 + 2.0]
            }
            Thing::Road(road) => {
                let [from, to] = road.ends(0.0);
                [from[1].min(to[1]) - road.half - 4.0, road.from[1].max(road.to[1]) + road.half + 4.0]
            }
        }
    }
}

/// The line around the shadow of a shape whose corners are `base`, thrown by `by`.
fn thrown(base: &[[f32; 2]], by: [f32; 2]) -> Vec<[f32; 2]> {
    let mut all: Vec<[f32; 2]> = base.iter().flat_map(|at| [*at, [at[0] + by[0], at[1] + by[1]]]).collect();
    all.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let half = |points: &mut dyn Iterator<Item = [f32; 2]>| {
        let mut line: Vec<[f32; 2]> = Vec::new();
        for at in points {
            while let [.., a, b] = line[..] && (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]) <= 0.0 {
                line.pop();
            }
            line.push(at);
        }
        line.pop();
        line
    };
    let mut line = half(&mut all.iter().copied());
    line.extend(half(&mut all.iter().rev().copied()));
    line
}

/// A building: its walls that are seen, and its roof.
fn block(band: &mut Band, solid: &Solid, view: &View, density: f32, colours: &Colours) {
    let corners = &solid.block.corners;
    let base: Vec<[f32; 2]> = corners.iter().map(|at| view.pixel(*at)).collect();
    let up = (solid.block.high * view.rise()).max(if view.flat { 0.0 } else { 1.2 * density });
    let roof: Vec<[f32; 2]> = base.iter().map(|at| [at[0], at[1] - up]).collect();
    if !view.flat {
        // The walls are first laid as one, or the ground would show through between them.
        let seen: Vec<(usize, usize, f32)> = (0..corners.len()).filter_map(|i| {
            let next = (i + 1) % corners.len();
            let out = [corners[next][1] - corners[i][1], corners[i][0] - corners[next][0]];
            (out[1] < 0.0).then(|| (i, next, out[0] / out[0].hypot(out[1])))
        }).collect();
        let wall = |i: usize, next: usize| [base[i], base[next], roof[next], roof[i]];
        for &(i, next, _) in &seen { band.shape(&wall(i, next)); }
        band.shape(&roof);
        band.lay(colours.wall, 1.0);
        for &(i, next, east) in &seen {
            band.shape(&wall(i, next));
            band.lay(if east > 0.0 { mix(colours.wall, colours.side, east) } else { mix(colours.wall, colours.roof, -0.35 * east) }, 1.0);
        }
    }
    let colour = mix(colours.roof, colours.tower, (solid.block.high / 90.0).min(1.0));
    band.shape(&roof);
    band.lay(colour, 1.0);
    if (solid.east - solid.west) * view.scale as f32 > 9.0 * density {
        for i in 0..roof.len() { band.line(roof[i], roof[(i + 1) % roof.len()], 0.4 * density); }
        band.lay(mix(colour, colours.wall, 0.5), 0.7);
    }
}

fn things(band: &mut Band, all: &[&Thing], view: &View, density: f32, colours: &Colours) {
    let metre = view.scale as f32;
    if !view.flat {
        // The light comes from the north-west and above.
        for thing in all {
            match thing {
                Thing::Block(solid) if solid.block.high * metre > 2.0 => {
                    let far = solid.block.high.min(60.0) * 0.5 * metre;
                    let base: Vec<[f32; 2]> = solid.block.corners.iter().map(|at| view.pixel(*at)).collect();
                    band.shape(&thrown(&base, [0.55 * far, 0.35 * far]));
                }
                Thing::Road(road) if road.half > density => band.line(road.from, road.to, road.half),
                _ => {}
            }
        }
        band.lay(colours.shade, 0.26);
    }
    let mut drawn = vec![false; all.len()];
    for next in 0..all.len() {
        if drawn[next] {
            continue;
        }
        match all[next] {
            Thing::Block(solid) => block(band, solid, view, density, colours),
            Thing::Road(_) => raised(band, &along(all, next, &mut drawn, view), view, density, colours),
        }
    }
}

/// The raised road at `first` and those after it that no building in between hides: drawn as one, or the sides of each would cross the one
/// before.
fn along<'a>(all: &[&'a Thing], first: usize, drawn: &mut [bool], view: &View) -> Vec<&'a Stroke> {
    /// Things looked at, and buildings that may lie in between.
    const AHEAD: usize = 400;
    const BETWEEN: usize = 48;
    let (mut roads, mut between): (Vec<&Stroke>, Vec<[f32; 4]>) = (Vec::new(), Vec::new());
    for i in first..all.len().min(first + AHEAD) {
        if drawn[i] {
            continue;
        }
        let [top, end] = all[i].rows(view);
        match all[i] {
            Thing::Road(road) => {
                let (west, east) = (road.from[0].min(road.to[0]) - road.half, road.from[0].max(road.to[0]) + road.half);
                if between.iter().all(|other| other[0] > east || other[1] < west || other[2] > end || other[3] < top) {
                    drawn[i] = true;
                    roads.push(road);
                }
            }
            Thing::Block(_) if between.len() == BETWEEN => break,
            Thing::Block(solid) => between.push([view.pixel([solid.west, 0.0])[0], view.pixel([solid.east, 0.0])[0], top, end]),
        }
    }
    roads
}

/// Roads over the ground, with their pillars and the side that is seen from the south.
fn raised(band: &mut Band, all: &[&Stroke], view: &View, density: f32, colours: &Colours) {
    let (metre, those) = (view.scale as f32, all.iter().copied());
    for road in those.clone().filter(|road| road.pillar && road.half > 3.0 * density) {
        band.line(road.from, road.ends(0.0)[0], (1.1 * metre).max(0.8 * density));
    }
    band.lay(colours.kerb, 1.0);
    for road in those.clone().filter(|road| road.half > 1.2 * density) {
        let [from, to] = road.ends((1.4 * metre).max(density));
        band.line(from, to, road.half + 0.8 * density);
    }
    band.lay(mix(colours.rail, colours.shade, 0.3), 1.0);
    roads(band, those, view, density, colours);
}

fn over(band: &mut Band, over: &Over, view: &View, colours: &Colours) {
    let near = [view.width, view.height].map(|side| side as f32 + 64.0);
    for (half, colour, strength) in [(4.0, colours.halo, 0.55), (2.2, colours.trail, 1.0)] {
        for trail in &over.trails {
            let mut last: Option<[f32; 2]> = None;
            for &at in *trail {
                let at = view.pixel(at);
                match last {
                    // Points that fall on one another are one.
                    Some(from) if (at[0] - from[0]).hypot(at[1] - from[1]) < 0.7 * over.density => continue,
                    Some(from) => band.line(from, at, half * over.density),
                    None => {}
                }
                last = Some(at);
            }
        }
        band.lay(colour, strength);
    }
    for dot in &over.dots {
        let at = view.pixel(dot.at);
        if at[0] > -64.0 && at[1] > -64.0 && at[0] < near[0] && at[1] < near[1] {
            band.line(at, at, 5.0 * over.density);
            band.lay(colours.halo, 0.9);
            band.line(at, at, 3.6 * over.density);
            band.lay(dot.colour, 1.0);
        }
    }
}

/// The map at `view` as opaque RGBA, with `threads` at work on it. The roads are as [`lift`] leaves them.
pub fn picture(land: Option<&Land>, net: &[Road], view: &View, colours: &Colours, on_top: &Over, threads: usize, pixels: &mut [[u8; 4]]) {
    let width = view.width as usize;
    if width == 0 || pixels.len() != width * view.height as usize {
        return;
    }
    let density = on_top.density.max(0.1);
    let metre = view.scale as f32;
    let reach = 24.0 * metre + 8.0;
    let inside = |a: f32, b: f32, side: u32| a.max(b) >= -reach && a.min(b) <= side as f32 + reach;
    let (high, near): (Vec<_>, Vec<_>) = net.iter()
        .filter(|road| view.scale >= CLASSES[road.class as usize].1 * f64::from(density))
        .map(|road| Stroke::new(road, view, density))
        .filter(|road| {
            let [from, to] = road.ends(0.0);
            inside(from[0], to[0], view.width) && inside(from[1].min(road.from[1]), to[1].max(road.to[1]), view.height)
        })
        .partition(Stroke::lifted);
    // A house smaller than a pixel would only make the picture grey.
    let solids = land.map_or(&[][..], |land| &land.solids).iter()
        .filter(|solid| (solid.east - solid.west) * metre > 1.5 * density || solid.block.high * view.rise() > 4.0 * density)
        .filter(|solid| inside(view.pixel([solid.west, 0.0])[0], view.pixel([solid.east, 0.0])[0], view.width));
    let mut standing: Vec<([f32; 2], Thing)> = solids.map(Thing::Block).chain(high.into_iter().map(Thing::Road))
        .map(|thing| (thing.rows(view), thing))
        .filter(|(rows, _)| rows[1] >= 0.0 && rows[0] <= view.height as f32)
        .collect();
    standing.sort_by(|a, b| b.1.front().total_cmp(&a.1.front()));
    let rows = (view.height as usize).div_ceil(threads.max(1) * 4).max(16);
    let bands = std::sync::Mutex::new(pixels.chunks_mut(rows * width).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| loop {
                let Some((i, pixels)) = bands.lock().unwrap_or_else(|e| e.into_inner()).next() else { return };
                let mut band = Band { cover: vec![0; pixels.len()], pixels, width, top: i * rows, drawn: usize::MAX..0 };
                let (top, end) = (band.top as f32, (band.top + band.rows()) as f32);
                let here: Vec<_> = near.iter().copied()
                    .filter(|road| road.from[1].max(road.to[1]) >= top - reach && road.from[1].min(road.to[1]) <= end + reach).collect();
                let stand: Vec<&Thing> = standing.iter().filter(|(rows, _)| rows[1] >= top && rows[0] <= end).map(|(_, thing)| thing).collect();
                ground(&mut band, land, view, colours);
                roads(&mut band, here.iter(), view, density, colours);
                things(&mut band, &stand, view, density, colours);
                over(&mut band, on_top, view, colours);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOURS: Colours = Colours {
        sea: [10.0; 3], shallows: [20.0; 3], beach: [80.0; 3], park: [60.0; 3], hill: [100.0; 3], town: [120.0; 3], street: [200.0; 3], kerb: [30.0; 3],
        highway: [200.0; 3], rail: [30.0; 3], track: [90.0; 3], path: [90.0; 3], roof: [0.0, 0.0, 200.0], tower: [0.0, 0.0, 200.0], wall: [0.0, 100.0, 0.0],
        side: [0.0, 50.0, 0.0], shade: [0.0; 3], trail: [255.0, 0.0, 0.0], halo: [0.0; 3],
    };

    /// An island of 1,000 m a side in the middle of a sea of 2,560.
    fn island() -> Heights {
        let side = 256;
        let cells = (0..side * side).map(|i| if (78..178).contains(&(i % side)) && (78..178).contains(&(i / side)) { 60 } else { 23 }).collect();
        Heights { width: side, height: side, bounds: [-1280.0, -1280.0, 1280.0, 1280.0], step: 2.0, lowest: -50.0, sea: 23, cells }
    }

    fn made(blocks: Vec<Block>) -> Land {
        let island = island();
        let land = island.cells.iter().map(|&cell| cell > island.sea).collect();
        Land::new(&island, Town { land, blocks }, &[], &[])
    }

    fn drawn(view: View, net: &[Road], top: &Over, threads: usize) -> Vec<[u8; 4]> {
        let mut pixels = vec![[0; 4]; (view.width * view.height) as usize];
        picture(Some(&made(Vec::new())), net, &view, &COLOURS, top, threads, &mut pixels);
        pixels
    }

    fn view(scale: f64) -> View {
        View { x: 0.0, y: 0.0, scale, width: 200, height: 100, flat: false }
    }

    fn at(pixels: &[[u8; 4]], view: &View, x: f32, y: f32) -> [u8; 4] {
        let [x, y] = view.pixel([x, y]);
        pixels[y as usize * view.width as usize + x as usize]
    }

    #[test]
    fn north_is_up_and_east_is_right() {
        let view = View { x: 500.0, y: 480.0, ..view(0.5) };
        let pixels = drawn(view, &[], &Over::default(), 1);
        assert!(at(&pixels, &view, 420.0, 420.0)[0] > 50, "the island's corner");
        for (x, y) in [(600.0, 420.0), (420.0, 560.0), (600.0, 560.0)] {
            assert!(at(&pixels, &view, x, y)[0] < 25, "the sea at {x} {y}");
        }
        assert!(pixels.iter().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn a_road_lies_where_it_runs_and_a_trail_over_it() {
        let road = Road { from: [-400.0, 0.0], to: [400.0, 0.0], class: 0, lanes: 5, ..Road::default() };
        let view = view(0.5);
        let way = [[0.0, -80.0], [0.0, 80.0]];
        let pixels = drawn(view, &[road], &Over { trails: vec![&way], density: 1.0, ..Over::default() }, 2);
        assert!(at(&pixels, &view, 100.0, 0.5)[0] > 190);
        assert!(at(&pixels, &view, 100.0, 60.0)[0] < 130);
        let [red, green, ..] = at(&pixels, &view, 0.5, 0.5);
        assert!(red > 250 && green < 5, "{red} {green}");
    }

    #[test]
    fn a_lake_is_as_dark_as_the_sea_but_not_what_a_boat_passes_under() {
        let mut heights = island();
        // A lake at 30 m in the land, which lies at 70 m, and a bridge over the sea.
        for y in 110..130 { for x in 110..150 { heights.cells[y * 256 + x] = 40; } }
        for x in 0..78 { heights.cells[128 * 256 + x] = 40; }
        let place = |x: usize, y: usize, z: f32| [-1280.0 + 10.0 * x as f32 + 5.0, -1280.0 + 10.0 * y as f32 + 5.0, z];
        let town = Town { land: heights.cells.iter().map(|&cell| cell > 23).collect(), blocks: Vec::new() };
        let land = Land::new(&heights, town, &[], &[place(120, 120, 29.0), place(20, 128, 0.3), [9e9, 0.0, 0.0]]);
        let part = |x: usize, y: usize| land.cells[y * 256 + x][0];
        assert_eq!([part(130, 120), part(112, 112), part(130, 140)], [0, 0, 255]);
        assert!(part(20, 128) > 100);
    }

    /// A square tower around a place, `half` metres to each side.
    fn tower(x: f32, y: f32, half: f32, high: f32) -> Block {
        Block { corners: vec![[x - half, y - half], [x + half, y - half], [x + half, y + half], [x - half, y + half]], high }
    }

    #[test]
    fn a_building_stands_up_from_the_ground_and_not_from_right_above() {
        let land = made(vec![tower(0.0, 0.0, 20.0, 60.0)]);
        let look = |flat: bool| {
            let view = View { flat, ..view(1.0) };
            let mut pixels = vec![[0; 4]; 200 * 100];
            picture(Some(&land), &[], &view, &COLOURS, &Over { density: 1.0, ..Over::default() }, 2, &mut pixels);
            move |x: usize, y: usize| pixels[y * 200 + x]
        };
        let leaning = look(false);
        // 40 m deep are 30 rows, and 60 m high are 40: the wall from row 65 up to 25, the roof from there out of the picture.
        assert_eq!([leaning(100, 60), leaning(100, 27)], [[0, 100, 0, 255]; 2]);
        assert_eq!(leaning(100, 15), [0, 0, 200, 255]);
        let (bare, shaded) = (leaning(60, 50), leaning(125, 62));
        assert!(bare[0] > 50 && shaded[0] < bare[0] - 8, "{bare:?} {shaded:?}");
        let flat = look(true);
        assert_eq!([flat(100, 50), flat(100, 32), flat(100, 68)], [[0, 0, 200, 255]; 3]);
        assert!(flat(100, 75)[0] > 50 && flat(125, 62)[0] > 50);
    }

    #[test]
    fn a_tower_is_drawn_behind_its_foot_and_before_what_lies_farther_south() {
        let order = in_order(vec![tower(0.0, 0.0, 40.0, 10.0), tower(5.0, 10.0, 10.0, 90.0), tower(0.0, 70.0, 15.0, 20.0), tower(0.0, -90.0, 15.0, 30.0)]);
        assert_eq!(order.iter().map(|solid| solid.block.high).collect::<Vec<_>>(), [20.0, 10.0, 90.0, 30.0]);
    }

    #[test]
    fn only_what_stands_clear_of_the_ground_is_lifted() {
        let high = |high: f32, tunnel: bool| {
            let mut road = [Road { from: [0.0, 0.0], to: [900.0, 900.0], high: [high; 2], tunnel, ..Road::default() }];
            lift(&mut road, &island());
            road[0].high
        };
        // The island lies at 70 m, the sea around it at nothing.
        assert_eq!([high(71.0, false), high(90.0, false), high(90.0, true), high(3.0, false)], [[0.0, 71.0], [20.0, 90.0], [0.0; 2], [0.0; 2]]);
    }

    #[test]
    fn a_small_road_shows_only_from_near() {
        let road = Road { from: [-400.0, 0.0], to: [400.0, 0.0], class: 9, lanes: 0, ..Road::default() };
        let top = Over { density: 1.0, ..Over::default() };
        for (scale, shown) in [(0.05, false), (1.0, true)] {
            let view = view(scale);
            assert_eq!(drawn(view, &[road], &top, 1) != drawn(view, &[], &top, 1), shown, "{scale}");
        }
    }

    #[test]
    fn the_number_of_threads_leaves_no_trace() {
        let net: Vec<Road> = (0..40).map(|i| Road { from: [-500.0 + 25.0 * i as f32, -500.0], to: [500.0, -500.0 + 25.0 * i as f32], class: i % 11, lanes: i % 5, tunnel: i % 7 == 0, high: [if i % 4 == 0 { 30.0 } else { 0.0 }; 2] }).collect();
        let top = Over { dots: vec![Dot { at: [10.0, 20.0], colour: [0.0, 200.0, 0.0] }], density: 1.25, ..Over::default() };
        let land = made((0..30).map(|i| tower(-400.0 + 27.0 * i as f32, 380.0 - 26.0 * i as f32, 8.0 + i as f32, 5.0 * i as f32)).collect());
        let drawn = |threads| {
            let mut pixels = vec![[0; 4]; 200 * 100];
            picture(Some(&land), &net, &view(0.3), &COLOURS, &top, threads, &mut pixels);
            pixels
        };
        let one = drawn(1);
        assert!(one == drawn(7));
        assert!(one.iter().any(|pixel| pixel[1] > 190 && pixel[0] < 20), "the dot");
    }

    #[test]
    fn nothing_is_drawn_into_a_picture_of_another_size() {
        let mut pixels = vec![[1; 4]; 10];
        picture(None, &[], &view(1.0), &COLOURS, &Over::default(), 3, &mut pixels);
        assert_eq!(pixels, [[1; 4]; 10]);
    }
}
