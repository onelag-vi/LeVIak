//! A thread that mixes as the Windows audio engine asks. It follows the default output: to another
//! device when the user picks one, and back to sound when one is plugged in. With none the mix is
//! made and dropped at the pace it would have been played.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use leviak_linux::clock;
use leviak_linux::thread::{self, Class};
use leviak_probe::Mutex;

use super::super::windows_backends::{Output, Urgent};
use super::{AudioSpec, SCRATCH_FRAMES, STATE_STREAMING, SharedState, mix_sinks, note_state, tick_quantum, try_lock_rt};

/// How often the default output is asked for.
const LOOK: Duration = Duration::from_secs(1);

type Sinks = Arc<Mutex<Vec<Arc<SharedState>>>>;

pub(super) struct Stream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// The stream of `generation` plays from here on: it follows the default output by itself and paces
/// the mix by the clock while there is none, so it never fails.
pub(super) fn open(spec: AudioSpec, sinks: Sinks, generation: u64, failed: Arc<AtomicBool>) -> Result<Stream, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = Arc::clone(&stop);
        thread::spawn(Class::Audio, "leviak audio out", 0, move || run(spec, &sinks, &stop))
            .map_err(|why| format!("output thread: {why}"))?
    };
    note_state(generation, &failed, STATE_STREAMING);
    Ok(Stream { stop, thread: Some(thread) })
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Follower {
    spec: AudioSpec,
    output: Option<Output>,
    look_at: Instant,
    /// Why there is no output, said once.
    missing: Option<String>,
}

impl Follower {
    fn lose(&mut self, why: String) {
        self.output = None;
        if self.missing.as_ref() != Some(&why) {
            tracing::warn!(%why, "audio pw-native: no output; looking for one each second");
            self.missing = Some(why);
        }
    }

    fn look(&mut self) {
        if Instant::now() < self.look_at {
            return;
        }
        self.look_at = Instant::now() + LOOK;
        if self.output.as_ref().is_some_and(Output::is_default) {
            return;
        }
        match Output::open(self.spec) {
            Ok(output) => {
                tracing::info!("audio pw-native: playing on the default output");
                self.output = Some(output);
                self.missing = None;
            }
            Err(why) => self.lose(why),
        }
    }
}

fn run(spec: AudioSpec, sinks: &Sinks, stop: &AtomicBool) {
    let _urgent = Urgent::here();
    let channels = usize::from(spec.channels);
    let mut scratch = vec![0.0; SCRATCH_FRAMES * channels];
    let mut mix = vec![0.0; SCRATCH_FRAMES * channels];
    let mut follower = Follower { spec, output: None, look_at: Instant::now(), missing: None };
    let mut dropped_at = Duration::ZERO;
    while !stop.load(Ordering::Acquire) {
        follower.look();
        let room = match &mut follower.output {
            Some(output) => match output.wait() {
                Ok(room) => room,
                Err(why) => {
                    // The device went: the new default is there to open now.
                    follower.lose(why);
                    follower.look_at = Instant::now();
                    continue;
                }
            },
            None => {
                let now = clock::monotonic();
                dropped_at = (dropped_at + spec.period_duration()).max(now);
                clock::sleep_until(clock::Deadline::Monotonic(dropped_at));
                spec.period_frames as usize
            }
        };
        let frames = room.min(SCRATCH_FRAMES);
        let mix = &mut mix[..frames * channels];
        if let Some(sinks) = try_lock_rt(sinks) {
            mix_sinks(&sinks, frames, channels, &mut scratch, mix);
        } else {
            mix.fill(0.0);
        }
        if let Some(output) = &mut follower.output
            && let Err(why) = output.play(mix)
        {
            follower.lose(why);
        }
        // After the mix, whose locks those it wakes take.
        tick_quantum();
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{AudioSink, SinkBackend};
    use super::*;

    /// Plays silence, at the device's pace or at the clock's where there is no device.
    #[test]
    fn two_sinks_share_one_stream_that_drains_them_in_real_time() {
        let _serial = super::super::lock(&super::super::tests::TEST_LOCK);
        let spec = AudioSpec { buffer_frames: 48_000, ..AudioSpec::default() };
        let open = || AudioSink::open_with_backend(spec, SinkBackend::Wasapi).unwrap();
        let (one, two) = (open(), open());
        let silence = vec![0.0; 48_000 * 2];
        for sink in [&one, &two] {
            assert_eq!(sink.write_f32(&silence), 48_000);
            sink.start();
        }
        std::thread::sleep(Duration::from_millis(500));
        for sink in [&one, &two] {
            let stats = sink.stats();
            assert_eq!(stats.backend, SinkBackend::Wasapi);
            // What is played at once fills the device's queue; a busy machine may fall behind.
            assert!((9_600..40_000).contains(&stats.frames_played), "{stats:?} in 500 ms");
            assert_eq!(stats.underruns, 0);
        }
        drop(one);
        assert!(super::super::native_active(), "the other still plays");
        drop(two);
        assert!(!super::super::native_active());
    }
}
