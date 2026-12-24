// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Violin: a native physical-model bowed-string instrument (`docs/spec/violin.md`).
//!
//! Strings, bow friction, finger pads and the body run at a quality-selected fixed solver rate
//! (Balanced = 192 kHz by default); player and contact controls are smoothed at 3 kHz and
//! resampled to the host rate without allocation. Profiles are serializable data, the audio
//! thread flushes subnormals (FTZ/DAZ), and panics/reset clear runaway stick-slip.

mod body;
mod control;
mod fastmath;
mod finish;
mod friction;
mod model;
mod panel;
pub mod params;
mod performance;
pub mod profile;
mod resample;

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod tests;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, NoteEvent, NoteInstanceDevice,
    NoteInstanceDispatchError, NoteInstanceEvent, NoteInstanceId, ParamBank, ProcessContext, Role, check_sample_rate,
    controller,
};
use suhina_dsp::DcBlocker;
use suhina_ipc::denormals::Flush;

use crate::control::{CONTROL_RATE_HZ, ControlState, Controls, OutputControl};
use crate::finish::FinishStage;
use crate::model::ViolinModel;
use crate::params::{COUNT, PARAMS, p};
use crate::performance::{Articulation, ExpressionSource, HarmonicMode, PerformanceProfile, PlayMode};
use crate::profile::{InstrumentProfile, ProfileError, QualityLevel};
use crate::resample::{FixedRateResampler, INTERNAL_RATE_HZ};

pub use crate::panel::layout;
pub use crate::profile::violin_profile;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("violin", "Violin", Role::Instrument, &PARAMS);

/// The device wrapper: parameters, control-rate smoothing, fixed-rate physics and output.
pub struct Violin {
    params: ParamBank<COUNT>,
    model: ViolinModel,
    sample_rate: f64,
    resampler: FixedRateResampler,
    control: ControlState,
    output_control: OutputControl,
    finish: FinishStage,
    finish_active: bool,
    control_phase: f64,
    idle: bool,
    was_playing: bool,
    dc: DcBlocker,
    mute_lp: f64,
    mute_lp_alpha: f64,
    denormals: Flush,
    // Raw controller targets (updated by MIDI events, read at control ticks).
    mod_wheel_target: f64,
    pressure_target: f64,
    expression_target: f64,
    cc74_target: f64,
    pitch_bend_target: f64,
    expression_source: ExpressionSource,
}

impl Violin {
    fn from_model(sample_rate: f64, model: ViolinModel) -> Self {
        let character = model.profile().character;
        let mut violin = Self {
            params: ParamBank::new(&PARAMS),
            model,
            sample_rate,
            resampler: FixedRateResampler::default(),
            control: ControlState::new(),
            output_control: OutputControl::new(),
            finish: FinishStage::new(sample_rate, character),
            finish_active: false,
            control_phase: 1.0,
            idle: true,
            was_playing: false,
            dc: DcBlocker::new(sample_rate),
            mute_lp: 0.0,
            mute_lp_alpha: 0.0,
            denormals: Flush::detect(),
            mod_wheel_target: 0.0,
            pressure_target: 0.0,
            expression_target: 1.0,
            cc74_target: 0.5,
            pitch_bend_target: 0.0,
            expression_source: ExpressionSource::Cc11,
        };
        violin.set_rates();
        violin.reset();
        violin
    }

    fn build(sample_rate: f64) -> Self {
        Self::from_model(sample_rate, ViolinModel::new(INTERNAL_RATE_HZ))
    }

    fn set_rates(&mut self) {
        let sr = self.sample_rate.max(1.0);
        self.mute_lp_alpha = 1.0 - (-std::f64::consts::TAU * 2500.0 / sr).exp();
        self.resampler.prepare(sr, self.model.solver_rate());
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
        let energy = if self.model.is_raw_physics() {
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
        self.model.set_performance_profile(profile);
        self.model.set_play_mode(PlayMode::from_param(self.param(p::PLAY_MODE)));
        self.model.set_auto_bow(self.params.on(p::AUTO_BOW));
        self.model.set_articulation(Articulation::from_param(self.param(p::ARTICULATION)));
        self.model.set_harmonic_mode(HarmonicMode::from_param(self.param(p::HARMONIC)));
        self.model.set_stroke_variation(self.param(p::STROKE_VARIATION));
        self.model.set_chord_roll_ms(self.param(p::CHORD_ROLL) * 1000.0);
        self.model.set_performance_params(
            self.param(p::LEGATO_TIME),
            self.param(p::VIBRATO_DELAY),
            self.param(p::ATTACK_SHARPNESS),
            self.param(p::HUMANIZE),
        );
        self.model.set_expression_range(self.param(p::EXPRESSION_MIN), self.param(p::EXPRESSION_MAX));
        self.model.set_transition_params(
            self.param(p::BOW_REVERSAL),
            self.param(p::SHIFT_FEATHERING),
            self.param(p::STRING_CROSSING_DIP),
            self.param(p::LEGATO_THRESHOLD),
        );
        self.expression_source = ExpressionSource::from_param(self.param(p::EXPRESSION_CC));
        self.control.set_smoothing_scale(tuning.smoothing_scale);
    }

    /// Immediately clears all sounding strings, body and stick-slip state.
    pub fn panic(&mut self) {
        self.model.panic();
        self.resampler.reset();
        self.dc.reset();
        self.finish.reset();
        self.finish_active = self.output_control.post_mix > 0.0;
        self.mute_lp = 0.0;
        let target = self.target_controls();
        self.control.snap(target);
        self.control_phase = 1.0;
        self.idle = true;
    }

    fn apply_param_side_effects(&mut self, index: usize, stored: f64) {
        match index {
            p::PIZZICATO => self.model.set_pizzicato(stored >= 0.5),
            p::RELEASE => self.model.set_release(stored),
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
                if self.model.set_quality(level) {
                    self.set_rates();
                    self.resampler.reset();
                    self.dc.reset();
                    self.mute_lp = 0.0;
                }
            }
            p::BODY_KNOCK if stored > 0.0 => self.model.trigger_body_knock(stored),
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
        let rate = profile.quality.level(QualityLevel::Balanced).solver_rate_hz;
        let model = ViolinModel::with_profile(rate, profile)?;
        Ok(Self::from_model(sample_rate, model))
    }

    /// `(key, held)` of each string for crate tests.
    #[cfg(test)]
    pub(crate) fn bowed_strings_for_test(&self) -> [(u8, bool); 4] {
        self.model.bowed_strings_for_test()
    }

    /// Number of body modes allowed by the active quality level.
    pub fn active_modal_count(&self) -> usize {
        self.model.active_modal_count()
    }

    /// Number of body modes awake after the most recent processed sample (tests).
    pub fn awake_modal_count(&self) -> usize {
        self.model.awake_modal_count()
    }

    /// Internal solver rate selected by the active quality level, Hz.
    pub fn solver_rate_hz(&self) -> f64 {
        self.model.solver_rate()
    }
}

impl Device for Violin {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        let mut out = [0.0f32; MAX_READOUTS];
        out[0] = self.control.controls_ref().expression.clamp(0.0, 2.0) as f32;
        Some(out)
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;
        self.model.prepare(self.model.solver_rate());
        self.dc = DcBlocker::new(sample_rate);
        let character = self.model.profile().character;
        self.finish.prepare(sample_rate, character);
        self.set_rates();
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.model.reset();
        let level = QualityLevel::from_param(self.param(p::QUALITY));
        if self.model.set_quality(level) {
            self.set_rates();
        }
        self.resampler.reset();
        self.dc.reset();
        self.finish.reset();
        self.controller_targets();
        let target = self.target_controls();
        self.control.snap(target);
        self.output_control.snap(
            self.param(p::PAN),
            self.param(p::VOLUME),
            self.param(p::MIC_BLEND),
            self.param(p::ROOM),
            self.param(p::FINISH),
            self.params.on(p::POST_ON),
        );
        self.finish_active = self.output_control.post_mix > 0.0;
        self.control_phase = 1.0;
        self.mute_lp = 0.0;
        self.idle = true;
        self.was_playing = false;
        self.model.set_release(self.param(p::RELEASE));
        self.model.set_pizzicato(self.params.on(p::PIZZICATO));
        self.sync_performance_params();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if let Some(stored) = self.params.set(index, value) {
            self.apply_param_side_effects(index, stored);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        // FTZ/DAZ on whichever audio thread runs this block; the register write happens only
        // when the thread is not already flushing subnormals.
        self.denormals.apply();
        // A transport stop is a panic boundary: clear sounding strings and stick-slip state
        // immediately rather than leaving a runaway voice ringing into the next transport run.
        if self.was_playing && !context.playing {
            self.panic();
        }
        self.was_playing = context.playing;

        let model_idle = self.model.is_idle();
        if model_idle && !self.idle {
            self.model.clear_idle();
            self.resampler.reset();
            self.dc.reset();
            self.mute_lp = 0.0;
            self.idle = true;
        } else if !model_idle {
            self.idle = false;
        }

        let target = self.target_controls();
        let pan_target = self.param(p::PAN);
        let volume_target = self.param(p::VOLUME);
        let mic_target = self.param(p::MIC_BLEND);
        let room_target = self.param(p::ROOM);
        let finish_target = self.param(p::FINISH);
        let post_on = self.params.on(p::POST_ON);
        let trim = self.model.profile().body.output_trim;
        let control_step = CONTROL_RATE_HZ / self.sample_rate.max(1.0);
        let frames = buffer.len() / 2;
        for frame in 0..frames {
            self.control_phase += control_step;
            while self.control_phase >= 1.0 {
                self.control_phase -= 1.0;
                self.control.tick(&target);
                self.output_control.tick(pan_target, volume_target, mic_target, room_target, finish_target, post_on);
            }
            let controls = self.control.controls_ref();
            let raw = if self.idle {
                0.0
            } else {
                let model = &mut self.model;
                let resampler = &mut self.resampler;
                resampler.next(|| model.process_sample(controls))
            };
            let filtered = self.dc.process(raw);
            self.mute_lp += self.mute_lp_alpha * (filtered - self.mute_lp);
            let mute = controls.mute.clamp(0.0, 1.0);
            let voiced = filtered + mute * (self.mute_lp - filtered);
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
                    self.model.note_off(key);
                } else {
                    self.model.note_on(key, velocity);
                }
            }
            NoteEvent::Off { key, .. } if key <= 127 => self.model.note_off(key),
            NoteEvent::Controller { number, value } if value.is_finite() => {
                let value = f64::from(value.clamp(0.0, 1.0));
                match number {
                    controller::MODULATION => self.mod_wheel_target = value,
                    11 => self.expression_target = value,
                    64 => {}
                    74 => self.cc74_target = value,
                    120 => self.panic(),
                    123 => self.model.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.pitch_bend_target = f64::from(value.clamp(-1.0, 1.0));
            }
            NoteEvent::Pressure(value) if value.is_finite() => {
                self.pressure_target = f64::from(value.clamp(0.0, 1.0));
            }
            NoteEvent::AllNotesOff => self.model.all_notes_off(),
            _ => {}
        }
    }

    fn note_instances(&mut self) -> Option<&mut dyn NoteInstanceDevice> {
        Some(self)
    }
}

impl NoteInstanceDevice for Violin {
    fn event(&mut self, id: NoteInstanceId, event: NoteInstanceEvent) -> Result<(), NoteInstanceDispatchError> {
        let event = event.validated().ok_or(NoteInstanceDispatchError::InvalidEvent)?;
        match event {
            NoteInstanceEvent::On { key, velocity, expression } => {
                self.model.note_on_instance(id, key, velocity, expression)
            }
            NoteInstanceEvent::Off { .. } => self.model.note_off_instance(id),
            NoteInstanceEvent::Expression { kind, value } => self.model.expression_instance(id, kind, value),
            NoteInstanceEvent::Choke { .. } => {
                let result = self.model.choke_instance(id);
                match result {
                    Ok(sounded) => {
                        if sounded {
                            if self.model.is_idle() {
                                self.resampler.reset();
                                self.dc.reset();
                                self.mute_lp = 0.0;
                            }
                            self.finish.reset();
                        }
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }
        }
    }

    fn drain_finished(&mut self, output: &mut [Option<NoteInstanceId>]) -> usize {
        self.model.drain_finished(output)
    }
}
