//! A child of a run's, which is this test program again: a script in the title's place starts
//! [`the_childs_side`] with what the run gave it.

use std::io::{BufReader, Read, Seek};
use std::time::{Duration, Instant};

use super::*;
use crate::host::Raw;
use crate::run::channel::{Channel, handoff};

const HANDED: &str = "LEVIAK_TEST_HANDED";

#[test]
#[ignore = "the side the other tests start"]
fn the_childs_side() {
    let Ok(handed) = std::env::var(HANDED) else { return };
    let after = |name: &str| -> Raw {
        let mut words = handed.split_ascii_whitespace().skip_while(|word| *word != name);
        words.nth(1).unwrap().parse().unwrap()
    };
    assert!(handed.starts_with("title "), "{handed}");
    let (action, ack): (String, Option<Raw>) = handoff(after("--handoff-fd")).unwrap();
    let channel = Channel::adopt(after("--channel-fd"));
    let say = |why: &str| channel.send(&Message::DeviceLost { why: why.to_owned() });
    match action.as_str() {
        "answer" => {
            // SAFETY: handed to this process alone.
            let ack = unsafe { host::adopt_ack(ack.unwrap()) }.unwrap();
            let mut line = String::new();
            std::io::BufRead::read_line(&mut BufReader::new(ack), &mut line).unwrap();
            say(line.trim());
            println!("\x1b[32mon its output\x1b[0m");
            std::process::exit(7);
        }
        "hang" => {
            let helper = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).spawn().unwrap();
            say(&helper.id().to_string());
            std::thread::sleep(Duration::from_secs(60));
        }
        "fault" => {
            // SAFETY: none: the fault is what is asked for.
            unsafe { std::ptr::without_provenance::<u32>(8).read_volatile() };
        }
        "abort" => std::process::abort(),
        _ => unreachable!(),
    }
}

fn start(action: &str, ack: Option<Raw>, watch: &Supervision<'_>, log: Option<&File>) -> Ran {
    let _serial = crate::run::TEST_SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("title.cmd");
    let program = std::env::current_exe().unwrap();
    let side = "run::child::windows_tests::the_childs_side";
    let text = format!("@set {HANDED}=%*\r\n@\"{}\" {side} --exact --ignored --nocapture\r\n", program.display());
    std::fs::write(&script, text).unwrap();
    let spec = Spec {
        unit: None,
        exe: script,
        command: "title",
        env: Default::default(),
        handoff: (action, ack),
        channel: true,
        inherit: ack.into_iter().collect(),
        tail: Vec::new(),
    };
    supervised(&spec, &Reporter::new(true), log, Supervision { heard: watch.heard, stop: watch.stop }).unwrap().unwrap()
}

const UNWATCHED: Supervision<'_> = Supervision { heard: &|_, _| {}, stop: &|| None };

fn runs(pid: u32) -> bool {
    let list = std::process::Command::new("tasklist").args(["/nh", "/fi", &format!("PID eq {pid}")]).output().unwrap();
    String::from_utf8_lossy(&list.stdout).contains(&pid.to_string())
}

#[test]
fn a_child_gets_what_it_is_handed_and_is_heard_to_its_end() {
    let (ours, theirs) = host::ack_pair().unwrap();
    writeln!(&ours, "a reply").unwrap();
    let mut log = tempfile::tempfile().unwrap();

    let ran = start("answer", Some(host::raw(&theirs)), &UNWATCHED, Some(&log));

    assert_eq!(ran.exit, Exit::Code(7));
    assert_eq!(ran.said, [Message::DeviceLost { why: "a reply".into() }]);
    assert_eq!((ran.stop, ran.transport_errors), (None, 0));
    let mut written = String::new();
    log.rewind().unwrap();
    log.read_to_string(&mut written).unwrap();
    assert!(written.contains("on its output") && !written.contains('\x1b'), "{written}");
}

#[test]
fn a_stop_ends_the_child_and_all_it_started() {
    let helper = std::sync::Mutex::new(None);
    let heard = |message: &Message, _: u64| {
        if let Message::DeviceLost { why } = message {
            *helper.lock().unwrap() = Some(why.parse::<u32>().unwrap());
        }
    };
    let stop = || helper.lock().unwrap().is_some().then_some(Stop::Cancelled);
    let began = Instant::now();

    let ran = start("hang", None, &Supervision { heard: &heard, stop: &stop }, None);

    assert_eq!(ran.stop, Some(Stop::Cancelled));
    assert!(began.elapsed() < Duration::from_secs(40), "{:?}", began.elapsed());
    let helper = helper.lock().unwrap().unwrap();
    assert!(!runs(helper), "what the child started still runs");
}

#[test]
fn a_crash_is_told_from_an_exit() {
    for (action, signal) in [("fault", 11), ("abort", 6)] {
        assert_eq!(start(action, None, &UNWATCHED, None).exit, Exit::Signal(signal), "{action}");
    }
}

#[test]
fn only_one_holds_a_lock_and_the_other_can_read_who() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("run.lock");
    let mut first = File::create(&path).unwrap();
    first.write_all(b"the first").unwrap();
    let second = File::options().read(true).write(true).open(&path).unwrap();
    assert!(host::lock(&first));
    assert!(!host::lock(&second));
    assert_eq!(std::fs::read(&path).unwrap(), b"the first");
    drop(first);
    assert!(host::lock(&second));
}

#[test]
fn a_rename_takes_no_ones_place() {
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    std::fs::write(&from, b"from").unwrap();
    std::fs::write(&to, b"to").unwrap();
    assert!(!host::rename_new(&from, &to));
    assert_eq!(std::fs::read(&to).unwrap(), b"to");
    std::fs::remove_file(&to).unwrap();
    assert!(host::rename_new(&from, &to));
    assert_eq!(std::fs::read(&to).unwrap(), b"from");
}
