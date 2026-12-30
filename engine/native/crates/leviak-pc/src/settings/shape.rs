//! How large a picture the engine makes, and how large the one is the window is for: `resolution`, `aspect_ratio` and `supersampling` together.
//! From Darner's `picture.rs` and `supersample.rs` (GPL-3.0-or-later).
use leviak_game::settings::{TITLE_SIZES, output_choice, title_lists};

type Size = (u32, u32);

/// The engine's largest picture on either console. With supersampling it makes this one or none: at sizes between a window's and this one Darner's
/// players had it stop as it began (3200x1800, 2880x1620, 2400x1350).
const LARGEST: Size = (3840, 2160);
const LARGEST_ON_SMALL: Size = (2560, 1440);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    /// What the engine makes.
    pub(super) output: Size,
    /// What the window is for if that is smaller.
    pub(super) smaller: Option<Size>,
}

/// The shapes there are besides 16:9, in the order of the option's choices: 16:10, 21:9, 32:9, 4:3, 3:2; width by height.
const SHAPES: [f64; 5] = [1.6, 2.389, 3.556, 1.333, 1.5];
/// For a picture of so many lines at the most: the size in each of them. ((0, 0): the engine's list has none here.)
const SIZES: [(u32, [Size; 5]); 4] = [
    (1080, [(1920, 1200), (2560, 1080), (3840, 1080), (0, 0), (0, 0)]),
    (1440, [(2304, 1440), (3440, 1440), (5120, 1440), (1920, 1440), (2160, 1440)]),
    (2160, [(3840, 2400), (5120, 2160), (5120, 1440), (0, 0), (0, 0)]),
    (2880, [(0, 0), (6144, 2560), (0, 0), (0, 0), (0, 0)]),
];

/// The option: nothing chosen, so that the picture gets the shape of the screen it covers (none: it covers none, or nobody knows it); or one of its
/// choices, 0 for 16:9.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Aspect {
    Screen(Option<Size>),
    Chosen(usize),
}

/// Which of [`SHAPES`] a screen has. (2560x1080, 3440x1440 and 3840x1600 are all sold as 21:9.)
fn shape_of((w, h): Size) -> Option<usize> {
    let is = f64::from(w) / f64::from(h.max(1));
    let off = |of: f64| (is / of - 1.0).abs();
    (0..SHAPES.len()).min_by(|&a, &b| off(SHAPES[a]).total_cmp(&off(SHAPES[b]))).filter(|&i| off(SHAPES[i]) < 0.03 && off(16.0 / 9.0) > 0.01)
}

fn in_shape(lines: u32, shape: usize) -> Option<Size> {
    SIZES.iter().find(|s| s.0 == lines).map(|s| s.1[shape]).filter(|&size| size != (0, 0))
}

/// The picture that fills a screen which is not 16:9, for a size of 16:9 that was chosen: the screen's own if it has about as many lines, else one of
/// as many lines in its shape. `small`: no more of it than that console's largest and an eighth, for a card of 8 GB has no room for a wider one.
fn for_screen(chosen: Size, screen: Size, small: bool) -> Option<Size> {
    let shape = shape_of(screen)?;
    let own = output_choice(&format!("{}x{}", screen.0, screen.1)).filter(|own| (chosen.1..=chosen.1 * 9 / 8).contains(&own.1));
    let pixels = |(w, h): Size| u64::from(w) * u64::from(h);
    let fits = |size: &Size| !small || pixels(*size) <= pixels(LARGEST_ON_SMALL) * 9 / 8;
    own.filter(fits).or_else(|| in_shape(chosen.1, shape).filter(fits)).or_else(|| in_shape(1080, shape).filter(fits))
}

/// The picture for the size the player chose, another shape for it and how much larger the engine is to make it. `small`: the engine has
/// the smaller console's settings. What was asked for and cannot be is said.
pub(super) fn shape(chosen: Size, aspect: Aspect, factor: f64, small: bool) -> (Shape, Option<String>) {
    let plain = |output| Shape { output, smaller: None };
    let of_16_9 = u64::from(chosen.0) * 9 == u64::from(chosen.1) * 16;
    let (size, mut why) = match aspect {
        Aspect::Screen(Some(screen)) if of_16_9 => (for_screen(chosen, screen, small).unwrap_or(chosen), None),
        Aspect::Screen(_) | Aspect::Chosen(0) => (chosen, None),
        Aspect::Chosen(n) => match Some(chosen.1).filter(|_| of_16_9 && !small).and_then(|lines| in_shape(lines, n - 1)) {
            Some(size) => (size, None),
            None => (chosen, Some(format!("that aspect ratio is not there for {}x{}{}", chosen.0, chosen.1, if small { " with the settings of the smaller console" } else { "" }))),
        },
    };
    if factor <= 1.0 {
        return (plain(size), why);
    }
    let largest = if small { LARGEST_ON_SMALL } else { LARGEST };
    let (w, h) = size;
    if u64::from(w) * 9 != u64::from(h) * 16 {
        why = Some(format!("supersampling needs a picture of 16:9, not {w}x{h}"));
    } else if h >= largest.1 {
        why = Some(format!("supersampling: {w}x{h} is as large as the engine's pictures get"));
    } else if f64::from(h) * factor < f64::from(largest.1) {
        let needs = f64::from(largest.1) / f64::from(h);
        why = Some(format!("supersampling by {factor}: the engine makes no picture between {w}x{h} and {}x{}, which takes {needs:.2}", largest.0, largest.1));
    } else {
        return (Shape { output: largest, smaller: Some(size) }, why);
    }
    (plain(size), why)
}

/// The largest of the engine's own sizes that fits in.
pub(super) fn listed((w, h): Size) -> Size {
    if title_lists(w, h) {
        return (w, h);
    }
    let fits = TITLE_SIZES.iter().copied().filter(|&(lw, lh)| lw <= w && lh <= h);
    fits.max_by_key(|&(lw, lh)| u64::from(lw) * u64::from(lh)).unwrap_or((1280, 720))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_has_the_shape_and_the_factor_asked_for_if_that_can_be() {
        let at = |chosen, aspect, factor, small| {
            let (s, why) = shape(chosen, Aspect::Chosen(aspect), factor, small);
            (s.output, s.smaller, why.is_some())
        };
        assert_eq!(at((2560, 1440), 0, 0.0, false), ((2560, 1440), None, false));
        assert_eq!(at((3440, 1440), 0, 0.0, false), ((3440, 1440), None, false));
        assert_eq!(at((2560, 1440), 2, 0.0, false), ((3440, 1440), None, false));
        assert_eq!(at((2560, 1440), 5, 0.0, false), ((2160, 1440), None, false));
        assert_eq!(at((1920, 1080), 2, 0.0, false), ((2560, 1080), None, false));
        assert_eq!(at((3840, 2160), 2, 0.0, false), ((5120, 2160), None, false));
        assert_eq!(at((1920, 1080), 4, 0.0, false), ((1920, 1080), None, true));
        assert_eq!(at((3440, 1440), 1, 0.0, false), ((3440, 1440), None, true));
        assert_eq!(at((2560, 1440), 3, 0.0, true), ((2560, 1440), None, true));
        // Larger than the window: the engine's largest, or not at all.
        assert_eq!(at((2560, 1440), 0, 1.5, false), ((3840, 2160), Some((2560, 1440)), false));
        assert_eq!(at((2560, 1440), 0, 2.0, false), ((3840, 2160), Some((2560, 1440)), false));
        assert_eq!(at((2560, 1440), 0, 1.25, false), ((2560, 1440), None, true));
        assert_eq!(at((1920, 1080), 0, 2.0, false), ((3840, 2160), Some((1920, 1080)), false));
        assert_eq!(at((1920, 1080), 0, 1.5, true), ((2560, 1440), Some((1920, 1080)), false));
        assert_eq!(at((3840, 2160), 0, 2.0, false), ((3840, 2160), None, true));
        assert_eq!(at((2560, 1440), 1, 2.0, false), ((2304, 1440), None, true));
        assert_eq!([(2560, 1440), (3000, 1600), (800, 600)].map(listed), [(2560, 1440), (2560, 1440), (1280, 720)]);
    }

    #[test]
    fn a_picture_gets_the_shape_of_the_screen_it_covers() {
        let on = |chosen, screen, small| {
            let (s, why) = shape(chosen, Aspect::Screen(Some(screen)), 0.0, small);
            assert!(why.is_none() && s.smaller.is_none());
            s.output
        };
        let usual = (2560, 1440);
        // The five wide ones, and those that are less wide.
        for (screen, is) in [
            ((2560, 1080), (3440, 1440)),
            ((3440, 1440), (3440, 1440)),
            ((3840, 1600), (3840, 1600)),
            ((5120, 1440), (5120, 1440)),
            ((5120, 2160), (3440, 1440)),
            ((3840, 1080), (5120, 1440)),
            ((2560, 1600), (2560, 1600)),
            ((1920, 1200), (2304, 1440)),
            ((3840, 2400), (2304, 1440)),
            ((2880, 1800), (2304, 1440)),
            ((1600, 1200), (1920, 1440)),
            ((2256, 1504), (2160, 1440)),
            ((3000, 2000), (2160, 1440)),
        ] {
            assert_eq!(on(usual, screen, false), is, "{screen:?}");
            // (What of it differs from the screen's shape is hardly seen: a fiftieth.)
            let far = f64::from(is.0) / f64::from(is.1) / (f64::from(screen.0) / f64::from(screen.1));
            assert!((far - 1.0).abs() < 0.013, "{screen:?}: {far}");
        }
        assert_eq!([on((1920, 1080), (2560, 1080), false), on((3840, 2160), (5120, 2160), false), on((1920, 1080), (1920, 1200), false)], [(2560, 1080), (5120, 2160), (1920, 1200)]);
        // 16:9 stays what was chosen, and so does a screen of a shape nobody has a picture for, or one that stands.
        for screen in [(1920, 1080), (2560, 1440), (3840, 2160), (1366, 768), (1280, 1024), (1440, 2560), (0, 0)] {
            assert_eq!(on(usual, screen, false), usual, "{screen:?}");
        }
        // A size that is not 16:9 was chosen for its shape.
        assert_eq!(on((3440, 1440), (5120, 1440), false), (3440, 1440));
        assert_eq!(shape(usual, Aspect::Screen(None), 0.0, false).0.output, usual);
        // With the smaller console's settings (a card of 8 GB): never much more than its own largest.
        for (screen, is) in [((3440, 1440), (2560, 1080)), ((5120, 1440), (3840, 1080)), ((2560, 1600), (2560, 1600)), ((3840, 1600), (2560, 1080)), ((2160, 1440), (2160, 1440))] {
            assert_eq!(on(usual, screen, true), is, "{screen:?}");
        }
    }

    #[test]
    fn every_size_is_one_the_engine_can_have() {
        for size in SIZES.iter().flat_map(|s| s.1).filter(|&s| s != (0, 0)) {
            assert!(size == (2304, 1440) || output_choice(&format!("{}x{}", size.0, size.1)) == Some(size), "{size:?}");
        }
    }
}
