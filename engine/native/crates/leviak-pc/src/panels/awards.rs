//! The achievements' page over the whole picture, as [`crate::achievements`] fills it. (Darner's `overlay/hub.rs`, GPL-3.0-or-later.) Laid out on
//! 1920 x 1080 and scaled: title and tabs at the top, eight rows a page on the left with a bar, the chosen one on the right with its picture,
//! all progress under it, and the buttons at the bottom. Behind it a picture ([`set_background`]) or the pause menu's colours.

use std::sync::{Arc, Mutex};

use super::f1::overlay::dfont::{Canvas, Face, Rgb, mix};
use super::awards_glyphs as glyphs;
use super::leviak::theme::neon;

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HubRow {
    /// The achievement's index (id - 1), for its picture.
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) points: u32,
    /// The share of players who have it ("35.4%"), and whether that makes it rare.
    pub(crate) share: String,
    pub(crate) rare: bool,
    pub(crate) unlocked: bool,
    pub(crate) pinned: bool,
}

/// The selected achievement, on the right.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HubDetail {
    /// The achievement's index (id - 1), for its picture.
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) description: String,
    /// "Unlocked" or "Locked".
    pub(crate) status: String,
    pub(crate) unlocked: bool,
    pub(crate) points: u32,
    /// "35.4% of players".
    pub(crate) share: String,
    /// The unlock date, or the percent reached while locked (may be empty).
    pub(crate) note: String,
}

/// What the hub shows, in the reader's language.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HubView {
    pub(crate) title: String,
    pub(crate) tabs: Vec<String>,
    pub(crate) tab: usize,
    /// "54 achievements" (and the order, when it is not the title's) and "12 unlocked", over the list.
    pub(crate) count_left: String,
    pub(crate) count_right: String,
    /// The rows of the page shown, and which of them is selected.
    pub(crate) rows: Vec<HubRow>,
    pub(crate) selected: usize,
    /// The page shown and how many there are (the scroll bar).
    pub(crate) page: usize,
    pub(crate) pages: usize,
    /// "3 / 54" under the list, or the empty text.
    pub(crate) counter: String,
    pub(crate) empty: Option<String>,
    pub(crate) detail: Option<HubDetail>,
    pub(crate) progress_label: String,
    /// 0..=1.
    pub(crate) progress: f32,
    pub(crate) score: String,
    pub(crate) score_label: String,
    pub(crate) earned: String,
    pub(crate) earned_label: String,
    /// The footer: the captions of the order, of the primary action (pin/unpin) and of Back.
    pub(crate) sort: String,
    pub(crate) primary: Option<String>,
    pub(crate) back: String,
    /// Pad prompts (LB, RB, A, B) as Xbox or PlayStation buttons, or keys (Q, E, Enter, Esc).
    pub(crate) prompts: Prompts,
    /// A line under the list (a save failure), may be empty.
    pub(crate) note: String,
}

/// What the prompts show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Prompts {
    #[default]
    Keys,
    Xbox,
    PlayStation,
}

/// The prompts the page uses; the first four have pictures.
#[derive(Clone, Copy)]
enum Button {
    Prev,
    Next,
    Select,
    Back,
    Sort,
}

impl Prompts {
    fn key(self, b: Button) -> &'static str {
        match b {
            Button::Prev => "Q",
            Button::Next => "E",
            Button::Select => "Enter",
            Button::Back => "Esc",
            Button::Sort => "Space",
        }
    }

    /// The button's picture, straight-alpha BGRA `glyphs::SIDE` square; none for keys and for Sort's.
    fn glyph(self, b: Button) -> Option<&'static [u8]> {
        static DECODED: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
        let all = DECODED.get_or_init(|| {
            [glyphs::XB_LB, glyphs::XB_RB, glyphs::XB_A, glyphs::XB_B, glyphs::PS_LB, glyphs::PS_RB, glyphs::PS_A, glyphs::PS_B]
                .iter()
                .map(|rle| glyphs::decode(rle))
                .collect()
        });
        let set = match self {
            _ if matches!(b, Button::Sort) => return None,
            Prompts::Keys => return None,
            Prompts::Xbox => 0,
            Prompts::PlayStation => 4,
        };
        all.get(set + b as usize).map(Vec::as_slice)
    }
}

/// The background picture: width, height and BGR pixels.
type Picture = (u32, u32, Arc<Vec<u8>>);

static BACKGROUND: Mutex<Option<Picture>> = Mutex::new(None);
/// The background scaled to the last output size painted.
static SCALED: Mutex<Option<((u32, u32), Arc<Vec<u8>>)>> = Mutex::new(None);

/// Sets the page's background picture (`w` x `h` BGR).
pub(crate) fn set_background(w: u32, h: u32, bgr: Vec<u8>) {
    if w == 0 || h == 0 || bgr.len() != (w * h * 3) as usize {
        return;
    }
    *BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()) = Some((w, h, Arc::new(bgr)));
    *SCALED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The background scaled to cover `w` x `h` (cut at the sides or top and bottom), once a size.
fn background_for(w: u32, h: u32) -> Option<Arc<Vec<u8>>> {
    let (sw, sh, src) = BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let mut scaled = SCALED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((size, px)) = scaled.as_ref()
        && *size == (w, h)
    {
        return Some(px.clone());
    }
    let px = Arc::new(cover(&src, sw, sh, w, h));
    *scaled = Some(((w, h), px.clone()));
    Some(px)
}

/// `src` (`sw` x `sh` BGR) scaled, bilinear, to cover `w` x `h`, centred.
fn cover(src: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let s = (w as f32 / sw as f32).max(h as f32 / sh as f32);
    let (ox, oy) = ((sw as f32 * s - w as f32) / 2.0, (sh as f32 * s - h as f32) / 2.0);
    let mut out = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        let v = ((y as f32 + 0.5 + oy) / s - 0.5).clamp(0.0, (sh - 1) as f32);
        let (v0, fv) = (v as u32, v.fract());
        let v1 = (v0 + 1).min(sh - 1);
        for x in 0..w {
            let u = ((x as f32 + 0.5 + ox) / s - 0.5).clamp(0.0, (sw - 1) as f32);
            let (u0, fu) = (u as u32, u.fract());
            let u1 = (u0 + 1).min(sw - 1);
            let at = |uu: u32, vv: u32, c: u32| f32::from(src[((vv * sw + uu) * 3 + c) as usize]);
            for c in 0..3 {
                let top = at(u0, v0, c) * (1.0 - fu) + at(u1, v0, c) * fu;
                let low = at(u0, v1, c) * (1.0 - fu) + at(u1, v1, c) * fu;
                out[((y * w + x) * 3 + c) as usize] = (top * (1.0 - fv) + low * fv).round() as u8;
            }
        }
    }
    out
}

/// The pictures, by index: `ICON_SIDE` square straight-alpha BGRA, set once read.
static ICONS: Mutex<Option<Arc<Vec<Option<Vec<u8>>>>>> = Mutex::new(None);
/// The pictures' side in pixels.
pub(crate) const ICON_SIDE: u32 = 128;

/// Sets the achievements' pictures (index = id - 1; `None` draws a mark instead).
pub(crate) fn set_icons(icons: Vec<Option<Vec<u8>>>) {
    *ICONS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(icons));
}

fn icons() -> Option<Arc<Vec<Option<Vec<u8>>>>> {
    ICONS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How high the pad's buttons are beside the tabs and in the foot, a little over the keys.
const TAB_PAD: f32 = 27.0;
const FOOT_PAD: f32 = 30.0;
const GRID: (f32, f32) = (1920.0, 1080.0);

/// A colour of the menus' ([`neon`]), in the theme.
fn of(colour: super::leviak::theme::Rgb) -> Rgb {
    let [r, g, b] = super::leviak::theme::shown(colour);
    (r, g, b)
}

fn fg() -> Rgb {
    of(neon::IVORY)
}

fn muted() -> Rgb {
    of(neon::DIM)
}

fn accent() -> Rgb {
    of(neon::LINK)
}

/// The gradient's corners: top left, top right, bottom left, bottom right.
fn corners() -> [Rgb; 4] {
    [neon::CARD, neon::CARD, neon::GROUND, neon::GROUND].map(of)
}

/// Where the grid lands on the output: scale and offset.
#[derive(Clone, Copy)]
struct Fit {
    s: f32,
    x: f32,
    y: f32,
}

impl Fit {
    fn new(w: u32, h: u32) -> Fit {
        let s = (w as f32 / GRID.0).min(h as f32 / GRID.1);
        Fit { s, x: (w as f32 - GRID.0 * s) / 2.0, y: (h as f32 - GRID.1 * s) / 2.0 }
    }

    fn px(self, v: f32) -> f32 {
        v * self.s
    }

    fn at(self, x: f32, y: f32) -> (i32, i32) {
        ((self.x + x * self.s).round() as i32, (self.y + y * self.s).round() as i32)
    }

    fn rect(self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let (x0, y0) = (self.x + x * self.s, self.y + y * self.s);
        (x0, y0, x0 + w * self.s, y0 + h * self.s)
    }

    fn face(self, size: f32, bold: bool) -> Face {
        Face::ui((size * self.s).round().max(9.0) as u32, bold)
    }
}

struct Paint {
    c: Canvas,
    f: Fit,
}

impl Paint {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, col: Rgb, alpha: f32) {
        let r = self.f.rect(x, y, w, h);
        let radius = self.f.px(radius);
        self.c.round_rect(r, radius, col, col, alpha, None);
    }

    /// Text in a box: left, centred or right; shrunk (then cut) to fit its width; centred
    /// in the box's height.
    /// The picture of achievement `index` in a square box, or `false` when there is none.
    fn picture(&mut self, icons: Option<&[Option<Vec<u8>>]>, index: usize, x: f32, y: f32, size: f32, radius: f32, dim: bool) -> bool {
        let Some(Some(bgra)) = icons.and_then(|i| i.get(index)) else { return false };
        let (x0, y0, x1, _) = self.f.rect(x, y, size, size);
        self.c.image(bgra, ICON_SIDE, (x0, y0, x1 - x0), self.f.px(radius), dim);
        true
    }

    fn text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, col: Rgb, bold: bool, align: Align) {
        if s.is_empty() {
            return;
        }
        let room = self.f.px(w) as i32;
        let mut face = self.f.face(size, bold);
        let width = self.c.text_width(s, face);
        if width > room && width > 0 {
            let mut smaller = (size * room as f32 / width as f32).max(12.0);
            face = self.f.face(smaller, bold);
            // (Letters do not shrink quite evenly: a long word may still be a little too wide.)
            while smaller > 12.0 && self.c.text_width(s, face) > room {
                smaller -= 1.0;
                face = self.f.face(smaller, bold);
            }
        }
        let fits = self.c.fitted(s, face, room);
        #[cfg(test)]
        if fits.len() < s.len() {
            tests::CUT.with_borrow_mut(|cut| cut.push(s.to_owned()));
        }
        let s = fits.to_owned();
        let (tw, th) = self.c.text_size(&s, face);
        let (left, top) = self.f.at(x, y);
        let ty = top + (self.f.px(h) as i32 - th) / 2;
        let tx = match align {
            Align::Left => left,
            Align::Centre => left + (room - tw) / 2,
            Align::Right => left + room - tw,
        };
        self.c.text(tx, ty, &s, face, col, 0);
    }

    /// Text wrapped on words into `lines` lines at most, centred.
    fn wrapped(&mut self, s: &str, x: f32, y: f32, w: f32, line_h: f32, lines: usize, size: f32, col: Rgb) {
        let face = self.f.face(size, false);
        let room = self.f.px(w) as i32;
        let mut out: Vec<String> = Vec::new();
        let mut line = String::new();
        for word in s.split_whitespace() {
            let tried = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if self.c.text_width(&tried, face) <= room || line.is_empty() {
                line = tried;
            } else {
                out.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
        if out.len() > lines {
            #[cfg(test)]
            tests::CUT.with_borrow_mut(|cut| cut.push(s.to_owned()));
            out.truncate(lines);
            if let Some(last) = out.last_mut() {
                last.push('…');
            }
        }
        for (i, l) in out.iter().enumerate() {
            self.text(l, x, y + i as f32 * line_h, w, line_h, size, col, false, Align::Centre);
        }
    }

    /// Prompt `b` with its left edge at `x`, centred on `mid`: the pad's button
    /// picture `pad` high, or a key cap `key_h` high. Returns its width.
    fn prompt(&mut self, prompts: Prompts, b: Button, x: f32, mid: f32, pad: f32, key_h: f32) -> f32 {
        if let Some(bgra) = prompts.glyph(b) {
            let (x0, y0, x1, _) = self.f.rect(x, mid - pad / 2.0, pad, pad);
            self.c.image(bgra, glyphs::SIDE, (x0, y0, x1 - x0), 0.0, false);
            return pad;
        }
        if prompts != Prompts::Keys {
            self.left_button(prompts, x, mid, pad);
            return pad;
        }
        let key = prompts.key(b);
        let w = if key.chars().count() > 2 { 48.0 } else { 31.0 };
        self.badge(x, mid - key_h / 2.0, w, key_h, key);
        w
    }

    /// The left of a pad's four buttons (X, or the square), drawn to match the pictures of the others.
    fn left_button(&mut self, prompts: Prompts, x: f32, mid: f32, side: f32) {
        let white = (0xFF, 0xFF, 0xFF);
        self.rect(x, mid - side / 2.0, side, side, side / 2.0, white, 1.0);
        if prompts == Prompts::Xbox {
            return self.text("X", x, mid - side / 2.0, side, side, side * 0.72, (0, 0, 0), true, Align::Centre);
        }
        let (edge, line) = (side * 0.46, side * 0.09);
        let at = |inset: f32| (x + (side - edge) / 2.0 + inset, mid - edge / 2.0 + inset, edge - 2.0 * inset);
        for (inset, col) in [(0.0, (0, 0, 0)), (line, white)] {
            let (x, y, w) = at(inset);
            self.rect(x, y, w, w, 0.0, col, 1.0);
        }
    }

    /// A key cap with its name.
    fn badge(&mut self, x: f32, y: f32, w: f32, h: f32, key: &str) {
        self.rect(x, y, w, h, 5.0, of(neon::LINE), 1.0);
        self.rect(x + 1.5, y + 1.5, w - 3.0, h - 3.0, 3.7, of(neon::CONTROL_LIFT), 1.0);
        let size = if key.chars().count() > 2 { 12.0 } else { 16.0 };
        self.text(key, x + 2.0, y, w - 4.0, h, size, fg(), true, Align::Centre);
    }
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Centre,
    Right,
}

/// The tabs' left edges and widths on the grid.
fn tab_boxes(n: usize) -> Vec<(f32, f32)> {
    let mut x = 92.0;
    (0..n)
        .map(|_| {
            let b = (x, 180.0);
            x += 186.0;
            b
        })
        .collect()
}

fn background(p: &mut Paint) {
    let (w, h) = (p.c.width, p.c.height);
    if let Some(bgr) = background_for(w, h) {
        p.c.fill_bgr(&bgr);
        return;
    }
    let band = 6u32;
    let mut y = 0;
    while y < h {
        let t = (y as f32 + band as f32 / 2.0) / h as f32;
        let left = mix(corners()[0], corners()[2], t);
        let right = mix(corners()[1], corners()[3], t);
        p.c.shade((0.0, y as f32, w as f32, (y + band).min(h) as f32), left, right, 1.0, 1.0);
        y += band;
    }
}

/// The page for a picture of that size; none on one too small to read it.
pub(super) fn paint(v: &HubView, [w, h]: [u32; 2]) -> Option<super::Pane> {
    let f = Fit::new(w, h);
    if f.s < 0.3 {
        return None;
    }
    let mut p = Paint { c: Canvas::new(w, h)?, f };
    p.c.clear(corners()[2]);
    background(&mut p);
    let icons = icons();
    let icons = icons.as_deref().map(Vec::as_slice);

    // Title and tabs.
    p.text(&crate::achievements::upper(&v.title), 46.0, 25.0, 1000.0, 54.0, 36.0, fg(), true, Align::Left);
    p.prompt(v.prompts, Button::Prev, 45.0, 116.5, TAB_PAD, 23.0);
    let boxes = tab_boxes(v.tabs.len());
    for (i, (label, &(x, tw))) in v.tabs.iter().zip(&boxes).enumerate() {
        let active = i == v.tab;
        if active {
            p.rect(x, 98.0, tw, 37.0, 4.0, of(neon::CARD_LIFT), 1.0);
            p.rect(x, 133.0, tw, 2.0, 0.0, of(neon::ACCENT), 1.0);
        } else {
            p.rect(x, 98.0, tw, 37.0, 4.0, of(neon::CONTROL), 1.0);
        }
        let col = if active { fg() } else { muted() };
        p.text(&crate::achievements::upper(label), x + 11.0, 98.0, tw - 22.0, 37.0, 21.0, col, true, Align::Centre);
    }
    let after = boxes.last().map_or(92.0, |&(x, tw)| x + tw + 12.0);
    p.prompt(v.prompts, Button::Next, after, 116.5, TAB_PAD, 23.0);

    // The list.
    p.text(&v.count_left, 47.0, 172.0, 460.0, 34.0, 21.0, fg(), true, Align::Left);
    p.text(&v.count_right, 500.0, 172.0, 306.0, 34.0, 18.0, muted(), false, Align::Right);
    if let Some(empty) = &v.empty {
        p.text(empty, 47.0, 221.0, 759.0, 78.0, 25.0, muted(), false, Align::Left);
    }
    for (slot, row) in v.rows.iter().enumerate() {
        let y = 221.0 + slot as f32 * 84.0;
        let selected = slot == v.selected;
        if selected {
            p.rect(47.0, y, 759.0, 78.0, 6.0, of(neon::CARD_LIFT), 1.0);
            p.rect(47.0, y + 14.0, 4.0, 50.0, 2.0, of(neon::ACCENT), 1.0);
        } else {
            p.rect(47.0, y, 759.0, 78.0, 6.0, of(neon::CARD), 1.0);
        }
        let (fg, muted) = (fg(), muted());
        // The mark where the art would be: filled when unlocked.
        let mark = if row.unlocked { accent() } else { muted };
        p.rect(59.0, y + 13.0, 52.0, 52.0, 6.0, of(neon::CONTROL), 1.0);
        if !p.picture(icons, row.index, 59.0, y + 13.0, 52.0, 6.0, !row.unlocked) {
            p.rect(71.0, y + 25.0, 28.0, 28.0, 14.0, mark, if row.unlocked { 1.0 } else { 0.45 });
        }
        p.text(&row.name, 126.0, y, 527.0, 78.0, 25.0, fg, true, Align::Left);
        if row.pinned {
            p.rect(663.0, y + 33.0, 12.0, 12.0, 6.0, muted, 1.0);
        }
        p.text(if row.unlocked { "✓" } else { "•" }, 695.0, y, 30.0, 78.0, 22.0, if row.unlocked { accent() } else { muted }, true, Align::Centre);
        p.text(&format!("{} G", row.points), 733.0, y + 9.0, 56.0, 32.0, 20.0, muted, false, Align::Right);
        let share = if row.rare && !selected { accent() } else { muted };
        p.text(&row.share, 733.0, y + 41.0, 56.0, 26.0, 17.0, share, row.rare, Align::Right);
    }
    if v.pages > 1 {
        p.rect(823.0, 221.0, 4.0, 670.0, 2.0, of(neon::CONTROL_LIFT), 1.0);
        let thumb = (670.0 / v.pages as f32).max(36.0);
        let offset = (670.0 - thumb) * v.page as f32 / (v.pages - 1).max(1) as f32;
        p.rect(823.0, 221.0 + offset, 4.0, thumb, 2.0, of(neon::STEEL_DARK), 1.0);
    }
    p.text(&v.counter, 47.0, 919.0, 500.0, 48.0, 27.0, fg(), false, Align::Left);
    if !v.note.is_empty() {
        p.text(&v.note, 47.0, 970.0, 759.0, 28.0, 17.0, accent(), false, Align::Left);
    }

    // The selected one.
    if let Some(d) = &v.detail {
        p.rect(1254.0, 224.0, 260.0, 260.0, 9.0, (0x04, 0x00, 0x0E), 0.3);
        p.rect(1266.0, 230.0, 236.0, 236.0, 6.0, of(neon::CONTROL), 1.0);
        if !p.picture(icons, d.index, 1266.0, 230.0, 236.0, 6.0, !d.unlocked) {
            let mark = if d.unlocked { accent() } else { muted() };
            p.rect(1324.0, 288.0, 120.0, 120.0, 60.0, mark, if d.unlocked { 1.0 } else { 0.35 });
            p.text(&format!("{}", d.points), 1324.0, 318.0, 120.0, 40.0, 38.0, if d.unlocked { of(neon::GROUND) } else { fg() }, true, Align::Centre);
            p.text("G", 1324.0, 356.0, 120.0, 26.0, 20.0, if d.unlocked { of(neon::GROUND) } else { fg() }, true, Align::Centre);
        }
        p.text(&crate::achievements::upper(&d.name), 909.0, 486.0, 950.0, 60.0, 36.0, fg(), true, Align::Centre);
        p.wrapped(&d.description, 915.0, 548.0, 938.0, 31.0, 2, 23.0, muted());
        let status = format!("{} {}    {} G    {}", if d.unlocked { "✓" } else { "•" }, d.status, d.points, d.share);
        p.text(&status, 909.0, 622.0, 950.0, 40.0, 22.0, if d.unlocked { accent() } else { muted() }, true, Align::Centre);
        p.text(&d.note, 909.0, 662.0, 950.0, 38.0, 17.0, muted(), false, Align::Centre);
    }

    // Overall progress and gamerscore.
    p.text(&crate::achievements::upper(&v.progress_label), 908.0, 733.0, 850.0, 50.0, 28.0, fg(), true, Align::Left);
    p.text(&format!("{:.0}%", v.progress * 100.0), 1730.0, 733.0, 144.0, 50.0, 28.0, accent(), true, Align::Right);
    p.rect(908.0, 792.0, 966.0, 6.0, 3.0, of(neon::CONTROL_LIFT), 1.0);
    if v.progress > 0.0 {
        p.rect(908.0, 792.0, (966.0 * v.progress).max(6.0), 6.0, 3.0, of(neon::ACCENT), 1.0);
    }
    p.rect(910.0, 836.0, 29.0, 29.0, 14.5, accent(), 1.0);
    p.rect(912.5, 838.5, 24.0, 24.0, 12.0, of(neon::CARD), 1.0);
    p.text("G", 910.0, 835.0, 29.0, 30.0, 18.0, accent(), true, Align::Centre);
    p.text(&v.score, 949.0, 822.0, 291.0, 56.0, 31.0, fg(), true, Align::Left);
    p.text(&v.score_label, 908.0, 873.0, 332.0, 30.0, 18.0, muted(), false, Align::Left);
    p.text(&v.earned, 1250.0, 822.0, 332.0, 56.0, 31.0, fg(), true, Align::Left);
    p.text(&v.earned_label, 1250.0, 873.0, 332.0, 30.0, 18.0, muted(), false, Align::Left);

    // The footer, right-aligned: [primary] [badge]   [back] [badge].
    let mut right = 1866.0;
    let mut item = |p: &mut Paint, caption: &str, b: Button| {
        let bw = if v.prompts == Prompts::Keys { if v.prompts.key(b).chars().count() > 2 { 48.0 } else { 31.0 } } else { 42.0 };
        let face = p.f.face(24.0, true);
        let tw = (p.c.text_width(caption, face) as f32 / p.f.s).ceil().clamp(1.0, 480.0) + 4.0;
        let bx = right - bw;
        p.prompt(v.prompts, b, bx, 1036.0, FOOT_PAD, 29.0);
        p.text(caption, bx - 11.0 - tw, 1036.0 - 22.5, tw, 42.0, 24.0, fg(), true, Align::Right);
        right = bx - 11.0 - tw - 20.0;
    };
    item(&mut p, &v.back, Button::Back);
    if let Some(primary) = &v.primary {
        item(&mut p, primary, Button::Select);
    }
    item(&mut p, &v.sort, Button::Sort);
    let texel = |[r, g, b, a]: [u8; 4]| u32::from_le_bytes([b, g, r, a]);
    Some(super::Pane { at: [0, 0], size: [w, h], texels: p.c.rgba(corners()[2], 0xFF).into_iter().map(texel).collect(), glass: None, part_of: None })
}

#[cfg(test)]
mod tests {
    thread_local! {
        /// The texts that did not fit their place and were cut, on this thread.
        pub(super) static CUT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Every language's names and descriptions fit where the page puts them, and every letter of every text is in the face it is drawn in.
    #[test]
    fn every_language_fits_the_page_and_has_its_letters() {
        use crate::achievements::{text_of, upper_in};
        use super::{Align, Canvas, fg, Face, Fit, Paint};
        let mut p = Paint { c: Canvas::new(1920, 1080).unwrap(), f: Fit::new(1920, 1080) };
        CUT.take();
        let mut missing = std::collections::BTreeSet::new();
        for (tag, _) in leviak_core::i18n::languages() {
            let mut see = |p: &mut Paint, text: &str| {
                for c in p.c.missing(text, Face::ui(25, false)) {
                    missing.insert(format!("{tag}: {c} (U+{:04X})", u32::from(c)));
                }
            };
            for id in 1..=54 {
                let name = text_of(tag, &format!("achievements.{id:02}.name"));
                let mut about = text_of(tag, &format!("achievements.{id:02}.desc"));
                if (46..=49).contains(&id) {
                    about = text_of(tag, "achievements.secret").replace("{0}", &about);
                }
                see(&mut p, &name);
                see(&mut p, &upper_in(tag, &name));
                see(&mut p, &about);
                p.text(&name, 126.0, 221.0, 527.0, 78.0, 25.0, fg(), true, Align::Left);
                p.text(&upper_in(tag, &name), 909.0, 486.0, 950.0, 60.0, 36.0, fg(), true, Align::Centre);
                p.wrapped(&about, 915.0, 548.0, 938.0, 31.0, 2, 23.0, fg());
            }
            for tab in ["all", "unlocked", "locked", "pinned", "rare"] {
                let label = upper_in(tag, &text_of(tag, &format!("achievements.hub.{tab}")));
                see(&mut p, &label);
                p.text(&label, 103.0, 98.0, 158.0, 37.0, 21.0, fg(), true, Align::Centre);
            }
            for (key, x, w, size) in [("count_unlocked", 500.0, 306.0, 18.0), ("gamerscore", 908.0, 332.0, 18.0), ("unlocked", 1250.0, 332.0, 18.0), ("pins_not_saved", 47.0, 759.0, 17.0)] {
                let label = text_of(tag, &format!("achievements.hub.{key}")).replace("{0}", "54");
                see(&mut p, &label);
                p.text(&label, x, 873.0, w, 30.0, size, fg(), false, Align::Left);
            }
            for key in ["achievements.title", "achievements.unlocked_on", "achievements.hub.share", "achievements.hub.empty", "achievements.hub.progress", "achievements.hub.sort", "achievements.hub.pin", "achievements.hub.unpin", "achievements.hub.back", "achievements.hub.locked_one", "achievements.hub.rarest", "achievements.hub.common", "achievements.hub.count"] {
                let label = text_of(tag, key);
                see(&mut p, &label);
                see(&mut p, &upper_in(tag, &label));
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
        let cut = CUT.take();
        assert!(cut.is_empty(), "{cut:#?}");
    }
    /// Pages and notices in every language as pictures, to be looked at: `LEVIAK_TEST_KEEP=<folder> cargo test -- --ignored see_every_language`.
    #[test]
    #[ignore = "writes pictures"]
    fn see_every_language() {
        let folder = std::path::PathBuf::from(std::env::var_os("LEVIAK_TEST_KEEP").expect("LEVIAK_TEST_KEEP"));
        std::fs::create_dir_all(&folder).unwrap();
        let bmp = |name: String, [w, h]: [u32; 2], texels: &[u32]| {
            let mut out = b"BM".to_vec();
            for n in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                out.extend_from_slice(&n.to_le_bytes());
            }
            texels.iter().for_each(|t| out.extend_from_slice(&t.to_le_bytes()));
            std::fs::write(folder.join(name), out).unwrap();
        };
        crate::achievements::language_chosen(Some("yes"));
        for (tag, _) in leviak_core::i18n::languages() {
            leviak_core::i18n::in_language(tag, || {
                let (view, notice) = crate::achievements::page::sample();
                let page = super::paint(&view, [1280, 720]).unwrap();
                bmp(format!("page-{tag}.bmp"), page.size, &page.texels);
                let (size, texels) = crate::panels::notice::sample(notice);
                bmp(format!("notice-{tag}.bmp"), size, &texels);
            });
        }
    }

    #[test]
    fn the_grid_fits_inside_any_output_and_is_centred() {
        let f = super::Fit::new(2560, 1440);
        assert!((f.s - 4.0 / 3.0).abs() < 1e-5 && f.x.abs() < 1e-3 && f.y.abs() < 1e-3);
        let wide = super::Fit::new(3440, 1440);
        assert!((wide.s - 4.0 / 3.0).abs() < 1e-5);
        assert!((wide.x - (3440.0 - 2560.0) / 2.0).abs() < 1e-3);
    }

    #[test]
    fn the_background_covers_the_output_and_keeps_its_middle() {
        // 4 x 2, left half black, right half white, onto 2 x 2: cut at the sides.
        let mut src = vec![0u8; 4 * 2 * 3];
        for y in 0..2 {
            for x in 2..4 {
                for c in 0..3 {
                    src[(y * 4 + x) * 3 + c] = 255;
                }
            }
        }
        let out = super::cover(&src, 4, 2, 2, 2);
        assert_eq!(out.len(), 2 * 2 * 3);
        assert!(out[0] < 128 && out[3] > 128, "{out:?}");
    }

    #[test]
    fn pad_prompts_have_pictures_and_keys_none() {
        use super::{Button, Prompts};
        for b in [Button::Prev, Button::Next, Button::Select, Button::Back] {
            assert!(Prompts::Xbox.glyph(b).is_some() && Prompts::PlayStation.glyph(b).is_some());
            assert!(Prompts::Keys.glyph(b).is_none());
        }
        assert!([Prompts::Keys, Prompts::Xbox, Prompts::PlayStation].iter().all(|p| p.glyph(Button::Sort).is_none()), "drawn, not another button's picture");
        assert_ne!(Prompts::Xbox.glyph(Button::Select), Prompts::PlayStation.glyph(Button::Select));
    }

    #[test]
    fn five_tabs_fit_left_of_the_chosen_ones_picture() {
        let b = super::tab_boxes(5);
        assert_eq!(b.len(), 5);
        assert!(b[4].0 + b[4].1 + 12.0 + super::TAB_PAD < 1254.0);
    }

    #[test]
    fn the_page_covers_the_picture() {
        let view = super::HubView {
            title: "Achievements".into(),
            tabs: ["All", "Unlocked", "Locked", "Pinned"].map(String::from).to_vec(),
            tab: 1,
            count_left: "54".into(),
            count_right: "1".into(),
            rows: vec![super::HubRow { index: 0, name: "One".into(), points: 5, share: "0.6%".into(), rare: true, unlocked: true, pinned: true }],
            selected: 0,
            page: 0,
            pages: 2,
            counter: "1 / 54".into(),
            empty: None,
            detail: None,
            progress_label: "Progress".into(),
            progress: 0.5,
            score: "5 / 1000".into(),
            score_label: String::new(),
            earned: "1 / 54".into(),
            earned_label: String::new(),
            sort: "Sort".into(),
            primary: Some("Pin".into()),
            back: "Back".into(),
            prompts: super::Prompts::Xbox,
            note: String::new(),
        };
        let pane = super::paint(&view, [1280, 720]).expect("a page");
        assert_eq!((pane.at, pane.size, pane.texels.len()), ([0, 0], [1280, 720], 1280 * 720));
        assert!(pane.texels.iter().all(|t| t >> 24 == 0xFF), "nothing of the game shows through");
        // (Between the mark at its left and the picture: 4 * 720 / 1080 from the row's edge.)
        let lift = crate::panels::leviak::theme::shown(crate::panels::leviak::theme::neon::CARD_LIFT);
        assert_eq!(pane.texels[173 * 1280 + 36] & 0xFF_FFFF, u32::from(lift[0]) << 16 | u32::from(lift[1]) << 8 | u32::from(lift[2]), "the chosen row");
        assert!(super::paint(&view, [320, 200]).is_none());
    }
}
