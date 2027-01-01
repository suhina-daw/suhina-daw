// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Band-limited oscillator primitives for subtractive synthesis.
//!
//! A phase runs from 0 to 1 and advances by the instantaneous frequency divided by the sample
//! rate. Saw and pulse edges use PolyBLEP; the other waves are continuous. The `shape` argument
//! of [`sample`] maps a 0..1 Shape control to a waveform-specific timbre change. Everything is
//! plain `f64` state, allocation-free and panic-free for any input.

use std::f64::consts::TAU;

/// The waveforms of an oscillator. `Osc 2` uses the subset it exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Triangle,
    SharkTooth,
    Saturated,
    Saw,
    Pulse,
    Rectangle,
}

impl Waveform {
    /// The waveform at an Osc 1 choice index.
    pub fn osc1(index: usize) -> Option<Self> {
        Some(match index {
            0 => Self::Sine,
            1 => Self::Triangle,
            2 => Self::SharkTooth,
            3 => Self::Saturated,
            4 => Self::Saw,
            5 => Self::Pulse,
            6 => Self::Rectangle,
            _ => return None,
        })
    }

    /// The waveform at an Osc 2 choice index (Sine, Triangle, Saturated, Saw, Rectangle).
    pub fn osc2(index: usize) -> Option<Self> {
        Some(match index {
            0 => Self::Sine,
            1 => Self::Triangle,
            2 => Self::Saturated,
            3 => Self::Saw,
            4 => Self::Rectangle,
            _ => return None,
        })
    }
}

/// A unit PolyBLEP correction for a discontinuity at phase 0.
#[inline]
fn poly_blep(t: f64, dt: f64) -> f64 {
    if !(dt > 0.0 && dt < 0.5) || !t.is_finite() {
        return 0.0;
    }
    if t < dt {
        let u = t / dt;
        2.0 * u - u * u - 1.0
    } else if t > 1.0 - dt {
        let u = (t - 1.0) / dt;
        u * u + 2.0 * u + 1.0
    } else {
        0.0
    }
}

/// A band-limited saw at `phase`, advancing `dt` cycles per sample.
#[inline]
fn saw(phase: f64, dt: f64) -> f64 {
    2.0 * phase - 1.0 - poly_blep(phase, dt)
}

/// A band-limited pulse with duty `width` at `phase` (0..1), advancing `dt` cycles per sample.
///
/// Both edges use PolyBLEP; `width` is clamped to 2%..98%, and non-finite arguments fall back to
/// neutral values. The result is finite for any input.
#[inline]
pub fn pulse(phase: f64, width: f64, dt: f64) -> f64 {
    let phase = if phase.is_finite() { phase.rem_euclid(1.0) } else { 0.0 };
    let dt = if dt.is_finite() { dt.clamp(0.0, 0.49) } else { 0.0 };
    let width = if width.is_finite() { width.clamp(0.02, 0.98) } else { 0.5 };
    let base = if phase < width { 1.0 } else { -1.0 };
    let falling = (phase - width).rem_euclid(1.0);
    base + poly_blep(phase, dt) - poly_blep(falling, dt)
}

/// A triangle starting at zero, rising first, from -1 to 1.
#[inline]
fn triangle(phase: f64) -> f64 {
    if phase < 0.25 {
        4.0 * phase
    } else if phase < 0.75 {
        2.0 - 4.0 * phase
    } else {
        4.0 * phase - 4.0
    }
}

/// The waveform at `phase` (0..1), `shape` (0..1) and phase increment `dt`.
///
/// Non-finite arguments fall back to neutral values and the result is always finite.
pub fn sample(wave: Waveform, phase: f64, shape: f64, dt: f64) -> f64 {
    let phase = if phase.is_finite() { phase.rem_euclid(1.0) } else { 0.0 };
    let shape = if shape.is_finite() { shape.clamp(0.0, 1.0) } else { 0.0 };
    let dt = if dt.is_finite() { dt.clamp(0.0, 0.49) } else { 0.0 };
    let value = match wave {
        Waveform::Sine => {
            let theta = TAU * phase;
            let x = theta.sin();
            (theta + 2.5 * shape * x).sin()
        }
        Waveform::Triangle => {
            // Fold the triangle's peaks back at the full scale instead of wrapping a fractional
            // phase multiplier at the outer cycle boundary: the waveform stays periodic and
            // continuous for every Shape while still gaining fold harmonics.
            let folded = triangle(phase) * (1.0 + 3.0 * shape);
            let wrapped = (folded + 1.0).rem_euclid(4.0);
            if wrapped <= 2.0 { wrapped - 1.0 } else { 3.0 - wrapped }
        }
        Waveform::SharkTooth => {
            let tri = triangle(phase);
            tri + (saw(phase, dt) - tri) * shape
        }
        Waveform::Saturated => {
            let base = 0.5 * (TAU * phase).sin() + 0.5 * triangle(phase);
            let gain = 1.0 + 4.0 * shape;
            (gain * base).tanh() / gain.tanh()
        }
        Waveform::Saw => {
            if shape <= 1e-6 {
                saw(phase, dt)
            } else {
                let ratio = 1.0 + 4.0 * shape;
                let inner = (phase * ratio).fract();
                let jump = ratio.fract();
                let whole = ratio.floor() as usize;
                let mut value = 2.0 * inner - 1.0;
                if jump <= 1e-12 {
                    // Integer ratio: interior wraps are full saw edges and so is the outer wrap.
                    for k in 1..whole {
                        let boundary = k as f64 / ratio;
                        value -= poly_blep((phase - boundary).rem_euclid(1.0), dt);
                    }
                    value -= poly_blep(phase, dt);
                } else {
                    // Non-integer ratio: interior wraps are full saw edges; the outer wrap resets
                    // the inner phase from `jump` to zero, a downward step of `2 * jump`.
                    for k in 1..=whole {
                        let boundary = k as f64 / ratio;
                        value -= poly_blep((phase - boundary).rem_euclid(1.0), dt);
                    }
                    value -= jump * poly_blep(phase, dt);
                }
                value
            }
        }
        Waveform::Pulse => pulse(phase, 0.25 + 0.25 * shape, dt),
        Waveform::Rectangle => pulse(phase, 0.5 - 0.4 * shape, dt),
    };
    if value.is_finite() { value } else { 0.0 }
}

/// A phase accumulator with its own phase.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Oscillator {
    phase: f64,
}

impl Oscillator {
    /// A silent oscillator at `phase` cycles (wrapped to 0..1).
    pub fn new(phase: f64) -> Self {
        Self { phase: wrap(phase) }
    }

    /// Sets the phase, wrapped to 0..1.
    pub fn set_phase(&mut self, phase: f64) {
        self.phase = wrap(phase);
    }

    /// The current phase, 0..1.
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// Resets the phase to zero.
    pub fn reset(&mut self) {
        self.phase = 0.0;
    }

    /// Produces one sample at `frequency_hz` and advances the phase.
    #[inline]
    pub fn tick(&mut self, wave: Waveform, shape: f64, frequency_hz: f64, sample_rate: f64) -> f64 {
        let dt = if frequency_hz.is_finite() && sample_rate.is_finite() && sample_rate > 0.0 {
            (frequency_hz / sample_rate).clamp(0.0, 0.49)
        } else {
            0.0
        };
        let value = sample(wave, self.phase, shape, dt);
        self.phase = (self.phase + dt).rem_euclid(1.0);
        value
    }
}

fn wrap(phase: f64) -> f64 {
    if phase.is_finite() { phase.rem_euclid(1.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn render(wave: Waveform, shape: f64, hz: f64, frames: usize) -> Vec<f64> {
        let mut osc = Oscillator::default();
        (0..frames).map(|_| osc.tick(wave, shape, hz, SR)).collect()
    }

    #[test]
    fn choice_indices_cover_the_documented_waves() {
        assert_eq!(Waveform::osc1(0), Some(Waveform::Sine));
        assert_eq!(Waveform::osc1(2), Some(Waveform::SharkTooth));
        assert_eq!(Waveform::osc1(6), Some(Waveform::Rectangle));
        assert_eq!(Waveform::osc1(7), None);
        assert_eq!(Waveform::osc2(2), Some(Waveform::Saturated));
        assert_eq!(Waveform::osc2(4), Some(Waveform::Rectangle));
        assert_eq!(Waveform::osc2(5), None);
    }

    #[test]
    fn zero_shape_is_the_base_wave() {
        for n in 0..400 {
            let p = n as f64 / 400.0;
            assert!((sample(Waveform::Sine, p, 0.0, 0.01) - (TAU * p).sin()).abs() < 1e-12);
            assert!((sample(Waveform::Triangle, p, 0.0, 0.01) - triangle(p)).abs() < 1e-12);
            assert!((sample(Waveform::SharkTooth, p, 0.0, 0.01) - triangle(p)).abs() < 1e-12);
            assert!((sample(Waveform::Rectangle, p, 0.0, 0.01) - pulse(p, 0.5, 0.01)).abs() < 1e-12);
        }
    }

    #[test]
    fn shaped_saw_smooths_every_edge_without_a_wrap_spike() {
        let dt = 0.002;
        for shape in [0.05f64, 0.35, 0.6, 0.999] {
            let ratio = 1.0 + 4.0 * shape;
            let jump = ratio.fract();
            let expected = if jump <= 1e-12 { 0.0 } else { jump - 1.0 };
            assert!((sample(Waveform::Saw, 0.0, shape, dt) - expected).abs() < 1e-9, "{shape}");
            assert!((sample(Waveform::Saw, 1.0 - 1e-9, shape, dt) - expected).abs() < 1e-3, "{shape}");
            // No sample in a rendered saw may jump to a positive wrap spike.
            let samples = render(Waveform::Saw, shape, 220.0, 4_800);
            assert!(samples.iter().all(|v| v.is_finite() && v.abs() <= 1.2), "{shape}: {samples:?}");
        }
        // The near-integer ratio has an inner wrap close to the outer wrap too.
        let near_integer = 1.0f64 + 4.0 * 0.251;
        assert!((sample(Waveform::Saw, 0.0, 0.251, dt) - (near_integer.fract() - 1.0)).abs() < 0.01);
    }

    #[test]
    fn shape_changes_every_wave_and_stays_bounded() {
        for wave in [
            Waveform::Sine,
            Waveform::Triangle,
            Waveform::SharkTooth,
            Waveform::Saturated,
            Waveform::Saw,
            Waveform::Pulse,
            Waveform::Rectangle,
        ] {
            for shape in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let samples = render(wave, shape, 220.0, 4_800);
                let peak = samples.iter().fold(0.0f64, |m, v| m.max(v.abs()));
                assert!(samples.iter().all(|v| v.is_finite()));
                assert!(peak > 0.02 && peak <= 2.5, "{wave:?} shape {shape}: peak {peak}");
            }
            let a = render(wave, 0.0, 220.0, 2_000);
            let b = render(wave, 0.8, 220.0, 2_000);
            let difference: f64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
            assert!(difference > 10.0, "{wave:?}: shape made no difference");
        }
    }

    #[test]
    fn shaped_triangle_is_continuous_across_the_wrap_and_spectrally_folded() {
        let base = render(Waveform::Triangle, 0.0, 220.0, 4_800);
        let third_base = magnitude(&base, 660.0);
        for shape in [0.15f64, 0.25, 0.45, 0.75, 1.0] {
            let dt = 220.0 / SR;
            let before = sample(Waveform::Triangle, 1.0 - 1e-9, shape, dt);
            let after = sample(Waveform::Triangle, 1e-9, shape, dt);
            assert!((before - after).abs() < 1e-6, "shape {shape}: wrap jumps {before} -> {after}");
            let samples = render(Waveform::Triangle, shape, 220.0, 4_800);
            let max_step = samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0f64, f64::max);
            assert!(max_step < 0.1, "shape {shape}: step {max_step} reads as a discontinuity: {samples:?}");
            assert!(samples.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-9), "shape {shape}");
        }
        let folded = render(Waveform::Triangle, 0.25, 220.0, 4_800);
        let third = magnitude(&folded, 660.0);
        assert!(third > third_base * 1.5, "fractional fold gained no harmonic content: {third_base} -> {third}");
        let second = magnitude(&folded, 440.0);
        assert!(second < third * 0.1, "folded triangle stays odd-harmonic: second {second}, third {third}");
    }

    #[test]
    fn phase_advances_at_the_frequency() {
        let mut osc = Oscillator::new(0.0);
        for _ in 0..48_000 {
            let _ = osc.tick(Waveform::Sine, 0.0, 440.0, SR);
        }
        let error = ((osc.phase() - 440.0f64.rem_euclid(1.0) + 0.5).rem_euclid(1.0) - 0.5).abs();
        assert!(error < 1e-9, "{}", osc.phase());
        osc.set_phase(-0.25);
        assert!((osc.phase() - 0.75).abs() < 1e-12);
    }

    #[test]
    fn hostile_inputs_do_not_stick() {
        for wave in [Waveform::Sine, Waveform::Saw, Waveform::Pulse, Waveform::Rectangle] {
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e300, 1e300] {
                let out = sample(wave, value, value, value);
                assert!(out.is_finite() && out.abs() <= 2.5, "{wave:?} {value}: {out}");
            }
        }
        let mut osc = Oscillator::default();
        let out = osc.tick(Waveform::Saw, 0.3, f64::NAN, SR);
        assert!(out.is_finite());
        let out = osc.tick(Waveform::Saw, 0.3, 440.0, f64::NAN);
        assert!(out.is_finite());
    }

    /// A single DFT bin at `hz` with a Hann window, normalized by the coherent gain.
    fn magnitude(signal: &[f64], hz: f64) -> f64 {
        let n = signal.len();
        let (mut re, mut im) = (0.0, 0.0);
        let mut weight = 0.0;
        for (i, &x) in signal.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / (n - 1) as f64).cos();
            let phase = TAU * hz * i as f64 / SR;
            re += x * w * phase.cos();
            im += x * w * phase.sin();
            weight += w;
        }
        2.0 * re.hypot(im) / weight
    }

    #[test]
    fn polyblep_saw_keeps_folded_harmonics_down() {
        // 1760 Hz at 48 kHz: the 14th harmonic is 24 640 Hz and folds to 23 360 Hz.
        let signal = render(Waveform::Saw, 0.0, 1_760.0, 48_000);
        let fundamental = magnitude(&signal[24_000..], 1_760.0);
        let alias = magnitude(&signal[24_000..], 23_360.0);
        let db = 20.0 * (alias / fundamental).max(1e-12).log10();
        assert!(db < -25.0, "folded harmonic is {db:.1} dB below the fundamental");
    }
}
