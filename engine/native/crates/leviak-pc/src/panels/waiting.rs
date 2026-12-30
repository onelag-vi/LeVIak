//! What the player sees while something takes minutes before the game's own window is there (docs/PC_RENDER.md, "Pipelines before play"): what is being
//! done, how far it is, how long that takes, and a button to go on without waiting.
//!
//! It is a small window of its own, painted like a panel and with a thread of its own, so that it answers while the rest works. It stays until the
//! game's window is in front. If it went before that, Windows would hand the foreground to another program, and the game would begin behind that one.
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering::{Acquire, Release};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ScreenToClient,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_RETURN, VK_SPACE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::leviak::{Picture, splash};
use super::f1::i18n;
use super::paint::Canvas;

/// What the player wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Wish {
    Wait,
    /// To play now.
    GoOn,
    /// Not to play at all: the window was closed.
    End,
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    /// How far it is: all of it is one.
    part: f32,
    left: Option<Duration>,
    /// It is over, and the game is starting.
    begins: bool,
}

/// What the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Spot {
    None,
    Button,
    Close,
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WISH: AtomicU8 = AtomicU8::new(Wish::Wait as u8);
/// What stands there, and since when it says how long it takes.
static NOW: Mutex<(Now, Option<Instant>)> = Mutex::new((Now { part: 0.0, left: None, begins: false }, None));
static OVER: AtomicU8 = AtomicU8::new(Spot::None as u8);
static DOWN: AtomicU8 = AtomicU8::new(Spot::None as u8);
/// It is to be painted anew, and has been told so.
static STALE: AtomicBool = AtomicBool::new(false);

/// Messages of ours: something in it is new; it is not needed any more.
const NEW: u32 = WM_APP + 1;
const GOES: u32 = WM_APP + 2;
/// Windows': the pointer went.
const WM_MOUSELEAVE: u32 = 0x02A3;

fn now() -> MutexGuard<'static, (Now, Option<Instant>)> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- What others say to it ---------------------------------------------------------------------------------------------------------------

/// Shows it. Whether it is there: without it all goes on the same, only nobody sees it.
pub(crate) fn open() -> bool {
    *now() = Default::default();
    WISH.store(Wish::Wait as u8, Release);
    let (tell, there) = channel();
    let lives = move || {
        let window = make();
        let _ = tell.send(window.is_some());
        if window.is_some() {
            // SAFETY: messages for this thread's window, with room for one.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    };
    std::thread::Builder::new().name("pc-waiting".into()).spawn(lives).is_ok() && there.recv() == Ok(true)
}

/// This part of it is done (all is one), and the rest takes so long.
pub(crate) fn at(part: f32, left: Option<Duration>) {
    /// (Or it would jump to and fro between two numbers.)
    const STAYS: Duration = Duration::from_secs(3);
    let mut n = now();
    let (was, since) = *n;
    let left = if was.left.is_none() || since.is_none_or(|s| s.elapsed() >= STAYS) { left } else { was.left };
    // (A step at every fifth of a percent: the whole screen is painted for each.)
    let is = Now { part: (part.clamp(0.0, 1.0) * 500.0).floor() / 500.0, left, ..was };
    if is != was {
        *n = (is, if left == was.left { since } else { Some(Instant::now()) });
        drop(n);
        anew();
    }
}

pub(crate) fn wish() -> Wish {
    match WISH.load(Acquire) {
        1 => Wish::GoOn,
        2 => Wish::End,
        _ => Wish::Wait,
    }
}

/// There is nothing to wait for any more but the game's own window.
pub(crate) fn begins() {
    now().0.begins = true;
    anew();
}

/// The game's window is in front.
pub(crate) fn over() {
    post(GOES);
}

fn post(message: u32) {
    let window = WINDOW.load(Acquire);
    if window != 0 {
        // SAFETY: a message with nothing in it, for a window of ours. (If that has gone, Windows says no.)
        unsafe { PostMessageW(window as HWND, message, 0, 0) };
    }
}

fn anew() {
    if !STALE.swap(true, Release) {
        post(NEW);
    }
}

// ---- What stands in it -------------------------------------------------------------------------------------------------------------------

/// The height of a panel's text on a screen that shows everything as large as it is.
const EM: f32 = 16.0;

/// The screen it covers: width, height; and what never changes on it.
static SCREEN: Mutex<([u32; 2], Option<Picture>)> = Mutex::new(([0; 2], None));

fn says(now: &Now, over: Spot) -> splash::Says {
    let over = [over == Spot::Button, over == Spot::Close];
    if now.begins {
        return splash::Says { part: 1.0, line: i18n::text("deluxe.wait.begins").to_owned(), below: String::new(), button: None, over };
    }
    splash::Says {
        part: now.part,
        line: format!("{}  \u{b7}  {} %", i18n::text("deluxe.wait.what"), (now.part * 100.0) as u32),
        below: format!("{}  \u{b7}  {}", how_long(now.left), i18n::text("deluxe.wait.why")),
        button: Some(i18n::text("deluxe.wait.play").to_owned()),
        over,
    }
}

fn how_long(left: Option<Duration>) -> String {
    match left.map(|l| l.as_secs()) {
        None => i18n::text("deluxe.wait.unknown").to_owned(),
        Some(0..=60) => i18n::text("deluxe.wait.minute").to_owned(),
        Some(seconds) => i18n::format("deluxe.wait.minutes", &[&seconds.div_ceil(60)]),
    }
}

/// What of it a place in the window belongs to.
fn spot(at: [f32; 2], [width, height]: [u32; 2], begins: bool) -> Spot {
    let on = |[x, y, w, h]: [f32; 4]| at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h;
    let [button, close] = splash::places(width, height);
    if on(close) {
        Spot::Close
    } else if on(button) && !begins {
        Spot::Button
    } else {
        Spot::None
    }
}

// ---- The window --------------------------------------------------------------------------------------------------------------------------

pub(super) fn em(window: HWND) -> f32 {
    // SAFETY: a plain question.
    EM * unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

fn make() -> Option<HWND> {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, name) = (wide("leviak-waiting"), wide("Leviak"));
    // SAFETY: plain creations, with texts that have an end; the window belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(null());
        let of = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        // (It may be there from the last time.)
        RegisterClassExW(&of);
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut screen: MONITORINFO = std::mem::zeroed();
        screen.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut screen);
        let r = crate::system::screens::first().map_or(screen.rcMonitor, |s| s.all);
        let (more, style) = (WS_EX_LAYERED | WS_EX_APPWINDOW, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX);
        let window = CreateWindowExW(more, class.as_ptr(), name.as_ptr(), style, r.left, r.top, 1, 1, null_mut(), null_mut(), module, null());
        if window.is_null() {
            return None;
        }
        let size = [(r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32];
        *screen_now() = (size, splash::ground(size[0], size[1]));
        WINDOW.store(window as isize, Release);
        crate::system::iconed(window);
        show(window);
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        Some(window)
    }
}

fn screen_now() -> MutexGuard<'static, ([u32; 2], Option<Picture>)> {
    SCREEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Paints it, and makes it as large as the screen.
fn show(window: HWND) {
    STALE.store(false, Release);
    let is = now().0;
    let over = [Spot::None, Spot::Button, Spot::Close][usize::from(OVER.load(Acquire).min(2))];
    let screen = screen_now();
    let Some(ground) = &screen.1 else { return };
    let whole = splash::paint(ground, &says(&is, over));
    drop(screen);
    put(window, &whole);
}

/// A picture into a layered window of this thread, which takes its size.
pub(super) fn put(window: HWND, of: &Picture) {
    let texels = of.pixels.iter().map(|&[r, g, b]| 0xff00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).collect();
    lay(window, Ok(([of.width, of.height], texels)));
}

/// Texels into a layered window of this thread.
pub(super) fn lay(window: HWND, painted: Result<([u32; 2], Vec<u32>), String>) {
    let there = painted.and_then(|(size, texels)| {
        let mut canvas = Canvas::new(size.map(|n| n as usize))?;
        canvas.texels().copy_from_slice(&texels);
        Ok((size, canvas))
    });
    let Ok((size, canvas)) = there else { return };
    let size = SIZE { cx: size[0] as i32, cy: size[1] as i32 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: a window of this thread and a picture as large as is said.
    unsafe { UpdateLayeredWindow(window, null_mut(), null(), &size, canvas.dc(), &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA) };
}

/// The pointer is over something else.
fn over_is(window: HWND, spot: Spot) {
    if OVER.swap(spot as u8, Release) != spot as u8 {
        show(window);
    }
}

fn wants(what: Wish) {
    WISH.store(what as u8, Release);
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    const STILL_DOWN: isize = 1 << 30;
    let place = |lparam: LPARAM| POINT { x: i32::from(lparam as i16), y: i32::from((lparam >> 16) as i16) };
    let on = |at: POINT| spot([at.x as f32, at.y as f32], screen_now().0, now().0.begins);
    match message {
        NEW => show(window),
        // SAFETY: this thread's window.
        GOES => _ = unsafe { DestroyWindow(window) },
        WM_DESTROY => {
            WINDOW.store(0, Release);
            // SAFETY: a plain call: this thread is done.
            unsafe { PostQuitMessage(0) };
        }
        WM_CLOSE => {
            wants(Wish::End);
            // (What is begun comes to its end first; nobody has to look at that.)
            // SAFETY: this thread's window.
            unsafe { ShowWindow(window, SW_HIDE) };
        }
        // Everywhere but where one can press it is held like by its title.
        WM_NCHITTEST => {
            let mut at = place(lparam);
            // SAFETY: a plain conversion.
            unsafe { ScreenToClient(window, &mut at) };
            let _ = at;
            return HTCLIENT as LRESULT;
        }
        WM_MOUSEMOVE => {
            let mut leaves = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            // SAFETY: a plain request.
            unsafe { TrackMouseEvent(&mut leaves) };
            over_is(window, on(place(lparam)));
        }
        WM_MOUSELEAVE => over_is(window, Spot::None),
        WM_LBUTTONDOWN => DOWN.store(on(place(lparam)) as u8, Release),
        WM_LBUTTONUP => {
            let was = DOWN.swap(Spot::None as u8, Release);
            match on(place(lparam)) {
                Spot::Button if was == Spot::Button as u8 => wants(Wish::GoOn),
                // SAFETY: a message for this thread's window.
                Spot::Close if was == Spot::Close as u8 => _ = unsafe { PostMessageW(window, WM_CLOSE, 0, 0) },
                _ => {}
            }
        }
        WM_KEYDOWN if lparam & STILL_DOWN == 0 && [VK_RETURN, VK_SPACE].contains(&(wparam as u16)) && !now().0.begins => wants(Wish::GoOn),
        WM_DPICHANGED if lparam != 0 => {
            // SAFETY: Windows sends the place it proposes along.
            let r = unsafe { *(lparam as *const RECT) };
            // SAFETY: this thread's window.
            unsafe { SetWindowPos(window, null_mut(), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            show(window);
        }
        // SAFETY: as Windows gave them.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_is_and_how_long_it_takes() {
        i18n::initialize(Some("es"));
        let is = Now { part: 0.439, left: Some(Duration::from_secs(341)), begins: false };
        let s = says(&is, Spot::None);
        assert!(s.line.contains("43 %") && s.below.contains('6') && s.button.is_some(), "{s:?}");
        let s = says(&Now { begins: true, ..is }, Spot::None);
        assert!(s.part == 1.0 && s.button.is_none() && !s.line.contains('%'), "{s:?}");
    }

    #[test]
    fn one_can_press_the_button_and_the_cross() {
        let screen = [2560, 1440];
        let middle = |[x, y, w, h]: [f32; 4]| [x + w / 2.0, y + h / 2.0];
        let [button, close] = splash::places(2560, 1440).map(middle);
        assert_eq!([spot(button, screen, false), spot(close, screen, false), spot([9.0, 9.0], screen, false)], [Spot::Button, Spot::Close, Spot::None]);
        assert_eq!(spot(button, screen, true), Spot::None);
    }

    /// The window itself, as Windows has it: what is pressed on it is heard, and it goes when it is told to.
    #[test]
    fn the_window_hears_what_is_pressed_and_goes_when_it_is_told_to() {
        assert!(open());
        let window = WINDOW.load(Acquire) as HWND;
        assert!(!window.is_null() && wish() == Wish::Wait);
        at(0.43, Some(Duration::from_secs(341)));
        let size = screen_now().0;
        let [button, _] = splash::places(size[0], size[1]);
        let middle = |[x, y, w, h]: [f32; 4]| ((y + h / 2.0) as isize) << 16 | (x + w / 2.0) as isize;
        // SAFETY: messages for a window of this process; they are answered before this goes on.
        let send = |message, wparam, lparam| unsafe { SendMessageW(window, message, wparam, lparam) };
        // Pressed beside the button and let go on it: that is nothing.
        send(WM_LBUTTONDOWN, 0, 0);
        send(WM_LBUTTONUP, 0, middle(button));
        assert_eq!(wish(), Wish::Wait);
        send(WM_LBUTTONDOWN, 0, middle(button));
        send(WM_LBUTTONUP, 0, middle(button));
        assert_eq!(wish(), Wish::GoOn);
        wants(Wish::Wait);
        // A key that was down before the window came is not for it.
        send(WM_KEYDOWN, usize::from(VK_RETURN), 1 << 30);
        assert_eq!(wish(), Wish::Wait);
        send(WM_CLOSE, 0, 0);
        assert_eq!(wish(), Wish::End);
        // SAFETY: plain questions.
        let there = || unsafe { IsWindow(window) } != 0;
        assert!(there());
        begins();
        over();
        let began = Instant::now();
        while there() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!there() && WINDOW.load(Acquire) == 0);
        // (Nobody is there to hear it.)
        at(0.5, None);
        over();
    }
}
