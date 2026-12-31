// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The six one-shot drum voices and their per-sample DSP (`docs/spec/drum-synth.md` › Behaviour).
//! Each voice is rebuilt on a note-on, so a hit starts from the same state every time; per-block
//! configuration updates coefficients from the parameters without clearing the sounding state.

use std::f64::consts::FRAC_1_SQRT_2;

use suhina_device_api::ParamBank;
use suhina_dsp::drum::{BurstEnvelope, DecayEnvelope, MetalBank, Noise, SweepOsc};
use suhina_dsp::oscillator::{Oscillator, Waveform};
use suhina_dsp::svf::{Svf, SvfCoefficients};

use crate::params::{COUNT, param as p};

/// The six voices the Voice parameter chooses between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceKind {
    Kick,
    Snare,
    HiHat,
    Clap,
    Tom,
    Cymbal,
}

impl VoiceKind {
    /// Every voice, in the Voice choice's option order.
    #[cfg(test)]
    pub const ALL: [Self; 6] = [Self::Kick, Self::Snare, Self::HiHat, Self::Clap, Self::Tom, Self::Cymbal];

    /// The option index of this voice.
    #[cfg(test)]
    pub const fn index(self) -> usize {
        match self {
            Self::Kick => 0,
            Self::Snare => 1,
            Self::HiHat => 2,
            Self::Clap => 3,
            Self::Tom => 4,
            Self::Cymbal => 5,
        }
    }

    /// The voice at a Voice option index.
    pub fn from_index(index: usize) -> Option<Self> {
        Some(match index {
            0 => Self::Kick,
            1 => Self::Snare,
            2 => Self::HiHat,
            3 => Self::Clap,
            4 => Self::Tom,
            5 => Self::Cymbal,
            _ => return None,
        })
    }

    /// Its name as the panel and documents say it.
    #[cfg(test)]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kick => "Kick",
            Self::Snare => "Snare",
            Self::HiHat => "Hi-hat",
            Self::Clap => "Clap",
            Self::Tom => "Tom",
            Self::Cymbal => "Cymbal",
        }
    }
}

/// Fixed seeds: the same voice makes the same sound on every hit.
const KICK_SEED: u64 = 0x4b49_434b_0000_0001;
const SNARE_SEED: u64 = 0x534e_4152_0000_0002;
const HIHAT_SEED: u64 = 0x4848_4154_0000_0003;
const CLAP_SEED: u64 = 0x434c_4150_0000_0004;
const TOM_SEED: u64 = 0x544f_4d00_0000_0005;
const CYMBAL_SEED: u64 = 0x4359_4d42_0000_0006;

/// Base frequency of the Hi-hat metallic bank before Tune.
const HIHAT_BASE_HZ: f64 = 300.0;
/// Base frequency of the Cymbal metallic bank before Tune.
const CYMBAL_BASE_HZ: f64 = 260.0;
/// Kick click transient: a 2.5 ms noise decay, high-passed above 1.5 kHz.
const KICK_CLICK_DECAY: f64 = 0.0025;
const KICK_CLICK_HIGHPASS_HZ: f64 = 1_500.0;
/// Kick drive pre-gain at Drive 100 %.
const KICK_DRIVE_GAIN: f64 = 8.0;
/// Band-pass Q of the Snare noise, Hi-hat band-pass and Tom skin noise.
const SNARE_BAND_Q: f64 = 0.8;
const HIHAT_BAND_Q: f64 = 0.8;
const TOM_SKIN_Q: f64 = 0.8;
/// Noise component scales so the filtered noise sits against the tonal parts.
const SNARE_NOISE_SCALE: f64 = 1.6;
const CLAP_NOISE_SCALE: f64 = 1.8;
const TOM_SKIN_SCALE: f64 = 1.6;

/// The Q of a band-pass with its -3 dB bandwidth `width` octaves wide, at its center frequency.
fn bandwidth_q(width_octaves: f64) -> f64 {
    let width = if width_octaves.is_finite() { width_octaves.clamp(0.1, 6.0) } else { 1.0 };
    let ratio = 2f64.powf(width);
    if ratio > 1.0 { ratio.sqrt() / (ratio - 1.0) } else { 1.0 }
}

/// `f64` 2 raised to `semitones / 12`, limited to a finite musical range.
fn semitones_ratio(semitones: f64) -> f64 {
    let semitones = if semitones.is_finite() { semitones.clamp(-48.0, 48.0) } else { 0.0 };
    2f64.powf(semitones / 12.0)
}

/// A configured and triggered voice; `amplitude` is the note-on velocity.
pub(crate) struct Voice {
    state: State,
    amplitude: f64,
}

enum State {
    Kick(Kick),
    Snare(Snare),
    HiHat(HiHat),
    Clap(Clap),
    Tom(Tom),
    Cymbal(Cymbal),
}

impl Voice {
    /// A fresh, triggered voice of `kind` at `velocity` (0 to 1).
    pub(crate) fn trigger(kind: VoiceKind, params: &ParamBank<COUNT>, sample_rate: f64, velocity: f64) -> Self {
        let amplitude = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 0.0 };
        let state = match kind {
            VoiceKind::Kick => State::Kick(Kick::trigger(params, sample_rate)),
            VoiceKind::Snare => State::Snare(Snare::trigger(params, sample_rate)),
            VoiceKind::HiHat => State::HiHat(HiHat::trigger(params, sample_rate)),
            VoiceKind::Clap => State::Clap(Clap::trigger(params, sample_rate)),
            VoiceKind::Tom => State::Tom(Tom::trigger(params, sample_rate)),
            VoiceKind::Cymbal => State::Cymbal(Cymbal::trigger(params, sample_rate)),
        };
        Self { state, amplitude }
    }

    /// Updates the decay, envelope and filter coefficients from the current parameters.
    pub(crate) fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        match &mut self.state {
            State::Kick(v) => v.configure(params, sample_rate),
            State::Snare(v) => v.configure(params, sample_rate),
            State::HiHat(v) => v.configure(params, sample_rate),
            State::Clap(v) => v.configure(params, sample_rate),
            State::Tom(v) => v.configure(params, sample_rate),
            State::Cymbal(v) => v.configure(params, sample_rate),
        }
    }

    /// One sample of the voice before the device's Volume and velocity scaling.
    #[inline]
    pub(crate) fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let sample = match &mut self.state {
            State::Kick(v) => v.next(params, sample_rate),
            State::Snare(v) => v.next(params, sample_rate),
            State::HiHat(v) => v.next(params, sample_rate),
            State::Clap(v) => v.next(params, sample_rate),
            State::Tom(v) => v.next(params, sample_rate),
            State::Cymbal(v) => v.next(params, sample_rate),
        };
        sample * self.amplitude
    }

    /// Whether any envelope of the voice is still sounding.
    pub(crate) fn is_active(&self) -> bool {
        match &self.state {
            State::Kick(v) => v.env.is_active(),
            State::Snare(v) => v.body_env.is_active() || v.noise_env.is_active(),
            State::HiHat(v) => v.env.is_active(),
            State::Clap(v) => v.env.is_active(),
            State::Tom(v) => v.env.is_active(),
            State::Cymbal(v) => v.env.is_active(),
        }
    }
}

struct Kick {
    osc: SweepOsc,
    env: DecayEnvelope,
    click_env: DecayEnvelope,
    click_noise: Noise,
    click_hp: Svf,
    tone: Svf,
}

impl Kick {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let mut synth = Self {
            osc: SweepOsc::new(),
            env: DecayEnvelope::new(),
            click_env: DecayEnvelope::new(),
            click_noise: Noise::new(KICK_SEED),
            click_hp: Svf::new(SvfCoefficients::IDENTITY),
            tone: Svf::new(SvfCoefficients::IDENTITY),
        };
        synth.configure(params, sample_rate);
        synth.click_env.trigger();
        synth.env.trigger();
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.env.set_decay(params.get(p::KICK_DECAY), sample_rate);
        self.click_env.set_decay(KICK_CLICK_DECAY, sample_rate);
        self.click_hp.set(SvfCoefficients::highpass(sample_rate, KICK_CLICK_HIGHPASS_HZ, FRAC_1_SQRT_2));
        self.tone.set(SvfCoefficients::lowpass(sample_rate, params.get(p::KICK_TONE), FRAC_1_SQRT_2));
    }

    #[inline]
    fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let body = self.osc.tick(
            params.get(p::KICK_PITCH),
            params.get(p::KICK_SWEEP),
            params.get(p::KICK_SWEEP_TIME),
            sample_rate,
        ) * self.env.next_sample();
        let click = self.click_hp.process(self.click_noise.next_sample())
            * self.click_env.next_sample()
            * params.get(p::KICK_CLICK);
        let mixed = body + click;
        let drive = params.get(p::KICK_DRIVE);
        let gain = 1.0 + KICK_DRIVE_GAIN * drive;
        let saturated = (gain * mixed).tanh() / gain.tanh();
        // Drive 0 is the dry body and click; Drive 100 % is fully saturated, normalized so a
        // full-scale input stays near full scale and the small signal rises by the drive gain.
        let driven = mixed + drive * (saturated - mixed);
        self.tone.process(driven)
    }
}

struct Snare {
    body: Oscillator,
    body_env: DecayEnvelope,
    noise: Noise,
    noise_env: DecayEnvelope,
    band: Svf,
}

impl Snare {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let mut synth = Self {
            body: Oscillator::new(0.0),
            body_env: DecayEnvelope::new(),
            noise: Noise::new(SNARE_SEED),
            noise_env: DecayEnvelope::new(),
            band: Svf::new(SvfCoefficients::IDENTITY),
        };
        synth.configure(params, sample_rate);
        synth.body_env.trigger();
        synth.noise_env.trigger();
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.body_env.set_decay(params.get(p::SNARE_BODY_DECAY), sample_rate);
        self.noise_env.set_decay(params.get(p::SNARE_NOISE_DECAY), sample_rate);
        self.band.set(SvfCoefficients::bandpass(sample_rate, params.get(p::SNARE_NOISE_COLOR), SNARE_BAND_Q));
    }

    #[inline]
    fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let body =
            self.body.tick(Waveform::Sine, 0.0, params.get(p::SNARE_TUNE), sample_rate) * self.body_env.next_sample();
        let noise = self.band.process(self.noise.next_sample()) * self.noise_env.next_sample();
        let balance = params.get(p::SNARE_BALANCE);
        let body_gain = 1.0 - balance;
        let noise_gain = balance * params.get(p::SNARE_NOISE_LEVEL) * SNARE_NOISE_SCALE;
        body * body_gain + noise * noise_gain
    }
}

struct HiHat {
    metal: MetalBank,
    noise: Noise,
    env: DecayEnvelope,
    band: Svf,
    high: Svf,
}

impl HiHat {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let mut synth = Self {
            metal: MetalBank::new(),
            noise: Noise::new(HIHAT_SEED),
            env: DecayEnvelope::new(),
            band: Svf::new(SvfCoefficients::IDENTITY),
            high: Svf::new(SvfCoefficients::IDENTITY),
        };
        synth.configure(params, sample_rate);
        synth.env.trigger();
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.env.set_decay(params.get(p::HIHAT_DECAY), sample_rate);
        self.band.set(SvfCoefficients::bandpass(sample_rate, params.get(p::HIHAT_BANDPASS), HIHAT_BAND_Q));
        self.high.set(SvfCoefficients::highpass(sample_rate, params.get(p::HIHAT_HIGHPASS), FRAC_1_SQRT_2));
    }

    #[inline]
    fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let base = HIHAT_BASE_HZ * semitones_ratio(params.get(p::HIHAT_TUNE));
        let metal = self.metal.tick(base, sample_rate, 0.0);
        let noise = self.noise.next_sample();
        let mix = params.get(p::HIHAT_NOISE);
        let mixed = metal * (1.0 - mix) + noise * mix;
        let banded = self.band.process(mixed);
        self.high.process(banded) * self.env.next_sample()
    }
}

struct Clap {
    noise: Noise,
    env: BurstEnvelope,
    band: Svf,
}

impl Clap {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let bursts = params.get(p::CLAP_BURSTS).round().clamp(1.0, 6.0) as u8;
        let mut synth =
            Self { noise: Noise::new(CLAP_SEED), env: BurstEnvelope::new(), band: Svf::new(SvfCoefficients::IDENTITY) };
        synth.configure(params, sample_rate);
        synth.env.trigger(bursts);
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.env.configure(params.get(p::CLAP_SPACING), params.get(p::CLAP_TAIL), sample_rate);
        self.band.set(SvfCoefficients::bandpass(
            sample_rate,
            params.get(p::CLAP_BANDPASS),
            bandwidth_q(params.get(p::CLAP_WIDTH)),
        ));
    }

    #[inline]
    fn next(&mut self, _params: &ParamBank<COUNT>, _sample_rate: f64) -> f64 {
        let noise = self.band.process(self.noise.next_sample());
        noise * self.env.next_sample() * CLAP_NOISE_SCALE
    }
}

struct Tom {
    osc: SweepOsc,
    env: DecayEnvelope,
    noise: Noise,
    skin_band: Svf,
}

impl Tom {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let mut synth = Self {
            osc: SweepOsc::new(),
            env: DecayEnvelope::new(),
            noise: Noise::new(TOM_SEED),
            skin_band: Svf::new(SvfCoefficients::IDENTITY),
        };
        synth.configure(params, sample_rate);
        synth.env.trigger();
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.env.set_decay(params.get(p::TOM_DECAY), sample_rate);
        let center = (params.get(p::TOM_PITCH) * 4.0).clamp(200.0, 8_000.0);
        self.skin_band.set(SvfCoefficients::bandpass(sample_rate, center, TOM_SKIN_Q));
    }

    #[inline]
    fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let envelope = self.env.next_sample();
        let body =
            self.osc.tick(params.get(p::TOM_PITCH), params.get(p::TOM_BEND), params.get(p::TOM_BEND_TIME), sample_rate)
                * envelope;
        let skin = self.skin_band.process(self.noise.next_sample()) * params.get(p::TOM_SKIN) * TOM_SKIN_SCALE;
        body + skin * envelope
    }
}

struct Cymbal {
    metal: MetalBank,
    noise: Noise,
    env: DecayEnvelope,
    high: Svf,
}

impl Cymbal {
    fn trigger(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let mut synth = Self {
            metal: MetalBank::new(),
            noise: Noise::new(CYMBAL_SEED),
            env: DecayEnvelope::new(),
            high: Svf::new(SvfCoefficients::IDENTITY),
        };
        synth.configure(params, sample_rate);
        synth.env.trigger();
        synth
    }

    fn configure(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) {
        self.env.set_decay(params.get(p::CYMBAL_DECAY), sample_rate);
        self.high.set(SvfCoefficients::highpass(sample_rate, params.get(p::CYMBAL_BRIGHTNESS), FRAC_1_SQRT_2));
    }

    #[inline]
    fn next(&mut self, params: &ParamBank<COUNT>, sample_rate: f64) -> f64 {
        let base = CYMBAL_BASE_HZ * semitones_ratio(params.get(p::CYMBAL_TUNE));
        let metal = self.metal.tick(base, sample_rate, params.get(p::CYMBAL_RING));
        let noise = self.noise.next_sample();
        let mix = params.get(p::CYMBAL_NOISE);
        let mixed = metal * (1.0 - mix) + noise * mix;
        self.high.process(mixed) * self.env.next_sample()
    }
}
