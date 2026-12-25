// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental adapter for the vendored FFT-based bowed-string synth.
//!
//! It wraps the `synth` library in `third_party/viola-ex-machina-synth` (Viola Ex Machina by
//! Peter Eastman, LGPL-2.1-or-later) for the Violin, Viola, Cello and Double Bass devices,
//! which currently use this engine directly.
//!
//! The upstream engine is not audio-thread safe: its `Director` polls an `mpsc` channel,
//! allocates and resizes buffers in `generate`, and seeds its random stream from the OS.

use std::fmt;
use std::sync::mpsc;

const SYNTH_SAMPLE_RATE_HZ: f64 = 48_000.0;
const MIN_SAMPLE_RATE_HZ: f64 = 8_000.0;
const MAX_SAMPLE_RATE_HZ: f64 = 384_000.0;
const MAX_INSTRUMENTS: usize = 8;

/// Instrument profile synthesized by the FFT engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FftInstrument {
    Violin,
    Viola,
    Cello,
    Bass,
}

impl FftInstrument {
    fn upstream(self) -> synth::InstrumentType {
        match self {
            Self::Violin => synth::InstrumentType::Violin,
            Self::Viola => synth::InstrumentType::Viola,
            Self::Cello => synth::InstrumentType::Cello,
            Self::Bass => synth::InstrumentType::Bass,
        }
    }
}

/// Playing articulation understood by the FFT engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FftArticulation {
    Arco,
    Marcato,
    Glissando,
    Spiccato,
    Pizzicato,
    ColLegno,
    Tremolo,
}

impl FftArticulation {
    fn upstream(self) -> synth::Articulation {
        match self {
            Self::Arco => synth::Articulation::Arco,
            Self::Marcato => synth::Articulation::Marcato,
            Self::Glissando => synth::Articulation::Glissando,
            Self::Spiccato => synth::Articulation::Spiccato,
            Self::Pizzicato => synth::Articulation::Pizzicato,
            Self::ColLegno => synth::Articulation::ColLegno,
            Self::Tremolo => synth::Articulation::Tremolo,
        }
    }
}

/// Why an [`FftStringsEngine`] could not be created or reconfigured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FftEngineError {
    UnsupportedSampleRate(f64),
    InvalidInstrumentCount(usize),
}

impl fmt::Display for FftEngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSampleRate(rate) => write!(formatter, "unsupported sample rate {rate}"),
            Self::InvalidInstrumentCount(count) => write!(formatter, "unsupported instrument count {count}"),
        }
    }
}

impl std::error::Error for FftEngineError {}

/// Stereo bowed-string synthesizer backed by the vendored FFT `synth` crate.
///
/// Messages are queued to the upstream director through an `mpsc` channel and processed at its
/// next 100-sample event boundary. That mirrors the upstream plug-in wrapper; it is acceptable
/// for offline comparison but must be replaced before audio-thread use.
pub struct FftStringsEngine {
    director: synth::director::Director,
    sender: mpsc::Sender<synth::director::Message>,
    instrument: FftInstrument,
    instrument_count: usize,
    sample_rate: f64,
    needs_resample: bool,
    reset_requested: bool,
    resample_left: synth::resampler::Resampler,
    resample_right: synth::resampler::Resampler,
}

impl FftStringsEngine {
    /// Creates a single-instrument engine for `instrument` at `sample_rate` Hz.
    pub fn new(instrument: FftInstrument, sample_rate: f64) -> Result<Self, FftEngineError> {
        Self::new_with_instruments(instrument, 1, sample_rate)
    }

    /// Creates an ensemble of `instrument_count` identical instruments (1..=8).
    pub fn new_with_instruments(
        instrument: FftInstrument,
        instrument_count: usize,
        sample_rate: f64,
    ) -> Result<Self, FftEngineError> {
        if !sample_rate.is_finite() || !(MIN_SAMPLE_RATE_HZ..=MAX_SAMPLE_RATE_HZ).contains(&sample_rate) {
            return Err(FftEngineError::UnsupportedSampleRate(sample_rate));
        }
        if !(1..=MAX_INSTRUMENTS).contains(&instrument_count) {
            return Err(FftEngineError::InvalidInstrumentCount(instrument_count));
        }
        Ok(Self::assemble(instrument, instrument_count, sample_rate))
    }

    /// Creates a single-instrument engine at the native 48 kHz synth rate.
    pub fn new_at_default_rate(instrument: FftInstrument) -> Self {
        Self::assemble(instrument, 1, SYNTH_SAMPLE_RATE_HZ)
    }

    fn assemble(instrument: FftInstrument, instrument_count: usize, sample_rate: f64) -> Self {
        let (sender, receiver) = mpsc::channel();
        let director = synth::director::Director::new(instrument.upstream(), instrument_count, receiver);
        let mut engine = Self {
            director,
            sender,
            instrument,
            instrument_count,
            sample_rate,
            needs_resample: (sample_rate - SYNTH_SAMPLE_RATE_HZ).abs() > 1e-6,
            reset_requested: false,
            resample_left: synth::resampler::Resampler::new(sample_rate as f32),
            resample_right: synth::resampler::Resampler::new(sample_rate as f32),
        };
        // Match the upstream plug-in's default parameter values.
        engine.set_articulation(FftArticulation::Arco);
        engine.set_dynamics(1.0);
        engine.set_vibrato(0.4);
        engine.set_bow_position(0.5);
        engine.set_bow_noise(0.5);
        engine.set_release_rate(0.5);
        engine.set_stereo_width(0.7);
        engine.set_time_spread_ms(50.0);
        engine.set_harmonics(false);
        engine.set_mute(false);
        engine.set_polyphonic(false);
        engine
    }

    /// Host sample rate in hertz.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    fn send(&mut self, message: synth::director::Message) {
        if self.reset_requested {
            let _ = self.sender.send(synth::director::Message::Reinitialize {
                instrument_type: self.instrument.upstream(),
                instrument_count: self.instrument_count,
            });
            self.reset_requested = false;
        }
        let _ = self.sender.send(message);
    }

    /// Starts a note with a MIDI key and 0..1 velocity.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        let velocity = unit(velocity, 0.0);
        self.send(synth::director::Message::NoteOn { note_index: i32::from(key), velocity });
    }

    /// Releases a note by MIDI key.
    pub fn note_off(&mut self, key: u8) {
        self.send(synth::director::Message::NoteOff { note_index: i32::from(key) });
    }

    /// Releases every sounding note.
    pub fn all_notes_off(&mut self) {
        self.send(synth::director::Message::AllNotesOff);
    }

    /// Chokes the engine; upstream has only an all-notes-off choke path.
    pub fn choke(&mut self) {
        self.all_notes_off();
    }

    /// Selects the articulation for following notes and transitions.
    pub fn set_articulation(&mut self, articulation: FftArticulation) {
        self.send(synth::director::Message::SetArticulation { articulation: articulation.upstream() });
    }

    /// Sets the bow-energy dynamics, 0..1.
    pub fn set_dynamics(&mut self, dynamics: f32) {
        self.send(synth::director::Message::SetVolume { volume: unit(dynamics, 1.0) });
    }

    /// Sets vibrato amount, 0..1.
    pub fn set_vibrato(&mut self, vibrato: f32) {
        self.send(synth::director::Message::SetVibrato { vibrato: unit(vibrato, 0.4) });
    }

    /// Sets bow position, 0 (fingerboard) to 1 (bridge), 0.5 centred.
    pub fn set_bow_position(&mut self, position: f32) {
        self.send(synth::director::Message::SetBowPosition { bow_position: unit(position, 0.5) });
    }

    /// Sets bow-noise amount, 0..1.
    pub fn set_bow_noise(&mut self, noise: f32) {
        self.send(synth::director::Message::SetBowNoise { bow_noise: unit(noise, 0.5) });
    }

    /// Sets the release rate, 0..1.
    pub fn set_release_rate(&mut self, release: f32) {
        self.send(synth::director::Message::SetReleaseRate { release: unit(release, 0.5) });
    }

    /// Sets stereo width, 0..1.
    pub fn set_stereo_width(&mut self, width: f32) {
        self.send(synth::director::Message::SetStereoWidth { width: unit(width, 0.7) });
    }

    /// Sets the ensemble time spread in milliseconds, 0..=100.
    pub fn set_time_spread_ms(&mut self, milliseconds: f32) {
        let milliseconds = if milliseconds.is_finite() { milliseconds.clamp(0.0, 100.0) } else { 50.0 };
        let max_delay = i64::from((milliseconds * SYNTH_SAMPLE_RATE_HZ as f32 / 1000.0).round() as u32);
        self.send(synth::director::Message::SetMaxInstrumentDelay { max_delay });
    }

    /// Enables or disables harmonic timbre.
    pub fn set_harmonics(&mut self, harmonics: bool) {
        self.send(synth::director::Message::SetHarmonics { harmonics });
    }

    /// Enables or disables con-sordino muting.
    pub fn set_mute(&mut self, mute: bool) {
        self.send(synth::director::Message::SetMute { mute });
    }

    /// Enables or disables polyphonic divisions.
    pub fn set_polyphonic(&mut self, polyphonic: bool) {
        self.send(synth::director::Message::SetPolyphonic { polyphonic });
    }

    /// Sets pitch bend in semitones.
    pub fn set_pitch_bend_semitones(&mut self, semitones: f32) {
        let semitones = if semitones.is_finite() { semitones.clamp(-24.0, 24.0) } else { 0.0 };
        self.send(synth::director::Message::SetPitchBend { semitones });
    }

    /// Queues an instrument rebuild and clears the resampler state before the next event or sample.
    ///
    /// The upstream rebuild allocates when the queued reinitialize message is flushed by the next
    /// event or sample, so this call itself allocates nothing; the spike engine is still not
    /// suitable for an audio thread until the upstream allocation is removed.
    pub fn reset(&mut self) {
        self.reset_requested = true;
        self.resample_left = synth::resampler::Resampler::new(self.sample_rate as f32);
        self.resample_right = synth::resampler::Resampler::new(self.sample_rate as f32);
    }

    /// Produces the next host-rate stereo frame.
    pub fn next_host_sample(&mut self) -> (f32, f32) {
        if self.reset_requested {
            let _ = self.sender.send(synth::director::Message::Reinitialize {
                instrument_type: self.instrument.upstream(),
                instrument_count: self.instrument_count,
            });
            self.reset_requested = false;
        }
        let (left, right) = if self.needs_resample {
            while !self.resample_left.has_output() {
                let (left, right) = self.director.generate();
                self.resample_left.add_input(left);
                self.resample_right.add_input(right);
            }
            (self.resample_left.get_output(), self.resample_right.get_output())
        } else {
            self.director.generate()
        };
        (finite(left), finite(right))
    }

    /// Fills `output` with interleaved stereo host-rate frames (`[left, right, ...]`).
    pub fn process_block(&mut self, output: &mut [f32]) {
        for frame in output.chunks_mut(2) {
            match frame {
                [left, right] => {
                    let (next_left, next_right) = self.next_host_sample();
                    *left = next_left;
                    *right = next_right;
                }
                [sample] => *sample = 0.0,
                _ => {}
            }
        }
    }
}

fn unit(value: f32, default: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { default }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
