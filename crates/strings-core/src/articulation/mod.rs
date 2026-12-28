// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Performance articulation state: legato, bow direction, expression smoothing and enums.
//!
//! The low-level state machine lives with the shared solver; this module owns the control-rate
//! smoothing (`ControlState`/`Controls`), the performance enums and the humanization stream.

pub mod control;
pub mod performance;

pub use control::{CONTROL_RATE_HZ, ControlState, Controls};
pub use performance::{
    Articulation, BowDirection, ExpressionSource, HarmonicMode, Humanizer, PerformanceStyle, PlayMode, ProfileTuning,
};

use crate::solver::{EXPRESSION_DEFAULT_MAX, EXPRESSION_DEFAULT_MIN, EXPRESSION_SAFE_FLOOR, Solver};

impl Solver {
    /// Selects Expression, LegatoMono or RawPhysics for future note events.
    pub fn set_play_mode(&mut self, mode: PlayMode) {
        if self.play_mode != mode {
            self.play_mode = mode;
            self.coefficients_dirty = true;
        }
    }

    /// Whether RawPhysics bypasses the expressive/performance layer.
    pub fn is_raw_physics(&self) -> bool {
        self.play_mode == PlayMode::RawPhysics
    }

    /// Enables or disables alternating down/up bow directions on new strokes.
    pub fn set_auto_bow(&mut self, on: bool) {
        self.auto_bow = on;
        if !on {
            self.bow_direction = BowDirection::Down;
            self.next_bow_direction = BowDirection::Down;
        }
    }

    /// Sets per-block performance controls (clamped, allocation-free).
    pub fn set_performance_params(
        &mut self,
        legato_time: f64,
        vibrato_delay: f64,
        attack_sharpness: f64,
        humanize: f64,
    ) {
        self.legato_time = if legato_time.is_finite() { legato_time.clamp(0.0, 0.5) } else { 0.08 };
        self.vibrato_delay = if vibrato_delay.is_finite() { vibrato_delay.clamp(0.0, 2.0) } else { 0.20 };
        self.attack_sharpness = if attack_sharpness.is_finite() { attack_sharpness.clamp(0.0, 1.0) } else { 0.55 };
        self.humanize = if humanize.is_finite() { humanize.clamp(0.0, 1.0) } else { 0.20 };
    }

    /// Sets the extra seeded stroke variation added to humanize.
    pub fn set_stroke_variation(&mut self, value: f64) {
        self.stroke_variation = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    }

    /// Selects the stroke/articulation style used for future note starts.
    pub fn set_articulation(&mut self, articulation: Articulation) {
        self.articulation = articulation;
    }

    /// Selects the live harmonic node state.
    pub fn set_harmonic_mode(&mut self, mode: HarmonicMode) {
        if self.harmonic_mode != mode {
            self.harmonic_mode = mode;
            self.coefficients_dirty = true;
        }
    }

    /// Sets the rolled-chord delay, milliseconds (0 bypasses rolling).
    pub fn set_chord_roll_ms(&mut self, milliseconds: f64) {
        let roll = if milliseconds.is_finite() { milliseconds.clamp(0.0, 120.0) / 1000.0 } else { 0.0 };
        if (roll - self.chord_roll_s).abs() <= 1e-9 {
            return;
        }
        self.chord_roll_s = roll;
        self.roll_group_time = -1.0e9;
        self.roll_index = 0;
        if roll <= 1e-6 {
            for pending in &mut self.pending {
                if pending.active {
                    pending.delay_left = 0.0;
                }
            }
        }
    }

    /// Selects the performance profile tuning smoothing, vibrato coupling, noise and resonance.
    pub fn set_performance_profile(&mut self, profile: PerformanceStyle) {
        if self.performance_profile == profile {
            return;
        }
        self.performance_profile = profile;
        let tuning = profile.tuning();
        self.set_smoothing_scale(tuning.smoothing_scale);
        self.vibrato_coupling_scale = tuning.vibrato_coupling_scale.clamp(0.0, 4.0);
        self.bow_noise_floor = tuning.bow_noise_floor.clamp(0.0, 1.0);
        self.resonance_balance = tuning.resonance_balance.clamp(0.0, 4.0);
        self.refresh_rate_constants();
        self.coefficients_dirty = true;
    }

    /// Scales the physical solver's time constants (0.25..=4.0).
    pub fn set_smoothing_scale(&mut self, scale: f64) {
        self.smoothing_scale = if scale.is_finite() { scale.clamp(0.25, 4.0) } else { 1.0 };
        self.refresh_rate_constants();
        self.coefficients_dirty = true;
    }

    /// Sets the physical bow-energy range (fractions of base Bow Speed) mapped from the
    /// player-facing 0..100% expression control. Both ends stay at or above the safe floor.
    pub fn set_expression_range(&mut self, min: f64, max: f64) {
        let low = if min.is_finite() { min.clamp(EXPRESSION_SAFE_FLOOR, 1.0) } else { EXPRESSION_DEFAULT_MIN };
        let high = if max.is_finite() { max.clamp(EXPRESSION_SAFE_FLOOR, 1.0) } else { EXPRESSION_DEFAULT_MAX };
        self.expression_min = low;
        self.expression_max = high.max(low);
    }

    #[inline]
    pub(crate) fn physical_expression(&self, expression: f64) -> f64 {
        let value = if expression.is_finite() { expression.clamp(0.0, 2.0) } else { 1.0 };
        if value <= 1.0 {
            self.expression_min + (self.expression_max - self.expression_min) * value
        } else {
            // Legacy extension above 100% keeps the sanitized 0..200% control range.
            self.expression_max + (value - 1.0)
        }
    }

    /// Sets transition/glide parameters (clamped, allocation-free).
    pub fn set_transition_params(
        &mut self,
        bow_reversal: f64,
        shift_feathering: f64,
        string_crossing_dip: f64,
        legato_threshold_ms: f64,
    ) {
        self.bow_reversal_time = if bow_reversal.is_finite() { bow_reversal.clamp(0.0, 0.08) } else { 0.02 };
        self.shift_feathering = if shift_feathering.is_finite() { shift_feathering.clamp(0.0, 1.0) } else { 0.35 };
        self.string_crossing_dip =
            if string_crossing_dip.is_finite() { string_crossing_dip.clamp(0.0, 1.0) } else { 0.35 };
        self.legato_threshold_s =
            if legato_threshold_ms.is_finite() { legato_threshold_ms.clamp(0.0, 250.0) / 1000.0 } else { 0.03 };
    }
}
