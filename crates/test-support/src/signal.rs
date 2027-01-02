// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A test signal and the two measures tests take of a render.

use std::f64::consts::TAU;

/// `frames` samples of a sine at `hz` and `level` (peak), starting at phase 0.
pub fn sine(hz: f64, sample_rate: f64, frames: usize, level: f64) -> Vec<f32> {
    (0..frames).map(|i| (level * (TAU * hz * i as f64 / sample_rate).sin()) as f32).collect()
}

/// The largest absolute sample, 0 for no samples.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// The root mean square, 0 for no samples.
pub fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / samples.len() as f64).sqrt()
}

/// The stiffness of a made-up string at middle C ([`struck_strings`]); it doubles every two
/// octaves up.
pub const STRING_STIFFNESS: f64 = 2.5e-4;

/// Made-up strings struck together at time 0, mono: each a key, how far it is tuned from the key
/// in semitones, and its gain. A string's partials are a stiff string's, decay faster the higher
/// they are and rise in 3 ms; tuned, every partial's frequency moves and nothing else does, so a
/// chord with one string tuned is what moving that note in the untuned chord should give.
pub fn struck_strings(sample_rate: u32, seconds: f64, strings: &[(u8, f64, f64)]) -> Vec<f32> {
    use std::f64::consts::{PI, TAU};
    let rate = f64::from(sample_rate);
    let mut mix = vec![0.0_f64; (seconds * rate) as usize];
    for &(key, semitones, gain) in strings {
        let ratio = 2.0_f64.powf(semitones / 12.0);
        let f0 = 440.0 * 2.0_f64.powf((f64::from(key) - 69.0) / 12.0);
        let b = STRING_STIFFNESS * 2.0_f64.powf((f64::from(key) - 60.0) / 24.0);
        for k in 1..=40_usize {
            let kf = k as f64;
            let hz = kf * f0 * ((1.0 + b * kf * kf) / (1.0 + b)).sqrt();
            if hz * ratio > 9_000.0 {
                break;
            }
            let amplitude = gain * 0.2 * (PI * kf / 7.3).sin().abs().max(0.05) / kf.powf(1.1);
            let t60 = 0.3 + 5.0 / (1.0 + (hz / 3000.0).powi(2));
            let phase = 1.7 * kf + f64::from(key);
            for (n, slot) in mix.iter_mut().enumerate() {
                let t = n as f64 / rate;
                let rise = if t < 0.003 { 0.5 - 0.5 * (PI * t / 0.003).cos() } else { 1.0 };
                *slot += rise * amplitude * (-1000.0_f64.ln() * t / t60).exp() * (TAU * hz * ratio * t + phase).sin();
            }
        }
    }
    mix.iter().map(|x| *x as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_has_its_level_as_peak_and_its_rms() {
        let s = sine(100.0, 48_000.0, 48_000, 0.5);
        assert!((peak(&s) - 0.5).abs() < 1e-4);
        assert!((rms(&s) - 0.5 / 2f64.sqrt()).abs() < 1e-4);
        assert_eq!((peak(&[]), rms(&[])), (0.0, 0.0));
    }
}
