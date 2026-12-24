// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Violin: a native physical-model bowed-string instrument (`docs/spec/violin.md`).
//!
//! The shared physical engine lives in `strings_core`; this crate supplies the Violin profile,
//! parameter mapping, instrument-specific finish stage and host bindings.

mod finish;
mod panel;
pub mod params;

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod tests;

use strings_core::articulation::control::{Controls, OutputControl};
use strings_core::articulation::performance::{ExpressionSource, PerformanceStyle as PerformanceProfile};
use strings_core::engine::{EngineError, StringsEngine};
use strings_core::profile::{InstrumentProfile, ProfileError, QualityLevel};
use strings_core::voice::{NoteEventError, NoteExpressionKind, NoteExpressionState, NoteId};
use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, NoteEvent, NoteInstanceDevice,
    NoteInstanceDispatchError, NoteInstanceEvent, NoteInstanceId, ParamBank, ProcessContext, Role, check_sample_rate,
    controller,
};

use crate::finish::FinishStage;
use crate::params::{COUNT, PARAMS, p};
use strings_core::articulation::performance::{Articulation, HarmonicMode, PlayMode};

pub use crate::panel::layout;
pub use strings_core::profile::presets::violin_profile;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("violin", "Violin", Role::Instrument, &PARAMS);

/// The device wrapper: parameters, host bindings, finish stage and output controls.
pub struct Violin {
    params: ParamBank<COUNT>,
    engine: StringsEngine,
    output_control: OutputControl,
    finish: FinishStage,
    finish_active: bool,
    was_playing: bool,
    // Raw controller targets (updated by MIDI events, read at control ticks).
    mod_wheel_target: f64,
    pressure_target: f64,
    expression_target: f64,
    cc74_target: f64,
    pitch_bend_target: f64,
    expression_source: ExpressionSource,
}

impl Violin {
    fn from_engine(sample_rate: f64, engine: StringsEngine) -> Self {
        let character = engine.profile().character;
        let bridge_mm = engine.profile().bow.bridge_distance_m * 1000.0;
        let mut violin = Self {
            params: ParamBank::new(&PARAMS),
            engine,
            output_control: OutputControl::new(),
            finish: FinishStage::new(sample_rate, character),
            finish_active: false,
            was_playing: false,
            mod_wheel_target: 0.0,
            pressure_target: 0.0,
            expression_target: 1.0,
            cc74_target: 0.5,
            pitch_bend_target: 0.0,
            expression_source: ExpressionSource::Cc11,
        };
        violin.params.set(p::BRIDGE_DISTANCE, bridge_mm);
        violin.reset_device();
        violin
    }

    fn build(sample_rate: f64) -> Self {
        Self::from_engine(sample_rate, StringsEngine::new_default(sample_rate))
    }

    fn param(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn controller_targets(&mut self) {
        self.mod_wheel_target = 0.0;
        self.pressure_target = 0.0;
        self.expression_target = 1.0;
        self.cc74_target = 0.5;
        self.pitch_bend_target = 0.0;
    }

    /// Raw target controls from the current parameter bank and controller values.
    fn target_controls(&self) -> Controls {
        let energy = if self.engine.is_raw_physics() {
            self.expression_target
        } else {
            match self.expression_source {
                ExpressionSource::Cc11 => self.expression_target,
                ExpressionSource::Cc1 => self.mod_wheel_target,
                ExpressionSource::Aftertouch => self.pressure_target,
            }
        };
        Controls {
            bow_force: self.param(p::BOW_FORCE),
            bow_speed: self.param(p::BOW_SPEED),
            bridge_distance_m: self.param(p::BRIDGE_DISTANCE) / 1000.0,
            rosin: self.param(p::ROSIN),
            bow_noise: self.param(p::BOW_NOISE),
            finger_pressure: self.param(p::FINGER_PRESSURE),
            vibrato_depth_cents: self.param(p::VIBRATO_DEPTH) + self.mod_wheel_target * 50.0,
            vibrato_rate: self.param(p::VIBRATO_RATE) + self.mod_wheel_target * 0.2,
            damping: self.param(p::DAMPING),
            release_seconds: self.param(p::RELEASE),
            body: self.param(p::BODY),
            mute: if self.params.on(p::MUTE) { 1.0 } else { 0.0 },
            pitch_bend: self.pitch_bend_target,
            pressure: self.pressure_target,
            expression: energy,
            cc74: self.cc74_target,
            body_knock: self.param(p::BODY_KNOCK),
            string_prep: self.param(p::STRING_PREP),
            hair_tilt: self.param(p::HAIR_TILT),
            bow_engagement: self.param(p::BOW_ENGAGEMENT),
            pressure_vibrato: self.param(p::PRESSURE_VIBRATO),
            string_resonance: self.param(p::STRING_RESONANCE),
            body_air: self.param(p::BODY_AIR),
        }
    }

    fn sync_performance_params(&mut self) {
        let profile = PerformanceProfile::from_param(self.param(p::PERFORMANCE_PROFILE));
        let tuning = profile.tuning();
        self.engine.set_performance_profile(profile);
        self.engine.set_play_mode(PlayMode::from_param(self.param(p::PLAY_MODE)));
        self.engine.set_auto_bow(self.params.on(p::AUTO_BOW));
        self.engine.set_articulation(Articulation::from_param(self.param(p::ARTICULATION)));
        self.engine.set_harmonic_mode(HarmonicMode::from_param(self.param(p::HARMONIC)));
        self.engine.set_stroke_variation(self.param(p::STROKE_VARIATION));
        self.engine.set_chord_roll_ms(self.param(p::CHORD_ROLL) * 1000.0);
        self.engine.set_performance_params(
            self.param(p::LEGATO_TIME),
            self.param(p::VIBRATO_DELAY),
            self.param(p::ATTACK_SHARPNESS),
            self.param(p::HUMANIZE),
        );
        self.engine.set_expression_range(self.param(p::EXPRESSION_MIN), self.param(p::EXPRESSION_MAX));
        self.engine.set_transition_params(
            self.param(p::BOW_REVERSAL),
            self.param(p::SHIFT_FEATHERING),
            self.param(p::STRING_CROSSING_DIP),
            self.param(p::LEGATO_THRESHOLD),
        );
        self.expression_source = ExpressionSource::from_param(self.param(p::EXPRESSION_CC));
        self.engine.set_smoothing_scale(tuning.smoothing_scale);
    }

    fn reset_device(&mut self) {
        self.controller_targets();
        let target = self.target_controls();
        self.engine.reset_with_controls(&target);
        let level = QualityLevel::from_param(self.param(p::QUALITY));
        let _ = self.engine.set_quality(level);
        self.finish.reset();
        self.output_control.snap(
            self.param(p::PAN),
            self.param(p::VOLUME),
            self.param(p::MIC_BLEND),
            self.param(p::ROOM),
            self.param(p::FINISH),
            self.params.on(p::POST_ON),
        );
        self.finish_active = self.output_control.post_mix > 0.0;
        self.was_playing = false;
        self.engine.set_release(self.param(p::RELEASE));
        self.engine.set_pizzicato(self.params.on(p::PIZZICATO));
        self.sync_performance_params();
    }

    /// Immediately clears all sounding strings, body and stick-slip state.
    pub fn panic(&mut self) {
        let target = self.target_controls();
        self.engine.panic_with_controls(&target);
        self.finish.reset();
        self.finish_active = self.output_control.post_mix > 0.0;
    }

    fn apply_param_side_effects(&mut self, index: usize, stored: f64) {
        match index {
            p::PIZZICATO => self.engine.set_pizzicato(stored >= 0.5),
            p::RELEASE => self.engine.set_release(stored),
            p::PLAY_MODE
            | p::EXPRESSION_CC
            | p::LEGATO_TIME
            | p::VIBRATO_DELAY
            | p::ATTACK_SHARPNESS
            | p::HUMANIZE
            | p::AUTO_BOW
            | p::EXPRESSION_MIN
            | p::EXPRESSION_MAX
            | p::BOW_REVERSAL
            | p::SHIFT_FEATHERING
            | p::STRING_CROSSING_DIP
            | p::LEGATO_THRESHOLD
            | p::STROKE_VARIATION
            | p::ARTICULATION
            | p::HARMONIC
            | p::CHORD_ROLL
            | p::PERFORMANCE_PROFILE => self.sync_performance_params(),
            p::QUALITY => {
                let level = QualityLevel::from_param(stored);
                let _ = self.engine.set_quality(level);
            }
            _ => {}
        }
    }
}

impl Default for Violin {
    fn default() -> Self {
        Self::new()
    }
}

impl Violin {
    /// A new Violin at the default sample rate.
    pub fn new() -> Self {
        Self::build(DEFAULT_SAMPLE_RATE)
    }

    /// A new Violin made for `sample_rate`.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        Ok(Self::build(sample_rate))
    }

    /// Builds a Violin with a supplied serializable instrument profile.
    pub fn with_profile(sample_rate: f64, profile: InstrumentProfile) -> Result<Self, ProfileError> {
        let sample_rate = check_sample_rate(sample_rate).map_err(|error| ProfileError(error.to_string()))?;
        let engine = StringsEngine::new(profile, sample_rate).map_err(|error| match error {
            EngineError::Profile(error) => error,
            EngineError::UnsupportedSampleRate => ProfileError("unsupported sample rate".into()),
        })?;
        Ok(Self::from_engine(sample_rate, engine))
    }

    /// `(key, held)` of each string for crate tests.
    #[cfg(test)]
    pub(crate) fn bowed_strings_for_test(&self) -> [(u8, bool); 4] {
        let held = self.engine.bowed_strings();
        std::array::from_fn(|index| held[index])
    }

    /// Number of body modes allowed by the active quality level.
    pub fn active_modal_count(&self) -> usize {
        self.engine.active_modal_count()
    }

    /// Number of body modes awake after the most recent processed sample (tests).
    pub fn awake_modal_count(&self) -> usize {
        self.engine.awake_modal_count()
    }

    /// Internal solver rate selected by the active quality level, Hz.
    pub fn solver_rate_hz(&self) -> f64 {
        self.engine.solver_rate_hz()
    }
}

impl Violin {
    fn sync_transport(&mut self, context: &ProcessContext) {
        // A transport stop is a panic boundary: clear sounding strings and stick-slip state
        // immediately rather than leaving a runaway voice ringing into the next transport run.
        if self.was_playing && !context.playing {
            self.panic();
        }
        self.was_playing = context.playing;
    }
}

impl Device for Violin {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        let mut out = [0.0f32; MAX_READOUTS];
        out[0] = self.engine.controls_ref().expression.clamp(0.0, 2.0) as f32;
        Some(out)
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.engine.prepare(sample_rate).map_err(|_| DeviceError::InvalidSampleRate(sample_rate))?;
        let character = self.engine.profile().character;
        self.finish.prepare(sample_rate, character);
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.reset_device();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let previous = self.param(index);
        if let Some(stored) = self.params.set(index, value) {
            if index == p::BODY_KNOCK {
                if stored > 0.0 && stored != previous {
                    self.engine.trigger_body_knock(stored);
                }
            } else {
                self.apply_param_side_effects(index, stored);
            }
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn set_context(&mut self, context: &ProcessContext) {
        self.sync_transport(context);
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        // Direct process callers and engine-driven blocks share the stop boundary; set_context
        // handles the engine's pre-dispatch path so a frame-zero live note survives a stop.
        self.sync_transport(context);

        // FTZ/DAZ guard, idle transition and fixed-rate solver resampling all live in the core.
        self.engine.begin_block();

        let target = self.target_controls();
        let pan_target = self.param(p::PAN);
        let volume_target = self.param(p::VOLUME);
        let mic_target = self.param(p::MIC_BLEND);
        let room_target = self.param(p::ROOM);
        let finish_target = self.param(p::FINISH);
        let post_on = self.params.on(p::POST_ON);
        let trim = self.engine.profile().body.output_trim;
        let frames = buffer.len() / 2;
        for frame in 0..frames {
            let host = self.engine.next_host_sample(&target);
            for _ in 0..host.control_ticks {
                self.output_control.tick(pan_target, volume_target, mic_target, room_target, finish_target, post_on);
            }
            let voiced = host.sample;
            let (voiced_l, voiced_r) = if self.output_control.post_mix > 0.0 {
                if !self.finish_active {
                    self.finish.reset();
                    self.finish_active = true;
                }
                let output = self.output_control;
                self.finish.process(voiced, voiced, output.mic_blend, output.room, output.finish, output.post_mix)
            } else {
                if self.finish_active {
                    self.finish.reset();
                    self.finish_active = false;
                }
                (voiced, voiced)
            };
            let gain = self.output_control.gain * trim;
            let left_gain = self.output_control.left_gain;
            let right_gain = self.output_control.right_gain;
            let left = if voiced_l.is_finite() { (voiced_l * gain * left_gain).clamp(-4.0, 4.0) } else { 0.0 };
            let right = if voiced_r.is_finite() { (voiced_r * gain * right_gain).clamp(-4.0, 4.0) } else { 0.0 };
            let slot = frame * 2;
            buffer[slot] = left as f32;
            buffer[slot + 1] = right as f32;
        }
    }

    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::Instance { id, event } => {
                let _ = NoteInstanceDevice::event(self, id, event);
            }
            NoteEvent::On { key, velocity } if key <= 127 && velocity.is_finite() => {
                if velocity <= 0.0 {
                    self.engine.note_off(key);
                } else {
                    self.engine.note_on(key, velocity);
                }
            }
            NoteEvent::Off { key, .. } if key <= 127 => self.engine.note_off(key),
            NoteEvent::Controller { number, value } if value.is_finite() => {
                let value = f64::from(value.clamp(0.0, 1.0));
                match number {
                    controller::MODULATION => self.mod_wheel_target = value,
                    11 => self.expression_target = value,
                    64 => {}
                    74 => self.cc74_target = value,
                    120 => self.panic(),
                    123 => self.engine.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.pitch_bend_target = f64::from(value.clamp(-1.0, 1.0));
            }
            NoteEvent::Pressure(value) if value.is_finite() => {
                self.pressure_target = f64::from(value.clamp(0.0, 1.0));
            }
            NoteEvent::AllNotesOff => self.engine.all_notes_off(),
            _ => {}
        }
    }

    fn note_instances(&mut self) -> Option<&mut dyn NoteInstanceDevice> {
        Some(self)
    }
}

fn core_note_id(id: NoteInstanceId) -> Result<NoteId, NoteInstanceDispatchError> {
    NoteId::from_parts(id.origin(), id.serial()).ok_or(NoteInstanceDispatchError::InvalidEvent)
}

fn core_expression(expression: suhina_device_api::NoteExpressionState) -> NoteExpressionState {
    let mut out = NoteExpressionState::NEUTRAL;
    let _ = out.set(NoteExpressionKind::Pitch, expression.value(suhina_device_api::NoteExpressionKind::Pitch));
    let _ = out.set(NoteExpressionKind::Pressure, expression.value(suhina_device_api::NoteExpressionKind::Pressure));
    let _ = out.set(NoteExpressionKind::Timbre, expression.value(suhina_device_api::NoteExpressionKind::Timbre));
    out
}

fn core_expression_kind(kind: suhina_device_api::NoteExpressionKind) -> NoteExpressionKind {
    match kind {
        suhina_device_api::NoteExpressionKind::Pitch => NoteExpressionKind::Pitch,
        suhina_device_api::NoteExpressionKind::Pressure => NoteExpressionKind::Pressure,
        suhina_device_api::NoteExpressionKind::Timbre => NoteExpressionKind::Timbre,
    }
}

fn device_error(error: NoteEventError) -> NoteInstanceDispatchError {
    match error {
        NoteEventError::InvalidEvent => NoteInstanceDispatchError::InvalidEvent,
        NoteEventError::AlreadyActive => NoteInstanceDispatchError::AlreadyActive,
        NoteEventError::UnknownInstance => NoteInstanceDispatchError::UnknownInstance,
        NoteEventError::Capacity => NoteInstanceDispatchError::Capacity,
    }
}

impl NoteInstanceDevice for Violin {
    fn event(&mut self, id: NoteInstanceId, event: NoteInstanceEvent) -> Result<(), NoteInstanceDispatchError> {
        let event = event.validated().ok_or(NoteInstanceDispatchError::InvalidEvent)?;
        let core_id = core_note_id(id)?;
        match event {
            NoteInstanceEvent::On { key, velocity, expression } => {
                self.engine.note_on_instance(core_id, key, velocity, core_expression(expression)).map_err(device_error)
            }
            NoteInstanceEvent::Off { .. } => self.engine.note_off_instance(core_id).map_err(device_error),
            NoteInstanceEvent::Expression { kind, value } => {
                self.engine.expression_instance(core_id, core_expression_kind(kind), value).map_err(device_error)
            }
            NoteInstanceEvent::Choke { .. } => {
                let result = self.engine.choke_instance(core_id);
                match result {
                    Ok(sounded) => {
                        if sounded && self.engine.is_idle() {
                            self.finish.reset();
                            self.finish_active = self.output_control.post_mix > 0.0;
                        }
                        Ok(())
                    }
                    Err(error) => Err(device_error(error)),
                }
            }
        }
    }

    fn drain_finished(&mut self, output: &mut [Option<NoteInstanceId>]) -> usize {
        let mut temp = [None; 16];
        let capacity = output.len().min(temp.len());
        if capacity == 0 {
            return 0;
        }
        let count = self.engine.drain_finished(&mut temp[..capacity]);
        for (slot, id) in output.iter_mut().take(count).zip(temp.iter().take(count)) {
            *slot = id.and_then(|id| NoteInstanceId::from_parts(id.origin(), id.serial()));
        }
        count
    }
}
