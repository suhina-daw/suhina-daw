// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum Synth's parameters (`docs/spec/drum-synth.md` › Parameters): the Voice choice, the shared
//! Volume, and one group per voice. Every voice keeps its own settings when another voice is
//! chosen.

use suhina_device_api::{ParamInfo, Scale, Unit};
use suhina_dsp::gain::SILENCE_DB;

/// Parameter indices, in parameter order.
pub mod param {
    pub const VOICE: usize = 0;
    pub const VOLUME: usize = 1;

    pub const KICK_PITCH: usize = 2;
    pub const KICK_SWEEP: usize = 3;
    pub const KICK_SWEEP_TIME: usize = 4;
    pub const KICK_DECAY: usize = 5;
    pub const KICK_CLICK: usize = 6;
    pub const KICK_DRIVE: usize = 7;
    pub const KICK_TONE: usize = 8;

    pub const SNARE_TUNE: usize = 9;
    pub const SNARE_BODY_DECAY: usize = 10;
    pub const SNARE_NOISE_LEVEL: usize = 11;
    pub const SNARE_NOISE_DECAY: usize = 12;
    pub const SNARE_NOISE_COLOR: usize = 13;
    pub const SNARE_BALANCE: usize = 14;

    pub const HIHAT_TUNE: usize = 15;
    pub const HIHAT_DECAY: usize = 16;
    pub const HIHAT_BANDPASS: usize = 17;
    pub const HIHAT_HIGHPASS: usize = 18;
    pub const HIHAT_NOISE: usize = 19;
    pub const HIHAT_CHOKE: usize = 20;

    pub const CLAP_BURSTS: usize = 21;
    pub const CLAP_SPACING: usize = 22;
    pub const CLAP_TAIL: usize = 23;
    pub const CLAP_BANDPASS: usize = 24;
    pub const CLAP_WIDTH: usize = 25;

    pub const TOM_PITCH: usize = 26;
    pub const TOM_BEND: usize = 27;
    pub const TOM_BEND_TIME: usize = 28;
    pub const TOM_DECAY: usize = 29;
    pub const TOM_SKIN: usize = 30;

    pub const CYMBAL_TUNE: usize = 31;
    pub const CYMBAL_DECAY: usize = 32;
    pub const CYMBAL_BRIGHTNESS: usize = 33;
    pub const CYMBAL_RING: usize = 34;
    pub const CYMBAL_NOISE: usize = 35;

    pub const COUNT: usize = 36;
}

pub use param::COUNT;

/// The voice choices, in `voice` option order.
pub const VOICE_NAMES: [&str; 6] = ["Kick", "Snare", "Hi-hat", "Clap", "Tom", "Cymbal"];

/// The choke group options: Off, then groups 1 to 4.
pub const CHOKE_NAMES: [&str; 5] = ["Off", "1", "2", "3", "4"];

/// The lowest Volume, -70 dB, where the gain is exactly silence (`dsp::gain::db_to_gain_or_silence`).
pub const VOLUME_MIN_DB: f64 = SILENCE_DB as f64;
/// The highest Volume.
pub const VOLUME_MAX_DB: f64 = 6.0;

pub static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::choice("voice", "Voice", &VOICE_NAMES, 0),
    ParamInfo::continuous("volume", "Volume", (VOLUME_MIN_DB, VOLUME_MAX_DB), 0.0, Unit::Decibels, Scale::Linear),
    // Kick
    ParamInfo::in_group("Kick").continuous("kick_pitch", "Pitch", (30.0, 120.0), 55.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::in_group("Kick").continuous("kick_sweep", "Pitch Sweep", (0.0, 4.0), 2.0, Unit::Octaves, Scale::Linear),
    ParamInfo::in_group("Kick").continuous(
        "kick_sweep_time",
        "Sweep Time",
        (0.001, 0.2),
        0.04,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Kick").continuous("kick_decay", "Decay", (0.02, 2.0), 0.4, Unit::Seconds, Scale::Logarithmic),
    ParamInfo::in_group("Kick").continuous("kick_click", "Click", (0.0, 1.0), 0.3, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Kick").continuous("kick_drive", "Drive", (0.0, 1.0), 0.2, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Kick").continuous(
        "kick_tone",
        "Tone",
        (200.0, 20_000.0),
        4_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    // Snare
    ParamInfo::in_group("Snare").continuous(
        "snare_tune",
        "Tune",
        (100.0, 400.0),
        180.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Snare").continuous(
        "snare_body_decay",
        "Body Decay",
        (0.01, 0.5),
        0.12,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Snare").continuous(
        "snare_noise_level",
        "Noise Level",
        (0.0, 1.0),
        0.8,
        Unit::Percent,
        Scale::Linear,
    ),
    ParamInfo::in_group("Snare").continuous(
        "snare_noise_decay",
        "Noise Decay",
        (0.01, 1.0),
        0.18,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Snare").continuous(
        "snare_noise_color",
        "Noise Color",
        (1_000.0, 12_000.0),
        3_500.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Snare").continuous(
        "snare_balance",
        "Tone Balance",
        (0.0, 1.0),
        0.5,
        Unit::Percent,
        Scale::Linear,
    ),
    // Hi-hat
    ParamInfo::in_group("Hi-hat").continuous("hihat_tune", "Tune", (-24.0, 24.0), 0.0, Unit::Semitones, Scale::Linear),
    ParamInfo::in_group("Hi-hat").continuous(
        "hihat_decay",
        "Decay",
        (0.005, 2.0),
        0.08,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Hi-hat").continuous(
        "hihat_bandpass",
        "Band-pass",
        (3_000.0, 16_000.0),
        8_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Hi-hat").continuous(
        "hihat_highpass",
        "High-pass",
        (1_000.0, 12_000.0),
        5_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Hi-hat").continuous("hihat_noise", "Noise Mix", (0.0, 1.0), 0.4, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Hi-hat").choice("hihat_choke", "Choke Group", &CHOKE_NAMES, 0),
    // Clap
    ParamInfo::in_group("Clap").integer("clap_bursts", "Bursts", (1, 6), 3, Unit::None),
    ParamInfo::in_group("Clap").continuous(
        "clap_spacing",
        "Burst Spacing",
        (0.002, 0.03),
        0.01,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Clap").continuous(
        "clap_tail",
        "Tail Decay",
        (0.02, 1.0),
        0.25,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Clap").continuous(
        "clap_bandpass",
        "Band-pass",
        (500.0, 5_000.0),
        1_200.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Clap").continuous(
        "clap_width",
        "Band-pass Width",
        (0.2, 3.0),
        1.0,
        Unit::Octaves,
        Scale::Linear,
    ),
    // Tom
    ParamInfo::in_group("Tom").continuous("tom_pitch", "Pitch", (50.0, 400.0), 120.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::in_group("Tom").continuous("tom_bend", "Pitch Bend", (0.0, 2.0), 0.7, Unit::Octaves, Scale::Linear),
    ParamInfo::in_group("Tom").continuous(
        "tom_bend_time",
        "Bend Time",
        (0.005, 0.5),
        0.08,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Tom").continuous("tom_decay", "Decay", (0.03, 2.0), 0.5, Unit::Seconds, Scale::Logarithmic),
    ParamInfo::in_group("Tom").continuous("tom_skin", "Skin Noise", (0.0, 1.0), 0.25, Unit::Percent, Scale::Linear),
    // Cymbal
    ParamInfo::in_group("Cymbal").continuous("cymbal_tune", "Tune", (-24.0, 24.0), 0.0, Unit::Semitones, Scale::Linear),
    ParamInfo::in_group("Cymbal").continuous(
        "cymbal_decay",
        "Decay",
        (0.1, 8.0),
        2.5,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Cymbal").continuous(
        "cymbal_brightness",
        "Brightness",
        (1_000.0, 12_000.0),
        4_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Cymbal").continuous("cymbal_ring", "Ring Mod", (0.0, 1.0), 0.4, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Cymbal").continuous(
        "cymbal_noise",
        "Noise Mix",
        (0.0, 1.0),
        0.4,
        Unit::Percent,
        Scale::Linear,
    ),
];
