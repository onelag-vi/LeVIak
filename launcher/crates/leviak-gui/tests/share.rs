//! Sharing a result: the window over the page copies its text, saves what its card shows, and closes.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use leviak_gui::slint::platform::{Key, PointerEventButton, WindowEvent};
use leviak_gui::slint::{ComponentHandle, LogicalPosition, ModelRc, SharedString, VecModel};
use leviak_gui::{App, AppWindow, Engine, Ink, Offscreen, Page, PlaySession, SharedFact, SharedResult};

const TEXT: &str = "**LeVIak v1 · my result**\n**41 FPS**";

fn press(ui: &AppWindow, label: &str) {
    let (x, y) = common::button_center(ui, label);
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
}

#[test]
fn the_result_is_copied_saved_and_closed() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    let engine = ui.global::<Engine>();
    ui.global::<App>().set_engine(true);
    ui.global::<App>().set_page(Page::Performance);
    engine.set_community("https://community.example".into());
    engine.set_sessions(ModelRc::new(VecModel::from(vec![PlaySession { when: "Today".into(), fps: "41".into(), ..Default::default() }; 2])));
    ui.show().expect("show");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_play_intro();
    surface.frame();

    let asked = Rc::new(RefCell::new(Vec::new()));
    let weak = ui.as_weak();
    let kept = asked.clone();
    engine.on_share(move |index| {
        kept.borrow_mut().push(index);
        let ui = weak.unwrap();
        let facts = (0..8).map(|at| SharedFact { name: format!("Name {at}").into(), value: "Value".into() }).collect::<Vec<_>>();
        ui.global::<Engine>().set_shared(SharedResult { title: "LeVIak v1".into(), fps: "41".into(), text: TEXT.into(), facts: ModelRc::new(VecModel::from(facts)), ..Default::default() });
        ui.global::<Engine>().set_share_note(SharedString::new());
        ui.global::<Engine>().set_share_open(true);
    });
    let opened = Rc::new(RefCell::new(String::new()));
    let kept = opened.clone();
    engine.on_open(move |place| *kept.borrow_mut() = place.to_string());
    let saved = Rc::new(RefCell::new(None));
    let kept = saved.clone();
    engine.on_save_shared(move |left, top, width, height| *kept.borrow_mut() = Some((left, top, width, height)));

    press(&ui, "Share my result");
    surface.frame();
    assert!(engine.get_share_open());
    press(&ui, "Copy and open Discord");
    assert_eq!(surface.clipboard(), TEXT);
    assert_eq!(*opened.borrow(), "https://community.example");
    assert!(!engine.get_share_note().is_empty());
    press(&ui, "Save picture");
    let (left, top, width, height) = saved.borrow().expect("the card's place");
    assert!(left > 0.0 && top > 0.0 && left + width < 1280.0 && top + height < 800.0, "{left} {top} {width} {height}");
    assert!(width > 700.0 && height > 300.0, "{width} {height}");

    let escape: SharedString = Key::Escape.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: escape.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: escape });
    surface.frame();
    assert!(!engine.get_share_open());

    // The second row's own button.
    let (x, y, width, height) = common::button_rects(&ui, "Share this result")[1];
    let position = LogicalPosition::new(x + width / 2.0, y + height / 2.0);
    let button = PointerEventButton::Left;
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    assert_eq!(*asked.borrow(), [0, 1]);
    surface.frame();
    assert!(engine.get_share_open());

    // A click beside the window closes it too, and one on it does not.
    for (x, open) in [(400.0, true), (60.0, false)] {
        let position = LogicalPosition::new(x, 400.0);
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        surface.frame();
        assert_eq!(engine.get_share_open(), open, "{x}");
    }
}
