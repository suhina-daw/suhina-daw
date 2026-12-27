// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Quality-selected solver rate conversion to and from the host sample rate.
//!
//! The physics runs at a fixed rate for the active quality level (Balanced by default at
//! [`INTERNAL_RATE_HZ`]), independent of the host rate. When the host is slower, an eighth-order
//! Butterworth low-pass at 0.42 of the host rate prevents aliasing before decimation; when the
//! host is faster, the solver output is interpolated. A four-point causal Lagrange interpolator
//! has one internal sample of latency and needs no allocation.

use std::f64::consts::TAU;

/// Default (Balanced) internal physical-model rate, Hz.
pub const INTERNAL_RATE_HZ: f64 = 192_000.0;

#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn lowpass(q: f64, w0: f64) -> Self {
        let k = (0.5 * w0).tan();
        let q_k = k / q;
        let denom = 1.0 + q_k + k * k;
        let b0 = k * k / denom;
        Self {
            b0,
            b1: 2.0 * b0,
            b2: b0,
            a1: 2.0 * (k * k - 1.0) / denom,
            a2: (1.0 - q_k + k * k) / denom,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if y.is_finite() { y } else { 0.0 }
    }
}

/// Converts the fixed-rate solver stream to host frames and accepts host-rate preparation.
#[derive(Debug, Clone, Copy)]
pub struct FixedRateResampler {
    internal_rate: f64,
    ratio: f64,
    host_frame: u64,
    generated: u64,
    filter_active: bool,
    sections: [Biquad; 4],
    history: [f64; 4],
}

impl Default for FixedRateResampler {
    fn default() -> Self {
        Self {
            internal_rate: INTERNAL_RATE_HZ,
            ratio: 1.0,
            host_frame: 0,
            generated: 0,
            filter_active: false,
            sections: [Biquad::default(); 4],
            history: [0.0; 4],
        }
    }
}

impl FixedRateResampler {
    /// Rebuilds coefficients and clears history for `host_rate` and `internal_rate`.
    pub fn prepare(&mut self, host_rate: f64, internal_rate: f64) {
        let host_rate = if host_rate.is_finite() && host_rate > 0.0 { host_rate } else { 48_000.0 };
        let internal_rate =
            if internal_rate.is_finite() && internal_rate > 0.0 { internal_rate } else { INTERNAL_RATE_HZ };
        self.internal_rate = internal_rate;
        self.ratio = internal_rate / host_rate;
        self.filter_active = host_rate < internal_rate - 1e-6;
        self.sections = [Biquad::default(); 4];
        if self.filter_active {
            // Eighth-order Butterworth at 0.42 of the host rate, at the active internal rate.
            let w0 = TAU * 0.42 * host_rate / internal_rate;
            let order = 8.0;
            for (index, section) in self.sections.iter_mut().enumerate() {
                let angle = (2.0 * index as f64 + 1.0) * std::f64::consts::PI / (2.0 * order);
                let q = 1.0 / (2.0 * angle.cos());
                *section = Biquad::lowpass(q, w0);
            }
        }
        self.reset();
    }

    /// Clears frame/phase history.
    pub fn reset(&mut self) {
        self.host_frame = 0;
        self.generated = 0;
        self.history = [0.0; 4];
        for section in &mut self.sections {
            section.reset();
        }
    }

    /// Produces one host sample, calling `generate` for each new fixed-rate model sample.
    #[inline]
    pub fn next<F: FnMut() -> f64>(&mut self, mut generate: F) -> f64 {
        let k = self.host_frame;
        self.host_frame = self.host_frame.saturating_add(1);
        let position = k as f64 * self.ratio;
        if !position.is_finite() {
            self.reset();
            return 0.0;
        }
        let whole = position.floor() as u64;
        while self.generated <= whole {
            let raw = generate();
            let filtered = if self.filter_active {
                let mut value = if raw.is_finite() { raw } else { 0.0 };
                for section in &mut self.sections {
                    value = section.process(value);
                }
                if value.abs() < 1e-24 { 0.0 } else { value }
            } else if raw.is_finite() && raw.abs() >= 1e-24 {
                raw
            } else {
                0.0
            };
            self.history = [self.history[1], self.history[2], self.history[3], filtered];
            self.generated = self.generated.saturating_add(1);
            if self.generated == u64::MAX {
                self.reset();
                break;
            }
        }
        let fraction = position - whole as f64;
        let s = fraction;
        let (s2, s3) = (s * s, s * s * s);
        // Causal four-point Lagrange interpolation between history[2] (n-1) and history[3] (n),
        // evaluated at s in [0, 1]. It needs no future model sample.
        let w_m2 = (s - s3) / 6.0;
        let w_m1 = (s3 + s2 - 2.0 * s) / 2.0;
        let w_0 = (-s3 - 2.0 * s2 + s + 2.0) / 2.0;
        let w_1 = (s3 + 3.0 * s2 + 2.0 * s) / 6.0;
        let value = self.history[0] * w_m2 + self.history[1] * w_m1 + self.history[2] * w_0 + self.history[3] * w_1;
        if value.is_finite() { value } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_signal_passes_at_every_host_rate() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0, 384_000.0] {
            let mut resampler = FixedRateResampler::default();
            resampler.prepare(rate, INTERNAL_RATE_HZ);
            let mut after_warmup = 0.0;
            for _ in 0..2000 {
                let value = resampler.next(|| 1.0);
                if value.is_finite() {
                    after_warmup = value;
                }
                assert!(value.is_finite());
            }
            assert!((after_warmup - 1.0).abs() < 0.05, "{rate}: {after_warmup}");
        }
    }

    #[test]
    fn reset_restarts_the_frame_phase() {
        let mut a = FixedRateResampler::default();
        a.prepare(44_100.0, INTERNAL_RATE_HZ);
        for n in 0..1000 {
            let _ = a.next(|| (n as f64 * 0.01).sin());
        }
        a.reset();
        let mut b = FixedRateResampler::default();
        b.prepare(44_100.0, INTERNAL_RATE_HZ);
        for n in 0..1000 {
            let x = (n as f64 * 0.01).sin();
            assert_eq!(a.next(|| x), b.next(|| x));
        }
    }
    #[test]
    fn the_antialias_filter_attenuates_above_the_host_band() {
        let mut resampler = FixedRateResampler::default();
        let host = 48_000.0;
        let internal = 192_000.0;
        resampler.prepare(host, internal);
        let mut n = 0usize;
        let mut sum = 0.0;
        let mut count = 0usize;
        for _ in 0..4_000 {
            let value = resampler.next(|| {
                let phase = std::f64::consts::TAU * 30_000.0 * n as f64 / internal;
                n += 1;
                phase.sin()
            });
            if n > 100 {
                sum += value * value;
                count += 1;
            }
        }
        let rms = (sum / count as f64).sqrt();
        assert!(rms < 0.1, "high-frequency alias leaked through the filter: {rms}");
    }
}
