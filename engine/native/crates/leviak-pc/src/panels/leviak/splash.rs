//! The picture while the game is prepared: the brand's scene and name, a bar and what is being done, over the whole screen, with a button to play without waiting and a cross to leave. The layout is 3.2's `splash.rs` (GPL-3, after PengVIn's splash).
use super::scene::{self, Align, Corner, Paint, Scene, Weight, area};
use super::theme::{neon, shown};
use super::{Picture, art};

/// What stands there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Says {
    /// How much is done: all is one.
    pub(crate) part: f32,
    pub(crate) line: String,
    pub(crate) below: String,
    /// The button's word; none: there is nothing to press.
    pub(crate) button: Option<String>,
    /// The pointer is over the button, over the cross.
    pub(crate) over: [bool; 2],
}

/// A rectangle of the output, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

/// Where everything stands on one output. PengVIn's layout: the art 803 of
/// 1080 rows tall and 74 below the top, the bar on its last rows and half as
/// wide, the version 
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// The art's top left corner and its height with the name's part.
    art: (f32, f32, f32),
    bar: Spot,
    /// The status lines' own picture, under the bar.
    line: Spot,
    /// The middle of the version's line.
    version: f32,
    /// Pixels to one of a 1080-row screen.
    scale: f32,
}

/// The art's canvas (the scene, the name and the space for the bar), in its
/// pixels, and how tall its scene is.
const ART: (f32, f32) = (1914.0, 1606.0);
const SCENE: f32 = 1190.0;

fn layout(width: u32, height: u32) -> Layout {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let tall = (803.0 / 1080.0 * h).min(0.86 * w * ART.1 / ART.0);
    let scale = tall / 803.0;
    let wide = tall * ART.0 / ART.1;
    let top = (h - tall) * (74.0 / 277.0);
    let bar_y = top + tall - 9.0 * scale;
    let bar_h = (6.5 * scale).round().max(2.0);
    let bar_w = (wide * 0.5).round();
    // Never past the output, however narrow.
    let line_w = (1100.0 * scale).min(w).round();
    let line_y = (bar_y + 14.0 * scale).round();
    let spot = |x: f32, y: f32, w: f32, h: f32| Spot { x: x.round() as u32, y: y.round() as u32, w: w.max(1.0) as u32, h: h.max(1.0) as u32 };
    Layout {
        art: ((w - wide) / 2.0, top, tall),
        bar: spot((w - bar_w) / 2.0, bar_y - bar_h / 2.0, bar_w, bar_h),
        line: spot((w - line_w) / 2.0, line_y, line_w, (62.0 * scale).round()),
        version: if w >= h { (bar_y + h) / 2.0 + 14.0 * scale } else { 0.955 * h },
        scale,
    }
}

/// Everything but the bar and the status lines, the size of the output.
fn base(width: u32, height: u32) -> Option<Picture> {
    let at = layout(width, height);
    let middle = width as f32 / 2.0;
    let mut scene = Scene::new(width as f32, height as f32);
    // Between the scene's water and the bar.
    let tall = 74.0 * at.scale;
    scene.wordmark(middle - scene::wordmark_width(tall) / 2.0, at.art.1 + at.art.2 * 1366.0 / ART.1, tall);
    let mut picture = scene::raster(&scene, 1.0);
    let art = art::scene()?;
    let tall = at.art.2 * SCENE / ART.1;
    let wide = tall * art.width as f32 / art.height as f32;
    art.lay(&mut picture, middle - wide / 2.0, at.art.1, wide, tall);
    Some(picture)
}

/// The button and the cross on a screen of this size: left, top, width, height.
pub(crate) fn places(width: u32, height: u32) -> [[f32; 4]; 2] {
    let at = layout(width, height);
    let s = at.scale;
    let (w, h) = (210.0 * s, 44.0 * s);
    let top = at.line.y as f32 + at.line.h as f32 + 12.0 * s;
    [[(width as f32 - w) / 2.0, top.min(height as f32 - h - 4.0), w, h], [width as f32 - 66.0 * s, 18.0 * s, 48.0 * s, 48.0 * s]]
}

/// What never changes on a screen of this size. None: the art cannot be read.
pub(crate) fn ground(width: u32, height: u32) -> Option<Picture> {
    base(width, height)
}

fn stamp(onto: &mut Picture, from: &Picture, left: u32, top: u32) {
    for y in 0..from.height.min(onto.height.saturating_sub(top)) {
        let n = from.width.min(onto.width.saturating_sub(left)) as usize;
        let (to, at) = (((top + y) * onto.width + left) as usize, (y * from.width) as usize);
        onto.pixels[to..to + n].copy_from_slice(&from.pixels[at..at + n]);
    }
}

/// The whole picture.
pub(crate) fn paint(ground: &Picture, says: &Says) -> Picture {
    let mut whole = Picture { width: ground.width, height: ground.height, pixels: ground.pixels.clone() };
    let at = layout(ground.width, ground.height);
    let s = at.scale;
    let full = (at.bar.w as f32 * says.part.clamp(0.0, 1.0)).round() as u32;
    for y in 0..at.bar.h {
        for x in 0..at.bar.w {
            let to = ((at.bar.y + y) * whole.width + at.bar.x + x) as usize;
            if let Some(p) = whole.pixels.get_mut(to) {
                *p = shown(if x < full { neon::ACCENT } else { neon::TRACK });
            }
        }
    }
    let (w, h) = (at.line.w as f32, at.line.h as f32);
    let mut lines = Scene::new(w, h);
    lines.items.push(scene::Item::Text { x: w / 2.0, y: 17.0 * s, text: says.line.clone(), size: 19.0 * s, weight: Weight::Semibold, colour: neon::TEXT, align: Align::Center, max: w });
    lines.items.push(scene::Item::Text { x: w / 2.0, y: 45.0 * s, text: says.below.clone(), size: 15.0 * s, weight: Weight::Regular, colour: neon::DIM, align: Align::Center, max: w });
    stamp(&mut whole, &scene::raster(&lines, 1.0), at.line.x, at.line.y);
    let [button, cross] = places(ground.width, ground.height);
    if let Some(word) = &says.button {
        let mut b = Scene::new(button[2], button[3]);
        let all = area(0.0, 0.0, button[2], button[3]);
        b.rect(all, Corner::Slash(10.0 * s), if says.over[0] { Paint::Solid(neon::CARD_LIFT) } else { Paint::Solid(neon::CONTROL) });
        b.border(all, Corner::Slash(10.0 * s), if says.over[0] { neon::ACCENT } else { neon::LINE }, 1.0);
        b.text(button[2] / 2.0, button[3] / 2.0, word.as_str(), 17.0 * s, Weight::Semibold, neon::IVORY, Align::Center);
        stamp(&mut whole, &scene::raster(&b, 1.0), button[0] as u32, button[1] as u32);
    }
    let mut x = Scene::new(cross[2], cross[3]);
    x.text(cross[2] / 2.0, cross[3] / 2.0, "\u{00D7}", 30.0 * s, Weight::Regular, if says.over[1] { neon::IVORY } else { neon::DIM }, Align::Center);
    stamp(&mut whole, &scene::raster(&x, 1.0), cross[0] as u32, cross[1] as u32);
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On screens of several shapes; as PNG files in `LEVIAK_UI_SNAPSHOT` if that says a folder.
    #[test]
    fn it_is_painted_on_every_screen() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
            let ground = ground(w, h).expect("the art is read");
            let says = Says { part: 0.43, line: "Preparando gráficos  ·  43 %".into(), below: "Quedan unos 6 minutos".into(), button: Some("Jugar ya".into()), over: [false; 2] };
            let whole = paint(&ground, &says);
            assert_eq!(whole.pixels.len(), (w * h) as usize);
            for [x, y, bw, bh] in places(w, h) {
                assert!(x >= 0.0 && y >= 0.0 && x + bw <= w as f32 && y + bh <= h as f32, "{w}x{h}");
            }
            if let Ok(dir) = std::env::var("LEVIAK_UI_SNAPSHOT") {
                std::fs::write(std::path::Path::new(&dir).join(format!("carga-{w}x{h}.png")), scene::png(&whole)).unwrap();
            }
        }
    }
}
