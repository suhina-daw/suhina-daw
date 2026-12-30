// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exponential decay and burst envelopes for one-shot voices: a decay reaches -60 dB of its
//! trigger level after its decay time, and a burst envelope retriggers that level a set number
//! of times before decaying with its tail.

use super::{finite_or, usable_rate};

/// Most bursts a [`BurstEnvelope`] schedules, including the first at the trigger.
pub const MAX_BURSTS: u8 = 6;
/// Natural logarithm of 1000: the decay to -60 dB.
const LN_1000: f64 = 6.907_755_278_982_137;
/// Level below which an envelope is silent and stops (about -100 dB).
const FLOOR: f64 = 1e-5;
/// Longest decay an envelope follows, in seconds.
const MAX_DECAY: f64 = 60.0;
/// Shortest decay, so a hostile value still decays.
const MIN_DECAY: f64 = 1e-4;
const FALLBACK_DECAY: f64 = 0.2;

/// The per-sample multiplier that falls by 60 dB in `decay_seconds` at `sample_rate`.
///
/// `decay_seconds` is limited to 0.1 ms … 60 s (0.2 s when not finite) and `sample_rate` falls
/// back to 48 kHz when it is not a positive finite rate up to 384 kHz.
pub fn decay_coefficient(decay_seconds: f64, sample_rate: f64) -> f64 {
    let rate = usable_rate(sample_rate);
    let decay = finite_or(decay_seconds, (MIN_DECAY, MAX_DECAY), FALLBACK_DECAY);
    (-LN_1000 / (decay * rate)).exp()
}

/// A retriggerable exponential decay, 1 at the trigger and falling to -60 dB after the configured
/// decay time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecayEnvelope {
    level: f64,
    coefficient: f64,
    active: bool,
}

impl Default for DecayEnvelope {
    fn default() -> Self {
        Self::new()
    }
}

impl DecayEnvelope {
    /// A silent envelope configured for an unrelated default decay; call [`Self::set_decay`].
    pub fn new() -> Self {
        Self { level: 0.0, coefficient: decay_coefficient(FALLBACK_DECAY, 48_000.0), active: false }
    }

    /// Sets how long one decay takes to fall by 60 dB.
    pub fn set_decay(&mut self, decay_seconds: f64, sample_rate: f64) {
        self.coefficient = decay_coefficient(decay_seconds, sample_rate);
    }

    /// Restarts the decay at full level.
    pub fn trigger(&mut self) {
        self.level = 1.0;
        self.active = true;
    }

    /// Advances one sample and returns its level.
    #[inline]
    pub fn next_sample(&mut self) -> f64 {
        if !self.active {
            return 0.0;
        }
        self.level *= self.coefficient;
        if self.level < FLOOR {
            self.level = 0.0;
            self.active = false;
        }
        self.level
    }

    /// Whether the decay is still above the floor.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The current level.
    pub fn level(&self) -> f64 {
        self.level
    }

    /// Silences the envelope and keeps its configured decay.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.active = false;
    }
}

/// A burst envelope: `bursts` attacks spaced `spacing` seconds apart (the first at the trigger),
/// each decaying to -60 dB in one spacing, followed by an exponential tail decaying to -60 dB in
/// `tail_seconds`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BurstEnvelope {
    level: f64,
    active: bool,
    in_tail: bool,
    bursts_left: u8,
    /// Frames elapsed since the last burst, counted from 1 after the sample that started it.
    since_burst: u32,
    spacing_frames: u32,
    burst_coefficient: f64,
    tail_coefficient: f64,
}

impl Default for BurstEnvelope {
    fn default() -> Self {
        Self::new()
    }
}

impl BurstEnvelope {
    /// A silent envelope with default timing; call [`Self::configure`] before triggering.
    pub fn new() -> Self {
        Self {
            level: 0.0,
            active: false,
            in_tail: false,
            bursts_left: 0,
            since_burst: 0,
            spacing_frames: 1,
            burst_coefficient: decay_coefficient(0.01, 48_000.0),
            tail_coefficient: decay_coefficient(FALLBACK_DECAY, 48_000.0),
        }
    }

    /// Sets the burst spacing and the tail decay, in seconds, and the rate they are counted at.
    /// A running burst phase keeps its elapsed time since the last burst and schedules the next
    /// burst against the new spacing.
    pub fn configure(&mut self, spacing_seconds: f64, tail_seconds: f64, sample_rate: f64) {
        let rate = usable_rate(sample_rate);
        let spacing = finite_or(spacing_seconds, (MIN_DECAY, 10.0), 0.01);
        let tail = finite_or(tail_seconds, (MIN_DECAY, MAX_DECAY), FALLBACK_DECAY);
        let frames = (spacing * rate).round();
        self.spacing_frames =
            if frames.is_finite() && frames >= 1.0 { frames.min(f64::from(u32::MAX)) as u32 } else { 1 };
        self.burst_coefficient = decay_coefficient(spacing, rate);
        self.tail_coefficient = decay_coefficient(tail, rate);
    }

    /// Starts the envelope with `bursts` attacks, from 1 to [`MAX_BURSTS`].
    pub fn trigger(&mut self, bursts: u8) {
        let bursts = bursts.clamp(1, MAX_BURSTS);
        self.level = 1.0;
        self.active = true;
        self.bursts_left = bursts - 1;
        self.in_tail = bursts == 1;
        self.since_burst = 0;
    }

    /// Advances one sample and returns its level.
    #[inline]
    pub fn next_sample(&mut self) -> f64 {
        if !self.active {
            return 0.0;
        }
        if !self.in_tail {
            if self.since_burst >= self.spacing_frames {
                self.level = 1.0;
                // The burst sample itself is the first frame of the new spacing interval.
                self.since_burst = 1;
                if self.bursts_left > 1 {
                    self.bursts_left -= 1;
                } else {
                    self.bursts_left = 0;
                    self.in_tail = true;
                }
            } else {
                self.since_burst = self.since_burst.saturating_add(1);
            }
        }
        self.level *= if self.in_tail { self.tail_coefficient } else { self.burst_coefficient };
        if self.level < FLOOR {
            self.level = 0.0;
            self.active = false;
        }
        self.level
    }

    /// Whether the envelope is still above the floor.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The current level.
    pub fn level(&self) -> f64 {
        self.level
    }

    /// Silences the envelope and keeps its configured timing.
    pub fn reset(&mut self) {
        self.level = 0.0;
        self.active = false;
        self.in_tail = false;
        self.bursts_left = 0;
        self.since_burst = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn a_decay_falls_60_db_in_its_decay_time_and_stops() {
        let mut env = DecayEnvelope::new();
        env.set_decay(0.1, SR);
        env.trigger();
        let frames = (0.1 * SR).round() as usize;
        let mut level = 0.0;
        for _ in 0..frames {
            level = env.next_sample();
        }
        let db = 20.0 * level.log10();
        assert!((db + 60.0).abs() < 0.1, "{db} dB after the decay time");
        assert!(env.is_active(), "still above -100 dB");
        let mut extra = 0;
        while env.is_active() {
            level = env.next_sample();
            extra += 1;
            assert!(extra < 2 * frames + 10, "a decay to -100 dB takes about 1.7 times as long");
        }
        assert_eq!(level, 0.0);
        assert_eq!(env.next_sample(), 0.0);
    }

    #[test]
    fn retriggering_restarts_at_full_level_and_reset_keeps_the_decay() {
        let mut env = DecayEnvelope::new();
        env.set_decay(0.05, SR);
        env.trigger();
        for _ in 0..2_000 {
            let _ = env.next_sample();
        }
        assert!(env.level() < 0.01);
        env.trigger();
        assert_eq!(env.level(), 1.0, "trigger sets the start level");
        assert!(env.next_sample() > 0.99);
        env.reset();
        assert!(!env.is_active());
        assert_eq!(env.next_sample(), 0.0);
        env.trigger();
        let after_reset = env.next_sample();
        let mut fresh = DecayEnvelope::new();
        fresh.set_decay(0.05, SR);
        fresh.trigger();
        assert_eq!(after_reset, fresh.next_sample(), "reset kept the decay time");
    }

    #[test]
    fn a_burst_envelope_retriggers_the_set_number_of_times_then_decays() {
        let mut env = BurstEnvelope::new();
        env.configure(0.01, 0.05, SR);
        env.trigger(3);
        let spacing = 480usize;
        let mut peaks = Vec::new();
        let mut last = 0.0_f64;
        let mut samples = vec![0.0_f64; 4 * spacing + 4_800];
        for (i, sample) in samples.iter_mut().enumerate() {
            *sample = env.next_sample();
            // A burst attack jumps from the decayed tail to near full level.
            if *sample > 0.5 && last < 0.5 {
                peaks.push(i);
            }
            last = *sample;
        }
        assert_eq!(peaks, vec![0, spacing, 2 * spacing], "peaks {peaks:?}");
        let tail_start = 2 * spacing;
        // The tail falls -60 dB over its own 50 ms (2400 frames).
        let at_tail = samples[tail_start + 2400 - 1];
        let db = 20.0 * at_tail.log10();
        assert!(db < -59.0 && db > -61.0, "{db} dB after the tail");
    }

    #[test]
    fn one_burst_decays_with_the_tail_from_the_start() {
        let mut env = BurstEnvelope::new();
        env.configure(0.01, 0.02, SR);
        env.trigger(1);
        let mut last = 0.0;
        for i in 0..(0.02 * SR) as usize {
            last = env.next_sample();
            if i > 5 {
                assert!(last < 0.99, "no second burst at sample {i}: {last}");
            }
        }
        let db = 20.0 * last.log10();
        assert!((db + 60.0).abs() < 0.2, "{db} dB after one tail");
    }

    #[test]
    fn changing_spacing_during_bursts_reschedules_without_losing_them() {
        let mut env = BurstEnvelope::new();
        env.configure(0.01, 0.05, SR);
        env.trigger(3);
        let mut samples = vec![0.0_f64; 2_400];
        for sample in &mut samples[..240] {
            *sample = env.next_sample();
        }
        // Shorten the spacing mid-burst: the next burst must not be lost in the shorter decay.
        env.configure(0.002, 0.05, SR);
        for sample in &mut samples[240..] {
            *sample = env.next_sample();
        }
        let mut peaks = Vec::new();
        let mut last = 0.0_f64;
        for (i, &sample) in samples.iter().enumerate() {
            if sample > 0.5 && last < 0.5 {
                peaks.push(i);
            }
            last = sample;
        }
        assert_eq!(peaks.len(), 3, "three bursts fire after shortening spacing: {peaks:?}");
        assert_eq!(peaks[0], 0);
        assert_eq!(peaks[1], 240, "the overdue burst follows the shortened spacing at once");
        assert_eq!(peaks[2] - peaks[1], 96, "the next burst is spaced by 2 ms (96 frames): {peaks:?}");

        // Lengthening spacing while the burst phase runs waits for the new spacing from the
        // previous burst instead of firing at the old remainder.
        let mut env = BurstEnvelope::new();
        env.configure(0.01, 0.05, SR);
        env.trigger(2);
        let mut peaks = Vec::new();
        let mut last = 0.0_f64;
        for i in 0..2_000 {
            if i == 240 {
                env.configure(0.03, 0.05, SR);
            }
            let sample = env.next_sample();
            if sample > 0.5 && last < 0.5 {
                peaks.push(i);
            }
            last = sample;
        }
        assert_eq!(peaks, vec![0, 1_440], "two bursts, the second after the longer spacing");
    }

    #[test]
    fn huge_finite_sample_rates_fall_back_to_48_khz() {
        let mut env = DecayEnvelope::new();
        env.set_decay(0.02, 1e18);
        env.trigger();
        let mut last = 0.0;
        for _ in 0..6_000 {
            last = env.next_sample();
        }
        assert!(!env.is_active(), "a huge rate still decays to silence: {last}");
        let mut fast = BurstEnvelope::new();
        fast.configure(0.01, 0.05, 1e18);
        fast.trigger(3);
        let mut normal = BurstEnvelope::new();
        normal.configure(0.01, 0.05, SR);
        normal.trigger(3);
        for frame in 0..5_000 {
            assert_eq!(fast.next_sample(), normal.next_sample(), "frame {frame}");
        }
        assert_eq!(decay_coefficient(0.2, 1e18), decay_coefficient(0.2, SR));
    }

    #[test]
    fn hostile_values_stay_finite_and_quiet_in_the_end() {
        for (spacing, tail, bursts) in
            [(f64::NAN, f64::NAN, 0u8), (f64::INFINITY, -f64::INFINITY, 255), (-1.0, 0.0, 3), (1e300, 1e300, 6)]
        {
            let mut env = BurstEnvelope::new();
            env.configure(spacing, tail, f64::NAN);
            env.trigger(bursts);
            for _ in 0..4_800 {
                let value = env.next_sample();
                assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{spacing} {tail} {bursts}: {value}");
            }
        }
        // Non-finite timing falls back to a default that still decays to silence.
        let mut env = BurstEnvelope::new();
        env.configure(f64::NAN, f64::NAN, f64::NAN);
        env.trigger(0);
        for _ in 0..20_000 {
            let value = env.next_sample();
            assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{value}");
        }
        assert!(!env.is_active());
        let mut env = DecayEnvelope::new();
        env.set_decay(f64::NAN, f64::NAN);
        env.trigger();
        for _ in 0..200_000 {
            let value = env.next_sample();
            assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{value}");
        }
        assert!(!env.is_active());
        let coefficient = decay_coefficient(f64::NAN, 0.0);
        assert!(coefficient > 0.0 && coefficient < 1.0, "{coefficient}");
    }
}
