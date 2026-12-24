// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Continuous left-hand contact model: stopped, harmonic, muted/buzz, glide and feathering.
//!
//! The physical solver uses two shunt pads separated by `pad_width_m` on each string. This
//! module supplies the pad scattering, the contact-state snapshot and the continuous pad
//! target calculations parameterized by the instrument profile's scale length, string spacing
//! and pad data.

use crate::profile::{FingerboardSpec, InstrumentProfile, MAX_STRINGS};

/// Continuous left-hand contact state for one string.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FingerContactState {
    pub pressure: f64,
    pub pad_impedance: f64,
    pub pad_contact: f64,
    pub stopped: bool,
    pub harmonic: bool,
    pub buzz: f64,
    pub glide: f64,
    pub feathering: f64,
}

/// Inputs for one string's contact state for the next control tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FingerTarget {
    pub pressure: f64,
    pub stopped: bool,
    pub harmonic_node: f32,
    pub glide: f64,
    pub feathering: f64,
    pub buzz: f64,
}

/// Preallocated left-hand model shared by every instrument profile.
#[derive(Clone, Debug)]
pub struct FingerboardModel {
    spec: FingerboardSpec,
    scale_length_m: f64,
    pad_impedance_max: f64,
    pressure_exponent: f64,
    pad_smooth_tau: f64,
    string_count: usize,
    contacts: [FingerContactState; MAX_STRINGS],
}

impl FingerboardModel {
    pub fn new(profile: &InstrumentProfile) -> Self {
        let mut model = Self {
            spec: profile.fingerboard.clone(),
            scale_length_m: profile.scale_length_m,
            pad_impedance_max: profile.fingerboard.pad_impedance_max,
            pressure_exponent: profile.fingerboard.pressure_exponent,
            pad_smooth_tau: profile.fingerboard.pad_smooth_tau_s,
            string_count: profile.strings.len().clamp(1, MAX_STRINGS),
            contacts: [FingerContactState::default(); MAX_STRINGS],
        };
        model.prepare(profile);
        model
    }

    pub fn prepare(&mut self, profile: &InstrumentProfile) {
        self.spec = profile.fingerboard.clone();
        self.scale_length_m = profile.scale_length_m;
        self.pad_impedance_max = profile.fingerboard.pad_impedance_max;
        self.pressure_exponent = profile.fingerboard.pressure_exponent;
        self.pad_smooth_tau = profile.fingerboard.pad_smooth_tau_s;
        self.string_count = profile.strings.len().clamp(1, MAX_STRINGS);
        self.contacts = [FingerContactState::default(); MAX_STRINGS];
    }

    pub fn string_count(&self) -> usize {
        self.string_count
    }

    pub fn reset(&mut self) {
        self.contacts = [FingerContactState::default(); MAX_STRINGS];
    }

    pub fn spec(&self) -> &FingerboardSpec {
        &self.spec
    }

    pub fn scale_length_m(&self) -> f64 {
        self.scale_length_m
    }

    /// Pad target impedance for a smoothed pressure and optional harmonic node pressure scale.
    pub fn pad_impedance(&self, pressure: f64, harmonic_node: f32) -> f64 {
        let p = if pressure.is_finite() { pressure.clamp(0.0, 1.0) } else { 0.0 };
        let node = if harmonic_node.is_finite() { f64::from(harmonic_node).clamp(0.0, 1.0) } else { 0.0 };
        self.pad_impedance_max * (p * node).powf(self.pressure_exponent)
    }

    pub fn pad_smooth_tau(&self) -> f64 {
        self.pad_smooth_tau
    }

    /// Updates one string's continuous contact state; returns a snapshot.
    pub fn update_control(
        &mut self,
        string: usize,
        target: &FingerTarget,
        smoothed_pressure: f64,
    ) -> FingerContactState {
        let pressure = if smoothed_pressure.is_finite() { smoothed_pressure.clamp(0.0, 1.0) } else { 0.0 };
        let pad_impedance = self.pad_impedance(pressure, target.harmonic_node);
        let Some(contact) = self.contacts.get_mut(string) else {
            return FingerContactState::default();
        };
        contact.pressure = pressure;
        contact.pad_impedance = pad_impedance;
        contact.stopped = target.stopped;
        contact.harmonic = target.harmonic_node.is_finite() && target.harmonic_node > 0.0;
        contact.buzz = if target.buzz.is_finite() { target.buzz.clamp(0.0, 1.0) } else { 0.0 };
        contact.glide = if target.glide.is_finite() { target.glide.clamp(0.0, 1.0) } else { 0.0 };
        contact.feathering = if target.feathering.is_finite() { target.feathering.clamp(0.0, 1.0) } else { 0.0 };
        *contact
    }

    pub fn contact(&self, string: usize) -> FingerContactState {
        self.contacts.get(string).copied().unwrap_or_default()
    }
}

/// Passive scattering at a shunt pad impedance `r = Z_f / Z`, given `inv = 1 / (2 + r)`:
/// `v = 2 (a + b) / (2 + r)`, outgoing right `v - b`, outgoing left `v - a`.
#[inline]
pub fn scatter_pad_inv(a: f64, b: f64, inv: f64) -> (f64, f64) {
    let v = 2.0 * (a + b) * inv;
    (v - b, v - a)
}
