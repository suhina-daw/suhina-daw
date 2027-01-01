// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chroma's Halo: a short, windowed grain cloud over the recent post-limiter signal, plus the
//! frozen copy of that history that Freeze holds.
//!
//! The cloud keeps a ring of the last [`HALO_SECONDS`] of audio. Four Hann-windowed grains play
//! overlapping slices from it, one starting every quarter of the grain length, each reading at a
//! slightly different slower-than-real-time rate and from a random recent offset. Their Hann
//! windows sum to two, so summing them at half gain is a convex combination of the recent signal:
//! the blur cannot overshoot the signal that went in. Freeze latches a second ring: while Freeze
//! is on that ring and its write position stop moving, its cloud keeps reading the held texture,
//! and an engaging/releasing crossfade moves between the live and held clouds.

use suhina_dsp::Smoother;

/// Longest history the cloud reads, in seconds.
pub(crate) const HALO_SECONDS: f64 = 0.30;
/// A grain's length, in seconds.
pub(crate) const GRAIN_SECONDS: f64 = 0.064;
/// How many overlapping grains the cloud sums.
const VOICES: usize = 4;
/// Where a grain starts in the recent history, in seconds before the write pointer (low, high).
const DELAY_SECONDS: (f64, f64) = (0.030, 0.145);
/// A grain's playback rate range: slightly slower than live gives a soft, blurred tail.
const RATE_RANGE: (f64, f64) = (0.72, 1.0);
/// Freeze crossfade length, in seconds.
pub(crate) const FREEZE_SECONDS: f64 = 0.03;
/// Seed shared by the live and held clouds so they start in step.
const SEED: u32 = 0x4348_524f;

#[derive(Debug, Clone, Copy, Default)]
struct Grain {
    /// Read position in the history ring, in frames, kept modulo its length.
    position: f64,
    /// Frames left in this grain.
    remaining: u32,
    /// Playback rate (below one for a smear).
    rate: f64,
}

/// One deterministic stereo grain cloud over its own history ring.
pub(crate) struct HaloCloud {
    history: Vec<[f32; 2]>,
    capacity: usize,
    /// Where the next input goes; only moves while the cloud is writing.
    write: usize,
    grain_len: u32,
    delay_frames: (f64, f64),
    grains: [Grain; VOICES],
    rng: u32,
}

/// The next pseudo-random number in `0..1`.
fn next_random(rng: &mut u32) -> f64 {
    *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    f64::from(*rng >> 8) / f64::from(1u32 << 24)
}

/// A random start position in the recent history and a playback rate.
fn draw_grain(rng: &mut u32, write: usize, capacity: usize, delay_frames: (f64, f64)) -> (f64, f64) {
    let low = delay_frames.0;
    let high = delay_frames.1.max(low);
    let delay = low + next_random(rng) * (high - low);
    let capacity_f = capacity.max(1) as f64;
    let position = (write as f64 - delay).rem_euclid(capacity_f);
    let rate = RATE_RANGE.0 + next_random(rng) * (RATE_RANGE.1 - RATE_RANGE.0);
    (position, rate)
}

impl HaloCloud {
    /// Allocates the history and resets the cloud. Off the audio thread.
    pub(crate) fn new(sample_rate: f64) -> Self {
        let capacity = (HALO_SECONDS * sample_rate).ceil().clamp(64.0, 1.0e8) as usize;
        let grain_len = (GRAIN_SECONDS * sample_rate).round().clamp(1.0, f64::from(u32::MAX)) as u32;
        let delay_frames = (DELAY_SECONDS.0 * sample_rate, DELAY_SECONDS.1 * sample_rate);
        let mut cloud = Self {
            history: vec![[0.0; 2]; capacity],
            capacity,
            write: 0,
            grain_len,
            delay_frames,
            grains: [Grain::default(); VOICES],
            rng: SEED,
        };
        cloud.reset();
        cloud
    }

    /// Clears the history and the grains. Does not allocate.
    pub(crate) fn reset(&mut self) {
        self.history.fill([0.0; 2]);
        self.write = 0;
        let mut rng = SEED;
        let grain_len = self.grain_len.max(1);
        for (index, grain) in self.grains.iter_mut().enumerate() {
            let age = (grain_len as u64 * index as u64 / VOICES as u64) as u32;
            let remaining = grain_len.saturating_sub(age).max(1);
            let (position, rate) = draw_grain(&mut rng, self.write, self.capacity, self.delay_frames);
            *grain = Grain { position, remaining, rate };
        }
        self.rng = rng;
    }

    /// One frame: writes `input` when `write_input` is set, advances the cloud and returns the
    /// blurred stereo sum. Never allocates.
    pub(crate) fn process(&mut self, input: [f64; 2], write_input: bool) -> [f64; 2] {
        if self.history.is_empty() || self.capacity == 0 || self.grain_len == 0 {
            return [0.0; 2];
        }
        if write_input {
            let clean = [
                if input[0].is_finite() { input[0] as f32 } else { 0.0 },
                if input[1].is_finite() { input[1] as f32 } else { 0.0 },
            ];
            if let Some(slot) = self.history.get_mut(self.write) {
                *slot = clean;
            }
            self.write = (self.write + 1) % self.capacity;
        }
        let capacity_f = self.capacity as f64;
        let grain_len = self.grain_len;
        let grain_len_f = f64::from(grain_len);
        let write = self.write;
        let mut rng = self.rng;
        let mut sum = [0.0f64; 2];
        for grain in &mut self.grains {
            if grain.remaining == 0 {
                let (position, rate) = draw_grain(&mut rng, write, self.capacity, self.delay_frames);
                grain.position = position;
                grain.rate = rate;
                grain.remaining = grain_len;
            }
            let elapsed = grain_len.saturating_sub(grain.remaining);
            let phase = f64::from(elapsed) / grain_len_f;
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * phase).cos();
            let position = if grain.position.is_finite() { grain.position.rem_euclid(capacity_f) } else { 0.0 };
            let base = position.floor() as usize % self.capacity;
            let next = (base + 1) % self.capacity;
            let frac = (position - position.floor()) as f32;
            let a = self.history.get(base).copied().unwrap_or([0.0; 2]);
            let b = self.history.get(next).copied().unwrap_or([0.0; 2]);
            for (total, (a, b)) in sum.iter_mut().zip(a.into_iter().zip(b)) {
                let sample = f64::from(a) + (f64::from(b) - f64::from(a)) * f64::from(frac);
                *total += sample * window;
            }
            grain.position = (position + grain.rate.max(0.0)).rem_euclid(capacity_f);
            grain.remaining = grain.remaining.saturating_sub(1);
        }
        self.rng = rng;
        // Four evenly staggered Hann grains sum to two; half gain keeps the cloud a convex blend.
        [sum[0] * 0.5, sum[1] * 0.5]
    }
}

/// The live cloud, the held cloud, and the crossfade between them for Freeze.
pub(crate) struct StereoHalo {
    live: HaloCloud,
    held: HaloCloud,
    freeze: Smoother,
}

impl StereoHalo {
    /// Allocates the two history rings. Off the audio thread.
    pub(crate) fn new(sample_rate: f64) -> Self {
        let ramp = Smoother::ramp_frames(FREEZE_SECONDS, sample_rate);
        Self { live: HaloCloud::new(sample_rate), held: HaloCloud::new(sample_rate), freeze: Smoother::new(0.0, ramp) }
    }

    /// Clears both clouds and settles the Freeze crossfade at `freeze_on`. Does not allocate.
    pub(crate) fn reset(&mut self, freeze_on: bool) {
        self.live.reset();
        self.held.reset();
        self.freeze.reset(if freeze_on { 1.0 } else { 0.0 });
    }

    /// Starts the Freeze crossfade toward on (1) or off (0).
    pub(crate) fn set_freeze_target(&mut self, freeze_on: bool) {
        self.freeze.set_target(if freeze_on { 1.0 } else { 0.0 });
    }

    /// The Freeze crossfade's current position: 0 live, 1 held.
    pub(crate) fn freeze_mix(&self) -> f32 {
        self.freeze.current()
    }

    /// Processes one frame through both clouds and crossfades between them at the Freeze
    /// position. While `freeze_on` is set the held cloud's history and write pointer stand still,
    /// so its texture is latched. Never allocates.
    pub(crate) fn process(&mut self, input: [f64; 2], freeze_on: bool) -> [f64; 2] {
        let live = self.live.process(input, true);
        let held = self.held.process(input, !freeze_on);
        let mix = f64::from(self.freeze.next_value()).clamp(0.0, 1.0);
        [live[0] + (held[0] - live[0]) * mix, live[1] + (held[1] - live[1]) * mix]
    }
}
