// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Repeatable low-frequency noise sources: smooth random curves and held values, from -1 to 1.
//!
//! Every value is a pure function of the position in cycles, so a modulator gives the same result
//! at every sample rate and after a reset, and seeds to the two sides can differ.

use std::f64::consts::PI;

use crate::lfo::random_seeded;

/// The four noise characters of the modulation source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Smooth random curve whose hills and dips are irregular.
    Simplex,
    /// Smooth random curve with one new value every cycle.
    Wander,
    /// A random value held for a whole cycle.
    SampleHold,
    /// A lower, rougher random curve with more energy below the others.
    Brown,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Simplex, Kind::Wander, Kind::SampleHold, Kind::Brown];

    pub fn from_index(index: usize) -> Kind {
        Self::ALL.get(index).copied().unwrap_or(Kind::Simplex)
    }
}

/// The value of `kind` at `cycles`, from -1 to 1. Non-finite positions give 0.
pub fn sample(kind: Kind, cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    match kind {
        Kind::Simplex => simplex(cycles, seed),
        Kind::Wander => wander(cycles, seed),
        Kind::SampleHold => sample_hold(cycles, seed),
        Kind::Brown => brown(cycles, seed),
    }
}

/// A smooth value that holds a random gradient at each whole cycle and interpolates between the
/// gradients with a cubic fade; a little of the next faster scale is mixed in so the interval
/// between turning points is irregular.
pub fn simplex(cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let gradient_noise = |position: f64, salt: u64| {
        if !position.is_finite() {
            return 0.0;
        }
        let i = position.floor();
        let f = position - i;
        let g0 = random_seeded(i, seed ^ salt);
        let g1 = random_seeded(i + 1.0, seed ^ salt);
        let blend = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        (g0 * f * (1.0 - blend) + g1 * (f - 1.0) * blend) * 2.2
    };
    let second = cycles * 2.13;
    let second = if second.is_finite() { 0.35 * gradient_noise(second, 0x9a77) } else { 0.0 };
    (gradient_noise(cycles, 0x51ed) + second).clamp(-1.0, 1.0)
}

/// A cosine-glided random curve with one new value per cycle, seeded.
pub fn wander(cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let cycle = cycles.floor();
    let glide = (1.0 - (PI * (cycles - cycle)).cos()) / 2.0;
    let from = random_seeded(cycle - 1.0, seed);
    let to = random_seeded(cycle, seed);
    from + (to - from) * glide
}

/// A random value held for each whole cycle.
pub fn sample_hold(cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    random_seeded(cycles.floor(), seed)
}

/// A lower, rougher curve: three seeded smooth random curves at descending rates, mixed.
pub fn brown(cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let value = 0.58 * wander(cycles, seed)
        + 0.28 * wander(cycles * 0.5, seed ^ 0x1234)
        + 0.14 * wander(cycles * 0.27, seed ^ 0xabcd);
    value.clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_stay_in_range_and_are_repeatable() {
        for kind in Kind::ALL {
            for seed in [0, 7, 0xfeed] {
                for n in 0..2_000 {
                    let cycles = n as f64 / 97.0;
                    let a = sample(kind, cycles, seed);
                    assert!(a.is_finite() && (-1.0..=1.0).contains(&a), "{kind:?} {a}");
                    assert_eq!(a, sample(kind, cycles, seed));
                }
            }
        }
        for kind in Kind::ALL {
            assert_eq!(sample(kind, f64::NAN, 1), 0.0);
            assert_eq!(sample(kind, f64::INFINITY, 1), 0.0);
            let extreme = sample(kind, f64::MAX, 1);
            assert!(extreme.is_finite() && (-1.0..=1.0).contains(&extreme), "{kind:?} {extreme}");
            assert!(sample(kind, 1e308, 1).is_finite());
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for value in [simplex(bad, 1), wander(bad, 1), sample_hold(bad, 1), brown(bad, 1)] {
                assert_eq!(value, 0.0, "non-finite position {bad} gives silence");
            }
        }
        assert!(sample(Kind::Simplex, 1e308, 1).abs() <= 1.0);
    }

    #[test]
    fn held_and_smooth_sources_differ_as_described() {
        let at = |cycles| sample(Kind::SampleHold, cycles, 3);
        assert_eq!(at(0.1), at(0.9));
        assert_ne!(at(0.1), at(1.1));
        let before = sample(Kind::Wander, 0.25, 3);
        let near = sample(Kind::Wander, 0.250001, 3);
        assert!((before - near).abs() < 1e-3);
        let simplex_peak =
            (0..1000).map(|n| sample(Kind::Simplex, n as f64 * 0.013, 5)).fold(0.0f64, |a, b| a.max(b.abs()));
        assert!(simplex_peak > 0.2);
        let brown_peak =
            (0..1000).map(|n| sample(Kind::Brown, n as f64 * 0.013, 5)).fold(0.0f64, |a, b| a.max(b.abs()));
        assert!(brown_peak > 0.2);
    }
}
