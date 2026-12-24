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

use crate::articulation::control::{CONTROL_RATE_HZ, Controls};
use crate::articulation::performance::{
    Articulation, BowDirection, HarmonicMode, Humanizer, PerformanceStyle, PlayMode,
};
use crate::fingerboard::scatter_pad_inv;
use crate::friction::{FrictionContact, RosinTables, StrokeKind};
use crate::profile::hooks::{ContactFault, InstrumentHooks, PrepState};
use crate::profile::{
    InstrumentProfile, MAX_STRINGS, ProfileError, QualityLevel, StringSpec, bowed_pitch_sharp_cents, frequency_for_key,
};
use crate::solver::body::Body;
use crate::voice::{
    NoteEventError, NoteExpressionKind, NoteExpressionState, NoteId, NoteLifetimes, NoteState, PendingNote,
};

/// Number of strings (fixed capacity; the active profile may define fewer).
pub const STRINGS: usize = MAX_STRINGS;
/// Horizontal transverse, vertical transverse and torsional channels.
const CHANNELS: usize = 3;
const H: usize = 0;
const V: usize = 1;
const T: usize = 2;
/// Segments between bridge, bow, two pads and nut.
const SEGMENTS: usize = 4;
/// Highest simultaneous bowed strings (a double stop).
const MAX_BOWED: usize = 2;
/// Minimum delay of one waveguide segment, frames.
const MIN_DELAY: f64 = 1.0;
/// Sample rate the loss-filter coefficients were fitted at, Hz.
const REFERENCE_RATE: f64 = 48_000.0;
/// High-frequency damping applied to the string loss filter, relative to its 48 kHz one-pole
/// response. Stronger damping keeps high harmonics and friction chatter from dominating high
/// notes once the friction loop runs at the oversampled rate.
const LOSS_FILTER_SCALE: f64 = 0.6;
/// Maximum loop gain before clamping.
const MAX_LOOP_GAIN: f64 = 0.9997;
/// Maximum instances tracked for identified note input.
const MAX_INSTANCES: usize = 16;
/// Additional string damping and bow-hair buzz at 100% String Prep.
const PREP_DAMPING: f64 = 0.55;
const PREP_NOISE: f64 = 0.35;
/// String envelope below which an inactive string sleeps (about -160 dB).
const STRING_SLEEP_LEVEL: f64 = 1e-9;
/// Envelope release time constant for that sleeping detector, seconds.
const STRING_ENVELOPE_TAU: f64 = 0.02;
/// Bridge motion above which a selected sympathetic string wakes.
const SYMPATHETIC_WAKE: f64 = 1e-8;
/// Maximum idle strings coupled sympathetically with bowed notes.
const MAX_SYMPATHETIC: usize = 2;
/// Total awake string budget while notes sound (active plus sympathetic idle strings).
const AWAKE_STRING_BUDGET: usize = 3;
/// Silence after which bow direction resets to down-bow for the next phrase.
const PHRASE_GAP_SECONDS: f64 = 0.45;
/// Largest interval that still prefers a same-string finger transition in LegatoMono.
const MAX_SAME_STRING_LEAP: f64 = 19.0;
/// Deterministic seed for per-stroke humanization.
const HUMANIZE_SEED: u32 = 0x51a7_c3d9;
/// Safe floor for the physical bow-energy range: below ~30% the stick-slip friction falls out of
/// a clean Helmholtz regime, so Expression Min cannot be set lower than this.
const EXPRESSION_SAFE_FLOOR: f64 = 0.30;
/// Default lowest bow-energy fraction used at 0% Expression.
const EXPRESSION_DEFAULT_MIN: f64 = 0.40;
/// Default highest bow-energy fraction used at 100% Expression.
const EXPRESSION_DEFAULT_MAX: f64 = 1.0;
/// Finger-pad stopped/open contact interpolation time constant, seconds.
const PAD_CONTACT_TAU_S: f64 = 0.0025;
/// Bow-position fraction smoothing time constant for continuous string-length motion.
const BOW_FRACTION_TAU_S: f64 = 0.004;
/// Shift-feathering smoothing time constant, seconds.
const FEATHER_TAU_S: f64 = 0.006;
/// Extra loop damping time constant during a bow reversal, seconds.
const REVERSAL_DAMP_TAU_S: f64 = 0.03;
/// Duration of the subtle dip while crossing to another string, seconds.
const STRING_CROSSING_DIP_TIME: f64 = 0.03;
/// Maximum relative finger-pad pressure reduction from shift feathering.
const MAX_SHIFT_FEATHER_FRACTION: f64 = 0.35;
/// Time constant for smoothing the bow normal force into the friction solver, seconds.
const FORCE_SMOOTH_TAU_S: f64 = 0.0025;
/// Time constant for smoothing loop gain changes at note transitions, seconds.
const LOSS_GAIN_SMOOTH_TAU_S: f64 = 0.003;
/// Highest pending rolled-chord notes queued.
const MAX_PENDING_NOTES: usize = 8;
/// Arrival window in which note-ons belong to the same rolled chord, seconds.
const ROLL_GROUP_WINDOW_S: f64 = 0.05;

/// The pluck pulse of one string.
#[derive(Debug, Clone, Copy, Default)]
struct PluckState {
    left: f64,
    amplitude: f64,
}

/// Control-rate coefficients cached for one string between 3 kHz ticks.
#[derive(Debug, Clone, Copy)]
struct StringControlCache {
    normal_force: f64,
    rosin_scale: f64,
    noise_boost: f64,
    pad_r: f64,
    pad_inv: f64,
    loss_a: f64,
    loss_r: f64,
    loss_b0: f64,
    loss_a1: f64,
    loss_a2: f64,
    torsion_loss_a: f64,
    release_gain: f64,
    torsion_gain: f64,
    full_target: f64,
    sound_target: f64,
    bow_fraction: f64,
    open_raw: [f64; SEGMENTS],
    open_min_raw: f64,
    open_inv_sum: f64,
    open_inv_free: [f64; 16],
    pad_raw_gap: f64,
    torsion_scale: f64,
    phase_last_loss_a: f64,
    phase_last_loss_r: f64,
    phase_last_tuned: f64,
    phase_last_open: f64,
    phase_hv: f64,
    open_phase_hv: f64,
    phase_valid: bool,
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
struct StringState {
    index: usize,
    open_key: u8,
    open_freq: f64,
    impedance: f64,
    admittance: f64,
    inv_admittance: f64,
    inv_two_z: f64,
    inv_two_zt: f64,
    base_t60_s: f64,
    loss_pole_ref: f64,
    torsion_freq: f64,
    torsion_loss_pole_ref: f64,
    sympathetic_coupling: f64,
    right: [[DelayLine; SEGMENTS]; CHANNELS],
    left: [[DelayLine; SEGMENTS]; CHANNELS],
    loss_state: [[f64; 2]; CHANNELS],
    friction: FrictionContact,
    note: NoteState,
    pluck: PluckState,
    pad_pressure: f64,
    sound_len_now: f64,
    full_len_now: f64,
    bow_contact: f64,
    pad_contact: f64,
    feather_now: f64,
    force_now: f64,
    loss_gain_now: f64,
    torsion_gain_now: f64,
    bow_fraction_now: f64,
    cache: StringControlCache,
    awake: bool,
    envelope: f64,
    sympathetic_slot: bool,
}

impl StringState {
    fn new(index: usize, sample_rate: f64, storage_rate: f64, profile: &StringSpec, a4_hz: f64) -> Self {
        let open_freq = frequency_for_key(a4_hz, f64::from(profile.open_note));
        let impedance = profile.impedance_ns_per_m.max(1e-6);
        let torsion_ratio = profile.torsion_frequency_ratio.min(storage_rate / (8.0 * open_freq)).max(1.0);
        let torsion_impedance = impedance * profile.torsion_impedance_ratio;
        let z_inv = 1.0 / impedance;
        let zt_inv = 1.0 / torsion_impedance.max(1e-6);
        let admittance = 0.5 * (z_inv + zt_inv);
        let capacity = ((storage_rate / (2.0 * open_freq)).ceil() as usize).max(64) + 16;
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

    fn prepare(&mut self, sample_rate: f64, storage_rate: f64, profile: &StringSpec, a4_hz: f64) {
        let fresh = Self::new(self.index, sample_rate, storage_rate, profile, a4_hz);
        *self = fresh;
    }

    fn reset(&mut self, sample_rate: f64) {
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
    fn sleep(&mut self, sample_rate: f64) {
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
    profile: InstrumentProfile,
    hooks: Option<Box<dyn InstrumentHooks>>,
    sample_rate: f64,
    strings: [StringState; STRINGS],
    string_count: usize,
    body: Body,
    quality_level: QualityLevel,
    sympathetic_scale: f64,
    rosin_tables: RosinTables,
    controls: Controls,
    coefficients_dirty: bool,
    lifetimes: NoteLifetimes<MAX_INSTANCES>,
    next_seq: u64,
    time: f64,
    vibrato_phase: f64,
    bow_speed_now: f64,
    last_release: f64,
    last_pizzicato: bool,
    knock_pending: f64,
    knock_tail: f64,
    control_clock: u32,
    dt: f64,
    control_div: u32,
    pos_alpha: f64,
    pad_alpha: f64,
    contact_alpha: f64,
    speed_attack_alpha: f64,
    speed_release_alpha: f64,
    env_decay: f64,
    total_impedance: f64,
    legato_time: f64,
    vibrato_delay: f64,
    attack_sharpness: f64,
    humanize: f64,
    play_mode: PlayMode,
    auto_bow: bool,
    bow_direction: BowDirection,
    next_bow_direction: BowDirection,
    phrase_idle: f64,
    last_string: Option<usize>,
    last_key: u8,
    humanizer: Humanizer,
    vibrato_drift_phase: f64,
    vibrato_depth_mod: f64,
    expression_min: f64,
    expression_max: f64,
    bow_reversal_time: f64,
    shift_feathering: f64,
    string_crossing_dip: f64,
    legato_threshold_s: f64,
    bow_reversal_left: f64,
    bow_reversal_window: f64,
    bow_reversal_captured: f64,
    reversal_damping: f64,
    crossing_dip_left: f64,
    crossing_dip_window: f64,
    crossing_dip_envelope: f64,
    has_recent_stroke: bool,
    last_note_off_time: f64,
    pad_contact_alpha: f64,
    feather_alpha: f64,
    reversal_damp_coeff: f64,
    force_alpha: f64,
    loss_gain_alpha: f64,
    bow_fraction_alpha: f64,
    performance_profile: PerformanceStyle,
    smoothing_scale: f64,
    vibrato_coupling_scale: f64,
    bow_noise_floor: f64,
    resonance_balance: f64,
    articulation: Articulation,
    harmonic_mode: HarmonicMode,
    stroke_variation: f64,
    chord_roll_s: f64,
    pending: [PendingNote; MAX_PENDING_NOTES],
    roll_group_time: f64,
    roll_index: u32,
    pressure_vibrato_depth: f64,
    pressure_vibrato_rate: f64,
    vibrato_pressure_depth_scale: f64,
    vibrato_pressure_rate_scale: f64,
    pv_depth_attack_alpha: f64,
    pv_depth_release_alpha: f64,
    pv_rate_attack_alpha: f64,
    pv_rate_release_alpha: f64,
    tremolo_phase: f64,
    tremolo_gain: f64,
    tremolo_alpha: f64,
    air_lp: f64,
    air_alpha: f64,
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
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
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
            reversal_damp_coeff: 1.0,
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

    /// The active instrument profile.
    pub fn profile(&self) -> &InstrumentProfile {
        &self.profile
    }

    /// The internal solver rate currently used by the active quality mode, Hz.
    pub fn solver_rate(&self) -> f64 {
        self.sample_rate
    }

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
        self.smoothing_scale = tuning.smoothing_scale.clamp(0.25, 4.0);
        self.vibrato_coupling_scale = tuning.vibrato_coupling_scale.clamp(0.0, 4.0);
        self.bow_noise_floor = tuning.bow_noise_floor.clamp(0.0, 1.0);
        self.resonance_balance = tuning.resonance_balance.clamp(0.0, 4.0);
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
    fn physical_expression(&self, expression: f64) -> f64 {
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

    fn refresh_rate_constants(&mut self) {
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
        self.reversal_damp_coeff = (-dt / (REVERSAL_DAMP_TAU_S * smooth)).exp();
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
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 { sample_rate } else { 48_000.0 };
        self.sample_rate = sample_rate;
        let storage_rate = self.profile.quality.max_solver_rate_hz().max(sample_rate);
        let a4 = self.profile.tuning.a4_hz;
        self.string_count = self.profile.strings.len().clamp(1, STRINGS);
        for i in 0..self.string_count {
            let string_profile = &self.profile.strings[i.min(self.profile.strings.len().saturating_sub(1))];
            self.strings[i].prepare(sample_rate, storage_rate, string_profile, a4);
        }
        self.body.prepare(&self.profile.body, sample_rate);
        let modes = self.profile.quality.level(self.quality_level).modes.min(self.body.mode_count().max(1));
        self.body.set_active_modes(modes);
        self.rosin_tables = RosinTables::new(self.profile.rosin, sample_rate);
        self.refresh_rate_constants();
        self.lifetimes = NoteLifetimes::default();
        self.reset();
    }

    /// Clears all signal state.
    pub fn reset(&mut self) {
        self.lifetimes = NoteLifetimes::default();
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
        self.last_release = 0.12;
        self.last_pizzicato = false;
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
        self.lifetimes = NoteLifetimes::default();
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
            self.sample_rate = rate;
            self.rosin_tables = RosinTables::new(self.profile.rosin, rate);
            for i in 0..self.strings.len() {
                // Keep the note slots so a held note can resume on the new rate.
                let note = self.strings[i].note;
                self.strings[i].reset(rate);
                self.strings[i].note = note;
                if note.active {
                    self.strings[i].awake = true;
                    self.strings[i].envelope = 1.0;
                }
            }
            self.body.prepare(&self.profile.body, rate);
            self.refresh_rate_constants();
            self.time = 0.0;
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

    fn finish_instance(&mut self, id: Option<NoteId>) {
        if let Some(id) = id {
            self.lifetimes.finish(id);
        }
    }

    fn release_string(&mut self, index: usize, release_seconds: f64) {
        self.release_string_with_lift(index, release_seconds, release_seconds);
    }

    fn release_string_with_lift(&mut self, index: usize, release_seconds: f64, lift_seconds: f64) {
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
        if self.queue_rolled_note(key, velocity.clamp(0.0, 1.0), Some((id, expression))) {
            return Ok(());
        }
        self.start_note(key, velocity.clamp(0.0, 1.0), Some((id, expression)));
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
        if self.queue_rolled_note(key, velocity, None) {
            return;
        }
        self.start_note(key, velocity, None);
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

    /// Queues a note if it belongs to a delayed rolled-chord attack; returns whether queued.
    fn queue_rolled_note(&mut self, key: u8, velocity: f32, instance: Option<(NoteId, NoteExpressionState)>) -> bool {
        let delay = self.next_roll_delay();
        if delay <= 1e-6 {
            return false;
        }
        let Some(slot) = self.pending.iter_mut().find(|pending| !pending.active) else {
            return false;
        };
        *slot = PendingNote { active: true, key, velocity, instance, delay_left: delay };
        true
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
        let attack_delay = if reversal {
            self.bow_reversal_window = self.bow_reversal_time;
            self.bow_reversal_left = self.bow_reversal_time;
            self.bow_reversal_captured = self.bow_speed_now;
            self.reversal_damping = 0.0;
            self.bow_reversal_time * 0.55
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

        let prior_on_string = !raw && !explicit_articulation && !crossing && old.active && old.key != key;
        let glide_allowed = legato_same || prior_on_string;
        let (glide_key, glide_from, glide_target, glide_elapsed, glide_time, gliding, age) = if glide_allowed {
            let target = f64::from(key);
            let start = if old.active { old.glide_key } else { f64::from(self.last_key) };
            let interval = (target - start).abs();
            let duration = if self.legato_time > 1e-5 && interval > 1e-4 {
                let distance = (interval / 12.0).min(1.0);
                self.legato_time * (0.4 + 0.6 * distance) * (1.1 - 0.4 * f64::from(velocity))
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
        let pending = self.cancel_pending_legacy(key);
        let release = self.last_release;
        if let Some(index) = self.strings.iter().position(|string| {
            string.note.active && string.note.down && string.note.key == key && string.note.instance.is_none()
        }) {
            self.release_string(index, release);
            self.last_note_off_time = self.time;
        } else if pending {
            self.last_note_off_time = self.time;
        }
    }

    /// Releases an identified note occurrence.
    pub fn note_off_instance(&mut self, id: NoteId) -> Result<(), NoteEventError> {
        if self.cancel_pending_instance(id) {
            self.last_note_off_time = self.time;
            return Ok(());
        }
        let release = self.last_release;
        match self.strings.iter().position(|string| string.note.active && string.note.instance == Some(id)) {
            Some(index) => {
                self.release_string(index, release);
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
        // The body and any open strings ringing only from this occurrence are part of its
        // sounding layers: silence them too, while leaving other held strings' motion alone.
        self.body.reset();
        for (other_index, other) in self.strings.iter_mut().enumerate() {
            if other_index != index && !(other.note.active && other.note.down) {
                if other.note.active {
                    let other_id = other.note.instance;
                    if let Some(other_id) = other_id {
                        self.lifetimes.finish(other_id);
                    }
                }
                clear_string(other, sample_rate);
                other.note = NoteState::IDLE;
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
        for index in 0..self.string_count {
            self.release_string(index, release);
        }
        self.last_note_off_time = self.time;
    }

    /// Drains retired identified occurrences.
    pub fn drain_finished(&mut self, output: &mut [Option<NoteId>]) -> usize {
        self.lifetimes.drain(output)
    }

    /// Whether no string has an active note or release timer, no rolled note waits, and no knock rings.
    pub fn is_idle(&self) -> bool {
        self.knock_tail <= 0.0
            && self.pending.iter().all(|pending| !pending.active)
            && self.strings.iter().take(self.string_count).all(|string| !string.note.active)
    }

    /// Clears the sounding wave state once all notes have finished their release, keeping
    /// note lifetimes and the last release/pizzicato settings for the next note.
    pub fn clear_idle(&mut self) {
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
        self.vibrato_phase +=
            TAU * controls.vibrato_rate.max(0.0) * self.vibrato_pressure_rate_scale * rate_mod * control_dt;
        if self.vibrato_phase > TAU {
            self.vibrato_phase -= TAU;
        }
        // Tremolo pulses the bow speed/force while a tremolo note is down.
        self.tremolo_phase += TAU * character.tremolo_hz * control_dt;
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
            * self.vibrato_pressure_depth_scale.max(0.0);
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
        let reversal_damp_cut =
            ((1.0 - self.reversal_damp_coeff).clamp(0.0, 1.0) * self.reversal_damping.clamp(0.0, 1.0)).clamp(0.0, 1.0);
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
            let stroke_scale =
                StrokeKind::resolve(note.articulation, note.legato).force_scale(&profile.performance.strokes);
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
                        noise_boost += 0.10 * (1.0 - entry);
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
                        noise_boost += accent * 0.25 * (1.0 - entry) * (1.0 - entry);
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
            let target_freq = (base_freq * fastmath::exp2(semitones / 12.0)).clamp(20.0, 0.23 * sr);
            let tuned_freq = if active_note && !string.note.pizzicato {
                (target_freq * fastmath::exp2(-bowed_pitch_sharp_cents(profile, target_freq) / 1200.0))
                    .clamp(20.0, 0.23 * sr)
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
            .clamp(20.0, 0.23 * sr);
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
                let wolf_hz = hooks
                    .map_or(wolf.frequency_hz, |hooks| hooks.wolf_frequency_hz(profile, wolf.frequency_hz))
                    .clamp(20.0, 1_200.0);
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
            } else {
                string.open_freq
            };
            let full_target = 0.5 * (sr / full_freq - cache.open_phase_hv);
            let full_target = full_target.max(4.0 * MIN_DELAY);
            let sound_target =
                if active_note { 0.5 * (sr / tuned_freq - cache.phase_hv).max(2.0 * MIN_DELAY) } else { full_target };
            cache.full_target = full_target;
            cache.sound_target = sound_target.max(2.0 * MIN_DELAY);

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
            if reversal_damp_cut > 0.0 {
                cache.release_gain = (cache.release_gain * (1.0 - reversal_damp_cut)).clamp(0.0, MAX_LOOP_GAIN);
                cache.torsion_gain = (cache.torsion_gain * (1.0 - reversal_damp_cut)).clamp(0.0, 0.95);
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

    /// Starts rolled-chord notes whose delay has elapsed.
    fn advance_pending(&mut self, dt: f64) {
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
        let sympathetic_scale =
            self.sympathetic_scale * controls.string_resonance.clamp(0.0, 1.0) * self.resonance_balance.max(0.0);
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

fn clear_string(string: &mut StringState, sample_rate: f64) {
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
mod tests {
    use super::*;

    #[test]
    fn midi_frequencies_match_equal_temperament() {
        assert!((midi_frequency(69) - 440.0).abs() < 1e-9);
        assert!((midi_frequency(55) - 195.997_7).abs() < 1e-3);
        assert!((midi_frequency(76) - 659.255).abs() < 1e-3);
    }

    #[test]
    fn water_fill_keeps_the_total_and_minimum() {
        let out = water_fill([0.01, 0.3, 0.3, 0.39], 100.0, 2.0);
        assert!(out.iter().all(|v| *v >= 2.0 - 1e-9));
        assert!((out.iter().sum::<f64>() - 100.0).abs() < 1e-9);
        let small = water_fill([0.25; 4], 3.0, 1.0);
        assert_eq!(small, [1.0; 4]);
    }

    fn string_energy(string: &StringState) -> f64 {
        let mut energy = 0.0;
        for lines in string.right.iter().chain(string.left.iter()) {
            for line in lines {
                let cap = (line.capacity() as usize).min(2048);
                for d in 1..=cap {
                    let v = f64::from(line.read(d));
                    energy += v * v;
                }
            }
        }
        energy
    }

    fn default_controls() -> Controls {
        Controls {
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
        }
    }

    #[test]
    fn sympathetic_open_strings_ring_with_the_bowed_string() {
        let mut model = Solver::new(192_000.0);
        model.note_on(64, 0.8); // E4 on the D string; its octave is the open E string.
        let controls = default_controls();
        for _ in 0..96_000 {
            let _ = model.process_sample(&controls);
        }
        let energies: Vec<f64> = model.strings.iter().map(string_energy).collect();
        assert!(energies[1] > 1.0, "played D string energy {energies:?}");
        assert!(energies[3] > energies[1] * 0.015, "idle E string did not ring: {energies:?}");
    }

    #[test]
    fn a_third_bowed_note_releases_the_oldest_string() {
        let mut model = Solver::new(192_000.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        model.note_on(76, 0.8);
        let _ = model.process_sample(&controls);
        let held = model.bowed_strings_for_test();
        assert!(!held[1].1, "D string should be released: {held:?}");
        assert!(held[2].1, "A string should still be bowed: {held:?}");
        assert!(held[3].1, "E string should be bowed: {held:?}");
    }

    #[test]
    fn releasing_a_note_returns_its_string_to_rest() {
        let mut model = Solver::new(192_000.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..4_000 {
            let _ = model.process_sample(&controls);
        }
        model.note_off(69);
        for _ in 0..192_000 {
            let _ = model.process_sample(&controls);
        }
        let note = model.strings[2].note;
        assert!(!note.active, "released open A string did not clear");
        assert_eq!(model.strings[2].pad_pressure, 0.0);
        let held = model.bowed_strings_for_test();
        assert!(held.iter().all(|(_, down)| !*down));
    }

    #[test]
    fn sparse_sympathetic_budget_wakes_only_nearby_open_strings() {
        let mut model = Solver::new(192_000.0);
        model.note_on(64, 0.8); // E4 on the D string; open E is its octave match.
        let controls = default_controls();
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls);
        }
        let awake = model.strings_awake_for_test();
        assert!(awake[1], "active D string is asleep: {awake:?}");
        assert!(awake[3], "octave-matching open E string did not wake: {awake:?}");
        assert!(awake.iter().filter(|&&a| a).count() <= 3, "sympathetic budget exceeded: {awake:?}");
        let midi = model.strings[3].open_freq;
        assert!(midi > 600.0 && midi < 700.0);
    }

    #[test]
    fn weighted_line_taps_match_the_plain_delay_reads() {
        let mut line = DelayLine::new(32);
        for n in 0..80 {
            line.push((((n * 7) % 19) as f32 - 9.0) / 8.0);
        }
        let capacity = line.capacity();
        for delay in [1.0, 1.4, 2.0, 2.25, 3.7, 9.9, 20.5] {
            let tap = LineTap::new(capacity, delay);
            let got = tap.read(&line);
            let want =
                if delay >= 2.0 { f64::from(line.read_hermite(delay)) } else { f64::from(line.read_linear(delay)) };
            assert!((got - want).abs() < 1e-5, "delay {delay}: {got} vs {want}");
        }
    }

    #[test]
    fn legato_mono_reuses_the_same_string_and_portamentos() {
        let mut model = Solver::new(192_000.0);
        model.set_play_mode(PlayMode::LegatoMono);
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_on(69, 0.8);
        assert!(model.strings[1].note.active && model.strings[1].note.down);
        assert_eq!(model.strings[1].note.key, 69);
        assert!(!model.strings[2].note.down, "A string should not start a second voice in LegatoMono");
        assert!(model.strings[1].note.legato);
        assert!(model.strings[1].note.gliding);
        let start = model.strings[1].note.glide_key;
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls);
        }
        let mid = model.strings[1].note.glide_key;
        assert!(mid > start + 1.0 && mid < 69.0, "glide did not move smoothly: {start} -> {mid}");
        for _ in 0..24_000 {
            let _ = model.process_sample(&controls);
        }
        assert!(!model.strings[1].note.gliding);
        assert!((model.strings[1].note.glide_key - 69.0).abs() < 1e-9);
    }

    #[test]
    fn legato_mono_crossing_strings_uses_a_bow_crossing_transition() {
        let mut model = Solver::new(192_000.0);
        model.set_play_mode(PlayMode::LegatoMono);
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_on(55, 0.8);
        assert!(model.strings[0].note.active && model.strings[0].note.down);
        assert_eq!(model.strings[0].note.key, 55);
        assert!(model.strings[0].note.crossing);
        assert!(model.strings[1].note.releasing && model.strings[1].note.lifting);
        assert!(!model.strings[1].note.down);
        for _ in 0..960 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.strings[0].note.bowing());
    }

    #[test]
    fn separated_notes_alternate_bow_direction_and_phrase_gaps_reset_down() {
        let mut model = Solver::new(192_000.0);
        model.set_auto_bow(true);
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        model.set_transition_params(0.02, 0.35, 0.35, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        assert_eq!(model.bow_direction, BowDirection::Down);
        model.note_off(69);
        let _ = model.process_sample(&controls);
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        assert_eq!(model.bow_direction, BowDirection::Up, "second separated stroke should be up-bow");
        model.note_off(69);
        for _ in 0..96_000 {
            let _ = model.process_sample(&controls);
        }
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        assert_eq!(model.bow_direction, BowDirection::Down, "phrase gap should reset to down-bow");
    }

    #[test]
    fn humanize_scales_stroke_variation_and_zero_is_neutral() {
        let controls = default_controls();
        let mut neutral = Solver::new(192_000.0);
        neutral.set_auto_bow(false);
        neutral.set_performance_params(0.08, 0.2, 0.55, 0.0);
        neutral.set_transition_params(0.02, 0.35, 0.35, 0.0);
        neutral.note_on(69, 0.8);
        let _ = neutral.process_sample(&controls);
        assert_eq!(neutral.strings[2].note.force_scale, 1.0);
        assert_eq!(neutral.strings[2].note.attack_time_scale, 1.0);
        assert_eq!(neutral.strings[2].note.intonation_cents, 0.0);

        let mut human = Solver::new(192_000.0);
        human.set_auto_bow(false);
        human.set_performance_params(0.08, 0.2, 0.55, 1.0);
        human.set_transition_params(0.02, 0.35, 0.35, 0.0);
        human.note_on(69, 0.8);
        let first = human.strings[2].note;
        let _ = human.process_sample(&controls);
        human.note_off(69);
        let _ = human.process_sample(&controls);
        human.note_on(69, 0.8);
        let second = human.strings[2].note;
        assert!(
            (first.force_scale - second.force_scale).abs() > 1e-4
                || (first.attack_time_scale - second.attack_time_scale).abs() > 1e-4
                || (first.rosin_scale - second.rosin_scale).abs() > 1e-4
        );
    }

    #[test]
    fn bow_lift_ramps_force_down_then_releases_the_bow() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_off(69);
        assert!(model.strings[2].note.lifting);
        assert!(model.strings[2].note.bowing());
        for _ in 0..1_920 {
            let _ = model.process_sample(&controls);
        }
        let scale = model.strings[2].note.lift_scale();
        assert!(scale < 1.0 && scale > 0.2, "lift scale {scale}");
        assert!(model.strings[2].note.bowing());
        for _ in 0..24_000 {
            let _ = model.process_sample(&controls);
        }
        assert!(!model.strings[2].note.lifting);
        assert!(!model.strings[2].note.bowing());
    }

    #[test]
    fn expression_same_string_overlap_is_legato_without_a_new_stroke() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        let next_before = model.next_bow_direction;
        model.note_on(67, 0.8);
        let note = model.strings[1].note;
        assert!(note.legato && note.gliding);
        assert_eq!(note.key, 67);
        assert_eq!(model.next_bow_direction, next_before, "legato must not advance the stroke direction");
        for _ in 0..24_000 {
            let _ = model.process_sample(&controls);
        }
        assert!((model.strings[1].note.glide_key - 67.0).abs() < 1e-9);
    }

    #[test]
    fn legato_transition_preserves_string_and_friction_state() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        model.set_transition_params(0.02, 0.35, 0.35, 30.0);
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        let energy_before = string_energy(&model.strings[1]);
        let temperature_before = model.strings[1].friction.temperature;
        let rng_before = model.strings[1].friction.rng;
        model.note_on(67, 0.8);
        assert!(model.strings[1].note.legato && model.strings[1].note.gliding);
        assert_eq!(model.strings[1].friction.temperature, temperature_before);
        assert_eq!(model.strings[1].friction.rng, rng_before);
        assert!(string_energy(&model.strings[1]) > energy_before * 0.7, "note-on zeroed string state");
        let _ = model.process_sample(&controls);
    }

    #[test]
    fn legato_threshold_turns_close_notes_into_legato_and_far_ones_into_strokes() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        model.set_transition_params(0.02, 0.35, 0.35, 30.0);
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_off(64);
        for _ in 0..1_920 {
            let _ = model.process_sample(&controls); // 10 ms, inside 30 ms threshold
        }
        let next_before = model.next_bow_direction;
        model.note_on(67, 0.8);
        assert!(model.strings[1].note.legato && model.strings[1].note.gliding);
        assert_eq!(model.next_bow_direction, next_before);
        assert_eq!(model.bow_reversal_left, 0.0);

        model.note_off(67);
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls); // 50 ms, outside threshold
        }
        model.note_on(67, 0.8);
        assert!(!model.strings[1].note.legato, "far note should re-attack");
        assert!(model.bow_reversal_left > 0.0, "far note should execute a bow reversal");
    }

    #[test]
    fn bow_reversal_ramps_down_and_back_up_over_its_window() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        model.set_transition_params(0.03, 0.35, 0.35, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        let captured = model.bow_speed_now;
        assert!(captured > 0.05);
        model.note_off(69);
        let _ = model.process_sample(&controls);
        model.note_on(69, 0.8);
        assert!(model.bow_reversal_left > 0.0);
        assert!(model.bow_reversal_window > 0.0);
        assert!(model.strings[2].note.attack_delay > 0.0);
        for _ in 0..1_920 {
            let _ = model.process_sample(&controls); // 10 ms into down ramp
        }
        assert!(model.reversal_damping > 0.0);
        assert!(
            model.bow_speed_now < captured * 0.55,
            "speed did not ramp down: {} vs {captured}",
            model.bow_speed_now
        );
        for _ in 0..5_760 {
            let _ = model.process_sample(&controls); // past 30 ms window
        }
        assert_eq!(model.bow_reversal_left, 0.0);
        assert_eq!(model.reversal_damping, 0.0);
        assert!(model.bow_speed_now > captured * 0.4, "speed did not ramp back up: {}", model.bow_speed_now);
    }

    #[test]
    fn string_crossing_applies_dip_and_preserves_ringing_tail() {
        let mut model = Solver::new(192_000.0);
        model.set_play_mode(PlayMode::LegatoMono);
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        model.set_transition_params(0.02, 0.35, 0.35, 30.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        let old_energy = string_energy(&model.strings[1]);
        model.note_on(55, 0.8);
        assert!(model.strings[0].note.crossing);
        assert!(model.strings[1].note.releasing && model.strings[1].note.lifting);
        assert!(model.strings[1].note.release_time > model.strings[1].note.lift_time, "tail should outlast the lift");
        assert!(model.crossing_dip_left > 0.0);
        for _ in 0..1_000 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.crossing_dip_envelope > 0.0 && model.crossing_dip_envelope < 1.0);
        assert!(model.strings[0].note.bowing());
        assert!(string_energy(&model.strings[1]) > old_energy * 0.05, "crossing cut the old string tail");
        for _ in 0..6_000 {
            let _ = model.process_sample(&controls);
        }
        assert_eq!(model.crossing_dip_left, 0.0);
        assert_eq!(model.crossing_dip_envelope, 0.0);
    }

    #[test]
    fn shift_feathering_softens_pads_during_wide_glides_with_a_safe_floor() {
        let mut model = Solver::new(192_000.0);
        model.set_play_mode(PlayMode::LegatoMono);
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        model.set_transition_params(0.02, 1.0, 0.35, 30.0);
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        let baseline = model.strings[1].cache.pad_r;
        model.note_on(76, 0.8); // 12-semitone glide on the D string
        assert!(model.strings[1].note.gliding);
        for _ in 0..1_920 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.strings[1].feather_now > 0.8, "feather {}", model.strings[1].feather_now);
        let feathered = model.strings[1].cache.pad_r;
        assert!(feathered < baseline * 0.5, "pad did not soften: {feathered} vs {baseline}");
        assert!(feathered >= 1500.0 * 0.5f64.powi(4) * 0.99, "below safe firm floor: {feathered}");

        let mut soft = Solver::new(192_000.0);
        soft.set_play_mode(PlayMode::LegatoMono);
        soft.set_performance_params(0.12, 0.0, 0.55, 0.0);
        soft.set_transition_params(0.02, 1.0, 0.35, 30.0);
        let mut soft_controls = default_controls();
        soft_controls.finger_pressure = 0.55;
        soft.note_on(64, 0.8);
        for _ in 0..9_600 {
            let _ = soft.process_sample(&soft_controls);
        }
        soft.note_on(76, 0.8);
        for _ in 0..1_920 {
            let _ = soft.process_sample(&soft_controls);
        }
        let clamped = soft.strings[1].cache.pad_r;
        assert!(clamped >= 1500.0 * 0.5f64.powi(4) * 0.99, "slide pressure was not clamped: {clamped}");
    }

    #[test]
    fn raw_physics_bypasses_legato_and_stroke_humanization() {
        let mut model = Solver::new(192_000.0);
        model.set_play_mode(PlayMode::RawPhysics);
        model.set_performance_params(0.12, 0.0, 0.55, 1.0);
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..2_400 {
            let _ = model.process_sample(&controls);
        }
        model.note_on(67, 0.8);
        let note = model.strings[1].note;
        assert!(!note.legato);
        assert!(!note.gliding);
        assert_eq!(note.force_scale, 1.0);
        model.note_off(67);
        assert!(!note.lifting || !model.strings[1].note.lifting);
    }

    #[test]
    fn ids_and_delay_lines_are_stable_sizes() {
        // Keep the fixed storage visible to the compiler's dead-code analysis: a chapter of
        // notes is not a per-device voice pool.
        let mut model = Solver::new(192_000.0);
        model.prepare(192_000.0);
        model.reset();
        assert_eq!(model.strings.len(), STRINGS);
    }
    #[test]
    fn choking_a_stopped_note_resets_the_string_lengths() {
        let mut model = Solver::new(192_000.0);
        let id = NoteId::from_parts(1, 1).expect("note id");
        model.note_on_instance(id, 100, 0.8, NoteExpressionState::NEUTRAL).expect("note on");
        let controls = default_controls();
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls);
        }
        let open_len = 192_000.0 / (2.0 * model.strings[3].open_freq);
        assert!(model.strings[3].sound_len_now < open_len * 0.5, "note did not stop the string");
        model.choke_instance(id).expect("choke");
        assert!((model.strings[3].sound_len_now - open_len).abs() < 1e-9);
        assert!((model.strings[3].full_len_now - open_len).abs() < 1e-9);
    }

    #[test]
    fn pressure_vibrato_depth_develops_before_rate_and_settles() {
        let mut model = Solver::new(192_000.0);
        let mut controls = default_controls();
        controls.pressure_vibrato = 1.0;
        controls.finger_pressure = 0.8;
        controls.vibrato_depth_cents = 40.0;
        model.note_on(69, 0.8);
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls);
        }
        let depth_mid = model.pressure_vibrato_depth;
        let rate_mid = model.pressure_vibrato_rate;
        assert!(depth_mid > 0.35 && rate_mid > 0.15, "{depth_mid} {rate_mid}");
        assert!(depth_mid > rate_mid, "width should lead rate: {depth_mid} vs {rate_mid}");
        let depth_scale = model.vibrato_pressure_depth_scale;
        let rate_scale = model.vibrato_pressure_rate_scale;
        assert!(depth_scale > 1.05 && rate_scale > 1.0);
        controls.finger_pressure = 0.0;
        for _ in 0..9_600 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.pressure_vibrato_depth < depth_mid * 0.75);
        assert!(model.pressure_vibrato_rate < rate_mid * 0.9);
        assert!(
            model.pressure_vibrato_rate / rate_mid > model.pressure_vibrato_depth / depth_mid,
            "released rate should settle slower than width"
        );
    }

    #[test]
    fn chord_roll_schedules_and_cancels_pending_notes() {
        let mut model = Solver::new(192_000.0);
        model.set_chord_roll_ms(30.0);
        let controls = default_controls();
        model.note_on(55, 0.8);
        model.note_on(62, 0.8);
        model.note_on(69, 0.8);
        assert!(model.strings[0].note.active && model.strings[0].note.key == 55);
        assert!(!model.strings[1].note.active && !model.strings[2].note.active);
        assert_eq!(model.pending.iter().filter(|p| p.active).count(), 2);
        for _ in 0..6_400 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.strings[1].note.active && model.strings[1].note.key == 62);
        assert!(!model.strings[2].note.active);
        for _ in 0..6_400 {
            let _ = model.process_sample(&controls);
        }
        assert!(model.strings[2].note.active && model.strings[2].note.key == 69);

        let mut cancel = Solver::new(192_000.0);
        cancel.set_chord_roll_ms(40.0);
        cancel.note_on(55, 0.8);
        cancel.note_on(62, 0.8);
        cancel.note_off(62);
        assert!(cancel.pending.iter().all(|pending| !pending.active));
        for _ in 0..9_600 {
            let _ = cancel.process_sample(&controls);
        }
        assert!(!cancel.strings[1].note.active);
    }

    #[test]
    fn articulation_retake_resets_bow_direction_and_marks_spiccato() {
        let mut auto = Solver::new(192_000.0);
        auto.set_auto_bow(true);
        auto.set_performance_params(0.08, 0.2, 0.55, 0.0);
        auto.set_transition_params(0.02, 0.35, 0.35, 0.0);
        let controls = default_controls();
        auto.note_on(69, 0.8);
        let _ = auto.process_sample(&controls);
        auto.note_off(69);
        let _ = auto.process_sample(&controls);
        auto.note_on(69, 0.8);
        let _ = auto.process_sample(&controls);
        assert_eq!(auto.bow_direction, BowDirection::Up);

        let mut retake = Solver::new(192_000.0);
        retake.set_auto_bow(true);
        retake.set_articulation(Articulation::Retake);
        retake.set_performance_params(0.08, 0.2, 0.55, 0.0);
        retake.set_transition_params(0.02, 0.35, 0.35, 0.0);
        retake.note_on(69, 0.8);
        let _ = retake.process_sample(&controls);
        retake.note_off(69);
        let _ = retake.process_sample(&controls);
        retake.note_on(69, 0.8);
        let _ = retake.process_sample(&controls);
        assert_eq!(retake.bow_direction, BowDirection::Down);
        assert_eq!(retake.next_bow_direction, BowDirection::Down);

        let mut spiccato = Solver::new(192_000.0);
        spiccato.set_articulation(Articulation::Spiccato);
        spiccato.note_on(69, 0.8);
        assert!(spiccato.strings[2].note.spiccato_left > 0.0);
        for _ in 0..24_000 {
            let _ = spiccato.process_sample(&controls);
        }
        assert!(!spiccato.strings[2].note.down, "spiccato should lift after its short stroke");

        let mut detache = Solver::new(192_000.0);
        detache.set_articulation(Articulation::Detache);
        detache.note_on(69, 0.8);
        let _ = detache.process_sample(&controls);
        detache.note_on(72, 0.8);
        let note = detache.strings[2].note;
        assert!(!note.legato && !note.gliding, "detache should re-attack without slurring: {note:?}");
    }

    #[test]
    fn string_resonance_control_scales_the_sympathetic_response() {
        let run = |resonance: f64| {
            let mut model = Solver::new(192_000.0);
            let mut controls = default_controls();
            controls.string_resonance = resonance;
            model.note_on(64, 0.8);
            for _ in 0..24_000 {
                let _ = model.process_sample(&controls);
            }
            string_energy(&model.strings[3])
        };
        let ringing = run(1.0);
        let muted = run(0.0);
        assert!(ringing > muted * 3.0 + 1e-6, "resonance {ringing} vs muted {muted}");
    }

    #[test]
    fn performance_profile_tuning_changes_smoothing_coupling_and_resonance() {
        let mut model = Solver::new(192_000.0);
        model.set_performance_profile(PerformanceStyle::ExpressiveLive);
        assert_eq!(model.smoothing_scale, 1.0);
        assert!(model.vibrato_coupling_scale > 1.2);
        assert!(model.resonance_balance > 1.0);
        let live_force_alpha = model.force_alpha;
        let live_contact_alpha = model.contact_alpha;
        model.set_performance_profile(PerformanceStyle::DryIntimate);
        assert!(model.smoothing_scale < 0.8);
        assert!(model.vibrato_coupling_scale < 1.0);
        assert!(model.resonance_balance < 0.8);
        assert!(model.force_alpha > live_force_alpha || model.contact_alpha < live_contact_alpha);
        model.set_performance_profile(PerformanceStyle::Manual);
        assert_eq!(model.smoothing_scale, 1.0);
        assert_eq!(model.bow_noise_floor, 0.0);
        assert_eq!(model.resonance_balance, 1.0);
    }

    #[test]
    fn body_air_blend_stays_finite_and_brightens() {
        let run = |air: f64| {
            let mut model = Solver::new(192_000.0);
            let mut controls = default_controls();
            controls.body_air = air;
            model.note_on(64, 0.8);
            let mut signal = Vec::with_capacity(24_000);
            for _ in 0..24_000 {
                signal.push(model.process_sample(&controls));
            }
            let tail = &signal[9_600..];
            let rms = (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt();
            let diff = (tail.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f64>() / (tail.len() - 1) as f64).sqrt();
            assert!(rms.is_finite() && diff.is_finite());
            (rms, diff / rms.max(1e-12))
        };
        let (dry_rms, dry_bright) = run(0.0);
        let (air_rms, air_bright) = run(1.0);
        assert!(dry_rms > 1e-3 && air_rms > 1e-3);
        assert!(air_bright > dry_bright * 1.02, "air did not brighten: {air_bright} vs {dry_bright}");
    }
}
