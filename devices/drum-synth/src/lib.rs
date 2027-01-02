// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum Synth: a one-shot synthesized drum voice with six voices (`docs/spec/drum-synth.md`).
//!
//! One instance is one drum: a new note restarts the voice, its velocity scales the hit, and it
//! decays to silence on its own. The Voice choice picks Kick, Snare, Hi-hat, Clap, Tom or
//! Cymbal; every voice keeps its own settings. The Hi-hat's Choke Group joins other Drum Synth
//! hi-hats in the same device group or drum kit.

mod panel;
pub mod params;
mod voice;

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, NoteEvent, ParamBank, ProcessContext, Role, check_sample_rate,
};
use suhina_dsp::Smoother;
use suhina_dsp::gain::db_to_gain_or_silence;

use crate::params::{COUNT, param as p};
use crate::voice::{Voice, VoiceKind};

pub use crate::panel::layout;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("drum-synth", "Drum Synth", Role::Instrument, &params::PARAMS);

/// Volume ramps over this many seconds so a fader move does not click.
const VOLUME_RAMP_SECONDS: f64 = 0.005;
/// An all-notes-off (a choke or stopping the transport) fades the voice out over this long.
const CHOKE_FADE_SECONDS: f64 = 0.002;

/// The linear output gain for a Volume value in decibels; the bottom is silence.
fn volume_gain(db: f64) -> f64 {
    f64::from(db_to_gain_or_silence(db as f32))
}

pub struct DrumSynth {
    sample_rate: f64,
    params: ParamBank<COUNT>,
    /// The sounding voice, if one has been triggered since the last reset.
    voice: Option<Voice>,
    volume: Smoother,
    /// Fade-out gain and remaining frames after an all-notes-off.
    kill_level: f32,
    kill_step: f32,
    kill_remaining: u32,
}

impl Default for DrumSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumSynth {
    /// A device at the default sample rate (for tests and tools).
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// A new device for `sample_rate`; fails when the rate is outside what a device supports.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    fn at(sample_rate: f64) -> Self {
        let params = ParamBank::new(&params::PARAMS);
        let volume = Smoother::new(
            volume_gain(params.get(p::VOLUME)) as f32,
            Smoother::ramp_frames(VOLUME_RAMP_SECONDS, sample_rate),
        );
        Self { sample_rate, params, voice: None, volume, kill_level: 1.0, kill_step: 0.0, kill_remaining: 0 }
    }

    /// The chosen voice, from the Voice parameter.
    pub(crate) fn voice_kind(&self) -> Option<VoiceKind> {
        let index = self.params.get(p::VOICE).round().max(0.0) as usize;
        VoiceKind::from_index(index)
    }

    fn trigger(&mut self, kind: VoiceKind, velocity: f64) {
        self.kill_level = 1.0;
        self.kill_step = 0.0;
        self.kill_remaining = 0;
        self.voice = Some(Voice::trigger(kind, &self.params, self.sample_rate, velocity));
    }

    /// Fades the sounding voice out: a choke or an all-notes-off.
    fn choke_all(&mut self) {
        if self.voice.is_none() || self.kill_remaining > 0 || self.kill_level <= 0.0 {
            return;
        }
        let frames = Smoother::ramp_frames(CHOKE_FADE_SECONDS, self.sample_rate);
        self.kill_remaining = frames;
        self.kill_step = self.kill_level / frames as f32;
    }
}

impl Device for DrumSynth {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let rate = check_sample_rate(sample_rate)?;
        self.sample_rate = rate;
        self.volume.set_ramp(Smoother::ramp_frames(VOLUME_RAMP_SECONDS, rate));
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.voice = None;
        self.kill_level = 1.0;
        self.kill_step = 0.0;
        self.kill_remaining = 0;
        self.volume.reset(volume_gain(self.params.get(p::VOLUME)) as f32);
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let previous_voice = (index == p::VOICE).then(|| self.voice_kind());
        let Some(value) = self.params.set(index, value) else {
            return;
        };
        if index == p::VOICE && previous_voice.and_then(|old| old) != self.voice_kind() {
            // Changing the voice stops a hit of the old one; the next note plays the new voice.
            self.voice = None;
        }
        if index == p::VOLUME {
            self.volume.set_target(volume_gain(value) as f32);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        if let Some(voice) = self.voice.as_mut() {
            voice.configure(&self.params, self.sample_rate);
        }
        for frame in buffer.as_chunks_mut::<2>().0 {
            let (sample, finished) = match self.voice.as_mut() {
                Some(voice) => {
                    let sample = voice.next(&self.params, self.sample_rate);
                    (sample, !voice.is_active())
                }
                None => (0.0, false),
            };
            if finished {
                self.voice = None;
            }
            if self.voice.is_some() && self.kill_remaining > 0 {
                self.kill_remaining -= 1;
                if self.kill_remaining == 0 {
                    self.kill_level = 0.0;
                    self.voice = None;
                } else {
                    self.kill_level -= self.kill_step;
                }
            } else if self.voice.is_some() && self.kill_level <= 0.0 {
                self.voice = None;
            }
            let volume = f64::from(self.volume.next_value());
            let out = if self.voice.is_some() { sample * f64::from(self.kill_level.max(0.0)) * volume } else { 0.0 };
            let out = if out.is_finite() { out as f32 } else { 0.0 };
            frame[0] = out;
            frame[1] = out;
        }
    }

    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::On { key, velocity } if key <= 127 && velocity.is_finite() && velocity > 0.0 => {
                if let Some(kind) = self.voice_kind() {
                    self.trigger(kind, f64::from(velocity.clamp(0.0, 1.0)));
                }
            }
            NoteEvent::AllNotesOff => self.choke_all(),
            NoteEvent::Controller { number, value } if value.is_finite() && (number == 120 || number == 123) => {
                self.choke_all();
            }
            _ => {}
        }
    }

    fn choke_group(&self) -> u8 {
        if self.voice_kind() == Some(VoiceKind::HiHat) {
            self.params.get(p::HIHAT_CHOKE).round().clamp(0.0, 4.0) as u8
        } else {
            0
        }
    }
}
