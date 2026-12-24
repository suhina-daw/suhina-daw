// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Nonlinear rosin stick-slip friction and the 1-DOF vertical bow-hair model.
//!
//! The bow hair is a mass-spring-damper pressed toward the string by `bow_force`; its unilateral
//! contact force lifts off cleanly when the compression opens, which gives spiccato/ricochet
//! bounces without any special-case articulation code. At the contact, the rosin friction curve
//! is a lookup table (precomputed in [`RosinBow::new`]) with a negative low-speed slope. Each
//! string has a one-state thermal store: frictional power `F * |v_rel|` heats it and it cools
//! with a first-order loss, softening the dynamic friction coefficient as the rosin warms.
//!
//! The slip branch is solved by fixed-count bisection on relative speed so the negative-slope
//! Stribeck curve cannot make a fixed-point iteration diverge. No method here allocates, locks
//! or performs I/O.

use crate::violin::config::{
    ControlFrame, MAX_BOW_FORCE, MAX_BOW_VELOCITY, NUM_STRINGS, ViolinConfig, finite_clamp, flush, one_pole_coeff,
};

/// Points in the kinetic-friction lookup table.
const CURVE_LUT: usize = 1025;
/// Highest speed represented in the lookup table, m/s.
const CURVE_MAX_SPEED: f32 = 8.0;
/// Fixed bisection steps for the slip branch.
const SLIP_ITERATIONS: usize = 8;
/// Maximum hair compression, meters (unilateral contact opens below zero).
const MAX_HAIR_GAP: f32 = 0.04;
/// Maximum hair velocity, m/s.
const MAX_HAIR_VELOCITY: f32 = 12.0;
/// Maximum contact normal force delivered to the string, newtons.
const MAX_CONTACT_FORCE: f32 = MAX_BOW_FORCE * 1.5;

/// Normal and dynamic hair-contact forces for one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HairOutput {
    /// Clamped unilateral normal force on the string, newtons.
    pub normal_force: f32,
    /// High-passed component of the normal force, for vertical string excitation.
    pub dynamic_normal_force: f32,
}

/// Friction result for one bowed string at one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrictionOutput {
    /// Friction force applied by the bow to the string along the bow direction, newtons.
    pub force: f32,
    /// Signed relative sliding speed (zero while sticking), m/s.
    pub relative_speed: f32,
    /// True while static friction holds the string to the bow velocity.
    pub sticking: bool,
    /// Effective normal force at this contact, newtons.
    pub normal_force: f32,
}

impl FrictionOutput {
    /// Silent, released contact.
    pub const ZERO: Self = Self { force: 0.0, relative_speed: 0.0, sticking: false, normal_force: 0.0 };
}

#[derive(Debug, Clone, Copy, Default)]
struct RosinContact {
    heat: f32,
    last_force: f32,
    last_relative_speed: f32,
    sticking: bool,
    sliding: bool,
    slip_sign: f32,
}

/// Rosin friction curve and thermal state shared by the bow.
#[derive(Debug, Clone)]
pub struct RosinBow {
    sample_rate: f32,
    dt: f32,
    // 1-DOF vertical hair spring-damper (SI units: kg, N/m, N/(m/s)).
    hair_mass: f32,
    hair_stiffness: f32,
    hair_damping: f32,
    hair_displacement: f32,
    hair_velocity: f32,
    last_normal_force: f32,
    normal_lowpass: f32,
    normal_lowpass_coeff: f32,
    // Friction curve, precomputed from the power law.
    curve: Vec<f32>,
    curve_derivative: Vec<f32>,
    curve_slope: f32,
    static_boost: f32,
    heating: f32,
    cooling: f32,
    softening: f32,
    contacts: [RosinContact; NUM_STRINGS],
}

impl RosinBow {
    /// Builds the hair state and friction lookup table for `sample_rate`.
    pub fn new(sample_rate: f32, config: &ViolinConfig) -> Self {
        let rate = if sample_rate.is_finite() && sample_rate > 1000.0 { sample_rate } else { 48_000.0 };
        let dt = 1.0 / rate;
        let mut curve = vec![0.0f32; CURVE_LUT];
        let mut curve_derivative = vec![0.0f32; CURVE_LUT];
        let max_index = (CURVE_LUT - 1) as f32;
        let v_offset = config.friction_v_offset.max(1.0e-4);
        for (index, slot) in curve.iter_mut().enumerate() {
            let speed = CURVE_MAX_SPEED * index as f32 / max_index;
            let raw = config.friction_jump_gain * (speed + v_offset).powf(config.friction_power);
            *slot = finite_clamp(raw, 0.0, 2.0, 0.8);
            let derivative = config.friction_jump_gain
                * config.friction_power
                * (speed + v_offset).powf(config.friction_power - 1.0);
            if let Some(slope) = curve_derivative.get_mut(index) {
                *slope = finite_clamp(derivative, -100.0, 100.0, 0.0);
            }
        }
        let curve_slope = (CURVE_LUT - 1) as f32 / CURVE_MAX_SPEED;
        // Time constant of about 30 Hz for extracting the dynamic normal-force component.
        let normal_lowpass_coeff = one_pole_coeff(1.0 / (std::f32::consts::TAU * 30.0), rate);
        Self {
            sample_rate: rate,
            dt,
            hair_mass: config.bow_hair_mass_kg.max(1.0e-5),
            hair_stiffness: config.bow_hair_stiffness.max(10.0),
            hair_damping: config.bow_hair_damping.max(1.0e-4),
            hair_displacement: 0.0,
            hair_velocity: 0.0,
            last_normal_force: 0.0,
            normal_lowpass: 0.0,
            normal_lowpass_coeff,
            curve,
            curve_derivative,
            curve_slope,
            static_boost: config.friction_static_boost,
            heating: config.thermal_heating,
            cooling: config.thermal_cooling,
            softening: config.thermal_softening,
            contacts: [RosinContact::default(); NUM_STRINGS],
        }
    }

    /// Clears hair, normal-force and thermal state.
    pub fn reset(&mut self) {
        self.hair_displacement = 0.0;
        self.hair_velocity = 0.0;
        self.last_normal_force = 0.0;
        self.normal_lowpass = 0.0;
        self.contacts.fill(RosinContact::default());
    }

    /// Integrates the 1-DOF vertical bow-hair spring-damper one sample.
    ///
    /// `drive_force` is the downward normal-force command (clamped to `0..=MAX_BOW_FORCE`).
    /// Positive hair compression contacts the string; negative displacement is an air gap and
    /// produces zero normal force, enabling lift-off and bouncing.
    #[inline]
    pub fn update_hair(&mut self, drive_force: f32) -> HairOutput {
        let drive = finite_clamp(drive_force, 0.0, MAX_BOW_FORCE, 0.0);
        let mass = self.hair_mass;
        let stiffness = self.hair_stiffness;
        let damping = self.hair_damping;
        // Semi-implicit Euler is unconditionally stable here: the default hair resonance is
        // about 65 Hz, far below the 8 kHz minimum supported sample rate.
        let accel = (drive - stiffness * self.hair_displacement - damping * self.hair_velocity) / mass;
        let accel = if accel.is_finite() { accel.clamp(-50_000.0, 50_000.0) } else { 0.0 };
        self.hair_velocity = flush((self.hair_velocity + accel * self.dt).clamp(-MAX_HAIR_VELOCITY, MAX_HAIR_VELOCITY));
        self.hair_displacement =
            flush((self.hair_displacement + self.hair_velocity * self.dt).clamp(-MAX_HAIR_GAP, 0.04));
        let spring_damper = stiffness * self.hair_displacement + damping * self.hair_velocity;
        let normal =
            if self.hair_displacement > 0.0 { finite_clamp(spring_damper, 0.0, MAX_CONTACT_FORCE, 0.0) } else { 0.0 };
        self.last_normal_force = normal;
        let previous_lowpass = self.normal_lowpass;
        self.normal_lowpass = flush(previous_lowpass + self.normal_lowpass_coeff * (normal - previous_lowpass));
        let dynamic = finite_clamp(normal - self.normal_lowpass, -MAX_CONTACT_FORCE, MAX_CONTACT_FORCE, 0.0);
        HairOutput { normal_force: normal, dynamic_normal_force: dynamic }
    }

    /// Friction coefficient from the precomputed kinetic curve at `speed` (m/s).
    #[inline]
    fn kinetic_curve(&self, speed: f32) -> f32 {
        if !speed.is_finite() {
            return 0.0;
        }
        let position = speed.abs().clamp(0.0, CURVE_MAX_SPEED) * self.curve_slope;
        let index = (position as usize).min(CURVE_LUT - 2);
        let frac = position - index as f32;
        let a = self.curve.get(index).copied().unwrap_or(0.0);
        let b = self.curve.get(index + 1).copied().unwrap_or(a);
        a + (b - a) * frac
    }

    #[inline]
    fn kinetic_slope(&self, speed: f32, heat: f32, bite: f32) -> f32 {
        if !speed.is_finite() {
            return 0.0;
        }
        let position = speed.abs().clamp(0.0, CURVE_MAX_SPEED) * self.curve_slope;
        let index = (position as usize).min(CURVE_LUT - 2);
        let frac = position - index as f32;
        let a = self.curve_derivative.get(index).copied().unwrap_or(0.0);
        let b = self.curve_derivative.get(index + 1).copied().unwrap_or(a);
        let raw = a + (b - a) * frac;
        let thermal = 1.0 - self.softening * heat.clamp(0.0, 1.0);
        raw * thermal * bite
    }

    #[inline]
    fn kinetic_mu(&self, speed: f32, heat: f32, bite: f32) -> f32 {
        let raw = self.kinetic_curve(speed);
        let thermal = 1.0 - self.softening * heat.clamp(0.0, 1.0);
        (raw * thermal * bite).clamp(0.0, 2.0)
    }

    #[inline]
    fn static_mu(&self, heat: f32, bite: f32) -> f32 {
        let raw = self.kinetic_curve(0.0) * self.static_boost;
        let thermal = 1.0 - self.softening * 0.25 * heat.clamp(0.0, 1.0);
        (raw * thermal * bite).clamp(0.0, 2.5)
    }

    /// Solves stick-slip friction for one string contact.
    ///
    /// `free_string_velocity` is the horizontal string surface velocity at the bow without the
    /// friction force; adding `force * wave_admittance` gives the coupled surface velocity,
    /// where `wave_admittance = 1 / (2 * Z)` of the transverse string. `normal_force` is the
    /// effective normal force assigned to this string.
    #[inline]
    pub fn solve_friction(
        &mut self,
        string_index: usize,
        normal_force: f32,
        bow_velocity: f32,
        free_string_velocity: f32,
        wave_admittance: f32,
        tilt: f32,
    ) -> FrictionOutput {
        let Some(mut contact) = self.contacts.get(string_index).copied() else {
            return FrictionOutput::ZERO;
        };
        let normal = finite_clamp(normal_force, 0.0, MAX_CONTACT_FORCE, 0.0);
        let bow = finite_clamp(bow_velocity, -MAX_BOW_VELOCITY, MAX_BOW_VELOCITY, 0.0);
        let free = finite_clamp(free_string_velocity, -MAX_BOW_VELOCITY * 4.0, MAX_BOW_VELOCITY * 4.0, 0.0);
        let admittance = finite_clamp(wave_admittance, 0.01, 100.0, 2.0);
        let tilt = finite_clamp(tilt, 0.0, 1.0, 0.5);
        let bite = 1.12 - 0.24 * tilt;
        let heat = contact.heat.clamp(0.0, 1.0);
        let v0 = bow - free;

        // Solve x + a N mu(x) = target for the upper (physically stable) slipping branch.
        // mu is decreasing and convex for typical rosin, so g(x) is unimodal: locate its minimum
        // at the turning point and only accept a root on the increasing side.
        let solve_slip = |sign: f32, target: f32, bow: &Self| -> Option<(f32, f32)> {
            let gain = admittance * normal;
            let g = |speed: f32| speed + gain * bow.kinetic_mu(speed, heat, bite) - target;
            let derivative = |speed: f32| 1.0 + gain * bow.kinetic_slope(speed, heat, bite);
            let mut turn = 0.0f32;
            if derivative(0.0) < 0.0 {
                if derivative(target) <= 0.0 {
                    return None;
                }
                let mut lo = 0.0f32;
                let mut hi = target;
                for _ in 0..SLIP_ITERATIONS {
                    let mid = 0.5 * (lo + hi);
                    if derivative(mid) < 0.0 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                turn = 0.5 * (lo + hi);
            }
            if g(turn) >= 0.0 {
                return None;
            }
            let mut lo = turn;
            let mut hi = target;
            for _ in 0..SLIP_ITERATIONS {
                let mid = 0.5 * (lo + hi);
                if g(mid) < 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let speed = 0.5 * (lo + hi);
            let mu = bow.kinetic_mu(speed, heat, bite);
            Some((sign * mu * normal, sign * speed))
        };
        let (force, relative_speed, sticking, sliding, slip_sign) =
            if normal <= 1.0e-6 || (v0 == 0.0 && normal <= 1.0e-6) {
                (0.0, v0, false, false, 0.0)
            } else {
                let stick_force = v0 / admittance;
                let stick_fits = stick_force.abs() <= self.static_mu(heat, bite) * normal;
                // Hysteresis like the full device solver: a contact that is already sliding
                // continues on its slip branch while the relative drive keeps its sign; this
                // prevents sample-by-sample stick/slip chatter at the Helmholtz transition.
                let continuing = contact.sliding && contact.slip_sign != 0.0 && contact.slip_sign * v0 > 0.0;
                let continuing_slip = if continuing {
                    let sign = contact.slip_sign;
                    solve_slip(sign, sign * v0, self).map(|(force, speed)| (force, speed, sign))
                } else {
                    None
                };
                if let Some((force, speed, sign)) = continuing_slip {
                    (force, speed, false, true, sign)
                } else if stick_fits {
                    (stick_force, 0.0, true, false, 0.0)
                } else if v0 != 0.0 {
                    let sign = if v0 > 0.0 { 1.0 } else { -1.0 };
                    match solve_slip(sign, v0.abs(), self) {
                        Some((force, speed)) => (force, speed, false, true, sign),
                        None => {
                            let force = sign * self.static_mu(heat, bite) * normal;
                            (force, sign * (v0.abs() - admittance * force.abs()), false, true, sign)
                        }
                    }
                } else {
                    (0.0, 0.0, true, false, 0.0)
                }
            };

        // Update the one-state thermal store from sliding power only; sticking and released
        // contacts cool toward ambient.
        let power = force.abs() * relative_speed.abs();
        let heat_change = self.heating * power - self.cooling * contact.heat;
        let heat_next = contact.heat + self.dt * heat_change;
        contact.heat = if heat_next.is_finite() { heat_next.clamp(0.0, 1.0) } else { 0.0 };
        contact.last_force = force;
        contact.last_relative_speed = relative_speed;
        contact.sticking = sticking;
        contact.sliding = sliding;
        contact.slip_sign = slip_sign;
        if let Some(slot) = self.contacts.get_mut(string_index) {
            *slot = contact;
        }
        FrictionOutput { force, relative_speed, sticking, normal_force: normal }
    }

    /// Last normal force produced by the hair model, newtons.
    pub fn normal_force(&self) -> f32 {
        self.last_normal_force
    }

    /// Hair compression in meters (negative is an air gap).
    pub fn hair_displacement(&self) -> f32 {
        self.hair_displacement
    }

    /// Hair vertical velocity, m/s.
    pub fn hair_velocity(&self) -> f32 {
        self.hair_velocity
    }

    /// Thermal state of one string's rosin contact, 0 (cold) to 1 (hot).
    pub fn contact_heat(&self, index: usize) -> f32 {
        self.contacts.get(index).map_or(0.0, |c| c.heat)
    }

    /// Last friction force of one string, newtons.
    pub fn contact_force(&self, index: usize) -> f32 {
        self.contacts.get(index).map_or(0.0, |c| c.last_force)
    }

    /// Whether one string's contact was sticking on its last solve.
    pub fn contact_sticking(&self, index: usize) -> bool {
        self.contacts.get(index).is_some_and(|c| c.sticking)
    }

    /// Current sample rate used by the integrator and thermal update.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Builds a hair state from a control frame (used by examples/tests).
    pub fn drive_from_frame(frame: &ControlFrame) -> f32 {
        frame.bow_force
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::violin::config::ViolinConfig;

    fn bow() -> RosinBow {
        RosinBow::new(48_000.0, &ViolinConfig::default().sanitized())
    }

    #[test]
    fn hair_force_settles_to_drive_and_lifts_off_cleanly() {
        let mut bow = bow();
        for _ in 0..48_000 {
            bow.update_hair(0.8);
        }
        assert!((bow.normal_force() - 0.8).abs() < 0.02, "settled {}", bow.normal_force());
        let mut zero_samples = 0usize;
        for _ in 0..24_000 {
            bow.update_hair(0.0);
            if bow.normal_force() <= 1.0e-5 {
                zero_samples += 1;
            }
            assert!(bow.normal_force().is_finite() && bow.normal_force() >= 0.0);
        }
        assert!(zero_samples > 20_000, "lift-off did not settle: {zero_samples}");
        let friction = bow.solve_friction(0, bow.normal_force(), 0.3, 0.0, 2.5, 0.5);
        assert_eq!(friction.force, 0.0);
        assert!(!friction.sticking);
    }

    #[test]
    fn spiccato_pulse_bounces_and_lifts_off_between_contacts() {
        let mut bow = bow();
        let mut contacts = 0usize;
        let mut gaps = 0usize;
        let mut transitions = 0usize;
        let mut was_contact = false;
        for n in 0..12_000 {
            let drive = if n < 900 { 0.9 } else { 0.0 };
            let hair = bow.update_hair(drive);
            let contact = hair.normal_force > 0.01;
            if contact {
                contacts += 1;
            } else {
                gaps += 1;
            }
            if contact != was_contact {
                transitions += 1;
                was_contact = contact;
            }
        }
        assert!(contacts > 100 && gaps > 100, "contacts {contacts} gaps {gaps}");
        assert!(transitions >= 3, "expected bounce transitions, got {transitions}");
    }

    #[test]
    fn sticking_holds_until_static_limit_then_slips() {
        let mut bow = bow();
        // A low force and slow bow sticks; a high force/velocity exceeds the static limit.
        let stick = bow.solve_friction(2, 0.5, 0.05, 0.0, 5.0, 0.5);
        assert!(stick.sticking);
        assert!((stick.relative_speed).abs() < 1.0e-6);
        assert!((stick.force - 0.01).abs() < 0.005, "force {}", stick.force);
        let slip = bow.solve_friction(2, 0.2, 1.0, 0.0, 5.0, 0.5);
        assert!(!slip.sticking);
        assert!(slip.force > 0.0 && slip.relative_speed > 0.0);
        assert!(slip.force <= 0.2 * 1.0);
    }

    #[test]
    fn thermal_power_softens_friction_and_cools_when_released() {
        let mut bow = bow();
        let cold = bow.solve_friction(1, 0.5, 1.5, 0.0, 2.0, 0.5);
        let mut hot = bow.solve_friction(1, 0.5, 1.5, 0.0, 2.0, 0.5);
        for _ in 0..48_000 {
            hot = bow.solve_friction(1, 0.5, 1.5, 0.0, 2.0, 0.5);
        }
        assert!(bow.contact_heat(1) > 0.15, "heat {}", bow.contact_heat(1));
        assert!(hot.force < cold.force * 0.95, "cold {} hot {}", cold.force, hot.force);
        for _ in 0..192_000 {
            bow.solve_friction(1, 0.0, 0.0, 0.0, 2.0, 0.5);
        }
        assert!(bow.contact_heat(1) < 0.01, "did not cool: {}", bow.contact_heat(1));
        // Hostile inputs remain finite and bounded.
        for value in [f32::NAN, f32::INFINITY, -1.0e30, 1.0e30] {
            let out = bow.solve_friction(0, value, value, value, value, value);
            assert!(out.force.is_finite() && out.relative_speed.is_finite());
            assert!(out.force.abs() <= 8.0);
        }
        let out = bow.solve_friction(99, 1.0, 1.0, 0.0, 1.0, 0.5);
        assert_eq!(out, FrictionOutput::ZERO);
    }

    #[test]
    fn hair_hostile_drive_stays_bounded() {
        let mut bow = bow();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 1.0e30, 0.5] {
            for _ in 0..128 {
                let hair = bow.update_hair(value);
                assert!(hair.normal_force.is_finite() && hair.dynamic_normal_force.is_finite());
                assert!(hair.normal_force >= 0.0 && hair.normal_force <= MAX_CONTACT_FORCE);
            }
        }
        assert!(bow.sample_rate() > 0.0);
        let frame = ControlFrame { bow_force: 0.75, ..ControlFrame::default() };
        assert_eq!(RosinBow::drive_from_frame(&frame), 0.75);
    }
}
