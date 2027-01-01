// LatencyFleX 2, by Tatsuyuki Ishi (ishitatsuyuki)
// Copyright 2021 Tatsuyuki Ishi
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// THIS FILE WAS CHANGED by LeVIak (ByLeviak, December 2026). It is made of `core/src/lib.rs` and `core/src/ewma.rs` of latencyflex2, revision
// d8e42feacaeb0c6073a0dafbef939b66eb6605ec of 12 January 2024. (Those two files have no copyright line of their own: the one above
// is that of `latencyflex.h`, version 1.)

//! When a tick of the game may begin, by the reckoning of **LatencyFleX 2** (an alpha of January 2024), the work of Tatsuyuki Ishi. The text of its licence
//! is in `deluxe/licenses/LatencyFleX-LICENSE.txt`.
//!
//! A frame goes through stages, one after the other. How long each stage takes a frame says how far apart frames can come ([`Context::prepare_frame`] takes
//! the slowest), and how long a frame waits before a stage says how much of a queue there is. The next tick begins so that about two milliseconds of a queue
//! are left: enough that the card does not stand, and little enough that what the player does is seen soon.
//!
//! What is as in the original: the stages' marks, the two moving averages, the bias of two milliseconds, the parts by which an error is put right, the limits
//! of 25 and of 50 milliseconds, and the sums. What was changed:
//!
//! * The engine numbers its frames already (`reflex.rs`), so a frame is that number here; a reference counted handle and its lock per frame are gone, and with
//!   them the C interface, the implicit context and the profiler, which wrote a file all the time. A frame is let go by [`Context::release`].
//! * The time is given by the caller, which makes a test possible without a clock.
//! * `dx12/mod.rs` is not here: it put lists with two time stamps around every batch. `lead.rs` watches the fence of the same queue anyway and knows from each
//!   batch what `fence_worker.rs` worked out: how long the card worked, and by how much a batch was there before the card wanted it.
//! * A frame that never came to the card is left out. In the original it had no end, which stopped the program.
//! * No tick is held longer than the caller allows, and what was cut off is counted as the original counts what is late.
//! * The shortest time between two frames can be given: the limit of frames a second.
//! * A target before the last frame's is not wrapped around.
use std::collections::BTreeMap;

pub(super) type SectionId = u32;
/// Nanoseconds of one clock.
pub(super) type Timestamp = u64;
pub(super) type Interval = u64;

#[derive(Copy, Clone, Debug, PartialOrd, Ord, PartialEq, Eq, Hash)]
pub(super) enum MarkType {
    Begin,
    End,
}

const ALPHA: f64 = 0.15;
const BETA: f64 = 0.3;
const BIAS: i64 = 2_000_000;
const MAX_ERROR: i64 = 25_000_000;
const MAX_FRAME_TIME: Interval = 50_000_000;

#[derive(Default)]
pub(super) struct Context {
    frames: BTreeMap<u64, FrameImpl>,
    reference_frame: Option<FrameImpl>,
    reference_delay: Option<i64>,
    bandwidth_estimator: BTreeMap<SectionId, EwmaEstimator>,
}

#[derive(Default)]
struct FrameImpl {
    released: bool,
    predicted_begin: Timestamp,
    predicted_error_delta: i64,
    marks: BTreeMap<(SectionId, MarkType), Timestamp>,

    // Overrides
    inverse_throughput: BTreeMap<SectionId, Interval>,
    queueing_delay: BTreeMap<SectionId, Interval>,
}

impl Context {
    fn frames_iter(&self) -> impl DoubleEndedIterator<Item = &FrameImpl> {
        self.reference_frame.iter().chain(self.frames.values())
    }

    /// Frame `id` is to begin: when. Frames are at least `least` apart, and it is not later than `most` from `now`.
    pub(super) fn prepare_frame(&mut self, id: u64, now: Timestamp, least: Interval, most: Interval) -> Timestamp {
        self.update_estimates();

        let error = match self.reference_delay {
            Some(actual) => self.frames.values().fold(actual, |acc, frame| (acc + frame.predicted_error_delta).max(0)) - BIAS,
            None => 0,
        };
        let clamped_error = error.clamp(-MAX_ERROR, MAX_ERROR);

        let predicted_duration = self.bandwidth_estimator.values().map(|e| e.get() as u64).max().unwrap_or(0).max(least.min(MAX_FRAME_TIME));
        let mut predicted_error_delta = -(ALPHA * clamped_error as f64) as i64;
        let target_frame_time = (predicted_duration as i64 - predicted_error_delta).max(0) as u64;

        let mut target = now;
        if let Some(last_frame_top) = self.frames_iter().next_back().map(|f| f.predicted_begin) {
            target = last_frame_top + target_frame_time;
            if let Some(overdue) = now.checked_sub(target) {
                target = now;
                predicted_error_delta -= overdue as i64;
            } else if let Some(early) = target.checked_sub(now + most) {
                target = now + most;
                predicted_error_delta += early as i64;
            }
        }

        self.frames.insert(id, FrameImpl { predicted_begin: target, predicted_error_delta, ..FrameImpl::default() });
        target
    }

    /// So many frames are on their way, or were lost there.
    pub(super) fn in_flight(&self) -> usize {
        self.frames.len()
    }

    /// Everything there is to say of frame `id` was said. Those before it that are still here never came.
    pub(super) fn release(&mut self, id: u64) {
        self.frames.range_mut(..=id).for_each(|(_, frame)| frame.released = true);
    }

    fn update_estimates(&mut self) {
        while let Some(first) = self.frames.first_entry() {
            if !first.get().released {
                break;
            }
            let frame = first.remove();
            // (One that never came to an end says nothing.)
            if frame.end_ts().is_none() {
                continue;
            }

            if let Some(reference_frame) = &self.reference_frame {
                self.reference_delay = Some(frame.queueing_delay(reference_frame) as i64);
            }

            for (section_id, duration) in frame.inverse_throughput() {
                self.bandwidth_estimator.entry(section_id).or_insert_with(|| EwmaEstimator::new(BETA)).update(duration.min(MAX_FRAME_TIME) as f64);
            }

            self.reference_frame = Some(frame);
        }
    }

    pub(super) fn mark(&mut self, id: u64, section_id: SectionId, mark_type: MarkType, timestamp: Timestamp) {
        if let Some(frame) = self.frames.get_mut(&id) {
            frame.marks.insert((section_id, mark_type), timestamp);
        }
    }

    pub(super) fn set_inv_throughput(&mut self, id: u64, section_id: SectionId, inv_throughput: Interval) {
        if let Some(frame) = self.frames.get_mut(&id) {
            frame.inverse_throughput.insert(section_id, inv_throughput);
        }
    }

    pub(super) fn set_queueing_delay(&mut self, id: u64, section_id: SectionId, queueing_delay: Interval) {
        if let Some(frame) = self.frames.get_mut(&id) {
            frame.queueing_delay.insert(section_id, queueing_delay);
        }
    }
}

fn filter_marks_by_type(marks: &BTreeMap<(SectionId, MarkType), Timestamp>, mark_type: MarkType) -> Vec<(SectionId, Timestamp)> {
    marks.iter().filter(|((_, of), _)| *of == mark_type).map(|((section_id, _), timestamp)| (*section_id, *timestamp)).collect()
}

impl FrameImpl {
    /// The end of its last stage, if it came to one.
    fn end_ts(&self) -> Option<Timestamp> {
        self.marks.last_key_value().filter(|((_, of), _)| *of == MarkType::End).map(|(_, timestamp)| *timestamp)
    }

    fn queueing_delay(&self, reference: &FrameImpl) -> Interval {
        let last_ends = filter_marks_by_type(&reference.marks, MarkType::End);
        let mut delay = 0;
        for (section_id, handoff_time) in filter_marks_by_type(&self.marks, MarkType::End) {
            if let Some(&known) = self.queueing_delay.get(&section_id) {
                delay += known;
                continue;
            }
            // How long the stage behind this one was still at the frame before.
            let stage_after_idx = last_ends.partition_point(|&(other_section_id, _)| other_section_id <= section_id);
            if let Some(&(_, last_end_time)) = last_ends.get(stage_after_idx) {
                delay += last_end_time.saturating_sub(handoff_time);
            }
        }
        delay
    }

    fn inverse_throughput(&self) -> Vec<(SectionId, Interval)> {
        let begins = filter_marks_by_type(&self.marks, MarkType::Begin);
        filter_marks_by_type(&self.marks, MarkType::End)
            .into_iter()
            .filter_map(|(section_id, timestamp)| {
                if let Some(&duration) = self.inverse_throughput.get(&section_id) {
                    return Some((section_id, duration));
                }
                let begin = begins.binary_search_by_key(&section_id, |&(id, _)| id).ok()?;
                Some((section_id, timestamp.saturating_sub(begins[begin].1)))
            })
            .collect()
    }
}

struct EwmaEstimator {
    current: f64,
    current_weight: f64,
    alpha: f64,
}

impl EwmaEstimator {
    fn new(alpha: f64) -> EwmaEstimator {
        EwmaEstimator { current: 0., current_weight: 0., alpha }
    }

    fn update(&mut self, v: f64) {
        self.current = (1. - self.alpha) * self.current + self.alpha * v;
        self.current_weight = (1. - self.alpha) * self.current_weight + self.alpha;
    }

    fn get(&self) -> f64 {
        if self.current_weight == 0. { 0. } else { self.current / self.current_weight }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// A frame of one stage that lasts `work` and waited `queue` before it.
    fn frame(c: &mut Context, id: u64, now: u64, work: u64, queue: u64) -> u64 {
        let target = c.prepare_frame(id, now, 0, 50 * MS);
        c.mark(id, 0, MarkType::Begin, target);
        c.mark(id, 0, MarkType::End, target + MS);
        c.set_inv_throughput(id, 0, 0);
        c.set_queueing_delay(id, 0, queue);
        c.mark(id, 1000, MarkType::End, target + MS + queue + work);
        c.set_inv_throughput(id, 1000, work);
        c.release(id);
        target
    }

    #[test]
    fn an_average_is_right_from_its_first_value_on() {
        let mut e = EwmaEstimator::new(BETA);
        assert_eq!(e.get(), 0.0);
        e.update(10.0);
        assert!((e.get() - 10.0).abs() < 1e-9);
        e.update(20.0);
        // (0.7 * 3 + 0.3 * 20) / (0.7 * 0.3 + 0.3)
        assert!((e.get() - 8.1 / 0.51).abs() < 1e-9);
    }

    #[test]
    fn frames_come_as_far_apart_as_the_slowest_stage_takes_and_later_with_a_queue() {
        // Two milliseconds of a queue are as it is to be.
        let mut c = Context::default();
        let mut at = 0;
        for id in 1..=20 {
            let next = frame(&mut c, id, at, 16 * MS, 2 * MS);
            if id > 2 {
                assert!((next - at).abs_diff(16 * MS) < 100, "{id}: {}", next - at);
            }
            at = next;
        }
        // More of one: later, by 15 of 100 of what is too much.
        frame(&mut c, 21, at, 16 * MS, 12 * MS);
        let last = c.frames_iter().next_back().unwrap().predicted_begin;
        assert!((c.prepare_frame(22, last, 0, 50 * MS) - last).abs_diff(16 * MS + MS * 3 / 2) < 100);
    }

    #[test]
    fn no_tick_is_held_longer_than_allowed_and_a_late_one_begins_at_once() {
        let mut c = Context::default();
        let first = frame(&mut c, 1, 0, 200 * MS, 0);
        let second = frame(&mut c, 2, first, 200 * MS, 100 * MS);
        // (A stage counts 50 ms at the most.)
        assert_eq!(second - first, 50 * MS);
        assert_eq!(c.prepare_frame(3, second, 0, 20 * MS), second + 20 * MS);
        let late = second + 900 * MS;
        assert_eq!(c.prepare_frame(4, late, 0, 20 * MS), late);
    }

    #[test]
    fn frames_that_never_came_are_let_go_with_the_one_after_them() {
        let mut c = Context::default();
        for id in 1..=3 {
            c.prepare_frame(id, id * 10 * MS, 0, 50 * MS);
        }
        c.mark(1, 0, MarkType::Begin, 0);
        c.mark(3, 1000, MarkType::End, 40 * MS);
        c.set_inv_throughput(3, 1000, 10 * MS);
        c.release(3);
        // One nobody knows is no matter.
        c.mark(99, 0, MarkType::End, 0);
        c.release(2);
        c.prepare_frame(4, 50 * MS, 0, 50 * MS);
        assert_eq!((c.in_flight(), c.reference_frame.is_some(), c.reference_delay), (1, true, None));
    }

    #[test]
    fn a_limit_of_frames_keeps_them_apart() {
        let mut c = Context::default();
        let mut at = frame(&mut c, 1, 0, 5 * MS, 2 * MS);
        for id in 2..10 {
            let target = c.prepare_frame(id, at, 33 * MS, 50 * MS);
            if id > 2 {
                assert_eq!(target - at, 33 * MS);
            }
            c.set_queueing_delay(id, 0, 2 * MS);
            c.mark(id, 0, MarkType::End, target);
            c.mark(id, 1000, MarkType::End, target + 5 * MS);
            c.set_inv_throughput(id, 1000, 5 * MS);
            c.release(id);
            at = target;
        }
        // Nothing takes any time: the frame before is where the next begins, not somewhere before it.
        let mut c = Context::default();
        frame(&mut c, 1, 100, 0, 0);
        frame(&mut c, 2, 100, 0, 0);
        assert_eq!(c.prepare_frame(3, 0, 0, 50 * MS), 100);
    }
}
