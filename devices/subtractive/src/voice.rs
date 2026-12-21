// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One Subtractive voice: envelopes, modulation, oscillators, drive staging, filter and pan.
//! All state is bounded and every operation is allocation-free.

use suhina_device_api::{NoteExpressionKind, NoteExpressionState, NoteInstanceId};
use suhina_dsp::envelope::{Adsr, AdsrStage, cycling};
use suhina_dsp::lfo::{ModShape, mod_wave};
use suhina_dsp::oscillator::{Oscillator, Waveform};
use suhina_dsp::shape::knee_clip;
use suhina_dsp::synth_filter::{FilterKind, SynthFilter, SynthFilterSettings};

use crate::params::SYNC_BEATS;

/// Nominal linear amplitude of -6.0 dB, the filter's headroom reference.
const REFERENCE_GAIN: f64 = 0.501_187_233_627_272_2;
/// Most a source is allowed to reach after modulation, so hostile settings stay bounded.
const MAX_SOURCE_GAIN: f64 = 16.0;
/// Effective resonance at which a voice filter is seeded to start self-oscillating.
pub(crate) const SELF_OSCILLATION_RESONANCE: f64 = 1.0;
/// Volume at or below which a voice is silent before loudness compensation.
const SILENCE_DB: f64 = -70.0;

/// Which slot of a note group a voice is, so the live voice-mode controls can shape it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceRole {
    Single,
    Mono(u8),
    Stereo(u8),
    Unison(u8),
}

/// Pan, linear level and detune in cents for `role`, from the current voice-mode controls.
pub(crate) fn voice_layout(
    role: VoiceRole,
    mono_thickness: f64,
    stereo_spread: f64,
    unison_strength: f64,
) -> (f32, f32, f64) {
    let clamp = |value: f64| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    match role {
        VoiceRole::Single => (0.0, 1.0, 0.0),
        VoiceRole::Mono(index) => {
            let thickness = clamp(mono_thickness);
            let extra = thickness * 0.75;
            let norm = 1.0 + 3.0 * extra;
            let index = index.min(3) as usize;
            let level = if index == 0 { 1.0 / norm } else { extra / norm };
            let detunes = [0.0, -5.0 * thickness, 4.0 * thickness, 8.0 * thickness];
            (0.0, level as f32, detunes[index])
        }
        VoiceRole::Stereo(side) => {
            let spread = clamp(stereo_spread);
            let separation = 0.25 + 0.75 * spread;
            let sign = if side == 0 { -1.0 } else { 1.0 };
            ((sign * separation) as f32, std::f64::consts::FRAC_1_SQRT_2 as f32, sign * 2.5 * spread)
        }
        VoiceRole::Unison(index) => {
            let strength = clamp(unison_strength);
            let index = index.min(3) as usize;
            let offsets = [-1.0, -0.35, 0.35, 1.0];
            let pans = [-0.75, -0.25, 0.25, 0.75];
            (pans[index], 0.5, offsets[index] * strength * 30.0)
        }
    }
}

/// Everything a voice reads from the device for one sample.
#[derive(Debug, Clone)]
pub(crate) struct FrameParams {
    pub sample_rate: f64,
    pub beats_per_second: f64,
    pub osc1_on: bool,
    pub osc1_wave: Waveform,
    pub osc1_oct: f64,
    pub osc1_shape: f64,
    pub osc1_shape_mod_src: usize,
    pub osc1_shape_mod_amount: f64,
    pub osc1_gain_db: f64,
    pub osc1_to_filter: bool,
    pub osc2_on: bool,
    pub osc2_wave: Waveform,
    pub osc2_oct: f64,
    pub osc2_detune: f64,
    pub osc2_gain_db: f64,
    pub osc2_to_filter: bool,
    pub noise_on: bool,
    pub noise_gain_db: f64,
    pub noise_to_filter: bool,
    pub sub_on: bool,
    pub sub_oct: f64,
    pub sub_gain_db: f64,
    pub sub_to_filter: bool,
    pub pitch_mods: [(usize, f64); 2],
    pub filter_kind: FilterKind,
    pub filter_freq_log2: f64,
    pub filter_res: f64,
    pub filter_key: f64,
    pub filter_hp_log2: f64,
    pub filter_mods: [(usize, f64); 2],
    pub env1: [f64; 4],
    pub env2: [f64; 4],
    pub env2_cycling: bool,
    pub env2_tilt: f64,
    pub env2_hold: f64,
    pub env2_rate_mode: usize,
    pub env2_rate: f64,
    pub env2_ratio: f64,
    pub env2_time: f64,
    pub env2_beats: f64,
    pub lfo_wave: ModShape,
    pub lfo_rate_mode: usize,
    pub lfo_rate: f64,
    pub lfo_ratio: f64,
    pub lfo_time: f64,
    pub lfo_beats: f64,
    pub lfo_on: bool,
    pub lfo_amount: f64,
    pub lfo_amount_mod_src: usize,
    pub lfo_amount_mod_amount: f64,
    pub lfo2_wave: ModShape,
    pub lfo2_rate_mode: usize,
    pub lfo2_rate: f64,
    pub lfo2_ratio: f64,
    pub lfo2_time: f64,
    pub lfo2_beats: f64,
    pub lfo2_on: bool,
    pub lfo2_amount: f64,
    pub lfo2_amount_mod_src: usize,
    pub lfo2_amount_mod_amount: f64,
    pub mods: [(usize, usize, f64); 3],
    pub variation: f64,
    pub variation_seed: u32,
    pub transpose: f64,
    pub pitch_bend_range: f64,
    pub note_pb: bool,
    pub volume_db: f64,
    pub vel_to_vol: f64,
    pub glide_seconds: f64,
    pub mono_thickness: f64,
    pub stereo_spread: f64,
    pub unison_strength: f64,
    pub mod_wheel: f64,
    pub pressure: f64,
    pub pitch_bend: f64,
}

/// A single voice slot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Voice {
    pub slot: u8,
    pub active: bool,
    pub key: u8,
    pub velocity: f32,
    pub down: bool,
    pub sustained: bool,
    pub seq: i64,
    pub pan: f32,
    pub level: f32,
    pub detune_cents: f64,
    pub role: VoiceRole,
    /// Pitch in semitones relative to MIDI key zero, without transpose, including glide.
    pub pitch_now: f64,
    pub pitch_from: f64,
    pub pitch_target: f64,
    pub glide_pos: f64,
    pub osc1: Oscillator,
    pub osc2: Oscillator,
    pub sub: Oscillator,
    pub env1: Adsr,
    pub env2: Adsr,
    pub lfo_phase: f64,
    pub lfo_prev: f64,
    pub lfo2_phase: f64,
    pub lfo2_prev: f64,
    pub env2_prev: f64,
    pub cyc_phase: f64,
    pub filter: SynthFilter,
    /// Whether the current note's filter has been seeded for self-oscillation. Seeded once on each
    /// upward crossing of [`SELF_OSCILLATION_RESONANCE`], so later resonance changes can start it
    /// without reinjecting energy every sample.
    pub filter_oscillating: bool,
    pub noise_state: u32,
    pub instance: Option<NoteInstanceId>,
    pub expression: NoteExpressionState,
    last_hz1_semitones: f64,
    last_hz1: f64,
    last_hz2_semitones: f64,
    last_hz2: f64,
    last_hz_sub_semitones: f64,
    last_hz_sub: f64,
    last_note_semitones: f64,
    last_note_hz: f64,
}

impl Voice {
    /// An inactive voice for `slot`.
    pub fn at(slot: usize) -> Self {
        let s = slot as u8;
        Self {
            slot: s,
            active: false,
            key: 0,
            velocity: 0.0,
            down: false,
            sustained: false,
            seq: -1,
            pan: 0.0,
            level: 1.0,
            detune_cents: 0.0,
            role: VoiceRole::Single,
            pitch_now: 60.0,
            pitch_from: 60.0,
            pitch_target: 60.0,
            glide_pos: 1.0,
            osc1: Oscillator::new(hash_signed(0x1234_5678, u64::from(s), 11) + 0.5),
            osc2: Oscillator::new(hash_signed(0x1234_5678, u64::from(s), 12) + 0.5),
            sub: Oscillator::new(hash_signed(0x1234_5678, u64::from(s), 13) + 0.5),
            env1: Adsr::default(),
            env2: Adsr::default(),
            lfo_phase: 0.0,
            lfo_prev: 0.0,
            lfo2_phase: 0.0,
            lfo2_prev: 0.0,
            env2_prev: 0.0,
            cyc_phase: 0.0,
            filter: SynthFilter::new(),
            filter_oscillating: false,
            noise_state: noise_seed(1, s),
            instance: None,
            expression: NoteExpressionState::NEUTRAL,
            last_hz1_semitones: f64::NAN,
            last_hz1: 0.0,
            last_hz2_semitones: f64::NAN,
            last_hz2: 0.0,
            last_hz_sub_semitones: f64::NAN,
            last_hz_sub: 0.0,
            last_note_semitones: f64::NAN,
            last_note_hz: 0.0,
        }
    }

    /// Whether the voice still produces sound.
    pub fn is_playing(&self) -> bool {
        self.active && self.level > 0.0 && (!self.env1.is_idle() || self.down || self.sustained)
    }

    /// Whether this voice is held or sustained by the pedal.
    pub fn is_held(&self) -> bool {
        self.active && (self.down || self.sustained)
    }

    /// Starts or retriggers the envelopes and initializes the phase state for a new note.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger(
        &mut self,
        retrigger: bool,
        lfo_phase: f64,
        lfo2_phase: f64,
        phase_offset: f64,
        pan: f32,
        level: f32,
        detune_cents: f64,
    ) {
        self.active = true;
        self.down = true;
        self.sustained = false;
        self.pan = pan;
        self.level = level;
        self.detune_cents = detune_cents;
        self.pitch_from = self.pitch_target;
        self.pitch_now = self.pitch_target;
        self.glide_pos = 1.0;
        if retrigger {
            self.osc1.set_phase(phase_offset);
            self.osc2.set_phase(phase_offset);
            self.sub.set_phase(phase_offset);
        }
        self.env1.reset();
        self.env1.gate_on();
        self.env2.reset();
        self.env2.gate_on();
        self.cyc_phase = 0.0;
        self.env2_prev = 0.0;
        self.lfo_phase = lfo_phase;
        self.lfo_prev = 0.0;
        self.lfo2_phase = lfo2_phase;
        self.lfo2_prev = 0.0;
        self.filter.reset();
        self.filter_oscillating = false;
        self.last_hz1_semitones = f64::NAN;
        self.last_hz2_semitones = f64::NAN;
        self.last_hz_sub_semitones = f64::NAN;
        self.last_note_semitones = f64::NAN;
    }

    /// Releases the envelope gate for this voice.
    pub fn release(&mut self) {
        self.env1.gate_off();
        self.env2.gate_off();
    }

    /// Changes the target pitch, optionally gliding from the current pitch in Mono legato.
    pub fn retune(&mut self, key: u8, glide: bool) {
        self.key = key;
        self.pitch_target = f64::from(key);
        if glide {
            self.pitch_from = self.pitch_now;
            self.glide_pos = 0.0;
        } else {
            self.pitch_now = self.pitch_target;
            self.pitch_from = self.pitch_target;
            self.glide_pos = 1.0;
        }
    }

    /// Renders one stereo sample and advances every state.
    pub fn render(&mut self, f: &FrameParams) -> [f64; 2] {
        if !self.active {
            return [0.0, 0.0];
        }
        let layout = voice_layout(self.role, f.mono_thickness, f.stereo_spread, f.unison_strength);
        self.pan = layout.0;
        self.level = layout.1;
        self.detune_cents = layout.2;
        // Glide toward the target pitch.
        if self.glide_pos < 1.0 {
            if f.glide_seconds.is_finite() && f.glide_seconds > 0.0 && f.sample_rate > 0.0 {
                self.glide_pos = (self.glide_pos + 1.0 / (f.glide_seconds * f.sample_rate)).min(1.0);
                self.pitch_now = self.pitch_from + (self.pitch_target - self.pitch_from) * self.glide_pos;
            } else {
                self.pitch_now = self.pitch_target;
                self.glide_pos = 1.0;
            }
        }
        let env1 = self.env1.next(f.env1[0], f.env1[1], f.env1[2], f.env1[3], f.sample_rate);
        let pressure =
            if self.instance.is_some() { self.expression.value(NoteExpressionKind::Pressure) } else { f.pressure };
        let slide = if self.instance.is_some() { self.expression.value(NoteExpressionKind::Timbre) } else { 0.0 };
        let key_semitones = self.pitch_now + f.transpose;
        let key_source = ((key_semitones - 60.0) / 60.0).clamp(-1.0, 1.0);
        let velocity = f64::from(self.velocity.clamp(0.0, 1.0));

        let mut previous = [0.0f64; 10];
        previous[1] = env1;
        previous[2] = self.env2_prev;
        previous[3] = self.lfo_prev;
        previous[4] = key_source;
        previous[5] = velocity;
        previous[6] = f.mod_wheel;
        previous[7] = pressure;
        previous[8] = slide;
        previous[9] = self.lfo2_prev;

        // Matrix destinations for the rates are computed from the previous sample's sources
        // so the modulation has no algebraic loop.
        let mut lfo_octaves = 0.0;
        let mut lfo2_octaves = 0.0;
        let mut cyc_octaves = 0.0;
        for &(src, dst, amount) in &f.mods {
            let value = source_value(src, &previous);
            if dst == 9 {
                lfo_octaves += value * amount * 4.0;
            } else if dst == 10 {
                cyc_octaves += value * amount * 4.0;
            } else if dst == 12 {
                lfo2_octaves += value * amount * 4.0;
            }
        }

        let expr_pitch =
            if self.instance.is_some() && f.note_pb { self.expression.value(NoteExpressionKind::Pitch) } else { 0.0 };
        let bend_semitones = f.pitch_bend * f.pitch_bend_range;
        // The ratio-mode LFO and cycling envelope follow the note's pitch-modulated frequency;
        // using the previous sample's sources keeps the LFO's own pitch modulation loop-free.
        let mut pitch_mod_for_rate = 0.0;
        for &(src, amount) in &f.pitch_mods {
            pitch_mod_for_rate += source_value(src, &previous) * amount * 48.0;
        }
        let note_semitones = key_semitones + bend_semitones + expr_pitch + pitch_mod_for_rate;
        let needs_note_hz = f.lfo_rate_mode == 1 || f.lfo2_rate_mode == 1 || (f.env2_cycling && f.env2_rate_mode == 1);
        let note_frequency = if needs_note_hz {
            if note_semitones == self.last_note_semitones {
                self.last_note_hz
            } else {
                let hz = frequency_from_semitones(note_semitones);
                self.last_note_semitones = note_semitones;
                self.last_note_hz = hz;
                hz
            }
        } else {
            0.0
        };

        // LFO phase and value.
        let lfo_choice = Rate::new(f.lfo_rate_mode, f.lfo_rate, f.lfo_ratio, f.lfo_time, f.lfo_beats);
        let lfo_frequency = rate_frequency(&lfo_choice, note_frequency, f.beats_per_second, f.sample_rate)
            * 2.0f64.powf(lfo_octaves.clamp(-8.0, 8.0));
        let lfo_increment = (lfo_frequency / f.sample_rate).max(0.0);
        if f.lfo_wave.is_one_shot() {
            self.lfo_phase = (self.lfo_phase + lfo_increment).min(1.0);
        } else {
            // Keep the cycle count in the integer part: Sample & Hold and Wander choose a new
            // random value per whole cycle, and the periodic waves wrap their own fraction.
            self.lfo_phase += lfo_increment;
            if self.lfo_phase > 1e9 {
                self.lfo_phase -= 1e9;
            }
        }
        let lfo_raw = mod_wave(
            f.lfo_wave,
            self.lfo_phase,
            u64::from(f.variation_seed).wrapping_mul(0x9e37_79b9) ^ u64::from(self.slot),
        );

        // Second LFO phase and value: independent rate, wave and modulation.
        let lfo2_choice = Rate::new(f.lfo2_rate_mode, f.lfo2_rate, f.lfo2_ratio, f.lfo2_time, f.lfo2_beats);
        let lfo2_frequency = rate_frequency(&lfo2_choice, note_frequency, f.beats_per_second, f.sample_rate)
            * 2.0f64.powf(lfo2_octaves.clamp(-8.0, 8.0));
        let lfo2_increment = (lfo2_frequency / f.sample_rate).max(0.0);
        if f.lfo2_wave.is_one_shot() {
            self.lfo2_phase = (self.lfo2_phase + lfo2_increment).min(1.0);
        } else {
            self.lfo2_phase += lfo2_increment;
            if self.lfo2_phase > 1e9 {
                self.lfo2_phase -= 1e9;
            }
        }
        let lfo2_raw = mod_wave(
            f.lfo2_wave,
            self.lfo2_phase,
            u64::from(f.variation_seed).wrapping_mul(0x85eb_ca6b) ^ u64::from(self.slot) ^ 0x51ed_270b,
        );

        // Env 2 or the cycling envelope.
        let env2 = if f.env2_cycling {
            let cyc_choice = Rate::new(f.env2_rate_mode, f.env2_rate, f.env2_ratio, f.env2_time, f.env2_beats);
            let cyc_frequency = rate_frequency(&cyc_choice, note_frequency, f.beats_per_second, f.sample_rate)
                * 2.0f64.powf(cyc_octaves.clamp(-8.0, 8.0));
            self.cyc_phase = (self.cyc_phase + (cyc_frequency / f.sample_rate).max(0.0)).rem_euclid(1.0);
            cycling(f.env2_tilt, f.env2_hold, self.cyc_phase)
        } else {
            self.env2.next(f.env2[0], f.env2[1], f.env2[2], f.env2[3], f.sample_rate)
        };

        let mut sources = previous;
        sources[1] = env1;
        sources[2] = env2;
        sources[3] = lfo_raw;
        sources[9] = lfo2_raw;
        let lfo_amount = if f.lfo_on {
            (f.lfo_amount + f.lfo_amount_mod_amount * source_value(f.lfo_amount_mod_src, &sources)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lfo2_amount = if f.lfo2_on {
            (f.lfo2_amount + f.lfo2_amount_mod_amount * source_value(f.lfo2_amount_mod_src, &sources)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lfo = lfo_raw * lfo_amount;
        let lfo2 = lfo2_raw * lfo2_amount;
        sources[3] = lfo;
        sources[9] = lfo2;

        // Matrix destination sums, indexed by destination choice.
        let mut destination = [0.0f64; 13];
        for &(src, dst, amount) in &f.mods {
            if (1..13).contains(&dst)
                && let Some(slot) = destination.get_mut(dst)
            {
                *slot += source_value(src, &sources) * amount;
            }
        }

        let mut pitch_mod = 0.0;
        for &(src, amount) in &f.pitch_mods {
            pitch_mod += source_value(src, &sources) * amount * 48.0;
        }
        let shape =
            (f.osc1_shape + f.osc1_shape_mod_amount * source_value(f.osc1_shape_mod_src, &sources) + destination[2])
                .clamp(0.0, 1.0);

        let variation = f.variation.clamp(0.0, 1.0);
        let seed = u64::from(f.variation_seed);
        let slot = u64::from(self.slot);
        let variation1_cents = hash_signed(seed, slot, 1) * 12.0 * variation;
        let variation2_cents = hash_signed(seed, slot, 2) * 12.0 * variation;
        let variation_filter_octaves = hash_signed(seed, slot, 3) * 0.35 * variation;
        let variation_sub_cents = hash_signed(seed, slot, 4) * 12.0 * variation;

        let base_pitch = self.pitch_now + f.transpose + bend_semitones + expr_pitch + pitch_mod;
        let detune = self.detune_cents / 100.0;
        let semitones1 = base_pitch + detune + 12.0 * f.osc1_oct + variation1_cents / 100.0;
        let semitones2 =
            base_pitch + detune + 12.0 * f.osc2_oct + f.osc2_detune + destination[4] * 12.0 + variation2_cents / 100.0;
        let semitones_sub = base_pitch + detune + 12.0 * f.sub_oct + variation_sub_cents / 100.0;
        let hz1 = if semitones1 == self.last_hz1_semitones {
            self.last_hz1
        } else {
            let hz = frequency_from_semitones(semitones1);
            self.last_hz1_semitones = semitones1;
            self.last_hz1 = hz;
            hz
        };
        let hz2 = if semitones2 == self.last_hz2_semitones {
            self.last_hz2
        } else {
            let hz = frequency_from_semitones(semitones2);
            self.last_hz2_semitones = semitones2;
            self.last_hz2 = hz;
            hz
        };
        let hz_sub = if semitones_sub == self.last_hz_sub_semitones {
            self.last_hz_sub
        } else {
            let hz = frequency_from_semitones(semitones_sub);
            self.last_hz_sub_semitones = semitones_sub;
            self.last_hz_sub = hz;
            hz
        };
        let sample_rate = if f.sample_rate > 0.0 { f.sample_rate } else { 48_000.0 };

        let osc1_gain = if f.osc1_on { amplitude(f.osc1_gain_db + destination[1] * 36.0) } else { 0.0 };
        let osc2_gain = if f.osc2_on { amplitude(f.osc2_gain_db + destination[3] * 36.0) } else { 0.0 };
        let noise_gain = if f.noise_on { amplitude(f.noise_gain_db + destination[5] * 36.0) } else { 0.0 };
        let sub_gain = if f.sub_on { amplitude(f.sub_gain_db) } else { 0.0 };
        let w1 = if f.osc1_on { self.osc1.tick(f.osc1_wave, shape, hz1, sample_rate) } else { 0.0 };
        let w2 = if f.osc2_on { self.osc2.tick(f.osc2_wave, 0.0, hz2, sample_rate) } else { 0.0 };
        let wsub = if f.sub_on { self.sub.tick(Waveform::Rectangle, 0.0, hz_sub, sample_rate) } else { 0.0 };
        let noise = if f.noise_on { noise_next(&mut self.noise_state) } else { 0.0 };

        let mut filtered_in = 0.0;
        let mut bypass = 0.0;
        let mut max_filtered_amp = 0.0f64;
        for (gain, wave, to_filter) in [
            (osc1_gain, w1, f.osc1_to_filter),
            (osc2_gain, w2, f.osc2_to_filter),
            (noise_gain, noise, f.noise_to_filter),
        ] {
            if gain <= 0.0 {
                continue;
            }
            if to_filter {
                filtered_in += wave * (gain / REFERENCE_GAIN);
                max_filtered_amp = max_filtered_amp.max(gain);
            } else {
                bypass += wave * gain;
            }
        }
        if sub_gain > 0.0 {
            if f.sub_to_filter {
                filtered_in += wsub * (sub_gain / REFERENCE_GAIN);
                max_filtered_amp = max_filtered_amp.max(sub_gain);
            } else {
                bypass += wsub * sub_gain;
            }
        }
        let pre = knee_clip(filtered_in.clamp(-64.0, 64.0), 1.0);
        let mut cutoff_octaves = f.filter_freq_log2
            + f.filter_key * (key_semitones - 60.0) / 12.0
            + variation_filter_octaves
            + f.filter_mods[0].1 * source_value(f.filter_mods[0].0, &sources) * 9.0
            + f.filter_mods[1].1 * source_value(f.filter_mods[1].0, &sources) * 9.0
            + destination[6] * 9.0;
        if !cutoff_octaves.is_finite() {
            cutoff_octaves = 13.0;
        }
        let cutoff = 2.0f64.powf(cutoff_octaves.clamp(4.0, 15.0));
        let mut hp_octaves = f.filter_hp_log2 + destination[8] * 9.0;
        if !hp_octaves.is_finite() {
            hp_octaves = 4.0;
        }
        let high_pass = 2.0f64.powf(hp_octaves.clamp(3.0, 15.0));
        let resonance = (f.filter_res + destination[7]).clamp(0.0, 1.3);
        self.filter.set(&SynthFilterSettings { sample_rate, kind: f.filter_kind, cutoff, resonance, high_pass });
        if resonance >= SELF_OSCILLATION_RESONANCE {
            if !self.filter_oscillating {
                // One deterministic seed on each upward crossing: a high resonance reached later
                // or by modulation starts oscillating even with every source silent.
                let seed = f64::from(self.slot) + f64::from(self.velocity) * 0.37 + f64::from(self.key) * 0.01;
                self.filter.excite(seed);
                self.filter_oscillating = true;
            }
        } else {
            self.filter_oscillating = false;
        }
        let filtered_out = self.filter.process(pre);
        let post_drive = max_filtered_amp.clamp(1.0, 8.0);
        let filtered_scaled = knee_clip(filtered_out * post_drive, 1.0) / post_drive * REFERENCE_GAIN;
        let mixed = filtered_scaled + bypass;

        // Amplitude: Env 1, velocity, loudness compensation and Volume, with the matrix's move.
        // The silence floor applies to the volume before low-note compensation, so a low note
        // never leaks past minimum Volume.
        let velocity_gain = (1.0 - f.vel_to_vol) + f.vel_to_vol * velocity;
        let compensation_db = 2.5 * ((60.0 - f64::from(self.key)) / 36.0).clamp(0.0, 1.0).powi(2);
        let master_db = f.volume_db + destination[11] * 36.0;
        let master =
            if master_db.is_finite() && master_db > SILENCE_DB { amplitude(master_db + compensation_db) } else { 0.0 };
        let amplitude_out = env1 * velocity_gain * master * f64::from(self.level);
        let out = mixed * amplitude_out;

        let pan = f64::from(self.pan.clamp(-1.0, 1.0));
        let left = (1.0 - pan).min(1.0);
        let right = (1.0 + pan).min(1.0);
        let stereo = [out * left, out * right];
        self.lfo_prev = lfo;
        self.lfo2_prev = lfo2;
        self.env2_prev = env2;
        if !self.down && !self.sustained && self.env1.stage() == AdsrStage::Idle {
            self.active = false;
            self.instance = None;
        }
        stereo
    }
}

/// The value of modulation source `index` in `sources`, or zero for Off or an unknown index.
#[inline]
fn source_value(index: usize, sources: &[f64]) -> f64 {
    if index == 0 { 0.0 } else { sources.get(index).copied().unwrap_or(0.0) }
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

/// One LFO or cycling-envelope time choice.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rate {
    pub mode: usize,
    pub rate: f64,
    pub ratio: f64,
    pub time: f64,
    pub beats: f64,
}

impl Rate {
    pub const fn new(mode: usize, rate: f64, ratio: f64, time: f64, beats: f64) -> Self {
        Self { mode, rate, ratio, time, beats }
    }
}

/// Frequency in hertz of an LFO or cycling envelope in one of the four time modes.
pub(crate) fn rate_frequency(choice: &Rate, note_hz: f64, beats_per_second: f64, sample_rate: f64) -> f64 {
    let top = sample_rate.max(1.0) * 0.95;
    let hz = match choice.mode {
        1 => note_hz * choice.ratio.max(0.0),
        2 => 1.0 / choice.time.max(1e-6),
        3 => beats_per_second / choice.beats.max(1e-6),
        _ => choice.rate,
    };
    if hz.is_finite() { hz.clamp(0.0, top) } else { 0.0 }
}

/// Beat length for a sync choice index.
pub(crate) fn sync_beats(index: usize) -> f64 {
    SYNC_BEATS.get(index).copied().unwrap_or(1.0)
}

/// Linear gain from decibels; at or below -70 dB is exact silence.
#[inline]
fn amplitude(db: f64) -> f64 {
    if !db.is_finite() || db <= -70.0 { 0.0 } else { 10.0f64.powf(db / 20.0).min(MAX_SOURCE_GAIN) }
}

/// A deterministic signed value in -1..1 for `seed`, `slot` and `stream` (splitmix64).
pub(crate) fn hash_signed(seed: u64, slot: u64, stream: u64) -> f64 {
    let mut x = seed
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(slot.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        .wrapping_add(stream.wrapping_mul(0x94d0_49bb_1331_11eb));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    ((x >> 11) as f64) / ((1u64 << 53) as f64) * 2.0 - 1.0
}

/// Nonzero xorshift state derived from a seed and slot for white noise.
pub(crate) fn noise_seed(seed: u32, slot: u8) -> u32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ u32::from(slot).wrapping_mul(0x85eb_ca6b) ^ 0x6d2b_79f5;
    x |= 1;
    x
}

#[inline]
fn noise_next(state: &mut u32) -> f64 {
    let mut x = *state;
    if x == 0 {
        x = 0x6d2b_79f5;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f64 / 4_294_967_295.0) * 2.0 - 1.0
}
