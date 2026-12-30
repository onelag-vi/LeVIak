//! The achievements service, for a title on an engine of its own: the engine sends the title's requests to a port here,
//! on this PC only, and the launcher answers them and keeps what is unlocked, as it does when it runs the title itself.
//! At [`WATCH`] the engine itself follows the list, for its menu and the pop-up it draws.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use leviak_win32::achievements::{self as kept, AchievementView};

/// More than the title ever sends about its achievements.
const MOST: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(10);

/// Where the engine follows the list: every achievement, a line each, the line `all`, then each one the title moves, for
/// as long as the title runs.
const WATCH: &str = "/leviak/watch";
/// From one unlock shown to the next: the engine's pop-up is gone by then.
const POPUP: Duration = Duration::from_millis(6800);
/// How often a watch looks whether the service is over.
const LOOK: Duration = Duration::from_millis(500);

/// Answers while it lives.
pub struct Service {
    port: u16,
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What the service answers with.
struct Desk {
    /// The title's requests: verb and body to status and text.
    answer: Box<dyn Fn(&str, &[u8]) -> (u16, String) + Send + Sync>,
    list: Box<dyn Fn() -> Vec<AchievementView> + Send + Sync>,
    watch: Box<dyn Fn() -> Receiver<AchievementView> + Send + Sync>,
    /// Whether an unlock is shown in the game, with its sound.
    popups: bool,
    popup: Duration,
}

impl Service {
    /// Keeps the achievements of `profile`, named in the language of `portuguese`.
    pub fn start(profile: Option<&str>, popups: bool, portuguese: bool) -> io::Result<Self> {
        kept::set_active_profile(profile);
        kept::set_portuguese(portuguese);
        // The launcher's own pop-up is for the picture it draws itself; here the engine draws both.
        kept::set_popups(false);
        if popups {
            leviak_hle::modules::audio::sink::install_achievement_chime();
        }
        let folder = leviak_core::paths::state_home();
        Self::answering(Desk {
            answer: Box::new(move |verb, body| kept::xsapi_request(&folder, verb, body)),
            list: Box::new(kept::list_for_active_profile),
            watch: Box::new(kept::watch),
            popups,
            popup: POPUP,
        })
    }

    fn answering(desk: Desk) -> io::Result<Self> {
        let desk = Arc::new(desk);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let over = Arc::new(AtomicBool::new(false));
        let ended = over.clone();
        let thread = std::thread::Builder::new().name("leviak achievements".into()).spawn(move || {
            for client in listener.incoming() {
                if ended.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(client) = client else { continue };
                let (desk, over) = (desk.clone(), ended.clone());
                let _ = std::thread::Builder::new().name("leviak achievement".into()).spawn(move || {
                    if let Err(why) = serve(&client, &desk, &over) {
                        tracing::warn!("achievements: a request was not answered: {why}");
                    }
                });
            }
        })?;
        Ok(Self { port, over, thread: Some(thread) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // Wakes it from its wait for the next request.
        let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// One line of a request's head, without its end.
fn line(input: &mut impl BufRead) -> io::Result<String> {
    let mut text = Vec::new();
    input.by_ref().take(16 << 10).read_until(b'\n', &mut text)?;
    if text.pop() != Some(b'\n') {
        return Err(bad("the request ends early"));
    }
    if text.last() == Some(&b'\r') {
        text.pop();
    }
    String::from_utf8(text).map_err(|_not_text| bad("not text"))
}

/// The request's verb, path and body.
fn request(input: &mut impl BufRead) -> io::Result<(String, String, Vec<u8>)> {
    let first = line(input)?;
    let mut words = first.split(' ');
    let verb = words.next().unwrap_or_default().to_ascii_uppercase();
    let path = words.next().unwrap_or_default().to_owned();
    let (mut length, mut chunked) = (0usize, false);
    loop {
        let head = line(input)?;
        if head.is_empty() {
            break;
        }
        let Some((name, value)) = head.split_once(':') else { continue };
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().map_err(|_not_a_number| bad("Content-Length"))?;
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().contains("chunked");
        }
    }
    let mut body = Vec::new();
    let mut take = |input: &mut dyn BufRead, length: usize| {
        if body.len().saturating_add(length) > MOST {
            return Err(bad("the request is too long"));
        }
        let start = body.len();
        body.resize(start + length, 0);
        input.read_exact(&mut body[start..])
    };
    if chunked {
        loop {
            let size = line(input)?;
            let size = usize::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16).map_err(|_not_a_number| bad("a chunk's size"))?;
            if size == 0 {
                // Trailers, then the blank line.
                while !line(input)?.is_empty() {}
                break;
            }
            take(input, size)?;
            line(input)?;
        }
    } else {
        take(input, length)?;
    }
    Ok((verb, path, body))
}

/// `one` as the engine reads it (`leviak_hle::achievements`): between tabs, after what the line is about: its number,
/// gamerscore, whether it is secret, how far it is, when it was unlocked, its name, what it asks for and its icon.
fn told(kind: &str, one: &AchievementView) -> String {
    let when = if one.unlocked { crate::run::clock::moment(one.unlocked_at) } else { String::new() };
    let plain = |text: &str| text.replace(['\t', '\r', '\n'], " ");
    format!(
        "{kind}\t{}\t{}\t{}\t{}\t{when}\t{}\t{}\t{}\n",
        plain(&one.id),
        one.gamerscore,
        u8::from(one.hidden),
        one.progress,
        plain(&one.name),
        plain(&one.description),
        kept::glyph(&one.id),
    )
}

/// Tells the engine the list, and then each step until the service is over.
fn follow(mut output: &TcpStream, desk: &Desk, over: &AtomicBool) -> io::Result<()> {
    // Before the list, so that no step falls between the two.
    let news = (desk.watch)();
    let mut text = "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n".to_owned();
    text.extend((desk.list)().iter().map(|one| told("has", one)));
    text.push_str("all\n");
    output.write_all(text.as_bytes())?;
    while !over.load(Ordering::SeqCst) {
        let one = match news.recv_timeout(LOOK) {
            Ok(one) => one,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let shown = one.unlocked && desk.popups;
        output.write_all(told(if shown { "new" } else { "set" }, &one).as_bytes())?;
        if shown {
            kept::chime();
            std::thread::sleep(desk.popup);
        }
    }
    Ok(())
}

fn serve(client: &TcpStream, desk: &Desk, over: &AtomicBool) -> io::Result<()> {
    client.set_read_timeout(Some(PATIENCE))?;
    client.set_write_timeout(Some(PATIENCE))?;
    let mut input = BufReader::new(client);
    if input.fill_buf()?.is_empty() {
        return Ok(());
    }
    let (verb, path, body) = request(&mut input)?;
    if path == WATCH {
        return follow(client, desk, over);
    }
    let (status, text) = (desk.answer)(&verb, &body);
    let word = match status {
        200 => "OK",
        304 => "Not Modified",
        400 => "Bad Request",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {word}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        text.len()
    );
    let mut output = client;
    output.write_all(head.as_bytes())?;
    output.write_all(text.as_bytes())?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(port: u16, text: &str) -> String {
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        client.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        answer
    }

    fn one(id: &str, progress: u32) -> AchievementView {
        AchievementView {
            id: id.into(),
            name: "Lavou, tá\tnovo".into(),
            description: "Lave notas.".into(),
            locked_description: String::new(),
            gamerscore: 20,
            hidden: false,
            icon: None,
            unlocked: progress == 100,
            unlocked_at: if progress == 100 { 1_797_779_813 } else { 0 },
            progress,
        }
    }

    fn desk(news: Vec<AchievementView>, popups: bool) -> Desk {
        Desk {
            answer: Box::new(|verb, body| (200, format!("{verb} {}", String::from_utf8_lossy(body)))),
            list: Box::new(|| vec![one("51", 40), one("1", 100)]),
            // Its sender is dropped, so the watch ends after them.
            watch: Box::new(move || {
                let (tell, heard) = std::sync::mpsc::channel();
                news.iter().for_each(|one| tell.send(one.clone()).unwrap());
                heard
            }),
            popups,
            popup: Duration::ZERO,
        }
    }

    fn echo() -> Service {
        Service::answering(desk(Vec::new(), false)).unwrap()
    }

    #[test]
    fn the_engine_hears_the_list_and_then_each_step() {
        for (popups, kind) in [(true, "new"), (false, "set")] {
            let service = Service::answering(desk(vec![one("51", 60), one("51", 100)], popups)).unwrap();
            let heard = ask(service.port(), "GET /leviak/watch HTTP/1.1\r\n\r\n");
            let (head, lines) = heard.split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("HTTP/1.1 200 OK"));
            let lines: Vec<Vec<&str>> = lines.lines().map(|line| line.split('\t').collect()).collect();
            assert_eq!(lines.iter().map(|line| line[0]).collect::<Vec<_>>(), ["has", "has", "all", "set", kind]);
            assert_eq!(lines[0][..6], ["has", "51", "20", "0", "40", ""]);
            assert_eq!(lines[0][6..], ["Lavou, tá novo", "Lave notas.", kept::glyph("51")]);
            assert!(lines[1][4] == "100" && lines[1][5].contains("2026"), "{:?}", lines[1]);
        }
    }

    #[test]
    fn a_request_is_answered_whole_or_in_chunks() {
        let service = echo();
        let plain = ask(service.port(), "POST /users/xuid(1)/achievements HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello");
        assert!(plain.starts_with("HTTP/1.1 200 OK\r\n") && plain.ends_with("\r\n\r\nPOST hello"), "{plain}");
        let chunked = ask(service.port(), "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhel\r\n2;x=1\r\nlo\r\n0\r\n\r\n");
        assert!(chunked.ends_with("POST hello"), "{chunked}");
        assert!(ask(service.port(), "GET / HTTP/1.1\r\n\r\n").ends_with("GET "));
    }

    #[test]
    fn a_broken_request_ends_only_itself() {
        let service = echo();
        assert_eq!(ask(service.port(), "POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n"), "");
        assert!(ask(service.port(), "GET / HTTP/1.1\r\n\r\n").contains("200 OK"));
    }

    #[test]
    fn it_stops_answering_when_dropped() {
        let port = echo().port();
        assert!(TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(500)).is_err());
    }
}
