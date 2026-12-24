// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The violin body: a compact bank of exact damped modal resonators driven by the bridge force.
//!
//! Modal frequencies, damping Q and bridge-admittance couplings come from the active
//! [`crate::profile::BodyModelSpec`] (fitted to the CNSM violin dataset, Levaggi, phase 2,
//! measurement 1, CC BY 4.0). The bank is a fixed-size preallocated array; `set_active_modes`
//! selects how many modes the solver runs for the quality choice. Modes sleep below an
//! amplitude floor and wake on note attacks, knocks or significant bridge drive.

use std::f64::consts::TAU;

use crate::profile::{BodyModelSpec, MAX_BODY_MODES};

/// One realized body mode and its state.
#[derive(Debug, Clone, Copy)]
struct Resonator {
    coupling: f64,
    q: f64,
    p: f64,
    m00: f64,
    m01: f64,
    m10: f64,
    m11: f64,
    gq: f64,
    gp: f64,
    awake: bool,
}

impl Resonator {
    fn silent() -> Self {
        Self { coupling: 0.0, q: 0.0, p: 0.0, m00: 1.0, m01: 0.0, m10: 0.0, m11: 1.0, gq: 0.0, gp: 0.0, awake: false }
    }
}

/// State amplitude below which a quiet mode sleeps (far below audibility).
const SLEEP_STATE: f64 = 1e-11;
/// Bridge drive above which sleeping modes wake; hysteresis above the state floor.
const WAKE_DRIVE: f64 = 1e-8;

/// The body's modal state at one sample rate.
#[derive(Debug, Clone)]
pub struct Body {
    modes: [Resonator; MAX_BODY_MODES],
    mode_count: usize,
    active_modes: usize,
    vertical_coupling: f64,
    sample_rate: f64,
    bridge_h: f64,
}

impl Body {
    /// Builds the preallocated modal bank from `profile` for `sample_rate`.
    pub fn new(profile: &BodyModelSpec, sample_rate: f64) -> Self {
        let mut body = Self {
            modes: [Resonator::silent(); MAX_BODY_MODES],
            mode_count: 0,
            active_modes: 0,
            vertical_coupling: 0.0,
            sample_rate,
            bridge_h: 0.0,
        };
        body.prepare(profile, sample_rate);
        body
    }

    /// Rebuilds the coefficients and clears the state for `sample_rate`.
    pub fn prepare(&mut self, profile: &BodyModelSpec, sample_rate: f64) {
        self.sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        self.modes = [Resonator::silent(); MAX_BODY_MODES];
        self.mode_count = profile.modes.len().min(MAX_BODY_MODES);
        self.active_modes = self.mode_count;
        self.vertical_coupling =
            if profile.vertical_coupling.is_finite() { profile.vertical_coupling.clamp(0.0, 4.0) } else { 0.0 };
        let h = 1.0 / self.sample_rate;
        for (resonator, mode) in self.modes.iter_mut().zip(profile.modes.iter()).take(self.mode_count) {
            *resonator = Resonator::silent();
            let coupling = mode.mobility_residue.max(0.0).sqrt();
            if !(mode.frequency_hz > 0.0 && mode.frequency_hz < 0.45 * self.sample_rate)
                || !(mode.q > 0.5 && mode.q.is_finite())
                || !(coupling > 0.0 && coupling.is_finite())
            {
                continue;
            }
            let w0 = TAU * mode.frequency_hz;
            let gamma = w0 / mode.q;
            let lambda = 0.5 * gamma;
            let wd_sq = w0 * w0 - lambda * lambda;
            if wd_sq <= 0.0 {
                continue;
            }
            let wd = wd_sq.sqrt();
            let e = (-lambda * h).exp();
            let (s, c) = (wd * h).sin_cos();
            let m00 = e * (c + lambda / wd * s);
            let m01 = e * (s / wd);
            let m10 = -e * (w0 * w0 / wd * s);
            let m11 = e * (c - lambda / wd * s);
            let gq = coupling / (w0 * w0) * (1.0 - m00);
            let gp = -coupling / (w0 * w0) * m10;
            *resonator = Resonator { coupling, q: 0.0, p: 0.0, m00, m01, m10, m11, gq, gp, awake: false };
        }
        self.vertical_coupling = if self.vertical_coupling.is_finite() { self.vertical_coupling } else { 0.0 };
        self.reset();
    }

    /// Selects how many leading modes run (at least one, at most the prepared count).
    pub fn set_active_modes(&mut self, count: usize) {
        if self.mode_count == 0 {
            self.active_modes = 0;
            self.bridge_h = 0.0;
            return;
        }
        let count = count.clamp(1, self.mode_count);
        if count == self.active_modes {
            return;
        }
        let old = self.active_modes;
        for (index, resonator) in self.modes.iter_mut().enumerate() {
            // Clear states outside the overlap of the old and new sets so switching quality
            // cannot release a stale resonance.
            if index >= count.min(old) {
                resonator.q = 0.0;
                resonator.p = 0.0;
                resonator.awake = false;
            }
        }
        self.active_modes = count;
        self.recompute_bridge();
    }

    /// Vertical bridge coupling used by the string model and output.
    pub fn vertical_coupling(&self) -> f64 {
        self.vertical_coupling
    }

    fn recompute_bridge(&mut self) {
        let mut sum = 0.0;
        for resonator in self.modes.iter().take(self.active_modes) {
            if resonator.awake {
                sum += resonator.coupling * resonator.p;
            }
        }
        self.bridge_h = if sum.is_finite() { sum } else { 0.0 };
    }

    /// Number of prepared modes.
    pub fn mode_count(&self) -> usize {
        self.mode_count
    }

    /// Number of modes allowed by the current quality level.
    pub fn active_modes(&self) -> usize {
        self.active_modes
    }

    /// Number of modes actually running (awake) at this sample.
    pub fn awake_modes(&self) -> usize {
        self.modes.iter().take(self.active_modes).filter(|resonator| resonator.awake).count()
    }

    /// Wakes every mode allowed by the current quality level for a note attack.
    pub fn wake(&mut self) {
        for resonator in self.modes.iter_mut().take(self.active_modes) {
            resonator.awake = true;
        }
    }

    /// Clears all modal state.
    pub fn reset(&mut self) {
        for resonator in &mut self.modes {
            resonator.q = 0.0;
            resonator.p = 0.0;
            resonator.awake = false;
        }
        self.bridge_h = 0.0;
    }

    /// Adds a modal velocity impulse for a body knock, scaled to the active modes' couplings.
    pub fn knock(&mut self, amplitude: f64) {
        if !amplitude.is_finite() || amplitude <= 0.0 {
            return;
        }
        let amplitude = amplitude.clamp(0.0, 4.0);
        for resonator in self.modes.iter_mut().take(self.active_modes) {
            resonator.p = (resonator.p + amplitude * resonator.coupling).clamp(-1e3, 1e3);
            resonator.awake = true;
        }
        self.recompute_bridge();
    }

    /// The bridge velocity `(horizontal, vertical)` from the current modal state, with the body
    /// coupling scaled by `scale` (`0..` finite).
    #[inline]
    pub fn bridge_velocity(&self, scale: f64) -> (f64, f64) {
        let scale = if scale.is_finite() { scale.clamp(0.0, 8.0) } else { 0.0 };
        let horizontal = self.bridge_h * scale;
        let horizontal = if horizontal.is_finite() { horizontal } else { 0.0 };
        (horizontal, horizontal * self.vertical_coupling)
    }

    /// Advances the modal state by one sample under the sum of the horizontal and vertical
    /// bridge forces, with the modal coupling scaled by `scale`.
    #[inline]
    pub fn update(&mut self, force_horizontal: f64, force_vertical: f64, scale: f64) {
        let scale = if scale.is_finite() { scale.clamp(0.0, 8.0) } else { 0.0 };
        let drive = scale * (force_horizontal + self.vertical_coupling * force_vertical);
        if !drive.is_finite() {
            return;
        }
        let wake = drive.abs() > WAKE_DRIVE;
        let mut sum = 0.0;
        for resonator in self.modes.iter_mut().take(self.active_modes) {
            if !resonator.awake {
                if !wake {
                    continue;
                }
                resonator.awake = true;
            }
            let q = resonator.q;
            let p = resonator.p;
            let mut next_q = resonator.m00 * q + resonator.m01 * p + resonator.gq * drive;
            let mut next_p = resonator.m10 * q + resonator.m11 * p + resonator.gp * drive;
            if !next_q.is_finite() {
                next_q = 0.0;
            }
            if !next_p.is_finite() {
                next_p = 0.0;
            }
            let amplitude = resonator.coupling * (next_q.abs() + next_p.abs());
            if amplitude < SLEEP_STATE && !wake {
                resonator.q = 0.0;
                resonator.p = 0.0;
                resonator.awake = false;
                continue;
            }
            resonator.q = next_q;
            resonator.p = next_p;
            sum += resonator.coupling * next_p;
        }
        self.bridge_h = if sum.is_finite() { sum } else { 0.0 };
    }

    /// Sum of modal kinetic energies proxy, for tests and release detection.
    #[allow(dead_code)]
    pub fn energy(&self) -> f64 {
        self.modes.iter().take(self.active_modes).map(|r| r.coupling * r.coupling * (r.p * r.p + r.q * r.q)).sum()
    }

    /// Sample rate the body was prepared for.
    #[allow(dead_code)]
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::presets::violin_profile;

    fn profile() -> BodyModelSpec {
        violin_profile().body
    }

    #[test]
    fn modes_are_ordered_and_within_the_audio_band() {
        let profile = profile();
        let mut last = 0.0;
        for mode in &profile.modes {
            assert!(mode.frequency_hz > last);
            last = mode.frequency_hz;
            assert!(mode.q >= 2.0);
            assert!(mode.mobility_residue > 0.0);
        }
        assert!(last < 0.45 * 48_000.0);
    }

    #[test]
    fn a_modal_impulse_decays_and_stays_finite_at_every_supported_rate() {
        let profile = profile();
        let mut body = Body::new(&profile, 48_000.0);
        body.update(1.0, 0.0, 1.0);
        let first = body.bridge_velocity(1.0).0.abs();
        assert!(first > 0.0);
        for _ in 0..48_000 {
            let (v, _) = body.bridge_velocity(1.0);
            body.update(0.0, 0.0, 1.0);
            assert!(v.is_finite());
        }
        let tail = body.bridge_velocity(1.0).0.abs();
        assert!(tail < first * 1e-2, "tail {tail} first {first}");
        for rate in [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0, 384_000.0] {
            body.prepare(&profile, rate);
            for _ in 0..256 {
                body.update(1.0, 0.5, 1.0);
                let (h, v) = body.bridge_velocity(1.0);
                assert!(h.is_finite() && v.is_finite());
            }
        }
    }

    #[test]
    fn quality_reduces_the_active_modal_bank_and_knock_excites_it() {
        let profile = profile();
        let mut body = Body::new(&profile, 192_000.0);
        assert_eq!(body.active_modes(), 26);
        body.set_active_modes(10);
        assert_eq!(body.active_modes(), 10);
        body.set_active_modes(26);
        assert_eq!(body.active_modes(), 26);
        body.knock(0.5);
        assert_eq!(body.awake_modes(), 26);
        assert!(body.bridge_velocity(1.0).0.abs() > 0.0);
        body.knock(f64::NAN);
    }

    #[test]
    fn modes_sleep_after_decay_and_wake_on_note_or_knock() {
        let profile = profile();
        let mut body = Body::new(&profile, 48_000.0);
        body.wake();
        body.update(1.0, 0.0, 1.0);
        assert!(body.awake_modes() > 0);
        for _ in 0..48_000 * 4 {
            body.update(0.0, 0.0, 1.0);
        }
        assert_eq!(body.awake_modes(), 0, "modes did not sleep after decay");
        body.wake();
        assert_eq!(body.awake_modes(), 26);
        body.update(0.0, 0.0, 1.0);
        assert_eq!(body.awake_modes(), 0, "woken silent modes did not sleep again");
        body.knock(0.5);
        assert!(body.awake_modes() > 0);
        assert!(body.bridge_velocity(1.0).0.abs() > 0.0);
    }
    #[test]
    fn an_empty_body_model_stays_empty() {
        let spec = crate::profile::BodyModelSpec {
            modes: Vec::new(),
            vertical_coupling: 0.0,
            direct_bridge_mix: 0.0,
            output_trim: 1.0,
            knock_gain: 0.0,
            admittance: Vec::new(),
        };
        let mut body = Body::new(&spec, 48_000.0);
        body.set_active_modes(4);
        assert_eq!(body.active_modes(), 0);
        assert_eq!(body.awake_modes(), 0);
        body.update(1.0, 0.0, 1.0);
        assert_eq!(body.bridge_velocity(1.0), (0.0, 0.0));
    }
}
