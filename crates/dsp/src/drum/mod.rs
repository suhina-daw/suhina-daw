// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared building blocks for one-shot drum voices: a pitched oscillator with a pitch sweep,
//! deterministic white noise (filter it with [`crate::Svf`](crate::svf::Svf)), an inharmonic
//! square-oscillator bank with optional ring modulation, and exponential decay and burst
//! envelopes.
//!
//! Everything is plain state plus per-sample methods: allocation-free, lock-free and finite for
//! any input. Hostile or non-finite arguments fall back to neutral values.

mod envelope;
mod metal;
mod noise;
mod sweep;

pub use envelope::{BurstEnvelope, DecayEnvelope, MAX_BURSTS, decay_coefficient};
pub use metal::{INHARMONIC_RATIOS, MetalBank, RING_RATIO};
pub use noise::{DEFAULT_SEED, Noise};
pub use sweep::SweepOsc;

/// A sample rate a block can run at: `sample_rate` when it is a positive finite rate up to
/// 384 kHz, 48 kHz otherwise (the same fallback the filters use, so huge hostile rates cannot
/// make envelopes stick or sweeps stall in precision loss).
pub(crate) fn usable_rate(sample_rate: f64) -> f64 {
    crate::filter_sample_rate(sample_rate)
}

/// `value` clamped to `range` when finite, `fallback` otherwise.
pub(crate) fn finite_or(value: f64, range: (f64, f64), fallback: f64) -> f64 {
    if value.is_finite() { value.clamp(range.0, range.1) } else { fallback }
}
