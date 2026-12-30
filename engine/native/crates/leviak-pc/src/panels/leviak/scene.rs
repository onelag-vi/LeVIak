//! Free-positioned panels (cards, line icons, the launcher's type), for the F10
//! settings menu, the F9 performance panel and the cards. A [`Scene`] is laid out in logical units (pixels at
//! 1080p / 100%) and rasterized on the processor at the scale the output asks
//! for; the result is copied over the frame like any other panel.

use super::theme::shown;
use super::{Picture, font, vector};
use std::sync::OnceLock;

pub type Rgb = [u8; 3];

/// A rectangle in logical units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn area(x: f32, y: f32, w: f32, h: f32) -> Area {
    Area { x, y, w, h }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Solid(Rgb),
    /// Top to bottom.
    Vertical(Rgb, Rgb),
    /// Left to right.
    Horizontal(Rgb, Rgb),
    /// A twill of fibres, lit at the left and dark at the right.
    Carbon(Rgb, Rgb),
    /// Brushed steel, lit in bands across the diagonal.
    Steel,
}

/// How the corners of a rectangle are, with their size in units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Corner {
    Round(f32),
    /// All four cut at 45 degrees, as a rhombus.
    Cut(f32),
    /// The upper right and the lower left one cut.
    Slash(f32),
}

impl From<f32> for Corner {
    fn from(radius: f32) -> Corner {
        Corner::Round(radius)
    }
}

impl Corner {
    /// As the launcher has them: a little round, whatever is asked for; marks and switches are round altogether.
    fn soft(self) -> Corner {
        match self {
            Corner::Round(n) | Corner::Cut(n) => Corner::Round(n),
            Corner::Slash(n) => Corner::Round(n.min(6.0)),
        }
    }

    fn size(self) -> f32 {
        match self {
            Corner::Round(n) | Corner::Cut(n) | Corner::Slash(n) => n,
        }
    }

    fn times(self, s: f32) -> Corner {
        match self {
            Corner::Round(n) => Corner::Round(n * s),
            Corner::Cut(n) => Corner::Cut(n * s),
            Corner::Slash(n) => Corner::Slash(n * s),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
    /// Display type (page titles, the frame rate).
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// One piece of a [`Item::Flow`], laid left to right by its measured width.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text { text: String, size: f32, weight: Weight, colour: Rgb, spacing: f32 },
    /// A pill around a short text, its ground a tint of the text's colour.
    Chip { text: String, size: f32, colour: Rgb },
    /// A key's cap: a neutral box around its name.
    Key { text: String, size: f32 },
    Gap(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Rect { area: Area, radius: Corner, paint: Paint, alpha: f32 },
    Border { area: Area, radius: Corner, width: f32, paint: Paint, alpha: f32 },
    /// Light spilling `spread` units out of a rounded rectangle.
    Glow { area: Area, radius: Corner, spread: f32, colour: Rgb, alpha: f32 },
    /// A lit tube along the edge of a rectangle, `width` thick, its light `spread` units to both sides.
    Neon { area: Area, radius: Corner, width: f32, spread: f32, colour: Rgb, alpha: f32 },
    /// A line of text whose anchor is `(x, y)`: `y` is the line's middle and
    /// `x` its start, middle or end by `align`. Cut with "..." past `max`
    /// (0: never).
    Text { x: f32, y: f32, text: String, size: f32, weight: Weight, colour: Rgb, align: Align, max: f32 },
    /// Text wrapped to `width`, at most `lines` lines, `pitch` apart; `y` is
    /// the first line's middle.
    Paragraph { x: f32, y: f32, width: f32, pitch: f32, lines: usize, text: String, size: f32, colour: Rgb },
    /// Parts in a row, centred on `y`; `align` says what `x` is.
    Flow { x: f32, y: f32, align: Align, gap: f32, parts: Vec<Part> },
    /// The project's logo, scaled into `area` (a small embedded sprite; nothing
    /// is drawn if it cannot be loaded).
    Logo { area: Area, alpha: f32 },
    /// The project's drawn name, `height` high with its left end at `x` and its
    /// middle at `y`.
    Wordmark { x: f32, y: f32, height: f32, alpha: f32 },
    /// Lines width units thick through points of `area` (0 to 1 across and down it), with round ends.
    Strokes { area: Area, lines: Vec<Vec<[f32; 2]>>, width: f32, colour: Rgb },
    /// An icon of lines `width` units thick, an SVG path in a box of 24 x 24.
    Icon { area: Area, path: &'static str, width: f32, colour: Rgb },
}

/// A panel of items, `width` x `height` logical units, opaque.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
}

impl Scene {
    pub fn new(width: f32, height: f32) -> Scene {
        Scene { width, height, items: Vec::new() }
    }

    pub fn rect(&mut self, area: Area, radius: impl Into<Corner>, paint: Paint) {
        self.items.push(Item::Rect { area, radius: radius.into(), paint, alpha: 1.0 });
    }

    pub fn tint(&mut self, area: Area, radius: impl Into<Corner>, colour: Rgb, alpha: f32) {
        self.items.push(Item::Rect { area, radius: radius.into(), paint: Paint::Solid(colour), alpha });
    }

    pub fn border(&mut self, area: Area, radius: impl Into<Corner>, colour: Rgb, alpha: f32) {
        self.items.push(Item::Border { area, radius: radius.into(), width: 1.0, paint: Paint::Solid(colour), alpha });
    }

    pub fn glow(&mut self, area: Area, radius: impl Into<Corner>, spread: f32, colour: Rgb, alpha: f32) {
        self.items.push(Item::Glow { area, radius: radius.into(), spread, colour, alpha });
    }

    /// The edge of a panel: a rim of brushed steel, and a red tube inside it.
    pub fn rim(&mut self, area: Area, corner: Corner, width: f32) {
        self.items.push(Item::Border { area, radius: corner, width, paint: Paint::Steel, alpha: 1.0 });
    }

    pub fn neon(&mut self, area: Area, corner: Corner, width: f32, spread: f32, colour: Rgb, alpha: f32) {
        self.items.push(Item::Neon { area, radius: corner, width, spread, colour, alpha });
    }

    /// The brand's mark: a rhombus `r` units from its middle to its points.
    pub fn rhombus(&mut self, [x, y]: [f32; 2], r: f32, colour: Rgb) {
        self.rect(self::area(x - r, y - r, 2.0 * r, 2.0 * r), Corner::Cut(r), Paint::Solid(colour));
    }

    /// Only its outline.
    pub fn rhombus_line(&mut self, [x, y]: [f32; 2], r: f32, colour: Rgb) {
        self.border(self::area(x - r, y - r, 2.0 * r, 2.0 * r), Corner::Cut(r), colour, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, weight: Weight, colour: Rgb, align: Align) {
        self.items.push(Item::Text { x, y, text: text.into(), size, weight, colour, align, max: 0.0 });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_max(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, weight: Weight, colour: Rgb, max: f32) {
        self.items.push(Item::Text { x, y, text: text.into(), size, weight, colour, align: Align::Left, max });
    }

    pub fn flow(&mut self, x: f32, y: f32, align: Align, gap: f32, parts: Vec<Part>) {
        self.items.push(Item::Flow { x, y, align, gap, parts });
    }

    /// The project's logo in `area`.
    pub fn logo(&mut self, area: Area) {
        self.items.push(Item::Logo { area, alpha: 1.0 });
    }

    /// The project's drawn name, `height` high, from `x` on, its middle at `y`.
    pub fn wordmark(&mut self, x: f32, y: f32, height: f32) {
        self.items.push(Item::Wordmark { x, y, height, alpha: 1.0 });
    }

    /// The line icon `path`, `side` a side, around `(x, y)`.
    pub fn icon(&mut self, x: f32, y: f32, side: f32, path: &'static str, colour: Rgb) {
        let area = self::area(x - side / 2.0, y - side / 2.0, side, side);
        self.items.push(Item::Icon { area, path, width: side / 16.0 * 1.6, colour });
    }

    /// A drawing of lines in `area`.
    pub fn strokes(&mut self, area: Area, lines: &[&[[f32; 2]]], width: f32, colour: Rgb) {
        self.items.push(Item::Strokes { area, lines: lines.iter().map(|l| l.to_vec()).collect(), width, colour });
    }

    /// Every text the scene shows, joined by newlines (tests read it).
    pub fn texts(&self) -> String {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Text { text, .. } | Item::Paragraph { text, .. } => out.push(text.clone()),
                Item::Flow { parts, .. } => out.extend(parts.iter().filter_map(|p| match p {
                    Part::Text { text, .. } | Part::Chip { text, .. } | Part::Key { text, .. } => Some(text.clone()),
                    Part::Gap(_) => None,
                })),
                Item::Wordmark { .. } => out.push(crate::branding::PRODUCT_NAME.to_owned()),
                Item::Rect { .. } | Item::Border { .. } | Item::Glow { .. } | Item::Neon { .. } | Item::Logo { .. } | Item::Strokes { .. } | Item::Icon { .. } => {}
            }
        }
        out.join("\n")
    }
}

/// The wordmark's width at `height`.
pub fn wordmark_width(height: f32) -> f32 {
    let [_, _, w, h] = crate::branding::WORDMARK_VIEW;
    height * w / h
}

/// A picture of straight RGBA.
#[derive(Clone, Copy)]
struct Sprite {
    rgba: &'static [u8],
    width: usize,
    height: usize,
}

impl Sprite {
    /// The colour and coverage (0 to 1) of pixel `(dx, dy)` of the sprite drawn
    /// `dw` x `dh`: the mean of the part of it the pixel covers, each source
    /// pixel by how much of it is covered, the colour also by its alpha.
    fn sample(&self, dw: u32, dh: u32, dx: u32, dy: u32) -> (Rgb, f32) {
        let span = |d: u32, n: u32, size: usize| {
            let step = size as f32 / n.max(1) as f32;
            let lo = d as f32 * step;
            (lo, (lo + step.max(1.0)).min(size as f32))
        };
        let (y0, y1) = span(dy, dh, self.height);
        let (x0, x1) = span(dx, dw, self.width);
        let (mut sum, mut weight, mut all) = ([0.0f32; 3], 0.0f32, 0.0f32);
        for sy in y0 as usize..(y1.ceil() as usize).min(self.height) {
            let tall = y1.min(sy as f32 + 1.0) - y0.max(sy as f32);
            for sx in x0 as usize..(x1.ceil() as usize).min(self.width) {
                let part = tall * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32));
                let at = (sy * self.width + sx) * 4;
                let a = f32::from(self.rgba[at + 3]) / 255.0 * part;
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += f32::from(self.rgba[at + c]) * a;
                }
                weight += a;
                all += part;
            }
        }
        if weight <= 0.0 || all <= 0.0 {
            return ([0; 3], 0.0);
        }
        (std::array::from_fn(|c| (sum[c] / weight).round().clamp(0.0, 255.0) as u8), (weight / all).clamp(0.0, 1.0))
    }
}

/// Side of the embedded logo sprite, in pixels.
const LOGO_SIDE: usize = 128;
/// The chosen theme's logo as straight RGBA, `LOGO_SIDE` squared, or `None`
/// (logged once) if the embedded data is not the size it should be: the menus
/// then simply show no logo.
fn logo_pixels() -> Option<&'static [u8]> {
    let logo = crate::branding::palette().logo;
    static OK: OnceLock<bool> = OnceLock::new();
    let ok = *OK.get_or_init(|| {
        let ok = logo.len() == LOGO_SIDE * LOGO_SIDE * 4;
        if !ok {
            tracing::warn!(len = logo.len(), "overlay logo sprite has an unexpected size; menus drawn without it");
        }
        ok
    });
    ok.then_some(logo)
}

struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<Rgb>,
}

/// The signed distance of `(px, py)` from a rectangle with such corners (negative inside).
fn distance(px: f32, py: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), corner: Corner) -> f32 {
    let (dx, dy) = (px - (x0 + x1) / 2.0, py - (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let across = match corner {
        Corner::Round(radius) => {
            let r = radius.min(hx).min(hy);
            let (qx, qy) = (dx.abs() - (hx - r), dy.abs() - (hy - r));
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            return outside + qx.max(qy).min(0.0) - r;
        }
        Corner::Cut(c) => dx.abs() + dy.abs() + c,
        Corner::Slash(c) => (dx - dy).abs() + c,
    };
    ((across - hx - hy) * std::f32::consts::FRAC_1_SQRT_2).max(dx.abs() - hx).max(dy.abs() - hy)
}

/// How much of pixel `(x, y)` a panel of `w` x `h` pixels covers whose upper right and lower left corners are cut by `cut` pixels.
pub(crate) fn slashed([w, h]: [u32; 2], cut: f32, x: u32, y: u32) -> f32 {
    let off = ((w - x + y) as f32).min((x + h - y) as f32) - cut;
    (off * std::f32::consts::FRAC_1_SQRT_2 + 0.5).clamp(0.0, 1.0)
}

/// How much a panel of glass covers where it has such a colour: least where it is dark, all where words and lines are.
pub(crate) fn of_glass(least: f32, [r, g, b]: Rgb) -> f32 {
    let t = ((f32::from(r.max(g).max(b)) - 60.0) / 110.0).clamp(0.0, 1.0);
    least + (1.0 - least) * t * t * (3.0 - 2.0 * t)
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round().clamp(0.0, 255.0) as u8)
}

impl Canvas {
    fn blend(&mut self, x: u32, y: u32, colour: Rgb, cover: f32) {
        if cover <= 0.001 {
            return;
        }
        let at = (y * self.width + x) as usize;
        self.pixels[at] = if cover >= 0.999 { colour } else { lerp(self.pixels[at], colour, cover) };
    }

    fn span(&self, lo: f32, hi: f32, extent: u32) -> std::ops::Range<u32> {
        (lo.floor().max(0.0) as u32)..(hi.ceil().max(0.0) as u32).min(extent)
    }

    /// Fills the rectangle `b` with `cover(distance) * alpha`, only over the pixels within `reach` outside it. Further than `depth` inside it the cover
    /// is `inner` everywhere, and no distance is asked for.
    #[allow(clippy::too_many_arguments)]
    fn shade(&mut self, b: (f32, f32, f32, f32), corner: Corner, reach: f32, (depth, inner): (f32, f32), paint: Paint, alpha: f32, cover: impl Fn(f32) -> f32) {
        let paint = match paint {
            Paint::Solid(c) => Paint::Solid(shown(c)),
            Paint::Vertical(a, z) => Paint::Vertical(shown(a), shown(z)),
            Paint::Horizontal(a, z) => Paint::Horizontal(shown(a), shown(z)),
            Paint::Carbon(_, light) => Paint::Solid(shown(light)),
            Paint::Steel => Paint::Solid(shown(super::theme::neon::LINE)),
        };
        let rows = self.span(b.1 - reach, b.3 + reach, self.height);
        let cols = self.span(b.0 - reach, b.2 + reach, self.width);
        for y in rows {
            let py = y as f32 + 0.5;
            let vertical = ((py - b.1) / (b.3 - b.1).max(1.0)).clamp(0.0, 1.0);
            let of_row = match paint {
                Paint::Solid(c) => Some(c),
                Paint::Vertical(a, z) => Some(lerp(a, z, vertical)),
                _ => None,
            };
            let colour = |px: f32| match paint {
                Paint::Horizontal(a, z) => lerp(a, z, ((px - b.0) / (b.2 - b.0).max(1.0)).clamp(0.0, 1.0)),
                Paint::Solid(c) | Paint::Vertical(c, _) | Paint::Carbon(_, c) => c,
                Paint::Steel => super::theme::neon::LINE,
            };
            // What lies well inside.
            let edge = (py - b.1).min(b.3 - py);
            let aside = if edge >= depth + corner.size() { depth } else { depth + corner.size() };
            let inside = if edge >= depth { ((b.0 + aside).ceil().max(0.0) as u32).max(cols.start)..((b.2 - aside).floor().max(0.0) as u32).min(cols.end) } else { 0..0 };
            let inside = if inside.start < inside.end { inside } else { cols.end..cols.end };
            for x in (cols.start..inside.start).chain(inside.end..cols.end) {
                let px = x as f32 + 0.5;
                let c = cover(distance(px, py, b, corner));
                if c > 0.0 {
                    self.blend(x, y, of_row.unwrap_or_else(|| colour(px)), c * alpha);
                }
            }
            if inner <= 0.0 || inside.is_empty() {
                continue;
            }
            match of_row {
                Some(c) if inner * alpha >= 0.999 => {
                    let line = (y * self.width) as usize;
                    self.pixels[line + inside.start as usize..line + inside.end as usize].fill(c);
                }
                _ => {
                    for x in inside {
                        self.blend(x, y, of_row.unwrap_or_else(|| colour(x as f32 + 0.5)), inner * alpha);
                    }
                }
            }
        }
    }

    /// Lines `wide` pixels thick through these points of the canvas.
    fn strokes(&mut self, lines: &[Vec<(f32, f32)>], wide: f32, colour: Rgb) {
        let colour = shown(colour);
        let half = wide / 2.0;
        for l in lines {
            // Each pixel once, by its nearest piece: where two meet nothing is drawn twice.
            let ends = l.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
            for y in self.span(ends.1 - half - 1.0, ends.3 + half + 1.0, self.height) {
                for x in self.span(ends.0 - half - 1.0, ends.2 + half + 1.0, self.width) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let off = l.windows(2).map(|w| {
                        let ((ax, ay), (bx, by)) = (w[0], w[1]);
                        let (dx, dy) = (bx - ax, by - ay);
                        let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                        (px - ax - t * dx).hypot(py - ay - t * dy)
                    });
                    self.blend(x, y, colour, (half + 0.5 - off.fold(f32::MAX, f32::min)).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Fills the outlines `lines` (in pixels), which lie within `b`, from `top`
    /// down to `bottom`, `alpha` of it.
    fn fill(&mut self, lines: &[Vec<vector::Point>], b: (f32, f32, f32, f32), top: Rgb, bottom: Rgb, alpha: f32) {
        let cols = self.span(b.0, b.2, self.width);
        let mut row = vec![0.0; cols.len()];
        for y in self.span(b.1, b.3, self.height) {
            vector::fill_row(lines, cols.start, y, &mut row);
            let colour = lerp(top, bottom, ((y as f32 + 0.5 - b.1) / (b.3 - b.1).max(1.0)).clamp(0.0, 1.0));
            for (x, &cover) in cols.clone().zip(&row) {
                self.blend(x, y, colour, cover.min(1.0) * alpha);
            }
        }
    }

    /// Draws the logo over the pixel rectangle `b` (nothing under 4 pixels).
    fn logo(&mut self, b: (f32, f32, f32, f32), alpha: f32) {
        let Some(rgba) = logo_pixels() else { return };
        self.sprite(Sprite { rgba, width: LOGO_SIDE, height: LOGO_SIDE }, b, alpha);
    }

    /// Draws `sprite` over the pixel rectangle `b` (nothing under 4 pixels).
    fn sprite(&mut self, sprite: Sprite, b: (f32, f32, f32, f32), alpha: f32) {
        let (left, top) = (b.0.round() as i32, b.1.round() as i32);
        let dw = ((b.2 - b.0).round() as i32).max(0) as u32;
        let dh = ((b.3 - b.1).round() as i32).max(0) as u32;
        if dw < 4 || dh < 4 {
            return;
        }
        for dy in 0..dh {
            let y = top + dy as i32;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for dx in 0..dw {
                let x = left + dx as i32;
                if x >= 0 && x < self.width as i32 {
                    let (colour, cover) = sprite.sample(dw, dh, dx, dy);
                    self.blend(x as u32, y as u32, colour, cover * alpha);
                }
            }
        }
    }

    fn mask(&mut self, left: i32, top: i32, mask: &font::Mask, colour: Rgb) {
        let colour = shown(colour);
        for my in 0..mask.height {
            let y = top + my as i32;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for mx in 0..mask.width {
                let x = left + mx as i32;
                if x >= 0 && x < self.width as i32 {
                    let cover = f32::from(mask.alpha[(my * mask.width + mx) as usize]) / 255.0;
                    self.blend(x as u32, y as u32, colour, cover);
                }
            }
        }
    }
}

/// A line's mask at `size` logical units times `s`.
fn line(text: &str, size: f32, weight: Weight, spacing: f32, s: f32) -> Option<font::Mask> {
    if text.is_empty() {
        return None;
    }
    font::rasterize_line(text, (size * s).max(8.0), weight, spacing * s)
}

pub(super) fn width_of(text: &str, size: f32, weight: Weight, spacing: f32, s: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    font::line_width(text, (size * s).max(8.0), weight, spacing * s).map_or_else(
        // Without a font nothing is drawn; keep the layout sane.
        || text.chars().count() as f32 * size * s * 0.52,
        |w| w as f32,
    )
}

/// `text` cut to `max` pixels, with "..." where cut.
pub(super) fn cut(text: &str, size: f32, weight: Weight, max: f32, s: f32) -> String {
    if max <= 0.0 || width_of(text, size, weight, 0.0, s) <= max {
        return text.to_owned();
    }
    let mut out: String = text.to_owned();
    while out.pop().is_some() {
        let candidate = format!("{}...", out.trim_end());
        if width_of(&candidate, size, weight, 0.0, s) <= max {
            return candidate;
        }
    }
    String::new()
}

/// What `text` can be broken into lines at: each piece, and whether a space goes before it. (Chinese has no spaces: a line can end after any of its
/// signs, but none begins with what closes a sentence.)
fn pieces(text: &str) -> Vec<(String, bool)> {
    let sign = |c: char| leviak_core::i18n::char_width(c) == 2;
    let closes = |c: char| "，。、；：！？）》」』”’…%".contains(c);
    let mut out: Vec<(String, bool)> = Vec::new();
    for word in text.split_whitespace() {
        let (mut first, mut before) = (true, ' ');
        for c in word.chars() {
            match out.last_mut() {
                Some((piece, _)) if !first && (closes(c) || !(sign(c) || sign(before))) => piece.push(c),
                _ => out.push((c.into(), first)),
            }
            (first, before) = (false, c);
        }
    }
    out
}

/// `text` wrapped to `max` pixels, at most `lines` lines (the last cut).
pub(super) fn wrap(text: &str, size: f32, weight: Weight, max: f32, lines: usize, s: f32) -> Vec<String> {
    let pieces = pieces(text);
    let joined = |from: &str, (piece, space): &(String, bool)| if from.is_empty() || !space { format!("{from}{piece}") } else { format!("{from} {piece}") };
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        let candidate = joined(&current, piece);
        if current.is_empty() || width_of(&candidate, size, weight, 0.0, s) <= max {
            current = candidate;
            continue;
        }
        if out.len() + 1 == lines {
            current = pieces[i..].iter().fold(current, |all, piece| joined(&all, piece));
            break;
        }
        out.push(std::mem::replace(&mut current, piece.0.clone()));
    }
    if !current.is_empty() && out.len() < lines {
        out.push(current);
    }
    // (A piece longer than a line, such as a file's name, ends in dots.)
    out.iter().map(|line| cut(line, size, weight, max, s)).collect()
}
fn anchor(x: f32, width: f32, align: Align) -> f32 {
    match align {
        Align::Left => x,
        Align::Center => x - width / 2.0,
        Align::Right => x - width,
    }
}

/// The outlines of `path`, whose corner `from` goes to `to`, `unit` pixels to
/// one of its units.
fn placed(path: &str, from: vector::Point, unit: f32, to: vector::Point) -> Vec<Vec<vector::Point>> {
    let mut lines = vector::outlines(path);
    for p in lines.iter_mut().flatten() {
        *p = std::array::from_fn(|i| (p[i] - from[i]) * unit + to[i]);
    }
    lines
}

/// Draws `scene` at `s` pixels to a unit.
pub(crate) fn raster(scene: &Scene, s: f32) -> Picture {
    let width = ((scene.width * s).round() as u32).max(1);
    let height = ((scene.height * s).round() as u32).max(1);
    let mut canvas = Canvas { width, height, pixels: vec![shown(super::theme::neon::GROUND); (width * height) as usize] };
    let bounds = |a: Area| (a.x * s, a.y * s, (a.x + a.w) * s, (a.y + a.h) * s);
    for item in &scene.items {
        match item {
            Item::Rect { area, radius, paint, alpha } => {
                canvas.shade(bounds(*area), radius.soft().times(s), 1.0, (1.0, 1.0), *paint, *alpha, |d| (0.5 - d).clamp(0.0, 1.0));
            }
            Item::Border { area, radius, width, paint, alpha } => {
                let w = (width * s).max(1.0);
                canvas.shade(bounds(*area), radius.soft().times(s), 1.0, (w + 1.0, 0.0), *paint, *alpha, |d| {
                    (0.5 - d).clamp(0.0, 1.0) * (d + w + 0.5).clamp(0.0, 1.0)
                });
            }
            Item::Glow { area, radius, spread, colour, alpha } => {
                let reach = (spread * s).max(1.0);
                canvas.shade(bounds(*area), radius.soft().times(s), reach, (0.0, 0.0), Paint::Solid(*colour), *alpha, |d| {
                    if d <= 0.0 { 0.0 } else { (1.0 - d / reach).max(0.0).powi(2) }
                });
            }
            Item::Neon { area, radius, width, spread, colour, alpha } => {
                let (half, reach) = ((width * s).max(1.0) / 2.0, (spread * s).max(1.0));
                canvas.shade(bounds(*area), radius.soft().times(s), reach + half, (reach + half, 0.0), Paint::Solid(*colour), *alpha, |d| {
                    (0.5 - (d.abs() - half)).clamp(0.0, 1.0)
                });
            }
            Item::Strokes { area, lines, width, colour } => {
                let to = |p: &[f32; 2]| ((area.x + p[0] * area.w) * s, (area.y + p[1] * area.h) * s);
                let lines: Vec<Vec<(f32, f32)>> = lines.iter().map(|l| l.iter().map(to).collect()).collect();
                canvas.strokes(&lines, (width * s).max(1.0), *colour);
            }
            Item::Icon { area, path, width, colour } => {
                let lines = placed(path, [0.0; 2], area.w * s / 24.0, [area.x * s, area.y * s]);
                let lines: Vec<Vec<(f32, f32)>> = lines.iter().map(|l| l.iter().map(|p| (p[0], p[1])).collect()).collect();
                canvas.strokes(&lines, (width * s).max(1.0), *colour);
            }
            Item::Logo { area, alpha } => canvas.logo(bounds(*area), *alpha),
            Item::Wordmark { x, y, height, alpha } => {
                let a = area(*x, y - height / 2.0, wordmark_width(*height), *height);
                let [left, top, w, _] = crate::branding::WORDMARK_VIEW;
                for (above, below, path) in crate::branding::palette().wordmark {
                    canvas.fill(&placed(path, [left, top], a.w * s / w, [a.x * s, a.y * s]), bounds(a), *above, *below, *alpha);
                }
            }
            Item::Text { x, y, text, size, weight, colour, align, max } => {
                let text = cut(text, *size, *weight, max * s, s);
                if let Some(m) = line(&text, *size, *weight, 0.0, s) {
                    let left = anchor(x * s, m.width as f32, *align);
                    canvas.mask(left.round() as i32, (y * s - m.height as f32 / 2.0).round() as i32, &m, *colour);
                }
            }
            Item::Paragraph { x, y, width, pitch, lines, text, size, colour } => {
                for (i, l) in wrap(text, *size, Weight::Regular, width * s, *lines, s).iter().enumerate() {
                    if let Some(m) = line(l, *size, Weight::Regular, 0.0, s) {
                        let middle = (y + pitch * i as f32) * s;
                        canvas.mask((x * s).round() as i32, (middle - m.height as f32 / 2.0).round() as i32, &m, *colour);
                    }
                }
            }
            Item::Flow { x, y, align, gap, parts } => {
                let pad = |size: f32| (size * 0.65 * s).round();
                let widths: Vec<f32> = parts
                    .iter()
                    .map(|p| match p {
                        Part::Text { text, size, weight, spacing, .. } => width_of(text, *size, *weight, *spacing, s),
                        Part::Chip { text, size, .. } | Part::Key { text, size } => width_of(text, *size, Weight::Semibold, 0.0, s) + 2.0 * pad(*size),
                        Part::Gap(g) => g * s,
                    })
                    .collect();
                let total: f32 = widths.iter().sum::<f32>() + gap * s * parts.len().saturating_sub(1) as f32;
                let mut at = anchor(x * s, total, *align);
                for (part, w) in parts.iter().zip(&widths) {
                    match part {
                        Part::Text { text, size, weight, colour, spacing } => {
                            if let Some(m) = line(text, *size, *weight, *spacing, s) {
                                canvas.mask(at.round() as i32, (y * s - m.height as f32 / 2.0).round() as i32, &m, *colour);
                            }
                        }
                        Part::Chip { text, size, colour } => {
                            let half = (size * 0.9 * s).round();
                            let b = (at.round(), (y * s - half).round(), (at + w).round(), (y * s + half).round());
                            canvas.shade(b, Corner::Round(4.0 * s), 1.0, (1.0, 1.0), Paint::Solid(*colour), 0.14, |d| (0.5 - d).clamp(0.0, 1.0));
                            if let Some(m) = line(text, *size, Weight::Semibold, 0.0, s) {
                                canvas.mask((at + pad(*size)).round() as i32, (y * s - m.height as f32 / 2.0).round() as i32, &m, *colour);
                            }
                        }
                        Part::Key { text, size } => {
                            use super::theme::neon;
                            let half = (size * 0.95 * s).round();
                            let b = (at.round(), (y * s - half).round(), (at + w).round(), (y * s + half).round());
                            canvas.shade(b, Corner::Round(4.0 * s), 1.0, (1.0, 1.0), Paint::Solid(neon::CONTROL), 1.0, |d| (0.5 - d).clamp(0.0, 1.0));
                            if let Some(m) = line(text, *size, Weight::Semibold, 0.0, s) {
                                canvas.mask((at + pad(*size)).round() as i32, (y * s - m.height as f32 / 2.0).round() as i32, &m, neon::IVORY);
                            }
                        }
                        Part::Gap(_) => {}
                    }
                    at += w + gap * s;
                }
            }
        }
    }
    Picture { width, height, pixels: canvas.pixels }
}

/// `scene` drawn at `s` pixels to a unit, as a PNG: the tests' snapshots.
pub fn snapshot(scene: &Scene, s: f32) -> Vec<u8> {
    png(&raster(scene, s))
}

/// A PNG of `picture` (stored, not compressed).
pub(crate) fn png(picture: &Picture) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let mut raw = Vec::new();
    for row in picture.pixels.chunks(picture.width as usize) {
        raw.push(0);
        raw.extend(row.iter().flatten());
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65535).count();
    for (i, block) in raw.chunks(65535).enumerate() {
        z.push(u8::from(i + 1 == blocks));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = picture.width.to_be_bytes().to_vec();
    header.extend(picture.height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

