//! What the player sees while the picture stands still because the driver has pipelines to make: where a world is entered for the first time, one frame
//! waits for hundreds. The renderer cannot say so itself, for it draws nothing then. So this is a small window of its own over the game's, with a
//! thread of its own ([`turns`]). It hears neither keys nor pointer, and never comes to the front.
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::leviak::card::{self, Card, Kind};
use super::leviak::scene::Scene;
use super::f1::i18n;
use super::waiting;

/// How often it is looked how far it is.
pub(crate) const LOOK: Duration = Duration::from_millis(250);
/// So many looks in a row draws waited before the window comes, and none did before it goes.
const COMES: u32 = 4;
const GOES: u32 = 4;

/// Whether the player wants to be told.
static TELLS: AtomicBool = AtomicBool::new(true);

pub(crate) fn tell(on: bool) {
    TELLS.store(on, Relaxed);
}

pub(crate) fn tells() -> bool {
    TELLS.load(Relaxed)
}

/// What the renderer knows, each from the start on but the first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Counts {
    /// Threads of the engine's whose draw waits for its pipeline now.
    pub standing: u64,
    /// How long draws waited, in microseconds (each when its wait is over).
    pub waited: u64,
    /// Pipelines the driver compiled, and those it only had to be given back.
    pub compiled: u64,
    pub loaded: u64,
    /// Asked for and not there yet.
    pub pending: u64,
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Says {
    /// They are compiled. Else they are there already, and only go to the card.
    builds: bool,
    done: u64,
    pending: u64,
    /// How much of what is known by now is done, in thousandths. (More may be asked for meanwhile: it never goes back, and is never all.)
    part: u16,
    /// The minutes it still takes at the pace so far, once there is enough of it to go by.
    minutes: Option<u64>,
}

#[derive(Default)]
struct Looks {
    last: Counts,
    /// What was there when draws began to wait.
    began: Counts,
    /// Looks in a row of which draws waited in each, and in none.
    waits: u32,
    quiet: u32,
    /// Looks since they began to wait.
    since: u32,
    shown: Option<Says>,
}

/// The minutes left (rounded up) when so much is done after so many looks and so much is not. None before three seconds and a twentieth of it: the
/// slow ones often come first.
fn minutes(done: u64, pending: u64, looks: u32) -> Option<u64> {
    let known = looks >= 12 && done >= 10 && pending > 0 && done * 20 >= done + pending;
    known.then(|| (u64::from(looks) * LOOK.as_millis() as u64 * pending / done).div_ceil(60_000).max(1))
}

impl Looks {
    /// One look: what is to be seen now, if anything.
    fn look(&mut self, now: Counts) -> Option<Says> {
        // (Of short waits, as there are during play now and then, half of the time has to come together.)
        let waits = now.standing > 0 || now.waited - self.last.waited >= LOOK.as_micros() as u64 / 2;
        if waits {
            if self.waits == 0 && self.shown.is_none() {
                (self.began, self.since) = (self.last, 0);
            }
            (self.waits, self.quiet) = (self.waits + 1, 0);
        } else {
            (self.waits, self.quiet) = (0, self.quiet + 1);
        }
        self.since += 1;
        let (compiled, loaded) = (now.compiled - self.last.compiled, now.loaded - self.last.loaded);
        self.last = now;
        if self.waits >= COMES || (self.shown.is_some() && self.quiet < GOES) {
            // (One that takes long counts as compiled: what is there already never does.)
            let builds = if compiled + loaded == 0 { self.shown.is_none_or(|s| s.builds) } else { compiled > 0 };
            let (done, pending) = (now.compiled + now.loaded - self.began.compiled - self.began.loaded, now.pending);
            let part = (done * 1000 / (done + pending).max(1)).min(990) as u16;
            self.shown = Some(Says { builds, done, pending, part: part.max(self.shown.map_or(0, |s| s.part)), minutes: minutes(done, pending, self.since) });
        } else {
            self.shown = None;
        }
        self.shown
    }
}

/// How wide it is, in the units of LeVIak's cards: the same whatever it says, for its numbers change.
const WIDE: f32 = 520.0;

/// The card that says it, like every other notice.
fn notice(says: Says, s: f32) -> Scene {
    let mut foot = if says.pending > 0 { i18n::format("building.left", &[&says.done, &says.pending]) } else { i18n::format("building.done", &[&says.done]) };
    let left = match says.minutes {
        _ if says.pending == 0 => None,
        None => Some(i18n::text("deluxe.wait.unknown").to_owned()),
        Some(1) => Some(i18n::text("deluxe.wait.minute").to_owned()),
        Some(n) => Some(i18n::format("deluxe.wait.minutes", &[&n])),
    };
    left.iter().for_each(|left| foot += &format!("  \u{b7}  {left}"));
    let head = i18n::text(if says.builds { "building.build" } else { "building.load" });
    Card { kind: Kind::Work, head, text: i18n::text("building.why"), foot: &foot, part: Some(f32::from(says.part) / 1000.0) }.scene(s, Some(WIDE))
}

/// Paints it, and puts it over the game's window where notices are: below one that is seen now, which stands still in the picture with everything else.
fn show(window: HWND, says: Says) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain question, with room for the answer.
    unsafe { GetWindowRect(crate::system::window::handle().map_or(null_mut(), |w| w as HWND), &mut r) };
    let game = [(r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32];
    let s = card::scale(game);
    let (size, texels) = card::texels(&notice(says, s), s);
    let [x, y] = card::place(game, size);
    let below = super::NOTICE_ENDS.load(Relaxed) * game[1] / 1000;
    let y = if below > 0 { below + (10.0 * s) as u32 } else { y };
    waiting::lay(window, Ok((size, texels)));
    // SAFETY: this thread's window.
    unsafe {
        SetWindowPos(window, null_mut(), r.left + x as i32, r.top + y as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        ShowWindow(window, SW_SHOWNOACTIVATE);
    }
}
/// Looks for ever, and shows and hides the window. `each` is asked at every look.
pub(crate) fn turns(each: &mut dyn FnMut() -> Counts) -> ! {
    let mut looks = Looks::default();
    let mut window: Option<HWND> = None;
    let mut painted: Option<Says> = None;
    let mut since = std::time::Instant::now();
    loop {
        std::thread::sleep(LOOK);
        let says = looks.look(each()).filter(|_| tells() && in_front());
        if let (Some(says), None) = (says, window) {
            window = make();
            painted = None;
            since = std::time::Instant::now();
            tracing::info!("the picture waits for pipelines: the player is told so ({} so far)", says.done);
        }
        let Some(w) = window else { continue };
        match says {
            Some(says) if painted != Some(says) => {
                painted = Some(says);
                show(w, says);
            }
            Some(_) => {}
            None => {
                // SAFETY: as above.
                unsafe { DestroyWindow(w) };
                window = None;
                let (done, builds) = painted.map_or((0, false), |s| (s.done, s.builds));
                let what = if builds { "compiled" } else { "given back by the driver" };
                tracing::info!("the picture waits no longer: the player was told so for {:.1} s ({done} pipelines, the last ones {what})", since.elapsed().as_secs_f32());
            }
        }
        // SAFETY: messages for this thread's windows, with room for one.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }
}

/// Whether the player looks at the game. (Windows puts one of its own in the place of a window that has not answered for a while.)
fn in_front() -> bool {
    // SAFETY: plain questions, with room for the answer.
    unsafe {
        let front = GetForegroundWindow();
        let mut class = [0u16; 16];
        let n = GetClassNameW(front, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        !front.is_null() && (crate::system::window::handle() == Some(front as usize) || String::from_utf16_lossy(&class[..n]) == "Ghost")
    }
}

fn make() -> Option<HWND> {
    let class: Vec<u16> = "leviak-building".encode_utf16().chain([0]).collect();
    // SAFETY: plain creations, with texts that have an end; the window belongs to this thread.
    unsafe {
        let module = GetModuleHandleW(null());
        let of = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        // (It may be there from the last time.)
        RegisterClassExW(&of);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(crate::system::window::handle().map_or(null_mut(), |w| w as HWND), &mut r);
        let more = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let window = CreateWindowExW(more, class.as_ptr(), class.as_ptr(), WS_POPUP, r.left, r.top, 1, 1, null_mut(), null_mut(), module, null());
        (!window.is_null()).then_some(window)
    }
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: as Windows gave them.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_when_the_picture_stands_and_goes_when_that_is_over() {
        let mut l = Looks::default();
        let quiet = Counts { waited: 9_000_000, compiled: 10, loaded: 50, standing: 0, pending: 0 };
        l.last = quiet;
        assert_eq!(l.look(quiet), None);
        // A short wait, as during play, is not worth a window.
        let waits = Counts { standing: 1, ..quiet };
        assert_eq!([l.look(waits), l.look(waits), l.look(quiet)], [None; 3]);
        // A long one is, and what is only given back is not called building.
        assert_eq!([l.look(waits), l.look(waits), l.look(waits)], [None; 3]);
        assert_eq!(l.look(Counts { compiled: 13, ..waits }), Some(Says { builds: true, done: 3, pending: 0, part: 990, minutes: None }));
        assert_eq!(l.look(Counts { compiled: 13, loaded: 90, ..waits }), Some(Says { builds: false, done: 43, pending: 0, part: 990, minutes: None }));
        // A moment between two waits does not take it away.
        let after = Counts { compiled: 13, loaded: 90, ..quiet };
        assert!([l.look(after), l.look(after), l.look(after)].iter().all(Option::is_some));
        assert_eq!(l.look(after), None);
        // Many short ones after another count like a long one.
        let mut now = after;
        for n in 1..=COMES {
            now.waited += 200_000;
            assert_eq!(l.look(now).is_some(), n == COMES);
        }
    }

    #[test]
    fn it_says_how_far_it_is_and_only_what_it_knows() {
        let mut l = Looks::default();
        let mut now = Counts { standing: 1, pending: 900, ..Counts::default() };
        let mut said = Vec::new();
        for _ in 0..20 {
            (now.compiled, now.pending) = (now.compiled + 10, now.pending - 10);
            said.extend(l.look(now));
        }
        // Three seconds go by before a time is said, and the bar only goes on.
        assert_eq!(said[0].minutes, None);
        assert_eq!(said.last().map(|s| (s.done, s.pending, s.part, s.minutes)), Some((200, 700, 222, Some(1))));
        assert!(said.windows(2).all(|two| two[0].part <= two[1].part));
        // More that is asked for does not take the bar back, and at a slow pace minutes are said.
        now.pending = 9_000;
        assert_eq!(l.look(now).map(|s| s.part), Some(222));
        assert_eq!([minutes(100, 1900, 240), minutes(99, 1901, 240), minutes(9, 1, 240), minutes(100, 0, 240)], [Some(19), None, None, None]);
    }

    #[test]
    fn it_says_which_of_the_two_it_is() {
        for builds in [true, false] {
            let says = Says { builds, done: 312, pending: 1204, part: 205, minutes: Some(3) };
            let text = notice(says, 1.0).texts();
            assert!(text.contains("312") && text.contains('3') && !text.contains("building."), "{text}");
        }
    }
}
