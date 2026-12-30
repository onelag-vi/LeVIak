//! The picture for a screen in HDR (`docs/PC_RENDER.md`, "HDR").
//!
//! The engine asks once, as it starts, whether its picture goes out in high dynamic range, and how dark and bright the screen gets. It is told so if
//! the player wants it (`hdr`) and Windows has HDR on for the screen the window is on; Windows' own switch is only read. From then on the window's
//! buffers have ten bits a colour in PQ over BT.2020, for as long as the program runs: what the engine makes for an ordinary screen is brought there by
//! the present's shader.
//!
//! The engine asks no second time. Where the window's screen shows no HDR meanwhile (Windows' switch, another screen) the window's buffers go over to
//! ordinary colours, and the shader brings the engine's bright picture down to those; back when there is HDR again ([`watch`]). From Darner's `hdr.rs` (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};

use crate::system::window;

static WANTED: AtomicBool = AtomicBool::new(false);
/// What the engine was told: the screen's darkest, its brightest, and that all over, in nits; none: an ordinary screen.
static TOLD: OnceLock<Option<[f32; 3]>> = OnceLock::new();

/// What the player wants. It counts if it comes before the engine asks.
pub(crate) fn set(on: bool) {
    WANTED.store(on, Relaxed);
}

/// The engine asks. The first answer stays.
pub(crate) fn asked() -> Option<[f32; 3]> {
    *TOLD.get_or_init(|| {
        if !WANTED.load(Relaxed) {
            tracing::info!("HDR: off (the setting `hdr`)");
            return None;
        }
        match its_screen().and_then(|screen| range(&screen)) {
            Ok(all) => {
                watch();
                let [least, most, whole] = all;
                tracing::info!("HDR: on; the screen goes from {least} to {most} nits, {whole} all over");
                Some(all)
            }
            Err(why) => {
                WITHOUT.store(true, Relaxed);
                tracing::warn!("HDR: the picture stays an ordinary one: {why}");
                None
            }
        }
    })
}

fn told() -> Option<[f32; 3]> {
    TOLD.get().copied().flatten()
}

/// Whether the window shows it.
pub(super) fn on() -> bool {
    told().is_some() && !plain()
}

/// The player wants it, and the engine was told of an ordinary screen: Windows had no HDR on there.
static WITHOUT: AtomicBool = AtomicBool::new(false);
/// The window's screen shows no HDR now.
static GONE: AtomicBool = AtomicBool::new(false);
/// The window does not take such colours.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The engine makes its picture for a bright screen, and the window shows it on an ordinary one.
pub(super) fn plain() -> bool {
    GONE.load(Relaxed) || REFUSED.load(Relaxed)
}

/// How it stands with HDR, for the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stands {
    /// The player does not want it, or the engine has not asked yet.
    Off,
    /// The screen's brightest, in nits.
    On(f32),
    /// It was off in Windows when the game began.
    Without,
    /// It went meanwhile.
    Gone,
}

pub(crate) fn stands() -> Stands {
    match told() {
        Some([_, most, _]) => if plain() { Stands::Gone } else { Stands::On(most) },
        None if WITHOUT.load(Relaxed) => Stands::Without,
        None => Stands::Off,
    }
}

/// Looks now and then whether the window's screen shows HDR, on a thread of its own: Windows takes its time with such questions.
fn watch() {
    const EVERY: std::time::Duration = std::time::Duration::from_secs(2);
    let looks = || {
        let mut screens = Screens::default();
        loop {
            std::thread::sleep(EVERY);
            // SAFETY: a plain question; Windows takes any number for a window. (A window that is put away lies nowhere.)
            if window::handle().is_some_and(|window| unsafe { IsIconic(HWND(window as *mut _).0) } != 0) {
                continue;
            }
            // (While the window is put away or a screen changes there may be none: it stays as it was.)
            let Some(gone) = screens.of_the_window().ok().map(|screen| !bright(&screen)) else { continue };
            if GONE.swap(gone, Relaxed) != gone {
                tracing::info!("HDR: the window's screen {}", if gone { "shows none now: its picture is brought to ordinary colours" } else { "shows it again" });
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pc-hdr".into()).spawn(looks) {
        tracing::warn!("HDR: nobody looks whether it goes: {e}");
    }
}

/// The format of the window's buffers for a picture of `format`.
pub(super) fn buffers(format: DXGI_FORMAT) -> DXGI_FORMAT {
    if told().is_some() { DXGI_FORMAT_R10G10B10A2_UNORM } else { format }
}

/// Tells Windows what is in the window's buffers from now on. How bright white is there that nobody made for such a screen (nits); 0: they are ordinary
/// ones.
pub(super) fn dress(swap: &IDXGISwapChain3) -> f32 {
    let Some(range) = told() else { return 0.0 };
    if plain() {
        // SAFETY: a plain call on the window's buffers.
        if let Err(e) = unsafe { swap.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709) } {
            tracing::warn!("HDR: the window does not go back to ordinary colours: {e}");
        }
        return 0.0;
    }
    // SAFETY: plain calls on the window's buffers; the description lives for the call.
    unsafe {
        if let Err(e) = swap.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) {
            tracing::warn!("HDR: the window does not take its colours: {e}; its picture is brought to ordinary ones");
            REFUSED.store(true, Relaxed);
            return 0.0;
        }
        let of = metadata(range);
        let bytes = std::slice::from_raw_parts((&raw const of).cast::<u8>(), size_of_val(&of));
        // (Without it the screen goes by what it is itself.)
        if let Err(e) = swap.cast::<IDXGISwapChain4>().and_then(|swap| swap.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes))) {
            tracing::warn!("HDR: Windows is not told how bright the picture gets: {e}");
        }
    }
    let white = white();
    tracing::info!("HDR: the window shows HDR10 (PQ, BT.2020), white of the interface at {white} nits");
    white
}

fn metadata([least, most, whole]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    // BT.2020's colours, in parts of 50000.
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: [35400, 14600],
        GreenPrimary: [8500, 39850],
        BluePrimary: [6550, 2300],
        WhitePoint: [15635, 16450],
        // Whole nits, but the darkest in parts of 10000.
        MaxMasteringLuminance: most.round() as u32,
        MinMasteringLuminance: (least * 10_000.0).round() as u32,
        MaxContentLightLevel: most.round() as u16,
        MaxFrameAverageLightLevel: whole.round() as u16,
    }
}

/// How bright the interface's white is if the player says nothing, in nits.
const USUAL_WHITE: f32 = 150.0;
/// How bright it is, the bits of it; 0: as usual. And the screen's brightest by the player's word; 0: by the screen's own.
static WHITE: AtomicU32 = AtomicU32::new(0);
static PEAK: AtomicU32 = AtomicU32::new(0);

/// How bright the interface's white is from the next present on, 80 to 500 nits (`hdr_paper_white`). (The game's world stays as it is: the engine makes
/// it for the screen.)
pub(crate) fn set_white(value: Option<f32>) {
    WHITE.store(value.filter(|v| v.is_finite()).map_or(0, |v| v.clamp(80.0, 500.0).to_bits()), Relaxed);
}

/// The brightest the engine is told of (`hdr_max_nits`). It counts if it comes before the engine asks.
pub(crate) fn set_peak(value: Option<f32>) {
    PEAK.store(value.filter(|v| v.is_finite() && *v > 0.0).map_or(0, |v| v.clamp(200.0, 10_000.0).to_bits()), Relaxed);
}

fn peak() -> Option<f32> {
    Some(PEAK.load(Relaxed)).filter(|&bits| bits != 0).map(f32::from_bits)
}

pub(super) fn white() -> f32 {
    match WHITE.load(Relaxed) {
        0 => USUAL_WHITE,
        bits => f32::from_bits(bits),
    }
}

/// How many times as bright as white the engine's picture gets: what an ordinary screen has to make room for.
pub(super) fn top() -> f32 {
    told().map_or(1.0, |[_, most, _]| (most / white()).clamp(1.0, 20.0))
}

fn nits(text: Option<&str>, least: f32, most: f32) -> Option<f32> {
    text?.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(least, most))
}

fn bright(screen: &DXGI_OUTPUT_DESC1) -> bool {
    screen.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
}

/// What the engine is told of a screen, if that is in HDR.
fn range(screen: &DXGI_OUTPUT_DESC1) -> Result<[f32; 3], String> {
    if !bright(screen) {
        return Err(format!("HDR is not on in Windows for the screen the window is on (its colours are of kind {})", screen.ColorSpace.0));
    }
    let wish = [nits(std::env::var("LEVIAK_HDR_MIN_NITS").ok().as_deref(), 0.0001, 10.0), peak()];
    Ok(usable([screen.MinLuminance, screen.MaxLuminance, screen.MaxFullFrameLuminance], wish))
}

/// Some screens leave these out, or say what cannot be: 0.001 and 1000 nits stand for that. `wish`: the darkest and the brightest, as the player has them.
fn usable([least, most, whole]: [f32; 3], wish: [Option<f32>; 2]) -> [f32; 3] {
    let bright = |v: f32| (v.is_finite() && v > 100.0).then_some(v.min(10_000.0));
    let its = bright(most).unwrap_or(1000.0);
    let most = wish[1].unwrap_or(its);
    let least = wish[0].unwrap_or(if least.is_finite() && least > 0.0 { least.min(1.0) } else { 0.001 });
    [least, most, bright(whole).unwrap_or(its).min(most)]
}

type Place = [i32; 4];

fn place(r: RECT) -> Place {
    [r.left, r.top, r.right, r.bottom]
}

/// The screen with most of the window; before there is one, the screen where it will be.
fn its_screen() -> Result<DXGI_OUTPUT_DESC1, String> {
    Screens::default().of_the_window()
}

/// The screens as Windows had them when it was asked last, and the object that knows whether that is still so (HDR switched counts, too).
#[derive(Default)]
struct Screens {
    of: Option<IDXGIFactory1>,
    all: Vec<DXGI_OUTPUT_DESC1>,
}

impl Screens {
    fn of_the_window(&mut self) -> Result<DXGI_OUTPUT_DESC1, String> {
        // SAFETY: a plain question.
        if self.all.is_empty() || !self.of.as_ref().is_some_and(|of| unsafe { of.IsCurrent() }.as_bool()) {
            let (of, all) = screens()?;
            (self.of, self.all) = (Some(of), all);
        }
        with_the_window(&self.all)
    }
}

fn with_the_window(all: &[DXGI_OUTPUT_DESC1]) -> Result<DXGI_OUTPUT_DESC1, String> {
    let first = crate::system::screens::first().map(|s| s.all);
    let mut at = first.unwrap_or(windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 1, bottom: 1 });
    if let Some(window) = window::handle() {
        let mut its = at;
        // SAFETY: a plain question; Windows takes any number for a window.
        if unsafe { GetWindowRect(HWND(window as *mut _).0, &mut its) } != 0 {
            at = its;
        }
    }
    let places: Vec<_> = all.iter().map(|screen| place(screen.DesktopCoordinates)).collect();
    pick([at.left, at.top, at.right, at.bottom], &places).map(|i| all[i]).ok_or_else(|| "Windows names no screen".into())
}

fn screens() -> Result<(IDXGIFactory1, Vec<DXGI_OUTPUT_DESC1>), String> {
    let mut all = Vec::new();
    // SAFETY: plain questions about what is plugged in.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("Windows does not name its screens: {e}"))?;
        for card in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for screen in (0..).map_while(|i| card.EnumOutputs(i).ok()) {
                all.extend(screen.cast::<IDXGIOutput6>().and_then(|screen| screen.GetDesc1()).ok());
            }
        }
        Ok((factory, all))
    }
}

/// Which screen has most of the window, the first of equals; of a window on none, the one whose middle is nearest.
fn pick(window: Place, screens: &[Place]) -> Option<usize> {
    let shared = |s: &Place| {
        let [w, h] = [0, 1].map(|i| i64::from(window[i + 2].min(s[i + 2])) - i64::from(window[i].max(s[i])));
        w.max(0) * h.max(0)
    };
    // (Twice the middle.)
    let middle = |r: &Place| [0, 1].map(|i| i64::from(r[i]) + i64::from(r[i + 2]));
    let far = |s: &Place| {
        let ([x, y], [a, b]) = (middle(&window), middle(s));
        (x - a).pow(2) + (y - b).pow(2)
    };
    (0..screens.len()).min_by_key(|&i| match shared(&screens[i]) {
        0 => (0, far(&screens[i])),
        n => (-n, 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_on_the_screen_that_has_most_of_it() {
        const A: Place = [0, 0, 1920, 1080];
        const B: Place = [1920, 0, 3840, 1080];
        let on = |window| pick(window, &[A, B]);
        assert_eq!([[100, 100, 1000, 900], [1500, 100, 2900, 900], [1500, 100, 2300, 900]].map(on), [Some(0), Some(1), Some(0)]);
        // As much on either; on none.
        assert_eq!([[1420, 0, 2420, 1080], [4000, 0, 4100, 100], [-500, 0, -400, 100]].map(on), [Some(0), Some(1), Some(0)]);
        // Before there is a window: the first screen, wherever it stands in the list.
        assert_eq!((pick([0, 0, 1, 1], &[B, A]), pick(A, &[])), (Some(1), None));
    }

    #[test]
    fn the_interfaces_white_keeps_within_its_bounds() {
        let of = |value| {
            set_white(value);
            white()
        };
        assert_eq!([Some(80.0), Some(300.0), Some(20.0), Some(9000.0), Some(f32::NAN), None].map(of), [80.0, 300.0, 80.0, 500.0, 150.0, 150.0]);
        // The screen's brightest, by hand and by itself.
        let of = |value| {
            set_peak(value);
            peak()
        };
        assert_eq!([Some(600.0), Some(50.0), Some(0.0), None].map(of), [Some(600.0), Some(200.0), None, None]);
    }

    #[test]
    fn a_screen_that_says_nothing_usable_gets_usual_values() {
        assert_eq!(usable([0.0; 3], [None; 2]), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 400.0], [None; 2]), [0.01, 800.0, 400.0]);
        assert_eq!(usable([0.01, 800.0, 0.0], [None; 2]), [0.01, 800.0, 800.0]);
        assert_eq!(usable([f32::NAN, f32::INFINITY, 50.0], [None; 2]), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 700.0], [None, Some(600.0)]), [0.01, 600.0, 600.0]);
        assert_eq!(usable([0.01, 800.0, 700.0], [Some(0.0005), None]), [0.0005, 800.0, 700.0]);
    }

    #[test]
    fn only_a_screen_in_hdr_counts() {
        let mut screen = DXGI_OUTPUT_DESC1 { MaxLuminance: 800.0, MaxFullFrameLuminance: 400.0, MinLuminance: 0.01, ..Default::default() };
        assert!(range(&screen).unwrap_err().contains("not on in Windows"));
        screen.ColorSpace = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        assert!(range(&screen).is_ok());
    }

    #[test]
    fn windows_is_told_in_its_own_units() {
        let of = metadata([0.005, 1000.0, 400.0]);
        assert_eq!((of.MaxMasteringLuminance, of.MinMasteringLuminance, of.MaxContentLightLevel, of.MaxFrameAverageLightLevel), (1000, 50, 1000, 400));
        assert_eq!((of.RedPrimary, of.WhitePoint), ([35400, 14600], [15635, 16450]));
    }

    #[test]
    fn a_number_of_nits_is_kept_in_its_range() {
        let of = |text| nits(text, 80.0, 500.0);
        assert_eq!([None, Some("x"), Some(" 250 "), Some("20"), Some("9000")].map(of), [None, None, Some(250.0), Some(80.0), Some(500.0)]);
    }

    /// (Nothing in the tests turns it on.)
    #[test]
    fn without_the_setting_everything_is_as_it_was() {
        assert_eq!(asked(), None);
        assert_eq!(buffers(DXGI_FORMAT_R8G8B8A8_UNORM), DXGI_FORMAT_R8G8B8A8_UNORM);
        assert_eq!((stands(), on(), top()), (Stands::Off, false, 1.0));
    }
}
