// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Live's own devices that map onto Suhina's built-in effects and instruments (ADR 0004). Each mapping follows
//! `docs/spec/als-format.md` › Devices: the element Live stores, the unit of every value, and
//! the Suhina parameter it becomes. Parameter ids are the devices' stable ids
//! (`devices/<name>` in this repository).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use roxmltree::{Node, NodeId};
use suhina_model::{DeviceParam, StretchMode};

use crate::{boolean, number, path, value};

/// Gain at or below this (in dB) is the Suhina utility's silence.
const SILENCE_DB: f64 = -70.0;

/// One stored value of an automatable parameter: a number (`FloatEvent`, `EnumEvent`) or a
/// switch (`BoolEvent`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Stored {
    Number(f64),
    Flag(bool),
}

thread_local! {
    /// While a mapping is probed: the `Manual` elements whose values are replaced, and by what
    /// (two at once to see whether they act on each other, [`interacting`]).
    static PROBE: Cell<Probe> = const { Cell::new([None, None]) };
}

/// The values a probe replaces, by their `Manual` elements.
type Probe = [Option<(NodeId, Stored)>; 2];

/// Stored numbers that tell a parameter apart: across every range a mapped device stores (0 to 1,
/// −1 to 1, choices from 0, decibels, milliseconds, hertz), at least two of them convert to
/// different values.
const PROBE_NUMBERS: [Stored; 10] = [
    Stored::Number(0.0),
    Stored::Number(1.0),
    Stored::Number(0.5),
    Stored::Number(-1.0),
    Stored::Number(2.0),
    Stored::Number(3.0),
    Stored::Number(-12.0),
    Stored::Number(100.0),
    Stored::Number(1_000.0),
    Stored::Number(10_000.0),
];

/// Above this many automated parameters, skip the quadratic probe and hold every lane back. A pair
/// took about 2 ms on a desktop, so this many take about a second.
const MAX_INTERACTING_PARAMETERS: usize = 32;

/// The value the mapping reads at the element at `names` below `node` while it is probed, if that
/// is the element being probed.
fn probed(node: Node, names: &[&str]) -> Option<Stored> {
    let element = path(node, names)?.id();
    PROBE.with(Cell::get).into_iter().flatten().find(|(id, _)| *id == element).map(|(_, stored)| stored)
}

/// An automatable value at `names`, the path to its `Manual` element: the probed value while an
/// envelope's points are converted, else the stored one.
fn manual_at(node: Node, names: &[&str]) -> Option<f64> {
    match probed(node, names) {
        Some(Stored::Number(v)) => Some(v),
        Some(Stored::Flag(on)) => Some(toggle(on)),
        None => number(node, names),
    }
}

fn manual_flag_at(node: Node, names: &[&str]) -> Option<bool> {
    match probed(node, names) {
        Some(Stored::Number(v)) => Some(v != 0.0),
        Some(Stored::Flag(on)) => Some(on),
        None => boolean(node, names),
    }
}

/// A Suhina parameter an envelope drives: its id, and its value for each of the envelope's.
pub(crate) type Driven = (String, Vec<Option<f64>>);

/// What the built-in device at `device` makes of each value in `values` stored in its
/// automatable parameter whose `Manual` element is `manual`: each Suhina parameter it drives, in
/// the device's order, with one value per stored value (`None` where that one gives it none),
/// converted exactly as the device's own value is (`docs/spec/als-format.md` › Automation ›
/// Suhina), and the warnings converting them gave (once each). Most drive one; an EQ's filter type
/// drives the band's Type and a cut's Slope. `None` when the device has no counterpart or the
/// parameter drives none of its counterpart's parameters. A Simpler or Sampler is read as
/// [`sampler`] reads it with its filter moving; one of its parameters that drives several of
/// Suhina's, or one that is only there at some values (a loop switch, a glide mode), has no lane
/// of its own and is `None` too; `moves` is what the device's envelopes move
/// ([`SamplerMoves::of`]).
pub(crate) fn automated(
    device: Node,
    manual: Node,
    values: &[Stored],
    moves: SamplerMoves,
) -> Option<(Vec<Driven>, Vec<String>)> {
    let moves = SamplerMoves { lfo_heard: moves.lfo_heard, ..SamplerMoves::ALL };
    if device.tag_name().name() == "Roar" {
        let index = RoarIndex::new(device);
        return automated_with(device, values, |stored, warn| {
            PROBE.with(|p| p.set([Some((manual.id(), stored)), None]));
            let params = Some(lion_indexed(&index, warn));
            PROBE.with(|p| p.set([None, None]));
            params
        });
    }
    automated_with(device, values, |stored, warn| {
        PROBE.with(|p| p.set([Some((manual.id(), stored)), None]));
        let params = if plays_in_sampler(device) {
            sampler(device, moves, warn).map(|import| import.params)
        } else {
            builtin(device, warn).map(|(_, _, params)| params)
        };
        PROBE.with(|p| p.set([None, None]));
        params
    })
}

/// The shared part of [`automated`]: probes the fixed values to find which parameters a
/// conversion drives, then converts every envelope value through `convert`.
fn automated_with(
    device: Node,
    values: &[Stored],
    mut convert: impl FnMut(Stored, &mut dyn FnMut(String)) -> Option<Vec<DeviceParam>>,
) -> Option<(Vec<Driven>, Vec<String>)> {
    // The fixed test values are not the file's: what they warn about is nobody's concern.
    // The parameters this one drives are those that change between fixed test values, never
    // the envelope's own: those can all convert alike (a constant envelope at a limit).
    let probes = probes(*values.first()?);
    let readings: Vec<Vec<DeviceParam>> = probes.iter().filter_map(|probe| convert(*probe, &mut |_| {})).collect();
    let find = |params: &[DeviceParam], id: &str| params.iter().find(|p| p.id == id).map(|p| p.value);
    let mut driven: Vec<Driven> = Vec::new();
    for param in readings.iter().flatten() {
        let moves = || readings.iter().any(|reading| find(reading, &param.id) != Some(param.value));
        if !driven.iter().any(|(id, _)| *id == param.id) && moves() {
            driven.push((param.id.clone(), Vec::with_capacity(values.len())));
        }
    }
    if driven.is_empty() {
        return None;
    }
    // A sample player's lane is one parameter that is there at every value: one that drives
    // several, or adds or removes a group of them, is left for the warning.
    if plays_in_sampler(device) {
        let same_set = readings.windows(2).all(|pair| pair[0].len() == pair[1].len());
        if driven.len() != 1 || readings.len() != probes.len() || !same_set {
            return None;
        }
    }
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for value in values {
        let params = convert(*value, &mut |w| {
            if seen.insert(w.clone()) {
                warnings.push(w);
            }
        });
        for (id, converted) in &mut driven {
            converted.push(params.as_deref().and_then(|params| find(params, id)));
        }
    }
    Some((driven, warnings))
}

/// The fixed test values for a parameter that stores values like `stored`.
fn probes(stored: Stored) -> &'static [Stored] {
    match stored {
        Stored::Flag(_) => &[Stored::Flag(false), Stored::Flag(true)],
        Stored::Number(_) => &PROBE_NUMBERS,
    }
}

/// The `Manual` elements among the sampler `device`'s `automated` ones (each with a value its
/// envelope stores) whose lanes would play wrong beside another one's. Each lane is converted with
/// the device's other values as stored, which holds only while the two act on separate
/// parameters: not when both move one of the sampler's (the filter's switch and its type), nor
/// when one changes what the other converts to (the region's start and length make its end).
/// Such pairs get no lanes and stay in the warning. Probed in pairs, so a third parameter
/// acting on both is not seen. Above the cap, all automated parameters stay in the warning.
pub(crate) fn interacting(device: Node, automated: &[(Node, Stored)]) -> HashSet<NodeId> {
    if automated.len() > MAX_INTERACTING_PARAMETERS {
        return automated.iter().map(|(manual, _)| manual.id()).collect();
    }
    let read = |probe: Probe| {
        PROBE.with(|p| p.set(probe));
        let params = sampler(device, SamplerMoves::ALL, &mut |_| {}).map(|import| import.params);
        PROBE.with(|p| p.set([None, None]));
        params
    };
    let mut found = HashSet::new();
    // Read as the probed ones are, without the sample's tempo, or every parameter would seem to
    // take the tempo away: the probe names the device itself, which is no `Manual` element, so no
    // value is replaced.
    let Some(stored) = read([Some((device.id(), Stored::Flag(false))), None]) else { return found };
    // Each parameter alone at each of its test values, read once.
    let alone: Vec<Vec<Option<Vec<DeviceParam>>>> = automated
        .iter()
        .map(|(manual, kind)| probes(*kind).iter().map(|v| read([Some((manual.id(), *v)), None])).collect())
        .collect();
    for (i, (a, kind_a)) in automated.iter().enumerate() {
        for (j, (b, kind_b)) in automated.iter().enumerate().skip(i + 1) {
            let apart = probes(*kind_a).iter().enumerate().all(|(x, va)| {
                probes(*kind_b).iter().enumerate().all(|(y, vb)| {
                    let both = read([Some((a.id(), *va)), Some((b.id(), *vb))]);
                    let one = alone.get(i).and_then(|r| r.get(x)).and_then(Option::as_deref);
                    let other = alone.get(j).and_then(|r| r.get(y)).and_then(Option::as_deref);
                    separate(&stored, one, other, both.as_deref())
                })
            });
            if !apart {
                found.insert(a.id());
                found.insert(b.id());
            }
        }
    }
    found
}

/// Whether `both`, read with two parameters at test values, is what each makes alone (`one`,
/// `other`) with the device as `stored` otherwise: no parameter moved by both, and each one's
/// change the same with the other moved.
fn separate(
    stored: &[DeviceParam],
    one: Option<&[DeviceParam]>,
    other: Option<&[DeviceParam]>,
    both: Option<&[DeviceParam]>,
) -> bool {
    let (Some(one), Some(other), Some(both)) = (one, other, both) else { return false };
    let find = |params: &[DeviceParam], id: &str| params.iter().find(|p| p.id == id).map(|p| p.value);
    let ids: HashSet<&str> = [stored, one, other, both].into_iter().flatten().map(|p| p.id.as_str()).collect();
    ids.into_iter().all(|id| {
        let (given, by_one, by_other) = (find(stored, id), find(one, id), find(other, id));
        let expected = match (by_one != given, by_other != given) {
            (true, true) => return false,
            (true, false) => by_one,
            (false, _) => by_other,
        };
        find(both, id) == expected
    })
}

/// If `node` is a Live device with a Suhina counterpart: the Suhina device id, a default
/// name, and the parameter values. `warn` gets notes about values that could not be read.
pub(crate) fn builtin(
    node: Node,
    warn: &mut dyn FnMut(String),
) -> Option<(&'static str, &'static str, Vec<DeviceParam>)> {
    match node.tag_name().name() {
        "StereoGain" => Some(("utility", "Utility", utility(node, warn))),
        "Reverb" => Some(("reverb", "Reverb", reverb(node, warn))),
        "Delay" => Some(("delay", "Delay", delay(node, warn))),
        "Saturator" => Some(("saturator", "Saturator", saturator(node, warn))),
        "DrumBuss" => Some(("drum-enhancer", "Drum Enhancer", drum_enhancer(node, warn))),
        "Eq8" => Some(("eq", "EQ", eq(node, warn))),
        "FilterEQ3" => Some(("dj-eq", "DJ EQ", eq3(node, warn))),
        "MultibandDynamics" => Some(("multiband", "Multiband", multiband(node, warn))),
        "Roar" => Some(("lion", "Lion", lion(node, warn))),
        "GlueCompressor" => Some(("bus-compressor", "Bus Compressor", bus_compressor(node, warn))),
        "MidiPitcher" => Some(("pitch", "Pitch", pitch(node, warn))),
        _ => None,
    }
}

/// An automatable value: `<name>/Manual@Value`.
fn manual(node: Node, name: &str) -> Option<f64> {
    manual_at(node, &[name, "Manual"])
}

fn manual_flag(node: Node, name: &str) -> Option<bool> {
    manual_flag_at(node, &[name, "Manual"])
}

/// A plain (not automatable) flag: `<name>@Value`.
fn plain_flag(node: Node, name: &str) -> Option<bool> {
    path(node, &[name]).and_then(|n| n.attribute("Value")).and_then(|v| match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })
}

/// The sampler's `warp_mode` choice for a stretch mode: its choices are listed in
/// `StretchMode`'s order.
fn stretch_index(mode: StretchMode) -> f64 {
    match mode {
        StretchMode::Repitch => 0.,
        StretchMode::Rhythmic => 1.,
        StretchMode::Tonal => 2.,
        StretchMode::Texture => 3.,
        StretchMode::Smooth => 4.,
        StretchMode::HighQuality => 5.,
    }
}

fn toggle(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

/// A stepped value stored as a number (`<name>/Manual@Value`) as an option index below `count`;
/// anything else is noted and left out, so the device keeps its default.
fn step(node: Node, name: &str, count: usize, what: &str, warn: &mut dyn FnMut(String)) -> Option<f64> {
    stepped_value(manual(node, name), count, what, warn)
}

/// The conversion of [`step`], for a value already read.
fn stepped_value(stored: Option<f64>, count: usize, what: &str, warn: &mut dyn FnMut(String)) -> Option<f64> {
    let stored = stored?;
    let index = stored.round();
    if (0.0..count as f64).contains(&index) {
        Some(index)
    } else {
        warn(format!("{what} {stored} is not understood; using the default"));
        None
    }
}

/// Collects a device's values, leaving out the ones that are missing.
#[derive(Default)]
struct Params(Vec<DeviceParam>);

impl Params {
    /// Adds `value` under `id` when there is one and it is finite.
    fn set(&mut self, id: &str, value: Option<f64>) {
        if let Some(value) = value.filter(|v| v.is_finite()) {
            self.0.push(DeviceParam::new(id, value));
        }
    }
}

/// Lowest level of the reverb's Reflect and Diffuse in dB: Live stores them as linear gains from
/// 0.03 up.
const REVERB_MIN_LEVEL_DB: f64 = -30.4576;
/// Glue Compressor side-chain Gain at its bottom: silence (`-inf` dB), stored as this linear gain.
const SIDECHAIN_SILENCE_DB: f64 = -70.0;

/// Live's Reverb as Suhina's `reverb` (`docs/spec/reverb.md` › Import).
fn reverb(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    let flag = |name| manual_flag(node, name).map(toggle);
    // Times are stored in milliseconds; ours are seconds.
    p.set("predelay", manual(node, "PreDelay").map(|ms| ms / 1_000.0));
    // The input band's two switches are named the other way round: BandHighOn is the low cut.
    p.set("lowCut", flag("BandHighOn"));
    p.set("highCut", flag("BandLowOn"));
    p.set("inputFrequency", manual(node, "BandFreq"));
    p.set("inputWidth", manual(node, "BandWidth"));
    p.set("spin", flag("SpinOn"));
    p.set("spinRate", manual(node, "EarlyReflectModFreq"));
    p.set("spinAmount", manual(node, "EarlyReflectModDepth"));
    p.set("shape", manual(node, "DiffuseDelay"));
    p.set("highDamping", flag("ShelfHighOn"));
    p.set("highDampingType", step(node, "HighFilterType", 2, "Reverb high filter type", warn));
    p.set("highDampingFrequency", manual(node, "ShelfHiFreq"));
    p.set("highDampingGain", manual(node, "ShelfHiGain"));
    p.set("lowDamping", flag("ShelfLowOn"));
    p.set("lowDampingFrequency", manual(node, "ShelfLoFreq"));
    p.set("lowDampingGain", manual(node, "ShelfLoGain"));
    p.set("diffusion", manual(node, "AllPassGain"));
    p.set("scale", manual(node, "AllPassSize"));
    p.set("chorus", flag("ChorusOn"));
    p.set("chorusRate", manual(node, "SizeModFreq"));
    p.set("chorusAmount", manual(node, "SizeModDepth"));
    p.set("size", manual(node, "RoomSize"));
    p.set("smooth", step(node, "SizeSmoothing", 3, "Reverb size smoothing", warn));
    p.set("decay", manual(node, "DecayTime").map(|ms| ms / 1_000.0));
    p.set("freeze", flag("FreezeOn"));
    p.set("flat", flag("FlatOn"));
    p.set("cut", flag("CutOn"));
    p.set("stereo", manual(node, "StereoSeparation"));
    p.set("density", step(node, "RoomType", 4, "Reverb density", warn));
    // Reflect and Diffuse are stored as linear gains; ours are decibels.
    let level = |g: f64| if g > 0.0 { (20.0 * g.log10()).max(REVERB_MIN_LEVEL_DB) } else { REVERB_MIN_LEVEL_DB };
    p.set("reflect", manual(node, "MixReflect").map(level));
    p.set("diffuse", manual(node, "MixDiffuse").map(level));
    p.set("mix", manual(node, "MixDirect"));
    p.0
}

/// Live's Delay as Suhina's `delay` (`docs/spec/delay.md` › Import).
fn delay(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    let flag = |name| manual_flag(node, name).map(toggle);
    p.set("transition", step(node, "DelayLine_SmoothingMode", 3, "Delay transition mode", warn));
    p.set("link", flag("DelayLine_Link"));
    p.set("pingPong", flag("DelayLine_PingPong"));
    p.set("syncLeft", flag("DelayLine_SyncL"));
    p.set("syncRight", flag("DelayLine_SyncR"));
    p.set("timeLeft", manual(node, "DelayLine_TimeL"));
    p.set("timeRight", manual(node, "DelayLine_TimeR"));
    p.set("sixteenthsLeft", step(node, "DelayLine_SyncedSixteenthL", 8, "Delay sync step", warn));
    p.set("sixteenthsRight", step(node, "DelayLine_SyncedSixteenthR", 8, "Delay sync step", warn));
    p.set("offsetLeft", manual(node, "DelayLine_OffsetL"));
    p.set("offsetRight", manual(node, "DelayLine_OffsetR"));
    p.set("feedback", manual(node, "Feedback"));
    p.set("freeze", flag("Freeze"));
    p.set("filter", flag("Filter_On"));
    p.set("filterFrequency", manual(node, "Filter_Frequency"));
    p.set("filterWidth", manual(node, "Filter_Bandwidth"));
    p.set("lfoMode", step(node, "Modulation_TimeMode", 6, "Delay LFO mode", warn));
    p.set("lfoRate", manual(node, "Modulation_Frequency"));
    p.set("lfoTime", manual(node, "Modulation_Time"));
    // The synced rate is stored as a number from 0 to 21 that the panel shows in steps.
    p.set("lfoSynced", step(node, "Modulation_SyncedRate", 22, "Delay LFO synced rate", warn));
    p.set("lfoSixteenths", manual(node, "Modulation_Sixteenth").map(f64::round));
    p.set("lfoShape", step(node, "Modulation_Waveform", 7, "Delay LFO waveform", warn));
    p.set("lfoMorph", manual(node, "Modulation_Morph"));
    p.set("lfoToTime", manual(node, "Modulation_AmountTime"));
    p.set("lfoToFilter", manual(node, "Modulation_AmountFilter"));
    p.set("mix", manual(node, "DryWet"));
    p.0
}

/// Color Low and High at ±100 %: Live stores their gains in decibels.
const SATURATOR_COLOR_LOW_DB: f64 = 36.0;
const SATURATOR_COLOR_HIGH_DB: f64 = 24.0;

/// Live's Saturator as Suhina's `saturator` (`docs/spec/saturator.md` › Import).
fn saturator(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    let flag = |name| manual_flag(node, name).map(toggle);
    p.set("drive", manual(node, "PreDrive"));
    p.set("type", step(node, "Type", 8, "Saturator curve type", warn));
    p.set("threshold", manual(node, "BassShaperThreshold"));
    p.set("postClip", step(node, "PostClip", 3, "Saturator post clip mode", warn));
    p.set("output", manual(node, "PostDrive"));
    p.set("mix", manual(node, "DryWet"));
    p.set("color", flag("ColorOn"));
    // The Color amounts are stored as the filters' gains in dB; ours are fractions of the most.
    p.set("colorLow", manual(node, "BaseDrive").map(|db| db / SATURATOR_COLOR_LOW_DB));
    p.set("colorHigh", manual(node, "ColorDepth").map(|db| db / SATURATOR_COLOR_HIGH_DB));
    p.set("colorFrequency", manual(node, "ColorFrequency"));
    p.set("colorWidth", manual(node, "ColorWidth"));
    p.set("shaperDrive", manual(node, "WsDrive"));
    p.set("shaperCurve", manual(node, "WsCurve"));
    p.set("shaperDepth", manual(node, "WsDepth"));
    p.set("shaperLinear", manual(node, "WsLin"));
    p.set("shaperDamp", manual(node, "WsDamp"));
    p.set("shaperPeriod", manual(node, "WsPeriod"));
    p.set("dcFilter", flag("PreDcFilter"));
    p.0
}

/// A stored linear gain as decibels held in `min..=max`; zero or a negative gain is `min`.
fn linear_gain_db(gain: f64, min: f64, max: f64) -> f64 {
    if gain.is_finite() && gain > 0.0 { (20.0 * gain.log10()).clamp(min, max) } else { min }
}

/// The observed drum bus processor (`DrumBuss`) as Suhina's `drum-enhancer`
/// (`docs/spec/drum-enhancer.md` › Import). Every value is stored in our unit; the linear gains
/// (trim and output) are stored as linear factors and become decibels.
fn drum_enhancer(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    let flag = |name| manual_flag(node, name).map(toggle);
    p.set("trim", manual(node, "InputTrim").map(|g| linear_gain_db(g, -70.0, 0.0)));
    p.set("comp", flag("EnableCompression"));
    p.set("driveType", step(node, "DriveType", 3, "Drum Enhancer drive type", warn));
    p.set("drive", manual(node, "DriveAmount"));
    p.set("crunch", manual(node, "CrunchAmount"));
    p.set("damp", manual(node, "DampingFrequency"));
    p.set("transients", manual(node, "TransientShaping"));
    p.set("boom", manual(node, "BoomAmount"));
    p.set("boomFrequency", manual(node, "BoomFrequency"));
    p.set("boomDecay", manual(node, "BoomDecay"));
    p.set("boomAudition", flag("BoomAudition"));
    p.set("mix", manual(node, "DryWet"));
    p.set("output", manual(node, "OutputGain").map(|g| linear_gain_db(g, -40.0, 3.0)));
    p.0
}

/// Bands of Live's EQ Eight, and the two parameter sets of each band, as Suhina's `eq` names its
/// curves.
const EQ_BANDS: usize = 8;
const EQ_CURVES: [(&str, &str); 2] = [("ParameterA", "a"), ("ParameterB", "b")];

/// Live's EQ Eight (`Eq8`) as Suhina's `eq` (`docs/spec/eq.md` › Import).
fn eq(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    p.set("output", manual(node, "GlobalGain"));
    p.set("scale", manual(node, "Scale"));
    p.set("adaptiveQ", manual_flag(node, "AdaptiveQ").map(toggle));
    // The mode is a plain value on the device, not an automatable one.
    if path(node, &["Mode"]).is_some() {
        match number(node, &["Mode"]).map(f64::round) {
            Some(mode) if (0.0..3.0).contains(&mode) => p.set("mode", Some(mode)),
            _ => warn("EQ Eight mode is not understood; using stereo".to_string()),
        }
    }
    if number(node, &["Precision"]).is_some_and(|v| v != 0.0) {
        warn("EQ Eight oversampling is not available; the EQ runs at the project's rate".to_string());
    }
    for band in 0..EQ_BANDS {
        let element = format!("Bands.{band}");
        let Some(bands) = path(node, &[element.as_str()]) else {
            continue;
        };
        for (set, curve) in EQ_CURVES {
            let Some(values) = path(bands, &[set]) else {
                continue;
            };
            let id = |field: &str| format!("{curve}{}{field}", band + 1);
            p.set(&id("On"), manual_flag(values, "IsOn").map(toggle));
            // EQ Eight's types are the EQ's types before the slopes: a cut lands as a Low or High
            // Cut with its 12 or 48 dB/octave Slope.
            let kind = step(values, "Mode", 8, "EQ Eight filter type", warn).map(suhina_model::eq_legacy_type);
            p.set(&id("Type"), kind.map(|(kind, _)| kind));
            p.set(&id("Slope"), kind.and_then(|(_, slope)| slope));
            p.set(&id("Frequency"), manual(values, "Freq"));
            p.set(&id("Gain"), manual(values, "Gain"));
            p.set(&id("Q"), manual(values, "Q"));
        }
    }
    // Curve B lands on bands 9–16 and the mode on the bands' placements (docs/spec/eq.md ›
    // Projects saved with two curves).
    suhina_model::eq_two_curves_to_slots(&mut p.0);
    p.0
}

/// Live's Utility (`StereoGain`) as Suhina's `utility`.
fn utility(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut params = Vec::new();
    let mut set = |id: &str, value: Option<f64>| {
        if let Some(value) = value {
            params.push(DeviceParam::new(id, value));
        }
    };

    // Gain is stored as a linear factor; ours is in decibels, with silence at the bottom.
    set("gain", manual(node, "Gain").map(|g| if g > 0.0 { (20.0 * g.log10()).max(SILENCE_DB) } else { SILENCE_DB }));
    set("balance", manual(node, "Balance"));

    // Mid/Side is a mode of Live's Width knob, with its own value 0 (only mid) .. 2 (only
    // side). Ours is a separate control from -1 to 1, next to a width that stays at 100 %.
    if plain_flag(node, "MidSideBalanceOn") == Some(true) {
        set("width", Some(1.0));
        set("midSide", manual(node, "MidSideBalance").map(|v| v - 1.0));
    } else {
        set("width", manual(node, "StereoWidth"));
        set("midSide", Some(0.0));
    }

    set("mono", manual_flag(node, "Mono").map(toggle));
    set("bassMono", manual_flag(node, "BassMono").map(toggle));
    set("bassMonoFrequency", manual(node, "BassMonoFrequency"));
    set("bassMonoListen", plain_flag(node, "BassMonoAudition").map(toggle));
    set("invertLeft", manual_flag(node, "PhaseInvertL").map(toggle));
    set("invertRight", manual_flag(node, "PhaseInvertR").map(toggle));

    // Live: 0 Left, 1 Stereo, 2 Right, 3 Swap. Ours: 0 Stereo, 1 Left, 2 Right, 3 Swap.
    let channel = manual(node, "ChannelMode").map(|mode| match mode as i64 {
        0 => 1.0,
        1 => 0.0,
        2 => 2.0,
        3 => 3.0,
        other => {
            warn(format!("Utility channel mode {other} is not understood; using stereo"));
            0.0
        }
    });
    set("channel", channel);
    set("dcFilter", manual_flag(node, "DcFilter").map(toggle));
    set("mute", manual_flag(node, "Mute").map(toggle));
    params
}

/// Live's EQ Three (`FilterEQ3`) as Suhina's `dj-eq` (`docs/spec/dj-eq.md` › Import).
fn eq3(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    // The band gains are stored as linear gains; ours are decibels, held in the device's range
    // (silence at the bottom, +6 dB at the top), whatever the project file says.
    let gain = |name: &str| {
        manual(node, name).map(|g| {
            (if g > 0.0 { 20.0 * g.log10() } else { SILENCE_DB })
                .clamp(suhina_device_dj_eq::GAIN_RANGE.0, suhina_device_dj_eq::GAIN_RANGE.1)
        })
    };
    p.set("low", gain("GainLo"));
    p.set("mid", gain("GainMid"));
    p.set("high", gain("GainHi"));
    // A stored band switch says the band is on; ours is its kill.
    let kill = |name: &str| manual_flag(node, name).map(|on| toggle(!on));
    p.set("lowKill", kill("LowOn"));
    p.set("midKill", kill("MidOn"));
    p.set("highKill", kill("HighOn"));
    p.set("lowFrequency", manual(node, "FreqLo"));
    p.set("highFrequency", manual(node, "FreqHi"));
    // Stored 0 is 24 dB/octave and 1 is 48 dB, the same order as ours.
    // Unlike the other step values, a slope between the two settings is not rounded into one.
    let slope = match manual(node, "Slope") {
        Some(stored) if stored.fract() != 0.0 => {
            warn(format!("EQ Three slope {stored} is not understood; using the default"));
            None
        }
        _ => step(node, "Slope", 2, "EQ Three slope", warn),
    };
    p.set("slope", slope);
    p.0
}

/// Live's Multiband Dynamics (`MultibandDynamics`) as Suhina's `multiband`
/// (`docs/spec/multiband.md` › Import). Every value is stored in a physical unit; the ratios
/// are stored on their own scales and become our slopes.
fn multiband(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    p.set("lowCrossover", manual(node, "SplitLowMid"));
    p.set("highCrossover", manual(node, "SplitMidHigh"));
    p.set("peak", manual_flag(node, "EnvelopeIsPeak").map(toggle));
    p.set("softKnee", manual_flag(node, "SoftKnee").map(toggle));
    p.set("amount", manual(node, "GlobalAmount").map(|a| a.clamp(0.0, 1.0)));
    p.set("time", manual(node, "GlobalTime"));
    p.set("output", manual(node, "OutputGain"));
    for (ours, theirs) in [("low", "Low"), ("mid", "Mid"), ("high", "High")] {
        p.set(&format!("{ours}On"), manual_flag(node, &format!("Active{theirs}")).map(toggle));
        p.set(&format!("{ours}Input"), manual(node, &format!("InputGain{theirs}")));
        p.set(&format!("{ours}AboveThreshold"), manual(node, &format!("AboveThreshold{theirs}")));
        p.set(&format!("{ours}BelowThreshold"), manual(node, &format!("BelowThreshold{theirs}")));
        // Stored -1 … 1 (shown 1 : 1/(1+v)) and -3 … 1 (shown 1 : 1/(1-v)); ours is the slope.
        let above = manual(node, &format!("AboveRatio{theirs}")).map(|v| 1.0 + v.clamp(-1.0, 1.0));
        let below = manual(node, &format!("BelowRatio{theirs}")).map(|v| 1.0 - v.clamp(-3.0, 1.0));
        p.set(&format!("{ours}AboveSlope"), above);
        p.set(&format!("{ours}BelowSlope"), below);
        // Times are stored in milliseconds; ours are seconds.
        p.set(&format!("{ours}Attack"), manual(node, &format!("Attack{theirs}")).map(|ms| ms / 1000.0));
        p.set(&format!("{ours}Release"), manual(node, &format!("Release{theirs}")).map(|ms| ms / 1000.0));
        p.set(&format!("{ours}Gain"), manual(node, &format!("Gain{theirs}")));
        p.set(&format!("{ours}Solo"), plain_flag(node, &format!("Solo{theirs}")).map(toggle));
    }
    for (stored, band) in [("SplitLowMidOn", "low"), ("SplitMidHighOn", "high")] {
        if plain_flag(node, stored) == Some(false) {
            warn(format!(
                "Multiband Dynamics: the {band} band is merged into the mid band there; it plays as its own band"
            ));
        }
    }
    if boolean(node, &["SideChain", "OnOff", "Manual"]) == Some(true) {
        warn("Multiband Dynamics: the side-chain is not imported; the device listens to its own input".to_owned());
    }
    p.0
}

/// Positive gain into decibels, limited to the parameter's range; zero or less gives the floor.
fn gain_to_db(gain: f64, floor_db: f64, top_db: f64) -> f64 {
    if gain > 0.0 { (20.0 * gain.log10()).clamp(floor_db, top_db) } else { floor_db }
}

const ROAR_MATRIX_TARGETS: [&str; 36] = [
    "Input",
    "ToneAmount",
    "ToneFrequency",
    "Blend",
    "DryWet",
    "Stage1Amount",
    "Stage1Bias",
    "Stage1Trim",
    "Stage1Frequency",
    "Stage1Resonance",
    "Stage1Morph",
    "Stage1PeakGain",
    "Stage2Amount",
    "Stage2Bias",
    "Stage2Trim",
    "Stage2Frequency",
    "Stage2Resonance",
    "Stage2Morph",
    "Stage2PeakGain",
    "Stage3Amount",
    "Stage3Bias",
    "Stage3Trim",
    "Stage3Frequency",
    "Stage3Resonance",
    "Stage3Morph",
    "Stage3PeakGain",
    "FeedbackAmount",
    "FeedbackBandwidth",
    "FeedbackFrequency",
    "FeedbackTime",
    "Lfo1Morph",
    "Lfo1Rate",
    "Lfo2Morph",
    "Lfo2Rate",
    "NoiseRate",
    "Output",
];
const ROAR_MATRIX_SOURCES: [&str; 4] = ["Lfo1", "Lfo2", "Env", "Noise"];

/// A stored rate index from -6..3 (or -7..0 for the feedback delay) as one of our choices.
fn shifted_value(
    stored: Option<f64>,
    shift: f64,
    count: usize,
    what: &str,
    warn: &mut dyn FnMut(String),
) -> Option<f64> {
    let stored = stored?;
    let index = (stored + shift).round();
    if (0.0..count as f64).contains(&index) {
        Some(index)
    } else {
        warn(format!("{what} {stored} is not understood; using the default"));
        None
    }
}

/// Direct children of a Roar element, indexed once so mapping a parameter or an automation
/// point does not rescan hundreds of sibling elements.
struct RoarIndex<'a, 'input> {
    children: HashMap<String, Node<'a, 'input>>,
}

impl<'a, 'input> RoarIndex<'a, 'input> {
    fn new(node: Node<'a, 'input>) -> Self {
        let mut children = HashMap::new();
        for child in node.children().filter(Node::is_element) {
            children.entry(child.tag_name().name().to_owned()).or_insert(child);
        }
        Self { children }
    }

    fn node(&self, name: &str) -> Option<Node<'a, 'input>> {
        self.children.get(name).copied()
    }

    /// The element at a direct child path below the Roar element.
    fn element(&self, names: &[&str]) -> Option<Node<'a, 'input>> {
        let (first, rest) = names.split_first()?;
        let start = self.node(first)?;
        if rest.is_empty() { Some(start) } else { path(start, rest) }
    }

    fn probed_element(&self, element: Node<'a, 'input>) -> Option<Stored> {
        let manual = path(element, &["Manual"])?.id();
        PROBE.with(Cell::get).into_iter().flatten().find(|(id, _)| *id == manual).map(|(_, stored)| stored)
    }

    fn probed_number(&self, element: Node<'a, 'input>) -> Option<f64> {
        match self.probed_element(element)? {
            Stored::Number(v) => Some(v),
            Stored::Flag(on) => Some(toggle(on)),
        }
    }

    fn manual_at(&self, names: &[&str]) -> Option<f64> {
        let element = self.element(names)?;
        self.probed_number(element).or_else(|| number(element, &["Manual"]))
    }

    /// Round the knob only. A point between integers keeps its position on the ramp
    /// until playback (docs/spec/automation.md, Lanes and points).
    fn integer(&self, name: &str, min: f64, max: f64) -> Option<f64> {
        let element = self.node(name)?;
        let value = self.probed_number(element).or_else(|| number(element, &["Manual"]).map(f64::round))?;
        Some(value.clamp(min, max))
    }

    fn manual(&self, name: &str) -> Option<f64> {
        self.manual_at(&[name])
    }

    fn manual_flag(&self, name: &str) -> Option<bool> {
        let element = self.node(name)?;
        match self.probed_element(element) {
            Some(Stored::Number(v)) => Some(v != 0.0),
            Some(Stored::Flag(on)) => Some(on),
            None => boolean(element, &["Manual"]),
        }
    }

    fn plain_flag(&self, name: &str) -> Option<bool> {
        boolean(self.node(name)?, &[])
    }

    fn number(&self, name: &str) -> Option<f64> {
        number(self.node(name)?, &[])
    }
}

/// The Live element names of the 144 modulation matrix cells, made once.
fn roar_matrix_elements() -> &'static [String] {
    static ELEMENTS: OnceLock<Vec<String>> = OnceLock::new();
    ELEMENTS.get_or_init(|| {
        ROAR_MATRIX_TARGETS
            .iter()
            .flat_map(|target| {
                ROAR_MATRIX_SOURCES.iter().map(move |source| format!("ModulationMatrix_{target}_{source}"))
            })
            .collect()
    })
}

/// Live's Roar as Suhina's `lion` (docs/spec/lion.md › Import).
fn lion(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    lion_indexed(&RoarIndex::new(node), warn)
}

/// [`lion`] reading the indexed children of one Roar element; an automation envelope reuses one
/// index for every value it converts.
fn lion_indexed(index: &RoarIndex, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    p.set("drive", index.manual("Input_InputGain").map(|g| gain_to_db(g, -24.0, 24.0)));
    p.set("toneAmount", index.manual("Input_ToneAmount").map(|v| v.clamp(-1.0, 1.0)));
    p.set("toneFrequency", index.manual("Input_ToneFrequency").map(|v| v.clamp(80.0, 2000.0)));
    p.set("color", index.manual_flag("Input_ColorOn").map(toggle));
    // Live stores the stage 1 / stage 2 split as 0 = 100 / 0 (stage 1 alone) to 1 = 0 / 100;
    // Lion's blend weights stage 1 as its own value, so the import turns it around.
    p.set("blend", index.manual("Input_Blend").map(|v| 1.0 - v.clamp(0.0, 1.0)));
    p.set("lowCrossover", index.manual("Input_LowMidCrossover").map(|v| v.clamp(20.0, 5000.0)));
    p.set("highCrossover", index.manual("Input_MidHighCrossover").map(|v| v.clamp(200.0, 18000.0)));
    // The routing mode is a plain value on the device, not an automatable parameter.
    if index.node("Input_RoutingMode").is_some() {
        match index.number("Input_RoutingMode").map(f64::round) {
            Some(mode) if (0.0..7.0).contains(&mode) => p.set("routing", Some(mode)),
            _ => warn("Roar routing mode is not understood; using Multi Band".to_owned()),
        }
    }
    for n in 1..=3 {
        let prefix = format!("Stage{n}_");
        let ours = format!("stage{n}");
        let name = |suffix: &str| format!("{prefix}{suffix}");
        let id = |suffix: &str| format!("{ours}{suffix}");
        p.set(&id("On"), index.manual_flag(&name("On")).map(toggle));
        p.set(&id("ShaperOn"), index.manual_flag(&name("Shaper_On")).map(toggle));
        p.set(&id("ShaperType"), stepped_value(index.manual(&name("Shaper_Type")), 12, "Roar shaper type", warn));
        p.set(&id("ShaperAmount"), index.manual(&name("Shaper_Amount")).map(|v| v.clamp(0.0, 1.0)));
        p.set(&id("ShaperBias"), index.manual(&name("Shaper_Bias")).map(|v| v.clamp(-1.0, 1.0)));
        p.set(&id("ShaperLevel"), index.manual(&name("Shaper_Trim")).map(|g| gain_to_db(g, -24.0, 24.0)));
        p.set(&id("FilterOn"), index.manual_flag(&name("Filter_On")).map(toggle));
        p.set(&id("FilterType"), stepped_value(index.manual(&name("Filter_Type")), 9, "Roar filter type", warn));
        p.set(&id("FilterFrequency"), index.manual(&name("Filter_Frequency")).map(|v| v.clamp(20.0, 20_000.0)));
        p.set(&id("FilterResonance"), index.manual(&name("Filter_Resonance")).map(|v| v.clamp(0.0, 1.0)));
        p.set(&id("FilterMorph"), index.manual(&name("Filter_Morph")).map(|v| v.clamp(0.0, 1.0)));
        p.set(&id("FilterPeak"), index.manual(&name("Filter_PeakGain")).map(|g| gain_to_db(g, -12.0, 12.0)));
        p.set(&id("FilterPre"), index.manual_flag(&name("Filter_PreOn")).map(toggle));
    }
    p.set("feedbackAmount", index.manual("Feedback_FeedbackAmount").map(|v| v.clamp(0.0, 1.0)));
    p.set(
        "feedbackTimeMode",
        stepped_value(index.manual("Feedback_FeedbackTimeMode"), 5, "Roar feedback time mode", warn),
    );
    p.set("feedbackTime", index.manual("Feedback_FeedbackTime").map(|v| v.clamp(0.001, 0.5)));
    p.set(
        "feedbackSynced",
        shifted_value(index.manual("Feedback_FeedbackSyncedRate"), 7.0, 8, "Roar feedback synced rate", warn),
    );
    p.set("feedbackNote", index.integer("Feedback_FeedbackNote", 12.0, 84.0));
    p.set("feedbackFrequency", index.manual("Feedback_FeedbackFrequency").map(|v| v.clamp(50.0, 18_000.0)));
    p.set("feedbackWidth", index.manual("Feedback_FeedbackBandwidth").map(|v| v.clamp(0.5, 9.0)));
    p.set("feedbackInvert", index.manual_flag("Feedback_FeedbackInvert").map(toggle));
    p.set("feedbackGate", index.manual_flag("Feedback_FeedbackGateOn").map(toggle));

    p.set("compAmount", index.manual("Output_CompressionAmount").map(|v| v.clamp(0.0, 1.0)));
    p.set("compHighPass", index.manual_flag("Output_CompressorHighpassFilterOn").map(toggle));
    p.set("output", index.manual("Output_OutputGain").map(|g| gain_to_db(g, -48.0, 12.0)));
    p.set("mix", index.manual("Output_DryWet").map(|v| v.clamp(0.0, 1.0)));
    p.set("hiQuality", index.plain_flag("HiQuality").map(toggle));
    p.set("globalModAmount", index.manual("GlobalModulationAmount").map(|v| v.clamp(0.0, 2.0)));
    p.set(
        "sidechainGain",
        index.manual_at(&["AudioSideChain", "RoutedInput", "Volume"]).map(|g| gain_to_db(g, -60.0, 24.0)),
    );
    p.set("sidechainMix", index.manual_at(&["AudioSideChain", "DryWet"]).map(|v| v.clamp(0.0, 1.0)));

    for n in 1..=2 {
        let prefix = format!("ModulationSources_Lfo{n}_");
        let ours = format!("lfo{n}");
        let name = |suffix: &str| format!("{prefix}{suffix}");
        let id = |suffix: &str| format!("{ours}{suffix}");
        p.set(&id("RateMode"), stepped_value(index.manual(&name("RateMode")), 5, "Roar LFO rate mode", warn));
        p.set(&id("Rate"), index.manual(&name("Rate")).map(|v| v.clamp(0.01, 10.0)));
        p.set(&id("Synced"), shifted_value(index.manual(&name("SyncedRate")), 6.0, 10, "Roar LFO synced rate", warn));
        p.set(&id("Sixteenth"), index.integer(&name("Sixteenth"), 1.0, 64.0));
        p.set(&id("Wave"), stepped_value(index.manual(&name("Waveform")), 5, "Roar LFO waveform", warn));
        p.set(&id("Morph"), index.manual(&name("Morph")).map(|v| v.clamp(-1.0, 1.0)));
        p.set(&id("Smooth"), index.manual(&name("SmoothingAmount")).map(|v| v.clamp(0.0, 1.0)));
    }
    p.set("envAttack", index.manual("ModulationSources_Envelope_Attack").map(|v| v.clamp(0.0, 0.1)));
    p.set("envRelease", index.manual("ModulationSources_Envelope_Release").map(|v| v.clamp(0.01, 3.0)));
    p.set("envHold", index.manual_flag("ModulationSources_Envelope_HoldOn").map(toggle));
    p.set(
        "envThreshold",
        index
            .manual("ModulationSources_Envelope_Threshold")
            .map(|v| if v <= 0.0 { -70.0 } else { (40.0 * v.log10()).clamp(-70.0, 0.0) }),
    );
    p.set(
        "envGain",
        index
            .manual("ModulationSources_Envelope_Amount")
            .map(|g| if g > 0.0 { (20.0 * g.log10()).clamp(0.0, 36.0) } else { 0.0 }),
    );
    p.set("envFrequency", index.manual("ModulationSources_Envelope_Frequency").map(|v| v.clamp(50.0, 18_000.0)));
    p.set("envWidth", index.manual("ModulationSources_Envelope_Width").map(|v| v.clamp(0.5, 9.0)));

    p.set(
        "noiseRateMode",
        stepped_value(index.manual("ModulationSources_Noise_RateMode"), 5, "Roar noise rate mode", warn),
    );
    p.set("noiseRate", index.manual("ModulationSources_Noise_Rate").map(|v| v.clamp(0.01, 10.0)));
    p.set(
        "noiseSynced",
        shifted_value(index.manual("ModulationSources_Noise_SyncedRate"), 6.0, 10, "Roar noise synced rate", warn),
    );
    p.set("noiseSixteenth", index.integer("ModulationSources_Noise_Sixteenth", 1.0, 64.0));
    p.set("noiseType", stepped_value(index.manual("ModulationSources_Noise_Type"), 4, "Roar noise type", warn));
    p.set("noiseSmooth", index.manual("ModulationSources_Noise_SmoothingAmount").map(|v| v.clamp(0.0, 1.0)));

    for (cell, element) in roar_matrix_elements().iter().enumerate() {
        let Some(target) = ROAR_MATRIX_TARGETS.get(cell / ROAR_MATRIX_SOURCES.len()) else { continue };
        let Some(source) = ROAR_MATRIX_SOURCES.get(cell % ROAR_MATRIX_SOURCES.len()) else { continue };
        if let Some(v) = index.number(element)
            && v != 0.0
        {
            let id = format!("mod{target}{source}");
            // A positive Blend cell moves Live toward stage 2 (its stored 0 / 100); Lion's
            // blend runs the other way, so the cell's sign turns around with it.
            let v = if *target == "Blend" { -v } else { v };
            p.set(&id, Some(v.clamp(-1.0, 1.0)));
        }
    }
    if index.node("AudioSideChain").is_some_and(|node| boolean(node, &["OnOff", "Manual"]) == Some(true)) {
        warn(
            "Roar: the side-chain routing is not imported; its gain and mix are mapped, and the envelope follower listens to its own input"
                .to_owned(),
        );
    }
    if index.number("Feedback_FeedbackNoteSource").is_some_and(|v| v != 0.0) {
        warn("Roar: MIDI feedback pitch is not imported".to_owned());
    }
    p.0
}

/// Live's Glue Compressor (`GlueCompressor`) as Suhina's `bus-compressor`
/// (`docs/spec/device-import.md`, `docs/spec/bus-compressor.md` › Import). Stored dB values stay
/// dB; the side-chain Gain is stored as a linear volume (1 = 0 dB) and becomes decibels, silence
/// at the bottom; the EQ type is an index 0..5 in the same order as ours.
fn bus_compressor(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut p = Params::default();
    p.set("threshold", manual(node, "Threshold"));
    p.set("range", manual(node, "Range"));
    p.set("makeup", manual(node, "Makeup"));
    p.set("attack", step(node, "Attack", 7, "Glue Compressor attack", warn));
    p.set("ratio", step(node, "Ratio", 3, "Glue Compressor ratio", warn));
    p.set("release", step(node, "Release", 7, "Glue Compressor release", warn));
    p.set("mix", manual(node, "DryWet"));
    p.set("softClip", manual_flag(node, "PeakClipIn").map(toggle));
    p.set("oversample", plain_flag(node, "Oversample").map(toggle));
    p.set("sidechainListen", plain_flag(node, "SideChainListen").map(toggle));
    let volume = ["SideChain", "RoutedInput", "Volume", "Manual"];
    let gain = manual_at(node, &volume).map(|gain| linear_gain_db(gain, SIDECHAIN_SILENCE_DB, 24.0));
    p.set("sidechainGain", gain);
    p.set("sidechainMix", manual_at(node, &["SideChain", "DryWet", "Manual"]));
    let sidechain_on = boolean(node, &["SideChain", "OnOff", "Manual"]) == Some(true);
    let routed = path(node, &["SideChain", "RoutedInput", "Routable", "Target"])
        .and_then(|target| target.attribute("Value"))
        .is_some_and(|target| target != "AudioIn/None");
    if sidechain_on || routed {
        warn(
            "Glue Compressor: the external side-chain routing is not imported; the device listens to its own input"
                .to_owned(),
        );
    }
    p.set("sidechainEQ", manual_flag_at(node, &["SideChainEq", "On", "Manual"]).map(toggle));
    let mode = manual_at(node, &["SideChainEq", "Mode", "Manual"]).and_then(|stored| {
        let index = stored.round();
        if (0.0..6.0).contains(&index) {
            Some(index)
        } else {
            warn(format!("Glue Compressor S/C EQ type {stored} is not understood; using the default"));
            None
        }
    });
    p.set("sidechainEQType", mode);
    p.set("sidechainEQFrequency", manual_at(node, &["SideChainEq", "Freq", "Manual"]));
    p.set("sidechainEQQ", manual_at(node, &["SideChainEq", "Q", "Manual"]));
    p.set("sidechainEQGain", manual_at(node, &["SideChainEq", "Gain", "Manual"]));
    p.0
}

/// Live's Pitch (`MidiPitcher`) as Suhina's `pitch`. Every value is stored in the unit ours
/// takes (semitones, scale degrees, MIDI keys); the step widths have no counterpart yet.
fn pitch(node: Node, warn: &mut dyn FnMut(String)) -> Vec<DeviceParam> {
    let mut params = Vec::new();
    let mut set = |id: &str, value: Option<f64>| {
        if let Some(value) = value {
            params.push(DeviceParam::new(id, value));
        }
    };
    set("pitch", manual(node, "Pitch"));
    set("pitchDegrees", manual(node, "PitchScaleDegrees"));
    set("followScale", manual_flag(node, "UseCurrentScale").map(toggle));
    set("lowest", manual(node, "Lowest"));
    set("range", manual(node, "Range"));
    // 0 Block, 1 Fold, 2 Limit, the same order as ours.
    let mode = manual(node, "RangeMode").map(|mode| match mode as i64 {
        mode @ 0..=2 => mode as f64,
        other => {
            warn(format!("Pitch mode {other} is not understood; using Block"));
            0.0
        }
    });
    set("mode", mode);
    params
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;

/// What a Simpler or a one-zone Sampler becomes: the Suhina sampler's values, its sample file
/// (as stored, relative when Live stored it so, and absolute) and, for Manual slicing, its
/// boundaries as fractions of the file.
pub(crate) struct SamplerImport {
    pub(crate) params: Vec<DeviceParam>,
    pub(crate) file: Option<(String, Option<String>)>,
    pub(crate) slices: Vec<f64>,
}

/// The voices Live offers, by the index `Globals/NumVoices` stores (observed: index 5 showed 6).
const VOICES: [f64; 14] = [1., 2., 3., 4., 5., 6., 8., 10., 12., 14., 16., 20., 24., 32.];

/// Whether `node` is one of Live's two sample players, which Suhina's sampler plays.
pub(crate) fn plays_in_sampler(node: Node) -> bool {
    node.has_tag_name("OriginalSimpler") || node.has_tag_name("MultiSampler")
}

/// The elements that move a sampler's filter: while one of them is automated, the filter is there
/// even where its stored values leave it open or off.
const SAMPLER_FILTER: [&[&str]; 7] = [
    &["Filter", "IsOn"],
    &["Filter", "Slot", "Value", "SimplerFilter", "Type"],
    &["Filter", "Slot", "Value", "SimplerFilter", "Freq"],
    &["Filter", "Slot", "Value", "SimplerFilter", "Res"],
    &["Filter", "Slot", "Value", "SimplerFilter", "Slope"],
    &["Filter", "Slot", "Value", "SimplerFilter", "Envelope", "Amount"],
    LFO_TO_FILTER,
];

const LFO_TO_PITCH: &[&str] = &["Pitch", "PitchLfoAmount"];
const LFO_TO_FILTER: &[&str] = &["Filter", "Slot", "Value", "SimplerFilter", "ModByLfo"];
const LFO_TO_VOLUME: &[&str] = &["VolumeAndPan", "VolumeLfoAmount"];
const LFO_TO_PAN: &[&str] = &["VolumeAndPan", "PanoramaLfoAmount"];

/// How far a sampler's LFO moves each thing it can. Live leaves the LFO on with all of them at
/// zero, where it does nothing; while one is automated, the LFO is there whatever is stored.
const SAMPLER_LFO: [&[&str]; 4] = [LFO_TO_PITCH, LFO_TO_FILTER, LFO_TO_VOLUME, LFO_TO_PAN];

/// The parts of a sampler that envelopes move, read even where the stored values make them do
/// nothing, so a lane finds them there.
#[derive(Clone, Copy)]
pub(crate) struct SamplerMoves {
    filter: bool,
    lfo: bool,
    /// Whether an envelope makes the LFO move something: what it lacks is then warned about while
    /// its amounts are at zero too. Not implied by `lfo`, which only says to read it.
    lfo_heard: bool,
}

impl SamplerMoves {
    /// Everything read, for finding what an element drives.
    const ALL: Self = Self { filter: true, lfo: true, lfo_heard: false };

    /// The parts of the sampler `node` with an element that `automated` says is automated.
    pub(crate) fn of(node: Node, automated: impl Fn(Node) -> bool) -> Self {
        let any = |elements: &[&[&str]]| elements.iter().any(|names| path(node, names).is_some_and(&automated));
        let lfo = any(&SAMPLER_LFO);
        Self { filter: any(&SAMPLER_FILTER), lfo, lfo_heard: lfo }
    }
}

/// The sampler's `lfo_shape` for each of Live's, by the index `SimplerLfo/Type` stores: Sine,
/// Square, Triangle, Saw down, Saw up, Random.
const LFO_SHAPES: [f64; 6] = [0., 4., 1., 3., 2., 5.];

/// The sampler's `lfo_rate_mode` counting notes of `1/lfo_division`, and the one counting
/// sixteenths.
const NOTES: f64 = 2.;
const SIXTEENTHS: f64 = 5.;

/// The sampler's `lfo_rate_mode` and `lfo_division` for each synced rate, by the index
/// `SimplerLfo/BeatRate` stores: 1/64, 1/48, 1/32, 1/24, 1/16, 1/12, 1/8, 1/6, 3/16, 1/4, 5/16,
/// 1/3, 3/8, 1/2, 3/4, then 1, 1.5, 2, 3, 4, 6 and 8 bars (`docs/spec/als-format.md` › Simpler and
/// Sampler). The sampler's longest cycle is 4 bars, which the last two are read as.
const LFO_BEAT_RATES: [(f64, f64); 22] = [
    (NOTES, 64.),
    (NOTES, 48.),
    (NOTES, 32.),
    (NOTES, 24.),
    (SIXTEENTHS, 1.),
    (NOTES, 12.),
    (SIXTEENTHS, 2.),
    (NOTES, 6.),
    (SIXTEENTHS, 3.),
    (SIXTEENTHS, 4.),
    (SIXTEENTHS, 5.),
    (NOTES, 3.),
    (SIXTEENTHS, 6.),
    (SIXTEENTHS, 8.),
    (SIXTEENTHS, 12.),
    (SIXTEENTHS, 16.),
    (SIXTEENTHS, 24.),
    (SIXTEENTHS, 32.),
    (SIXTEENTHS, 48.),
    (SIXTEENTHS, 64.),
    (SIXTEENTHS, 64.),
    (SIXTEENTHS, 64.),
];

/// The LFO of the sampler `node`, which is on and moves something (or has an envelope that does):
/// its shape, rate and amounts. What Suhina's LFO does not do is named in one warning.
fn sampler_lfo(node: Node, p: &mut Params, warn: &mut dyn FnMut(String)) {
    let amount = |names: &[&str]| auto(node, names).unwrap_or(0.);
    // Semitones of the cutoff, as the filter envelope's amount.
    p.set("lfo_filter", Some((amount(LFO_TO_FILTER) / 12.).clamp(0., 8.)));
    p.set("lfo_volume", Some(amount(LFO_TO_VOLUME).clamp(0., 1.)));
    p.set("lfo_pan", Some(amount(LFO_TO_PAN).clamp(0., 1.)));

    let mut missing = Vec::new();
    if amount(LFO_TO_PITCH) > 0. {
        missing.push("pitch amount");
    }
    if let Some(lfo) = path(node, &["Lfo", "Slot", "Value", "SimplerLfo"]) {
        // There at every value, a shape that is not known included, or it would have no lane.
        let shape = step(lfo, "Type", LFO_SHAPES.len(), "sampler LFO shape", warn);
        p.set("lfo_shape", Some(shape.and_then(|i| LFO_SHAPES.get(i as usize).copied()).unwrap_or(0.)));
        let synced = manual(lfo, "RateType").unwrap_or(0.) > 0.;
        let rate = manual(lfo, "Frequency");
        p.set("lfo_rate", rate.map(|hz| hz.clamp(0.01, 20.)));
        if !synced && rate.is_some_and(|hz| hz > 20.) {
            warn("sampler LFO rates above 20 Hz are not mapped yet; using 20 Hz".into());
        }
        let beats = step(lfo, "BeatRate", LFO_BEAT_RATES.len(), "sampler LFO synced rate", warn);
        if synced && beats.is_some_and(|i| i >= 20.) {
            warn("sampler LFO cycles above 4 bars are not mapped yet; using 4 bars".into());
        }
        // The division is set in both modes, so the rate's type changes the mode alone.
        let (mode, division) = beats.and_then(|i| LFO_BEAT_RATES.get(i as usize).copied()).unwrap_or((SIXTEENTHS, 1.));
        p.set("lfo_rate_mode", Some(if synced { mode } else { 0. }));
        p.set("lfo_division", Some(division));
        // Live's shortest attack is 0.1 ms.
        if manual(lfo, "Attack").is_some_and(|ms| ms > 1.) {
            missing.push("attack");
        }
        if manual(lfo, "FrequencyKeyScale").is_some_and(|scale| scale > 0.) {
            missing.push("key scaling");
        }
        // The offset is where a retriggered LFO starts, and does nothing without it.
        if manual_flag(lfo, "Retrigger") == Some(true) {
            missing.push("retrigger");
        }
    }
    if !missing.is_empty() {
        warn(format!("sampler LFO {} is not mapped yet; it is left off", missing.join(", ")));
    }
}

/// An automatable value: `<names…>/Manual@Value`.
fn auto(node: Node, names: &[&str]) -> Option<f64> {
    let (name, parents) = names.split_last()?;
    manual(path(node, parents)?, name)
}

fn auto_on(node: Node, names: &[&str]) -> bool {
    names.split_last().and_then(|(name, parents)| manual_flag(path(node, parents)?, name)).unwrap_or(false)
}

/// A time stored in milliseconds under `base`, in seconds up to Suhina's 10.
fn seconds(node: Node, base: &[&str], name: &str) -> Option<f64> {
    let mut full = base.to_vec();
    full.push(name);
    auto(node, &full).map(|ms| (ms / 1000.).clamp(0., 10.))
}

/// A level of 0 … 1 under `base`.
fn level(node: Node, base: &[&str], name: &str) -> Option<f64> {
    let mut full = base.to_vec();
    full.push(name);
    auto(node, &full).map(|l| l.clamp(0., 1.))
}

/// Maps Live's Simpler (`OriginalSimpler`) or a Sampler (`MultiSampler`) with one sample onto
/// the Suhina sampler (`docs/spec/als-format.md` › Simpler and Sampler). `None` for a Sampler
/// with several samples, which Suhina's sampler cannot hold yet (#739). Where the filter `moves`
/// its values are read even while it is off, and an open low-pass stays a filter; where the LFO
/// does, it is read even with every amount at zero. So a lane finds them there.
pub(crate) fn sampler(node: Node, moves: SamplerMoves, warn: &mut dyn FnMut(String)) -> Option<SamplerImport> {
    // No automatable value changes the slices or the sample's tempo: they are not read again for
    // every point of an envelope.
    let probing = PROBE.with(Cell::get).iter().any(Option::is_some);
    let parts: Vec<Node> = path(node, &["Player", "MultiSampleMap", "SampleParts"])
        .map(|p| p.children().filter(|n| n.has_tag_name("MultiSamplePart")).collect())
        .unwrap_or_default();
    if parts.len() > 1 {
        warn(format!("a Sampler with {} samples is imported as a placeholder (one sample only so far)", parts.len()));
        return None;
    }
    let mut p = Params::default();
    let mut file = None;
    let mut slices = Vec::new();
    let part = parts.first().copied();
    let part_number = |names: &[&str]| part.and_then(|part| number(part, names));
    let loop_on = auto_on(node, &["Player", "LoopModulators", "LoopOn"]);
    if let Some(part) = part {
        let file_ref = path(part, &["SampleRef", "FileRef"]);
        let relative = file_ref.and_then(|f| value(f, &["RelativePath"])).filter(|p| !p.is_empty());
        let absolute = file_ref.and_then(|f| value(f, &["Path"])).filter(|p| !p.is_empty());
        file = relative.or(absolute).map(|f| (f.to_string(), absolute.map(str::to_string)));
        let duration = number(part, &["SampleRef", "DefaultDuration"]).filter(|d| *d >= 2.);
        let rate = number(part, &["SampleRef", "DefaultSampleRate"]).filter(|r| *r > 0.);
        if let Some(duration) = duration {
            // The zone's region in frames, and Simpler's start and length within it.
            let first = number(part, &["SampleStart"]).unwrap_or(0.).clamp(0., duration);
            let last = (number(part, &["SampleEnd"]).unwrap_or(duration - 1.) + 1.).clamp(first, duration);
            let span = last - first;
            let modulators = ["Player", "LoopModulators"];
            let start_at = auto(node, &[&modulators[..], &["SampleStart"]].concat()).unwrap_or(0.).clamp(0., 1.);
            let length = auto(node, &[&modulators[..], &["SampleLength"]].concat()).unwrap_or(1.).clamp(0., 1.);
            let start = first + span * start_at;
            let end = (start + span * length).min(last);
            p.set("start", Some(start / duration));
            p.set("end", Some(end / duration));
            if loop_on {
                let loop_length = auto(node, &[&modulators[..], &["LoopLength"]].concat()).unwrap_or(1.).clamp(0., 1.);
                p.set("loop_start", Some((end - (end - start) * loop_length) / duration));
                p.set("loop_end", Some(end / duration));
            }
            if !probing
                && let Some(rate) = rate
                && number(part, &["SlicingStyle"]) == Some(3.)
            {
                slices = path(part, &["ManualSlicePoints"])
                    .map(|m| {
                        m.children()
                            .filter(|n| n.has_tag_name("SlicePoint"))
                            .filter_map(|s| s.attribute("TimeInSeconds").and_then(|t| t.trim().parse::<f64>().ok()))
                            .map(|t| t * rate / duration)
                            .filter(|f| f.is_finite() && *f > 0. && *f < 1.)
                            .collect()
                    })
                    .unwrap_or_default();
            }
        }
        p.set("root", part_number(&["RootKey"]).map(|k| k.clamp(0., 127.)));
        p.set("key_low", part_number(&["KeyRange", "Min"]).map(|k| k.clamp(0., 127.)));
        p.set("key_high", part_number(&["KeyRange", "Max"]).map(|k| k.clamp(0., 127.)));
        p.set("velocity_low", part_number(&["VelocityRange", "Min"]).map(|v| (v / 127.).clamp(0., 1.)));
        p.set("velocity_high", part_number(&["VelocityRange", "Max"]).map(|v| (v / 127.).clamp(0., 1.)));
        if boolean(part, &["SampleWarpProperties", "IsWarped"]) == Some(true) {
            p.set("warp", Some(1.));
            // The clips' codes (docs/spec/als-format.md › Warp modes); `warp_mode`'s choices are in
            // `StretchMode`'s order.
            let code = value(part, &["SampleWarpProperties", "WarpMode"]);
            match code.and_then(crate::stretch_mode) {
                Some(mode) => p.set("warp_mode", Some(stretch_index(mode))),
                None => warn(format!("sampler warp mode {code:?} is not mapped yet; using the default")),
            }
            // The sample's own tempo, from its first and last warp markers; without them the
            // tempo the file itself says is used when it loads.
            let markers: Vec<(f64, f64)> = path(part, &["SampleWarpProperties", "WarpMarkers"])
                .filter(|_| !probing)
                .map(|m| {
                    m.children()
                        .filter(|n| n.has_tag_name("WarpMarker"))
                        .filter_map(|n| {
                            let read = |name: &str| n.attribute(name).and_then(|t| t.trim().parse::<f64>().ok());
                            Some((read("SecTime")?, read("BeatTime")?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if let (Some(first), Some(last)) = (markers.first(), markers.last()) {
                let bpm = 60. * (last.1 - first.1) / (last.0 - first.0);
                p.set("source_bpm", Some(bpm).filter(|b| b.is_finite() && *b > 0.).map(|b| b.clamp(1., 999.)));
            }
        }
    }

    // Classic (0), One-Shot (1) or Slicing (2); a Sampler stores 0. Trigger (0) or Gate (1).
    let mode = number(node, &["Globals", "PlaybackMode"]).unwrap_or(0.);
    let gate = auto(node, &["VolumeAndPan", "OneShotEnvelope", "SustainMode"]).unwrap_or(0.) > 0.;
    match mode as i64 {
        1 => {
            p.set("playback", Some(if gate { 0. } else { 1. }));
            let fades = ["VolumeAndPan", "OneShotEnvelope"];
            p.set("fade_in", auto(node, &[&fades[..], &["FadeInTime"]].concat()).map(|ms| ms.clamp(0., 1000.)));
            p.set("fade_out", auto(node, &[&fades[..], &["FadeOutTime"]].concat()).map(|ms| ms.clamp(0., 1000.)));
        }
        2 => {
            let part_value = |name: &str| part.and_then(|part| number(part, &[name]));
            p.set("mode", Some(2.));
            p.set("slice_by", part_value("SlicingStyle").filter(|s| (0. ..=3.).contains(s)));
            p.set("sensitivity", part_value("SlicingThreshold").map(|t| (t / 100.).clamp(0., 1.)));
            p.set("slice_regions", part_value("SlicingRegions").map(|r| r.clamp(1., 128.)));
            p.set(
                "slice_overlap",
                number(node, &["SimplerSlicing", "PlaybackMode"]).filter(|m| (0. ..=2.).contains(m)),
            );
            p.set("slice_release", Some(toggle(gate)));
            if part_value("SlicingStyle") == Some(1.) {
                warn("sampler beat slicing division is not mapped yet; using the default".into());
            }
        }
        _ => p.set("playback", Some(if loop_on { 2. } else { 0. })),
    }

    p.set("reverse", Some(toggle(auto_on(node, &["Player", "Reverse"]))));
    p.set("pitch", auto(node, &["Pitch", "TransposeKey"]).map(|st| st.clamp(-48., 48.)));
    let fine = auto(node, &["Pitch", "TransposeFine"]).unwrap_or(0.) + part_number(&["Detune"]).unwrap_or(0.);
    p.set("cents", Some(fine.clamp(-100., 100.)));
    // A zone at zero is silent whatever the device's gain; one with no volume is at unity.
    let part_gain = part_number(&["Volume"]).unwrap_or(1.);
    let volume = auto(node, &["VolumeAndPan", "Volume"]).unwrap_or(0.) + 20. * part_gain.max(1e-9).log10();
    p.set("gain", Some(if part_gain > 0. { volume.clamp(-60., 12.) } else { -60. }));
    let pan = auto(node, &["VolumeAndPan", "Panorama"]).unwrap_or(0.) + part_number(&["Panorama"]).unwrap_or(0.);
    p.set("pan", Some(pan.clamp(-1., 1.)));
    p.set("velocity", auto(node, &["VolumeAndPan", "VolumeVelScale"]).map(|v| v.clamp(0., 1.)));

    // The amplitude envelope: times in ms, the sustain a level of 0 … 1.
    let envelope = ["VolumeAndPan", "Envelope"];
    p.set("attack", seconds(node, &envelope, "AttackTime"));
    p.set("decay", seconds(node, &envelope, "DecayTime"));
    p.set("sustain", level(node, &envelope, "SustainLevel"));
    p.set("release", seconds(node, &envelope, "ReleaseTime"));

    // The filter: Low-pass, High-pass, Band-pass, Notch, Morph (0 … 4) → Suhina's 1 … 4.
    let filter = ["Filter", "Slot", "Value", "SimplerFilter"];
    let field = |name: &str| auto(node, &[&filter[..], &[name]].concat());
    let cutoff = field("Freq").unwrap_or(20000.);
    let filter_env = ["Filter", "Slot", "Value", "SimplerFilter", "Envelope"];
    let env_amount = if auto_on(node, &[&filter_env[..], &["IsOn"]].concat()) {
        auto(node, &[&filter_env[..], &["Amount"]].concat())
    } else {
        None
    };
    let kind = field("Type").unwrap_or(0.) as i64;
    let lfo_on = auto_on(node, &["Lfo", "IsOn"]);
    let lfo_to_filter = lfo_on && auto(node, LFO_TO_FILTER).unwrap_or(0.) > 0.;
    let open_low_pass = kind == 0 && cutoff >= 20000. && env_amount.unwrap_or(0.) == 0. && !lfo_to_filter;
    let filter_on = auto_on(node, &["Filter", "IsOn"]);
    if !moves.filter && (!filter_on || open_low_pass) {
        // Off, or a low-pass open above hearing: the same sound with no filter.
        p.set("filter", Some(0.));
    } else {
        let mapped = match kind {
            0..=3 => kind as f64 + 1.,
            _ => {
                warn("sampler filter Morph is not mapped yet; using a low-pass".into());
                1.
            }
        };
        p.set("filter", Some(if filter_on { mapped } else { 0. }));
        p.set("cutoff", Some(cutoff.clamp(20., 20000.)));
        p.set("filter_slope", Some(toggle(auto_on(node, &[&filter[..], &["Slope"]].concat()))));
        // Resonance 0 … 1.25 onto a Q from 0.707 (none) to about 10 at 1.
        p.set("resonance", field("Res").map(|r| (0.707 * 14.14f64.powf(r.clamp(0., 1.25))).clamp(0.1, 10.)));
        if let Some(amount) = env_amount {
            p.set("filter_env", Some((amount / 12.).clamp(-8., 8.)));
            p.set("filter_attack", seconds(node, &filter_env, "AttackTime"));
            p.set("filter_decay", seconds(node, &filter_env, "DecayTime"));
            p.set("filter_sustain", level(node, &filter_env, "SustainLevel"));
            p.set("filter_release", seconds(node, &filter_env, "ReleaseTime"));
        }
    }

    // The pitch envelope: an amount in semitones, and its attack and decay.
    let pitch_env = ["Pitch", "Envelope", "Slot", "Value", "SimplerPitchEnvelope"];
    if auto_on(node, &["Pitch", "Envelope", "IsOn"]) {
        p.set("pitch_env", auto(node, &[&pitch_env[..], &["Amount"]].concat()).map(|st| st.clamp(-48., 48.)));
        p.set("pitch_attack", seconds(node, &pitch_env, "AttackTime"));
        p.set("pitch_decay", seconds(node, &pitch_env, "DecayTime"));
    }
    let lfo_heard = moves.lfo_heard || SAMPLER_LFO.iter().any(|names| auto(node, names).unwrap_or(0.) > 0.);
    if lfo_on && lfo_heard {
        sampler_lfo(node, &mut p, warn);
    } else if lfo_on && moves.lfo {
        // Read for a lane beside it: it moves nothing, so nothing is lost.
        sampler_lfo(node, &mut p, &mut |_| {});
    }
    // A Sampler's second and third LFO.
    if ["AuxLfos.0", "AuxLfos.1"].iter().any(|name| auto_on(node, &[name, "IsOn"])) {
        warn("sampler LFO 2 and 3 are not mapped yet; they are left off".into());
    }

    // Voices, retrigger and glide.
    if let Some(voices) = number(node, &["Globals", "NumVoices"]).and_then(|i| VOICES.get(i as usize).copied()) {
        p.set("poly", Some(voices));
        p.set("voice_mode", Some(toggle(voices == 1.)));
    }
    p.set("retrigger", boolean(node, &["Globals", "RetriggerMode"]).map(toggle));
    if auto(node, &["Globals", "PortamentoMode"]).unwrap_or(0.) > 0. {
        p.set("glide", auto(node, &["Globals", "PortamentoTime"]).map(|ms| (ms / 1000.).clamp(0., 2.)));
    }
    Some(SamplerImport { params: p.0, file, slices })
}
