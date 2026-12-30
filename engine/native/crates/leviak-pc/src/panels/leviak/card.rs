//! The one card for everything that comes over the picture by itself: notices, and what is said while the driver makes shaders.
//!
//! A card as the launcher has them, the accent at its side, the logo on its left, and on its right a drawing that tells what kind it is by its outline
//! and not by its colour alone. It is as large as its words need, and a little window of its own or a pane over the picture alike.
use super::scene::{self, Corner, Item, Paint, Part, Scene, Weight, area};
use super::theme::{Rgb, neon};

/// What kind of thing it says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Kind {
    /// Good to know: a rhombus with an i.
    #[default]
    Info,
    /// It is done: a rhombus with a tick.
    Good,
    /// The player should do something: a triangle.
    Warn,
    /// It failed: an octagon with a cross.
    Bad,
    /// Something is under way: an hourglass.
    Work,
    /// An achievement: a cup.
    Award,
}

type Lines = &'static [&'static [[f32; 2]]];

const RHOMBUS: &[[f32; 2]] = &[[0.5, 0.02], [0.98, 0.5], [0.5, 0.98], [0.02, 0.5], [0.5, 0.02]];

impl Kind {
    pub(crate) fn ink(self) -> Rgb {
        match self {
            Kind::Info | Kind::Work => neon::TEXT,
            Kind::Good => neon::MINT,
            Kind::Warn => neon::AMBER,
            Kind::Bad => neon::LINK,
            Kind::Award => neon::GOLD,
        }
    }

    fn drawing(self) -> Lines {
        match self {
            Kind::Info => &[RHOMBUS, &[[0.5, 0.45], [0.5, 0.70]], &[[0.5, 0.29], [0.5, 0.30]]],
            Kind::Good => &[RHOMBUS, &[[0.31, 0.51], [0.45, 0.65], [0.69, 0.38]]],
            Kind::Warn => &[&[[0.5, 0.06], [0.98, 0.92], [0.02, 0.92], [0.5, 0.06]], &[[0.5, 0.38], [0.5, 0.62]], &[[0.5, 0.76], [0.5, 0.77]]],
            Kind::Bad => &[
                &[[0.30, 0.04], [0.70, 0.04], [0.96, 0.30], [0.96, 0.70], [0.70, 0.96], [0.30, 0.96], [0.04, 0.70], [0.04, 0.30], [0.30, 0.04]],
                &[[0.34, 0.34], [0.66, 0.66]],
                &[[0.66, 0.34], [0.34, 0.66]],
            ],
            Kind::Work => &[
                &[[0.20, 0.04], [0.80, 0.04]],
                &[[0.20, 0.96], [0.80, 0.96]],
                &[[0.27, 0.04], [0.27, 0.24], [0.73, 0.76], [0.73, 0.96]],
                &[[0.73, 0.04], [0.73, 0.24], [0.27, 0.76], [0.27, 0.96]],
                &[[0.42, 0.84], [0.58, 0.84]],
            ],
            Kind::Award => &[
                &[[0.26, 0.06], [0.74, 0.06], [0.72, 0.36], [0.5, 0.60], [0.28, 0.36], [0.26, 0.06]],
                &[[0.26, 0.14], [0.05, 0.14], [0.10, 0.34], [0.30, 0.42]],
                &[[0.74, 0.14], [0.95, 0.14], [0.90, 0.34], [0.70, 0.42]],
                &[[0.5, 0.60], [0.5, 0.94]],
                &[[0.28, 0.95], [0.72, 0.95]],
            ],
        }
    }
}

/// What stands on one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Card<'a> {
    pub(crate) kind: Kind,
    /// (Nothing: only the text, in one line.)
    pub(crate) head: &'a str,
    pub(crate) text: &'a str,
    /// A line of numbers under it, and how much of the whole is done (1: all).
    pub(crate) foot: &'a str,
    pub(crate) part: Option<f32>,
}

/// Units cut off its upper right and its lower left corner: none, as in the launcher.
const CUT: f32 = 0.0;
/// How wide it can be, in units: one is a pixel of a screen with 1080 rows.
const LEAST: f32 = 300.0;
const MOST: f32 = 560.0;
/// How much of the picture under it is covered.
const COVERS: f32 = 0.95;

const LEFT: f32 = 72.0;
const RIGHT: f32 = 58.0;
const HEAD: f32 = 15.0;
const TEXT: f32 = 17.0;
const FOOT: f32 = 14.0;
const PITCH: f32 = 22.0;

impl Card<'_> {
    /// Its drawing for `s` pixels to a unit. `width`: as wide as this, for one whose words change while it is seen.
    pub(crate) fn scene(&self, s: f32, width: Option<f32>) -> Scene {
        let long = |text: &str, size, weight| scene::width_of(text, size, weight, 0.0, s) / s;
        if self.head.is_empty() {
            return self.little(long(self.text, TEXT, Weight::Semibold).min(MOST), s);
        }
        let words = long(self.head, HEAD, Weight::Semibold).max(long(self.text, TEXT, Weight::Regular)).max(long(self.foot, FOOT, Weight::Semibold));
        let w = width.unwrap_or((words + 2.0 + LEFT + RIGHT).ceil()).clamp(LEAST, MOST);
        let room = w - LEFT - RIGHT;
        let lines = scene::wrap(self.text, TEXT, Weight::Regular, room * s, 4, s).len();
        let mut h = 14.0 + 22.0 + lines as f32 * PITCH;
        let foot = (!self.foot.is_empty()).then(|| { let at = h; h += 24.0; at + 12.0 });
        let bar = self.part.map(|_| { let at = h; h += 14.0; at + 6.0 });
        let h = h + 12.0;
        let mut c = ground(w, h);
        let icon = 26.0;
        c.logo(area(14.0, h / 2.0 - 24.0, 48.0, 48.0));
        c.strokes(area(w - RIGHT + 16.0, h.min(76.0) / 2.0 - icon / 2.0, icon, icon), self.kind.drawing(), 2.4, self.kind.ink());
        c.text_max(LEFT, 25.0, self.head, HEAD, Weight::Semibold, self.kind.ink(), room);
        c.items.push(Item::Paragraph { x: LEFT, y: 47.0, width: room, pitch: PITCH, lines: 4, text: self.text.to_owned(), size: TEXT, colour: neon::IVORY });
        if let Some(y) = foot {
            c.text_max(LEFT, y, self.foot, FOOT, Weight::Semibold, neon::TEXT, room);
        }
        if let (Some(y), Some(part)) = (bar, self.part) {
            let whole = area(LEFT, y, w - LEFT - 24.0, 5.0);
            c.rect(whole, Corner::Cut(2.5), Paint::Solid(neon::LINE));
            let done = area(whole.x, whole.y, whole.w * part.clamp(0.0, 1.0), whole.h);
            if done.w >= 1.0 {
                c.rect(done, Corner::Cut(2.5), Paint::Horizontal(neon::ACCENT, neon::ACCENT_END));
            }
        }
        c
    }

    /// What a key just did: one line.
    fn little(&self, words: f32, s: f32) -> Scene {
        let (w, h) = ((words + 96.0).ceil(), 46.0);
        let mut c = ground(w, h);
        c.logo(area(10.0, 6.0, 34.0, 34.0));
        c.flow(52.0, h / 2.0, scene::Align::Left, 0.0, vec![Part::Text { text: scene::cut(self.text, TEXT, Weight::Semibold, words * s, s), size: TEXT, weight: Weight::Semibold, colour: neon::IVORY, spacing: 0.0 }]);
        c.strokes(area(w - 34.0, h / 2.0 - 9.0, 18.0, 18.0), self.kind.drawing(), 2.0, self.kind.ink());
        c
    }
}

/// The plate: a card with a line around it and the accent down its left side.
fn ground(w: f32, h: f32) -> Scene {
    let mut c = Scene::new(w, h);
    let all = area(0.0, 0.0, w, h);
    c.rect(all, 0.0, Paint::Solid(neon::CARD));
    c.border(all, 0.0, neon::LINE, 1.0);
    c.rect(area(0.0, 0.0, 4.0, h), 0.0, Paint::Vertical(neon::ACCENT, neon::ACCENT_END));
    c
}

/// The card as it lies over a picture or in a window: its size in pixels, and its texels (premultiplied, how much they cover above). Nothing where the
/// corners are cut.
pub(crate) fn texels(card: &Scene, s: f32) -> ([u32; 2], Vec<u32>) {
    let drawn = scene::raster(card, s);
    ([drawn.width, drawn.height], laid(&drawn, CUT * s, COVERS))
}

/// The texels of a drawing whose two corners are cut by so many pixels.
pub(crate) fn laid(drawn: &super::Picture, cut: f32, covers: f32) -> Vec<u32> {
    laid_by(drawn, cut, |_| covers)
}

/// The same, each colour covering as much as `covers` says.
pub(crate) fn laid_by(drawn: &super::Picture, cut: f32, covers: impl Fn(Rgb) -> f32) -> Vec<u32> {
    let size = [drawn.width, drawn.height];
    let texel = |(i, &[r, g, b]): (usize, &Rgb)| {
        let a = covers([r, g, b]) * scene::slashed(size, cut, i as u32 % size[0], i as u32 / size[0]);
        let part = |c: u8| (f32::from(c) * a).round() as u32;
        ((a * 255.0).round() as u32) << 24 | part(r) << 16 | part(g) << 8 | part(b)
    };
    drawn.pixels.iter().enumerate().map(texel).collect()
}

/// Pixels to a unit of a card on a picture of that size: by its height alone, so that it is as large on a wide screen as on any other.
pub(crate) fn scale([width, height]: [u32; 2]) -> f32 {
    (height as f32 / 1080.0).max(0.72).min(0.94 * width as f32 / MOST).max(0.3)
}

/// Where a card so wide begins: in the middle near the upper edge, away from the map, the subtitles and the corners' panels.
pub(crate) fn place([width, height]: [u32; 2], card: [u32; 2]) -> [u32; 2] {
    [width.saturating_sub(card[0]) / 2, (height / 27).min(height.saturating_sub(card[1]))]
}
