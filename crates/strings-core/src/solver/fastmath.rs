// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fast approximations for the audio-rate inner loops.
//!
//! `exp2` replaces `powf` in pitch-ratio and scaling paths (relative error below 1e-7 over the
//! clamped range, so pitch error is far below a hundredth of a cent), and `sin_pi` shapes the
//! short pizzicato pluck pulse without a per-sample trigonometric call.

use std::f64::consts::PI;

/// Clamps to the range where `2^x` is a finite normal or zero.
#[inline]
fn clamp_exp2_input(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(-1022.0, 1023.0) }
}

/// `2^x` via range reduction and a degree-8 Taylor polynomial for `2^f`, `f` in `[0, 1)`.
#[inline]
pub fn exp2(x: f64) -> f64 {
    if x == f64::NEG_INFINITY {
        return 0.0;
    }
    if x == f64::INFINITY {
        return f64::INFINITY;
    }
    let x = clamp_exp2_input(x);
    let whole = x.floor();
    let f = x - whole;
    // Horner for sum (ln 2 * f)^k / k!, k = 0..=8.
    let mut p = 1.321_548_679_014_430_7e-6;
    p = p * f + 1.525_273_380_405_984e-5;
    p = p * f + 1.540_353_039_338_160_6e-4;
    p = p * f + 1.333_355_814_642_844_3e-3;
    p = p * f + 9.618_129_107_628_477e-3;
    p = p * f + 5.550_410_866_482_158e-2;
    p = p * f + 2.402_265_069_591_007e-1;
    p = p * f + std::f64::consts::LN_2;
    p = p * f + 1.0;
    let whole = whole as i32;
    if whole < -1022 {
        return 0.0;
    }
    let scale = f64::from_bits(((whole + 1023) as u64) << 52);
    p * scale
}

/// `sin(pi * x)` for `x` in `[0, 1]`, via a degree-8 cosine polynomial around the midpoint.
#[inline]
pub fn sin_pi(x: f64) -> f64 {
    let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
    if x <= 0.0 || x >= 1.0 {
        return 0.0;
    }
    let z = PI * (x - 0.5);
    let z2 = z * z;
    let mut p = 1.0 / 40_320.0;
    p = p * z2 - 1.0 / 720.0;
    p = p * z2 + 1.0 / 24.0;
    p = p * z2 - 0.5;
    p * z2 + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp2_tracks_the_standard_function_within_a_hundredth_of_a_cent() {
        for step in -2400..=2400 {
            let x = step as f64 / 120.0;
            let want = 2f64.powf(x);
            let got = exp2(x);
            let relative = (got - want).abs() / want;
            assert!(relative < 2e-7, "x={x}: got {got}, want {want}");
        }
        assert_eq!(exp2(0.0), 1.0);
        assert_eq!(exp2(f64::NEG_INFINITY), 0.0);
        assert!(exp2(f64::INFINITY).is_infinite());
        assert!(exp2(f64::NAN) == 1.0);
        assert_eq!(exp2(-1022.0).to_bits(), 2f64.powi(-1022).to_bits());
        assert_eq!(exp2(1023.0).to_bits(), 2f64.powi(1023).to_bits());
        assert_eq!(exp2(1024.0).to_bits(), 2f64.powi(1023).to_bits());
    }

    #[test]
    fn sin_pi_matches_the_raised_sine_shape() {
        for step in 0..=100 {
            let x = step as f64 / 100.0;
            let want = (PI * x).sin();
            let got = sin_pi(x);
            assert!((got - want).abs() < 2e-4, "x={x}: got {got}, want {want}");
        }
        assert!(sin_pi(0.0).abs() < 1e-9);
        assert!((sin_pi(0.5) - 1.0).abs() < 1e-9);
        assert!(sin_pi(1.0).abs() < 1e-9);
        assert_eq!(sin_pi(f64::NAN), sin_pi(0.0));
    }
}
