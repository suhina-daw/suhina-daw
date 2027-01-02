// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic white noise for drum transients and filtered noise bands.

/// The seed [`Noise::new`] and [`Noise::default`] use when asked for zero.
pub const DEFAULT_SEED: u64 = 0x2545_f491_4f6c_dd1d;

/// A xorshift64 white-noise generator producing samples in `[-1, 1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Noise {
    state: u64,
}

impl Noise {
    /// A generator at `seed`; zero is replaced by [`DEFAULT_SEED`], so it never sticks at zero.
    pub const fn new(seed: u64) -> Self {
        Self { state: if seed == 0 { DEFAULT_SEED } else { seed } }
    }

    /// Starts the sequence over from `seed`, as [`Noise::new`] does.
    pub fn reseed(&mut self, seed: u64) {
        *self = Self::new(seed);
    }

    /// The next white-noise sample, in `[-1, 1)`.
    #[inline]
    pub fn next_sample(&mut self) -> f64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        // The top 53 bits become a fraction in [0, 1), then scaled to [-1, 1).
        ((x >> 11) as f64) * (2.0 / 9_007_199_254_740_992.0) - 1.0
    }
}

impl Default for Noise {
    fn default() -> Self {
        Self::new(DEFAULT_SEED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_stay_in_range_and_cover_both_signs() {
        let mut noise = Noise::new(1);
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for _ in 0..10_000 {
            let sample = noise.next_sample();
            assert!(sample.is_finite() && (-1.0..1.0).contains(&sample), "{sample}");
            low = low.min(sample);
            high = high.max(sample);
        }
        assert!(low < -0.95 && high > 0.95, "low {low}, high {high}");
    }

    #[test]
    fn a_sequence_repeats_after_reseeding() {
        let mut a = Noise::new(0x1234);
        let first: Vec<f64> = (0..64).map(|_| a.next_sample()).collect();
        a.reseed(0x1234);
        let second: Vec<f64> = (0..64).map(|_| a.next_sample()).collect();
        assert_eq!(first, second);
        let mut other = Noise::new(0x5678);
        let third: Vec<f64> = (0..64).map(|_| other.next_sample()).collect();
        assert_ne!(first, third);
    }

    #[test]
    fn a_zero_seed_does_not_stick() {
        let mut noise = Noise::new(0);
        let samples: Vec<f64> = (0..8).map(|_| noise.next_sample()).collect();
        assert!(samples.iter().any(|s| s.abs() > 0.1), "{samples:?}");
        assert_eq!(noise, {
            let mut seeded = Noise::default();
            for _ in 0..8 {
                let _ = seeded.next_sample();
            }
            seeded
        });
    }
}
