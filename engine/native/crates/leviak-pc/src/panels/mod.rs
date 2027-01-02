//! Panels of ours over the picture (`docs/PC_RENDER.md`, "Panels"): how the game runs (F3, F9: [`overlay`]) and the player's settings (F1, or F10).
//!
//! A thread of its own has them. The settings are Darner's menu ([`f1`]). The thread hears the keys from the window, reads the pads, does what the
//! player wants, and paints a panel anew when something on it has changed. The renderer asks with every picture what lies over it: a look at one number as long as nothing does.
pub(crate) mod awards;
mod awards_glyphs;
pub(crate) mod leviak;
pub(crate) mod building;
mod f1;
#[cfg(test)]
pub(crate) use f1::leviak_menu::tests::turn as menu_turn;
pub(crate) use f1::{benchmark_goes_on, menu_says, picture_settings, set_by_rows};
pub(crate) use f1::base::folders::home as leviak_folder;
pub(crate) use f1::base::rig::{on_wine, windows_build};
mod figures;
mod limits;
mod load;
pub(crate) mod map;
pub(crate) mod notice;
mod overlay;
/// Has the log say what the card itself does (`overlay/temps.rs`).
pub(crate) use overlay::temps::for_the_log as card_in_the_log;
mod page;
mod paint;
#[cfg(test)]
mod shots;
pub(crate) mod waiting;

/// The sizes of the driver's shader heap there are to choose from, in MiB (512: what the driver has where nothing is set).
pub(crate) const HEAP_SIZES: [u32; 4] = [512, 768, 1024, 2048];

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use leviak_input::{Asked, mnk, pad};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VK_CONTROL};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCLIENT, IDC_ARROW, LoadCursorW, SetCursor, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_SETCURSOR, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{bug_bundle, render, rows, screenshot, settings};
use crate::achievements::page::{self as awards_page, Go};
use figures::Figures;
use load::Load;
use notice::Notices;
pub(crate) use notice::{Kind, brief, brief_as, lasting as lasting_notice, show as notice, show_as as notice_as};
use page::Page;

/// Other programs hold so many GB of the card's memory.
pub(crate) fn others_hold(gigabytes: &str) {
    use f1::i18n;
    lasting_notice(Kind::Warn, i18n::text("card.others.head"), i18n::format("card.others.text", &[&gigabytes]));
}

/// A panel as it lies over a picture.
pub(crate) struct Pane {
    /// Its upper left corner in the picture.
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    /// Row by row: blue in the lowest byte, green, red, and how much it covers. The colours are multiplied by that.
    pub(crate) texels: Vec<u32>,
    /// It is of glass: the picture is seen behind it, soft. How many pixels its upper right and lower left corners are cut by.
    pub(crate) glass: Option<f32>,
    /// It has no texels of its own but shows a part of this one's, from that texel on: what moves is not painted, nor given to the card, again.
    pub(crate) part_of: Option<(Arc<Pane>, [u32; 2])>,
}

/// The menu is open, or what closed it is still held.
static OPEN: AtomicBool = AtomicBool::new(false);
/// How much there is of the figures: none, how fast the game runs, all.
static FIGURES: AtomicU8 = AtomicU8::new(0);
/// The size of the pictures the panels lie over: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Something lies over them.
static ANY: AtomicBool = AtomicBool::new(false);
static PANES: Mutex<Vec<Arc<Pane>>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Sender<Event>> = OnceLock::new();

/// What the thread hears of.
enum Event {
    /// The menu was opened or closed, there are more or fewer figures, or the picture has another size.
    Changed,
    /// A key went down or up.
    Key { vk: u8, down: bool },
    /// The player's input method has finished these words.
    Text(String),
    /// A pad asks for the menu, or to have it closed.
    Menu,
    /// The window is no longer in front: no key is held any more as far as it hears.
    Away,
    /// The achievements' page is to be looked at again.
    Page,
}

/// How far down the picture the notice reaches that is seen now, in thousandths; nought: there is none.
static NOTICE_ENDS: AtomicU32 = AtomicU32::new(0);

/// Whether what the game handed in to be saved is on disk. The player hears when it is not, and when it is again: the game saves every minute or so,
/// and a word each time would only be in the way.
pub(crate) fn saved(on_disk: bool) {
    static FAILED: AtomicBool = AtomicBool::new(false);
    use leviak_core::i18n::text;
    match (on_disk, FAILED.swap(!on_disk, AcqRel)) {
        (false, false) => lasting_notice(Kind::Bad, text("notice.save.failed"), text("notice.save.failed.text")),
        (true, true) => notice_as(Kind::Good, text("notice.save.again"), text("notice.save.again.text")),
        _ => {}
    }
}

/// Saves that are there could not be read: the game shows nothing where they would stand, or none at all. (Whoever finds that out says it once.)
pub(crate) fn unread() {
    use leviak_core::i18n::text;
    #[cfg(test)]
    {
        UNREAD_TOLD.set(UNREAD_TOLD.get() + 1);
        UNREAD_THEN.get().inspect(|then| then());
    }
    lasting_notice(Kind::Bad, text("notice.save.unread"), text("notice.save.unread.text"));
}

#[cfg(test)]
thread_local! {
    /// For tests: how often [`unread`] was called on this thread, and what is to be done when it is.
    pub(crate) static UNREAD_TOLD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    pub(crate) static UNREAD_THEN: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

/// Says when a pad comes or goes while the game runs.
#[derive(Default)]
struct PadWatch {
    /// What is known of it, since when the opposite is seen, and when it is looked at again.
    there: Option<bool>,
    other: Option<Instant>,
    next: Option<Instant>,
}

impl PadWatch {
    /// Looks no more often than this, and believes a change only after it has lasted.
    const EVERY: Duration = Duration::from_millis(500);
    const LASTS: Duration = Duration::from_millis(900);

    /// `there` is asked only when it is time. What is new: a pad is there, or it is gone.
    fn look(&mut self, now: Instant, there: impl FnOnce() -> bool) -> Option<bool> {
        if self.next.is_some_and(|next| now < next) {
            return None;
        }
        self.next = Some(now + Self::EVERY);
        let there = there();
        let Some(before) = self.there else {
            self.there = Some(there);
            return None;
        };
        if there == before {
            self.other = None;
            return None;
        }
        if now.duration_since(*self.other.get_or_insert(now)) < Self::LASTS {
            return None;
        }
        (self.there, self.other) = (Some(there), None);
        Some(there)
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some(thread) = THREAD.get() {
        let _ = thread.send(event);
    }
}

/// Something that a panel shows was turned on or off elsewhere.
pub(crate) fn changed() {
    tell(Event::Changed);
}

/// Begins the thread that has the panels. Without it there are none, and the game runs as well.
pub fn install() {
    let (say, heard) = channel();
    match std::thread::Builder::new().name("pc-panels".into()).spawn(move || Panels::default().run(&heard)) {
        Ok(_) => _ = THREAD.set(say),
        Err(e) => tracing::warn!("panels: there are none: {e}"),
    }
    let begins = std::env::var("LEVIAK_PERF_OVERLAY").unwrap_or_default();
    let figures = overlay::size_named(&begins);
    FIGURES.store(figures, Relaxed);
    if figures > 0 || rows::limits() || rows::fps_line() || notice::waits() {
        tell(Event::Changed);
    }
}

/// Functions of the program that got no key because another has it: the player is told, in the menu's language.
pub(crate) fn tell_lost_keys(lost: Vec<(usize, usize)>) {
    f1::leviak_menu::tell_lost(&lost);
}

/// What this PC is, in a line for the log.
pub(crate) fn pc() -> String {
    let mut memory = windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX { dwLength: 64, ..Default::default() };
    // SAFETY: a structure of the size it says.
    unsafe { windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut memory) };
    let gib = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let windows = f1::base::rig::windows_build().map_or("?".into(), |build| build.to_string());
    let (all, free, kept) = (gib(memory.ullTotalPhys), gib(memory.ullAvailPhys), gib(memory.ullTotalPageFile));
    format!("{}; {all:.1} GiB of memory, {free:.1} free, {kept:.1} with the page file; Windows build {windows}", overlay::pc())
}

/// The menu, the achievements' page or the map is open: pads, keys and the mouse are its own.
pub fn open() -> bool {
    OPEN.load(Relaxed) || awards_page::is_open() || map::is_open()
}

/// Whether there is anybody to paint panels and to close them again.
pub(crate) fn there_are_any() -> bool {
    THREAD.get().is_some()
}

/// Opens the menu.
pub(crate) fn open_menu() {
    if there_are_any() {
        // (The thread opens it, as for the pad's combination.)
        if !OPEN.load(Relaxed) {
            tell(Event::Menu);
        }
    }
}

/// So long after the first time a second one closes the game.
const QUIT_AGAIN: std::time::Duration = std::time::Duration::from_secs(12);

/// Whether this time is the second one, by when the last was; it is kept for the next.
fn quits_now(last: &mut Option<std::time::Instant>, now: std::time::Instant) -> bool {
    let again = last.is_some_and(|at| now.saturating_duration_since(at) <= QUIT_AGAIN);
    *last = (!again).then_some(now);
    again
}

/// "Quit game" of the pause menu: the first press says what is lost, a second one soon after closes the game. (It opened the old menu's list for that,
/// which nobody sees any more since there is one menu: nothing happened.)
pub(crate) fn quit_asked() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let again = quits_now(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), std::time::Instant::now());
    tracing::info!("pause menu entries: quit is asked for, {}", if again { "for the second time: the game closes" } else { "once" });
    if again {
        crate::system::ending::end("the player leaves by the pause menu");
    } else {
        use leviak_core::i18n::text;
        notice::asking(Kind::Warn, text("achievements.pause_quit_entry"), text("notice.quit.again"), QUIT_AGAIN);
    }
}

/// The achievements' page was opened, or shows something else.
pub(crate) fn page_changed() {
    tell(Event::Page);
}

fn more_figures() {
    FIGURES.store(overlay::next_size(FIGURES.load(Relaxed)), Relaxed);
    tell(Event::Changed);
}

/// What an option of the trainer's did that a key or a pad's buttons asked for, over the picture.
pub(crate) fn trainer_ran(what: &str) {
    notice::brief(what);
}

/// Does what the player asked with a pad.
pub(crate) fn asked(what: Asked) {
    match what {
        // (Without the thread nobody would close it again.)
        Asked::Menu if THREAD.get().is_some() => tell(Event::Menu),
        Asked::Figures => more_figures(),
        Asked::FirstPerson => settings::change_first_person(),
        Asked::Screenshot => screenshot::take(),
        Asked::Trainer(name) if crate::trainer::action_index(name).is_some() => {
            crate::trainer::action_index(name).into_iter().for_each(|i| trainer_ran(&crate::trainer::rows::run(i)));
        }
        Asked::Menu | Asked::Trainer(_) => tracing::warn!("panels: {what:?} was asked for, which is not here"),
    }
}

/// What lies over a picture of this size.
pub(crate) fn over(size: [u32; 2]) -> Vec<Arc<Pane>> {
    let picture = u64::from(size[0]) << 32 | u64::from(size[1]);
    if PICTURE.load(Relaxed) != picture {
        PICTURE.store(picture, Relaxed);
        tell(Event::Changed);
    }
    if ANY.load(Acquire) { lock(&PANES).clone() } else { Vec::new() }
}

/// The menu reads what the player chose in it. (`settings`: the file they are in, which has been read.)
pub fn load(settings: std::path::PathBuf) {
    f1::load(settings);
}

/// Whether F1 to F4 are ours: a mod may want them for itself. F10 opens the menu either way, and in the menu every key is the menu's.
static PANEL_KEYS: AtomicBool = AtomicBool::new(true);

pub(crate) fn let_panel_keys(on: bool) {
    PANEL_KEYS.store(on, Relaxed);
}

/// Whether F10 opens the menu as F1 does. A program beside the game may have it for something else.
static F10_OPENS: AtomicBool = AtomicBool::new(true);

pub(crate) fn let_f10(on: bool) {
    F10_OPENS.store(on, Relaxed);
}

/// The held keys as the menu's own actions see them: a text box's keys are the box's, not the menu's.
fn keys_for_menu(keys: &[u8], typing: bool) -> Vec<u8> {
    if !typing { return keys.to_vec(); }
    keys.iter().copied().filter(|&vk| !f1::typing_key(vk)).collect()
}

/// A message for the game's window. True: it was for a panel, and Windows has nothing more to do with it.
pub(crate) fn message(message: u32, wparam: usize, lparam: isize) -> bool {
    use leviak_input::program_keys::{self, ADVANCED, MENU, PANEL, QUICK_SAVE};
    const F10: usize = 0x79;
    const CONTROL: i32 = 0x11;
    const STILL_DOWN: isize = 1 << 30;
    const IN_THE_MAKING: usize = 0xE5;
    if THREAD.get().is_none() {
        return false;
    }
    // (The input method has the key: what comes of it is [`typed`]. When it goes up it is an ordinary one.)
    if message == WM_KEYDOWN && wparam == IN_THE_MAKING {
        return open();
    }
    let again = lparam & STILL_DOWN != 0;
    let ctrl = || unsafe { GetKeyState(VK_CONTROL.into()) } < 0;
    let bundle = bundle_chord(wparam, ctrl, again);
    let key = |down| tell(Event::Key { vk: which(wparam, lparam), down });
    // (While the menu waits for a key, any may be it.)
    let ours = !mnk::capturing_rebind();
    // (Which key does what: `program_keys`, and nowhere else.)
    let for_a_menu = program_keys::is(MENU, wparam) || program_keys::is(ADVANCED, wparam);
    match message {
        // Whatever the keys are, this opens the menu.
        // SAFETY: a plain question.
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && wparam == F10 && unsafe { GetKeyState(CONTROL) } < 0 => {
            if !again {
                tell(Event::Menu);
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && program_keys::is(PANEL, wparam) => {
            if !again {
                more_figures();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && !open() && program_keys::is(QUICK_SAVE, wparam) => {
            if !again {
                crate::quicksave::ask();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && bundle.is_some() => {
            if bundle == Some(Chord::Pressed) {
                bug_bundle::take();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && screenshot::is_key(wparam) => {
            if !again {
                screenshot::take();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if open() || for_a_menu => {
            if !again {
                f1::textbox::window_has_a_key();
                key(true);
            }
            true
        }
        WM_KEYUP | WM_SYSKEYUP if open() || for_a_menu || program_keys::is(PANEL, wparam) => {
            key(false);
            true
        }
        WM_CHAR | WM_SYSCHAR => open(),
        // (The game has its cursor hidden. The low half says what part of the window the mouse is over.)
        WM_SETCURSOR if open() && lparam as u16 == HTCLIENT as u16 => {
            // SAFETY: Windows' own arrow, on the window's thread.
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW)) };
            true
        }
        WM_KILLFOCUS => {
            tell(Event::Away);
            false
        }
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
enum Chord {
    Pressed,
    Held,
}

fn bundle_chord(vk: usize, ctrl: impl FnOnce() -> bool, again: bool) -> Option<Chord> {
    const F12: usize = 0x7B;
    (vk == F12 && ctrl()).then_some(if again { Chord::Held } else { Chord::Pressed })
}

/// Words the player's input method has finished, for the box that takes text.
pub(crate) fn typed(text: String) {
    if open() {
        tell(Event::Text(text));
    }
}

/// The mouse over the game's window: its clicks and its wheel are the menu's while that is open.
pub(crate) fn pointer(window: HWND, message: u32, wparam: usize, lparam: isize) {
    if !open() {
        return;
    }
    use f1::base::mouse;
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let at = (i32::from(lparam as u16 as i16), i32::from((lparam >> 16) as u16 as i16));
            let mut inside = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: a plain question about the window whose message this is.
            if unsafe { GetClientRect(window, &mut inside) } != 0 {
                mouse::clicked((at, (inside.right, inside.bottom)));
            }
        }
        WM_MOUSEWHEEL => mouse::wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => {}
    }
}

/// The key that went down: of those there are two of, which one.
fn which(wparam: usize, lparam: isize) -> u8 {
    const EXTENDED: isize = 1 << 24;
    const SHIFT: usize = 0x10;
    const CONTROL: usize = 0x11;
    const ALT: usize = 0x12;
    let right = lparam & EXTENDED != 0;
    match wparam {
        // SAFETY: a plain question.
        SHIFT => match unsafe { MapVirtualKeyW((lparam >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK_EX) } {
            0xa1 => 0xa1,
            _ => 0xa0,
        },
        CONTROL => 0xa2 + u8::from(right),
        ALT => 0xa4 + u8::from(right),
        other => other as u8,
    }
}

/// What the menu is asked by the keys that are held, as Darner has them.
fn wanted(keys: &[u8]) -> u32 {
    use leviak_input::program_keys::{self, ADVANCED, MENU};
    let of = |&vk: &u8| match vk {
        _ if program_keys::is(MENU, vk.into()) || program_keys::is(ADVANCED, vk.into()) => f1::TOGGLE,
        0x26 => f1::UP,
        0x28 => f1::DOWN,
        0x25 => f1::LEFT,
        0x27 => f1::RIGHT,
        0x0d => f1::CONFIRM,
        0x1b => f1::BACK,
        0x21 | b'Q' => f1::PREV_PAGE,
        0x22 | 0x09 | b'E' => f1::NEXT_PAGE,
        b' ' => f1::RESET,
        b'F' => f1::RESET_ALL,
        _ => 0,
    };
    keys.iter().map(of).fold(0, |all, one| all | one)
}

/// ... and by a pad.
fn wanted_of_pad(now: &pad::PadState) -> u32 {
    let held = now.buttons;
    let far = |v: f32, less: u32, more: u32| match v {
        ..=-0.5 => less,
        0.5.. => more,
        _ => 0,
    };
    let of = [
        (pad::UP, f1::UP),
        (pad::DOWN, f1::DOWN),
        (pad::LEFT, f1::LEFT),
        (pad::RIGHT, f1::RIGHT),
        (pad::A, f1::CONFIRM),
        (pad::B, f1::BACK),
        (pad::X, f1::RESET),
        (pad::Y, f1::RESET_ALL),
        (pad::LEFT_SHOULDER, f1::PREV_PAGE),
        (pad::RIGHT_SHOULDER, f1::NEXT_PAGE),
    ];
    let buttons = of.iter().filter(|(button, _)| held & button != 0).fold(0, |all, (_, what)| all | what);
    buttons | far(now.left_y, f1::DOWN, f1::UP) | far(now.left_x, f1::LEFT, f1::RIGHT)
}

/// What a wish for the menu means on the achievements' page.
fn there(what: u32) -> Option<Go> {
    let of = [
        (f1::UP, Go::Up),
        (f1::DOWN, Go::Down),
        (f1::LEFT, Go::PageBefore),
        (f1::RIGHT, Go::PageAfter),
        (f1::CONFIRM, Go::Pin),
        (f1::BACK, Go::Back),
        (f1::PREV_PAGE, Go::TabBefore),
        (f1::NEXT_PAGE, Go::TabAfter),
        (f1::RESET, Go::Order),
    ];
    of.into_iter().find(|&(bit, _)| what & bit != 0).map(|(_, go)| go)
}

/// What the thread has.
#[derive(Default)]
struct Panels {
    /// The keys that are held, and the pad's buttons as they were.
    keys: Vec<u8>,
    pad: u32,
    /// The key of a menu was held already.
    toggles: bool,
    /// Whether the window says that a menu of ours is open, and whether it said that a mod's is.
    told: bool,
    mods: bool,
    /// A box in the menu takes text, and the window was told.
    typing: bool,
    /// What the menu was when it was painted last ([`f1::overlay::changed`]).
    menu: u64,
    /// The achievements' page as it was painted last.
    awards: Option<awards::HubView>,
    /// What the pad held there.
    held: u32,
    /// When a direction that is held on a pad counts again on that page.
    again: Option<Instant>,
    /// The map, while it is open.
    map: Option<map::Page>,
    /// The figures: how much of them is painted, and when they are painted anew.
    figures: u8,
    load: Option<Load>,
    overlay: overlay::Overlay,
    next: Option<Instant>,
    notices: Notices,
    /// What limits the frames is painted.
    limits: bool,
    oled: bool,
    /// Pads that come and go, once the game has been seen for a while (they are only found one after the other when it begins).
    watch: PadWatch,
    seen: Option<Instant>,
    /// The frame rate is, while there are no figures.
    rate: Option<overlay::line::Line>,
    /// The panels as they were painted last: the menu, the figures, a notice, what limits the frames, the achievements' page or the frame rate.
    painted: [Option<Arc<Pane>>; 6],
    /// The same for a screen of OLED ([`render::oled`]), each with the one it was made of.
    black: [Option<(Arc<Pane>, Arc<Pane>)>; 6],
    /// The size of the picture they were painted for.
    picture: [u32; 2],
    failed: bool,
}

impl Panels {
    /// How often the menu looks at pads and the mouse while it is open, and at pads that might open it.
    const OPEN: Duration = Duration::from_millis(10);
    const CLOSED: Duration = Duration::from_millis(50);
    /// So long after the first picture the pads that were there from the start have been found.
    const PADS_FOUND: Duration = Duration::from_secs(12);
    /// How often there are new figures.
    const FIGURES: Duration = overlay::EVERY;

    fn run(mut self, heard: &Receiver<Event>) {
        loop {
            let look = if open() { Self::OPEN } else { Self::CLOSED };
            let next = self.next.into_iter().chain(self.notices.until()).min();
            let wait = next.map_or(look, |next| next.saturating_duration_since(Instant::now()).min(look));
            let event = heard.recv_timeout(wait);
            let event = match event {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            self.turn(event, Instant::now());
        }
    }

    fn turn(&mut self, event: Option<Event>, now: Instant) {
        let packed = PICTURE.load(Relaxed);
        let picture = [(packed >> 32) as u32, packed as u32];
        let another = std::mem::replace(&mut self.picture, picture) != picture;
        let figures = FIGURES.load(Relaxed);
        let asked = matches!(event, Some(Event::Menu));
        let of_page = matches!(event, Some(Event::Page));
        let event_key = match event {
            Some(Event::Key { vk, down: true }) => Some((vk, self.keys.contains(&vk))),
            _ => None,
        };
        match event {
            Some(Event::Key { vk, down }) => {
                self.keys.retain(|&held| held != vk);
                if down {
                    self.keys.push(vk);
                }
            }
            Some(Event::Away) => self.keys.clear(),
            Some(Event::Text(text)) => f1::typed(&text),
            _ => {}
        }
        let limits = rows::limits();
        let rate = figures == 0 && rows::fps_line();
        let oled = render::oled::on();
        let another_kind = figures != self.figures || limits != self.limits || rate != self.rate.is_some() || std::mem::replace(&mut self.oled, oled) != oled;
        let figures_due = (figures > 0 || limits || rate) && (another || another_kind || self.next.is_none_or(|next| now >= next));
        let mut map_changed = false;
        if awards_page::is_open() && !OPEN.load(Relaxed) {
            self.ask_awards(event_key, now);
        } else if map::is_open() && !OPEN.load(Relaxed) {
            map_changed = self.ask_map(event_key, picture, now);
        } else {
            self.ask_menu(asked);
        }
        // (Its pictures come later than the page.)
        let awards = awards_page::shown();
        let awards_changed = awards != self.awards || (awards.is_some() && (another || of_page));
        self.awards = awards;
        let menu = f1::overlay::changed();
        let menu_changed = std::mem::replace(&mut self.menu, menu) != menu || another && open();
        if picture[0] != 0 && now.duration_since(*self.seen.get_or_insert(now)) > Self::PADS_FOUND
            && let Some(there) = self.watch.look(now, leviak_input::pad_there)
        {
            let (kind, key) = if there { (Kind::Good, "notice.pad.on") } else { (Kind::Warn, "notice.pad.off") };
            notice::brief_as(kind, leviak_core::i18n::text(key));
        }
        // (Without a picture nobody would see it: it waits.)
        let notice_changed = picture[0] != 0 && (self.notices.turn(now) || another);
        if !menu_changed && !awards_changed && !map_changed && !figures_due && !notice_changed && !another_kind {
            return;
        }
        (self.figures, self.limits) = (figures, limits);
        if rate != self.rate.is_some() {
            (self.rate, self.painted[5]) = (rate.then(Default::default), None);
        }
        if picture[0] == 0 {
            return;
        }
        if menu_changed {
            let began = Instant::now();
            self.painted[0] = f1::overlay::painted((picture[0], picture[1])).map(Arc::new);
            tracing::debug!("panels: the menu is painted in {:.1} ms", began.elapsed().as_secs_f32() * 1000.0);
        }
        if awards_changed {
            self.painted[4] = self.awards.as_ref().and_then(|view| awards::paint(view, picture)).map(Arc::new);
        }
        if notice_changed {
            self.painted[2] = self.notices.pane(picture);
            let lower = self.painted[2].as_ref().map_or(0, |p| p.at[1] + p.size[1]);
            NOTICE_ENDS.store(lower * 1000 / picture[1].max(1), Relaxed);
        }
        if figures == 0 {
            (self.painted[1], self.overlay) = (None, Default::default());
        }
        if !limits {
            self.painted[3] = None;
        }
        if figures < overlay::MEDIUM && !limits {
            self.load = None;
        }
        if figures == 0 && !limits && !rate {
            self.next = None;
        } else if figures_due {
            self.next = Some(now + Self::FIGURES);
            let more = figures >= overlay::MEDIUM;
            let mut numbers = Figures::of_frames(&render::frames::last_minute());
            numbers.shown = render::frames::with_generated();
            numbers.less = render::streamline::less();
            if more || limits {
                self.load.get_or_insert_with(Load::default).fill(&mut numbers, now);
            }
            if let Some(line) = &mut self.rate {
                self.painted[5] = line.pane(&numbers, rows::fps_line_full(), picture);
            }
            let [place, other] = if settings::panel_left() { [Place::Left, Place::Right] } else { [Place::Right, Place::Left] };
            if figures > 0 {
                // (LeVIak's, in the place of Darner's.)
                // (While the menu stands over its corner it is in the other one, if that is free: the figures are what a change is judged by.)
                let asked = overlay::asked(more);
                let mut at = asked.corner.unwrap_or([if settings::panel_left() { overlay::End::Near } else { overlay::End::Far }, overlay::End::Near]);
                if at[0] == overlay::End::Near && !limits && f1::leviak_menu::covers_the_left() {
                    at[0] = overlay::End::Far;
                }
                self.painted[1] = Some(leviak::hud(&numbers, more, picture, settings::panel_scale(), at, &asked));
            }
            if limits {
                // (In the middle it covers neither health nor money. It makes way for the figures.)
                self.painted[3] = self.paint(&limits::page(&numbers, &limits::Also::now()), settings::panel_scale(), &[Place::Top, other, place]);
            }
        }
        // (A notice lies over everything else, the menus too.)
        const ORDER: [usize; 6] = [5, 4, 3, 1, 0, 2];
        let mut panes: Vec<_> = if render::oled::on() {
            for (i, (of, black)) in self.painted.iter().zip(&mut self.black).enumerate() {
                // (The menu and the achievements' page stay in their place, where the mouse finds them.)
                *black = of.as_ref().map(|of| for_oled(of, black.take(), !matches!(i, 0 | 4), picture));
            }
            ORDER.iter().filter_map(|&i| self.black[i].as_ref().map(|(_, black)| black.clone())).collect()
        } else {
            self.black = Default::default();
            ORDER.iter().filter_map(|&i| self.painted[i].clone()).collect()
        };
        // (The map is as large as the picture, and under all of them.)
        if let Some(map) = &self.map {
            panes.splice(0..0, map.panes.iter().cloned());
        }
        let any = !panes.is_empty();
        *lock(&PANES) = panes;
        ANY.store(any, Release);
    }

    /// The menu gets what is held, and does what comes of it.
    fn ask_menu(&mut self, by_pad: bool) {
        let pads = leviak_input::pads_now();
        // (The combination of buttons for it never comes here: `leviak_input` hears it, and keeps it from everyone else.)
        let held = wanted(&keys_for_menu(&self.keys, f1::takes_text())) | wanted_of_pad(&pads) | if by_pad { f1::TOGGLE } else { 0 };
        let new = pads.buttons & !self.pad;
        self.pad = pads.buttons;
        if !self.keys.is_empty() || new != 0 || by_pad {
            f1::from_pad(self.keys.is_empty());
        }
        // One key and a pad open the menu's simple view, another the one with everything; and either goes over to its own while the menu is open.
        let by_key = wanted(&self.keys) & f1::TOGGLE != 0;
        // (Whether it was held before is noted when it is up again, too.)
        let before = std::mem::replace(&mut self.toggles, by_key);
        let fresh = by_key && !before;
        let wide = leviak_input::program_keys::key(leviak_input::program_keys::ADVANCED).is_some_and(|key| self.keys.contains(&key));
        if fresh && f1::menu_open() && wide != f1::leviak_menu::wide() {
            f1::leviak_menu::go_over();
        }
        if held & f1::TOGGLE != 0 && !f1::menu_open() {
            f1::leviak_menu::choose_view(wide);
        }
        self.beside_a_mods_menu();
        f1::follow_files();
        OPEN.store(f1::input_with_state(held, pads.buttons, &self.keys), Relaxed);
        let typing = f1::takes_text();
        if std::mem::replace(&mut self.typing, typing) != typing {
            crate::system::window::takes_text(typing);
        }
    }

    /// A mod's menu and ours are never open together: each says on the window that it is, and the one that was there first closes. (`LeviakModMenu` is
    /// the F2 menu's to set, `LeviakEngineMenu` ours.)
    fn beside_a_mods_menu(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW};
        let Some(window) = crate::system::window::handle().map(|window| window as HWND) else { return };
        // SAFETY: a property of the game's own window, by names that end with a nought; the value is a number.
        unsafe {
            let mods = !GetPropW(window, windows_sys::w!("LeviakModMenu")).is_null();
            if mods && !std::mem::replace(&mut self.mods, mods) {
                f1::close_open();
            }
            self.mods = mods;
            let open = f1::menu_open();
            if std::mem::replace(&mut self.told, open) != open {
                let name = windows_sys::w!("LeviakEngineMenu");
                if open {
                    SetPropW(window, name, 1 as _);
                } else {
                    RemovePropW(window, name);
                }
            }
        }
    }

    /// The map gets what the player does; whether something on it has changed.
    fn ask_map(&mut self, key: Option<(u8, bool)>, picture: [u32; 2], now: Instant) -> bool {
        use f1::base::mouse;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        let pad = leviak_input::pads_now();
        self.pad = pad.buttons;
        let page = match &mut self.map {
            Some(page) => page,
            none => {
                // (What was clicked and turned before was the menu's.)
                mouse::clear_menu_clicks();
                mouse::take_menu_wheel();
                match map::Page::new(&pad, now) {
                    Ok(page) => none.insert(page),
                    Err(why) => {
                        tracing::warn!("map: it cannot be opened: {why}");
                        map::shut();
                        return false;
                    }
                }
            }
        };
        let input = map::Input {
            key: key.filter(|&(_, again)| !again).map(|(vk, _)| vk),
            keys: &self.keys,
            pad,
            clicks: mouse::take_menu_clicks(),
            wheel: mouse::take_menu_wheel(),
            cursor: f1::cursor_part(),
            // SAFETY: a plain question.
            pressed: unsafe { GetAsyncKeyState(VK_LBUTTON.into()) } < 0,
        };
        let changed = page.turn(input, picture, now);
        if !map::is_open() {
            self.map = None;
            // (What closed it is up again: the menu does not hear of it.)
            self.toggles = false;
        }
        changed
    }

    /// The keys and pads on the achievements' page. `key`: one that went down, and whether it was down already.
    fn ask_awards(&mut self, key: Option<(u8, bool)>, now: Instant) {
        const AROUND: u32 = f1::UP | f1::DOWN | f1::LEFT | f1::RIGHT;
        if let Some((vk, again)) = key
            && let Some(what) = there(if vk == 0x08 { f1::BACK } else { wanted(&[vk]) })
            && (!again || wanted(&[vk]) & AROUND != 0)
        {
            awards_page::go(what, false);
        }
        let pads = leviak_input::pads_now();
        let held = wanted_of_pad(&pads);
        // (What was held while the page opened was meant for the game.)
        let before = if self.awards.is_none() { held } else { self.held };
        self.held = held;
        self.pad = pads.buttons;
        let mut what = held & !before;
        if what & AROUND != 0 {
            self.again = Some(now + Duration::from_millis(350));
        } else if held & AROUND == 0 {
            self.again = None;
        } else if self.again.is_some_and(|at| now >= at) {
            self.again = Some(now + Duration::from_millis(90));
            what |= held & AROUND;
        }
        if let Some(what) = there(what) {
            awards_page::go(what, true);
        }
    }

    /// A panel for the picture as it is; `scale`: of the usual size of its text.
    /// `places`: the first of them where it does not cover the figures, or the first.
    fn paint(&mut self, page: &Page, scale: f32, places: &[Place]) -> Option<Arc<Pane>> {
        let [width, height] = self.picture.map(|n| n as f32);
        // Text is a little over a sixtieth of the picture high, and smaller where the panel would not fit.
        let em = (height / 64.0 * scale).min(0.94 * width / page.size[0]).min(0.94 * height / page.size[1]).max(6.0);
        match paint::paint(page, em) {
            Ok((size, texels)) => {
                let figures: Vec<_> = [1, 5].into_iter().filter_map(|n| self.painted[n].as_ref()).map(|pane| (pane.at, pane.size)).collect();
                let at = beside(places, self.picture, size, em.round() as u32, &figures);
                Some(Arc::new(Pane { at, size, texels, glass: None, part_of: None }))
            }
            Err(why) => {
                if !std::mem::replace(&mut self.failed, true) {
                    tracing::warn!("panels: {why}");
                }
                None
            }
        }
    }
}

/// A panel for a screen of OLED: its grounds are black, and one that stands still for hours (`moves`) is a few pixels beside its place. `before`: what
/// was made of the panel that was there last.
fn for_oled(of: &Arc<Pane>, before: Option<(Arc<Pane>, Arc<Pane>)>, moves: bool, picture: [u32; 2]) -> (Arc<Pane>, Arc<Pane>) {
    let at = if moves { render::oled::walk(of.at, of.size, picture) } else { of.at };
    before.filter(|(was, black)| Arc::ptr_eq(was, of) && black.at == at).unwrap_or_else(|| {
        // (Glass lets light through: here it is none, and closed.)
        let closed = |t: u32| if of.glass.is_some() && t >> 24 > 127 { t | 0xff00_0000 } else { t };
        let texels = of.texels.iter().map(|&t| render::oled::black(closed(t))).collect();
        (of.clone(), Arc::new(Pane { at, size: of.size, texels, glass: None, part_of: None }))
    })
}

/// Where something of this size lies in the picture: at the first of `places` where it covers none of `others` (where each begins, and its size), or
/// at the first.
fn beside(places: &[Place], picture: [u32; 2], size: [u32; 2], margin: u32, others: &[([u32; 2], [u32; 2])]) -> [u32; 2] {
    let free = [0, 1].map(|i| picture[i].saturating_sub(size[i]));
    let at = |place: &Place| match place {
        Place::Top => [free[0] / 2, margin.min(free[1])],
        Place::Left => free.map(|n| margin.min(n)),
        Place::Right => [free[0].saturating_sub(margin), margin.min(free[1])],
    };
    let covers = |at: &[u32; 2]| others.iter().any(|(its, much)| (0..2).all(|i| at[i] < its[i] + much[i] && its[i] < at[i] + size[i]));
    places.iter().map(at).find(|at| !covers(at)).unwrap_or_else(|| at(&places[0]))
}

#[derive(Clone, Copy)]
enum Place {
    Left,
    Right,
    /// In the middle, at the upper edge.
    Top,
}

pub(crate) use f1::in_front;

#[cfg(test)]
mod tests {
    use super::{Place, beside};

    #[test]
    fn the_box_of_f2_is_in_the_middle_and_makes_way_for_the_figures() {
        let places = [Place::Top, Place::Left, Place::Right];
        let at = |others: &[([u32; 2], [u32; 2])]| beside(&places, [1920, 1080], [600, 200], 20, others);
        assert_eq!(at(&[]), [660, 20]);
        // Figures in a corner leave the middle free; wide ones, or ones in the middle themselves, do not.
        assert_eq!(at(&[([1600, 20], [300, 400])]), [660, 20]);
        assert_eq!(at(&[([1200, 20], [700, 400])]), [20, 20]);
        assert_eq!(at(&[([800, 20], [300, 40])]), [20, 20]);
        assert_eq!(at(&[([20, 20], [700, 400])]), [1300, 20]);
        // One that ends where the other begins does not cover it.
        assert_eq!(at(&[([1260, 20], [600, 400])]), [660, 20]);
        // Room nowhere: where it would be anyhow.
        assert_eq!(at(&[([0, 0], [1920, 1080])]), [660, 20]);
    }

    #[test]
    fn typing_in_a_text_box_keeps_letters_and_numbers_for_the_box() {
        assert!(super::keys_for_menu(b"P", true).is_empty());
        assert_eq!(super::keys_for_menu(b"P", false), b"P");
        assert_eq!(super::keys_for_menu(&[b'P', 0x26, 0x79], true), [0x26, 0x79], "arrows and function keys still act");
    }

    use super::*;

    #[test]
    fn a_second_press_soon_after_quits() {
        let (mut last, t) = (None, std::time::Instant::now());
        assert!(!quits_now(&mut last, t));
        assert!(quits_now(&mut last, t + QUIT_AGAIN));
        assert!(!quits_now(&mut last, t + QUIT_AGAIN), "it begins anew");
        assert!(!quits_now(&mut last, t + 3 * QUIT_AGAIN), "too late");
    }

    #[test]
    fn keys_and_pads_ask_the_menu() {
        assert_eq!((wanted(&[0x70]), wanted(&[0x26, 0x0d]), wanted(b"W")), (f1::TOGGLE, f1::UP | f1::CONFIRM, 0));
        const RIGHT: isize = 1 << 24;
        assert_eq!([which(0x11, 0), which(0x11, RIGHT), which(0x12, RIGHT), which(b'Q'.into(), RIGHT)], [0xa2, 0xa3, 0xa5, b'Q']);
        // (The left and the right one have places of their own on every keyboard.)
        assert_eq!([which(0x10, 0x2a << 16), which(0x10, 0x36 << 16)], [0xa0, 0xa1]);
        // Without the thread nobody would close it again.
        assert!([0x70, 0x79].iter().all(|&key| !message(WM_KEYDOWN, key, 0)) && !open());
        asked(Asked::Menu);
        assert!(!open());
    }

    #[test]
    fn a_pad_that_comes_or_goes_is_said_once_it_lasts() {
        let (mut watch, t) = (PadWatch::default(), Instant::now());
        let mut look = |ms, there| watch.look(t + Duration::from_millis(ms), || there);
        // What is there from the start is no news, nor is one that is lost for a moment.
        assert_eq!([look(0, true), look(100, false), look(600, false), look(1200, true)], [None; 4]);
        assert_eq!([look(2000, false), look(2600, false), look(3200, false), look(3800, false)], [None, None, Some(false), None]);
        assert_eq!([look(5000, true), look(6000, true)], [None, Some(true)]);
    }

    #[test]
    fn ctrl_f12_makes_a_bundle_once_and_f12_alone_stays_the_screenshot() {
        const F12: usize = 0x7B;
        assert_eq!(bundle_chord(F12, || true, false), Some(Chord::Pressed));
        assert_eq!(bundle_chord(F12, || true, true), Some(Chord::Held), "held: still ours, and nothing more is made");
        assert_eq!(bundle_chord(F12, || false, false), None);
        assert_eq!(bundle_chord(0x70, || true, false), None);
    }

    #[test]
    fn a_pad_goes_through_the_menu() {
        let of = |buttons, left_x, left_y| wanted_of_pad(&pad::PadState { buttons, left_x, left_y, ..Default::default() });
        assert_eq!([of(pad::A, 0.0, 0.9), of(0, -0.7, 0.3)], [f1::CONFIRM | f1::UP, f1::LEFT]);
    }
}
