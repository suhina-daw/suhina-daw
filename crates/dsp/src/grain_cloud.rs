// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Grain clouds: a short history ring read by overlapping Hann-windowed grains, with a mode
//! that holds the history and write position still so a frozen texture keeps sounding.
//!
//! Four grains play overlapping slices of the recent input, staggered by an exact quarter of the
//! grain length. Each reads at a rate at or below real time and starts at a random position old
//! enough that its whole travel stays behind the write position, even while Freeze holds the
//! write position. The four Hann windows sum to two, so summing them at half gain is a convex
//! combination of recent input and cannot overshoot it.

/// Default length of the history ring, in seconds.
pub const DEFAULT_HISTORY_SECONDS: f64 = 0.30;
/// Default grain length, in seconds.
pub const DEFAULT_GRAIN_SECONDS: f64 = 0.064;
/// Default start-delay range before the write position, in seconds (low, high).
pub const DEFAULT_DELAY_SECONDS: (f64, f64) = (0.030, 0.145);
/// Default grain playback-rate range, below or at real time.
pub const DEFAULT_RATE_RANGE: (f64, f64) = (0.72, 1.0);
/// Default seed for the grain choices.
pub const DEFAULT_SEED: u32 = 0x4348_524f;
/// How many overlapping grains the cloud sums.
const VOICES: usize = 4;
/// Frames kept between a grain's farthest travel and the write position, for interpolation.
const SEAM_MARGIN_FRAMES: f64 = 2.0;

/// Settings for a [`GrainCloud`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainCloudConfig {
    /// Length of the history ring, in seconds.
    pub history_seconds: f64,
    /// Length of one grain, in seconds; rounded to a whole number of four-frame quarters.
    pub grain_seconds: f64,
    /// Range of a grain's start delay before the write position, in seconds.
    pub delay_seconds: (f64, f64),
    /// Range of a grain's playback rate.
    pub rate: (f64, f64),
    /// Seed of the deterministic random choices.
    pub seed: u32,
}

impl Default for GrainCloudConfig {
    fn default() -> Self {
        Self {
            history_seconds: DEFAULT_HISTORY_SECONDS,
            grain_seconds: DEFAULT_GRAIN_SECONDS,
            delay_seconds: DEFAULT_DELAY_SECONDS,
            rate: DEFAULT_RATE_RANGE,
            seed: DEFAULT_SEED,
        }
    }
}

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
pub struct GrainCloud {
    history: Vec<[f32; 2]>,
    capacity: usize,
    /// Where the next input goes; only moves while the cloud is writing.
    write: usize,
    grain_len: u32,
    delay_frames: (f64, f64),
    rate_range: (f64, f64),
    seed: u32,
    grains: [Grain; VOICES],
    rng: u32,
}

/// The next pseudo-random number in `0..1`.
fn next_random(rng: &mut u32) -> f64 {
    *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    f64::from(*rng >> 8) / f64::from(1u32 << 24)
}

/// A random start position in the recent history and a playback rate. The delay is drawn after
/// the rate and is at least the grain's whole travel plus a margin, so a grain never reaches the
/// write position (or wraps across the history seam during a freeze).
fn draw_grain(
    rng: &mut u32,
    write: usize,
    capacity: usize,
    delay_frames: (f64, f64),
    grain_len: u32,
    rate_range: (f64, f64),
) -> (f64, f64) {
    let rate_low = rate_range.0.max(0.0);
    let rate_high = rate_range.1.max(rate_low);
    let rate = rate_low + next_random(rng) * (rate_high - rate_low);
    let travel = rate * f64::from(grain_len) + SEAM_MARGIN_FRAMES;
    let low = delay_frames.0.max(travel);
    let high = delay_frames.1.max(low);
    let delay = low + next_random(rng) * (high - low);
    let capacity_f = capacity.max(1) as f64;
    let position = (write as f64 - delay).rem_euclid(capacity_f);
    (position, rate)
}

impl GrainCloud {
    /// Allocates the history and resets the cloud. Off the audio thread.
    pub fn new(sample_rate: f64, config: GrainCloudConfig) -> Self {
        let sample_rate = crate::usable_sample_rate(sample_rate);
        let history_seconds =
            if config.history_seconds.is_finite() { config.history_seconds.max(0.01) } else { DEFAULT_HISTORY_SECONDS };
        let capacity = (history_seconds * sample_rate).ceil().clamp(64.0, 1.0e8) as usize;
        let grain_seconds =
            if config.grain_seconds.is_finite() { config.grain_seconds.max(0.0) } else { DEFAULT_GRAIN_SECONDS };
        let quarters = (grain_seconds * sample_rate / f64::from(VOICES as u32)).round();
        let quarters =
            if quarters.is_finite() { quarters.clamp(1.0, f64::from(u32::MAX / VOICES as u32)) as u32 } else { 1 };
        let grain_len = quarters.saturating_mul(VOICES as u32).max(VOICES as u32);
        let delay_from =
            if config.delay_seconds.0.is_finite() { config.delay_seconds.0.max(0.0) } else { DEFAULT_DELAY_SECONDS.0 };
        let delay_to = if config.delay_seconds.1.is_finite() {
            config.delay_seconds.1.max(delay_from)
        } else {
            DEFAULT_DELAY_SECONDS.1.max(delay_from)
        };
        let rate_from = if config.rate.0.is_finite() { config.rate.0.max(0.0) } else { DEFAULT_RATE_RANGE.0 };
        let rate_to =
            if config.rate.1.is_finite() { config.rate.1.max(rate_from) } else { DEFAULT_RATE_RANGE.1.max(rate_from) };
        let mut cloud = Self {
            history: vec![[0.0; 2]; capacity],
            capacity,
            write: 0,
            grain_len,
            delay_frames: (delay_from * sample_rate, delay_to * sample_rate),
            rate_range: (rate_from, rate_to),
            seed: config.seed,
            grains: [Grain::default(); VOICES],
            rng: config.seed,
        };
        cloud.reset();
        cloud
    }

    /// Clears the history and the grains. Does not allocate.
    pub fn reset(&mut self) {
        self.history.fill([0.0; 2]);
        self.write = 0;
        let mut rng = self.seed;
        let grain_len = self.grain_len.max(1);
        for (index, grain) in self.grains.iter_mut().enumerate() {
            let age = (grain_len as u64 * index as u64 / VOICES as u64) as u32;
            let remaining = grain_len.saturating_sub(age).max(1);
            let (position, rate) =
                draw_grain(&mut rng, self.write, self.capacity, self.delay_frames, grain_len, self.rate_range);
            *grain = Grain { position, remaining, rate };
        }
        self.rng = rng;
    }

    /// One frame: writes `input` when `write_input` is set, advances the cloud and returns the
    /// blurred stereo sum. When `write_input` is false the history and write position stand still,
    /// holding the texture for Freeze. Never allocates.
    pub fn process(&mut self, input: [f64; 2], write_input: bool) -> [f64; 2] {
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
                let (position, rate) =
                    draw_grain(&mut rng, write, self.capacity, self.delay_frames, grain_len, self.rate_range);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: &mut u32) -> [f64; 2] {
        let mut sample = || {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(*seed >> 8) / f64::from(1u32 << 24) * 2.0 - 1.0
        };
        [sample(), sample()]
    }

    #[test]
    fn the_grain_length_is_a_multiple_of_four_at_every_rate() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0, 384_000.0] {
            let cloud = GrainCloud::new(rate, GrainCloudConfig::default());
            assert_eq!(cloud.grain_len % 4, 0, "{rate} Hz: {}", cloud.grain_len);
            assert!(cloud.grain_len >= 4);
            let quarter = cloud.grain_len / 4;
            for step in 0..cloud.grain_len {
                let sum: f64 = (0..4)
                    .map(|voice| {
                        let phase = ((step + voice * quarter) % cloud.grain_len) as f64 / f64::from(cloud.grain_len);
                        0.5 - 0.5 * (std::f64::consts::TAU * phase).cos()
                    })
                    .sum();
                assert!((sum - 2.0).abs() < 1e-12, "{rate} Hz step {step}: {sum}");
            }
        }
    }

    #[test]
    fn frozen_grains_never_read_across_the_write_position() {
        let mut cloud = GrainCloud::new(48_000.0, GrainCloudConfig::default());
        let mut seed = 0x1234_5678u32;
        for _ in 0..(cloud.capacity * 2) {
            let _ = cloud.process(noise(&mut seed), true);
        }
        let write = cloud.write;
        let capacity = cloud.capacity as f64;
        for _ in 0..(cloud.grain_len * 5) {
            let _ = cloud.process([0.0; 2], false);
            assert_eq!(cloud.write, write, "the write position stays held");
            for grain in &cloud.grains {
                let distance = (write as f64 - grain.position).rem_euclid(capacity);
                assert!(distance > 1.0, "a frozen grain reads across the write position ({distance} frames away)");
            }
        }
    }
}
