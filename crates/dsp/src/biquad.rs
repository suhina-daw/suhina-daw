// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Second-order IIR filters ("biquads"). The coefficient formulas are the standard ones from
//! Robert Bristow-Johnson's *Audio EQ Cookbook*, a freely published reference; the code is our
//! own.

use crate::{filter_sample_rate, flush, usable_frequency};

/// Q of a second-order Butterworth section: maximally flat, -3 dB at the corner frequency.
pub const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Normalized biquad coefficients (`a0` divided out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coefficients {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for Coefficients {
    /// Passes the signal through unchanged.
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Shared terms of the cookbook formulas.
struct Terms {
    cos: f64,
    alpha: f64,
}

impl Terms {
    fn new(sample_rate: f64, frequency: f64, q: f64) -> Self {
        let sample_rate = filter_sample_rate(sample_rate);
        let w0 = std::f64::consts::TAU * usable_frequency(frequency, sample_rate) / sample_rate;
        let q = if q.is_finite() { q.clamp(0.025, 100.0) } else { BUTTERWORTH_Q };
        Self { cos: w0.cos(), alpha: w0.sin() / (2.0 * q) }
    }
}

/// `10^(gain_db / 40)`, the cookbook's `A`; non-finite or extreme gains are limited to ±48 dB.
fn shelf_amplitude(gain_db: f64) -> f64 {
    let gain_db = if gain_db.is_finite() { gain_db.clamp(-48.0, 48.0) } else { 0.0 };
    10.0f64.powf(gain_db / 40.0)
}

impl Coefficients {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        let c = Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 };
        if [c.b0, c.b1, c.b2, c.a1, c.a2].iter().all(|v| v.is_finite()) { c } else { Self::IDENTITY }
    }

    /// 12 dB/octave low-pass with its corner at `frequency`.
    pub fn lowpass(sample_rate: f64, frequency: f64, q: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        let b = (1.0 - cos) / 2.0;
        Self::normalized(b, 1.0 - cos, b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// 12 dB/octave high-pass with its corner at `frequency`.
    pub fn highpass(sample_rate: f64, frequency: f64, q: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        let b = (1.0 + cos) / 2.0;
        Self::normalized(b, -(1.0 + cos), b, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Band-pass around `frequency` with 0 dB at its peak.
    pub fn bandpass(sample_rate: f64, frequency: f64, q: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        Self::normalized(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Q of a band-pass or bell `octaves` wide (between its -3 dB points).
    pub fn q_for_octaves(octaves: f64) -> f64 {
        let octaves = if octaves.is_finite() { octaves.clamp(0.01, 10.0) } else { 1.0 };
        let ratio = 2.0f64.powf(octaves);
        ratio.sqrt() / (ratio - 1.0)
    }

    /// Bell boosting or cutting `gain_db` around `frequency`.
    pub fn peak(sample_rate: f64, frequency: f64, q: f64, gain_db: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        let a = shelf_amplitude(gain_db);
        Self::normalized(1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a)
    }

    /// Shelf boosting or cutting `gain_db` below `frequency`.
    pub fn low_shelf(sample_rate: f64, frequency: f64, q: f64, gain_db: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        let a = shelf_amplitude(gain_db);
        let k = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) - (a - 1.0) * cos + k),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - k),
            (a + 1.0) + (a - 1.0) * cos + k,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - k,
        )
    }

    /// Shelf boosting or cutting `gain_db` above `frequency`.
    pub fn high_shelf(sample_rate: f64, frequency: f64, q: f64, gain_db: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        let a = shelf_amplitude(gain_db);
        let k = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) + (a - 1.0) * cos + k),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - k),
            (a + 1.0) - (a - 1.0) * cos + k,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - k,
        )
    }

    /// The cookbook shelf's `alpha` from the shelf slope `s` (1 is steepest without overshoot,
    /// smaller is gentler).
    fn shelf_alpha(sample_rate: f64, frequency: f64, slope: f64, gain_db: f64) -> (f64, f64, f64) {
        let sample_rate = filter_sample_rate(sample_rate);
        let w0 = std::f64::consts::TAU * usable_frequency(frequency, sample_rate) / sample_rate;
        let a = shelf_amplitude(gain_db);
        let slope = if slope.is_finite() { slope.clamp(0.02, 1.0) } else { 1.0 };
        let inner = ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(0.0);
        (w0.cos(), a, w0.sin() * 0.5 * inner.sqrt())
    }

    /// Low shelf with the cookbook's shelf-slope control: `slope` 1 is the standard shelf and
    /// smaller values make the transition gentler.
    pub fn low_shelf_with_slope(sample_rate: f64, frequency: f64, slope: f64, gain_db: f64) -> Self {
        let (cos, a, alpha) = Self::shelf_alpha(sample_rate, frequency, slope, gain_db);
        let k = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) - (a - 1.0) * cos + k),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - k),
            (a + 1.0) + (a - 1.0) * cos + k,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - k,
        )
    }

    /// High shelf with the cookbook's shelf-slope control.
    pub fn high_shelf_with_slope(sample_rate: f64, frequency: f64, slope: f64, gain_db: f64) -> Self {
        let (cos, a, alpha) = Self::shelf_alpha(sample_rate, frequency, slope, gain_db);
        let k = 2.0 * a.sqrt() * alpha;
        Self::normalized(
            a * ((a + 1.0) + (a - 1.0) * cos + k),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - k),
            (a + 1.0) - (a - 1.0) * cos + k,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - k,
        )
    }

    /// Second-order all-pass at `frequency`; all frequencies pass at unity magnitude and the
    /// phase turns fastest at `frequency`, with `q` setting how concentrated the delay is.
    pub fn allpass(sample_rate: f64, frequency: f64, q: f64) -> Self {
        let Terms { cos, alpha } = Terms::new(sample_rate, frequency, q);
        Self::normalized(1.0 - alpha, -2.0 * cos, 1.0 + alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Gain of the filter at `frequency` (linear, 1.0 = unchanged), for tests and for drawing
    /// response curves.
    pub fn magnitude(&self, sample_rate: f64, frequency: f64) -> f64 {
        let sample_rate = filter_sample_rate(sample_rate);
        let w = std::f64::consts::TAU * frequency / sample_rate;
        let (c1, s1) = (w.cos(), w.sin());
        let (c2, s2) = ((2.0 * w).cos(), (2.0 * w).sin());
        // H(e^jw) = (b0 + b1 e^-jw + b2 e^-2jw) / (1 + a1 e^-jw + a2 e^-2jw)
        let num = (self.b0 + self.b1 * c1 + self.b2 * c2, -(self.b1 * s1 + self.b2 * s2));
        let den = (1.0 + self.a1 * c1 + self.a2 * c2, -(self.a1 * s1 + self.a2 * s2));
        (num.0.hypot(num.1) / den.0.hypot(den.1)).max(0.0)
    }
}

/// One biquad section in transposed direct form II, with `f64` state so low corner frequencies
/// stay accurate at high sample rates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Biquad {
    c: Coefficients,
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub fn new(coefficients: Coefficients) -> Self {
        Self { c: coefficients, z1: 0.0, z2: 0.0 }
    }

    /// Changes the coefficients and keeps the state, so a filter can be retuned while it runs.
    pub fn set(&mut self, coefficients: Coefficients) {
        self.c = coefficients;
    }

    pub fn coefficients(&self) -> Coefficients {
        self.c
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = flush(c.b1 * x - c.a1 * y + self.z2);
        self.z2 = flush(c.b2 * x - c.a2 * y);
        y
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[cfg(test)]
#[path = "biquad_tests.rs"]
pub(crate) mod tests;
