// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bow's thermal stick-slip friction law for the retained Waveguide solver.
//!
//! The solver reads precomputed rosin lookup tables (friction curve, slope and curvature,
//! temperature yield, cooling) built off the audio thread from the active `RosinSpec`, so no
//! per-sample `powf`/`exp`/`sqrt` sits in its inner loop. The implicit slip root is warm-started
//! from the previous branch and capped.

use crate::profile::RosinSpec;

pub mod bow;
pub mod stroke;

pub use bow::{BowContactFrame, contact_frame};
pub use stroke::{StrokeKind, StrokeState};

/// Points in the friction-curve lookup table.
const CURVE_LUT: usize = 1025;
/// Highest speed in the friction-curve lookup, m/s (above it the exact curve is used).
const CURVE_MAX_SPEED: f64 = 8.0;
/// Points in the yield-temperature lookup table.
const YIELD_LUT: usize = 513;
/// Maximum Newton/bisection iterations for the implicit slip root.
const MAX_ROOT_ITERATIONS: usize = 8;
/// Maximum bracket expansions for the slip root.
const MAX_BRACKET_STEPS: usize = 8;
/// Maximum Newton iterations for the slip branch turning point.
const MAX_TURN_ITERATIONS: usize = 5;

/// Upper temperature bound, replacing an invalid profile value with a safe default so public
/// table/contact helpers never pass inverted bounds to `f64::clamp`.
#[inline]
fn max_temperature(rosin: &RosinSpec) -> f64 {
    if rosin.temperature_max_k.is_finite() && rosin.temperature_max_k > 0.0 { rosin.temperature_max_k } else { 300.0 }
}

/// The smooth velocity factor of the sliding friction coefficient, at speed `speed` (m/s).
#[inline]
pub fn jump_mu(speed: f64, rosin: &RosinSpec) -> f64 {
    let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
    rosin.jump_gain * (speed + rosin.v_offset).powf(rosin.power)
}

/// Exact slope of `jump_mu` with respect to speed (used to build the tables).
#[inline]
fn jump_dmu_exact(speed: f64, rosin: &RosinSpec) -> f64 {
    let speed = if speed.is_finite() { speed.abs() } else { 0.0 };
    rosin.jump_gain * rosin.power * (speed + rosin.v_offset).powf(rosin.power - 1.0)
}

/// The temperature yield factor, normalized so `Y(0) = ~1.44` and `Y(26.2) ~ 1.0`.
#[inline]
pub fn yield_factor(temperature: f64, rosin: &RosinSpec) -> f64 {
    let max_temperature = max_temperature(rosin);
    let temperature = if temperature.is_finite() { temperature.clamp(0.0, max_temperature) } else { 0.0 };
    let x = (temperature - rosin.yield_transition_k) / rosin.yield_width_k;
    let logistic = if x >= 40.0 {
        0.0
    } else if x <= -40.0 {
        1.0
    } else {
        1.0 / (1.0 + x.exp())
    };
    rosin.yield_low_t + rosin.yield_span * logistic
}

/// Fast `exp(-x)` for the small thermal steps, with an exact fallback for hostile x.
#[inline]
fn fast_exp_neg(x: f64) -> f64 {
    if !x.is_finite() || x < 0.0 {
        return 0.0;
    }
    if x <= 0.5 {
        // Unrolled degree-6 alternating Taylor polynomial; error below 2e-7 on 0..=0.5.
        let p1 = -x;
        let p2 = p1 * (-x * 0.5);
        let p3 = p2 * (-x * (1.0 / 3.0));
        let p4 = p3 * (-x * 0.25);
        let p5 = p4 * (-x * 0.2);
        let p6 = p5 * (-x * (1.0 / 6.0));
        return (1.0 + p1 + p2 + p3 + p4 + p5 + p6).clamp(0.0, 1.0);
    }
    (-x).exp()
}

#[inline]
fn lerp_scaled(table: &[f32], position: f64) -> f64 {
    if !position.is_finite() {
        return 0.0;
    }
    let max = (table.len() - 1) as f64;
    let position = position.clamp(0.0, max);
    let index = position as usize;
    let fraction = position - index as f64;
    let a = f64::from(table[index]);
    let b = f64::from(table[(index + 1).min(table.len() - 1)]);
    a + (b - a) * fraction
}

/// Pre-allocated friction tables for one rosin profile and solver rate.
#[derive(Clone)]
pub struct RosinTables {
    pub rosin: RosinSpec,
    curve: [f32; CURVE_LUT],
    slope: [f32; CURVE_LUT],
    curvature: [f32; CURVE_LUT],
    yield_curve: [f32; YIELD_LUT],
    inv_cool_sqrt: [f32; CURVE_LUT],
    cooling_sqrt: [f32; CURVE_LUT],
    curve_scale: f64,
    yield_scale: f64,
    h0: f64,
    stick_decay: f64,
}

impl RosinTables {
    /// Builds all lookup tables from `rosin` for `sample_rate`.
    pub fn new(rosin: RosinSpec, sample_rate: f64) -> Self {
        let curve_scale = (CURVE_LUT - 1) as f64 / CURVE_MAX_SPEED;
        let max_temperature = max_temperature(&rosin);
        let yield_scale = (YIELD_LUT - 1) as f64 / max_temperature.max(1e-9);
        let h0 = jump_mu(0.0, &rosin);
        let mut tables = Self {
            rosin,
            curve: [0.0; CURVE_LUT],
            slope: [0.0; CURVE_LUT],
            curvature: [0.0; CURVE_LUT],
            yield_curve: [0.0; YIELD_LUT],
            inv_cool_sqrt: [0.0; CURVE_LUT],
            cooling_sqrt: [0.0; CURVE_LUT],
            curve_scale,
            yield_scale,
            h0,
            stick_decay: 1.0,
        };
        let curve_step = CURVE_MAX_SPEED / (CURVE_LUT - 1) as f64;
        for (index, value) in tables.curve.iter_mut().enumerate() {
            let speed = index as f64 * curve_step;
            *value = jump_mu(speed, &rosin) as f32;
        }
        for (index, value) in tables.slope.iter_mut().enumerate() {
            let speed = index as f64 * curve_step;
            *value = jump_dmu_exact(speed, &rosin) as f32;
        }
        for (index, value) in tables.curvature.iter_mut().enumerate() {
            let speed = index as f64 * curve_step;
            let curvature =
                rosin.jump_gain * rosin.power * (rosin.power - 1.0) * (speed + rosin.v_offset).powf(rosin.power - 2.0);
            *value = curvature as f32;
        }
        for (index, value) in tables.yield_curve.iter_mut().enumerate() {
            let t = index as f64 / (YIELD_LUT - 1) as f64 * max_temperature;
            *value = yield_factor(t, &rosin) as f32;
        }
        for (index, value) in tables.inv_cool_sqrt.iter_mut().enumerate() {
            let speed = index as f64 * curve_step;
            *value = (1.0 / (speed + rosin.cool_speed).sqrt()) as f32;
        }
        for (index, value) in tables.cooling_sqrt.iter_mut().enumerate() {
            let speed = index as f64 * curve_step;
            *value = (speed + rosin.cool_speed).sqrt() as f32;
        }
        tables.set_rate(sample_rate);
        tables
    }

    /// Updates the rate-dependent sticking decay constant (no allocation).
    pub fn set_rate(&mut self, sample_rate: f64) {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        let dt = 1.0 / sr;
        let cool = self.rosin.cool_rate * self.rosin.cool_speed.sqrt();
        self.stick_decay = fast_exp_neg((cool * dt).min(600.0));
    }

    #[inline]
    fn in_curve_range(speed: f64) -> bool {
        (0.0..=CURVE_MAX_SPEED).contains(&speed)
    }

    #[inline]
    pub fn curve(&self, speed: f64) -> f64 {
        if Self::in_curve_range(speed) {
            lerp_scaled(&self.curve, speed * self.curve_scale)
        } else {
            jump_mu(speed, &self.rosin)
        }
    }

    #[inline]
    fn slope(&self, speed: f64) -> f64 {
        if Self::in_curve_range(speed) {
            lerp_scaled(&self.slope, speed * self.curve_scale)
        } else {
            jump_dmu_exact(speed, &self.rosin)
        }
    }

    #[inline]
    fn curvature(&self, speed: f64) -> f64 {
        if Self::in_curve_range(speed) {
            lerp_scaled(&self.curvature, speed * self.curve_scale)
        } else {
            let s = speed.abs();
            self.rosin.jump_gain
                * self.rosin.power
                * (self.rosin.power - 1.0)
                * (s + self.rosin.v_offset).powf(self.rosin.power - 2.0)
        }
    }

    #[inline]
    fn yield_at(&self, temperature: f64) -> f64 {
        if temperature.is_finite() && temperature >= 0.0 && temperature <= self.rosin.temperature_max_k {
            lerp_scaled(&self.yield_curve, temperature * self.yield_scale)
        } else {
            yield_factor(temperature, &self.rosin)
        }
    }

    #[inline]
    fn inv_cool_sqrt(&self, speed: f64) -> f64 {
        if Self::in_curve_range(speed) {
            lerp_scaled(&self.inv_cool_sqrt, speed * self.curve_scale)
        } else {
            1.0 / (speed.abs() + self.rosin.cool_speed).sqrt()
        }
    }

    #[inline]
    fn cooling_sqrt(&self, speed: f64) -> f64 {
        if Self::in_curve_range(speed) {
            lerp_scaled(&self.cooling_sqrt, speed * self.curve_scale)
        } else {
            (speed.abs() + self.rosin.cool_speed).sqrt()
        }
    }
}

/// The friction contact of one bowing string.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrictionContact {
    /// Contact temperature rise above ambient, kelvin.
    pub temperature: f64,
    /// Whether the previous sample was sliding.
    pub sliding: bool,
    /// Sign of the previous sliding velocity.
    pub slip_sign: f64,
    /// Magnitude of the previous sliding velocity, m/s.
    pub slip_speed: f64,
    /// Warm start for the branch turning point.
    turn_guess: f64,
    /// Last sliding speed, kept while sticking as a warm start for the next slip.
    warm_speed: f64,
    /// Deterministic bow-hair unevenness state.
    pub rng: u32,
}

/// What one friction solve produced.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrictionStep {
    /// Friction force on the string, positive in the bow direction, newtons.
    pub force: f64,
    /// Signed relative sliding velocity (string minus bow), m/s; zero while sticking.
    #[allow(dead_code)]
    pub slip: f64,
}

impl FrictionContact {
    /// A cold, sticking contact with `seed` for the seeded bow unevenness.
    pub fn new(seed: u32) -> Self {
        Self {
            temperature: 0.0,
            sliding: false,
            slip_sign: 0.0,
            slip_speed: 0.0,
            turn_guess: 0.3,
            warm_speed: 0.3,
            rng: seed | 1,
        }
    }

    /// Clears the contact to rest for a fresh run.
    pub fn reset(&mut self, seed: u32) {
        *self = Self::new(seed);
    }

    #[inline]
    fn next_unit(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = if x == 0 { 1 } else { x };
        f64::from(x) / 4_294_967_296.0
    }

    /// Cools a contact that is not being bowed this sample.
    pub fn idle(&mut self, _dt: f64, tables: &RosinTables) {
        let max_temperature = max_temperature(&tables.rosin);
        self.temperature *= tables.stick_decay;
        self.temperature = self.temperature.clamp(0.0, max_temperature);
        if self.temperature.abs() < 1e-24 {
            self.temperature = 0.0;
        }
        self.sliding = false;
        self.slip_sign = 0.0;
        self.slip_speed = 0.0;
    }

    /// Solves one sample of friction at the bow contact.
    ///
    /// `incoming` is the string contact velocity from the incoming waves (m/s), `bow_velocity`
    /// its speed, `normal_force` the bow's normal force, `rosin_gain` the scaling of the friction
    /// coefficient, `noise` the 0..1 amount of bow-hair unevenness, `admittance` is `1/(2 Z_eff)`
    /// relating contact force to string velocity, `inv_admittance` its reciprocal, and `dt` is
    /// the sample period (matching the rate used to build `tables`, whose sticking decay is
    /// precomputed for that rate).
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &mut self,
        incoming: f64,
        bow_velocity: f64,
        normal_force: f64,
        rosin_gain: f64,
        noise: f64,
        admittance: f64,
        inv_admittance: f64,
        tables: &RosinTables,
        dt: f64,
    ) -> FrictionStep {
        let rosin = &tables.rosin;
        if !incoming.is_finite()
            || !bow_velocity.is_finite()
            || !normal_force.is_finite()
            || !rosin_gain.is_finite()
            || !admittance.is_finite()
            || !inv_admittance.is_finite()
            || !dt.is_finite()
            || normal_force <= 1e-9
            || admittance <= 1e-9
            || inv_admittance <= 1e-9
        {
            self.idle(dt, tables);
            return FrictionStep::default();
        }
        let normal_force = normal_force.clamp(0.0, 1e3);
        let admittance = admittance.clamp(0.0, 1e6);
        let inv_admittance = inv_admittance.clamp(0.0, 1e6);
        let rosin_gain = rosin_gain.clamp(0.05, 8.0);
        let noise = if noise.is_finite() { (noise * rosin.noise_scale).clamp(0.0, 1.0) } else { 0.0 };
        let max_temperature = max_temperature(rosin);
        let temperature = self.temperature.clamp(0.0, max_temperature);
        let yield_now = tables.yield_at(temperature);
        let max_static = normal_force * tables.h0 * yield_now * rosin_gain;

        let v_star = (incoming - bow_velocity).clamp(-1e4, 1e4);
        let f_stick = -v_star * inv_admittance;
        let stick_fits = f_stick.abs() <= max_static;

        let mut solved_slip: Option<(f64, f64, f64)> = None; // (force, slip, sign)
        if self.sliding && self.slip_sign != 0.0 {
            let s = self.slip_sign;
            let target = s * v_star;
            if target > 0.0 {
                let rough = if noise > 0.0 { 1.0 - noise * 0.5 * self.next_unit() } else { 1.0 };
                let k = admittance * normal_force * rosin_gain * yield_now * rough;
                if let Some(x) = slip_root(k, target, self.warm_speed, tables, &mut self.turn_guess) {
                    let magnitude = normal_force * tables.curve(x) * yield_now * rosin_gain * rough;
                    solved_slip = Some((-s * magnitude, s * x, s));
                }
            }
        }
        if solved_slip.is_none() && !self.sliding && !stick_fits {
            let s = if v_star >= 0.0 { 1.0 } else { -1.0 };
            let target = s * v_star;
            let rough = if noise > 0.0 { 1.0 - noise * 0.5 * self.next_unit() } else { 1.0 };
            let k = admittance * normal_force * rosin_gain * yield_now * rough;
            if let Some(x) = slip_root(k, target, self.warm_speed, tables, &mut self.turn_guess) {
                let magnitude = normal_force * tables.curve(x) * yield_now * rosin_gain * rough;
                solved_slip = Some((-s * magnitude, s * x, s));
            }
        }

        let (force, slip, sliding, slip_sign, slip_speed) = if let Some((force, slip, s)) = solved_slip {
            (force, slip, true, s, slip.abs())
        } else if stick_fits {
            (f_stick, 0.0, false, 0.0, 0.0)
        } else {
            // A hostile or numerically extreme request with no root: stay at the static limit,
            // which keeps the string bounded and the contact continuous.
            let s = if f_stick >= 0.0 { 1.0 } else { -1.0 };
            let force = s * max_static;
            let slip = v_star + force * admittance;
            (force, slip, true, slip.signum(), slip.abs())
        };
        let force = if force.is_finite() { force.clamp(-1e4, 1e4) } else { 0.0 };
        let slip = if slip.is_finite() { slip } else { 0.0 };

        if sliding {
            let speed = slip.abs();
            let rough_mu = if normal_force > 0.0 { (force.abs() / normal_force).min(100.0) } else { 0.0 };
            let inv_cool_sqrt = tables.inv_cool_sqrt(speed);
            let cool_speed = tables.cooling_sqrt(speed);
            let cool = rosin.cool_rate * cool_speed;
            let equilibrium = rosin.heat_gain * rough_mu * speed * inv_cool_sqrt;
            let step = cool * dt;
            let decay = fast_exp_neg(step);
            if step < 600.0 {
                self.temperature = equilibrium + (self.temperature - equilibrium) * decay;
            } else {
                self.temperature = equilibrium;
            }
            self.temperature =
                if self.temperature.is_finite() { self.temperature.clamp(0.0, max_temperature) } else { 0.0 };
            self.sliding = true;
            self.slip_sign = slip_sign;
            self.slip_speed = slip_speed;
            self.warm_speed = if slip_speed.is_finite() { slip_speed.clamp(0.0, CURVE_MAX_SPEED) } else { 0.3 };
        } else {
            self.temperature *= tables.stick_decay;
            self.temperature = self.temperature.clamp(0.0, max_temperature);
            self.sliding = false;
            self.slip_sign = 0.0;
            self.slip_speed = 0.0;
        }
        if self.temperature.abs() < 1e-24 {
            self.temperature = 0.0;
        }
        FrictionStep { force, slip }
    }
}

/// Finds the turning point of `g(x) = x + k h(x) - target` where `g'(x) = 0`, warm-started.
fn turn_point(k: f64, tables: &RosinTables, guess: &mut f64) -> f64 {
    if !k.is_finite() || k <= 0.0 {
        return 0.0;
    }
    let g_prime = |x: f64| 1.0 + k * tables.slope(x);
    let g_second = |x: f64| k * tables.curvature(x);
    // g' is increasing because h'' > 0; if the slope is non-negative from zero, the minimum
    // is at the left edge.
    if g_prime(0.0) >= 0.0 {
        *guess = 0.0;
        return 0.0;
    }
    let mut x = if guess.is_finite() { guess.clamp(0.0, CURVE_MAX_SPEED) } else { 0.3 };
    for _ in 0..MAX_TURN_ITERATIONS {
        let value = g_prime(x);
        if value.abs() <= 1e-7 {
            break;
        }
        let slope = g_second(x);
        if !slope.is_finite() || slope <= 1e-12 {
            break;
        }
        let next = x - value / slope;
        if !next.is_finite() {
            break;
        }
        x = next.clamp(0.0, CURVE_MAX_SPEED * 4.0);
    }
    if x >= CURVE_MAX_SPEED * 3.0 {
        // Bisection fallback for hostile stiffness, still capped.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..MAX_BRACKET_STEPS {
            if g_prime(hi) >= 0.0 {
                break;
            }
            hi *= 2.0;
        }
        if g_prime(hi) < 0.0 {
            x = hi;
        } else {
            for _ in 0..MAX_ROOT_ITERATIONS {
                let mid = 0.5 * (lo + hi);
                if g_prime(mid) > 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            x = 0.5 * (lo + hi);
        }
    }
    *guess = x.clamp(0.0, CURVE_MAX_SPEED);
    x
}

/// Finds the upper slipping branch `x > 0` of `x + k h(x) = target` for `target > 0`.
fn slip_root(k: f64, target: f64, guess: f64, tables: &RosinTables, turn_guess: &mut f64) -> Option<f64> {
    if !k.is_finite() || !target.is_finite() || target <= 0.0 || k <= 0.0 {
        return None;
    }
    let lower = turn_point(k, tables, turn_guess);
    let g = |x: f64| x + k * tables.curve(x) - target;
    let g_lower = g(lower);
    if g_lower >= 0.0 || !g_lower.is_finite() {
        return None;
    }
    let mut hi = (target + k * 1.2 + 0.01).max(lower + 0.5);
    let mut bracketed = false;
    for _ in 0..MAX_BRACKET_STEPS {
        let value = g(hi);
        if value > 0.0 && value.is_finite() {
            bracketed = true;
            break;
        }
        hi = hi * 2.0 + 1.0;
        if hi > 1e9 {
            return None;
        }
    }
    if !bracketed {
        return None;
    }
    let mut lo = lower;
    let mut x = if guess.is_finite() { guess.clamp(lo, hi) } else { 0.5 * (lo + hi) };
    for _ in 0..MAX_ROOT_ITERATIONS {
        let value = g(x);
        if !value.is_finite() {
            return None;
        }
        if value > 0.0 {
            hi = x;
        } else {
            lo = x;
        }
        if hi - lo <= 1e-9 + 1e-7 * hi.abs() {
            return Some(0.5 * (lo + hi));
        }
        let slope = 1.0 + k * tables.slope(x);
        let next = if slope > 1e-9 && slope.is_finite() {
            let step = x - value / slope;
            if step > lo && step < hi { step } else { 0.5 * (lo + hi) }
        } else {
            0.5 * (lo + hi)
        };
        if (next - x).abs() <= 1e-9 + 1e-7 * x.abs() {
            return Some(next.clamp(lo, hi));
        }
        x = next;
    }
    Some(0.5 * (lo + hi))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::presets::violin_profile;

    fn tables() -> RosinTables {
        RosinTables::new(violin_profile().rosin, 192_000.0)
    }

    #[test]
    fn friction_curves_match_the_published_fits() {
        let r = violin_profile().rosin;
        assert!((jump_mu(0.0, &r) - 0.844_161).abs() < 1e-4);
        assert!((yield_factor(0.0, &r) - 1.438_96).abs() < 2e-3);
        assert!((yield_factor(26.22, &r) - 1.0).abs() < 5e-3);
        assert!((yield_factor(51.4, &r) - 0.51).abs() < 2e-2);
        assert!((yield_factor(300.0, &r) - r.yield_low_t).abs() < 1e-6);
        assert!((jump_mu(1.0, &r) - 0.454_5).abs() < 2e-3);
    }

    #[test]
    fn lookup_tables_match_the_exact_curves() {
        let t = tables();
        for speed in [0.0, 0.02, 0.27, 0.7, 2.5, 7.9] {
            let exact = jump_mu(speed, &t.rosin);
            assert!((t.curve(speed) - exact).abs() < 1e-3, "curve at {speed}");
            assert!((t.slope(speed) - jump_dmu_exact(speed, &t.rosin)).abs() < 2e-3, "slope at {speed}");
        }
        for temp in [0.0, 5.0, 26.2, 60.0, 200.0] {
            assert!((t.yield_at(temp) - yield_factor(temp, &t.rosin)).abs() < 2e-3, "yield at {temp}");
        }
    }

    #[test]
    fn a_sticking_contact_equals_the_bow_velocity() {
        let t = tables();
        let mut c = FrictionContact::new(7);
        let admittance = 3.0;
        let bow = 0.3;
        for _ in 0..200 {
            let step = c.solve(0.0, bow, 0.75, 1.0, 0.0, admittance, 1.0 / admittance, &t, 1.0 / 192_000.0);
            if step.slip.abs() < 1e-9 {
                let contact_velocity = step.force * admittance;
                assert!((contact_velocity - bow).abs() < 1e-8);
                return;
            }
        }
        panic!("never stuck");
    }

    #[test]
    fn a_slipping_contact_heats_and_friction_falls() {
        let t = tables();
        let mut c = FrictionContact::new(3);
        let dt = 1.0 / 192_000.0;
        let admittance = 3.0;
        let mut first = 0.0;
        let mut last = 0.0;
        for i in 0..2000 {
            let step = c.solve(0.0, 1.2, 0.2, 1.0, 0.0, admittance, 1.0 / admittance, &t, dt);
            if i == 0 {
                first = step.force.abs();
            }
            last = step.force.abs();
        }
        assert!(c.temperature > 5.0, "temperature {}", c.temperature);
        assert!(last < first, "friction did not fall with heat: {first} -> {last}");
    }

    #[test]
    fn invalid_temperature_bounds_stay_bounded() {
        let base = violin_profile().rosin;
        for temperature_max_k in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            let rosin = RosinSpec { temperature_max_k, ..base };
            assert!(yield_factor(10.0, &rosin).is_finite());
            let tables = RosinTables::new(rosin, 48_000.0);
            let mut contact = FrictionContact::new(5);
            let step = contact.solve(0.0, 0.5, 0.75, 1.0, 0.0, 3.0, 1.0 / 3.0, &tables, 1.0 / 48_000.0);
            assert!(step.force.is_finite() && contact.temperature.is_finite());
            contact.idle(1.0 / 48_000.0, &tables);
        }
        // Mutating the public field after construction must also stay panic-free.
        let mut tables = tables();
        tables.rosin.temperature_max_k = -1.0;
        let mut contact = FrictionContact::new(6);
        let _ = contact.solve(0.0, 0.5, 0.75, 1.0, 0.0, 3.0, 1.0 / 3.0, &tables, 1.0 / 192_000.0);
        contact.idle(1.0 / 192_000.0, &tables);
    }

    #[test]
    fn hostile_inputs_stay_finite_and_bounded() {
        let t = tables();
        let dt = 1.0 / 192_000.0;
        let bad = [f64::NAN, f64::INFINITY, -1e30, 1e30, 0.0, -1.0];
        for index in 0..bad.len() {
            let mut c = FrictionContact::new(11);
            let mut args = [0.0, 1.2, 0.75, 1.0, 0.2, 3.0, 1.0 / 3.0];
            args[index] = bad[index];
            for _ in 0..16 {
                let slip = c.solve(args[0], args[1], args[2], args[3], args[4], args[5], args[6], &t, dt);
                assert!(slip.force.is_finite() && slip.slip.is_finite());
                assert!(slip.force.abs() <= 1e4);
                assert!(c.temperature.is_finite() && (0.0..=t.rosin.temperature_max_k).contains(&c.temperature));
            }
            for value in [f64::NAN, f64::INFINITY, -1e30, 1e30] {
                let mut c = FrictionContact::new(11);
                for _ in 0..8 {
                    let step = c.solve(value, value, value, value, value, value, value, &t, dt);
                    assert!(step.force.is_finite() && step.slip.is_finite());
                }
            }
        }
    }
}
