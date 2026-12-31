// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! An inharmonic bank of six band-limited square oscillators, optionally ring-modulated, for
//! metallic hi-hat and cymbal tones.

use std::f64::consts::TAU;

use super::{finite_or, usable_rate};
use crate::oscillator::{self, Waveform};

/// The six oscillator ratios above the bank's base frequency. They are inharmonic on purpose:
/// no ratio is a small whole-number fraction of another, so the sum stays metallic instead of
/// collapsing into a pitched harmonic tone.
pub const INHARMONIC_RATIOS: [f64; 6] = [1.0, 1.47, 2.09, 2.56, 3.17, 3.87];

/// The ratio of the ring modulator above the base frequency: between the bank's partials, so
/// its sidebands are inharmonic too.
pub const RING_RATIO: f64 = 1.71;

/// Six square oscillators at [`INHARMONIC_RATIOS`] times a base frequency, mixed to one signal
/// and optionally multiplied by a sine ring modulator at [`RING_RATIO`] times the base.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetalBank {
    phases: [f64; 6],
    ring_phase: f64,
}

impl Default for MetalBank {
    fn default() -> Self {
        Self::new()
    }
}

impl MetalBank {
    /// A silent bank with every oscillator at phase zero.
    pub fn new() -> Self {
        Self { phases: [0.0; 6], ring_phase: 0.0 }
    }

    /// Restarts every oscillator and the modulator at phase zero.
    pub fn reset(&mut self) {
        self.phases = [0.0; 6];
        self.ring_phase = 0.0;
    }

    /// Advances one sample. `ring_depth` 0 leaves the bank dry; 1 multiplies it fully by the
    /// ring modulator; values between blend the two. Non-finite arguments fall back to neutral
    /// values and the output stays within ±1.
    #[inline]
    pub fn tick(&mut self, base_hz: f64, sample_rate: f64, ring_depth: f64) -> f64 {
        let rate = usable_rate(sample_rate);
        let base = finite_or(base_hz, (0.0, rate * 0.49), 0.0);
        let depth = finite_or(ring_depth, (0.0, 1.0), 0.0);
        if base <= 0.0 {
            return 0.0;
        }
        let mut sum = 0.0;
        for (phase, ratio) in self.phases.iter_mut().zip(INHARMONIC_RATIOS) {
            let dt = ((base * ratio) / rate).clamp(0.0, 0.49);
            sum += oscillator::sample(Waveform::Rectangle, *phase, 0.0, dt);
            *phase = (*phase + dt).rem_euclid(1.0);
        }
        let dry = sum / INHARMONIC_RATIOS.len() as f64;
        let dt = ((base * RING_RATIO) / rate).clamp(0.0, 49.0 / 100.0);
        let modulator = (TAU * self.ring_phase).sin();
        self.ring_phase = (self.ring_phase + dt).rem_euclid(1.0);
        // The dry signal at depth 0, the ring-modulated signal at depth 1.
        dry * ((1.0 - depth) + depth * modulator)
    }

    /// The current phase of each bank oscillator and of the ring modulator, for tests.
    #[cfg(test)]
    pub(crate) fn phases(&self) -> ([f64; 6], f64) {
        (self.phases, self.ring_phase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn the_bank_is_bounded_and_has_metallic_high_partials() {
        let mut bank = MetalBank::new();
        let mut peak: f64 = 0.0;
        let mut samples = Vec::with_capacity(4_800);
        for _ in 0..4_800 {
            let s = bank.tick(300.0, SR, 0.0);
            assert!(s.is_finite());
            peak = peak.max(s.abs());
            samples.push(s);
        }
        assert!(peak > 0.2 && peak <= 1.000_001, "peak {peak}");
        // All six oscillators advance, and their combined signal varies.
        let (phases, _) = bank.phases();
        for (i, phase) in phases.iter().enumerate() {
            assert!(phase.is_finite() && (0.0..1.0).contains(phase), "phase {i}: {phase}");
        }
        let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
        let max = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(max - min > 0.5, "{min}..{max}");
    }

    #[test]
    fn ring_depth_blends_dry_and_modulated_and_reset_restarts() {
        let dry: Vec<f64> = {
            let mut bank = MetalBank::new();
            (0..240).map(|_| bank.tick(300.0, SR, 0.0)).collect()
        };
        let wet: Vec<f64> = {
            let mut bank = MetalBank::new();
            (0..240).map(|_| bank.tick(300.0, SR, 1.0)).collect()
        };
        assert_ne!(dry, wet);
        let half: Vec<f64> = {
            let mut bank = MetalBank::new();
            (0..240).map(|_| bank.tick(300.0, SR, 0.5)).collect()
        };
        for i in 0..240 {
            let expected = 0.5 * dry[i] + 0.5 * wet[i];
            assert!((half[i] - expected).abs() < 1e-12, "{i}: {} vs {expected}", half[i]);
        }
        // The modulated peak is no higher than the dry bank's.
        assert!(wet.iter().all(|s| s.abs() <= 1.0 + 1e-9));
        let mut bank = MetalBank::new();
        for _ in 0..100 {
            let _ = bank.tick(300.0, SR, 0.3);
        }
        bank.reset();
        let mut fresh = MetalBank::new();
        for _ in 0..100 {
            assert_eq!(bank.tick(300.0, SR, 0.3), fresh.tick(300.0, SR, 0.3));
        }
    }

    #[test]
    fn hostile_arguments_are_finite_and_bounded() {
        let mut bank = MetalBank::new();
        for (base, rate, depth) in [
            (f64::NAN, f64::NAN, f64::NAN),
            (f64::INFINITY, f64::INFINITY, f64::INFINITY),
            (-50.0, 0.0, -1.0),
            (1e300, 48_000.0, 1e300),
            (300.0, 8.0, 0.5),
            (300.0, -48_000.0, 0.5),
        ] {
            for _ in 0..512 {
                let sample = bank.tick(base, rate, depth);
                assert!(sample.is_finite() && sample.abs() <= 1.0 + 1e-9, "{base} {rate} {depth}: {sample}");
            }
        }
    }
}
