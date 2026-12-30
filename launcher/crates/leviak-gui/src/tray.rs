//! The icon beside the clock that stands for the launcher while its window is gone: a click brings the window back.
//! One icon at a time, made and taken away on the window's thread, whose message loop also serves the icon's own window.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

type Handle = *mut c_void;

const WM_NULL: u32 = 0;
const WM_LBUTTONUP: usize = 0x202;
const WM_RBUTTONUP: usize = 0x205;
/// What the icon sends its window: `WM_APP`, the first number Windows leaves to programs.
const TOLD: u32 = 0x8000;
const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
/// The program's icon among its resources (`apps/leviak/build.rs`).
const ICON: usize = 1;
/// `IDI_APPLICATION`, for a program without one.
const PLAIN_ICON: usize = 32512;

/// Win32's `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

/// Win32's `NOTIFYICONDATAW`.
#[repr(C)]
struct Icon {
    size: u32,
    window: Handle,
    id: u32,
    flags: u32,
    message: u32,
    icon: Handle,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    item: [u8; 16],
    balloon: Handle,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        with: *const c_void,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, w: usize, l: isize) -> isize;
    fn DestroyWindow(window: Handle) -> i32;
    fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(what: u32, icon: *const Icon) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

struct Shown {
    window: Handle,
    tip: String,
    /// The message by which the taskbar says it started anew, without any icon.
    taskbar_made: u32,
    clicked: Rc<dyn Fn()>,
}

thread_local! { static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) }; }

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `text` in the room an icon has for it, cut between characters.
fn tip(text: &str) -> [u16; 128] {
    let mut out = [0; 128];
    let mut at = 0;
    for c in text.chars() {
        if at + c.len_utf16() >= out.len() {
            break;
        }
        at += c.encode_utf16(&mut out[at..]).len();
    }
    out
}

fn picture() -> Handle {
    // SAFETY: a resource is named by its number in the place of a text; a missing one reads as null.
    unsafe {
        let own = LoadIconW(GetModuleHandleW(std::ptr::null()), ICON as *const u16);
        if own.is_null() { LoadIconW(std::ptr::null_mut(), PLAIN_ICON as *const u16) } else { own }
    }
}

fn tell(what: u32, window: Handle, text: &str) -> bool {
    let icon = Icon {
        size: size_of::<Icon>() as u32,
        window,
        id: 1,
        flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        message: TOLD,
        icon: picture(),
        tip: tip(text),
        state: 0,
        state_mask: 0,
        info: [0; 256],
        version: 0,
        info_title: [0; 64],
        info_flags: 0,
        item: [0; 16],
        balloon: std::ptr::null_mut(),
    };
    // SAFETY: a whole structure of the size it says, read during the call.
    unsafe { Shell_NotifyIconW(what, &icon) != 0 }
}

unsafe extern "system" fn procedure(window: Handle, message: u32, w: usize, l: isize) -> isize {
    // The borrow ends before the click is answered: the answer takes the icon away.
    let clicked = SHOWN.with(|shown| {
        let shown = shown.borrow();
        let shown = shown.as_ref().filter(|shown| shown.window == window)?;
        if message == TOLD && matches!(l as usize & 0xffff, WM_LBUTTONUP | WM_RBUTTONUP) {
            return Some(shown.clicked.clone());
        }
        if message == shown.taskbar_made && message != WM_NULL {
            tell(NIM_ADD, window, &shown.tip);
        }
        None
    });
    if let Some(clicked) = clicked {
        clicked();
        return 0;
    }
    // SAFETY: what Windows gave this window, passed on.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Puts the icon beside the clock, with `text` over it; `clicked` runs on a click. Whether it is there: without it the
/// window must stay, as nothing else would bring it back.
pub fn show(text: &str, clicked: impl Fn() + 'static) -> bool {
    hide();
    let name = wide("LeVIak tray icon");
    // SAFETY: the texts outlive the calls, and the class is registered once: a second time only fails.
    let window = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        RegisterClassW(&Class {
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: std::ptr::null_mut(),
            cursor: std::ptr::null_mut(),
            background: std::ptr::null_mut(),
            menu: std::ptr::null(),
            name: name.as_ptr(),
        });
        // Never shown, but not a message-only one: those do not hear of a taskbar started anew.
        CreateWindowExW(0, name.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null())
    };
    if window.is_null() {
        return false;
    }
    if !tell(NIM_ADD, window, text) {
        // SAFETY: the window made above, by this thread.
        unsafe { DestroyWindow(window) };
        return false;
    }
    // SAFETY: a text that outlives the call.
    let taskbar_made = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    SHOWN.with(|shown| *shown.borrow_mut() = Some(Shown { window, tip: text.to_owned(), taskbar_made, clicked: Rc::new(clicked) }));
    true
}

/// Takes the icon away, if it is there.
pub fn hide() {
    if let Some(shown) = SHOWN.with(|shown| shown.borrow_mut().take()) {
        tell(NIM_DELETE, shown.window, "");
        // SAFETY: made by `show` on this thread, and taken out of its place just now.
        unsafe { DestroyWindow(shown.window) };
    }
}

pub fn shown() -> bool {
    SHOWN.with(|shown| shown.borrow().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_characters_and_ends_in_zero() {
        assert_eq!(&tip("Jogo")[..5], &[74, 111, 103, 111, 0]);
        let long = tip(&"🐉".repeat(80));
        assert_eq!(String::from_utf16(&long[..126]).unwrap(), "🐉".repeat(63));
        assert_eq!(&long[126..], &[0, 0]);
    }

    #[test]
    fn the_structures_have_the_sizes_windows_expects() {
        assert_eq!((size_of::<Icon>(), size_of::<Class>()), (976, 72));
    }

    #[test]
    fn without_an_icon_hiding_does_nothing() {
        assert!(!shown());
        hide();
        assert!(!shown());
    }
}
