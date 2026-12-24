// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Split digital waveguide for one string: bridge <-> bow <-> nut, with horizontal and vertical
//! transverse polarizations plus a faster, heavily damped torsional loop.
//!
//! Each transverse polarization has four preallocated fractional delay lines: bow-to-bridge and
//! bridge-to-bow, bow-to-nut and nut-to-bow. A round trip bow -> bridge -> bow or bow -> nut ->
//! bow is `beta * N` or `(1 - beta) * N` frames respectively, with `N = sample_rate / f0`; the
//! two segments sum to one period. The bow contact is a force injection point: an injected force
//! `F` adds `F / (2 Z)` to the outgoing wave in both directions, and the contact sees the sum of
//! the two incoming waves. Finite bow width is approximated by averaging the incident velocity
//! over a small number of fractional-delay taps around the bow point.
//!
//! A per-string one-pole loss filter (plus a gain below one) sits on the bridge-return path,
//! giving frequency-dependent damping while leaving the bridge junction itself passive. The
//! torsional loop uses a single [`ThiranDelay`] round trip at `torsion_speed_ratio` times the
//! transverse wave speed, heavily damped and coupled to the bow only through the dynamic part
//! of the friction force.

use crate::violin::config::{
    BETA_MAX, BETA_MIN, MAX_BOW_TAPS, NUM_STRINGS, ViolinConfig, finite_clamp, flush, one_pole_coeff, sanitize_wave,
};
use crate::violin::fractional_delay::{DelayParameter, DelayRead, FractionalDelay, ThiranDelay};

/// Horizontal transverse polarization (bow motion).
pub const H: usize = 0;
/// Vertical transverse polarization (normal to the bow hair).
pub const V: usize = 1;

/// Samples per sample for the string delay smoothers; the engine also smooths controls.
const DELAY_SMOOTHING_SECONDS: f32 = 0.0008;
const DELAY_MAX_SLEW: f32 = 0.5;
const DELAY_CROSSFADE_JUMP: f32 = 4.0;
const DELAY_CROSSFADE_SAMPLES: u32 = 32;
const MIN_HALF_PERIOD: f32 = 4.0;

/// Incident waves at the bow for one sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BowWaveState {
    /// Transverse waves arriving from the bridge side, `[horizontal, vertical]`.
    pub from_bridge: [f32; 2],
    /// Transverse waves arriving from the nut side, `[horizontal, vertical]`.
    pub from_nut: [f32; 2],
    /// Width-averaged free surface velocity `incoming_bridge + incoming_nut` per polarization.
    pub free_velocity: [f32; 2],
    /// Torsional wave arriving back at the bow.
    pub torsion_incident: f32,
}

/// Forces injected at the bow junction for one sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BowForces {
    /// Horizontal friction force, newtons.
    pub horizontal: f32,
    /// Vertical normal/contact force (dynamic component), newtons.
    pub vertical: f32,
    /// Torsional drive from dynamic friction.
    pub torsion: f32,
}

impl BowForces {
    /// No injected force (a freely transmitting bow point).
    pub const ZERO: Self = Self { horizontal: 0.0, vertical: 0.0, torsion: 0.0 };
}

/// The waves read from all three junctions of a string at the start of a sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StringProbe {
    /// Waves arriving at the bridge `[horizontal, vertical]`.
    pub bridge_incident: [f32; 2],
    /// Waves arriving at the nut/fingerboard stop `[horizontal, vertical]`.
    pub nut_incident: [f32; 2],
    /// Waves arriving at the bow and the free contact velocities.
    pub bow: BowWaveState,
}

impl StringProbe {
    /// Silent probe used to initialize arrays without `Default` on the engine.
    pub const SILENT: Self = Self {
        bridge_incident: [0.0; 2],
        nut_incident: [0.0; 2],
        bow: BowWaveState { from_bridge: [0.0; 2], from_nut: [0.0; 2], free_velocity: [0.0; 2], torsion_incident: 0.0 },
    };
}

#[derive(Debug, Clone)]
struct PolarizationLines {
    to_bridge: FractionalDelay,
    from_bridge: FractionalDelay,
    to_nut: FractionalDelay,
    from_nut: FractionalDelay,
}

impl PolarizationLines {
    fn new(max_delay: usize) -> Self {
        Self {
            to_bridge: FractionalDelay::new(max_delay),
            from_bridge: FractionalDelay::new(max_delay),
            to_nut: FractionalDelay::new(max_delay),
            from_nut: FractionalDelay::new(max_delay),
        }
    }

    fn reset(&mut self) {
        self.to_bridge.reset();
        self.from_bridge.reset();
        self.to_nut.reset();
        self.from_nut.reset();
    }
}

/// One-pole lowpass and gain for string propagation loss.
#[derive(Debug, Clone)]
struct StringLoss {
    state: f32,
    alpha: f32,
    highpass_state: f32,
    highpass_alpha: f32,
    gain: f32,
}

impl StringLoss {
    fn new(cutoff_hz: f32, sample_rate: f32, gain: f32) -> Self {
        let cutoff = finite_clamp(cutoff_hz, 80.0, 0.45 * sample_rate, 4000.0);
        let tau = 1.0 / (std::f32::consts::TAU * cutoff);
        // Remove DC and sub-fundamental circulating velocity waves; a velocity-wave loop with
        // two fixed-end inversions otherwise has a degenerate DC mode that biases friction.
        let highpass_tau = 1.0 / (std::f32::consts::TAU * 18.0);
        Self {
            state: 0.0,
            alpha: one_pole_coeff(tau, sample_rate),
            highpass_state: 0.0,
            highpass_alpha: one_pole_coeff(highpass_tau, sample_rate),
            gain: finite_clamp(gain, 0.5, 0.99999, 0.999),
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let x = sanitize_wave(input);
        self.highpass_state = flush(self.highpass_state + self.highpass_alpha * (x - self.highpass_state));
        let high = x - self.highpass_state;
        self.state = flush(self.state + self.alpha * (high - self.state));
        sanitize_wave(self.gain * self.state)
    }

    fn reset(&mut self) {
        self.state = 0.0;
        self.highpass_state = 0.0;
    }
}

/// One bowed string's waveguide and cached per-sample reads.
#[derive(Debug, Clone)]
pub struct StringWaveguide {
    sample_rate: f32,
    open_pitch_hz: f32,
    min_length_ratio: f32,
    half_scale: f32,
    impedance_h: f32,
    impedance_v: f32,
    torsion_speed_ratio: f32,
    torsion_loop_gain: f32,
    torsion_read_coupling: f32,
    torsion_injection_scale: f32,
    torsion_lowpass_alpha: f32,
    torsion_lowpass: f32,
    lines: [PolarizationLines; 2],
    torsion_line: ThiranDelay,
    delay_bridge: DelayParameter,
    delay_nut: DelayParameter,
    delay_torsion: DelayParameter,
    loss_h: StringLoss,
    loss_v: StringLoss,
    tap_count: usize,
    tap_weights: [f32; MAX_BOW_TAPS],
    half_span_fraction: f32,
    // Per-sample cached state between begin_sample and finish_bow.
    read_bridge: DelayRead,
    read_nut: DelayRead,
    incident_from_bridge: [f32; 2],
    incident_from_nut: [f32; 2],
    torsion_incident: f32,
    activity_energy: f32,
}

impl StringWaveguide {
    /// Builds the delay lines and loss filters for one string.
    pub fn new(
        sample_rate: f32,
        string_index: usize,
        open_pitch_hz: f32,
        impedance_h: f32,
        config: &ViolinConfig,
    ) -> Self {
        let rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let open = finite_clamp(open_pitch_hz, 20.0, 4000.0, 440.0);
        let z_h = finite_clamp(impedance_h, 0.02, 20.0, 0.3);
        let vertical_ratio = finite_clamp(config.vertical_impedance_ratio, 0.2, 2.0, 0.85);
        let z_v = (z_h * vertical_ratio).max(0.02);
        let torsion_ratio = finite_clamp(config.torsion_speed_ratio, 3.0, 5.0, 4.0);
        let torsion_z = (z_h * finite_clamp(config.torsion_impedance_ratio, 0.5, 10.0, 4.5)).max(0.02);
        let torsion_injection_scale =
            finite_clamp(config.torsion_friction_coupling, 0.0, 1.0, 0.18) / (2.0 * torsion_z);
        let min_length_ratio = (8.0 * open / rate).clamp(0.15, 1.0);
        let half_scale = rate / (2.0 * open);
        let width_fraction = (finite_clamp(config.bow_width_m, 0.0, 0.05, 0.009)
            / finite_clamp(config.string_length_m, 0.05, 1.5, 0.33))
        .clamp(0.0, 0.2);
        let half_span_fraction = 0.5 * width_fraction;
        let max_tap_frames = half_span_fraction * 2.0 * half_scale + 4.0;
        let line_frames = (half_scale + max_tap_frames + 16.0).ceil().clamp(16.0, 1_000_000.0) as usize;
        let max_half = half_scale.max(MIN_HALF_PERIOD);
        let initial_half = max_half;
        let initial_beta = 0.12f32;
        let initial_bridge = (initial_beta * initial_half).clamp(1.0, initial_half - 1.0);
        let initial_nut = (initial_half - initial_bridge).clamp(1.0, initial_half - 1.0);
        let max_torsion = ((2.0 * max_half) / torsion_ratio).max(1.5) + 8.0;
        let initial_torsion = ((2.0 * initial_half) / torsion_ratio).clamp(1.5, max_torsion);
        let damping_hz = config.string_damping_hz + string_index as f32 * config.string_damping_hz_spread;
        let low_together = [
            StringLoss::new(damping_hz, rate, config.string_damping_gain),
            StringLoss::new(damping_hz * 1.05, rate, config.string_damping_gain),
        ];
        let [loss_h, loss_v] = low_together;
        let tap_count = config.bow_width_taps.clamp(1, MAX_BOW_TAPS);
        let mut tap_weights = [0.0f32; MAX_BOW_TAPS];
        let mut weight_sum = 0.0f32;
        for tap in 0..tap_count {
            let weight = ((tap + 1).min(tap_count - tap)) as f32;
            if let Some(slot) = tap_weights.get_mut(tap) {
                *slot = weight;
                weight_sum += weight;
            }
        }
        if weight_sum > 0.0 {
            for weight in tap_weights.iter_mut().take(tap_count) {
                *weight /= weight_sum;
            }
        }
        let absurd = DelayRead { delay: 1.0, old_delay: 1.0, blend: 1.0 };
        Self {
            sample_rate: rate,
            open_pitch_hz: open,
            min_length_ratio,
            half_scale,
            impedance_h: z_h,
            impedance_v: z_v,
            torsion_speed_ratio: torsion_ratio,
            torsion_loop_gain: finite_clamp(config.torsion_loop_gain, 0.0, 0.9, 0.45),
            torsion_read_coupling: finite_clamp(config.torsion_read_coupling, 0.0, 1.0, 0.08),
            torsion_injection_scale,
            torsion_lowpass_alpha: one_pole_coeff(
                1.0 / (std::f32::consts::TAU * finite_clamp(config.torsion_lowpass_hz, 100.0, 0.45 * rate, 1800.0)),
                rate,
            ),
            torsion_lowpass: 0.0,
            lines: [PolarizationLines::new(line_frames), PolarizationLines::new(line_frames)],
            torsion_line: ThiranDelay::new(max_torsion.ceil() as usize),
            delay_bridge: DelayParameter::new(
                initial_bridge,
                1.0,
                max_half,
                DELAY_SMOOTHING_SECONDS,
                DELAY_MAX_SLEW,
                DELAY_CROSSFADE_JUMP,
                DELAY_CROSSFADE_SAMPLES,
                rate,
            ),
            delay_nut: DelayParameter::new(
                initial_nut,
                1.0,
                max_half,
                DELAY_SMOOTHING_SECONDS,
                DELAY_MAX_SLEW,
                DELAY_CROSSFADE_JUMP,
                DELAY_CROSSFADE_SAMPLES,
                rate,
            ),
            delay_torsion: DelayParameter::new(
                initial_torsion,
                1.5,
                max_torsion,
                DELAY_SMOOTHING_SECONDS,
                DELAY_MAX_SLEW,
                DELAY_CROSSFADE_JUMP,
                DELAY_CROSSFADE_SAMPLES,
                rate,
            ),
            loss_h,
            loss_v,
            tap_count,
            tap_weights,
            half_span_fraction,
            read_bridge: absurd,
            read_nut: absurd,
            incident_from_bridge: [0.0; 2],
            incident_from_nut: [0.0; 2],
            torsion_incident: 0.0,
            activity_energy: 0.0,
        }
    }

    /// Clears all delay lines, loss filters and torsional state.
    pub fn reset(&mut self) {
        for lines in &mut self.lines {
            lines.reset();
        }
        self.torsion_line.reset();
        self.loss_h.reset();
        self.loss_v.reset();
        let half = self.half_scale.max(MIN_HALF_PERIOD);
        let bridge = (0.12f32 * half).clamp(1.0, half - 1.0);
        self.delay_bridge.reset(bridge);
        self.delay_nut.reset((half - bridge).clamp(1.0, half - 1.0));
        let torsion = ((2.0 * half) / self.torsion_speed_ratio).clamp(1.5, 1_000_000.0);
        self.delay_torsion.reset(torsion);
        self.torsion_lowpass = 0.0;
        self.incident_from_bridge = [0.0; 2];
        self.incident_from_nut = [0.0; 2];
        self.torsion_incident = 0.0;
        self.activity_energy = 0.0;
    }

    /// Reads this string's incident waves at bow, bridge and nut for one sample.
    ///
    /// `length_ratio` is the stopped string length relative to the open string (`1` = open),
    /// `beta` is the bridge-to-bow fraction (`BETA_MIN..=BETA_MAX`) and `width_scale` scales the
    /// finite bow-width tap span (about 0.3 narrow to 1.7 wide). All arguments are sanitized.
    pub fn begin_sample(
        &mut self,
        length_ratio: f32,
        beta: f32,
        width_scale: f32,
        extra_loop_delay: f32,
    ) -> StringProbe {
        let ratio = finite_clamp(length_ratio, self.min_length_ratio, 1.0, 1.0);
        let beta = finite_clamp(beta, BETA_MIN, BETA_MAX, 0.12);
        let width_scale = finite_clamp(width_scale, 0.1, 2.5, 1.0);
        let raw_half = (self.half_scale * ratio).max(MIN_HALF_PERIOD);
        // Loss and fingerboard one-pole filters add group delay inside the loop; shorten the
        // free delay segments by half of that per side so the sounding pitch stays in tune.
        let filter_delay = finite_clamp(extra_loop_delay, 0.0, 8.0, 0.0);
        let half = (raw_half - 0.5 * filter_delay).max(2.0);
        let target_bridge = (beta * half).clamp(1.0, (half - 1.0).max(1.0));
        let target_nut = (half - target_bridge).clamp(1.0, (half - 1.0).max(1.0));
        self.delay_bridge.set_target(target_bridge);
        self.delay_nut.set_target(target_nut);
        let read_bridge = self.delay_bridge.update();
        let read_nut = self.delay_nut.update();
        self.read_bridge = read_bridge;
        self.read_nut = read_nut;

        let bridge_incident =
            [read_bridge.read_from(&self.lines[H].to_bridge), read_bridge.read_from(&self.lines[V].to_bridge)];
        let nut_incident = [read_nut.read_from(&self.lines[H].to_nut), read_nut.read_from(&self.lines[V].to_nut)];
        let from_bridge_h = read_bridge.read_from(&self.lines[H].from_bridge);
        let from_bridge_v = read_bridge.read_from(&self.lines[V].from_bridge);
        let from_nut_h = read_nut.read_from(&self.lines[H].from_nut);
        let from_nut_v = read_nut.read_from(&self.lines[V].from_nut);

        let spacing = if self.tap_count > 1 { 2.0 / (self.tap_count - 1) as f32 } else { 0.0 };
        let span_frames = self.half_span_fraction * width_scale * half;
        let mut free_h = 0.0f32;
        let mut free_v = 0.0f32;
        for tap in 0..self.tap_count {
            let weight = self.tap_weights.get(tap).copied().unwrap_or(0.0);
            let position = if self.tap_count > 1 { -1.0 + spacing * tap as f32 } else { 0.0 };
            let offset = position.clamp(-1.5, 1.5) * span_frames;
            let (a_h, a_v, b_h, b_v) = if offset.abs() <= 1.0e-6 {
                (from_bridge_h, from_bridge_v, from_nut_h, from_nut_v)
            } else {
                let tap_bridge = read_bridge.with_offset(offset);
                let tap_nut = read_nut.with_offset(-offset);
                (
                    tap_bridge.read_from(&self.lines[H].from_bridge),
                    tap_bridge.read_from(&self.lines[V].from_bridge),
                    tap_nut.read_from(&self.lines[H].from_nut),
                    tap_nut.read_from(&self.lines[V].from_nut),
                )
            };
            free_h += weight * (a_h + b_h);
            free_v += weight * (a_v + b_v);
        }

        let torsion_target = ((2.0 * half) / self.torsion_speed_ratio).max(1.5);
        self.delay_torsion.set_target(torsion_target);
        let read_torsion = self.delay_torsion.update();
        let torsion_incident = self.torsion_line.read(read_torsion.delay);

        self.incident_from_bridge = [from_bridge_h, from_bridge_v];
        self.incident_from_nut = [from_nut_h, from_nut_v];
        self.torsion_incident = torsion_incident;
        let energy = from_bridge_h * from_bridge_h
            + from_bridge_v * from_bridge_v
            + from_nut_h * from_nut_h
            + from_nut_v * from_nut_v
            + bridge_incident[0] * bridge_incident[0]
            + bridge_incident[1] * bridge_incident[1]
            + nut_incident[0] * nut_incident[0]
            + nut_incident[1] * nut_incident[1]
            + torsion_incident * torsion_incident;
        self.activity_energy = if energy.is_finite() { energy } else { 0.0 };

        StringProbe {
            bridge_incident,
            nut_incident,
            bow: BowWaveState {
                from_bridge: [from_bridge_h, from_bridge_v],
                from_nut: [from_nut_h, from_nut_v],
                free_velocity: [flush(free_h), flush(free_v)],
                torsion_incident,
            },
        }
    }

    /// Pushes the bridge junction's outgoing waves into the bridge-to-bow paths, applying
    /// frequency-dependent string loss.
    pub fn push_bridge(&mut self, outgoing: [f32; 2]) {
        let h = self.loss_h.process(outgoing[0]);
        let v = self.loss_v.process(outgoing[1]);
        self.lines[H].from_bridge.push(h);
        self.lines[V].from_bridge.push(v);
    }

    /// Pushes the fingerboard's reflected waves into the nut-to-bow paths.
    pub fn push_nut(&mut self, reflected: [f32; 2]) {
        self.lines[H].from_nut.push(reflected[0]);
        self.lines[V].from_nut.push(reflected[1]);
    }

    /// Injects this sample's bow forces and pushes the outgoing transverse and torsional waves.
    pub fn finish_bow(&mut self, forces: BowForces) {
        let f_h = finite_clamp(forces.horizontal, -100.0, 100.0, 0.0);
        let f_v = finite_clamp(forces.vertical, -100.0, 100.0, 0.0);
        let injection_h = finite_clamp(f_h / (2.0 * self.impedance_h), -32.0, 32.0, 0.0);
        let injection_v = finite_clamp(f_v / (2.0 * self.impedance_v), -32.0, 32.0, 0.0);
        // At the bow point, incoming waves transmit straight through and the force injects equally
        // toward bridge and nut: out_to_bridge = incoming_nut + F/(2Z),
        // out_to_nut = incoming_bridge + F/(2Z).
        let to_bridge_h = sanitize_wave(self.incident_from_nut[H] + injection_h);
        let to_bridge_v = sanitize_wave(self.incident_from_nut[V] + injection_v);
        let to_nut_h = sanitize_wave(self.incident_from_bridge[H] + injection_h);
        let to_nut_v = sanitize_wave(self.incident_from_bridge[V] + injection_v);
        self.lines[H].to_bridge.push(to_bridge_h);
        self.lines[V].to_bridge.push(to_bridge_v);
        self.lines[H].to_nut.push(to_nut_h);
        self.lines[V].to_nut.push(to_nut_v);

        let x = self.torsion_incident;
        self.torsion_lowpass = flush(self.torsion_lowpass + self.torsion_lowpass_alpha * (x - self.torsion_lowpass));
        let torsion_injection = finite_clamp(forces.torsion * self.torsion_injection_scale, -32.0, 32.0, 0.0);
        let torsion_out = sanitize_wave(self.torsion_loop_gain * self.torsion_lowpass + torsion_injection);
        self.torsion_line.push(torsion_out);
    }

    /// Horizontal characteristic wave impedance, N*s/m.
    pub fn impedance_h(&self) -> f32 {
        self.impedance_h
    }

    /// Vertical characteristic wave impedance, N*s/m.
    pub fn impedance_v(&self) -> f32 {
        self.impedance_v
    }

    /// Coupling from the torsional incident wave into the bow contact velocity.
    pub fn torsion_read_coupling(&self) -> f32 {
        self.torsion_read_coupling
    }

    /// Low-frequency group delay of the bridge-return loss filter in frames.
    pub fn loss_group_delay(&self) -> f32 {
        let alpha = self.loss_h.alpha;
        if alpha > 1.0e-4 { (1.0 - alpha) / alpha } else { 0.0 }
    }

    /// Smallest stopped-length ratio allowed for this string at this sample rate.
    pub fn min_length_ratio(&self) -> f32 {
        self.min_length_ratio
    }

    /// Open-string frequency used to compute the delay lengths.
    pub fn open_pitch_hz(&self) -> f32 {
        self.open_pitch_hz
    }

    /// Current incident-wave energy proxy (sum of squared incident waves at the junctions).
    pub fn activity_energy(&self) -> f32 {
        self.activity_energy
    }

    /// Sample rate used for delay tuning and loss filters.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Total stored delay-line energy for the two transverse polarizations (diagnostic; not
    /// called on the audio thread).
    pub fn stored_energy(&self) -> f32 {
        let mut total = 0.0f32;
        for lines in &self.lines {
            total += lines.to_bridge.stored_energy()
                + lines.from_bridge.stored_energy()
                + lines.to_nut.stored_energy()
                + lines.from_nut.stored_energy();
        }
        total
    }
}

/// Number of strings this module is sized for (kept local for tests).
pub const STRING_COUNT: usize = NUM_STRINGS;

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ViolinConfig {
        ViolinConfig::default().sanitized()
    }

    fn string(index: usize) -> StringWaveguide {
        let cfg = config();
        StringWaveguide::new(48_000.0, index, cfg.open_string_hz[index], cfg.wave_impedance_h[index], &cfg)
    }

    #[test]
    fn open_string_round_trip_length_sets_the_pitch() {
        let s = string(2); // A4 = 440 Hz at 48 kHz: N = 109.09 frames, half = 54.55.
        assert!((s.min_length_ratio() - 0.15).abs() < 1e-6);
        assert!((s.half_scale - 48_000.0 / (2.0 * 440.0)).abs() < 1e-3);
        // A4 one-way bridge segment at beta 0.12 should be 0.12 * half.
        let beta = 0.12f32;
        let half = s.half_scale;
        let mut probe = s.clone();
        let _ = probe.begin_sample(1.0, beta, 1.0, 0.0);
        assert!(probe.read_bridge.delay.is_finite() && probe.read_bridge.delay > 1.0);
        assert!((probe.read_bridge.delay + probe.read_nut.delay - half).abs() < 0.5);
        assert!(probe.read_bridge.delay < probe.read_nut.delay);
    }

    #[test]
    fn hostile_parameters_and_forces_stay_finite_and_bounded() {
        let mut s = string(0);
        for (ratio, beta, width) in [
            (f32::NAN, f32::NAN, f32::NAN),
            (0.0, -10.0, -10.0),
            (10.0, 10.0, 10.0),
            (0.999, 0.95, 1.7),
            (0.15, 0.05, 0.3),
        ] {
            let probe = s.begin_sample(ratio, beta, width, 0.0);
            assert!(probe.bridge_incident[0].is_finite() && probe.nut_incident[1].is_finite());
            assert!(probe.bow.free_velocity[0].is_finite());
            s.push_bridge([f32::NAN, 1.0e30]);
            s.push_nut([-1.0e30, f32::INFINITY]);
            s.finish_bow(BowForces { horizontal: f32::NAN, vertical: 1.0e30, torsion: -1.0e30 });
            assert!(s.activity_energy().is_finite());
        }
        assert!(s.stored_energy().is_finite());
    }

    #[test]
    fn reset_clears_the_string_and_its_energy() {
        let mut s = string(1);
        for _ in 0..256 {
            let _ = s.begin_sample(0.6, 0.2, 1.0, 0.0);
            s.push_bridge([0.2, -0.1]);
            s.push_nut([-0.3, 0.05]);
            s.finish_bow(BowForces { horizontal: 0.4, vertical: 0.1, torsion: 0.2 });
        }
        assert!(s.stored_energy() > 0.0);
        s.reset();
        assert_eq!(s.stored_energy(), 0.0);
        let probe = s.begin_sample(1.0, 0.12, 1.0, 0.0);
        assert_eq!(probe.bridge_incident, [0.0, 0.0]);
        assert_eq!(probe.nut_incident, [0.0, 0.0]);
        assert_eq!(probe.bow.free_velocity, [0.0, 0.0]);
    }

    #[test]
    fn width_tap_span_and_impedances_are_sane() {
        let cfg = config();
        let s = StringWaveguide::new(48_000.0, 2, 440.0, cfg.wave_impedance_h[2], &cfg);
        assert!(s.impedance_h() > 0.0 && s.impedance_v() > 0.0);
        assert!(s.torsion_read_coupling() >= 0.0 && s.torsion_read_coupling() <= 1.0);
        assert!(s.sample_rate() == 48_000.0);
        assert_eq!(STRING_COUNT, 4);
    }

    #[test]
    fn high_rate_string_allocates_and_reads_cleanly() {
        let cfg = config();
        let mut s = StringWaveguide::new(96_000.0, 3, cfg.open_string_hz[3], cfg.wave_impedance_h[3], &cfg);
        for n in 0..2000 {
            let beta = 0.06 + 0.8 * (n as f32 / 2000.0);
            let ratio = 1.0 - 0.6 * (n as f32 / 2000.0);
            let _ = s.begin_sample(ratio, beta, 1.0, 0.0);
            s.push_bridge([0.01, 0.0]);
            s.push_nut([-0.01, 0.0]);
            s.finish_bow(BowForces { horizontal: 0.02, vertical: 0.001, torsion: 0.0 });
        }
        assert!(s.activity_energy().is_finite() && s.stored_energy().is_finite());
    }
}
