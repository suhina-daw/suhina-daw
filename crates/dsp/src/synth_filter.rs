// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Subtractive voice filter: a switchable 12 or 24 dB/octave low-pass with a nonlinear
//! resonance path and a non-resonant 12 dB/octave high-pass in series.
//!
//! The equations are Suhina's own, from standard trapezoidal state-variable and one-pole ladder
//! building blocks. Coefficients are updated with [`SynthFilter::set`] while the state stays, so
//! audio-rate cutoff modulation is smooth. State and outputs are bounded, finite and
//! allocation-free for any input.

use crate::{flush, usable_sample_rate};

/// Which low-pass model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    /// 12 dB/octave state-variable filter with a warm saturating band-pass state.
    #[default]
    Warm12,
    /// 24 dB/octave four-pole ladder with a soft-saturated resonance feedback.
    Deep24,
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
        Self { sample_rate: 48_000.0, kind: FilterKind::Warm12, cutoff: 8_000.0, resonance: 0.12, high_pass: 10.0 }
    }
}

fn usable_hz(hz: f64, sample_rate: f64) -> f64 {
    let top = sample_rate * 0.45;
    if hz.is_finite() { hz.clamp(10.0, top) } else { 1_000.0f64.min(top) }
}

fn usable_resonance(resonance: f64) -> f64 {
    if resonance.is_finite() { resonance.clamp(0.0, 1.3) } else { 0.12 }
}

/// A bounded soft saturation used in the Type I states: nearly linear below 0.2 and approaches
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
    // Type I: trapezoidal SVF coefficients and state.
    lp_a1: f64,
    lp_a2: f64,
    lp_a3: f64,
    lp_k: f64,
    svf: [f64; 2],
    // Type II: four trapezoidal one-poles, feedback memory and output compensation.
    ladder_g: f64,
    ladder_feedback: f64,
    ladder_gain: f64,
    ladder: [f64; 4],
    ladder_out: f64,
    // High-pass: a linear SVF with fixed Butterworth damping.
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
        let k = if resonance <= 1.0 {
            std::f64::consts::SQRT_2 * (1.0 - resonance).powi(2) + 0.02 * (1.0 - resonance)
        } else {
            -(resonance - 1.0) * 5.0
        };
        let denom = 1.0 + g * (g + k);
        if denom.is_finite() && denom > 0.0 {
            self.lp_k = k;
            self.lp_a1 = 1.0 / denom;
            self.lp_a2 = g * self.lp_a1;
            self.lp_a3 = g * self.lp_a2;
        }

        let g_ladder = (std::f64::consts::PI * cutoff / sr).tan();
        let g_step = g_ladder / (1.0 + g_ladder);
        if g_step.is_finite() {
            self.ladder_g = g_step.clamp(0.0, 0.99);
        }
        self.ladder_feedback = (resonance * 3.75).clamp(0.0, 4.9);
        self.ladder_gain = 1.0 + 0.7 * self.ladder_feedback;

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
        self.ladder[0] += value;
        self.ladder_out += value;
    }

    /// Clears all state and keeps the settings.
    pub fn reset(&mut self) {
        self.svf = [0.0; 2];
        self.ladder = [0.0; 4];
        self.ladder_out = 0.0;
        self.hp = [0.0; 2];
    }

    /// One sample through the low-pass model, the high-pass and the output scale.
    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        if !x.is_finite() {
            // Let a bad sample decay through the states rather than sticking.
            self.reset();
            return 0.0;
        }
        let x = x.clamp(-64.0, 64.0);
        let low = match self.settings.kind {
            FilterKind::Warm12 => self.process_warm12(x),
            FilterKind::Deep24 => self.process_deep24(x),
        };
        self.process_high_pass(low)
    }

    #[inline]
    fn process_warm12(&mut self, x: f64) -> f64 {
        let v3 = x - self.svf[1];
        let v1 = self.lp_a1 * self.svf[0] + self.lp_a2 * v3;
        let v2 = self.svf[1] + self.lp_a2 * self.svf[0] + self.lp_a3 * v3;
        let n1 = 2.0 * v1 - self.svf[0];
        let n2 = 2.0 * v2 - self.svf[1];
        // Saturation of the band-pass state bounds high resonance and lets the negative damping
        // above 100% settle into a finite self-oscillation instead of growing without limit.
        self.svf[0] = flush(soft_limit(n1, 3.0));
        self.svf[1] = flush(n2);
        v2
    }

    #[inline]
    fn process_deep24(&mut self, x: f64) -> f64 {
        let g = self.ladder_g;
        let feedback = self.ladder_feedback * (self.ladder_out / (1.0 + 0.25 * self.ladder_out.abs())).tanh();
        let mut u = x - feedback;
        for stage in &mut self.ladder {
            let v = (u - *stage) * g;
            let y = v + *stage;
            *stage = flush(y + v);
            u = y;
        }
        self.ladder_out = flush(u);
        self.ladder_gain * self.ladder_out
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

    #[test]
    fn low_pass_models_fall_at_their_slopes() {
        let warm_low = gain_at(FilterKind::Warm12, 1_000.0, 0.0, 100.0);
        let warm_high = gain_at(FilterKind::Warm12, 1_000.0, 0.0, 4_000.0);
        let deep_low = gain_at(FilterKind::Deep24, 1_000.0, 0.0, 100.0);
        let deep_high = gain_at(FilterKind::Deep24, 1_000.0, 0.0, 4_000.0);
        let warm_db = 20.0 * (warm_high / warm_low).log10();
        let deep_db = 20.0 * (deep_high / deep_low).log10();
        assert!(warm_db < -20.0 && warm_db > -30.0, "Warm12 falls {warm_db} dB");
        assert!(deep_db < -40.0 && deep_db > -58.0, "Deep24 falls {deep_db} dB");
        assert!((warm_low - 1.0).abs() < 0.05, "passband {warm_low}");
        assert!((deep_low - 1.0).abs() < 0.05, "passband {deep_low}");
    }

    #[test]
    fn high_pass_cuts_below_its_corner_and_leaves_highs() {
        let measure = |hz: f64| {
            let mut filter = SynthFilter::new();
            filter.set(&SynthFilterSettings {
                sample_rate: SR,
                kind: FilterKind::Warm12,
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
    fn resonance_builds_a_bounded_peak_and_self_oscillates() {
        let quiet = gain_at(FilterKind::Warm12, 1_000.0, 0.0, 1_000.0);
        let resonant = gain_at(FilterKind::Warm12, 1_000.0, 0.75, 1_000.0);
        assert!(resonant > quiet * 1.4, "Warm12 resonance {resonant} vs {quiet}");
        let quiet = gain_at(FilterKind::Deep24, 1_000.0, 0.0, 1_000.0);
        let resonant = gain_at(FilterKind::Deep24, 1_000.0, 0.75, 1_000.0);
        assert!(resonant > quiet * 1.4, "Deep24 resonance {resonant} vs {quiet}");
        for kind in [FilterKind::Warm12, FilterKind::Deep24] {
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
        for kind in [FilterKind::Warm12, FilterKind::Deep24] {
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
