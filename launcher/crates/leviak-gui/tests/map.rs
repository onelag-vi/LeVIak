//! The Map page: a sign on it is picked, the map moves under the hand and grows under the wheel, and a mark is made and kept.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_core::items::AccessibleRole;
use leviak_gui::slint::platform::{PointerEventButton, WindowEvent};
use leviak_gui::slint::{Color, ComponentHandle, LogicalPosition, ModelRc, VecModel};
use leviak_gui::{App, AppWindow, Ink, Map, MapCard, MapKind, MapPin, MapRow, Offscreen, Page};

struct Window {
    surface: Offscreen,
    ui: AppWindow,
}

impl Window {
    fn new(width: u32, height: u32) -> Self {
        let surface = Offscreen::new(width, height).expect("offscreen window");
        let ui = AppWindow::new().expect("window");
        ui.global::<App>().set_engine(true);
        ui.global::<App>().set_page(Page::Map);
        ui.show().expect("show");
        ui.global::<Ink>().set_motion(false);
        ui.invoke_skip_intro();
        surface.frame();
        surface.frame();
        Self { surface, ui }
    }

    fn map(&self) -> Map<'_> {
        self.ui.global::<Map>()
    }

    fn send(&self, events: impl IntoIterator<Item = WindowEvent>) {
        events.into_iter().for_each(|event| self.ui.window().dispatch_event(event));
        self.surface.frame();
    }

    fn click(&self, (x, y): (f32, f32), button: PointerEventButton) {
        let position = LogicalPosition::new(x, y);
        self.send([WindowEvent::PointerMoved { position }, WindowEvent::PointerPressed { position, button }, WindowEvent::PointerReleased { position, button }]);
    }

    fn turn(&self, label: &str) {
        self.click(common::center_of(&self.ui, AccessibleRole::Checkbox, label), PointerEventButton::Left);
    }

    fn press(&self, label: &str) {
        self.click(common::button_center(&self.ui, label), PointerEventButton::Left);
    }
}

fn list<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn pin(id: i32, own: bool, x: f32, y: f32, name: &str) -> MapPin {
    MapPin { id, own, x, y, icon: "pin".into(), colour: Color::from_rgb_u8(200, 200, 200), name: name.into(), found: false }
}

#[test]
fn the_map_moves_grows_and_gives_what_is_picked() {
    let window = Window::new(800, 600);
    for (width, height) in [(1100, 700), (1746, 982)] {
        window.surface.resize(width, height);
        window.surface.frame();
        window.surface.frame();
        let map = window.map();
        // The page tells how much room the map has.
        let (wide, high) = (map.get_width(), map.get_height());
        assert!(wide > width as f32 * 0.75 && wide < width as f32 && high > height as f32 * 0.7, "{wide}x{high} in {width}x{height}");
        (map.set_x(0.0), map.set_y(0.0), map.set_scale(0.5));
        map.set_pins(list(vec![pin(7, false, 300.0, 100.0, "Corner Arms"), pin(3, true, 300.0, -100.0, "My boat")]));
        window.surface.frame();

        let picked = Rc::new(RefCell::new(Vec::new()));
        let kept = picked.clone();
        map.on_pick_pin(move |id, own| kept.borrow_mut().push((id, own)));
        window.press("Corner Arms");
        window.press("My boat");
        assert_eq!(*picked.borrow(), [(7, false), (3, true)]);
        // North is up, and a metre takes half a point, less to the north where the land is seen from the south. The point of a pin is at its place,
        // and the pin of a mark is larger.
        let (shop, boat) = (common::button_center(&window.ui, "Corner Arms"), common::button_center(&window.ui, "My boat"));
        let depth = map.get_depth();
        assert!(depth < 0.8);
        assert!((boat.1 - shop.1 - 100.0 * depth + 3.1).abs() <= 1.0 && (boat.0 - shop.0).abs() <= 1.0, "{shop:?} {boat:?}");

        // A drag takes the land along, and is no click.
        let clicks = Rc::new(RefCell::new(Vec::new()));
        let kept = clicks.clone();
        map.on_picked(move |x, y| kept.borrow_mut().push((x, y)));
        map.set_follows(true);
        let (from, to) = (LogicalPosition::new(shop.0, shop.1 + 220.0), LogicalPosition::new(shop.0 - 40.0, shop.1 + 250.0));
        let button = PointerEventButton::Left;
        window.send([WindowEvent::PointerMoved { position: from }, WindowEvent::PointerPressed { position: from, button }, WindowEvent::PointerMoved { position: to }, WindowEvent::PointerReleased { position: to, button }]);
        assert!((map.get_y() - 60.0 / depth).abs() < 0.01, "{}", map.get_y());
        assert_eq!((map.get_x(), map.get_follows()), (80.0, false));
        assert!(clicks.borrow().is_empty());

        // The wheel keeps what is under the pointer there.
        window.click((to.x, to.y), button);
        window.send([WindowEvent::PointerScrolled { position: to, delta_x: 0.0, delta_y: 120.0 }]);
        assert!(map.get_scale() > 0.6, "{}", map.get_scale());
        window.click((to.x, to.y), button);
        let clicks = clicks.borrow();
        assert_eq!(clicks.len(), 2);
        assert!((clicks[0].0 - clicks[1].0).abs() < 0.1 && (clicks[0].1 - clicks[1].1).abs() < 0.1, "{clicks:?}");
        window.press("Closer");
        window.press("Farther");
        assert!(map.get_scale() > 0.6 && map.get_scale() < 0.8);
    }
}

#[test]
fn a_mark_is_begun_named_and_kept_and_the_card_stays_in_the_frame() {
    let window = Window::new(1100, 700);
    let map = window.map();
    (map.set_x(0.0), map.set_y(0.0), map.set_scale(0.5));
    map.set_signs(list(["pin", "home", "car", "wrench", "flag", "sun", "fish", "heart"].map(Into::into).to_vec()));
    let begun = Rc::new(RefCell::new(None));
    let kept = begun.clone();
    map.on_begin(move |x, y| *kept.borrow_mut() = Some((x, y)));
    window.click((700.0, 400.0), PointerEventButton::Right);
    let (x, y) = begun.borrow().expect("a mark begun");
    let weak = window.ui.as_weak();
    map.on_save_mark(move || {
        let ui = weak.unwrap();
        let map = ui.global::<Map>();
        assert_eq!((map.get_edit_name().as_str(), map.get_edit_sign()), ("Cove", 2));
        map.set_editing(false);
    });
    // Near each corner of the frame, whose size in metres is twice that in points.
    let (wide, high) = (map.get_width(), map.get_height());
    for (x, y) in [(x, y), (-wide, high), (wide, high), (-wide, -high), (wide, -high)] {
        map.set_edit_name("".into());
        map.set_editing(true);
        map.set_card(MapCard { shown: true, own: true, x, y, title: "New mark".into(), detail: "Harbour".into(), ..Default::default() });
        window.surface.frame();
        let (left, top, width, height) = common::button_rects(&window.ui, "Save")[0];
        assert!(left > 40.0 && left + width < 1100.0 && top > 60.0 && top + height < 700.0, "{x} {y}: {left} {top}");
        window.click(common::field_center(&window.ui, "Name"), PointerEventButton::Left);
        for letter in "Cove".chars() {
            let text: leviak_gui::slint::SharedString = letter.into();
            window.send([WindowEvent::KeyPressed { text: text.clone() }, WindowEvent::KeyReleased { text }]);
        }
        window.press("car");
        window.press("Save");
        assert!(!map.get_editing());
    }
}

#[test]
fn the_panel_lists_turns_off_and_chooses() {
    let window = Window::new(1100, 700);
    let map = window.map();
    map.set_has_places(true);
    map.set_rows(list((0..40).map(|id| MapRow { id, icon: "pin".into(), title: format!("Row {id}").into(), detail: "Harbour".into(), value: "350 m".into(), ..Default::default() }).collect()));
    map.set_kinds(list(vec![
        MapKind { id: -1, heading: true, name: "Shops".into(), count: "5".into(), ..Default::default() },
        MapKind { id: 0, name: "Gun stores".into(), icon: "shield".into(), count: "5".into(), ..Default::default() },
    ]));
    window.surface.frame();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let kept = asked.clone();
    map.on_pick_row(move |id| kept.borrow_mut().push(format!("row {id}")));
    let (kept, weak) = (asked.clone(), window.ui.as_weak());
    map.on_shown(move || kept.borrow_mut().push(format!("photos {}", weak.unwrap().global::<Map>().get_show_photos())));
    let kept = asked.clone();
    map.on_kind_set(move |id, on| kept.borrow_mut().push(format!("kind {id} {on}")));
    window.press("Row 1");
    window.turn("Photos");
    window.press("Choose places");
    assert!(map.get_kinds_open());
    window.turn("Gun stores");
    window.turn("Shops");
    window.press("Back");
    assert!(!map.get_kinds_open());
    assert_eq!(*asked.borrow(), ["row 1", "photos false", "kind 0 true", "kind -1 true"]);
    // The panel ends inside the frame, however long its list.
    let (_, top, _, height) = common::button_rects(&window.ui, "Row 1")[0];
    assert!(top + height < 700.0);
    // Without the title running, nothing can be asked of it.
    map.set_card(MapCard { shown: true, title: "Corner Arms".into(), sign: -1, icon: "shield".into(), ..Default::default() });
    window.surface.frame();
    assert!(!common::button_enabled(&window.ui, "Go there"));
    map.set_live(true);
    window.surface.frame();
    assert!(common::button_enabled(&window.ui, "Go there"));
}
