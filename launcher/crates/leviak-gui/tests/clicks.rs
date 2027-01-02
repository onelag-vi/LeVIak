//! One click on a control acts on it, once the launcher shows and while the opening still plays: nothing laid
//! over the window takes the first click for itself (the opening's window-wide key catcher once did, so every
//! control needed two). A click or a key during the opening also ends it.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use leviak_gui::slint::platform::{Key, PointerEventButton, WindowEvent};
use leviak_gui::slint::{ComponentHandle, Image, LogicalPosition, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, StyledText, VecModel};
use leviak_gui::{App, AppWindow, BlockKind, Engine, Ink, KeroseneSettings, Mark, ModEntry, Mods, Offscreen, Page, QuickItem, ReadmeBlock};

fn click(ui: &AppWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
}

#[test]
fn one_click_on_each_tab_opens_its_page_after_the_opening() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    ui.global::<App>().on_navigate(move |page| seen.borrow_mut().push(page));
    ui.show().expect("show");

    // Without motion the opening ends as it starts, as when the launcher has shown itself.
    ui.global::<Ink>().set_motion(false);
    ui.invoke_play_intro();
    surface.frame();

    let tabs = [
        ("Mods", Page::Mods),
        ("Settings", Page::Settings),
        ("Experiments", Page::Experiments),
        ("Benchmarks", Page::Benchmark),
        ("Photos", Page::Photos),
        ("Home", Page::Home),
    ];
    for (label, _) in tabs {
        let (x, y) = common::tab_center(&ui, label);
        click(&ui, x, y);
    }

    let expected: Vec<Page> = tabs.iter().map(|(_, page)| *page).collect();
    assert_eq!(*opened.borrow(), expected, "each tab must open on its first click");
}

#[test]
fn the_menu_stands_whole_beside_the_page_in_every_window() {
    use i_slint_core::items::AccessibleRole;

    let surface = Offscreen::new(1360, 860).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    let app = ui.global::<App>();
    app.set_profile("personal".into());
    app.set_headline("Title folder not found".into());
    app.set_checks_mark(Mark::Problem);
    app.set_play_time("58.3 hours".into());
    app.set_last_played("Yesterday".into());
    app.set_has_last(true);
    app.set_achievements_count("4 / 55".into());
    app.set_photo_count("12".into());
    let own = ui.global::<Engine>();
    own.set_version("0.1".into());
    own.set_version_page("https://example.org/v0.1".into());
    own.set_community("https://example.org/meet".into());
    own.set_newest(true);
    ui.show().expect("show");
    for (engine, labels) in [
        (false, vec!["Home", "Settings", "Mods", "Benchmarks", "Photos", "Experiments"]),
        (true, vec!["Home", "Settings", "Mods", "Performance", "Map", "Photos"]),
    ] {
        ui.global::<App>().set_engine(engine);
        // The window's usual size, and its smallest without and with a notice at its foot.
        for (wide, high, message) in [(1360, 860, ""), (1100, 700, ""), (1100, 700, "Something to tell.")] {
            ui.global::<App>().set_message(message.into());
            surface.resize(wide, high);
            surface.frame();
            let case = format!("engine {engine}, {wide}x{high}, notice {:?}", message);
            let tabs = common::tab_rects(&ui);
            assert_eq!(tabs.iter().map(|tab| tab.0.as_str()).collect::<Vec<_>>(), labels, "{case}");
            for pair in tabs.windows(2) {
                assert!(pair[1].2 >= pair[0].2 + pair[0].4, "{case}: {} lies over {}", pair[1].0, pair[0].0);
            }
            let (_, profile) = common::center_of(&ui, AccessibleRole::Combobox, "Profile personal");
            assert!(tabs[0].2 >= profile + 18.0, "{case}: the first entry lies on the profile at {profile}");
            if !engine {
                continue;
            }
            // The achievements follow the pages, and end over what stands on Home's water.
            let trophies = common::button_rects(&ui, "Achievements")[0];
            let last = tabs.last().unwrap();
            assert!(trophies.1 >= last.2 + last.4, "{case}: the achievements lie over {}", last.0);
            // The version stands under them, clear of both.
            let version = common::button_rects(&ui, "Version 0.1: Up to date")[0];
            let news = common::button_rects(&ui, "What’s new")[0];
            assert!(version.1 >= trophies.1 + trophies.3 && news.1 >= version.1 + version.3, "{case}: the version lies over the menu");
            // Home's last row: the requirements, the files, Discord and the figures, side by side and inside the window.
            let mut row = vec!["Requirements: Title folder not found", "Files and folders", "Discord", "Play time: 58.3 hours", "Last played: Yesterday", "Achievements: 4 / 55"];
            // The photos are left out where the row is short of room: the menu has them too.
            assert_eq!(common::button_rects(&ui, "Photos: 12").len(), usize::from(wide == 1360), "{case}");
            if wide == 1360 {
                row.push("Photos: 12");
            }
            let row: Vec<_> = row.into_iter().map(|label| (label, common::button_rects(&ui, label)[0])).collect();
            // One margin all round: the version's to the left, the figures' to the right, and both to what is under them.
            let margin = ui.global::<Ink>().get_page_padding();
            let figures = row.last().unwrap().1;
            assert_eq!((news.0, version.0), (margin, margin), "{case}");
            assert_eq!(figures.0 + figures.2, wide as f32 - margin, "{case}");
            assert_eq!(news.1 + news.3, row[0].1.1 + row[0].1.3, "{case}: the version and the row beside it end apart");
            if message.is_empty() {
                assert_eq!(news.1 + news.3, high as f32 - margin, "{case}");
            }
            for pair in row.windows(2) {
                let ((left, a), (right, b)) = (pair[0], pair[1]);
                assert!(a.0 + a.2 <= b.0, "{case}: {left} reaches {} over {right} at {}", a.0 + a.2, b.0);
            }
            for (label, (x, y, w, h)) in row {
                assert!(x >= 0.0 && x + w <= wide as f32 && y + h <= high as f32, "{case}: {label} runs out of the window");
            }
        }
    }
}

#[test]
fn the_version_looks_for_a_newer_one_and_tells_what_is_new() {
    let surface = Offscreen::new(1360, 860).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<leviak_gui::Locale>().on_fill(|text, first, _| text.replace("{0}", &first).into());
    ui.global::<App>().set_engine(true);
    let engine = ui.global::<Engine>();
    engine.set_updates(true);
    engine.set_version("0.1".into());
    engine.set_version_page("own".into());
    engine.set_community("meet".into());
    let done = Rc::new(RefCell::new(Vec::new()));
    let seen = done.clone();
    engine.on_look(move || seen.borrow_mut().push("look".to_owned()));
    let seen = done.clone();
    engine.on_open(move |page| seen.borrow_mut().push(page.to_string()));
    ui.show().expect("show");
    surface.frame();
    let press = |label: &str| {
        surface.frame();
        let (x, y) = common::button_center(&ui, label);
        click(&ui, x, y);
    };
    press("Version 0.1: Not checked");
    press("What’s new");
    press("Discord");
    assert_eq!(*done.borrow(), ["look", "own", "meet"]);
    // With a newer one out, it brings the notice of it back and tells of that one.
    done.borrow_mut().clear();
    engine.set_newer("0.2".into());
    engine.set_newer_page("newer".into());
    engine.set_newer_dismissed("0.2".into());
    press("Version 0.1: v0.2 is out");
    assert_eq!(engine.get_newer_dismissed(), "");
    engine.set_newer_dismissed("0.2".into());
    press("What’s new");
    assert_eq!(*done.borrow(), ["newer"]);
}

#[test]
fn a_click_on_a_quality_picks_it() {
    let surface = Offscreen::new(1360, 860).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    let names = ["Low", "Medium", "High", "Ultra", "Epic"];
    let level = QuickItem {
        key: "level".into(),
        title: "Quality".into(),
        options: ModelRc::new(VecModel::from(names.map(SharedString::from).to_vec())),
        current: 3,
    };
    let engine = ui.global::<Engine>();
    engine.set_quick(ModelRc::new(VecModel::from(vec![level])));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let seen = picked.clone();
    engine.on_quick_pick(move |key, index| seen.borrow_mut().push((key.to_string(), index)));
    ui.show().expect("show");
    for (wide, high) in [(1360, 860), (1100, 700)] {
        surface.resize(wide, high);
        surface.frame();
        let play = common::button_rects(&ui, "Play")[0];
        let cards: Vec<_> = names.map(|name| common::button_rects(&ui, &format!("Quality: {name}"))[0]).into();
        for pair in cards.windows(2) {
            assert!(pair[1].0 >= pair[0].0 + pair[0].2, "{wide}x{high}: the cards lie over one another");
        }
        assert!(cards[4].0 + cards[4].2 < play.0, "{wide}x{high}: the cards reach Play");
        assert_eq!((cards[0].1, cards[0].3), (play.1, play.3), "{wide}x{high}: the cards and Play stand in one row");
        assert_eq!(names.map(|name| common::selected(&ui, &format!("Quality: {name}"))[0]), [false, false, false, true, false]);
        for (index, card) in cards.iter().enumerate() {
            click(&ui, card.0 + card.2 / 2.0, card.1 + card.3 / 2.0);
            assert_eq!(picked.take(), [("level".to_string(), index as i32)], "{wide}x{high}");
        }
    }
}

#[test]
fn a_click_during_the_opening_acts_and_ends_it() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    ui.global::<App>().on_navigate(move |page| seen.borrow_mut().push(page));
    ui.show().expect("show");

    ui.invoke_play_intro();
    surface.frame();
    assert!(!ui.get_intro_over(), "the opening plays");

    let (x, y) = common::tab_center(&ui, "Settings");
    click(&ui, x, y);

    // The tab fades out for 220 ms before it opens.
    surface.advance(std::time::Duration::from_millis(250));
    surface.frame();

    assert_eq!(*opened.borrow(), vec![Page::Settings], "the tab must open on the first click");
    assert!(ui.get_intro_over(), "the click must end the opening");
}

#[test]
fn a_click_on_the_page_or_a_key_ends_the_opening() {
    let _surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.show().expect("show");
    ui.invoke_play_intro();
    // An empty spot in the window's top.
    click(&ui, 100.0, 32.0);
    assert!(ui.get_intro_over(), "a click on the page must end the opening");

    let ui = AppWindow::new().expect("window");
    ui.show().expect("show");
    ui.invoke_play_intro();
    let text: leviak_gui::slint::SharedString = Key::Escape.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text });
    assert!(ui.get_intro_over(), "a key must end the opening");
}

#[test]
fn a_click_on_a_control_that_is_off_ends_the_opening() {
    let _surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    let played = Rc::new(RefCell::new(0));
    let seen = played.clone();
    ui.global::<App>().on_play(move || *seen.borrow_mut() += 1);
    ui.show().expect("show");
    ui.invoke_play_intro();
    // Play, off while nothing is ready.
    assert!(!ui.global::<App>().get_ready());
    let (px, py) = common::button_center(&ui, "Play");
    click(&ui, px, py);
    assert_eq!(*played.borrow(), 0, "Play is off");
    assert!(ui.get_intro_over(), "the click falls through to the opening's skip");
}

#[test]
fn play_works_from_the_first_frame_of_the_opening() {
    let _surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    let played = Rc::new(RefCell::new(0));
    let seen = played.clone();
    ui.global::<App>().set_ready(true);
    ui.global::<App>().on_play(move || *seen.borrow_mut() += 1);
    ui.show().expect("show");
    ui.invoke_play_intro();
    assert!(!ui.get_intro_over(), "the opening plays");
    let (px, py) = common::button_center(&ui, "Play");
    click(&ui, px, py);
    assert_eq!(*played.borrow(), 1, "one click on Play starts the game while the opening still plays");
    assert!(ui.get_intro_over(), "and ends the opening");
}

#[test]
fn a_click_on_a_link_in_a_readme_opens_it() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<App>().set_page(Page::Mods);
    let mods = ui.global::<Mods>();
    mods.set_items(ModelRc::new(VecModel::from(vec![ModEntry::default()])));
    let text = StyledText::from_markdown(&format!("[{}](<https://example.com>)", "link ".repeat(900).trim())).unwrap();
    let block = ReadmeBlock { kind: BlockKind::Paragraph, text, ..Default::default() };
    mods.set_readme(ModelRc::new(VecModel::from(vec![block])));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    mods.on_open_link(move |link| seen.borrow_mut().push(link.to_string()));
    ui.show().expect("show");
    surface.frame();

    // A line low in the card, just above its foot: the link runs past it at any README width.
    for _ in 0..2 {
        click(&ui, 700.0, 590.0);
    }

    assert_eq!(*opened.borrow(), ["https://example.com", "https://example.com"]);
}

#[test]
fn each_link_under_the_mods_list_stays_inside_the_list() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<App>().set_page(Page::Mods);
    let mods = ui.global::<Mods>();
    mods.set_folder("/home/player/mods".into());
    mods.set_items(ModelRc::new(VecModel::from(vec![ModEntry::default()])));
    ui.show().expect("show");
    // (whether the profile names the folder, whether it is the profile's own, the links under the list)
    let cases: [(bool, bool, &[&str]); 3] = [
        (false, false, &["Choose folder", "Run logs"]),
        (true, false, &["Change folder", "Run logs"]),
        (true, true, &["Change folder", "Stop using folder", "Run logs"]),
    ];
    // The window's usual size and its smallest, where the list is narrowest.
    for (wide, high) in [(1280, 800), (1100, 700)] {
        surface.resize(wide, high);
        for (in_profile, own, links) in cases {
            mods.set_in_profile(in_profile);
            mods.set_own_folder(own);
            surface.frame();
            // The refresh button stands at the list's right edge.
            let (x, _, width, _) = common::button_rects(&ui, "Refresh list")[0];
            for link in links {
                let (left, _, span, _) = *common::button_rects(&ui, link).first().unwrap_or_else(|| panic!("{link}: not shown"));
                assert!(left + span <= x + width + 0.5, "{wide}x{high}, own folder {own}: {link} ends at {} past the list's edge at {}", left + span, x + width);
            }
        }
    }
}

#[test]
fn the_byline_of_a_mod_with_a_banner_stands_under_the_banner() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<App>().set_page(Page::Mods);
    let mods = ui.global::<Mods>();
    mods.set_folder("/home/player/mods".into());
    // As wide for its height as Kerosene's own banner.
    let banner = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(1280, 337));
    let byline = "Its author / 1.0";
    ui.show().expect("show");
    // The window's smallest size, its usual one, and a large one: the banner grows with the page.
    for (wide, high) in [(1100, 700), (1280, 800), (1920, 1080)] {
        surface.resize(wide, high);
        // Over a README the banner is lower.
        for readme in ["", "/home/player/mods/Kerosene/README.md"] {
            let entry = ModEntry {
                file: "Kerosene.so".into(),
                title: "Kerosene".into(),
                byline: byline.into(),
                readme: readme.into(),
                kerosene: true,
                settings: KeroseneSettings { banner: banner.clone(), ..Default::default() },
                ..Default::default()
            };
            mods.set_chosen(entry.clone());
            mods.set_items(ModelRc::new(VecModel::from(vec![entry])));
            surface.frame();
            let case = format!("{wide}x{high}, README {}", !readme.is_empty());
            // The list names the mod too, in a line of text; the banner is the tallest.
            let (_, top, _, height) = common::text_rects(&ui, "Kerosene")
                .into_iter()
                .max_by(|a, b| a.3.total_cmp(&b.3))
                .unwrap_or_else(|| panic!("{case}: no banner"));
            let (_, under, _, _) = *common::text_rects(&ui, byline).first().unwrap_or_else(|| panic!("{case}: no byline"));
            assert!(under >= top + height - 0.5, "{case}: the byline starts at {under}, over the banner that ends at {}", top + height);
        }
    }
}

#[test]
fn stop_using_folder_leaves_the_folder_only_once_asked_to() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<App>().set_page(Page::Mods);
    let mods = ui.global::<Mods>();
    mods.set_folder("/home/player/mods".into());
    mods.set_items(ModelRc::new(VecModel::from(vec![ModEntry::default()])));
    mods.set_in_profile(true);
    mods.set_own_folder(true);
    let dropped = Rc::new(RefCell::new(0));
    let count = dropped.clone();
    mods.on_drop_folder(move || *count.borrow_mut() += 1);
    ui.show().expect("show");
    // (how the question is answered, whether the folder is left)
    let answers = [("Cancel", false), ("Escape", false), ("a click beside it", false), ("Stop using it", true)];
    for (answer, leaves) in answers {
        *dropped.borrow_mut() = 0;
        surface.frame();
        let (x, y) = common::button_center(&ui, "Stop using folder");
        click(&ui, x, y);
        surface.frame();
        assert!(mods.get_drop_open(), "{answer}: Stop using folder does not ask");
        assert_eq!(*dropped.borrow(), 0, "{answer}: the folder is left before the answer");
        match answer {
            "Escape" => {
                let esc: leviak_gui::slint::SharedString = Key::Escape.into();
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: esc.clone() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: esc });
            }
            "a click beside it" => click(&ui, 20.0, 400.0),
            label => {
                let (x, y) = common::button_center(&ui, label);
                click(&ui, x, y);
            }
        }
        assert!(!mods.get_drop_open(), "{answer}: the question stays open");
        assert_eq!(*dropped.borrow() == 1, leaves, "{answer}: left the folder {} times", dropped.borrow());
    }
}

#[test]
fn an_empty_mods_page_offers_a_folder_unless_the_config_is_unread() {
    let surface = Offscreen::new(1280, 800).expect("offscreen window");
    let ui = AppWindow::new().expect("window");
    ui.global::<Ink>().set_motion(false);
    ui.invoke_skip_intro();
    ui.global::<App>().set_page(Page::Mods);
    let mods = ui.global::<Mods>();
    ui.show().expect("show");
    // (the folder listed, whether the config could not be read, what the empty page offers, what it does not)
    let cases = [
        ("", false, "Choose folder", "Review settings"),
        ("", true, "Review settings", "Choose folder"),
        ("/home/player/gone", false, "Choose folder", "Review settings"),
    ];
    for (folder, unread, offered, not) in cases {
        mods.set_folder(folder.into());
        mods.set_problem(if folder.is_empty() { "" } else { "No such file or directory" }.into());
        mods.set_unread(unread);
        surface.frame();
        // The page beside the list: right of its refresh button, down to its links.
        let (x, top, width, _) = common::button_rects(&ui, "Refresh list")[0];
        let (_, y, _, height) = common::button_rects(&ui, "Run logs")[0];
        let beside = |label| common::button_rects(&ui, label).into_iter().any(|(left, at, _, _)| left > x + width && at > top && at < y + height);
        assert!(beside(offered), "{folder:?}, unread {unread}: {offered} is not offered");
        assert!(!beside(not), "{folder:?}, unread {unread}: {not} is offered");
    }
}
