// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Player and contact controls, smoothed at a fixed 3 kHz control rate.
//!
//! The DSP solvers read one held [`Controls`] snapshot per control tick; they never smooth
//! knob or MIDI targets themselves.

/// Control update rate, Hz (64 internal samples at the 192 kHz model rate).
pub const CONTROL_RATE_HZ: f64 = 3_000.0;

const PARAM_TAU_S: f64 = 0.015;
const CONTROLLER_TAU_S: f64 = 0.020;
const BEND_TAU_S: f64 = 0.008;
const PAN_TAU_S: f64 = 0.020;
const POST_TAU_S: f64 = 0.015;

/// All smoothed values the physical model consumes.
#[derive(Debug, Clone, Copy)]
pub struct Controls {
    pub bow_force: f64,
    pub bow_speed: f64,
    pub bridge_distance_m: f64,
    pub rosin: f64,
    pub bow_noise: f64,
    pub finger_pressure: f64,
    pub vibrato_depth_cents: f64,
    pub vibrato_rate: f64,
    pub damping: f64,
    pub release_seconds: f64,
    pub body: f64,
    pub mute: f64,
    pub pitch_bend: f64,
    pub pressure: f64,
    pub expression: f64,
    pub cc74: f64,
    pub body_knock: f64,
    pub string_prep: f64,
    pub hair_tilt: f64,
    pub bow_engagement: f64,
    pub pressure_vibrato: f64,
    pub string_resonance: f64,
    pub body_air: f64,
}

impl Controls {
    /// Neutral control snapshot used before the first reset/snap.
    pub const DEFAULT: Self = Self {
        bow_force: 0.75,
        bow_speed: 0.35,
        bridge_distance_m: 0.027,
        rosin: 0.5,
        bow_noise: 0.12,
        finger_pressure: 0.8,
        vibrato_depth_cents: 0.0,
        vibrato_rate: 5.5,
        damping: 0.4,
        release_seconds: 0.12,
        body: 0.25,
        mute: 0.0,
        pitch_bend: 0.0,
        pressure: 0.0,
        expression: 1.0,
        cc74: 0.5,
        body_knock: 0.0,
        string_prep: 0.0,
        hair_tilt: 0.5,
        bow_engagement: 0.5,
        pressure_vibrato: 0.0,
        string_resonance: 1.0,
        body_air: 0.0,
    };
}

impl Controls {
    /// Replaces non-finite or out-of-range hostile values with safe bounded ones.
    pub fn sanitized(self) -> Self {
        fn bound(value: f64, default: f64, min: f64, max: f64) -> f64 {
            if value.is_finite() { value.clamp(min, max) } else { default }
        }
        Self {
            bow_force: bound(self.bow_force, 0.75, 0.05, 4.0),
            bow_speed: bound(self.bow_speed, 0.35, 0.02, 1.2),
            bridge_distance_m: bound(self.bridge_distance_m, 0.027, 0.008, 0.07),
            rosin: bound(self.rosin, 0.5, 0.0, 1.0),
            bow_noise: bound(self.bow_noise, 0.12, 0.0, 1.0),
            finger_pressure: bound(self.finger_pressure, 0.8, 0.0, 1.0),
            // Up to 80 cents / 9 Hz from the knob plus 50 cents / 0.2 Hz from mod wheel.
            vibrato_depth_cents: bound(self.vibrato_depth_cents, 0.0, 0.0, 130.0),
            vibrato_rate: bound(self.vibrato_rate, 5.5, 3.0, 9.2),
            damping: bound(self.damping, 0.4, 0.0, 1.0),
            release_seconds: bound(self.release_seconds, 0.12, 0.02, 1.5),
            body: bound(self.body, 0.25, 0.0, 1.0),
            mute: bound(self.mute, 0.0, 0.0, 1.0),
            pitch_bend: bound(self.pitch_bend, 0.0, -1.0, 1.0),
            pressure: bound(self.pressure, 0.0, 0.0, 1.0),
            expression: bound(self.expression, 1.0, 0.0, 2.0),
            cc74: bound(self.cc74, 0.5, 0.0, 1.0),
            body_knock: bound(self.body_knock, 0.0, 0.0, 1.0),
            string_prep: bound(self.string_prep, 0.0, 0.0, 1.0),
            hair_tilt: bound(self.hair_tilt, 0.5, 0.0, 1.0),
            bow_engagement: bound(self.bow_engagement, 0.5, 0.0, 1.0),
            pressure_vibrato: bound(self.pressure_vibrato, 0.0, 0.0, 1.0),
            string_resonance: bound(self.string_resonance, 1.0, 0.0, 1.0),
            body_air: bound(self.body_air, 0.0, 0.0, 1.0),
        }
    }
}

/// One-pole control smoother with per-class coefficients at [`CONTROL_RATE_HZ`].
#[derive(Debug, Clone, Copy)]
pub struct ControlState {
    current: Controls,
    alpha_param: f64,
    alpha_controller: f64,
    alpha_bend: f64,
}

#[inline]
fn alpha(tau_s: f64) -> f64 {
    (-1.0 / (CONTROL_RATE_HZ * tau_s)).exp()
}

#[inline]
fn follow(value: &mut f64, target: f64, min: f64, max: f64, alpha: f64) {
    if !target.is_finite() {
        return;
    }
    let target = target.clamp(min, max);
    let next = target + (*value - target) * alpha;
    *value = if (next - target).abs() < 1e-10 { target } else { next };
}

impl ControlState {
    pub fn new() -> Self {
        Self {
            current: Controls::DEFAULT,
            alpha_param: alpha(PARAM_TAU_S),
            alpha_controller: alpha(CONTROLLER_TAU_S),
            alpha_bend: alpha(BEND_TAU_S),
        }
    }

    /// Rebuilds the smoothing coefficients for a performance profile's smoothing scale.
    pub fn set_smoothing_scale(&mut self, scale: f64) {
        let scale = if scale.is_finite() { scale.clamp(0.25, 4.0) } else { 1.0 };
        self.alpha_param = alpha(PARAM_TAU_S * scale);
        self.alpha_controller = alpha(CONTROLLER_TAU_S * scale);
        self.alpha_bend = alpha(BEND_TAU_S * scale);
    }

    /// Snaps every current value to a sanitized `target` (device reset / parameter reset).
    pub fn snap(&mut self, target: Controls) {
        self.current = target.sanitized();
    }

    /// Advances one control tick toward `target`.
    pub fn tick(&mut self, target: &Controls) {
        let c = &mut self.current;
        let p = self.alpha_param;
        follow(&mut c.bow_force, target.bow_force, 0.05, 4.0, p);
        follow(&mut c.bow_speed, target.bow_speed, 0.02, 1.2, p);
        follow(&mut c.bridge_distance_m, target.bridge_distance_m, 0.008, 0.07, p);
        follow(&mut c.rosin, target.rosin, 0.0, 1.0, p);
        follow(&mut c.bow_noise, target.bow_noise, 0.0, 1.0, p);
        follow(&mut c.finger_pressure, target.finger_pressure, 0.0, 1.0, p);
        follow(&mut c.vibrato_depth_cents, target.vibrato_depth_cents, 0.0, 130.0, p);
        follow(&mut c.vibrato_rate, target.vibrato_rate, 3.0, 9.2, p);
        follow(&mut c.damping, target.damping, 0.0, 1.0, p);
        follow(&mut c.release_seconds, target.release_seconds, 0.02, 1.5, p);
        follow(&mut c.body, target.body, 0.0, 1.0, p);
        follow(&mut c.mute, target.mute, 0.0, 1.0, p);
        follow(&mut c.body_knock, target.body_knock, 0.0, 1.0, p);
        follow(&mut c.string_prep, target.string_prep, 0.0, 1.0, p);
        follow(&mut c.hair_tilt, target.hair_tilt, 0.0, 1.0, p);
        follow(&mut c.bow_engagement, target.bow_engagement, 0.0, 1.0, p);
        follow(&mut c.pressure_vibrato, target.pressure_vibrato, 0.0, 1.0, p);
        follow(&mut c.string_resonance, target.string_resonance, 0.0, 1.0, p);
        follow(&mut c.body_air, target.body_air, 0.0, 1.0, p);
        let ac = self.alpha_controller;
        follow(&mut c.pressure, target.pressure, 0.0, 1.0, ac);
        follow(&mut c.expression, target.expression, 0.0, 2.0, ac);
        follow(&mut c.cc74, target.cc74, 0.0, 1.0, ac);
        follow(&mut c.pitch_bend, target.pitch_bend, -1.0, 1.0, self.alpha_bend);
    }

    /// Borrowed view of the held snapshot for the inner audio loop.
    #[inline]
    pub fn controls_ref(&self) -> &Controls {
        &self.current
    }
}

impl Default for ControlState {
    fn default() -> Self {
        Self::new()
    }
}

/// Pan, volume and post-body finish smoothing at the same control rate.
#[derive(Debug, Clone, Copy)]
pub struct OutputControl {
    pub pan: f64,
    pub volume_db: f64,
    /// Linear volume gain, recomputed only on control ticks.
    pub gain: f64,
    /// Stereo pan gains, recomputed only on control ticks.
    pub left_gain: f64,
    pub right_gain: f64,
    pub mic_blend: f64,
    pub room: f64,
    pub finish: f64,
    /// Smoothed bypass/fade amount for the optional room and finish stage.
    pub post_mix: f64,
    alpha: f64,
    post_alpha: f64,
}

#[inline]
fn db_to_gain(db: f64) -> f64 {
    if db.is_finite() { 10f64.powf(db.clamp(-120.0, 36.0) / 20.0) } else { 1.0 }
}

#[inline]
fn sanitize_pan(pan: f64) -> f64 {
    if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 }
}

#[inline]
fn sanitize_volume_db(volume_db: f64) -> f64 {
    if volume_db.is_finite() { volume_db.clamp(-120.0, 36.0) } else { 0.0 }
}

impl OutputControl {
    pub fn new() -> Self {
        Self::with_values(0.0, 0.0, 0.35, 0.25, 0.5, false)
    }

    fn with_values(pan: f64, volume_db: f64, mic_blend: f64, room: f64, finish: f64, post_on: bool) -> Self {
        let post_mix = if post_on { 1.0 } else { 0.0 };
        let mut control = Self {
            pan: sanitize_pan(pan),
            volume_db: sanitize_volume_db(volume_db),
            gain: 1.0,
            left_gain: 1.0,
            right_gain: 1.0,
            mic_blend: if mic_blend.is_finite() { mic_blend.clamp(0.0, 1.0) } else { 0.35 },
            room: if room.is_finite() { room.clamp(0.0, 1.0) } else { 0.25 },
            finish: if finish.is_finite() { finish.clamp(0.0, 1.0) } else { 0.5 },
            post_mix,
            alpha: alpha(PAN_TAU_S),
            post_alpha: alpha(POST_TAU_S),
        };
        control.update_derived();
        control
    }

    #[inline]
    fn update_derived(&mut self) {
        self.gain = db_to_gain(self.volume_db);
        let pan = if self.pan.is_finite() { self.pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.left_gain = (1.0 - pan).min(1.0);
        self.right_gain = (1.0 + pan).min(1.0);
    }

    pub fn snap(&mut self, pan: f64, volume_db: f64, mic_blend: f64, room: f64, finish: f64, post_on: bool) {
        self.pan = sanitize_pan(pan);
        self.volume_db = sanitize_volume_db(volume_db);
        self.mic_blend = if mic_blend.is_finite() { mic_blend.clamp(0.0, 1.0) } else { 0.35 };
        self.room = if room.is_finite() { room.clamp(0.0, 1.0) } else { 0.25 };
        self.finish = if finish.is_finite() { finish.clamp(0.0, 1.0) } else { 0.5 };
        self.post_mix = if post_on { 1.0 } else { 0.0 };
        self.update_derived();
    }

    pub fn tick(&mut self, pan: f64, volume_db: f64, mic_blend: f64, room: f64, finish: f64, post_on: bool) {
        follow(&mut self.pan, pan, -1.0, 1.0, self.alpha);
        follow(&mut self.volume_db, volume_db, -120.0, 36.0, self.alpha);
        follow(&mut self.mic_blend, mic_blend, 0.0, 1.0, self.alpha);
        follow(&mut self.room, room, 0.0, 1.0, self.alpha);
        follow(&mut self.finish, finish, 0.0, 1.0, self.alpha);
        let post_target = if post_on { 1.0 } else { 0.0 };
        follow(&mut self.post_mix, post_target, 0.0, 1.0, self.post_alpha);
        if !post_on && self.post_mix < 1e-4 {
            self.post_mix = 0.0;
        }
        if post_on && self.post_mix > 0.9999 {
            self.post_mix = 1.0;
        }
        self.update_derived();
    }
}

impl Default for OutputControl {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_tick_smooths_toward_the_target_without_overshoot() {
        let mut state = ControlState::new();
        let mut target = Controls::DEFAULT;
        target.bow_force = 1.5;
        target.bow_speed = 0.7;
        target.hair_tilt = 0.9;
        target.body_air = 0.8;
        state.tick(&target);
        let first = state.controls_ref().bow_force;
        assert!(first > Controls::DEFAULT.bow_force && first < target.bow_force);
        assert!(state.controls_ref().hair_tilt > 0.5 && state.controls_ref().hair_tilt < 0.9);
        for _ in 0..3000 {
            state.tick(&target);
        }
        assert!((state.controls_ref().bow_force - target.bow_force).abs() < 1e-6);
        assert!((state.controls_ref().bow_speed - target.bow_speed).abs() < 1e-6);
        assert!((state.controls_ref().body_air - target.body_air).abs() < 1e-6);
    }

    #[test]
    fn non_finite_targets_are_ignored() {
        let mut state = ControlState::new();
        let mut target = Controls::DEFAULT;
        target.bow_force = f64::NAN;
        let before = state.controls_ref().bow_force;
        state.tick(&target);
        assert_eq!(state.controls_ref().bow_force, before);
    }

    #[test]
    fn post_mix_fades_between_bypass_and_active() {
        let mut output = OutputControl::new();
        output.snap(0.0, 0.0, 0.35, 0.25, 0.5, false);
        assert_eq!(output.post_mix, 0.0);
        output.tick(0.0, 0.0, 0.35, 0.25, 0.5, true);
        assert!(output.post_mix > 0.0 && output.post_mix < 1.0);
        for _ in 0..3000 {
            output.tick(0.0, 0.0, 0.35, 0.25, 0.5, true);
        }
        assert_eq!(output.post_mix, 1.0);
        for _ in 0..3000 {
            output.tick(0.0, 0.0, 0.35, 0.25, 0.5, false);
        }
        assert_eq!(output.post_mix, 0.0);
    }

    #[test]
    fn snapping_hostile_controls_keeps_the_smoothers_responsive() {
        let mut state = ControlState::new();
        let mut hostile = Controls::DEFAULT;
        hostile.bow_force = f64::NAN;
        hostile.expression = f64::INFINITY;
        hostile.bridge_distance_m = f64::NEG_INFINITY;
        state.snap(hostile);
        assert!(state.controls_ref().bow_force.is_finite());
        assert_eq!(state.controls_ref().expression, 1.0);
        assert!(state.controls_ref().bridge_distance_m.is_finite());
        let mut valid = Controls::DEFAULT;
        valid.bow_force = 1.5;
        for _ in 0..3000 {
            state.tick(&valid);
        }
        assert!((state.controls_ref().bow_force - 1.5).abs() < 1e-6);

        let mut output = OutputControl::new();
        output.snap(f64::NAN, f64::INFINITY, f64::NAN, f64::INFINITY, f64::NAN, false);
        assert!(output.pan.is_finite() && output.volume_db.is_finite());
        assert!(output.gain.is_finite() && output.left_gain.is_finite() && output.right_gain.is_finite());
        for _ in 0..3000 {
            output.tick(0.5, 6.0, 0.35, 0.25, 0.5, false);
        }
        assert!((output.pan - 0.5).abs() < 1e-6);
        assert!((output.volume_db - 6.0).abs() < 1e-6);
    }

    #[test]
    fn hostile_finite_targets_are_bounded_before_smoothing() {
        let mut state = ControlState::new();
        let mut target = Controls::DEFAULT;
        target.bow_force = f64::MAX;
        state.tick(&target);
        target.bow_force = -f64::MAX;
        state.tick(&target);
        assert!(state.controls_ref().bow_force.is_finite());
        target.bow_force = 1.5;
        for _ in 0..3_000 {
            state.tick(&target);
        }
        assert!((state.controls_ref().bow_force - 1.5).abs() < 1e-6);

        let mut output = OutputControl::new();
        output.snap(0.0, 0.0, 0.35, 0.25, 0.5, false);
        output.tick(f64::MAX, f64::MAX, f64::MAX, f64::MAX, f64::MAX, false);
        output.tick(-f64::MAX, -f64::MAX, -f64::MAX, -f64::MAX, -f64::MAX, false);
        assert!(output.pan.is_finite() && output.volume_db.is_finite());
        for _ in 0..3_000 {
            output.tick(0.5, 6.0, 0.35, 0.25, 0.5, false);
        }
        assert!((output.pan - 0.5).abs() < 1e-6);
        assert!((output.volume_db - 6.0).abs() < 1e-6);
    }

    #[test]
    fn snap_and_tick_hold_the_same_extended_volume_range() {
        for volume in [-60.0, 30.0] {
            let mut output = OutputControl::new();
            output.snap(0.0, volume, 0.35, 0.25, 0.5, false);
            assert_eq!(output.volume_db, volume);
            for _ in 0..3_000 {
                output.tick(0.0, volume, 0.35, 0.25, 0.5, false);
            }
            assert!((output.volume_db - volume).abs() < 1e-6, "{volume} moved to {}", output.volume_db);
        }
    }

    #[test]
    fn smoothing_profile_scale_changes_the_parameter_rate() {
        let mut fast = ControlState::new();
        let mut slow = ControlState::new();
        fast.set_smoothing_scale(0.5);
        slow.set_smoothing_scale(2.0);
        let mut target = Controls::DEFAULT;
        target.bow_force = 1.5;
        fast.tick(&target);
        slow.tick(&target);
        assert!(fast.controls_ref().bow_force > slow.controls_ref().bow_force);
    }
}
