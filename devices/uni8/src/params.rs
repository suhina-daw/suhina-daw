// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Parameter table and stable indices of the Uni8 instrument.

use suhina_device_api::{ParamInfo, ParamSpec, Scale, Unit};

/// Waveforms available to both main oscillators.
pub const OSC_WAVES: [&str; 3] = ["Saw", "Triangle", "Pulse"];
/// Sub-oscillator waveforms.
pub const SUB_WAVES: [&str; 2] = ["Square", "Triangle"];
/// Filter modes.
pub const FILTER_MODES: [&str; 3] = ["Low-pass", "Band-pass", "High-pass"];
/// LFO waveforms.
pub const LFO_WAVES: [&str; 5] = ["Sine", "Triangle", "Saw", "Square", "S&H"];
/// Tempo-synced LFO divisions.
pub const LFO_SYNC_NAMES: [&str; 6] = ["1 Bar", "1/2", "1/4", "1/8", "1/16", "1/32"];
/// Length of each synced LFO division in beats.
pub const LFO_SYNC_BEATS: [f64; 6] = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125];
/// Index of "1/8" in [`LFO_SYNC_NAMES`].
pub const DEFAULT_LFO_SYNC: usize = 3;
/// Voice modes.
pub const VOICE_MODES: [&str; 3] = ["Poly", "Mono", "Unison"];

/// Stable parameter indices, in [`PARAMS`] order.
pub mod p {
    pub const OSC1_WAVE: usize = 0;
    pub const OSC1_COARSE: usize = 1;
    pub const OSC1_FINE: usize = 2;
    pub const OSC1_PULSE_WIDTH: usize = 3;
    pub const OSC1_LEVEL: usize = 4;
    pub const OSC2_WAVE: usize = 5;
    pub const OSC2_COARSE: usize = 6;
    pub const OSC2_FINE: usize = 7;
    pub const OSC2_PULSE_WIDTH: usize = 8;
    pub const OSC2_LEVEL: usize = 9;
    pub const SUB_WAVE: usize = 10;
    pub const SUB_LEVEL: usize = 11;
    pub const NOISE_LEVEL: usize = 12;
    pub const FILTER_MODE: usize = 13;
    pub const FILTER_CUTOFF: usize = 14;
    pub const FILTER_RESONANCE: usize = 15;
    pub const FILTER_KEY_TRACK: usize = 16;
    pub const FILTER_ENV_AMOUNT: usize = 17;
    pub const FILTER_ENV_ATTACK: usize = 18;
    pub const FILTER_ENV_DECAY: usize = 19;
    pub const FILTER_ENV_SUSTAIN: usize = 20;
    pub const FILTER_ENV_RELEASE: usize = 21;
    pub const AMP_ENV_ATTACK: usize = 22;
    pub const AMP_ENV_DECAY: usize = 23;
    pub const AMP_ENV_SUSTAIN: usize = 24;
    pub const AMP_ENV_RELEASE: usize = 25;
    pub const LFO_WAVE: usize = 26;
    pub const LFO_RATE: usize = 27;
    pub const LFO_SYNC: usize = 28;
    pub const LFO_SYNCED_RATE: usize = 29;
    pub const LFO_PITCH_AMOUNT: usize = 30;
    pub const LFO_FILTER_AMOUNT: usize = 31;
    pub const LFO_PWM_AMOUNT: usize = 32;
    pub const VOICE_MODE: usize = 33;
    pub const LEGATO: usize = 34;
    pub const UNISON_SPREAD: usize = 35;
    pub const GLIDE: usize = 36;
    pub const PITCH_BEND_RANGE: usize = 37;
    pub const VOLUME: usize = 38;
    pub const VEL_TO_AMP: usize = 39;
    pub const VEL_TO_FILTER: usize = 40;
    pub const AT_TO_AMP: usize = 41;
    pub const AT_TO_FILTER: usize = 42;
    pub const COUNT: usize = 43;
}

const fn osc1(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Osc 1")
}

const fn osc2(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Osc 2")
}

const fn sub(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Sub")
}

const fn noise(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Noise")
}

const fn filter(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Filter")
}

const fn filter_env(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Filter Env")
}

const fn amp_env(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Amp Env")
}

const fn lfo(spec: ParamSpec) -> ParamSpec {
    spec.in_group("LFO")
}

const fn voice(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Voice")
}

const fn pitch(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Pitch")
}

const fn master(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Master")
}

const fn expression(spec: ParamSpec) -> ParamSpec {
    spec.in_group("Expression")
}

/// The number of parameters of the instrument.
pub const COUNT: usize = p::COUNT;

/// Every parameter of the instrument, in stable order.
pub static PARAMS: [ParamInfo; COUNT] = suhina_device_api::params(&[
    // Osc 1
    osc1(ParamSpec::choice("osc1_wave", "Wave", &OSC_WAVES, 0)),
    osc1(ParamSpec::integer("osc1_coarse", "Coarse", (-24, 24), 0, Unit::Semitones)),
    osc1(ParamSpec::continuous("osc1_fine", "Fine", (-100.0, 100.0), 0.0, Unit::None, Scale::Linear)),
    osc1(ParamSpec::continuous("osc1_pulse_width", "Pulse Width", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    osc1(ParamSpec::continuous("osc1_level", "Level", (-70.6, 6.0), -3.0, Unit::Decibels, Scale::Gain)),
    // Osc 2
    osc2(ParamSpec::choice("osc2_wave", "Wave", &OSC_WAVES, 2)),
    osc2(ParamSpec::integer("osc2_coarse", "Coarse", (-24, 24), 0, Unit::Semitones)),
    osc2(ParamSpec::continuous("osc2_fine", "Fine", (-100.0, 100.0), 7.0, Unit::None, Scale::Linear)),
    osc2(ParamSpec::continuous("osc2_pulse_width", "Pulse Width", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    osc2(ParamSpec::continuous("osc2_level", "Level", (-70.6, 6.0), -6.0, Unit::Decibels, Scale::Gain)),
    // Sub and noise
    sub(ParamSpec::choice("sub_wave", "Wave", &SUB_WAVES, 0)),
    sub(ParamSpec::continuous("sub_level", "Level", (-70.6, 6.0), -9.0, Unit::Decibels, Scale::Gain)),
    noise(ParamSpec::continuous("noise_level", "Level", (-70.6, 6.0), -70.6, Unit::Decibels, Scale::Gain)),
    // Filter
    filter(ParamSpec::choice("filter_mode", "Mode", &FILTER_MODES, 0)),
    filter(ParamSpec::continuous(
        "filter_cutoff",
        "Cutoff",
        (20.0, 20_000.0),
        1_800.0,
        Unit::Hertz,
        Scale::Logarithmic,
    )),
    filter(ParamSpec::continuous("filter_resonance", "Resonance", (0.0, 1.0), 0.2, Unit::Percent, Scale::Linear)),
    filter(ParamSpec::continuous("filter_key_track", "Key Track", (0.0, 2.0), 0.5, Unit::Percent, Scale::Linear)),
    filter(ParamSpec::continuous("filter_env_amount", "Env Amount", (-1.0, 1.0), 0.45, Unit::Percent, Scale::Linear)),
    // Filter envelope
    filter_env(ParamSpec::continuous(
        "filter_env_attack",
        "Attack",
        (0.0005, 20.0),
        0.005,
        Unit::Seconds,
        Scale::Logarithmic,
    )),
    filter_env(ParamSpec::continuous(
        "filter_env_decay",
        "Decay",
        (0.0005, 20.0),
        0.4,
        Unit::Seconds,
        Scale::Logarithmic,
    )),
    filter_env(ParamSpec::continuous("filter_env_sustain", "Sustain", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear)),
    filter_env(ParamSpec::continuous(
        "filter_env_release",
        "Release",
        (0.001, 20.0),
        0.35,
        Unit::Seconds,
        Scale::Logarithmic,
    )),
    // Amplitude envelope
    amp_env(ParamSpec::continuous(
        "amp_env_attack",
        "Attack",
        (0.0005, 20.0),
        0.005,
        Unit::Seconds,
        Scale::Logarithmic,
    )),
    amp_env(ParamSpec::continuous("amp_env_decay", "Decay", (0.0005, 20.0), 0.5, Unit::Seconds, Scale::Logarithmic)),
    amp_env(ParamSpec::continuous("amp_env_sustain", "Sustain", (0.0, 1.0), 0.75, Unit::Percent, Scale::Linear)),
    amp_env(ParamSpec::continuous(
        "amp_env_release",
        "Release",
        (0.001, 20.0),
        0.35,
        Unit::Seconds,
        Scale::Logarithmic,
    )),
    // LFO
    lfo(ParamSpec::choice("lfo_wave", "Wave", &LFO_WAVES, 0)),
    lfo(ParamSpec::continuous("lfo_rate", "Rate", (0.02, 40.0), 5.0, Unit::Hertz, Scale::Logarithmic)),
    lfo(ParamSpec::toggle("lfo_sync", "Sync", false)),
    lfo(ParamSpec::choice("lfo_synced_rate", "Synced Rate", &LFO_SYNC_NAMES, DEFAULT_LFO_SYNC)),
    lfo(ParamSpec::continuous("lfo_pitch_amount", "To Pitch", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    lfo(ParamSpec::continuous("lfo_filter_amount", "To Filter", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    lfo(ParamSpec::continuous("lfo_pwm_amount", "To PWM", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear)),
    // Voice
    voice(ParamSpec::choice("voice_mode", "Voice Mode", &VOICE_MODES, 0)),
    voice(ParamSpec::toggle("legato", "Legato", false)),
    voice(ParamSpec::continuous("unison_spread", "Unison Spread", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)),
    // Pitch
    pitch(ParamSpec::continuous("glide", "Glide", (0.0, 2.0), 0.0, Unit::Seconds, Scale::Linear)),
    pitch(ParamSpec::continuous(
        "pitch_bend_range",
        "Pitch Bend Range",
        (0.0, 12.0),
        2.0,
        Unit::Semitones,
        Scale::Linear,
    )),
    // Master
    master(ParamSpec::continuous("volume", "Volume", (-70.6, 0.0), -6.0, Unit::Decibels, Scale::Gain)),
    // Expression
    expression(ParamSpec::continuous("vel_to_amp", "Vel > Amp", (0.0, 1.0), 0.4, Unit::Percent, Scale::Linear)),
    expression(ParamSpec::continuous("vel_to_filter", "Vel > Filter", (0.0, 1.0), 0.25, Unit::Percent, Scale::Linear)),
    expression(ParamSpec::continuous("at_to_amp", "Aftertouch > Amp", (0.0, 1.0), 0.3, Unit::Percent, Scale::Linear)),
    expression(ParamSpec::continuous(
        "at_to_filter",
        "Aftertouch > Filter",
        (0.0, 1.0),
        0.5,
        Unit::Percent,
        Scale::Linear,
    )),
]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_match_the_parameter_ids() {
        let ids: Vec<&str> = PARAMS.iter().map(|p| &*p.id).collect();
        for (name, index) in [
            ("osc1_wave", p::OSC1_WAVE),
            ("osc1_level", p::OSC1_LEVEL),
            ("osc2_wave", p::OSC2_WAVE),
            ("osc2_level", p::OSC2_LEVEL),
            ("sub_wave", p::SUB_WAVE),
            ("noise_level", p::NOISE_LEVEL),
            ("filter_mode", p::FILTER_MODE),
            ("filter_env_amount", p::FILTER_ENV_AMOUNT),
            ("filter_env_attack", p::FILTER_ENV_ATTACK),
            ("amp_env_attack", p::AMP_ENV_ATTACK),
            ("lfo_wave", p::LFO_WAVE),
            ("lfo_synced_rate", p::LFO_SYNCED_RATE),
            ("lfo_pwm_amount", p::LFO_PWM_AMOUNT),
            ("voice_mode", p::VOICE_MODE),
            ("legato", p::LEGATO),
            ("unison_spread", p::UNISON_SPREAD),
            ("glide", p::GLIDE),
            ("pitch_bend_range", p::PITCH_BEND_RANGE),
            ("volume", p::VOLUME),
            ("vel_to_amp", p::VEL_TO_AMP),
            ("at_to_filter", p::AT_TO_FILTER),
        ] {
            assert_eq!(ids.get(index), Some(&name), "{name}");
        }
        assert_eq!(ids.len(), p::COUNT);
    }
}
