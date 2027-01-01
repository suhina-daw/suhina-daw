// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lookahead peak limiting: a sliding minimum of the gain each frame needs, a release follower
//! and a moving average of the gain over the lookahead window.
//!
//! The delayed audio and the gain window line up so that a peak at the input is attenuated by
//! the gain it needs exactly when it leaves the delay, with the reduction spreading smoothly
//! over the lookahead before it. The sliding minimum and the limiter are the shared blocks both
//! the Limiter device and Chroma run.

use crate::follower::AttackRelease;

/// The smallest of the last `window` values pushed, in constant time per value: a queue of the
/// values that can still become the smallest, in rising order, in a ring of fixed size.
#[derive(Debug, Clone)]
pub struct SlidingMinimum {
    /// (frame number, value) pairs; the queue occupies `len` slots from `head`.
    slots: Vec<(u64, f64)>,
    head: usize,
    len: usize,
    window: u64,
}

impl SlidingMinimum {
    /// A queue for a window of `window` values (at least one), with its ring allocated.
    pub fn new(window: usize) -> Self {
        let window = window.max(1);
        Self { slots: vec![(0, 1.0); window], head: 0, len: 0, window: window as u64 }
    }

    /// Empties the queue, keeping its allocation.
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn slot(&self, offset: usize) -> usize {
        (self.head + offset) % self.slots.len().max(1)
    }

    /// Adds `value` as frame `frame` and returns the smallest value of the window ending there.
    pub fn push(&mut self, frame: u64, value: f64) -> f64 {
        while self.len > 0 && self.slots.get(self.slot(self.len - 1)).is_some_and(|slot| slot.1 >= value) {
            self.len -= 1;
        }
        while self.len > 0 && self.slots.get(self.head).is_some_and(|slot| slot.0 + self.window <= frame) {
            self.head = self.slot(1);
            self.len -= 1;
        }
        if self.len < self.slots.len() {
            let at = self.slot(self.len);
            if let Some(slot) = self.slots.get_mut(at) {
                *slot = (frame, value);
                self.len += 1;
            }
        }
        self.slots.get(self.head).map_or(value, |slot| slot.1.min(value))
    }
}

/// Stereo lookahead limiter: `lookahead` frames of audio delay, a window of `lookahead + 1`
/// gains and a release follower for the gain reduction.
pub struct LookaheadLimiter {
    /// Frames of the gain window, `lookahead + 1`.
    window: usize,
    /// Delayed stereo audio, `lookahead` frames.
    delay: Vec<[f64; 2]>,
    minimum: SlidingMinimum,
    /// The last `window` released gains and their sum.
    gains: Vec<f64>,
    gain_sum: f64,
    /// The gain released from the window minimum.
    envelope: f64,
    /// Gain applied to the last frame that came out.
    applied: f64,
    /// Frames processed since the last reset.
    frame: u64,
    dynamics: AttackRelease,
}

impl LookaheadLimiter {
    /// A limiter for `lookahead` frames (at least one), with its buffers allocated. Off the audio
    /// thread.
    pub fn new(lookahead: usize) -> Self {
        let lookahead = lookahead.max(1);
        let window = lookahead.saturating_add(1);
        Self {
            window,
            delay: vec![[0.0; 2]; lookahead],
            minimum: SlidingMinimum::new(window),
            gains: vec![1.0; window],
            gain_sum: window as f64,
            envelope: 1.0,
            applied: 1.0,
            frame: 0,
            dynamics: AttackRelease::default(),
        }
    }

    /// Clears every state and sets the release time. Does not allocate.
    pub fn reset(&mut self, release: f64, sample_rate: f64) {
        self.dynamics = AttackRelease::new(0.0, release, sample_rate);
        self.delay.fill([0.0; 2]);
        self.gains.fill(1.0);
        self.gain_sum = self.window as f64;
        self.minimum.clear();
        self.envelope = 1.0;
        self.applied = 1.0;
        self.frame = 0;
    }

    /// Changes the release time while keeping the state.
    pub fn set_release(&mut self, release: f64, sample_rate: f64) {
        self.dynamics = AttackRelease::new(0.0, release, sample_rate);
    }

    /// Frames of delay the limiter adds.
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    /// The gain reduction applied to the last output frame, in decibels (zero or positive).
    pub fn gain_reduction_db(&self) -> f64 {
        if self.applied > 0.0 { (-20.0 * self.applied.log10()).max(0.0) } else { f64::INFINITY }
    }

    /// Processes one stereo frame at `ceiling` (linear gain) and returns the limited frame and
    /// the gain applied to it. Finite input is expected; the output is bounded to the ceiling.
    /// Never allocates.
    #[inline]
    pub fn process(&mut self, input: [f64; 2], ceiling: f64) -> ([f64; 2], f64) {
        if self.delay.is_empty() || self.window == 0 || self.gains.len() != self.window {
            return (input, 1.0);
        }
        let peak = input[0].abs().max(input[1].abs());
        let needed =
            if ceiling > 0.0 && peak.is_finite() && peak > ceiling { (ceiling / peak).clamp(0.0, 1.0) } else { 1.0 };
        let smallest = self.minimum.push(self.frame, needed);
        self.envelope = self.dynamics.fall(self.envelope, smallest).clamp(0.0, 1.0);
        let gain_at = self.frame as usize % self.window;
        let delay_at = self.frame as usize % self.delay.len();
        let old_gain = self.gains.get(gain_at).copied().unwrap_or(1.0);
        if let Some(slot) = self.gains.get_mut(gain_at) {
            *slot = self.envelope;
        }
        self.gain_sum += self.envelope - old_gain;
        if gain_at == self.window - 1 {
            self.gain_sum = self.gains.iter().sum();
        }
        let gain = (self.gain_sum / self.window as f64).clamp(0.0, 1.0);

        let delayed = self.delay.get(delay_at).copied().unwrap_or([0.0; 2]);
        if let Some(slot) = self.delay.get_mut(delay_at) {
            *slot = input;
        }
        self.applied = gain;
        self.frame = self.frame.wrapping_add(1);
        let output = if ceiling.is_finite() && ceiling > 0.0 {
            [(delayed[0] * gain).clamp(-ceiling, ceiling), (delayed[1] * gain).clamp(-ceiling, ceiling)]
        } else {
            [delayed[0] * gain, delayed[1] * gain]
        };
        (output, gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sliding_minimum_keeps_the_smallest_of_the_window() {
        let mut minimum = SlidingMinimum::new(3);
        assert_eq!(minimum.push(0, 1.0), 1.0);
        assert_eq!(minimum.push(1, 0.5), 0.5);
        assert_eq!(minimum.push(2, 0.8), 0.5);
        assert_eq!(minimum.push(3, 0.9), 0.5, "frame 0 is still in the window");
        assert_eq!(minimum.push(4, 1.0), 0.8, "frame 0 left the window");
        minimum.clear();
        assert_eq!(minimum.push(0, 0.25), 0.25);
    }

    #[test]
    fn the_limiter_delays_by_the_lookahead_and_holds_the_ceiling() {
        let mut limiter = LookaheadLimiter::new(4);
        limiter.reset(0.05, 48_000.0);
        let mut delayed = [0.0; 2];
        let mut impulse = [0.0; 2];
        for frame in 0..16 {
            let input = if frame == 0 { [2.0, -2.0] } else { [0.0; 2] };
            let (output, _) = limiter.process(input, 0.5);
            assert!(output[0].abs() <= 0.5 && output[1].abs() <= 0.5);
            if frame == 4 {
                delayed = output;
            }
            impulse = output;
        }
        assert!(delayed != [0.0; 2], "the impulse leaves after the lookahead");
        assert_eq!(impulse, [0.0; 2]);
        assert_eq!(limiter.latency(), 4);
    }
}
