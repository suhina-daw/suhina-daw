// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Double Bass's parameter table and stable ids (`docs/spec/double-bass.md`).

use suhina_device_api::{ParamInfo, ParamSpec, Scale, Unit, params};

/// Parameter ids as indices into [`PARAMS`].
pub mod p {
    pub const BOW_FORCE: usize = 0;
    pub const BOW_SPEED: usize = 1;
    pub const BRIDGE_DISTANCE: usize = 2;
    pub const ROSIN: usize = 3;
    pub const BOW_NOISE: usize = 4;
    pub const FINGER_PRESSURE: usize = 5;
    pub const VIBRATO_DEPTH: usize = 6;
    pub const VIBRATO_RATE: usize = 7;
    pub const DAMPING: usize = 8;
    pub const RELEASE: usize = 9;
    pub const BODY: usize = 10;
    pub const BODY_KNOCK: usize = 11;
    pub const STRING_PREP: usize = 12;
    pub const MUTE: usize = 13;
    pub const PIZZICATO: usize = 14;
    pub const QUALITY: usize = 15;
    pub const PAN: usize = 16;
    pub const VOLUME: usize = 17;
    pub const PLAY_MODE: usize = 18;
    pub const EXPRESSION_CC: usize = 19;
    pub const LEGATO_TIME: usize = 20;
    pub const VIBRATO_DELAY: usize = 21;
    pub const ATTACK_SHARPNESS: usize = 22;
    pub const HUMANIZE: usize = 23;
    pub const AUTO_BOW: usize = 24;
    pub const EXPRESSION_MIN: usize = 25;
    pub const EXPRESSION_MAX: usize = 26;
    pub const BOW_REVERSAL: usize = 27;
    pub const SHIFT_FEATHERING: usize = 28;
    pub const STRING_CROSSING_DIP: usize = 29;
    pub const LEGATO_THRESHOLD: usize = 30;
    pub const HAIR_TILT: usize = 31;
    pub const STROKE_VARIATION: usize = 32;
    pub const BOW_ENGAGEMENT: usize = 33;
    pub const ARTICULATION: usize = 34;
    pub const PRESSURE_VIBRATO: usize = 35;
    pub const HARMONIC: usize = 36;
    pub const STRING_RESONANCE: usize = 37;
    pub const BODY_AIR: usize = 38;
    pub const CHORD_ROLL: usize = 39;
    pub const MIC_BLEND: usize = 40;
    pub const ROOM: usize = 41;
    pub const FINISH: usize = 42;
    pub const POST_ON: usize = 43;
    pub const PERFORMANCE_PROFILE: usize = 44;
    pub const ENGINE: usize = 45;
}

/// Number of parameters.
pub const COUNT: usize = 46;

const SPECS: [ParamSpec; COUNT] = [
    ParamSpec::continuous("bow_force", "Bow Force", (0.05, 4.0), 1.15, Unit::None, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("bow_speed", "Bow Speed", (0.02, 1.2), 0.24, Unit::None, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("bridge_distance", "Sounding Point", (8.0, 70.0), 55.0, Unit::None, Scale::Linear)
        .in_group("Bow"),
    ParamSpec::continuous("rosin", "Rosin Friction", (0.0, 1.0), 0.57, Unit::Percent, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("bow_noise", "Bow Noise", (0.0, 1.0), 0.09, Unit::Percent, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("finger_pressure", "Finger Pressure", (0.0, 1.0), 0.87, Unit::Percent, Scale::Linear)
        .in_group("Fingers"),
    ParamSpec::continuous("vibrato_depth", "Vibrato Depth", (0.0, 80.0), 0.0, Unit::None, Scale::Linear)
        .in_group("Fingers"),
    ParamSpec::continuous("vibrato_rate", "Vibrato Rate", (3.0, 9.0), 4.6, Unit::Hertz, Scale::Linear)
        .in_group("Fingers"),
    ParamSpec::continuous("damping", "String Damping", (0.0, 1.0), 0.45, Unit::Percent, Scale::Linear)
        .in_group("Strings"),
    ParamSpec::continuous("release", "Bow Lift / Decay", (0.02, 1.5), 0.30, Unit::Seconds, Scale::Linear)
        .in_group("Strings"),
    ParamSpec::continuous("body", "Body Resonance", (0.0, 1.0), 0.32, Unit::Percent, Scale::Linear).in_group("Body"),
    ParamSpec::continuous("body_knock", "Body Knock", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear).in_group("Body"),
    ParamSpec::continuous("string_prep", "String Prep", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear).in_group("Body"),
    ParamSpec::toggle("mute", "Mute", false).in_group("Body"),
    ParamSpec::toggle("pizzicato", "Pizzicato", false).in_group("Body"),
    ParamSpec::choice("quality", "Quality", &["Low", "Balanced", "High"], 1).in_group("Body"),
    ParamSpec::continuous("pan", "Pan", (-1.0, 1.0), 0.0, Unit::Balance, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("volume", "Volume", (-36.0, 12.0), 0.0, Unit::Decibels, Scale::Linear).in_group("Output"),
    ParamSpec::choice("play_mode", "Play Mode", &["Expression", "LegatoMono", "RawPhysics"], 0).in_group("Performance"),
    ParamSpec::choice("expression_cc", "Expression CC", &["CC11", "CC1", "Aftertouch"], 0).in_group("Performance"),
    ParamSpec::continuous("legato_time", "Transition / Glide", (0.0, 0.5), 0.08, Unit::Seconds, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("vibrato_delay", "Vibrato Delay", (0.0, 2.0), 0.20, Unit::Seconds, Scale::Linear)
        .in_group("Fingers"),
    ParamSpec::continuous("attack_sharpness", "Attack Sharpness", (0.0, 1.0), 0.55, Unit::Percent, Scale::Linear)
        .in_group("Bow"),
    ParamSpec::continuous("humanize", "Humanize", (0.0, 1.0), 0.20, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::toggle("auto_bow", "Auto Bow Direction", true).in_group("Performance"),
    ParamSpec::continuous("expression_min", "Expression Min", (0.30, 1.0), 0.40, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("expression_max", "Expression Max", (0.30, 1.0), 1.0, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("bow_reversal", "Bow Reversal Window", (0.0, 0.08), 0.02, Unit::Seconds, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("shift_feathering", "Shift Feathering", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("string_crossing_dip", "String-Crossing Dip", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("legato_threshold", "Legato Threshold", (0.0, 250.0), 30.0, Unit::None, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("hair_tilt", "Hair Tilt", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear).in_group("Bow"),
    ParamSpec::continuous("stroke_variation", "Stroke Variation", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("bow_engagement", "Bow Engagement", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear)
        .in_group("Bow"),
    ParamSpec::choice(
        "articulation",
        "Articulation",
        &["Auto", "Detache", "Martele", "Spiccato", "Tremolo", "Retake"],
        0,
    )
    .in_group("Performance"),
    ParamSpec::continuous("pressure_vibrato", "Pressure Vibrato", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear)
        .in_group("Fingers"),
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
    .in_group("Fingers"),
    ParamSpec::continuous("string_resonance", "String Resonance", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear)
        .in_group("Body"),
    ParamSpec::continuous("body_air", "Body / Air", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear).in_group("Body"),
    ParamSpec::continuous("chord_roll", "Chord Roll", (0.0, 0.12), 0.0, Unit::Seconds, Scale::Linear)
        .in_group("Performance"),
    ParamSpec::continuous("mic_blend", "Mic Blend", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("room", "Room", (0.0, 1.0), 0.25, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::continuous("finish", "Finish", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear).in_group("Output"),
    ParamSpec::toggle("post_on", "Room / Finish", false).in_group("Output"),
    ParamSpec::choice(
        "performance_profile",
        "Performance Profile",
        &["Manual", "Classical Cantabile", "Dry / Intimate", "Expressive Live"],
        0,
    )
    .in_group("Performance"),
    ParamSpec::choice("engine", "Engine", &["Waveguide", "Spectral"], 1).in_group("Performance"),
];

/// The instrument's parameters, in [`p`] order.
pub static PARAMS: [ParamInfo; COUNT] = params(&SPECS);

/// What a newly added Double Bass starts with beside the bare parameter defaults: an expressive,
/// safe performance setup with instrument-appropriate bow force/speed, bow lift, gentle vibrato,
/// humanized transitions and the room/finish stage enabled. Existing projects keep the values
/// stored with their device.
pub const NEW_DEVICE: [(&str, f64); 37] = [
    ("play_mode", 0.0),
    ("expression_cc", 0.0),
    ("bow_force", 1.15),
    ("bow_speed", 0.24),
    ("rosin", 0.57),
    ("bow_noise", 0.09),
    ("finger_pressure", 0.87),
    ("vibrato_depth", 10.0),
    ("vibrato_rate", 4.8),
    ("vibrato_delay", 0.32),
    ("damping", 0.45),
    ("release", 0.30),
    ("body", 0.32),
    ("attack_sharpness", 0.58),
    ("legato_time", 0.12),
    ("humanize", 0.21),
    ("auto_bow", 1.0),
    ("expression_min", 0.45),
    ("expression_max", 1.0),
    ("bow_reversal", 0.026),
    ("shift_feathering", 0.35),
    ("string_crossing_dip", 0.40),
    ("legato_threshold", 35.0),
    ("hair_tilt", 0.55),
    ("stroke_variation", 0.20),
    ("bow_engagement", 0.65),
    ("articulation", 0.0),
    ("pressure_vibrato", 0.50),
    ("harmonic", 0.0),
    ("string_resonance", 0.85),
    ("body_air", 0.25),
    ("chord_roll", 0.02),
    ("mic_blend", 0.35),
    ("room", 0.28),
    ("finish", 0.51),
    ("post_on", 1.0),
    ("performance_profile", 1.0),
];
