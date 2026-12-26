// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Host-rate reusable engine: fixed-rate solver, control smoothing, resampling and output guard.
//!
//! [`StringsEngine`] owns every scratch buffer, LUT and modal table after construction. Host
//! crates feed raw [`Controls`] targets at any sample rate; the engine smooths them at the 3 kHz
//! control rate and advances the fixed-rate solver through its preallocated resampler. No method
//! other than construction/profile preparation allocates.

use std::fmt;

use suhina_dsp::DcBlocker;

use crate::articulation::control::{CONTROL_RATE_HZ, ControlState, Controls};
use crate::articulation::performance::{Articulation, HarmonicMode, PerformanceStyle, PlayMode};
use crate::profile::hooks::InstrumentHooks;
use crate::profile::{InstrumentProfile, ProfileError, QualityLevel};
use crate::solver::Solver;
use crate::solver::resample::FixedRateResampler;
use crate::voice::{NoteEventError, NoteExpressionKind, NoteExpressionState, NoteId};

/// Error returned when constructing or preparing the shared engine.
#[derive(Debug)]
pub enum EngineError {
    Profile(ProfileError),
    UnsupportedSampleRate,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Profile(error) => write!(f, "{error}"),
            Self::UnsupportedSampleRate => f.write_str("unsupported sample rate"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<ProfileError> for EngineError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}

/// One host-rate frame with the number of control ticks processed on that frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostSample {
    pub sample: f64,
    pub control_ticks: u32,
}

/// Reusable host-rate bowed-string engine.
pub struct StringsEngine {
    sample_rate: f64,
    solver: Solver,
    resampler: FixedRateResampler,
    control: ControlState,
    control_phase: f64,
    idle: bool,
    dc: DcBlocker,
    mute_lp: f64,
    mute_lp_alpha: f64,
}

impl StringsEngine {
    /// Builds an engine from a validated serializable profile for a host sample rate.
    pub fn new(profile: InstrumentProfile, sample_rate: f64) -> Result<Self, EngineError> {
        if !sample_rate.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            return Err(EngineError::UnsupportedSampleRate);
        }
        profile.validate()?;
        let solver_rate = profile.quality.level(QualityLevel::Balanced).solver_rate_hz;
        let solver = Solver::with_profile(solver_rate, profile)?;
        let mut engine = Self {
            sample_rate,
            solver,
            resampler: FixedRateResampler::default(),
            control: ControlState::new(),
            control_phase: 1.0,
            idle: true,
            dc: DcBlocker::new(sample_rate),
            mute_lp: 0.0,
            mute_lp_alpha: 0.0,
        };
        engine.set_rates();
        engine.reset();
        Ok(engine)
    }

    /// Builds the default Violin engine, falling back safely if a caller supplies a bad rate.
    pub fn new_default(sample_rate: f64) -> Self {
        let rate = if sample_rate.is_finite() && (8_000.0..=384_000.0).contains(&sample_rate) {
            sample_rate
        } else {
            48_000.0
        };
        match Self::new(crate::profile::presets::violin(), rate) {
            Ok(engine) => engine,
            Err(_) => {
                let mut engine = Self {
                    sample_rate: 48_000.0,
                    solver: Solver::new(192_000.0),
                    resampler: FixedRateResampler::default(),
                    control: ControlState::new(),
                    control_phase: 1.0,
                    idle: true,
                    dc: DcBlocker::new(48_000.0),
                    mute_lp: 0.0,
                    mute_lp_alpha: 0.0,
                };
                engine.set_rates();
                engine.reset();
                engine
            }
        }
    }

    /// Builds an engine with a non-serializable instrument hook implementation.
    pub fn with_hooks(
        profile: InstrumentProfile,
        sample_rate: f64,
        hooks: Box<dyn InstrumentHooks>,
    ) -> Result<Self, EngineError> {
        if !sample_rate.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            return Err(EngineError::UnsupportedSampleRate);
        }
        profile.validate()?;
        let solver_rate = profile.quality.level(QualityLevel::Balanced).solver_rate_hz;
        let solver = Solver::with_profile_and_hooks(solver_rate, profile, Some(hooks))?;
        let mut engine = Self {
            sample_rate,
            solver,
            resampler: FixedRateResampler::default(),
            control: ControlState::new(),
            control_phase: 1.0,
            idle: true,
            dc: DcBlocker::new(sample_rate),
            mute_lp: 0.0,
            mute_lp_alpha: 0.0,
        };
        engine.set_rates();
        engine.reset();
        Ok(engine)
    }

    /// Swaps in a validated instrument profile and rebuilds tables; call off the audio thread.
    pub fn reprofile(&mut self, profile: &InstrumentProfile) -> Result<(), EngineError> {
        profile.validate()?;
        self.solver.reprofile(profile.clone())?;
        self.set_rates();
        self.resampler.reset();
        self.dc = DcBlocker::new(self.sample_rate);
        self.mute_lp = 0.0;
        self.control.snap(Controls::DEFAULT);
        self.control_phase = 1.0;
        self.idle = true;
        Ok(())
    }

    fn set_rates(&mut self) {
        let sr = self.sample_rate.max(1.0);
        self.mute_lp_alpha = 1.0 - (-std::f64::consts::TAU * 2500.0 / sr).exp();
        self.resampler.prepare(sr, self.solver.solver_rate());
    }

    /// Rebuilds for a host sample rate, keeping the active profile and quality.
    pub fn prepare(&mut self, sample_rate: f64) -> Result<(), EngineError> {
        if !sample_rate.is_finite() || !(8_000.0..=384_000.0).contains(&sample_rate) {
            return Err(EngineError::UnsupportedSampleRate);
        }
        self.sample_rate = sample_rate;
        self.solver.prepare(self.solver.solver_rate());
        self.dc = DcBlocker::new(sample_rate);
        self.set_rates();
        self.reset();
        Ok(())
    }

    /// Host sample rate in hertz.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Current fixed solver rate in hertz.
    pub fn solver_rate_hz(&self) -> f64 {
        self.solver.solver_rate()
    }

    /// Current validated instrument profile.
    pub fn profile(&self) -> &InstrumentProfile {
        self.solver.profile()
    }

    /// Clears signal state and snaps smoothed controls to neutral defaults.
    pub fn reset(&mut self) {
        self.reset_with_controls(&Controls::DEFAULT);
    }

    /// Clears signal state and snaps smoothed controls to `target` (host reset).
    pub fn reset_with_controls(&mut self, target: &Controls) {
        self.solver.reset();
        self.resampler.reset();
        self.dc.reset();
        self.control.snap(*target);
        self.mute_lp = 0.0;
        self.control_phase = 1.0;
        self.idle = true;
    }

    /// Immediate panic: silences strings and body and clears stick-slip/lifetime state.
    pub fn panic(&mut self) {
        self.panic_with_controls(&Controls::DEFAULT);
    }

    /// Immediate panic that also snaps smoothed controls to `target`.
    pub fn panic_with_controls(&mut self, target: &Controls) {
        self.solver.panic();
        self.resampler.reset();
        self.dc.reset();
        self.mute_lp = 0.0;
        self.control.snap(*target);
        self.control_phase = 1.0;
        self.idle = true;
    }

    /// Selects Low/Balanced/High quality; returns whether the solver rate changed.
    pub fn set_quality(&mut self, level: QualityLevel) -> bool {
        let changed = self.solver.set_quality(level);
        if changed {
            self.set_rates();
            self.resampler.reset();
            self.dc.reset();
            self.mute_lp = 0.0;
        }
        changed
    }

    /// Updates control and physical-solver smoothing scale (e.g. from a performance profile).
    pub fn set_smoothing_scale(&mut self, scale: f64) {
        self.solver.set_smoothing_scale(scale);
        self.control.set_smoothing_scale(scale);
    }

    /// Current smoothed control snapshot.
    pub fn controls_ref(&self) -> &Controls {
        self.control.controls_ref()
    }

    /// Per-block setup: enables FTZ/DAZ and handles the idle/clear transition.
    pub fn begin_block(&mut self) {
        self.solver.begin_block();
        let model_idle = self.solver.is_idle();
        if model_idle && !self.idle {
            self.solver.clear_idle();
            self.resampler.reset();
            self.dc.reset();
            self.mute_lp = 0.0;
            self.idle = true;
        } else if !model_idle {
            self.idle = false;
        }
    }

    /// Advances one host frame using raw target controls.
    ///
    /// Call [`begin_block`](Self::begin_block) once before a run of frames (the block-level
    /// `process_block` helper does this automatically). The returned control tick count tells a
    /// host's output-stage controls how many 3 kHz ticks occurred on this frame.
    pub fn next_host_sample(&mut self, target_controls: &Controls) -> HostSample {
        self.control_phase += CONTROL_RATE_HZ / self.sample_rate.max(1.0);
        let mut control_ticks = 0u32;
        while self.control_phase >= 1.0 {
            self.control_phase -= 1.0;
            self.control.tick(target_controls);
            control_ticks = control_ticks.saturating_add(1);
        }
        if self.idle && !self.solver.is_idle() {
            // A note or knock can start after begin_block before the run of frames.
            self.idle = false;
        }
        let raw = if self.idle {
            0.0
        } else {
            let controls = self.control.controls_ref();
            let solver = &mut self.solver;
            let resampler = &mut self.resampler;
            resampler.next(|| solver.process_sample(controls))
        };
        let filtered = self.dc.process(raw);
        self.mute_lp += self.mute_lp_alpha * (filtered - self.mute_lp);
        let mute = self.control.controls_ref().mute.clamp(0.0, 1.0);
        let voiced = filtered + mute * (self.mute_lp - filtered);
        HostSample { sample: voiced, control_ticks }
    }

    /// Fills a mono host-rate buffer with dry voiced samples.
    pub fn process_block(&mut self, output: &mut [f32], target_controls: &Controls) {
        self.begin_block();
        for slot in output.iter_mut() {
            let frame = self.next_host_sample(target_controls);
            *slot = if frame.sample.is_finite() { frame.sample as f32 } else { 0.0 };
        }
    }

    // --- Profile/performance/model forwarding (all allocation-free) ---

    pub fn set_play_mode(&mut self, mode: PlayMode) {
        self.solver.set_play_mode(mode);
    }

    pub fn is_raw_physics(&self) -> bool {
        self.solver.is_raw_physics()
    }

    pub fn set_performance_profile(&mut self, profile: PerformanceStyle) {
        self.solver.set_performance_profile(profile);
        self.control.set_smoothing_scale(profile.tuning().smoothing_scale);
    }

    pub fn set_performance_params(
        &mut self,
        legato_time: f64,
        vibrato_delay: f64,
        attack_sharpness: f64,
        humanize: f64,
    ) {
        self.solver.set_performance_params(legato_time, vibrato_delay, attack_sharpness, humanize);
    }

    pub fn set_stroke_variation(&mut self, value: f64) {
        self.solver.set_stroke_variation(value);
    }

    pub fn set_articulation(&mut self, articulation: Articulation) {
        self.solver.set_articulation(articulation);
    }

    pub fn set_harmonic_mode(&mut self, mode: HarmonicMode) {
        self.solver.set_harmonic_mode(mode);
    }

    pub fn set_chord_roll_ms(&mut self, milliseconds: f64) {
        self.solver.set_chord_roll_ms(milliseconds);
    }

    pub fn set_auto_bow(&mut self, on: bool) {
        self.solver.set_auto_bow(on);
    }

    pub fn set_expression_range(&mut self, min: f64, max: f64) {
        self.solver.set_expression_range(min, max);
    }

    pub fn set_transition_params(
        &mut self,
        bow_reversal: f64,
        shift_feathering: f64,
        string_crossing_dip: f64,
        legato_threshold_ms: f64,
    ) {
        self.solver.set_transition_params(bow_reversal, shift_feathering, string_crossing_dip, legato_threshold_ms);
    }

    pub fn set_pizzicato(&mut self, on: bool) {
        self.solver.set_pizzicato(on);
    }

    pub fn set_release(&mut self, seconds: f64) {
        self.solver.set_release(seconds);
    }

    pub fn trigger_body_knock(&mut self, amount: f64) {
        self.solver.trigger_body_knock(amount);
    }

    pub fn active_modal_count(&self) -> usize {
        self.solver.active_modal_count()
    }

    pub fn awake_modal_count(&self) -> usize {
        self.solver.awake_modal_count()
    }

    pub fn is_idle(&self) -> bool {
        self.solver.is_idle()
    }

    // --- Note interface ---

    pub fn note_on(&mut self, key: u8, velocity: f32) {
        self.solver.note_on(key, velocity);
    }

    pub fn note_off(&mut self, key: u8) {
        self.solver.note_off(key);
    }

    pub fn note_on_instance(
        &mut self,
        id: NoteId,
        key: u8,
        velocity: f32,
        expression: NoteExpressionState,
    ) -> Result<(), NoteEventError> {
        self.solver.note_on_instance(id, key, velocity, expression)
    }

    pub fn note_off_instance(&mut self, id: NoteId) -> Result<(), NoteEventError> {
        self.solver.note_off_instance(id)
    }

    pub fn expression_instance(
        &mut self,
        id: NoteId,
        kind: NoteExpressionKind,
        value: f64,
    ) -> Result<(), NoteEventError> {
        self.solver.expression_instance(id, kind, value)
    }

    pub fn choke_instance(&mut self, id: NoteId) -> Result<bool, NoteEventError> {
        let sounded = self.solver.choke_instance(id)?;
        if sounded && self.solver.is_idle() {
            self.solver.clear_idle();
            self.resampler.reset();
            self.dc.reset();
            self.mute_lp = 0.0;
            self.idle = true;
        }
        Ok(sounded)
    }

    /// `(key, held)` of each fixed string slot (diagnostic / device test helper).
    pub fn bowed_strings(&self) -> [(u8, bool); crate::profile::MAX_STRINGS] {
        self.solver.bowed_strings()
    }

    pub fn all_notes_off(&mut self) {
        self.solver.all_notes_off();
    }

    pub fn drain_finished(&mut self, output: &mut [Option<NoteId>]) -> usize {
        self.solver.drain_finished(output)
    }
}

impl fmt::Debug for StringsEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StringsEngine")
            .field("sample_rate", &self.sample_rate)
            .field("solver_rate", &self.solver.solver_rate())
            .field("idle", &self.idle)
            .finish()
    }
}
