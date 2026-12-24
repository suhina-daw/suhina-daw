// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bow-hair contact geometry, tilt/engagement scaling and prep/fault hooks.

use crate::profile::hooks::{ContactFault, InstrumentHooks, PrepState};
use crate::profile::{CharacterProfile, InstrumentProfile};

/// Per-sample bow-contact shaping derived from controls and instrument character.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BowContactFrame {
    pub force_scale: f64,
    pub rosin_scale: f64,
    pub noise: f64,
    pub prep_damping: f64,
    pub prep_noise: f64,
    pub buzz: f64,
    pub fault: Option<ContactFault>,
}

/// Computes tilt/engagement/prep scaling for one string contact.
pub fn contact_frame(
    profile: &InstrumentProfile,
    controls: &crate::articulation::Controls,
    string: usize,
    hooks: Option<&dyn InstrumentHooks>,
) -> BowContactFrame {
    let character: CharacterProfile = profile.character;
    let hair_tilt = (controls.hair_tilt.clamp(0.0, 1.0) - 0.5) * 2.0;
    let engagement = (controls.bow_engagement.clamp(0.0, 1.0) - 0.5) * 2.0;
    let prep = controls.string_prep.clamp(0.0, 1.0);
    let hook_prep = hooks.map_or(PrepState::ZERO, |h| h.string_prep(profile, string));
    let prep_total = (prep + hook_prep.damping).clamp(0.0, 4.0);
    let noise = character.hair_tilt_noise * hair_tilt.abs() + character.engagement_noise * (-engagement).max(0.0);
    let force_scale = (1.0 + character.hair_tilt_force_gain * hair_tilt)
        * (1.0 + character.engagement_force_gain * engagement)
        * performance_force_scale(profile, hooks)
        * hooks.map_or(1.0, |h| h.bow_hair_scale(profile));
    let rosin_scale =
        (1.0 + character.hair_tilt_rosin_gain * hair_tilt) * (1.0 + character.engagement_rosin_gain * engagement);
    BowContactFrame {
        force_scale,
        rosin_scale,
        noise,
        prep_damping: prep_total,
        prep_noise: hook_prep.noise,
        buzz: hook_prep.buzz,
        fault: hooks.and_then(|h| h.contact_fault(profile, string)),
    }
}

fn performance_force_scale(profile: &InstrumentProfile, hooks: Option<&dyn InstrumentHooks>) -> f64 {
    let base = profile.performance.bow_force_scale;
    hooks.map_or(base, |h| base * h.bow_force_scale(profile))
}
