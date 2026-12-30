use std::fs::File;
use std::io::{PipeReader, Read, Write};
use std::process::ExitCode;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::logging;
use serde::Serialize;

use super::channel::{self, Message};
use super::failure::{At, Failure};
use super::report::{Event, Reporter};
use super::spec::{Prepared, Spec};
use crate::host::{self, Ending, Group, Held};

static STOPPED: AtomicBool = AtomicBool::new(false);
static SIGNALLED: AtomicBool = AtomicBool::new(false);
static STOPS: AtomicI32 = AtomicI32::new(0);
static WATCHES: AtomicUsize = AtomicUsize::new(0);
const MAX_LOG_LINE: usize = 1 << 20;

/// Writes the title's output to the run log a line at a time with the colour codes removed,
/// so a code cut by the end of one read is not left half in the file.
struct PlainLog<W: Write> {
    out: W,
    pending: Vec<u8>,
    /// A line longer than this is written before it ends.
    limit: usize,
}

impl<W: Write> PlainLog<W> {
    fn new(out: W) -> Self {
        Self { out, pending: Vec::new(), limit: MAX_LOG_LINE }
    }

    fn write(&mut self, chunk: &[u8]) {
        self.pending.extend_from_slice(chunk);
        let end = self.pending.iter().rposition(|&byte| byte == b'\n').map_or(0, |at| at + 1);
        let end = if end == 0 && self.pending.len() > self.limit {
            self.pending.len()
        } else {
            end
        };
        let _ = self.out.write_all(&logging::without_codes(&self.pending[..end]));
        self.pending.drain(..end);
    }

    fn finish(mut self) -> W {
        let _ = self.out.write_all(&logging::without_codes(&self.pending));
        self.out
    }
}

pub fn stop() {
    STOPPED.store(true, Ordering::SeqCst);
    let again = STOPS.fetch_add(1, Ordering::SeqCst) > 0;
    host::stop_tracked(again);
}

/// The system asked this process to end. Async-signal-safe.
pub fn end_asked() {
    SIGNALLED.store(true, Ordering::SeqCst);
    stop();
}

pub struct Watch(());

pub fn watch() -> Watch {
    // Only the outermost watch resets the stop state and installs the handlers. A nested watch
    // (for example the one a session takes after the GUI already watches) must keep a pending
    // cancel, so a click between showing the Cancel affordance and starting the work still stops it.
    if WATCHES.fetch_add(1, Ordering::SeqCst) == 0 {
        STOPPED.store(false, Ordering::SeqCst);
        SIGNALLED.store(false, Ordering::SeqCst);
        STOPS.store(0, Ordering::SeqCst);
        host::watch(true);
    }
    Watch(())
}

impl Drop for Watch {
    fn drop(&mut self) {
        if WATCHES.fetch_sub(1, Ordering::SeqCst) == 1 {
            host::watch(false);
        }
    }
}

pub fn stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

/// Asked a second time, after the first did not end it.
pub fn forced() -> bool {
    STOPS.load(Ordering::SeqCst) > 1
}

pub fn signalled() -> bool {
    SIGNALLED.load(Ordering::SeqCst)
}

pub struct Tracked(());

pub fn track(group: &Group) -> Tracked {
    host::track(group);
    // A cancel that arrived between the caller's `stopped()` check and this store saw no group,
    // so recheck it here: an unsupervised child must not outlive a click the user already made.
    if stopped() {
        group.end();
    }
    Tracked(())
}

impl Drop for Tracked {
    fn drop(&mut self) {
        host::untrack();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

impl Exit {
    pub fn code(self) -> i32 {
        match self {
            Self::Code(code) => code,
            Self::Signal(signal) => 128 + signal,
        }
    }
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        ExitCode::from(u8::try_from(exit.code()).unwrap_or(u8::MAX))
    }
}

pub struct Ran {
    pub exit: Exit,
    pub said: Vec<Message>,
    pub stop: Option<Stop>,
    pub transport_errors: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    Cancelled,
    StartupTimeout,
    WarmupTimeout,
    Timeout,
}

pub(crate) type Listener<'a> = dyn Fn(&Message, u64) + Sync + 'a;

pub(crate) struct Supervision<'a> {
    pub heard: &'a Listener<'a>,
    pub stop: &'a dyn Fn() -> Option<Stop>,
}

struct ChildPipe<'a> {
    input: PipeReader,
    ended: &'a PipeReader,
    remaining: Option<usize>,
}

impl<'a> ChildPipe<'a> {
    fn new(input: PipeReader, ended: &'a PipeReader) -> Self {
        Self { input, ended, remaining: None }
    }
}

impl Read for ChildPipe<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // Only the title has the pipe's other end there: it closes as the title ends.
        #[cfg(windows)]
        return self.input.read(buffer);
        #[cfg(not(windows))]
        self.read_until_ended(buffer)
    }
}

#[cfg(not(windows))]
impl ChildPipe<'_> {
    fn read_until_ended(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.remaining.is_none() {
            let mut fds = [&self.input, self.ended].map(|pipe| libc::pollfd {
                fd: pipe.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if fds[1].revents == 0 {
                return self.input.read(buffer);
            }
            self.remaining = Some(rustix::io::ioctl_fionread(&self.input)? as usize);
        }
        let left = self.remaining.as_mut().unwrap();
        let len = buffer.len().min(*left);
        if len == 0 {
            return Ok(0);
        }
        let n = self.input.read(&mut buffer[..len])?;
        *left -= n;
        Ok(n)
    }
}

pub fn run<H: Serialize>(
    spec: &Spec<H>,
    reporter: &Reporter,
    log: Option<&File>,
) -> Result<Option<Ran>, Failure> {
    watched(spec, reporter, log, &|_| {})
}

pub fn watched<H: Serialize>(
    spec: &Spec<H>,
    reporter: &Reporter,
    log: Option<&File>,
    spawned: &dyn Fn(i32),
) -> Result<Option<Ran>, Failure> {
    watched_with_messages(spec, reporter, log, spawned, &|_, _| {})
}

pub(crate) fn watched_with_messages<H: Serialize>(
    spec: &Spec<H>,
    reporter: &Reporter,
    log: Option<&File>,
    spawned: &dyn Fn(i32),
    heard: &Listener<'_>,
) -> Result<Option<Ran>, Failure> {
    supervise(spec, reporter, log, spawned, heard, None)
}

pub(crate) fn supervised<H: Serialize>(
    spec: &Spec<H>,
    reporter: &Reporter,
    log: Option<&File>,
    supervision: Supervision<'_>,
) -> Result<Option<Ran>, Failure> {
    supervise(
        spec,
        reporter,
        log,
        &|_| {},
        supervision.heard,
        Some(supervision.stop),
    )
}

fn supervise<H: Serialize>(
    spec: &Spec<H>,
    reporter: &Reporter,
    log: Option<&File>,
    spawned: &dyn Fn(i32),
    heard_message: &Listener<'_>,
    stop: Option<&dyn Fn() -> Option<Stop>>,
) -> Result<Option<Ran>, Failure> {
    let Prepared {
        mut command,
        inherited,
        files,
        note,
        channel,
    } = spec.prepare()?;
    if let Some(note) = note {
        reporter.note(note);
    }
    let (output, sink) = std::io::pipe().at("a pipe")?;
    let (ended, live) = std::io::pipe().at("child exit notification")?;
    command.stdout(sink.try_clone().at("a pipe")?).stderr(sink);
    let held = stop.is_none().then(Held::signals);
    if stopped() {
        return Ok(None);
    }
    if let Some(held) = &held {
        held.not_in(&mut command);
    }
    let (mut child, group) = host::spawn(&mut command, &inherited).at(format_args!(
        "starting {}",
        command.get_program().to_string_lossy()
    ))?;
    let pid = child.id() as i32;
    // A supervised run has its own watch handling the stop, so the signal handler must not kill it twice.
    let tracked = stop.is_none().then(|| track(&group));
    spawned(pid);
    drop(held);
    drop(command);
    drop(files);
    let listened = channel.map(|(reader, writer)| {
        drop(writer);
        reader
    });
    let mut said = Vec::new();
    let mut transport_errors = 0;
    let waited = std::thread::scope(|scope| {
        let notify = live;
        let mut output = ChildPipe::new(output, &ended);
        let mut log = log.and_then(|file| file.try_clone().ok()).map(PlainLog::new);
        scope.spawn(move || {
            let mut chunk = [0u8; 16384];
            loop {
                match output.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        if let Some(log) = &mut log {
                            log.write(&chunk[..read]);
                        }
                        reporter.output(&chunk[..read]);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            if let Some(log) = log {
                log.finish();
            }
        });
        let heard = listened.map(|reader| {
            let reader = ChildPipe::new(reader, &ended);
            scope.spawn(move || {
                let mut heard = Vec::new();
                let lost = channel::listen(reader, |message, lost| {
                    heard_message(&message, lost);
                    match message {
                        Message::Readings { data } => {
                            super::emit(leviak_core::measurement::Event::Readings { data })
                        }
                        Message::Progress(progress) => reporter.event(Event::Shaders(progress)),
                        Message::BenchmarkRun { .. } | Message::Performance { .. } => {}
                        other => heard.push(other),
                    }
                });
                (heard, lost)
            })
        });
        let waited = if let Some(stop) = stop {
            let stop = watch_group(&child, &group, stop);
            // Kill before reaping the leader so its group ID cannot have been reused.
            group.kill();
            let status = child.wait();
            stop.and_then(|stop| status.map(|status| (status, stop)))
        } else {
            let status = child.wait();
            drop(tracked);
            group.kill();
            status.map(|status| (status, None))
        };
        drop(notify);
        if let Some(heard) = heard {
            (said, transport_errors) = heard.join().unwrap_or_else(|_| (Vec::new(), 1));
        }
        waited
    });
    let (status, stop) = waited.at("waiting for the child")?;
    // The launcher copies only the last 300 lines. Keep the build with the failure,
    // even if the child died partway through its last line.
    if !status.success()
        && let Some(mut log) = log
    {
        let _ = writeln!(log);
        reporter.output(b"\n");
        reporter.log_build(log);
    }
    let exit = match (host::signal(&status), status.code()) {
        (Some(signal), _) => Exit::Signal(signal),
        (None, code) => Exit::Code(code.unwrap_or(1)),
    };
    Ok(Some(Ran {
        exit,
        said,
        stop,
        transport_errors,
    }))
}

fn watch_group(child: &Child, group: &Group, stop: &dyn Fn() -> Option<Stop>) -> std::io::Result<Option<Stop>> {
    let ending = Ending::of(child)?;
    let mut stopping = None;
    loop {
        if ending.within(50)? {
            return Ok(stopping.map(|(reason, _)| reason));
        }
        if let Some((reason, deadline)) = stopping {
            if Instant::now() >= deadline {
                return Ok(Some(reason));
            }
        } else if let Some(reason) = stop() {
            group.end();
            let grace = leviak_win32::psm::EXIT_DEADLINE + Duration::from_millis(250);
            stopping = Some((reason, Instant::now() + grace));
        }
    }
}

#[cfg(all(test, windows))]
#[path = "child_windows_tests.rs"]
mod windows_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        crate::run::TEST_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn the_run_log_holds_no_colour_codes_however_the_reads_are_cut() {
        let text: &[u8] = b"\x1b[2m2026Z\x1b[0m \x1b[3mcensus_ms\x1b[0m\x1b[2m=\x1b[0m0\n\
            plain\n\x1b[1;32mlast, no newline\x1b[0m";
        let want: &[u8] = b"2026Z census_ms=0\nplain\nlast, no newline";
        for size in [1, 2, 3, 5, 7, 16, text.len()] {
            let mut log = PlainLog::new(Vec::new());
            for chunk in text.chunks(size) {
                log.write(chunk);
            }
            let written = log.finish();
            assert!(!written.contains(&0x1b), "reads of {size}: an escape byte is left");
            assert_eq!(written, want, "reads of {size}");
        }
    }

    #[test]
    fn a_stray_escape_before_a_line_end_costs_no_line() {
        let text: &[u8] = b"one\x1b\ntwo \x1b[38;5\nthree\n\x1b[0mfour\n";
        for size in [1, 4, text.len()] {
            let mut log = PlainLog::new(Vec::new());
            for chunk in text.chunks(size) {
                log.write(chunk);
            }
            let written = log.finish();
            assert_eq!(written, b"one\ntwo \nthree\nfour\n", "reads of {size}");
        }
    }

    #[test]
    fn a_line_without_a_newline_is_written_once_it_outgrows_the_limit() {
        let mut log = PlainLog { limit: 8, ..PlainLog::new(Vec::new()) };
        log.write(b"12345678");
        assert!(log.out.is_empty(), "a line at the limit is still held");
        log.write(b"9");
        assert_eq!(log.out, b"123456789", "written before the end of the stream");
    }

    #[cfg(not(windows))]
    fn run_script(body: &str, reporter: &Reporter) -> (Exit, String) {
        let temp = tempfile::tempdir().unwrap();
        let script = temp.path().join("child");
        std::fs::write(&script, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = temp.path().join("run.log");
        let file = File::create(&path).unwrap();
        let spec = Spec {
            unit: None,
            exe: script,
            command: "title",
            env: Default::default(),
            handoff: (),
            channel: false,
            inherit: Vec::new(),
            tail: Vec::new(),
        };

        let result = run(&spec, reporter, Some(&file)).unwrap().unwrap();
        (result.exit, std::fs::read_to_string(path).unwrap())
    }

    #[cfg(not(windows))]
    #[test]
    fn a_failed_child_leaves_the_build_after_its_partial_line_in_both_logs() {
        let _serial = serial();
        let (send, received) = std::sync::mpsc::channel();
        let reporter = Reporter::to(move |said| {
            if let crate::run::Said::Output(bytes) = said {
                send.send(bytes).unwrap();
            }
        });

        let (exit, saved) = run_script("printf partial; exit 1", &reporter);

        assert_eq!(exit, Exit::Code(1));
        let live: Vec<_> = received.try_iter().flatten().collect();
        assert_eq!(saved.as_bytes(), live);
        let build = saved.strip_prefix("partial\n").unwrap();
        assert!(build.contains(env!("CARGO_PKG_VERSION")));
        assert!(build.contains(crate::revision::SHORT));
    }

    #[cfg(not(windows))]
    #[test]
    fn the_child_keeps_the_signal_mask_from_before_spawn() {
        use std::os::unix::fs::PermissionsExt;
        let _serial = serial();
        let blocked = |hex: &str| u64::from_str_radix(hex.trim(), 16).unwrap();
        let stop_signals = host::WATCHED
            .iter()
            .fold(0, |mask, signal| mask | (1 << (signal - 1)));
        let status = std::fs::read_to_string("/proc/thread-self/status").unwrap();
        let original = status
            .lines()
            .find_map(|line| line.strip_prefix("SigBlk:"))
            .unwrap();
        let script = r#"while IFS=: read -r name value; do
    if test "$name" = SigBlk; then
        printf '%s\n' "$value"
        break
    fi
done < /proc/self/status
"#;

        let (exit, child) = run_script(script, &Reporter::new(true));

        assert_eq!(exit, Exit::Code(0));
        assert_eq!(
            blocked(&child) & stop_signals,
            blocked(original) & stop_signals,
            "child SigBlk: {child}"
        );
    }

    #[test]
    fn a_nested_watch_keeps_a_cancel_that_arrived_before_it() {
        let _serial = serial();
        // Arrange: the GUI watches first, then the user clicks Cancel before the work starts.
        let outer = watch();
        stop();

        // Act: the session takes its own watch while the click is still pending.
        let nested = watch();

        // Assert: the nested watch neither resets the cancel nor restores the handlers on drop.
        assert!(stopped(), "nesting a watch erased the pending cancel");
        drop(nested);
        assert!(stopped(), "dropping the nested watch erased the pending cancel");
        drop(outer);
        STOPPED.store(false, Ordering::SeqCst);
        STOPS.store(0, Ordering::SeqCst);
    }

    /// Restores the process-global stop state even when the test panics.
    struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            STOPPED.store(false, Ordering::SeqCst);
            host::untrack();
            STOPS.store(0, Ordering::SeqCst);
        }
    }

    #[test]
    fn tracking_a_child_after_a_cancel_signals_the_group_it_stores() {
        let _serial = serial();
        let _reset = Reset;
        // Arrange: a real child in its own process group while a cancel is already recorded.
        let mut command = if cfg!(windows) {
            let mut command = std::process::Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = std::process::Command::new("/bin/sleep");
            command.arg("30");
            command
        };
        command.stdout(std::process::Stdio::null());
        let (mut child, group) = host::spawn(&mut command, &[]).unwrap();
        STOPPED.store(true, Ordering::SeqCst);
        host::untrack();

        // Act: the caller checked stopped() before the cancel landed, then tracks the group.
        let tracked = track(&group);

        // Assert: the late cancel reached the group, so a non-blocking wait reaps the child.
        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "the tracked child was never signalled"
            );
        };
        const TERM: i32 = 15;
        // On Windows a group is asked to end over a console, which a test may not have, and one
        // that has only begun ends with the failure to start.
        let signal = host::signal(&status);
        assert!(
            signal == Some(TERM) || (cfg!(windows) && signal.is_some()),
            "the late cancel must reach the new child group: {status}"
        );
        drop(tracked);
    }
}
