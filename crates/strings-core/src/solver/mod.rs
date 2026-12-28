// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Coupled string/bridge/body physical solver.
//!
//! Strings, bow friction, finger pads and the body run at a fixed solver rate selected by the
//! quality tier; player and contact controls are smoothed at 3 kHz. The solver is allocation
//! free and independent of host block size.

pub mod body;
pub mod fastmath;
pub mod resample;

use std::f64::consts::TAU;

use suhina_dsp::DelayLine;
use suhina_ipc::denormals::Flush;

use crate::articulation::control::{CONTROL_RATE_HZ, Controls};
use crate::articulation::performance::{
    Articulation, BowDirection, HarmonicMode, Humanizer, PerformanceStyle, PlayMode,
};
use crate::fingerboard::scatter_pad_inv;
use crate::friction::{FrictionContact, RosinTables, StrokeKind};
use crate::profile::hooks::{ContactFault, InstrumentHooks, PrepState};
use crate::profile::{
    InstrumentProfile, MAX_OPEN_STRING_DELAY_FRAMES, MAX_STRING_FREQUENCY_RATE, MAX_STRINGS, ProfileError,
    QualityLevel, StringSpec, bowed_pitch_sharp_cents, frequency_for_key,
};
use crate::solver::body::Body;
use crate::voice::{NoteExpressionKind, NoteLifetimes, NoteState, PendingNote};

/// Number of strings (fixed capacity; the active profile may define fewer).
pub const STRINGS: usize = MAX_STRINGS;
/// Horizontal transverse, vertical transverse and torsional channels.
pub(crate) const CHANNELS: usize = 3;
pub(crate) const H: usize = 0;
pub(crate) const V: usize = 1;
pub(crate) const T: usize = 2;
/// Segments between bridge, bow, two pads and nut.
pub(crate) const SEGMENTS: usize = 4;
/// Highest simultaneous bowed strings (a double stop).
pub(crate) const MAX_BOWED: usize = 2;
/// Minimum delay of one waveguide segment, frames.
pub(crate) const MIN_DELAY: f64 = 1.0;
/// Sample rate the loss-filter coefficients were fitted at, Hz.
pub(crate) const REFERENCE_RATE: f64 = 48_000.0;
/// High-frequency damping applied to the string loss filter, relative to its 48 kHz one-pole
/// response. Stronger damping keeps high harmonics and friction chatter from dominating high
/// notes once the friction loop runs at the oversampled rate.
pub(crate) const LOSS_FILTER_SCALE: f64 = 0.6;
/// Maximum loop gain before clamping.
pub(crate) const MAX_LOOP_GAIN: f64 = 0.9997;
/// Maximum instances tracked for identified note input.
pub(crate) const MAX_INSTANCES: usize = 16;
/// Additional string damping and bow-hair buzz at 100% String Prep.
pub(crate) const PREP_DAMPING: f64 = 0.55;
pub(crate) const PREP_NOISE: f64 = 0.35;
/// String envelope below which an inactive string sleeps (about -160 dB).
pub(crate) const STRING_SLEEP_LEVEL: f64 = 1e-9;
/// Envelope release time constant for that sleeping detector, seconds.
pub(crate) const STRING_ENVELOPE_TAU: f64 = 0.02;
/// Bridge motion above which a selected sympathetic string wakes.
pub(crate) const SYMPATHETIC_WAKE: f64 = 1e-8;
/// Maximum idle strings coupled sympathetically with bowed notes.
pub(crate) const MAX_SYMPATHETIC: usize = 2;
/// Total awake string budget while notes sound (active plus sympathetic idle strings).
pub(crate) const AWAKE_STRING_BUDGET: usize = 3;
/// Silence after which bow direction resets to down-bow for the next phrase.
pub(crate) const PHRASE_GAP_SECONDS: f64 = 0.45;
/// Largest interval that still prefers a same-string finger transition in LegatoMono.
pub(crate) const MAX_SAME_STRING_LEAP: f64 = 19.0;
/// Deterministic seed for per-stroke humanization.
pub(crate) const HUMANIZE_SEED: u32 = 0x51a7_c3d9;
/// Safe floor for the physical bow-energy range: below ~30% the stick-slip friction falls out of
/// a clean Helmholtz regime, so Expression Min cannot be set lower than this.
pub(crate) const EXPRESSION_SAFE_FLOOR: f64 = 0.30;
/// Default lowest bow-energy fraction used at 0% Expression.
pub(crate) const EXPRESSION_DEFAULT_MIN: f64 = 0.40;
/// Default highest bow-energy fraction used at 100% Expression.
pub(crate) const EXPRESSION_DEFAULT_MAX: f64 = 1.0;
/// Finger-pad stopped/open contact interpolation time constant, seconds.
pub(crate) const PAD_CONTACT_TAU_S: f64 = 0.0025;
/// Bow-position fraction smoothing time constant for continuous string-length motion.
pub(crate) const BOW_FRACTION_TAU_S: f64 = 0.004;
/// Shift-feathering smoothing time constant, seconds.
pub(crate) const FEATHER_TAU_S: f64 = 0.006;
/// Extra loop damping time constant during a bow reversal, seconds.
pub(crate) const REVERSAL_DAMP_TAU_S: f64 = 0.03;
/// Duration of the subtle dip while crossing to another string, seconds.
pub(crate) const STRING_CROSSING_DIP_TIME: f64 = 0.03;
/// Maximum relative finger-pad pressure reduction from shift feathering.
pub(crate) const MAX_SHIFT_FEATHER_FRACTION: f64 = 0.35;
/// Time constant for smoothing the bow normal force into the friction solver, seconds.
pub(crate) const FORCE_SMOOTH_TAU_S: f64 = 0.0025;
/// Time constant for smoothing loop gain changes at note transitions, seconds.
pub(crate) const LOSS_GAIN_SMOOTH_TAU_S: f64 = 0.003;
/// Highest pending rolled-chord notes queued.
pub(crate) const MAX_PENDING_NOTES: usize = 8;
/// Arrival window in which note-ons belong to the same rolled chord, seconds.
pub(crate) const ROLL_GROUP_WINDOW_S: f64 = 0.05;
/// Accepted solver-rate range; values outside fall back to the 48 kHz default.
const MIN_SOLVER_RATE_HZ: f64 = 8_000.0;
const MAX_SOLVER_RATE_HZ: f64 = 768_000.0;

fn sanitize_solver_rate(sample_rate: f64) -> f64 {
    if sample_rate.is_finite() && (MIN_SOLVER_RATE_HZ..=MAX_SOLVER_RATE_HZ).contains(&sample_rate) {
        sample_rate
    } else {
        48_000.0
    }
}

/// The pluck pulse of one string.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PluckState {
    pub(crate) left: f64,
    pub(crate) amplitude: f64,
}

/// Control-rate coefficients cached for one string between 3 kHz ticks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StringControlCache {
    pub(crate) normal_force: f64,
    pub(crate) rosin_scale: f64,
    pub(crate) noise_boost: f64,
    pub(crate) pad_r: f64,
    pub(crate) pad_inv: f64,
    pub(crate) loss_a: f64,
    pub(crate) loss_r: f64,
    pub(crate) loss_b0: f64,
    pub(crate) loss_a1: f64,
    pub(crate) loss_a2: f64,
    pub(crate) torsion_loss_a: f64,
    pub(crate) release_gain: f64,
    pub(crate) torsion_gain: f64,
    pub(crate) full_target: f64,
    pub(crate) sound_target: f64,
    pub(crate) bow_fraction: f64,
    pub(crate) open_raw: [f64; SEGMENTS],
    pub(crate) open_min_raw: f64,
    pub(crate) open_inv_sum: f64,
    pub(crate) open_inv_free: [f64; 16],
    pub(crate) pad_raw_gap: f64,
    pub(crate) torsion_scale: f64,
    pub(crate) phase_last_loss_a: f64,
    pub(crate) phase_last_loss_r: f64,
    pub(crate) phase_last_tuned: f64,
    pub(crate) phase_last_open: f64,
    pub(crate) phase_hv: f64,
    pub(crate) open_phase_hv: f64,
    pub(crate) phase_valid: bool,
}

impl Default for StringControlCache {
    fn default() -> Self {
        Self {
            normal_force: 0.0,
            rosin_scale: 1.0,
            noise_boost: 0.0,
            pad_r: 0.0,
            pad_inv: 0.5,
            loss_a: 0.0,
            loss_r: 0.0,
            loss_b0: 0.0,
            loss_a1: 0.0,
            loss_a2: 0.0,
            torsion_loss_a: 0.0,
            release_gain: 1.0,
            torsion_gain: 0.9,
            full_target: 4.0 * MIN_DELAY,
            sound_target: 2.0 * MIN_DELAY,
            bow_fraction: 0.27,
            open_raw: [0.25; SEGMENTS],
            open_min_raw: 0.25,
            open_inv_sum: 4.0,
            open_inv_free: [0.0; 16],
            pad_raw_gap: MIN_DELAY,
            torsion_scale: 1.0,
            phase_last_loss_a: f64::NAN,
            phase_last_loss_r: f64::NAN,
            phase_last_tuned: f64::NAN,
            phase_last_open: f64::NAN,
            phase_hv: 0.0,
            open_phase_hv: 0.0,
            phase_valid: false,
        }
    }
}

/// One string: its wave buffers, loss filters and note state.
pub(crate) struct StringState {
    pub(crate) index: usize,
    pub(crate) open_key: u8,
    pub(crate) open_freq: f64,
    pub(crate) impedance: f64,
    pub(crate) admittance: f64,
    pub(crate) inv_admittance: f64,
    pub(crate) inv_two_z: f64,
    pub(crate) inv_two_zt: f64,
    pub(crate) base_t60_s: f64,
    pub(crate) loss_pole_ref: f64,
    pub(crate) torsion_freq: f64,
    pub(crate) torsion_loss_pole_ref: f64,
    pub(crate) sympathetic_coupling: f64,
    pub(crate) right: [[DelayLine; SEGMENTS]; CHANNELS],
    pub(crate) left: [[DelayLine; SEGMENTS]; CHANNELS],
    pub(crate) loss_state: [[f64; 2]; CHANNELS],
    pub(crate) friction: FrictionContact,
    pub(crate) note: NoteState,
    pub(crate) pluck: PluckState,
    pub(crate) pad_pressure: f64,
    pub(crate) sound_len_now: f64,
    pub(crate) full_len_now: f64,
    pub(crate) bow_contact: f64,
    pub(crate) pad_contact: f64,
    pub(crate) feather_now: f64,
    pub(crate) force_now: f64,
    pub(crate) loss_gain_now: f64,
    pub(crate) torsion_gain_now: f64,
    pub(crate) bow_fraction_now: f64,
    pub(crate) cache: StringControlCache,
    pub(crate) awake: bool,
    pub(crate) envelope: f64,
    pub(crate) sympathetic_slot: bool,
}

/// Delay-line capacity for one open string, bounded before the allocation cap so hostile
/// storage rates or frequencies can never overflow the capacity padding.
fn string_delay_capacity_frames(storage_rate: f64, open_freq: f64) -> usize {
    // One octave of downward pitch motion (twelve semitones) below the open string. A stopped
    // note with a negative pitch offset can lengthen its speaking length up to this bound, so
    // each line keeps twice the open-string delay plus the normal padding.
    const MAX_CAPACITY: usize = MAX_OPEN_STRING_DELAY_FRAMES * 2 + 16;
    let open_freq = if open_freq.is_finite() && open_freq > 0.0 { open_freq } else { 440.0 };
    let requested = if storage_rate.is_finite() && storage_rate > 0.0 {
        let frames = storage_rate / (2.0 * open_freq);
        if frames.is_finite() && frames > 0.0 {
            (frames * 2.0).ceil().min((MAX_OPEN_STRING_DELAY_FRAMES * 2) as f64) as usize
        } else {
            128
        }
    } else {
        128
    };
    requested.max(64).checked_add(16).unwrap_or(MAX_CAPACITY).min(MAX_CAPACITY)
}

impl StringState {
    fn new(index: usize, sample_rate: f64, storage_rate: f64, profile: &StringSpec, a4_hz: f64) -> Self {
        let open_freq = frequency_for_key(a4_hz, f64::from(profile.open_note));
        let impedance = profile.impedance_ns_per_m.max(1e-6);
        let torsion_ratio = profile.torsion_frequency_ratio.min(storage_rate / (8.0 * open_freq.max(1e-9))).max(1.0);
        let torsion_impedance = impedance * profile.torsion_impedance_ratio;
        let z_inv = 1.0 / impedance;
        let zt_inv = 1.0 / torsion_impedance.max(1e-6);
        let admittance = 0.5 * (z_inv + zt_inv);
        let capacity = string_delay_capacity_frames(storage_rate, open_freq);
        let torsion_freq = open_freq * torsion_ratio;
        Self {
            index,
            open_key: profile.open_note,
            open_freq,
            impedance,
            admittance,
            inv_admittance: if admittance > 1e-12 { 1.0 / admittance } else { 0.0 },
            inv_two_z: 0.5 * z_inv,
            inv_two_zt: 0.5 * zt_inv,
            base_t60_s: profile.base_t60_s.max(0.01),
            loss_pole_ref: profile.loss_pole_ref.clamp(0.001, 0.999),
            torsion_freq,
            torsion_loss_pole_ref: profile.torsion_loss_pole_ref.clamp(0.001, 0.999),
            sympathetic_coupling: profile.sympathetic_coupling.clamp(0.0, 1.0),
            right: std::array::from_fn(|_| std::array::from_fn(|_| DelayLine::new(capacity))),
            left: std::array::from_fn(|_| std::array::from_fn(|_| DelayLine::new(capacity))),
            loss_state: [[0.0; 2]; CHANNELS],
            friction: FrictionContact::new(0x9e37_79b9 ^ (index as u32).wrapping_mul(0x85eb_ca6b)),
            note: NoteState::IDLE,
            pluck: PluckState::default(),
            pad_pressure: 0.0,
            sound_len_now: sample_rate / (2.0 * open_freq),
            full_len_now: sample_rate / (2.0 * open_freq),
            bow_contact: 0.0,
            pad_contact: 0.0,
            feather_now: 0.0,
            force_now: 0.0,
            loss_gain_now: 1.0,
            torsion_gain_now: 0.9,
            bow_fraction_now: 0.27,
            cache: StringControlCache::default(),
            awake: false,
            envelope: 0.0,
            sympathetic_slot: false,
        }
    }

    pub(crate) fn prepare(&mut self, sample_rate: f64, storage_rate: f64, profile: &StringSpec, a4_hz: f64) {
        let fresh = Self::new(self.index, sample_rate, storage_rate, profile, a4_hz);
        *self = fresh;
    }

    pub(crate) fn reset(&mut self, sample_rate: f64) {
        for lines in self.right.iter_mut().chain(self.left.iter_mut()) {
            for line in lines.iter_mut() {
                line.clear();
            }
        }
        self.loss_state = [[0.0; 2]; CHANNELS];
        self.friction.reset(0x9e37_79b9 ^ (self.index as u32).wrapping_mul(0x85eb_ca6b));
        self.note = NoteState::IDLE;
        self.pluck = PluckState::default();
        self.pad_pressure = 0.0;
        let open_len = sample_rate / (2.0 * self.open_freq);
        self.sound_len_now = open_len;
        self.full_len_now = open_len;
        self.bow_contact = 0.0;
        self.pad_contact = 0.0;
        self.feather_now = 0.0;
        self.force_now = 0.0;
        self.loss_gain_now = 1.0;
        self.torsion_gain_now = 0.9;
        self.bow_fraction_now = 0.27;
        self.cache = StringControlCache::default();
        self.awake = false;
        self.envelope = 0.0;
        self.sympathetic_slot = false;
    }

    /// Clears the string's wave state after it has decayed below audibility.
    pub(crate) fn sleep(&mut self, sample_rate: f64) {
        for lines in self.right.iter_mut().chain(self.left.iter_mut()) {
            for line in lines.iter_mut() {
                line.clear();
            }
        }
        self.loss_state = [[0.0; 2]; CHANNELS];
        self.friction.reset(0x9e37_79b9 ^ (self.index as u32).wrapping_mul(0x85eb_ca6b));
        self.pluck = PluckState::default();
        self.pad_pressure = 0.0;
        self.bow_contact = 0.0;
        self.pad_contact = 0.0;
        self.feather_now = 0.0;
        self.force_now = 0.0;
        self.loss_gain_now = 1.0;
        self.torsion_gain_now = 0.9;
        self.bow_fraction_now = 0.27;
        let open_len = sample_rate / (2.0 * self.open_freq);
        self.sound_len_now = open_len;
        self.full_len_now = open_len;
        self.envelope = 0.0;
        self.awake = false;
        self.sympathetic_slot = false;
    }
}

/// All strings, the bow, the finger pads and the body.
pub struct Solver {
    pub(crate) profile: InstrumentProfile,
    pub(crate) hooks: Option<Box<dyn InstrumentHooks>>,
    denormals: Flush,
    pub(crate) sample_rate: f64,
    pub(crate) strings: [StringState; STRINGS],
    pub(crate) string_count: usize,
    pub(crate) body: Body,
    pub(crate) quality_level: QualityLevel,
    pub(crate) sympathetic_scale: f64,
    pub(crate) rosin_tables: RosinTables,
    pub(crate) controls: Controls,
    pub(crate) coefficients_dirty: bool,
    pub(crate) lifetimes: NoteLifetimes<MAX_INSTANCES>,
    pub(crate) next_seq: u64,
    pub(crate) time: f64,
    pub(crate) vibrato_phase: f64,
    pub(crate) bow_speed_now: f64,
    pub(crate) last_release: f64,
    pub(crate) last_pizzicato: bool,
    pub(crate) knock_pending: f64,
    pub(crate) knock_tail: f64,
    pub(crate) control_clock: u32,
    pub(crate) dt: f64,
    pub(crate) control_div: u32,
    pub(crate) pos_alpha: f64,
    pub(crate) pad_alpha: f64,
    pub(crate) contact_alpha: f64,
    pub(crate) speed_attack_alpha: f64,
    pub(crate) speed_release_alpha: f64,
    pub(crate) env_decay: f64,
    pub(crate) total_impedance: f64,
    pub(crate) legato_time: f64,
    pub(crate) vibrato_delay: f64,
    pub(crate) attack_sharpness: f64,
    pub(crate) humanize: f64,
    pub(crate) play_mode: PlayMode,
    pub(crate) auto_bow: bool,
    pub(crate) bow_direction: BowDirection,
    pub(crate) next_bow_direction: BowDirection,
    pub(crate) phrase_idle: f64,
    pub(crate) last_string: Option<usize>,
    pub(crate) last_key: u8,
    pub(crate) humanizer: Humanizer,
    pub(crate) vibrato_drift_phase: f64,
    pub(crate) vibrato_depth_mod: f64,
    pub(crate) expression_min: f64,
    pub(crate) expression_max: f64,
    pub(crate) bow_reversal_time: f64,
    pub(crate) shift_feathering: f64,
    pub(crate) string_crossing_dip: f64,
    pub(crate) legato_threshold_s: f64,
    pub(crate) bow_reversal_left: f64,
    pub(crate) bow_reversal_window: f64,
    pub(crate) bow_reversal_captured: f64,
    pub(crate) reversal_damping: f64,
    pub(crate) crossing_dip_left: f64,
    pub(crate) crossing_dip_window: f64,
    pub(crate) crossing_dip_envelope: f64,
    pub(crate) has_recent_stroke: bool,
    pub(crate) last_note_off_time: f64,
    pub(crate) pad_contact_alpha: f64,
    pub(crate) feather_alpha: f64,
    pub(crate) force_alpha: f64,
    pub(crate) loss_gain_alpha: f64,
    pub(crate) bow_fraction_alpha: f64,
    pub(crate) performance_profile: PerformanceStyle,
    pub(crate) smoothing_scale: f64,
    pub(crate) vibrato_coupling_scale: f64,
    pub(crate) bow_noise_floor: f64,
    pub(crate) resonance_balance: f64,
    pub(crate) articulation: Articulation,
    pub(crate) harmonic_mode: HarmonicMode,
    pub(crate) stroke_variation: f64,
    pub(crate) chord_roll_s: f64,
    pub(crate) pending: [PendingNote; MAX_PENDING_NOTES],
    pub(crate) roll_group_time: f64,
    pub(crate) roll_index: u32,
    pub(crate) pressure_vibrato_depth: f64,
    pub(crate) pressure_vibrato_rate: f64,
    pub(crate) vibrato_pressure_depth_scale: f64,
    pub(crate) vibrato_pressure_rate_scale: f64,
    pub(crate) pv_depth_attack_alpha: f64,
    pub(crate) pv_depth_release_alpha: f64,
    pub(crate) pv_rate_attack_alpha: f64,
    pub(crate) pv_rate_release_alpha: f64,
    pub(crate) tremolo_phase: f64,
    pub(crate) tremolo_gain: f64,
    pub(crate) tremolo_alpha: f64,
    pub(crate) air_lp: f64,
    pub(crate) air_alpha: f64,
}

impl Solver {
    /// Builds a model for `sample_rate` with the default Violin profile.
    pub fn new(sample_rate: f64) -> Self {
        Self::from_validated(sample_rate, crate::profile::presets::violin_profile(), None)
    }

    /// Builds a model from a validated `profile`, allowing viola/cello/bass profiles to be
    /// swapped without changing the solver.
    pub fn with_profile(sample_rate: f64, profile: InstrumentProfile) -> Result<Self, ProfileError> {
        Self::with_profile_and_hooks(sample_rate, profile, None)
    }

    /// Builds a model with an optional non-serializable instrument hook.
    pub fn with_profile_and_hooks(
        sample_rate: f64,
        profile: InstrumentProfile,
        hooks: Option<Box<dyn InstrumentHooks>>,
    ) -> Result<Self, ProfileError> {
        profile.validate()?;
        Ok(Self::from_validated(sample_rate, profile, hooks))
    }

    fn from_validated(sample_rate: f64, profile: InstrumentProfile, hooks: Option<Box<dyn InstrumentHooks>>) -> Self {
        let sample_rate = sanitize_solver_rate(sample_rate);
        let storage_rate = profile.quality.max_solver_rate_hz().max(sample_rate);
        let string_count = profile.strings.len().clamp(1, STRINGS);
        let a4 = profile.tuning.a4_hz;
        let strings = std::array::from_fn(|i| {
            let string_profile = &profile.strings[i.min(profile.strings.len().saturating_sub(1))];
            StringState::new(i, sample_rate, storage_rate, string_profile, a4)
        });
        let rosin_tables = RosinTables::new(profile.rosin, sample_rate);
        let sympathetic_scale = profile.quality.level(QualityLevel::Balanced).sympathetic_scale;
        let mut model = Self {
            body: Body::new(&profile.body, sample_rate),
            profile,
            hooks,
            denormals: Flush::detect(),
            sample_rate,
            strings,
            string_count,
            quality_level: QualityLevel::Balanced,
            sympathetic_scale,
            rosin_tables,
            controls: Controls::DEFAULT,
            coefficients_dirty: true,
            lifetimes: NoteLifetimes::default(),
            next_seq: 0,
            time: 0.0,
            vibrato_phase: 0.0,
            bow_speed_now: 0.0,
            last_release: 0.12,
            last_pizzicato: false,
            knock_pending: 0.0,
            knock_tail: 0.0,
            control_clock: 0,
            dt: 1.0 / sample_rate,
            control_div: 1,
            pos_alpha: 1.0,
            pad_alpha: 1.0,
            contact_alpha: 1.0,
            speed_attack_alpha: 1.0,
            speed_release_alpha: 1.0,
            env_decay: 0.0,
            total_impedance: 0.0,
            legato_time: 0.08,
            vibrato_delay: 0.20,
            attack_sharpness: 0.55,
            humanize: 0.20,
            play_mode: PlayMode::Expression,
            auto_bow: true,
            bow_direction: BowDirection::Down,
            next_bow_direction: BowDirection::Down,
            phrase_idle: 0.0,
            last_string: None,
            last_key: 0,
            humanizer: Humanizer::new(HUMANIZE_SEED),
            vibrato_drift_phase: 0.0,
            vibrato_depth_mod: 1.0,
            expression_min: EXPRESSION_DEFAULT_MIN,
            expression_max: EXPRESSION_DEFAULT_MAX,
            bow_reversal_time: 0.02,
            shift_feathering: 0.35,
            string_crossing_dip: 0.35,
            legato_threshold_s: 0.03,
            bow_reversal_left: 0.0,
            bow_reversal_window: 0.0,
            bow_reversal_captured: 0.0,
            reversal_damping: 0.0,
            crossing_dip_left: 0.0,
            crossing_dip_window: STRING_CROSSING_DIP_TIME,
            crossing_dip_envelope: 0.0,
            has_recent_stroke: false,
            last_note_off_time: -1.0,
            pad_contact_alpha: 1.0,
            feather_alpha: 1.0,
            force_alpha: 1.0,
            loss_gain_alpha: 1.0,
            bow_fraction_alpha: 1.0,
            performance_profile: PerformanceStyle::Manual,
            smoothing_scale: 1.0,
            vibrato_coupling_scale: 1.0,
            bow_noise_floor: 0.0,
            resonance_balance: 1.0,
            articulation: Articulation::Auto,
            harmonic_mode: HarmonicMode::Off,
            stroke_variation: 0.0,
            chord_roll_s: 0.0,
            pending: [PendingNote::IDLE; MAX_PENDING_NOTES],
            roll_group_time: -1.0e9,
            roll_index: 0,
            pressure_vibrato_depth: 0.0,
            pressure_vibrato_rate: 0.0,
            vibrato_pressure_depth_scale: 1.0,
            vibrato_pressure_rate_scale: 1.0,
            pv_depth_attack_alpha: 1.0,
            pv_depth_release_alpha: 1.0,
            pv_rate_attack_alpha: 1.0,
            pv_rate_release_alpha: 1.0,
            tremolo_phase: 0.0,
            tremolo_gain: 1.0,
            tremolo_alpha: 1.0,
            air_lp: 0.0,
            air_alpha: 0.0,
        };
        model.refresh_rate_constants();
        let modes = model.profile.quality.level(QualityLevel::Balanced).modes.min(model.body.mode_count().max(1));
        model.body.set_active_modes(modes);
        model.reset();
        model
    }

    /// Swaps in a validated profile and rebuilds the solver tables in place.
    ///
    /// Profile data is cloned into the solver's fixed-size state; call off the audio thread.
    pub fn reprofile(&mut self, profile: InstrumentProfile) -> Result<(), ProfileError> {
        profile.validate()?;
        let rate = profile.quality.level(self.quality_level).solver_rate_hz;
        self.profile = profile;
        self.string_count = self.profile.strings.len().clamp(1, STRINGS);
        self.prepare(rate);
        Ok(())
    }

    /// Applies the thread's FTZ/DAZ guard for the upcoming block (solver guard).
    pub fn begin_block(&mut self) {
        self.denormals.apply();
    }

    /// The active instrument profile.
    pub fn profile(&self) -> &InstrumentProfile {
        &self.profile
    }

    /// The internal solver rate currently used by the active quality mode, Hz.
    pub fn solver_rate(&self) -> f64 {
        self.sample_rate
    }

    pub(crate) fn refresh_rate_constants(&mut self) {
        let sr = self.sample_rate.max(1.0);
        let dt = 1.0 / sr;
        self.dt = dt;
        self.control_div = (sr / CONTROL_RATE_HZ).round().max(1.0) as u32;
        let control_dt = f64::from(self.control_div.max(1)) / sr;
        let smooth = self.smoothing_scale.clamp(0.25, 4.0);
        self.pos_alpha = (-dt / (self.profile.bow.position_tau_s.max(1e-6) * smooth)).exp();
        self.pad_alpha = (-control_dt / (self.profile.fingerboard.pad_smooth_tau_s.max(1e-5) * smooth)).exp();
        self.contact_alpha = (-control_dt / (self.profile.bow.contact_tau_s.max(1e-5) * smooth)).exp();
        self.speed_attack_alpha = (-control_dt / (self.profile.bow.speed_attack_tau_s.max(1e-5) * smooth)).exp();
        self.speed_release_alpha = (-control_dt / (self.profile.bow.speed_release_tau_s.max(1e-5) * smooth)).exp();
        self.env_decay = (-dt / STRING_ENVELOPE_TAU).exp();
        self.pad_contact_alpha = 1.0 - (-dt / PAD_CONTACT_TAU_S).exp();
        self.feather_alpha = 1.0 - (-control_dt / (FEATHER_TAU_S * smooth)).exp();
        self.force_alpha = 1.0 - (-dt / (FORCE_SMOOTH_TAU_S * smooth)).exp();
        self.loss_gain_alpha = 1.0 - (-dt / (LOSS_GAIN_SMOOTH_TAU_S * smooth)).exp();
        self.bow_fraction_alpha = 1.0 - (-dt / (BOW_FRACTION_TAU_S * smooth)).exp();
        let character = self.profile.character;
        self.pv_depth_attack_alpha = 1.0 - (-control_dt / character.pressure_vibrato_depth_attack_s).exp();
        self.pv_depth_release_alpha = 1.0 - (-control_dt / character.pressure_vibrato_depth_release_s).exp();
        self.pv_rate_attack_alpha = 1.0 - (-control_dt / character.pressure_vibrato_rate_attack_s).exp();
        self.pv_rate_release_alpha = 1.0 - (-control_dt / character.pressure_vibrato_rate_release_s).exp();
        self.tremolo_alpha = 1.0 - (-control_dt / character.tremolo_smooth_s).exp();
        self.air_alpha = 1.0 - (-TAU * character.air_corner_hz / sr).exp();
        let mut total = 0.0;
        for string in self.strings.iter().take(self.string_count) {
            if string.impedance.is_finite() {
                total += string.impedance;
            }
        }
        self.total_impedance = if total.is_finite() { total } else { 0.0 };
    }

    /// Rebuilds everything for `sample_rate` (off the audio thread).
    pub fn prepare(&mut self, sample_rate: f64) {
        let sample_rate = sanitize_solver_rate(sample_rate);
        self.sample_rate = sample_rate;
        let storage_rate = self.profile.quality.max_solver_rate_hz().max(sample_rate);
        let a4 = self.profile.tuning.a4_hz;
        self.string_count = self.profile.strings.len().clamp(1, STRINGS);
        for i in 0..self.string_count {
            let string_profile = &self.profile.strings[i.min(self.profile.strings.len().saturating_sub(1))];
            self.strings[i].prepare(sample_rate, storage_rate, string_profile, a4);
        }
        self.body.prepare(&self.profile.body, sample_rate);
        let mode = self.profile.quality.level(self.quality_level);
        self.sympathetic_scale = mode.sympathetic_scale.clamp(0.0, 1.0);
        let modes = mode.modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.rosin_tables = RosinTables::new(self.profile.rosin, sample_rate);
        self.refresh_rate_constants();
        self.lifetimes.finish_all();
        self.reset();
    }

    /// Clears all signal state.
    pub fn reset(&mut self) {
        self.lifetimes.finish_all();
        for string in &mut self.strings {
            string.reset(self.sample_rate);
        }
        self.body.reset();
        let modes = self.profile.quality.level(self.quality_level).modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.next_seq = 0;
        self.time = 0.0;
        self.vibrato_phase = 0.0;
        self.bow_speed_now = 0.0;
        self.knock_pending = 0.0;
        self.knock_tail = 0.0;
        self.control_clock = 0;
        self.controls = Controls::DEFAULT;
        self.bow_direction = BowDirection::Down;
        self.next_bow_direction = BowDirection::Down;
        self.phrase_idle = 0.0;
        self.last_string = None;
        self.last_key = 0;
        self.humanizer.reset(HUMANIZE_SEED);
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

    /// Immediate panic: silences every string and the body, clears stick-slip state and
    /// lifetimes, without waiting for release envelopes.
    pub fn panic(&mut self) {
        self.lifetimes.finish_all();
        for string in &mut self.strings {
            string.reset(self.sample_rate);
        }
        self.body.reset();
        let modes = self.profile.quality.level(self.quality_level).modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.next_seq = 0;
        self.time = 0.0;
        self.vibrato_phase = 0.0;
        self.bow_speed_now = 0.0;
        self.knock_pending = 0.0;
        self.knock_tail = 0.0;
        self.control_clock = 0;
        self.bow_direction = BowDirection::Down;
        self.next_bow_direction = BowDirection::Down;
        self.phrase_idle = 0.0;
        self.last_string = None;
        self.last_key = 0;
        self.humanizer.reset(HUMANIZE_SEED);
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

    /// Selects the modal count, solver rate and sympathetic scale of a quality level.
    /// Returns whether the solver rate (and therefore the resampler) changed.
    pub fn set_quality(&mut self, level: QualityLevel) -> bool {
        let mode = self.profile.quality.level(level);
        let rate = mode.solver_rate_hz;
        let rate_changed = (rate - self.sample_rate).abs() > 1e-6;
        self.quality_level = level;
        self.sympathetic_scale = mode.sympathetic_scale.clamp(0.0, 1.0);
        if rate_changed {
            let old_rate = self.sample_rate.max(1.0);
            let ratio = rate / old_rate;
            self.sample_rate = rate;
            self.rosin_tables = RosinTables::new(self.profile.rosin, rate);
            for i in 0..self.strings.len() {
                // Preserve the note slot, timing, contact and friction state. The delay lines
                // restart at the new solver rate, so a held note's wave transient restarts while
                // its bowing continues.
                let note = self.strings[i].note;
                let old_awake = self.strings[i].awake;
                let old_envelope = self.strings[i].envelope;
                let pad_pressure = self.strings[i].pad_pressure;
                let bow_contact = self.strings[i].bow_contact;
                let pad_contact = self.strings[i].pad_contact;
                let feather_now = self.strings[i].feather_now;
                let force_now = self.strings[i].force_now;
                let loss_gain_now = self.strings[i].loss_gain_now;
                let torsion_gain_now = self.strings[i].torsion_gain_now;
                let bow_fraction_now = self.strings[i].bow_fraction_now;
                let sound_len_now = self.strings[i].sound_len_now * ratio;
                let full_len_now = self.strings[i].full_len_now * ratio;
                let pluck = self.strings[i].pluck;
                let friction = self.strings[i].friction;
                self.strings[i].reset(rate);
                self.strings[i].note = note;
                self.strings[i].pad_pressure = pad_pressure;
                self.strings[i].bow_contact = bow_contact;
                self.strings[i].pad_contact = pad_contact;
                self.strings[i].feather_now = feather_now;
                self.strings[i].force_now = force_now;
                self.strings[i].loss_gain_now = loss_gain_now;
                self.strings[i].torsion_gain_now = torsion_gain_now;
                self.strings[i].bow_fraction_now = bow_fraction_now;
                self.strings[i].sound_len_now = sound_len_now;
                self.strings[i].full_len_now = full_len_now;
                self.strings[i].pluck = pluck;
                self.strings[i].friction = friction;
                if note.active || old_awake {
                    self.strings[i].awake = true;
                    self.strings[i].envelope = old_envelope;
                }
            }
            self.body.prepare(&self.profile.body, rate);
            self.refresh_rate_constants();
            self.control_clock = 0;
        }
        let modes = mode.modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.coefficients_dirty = true;
        rate_changed
    }

    /// Triggers a body knock, scaling the profile's knock gain.
    pub fn trigger_body_knock(&mut self, amount: f64) {
        if !amount.is_finite() || amount <= 0.0 {
            return;
        }
        let amplitude = amount.clamp(0.0, 1.0) * self.profile.body.knock_gain;
        self.body.knock(amplitude);
        self.knock_tail = self.knock_tail.max(0.8);
    }

    /// Number of body modes currently updating.
    pub fn active_modal_count(&self) -> usize {
        self.body.active_modes()
    }

    /// Number of body modes awake on the last processed sample (tests).
    pub fn awake_modal_count(&self) -> usize {
        self.body.awake_modes()
    }

    /// Records the current Pizzicato switch for note starts.
    pub fn set_pizzicato(&mut self, on: bool) {
        self.last_pizzicato = on;
    }

    /// Records the release time used by note-offs before the next block.
    pub fn set_release(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 {
            self.last_release = seconds.clamp(0.02, 1.5);
        }
    }

    #[cfg(test)]
    pub(crate) fn strings_awake_for_test(&self) -> [bool; STRINGS] {
        std::array::from_fn(|i| i < self.string_count && self.strings[i].awake)
    }

    fn update_control_tick(&mut self) {
        let control_dt = f64::from(self.control_div.max(1)) / self.sample_rate.max(1.0);
        let controls = self.controls;
        self.last_release = controls.release_seconds.clamp(0.02, 1.5);
        // Slow seeded drift of vibrato depth/rate avoids a robotic constant sinusoid.
        self.vibrato_drift_phase += TAU * 0.31 * control_dt;
        if self.vibrato_drift_phase > TAU {
            self.vibrato_drift_phase -= TAU;
        }
        let (drift_sin, drift_cos) = self.vibrato_drift_phase.sin_cos();
        self.vibrato_depth_mod = 1.0 + 0.09 * drift_sin;
        let rate_mod = 1.0 + 0.04 * drift_cos;
        // Finger pressure lifts vibrato width faster than rate, and lets both settle on release.
        let pressure_target = (controls.pressure_vibrato.clamp(0.0, 1.0)
            * self.vibrato_coupling_scale
            * controls.finger_pressure.clamp(0.0, 1.0))
        .clamp(0.0, 1.0);
        let depth_alpha = if pressure_target > self.pressure_vibrato_depth {
            self.pv_depth_attack_alpha
        } else {
            self.pv_depth_release_alpha
        };
        let rate_alpha = if pressure_target > self.pressure_vibrato_rate {
            self.pv_rate_attack_alpha
        } else {
            self.pv_rate_release_alpha
        };
        let character = self.profile.character;
        self.pressure_vibrato_depth += (pressure_target - self.pressure_vibrato_depth) * depth_alpha;
        self.pressure_vibrato_rate += (pressure_target - self.pressure_vibrato_rate) * rate_alpha;
        self.vibrato_pressure_depth_scale = 1.0 + character.pressure_vibrato_depth_gain * self.pressure_vibrato_depth;
        self.vibrato_pressure_rate_scale = 1.0 + character.pressure_vibrato_rate_gain * self.pressure_vibrato_rate;
        let vibrato_rate_scale = self.profile.performance.vibrato_rate_scale.max(0.0);
        self.vibrato_phase += TAU
            * controls.vibrato_rate.max(0.0)
            * self.vibrato_pressure_rate_scale
            * rate_mod
            * vibrato_rate_scale
            * control_dt;
        if self.vibrato_phase > TAU {
            self.vibrato_phase -= TAU;
        }
        // Tremolo pulses the bow speed/force while a tremolo note is down.
        let tremolo_hz = self.profile.character.tremolo_hz.max(0.0);
        self.tremolo_phase += TAU * tremolo_hz * control_dt;
        if self.tremolo_phase > TAU {
            self.tremolo_phase -= TAU;
        }
        let tremolo_pulse = 0.5 - 0.5 * self.tremolo_phase.cos();
        let tremolo_active =
            self.strings.iter().take(self.string_count).any(|string| {
                string.note.active && string.note.down && string.note.articulation == Articulation::Tremolo
            });
        let tremolo_target = if tremolo_active { 0.40 + 0.60 * tremolo_pulse } else { 1.0 };
        self.tremolo_gain += (tremolo_target - self.tremolo_gain) * self.tremolo_alpha;
        if (tremolo_target - self.tremolo_gain).abs() < 1e-6 {
            self.tremolo_gain = tremolo_target;
        }
        let mut bowed_down = false;
        let mut lifting_scale = 0.0f64;
        let mut pitch_speed_scale = 1.0f64;
        for string in self.strings.iter().take(self.string_count) {
            if string.note.active && !string.note.pizzicato {
                if string.note.down {
                    bowed_down = true;
                } else if string.note.lifting {
                    lifting_scale = lifting_scale.max(string.note.lift_scale());
                }
                if string.note.down || string.note.lifting {
                    // Short high strings need a faster bow stroke to stay in a clean
                    // Helmholtz motion: scale speed with sqrt(frequency / A4), gently capped.
                    let scale = fastmath::exp2((string.note.glide_key - 69.0) / 24.0).clamp(1.0, 2.5);
                    pitch_speed_scale = pitch_speed_scale.max(scale);
                }
            }
        }
        let pressure_speed = 1.0 + 0.6 * controls.pressure.clamp(0.0, 1.0);
        let performance_speed_scale = self.profile.performance.bow_speed_scale
            * self.hooks.as_deref().map_or(1.0, |hooks| hooks.bow_hair_scale(&self.profile));
        let mut base_speed = if self.play_mode == PlayMode::RawPhysics {
            controls.bow_speed * controls.expression.clamp(0.0, 2.0)
        } else {
            controls.bow_speed * pressure_speed * pitch_speed_scale * self.physical_expression(controls.expression)
        };
        if tremolo_active {
            base_speed *= self.tremolo_gain;
        }
        base_speed *= performance_speed_scale;
        let speed_target = if bowed_down {
            base_speed
        } else if lifting_scale > 0.0 {
            base_speed * lifting_scale
        } else {
            0.0
        };
        if self.bow_reversal_left > 0.0 && self.bow_reversal_window > 1e-6 {
            self.bow_reversal_left = (self.bow_reversal_left - control_dt).max(0.0);
            let elapsed = self.bow_reversal_window - self.bow_reversal_left;
            let down = self.bow_reversal_window * 0.55;
            let up = (self.bow_reversal_window - down).max(1e-6);
            if elapsed < down {
                let t = (elapsed / down).clamp(0.0, 1.0);
                let smooth = t * t * (3.0 - 2.0 * t);
                self.bow_speed_now = self.bow_reversal_captured * (1.0 - smooth);
                self.reversal_damping = (1.0 - smooth).clamp(0.0, 1.0);
            } else {
                let t = ((elapsed - down) / up).clamp(0.0, 1.0);
                let smooth = t * t * (3.0 - 2.0 * t);
                self.bow_speed_now = speed_target * smooth;
                self.reversal_damping = 0.0;
            }
            if self.bow_reversal_left <= 0.0 {
                self.bow_reversal_window = 0.0;
                self.bow_reversal_captured = 0.0;
                self.reversal_damping = 0.0;
                self.bow_speed_now = speed_target;
            }
            self.bow_speed_now = if self.bow_speed_now.is_finite() { self.bow_speed_now.clamp(0.0, 4.0) } else { 0.0 };
        } else {
            let alpha =
                if speed_target > self.bow_speed_now { self.speed_attack_alpha } else { self.speed_release_alpha };
            self.bow_speed_now = speed_target + (self.bow_speed_now - speed_target) * alpha;
            self.bow_speed_now = if self.bow_speed_now.is_finite() { self.bow_speed_now.clamp(0.0, 4.0) } else { 0.0 };
            self.reversal_damping = 0.0;
        }
        if self.crossing_dip_left > 0.0 && self.crossing_dip_window > 1e-6 {
            self.crossing_dip_left = (self.crossing_dip_left - control_dt).max(0.0);
            let elapsed = self.crossing_dip_window - self.crossing_dip_left;
            let t = (elapsed / self.crossing_dip_window).clamp(0.0, 1.0);
            self.crossing_dip_envelope = (std::f64::consts::PI * t).sin().clamp(0.0, 1.0);
            if self.crossing_dip_left <= 0.0 {
                self.crossing_dip_envelope = 0.0;
            }
        } else {
            self.crossing_dip_envelope = 0.0;
        }
        let finger_pressure = controls.finger_pressure.clamp(0.0, 1.0);
        let pad_alpha = self.pad_alpha;
        let contact_alpha = self.contact_alpha;
        let feather_alpha = self.feather_alpha;
        let shift_feathering = self.shift_feathering.clamp(0.0, 1.0);
        let raw_physics = self.play_mode == PlayMode::RawPhysics;
        let harmonic_active = self.harmonic_mode.is_active();
        for string in self.strings.iter_mut().take(self.string_count) {
            if string.note.active && string.note.gliding {
                string.note.glide_elapsed += control_dt;
                let t = if string.note.glide_time > 1e-6 {
                    (string.note.glide_elapsed / string.note.glide_time).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let eased = t * t * (3.0 - 2.0 * t);
                string.note.glide_key =
                    string.note.glide_from + (string.note.glide_target - string.note.glide_from) * eased;
                if t >= 1.0 {
                    string.note.glide_key = string.note.glide_target;
                    string.note.gliding = false;
                }
            }
            let feather_target = if !raw_physics && string.note.active && string.note.gliding {
                let interval = (string.note.glide_target - string.note.glide_from).abs();
                let wide = ((interval - 1.5) / 8.0).clamp(0.0, 1.0);
                shift_feathering * wide
            } else {
                0.0
            };
            string.feather_now += (feather_target - string.feather_now) * feather_alpha;
            if (feather_target - string.feather_now).abs() < 1e-4 {
                string.feather_now = feather_target;
            }
            let stopped = string.note.active && (string.note.key > string.open_key || harmonic_active);
            let pad_target = if stopped { finger_pressure } else { 0.0 };
            string.pad_pressure = pad_target + (string.pad_pressure - pad_target) * pad_alpha;
            if string.pad_pressure < 1e-7 {
                string.pad_pressure = 0.0;
            }
            let contact_target = if string.note.bowing() { 1.0 } else { 0.0 };
            string.bow_contact = contact_target + (string.bow_contact - contact_target) * contact_alpha;
            if string.bow_contact < 1e-5 && contact_target == 0.0 {
                string.bow_contact = 0.0;
            }
        }
    }

    /// Recomputes all per-string control-rate coefficients from the held 3 kHz control snapshot.
    fn refresh_caches(&mut self) {
        let controls = self.controls;
        let sr = self.sample_rate;
        let profile = &self.profile;
        let strings = &mut self.strings;
        let hooks = self.hooks.as_deref();
        let string_count = self.string_count;
        let a4 = profile.tuning.a4_hz;
        let mut hook_prep = [PrepState::ZERO; STRINGS];
        let mut hook_fault: [Option<ContactFault>; STRINGS] = [None; STRINGS];
        if let Some(hooks) = hooks {
            for index in 0..string_count {
                hook_prep[index] = hooks.string_prep(profile, index);
                hook_fault[index] = hooks.contact_fault(profile, index);
            }
        }
        let hook_bow_force = hooks.map_or(1.0, |hooks| hooks.bow_force_scale(profile));
        let hook_bow_hair = hooks.map_or(1.0, |hooks| hooks.bow_hair_scale(profile));
        let performance_bow_force = profile.performance.bow_force_scale;
        let stroke_force_scale = profile.performance.stroke_force_scale;
        let stroke_noise_scale = profile.performance.stroke_noise_scale.max(0.0);
        let vibrato_depth_scale = profile.performance.vibrato_depth_scale.max(0.0);
        let strokes = profile.performance.strokes;
        let pad_impedance_max = profile.fingerboard.pad_impedance_max;
        let pressure_exponent = profile.fingerboard.pressure_exponent;
        let pad_width_m = profile.fingerboard.pad_width_m;
        let scale_length_m = profile.scale_length_m;
        let damping = (controls.damping.clamp(0.0, 1.0) + 0.4 * controls.mute.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let damping_scale = 2.0 - 1.75 * controls.damping.clamp(0.0, 1.0);
        let pole_scale = REFERENCE_RATE / sr;
        let prep = controls.string_prep.clamp(0.0, 1.0);
        let global_pressure = controls.pressure.clamp(0.0, 1.0);
        let vibrato_depth = controls.vibrato_depth_cents.max(0.0)
            * self.vibrato_depth_mod.max(0.0)
            * self.vibrato_pressure_depth_scale.max(0.0)
            * vibrato_depth_scale;
        let vibrato_sin = if vibrato_depth > 0.0 { self.vibrato_phase.sin() } else { 0.0 };
        let vibrato_delay = self.vibrato_delay;
        let attack_sharpness = self.attack_sharpness;
        let harmonic_mode = self.harmonic_mode;
        let harmonic_active = harmonic_mode.is_active();
        let harmonic_ratio = harmonic_mode.ratio();
        let hair_tilt = (controls.hair_tilt.clamp(0.0, 1.0) - 0.5) * 2.0;
        let engagement = (controls.bow_engagement.clamp(0.0, 1.0) - 0.5) * 2.0;
        let character = profile.character;
        let bow_force_scale =
            (1.0 + character.hair_tilt_force_gain * hair_tilt) * (1.0 + character.engagement_force_gain * engagement);
        let bow_rosin_scale = ((1.0 + character.hair_tilt_rosin_gain * hair_tilt)
            * (1.0 + character.engagement_rosin_gain * engagement))
            .clamp(0.3, 2.5);
        let raw_physics = self.play_mode == PlayMode::RawPhysics;
        let crossing_dip = if raw_physics {
            0.0
        } else {
            self.string_crossing_dip.clamp(0.0, 1.0) * self.crossing_dip_envelope.clamp(0.0, 1.0)
        };
        let reversal_damping = self.reversal_damping.clamp(0.0, 1.0);
        let cc74_scale = fastmath::exp2((controls.cc74.clamp(0.0, 1.0) - 0.5) * 2.0);
        let pitch_bend = controls.pitch_bend.clamp(-1.0, 1.0) * 2.0;
        let force_share = {
            let bowed_count = strings.iter().take(string_count).filter(|string| string.note.bowing()).count();
            if bowed_count >= 2 { 0.65 } else { 1.0 }
        };
        let mut active_keys = [0u8; STRINGS];
        let mut active_count = 0usize;
        for string in strings.iter().take(string_count) {
            if string.note.active {
                active_keys[active_count] = string.note.key;
                active_count += 1;
            }
        }
        for (index, string) in strings.iter_mut().enumerate().take(string_count) {
            let mut cache = string.cache;
            let note = string.note;
            let active_note = note.active;
            let harmonic_here = active_note && harmonic_active;
            let mut pressure = string.pad_pressure.clamp(0.0, 1.0);
            if harmonic_here {
                pressure *= character.harmonic_node_pressure_scale;
            }
            let feather = (string.feather_now.clamp(0.0, 1.0) * MAX_SHIFT_FEATHER_FRACTION).clamp(0.0, 1.0);
            if feather > 0.0 && !raw_physics {
                let floor = if pressure >= 0.5 { 0.5 } else { pressure };
                pressure = (pressure * (1.0 - feather)).max(floor).clamp(0.0, 1.0);
            }
            let r = pad_impedance_max
                * if (pressure_exponent - 4.0).abs() < 1e-12 {
                    let p2 = pressure * pressure;
                    p2 * p2
                } else {
                    pressure.powf(pressure_exponent)
                };
            let pad_r = if r.is_finite() { r } else { 0.0 };
            cache.pad_r = pad_r;
            cache.pad_inv = 1.0 / (2.0 + pad_r);

            let velocity = f64::from(note.velocity);
            let pressure_expr = note.expression.value(NoteExpressionKind::Pressure);
            let pressure_total = (global_pressure + pressure_expr).clamp(0.0, 2.5);
            let key_freq =
                if active_note { frequency_for_key(a4, note.glide_key.clamp(0.0, 127.0)) } else { string.open_freq };
            let base_freq = if harmonic_here {
                if harmonic_mode.is_natural() { string.open_freq * harmonic_ratio } else { key_freq * harmonic_ratio }
            } else {
                key_freq
            };
            let register = &profile.performance.register;
            let register_gain = if register.low_hz > 0.0 && base_freq < register.low_hz {
                register.low_gain
            } else if register.high_hz > 0.0 && base_freq > register.high_hz {
                register.high_gain
            } else {
                1.0
            };
            let hook_gain = hooks.map_or(1.0, |hooks| hooks.register_gain(profile, base_freq));
            let hook_stroke_force = hooks.map_or(1.0, |hooks| hooks.stroke_force_scale(profile, index));
            let hook_stroke_force = if hook_stroke_force.is_finite() { hook_stroke_force } else { 1.0 };
            let stroke_scale = StrokeKind::resolve(note.articulation, note.slurred).force_scale(&strokes)
                * stroke_force_scale
                * hook_stroke_force;
            if raw_physics {
                cache.normal_force = controls.bow_force
                    * (0.45 + 0.65 * velocity)
                    * (1.0 + 1.2 * pressure_total)
                    * force_share
                    * bow_force_scale
                    * performance_bow_force
                    * hook_bow_force
                    * hook_bow_hair
                    * register_gain
                    * hook_gain
                    * stroke_scale;
                cache.rosin_scale = bow_rosin_scale;
                cache.noise_boost = (hook_prep[index].noise + hook_prep[index].buzz).clamp(0.0, 1.0);
            } else {
                let force_mult = 1.0 + 0.6 * pressure_total + 0.2 * pressure_total * pressure_total;
                let mut force = controls.bow_force * force_mult * note.force_scale * force_share * bow_force_scale;
                let mut rosin = (note.rosin_scale + 0.35 * pressure_total) * bow_rosin_scale;
                let mut noise_boost = 0.20 * pressure_total;
                if active_note && !note.pizzicato {
                    let lift = note.lift_scale();
                    let age = (note.age - note.attack_delay).max(0.0);
                    if note.legato {
                        force *= lift;
                    } else if note.crossing {
                        let pitch_attack = (string.open_freq / base_freq.max(1.0)).clamp(0.18, 1.0);
                        let t = (age / (0.012 * pitch_attack)).clamp(0.0, 1.0);
                        let entry = t * t * (3.0 - 2.0 * t);
                        force *= (0.45 + 0.55 * entry) * lift;
                        rosin *= 0.5 + 0.5 * entry;
                        noise_boost += 0.10 * (1.0 - entry) * stroke_noise_scale;
                    } else {
                        let base = (0.045 - 0.035 * attack_sharpness).clamp(0.008, 0.06);
                        let vel = note.attack_velocity.clamp(0.0, 1.0);
                        let pitch_attack = (string.open_freq / base_freq.max(1.0)).clamp(0.18, 1.0);
                        let attack_time =
                            base * (1.35 - 0.75 * vel).clamp(0.35, 1.35) * note.attack_time_scale * pitch_attack;
                        let t = if attack_time > 1e-6 { (age / attack_time).clamp(0.0, 1.0) } else { 1.0 };
                        let entry = t * t * (3.0 - 2.0 * t);
                        let accent = vel
                            * (0.4 + 0.8 * attack_sharpness)
                            * if note.articulation == Articulation::Martele { 1.35 } else { 1.0 };
                        let force_boost = 1.0 + accent * 0.7 * (1.0 - entry);
                        force *= entry * force_boost * lift;
                        rosin *= 1.0 + accent * 0.9 * (1.0 - entry) * (1.0 - entry);
                        noise_boost += accent * 0.25 * (1.0 - entry) * (1.0 - entry) * stroke_noise_scale;
                    }
                    if note.articulation == Articulation::Tremolo && note.down {
                        force *= 0.45 + 0.55 * self.tremolo_gain;
                    }
                }
                if harmonic_here {
                    force *= character.harmonic_force_scale;
                }
                if crossing_dip > 0.0 {
                    force *= (1.0 - 0.30 * crossing_dip).max(0.5);
                }
                force *=
                    performance_bow_force * hook_bow_force * hook_bow_hair * register_gain * hook_gain * stroke_scale;
                noise_boost += hook_prep[index].noise + hook_prep[index].buzz;
                cache.normal_force = if force.is_finite() { force.clamp(0.0, 1e3) } else { 0.0 };
                cache.rosin_scale = if rosin.is_finite() { rosin.clamp(0.0, 4.0) } else { 1.0 };
                cache.noise_boost = if noise_boost.is_finite() { noise_boost.clamp(0.0, 1.0) } else { 0.0 };
            }
            if let Some(fault) = hook_fault[index] {
                match fault {
                    ContactFault::DropBow => cache.normal_force = 0.0,
                    ContactFault::Buzz => cache.noise_boost = 1.0,
                    ContactFault::Slip => cache.normal_force *= 0.5,
                    ContactFault::Stick => cache.normal_force = (cache.normal_force * 1.25).min(1e3),
                }
            }

            let releasing = active_note && note.releasing;
            let is_open_note = active_note && note.key == string.open_key && !harmonic_here;
            let mut semitones = 0.0;
            if active_note {
                semitones +=
                    pitch_bend + note.expression.value(NoteExpressionKind::Pitch) + note.intonation_cents / 100.0;
            }
            if active_note && !is_open_note {
                let onset = ((note.age - vibrato_delay) / 0.25).clamp(0.0, 1.0);
                let onset = onset * onset * (3.0 - 2.0 * onset);
                let vibrato_cents = vibrato_depth * onset;
                semitones += vibrato_sin * vibrato_cents / 100.0;
            }
            let target_freq =
                (base_freq * fastmath::exp2(semitones / 12.0)).clamp(20.0, MAX_STRING_FREQUENCY_RATE * sr);
            let tuned_freq = if active_note && !string.note.pizzicato {
                (target_freq * fastmath::exp2(-bowed_pitch_sharp_cents(profile, target_freq) / 1200.0))
                    .clamp(20.0, MAX_STRING_FREQUENCY_RATE * sr)
            } else {
                target_freq
            };
            let finger_pressure = controls.finger_pressure.clamp(0.0, 1.0);
            let node_pressure =
                if harmonic_here { finger_pressure * character.harmonic_node_pressure_scale } else { finger_pressure };
            let target_pad_r = pad_impedance_max * node_pressure.powf(pressure_exponent);
            let sounding_stopped = active_note && (note.key > string.open_key || harmonic_here) && target_pad_r > 1.0;
            let open_tuned_freq = (string.open_freq
                * fastmath::exp2(-bowed_pitch_sharp_cents(profile, string.open_freq) / 1200.0))
            .clamp(20.0, MAX_STRING_FREQUENCY_RATE * sr);
            let f_sound = if active_note && (is_open_note || sounding_stopped) { tuned_freq } else { string.open_freq };
            let register_damping = if register.low_hz > 0.0 && f_sound < register.low_hz {
                register.low_damping_scale
            } else if register.high_hz > 0.0 && f_sound > register.high_hz {
                register.high_damping_scale
            } else {
                1.0
            };
            let hook_damping = hooks.map_or(1.0, |hooks| hooks.register_damping_scale(profile, f_sound));
            let wolf_damping = if let Some(wolf) = profile.performance.wolf {
                let wolf_hz = effective_wolf_frequency(profile, hooks, &wolf);
                let bandwidth = (wolf_hz / wolf.q.max(1.0)).max(1.0);
                let proximity = (-((f_sound - wolf_hz) / bandwidth).powi(2)).exp();
                1.0 + wolf.output_gain * wolf.max_feedback * proximity
            } else {
                1.0
            };
            let prep_string = (prep + hook_prep[index].damping).clamp(0.0, 4.0);
            let natural_t60 = (string.base_t60_s
                * damping_scale
                * (1.0 - PREP_DAMPING * prep_string)
                * register_damping
                * hook_damping
                * wolf_damping)
                .max(0.05);
            let natural_trip = (-1000f64.ln() / (natural_t60 * f_sound)).exp();
            let ref_loss = (string.loss_pole_ref + 0.22 * damping).clamp(0.001, 0.999);
            let loss_a = ref_loss.powf(pole_scale * LOSS_FILTER_SCALE);
            let loss_r = loss_highpass_pole(loss_a, f_sound, sr, natural_trip);
            let loss_mag = loop_loss_magnitude(loss_a, f_sound, sr) * highpass_magnitude(loss_r, f_sound, sr);
            let loss_scale = if loss_mag.is_finite() && loss_mag > 1e-6 { 1.0 / loss_mag } else { 1.0 };
            cache.loss_a = loss_a;
            cache.loss_r = loss_r;
            cache.loss_b0 = loss_scale * (1.0 - loss_a);
            cache.loss_a1 = -(loss_a + loss_r);
            cache.loss_a2 = loss_a * loss_r;
            let torsion_loss_a = string.torsion_loss_pole_ref.powf(pole_scale * LOSS_FILTER_SCALE);
            cache.torsion_loss_a = torsion_loss_a;

            // Loss-filter phase delays at the loop fundamental (frames); reused when pitch and
            // damping have not changed since the last control tick.
            let phase_same = cache.phase_valid
                && (cache.phase_last_loss_a - loss_a).abs() <= 1e-15
                && (cache.phase_last_loss_r - loss_r).abs() <= 1e-15
                && (cache.phase_last_tuned - tuned_freq).abs() <= 1e-12
                && (cache.phase_last_open - string.open_freq).abs() <= 1e-15;
            if !phase_same {
                cache.phase_hv = loss_phase_delay(loss_a, loss_r, tuned_freq, sr);
                let open_natural_trip = (-1000f64.ln() / (natural_t60 * string.open_freq)).exp();
                let open_loss_r = loss_highpass_pole(loss_a, string.open_freq, sr, open_natural_trip);
                cache.open_phase_hv = loss_phase_delay(loss_a, open_loss_r, string.open_freq, sr);
                cache.phase_last_loss_a = loss_a;
                cache.phase_last_loss_r = loss_r;
                cache.phase_last_tuned = tuned_freq;
                cache.phase_last_open = string.open_freq;
                cache.phase_valid = true;
            }
            let full_freq = if is_open_note {
                tuned_freq
            } else if active_note && !sounding_stopped {
                open_tuned_freq
            } else if active_note && tuned_freq < open_tuned_freq {
                // A stopped note bent below its open string needs a speaking length longer than
                // the open string's. Extend the virtual full length to the requested target so
                // the later `sound_len <= full_len` clamp does not cancel the downward bend.
                tuned_freq
            } else {
                string.open_freq
            };
            let full_target = 0.5 * (sr / full_freq - cache.open_phase_hv);
            let full_target = full_target.max(4.0 * MIN_DELAY);
            let sound_target =
                if active_note { 0.5 * (sr / tuned_freq - cache.phase_hv).max(2.0 * MIN_DELAY) } else { full_target };
            cache.sound_target = sound_target.max(2.0 * MIN_DELAY);
            cache.full_target = full_target.max(cache.sound_target);

            let note_timbre = note.expression.value(NoteExpressionKind::Timbre);
            let dip_nudge = 1.0 + 0.18 * crossing_dip;
            let effective_bow_position =
                (controls.bridge_distance_m * dip_nudge * cc74_scale * fastmath::exp2((note_timbre - 0.5) * 2.0))
                    .clamp(0.004, 0.1);
            let physical_sound_length = if active_note && !is_open_note {
                scale_length_m * string.open_freq / target_freq.max(1.0)
            } else {
                scale_length_m
            };
            cache.bow_fraction = if active_note && !is_open_note {
                (effective_bow_position / physical_sound_length.max(0.01)).clamp(0.02, 0.45)
            } else {
                (effective_bow_position / scale_length_m.max(0.01)).clamp(0.02, 0.45)
            };
            let raw = [
                cache.bow_fraction,
                (0.45 - cache.bow_fraction).max(0.05),
                pad_width_m / scale_length_m.max(0.01),
                (0.55 - pad_width_m / scale_length_m.max(0.01)).max(0.05),
            ];
            let sum_raw: f64 = raw.iter().sum();
            cache.open_raw = raw;
            cache.open_min_raw = raw.iter().copied().fold(f64::INFINITY, f64::min);
            cache.open_inv_sum = 1.0 / sum_raw.max(1e-12);
            if is_open_note {
                let capacity = string.right[H][0].capacity();
                let max_raw = raw.iter().copied().fold(0.0_f64, f64::max);
                if max_raw > 0.0 {
                    let max_full = capacity * sum_raw / max_raw;
                    cache.full_target = cache.full_target.min(max_full);
                    cache.sound_target = cache.sound_target.min(max_full);
                }
            }
            cache.open_inv_free = [0.0; 16];
            for (mask, slot) in cache.open_inv_free.iter_mut().enumerate().skip(1) {
                let sum: f64 = (0..SEGMENTS).filter(|&i| mask & (1 << i) != 0).map(|i| raw[i]).sum();
                *slot = if sum > 0.0 { 1.0 / sum } else { 0.0 };
            }
            cache.pad_raw_gap = pad_width_m / scale_length_m.max(0.01) * (sr / (2.0 * string.open_freq));
            cache.torsion_scale = string.open_freq / string.torsion_freq;

            let natural = natural_trip;
            let mut gain = natural;
            if releasing {
                let target_t60 = if note.release_time > 1e-6 {
                    note.release_time.clamp(0.02, 1.5)
                } else {
                    controls.release_seconds.clamp(0.02, 1.5)
                };
                let rel = (-1000f64.ln() / (target_t60 * f_sound)).exp();
                if rel < gain {
                    gain = rel;
                }
            }
            cache.release_gain = if gain.is_finite() { gain.clamp(0.0, MAX_LOOP_GAIN) } else { 0.0 };
            let mut tgain: f64 = 0.90;
            if releasing {
                let tfreq = string.torsion_freq;
                let release_seconds = if note.release_time > 1e-6 {
                    note.release_time.clamp(0.02, 1.5)
                } else {
                    controls.release_seconds.clamp(0.02, 1.5)
                };
                let h = loop_loss_magnitude(torsion_loss_a, tfreq, sr);
                let rel = (-1000f64.ln() / (release_seconds * tfreq)).exp() / h;
                tgain = tgain.min(rel);
            }
            cache.torsion_gain = if tgain.is_finite() { tgain.clamp(0.0, 0.95) } else { 0.0 };
            if reversal_damping > 0.0 && f_sound > 0.0 {
                let smooth = self.smoothing_scale.clamp(0.25, 4.0);
                let extra = (-reversal_damping / (REVERSAL_DAMP_TAU_S * smooth * f_sound)).exp();
                cache.release_gain = (cache.release_gain * extra).clamp(0.0, MAX_LOOP_GAIN);
                cache.torsion_gain = (cache.torsion_gain * extra).clamp(0.0, 0.95);
            }
            string.cache = cache;
        }

        // Sparse, capped sympathetic coupling: with notes sounding, couple only the best
        // harmonic match(es) among idle strings, bounded by the awake string budget.
        let budget = AWAKE_STRING_BUDGET.saturating_sub(active_count).min(MAX_SYMPATHETIC);
        let mut chosen = [false; STRINGS];
        for _ in 0..budget {
            let mut best: Option<usize> = None;
            let mut best_score = i32::MAX;
            for index in 0..string_count {
                if strings[index].note.active || chosen[index] {
                    continue;
                }
                let mut score = i32::MAX;
                for key in &active_keys[..active_count] {
                    score = score.min(harmonic_score(strings[index].open_key, *key));
                }
                if score < best_score {
                    best_score = score;
                    best = Some(index);
                }
            }
            if let Some(index) = best {
                chosen[index] = true;
            } else {
                break;
            }
        }
        for index in 0..string_count {
            strings[index].sympathetic_slot = chosen[index];
        }
    }

    /// Advances every string, the bow and the body by one sample, returning the raw body output.
    pub fn process_sample(&mut self, controls: &Controls) -> f64 {
        let sr = self.sample_rate;
        let dt = self.dt;
        self.time += dt;
        self.advance_pending(dt);

        // A queued body knock is injected once before the modal bank updates.
        if self.knock_pending > 0.0 {
            let body_knock = if controls.body_knock.is_finite() {
                controls.body_knock.clamp(0.0, 1.0)
            } else {
                self.controls.body_knock
            };
            let amount = body_knock * self.knock_pending * self.profile.body.knock_gain;
            self.knock_pending = 0.0;
            if amount > 0.0 {
                self.body.knock(amount);
                self.knock_tail = self.knock_tail.max(0.8);
            }
        }
        if self.knock_tail > 0.0 {
            self.knock_tail = (self.knock_tail - dt).max(0.0);
        }

        let string_count = self.string_count;
        // Release timers and note ages advance at the internal solver rate so release timing is
        // independent of the control tick.
        let mut finished = [None; STRINGS];
        let mut spiccato_due = [false; STRINGS];
        for index in 0..string_count {
            let string = &mut self.strings[index];
            if string.note.active && string.note.releasing {
                string.note.release_left -= dt;
                if string.note.release_left <= 0.0 {
                    finished[index] = string.note.instance;
                    string.note = NoteState::IDLE;
                    string.pad_pressure = 0.0;
                }
            }
            if string.note.active {
                string.note.age += dt;
                if string.note.down && string.note.spiccato_left > 0.0 {
                    string.note.spiccato_left -= dt;
                    if string.note.spiccato_left <= 0.0 {
                        string.note.spiccato_left = 0.0;
                        spiccato_due[index] = true;
                    }
                }
                if string.note.lifting {
                    string.note.lift_elapsed += dt;
                    if string.note.lift_elapsed >= string.note.lift_time {
                        string.note.lift_elapsed = string.note.lift_time;
                        string.note.lifting = false;
                        self.coefficients_dirty = true;
                    }
                }
            }
        }
        for (index, due) in spiccato_due.into_iter().enumerate() {
            if due && self.strings[index].note.active && self.strings[index].note.down {
                let character = self.profile.character;
                self.release_string_with_lift(index, character.spiccato_release_s, character.spiccato_lift_s);
            }
        }
        for id in finished.into_iter().flatten() {
            self.lifetimes.finish(id);
            self.coefficients_dirty = true;
        }
        let any_down = (0..string_count).any(|index| self.strings[index].note.active && self.strings[index].note.down);
        if any_down {
            self.phrase_idle = 0.0;
        } else {
            self.phrase_idle += dt;
            if self.phrase_idle >= PHRASE_GAP_SECONDS {
                self.next_bow_direction = BowDirection::Down;
                self.has_recent_stroke = false;
            }
        }

        // Player/contact state and all pitch/loss/delay targets update at the fixed 3 kHz
        // control tick (or immediately after a note/expression change).
        let control_div = self.control_div.max(1);
        let control_tick = self.control_clock.is_multiple_of(control_div);
        self.control_clock = self.control_clock.wrapping_add(1);
        if control_tick {
            self.controls = controls.sanitized();
            self.update_control_tick();
            self.refresh_caches();
            self.coefficients_dirty = false;
        } else if self.coefficients_dirty {
            self.refresh_caches();
            self.coefficients_dirty = false;
        }

        let controls = self.controls;
        let body_scale = (0.4 + 1.2 * controls.body.clamp(0.0, 1.0)) * (1.0 - 0.35 * controls.mute.clamp(0.0, 1.0));
        let rosin_gain = 0.5 + controls.rosin.clamp(0.0, 1.0);
        let prep = controls.string_prep.clamp(0.0, 1.0);
        let hair_tilt = (controls.hair_tilt.clamp(0.0, 1.0) - 0.5) * 2.0;
        let engagement = (controls.bow_engagement.clamp(0.0, 1.0) - 0.5) * 2.0;
        let character = self.profile.character;
        let contact_noise =
            character.hair_tilt_noise * hair_tilt.abs() + character.engagement_noise * (-engagement).max(0.0);
        let bow_noise =
            (controls.bow_noise.clamp(0.0, 1.0).max(self.bow_noise_floor) + PREP_NOISE * prep + contact_noise)
                .clamp(0.0, 1.0);
        let direct_mix = self.profile.body.direct_bridge_mix;
        let pos_alpha = self.pos_alpha;
        let bow_speed_now = self.bow_speed_now;
        let sympathetic_scale = self.sympathetic_scale
            * self.profile.performance.sympathetic_scale.clamp(0.0, 4.0)
            * controls.string_resonance.clamp(0.0, 1.0)
            * self.resonance_balance.max(0.0);
        let harmonic_active = self.harmonic_mode.is_active();
        let env_decay = self.env_decay;
        let total_impedance = self.total_impedance;
        let pad_contact_alpha = self.pad_contact_alpha;
        let force_alpha = self.force_alpha;
        let loss_gain_alpha = self.loss_gain_alpha;
        let bow_fraction_alpha = self.bow_fraction_alpha;

        // --- 1. Per-string lengths, delays, pluck pulses and awake flags. ---
        let mut delays = [[[MIN_DELAY; SEGMENTS]; CHANNELS]; STRINGS];
        let mut pluck_force = [0.0f64; STRINGS];
        let mut awake = [false; STRINGS];
        for index in 0..string_count {
            let string = &mut self.strings[index];
            if string.note.active {
                string.awake = true;
            }
            awake[index] = string.awake;
            if !awake[index] {
                continue;
            }
            if string.pluck.left > 0.0 {
                let pluck_seconds = self.profile.bow.pluck_seconds;
                let elapsed = (pluck_seconds - string.pluck.left).clamp(0.0, pluck_seconds);
                let phase = elapsed / pluck_seconds.max(1e-6);
                let pulse = fastmath::sin_pi(phase);
                pluck_force[index] = string.pluck.amplitude * pulse * pulse;
                string.pluck.left -= dt;
                if string.pluck.left <= 0.0 {
                    string.pluck.left = 0.0;
                }
            }
            let cache = string.cache;
            string.bow_fraction_now += (cache.bow_fraction - string.bow_fraction_now) * bow_fraction_alpha;
            string.full_len_now = cache.full_target + (string.full_len_now - cache.full_target) * pos_alpha;
            string.sound_len_now = cache.sound_target + (string.sound_len_now - cache.sound_target) * pos_alpha;
            let full_len = string.full_len_now.max(4.0 * MIN_DELAY);
            let stopped = string.note.active && (string.note.key > string.open_key || harmonic_active);
            let pad_contact_target = if stopped { 1.0 } else { 0.0 };
            string.pad_contact += (pad_contact_target - string.pad_contact) * pad_contact_alpha;
            if (pad_contact_target - string.pad_contact).abs() < 1e-4 {
                string.pad_contact = pad_contact_target;
            }
            let sound_len = string.sound_len_now.max(2.0 * MIN_DELAY).min(full_len.max(2.0 * MIN_DELAY));
            let bow_fraction_now = string.bow_fraction_now.clamp(0.02, 0.45);
            let len0 = (bow_fraction_now * sound_len).clamp(MIN_DELAY, (sound_len - MIN_DELAY).max(MIN_DELAY));
            let len1 = (sound_len - len0).max(MIN_DELAY);
            let behind_total = full_len - (len0 + len1);
            let (len2, len3) = if behind_total >= 2.0 * MIN_DELAY {
                let raw_gap = cache.pad_raw_gap.clamp(MIN_DELAY, behind_total - MIN_DELAY);
                (raw_gap, behind_total - raw_gap)
            } else {
                (MIN_DELAY, MIN_DELAY)
            };
            let stopped_lengths = [len0, len1, len2, len3];
            let scale = full_len * cache.open_inv_sum;
            let open_lengths = if cache.open_min_raw * scale >= MIN_DELAY {
                cache.open_raw.map(|raw| raw * scale)
            } else {
                water_fill_plan(cache.open_raw, full_len, MIN_DELAY, &cache.open_inv_free)
            };
            let contact_mix = string.pad_contact.clamp(0.0, 1.0);
            let lengths =
                std::array::from_fn(|i| open_lengths[i] * (1.0 - contact_mix) + stopped_lengths[i] * contact_mix);
            delays[index][H] = lengths;
            delays[index][V] = lengths;
            delays[index][T] = lengths.map(|len| (len * cache.torsion_scale).max(MIN_DELAY));
        }

        // --- 2. Read every awake string's waveguide segments. ---
        let mut r_in = [[[0.0f64; SEGMENTS]; CHANNELS]; STRINGS];
        let mut l_in = [[[0.0f64; SEGMENTS]; CHANNELS]; STRINGS];
        for index in 0..string_count {
            if !awake[index] {
                continue;
            }
            let string = &self.strings[index];
            let capacity = string.right[H][0].capacity();
            for seg in 0..SEGMENTS {
                let tap = LineTap::new(capacity, delays[index][H][seg]);
                r_in[index][H][seg] = tap.read(&string.right[H][seg]);
                l_in[index][H][seg] = tap.read(&string.left[H][seg]);
                r_in[index][V][seg] = tap.read(&string.right[V][seg]);
                l_in[index][V][seg] = tap.read(&string.left[V][seg]);
                let tap = LineTap::new(capacity, delays[index][T][seg]);
                r_in[index][T][seg] = tap.read(&string.right[T][seg]);
                l_in[index][T][seg] = tap.read(&string.left[T][seg]);
            }
        }

        // --- 3. Bow node. ---
        let mut out_r = [[[0.0f64; SEGMENTS]; CHANNELS]; STRINGS];
        let mut out_l = [[[0.0f64; SEGMENTS]; CHANNELS]; STRINGS];
        {
            let tables = &self.rosin_tables;
            let strings = &mut self.strings;
            for index in 0..string_count {
                if !awake[index] {
                    continue;
                }
                let string = &mut strings[index];
                let bowed = string.note.bowing();
                let force_target = if bowed { string.cache.normal_force * string.bow_contact } else { 0.0 };
                string.force_now += (force_target - string.force_now) * force_alpha;
                if (force_target - string.force_now).abs() < 1e-8 {
                    string.force_now = force_target;
                }
                if !string.force_now.is_finite() {
                    string.force_now = 0.0;
                }
                let incoming_trans = r_in[index][H][0] + l_in[index][H][1];
                let incoming_tors = r_in[index][T][0] + l_in[index][T][1];
                let force = if bowed && string.bow_contact > 1e-5 && string.force_now > 1e-9 {
                    let solve_rosin = (rosin_gain * string.cache.rosin_scale).clamp(0.0, 8.0);
                    let solve_noise = (bow_noise + string.cache.noise_boost).clamp(0.0, 1.0);
                    string
                        .friction
                        .solve(
                            incoming_trans + incoming_tors,
                            bow_speed_now,
                            string.force_now,
                            solve_rosin,
                            solve_noise,
                            string.admittance,
                            string.inv_admittance,
                            tables,
                            dt,
                        )
                        .force
                } else {
                    if string.friction.temperature != 0.0 || string.friction.sliding {
                        string.friction.idle(dt, tables);
                    }
                    0.0
                };
                let f_trans = force * string.inv_two_z;
                let f_tors = force * string.inv_two_zt;
                out_r[index][H][1] = r_in[index][H][0] + f_trans;
                out_l[index][H][0] = l_in[index][H][1] + f_trans;
                out_r[index][T][1] = r_in[index][T][0] + f_tors;
                out_l[index][T][0] = l_in[index][T][1] + f_tors;
                out_r[index][V][1] = r_in[index][V][0];
                out_l[index][V][0] = l_in[index][V][1];
                let pluck = pluck_force[index] * string.inv_two_z;
                if pluck != 0.0 {
                    out_r[index][H][1] += pluck;
                    out_l[index][H][0] += pluck;
                }
            }
        }

        // --- 4. Finger pads and nut. ---
        for index in 0..string_count {
            if !awake[index] {
                continue;
            }
            let cache = self.strings[index].cache;
            if cache.pad_r > 1e-9 {
                let inv = cache.pad_inv;
                for ch in 0..CHANNELS {
                    let (pr, pl) = scatter_pad_inv(r_in[index][ch][1], l_in[index][ch][2], inv);
                    out_r[index][ch][2] = pr;
                    out_l[index][ch][1] = pl;
                    let (pr, pl) = scatter_pad_inv(r_in[index][ch][2], l_in[index][ch][3], inv);
                    out_r[index][ch][3] = pr;
                    out_l[index][ch][2] = pl;
                    let nut = if ch == T { -0.95 } else { -1.0 };
                    out_l[index][ch][3] = nut * r_in[index][ch][3];
                }
            } else {
                for ch in 0..CHANNELS {
                    out_r[index][ch][2] = r_in[index][ch][1];
                    out_l[index][ch][1] = l_in[index][ch][2];
                    out_r[index][ch][3] = r_in[index][ch][2];
                    out_l[index][ch][2] = l_in[index][ch][3];
                    let nut = if ch == T { -0.95 } else { -1.0 };
                    out_l[index][ch][3] = nut * r_in[index][ch][3];
                }
            }
        }

        // --- 5. Bridge, body and string reflections. ---
        let (vb_h, vb_v) = self.body.bridge_velocity(body_scale);
        let mut force_h = -vb_h * total_impedance;
        let mut force_v = -vb_v * total_impedance;
        for index in 0..string_count {
            if !awake[index] {
                continue;
            }
            let z = self.strings[index].impedance;
            force_h += 2.0 * z * l_in[index][H][0];
            force_v += 2.0 * z * l_in[index][V][0];
        }
        if !force_h.is_finite() {
            force_h = 0.0;
        }
        if !force_v.is_finite() {
            force_v = 0.0;
        }
        // High-passed bridge-force air blend, updating its filter state even while dry so
        // turning the balance up never starts with a filter transient.
        let air_high = force_h - self.air_lp;
        if air_high.is_finite() {
            self.air_lp += self.air_alpha * air_high;
            if !self.air_lp.is_finite() {
                self.air_lp = 0.0;
            }
        } else {
            self.air_lp = 0.0;
        }
        let air = controls.body_air.clamp(0.0, 1.0);
        let modal_output = vb_h + self.body.vertical_coupling() * 0.5 * vb_v;
        let raw_output = if air > 0.0 {
            let air_high = if air_high.is_finite() { air_high } else { 0.0 };
            modal_output * (1.0 - character.air_modal_cut * air)
                + direct_mix * force_h
                + air * character.air_gain * air_high
        } else {
            modal_output + direct_mix * force_h
        };
        let trim = if self.profile.body.output_trim.is_finite() { self.profile.body.output_trim } else { 1.0 };
        let raw_output = raw_output * trim;
        self.body.update(force_h, force_v, body_scale);
        let wake_signal = force_h.abs() + force_v.abs() + vb_h.abs() + vb_v.abs();

        // Active (or release-envelope) strings reflect from the bridge with full coupling.
        for index in 0..string_count {
            if !awake[index] {
                continue;
            }
            let string = &mut self.strings[index];
            if !string.note.active {
                continue;
            }
            let cache = string.cache;
            string.loss_gain_now += (cache.release_gain - string.loss_gain_now) * loss_gain_alpha;
            string.torsion_gain_now += (cache.torsion_gain - string.torsion_gain_now) * loss_gain_alpha;
            if (cache.release_gain - string.loss_gain_now).abs() < 1e-9 {
                string.loss_gain_now = cache.release_gain;
            }
            if (cache.torsion_gain - string.torsion_gain_now).abs() < 1e-9 {
                string.torsion_gain_now = cache.torsion_gain;
            }
            let gain_hv = string.loss_gain_now;
            let gain_t = string.torsion_gain_now;
            for ch in 0..CHANNELS {
                let incoming = l_in[index][ch][0];
                let (raw, b0, b1, a1, a2, gain) = if ch == T {
                    (-incoming, 1.0 - cache.torsion_loss_a, 0.0, -cache.torsion_loss_a, 0.0, gain_t)
                } else {
                    let vb = if ch == H { vb_h } else { vb_v };
                    (vb - incoming, cache.loss_b0, -cache.loss_b0, cache.loss_a1, cache.loss_a2, gain_hv)
                };
                let state = string.loss_state[ch];
                let filtered = b0 * raw + state[0];
                let next_0 = b1 * raw - a1 * filtered + state[1];
                let next_1 = -a2 * filtered;
                let filtered =
                    if filtered.is_finite() { if filtered.abs() < 1e-24 { 0.0 } else { filtered } } else { 0.0 };
                string.loss_state[ch] = [
                    if next_0.is_finite() { if next_0.abs() < 1e-24 { 0.0 } else { next_0 } } else { 0.0 },
                    if next_1.is_finite() { if next_1.abs() < 1e-24 { 0.0 } else { next_1 } } else { 0.0 },
                ];
                let out = gain * filtered;
                out_r[index][ch][0] = if out.is_finite() { out } else { 0.0 };
            }
            let peak = out_r[index].iter().flatten().fold(0.0f64, |max, &value| max.max(value.abs()));
            let envelope = (string.envelope * env_decay).max(peak);
            string.envelope = if envelope.is_finite() { envelope } else { 0.0 };
        }

        // Idle strings: sparse, capped sympathetic coupling to the bridge, then natural decay.
        for index in 0..string_count {
            let string = &mut self.strings[index];
            if string.note.active {
                continue;
            }
            let string_coupling = string.sympathetic_coupling * sympathetic_scale;
            let newly_woken =
                !awake[index] && string.sympathetic_slot && string_coupling > 0.0 && wake_signal > SYMPATHETIC_WAKE;
            if newly_woken {
                string.awake = true;
                awake[index] = true;
            } else if !awake[index] {
                continue;
            }
            let string_vb_h = vb_h * string_coupling;
            let string_vb_v = vb_v * string_coupling;
            let cache = string.cache;
            string.loss_gain_now += (cache.release_gain - string.loss_gain_now) * loss_gain_alpha;
            string.torsion_gain_now += (cache.torsion_gain - string.torsion_gain_now) * loss_gain_alpha;
            if (cache.release_gain - string.loss_gain_now).abs() < 1e-9 {
                string.loss_gain_now = cache.release_gain;
            }
            if (cache.torsion_gain - string.torsion_gain_now).abs() < 1e-9 {
                string.torsion_gain_now = cache.torsion_gain;
            }
            let gain_hv = string.loss_gain_now;
            let gain_t = string.torsion_gain_now;
            for ch in 0..CHANNELS {
                let incoming = l_in[index][ch][0];
                let (raw, b0, b1, a1, a2, gain) = if ch == T {
                    (-incoming, 1.0 - cache.torsion_loss_a, 0.0, -cache.torsion_loss_a, 0.0, gain_t)
                } else {
                    let vb = if ch == H { string_vb_h } else { string_vb_v };
                    (vb - incoming, cache.loss_b0, -cache.loss_b0, cache.loss_a1, cache.loss_a2, gain_hv)
                };
                let state = string.loss_state[ch];
                let filtered = b0 * raw + state[0];
                let next_0 = b1 * raw - a1 * filtered + state[1];
                let next_1 = -a2 * filtered;
                let filtered =
                    if filtered.is_finite() { if filtered.abs() < 1e-24 { 0.0 } else { filtered } } else { 0.0 };
                string.loss_state[ch] = [
                    if next_0.is_finite() { if next_0.abs() < 1e-24 { 0.0 } else { next_0 } } else { 0.0 },
                    if next_1.is_finite() { if next_1.abs() < 1e-24 { 0.0 } else { next_1 } } else { 0.0 },
                ];
                let out = gain * filtered;
                out_r[index][ch][0] = if out.is_finite() { out } else { 0.0 };
            }
            let peak = out_r[index].iter().flatten().fold(0.0f64, |max, &value| max.max(value.abs()));
            let envelope = (string.envelope * env_decay).max(peak);
            string.envelope = if envelope.is_finite() { envelope } else { 0.0 };
            if string.pluck.left <= 0.0 && string.envelope < STRING_SLEEP_LEVEL {
                string.sleep(sr);
                awake[index] = false;
            }
        }

        // --- 6. Push all node outputs into the delay lines. ---
        for index in 0..string_count {
            if !awake[index] {
                continue;
            }
            let string = &mut self.strings[index];
            for ch in 0..CHANNELS {
                for seg in 0..SEGMENTS {
                    let r = out_r[index][ch][seg];
                    let l = out_l[index][ch][seg];
                    string.right[ch][seg].push(if r.is_finite() { r as f32 } else { 0.0 });
                    string.left[ch][seg].push(if l.is_finite() { l as f32 } else { 0.0 });
                }
            }
        }
        raw_output
    }
}

pub(crate) fn clear_string(string: &mut StringState, sample_rate: f64) {
    for lines in string.right.iter_mut().chain(string.left.iter_mut()) {
        for line in lines.iter_mut() {
            line.clear();
        }
    }
    string.loss_state = [[0.0; 2]; CHANNELS];
    string.friction.reset(0x9e37_79b9 ^ (string.index as u32).wrapping_mul(0x85eb_ca6b));
    string.pluck = PluckState::default();
    string.pad_pressure = 0.0;
    string.bow_contact = 0.0;
    string.pad_contact = 0.0;
    string.feather_now = 0.0;
    string.force_now = 0.0;
    string.loss_gain_now = 1.0;
    string.torsion_gain_now = 0.9;
    string.bow_fraction_now = 0.27;
    let open_len = sample_rate / (2.0 * string.open_freq);
    string.sound_len_now = open_len;
    string.full_len_now = open_len;
    string.cache = StringControlCache::default();
    string.awake = false;
    string.envelope = 0.0;
    string.sympathetic_slot = false;
}

/// MIDI key frequency at equal temperament, A4 = 440 Hz (key 69).
#[cfg(test)]
pub fn midi_frequency(key: u8) -> f64 {
    frequency_for_key(440.0, f64::from(key))
}

/// Interpolation taps for one delay, reusable across the several delay lines of a string
/// segment that share it (horizontal/vertical travels together; left and right too).
#[derive(Debug, Clone, Copy)]
struct LineTap {
    whole: usize,
    weights: [f32; 4],
    hermite: bool,
}

impl LineTap {
    #[inline]
    fn new(capacity: f64, delay: f64) -> Self {
        let delay = if delay.is_finite() { delay.max(1.0) } else { 1.0 };
        if delay >= 2.0 {
            let delay = delay.clamp(2.0, capacity.max(2.0));
            let whole = delay as usize;
            let t = (delay - whole as f64) as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            Self {
                whole,
                weights: [
                    1.0 - 2.5 * t2 + 1.5 * t3,
                    0.5 * t + 2.0 * t2 - 1.5 * t3,
                    -0.5 * t2 + 0.5 * t3,
                    -0.5 * t + t2 - 0.5 * t3,
                ],
                hermite: true,
            }
        } else {
            let delay = delay.clamp(1.0, capacity);
            let whole = delay as usize;
            let t = (delay - whole as f64) as f32;
            Self { whole, weights: [1.0 - t, t, 0.0, 0.0], hermite: false }
        }
    }

    #[inline]
    fn read(&self, line: &DelayLine) -> f64 {
        let value = if self.hermite {
            line.read_hermite_weights(self.whole, self.weights)
        } else {
            line.read_linear_weights(self.whole, [self.weights[0], self.weights[1]])
        };
        if value.is_finite() { f64::from(value) } else { 0.0 }
    }
}

/// Magnitude response of the one-pole loss filter at `frequency`.
#[inline]
fn loop_loss_magnitude(a: f64, frequency: f64, sample_rate: f64) -> f64 {
    let omega = TAU * frequency / sample_rate;
    let (sin_w, cos_w) = omega.sin_cos();
    let _ = sin_w;
    let denom = (1.0 - 2.0 * a * cos_w + a * a).max(1e-9).sqrt();
    ((1.0 - a) / denom).clamp(1e-6, 10.0)
}

/// First-order highpass pole paired with the loss lowpass at `frequency`. The highpass keeps
/// the normalized lowpass from exceeding the loop's safe gain below the sounding pitch. Its
/// corner is only raised as far as needed: low and mid notes use a very low cutoff (almost no
/// phase lead in the audio band), while high notes tighten it enough to bound sub-fundamental
/// gain so the friction loop stays stable.
fn loss_highpass_pole(loss_a: f64, frequency: f64, sample_rate: f64, natural_trip: f64) -> f64 {
    if !loss_a.is_finite()
        || loss_a <= 0.0
        || loss_a >= 1.0
        || !frequency.is_finite()
        || frequency <= 0.0
        || !natural_trip.is_finite()
        || natural_trip <= 0.0
    {
        return 0.0;
    }
    let lowpass_corner = -loss_a.ln() * sample_rate / TAU;
    if !lowpass_corner.is_finite() || lowpass_corner <= 0.0 {
        return 0.0;
    }
    let r0 = frequency / lowpass_corner;
    let allowed = (MAX_LOOP_GAIN / natural_trip).max(1.0);
    let corner = if (1.0 + r0 * r0).sqrt() <= allowed {
        0.5
    } else {
        let c = allowed * allowed * r0 * r0 / (1.0 + r0 * r0);
        let disc = (c * c - (1.0 - c) * (r0 * r0 - c)).max(0.0);
        let u = (c - disc.sqrt()) / (1.0 - c).max(1e-9);
        (u * lowpass_corner).max(0.5)
    };
    let corner = corner.clamp(0.5, 0.45 * sample_rate);
    (-TAU * corner / sample_rate).exp().clamp(0.0, 0.999999)
}

/// Magnitude of the first-order DC-blocking highpass `(1 - z^-1) / (1 - r z^-1)` at `frequency`.
#[inline]
fn highpass_magnitude(r: f64, frequency: f64, sample_rate: f64) -> f64 {
    let w = TAU * frequency / sample_rate;
    let half_sine = (0.5 * w).sin().abs();
    let denom = (1.0 - 2.0 * r * w.cos() + r * r).max(1e-12).sqrt();
    (2.0 * half_sine / denom).clamp(1e-6, 10.0)
}

/// Phase delay (frames) of the normalized loss filter (lowpass followed by the DC-blocking
/// highpass) at `frequency`. The highpass may contribute phase lead near low frequencies.
#[inline]
fn loss_phase_delay(loss_a: f64, loss_r: f64, frequency: f64, sample_rate: f64) -> f64 {
    let w = TAU * frequency / sample_rate;
    if w < 1e-7 {
        return loss_a / (1.0 - loss_a);
    }
    let (sin_w, cos_w) = w.sin_cos();
    let lowpass_arg = (loss_a * sin_w).atan2(1.0 - loss_a * cos_w);
    let highpass_num_arg = sin_w.atan2(1.0 - cos_w);
    let highpass_den_arg = (loss_r * sin_w).atan2(1.0 - loss_r * cos_w);
    let phase = -lowpass_arg + highpass_num_arg - highpass_den_arg;
    -phase / w
}

/// Effective wolf frequency, optionally clamped to the nearest body mode.
fn effective_wolf_frequency(
    profile: &InstrumentProfile,
    hooks: Option<&dyn InstrumentHooks>,
    wolf: &crate::profile::WolfNoteSpec,
) -> f64 {
    let mut frequency = hooks.map_or(wolf.frequency_hz, |hooks| hooks.wolf_frequency_hz(profile, wolf.frequency_hz));
    if wolf.clamp_to_body_mode
        && let Some(mode) = profile
            .body
            .modes
            .iter()
            .min_by(|a, b| (a.frequency_hz - frequency).abs().total_cmp(&(b.frequency_hz - frequency).abs()))
    {
        frequency = mode.frequency_hz;
    }
    frequency.clamp(20.0, 1_200.0)
}

/// Harmonic closeness of an idle open string's pitch class to an active note's key.
#[inline]
fn harmonic_score(open_key: u8, active_key: u8) -> i32 {
    let interval = (i32::from(open_key) - i32::from(active_key)).rem_euclid(12);
    match interval {
        0 => 0,
        7 | 5 => 1,
        2 | 10 => 2,
        4 | 8 => 3,
        _ => 4,
    }
}

/// Allocation-free `water_fill` for the audio path: uses the precomputed reciprocal raw sums
/// for every free-segment mask so no division runs per sample.
fn water_fill_plan(raw: [f64; SEGMENTS], total: f64, min: f64, inv_free: &[f64; 16]) -> [f64; SEGMENTS] {
    let total = if total.is_finite() { total.max(4.0 * min) } else { 4.0 * min };
    let any_raw = raw.iter().any(|v| v.is_finite() && *v > 0.0);
    if !any_raw {
        return [total * 0.25; SEGMENTS];
    }
    let mut free = 0xfu8;
    let mut out = [min; SEGMENTS];
    for _ in 0..SEGMENTS {
        let fixed_count = (0..SEGMENTS).filter(|&i| free & (1 << i) == 0).count();
        let remaining = total - fixed_count as f64 * min;
        let inv = inv_free.get(free as usize).copied().unwrap_or(0.0);
        if free == 0 || inv <= 0.0 {
            break;
        }
        let scale = remaining * inv;
        let mut changed = false;
        for i in 0..SEGMENTS {
            if free & (1 << i) != 0 && raw[i] * scale < min {
                free &= !(1 << i);
                out[i] = min;
                changed = true;
            }
        }
        if !changed {
            for i in 0..SEGMENTS {
                if free & (1 << i) != 0 {
                    out[i] = raw[i] * scale;
                }
            }
            return out;
        }
    }
    out
}

/// Distributes `total` frames over four segments with raw proportions held to `min` each,
/// keeping their sum equal to `total` when at least `4 min` is available.
#[cfg(test)]
fn water_fill(raw: [f64; SEGMENTS], total: f64, min: f64) -> [f64; SEGMENTS] {
    let total = if total.is_finite() { total.max(4.0 * min) } else { 4.0 * min };
    let mut free = [true; SEGMENTS];
    let mut out = [min; SEGMENTS];
    let any_raw = raw.iter().any(|v| v.is_finite() && *v > 0.0);
    if !any_raw {
        return [total / 4.0; SEGMENTS];
    }
    // Fix segments whose proportional share would fall under the minimum.
    for _ in 0..SEGMENTS {
        let fixed: f64 = (0..SEGMENTS).filter(|&i| !free[i]).map(|_| min).sum();
        let remaining = total - fixed;
        let sum_free_raw: f64 = (0..SEGMENTS)
            .filter(|&i| free[i])
            .map(|i| if raw[i].is_finite() && raw[i] > 0.0 { raw[i] } else { 0.0 })
            .sum();
        if sum_free_raw <= 0.0 {
            break;
        }
        let scale = remaining / sum_free_raw;
        let mut changed = false;
        for i in 0..SEGMENTS {
            if free[i] && raw[i] * scale < min {
                free[i] = false;
                out[i] = min;
                changed = true;
            }
        }
        if !changed {
            for i in 0..SEGMENTS {
                if free[i] {
                    out[i] = raw[i] * scale;
                }
            }
            return out;
        }
    }
    out
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
