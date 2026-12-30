//! The pop-up of an achievement, after the console's: a round mark with the achievement's icon that opens into a pill
//! with its gamerscore and name, and closes again. Drawn where the notices are (`super::super::notice`).

use std::time::Duration;

use super::scene::{self, Align, Paint, Part, Scene, Weight, area};
use super::theme::{Rgb, neon};

const HEIGHT: f32 = 68.0;
/// Where the words start, and the room after them.
const WORDS_AT: f32 = 84.0;
const AFTER: f32 = 34.0;
const HEAD: f32 = 13.0;
const NAME: f32 = 18.0;
/// How long the pill stays open. The launcher leaves at least this and the way in and out between two.
const OPEN_FOR: Duration = Duration::from_millis(5400);
/// The steps between the mark and the open pill, and how long each stays.
const STEPS: u32 = 8;
const STEP: Duration = Duration::from_millis(33);
/// How much of the picture under it is covered.
const COVERS: f32 = 0.97;

/// The pop-up `open` of the way: 0 the round mark, 1 the whole pill.
pub(crate) fn panel(head: &str, gamerscore: u32, name: &str, glyph: &'static str, open: f32) -> Scene {
    let points = (gamerscore > 0).then(|| gamerscore.to_string());
    let wide = |text: &str, size, weight| scene::width_of(text, size, weight, 0.0, 1.0);
    // The gamerscore, its round G before it and a dash after.
    let before = points.as_ref().map_or(0.0, |points| 24.0 + wide(points, NAME, Weight::Bold) + 24.0);
    let words = wide(head, HEAD, Weight::Semibold).max(before + wide(name, NAME, Weight::Semibold));
    let full = WORDS_AT + words + AFTER;
    let mut s = Scene::new((HEIGHT + (full - HEIGHT) * open).ceil(), HEIGHT);
    s.rect(area(0.0, 0.0, s.width, s.height), HEIGHT / 2.0, Paint::Solid(neon::CARD));
    s.rect(area(6.0, 6.0, HEIGHT - 12.0, HEIGHT - 12.0), HEIGHT / 2.0 - 6.0, Paint::Solid(neon::ACCENT));
    s.icon(HEIGHT / 2.0, HEIGHT / 2.0, 30.0, glyph, [255, 255, 255]);
    if open > 0.0 {
        s.text(WORDS_AT, 23.0, head, HEAD, Weight::Semibold, neon::PINK, Align::Left);
        let mut x = WORDS_AT;
        if let Some(points) = points {
            s.border(area(x, 34.5, 19.0, 19.0), 9.5, neon::IVORY, 1.0);
            s.text(x + 9.5, 44.0, "G", 12.0, Weight::Bold, neon::IVORY, Align::Center);
            let part = |text: String, weight, colour| Part::Text { text, size: NAME, weight, colour, spacing: 0.0 };
            s.flow(x + 24.0, 44.0, Align::Left, 0.0, vec![part(points, Weight::Bold, neon::IVORY)]);
            x += before;
            s.text(x - 12.0, 44.0, "\u{2013}", NAME, Weight::Regular, neon::DIM, Align::Center);
        }
        s.text(x, 44.0, name, NAME, Weight::Semibold, neon::IVORY, Align::Left);
    }
    s.border(area(0.0, 0.0, s.width, s.height), HEIGHT / 2.0, neon::LINE, 1.0);
    s
}

/// The time of each step: the mark, the way out, the whole pill, the way back and the mark again.
fn times() -> impl Iterator<Item = (f32, Duration)> {
    // Fast out of the mark, slowing into the whole pill.
    let ease = |step: u32| 1.0 - (1.0 - step as f32 / STEPS as f32).powi(3);
    let way = move |step: u32| (ease(step), STEP);
    let out = std::iter::once((0.0, Duration::from_millis(260))).chain((1..STEPS).map(way));
    out.chain([(1.0, OPEN_FOR)]).chain((1..STEPS).rev().map(way)).chain([(0.0, Duration::from_millis(160))])
}

/// How long the whole of it takes.
pub(crate) fn long() -> Duration {
    times().map(|(_, stays)| stays).sum()
}

/// So long after it began: which step it is at, how far it is open, and when the next step comes (counted from the beginning, too).
pub(crate) fn at(since: Duration) -> (usize, f32, Duration) {
    let mut ends = Duration::ZERO;
    let mut last = (0, 0.0, Duration::ZERO);
    for (i, (open, stays)) in times().enumerate() {
        ends += stays;
        last = (i, open, ends);
        if since < ends {
            break;
        }
    }
    last
}

/// The pop-up as it lies over a picture: its size in pixels, and its texels (premultiplied), with round ends.
pub(crate) fn texels(panel: &Scene, s: f32) -> ([u32; 2], Vec<u32>) {
    let drawn = scene::raster(panel, s);
    let (w, h) = (drawn.width as f32, drawn.height as f32);
    let round = h / 2.0;
    let texel = |(i, &[r, g, b]): (usize, &Rgb)| {
        let (x, y) = ((i as u32 % drawn.width) as f32 + 0.5, (i as u32 / drawn.width) as f32 + 0.5);
        let away = (x - x.clamp(round, (w - round).max(round))).hypot(y - round);
        let a = (round - away + 0.5).clamp(0.0, 1.0) * COVERS;
        let part = |c: u8| (f32::from(c) * a).round() as u32;
        ((a * 255.0).round() as u32) << 24 | part(r) << 16 | part(g) << 8 | part(b)
    };
    ([drawn.width, drawn.height], drawn.pixels.iter().enumerate().map(texel).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FISH: &str = "M6.5 12c.94-3.46 4.94-6 8.5-6 3.56 0 6.06 2.54 7 6-.94 3.47-3.44 6-7 6s-7.56-2.53-8.5-6Z M18 11.7v.5 M16 17.93a9.77 9.77 0 0 1 0-11.86 M7 10.67C7 8 5.58 5.97 2.73 5.5c-1 1.5-1 5 .23 6.5-1.24 1.5-1.24 5-.23 6.5C5.58 18.03 7 16 7 13.33";

    /// Written to `LEVIAK_UI_SNAPSHOT`.
    #[test]
    fn it_opens_from_a_circle_to_its_words_and_closes_again() {
        let head = "Conquista desbloqueada";
        let all: Vec<_> = times().map(|(open, stays)| (panel(head, 5, "Vivendo no para\u{ed}so", FISH, open), stays)).collect();
        let widths: Vec<f32> = all.iter().map(|(scene, _)| scene.width).collect();
        let top = STEPS as usize;
        assert_eq!((widths[0], *widths.last().unwrap()), (HEIGHT, HEIGHT));
        assert!(widths[..=top].windows(2).all(|w| w[0] <= w[1]) && widths[top..].windows(2).all(|w| w[0] >= w[1]), "{widths:?}");
        assert_eq!(all[0].0.texts(), "");
        assert_eq!(all[top].0.texts(), "Conquista desbloqueada\nG\n5\n\u{2013}\nVivendo no para\u{ed}so");
        assert_eq!(all[top].1, OPEN_FOR);
        assert_eq!((at(Duration::ZERO).0, at(OPEN_FOR).0, at(long()).0), (0, top, all.len() - 1));
        assert!(at(Duration::ZERO).2 < at(OPEN_FOR).2 && at(long()).2 == long());
        // Nothing where the ends are round.
        let ([w, h], texels) = texels(&all[top].0, 2.0);
        assert!(texels[0] == 0 && texels[(w * h - 1) as usize] == 0 && texels[(w * (h / 2) + w / 2) as usize] >> 24 > 240);
        // The one worth nothing shows no gamerscore.
        assert_eq!(panel("a", 0, "b", FISH, 1.0).texts(), "a\nb");
        if let Ok(dir) = std::env::var("LEVIAK_UI_SNAPSHOT") {
            for (at, name) in [(0, "mark"), (2, "opening"), (top, "open")] {
                std::fs::write(std::path::Path::new(&dir).join(format!("unlock-{name}.png")), scene::snapshot(&all[at].0, 2.0)).unwrap();
            }
        }
    }
}
