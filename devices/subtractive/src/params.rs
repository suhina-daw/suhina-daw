// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Parameter table and stable indices of the Subtractive instrument.

use suhina_device_api::{ParamInfo, ParamSpec, Scale, Unit};

/// The ten modulation sources shared by every chooser.
pub const SOURCES: [&str; 10] =
    ["Off", "Env 1", "Env 2", "LFO 1", "Key", "Velocity", "Mod Wheel", "Pressure", "Slide", "LFO 2"];

/// The destinations of the three-row modulation matrix.
pub const DESTINATIONS: [&str; 13] = [
    "Off",
    "Osc 1 Gain",
    "Osc 1 Shape",
    "Osc 2 Gain",
    "Osc 2 Detune",
    "Noise Gain",
    "Filter Frequency",
    "Filter Resonance",
    "HP Frequency",
    "LFO 1 Rate",
    "Cyc Env Rate",
    "Main Volume",
    "LFO 2 Rate",
];

/// The waves available to Osc 1.
pub const OSC1_WAVES: [&str; 7] = ["Sine", "Triangle", "Shark Tooth", "Saturated", "Saw", "Pulse", "Rectangle"];

/// The waves available to Osc 2.
pub const OSC2_WAVES: [&str; 5] = ["Sine", "Triangle", "Saturated", "Saw", "Rectangle"];

/// Time modes of the LFO and the cycling envelope.
pub const RATE_MODES: [&str; 4] = ["Rate", "Ratio", "Time", "Sync"];

/// LFO waves.
pub const LFO_WAVES: [&str; 9] = [
    "Sine",
    "Triangle",
    "Saw Up",
    "Saw Down",
    "Square",
    "Sample & Hold",
    "Wander",
    "Linear Envelope",
    "Exponential Envelope",
];

/// Tempo-synced subdivisions, in the order the choice parameters list them.
pub const SYNC_NAMES: [&str; 15] = [
    "8 Bars",
    "4 Bars",
    "2 Bars",
    "1 Bar",
    "1/2",
    "1/4 Dotted",
    "1/2 Triplet",
    "1/4",
    "1/8 Dotted",
    "1/4 Triplet",
    "1/8",
    "1/8 Triplet",
    "1/16",
    "1/16 Triplet",
    "1/32",
];

/// Length of each synced subdivision in beats.
pub const SYNC_BEATS: [f64; 15] =
    [32.0, 16.0, 8.0, 4.0, 2.0, 1.5, 4.0 / 3.0, 1.0, 0.75, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125];

/// Index of "1/4" in the sync choices.
pub const DEFAULT_SYNC: usize = 7;

/// Filter modes, in the order of `FilterKind`.
pub const FILTER_TYPES: [&str; 5] = ["Low-pass", "High-pass", "Band-pass", "Notch", "Low-pass 24 dB"];

/// Voice modes.
pub const VOICE_MODES: [&str; 4] = ["Poly", "Mono", "Stereo", "Unison"];

/// Total voice budgets.
pub const VOICE_COUNTS: [&str; 5] = ["4", "8", "16", "24", "32"];

/// Values of [`VOICE_COUNTS`].
pub const VOICE_COUNT_VALUES: [usize; 5] = [4, 8, 16, 24, 32];

/// Stable parameter indices, in [`PARAMS`] order.
pub mod p {
    pub const OSC1_ON: usize = 0;
    pub const OSC1_WAVE: usize = 1;
    pub const OSC1_OCT: usize = 2;
    pub const OSC1_SHAPE: usize = 3;
    pub const OSC1_SHAPE_MOD_SRC: usize = 4;
    pub const OSC1_SHAPE_MOD_AMOUNT: usize = 5;
    pub const OSC1_GAIN: usize = 6;
    pub const OSC1_TO_FILTER: usize = 7;
    pub const OSC2_ON: usize = 8;
    pub const OSC2_WAVE: usize = 9;
    pub const OSC2_OCT: usize = 10;
    pub const OSC2_DETUNE: usize = 11;
    pub const OSC2_GAIN: usize = 12;
    pub const OSC2_TO_FILTER: usize = 13;
    pub const NOISE_ON: usize = 14;
    pub const NOISE_GAIN: usize = 15;
    pub const NOISE_TO_FILTER: usize = 16;
    pub const RETRIGGER: usize = 17;
    pub const PITCH_MOD1_SRC: usize = 18;
    pub const PITCH_MOD1_AMOUNT: usize = 19;
    pub const PITCH_MOD2_SRC: usize = 20;
    pub const PITCH_MOD2_AMOUNT: usize = 21;
    pub const FILTER_TYPE: usize = 22;
    pub const FILTER_FREQ: usize = 23;
    pub const FILTER_RES: usize = 24;
    pub const FILTER_KEY: usize = 25;
    pub const FILTER_HP: usize = 26;
    pub const FILTER_MOD1_SRC: usize = 27;
    pub const FILTER_MOD1_AMOUNT: usize = 28;
    pub const FILTER_MOD2_SRC: usize = 29;
    pub const FILTER_MOD2_AMOUNT: usize = 30;
    pub const ENV1_ATTACK: usize = 31;
    pub const ENV1_DECAY: usize = 32;
    pub const ENV1_SUSTAIN: usize = 33;
    pub const ENV1_RELEASE: usize = 34;
    pub const ENV2_ATTACK: usize = 35;
    pub const ENV2_DECAY: usize = 36;
    pub const ENV2_SUSTAIN: usize = 37;
    pub const ENV2_RELEASE: usize = 38;
    pub const ENV2_CYCLING: usize = 39;
    pub const ENV2_TILT: usize = 40;
    pub const ENV2_HOLD: usize = 41;
    pub const ENV2_RATE_MODE: usize = 42;
    pub const ENV2_RATE: usize = 43;
    pub const ENV2_RATIO: usize = 44;
    pub const ENV2_TIME: usize = 45;
    pub const ENV2_SYNC: usize = 46;
    pub const LFO_WAVE: usize = 47;
    pub const LFO_RATE_MODE: usize = 48;
    pub const LFO_RATE: usize = 49;
    pub const LFO_RATIO: usize = 50;
    pub const LFO_TIME: usize = 51;
    pub const LFO_SYNC: usize = 52;
    pub const LFO_RETRIGGER: usize = 53;
    pub const LFO_AMOUNT: usize = 54;
    pub const LFO_AMOUNT_MOD_SRC: usize = 55;
    pub const LFO_AMOUNT_MOD_AMOUNT: usize = 56;
    pub const MOD1_SRC: usize = 57;
    pub const MOD1_DST: usize = 58;
    pub const MOD1_AMOUNT: usize = 59;
    pub const MOD2_SRC: usize = 60;
    pub const MOD2_DST: usize = 61;
    pub const MOD2_AMOUNT: usize = 62;
    pub const MOD3_SRC: usize = 63;
    pub const MOD3_DST: usize = 64;
    pub const MOD3_AMOUNT: usize = 65;
    pub const VOICE_MODE: usize = 66;
    pub const VOICES: usize = 67;
    pub const MONO_THICKNESS: usize = 68;
    pub const STEREO_SPREAD: usize = 69;
    pub const UNISON_STRENGTH: usize = 70;
    pub const LEGATO: usize = 71;
    pub const GLIDE: usize = 72;
    pub const VARIATION: usize = 73;
    pub const VARIATION_SEED: usize = 74;
    pub const TRANSPOSE: usize = 75;
    pub const PB_RANGE: usize = 76;
    pub const NOTE_PB: usize = 77;
    pub const VOLUME: usize = 78;
    pub const VEL_TO_VOL: usize = 79;
    pub const LFO_ON: usize = 80;
    pub const SUB_ON: usize = 81;
    pub const SUB_OCT: usize = 82;
    pub const SUB_GAIN: usize = 83;
    pub const SUB_TO_FILTER: usize = 84;
    pub const LFO2_WAVE: usize = 85;
    pub const LFO2_RATE_MODE: usize = 86;
    pub const LFO2_RATE: usize = 87;
    pub const LFO2_RATIO: usize = 88;
    pub const LFO2_TIME: usize = 89;
    pub const LFO2_SYNC: usize = 90;
    pub const LFO2_RETRIGGER: usize = 91;
    pub const LFO2_AMOUNT: usize = 92;
    pub const LFO2_AMOUNT_MOD_SRC: usize = 93;
    pub const LFO2_AMOUNT_MOD_AMOUNT: usize = 94;
    pub const LFO2_ON: usize = 95;
}

/// Number of parameters.
pub const COUNT: usize = 96;

const fn osc1(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Osc 1")
}

const fn osc2(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Osc 2")
}

const fn noise(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Noise")
}

const fn pitch(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Pitch")
}

const fn filter(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Filter")
}

const fn env1(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Env 1")
}

const fn env2(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Env 2")
}

const fn lfo(spec: ParamSpec) -> ParamSpec {
    spec.in_group("LFO")
}

const fn lfo2(spec: ParamSpec) -> ParamSpec {
    spec.in_group("LFO 2")
}

const fn sub(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Sub")
}

const fn modulation(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Mod")
}

const fn voice(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Voice")
}

/// Every parameter of the instrument, in stable order.
pub static PARAMS: [ParamInfo; COUNT] = suhina_device_api::params(&[
    // Osc 1
    osc1(ParamSpec::toggle("osc1_on", "On", true)),
    osc1(ParamSpec::choice("osc1_wave", "Wave", &OSC1_WAVES, 4)),
    osc1(ParamSpec::integer("osc1_oct", "Octave", (-2, 3), 0, Unit::None)),
    osc1(ParamSpec::continuous("osc1_shape", "Shape", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    osc1(ParamSpec::choice("osc1_shape_mod_src", "Shape Mod Source", &SOURCES, 0)),
    osc1(ParamSpec::continuous(
        "osc1_shape_mod_amount",
        "Shape Mod Amount",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    osc1(ParamSpec::continuous("osc1_gain", "Gain", (-70.6, 6.0), -9.0, Unit::Decibels, Scale::Gain)),
    osc1(ParamSpec::toggle("osc1_to_filter", "To Filter", true)),
    // Osc 2
    osc2(ParamSpec::toggle("osc2_on", "On", true)),
    osc2(ParamSpec::choice("osc2_wave", "Wave", &OSC2_WAVES, 0)),
    osc2(ParamSpec::integer("osc2_oct", "Octave", (-2, 3), -1, Unit::None)),
    osc2(ParamSpec::continuous("osc2_detune", "Detune", (-7.0, 7.0), 0.07, Unit::Semitones, Scale::Linear)),
    osc2(ParamSpec::continuous("osc2_gain", "Gain", (-70.6, 6.0), -9.0, Unit::Decibels, Scale::Gain)),
    osc2(ParamSpec::toggle("osc2_to_filter", "To Filter", true)),
    // Noise
    noise(ParamSpec::toggle("noise_on", "On", false)),
    noise(ParamSpec::continuous("noise_gain", "Gain", (-70.6, 6.0), -18.0, Unit::Decibels, Scale::Gain)),
    noise(ParamSpec::toggle("noise_to_filter", "To Filter", true)),
    // Pitch
    pitch(ParamSpec::toggle("retrigger", "Retrigger", true)),
    pitch(ParamSpec::choice("pitch_mod1_src", "Pitch Mod 1 Source", &SOURCES, 0)),
    pitch(ParamSpec::continuous(
        "pitch_mod1_amount",
        "Pitch Mod 1 Amount",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    pitch(ParamSpec::choice("pitch_mod2_src", "Pitch Mod 2 Source", &SOURCES, 0)),
    pitch(ParamSpec::continuous(
        "pitch_mod2_amount",
        "Pitch Mod 2 Amount",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    // Filter
    filter(ParamSpec::choice("filter_type", "Mode", &FILTER_TYPES, 0)),
    filter(ParamSpec::continuous(
        "filter_freq",
        "Frequency",
        (20.0, 20_000.0),
        8_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )),
    filter(ParamSpec::continuous("filter_res", "Resonance", (0.0, 1.1), 0.12, Unit::Percent, Scale::Linear)),
    filter(ParamSpec::continuous("filter_key", "Key", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    filter(ParamSpec::continuous("filter_hp", "High-pass", (10.0, 20_500.0), 10.0, Unit::Hertz, Scale::Logarithmic)),
    filter(ParamSpec::choice("filter_mod1_src", "Filter Freq Mod 1 Source", &SOURCES, 0)),
    filter(ParamSpec::continuous(
        "filter_mod1_amount",
        "Filter Freq Mod 1 Amount",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    filter(ParamSpec::choice("filter_mod2_src", "Filter Freq Mod 2 Source", &SOURCES, 0)),
    filter(ParamSpec::continuous(
        "filter_mod2_amount",
        "Filter Freq Mod 2 Amount",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    // Env 1
    env1(ParamSpec::continuous("env1_attack", "Attack", (0.0005, 60.0), 0.004, Unit::Seconds, Scale::Logarithmic)),
    env1(ParamSpec::continuous("env1_decay", "Decay", (0.0005, 60.0), 0.35, Unit::Seconds, Scale::Logarithmic)),
    env1(ParamSpec::continuous("env1_sustain", "Sustain", (0.0, 1.0), 0.75, Unit::Percent, Scale::Linear)),
    env1(ParamSpec::continuous("env1_release", "Release", (0.001, 60.0), 0.3, Unit::Seconds, Scale::Logarithmic)),
    // Env 2
    env2(ParamSpec::continuous("env2_attack", "Attack", (0.0005, 60.0), 0.01, Unit::Seconds, Scale::Logarithmic)),
    env2(ParamSpec::continuous("env2_decay", "Decay", (0.0005, 60.0), 0.5, Unit::Seconds, Scale::Logarithmic)),
    env2(ParamSpec::continuous("env2_sustain", "Sustain", (0.0, 1.0), 0.25, Unit::Percent, Scale::Linear)),
    env2(ParamSpec::continuous("env2_release", "Release", (0.001, 60.0), 0.4, Unit::Seconds, Scale::Logarithmic)),
    env2(ParamSpec::toggle("env2_cycling", "Cycling", false)),
    env2(ParamSpec::continuous("env2_tilt", "Tilt", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    env2(ParamSpec::continuous("env2_hold", "Hold", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    env2(ParamSpec::choice("env2_rate_mode", "Rate Mode", &RATE_MODES, 0)),
    env2(ParamSpec::continuous("env2_rate", "Rate", (0.17, 1_700.0), 2.0, Unit::Hertz, Scale::Logarithmic)),
    env2(ParamSpec::continuous("env2_ratio", "Ratio", (0.25, 32.0), 2.0, Unit::None, Scale::Logarithmic)),
    env2(ParamSpec::continuous("env2_time", "Time", (0.001, 60.0), 0.5, Unit::Seconds, Scale::Logarithmic)),
    env2(ParamSpec::choice("env2_sync", "Sync", &SYNC_NAMES, DEFAULT_SYNC)),
    // LFO
    lfo(ParamSpec::choice("lfo_wave", "Wave", &LFO_WAVES, 0)),
    lfo(ParamSpec::choice("lfo_rate_mode", "Rate Mode", &RATE_MODES, 0)),
    lfo(ParamSpec::continuous("lfo_rate", "Rate", (0.02, 1_000.0), 2.0, Unit::Hertz, Scale::Logarithmic)),
    lfo(ParamSpec::continuous("lfo_ratio", "Ratio", (0.25, 32.0), 1.0, Unit::None, Scale::Logarithmic)),
    lfo(ParamSpec::continuous("lfo_time", "Time", (0.001, 60.0), 0.5, Unit::Seconds, Scale::Logarithmic)),
    lfo(ParamSpec::choice("lfo_sync", "Sync", &SYNC_NAMES, DEFAULT_SYNC)),
    lfo(ParamSpec::toggle("lfo_retrigger", "Retrigger", true)),
    lfo(ParamSpec::continuous("lfo_amount", "Amount", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    lfo(ParamSpec::choice("lfo_amount_mod_src", "Amount Mod Source", &SOURCES, 0)),
    lfo(ParamSpec::continuous(
        "lfo_amount_mod_amount",
        "Amount Mod Amount",
        (0.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    // Mod matrix
    modulation(ParamSpec::choice("mod1_src", "Mod 1 Source", &SOURCES, 0)),
    modulation(ParamSpec::choice("mod1_dst", "Mod 1 Destination", &DESTINATIONS, 0)),
    modulation(ParamSpec::continuous("mod1_amount", "Mod 1 Amount", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    modulation(ParamSpec::choice("mod2_src", "Mod 2 Source", &SOURCES, 0)),
    modulation(ParamSpec::choice("mod2_dst", "Mod 2 Destination", &DESTINATIONS, 0)),
    modulation(ParamSpec::continuous("mod2_amount", "Mod 2 Amount", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    modulation(ParamSpec::choice("mod3_src", "Mod 3 Source", &SOURCES, 0)),
    modulation(ParamSpec::choice("mod3_dst", "Mod 3 Destination", &DESTINATIONS, 0)),
    modulation(ParamSpec::continuous("mod3_amount", "Mod 3 Amount", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    // Voice & global
    voice(ParamSpec::choice("voice_mode", "Mode", &VOICE_MODES, 0)),
    voice(ParamSpec::choice("voices", "Voices", &VOICE_COUNTS, 2)),
    voice(ParamSpec::continuous("mono_thickness", "Thickness", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    voice(ParamSpec::continuous("stereo_spread", "Spread", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    voice(ParamSpec::continuous("unison_strength", "Strength", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear)),
    voice(ParamSpec::toggle("legato", "Legato", false)),
    voice(ParamSpec::continuous("glide", "Glide", (0.0, 2.0), 0.0, Unit::Seconds, Scale::Linear)),
    voice(ParamSpec::continuous("variation", "Variation", (0.0, 1.0), 0.15, Unit::Percent, Scale::Linear)),
    voice(ParamSpec::integer("variation_seed", "Serial", (0, 65_535), 1, Unit::None)),
    voice(ParamSpec::integer("transpose", "Transpose", (-48, 48), 0, Unit::Semitones)),
    voice(ParamSpec::continuous("pitch_bend_range", "PB Range", (0.0, 12.0), 2.0, Unit::Semitones, Scale::Linear)),
    voice(ParamSpec::toggle("note_pb", "Note PB", true)),
    voice(ParamSpec::continuous("volume", "Volume", (-70.6, 0.0), -8.0, Unit::Decibels, Scale::Gain)),
    voice(ParamSpec::continuous("vel_to_vol", "Vel > Vol", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    lfo(ParamSpec::toggle("lfo_on", "On", true)),
    // Sub oscillator: a band-limited square below the played note, independent of Osc 2.
    sub(ParamSpec::toggle("sub_on", "On", false)),
    sub(ParamSpec::integer("sub_oct", "Octave", (-2, 0), -1, Unit::None)),
    sub(ParamSpec::continuous("sub_gain", "Gain", (-70.6, 6.0), -12.0, Unit::Decibels, Scale::Gain)),
    sub(ParamSpec::toggle("sub_to_filter", "To Filter", true)),
    // Second LFO, with the same waves, rates and amount controls as the first.
    lfo2(ParamSpec::choice("lfo2_wave", "Wave", &LFO_WAVES, 0)),
    lfo2(ParamSpec::choice("lfo2_rate_mode", "Rate Mode", &RATE_MODES, 0)),
    lfo2(ParamSpec::continuous("lfo2_rate", "Rate", (0.02, 1_000.0), 2.0, Unit::Hertz, Scale::Logarithmic)),
    lfo2(ParamSpec::continuous("lfo2_ratio", "Ratio", (0.25, 32.0), 1.0, Unit::None, Scale::Logarithmic)),
    lfo2(ParamSpec::continuous("lfo2_time", "Time", (0.001, 60.0), 0.5, Unit::Seconds, Scale::Logarithmic)),
    lfo2(ParamSpec::choice("lfo2_sync", "Sync", &SYNC_NAMES, DEFAULT_SYNC)),
    lfo2(ParamSpec::toggle("lfo2_retrigger", "Retrigger", true)),
    lfo2(ParamSpec::continuous("lfo2_amount", "Amount", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    lfo2(ParamSpec::choice("lfo2_amount_mod_src", "Amount Mod Source", &SOURCES, 0)),
    lfo2(ParamSpec::continuous(
        "lfo2_amount_mod_amount",
        "Amount Mod Amount",
        (0.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    )),
    lfo2(ParamSpec::toggle("lfo2_on", "On", true)),
]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_match_the_parameter_ids() {
        let ids: Vec<&str> = PARAMS.iter().map(|p| &*p.id).collect();
        for (name, index) in [
            ("osc1_on", p::OSC1_ON),
            ("osc1_to_filter", p::OSC1_TO_FILTER),
            ("osc2_on", p::OSC2_ON),
            ("noise_to_filter", p::NOISE_TO_FILTER),
            ("retrigger", p::RETRIGGER),
            ("filter_mod2_amount", p::FILTER_MOD2_AMOUNT),
            ("env1_attack", p::ENV1_ATTACK),
            ("env2_attack", p::ENV2_ATTACK),
            ("env2_sync", p::ENV2_SYNC),
            ("lfo_wave", p::LFO_WAVE),
            ("lfo_on", p::LFO_ON),
            ("lfo_amount_mod_amount", p::LFO_AMOUNT_MOD_AMOUNT),
            ("mod1_src", p::MOD1_SRC),
            ("mod3_amount", p::MOD3_AMOUNT),
            ("voice_mode", p::VOICE_MODE),
            ("vel_to_vol", p::VEL_TO_VOL),
            ("sub_on", p::SUB_ON),
            ("sub_to_filter", p::SUB_TO_FILTER),
            ("lfo2_wave", p::LFO2_WAVE),
            ("lfo2_amount_mod_amount", p::LFO2_AMOUNT_MOD_AMOUNT),
            ("lfo2_on", p::LFO2_ON),
        ] {
            assert_eq!(ids.get(index), Some(&name), "{name}");
        }
        assert_eq!(ids.len(), COUNT);
    }
}
