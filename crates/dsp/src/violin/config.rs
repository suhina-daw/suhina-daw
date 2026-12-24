// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Configuration, control types and numerical helpers for the bowed-string engine.
//!
//! Every parameter is a plain `f32` or fixed-size array, so a [`ControlFrame`] can be built on
//! the stack and passed to [`crate::violin::ViolinEngine::process_block`] without allocating.
//! [`ViolinConfig`] is sanitized once in [`crate::violin::ViolinEngine::with_config`]; the
//! per-sample code only reads finite, clamped values.

/// Number of strings: G3, D4, A4, E5.
pub const NUM_STRINGS: usize = 4;

/// Recommended host block size in frames for planning offline/real-time call buffers.
pub const DEFAULT_BLOCK_SIZE: usize = 256;

/// Equal-tempered open-string pitches at A4 = 440 Hz: G3, D4, A4, E5.
pub const OPEN_STRING_HZ: [f32; NUM_STRINGS] = [195.9977, 293.6648, 440.0, 659.2551];

/// Maximum number of finite-width bow contact taps.
pub const MAX_BOW_TAPS: usize = 5;

/// Lowest allowed bow position (bridge-to-nut ratio).
pub const BETA_MIN: f32 = 0.05;
/// Highest allowed bow position (bridge-to-nut ratio).
pub const BETA_MAX: f32 = 0.95;
/// Largest accepted normal bow force, newtons.
pub const MAX_BOW_FORCE: f32 = 8.0;
/// Largest accepted bow speed, metres per second.
pub const MAX_BOW_VELOCITY: f32 = 5.0;
/// Tiny signals are flushed to zero before they become subnormal.
pub const SAMPLE_FLOOR: f32 = 1e-20;
/// Internal travelling-wave ceiling (m/s); prevents overflow under hostile input.
pub const WAVE_CEILING: f32 = 64.0;

/// One string's controls in a [`ControlFrame`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StringControl {
    /// Desired sounding fundamental in hertz. Values at or below the open pitch play open.
    pub pitch_hz: f32,
    /// Left-hand stopping pressure, 0 (open/light) to 1 (firm stop).
    pub finger_pressure: f32,
    /// Whether the bow is in contact with this string.
    pub bow_active: bool,
}

impl StringControl {
    /// An open string at `pitch_hz`, not bowed.
    pub const fn open(pitch_hz: f32) -> Self {
        Self { pitch_hz, finger_pressure: 0.0, bow_active: false }
    }
}

impl Default for StringControl {
    fn default() -> Self {
        Self::open(440.0)
    }
}

/// Per-sample (or per-block) performance controls.
///
/// The engine smooths every control internally with one-pole filters, so a host may update a
/// frame at control rate or every sample without clicks or zipper noise. Non-finite fields are
/// replaced with safe defaults and out-of-range values are clamped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlFrame {
    /// One entry per string, in G3, D4, A4, E5 order.
    pub strings: [StringControl; NUM_STRINGS],
    /// Signed bow speed along the hair, metres per second (positive = down-bow).
    pub bow_velocity: f32,
    /// Downward normal bow force (drive to the hair spring-damper), newtons.
    pub bow_force: f32,
    /// Bow contact point as a fraction of the open string length from the bridge
    /// (`0.05..=0.95`; small is sul ponticello, large is sul tasto).
    pub bow_position_beta: f32,
    /// Hair tilt / ribbon width, 0 (narrow edge) to 1 (wide flat ribbon), 0.5 neutral.
    pub bow_tilt_or_width: f32,
    /// Blend of the high-frequency body impulse-response stage, 0 to 1.
    pub body_ir_mix: f32,
}

impl Default for ControlFrame {
    fn default() -> Self {
        let mut strings = [StringControl::default(); NUM_STRINGS];
        for (slot, pitch) in strings.iter_mut().zip(OPEN_STRING_HZ) {
            *slot = StringControl::open(pitch);
        }
        Self {
            strings,
            bow_velocity: 0.0,
            bow_force: 0.0,
            bow_position_beta: 0.12,
            bow_tilt_or_width: 0.5,
            body_ir_mix: 0.25,
        }
    }
}

/// One low-frequency body mode (A0, corpus/body resonance, B1-, B1+, B2-).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyModeSpec {
    /// Modal frequency in hertz.
    pub frequency_hz: f32,
    /// Quality factor (decay rate).
    pub q: f32,
    /// Relative modal coupling gain.
    pub gain: f32,
}

/// Number of modes in the low-frequency body modal bank.
pub const BODY_MODE_COUNT: usize = 5;

/// Default violin body modes, all below 1.2 kHz.
pub const DEFAULT_BODY_MODES: [BodyModeSpec; BODY_MODE_COUNT] = [
    BodyModeSpec { frequency_hz: 269.8, q: 12.4, gain: 1.60 }, // A0
    BodyModeSpec { frequency_hz: 423.5, q: 12.2, gain: 1.00 }, // corpus / bridge / rib
    BodyModeSpec { frequency_hz: 527.0, q: 14.7, gain: 1.40 }, // B1-
    BodyModeSpec { frequency_hz: 783.2, q: 10.5, gain: 1.00 }, // B1+
    BodyModeSpec { frequency_hz: 910.3, q: 18.3, gain: 0.80 }, // B2-
];

/// Complete physical and smoothing configuration for the engine.
///
/// The defaults describe a violin with open G3/D4/A4/E5 strings; every field is sanitized in
/// [`ViolinConfig::sanitized`] before use. The struct is deliberately plain data so a host can
/// construct or serialize it off the audio thread.
#[derive(Debug, Clone, PartialEq)]
pub struct ViolinConfig {
    pub open_string_hz: [f32; NUM_STRINGS],
    pub wave_impedance_h: [f32; NUM_STRINGS],
    pub vertical_impedance_ratio: f32,
    pub string_length_m: f32,
    pub bow_width_m: f32,
    pub bow_width_taps: usize,
    pub torsion_speed_ratio: f32,
    pub torsion_loop_gain: f32,
    pub torsion_lowpass_hz: f32,
    pub torsion_friction_coupling: f32,
    pub torsion_read_coupling: f32,
    pub torsion_impedance_ratio: f32,
    pub string_damping_gain: f32,
    pub string_damping_hz: f32,
    pub string_damping_hz_spread: f32,
    pub bow_hair_mass_kg: f32,
    pub bow_hair_stiffness: f32,
    pub bow_hair_damping: f32,
    pub friction_jump_gain: f32,
    pub friction_v_offset: f32,
    pub friction_power: f32,
    pub friction_static_boost: f32,
    pub thermal_heating: f32,
    pub thermal_cooling: f32,
    pub thermal_softening: f32,
    pub bridge_impedance_h: f32,
    pub bridge_impedance_v: f32,
    pub bridge_cross_impedance: f32,
    pub bridge_horizontal_to_body: f32,
    pub bridge_vertical_to_body: f32,
    pub bridge_hill_hz: f32,
    pub bridge_hill_q: f32,
    pub bridge_hill_gain: f32,
    pub body_modes: [BodyModeSpec; BODY_MODE_COUNT],
    pub wolf_hz: f32,
    pub wolf_q: f32,
    pub wolf_gain: f32,
    pub wolf_feedback: f32,
    pub bow_vertical_normal_coupling: f32,
    pub bow_vertical_friction_coupling: f32,
    pub output_gain: f32,
    pub output_limit: f32,
    pub pitch_smoothing_seconds: f32,
    pub finger_pressure_smoothing_seconds: f32,
    pub bow_activity_smoothing_seconds: f32,
    pub bow_velocity_smoothing_seconds: f32,
    pub bow_force_smoothing_seconds: f32,
    pub beta_smoothing_seconds: f32,
    pub tilt_smoothing_seconds: f32,
    pub body_ir_mix_smoothing_seconds: f32,
}

impl Default for ViolinConfig {
    fn default() -> Self {
        Self {
            open_string_hz: OPEN_STRING_HZ,
            // Calibrated like `devices/violin/profiles/violin.json` (sqrt(T * mu) per string).
            wave_impedance_h: [0.3178, 0.2490, 0.2001, 0.1795],
            vertical_impedance_ratio: 0.85,
            string_length_m: 0.33,
            bow_width_m: 0.009,
            bow_width_taps: 3,
            torsion_speed_ratio: 5.0,
            torsion_loop_gain: 0.45,
            torsion_lowpass_hz: 1800.0,
            torsion_friction_coupling: 0.18,
            torsion_read_coupling: 0.08,
            torsion_impedance_ratio: 4.5,
            string_damping_gain: 0.9995,
            string_damping_hz: 3500.0,
            string_damping_hz_spread: 1000.0,
            bow_hair_mass_kg: 0.0025,
            bow_hair_stiffness: 420.0,
            bow_hair_damping: 0.65,
            // Rosin curve constants from the existing violin profile's thermal friction law.
            friction_jump_gain: 0.5,
            friction_v_offset: 0.27,
            friction_power: -0.4,
            friction_static_boost: 1.12,
            thermal_heating: 12.0,
            thermal_cooling: 1.6,
            thermal_softening: 0.38,
            bridge_impedance_h: 320.0,
            bridge_impedance_v: 270.0,
            bridge_cross_impedance: 18.0,
            bridge_horizontal_to_body: 1.0,
            bridge_vertical_to_body: 0.35,
            bridge_hill_hz: 2400.0,
            bridge_hill_q: 1.8,
            bridge_hill_gain: 0.55,
            body_modes: DEFAULT_BODY_MODES,
            wolf_hz: 486.0,
            wolf_q: 28.0,
            wolf_gain: 0.9,
            wolf_feedback: 0.12,
            bow_vertical_normal_coupling: 0.18,
            bow_vertical_friction_coupling: 0.06,
            output_gain: 2.5,
            output_limit: 2.0,
            pitch_smoothing_seconds: 0.004,
            finger_pressure_smoothing_seconds: 0.006,
            bow_activity_smoothing_seconds: 0.003,
            bow_velocity_smoothing_seconds: 0.004,
            bow_force_smoothing_seconds: 0.002,
            beta_smoothing_seconds: 0.010,
            tilt_smoothing_seconds: 0.015,
            body_ir_mix_smoothing_seconds: 0.015,
        }
    }
}

impl ViolinConfig {
    /// Returns a copy with every field finite and inside its safe range.
    pub fn sanitized(&self) -> Self {
        let default = Self::default();
        let mut open = [440.0f32; NUM_STRINGS];
        let mut impedance = [0.35f32; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            let pitch = self.open_string_hz.get(index).copied().unwrap_or(default.open_string_hz[index]);
            let fallback_pitch = default.open_string_hz.get(index).copied().unwrap_or(440.0);
            open[index] = finite_clamp(pitch, 20.0, 4000.0, fallback_pitch);
            let z = self.wave_impedance_h.get(index).copied().unwrap_or(default.wave_impedance_h[index]);
            let fallback_z = default.wave_impedance_h.get(index).copied().unwrap_or(0.35);
            impedance[index] = finite_clamp(z, 0.02, 20.0, fallback_z);
        }
        let mut modes = DEFAULT_BODY_MODES;
        for index in 0..BODY_MODE_COUNT {
            let spec = self.body_modes.get(index).copied().unwrap_or(DEFAULT_BODY_MODES[index]);
            let fallback = DEFAULT_BODY_MODES.get(index).copied().unwrap_or(BodyModeSpec {
                frequency_hz: 300.0,
                q: 10.0,
                gain: 1.0,
            });
            modes[index] = BodyModeSpec {
                frequency_hz: finite_clamp(spec.frequency_hz, 40.0, 1500.0, fallback.frequency_hz),
                q: finite_clamp(spec.q, 1.0, 200.0, fallback.q),
                gain: finite_clamp(spec.gain, 0.0, 10.0, fallback.gain),
            };
        }
        let bridge_h = finite_clamp(self.bridge_impedance_h, 0.5, 10_000.0, default.bridge_impedance_h);
        let bridge_v = finite_clamp(self.bridge_impedance_v, 0.5, 10_000.0, default.bridge_impedance_v);
        let max_cross = 0.7 * (bridge_h * bridge_v).sqrt();
        Self {
            open_string_hz: open,
            wave_impedance_h: impedance,
            vertical_impedance_ratio: finite_clamp(
                self.vertical_impedance_ratio,
                0.2,
                2.0,
                default.vertical_impedance_ratio,
            ),
            string_length_m: finite_clamp(self.string_length_m, 0.05, 1.5, default.string_length_m),
            bow_width_m: finite_clamp(self.bow_width_m, 0.0, 0.05, default.bow_width_m),
            bow_width_taps: self.bow_width_taps.clamp(1, MAX_BOW_TAPS),
            torsion_speed_ratio: finite_clamp(self.torsion_speed_ratio, 3.0, 5.0, default.torsion_speed_ratio),
            torsion_loop_gain: finite_clamp(self.torsion_loop_gain, 0.0, 0.9, default.torsion_loop_gain),
            torsion_lowpass_hz: finite_clamp(self.torsion_lowpass_hz, 50.0, 12_000.0, default.torsion_lowpass_hz),
            torsion_friction_coupling: finite_clamp(
                self.torsion_friction_coupling,
                0.0,
                1.0,
                default.torsion_friction_coupling,
            ),
            torsion_read_coupling: finite_clamp(self.torsion_read_coupling, 0.0, 1.0, default.torsion_read_coupling),
            torsion_impedance_ratio: finite_clamp(
                self.torsion_impedance_ratio,
                0.5,
                10.0,
                default.torsion_impedance_ratio,
            ),
            string_damping_gain: finite_clamp(self.string_damping_gain, 0.5, 0.99999, default.string_damping_gain),
            string_damping_hz: finite_clamp(self.string_damping_hz, 200.0, 16_000.0, default.string_damping_hz),
            string_damping_hz_spread: finite_clamp(
                self.string_damping_hz_spread,
                -2000.0,
                4000.0,
                default.string_damping_hz_spread,
            ),
            bow_hair_mass_kg: finite_clamp(self.bow_hair_mass_kg, 1.0e-5, 1.0, default.bow_hair_mass_kg),
            bow_hair_stiffness: finite_clamp(self.bow_hair_stiffness, 10.0, 100_000.0, default.bow_hair_stiffness),
            bow_hair_damping: finite_clamp(self.bow_hair_damping, 1.0e-4, 1000.0, default.bow_hair_damping),
            friction_jump_gain: finite_clamp(self.friction_jump_gain, 0.05, 2.0, default.friction_jump_gain),
            friction_v_offset: finite_clamp(self.friction_v_offset, 0.02, 2.0, default.friction_v_offset),
            friction_power: finite_clamp(self.friction_power, -1.5, 0.5, default.friction_power),
            friction_static_boost: finite_clamp(self.friction_static_boost, 1.0, 1.6, default.friction_static_boost),
            thermal_heating: finite_clamp(self.thermal_heating, 0.0, 1000.0, default.thermal_heating),
            thermal_cooling: finite_clamp(self.thermal_cooling, 0.01, 250.0, default.thermal_cooling),
            thermal_softening: finite_clamp(self.thermal_softening, 0.0, 0.9, default.thermal_softening),
            bridge_impedance_h: bridge_h,
            bridge_impedance_v: bridge_v,
            bridge_cross_impedance: finite_clamp(
                self.bridge_cross_impedance,
                -max_cross,
                max_cross,
                default.bridge_cross_impedance.clamp(-max_cross, max_cross),
            ),
            bridge_horizontal_to_body: finite_clamp(
                self.bridge_horizontal_to_body,
                0.0,
                4.0,
                default.bridge_horizontal_to_body,
            ),
            bridge_vertical_to_body: finite_clamp(
                self.bridge_vertical_to_body,
                0.0,
                4.0,
                default.bridge_vertical_to_body,
            ),
            bridge_hill_hz: finite_clamp(self.bridge_hill_hz, 100.0, 8000.0, default.bridge_hill_hz),
            bridge_hill_q: finite_clamp(self.bridge_hill_q, 0.2, 50.0, default.bridge_hill_q),
            bridge_hill_gain: finite_clamp(self.bridge_hill_gain, 0.0, 4.0, default.bridge_hill_gain),
            body_modes: modes,
            wolf_hz: finite_clamp(self.wolf_hz, 50.0, 1500.0, default.wolf_hz),
            wolf_q: finite_clamp(self.wolf_q, 1.0, 150.0, default.wolf_q),
            wolf_gain: finite_clamp(self.wolf_gain, 0.0, 5.0, default.wolf_gain),
            wolf_feedback: finite_clamp(self.wolf_feedback, 0.0, 0.8, default.wolf_feedback),
            bow_vertical_normal_coupling: finite_clamp(
                self.bow_vertical_normal_coupling,
                0.0,
                2.0,
                default.bow_vertical_normal_coupling,
            ),
            bow_vertical_friction_coupling: finite_clamp(
                self.bow_vertical_friction_coupling,
                0.0,
                1.0,
                default.bow_vertical_friction_coupling,
            ),
            output_gain: finite_clamp(self.output_gain, 0.0, 20.0, default.output_gain),
            output_limit: finite_clamp(self.output_limit, 0.05, 16.0, default.output_limit),
            pitch_smoothing_seconds: finite_clamp(
                self.pitch_smoothing_seconds,
                0.0001,
                1.0,
                default.pitch_smoothing_seconds,
            ),
            finger_pressure_smoothing_seconds: finite_clamp(
                self.finger_pressure_smoothing_seconds,
                0.0001,
                1.0,
                default.finger_pressure_smoothing_seconds,
            ),
            bow_activity_smoothing_seconds: finite_clamp(
                self.bow_activity_smoothing_seconds,
                0.0001,
                1.0,
                default.bow_activity_smoothing_seconds,
            ),
            bow_velocity_smoothing_seconds: finite_clamp(
                self.bow_velocity_smoothing_seconds,
                0.0001,
                1.0,
                default.bow_velocity_smoothing_seconds,
            ),
            bow_force_smoothing_seconds: finite_clamp(
                self.bow_force_smoothing_seconds,
                0.0001,
                1.0,
                default.bow_force_smoothing_seconds,
            ),
            beta_smoothing_seconds: finite_clamp(
                self.beta_smoothing_seconds,
                0.0001,
                1.0,
                default.beta_smoothing_seconds,
            ),
            tilt_smoothing_seconds: finite_clamp(
                self.tilt_smoothing_seconds,
                0.0001,
                1.0,
                default.tilt_smoothing_seconds,
            ),
            body_ir_mix_smoothing_seconds: finite_clamp(
                self.body_ir_mix_smoothing_seconds,
                0.0001,
                1.0,
                default.body_ir_mix_smoothing_seconds,
            ),
        }
    }
}

/// `value` limited to `min..=max`, with NaN or non-finite values replaced by `fallback`.
#[inline]
pub fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() { value.clamp(min, max) } else { fallback.clamp(min, max) }
}

/// Flushes tiny and non-finite values to zero and clamps huge values to a safe ceiling.
#[inline]
pub fn sanitize_wave(value: f32) -> f32 {
    if value.is_finite() && value.abs() >= SAMPLE_FLOOR { value.clamp(-WAVE_CEILING, WAVE_CEILING) } else { 0.0 }
}

/// Clears subnormal states without changing useful values.
#[inline]
pub fn flush(value: f32) -> f32 {
    if value.is_finite() && value.abs() >= SAMPLE_FLOOR { value.clamp(-WAVE_CEILING, WAVE_CEILING) } else { 0.0 }
}

/// One-pole smoothing coefficient for time constant `tau` (seconds) at `sample_rate`.
#[inline]
pub fn one_pole_coeff(tau: f32, sample_rate: f32) -> f32 {
    let rate = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
    let tau = if tau.is_finite() && tau > 0.0 { tau } else { 0.001 };
    let x = 1.0 / (tau * rate);
    if x >= 40.0 {
        1.0
    } else if x > 0.0 {
        1.0 - (-x).exp()
    } else {
        1.0
    }
}

/// Smooth saturation with unity gain near zero and a hard ceiling at `limit`.
#[inline]
pub fn soft_limit(value: f32, limit: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let limit = if limit.is_finite() && limit > 1.0e-3 { limit } else { 1.0 };
    let magnitude = value.abs();
    let knee = 0.5 * limit;
    if magnitude <= knee {
        value
    } else {
        let t = (magnitude - knee) / (limit - knee);
        let shaped = knee + (limit - knee) * (t / (1.0 + t));
        value.signum() * shaped
    }
}

/// Smooth Hermite step between two edges.
#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if !x.is_finite() || edge1 == edge0 {
        return if x.is_finite() && x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
