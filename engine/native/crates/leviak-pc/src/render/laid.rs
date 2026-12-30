//! What the player wants of the finished picture (`docs/PC_RENDER.md`, "Present"): the present's draw goes by it ([`super::screen`]).
use std::sync::Once;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::frames;
use super::textures::Shape;

/// In EV, the bits of it.
static EXPOSURE: AtomicU32 = AtomicU32::new(0);
/// The bits of how large the radar is.
static RADAR: AtomicU32 = AtomicU32::new(1f32.to_bits());
/// Nought: nobody has said it; 1: in the middle's corner; 2: in the picture's.
static AT_EDGE: AtomicU32 = AtomicU32::new(0);
/// How many frames had been shown when the engine last drew its radar, and one more; 0: never yet.
static DREW_RADAR: AtomicU64 = AtomicU64::new(0);

/// The picture under the interface is brighter by so many EV (0: as the engine made it).
pub(crate) fn set_exposure(ev: f32) {
    EXPOSURE.store(if ev.is_finite() { ev.clamp(-2.0, 2.0) } else { 0.0 }.to_bits(), Relaxed);
}

/// How warm it is, the bits of it.
static WARMTH: AtomicU32 = AtomicU32::new(0);

/// The picture under the interface is bluer (down to -1) or yellower (up to 1; 0: as the engine made it).
pub(crate) fn set_warmth(warmth: f32) {
    WARMTH.store(if warmth.is_finite() { warmth.clamp(-1.0, 1.0) } else { 0.0 }.to_bits(), Relaxed);
}

/// How large the radar is, of its usual size.
pub(crate) fn set_radar_scale(scale: f32) {
    RADAR.store(if scale.is_finite() { scale.clamp(0.5, 1.5) } else { 1.0 }.to_bits(), Relaxed);
}

/// On a picture wider than 16:9 the radar is at its edge, or beside its middle; none: where the engine has it, which is at the edge of an interface that
/// is as wide as the picture and in the corner of one that is not.
pub(crate) fn set_radar_at_edge(edge: Option<bool>) {
    AT_EDGE.store(edge.map_or(0, |edge| 1 + u32::from(edge)), Relaxed);
}

/// The engine draws into a texture and into nothing else. The radar has one of its own, which no other is as large as (seen in a capture of the
/// console's program). While the engine draws into it there is a radar on the screen, and not a menu in its place.
pub(super) fn drawn_into(shape: &Shape) {
    if is_radar(shape.width as u32, shape.height, shape.format) {
        DREW_RADAR.store(frames::so_far() + 1, Relaxed);
        static FIRST: Once = Once::new();
        FIRST.call_once(|| tracing::info!("PC renderer: the engine draws its radar; hud_scale and hud_placement are for it"));
    }
}

fn is_radar(width: u32, height: u32, format: u32) -> bool {
    (width, height) == (994, 624) && matches!(format, 87 | 90 | 91)
}

/// How much lighter the dark parts of it get, the bits of it.
static LIFT: AtomicU32 = AtomicU32::new(0);

/// 0 (not at all) to 0.3 of the screen's white. (On an ordinary screen only.)
pub(crate) fn set_lift(lift: f32) {
    LIFT.store(if lift.is_finite() { lift.clamp(0.0, 0.3) } else { 0.0 }.to_bits(), Relaxed);
}

/// All of it, as it is for one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    /// EV.
    pub(super) exposure: f32,
    /// -1 to 1.
    pub(super) warmth: f32,
    pub(super) scale: f32,
    pub(super) at_edge: Option<bool>,
    /// There is a radar.
    pub(super) radar: bool,
    pub(super) lift: f32,
    /// For a screen of OLED ([`super::oled`]): what the light of the picture and the colours of the interface are multiplied by, and by how many
    /// pixels the interface lies beside its place.
    pub(super) dark: f32,
    pub(super) less: f32,
    pub(super) nudge: [f32; 2],
}

/// How an interface lies on a picture, for the present's draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Places {
    /// How much of the picture's width it takes, in the middle.
    pub(super) fit: f32,
    /// How large the radar is; 0: it is where it is.
    pub(super) radar: f32,
    /// Where the radar's left end is.
    pub(super) edge: f32,
    /// How wide the radar's corner is, of its usual share of the interface's width.
    pub(super) corner: f32,
}

impl Wanted {
    pub(super) fn now() -> Wanted {
        // (Lists are recorded ahead of what the window shows.)
        const LATELY: u64 = 4;
        let drew = DREW_RADAR.load(Relaxed);
        let radar = drew != 0 && frames::so_far() <= drew + LATELY;
        let oled = super::oled::now(radar);
        Wanted {
            exposure: f32::from_bits(EXPOSURE.load(Relaxed)),
            warmth: f32::from_bits(WARMTH.load(Relaxed)),
            scale: f32::from_bits(RADAR.load(Relaxed)),
            at_edge: [None, Some(false), Some(true)][AT_EDGE.load(Relaxed).min(2) as usize],
            lift: f32::from_bits(LIFT.load(Relaxed)),
            radar,
            dark: oled.dark,
            less: oled.less,
            nudge: oled.nudge,
        }
    }

    /// What light is multiplied by; exactly 1: nothing is done to it.
    pub(super) fn times(&self) -> f32 {
        self.exposure.exp2() * self.dark
    }

    /// What its red, green and blue are multiplied by for how warm it is, as light; grey stays as bright as it was (BT.709's weights, or BT.2020's
    /// for a `bright` picture). Exactly 1 each: nothing is done to it.
    pub(super) fn tint(&self, bright: bool) -> [f32; 3] {
        if self.warmth == 0.0 {
            return [1.0; 3];
        }
        // At the ends red and blue are a little less than a stop apart.
        let red = (0.45 * self.warmth).exp2();
        let of = [red, 1.0, 1.0 / red];
        let weights = if bright { [0.2627, 0.6780, 0.0593] } else { [0.2126, 0.7152, 0.0722] };
        let grey: f32 = of.iter().zip(weights).map(|(c, w)| c * w).sum();
        of.map(|c| c / grey)
    }

    /// How an interface of the size `of` lies on a picture of `size`.
    pub(super) fn places(&self, size: [u32; 2], of: [u32; 2]) -> Places {
        let wide = |[w, h]: [u32; 2]| w as f32 / h.max(1) as f32;
        const USUAL: f32 = 16.0 / 9.0;
        let (picture, own) = (wide(size), wide(of));
        let fit = if picture > own * 1.001 { own / picture } else { 1.0 };
        let still = Places { fit, radar: 0.0, edge: 0.0, corner: 1.0 };
        // An interface laid out for a wide picture has its things as large as one of 16:9, and the radar at its very edge: its corner is as many
        // pixels, and so a smaller share. (One that is narrower has no such corner: what belongs to the radar would be cut.)
        let (corner, middle, usual) = match own {
            _ if own > USUAL * 1.01 => (USUAL / own, (1.0 - fit * USUAL / own) / 2.0, true),
            _ if own < USUAL * 0.99 => return still,
            _ => (1.0, (1.0 - fit) / 2.0, false),
        };
        let its_own = if usual { (1.0 - fit) / 2.0 } else { middle };
        let edge = if self.at_edge.unwrap_or(usual) { if usual { its_own } else { 0.0 } } else { middle };
        let moved = self.radar && (self.scale != 1.0 || edge != its_own);
        Places { fit, radar: if moved { self.scale } else { 0.0 }, edge, corner }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::Mutex;

    static WANTED: Mutex<(Option<bool>, f32)> = Mutex::new((None, 1.0));

    /// For the tests of the present's draw, which take a plain function.
    pub(in crate::render) fn as_wanted(at_edge: Option<bool>, scale: f32) {
        *WANTED.lock().unwrap() = (at_edge, scale);
    }

    pub(in crate::render) fn wanted() -> Wanted {
        let (at_edge, scale) = *WANTED.lock().unwrap();
        Wanted { exposure: 0.0, warmth: 0.0, lift: 0.0, scale, at_edge, radar: true, dark: 1.0, less: 1.0, nudge: [0.0; 2] }
    }

    #[test]
    fn the_radar_moves_only_if_it_is_there_and_somebody_wants_it() {
        let w = |scale, at_edge, radar| Wanted { exposure: 0.0, warmth: 0.0, lift: 0.0, scale, at_edge, radar, dark: 1.0, less: 1.0, nudge: [0.0; 2] };
        let of = |w: Wanted, size, own| {
            let p = w.places(size, own);
            [p.fit, p.radar, p.edge]
        };
        let (middle, edge) = (Some(false), Some(true));
        let (own, usual, ultra) = ([3840, 2160], [2560, 1440], [3440, 1440]);
        for at in [None, middle, edge] {
            assert_eq!(of(w(1.0, at, true), usual, own), [1.0, 0.0, 0.0], "the edges are the same");
        }
        assert_eq!(of(w(0.75, None, true), usual, own), [1.0, 0.75, 0.0]);
        assert_eq!(of(w(0.75, None, false), usual, own), [1.0, 0.0, 0.0], "a menu");
        // An interface of 16:9 in the middle of a wide picture: its radar is beside the middle by itself.
        for at in [None, middle] {
            let [fit, radar, x] = of(w(1.0, at, true), ultra, own);
            assert!((fit - 2560.0 / 3440.0).abs() < 1e-5 && radar == 0.0 && (x - 440.0 / 3440.0).abs() < 1e-5);
        }
        assert_eq!(of(w(1.0, edge, true), ultra, own)[1..], [1.0, 0.0]);
        // One laid out for the wide picture covers all of it, and has its radar at the edge: as wide in pixels as ever.
        for (size, plane) in [([2560, 1080], [5120, 2160]), ([3440, 1440], [5160, 2160]), ([3840, 1600], [5184, 2160]), ([5120, 1440], [7680, 2160]), ([5120, 2160], [5120, 2160])] {
            for at in [None, edge] {
                assert_eq!(of(w(1.0, at, true), size, plane), [1.0, 0.0, 0.0], "{size:?}");
            }
            let p = w(1.0, middle, true).places(size, plane);
            let part = plane[1] as f32 * 16.0 / 9.0 / plane[0] as f32;
            assert!(p.radar == 1.0 && (p.corner - part).abs() < 1e-5 && (p.edge - (1.0 - part) / 2.0).abs() < 1e-5, "{size:?}: {p:?}");
            assert_eq!(of(w(1.0, middle, false), size, plane)[1], 0.0, "a menu stays where it is");
            assert_eq!(of(w(0.5, None, true), size, plane), [1.0, 0.5, 0.0]);
        }
        // Nor is a narrower one touched.
        assert_eq!(of(w(0.5, middle, true), [2560, 1600], [3840, 2400]), [1.0, 0.0, 0.0]);
        assert!(is_radar(994, 624, 87) && !is_radar(994, 624, 28) && !is_radar(3840, 2160, 87));
    }
}
