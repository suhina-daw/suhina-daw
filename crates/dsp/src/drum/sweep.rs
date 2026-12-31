// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A pitched sine oscillator whose frequency falls exponentially from a swept pitch to its base
//! over a sweep time: the body of a kick drum or a tom.

use super::{finite_or, usable_rate};
use crate::oscillator::{Oscillator, Waveform};

/// A sine oscillator with a one-shot exponential pitch sweep down to its base pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepOsc {
    osc: Oscillator,
    elapsed: f64,
}

impl Default for SweepOsc {
    fn default() -> Self {
        Self::new()
    }
}

impl SweepOsc {
    /// A silent oscillator at phase zero, not yet swept.
    pub fn new() -> Self {
        Self { osc: Oscillator::new(0.0), elapsed: 0.0 }
    }

    /// Starts a new hit: phase zero and the sweep at its beginning.
    pub fn reset(&mut self) {
        self.osc.reset();
        self.elapsed = 0.0;
    }

    /// Advances one sample. The frequency starts at `base_hz · 2^sweep_octaves` and falls
    /// exponentially to `base_hz` over `sweep_seconds`; after that it stays at `base_hz`.
    ///
    /// Non-finite or negative arguments fall back to silence (no frequency or sweep), and the
    /// frequency is limited below Nyquist, so the output is always finite.
    #[inline]
    pub fn tick(&mut self, base_hz: f64, sweep_octaves: f64, sweep_seconds: f64, sample_rate: f64) -> f64 {
        let rate = usable_rate(sample_rate);
        let base = finite_or(base_hz, (0.0, rate * 0.49), 0.0);
        let octaves = finite_or(sweep_octaves, (0.0, 10.0), 0.0);
        let seconds = finite_or(sweep_seconds, (0.0, 60.0), 0.0);
        let swept =
            if seconds > 0.0 && self.elapsed < seconds { octaves * (1.0 - self.elapsed / seconds) } else { 0.0 };
        let frequency = base * 2f64.powf(swept);
        if self.elapsed < 60.0 {
            self.elapsed += 1.0 / rate;
        }
        if base <= 0.0 {
            // No frequency: silence, without sampling the oscillator's held phase.
            return 0.0;
        }
        self.osc.tick(Waveform::Sine, 0.0, frequency, rate)
    }
}

#[test]
fn a_zero_sweep_is_a_plain_sine_at_the_base_pitch() {
    let mut sweep = SweepOsc::new();
    let mut plain = Oscillator::new(0.0);
    for _ in 0..4_800 {
        let a = sweep.tick(110.0, 0.0, 0.1, 48_000.0);
        let b = plain.tick(Waveform::Sine, 0.0, 110.0, 48_000.0);
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    }
}

#[test]
fn the_pitch_falls_by_the_sweep_and_lands_on_the_base_pitch() {
    // Count zero crossings over windows to measure the pitch at the start, middle and end.
    let sr = 48_000.0;
    let mut sweep = SweepOsc::new();
    let base = 50.0;
    let octaves = 2.0;
    let seconds = 0.2;
    let frames = (seconds * sr) as usize;
    let mut samples = Vec::with_capacity(frames * 2 + 4_800);
    for _ in 0..frames * 2 + 4_800 {
        samples.push(sweep.tick(base, octaves, seconds, sr));
    }
    let frequency = |window: &[f64]| {
        let crossings = window.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
        crossings as f64 * sr / window.len() as f64 / 2.0
    };
    let start = frequency(&samples[0..(0.02 * sr) as usize]);
    let middle = frequency(&samples[(0.09 * sr) as usize..(0.11 * sr) as usize]);
    let end = frequency(&samples[frames..frames + (0.05 * sr) as usize]);
    assert!(start > 150.0, "starts near 200 Hz: {start}");
    assert!(middle > 80.0 && middle < 140.0, "middle near sqrt(2) × 50? {middle}");
    assert!((end - base).abs() < 1.0, "ends at {base} Hz: {end}");
}

#[test]
fn resetting_restarts_the_phase_and_sweep() {
    let mut sweep = SweepOsc::new();
    for _ in 0..1_000 {
        let _ = sweep.tick(60.0, 2.0, 0.05, 48_000.0);
    }
    sweep.reset();
    let mut fresh = SweepOsc::new();
    for _ in 0..200 {
        assert_eq!(sweep.tick(60.0, 2.0, 0.05, 48_000.0), fresh.tick(60.0, 2.0, 0.05, 48_000.0));
    }
}

#[test]
fn hostile_arguments_are_finite_and_bounded() {
    let mut sweep = SweepOsc::new();
    for (base, octaves, seconds, rate) in [
        (f64::NAN, f64::NAN, f64::NAN, f64::NAN),
        (f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::INFINITY),
        (-50.0, -2.0, -1.0, 0.0),
        (1e300, 1e300, 1e300, 48_000.0),
        (440.0, 4.0, 0.05, -48_000.0),
        (440.0, 4.0, 0.05, 8.0),
    ] {
        for _ in 0..512 {
            let sample = sweep.tick(base, octaves, seconds, rate);
            assert!(sample.is_finite() && sample.abs() <= 1.0, "{base} {octaves} {seconds} {rate}: {sample}");
        }
    }
    // A hostile base frequency is silence, not a stuck DC or a NaN.
    let mut silent = SweepOsc::new();
    for _ in 0..128 {
        assert_eq!(silent.tick(f64::NAN, 2.0, 0.1, 48_000.0), 0.0);
    }
    // Even after the oscillator has run and holds a non-zero phase, an invalid base is silence
    // rather than the held phase sampled at zero frequency.
    let mut held = SweepOsc::new();
    let _ = held.tick(12_000.0, 0.0, 0.0, 48_000.0);
    for _ in 0..128 {
        assert_eq!(held.tick(f64::NAN, 0.0, 0.0, 48_000.0), 0.0);
        assert_eq!(held.tick(0.0, 0.0, 0.0, 48_000.0), 0.0);
        assert_eq!(held.tick(-50.0, 0.0, 0.0, 48_000.0), 0.0);
    }
    // A very low sample rate still produces a finite wave.
    let mut low = SweepOsc::new();
    for _ in 0..64 {
        let sample = low.tick(1_000.0, 0.0, 0.0, 8_000.0);
        assert!(sample.is_finite());
    }
}

#[test]
fn a_huge_finite_sample_rate_falls_back_to_48_khz() {
    let mut huge = SweepOsc::new();
    let mut normal = SweepOsc::new();
    for frame in 0..9_600 {
        let a = huge.tick(60.0, 2.0, 0.06, 1e18);
        let b = normal.tick(60.0, 2.0, 0.06, 48_000.0);
        assert_eq!(a, b, "frame {frame}");
        assert!(a.is_finite());
    }
}
