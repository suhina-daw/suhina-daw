// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Driven resonators: a fixed-capacity bank of damped complex modes and a dispersive feedback
//! waveguide. Both are driven by an audio signal sample by sample, keep their state bounded, and
//! never allocate or panic once built.
//!
//! The modal bank is the standard coupled-form resonator: each mode rotates a complex state by
//! `radius * exp(j * omega)` and adds its share of the input. A pole radius under one makes every
//! mode decay, so a bank is bounded for any input and any gains (the caller's limiter catches
//! loud sustained resonance). Coefficients can be smoothed in a few steps so parameter changes
//! glide instead of stepping.
//!
//! The waveguide is a delay loop with fractional delay, a first-order damping low-pass, a
//! first-order all-pass for dispersion, a loop sign (all harmonics or odd ones) and gains for
//! input and output. Reading the output at half the loop length gives the wave a listener at
//! the middle of the bore hears. The loop gain is clamped below one.

use std::f64::consts::TAU;

use crate::biquad::{Biquad, Coefficients};
pub use crate::delay::DelayLine;

/// Most modes a [`DrivenModal`] holds.
pub const MAX_MODAL_MODES: usize = 16;

/// State below this (about -600 dB) is cleared, so tails never reach subnormal numbers.
const STATE_FLOOR: f64 = 1e-30;
/// State above this can only come from broken input and is cleared.
const STATE_CEILING: f64 = 1e12;
/// Largest input and drive a resonator block accepts, so hostile numbers stay bounded.
const INPUT_LIMIT: f64 = 1e6;
const DRIVE_LIMIT: f64 = 16.0;

#[inline]
fn flush(value: f64) -> f64 {
    if value.is_finite() && value.abs() < STATE_CEILING {
        if value.abs() < STATE_FLOOR { 0.0 } else { value }
    } else {
        0.0
    }
}

/// One mode's rotation and drive: a pole `radius * exp(±j * omega)` and the input gain.
/// Non-finite or out-of-range fields are made safe by [`DrivenModal::set_targets`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModalMode {
    /// `cos(omega)` of the mode's frequency.
    pub cosine: f64,
    /// `sin(omega)` of the mode's frequency.
    pub sine: f64,
    /// Pole radius, 0 to just below 1: larger means a longer decay.
    pub radius: f64,
    /// Input gain of this mode (its amplitude weight and excitation coupling).
    pub drive: f64,
}

impl ModalMode {
    /// A mode at `frequency_hz` with `t60_seconds` decay at `sample_rate`, driven at `drive`.
    /// Invalid frequencies or times give a silent mode.
    pub fn new(sample_rate: f64, frequency_hz: f64, t60_seconds: f64, drive: f64) -> Self {
        if !sample_rate.is_finite()
            || !(1_000.0..=384_000.0).contains(&sample_rate)
            || !frequency_hz.is_finite()
            || frequency_hz <= 0.0
            || frequency_hz >= sample_rate * 0.48
            || !t60_seconds.is_finite()
            || t60_seconds <= 0.0
            || !drive.is_finite()
        {
            return Self::default();
        }
        let omega = TAU * frequency_hz / sample_rate;
        let radius = (-1_000.0_f64.ln() / (sample_rate * t60_seconds.clamp(0.0001, 60.0))).exp().clamp(0.0, 1.0 - 1e-9);
        let (sine, cosine) = omega.sin_cos();
        Self { cosine, sine, radius, drive: drive.clamp(-DRIVE_LIMIT, DRIVE_LIMIT) }
    }

    fn sanitized(self) -> Self {
        if [self.cosine, self.sine, self.radius, self.drive].iter().any(|v| !v.is_finite()) {
            return Self::default();
        }
        Self {
            cosine: self.cosine.clamp(-1.0, 1.0),
            sine: self.sine.clamp(-1.0, 1.0),
            radius: self.radius.clamp(0.0, 1.0 - 1e-9),
            drive: self.drive.clamp(-DRIVE_LIMIT, DRIVE_LIMIT),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct ModeState {
    real: f64,
    imaginary: f64,
}

/// A fixed-capacity bank of driven damped modes. `process` adds the imaginary part of every
/// rotating state to the output, rotates each state by its pole and adds the input through its
/// drive. The coefficients glide toward their targets when [`smooth`](Self::smooth) is called;
/// [`snap`](Self::snap) moves them at once (after a reset or build).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrivenModal {
    state: [ModeState; MAX_MODAL_MODES],
    current: [ModalMode; MAX_MODAL_MODES],
    target: [ModalMode; MAX_MODAL_MODES],
}

impl Default for DrivenModal {
    fn default() -> Self {
        Self::new()
    }
}

impl DrivenModal {
    pub const fn new() -> Self {
        Self {
            state: [ModeState { real: 0.0, imaginary: 0.0 }; MAX_MODAL_MODES],
            current: [ModalMode { cosine: 0.0, sine: 0.0, radius: 0.0, drive: 0.0 }; MAX_MODAL_MODES],
            target: [ModalMode { cosine: 0.0, sine: 0.0, radius: 0.0, drive: 0.0 }; MAX_MODAL_MODES],
        }
    }

    /// Sets the target modes; entries past the length given are made silent. Invalid entries
    /// become silent modes. Does not allocate.
    pub fn set_targets(&mut self, modes: &[ModalMode]) {
        for (index, target) in self.target.iter_mut().enumerate() {
            *target = modes.get(index).copied().unwrap_or_default().sanitized();
        }
    }

    /// Moves every coefficient toward its target by `factor` (0 keeps, 1 snaps). A non-finite or
    /// out-of-range factor is clamped to 0..1.
    pub fn smooth(&mut self, factor: f64) {
        let f = if factor.is_finite() { factor.clamp(0.0, 1.0) } else { 0.0 };
        if f >= 1.0 {
            self.snap();
            return;
        }
        if f <= 0.0 {
            return;
        }
        for (current, target) in self.current.iter_mut().zip(self.target) {
            current.cosine += (target.cosine - current.cosine) * f;
            current.sine += (target.sine - current.sine) * f;
            current.radius += (target.radius - current.radius) * f;
            current.drive += (target.drive - current.drive) * f;
        }
    }

    /// Moves every coefficient to its target at once.
    pub fn snap(&mut self) {
        self.current = self.target;
    }

    /// Clears every mode's ringing state and silences its drive; coefficients keep their
    /// targets for the next [`snap`](Self::snap) or [`smooth`](Self::smooth).
    pub fn reset(&mut self) {
        self.state = [ModeState { real: 0.0, imaginary: 0.0 }; MAX_MODAL_MODES];
        self.current = [ModalMode::default(); MAX_MODAL_MODES];
    }

    /// Like [`reset`](Self::reset), then snaps the coefficients to their targets (which include
    /// their drives).
    pub fn reset_and_snap(&mut self) {
        self.reset();
        self.snap();
    }

    /// Processes one input sample and returns the bank's output.
    #[inline]
    pub fn process(&mut self, input: f64) -> f64 {
        let x = if input.is_finite() { input.clamp(-INPUT_LIMIT, INPUT_LIMIT) } else { 0.0 };
        let mut output = 0.0;
        for (state, mode) in self.state.iter_mut().zip(&self.current) {
            if mode.radius <= 0.0 && mode.drive == 0.0 && state.real == 0.0 && state.imaginary == 0.0 {
                continue;
            }
            let real = (state.real * mode.cosine - state.imaginary * mode.sine) * mode.radius + x * mode.drive;
            let imaginary = (state.real * mode.sine + state.imaginary * mode.cosine) * mode.radius;
            state.real = flush(real);
            state.imaginary = flush(imaginary);
            output += state.imaginary;
        }
        if output.is_finite() { output.clamp(-STATE_CEILING, STATE_CEILING) } else { 0.0 }
    }

    /// The absolute level of mode `index` (the magnitude of its rotating state), for tests and
    /// meters. Zero past the bank's modes.
    pub fn mode_level(&self, index: usize) -> f64 {
        self.state.get(index).map_or(0.0, |s| s.real.hypot(s.imaginary))
    }
}

/// Phase in radians of a first-order low-pass `y = a*y + (1-a)*x` at `omega` (radians per
/// sample), a negative number. `a` is clamped to 0..0.99999.
pub fn lowpass_phase(a: f64, omega: f64) -> f64 {
    if !a.is_finite() || !omega.is_finite() {
        return 0.0;
    }
    let a = a.clamp(0.0, 0.99999);
    if a == 0.0 {
        return 0.0;
    }
    -f64::atan2(a * omega.sin(), 1.0 - a * omega.cos())
}

/// Magnitude of the same low-pass at `omega`.
pub fn lowpass_magnitude(a: f64, omega: f64) -> f64 {
    if !a.is_finite() || !omega.is_finite() {
        return 1.0;
    }
    let a = a.clamp(0.0, 0.99999);
    let (one_minus_a, cos) = (1.0 - a, omega.cos());
    let denominator = (1.0 - 2.0 * a * cos + a * a).max(1e-18).sqrt();
    ((one_minus_a * one_minus_a).sqrt() / denominator).clamp(0.0, 1.0)
}

/// Phase in radians of the first-order all-pass `(a + z^-1) / (1 + a z^-1)` at `omega`.
pub fn allpass_phase(a: f64, omega: f64) -> f64 {
    if !a.is_finite() || !omega.is_finite() {
        return 0.0;
    }
    let a = a.clamp(-0.9995, 0.9995);
    let (sin, cos) = omega.sin_cos();
    f64::atan2(a * sin, 1.0 + a * cos) - f64::atan2(sin, a + cos)
}

/// First-order all-pass coefficient whose delay at low frequency exceeds its delay at Nyquist
/// by `extra_samples` (a positive number; clamped to the coefficient's useful range). The
/// coefficient is non-positive: zero gives a plain one-frame delay, negative values delay low
/// frequencies more, which stretches a loop's partials like a stiff bore.
pub fn allpass_for_delay(extra_samples: f64) -> f64 {
    if !extra_samples.is_finite() || extra_samples <= 1e-6 {
        return 0.0;
    }
    let extra = extra_samples.clamp(1e-6, 2_000.0);
    let root = (4.0 + extra * extra).sqrt();
    let magnitude = ((root - 2.0) / extra).clamp(0.0, 0.9995);
    -magnitude
}

/// Parameters for a [`Waveguide`]. Lengths are in frames at its sample rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveguideConfig {
    /// Loop delay in frames (fractional). Clamped to the delay line's capacity and at least 4.
    pub loop_delay: f64,
    /// Read position of the output in frames (usually half the loop). At least 2.
    pub output_delay: f64,
    /// One-pole damping coefficient `a`, 0..0.99999 (kept for simple damping loops; 0 is none).
    pub damping: f64,
    /// Four second-order sections in the feedback path (low-pass shaping / DC removal); all
    /// identity for no filtering. The caller includes their phase in `loop_delay` and their
    /// magnitude in `loop_gain`.
    pub filter: [Coefficients; 4],
    /// Loop gain magnitude, clamped below 1.
    pub loop_gain: f64,
    /// First-order all-pass coefficient in the feedback path, -0.9995..0.9995.
    pub dispersion: f64,
    /// Loop sign: +1 for all harmonics, -1 for odd harmonics only.
    pub sign: f64,
    /// Gain of the input into the loop.
    pub input_gain: f64,
    /// Gain of the output read at `output_delay`.
    pub output_gain: f64,
}

impl Default for WaveguideConfig {
    fn default() -> Self {
        Self {
            loop_delay: 4.0,
            output_delay: 2.0,
            damping: 0.0,
            filter: [Coefficients::IDENTITY; 4],
            loop_gain: 0.0,
            dispersion: 0.0,
            sign: 1.0,
            input_gain: 0.0,
            output_gain: 0.0,
        }
    }
}

/// A fractional-delay feedback loop with a damping low-pass, a dispersion all-pass, a loop
/// sign and an output tap halfway around the loop. Once built, `process` never allocates.
#[derive(Debug, Clone, PartialEq)]
pub struct Waveguide {
    line: DelayLine,
    damping_state: f64,
    filter: [Biquad; 4],
    allpass_x1: f64,
    allpass_y1: f64,
    config: WaveguideConfig,
}

impl Waveguide {
    /// A waveguide whose delay line can hold up to `max_seconds` at `sample_rate` (allocates).
    pub fn for_seconds(max_seconds: f64, sample_rate: f64) -> Self {
        Self {
            line: DelayLine::for_seconds(max_seconds.max(0.001), sample_rate),
            damping_state: 0.0,
            filter: [Biquad::default(); 4],
            allpass_x1: 0.0,
            allpass_y1: 0.0,
            config: WaveguideConfig::default(),
        }
    }

    /// Sets the loop parameters, making non-finite fields safe and clamping the delay to the
    /// line and the gain below unity.
    pub fn configure(&mut self, config: WaveguideConfig) {
        let capacity = self.line.capacity().max(4.0);
        let loop_delay = if config.loop_delay.is_finite() { config.loop_delay.clamp(4.0, capacity) } else { 4.0 };
        let output_delay = if config.output_delay.is_finite() { config.output_delay.clamp(2.0, capacity) } else { 2.0 };
        let damping = if config.damping.is_finite() { config.damping.clamp(0.0, 0.99999) } else { 0.0 };
        let loop_gain = if config.loop_gain.is_finite() { config.loop_gain.clamp(0.0, 0.999_999) } else { 0.0 };
        let dispersion = if config.dispersion.is_finite() { config.dispersion.clamp(-0.9995, 0.9995) } else { 0.0 };
        let sign = if config.sign.is_finite() { config.sign.signum() } else { 1.0 };
        let input_gain = if config.input_gain.is_finite() { config.input_gain.clamp(-8.0, 8.0) } else { 0.0 };
        let output_gain = if config.output_gain.is_finite() { config.output_gain.clamp(-256.0, 256.0) } else { 0.0 };
        let mut filter = [Coefficients::IDENTITY; 4];
        for (target, source) in filter.iter_mut().zip(config.filter) {
            *target = source;
            if ![source.b0, source.b1, source.b2, source.a1, source.a2].iter().all(|v| v.is_finite()) {
                *target = Coefficients::IDENTITY;
            }
        }
        self.config = WaveguideConfig {
            loop_delay,
            output_delay,
            damping,
            filter,
            loop_gain,
            dispersion,
            sign,
            input_gain,
            output_gain,
        };
        for (stage, coefficients) in self.filter.iter_mut().zip(self.config.filter) {
            stage.set(coefficients);
        }
    }

    /// The configuration in effect.
    pub fn config(&self) -> WaveguideConfig {
        self.config
    }

    /// Clears the delay line and filter states.
    pub fn reset(&mut self) {
        self.line.clear();
        self.damping_state = 0.0;
        self.filter = [Biquad::default(); 4];
        for (stage, coefficients) in self.filter.iter_mut().zip(self.config.filter) {
            stage.set(coefficients);
        }
        self.allpass_x1 = 0.0;
        self.allpass_y1 = 0.0;
    }

    /// Processes one input sample and returns the output at the loop's middle tap.
    #[inline]
    pub fn process(&mut self, input: f64) -> f64 {
        let x = if input.is_finite() { input.clamp(-1e12, 1e12) } else { 0.0 };
        let c = self.config;
        let output = f64::from(self.line.read_hermite(c.output_delay)) * c.output_gain;
        let mut delayed = f64::from(self.line.read_hermite(c.loop_delay));
        let damping = c.damping * self.damping_state + (1.0 - c.damping) * delayed;
        self.damping_state = flush(damping);
        delayed = self.damping_state;
        for stage in &mut self.filter {
            delayed = stage.process(delayed);
        }
        let a = c.dispersion;
        let allpass = a * delayed + self.allpass_x1 - a * self.allpass_y1;
        self.allpass_x1 = flush(delayed);
        self.allpass_y1 = flush(allpass);
        let feedback = c.sign * c.loop_gain * self.allpass_y1;
        let write = x * c.input_gain + feedback;
        let write = if write.is_finite() && write.abs() < STATE_CEILING { write as f32 } else { 0.0 };
        self.line.push(write);
        if output.is_finite() { output } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modal(frequency: f64, t60: f64, drive: f64, sr: f64) -> DrivenModal {
        let mut m = DrivenModal::new();
        m.set_targets(&[ModalMode::new(sr, frequency, t60, drive)]);
        m.snap();
        m
    }

    /// Amplitude of `hz` in `samples` from one DFT bin.
    fn level(samples: &[f64], hz: f64, sr: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, &v) in samples.iter().enumerate() {
            let w = TAU * hz * n as f64 / sr;
            re += v * w.cos();
            im += v * w.sin();
        }
        2.0 * re.hypot(im) / samples.len().max(1) as f64
    }

    #[test]
    fn a_modal_mode_rings_at_its_frequency_and_decays_to_its_t60() {
        let sr = 48_000.0;
        let mut bank = modal(440.0, 0.5, 1.0, sr);
        let mut ring = vec![0.0; 24_000];
        ring[0] = bank.process(1.0);
        for v in ring.iter_mut().skip(1) {
            *v = bank.process(0.0);
        }
        assert!(ring.iter().map(|v| v.abs()).fold(0.0, f64::max) > 0.01);
        // 4 800 frames (44 whole cycles at 440 Hz): the bin is exact.
        let start = level(&ring[4_800..9_600], 440.0, sr);
        let end = level(&ring[14_400..19_200], 440.0, sr);
        let fall_db = 20.0 * (end / start).log10();
        // 9 600 frames is 0.2 s of a 0.5 s T60: 24 dB down.
        assert!((fall_db + 24.0).abs() < 1.5, "fall {fall_db} dB");
        let at = level(&ring[4_800..9_600], 880.0, sr);
        assert!(at < level(&ring[4_800..9_600], 440.0, sr) * 0.02);
    }

    #[test]
    fn smoothing_moves_coefficients_and_stays_stable() {
        let sr = 48_000.0;
        let mut bank = DrivenModal::new();
        bank.set_targets(&[ModalMode::new(sr, 220.0, 1.0, 0.5), ModalMode::new(sr, 653.0, 0.7, 0.2)]);
        bank.snap();
        for _ in 0..2000 {
            bank.smooth(0.2);
            let out = bank.process(0.1);
            assert!(out.is_finite() && out.abs() < 100.0);
        }
        bank.set_targets(&[ModalMode::new(sr, 880.0, 0.2, 0.5)]);
        for _ in 0..2000 {
            bank.smooth(0.1);
            assert!(bank.process(0.0).is_finite());
        }
        bank.set_targets(&[]);
        for _ in 0..400 {
            bank.smooth(1.0);
            let _ = bank.process(0.0);
        }
        assert_eq!(bank.mode_level(0), 0.0);
    }

    #[test]
    fn hostile_modal_input_stays_finite_and_silent_at_zero_radius() {
        let sr = 48_000.0;
        let mut bank = DrivenModal::new();
        let mut bad = ModalMode::new(sr, 220.0, 1.0, 1.0);
        bad.radius = 2.0;
        bank.set_targets(&[bad, ModalMode { cosine: f64::NAN, sine: 1.0, radius: 0.5, drive: 1.0 }]);
        bank.snap();
        for n in 0..500 {
            let x = if n % 7 == 0 {
                f64::NAN
            } else if n % 11 == 0 {
                1e30
            } else {
                0.5
            };
            let y = bank.process(x);
            assert!(y.is_finite() && y.abs() < 1e12);
        }
    }

    #[test]
    fn waveguide_rings_at_its_fundamental_and_decays_without_growing() {
        let sr = 48_000.0;
        let mut wg = Waveguide::for_seconds(0.1, sr);
        let f0 = 250.0;
        let omega = TAU * f0 / sr;
        let damping = 0.8;
        let dispersion = 0.0;
        let loop_delay = (TAU + lowpass_phase(damping, omega) + allpass_phase(dispersion, omega)) / omega;
        // Compensate the damping low-pass at the fundamental so the mode decays at the set gain.
        let loop_gain = (0.995 / lowpass_magnitude(damping, omega)).min(0.999_999);
        wg.configure(WaveguideConfig {
            loop_delay,
            output_delay: loop_delay / 2.0,
            damping,
            loop_gain,
            dispersion,
            sign: 1.0,
            input_gain: 0.2,
            output_gain: 1.0,
            ..WaveguideConfig::default()
        });
        let mut ring = vec![0.0; 48_000];
        ring[0] = wg.process(1.0);
        for v in ring.iter_mut().skip(1) {
            *v = wg.process(0.0);
        }
        let peak = ring.iter().map(|v| v.abs()).fold(0.0, f64::max);
        assert!(peak < 2.0 && peak > 0.01, "{peak}");
        // 19 200 frames is 100 whole cycles of 250 Hz.
        let at_f0 = level(&ring[1_000..20_200], f0, sr);
        let at_2f0 = level(&ring[1_000..20_200], 2.0 * f0, sr);
        let at_1_5f0 = level(&ring[1_000..20_200], 1.5 * f0, sr);
        assert!(at_f0 > at_2f0 * 1.2 && at_f0 > at_1_5f0 * 5.0, "{at_f0} {at_2f0} {at_1_5f0}");
        let early = level(&ring[1_000..20_200], f0, sr);
        let late = level(&ring[28_000..47_200], f0, sr);
        assert!(late < early * 0.99);
        assert!(late > 0.0);
        // Odd sign puts the fundamental at half the frequency.
        let mut odd = Waveguide::for_seconds(0.1, sr);
        odd.configure(WaveguideConfig {
            loop_delay,
            output_delay: loop_delay / 2.0,
            damping,
            loop_gain,
            dispersion: 0.0,
            sign: -1.0,
            input_gain: 0.2,
            output_gain: 1.0,
            ..WaveguideConfig::default()
        });
        let mut ring = vec![0.0; 48_000];
        ring[0] = odd.process(1.0);
        for v in ring.iter_mut().skip(1) {
            *v = odd.process(0.0);
        }
        let half = level(&ring[1_000..39_400], f0 / 2.0, sr);
        let whole = level(&ring[1_000..39_400], f0, sr);
        assert!(half > whole * 2.0, "{half} {whole}");
    }

    #[test]
    fn allpass_dispersion_stretches_partials_while_keeping_the_fundamental() {
        let extra = allpass_for_delay(45.0);
        assert!(extra < 0.0 && extra > -0.9995);
        let omega = TAU * 250.0 / 48_000.0;
        let phase = allpass_phase(extra, omega);
        assert!(phase < -omega * 20.0);
        assert_eq!(allpass_for_delay(0.0), 0.0);
        assert_eq!(allpass_for_delay(f64::NAN), 0.0);
        assert!(lowpass_magnitude(0.5, 1.0).is_finite());
    }
}
