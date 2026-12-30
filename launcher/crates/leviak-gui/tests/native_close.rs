//! Explicit native-window check; never run by the offscreen/default suite.
#![cfg(windows)]
use leviak_gui::{
    AppWindow,
    slint::{self, CloseRequestResponse, ComponentHandle, winit_030::WinitWindowAccessor},
    window::{close, event_loop},
};
use std::{cell::Cell, rc::Rc, time::Duration};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

#[test]
#[ignore = "requires a display"]
fn a_request_to_close_that_reaches_winits_own_window_closes_the_minimised_launcher() {
    use slint::winit_030::winit::platform::windows::EventLoopBuilderExtWindows;
    let mut builder = event_loop();
    builder.with_any_thread(true);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_event_loop_builder(builder)
        .select()
        .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let asked = Rc::new(Cell::new(false));
    let seen = asked.clone();
    ui.window().on_close_requested(move || {
        seen.set(true);
        slint::quit_event_loop().unwrap();
        CloseRequestResponse::HideWindow
    });
    let window = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(500), move || {
        window.unwrap().window().with_winit_window(|window| window.set_minimized(true));
    });
    slint::Timer::single_shot(Duration::from_millis(1000), || {
        // SAFETY: takes nothing and only reads this thread's number.
        let (waker, shown) = close::windows(unsafe { GetCurrentThreadId() });
        assert_eq!(shown.len(), 1);
        close::ask(waker.expect("winit's own window"));
    });
    // Without its own window winit cannot be told to quit, so a timer in the loop would not end a failure.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(8));
        eprintln!("the launcher did not end");
        std::process::exit(1);
    });
    slint::run_event_loop_until_quit().unwrap();
    assert!(asked.get());
}
