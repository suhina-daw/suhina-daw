// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The twelve shaper curves of Lion.
//!
//! Each curve is a pure function of the driven input (plus the frame for the two stereo noise
//! and shard textures), in the raw curve domain where Soft Sine and Digital Clip saturate around
//! ±1. Amount sets the gain into the curve and a gentle output scale; Bias offsets the curve's
//! operating point by about two raw units per unit, so the extremes park the signal on a flat
//! part of the curve and the stage's DC blocker removes the offset.

use std::f64::consts::{FRAC_PI_2, PI};

/// Extra small-signal gain at Amount 50 %, in decibels, after Drive. Measured from the reference
/// device's level steps; the amount law adds 32 dB per whole unit of Amount to every curve.
const EXTRA_DB_AT_HALF: [f64; 12] = [17.6, 14.8, 9.4, 18.8, 17.8, 14.5, 8.2, 14.8, 23.4, 13.3, 19.4, 12.3];

/// The raw curve at `w`, after the pre-gain and bias offset.
///
/// `amount` is 0..1, `side` distinguishes the two sides for noise and shards, `time` is the
/// frame time in seconds for the time-varying curves, `frame` is the input frame index for
/// Noise Injection's sample-rate-independent noise, and `level` is the driven signal before
/// the bias offset, so level-proportional noise stays silent on silence. Non-finite input gives 0.
#[inline]
pub fn raw(kind: usize, w: f64, amount: f64, side: u64, time: f64, frame: u64, level: f64) -> f64 {
    if !w.is_finite() {
        return 0.0;
    }
    let amount = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
    let time = if time.is_finite() { time } else { 0.0 };
    let level = if level.is_finite() { level } else { 0.0 };
    // Extreme finite inputs can overflow inside a curve's trigonometric argument; keep the
    // boundary finite even when called directly with such values.
    let value = match kind {
        0 => soft_sine_scaled(w, amount),
        1 => digital_clip(w, amount),
        2 => bit_crusher(w, amount),
        3 => diode_clipper(w, amount),
        4 => tube_preamp(w, amount),
        5 => half_wave(w),
        6 => full_wave(w),
        7 => polynomial(w),
        8 => fractal(w),
        9 => tri_fold(w),
        10 => noise_injection(w, amount, side, frame, level),
        11 => shards(w, amount, side, time),
        _ => w,
    };
    let scaled = value * out_scale(kind);
    if scaled.is_finite() { scaled } else { 0.0 }
}

/// A placement after the curve that keeps the low-signal gain unchanged: the pre-gain is
/// divided by the same factor, so only how hard the curve is driven and its ceiling move.
#[inline]
fn out_scale(kind: usize) -> f64 {
    match kind {
        4 => 0.67,
        _ => 1.0,
    }
}

/// The pre-gain from the stage input (after Drive) into the raw curve domain, including the
/// half-place for the waveform shapes whose small-signal RMS gain differs from a sine's.
#[inline]
pub fn pre_gain(kind: usize, amount: f64) -> f64 {
    let amount = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 0.0 };
    let base = EXTRA_DB_AT_HALF.get(kind).copied().unwrap_or(0.0);
    let gain = 10.0f64.powf((base + 32.0 * (amount - 0.5)) / 20.0);
    match kind {
        4 => gain / ((2.0 / (1.0 + amount)) * out_scale(4)),
        5 => gain / 0.545,
        6 => gain / 0.435,
        7 => gain / (0.62 * out_scale(7)),
        8 => gain / (3.1 * out_scale(8)),
        9 => gain / (0.8 * out_scale(9)),
        11 => gain / (3.2 * out_scale(11)),
        _ => gain / out_scale(kind),
    }
}

/// The bias offset in the raw curve domain: about two units per unit of bias, so ±0.5 reaches
/// the flat top of the Soft Sine curve and ±1 parks the signal past it.
#[inline]
pub fn bias_offset(bias: f64) -> f64 {
    if bias.is_finite() { bias.clamp(-1.0, 1.0) * 2.08 } else { 0.0 }
}

#[inline]
fn soft_sine_scaled(w: f64, amount: f64) -> f64 {
    let m = 1.0 / (1.0 + amount);
    m * suhina_dsp::shape::soft_sine(w * (2.0 / PI) / m)
}

#[inline]
fn digital_clip(w: f64, amount: f64) -> f64 {
    let m = 1.02 / (1.0 + amount);
    w.clamp(-m, m)
}

#[inline]
fn diode_clipper(w: f64, amount: f64) -> f64 {
    let m = 1.2 / (1.0 + amount);
    m * (w / m).tanh()
}

#[inline]
fn tube_preamp(w: f64, amount: f64) -> f64 {
    let m = 2.0 / (1.0 + amount);
    let a = 1.3 / m;
    let b = -0.12;
    let shape = (a * w + b).tanh() - b.tanh();
    let slope = a * (1.0 - b.tanh() * b.tanh());
    m * shape / slope.max(1e-6)
}

#[inline]
fn half_wave(w: f64) -> f64 {
    let m = 1.3;
    (m * (w / m).tanh()).max(0.0)
}

#[inline]
fn full_wave(w: f64) -> f64 {
    let m = 1.0;
    (m * (w / m).tanh()).abs()
}

#[inline]
fn polynomial(w: f64) -> f64 {
    let q = w.clamp(-2.0, 2.0);
    let y = q - q * q * q / 3.0;
    y * 0.62
}

#[inline]
fn fractal(w: f64) -> f64 {
    let s = |x: f64| (FRAC_PI_2 * x).sin();
    // The curve repeats every four raw units; reduce very large finite arguments before the
    // harmonics so their angle never overflows to an infinity.
    let w = if w.abs() > 1.0e6 { w.rem_euclid(4.0) } else { w };
    let mix = s(w) + 0.5 * (3.0 * FRAC_PI_2 * w + 0.7).sin() + 0.3 * (5.0 * FRAC_PI_2 * w + 1.9).sin();
    // Start the curve at zero, so silence stays silent after construction or reset.
    let zero = 0.5 * 0.7f64.sin() + 0.3 * 1.9f64.sin();
    // The 2.613 normalizes the slope at zero to one before the saturation scale.
    (mix - zero) * 3.1 / 2.613
}

#[inline]
fn triangle(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let p = (v + 1.0).rem_euclid(4.0);
    let t = if p < 2.0 { p } else { 4.0 - p };
    t - 1.0
}

fn tri_fold(w: f64) -> f64 {
    0.8 * triangle(w)
}

#[inline]
fn bit_crusher(w: f64, amount: f64) -> f64 {
    let range = 0.865;
    let x = (w / range).clamp(-1.0, 1.0);
    let mu = 0.48;
    let compressed = x.signum() * (1.0 + mu * x.abs()).ln() / (1.0 + mu).ln();
    // Amount lowers the number of quantizer steps per polarity.
    let steps = (2.0 + 5.08 * (1.0 - amount)).round().clamp(2.0, 7.0);
    // A symmetric mid-riser steps a tiny signal to ±half a step, which gives the quiet end of
    // the crusher its pitched, square character; exact zero stays zero. The upper bin is clamped
    // before its center is taken, so saturation is symmetric and continuous at both ends.
    let q = if compressed == 0.0 {
        0.0
    } else {
        let magnitude = compressed.abs();
        let bin = (magnitude * steps).floor().clamp(0.0, steps - 1.0);
        (bin + 0.5) / steps * compressed.signum()
    };
    let expanded = q.signum() * (((1.0 + mu).powf(q.abs()) - 1.0) / mu);
    expanded * range
}

/// A repeatable hash of a frame and side, from -1 to 1.
#[inline]
fn frame_noise(frame: u64, side: u64) -> f64 {
    let mut x = frame.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(side.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 29;
    (x >> 40) as f64 / (1u64 << 23) as f64 - 1.0
}

#[inline]
fn noise_injection(w: f64, amount: f64, side: u64, frame: u64, level: f64) -> f64 {
    // The noise is expressed in relation to the un-biased signal level, so silence stays silent.
    let n = frame_noise(frame, side) * 0.35 * amount * level.abs().min(1.0);
    soft_sine_scaled(w + n, amount)
}

#[inline]
fn shards(w: f64, amount: f64, side: u64, time: f64) -> f64 {
    let phase = time * (0.7 + 0.5 * amount) + if side & 1 == 0 { 0.0 } else { 0.37 };
    let gain = 1.0 + 0.25 * (std::f64::consts::TAU * phase).sin();
    let m = 3.2;
    m * triangle(w * gain)
}
