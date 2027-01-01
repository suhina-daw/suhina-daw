// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Uni8: Suhina's eight-voice analog-style polysynth (docs/spec/uni8.md).
//!
//! Two band-limited oscillators (Saw, Triangle, Pulse with PWM), a square/triangle sub
//! oscillator an octave down, white noise, a resonant multi-mode filter, dedicated filter and
//! amplitude ADSR envelopes, a synced or free-running LFO routed to pitch, cutoff and PWM,
//! velocity and aftertouch sensitivity, and Poly, Mono and Unison voice modes. The 8-voice
//! Unison stack spreads pan and detune non-linearly and attenuates its output by 8 dB with a
//! smoothed gain ramp. Every operation on the audio path is per-sample and allocation-free.

mod panel;
pub mod params;
mod voice;

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod tests;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, NoteEvent, ParamBank, ProcessContext, Role,
    check_sample_rate, controller,
};
use suhina_dsp::Smoother;
use suhina_dsp::lfo::ModShape;
use suhina_dsp::synth_filter::FilterKind;

use crate::params::{COUNT, PARAMS, p};
use crate::voice::{FrameParams, OscWave, SubWave, UNISON_GAIN_DB, UNISON_VOICES, Voice, mode_gain, unison_layout};

pub use crate::panel::layout;

/// Maximum number of voice slots.
pub const MAX_VOICES: usize = 8;
/// Smoothing ramp for continuous performance and patch controls.
const SMOOTH_SECONDS: f64 = 0.006;
/// Smoothing ramp for the Unison mode gain compensation.
const MODE_GAIN_SECONDS: f64 = 0.012;
/// Number of held notes Mono's last-note-priority stack can remember.
const MONO_STACK: usize = 128;
/// Below this volume the master output is exactly silent.
const SILENCE_DB: f64 = -70.0;
/// Semitones of pitch modulation at full LFO To Pitch depth.
const LFO_PITCH_SEMITONES: f64 = 12.0;
/// Octaves of cutoff modulation at full LFO To Filter depth.
const LFO_FILTER_OCTAVES: f64 = 4.0;
/// Deterministic seed shared by the Sample & Hold LFO sequence.
const LFO_SEED: u64 = 0x554e_4938;
/// Longest LFO phase before it wraps, keeping Sample & Hold's cycle index finite.
const MAX_LFO_CYCLES: f64 = 1.0e9;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("uni8", "Uni8", Role::Instrument, &PARAMS);

/// A smoothing bank for continuous parameters and performance controls.
struct Smoothed {
    osc1_coarse: Smoother,
    osc1_fine: Smoother,
    osc1_pulse_width: Smoother,
    osc1_level_db: Smoother,
    osc2_coarse: Smoother,
    osc2_fine: Smoother,
    osc2_pulse_width: Smoother,
    osc2_level_db: Smoother,
    sub_level_db: Smoother,
    noise_level_db: Smoother,
    filter_log2: Smoother,
    filter_res: Smoother,
    filter_key: Smoother,
    filter_env_amount: Smoother,
    filter_env_attack: Smoother,
    filter_env_decay: Smoother,
    filter_env_sustain: Smoother,
    filter_env_release: Smoother,
    amp_env_attack: Smoother,
    amp_env_decay: Smoother,
    amp_env_sustain: Smoother,
    amp_env_release: Smoother,
    lfo_rate: Smoother,
    lfo_pitch_amount: Smoother,
    lfo_filter_amount: Smoother,
    lfo_pwm_amount: Smoother,
    volume_db: Smoother,
    vel_to_amp: Smoother,
    vel_to_filter: Smoother,
    at_to_amp: Smoother,
    at_to_filter: Smoother,
    unison_spread: Smoother,
    glide: Smoother,
    pitch_bend_range: Smoother,
    pitch_bend: Smoother,
    pressure: Smoother,
}

impl Smoothed {
    fn new(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let ramp = Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate);
        let at = |index: usize| params.get(index) as f32;
        let log2 = |index: usize| params.get(index).max(1.0).log2() as f32;
        Self {
            osc1_coarse: Smoother::new(at(p::OSC1_COARSE), ramp),
            osc1_fine: Smoother::new(at(p::OSC1_FINE), ramp),
            osc1_pulse_width: Smoother::new(at(p::OSC1_PULSE_WIDTH), ramp),
            osc1_level_db: Smoother::new(at(p::OSC1_LEVEL), ramp),
            osc2_coarse: Smoother::new(at(p::OSC2_COARSE), ramp),
            osc2_fine: Smoother::new(at(p::OSC2_FINE), ramp),
            osc2_pulse_width: Smoother::new(at(p::OSC2_PULSE_WIDTH), ramp),
            osc2_level_db: Smoother::new(at(p::OSC2_LEVEL), ramp),
            sub_level_db: Smoother::new(at(p::SUB_LEVEL), ramp),
            noise_level_db: Smoother::new(at(p::NOISE_LEVEL), ramp),
            filter_log2: Smoother::new(log2(p::FILTER_CUTOFF), ramp),
            filter_res: Smoother::new(at(p::FILTER_RESONANCE), ramp),
            filter_key: Smoother::new(at(p::FILTER_KEY_TRACK), ramp),
            filter_env_amount: Smoother::new(at(p::FILTER_ENV_AMOUNT), ramp),
            filter_env_attack: Smoother::new(at(p::FILTER_ENV_ATTACK), ramp),
            filter_env_decay: Smoother::new(at(p::FILTER_ENV_DECAY), ramp),
            filter_env_sustain: Smoother::new(at(p::FILTER_ENV_SUSTAIN), ramp),
            filter_env_release: Smoother::new(at(p::FILTER_ENV_RELEASE), ramp),
            amp_env_attack: Smoother::new(at(p::AMP_ENV_ATTACK), ramp),
            amp_env_decay: Smoother::new(at(p::AMP_ENV_DECAY), ramp),
            amp_env_sustain: Smoother::new(at(p::AMP_ENV_SUSTAIN), ramp),
            amp_env_release: Smoother::new(at(p::AMP_ENV_RELEASE), ramp),
            lfo_rate: Smoother::new(at(p::LFO_RATE), ramp),
            lfo_pitch_amount: Smoother::new(at(p::LFO_PITCH_AMOUNT), ramp),
            lfo_filter_amount: Smoother::new(at(p::LFO_FILTER_AMOUNT), ramp),
            lfo_pwm_amount: Smoother::new(at(p::LFO_PWM_AMOUNT), ramp),
            volume_db: Smoother::new(at(p::VOLUME), ramp),
            vel_to_amp: Smoother::new(at(p::VEL_TO_AMP), ramp),
            vel_to_filter: Smoother::new(at(p::VEL_TO_FILTER), ramp),
            at_to_amp: Smoother::new(at(p::AT_TO_AMP), ramp),
            at_to_filter: Smoother::new(at(p::AT_TO_FILTER), ramp),
            unison_spread: Smoother::new(at(p::UNISON_SPREAD), ramp),
            glide: Smoother::new(at(p::GLIDE), ramp),
            pitch_bend_range: Smoother::new(at(p::PITCH_BEND_RANGE), ramp),
            pitch_bend: Smoother::new(0.0, ramp),
            pressure: Smoother::new(0.0, ramp),
        }
    }

    fn set_ramp(&mut self, frames: u32) {
        self.osc1_coarse.set_ramp(frames);
        self.osc1_fine.set_ramp(frames);
        self.osc1_pulse_width.set_ramp(frames);
        self.osc1_level_db.set_ramp(frames);
        self.osc2_coarse.set_ramp(frames);
        self.osc2_fine.set_ramp(frames);
        self.osc2_pulse_width.set_ramp(frames);
        self.osc2_level_db.set_ramp(frames);
        self.sub_level_db.set_ramp(frames);
        self.noise_level_db.set_ramp(frames);
        self.filter_log2.set_ramp(frames);
        self.filter_res.set_ramp(frames);
        self.filter_key.set_ramp(frames);
        self.filter_env_amount.set_ramp(frames);
        self.filter_env_attack.set_ramp(frames);
        self.filter_env_decay.set_ramp(frames);
        self.filter_env_sustain.set_ramp(frames);
        self.filter_env_release.set_ramp(frames);
        self.amp_env_attack.set_ramp(frames);
        self.amp_env_decay.set_ramp(frames);
        self.amp_env_sustain.set_ramp(frames);
        self.amp_env_release.set_ramp(frames);
        self.lfo_rate.set_ramp(frames);
        self.lfo_pitch_amount.set_ramp(frames);
        self.lfo_filter_amount.set_ramp(frames);
        self.lfo_pwm_amount.set_ramp(frames);
        self.volume_db.set_ramp(frames);
        self.vel_to_amp.set_ramp(frames);
        self.vel_to_filter.set_ramp(frames);
        self.at_to_amp.set_ramp(frames);
        self.at_to_filter.set_ramp(frames);
        self.unison_spread.set_ramp(frames);
        self.glide.set_ramp(frames);
        self.pitch_bend_range.set_ramp(frames);
        self.pitch_bend.set_ramp(frames);
        self.pressure.set_ramp(frames);
    }

    fn snap(&mut self, params: &ParamBank<COUNT>) {
        let at = |index: usize| params.get(index) as f32;
        let log2 = |index: usize| params.get(index).max(1.0).log2() as f32;
        self.osc1_coarse.reset(at(p::OSC1_COARSE));
        self.osc1_fine.reset(at(p::OSC1_FINE));
        self.osc1_pulse_width.reset(at(p::OSC1_PULSE_WIDTH));
        self.osc1_level_db.reset(at(p::OSC1_LEVEL));
        self.osc2_coarse.reset(at(p::OSC2_COARSE));
        self.osc2_fine.reset(at(p::OSC2_FINE));
        self.osc2_pulse_width.reset(at(p::OSC2_PULSE_WIDTH));
        self.osc2_level_db.reset(at(p::OSC2_LEVEL));
        self.sub_level_db.reset(at(p::SUB_LEVEL));
        self.noise_level_db.reset(at(p::NOISE_LEVEL));
        self.filter_log2.reset(log2(p::FILTER_CUTOFF));
        self.filter_res.reset(at(p::FILTER_RESONANCE));
        self.filter_key.reset(at(p::FILTER_KEY_TRACK));
        self.filter_env_amount.reset(at(p::FILTER_ENV_AMOUNT));
        self.filter_env_attack.reset(at(p::FILTER_ENV_ATTACK));
        self.filter_env_decay.reset(at(p::FILTER_ENV_DECAY));
        self.filter_env_sustain.reset(at(p::FILTER_ENV_SUSTAIN));
        self.filter_env_release.reset(at(p::FILTER_ENV_RELEASE));
        self.amp_env_attack.reset(at(p::AMP_ENV_ATTACK));
        self.amp_env_decay.reset(at(p::AMP_ENV_DECAY));
        self.amp_env_sustain.reset(at(p::AMP_ENV_SUSTAIN));
        self.amp_env_release.reset(at(p::AMP_ENV_RELEASE));
        self.lfo_rate.reset(at(p::LFO_RATE));
        self.lfo_pitch_amount.reset(at(p::LFO_PITCH_AMOUNT));
        self.lfo_filter_amount.reset(at(p::LFO_FILTER_AMOUNT));
        self.lfo_pwm_amount.reset(at(p::LFO_PWM_AMOUNT));
        self.volume_db.reset(at(p::VOLUME));
        self.vel_to_amp.reset(at(p::VEL_TO_AMP));
        self.vel_to_filter.reset(at(p::VEL_TO_FILTER));
        self.at_to_amp.reset(at(p::AT_TO_AMP));
        self.at_to_filter.reset(at(p::AT_TO_FILTER));
        self.unison_spread.reset(at(p::UNISON_SPREAD));
        self.glide.reset(at(p::GLIDE));
        self.pitch_bend_range.reset(at(p::PITCH_BEND_RANGE));
        self.pitch_bend.reset(0.0);
        self.pressure.reset(0.0);
    }

    fn target(&mut self, index: usize, value: f64) {
        let value = value as f32;
        match index {
            p::OSC1_COARSE => self.osc1_coarse.set_target(value),
            p::OSC1_FINE => self.osc1_fine.set_target(value),
            p::OSC1_PULSE_WIDTH => self.osc1_pulse_width.set_target(value),
            p::OSC1_LEVEL => self.osc1_level_db.set_target(value),
            p::OSC2_COARSE => self.osc2_coarse.set_target(value),
            p::OSC2_FINE => self.osc2_fine.set_target(value),
            p::OSC2_PULSE_WIDTH => self.osc2_pulse_width.set_target(value),
            p::OSC2_LEVEL => self.osc2_level_db.set_target(value),
            p::SUB_LEVEL => self.sub_level_db.set_target(value),
            p::NOISE_LEVEL => self.noise_level_db.set_target(value),
            p::FILTER_CUTOFF => self.filter_log2.set_target(value.max(1.0).log2()),
            p::FILTER_RESONANCE => self.filter_res.set_target(value),
            p::FILTER_KEY_TRACK => self.filter_key.set_target(value),
            p::FILTER_ENV_AMOUNT => self.filter_env_amount.set_target(value),
            p::FILTER_ENV_ATTACK => self.filter_env_attack.set_target(value),
            p::FILTER_ENV_DECAY => self.filter_env_decay.set_target(value),
            p::FILTER_ENV_SUSTAIN => self.filter_env_sustain.set_target(value),
            p::FILTER_ENV_RELEASE => self.filter_env_release.set_target(value),
            p::AMP_ENV_ATTACK => self.amp_env_attack.set_target(value),
            p::AMP_ENV_DECAY => self.amp_env_decay.set_target(value),
            p::AMP_ENV_SUSTAIN => self.amp_env_sustain.set_target(value),
            p::AMP_ENV_RELEASE => self.amp_env_release.set_target(value),
            p::LFO_RATE => self.lfo_rate.set_target(value),
            p::LFO_PITCH_AMOUNT => self.lfo_pitch_amount.set_target(value),
            p::LFO_FILTER_AMOUNT => self.lfo_filter_amount.set_target(value),
            p::LFO_PWM_AMOUNT => self.lfo_pwm_amount.set_target(value),
            p::VOLUME => self.volume_db.set_target(value),
            p::VEL_TO_AMP => self.vel_to_amp.set_target(value),
            p::VEL_TO_FILTER => self.vel_to_filter.set_target(value),
            p::AT_TO_AMP => self.at_to_amp.set_target(value),
            p::AT_TO_FILTER => self.at_to_filter.set_target(value),
            p::UNISON_SPREAD => self.unison_spread.set_target(value),
            p::GLIDE => {
                if value <= 0.0 || self.glide.current() <= 0.0 {
                    self.glide.reset(value);
                } else {
                    self.glide.set_target(value);
                }
            }
            p::PITCH_BEND_RANGE => self.pitch_bend_range.set_target(value),
            _ => {}
        }
    }
}

/// A key held on Mono's last-note-priority stack.
#[derive(Debug, Clone, Copy)]
struct MonoHeld {
    key: u8,
    velocity: f32,
}

impl MonoHeld {
    const EMPTY: Self = Self { key: 0, velocity: 0.0 };
}

/// The Uni8 instrument.
pub struct Uni8 {
    params: ParamBank<COUNT>,
    sample_rate: f64,
    voices: [Voice; MAX_VOICES],
    next_seq: i64,
    sustain: bool,
    mono_stack: [MonoHeld; MONO_STACK],
    mono_count: usize,
    lfo_phase: f64,
    lfo_resync: bool,
    beat: f64,
    last_pitch: Option<f64>,
    smooth: Smoothed,
    mode_gain: Smoother,
}

impl Default for Uni8 {
    fn default() -> Self {
        Self::new()
    }
}

impl Uni8 {
    /// A new device at the default sample rate.
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// A new device at `sample_rate`, refusing an unsupported rate. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    fn at(sample_rate: f64) -> Self {
        let params = ParamBank::new(&PARAMS);
        let smooth = Smoothed::new(&params, sample_rate);
        let voice_ramp = Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate);
        let mut device = Self {
            params,
            sample_rate,
            voices: std::array::from_fn(|slot| Voice::at(slot, voice_ramp)),
            next_seq: 0,
            sustain: false,
            mono_stack: [MonoHeld::EMPTY; MONO_STACK],
            mono_count: 0,
            lfo_phase: 0.0,
            lfo_resync: false,
            beat: 0.0,
            last_pitch: None,
            smooth,
            mode_gain: Smoother::new(1.0, Smoother::ramp_frames(MODE_GAIN_SECONDS, sample_rate)),
        };
        device.reset();
        device
    }

    /// Ordinary note event entry point.
    pub fn event(&mut self, event: NoteEvent) {
        Device::event(self, event);
    }

    #[inline]
    fn choice(&self, index: usize) -> usize {
        self.params.get(index).round().max(0.0) as usize
    }

    #[inline]
    fn on(&self, index: usize) -> bool {
        self.params.on(index)
    }

    fn glide_seconds(&self) -> f64 {
        let glide = f64::from(self.smooth.glide.current());
        if glide.is_finite() { glide.clamp(0.0, 2.0) } else { 0.0 }
    }

    fn unison_spread(&self) -> f64 {
        let spread = f64::from(self.smooth.unison_spread.current());
        if spread.is_finite() { spread.clamp(0.0, 1.0) } else { 0.0 }
    }

    fn voice_mode(&self) -> usize {
        self.choice(p::VOICE_MODE).min(params::VOICE_MODES.len() - 1)
    }

    fn lfo_shape(&self) -> ModShape {
        match self.choice(p::LFO_WAVE) {
            1 => ModShape::Triangle,
            2 => ModShape::SawUp,
            3 => ModShape::Square,
            4 => ModShape::SampleHold,
            _ => ModShape::Sine,
        }
    }

    fn lfo_beats_per_cycle(&self) -> f64 {
        let index = self.choice(p::LFO_SYNCED_RATE).min(params::LFO_SYNC_BEATS.len() - 1);
        params::LFO_SYNC_BEATS.get(index).copied().unwrap_or(1.0)
    }

    fn choose_slot(&self, taken: &[usize]) -> usize {
        if let Some(index) = (0..MAX_VOICES).find(|&index| !taken.contains(&index) && !self.voices[index].active) {
            return index;
        }
        (0..MAX_VOICES)
            .filter(|&index| !taken.contains(&index) && self.voices[index].active)
            .min_by_key(|&index| (self.voices[index].seq, index))
            .unwrap_or(0)
    }

    fn mono_index(&self, key: u8) -> Option<usize> {
        self.mono_stack[..self.mono_count].iter().rposition(|held| held.key == key)
    }

    fn mono_remove_at(&mut self, index: usize) {
        if index < self.mono_count {
            self.mono_stack.copy_within(index + 1..self.mono_count, index);
            self.mono_count -= 1;
            self.mono_stack[self.mono_count] = MonoHeld::EMPTY;
        }
    }

    fn mono_push(&mut self, held: MonoHeld) {
        if self.mono_count >= self.mono_stack.len() {
            self.mono_remove_at(0);
        }
        if let Some(slot) = self.mono_stack.get_mut(self.mono_count) {
            *slot = held;
            self.mono_count += 1;
        }
    }

    fn start_mono_voice(&mut self, key: u8, velocity: f32, seq: i64, glide: f64, previous_pitch: Option<f64>) {
        let slot = (0..MAX_VOICES)
            .find(|&index| self.voices[index].active && self.voices[index].is_held())
            .or_else(|| (0..MAX_VOICES).find(|&index| self.voices[index].active))
            .or_else(|| (0..MAX_VOICES).find(|&index| !self.voices[index].active))
            .unwrap_or(0);
        for (index, voice) in self.voices.iter_mut().enumerate() {
            if index != slot && voice.active {
                voice.down = false;
                voice.sustained = false;
                voice.release();
            }
        }
        let from = match previous_pitch {
            Some(pitch) if glide > 0.0 && pitch.is_finite() => {
                let current = self.voices[slot].pitch_now;
                if self.voices[slot].active && current.is_finite() { current } else { pitch }
            }
            _ => f64::from(key),
        };
        self.voices[slot].trigger(key, velocity, seq, 0.0, 0.0, 0.0, from, glide, None);
    }

    fn retune_mono_voices(&mut self, key: u8, velocity: f32, glide: f64) -> bool {
        let mut found = false;
        for voice in &mut self.voices {
            if voice.active && voice.down {
                voice.retune(key, velocity, glide);
                found = true;
            }
        }
        found
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        if key > 127 {
            return;
        }
        if !velocity.is_finite() {
            return;
        }
        let velocity = velocity.clamp(0.0, 1.0);
        if velocity <= 0.0 {
            self.note_off(key);
            return;
        }
        let mode = self.voice_mode();
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let glide = self.glide_seconds();
        let previous_pitch = self.last_pitch;
        self.last_pitch = Some(f64::from(key));

        match mode {
            1 => {
                let overlapping = self.mono_count > 0;
                if let Some(index) = self.mono_index(key) {
                    self.mono_remove_at(index);
                }
                self.mono_push(MonoHeld { key, velocity });
                let glide_time = if glide > 0.0 { glide } else { 0.0 };
                if overlapping && self.on(p::LEGATO) && self.retune_mono_voices(key, velocity, glide_time) {
                    return;
                }
                self.start_mono_voice(key, velocity, seq, glide, previous_pitch);
            }
            2 => {
                let spread = self.unison_spread();
                let mut taken = [usize::MAX; UNISON_VOICES];
                for layer in 0..UNISON_VOICES {
                    let chosen = self.choose_slot(&taken[..layer]);
                    taken[layer] = chosen;
                    let (pan, detune_cents, phase_offset) = unison_layout(layer, spread);
                    let from = match previous_pitch {
                        Some(pitch) if glide > 0.0 && pitch.is_finite() => {
                            let current = self.voices[chosen].pitch_now;
                            if self.voices[chosen].active && current.is_finite() { current } else { pitch }
                        }
                        _ => f64::from(key),
                    };
                    self.voices[chosen].trigger(
                        key,
                        velocity,
                        seq,
                        pan,
                        detune_cents,
                        phase_offset,
                        from,
                        glide,
                        Some(layer),
                    );
                }
            }
            _ => {
                let slot = self.choose_slot(&[]);
                self.voices[slot].trigger(key, velocity, seq, 0.0, 0.0, 0.0, f64::from(key), 0.0, None);
            }
        }
    }

    fn note_off(&mut self, key: u8) {
        if key > 127 {
            return;
        }
        if self.voice_mode() == 1 {
            self.mono_note_off(key);
            return;
        }
        let sustain = self.sustain;
        for voice in &mut self.voices {
            if voice.active && voice.key == key && voice.down {
                voice.down = false;
                if sustain {
                    voice.sustained = true;
                } else {
                    voice.sustained = false;
                    voice.release();
                }
            }
        }
    }

    fn mono_note_off(&mut self, key: u8) {
        let sustain = self.sustain;
        let Some(index) = self.mono_index(key) else {
            // A voice started before switching into Mono is not on the stack; release it by key.
            for voice in &mut self.voices {
                if voice.active && voice.key == key && voice.down {
                    voice.down = false;
                    if sustain {
                        voice.sustained = true;
                    } else {
                        voice.sustained = false;
                        voice.release();
                    }
                }
            }
            return;
        };
        let was_current = index + 1 == self.mono_count;
        self.mono_remove_at(index);
        if !was_current {
            return;
        }
        if self.mono_count > 0 {
            let next = self.mono_stack[self.mono_count - 1];
            self.last_pitch = Some(f64::from(next.key));
            let glide = self.glide_seconds();
            if !self.retune_mono_voices(next.key, next.velocity, glide) {
                let seq = self.next_seq;
                self.next_seq = self.next_seq.saturating_add(1);
                self.start_mono_voice(next.key, next.velocity, seq, 0.0, None);
            }
        } else if sustain {
            for voice in &mut self.voices {
                if voice.active && voice.down {
                    voice.down = false;
                    voice.sustained = true;
                }
            }
        } else {
            for voice in &mut self.voices {
                if voice.active && voice.is_held() {
                    voice.down = false;
                    voice.sustained = false;
                    voice.release();
                }
            }
        }
    }

    fn set_sustain(&mut self, down: bool) {
        if down {
            self.sustain = true;
            return;
        }
        let was = self.sustain;
        self.sustain = false;
        if was {
            for voice in &mut self.voices {
                if voice.sustained && !voice.down {
                    voice.sustained = false;
                    voice.release();
                }
            }
        }
    }

    fn all_notes_off(&mut self) {
        self.sustain = false;
        self.mono_count = 0;
        for voice in &mut self.voices {
            if voice.is_held() {
                voice.down = false;
                voice.sustained = false;
                voice.release();
            }
        }
    }

    fn flush(&mut self) {
        self.sustain = false;
        self.mono_count = 0;
        for voice in &mut self.voices {
            voice.silence();
        }
    }

    fn build_frame(&mut self, lfo_value: f64) -> FrameParams {
        let raw = *self.params.values();
        let choice = |index: usize| raw.get(index).copied().unwrap_or(0.0).round().max(0.0) as usize;
        let osc1_wave = OscWave::at(choice(p::OSC1_WAVE));
        let osc2_wave = OscWave::at(choice(p::OSC2_WAVE));
        let sub_wave = SubWave::at(choice(p::SUB_WAVE));
        let filter_kind = match choice(p::FILTER_MODE) {
            1 => FilterKind::BandPass,
            2 => FilterKind::HighPass,
            _ => FilterKind::LowPass,
        };
        let osc1_coarse = f64::from(self.smooth.osc1_coarse.next_value());
        let osc1_fine = f64::from(self.smooth.osc1_fine.next_value());
        let osc1_pulse_width = f64::from(self.smooth.osc1_pulse_width.next_value());
        let osc1_level = amplitude_db(f64::from(self.smooth.osc1_level_db.next_value()));
        let osc2_coarse = f64::from(self.smooth.osc2_coarse.next_value());
        let osc2_fine = f64::from(self.smooth.osc2_fine.next_value());
        let osc2_pulse_width = f64::from(self.smooth.osc2_pulse_width.next_value());
        let osc2_level = amplitude_db(f64::from(self.smooth.osc2_level_db.next_value()));
        let sub_level = amplitude_db(f64::from(self.smooth.sub_level_db.next_value()));
        let noise_level = amplitude_db(f64::from(self.smooth.noise_level_db.next_value()));
        let filter_log2 = f64::from(self.smooth.filter_log2.next_value());
        let filter_res = f64::from(self.smooth.filter_res.next_value());
        let filter_key = f64::from(self.smooth.filter_key.next_value());
        let filter_env_amount = f64::from(self.smooth.filter_env_amount.next_value());
        let filter_env_attack = f64::from(self.smooth.filter_env_attack.next_value());
        let filter_env_decay = f64::from(self.smooth.filter_env_decay.next_value());
        let filter_env_sustain = f64::from(self.smooth.filter_env_sustain.next_value());
        let filter_env_release = f64::from(self.smooth.filter_env_release.next_value());
        let amp_env_attack = f64::from(self.smooth.amp_env_attack.next_value());
        let amp_env_decay = f64::from(self.smooth.amp_env_decay.next_value());
        let amp_env_sustain = f64::from(self.smooth.amp_env_sustain.next_value());
        let amp_env_release = f64::from(self.smooth.amp_env_release.next_value());
        let lfo_pitch_amount = f64::from(self.smooth.lfo_pitch_amount.next_value()) * LFO_PITCH_SEMITONES;
        let lfo_filter_amount = f64::from(self.smooth.lfo_filter_amount.next_value()) * LFO_FILTER_OCTAVES;
        let lfo_pwm_amount = f64::from(self.smooth.lfo_pwm_amount.next_value());
        let volume = amplitude_db(f64::from(self.smooth.volume_db.next_value()));
        let vel_to_amp = f64::from(self.smooth.vel_to_amp.next_value());
        let vel_to_filter = f64::from(self.smooth.vel_to_filter.next_value());
        let at_to_amp = f64::from(self.smooth.at_to_amp.next_value());
        let at_to_filter = f64::from(self.smooth.at_to_filter.next_value());
        let pitch_bend = f64::from(self.smooth.pitch_bend.next_value());
        let pressure = f64::from(self.smooth.pressure.next_value());
        let pitch_bend_range = f64::from(self.smooth.pitch_bend_range.next_value());
        let pitch_bend_semitones = pitch_bend * pitch_bend_range;
        let glide_seconds = f64::from(self.smooth.glide.next_value());
        let unison_spread = f64::from(self.smooth.unison_spread.next_value());
        FrameParams {
            sample_rate: self.sample_rate,
            osc1_wave,
            osc2_wave,
            osc1_semitones: osc1_coarse + osc1_fine / 100.0,
            osc2_semitones: osc2_coarse + osc2_fine / 100.0,
            osc1_pulse_width,
            osc2_pulse_width,
            osc1_level,
            osc2_level,
            sub_wave,
            sub_level,
            noise_level,
            filter_kind,
            filter_log2,
            filter_res,
            filter_key,
            filter_env_amount,
            filter_env: [filter_env_attack, filter_env_decay, filter_env_sustain, filter_env_release],
            amp_env: [amp_env_attack, amp_env_decay, amp_env_sustain, amp_env_release],
            lfo_value,
            lfo_pitch_amount,
            lfo_filter_amount,
            lfo_pwm_amount,
            unison_spread,
            glide_seconds,
            pitch_bend_semitones,
            pressure,
            volume,
            vel_to_amp,
            vel_to_filter,
            at_to_amp,
            at_to_filter,
        }
    }
}

fn amplitude_db(db: f64) -> f64 {
    if db.is_finite() && db > SILENCE_DB { 10.0f64.powf(db / 20.0) } else { 0.0 }
}

fn soft_limit(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        let a = x.abs();
        if a <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()) }
    }
}

impl Device for Uni8 {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;
        self.smooth.set_ramp(Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate));
        self.mode_gain.set_ramp(Smoother::ramp_frames(MODE_GAIN_SECONDS, sample_rate));
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        let sample_rate =
            if self.sample_rate.is_finite() && self.sample_rate > 0.0 { self.sample_rate } else { DEFAULT_SAMPLE_RATE };
        let voice_ramp = Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate);
        self.voices = std::array::from_fn(|slot| Voice::at(slot, voice_ramp));
        self.next_seq = 0;
        self.sustain = false;
        self.mono_stack = [MonoHeld::EMPTY; MONO_STACK];
        self.mono_count = 0;
        self.lfo_phase = 0.0;
        self.lfo_resync = false;
        self.beat = 0.0;
        self.last_pitch = None;
        self.smooth.snap(&self.params);
        self.mode_gain.reset(mode_gain(self.voice_mode()) as f32);
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let previous = (index == p::LFO_SYNC || index == p::LFO_SYNCED_RATE).then(|| self.params.get(index));
        let old_mode = (index == p::VOICE_MODE).then(|| self.voice_mode());
        let Some(value) = self.params.set(index, value) else { return };
        if previous.is_some_and(|previous| previous != value) {
            self.lfo_resync = true;
        }
        if index == p::VOICE_MODE {
            let mode = self.voice_mode();
            if old_mode.is_some_and(|old| old != mode) {
                self.mono_count = 0;
                self.last_pitch = None;
            }
            self.mode_gain.set_target(mode_gain(mode) as f32);
        }
        self.smooth.target(index, value);
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        let tempo = context.tempo_or_default();
        let beats_per_second = tempo / 60.0;
        let sample_rate =
            if self.sample_rate.is_finite() && self.sample_rate > 0.0 { self.sample_rate } else { DEFAULT_SAMPLE_RATE };
        let sync = self.on(p::LFO_SYNC);
        let beats_per_cycle = self.lfo_beats_per_cycle();
        let lfo_shape = self.lfo_shape();
        if sync && context.playing && context.beat.is_finite() && context.beat.abs() <= 1.0e12 {
            let jump = (context.beat - self.beat).abs();
            if self.lfo_resync || !self.beat.is_finite() || jump > 1e-3 {
                self.beat = context.beat;
                self.lfo_phase = (context.beat / beats_per_cycle).rem_euclid(1.0);
                self.lfo_resync = false;
            }
        }
        let beat_step = beats_per_second / sample_rate;
        let synced_hz = beats_per_second / beats_per_cycle;
        for frame in buffer.as_chunks_mut::<2>().0 {
            let free_rate = f64::from(self.smooth.lfo_rate.next_value());
            let lfo_hz = if sync {
                synced_hz
            } else if free_rate.is_finite() {
                free_rate.clamp(0.02, 40.0)
            } else {
                5.0
            };
            let lfo_step = if lfo_hz.is_finite() { (lfo_hz / sample_rate).max(0.0) } else { 0.0 };
            self.lfo_phase += lfo_step;
            if !self.lfo_phase.is_finite() || self.lfo_phase >= MAX_LFO_CYCLES {
                self.lfo_phase = 0.0;
            }
            self.beat += beat_step;
            if !self.beat.is_finite() {
                self.beat = 0.0;
            }
            let lfo_raw = suhina_dsp::lfo::mod_wave(lfo_shape, self.lfo_phase, LFO_SEED);
            let lfo_value = if lfo_raw.is_finite() { lfo_raw.clamp(-1.0, 1.0) } else { 0.0 };
            let params = self.build_frame(lfo_value);
            let mut left = 0.0;
            let mut right = 0.0;
            for voice in &mut self.voices {
                if voice.active {
                    let out = voice.render(&params);
                    left += out[0];
                    right += out[1];
                }
            }
            let gain = f64::from(self.mode_gain.next_value());
            frame[0] = soft_limit(left * gain) as f32;
            frame[1] = soft_limit(right * gain) as f32;
        }
    }

    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::On { key, velocity } if key <= 127 && velocity.is_finite() => {
                if velocity <= 0.0 {
                    self.note_off(key);
                } else {
                    self.note_on(key, velocity.clamp(0.0, 1.0));
                }
            }
            NoteEvent::Off { key, .. } if key <= 127 => self.note_off(key),
            NoteEvent::Controller { number, value } if value.is_finite() => {
                let value = value.clamp(0.0, 1.0);
                match number {
                    controller::SUSTAIN => self.set_sustain(value >= 0.5),
                    120 => self.flush(),
                    123 => self.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.smooth.pitch_bend.set_target(value.clamp(-1.0, 1.0));
            }
            NoteEvent::Pressure(value) if value.is_finite() => {
                self.smooth.pressure.set_target(value.clamp(0.0, 1.0));
            }
            NoteEvent::AllNotesOff => self.all_notes_off(),
            _ => {}
        }
    }
}

/// The Unison attenuation in decibels, exposed for tests and tuning.
pub const UNISON_COMPENSATION_DB: f64 = UNISON_GAIN_DB;

#[cfg(test)]
fn active_voice_count(device: &Uni8) -> usize {
    device.voices.iter().filter(|line| line.active).count()
}
