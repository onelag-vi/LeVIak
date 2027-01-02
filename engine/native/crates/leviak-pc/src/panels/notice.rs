//! Words that come over the picture by themselves for a few seconds: an achievement, a picture taken. All of them on the one card
//! ([`super::leviak::card`]), one at a time, in the middle near the upper edge: the map, the subtitles and the panels in the corners stay free.
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) use super::leviak::card::Kind;
use super::leviak::card::{self, Card};
use super::leviak::unlock;
use super::{Event, Pane, lock, tell};

/// How long each is seen.
const STAYS: Duration = Duration::from_secs(6);
/// How long one is seen that says why the game may not go on: it can come while somebody waits for the game to begin and looks away.
const LASTS: Duration = Duration::from_secs(40);
/// How long what a key just did is seen.
const BRIEF: Duration = Duration::from_millis(1800);
/// So many may wait; what comes then is only in the log.
const MOST: usize = 16;

/// What one says: a line in small letters, and what it is about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Notice {
    kind: Kind,
    /// (Nothing: only the text, and for a shorter time.)
    head: String,
    text: String,
    stays: Duration,
    /// An achievement's own pop-up: its gamerscore and its icon.
    award: Option<(u32, &'static str)>,
}

static WAITING: Mutex<VecDeque<Notice>> = Mutex::new(VecDeque::new());
static AT_ONCE: Mutex<Option<Notice>> = Mutex::new(None);

/// Shows it as soon as those before it have been seen. From any thread; it does not wait.
pub(crate) fn show(head: impl Into<String>, text: impl Into<String>) {
    show_as(Kind::Info, head, text);
}

/// The same for another kind than what is only good to know.
pub(crate) fn show_as(kind: Kind, head: impl Into<String>, text: impl Into<String>) {
    put(Notice { kind, head: head.into(), text: text.into(), stays: STAYS, award: None });
}

/// An achievement was got: the pop-up with its gamerscore, its name and its icon.
pub(crate) fn award(head: impl Into<String>, name: impl Into<String>, gamerscore: u32, glyph: &'static str) {
    put(Notice { kind: Kind::Award, head: head.into(), text: name.into(), stays: unlock::long(), award: Some((gamerscore, glyph)) });
}

/// The same for what may keep the game from going on: it is seen for longer.
pub(crate) fn lasting(kind: Kind, head: impl Into<String>, text: impl Into<String>) {
    put(Notice { kind, head: head.into(), text: text.into(), stays: LASTS, award: None });
}

/// The same for as long as what it asks for is waited for.
pub(crate) fn asking(kind: Kind, head: impl Into<String>, text: impl Into<String>, stays: Duration) {
    put(Notice { kind, head: head.into(), text: text.into(), stays, award: None });
}

/// Whether one waits to be seen. (One may come before there is anybody to show it.)
pub(super) fn waits() -> bool {
    !lock(&WAITING).is_empty()
}

fn put(notice: Notice) {
    tracing::info!("notice: {}: {}", notice.head, notice.text);
    let mut waiting = lock(&WAITING);
    // (Said already and not seen yet: once is enough.)
    if waiting.len() < MOST && !waiting.contains(&notice) {
        waiting.push_back(notice);
        drop(waiting);
        tell(Event::Changed);
    }
}

/// Shows what a key just did, at once and in the place of what is seen: that comes again afterwards, unless it was one of these.
pub(crate) fn brief(text: &str) {
    brief_as(Kind::Good, text);
}

pub(crate) fn brief_as(kind: Kind, text: &str) {
    tracing::info!("notice: {text}");
    *lock(&AT_ONCE) = Some(Notice { kind, head: String::new(), text: text.into(), stays: BRIEF, award: None });
    tell(Event::Changed);
}

/// The one that is seen, and until when.
#[derive(Default)]
pub(super) struct Notices {
    now: Option<(Notice, Instant)>,
    /// Which step of an achievement's pop-up is painted.
    step: usize,
}

impl Notices {
    /// When something else is to be seen.
    pub(super) fn until(&self) -> Option<Instant> {
        self.now.as_ref().map(|(notice, until)| match notice.award {
            Some(_) => (*until).min(*until - notice.stays + unlock::at(self.since(Instant::now())).2),
            None => *until,
        })
    }

    /// How long the one that is seen has been there.
    fn since(&self, now: Instant) -> Duration {
        self.now.as_ref().map_or(Duration::ZERO, |(notice, until)| notice.stays.saturating_sub(until.saturating_duration_since(now)))
    }

    /// Goes on to the next one when it is time. Whether another is seen now, or none any more.
    pub(super) fn turn(&mut self, now: Instant) -> bool {
        let at_once = lock(&AT_ONCE).take();
        let mut waiting = lock(&WAITING);
        if let Some(brief) = at_once {
            self.interrupt(brief, &mut waiting, now);
            return true;
        }
        self.turn_with(&mut waiting, now)
    }

    fn interrupt(&mut self, brief: Notice, waiting: &mut VecDeque<Notice>, now: Instant) {
        if let Some((seen, until)) = self.now.replace((brief, now + BRIEF))
            && !seen.head.is_empty()
            && now < until
        {
            waiting.push_front(seen);
        }
    }

    fn turn_with(&mut self, waiting: &mut VecDeque<Notice>, now: Instant) -> bool {
        if let Some((notice, until)) = &self.now
            && now < *until
        {
            let step = if notice.award.is_some() { unlock::at(self.since(now)).0 } else { 0 };
            return std::mem::replace(&mut self.step, step) != step;
        }
        self.step = 0;
        let before = self.now.take().is_some();
        self.now = waiting.pop_front().map(|notice| {
            let until = now + notice.stays;
            (notice, until)
        });
        before || self.now.is_some()
    }

    /// The one that is seen as it lies over a picture of this size. (Painted once for as long as it is seen.)
    pub(super) fn pane(&self, picture: [u32; 2]) -> Option<Arc<Pane>> {
        let (notice, _) = self.now.as_ref()?;
        let s = card::scale(picture);
        if let Some((gamerscore, glyph)) = notice.award {
            let open = unlock::at(self.since(Instant::now())).1;
            let (size, texels) = unlock::texels(&unlock::panel(&notice.head, gamerscore, &notice.text, glyph, open), s);
            return Some(Arc::new(Pane { at: card::place(picture, size), size, texels, glass: None, part_of: None }));
        }
        let scene = Card { kind: notice.kind, head: &notice.head, text: &notice.text, ..Card::default() }.scene(s, None);
        let (size, texels) = card::texels(&scene, s);
        Some(Arc::new(Pane { at: card::place(picture, size), size, texels, glass: None, part_of: None }))
    }

    #[cfg(test)]
    fn text(&self) -> Option<[&str; 2]> {
        self.now.as_ref().map(|(notice, _)| [&*notice.head, &*notice.text])
    }
}

/// A notice as it is painted, for a test to look at.
#[cfg(test)]
pub(super) fn sample((head, text): (String, String)) -> ([u32; 2], Vec<u32>) {
    let mut waiting = VecDeque::from([Notice { kind: Kind::Good, head, text, stays: STAYS, award: None }]);
    let mut notices = Notices::default();
    notices.turn_with(&mut waiting, Instant::now());
    let pane = notices.pane([1920, 1080]).unwrap();
    (pane.size, pane.texels.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(head: &str, text: &str) -> Notice {
        Notice { kind: Kind::Info, head: head.into(), text: text.into(), stays: if head.is_empty() { BRIEF } else { STAYS }, award: None }
    }

    #[test]
    fn one_after_the_other_each_for_its_time() {
        let mut waiting = VecDeque::from([of("head", "first"), of("head", "second")]);
        let (mut notices, t) = (Notices::default(), Instant::now());
        assert!(notices.pane([1920, 1080]).is_none());
        assert!(notices.turn_with(&mut waiting, t));
        assert_eq!(notices.text(), Some(["head", "first"]));
        assert!(!notices.turn_with(&mut waiting, t + STAYS / 2));
        assert!(notices.turn_with(&mut waiting, t + STAYS));
        assert_eq!(notices.text(), Some(["head", "second"]));
        assert!(notices.turn_with(&mut waiting, t + 2 * STAYS));
        assert!(notices.text().is_none() && !notices.turn_with(&mut waiting, t + 3 * STAYS));
        // One that matters more is still there when others would be gone.
        waiting.push_back(Notice { stays: LASTS, ..of("head", "third") });
        assert!(notices.turn_with(&mut waiting, t + 4 * STAYS));
        assert!(!notices.turn_with(&mut waiting, t + 6 * STAYS) && notices.text() == Some(["head", "third"]));
        assert!(notices.turn_with(&mut waiting, t + 4 * STAYS + LASTS) && notices.text().is_none());
    }

    #[test]
    fn an_achievement_is_painted_step_by_step() {
        let award = Notice { kind: Kind::Award, stays: unlock::long(), award: Some((5, "M4 4L20 20")), ..of("head", "name") };
        let mut waiting = VecDeque::from([award]);
        let (mut notices, t) = (Notices::default(), Instant::now());
        assert!(notices.turn_with(&mut waiting, t) && !notices.turn_with(&mut waiting, t));
        let mut painted = 0;
        for ms in 0..unlock::long().as_millis() as u64 {
            painted += usize::from(notices.turn_with(&mut waiting, t + Duration::from_millis(ms)));
        }
        assert_eq!(painted, 16, "the way out, open, the way back, the mark");
        assert!(notices.turn_with(&mut waiting, t + unlock::long()) && notices.text().is_none());
    }

    #[test]
    fn what_a_key_did_is_seen_at_once_and_the_last_of_it_only() {
        let mut waiting = VecDeque::from([of("head", "first")]);
        let (mut notices, t) = (Notices::default(), Instant::now());
        notices.turn_with(&mut waiting, t);
        notices.interrupt(of("", "on"), &mut waiting, t + STAYS / 2);
        notices.interrupt(of("", "off"), &mut waiting, t + STAYS / 2);
        assert_eq!(notices.text(), Some(["", "off"]));
        assert!(!notices.turn_with(&mut waiting, t + STAYS / 2 + BRIEF / 2));
        assert!(notices.turn_with(&mut waiting, t + STAYS / 2 + BRIEF));
        assert_eq!(notices.text(), Some(["head", "first"]));
    }

    /// Whatever it says and on whatever screen, it lies near the upper edge and leaves the map, the subtitles and the corners alone.
    #[test]
    fn it_is_never_over_the_map_or_the_subtitles() {
        let long = "Its shader cache is off, so every start is slow. Turn it on in the driver's settings. ".repeat(4);
        for picture in [[1280, 720], [1920, 1080], [3440, 1440], [5120, 1440], [3840, 2160]] {
            for (head, text) in [("Graphics driver", long.as_str()), ("", "First person")] {
                let notices = Notices { now: Some((of(head, text), Instant::now())), step: 0 };
                let pane = notices.pane(picture).unwrap();
                assert_eq!(pane.texels.len(), (pane.size[0] * pane.size[1]) as usize);
                assert!(pane.at[1] + pane.size[1] < picture[1] / 4, "{picture:?}: {:?} {:?}", pane.at, pane.size);
                assert!(pane.at[0] > picture[0] / 5 && pane.at[0] + pane.size[0] < picture[0] - picture[0] / 5, "{picture:?}: {:?} {:?}", pane.at, pane.size);
            }
        }
    }
}
