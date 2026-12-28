// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Subtractive: Suhina's native subtractive synthesizer (docs/spec/subtractive.md).
//!
//! Two oscillators, a sub oscillator and white noise run into a switchable 12 dB/octave low-pass,
//! 24 dB/octave low-pass, high-pass, band-pass or notch filter and a non-resonant high-pass filter
//! with gain-staged saturation, amplitude and modulation envelopes, a cycling envelope, two LFOs,
//! local modulation slots and a three-row matrix, four voice modes, per-voice variation, loudness
//! compensation and identified per-note expression.
//! Everything is per-sample and allocation-free in the real-time path.

mod panel;
pub mod params;
mod voice;

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, NoteEvent, NoteExpressionState,
    NoteInstanceDevice, NoteInstanceDispatchError, NoteInstanceEvent, NoteInstanceId, NoteLifetimes, ParamBank,
    ProcessContext, Role, check_sample_rate, controller,
};
use suhina_dsp::Smoother;
use suhina_dsp::lfo::ModShape;
use suhina_dsp::oscillator::Waveform;
use suhina_dsp::synth_filter::FilterKind;

use crate::params::{COUNT, PARAMS, p};
use crate::voice::{
    FrameParams, Rate, Voice, VoiceRole, frequency_from_semitones, noise_seed, rate_frequency, sync_beats, voice_layout,
};

pub use crate::panel::layout;

/// The instrument's static description.
pub static INFO: DeviceInfo = DeviceInfo::new("subtractive", "Subtractive", Role::Instrument, &PARAMS);

/// Maximum number of voice slots.
pub const MAX_VOICES: usize = 32;
/// Maximum number of identified occurrences whose lifetimes are tracked.
const MAX_INSTANCES: usize = 64;
/// Smoothing ramp for continuous performance controls.
const SMOOTH_SECONDS: f64 = 0.006;

/// Continuous controls that are smoothed so edits do not click.
struct Smoothed {
    osc1_shape: Smoother,
    osc1_shape_mod_amount: Smoother,
    osc1_gain_db: Smoother,
    osc2_detune: Smoother,
    osc2_gain_db: Smoother,
    noise_gain_db: Smoother,
    sub_gain_db: Smoother,
    filter_freq_log2: Smoother,
    filter_res: Smoother,
    filter_hp_log2: Smoother,
    variation: Smoother,
    volume_db: Smoother,
    vel_to_vol: Smoother,
    mono_thickness: Smoother,
    stereo_spread: Smoother,
    unison_strength: Smoother,
}

impl Smoothed {
    fn new(params: &ParamBank<COUNT>, sample_rate: f64) -> Self {
        let ramp = Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate);
        let at = |index: usize| params.get(index) as f32;
        let log = |index: usize| (params.get(index).max(1.0)).log2() as f32;
        Self {
            osc1_shape: Smoother::new(at(p::OSC1_SHAPE), ramp),
            osc1_shape_mod_amount: Smoother::new(at(p::OSC1_SHAPE_MOD_AMOUNT), ramp),
            osc1_gain_db: Smoother::new(at(p::OSC1_GAIN), ramp),
            osc2_detune: Smoother::new(at(p::OSC2_DETUNE), ramp),
            osc2_gain_db: Smoother::new(at(p::OSC2_GAIN), ramp),
            noise_gain_db: Smoother::new(at(p::NOISE_GAIN), ramp),
            sub_gain_db: Smoother::new(at(p::SUB_GAIN), ramp),
            filter_freq_log2: Smoother::new(log(p::FILTER_FREQ), ramp),
            filter_res: Smoother::new(at(p::FILTER_RES), ramp),
            filter_hp_log2: Smoother::new(log(p::FILTER_HP), ramp),
            variation: Smoother::new(at(p::VARIATION), ramp),
            volume_db: Smoother::new(at(p::VOLUME), ramp),
            vel_to_vol: Smoother::new(at(p::VEL_TO_VOL), ramp),
            mono_thickness: Smoother::new(at(p::MONO_THICKNESS), ramp),
            stereo_spread: Smoother::new(at(p::STEREO_SPREAD), ramp),
            unison_strength: Smoother::new(at(p::UNISON_STRENGTH), ramp),
        }
    }

    fn set_ramp(&mut self, frames: u32) {
        self.osc1_shape.set_ramp(frames);
        self.osc1_shape_mod_amount.set_ramp(frames);
        self.osc1_gain_db.set_ramp(frames);
        self.osc2_detune.set_ramp(frames);
        self.osc2_gain_db.set_ramp(frames);
        self.noise_gain_db.set_ramp(frames);
        self.sub_gain_db.set_ramp(frames);
        self.filter_freq_log2.set_ramp(frames);
        self.filter_res.set_ramp(frames);
        self.filter_hp_log2.set_ramp(frames);
        self.variation.set_ramp(frames);
        self.volume_db.set_ramp(frames);
        self.vel_to_vol.set_ramp(frames);
        self.mono_thickness.set_ramp(frames);
        self.stereo_spread.set_ramp(frames);
        self.unison_strength.set_ramp(frames);
    }

    fn snap(&mut self, params: &ParamBank<COUNT>) {
        let at = |index: usize| params.get(index) as f32;
        let log = |index: usize| params.get(index).max(1.0).log2() as f32;
        self.osc1_shape.reset(at(p::OSC1_SHAPE));
        self.osc1_shape_mod_amount.reset(at(p::OSC1_SHAPE_MOD_AMOUNT));
        self.osc1_gain_db.reset(at(p::OSC1_GAIN));
        self.osc2_detune.reset(at(p::OSC2_DETUNE));
        self.osc2_gain_db.reset(at(p::OSC2_GAIN));
        self.noise_gain_db.reset(at(p::NOISE_GAIN));
        self.sub_gain_db.reset(at(p::SUB_GAIN));
        self.filter_freq_log2.reset(log(p::FILTER_FREQ));
        self.filter_res.reset(at(p::FILTER_RES));
        self.filter_hp_log2.reset(log(p::FILTER_HP));
        self.variation.reset(at(p::VARIATION));
        self.volume_db.reset(at(p::VOLUME));
        self.vel_to_vol.reset(at(p::VEL_TO_VOL));
        self.mono_thickness.reset(at(p::MONO_THICKNESS));
        self.stereo_spread.reset(at(p::STEREO_SPREAD));
        self.unison_strength.reset(at(p::UNISON_STRENGTH));
    }

    fn target(&mut self, index: usize, value: f64) {
        let value = value as f32;
        match index {
            p::OSC1_SHAPE => self.osc1_shape.set_target(value),
            p::OSC1_SHAPE_MOD_AMOUNT => self.osc1_shape_mod_amount.set_target(value),
            p::OSC1_GAIN => self.osc1_gain_db.set_target(value),
            p::OSC2_DETUNE => self.osc2_detune.set_target(value),
            p::OSC2_GAIN => self.osc2_gain_db.set_target(value),
            p::NOISE_GAIN => self.noise_gain_db.set_target(value),
            p::SUB_GAIN => self.sub_gain_db.set_target(value),
            p::FILTER_FREQ => self.filter_freq_log2.set_target(value.max(1.0).log2()),
            p::FILTER_RES => self.filter_res.set_target(value),
            p::FILTER_HP => self.filter_hp_log2.set_target(value.max(1.0).log2()),
            p::VARIATION => self.variation.set_target(value),
            p::VOLUME => self.volume_db.set_target(value),
            p::VEL_TO_VOL => self.vel_to_vol.set_target(value),
            p::MONO_THICKNESS => self.mono_thickness.set_target(value),
            p::STEREO_SPREAD => self.stereo_spread.set_target(value),
            p::UNISON_STRENGTH => self.unison_strength.set_target(value),
            _ => {}
        }
    }
}

/// The arguments for starting one voice slot.
#[derive(Debug, Clone, Copy)]
struct VoiceStart {
    slot: usize,
    key: u8,
    velocity: f32,
    seq: i64,
    pan: f32,
    level: f32,
    detune_cents: f64,
    phase_offset: f64,
    role: VoiceRole,
    instance: Option<(NoteInstanceId, NoteExpressionState)>,
}

/// How many held notes Mono's last-note-priority stack can remember: every ordinary key,
/// plus up to one entry per live identified occurrence.
const MONO_STACK: usize = 128 + MAX_INSTANCES;

/// A held note on Mono's last-note-priority stack: an ordinary key, or an identified
/// occurrence with its own expression state.
#[derive(Debug, Clone, Copy)]
struct MonoHeld {
    key: u8,
    velocity: f32,
    instance: Option<NoteInstanceId>,
    expression: NoteExpressionState,
}

impl MonoHeld {
    const EMPTY: Self = Self { key: 0, velocity: 0.0, instance: None, expression: NoteExpressionState::NEUTRAL };

    fn ordinary(key: u8, velocity: f32) -> Self {
        Self { key, velocity, instance: None, expression: NoteExpressionState::NEUTRAL }
    }

    fn identified(id: NoteInstanceId, key: u8, velocity: f32, expression: NoteExpressionState) -> Self {
        Self { key, velocity, instance: Some(id), expression }
    }
}

/// The Subtractive instrument.
pub struct Subtractive {
    params: ParamBank<COUNT>,
    sample_rate: f64,
    voices: [Voice; MAX_VOICES],
    next_seq: i64,
    sustain: bool,
    mod_wheel: f64,
    pressure: f64,
    pitch_bend: f64,
    mono_order: [MonoHeld; MONO_STACK],
    mono_count: usize,
    free_lfo_phase: f64,
    free_lfo2_phase: f64,
    beat: f64,
    peaks: [f32; 2],
    active_voices: f32,
    lifetimes: NoteLifetimes<MAX_INSTANCES>,
    live_ids: [Option<NoteInstanceId>; MAX_INSTANCES],
    smooth: Smoothed,
    last_mode: usize,
}

impl Default for Subtractive {
    fn default() -> Self {
        Self::new()
    }
}

impl Subtractive {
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
        Self {
            params,
            sample_rate,
            voices: std::array::from_fn(Voice::at),
            next_seq: 0,
            sustain: false,
            mod_wheel: 0.0,
            pressure: 0.0,
            pitch_bend: 0.0,
            mono_order: [MonoHeld::EMPTY; MONO_STACK],
            mono_count: 0,
            free_lfo_phase: 0.0,
            free_lfo2_phase: 0.0,
            beat: 0.0,
            peaks: [-100.0; 2],
            active_voices: 0.0,
            lifetimes: NoteLifetimes::default(),
            live_ids: [None; MAX_INSTANCES],
            smooth,
            last_mode: 0,
        }
    }

    /// Ordinary note event entry point; identified callers use [`NoteInstanceDevice`].
    pub fn event(&mut self, event: NoteEvent) {
        Device::event(self, event);
    }

    #[inline]
    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    #[inline]
    fn choice(&self, index: usize) -> usize {
        self.params.get(index).round().max(0.0) as usize
    }

    #[inline]
    fn on(&self, index: usize) -> bool {
        self.params.on(index)
    }

    fn voice_budget(&self) -> usize {
        let index = self.choice(p::VOICES).min(params::VOICE_COUNT_VALUES.len() - 1);
        params::VOICE_COUNT_VALUES.get(index).copied().unwrap_or(16).clamp(4, MAX_VOICES)
    }

    fn voice_mode(&self) -> usize {
        self.choice(p::VOICE_MODE).min(params::VOICE_MODES.len() - 1)
    }

    fn build_frame(&mut self, beats_per_second: f64) -> FrameParams {
        let raw = *self.params.values();
        let value = |index: usize| raw.get(index).copied().unwrap_or(0.0);
        let choice = |index: usize| raw.get(index).copied().unwrap_or(0.0).round().max(0.0) as usize;
        let on = |index: usize| raw.get(index).copied().unwrap_or(0.0) >= 0.5;
        let wave1 = Waveform::osc1(choice(p::OSC1_WAVE).min(params::OSC1_WAVES.len() - 1)).unwrap_or(Waveform::Saw);
        let wave2 = Waveform::osc2(choice(p::OSC2_WAVE).min(params::OSC2_WAVES.len() - 1)).unwrap_or(Waveform::Saw);
        let shape = f64::from(self.smooth.osc1_shape.next_value());
        let shape_mod_amount = f64::from(self.smooth.osc1_shape_mod_amount.next_value());
        let osc1_gain = f64::from(self.smooth.osc1_gain_db.next_value());
        let osc2_detune = f64::from(self.smooth.osc2_detune.next_value());
        let osc2_gain = f64::from(self.smooth.osc2_gain_db.next_value());
        let noise_gain = f64::from(self.smooth.noise_gain_db.next_value());
        let sub_gain = f64::from(self.smooth.sub_gain_db.next_value());
        let filter_freq_log2 = f64::from(self.smooth.filter_freq_log2.next_value());
        let filter_res = f64::from(self.smooth.filter_res.next_value());
        let filter_hp_log2 = f64::from(self.smooth.filter_hp_log2.next_value());
        let variation = f64::from(self.smooth.variation.next_value());
        let volume_db = f64::from(self.smooth.volume_db.next_value());
        let vel_to_vol = f64::from(self.smooth.vel_to_vol.next_value());
        let mono_thickness = f64::from(self.smooth.mono_thickness.next_value());
        let stereo_spread = f64::from(self.smooth.stereo_spread.next_value());
        let unison_strength = f64::from(self.smooth.unison_strength.next_value());
        let filter_kind = FilterKind::from_index(choice(p::FILTER_TYPE)).unwrap_or(FilterKind::LowPass);
        let lfo_wave =
            ModShape::from_index(choice(p::LFO_WAVE).min(params::LFO_WAVES.len() - 1)).unwrap_or(ModShape::Sine);
        let lfo_rate = value(p::LFO_RATE);
        let lfo_ratio = value(p::LFO_RATIO);
        let lfo_time = value(p::LFO_TIME);
        let lfo_beats = sync_beats(choice(p::LFO_SYNC).min(params::SYNC_NAMES.len() - 1));
        let env2_beats = sync_beats(choice(p::ENV2_SYNC).min(params::SYNC_NAMES.len() - 1));
        let lfo_rate_mode = choice(p::LFO_RATE_MODE).min(3);
        let lfo2_wave =
            ModShape::from_index(choice(p::LFO2_WAVE).min(params::LFO_WAVES.len() - 1)).unwrap_or(ModShape::Sine);
        let lfo2_rate = value(p::LFO2_RATE);
        let lfo2_ratio = value(p::LFO2_RATIO);
        let lfo2_time = value(p::LFO2_TIME);
        let lfo2_beats = sync_beats(choice(p::LFO2_SYNC).min(params::SYNC_NAMES.len() - 1));
        let lfo2_rate_mode = choice(p::LFO2_RATE_MODE).min(3);
        // Advance free-running LFO phases for new notes with Retrigger off.
        let transpose_hz = frequency_from_semitones(60.0 + value(p::TRANSPOSE));
        if !lfo_wave.is_one_shot() {
            let choice = Rate::new(lfo_rate_mode, lfo_rate, lfo_ratio, lfo_time, lfo_beats);
            let note_hz = if lfo_rate_mode == 1 { transpose_hz } else { 0.0 };
            let hz = rate_frequency(&choice, note_hz, beats_per_second, self.sample_rate);
            self.free_lfo_phase = (self.free_lfo_phase + (hz / self.sample_rate).max(0.0)).rem_euclid(1.0);
        }
        if !lfo2_wave.is_one_shot() {
            let choice = Rate::new(lfo2_rate_mode, lfo2_rate, lfo2_ratio, lfo2_time, lfo2_beats);
            let note_hz = if lfo2_rate_mode == 1 { transpose_hz } else { 0.0 };
            let hz = rate_frequency(&choice, note_hz, beats_per_second, self.sample_rate);
            self.free_lfo2_phase = (self.free_lfo2_phase + (hz / self.sample_rate).max(0.0)).rem_euclid(1.0);
        }
        FrameParams {
            sample_rate: self.sample_rate,
            beats_per_second,
            osc1_on: on(p::OSC1_ON),
            osc1_wave: wave1,
            osc1_oct: value(p::OSC1_OCT),
            osc1_shape: shape,
            osc1_shape_mod_src: choice(p::OSC1_SHAPE_MOD_SRC).min(params::SOURCES.len() - 1),
            osc1_shape_mod_amount: shape_mod_amount,
            osc1_gain_db: osc1_gain,
            osc1_to_filter: on(p::OSC1_TO_FILTER),
            osc2_on: on(p::OSC2_ON),
            osc2_wave: wave2,
            osc2_oct: value(p::OSC2_OCT),
            osc2_detune,
            osc2_gain_db: osc2_gain,
            osc2_to_filter: on(p::OSC2_TO_FILTER),
            noise_on: on(p::NOISE_ON),
            noise_gain_db: noise_gain,
            noise_to_filter: on(p::NOISE_TO_FILTER),
            sub_on: on(p::SUB_ON),
            sub_oct: value(p::SUB_OCT),
            sub_gain_db: sub_gain,
            sub_to_filter: on(p::SUB_TO_FILTER),
            pitch_mods: [
                (choice(p::PITCH_MOD1_SRC).min(params::SOURCES.len() - 1), value(p::PITCH_MOD1_AMOUNT)),
                (choice(p::PITCH_MOD2_SRC).min(params::SOURCES.len() - 1), value(p::PITCH_MOD2_AMOUNT)),
            ],
            filter_kind,
            filter_freq_log2,
            filter_res,
            filter_key: value(p::FILTER_KEY),
            filter_hp_log2,
            filter_mods: [
                (choice(p::FILTER_MOD1_SRC).min(params::SOURCES.len() - 1), value(p::FILTER_MOD1_AMOUNT)),
                (choice(p::FILTER_MOD2_SRC).min(params::SOURCES.len() - 1), value(p::FILTER_MOD2_AMOUNT)),
            ],
            env1: [value(p::ENV1_ATTACK), value(p::ENV1_DECAY), value(p::ENV1_SUSTAIN), value(p::ENV1_RELEASE)],
            env2: [value(p::ENV2_ATTACK), value(p::ENV2_DECAY), value(p::ENV2_SUSTAIN), value(p::ENV2_RELEASE)],
            env2_cycling: on(p::ENV2_CYCLING),
            env2_tilt: value(p::ENV2_TILT),
            env2_hold: value(p::ENV2_HOLD),
            env2_rate_mode: choice(p::ENV2_RATE_MODE).min(3),
            env2_rate: value(p::ENV2_RATE),
            env2_ratio: value(p::ENV2_RATIO),
            env2_time: value(p::ENV2_TIME),
            env2_beats,
            lfo_wave,
            lfo_rate_mode,
            lfo_rate,
            lfo_ratio,
            lfo_time,
            lfo_beats,
            lfo_on: on(p::LFO_ON),
            lfo_amount: value(p::LFO_AMOUNT),
            lfo_amount_mod_src: choice(p::LFO_AMOUNT_MOD_SRC).min(params::SOURCES.len() - 1),
            lfo_amount_mod_amount: value(p::LFO_AMOUNT_MOD_AMOUNT),
            lfo2_wave,
            lfo2_rate_mode,
            lfo2_rate,
            lfo2_ratio,
            lfo2_time,
            lfo2_beats,
            lfo2_on: on(p::LFO2_ON),
            lfo2_amount: value(p::LFO2_AMOUNT),
            lfo2_amount_mod_src: choice(p::LFO2_AMOUNT_MOD_SRC).min(params::SOURCES.len() - 1),
            lfo2_amount_mod_amount: value(p::LFO2_AMOUNT_MOD_AMOUNT),
            mods: [
                (
                    choice(p::MOD1_SRC).min(params::SOURCES.len() - 1),
                    choice(p::MOD1_DST).min(params::DESTINATIONS.len() - 1),
                    value(p::MOD1_AMOUNT),
                ),
                (
                    choice(p::MOD2_SRC).min(params::SOURCES.len() - 1),
                    choice(p::MOD2_DST).min(params::DESTINATIONS.len() - 1),
                    value(p::MOD2_AMOUNT),
                ),
                (
                    choice(p::MOD3_SRC).min(params::SOURCES.len() - 1),
                    choice(p::MOD3_DST).min(params::DESTINATIONS.len() - 1),
                    value(p::MOD3_AMOUNT),
                ),
            ],
            variation,
            variation_seed: choice(p::VARIATION_SEED).min(65_535) as u32,
            transpose: value(p::TRANSPOSE),
            pitch_bend_range: value(p::PB_RANGE),
            note_pb: on(p::NOTE_PB),
            volume_db,
            vel_to_vol,
            glide_seconds: value(p::GLIDE),
            mono_thickness,
            stereo_spread,
            unison_strength,
            mod_wheel: self.mod_wheel,
            pressure: self.pressure,
            pitch_bend: self.pitch_bend,
        }
    }

    /// Marks finished identified occurrences and retires their lifetimes. An occurrence stays
    /// active while any voice layer owns it, including zero-level retained Mono layers, or while
    /// it is held on Mono's last-note-priority stack beneath a newer note.
    fn finish_orphans(&mut self) {
        for slot in &mut self.live_ids {
            let Some(id) = *slot else { continue };
            let still_active = self.voices.iter().any(|v| v.instance == Some(id) && v.active)
                || self.mono_order[..self.mono_count].iter().any(|held| held.instance == Some(id));
            if !still_active {
                self.lifetimes.finish(id);
                *slot = None;
            }
        }
    }

    fn admit_instance(&mut self, id: NoteInstanceId) -> Result<usize, NoteInstanceDispatchError> {
        let free = self.live_ids.iter().position(Option::is_none).ok_or(NoteInstanceDispatchError::Capacity)?;
        self.lifetimes.admit(id)?;
        Ok(free)
    }

    fn choose_slot(&self, budget: usize, taken: &[usize]) -> usize {
        let budget = budget.clamp(1, MAX_VOICES);
        let is_taken = |index: usize| taken.contains(&index);
        let active = self.voices.iter().filter(|voice| voice.active).count();
        let inactive_taken = taken.iter().filter(|&&index| self.voices.get(index).is_some_and(|v| !v.active)).count();
        // An inactive slot first, while the new group's voices still fit within the budget. Slots
        // already taken by this note group count as active places when they were inactive.
        if active + inactive_taken < budget
            && let Some(index) = (0..MAX_VOICES).find(|&index| !is_taken(index) && !self.voices[index].active)
        {
            return index;
        }
        // Then the oldest released voice.
        if let Some(index) = (0..MAX_VOICES)
            .filter(|&index| !is_taken(index) && self.voices[index].active)
            .filter(|&index| !self.voices[index].down && !self.voices[index].sustained)
            .min_by_key(|&index| (self.voices[index].seq, index))
        {
            return index;
        }
        // Then the oldest held voice.
        (0..MAX_VOICES)
            .filter(|&index| !is_taken(index) && self.voices[index].active)
            .min_by_key(|&index| (self.voices[index].seq, index))
            .unwrap_or(0)
    }

    /// Lowers the voice budget while notes sound: retires active voices in the allocation's
    /// stealing order (oldest released first, then oldest held) until the budget fits, and
    /// retires identified occurrences only after their last layer has ended.
    fn retire_over_budget(&mut self, budget: usize) {
        let budget = budget.clamp(1, MAX_VOICES);
        loop {
            let active = self.voices.iter().filter(|voice| voice.active).count();
            if active <= budget {
                break;
            }
            let Some(index) = (0..MAX_VOICES).filter(|&index| self.voices[index].active).min_by_key(|&index| {
                let voice = &self.voices[index];
                let released = !voice.down && !voice.sustained;
                (u8::from(!released), voice.seq, index)
            }) else {
                break;
            };
            let voice = &mut self.voices[index];
            voice.active = false;
            voice.down = false;
            voice.sustained = false;
            voice.env1.reset();
            voice.env2.reset();
            voice.instance = None;
            voice.glide_pos = 1.0;
        }
        self.finish_orphans();
    }

    fn lfo_start_phase(&self, wave_param: usize, retrigger_param: usize, free_phase: f64) -> f64 {
        let wave = ModShape::from_index(self.choice(wave_param)).unwrap_or(ModShape::Sine);
        if self.on(retrigger_param) || wave.is_one_shot() { 0.0 } else { free_phase }
    }

    fn choke_all(&mut self) {
        for voice in &mut self.voices {
            voice.active = false;
            voice.down = false;
            voice.sustained = false;
            voice.env1.reset();
            voice.env2.reset();
            voice.instance = None;
            voice.glide_pos = 1.0;
        }
        self.finish_orphans();
    }

    fn start_voice(&mut self, start: VoiceStart) {
        let seed = self.choice(p::VARIATION_SEED) as u32;
        let retrigger = self.on(p::RETRIGGER);
        let lfo_phase = self.lfo_start_phase(p::LFO_WAVE, p::LFO_RETRIGGER, self.free_lfo_phase);
        let lfo2_phase = self.lfo_start_phase(p::LFO2_WAVE, p::LFO2_RETRIGGER, self.free_lfo2_phase);
        let slot_index = start.slot as u8;
        let voice = &mut self.voices[start.slot];
        voice.key = start.key;
        voice.velocity = start.velocity;
        voice.seq = start.seq;
        voice.instance = start.instance.map(|(id, _)| id);
        voice.expression = start.instance.map_or(NoteExpressionState::NEUTRAL, |(_, expression)| expression);
        voice.noise_state = noise_seed(seed, slot_index);
        voice.pitch_target = f64::from(start.key);
        voice.role = start.role;
        voice.trigger(retrigger, lfo_phase, lfo2_phase, start.phase_offset, start.pan, start.level, start.detune_cents);
    }

    /// Starts Mono's four-voice group for `held`, the newest note on its stack.
    fn start_mono_voices(&mut self, held: MonoHeld, seq: i64) {
        let budget = self.voice_budget();
        let thickness = self.value(p::MONO_THICKNESS);
        let spread = self.value(p::STEREO_SPREAD);
        let strength = self.value(p::UNISON_STRENGTH);
        let instance = held.instance.map(|id| (id, held.expression));
        let mut taken = [usize::MAX; 4];
        for i in 0..4 {
            let slot = self.choose_slot(budget, &taken[..i]);
            if let Some(t) = taken.get_mut(i) {
                *t = slot;
            }
            let phase_offset = if i == 0 { 0.0 } else { i as f64 * 0.23 };
            let role = VoiceRole::Mono(i as u8);
            let (pan, level, detune_cents) = voice_layout(role, thickness, spread, strength);
            self.start_voice(VoiceStart {
                slot,
                key: held.key,
                velocity: held.velocity,
                seq,
                pan,
                level,
                detune_cents,
                phase_offset,
                role,
                instance,
            });
        }
    }

    /// Retunes the held Mono voice group to `held`'s note and makes that occurrence own the
    /// layers, preserving envelopes, phases and filters for a legato overlap.
    fn retune_mono_voices(&mut self, held: MonoHeld, glide: bool) {
        for voice in &mut self.voices {
            if voice.is_held() {
                voice.retune(held.key, glide);
                voice.velocity = held.velocity;
                voice.instance = held.instance;
                voice.expression = held.expression;
            }
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32, instance: Option<(NoteInstanceId, NoteExpressionState)>) {
        if key > 127 {
            return;
        }
        let velocity = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 0.0 };
        let mode = self.voice_mode();
        if mode != self.last_mode {
            self.mono_count = 0;
            self.last_mode = mode;
        }
        let budget = self.voice_budget();
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);

        if mode == 1 {
            // Mono: keep a last-note-priority stack of held notes. Ordinary keys and identified
            // occurrences share the stack, while each identified occurrence retains its own
            // expression state and identities are routed by occurrence id.
            let held = match instance {
                Some((id, expression)) => MonoHeld::identified(id, key, velocity, expression),
                None => MonoHeld::ordinary(key, velocity),
            };
            if held.instance.is_none()
                && let Some(index) = self.mono_index_ordinary(key)
            {
                self.mono_remove_at(index);
            }
            let overlapping = self.mono_count > 0;
            self.mono_push(held);
            if overlapping && self.on(p::LEGATO) {
                // Retune the held group, optionally gliding, and route it to the new note.
                let glide = self.value(p::GLIDE) > 0.0;
                self.retune_mono_voices(held, glide);
                return;
            }
            // A new mono note chokes whatever was sounding; held keys stay on the stack for
            // last-note priority when the new note is released.
            if self.voices.iter().any(|v| v.active) {
                self.choke_all();
            }
            self.start_mono_voices(held, seq);
            self.finish_orphans();
            return;
        }

        let needed = if mode == 2 {
            2
        } else if mode == 3 {
            4
        } else {
            1
        };
        let mut taken = [usize::MAX; 4];
        for i in 0..needed {
            let slot = self.choose_slot(budget, &taken[..i]);
            if let Some(t) = taken.get_mut(i) {
                *t = slot;
            }
        }
        match mode {
            2 => {
                let thickness = self.value(p::MONO_THICKNESS);
                let spread = self.value(p::STEREO_SPREAD);
                let strength = self.value(p::UNISON_STRENGTH);
                for (i, &slot) in taken.iter().take(2).enumerate() {
                    let role = VoiceRole::Stereo(i as u8);
                    let (pan, level, detune_cents) = voice_layout(role, thickness, spread, strength);
                    self.start_voice(VoiceStart {
                        slot,
                        key,
                        velocity,
                        seq,
                        pan,
                        level,
                        detune_cents,
                        phase_offset: if i == 0 { 0.0 } else { 0.25 },
                        role,
                        instance,
                    });
                }
            }
            3 => {
                let thickness = self.value(p::MONO_THICKNESS);
                let spread = self.value(p::STEREO_SPREAD);
                let strength = self.value(p::UNISON_STRENGTH);
                for (i, &slot) in taken.iter().take(4).enumerate() {
                    let role = VoiceRole::Unison(i as u8);
                    let (pan, level, detune_cents) = voice_layout(role, thickness, spread, strength);
                    self.start_voice(VoiceStart {
                        slot,
                        key,
                        velocity,
                        seq,
                        pan,
                        level,
                        detune_cents,
                        phase_offset: i as f64 * 0.25,
                        role,
                        instance,
                    });
                }
            }
            _ => {
                let thickness = self.value(p::MONO_THICKNESS);
                let spread = self.value(p::STEREO_SPREAD);
                let strength = self.value(p::UNISON_STRENGTH);
                let (pan, level, detune_cents) = voice_layout(VoiceRole::Single, thickness, spread, strength);
                self.start_voice(VoiceStart {
                    slot: taken[0],
                    key,
                    velocity,
                    seq,
                    pan,
                    level,
                    detune_cents,
                    phase_offset: 0.0,
                    role: VoiceRole::Single,
                    instance,
                });
            }
        }
        self.finish_orphans();
    }

    fn mono_index_ordinary(&self, key: u8) -> Option<usize> {
        self.mono_order[..self.mono_count].iter().rposition(|held| held.instance.is_none() && held.key == key)
    }

    fn mono_index_instance(&self, id: NoteInstanceId) -> Option<usize> {
        self.mono_order[..self.mono_count].iter().rposition(|held| held.instance == Some(id))
    }

    fn mono_remove_at(&mut self, index: usize) {
        if index < self.mono_count {
            self.mono_order.copy_within(index + 1..self.mono_count, index);
            self.mono_count -= 1;
            self.mono_order[self.mono_count] = MonoHeld::EMPTY;
        }
    }

    fn mono_push(&mut self, held: MonoHeld) {
        if self.mono_count >= self.mono_order.len() {
            self.mono_remove_at(0);
        }
        if let Some(slot) = self.mono_order.get_mut(self.mono_count) {
            *slot = held;
            self.mono_count += 1;
        }
    }

    fn note_off(&mut self, key: u8) {
        if self.voice_mode() == 1 {
            let Some(index) = self.mono_index_ordinary(key) else {
                // A voice started before switching into Mono is not on the stack; its key's
                // Note Off still releases it instead of leaving it held forever.
                let sustain = self.sustain;
                for voice in &mut self.voices {
                    if voice.instance.is_none() && voice.key == key && voice.down {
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
                let next = self.mono_order[self.mono_count - 1];
                let glide = self.on(p::LEGATO) && self.value(p::GLIDE) > 0.0;
                self.retune_mono_voices(next, glide);
            } else if self.sustain {
                for voice in &mut self.voices {
                    if voice.instance.is_none() && voice.down {
                        voice.down = false;
                        voice.sustained = true;
                    }
                }
            } else {
                for voice in &mut self.voices {
                    if voice.instance.is_none() && voice.is_held() {
                        voice.down = false;
                        voice.sustained = false;
                        voice.release();
                    }
                }
            }
            self.finish_orphans();
            return;
        }
        for voice in &mut self.voices {
            if voice.active && voice.key == key && voice.down && voice.instance.is_none() {
                voice.down = false;
                if self.sustain {
                    voice.sustained = true;
                } else {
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
        self.finish_orphans();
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
}

fn soft_output(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else if x.abs() <= 1.0 {
        x
    } else {
        x.signum() * (1.0 + (x.abs() - 1.0).tanh())
    }
}

impl Device for Subtractive {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        let mut out = [0.0f32; MAX_READOUTS];
        out[0] = self.peaks[0];
        out[1] = self.peaks[1];
        out[2] = self.active_voices;
        let linear = |db: f32| if db <= -60.0 { 0.0 } else { 10.0f32.powf(db / 20.0).min(1.0) };
        out[3] = linear(self.peaks[0]);
        out[4] = linear(self.peaks[1]);
        Some(out)
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;
        self.smooth.set_ramp(Smoother::ramp_frames(SMOOTH_SECONDS, sample_rate));
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.voices = std::array::from_fn(Voice::at);
        self.next_seq = 0;
        self.sustain = false;
        self.mod_wheel = 0.0;
        self.pressure = 0.0;
        self.pitch_bend = 0.0;
        self.mono_order = [MonoHeld::EMPTY; MONO_STACK];
        self.mono_count = 0;
        self.free_lfo_phase = 0.0;
        self.free_lfo2_phase = 0.0;
        self.beat = 0.0;
        self.peaks = [-100.0; 2];
        self.active_voices = 0.0;
        self.lifetimes.finish_all();
        self.live_ids = [None; MAX_INSTANCES];
        self.last_mode = self.voice_mode();
        self.smooth.snap(&self.params);
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let old_mode = (index == p::VOICE_MODE).then(|| self.voice_mode());
        let old_budget = (index == p::VOICES).then(|| self.voice_budget());
        let Some(value) = self.params.set(index, value) else { return };
        if let Some(old_budget) = old_budget {
            let budget = self.voice_budget();
            if budget < old_budget {
                self.retire_over_budget(budget);
            }
        }
        if index == p::VOICE_MODE {
            let mode = self.voice_mode();
            if old_mode.is_some_and(|old| old != mode) {
                // Leaving Mono ends its held-note stack; shadowed occurrences retire while
                // sounding voices stay held and reachable by Note Off in the new mode.
                self.mono_count = 0;
                self.last_mode = mode;
                self.finish_orphans();
            }
        }
        self.smooth.target(index, value);
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        let tempo = context.tempo_or_default();
        let beats_per_second = tempo / 60.0;
        if context.playing && (context.beat - self.beat).abs() > 1e-3 {
            self.beat = context.beat;
        }
        let mut peaks = [0.0f32; 2];
        let frame_step = beats_per_second / self.sample_rate;
        for frame in buffer.as_chunks_mut::<2>().0 {
            let f = self.build_frame(beats_per_second);
            self.beat += frame_step;
            let mut left = 0.0f64;
            let mut right = 0.0f64;
            let mut active = 0usize;
            for voice in &mut self.voices {
                if voice.active {
                    let out = voice.render(&f);
                    left += out[0];
                    right += out[1];
                    if voice.is_playing() {
                        active += 1;
                    }
                }
            }
            let left = soft_output(left);
            let right = soft_output(right);
            frame[0] = left as f32;
            frame[1] = right as f32;
            peaks[0] = peaks[0].max((left as f32).abs());
            peaks[1] = peaks[1].max((right as f32).abs());
            self.active_voices = active as f32;
        }
        self.peaks = peaks.map(|p| if p > 1e-5 { 20.0 * p.log10() } else { -100.0 });
    }

    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::Instance { id, event } => {
                let _ = NoteInstanceDevice::event(self, id, event);
            }
            NoteEvent::On { key, velocity } if key <= 127 && velocity.is_finite() => {
                if velocity <= 0.0 {
                    self.note_off(key);
                } else {
                    self.note_on(key, velocity, None);
                }
            }
            NoteEvent::Off { key, .. } if key <= 127 => self.note_off(key),
            NoteEvent::Controller { number, value } if value.is_finite() => {
                let value = value.clamp(0.0, 1.0);
                match number {
                    controller::MODULATION => self.mod_wheel = f64::from(value),
                    controller::SUSTAIN => self.set_sustain(value >= 0.5),
                    123 => self.all_notes_off(),
                    _ => {}
                }
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.pitch_bend = f64::from(value.clamp(-1.0, 1.0));
            }
            NoteEvent::Pressure(value) if value.is_finite() => {
                self.pressure = f64::from(value.clamp(0.0, 1.0));
            }
            NoteEvent::AllNotesOff => self.all_notes_off(),
            _ => {}
        }
    }

    fn note_instances(&mut self) -> Option<&mut dyn NoteInstanceDevice> {
        Some(self)
    }
}

impl NoteInstanceDevice for Subtractive {
    fn event(&mut self, id: NoteInstanceId, event: NoteInstanceEvent) -> Result<(), NoteInstanceDispatchError> {
        let event = event.validated().ok_or(NoteInstanceDispatchError::InvalidEvent)?;
        self.finish_orphans();
        match event {
            NoteInstanceEvent::On { key, velocity, expression } => {
                if self.lifetimes.contains(id) {
                    return Err(NoteInstanceDispatchError::AlreadyActive);
                }
                let free = self.admit_instance(id)?;
                self.note_on(key, velocity, Some((id, expression)));
                if let Some(slot) = self.live_ids.get_mut(free) {
                    *slot = Some(id);
                }
                Ok(())
            }
            NoteInstanceEvent::Expression { kind, value } => {
                let mut found = false;
                for voice in &mut self.voices {
                    if voice.instance == Some(id) {
                        voice.expression.set(kind, value);
                        found = true;
                    }
                }
                if self.voice_mode() == 1 {
                    for held in &mut self.mono_order[..self.mono_count] {
                        if held.instance == Some(id) {
                            held.expression.set(kind, value);
                            found = true;
                        }
                    }
                }
                if found { Ok(()) } else { Err(NoteInstanceDispatchError::UnknownInstance) }
            }
            NoteInstanceEvent::Off { .. } => {
                let sustain = self.sustain;
                if self.voice_mode() == 1
                    && let Some(index) = self.mono_index_instance(id)
                {
                    let was_current = index + 1 == self.mono_count;
                    self.mono_remove_at(index);
                    if was_current {
                        if self.mono_count > 0 {
                            let next = self.mono_order[self.mono_count - 1];
                            let glide = self.on(p::LEGATO) && self.value(p::GLIDE) > 0.0;
                            self.retune_mono_voices(next, glide);
                        } else if sustain {
                            for voice in &mut self.voices {
                                if voice.instance == Some(id) && voice.active {
                                    voice.down = false;
                                    voice.sustained = true;
                                }
                            }
                        } else {
                            for voice in &mut self.voices {
                                if voice.instance == Some(id) && voice.active {
                                    voice.down = false;
                                    voice.sustained = false;
                                    voice.release();
                                }
                            }
                        }
                    }
                    self.finish_orphans();
                    return Ok(());
                }
                let mut found = false;
                for voice in &mut self.voices {
                    if voice.instance == Some(id) && voice.active {
                        voice.down = false;
                        if sustain {
                            voice.sustained = true;
                        } else {
                            voice.sustained = false;
                            voice.release();
                        }
                        found = true;
                    }
                }
                if found { Ok(()) } else { Err(NoteInstanceDispatchError::UnknownInstance) }
            }
            NoteInstanceEvent::Choke { .. } => {
                let mono_index = (self.voice_mode() == 1).then(|| self.mono_index_instance(id)).flatten();
                if let Some(index) = mono_index {
                    let was_current = index + 1 == self.mono_count;
                    self.mono_remove_at(index);
                    if was_current {
                        for voice in &mut self.voices {
                            if voice.instance == Some(id) {
                                voice.active = false;
                                voice.down = false;
                                voice.sustained = false;
                                voice.env1.reset();
                                voice.env2.reset();
                                voice.instance = None;
                            }
                        }
                        if self.mono_count > 0 {
                            let next = self.mono_order[self.mono_count - 1];
                            let seq = self.next_seq;
                            self.next_seq = self.next_seq.saturating_add(1);
                            self.start_mono_voices(next, seq);
                        }
                    }
                    self.finish_orphans();
                    return Ok(());
                }
                let mut found = false;
                for voice in &mut self.voices {
                    if voice.instance == Some(id) {
                        voice.active = false;
                        voice.down = false;
                        voice.sustained = false;
                        voice.env1.reset();
                        voice.env2.reset();
                        voice.instance = None;
                        found = true;
                    }
                }
                if found {
                    self.finish_orphans();
                    Ok(())
                } else {
                    Err(NoteInstanceDispatchError::UnknownInstance)
                }
            }
        }
    }

    fn drain_finished(&mut self, output: &mut [Option<NoteInstanceId>]) -> usize {
        self.finish_orphans();
        self.lifetimes.drain(output)
    }
}

/// Tests call this helper to inspect the number of live voice slots.
#[cfg(test)]
fn voice_count(device: &Subtractive) -> usize {
    device.voices.iter().filter(|v| v.active).count()
}
