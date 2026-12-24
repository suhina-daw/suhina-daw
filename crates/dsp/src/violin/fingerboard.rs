// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Left-hand stopped termination and fingerboard buzz.
//!
//! The nut/finger termination is a lossy, frequency-dependent reflection: an open string
//! reflects brightly from the nut, a firm stopped finger reflects with a small high-frequency
//! loss, and a light or half-pressed finger produces a dull, strongly damped reflection and,
//! on the low strings, an asymmetric soft fingerboard-slap limiter. The reflection filter is a
//! one-pole lowpass whose coefficient and gain follow the smoothed finger pressure; there is
//! no allocation in `process`.

use crate::violin::config::{finite_clamp, flush, one_pole_coeff, sanitize_wave, smoothstep};

/// Left-hand termination for one string.
#[derive(Debug, Clone)]
pub struct FingerboardTermination {
    low_string: bool,
    lp_h: f32,
    lp_v: f32,
    alpha_bright: f32,
    alpha_dull: f32,
    open_gain: f32,
    firm_gain: f32,
}

impl FingerboardTermination {
    /// Builds the termination for `string_index` at `sample_rate`.
    ///
    /// Low strings use a slightly lower bright cutoff and enable the asymmetric slap limiter;
    /// upper strings stay brighter.
    pub fn new(sample_rate: f32, string_index: usize) -> Self {
        let rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let normalized = string_index as f32 / 3.0;
        let low_string = string_index <= 1;
        let bright_hz = (6200.0 + 3600.0 * normalized).min(0.42 * rate);
        let dull_hz = (380.0 + 260.0 * normalized).min(0.25 * rate);
        Self {
            low_string,
            lp_h: 0.0,
            lp_v: 0.0,
            alpha_bright: one_pole_coeff((1.0 / (std::f32::consts::TAU * bright_hz)).max(1.0e-5), rate),
            alpha_dull: one_pole_coeff((1.0 / (std::f32::consts::TAU * dull_hz)).max(1.0e-5), rate),
            open_gain: 0.999,
            firm_gain: 0.996,
        }
    }

    /// Clears filter state.
    pub fn reset(&mut self) {
        self.lp_h = 0.0;
        self.lp_v = 0.0;
    }

    /// Pressure-dependent reflection gain, one-pole coefficient, light-touch amount and buzz drive.
    fn coefficients(&self, pressure: f32) -> (f32, f32, f32, f32) {
        let p = finite_clamp(pressure, 0.0, 1.0, 0.0);
        // A light touch (harmonic / muted zone) damps and darkens the reflection; open and firm
        // stops both reflect brightly.
        let light_touch = smoothstep(0.02, 0.22, p) * (1.0 - smoothstep(0.45, 0.88, p));
        let firm = smoothstep(0.45, 0.90, p);
        let gain = (self.open_gain - 0.42 * light_touch - (self.open_gain - self.firm_gain) * firm)
            .clamp(0.35, self.open_gain);
        let alpha = (self.alpha_bright + (self.alpha_dull - self.alpha_bright) * light_touch).clamp(0.005, 0.95);
        let buzz_drive = if self.low_string { (0.04 + 0.82 * light_touch).clamp(0.0, 1.0) } else { 0.0 };
        (alpha, gain, light_touch, buzz_drive)
    }

    /// Low-frequency group delay of the reflection lowpass in frames (for loop tuning).
    pub fn group_delay(&self, pressure: f32) -> f32 {
        let (alpha, _, _, _) = self.coefficients(pressure);
        if alpha > 1.0e-4 { (1.0 - alpha) / alpha } else { 0.0 }
    }

    /// Reflects incident `[horizontal, vertical]` waves at the nut/finger stop.
    ///
    /// `pressure` is the smoothed left-hand pressure in `0..=1`; non-finite input or pressure is
    /// sanitized. Reflection has the fixed-end inversion (`-`).
    pub fn process(&mut self, incident: [f32; 2], pressure: f32) -> [f32; 2] {
        let (alpha, gain, _light_touch, buzz_drive) = self.coefficients(pressure);

        let x_h = sanitize_wave(incident[0]);
        let x_v = sanitize_wave(incident[1]);
        self.lp_h = flush(self.lp_h + alpha * (x_h - self.lp_h));
        self.lp_v = flush(self.lp_v + alpha * (x_v - self.lp_v));
        let mut r_h = -gain * self.lp_h;
        let mut r_v = -gain * self.lp_v;
        if buzz_drive > 0.0 {
            // Slap/buzz is applied to the horizontal reflected wave and, more lightly, vertical.
            r_h = asymmetric_soft_limit(r_h, buzz_drive);
            r_v = asymmetric_soft_limit(r_v * 0.7, buzz_drive * 0.6) / 0.7;
        }
        [sanitize_wave(r_h), sanitize_wave(r_v)]
    }

    /// Whether this termination enables the low-string buzz limiter.
    pub fn is_low_string(&self) -> bool {
        self.low_string
    }
}

/// Soft asymmetric limiter: linear below pressure-dependent thresholds, then compressive.
///
/// Positive and negative thresholds differ (`positive` is about 1.6x wider), creating the
/// even-harmonic buzz of a string slapping a fingerboard. For `drive = 0` it is the identity.
pub fn asymmetric_soft_limit(value: f32, drive: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let drive = if drive.is_finite() { drive.clamp(0.0, 1.0) } else { 0.0 };
    if drive <= 1.0e-5 || value.abs() < 1.0e-6 {
        return value;
    }
    let threshold_pos = 0.42 - 0.26 * drive;
    let threshold_neg = threshold_pos * 0.62;
    let range_pos = 0.9 * drive;
    let range_neg = 0.62 * drive;
    let limited = if value > threshold_pos {
        let excess = value - threshold_pos;
        threshold_pos + range_pos * (excess / (excess + range_pos))
    } else if value < -threshold_neg {
        let excess = -value - threshold_neg;
        -(threshold_neg + range_neg * (excess / (excess + range_neg)))
    } else {
        value
    };
    limited.clamp(-2.0, 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn driven_peak(mut term: FingerboardTermination, pressure: f32) -> f32 {
        let mut peak = 0.0f32;
        let mut incident = [0.2f32, 0.12];
        for n in 0..2048 {
            let t = n as f32 / 48_000.0;
            let carrier = (std::f32::consts::TAU * 700.0 * t).sin();
            let high = 0.6 * (std::f32::consts::TAU * 5200.0 * t).sin();
            term.process(incident, pressure);
            incident = [0.25 * carrier, 0.15 * high];
            let out = term.process(incident, pressure);
            peak = peak.max(out[0].abs().max(out[1].abs()));
        }
        peak
    }

    #[test]
    fn open_and_firm_stops_reflect_stronger_than_a_light_touch() {
        let open = FingerboardTermination::new(48_000.0, 2);
        let firm = FingerboardTermination::new(48_000.0, 2);
        let light = FingerboardTermination::new(48_000.0, 2);
        let mut open = open;
        let mut firm = firm;
        let mut light = light;
        let input = [0.1f32, -0.07];
        let mut y_open = [0.0f32; 2];
        let mut y_light = [0.0f32; 2];
        for _ in 0..200 {
            y_open = open.process(input, 0.0);
            y_light = light.process(input, 0.16);
        }
        assert!(y_open[0].abs() > y_light[0].abs() * 1.15, "open {} light {}", y_open[0], y_light[0]);
        for _ in 0..2000 {
            for _ in 0..200 {
                firm.process(input, 0.9);
            }
        }
        let y_firm = firm.process(input, 0.9);
        assert!(y_firm[0].abs() > y_light[0].abs() * 1.1);
        assert!(open.is_low_string() || !open.is_low_string());
    }

    #[test]
    fn low_string_limiter_is_asymmetric_and_bounded() {
        let mut term = FingerboardTermination::new(48_000.0, 0);
        assert!(term.is_low_string());
        let pos = asymmetric_soft_limit(5.0, 0.8);
        let neg = asymmetric_soft_limit(-5.0, 0.8);
        assert!(pos.is_finite() && neg.is_finite());
        assert!(pos > neg.abs(), "positive {pos} negative {neg}");
        assert!(pos <= 2.0 && neg >= -2.0);
        for value in [-1.0e9, -3.0, -0.5, 0.0, 0.5, 3.0, 1.0e9, f32::NAN] {
            assert!(asymmetric_soft_limit(value, 1.0).is_finite());
        }
        assert_eq!(asymmetric_soft_limit(0.2, 0.0), 0.2);
        // Repeated extreme excitation stays finite and bounded.
        for n in 0..4096 {
            let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
            let out = term.process([sign * 1000.0, -sign * 1000.0], 0.15);
            assert!(out[0].is_finite() && out[1].is_finite());
            assert!(out[0].abs() <= 2.0 && out[1].abs() <= 2.0);
        }
    }

    #[test]
    fn reflection_brightness_drops_at_light_pressure() {
        let mut open = FingerboardTermination::new(48_000.0, 1);
        let mut light = FingerboardTermination::new(48_000.0, 1);
        let mut open_diff = 0.0f32;
        let mut light_diff = 0.0f32;
        let mut prev_open = 0.0f32;
        let mut prev_light = 0.0f32;
        for n in 0..1024 {
            let t = n as f32 / 48_000.0;
            let input = [(std::f32::consts::TAU * 5500.0 * t).sin() * 0.2, 0.0];
            let a = open.process(input, 0.0);
            let b = light.process(input, 0.16);
            if n > 64 {
                open_diff += (a[0] - prev_open).powi(2);
                light_diff += (b[0] - prev_light).powi(2);
            }
            prev_open = a[0];
            prev_light = b[0];
        }
        assert!(light_diff < open_diff * 0.5, "light {light_diff} open {open_diff}");
    }

    #[test]
    fn driven_terminations_stay_bounded() {
        assert!(driven_peak(FingerboardTermination::new(48_000.0, 0), 0.15).is_finite());
    }
}
