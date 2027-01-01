// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn utility_from(inner: &str) -> (Vec<DeviceParam>, Vec<String>) {
    let xml = format!("<StereoGain>{inner}</StereoGain>");
    let doc = roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{e}"));
    let mut warnings = Vec::new();
    let (id, _, params) =
        builtin(doc.root_element(), &mut |w| warnings.push(w)).unwrap_or_else(|| panic!("not mapped"));
    assert_eq!(id, "utility");
    (params, warnings)
}

fn param(params: &[DeviceParam], id: &str) -> f64 {
    params.iter().find(|p| p.id == id).map(|p| p.value).unwrap_or_else(|| panic!("{id} missing: {params:?}"))
}

fn manual_xml(name: &str, value: &str) -> String {
    format!(r#"<{name}><Manual Value="{value}"/><AutomationTarget Id="1"/></{name}>"#)
}

#[test]
fn gain_becomes_decibels() {
    for (stored, db) in [("1", 0.0), ("0.2511886358", -12.0), ("1.99526238", 6.0), ("56.2341309", 35.0), ("0", -70.0)] {
        let (params, _) = utility_from(&manual_xml("Gain", stored));
        assert!((param(&params, "gain") - db).abs() < 1e-3, "{stored}: {}", param(&params, "gain"));
    }
}

#[test]
fn width_or_mid_side_mode() {
    let (params, _) = utility_from(&(manual_xml("StereoWidth", "4") + &manual_xml("MidSideBalance", "0.5")));
    assert_eq!((param(&params, "width"), param(&params, "midSide")), (4.0, 0.0));
    let on = r#"<MidSideBalanceOn Value="true"/>"#;
    for (stored, ours) in [("0", -1.0), ("0.5", -0.5), ("1", 0.0), ("1.5", 0.5), ("2", 1.0)] {
        let (params, _) = utility_from(&(manual_xml("StereoWidth", "4") + &manual_xml("MidSideBalance", stored) + on));
        assert_eq!((param(&params, "width"), param(&params, "midSide")), (1.0, ours), "{stored}");
    }
}

#[test]
fn channel_modes_are_reordered() {
    for (stored, ours) in [("0", 1.0), ("1", 0.0), ("2", 2.0), ("3", 3.0)] {
        let (params, warnings) = utility_from(&manual_xml("ChannelMode", stored));
        assert_eq!(param(&params, "channel"), ours);
        assert!(warnings.is_empty());
    }
    let (params, warnings) = utility_from(&manual_xml("ChannelMode", "7"));
    assert_eq!(param(&params, "channel"), 0.0);
    assert_eq!(warnings.len(), 1);
}

#[test]
fn switches_and_frequency() {
    let xml = [
        manual_xml("Mono", "true"),
        manual_xml("BassMono", "true"),
        manual_xml("BassMonoFrequency", "500"),
        manual_xml("PhaseInvertL", "true"),
        manual_xml("PhaseInvertR", "false"),
        manual_xml("DcFilter", "true"),
        manual_xml("Mute", "false"),
        manual_xml("Balance", "-1"),
        r#"<BassMonoAudition Value="true"/>"#.to_string(),
    ]
    .concat();
    let (params, _) = utility_from(&xml);
    let expected = [
        ("mono", 1.0),
        ("bassMono", 1.0),
        ("bassMonoFrequency", 500.0),
        ("invertLeft", 1.0),
        ("invertRight", 0.0),
        ("dcFilter", 1.0),
        ("mute", 0.0),
        ("balance", -1.0),
        ("bassMonoListen", 1.0),
    ];
    for (id, value) in expected {
        assert_eq!(param(&params, id), value, "{id}");
    }
}

#[test]
fn missing_and_malformed_values_are_left_out() {
    let (params, _) = utility_from(&(manual_xml("Gain", "lots") + &manual_xml("Mono", "maybe")));
    assert!(params.iter().all(|p| p.id != "gain" && p.id != "mono"), "{params:?}");
    assert!(params.iter().all(|p| p.value.is_finite()));
}

fn mapped(tag: &str, inner: &str) -> (&'static str, Vec<DeviceParam>, Vec<String>) {
    let xml = format!("<{tag}>{inner}</{tag}>");
    let doc = roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{e}"));
    let mut warnings = Vec::new();
    let (id, _, params) =
        builtin(doc.root_element(), &mut |w| warnings.push(w)).unwrap_or_else(|| panic!("{tag} not mapped"));
    (id, params, warnings)
}

/// Live's Reverb as a freshly loaded preset stores it (measurements of the device notes).
const REVERB_PRESET: [(&str, &str); 32] = [
    ("PreDelay", "2.5"),
    ("BandHighOn", "false"),
    ("BandLowOn", "true"),
    ("BandFreq", "829.999756"),
    ("BandWidth", "5.8499999"),
    ("SpinOn", "true"),
    ("EarlyReflectModFreq", "0.2977000177"),
    ("EarlyReflectModDepth", "17.5"),
    ("DiffuseDelay", "0.5"),
    ("ShelfHighOn", "true"),
    ("HighFilterType", "0"),
    ("ShelfHiFreq", "4500.00146"),
    ("ShelfHiGain", "0.6999999881"),
    ("ShelfLowOn", "false"),
    ("ShelfLoFreq", "90.0000076"),
    ("ShelfLoGain", "0.75"),
    ("ChorusOn", "true"),
    ("SizeModFreq", "0.02000000142"),
    ("SizeModDepth", "0.01999999955"),
    ("DecayTime", "1200.00012"),
    ("AllPassGain", "0.6000000238"),
    ("AllPassSize", "0.400000006"),
    ("FreezeOn", "false"),
    ("FlatOn", "true"),
    ("CutOn", "true"),
    ("RoomSize", "99.9999924"),
    ("SizeSmoothing", "2"),
    ("StereoSeparation", "100"),
    ("RoomType", "1"),
    ("MixReflect", "1"),
    ("MixDiffuse", "0.02999999933"),
    ("MixDirect", "0.5500000119"),
];

#[test]
fn reverb_takes_every_parameter_in_our_units() {
    let xml: String = REVERB_PRESET.iter().map(|(name, value)| manual_xml(name, value)).collect();
    let (id, params, warnings) = mapped("Reverb", &xml);
    assert_eq!(id, "reverb");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(params.len(), 32);
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-3 * expected.abs().max(1.0), "{id}: {got} against {expected}");
    };
    near("predelay", 0.0025);
    near("decay", 1.2);
    // The band's switches are stored under each other's names.
    near("lowCut", 0.0);
    near("highCut", 1.0);
    near("inputFrequency", 830.0);
    near("spinRate", 0.2977);
    near("shape", 0.5);
    near("highDampingType", 0.0);
    near("diffusion", 0.6);
    near("scale", 0.4);
    near("size", 100.0);
    near("smooth", 2.0);
    near("density", 1.0);
    near("reflect", 0.0);
    // The lowest stored level, 0.03, is the bottom of our range in decibels.
    near("diffuse", REVERB_MIN_LEVEL_DB);
    near("mix", 0.55);
    near("chorusAmount", 0.02);
}

#[test]
fn reverb_steps_outside_their_lists_are_left_out() {
    let xml = manual_xml("RoomType", "7") + &manual_xml("SizeSmoothing", "-1") + &manual_xml("MixReflect", "0");
    let (_, params, warnings) = mapped("Reverb", &xml);
    assert!(params.iter().all(|p| p.id != "density" && p.id != "smooth"), "{params:?}");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(param(&params, "reflect"), REVERB_MIN_LEVEL_DB);
}

#[test]
fn delay_takes_every_parameter_in_our_units() {
    let xml: String = [
        ("DelayLine_SmoothingMode", "1"),
        ("DelayLine_Link", "false"),
        ("DelayLine_PingPong", "true"),
        ("DelayLine_SyncL", "true"),
        ("DelayLine_SyncR", "false"),
        ("DelayLine_TimeL", "0.3749999404"),
        ("DelayLine_TimeR", "0.01287333336"),
        ("DelayLine_SyncedSixteenthL", "2"),
        ("DelayLine_SyncedSixteenthR", "7"),
        ("DelayLine_OffsetL", "-0.1332000017"),
        ("DelayLine_OffsetR", "0.3330000043"),
        ("Feedback", "0.9499999881"),
        ("Freeze", "false"),
        ("Filter_On", "true"),
        ("Filter_Frequency", "999.999878"),
        ("Filter_Bandwidth", "8"),
        ("Modulation_TimeMode", "2"),
        ("Modulation_Frequency", "0.5"),
        ("Modulation_Time", "1.00000024"),
        ("Modulation_SyncedRate", "4.4"),
        ("Modulation_Sixteenth", "16"),
        ("Modulation_Waveform", "6"),
        ("Modulation_Morph", "-1"),
        ("Modulation_AmountTime", "0.25"),
        ("Modulation_AmountFilter", "1"),
        ("DryWet", "0.5"),
        ("DelayLine_SimpleDelayTimeL", "100"),
    ]
    .iter()
    .map(|(name, value)| manual_xml(name, value))
    .collect();
    let (id, params, warnings) = mapped("Delay", &xml);
    assert_eq!(id, "delay");
    assert!(warnings.is_empty(), "{warnings:?}");
    // Every element but the legacy simple-delay time.
    assert_eq!(params.len(), 26);
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-6, "{id}: {got} against {expected}");
    };
    near("transition", 1.0);
    near("link", 0.0);
    near("pingPong", 1.0);
    near("timeLeft", 0.3749999404);
    near("sixteenthsRight", 7.0);
    near("offsetLeft", -0.1332000017);
    near("feedback", 0.9499999881);
    near("filterWidth", 8.0);
    near("lfoMode", 2.0);
    near("lfoSynced", 4.0);
    near("lfoShape", 6.0);
    near("lfoMorph", -1.0);
    near("mix", 0.5);
}

#[test]
fn delay_steps_outside_their_lists_are_left_out() {
    let xml = manual_xml("DelayLine_SmoothingMode", "3") + &manual_xml("Modulation_Waveform", "nine");
    let (_, params, warnings) = mapped("Delay", &xml);
    assert!(params.iter().all(|p| p.id != "transition" && p.id != "lfoShape"), "{params:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// Live's Saturator with every value away from its default, as the calibration set of the
/// device notes stores it.
const SATURATOR_CHANGED: [(&str, &str); 18] = [
    ("PreDrive", "-14.4"),
    ("PreDcFilter", "true"),
    ("Type", "1"),
    ("ColorOn", "false"),
    ("BaseDrive", "-14.4"),
    ("ColorFrequency", "206.1277004"),
    ("ColorWidth", "0.7"),
    ("ColorDepth", "1"),
    ("PostClip", "1"),
    ("PostDrive", "-1"),
    ("DryWet", "0"),
    ("BassShaperThreshold", "-49"),
    ("WsDrive", "0"),
    ("WsLin", "0.3"),
    ("WsCurve", "0.7"),
    ("WsDamp", "1"),
    ("WsPeriod", "1"),
    ("WsDepth", "1"),
];

#[test]
fn saturator_takes_every_parameter_in_our_units() {
    let xml: String = SATURATOR_CHANGED.iter().map(|(name, value)| manual_xml(name, value)).collect();
    let (id, params, warnings) = mapped("Saturator", &xml);
    assert_eq!(id, "saturator");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(params.len(), 18);
    let expected = [
        ("drive", -14.4),
        ("dcFilter", 1.0),
        ("type", 1.0),
        ("color", 0.0),
        // -14.4 dB of the shelf's 36 is -40 %; 1 dB of the bell's 24 is about 4.2 %.
        ("colorLow", -0.4),
        ("colorFrequency", 206.1277004),
        ("colorWidth", 0.7),
        ("colorHigh", 1.0 / 24.0),
        ("postClip", 1.0),
        ("output", -1.0),
        ("mix", 0.0),
        ("threshold", -49.0),
        ("shaperDrive", 0.0),
        ("shaperLinear", 0.3),
        ("shaperCurve", 0.7),
        ("shaperDamp", 1.0),
        ("shaperPeriod", 1.0),
        ("shaperDepth", 1.0),
    ];
    for (id, value) in expected {
        let got = param(&params, id);
        assert!((got - value).abs() < 1e-9, "{id}: {got} against {value}");
    }
}

#[test]
fn saturator_steps_outside_their_lists_are_left_out() {
    let xml = manual_xml("Type", "8") + &manual_xml("PostClip", "-1") + &manual_xml("PreDrive", "loud");
    let (_, params, warnings) = mapped("Saturator", &xml);
    assert!(params.is_empty(), "{params:?}");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
}

/// The parameters and warnings `builtin` maps from a `MidiPitcher` element holding `inner`,
/// checked to land on Suhina's pitch effect.
fn pitch_from(inner: &str) -> (Vec<DeviceParam>, Vec<String>) {
    let xml = format!("<MidiPitcher>{inner}</MidiPitcher>");
    let doc = roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{e}"));
    let mut warnings = Vec::new();
    let (id, name, params) =
        builtin(doc.root_element(), &mut |w| warnings.push(w)).unwrap_or_else(|| panic!("not mapped"));
    assert_eq!((id, name), ("pitch", "Pitch"));
    (params, warnings)
}

/// Every value Live stores for its pitch effect lands on a pitch parameter, without warnings,
/// and the step widths, which have no parameter, are left out.
#[test]
fn pitch_takes_every_stored_value() {
    let xml = [
        manual_xml("Pitch", "-24"),
        manual_xml("PitchScaleDegrees", "3"),
        manual_xml("Lowest", "48"),
        manual_xml("Range", "11"),
        manual_xml("RangeMode", "1"),
        manual_xml("UseCurrentScale", "true"),
        manual_xml("StepWidth", "12"),
        manual_xml("StepWidthScaleDegrees", "7"),
    ]
    .concat();
    let (params, warnings) = pitch_from(&xml);
    let expected = [
        ("pitch", -24.0),
        ("pitchDegrees", 3.0),
        ("lowest", 48.0),
        ("range", 11.0),
        ("mode", 1.0),
        ("followScale", 1.0),
    ];
    for (id, value) in expected {
        assert_eq!(param(&params, id), value, "{id}");
    }
    assert_eq!(params.len(), expected.len(), "the step widths have nowhere to go: {params:?}");
    assert!(warnings.is_empty());
    let ids: Vec<&str> = suhina_device_pitch::INFO.params.iter().map(|p| &*p.id).collect();
    assert!(params.iter().all(|p| ids.contains(&p.id.as_str())), "{params:?}");
}

/// The three range modes map one to one; an unknown mode falls back to the first with a warning,
/// and values that are not numbers are left out.
#[test]
fn pitch_modes_and_bad_values() {
    for (stored, ours) in [("0", 0.0), ("2", 2.0)] {
        assert_eq!(param(&pitch_from(&manual_xml("RangeMode", stored)).0, "mode"), ours);
    }
    let (params, warnings) = pitch_from(&manual_xml("RangeMode", "5"));
    assert_eq!((param(&params, "mode"), warnings.len()), (0.0, 1));
    let (params, _) = pitch_from(&(manual_xml("Pitch", "up") + &manual_xml("UseCurrentScale", "maybe")));
    assert!(params.is_empty(), "{params:?}");
}

/// Live's EQ Three (`FilterEQ3`) as a freshly loaded preset stores it: the gains as linear
/// gains, the band switches as bools, the slope as an index where 1 is the steeper setting.
#[test]
fn eq_three_takes_every_stored_value() {
    let xml = [
        manual_xml("GainLo", "1"),
        manual_xml("GainMid", "1.99526238"),
        manual_xml("GainHi", "0.5011872"),
        manual_xml("LowOn", "false"),
        manual_xml("MidOn", "true"),
        manual_xml("HighOn", "true"),
        manual_xml("FreqLo", "250"),
        manual_xml("FreqHi", "2500"),
        manual_xml("Slope", "1"),
    ]
    .concat();
    let (id, params, warnings) = mapped("FilterEQ3", &xml);
    assert_eq!(id, "dj-eq");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(params.len(), 9);
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-3, "{id}: {got} against {expected}");
    };
    near("low", 0.0);
    near("mid", 6.0);
    near("high", -6.0);
    near("lowKill", 1.0);
    near("midKill", 0.0);
    near("highKill", 0.0);
    near("lowFrequency", 250.0);
    near("highFrequency", 2500.0);
    near("slope", 1.0);
    let ids: Vec<&str> = suhina_device_dj_eq::INFO.params.iter().map(|p| &*p.id).collect();
    assert!(params.iter().all(|p| ids.contains(&p.id.as_str())), "{params:?}");
}

/// A stored gain of 0 is silence, and a slope outside its two settings is noted and left out.
#[test]
fn eq_three_zero_gains_and_odd_slopes() {
    let xml = manual_xml("GainLo", "0") + &manual_xml("Slope", "7");
    let (_, params, warnings) = mapped("FilterEQ3", &xml);
    assert_eq!(param(&params, "low"), SILENCE_DB);
    assert!(params.iter().all(|p| p.id != "slope"), "{params:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// A slope between two settings is not rounded into one of them: it is noted and left out.
#[test]
fn eq_three_fractional_slope_is_not_rounded() {
    let (_, params, warnings) = mapped("FilterEQ3", &manual_xml("Slope", "1.25"));
    assert!(params.iter().all(|p| p.id != "slope"), "{params:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// A gain past the device's range is held there, whatever the project file says.
#[test]
fn eq_three_out_of_range_gains_are_clamped() {
    let xml = manual_xml("GainHi", "16") + &manual_xml("GainLo", "0.01") + &manual_xml("GainMid", "0.000001");
    let (_, params, warnings) = mapped("FilterEQ3", &xml);
    assert_eq!(param(&params, "high"), 6.0, "+24 dB is held at the device's top");
    assert_eq!(param(&params, "low"), -40.0, "−40 dB is inside the range and is kept");
    assert_eq!(param(&params, "mid"), SILENCE_DB, "−120 dB is held at silence");
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// One band's two parameter sets as a saved set stores them.
fn eq_band(band: usize, a: [&str; 5], b: [&str; 5]) -> String {
    let set = |name: &str, v: [&str; 5]| {
        let fields: String =
            ["IsOn", "Mode", "Freq", "Gain", "Q"].iter().zip(v).map(|(f, v)| manual_xml(f, v)).collect();
        format!("<{name}>{fields}</{name}>")
    };
    format!("<Bands.{band}>{}{}</Bands.{band}>", set("ParameterA", a), set("ParameterB", b))
}

#[test]
fn eq_eight_takes_both_parameter_sets_of_every_band() {
    // Plain values may come with spaces or as 0.0; they read as numbers.
    let mut xml = String::from(r#"<Precision Value="0.0" /><Mode Value=" 2" /><EditMode Value="false" />"#);
    xml += &manual_xml("GlobalGain", "-3.5");
    xml += &manual_xml("Scale", "-0.5");
    xml += &manual_xml("AdaptiveQ", "false");
    for band in 0..8 {
        let freq = format!("{}", 100 * (band + 1));
        xml += &eq_band(band, ["true", "3", &freq, "4.5", "2"], ["false", "7", "18000", "0", "0.7071067095"]);
    }
    let (id, params, warnings) = mapped("Eq8", &xml);
    assert_eq!(id, "eq");
    assert!(warnings.is_empty(), "{warnings:?}");
    // Every band of both sets, the three globals, the Mid/Side mode as 16 placements and bands
    // 9–16 in use, and curve B's eight 48 dB high cuts' Slope.
    assert_eq!(params.len(), 80 + 3 + 24 + 8);
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-9, "{id}: {got} against {expected}");
    };
    near("output", -3.5);
    near("scale", -0.5);
    near("adaptiveQ", 0.0);
    assert!(params.iter().all(|p| p.id != "mode"));
    near("a1Place", 3.0);
    near("a9Place", 4.0);
    near("a16InUse", 1.0);
    near("a1On", 1.0);
    near("a1Type", 2.0); // a bell
    near("a8Frequency", 800.0);
    near("a3Gain", 4.5);
    near("a5Q", 2.0);
    near("a10On", 0.0);
    near("a15Type", 5.0); // a high cut…
    near("a15Slope", 6.0); // …of 48 dB/octave
    near("a16Q", 0.7071067095);
}

#[test]
fn eq_eight_odd_values_are_noted() {
    let xml = format!(
        r#"<Precision Value="1" /><Mode Value="5" />{}"#,
        eq_band(0, ["true", "9", "100", "0", "1"], ["true", "1", "x", "0", "1"])
    );
    let (_, params, warnings) = mapped("Eq8", &xml);
    // Oversampling, the mode and band 1's type are noted; the type and the unreadable
    // frequency are left out.
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(params.iter().all(|p| p.id != "mode" && p.id != "a1Type" && p.id != "a9Frequency"), "{params:?}");
    assert_eq!(param(&params, "a9Type"), 0.0, "EQ Eight's Low Cut 12 is a low cut…");
    assert_eq!(param(&params, "a9Slope"), 1.0, "…of 12 dB/octave");
}

#[test]
fn other_devices_are_not_mapped() {
    let doc = roxmltree::Document::parse("<Compressor2/>").unwrap_or_else(|e| panic!("{e}"));
    assert!(builtin(doc.root_element(), &mut |_| {}).is_none());
}

/// A Simpler or Sampler element as Live stores it, with the values these tests change. A part
/// is `MultiSamplePart` elements' insides; `globals` the device's other elements.
fn sampler_xml(tag: &str, parts: &[String], globals: &str) -> String {
    let parts: String = parts.iter().map(|p| format!("<MultiSamplePart>{p}</MultiSamplePart>")).collect();
    format!(
        "<{tag}><Player><MultiSampleMap><SampleParts>{parts}</SampleParts></MultiSampleMap></Player>{globals}</{tag}>"
    )
}

/// A zone of `frames` frames at 48 kHz, playing `start` … `end` from root `root`.
fn zone(start: u32, end: u32, root: u32, extra: &str) -> String {
    format!(
        r#"<KeyRange><Min Value="0"/><Max Value="127"/></KeyRange><VelocityRange><Min Value="1"/><Max Value="127"/></VelocityRange>
        <RootKey Value="{root}"/><Detune Value="0"/><Panorama Value="0"/><Volume Value="1.58489585"/>
        <SampleStart Value="{start}"/><SampleEnd Value="{end}"/>
        <SampleRef><FileRef><RelativePath Value="Samples/Imported/0 Lead Vocals.wav"/><Path Value="E:/Set/Samples/Imported/0 Lead Vocals.wav"/></FileRef>
        <DefaultDuration Value="11452800"/><DefaultSampleRate Value="48000"/></SampleRef>{extra}"#
    )
}

fn sampler_from(xml: &str) -> (Option<SamplerImport>, Vec<String>) {
    let doc = roxmltree::Document::parse(xml).unwrap_or_else(|e| panic!("{e}"));
    let mut warnings = Vec::new();
    let import = sampler(doc.root_element(), SamplerMoves { filter: false, lfo: false, lfo_heard: false }, &mut |w| {
        warnings.push(w)
    });
    (import, warnings)
}

#[test]
fn a_one_zone_sampler_plays_its_region_from_its_root() {
    // As the UK Garage set's vocal Sampler: a 0.2 s region of a long file, root 73, the zone at
    // +4 dB and the device at -12 dB, no velocity, five voices' index.
    let globals = [
        r#"<VolumeAndPan>"#,
        &manual_xml("Volume", "-12"),
        &manual_xml("VolumeVelScale", "0"),
        &manual_xml("Panorama", "0"),
        r#"<Envelope>"#,
        &manual_xml("AttackTime", "0.1000000015"),
        &manual_xml("DecayTime", "599.999878"),
        &manual_xml("SustainLevel", "1"),
        &manual_xml("ReleaseTime", "50.0000038"),
        r#"</Envelope></VolumeAndPan>"#,
        r#"<Filter>"#,
        &manual_xml("IsOn", "true"),
        r#"<Slot><Value><SimplerFilter>"#,
        &manual_xml("Type", "0"),
        &manual_xml("Freq", "22000"),
        &manual_xml("Res", "0.09090908617"),
        r#"</SimplerFilter></Value></Slot></Filter>"#,
        r#"<Globals><NumVoices Value="5"/><RetriggerMode Value="true"/><PlaybackMode Value="0"/></Globals>"#,
    ]
    .concat();
    let xml = sampler_xml("MultiSampler", &[zone(6398104, 6407909, 73, "")], &globals);
    let (import, warnings) = sampler_from(&xml);
    let import = import.unwrap_or_else(|| panic!("not mapped"));
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = &import.params;
    assert!((param(p, "start") - 6398104. / 11452800.).abs() < 1e-12);
    assert!((param(p, "end") - 6407910. / 11452800.).abs() < 1e-12);
    assert_eq!(param(p, "root"), 73.);
    assert!((param(p, "gain") - (-12. + 20. * 1.58489585f64.log10())).abs() < 1e-9, "{}", param(p, "gain"));
    assert_eq!(param(p, "velocity"), 0.);
    assert_eq!(param(p, "playback"), 0., "Classic without a loop holds while the key is down");
    assert_eq!(param(p, "filter"), 0., "a low-pass open above hearing is no filter");
    assert_eq!(param(p, "poly"), 6.);
    assert!((param(p, "attack") - 0.0001).abs() < 1e-9 && (param(p, "release") - 0.05).abs() < 1e-6);
    assert_eq!(
        import.file,
        Some(("Samples/Imported/0 Lead Vocals.wav".into(), Some("E:/Set/Samples/Imported/0 Lead Vocals.wav".into())))
    );
}

#[test]
fn a_slicing_simpler_takes_its_method_sensitivity_and_voices() {
    let extra = r#"<SlicingThreshold Value="100"/><SlicingBeatGrid Value="4"/><SlicingRegions Value="8"/><SlicingStyle Value="0"/>"#;
    let globals = [
        r#"<VolumeAndPan><OneShotEnvelope>"#,
        &manual_xml("SustainMode", "0"),
        r#"</OneShotEnvelope></VolumeAndPan>"#,
        r#"<Globals><PlaybackMode Value="2"/></Globals><SimplerSlicing><PlaybackMode Value="0"/></SimplerSlicing>"#,
    ]
    .concat();
    let (import, _) = sampler_from(&sampler_xml("OriginalSimpler", &[zone(0, 11452799, 60, extra)], &globals));
    let p = import.unwrap_or_else(|| panic!("not mapped")).params;
    assert_eq!(
        ["mode", "slice_by", "sensitivity", "slice_overlap", "slice_release"].map(|id| param(&p, id)),
        [2., 0., 1., 0., 0.]
    );
    assert_eq!((param(&p, "start"), param(&p, "end")), (0., 1.));
}

#[test]
fn manual_slices_become_fractions_of_the_file() {
    let extra = r#"<SlicingStyle Value="3"/><ManualSlicePoints><SlicePoint TimeInSeconds="23.86" Rank="0"/><SlicePoint TimeInSeconds="nan" Rank="0"/><SlicePoint TimeInSeconds="999" Rank="0"/></ManualSlicePoints>"#;
    let globals = r#"<Globals><PlaybackMode Value="2"/></Globals>"#;
    let (import, _) = sampler_from(&sampler_xml("OriginalSimpler", &[zone(0, 11452799, 60, extra)], globals));
    let slices = import.unwrap_or_else(|| panic!("not mapped")).slices;
    assert_eq!(slices.len(), 1, "a broken and an outside point are left out: {slices:?}");
    assert!((slices[0] - 23.86 * 48000. / 11452800.).abs() < 1e-12);
}

#[test]
fn a_sampler_with_several_samples_stays_a_placeholder() {
    let xml = sampler_xml("MultiSampler", &[zone(0, 100, 60, ""), zone(0, 100, 72, "")], "");
    let (import, warnings) = sampler_from(&xml);
    assert!(import.is_none());
    assert_eq!(warnings.len(), 1);
}

#[test]
fn a_sampler_without_values_is_still_a_sampler() {
    // Nothing stored but the element: the device keeps its defaults where nothing was read.
    let (import, warnings) = sampler_from("<OriginalSimpler/>");
    let import = import.unwrap_or_else(|| panic!("not mapped"));
    assert!(import.file.is_none() && import.slices.is_empty() && warnings.is_empty());
    assert_eq!(param(&import.params, "playback"), 0.);
}

/// A warped sample's mode takes the clips' codes (docs/spec/als-format.md › Warp modes) into the
/// sampler's `warp_mode`, listed in `StretchMode`'s order; an unknown code says so.
#[test]
fn a_warped_samples_mode_takes_the_clips_codes() {
    let warped = |code: &str| {
        let extra = format!(
            r#"<SampleWarpProperties><IsWarped Value="true"/><WarpMode Value="{code}"/></SampleWarpProperties>"#
        );
        sampler_from(&sampler_xml("OriginalSimpler", &[zone(0, 11452799, 60, &extra)], ""))
    };
    for (code, index) in [("0", 1.), ("1", 2.), ("2", 3.), ("3", 0.), ("4", 4.), ("6", 5.)] {
        let (import, warnings) = warped(code);
        let import = import.unwrap_or_else(|| panic!("not mapped"));
        assert_eq!(param(&import.params, "warp_mode"), index, "code {code}");
        assert!(warnings.iter().all(|w| !w.contains("warp mode")), "{warnings:?}");
    }
    let (_, warnings) = warped("5");
    assert!(warnings.iter().any(|w| w.contains("sampler warp mode Some(\"5\")")), "{warnings:?}");
}

/// Live's Multiband Dynamics (`MultibandDynamics`) with values like an OTT-style setting: every
/// physical value as it is, the ratios as slopes, the times in seconds, and notes for what is not
/// imported (a merged band, the side-chain); a band's solo comes with it.
#[test]
fn multiband_dynamics_takes_every_stored_value() {
    let mut xml = vec![
        manual_xml("SplitLowMid", "88.28"),
        manual_xml("SplitMidHigh", "2500"),
        manual_xml("EnvelopeIsPeak", "true"),
        manual_xml("SoftKnee", "false"),
        manual_xml("GlobalAmount", "0.48"),
        manual_xml("GlobalTime", "3.16"),
        manual_xml("OutputGain", "1.5"),
    ];
    for band in ["Low", "Mid", "High"] {
        xml.extend([
            manual_xml(&format!("Active{band}"), "true"),
            manual_xml(&format!("InputGain{band}"), "5.2"),
            manual_xml(&format!("AboveThreshold{band}"), "-30.25"),
            manual_xml(&format!("AboveRatio{band}"), "-0.75"),
            manual_xml(&format!("BelowThreshold{band}"), "-41.75"),
            manual_xml(&format!("BelowRatio{band}"), "0.5"),
            manual_xml(&format!("Attack{band}"), "22.4"),
            manual_xml(&format!("Release{band}"), "282"),
            manual_xml(&format!("Gain{band}"), "-3"),
        ]);
    }
    xml.push("<SoloMid Value=\"true\" /><SplitLowMidOn Value=\"false\" />".to_owned());
    xml.push("<SideChain><OnOff><Manual Value=\"true\" /></OnOff></SideChain>".to_owned());
    let (id, params, warnings) = mapped("MultibandDynamics", &xml.concat());
    assert_eq!(id, "multiband");
    assert_eq!(params.len(), 7 + 3 * 9 + 1);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-6, "{id}: {got} against {expected}");
    };
    near("lowCrossover", 88.28);
    near("highCrossover", 2500.0);
    near("peak", 1.0);
    near("softKnee", 0.0);
    near("amount", 0.48);
    near("time", 3.16);
    near("output", 1.5);
    near("midSolo", 1.0);
    for band in ["low", "mid", "high"] {
        near(&format!("{band}On"), 1.0);
        near(&format!("{band}Input"), 5.2);
        near(&format!("{band}AboveThreshold"), -30.25);
        near(&format!("{band}AboveSlope"), 0.25);
        near(&format!("{band}BelowThreshold"), -41.75);
        near(&format!("{band}BelowSlope"), 0.5);
        near(&format!("{band}Attack"), 0.0224);
        near(&format!("{band}Release"), 0.282);
        near(&format!("{band}Gain"), -3.0);
    }
}

/// Ratios outside their stored ranges are held at the ends, so the slopes stay in ours.
#[test]
fn multiband_dynamics_holds_ratios_in_range() {
    let xml = [manual_xml("AboveRatioMid", "-4"), manual_xml("BelowRatioMid", "9")].concat();
    let (_, params, _) = mapped("MultibandDynamics", &xml);
    assert_eq!(param(&params, "midAboveSlope"), 0.0);
    assert_eq!(param(&params, "midBelowSlope"), 0.0);
}

/// Live's Drum Buss (`DrumBuss`) with every value away from its default: fractions pass
/// through, the linear gains become decibels held in our ranges, and the drive type is a step.
#[test]
fn drum_buss_takes_every_stored_value() {
    let xml = [
        manual_xml("InputTrim", "0.2511886358"),
        manual_xml("EnableCompression", "true"),
        manual_xml("DriveType", "1"),
        manual_xml("DriveAmount", "0.75"),
        manual_xml("CrunchAmount", "0.4"),
        manual_xml("DampingFrequency", "2000"),
        manual_xml("TransientShaping", "-0.5"),
        manual_xml("BoomAmount", "0.8"),
        manual_xml("BoomFrequency", "63"),
        manual_xml("BoomDecay", "0.25"),
        manual_xml("BoomAudition", "true"),
        manual_xml("DryWet", "0.6"),
        manual_xml("OutputGain", "1.99526238"),
    ]
    .concat();
    let (id, params, warnings) = mapped("DrumBuss", &xml);
    assert_eq!(id, "drum-enhancer");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(params.len(), 13);
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-4, "{id}: {got} against {expected}");
    };
    near("trim", -12.0);
    near("comp", 1.0);
    near("driveType", 1.0);
    near("drive", 0.75);
    near("crunch", 0.4);
    near("damp", 2000.0);
    near("transients", -0.5);
    near("boom", 0.8);
    near("boomFrequency", 63.0);
    near("boomDecay", 0.25);
    near("boomAudition", 1.0);
    near("mix", 0.6);
    near("output", 3.0);
}

/// Silent or too loud stored gains are held at our ends, and a drive type outside its list is
/// left at the default with a warning.
#[test]
fn drum_buss_holds_gains_and_checks_drive_type() {
    let xml = [manual_xml("InputTrim", "5"), manual_xml("OutputGain", "0"), manual_xml("DriveType", "7")].concat();
    let (_, params, warnings) = mapped("DrumBuss", &xml);
    assert_eq!(param(&params, "trim"), 0.0);
    assert_eq!(param(&params, "output"), -40.0);
    assert!(params.iter().all(|p| p.id != "driveType"), "{params:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// More than the interaction limit holds every automated target back without probing pairs.
#[test]
fn automated_parameters_above_the_limit_are_all_held_back() {
    let parameters: String = (0..=MAX_INTERACTING_PARAMETERS)
        .map(|index| format!(r#"<Parameter{index}><Manual Value="false"/></Parameter{index}>"#))
        .collect();
    let xml = format!("<OriginalSimpler>{parameters}</OriginalSimpler>");
    let document = roxmltree::Document::parse(&xml).expect("valid test XML");
    let device = document.root_element();
    let automated: Vec<_> = device
        .descendants()
        .filter(|node| node.has_tag_name("Manual"))
        .map(|manual| (manual, Stored::Flag(false)))
        .collect();

    let held_back = interacting(device, &automated);
    assert_eq!(automated.len(), MAX_INTERACTING_PARAMETERS + 1);
    assert_eq!(held_back.len(), automated.len());
    assert!(automated.iter().all(|(manual, _)| held_back.contains(&manual.id())));
}

/// Exactly as many automated parameters as the limit do not trigger the safety cutoff.
#[test]
fn automated_parameters_at_the_limit_do_not_trigger_the_interaction_cutoff() {
    let parameters: String = (0..MAX_INTERACTING_PARAMETERS)
        .map(|index| format!(r#"<Parameter{index}><Manual Value="false"/></Parameter{index}>"#))
        .collect();
    let xml = format!("<OriginalSimpler>{parameters}</OriginalSimpler>");
    let document = roxmltree::Document::parse(&xml).expect("valid test XML");
    let device = document.root_element();
    let automated: Vec<_> = device
        .descendants()
        .filter(|node| node.has_tag_name("Manual"))
        .map(|manual| (manual, Stored::Flag(false)))
        .collect();

    assert_eq!(automated.len(), MAX_INTERACTING_PARAMETERS);
    assert!(interacting(device, &automated).is_empty());
}

#[test]
fn roar_takes_its_parameters_in_our_units() {
    let mut xml = vec![
        manual_xml("Input_InputGain", "0.2511886358"),
        manual_xml("Input_ToneAmount", "0.5"),
        manual_xml("Input_ToneFrequency", "180"),
        manual_xml("Input_ColorOn", "true"),
        manual_xml("Input_Blend", "0.25"),
        manual_xml("Input_LowMidCrossover", "200"),
        manual_xml("Input_MidHighCrossover", "2000"),
        "<Input_RoutingMode Value=\"3\" />".to_owned(),
        "<HiQuality Value=\"true\" />".to_owned(),
        manual_xml("Feedback_FeedbackAmount", "0.5"),
        manual_xml("Feedback_FeedbackTimeMode", "0"),
        manual_xml("Feedback_FeedbackTime", "0.01818181947"),
        manual_xml("Feedback_FeedbackSyncedRate", "-4"),
        manual_xml("Feedback_FeedbackNote", "45"),
        manual_xml("Feedback_FeedbackFrequency", "1000"),
        manual_xml("Feedback_FeedbackBandwidth", "8"),
        manual_xml("Feedback_FeedbackInvert", "true"),
        manual_xml("Feedback_FeedbackGateOn", "true"),
        manual_xml("Output_CompressionAmount", "0.25"),
        manual_xml("Output_CompressorHighpassFilterOn", "true"),
        manual_xml("Output_OutputGain", "0.5"),
        manual_xml("Output_DryWet", "1"),
        manual_xml("GlobalModulationAmount", "1.5"),
        format!(
            "<AudioSideChain><RoutedInput>{}</RoutedInput>{}</AudioSideChain>",
            manual_xml("Volume", "0.5011872336"),
            manual_xml("DryWet", "0.25")
        ),
        manual_xml("ModulationSources_Lfo1_RateMode", "1"),
        manual_xml("ModulationSources_Lfo1_Rate", "1"),
        manual_xml("ModulationSources_Lfo1_SyncedRate", "0"),
        manual_xml("ModulationSources_Lfo1_Sixteenth", "8"),
        manual_xml("ModulationSources_Lfo1_Waveform", "1"),
        manual_xml("ModulationSources_Lfo1_Morph", "-0.25"),
        manual_xml("ModulationSources_Lfo1_SmoothingAmount", "0.05"),
        manual_xml("ModulationSources_Lfo2_RateMode", "0"),
        manual_xml("ModulationSources_Lfo2_Rate", "2"),
        manual_xml("ModulationSources_Lfo2_SyncedRate", "3"),
        manual_xml("ModulationSources_Lfo2_Sixteenth", "4"),
        manual_xml("ModulationSources_Lfo2_Waveform", "4"),
        manual_xml("ModulationSources_Lfo2_Morph", "0.5"),
        manual_xml("ModulationSources_Lfo2_SmoothingAmount", "0.5"),
        manual_xml("ModulationSources_Envelope_Attack", "0.001"),
        manual_xml("ModulationSources_Envelope_Release", "0.1"),
        manual_xml("ModulationSources_Envelope_HoldOn", "true"),
        manual_xml("ModulationSources_Envelope_Threshold", "0.5"),
        manual_xml("ModulationSources_Envelope_Amount", "1"),
        manual_xml("ModulationSources_Envelope_Frequency", "1000"),
        manual_xml("ModulationSources_Envelope_Width", "8"),
        manual_xml("ModulationSources_Noise_RateMode", "1"),
        manual_xml("ModulationSources_Noise_Rate", "1"),
        manual_xml("ModulationSources_Noise_SyncedRate", "-2"),
        manual_xml("ModulationSources_Noise_Sixteenth", "4"),
        manual_xml("ModulationSources_Noise_Type", "2"),
        manual_xml("ModulationSources_Noise_SmoothingAmount", "0.05"),
        "<ModulationMatrix_Output_Lfo1 Value=\"0.5\" />".to_owned(),
        "<ModulationMatrix_Stage2Amount_Env Value=\"-0.25\" />".to_owned(),
    ];
    for n in 1..=3 {
        let p = format!("Stage{n}_");
        xml.extend([
            manual_xml(&format!("{p}On"), "true"),
            manual_xml(&format!("{p}Shaper_On"), "false"),
            manual_xml(&format!("{p}Shaper_Type"), "11"),
            manual_xml(&format!("{p}Shaper_Amount"), "0.5"),
            manual_xml(&format!("{p}Shaper_Bias"), "-0.5"),
            manual_xml(&format!("{p}Shaper_Trim"), "0.5011872336"),
            manual_xml(&format!("{p}Filter_On"), "true"),
            manual_xml(&format!("{p}Filter_Type"), "8"),
            manual_xml(&format!("{p}Filter_Frequency"), "1200"),
            manual_xml(&format!("{p}Filter_Resonance"), "0.25"),
            manual_xml(&format!("{p}Filter_Morph"), "0.75"),
            manual_xml(&format!("{p}Filter_PeakGain"), "0.5011872336"),
            manual_xml(&format!("{p}Filter_PreOn"), "true"),
        ]);
    }
    let (id, params, warnings) = mapped("Roar", &xml.concat());
    assert_eq!(id, "lion");
    assert!(warnings.is_empty(), "{warnings:?}");
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-4, "{id}: {got} against {expected}");
    };
    near("drive", -12.0);
    near("toneAmount", 0.5);
    near("toneFrequency", 180.0);
    near("color", 1.0);
    near("blend", 0.75);
    for (stored, expected) in [("0", 1.0), ("0.25", 0.75), ("1", 0.0), ("2", 0.0), ("-1", 1.0)] {
        let (_, params, warnings) = mapped("Roar", &manual_xml("Input_Blend", stored));
        assert!(warnings.is_empty(), "{warnings:?}");
        let got = param(&params, "blend");
        assert!((got - expected).abs() < 1e-6, "Input_Blend {stored}: {got} against {expected}");
    }
    near("lowCrossover", 200.0);
    near("highCrossover", 2000.0);
    near("routing", 3.0);
    near("hiQuality", 1.0);
    for n in 1..=3 {
        let p = format!("stage{n}");
        near(&format!("{p}On"), 1.0);
        near(&format!("{p}ShaperOn"), 0.0);
        near(&format!("{p}ShaperType"), 11.0);
        near(&format!("{p}ShaperAmount"), 0.5);
        near(&format!("{p}ShaperBias"), -0.5);
        near(&format!("{p}ShaperLevel"), -6.0);
        near(&format!("{p}FilterOn"), 1.0);
        near(&format!("{p}FilterType"), 8.0);
        near(&format!("{p}FilterFrequency"), 1200.0);
        near(&format!("{p}FilterResonance"), 0.25);
        near(&format!("{p}FilterMorph"), 0.75);
        near(&format!("{p}FilterPeak"), -6.0);
        near(&format!("{p}FilterPre"), 1.0);
    }
    near("feedbackAmount", 0.5);
    near("feedbackTimeMode", 0.0);
    near("feedbackTime", 0.01818181947);
    near("feedbackSynced", 3.0);
    near("feedbackNote", 45.0);
    near("feedbackFrequency", 1000.0);
    near("feedbackWidth", 8.0);
    near("feedbackInvert", 1.0);
    near("feedbackGate", 1.0);
    near("compAmount", 0.25);
    near("compHighPass", 1.0);
    near("output", -6.0206);
    near("mix", 1.0);
    near("globalModAmount", 1.5);
    near("sidechainGain", -6.0);
    near("sidechainMix", 0.25);
    near("lfo1RateMode", 1.0);
    near("lfo1Rate", 1.0);
    near("lfo1Synced", 6.0);
    near("lfo1Sixteenth", 8.0);
    near("lfo1Wave", 1.0);
    near("lfo1Morph", -0.25);
    near("lfo1Smooth", 0.05);
    near("lfo2RateMode", 0.0);
    near("lfo2Rate", 2.0);
    near("lfo2Synced", 9.0);
    near("lfo2Sixteenth", 4.0);
    near("lfo2Wave", 4.0);
    near("lfo2Morph", 0.5);
    near("lfo2Smooth", 0.5);
    near("envAttack", 0.001);
    near("envRelease", 0.1);
    near("envHold", 1.0);
    near("envThreshold", 40.0 * 0.5f64.log10());
    assert!(
        (param(&params, "envThreshold") + 12.041_199_826_559_248).abs() < 1e-4,
        "observed half-amplitude threshold is -12 dB"
    );
    near("envGain", 0.0);
    near("envFrequency", 1000.0);
    near("envWidth", 8.0);
    near("noiseRateMode", 1.0);
    near("noiseRate", 1.0);
    near("noiseSynced", 4.0);
    near("noiseSixteenth", 4.0);
    near("noiseType", 2.0);
    near("noiseSmooth", 0.05);
    near("modOutputLfo1", 0.5);
    near("modStage2AmountEnv", -0.25);
}

#[test]
fn roar_rounds_shifted_synced_rates_after_the_shift() {
    let xml = [
        manual_xml("Feedback_FeedbackSyncedRate", "-4.5"),
        manual_xml("ModulationSources_Lfo1_SyncedRate", "-0.5"),
        manual_xml("ModulationSources_Noise_SyncedRate", "-0.5"),
    ]
    .concat();
    let (id, params, warnings) = mapped("Roar", &xml);
    assert_eq!(id, "lion");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(param(&params, "feedbackSynced"), 3.0);
    assert_eq!(param(&params, "lfo1Synced"), 6.0);
    assert_eq!(param(&params, "noiseSynced"), 6.0);
}

#[test]
fn roar_notes_the_parts_it_does_not_map() {
    let xml = [
        manual_xml("Input_InputGain", "lots"),
        manual_xml("Stage1_Shaper_Type", "12"),
        manual_xml("Stage2_Filter_Type", "-1"),
        manual_xml("Feedback_FeedbackSyncedRate", "1"),
        manual_xml("ModulationSources_Lfo1_SyncedRate", "4"),
        manual_xml("ModulationSources_Noise_SyncedRate", "-7"),
        "<Input_RoutingMode Value=\"9\" />".to_owned(),
        "<Feedback_FeedbackNoteSource Value=\"1\" />".to_owned(),
        "<AudioSideChain><OnOff><Manual Value=\"true\" /></OnOff></AudioSideChain>".to_owned(),
    ]
    .concat();
    let (id, params, warnings) = mapped("Roar", &xml);
    assert_eq!(id, "lion");
    assert_eq!(params.len(), 0, "{params:?}");
    assert_eq!(warnings.len(), 8, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("side-chain")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("MIDI feedback pitch")), "{warnings:?}");
}

#[test]
fn roar_converts_envelope_gain_and_maps_every_matrix_cell() {
    let gain = |stored: &str| {
        let (_, params, warnings) = mapped("Roar", &manual_xml("ModulationSources_Envelope_Amount", stored));
        assert!(warnings.is_empty(), "{warnings:?}");
        param(&params, "envGain")
    };
    assert_eq!(gain("0"), 0.0);
    assert_eq!(gain("0.5"), 0.0, "below unity clamps to the 0 dB floor");
    assert!((gain("2") - 6.020_599_913_279_624).abs() < 1e-4);

    let mut xml = String::new();
    let mut expected = Vec::new();
    for (target_index, target) in ROAR_MATRIX_TARGETS.iter().enumerate() {
        for (source_index, source) in ROAR_MATRIX_SOURCES.iter().enumerate() {
            let value = ((target_index * 4 + source_index + 1) as f64) / 200.0;
            xml.push_str(&format!("<ModulationMatrix_{target}_{source} Value=\"{value}\" />"));
            expected.push((format!("mod{target}{source}"), if *target == "Blend" { -value } else { value }));
        }
    }
    let (id, params, warnings) = mapped("Roar", &xml);
    assert_eq!(id, "lion");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(params.len(), expected.len());
    let info = suhina_device_registry::info("lion").expect("Lion is registered");
    for (id, value) in expected {
        assert!(info.params.iter().any(|p| p.id == id), "{id} is not a Lion parameter");
        assert!((param(&params, &id) - value).abs() < 1e-6, "{id}");
    }
}

#[test]
fn glue_compressor_takes_every_parameter_in_our_units() {
    let xml = [
        manual_xml("Threshold", "-23.8"),
        manual_xml("Range", "15"),
        manual_xml("Makeup", "6"),
        manual_xml("Attack", "5"),
        manual_xml("Ratio", "2"),
        manual_xml("Release", "6"),
        manual_xml("DryWet", "0.5"),
        manual_xml("PeakClipIn", "true"),
        "<Oversample Value=\"true\"/>".to_string(),
        "<SideChainListen Value=\"true\"/>".to_string(),
        "<SideChain>".to_string(),
        manual_xml("OnOff", "false"),
        "<RoutedInput>".to_string(),
        manual_xml("Volume", "0.5"),
        "</RoutedInput>".to_string(),
        manual_xml("DryWet", "0.25"),
        "</SideChain>".to_string(),
        "<SideChainEq>".to_string(),
        manual_xml("On", "true"),
        manual_xml("Mode", "1"),
        manual_xml("Freq", "1000"),
        manual_xml("Q", "2"),
        manual_xml("Gain", "12"),
        "</SideChainEq>".to_string(),
    ]
    .concat();
    let (id, params, warnings) = mapped("GlueCompressor", &xml);
    assert_eq!(id, "bus-compressor");
    assert!(warnings.is_empty(), "{warnings:?}");
    let near = |id: &str, expected: f64| {
        let got = param(&params, id);
        assert!((got - expected).abs() < 1e-3, "{id}: {got} against {expected}");
    };
    near("threshold", -23.8);
    near("range", 15.0);
    near("makeup", 6.0);
    near("attack", 5.0);
    near("ratio", 2.0);
    near("release", 6.0);
    near("mix", 0.5);
    near("softClip", 1.0);
    near("oversample", 1.0);
    near("sidechainListen", 1.0);
    near("sidechainGain", 20.0 * 0.5f64.log10());
    near("sidechainMix", 0.25);
    near("sidechainEQ", 1.0);
    near("sidechainEQType", 1.0);
    near("sidechainEQFrequency", 1000.0);
    near("sidechainEQQ", 2.0);
    near("sidechainEQGain", 12.0);
}

#[test]
fn glue_compressor_warns_about_sidechain_routing_and_bad_steps() {
    let xml = [
        "<SideChain>",
        &manual_xml("OnOff", "true"),
        "</SideChain>",
        "<SideChainEq>",
        &manual_xml("Mode", "9"),
        "</SideChainEq>",
    ]
    .concat();
    let (_, params, warnings) = mapped("GlueCompressor", &xml);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(params.iter().all(|p| p.id != "sidechainEQType"), "{params:?}");
    // A side-chain volume at the bottom of its range is silence, and one above the top is
    // held at +24 dB like the device's own parameter.
    let xml = ["<SideChain><RoutedInput>", &manual_xml("Volume", "0"), "</RoutedInput></SideChain>"].concat();
    let (_, params, _) = mapped("GlueCompressor", &xml);
    assert_eq!(param(&params, "sidechainGain"), -70.0);
    let xml = ["<SideChain><RoutedInput>", &manual_xml("Volume", "100"), "</RoutedInput></SideChain>"].concat();
    let (_, params, _) = mapped("GlueCompressor", &xml);
    assert_eq!(param(&params, "sidechainGain"), 24.0);
}
