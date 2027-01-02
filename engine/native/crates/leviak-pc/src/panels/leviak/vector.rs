//! Shapes written as SVG path data (`M L H V C S A Z`, absolute and
//! relative), for the scenes' icons and wordmark.

pub(crate) type Point = [f32; 2];

/// Lines a curve is cut into.
const PIECES: usize = 12;

/// The path's outlines, curves cut into short lines. What cannot be read
/// ends it.
pub(crate) fn outlines(path: &str) -> Vec<Vec<Point>> {
    let mut pen = Pen::default();
    let _ = pen.draw(&mut Reader { rest: path });
    pen.lift();
    pen.done
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    fn command(&mut self) -> Option<char> {
        self.skip();
        let c = self.rest.chars().next().filter(char::is_ascii_alphabetic)?;
        self.rest = &self.rest[1..];
        Some(c)
    }

    /// The next number; one may end where the next one's sign or point is.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let mut point = false;
        let end = self
            .rest
            .char_indices()
            .find(|&(i, c)| match c {
                '0'..='9' => false,
                '-' | '+' => i > 0,
                '.' => std::mem::replace(&mut point, true),
                _ => true,
            })
            .map_or(self.rest.len(), |(i, _)| i);
        let (number, rest) = self.rest.split_at(end);
        self.rest = rest;
        number.parse().ok()
    }

    fn point(&mut self, from: Point) -> Option<Point> {
        Some([self.number()? + from[0], self.number()? + from[1]])
    }
}

#[derive(Default)]
struct Pen {
    done: Vec<Vec<Point>>,
    current: Vec<Point>,
    at: Point,
    start: Point,
    /// The last curve's second handle, which `S` mirrors.
    handle: Option<Point>,
}

impl Pen {
    fn lift(&mut self) {
        let line = std::mem::take(&mut self.current);
        if line.len() > 1 {
            self.done.push(line);
        }
    }

    fn to(&mut self, p: Point) {
        if self.current.is_empty() {
            self.current.push(self.at);
        }
        self.current.push(p);
        self.at = p;
    }

    fn draw(&mut self, read: &mut Reader) -> Option<()> {
        let mut command = None;
        loop {
            command = read.command().or(command);
            let c = command?;
            let from = if c.is_ascii_lowercase() { self.at } else { [0.0; 2] };
            let handle = self.handle.take();
            match c.to_ascii_uppercase() {
                'M' => {
                    let p = read.point(from)?;
                    self.lift();
                    (self.at, self.start) = (p, p);
                    command = Some(if c == 'm' { 'l' } else { 'L' });
                }
                'L' => {
                    let p = read.point(from)?;
                    self.to(p);
                }
                'H' => {
                    let x = read.number()? + from[0];
                    self.to([x, self.at[1]]);
                }
                'V' => {
                    let y = read.number()? + from[1];
                    self.to([self.at[0], y]);
                }
                kind @ ('C' | 'S') => {
                    let a = self.at;
                    let b = if kind == 'C' {
                        read.point(from)?
                    } else {
                        handle.map_or(a, |h| [2.0 * a[0] - h[0], 2.0 * a[1] - h[1]])
                    };
                    let (c, d) = (read.point(from)?, read.point(from)?);
                    for i in 1..=PIECES {
                        let t = i as f32 / PIECES as f32;
                        let u = 1.0 - t;
                        self.to(std::array::from_fn(|k| {
                            u * u * u * a[k] + 3.0 * u * u * t * b[k] + 3.0 * u * t * t * c[k] + t * t * t * d[k]
                        }));
                    }
                    self.handle = Some(c);
                }
                'A' => {
                    let radii = [read.number()?, read.number()?];
                    let turn = read.number()?;
                    let (large, sweep) = (read.number()? != 0.0, read.number()? != 0.0);
                    let to = read.point(from)?;
                    self.arc(radii, turn, large, sweep, to);
                }
                'Z' => {
                    self.to(self.start);
                    self.lift();
                    command = None;
                }
                _ => return None,
            }
        }
    }

    /// An elliptic arc, by the SVG specification's centre form (F.6.5).
    fn arc(&mut self, radii: Point, turn: f32, large: bool, sweep: bool, to: Point) {
        let from = self.at;
        let [mut rx, mut ry] = radii.map(f32::abs);
        if rx == 0.0 || ry == 0.0 || from == to {
            self.to(to);
            return;
        }
        let (sin, cos) = turn.to_radians().sin_cos();
        let half = [(from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0];
        let p = [cos * half[0] + sin * half[1], cos * half[1] - sin * half[0]];
        let reach = (p[0] / rx).powi(2) + (p[1] / ry).powi(2);
        if reach > 1.0 {
            rx *= reach.sqrt();
            ry *= reach.sqrt();
        }
        let across = (rx * p[1]).powi(2) + (ry * p[0]).powi(2);
        let k = (((rx * ry).powi(2) - across).max(0.0) / across).sqrt() * if large == sweep { -1.0 } else { 1.0 };
        let c = [k * rx * p[1] / ry, -k * ry * p[0] / rx];
        let middle = [
            cos * c[0] - sin * c[1] + (from[0] + to[0]) / 2.0,
            sin * c[0] + cos * c[1] + (from[1] + to[1]) / 2.0,
        ];
        let first = ((p[1] - c[1]) / ry).atan2((p[0] - c[0]) / rx);
        let mut swept = ((-p[1] - c[1]) / ry).atan2((-p[0] - c[0]) / rx) - first;
        if sweep && swept < 0.0 {
            swept += std::f32::consts::TAU;
        } else if !sweep && swept > 0.0 {
            swept -= std::f32::consts::TAU;
        }
        let pieces = ((swept.abs() / 0.26).ceil() as usize).max(2);
        for i in 1..pieces {
            let (s, c) = (first + swept * i as f32 / pieces as f32).sin_cos();
            self.to([middle[0] + cos * rx * c - sin * ry * s, middle[1] + sin * rx * c + cos * ry * s]);
        }
        self.to(to);
    }
}

/// The distance from `p` to the nearest of `lines`.
pub(crate) fn distance(lines: &[Vec<Point>], p: Point) -> f32 {
    let near = |a: Point, b: Point| {
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let t = ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-9)).clamp(0.0, 1.0);
        (q[0] - t * d[0]).powi(2) + (q[1] - t * d[1]).powi(2)
    };
    lines.iter().flat_map(|l| l.windows(2)).map(|w| near(w[0], w[1])).fold(f32::MAX, f32::min).sqrt()
}

/// How much of each of the pixels `left..left + out.len()` of row `y` the
/// filled outlines cover (the nonzero rule, as SVG fills).
pub(crate) fn fill_row(lines: &[Vec<Point>], left: u32, y: u32, out: &mut [f32]) {
    const ROWS: u32 = 5;
    out.fill(0.0);
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for sub in 0..ROWS {
        let at = y as f32 + (sub as f32 + 0.5) / ROWS as f32;
        crossings.clear();
        for line in lines {
            let closing = [line[line.len() - 1], line[0]];
            for w in line.windows(2).chain([&closing[..]]) {
                let (a, b) = (w[0], w[1]);
                if (a[1] <= at) != (b[1] <= at) {
                    let x = a[0] + (b[0] - a[0]) * (at - a[1]) / (b[1] - a[1]);
                    crossings.push((x - left as f32, if a[1] <= at { 1 } else { -1 }));
                }
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            let (x0, x1) = (pair[0].0.max(0.0), pair[1].0.min(out.len() as f32));
            for x in x0 as usize..(x1.ceil().max(0.0) as usize).min(out.len()) {
                let cover = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.0);
                out[x] += cover / ROWS as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    #[test]
    fn paths_are_read_with_and_without_separators() {
        let square = vec![vec![[1.0, 2.0], [5.0, 2.0], [5.0, 6.0], [1.0, 6.0], [1.0, 2.0]]];
        assert_eq!(outlines("M 1 2 H 5 V 6 H 1 Z"), square);
        assert_eq!(outlines("M1,2h4v4h-4z"), square);
        assert_eq!(outlines("M1 2L5 2 5 6 1 6Z"), square);
        // Numbers run together at a sign and at a second point.
        assert_eq!(outlines("M.5.5l-1-1"), vec![vec![[0.5, 0.5], [-0.5, -0.5]]]);
        // After closing, a relative line starts from the outline's start.
        assert_eq!(outlines("M1 1h2v2zl-1 0")[1], vec![[1.0, 1.0], [0.0, 1.0]]);
        assert!(outlines("nonsense").is_empty());
        assert_eq!(outlines("M 0 0 L 3 4 L 5").len(), 1);
    }

    #[test]
    fn curves_and_arcs_end_where_they_say_and_keep_their_radius() {
        let curve = &outlines("M0 0c0 4 4 4 4 0s4-4 4 0")[0];
        assert!(close(curve[PIECES], [4.0, 0.0]) && close(*curve.last().unwrap(), [8.0, 0.0]));
        // The second half mirrors the first's handle: it dips below.
        assert!(curve[PIECES + PIECES / 2][1] < -2.9, "{:?}", curve[PIECES + PIECES / 2]);
        let circle = &outlines("M 2 12 a 10 10 0 1 0 20 0 a 10 10 0 1 0 -20 0")[0];
        assert!(circle.iter().all(|p| ((p[0] - 12.0).hypot(p[1] - 12.0) - 10.0).abs() < 0.01));
        assert!(close(*circle.last().unwrap(), [2.0, 12.0]));
    }

    #[test]
    fn a_hole_drawn_the_other_way_stays_open() {
        let ring = outlines("M0 0H9V9H0ZM3 3V6H6V3Z");
        let mut row = [0.0; 9];
        fill_row(&ring, 0, 4, &mut row);
        assert_eq!(row.map(|c| (c * 10.0_f32).round()), [10.0, 10.0, 10.0, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0]);
        fill_row(&ring, 2, 1, &mut row);
        assert_eq!(row.map(|c| (c * 10.0_f32).round()), [10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 0.0, 0.0]);
        assert!((distance(&ring, [4.5, 4.5]) - 1.5).abs() < 0.01);
    }
}
