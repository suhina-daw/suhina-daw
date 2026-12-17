// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Subtractive voice filter: a switchable 12 dB/octave low-pass, high-pass, band-pass or
//! notch with a nonlinear resonance path, followed by a non-resonant 12 dB/octave high-pass.
//!
//! The equations are Suhina's own, from standard trapezoidal state-variable building blocks.
//! Coefficients are updated with [`SynthFilter::set`] while the state stays, so audio-rate cutoff
//! modulation is smooth. State and outputs are bounded, finite and allocation-free for any input.

use crate::{flush, usable_sample_rate};

/// Which filter mode runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    /// 12 dB/octave low-pass with a warm saturating band-pass state.
    #[default]
    LowPass,
    /// 12 dB/octave high-pass output of the same state-variable filter.
    HighPass,
    /// 12 dB/octave band-pass output of the same state-variable filter.
    BandPass,
    /// 12 dB/octave notch (band-stop) output of the same state-variable filter.
    Notch,
}

impl FilterKind {
    /// Every filter mode in choice order.
    pub const ALL: [Self; 4] = [Self::LowPass, Self::HighPass, Self::BandPass, Self::Notch];

    /// Its option index.
    pub const fn index(self) -> usize {
        match self {
            Self::LowPass => 0,
            Self::HighPass => 1,
            Self::BandPass => 2,
            Self::Notch => 3,
        }
    }

    /// The mode at a choice option's index.
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// The settings a voice gives its filter each sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthFilterSettings {
    pub sample_rate: f64,
    pub kind: FilterKind,
    pub cutoff: f64,
    pub resonance: f64,
    pub high_pass: f64,
}

impl Default for SynthFilterSettings {
    fn default() -> Self {
        Self { sample_rate: 48_000.0, kind: FilterKind::LowPass, cutoff: 8_000.0, resonance: 0.12, high_pass: 10.0 }
    }
}

fn usable_hz(hz: f64, sample_rate: f64) -> f64 {
    let top = sample_rate * 0.45;
    if hz.is_finite() { hz.clamp(10.0, top) } else { 1_000.0f64.min(top) }
}

fn usable_resonance(resonance: f64) -> f64 {
    if resonance.is_finite() { resonance.clamp(0.0, 1.3) } else { 0.12 }
}

/// The state-variable filter's damping for a resonance setting: positive damping below 100%,
/// nearly zero around 100% and slightly negative above it so high resonance self-oscillates.
fn damping(resonance: f64) -> f64 {
    let resonance = usable_resonance(resonance);
    if resonance <= 1.0 {
        std::f64::consts::SQRT_2 * (1.0 - resonance).powi(2) + 0.02 * (1.0 - resonance)
    } else {
        -(resonance - 1.0) * 5.0
    }
}

/// The magnitude response of a filter mode at `frequency`, for a panel's response graph: the same
/// state-variable equations with the bilinear frequency prewarp. It is finite for any input.
pub fn response_magnitude(kind: FilterKind, cutoff: f64, resonance: f64, sample_rate: f64, frequency: f64) -> f64 {
    let sr = usable_sample_rate(sample_rate);
    let cutoff = usable_hz(cutoff, sr);
    let frequency = if frequency.is_finite() { frequency.clamp(1e-3, sr * 0.49) } else { 1_000.0 };
    let r = (std::f64::consts::PI * frequency / sr).tan() / (std::f64::consts::PI * cutoff / sr).tan();
    let k = damping(resonance);
    let denom = (1.0 - r * r).powi(2) + (k * r).powi(2);
    let magnitude = match kind {
        FilterKind::LowPass => 1.0 / denom.sqrt(),
        FilterKind::HighPass => r * r / denom.sqrt(),
        FilterKind::BandPass => r / denom.sqrt(),
        FilterKind::Notch => (1.0 - r * r).abs() / denom.sqrt(),
    };
    if magnitude.is_finite() { magnitude } else { 0.0 }
}

/// A bounded soft saturation used in the band-pass state: nearly linear below 0.2 and approaches
/// `limit` beyond it.
#[inline]
fn soft_limit(x: f64, limit: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    limit * (x / limit).tanh()
}

/// See the module. Default is silent and passes the signal through only for a zero input.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SynthFilter {
    settings: SynthFilterSettings,
    // Trapezoidal SVF coefficients and state, shared by every mode.
    lp_a1: f64,
    lp_a2: f64,
    lp_a3: f64,
    lp_k: f64,
    svf: [f64; 2],
    // Series high-pass: a linear SVF with fixed Butterworth damping.
    hp_a1: f64,
    hp_a2: f64,
    hp_a3: f64,
    hp_k: f64,
    hp: [f64; 2],
}

impl SynthFilter {
    /// A silent filter at its defaults.
    pub fn new() -> Self {
        let mut filter = Self::default();
        filter.set(&SynthFilterSettings::default());
        filter
    }

    /// The current settings.
    pub fn settings(&self) -> SynthFilterSettings {
        self.settings
    }

    /// Takes new settings and updates the coefficients, keeping the state. Non-finite values are
    /// replaced by usable ones and out-of-range values are clamped.
    pub fn set(&mut self, s: &SynthFilterSettings) {
        let sr = usable_sample_rate(s.sample_rate);
        let cutoff = usable_hz(s.cutoff, sr);
        let high_pass = usable_hz(s.high_pass, sr);
        let resonance = usable_resonance(s.resonance);
        let settings = SynthFilterSettings { sample_rate: sr, kind: s.kind, cutoff, resonance, high_pass };
        if settings == self.settings && self.lp_a1 != 0.0 && self.hp_a1 != 0.0 {
            return;
        }
        self.settings = settings;

        let g = (std::f64::consts::PI * cutoff / sr).tan();
        let k = damping(resonance);
        let denom = 1.0 + g * (g + k);
        if denom.is_finite() && denom > 0.0 {
            self.lp_k = k;
            self.lp_a1 = 1.0 / denom;
            self.lp_a2 = g * self.lp_a1;
            self.lp_a3 = g * self.lp_a2;
        }

        let hp_g = (std::f64::consts::PI * high_pass / sr).tan();
        let hp_k = std::f64::consts::SQRT_2;
        let hp_denom = 1.0 + hp_g * (hp_g + hp_k);
        if hp_denom.is_finite() && hp_denom > 0.0 {
            self.hp_k = hp_k;
            self.hp_a1 = 1.0 / hp_denom;
            self.hp_a2 = hp_g * self.hp_a1;
            self.hp_a3 = hp_g * self.hp_a2;
        }
    }

    /// Puts a tiny, deterministic amount of energy into the filter so a high-resonance setting
    /// can start self-oscillating without waiting for input. The value is about -120 dBFS.
    pub fn excite(&mut self, seed: f64) {
        let value = if seed.is_finite() { 1e-6 * (1.0 + seed.abs().fract()) } else { 1e-6 };
        self.svf[0] += value;
    }

    /// Clears all state and keeps the settings.
    pub fn reset(&mut self) {
        self.svf = [0.0; 2];
        self.hp = [0.0; 2];
    }

    /// One sample through the selected filter mode, the series high-pass and the output scale.
    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        if !x.is_finite() {
            // Let a bad sample decay through the states rather than sticking.
            self.reset();
            return 0.0;
        }
        let x = x.clamp(-64.0, 64.0);
        let filtered = self.process_svf(x);
        self.process_high_pass(filtered)
    }

    #[inline]
    fn process_svf(&mut self, x: f64) -> f64 {
        let v3 = x - self.svf[1];
        let v1 = self.lp_a1 * self.svf[0] + self.lp_a2 * v3;
        let v2 = self.svf[1] + self.lp_a2 * self.svf[0] + self.lp_a3 * v3;
        let n1 = 2.0 * v1 - self.svf[0];
        let n2 = 2.0 * v2 - self.svf[1];
        // Saturation of the band-pass state bounds high resonance and lets the negative damping
        // above 100% settle into a finite self-oscillation instead of growing without limit.
        self.svf[0] = flush(soft_limit(n1, 3.0));
        self.svf[1] = flush(n2);
        let high = x - self.lp_k * v1 - v2;
        match self.settings.kind {
            FilterKind::LowPass => v2,
            FilterKind::HighPass => high,
            FilterKind::BandPass => v1,
            FilterKind::Notch => v2 + high,
        }
    }

    #[inline]
    fn process_high_pass(&mut self, x: f64) -> f64 {
        let v3 = x - self.hp[1];
        let v1 = self.hp_a1 * self.hp[0] + self.hp_a2 * v3;
        let v2 = self.hp[1] + self.hp_a2 * self.hp[0] + self.hp_a3 * v3;
        self.hp[0] = flush(2.0 * v1 - self.hp[0]);
        self.hp[1] = flush(2.0 * v2 - self.hp[1]);
        // High-pass of a state-variable filter: input minus k times band-pass minus low-pass.
        let high = x - self.hp_k * v1 - v2;
        if high.is_finite() { high } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn settings(kind: FilterKind, cutoff: f64, resonance: f64) -> SynthFilterSettings {
        SynthFilterSettings { sample_rate: SR, kind, cutoff, resonance, high_pass: 10.0 }
    }

    fn gain_at(kind: FilterKind, cutoff: f64, resonance: f64, hz: f64) -> f64 {
        let mut filter = SynthFilter::new();
        filter.set(&settings(kind, cutoff, resonance));
        let mut peak = 0.0f64;
        for n in 0..48_000 {
            let x = (std::f64::consts::TAU * hz * n as f64 / SR).sin();
            let y = filter.process(x);
            if n >= 24_000 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    fn db(kind: FilterKind, cutoff: f64, resonance: f64, low_hz: f64, high_hz: f64) -> f64 {
        20.0 * (gain_at(kind, cutoff, resonance, high_hz) / gain_at(kind, cutoff, resonance, low_hz)).log10()
    }

    #[test]
    fn standard_filter_modes_shape_their_slopes() {
        // Low-pass: flat below cutoff, falling above it.
        let lowpass = db(FilterKind::LowPass, 1_000.0, 0.0, 100.0, 4_000.0);
        assert!(lowpass < -20.0 && lowpass > -30.0, "low-pass falls {lowpass} dB");
        assert!((gain_at(FilterKind::LowPass, 1_000.0, 0.0, 100.0) - 1.0).abs() < 0.05);

        // High-pass: cut below cutoff, passing above it.
        let highpass = db(FilterKind::HighPass, 1_000.0, 0.0, 100.0, 4_000.0);
        assert!(highpass > 35.0 && highpass < 45.0, "high-pass rises {highpass} dB");
        assert!((gain_at(FilterKind::HighPass, 1_000.0, 0.0, 4_000.0) - 1.0).abs() < 0.05);

        // Band-pass: peak at cutoff and falling on both sides.
        let band_low = db(FilterKind::BandPass, 1_000.0, 0.0, 100.0, 1_000.0);
        let band_high = db(FilterKind::BandPass, 1_000.0, 0.0, 4_000.0, 1_000.0);
        assert!(band_low > 10.0 && band_high > 6.0, "band-pass rises {band_low}/{band_high} dB");

        // Notch: a null at cutoff with both sides passing.
        let notch_at_cutoff = gain_at(FilterKind::Notch, 1_000.0, 0.0, 1_000.0);
        let notch_low = gain_at(FilterKind::Notch, 1_000.0, 0.0, 100.0);
        let notch_high = gain_at(FilterKind::Notch, 1_000.0, 0.0, 4_000.0);
        assert!(notch_at_cutoff < 0.1, "notch at cutoff {notch_at_cutoff}");
        assert!(notch_low > 0.8 && notch_high > 0.8, "notch sides {notch_low}, {notch_high}");
    }

    #[test]
    fn high_pass_cuts_below_its_corner_and_leaves_highs() {
        let measure = |hz: f64| {
            let mut filter = SynthFilter::new();
            filter.set(&SynthFilterSettings {
                sample_rate: SR,
                kind: FilterKind::LowPass,
                cutoff: 20_000.0,
                resonance: 0.0,
                high_pass: 1_000.0,
            });
            let mut peak = 0.0f64;
            for n in 0..48_000 {
                let x = (std::f64::consts::TAU * hz * n as f64 / SR).sin();
                let y = filter.process(x);
                if n >= 24_000 {
                    peak = peak.max(y.abs());
                }
            }
            peak
        };
        let low = measure(50.0);
        let high = measure(5_000.0);
        assert!(low < 0.02, "{low}");
        assert!(high > 0.9, "{high}");
    }

    #[test]
    fn response_magnitude_matches_the_modes_and_stays_finite() {
        for kind in FilterKind::ALL {
            let at_cutoff = response_magnitude(kind, 1_000.0, 0.5, SR, 1_000.0);
            assert!(at_cutoff.is_finite() && at_cutoff >= 0.0, "{kind:?} at cutoff {at_cutoff}");
            let beside =
                response_magnitude(kind, 1_000.0, 0.5, SR, 200.0) + response_magnitude(kind, 1_000.0, 0.5, SR, 5_000.0);
            assert!(beside > 0.0, "{kind:?} has a response beside cutoff");
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1e9] {
                let magnitude = response_magnitude(kind, value, value, value, value);
                assert!(magnitude.is_finite(), "{kind:?} response for {value}");
            }
        }
        assert!(
            response_magnitude(FilterKind::LowPass, 1_000.0, 0.0, SR, 4_000.0)
                < response_magnitude(FilterKind::LowPass, 1_000.0, 0.0, SR, 100.0) * 0.1
        );
        assert!(
            response_magnitude(FilterKind::HighPass, 1_000.0, 0.0, SR, 100.0)
                < response_magnitude(FilterKind::HighPass, 1_000.0, 0.0, SR, 4_000.0) * 0.1
        );
        assert!(response_magnitude(FilterKind::Notch, 1_000.0, 0.0, SR, 1_000.0) < 1e-3);
    }

    #[test]
    fn resonance_builds_a_bounded_peak_and_self_oscillates() {
        for kind in FilterKind::ALL {
            let quiet = gain_at(kind, 1_000.0, 0.0, 1_000.0);
            let resonant = gain_at(kind, 1_000.0, 0.75, 1_000.0);
            assert!(resonant > quiet * 1.4, "{kind:?} resonance {resonant} vs {quiet}");
            let mut filter = SynthFilter::new();
            filter.set(&settings(kind, 440.0, 1.1));
            filter.excite(0.3);
            let mut peak = 0.0f64;
            for _ in 0..96_000 {
                let y = filter.process(0.0);
                peak = peak.max(y.abs());
            }
            assert!(peak > 0.01 && peak < 4.0, "{kind:?} self-oscillation peak {peak}");
        }
    }

    #[test]
    fn hostile_settings_and_inputs_stay_finite() {
        let mut filter = SynthFilter::new();
        for kind in FilterKind::ALL {
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1.3, 1e9] {
                filter.set(&SynthFilterSettings {
                    sample_rate: value,
                    kind,
                    cutoff: value,
                    resonance: value,
                    high_pass: value,
                });
                for x in [0.5, -0.5, 1e6, f64::NAN, f64::INFINITY] {
                    let y = filter.process(x);
                    assert!(y.is_finite(), "{kind:?} settings {value} input {x}");
                }
            }
        }
    }
}
