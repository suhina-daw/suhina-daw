// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-sample exponential ADSR envelope for subtractive voices.
//!
//! Attack rises with a squared ease-out from the level the gate started at; decay and release
//! follow an exponential curve normalized to arrive exactly at the target at the end of the
//! stage. All settings are bounded on every call and non-finite sample rates fall back to 48 kHz.

/// The stage an [`Adsr`] is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdsrStage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// A per-sample exponential ADSR envelope, idle by default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Adsr {
    stage: AdsrStage,
    value: f64,
    from: f64,
    progress: f64,
}

const EXP_DECAY: f64 = 5.0;

fn clamped_time(seconds: f64, minimum: f64) -> f64 {
    if seconds.is_finite() { seconds.clamp(minimum, 60.0) } else { minimum }
}

fn clamped_sustain(value: f64) -> f64 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

fn normalized_exponential(progress: f64) -> f64 {
    let end = (-EXP_DECAY).exp();
    ((progress * -EXP_DECAY).exp() - end) / (1.0 - end)
}

impl Adsr {
    /// Starts the attack from the current level.
    pub fn gate_on(&mut self) {
        if self.stage == AdsrStage::Idle {
            self.value = 0.0;
        }
        self.from = self.value;
        self.progress = 0.0;
        self.stage = AdsrStage::Attack;
    }

    /// Starts the release from the current level; does nothing when idle or already releasing.
    pub fn gate_off(&mut self) {
        if matches!(self.stage, AdsrStage::Idle | AdsrStage::Release) {
            return;
        }
        self.from = self.value;
        self.progress = 0.0;
        self.stage = AdsrStage::Release;
    }

    /// Silences the envelope immediately.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The level of the last processed sample.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The stage it is in.
    pub fn stage(&self) -> AdsrStage {
        self.stage
    }

    /// Whether the envelope has finished its release or has not started.
    pub fn is_idle(&self) -> bool {
        self.stage == AdsrStage::Idle
    }

    /// Advances one sample with the given stage settings.
    #[inline]
    pub fn next(&mut self, attack: f64, decay: f64, sustain: f64, release: f64, sample_rate: f64) -> f64 {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        let sustain = clamped_sustain(sustain);
        match self.stage {
            AdsrStage::Idle => {
                self.value = 0.0;
            }
            AdsrStage::Attack => {
                let time = clamped_time(attack, 0.0005);
                self.progress = (self.progress + 1.0 / (time * sr)).min(1.0);
                let shaped = 1.0 - (1.0 - self.progress) * (1.0 - self.progress);
                self.value = self.from + (1.0 - self.from) * shaped;
                if self.progress >= 1.0 - 1e-9 {
                    self.progress = 1.0;
                    self.value = 1.0;
                    self.from = 1.0;
                    self.progress = 0.0;
                    self.stage = AdsrStage::Decay;
                }
            }
            AdsrStage::Decay => {
                let time = clamped_time(decay, 0.0005);
                self.progress = (self.progress + 1.0 / (time * sr)).min(1.0);
                let curve = normalized_exponential(self.progress);
                self.value = sustain + (self.from - sustain) * curve;
                if self.progress >= 1.0 - 1e-9 {
                    self.progress = 1.0;
                    self.value = sustain;
                    self.progress = 0.0;
                    self.stage = AdsrStage::Sustain;
                }
            }
            AdsrStage::Sustain => {
                self.value = sustain;
            }
            AdsrStage::Release => {
                let time = clamped_time(release, 0.001);
                self.progress = (self.progress + 1.0 / (time * sr)).min(1.0);
                let curve = normalized_exponential(self.progress);
                self.value = self.from * curve;
                if self.progress >= 1.0 - 1e-9 {
                    self.progress = 1.0;
                    self.value = 0.0;
                    self.from = 0.0;
                    self.progress = 0.0;
                    self.stage = AdsrStage::Idle;
                }
            }
        }
        if self.value.is_finite() {
            self.value
        } else {
            self.value = 0.0;
            0.0
        }
    }
}

/// The Cycling Envelope waveform at `phase` (0..1): a looped rise, optional plateau at the top
/// and fall. `tilt` moves the midpoint and bends the slopes at its extremes, 0.5 being a
/// symmetric triangle; `hold` inserts a plateau of up to half the cycle. Values stay in 0..1.
pub fn cycling(tilt: f64, hold: f64, phase: f64) -> f64 {
    if !phase.is_finite() {
        return 0.0;
    }
    let phase = phase.rem_euclid(1.0);
    let tilt = if tilt.is_finite() { tilt.clamp(0.0, 1.0) } else { 0.5 };
    let hold = if hold.is_finite() { hold.clamp(0.0, 1.0) } else { 0.0 };
    let rising_share = 0.1 + 0.8 * tilt;
    let plateau = 0.5 * hold;
    let moving = 1.0 - plateau;
    let rise = rising_share * moving;
    let fall = (1.0 - rising_share) * moving;
    if phase < rise {
        let x = phase / rise.max(1e-9);
        let power = 1.0 + 4.0 * (0.5 - tilt).max(0.0);
        1.0 - (1.0 - x).powf(power)
    } else if phase < rise + plateau {
        1.0
    } else {
        let x = ((phase - rise - plateau) / fall.max(1e-9)).clamp(0.0, 1.0);
        let power = 1.0 + 4.0 * (tilt - 0.5).max(0.0);
        (1.0 - x).powf(power)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn attack_decay_sustain_and_release_reach_their_targets_on_time() {
        let mut env = Adsr::default();
        env.gate_on();
        let attack = 0.01;
        let decay = 0.02;
        let sustain = 0.4;
        let mut peak = 0.0f64;
        for _ in 0..(attack * SR).round() as usize {
            peak = peak.max(env.next(attack, decay, sustain, 0.05, SR));
        }
        assert!((peak - 1.0).abs() < 1e-6, "attack peaked at {peak}");
        for _ in 0..(decay * SR).round() as usize {
            env.next(attack, decay, sustain, 0.05, SR);
        }
        assert!((env.value() - sustain).abs() < 1e-6, "decay landed at {}", env.value());
        env.gate_off();
        let release = 0.05;
        for _ in 0..(release * SR).round() as usize {
            env.next(attack, decay, sustain, release, SR);
        }
        assert!(env.is_idle());
        assert_eq!(env.value(), 0.0);
    }

    #[test]
    fn curves_are_exponential_and_monotonic() {
        let mut env = Adsr::default();
        env.gate_on();
        for _ in 0..4_800 {
            env.next(0.001, 5.0, 0.5, 0.1, SR);
        }
        // Release during decay captures the current level; half-time value is above linear.
        env.gate_off();
        let start = env.value();
        let mut half = 0.0;
        for n in 0..(0.05 * SR).round() as usize {
            let v = env.next(0.001, 0.2, 0.0, 0.1, SR);
            if n == (0.025 * SR).round() as usize - 1 {
                half = v;
            }
            assert!(v <= start + 1e-12);
        }
        assert!(half / start > 0.0 && half / start < 0.3, "exponential release shape: {}", half / start);
    }

    #[test]
    fn cycling_envelope_rises_holds_and_falls() {
        assert!((cycling(0.5, 0.0, 0.0) - 0.0).abs() < 1e-12);
        assert!((cycling(0.5, 0.0, 0.5) - 1.0).abs() < 1e-12);
        assert!((cycling(0.5, 0.0, 0.25) - 0.5).abs() < 1e-12);
        assert!((cycling(1.0, 0.0, 0.45) - 0.5).abs() < 1e-12, "long rise reaches halfway");
        assert!((cycling(1.0, 0.0, 0.95) - 0.125).abs() < 1e-9, "fast fall after a long rise");
        assert!((cycling(0.0, 0.0, 0.05) - 0.875).abs() < 1e-9, "fast rise then a long fall");
        let mut saw_hold = 0usize;
        for n in 0..100 {
            let v = cycling(0.5, 1.0, n as f64 / 100.0);
            if (v - 1.0).abs() < 1e-12 {
                saw_hold += 1;
            }
            assert!((0.0..=1.0).contains(&v));
        }
        assert!(saw_hold >= 49, "hold plateau covered {saw_hold} points");
        for value in [f64::NAN, f64::INFINITY, -1e9, 1e9] {
            let v = cycling(value, value, value);
            assert!(v.is_finite() && (0.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn hostile_settings_stay_bounded() {
        let mut env = Adsr::default();
        env.gate_on();
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 1e12] {
            let v = env.next(value, value, value, value, value);
            assert!(v.is_finite() && (0.0..=1.0).contains(&v), "{value}: {v}");
        }
    }
}
