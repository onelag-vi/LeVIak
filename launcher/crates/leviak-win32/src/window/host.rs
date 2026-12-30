//! The display servers of Linux: on Windows, `host_windows.rs` in place of this file.

use std::ffi::OsString;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU8};

use super::*;
use crate::pointer::Pointer;
use crate::settings::WindowSystem;
use crate::wayland;
use crate::x11;
pub use crate::x11::Monitor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeWindow {
    Wayland {
        display: *mut c_void,
        surface: *mut c_void,
    },
    X11 {
        connection: *mut c_void,
        window: u32,
    },
}

#[derive(Clone, Copy)]
pub enum WindowHandle {
    Wayland(usize),
    X11(u32),
}

/// X11: the back and forward buttons held (bits 0 and 1) and the wheel's notches not yet taken
/// (+ up), from the window's button events; the server's pointer query has neither.
static X11_SIDE: AtomicU8 = AtomicU8::new(0);
static X11_WHEEL: AtomicI32 = AtomicI32::new(0);

fn x11_button(button: u8, pressed: bool) {
    match (button, pressed) {
        (4, true) => {
            X11_WHEEL.fetch_add(1, Ordering::Relaxed);
        }
        (5, true) => {
            X11_WHEEL.fetch_sub(1, Ordering::Relaxed);
        }
        (8 | 9, _) => {
            let bit = 1 << (button - 8);
            if pressed {
                X11_SIDE.fetch_or(bit, Ordering::Relaxed);
            } else {
                X11_SIDE.fetch_and(!bit, Ordering::Relaxed);
            }
        }
        _ => {}
    }
}

enum DisplayServer {
    Wayland(wayland::Display),
    X11(x11::Display),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Server {
    Wayland,
    X11,
}

/// The display server to open first, from `display.window_system` and the environment (`var` reads a variable,
/// empty counting as unset). Under gamescope (`GAMESCOPE_WAYLAND_DISPLAY`) with its Xwayland there, `auto` takes X11:
/// gamescope offers HDR10 to X11 windows only, so a Wayland window there is held to SDR. A `WAYLAND_SOCKET` a parent
/// handed over stays Wayland.
fn server(system: WindowSystem, var: impl Fn(&str) -> Option<OsString>) -> Server {
    let set = |name: &str| var(name).is_some_and(|v| !v.is_empty());
    match system {
        WindowSystem::X11 => Server::X11,
        WindowSystem::Wayland => Server::Wayland,
        WindowSystem::Auto if set("WAYLAND_SOCKET") => Server::Wayland,
        WindowSystem::Auto if !set("WAYLAND_DISPLAY") => Server::X11,
        WindowSystem::Auto if set("GAMESCOPE_WAYLAND_DISPLAY") && set("DISPLAY") => Server::X11,
        WindowSystem::Auto => Server::Wayland,
    }
}

impl DisplayServer {
    /// `wayland` and `x11` open only that server; `auto` falls back to the other one when its pick will not open.
    fn open() -> Result<Self, String> {
        let system = crate::settings::settings().window_system;
        let wayland_there = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        let first = server(system, |name| std::env::var_os(name));
        let opened = match first {
            Server::Wayland => wayland::Display::open().map(Self::Wayland),
            Server::X11 => x11::Display::open().map(Self::X11),
        };
        let err = match opened {
            Ok(d) => {
                if system == WindowSystem::Auto && first == Server::X11 && wayland_there("WAYLAND_DISPLAY") {
                    tracing::info!("under gamescope: the window is on its Xwayland, where gamescope offers HDR10");
                }
                return Ok(d);
            }
            Err(e) if system != WindowSystem::Auto => return Err(e),
            Err(e) => e,
        };
        match first {
            Server::Wayland => {
                tracing::warn!(error = %err, "Wayland unavailable; falling back to X11");
                x11::Display::open().map(Self::X11).map_err(|x| format!("Wayland: {err}; X11 fallback: {x}"))
            }
            Server::X11 => {
                tracing::warn!(error = %err, "X11 unavailable; falling back to Wayland");
                wayland::Display::open().map(Self::Wayland).map_err(|w| format!("X11: {err}; Wayland fallback: {w}"))
            }
        }
    }

    fn screen_size(&self) -> Option<(u16, u16)> {
        match self {
            Self::Wayland(d) => d.screen_size(),
            Self::X11(d) => Some(d.screen_size()),
        }
    }

    fn create_window(
        &self,
        width: u16,
        height: u16,
        name: &str,
        fullscreen: bool,
    ) -> Result<WindowHandle, String> {
        match self {
            Self::Wayland(d) => {
                crate::steam_focus::start();
                d.create_window(width, height, name, fullscreen)
                    .map(|surface| WindowHandle::Wayland(surface as usize))
            }
            Self::X11(d) => d
                .create_window(width, height, name, fullscreen)
                .map(WindowHandle::X11),
        }
    }

    fn map(&self, handle: WindowHandle) {
        match (self, handle) {
            (Self::Wayland(d), WindowHandle::Wayland(_)) => d.map(),
            (Self::X11(d), WindowHandle::X11(xid)) => d.map(xid),
            _ => {}
        }
    }
}

static DISPLAY: OnceLock<Result<DisplayServer, String>> = OnceLock::new();

pub fn connected_to_wayland() -> Option<bool> {
    Some(matches!(DISPLAY.get()?.as_ref().ok()?, DisplayServer::Wayland(_)))
}

fn display() -> Result<&'static DisplayServer, String> {
    DISPLAY
        .get_or_init(DisplayServer::open)
        .as_ref()
        .map_err(Clone::clone)
}

pub fn connect_display() -> Result<(), String> {
    display().map(|_| ())
}

/// The title's window, its backend's name, its id there and its client size.
pub type Made = (WindowHandle, &'static str, usize, (u16, u16));

pub fn create(width: i32, height: i32, fullscreen: bool) -> Result<Made, String> {
    let display = display()?;
    let (w, h) = fit(width, height, display.screen_size().unwrap_or((1920, 1080)));
    let handle = display.create_window(w, h, TITLE_NAME, fullscreen)?;
    let (backend, id) = match handle {
        WindowHandle::Wayland(surface) => ("wayland", surface),
        WindowHandle::X11(xid) => ("x11", xid as usize),
    };
    Ok((handle, backend, id, (w, h)))
}

/// Starts what the window needs once the title has it.
pub fn created(handle: WindowHandle) {
    if matches!(handle, WindowHandle::Wayland(_)) {
        crate::steam_input::start();
    }
    if let Ok(display) = display() {
        pump_events(display, handle);
    }
}

pub fn show(handle: WindowHandle) {
    if let Ok(display) = display() {
        display.map(handle);
    }
}

pub fn set_fullscreen(handle: Option<WindowHandle>, fullscreen: bool) {
    match (display(), handle) {
        (Ok(DisplayServer::Wayland(d)), _) => d.set_fullscreen(fullscreen),
        (Ok(DisplayServer::X11(d)), Some(WindowHandle::X11(w))) => d.set_fullscreen(w, fullscreen),
        _ => {}
    }
}

pub fn title_window() -> Option<NativeWindow> {
    let window = (*WINDOW.lock().unwrap_or_else(|e| e.into_inner()))?;
    match (display().ok()?, window.handle) {
        (DisplayServer::Wayland(d), WindowHandle::Wayland(surface)) => {
            Some(NativeWindow::Wayland {
                display: d.raw_display(),
                surface: surface as *mut c_void,
            })
        }
        (DisplayServer::X11(d), WindowHandle::X11(xid)) => Some(NativeWindow::X11 {
            connection: d.connection(),
            window: xid,
        }),
        _ => None,
    }
}

/// A window or surface of the display, not the title's, for `f` to ask a Vulkan surface of it what it offers.
pub fn with_probe_surface<R>(f: impl FnOnce(NativeWindow) -> R) -> Option<R> {
    let made = match display().ok()? {
        DisplayServer::Wayland(d) => d.with_bare_surface(|surface| {
            f(NativeWindow::Wayland { display: d.raw_display(), surface })
        }),
        DisplayServer::X11(d) => d.with_bare_window(|window| {
            f(NativeWindow::X11 { connection: d.connection(), window })
        }),
    };
    made.map_err(|error| tracing::warn!(%error, "no probe surface")).ok()
}

/// The luminances of each output the title may be shown on, with that output: one once its window is on an output
/// or certain to open on one, else every output there is. Wayland only: X11 (gamescope's included) reports none.
pub fn display_luminances() -> Result<Vec<(crate::wayland::Luminance, String)>, String> {
    match display()? {
        DisplayServer::Wayland(d) => d.output_luminances(),
        DisplayServer::X11(_) => Err("X11 reports no display luminance".into()),
    }
}

pub fn screen_size() -> Option<(u32, u32)> {
    let (w, h) = display().ok()?.screen_size()?;
    (w > 0 && h > 0).then_some((u32::from(w), u32::from(h)))
}

pub fn client_size() -> Option<(u32, u32)> {
    match display().ok()? {
        DisplayServer::Wayland(d) => d.client_size(),
        DisplayServer::X11(_) => None,
    }
}

pub fn size_line() -> Option<String> {
    match display().ok()? {
        DisplayServer::Wayland(d) => Some(d.size_line()),
        DisplayServer::X11(_) => None,
    }
}

pub fn focused() -> bool {
    let Some(handle) = title_handle() else {
        return false;
    };
    match (display().ok(), handle) {
        (Some(DisplayServer::Wayland(d)), WindowHandle::Wayland(_)) => d.focused(),
        (Some(DisplayServer::X11(d)), WindowHandle::X11(xid)) => d.focus() == Some(xid),
        _ => false,
    }
}

/// The keys held, the injected ones left out.
pub fn keys_held() -> Vec<u8> {
    match display().ok() {
        Some(DisplayServer::Wayland(d)) => d.keys_down(),
        Some(DisplayServer::X11(d)) => d
            .keymap()
            .map(|keymap| crate::keys::held(&keymap))
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

pub fn key_held(vk: u8) -> bool {
    match display().ok() {
        Some(DisplayServer::Wayland(d)) => d.key_down(vk),
        Some(DisplayServer::X11(d)) => d
            .keymap()
            .map(|keymap| crate::keys::held_contains(&keymap, vk))
            .unwrap_or(false),
        None => false,
    }
}

/// What `vk` types with the modifiers held now, so `_shift` is not asked.
pub fn layout_character(vk: u8, _shift: bool) -> Option<u32> {
    match display().ok() {
        Some(DisplayServer::Wayland(d)) => d.key_character(vk),
        Some(DisplayServer::X11(d)) => d.key_character(vk),
        None => None,
    }
}

pub fn pointer() -> Option<Pointer> {
    match (display().ok()?, title_handle()?) {
        (DisplayServer::Wayland(d), WindowHandle::Wayland(_)) => d.pointer(),
        (DisplayServer::X11(d), WindowHandle::X11(xid)) => d.pointer(xid).map(|p| {
            let side = X11_SIDE.load(Ordering::Relaxed);
            Pointer {
                side: [side & 1 != 0, side & 2 != 0],
                ..p
            }
        }),
        _ => None,
    }
}

pub fn take_wheel() -> i32 {
    match display().ok() {
        Some(DisplayServer::Wayland(d)) => d.take_wheel(),
        Some(DisplayServer::X11(_)) => X11_WHEEL.swap(0, Ordering::Relaxed),
        None => 0,
    }
}

pub fn warp_pointer(x: i32, y: i32) -> Option<(i32, i32)> {
    match (display().ok()?, title_handle()?) {
        (DisplayServer::X11(d), WindowHandle::X11(xid)) => {
            d.warp_pointer(xid, i16::try_from(x).ok()?, i16::try_from(y).ok()?);
            d.pointer(xid).filter(|p| p.same_screen).map(|p| (p.x, p.y))
        }
        _ => None,
    }
}

pub fn hide_cursor(hidden: bool) {
    match (display().ok(), title_handle()) {
        (Some(DisplayServer::Wayland(d)), Some(WindowHandle::Wayland(_))) => d.hide_cursor(hidden),
        (Some(DisplayServer::X11(d)), Some(WindowHandle::X11(xid))) => d.hide_cursor(xid, hidden),
        _ => {}
    }
}

/// Engages or releases pointer lock (on Wayland, `zwp_pointer_constraints_v1`
/// + hidden cursor; on X11, hidden cursor so Xwayland locks warps).
pub fn set_pointer_locked(locked: bool) {
    match (display().ok(), title_handle()) {
        (Some(DisplayServer::Wayland(d)), Some(WindowHandle::Wayland(_))) => {
            d.set_pointer_locked(locked)
        }
        (Some(DisplayServer::X11(d)), Some(WindowHandle::X11(xid))) => d.hide_cursor(xid, locked),
        _ => {}
    }
}

/// On Wayland, where the locked pointer appears once released, in the title window's surface
/// coordinates (it takes effect at the next present; Wayland lets no client place the pointer
/// otherwise). False elsewhere: X11 places a pointer with [`warp_pointer`].
pub fn set_cursor_position_hint(x: f64, y: f64) -> bool {
    match (display().ok(), title_handle()) {
        (Some(DisplayServer::Wayland(d)), Some(WindowHandle::Wayland(_))) => {
            d.set_cursor_position_hint(x, y);
            true
        }
        _ => false,
    }
}

pub fn set_pointer_confined(confined: bool) -> bool {
    match (display().ok(), title_handle()) {
        (Some(DisplayServer::Wayland(d)), Some(WindowHandle::Wayland(_))) => {
            d.set_pointer_confined(confined);
            true
        }
        _ => false,
    }
}

pub fn take_pointer_delta() -> Option<(i32, i32)> {
    match display().ok()? {
        DisplayServer::Wayland(d) => Some(d.take_pointer_delta()),
        DisplayServer::X11(_) => None,
    }
}

pub(crate) fn pending_pointer_delta() -> Option<[f64; 2]> {
    match display().ok()? {
        DisplayServer::Wayland(d) => d.pending_pointer_delta(),
        DisplayServer::X11(_) => Some([0.0; 2]),
    }
}

/// Whether display queries (`focused`, `pointer`, `keys_down`) block on a synchronous round-trip.
pub fn queries_block() -> bool {
    matches!(display().ok(), Some(DisplayServer::X11(_)))
}

pub(crate) fn inject_pointer_motion(dx: f64, dy: f64) {
    if let Ok(DisplayServer::Wayland(d)) = display() {
        d.inject_pointer_motion(dx, dy);
    }
}

/// X11 expects width and height followed by top-down ARGB pixels.
pub(crate) fn icon_cardinals() -> Vec<u32> {
    let Ok(icon) = image::load_from_memory_with_format(TITLE_ICON, image::ImageFormat::Png) else {
        return Vec::new();
    };
    let rgba = icon.into_rgba8();
    let mut out = Vec::with_capacity(2 + rgba.len() / 4);
    out.extend([rgba.width(), rgba.height()]);
    out.extend(rgba.pixels().map(|pixel| {
        let [r, g, b, a] = pixel.0;
        u32::from_be_bytes([a, r, g, b])
    }));
    out
}

/// The title window's client size.
pub fn size(handle: WindowHandle) -> Option<(i32, i32)> {
    match (display().ok()?, handle) {
        (DisplayServer::X11(d), WindowHandle::X11(xid)) => {
            d.size(xid).map(|(w, h)| (i32::from(w), i32::from(h)))
        }
        (DisplayServer::Wayland(d), WindowHandle::Wayland(_)) => {
            d.client_size().map(|(w, h)| (w as i32, h as i32))
        }
        _ => None,
    }
}

fn unanswered(call: &'static str, what: &str) {
    static SAID: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&call) {
        said.push(call);
        tracing::error!(call, what, "USER32: this host cannot answer, and the call fails");
    }
}

fn x11_window(handle: WindowHandle, call: &'static str) -> Option<(&'static x11::Display, u32)> {
    match (display().ok()?, handle) {
        (DisplayServer::X11(d), WindowHandle::X11(xid)) => Some((d, xid)),
        _ => {
            unanswered(call, "a Wayland surface has no position on a screen");
            None
        }
    }
}

/// Where `point` of the title window's client area is on the screen.
pub fn to_screen(handle: WindowHandle, [x, y]: [i32; 2], call: &'static str) -> Option<[i32; 2]> {
    let (d, xid) = x11_window(handle, call)?;
    let (x, y) = d.to_root(xid, i16::try_from(x).ok()?, i16::try_from(y).ok()?)?;
    Some([x, y])
}

pub fn monitors(call: &'static str) -> Option<Vec<Monitor>> {
    let Ok(DisplayServer::X11(d)) = display() else {
        return None;
    };
    let monitors = d.monitors().filter(|m| !m.is_empty());
    if monitors.is_none() {
        unanswered(call, "the X server lists no monitors (RandR 1.5)");
    }
    monitors
}

/// The part of `m` no panel covers.
pub fn work_area(m: &Monitor, call: &'static str) -> Option<RECT> {
    let Ok(DisplayServer::X11(d)) = display() else {
        return None;
    };
    let Some([x, y, w, h]) = d.work_area() else {
        unanswered(call, "the work area: the window manager publishes no _NET_WORKAREA");
        return None;
    };
    Some(RECT {
        left: m.x.max(x),
        top: m.y.max(y),
        right: (m.x + m.width).min(x + w),
        bottom: (m.y + m.height).min(y + h),
    })
}

fn pump_events(display: &'static DisplayServer, handle: WindowHandle) {
    match (display, handle) {
        (DisplayServer::Wayland(display), WindowHandle::Wayland(_)) => {
            leviak_linux::thread::spawn(
                leviak_linux::thread::Class::Io,
                "wayland events",
                0,
                move || {
                    while let Some(event) = display.wait_event() {
                        match event {
                            wayland::Event::Close => crate::psm::end_title("window closed"),
                            wayland::Event::ToggleFullscreen => {
                                let fullscreen = change_mode(&FULLSCREEN, ModeChange::Toggle, |fullscreen| {
                                    display.set_fullscreen(fullscreen)
                                });
                                tracing::info!(?fullscreen, "native Wayland window toggled fullscreen");
                            }
                        }
                    }
                    crate::psm::end_title("lost the Wayland connection");
                },
            )
            .expect("spawn the Wayland event thread");
        }
        (DisplayServer::X11(display), WindowHandle::X11(xid)) => {
            leviak_linux::thread::spawn(
                leviak_linux::thread::Class::Io,
                "x11 events",
                0,
                move || {
                    let mut down = [false; 256];
                    let mut last_release = None;
                    while let Some(event) = display.wait_event() {
                        match event {
                            x11::Event::Close(window) if window == xid => {
                                crate::psm::end_title("window closed")
                            }
                            x11::Event::KeyPress {
                                window,
                                keycode,
                                state,
                                time,
                            } if window == xid => {
                                // X11 auto-repeat may send a release/press pair at the same time.
                                let held = std::mem::replace(&mut down[keycode as usize], true);
                                if held || last_release.take() == Some((keycode, time)) {
                                    continue;
                                }
                                if keycode == x11::KEYCODE_RETURN && (state & x11::MOD1_MASK) != 0 {
                                    let fullscreen = change_mode(&FULLSCREEN, ModeChange::Toggle, |fullscreen| {
                                        display.set_fullscreen(xid, fullscreen)
                                    });
                                    tracing::info!(?fullscreen, "native X11 window toggled fullscreen");
                                } else if let Some(vk) = crate::keys::virtual_key(keycode) {
                                    console_overlay::press(
                                        vk,
                                        || key_text(vk, state & 1 != 0),
                                        || display.ignore_held_keys(),
                                    );
                                }
                            }
                            x11::Event::KeyRelease {
                                window,
                                keycode,
                                time,
                            } if window == xid => {
                                down[keycode as usize] = false;
                                last_release = Some((keycode, time));
                            }
                            x11::Event::Button {
                                window,
                                button,
                                pressed,
                            } if window == xid => x11_button(button, pressed),
                            x11::Event::Focus { window, focused } if window == xid => {
                                down.fill(false);
                                last_release = None;
                                if focused {
                                    display.ignore_held_keys();
                                }
                                x11::keep_display_on(focused)
                            }
                            x11::Event::Error { code, sequence } => {
                                tracing::warn!(code, sequence, "X request refused")
                            }
                            _ => {}
                        }
                    }
                    crate::psm::end_title("lost the X connection");
                },
            )
            .expect("spawn the X event thread");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_takes_wayland_except_under_gamescope_with_its_xwayland() {
        let gamescope = [("WAYLAND_DISPLAY", "gamescope-0"), ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"), ("DISPLAY", ":1")];
        let cases: &[(WindowSystem, &[(&str, &str)], Server)] = &[
            (WindowSystem::Auto, &[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")], Server::Wayland),
            (WindowSystem::Auto, &[("WAYLAND_SOCKET", "5")], Server::Wayland),
            // A socket a parent handed over is Wayland, gamescope's variables or not.
            (WindowSystem::Auto, &[("WAYLAND_SOCKET", "5"), ("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0"), ("DISPLAY", ":1")], Server::Wayland),
            (WindowSystem::Auto, &[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")], Server::X11),
            (WindowSystem::Auto, &[("DISPLAY", ":0")], Server::X11),
            // gamescope --expose-wayland: its Wayland socket, its Xwayland, and the WSI layer's variable.
            (WindowSystem::Auto, &gamescope, Server::X11),
            // No X server to go to: Wayland is the only window there is.
            (WindowSystem::Auto, &gamescope[..2], Server::Wayland),
            (WindowSystem::Auto, &[gamescope[0], ("GAMESCOPE_WAYLAND_DISPLAY", ""), gamescope[2]], Server::Wayland),
            (WindowSystem::Wayland, &gamescope, Server::Wayland),
            (WindowSystem::X11, &[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")], Server::X11),
        ];
        for &(system, vars, want) in cases {
            let got = server(system, |name| vars.iter().find(|(k, _)| *k == name).map(|(_, v)| OsString::from(v)));
            assert_eq!(got, want, "{system:?} with {vars:?}");
        }
    }
}
