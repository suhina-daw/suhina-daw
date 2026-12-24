// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Instrument extension hooks for behaviour that is not practical to serialize.
//!
//! Ordinary viola/cello/bass differences live in [`crate::profile::PerformanceProfile`] and the
//! rest of [`crate::profile::InstrumentProfile`]. [`InstrumentHooks`] is available for hosts or
//! experimental instruments that need extra register/damping shaping, wolf clamping, bow-force
//! scaling, string prep or fault injection without instrument-name branches in the solver.

use crate::profile::InstrumentProfile;

/// Additional string-preparation damping/noise/buzz, summed with the host's String Prep control.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PrepState {
    pub damping: f64,
    pub noise: f64,
    pub buzz: f64,
}

impl PrepState {
    pub const ZERO: Self = Self { damping: 0.0, noise: 0.0, buzz: 0.0 };
}

/// Optional deterministic contact fault injected by a host or test harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactFault {
    /// Force a slip transient on this sample.
    Slip,
    /// Force a stick transient on this sample.
    Stick,
    /// Drop the bow normal force to zero on this sample.
    DropBow,
    /// Add a brief fingerboard buzz on this sample.
    Buzz,
}

/// Optional per-instrument hooks; the default implementation is neutral.
pub trait InstrumentHooks: Send {
    fn bow_force_scale(&self, _profile: &InstrumentProfile) -> f64 {
        1.0
    }

    /// Multiplier for the resolved bow stroke's force on string `_string`.
    fn stroke_force_scale(&self, _profile: &InstrumentProfile, _string: usize) -> f64 {
        1.0
    }

    fn bow_hair_scale(&self, _profile: &InstrumentProfile) -> f64 {
        1.0
    }

    fn register_gain(&self, _profile: &InstrumentProfile, _frequency_hz: f64) -> f64 {
        1.0
    }

    fn register_damping_scale(&self, _profile: &InstrumentProfile, _frequency_hz: f64) -> f64 {
        1.0
    }

    fn wolf_frequency_hz(&self, _profile: &InstrumentProfile, nominal_hz: f64) -> f64 {
        nominal_hz
    }

    fn string_prep(&self, _profile: &InstrumentProfile, _string: usize) -> PrepState {
        PrepState::ZERO
    }

    fn contact_fault(&self, _profile: &InstrumentProfile, _string: usize) -> Option<ContactFault> {
        None
    }
}

/// Neutral hooks used when a host does not supply custom instrument quirks.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultHooks;

impl InstrumentHooks for DefaultHooks {}
