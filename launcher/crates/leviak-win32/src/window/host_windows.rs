//! The title's window on Windows. A thread of its own makes it and reads all its messages, so it
//! answers Windows whatever the title's threads are busy with.

use std::cell::Cell;
use std::ptr;
use std::sync::Once;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use super::*;
use std::sync::atomic::AtomicU64;
use crate::pointer::Pointer;

#[path = "display.rs"]
mod display;

type Procedure = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetSystemMetrics(which: i32) -> i32;
    #[link_name = "MapVirtualKeyW"]
    fn map_key(code: u32, how: u32) -> u32;
    #[link_name = "ToUnicode"]
    fn to_unicode(key: u32, scan: u32, held: *const u8, out: *mut u16, len: i32, flags: u32) -> i32;
    #[link_name = "RegisterClassExW"]
    fn register_class(class: *const ClassDescription) -> u16;
    #[link_name = "CreateWindowExW"]
    fn create_window(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: *mut c_void,
        parameter: *mut c_void,
    ) -> usize;
    #[link_name = "DestroyWindow"]
    fn destroy_window(window: usize) -> i32;
    #[link_name = "DefWindowProcW"]
    fn default_procedure(window: usize, message: u32, wparam: usize, lparam: isize) -> isize;
    #[link_name = "GetMessageW"]
    fn get_message(message: *mut Message, window: usize, min: u32, max: u32) -> i32;
    #[link_name = "DispatchMessageW"]
    fn dispatch(message: *const Message) -> isize;
    #[link_name = "PostMessageW"]
    fn post(window: usize, message: u32, wparam: usize, lparam: isize) -> i32;
    #[link_name = "ShowWindow"]
    fn show_window(window: usize, how: i32) -> i32;
    #[link_name = "IsWindowVisible"]
    fn is_visible(window: usize) -> i32;
    fn SetForegroundWindow(window: usize) -> i32;
    #[link_name = "SetWindowPos"]
    fn place(window: usize, after: usize, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn GetWindowPlacement(window: usize, placement: *mut Placement) -> i32;
    fn SetWindowPlacement(window: usize, placement: *const Placement) -> i32;
    #[link_name = "SetWindowLongPtrW"]
    fn set_long(window: usize, which: i32, value: isize) -> isize;
    fn AdjustWindowRectExForDpi(rect: *mut RECT, style: u32, menu: i32, extended: u32, dpi: u32) -> i32;
    fn GetDpiForWindow(window: usize) -> u32;
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    #[link_name = "GetClientRect"]
    fn client_rect(window: usize, rect: *mut RECT) -> i32;
    #[link_name = "ClientToScreen"]
    fn from_client(window: usize, point: *mut [i32; 2]) -> i32;
    #[link_name = "ScreenToClient"]
    fn to_client(window: usize, point: *mut [i32; 2]) -> i32;
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ClipCursor(rect: *const RECT) -> i32;
    fn LoadCursorW(instance: *mut c_void, name: usize) -> usize;
    fn SetCursor(cursor: usize) -> usize;
    fn WindowFromPoint(point: Point) -> usize;
    fn SetCapture(window: usize) -> usize;
    fn ReleaseCapture() -> i32;
    fn CreateIconFromResourceEx(
        bits: *const u8,
        size: u32,
        icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> usize;
    fn RegisterRawInputDevices(devices: *const RawDevice, count: u32, size: u32) -> i32;
    fn GetRawInputData(input: isize, what: u32, data: *mut RawMouse, size: *mut u32, header: u32) -> u32;
    fn EnumDisplayMonitors(
        context: usize,
        clip: *const RECT,
        each: unsafe extern "system" fn(usize, usize, *const RECT, isize) -> i32,
        parameter: isize,
    ) -> i32;
    #[link_name = "GetMonitorInfoW"]
    fn monitor_info(monitor: usize, info: *mut MonitorInfo) -> i32;
    #[link_name = "MonitorFromWindow"]
    fn monitor_of(window: usize, flags: u32) -> usize;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStockObject(which: i32) -> usize;
}

#[link(name = "imm32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImmAssociateContext(window: usize, context: usize) -> usize;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn SetThreadExecutionState(state: u32) -> u32;
}

/// `POINT`, for the one call that takes it by value.
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

/// `WNDCLASSEXW`.
#[repr(C)]
struct ClassDescription {
    size: u32,
    style: u32,
    procedure: Procedure,
    class_extra: i32,
    window_extra: i32,
    instance: *mut c_void,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: *const u16,
    name: *const u16,
    small_icon: usize,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: [i32; 2],
    private: u32,
}

/// `WINDOWPLACEMENT`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Placement {
    length: u32,
    flags: u32,
    show: u32,
    minimized: [i32; 2],
    maximized: [i32; 2],
    normal: RECT,
}

/// `MONITORINFOEXW`.
#[repr(C)]
#[derive(Default)]
struct MonitorInfo {
    size: u32,
    whole: RECT,
    work: RECT,
    flags: u32,
    device: [u16; 32],
}

/// `RAWINPUTDEVICE`.
#[repr(C)]
struct RawDevice {
    page: u16,
    usage: u16,
    flags: u32,
    window: usize,
}

/// `RAWINPUT` of a mouse.
#[repr(C)]
#[derive(Default)]
struct RawMouse {
    kind: u32,
    size: u32,
    device: usize,
    wparam: usize,
    flags: u16,
    buttons: u32,
    raw_buttons: u32,
    x: i32,
    y: i32,
    extra: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeWindow {
    Win32 { instance: *mut c_void, window: *mut c_void },
}

/// The window's `HWND`.
pub type WindowHandle = usize;

/// The title's window, its backend's name, its id there and its client size.
pub type Made = (WindowHandle, &'static str, usize, (u16, u16));

pub struct Monitor {
    pub name: u32,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    work: RECT,
    device: String,
}

/// What the mouse is kept to while the window has the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Hold {
    #[default]
    Free,
    /// One point: only [`take_pointer_delta`] tells of its motion.
    Locked,
    /// The window's client area.
    Confined,
}

struct Input {
    /// The places of the keys down, by the numbers Linux has for them.
    keys: Vec<u32>,
    buttons: [bool; 3],
    side: [bool; 2],
    /// The wheel's motion not yet taken, in 120ths of a notch (+ up).
    wheel: i32,
    moved: (i32, i32),
    /// Where a mouse that reports places, not motion, was last.
    place: Option<(i32, i32)>,
    hold: Hold,
    hidden: bool,
    /// Where the pointer goes once let go, in the client area.
    hint: Option<[i32; 2]>,
    /// The point of the screen a pointer just let go is put at, kept there until [`LANDED`].
    landing: Option<[i32; 2]>,
    /// The window's frame has the mouse: the window is being moved, sized or closed.
    framed: bool,
    clipped: bool,
}

const UNTOUCHED: Input = Input {
    keys: Vec::new(),
    buttons: [false; 3],
    side: [false; 2],
    wheel: 0,
    moved: (0, 0),
    place: None,
    hold: Hold::Free,
    hidden: false,
    hint: None,
    landing: None,
    framed: false,
    clipped: false,
};

static INPUT: Mutex<Input> = Mutex::new(UNTOUCHED);
static FOCUSED: AtomicBool = AtomicBool::new(false);
/// The client area's width in the high half and height in the low one, kept while the window is minimized.
static CLIENT: AtomicU64 = AtomicU64::new(0);

fn with_input<R>(f: impl FnOnce(&mut Input) -> R) -> R {
    f(&mut INPUT.lock().unwrap_or_else(|e| e.into_inner()))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Makes Windows give this process the screens' own pixels, not scaled ones.
fn see_pixels() {
    const PER_MONITOR_V2: isize = -4;
    static ONCE: Once = Once::new();
    // SAFETY: a context Windows defines; refused when the program already chose one.
    ONCE.call_once(|| unsafe {
        SetProcessDpiAwarenessContext(PER_MONITOR_V2);
    });
}

const FRAMED: u32 = 0x00CF_0000; // WS_OVERLAPPEDWINDOW
const BORDERLESS: u32 = 0x8000_0000; // WS_POPUP
const VISIBLE: u32 = 0x1000_0000;

/// The messages this file sends its window.
const SHOW: u32 = 0x8001;
const FULLSCREEN_MODE: u32 = 0x8002;
const CURSOR: u32 = 0x8003;
const LANDED: u32 = 0x8004;

fn tell(window: usize, message: u32, wparam: usize) {
    // SAFETY: one of the messages above, which carry no pointer.
    unsafe { post(window, message, wparam, 0) };
}

/// What a window's frame adds to its client area.
fn frame(dpi: u32) -> [i32; 2] {
    let mut rect = RECT::default();
    // SAFETY: a valid rectangle.
    unsafe { AdjustWindowRectExForDpi(&mut rect, FRAMED, 0, 0, dpi) };
    [rect.right - rect.left, rect.bottom - rect.top]
}

pub fn create(width: i32, height: i32, fullscreen: bool) -> Result<Made, String> {
    see_pixels();
    let (ready, made) = sync_channel(1);
    leviak_linux::thread::spawn(leviak_linux::thread::Class::Io, "window", 0, move || {
        run(width, height, fullscreen, &ready);
    })
    .map_err(|e| format!("no thread for the window: {e}"))?;
    let window = made.recv().map_err(|e| format!("the window's thread ended: {e}"))??;
    let (w, h) = client_size().unwrap_or_default();
    Ok((window, "win32", window, (w as u16, h as u16)))
}

/// Makes the window, gives it to `ready` and answers its messages.
fn run(width: i32, height: i32, fullscreen: bool, ready: &SyncSender<Result<usize, String>>) {
    let made = make(width, height, fullscreen);
    let failed = made.is_err();
    if ready.send(made).is_err() || failed {
        return;
    }
    let mut message = Message::default();
    // SAFETY: this thread's own messages, handed on as they came.
    unsafe {
        while get_message(&mut message, 0, 0, 0) > 0 {
            dispatch(&message);
        }
    }
}

fn make(width: i32, height: i32, fullscreen: bool) -> Result<usize, String> {
    const ARROW: usize = 32512;
    const BLACK: i32 = 4;
    const ICON: [i32; 2] = [11, 12];
    const SMALL_ICON: [i32; 2] = [49, 50];
    /// `SWP_NOZORDER | SWP_NOACTIVATE`.
    const STILL: u32 = 0x14;
    let failed = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    let name = wide("LeVIakTitle");
    let icon = |side: [i32; 2]| {
        const VERSION: u32 = 0x0003_0000;
        // SAFETY: the picture's own bytes: Windows takes a PNG, and scales it.
        unsafe {
            let [width, height] = side.map(|which| GetSystemMetrics(which));
            CreateIconFromResourceEx(TITLE_ICON.as_ptr(), TITLE_ICON.len() as u32, 1, VERSION, width, height, 0)
        }
    };
    // SAFETY: the description and its strings outlive the call, and the procedure is this file's.
    let (instance, atom) = unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class = ClassDescription {
            size: size_of::<ClassDescription>() as u32,
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: icon(ICON),
            cursor: LoadCursorW(ptr::null_mut(), ARROW),
            background: GetStockObject(BLACK),
            menu: ptr::null(),
            name: name.as_ptr(),
            small_icon: icon(SMALL_ICON),
        };
        (instance, register_class(&class))
    };
    if atom == 0 {
        return Err(failed("RegisterClassExW"));
    }
    let work = wanted_monitor().ok_or("no monitor")?.work;
    let title = wide(TITLE_NAME);
    // SAFETY: the class made above; the window belongs to this thread.
    let window = unsafe {
        let null = ptr::null_mut();
        create_window(0, name.as_ptr(), title.as_ptr(), FRAMED, work.left, work.top, 1, 1, 0, 0, instance, null)
    };
    if window == 0 {
        return Err(failed("CreateWindowExW"));
    }
    // SAFETY: the window made above, by the thread it belongs to.
    unsafe {
        // Keys are read as keys: no input method composes them.
        ImmAssociateContext(window, 0);
        let [extra_width, extra_height] = frame(GetDpiForWindow(window));
        let room = [work.right - work.left - extra_width, work.bottom - work.top - extra_height]
            .map(|side| side.clamp(1, i32::from(u16::MAX)) as u16);
        let (w, h) = fit(width, height, room.into());
        let (w, h) = (i32::from(w) + extra_width, i32::from(h) + extra_height);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;
        place(window, 0, x, y, w, h, STILL);
    }
    if fullscreen {
        go_fullscreen(window, true);
    }
    let mouse = RawDevice { page: 1, usage: 2, flags: 0, window };
    // SAFETY: one device, of the size given.
    if unsafe { RegisterRawInputDevices(&mouse, 1, size_of::<RawDevice>() as u32) } == 0 {
        tracing::error!("{}: the mouse cannot turn the camera", failed("RegisterRawInputDevices"));
    }
    Ok(window)
}

pub fn created(_window: WindowHandle) {}

pub fn show(window: WindowHandle) {
    tell(window, SHOW, 0);
}

pub fn set_fullscreen(window: Option<WindowHandle>, fullscreen: bool) {
    if let Some(window) = window {
        tell(window, FULLSCREEN_MODE, fullscreen.into());
    }
}

thread_local! {
    /// Where the window was before it took the whole monitor.
    static BEFORE: Cell<Option<Placement>> = const { Cell::new(None) };
}

/// Covers a monitor with the window, or puts it back. Called by its own thread.
fn go_fullscreen(window: usize, fullscreen: bool) {
    const STYLE: i32 = -16;
    const NEAREST: u32 = 2;
    /// `SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED`.
    const ONLY_FRAME: u32 = 0x37;
    /// `SWP_NOACTIVATE | SWP_FRAMECHANGED`.
    const WHOLE: u32 = 0x30;
    const HIDE: u32 = 0;
    const NORMAL: u32 = 1;
    const MAXIMIZED: u32 = 3;
    if fullscreen == BEFORE.get().is_some() {
        return;
    }
    // SAFETY: this thread's own window and valid descriptions.
    unsafe {
        let shown = is_visible(window) != 0;
        let visible = if shown { VISIBLE } else { 0 };
        if let Some(mut before) = BEFORE.take() {
            before.show = match before.show {
                _ if !shown => HIDE,
                MAXIMIZED => MAXIMIZED,
                _ => NORMAL,
            };
            set_long(window, STYLE, (FRAMED | visible) as isize);
            SetWindowPlacement(window, &before);
            place(window, 0, 0, 0, 0, 0, ONLY_FRAME);
            return;
        }
        let chosen = fullscreen_output().and_then(|_| wanted_monitor());
        let Some(on) = chosen.or_else(|| described(monitor_of(window, NEAREST))) else {
            return;
        };
        let mut before = Placement { length: size_of::<Placement>() as u32, ..Placement::default() };
        GetWindowPlacement(window, &mut before);
        BEFORE.set(Some(before));
        set_long(window, STYLE, (BORDERLESS | visible) as isize);
        place(window, 0, on.x, on.y, on.width, on.height, WHOLE);
    }
}

fn described(monitor: usize) -> Option<Monitor> {
    let mut info = MonitorInfo { size: size_of::<MonitorInfo>() as u32, ..MonitorInfo::default() };
    // SAFETY: a description of the size it says.
    if unsafe { monitor_info(monitor, &mut info) } == 0 {
        return None;
    }
    let device = String::from_utf16_lossy(&info.device);
    Some(Monitor {
        name: monitor as u32,
        primary: info.flags & MONITORINFOF_PRIMARY != 0,
        x: info.whole.left,
        y: info.whole.top,
        width: info.whole.right - info.whole.left,
        height: info.whole.bottom - info.whole.top,
        work: info.work,
        device: device.trim_end_matches('\0').to_string(),
    })
}

fn all_monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(monitor: usize, _: usize, _: *const RECT, all: isize) -> i32 {
        // SAFETY: the list given below, which nothing else uses meanwhile.
        unsafe { &mut *(all as *mut Vec<Monitor>) }.extend(described(monitor));
        1
    }
    see_pixels();
    let mut all: Vec<Monitor> = Vec::new();
    // SAFETY: `each` takes the list's address, and is called only before this returns.
    unsafe { EnumDisplayMonitors(0, ptr::null(), each, (&raw mut all) as isize) };
    all
}

/// Whether `asked`, as `display.monitor` has it, names `device` (`\\.\DISPLAY1`).
fn names(asked: &str, device: &str) -> bool {
    let bare = |name: &str| name.trim_start_matches(r"\\.\").to_ascii_lowercase();
    bare(asked) == bare(device)
}

/// The monitor the settings name, or else the main one.
fn wanted_monitor() -> Option<Monitor> {
    let mut all = all_monitors();
    let chosen = fullscreen_output().and_then(|asked| {
        let at = all.iter().position(|m| names(&asked, &m.device));
        if at.is_none() {
            let there: Vec<&str> = all.iter().map(|m| m.device.as_str()).collect();
            tracing::warn!(asked, ?there, "display.monitor: no such monitor, so the main one");
        }
        at
    });
    let at = chosen.or_else(|| all.iter().position(|m| m.primary)).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

pub fn monitors(_call: &'static str) -> Option<Vec<Monitor>> {
    Some(all_monitors()).filter(|all| !all.is_empty())
}

pub fn work_area(m: &Monitor, _call: &'static str) -> Option<RECT> {
    Some(m.work)
}

/// The low 16 bits and the 16 above them, as signed numbers.
fn halves(value: usize) -> [i32; 2] {
    [i32::from(value as i16), i32::from((value >> 16) as i16)]
}

/// The place of the key a message is of, by the number Linux has for it: Windows' scan code, save
/// for the keys sent with a prefix.
fn key_place(vk: usize, lparam: isize) -> Option<u32> {
    let scan = (lparam >> 16) as u32 & 0xFF;
    let prefixed = lparam & (1 << 24) != 0;
    Some(match (scan, prefixed) {
        // A program may press a key by its meaning alone.
        (0, _) => {
            let key = match vk {
                0x10 => 0xA0,
                0x11 => 0xA2,
                0x12 => 0xA4,
                _ => u8::try_from(vk).ok()?,
            };
            return (1..=u32::from(u8::MAX)).find(|&place| crate::keys::virtual_key_evdev(place) == Some(key));
        }
        // Pause has Num Lock's code, and Num Lock the prefix.
        (0x45, false) | (0x46, true) => 119,
        (0x45, true) => 69,
        // Print Screen with Alt held.
        (0x54, false) | (0x37, true) => 99,
        (0x73, false) => 89,
        (0x7E, false) => 121,
        (0x1C, true) => 96,
        (0x1D, true) => 97,
        (0x35, true) => 98,
        (0x36, true) => RIGHT_SHIFT,
        (0x38, true) => 100,
        (0x47..=0x49, true) => scan - 0x47 + 102,
        (0x4B, true) => 105,
        (0x4D, true) => 106,
        (0x4F..=0x53, true) => scan - 0x4F + 107,
        (0x5B..=0x5D, true) => scan - 0x5B + 125,
        (1..=0x58, false) => scan,
        _ => return None,
    })
}

const ENTER: u32 = 28;
const LEFT_SHIFT: u32 = 42;
const RIGHT_SHIFT: u32 = 54;
const ALTS: [u32; 2] = [56, 100];

impl Input {
    /// Notes a key's change; true when it asks for the window or the whole screen in turn (Alt+Enter).
    fn key(&mut self, place: u32, down: bool) -> bool {
        if !down {
            self.keys.retain(|&key| key != place);
            return false;
        }
        if self.keys.contains(&place) {
            return false;
        }
        self.keys.push(place);
        place == ENTER && self.keys.iter().any(|key| ALTS.contains(key))
    }

    /// Forgets what was held: what changes while another window has the keyboard is not told.
    fn let_go(&mut self) {
        self.keys.clear();
        self.buttons = [false; 3];
        self.side = [false; 2];
        self.moved = (0, 0);
        self.place = None;
    }

    /// `screen` gives the size of the main screen, or of all of them together.
    fn raw(&mut self, mouse: &RawMouse, screen: impl FnOnce(bool) -> [i32; 2]) {
        const PLACE: u16 = 1;
        const ALL_SCREENS: u16 = 2;
        let (dx, dy) = if mouse.flags & PLACE == 0 {
            (mouse.x, mouse.y)
        } else {
            // In 65536ths of the screen: a remote desktop's mouse, or a virtual machine's.
            let [width, height] = screen(mouse.flags & ALL_SCREENS != 0);
            let at = |part: i32, whole: i32| (i64::from(part) * i64::from(whole) / 65536) as i32;
            let now = (at(mouse.x, width), at(mouse.y, height));
            let before = self.place.replace(now).unwrap_or(now);
            (now.0 - before.0, now.1 - before.1)
        };
        if self.hold == Hold::Locked {
            self.moved.0 = self.moved.0.saturating_add(dx);
            self.moved.1 = self.moved.1.saturating_add(dy);
        }
    }

    fn take_wheel(&mut self) -> i32 {
        const NOTCH: i32 = 120;
        let notches = self.wheel / NOTCH;
        self.wheel %= NOTCH;
        notches
    }

    /// Keeps the pointer where `hold` says, which Windows forgets whenever the window moves.
    fn keep(&mut self, window: usize) {
        let held = FOCUSED.load(Ordering::Acquire) && !self.framed;
        let client = held.then(|| client_on_screen(window)).flatten();
        let rect = client.and_then(|client| match self.landing {
            Some(at) => bounds(Hold::Locked, client, at),
            None => bounds(self.hold, client, cursor()),
        });
        // SAFETY: a valid rectangle, or none to let the pointer go.
        unsafe {
            if let Some(rect) = rect {
                self.clipped |= ClipCursor(&rect) != 0;
            } else if std::mem::take(&mut self.clipped) {
                ClipCursor(ptr::null());
            }
        }
    }
}

/// The client area's place on the screen.
fn client_on_screen(window: usize) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: a valid out-pointer.
    if unsafe { client_rect(window, &mut rect) } == 0 {
        return None;
    }
    let [left, top] = to_screen(window, [0, 0], "ClientToScreen")?;
    Some(RECT { left, top, right: left + rect.right, bottom: top + rect.bottom })
}

fn cursor() -> [i32; 2] {
    let mut at = [0; 2];
    // SAFETY: a valid out-pointer.
    unsafe { GetCursorPos(&mut at) };
    at
}

fn within(rect: &RECT, [x, y]: [i32; 2]) -> bool {
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// What the pointer, now `at`, is kept to: the client area, or one point of it (its middle when the
/// pointer is elsewhere).
fn bounds(hold: Hold, client: RECT, at: [i32; 2]) -> Option<RECT> {
    if client.left >= client.right || client.top >= client.bottom {
        return None;
    }
    match hold {
        Hold::Free => None,
        Hold::Confined => Some(client),
        Hold::Locked => {
            let middle = [(client.left + client.right) / 2, (client.top + client.bottom) / 2];
            let [x, y] = if within(&client, at) { at } else { middle };
            Some(RECT { left: x, top: y, right: x + 1, bottom: y + 1 })
        }
    }
}

fn hold(now: Hold, hidden: bool) {
    let Some(window) = title_handle() else { return };
    let landing = with_input(|input| {
        let locked = std::mem::replace(&mut input.hold, now) == Hold::Locked;
        input.hidden = hidden;
        input.moved = (0, 0);
        let hint = if now == Hold::Locked { None } else { input.hint.take() };
        input.landing = hint.filter(|_| locked && focused()).and_then(|at| to_screen(window, at, "SetCursorPos"));
        input.keep(window);
        if let Some([x, y]) = input.landing {
            // SAFETY: numbers.
            unsafe { SetCursorPos(x, y) };
        }
        input.landing.is_some()
    });
    if landing {
        tell(window, LANDED, 0);
    }
    tell(window, CURSOR, 0);
}

/// Shows the arrow over the window, or nothing: Windows takes it from the window's thread alone.
fn draw_cursor() {
    const ARROW: usize = 32512;
    let hidden = with_input(|input| input.hidden);
    // SAFETY: a cursor of Windows' own, or none.
    unsafe { SetCursor(if hidden { 0 } else { LoadCursorW(ptr::null_mut(), ARROW) }) };
}

/// Lets the display sleep only while another window has the keyboard.
fn keep_display_on(on: bool) {
    const FROM_NOW_ON: u32 = 0x8000_0000;
    const SYSTEM: u32 = 1;
    const DISPLAY: u32 = 2;
    // SAFETY: flags Windows defines, for this thread, which lives as long as the window.
    unsafe { SetThreadExecutionState(FROM_NOW_ON | if on { SYSTEM | DISPLAY } else { 0 }) };
}

fn button(window: usize, down: bool, which: impl FnOnce(&mut Input) -> &mut bool) {
    let held = with_input(|input| {
        *which(input) = down;
        if std::mem::take(&mut input.framed) {
            input.keep(window);
        }
        input.buttons.contains(&true) || input.side.contains(&true)
    });
    // SAFETY: this thread's own window, told of a button let go outside it too.
    unsafe {
        if held {
            SetCapture(window);
        } else {
            ReleaseCapture();
        }
    }
}

fn raw_mouse(lparam: isize) {
    const INPUT_DATA: u32 = 0x1000_0003;
    const HEADER: u32 = 24;
    const MAIN_SCREEN: [i32; 2] = [0, 1];
    const ALL_SCREENS: [i32; 2] = [78, 79];
    let mut mouse = RawMouse::default();
    let mut size = size_of::<RawMouse>() as u32;
    // SAFETY: a buffer of the size given; only mice are registered.
    let read = unsafe { GetRawInputData(lparam, INPUT_DATA, &mut mouse, &mut size, HEADER) };
    if read == u32::MAX || mouse.kind != 0 {
        return;
    }
    with_input(|input| {
        input.raw(&mouse, |all| {
            // SAFETY: reads a number.
            (if all { ALL_SCREENS } else { MAIN_SCREEN }).map(|which| unsafe { GetSystemMetrics(which) })
        });
    });
}

unsafe extern "system" fn procedure(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    const MOVE: u32 = 0x03;
    const SIZE: u32 = 0x05;
    const SET_FOCUS: u32 = 0x07;
    const KILL_FOCUS: u32 = 0x08;
    const CLOSE: u32 = 0x10;
    const SET_CURSOR: u32 = 0x20;
    const MOUSE_ACTIVATE: u32 = 0x21;
    const FRAME_PRESSED: u32 = 0xA1;
    const RAW_INPUT: u32 = 0xFF;
    const KEY_DOWN: u32 = 0x100;
    const KEY_UP: u32 = 0x101;
    const ALT_KEY_DOWN: u32 = 0x104;
    const ALT_KEY_UP: u32 = 0x105;
    const SYSTEM_COMMAND: u32 = 0x112;
    const LEFT_DOWN: u32 = 0x201;
    const LEFT_UP: u32 = 0x202;
    const RIGHT_DOWN: u32 = 0x204;
    const RIGHT_UP: u32 = 0x205;
    const MIDDLE_DOWN: u32 = 0x207;
    const MIDDLE_UP: u32 = 0x208;
    const WHEEL: u32 = 0x20A;
    const SIDE_DOWN: u32 = 0x20B;
    const SIDE_UP: u32 = 0x20C;
    const MOVING: u32 = 0x231;
    const MOVED: u32 = 0x232;
    const DPI_CHANGED: u32 = 0x2E0;

    const MINIMIZED: usize = 1;
    const CLIENT_AREA: i32 = 1;
    const F4: usize = 0x73;
    const KEY_MENU: usize = 0xF100;
    const SCREEN_SAVER: usize = 0xF140;
    const MONITOR_POWER: usize = 0xF170;
    const AS_IT_IS: i32 = 5;
    /// `SWP_NOZORDER | SWP_NOACTIVATE`.
    const STILL: u32 = 0x14;

    // SAFETY: the message as it came.
    let default = || unsafe { default_procedure(window, message, wparam, lparam) };
    match message {
        SIZE | MOVE => {
            let (width, height) = (lparam as u64 & 0xFFFF, lparam as u64 >> 16 & 0xFFFF);
            // A minimized window may say it is not, but has no height.
            if message == SIZE && wparam != MINIMIZED && width * height != 0 {
                CLIENT.store(width << 32 | height, Ordering::Release);
            }
            with_input(|input| input.keep(window));
            0
        }
        SET_FOCUS | KILL_FOCUS => {
            let focused = message == SET_FOCUS;
            with_input(|input| {
                input.let_go();
                input.framed &= focused;
                FOCUSED.store(focused, Ordering::Release);
                input.keep(window);
            });
            keep_display_on(focused);
            0
        }
        CLOSE => {
            crate::psm::end_title("window closed");
            0
        }
        SET_CURSOR if halves(lparam as usize)[0] == CLIENT_AREA => {
            draw_cursor();
            1
        }
        CURSOR => {
            let at = cursor();
            // SAFETY: a point of the screen.
            let over = unsafe { WindowFromPoint(Point { x: at[0], y: at[1] }) } == window;
            if over && client_on_screen(window).is_some_and(|client| within(&client, at)) {
                draw_cursor();
            }
            0
        }
        // The click that brings the keyboard here may be on the frame, which then needs the pointer.
        MOUSE_ACTIVATE => {
            with_input(|input| input.framed = halves(lparam as usize)[0] != CLIENT_AREA);
            default()
        }
        FRAME_PRESSED => {
            // Returns once the button is let go.
            let result = default();
            with_input(|input| {
                input.framed = false;
                input.keep(window);
            });
            result
        }
        MOVING | MOVED => {
            with_input(|input| {
                input.framed = message == MOVING;
                input.keep(window);
            });
            0
        }
        RAW_INPUT => {
            raw_mouse(lparam);
            default()
        }
        KEY_DOWN | ALT_KEY_DOWN => {
            let place = key_place(wparam, lparam);
            if place.is_some_and(|place| with_input(|input| input.key(place, true))) {
                let fullscreen = change_mode(&FULLSCREEN, ModeChange::Toggle, |fullscreen| {
                    set_fullscreen(Some(window), fullscreen);
                });
                tracing::info!(?fullscreen, "native Win32 window toggled fullscreen");
            }
            // Alt+F4 closes; Alt alone would open a menu that is not there, and keep the keys.
            if message == ALT_KEY_DOWN && wparam == F4 { default() } else { 0 }
        }
        KEY_UP | ALT_KEY_UP => {
            const SHIFT: usize = 0x10;
            const SHIFTS: [(u32, i32); 2] = [(LEFT_SHIFT, 0xA0), (RIGHT_SHIFT, 0xA1)];
            if let Some(place) = key_place(wparam, lparam) {
                with_input(|input| input.key(place, false));
            }
            if wparam == SHIFT {
                // Of two held, Windows tells only of the last one let go.
                for (place, vk) in SHIFTS {
                    // SAFETY: any key may be asked about.
                    if unsafe { GetAsyncKeyState(vk) } >= 0 {
                        with_input(|input| input.key(place, false));
                    }
                }
            }
            0
        }
        SYSTEM_COMMAND => match wparam & 0xFFF0 {
            KEY_MENU => 0,
            SCREEN_SAVER | MONITOR_POWER if focused() => 0,
            _ => default(),
        },
        LEFT_DOWN | LEFT_UP => {
            button(window, message == LEFT_DOWN, |input| &mut input.buttons[0]);
            0
        }
        RIGHT_DOWN | RIGHT_UP => {
            button(window, message == RIGHT_DOWN, |input| &mut input.buttons[1]);
            0
        }
        MIDDLE_DOWN | MIDDLE_UP => {
            button(window, message == MIDDLE_DOWN, |input| &mut input.buttons[2]);
            0
        }
        SIDE_DOWN | SIDE_UP => {
            let forward = halves(wparam)[1] == 2;
            button(window, message == SIDE_DOWN, |input| &mut input.side[usize::from(forward)]);
            1
        }
        WHEEL => {
            with_input(|input| input.wheel = input.wheel.saturating_add(halves(wparam)[1]));
            0
        }
        DPI_CHANGED => {
            if BEFORE.get().is_none() {
                // SAFETY: Windows gives the rectangle the window should have now.
                unsafe {
                    let to = *(lparam as *const RECT);
                    place(window, 0, to.left, to.top, to.right - to.left, to.bottom - to.top, STILL);
                }
            }
            0
        }
        LANDED => {
            // Motion from before the pointer was put there would still take it back: at 1000 reports a second
            // it did one time in three, and none held for 2 ms.
            std::thread::sleep(Duration::from_millis(4));
            with_input(|input| {
                input.landing = None;
                input.keep(window);
            });
            0
        }
        SHOW => {
            // SAFETY: this thread's own window.
            unsafe {
                show_window(window, AS_IT_IS);
                SetForegroundWindow(window);
            }
            0
        }
        FULLSCREEN_MODE => {
            go_fullscreen(window, wparam != 0);
            0
        }
        _ => default(),
    }
}

pub fn title_window() -> Option<NativeWindow> {
    let window = title_handle()? as *mut c_void;
    // SAFETY: the program's own handle.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    Some(NativeWindow::Win32 { instance, window })
}

pub fn client_size() -> Option<(u32, u32)> {
    let packed = CLIENT.load(Ordering::Acquire);
    let (width, height) = ((packed >> 32) as u32, packed as u32);
    (width > 0 && height > 0).then_some((width, height))
}

pub fn size(_window: WindowHandle) -> Option<(i32, i32)> {
    client_size().map(|(width, height)| (width as i32, height as i32))
}

pub fn size_line() -> Option<String> {
    let line = |size: Option<(u32, u32)>| size.map_or_else(|| "none".to_string(), |(w, h)| format!("{w}x{h}"));
    Some(format!("client={} screen={}", line(client_size()), line(screen_size())))
}

/// Where a point of the title window's client area is on the screen.
pub fn to_screen(window: WindowHandle, mut point: [i32; 2], _call: &'static str) -> Option<[i32; 2]> {
    // SAFETY: a valid point.
    (unsafe { from_client(window, &mut point) } != 0).then_some(point)
}

/// Whether the title's window has the keyboard.
pub fn focused() -> bool {
    FOCUSED.load(Ordering::Acquire)
}

/// Windows' own windows are neither Wayland's nor X11's.
pub fn connected_to_wayland() -> Option<bool> {
    None
}

/// There is always a desktop to open a window on.
pub fn connect_display() -> Result<(), String> {
    Ok(())
}

/// Whether asking for the focus, the pointer or the keys waits for an answer: here they are known.
pub fn queries_block() -> bool {
    false
}

/// The keys held, the injected ones left out.
pub fn keys_held() -> Vec<u8> {
    with_input(|input| crate::keys::held_evdev(input.keys.iter().copied()))
}

pub fn key_held(vk: u8) -> bool {
    with_input(|input| input.keys.iter().any(|&key| crate::keys::virtual_key_evdev(key) == Some(vk)))
}

pub fn pointer() -> Option<Pointer> {
    let window = title_handle()?;
    let (width, height) = size(window)?;
    let mut at = cursor();
    // SAFETY: a valid point.
    let same_screen = unsafe { to_client(window, &mut at) } != 0;
    let (buttons, side) = with_input(|input| (input.buttons, input.side));
    Some(Pointer { x: at[0], y: at[1], width, height, buttons, side, same_screen })
}

pub fn take_wheel() -> i32 {
    with_input(Input::take_wheel)
}

pub fn take_pointer_delta() -> Option<(i32, i32)> {
    title_handle()?;
    Some(with_input(|input| std::mem::take(&mut input.moved)))
}

/// What [`take_pointer_delta`] would take, left where it is.
pub(crate) fn pending_pointer_delta() -> Option<[f64; 2]> {
    title_handle()?;
    Some(with_input(|input| [f64::from(input.moved.0), f64::from(input.moved.1)]))
}

pub fn warp_pointer(x: i32, y: i32) -> Option<(i32, i32)> {
    let window = title_handle().filter(|_| focused())?;
    let [x, y] = to_screen(window, [x, y], "SetCursorPos")?;
    // SAFETY: numbers.
    unsafe { SetCursorPos(x, y) };
    pointer().map(|p| (p.x, p.y))
}

/// Where the locked pointer appears once let go, in the client area.
pub fn set_cursor_position_hint(x: f64, y: f64) -> bool {
    with_input(|input| input.hint = Some([x as i32, y as i32]));
    title_handle().is_some()
}

pub fn hide_cursor(hidden: bool) {
    with_input(|input| input.hidden = hidden);
    if let Some(window) = title_handle() {
        tell(window, CURSOR, 0);
    }
}

/// Hides the pointer and keeps it to one point, or lets it go.
pub fn set_pointer_locked(locked: bool) {
    hold(if locked { Hold::Locked } else { Hold::Free }, locked);
}

pub fn set_pointer_confined(confined: bool) -> bool {
    hold(if confined { Hold::Confined } else { Hold::Free }, false);
    title_handle().is_some()
}

/// Where the keys of a US keyboard are: the scan codes of A to Z.
const LETTERS: [u8; 26] = [
    0x1e, 0x30, 0x2e, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
    0x10, 0x13, 0x1f, 0x14, 0x16, 0x2f, 0x11, 0x2d, 0x15, 0x2c,
];

/// The character at the place `vk` has on a US keyboard, in the layout in use.
fn character(vk: u8, shift: bool) -> Option<char> {
    typed(vk, shift, false, false)?.chars().next()
}

/// What `vk` types with these keys held (Ctrl with Alt is AltGr), in the layout in use.
pub(super) fn key_text(vk: u8, shift: bool, ctrl: bool, alt: bool) -> Option<String> {
    typed(vk, shift, ctrl, alt)
}

fn typed(vk: u8, shift: bool, ctrl: bool, alt: bool) -> Option<String> {
    const CONTROL: usize = 0x11;
    const MENU: usize = 0x12;
    const SCAN_OF_KEY: u32 = 0;
    const KEY_OF_SCAN: u32 = 1;
    const SHIFT: usize = 0x10;
    /// Leaves a dead key typed before where it is.
    const KEEP: u32 = 4;
    let mut held = [0; 256];
    for (key, down) in [(SHIFT, shift), (CONTROL, ctrl), (MENU, alt)] {
        held[key] = if down { 0x80 } else { 0 };
    }
    let mut out = [0; 8];
    // SAFETY: the 256 keys' states and a buffer of the length given.
    let len = unsafe {
        let (key, scan) = match vk.checked_sub(b'A').and_then(|at| LETTERS.get(usize::from(at))) {
            Some(&scan) => (map_key(scan.into(), KEY_OF_SCAN), scan.into()),
            None => (vk.into(), map_key(vk.into(), SCAN_OF_KEY)),
        };
        to_unicode(key, scan, held.as_ptr(), out.as_mut_ptr(), out.len() as i32, KEEP)
    };
    let typed = usize::try_from(len).ok().and_then(|len| out.get(..len))?;
    let text: String = char::decode_utf16(typed.iter().copied()).map_while(Result::ok).filter(|c| !c.is_control()).collect();
    (!text.is_empty()).then_some(text)
}

/// What `vk` types with Shift held or not; 0 for nothing.
pub fn layout_character(vk: u8, shift: bool) -> Option<u32> {
    Some(character(vk, shift).map_or(0, u32::from))
}

/// A window never shown, not the title's, for `f` to ask a Vulkan surface of it what it offers.
pub fn with_probe_surface<R>(f: impl FnOnce(NativeWindow) -> R) -> Option<R> {
    struct Window(usize);
    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: made below by this thread, which alone may end it.
            unsafe { destroy_window(self.0) };
        }
    }
    const SIDE: i32 = 64;
    let class = wide("Static");
    // SAFETY: the program's own handle, and a class Windows itself registers.
    let (instance, window) = unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let null = ptr::null_mut();
        (instance, create_window(0, class.as_ptr(), ptr::null(), BORDERLESS, 0, 0, SIDE, SIDE, 0, 0, instance, null))
    };
    if window == 0 {
        let error = std::io::Error::last_os_error();
        tracing::warn!(%error, "no probe surface");
        return None;
    }
    let window = Window(window);
    Some(f(NativeWindow::Win32 { instance, window: window.0 as *mut c_void }))
}

/// The luminances of each display, with its name.
pub fn display_luminances() -> Result<Vec<(crate::luminance::Luminance, String)>, String> {
    display::luminances()
}

pub fn screen_size() -> Option<(u32, u32)> {
    const WIDTH: i32 = 0;
    const HEIGHT: i32 = 1;
    see_pixels();
    // SAFETY: reads two numbers.
    let (width, height) = unsafe { (GetSystemMetrics(WIDTH), GetSystemMetrics(HEIGHT)) };
    (width > 0 && height > 0).then_some((width as u32, height as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[link(name = "user32", kind = "raw-dylib")]
    unsafe extern "system" {
        #[link_name = "GetForegroundWindow"]
        fn in_front() -> usize;
        #[link_name = "GetClipCursor"]
        fn clipped_to(rect: *mut RECT) -> i32;
        #[link_name = "IsIconic"]
        fn is_minimized(window: usize) -> i32;
        #[link_name = "GetWindowRect"]
        fn window_rect(window: usize, rect: *mut RECT) -> i32;
        #[link_name = "SendMessageW"]
        fn send(window: usize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn mouse_event(flags: u32, dx: i32, dy: i32, data: u32, extra: usize);
        fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
    }

    fn until(what: &str, met: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !met() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn message(scan: isize, prefixed: bool) -> isize {
        1 | scan << 16 | isize::from(prefixed) << 24
    }

    #[test]
    fn keys_type_what_the_layout_in_use_says_and_the_screen_has_a_size() {
        let letters = (b'A'..=b'Z').filter_map(key_letter).collect::<std::collections::BTreeSet<_>>();
        assert!(letters.len() >= 20, "a Latin layout: {letters:?}");
        let key = (b'A'..=b'Z').find(|&vk| key_letter(vk).is_some()).unwrap();
        let typed = [false, true].map(|shift| key_text(key, shift, false, false).unwrap());
        assert_eq!(typed[0].to_ascii_uppercase(), typed[1]);
        assert_eq!(key_text(0x20, false, false, false).as_deref(), Some(" "));
        assert_eq!(key_text(0x10, false, false, false), None, "Shift types nothing");
        assert!(screen_size().is_some());
    }

    #[test]
    fn a_probe_window_lives_while_it_is_asked() {
        let size = with_probe_surface(|NativeWindow::Win32 { window, .. }| {
            let mut rect = RECT::default();
            // SAFETY: a valid out-pointer.
            assert_ne!(unsafe { client_rect(window as usize, &mut rect) }, 0);
            (window as usize, rect.right)
        });
        let (window, width) = size.unwrap();
        assert_eq!(width, 64);
        // SAFETY: as above.
        assert_eq!(unsafe { client_rect(window, &mut RECT::default()) }, 0, "gone");
    }

    #[test]
    fn keys_are_known_by_their_place() {
        let vk = |scan, prefixed| key_place(0, message(scan, prefixed)).and_then(crate::keys::virtual_key_evdev);
        for (scan, prefixed, key) in [
            (0x10, false, b'Q'),
            (0x01, false, 0x1B),
            (0x1C, false, 0x0D),
            (0x36, false, 0xA1),
            (0x1D, true, 0xA3),
            (0x38, true, 0xA5),
            (0x47, false, 0x67),
            (0x47, true, 0x24),
            (0x48, true, 0x26),
            (0x49, true, 0x21),
            (0x4B, true, 0x25),
            (0x4D, true, 0x27),
            (0x4F, true, 0x23),
            (0x50, true, 0x28),
            (0x51, true, 0x22),
            (0x52, true, 0x2D),
            (0x53, true, 0x2E),
            (0x5B, true, 0x5B),
            (0x5D, true, 0x5D),
            (0x45, false, 0x13),
            (0x45, true, 0x90),
            (0x58, false, 0x7B),
        ] {
            assert_eq!(vk(scan, prefixed), Some(key), "{scan:#x} {prefixed}");
        }
        assert_eq!(key_place(0x26, message(0, false)), Some(103), "a key pressed by its meaning alone");
        assert_eq!(key_place(0xFF, message(0, false)), None);
    }

    #[test]
    fn alt_enter_asks_once_for_each_press() {
        let mut input = UNTOUCHED;
        assert!(!input.key(ENTER, true));
        input.key(ENTER, false);
        assert!(!input.key(ALTS[1], true));
        assert!(input.key(ENTER, true));
        assert!(!input.key(ENTER, true), "held down");
        input.key(ENTER, false);
        assert!(input.key(ENTER, true));
    }

    #[test]
    fn the_mouse_moves_the_camera_only_while_locked_whatever_it_reports() {
        let mut input = UNTOUCHED;
        let moved = RawMouse { x: 3, y: -2, ..RawMouse::default() };
        let placed = |x, y| RawMouse { flags: 1, x, y, ..RawMouse::default() };
        let screen = |_| [1000, 500];
        input.raw(&moved, screen);
        assert_eq!(input.moved, (0, 0));
        input.hold = Hold::Locked;
        input.raw(&moved, screen);
        input.raw(&moved, screen);
        assert_eq!(std::mem::take(&mut input.moved), (6, -4));
        input.raw(&placed(32768, 32768), screen);
        assert_eq!(input.moved, (0, 0), "nothing to move from");
        input.raw(&placed(65536 * 6 / 10, 32768), screen);
        assert_eq!(input.moved, (99, 0));
    }

    #[test]
    fn a_fine_wheel_adds_up_to_notches() {
        let mut input = UNTOUCHED;
        input.wheel = 100;
        assert_eq!(input.take_wheel(), 0);
        input.wheel += 50;
        assert_eq!(input.take_wheel(), 1);
        input.wheel -= 150;
        assert_eq!([input.take_wheel(), input.take_wheel()], [-1, 0]);
    }

    #[test]
    fn a_locked_pointer_stays_where_it_is_in_the_window_or_goes_to_its_middle() {
        let client = RECT { left: 100, top: 100, right: 300, bottom: 200 };
        let point = |x, y| Some(RECT { left: x, top: y, right: x + 1, bottom: y + 1 });
        assert_eq!(bounds(Hold::Free, client, [150, 150]), None);
        assert_eq!(bounds(Hold::Confined, client, [0, 0]), Some(client));
        assert_eq!(bounds(Hold::Locked, client, [110, 199]), point(110, 199));
        assert_eq!(bounds(Hold::Locked, client, [300, 150]), point(200, 150));
        assert_eq!(bounds(Hold::Locked, RECT::default(), [0, 0]), None);
    }

    #[test]
    fn a_monitor_is_named_with_or_without_its_prefix() {
        assert!(names("display1", r"\\.\DISPLAY1"));
        assert!(names(r"\\.\DISPLAY2", r"\\.\DISPLAY2"));
        assert!(!names("DISPLAY1", r"\\.\DISPLAY10"));
        let all = monitors("test").unwrap();
        assert_eq!(all.iter().filter(|m| m.primary).count(), 1);
        assert!(all.iter().all(|m| m.width > 0 && m.work.right <= m.x + m.width && !m.device.is_empty()));
    }

    /// Never shown: what it is told is sent to it by hand.
    #[test]
    fn the_window_keeps_its_shape_covers_a_monitor_and_comes_back() {
        const KEY_DOWN: u32 = 0x100;
        const KEY_UP: u32 = 0x101;
        const WHEEL: u32 = 0x20A;
        const W: isize = 0x11;
        let (window, _, _, (w, h)) = create(640, 360, false).unwrap();
        assert_eq!((w, h), (640, 360));
        assert_eq!(client_size(), Some((640, 360)));

        let main = all_monitors().into_iter().find(|m| m.primary).unwrap();
        set_fullscreen(Some(window), true);
        until("it covers the monitor", || size(window) == Some((main.width, main.height)));
        assert_eq!(to_screen(window, [0, 0], "test"), Some([main.x, main.y]));
        set_fullscreen(Some(window), false);
        until("it comes back", || size(window) == Some((640, 360)));
        // SAFETY: the window made above.
        unsafe {
            assert_eq!(is_visible(window), 0, "still not shown");
            post(window, KEY_DOWN, b'W'.into(), message(W, false));
            until("W is down", || key_held(b'W'));
            assert_eq!(keys_held(), [b'W']);
            post(window, KEY_UP, b'W'.into(), message(W, false));
            until("W is up", || !key_held(b'W'));
            post(window, WHEEL, (-240i16 as u16 as usize) << 16, 0);
        }
        let mut turned = 0;
        let end = Instant::now() + Duration::from_secs(5);
        while turned == 0 && Instant::now() < end {
            turned = take_wheel();
        }
        assert_eq!(turned, -2);
    }

    /// Takes the keyboard and the mouse for a second or two; the mouse must be left alone meanwhile.
    #[test]
    #[ignore = "shows a window and moves the mouse"]
    fn the_shown_window_holds_the_mouse_and_lets_it_go() {
        const MOVE: u32 = 1;
        const LET_GO: u32 = 2;
        const RESTORE: i32 = 9;
        const MINIMIZE: i32 = 6;
        const ALT: u8 = 0x12;
        const ENTER: u8 = 0x0D;
        let clip = || {
            let mut rect = RECT::default();
            // SAFETY: a valid out-pointer.
            unsafe { clipped_to(&mut rect) };
            [rect.right - rect.left, rect.bottom - rect.top]
        };
        let procedure = [[0x48, 0xFF, 0x25, 1, 0, 0, 0, 0], (DefWindowProcA as *const () as usize).to_le_bytes()];
        let name = c"TestTitle";
        let class = WNDCLASSEXA {
            cbSize: size_of::<WNDCLASSEXA>() as u32,
            style: 0,
            lpfnWndProc: procedure.as_ptr() as usize,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: 0,
            hIcon: 0,
            hCursor: 0,
            hbrBackground: 0,
            lpszMenuName: ptr::null(),
            lpszClassName: name.as_ptr(),
            hIconSm: 0,
        };
        // SAFETY: a title's class, whose procedure jumps to `DefWindowProcA`, and its window.
        let title = unsafe {
            assert_ne!(RegisterClassExA(&class), 0);
            CreateWindowExA(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 800, 450, 0, 0, 0, ptr::null())
        };
        assert_ne!(title, 0);
        let window = title_handle().unwrap();
        ShowWindow(title, 5);
        until("it has the keyboard", focused);
        // SAFETY: input sent to the window, which has the keyboard, and numbers read.
        unsafe {
            assert_eq!(in_front(), window);
            let free = clip();
            let client = client_on_screen(window).unwrap();
            until("the pointer is over it", || {
                SetCursorPos(client.left + 50, client.top + 60);
                pointer().is_some_and(|p| (p.x, p.y, p.width, p.height) == (50, 60, 800, 450))
            });

            set_pointer_locked(true);
            assert_eq!(clip(), [1, 1]);
            mouse_event(MOVE, 40, -30, 0, 0);
            until("the motion is told", || with_input(|input| input.moved != (0, 0)));
            assert_eq!(take_pointer_delta(), Some((40, -30)));
            assert_eq!(pointer().map(|p| (p.x, p.y)), Some((50, 60)));
            assert!(set_cursor_position_hint(400.0, 225.0));
            assert!(set_pointer_confined(true));
            assert_eq!(pointer().map(|p| (p.x, p.y)), Some((400, 225)));
            until("it may move in the window", || clip() == [800, 450]);

            // Let go by a hand that is still moving the mouse.
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for step in (0..).map(|i| i % 2 * 2 - 1) {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        mouse_event(MOVE, step, 0, 0, 0);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
                let mut lost = 0;
                for i in 0..60 {
                    let to = 100 + i * 10;
                    set_pointer_locked(true);
                    std::thread::sleep(Duration::from_millis(3));
                    set_cursor_position_hint(to.into(), 200.0);
                    set_pointer_confined(true);
                    until("it may move again", || clip() == [800, 450]);
                    std::thread::sleep(Duration::from_millis(3));
                    lost += i32::from(pointer().is_none_or(|p| (p.x - to).abs() > 9 || p.y != 200));
                }
                stop.store(true, Ordering::Relaxed);
                assert_eq!(lost, 0);
            });
            set_pointer_confined(false);
            assert_eq!(clip(), free);

            keybd_event(b'W', 0x11, 0, 0);
            until("W is down", || key_down(b'W'));
            keybd_event(b'W', 0x11, LET_GO, 0);
            until("W is up", || !key_down(b'W'));

            for whole in [true, false] {
                keybd_event(ALT, 0x38, 0, 0);
                keybd_event(ENTER, 0x1C, 0, 0);
                keybd_event(ENTER, 0x1C, LET_GO, 0);
                keybd_event(ALT, 0x38, LET_GO, 0);
                until("Alt+Enter changes the mode", || fullscreen() == Some(whole));
                until("and the size", || (client_size() != Some((800, 450))) == whole);
            }

            set_pointer_locked(true);
            // Answered once the window is done with changing its mode.
            send(window, 0, 0, 0);
            show_window(window, MINIMIZE);
            until("it lost the keyboard", || !focused());
            assert_ne!(is_minimized(window), 0);
            assert_eq!(clip(), free);
            assert_eq!(client_size(), Some((800, 450)), "a minimized window keeps its size");
            show_window(window, RESTORE);
            SetForegroundWindow(window);
            until("it has the keyboard again", focused);
            until("and the mouse", || clip() == [1, 1]);
            set_pointer_locked(false);
            let mut rect = RECT::default();
            window_rect(window, &mut rect);
            assert!(rect.right - rect.left >= 800);
        }
    }
}
