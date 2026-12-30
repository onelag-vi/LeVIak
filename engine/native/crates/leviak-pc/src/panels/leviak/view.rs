//! How the F10 menu looks: the layout (in the scene's logical units, the
//! one the mouse is tested against too) and its drawing. It stands along the left edge of the picture, so that the game is seen while it changes.

use super::scene::{self, Align, Area, Corner, Item, Paint, Part, Rgb, Scene, Weight, area};
use super::theme::neon;

pub(crate) const WIDTH: f32 = 720.0;
pub(crate) const HEIGHT: f32 = 960.0;
/// Cut off the panel's upper right and lower left corner: nothing, as in the launcher.
pub(crate) const CUT: f32 = 0.0;
/// How much of the picture under it is covered.
pub(crate) const COVERS: f32 = 0.96;
/// The same where the menu is of glass and nothing is written (`GLASS` in shaders/screen.hlsl).
pub(crate) const GLASS: f32 = 0.80;
/// Rows shown at once; the list scrolls past them.
pub(crate) const VISIBLE: usize = 9;
const HEADER: f32 = 112.0;
/// The strip of the categories, down to the box that explains the row.
const SIDE: f32 = 186.0;
const CATEGORY_AT: f32 = 120.0;
const CATEGORY_PITCH: f32 = 45.0;
const CATEGORY_H: f32 = 42.0;
const ROW_AT: f32 = 172.0;
const ROW_PITCH: f32 = 54.0;
const ROW_H: f32 = 50.0;
const ROW_X: f32 = 198.0;
const ROW_W: f32 = 500.0;
/// The value's control: the left arrow, the value's middle, the right arrow, and the mark at the row's end.
const ARROW_LEFT: f32 = 424.0;
const ARROW_RIGHT: f32 = 640.0;
const ARROW_W: f32 = 30.0;
const VALUE: f32 = (ARROW_LEFT + ARROW_W + ARROW_RIGHT) / 2.0;
const VALUE_W: f32 = ARROW_RIGHT - ARROW_LEFT - ARROW_W - 6.0;
const MARK: f32 = 682.0;
const DETAIL: Area = area(16.0, 668.0, WIDTH - 32.0, 222.0);
const CLOSE: Area = area(660.0, 34.0, 34.0, 34.0);
/// Where the wordmark starts: right of the logo in the header.
const WORDMARK_X: f32 = 116.0;

/// Pixels to a unit on a picture of that size: nearly as high as it is.
pub(crate) fn scale([width, height]: [u32; 2]) -> f32 {
    (width as f32 * 0.96 / WIDTH).min(height as f32 * 0.966 / HEIGHT)
}

/// Where the panel begins: along the left edge.
pub(crate) fn place(size: (u32, u32), output: (u32, u32)) -> (u32, u32) {
    let above = output.1.saturating_sub(size.1) / 2;
    (above.min(output.0.saturating_sub(size.0)), above)
}

/// What a row says at its end or under its name, besides the value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Badge {
    /// A change waits for the next start of the game.
    Restart,
    /// One was made and waits.
    Pending(&'static str),
    /// It cannot be changed.
    Locked(&'static str),
    /// Something to look at.
    Note(&'static str),
}

/// The value as a drawing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) enum Graph {
    #[default]
    None,
    Switch(bool),
    /// So many steps, and which of them it is on, if that is known.
    Steps(usize, Option<usize>),
    /// A part of the whole range.
    Bar(f32),
    /// Keys: the value stands on a cap.
    Key,
}

#[derive(Default)]
pub(crate) struct RowView {
    pub label: String,
    pub value: String,
    pub badge: Option<Badge>,
    /// The value can be stepped with the arrows.
    pub arrows: bool,
    /// The value is being chosen.
    pub editing: bool,
    pub graph: Graph,
    /// The player chose it: it is not the default.
    pub changed: bool,
    /// The value is fixed, or not used now.
    pub quiet: bool,
}

#[derive(Default)]
pub(crate) struct View {
    /// What the header says under the wordmark.
    pub subtitle: String,
    /// The frame's way this run: render size, upscaler, output size.
    pub chain: Vec<(String, Rgb)>,
    /// "Restart needed", while a saved choice waits for one.
    pub pending: Option<String>,
    /// The categories: which drawing ([`ICONS`]), name and whether it is the shown one.
    pub categories: Vec<(usize, &'static str, bool)>,
    pub title: &'static str,
    pub about_title: &'static str,
    pub rows: Vec<RowView>,
    /// The first row shown, the selected one and how many there are.
    pub first: usize,
    pub selected: usize,
    pub total: usize,
    /// The selected row's name, value, description, when it applies, and the
    /// status or note.
    pub name: String,
    pub value: String,
    pub about: String,
    pub effect: (String, Rgb),
    pub status: (String, Rgb),
    /// Key or button, and what it does.
    pub hints: Vec<(&'static str, &'static str)>,
}

/// What of a row was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Previous,
    Next,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Close,
    /// The nth category shown.
    Category(usize),
    /// The nth row shown.
    Row(usize, Spot),
}

type Lines = &'static [&'static [[f32; 2]]];

/// The categories' icons (Lucide, ISC licence: `assets/LUCIDE-LICENSE.txt`), 24 x 24.
const ICONS: [&str; 12] = [
    // Display: a monitor.
    "M 4 3 H 20 a 2 2 0 0 1 2 2 V 15 a 2 2 0 0 1 -2 2 H 4 a 2 2 0 0 1 -2 -2 V 5 a 2 2 0 0 1 2 -2 Z M 8 21 H 16 M 12 17 V 21",
    // Upscaling: an arrow up.
    "M 12 19 V 5 M 5 12 L 12 5 L 19 12",
    // Performance: a gauge.
    "M 12 14 L 16 10 M 3.34 19 a 10 10 0 1 1 17.32 0",
    // Image: a disc half dark.
    "M 2 12 a 10 10 0 1 0 20 0 a 10 10 0 1 0 -20 0 M 12 2 V 22 M 12 7 H 17 M 12 12 H 21.5 M 12 17 H 17",
    // Ray tracing: a pulse.
    "M 22 12 H 18 L 15 21 L 9 3 L 6 12 H 2",
    // Textures: a picture.
    "M 5 3 H 19 a 2 2 0 0 1 2 2 V 19 a 2 2 0 0 1 -2 2 H 5 a 2 2 0 0 1 -2 -2 V 5 a 2 2 0 0 1 2 -2 Z M 9 7 a 2 2 0 1 0 0 4 a 2 2 0 1 0 0 -4 Z M 21 15 L 17.9 11.9 a 2 2 0 0 0 -2.8 0 L 6 21",
    // Game: sliders.
    "M 21 4 H 14 M 10 4 H 3 M 21 12 H 12 M 8 12 H 3 M 21 20 H 16 M 12 20 H 3 M 14 2 V 6 M 8 10 V 14 M 16 18 V 22",
    // Advanced: code.
    "M 16 18 L 22 12 L 16 6 M 8 6 L 2 12 L 8 18",
    // Controls: a gamepad.
    "M 6 12 H 10 M 8 10 V 14 M 14.75 13 h 0.5 M 17.75 11 h 0.5 M 17.32 5 H 6.68 a 4 4 0 0 0 -3.98 3.59 C 2.6 9.42 2 14.46 2 16 a 3 3 0 0 0 3 3 c 1 0 1.5 -0.5 2 -1 l 1.41 -1.41 A 2 2 0 0 1 9.83 16 h 4.34 a 2 2 0 0 1 1.41 0.59 L 17 18 c 0.5 0.5 1 1 2 1 a 3 3 0 0 0 3 -3 c 0 -1.55 -0.6 -6.58 -0.69 -7.26 A 4 4 0 0 0 17.32 5 Z",
    // The F9 overlay: a panel's columns.
    "M 5 3 H 19 a 2 2 0 0 1 2 2 V 19 a 2 2 0 0 1 -2 2 H 5 a 2 2 0 0 1 -2 -2 V 5 a 2 2 0 0 1 2 -2 Z M 8 17 V 12 M 12 17 V 7 M 16 17 V 14",
    // Memory: a chip.
    "M 6 4 H 18 a 2 2 0 0 1 2 2 V 18 a 2 2 0 0 1 -2 2 H 6 a 2 2 0 0 1 -2 -2 V 6 a 2 2 0 0 1 2 -2 Z M 9 9 H 15 V 15 H 9 Z M 15 2 V 4 M 15 20 V 22 M 2 15 H 4 M 2 9 H 4 M 20 15 H 22 M 20 9 H 22 M 9 2 V 4 M 9 20 V 22",
    // Tools: a spanner.
    "M 14.7 6.3 a 1 1 0 0 0 0 1.4 l 1.6 1.6 a 1 1 0 0 0 1.4 0 l 3.77 -3.77 a 6 6 0 0 1 -7.94 7.94 l -6.91 6.91 a 2.12 2.12 0 0 1 -3 -3 l 6.91 -6.91 a 6 6 0 0 1 7.94 -7.94 l -3.76 3.76 Z",
];
/// An arrow round: it needs another start.
const AGAIN: Lines = &[&[[0.80, 0.24], [0.62, 0.10], [0.38, 0.10], [0.16, 0.28], [0.08, 0.52], [0.18, 0.78], [0.42, 0.93], [0.66, 0.89], [0.86, 0.70]], &[[0.86, 0.02], [0.82, 0.27], [0.56, 0.27]]];
const LOCK: Lines = &[&[[0.14, 0.44], [0.86, 0.44], [0.86, 0.96], [0.14, 0.96], [0.14, 0.44]], &[[0.28, 0.44], [0.28, 0.16], [0.40, 0.04], [0.60, 0.04], [0.72, 0.16], [0.72, 0.44]]];
const BEFORE: Lines = &[&[[0.75, 0.0], [0.25, 0.5], [0.75, 1.0]]];
const AFTER: Lines = &[&[[0.25, 0.0], [0.75, 0.5], [0.25, 1.0]]];
const CROSS: Lines = &[&[[0.0, 0.0], [1.0, 1.0]], &[[1.0, 0.0], [0.0, 1.0]]];

fn inside(a: Area, [x, y]: [f32; 2]) -> bool {
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

/// (Few of them stand further apart, so that nothing is empty under them.)
fn category_area(i: usize, all: usize) -> Area {
    let pitch = (CATEGORY_PITCH * 12.0 / all.max(1) as f32).clamp(CATEGORY_PITCH, 62.0);
    area(16.0, CATEGORY_AT + pitch * i as f32, SIDE - 20.0, pitch - CATEGORY_PITCH + CATEGORY_H)
}

/// Row `slot` of so many that are seen.
fn row_area(slot: usize, all: usize) -> Area {
    let pitch = (ROW_PITCH * VISIBLE as f32 / all.max(1) as f32).clamp(ROW_PITCH, 82.0);
    area(ROW_X, ROW_AT + pitch * slot as f32, ROW_W, pitch - ROW_PITCH + ROW_H)
}

pub(crate) fn hit(point: [f32; 2], categories: usize, rows: usize) -> Option<Hit> {
    if inside(CLOSE, point) {
        return Some(Hit::Close);
    }
    if let Some(i) = (0..categories).find(|&i| inside(category_area(i, categories), point)) {
        return Some(Hit::Category(i));
    }
    let slot = (0..rows).find(|&i| inside(row_area(i, rows), point))?;
    let x = point[0];
    let spot = if (ARROW_LEFT..ARROW_LEFT + ARROW_W).contains(&x) {
        Spot::Previous
    } else if (ARROW_RIGHT..ARROW_RIGHT + ARROW_W).contains(&x) {
        Spot::Next
    } else {
        Spot::Body
    };
    Some(Hit::Row(slot, spot))
}

/// One line of text, or two where one has no room for it, around the height `y`.
#[allow(clippy::too_many_arguments)]
fn label(s: &mut Scene, x: f32, y: f32, text: &str, size: f32, weight: Weight, colour: Rgb, max: f32) {
    // (Broken a little early: a line is not exactly as wide at every scale.)
    let of = |size: f32| (size, scene::wrap(text, size, weight, max * 0.96, 2, 1.0));
    let (mut size, mut lines) = of(size);
    if lines.iter().any(|line| line.ends_with("...")) {
        (size, lines) = of(size * 0.86);
    }
    let pitch = size * 1.16;
    let top = y - pitch * (lines.len().max(1) - 1) as f32 / 2.0;
    for (i, line) in lines.into_iter().enumerate() {
        s.text_max(x, top + pitch * i as f32, line, size, weight, colour, max);
    }
}

fn header(s: &mut Scene, v: &View) {
    s.logo(area(18.0, 14.0, 86.0, 86.0));
    s.wordmark(WORDMARK_X, 35.0, 27.0);
    let mut room = CLOSE.x - 16.0 - WORDMARK_X;
    if let Some(pending) = &v.pending {
        s.flow(CLOSE.x + CLOSE.w, 86.0, Align::Right, 0.0, vec![Part::Chip { text: pending.clone(), size: 12.5, colour: neon::AMBER }]);
        room = 300.0;
    }
    s.text_max(WORDMARK_X + 1.0, 63.0, v.subtitle.as_str(), 13.0, Weight::Regular, neon::DIM, room.max(300.0));
    let mut parts = Vec::new();
    for (i, (text, colour)) in v.chain.iter().enumerate() {
        if i > 0 {
            parts.push(Part::Text { text: "\u{203A}".into(), size: 16.0, weight: Weight::Bold, colour: neon::PINK, spacing: 0.0 });
        }
        parts.push(Part::Text { text: text.clone(), size: 14.0, weight: Weight::Semibold, colour: *colour, spacing: 0.0 });
    }
    s.flow(WORDMARK_X + 1.0, 87.0, Align::Left, 8.0, parts);
    s.rect(CLOSE, Corner::Round(6.0), Paint::Solid(neon::CONTROL));
    s.strokes(area(CLOSE.x + 11.5, CLOSE.y + 11.5, 11.0, 11.0), CROSS, 1.8, neon::IVORY);
}

/// The ground of what is chosen: a lifted box, the accent at its side.
fn chosen(s: &mut Scene, a: Area) {
    s.rect(a, 6.0, Paint::Solid(neon::CARD_LIFT));
    s.rect(area(a.x, a.y + 8.0, 3.0, a.h - 16.0), 1.5, Paint::Solid(neon::ACCENT));
}

fn sidebar(s: &mut Scene, v: &View) {
    s.rect(area(SIDE, HEADER + 10.0, 1.0, DETAIL.y - HEADER - 26.0), 0.0, Paint::Solid(neon::LINE_SOFT));
    for (i, &(icon, name, active)) in v.categories.iter().enumerate() {
        let a = category_area(i, v.categories.len());
        let middle = a.y + a.h / 2.0;
        if active {
            chosen(s, a);
        }
        let (weight, colour, ink) = if active { (Weight::Semibold, neon::IVORY, neon::LINK) } else { (Weight::Medium, neon::DIM, neon::DIM) };
        if let Some(path) = ICONS.get(icon) {
            s.icon(a.x + 20.0, middle, 17.0, path, ink);
        }
        label(s, a.x + 37.0, middle, name, 13.5, weight, colour, a.w - 40.0);
    }
}

/// The value as a drawing, its middle at `y`.
fn graph(s: &mut Scene, r: &RowView, y: f32) {
    let live = r.changed || r.editing;
    let lit = if live { neon::PINK } else { neon::STEEL };
    match r.graph {
        Graph::Steps(n, at) => {
            let pitch = (VALUE_W / n as f32).min(20.0);
            let x = |i: usize| VALUE + (i as f32 - (n - 1) as f32 / 2.0) * pitch;
            s.rect(area(x(0), y - 0.5, x(n - 1) - x(0), 1.0), 0.0, Paint::Solid(neon::LINE));
            for i in 0..n {
                if at == Some(i) {
                    s.rhombus([x(i), y], 5.0, lit);
                } else {
                    s.rhombus([x(i), y], 4.0, neon::STEEL);
                    s.rhombus([x(i), y], 2.2, neon::GROUND);
                }
            }
        }
        Graph::Bar(part) => {
            let track = area(VALUE - 64.0, y - 2.0, 128.0, 4.0);
            let x = track.x + track.w * part.clamp(0.0, 1.0);
            s.rect(track, Corner::Cut(2.0), Paint::Solid(neon::LINE));
            s.rect(area(track.x, track.y, x - track.x, track.h), Corner::Cut(2.0), if live { Paint::Horizontal(neon::ACCENT, neon::ACCENT_END) } else { Paint::Horizontal(neon::STEEL_DARK, neon::STEEL) });
            s.rhombus([x, y], 5.5, if live { neon::IVORY } else { neon::STEEL_LIGHT });
        }
        _ => {}
    }
}

/// A switch: a rhombus at the right end of its lit way, or at the left one of a dark way.
fn switch(s: &mut Scene, x: f32, y: f32, on: bool, live: bool) {
    let a = area(x, y - 8.0, 36.0, 16.0);
    let ground = match (on, live) {
        (true, true) => Paint::Solid(neon::ACCENT),
        (true, false) => Paint::Solid(neon::STEEL_DARK),
        _ => Paint::Solid(neon::CONTROL_LIFT),
    };
    s.rect(a, Corner::Cut(8.0), ground);
    s.rhombus([if on { a.x + a.w - 8.0 } else { a.x + 8.0 }, y], 6.0, if on { neon::IVORY } else { neon::STEEL });
}

fn row(s: &mut Scene, a: Area, r: &RowView, selected: bool) {
    let middle = a.y + a.h / 2.0;
    let corner = Corner::Slash(11.0);
    if selected {
        chosen(s, a);
        if r.editing {
            s.border(a, corner, neon::ACCENT, 1.0);
        }
    } else {
        s.rect(a, corner, Paint::Solid(neon::CARD));
    }
    if r.changed {
        s.rhombus([a.x + 11.0, middle], 4.0, neon::PINK);
    }
    let (weight, colour) = if selected { (Weight::Semibold, neon::IVORY) } else { (Weight::Medium, neon::TEXT) };
    let below = match r.badge {
        Some(Badge::Pending(text)) => Some((text, neon::AMBER)),
        Some(Badge::Locked(text)) => Some((text, neon::DIM)),
        Some(Badge::Note(text)) => Some((text, neon::LINK)),
        _ => None,
    };
    let room = ARROW_LEFT - a.x - 24.0;
    if let Some((text, ink)) = below {
        s.text_max(a.x + 22.0, middle - 8.0, r.label.as_str(), 15.0, weight, colour, room);
        s.text_max(a.x + 22.0, middle + 11.0, text, 11.5, Weight::Bold, ink, room);
    } else {
        label(s, a.x + 22.0, middle, &r.label, 15.0, weight, colour, room);
    }
    let ink = if r.quiet && !r.editing { neon::DIM } else { neon::IVORY };
    let value = |s: &mut Scene, x: f32, y: f32, align: Align, max: f32| {
        s.items.push(Item::Text { x, y, text: r.value.clone(), size: 14.5, weight: Weight::Semibold, colour: ink, align, max });
    };
    match r.graph {
        Graph::Switch(on) => {
            const GAP: f32 = 9.0;
            let wide = (scene::width_of(&r.value, 14.5, Weight::Semibold, 0.0, 1.0) + 1.0).min(VALUE_W - 36.0 - GAP);
            let x = VALUE - (36.0 + GAP + wide) / 2.0;
            switch(s, x, middle, on, r.changed || r.editing);
            value(s, x + 36.0 + GAP, middle, Align::Left, VALUE_W - 36.0 - GAP);
        }
        Graph::Steps(..) | Graph::Bar(_) => {
            value(s, VALUE, middle - 8.0, Align::Center, VALUE_W);
            graph(s, r, middle + 13.0);
        }
        Graph::Key => {
            const MOST: f32 = ARROW_RIGHT + ARROW_W - ARROW_LEFT;
            let wide = (scene::width_of(&r.value, 14.5, Weight::Semibold, 0.0, 1.0) + 26.0).clamp(44.0, MOST);
            let cap = area(ARROW_RIGHT + ARROW_W - wide, middle - 14.0, wide, 28.0);
            s.rect(cap, Corner::Round(4.0), Paint::Solid(neon::CONTROL_LIFT));
            if r.editing {
                s.border(cap, Corner::Round(4.0), neon::ACCENT, 1.0);
            }
            value(s, cap.x + wide / 2.0, middle, Align::Center, wide - 16.0);
        }
        // (It leads somewhere.)
        Graph::None if r.value == "\u{203A}" => s.strokes(area(ARROW_RIGHT + ARROW_W / 2.0 - 5.5, middle - 5.5, 11.0, 11.0), AFTER, 2.0, neon::IVORY),
        Graph::None if r.arrows => value(s, VALUE, middle, Align::Center, VALUE_W),
        Graph::None => value(s, ARROW_RIGHT + ARROW_W - 6.0, middle, Align::Right, ARROW_RIGHT + ARROW_W - ARROW_LEFT - 6.0),
    }
    if r.arrows {
        let ink = if r.editing { neon::PINK } else if selected { neon::IVORY } else { neon::STEEL };
        for (x, lines) in [(ARROW_LEFT, BEFORE), (ARROW_RIGHT, AFTER)] {
            s.strokes(area(x + ARROW_W / 2.0 - 5.5, middle - 5.5, 11.0, 11.0), lines, 2.0, ink);
        }
    }
    match r.badge {
        Some(Badge::Restart | Badge::Pending(_)) => s.strokes(area(MARK - 6.0, middle - 6.0, 12.0, 12.0), AGAIN, 1.5, neon::AMBER),
        Some(Badge::Locked(_)) => s.strokes(area(MARK - 5.0, middle - 6.0, 10.0, 12.0), LOCK, 1.5, neon::STEEL),
        _ => {}
    }
}

fn detail(s: &mut Scene, v: &View) {
    let a = DETAIL;
    s.rect(a, Corner::Slash(6.0), Paint::Solid(neon::CARD));
    let (x, room) = (a.x + 20.0, a.w - 40.0);
    s.rhombus([x + 5.0, a.y + 23.0], 4.0, neon::ACCENT);
    // The value in full: the row has less room for it.
    let name = scene::width_of(&v.name, 16.5, Weight::Semibold, 0.0, 1.0).min(room - 18.0);
    s.text_max(x + 18.0, a.y + 23.0, v.name.as_str(), 16.5, Weight::Semibold, neon::IVORY, room - 18.0);
    if room - 18.0 - name > 90.0 {
        s.text_max(x + 18.0 + name + 14.0, a.y + 23.5, v.value.as_str(), 14.5, Weight::Semibold, neon::TEXT, room - 18.0 - name - 14.0);
    }
    s.items.push(Item::Paragraph { x, y: a.y + 51.0, width: room, pitch: 20.0, lines: 5, text: v.about.clone(), size: 14.5, colour: neon::TEXT });
    // (Under the text, however long that is.)
    let lines = scene::wrap(&v.about, 14.5, Weight::Regular, room * 0.97, 5, 1.0).len().clamp(3, 5) as f32;
    let under = a.y + 61.0 + 20.0 * lines;
    let restart = v.effect.1 == neon::AMBER;
    if restart {
        s.strokes(area(x, under - 6.0, 12.0, 12.0), AGAIN, 1.5, neon::AMBER);
    }
    s.text_max(if restart { x + 19.0 } else { x }, under, v.effect.0.as_str(), 13.5, Weight::Semibold, v.effect.1, room - 19.0);
    s.items.push(Item::Paragraph { x, y: under + 24.0, width: room, pitch: 18.0, lines: 2, text: v.status.0.clone(), size: 13.5, colour: v.status.1 });
}

fn footer(s: &mut Scene, v: &View) {
    // As many to a line as go in it.
    const FROM: f32 = 48.0;
    let wide = |text: &str, size, weight| scene::width_of(text, size, weight, 0.0, 1.0);
    let mut lines: Vec<(f32, Vec<Part>)> = vec![(0.0, Vec::new())];
    for &(key, what) in &v.hints {
        let need = wide(key, 12.0, Weight::Semibold) + 15.6 + wide(what, 13.0, Weight::Regular) + 34.0;
        if lines.last().is_some_and(|l| l.0 > 0.0 && l.0 + need > WIDTH - FROM - 14.0) {
            lines.push((0.0, Vec::new()));
        }
        if let Some((used, parts)) = lines.last_mut() {
            *used += need;
            parts.push(Part::Key { text: key.into(), size: 12.0 });
            parts.push(Part::Text { text: what.into(), size: 13.0, weight: Weight::Regular, colour: neon::DIM, spacing: 0.0 });
            parts.push(Part::Gap(6.0));
        }
    }
    let first = if lines.len() > 1 { 907.0 } else { 919.0 };
    for (i, (_, parts)) in lines.into_iter().enumerate() {
        s.flow(FROM, first + 24.0 * i as f32, Align::Left, 7.0, parts);
    }
}

pub(crate) fn draw(v: &View) -> Scene {
    let mut s = Scene::new(WIDTH, HEIGHT);
    let all = area(0.0, 0.0, WIDTH, HEIGHT);
    s.rect(all, 0.0, Paint::Solid(neon::GROUND));
    s.border(all, 0.0, neon::LINE, 1.0);
    s.rect(area(0.0, HEADER, WIDTH, 1.0), 0.0, Paint::Solid(neon::LINE_SOFT));
    header(&mut s, v);
    sidebar(&mut s, v);
    // The count first: the title ends where it begins.
    let mut room = ROW_W - 8.0;
    if v.total > 0 {
        s.text(ROW_X + ROW_W - 2.0, 133.0, format!("{} / {}", v.selected + 1, v.total), 13.0, Weight::Semibold, neon::DIM, Align::Right);
        room -= 70.0;
    }
    s.text_max(ROW_X + 2.0, 132.0, v.title, 21.0, Weight::Display, neon::IVORY, room);
    s.text_max(ROW_X + 2.0, 155.0, v.about_title, 13.0, Weight::Regular, neon::DIM, ROW_W - 8.0);
    for (slot, r) in v.rows.iter().enumerate() {
        row(&mut s, row_area(slot, v.rows.len()), r, v.first + slot == v.selected);
    }
    if v.total > VISIBLE {
        let track = area(702.0, ROW_AT, 3.0, ROW_PITCH * VISIBLE as f32 - 4.0);
        s.rect(track, 0.0, Paint::Solid(neon::LINE));
        let part = VISIBLE as f32 / v.total as f32;
        let at = v.first as f32 / v.total as f32;
        s.rect(area(track.x, track.y + track.h * at, track.w, track.h * part), 1.5, Paint::Solid(neon::ACCENT));
    }
    detail(&mut s, v);
    footer(&mut s, v);
    s
}
