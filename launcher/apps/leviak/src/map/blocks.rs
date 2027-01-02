//! The buildings of the title's world. It keeps two maps of heights: one of the ground alone, one of whatever stands highest at a place. What
//! the second has over the first is a house, a tower, a bridge or a road on pillars. Here the houses and towers become blocks with straight
//! sides, as the title's own map shows them, and the coast is told from a low town, which both maps take for sea.

use super::draw::spread;
use super::files::{Heights, Net, Road};

/// What stands out from the ground by fewer steps of the map than this is a house only where it is small.
const STANDS: i32 = 2;
/// The most cells a house of one step has; over more of them it is a slope.
const HOUSE: usize = 7;
/// A road that lies as high as the upper map says, give or take so many steps, is what that map saw there.
const ROAD_IS_IT: f32 = 2.2;
/// A street lower than this, in metres, runs on ground that the maps take for sea.
const LOW_STREET: f32 = 2.4;
/// The most cells of water that land closes in and no boat goes on: they are a low yard, not a lake.
const YARD: usize = 260;
/// The side of the squares in which the way the streets run is looked up, in metres.
const SQUARE: f32 = 80.0;

/// A building: its corners in metres, the other way round than a clock goes, and how high it stands over the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub corners: Vec<[f32; 2]>,
    pub high: f32,
}

/// What the two maps of heights say together.
pub struct Town {
    /// Of each cell, whether it is land.
    pub land: Vec<bool>,
    pub blocks: Vec<Block>,
}

/// The maps' cells: how many there are and where they lie.
struct Grid {
    width: usize,
    height: usize,
    west: f32,
    south: f32,
    cell: [f32; 2],
}

impl Grid {
    fn at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let (column, row) = ((x - self.west) / self.cell[0], (y - self.south) / self.cell[1]);
        (column >= 0.0 && row >= 0.0 && column < self.width as f32 && row < self.height as f32).then(|| (column as usize, row as usize))
    }

    /// The cells up to `reach` away from one, a square of them.
    fn around(&self, (column, row): (usize, usize), reach: usize) -> impl Iterator<Item = usize> + use<> {
        let (width, columns) = (self.width, column.saturating_sub(reach)..(column + reach + 1).min(self.width));
        (row.saturating_sub(reach)..(row + reach + 1).min(self.height)).flat_map(move |row| columns.clone().map(move |column| row * width + column))
    }

    /// The cells beside one.
    fn beside(&self, cell: usize) -> impl Iterator<Item = usize> + use<> {
        let (width, cells, column) = (self.width, self.width * self.height, cell % self.width);
        [(column > 0).then(|| cell - 1), (column + 1 < width).then(|| cell + 1), cell.checked_sub(width), Some(cell + width).filter(|&c| c < cells)]
            .into_iter().flatten()
    }

    /// The cells under a road, and how high it is over each, from one end to the other.
    fn under(&self, road: &Road) -> impl Iterator<Item = ((usize, usize), f32)> {
        let along = [road.to[0] - road.from[0], road.to[1] - road.from[1]];
        let steps = (along[0].hypot(along[1]) / 5.0).clamp(1.0, 4000.0) as usize;
        (0..=steps).filter_map(move |i| {
            let t = i as f32 / steps as f32;
            let at = self.at(road.from[0] + along[0] * t, road.from[1] + along[1] * t)?;
            Some((at, road.high[0] + (road.high[1] - road.high[0]) * t))
        })
    }
}

/// How much of what lies `reach` around each cell is `set`.
fn share(set: impl Iterator<Item = bool>, width: usize, reach: usize) -> Vec<f32> {
    let mut out: Vec<f32> = set.map(|set| if set { 1.0 } else { 0.0 }).collect();
    spread(&mut out, width, reach);
    out
}

/// The region of `of` that `start` is in, by the cells beside one another.
fn region(grid: &Grid, start: usize, seen: &mut [bool], of: impl Fn(usize) -> bool) -> Vec<usize> {
    seen[start] = true;
    let mut cells = vec![start];
    let mut next = 0;
    while let Some(&cell) = cells.get(next) {
        next += 1;
        for side in grid.beside(cell) {
            if !seen[side] && of(side) {
                seen[side] = true;
                cells.push(side);
            }
        }
    }
    cells
}

/// A set of regions that grow together: each points at the one it went into.
struct Joined {
    into: Vec<usize>,
    size: Vec<usize>,
}

impl Joined {
    fn whole(&mut self, mut i: usize) -> usize {
        while self.into[i] != i {
            self.into[i] = self.into[self.into[i]];
            i = self.into[i];
        }
        i
    }
}

/// Which way the streets run near a place, as an angle.
struct Ways {
    squares: std::collections::HashMap<(i32, i32), Vec<[f32; 3]>>,
}

impl Ways {
    fn new(roads: &[Road]) -> Self {
        let mut squares: std::collections::HashMap<(i32, i32), Vec<[f32; 3]>> = std::collections::HashMap::new();
        for road in roads.iter().filter(|road| road.class <= super::draw::STREET && !road.tunnel) {
            let along = [road.to[0] - road.from[0], road.to[1] - road.from[1]];
            let long = along[0].hypot(along[1]);
            if !(8.0..1e5).contains(&long) {
                continue;
            }
            let steps = (long / 40.0).max(1.0) as usize;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let at = [road.from[0] + along[0] * t, road.from[1] + along[1] * t];
                squares.entry(square(at)).or_default().push([at[0], at[1], along[1].atan2(along[0])]);
            }
        }
        Self { squares }
    }

    fn near(&self, at: [f32; 2]) -> f32 {
        let (x, y) = square(at);
        (-1..=1).flat_map(|i| (-1..=1).map(move |j| (x + i, y + j))).filter_map(|key| self.squares.get(&key)).flatten()
            .min_by(|a, b| (a[0] - at[0]).hypot(a[1] - at[1]).total_cmp(&(b[0] - at[0]).hypot(b[1] - at[1])))
            .map_or(0.0, |way| way[2])
    }
}

fn square(at: [f32; 2]) -> (i32, i32) {
    ((at[0] / SQUARE).floor() as i32, (at[1] / SQUARE).floor() as i32)
}

/// The line around a region, by the corners of its cells, the region to its left. What it closes in is not told.
fn outline(cells: &[usize], width: usize) -> Vec<[f32; 2]> {
    let set: std::collections::HashSet<(i32, i32)> = cells.iter().map(|cell| ((cell % width) as i32, (cell / width) as i32)).collect();
    let &(x, y) = set.iter().min_by_key(|(x, y)| (*y, *x)).expect("a region has cells");
    let (start, mut at, mut way) = ((x, y), (x, y), 0);
    let mut line = vec![[x as f32, y as f32]];
    // East, north, west, south; and the cells ahead to the left and to the right of each.
    const STEPS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    const AHEAD: [[(i32, i32); 2]; 4] = [[(0, 0), (0, -1)], [(-1, 0), (0, 0)], [(-1, -1), (-1, 0)], [(0, -1), (-1, -1)]];
    for _ in 0..4 * cells.len() + 4 {
        at = (at.0 + STEPS[way].0, at.1 + STEPS[way].1);
        let there = |side: usize| set.contains(&(at.0 + AHEAD[way][side].0, at.1 + AHEAD[way][side].1));
        let turned = if !there(0) { (way + 1) % 4 } else if there(1) { (way + 3) % 4 } else { way };
        if at == start && turned == 0 {
            break;
        }
        if turned != way {
            line.push([at.0 as f32, at.1 as f32]);
        }
        way = turned;
    }
    line
}

/// The closed line, all of whose corners are square, without the steps and the nooks smaller than `least`.
fn squarer(mut line: Vec<[f32; 2]>, least: f32) -> Vec<[f32; 2]> {
    /// A wing so much longer than it is wide stays all the same, in `least`s.
    const WING: f32 = 2.0;
    let mut kept = 0.0;
    while line.len() > 4 {
        let n = line.len();
        let long = |i: usize| (line[(i + 1) % n][0] - line[i % n][0]).abs() + (line[(i + 1) % n][1] - line[i % n][1]).abs();
        let Some(i) = (0..n).filter(|&i| long(i) < least && long(i) >= kept).min_by(|&a, &b| long(a).total_cmp(&long(b))) else { break };
        let (before, to, after) = ((i + n - 1) % n, (i + 1) % n, (i + 2) % n);
        // The sides before and after it run along this axis.
        let axis = usize::from((line[i][1] - line[before][1]).abs() > (line[i][0] - line[before][0]).abs());
        let (one, other) = (line[i][axis] - line[before][axis], line[after][axis] - line[to][axis]);
        let gone = if one * other >= 0.0 {
            // A step: the shorter side moves to the line of the longer.
            if one.abs() >= other.abs() { line[after][1 - axis] = line[i][1 - axis]; } else { line[before][1 - axis] = line[to][1 - axis]; }
            [i, to]
        } else if one.abs().min(other.abs()) > WING * least {
            kept = long(i) + 1e-3;
            continue;
        } else if one.abs() <= other.abs() {
            line[to][axis] = line[before][axis];
            [before, i]
        } else {
            line[i][axis] = line[after][axis];
            [to, after]
        };
        let mut at = 0;
        line.retain(|_| { at += 1; !gone.contains(&(at - 1)) });
        kept = 0.0;
    }
    line
}

/// The outline of a region as squares that lie along `angle` around `middle` see it, in metres from there along and across.
fn aligned(middles: &[[f32; 2]], cells: &[usize], grid: &Grid, middle: [f32; 2], angle: f32, edge: [f32; 4], side: f32) -> Vec<[f32; 2]> {
    /// Places looked at in each square, a side.
    const LOOKS: usize = 3;
    let set: std::collections::HashSet<usize> = cells.iter().copied().collect();
    let (sin, cos) = angle.sin_cos();
    let from = [edge[0] - side, edge[2] - side];
    let (wide, deep) = (((edge[1] - edge[0]) / side) as usize + 3, ((edge[3] - edge[2]) / side) as usize + 3);
    let seen = |square: usize| {
        let hit = |look: usize| {
            let at = |n: usize, i: usize| from[i] + (n as f32 + ([look % LOOKS, look / LOOKS][i] as f32 + 0.5) / LOOKS as f32) * side;
            let (u, v) = (at(square % wide, 0), at(square / wide, 1));
            grid.at(middle[0] + u * cos - v * sin, middle[1] + u * sin + v * cos).is_some_and(|(column, row)| set.contains(&(row * grid.width + column)))
        };
        2 * (0..LOOKS * LOOKS).filter(|&look| hit(look)).count() > LOOKS * LOOKS
    };
    let squares: Vec<bool> = (0..wide * deep).map(seen).collect();
    let own = Grid { width: wide, height: deep, west: 0.0, south: 0.0, cell: [1.0; 2] };
    let mut done = vec![false; squares.len()];
    let mut most = Vec::new();
    for start in 0..squares.len() {
        if squares[start] && !done[start] {
            let whole = region(&own, start, &mut done, |square| squares[square]);
            if whole.len() > most.len() { most = whole; }
        }
    }
    if most.len() * 2 < middles.len() {
        return Vec::new();
    }
    squarer(outline(&most, wide), 1.6).into_iter().map(|[x, y]| [from[0] + x * side, from[1] + y * side]).collect()
}

/// The shape of a building out of its cells: a box that lies as the street does where it fills one, else its outline with square corners.
fn shape(grid: &Grid, cells: &[usize], ways: &Ways) -> Vec<[f32; 2]> {
    /// How much of the box around a region its cells must fill, and how much of a cell the upper map adds to all sides of what it saw.
    const FILLS: f32 = 0.74;
    const SWOLLEN: f32 = 0.86;
    let side = (grid.cell[0] * grid.cell[1]).sqrt();
    let middles: Vec<[f32; 2]> = cells.iter().map(|cell| {
        [grid.west + ((cell % grid.width) as f32 + 0.5) * grid.cell[0], grid.south + ((cell / grid.width) as f32 + 0.5) * grid.cell[1]]
    }).collect();
    let middle = middles.iter().fold([0.0; 2], |sum, at| [sum[0] + at[0], sum[1] + at[1]]).map(|sum: f32| sum / middles.len() as f32);
    // Around the middle, so that the numbers stay small.
    let turned = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        let mut edge = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for at in &middles {
            let at = [at[0] - middle[0], at[1] - middle[1]];
            let (u, v) = (at[0] * cos + at[1] * sin, at[1] * cos - at[0] * sin);
            edge = [edge[0].min(u), edge[1].max(u), edge[2].min(v), edge[3].max(v)];
        }
        (edge, (edge[1] - edge[0] + 0.8 * side) * (edge[3] - edge[2] + 0.8 * side))
    };
    let (area, street) = (cells.len() as f32 * side * side, ways.near(middle));
    let mut angle = street;
    if cells.len() >= 6 {
        let best = (0..30).map(|i| (3.0 * i as f32).to_radians()).min_by(|a, b| turned(*a).1.total_cmp(&turned(*b).1)).unwrap_or(0.0);
        if turned(street).1 > 1.12 * turned(best).1 {
            angle = best;
        }
        let (edge, covers) = turned(angle);
        if area / covers <= FILLS {
            let line = aligned(&middles, cells, grid, middle, angle, edge, side);
            if line.len() > 4 {
                let (sin, cos) = angle.sin_cos();
                return line.into_iter().map(|[u, v]| [middle[0] + u * cos - v * sin, middle[1] + u * sin + v * cos]).collect();
            }
        }
    }
    let (edge, covers) = turned(angle);
    let shrunk = (area * SWOLLEN / covers).min(1.0).sqrt() / 2.0;
    let (wide, deep) = ((edge[1] - edge[0] + 0.8 * side) * shrunk, (edge[3] - edge[2] + 0.8 * side) * shrunk);
    let (sin, cos) = angle.sin_cos();
    let (u, v) = ((edge[0] + edge[1]) / 2.0, (edge[2] + edge[3]) / 2.0);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| {
        let (u, v) = (u + a * wide, v + b * deep);
        [middle[0] + u * cos - v * sin, middle[1] + u * sin + v * cos]
    }).to_vec()
}

impl Town {
    /// `ground` and `top` have the same cells, or there are no blocks.
    pub fn new(ground: &Heights, top: &Heights, net: &Net) -> Self {
        let (width, height) = (top.width, top.height);
        let [west, south, east, north] = top.bounds;
        let grid = Grid { width, height, west, south, cell: [(east - west) / width as f32, (north - south) / height as f32] };
        let mut land: Vec<bool> = top.cells.iter().map(|&cell| cell > top.sea).collect();
        if (ground.width, ground.height, ground.bounds) != (width, height, top.bounds) {
            return Self { land, blocks: Vec::new() };
        }
        let over: Vec<i32> = top.cells.iter().zip(&ground.cells).map(|(&top, &ground)| i32::from(top) - i32::from(ground)).collect();

        // What of it is a road.
        let (mut road, mut street, mut wide) = (vec![false; land.len()], vec![false; land.len()], vec![false; land.len()]);
        for piece in net.roads.iter().filter(|road| !road.tunnel && road.class <= super::draw::STREET) {
            for (at, high) in grid.under(piece) {
                let high = (high - top.lowest) / top.step;
                let here = at.1 * width + at.0;
                street[here] |= f32::from(top.cells[here]) - high < 5.0;
                for cell in grid.around(at, if piece.class <= 1 { 2 } else { 1 }) {
                    if (f32::from(top.cells[cell]) - high).abs() <= ROAD_IS_IT {
                        road[cell] = true;
                        wide[cell] |= piece.class <= 1 || high - f32::from(ground.cells[cell]) > 2.0;
                    }
                }
            }
        }
        sort_out_the_coast(&grid, ground, &over, &road, net, &mut land);

        let small = |cell: usize| over[cell] == 1 && !road[cell] && !street[cell] && land[cell] && top.cells[cell] > top.sea;
        let stands: Vec<bool> = (0..land.len()).map(|cell| over[cell] >= STANDS && !road[cell] || small(cell)).collect();

        // From the highest down: what lies beside it and about as high belongs to it.
        let mut order: Vec<usize> = (0..land.len()).filter(|&cell| stands[cell]).collect();
        order.sort_by_key(|&cell| std::cmp::Reverse(top.cells[cell]));
        let (mut seen, mut of, mut regions) = (vec![false; land.len()], vec![u32::MAX; land.len()], Vec::new());
        for cell in order {
            if seen[cell] {
                continue;
            }
            let (high, rises) = (i32::from(top.cells[cell]), over[cell]);
            let allowed = (rises as f32 * 0.08).max(2.0);
            let cells = region(&grid, cell, &mut seen, |side| stands[side] && (i32::from(top.cells[side]) - high).abs() as f32 <= allowed);
            for &cell in &cells { of[cell] = regions.len() as u32; }
            regions.push(cells);
        }
        // The crumbs at the edge of something larger are part of it.
        let mut joined = Joined { into: (0..regions.len()).collect(), size: regions.iter().map(Vec::len).collect() };
        for most in 1..=4 {
            for (i, cells) in regions.iter().enumerate() {
                let own = joined.whole(i);
                if joined.size[own] > most {
                    continue;
                }
                let mut best: Option<(usize, usize)> = None;
                for side in cells.iter().flat_map(|&cell| grid.beside(cell)).filter(|&side| of[side] != u32::MAX) {
                    let other = joined.whole(of[side] as usize);
                    if other != own && joined.size[other] >= joined.size[own] {
                        best = best.max(Some((joined.size[other], other)));
                    }
                }
                if let Some((_, other)) = best {
                    joined.into[own] = other;
                    joined.size[other] += joined.size[own];
                }
            }
        }
        let mut whole: Vec<Vec<usize>> = vec![Vec::new(); regions.len()];
        for (i, cells) in regions.iter().enumerate() {
            whole[joined.whole(i)].extend(cells);
        }

        let (ways, beside_wide) = (Ways::new(&net.roads), share(wide.iter().copied(), width, 2));
        let blocks = whole.iter().filter(|cells| !cells.is_empty()).filter_map(|cells| {
            let house = cells.iter().all(|&cell| over[cell] == 1);
            // Signs and lamps over a motorway are no houses either, nor is the edge of a quay.
            let quay = || cells.len() <= 2 && cells.iter().all(|&cell| over[cell] <= STANDS + 1 && grid.around((cell % width, cell / width), 1).any(|near| !land[near]));
            if house && cells.len() > HOUSE || quay() || cells.len() <= 3 && cells.iter().any(|&cell| beside_wide[cell] > 0.12) {
                return None;
            }
            let mut tops: Vec<u8> = cells.iter().map(|&cell| top.cells[cell]).collect();
            let mut grounds: Vec<u8> = cells.iter().map(|&cell| ground.cells[cell]).collect();
            tops.sort_unstable();
            grounds.sort_unstable();
            let high = (f32::from(tops[(tops.len() - 1) * 3 / 5]) - f32::from(grounds[grounds.len() / 2])) * top.step;
            let corners = shape(&grid, cells, &ways);
            (high > 0.0 && corners.len() > 2).then_some(Block { corners, high })
        }).collect();
        Self { land, blocks }
    }
}

/// The upper map takes bridges for land, and both take what lies lower than their first step for sea, which is most of a town by the shore.
fn sort_out_the_coast(grid: &Grid, ground: &Heights, over: &[i32], road: &[bool], net: &Net, land: &mut [bool]) {
    let width = grid.width;
    let span: Vec<bool> = (0..land.len()).map(|cell| road[cell] && over[cell] >= STANDS && ground.cells[cell] <= ground.sea).collect();
    let dry = share(land.iter().zip(&span).map(|(&land, &span)| land && !span), width, 4);
    let known = share(span.iter().map(|&span| !span), width, 4);
    for cell in (0..land.len()).filter(|&cell| span[cell]) {
        land[cell] = dry[cell] > 0.55 * known[cell].max(1e-3);
    }
    let mut boats = vec![false; land.len()];
    for &[x, y, _] in &net.waters {
        if let Some(at) = grid.at(x, y) {
            for cell in grid.around(at, 1) { boats[cell] = true; }
        }
    }
    // Where streets run low there is a town, and what they close in is its yards.
    for piece in net.roads.iter().filter(|road| !road.tunnel && road.class < 10 && road.high[0].max(road.high[1]) <= LOW_STREET) {
        let reach = usize::from(piece.class <= super::draw::STREET);
        for (at, _) in grid.under(piece) {
            for cell in grid.around(at, reach).filter(|&cell| !boats[cell]) { land[cell] = true; }
        }
    }
    let mut seen = land.to_vec();
    for start in 0..land.len() {
        if seen[start] {
            continue;
        }
        let cells = region(grid, start, &mut seen, |_| true);
        if cells.len() < YARD && !cells.iter().any(|&cell| boats[cell]) {
            for cell in cells { land[cell] = true; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 96;

    /// Two maps of 96 cells of 10 m a side: sea in the west, land at 10 m from the 20th column on, and what `over` adds to the upper one.
    fn maps(over: impl Fn(usize, usize) -> u8) -> (Heights, Heights) {
        let map = |with: bool| {
            let cell = |x: usize, y: usize| (if x < 20 { 23 } else { 30 }) + if with { over(x, y) } else { 0 };
            let cells = (0..SIDE * SIDE).map(|i| cell(i % SIDE, i / SIDE)).collect();
            Heights { width: SIDE, height: SIDE, bounds: [0.0, 0.0, 960.0, 960.0], step: 2.0, lowest: -46.0, sea: 23, cells }
        };
        (map(false), map(true))
    }

    fn road(from: [f32; 2], to: [f32; 2], class: u8, high: [f32; 2]) -> Road {
        Road { from, to, class, lanes: 2, high, ..Road::default() }
    }

    fn area(corners: &[[f32; 2]]) -> f32 {
        (0..corners.len()).map(|i| (corners[i], corners[(i + 1) % corners.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() / 2.0
    }

    #[test]
    fn a_house_is_a_box_as_high_as_it_stands_out() {
        let (ground, top) = maps(|x, y| if (40..46).contains(&x) && (50..54).contains(&y) { 12 } else { 0 });
        let town = Town::new(&ground, &top, &Net::default());
        let [house] = &town.blocks[..] else { panic!("{:?}", town.blocks) };
        assert_eq!((house.high, house.corners.len()), (24.0, 4));
        let size = area(&house.corners);
        assert!((1500.0..2500.0).contains(&size), "{size}: as the cells are, and the right way round");
        let middle = house.corners.iter().fold([0.0; 2], |sum, at| [sum[0] + at[0] / 4.0, sum[1] + at[1] / 4.0]);
        assert!((middle[0] - 430.0).abs() < 1.0 && (middle[1] - 520.0).abs() < 1.0, "{middle:?}");
    }

    #[test]
    fn a_tower_stands_on_its_broad_foot_and_an_angle_keeps_its_shape() {
        let (ground, top) = maps(|x, y| match (x, y) {
            (45..48, 45..48) => 60,
            (40..52, 40..52) => 6,
            (60..80, 20..26) | (60..66, 20..40) => 9,
            _ => 0,
        });
        let mut blocks = Town::new(&ground, &top, &Net::default()).blocks;
        blocks.sort_by(|a, b| a.high.total_cmp(&b.high));
        assert_eq!(blocks.iter().map(|block| block.high).collect::<Vec<_>>(), [12.0, 18.0, 120.0]);
        assert_eq!(blocks[1].corners.len(), 6, "an L: {:?}", blocks[1].corners);
        assert!((area(&blocks[1].corners) - 20_400.0).abs() < 1_500.0, "{}", area(&blocks[1].corners));
    }

    #[test]
    fn a_house_lies_as_the_street_beside_it() {
        let (ground, top) = maps(|x, y| u8::from((50..52).contains(&x) && (50..52).contains(&y)) * 4);
        let net = Net { roads: vec![road([300.0, 300.0], [700.0, 530.94], 4, [14.0, 14.0])], ..Net::default() };
        let blocks = Town::new(&ground, &top, &net).blocks;
        let [a, b, ..] = blocks[0].corners[..] else { panic!() };
        assert!(((b[1] - a[1]).atan2(b[0] - a[0]).to_degrees() - 30.0).abs() < 0.1, "{a:?} {b:?}");
    }

    #[test]
    fn a_bridge_is_neither_land_nor_a_house() {
        // A road 20 m over the water and on over the land.
        let (ground, top) = maps(|x, y| if y == 40 { if x < 20 { 10 } else { 3 } } else { 0 });
        let net = Net { roads: vec![road([0.0, 405.0], [959.0, 405.0], 0, [20.0, 20.0])], ..Net::default() };
        let town = Town::new(&ground, &top, &net);
        assert!(!town.land[40 * SIDE + 5] && town.land[40 * SIDE + 50]);
        assert!(town.blocks.is_empty(), "{:?}", town.blocks);
        // The same without a road is a wall.
        assert!(!Town::new(&ground, &top, &Net::default()).blocks.is_empty());
    }

    #[test]
    fn a_low_town_is_land_but_not_the_sea_nor_a_harbour() {
        let (ground, top) = maps(|_, _| 0);
        // Streets around a block at the height of the sea, west of the land; and one around a basin that boats go on.
        let ring = |south: f32| {
            let [a, b, c, d] = [[50.0, south], [195.0, south], [195.0, south + 120.0], [50.0, south + 120.0]];
            [road(a, b, 4, [1.0; 2]), road(b, c, 4, [1.0; 2]), road(c, d, 4, [1.0; 2]), road(d, a, 4, [1.0; 2])]
        };
        let net = Net { roads: [ring(100.0), ring(500.0)].concat(), waters: vec![[120.0, 560.0, 0.0]] };
        let town = Town::new(&ground, &top, &net);
        let land = |x: usize, y: usize| town.land[y * SIDE + x];
        assert!(land(12, 16), "the block");
        assert!(!land(12, 56), "the basin");
        assert!(!land(2, 80), "the sea");
        assert!(land(5, 56), "the street beside the basin");
    }

    #[test]
    fn signs_over_a_motorway_and_gentle_slopes_are_no_houses() {
        let (ground, top) = maps(|x, y| match (x, y) {
            (50, 41) => 4,
            (60..80, 60..80) => 1,
            (85..87, 60..62) => 1,
            _ => 0,
        });
        let net = Net { roads: vec![road([200.0, 405.0], [959.0, 405.0], 0, [14.0, 14.0])], ..Net::default() };
        let blocks = Town::new(&ground, &top, &net).blocks;
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        assert!(blocks[0].corners[0][0] > 840.0);
    }

    #[test]
    fn maps_of_different_sizes_give_land_alone() {
        let (ground, top) = maps(|_, _| 9);
        let other = Heights { width: SIDE / 2, height: SIDE * 2, ..ground };
        let town = Town::new(&other, &top, &Net::default());
        assert!(town.blocks.is_empty() && town.land.len() == SIDE * SIDE);
    }

    #[test]
    fn a_closed_line_goes_once_around_its_cells() {
        // A ring, and two cells that touch at a corner alone.
        let ring: Vec<usize> = [(1, 1), (2, 1), (3, 1), (1, 2), (3, 2), (1, 3), (2, 3), (3, 3)].iter().map(|(x, y)| y * 10 + x).collect();
        assert_eq!(outline(&ring, 10), [[1.0, 1.0], [4.0, 1.0], [4.0, 4.0], [1.0, 4.0]]);
        assert_eq!(outline(&[11, 12, 22, 23, 33, 31], 10).len(), 10);
    }

    #[test]
    fn small_steps_and_nooks_go_and_wings_stay() {
        let stepped = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 1.0], [20.0, 1.0], [20.0, 10.0], [0.0, 10.0]];
        assert_eq!(squarer(stepped, 1.6), [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]]);
        let bump = |up: f32| vec![[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [12.0, 10.0], [12.0, 10.0 + up], [11.0, 10.0 + up], [11.0, 10.0], [0.0, 10.0]];
        assert_eq!(squarer(bump(2.0), 1.6), [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]]);
        assert_eq!(squarer(bump(7.0), 1.6), bump(7.0));
    }
}
