//! The title keeps its roads as points far apart. Drawn straight from one to the next they have corners where the real ones, and the title's
//! own map, bend: here every road is given the bend that the roads before and after it ask for.

use super::files::Road;
use std::collections::HashMap;

/// A road that turns by less than the first of these where it goes on, in degrees, bends there; by more than the second it has a corner; in
/// between it is something of both.
const BENDS: f32 = 45.0;
const CORNER: f32 = 75.0;
/// Pieces looked at on the way ahead.
const AHEAD: usize = 8;
/// How far a bend may lie off the line that stands for it, in metres.
const OFF: f32 = 0.6;
const MOST: f32 = 12.0;

type Place = [f32; 2];

fn minus(a: Place, b: Place) -> Place {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Place, b: Place) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// The way `v` points, and how long it is.
fn unit(v: Place) -> Option<(Place, f32)> {
    let long = v[0].hypot(v[1]);
    (long > 0.01).then(|| ([v[0] / long, v[1] / long], long))
}

fn key(at: Place) -> [u32; 2] {
    at.map(f32::to_bits)
}

/// The roads by the points they meet in.
struct Net<'a> {
    roads: &'a [Road],
    ends: HashMap<[u32; 2], Vec<(usize, Place)>>,
}

impl Net<'_> {
    /// What road `i`, which comes along `along`, goes on into at its end `at`: that road, its way, its length and its far end.
    fn next(&self, i: usize, at: Place, along: Place) -> Option<(usize, Place, f32, Place)> {
        let like = |other: usize| self.roads[other].class == self.roads[i].class && self.roads[other].lanes == self.roads[i].lanes;
        self.ends[&key(at)].iter().filter(|(other, _)| *other != i)
            .filter_map(|&(other, to)| unit(minus(to, at)).map(|(onward, far)| (other, onward, far, to)))
            .map(|next| (dot(along, next.1) + if like(next.0) { 0.1 } else { 0.0 }, next))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, next)| next)
            .filter(|(_, onward, ..)| dot(along, *onward) > CORNER.to_radians().cos())
    }

    /// Which way road `i` runs through its end `at`: as on a circle through its other end, this one and where the road ahead is as far
    /// on again. Short pieces between long ones hold the whole of a bend, or a jog that is none: looking as far ahead tells them apart.
    fn way(&self, i: usize, at: Place, along: Place, long: f32) -> Place {
        let (mut road, mut here, mut heading, mut left) = (i, at, along, long);
        let mut first: f32 = 0.0;
        for hop in 0..AHEAD {
            let Some((next, onward, far, to)) = self.next(road, here, heading) else { break };
            if hop == 0 {
                first = dot(along, onward).clamp(-1.0, 1.0).acos().to_degrees();
            }
            if far >= left {
                here = [here[0] + onward[0] * left, here[1] + onward[1] * left];
                break;
            }
            (road, here, heading, left) = (next, to, onward, left - far);
        }
        let Some((onward, far)) = unit(minus(here, at)) else { return along };
        let turn = (along[0] * onward[1] - along[1] * onward[0]).atan2(dot(along, onward));
        let corner = ((first.max(turn.abs().to_degrees()) - BENDS) / (CORNER - BENDS)).clamp(0.0, 1.0);
        let (sin, cos) = (turn * (1.0 - corner) * long / (long + far)).sin_cos();
        [along[0] * cos - along[1] * sin, along[0] * sin + along[1] * cos]
    }

    /// The same, but where a short road goes on into a longer one and the longer into it, as the longer one runs there.
    fn through(&self, i: usize, at: Place, along: Place, long: f32) -> Place {
        if let Some((other, onward, far, _)) = self.next(i, at, along) && far > long {
            let back = [-onward[0], -onward[1]];
            if self.next(other, at, back).is_some_and(|(back, ..)| back == i) {
                let way = self.way(other, at, back, far);
                return [-way[0], -way[1]];
            }
        }
        self.way(i, at, along, long)
    }
}

pub fn bend(roads: &[Road]) -> Vec<Road> {
    let mut ends: HashMap<[u32; 2], Vec<(usize, Place)>> = HashMap::with_capacity(roads.len());
    for (i, road) in roads.iter().enumerate() {
        ends.entry(key(road.from)).or_default().push((i, road.to));
        ends.entry(key(road.to)).or_default().push((i, road.from));
    }
    let net = Net { roads, ends };
    let mut out = Vec::with_capacity(2 * roads.len());
    for (i, road) in roads.iter().enumerate() {
        let Some((along, long)) = unit(minus(road.to, road.from)) else { continue };
        let end = net.through(i, road.to, along, long);
        let back = net.through(i, road.from, [-along[0], -along[1]], long);
        let start = [-back[0], -back[1]];
        // How far the bend leaves the straight line, by how much its ends turn from it.
        let turn = [start, end].map(|way| minus(way, along)).map(|off| off[0].hypot(off[1]));
        let pieces = (long * (turn[0] + turn[1]) / 8.0 / OFF).sqrt().ceil().clamp(1.0, MOST);
        let at = |t: f32| {
            let (a, b) = ((2.0 * t - 3.0) * t * t + 1.0, ((t - 2.0) * t + 1.0) * t * long);
            let (c, d) = ((3.0 - 2.0 * t) * t * t, (t - 1.0) * t * t * long);
            std::array::from_fn(|k| a * road.from[k] + b * start[k] + c * road.to[k] + d * end[k])
        };
        let (mut from, mut low) = (road.from, road.high[0]);
        for piece in 1..=pieces as u32 {
            let part = piece as f32 / pieces;
            let (to, high) = if piece == pieces as u32 { (road.to, road.high[1]) } else { (at(part), road.high[0] + (road.high[1] - road.high[0]) * part) };
            out.push(Road { from, to, high: [low, high], ..*road });
            (from, low) = (to, high);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn road(from: Place, to: Place) -> Road {
        Road { from, to, class: 4, lanes: 2, ..Road::default() }
    }

    #[test]
    fn points_on_a_circle_become_a_circle() {
        let point = |i: u32| { let angle = (30.0 * i as f32).to_radians(); [1000.0 + 200.0 * angle.cos(), 200.0 * angle.sin()] };
        let bent = bend(&(0..12).map(|i| road(point(i), point((i + 1) % 12))).collect::<Vec<_>>());
        assert!(bent.len() > 12 * 3);
        for piece in &bent {
            let middle = [(piece.from[0] + piece.to[0]) / 2.0, (piece.from[1] + piece.to[1]) / 2.0];
            for at in [piece.from, middle] {
                let away = (at[0] - 1000.0).hypot(at[1]);
                assert!((away - 200.0).abs() < 1.2, "{away}");
            }
        }
        assert!(bent.windows(2).all(|pair| pair[0].to == pair[1].from));
    }

    #[test]
    fn a_corner_and_a_straight_road_stay_as_they_are() {
        let corner = [road([0.0, 0.0], [100.0, 0.0]), road([100.0, 0.0], [100.0, 80.0])];
        assert_eq!(bend(&corner), corner);
        let straight = [road([0.0, 0.0], [100.0, 0.0]), road([250.0, 0.0], [100.0, 0.0])];
        assert_eq!(bend(&straight), straight);
        assert_eq!(bend(&[road([5.0, 5.0], [5.0, 5.0])]), []);
    }

    #[test]
    fn a_short_jog_does_not_bend_a_long_road() {
        let bent = bend(&[road([0.0, 0.0], [400.0, 0.0]), road([400.0, 0.0], [407.0, 7.0]), road([407.0, 7.0], [800.0, 7.0])]);
        assert!(bent.iter().all(|piece| (-1.0..8.0).contains(&piece.to[1])), "{bent:?}");
    }
}
