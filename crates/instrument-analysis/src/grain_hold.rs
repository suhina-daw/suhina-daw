// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The material of a grain hold (`docs/spec/instrument-grain-hold.md` › What is analyzed), from
//! what the continuation's fit has already measured: every harmonic's level and stereo phase per
//! control frame, the cents, the feature grains are matched on, which frames may start a grain,
//! each harmonic's phase at the join and the residual per channel. Off the audio thread;
//! allocates.

use std::f64::consts::TAU;

use rustfft::{FftPlanner, num_complex::Complex64};

use crate::continuation::{median, zero_phase};
use suhina_dsp::continuation::math::C;
use suhina_dsp::grain_hold::{GRAIN_SECONDS, GrainHold, MAX_FRAMES, MIN_SECONDS, Measured};

/// A frame may start a grain when the mean vibrato depth over the grain is at least this share
/// of that mean's median.
const MIN_DEPTH: f64 = 0.7;
/// The level's smoothing, the feature's low-pass and the vibrato band, in Hz.
const LEVEL_HZ: f64 = 50.0;
const FEATURE_HZ: f64 = 20.0;
const VIBRATO_LOW_HZ: f64 = 3.0;
const VIBRATO_HIGH_HZ: f64 = 10.0;
/// The low-pass of the first harmonic's pitch, in Hz.
const WANDER_HZ: f64 = 40.0;

/// What the continuation's fit hands over, all of the padded analysis span that starts at the
/// recording's sample `span_start`.
pub(crate) struct Fitted<'a> {
    pub sample_rate: f64,
    pub span_start: usize,
    /// Decimation of the demodulated harmonics (`frame rate = sample_rate / decimation`).
    pub decimation: usize,
    /// Per harmonic, the mid's and (stereo) the side's demodulated values per frame.
    pub mid: &'a [Vec<C>],
    pub side: &'a [Vec<C>],
    /// Per sample: the pitch, its phase, the mid's and the side's residual.
    pub f0: &'a [f64],
    pub phi: &'a [f64],
    pub residual: &'a [f64],
    pub side_residual: &'a [f64],
    pub f0m: f64,
    /// The material and the join, as samples of the recording.
    pub material: std::ops::Range<usize>,
    pub join: usize,
}

/// The grain hold's material, or none when it is too short or out of bounds.
pub(crate) fn measure(fit: &Fitted) -> Option<GrainHold> {
    let sr = fit.sample_rate;
    let ds = fit.decimation.max(1);
    let frame_rate = sr / ds as f64;
    let first = fit.material.start.checked_sub(fit.span_start)?.div_ceil(ds);
    let last = (fit.material.end.checked_sub(fit.span_start)? / ds).min(fit.mid.first()?.len());
    let frames = last.checked_sub(first)?.min(MAX_FRAMES);
    if (frames as f64) < MIN_SECONDS * frame_rate {
        return None;
    }
    let range = first..first + frames;
    let stereo = !fit.side.is_empty();
    let channels = if stereo { 2 } else { 1 };

    // The cents over the whole span, then its feature and vibrato depth, cut to the material.
    let span_frames = fit.mid.first()?.len();
    let wander = wander(fit.mid, frame_rate);
    let span_cents: Vec<f64> = (0..span_frames)
        .map(|n| {
            let f = fit.f0.get(n * ds).copied().unwrap_or(fit.f0m) + wander.get(n).copied().unwrap_or(0.0);
            1200.0 * (f.max(1.0) / fit.f0m).log2()
        })
        .collect();
    let feature = zero_phase(&span_cents, FEATURE_HZ, frame_rate);
    let high = zero_phase(&span_cents, VIBRATO_HIGH_HZ, frame_rate);
    let low = zero_phase(&span_cents, VIBRATO_LOW_HZ, frame_rate);
    let band: Vec<f64> = high.iter().zip(&low).map(|(h, l)| h - l).collect();
    let depth = envelope(&band);
    let cut = |v: &[f64]| v.get(range.clone()).map(<[f64]>::to_vec);
    let cents = cut(&span_cents)?;
    let feature = cut(&feature)?;
    let depth = cut(&depth)?;
    let eligible = eligible(&depth, (GRAIN_SECONDS * frame_rate).round() as usize);

    // Levels and stereo phases per channel, harmonic and frame.
    let channel_of = |c: usize, h: usize, n: usize| -> C {
        let m = fit.mid.get(h).and_then(|s| s.get(n)).copied().unwrap_or(C::ZERO);
        if !stereo {
            return m;
        }
        let s = fit.side.get(h).and_then(|s| s.get(n)).copied().unwrap_or(C::ZERO);
        if c == 0 { m + s } else { m - s }
    };
    let harmonics = fit.mid.len();
    let mut levels_db = (0..channels).map(|_| Vec::with_capacity(harmonics)).collect::<Vec<_>>();
    let mut phases = if stereo { (0..2).map(|_| Vec::with_capacity(harmonics)).collect() } else { Vec::new() };
    for (c, channel) in levels_db.iter_mut().enumerate() {
        for h in 0..harmonics {
            let magnitude: Vec<f64> = range.clone().map(|n| channel_of(c, h, n).abs()).collect();
            let smooth = zero_phase(&magnitude, LEVEL_HZ, frame_rate);
            channel.push(smooth.iter().map(|a| 20.0 * a.max(1e-9).log10()).collect());
            if let Some(phase) = phases.get_mut(c) {
                let offsets = range
                    .clone()
                    .map(|n| {
                        let mid = fit.mid.get(h).and_then(|s| s.get(n)).copied().unwrap_or(C::ZERO);
                        (channel_of(c, h, n) * mid.conj()).arg()
                    })
                    .collect();
                phase.push(offsets);
            }
        }
    }

    // Each harmonic's phase at the join, and the pitch track's.
    let join_offset = fit.join.checked_sub(fit.span_start)?;
    let join_phi = fit.phi.get(join_offset).copied()?;
    let position = join_offset as f64 / ds as f64;
    let start_phase = (0..harmonics)
        .map(|h| {
            let series = fit.mid.get(h).map_or(&[][..], Vec::as_slice);
            let i = position.floor() as usize;
            let f = position - i as f64;
            let a = series.get(i).copied().unwrap_or(C::ZERO);
            let b = series.get(i + 1).copied().unwrap_or(a);
            let value = a.scale(1.0 - f) + b.scale(f);
            let phase = (h + 1) as f64 * join_phi + value.arg();
            (phase + std::f64::consts::PI).rem_euclid(TAU) - std::f64::consts::PI
        })
        .collect();

    // The residual per channel over the material's samples.
    let samples = range.start * ds..range.end * ds;
    let mid_residual = fit.residual.get(samples.clone())?;
    let residual = if stereo {
        let side = fit.side_residual.get(samples)?;
        vec![
            mid_residual.iter().zip(side).map(|(m, s)| m + s).collect(),
            mid_residual.iter().zip(side).map(|(m, s)| m - s).collect(),
        ]
    } else {
        vec![mid_residual.to_vec()]
    };

    let measured = Measured {
        recording_rate: sr,
        f0: fit.f0m,
        frame_rate,
        material_start: (fit.span_start + range.start * ds) as f64 / sr,
        join: fit.join as f64 / sr,
        join_phase: join_phi.rem_euclid(TAU),
        cents,
        feature,
        eligible,
        start_phase,
        levels_db,
        phases,
        residual,
    };
    GrainHold::quantize(&measured).ok()
}

/// What the first harmonic's own phase adds to the pitch track, in Hz per frame: its phase
/// advance per frame, low-passed at [`WANDER_HZ`]. The fit's track weighs eight harmonics and is
/// smoothed to 12 Hz; on a cello the first harmonic swings wider in the vibrato, and the approved
/// prototype played the first harmonic's pitch.
fn wander(mid: &[Vec<C>], frame_rate: f64) -> Vec<f64> {
    let Some(first) = mid.first() else { return Vec::new() };
    let raw: Vec<f64> = (0..first.len())
        .map(|n| {
            let (Some(a), Some(b)) = (first.get(n.saturating_sub(1)), first.get(n.max(1))) else { return 0.0 };
            (*b * a.conj()).arg() * frame_rate / TAU
        })
        .collect();
    zero_phase(&raw, WANDER_HZ, frame_rate)
}

/// The magnitude of the analytic signal of `values`.
fn envelope(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let mut planner = FftPlanner::<f64>::new();
    let mut buffer: Vec<Complex64> = values.iter().map(|v| Complex64::new(*v, 0.0)).collect();
    planner.plan_fft_forward(n).process(&mut buffer);
    // Negative frequencies dropped, positive ones doubled; DC and (for an even length) Nyquist kept.
    let half = n.div_ceil(2);
    for (k, value) in buffer.iter_mut().enumerate() {
        if k == 0 || (n.is_multiple_of(2) && k == n / 2) {
            continue;
        }
        *value *= if k < half { 2.0 } else { 0.0 };
    }
    planner.plan_fft_inverse(n).process(&mut buffer);
    buffer.iter().map(|c| c.norm() / n as f64).collect()
}

/// Which frames may start a grain of `grain` frames: those whose mean depth over the grain is at
/// least [`MIN_DEPTH`] of that mean's median; none past the last whole grain.
fn eligible(depth: &[f64], grain: usize) -> Vec<bool> {
    let grain = grain.max(1);
    let mut sums = Vec::with_capacity(depth.len() + 1);
    sums.push(0.0);
    for d in depth {
        sums.push(sums.last().copied().unwrap_or(0.0) + d);
    }
    let starts = depth.len().saturating_sub(grain);
    let means: Vec<f64> = (0..starts)
        .map(|n| (sums.get(n + grain).copied().unwrap_or(0.0) - sums.get(n).copied().unwrap_or(0.0)) / grain as f64)
        .collect();
    let threshold = MIN_DEPTH * median(&means);
    (0..depth.len()).map(|n| means.get(n).is_some_and(|m| *m >= threshold)).collect()
}

#[cfg(test)]
#[path = "grain_hold_tests.rs"]
mod tests;
