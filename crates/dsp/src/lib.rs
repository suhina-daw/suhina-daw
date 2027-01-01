// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Signal-processing building blocks for Suhina's built-in effects and instruments (ADR 0004): gain
//! conversions, the pan law, parameter smoothing, attack/release followers, filters, crossovers,
//! LFO waveforms and tempo sync, waveshapers, oversampling, delay lines and allpasses, and a
//! band spectrum for panels, fixed-point FM sine operators and lookup tables, distinct
//! linear ADSR and block-stepped time envelopes, damped modes and a mallet-struck bar, a
//! lookahead peak limiter and a grain cloud.
//!
//! Nothing here depends on the engine, the model or a device: every block is plain state plus a
//! per-sample or per-block `process`, so it can be tested on its own and reused by any device.
//! Constructors and coefficient calculations may run anywhere; every `process`, `next` and
//! `reset` method is real-time safe (no allocation, locking or I/O) and never panics, whatever
//! numbers it is given.
//!
//! In detail: Signal-processing blocks for devices: dB conversions, parameter smoothing,
//! attack/release followers, biquad filters, a DC blocker, Linkwitz-Riley crossovers (24 and 48
//! dB/octave), LFO waveforms (with a smoothly wandering random one) and their tempo sync (rate
//! modes, an LFO clock locked to the song), waveshapers, a 2× oversampler (linear phase) and a
//! low-latency one (IIR half-band), first-order filters and shelves, a state-variable filter with
//! every second-order response, delay lines with linear and cubic interpolation and a Schroeder
//! allpass, a trim delay that moves smoothly while running, a shared lookahead peak limiter and
//! grain cloud, a windowed-sinc polyphase resampler and
//! IR convolution (uniform-partitioned, `fft-convolver`) with its `Ir`, and drum building blocks
//! (a swept sine oscillator, deterministic noise, an inharmonic square bank and decay and burst
//! envelopes). Real-time safe, panic-free on any input.

pub mod analyser;
pub mod band_dynamics;
pub mod bar;
pub mod biquad;
pub mod continuation;
pub mod convolver;
pub mod crossover;
pub mod dc;
pub mod delay;
pub mod drum;
pub mod emphasis;
pub mod envelope;
pub mod first_order;
pub mod fm;
pub mod follower;
pub mod gain;
pub mod grain_cloud;
pub mod grain_hold;
pub mod iir_oversample;
pub mod lfo;
pub mod lookahead;
pub mod measurement;
pub mod modal;
pub mod multimode;
pub mod oscillator;
pub mod oversample;
pub mod pan;
pub mod pitch;
pub mod resampler;
pub mod shape;
pub mod smooth;
pub mod spectral_dynamics;
pub mod svf;
pub mod sync;
pub mod synth_filter;
pub mod trim_delay;

pub use analyser::Analyser;
pub use band_dynamics::BandDynamics;
pub use biquad::{Biquad, Coefficients};
pub use convolver::{Convolver, Ir, MAX_FRAMES as IR_MAX_FRAMES, PARTITION};
pub use crossover::{LinkwitzRiley, Slope};
pub use dc::DcBlocker;
pub use delay::{Allpass, DelayLine};
pub use emphasis::Emphasis;
pub use first_order::{FirstOrder, FirstOrderCoefficients};
pub use follower::AttackRelease;
pub use grain_cloud::GrainCloud;
pub use iir_oversample::{IirOversampler2x, IirOversampler4x};
pub use lookahead::LookaheadLimiter;
pub use multimode::{Circuit, Multimode, MultimodeSettings, Response};
pub use oversample::{Oversampler2x, StereoOversampler2x};
pub use resampler::{HALF_TAPS as RESAMPLER_HALF_TAPS, Resampler};
pub use smooth::{Glide, OnePole, Smoother, time_constant};
pub use spectral_dynamics::SpectralDynamics;
pub use svf::{Svf, SvfCoefficients};
pub use trim_delay::TrimDelay;

/// Highest filter frequency as a fraction of the sample rate; keeps coefficients stable just
/// below Nyquist.
pub(crate) const MAX_FREQUENCY_RATIO: f64 = 0.49;

/// `frequency` limited to what a filter at `sample_rate` can use, with non-finite input mapped
/// to 1 kHz (or the highest usable frequency, if lower).
pub(crate) fn usable_frequency(frequency: f64, sample_rate: f64) -> f64 {
    let top = usable_sample_rate(sample_rate) * MAX_FREQUENCY_RATIO;
    if frequency.is_finite() { frequency.clamp(1.0, top) } else { 1_000.0f64.min(top) }
}

/// `sample_rate`, or 48 kHz when it is non-finite or below 1 kHz.
pub(crate) fn usable_sample_rate(sample_rate: f64) -> f64 {
    if sample_rate.is_finite() && sample_rate >= 1_000.0 { sample_rate } else { 48_000.0 }
}

/// Highest rate filter coefficients are designed for: Suhina's devices run up to 384 kHz, and
/// oversampled stages up to twice that; above 768 kHz f64 cookbook terms like `1 - cos(w0)` lose
/// too much precision. A higher finite rate uses the same 48 kHz fallback as an unusable one.
pub(crate) const MAX_FILTER_SAMPLE_RATE: f64 = 768_000.0;

/// A sample rate a filter formula can still resolve, or 48 kHz when the rate is unusable or
/// above [`MAX_FILTER_SAMPLE_RATE`].
pub(crate) fn filter_sample_rate(sample_rate: f64) -> f64 {
    let rate = usable_sample_rate(sample_rate);
    if rate > MAX_FILTER_SAMPLE_RATE { 48_000.0 } else { rate }
}

/// Filter state below this is set to zero, so a decaying tail never reaches subnormal numbers
/// (which are slow on most CPUs).
pub(crate) const DENORMAL_FLOOR: f64 = 1e-30;

/// Filter state above this (+400 dB) can only come from broken input; it is cleared.
pub(crate) const STATE_CEILING: f64 = 1e20;

/// Filter state made safe to keep: tiny values become zero, and so do NaN, infinities and
/// absurdly large values, so bad input cannot leave a filter producing garbage forever.
#[inline]
pub(crate) fn flush(value: f64) -> f64 {
    if (DENORMAL_FLOOR..STATE_CEILING).contains(&value.abs()) { value } else { 0.0 }
}
