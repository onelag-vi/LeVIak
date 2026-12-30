use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Weak};

pub fn minimize<T: ComponentHandle>(ui: Weak<T>) -> impl Fn() {
    move || {
        if let Some(ui) = ui.upgrade() {
            ui.window()
                .with_winit_window(|window| window.set_minimized(true));
        }
    }
}

/// The window, in the display's own units, the launcher is laid out for: on a larger one everything grows with it.
const ROOM: (f32, f32) = (1700.0, 960.0);

/// How many times its everyday size the launcher is drawn in a window of this size, in the display's own units: 1 up to
/// [`ROOM`], then as the window grows, in steps small enough not to be seen and few enough not to draw every letter anew at
/// each pixel of a resize.
pub fn fit(width: f32, height: f32) -> f32 {
    let times = (width / ROOM.0).min(height / ROOM.1).max(1.0);
    (times * 20.0 + 0.001).floor() / 20.0
}

/// Keeps the launcher's drawing in step with its window's size. Called with each event before Slint takes it, so that the
/// new size is laid out at the new scale at once.
pub fn follow_size<T: ComponentHandle + 'static>(ui: &T, event: &slint::winit_030::winit::event::WindowEvent) {
    use slint::winit_030::winit::event::WindowEvent;
    match event {
        WindowEvent::Resized(size) => rescale(ui.window(), size.width, size.height),
        // Slint goes back to the display's own scale with this one; a window that fills the screen may keep its size.
        WindowEvent::ScaleFactorChanged { .. } => {
            let ui = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                let Some(ui) = ui.upgrade() else { return };
                let window = ui.window();
                let size = window.size();
                rescale(window, size.width, size.height);
                let _ = window.dispatch_event_with_result(slint::platform::WindowEvent::Resized { size: size.to_logical(window.scale_factor()) });
            });
        }
        _ => {}
    }
}

fn rescale(window: &slint::Window, width: u32, height: u32) {
    // A minimised window has no size.
    if width == 0 || height == 0 || std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
        return;
    }
    let Some(own) = window.with_winit_window(|window| window.scale_factor() as f32) else { return };
    let scale_factor = own * fit(width as f32 / own, height as f32 / own);
    if (window.scale_factor() - scale_factor).abs() > 0.001 {
        let _ = window.dispatch_event_with_result(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
    }
}

/// The event loop for the launcher's window. Beside that window winit keeps one of its own, unseen, that wakes the
/// loop. Windows counts it as a window of the program and, with the launcher minimised, sends it the requests to close
/// (`taskkill`, for one). Closing it left a launcher without a window that never ended, so a request that reaches it
/// goes to the launcher's window instead.
#[cfg(windows)]
pub fn event_loop() -> slint::winit_030::winit::event_loop::EventLoopBuilder<slint::winit_030::SlintEvent> {
    use slint::winit_030::winit::{event_loop::EventLoop, platform::windows::EventLoopBuilderExtWindows};
    let mut builder = EventLoop::<slint::winit_030::SlintEvent>::with_user_event();
    builder.with_msg_hook(|message| {
        // SAFETY: winit hands its hook the message it just took from the queue, valid until the hook returns.
        let message = unsafe { &*message.cast::<close::Message>() };
        message.kind == close::WM_CLOSE && close::pass_on(message.window)
    });
    builder
}

#[cfg(windows)]
pub mod close {
    use std::ffi::c_void;

    pub type Window = *mut c_void;
    pub const WM_CLOSE: u32 = 0x10;
    /// The class of the window that wakes winit's loop.
    const WAKER: &str = "Winit Thread Event Target";
    const GW_OWNER: u32 = 4;

    /// The start of Win32's `MSG`.
    #[repr(C)]
    pub(super) struct Message {
        pub window: Window,
        pub kind: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread: u32, each: unsafe extern "system" fn(Window, isize) -> i32, with: isize) -> i32;
        fn GetClassNameW(window: Window, name: *mut u16, room: i32) -> i32;
        fn GetWindow(window: Window, which: u32) -> Window;
        fn GetWindowThreadProcessId(window: Window, process: *mut u32) -> u32;
        fn IsWindowVisible(window: Window) -> i32;
        fn PostMessageW(window: Window, message: u32, w: usize, l: isize) -> i32;
    }

    /// Asks `window` to close, as Windows does.
    pub fn ask(window: Window) {
        // SAFETY: posts a message without pointers; a handle that is gone only fails.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    }

    /// The window that wakes the loop, and the visible ones the user has, of the thread that `thread` numbers.
    pub fn windows(thread: u32) -> (Option<Window>, Vec<Window>) {
        unsafe extern "system" fn each(window: Window, found: isize) -> i32 {
            // SAFETY: `found` is the vector below, which outlives the call that lists the windows.
            unsafe { (*(found as *mut Vec<Window>)).push(window) };
            1
        }
        let mut all: Vec<Window> = Vec::new();
        // SAFETY: `each` takes what it is given here, and only while this call runs.
        unsafe { EnumThreadWindows(thread, each, &raw mut all as isize) };
        let waker = all.iter().copied().find(|window| wakes(*window));
        // SAFETY: both only read the state of a window; a handle that is gone reads as zero.
        all.retain(|window| !wakes(*window) && unsafe { IsWindowVisible(*window) != 0 && GetWindow(*window, GW_OWNER).is_null() });
        (waker, all)
    }

    fn wakes(window: Window) -> bool {
        let mut name = [0u16; 64];
        // SAFETY: writes at most the length it is given.
        let long = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..usize::try_from(long).unwrap_or(0)]) == WAKER
    }

    /// Whether the request to close was for the window that wakes the loop; the user's windows have it then.
    pub(super) fn pass_on(window: Window) -> bool {
        if !wakes(window) {
            return false;
        }
        // SAFETY: a null process is allowed, and only the thread's number is read.
        let thread = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
        windows(thread).1.into_iter().for_each(ask);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_launcher_grows_with_a_large_window_and_never_shrinks() {
        // (width, height, times)
        for (width, height, times) in [
            (1100.0, 700.0, 1.0),
            (1360.0, 860.0, 1.0),
            (1700.0, 960.0, 1.0),
            // Wide or tall alone leaves no room to grow.
            (3440.0, 900.0, 1.0),
            (1200.0, 2000.0, 1.0),
            // 3840x2160 at 125 % and at 100 %, and 2560x1440.
            (3072.0, 1728.0, 1.8),
            (3840.0, 2160.0, 2.25),
            (2560.0, 1440.0, 1.5),
        ] {
            assert!((fit(width, height) - times).abs() < 0.001, "{width}x{height}: {}", fit(width, height));
        }
    }

    #[test]
    fn a_grown_window_still_holds_the_smallest_layout() {
        for width in (1100..5200).step_by(37) {
            for height in (700..2900).step_by(41) {
                let times = fit(width as f32, height as f32);
                assert!(width as f32 / times >= 1100.0 && height as f32 / times >= 700.0, "{width}x{height}");
            }
        }
    }
}
