// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Polyphonic voice, string-slot and note-lifetime state plus quality tiers.
//!
//! Voice identities and expression values are core-native so this crate has no dependency on
//! the device host API; device wrappers translate their IDs and events at the boundary.

use std::num::NonZeroU64;

use crate::articulation::performance::{Articulation, BowDirection, PlayMode};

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

    /// Removes an admission slot that never started an occurrence.
    fn cancel(&mut self, id: NoteId) {
        for slot in &mut self.slots {
            if matches!(*slot, Some((existing, _)) if existing == id) {
                *slot = None;
                return;
            }
        }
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
    pub(crate) slurred: bool,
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
        slurred: false,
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

use crate::solver::{
    MAX_BOWED, MAX_PENDING_NOTES, MAX_SAME_STRING_LEAP, ROLL_GROUP_WINDOW_S, STRING_CROSSING_DIP_TIME, STRINGS, Solver,
    StringState, clear_string,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RollOutcome {
    Start,
    Queued,
    Dropped,
}

impl Solver {
    fn finish_instance(&mut self, id: Option<NoteId>) {
        if let Some(id) = id {
            self.lifetimes.finish(id);
        }
    }

    fn release_string(&mut self, index: usize, release_seconds: f64) {
        self.release_string_with_lift(index, release_seconds, release_seconds);
    }

    pub(crate) fn release_string_with_lift(&mut self, index: usize, release_seconds: f64, lift_seconds: f64) {
        let string = &mut self.strings[index];
        if !string.note.active {
            return;
        }
        if string.note.releasing {
            return;
        }
        let release_seconds = if release_seconds.is_finite() { release_seconds.clamp(0.02, 1.5) } else { 0.12 };
        let lift_seconds = if lift_seconds.is_finite() { lift_seconds.clamp(0.005, 1.5) } else { release_seconds };
        string.note.down = false;
        string.note.releasing = true;
        string.note.release_left = release_seconds * 5.0 + 0.02;
        string.note.release_time = release_seconds;
        string.note.lifting = self.play_mode != PlayMode::RawPhysics;
        string.note.lift_elapsed = 0.0;
        string.note.lift_time = lift_seconds;
        string.note.gliding = false;
        string.pluck.left = 0.0;
        self.coefficients_dirty = true;
    }

    /// Admit and start an identified note occurrence.
    pub fn note_on_instance(
        &mut self,
        id: NoteId,
        key: u8,
        velocity: f32,
        expression: NoteExpressionState,
    ) -> Result<(), NoteEventError> {
        if key > 127 || !velocity.is_finite() {
            return Err(NoteEventError::InvalidEvent);
        }
        if self.lifetimes.contains(id) {
            return Err(NoteEventError::AlreadyActive);
        }
        self.lifetimes.admit(id)?;
        if !(self.profile.tuning.min_key..=self.profile.tuning.max_key).contains(&key) {
            self.lifetimes.finish(id);
            return Ok(());
        }
        let saved_group_time = self.roll_group_time;
        let saved_roll_index = self.roll_index;
        match self.queue_rolled_note(key, velocity.clamp(0.0, 1.0), Some((id, expression))) {
            RollOutcome::Start => {
                self.start_note(key, velocity.clamp(0.0, 1.0), Some((id, expression)));
            }
            RollOutcome::Queued => {}
            RollOutcome::Dropped => {
                self.roll_group_time = saved_group_time;
                self.roll_index = saved_roll_index;
                self.lifetimes.cancel(id);
                return Err(NoteEventError::Capacity);
            }
        }
        Ok(())
    }

    /// Starts a key, assigning a string.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        if key > 127 || !velocity.is_finite() || velocity <= 0.0 {
            return;
        }
        if !(self.profile.tuning.min_key..=self.profile.tuning.max_key).contains(&key) {
            return;
        }
        let velocity = velocity.clamp(0.0, 1.0);
        match self.queue_rolled_note(key, velocity, None) {
            RollOutcome::Start => self.start_note(key, velocity, None),
            RollOutcome::Queued | RollOutcome::Dropped => {}
        }
    }

    /// Delay for a new note in the current rolled-chord group, or zero to start immediately.
    fn next_roll_delay(&mut self) -> f64 {
        if self.play_mode == PlayMode::RawPhysics || self.chord_roll_s <= 1e-6 {
            self.roll_group_time = -1.0e9;
            self.roll_index = 0;
            return 0.0;
        }
        let elapsed = self.time - self.roll_group_time;
        if elapsed < 0.0 || elapsed > ROLL_GROUP_WINDOW_S {
            self.roll_group_time = self.time;
            self.roll_index = 0;
            0.0
        } else {
            self.roll_index = self.roll_index.saturating_add(1);
            (f64::from(self.roll_index) * self.chord_roll_s - elapsed).max(0.0)
        }
    }

    /// Queues a note if it belongs to a delayed rolled-chord attack. A rolled note rejected by
    /// the bounded pending storage is dropped instead of starting ahead of the earlier notes.
    fn queue_rolled_note(
        &mut self,
        key: u8,
        velocity: f32,
        instance: Option<(NoteId, NoteExpressionState)>,
    ) -> RollOutcome {
        let delay = self.next_roll_delay();
        if delay <= 1e-6 {
            return RollOutcome::Start;
        }
        let Some(slot) = self.pending.iter_mut().find(|pending| !pending.active) else {
            return RollOutcome::Dropped;
        };
        *slot = PendingNote { active: true, key, velocity, instance, delay_left: delay };
        RollOutcome::Queued
    }

    fn cancel_pending_instance(&mut self, id: NoteId) -> bool {
        if let Some(pending) = self
            .pending
            .iter_mut()
            .find(|pending| pending.active && pending.instance.is_some_and(|(pending_id, _)| pending_id == id))
        {
            *pending = PendingNote::IDLE;
            self.lifetimes.finish(id);
            true
        } else {
            false
        }
    }

    fn cancel_pending_legacy(&mut self, key: u8) -> bool {
        if let Some(pending) =
            self.pending.iter_mut().find(|pending| pending.active && pending.instance.is_none() && pending.key == key)
        {
            *pending = PendingNote::IDLE;
            true
        } else {
            false
        }
    }

    fn start_note(&mut self, key: u8, velocity: f32, instance: Option<(NoteId, NoteExpressionState)>) {
        self.start_note_with(key, velocity, instance, false);
    }

    fn start_note_with(
        &mut self,
        key: u8,
        velocity: f32,
        instance: Option<(NoteId, NoteExpressionState)>,
        force_attack: bool,
    ) {
        let pizzicato = self.last_pizzicato;
        let velocity = velocity.clamp(0.0, 1.0);
        let raw = self.play_mode == PlayMode::RawPhysics;
        let articulation = if raw { Articulation::Auto } else { self.articulation };
        let explicit_articulation = articulation != Articulation::Auto;
        let separate = force_attack || explicit_articulation;
        // Candidates: strings whose open pitch is at or below the key, highest first.
        let mut candidates = [0usize; STRINGS];
        let mut candidate_count = 0;
        for index in (0..self.string_count).rev() {
            if self.strings[index].open_key <= key {
                candidates[candidate_count] = index;
                candidate_count += 1;
            }
        }
        if candidate_count == 0 {
            return;
        }
        let busy = |string: &StringState| string.note.active && string.note.down;
        let held_count = (0..self.string_count).filter(|&i| busy(&self.strings[i])).count();
        let overlap = held_count > 0;
        let elapsed_since_off = self.time - self.last_note_off_time;
        let threshold_legato = !raw
            && !separate
            && !overlap
            && self.last_note_off_time >= 0.0
            && self.legato_threshold_s > 0.0
            && elapsed_since_off >= 0.0
            && elapsed_since_off <= self.legato_threshold_s;
        let threshold_last =
            if threshold_legato { self.last_string.filter(|&index| index < self.string_count) } else { None };
        let mut chosen = None;
        let mut legato_same = false;
        let mut crossing = false;
        let mut lead_index = None;

        if let Some(last) = threshold_last {
            let prior_key = if self.strings[last].note.active {
                self.strings[last].note.glide_key
            } else {
                f64::from(self.last_key)
            };
            let interval = (f64::from(key) - prior_key).abs();
            if key >= self.strings[last].open_key && interval <= MAX_SAME_STRING_LEAP {
                chosen = Some(last);
                legato_same = true;
            }
        }

        let legato_mode = self.play_mode == PlayMode::LegatoMono && !raw;
        if !raw
            && !separate
            && overlap
            && !legato_mode
            && let Some(lead) = (0..self.string_count)
                .filter(|&i| busy(&self.strings[i]))
                .max_by_key(|&i| (self.strings[i].note.seq, i))
        {
            let interval = (f64::from(key) - self.strings[lead].note.glide_key).abs();
            let playable = key >= self.strings[lead].open_key && interval <= MAX_SAME_STRING_LEAP;
            let higher_free = (0..self.string_count).any(|i| {
                !busy(&self.strings[i])
                    && self.strings[i].open_key <= key
                    && self.strings[i].open_key > self.strings[lead].open_key
            });
            if playable && !higher_free {
                chosen = Some(lead);
                legato_same = true;
            }
        }
        if !separate && chosen.is_none() && legato_mode && overlap {
            lead_index = (0..self.string_count)
                .filter(|&i| busy(&self.strings[i]))
                .max_by_key(|&i| (self.strings[i].note.seq, i));
            if let Some(lead) = lead_index {
                let interval = (f64::from(key) - self.strings[lead].note.glide_key).abs();
                if key >= self.strings[lead].open_key && interval <= MAX_SAME_STRING_LEAP {
                    chosen = Some(lead);
                    legato_same = true;
                } else {
                    for &index in &candidates[..candidate_count] {
                        if !busy(&self.strings[index]) {
                            chosen = Some(index);
                            break;
                        }
                    }
                    if chosen.is_none() {
                        chosen = Some(candidates[0]);
                    }
                    if chosen == Some(lead) {
                        legato_same = true;
                    } else if chosen.is_some_and(|index| !busy(&self.strings[index])) {
                        crossing = true;
                    }
                }
            }
        } else if !separate
            && chosen.is_none()
            && legato_mode
            && !overlap
            && let Some(last) = self.last_string.filter(|&index| index < self.string_count)
        {
            let interval = (f64::from(key) - f64::from(self.last_key)).abs();
            if key >= self.strings[last].open_key && interval <= MAX_SAME_STRING_LEAP {
                chosen = Some(last);
            }
        }
        if chosen.is_none() {
            // Existing allocation: reuse a busy string holding this key, else a free candidate,
            // else replace the preferred candidate.
            for &index in &candidates[..candidate_count] {
                if busy(&self.strings[index]) && self.strings[index].note.key == key {
                    chosen = Some(index);
                    break;
                }
            }
            if chosen.is_none() {
                for &index in &candidates[..candidate_count] {
                    if !busy(&self.strings[index]) {
                        chosen = Some(index);
                        break;
                    }
                }
            }
            let selected = chosen.unwrap_or(candidates[0]);
            chosen = Some(selected);
            if !raw && !separate && overlap && busy(&self.strings[selected]) {
                legato_same = true;
            }
        }
        let Some(chosen) = chosen else {
            return;
        };

        if threshold_legato && let Some(last) = threshold_last {
            if chosen == last {
                legato_same = true;
            } else {
                crossing = true;
                if lead_index.is_none() {
                    lead_index = Some(last);
                }
            }
        }

        // LegatoMono is monophonic for every note start, including an existing double stop or
        // an explicit articulation: release every other held string rather than leaving one
        // bowed. When crossing strings, the old lead is released below with its brief lift.
        if legato_mode && !raw {
            let release = self.last_release;
            let crossing_lead = if crossing { lead_index } else { None };
            for index in 0..self.string_count {
                if index != chosen && Some(index) != crossing_lead && busy(&self.strings[index]) {
                    self.release_string(index, release);
                }
            }
        }
        // If this would start a third bowed string, release the oldest busy one.
        let busy_count = (0..self.string_count).filter(|&i| busy(&self.strings[i])).count();
        if !busy(&self.strings[chosen])
            && busy_count >= MAX_BOWED
            && let Some(oldest) = (0..self.string_count)
                .filter(|&i| busy(&self.strings[i]) && i != chosen)
                .min_by_key(|&i| (self.strings[i].note.seq, i))
        {
            let release = self.last_release;
            self.release_string_with_lift(oldest, release, 0.006);
        }
        // Crossing strings lifts the old lead briefly while keeping its ringing tail alive.
        if crossing
            && let Some(lead) = lead_index
            && lead != chosen
            && self.strings[lead].note.active
            && self.strings[lead].note.down
        {
            let release = self.last_release.max(0.05);
            let lift = self.last_release.clamp(0.005, 0.04);
            self.release_string_with_lift(lead, release, lift);
        }
        if !raw && crossing {
            self.crossing_dip_window = STRING_CROSSING_DIP_TIME;
            self.crossing_dip_left = STRING_CROSSING_DIP_TIME;
            self.crossing_dip_envelope = 0.0;
        }

        let old = self.strings[chosen].note;
        if old.active
            && let Some(old_instance) = old.instance
            && instance.is_none_or(|(new_id, _)| new_id != old_instance)
        {
            self.finish_instance(Some(old_instance));
        }

        // Bow stroke direction: separated notes start a new stroke (alternating when Auto Bow
        // Direction is on); overlaps and threshold legato keep the current stroke.
        let new_stroke = (!overlap || explicit_articulation) && !threshold_legato;
        if !raw && new_stroke {
            if articulation == Articulation::Retake {
                self.bow_direction = BowDirection::Down;
                self.next_bow_direction = BowDirection::Down;
            } else {
                let direction = if self.auto_bow { self.next_bow_direction } else { BowDirection::Down };
                self.bow_direction = direction;
                if self.auto_bow {
                    self.next_bow_direction = direction.flipped();
                }
            }
        }
        let reversal = !raw
            && articulation != Articulation::Retake
            && new_stroke
            && self.has_recent_stroke
            && self.bow_reversal_time > 1e-5;
        let retake_lift = !raw
            && articulation == Articulation::Retake
            && new_stroke
            && self.has_recent_stroke
            && self.profile.performance.strokes.retake_lift_seconds > 0.0;
        let attack_delay = if reversal {
            self.bow_reversal_window = self.bow_reversal_time;
            self.bow_reversal_left = self.bow_reversal_time;
            self.bow_reversal_captured = self.bow_speed_now;
            self.reversal_damping = 0.0;
            self.bow_reversal_time * 0.55
        } else if retake_lift {
            self.profile.performance.strokes.retake_lift_seconds
        } else {
            0.0
        };
        if !raw && new_stroke {
            self.has_recent_stroke = true;
        }
        let direction = if raw { BowDirection::Down } else { self.bow_direction };
        let humanize = if raw { 0.0 } else { (self.humanize + self.stroke_variation).clamp(0.0, 1.0) };

        let mut force_scale = 1.0;
        let mut rosin_scale = 1.0;
        let mut attack_time_scale = 1.0;
        let mut intonation_cents = 0.0;
        if !raw {
            if legato_same || crossing {
                let source =
                    if crossing { lead_index.map(|index| self.strings[index].note).unwrap_or(old) } else { old };
                force_scale = source.force_scale;
                rosin_scale = source.rosin_scale;
                attack_time_scale = source.attack_time_scale;
                let drift = humanize * self.humanizer.next_bipolar() * 1.2;
                intonation_cents = (source.intonation_cents * 0.5 + drift).clamp(-3.0, 3.0);
            } else {
                let direction_bias = direction.sign() * 0.035;
                let force_jitter = self.humanizer.next_bipolar() * 0.03;
                let rosin_jitter = self.humanizer.next_bipolar() * 0.05;
                let attack_jitter = self.humanizer.next_bipolar() * 0.10;
                force_scale = (1.0 + humanize * (direction_bias + force_jitter)).clamp(0.75, 1.30);
                rosin_scale = (1.0 + humanize * rosin_jitter).clamp(0.70, 1.30);
                attack_time_scale = (1.0 + humanize * attack_jitter).clamp(0.70, 1.40);
                if new_stroke {
                    intonation_cents = humanize * self.humanizer.next_bipolar() * 0.25;
                }
            }
        }
        if !raw {
            let (art_force, art_rosin, art_attack) = match articulation {
                Articulation::Detache => (1.04, 1.02, 0.85),
                Articulation::Martele => (1.18, 1.22, 0.60),
                Articulation::Spiccato => (0.88, 1.02, 0.45),
                Articulation::Tremolo => (1.0, 1.0, 0.75),
                Articulation::Auto | Articulation::Retake => (1.0, 1.0, 1.0),
            };
            force_scale = (force_scale * art_force).clamp(0.5, 2.0);
            rosin_scale = (rosin_scale * art_rosin).clamp(0.5, 2.0);
            attack_time_scale = (attack_time_scale * art_attack).clamp(0.25, 2.0);
        }

        let glide_allowed = legato_same;
        let (glide_key, glide_from, glide_target, glide_elapsed, glide_time, gliding, age) = if glide_allowed {
            let target = f64::from(key);
            let start = if old.active { old.glide_key } else { f64::from(self.last_key) };
            let interval = (target - start).abs();
            let legato_time = self.legato_time * self.profile.performance.legato_time_scale.max(0.0);
            let duration = if legato_time > 1e-5 && interval > 1e-4 {
                let distance = (interval / 12.0).min(1.0);
                legato_time * (0.4 + 0.6 * distance) * (1.1 - 0.4 * f64::from(velocity))
            } else {
                0.0
            };
            let continue_age = if legato_same { old.age } else { 0.0 };
            if duration > 1e-4 {
                (start, start, target, 0.0, duration, true, continue_age)
            } else {
                (target, target, target, 0.0, 0.0, false, continue_age)
            }
        } else {
            let target = f64::from(key);
            (target, target, target, 0.0, 0.0, false, 0.0)
        };

        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let string = &mut self.strings[chosen];
        string.note = NoteState {
            active: true,
            down: true,
            releasing: false,
            key,
            velocity,
            pizzicato,
            age,
            release_left: 0.0,
            instance: instance.map(|(id, _)| id),
            expression: instance.map_or(NoteExpressionState::NEUTRAL, |(_, expression)| expression),
            seq,
            glide_key,
            glide_from,
            glide_target,
            glide_elapsed,
            glide_time,
            gliding,
            legato: legato_same,
            crossing,
            slurred: legato_same || crossing || (overlap && !raw),
            attack_velocity: if crossing { f64::from(velocity) * 0.55 } else { f64::from(velocity) },
            intonation_cents,
            force_scale,
            rosin_scale,
            attack_time_scale,
            lifting: false,
            lift_elapsed: 0.0,
            lift_time: 0.0,
            release_time: 0.0,
            attack_delay,
            articulation,
            spiccato_left: if articulation == Articulation::Spiccato {
                self.profile.character.spiccato_seconds
            } else {
                0.0
            },
        };
        if pizzicato {
            let profile = &self.profile;
            string.pluck.left = profile.bow.pluck_seconds;
            string.pluck.amplitude = f64::from(velocity) * profile.bow.pluck_force_scale * (string.impedance / 0.2);
        } else {
            string.pluck.left = 0.0;
        }
        string.awake = true;
        string.envelope = 1.0;
        if raw || (!legato_same && !crossing) {
            self.body.wake();
            self.knock_pending = (self.knock_pending + f64::from(velocity)).min(8.0);
        }
        self.last_string = Some(chosen);
        self.last_key = key;
        self.coefficients_dirty = true;
    }

    /// Releases the legacy note on `key`.
    pub fn note_off(&mut self, key: u8) {
        if key > 127 {
            return;
        }
        let _ = self.cancel_pending_legacy(key);
        let release = self.last_release;
        if let Some(index) = self.strings.iter().position(|string| {
            string.note.active && string.note.down && string.note.key == key && string.note.instance.is_none()
        }) {
            self.release_string(index, release);
            self.last_string = Some(index);
            self.last_key = key;
            self.last_note_off_time = self.time;
        }
    }

    /// Releases an identified note occurrence.
    pub fn note_off_instance(&mut self, id: NoteId) -> Result<(), NoteEventError> {
        if self.cancel_pending_instance(id) {
            return Ok(());
        }
        let release = self.last_release;
        match self.strings.iter().position(|string| string.note.active && string.note.instance == Some(id)) {
            Some(index) => {
                let key = self.strings[index].note.key;
                self.release_string(index, release);
                self.last_string = Some(index);
                self.last_key = key;
                self.last_note_off_time = self.time;
                Ok(())
            }
            None => Err(NoteEventError::UnknownInstance),
        }
    }

    /// Applies an identified per-note expression value.
    pub fn expression_instance(
        &mut self,
        id: NoteId,
        kind: NoteExpressionKind,
        value: f64,
    ) -> Result<(), NoteEventError> {
        let Some(value) = NoteExpressionKind::normalize(kind, value) else {
            return Err(NoteEventError::InvalidEvent);
        };
        for string in &mut self.strings {
            if string.note.active && string.note.instance == Some(id) {
                string.note.expression.set(kind, value);
                self.coefficients_dirty = true;
                return Ok(());
            }
        }
        for pending in &mut self.pending {
            if pending.active
                && let Some((pending_id, expression)) = pending.instance.as_mut()
                && *pending_id == id
            {
                let _ = expression.set(kind, value);
                return Ok(());
            }
        }
        Err(NoteEventError::UnknownInstance)
    }

    /// Immediately silences an identified note occurrence.
    pub fn choke_instance(&mut self, id: NoteId) -> Result<bool, NoteEventError> {
        if self.cancel_pending_instance(id) {
            return Ok(false);
        }
        let Some(index) = self.strings.iter().position(|string| string.note.active && string.note.instance == Some(id))
        else {
            return Err(NoteEventError::UnknownInstance);
        };
        let sample_rate = self.sample_rate;
        let string = &mut self.strings[index];
        clear_string(string, sample_rate);
        string.note = NoteState::IDLE;
        self.coefficients_dirty = true;
        let others_active =
            self.strings.iter().enumerate().any(|(other_index, other)| other_index != index && other.note.active);
        if !others_active {
            // The last sounding occurrence's body knock and strain are part of its layers too.
            self.body.reset();
            self.knock_pending = 0.0;
            self.knock_tail = 0.0;
        }
        // Silence only unowned sympathetic strings; leave every other active occurrence,
        // including a note still releasing, and its lifetime untouched.
        for (other_index, other) in self.strings.iter_mut().enumerate() {
            if other_index != index && !other.note.active {
                clear_string(other, sample_rate);
            }
        }
        self.lifetimes.finish(id);
        Ok(true)
    }

    /// Releases every held note.
    pub fn all_notes_off(&mut self) {
        let release = self.last_release;
        for pending in &mut self.pending {
            if pending.active {
                if let Some((id, _)) = pending.instance {
                    self.lifetimes.finish(id);
                }
                *pending = PendingNote::IDLE;
            }
        }
        if let Some(index) = (0..self.string_count)
            .filter(|&index| self.strings[index].note.active && self.strings[index].note.down)
            .max_by_key(|&index| (self.strings[index].note.seq, index))
        {
            self.last_string = Some(index);
            self.last_key = self.strings[index].note.key;
        }
        for index in 0..self.string_count {
            self.release_string(index, release);
        }
        self.last_note_off_time = self.time;
    }

    /// Drains retired identified occurrences.
    pub fn drain_finished(&mut self, output: &mut [Option<NoteId>]) -> usize {
        self.lifetimes.drain(output)
    }

    /// Whether no string has an active note or release timer, no rolled note waits, no string
    /// tail is still awake, and no body mode or knock rings.
    pub fn is_idle(&self) -> bool {
        self.knock_tail <= 0.0
            && self.body.awake_modes() == 0
            && self.pending.iter().all(|pending| !pending.active)
            && self.strings.iter().take(self.string_count).all(|string| !string.note.active && !string.awake)
    }

    /// Clears the sounding wave state once all notes have finished their release, keeping
    /// note lifetimes and the last release/pizzicato settings for the next note.
    pub(crate) fn clear_idle(&mut self) {
        for string in &mut self.strings {
            string.reset(self.sample_rate);
        }
        self.body.reset();
        let modes = self.profile.quality.level(self.quality_level).modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.bow_speed_now = 0.0;
        self.time = 0.0;
        self.vibrato_phase = 0.0;
        self.knock_pending = 0.0;
        self.knock_tail = 0.0;
        self.control_clock = 0;
        self.bow_direction = BowDirection::Down;
        self.next_bow_direction = BowDirection::Down;
        self.phrase_idle = 0.0;
        self.last_string = None;
        self.last_key = 0;
        self.vibrato_drift_phase = 0.0;
        self.vibrato_depth_mod = 1.0;
        self.bow_reversal_left = 0.0;
        self.bow_reversal_window = 0.0;
        self.bow_reversal_captured = 0.0;
        self.reversal_damping = 0.0;
        self.crossing_dip_left = 0.0;
        self.crossing_dip_envelope = 0.0;
        self.has_recent_stroke = false;
        self.last_note_off_time = -1.0;
        self.pending = [PendingNote::IDLE; MAX_PENDING_NOTES];
        self.roll_group_time = -1.0e9;
        self.roll_index = 0;
        self.pressure_vibrato_depth = 0.0;
        self.pressure_vibrato_rate = 0.0;
        self.vibrato_pressure_depth_scale = 1.0;
        self.vibrato_pressure_rate_scale = 1.0;
        self.tremolo_phase = 0.0;
        self.tremolo_gain = 1.0;
        self.air_lp = 0.0;
        self.coefficients_dirty = true;
    }

    /// `(key, held)` of each string for tests.
    /// `(key, held)` of each string slot (diagnostic / device test helper).
    pub fn bowed_strings(&self) -> [(u8, bool); STRINGS] {
        std::array::from_fn(|i| {
            if i >= self.string_count {
                return (0, false);
            }
            let note = &self.strings[i].note;
            (note.key, note.active && note.down)
        })
    }

    #[cfg(test)]
    pub(crate) fn bowed_strings_for_test(&self) -> [(u8, bool); STRINGS] {
        self.bowed_strings()
    }

    /// Starts rolled-chord notes whose delay has elapsed.
    pub(crate) fn advance_pending(&mut self, dt: f64) {
        let mut due = [PendingNote::IDLE; MAX_PENDING_NOTES];
        let mut due_count = 0usize;
        for slot in &mut self.pending {
            if !slot.active {
                continue;
            }
            slot.delay_left -= dt;
            if slot.delay_left <= 0.0 {
                due[due_count] = *slot;
                due_count += 1;
                *slot = PendingNote::IDLE;
            }
        }
        for pending in due.into_iter().take(due_count) {
            if let Some((id, _)) = pending.instance
                && !self.lifetimes.contains(id)
            {
                continue;
            }
            self.start_note_with(pending.key, pending.velocity, pending.instance, true);
        }
    }
}
