// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preallocated fractional delay lines and smoothed delay parameters.
//!
//! String segments use four-tap forward Lagrange interpolation (`read`) over a power-of-two
//! ring buffer. The torsional loop uses a first-order Thiran allpass after an integer delay
//! ([`ThiranDelay`]) for cheap fractional tuning. [`DelayParameter`] adds one-pole slew with a
//! short crossfade when its target jumps, so moving the bow or stopping a finger retunes a
//! waveguide without a discontinuity.
//!
//! All buffers are allocated in `new`; `push`, `read`, `read_linear` and `DelayParameter::update`
//! never allocate, lock or touch I/O. Reads clamp hostile delays and non-finite samples.

use crate::violin::config::{WAVE_CEILING, flush, sanitize_wave};

/// Largest ring buffer the module allocates (about 4 MB of f32), so a hostile size cannot
/// overflow the allocator or `next_power_of_two`.
const MAX_DELAY_FRAMES: usize = 1 << 20;

/// A power-of-two ring buffer with causal fractional reads.
///
/// `push` writes the current sample and advances the write index. `read(d)` then returns the
/// input `d` frames before the next push (so `d >= 1` is strictly causal). Non-finite samples,
/// subnormals and extreme magnitudes are cleaned on the way in.
#[derive(Debug, Clone)]
pub struct FractionalDelay {
    buffer: Vec<f32>,
    mask: usize,
    write: usize,
}

impl FractionalDelay {
    /// Allocates a line able to read delays up to at least `max_delay` frames.
    pub fn new(max_delay: usize) -> Self {
        let wanted = max_delay.saturating_add(8).clamp(8, MAX_DELAY_FRAMES);
        let size = wanted.checked_next_power_of_two().unwrap_or(MAX_DELAY_FRAMES).min(MAX_DELAY_FRAMES);
        Self { buffer: vec![0.0; size], mask: size.saturating_sub(1), write: 0 }
    }

    /// Highest read delay in frames. Three guard frames are kept for the interpolation taps.
    #[inline]
    pub fn capacity(&self) -> f32 {
        (self.buffer.len().saturating_sub(4).max(1)) as f32
    }

    /// Empties the line.
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
    }

    /// Writes one sample, flushing tiny/non-finite values and clamping extremes.
    #[inline]
    pub fn push(&mut self, value: f32) {
        let cleaned = sanitize_wave(value);
        if let Some(slot) = self.buffer.get_mut(self.write) {
            *slot = cleaned;
        }
        self.write = self.write.wrapping_add(1) & self.mask;
    }

    /// Reads the sample written `delay` frames ago (`delay` clamped to `1..=capacity`).
    #[inline]
    fn tap(&self, delay: usize) -> f32 {
        if delay == 0 {
            return 0.0;
        }
        let index = self.write.wrapping_sub(delay) & self.mask;
        self.buffer.get(index).copied().unwrap_or(0.0)
    }

    /// Cubic forward-Lagrange interpolation at a fractional delay.
    ///
    /// The four taps are at delays `whole, whole + 1, whole + 2, whole + 3`, which only uses
    /// past samples and is therefore causal for every `delay >= 1`.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let max = self.capacity();
        let delay = if delay.is_finite() { delay.clamp(1.0, max) } else { 1.0 };
        let whole = delay as usize;
        let t = delay - whole as f32;
        if t <= 1.0e-6 {
            return self.tap(whole);
        }
        let y0 = self.tap(whole);
        let y1 = self.tap(whole.saturating_add(1));
        let y2 = self.tap(whole.saturating_add(2));
        let y3 = self.tap(whole.saturating_add(3));
        let tm1 = t - 1.0;
        let tm2 = t - 2.0;
        let tm3 = t - 3.0;
        let w0 = -(tm1 * tm2 * tm3) / 6.0;
        let w1 = (t * tm2 * tm3) / 2.0;
        let w2 = -(t * tm1 * tm3) / 2.0;
        let w3 = (t * tm1 * tm2) / 6.0;
        let out = w0 * y0 + w1 * y1 + w2 * y2 + w3 * y3;
        if out.is_finite() { out.clamp(-WAVE_CEILING, WAVE_CEILING) } else { 0.0 }
    }

    /// Linear interpolation; cheaper and slightly duller than [`Self::read`].
    #[inline]
    pub fn read_linear(&self, delay: f32) -> f32 {
        let max = self.capacity();
        let delay = if delay.is_finite() { delay.clamp(1.0, max) } else { 1.0 };
        let whole = delay as usize;
        let t = delay - whole as f32;
        let y0 = self.tap(whole);
        let y1 = self.tap(whole.saturating_add(1));
        y0 + (y1 - y0) * t
    }

    /// Diagnostic: sum of squared stored samples (not called from the audio path).
    pub fn stored_energy(&self) -> f32 {
        let mut sum = 0.0f32;
        for &value in &self.buffer {
            sum += value * value;
        }
        sum
    }
}

/// First-order Thiran allpass interpolator for a fractional delay in `0.5..=1.5` samples.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThiranAllpass {
    coefficient: f32,
    previous_input: f32,
    previous_output: f32,
}

impl ThiranAllpass {
    /// Creates an allpass at one sample of delay (`coefficient = 0`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the fractional delay, clamped to `0.5..=1.5` samples.
    pub fn set_delay(&mut self, fractional_delay: f32) {
        let d = if fractional_delay.is_finite() { fractional_delay.clamp(0.5, 1.5) } else { 1.0 };
        self.coefficient = (1.0 - d) / (1.0 + d);
    }

    /// Clears filter state.
    pub fn reset(&mut self) {
        self.previous_input = 0.0;
        self.previous_output = 0.0;
    }

    /// Processes one sample: `y = a * (x - y_prev) + x_prev`.
    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let x = sanitize_wave(input);
        let y = self.coefficient * (x - self.previous_output) + self.previous_input;
        self.previous_input = x;
        self.previous_output = flush(y);
        self.previous_output
    }
}

/// An integer ring delay followed by a first-order Thiran allpass for the fractional part.
///
/// Used by the heavily damped torsional waveguide where exact phase linearity is less
/// important than a low-cost fractional read. Delays below 1.5 samples are clamped.
#[derive(Debug, Clone)]
pub struct ThiranDelay {
    line: FractionalDelay,
    allpass: ThiranAllpass,
}

impl ThiranDelay {
    /// Allocates a line for delays up to `max_delay` frames.
    pub fn new(max_delay: usize) -> Self {
        Self { line: FractionalDelay::new(max_delay), allpass: ThiranAllpass::new() }
    }

    /// Empties the delay and filter state.
    pub fn reset(&mut self) {
        self.line.reset();
        self.allpass.reset();
    }

    /// Writes one sample into the loop.
    #[inline]
    pub fn push(&mut self, value: f32) {
        self.line.push(value);
    }

    /// Reads `delay` frames back, using the allpass for the fractional part.
    #[inline]
    pub fn read(&mut self, delay: f32) -> f32 {
        let max = (self.line.capacity() - 1.0).max(1.5);
        let d = if delay.is_finite() { delay.clamp(1.5, max) } else { 1.5 };
        let base = (d - 0.5).floor().max(1.0);
        let fraction = (d - base).clamp(0.5, 1.5);
        let integer_sample = self.line.read(base);
        self.allpass.set_delay(fraction);
        self.allpass.process(integer_sample)
    }
}

/// One frame's read description: either a single smoothed delay or a crossfade between two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayRead {
    /// Current (new) delay in frames.
    pub delay: f32,
    /// Previous delay in frames; only used while `blend < 1`.
    pub old_delay: f32,
    /// Crossfade position, 0 (old) to 1 (new).
    pub blend: f32,
}

impl DelayRead {
    /// Evaluates the (possibly crossfaded) read from `line`.
    #[inline]
    pub fn read_from(&self, line: &FractionalDelay) -> f32 {
        if self.blend >= 0.9999 {
            line.read(self.delay)
        } else {
            let old = line.read(self.old_delay);
            let new = line.read(self.delay);
            old + (new - old) * self.blend.clamp(0.0, 1.0)
        }
    }

    /// Creates a shifted copy of the read for a bow-width tap.
    #[inline]
    pub fn with_offset(&self, offset: f32) -> Self {
        let offset = if offset.is_finite() { offset } else { 0.0 };
        Self { delay: self.delay + offset, old_delay: self.old_delay + offset, blend: self.blend }
    }
}

/// Smoothed, slew-limited delay parameter with a click-free jump crossfade.
#[derive(Debug, Clone)]
pub struct DelayParameter {
    current: f32,
    target: f32,
    previous_target: f32,
    old: f32,
    blend: f32,
    smoothing: f32,
    max_slew: f32,
    min_delay: f32,
    max_delay: f32,
    crossfade_jump: f32,
    crossfade_step: f32,
    primed: bool,
}

impl DelayParameter {
    /// Creates a parameter starting at `initial_delay` frames, clamped to `min..=max`.
    ///
    /// `smoothing_tau` is the one-pole time constant for small moves, `max_slew` caps the change
    /// in frames per frame, and a target jump larger than `crossfade_jump` frames starts a
    /// linear crossfade over `crossfade_samples` frames.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        initial_delay: f32,
        min_delay: f32,
        max_delay: f32,
        smoothing_tau: f32,
        max_slew: f32,
        crossfade_jump: f32,
        crossfade_samples: u32,
        sample_rate: f32,
    ) -> Self {
        let min_delay = if min_delay.is_finite() && min_delay >= 1.0 { min_delay } else { 1.0 };
        let max_delay = if max_delay.is_finite() && max_delay > min_delay { max_delay } else { min_delay + 1.0 };
        let initial = if initial_delay.is_finite() { initial_delay.clamp(min_delay, max_delay) } else { min_delay };
        let smoothing = if smoothing_tau.is_finite() && smoothing_tau > 0.0 {
            let rate = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
            let x = 1.0 / (smoothing_tau * rate);
            if x > 0.0 { 1.0 - (-x).exp() } else { 1.0 }
        } else {
            1.0
        };
        let crossfade_samples = crossfade_samples.max(1);
        Self {
            current: initial,
            target: initial,
            previous_target: initial,
            old: initial,
            blend: 1.0,
            smoothing,
            max_slew: if max_slew.is_finite() && max_slew > 0.0 { max_slew } else { 0.5 },
            min_delay,
            max_delay,
            crossfade_jump: if crossfade_jump.is_finite() && crossfade_jump > 0.0 { crossfade_jump } else { 4.0 },
            crossfade_step: 1.0 / crossfade_samples as f32,
            primed: true,
        }
    }

    /// Clears the smoother to `delay` frames and forgets any pending target.
    pub fn reset(&mut self, delay: f32) {
        let initial = if delay.is_finite() { delay.clamp(self.min_delay, self.max_delay) } else { self.min_delay };
        self.current = initial;
        self.target = initial;
        self.previous_target = initial;
        self.old = initial;
        self.blend = 1.0;
        self.primed = true;
    }

    /// Sets the next target in frames; sanitized on the next [`Self::update`].
    #[inline]
    pub fn set_target(&mut self, delay: f32) {
        self.target = delay;
    }

    /// Current smoothed delay in frames.
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Advances one sample and returns the read description for this frame.
    #[inline]
    pub fn update(&mut self) -> DelayRead {
        let target =
            if self.target.is_finite() { self.target.clamp(self.min_delay, self.max_delay) } else { self.current };
        if !self.primed {
            self.current = target;
            self.old = target;
            self.previous_target = target;
            self.target = target;
            self.blend = 1.0;
            self.primed = true;
        } else {
            let jumped = (target - self.previous_target).abs() > self.crossfade_jump;
            if jumped && self.blend >= 1.0 {
                self.old = self.current;
                self.current = target;
                self.blend = 0.0;
            } else {
                let delta = (target - self.current) * self.smoothing;
                let delta = delta.clamp(-self.max_slew, self.max_slew);
                self.current = (self.current + delta).clamp(self.min_delay, self.max_delay);
            }
            self.previous_target = target;
            self.target = target;
            if self.blend < 1.0 {
                self.blend = (self.blend + self.crossfade_step).min(1.0);
                if self.blend >= 1.0 {
                    self.old = self.current;
                }
            }
        }
        DelayRead { delay: self.current, old_delay: self.old, blend: self.blend }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_reads_reconstruct_a_ramp() {
        let mut line = FractionalDelay::new(32);
        for n in 0..64 {
            line.push(n as f32);
        }
        // `read(d)` with d = integer + fraction interpolates between sample delays.
        for &d in &[1.0f32, 1.5, 2.25, 7.75, 12.0] {
            let expected = 64.0 - d;
            let actual = line.read(d);
            assert!((actual - expected).abs() < 0.05, "d={d}: {actual} vs {expected}");
        }
        // Linear interpolation is exact on a ramp too, and clamped hostile delays stay finite.
        assert!((line.read_linear(3.4) - (64.0 - 3.4)).abs() < 1e-3);
        assert!(line.read(f32::NAN).is_finite());
        assert!(line.read(f32::INFINITY).is_finite());
        assert!(line.read(-50.0).is_finite());
    }

    #[test]
    fn integer_delay_is_exact_and_non_finite_input_is_flushed() {
        let mut line = FractionalDelay::new(16);
        for value in [1.0f32, 2.0, f32::NAN, 4.0, f32::INFINITY, 6.0] {
            line.push(value);
        }
        // The most recent push was 6.0 at delay 1; NAN/INFINITY became 0.
        assert_eq!(line.read(1.0), 6.0);
        assert_eq!(line.read(2.0), 0.0);
        assert_eq!(line.read(3.0), 4.0);
        assert_eq!(line.read(4.0), 0.0);
        assert_eq!(line.read(5.0), 2.0);
        assert_eq!(line.read(6.0), 1.0);
        // Huge finite samples are clamped instead of overflowing later arithmetic.
        line.push(1.0e30);
        assert!(line.read(1.0).abs() <= WAVE_CEILING);
    }

    #[test]
    fn thiran_allpass_has_unity_dc_gain_and_expected_one_sample_delay() {
        let mut one = ThiranAllpass::new();
        one.set_delay(1.0);
        assert_eq!(one.process(1.0), 0.0);
        assert_eq!(one.process(0.0), 1.0);
        let mut half = ThiranAllpass::new();
        half.set_delay(0.5);
        let mut last = 0.0;
        for _ in 0..200 {
            last = half.process(1.0);
        }
        assert!((last - 1.0).abs() < 1e-4, "dc gain {last}");
        assert!(half.process(f32::NAN).is_finite());
        let mut delay = ThiranDelay::new(64);
        for n in 0..64 {
            delay.push(n as f32);
        }
        let out = delay.read(4.0);
        assert!(out.is_finite() && out.abs() < 100.0);
    }

    #[test]
    fn delay_parameter_slews_small_moves_and_crossfades_jumps() {
        let mut param = DelayParameter::new(10.0, 1.0, 100.0, 0.001, 0.5, 4.0, 16, 48_000.0);
        param.set_target(11.0);
        let mut previous = 10.0;
        for _ in 0..320 {
            let read = param.update();
            assert!(read.delay >= previous && read.delay <= 11.0);
            assert!(read.delay - previous <= 0.5001);
            previous = read.delay;
        }
        assert!((param.current() - 11.0).abs() < 0.01);

        // A large jump starts a bounded crossfade rather than a step.
        let mut line = FractionalDelay::new(128);
        for n in 0..128 {
            line.push((n as f32).sin());
        }
        param.set_target(40.0);
        let first = param.update();
        assert!(first.blend < 1.0);
        assert!((first.delay - 40.0).abs() < 1e-5);
        assert!((first.old_delay - 11.0).abs() < 0.05);
        assert!(first.read_from(&line).is_finite());
        for _ in 0..20 {
            let read = param.update();
            assert!(read.read_from(&line).is_finite());
        }
        assert_eq!(param.update().blend, 1.0);
        // Hostile targets keep the current delay instead of poisoning the smoother.
        param.set_target(f32::NAN);
        let read = param.update();
        assert!(read.delay.is_finite());
    }
}
