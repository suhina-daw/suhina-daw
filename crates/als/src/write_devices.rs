// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina's built-in devices that have a Live counterpart, written as that Live device: the
//! reverse of `devices.rs`, element for element (`docs/spec/als-format.md` › Writing a Live Set).
//! A value the reader would not read back the same is written as the nearest one Live holds, and
//! a value Live has no place for is listed in the warnings.

use suhina_model::{Device, DeviceParam};

use crate::xml::Xml;

/// How a Suhina value is stored in Live's element.
#[derive(Clone, Copy)]
enum Store {
    /// The same number.
    Same,
    /// The same number, a choice from a list (a mode, a type): Live cannot modulate it.
    Step,
    /// An on/off switch: `true` when the value is 0.5 or more.
    Flag,
    /// An on/off switch that is on when ours is off (EQ Three's band switches are our kills).
    NotFlag,
    /// Ours times this (milliseconds from seconds, decibels from fractions).
    Times(f64),
    /// Ours in decibels as a linear gain, with `floor` dB and below as `at_floor`.
    Gain { floor: f64, at_floor: f64 },
    /// Ours plus this.
    Plus(f64),
    /// This minus ours.
    Minus(f64),
}

impl Store {
    fn number(self, value: f64) -> f64 {
        match self {
            Self::Same | Self::Step | Self::Flag | Self::NotFlag => value,
            Self::Times(by) => value * by,
            Self::Gain { floor, at_floor } => {
                if value <= floor {
                    at_floor
                } else {
                    10f64.powf(value / 20.0)
                }
            }
            Self::Plus(by) => value + by,
            Self::Minus(from) => from - value,
        }
    }
}

/// One value: our parameter id, Live's element, how it is stored, and whether Live keeps it as
/// a plain value (`<name Value=…/>`) rather than an automatable one (`<name><Manual …/></name>`).
struct Field {
    ours: &'static str,
    theirs: &'static str,
    store: Store,
    plain: bool,
}

const fn f(ours: &'static str, theirs: &'static str, store: Store) -> Field {
    Field { ours, theirs, store, plain: false }
}

const fn plain(ours: &'static str, theirs: &'static str, store: Store) -> Field {
    Field { ours, theirs, store, plain: true }
}

use Store::{Flag, Minus, NotFlag, Plus, Same, Step, Times};

const REVERB: &[Field] = &[
    f("predelay", "PreDelay", Times(1000.0)),
    f("lowCut", "BandHighOn", Flag),
    f("highCut", "BandLowOn", Flag),
    f("inputFrequency", "BandFreq", Same),
    f("inputWidth", "BandWidth", Same),
    f("spin", "SpinOn", Flag),
    f("spinRate", "EarlyReflectModFreq", Same),
    f("spinAmount", "EarlyReflectModDepth", Same),
    f("shape", "DiffuseDelay", Same),
    f("highDamping", "ShelfHighOn", Flag),
    f("highDampingType", "HighFilterType", Step),
    f("highDampingFrequency", "ShelfHiFreq", Same),
    f("highDampingGain", "ShelfHiGain", Same),
    f("lowDamping", "ShelfLowOn", Flag),
    f("lowDampingFrequency", "ShelfLoFreq", Same),
    f("lowDampingGain", "ShelfLoGain", Same),
    f("diffusion", "AllPassGain", Same),
    f("scale", "AllPassSize", Same),
    f("chorus", "ChorusOn", Flag),
    f("chorusRate", "SizeModFreq", Same),
    f("chorusAmount", "SizeModDepth", Same),
    f("size", "RoomSize", Same),
    f("smooth", "SizeSmoothing", Step),
    f("decay", "DecayTime", Times(1000.0)),
    f("freeze", "FreezeOn", Flag),
    f("flat", "FlatOn", Flag),
    f("cut", "CutOn", Flag),
    f("stereo", "StereoSeparation", Same),
    f("density", "RoomType", Step),
    // Reflect and Diffuse are linear gains from 0.03 up (-30.4576 dB).
    f("reflect", "MixReflect", Store::Gain { floor: -30.4576, at_floor: 0.03 }),
    f("diffuse", "MixDiffuse", Store::Gain { floor: -30.4576, at_floor: 0.03 }),
    f("mix", "MixDirect", Same),
];

const DELAY: &[Field] = &[
    f("transition", "DelayLine_SmoothingMode", Step),
    f("link", "DelayLine_Link", Flag),
    f("pingPong", "DelayLine_PingPong", Flag),
    f("syncLeft", "DelayLine_SyncL", Flag),
    f("syncRight", "DelayLine_SyncR", Flag),
    f("timeLeft", "DelayLine_TimeL", Same),
    f("timeRight", "DelayLine_TimeR", Same),
    f("sixteenthsLeft", "DelayLine_SyncedSixteenthL", Step),
    f("sixteenthsRight", "DelayLine_SyncedSixteenthR", Step),
    f("offsetLeft", "DelayLine_OffsetL", Same),
    f("offsetRight", "DelayLine_OffsetR", Same),
    f("feedback", "Feedback", Same),
    f("freeze", "Freeze", Flag),
    f("filter", "Filter_On", Flag),
    f("filterFrequency", "Filter_Frequency", Same),
    f("filterWidth", "Filter_Bandwidth", Same),
    f("lfoMode", "Modulation_TimeMode", Step),
    f("lfoRate", "Modulation_Frequency", Same),
    f("lfoTime", "Modulation_Time", Same),
    f("lfoSynced", "Modulation_SyncedRate", Step),
    f("lfoSixteenths", "Modulation_Sixteenth", Same),
    f("lfoShape", "Modulation_Waveform", Step),
    f("lfoMorph", "Modulation_Morph", Same),
    f("lfoToTime", "Modulation_AmountTime", Same),
    f("lfoToFilter", "Modulation_AmountFilter", Same),
    f("mix", "DryWet", Same),
];

const SATURATOR: &[Field] = &[
    f("drive", "PreDrive", Same),
    f("type", "Type", Step),
    f("threshold", "BassShaperThreshold", Same),
    f("postClip", "PostClip", Step),
    f("output", "PostDrive", Same),
    f("mix", "DryWet", Same),
    f("color", "ColorOn", Flag),
    f("colorLow", "BaseDrive", Times(36.0)),
    f("colorHigh", "ColorDepth", Times(24.0)),
    f("colorFrequency", "ColorFrequency", Same),
    f("colorWidth", "ColorWidth", Same),
    f("shaperDrive", "WsDrive", Same),
    f("shaperCurve", "WsCurve", Same),
    f("shaperDepth", "WsDepth", Same),
    f("shaperLinear", "WsLin", Same),
    f("shaperDamp", "WsDamp", Same),
    f("shaperPeriod", "WsPeriod", Same),
    f("dcFilter", "PreDcFilter", Flag),
];

const DJ_EQ: &[Field] = &[
    f("low", "GainLo", Store::Gain { floor: -70.0, at_floor: 0.0 }),
    f("mid", "GainMid", Store::Gain { floor: -70.0, at_floor: 0.0 }),
    f("high", "GainHi", Store::Gain { floor: -70.0, at_floor: 0.0 }),
    f("lowKill", "LowOn", NotFlag),
    f("midKill", "MidOn", NotFlag),
    f("highKill", "HighOn", NotFlag),
    f("lowFrequency", "FreqLo", Same),
    f("highFrequency", "FreqHi", Same),
    f("slope", "Slope", Step),
];

const PITCH: &[Field] = &[
    f("pitch", "Pitch", Same),
    f("pitchDegrees", "PitchScaleDegrees", Same),
    f("followScale", "UseCurrentScale", Flag),
    f("lowest", "Lowest", Same),
    f("range", "Range", Same),
    f("mode", "RangeMode", Step),
];

const MULTIBAND: &[Field] = &[
    f("lowCrossover", "SplitLowMid", Same),
    f("highCrossover", "SplitMidHigh", Same),
    f("peak", "EnvelopeIsPeak", Flag),
    f("softKnee", "SoftKnee", Flag),
    f("amount", "GlobalAmount", Same),
    f("time", "GlobalTime", Same),
    f("output", "OutputGain", Same),
];

/// Multiband Dynamics' fields for each band, `{}` standing for our band and Live's.
const MULTIBAND_BAND: &[(&str, &str, Store, bool)] = &[
    ("On", "Active", Flag, false),
    ("Input", "InputGain", Same, false),
    ("AboveThreshold", "AboveThreshold", Same, false),
    ("BelowThreshold", "BelowThreshold", Same, false),
    // Live's ratios on their own scales: our slope is 1 + above and 1 − below.
    ("AboveSlope", "AboveRatio", Plus(-1.0), false),
    ("BelowSlope", "BelowRatio", Minus(1.0), false),
    ("Attack", "Attack", Times(1000.0), false),
    ("Release", "Release", Times(1000.0), false),
    ("Gain", "Gain", Same, false),
    ("Solo", "Solo", Flag, true),
];

const UTILITY: &[Field] = &[
    f("gain", "Gain", Store::Gain { floor: -70.0, at_floor: 0.0 }),
    f("balance", "Balance", Same),
    f("mono", "Mono", Flag),
    f("bassMono", "BassMono", Flag),
    f("bassMonoFrequency", "BassMonoFrequency", Same),
    plain("bassMonoListen", "BassMonoAudition", Flag),
    f("invertLeft", "PhaseInvertL", Flag),
    f("invertRight", "PhaseInvertR", Flag),
    f("dcFilter", "DcFilter", Flag),
    f("mute", "Mute", Flag),
];

/// Live's element and default name for a Suhina device that has a Live counterpart.
pub(crate) fn live_device(id: &str) -> Option<&'static str> {
    Some(match id {
        "utility" => "StereoGain",
        "reverb" => "Reverb",
        "delay" => "Delay",
        "saturator" => "Saturator",
        "eq" => "Eq8",
        "dj-eq" => "FilterEQ3",
        "multiband" => "MultibandDynamics",
        "pitch" => "MidiPitcher",
        "sampler" => "OriginalSimpler",
        _ => return None,
    })
}

/// The device's values that were written, so the rest can be listed as left out.
struct Written<'a> {
    params: &'a [DeviceParam],
    used: Vec<&'a str>,
}

impl<'a> Written<'a> {
    fn new(params: &'a [DeviceParam]) -> Self {
        Self { params, used: Vec::new() }
    }

    fn get(&mut self, id: &str) -> Option<f64> {
        let param = self.params.iter().find(|p| p.id == id)?;
        self.used.push(param.id.as_str());
        Some(param.value)
    }

    fn mark(&mut self, id: &str) {
        if let Some(param) = self.params.iter().find(|p| p.id == id) {
            self.used.push(param.id.as_str());
        }
    }

    /// The ids that were not written.
    fn rest(&self) -> Vec<&'a str> {
        self.params.iter().map(|p| p.id.as_str()).filter(|id| !self.used.contains(id)).collect()
    }
}

fn write_field(x: &mut Xml, theirs: &str, store: Store, plain: bool, value: f64) {
    let flag = match store {
        Flag => Some(value >= 0.5),
        NotFlag => Some(value < 0.5),
        _ => None,
    };
    match (flag, plain) {
        (Some(on), true) => x.value(theirs, on),
        (Some(on), false) => {
            x.manual(theirs, on);
        }
        (None, true) => x.value(theirs, store.number(value)),
        (None, false) if matches!(store, Step) => {
            x.manual_step(theirs, store.number(value));
        }
        (None, false) => {
            x.manual(theirs, store.number(value));
        }
    }
}

fn write_fields(x: &mut Xml, fields: &[Field], values: &mut Written) {
    for field in fields {
        if let Some(value) = values.get(field.ours) {
            write_field(x, field.theirs, field.store, field.plain, value);
        }
    }
}

/// Writes the inside of a built-in device's Live element (`On` and `UserName` are written by the
/// caller). Returns the parameters it left out, and notes about values Live holds differently.
pub(crate) fn write_builtin(
    x: &mut Xml,
    device: &Device,
    id: &str,
    info: crate::write_sampler::SampleInfo,
    notes: &mut Vec<String>,
) -> Vec<String> {
    let mut values = Written::new(&device.params);
    match id {
        "reverb" => write_fields(x, REVERB, &mut values),
        "delay" => write_fields(x, DELAY, &mut values),
        "saturator" => write_fields(x, SATURATOR, &mut values),
        "dj-eq" => write_fields(x, DJ_EQ, &mut values),
        "pitch" => write_fields(x, PITCH, &mut values),
        "multiband" => {
            write_fields(x, MULTIBAND, &mut values);
            for (ours, theirs) in [("low", "Low"), ("mid", "Mid"), ("high", "High")] {
                for (field, element, store, plain) in MULTIBAND_BAND {
                    if let Some(value) = values.get(&format!("{ours}{field}")) {
                        write_field(x, &format!("{element}{theirs}"), *store, *plain, value);
                    }
                }
            }
        }
        "utility" => utility(x, &mut values, notes),
        "eq" => eq(x, &mut values, notes),
        "sampler" => crate::write_sampler::sampler(x, device, info, &mut |id| values.mark(id), notes),
        _ => {}
    }
    values.rest().into_iter().map(str::to_string).collect()
}

/// Live's Utility (`StereoGain`): Mid/Side is a mode of its Width knob (`devices.rs` › utility).
fn utility(x: &mut Xml, values: &mut Written, notes: &mut Vec<String>) {
    write_fields(x, UTILITY, values);
    let mid_side = values.get("midSide").unwrap_or(0.0);
    let width = values.get("width");
    if mid_side != 0.0 {
        if width.is_some_and(|w| (w - 1.0).abs() > 1e-9) {
            notes.push("Utility: Live's Width is either a width or Mid/Side; the width is left at 100 %".into());
        }
        x.value("MidSideBalanceOn", true);
        x.manual("MidSideBalance", mid_side + 1.0);
    } else {
        x.value("MidSideBalanceOn", false);
        if let Some(width) = width {
            x.manual("StereoWidth", width);
        }
    }
    // Ours: 0 Stereo, 1 Left, 2 Right, 3 Swap. Live: 0 Left, 1 Stereo, 2 Right, 3 Swap.
    if let Some(channel) = values.get("channel") {
        let live = match channel.round() as i64 {
            1 => 0.0,
            2 => 2.0,
            3 => 3.0,
            _ => 1.0,
        };
        x.manual_step("ChannelMode", live);
    }
}

/// Our EQ band type (and a cut's Slope) as EQ Eight's filter type, the reverse of
/// `suhina_model::eq_legacy_type`; `None` for a type EQ Eight does not have.
fn eq_eight_type(kind: f64, slope: Option<f64>) -> Option<f64> {
    let steep = slope.unwrap_or(1.0) >= 3.5;
    Some(match kind.round() as i64 {
        0 if steep => 0.0,
        0 => 1.0,
        1 => 2.0,
        2 => 3.0,
        3 => 4.0,
        4 => 5.0,
        5 if steep => 7.0,
        5 => 6.0,
        _ => return None,
    })
}

/// Live's EQ Eight (`Eq8`): our bands 1–8 are its curve A and bands 9–16 its curve B; Live's
/// Mode (Stereo, Left/Right, Mid/Side) comes from where bands 1–16 are placed, the reverse of
/// `suhina_model::eq_two_curves_to_slots`.
fn eq(x: &mut Xml, values: &mut Written, notes: &mut Vec<String>) {
    if let Some(v) = values.get("output") {
        x.manual("GlobalGain", v);
    }
    if let Some(v) = values.get("scale") {
        x.manual("Scale", v);
    }
    if let Some(v) = values.get("adaptiveQ") {
        x.manual("AdaptiveQ", v >= 0.5);
    }
    let place = |values: &mut Written, band: usize| values.get(&format!("a{band}Place")).unwrap_or(0.0).round();
    let in_use = |values: &mut Written, band: usize| values.get(&format!("a{band}InUse"));
    let first = place(values, 1);
    let second = place(values, 9);
    let mode = match (first as i64, second as i64) {
        (1, 2) => 1.0,
        (3, 4) => 2.0,
        _ => 0.0,
    };
    let mut odd_places = false;
    for band in 1..=8 {
        let (a, b) = (place(values, band), place(values, band + 8));
        let expected = match mode as i64 {
            1 => (1.0, 2.0),
            2 => (3.0, 4.0),
            _ => (0.0, 0.0),
        };
        odd_places |= (a, b) != expected;
        let used = in_use(values, band + 8);
        if mode == 0.0 && used.is_some_and(|u| u >= 0.5) {
            odd_places = true;
        }
        // Bands 1–8 are always in use in EQ Eight.
        in_use(values, band);
    }
    if odd_places {
        notes.push(
            "EQ: Live's EQ Eight has eight bands per side in one mode; bands placed otherwise play as curve A only"
                .into(),
        );
    }
    x.value("Mode", mode);
    let mut no_type = false;
    for band in 0..8 {
        x.open(&format!("Bands.{band}"), &[]);
        for (set, offset) in [("ParameterA", 1), ("ParameterB", 9)] {
            let n = band + offset;
            let id = |field: &str| format!("a{n}{field}");
            let on = values.get(&id("On"));
            let kind = values.get(&id("Type"));
            let slope = values.get(&id("Slope"));
            let frequency = values.get(&id("Frequency"));
            let gain = values.get(&id("Gain"));
            let q = values.get(&id("Q"));
            if [on, kind, frequency, gain, q].iter().all(Option::is_none) {
                continue;
            }
            x.open(set, &[]);
            if let Some(on) = on {
                x.manual("IsOn", on >= 0.5);
            }
            if let Some(kind) = kind {
                match eq_eight_type(kind, slope) {
                    Some(mode) => {
                        x.manual_step("Mode", mode);
                    }
                    None => no_type = true,
                }
            }
            if let Some(v) = frequency {
                x.manual("Freq", v);
            }
            if let Some(v) = gain {
                x.manual("Gain", v);
            }
            if let Some(v) = q {
                x.manual("Q", v);
            }
            x.close(set);
        }
        x.close(&format!("Bands.{band}"));
    }
    if no_type {
        notes.push("EQ: EQ Eight has no tilt shelves; those bands are bells in Live".into());
    }
    // Bands 17–24 have no place in EQ Eight; `rest` lists them.
}

#[cfg(test)]
#[path = "write_devices_tests.rs"]
mod tests;
