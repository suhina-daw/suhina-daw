// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Double Bass's parameter table and stable ids (`docs/spec/double-bass.md`).

use suhina_device_api::{ParamInfo, ParamSpec, Scale, Unit, params};

/// Parameter ids as indices into [`PARAMS`].
pub mod p {
    pub const BRIDGE_DISTANCE: usize = 0;
    pub const BOW_NOISE: usize = 1;
    pub const VIBRATO_DEPTH: usize = 2;
    pub const RELEASE: usize = 3;
    pub const MUTE: usize = 4;
    pub const PIZZICATO: usize = 5;
    pub const ARTICULATION: usize = 6;
    /// Appended after Retake so existing projects retain their choice indices.
    pub const RECORDED: f64 = 6.0;
    pub const SHORT_BOW: f64 = 7.0;
    pub const HARMONIC: usize = 7;
    pub const EXPRESSION_CC: usize = 8;
    pub const PAN: usize = 9;
    pub const VOLUME: usize = 10;
    pub const MIC_BLEND: usize = 11;
    pub const ROOM: usize = 12;
    pub const FINISH: usize = 13;
    pub const POST_ON: usize = 14;
}

/// Number of parameters.
pub const COUNT: usize = 15;

const SPECS: [ParamSpec; COUNT] = [
    ParamSpec::continuous("bridge_distance", "Sounding Point", (8.0, 70.0), 55.0, Unit::None, Scale::Linear)
        .in_group("Bow"),
    ParamSpec::continuous("bow_noise", "Bow Noise", (0.0, 1.0), 0.09, Unit::Percent, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("vibrato_depth", "Vibrato Depth", (0.0, 80.0), 10.0, Unit::None, Scale::Linear)
        .in_group("Fingers"),
    ParamSpec::continuous("release", "Bow Lift / Decay", (0.02, 0.23), 0.23, Unit::Seconds, Scale::Linear)
        .in_group("Strings"),
    ParamSpec::toggle("mute", "Mute", false).in_group("Performance"),
    ParamSpec::toggle("pizzicato", "Pizzicato", false).in_group("Performance"),
    ParamSpec::choice(
        "articulation",
        "Articulation",
        &["Auto", "Detache", "Martele", "Spiccato", "Tremolo", "Retake", "Recorded", "Short Bow"],
        0,
    )
    .in_group("Performance"),
    ParamSpec::choice(
        "harmonic",
        "Harmonic",
        &[
            "Off",
            "Natural Octave",
            "Natural Twelfth",
            "Natural 15th",
            "Artificial Octave",
            "Artificial Twelfth",
            "Artificial 15th",
        ],
        0,
    )
    .in_group("Performance"),
    ParamSpec::choice("expression_cc", "Expression CC", &["CC11", "CC1", "Aftertouch"], 0).in_group("Performance"),
    ParamSpec::continuous("pan", "Pan", (-1.0, 1.0), 0.0, Unit::Balance, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("volume", "Volume", (-36.0, 12.0), 0.0, Unit::Decibels, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("mic_blend", "Mic Blend", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("room", "Room", (0.0, 1.0), 0.28, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("finish", "Finish", (0.0, 1.0), 0.51, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::toggle("post_on", "Room / Finish", true).in_group("Output"),
];

/// The instrument's parameters, in [`p`] order.
pub static PARAMS: [ParamInfo; COUNT] = params(&SPECS);

/// What a newly added Double Bass starts with: a complete set of smart Spectral defaults for
/// every parameter. Existing projects keep the values stored with their device.
pub const NEW_DEVICE: [(&str, f64); COUNT] = [
    ("bridge_distance", 55.0),
    ("bow_noise", 0.09),
    ("vibrato_depth", 10.0),
    ("release", 0.23),
    ("mute", 0.0),
    ("pizzicato", 0.0),
    ("articulation", 0.0),
    ("harmonic", 0.0),
    ("expression_cc", 0.0),
    ("pan", 0.0),
    ("volume", 0.0),
    ("mic_blend", 0.35),
    ("room", 0.28),
    ("finish", 0.51),
    ("post_on", 1.0),
];
