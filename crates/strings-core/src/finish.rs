// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared optional post-body finish: near/far mic blend, compact early-reflection room and tone
//! tilt for bowed-string devices.
//!
//! All delay storage is allocated in [`FinishStage::prepare`] (off the audio thread); processing
//! is allocation-free. The stage is skipped entirely while the wrapper's `post_mix` is zero, so
//! leaving Room / Finish off costs no per-sample work and keeps the dry render unchanged.

use std::f64::consts::TAU;

use suhina_dsp::DelayLine;

use crate::profile::CharacterProfile;
use crate::solver::fastmath;

/// Far-mic attenuation relative to the near signal.
const FAR_GAIN: f64 = 0.45;
/// Room reflection gain, so the Room knob's lower settings are still clearly audible.
const ROOM_GAIN: f64 = 2.0;
/// Damping corner of the room feedback, Hz.
const ROOM_DAMP_HZ: f64 = 2_800.0;

/// Stereo post-body finish state for one device at the host sample rate.
pub struct FinishStage {
    character: CharacterProfile,
    line_l: DelayLine,
    line_r: DelayLine,
    tap_early_l: usize,
    tap_early_r: usize,
    tap_late_l: usize,
    tap_late_r: usize,
    far_alpha: f64,
    finish_alpha: f64,
    damp_alpha: f64,
    far_l: f64,
    far_r: f64,
    tone_l: f64,
    tone_r: f64,
    damp_l: f64,
    damp_r: f64,
}

impl FinishStage {
    /// Builds the stage for `sample_rate` and `character` (allocates the delay buffers).
    pub fn new(sample_rate: f64, character: CharacterProfile) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        let mut stage = Self {
            character,
            line_l: DelayLine::new(64),
            line_r: DelayLine::new(64),
            tap_early_l: 1,
            tap_early_r: 1,
            tap_late_l: 1,
            tap_late_r: 1,
            far_alpha: 0.0,
            finish_alpha: 0.0,
            damp_alpha: 0.0,
            far_l: 0.0,
            far_r: 0.0,
            tone_l: 0.0,
            tone_r: 0.0,
            damp_l: 0.0,
            damp_r: 0.0,
        };
        stage.prepare(sr, character);
        stage
    }

    /// Rebuilds rate-dependent delay lengths and coefficients, clearing the tail.
    pub fn prepare(&mut self, sample_rate: f64, character: CharacterProfile) {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        self.character = character;
        let max_seconds = character
            .finish_max_room_s
            .max(character.finish_early_l_s)
            .max(character.finish_early_r_s)
            .max(character.finish_late_l_s)
            .max(character.finish_late_r_s);
        let max_frames = ((max_seconds * sr).ceil() as usize).max(64);
        self.line_l = DelayLine::new(max_frames);
        self.line_r = DelayLine::new(max_frames);
        let capacity = self.line_l.capacity();
        let frames = |seconds: f64| ((seconds * sr).round() as usize).clamp(1, capacity.max(1.0) as usize);
        self.tap_early_l = frames(character.finish_early_l_s);
        self.tap_early_r = frames(character.finish_early_r_s);
        self.tap_late_l = frames(character.finish_late_l_s);
        self.tap_late_r = frames(character.finish_late_r_s);
        self.far_alpha = 1.0 - (-TAU * character.finish_mic_far_corner_hz / sr).exp();
        self.finish_alpha = 1.0 - (-TAU * character.finish_tone_corner_hz / sr).exp();
        self.damp_alpha = 1.0 - (-TAU * ROOM_DAMP_HZ / sr).exp();
        self.reset();
    }

    /// Clears the room lines and filter memories without allocating.
    pub fn reset(&mut self) {
        self.line_l.clear();
        self.line_r.clear();
        self.far_l = 0.0;
        self.far_r = 0.0;
        self.tone_l = 0.0;
        self.tone_r = 0.0;
        self.damp_l = 0.0;
        self.damp_r = 0.0;
    }

    /// Processes one stereo frame with smoothed controls and a dry/wet `mix` (0 bypass, 1 full).
    #[inline]
    pub fn process(&mut self, left: f64, right: f64, mic_blend: f64, room: f64, finish: f64, mix: f64) -> (f64, f64) {
        let mix = if mix.is_finite() { mix.clamp(0.0, 1.0) } else { 0.0 };
        if mix <= 0.0 {
            return (left, right);
        }
        let left = if left.is_finite() { left } else { 0.0 };
        let right = if right.is_finite() { right } else { 0.0 };
        // Square-root tapers make the moderate default Mic Blend and Room settings clearly
        // audible when the stage is switched in.
        let mic = (if mic_blend.is_finite() { mic_blend } else { 0.35 }).clamp(0.0, 1.0).sqrt();
        let room = (if room.is_finite() { room } else { 0.25 }).clamp(0.0, 1.0).sqrt();
        let finish = if finish.is_finite() { finish.clamp(0.0, 1.0) } else { 0.5 };

        // Near/far microphone balance: far darkens and lowers the direct signal.
        self.far_l += self.far_alpha * (left - self.far_l);
        self.far_r += self.far_alpha * (right - self.far_r);
        if self.far_l.abs() < 1e-24 {
            self.far_l = 0.0;
        }
        if self.far_r.abs() < 1e-24 {
            self.far_r = 0.0;
        }
        let direct_l = left * (1.0 - mic) + self.far_l * FAR_GAIN * mic;
        let direct_r = right * (1.0 - mic) + self.far_r * FAR_GAIN * mic;

        // Read the early and late taps before pushing this frame into the room lines.
        let early_l = f64::from(self.line_l.read(self.tap_early_l));
        let early_r = f64::from(self.line_r.read(self.tap_early_r));
        let late_l = f64::from(self.line_l.read(self.tap_late_l));
        let late_r = f64::from(self.line_r.read(self.tap_late_r));
        self.damp_l += self.damp_alpha * (late_l - self.damp_l);
        self.damp_r += self.damp_alpha * (late_r - self.damp_r);
        if self.damp_l.abs() < 1e-24 {
            self.damp_l = 0.0;
        }
        if self.damp_r.abs() < 1e-24 {
            self.damp_r = 0.0;
        }
        let feed_l = direct_l * 0.42 + direct_r * 0.14;
        let feed_r = direct_r * 0.42 + direct_l * 0.14;
        let feedback = self.character.finish_room_feedback;
        self.line_l.push((feed_l + self.damp_l * feedback) as f32);
        self.line_r.push((feed_r + self.damp_r * feedback) as f32);
        let room_gain = room * ROOM_GAIN;
        let wet_l = room_gain * (early_l * 0.50 + late_l * 0.26 + early_r * 0.12);
        let wet_r = room_gain * (early_r * 0.50 + late_r * 0.26 + early_l * 0.12);
        let mixed_l = direct_l + wet_l;
        let mixed_r = direct_r + wet_r;

        // Output tone tilt: dark below 0.5, bright above, neutral at 0.5.
        let tilt = (finish - 0.5) * 2.0;
        let tilt = tilt * self.character.finish_tilt_octaves;
        let low_gain = fastmath::exp2(-tilt);
        let high_gain = fastmath::exp2(tilt);
        self.tone_l += self.finish_alpha * (mixed_l - self.tone_l);
        self.tone_r += self.finish_alpha * (mixed_r - self.tone_r);
        if self.tone_l.abs() < 1e-24 {
            self.tone_l = 0.0;
        }
        if self.tone_r.abs() < 1e-24 {
            self.tone_r = 0.0;
        }
        let out_l = self.tone_l * low_gain + (mixed_l - self.tone_l) * high_gain;
        let out_r = self.tone_r * low_gain + (mixed_r - self.tone_r) * high_gain;
        (left + (out_l - left) * mix, right + (out_r - right) * mix)
    }
}

impl Default for FinishStage {
    fn default() -> Self {
        let character = CharacterProfile::default();
        Self::new(48_000.0, character)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_mix_is_an_exact_bypass() {
        let character = CharacterProfile::default();
        let mut stage = FinishStage::new(48_000.0, character);
        for n in 0..128 {
            let x = (n as f64 * 0.07).sin() * 0.5;
            let (l, r) = stage.process(x, -x * 0.5, 0.35, 0.25, 0.8, 0.0);
            assert_eq!((l, r), (x, -x * 0.5));
        }
    }

    #[test]
    fn tap_times_beyond_the_room_reservation_still_fit_the_delay_lines() {
        let character = CharacterProfile {
            finish_max_room_s: 0.02,
            finish_early_l_s: 0.08,
            finish_late_r_s: 0.08,
            ..CharacterProfile::default()
        };
        let stage = FinishStage::new(48_000.0, character);
        assert!(
            stage.line_l.capacity() >= 48_000.0 * 0.08 - 1.0,
            "early tap was clamped to {} frames",
            stage.tap_early_l
        );
        assert!(
            stage.tap_early_l >= 3_840 && stage.tap_late_r >= 3_840,
            "80 ms taps became {} and {} frames",
            stage.tap_early_l,
            stage.tap_late_r
        );
    }

    #[test]
    fn room_feeds_stereo_reflections_and_finish_tilts_highs() {
        let character = CharacterProfile::default();
        let mut dry = FinishStage::new(48_000.0, character);
        let mut wet = FinishStage::new(48_000.0, character);
        let mut neutral = FinishStage::new(48_000.0, character);
        let mut bright = FinishStage::new(48_000.0, character);
        let mut room_tail = 0.0f64;
        let mut neutral_high = 0.0f64;
        let mut bright_high = 0.0f64;
        let mut prev_neutral = 0.0;
        let mut prev_bright = 0.0;
        for n in 0..4_800 {
            let x = if n < 240 { (n as f64 * 0.12).sin() * 0.4 } else { 0.0 };
            let (dl, _) = dry.process(x, x, 0.0, 0.0, 0.5, 1.0);
            let (wl, wr) = wet.process(x, x, 0.6, 0.7, 0.85, 1.0);
            assert!(wl.is_finite() && wr.is_finite());
            if n > 1_200 {
                room_tail = room_tail.max(wl.abs().max(wr.abs()));
                assert!(dl.abs() < 1e-12);
            }
            let (nl, _) = neutral.process(x, x, 0.0, 0.0, 0.5, 1.0);
            let (bl, _) = bright.process(x, x, 0.0, 0.0, 0.9, 1.0);
            neutral_high = neutral_high.max((nl - prev_neutral).abs());
            bright_high = bright_high.max((bl - prev_bright).abs());
            prev_neutral = nl;
            prev_bright = bl;
        }
        assert!(room_tail > 1e-5, "room tail {room_tail}");
        assert!(bright_high > neutral_high * 1.05, "tilt did not brighten: {bright_high} vs {neutral_high}");
    }
}
