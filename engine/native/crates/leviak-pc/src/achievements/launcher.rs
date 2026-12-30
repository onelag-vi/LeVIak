//! The launcher keeps the achievements as well, with its own names, icons and sound. At the port it says (`LEVIAK_ACHIEVEMENTS_PORT`) it is told each
//! step the game counts, and from there it tells this process the whole list and then what changed, one a line (LeVIak's `engine/achievements.rs`):
//! what it had before is taken over here, and the pop-up of an unlock is shown when it says so.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use leviak_core::i18n;

use super::{NOW, WORTH, heard_by_launcher, tell_launcher};
use crate::panels;

/// The one worth no gamerscore, which asks for all the others. (The game itself has none of that number.)
const LAST: u32 = 1000;
const PATIENCE: Duration = Duration::from_secs(3);

/// Whether it follows: it shows the unlocks then.
static FOLLOWS: AtomicBool = AtomicBool::new(false);
/// The icons' path data, by number from 1 on.
static GLYPHS: Mutex<[Option<&'static str>; WORTH.len()]> = Mutex::new([None; WORTH.len()]);

fn port() -> Option<u16> {
    std::env::var("LEVIAK_ACHIEVEMENTS_PORT").ok()?.trim().parse().ok().filter(|&port| port != 0)
}

pub(super) fn follows() -> bool {
    FOLLOWS.load(Relaxed)
}

/// Whether the page has its icons from there.
pub(super) fn has_icons() -> bool {
    GLYPHS.lock().unwrap_or_else(PoisonError::into_inner).iter().any(Option::is_some)
}

/// Follows its list on a thread of its own, if there is a launcher.
pub(super) fn begin(file: &Path) {
    let Some(port) = port() else { return };
    let file = file.to_owned();
    let work = move || {
        if let Err(why) = follow(port, &file) {
            tracing::warn!("achievements: the launcher's list was lost: {why}");
        }
        FOLLOWS.store(false, Relaxed);
    };
    if let Err(why) = std::thread::Builder::new().name("pc-achievements-launcher".into()).spawn(work) {
        tracing::warn!("achievements: no thread for the launcher's list: {why}");
    }
}

/// Tells it that `number` is at `percent`.
pub(super) fn tell(number: u32, percent: u32) {
    let Some(port) = port() else { return };
    let body = format!("{{\"achievements\":[{{\"id\":\"{number}\",\"percentComplete\":{percent}}}]}}");
    if let Err(why) = post(port, &body) {
        tracing::warn!("achievements: the launcher was not told: {why}");
    }
}

fn post(port: u16, body: &str) -> io::Result<()> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(format!("POST /achievements HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes())?;
    let mut said = String::new();
    BufReader::new(stream.take(1 << 12)).read_line(&mut said)?;
    // (304: it had that already.)
    if matches!(said.split(' ').nth(1), Some("200" | "304")) { Ok(()) } else { Err(io::Error::other(said.trim().to_owned())) }
}

fn follow(port: u16, file: &Path) -> io::Result<()> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.write_all(b"GET /leviak/watch HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")?;
    let mut lines = BufReader::new(stream).lines();
    let status = lines.next().transpose()?.unwrap_or_default();
    if status.split(' ').nth(1) != Some("200") {
        return Err(io::Error::other(status));
    }
    for head in lines.by_ref() {
        if head?.is_empty() {
            break;
        }
    }
    let mut got = Vec::new();
    for line in lines {
        let line = line?;
        if line == "all" {
            FOLLOWS.store(true, Relaxed);
            tracing::info!("achievements: the launcher has {} of them, {} got", got.len(), got.iter().filter(|one: &&One| one.percent >= 100).count());
            take_over(&got, file);
            pictures();
        } else if let Some((news, one)) = read(&line) {
            match news {
                "new" => announce(&one),
                "has" => {
                    if let Some(place) = GLYPHS.lock().unwrap_or_else(PoisonError::into_inner).get_mut((one.number as usize).wrapping_sub(1)) {
                        *place = Some(one.glyph);
                    }
                    got.push(one);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

struct One {
    number: u32,
    gamerscore: u32,
    percent: u32,
    /// When it was got, in seconds since 1970; nought: not yet.
    at: u64,
    name: String,
    glyph: &'static str,
}

/// A line's kind (`has` in the list, `set` for a step, `new` for an unlock to show) and its achievement.
fn read(line: &str) -> Option<(&str, One)> {
    let [kind, number, gamerscore, _, percent, when, name, _, glyph]: [&str; 9] = line.split('\t').collect::<Vec<_>>().try_into().ok()?;
    let percent = percent.parse::<u32>().ok()?.min(100);
    let at = if percent == 100 { moment(when).unwrap_or(1) } else { 0 };
    let one = One { number: number.parse().ok()?, gamerscore: gamerscore.parse().ok()?, percent, at, name: name.into(), glyph: kept(glyph) };
    Some((kind, one))
}

/// `20/12/2026 14:16` as seconds since 1970. (Its day is all that is shown of it.)
fn moment(text: &str) -> Option<u64> {
    let mut numbers = text.split(['/', ' ', ':', '-']).map(|n| n.parse::<i64>().ok());
    let mut next = || numbers.next()?;
    let (day, month, year, hour, minute) = (next()?, next()?, next()?, next()?, next()?);
    // Howard Hinnant's count of days.
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let within = year.rem_euclid(400);
    let days = year.div_euclid(400) * 146_097 + within * 365 + within / 4 - within / 100 + of_year - 719_468;
    u64::try_from(days * 86_400 + hour * 3_600 + minute * 60).ok()
}

/// `glyph` for as long as the process runs: each is kept once.
fn kept(glyph: &str) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = all.iter().find(|known| **known == glyph) {
        return known;
    }
    let new: &'static str = Box::leak(glyph.to_owned().into_boxed_str());
    all.push(new);
    new
}

/// What the launcher had before counts here too, and it hears of what it has not: each the further of the two.
fn take_over(all: &[One], file: &Path) {
    let mut behind = Vec::new();
    {
        let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(progress) = &mut *now else { return };
        let before = progress.clone();
        for one in all.iter().filter(|one| one.number != LAST) {
            progress.apply(one.number, one.percent, one.at);
            if let Some(percent) = progress.percent(one.number).filter(|&percent| percent > one.percent) {
                behind.push((one.number, percent));
            }
        }
        if *progress != before
            && let Err(e) = progress.write(file)
        {
            tracing::warn!("achievements: not kept in {}: {e}", file.display());
        }
    }
    behind.into_iter().for_each(|(number, percent)| heard_by_launcher(number, percent));
    tell_launcher(file);
    panels::page_changed();
}

/// The page's pictures: the icons on their ground.
fn pictures() {
    use panels::{awards, leviak};
    let glyphs = *GLYPHS.lock().unwrap_or_else(PoisonError::into_inner);
    awards::set_icons(glyphs.iter().map(|glyph| glyph.map(|glyph| leviak::badge(glyph, awards::ICON_SIDE))).collect());
    panels::page_changed();
}

fn announce(one: &One) {
    let head = i18n::text(if one.number == LAST { "note.achievement.last" } else { "note.achievement" });
    panels::notice::award(head, one.name.clone(), one.gamerscore, one.glyph);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "has\t1\t5\t1\t100\t20/12/2026 14:16\tVivendo no para\u{ed}so\tTermine a miss\u{e3}o.\tM6 6L18 18";

    #[test]
    fn a_line_is_read_whole_or_not_at_all() {
        let (kind, one) = read(LINE).unwrap();
        assert_eq!((kind, one.number, one.gamerscore, one.percent, one.name.as_str()), ("has", 1, 5, 100, "Vivendo no para\u{ed}so"));
        assert_eq!(one.at, 1_797_776_160);
        assert!(std::ptr::eq(one.glyph, read(LINE).unwrap().1.glyph));
        for bad in ["", "all", "has\t1\t5", "has\tx\t5\t0\t0\t\ta\tb\tM1 1", "has\t1\t5\t0\t0\t\ta\tb\tM1 1\tmore"] {
            assert!(read(bad).is_none(), "{bad}");
        }
        assert_eq!([moment("01/01/1970 00:00"), moment("29/02/2000 00:00"), moment(""), moment("x/y")], [Some(0), Some(951_782_400), None, None]);
    }

    /// Against a launcher of the test's own.
    #[test]
    fn a_step_is_told_as_the_game_tells_the_console() {
        let door = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = door.local_addr().unwrap().port();
        let launcher = std::thread::spawn(move || {
            let mut said = Vec::new();
            for answer in ["200 OK", "304 Not Modified", "500 No"] {
                let (mut client, _) = door.accept().unwrap();
                let mut lines = BufReader::new(client.try_clone().unwrap());
                let mut long = 0;
                loop {
                    let mut line = String::new();
                    lines.read_line(&mut line).unwrap();
                    long = line.strip_prefix("Content-Length: ").map_or(long, |n| n.trim().parse().unwrap());
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; long];
                lines.read_exact(&mut body).unwrap();
                said.push(String::from_utf8(body).unwrap());
                client.write_all(format!("HTTP/1.1 {answer}\r\n\r\n").as_bytes()).unwrap();
            }
            said
        });
        assert!(post(port, "one").is_ok() && post(port, "two").is_ok() && post(port, "three").is_err());
        assert_eq!(launcher.join().unwrap(), ["one", "two", "three"]);
    }
}
