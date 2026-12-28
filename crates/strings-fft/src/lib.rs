// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Adapter for the vendored FFT-based bowed-string synth.
//!
//! It wraps the `synth` library in `third_party/viola-ex-machina-synth` (Viola Ex Machina by
//! Peter Eastman, LGPL-2.1-or-later) for the Violin, Viola, Cello and Double Bass devices,
//! which currently use this engine directly.
//!
//! All buffers and FFT plans are allocated or prepared in [`FftStringsEngine::new`]. Runtime
//! calls and [`FftStringsEngine::next_host_sample`] are bounded, allocation-free, deterministic
//! and always allow simple four-voice polyphony.

use std::fmt;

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
    /// The four distinct bowed strokes offered by the Spectral device panels.
    pub const STROKES: &'static [&'static str] = &["Arco", "Martele", "Spiccato", "Tremolo"];

    /// Decode the compact stroke menu. Pizzicato overrides the stroke for new notes.
    pub fn from_controls(stroke: f64, pizzicato: bool) -> Self {
        if pizzicato {
            return Self::Pizzicato;
        }
        let stroke = if stroke.is_finite() { stroke.round() as i32 } else { 0 };
        match stroke {
            1 => Self::Marcato,
            2 => Self::Spiccato,
            3 => Self::Tremolo,
            _ => Self::Arco,
        }
    }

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

/// A complete snapshot of the controls the Spectral engine consumes.
#[derive(Clone, Copy, PartialEq)]
pub struct SpectralControls {
    pub articulation: FftArticulation,
    pub dynamics: f32,
    pub vibrato_cents: f32,
    pub bow_position: f32,
    pub bow_noise: f32,
    pub release_rate: f32,
    pub harmonics: bool,
    pub mute: bool,
    pub pitch_bend: f32,
}

impl SpectralControls {
    /// Apply a complete snapshot after reset, then send only changed fields.
    /// Even a same-value setter can advance a held note's tremolo between ticks.
    pub fn apply_changes(self, engine: &mut FftStringsEngine, previous: Option<Self>) {
        if previous.is_none_or(|old| old.articulation != self.articulation) {
            engine.set_articulation(self.articulation);
        }
        if previous.is_none_or(|old| old.dynamics != self.dynamics) {
            engine.set_dynamics(self.dynamics);
        }
        if previous.is_none_or(|old| old.vibrato_cents != self.vibrato_cents) {
            engine.set_vibrato_cents(self.vibrato_cents);
        }
        if previous.is_none_or(|old| old.bow_position != self.bow_position) {
            engine.set_bow_position(self.bow_position);
        }
        if previous.is_none_or(|old| old.bow_noise != self.bow_noise) {
            engine.set_bow_noise(self.bow_noise);
        }
        if previous.is_none_or(|old| old.release_rate != self.release_rate) {
            engine.set_release_rate(self.release_rate);
        }
        if previous.is_none_or(|old| old.harmonics != self.harmonics) {
            engine.set_harmonics(self.harmonics);
        }
        if previous.is_none_or(|old| old.mute != self.mute) {
            engine.set_mute(self.mute);
        }
        if previous.is_none_or(|old| old.pitch_bend != self.pitch_bend) {
            engine.set_pitch_bend_semitones(self.pitch_bend);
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
/// The engine is prepared off the audio thread, has always-on four-voice polyphony, and keeps
/// its processing deterministic and free of allocation, locks and logging on the audio path.
pub struct FftStringsEngine {
    director: synth::director::Director,
    sample_rate: f64,
    needs_resample: bool,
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
        let director = synth::director::Director::new(instrument.upstream(), instrument_count);
        let mut engine = Self {
            director,
            sample_rate,
            needs_resample: (sample_rate - SYNTH_SAMPLE_RATE_HZ).abs() > 1e-6,
            resample_left: synth::resampler::Resampler::new(sample_rate as f32),
            resample_right: synth::resampler::Resampler::new(sample_rate as f32),
        };
        // Match the upstream plug-in's default parameter values.
        engine.set_articulation(FftArticulation::Arco);
        engine.set_dynamics(1.0);
        engine.director.set_vibrato(0.4);
        engine.set_bow_position(0.5);
        engine.set_bow_noise(0.5);
        engine.set_release_rate(0.5);
        engine.set_stereo_width(0.7);
        engine.set_time_spread_ms(50.0);
        engine.set_harmonics(false);
        engine.set_mute(false);
        engine.set_polyphonic(true);
        engine
    }

    /// Host sample rate in hertz.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Starts a note with a MIDI key and 0..1 velocity.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        let velocity = unit(velocity, 0.0);
        self.director.note_on(i32::from(key), velocity);
    }

    /// Releases a note by MIDI key.
    pub fn note_off(&mut self, key: u8) {
        self.director.note_off(i32::from(key));
    }

    /// Releases every sounding note.
    pub fn all_notes_off(&mut self) {
        self.director.all_notes_off();
    }

    /// Immediately silences every sounding note and tail.
    pub fn choke(&mut self) {
        self.reset();
    }

    /// Selects the articulation for following notes and transitions.
    pub fn set_articulation(&mut self, articulation: FftArticulation) {
        self.director.set_articulation(articulation.upstream());
    }

    /// Sets the bow-energy dynamics, 0..1.
    pub fn set_dynamics(&mut self, dynamics: f32) {
        self.director.set_volume(unit(dynamics, 1.0));
    }

    /// Sets peak vibrato depth in cents (0..=130), calibrated to the engine's symmetric
    /// frequency deviation around the note's pitch.
    pub fn set_vibrato_cents(&mut self, cents: f32) {
        let cents = if cents.is_finite() { cents.clamp(0.0, 130.0) } else { 0.0 };
        let ratio = 2.0f32.powf(cents / 1200.0) - 1.0;
        self.director.set_vibrato(ratio / 0.01);
    }

    /// Sets bow position, 0 (near the bridge, sul ponticello) to 1 (near the fingerboard, sul
    /// tasto), 0.5 centered.
    pub fn set_bow_position(&mut self, position: f32) {
        self.director.set_bow_position(unit(position, 0.5));
    }

    /// Sets bow-noise amount, 0..1.
    pub fn set_bow_noise(&mut self, noise: f32) {
        self.director.set_bow_noise(unit(noise, 0.5));
    }

    /// Sets the release rate, 0..1.
    pub fn set_release_rate(&mut self, release: f32) {
        self.director.set_release_rate(unit(release, 0.5));
    }

    /// Sets stereo width, 0..1.
    pub fn set_stereo_width(&mut self, width: f32) {
        self.director.set_stereo_width(unit(width, 0.7));
    }

    /// Sets the ensemble time spread in milliseconds, 0..=100.
    pub fn set_time_spread_ms(&mut self, milliseconds: f32) {
        let milliseconds = if milliseconds.is_finite() { milliseconds.clamp(0.0, 100.0) } else { 50.0 };
        let max_delay = i64::from((milliseconds * SYNTH_SAMPLE_RATE_HZ as f32 / 1000.0).round() as u32);
        self.director.set_max_instrument_delay(max_delay);
    }

    /// Enables or disables harmonic timbre.
    pub fn set_harmonics(&mut self, harmonics: bool) {
        self.director.set_harmonics(harmonics);
    }

    /// Enables or disables con-sordino muting.
    pub fn set_mute(&mut self, mute: bool) {
        self.director.set_mute(mute);
    }

    /// Enables or disables polyphonic divisions. The bowed-string devices keep this on.
    pub fn set_polyphonic(&mut self, polyphonic: bool) {
        self.director.set_polyphonic(polyphonic);
    }

    /// Sets pitch bend in semitones, bounded to the device's +/-2-semitone range.
    pub fn set_pitch_bend_semitones(&mut self, semitones: f32) {
        let semitones = if semitones.is_finite() { semitones.clamp(-2.0, 2.0) } else { 0.0 };
        self.director.set_pitch_bend(semitones);
    }

    /// Immediately clears sounding state, tails and resampler state without allocating; global
    /// controls (including pitch bend) are preserved.
    pub fn reset(&mut self) {
        self.resample_left = synth::resampler::Resampler::new(self.sample_rate as f32);
        self.resample_right = synth::resampler::Resampler::new(self.sample_rate as f32);
        self.director.reset();
    }

    /// Produces the next host-rate stereo frame.
    pub fn next_host_sample(&mut self) -> (f32, f32) {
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
