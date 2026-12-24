// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Four-string coupled bridge junction, low-frequency body modal bank, bridge-hill peak and
//! high-frequency body IR hook.
//!
//! The bridge is a passive algebraic junction. Each string arrives with `[horizontal, vertical]`
//! velocity waves `u_i`; the bridge has a symmetric positive-definite diagonal-plus-cross
//! impedance matrix `Z_b`, and the common bridge velocity `v_b` solves
//! `(Z_b + sum_i Z_i) v_b = sum_i 2 Z_i u_i`. The outgoing wave on each string is `v_b - u_i`,
//! which preserves passivity while scattering energy back into every other string and across
//! polarizations. The force on the bridge is `Z_b v_b`.
//!
//! The body resonator is hybrid:
//! - a fixed bank of low-frequency modes (A0, corpus resonance, B1-, B1+, B2-) below ~1.2 kHz,
//!   driven by the bridge force;
//! - a separate nonlinear wolf mode near 486 Hz with bounded body feedback;
//! - a second-order bridge-hill bandpass around 2.4 kHz;
//! - a zero-latency high-frequency IR stage (`body_ir_mix`) behind the [`HighFrequencyIrStage`]
//!   trait. The default implementation is a small direct finite FIR; a host can replace it with a
//!   zero-latency partitioned FFT convolver by implementing the trait.

use crate::violin::config::{
    BODY_MODE_COUNT, BodyModeSpec, NUM_STRINGS, ViolinConfig, finite_clamp, flush, sanitize_wave,
};

/// Result of one bridge-junction scattering pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeOutput {
    /// Outgoing waves per string, `[string][H, V]`.
    pub outgoing: [[f32; 2]; NUM_STRINGS],
    /// Horizontal bridge force delivered to the body.
    pub drive_h: f32,
    /// Vertical bridge force delivered to the body.
    pub drive_v: f32,
}

impl BridgeOutput {
    /// Silent junction output.
    pub const SILENT: Self = Self { outgoing: [[0.0; 2]; NUM_STRINGS], drive_h: 0.0, drive_v: 0.0 };
}

/// Passive four-string bridge with a 2x2 polarization impedance matrix.
#[derive(Debug, Clone)]
pub struct BridgeJunction {
    impedance_h: [f32; NUM_STRINGS],
    impedance_v: [f32; NUM_STRINGS],
    sum_h: f32,
    sum_v: f32,
    bridge_h: f32,
    bridge_v: f32,
    cross: f32,
    inv_det: f32,
}

impl BridgeJunction {
    /// Builds the junction from per-string horizontal impedances and config bridge parameters.
    pub fn new(impedance_h: [f32; NUM_STRINGS], vertical_ratio: f32, config: &ViolinConfig) -> Self {
        let mut z_h = [0.3f32; NUM_STRINGS];
        let mut z_v = [0.3f32; NUM_STRINGS];
        let ratio = finite_clamp(vertical_ratio, 0.2, 2.0, 0.85);
        let mut sum_h = 0.0f32;
        let mut sum_v = 0.0f32;
        for index in 0..NUM_STRINGS {
            let zh = finite_clamp(impedance_h[index], 0.02, 20.0, 0.3);
            let zv = (zh * ratio).max(0.01);
            z_h[index] = zh;
            z_v[index] = zv;
            sum_h += zh;
            sum_v += zv;
        }
        let bridge_h = finite_clamp(config.bridge_impedance_h, 0.5, 10_000.0, 320.0);
        let bridge_v = finite_clamp(config.bridge_impedance_v, 0.5, 10_000.0, 270.0);
        let max_cross = 0.7 * (bridge_h * bridge_v).sqrt();
        let cross = finite_clamp(config.bridge_cross_impedance, -max_cross, max_cross, 0.0);
        let a = bridge_h + sum_h;
        let d = bridge_v + sum_v;
        let det = a * d - cross * cross;
        let inv_det = if det.is_finite() && det > 1.0e-9 { 1.0 / det } else { 0.0 };
        Self { impedance_h: z_h, impedance_v: z_v, sum_h, sum_v, bridge_h, bridge_v, cross, inv_det }
    }

    /// Scatters incident waves at the bridge and returns outgoing waves and body drive forces.
    pub fn process(&self, incoming: &[[f32; 2]; NUM_STRINGS]) -> BridgeOutput {
        let mut force_h = 0.0f32;
        let mut force_v = 0.0f32;
        let mut u_h = [0.0f32; NUM_STRINGS];
        let mut u_v = [0.0f32; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            let h = sanitize_wave(incoming[index][0]);
            let v = sanitize_wave(incoming[index][1]);
            u_h[index] = h;
            u_v[index] = v;
            force_h += 2.0 * self.impedance_h[index] * h;
            force_v += 2.0 * self.impedance_v[index] * v;
        }
        let a = self.bridge_h + self.sum_h;
        let d = self.bridge_v + self.sum_v;
        let b = self.cross;
        let v_h = (d * force_h - b * force_v) * self.inv_det;
        let v_v = (a * force_v - b * force_h) * self.inv_det;
        let v_h = if v_h.is_finite() { v_h } else { 0.0 };
        let v_v = if v_v.is_finite() { v_v } else { 0.0 };
        let mut outgoing = [[0.0f32; 2]; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            outgoing[index][0] = sanitize_wave(v_h - u_h[index]);
            outgoing[index][1] = sanitize_wave(v_v - u_v[index]);
        }
        let drive_h = sanitize_wave(self.bridge_h * v_h + b * v_v);
        let drive_v = sanitize_wave(b * v_h + self.bridge_v * v_v);
        BridgeOutput { outgoing, drive_h, drive_v }
    }

    /// Sum of horizontal string impedances in N*s/m.
    pub fn total_impedance_h(&self) -> f32 {
        self.sum_h
    }

    /// Sum of vertical string impedances in N*s/m.
    pub fn total_impedance_v(&self) -> f32 {
        self.sum_v
    }
}

/// A second-order resonant bandpass filter (normalized direct form I).
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    /// RBJ constant-0-dB-peak bandpass at `frequency_hz`, quality `q`, times `gain`.
    fn bandpass(sample_rate: f32, frequency_hz: f32, q: f32, gain: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 1000.0 { f64::from(sample_rate) } else { 48_000.0 };
        let f = finite_clamp(frequency_hz, 20.0, 0.45 * sr as f32, 2400.0) as f64;
        let q = finite_clamp(q, 0.2, 50.0, 1.8) as f64;
        let w0 = std::f64::consts::TAU * f / sr;
        let (sin_w, cos_w) = w0.sin_cos();
        let alpha = sin_w / (2.0 * q);
        let a0 = 1.0 + alpha;
        if !a0.is_finite() || a0.abs() < 1.0e-9 {
            return Self::default();
        }
        let g = finite_clamp(gain, 0.0, 20.0, 1.0) as f64;
        Self {
            b0: (alpha / a0 * g) as f32,
            b1: 0.0,
            b2: (-alpha / a0 * g) as f32,
            a1: (-2.0 * cos_w / a0) as f32,
            a2: ((1.0 - alpha) / a0) as f32,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let x = sanitize_wave(input);
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        if !y.is_finite() {
            self.y1 = 0.0;
            self.y2 = 0.0;
            return 0.0;
        }
        self.y2 = self.y1;
        self.y1 = flush(y);
        flush(y)
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// One all-pole modal resonator with peak gain approximately `gain` at its center frequency.
#[derive(Debug, Clone, Copy, Default)]
struct BodyMode {
    p1: f32,
    p2: f32,
    gain: f32,
    y1: f32,
    y2: f32,
}

impl BodyMode {
    fn new(spec: BodyModeSpec, sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 1000.0 { f64::from(sample_rate) } else { 48_000.0 };
        let f = finite_clamp(spec.frequency_hz, 20.0, 0.45 * sr as f32, 300.0) as f64;
        let q = finite_clamp(spec.q, 0.5, 500.0, 12.0) as f64;
        let gain = finite_clamp(spec.gain, 0.0, 20.0, 0.0);
        let w = std::f64::consts::TAU * f / sr;
        let radius = (-std::f64::consts::PI * f / (q * sr)).exp();
        let (sin_w, cos_w) = w.sin_cos();
        let input_gain = f64::from(gain) * 2.0 * (1.0 - radius) * sin_w;
        Self {
            p1: (2.0 * radius * cos_w) as f32,
            p2: -(radius * radius) as f32,
            gain: input_gain as f32,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let x = sanitize_wave(input);
        let y = self.gain * x + self.p1 * self.y1 + self.p2 * self.y2;
        if !y.is_finite() {
            self.y1 = 0.0;
            self.y2 = 0.0;
            return 0.0;
        }
        self.y2 = self.y1;
        self.y1 = flush(y);
        flush(y)
    }

    fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Hook for a zero-latency partitioned high-frequency body IR convolution stage.
///
/// The audio thread calls [`process`](Self::process) once per sample; implementations must not
/// allocate, lock or block, must return a finite sample for any input, and must be zero-latency:
/// the output at frame `n` may depend on the input at frame `n` (no block delay). A host can
/// replace the default direct FIR with a uniform-partitioned FFT convolver whose first partition
/// is evaluated directly, satisfying zero latency.
pub trait HighFrequencyIrStage: Send {
    /// Processes one sample, zero latency.
    fn process(&mut self, input: f32) -> f32;
    /// Clears history and pending tails.
    fn reset(&mut self);
    /// Processing latency in frames; zero for a valid zero-latency stage.
    fn latency_frames(&self) -> usize {
        0
    }
}

/// Default zero-latency, preallocated high-frequency body IR stage (short direct FIR).
#[derive(Debug, Clone)]
pub struct DirectHighFrequencyIr {
    taps: Vec<f32>,
    history: Vec<f32>,
    write: usize,
}

impl DirectHighFrequencyIr {
    /// Builds a deterministic synthetic high-passed early-reflection IR for `sample_rate`.
    pub fn synthetic(sample_rate: f32) -> Self {
        let rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let length = ((rate * 0.0015).round() as usize).clamp(24, 96);
        let mut taps = vec![0.0f32; length];
        let mut state: u32 = 0x51a7_c3d9;
        let mut previous = 0.0f32;
        let mut sum_abs = 0.0f32;
        for (index, slot) in taps.iter_mut().enumerate() {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((state >> 8) as f32 / 16_777_215.0) * 2.0 - 1.0;
            let envelope = (-(index as f32) * 0.085).exp();
            let white = noise * envelope;
            let high_passed = white - 0.85 * previous;
            previous = white;
            *slot = high_passed + if index == 0 { 0.5 } else { 0.0 };
        }
        // Normalize the absolute tap sum so a full-scale input cannot leave the stage hot.
        for tap in &taps {
            sum_abs += tap.abs();
        }
        if sum_abs > 0.0 {
            let scale = 0.55 / sum_abs;
            for tap in &mut taps {
                *tap *= scale;
            }
        }
        Self { history: vec![0.0; length], taps, write: 0 }
    }

    /// Creates a stage with explicit taps (clamped to length 1..=4096 and sanitized).
    pub fn from_taps(taps: &[f32]) -> Self {
        let mut list: Vec<f32> = taps.iter().take(4096).map(|&tap| finite_clamp(tap, -4.0, 4.0, 0.0)).collect();
        if list.is_empty() {
            list.push(0.0);
        }
        let length = list.len();
        Self { history: vec![0.0; length], taps: list, write: 0 }
    }

    /// Number of FIR taps.
    pub fn tap_count(&self) -> usize {
        self.taps.len()
    }
}

impl HighFrequencyIrStage for DirectHighFrequencyIr {
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let len = self.taps.len().min(self.history.len());
        if len == 0 {
            return 0.0;
        }
        let x = sanitize_wave(input);
        let write = self.write.min(len - 1);
        if let Some(slot) = self.history.get_mut(write) {
            *slot = x;
        }
        let mut sum = 0.0f32;
        let mut read = write;
        for tap in self.taps.iter().take(len) {
            let sample = self.history.get(read).copied().unwrap_or(0.0);
            sum += tap * sample;
            read = if read == 0 { len - 1 } else { read - 1 };
        }
        self.write = if write + 1 == len { 0 } else { write + 1 };
        sanitize_wave(sum)
    }

    fn reset(&mut self) {
        self.history.fill(0.0);
        self.write = 0;
    }
}

/// Hybrid body: low-frequency modal bank, wolf feedback, bridge hill and high-frequency IR stage.
pub struct BodyResonator {
    modes: [BodyMode; BODY_MODE_COUNT],
    hill: Biquad,
    hill_gain: f32,
    wolf: BodyMode,
    wolf_gain: f32,
    wolf_feedback: f32,
    wolf_state: f32,
    horizontal_gain: f32,
    vertical_gain: f32,
    hf_stage: Box<dyn HighFrequencyIrStage>,
    sample_rate: f32,
}

impl std::fmt::Debug for BodyResonator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BodyResonator")
            .field("modes", &self.modes.len())
            .field("wolf", &self.wolf)
            .field("sample_rate", &self.sample_rate)
            .finish()
    }
}

impl BodyResonator {
    /// Builds the body bank from sanitized config with the default direct high-frequency IR.
    pub fn new(sample_rate: f32, config: &ViolinConfig) -> Self {
        let rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let mut modes = [BodyMode::default(); BODY_MODE_COUNT];
        for (slot, spec) in modes.iter_mut().zip(config.body_modes.iter()) {
            *slot = BodyMode::new(*spec, rate);
        }
        let hill = Biquad::bandpass(rate, config.bridge_hill_hz, config.bridge_hill_q, 1.0);
        let wolf_spec = BodyModeSpec { frequency_hz: config.wolf_hz, q: config.wolf_q, gain: 1.0 };
        Self {
            modes,
            hill,
            hill_gain: finite_clamp(config.bridge_hill_gain, 0.0, 4.0, 0.55),
            wolf: BodyMode::new(wolf_spec, rate),
            wolf_gain: finite_clamp(config.wolf_gain, 0.0, 5.0, 0.35),
            wolf_feedback: finite_clamp(config.wolf_feedback, 0.0, 0.8, 0.12),
            wolf_state: 0.0,
            horizontal_gain: finite_clamp(config.bridge_horizontal_to_body, 0.0, 4.0, 1.0),
            vertical_gain: finite_clamp(config.bridge_vertical_to_body, 0.0, 4.0, 0.35),
            hf_stage: Box::new(DirectHighFrequencyIr::synthetic(rate)),
            sample_rate: rate,
        }
    }

    /// Replaces the high-frequency IR stage. Call off the audio thread.
    pub fn replace_ir_stage(&mut self, stage: Box<dyn HighFrequencyIrStage>) {
        self.hf_stage = stage;
    }

    /// Clears every resonator, filter and IR history.
    pub fn reset(&mut self) {
        for mode in &mut self.modes {
            mode.reset();
        }
        self.hill.reset();
        self.wolf.reset();
        self.wolf_state = 0.0;
        self.hf_stage.reset();
    }

    /// Processes bridge force for one sample and returns the body output.
    ///
    /// `drive_h` and `drive_v` are the horizontal and vertical bridge forces in newtons; `ir_mix`
    /// is the smoothed high-frequency IR blend in `0..=1`.
    pub fn process(&mut self, drive_h: f32, drive_v: f32, ir_mix: f32) -> f32 {
        let drive_h = finite_clamp(drive_h, -100.0, 100.0, 0.0);
        let drive_v = finite_clamp(drive_v, -100.0, 100.0, 0.0);
        let drive = sanitize_wave(drive_h * self.horizontal_gain + drive_v * self.vertical_gain);
        let hill = self.hill.process(drive) * self.hill_gain;
        let mut modal_sum = 0.0f32;
        for mode in &mut self.modes {
            modal_sum += mode.process(drive);
        }
        // The wolf mode is a nonlinear feedback resonator near B1; the rational saturation
        // bounds the feedback loop under any drive.
        let feedback = self.wolf_feedback * soft_saturation(self.wolf_state);
        let wolf_out = self.wolf.process(sanitize_wave(drive + feedback));
        self.wolf_state = wolf_out;
        let high = self.hf_stage.process(sanitize_wave(drive + 0.5 * hill));
        let mix = finite_clamp(ir_mix, 0.0, 1.0, 0.0);
        let out = modal_sum + hill + self.wolf_gain * wolf_out + mix * high;
        if out.is_finite() {
            sanitize_wave(out)
        } else {
            self.reset();
            0.0
        }
    }

    /// Current wolf-mode output (diagnostic).
    pub fn wolf_output(&self) -> f32 {
        self.wolf_state
    }

    /// Sample rate used to design modes and filters.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

#[inline]
fn soft_saturation(value: f32) -> f32 {
    if value.is_finite() { value / (1.0 + value.abs()) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::violin::config::ViolinConfig;

    fn config() -> ViolinConfig {
        ViolinConfig::default().sanitized()
    }

    #[test]
    fn bridge_scattering_is_passive_and_couples_strings_and_polarizations() {
        let cfg = config();
        let bridge = BridgeJunction::new(cfg.wave_impedance_h, cfg.vertical_impedance_ratio, &cfg);
        // Random-looking deterministic incident waves.
        let mut incoming = [[0.0f32; 2]; NUM_STRINGS];
        for (index, slot) in incoming.iter_mut().enumerate() {
            slot[0] = 0.1 * ((index as f32 * 1.7).sin());
            slot[1] = 0.07 * ((index as f32 * 2.3).cos());
        }
        let input_power: f32 = (0..NUM_STRINGS)
            .map(|i| {
                cfg.wave_impedance_h[i] * incoming[i][0] * incoming[i][0]
                    + cfg.wave_impedance_h[i] * cfg.vertical_impedance_ratio * incoming[i][1] * incoming[i][1]
            })
            .sum();
        let out = bridge.process(&incoming);
        let output_power: f32 = (0..NUM_STRINGS)
            .map(|i| {
                cfg.wave_impedance_h[i] * out.outgoing[i][0] * out.outgoing[i][0]
                    + cfg.wave_impedance_h[i] * cfg.vertical_impedance_ratio * out.outgoing[i][1] * out.outgoing[i][1]
            })
            .sum();
        assert!(output_power <= input_power + 1.0e-6, "output {output_power} > input {input_power}");
        assert!(out.drive_h.is_finite() && out.drive_v.is_finite());

        // Excite only the A string horizontally: all other strings receive some energy and the
        // vertical polarization is excited through the 2x2 bridge scattering.
        let mut single = [[0.0f32; 2]; NUM_STRINGS];
        single[2][0] = 0.5;
        let coupled = bridge.process(&single);
        for index in [0usize, 1, 3] {
            assert!(coupled.outgoing[index][0].abs() > 0.0, "string {index} got no sympathetic wave");
        }
        assert!(coupled.outgoing[2][1].abs() > 0.0, "cross-polarization scattering missing");
        assert!(coupled.outgoing[0][1].abs() > 0.0);
        assert!(bridge.total_impedance_h() > bridge.total_impedance_v() * 0.5);
    }

    #[test]
    fn bridge_hill_has_a_peak_between_two_and_three_khz() {
        let cfg = config();
        let mut hill = Biquad::bandpass(48_000.0, cfg.bridge_hill_hz, cfg.bridge_hill_q, 1.0);
        let mut rms_at = |frequency: f32| -> f32 {
            hill.reset();
            let mut sum = 0.0f32;
            let total = 4096;
            for n in 0..total {
                let t = n as f32 / 48_000.0;
                let x = (std::f32::consts::TAU * frequency * t).sin();
                let y = hill.process(x);
                if n > total / 2 {
                    sum += y * y;
                }
            }
            (sum / (total / 2) as f32).sqrt()
        };
        let low = rms_at(500.0);
        let peak = rms_at(2400.0);
        let high = rms_at(6000.0);
        assert!(peak > low * 3.0, "peak {peak} low {low}");
        assert!(peak > high * 2.0, "peak {peak} high {high}");
        assert!(peak > 0.3 && peak < 1.5, "bandpass peak gain {peak}");
    }

    #[test]
    fn body_modes_ring_at_low_frequencies_and_ir_stage_is_zero_latency() {
        let cfg = config();
        let mut body = BodyResonator::new(48_000.0, &cfg);
        // An impulse gives a quickly starting, finite, bounded response.
        let first = body.process(1.0, 0.0, 0.0);
        assert!(first.is_finite());
        let mut energy = first * first;
        for _ in 0..48_000 {
            let y = body.process(0.0, 0.0, 0.25);
            assert!(y.is_finite() && y.abs() <= 64.0);
            energy += y * y;
        }
        assert!(energy > 1.0e-6 && energy.is_finite());

        let mut ir = DirectHighFrequencyIr::from_taps(&[0.5, -0.25, 0.125]);
        let first = ir.process(1.0);
        assert!((first - 0.5).abs() < 1.0e-6, "zero-latency direct tap {first}");
        assert_eq!(ir.latency_frames(), 0);
        assert_eq!(ir.tap_count(), 3);
        ir.reset();
        assert_eq!(ir.process(1.0), 0.5);
        for _ in 0..1000 {
            let y = body.process(1.0e9, -1.0e9, 2.0);
            assert!(y.is_finite() && y.abs() <= 64.0);
        }
        assert!(body.wolf_output().is_finite());
    }

    #[test]
    fn body_hostile_drive_stays_bounded_and_reset_clears_state() {
        let cfg = config();
        let mut body = BodyResonator::new(96_000.0, &cfg);
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0e30, 1.0e30] {
            for _ in 0..64 {
                let y = body.process(value, value, value);
                assert!(y.is_finite() && y.abs() <= 64.0);
            }
        }
        body.process(0.1, 0.05, 0.5);
        body.reset();
        let y = body.process(0.0, 0.0, 0.0);
        assert_eq!(y, 0.0);
        assert_eq!(body.sample_rate(), 96_000.0);
        let stage = Box::new(DirectHighFrequencyIr::synthetic(48_000.0));
        body.replace_ir_stage(stage);
        assert!(body.process(0.01, 0.0, 0.5).is_finite());
    }
}
