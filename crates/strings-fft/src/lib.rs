// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Adapter for the vendored FFT-based bowed-string synth.
//!
//! It wraps the `synth` library in `third_party/viola-ex-machina-synth` (Viola Ex Machina by
//! Peter Eastman, LGPL-2.1-or-later) for the Violin, Viola, Cello and Double Bass devices,
//! plus optional captured bow strokes selected at note-on.
//!
//! All buffers and FFT plans are allocated or prepared in [`FftStringsEngine::new`]. Runtime
//! calls and [`FftStringsEngine::next_host_sample`] are bounded, allocation-free, deterministic
//! and always allow simple four-voice polyphony.

mod recorded;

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
    /// A captured bow stroke with its original vibrato.
    Recorded,
    /// A captured short stroke that rings out once.
    ShortBow,
}

impl FftArticulation {
    fn recorded(self) -> bool {
        matches!(self, Self::Recorded | Self::ShortBow)
    }

    fn upstream(self) -> synth::Articulation {
        match self {
            Self::Arco | Self::Recorded | Self::ShortBow => synth::Articulation::Arco,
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
/// The engine is prepared off the audio thread, has always-on four-voice polyphony, and keeps
/// its processing deterministic and free of allocation, locks and logging on the audio path.
pub struct FftStringsEngine {
    director: synth::director::Director,
    recordings: recorded::Recordings,
    articulation: FftArticulation,
    polyphonic: bool,
    // Both sources share the same four held keys when switching articulations.
    held: [Option<u8>; 4],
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
            recordings: recorded::Recordings::new(instrument),
            articulation: FftArticulation::Arco,
            polyphonic: true,
            held: [None; 4],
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
        let instrument = self.director.instrument_type;
        if !(instrument.lowest_note()..=instrument.highest_note()).contains(&i32::from(key)) {
            return;
        }
        if self.polyphonic {
            let Some(slot) = self.held.iter_mut().find(|k| k.is_none()) else { return };
            *slot = Some(key);
        } else {
            self.held = [Some(key), None, None, None];
            self.recordings.release(None, 1.0);
        }
        if self.articulation.recorded() && !self.director.harmonics {
            if !self.polyphonic {
                self.director.all_notes_off();
            }
            self.recordings.note_on(
                key,
                velocity,
                self.director.volume,
                self.articulation == FftArticulation::ShortBow,
            );
        } else {
            self.director.note_on(i32::from(key), velocity);
        }
    }

    /// Releases a note by MIDI key.
    pub fn note_off(&mut self, key: u8) {
        for slot in &mut self.held {
            if *slot == Some(key) {
                *slot = None;
            }
        }
        self.recordings.release(Some(key), self.director.release_rate);
        self.director.note_off(i32::from(key));
    }

    /// Releases every sounding note.
    pub fn all_notes_off(&mut self) {
        self.held.fill(None);
        self.recordings.release(None, self.director.release_rate);
        self.director.all_notes_off();
    }

    /// Immediately silences every sounding note and tail.
    pub fn choke(&mut self) {
        self.reset();
    }

    /// Selects the articulation for following notes and transitions.
    pub fn set_articulation(&mut self, articulation: FftArticulation) {
        self.articulation = articulation;
        if !self.articulation.recorded() || self.director.harmonics {
            self.director.set_articulation(articulation.upstream());
        }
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
        if harmonics && self.articulation.recorded() {
            self.director.set_articulation(synth::Articulation::Arco);
        }
        self.director.set_harmonics(harmonics);
    }

    /// Enables or disables con-sordino muting.
    pub fn set_mute(&mut self, mute: bool) {
        self.director.set_mute(mute);
    }

    /// Enables or disables polyphonic divisions. The bowed-string devices keep this on.
    pub fn set_polyphonic(&mut self, polyphonic: bool) {
        self.polyphonic = polyphonic;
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
        self.held.fill(None);
        self.recordings.reset();
        self.director.reset();
    }

    fn native_frame(&mut self) -> (f32, f32) {
        let (left, right) = self.director.generate();
        let bowed = self.recordings.next(self.director.bend, self.director.volume, self.director.mute);
        (left + bowed, right + bowed)
    }

    /// Produces the next host-rate stereo frame.
    pub fn next_host_sample(&mut self) -> (f32, f32) {
        let (left, right) = if self.needs_resample {
            while !self.resample_left.has_output() {
                let (left, right) = self.native_frame();
                self.resample_left.add_input(left);
                self.resample_right.add_input(right);
            }
            (self.resample_left.get_output(), self.resample_right.get_output())
        } else {
            self.native_frame()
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
