// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One Uni8 voice: two PolyBLEP oscillators with pulse width modulation, a sub oscillator, white
//! noise, a resonant state-variable filter, filter and amplitude ADSR envelopes and equal-power
//! pan. All state is bounded and every operation is allocation-free.

use suhina_dsp::Smoother;
use suhina_dsp::envelope::{Adsr, AdsrStage};
use suhina_dsp::oscillator::{Waveform, pulse, sample as osc_sample};
use suhina_dsp::pan;
use suhina_dsp::synth_filter::{FilterKind, SynthFilter, SynthFilterSettings};

/// Number of stacked voices in Unison mode.
pub(crate) const UNISON_VOICES: usize = 8;
/// Symmetric detune at full Unison Spread, in cents.
pub(crate) const UNISON_MAX_DETUNE_CENTS: f64 = 30.0;
/// Exponent of the Unison Spread curve: detune and pan width follow `spread.powf(1.4)`.
pub(crate) const UNISON_SPREAD_EXPONENT: f64 = 1.4;
/// Attenuation applied to the summed output in Unison mode, in decibels.
pub(crate) const UNISON_GAIN_DB: f64 = -8.0;
/// Linear amplitude of [`UNISON_GAIN_DB`].
pub(crate) const UNISON_GAIN: f64 = 0.398_107_170_553_497_2;
/// Amount of cutoff modulation from the filter envelope at full amount, in octaves.
const FILTER_ENV_OCTAVES: f64 = 6.0;
/// Amount of cutoff modulation from velocity at full sensitivity, in octaves.
const FILTER_VEL_OCTAVES: f64 = 3.0;
/// Amount of cutoff modulation from aftertouch at full sensitivity, in octaves.
const FILTER_AT_OCTAVES: f64 = 3.0;
/// Largest pulse-width offset from the LFO at full PWM amount.
const MAX_PWM_OFFSET: f64 = 0.45;

/// Waveforms of the two main oscillators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OscWave {
    Saw,
    Triangle,
    Pulse,
}

impl OscWave {
    /// The wave at a choice index.
    pub fn at(index: usize) -> Self {
        match index {
            1 => Self::Triangle,
            2 => Self::Pulse,
            _ => Self::Saw,
        }
    }
}

/// Waveforms of the sub oscillator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubWave {
    Square,
    Triangle,
}

impl SubWave {
    /// The wave at a choice index.
    pub fn at(index: usize) -> Self {
        if index == 1 { Self::Triangle } else { Self::Square }
    }
}

/// Everything a voice reads from the device for one sample.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameParams {
    pub sample_rate: f64,
    pub osc1_wave: OscWave,
    pub osc2_wave: OscWave,
    /// Semitone offset of osc 1: coarse plus fine/100.
    pub osc1_semitones: f64,
    /// Semitone offset of osc 2: coarse plus fine/100.
    pub osc2_semitones: f64,
    pub osc1_pulse_width: f64,
    pub osc2_pulse_width: f64,
    /// Linear amplitude of osc 1.
    pub osc1_level: f64,
    /// Linear amplitude of osc 2.
    pub osc2_level: f64,
    pub sub_wave: SubWave,
    /// Linear amplitude of the sub oscillator.
    pub sub_level: f64,
    /// Linear amplitude of white noise.
    pub noise_level: f64,
    pub filter_kind: FilterKind,
    /// Base-2 logarithm of the cutoff frequency.
    pub filter_log2: f64,
    pub filter_res: f64,
    pub filter_key: f64,
    pub filter_env_amount: f64,
    pub filter_env: [f64; 4],
    pub amp_env: [f64; 4],
    pub lfo_value: f64,
    /// Pitch modulation in semitones at full LFO value.
    pub lfo_pitch_amount: f64,
    /// Cutoff modulation in octaves at full LFO value.
    pub lfo_filter_amount: f64,
    /// Pulse-width modulation at full LFO value.
    pub lfo_pwm_amount: f64,
    pub unison_spread: f64,
    pub glide_seconds: f64,
    pub pitch_bend_semitones: f64,
    pub pressure: f64,
    /// Master volume as a linear amplitude.
    pub volume: f64,
    pub vel_to_amp: f64,
    pub vel_to_filter: f64,
    pub at_to_amp: f64,
    pub at_to_filter: f64,
}

/// A single voice slot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Voice {
    pub active: bool,
    pub key: u8,
    pub velocity: f32,
    velocity_smooth: Smoother,
    pub down: bool,
    pub sustained: bool,
    pub seq: i64,
    pub pan: f32,
    pub detune_cents: f64,
    /// The Unison layer whose spread shapes pan and detune, if this voice is in a Unison stack.
    unison_layer: Option<usize>,
    /// Pitch in semitones relative to MIDI key zero, including glide.
    pub pitch_now: f64,
    pub pitch_from: f64,
    pub pitch_target: f64,
    pub glide_pos: f64,
    osc1_phase: f64,
    osc2_phase: f64,
    sub_phase: f64,
    pub env_filter: Adsr,
    pub env_amp: Adsr,
    filter: SynthFilter,
    noise_state: u32,
    noise_seed: u32,
}

impl Voice {
    /// An inactive voice for `slot`, with `velocity_ramp` frames for velocity changes on reuse.
    pub fn at(slot: usize, velocity_ramp: u32) -> Self {
        let slot = (slot % UNISON_VOICES) as u8;
        let noise_seed = noise_seed_for_slot(slot);
        Self {
            active: false,
            key: 0,
            velocity: 0.0,
            velocity_smooth: Smoother::new(0.0, velocity_ramp),
            down: false,
            sustained: false,
            seq: -1,
            pan: 0.0,
            detune_cents: 0.0,
            unison_layer: None,
            pitch_now: 60.0,
            pitch_from: 60.0,
            pitch_target: 60.0,
            glide_pos: 1.0,
            osc1_phase: 0.0,
            osc2_phase: 0.0,
            sub_phase: 0.0,
            env_filter: Adsr::default(),
            env_amp: Adsr::default(),
            filter: SynthFilter::new(),
            noise_state: noise_seed,
            noise_seed,
        }
    }

    /// Whether this voice is held by a key or the sustain pedal.
    pub fn is_held(&self) -> bool {
        self.active && (self.down || self.sustained)
    }

    /// Starts or retriggers the voice. `pitch_from` lets Mono and Unison glide from the previous
    /// note; Poly passes the new key so it starts in tune immediately. An active voice keeps its
    /// oscillator phase and filter memory while its envelopes restart from the current level, so
    /// stealing a voice does not click.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger(
        &mut self,
        key: u8,
        velocity: f32,
        seq: i64,
        pan: f32,
        detune_cents: f64,
        phase_offset: f64,
        pitch_from: f64,
        glide_seconds: f64,
        unison_layer: Option<usize>,
    ) {
        let was_active = self.active;
        self.active = true;
        self.down = true;
        self.sustained = false;
        self.key = key;
        self.velocity = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 0.0 };
        let velocity = self.velocity;
        self.seq = seq;
        self.pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        self.detune_cents = if detune_cents.is_finite() { detune_cents.clamp(-100.0, 100.0) } else { 0.0 };
        self.unison_layer = unison_layer;
        self.pitch_target = f64::from(key);
        let from = if pitch_from.is_finite() { pitch_from } else { self.pitch_target };
        let glides = glide_seconds.is_finite() && glide_seconds > 0.0 && (from - self.pitch_target).abs() > 1e-9;
        if glides {
            self.pitch_from = from;
            self.pitch_now = from;
            self.glide_pos = 0.0;
        } else {
            self.pitch_from = self.pitch_target;
            self.pitch_now = self.pitch_target;
            self.glide_pos = 1.0;
        }
        if !was_active {
            self.osc1_phase = wrap_phase(phase_offset);
            self.osc2_phase = wrap_phase(phase_offset);
            self.sub_phase = wrap_phase(phase_offset);
            self.filter.reset();
            self.noise_state = self.noise_seed;
            self.env_filter.reset();
            self.env_amp.reset();
            self.velocity_smooth.reset(velocity);
        } else {
            self.velocity_smooth.set_target(velocity);
        }
        self.env_filter.gate_on();
        self.env_amp.gate_on();
    }

    /// Retunes a held voice without retriggering its envelopes (Mono note priority and legato).
    pub fn retune(&mut self, key: u8, velocity: f32, glide_seconds: f64) {
        self.key = key;
        self.velocity = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 0.0 };
        self.velocity_smooth.set_target(self.velocity);
        self.pitch_target = f64::from(key);
        let glides =
            glide_seconds.is_finite() && glide_seconds > 0.0 && (self.pitch_now - self.pitch_target).abs() > 1e-9;
        if glides {
            self.pitch_from = self.pitch_now;
            self.glide_pos = 0.0;
        } else {
            self.pitch_from = self.pitch_target;
            self.pitch_now = self.pitch_target;
            self.glide_pos = 1.0;
        }
    }

    /// Releases both envelopes.
    pub fn release(&mut self) {
        self.env_filter.gate_off();
        self.env_amp.gate_off();
    }

    /// Silences the voice immediately, clearing its envelopes and filter memory.
    pub fn silence(&mut self) {
        self.active = false;
        self.down = false;
        self.sustained = false;
        self.env_filter.reset();
        self.env_amp.reset();
        self.filter.reset();
        self.glide_pos = 1.0;
        self.pitch_now = self.pitch_target;
        self.pitch_from = self.pitch_target;
    }

    /// Renders one stereo sample and advances every state.
    pub fn render(&mut self, f: &FrameParams) -> [f64; 2] {
        if !self.active {
            return [0.0, 0.0];
        }
        let sample_rate = if f.sample_rate.is_finite() && f.sample_rate > 0.0 { f.sample_rate } else { 48_000.0 };
        if self.glide_pos < 1.0 {
            let time = if f.glide_seconds.is_finite() && f.glide_seconds > 0.0 { f.glide_seconds } else { 0.0 };
            if time > 0.0 {
                self.glide_pos = (self.glide_pos + 1.0 / (time * sample_rate)).min(1.0);
                let shape = self.glide_pos;
                self.pitch_now = self.pitch_from + (self.pitch_target - self.pitch_from) * shape;
            } else {
                self.pitch_now = self.pitch_target;
                self.glide_pos = 1.0;
            }
        }
        let filter_env =
            self.env_filter.next(f.filter_env[0], f.filter_env[1], f.filter_env[2], f.filter_env[3], sample_rate);
        let amp_env = self.env_amp.next(f.amp_env[0], f.amp_env[1], f.amp_env[2], f.amp_env[3], sample_rate);
        let velocity = f64::from(self.velocity_smooth.next_value()).clamp(0.0, 1.0);
        let pressure = if f.pressure.is_finite() { f.pressure.clamp(0.0, 1.0) } else { 0.0 };
        let lfo = if f.lfo_value.is_finite() { f.lfo_value.clamp(-1.0, 1.0) } else { 0.0 };
        let bend = if f.pitch_bend_semitones.is_finite() { f.pitch_bend_semitones } else { 0.0 };
        let (pan, detune_cents) = match self.unison_layer {
            Some(layer) => {
                let (pan, detune_cents, _) = unison_layout(layer, f.unison_spread);
                self.pan = pan;
                self.detune_cents = detune_cents;
                (pan, detune_cents)
            }
            None => (self.pan, self.detune_cents),
        };

        let base_pitch = self.pitch_now + detune_cents / 100.0 + bend + lfo * f.lfo_pitch_amount;
        let hz1 = frequency_from_semitones(base_pitch + f.osc1_semitones);
        let hz2 = frequency_from_semitones(base_pitch + f.osc2_semitones);
        let hz_sub = frequency_from_semitones(base_pitch - 12.0);
        let pwm = lfo * f.lfo_pwm_amount * MAX_PWM_OFFSET;
        let w1 = render_main_osc(f.osc1_wave, &mut self.osc1_phase, f.osc1_pulse_width, pwm, hz1, sample_rate);
        let w2 = render_main_osc(f.osc2_wave, &mut self.osc2_phase, f.osc2_pulse_width, pwm, hz2, sample_rate);
        let sub = match f.sub_wave {
            SubWave::Square => osc_sample(Waveform::Rectangle, self.sub_phase, 0.0, osc_step(hz_sub, sample_rate)),
            SubWave::Triangle => osc_sample(Waveform::Triangle, self.sub_phase, 0.0, osc_step(hz_sub, sample_rate)),
        };
        let sub = if sub.is_finite() { sub } else { 0.0 };
        self.sub_phase = (self.sub_phase + osc_step(hz_sub, sample_rate)).rem_euclid(1.0);
        let noise = noise_next(&mut self.noise_state);

        let mixed = w1 * f.osc1_level + w2 * f.osc2_level + sub * f.sub_level + noise * f.noise_level;

        let filter_log2 = if f.filter_log2.is_finite() { f.filter_log2 } else { 10.0 };
        let mut cutoff_log2 = filter_log2
            + f.filter_key * (f64::from(self.key) - 60.0) / 12.0
            + f.filter_env_amount * filter_env * FILTER_ENV_OCTAVES
            + f.vel_to_filter * velocity * FILTER_VEL_OCTAVES
            + f.at_to_filter * pressure * FILTER_AT_OCTAVES
            + lfo * f.lfo_filter_amount;
        if !cutoff_log2.is_finite() {
            cutoff_log2 = filter_log2;
        }
        let cutoff = 2.0f64.powf(cutoff_log2.clamp(3.0, 15.0));
        let resonance = if f.filter_res.is_finite() { f.filter_res.clamp(0.0, 1.0) } else { 0.0 };
        self.filter.set(&SynthFilterSettings { sample_rate, kind: f.filter_kind, cutoff, resonance, high_pass: 10.0 });
        let filtered = self.filter.process(mixed);

        let vel_gain = (1.0 - f.vel_to_amp) + f.vel_to_amp * velocity;
        let at_gain = 1.0 + f.at_to_amp * pressure;
        let volume = if f.volume.is_finite() { f.volume.max(0.0) } else { 0.0 };
        let out = filtered * amp_env * vel_gain * at_gain * volume;
        let out = if out.is_finite() { out } else { 0.0 };
        let (left, right) = pan::gains(f64::from(pan));
        // The pan law is equal-power; scale by sqrt(2) so a centered voice is unity on both sides.
        let center = std::f64::consts::SQRT_2;
        let stereo = [out * left * center, out * right * center];
        if !self.down && !self.sustained && self.env_amp.stage() == AdsrStage::Idle {
            self.active = false;
        }
        stereo
    }
}

/// The Unison Spread curve, 0..1 after `spread.powf(1.4)`.
pub(crate) fn unison_curve(spread: f64) -> f64 {
    let spread = if spread.is_finite() { spread.clamp(0.0, 1.0) } else { 0.0 };
    spread.powf(UNISON_SPREAD_EXPONENT)
}

/// Pan, detune in cents and initial phase offset for voice `index` of the eight-voice Unison
/// stack at `spread` (0..1). At 0% every layer is centered and in tune at phase zero; at 100%
/// the layers span hard left to hard right and detune symmetrically by +/-30 cents.
pub(crate) fn unison_layout(index: usize, spread: f64) -> (f32, f64, f64) {
    let curve = unison_curve(spread);
    let position = if UNISON_VOICES <= 1 {
        0.0
    } else {
        (index.min(UNISON_VOICES - 1) as f64 / (UNISON_VOICES - 1) as f64) * 2.0 - 1.0
    };
    let pan = position * curve;
    let detune = position * curve * UNISON_MAX_DETUNE_CENTS;
    let phase = if curve > 0.0 { (index as f64 / UNISON_VOICES as f64) * curve } else { 0.0 };
    (pan as f32, detune, phase)
}

/// Linear gain applied to the whole instrument for a voice mode index (0 Poly, 1 Mono, 2 Unison).
pub(crate) fn mode_gain(mode: usize) -> f64 {
    if mode == 2 { UNISON_GAIN } else { 1.0 }
}

#[inline]
fn wrap_phase(phase: f64) -> f64 {
    if phase.is_finite() { phase.rem_euclid(1.0) } else { 0.0 }
}

#[inline]
fn osc_step(hz: f64, sample_rate: f64) -> f64 {
    if hz.is_finite() && sample_rate.is_finite() && sample_rate > 0.0 {
        (hz / sample_rate).clamp(0.0, 0.49)
    } else {
        0.0
    }
}

fn render_main_osc(wave: OscWave, phase: &mut f64, pulse_width: f64, pwm: f64, hz: f64, sample_rate: f64) -> f64 {
    let dt = osc_step(hz, sample_rate);
    let phase_now = wrap_phase(*phase);
    let value = match wave {
        OscWave::Saw => osc_sample(Waveform::Saw, phase_now, 0.0, dt),
        OscWave::Triangle => osc_sample(Waveform::Triangle, phase_now, 0.0, dt),
        OscWave::Pulse => {
            let width = if pulse_width.is_finite() { pulse_width.clamp(0.0, 1.0) } else { 0.5 };
            let width = (width + pwm).clamp(0.05, 0.95);
            pulse(phase_now, width, dt)
        }
    };
    *phase = (phase_now + dt).rem_euclid(1.0);
    if value.is_finite() { value } else { 0.0 }
}

fn noise_seed_for_slot(slot: u8) -> u32 {
    let seed = 0x9e37_79b9u32 ^ u32::from(slot).wrapping_mul(0x85eb_ca6b) ^ 0x1234_5678;
    if seed == 0 { 0x6d2b_79f5 } else { seed }
}

#[inline]
fn noise_next(state: &mut u32) -> f64 {
    if *state == 0 {
        *state = 0x6d2b_79f5;
    }
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    f64::from(x) / f64::from(u32::MAX) * 2.0 - 1.0
}

/// Equal-tempered frequency of a MIDI-key position in semitones, safely bounded.
#[inline]
pub(crate) fn frequency_from_semitones(semitones: f64) -> f64 {
    if !semitones.is_finite() {
        return 440.0;
    }
    let s = semitones.clamp(-200.0, 200.0);
    440.0 * 2.0f64.powf((s - 69.0) / 12.0)
}
