// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Polyphonic voice, string-slot and note-lifetime state plus quality tiers.
//!
//! Voice identities and expression values are core-native so this crate has no dependency on
//! the device host API; device wrappers translate their IDs and events at the boundary.

use std::num::NonZeroU64;

use crate::articulation::performance::Articulation;

pub use crate::profile::{QualityLevel, QualityProfile, QualityTier};

/// Core-native identity of one identified note occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoteId {
    origin: NonZeroU64,
    serial: NonZeroU64,
}

impl NoteId {
    pub const fn from_parts(origin: u64, serial: u64) -> Option<Self> {
        match (NonZeroU64::new(origin), NonZeroU64::new(serial)) {
            (Some(origin), Some(serial)) => Some(Self { origin, serial }),
            _ => None,
        }
    }

    pub const fn origin(self) -> u64 {
        self.origin.get()
    }

    pub const fn serial(self) -> u64 {
        self.serial.get()
    }
}

/// Per-note expression dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteExpressionKind {
    Pitch,
    Pressure,
    Timbre,
}

impl NoteExpressionKind {
    pub fn normalize(self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        Some(match self {
            Self::Pitch => value.clamp(-256.0, 256.0),
            Self::Pressure | Self::Timbre => value.clamp(0.0, 1.0),
        })
    }
}

/// Complete finite per-note expression state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteExpressionState {
    pitch: f64,
    pressure: f64,
    timbre: f64,
}

impl Default for NoteExpressionState {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl NoteExpressionState {
    pub const NEUTRAL: Self = Self { pitch: 0.0, pressure: 0.0, timbre: 0.5 };

    pub fn new(pitch: f64, pressure: f64, timbre: f64) -> Option<Self> {
        Some(Self {
            pitch: NoteExpressionKind::Pitch.normalize(pitch)?,
            pressure: NoteExpressionKind::Pressure.normalize(pressure)?,
            timbre: NoteExpressionKind::Timbre.normalize(timbre)?,
        })
    }

    pub const fn value(self, kind: NoteExpressionKind) -> f64 {
        match kind {
            NoteExpressionKind::Pitch => self.pitch,
            NoteExpressionKind::Pressure => self.pressure,
            NoteExpressionKind::Timbre => self.timbre,
        }
    }

    pub fn set(&mut self, kind: NoteExpressionKind, value: f64) -> bool {
        let Some(value) = kind.normalize(value) else {
            return false;
        };
        match kind {
            NoteExpressionKind::Pitch => self.pitch = value,
            NoteExpressionKind::Pressure => self.pressure = value,
            NoteExpressionKind::Timbre => self.timbre = value,
        }
        true
    }
}

/// Error returned by identified-note operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteEventError {
    InvalidEvent,
    AlreadyActive,
    UnknownInstance,
    Capacity,
}

/// Fixed admission/retirement storage for identified notes.
#[derive(Debug, Clone)]
pub struct NoteLifetimes<const N: usize> {
    slots: [Option<(NoteId, bool)>; N],
}

impl<const N: usize> Default for NoteLifetimes<N> {
    fn default() -> Self {
        Self { slots: [None; N] }
    }
}

impl<const N: usize> NoteLifetimes<N> {
    pub fn admit(&mut self, id: NoteId) -> Result<(), NoteEventError> {
        if self.slots.iter().flatten().any(|(existing, _)| *existing == id) {
            return Err(NoteEventError::AlreadyActive);
        }
        let slot = self.slots.iter_mut().find(|slot| slot.is_none()).ok_or(NoteEventError::Capacity)?;
        *slot = Some((id, false));
        Ok(())
    }

    pub fn contains(&self, id: NoteId) -> bool {
        self.slots.iter().flatten().any(|(existing, finished)| *existing == id && !finished)
    }

    pub fn finish(&mut self, id: NoteId) {
        if let Some((_, finished)) = self.slots.iter_mut().flatten().find(|(existing, _)| *existing == id) {
            *finished = true;
        }
    }

    pub fn finish_all(&mut self) {
        for (_, finished) in self.slots.iter_mut().flatten() {
            *finished = true;
        }
    }

    pub fn drain(&mut self, output: &mut [Option<NoteId>]) -> usize {
        let mut written = 0;
        for slot in &mut self.slots {
            if let Some((id, true)) = *slot {
                let Some(out) = output.get_mut(written) else {
                    break;
                };
                *out = Some(id);
                *slot = None;
                written += 1;
            }
        }
        written
    }
}

/// One string's note slot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NoteState {
    pub(crate) active: bool,
    pub(crate) down: bool,
    pub(crate) releasing: bool,
    pub(crate) key: u8,
    pub(crate) velocity: f32,
    pub(crate) pizzicato: bool,
    pub(crate) age: f64,
    pub(crate) release_left: f64,
    pub(crate) instance: Option<NoteId>,
    pub(crate) expression: NoteExpressionState,
    pub(crate) seq: u64,
    // Performance layer state.
    pub(crate) glide_key: f64,
    pub(crate) glide_from: f64,
    pub(crate) glide_target: f64,
    pub(crate) glide_elapsed: f64,
    pub(crate) glide_time: f64,
    pub(crate) gliding: bool,
    pub(crate) legato: bool,
    pub(crate) crossing: bool,
    pub(crate) attack_velocity: f64,
    pub(crate) intonation_cents: f64,
    pub(crate) force_scale: f64,
    pub(crate) rosin_scale: f64,
    pub(crate) attack_time_scale: f64,
    pub(crate) lifting: bool,
    pub(crate) lift_elapsed: f64,
    pub(crate) lift_time: f64,
    pub(crate) release_time: f64,
    pub(crate) attack_delay: f64,
    pub(crate) articulation: Articulation,
    pub(crate) spiccato_left: f64,
}

impl NoteState {
    pub(crate) const IDLE: Self = Self {
        active: false,
        down: false,
        releasing: false,
        key: 0,
        velocity: 0.0,
        pizzicato: false,
        age: 0.0,
        release_left: 0.0,
        instance: None,
        expression: NoteExpressionState::NEUTRAL,
        seq: 0,
        glide_key: 0.0,
        glide_from: 0.0,
        glide_target: 0.0,
        glide_elapsed: 0.0,
        glide_time: 0.0,
        gliding: false,
        legato: false,
        crossing: false,
        attack_velocity: 0.0,
        intonation_cents: 0.0,
        force_scale: 1.0,
        rosin_scale: 1.0,
        attack_time_scale: 1.0,
        lifting: false,
        lift_elapsed: 0.0,
        lift_time: 0.0,
        release_time: 0.0,
        attack_delay: 0.0,
        articulation: Articulation::Auto,
        spiccato_left: 0.0,
    };

    /// Remaining bow force/speed factor while a note-off bow lift ramps out.
    #[inline]
    pub(crate) fn lift_scale(&self) -> f64 {
        if !self.lifting {
            return 1.0;
        }
        if self.lift_time <= 1e-6 {
            return 0.0;
        }
        let t = (self.lift_elapsed / self.lift_time).clamp(0.0, 1.0);
        let smooth = t * t * (3.0 - 2.0 * t);
        1.0 - smooth
    }

    /// Whether the bow is still touching this string (held or lifting out).
    #[inline]
    pub(crate) fn bowing(&self) -> bool {
        self.active && !self.pizzicato && (self.down || self.lifting)
    }
}

/// One rolled-chord note waiting for its delayed attack.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingNote {
    pub(crate) active: bool,
    pub(crate) key: u8,
    pub(crate) velocity: f32,
    pub(crate) instance: Option<(NoteId, NoteExpressionState)>,
    pub(crate) delay_left: f64,
}

impl PendingNote {
    pub(crate) const IDLE: Self = Self { active: false, key: 0, velocity: 0.0, instance: None, delay_left: 0.0 };
}
