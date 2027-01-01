use super::*;

/// One picture as a PNG file, over a grey that stands for the game.
fn png(path: &Path, output: [u32; 2], pane: &crate::panels::Pane) {
    let [w, h] = output;
    let mut rows = Vec::new();
    for y in 0..h {
        rows.push(0u8);
        for x in 0..w {
            let (px, py) = (x.wrapping_sub(pane.at[0]), y.wrapping_sub(pane.at[1]));
            let texel = if px < pane.size[0] && py < pane.size[1] { pane.texels[(py * pane.size[0] + px) as usize] } else { 0 };
            let under = 96 * (255 - (texel >> 24)) / 255;
            rows.extend([16, 8, 0].map(|at| ((texel >> at & 255) + under).min(255) as u8));
        }
    }
    let crc = |bytes: &[u8]| {
        !bytes.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }))
    };
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), &v| ((a + u32::from(v)) % 65521, (b + (a + u32::from(v)) % 65521) % 65521));
    let mut packed = vec![0x78, 1];
    let last = rows.chunks(65535).count() - 1;
    for (i, part) in rows.chunks(65535).enumerate() {
        packed.push(u8::from(i == last));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    packed.extend((b << 16 | a).to_be_bytes());
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", packed), (b"IEND", Vec::new())] {
        let chunk = [&kind[..], &data].concat();
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(&chunk);
        file.extend(crc(&chunk).to_be_bytes());
    }
    std::fs::write(path, file).unwrap();
}

/// Fast simulation is a setting of this program, on by itself, and counts from the next start.
#[test]
fn fast_simulation_is_a_setting_that_is_on_by_itself() {
    let i = extra::start("fast_sim").expect("Fast Simulation in F1");
    let row = &extra::STARTS[i];
    assert_eq!((row.first, row.values), (Some("LEVIAK_FAST_SIM"), &[("1", "menu.choice.on"), ("0", "menu.choice.off")][..]));
    let of = base::ours::setting_of("fast_sim").expect("a setting");
    let leviak_game::settings::Target::Ours(ours) = of.target else { panic!("one of ours") };
    assert_eq!(ours.usual(), "on");
    assert_eq!(["1", "0"].map(|v| of.choices[base::ours::choice_of("fast_sim", v, of).flatten().expect("a choice")].text), ["on", "off"]);
    assert!(!base::begin::has("fast_sim") && matches!(of.when, leviak_game::settings::When::Start(_)));
}

#[test]
fn the_pacing_row_shows_what_the_variable_makes_the_program_do() {
    let row = &extra::STARTS[extra::start("fg_backend").unwrap()];
    let shows = |variable, kept| row.values[extra::shown_of(row, variable, kept)].0;
    assert_eq!(["ngx", "leviak", "sl", "Streamline"].map(|v| shows(Some(v), 0)), ["leviak", "leviak", "streamline", "streamline"]);
    // Whatever else is said there leaves it to the program, also over what is kept.
    assert_eq!(["auto", "x"].map(|v| shows(Some(v), 2)), ["auto", "auto"]);
    assert_eq!([0, 1, 2].map(|kept| shows(None, kept)), ["auto", "leviak", "streamline"]);
}

/// How many are generated is one row; who makes the 2x is for the view with everything.
#[test]
fn how_many_frames_are_generated_is_in_the_simple_view() {
    use super::look::simple;
    assert!(simple("frame_generation") && !simple("frame_generator") && simple("frame_warp") && !simple("fsr4_int8"));
}

/// The pages behind the menu have the same rows by the same rules: their list has what can be chosen, and Enter takes the one that is lit. And a shared
/// file that names both rows comes to the same whichever it names first.
#[test]
fn the_pages_behind_the_menu_have_one_row_of_frame_generation_too() {
    let _turn = leviak_menu::tests::turn();
    leviak_menu::behind();
    i18n::initialize(Some("en"));
    let folder = std::env::temp_dir().join(format!("leviak-one-row-behind-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("settings.ini");
    let starts = |lines: &str| {
        std::fs::write(&path, format!("[picture]\n{lines}")).unwrap();
        let mut s = leviak_menu::tests::state();
        s.path = path.clone();
        crate::settings::load(path.clone());
        renew(&mut s);
        s.menu.open = true;
        s.menu.look.expert = true;
        s
    };
    let kept = || {
        let text = std::fs::read_to_string(&path).unwrap();
        ["frame_generation", "frame_generator", "frame_generator_2x"].map(|key| text.lines().rev().find_map(|line| line.strip_prefix(&format!("{key} = "))).unwrap_or("-").to_owned()).join(" ")
    };
    let mut s = starts("frame_generation = 2x\nframe_generator = fsr\n");
    look::go_to(&mut s, "frame_generation");
    look::act_on(&mut s, CONFIRM);
    let [n2, n3, n4] = ["2x \u{00B7} FSR", "3x \u{00B7} Leviak FG", "4x \u{00B7} Leviak FG"].map(str::to_owned);
    assert_eq!(look::listed(&s), (vec!["off".into(), n2.clone(), n3.clone(), n4.clone()], Some(n2)));
    let mut seen = Vec::new();
    for _ in 0..5 {
        look::act_on(&mut s, DOWN);
        seen.push(look::listed(&s).1.unwrap());
    }
    assert_eq!((seen[0].as_str(), seen[1].as_str(), seen[2].as_str(), seen[4].as_str()), (n3.as_str(), n4.as_str(), "off", n3.as_str()));
    look::act_on(&mut s, DOWN);
    look::act_on(&mut s, CONFIRM);
    assert_eq!(kept(), "4x leviak fsr");
    // The other row stands still, and says why.
    look::go_to(&mut s, "frame_generator");
    for press in [CONFIRM, RIGHT, LEFT, RESET] {
        s.menu.note = None;
        look::act_on(&mut s, press);
        assert!(s.menu.look.choosing.is_none() && s.menu.note.as_deref() == Some(generated::why_locked()));
    }
    look::go_to(&mut s, "frame_generation");
    look::act_on(&mut s, LEFT);
    look::act_on(&mut s, LEFT);
    assert_eq!(kept(), "2x fsr none");
    // (NVIDIA's is not in the list, and not lit in the place of the one after it.)
    look::go_to(&mut s, "frame_generator");
    look::act_on(&mut s, CONFIRM);
    let (all, lit) = look::listed(&s);
    assert!(all.len() == 4 && all[1..] == ["FSR", "XeSS", "Leviak FG"] && lit.as_deref() == Some("FSR"), "{all:?} {lit:?}");
    look::act_on(&mut s, DOWN);
    look::act_on(&mut s, CONFIRM);
    assert_eq!(kept(), "2x xess none");
    // To the default: 2x again, by whoever made it.
    look::go_to(&mut s, "frame_generation");
    look::act_on(&mut s, RIGHT);
    look::act_on(&mut s, RESET);
    assert_eq!(kept(), "default xess none");
    // A shared file, with either row first.
    for both in ["frame_generation = 4x\nframe_generator = leviak", "frame_generator = leviak\nframe_generation = 4x"] {
        let mut s = starts("frame_generation = 2x\nframe_generator = fsr\n");
        let text = share::render(&[]) + &format!("[settings]\n{both}\n");
        let done = share::apply(&mut s, share::plan(&share::parse(&text).unwrap()));
        assert_eq!((done.applied, kept().as_str()), (2, "4x leviak fsr"), "{both}");
    }
    crate::settings::load(folder.join("none.ini"));
    leviak_menu::in_front();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_help_names_only_what_makes_pictures_here() {
    for key in ["upscaler", "frame_generation", "frame_generator"] {
        let def = SETTINGS.iter().find(|def| def.key == key).unwrap();
        for text in [menu::setting_about(def), def.about] {
            assert!(text.contains("DLSS") && !text.contains("MVFG") && !text.contains("DittoSR"), "{key}: {text}");
        }
    }
}

#[test]
fn the_frame_generator_by_itself_is_named() {
    i18n::initialize(Some("en"));
    let opt = |key| Opt { def: SETTINGS.iter().find(|def| def.key == key).unwrap(), wanted: None, running: None, title: None, env: None, ready: true };
    let text = opt("frame_generator").display_text(None).to_lowercase();
    assert!(text.contains("xess") && !text.contains("fsr"), "{text}");
    assert!(opt("upscaler").display_text(None).to_lowercase().contains("fsr"));
    assert_eq!(opt("frame_generation").def.target.layer_default(), Some("2x"));
}

/// (Part of the test below: the menu is open.)
fn words_of_an_input_method_reach_the_search(panels: &mut crate::panels::Panels) {
    use crate::panels::Event;
    let option = |key: &str| state().as_ref().unwrap().opts.iter().position(|o| o.def.key == key).unwrap();
    let language = option("language");
    let speak = |tag| {
        let choice = SETTINGS[language].choices.iter().position(|c| c.text == tag);
        menu::change(state().as_mut().unwrap(), language, choice);
        assert_eq!(i18n::language(), tag);
    };
    let mut hears = |event| panels.turn(Some(event), std::time::Instant::now());
    let words = |text: &str| Event::Text(text.into());
    let box_has = || look::searched(state().as_ref().unwrap());
    let found = || look::found(state().as_ref().unwrap());

    speak("zh-CN");
    let name = menu::setting_label(&SETTINGS[option("crowd_density")]).to_owned();
    assert!(!name.is_ascii(), "{name}");
    // Nobody asked for words: the window's input method stays away, and what comes all the same goes nowhere.
    hears(words(&name));
    assert_eq!((box_has(), takes_text()), (None, false));
    hears(Event::Key { vk: 0xBF, down: true });
    hears(Event::Key { vk: 0xBF, down: false });
    assert_eq!((box_has().as_deref(), takes_text()), (Some(""), true));
    // Word by word, as they are finished; a wide space is a space.
    let (first, rest) = name.split_at(name.chars().next().unwrap().len_utf8());
    hears(words(first));
    assert!(found().contains(&name), "{:?}", found());
    hears(words(rest));
    hears(words("\u{3000}"));
    assert_eq!(box_has(), Some(format!("{} ", name.to_lowercase())));
    assert!(found().contains(&name) && found().len() < 6, "{:?}", found());
    // What was typed before the method was done with it comes as plain letters, and finds the English names.
    for _ in 0..32 {
        hears(Event::Key { vk: 0x08, down: true });
        hears(Event::Key { vk: 0x08, down: false });
    }
    assert_eq!(box_has().as_deref(), Some(""));
    hears(words("Crowd"));
    assert!(box_has().as_deref() == Some("crowd") && found().contains(&name), "{:?}", found());
    hears(Event::Key { vk: 0x1B, down: true });
    hears(Event::Key { vk: 0x1B, down: false });
    assert!(box_has().is_none() && !takes_text() && menu_open());
    // Whoever finds the language by its name in his own keeps the row as he goes through the others, whatever else the word finds.
    for (tag, word) in [("ru", "язык"), ("de", "sprache"), ("zh-CN", "语言"), ("en", "e"), ("de", "русский")] {
        speak(tag);
        hears(Event::Key { vk: 0xBF, down: true });
        hears(Event::Key { vk: 0xBF, down: false });
        hears(words(word));
        look::pick_found(state().as_mut().unwrap(), "language");
        for other in ["pt-BR", "it", "zh-TW", "en", "ru"] {
            speak(other);
            let now = look::picked_found(state().as_ref().unwrap());
            assert_eq!(now.as_deref(), Some(base::core::i18n::text("deluxe.language.label")), "{word} in {other}: {:?}", found());
        }
        hears(Event::Key { vk: 0x1B, down: true });
        hears(Event::Key { vk: 0x1B, down: false });
    }
    speak("en");
}

/// (Part of the test below: the menu is open.)
fn the_search_leads_to_the_benchmark(panels: &mut crate::panels::Panels) {
    use crate::panels::Event;
    let mut press = |vk| {
        for down in [true, false] {
            panels.turn(Some(Event::Key { vk, down }), std::time::Instant::now());
        }
    };
    let advisor = || look::tools_open(state().as_ref().unwrap());
    press(0xBF);
    for letter in *b"BENCHMARK" {
        press(letter);
    }
    let found = look::found(state().as_ref().unwrap());
    assert_eq!(found, [i18n::text("look.benchmark.label").to_owned()]);
    assert!(!advisor());
    // Its page is there, and the search box has none of its keys.
    press(0x0D);
    assert!(advisor() && look::searched(state().as_ref().unwrap()).is_none() && !takes_text());
    press(0x1B);
    assert!(!advisor() && menu_open());
}

/// (Part of the test below: the menu is open.) In the middle and at a side.
fn the_logs_zip_is_in_the_simple_footer(output: [u32; 2], pictures: Option<&Path>) {
    use overlay::dmenu::{BarSpot, Hit, hit_at};
    for place in ["middle", "left"] {
        menu::set_value(state().as_mut().unwrap(), "menu_layout", Some(place));
        menu::show(state().as_ref().unwrap());
        let pane = overlay::painted((output[0], output[1])).unwrap();
        if let Some(to) = pictures {
            png(&to.join(format!("footer-{place}.png")), output, &pane);
        }
        let all: Vec<Hit> = (0..pane.size[1]).step_by(6).flat_map(|y| (0..pane.size[0]).step_by(12).map(move |x| (x, y))).filter_map(|(x, y)| hit_at((pane.at[0] + x, pane.at[1] + y))).collect();
        for button in [Hit::Bar(BarSpot::Zip), Hit::More, Hit::Bar(BarSpot::Close), Hit::Bar(BarSpot::Save), Hit::Bar(BarSpot::SaveMore)] {
            assert!(all.contains(&button), "{place}: {button:?}");
        }
    }
    menu::set_value(state().as_mut().unwrap(), "menu_layout", None);
    menu::show(state().as_ref().unwrap());
    overlay::painted((output[0], output[1])).unwrap();
}

/// (Part of the test below: the menu is open.)
fn the_mouse_reaches_the_lines_of_a_list(output: [u32; 2]) {
    use overlay::dmenu::{Hit, hit_at};
    let note = || state().as_ref().unwrap().menu.note.clone();
    let picked = || tools::list_view(state().as_ref().unwrap()).map(|list| list.picked);
    // Where line `n` is: found in the picture, under a heading of its own.
    let line = |n: usize| {
        let pane = overlay::painted((output[0], output[1])).unwrap();
        let points = (0..pane.size[1]).step_by(6).flat_map(|y| (0..pane.size[0]).step_by(40).map(move |x| (x, y)));
        points.map(|(x, y)| (pane.at[0] + x, pane.at[1] + y)).filter_map(hit_at).find(|hit| matches!(hit, Hit::Row { row, .. } if *row == n + 1)).unwrap_or_else(|| panic!("line {n} is nowhere"))
    };
    let click = |n| {
        let hit = line(n);
        look::click(state().as_mut().unwrap(), hit);
    };
    let again = i18n::text("look.import_save.again");
    tools::open_import_of(&["one.zip", "two.zip"]);
    // The first click picks and asks; on another line it asks again.
    click(1);
    assert_eq!((picked(), note().as_deref()), (Some(1), Some(again)));
    click(0);
    assert_eq!((picked(), note().as_deref()), (Some(0), Some(again)));
    // Add-ons the game is not told of are said here, by the name of their row, until it is on.
    let row = extra::start("dlc_owned").unwrap();
    let says = || tools::list_view(state().as_ref().unwrap()).unwrap().about.contains(i18n::text("look.start.dlc_owned.label"));
    assert_eq!(extra::current(state().as_ref().unwrap(), row), 0);
    assert!(says());
    extra::set(state().as_mut().unwrap(), row, 1);
    assert!(!says());
    extra::set(state().as_mut().unwrap(), row, 0);
    // BACK, behind the saves.
    click(2);
    assert_eq!(picked(), None);
    // Without a save the line that says so does nothing.
    tools::open_import_of(&[]);
    click(0);
    assert_eq!(picked(), Some(1));
    click(1);
    assert_eq!(picked(), None);
    // Another tab leaves the list.
    tools::open_import_of(&["one.zip"]);
    look::click(state().as_mut().unwrap(), Hit::Tab(0));
    assert_eq!(picked(), None);
}

fn the_mouse_finds_the_way_back_from_a_trainer_page(output: [u32; 2]) {
    use overlay::dmenu::{Hit, hit_at};
    let rows = || look::page_rows(state().as_ref().unwrap());
    let click = |hit| look::click(state().as_mut().unwrap(), hit);
    let before = look::page_now(state().as_ref().unwrap());
    let tab = look::tab_of(state().as_ref().unwrap(), "look.tab.trainer").expect("the trainer's tab");
    click(Hit::Tab(tab));
    let cards = rows().0;
    let back = i18n::text("look.list.back");
    assert!(!cards.iter().any(|name| name == back), "the cards are the first page");
    // A section opens on its first option; the way back is over it.
    look::act_on(state().as_mut().unwrap(), CONFIRM);
    assert_eq!(trainer::page(), Some(0));
    let (names, picked) = rows();
    assert_eq!((names[0].as_str(), picked), (back, 1));
    // The row is in the picture, under the section's heading, and a click on it leaves the page.
    let pane = overlay::painted((output[0], output[1])).unwrap();
    let points = (0..pane.size[1]).step_by(6).flat_map(|y| (0..pane.size[0]).step_by(40).map(move |x| (x, y)));
    let mut hits = points.map(|(x, y)| (pane.at[0] + x, pane.at[1] + y)).filter_map(hit_at);
    click(hits.find(|hit| matches!(hit, Hit::Row { row: 1, .. })).expect("the way back is in the picture"));
    assert_eq!((trainer::page(), rows()), (None, (cards, 0)));
    click(Hit::Tab(before));
}

/// (The menu and its settings are there once in a program, so all of it is one test.)
#[test]
fn the_menu_opens_changes_what_it_shows_and_closes() {
    // (The pages behind the menu.)
    let _turn = leviak_menu::tests::turn();
    leviak_menu::behind();
    let folder = std::env::temp_dir().join(format!("hustler-menu-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("menu_style.ini"), "language = en\n").unwrap();
    let file = folder.join("settings.ini");
    std::fs::write(&file, "background_fps_cap = 30\n").unwrap();
    crate::settings::load(file.clone());
    load(file.clone());
    assert_eq!(crate::render::behind::asked(), 30, "the menu's own file says nothing of it, and settings.ini does");
    let output = [2560, 1440];
    let press = |what| {
        input_with_state(what, 0, &[]);
        input_with_state(0, 0, &[])
    };
    assert!(!input_with_state(0, 0, &[]) && overlay::painted((output[0], output[1])).is_none());
    assert!(press(TOGGLE) && menu_open());

    tools::list_clicks();

    let pictures = std::env::var_os("LEVIAK_TEST_PICTURES").map(PathBuf::from);
    for page in 0..12 {
        let pane = overlay::painted((output[0], output[1])).expect("the menu can be painted");
        assert!(pane.texels.iter().any(|t| t >> 24 == 255) && pane.at[0] + pane.size[0] <= output[0] && pane.at[1] + pane.size[1] <= output[1]);
        if let Some(to) = &pictures {
            png(&to.join(format!("menu-{page:02}.png")), output, &pane);
        }
        press(NEXT_PAGE);
    }

    the_logs_zip_is_in_the_simple_footer(output, pictures.as_deref());

    // A key that goes down and up at once counts once, however long nobody looks.
    let mut panels = crate::panels::Panels::default();
    words_of_an_input_method_reach_the_search(&mut panels);
    the_search_leads_to_the_benchmark(&mut panels);
    // (Who leaves the adviser is in the menu again.)
    leviak_menu::behind();
    menu::show(state().as_ref().unwrap());
    the_mouse_reaches_the_lines_of_a_list(output);
    the_mouse_finds_the_way_back_from_a_trainer_page(output);
    let mut key = |vk, down| panels.turn(Some(crate::panels::Event::Key { vk, down }), std::time::Instant::now());
    let page = || look::page_now(state().as_ref().unwrap());
    let before = page();
    key(0x22, true);
    key(0x22, false);
    assert_eq!(page(), before + 1);
    key(0x21, true);
    key(0x21, false);
    assert_eq!(page(), before);

    // What is chosen in it is in the settings, and in their file.
    let option = |key: &str| state().as_ref().unwrap().opts.iter().position(|o| o.def.key == key).unwrap();
    let kept = || std::fs::read_to_string(&file).unwrap();
    let crowd = option("crowd_density");
    menu::change(state().as_mut().unwrap(), crowd, Some(0));
    let word = SETTINGS[crowd].choices[0].text;
    assert!(kept().contains(&format!("crowd_density = {word}")), "{}", kept());
    let row = extra::start("vignette").unwrap();
    let before = extra::current(state().as_ref().unwrap(), row);
    extra::set(state().as_mut().unwrap(), row, 1 - before);
    assert_eq!(extra::current(state().as_ref().unwrap(), row), 1 - before);
    // Alt+Enter is the window's row: the row says what is on the screen, and the file has it for the next start.
    let row = extra::start("display_mode").unwrap();
    for (whole, shown, line) in [(false, 0, "display_mode = windowed"), (true, 1, "display_mode = borderless")] {
        crate::settings::window_covers(whole);
        assert_eq!(extra::current(state().as_ref().unwrap(), row), shown);
        // (A thread of its own writes it.)
        let there = || std::fs::read_to_string(&file).unwrap_or_default().contains(line);
        let waited = |_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            there()
        };
        assert!(there() || (0..500).any(waited), "{}", kept());
    }
    // The pause menu's "Quit game" opens it with closing the game chosen; opened again it is as ever.
    for quits in [true, false] {
        menu::close(state().as_mut().unwrap());
        if quits {
            asks_to_quit();
        }
        menu::open_now(state().as_mut().unwrap());
        assert_eq!(look::quit_is_chosen(state().as_ref().unwrap()), quits);
    }
    // F7 and the game's own prompt switch the view: the row says so when the menu is opened after that.
    let view = option("first_person");
    for (shown, line) in [(Some(1), "first_person = on"), (Some(0), "first_person = off")] {
        menu::close(state().as_mut().unwrap());
        crate::settings::change_first_person();
        menu::open_now(state().as_mut().unwrap());
        assert_eq!(state().as_ref().unwrap().opts[view].wanted, shown);
        let waited = |_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            kept().contains(line)
        };
        assert!(kept().contains(line) || (0..500).any(waited), "{}", kept());
    }
    // Raw reflections do nothing without Ray Reconstruction, so they take it with them; off, they leave it.
    let [rr, raw] = ["ray_reconstruction", "rr_raw"].map(|key| extra::start(key).unwrap());
    let both = || [rr, raw].map(|row| extra::current(state().as_ref().unwrap(), row));
    assert_eq!(both(), [0, 0]);
    extra::pick(state().as_mut().unwrap(), raw, 1);
    assert_eq!(both(), [1, 1]);
    assert!(kept().contains("ray_reconstruction = on") && kept().contains("rr_raw = on"), "{}", kept());
    extra::pick(state().as_mut().unwrap(), raw, 0);
    assert_eq!(both(), [1, 0]);
    extra::pick(state().as_mut().unwrap(), rr, 0);
    assert_eq!(both(), [0, 0]);
    for (page, row, why) in look::dim_rows(state().as_ref().unwrap()) {
        println!("dim: {page} / {row}: {why}");
    }
    // The words for a changed view: there by themselves, gone at once and at the next start if the player wants none, and there again.
    let words = || [true, false].map(crate::settings::words_for_the_view);
    let notice = extra::start("view_notice").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(notice)).is_none());
    let menus = || std::fs::read_to_string(folder.join("menu_style.ini")).unwrap();
    for (key, picks) in [("ultrawide", ["enabled", "disabled"]), ("ultrawide_scale", ["80", "120"])] {
        let i = extra::start(key).unwrap();
        assert!(base::ready::start(key));
        for (j, value) in picks.into_iter().enumerate() {
            extra::set(state().as_mut().unwrap(), i, j + 1);
            assert_eq!(menu_value(&file, key).as_deref(), Some(value));
        }
        extra::set(state().as_mut().unwrap(), i, 0);
        assert_eq!(menu_value(&file, key), None);
        assert_eq!(menu_value(&file, "language").as_deref(), Some("en"));
    }
    base::begin::rows(&file);
    assert_eq!(words(), [Some("First person"), Some("Third person")]);
    extra::set(state().as_mut().unwrap(), notice, 1);
    assert!(words() == [None; 2] && menus().contains("view_notice = 0"), "{}", menus());
    crate::settings::say_the_view(true);
    base::begin::rows(&file);
    assert_eq!(words(), [None; 2]);
    extra::set(state().as_mut().unwrap(), notice, 0);
    assert!(words()[0].is_some());
    base::begin::rows(&file);
    assert!(words()[0].is_some());
    // The window that says the picture waits for shaders stays away if the player wants that, now and at the next start.
    let told = extra::start("building_notice").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(told)).is_none() && crate::panels::building::tells());
    extra::set(state().as_mut().unwrap(), told, 1);
    assert!(!crate::panels::building::tells() && menus().contains("building_notice = 0"), "{}", menus());
    crate::panels::building::tell(true);
    base::begin::rows(&file);
    assert!(!crate::panels::building::tells());
    extra::set(state().as_mut().unwrap(), told, 0);
    base::begin::rows(&file);
    assert!(crate::panels::building::tells());
    // F7 changes the view unless the player wants it left alone, now and at the next start.
    let switch = extra::start("view_key").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(switch)).is_none() && crate::settings::f7_counts());
    extra::set(state().as_mut().unwrap(), switch, 1);
    assert!(!crate::settings::f7_counts() && menus().contains("view_key = 0"), "{}", menus());
    crate::settings::let_f7(true);
    base::begin::rows(&file);
    assert!(!crate::settings::f7_counts());
    extra::set(state().as_mut().unwrap(), switch, 0);
    base::begin::rows(&file);
    assert!(crate::settings::f7_counts());
    // F1 to F4 are left to mods if the player wants that, now and at the next start.
    let switch = extra::start("mod_keys").unwrap();
    let ours = || crate::panels::PANEL_KEYS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(switch)).is_none() && ours());
    extra::set(state().as_mut().unwrap(), switch, 1);
    assert!(!ours() && menus().contains("mod_keys = 0"), "{}", menus());
    crate::panels::let_panel_keys(true);
    base::begin::rows(&file);
    assert!(!ours());
    extra::set(state().as_mut().unwrap(), switch, 0);
    base::begin::rows(&file);
    assert!(ours());
    // The sound of a game that is not in front.
    let quiet = extra::start("quiet_behind").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(quiet)).is_none());
    extra::set(state().as_mut().unwrap(), quiet, 1);
    assert!(menus().contains("quiet_behind = 1"), "{}", menus());
    extra::set(state().as_mut().unwrap(), quiet, 0);
    // And how many frames it makes there.
    let few = extra::start("fps_behind").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(few)).is_none());
    extra::set(state().as_mut().unwrap(), few, 2);
    assert!(menus().contains("fps_behind = 30"), "{}", menus());
    extra::set(state().as_mut().unwrap(), few, 0);
    // And F10 alone.
    let switch = extra::start("f10_key").unwrap();
    let opens = || crate::panels::F10_OPENS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Start(switch)).is_none() && opens());
    extra::set(state().as_mut().unwrap(), switch, 1);
    assert!(!opens() && menus().contains("f10_key = 0"), "{}", menus());
    crate::panels::let_f10(true);
    base::begin::rows(&file);
    assert!(!opens());
    extra::set(state().as_mut().unwrap(), switch, 0);
    base::begin::rows(&file);
    assert!(opens());
    // The language of its texts is chosen in it, and kept.
    let language = option("language");
    let german = SETTINGS[language].choices.iter().position(|c| c.text == "de");
    menu::change(state().as_mut().unwrap(), language, german);
    assert_eq!(i18n::language(), "de");
    // (The pause menu's entries and what is said of achievements speak it too.)
    let entry = crate::achievements::text("achievements.pause_quit_entry");
    let label = crate::achievements::pause::quit_label();
    assert_eq!((entry.as_str(), label.as_str()), ("Spiel beenden", "Spiel beenden"));
    assert!(std::fs::read_to_string(folder.join("menu_style.ini")).unwrap().contains("language = de"));
    let english = SETTINGS[language].choices.iter().position(|c| c.text == "en");
    menu::change(state().as_mut().unwrap(), language, english);
    assert_ne!(crate::achievements::text("achievements.pause_quit_entry"), "Spiel beenden");
    assert_ne!(crate::achievements::pause::quit_label(), "Spiel beenden");
    // The trainer's rows are the trainer's.
    let trainer = crate::trainer::action_index("invincible_vehicle").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Trainer(trainer)).is_none());
    trainer::set(&file, trainer, true);
    assert!(crate::trainer::is_on(trainer));
    trainer::set(&file, trainer, false);

    assert!(!press(TOGGLE) && !menu_open() && overlay::painted((output[0], output[1])).is_none());
    // (That the menu is closed is known to the window too.)
    key(0x21, false);
    assert!(!crate::panels::open());
    // Each of the two keys opens its own view of the menu, goes over to it from the other, and closes it.
    for (n, (vk, open, wide)) in [(0x79, true, false), (0x70, true, true), (0x79, true, false), (0x79, false, false), (0x70, true, true), (0x70, false, true)].into_iter().enumerate() {
        key(vk, true);
        key(vk, false);
        assert_eq!((menu_open(), leviak_menu::wide()), (open, wide), "{n}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_small_card_starts_as_the_smaller_console_unless_the_player_chose() {
    let of = |kept: Option<&str>, mib: u64| console_of(kept.map(str::to_owned), mib << 20);
    // (8 GB as Windows says it, a little less, and 6.)
    for small in [8192, 7957, 6144] {
        assert_eq!(of(None, small).as_deref(), Some("series-s"));
        assert_eq!(of(Some("series-x"), small).as_deref(), Some("series-x"));
    }
    assert_eq!(of(None, 10240), None);
    assert_eq!(of(None, 0), None);
    assert_eq!(of(Some("series-s"), 24576).as_deref(), Some("series-s"));
}

#[test]
fn the_memory_limit_has_a_step_just_below_every_card() {
    let crate::rows::Does::Now(steps) = crate::rows::ROWS.iter().find(|r| r.key == "card_budget").unwrap().does else { panic!("no steps") };
    let shown = extra::STARTS.iter().find(|s| s.key == "card_budget").unwrap();
    assert_eq!(shown.values.iter().map(|v| v.0).collect::<Vec<_>>(), steps, "the menu shows others");
    let steps: Vec<u32> = steps[1..].iter().map(|s| s.parse().unwrap()).collect();
    assert!(steps.is_sorted());
    for (card, below) in [(6, 1), (8, 1), (10, 1), (12, 1), (16, 2), (20, 2), (24, 2)] {
        assert!(steps.contains(&((card - below) * 1024)), "{card} GB");
    }
}

/// "Draw distance" says which of its rows it does not reach, and only while both are picked.
#[test]
fn draw_distance_names_the_rows_set_by_hand() {
    let said = |picked: &[(&str, &str)], key: &str| {
        let opts = SETTINGS.iter().map(|def| {
            let text = picked.iter().find(|p| p.0 == def.key).map(|p| p.1);
            let wanted = text.map(|text| def.choices.iter().position(|c| c.text == text).expect("a value of the row"));
            Opt { def, wanted, running: wanted, title: None, env: None, ready: true }
        });
        let s = State { file: file::File::parse(""), path: PathBuf::new(), opts: opts.collect(), menu: menu::Menu::default(), live: true };
        look::kept_from_draw_distance(&s, key)
    };
    let near = ("object_detail_distance", "1");
    let label = |key: &str| menu::setting_label(SETTINGS.iter().find(|d| d.key == key).unwrap()).to_owned();
    assert_eq!(said(&[("draw_distance", "150%"), near], "draw_distance"), Some(label("object_detail_distance")));
    assert_eq!(said(&[("draw_distance", "150%")], "draw_distance"), None);
    assert_eq!(said(&[near], "draw_distance"), None);
    assert_eq!(said(&[("draw_distance", "150%"), near], "object_detail_distance"), None);
}

/// The rows a mod with its own keyboard and mouse takes the sense from say so, and no others.
#[test]
fn the_rows_of_the_controls_say_when_a_mod_has_them() {
    let held: Vec<&str> = extra::STARTS.iter().map(|o| o.key).filter(|key| look::held_by_a_mod(key, true)).collect();
    assert_eq!(held, ["controls", "prompts", "pc_controls"]);
    assert!(!extra::STARTS.iter().any(|o| look::held_by_a_mod(o.key, false)));
}

/// More than 2x picked while Streamline holds an RTX 40 at that: said beside the row where it is picked.
#[test]
fn a_pick_streamline_does_not_reach_is_told() {
    let def = |key: &str| crate::panels::f1::base::settings::SETTINGS.iter().find(|d| d.key == key).unwrap();
    let row = def("frame_generation");
    let told: Vec<&str> = row.choices.iter().enumerate().filter(|(i, _)| look::picked_beyond_two(row, Some(*i), true)).map(|(_, c)| c.text).collect();
    assert_eq!(told, ["3x", "4x", "5x", "6x"]);
    assert!(!look::picked_beyond_two(row, None, true) && !look::picked_beyond_two(row, Some(3), false));
    assert!(!look::picked_beyond_two(def("frame_generator"), Some(1), true));
}

/// Nothing here reads `LEVIAK_CONTROLS`: a launcher from before that still sets it must not lock the rows.
#[test]
fn a_launcher_from_before_leaves_the_input_mode_to_the_menu() {
    let i = extra::start("controls").unwrap();
    assert_eq!(extra::STARTS[i].first, None);
    assert!(!extra::fixed(i));
}

#[test]
fn the_shader_heaps_row_goes_through_its_sizes() {
    let through = |back: bool, from: Option<u32>| {
        let mut at = vec![extra::next_heap(from, back)];
        for _ in 0..4 {
            at.push(extra::next_heap(at.last().copied(), back));
        }
        at
    };
    assert_eq!(through(false, None), [768, 1024, 2048, 2048, 2048]);
    assert_eq!(through(true, Some(2048)), [1024, 768, 512, 512, 512]);
    // (A size of the player's own, from another program.)
    assert_eq!((extra::next_heap(Some(1536), false), extra::next_heap(Some(1536), true)), (2048, 1024));
    assert_eq!((extra::next_heap(Some(4096), false), extra::next_heap(Some(4096), true)), (2048, 2048));
}
