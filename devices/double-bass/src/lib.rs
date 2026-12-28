// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Double Bass: a bowed-string instrument using the Spectral FFT engine (`docs/spec/double-bass.md`).

mod panel;
pub mod params;

#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod tests;

use strings_core::articulation::control::{CONTROL_RATE_HZ, OutputControl};
use strings_core::articulation::performance::{Articulation, ExpressionSource, HarmonicMode};
use strings_core::finish::FinishStage;
use strings_core::profile::CharacterProfile;
use strings_fft::{FftArticulation, FftInstrument, FftStringsEngine};
use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, NoteEvent, NoteInstanceEvent, ParamBank,
    ProcessContext, Role, check_sample_rate, controller,
};

use crate::params::{COUNT, PARAMS, p};

pub use crate::panel::layout;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("double-bass", "Double Bass", Role::Instrument, &PARAMS);

/// Mapped controls sent to the spectral engine only when they change.
#[derive(Clone, Copy, PartialEq)]
struct SpectralControls {
    articulation: FftArticulation,
    dynamics: f32,
    vibrato_cents: f32,
    bow_position: f32,
    bow_noise: f32,
    release_rate: f32,
    harmonics: bool,
    mute: bool,
    pitch_bend: f32,
}

/// The device wrapper: parameters, Spectral engine, host bindings, finish stage and output controls.
pub struct DoubleBass {
    params: ParamBank<COUNT>,
    sample_rate: f64,
    spectral: FftStringsEngine,
    spectral_controls: Option<SpectralControls>,
    spectral_control_phase: f64,
    output_control: OutputControl,
    finish: FinishStage,
    denormals: suhina_ipc::denormals::Flush,
    finish_active: bool,
    was_playing: bool,
    // Raw controller targets (updated by MIDI events, read at control ticks).
    mod_wheel_target: f64,
    pressure_target: f64,
    expression_target: f64,
    pitch_bend_target: f64,
}

impl DoubleBass {
    fn with_spectral(sample_rate: f64, spectral: FftStringsEngine) -> Self {
        let mut device = Self {
            params: ParamBank::new(&PARAMS),
            sample_rate,
            spectral,
            spectral_controls: None,
            spectral_control_phase: 1.0,
            output_control: OutputControl::new(),
            finish: FinishStage::new(sample_rate, CharacterProfile::default()),
            denormals: suhina_ipc::denormals::Flush::detect(),
            finish_active: false,
            was_playing: false,
            mod_wheel_target: 0.0,
            pressure_target: 0.0,
            expression_target: 1.0,
            pitch_bend_target: 0.0,
        };
        device.reset_device();
        device
    }

    fn build(sample_rate: f64) -> Result<Self, DeviceError> {
        let spectral = FftStringsEngine::new(FftInstrument::Bass, sample_rate)
            .map_err(|_| DeviceError::InvalidSampleRate(sample_rate))?;
        Ok(Self::with_spectral(sample_rate, spectral))
    }

    fn param(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn expression(&self) -> f64 {
        match ExpressionSource::from_param(self.param(p::EXPRESSION_CC)) {
            ExpressionSource::Cc11 => self.expression_target,
            ExpressionSource::Cc1 => self.mod_wheel_target,
            ExpressionSource::Aftertouch => self.pressure_target,
        }
    }

    fn spectral_controls_now(&self) -> SpectralControls {
        let articulation = if self.params.on(p::PIZZICATO) {
            FftArticulation::Pizzicato
        } else if self.param(p::ARTICULATION).round() == p::RECORDED {
            FftArticulation::Recorded
        } else if self.param(p::ARTICULATION).round() == p::SHORT_BOW {
            FftArticulation::ShortBow
        } else {
            match Articulation::from_param(self.param(p::ARTICULATION)) {
                Articulation::Auto | Articulation::Detache | Articulation::Retake => FftArticulation::Arco,
                Articulation::Martele => FftArticulation::Marcato,
                Articulation::Spiccato => FftArticulation::Spiccato,
                Articulation::Tremolo => FftArticulation::Tremolo,
            }
        };
        SpectralControls {
            articulation,
            dynamics: self.expression().clamp(0.0, 1.0) as f32,
            vibrato_cents: (self.param(p::VIBRATO_DEPTH) + self.mod_wheel_target * 50.0).clamp(0.0, 130.0) as f32,
            bow_position: ((self.param(p::BRIDGE_DISTANCE) - 8.0) / 62.0).clamp(0.0, 1.0) as f32,
            bow_noise: self.param(p::BOW_NOISE).clamp(0.0, 1.0) as f32,
            release_rate: (1.0 - ((self.param(p::RELEASE) - 0.02) / 0.21).clamp(0.0, 1.0)) as f32,
            harmonics: HarmonicMode::from_param(self.param(p::HARMONIC)) != HarmonicMode::Off,
            mute: self.params.on(p::MUTE),
            pitch_bend: (self.pitch_bend_target * 2.0) as f32,
        }
    }

    fn sync_spectral_controls(&mut self) {
        let snapshot = self.spectral_controls_now();
        if self.spectral_controls == Some(snapshot) {
            return;
        }
        self.spectral.set_articulation(snapshot.articulation);
        self.spectral.set_dynamics(snapshot.dynamics);
        self.spectral.set_vibrato_cents(snapshot.vibrato_cents);
        self.spectral.set_bow_position(snapshot.bow_position);
        self.spectral.set_bow_noise(snapshot.bow_noise);
        self.spectral.set_release_rate(snapshot.release_rate);
        self.spectral.set_harmonics(snapshot.harmonics);
        self.spectral.set_mute(snapshot.mute);
        self.spectral.set_pitch_bend_semitones(snapshot.pitch_bend);
        self.spectral_controls = Some(snapshot);
    }

    fn advance_spectral_control_ticks(&mut self) -> u32 {
        self.spectral_control_phase += CONTROL_RATE_HZ / self.sample_rate.max(1.0);
        let mut ticks = 0u32;
        while self.spectral_control_phase >= 1.0 {
            self.spectral_control_phase -= 1.0;
            ticks = ticks.saturating_add(1);
        }
        ticks
    }

    fn controller_targets(&mut self) {
        self.mod_wheel_target = 0.0;
        self.pressure_target = 0.0;
        self.expression_target = 1.0;
        self.pitch_bend_target = 0.0;
    }

    fn reset_device(&mut self) {
        self.controller_targets();
        self.spectral.reset();
        self.spectral_controls = None;
        self.spectral_control_phase = 1.0;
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
    }

    /// Immediately clears all sounding strings and body state.
    pub fn panic(&mut self) {
        self.spectral.reset();
        self.spectral_controls = None;
        self.spectral_control_phase = 1.0;
        self.finish.reset();
        self.finish_active = self.output_control.post_mix > 0.0;
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        self.sync_spectral_controls();
        self.spectral.note_on(key, velocity);
    }

    fn note_off(&mut self, key: u8) {
        self.sync_spectral_controls();
        self.spectral.note_off(key);
    }

    fn all_notes_off(&mut self) {
        self.sync_spectral_controls();
        self.spectral.all_notes_off();
    }

    fn sync_transport(&mut self, context: &ProcessContext) {
        // A transport stop is a panic boundary: clear sounding strings immediately.
        if self.was_playing && !context.playing {
            self.panic();
        }
        self.was_playing = context.playing;
    }
}

impl Default for DoubleBass {
    fn default() -> Self {
        Self::new()
    }
}

impl DoubleBass {
    /// A new Double Bass at the default sample rate.
    pub fn new() -> Self {
        match Self::build(DEFAULT_SAMPLE_RATE) {
            Ok(device) => device,
            Err(_) => {
                Self::with_spectral(DEFAULT_SAMPLE_RATE, FftStringsEngine::new_at_default_rate(FftInstrument::Bass))
            }
        }
    }

    /// A new Double Bass made for `sample_rate`.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        Self::build(sample_rate)
    }
}

impl Device for DoubleBass {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        let mut out = [0.0f32; MAX_READOUTS];
        out[0] = self.expression().clamp(0.0, 1.0) as f32;
        Some(out)
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        let spectral = FftStringsEngine::new(FftInstrument::Bass, sample_rate)
            .map_err(|_| DeviceError::InvalidSampleRate(sample_rate))?;
        self.sample_rate = sample_rate;
        self.spectral = spectral;
        self.finish.prepare(sample_rate, CharacterProfile::default());
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.reset_device();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let _ = self.params.set(index, value);
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn set_context(&mut self, context: &ProcessContext) {
        self.sync_transport(context);
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        self.sync_transport(context);
        self.denormals.apply();
        self.sync_spectral_controls();
        let pan_target = self.param(p::PAN);
        let volume_target = self.param(p::VOLUME);
        let mic_target = self.param(p::MIC_BLEND);
        let room_target = self.param(p::ROOM);
        let finish_target = self.param(p::FINISH);
        let post_on = self.params.on(p::POST_ON);
        let frames = buffer.len() / 2;
        for frame in 0..frames {
            let ticks = self.advance_spectral_control_ticks();
            let (left, right) = self.spectral.next_host_sample();
            let (raw_left, raw_right) = (f64::from(left), f64::from(right));
            for _ in 0..ticks {
                self.output_control.tick(pan_target, volume_target, mic_target, room_target, finish_target, post_on);
            }
            let (voiced_l, voiced_r) = if self.output_control.post_mix > 0.0 {
                if !self.finish_active {
                    self.finish.reset();
                    self.finish_active = true;
                }
                let output = self.output_control;
                self.finish.process(raw_left, raw_right, output.mic_blend, output.room, output.finish, output.post_mix)
            } else {
                if self.finish_active {
                    self.finish.reset();
                    self.finish_active = false;
                }
                (raw_left, raw_right)
            };
            let gain = self.output_control.gain;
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
            NoteEvent::Instance { event, .. } => {
                if let Some(event) = event.validated() {
                    match event {
                        NoteInstanceEvent::On { key, velocity, .. } => {
                            if velocity.is_finite() {
                                if velocity <= 0.0 {
                                    self.note_off(key);
                                } else {
                                    self.note_on(key, velocity);
                                }
                            }
                        }
                        NoteInstanceEvent::Off { key, .. } | NoteInstanceEvent::Choke { key, .. } => self.note_off(key),
                        NoteInstanceEvent::Expression { .. } => {}
                    }
                }
            }
            NoteEvent::On { key, velocity } if velocity.is_finite() => {
                if velocity <= 0.0 {
                    self.note_off(key);
                } else {
                    self.note_on(key, velocity);
                }
            }
            NoteEvent::Off { key, .. } => self.note_off(key),
            NoteEvent::Controller { number, value } if value.is_finite() => {
                let value = f64::from(value.clamp(0.0, 1.0));
                match number {
                    controller::MODULATION => self.mod_wheel_target = value,
                    11 => self.expression_target = value,
                    120 => self.panic(),
                    123 => self.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.pitch_bend_target = f64::from(value.clamp(-1.0, 1.0));
            }
            NoteEvent::Pressure(value) if value.is_finite() => {
                self.pressure_target = f64::from(value.clamp(0.0, 1.0));
            }
            NoteEvent::AllNotesOff => self.all_notes_off(),
            _ => {}
        }
    }
}
