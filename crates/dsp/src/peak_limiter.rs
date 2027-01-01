// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A stereo-linked look-ahead peak limiter with a hard ceiling, for devices that need bounded
//! output without coloring signals below the ceiling. The design is the textbook look-ahead
//! limiter: the gain needed to hold the louder side under the ceiling goes into a sliding
//! minimum over a look-ahead window, an instant-attack/release follower and a moving average
//! over the window; the delayed signal is multiplied by that averaged gain. Every gain in the
//! average is at or below what its frame needs, so no sample exceeds the ceiling except for
//! rounding, which a final clamp catches.
//!
//! The look-ahead is the reported latency. `process` never allocates; buffers are made in
//! [`PeakLimiter::new`] and cleared in [`PeakLimiter::reset`].

use crate::follower::AttackRelease;

/// Longest look-ahead accepted, in seconds.
pub const MAX_LOOKAHEAD_SECONDS: f64 = 0.02;
/// Most look-ahead frames, matching the Limiter device; keeps a hostile sample rate from
/// sizing the delay and gain buffers past this bound.
const MAX_LOOKAHEAD_FRAMES: usize = 1 << 16;

/// The smallest of the last `window` values pushed, in constant time per value: a queue of
/// values that can still become the smallest, in rising order, in a fixed ring.
#[derive(Debug, Clone, PartialEq)]
struct SlidingMinimum {
    slots: Vec<(u64, f64)>,
    head: usize,
    len: usize,
    window: u64,
}

impl SlidingMinimum {
    fn new(window: usize) -> Self {
        Self { slots: vec![(0, 1.0); window.max(1)], head: 0, len: 0, window: window.max(1) as u64 }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn slot(&self, offset: usize) -> usize {
        (self.head + offset) % self.slots.len().max(1)
    }

    fn push(&mut self, frame: u64, value: f64) -> f64 {
        while self.len > 0 && self.slots.get(self.slot(self.len - 1)).is_some_and(|s| s.1 >= value) {
            self.len -= 1;
        }
        while self.len > 0 && self.slots.get(self.head).is_some_and(|s| s.0 + self.window <= frame) {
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
        self.slots.get(self.head).map_or(value, |s| s.1.min(value))
    }
}

/// Look-ahead frames for `lookahead_seconds` at `sample_rate`: at least one, capped at
/// [`MAX_LOOKAHEAD_SECONDS`].
pub fn lookahead_frames(lookahead_seconds: f64, sample_rate: f64) -> usize {
    if !lookahead_seconds.is_finite() || !sample_rate.is_finite() || lookahead_seconds <= 0.0 || sample_rate <= 0.0 {
        return 1;
    }
    let seconds = lookahead_seconds.min(MAX_LOOKAHEAD_SECONDS);
    let frames = (seconds * sample_rate - 1e-6).ceil();
    if frames.is_finite() && frames >= 1.0 { (frames.min(MAX_LOOKAHEAD_FRAMES as f64)) as usize } else { 1 }
}

/// A stereo-linked look-ahead limiter with ceiling `ceiling` (linear, positive).
#[derive(Debug, Clone, PartialEq)]
pub struct PeakLimiter {
    sample_rate: f64,
    lookahead: usize,
    ceiling: f64,
    delay: Vec<[f32; 2]>,
    gains: Vec<f64>,
    gain_sum: f64,
    minimum: SlidingMinimum,
    dynamics: AttackRelease,
    at: usize,
    frame: u64,
    envelope: f64,
    applied: f64,
}

impl PeakLimiter {
    /// A limiter with `lookahead_seconds` of look-ahead and `release_seconds` of release, at
    /// `sample_rate`, holding peaks at `ceiling` (linear; non-finite or non-positive becomes 1).
    /// Allocates.
    pub fn new(sample_rate: f64, lookahead_seconds: f64, release_seconds: f64, ceiling: f64) -> Self {
        let rate = crate::usable_sample_rate(sample_rate);
        let lookahead = lookahead_frames(lookahead_seconds, rate);
        let ceiling = if ceiling.is_finite() && ceiling > 0.0 { ceiling.clamp(1e-6, 16.0) } else { 1.0 };
        let dynamics = AttackRelease::new(0.0, release_seconds, rate);
        let mut limiter = Self {
            sample_rate: rate,
            lookahead,
            ceiling,
            delay: vec![[0.0; 2]; lookahead],
            gains: vec![1.0; lookahead + 1],
            gain_sum: (lookahead + 1) as f64,
            minimum: SlidingMinimum::new(lookahead + 1),
            dynamics,
            at: 0,
            frame: 0,
            envelope: 1.0,
            applied: 1.0,
        };
        limiter.reset();
        limiter
    }

    /// Sets the release time for the gain follower without allocating.
    pub fn set_release(&mut self, release_seconds: f64) {
        self.dynamics = AttackRelease::new(0.0, release_seconds, self.sample_rate);
    }

    /// Clears the delay line and gain history; does not allocate.
    pub fn reset(&mut self) {
        self.delay.fill([0.0; 2]);
        self.gains.fill(1.0);
        self.gain_sum = self.gains.len() as f64;
        self.minimum.clear();
        self.at = 0;
        self.frame = 0;
        self.envelope = 1.0;
        self.applied = 1.0;
    }

    /// The limiter's latency in frames (its look-ahead).
    pub fn latency(&self) -> u32 {
        u32::try_from(self.lookahead).unwrap_or(u32::MAX)
    }

    /// The ceiling as a linear gain.
    pub fn ceiling(&self) -> f64 {
        self.ceiling
    }

    /// The gain applied to the last frame that came out (0..1).
    pub fn applied_gain(&self) -> f64 {
        self.applied
    }

    /// The gain reduction of the last frame that came out, in decibels (zero or positive).
    pub fn gain_reduction_db(&self) -> f64 {
        if self.applied > 0.0 { (-20.0 * self.applied.log10()).max(0.0) } else { f64::INFINITY }
    }

    /// Limits `buffer` in place with the limiter's fixed ceiling (interleaved stereo); a trailing
    /// odd sample is left as it is. Never allocates.
    pub fn process(&mut self, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0.iter_mut() {
            self.process_frame(frame, 1.0, self.ceiling);
        }
    }

    /// Limits one stereo frame with a per-frame input `drive` and linear `ceiling`. Devices with
    /// smoothed drive or ceiling controls call this for every frame; non-finite controls are made
    /// safe. Never allocates.
    pub fn process_frame(&mut self, frame: &mut [f32; 2], drive: f64, ceiling: f64) {
        let window = self.gains.len();
        let delay_len = self.delay.len();
        if window == 0 || delay_len == 0 {
            return;
        }
        let drive = if drive.is_finite() { drive } else { 0.0 };
        let ceiling = if ceiling.is_finite() { ceiling.clamp(1e-6, 16.0) } else { 1.0 };
        let mut clean = [0.0f64; 2];
        for (sample, slot) in frame.iter().zip(&mut clean) {
            let x = f64::from(*sample) * drive;
            *slot = if x.is_finite() { x.clamp(-1e12, 1e12) } else { 0.0 };
        }
        let peak = clean[0].abs().max(clean[1].abs());
        let needed = if peak > ceiling { ceiling / peak } else { 1.0 };
        let smallest = self.minimum.push(self.frame, needed);
        // Instant fall, slow release (attack time zero).
        self.envelope = self.dynamics.fall(self.envelope, smallest);
        let old = self.gains.get(self.at % window).copied().unwrap_or(1.0);
        if let Some(slot) = self.gains.get_mut(self.at % window) {
            *slot = self.envelope;
        }
        self.gain_sum += self.envelope - old;
        if self.at % window == window - 1 {
            self.gain_sum = self.gains.iter().sum();
        }
        let gain = (self.gain_sum / window as f64).clamp(0.0, 1.0);
        let slot_at = self.at % delay_len;
        let delayed = self.delay.get(slot_at).copied().unwrap_or([0.0; 2]);
        if let Some(slot) = self.delay.get_mut(slot_at) {
            *slot = [clean[0] as f32, clean[1] as f32];
        }
        for (sample, x) in frame.iter_mut().zip(delayed) {
            let value = f64::from(x) * gain;
            let clamped = value.clamp(-ceiling, ceiling);
            *sample = clamped as f32;
        }
        self.applied = gain;
        self.frame = self.frame.wrapping_add(1);
        self.at = (self.at + 1) % (delay_len.saturating_mul(window)).max(1);
    }

    /// The release follower (instant attack, one-pole release).
    #[doc(hidden)]
    pub fn dynamics(&self) -> &AttackRelease {
        &self.dynamics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_a_loud_sine_under_the_ceiling_and_reports_its_lookahead() {
        let sr = 48_000.0;
        let mut limiter = PeakLimiter::new(sr, 0.001, 0.05, 1.0);
        assert_eq!(limiter.latency(), 48);
        let mut buffer: Vec<f32> = (0..(sr as usize))
            .flat_map(|n| {
                let v = 4.0 * (std::f32::consts::TAU * 1000.0 * n as f32 / sr as f32).sin();
                [v, v]
            })
            .collect();
        limiter.process(&mut buffer);
        let peak = buffer.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(peak <= 1.0 + 1e-6, "{peak}");
        assert!(peak > 0.9, "{peak}");
    }

    #[test]
    fn passes_quiet_signal_through_delayed_and_unchanged() {
        let sr = 48_000.0;
        let mut limiter = PeakLimiter::new(sr, 0.001, 0.05, 1.0);
        let input: Vec<f32> = (0..2000).flat_map(|n| [((n % 17) as f32 - 8.0) / 32.0, 0.1]).collect();
        let mut output = input.clone();
        limiter.process(&mut output);
        let latency = limiter.latency() as usize * 2;
        assert!(output[..latency].iter().all(|&v| v == 0.0));
        assert_eq!(output[latency..], input[..input.len() - latency]);
        assert_eq!(limiter.gain_reduction_db(), 0.0);
    }

    #[test]
    fn reset_clears_the_delay_and_hostile_values_stay_bounded() {
        let sr = 48_000.0;
        let mut limiter = PeakLimiter::new(sr, 0.001, 0.05, 1.0);
        let mut loud: Vec<f32> =
            (0..4000).flat_map(|n| if n % 431 == 0 { [1e30f32, f32::NAN] } else { [0.5, -0.5] }).collect();
        limiter.process(&mut loud);
        assert!(loud.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-6));
        limiter.reset();
        let mut silence = vec![0.0f32; 2000];
        limiter.process(&mut silence);
        assert!(silence.iter().all(|&v| v == 0.0));
        assert_eq!(limiter.applied_gain(), 1.0);
        // A trailing odd sample is left as it is.
        let mut odd = [0.2f32, 0.1, 0.7];
        limiter.process(&mut odd);
        assert_eq!(odd[2], 0.7);
    }

    #[test]
    fn hostile_sample_rates_stay_bounded() {
        for rate in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -48_000.0, 1.0, 1e300] {
            let mut limiter = PeakLimiter::new(rate, 0.001, 0.05, 1.0);
            assert!(limiter.latency() >= 1);
            assert!(limiter.latency() as usize <= MAX_LOOKAHEAD_FRAMES);
            let mut frame = [0.5f32, -0.5f32];
            limiter.process(&mut frame);
            assert!(frame.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{rate}: {frame:?}");
        }
        assert_eq!(lookahead_frames(1.0, 1e300), MAX_LOOKAHEAD_FRAMES);
    }

    #[test]
    fn a_burst_recovers_with_the_release() {
        let sr = 48_000.0;
        let mut limiter = PeakLimiter::new(sr, 0.001, 0.05, 1.0);
        let mut burst: Vec<f32> = (0..4800)
            .flat_map(|n| {
                let v = 3.0 * (std::f32::consts::TAU * 500.0 * n as f32 / sr as f32).sin();
                [v, v]
            })
            .collect();
        limiter.process(&mut burst);
        let mut quiet: Vec<f32> = (0..(0.5 * sr) as usize).flat_map(|_| [0.01f32, 0.01]).collect();
        limiter.process(&mut quiet);
        assert!(limiter.gain_reduction_db() < 0.5, "{}", limiter.gain_reduction_db());
    }
}
