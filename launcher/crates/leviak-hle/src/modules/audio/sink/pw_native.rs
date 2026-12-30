//! The realtime callback never blocks and never calls out: every shared lock is `try_lock`ed and gives silence on contention.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, TryLockError, Weak};
use leviak_probe::{Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use leviak_linux::{clock, futex};

use super::super::lock;
use super::{AudioSpec, SharedState, SpatialPass, apply_volume_and_mute, mix_add_f32};

/// What plays the mix and asks for each part of it: a stream of PipeWire's, or of the Windows
/// audio engine's.
#[cfg_attr(windows, path = "pw_native/server_windows.rs")]
mod server;

pub(super) const SCRATCH_FRAMES: usize = 8192;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static QUANTUM: AtomicU32 = AtomicU32::new(0);
static RT_SKIPS: AtomicU64 = AtomicU64::new(0);
const RT_LOCK_SPINS: u32 = 256;
/// How long the output may take to start, and may then go without asking for anything.
const STREAMING_TIMEOUT: Duration = Duration::from_secs(2);

/// The states of an output, numbered as PipeWire's.
const STATE_ERROR: i32 = -1;
const STATE_UNCONNECTED: i32 = 0;
const STATE_STREAMING: i32 = 3;

struct StreamStatus {
    generation: u64,
    state: i32,
}

impl StreamStatus {
    fn fail(&self, generation: u64, failed: &AtomicBool) {
        failed.store(true, Ordering::Release);
        if self.generation == generation {
            ACTIVE.store(false, Ordering::Release);
            FAILED.store(true, Ordering::Release);
        }
        tick_quantum();
    }
}

static STREAM_STATE: (Mutex<StreamStatus>, Condvar) = (
    Mutex::new(StreamStatus {
        generation: 0,
        state: STATE_UNCONNECTED,
    }),
    Condvar::new(),
);

static HUB: Mutex<Option<Weak<StreamGuard>>> = Mutex::new(None);

pub(crate) fn native_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn native_failed() -> bool {
    FAILED.load(Ordering::Acquire)
}

fn wait_for_quantum(ms: u32) -> bool {
    if !ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    let start = QUANTUM.load(Ordering::Acquire);
    let until = clock::monotonic().saturating_add(Duration::from_millis(u64::from(ms.clamp(1, 20))));
    futex::wait(&QUANTUM, start, clock::Deadline::Monotonic(until));
    true
}

fn tick_quantum() {
    QUANTUM.fetch_add(1, Ordering::Release);
    // The title's pump waits on `QUANTUM`; wake every waiter.
    futex::wake(&QUANTUM, u32::MAX);
}

pub(super) struct Pacer {
    period_frames: u64,
    period: Duration,
    next: Duration,
    retry_deadline: Duration,
    notified: u64,
    last_request: (u64, u64, SpatialPass),
}

impl Pacer {
    pub(super) fn new(spec: AudioSpec) -> Self {
        Self {
            period_frames: u64::from(spec.period_frames),
            period: spec.period_duration(),
            next: Duration::ZERO,
            retry_deadline: Duration::ZERO,
            notified: 0,
            last_request: (0, 0, SpatialPass::Quiet),
        }
    }

    fn request(&mut self, shared: &SharedState, now: Duration) -> bool {
        if !shared.wakes() || now < self.next {
            return false;
        }
        let ring = lock(&shared.ring);
        let drained = shared.pw_drained_frames.load(Ordering::Acquire);
        let cycle = u64::from(shared.pw_last_cycle_frames.load(Ordering::Acquire));
        let pass = ring.spatial_pass;
        let progress = (drained, ring.frames_written(), pass);
        let padding = ring.available_read_frames() as u64;
        let capacity = ring.queue_limit() as u64;
        let reserve = ring.reserve_frames as u64;
        let refill = reserve > 0 && padding < reserve + cycle.saturating_sub(self.period_frames);
        drop(ring);
        if progress == self.last_request {
            return false;
        }
        if capacity.saturating_sub(padding) < self.period_frames {
            self.notified = drained;
            return false;
        }
        if pass == SpatialPass::PendingSilence && now < self.retry_deadline && cycle > 0 {
            let available = padding + drained.saturating_sub(self.last_request.0);
            let through_retry = (self.period_frames * 3 / 2).div_ceil(cycle) * cycle;
            let through_next = (self.period_frames * 5 / 2).div_ceil(cycle) * cycle;
            if available >= through_retry && available + self.period_frames >= through_next {
                self.next = self.retry_deadline;
                return false;
            }
        }
        if drained.saturating_sub(self.notified) >= self.period_frames {
            self.notified =
                (self.notified + self.period_frames).max(drained.saturating_sub(capacity));
        } else if refill || (cycle > self.period_frames && padding < cycle) {
            self.notified = drained;
        } else {
            return false;
        }
        self.last_request = progress;
        self.retry_deadline = now + self.period * 3 / 2;
        let earliest = now + self.period * 9 / 10;
        self.next = if refill { earliest } else { (self.next + self.period).max(earliest) };
        true
    }
}

fn notify_loop(
    generation: u64,
    sinks: Arc<Mutex<Vec<Arc<SharedState>>>>,
    stop: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
) {
    leviak_linux::thread::prefer_latency();
    let mut seen_quantum = QUANTUM.load(Ordering::Acquire);
    let mut ticks: u32 = 0;
    let mut reported_skips = RT_SKIPS.load(Ordering::Relaxed);
    let mut playing = false;
    let mut check = clock::monotonic() + STREAMING_TIMEOUT;
    let mut deadline = check;
    while !stop.load(Ordering::Acquire) && !failed.load(Ordering::Acquire) {
        futex::wait(&QUANTUM, seen_quantum, clock::Deadline::Monotonic(deadline));
        let now_quantum = QUANTUM.load(Ordering::Acquire);
        if stop.load(Ordering::Acquire) || failed.load(Ordering::Acquire) {
            break;
        }
        let snapshot = lock(&sinks).clone();
        let active = snapshot.iter().any(|sink| sink.wakes());
        let now = clock::monotonic();
        if now_quantum != seen_quantum || !active || !playing {
            check = now + STREAMING_TIMEOUT;
        } else if now >= check {
            let status = lock(&STREAM_STATE.0);
            if QUANTUM.load(Ordering::Acquire) != seen_quantum {
                continue;
            }
            if !stop.load(Ordering::Acquire) {
                status.fail(generation, &failed);
                tracing::warn!(state = status.state, "audio pw-native: no playback for two seconds; switching output");
            }
            break;
        }
        playing = active;
        if now_quantum != seen_quantum {
            seen_quantum = now_quantum;
            ticks = ticks.wrapping_add(1);
            if ticks.is_multiple_of(500) {
                let skips = RT_SKIPS.load(Ordering::Relaxed);
                if skips != reported_skips {
                    tracing::info!(
                        contended = skips - reported_skips,
                        total = skips,
                        "audio pw-native: quanta mixed with a contended lock"
                    );
                    reported_skips = skips;
                }
            }
        }
        deadline = check;
        for shared in snapshot {
            let mut pacer = lock(&shared.pw_pacer);
            let now = clock::monotonic();
            let wake = pacer.request(&shared, now);
            if pacer.next > now {
                deadline = deadline.min(pacer.next);
            }
            drop(pacer);
            if wake {
                shared.call_back();
            }
        }
    }
    if failed.load(Ordering::Acquire) {
        let detached = std::mem::take(&mut *lock(&sinks));
        for shared in detached {
            let _ctrl = lock(&shared.ctrl_lock);
            shared.ctrl_cv.notify_all();
        }
    }
}

/// Claims a new stream generation under `STREAM_STATE`, atomically clearing `ACTIVE` and
/// `FAILED` so failed startup cannot leave `ACTIVE` stuck true and paused stale callbacks cannot
/// overwrite the new generation.
fn claim_generation() -> u64 {
    let (slot, cv) = &STREAM_STATE;
    let mut status = lock(slot);
    status.generation += 1;
    status.state = STATE_UNCONNECTED;
    ACTIVE.store(false, Ordering::Release);
    FAILED.store(false, Ordering::Release);
    cv.notify_all();
    status.generation
}

#[cfg_attr(windows, expect(dead_code, reason = "the output there plays from its start"))]
fn wait_streaming(generation: u64, timeout: Duration) -> bool {
    let (slot, cv) = &STREAM_STATE;
    let guard = lock(slot);
    let (status, _) = match cv.wait_timeout_while(guard, timeout, |s| {
        s.generation == generation
            && s.state != STATE_STREAMING
            && s.state != STATE_ERROR
    }) {
        Ok(pair) => pair,
        Err(e) => e.into_inner(),
    };
    status.generation == generation && status.state == STATE_STREAMING
}

/// The stream of `generation` is now in `state`: whether that lost it, or `None` if a newer one took
/// its place.
fn note_state(generation: u64, failed: &AtomicBool, state: i32) -> Option<bool> {
    let (slot, cv) = &STREAM_STATE;
    let mut status = lock(slot);
    let current = status.generation == generation;
    let lost = state == STATE_ERROR
        || (current && state == STATE_UNCONNECTED && ACTIVE.load(Ordering::Acquire));
    if lost {
        status.fail(generation, failed);
    }
    if !current {
        return None;
    }
    status.state = state;
    cv.notify_all();
    Some(lost)
}

fn try_lock<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Realtime-side `try_lock` with a short bounded spin: the other holders keep these locks for
/// microseconds, so a brief retry avoids dropping a whole quantum to silence.
fn try_lock_rt<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    for _ in 0..RT_LOCK_SPINS {
        if let Some(guard) = try_lock(m) {
            return Some(guard);
        }
        std::hint::spin_loop();
    }
    RT_SKIPS.fetch_add(1, Ordering::Relaxed);
    None
}

struct StreamGuard {
    sinks: Arc<Mutex<Vec<Arc<SharedState>>>>,
    rate: u32,
    channel_mask: u32,
    generation: u64,
    failed: Arc<AtomicBool>,
    registered: bool,
    notifier: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    /// Ends after the notifier. None in tests.
    stream: Option<server::Stream>,
}

pub(super) struct Handle {
    sink_id: u64,
    stream: Arc<StreamGuard>,
}

impl Handle {
    pub(super) fn is_live(&self) -> bool {
        !self.stream.failed.load(Ordering::Acquire)
    }

    /// Per-stream failure latch so fallback workers still observe an error on their stream
    /// generation even if a newer stream opens and clears the global `FAILED` flag first.
    pub(super) fn failed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stream.failed)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let mut list = lock(&self.stream.sinks);
        list.retain(|s| s.id != self.sink_id);
        let remaining = list.len();
        drop(list);
        tracing::debug!(id = self.sink_id, remaining, "audio pw-native: detached sink");
    }
}

fn mix_sinks(sinks: &[Arc<SharedState>], frames: usize, ch: usize, scratch: &mut [f32], mix: &mut [f32]) {
    let samples = frames * ch;
    mix[..samples].fill(0.0);
    for sink in sinks {
        if !sink.running.load(Ordering::Acquire) {
            continue;
        }
        let Some(mut ring) = try_lock_rt(&sink.ring) else {
            continue;
        };
        let priming = sink.source == "spatial"
            && !ring.primed
            && frames < ring.period_frames
            && ring.available_read_frames() < ring.reserve_frames + ring.period_frames;
        let read = if priming { 0 } else { ring.read_cycle(&mut scratch[..samples]) };
        sink.pw_last_cycle_frames
            .store(frames as u32, Ordering::Release);
        sink.pw_drained_frames.fetch_add(frames as u64, Ordering::Release);
        drop(ring);
        scratch[read * ch..samples].fill(0.0);
        sink.frames_played.fetch_add(frames as u64, Ordering::Relaxed);
        let volume = f32::from_bits(sink.volume_bits.load(Ordering::Relaxed));
        let muted = sink.muted.load(Ordering::Relaxed);
        apply_volume_and_mute(&mut scratch[..samples], volume, muted);
        mix_add_f32(&mut mix[..samples], &scratch[..samples], 1.0);
    }
    for s in &mut mix[..samples] {
        *s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
    }
}

fn format_matches(stream_rate: u32, stream_mask: u32, spec: AudioSpec) -> Result<(), String> {
    if stream_rate == spec.sample_rate && stream_mask == spec.channel_mask {
        Ok(())
    } else {
        Err(format!(
            "shared native stream is {stream_rate} Hz mask {stream_mask:#x}; sink wants {} Hz mask {:#x}",
            spec.sample_rate, spec.channel_mask
        ))
    }
}

pub(super) fn open(spec: AudioSpec, shared: Arc<SharedState>) -> Result<Handle, String> {
    open_with(spec, shared, open_stream)
}

fn open_with(
    spec: AudioSpec,
    shared: Arc<SharedState>,
    make_stream: impl FnOnce(
        AudioSpec,
        Arc<Mutex<Vec<Arc<SharedState>>>>,
    ) -> Result<StreamGuard, String>,
) -> Result<Handle, String> {
    connect(spec, lock(&HUB), make_stream)?.attach(shared)
}

pub(super) struct Connection(Arc<StreamGuard>);

impl Connection {
    pub(super) fn attach(self, shared: Arc<SharedState>) -> Result<Handle, String> {
        let stream = self.0;
        let sink_id = shared.id;
        let mut list = lock(&stream.sinks);
        if stream.failed.load(Ordering::Acquire) {
            return Err("stream stopped before attaching the sink".into());
        }
        list.push(shared);
        let sinks = list.len();
        drop(list);
        tracing::info!(id = sink_id, sinks, "audio pw-native: attached sink");
        Ok(Handle { sink_id, stream })
    }
}

pub(super) fn retry(spec: AudioSpec) -> Option<JoinHandle<Option<Connection>>> {
    std::thread::Builder::new()
        .name("leviak audio reopen".into())
        .spawn(move || connect(spec, try_lock(&HUB)?, open_stream).ok())
        .ok()
}

fn connect(
    spec: AudioSpec,
    mut hub: MutexGuard<'_, Option<Weak<StreamGuard>>>,
    make_stream: impl FnOnce(
        AudioSpec,
        Arc<Mutex<Vec<Arc<SharedState>>>>,
    ) -> Result<StreamGuard, String>,
) -> Result<Connection, String> {
    if !(1..=8).contains(&spec.channels) {
        return Err(format!("{} channels: up to 8 are native", spec.channels));
    }
    if !native_failed()
        && let Some(stream) = hub.as_ref().and_then(Weak::upgrade)
    {
        drop(hub);
        format_matches(stream.rate, stream.channel_mask, spec)?;
        return Ok(Connection(stream));
    }
    *hub = None;
    let stream = Arc::new(make_stream(spec, Arc::new(Mutex::new(Vec::new())))?);
    *hub = Some(Arc::downgrade(&stream));
    Ok(Connection(stream))
}

fn open_stream(spec: AudioSpec, sinks: Arc<Mutex<Vec<Arc<SharedState>>>>) -> Result<StreamGuard, String> {
    let generation = claim_generation();
    let failed = Arc::new(AtomicBool::new(false));
    let stream = server::open(spec, Arc::clone(&sinks), generation, Arc::clone(&failed))?;
    let mut guard = StreamGuard {
        sinks: Arc::clone(&sinks),
        rate: spec.sample_rate,
        channel_mask: spec.channel_mask,
        generation,
        failed: Arc::clone(&failed),
        registered: false,
        notifier: None,
        stream: Some(stream),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let notifier = {
        let stop = Arc::clone(&stop);
        let notify_failed = Arc::clone(&failed);
        std::thread::Builder::new()
            .name("leviak audio notify".into())
            .spawn(move || notify_loop(generation, sinks, stop, notify_failed))
            .map_err(|e| format!("notifier thread: {e}"))?
    };
    guard.notifier = Some((stop, notifier));

    let started_ok = {
        let (slot, _) = &STREAM_STATE;
        let status = lock(slot);
        if status.generation == generation
            && status.state == STATE_STREAMING
            && !failed.load(Ordering::Acquire)
        {
            ACTIVE.store(true, Ordering::Release);
            true
        } else {
            false
        }
    };
    if !started_ok {
        return Err("stream left STREAMING during startup".into());
    }
    guard.registered = true;

    leviak_win32::time::set_pump_wait(wait_for_quantum);
    tracing::info!(channels = spec.channels, rate = spec.sample_rate, "audio pw-native: stream opened");
    Ok(guard)
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        // Serialize teardown against `pw_native::open` under `HUB` once the guard has been
        // handed out (`registered == true`); early failures inside `open_stream` already hold `HUB`.
        let mut hub = self.registered.then(|| lock(&HUB));
        {
            let (slot, _) = &STREAM_STATE;
            let status = lock(slot);
            if status.generation == self.generation {
                ACTIVE.store(false, Ordering::Release);
            }
        }
        if let Some((stop, notifier)) = self.notifier.take() {
            stop.store(true, Ordering::Release);
            tick_quantum();
            let _ = notifier.join();
        }
        drop(self.stream.take());
        if let Some(hub) = hub.as_mut()
            && hub
                .as_ref()
                .is_some_and(|entry| std::ptr::eq(entry.as_ptr(), self))
        {
            **hub = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paced_requests_keep_up_across_cycles_shorter_and_longer_than_period() {
        use super::super::{CtrlState, PcmRing, SinkBackend};
        use leviak_probe::Condvar;
        use std::time::Instant;

        let cases = [
            ("256_below_period", 256usize, 500usize),
            ("512_above_period", 512, 469),
            ("1024_above_period", 1024, 235),
        ];
        const PERIOD: usize = 480;
        const CH: usize = 2;
        const BUF_FRAMES: usize = 1920;

        for (name, cycle, cycles) in cases {
            let shared = Arc::new(SharedState {
                id: 1,
                source: "test",
                opened_at: Instant::now(),
                ring: Mutex::new(PcmRing::new(BUF_FRAMES, CH)),
                ctrl_lock: Mutex::new(CtrlState {
                    running: true,
                    shutdown: false,
                }),
                ctrl_cv: Condvar::new(),
                running: AtomicBool::new(true),
                paused: AtomicBool::new(false),
                volume_bits: AtomicU32::new(1.0_f32.to_bits()),
                muted: AtomicBool::new(false),
                frames_played: AtomicU64::new(0),
                backend_kind: Mutex::new(SinkBackend::Null),
                period_callback: Mutex::new(None),
                pw_pacer: Mutex::new(Pacer::new(AudioSpec::default())),
                pw_drained_frames: AtomicU64::new(0),
                pw_last_cycle_frames: AtomicU32::new(0),
            });

            let period_pcm = vec![0.25_f32; PERIOD * CH];
            // Title pre-fills two 480-frame periods (matching WASAPI's initial cushion) before start.
            shared.ring.lock().unwrap().write_frames(&period_pcm);
            shared.ring.lock().unwrap().write_frames(&period_pcm);
            let mut scratch = vec![0.0_f32; cycle * CH];
            let mut mix = vec![0.0_f32; cycle * CH];
            let sinks = [Arc::clone(&shared)];

            let mut total_written = (2 * PERIOD) as u64;
            let mut total_played = 0u64;
            let mut steady_underruns = 0u64;

            let at = |n: usize| {
                let frames = (n * cycle) as u64;
                Duration::from_secs(1) + Duration::from_nanos(frames * 1_000_000_000 / 48_000)
            };
            let mut last = Duration::ZERO;
            for step in 0..cycles {
                let before_underruns = shared.ring.lock().unwrap().underruns();
                mix_sinks(&sinks, cycle, CH, &mut scratch, &mut mix);
                total_played += cycle as u64;
                if step > 0 || cycle <= 2 * PERIOD {
                    steady_underruns += shared.ring.lock().unwrap().underruns() - before_underruns;
                }

                let mut now = at(step);
                let mut pacer = shared.pw_pacer.lock().unwrap();
                while now < at(step + 1) {
                    if pacer.request(&shared, now) {
                        assert!(now >= last + Duration::from_millis(9), "case {name}: burst");
                        last = now;
                        let next = pacer.next;
                        assert!(
                            !pacer.request(&shared, next),
                            "case {name}: unanswered wake"
                        );
                        let w = shared.ring.lock().unwrap().write_frames(&period_pcm);
                        assert_eq!(w, PERIOD, "case {name}: ring must accept a full period");
                        total_written += w as u64;
                    }
                    if pacer.next <= now {
                        break;
                    }
                    now = pacer.next;
                }
            }

            assert_eq!(steady_underruns, 0, "case {name}: steady-state underruns");
            assert!(
                total_written >= total_played,
                "case {name}: frames_written ({total_written}) fell behind frames_played ({total_played})"
            );
            assert!(
                total_written - total_played <= BUF_FRAMES as u64,
                "case {name}: frames_written ({total_written}) ran too far ahead of frames_played ({total_played})"
            );
        }
    }

    pub(super) static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn make_test_shared(id: u64) -> Arc<SharedState> {
        use super::super::{CtrlState, PcmRing, SinkBackend};
        use std::time::Instant;

        Arc::new(SharedState {
            id,
            source: "test",
            opened_at: Instant::now(),
            ring: Mutex::new(PcmRing::new(1920, 2)),
            ctrl_lock: Mutex::new(CtrlState {
                running: true,
                shutdown: false,
            }),
            ctrl_cv: Condvar::new(),
            running: AtomicBool::new(true),
            paused: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            frames_played: AtomicU64::new(0),
            backend_kind: Mutex::new(SinkBackend::Null),
            period_callback: Mutex::new(None),
            pw_pacer: Mutex::new(Pacer::new(AudioSpec::default())),
            pw_drained_frames: AtomicU64::new(0),
            pw_last_cycle_frames: AtomicU32::new(0),
        })
    }

    fn make_test_guard(
        generation: u64,
        sinks: Arc<Mutex<Vec<Arc<SharedState>>>>,
    ) -> StreamGuard {
        StreamGuard {
            sinks,
            rate: AudioSpec::default().sample_rate,
            channel_mask: AudioSpec::default().channel_mask,
            generation,
            failed: Arc::new(AtomicBool::new(false)),
            registered: true,
            notifier: None,
            stream: None,
        }
    }

    #[test]
    fn stale_generation_drop_and_state_callback_do_not_clobber_active_stream() {
        let _serial = lock(&TEST_LOCK);
        *lock(&HUB) = None;

        let stale_gen = claim_generation();
        let active_gen = claim_generation();
        {
            let mut status = lock(&STREAM_STATE.0);
            status.state = STATE_STREAMING;
            ACTIVE.store(true, Ordering::Release);
            FAILED.store(false, Ordering::Release);
        }

        // A stale error must not clobber ACTIVE, FAILED, or STREAM_STATE.
        let stale_guard = make_test_guard(stale_gen, Arc::new(Mutex::new(Vec::new())));
        note_state(stale_guard.generation, &stale_guard.failed, STATE_ERROR);
        assert!(native_active());
        assert!(!native_failed());
        assert_eq!(
            lock(&STREAM_STATE.0).state,
            STATE_STREAMING
        );

        // Dropping a stale StreamGuard must leave the
        // newer generation's ACTIVE and STREAM_STATE untouched.
        drop(stale_guard);
        assert!(native_active());
        assert_eq!(
            lock(&STREAM_STATE.0).state,
            STATE_STREAMING
        );

        // Dropping the active generation's StreamGuard clears ACTIVE cleanly.
        let active_guard = make_test_guard(active_gen, Arc::new(Mutex::new(Vec::new())));
        drop(active_guard);
        assert!(!native_active());

        // Failed replacement must clear ACTIVE before returning Err so a superseded guard
        // skipping ACTIVE teardown cannot leave ACTIVE permanently stuck true.
        let old_gen = claim_generation();
        {
            let mut status = lock(&STREAM_STATE.0);
            status.state = STATE_STREAMING;
            ACTIVE.store(true, Ordering::Release);
        }
        let old_guard = make_test_guard(old_gen, Arc::new(Mutex::new(Vec::new())));
        let _failed_replacement_gen = claim_generation();
        assert!(!native_active());
        drop(old_guard);
        assert!(!native_active());
    }

    #[test]
    fn populated_hub_error_and_drop_paths_never_self_deadlock() {
        use std::sync::Barrier;

        let _serial = lock(&TEST_LOCK);
        *lock(&HUB) = None;

        let spec48 = AudioSpec::default();
        let spec44 = AudioSpec {
            sample_rate: 44_100,
            ..spec48
        };

        let start_fake = |_: AudioSpec, sinks: Arc<Mutex<Vec<Arc<SharedState>>>>| {
            let generation = claim_generation();
            {
                let mut status = lock(&STREAM_STATE.0);
                status.state = STATE_STREAMING;
                ACTIVE.store(true, Ordering::Release);
            }
            Ok(make_test_guard(generation, sinks))
        };

        // 1) Format mismatch on a populated HUB returns Err without deadlocking or dropping stream.
        let h1 = open_with(spec48, make_test_shared(1), start_fake).expect("open 1");
        let mismatch = open_with(spec44, make_test_shared(2), start_fake);
        assert!(mismatch.is_err());
        assert!(native_active());
        assert!(lock(&HUB).is_some());

        // A spatial sink sharing the first stream has one queued period left when it fails.
        let frames = spec48.period_frames as usize;
        let spatial = super::super::AudioSink::from_backend(
            AudioSpec { reserve_frames: spec48.period_frames, ..spec48 },
            || panic!("expected the existing native stream"),
            None,
            true,
            "spatial",
        )
        .unwrap();
        let samples = frames * usize::from(spec48.channels);
        assert_eq!(spatial.write_f32(&vec![0.5; samples]), frames);
        assert_eq!(spatial.write_f32(&vec![0.5; samples]), frames);
        {
            let mut ring = lock(&spatial.shared.ring);
            assert_eq!(ring.read_frames(&mut vec![0.0; samples]), frames);
        }

        // 2) Failed-stream recovery replaces HUB cleanly; dropping old handle while newer entry is
        // in HUB must not self-deadlock and must keep the newer HUB entry intact.
        // Also verify generation A's per-stream failure latch survives generation B clearing FAILED.
        note_state(h1.stream.generation, &h1.stream.failed, STATE_ERROR);
        let h1_failed = h1.failed_flag();
        assert!(h1_failed.load(Ordering::Acquire));
        let h2 = open_with(spec48, make_test_shared(3), start_fake).expect("replacement open");
        assert!(!native_failed(), "generation B cleared global FAILED");
        assert!(
            h1_failed.load(Ordering::Acquire),
            "generation A's per-stream failure flag must stay set after generation B opens"
        );
        assert!(!h2.failed_flag().load(Ordering::Acquire));
        // The fallback worker needs the next silent period immediately. A native stream
        // would defer it for the next mixer cycle, but this sink lost that stream.
        assert_eq!(spatial.write_f32(&vec![0.0; samples]), frames);
        drop(spatial);
        let current = Arc::as_ptr(&h2.stream);
        drop(h1);
        assert!(native_active());
        assert_eq!(lock(&HUB).as_ref().map(Weak::as_ptr), Some(current));

        // 3) Failed replacement clears ACTIVE and HUB cleanly even when old handle drops after.
        FAILED.store(true, Ordering::Release);
        let failed = open_with(spec48, make_test_shared(4), |_, _| {
            let _gen = claim_generation();
            Err("simulated startup failure".into())
        });
        assert!(failed.is_err());
        assert!(!native_active());
        drop(h2);
        assert!(!native_active());
        assert!(lock(&HUB).is_none());

        // 4) Concurrent drop + open_with on format mismatch and FAILED recovery (previously
        // triggered self-deadlock when the temporary upgraded Arc dropped last under HUB).
        for iter in 0..64u64 {
            let handle = open_with(spec48, make_test_shared(100 + iter), start_fake).expect("open");
            let test_failed = iter % 2 == 1;
            if test_failed {
                FAILED.store(true, Ordering::Release);
            }
            let barrier = Arc::new(Barrier::new(2));
            let b_drop = Arc::clone(&barrier);
            let dropper = std::thread::spawn(move || {
                b_drop.wait();
                drop(handle);
            });
            barrier.wait();
            let res = if test_failed {
                open_with(spec48, make_test_shared(200 + iter), |_, _| {
                    let _ = claim_generation();
                    Err("recovery failed".into())
                })
            } else {
                open_with(spec44, make_test_shared(200 + iter), |_, _| {
                    Err("unexpected new stream".into())
                })
            };
            assert!(res.is_err());
            dropper.join().expect("dropper must not deadlock");
            assert!(lock(&HUB).is_none());
            assert!(!native_active());
        }
    }
}
