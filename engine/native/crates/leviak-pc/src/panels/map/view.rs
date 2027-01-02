//! What stands beside the ground on the map page: the list on the left, the card of what is chosen, and which key does what. Laid out in units of a
//! picture 1080 high, drawn as the F10 menu is ([`crate::panels::leviak::scene`]).

use leviak_core::i18n::text;

use super::ground::{Rgb, sign};
use crate::panels::awards::Prompts;
use crate::panels::leviak::scene::{self, Align, Area, Item, Paint, Scene, Weight, area};
use crate::panels::leviak::theme::neon;

/// How much of the ground a panel covers.
pub(super) const COVERS: f32 = 0.95;

/// The list on the left.
pub(super) const LIST: Area = area(24.0, 24.0, 392.0, 1032.0);
const TABS_AT: f32 = 84.0;
const TABS_H: f32 = 38.0;
const ROWS_AT: f32 = 138.0;
const PITCH: f32 = 52.0;
/// Rows seen at once.
pub(super) const ROWS: usize = 17;
/// The card of what is chosen: where its right upper corner is, and how wide it is.
pub(super) const CARD_AT: [f32; 2] = [24.0, 24.0];
pub(super) const CARD_W: f32 = 400.0;
const BUTTON_H: f32 = 44.0;
pub(super) const HINTS_H: f32 = 46.0;

/// A button of the keyboard or of the pad that the page names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Button {
    Confirm,
    Mark,
    Me,
    Back,
    Lists,
    Zoom,
    Move,
}

/// What stands on a button's picture.
enum Face {
    /// A round button: a letter, or lines in a box of 24 x 24.
    Letter(&'static str),
    Shape(&'static str),
    /// A key, a trigger or a stick, by its name.
    Cap(&'static str),
}

const CROSS: &str = "M 6 6 L 18 18 M 18 6 L 6 18";
const RING: &str = "M 12 5 a 7 7 0 1 0 0 14 a 7 7 0 1 0 0 -14 Z";
const SQUARE: &str = "M 6 6 H 18 V 18 H 6 Z";
const TRIANGLE: &str = "M 12 5 L 19 18 H 5 Z";

fn faces(prompts: Prompts, button: Button) -> Vec<Face> {
    use Face::{Cap, Letter, Shape};
    match (prompts, button) {
        (Prompts::Keys, Button::Confirm) => vec![Cap("Enter")],
        (Prompts::Keys, Button::Mark) => vec![Cap("M")],
        (Prompts::Keys, Button::Me) => vec![Cap("C")],
        (Prompts::Keys, Button::Back) => vec![Cap("Esc")],
        (Prompts::Keys, Button::Lists) => vec![Cap("Q"), Cap("E")],
        (Prompts::Keys, Button::Zoom) => vec![Cap("-"), Cap("+")],
        (Prompts::Keys, Button::Move) => vec![Cap("W A S D")],
        (Prompts::Xbox, Button::Confirm) => vec![Letter("A")],
        (Prompts::Xbox, Button::Mark) => vec![Letter("X")],
        (Prompts::Xbox, Button::Me) => vec![Letter("Y")],
        (Prompts::Xbox, Button::Back) => vec![Letter("B")],
        (Prompts::Xbox, Button::Lists) => vec![Cap("LB"), Cap("RB")],
        (Prompts::Xbox, Button::Zoom) => vec![Cap("LT"), Cap("RT")],
        (Prompts::PlayStation, Button::Confirm) => vec![Shape(CROSS)],
        (Prompts::PlayStation, Button::Mark) => vec![Shape(SQUARE)],
        (Prompts::PlayStation, Button::Me) => vec![Shape(TRIANGLE)],
        (Prompts::PlayStation, Button::Back) => vec![Shape(RING)],
        (Prompts::PlayStation, Button::Lists) => vec![Cap("L1"), Cap("R1")],
        (Prompts::PlayStation, Button::Zoom) => vec![Cap("L2"), Cap("R2")],
        (Prompts::Xbox | Prompts::PlayStation, Button::Move) => vec![Cap("L")],
    }
}

/// How wide text of `size` units is, in units.
fn wide(text: &str, size: f32, weight: Weight, s: f32) -> f32 {
    scene::width_of(text, size, weight, 0.0, s) / s
}

/// Draws the button's picture from `x` on, its middle at `y`, and gives how wide it is.
fn prompt(scene: &mut Scene, x: f32, y: f32, prompts: Prompts, button: Button, s: f32) -> f32 {
    let mut at = x;
    for (i, face) in faces(prompts, button).iter().enumerate() {
        if i > 0 {
            at += 4.0;
        }
        match face {
            Face::Letter(_) | Face::Shape(_) => {
                scene.rect(area(at, y - 12.0, 24.0, 24.0), 12.0, Paint::Solid(neon::TEXT));
                match face {
                    Face::Letter(letter) => scene.text(at + 12.0, y, *letter, 15.0, Weight::Bold, neon::GROUND, Align::Center),
                    Face::Shape(shape) => scene.items.push(Item::Icon { area: area(at + 4.5, y - 7.5, 15.0, 15.0), path: shape, width: 2.0, colour: neon::GROUND }),
                    Face::Cap(_) => {}
                }
                at += 24.0;
            }
            Face::Cap(name) => {
                let w = (wide(name, 12.5, Weight::Semibold, s) + 14.0).max(26.0);
                let tile = area(at, y - 12.0, w, 24.0);
                scene.rect(tile, 5.0, Paint::Solid(neon::CONTROL_LIFT));
                scene.border(tile, 5.0, neon::STEEL_DARK, 0.8);
                scene.text(at + w / 2.0, y, *name, 12.5, Weight::Semibold, neon::TEXT, Align::Center);
                at += w;
            }
        }
    }
    at - x
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    /// A group of kinds: its name, how many places, and whether all of it is shown.
    Group { name: String, count: usize, on: bool },
    Kind { sign: &'static str, colour: Rgb, name: String, count: usize, on: bool },
    Place { sign: &'static str, colour: Rgb, name: String, detail: String, found: bool },
}

/// The list as it is seen.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct List {
    pub(super) tab: usize,
    /// The title's clock, as `21:47`.
    pub(super) clock: String,
    /// The rows from the first that is seen on, how many there are, and the first one's number.
    pub(super) rows: Vec<Row>,
    pub(super) count: usize,
    pub(super) top: usize,
    /// Which of those seen is chosen.
    pub(super) at: Option<usize>,
    /// What is said where there are no rows.
    pub(super) empty: String,
}

const TABS: [&str; 3] = ["map.tab.near", "map.tab.kinds", "map.tab.marks"];

fn tab_area(i: usize) -> Area {
    let w = (LIST.w - 32.0) / TABS.len() as f32;
    area(16.0 + w * i as f32, TABS_AT, w, TABS_H)
}

fn row_area(i: usize) -> Area {
    area(10.0, ROWS_AT + PITCH * i as f32, LIST.w - 20.0, PITCH - 4.0)
}

/// What of the list is at a point of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Tab(usize),
    Row(usize),
    Close,
}

const CLOSE: Area = area(LIST.w - 50.0, 24.0, 34.0, 34.0);

fn inside(a: Area, [x, y]: [f32; 2]) -> bool {
    x >= a.x && y >= a.y && x < a.x + a.w && y < a.y + a.h
}

/// `at`: in units from the picture's corner. None: beside the list; nothing in it: between what it has.
pub(super) fn list_hit(at: [f32; 2], rows: usize) -> Option<Option<Hit>> {
    if !inside(LIST, at) {
        return None;
    }
    let at = [at[0] - LIST.x, at[1] - LIST.y];
    let tab = (0..TABS.len()).find(|&i| inside(tab_area(i), at)).map(Hit::Tab);
    let row = || (0..rows).find(|&i| inside(row_area(i), at)).map(Hit::Row);
    Some(if inside(CLOSE, at) { Some(Hit::Close) } else { tab.or_else(row) })
}

/// A box that is ticked or not.
fn tick(scene: &mut Scene, x: f32, y: f32, on: bool) {
    let tile = area(x - 9.0, y - 9.0, 18.0, 18.0);
    if on {
        scene.rect(tile, 5.0, Paint::Solid(neon::ACCENT));
        scene.items.push(Item::Icon { area: area(x - 7.0, y - 7.0, 14.0, 14.0), path: "M 5 12.5 L 10 17.5 L 19 7", width: 2.0, colour: neon::GROUND });
    } else {
        scene.rect(tile, 5.0, Paint::Solid(neon::CONTROL));
        scene.border(tile, 5.0, neon::STEEL_DARK, 0.9);
    }
}

pub(super) fn list(view: &List, _s: f32) -> Scene {
    let mut scene = Scene::new(LIST.w, LIST.h);
    scene.border(area(0.0, 0.0, LIST.w, LIST.h), 0.0, neon::LINE, 1.0);
    scene.icon(32.0, 41.0, 24.0, sign("pin"), neon::LINK);
    scene.text(54.0, 41.0, text("map.title"), 25.0, Weight::Display, neon::IVORY, Align::Left);
    scene.text(CLOSE.x - 12.0, 41.0, view.clock.clone(), 15.0, Weight::Semibold, neon::DIM, Align::Right);
    scene.rect(CLOSE, 8.0, Paint::Solid(neon::CONTROL));
    scene.icon(CLOSE.x + CLOSE.w / 2.0, CLOSE.y + CLOSE.h / 2.0, 18.0, CROSS, neon::DIM);
    scene.rect(area(16.0, TABS_AT, LIST.w - 32.0, TABS_H), 8.0, Paint::Solid(neon::CONTROL));
    for (i, name) in TABS.iter().enumerate() {
        let own = tab_area(i);
        let chosen = i == view.tab;
        if chosen {
            scene.rect(area(own.x + 3.0, own.y + 3.0, own.w - 6.0, own.h - 6.0), 6.0, Paint::Solid(neon::CARD_LIFT));
            scene.rect(area(own.x + 14.0, own.y + own.h - 5.0, own.w - 28.0, 2.0), 1.0, Paint::Solid(neon::ACCENT));
        }
        let colour = if chosen { neon::IVORY } else { neon::DIM };
        scene.text(own.x + own.w / 2.0, own.y + own.h / 2.0 - 1.0, text(name), 14.0, Weight::Semibold, colour, Align::Center);
    }
    if view.rows.is_empty() {
        scene.items.push(Item::Paragraph { x: 24.0, y: ROWS_AT + 24.0, width: LIST.w - 48.0, pitch: 22.0, lines: 5, text: view.empty.clone(), size: 14.5, colour: neon::DIM });
    }
    for (i, row) in view.rows.iter().enumerate().take(ROWS) {
        let own = row_area(i);
        let middle = own.y + own.h / 2.0;
        if view.at == Some(i) {
            scene.rect(own, 8.0, Paint::Solid(neon::CARD_LIFT));
            scene.rect(area(own.x, own.y + 10.0, 3.0, own.h - 20.0), 1.5, Paint::Solid(neon::ACCENT));
        }
        match row {
            Row::Group { name, count, on } => {
                scene.text_max(own.x + 14.0, middle, name.to_uppercase(), 12.5, Weight::Bold, neon::LINK, own.w - 110.0);
                scene.text(own.x + own.w - 46.0, middle, count.to_string(), 12.5, Weight::Semibold, neon::DIM, Align::Right);
                tick(&mut scene, own.x + own.w - 24.0, middle, *on);
            }
            Row::Kind { sign, colour, name, count, on } => {
                scene.icon(own.x + 28.0, middle, 18.0, sign, if *on { *colour } else { neon::DIM });
                scene.text_max(own.x + 52.0, middle, name.clone(), 14.5, Weight::Medium, if *on { neon::IVORY } else { neon::DIM }, own.w - 158.0);
                scene.text(own.x + own.w - 46.0, middle, count.to_string(), 13.0, Weight::Regular, neon::DIM, Align::Right);
                tick(&mut scene, own.x + own.w - 24.0, middle, *on);
            }
            Row::Place { sign, colour, name, detail, found } => {
                scene.rect(area(own.x + 10.0, middle - 16.0, 32.0, 32.0), 16.0, Paint::Solid(neon::CONTROL));
                scene.icon(own.x + 26.0, middle, 17.0, sign, if *found { neon::DIM } else { *colour });
                scene.text_max(own.x + 54.0, middle - 9.5, name.clone(), 14.5, Weight::Semibold, if *found { neon::DIM } else { neon::IVORY }, own.w - 66.0);
                scene.text_max(own.x + 54.0, middle + 10.5, detail.clone(), 12.5, Weight::Regular, neon::DIM, own.w - 66.0);
            }
        }
    }
    if view.count > ROWS {
        let (from, high) = (ROWS_AT, PITCH * ROWS as f32 - 4.0);
        let part = (ROWS as f32 / view.count as f32 * high).max(28.0);
        let at = from + (high - part) * view.top as f32 / (view.count - ROWS) as f32;
        scene.rect(area(LIST.w - 7.0, at, 3.0, part), 1.5, Paint::Solid(neon::STEEL_DARK));
    }
    scene
}

/// The card of a place, a mark, or a point of the ground.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Card {
    pub(super) sign: &'static str,
    pub(super) colour: Rgb,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) note: String,
    pub(super) prompts: Prompts,
}

const WORDS_W: f32 = CARD_W - 44.0;

/// How high each part of it is: the title's lines and the note's, and where the buttons begin.
fn card_parts(card: &Card, s: f32) -> (Vec<String>, Vec<String>, f32) {
    let title = scene::wrap(&card.title, 20.0, Weight::Bold, (CARD_W - 92.0) * s, 2, s);
    let note = if card.note.is_empty() { Vec::new() } else { scene::wrap(&card.note, 14.0, Weight::Regular, WORDS_W * s, 5, s) };
    let words = 24.0 + (title.len().max(1) as f32 * 25.0 + 22.0).max(48.0);
    let note_h = if note.is_empty() { 0.0 } else { 14.0 + 21.0 * note.len() as f32 };
    (title, note, words + note_h + 16.0)
}

/// Where its two buttons are, in the card.
fn button_area(i: usize, from: f32) -> Area {
    area(16.0, from + (BUTTON_H + 8.0) * i as f32, CARD_W - 32.0, BUTTON_H)
}

pub(super) fn card_height(card: &Card, s: f32) -> f32 {
    card_parts(card, s).2 + 2.0 * (BUTTON_H + 8.0) + 8.0
}

/// Which of its buttons is at a point of the card.
pub(super) fn card_hit(card: &Card, at: [f32; 2], s: f32) -> Option<Button> {
    let from = card_parts(card, s).2;
    [Button::Confirm, Button::Mark].into_iter().enumerate().find(|&(i, _)| inside(button_area(i, from), at)).map(|(_, button)| button)
}

pub(super) fn card(card: &Card, s: f32) -> Scene {
    let (title, note, buttons) = card_parts(card, s);
    let mut scene = Scene::new(CARD_W, card_height(card, s));
    scene.border(area(0.0, 0.0, scene.width, scene.height), 0.0, neon::LINE, 1.0);
    scene.rect(area(0.0, 0.0, scene.width, 3.0), 0.0, Paint::Solid(neon::ACCENT));
    scene.rect(area(20.0, 24.0, 44.0, 44.0), 10.0, Paint::Solid(neon::CONTROL));
    scene.icon(42.0, 46.0, 24.0, card.sign, card.colour);
    let mut y = 35.0;
    for line in &title {
        scene.text(78.0, y, line.clone(), 20.0, Weight::Bold, neon::IVORY, Align::Left);
        y += 25.0;
    }
    scene.text_max(78.0, y - 1.0, card.detail.clone(), 13.5, Weight::Regular, neon::DIM, CARD_W - 98.0);
    let mut y = 24.0 + (title.len().max(1) as f32 * 25.0 + 22.0).max(48.0) + 22.0;
    for line in &note {
        scene.text(22.0, y, line.clone(), 14.0, Weight::Regular, neon::STEEL_LIGHT, Align::Left);
        y += 21.0;
    }
    for (i, (button, words)) in [(Button::Confirm, "map.go"), (Button::Mark, "map.mark")].into_iter().enumerate() {
        let own = button_area(i, buttons);
        let middle = own.y + own.h / 2.0;
        scene.rect(own, 8.0, Paint::Solid(if i == 0 { neon::CARD_LIFT } else { neon::CONTROL }));
        scene.border(own, 8.0, if i == 0 { neon::ACCENT } else { neon::LINE }, 1.0);
        let w = prompt(&mut scene, own.x + 12.0, middle, card.prompts, button, s);
        scene.text(own.x + 12.0 + w + 12.0, middle, text(words), 15.0, Weight::Semibold, neon::IVORY, Align::Left);
    }
    scene
}

/// Which button does what, and how long a part of the ground is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hints {
    pub(super) prompts: Prompts,
    /// What Enter or A does now, where there is no card that says it.
    pub(super) confirm: Option<&'static str>,
    /// A length, and how many units of the page it takes.
    pub(super) length: (String, f32),
}

pub(super) fn hints(view: &Hints, s: f32) -> Scene {
    let mut all = vec![(Button::Move, "map.hint.move"), (Button::Zoom, "map.hint.zoom"), (Button::Lists, "map.hint.lists")];
    all.extend(view.confirm.map(|words| (Button::Confirm, words)));
    all.extend([(Button::Me, "map.hint.me"), (Button::Back, "map.hint.back")]);
    let mut scene = Scene::new(2000.0, HINTS_H);
    let middle = HINTS_H / 2.0;
    let mut x = 18.0;
    for (button, words) in all {
        x += prompt(&mut scene, x, middle, view.prompts, button, s) + 8.0;
        scene.text(x, middle, text(words), 13.5, Weight::Medium, neon::DIM, Align::Left);
        x += wide(text(words), 13.5, Weight::Medium, s) + 20.0;
    }
    scene.rect(area(x, 10.0, 1.0, HINTS_H - 20.0), 0.0, Paint::Solid(neon::LINE));
    x += 16.0;
    let (words, long) = &view.length;
    scene.text(x + long / 2.0, middle - 7.0, words.clone(), 12.0, Weight::Semibold, neon::TEXT, Align::Center);
    for part in [area(x, middle + 8.0, *long, 2.0), area(x, middle + 3.0, 2.0, 7.0), area(x + long - 2.0, middle + 3.0, 2.0, 7.0)] {
        scene.rect(part, 0.0, Paint::Solid(neon::TEXT));
    }
    scene.width = (x + long + 18.0).ceil();
    scene.border(area(0.0, 0.0, scene.width, HINTS_H), 0.0, neon::LINE, 1.0);
    scene
}

/// A word in the middle while there is no map yet.
pub(super) fn word(words: &str, s: f32) -> Scene {
    let w = (wide(words, 17.0, Weight::Semibold, s) + 64.0).ceil();
    let mut scene = Scene::new(w, 60.0);
    scene.border(area(0.0, 0.0, w, 60.0), 0.0, neon::LINE, 1.0);
    scene.text(w / 2.0, 30.0, words, 17.0, Weight::Semibold, neon::IVORY, Align::Center);
    scene
}
