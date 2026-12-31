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
        // The burst phase can sit below the floor after `configure` lengthens the spacing, while
        // a later burst will restore it to full level; only the final tail may clear `active`.
        if self.in_tail && self.level < FLOOR {
            self.level = 0.0;
            self.active = false;
        }
        self.level
    }

    /// Whether the envelope is still above the floor or has bursts left to fire.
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
#[path = "envelope_tests.rs"]
mod tests;
