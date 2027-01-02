// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Arrangement automation read from small Live Set XML documents written by hand from
//! `docs/spec/als-format.md` › Automation.
#![allow(clippy::panic)] // test helpers outside #[test] functions

use suhina_als::read_xml;
use suhina_model::automation::Curve;
use suhina_model::{AutomationLane, Channel, DeviceKind, Project};

/// An automatable parameter as Live stores it: its value and the id its envelope names it by.
fn param(name: &str, manual: &str, target: u32) -> String {
    format!(r#"<{name}><Manual Value="{manual}"/><AutomationTarget Id="{target}"/></{name}>"#)
}

/// An envelope on parameter `target`, its default event first as Live writes it.
fn envelope(target: u32, events: &str) -> String {
    let first = events.split("Value=\"").nth(1).and_then(|v| v.split('"').next()).unwrap_or("0");
    let kind = events.split_whitespace().next().unwrap_or("<FloatEvent").trim_start_matches('<');
    format!(
        r#"<AutomationEnvelope Id="0"><EnvelopeTarget><PointeeId Value="{target}"/></EnvelopeTarget>
           <Automation><Events><{kind} Id="0" Time="-63072000" Value="{first}"/>{events}</Events></Automation>
           </AutomationEnvelope>"#
    )
}

fn float(time: &str, value: &str) -> String {
    format!(r#"<FloatEvent Id="1" Time="{time}" Value="{value}"/>"#)
}

fn boolean(time: &str, value: &str) -> String {
    format!(r#"<BoolEvent Id="1" Time="{time}" Value="{value}"/>"#)
}

fn choice(time: &str, value: &str) -> String {
    format!(r#"<EnumEvent Id="1" Time="{time}" Value="{value}"/>"#)
}

/// An audio track with the mixer of corpus series 7 (volume 52180, pan 52174, track switch 52173,
/// one send 52225), `devices` in its chain and `envelopes`; a main track with its own volume (5),
/// tempo (8) and time signature (10), and `main_envelopes`.
fn set(devices: &str, envelopes: &str, main_envelopes: &str) -> String {
    format!(
        r#"<Ableton><LiveSet><Tracks>
             <AudioTrack Id="8"><Name><EffectiveName Value="Audio"/></Name>
               <AutomationEnvelopes><Envelopes>{envelopes}</Envelopes></AutomationEnvelopes>
               <DeviceChain><Mixer><Sends><TrackSendHolder Id="0">{send}</TrackSendHolder></Sends>
                 {speaker}{pan}{volume}</Mixer>
                 <DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></AudioTrack>
             <ReturnTrack Id="9"><Name><EffectiveName Value="A-Return"/></Name>
               <DeviceChain><Mixer>{return_volume}</Mixer></DeviceChain></ReturnTrack>
           </Tracks>
           <MainTrack><AutomationEnvelopes><Envelopes>{main_envelopes}</Envelopes></AutomationEnvelopes>
             <DeviceChain><Mixer>{main_volume}{tempo}{signature}</Mixer></DeviceChain></MainTrack>
           </LiveSet></Ableton>"#,
        send = param("Send", "0.0003162277571", 52225),
        speaker = param("Speaker", "true", 52173),
        pan = param("Pan", "0", 52174),
        volume = param("Volume", "1", 52180),
        return_volume = param("Volume", "1", 60000),
        main_volume = param("Volume", "1", 5),
        tempo = param("Tempo", "120", 8),
        signature = param("TimeSignature", "201", 10),
    )
}

fn import(xml: &str) -> (Project, Vec<String>) {
    let import = read_xml(xml).unwrap_or_else(|e| panic!("{e}"));
    (import.project, import.warnings)
}

fn channel<'a>(p: &'a Project, name: &str) -> &'a Channel {
    p.channels.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no channel {name}"))
}

/// A lane's points as (beat, value).
fn points(lane: &AutomationLane) -> Vec<(f64, f64)> {
    lane.points.iter().map(|p| (p.beat, p.value)).collect()
}

fn lane<'a>(lanes: &'a [AutomationLane], param: &str) -> &'a AutomationLane {
    lanes.iter().find(|l| l.param == param).unwrap_or_else(|| panic!("no {param} lane in {lanes:?}"))
}

/// Files 301, 302, 304 and 305: volume, pan and the track switch become the channel's lanes,
/// enabled, and the default event becomes no point.
#[test]
fn volume_pan_and_the_track_switch_become_the_channels_lanes() {
    let envelopes = [
        envelope(52180, &[float("0", "1"), float("8", "0.251188606"), float("12", "0.0003162277571")].concat()),
        envelope(52174, &[float("0", "-1"), float("8", "1")].concat()),
        envelope(
            52173,
            &[boolean("4", "true"), boolean("4", "false"), boolean("8", "false"), boolean("8", "true")].concat(),
        ),
    ]
    .concat();
    let (p, warnings) = import(&set("", &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let audio = channel(&p, "Audio");
    let volume = lane(&audio.automation, "volume");
    assert!(volume.enabled);
    // The bottom of the fader, stored as -70 dB, is silence.
    assert_eq!(points(volume), [(0.0, 1.0), (8.0, 0.251188606), (12.0, 0.0)]);
    assert_eq!(points(lane(&audio.automation, "pan")), [(0.0, -1.0), (8.0, 1.0)]);
    // The switch says the track plays; the mute lane says it is muted. A jump keeps its order.
    assert_eq!(points(lane(&audio.automation, "mute")), [(4.0, 0.0), (4.0, 1.0), (8.0, 1.0), (8.0, 0.0)]);
    // The manual values stay the channel's own, the value a lane turned off keeps.
    assert_eq!((audio.volume, audio.pan, audio.mute), (1.0, 0.0, false));
}

/// File 303: a curve's four control points are on the event that starts the segment, and
/// become that point's curve as they are.
#[test]
fn a_curve_becomes_the_points_curve() {
    let curved = r#"<FloatEvent Id="123" Time="0" Value="1" CurveControl1X="0.1015625" CurveControl1Y="0.6953125"
                     CurveControl2X="0.3046875" CurveControl2Y="0.8984375"/>"#;
    let (p, _) = import(&set("", &envelope(52180, &[curved, &float("8", "0.251188606")].concat()), ""));
    let volume = lane(&channel(&p, "Audio").automation, "volume");
    assert_eq!(volume.points[0].curve, Curve { x1: 0.1015625, y1: 0.6953125, x2: 0.3046875, y2: 0.8984375 });
    assert_eq!(volume.points[0].curve, Curve::bend(volume.points[0].curve.bend_of().unwrap_or(f64::NAN)));
    assert!(volume.points[1].curve.is_straight());
}

/// A Roar in an imported set is a Lion device, its values mapped and its envelope on the
/// corresponding Lion lane.
#[test]
fn roar_becomes_lion_with_its_values_and_lanes() {
    let roar = format!(
        r#"<Roar Id="0"><On><Manual Value="true"/></On><UserName Value=""/>{}{}{}</Roar>"#,
        param("Input_Blend", "0.25", 9001),
        param("Input_ToneAmount", "0.5", 9002),
        param("Output_DryWet", "0.8", 9003),
    );
    let envelopes = envelope(9001, &[float("0", "0.25"), float("8", "0.75")].concat());
    let (project, warnings) = import(&set(&roar, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(project.validate(), Ok(()));
    let device = &channel(&project, "Audio").devices[0];
    assert_eq!(device.kind, DeviceKind::Builtin("lion".into()));
    assert_eq!(device.name, "Lion");
    let value = |id: &str| device.params.iter().find(|p| p.id == id).map(|p| p.value);
    assert_eq!(value("blend"), Some(0.75));
    assert_eq!(value("toneAmount"), Some(0.5));
    assert_eq!(value("mix"), Some(0.8));
    assert_eq!(points(lane(&device.automation, "blend")), [(0.0, 0.75), (8.0, 0.25)]);
}

/// The calibration set stores enums and a signed float division on different instances.
#[test]
fn roar_matches_sweeps_by_target_and_shifts_only_the_synced_rate() {
    let devices = format!(
        r#"<Roar Id="0">{}{}</Roar><Roar Id="1">{}{}{}</Roar>"#,
        param("Stage3_Shaper_Type", "0", 101),
        param("Stage3_Filter_Type", "0", 102),
        param("Feedback_FeedbackTimeMode", "1", 103),
        param("Feedback_FeedbackSyncedRate", "-4", 104),
        param("Feedback_FeedbackNote", "33", 105),
    );
    let envelopes = [
        envelope(105, &[float("0", "12"), float("1", "53"), float("2", "84")].concat()),
        envelope(104, &[float("0", "-7"), float("1", "-4"), float("2", "0")].concat()),
        envelope(103, &[choice("0", "0"), choice("2", "4")].concat()),
        envelope(102, &[choice("0", "0"), choice("2", "8")].concat()),
        envelope(101, &[choice("0", "0"), choice("2", "11")].concat()),
    ]
    .concat();
    let (project, warnings) = import(&set(&devices, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let devices = &channel(&project, "Audio").devices;
    let first = &devices[0].automation;
    let second = &devices[1].automation;
    assert_eq!(points(lane(first, "stage3ShaperType")), [(0.0, 0.0), (2.0, 11.0)]);
    assert_eq!(points(lane(first, "stage3FilterType")), [(0.0, 0.0), (2.0, 8.0)]);
    assert_eq!(points(lane(second, "feedbackTimeMode")), [(0.0, 0.0), (2.0, 4.0)]);
    assert_eq!(points(lane(second, "feedbackSynced")), [(0.0, 0.0), (1.0, 3.0), (2.0, 7.0)]);
    assert_eq!(points(lane(second, "feedbackNote")), [(0.0, 12.0), (1.0, 53.0), (2.0, 84.0)]);
}

/// A split on a pitch ramp can sit between notes. Only the manual knob rounds on import.
#[test]
fn roar_keeps_fractional_lane_points_on_integer_controls() {
    let controls = [
        ("Feedback_FeedbackNote", "feedbackNote", 12.0, 84.0),
        ("ModulationSources_Lfo1_Sixteenth", "lfo1Sixteenth", 1.0, 64.0),
        ("ModulationSources_Lfo2_Sixteenth", "lfo2Sixteenth", 1.0, 64.0),
        ("ModulationSources_Noise_Sixteenth", "noiseSixteenth", 1.0, 64.0),
    ];
    for (element, id, min, max) in controls {
        let roar = format!(r#"<Roar Id="0">{}</Roar>"#, param(element, "24.75", 9001));
        let events = [float("0", "0"), float("1", "24.75"), float("2", "100")].concat();
        let (project, warnings) = import(&set(&roar, &envelope(9001, &events), ""));
        assert!(warnings.is_empty(), "{warnings:?}");
        let device = &channel(&project, "Audio").devices[0];
        assert!(device.params.iter().any(|p| p.id == id && p.value == 25.0), "{id}");
        assert_eq!(points(lane(&device.automation, id)), [(0.0, min), (1.0, 24.75), (2.0, max)], "{id}");
    }
}

/// Roar's nested AudioSideChain controls map to Lion's sidechain parameters and lanes.
#[test]
fn roar_sidechain_gain_and_mix_import_with_their_lanes() {
    let roar = r#"<Roar Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
           <AudioSideChain><OnOff><Manual Value="false"/></OnOff>
             <RoutedInput><Volume><Manual Value="1"/><AutomationTarget Id="9101"/></Volume></RoutedInput>
             <DryWet><Manual Value="0.5"/><AutomationTarget Id="9102"/></DryWet>
           </AudioSideChain></Roar>"#;
    let envelopes = [
        envelope(9101, &[float("0", "1"), float("8", "0.5011872336")].concat()),
        envelope(9102, &[float("0", "0.5"), float("8", "0.75")].concat()),
    ]
    .concat();
    let (project, warnings) = import(&set(roar, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&project, "Audio").devices[0];
    assert_eq!(device.kind, DeviceKind::Builtin("lion".into()));
    let value = |id: &str| device.params.iter().find(|p| p.id == id).map(|p| p.value);
    assert_eq!(value("sidechainGain"), Some(0.0));
    assert_eq!(value("sidechainMix"), Some(0.5));
    let gain = points(lane(&device.automation, "sidechainGain"));
    assert!((gain[0].1).abs() < 1e-9);
    assert!((gain[1].1 + 6.0).abs() < 1e-4);
    assert_eq!(points(lane(&device.automation, "sidechainMix")), [(0.0, 0.5), (8.0, 0.75)]);
}

/// A long Roar envelope reuses the indexed device mapping instead of rescanning the whole
/// device node for every point.
#[test]
fn a_long_roar_envelope_imports_every_point() {
    let mut events = String::new();
    for i in 0..2_000 {
        events.push_str(&float(&format!("{}", i as f64 * 0.125), &format!("{}", 0.25 + (i % 100) as f64 / 200.0)));
    }
    let roar = format!(
        r#"<Roar Id="0"><On><Manual Value="true"/></On><UserName Value=""/>{}</Roar>"#,
        param("Input_ToneAmount", "0.25", 9002),
    );
    let envelopes = envelope(9002, &events);
    let (project, warnings) = import(&set(&roar, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&project, "Audio").devices[0];
    let lane = points(lane(&device.automation, "toneAmount"));
    assert_eq!(lane.len(), 2_000);
    assert_eq!(lane[0], (0.0, 0.25));
    assert_eq!(lane[1], (0.125, 0.255));
    assert_eq!(lane[1_999], (249.875, 0.25 + 99.0 / 200.0));
}

/// Files 307 to 309: a built-in device's lanes, each point converted as the device's value is,
/// switches and choices included.
#[test]
fn a_mapped_devices_parameters_become_its_lanes() {
    let utility = format!(
        r#"<StereoGain Id="0"><On><Manual Value="true"/><AutomationTarget Id="52230"/></On><UserName Value=""/>
           {}{}{}</StereoGain>"#,
        param("Gain", "1", 52244),
        param("Mono", "false", 52238),
        param("ChannelMode", "1", 52233)
    );
    let envelopes = [
        envelope(52244, &[float("0", "1"), float("8", "0.2511886358")].concat()),
        envelope(52238, &[boolean("4", "false"), boolean("4", "true")].concat()),
        envelope(52233, &[choice("0", "1"), choice("8", "1"), choice("8", "0")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&utility, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&p, "Audio").devices[0];
    let gain = points(lane(&device.automation, "gain"));
    assert_eq!(gain[0], (0.0, 0.0));
    assert!((gain[1].1 + 12.0).abs() < 1e-6, "{gain:?}");
    assert_eq!(points(lane(&device.automation, "mono")), [(4.0, 0.0), (4.0, 1.0)]);
    // Live: 0 Left, 1 Stereo. Suhina: 0 Stereo, 1 Left.
    assert_eq!(points(lane(&device.automation, "channel")), [(0.0, 0.0), (8.0, 0.0), (8.0, 1.0)]);
    // The device's own values are read as before.
    assert!(device.params.iter().any(|p| p.id == "gain" && p.value == 0.0));
}

#[test]
fn a_glue_compressor_in_a_live_set_becomes_the_bus_compressor() {
    let xml = set(
        r#"<GlueCompressor Id="0"><On><Manual Value="true"/></On>
             <Threshold><Manual Value="-20"/><AutomationTarget Id="1"/></Threshold>
             <Makeup><Manual Value="6"/><AutomationTarget Id="2"/></Makeup></GlueCompressor>"#,
        "",
        "",
    );
    let (p, warnings) = import(&xml);
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(device.kind, suhina_model::DeviceKind::Builtin("bus-compressor".into()));
    assert_eq!(device.name, "Bus Compressor");
    assert_eq!(device.params.iter().find(|p| p.id == "threshold").map(|p| p.value), Some(-20.0));
    assert_eq!(device.params.iter().find(|p| p.id == "makeup").map(|p| p.value), Some(6.0));
}

/// A Glue Compressor's nested side-chain values are mapped through the probe too, so envelopes on
/// SideChain/RoutedInput/Volume, SideChain/DryWet and SideChainEq/* become lanes alongside the
/// top-level ones.
#[test]
fn glue_compressor_sidechain_parameters_become_lanes() {
    let glue = format!(
        r#"<GlueCompressor Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
           {}{}<SideChain><RoutedInput>{}</RoutedInput>{}</SideChain>
           <SideChainEq>{}{}{}{}{}</SideChainEq></GlueCompressor>"#,
        param("Threshold", "-20", 900),
        param("DryWet", "1", 901),
        param("Volume", "1", 902),
        param("DryWet", "0.25", 903),
        param("On", "false", 904),
        param("Mode", "0", 905),
        param("Freq", "200", 906),
        param("Q", "0.71", 907),
        param("Gain", "0", 908),
    );
    let envelopes = [
        envelope(900, &[float("0", "-20"), float("8", "-30")].concat()),
        envelope(902, &[float("0", "1"), float("8", "0.5")].concat()),
        envelope(903, &[float("0", "0.25"), float("8", "0.5")].concat()),
        envelope(904, &[boolean("4", "false"), boolean("4", "true")].concat()),
        envelope(905, &[choice("0", "0"), choice("8", "1")].concat()),
        envelope(906, &[float("0", "200"), float("8", "1000")].concat()),
        envelope(907, &[float("0", "0.71"), float("8", "2")].concat()),
        envelope(908, &[float("0", "0"), float("8", "12")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&glue, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(device.kind, suhina_model::DeviceKind::Builtin("bus-compressor".into()));
    assert_eq!(device.name, "Bus Compressor");
    assert_eq!(points(lane(&device.automation, "threshold")), [(0.0, -20.0), (8.0, -30.0)]);
    let gain = points(lane(&device.automation, "sidechainGain"));
    assert_eq!(gain[0], (0.0, 0.0));
    assert!((gain[1].1 - 20.0 * 0.5f64.log10()).abs() < 1e-3, "{gain:?}");
    assert_eq!(points(lane(&device.automation, "sidechainMix")), [(0.0, 0.25), (8.0, 0.5)]);
    assert_eq!(points(lane(&device.automation, "sidechainEQ")), [(4.0, 0.0), (4.0, 1.0)]);
    assert_eq!(points(lane(&device.automation, "sidechainEQType")), [(0.0, 0.0), (8.0, 1.0)]);
    assert_eq!(points(lane(&device.automation, "sidechainEQFrequency")), [(0.0, 200.0), (8.0, 1000.0)]);
    assert_eq!(points(lane(&device.automation, "sidechainEQQ")), [(0.0, 0.71), (8.0, 2.0)]);
    assert_eq!(points(lane(&device.automation, "sidechainEQGain")), [(0.0, 0.0), (8.0, 12.0)]);
}

/// An EQ's filter type drives two parameters, the band's Type and a cut's Slope
/// (`docs/spec/eq.md` › Import): both follow the envelope. The Slope gets a lane only where one
/// value cannot say it, and a type with no slope leaves no point in it.
#[test]
fn an_eqs_filter_type_brings_its_slope() {
    let eq = |types: [&str; 4]| {
        let device = format!(
            r#"<Eq8 Id="0"><On><Manual Value="true"/></On><Bands.0><ParameterA>{}{}</ParameterA></Bands.0></Eq8>"#,
            param("Mode", types[0], 700),
            param("Freq", "100", 701)
        );
        let events: String = types.iter().enumerate().map(|(i, t)| choice(&(4 * i).to_string(), t)).collect();
        let (p, warnings) = import(&set(&device, &envelope(700, &events), ""));
        let device = channel(&p, "Audio").devices[0].clone();
        let lanes: Vec<_> = device.automation.iter().map(|l| (l.param.clone(), points(l))).collect();
        let slope = device.params.iter().find(|p| p.id == "a1Slope").map(|p| p.value);
        (lanes, slope, warnings)
    };
    let types = |values: [f64; 4]| {
        ("a1Type".to_string(), vec![(0.0, values[0]), (4.0, values[1]), (8.0, values[2]), (12.0, values[3])])
    };
    let none: [String; 0] = [];
    // Bell, low shelf, notch, high shelf: no cut, so no slope.
    assert_eq!(eq(["3", "2", "4", "5"]), (vec![types([2.0, 1.0, 3.0, 4.0])], None, none.to_vec()));
    // A bell that becomes a 48 dB low cut: one steepness, which the band is set to.
    assert_eq!(eq(["3", "0", "3", "0"]), (vec![types([2.0, 0.0, 2.0, 0.0])], Some(6.0), none.to_vec()));
    // A 48 dB low cut that stays one: the Slope it has already.
    assert_eq!(eq(["0", "0", "3", "0"]), (vec![types([0.0, 0.0, 2.0, 0.0])], Some(6.0), none.to_vec()));
    // Low Cut 48, Low Cut 12, bell, High Cut 48: the Slope moves too.
    let slopes = ("a1Slope".to_string(), vec![(0.0, 6.0), (4.0, 1.0), (12.0, 6.0)]);
    assert_eq!(eq(["0", "1", "3", "7"]), (vec![types([0.0, 0.0, 2.0, 5.0]), slopes], Some(6.0), none.to_vec()));
    // A type that cannot be read is left out, and said so once.
    let (lanes, _, warnings) = eq(["3", "99", "0", "1"]);
    assert_eq!(lanes[0], ("a1Type".to_string(), vec![(0.0, 2.0), (8.0, 0.0), (12.0, 0.0)]));
    assert_eq!(lanes[1], ("a1Slope".to_string(), vec![(8.0, 6.0), (12.0, 1.0)]));
    assert_eq!(warnings.iter().filter(|w| w.contains("could not be read")).count(), 1, "{warnings:?}");
}

/// Rack macros become the device group's `macro.N` lanes, position / 127.
#[test]
fn rack_macros_become_the_groups_macro_lanes() {
    let rack = format!(
        r#"<AudioEffectGroupDevice Id="0"><On><Manual Value="true"/></On><UserName Value=""/><Branches/>
           {}{}</AudioEffectGroupDevice>"#,
        param("MacroControls.0", "0", 700),
        param("MacroControls.9", "0", 709)
    );
    let envelopes =
        [envelope(700, &[float("0", "0"), float("4", "127")].concat()), envelope(709, &float("0", "64"))].concat();
    let (p, warnings) = import(&set(&rack, &envelopes, ""));
    let group = &channel(&p, "Audio").devices[0];
    assert_eq!(points(lane(&group.automation, "macro.1")), [(0.0, 0.0), (4.0, 1.0)]);
    assert!(warnings.iter().any(|w| w.contains("MacroControls.9")), "{warnings:?}");
}

/// File 310 and 311: the main track's volume becomes the main channel's lane; its tempo stays
/// the transport's and is no warning.
#[test]
fn the_main_tracks_volume_is_a_lane_and_its_tempo_the_transports() {
    let main = [
        envelope(5, &[float("0", "1"), float("12", "0.5011872053")].concat()),
        envelope(8, &[float("0", "120"), float("8", "140")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set("", "", &main));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(points(lane(&channel(&p, "Main").automation, "volume")), [(0.0, 1.0), (12.0, 0.5011872053)]);
    assert_eq!(p.transport.tempo_changes.len(), 1);
}

/// What has no lane yet (a send, a device's switch, a placeholder's or an unknown plug-in's parameter) is
/// named in one warning per track, and the rest still imports.
#[test]
fn envelopes_without_a_lane_are_named_in_one_warning() {
    let devices = format!(
        r#"<StereoGain Id="0"><On><Manual Value="true"/><AutomationTarget Id="52230"/></On>{}</StereoGain>
           <Compressor2 Id="1">{}</Compressor2>
           <PluginDevice Id="2"><ParameterList><PluginFloatParameter Id="0"><ParameterValue>
             <Manual Value="0.5"/><AutomationTarget Id="900"/></ParameterValue></PluginFloatParameter></ParameterList>
           </PluginDevice>"#,
        param("Gain", "1", 52244),
        param("Threshold", "1", 800)
    );
    let envelopes = [
        envelope(52225, &[float("0", "0.0003162277571"), float("4", "1")].concat()),
        envelope(52230, &[boolean("4", "true"), boolean("4", "false")].concat()),
        envelope(800, &float("0", "0.5")),
        envelope(900, &float("0", "0.25")),
        envelope(52180, &float("0", "1")),
    ]
    .concat();
    let (p, warnings) = import(&set(&devices, &envelopes, ""));
    let about: Vec<&String> = warnings.iter().filter(|w| w.contains("automation of")).collect();
    assert_eq!(about.len(), 1, "{warnings:?}");
    for part in ["a send", "StereoGain's on/off switch", "Compressor2 Threshold", "a plug-in's parameter"] {
        assert!(about[0].contains(part), "{part} in {}", about[0]);
    }
    assert!(about[0].starts_with("track Audio:"), "{}", about[0]);
    assert_eq!(points(lane(&channel(&p, "Audio").automation, "volume")), [(0.0, 1.0)]);
}

/// A slot of a plug-in's `ParameterList`: the plug-in's name for the parameter and its id, the
/// range it is stored in, and the id its envelope names it by.
fn plugin_param(name: &str, id: &str, range: (&str, &str), target: u32) -> String {
    format!(
        r#"<PluginFloatParameter Id="0"><ParameterName Value="{name}"/><ParameterId Value="{id}"/><ParameterValue>
             <Manual Value="0.5"/><MidiControllerRange><Min Value="{}"/><Max Value="{}"/></MidiControllerRange>
             <AutomationTarget Id="{target}"/></ParameterValue></PluginFloatParameter>"#,
        range.0, range.1
    )
}

/// A `PluginDevice` described by `info`, its switch automated as `on`.
fn plugin(info: &str, on: u32, parameters: &str) -> String {
    format!(
        r#"<PluginDevice Id="2"><On><Manual Value="true"/><AutomationTarget Id="{on}"/></On><UserName Value=""/>
             <PluginDesc>{info}</PluginDesc><ParameterList>{parameters}</ParameterList></PluginDevice>"#
    )
}

const VST3: &str = r#"<Vst3PluginInfo Id="0"><Name Value="Synth"/><Uid><Fields.0 Value="1"/><Fields.1 Value="2"/>
    <Fields.2 Value="3"/><Fields.3 Value="4"/></Uid></Vst3PluginInfo>"#;
const VST2: &str = r#"<VstPluginInfo Id="0"><PlugName Value="Effect"/><UniqueId Value="1234"/></VstPluginInfo>"#;

/// Files 333 and 335: a plug-in's parameter becomes the lane of its own id, the points as stored:
/// a VST2 parameter's are normalized, and so are those of a VST3 parameter whose range is 0 to 1.
#[test]
fn a_plugins_parameters_become_lanes_by_their_own_ids() {
    let devices = [
        plugin(VST3, 910, &plugin_param("Level", "50797", ("0", "1"), 900)),
        plugin(VST2, 911, &plugin_param("Gain", "1", ("0", "1"), 901)),
    ]
    .concat();
    let curved = r#"<FloatEvent Id="1" Time="0" Value="0.7071067691" CurveControl1X="0.1015625"
        CurveControl1Y="0.6953125" CurveControl2X="0.3046875" CurveControl2Y="0.8984375"/>"#;
    let envelopes = [
        envelope(900, &[curved, &float("8", "0.5")].concat()),
        envelope(901, &[float("0", "0.5"), float("8", "0.1000000015"), float("12", "1.5")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&devices, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let devices = &channel(&p, "Audio").devices;
    let level = lane(&devices[0].automation, "50797");
    assert_eq!(points(level), [(0.0, 0.7071067691), (8.0, 0.5)]);
    assert_eq!(level.points[0].curve.to_array(), [0.1015625, 0.6953125, 0.3046875, 0.8984375]);
    // A value past the range stays at its end.
    assert_eq!(points(lane(&devices[1].automation, "1")), [(0.0, 0.5), (8.0, 0.1000000015), (12.0, 1.0)]);
    // The ids are these plug-ins' own: the devices keep their names, for when another plug-in
    // stands in.
    // Each with the mark of the lane imported, which tells it from one drawn in its place.
    for (device, (id, name)) in devices.iter().zip([("50797", "Level"), ("1", "Gain")]) {
        let kept = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "ParameterIds");
        let ids = format!("{id}\t{name}\t{:016x}\n", lane(&device.automation, id).fingerprint());
        assert_eq!(kept.map(|e| e.data.as_slice()), Some(ids.as_bytes()));
    }
}

/// A plug-in's parameter that cannot be matched gives no lane and is named in the warning: a VST3
/// one in another range (file 331, its plain value), one without an id, one without a range, a
/// second slot of one id, and the plug-in's own switch.
#[test]
fn a_plugins_parameter_that_cannot_be_matched_is_named() {
    let parameters = [
        plugin_param("Gain", "1", ("0.0316227749", "31.622776"), 900),
        plugin_param("Unused", "-1", ("0", "1"), 901),
        plugin_param("Huge", "4294967296", ("0", "1"), 902),
        plugin_param("Rangeless", "5", ("", "1"), 903),
        plugin_param("Mix", "6", ("0", "1"), 904),
        plugin_param("Mix again", "6", ("0", "1"), 905),
    ]
    .concat();
    let mut envelopes: String = (900..906).map(|id| envelope(id, &float("0", "0.25"))).collect();
    envelopes.push_str(&envelope(910, &boolean("4", "false")));
    let (p, warnings) = import(&set(&plugin(VST3, 910, &parameters), &envelopes, ""));
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(device.automation.len(), 1, "{:?}", device.automation);
    assert_eq!(points(lane(&device.automation, "6")), [(0.0, 0.25)]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    for part in [
        "Synth's Gain (in the plug-in's own range, 0.0316227749 to 31.622776)",
        "Synth's Unused",
        "Synth's Huge",
        "Synth's Rangeless",
        "Synth's Mix again",
        "Synth's on/off switch",
    ] {
        assert!(warnings[0].contains(part), "{part} in {}", warnings[0]);
    }
    // Without a lane the device is not marked: nothing keeps it from playing in another plug-in.
    let (p, _) = import(&set(&plugin(VST3, 910, ""), "", ""));
    assert!(channel(&p, "Audio").devices[0].extensions.0.iter().all(|e| e.key != "ParameterIds"));
}

/// A plug-in keeps as many lanes as the session reads marks for; a parameter past them gives no
/// lane, which could not be held back on another plug-in, and is named in the warning (#1810).
#[test]
fn a_plugin_keeps_only_as_many_lanes_as_have_their_marks_read() {
    let most = suhina_plugins::protocol::MAX_PARAMS as u32;
    let parameters: String = (0..=most)
        .map(|id| plugin_param(if id < most { "Kept" } else { "Over" }, &id.to_string(), ("0", "1"), 100_000 + id))
        .collect();
    let envelopes: String = (0..=most).map(|id| envelope(100_000 + id, &float("0", "0.25"))).collect();
    let (p, warnings) = import(&set(&plugin(VST2, 910, &parameters), &envelopes, ""));
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(device.automation.len(), most as usize);
    assert!(device.automation.iter().all(|lane| lane.param != most.to_string()));
    let kept = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "ParameterIds").unwrap();
    assert_eq!(kept.data.iter().filter(|b| **b == b'\n').count(), most as usize);
    assert_eq!(warnings, ["track Audio: automation of Effect's Over is not imported yet"]);
}

/// A Simpler or Sampler (`tag`) with one zone at +6 dB, its volume (700), transpose (701),
/// filter switch (702), cutoff (703, 22 kHz: open), loop switch (704), attack (705), filter type
/// (706), resonance (707), and the region's start (708) and length (709).
fn sample_player(tag: &str, filter_on: &str) -> String {
    format!(
        r#"<{tag} Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
             <Player><MultiSampleMap><SampleParts><MultiSamplePart><Volume Value="1.995262315"/>
               <SampleStart Value="0"/><SampleEnd Value="999"/><SampleRef><DefaultDuration Value="1000"/>
               <DefaultSampleRate Value="48000"/></SampleRef></MultiSamplePart></SampleParts></MultiSampleMap>
               <LoopModulators>{}{}{}</LoopModulators></Player>
             <Pitch>{}</Pitch>
             <Filter>{}<Slot><Value><SimplerFilter>{}{}{}</SimplerFilter></Value></Slot></Filter>
             <VolumeAndPan>{}<Envelope>{}</Envelope></VolumeAndPan></{tag}>"#,
        param("LoopOn", "false", 704),
        param("SampleStart", "0", 708),
        param("SampleLength", "1", 709),
        param("TransposeKey", "0", 701),
        param("IsOn", filter_on, 702),
        param("Type", "0", 706),
        param("Freq", "22000", 703),
        param("Res", "0", 707),
        param("Volume", "-12", 700),
        param("AttackTime", "0.1", 705),
    )
}

fn warped_sample_player(tag: &str, filter_on: &str) -> String {
    sample_player(tag, filter_on).replace(
        "</MultiSamplePart>",
        r#"<SampleWarpProperties><IsWarped Value="true"/><WarpMode Value="0"/>
             <WarpMarkers><WarpMarker SecTime="0" BeatTime="0"/>
               <WarpMarker SecTime="2" BeatTime="4"/></WarpMarkers></SampleWarpProperties></MultiSamplePart>"#,
    )
}

/// Files 337 and 339: a Simpler's and a Sampler's parameter becomes the sampler's lane, each point
/// converted as the value itself is (the zone's volume added to the device's).
#[test]
fn simplers_and_samplers_parameters_become_the_samplers_lanes() {
    let envelopes = [
        envelope(700, &[float("0", "-12"), float("8", "-24")].concat()),
        envelope(701, &[float("0", "0"), float("8", "7")].concat()),
        envelope(705, &[float("0", "100"), float("8", "20000")].concat()),
    ]
    .concat();
    for tag in ["OriginalSimpler", "MultiSampler"] {
        let (p, warnings) = import(&set(&sample_player(tag, "true"), &envelopes, ""));
        assert!(warnings.is_empty(), "{warnings:?}");
        let device = &channel(&p, "Audio").devices[0];
        let gain = points(lane(&device.automation, "gain"));
        assert!((gain[0].1 + 6.0).abs() < 1e-6 && (gain[1].1 + 18.0).abs() < 1e-6, "{gain:?}");
        assert!(device.params.iter().any(|p| p.id == "gain" && p.value == gain[0].1));
        assert_eq!(points(lane(&device.automation, "pitch")), [(0.0, 0.0), (8.0, 7.0)]);
        // Milliseconds; Suhina's attack ends at 10 s.
        assert_eq!(points(lane(&device.automation, "attack")), [(0.0, 0.1), (8.0, 10.0)]);
        // With no envelope on the filter, an open low-pass is no filter, as before.
        assert!(device.params.iter().any(|p| p.id == "filter" && p.value == 0.0));
    }
}

/// A warped sample player's independent parameters retain their lanes despite probe reads omitting
/// its warp markers and source tempo.
#[test]
fn a_warped_sample_player_keeps_independent_automation_lanes() {
    let envelopes = [
        envelope(700, &[float("0", "-12"), float("8", "-24")].concat()),
        envelope(701, &[float("0", "0"), float("8", "7")].concat()),
    ]
    .concat();

    for tag in ["OriginalSimpler", "MultiSampler"] {
        let (p, warnings) = import(&set(&warped_sample_player(tag, "true"), &envelopes, ""));
        assert!(warnings.is_empty(), "{tag}: {warnings:?}");
        let device = &channel(&p, "Audio").devices[0];
        assert!(device.params.iter().any(|p| p.id == "source_bpm" && p.value == 120.0), "{tag}: {:?}", device.params);
        let gain = points(lane(&device.automation, "gain"));
        assert!((gain[0].1 + 6.0).abs() < 1e-6 && (gain[1].1 + 18.0).abs() < 1e-6, "{tag}: {gain:?}");
        assert_eq!(points(lane(&device.automation, "pitch")), [(0.0, 0.0), (8.0, 7.0)]);
    }
}

/// A sampler's filter that is automated is there for its lane, though its stored values leave it
/// open (a closing low-pass) or off (one that is switched on).
#[test]
fn a_samplers_automated_filter_is_kept() {
    let value = |p: &Project, id: &str| {
        let params = &channel(p, "Audio").devices[0].params;
        params.iter().find(|p| p.id == id).map_or(f64::NAN, |p| p.value)
    };
    let closing = envelope(703, &[float("0", "22000"), float("8", "200")].concat());
    let (p, warnings) = import(&set(&sample_player("OriginalSimpler", "true"), &closing, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((value(&p, "filter"), value(&p, "cutoff")), (1.0, 20_000.0));
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(points(lane(&device.automation, "cutoff")), [(0.0, 20_000.0), (8.0, 200.0)]);

    let switched = envelope(702, &[boolean("4", "false"), boolean("4", "true")].concat());
    let (p, warnings) = import(&set(&sample_player("OriginalSimpler", "false"), &switched, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((value(&p, "filter"), value(&p, "cutoff")), (0.0, 20_000.0));
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(points(lane(&device.automation, "filter")), [(4.0, 0.0), (4.0, 1.0)]);

    // Its resonance alone keeps an open low-pass too, so the lane has a filter to move.
    let resonance = envelope(707, &[float("0", "0"), float("8", "1")].concat());
    let (p, warnings) = import(&set(&sample_player("OriginalSimpler", "true"), &resonance, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(value(&p, "filter"), 1.0);
    assert!(has(&channel(&p, "Audio").devices[0], "resonance"));
}

/// A sampler's parameter that moves several of Suhina's at once (the loop switch: how it plays and
/// where it loops) has no lane of its own and is named.
#[test]
fn a_samplers_parameter_that_drives_several_is_named() {
    let envelopes = envelope(704, &[boolean("4", "false"), boolean("4", "true")].concat());
    let (p, warnings) = import(&set(&sample_player("OriginalSimpler", "true"), &envelopes, ""));
    assert!(channel(&p, "Audio").devices[0].automation.is_empty());
    assert!(warnings.iter().any(|w| w.contains("OriginalSimpler LoopOn")), "{warnings:?}");
}

/// Whether `device` has a lane on its parameter `id`.
fn has(device: &suhina_model::Device, id: &str) -> bool {
    device.automation.iter().any(|l| l.param == id)
}

/// Two of a sampler's parameters that act on each other get no lanes and are named: each lane is
/// converted with the other's value as stored, so together they would play wrong. The region's
/// start and length make its end; the filter's switch and its type both set the filter. A
/// parameter beside them that acts alone keeps its lane.
#[test]
fn a_samplers_parameters_that_act_on_each_other_are_named() {
    let region = [
        envelope(708, &[float("0", "0"), float("8", "0.25")].concat()),
        envelope(709, &[float("0", "1"), float("8", "0.5")].concat()),
        envelope(700, &[float("0", "-12"), float("8", "-24")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&warped_sample_player("OriginalSimpler", "true"), &region, ""));
    let device = &channel(&p, "Audio").devices[0];
    assert!(!has(device, "start") && !has(device, "end"), "{:?}", device.automation);
    assert!(has(device, "gain"));
    for name in ["SampleStart", "SampleLength"] {
        assert!(warnings.iter().any(|w| w.contains(&format!("OriginalSimpler {name}"))), "{name}: {warnings:?}");
    }

    let filter = [
        envelope(702, &[boolean("0", "false"), boolean("8", "true")].concat()),
        envelope(706, &[float("0", "0"), float("4", "1")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&warped_sample_player("OriginalSimpler", "true"), &filter, ""));
    assert!(channel(&p, "Audio").devices[0].automation.is_empty());
    for name in ["IsOn", "Type"] {
        assert!(warnings.iter().any(|w| w.contains(&format!("OriginalSimpler {name}"))), "{name}: {warnings:?}");
    }

    // Each of them alone has its lane.
    let start = envelope(708, &[float("0", "0"), float("8", "0.25")].concat());
    let (p, warnings) = import(&set(&sample_player("OriginalSimpler", "true"), &start, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(points(lane(&channel(&p, "Audio").devices[0].automation, "start")), [(0.0, 0.0), (8.0, 0.25)]);
}

/// A switch that adds or takes away the parameter another one drives acts on it: the filter
/// envelope's, the glide's and the loop's. Both are named and neither has a lane, on a warped
/// sample too, and a parameter beside them that acts alone keeps its lane.
#[test]
fn a_samplers_switch_holds_back_the_parameter_it_takes_away() {
    let player = warped_sample_player("OriginalSimpler", "true");
    let switched = |on: &str, off: &str| [boolean("0", on), boolean("8", off)].concat();
    let moved = |from: &str, to: &str| [float("0", from), float("8", to)].concat();
    let filter_envelope =
        format!("<Envelope>{}{}</Envelope></SimplerFilter>", param("IsOn", "true", 710), param("Amount", "12", 711));
    let glide = format!(
        "<Globals>{}{}</Globals><Pitch>",
        param("PortamentoMode", "1", 710),
        param("PortamentoTime", "100", 711)
    );
    let looped = format!("{}{}", param("LoopOn", "true", 710), param("LoopLength", "1", 711));
    let cases = [
        (
            player.replace("</SimplerFilter>", &filter_envelope),
            switched("true", "false"),
            moved("12", "24"),
            ["IsOn", "Amount"],
            "filter_env",
        ),
        (
            player.replace("<Pitch>", &glide),
            [choice("0", "1"), choice("8", "0")].concat(),
            moved("100", "500"),
            ["PortamentoMode", "PortamentoTime"],
            "glide",
        ),
        (
            player.replace(&param("LoopOn", "false", 704), &looped),
            switched("true", "false"),
            moved("1", "0.5"),
            ["LoopOn", "LoopLength"],
            "loop_start",
        ),
    ];
    for (device, switch, value, names, driven) in cases {
        let gain = envelope(700, &moved("-12", "-24"));
        let value = envelope(711, &value);
        // Beside the switch, neither has a lane.
        let both = [envelope(710, &switch), value.clone(), gain.clone()].concat();
        let (p, warnings) = import(&set(&device, &both, ""));
        let imported = &channel(&p, "Audio").devices[0];
        assert!(!has(imported, driven), "{driven}: {:?}", imported.automation);
        assert!(has(imported, "gain"), "{driven}: {:?}", imported.automation);
        for name in names {
            assert!(warnings.iter().any(|w| w.contains(&format!("OriginalSimpler {name}"))), "{name}: {warnings:?}");
        }
        // Without the switch's envelope, the value has its lane.
        let (p, warnings) = import(&set(&device, &[value, gain].concat(), ""));
        assert!(warnings.is_empty(), "{driven}: {warnings:?}");
        assert!(has(&channel(&p, "Audio").devices[0], driven), "{driven}");
    }
}

/// [`sample_player`] with an LFO as Live stores an untouched one, `lfo` replacing some of its values:
/// the switch (720), shape (721), rate (722), rate type (723), synced rate (724), attack (725), key
/// scaling (726), retrigger (727) and the amounts to pitch (728), filter (729), volume (730) and
/// pan (731).
fn lfo_player(lfo: &[(&str, &str)]) -> String {
    let element = |name: &str, untouched: &str, target: u32| {
        let value = lfo.iter().find(|(n, _)| *n == name).map_or(untouched, |(_, v)| *v);
        param(name.trim_start_matches("Lfo"), value, target)
    };
    let slot = [
        element("Type", "0", 721),
        element("Frequency", "1", 722),
        element("RateType", "0", 723),
        element("BeatRate", "4", 724),
        element("Attack", "0.1000000015", 725),
        element("FrequencyKeyScale", "0", 726),
        element("Retrigger", "true", 727),
    ]
    .concat();
    let switch = element("LfoIsOn", "true", 720);
    let block = format!("<Lfo>{switch}<Slot><Value><SimplerLfo>{slot}</SimplerLfo></Value></Slot></Lfo>");
    sample_player("OriginalSimpler", "true")
        .replace("<Pitch>", &format!("{block}<Pitch>{}", element("PitchLfoAmount", "0", 728)))
        .replace("</SimplerFilter>", &format!("{}</SimplerFilter>", element("ModByLfo", "0", 729)))
        .replace(
            "<VolumeAndPan>",
            &format!(
                "<VolumeAndPan>{}{}",
                element("VolumeLfoAmount", "0", 730),
                element("PanoramaLfoAmount", "0", 731)
            ),
        )
}

/// The value the imported sampler gives `id`, if it gives one.
fn value_of(device: &suhina_model::Device, id: &str) -> Option<f64> {
    device.params.iter().find(|p| p.id == id).map(|p| p.value)
}

/// Live leaves a sampler's LFO on with nothing to move: that, and one switched off, is no loss and
/// gives no warning, also beside a lane, whose conversion reads the LFO.
#[test]
fn a_samplers_lfo_that_moves_nothing_is_not_warned_about() {
    let untouched: &[(&str, &str)] = &[];
    let off: &[(&str, &str)] = &[("LfoIsOn", "false"), ("PitchLfoAmount", "1"), ("ModByLfo", "24")];
    for lfo in [untouched, off] {
        let gain = envelope(700, &[float("0", "-12"), float("8", "-24")].concat());
        for envelopes in ["", &gain] {
            let (p, warnings) = import(&set(&lfo_player(lfo), envelopes, ""));
            assert!(warnings.is_empty(), "{lfo:?}: {warnings:?}");
            let device = &channel(&p, "Audio").devices[0];
            assert_eq!(has(device, "gain"), !envelopes.is_empty());
            assert!(device.params.iter().all(|p| !p.id.starts_with("lfo_")), "{:?}", device.params);
            assert_eq!(value_of(device, "filter"), Some(0.0));
        }
    }
}

/// An LFO that moves something is the sampler's, with the filter it moves kept, and what Suhina's
/// has no counterpart for is named.
#[test]
fn a_samplers_lfo_is_imported() {
    let free = [("Type", "3"), ("Frequency", "2.5"), ("Retrigger", "false"), ("ModByLfo", "18")];
    let (p, warnings) = import(&set(&lfo_player(&free), "", ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&p, "Audio").devices[0];
    for (id, value) in [
        ("lfo_shape", 3.0),
        ("lfo_rate_mode", 0.0),
        ("lfo_rate", 2.5),
        ("lfo_filter", 1.5),
        ("lfo_volume", 0.0),
        ("lfo_pan", 0.0),
        ("filter", 1.0),
    ] {
        assert_eq!(value_of(device, id), Some(value), "{id}");
    }

    // Each of Live's shapes by its stored index: sine, square, triangle, saw down, saw up, random.
    for (stored, shape) in [("0", 0.0), ("1", 4.0), ("2", 1.0), ("3", 3.0), ("4", 2.0), ("5", 5.0)] {
        let lfo = [("Type", stored), ("Retrigger", "false"), ("VolumeLfoAmount", "1")];
        let (p, _) = import(&set(&lfo_player(&lfo), "", ""));
        assert_eq!(value_of(&channel(&p, "Audio").devices[0], "lfo_shape"), Some(shape), "{stored}");
    }

    let more = [("PitchLfoAmount", "0.5"), ("Attack", "500"), ("FrequencyKeyScale", "1")];
    let (_, warnings) = import(&set(&lfo_player(&more), "", ""));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("LFO pitch amount, attack, key scaling, retrigger is not mapped"), "{warnings:?}");
}

/// A synced rate is the sampler's mode and division that last as long; a cycle longer than its
/// longest, or a rate above its fastest, is that limit with a warning.
#[test]
fn a_samplers_lfo_keeps_its_rate() {
    let bars = [
        0.015625,
        1.0 / 48.0,
        0.03125,
        1.0 / 24.0,
        0.0625,
        1.0 / 12.0,
        0.125,
        1.0 / 6.0,
        0.1875,
        0.25,
        0.3125,
        1.0 / 3.0,
        0.375,
        0.5,
        0.75,
        1.0,
        1.5,
        2.0,
        3.0,
        4.0,
        4.0,
        4.0,
    ];
    for (index, bars) in bars.into_iter().enumerate() {
        let stored = index.to_string();
        let lfo =
            [("RateType", "1"), ("BeatRate", stored.as_str()), ("Retrigger", "false"), ("PanoramaLfoAmount", "1")];
        let (p, warnings) = import(&set(&lfo_player(&lfo), "", ""));
        let device = &channel(&p, "Audio").devices[0];
        let division = value_of(device, "lfo_division").unwrap();
        // Mode 2 counts notes of 1/division, 5 sixteenths.
        let length = match value_of(device, "lfo_rate_mode") {
            Some(2.0) => 1.0 / division,
            Some(5.0) => division / 16.0,
            mode => panic!("{index}: {mode:?}"),
        };
        assert!((length - bars).abs() < 1e-9, "{index}: {length}");
        assert_eq!(warnings.iter().filter(|w| w.contains("above 4 bars")).count(), usize::from(index >= 20), "{index}");
    }

    let fast = [("Frequency", "30"), ("Retrigger", "false"), ("PanoramaLfoAmount", "1")];
    let (p, warnings) = import(&set(&lfo_player(&fast), "", ""));
    assert_eq!(value_of(&channel(&p, "Audio").devices[0], "lfo_rate"), Some(20.0));
    assert!(warnings.iter().any(|w| w.contains("above 20 Hz")), "{warnings:?}");
}

/// The LFO's parameters have lanes, its amounts even from a stored zero; its switch, which takes
/// them all away, and what the sampler has no counterpart for are named.
#[test]
fn a_samplers_lfo_parameters_become_lanes() {
    let ramp = |from: &str, to: &str| [float("0", from), float("8", to)].concat();
    let lfo = lfo_player(&[("Retrigger", "false")]);
    let envelopes = [
        envelope(721, &[choice("0", "0"), choice("4", "1"), choice("8", "4")].concat()),
        envelope(722, &ramp("0.01", "10")),
        envelope(729, &ramp("0", "24")),
        envelope(730, &ramp("0", "1")),
        envelope(731, &ramp("0", "0.5")),
    ];
    let (p, warnings) = import(&set(&lfo, &envelopes.concat(), ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let device = &channel(&p, "Audio").devices[0];
    assert_eq!(points(lane(&device.automation, "lfo_shape")), [(0.0, 0.0), (4.0, 4.0), (8.0, 2.0)]);
    assert_eq!(points(lane(&device.automation, "lfo_rate")), [(0.0, 0.01), (8.0, 10.0)]);
    assert_eq!(points(lane(&device.automation, "lfo_filter")), [(0.0, 0.0), (8.0, 2.0)]);
    assert_eq!(points(lane(&device.automation, "lfo_volume")), [(0.0, 0.0), (8.0, 1.0)]);
    assert_eq!(points(lane(&device.automation, "lfo_pan")), [(0.0, 0.0), (8.0, 0.5)]);
    // The filter the LFO moves is there from the start.
    assert_eq!(value_of(device, "filter"), Some(1.0));

    // An amount that only its envelope lifts from zero makes what the LFO lacks a loss.
    let retriggered = envelopes[3].clone();
    let (_, warnings) = import(&set(&lfo_player(&[]), &retriggered, ""));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("LFO retrigger"), "{warnings:?}");

    let held = [
        envelope(700, &ramp("-12", "-24")),
        envelope(720, &[boolean("0", "true"), boolean("8", "false")].concat()),
        envelope(728, &ramp("0", "1")),
        envelope(730, &ramp("0", "1")),
    ];
    let (p, warnings) = import(&set(&lfo, &held.concat(), ""));
    let device = &channel(&p, "Audio").devices[0];
    assert!(has(device, "gain") && !has(device, "lfo_volume"), "{:?}", device.automation);
    for name in ["IsOn", "PitchLfoAmount", "VolumeLfoAmount"] {
        assert!(warnings.iter().any(|w| w.contains(&format!("OriginalSimpler {name}"))), "{name}: {warnings:?}");
    }
}

/// An event whose time or value is not a number, or of a kind not known, is left out with a
/// warning; a curve that cannot be read is straight; an envelope with only its default event
/// gives no lane.
#[test]
fn malformed_events_are_left_out() {
    let events = [
        float("zero", "1"),
        float("0", "loud"),
        r#"<MidiEvent Id="1" Time="2" Value="1"/>"#.to_string(),
        r#"<FloatEvent Id="1" Time="4" Value="0.5" CurveControl1X="9" CurveControl1Y="0" CurveControl2X="1" CurveControl2Y="1"/>"#
            .to_string(),
        float("6", "-1"),
        float("8", "1e400"),
    ]
    .concat();
    let only_default = r#"<AutomationEnvelope Id="1"><EnvelopeTarget><PointeeId Value="52174"/></EnvelopeTarget><Automation>
           <Events><FloatEvent Id="0" Time="-63072000" Value="0.5"/></Events></Automation></AutomationEnvelope>"#;
    let (p, warnings) = import(&set("", &[envelope(52180, &events), only_default.to_string()].concat(), ""));
    let audio = channel(&p, "Audio");
    let volume = lane(&audio.automation, "volume");
    assert_eq!(points(volume), [(4.0, 0.5)]);
    assert!(volume.points[0].curve.is_straight());
    assert!(audio.lane("pan").is_none());
    assert!(warnings.iter().any(|w| w.contains("4 automation points could not be read")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("1 points of the volume lane")), "{warnings:?}");
}

/// A MIDI track that holds one note for eight beats, with `devices` in its chain, a volume (52180),
/// a pan (52174) and `envelopes`.
fn held_note(devices: &str, envelopes: &str) -> String {
    let note = r#"<MidiNoteEvent Time="0" Duration="8" Velocity="100" OffVelocity="64" NoteId="1"/>"#;
    let clip = format!(
        r#"<MidiClip Id="0" Time="0"><CurrentStart Value="0"/><CurrentEnd Value="8"/>
             <Loop><LoopStart Value="0"/><LoopEnd Value="8"/><StartRelative Value="0"/><LoopOn Value="false"/>
             <OutMarker Value="8"/></Loop><Name Value="Clip"/><Disabled Value="false"/>
             <Notes><KeyTracks><KeyTrack Id="0"><Notes>{note}</Notes><MidiKey Value="60"/></KeyTrack></KeyTracks></Notes>
           </MidiClip>"#
    );
    format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="Keys"/></Name>
             <AutomationEnvelopes><Envelopes>{envelopes}</Envelopes></AutomationEnvelopes>
             <DeviceChain><Mixer>{}{}</Mixer><DeviceChain><Devices>{devices}</Devices></DeviceChain>
               <MainSequencer><ClipTimeable><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></ClipTimeable></MainSequencer>
             </DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#,
        param("Pan", "0", 52174),
        param("Volume", "1", 52180)
    )
}

/// The set `xml` rendered offline at 48 kHz, as interleaved stereo.
fn render(xml: &str) -> Vec<f32> {
    let (p, _) = import(xml);
    suhina_engine::render_offline(&p, 48_000, 512, suhina_device_registry::factory())
        .unwrap_or_else(|e| panic!("{e:?}"))
}

/// The peak of `beat` on the left and the right. At 120 bpm a beat is 24 000 frames.
fn peaks(out: &[f32], beat: usize) -> [f32; 2] {
    let side =
        |c: usize| out.iter().skip(beat * 48_000 + c).step_by(2).take(24_000).fold(0.0f32, |m, s| m.max(s.abs()));
    [side(0), side(1)]
}

/// An imported volume lane plays: a held note fades from 0 dB to the bottom of the fader, which
/// is silence, over its first bar.
#[test]
fn an_imported_volume_lane_plays_in_an_offline_render() {
    let fade = envelope(52180, &[float("0", "1"), float("4", "0.0003162277571")].concat());
    let fading = render(&held_note("", &fade));
    let steady = render(&held_note("", ""));
    let level = |out: &[f32], beat: usize| peaks(out, beat).into_iter().fold(0.0, f32::max);
    assert!(level(&steady, 5) > 0.01, "the note still sounds without the lane");
    assert!(level(&fading, 0) > 0.5 * level(&steady, 0), "the start is near 0 dB");
    assert!(level(&fading, 2) < 0.5 * level(&steady, 2), "half-way down the fader is quieter");
    assert_eq!(level(&fading, 5), 0.0, "the bottom of the fader is silence");
}

/// An imported pan lane plays: a held note moves from hard left to hard right over its first bar.
#[test]
fn an_imported_pan_lane_plays_in_an_offline_render() {
    let panned = render(&held_note("", &envelope(52174, &[float("0", "-1"), float("4", "1")].concat())));
    let [left, right] = peaks(&panned, 0);
    assert!(left > 0.01 && left > 2.0 * right, "the start is on the left: {left} {right}");
    let [left, right] = peaks(&panned, 5);
    assert!(right > 0.01 && left < 1e-4 * right, "the end is hard right: {left} {right}");
}

/// An imported device lane plays: a Utility's gain falls from 0 dB to -12 dB over the first bar
/// and stays there.
#[test]
fn an_imported_device_lane_plays_in_an_offline_render() {
    let utility = format!(
        r#"<StereoGain Id="0"><On><Manual Value="true"/></On><UserName Value=""/>{}</StereoGain>"#,
        param("Gain", "1", 52244)
    );
    let fading =
        render(&held_note(&utility, &envelope(52244, &[float("0", "1"), float("4", "0.2511886358")].concat())));
    let steady = render(&held_note(&utility, ""));
    let ratio = |beat: usize| {
        let (fading, steady) = (peaks(&fading, beat)[0], peaks(&steady, beat)[0]);
        assert!(steady > 0.01, "the note still sounds without the lane");
        fading / steady
    };
    assert!(ratio(0) > 0.7, "the start is near 0 dB: {}", ratio(0));
    assert!((0.26..0.7).contains(&ratio(2)), "half-way is in between: {}", ratio(2));
    assert!((ratio(5) - 0.2512).abs() < 0.002, "the end is at -12 dB: {}", ratio(5));
}

/// Which parameter an envelope drives does not depend on its values: one that stays at a limit
/// the whole time (Amount held at its top) still imports, and so does one whose first values
/// convert alike (Gain below the bottom, then up to 0 dB).
#[test]
fn an_envelope_that_converts_alike_still_finds_its_parameter() {
    let devices = format!(
        r#"<MultibandDynamics Id="0"><On><Manual Value="true"/></On>{}</MultibandDynamics>
           <StereoGain Id="1"><On><Manual Value="true"/></On>{}</StereoGain>"#,
        param("GlobalAmount", "0", 500),
        param("Gain", "1", 501)
    );
    let envelopes = [
        envelope(500, &[float("0", "1.5"), float("8", "2")].concat()),
        envelope(501, &[float("0", "0"), float("4", "0.0001"), float("8", "1")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&devices, &envelopes, ""));
    assert!(warnings.is_empty(), "{warnings:?}");
    let audio = channel(&p, "Audio");
    assert_eq!(points(lane(&audio.devices[0].automation, "amount")), [(0.0, 1.0), (8.0, 1.0)]);
    assert_eq!(points(lane(&audio.devices[1].automation, "gain")), [(0.0, -70.0), (4.0, -70.0), (8.0, 0.0)]);
}

/// A point the device cannot read warns as its stored value would, once however many points
/// hold it; a stored value the device cannot read is not warned about again for each point of
/// another parameter's envelope.
#[test]
fn an_unreadable_point_warns_once() {
    let devices = format!(
        r#"<StereoGain Id="0"><On><Manual Value="true"/></On>{}</StereoGain>
           <StereoGain Id="1"><On><Manual Value="true"/></On>{}{}</StereoGain>"#,
        param("ChannelMode", "1", 600),
        param("ChannelMode", "7", 601),
        param("Gain", "1", 602)
    );
    let envelopes = [
        envelope(600, &[choice("0", "99"), choice("4", "99"), choice("8", "0")].concat()),
        envelope(602, &[float("0", "1"), float("8", "0.5")].concat()),
    ]
    .concat();
    let (p, warnings) = import(&set(&devices, &envelopes, ""));
    let count = |text: &str| warnings.iter().filter(|w| w.contains(text)).count();
    assert_eq!(count("Utility channel mode 99 is not understood; using stereo"), 1, "{warnings:?}");
    assert_eq!(count("Utility channel mode 7 is not understood; using stereo"), 1, "{warnings:?}");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    let audio = channel(&p, "Audio");
    // 99 plays as stereo (0), Live's 0 (Left) as Suhina's 1.
    assert_eq!(points(lane(&audio.devices[0].automation, "channel")), [(0.0, 0.0), (4.0, 0.0), (8.0, 1.0)]);
    assert_eq!(lane(&audio.devices[1].automation, "gain").points.len(), 2);
}

/// All of one track's envelopes together are read up to a million points; the rest are left out
/// with a warning, and a track within the limit keeps every point.
#[test]
fn a_track_keeps_at_most_a_million_automation_points() {
    let many: String = (0..100_000).map(|i| float(&i.to_string(), "1")).collect();
    // Eleven envelopes of 99 999 points each after their default event (each keeps to 100 000 events).
    let mut envelopes: String = (0..11).map(|k| envelope(1_000 + k, &many)).collect();
    envelopes.push_str(&envelope(52174, &[float("0", "-1"), float("8", "1")].concat()));
    let (p, warnings) = import(&set("", &envelopes, ""));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("more than 1000000 automation points") && w.contains("the last 99991 are left out")),
        "{warnings:?}"
    );
    assert!(channel(&p, "Audio").lane("pan").is_none());
}
