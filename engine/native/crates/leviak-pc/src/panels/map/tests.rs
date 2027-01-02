use super::*;

const PICTURE: [u32; 2] = [1920, 1080];

/// A page on a made-up world, without its thread.
fn page() -> (Page, Receiver<Work>) {
    let (ask, asked) = std::sync::mpsc::channel();
    let (_, heard) = std::sync::mpsc::channel();
    let now = Instant::now();
    let mut page = Page::new(&PadState::default(), now).unwrap();
    (page.ask, page.heard) = (ask, heard);
    page.picture = PICTURE;
    (page.camera, page.prompts) = (Camera { at: [0.0, 0.0], scale: 1.0 }, Prompts::Keys);
    page.kept = Kept::read("K\tgun-stores\nF\tgun-stores@10,20\nM\t100\t-100\thome\tCasa\n");
    page.has(Arc::new(ground::tests::world()));
    (page, asked)
}

fn press(page: &mut Page, vk: u8, now: Instant) {
    page.turn(Input { key: Some(vk), keys: &[vk], ..Input::default() }, page.picture, now);
    page.turn(Input::default(), page.picture, now);
}

#[test]
fn what_the_launcher_keeps_is_shown() {
    let (page, _asked) = page();
    assert_eq!((*page.kinds).clone(), [true, false]);
    assert_eq!((*page.found).clone(), [true, false, false]);
    assert_eq!(page.marks[0].name, "Casa");
    assert!(Kept::read("V\tflat\n").flat);
    assert_eq!(Kept::read("M\tx\t1\thome\tA\nsomething else\nK\ta\tb"), Kept::default());
}

#[test]
fn points_and_places_go_into_each_other() {
    let (mut page, _asked) = page();
    page.camera = Camera { at: [120.0, -40.0], scale: 0.7 };
    let point = page.point_of([300.0, 90.0]);
    let place = page.place_at(point);
    assert!((place[0] - 300.0).abs() < 0.1 && (place[1] - 90.0).abs() < 0.1, "{place:?}");
    assert_eq!(page.point_of([120.0, -40.0]), page.middle());
    // The zoom keeps what is under the mouse.
    let under = page.place_at([1500.0, 200.0]);
    page.zoom(2, Some([1500.0, 200.0]));
    let after = page.place_at([1500.0, 200.0]);
    assert!((under[0] - after[0]).abs() < 0.01 && (under[1] - after[1]).abs() < 0.01);
    page.zoom(40, None);
    assert_eq!(page.camera.scale, SCALES[1]);
}

#[test]
fn the_keys_go_through_the_list_and_the_kinds() {
    let (mut page, asked) = page();
    let now = Instant::now();
    page.turn(Input::default(), PICTURE, now);
    assert!(asked.try_iter().count() == 1 && page.drawing, "the ground is asked for once");
    assert_eq!(page.nearest, [0, 1]);
    press(&mut page, 0x28, now);
    assert_eq!((page.picked, page.on_list), (Some(Picked::Place(0)), true));
    press(&mut page, 0x28, now);
    press(&mut page, 0x28, now);
    assert_eq!((page.picked, page.at[PLACES]), (Some(Picked::Place(1)), 1), "the last row is the last");
    assert!(page.goal.is_some() || page.camera.at == [300.0, -40.0]);
    // The kinds: a group and its one kind, twice.
    press(&mut page, b'E', now);
    press(&mut page, 0x0d, now);
    assert_eq!((*page.kinds).clone(), [false, false], "the whole group is off");
    for _ in 0..3 {
        press(&mut page, 0x28, now);
    }
    press(&mut page, 0x0d, now);
    assert_eq!((*page.kinds).clone(), [false, true]);
    assert_eq!(page.nearest, [2]);
    assert!(page.stale || page.drawing);
    press(&mut page, b'E', now);
    press(&mut page, 0x28, now);
    assert_eq!(page.picked, Some(Picked::Mark(0)));
    assert_eq!(page.card_view().unwrap().title, "Casa");
}

#[test]
fn the_cross_takes_what_it_comes_to() {
    let (mut page, _asked) = page();
    let now = Instant::now();
    page.camera.at = [-60.0, 20.0];
    page.turn(Input { keys: b"D", ..Input::default() }, PICTURE, now);
    page.turn(Input { keys: b"D", ..Input::default() }, PICTURE, now + Duration::from_millis(60));
    assert!(page.camera.at[0] > -60.0 && page.picked == Some(Picked::Place(0)), "{:?} {:?}", page.camera, page.picked);
    page.turn(Input { pad: PadState { left_y: 1.0, ..PadState::default() }, ..Input::default() }, PICTURE, now + Duration::from_millis(160));
    assert!(page.camera.at[1] > 60.0 && page.picked.is_none(), "{:?}", page.camera);
}

#[test]
fn a_click_takes_a_place_and_a_drag_moves_the_ground() {
    let (mut page, _asked) = page();
    let now = Instant::now();
    let at = page.point_of([300.0, -40.0]);
    let click = ((at[0] as i32, at[1] as i32), (1920, 1080));
    page.turn(Input { clicks: vec![click], cursor: Some([at[0] / 1920.0, at[1] / 1080.0]), pressed: true, ..Input::default() }, PICTURE, now);
    page.turn(Input::default(), PICTURE, now);
    assert_eq!((page.picked, page.camera.at), (Some(Picked::Place(1)), [0.0, 0.0]));
    page.turn(Input { clicks: vec![click], cursor: Some([at[0] / 1920.0, at[1] / 1080.0]), pressed: true, ..Input::default() }, PICTURE, now);
    page.turn(Input { cursor: Some([(at[0] - 100.0) / 1920.0, at[1] / 1080.0]), pressed: true, ..Input::default() }, PICTURE, now);
    page.turn(Input::default(), PICTURE, now);
    assert!((page.camera.at[0] - 100.0).abs() < 1.5 && page.picked == Some(Picked::Place(1)), "{:?}", page.camera);
}

#[test]
fn what_closes_the_page_is_not_the_games() {
    let (mut page, _asked) = page();
    let now = Instant::now();
    page.turn(Input { key: Some(0x1b), keys: &[0x1b], ..Input::default() }, PICTURE, now);
    assert!(page.closing && page.panes.is_empty());
    OPEN.store(true, Relaxed);
    page.turn(Input { keys: &[0x1b], ..Input::default() }, PICTURE, now);
    assert!(is_open(), "the key is still held");
    page.turn(Input::default(), PICTURE, now);
    assert!(!is_open());
}

#[test]
fn places_are_told_in_portuguese_and_lengths_as_people_say_them() {
    i18n::in_language("pt-BR", || {
        let (mut page, _asked) = page();
        page.words = words();
        assert_eq!([page.said("Gun stores"), page.said("Mural 7"), page.said("Ocean Beach 9x")], ["Lojas de armas", "Mural 7", "Ocean Beach 9x"]);
        assert_eq!([metres(343.0), metres(1_640.0), metres(12_300.0)], ["340 m", "1,6 km", "12 km"]);
    });
    i18n::in_english(|| assert_eq!(metres(1_640.0), "1.6 km"));
}

/// The page over the stand-in picture, and with the title's own files (`LEVIAK_MAP_GAME`) as it is in the game; its times are printed.
#[test]
fn the_page_is_drawn() {
    i18n::in_language("pt-BR", || {
        for (name, size) in [("map-page", [1920, 1080]), ("map-page-4k", [3840, 2160]), ("map-page-wide", [3440, 1440])] {
            let (mut page, asked) = page();
            page.words = words();
            let game = std::env::var_os("LEVIAK_MAP_GAME").map(std::path::PathBuf::from);
            let real = game.is_some();
            if let Some(game) = &game {
                page.kept = Kept::load();
                page.has(Arc::new(World::read(Some(game))));
                page.camera = Camera { at: [300.0, -700.0], scale: 0.5 };
            }
            let now = Instant::now();
            page.turn(Input::default(), size, now);
            press(&mut page, 0x28, now);
            let mut stamps = Default::default();
            let world = page.world.clone().unwrap();
            if let Some(work) = asked.try_iter().last() {
                let began = Instant::now();
                let pane = Arc::new(ground::paint(&world, &work, &mut stamps));
                println!("{name}: the ground {:?} in {:?}", pane.size, began.elapsed());
                (page.drawn, page.drawing) = (Some(Drawn { pane, view: work.view }), false);
            }
            page.here = Some(Here { at: if real { [420.0, -640.0] } else { [60.0, -60.0] }, heading: 40.0, clock: Some(21 * 60 + 47), in_vehicle: true, mark: None });
            let began = Instant::now();
            assert!(page.show());
            println!("{name}: what stands over it in {:?}", began.elapsed());
            assert!(!page.show(), "nothing changed");
            assert!(page.panes.iter().all(|pane| pane.at[0] + pane.size[0] <= size[0] && pane.at[1] + pane.size[1] <= size[1]));
            save(name, size, &page);
            // The kinds, as with a pad, the ground alone in the hand.
            page.prompts = Prompts::Xbox;
            page.show_tab(KINDS);
            page.step(2, now);
            page.picked = None;
            page.show();
            save(&format!("{name}-kinds"), size, &page);
            page.on_list = false;
            page.show_tab(MARKS);
            page.on_list = false;
            page.show();
            save(&format!("{name}-marks"), size, &page);
        }
    });
}

fn save(name: &str, size: [u32; 2], page: &Page) {
    let whole: Vec<Pane> = page.panes.iter().map(|pane| match &pane.part_of {
        None => Pane { at: pane.at, size: pane.size, texels: pane.texels.clone(), glass: None, part_of: None },
        Some((of, [x, y])) => {
            let texels = (0..pane.size[1]).flat_map(|row| &of.texels[((y + row) * of.size[0] + x) as usize..][..pane.size[0] as usize]).copied().collect();
            Pane { at: pane.at, size: pane.size, texels, glass: None, part_of: None }
        }
    }).collect();
    crate::panels::shots::save(name, size, &whole.iter().collect::<Vec<_>>());
}
