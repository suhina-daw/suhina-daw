// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Top-level real-time bowed-string engine.
//!
//! [`ViolinEngine`] owns all preallocated DSP state. [`ViolinEngine::step`] advances one sample
//! and [`ViolinEngine::process_block`] fills any output slice; both are allocation-free, lock-free
//! and do no I/O. Control values are sanitized and one-pole smoothed every sample before they
//! reach the waveguides, bridge, bow and body.
//!
//! Processing order per sample:
//! 1. read incident waves at bow, nut/fingerboard and bridge from every string's delay lines;
//! 2. scatter at the coupled bridge junction and terminate the nut/fingerboard;
//! 3. integrate the vertical bow-hair spring-damper and solve thermal rosin friction per string;
//! 4. inject bow forces and push outgoing waves back into the string lines;
//! 5. drive the hybrid body resonator and apply output gain, DC blocking and soft limiting.

use crate::violin::bridge_body::{BodyResonator, BridgeJunction, HighFrequencyIrStage};
use crate::violin::config::{
    BETA_MAX, BETA_MIN, ControlFrame, MAX_BOW_FORCE, MAX_BOW_VELOCITY, NUM_STRINGS, ViolinConfig, finite_clamp, flush,
    one_pole_coeff, soft_limit,
};
use crate::violin::fingerboard::FingerboardTermination;
use crate::violin::rosin_bow::RosinBow;
use crate::violin::string_waveguide::{BowForces, StringProbe, StringWaveguide};

#[derive(Debug, Clone, Copy, Default)]
struct SmoothingCoeffs {
    pitch: f32,
    finger_pressure: f32,
    bow_activity: f32,
    bow_velocity: f32,
    bow_force: f32,
    beta: f32,
    tilt: f32,
    body_ir_mix: f32,
}

impl SmoothingCoeffs {
    fn new(sample_rate: f32, config: &ViolinConfig) -> Self {
        Self {
            pitch: one_pole_coeff(config.pitch_smoothing_seconds, sample_rate),
            finger_pressure: one_pole_coeff(config.finger_pressure_smoothing_seconds, sample_rate),
            bow_activity: one_pole_coeff(config.bow_activity_smoothing_seconds, sample_rate),
            bow_velocity: one_pole_coeff(config.bow_velocity_smoothing_seconds, sample_rate),
            bow_force: one_pole_coeff(config.bow_force_smoothing_seconds, sample_rate),
            beta: one_pole_coeff(config.beta_smoothing_seconds, sample_rate),
            tilt: one_pole_coeff(config.tilt_smoothing_seconds, sample_rate),
            body_ir_mix: one_pole_coeff(config.body_ir_mix_smoothing_seconds, sample_rate),
        }
    }
}

/// Real-time physical-modeling bowed-violin engine.
///
/// Holds four waveguide strings, a coupled four-string bridge junction, four fingerboard
/// terminations, a thermal rosin bow with 1-DOF bow-hair dynamics and a hybrid body resonator.
/// Buffers are allocated in [`ViolinEngine::new`] / [`ViolinEngine::with_config`]; the audio
/// methods [`step`](Self::step) and [`process_block`](Self::process_block) never allocate, lock
/// or perform I/O and never panic on hostile control values.
pub struct ViolinEngine {
    sample_rate: f32,
    config: ViolinConfig,
    strings: [StringWaveguide; NUM_STRINGS],
    fingerboards: [FingerboardTermination; NUM_STRINGS],
    bridge: BridgeJunction,
    body: BodyResonator,
    bow: RosinBow,
    coeffs: SmoothingCoeffs,
    // Smoothed controls.
    length_ratio: [f32; NUM_STRINGS],
    finger_pressure: [f32; NUM_STRINGS],
    bow_active: [f32; NUM_STRINGS],
    bow_velocity: f32,
    bow_force: f32,
    beta: f32,
    tilt: f32,
    body_ir_mix: f32,
    primed: bool,
    // DC-free dynamic friction for vertical/torsional excitation.
    friction_lowpass: [f32; NUM_STRINGS],
    friction_lowpass_coeff: f32,
    // Output conditioning.
    dc_state: f32,
    dc_alpha: f32,
    // Diagnostics.
    last_normal_force: f32,
    last_dynamic_normal_force: f32,
    last_bridge_drive: [f32; 2],
    last_friction_force: [f32; NUM_STRINGS],
    last_sticking: [bool; NUM_STRINGS],
}

impl std::fmt::Debug for ViolinEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViolinEngine")
            .field("sample_rate", &self.sample_rate)
            .field("strings", &self.strings.len())
            .field("beta", &self.beta)
            .field("bow_force", &self.bow_force)
            .finish()
    }
}

impl ViolinEngine {
    /// Creates an engine at `sample_rate` with default violin configuration.
    ///
    /// Non-finite or unsupported sample rates fall back to 48 kHz.
    pub fn new(sample_rate: f32) -> Self {
        Self::with_config(sample_rate, ViolinConfig::default())
    }

    /// Creates an engine at `sample_rate` with a sanitized copy of `config`.
    pub fn with_config(sample_rate: f32, config: ViolinConfig) -> Self {
        let rate = if sample_rate.is_finite() && (8_000.0..=384_000.0).contains(&sample_rate) {
            sample_rate
        } else {
            48_000.0
        };
        let config = config.sanitized();
        let open = config.open_string_hz;
        let impedance = config.wave_impedance_h;
        let strings = std::array::from_fn(|index| {
            let pitch = open.get(index).copied().unwrap_or(440.0);
            let z = impedance.get(index).copied().unwrap_or(0.3);
            StringWaveguide::new(rate, index, pitch, z, &config)
        });
        let fingerboards = std::array::from_fn(|index| FingerboardTermination::new(rate, index));
        let bridge = BridgeJunction::new(config.wave_impedance_h, config.vertical_impedance_ratio, &config);
        let body = BodyResonator::new(rate, &config);
        let bow = RosinBow::new(rate, &config);
        let coeffs = SmoothingCoeffs::new(rate, &config);
        let friction_lowpass_coeff = one_pole_coeff(1.0 / (std::f32::consts::TAU * 20.0), rate);
        let dc_alpha = one_pole_coeff(1.0 / (std::f32::consts::TAU * 20.0), rate);
        Self {
            sample_rate: rate,
            config,
            strings,
            fingerboards,
            bridge,
            body,
            bow,
            coeffs,
            length_ratio: [1.0; NUM_STRINGS],
            finger_pressure: [0.0; NUM_STRINGS],
            bow_active: [0.0; NUM_STRINGS],
            bow_velocity: 0.0,
            bow_force: 0.0,
            beta: 0.12,
            tilt: 0.5,
            body_ir_mix: 0.25,
            primed: false,
            friction_lowpass: [0.0; NUM_STRINGS],
            friction_lowpass_coeff,
            dc_state: 0.0,
            dc_alpha,
            last_normal_force: 0.0,
            last_dynamic_normal_force: 0.0,
            last_bridge_drive: [0.0; 2],
            last_friction_force: [0.0; NUM_STRINGS],
            last_sticking: [false; NUM_STRINGS],
        }
    }

    /// Replaces the high-frequency body IR stage. Call off the audio thread.
    pub fn set_high_frequency_ir_stage(&mut self, stage: Box<dyn HighFrequencyIrStage>) {
        self.body.replace_ir_stage(stage);
    }

    /// Sample rate used by the engine.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Sanitized configuration currently in use.
    pub fn config(&self) -> &ViolinConfig {
        &self.config
    }

    /// Clears all physical state, smoothing and diagnostics; configuration is kept.
    pub fn reset(&mut self) {
        for string in &mut self.strings {
            string.reset();
        }
        for fingerboard in &mut self.fingerboards {
            fingerboard.reset();
        }
        self.body.reset();
        self.bow.reset();
        self.length_ratio = [1.0; NUM_STRINGS];
        self.finger_pressure = [0.0; NUM_STRINGS];
        self.bow_active = [0.0; NUM_STRINGS];
        self.bow_velocity = 0.0;
        self.bow_force = 0.0;
        self.beta = 0.12;
        self.tilt = 0.5;
        self.body_ir_mix = 0.25;
        self.primed = false;
        self.friction_lowpass = [0.0; NUM_STRINGS];
        self.dc_state = 0.0;
        self.last_normal_force = 0.0;
        self.last_dynamic_normal_force = 0.0;
        self.last_bridge_drive = [0.0; 2];
        self.last_friction_force = [0.0; NUM_STRINGS];
        self.last_sticking = [false; NUM_STRINGS];
    }

    /// Advances one sample and returns the mono output.
    ///
    /// Real-time safe: no allocation, locking or I/O. All control fields are sanitized; non-finite
    /// values fall back to safe defaults and out-of-range values are clamped.
    pub fn step(&mut self, control: &ControlFrame) -> f32 {
        let mut length_targets = [1.0f32; NUM_STRINGS];
        let mut pressure_targets = [0.0f32; NUM_STRINGS];
        let mut active_targets = [0.0f32; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            let string_control = control.strings.get(index).copied().unwrap_or_default();
            let open = self.strings.get(index).map_or(440.0, |s| s.open_pitch_hz());
            let pitch = if string_control.pitch_hz.is_finite() {
                string_control.pitch_hz.clamp(20.0, self.sample_rate * 0.25)
            } else {
                open
            };
            let min_ratio = self.strings.get(index).map_or(0.15, |s| s.min_length_ratio());
            let ratio = if pitch <= open { 1.0 } else { (open / pitch).clamp(min_ratio, 1.0) };
            length_targets[index] = ratio;
            pressure_targets[index] = finite_clamp(string_control.finger_pressure, 0.0, 1.0, 0.0);
            active_targets[index] = if string_control.bow_active { 1.0 } else { 0.0 };
        }
        let velocity_target = finite_clamp(control.bow_velocity, -MAX_BOW_VELOCITY, MAX_BOW_VELOCITY, 0.0);
        let force_target = finite_clamp(control.bow_force, 0.0, MAX_BOW_FORCE, 0.0);
        let beta_target = finite_clamp(control.bow_position_beta, BETA_MIN, BETA_MAX, 0.12);
        let tilt_target = finite_clamp(control.bow_tilt_or_width, 0.0, 1.0, 0.5);
        let mix_target = finite_clamp(control.body_ir_mix, 0.0, 1.0, 0.0);

        if !self.primed {
            self.length_ratio = length_targets;
            self.finger_pressure = pressure_targets;
            self.bow_active = active_targets;
            self.bow_velocity = velocity_target;
            self.bow_force = force_target;
            self.beta = beta_target;
            self.tilt = tilt_target;
            self.body_ir_mix = mix_target;
            self.primed = true;
        } else {
            for index in 0..NUM_STRINGS {
                self.length_ratio[index] += (length_targets[index] - self.length_ratio[index]) * self.coeffs.pitch;
                self.finger_pressure[index] +=
                    (pressure_targets[index] - self.finger_pressure[index]) * self.coeffs.finger_pressure;
                self.bow_active[index] += (active_targets[index] - self.bow_active[index]) * self.coeffs.bow_activity;
            }
            self.bow_velocity += (velocity_target - self.bow_velocity) * self.coeffs.bow_velocity;
            self.bow_force += (force_target - self.bow_force) * self.coeffs.bow_force;
            self.beta += (beta_target - self.beta) * self.coeffs.beta;
            self.tilt += (tilt_target - self.tilt) * self.coeffs.tilt;
            self.body_ir_mix += (mix_target - self.body_ir_mix) * self.coeffs.body_ir_mix;
        }

        let width_scale = 0.3 + 1.4 * self.tilt.clamp(0.0, 1.0);
        let mut probes = [StringProbe::SILENT; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            let loop_filter_delay = self.strings[index].loss_group_delay()
                + self.fingerboards[index].group_delay(self.finger_pressure[index]);
            probes[index] =
                self.strings[index].begin_sample(self.length_ratio[index], self.beta, width_scale, loop_filter_delay);
        }
        let mut bridge_in = [[0.0f32; 2]; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            bridge_in[index] = probes[index].bridge_incident;
        }
        let bridge_out = self.bridge.process(&bridge_in);

        for index in 0..NUM_STRINGS {
            let reflected = self.fingerboards[index].process(probes[index].nut_incident, self.finger_pressure[index]);
            self.strings[index].push_bridge(bridge_out.outgoing[index]);
            self.strings[index].push_nut(reflected);
        }

        let hair = self.bow.update_hair(self.bow_force);
        self.last_normal_force = hair.normal_force;
        self.last_dynamic_normal_force = hair.dynamic_normal_force;
        let active_sum: f32 = self.bow_active.iter().copied().sum();
        let mut forces = [BowForces::ZERO; NUM_STRINGS];
        for index in 0..NUM_STRINGS {
            let active = self.bow_active[index].clamp(0.0, 1.0);
            let share = if active_sum > 1.0e-5 { active / active_sum } else { 0.0 };
            let normal_i = hair.normal_force * share;
            let bow = &probes[index].bow;
            let torsion_coupling = self.strings[index].torsion_read_coupling();
            let free_h = bow.free_velocity[0] + torsion_coupling * bow.torsion_incident;
            let admittance = 1.0 / (2.0 * self.strings[index].impedance_h()).max(1.0e-4);
            let friction = self.bow.solve_friction(index, normal_i, self.bow_velocity, free_h, admittance, self.tilt);
            let previous = self.friction_lowpass[index];
            self.friction_lowpass[index] = flush(previous + self.friction_lowpass_coeff * (friction.force - previous));
            let friction_dynamic = friction.force - self.friction_lowpass[index];
            let dynamic_share = hair.dynamic_normal_force * share;
            let vertical = (self.config.bow_vertical_normal_coupling * dynamic_share
                + self.config.bow_vertical_friction_coupling * friction_dynamic)
                .clamp(-10.0, 10.0);
            let torsion = friction_dynamic.clamp(-10.0, 10.0);
            forces[index] = BowForces { horizontal: friction.force, vertical, torsion };
            self.last_friction_force[index] = friction.force;
            self.last_sticking[index] = friction.sticking;
        }
        for index in 0..NUM_STRINGS {
            self.strings[index].finish_bow(forces[index]);
        }

        self.last_bridge_drive = [bridge_out.drive_h, bridge_out.drive_v];
        let body_raw = self.body.process(bridge_out.drive_h, bridge_out.drive_v, self.body_ir_mix);
        let mut sample = body_raw * self.config.output_gain;
        if !sample.is_finite() {
            self.reset();
            return 0.0;
        }
        let previous_dc = self.dc_state;
        self.dc_state = flush(previous_dc + self.dc_alpha * (sample - previous_dc));
        if !self.dc_state.is_finite() {
            self.dc_state = 0.0;
            sample = 0.0;
        }
        sample -= self.dc_state;
        let limited = soft_limit(sample, self.config.output_limit);
        if limited.is_finite() {
            limited
        } else {
            self.reset();
            0.0
        }
    }

    /// Fills `output` with one sample per entry using the same control frame.
    ///
    /// Real-time safe; the slice may have any length (including zero) and never allocates.
    pub fn process_block(&mut self, output: &mut [f32], control: &ControlFrame) {
        for slot in output.iter_mut() {
            *slot = self.step(control);
        }
    }

    /// Smallest stopped-length ratio allowed for a string (diagnostic).
    pub fn min_length_ratio(&self, index: usize) -> f32 {
        self.strings.get(index).map_or(0.15, |s| s.min_length_ratio())
    }

    /// Current incident-wave energy proxy for a string (diagnostic).
    pub fn string_energy(&self, index: usize) -> f32 {
        self.strings.get(index).map_or(0.0, |s| s.activity_energy())
    }

    /// Total stored delay-line energy for a string (diagnostic; scans the lines).
    pub fn string_stored_energy(&self, index: usize) -> f32 {
        self.strings.get(index).map_or(0.0, |s| s.stored_energy())
    }

    /// Last normal force produced by the bow-hair model, newtons.
    pub fn bow_normal_force(&self) -> f32 {
        self.last_normal_force
    }

    /// Last dynamic (high-passed) bow-hair normal force, newtons.
    pub fn bow_dynamic_normal_force(&self) -> f32 {
        self.last_dynamic_normal_force
    }

    /// Last bridge force delivered to the body, `[horizontal, vertical]` in newtons (diagnostic).
    pub fn bridge_drive(&self) -> [f32; 2] {
        self.last_bridge_drive
    }

    /// Last friction force on a string, newtons.
    pub fn friction_force(&self, index: usize) -> f32 {
        self.last_friction_force.get(index).copied().unwrap_or(0.0)
    }

    /// Whether the last friction solve on a string was sticking.
    pub fn is_sticking(&self, index: usize) -> bool {
        self.last_sticking.get(index).copied().unwrap_or(false)
    }

    /// Current thermal state of a string's rosin contact, 0..1.
    pub fn contact_heat(&self, index: usize) -> f32 {
        self.bow.contact_heat(index)
    }

    /// Current vertical hair compression in meters (negative is air gap).
    pub fn hair_displacement(&self) -> f32 {
        self.bow.hair_displacement()
    }

    /// Current vertical hair velocity, m/s.
    pub fn hair_velocity(&self) -> f32 {
        self.bow.hair_velocity()
    }
}
