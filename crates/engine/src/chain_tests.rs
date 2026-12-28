// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device chains in the renderer: effects on a track, instruments playing its notes, launched
//! clips, the transport, graph swaps.

use crate::{RenderInputs, RenderOptions};
use suhina_model::*;

use crate::{LaunchCommand, Renderer, render_launches, render_offline};

pub(crate) const SR: u32 = 48_000;
/// Frames per beat at 120 bpm.
pub(crate) const BEAT: usize = SR as usize / 2;

pub(crate) fn note(time: f64, duration: f64, key: u8) -> Note {
    Note::new(time, duration, key, 1.0)
}

pub(crate) fn device(id: &str, params: &[(&str, f64)]) -> Device {
    Device {
        params: params.iter().map(|(p, v)| DeviceParam::new(*p, *v)).collect(),
        ..Device::new(id, DeviceKind::Builtin(id.into()))
    }
}

/// One track playing `notes` from an arrangement clip of `length` beats and, in its launcher
/// slot, a looping clip of the same notes; `devices` on its channel.
pub(crate) fn project(notes: Vec<Note>, length: f64, devices: Vec<Device>) -> Project {
    let clip = |start: f64, looping: bool| Clip {
        loop_range: looping.then_some(LoopRange { start: 0.0, end: length }),
        ..Clip::new(ContentId(1), start, length)
    };
    Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "T")
        }],
        channels: vec![Channel { devices, ..Channel::new(ChannelId(1), "C") }],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "l".into(),
                track: Some(TrackId(1)),
                clips: vec![clip(0.0, false)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        launcher: Launcher {
            scenes: vec![Scene::default()],
            columns: vec![LauncherColumn {
                track: TrackId(1),
                slots: vec![Slot { clip: Some(clip(0.0, true)), has_stop: true }],
            }],
        },
        ..Project::default()
    }
}

pub(crate) fn left(out: &[f32]) -> Vec<f32> {
    out.as_chunks::<2>().0.iter().map(|[l, _]| *l).collect()
}

pub(crate) fn peak(out: &[f32]) -> f32 {
    out.iter().fold(0.0, |m, s| m.max(s.abs()))
}

pub(crate) fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
}

/// Frequency from upward zero crossings (mono).
fn frequency(signal: &[f32]) -> f64 {
    let crossings: Vec<usize> =
        signal.windows(2).enumerate().filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0).map(|(i, _)| i).collect();
    let (Some(first), Some(last)) = (crossings.first(), crossings.last()) else { return 0.0 };
    (crossings.len() - 1) as f64 * f64::from(SR) / (last - first) as f64
}

pub(crate) fn blocks(renderer: &mut Renderer, count: usize, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; frames * 2];
    for _ in 0..count {
        renderer.process(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

#[test]
fn an_effect_on_a_track_processes_its_sound_before_the_fader() {
    let notes = vec![note(0.0, 2.0, 69)];
    let plain =
        render_offline(&project(notes.clone(), 2.0, vec![]), SR, 512, suhina_device_registry::factory()).unwrap();
    let half = render_offline(
        &project(notes.clone(), 2.0, vec![device("utility", &[("gain", -6.0206)])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let neutral = render_offline(
        &project(notes.clone(), 2.0, vec![device("utility", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    // The chain adds a tail to the render.
    assert!(half.len() > plain.len());
    assert!(max_diff(&neutral[..plain.len()], &plain) < 1e-5, "{}", max_diff(&neutral[..plain.len()], &plain));
    let scaled: Vec<f32> = plain.iter().map(|s| s * 0.5).collect();
    assert!(max_diff(&half[..plain.len()], &scaled) < 1e-4);
    assert!(peak(&half[plain.len()..]) < 1e-6, "the tail is silent");

    // The fader comes after the chain: pan moves the processed sound.
    let mut panned = project(notes.clone(), 2.0, vec![device("utility", &[])]);
    panned.channels[0].pan = 1.0;
    let panned = render_offline(&panned, SR, 512, suhina_device_registry::factory()).unwrap();
    let (l, r): (Vec<f32>, Vec<f32>) = panned.as_chunks::<2>().0.iter().map(|[l, r]| (*l, *r)).unzip();
    assert!(peak(&l) < 1e-6 && peak(&r) > 0.1);
}

/// The sine tones a note track without an instrument plays, through the EQ: its bell at 1 kHz
/// lifts the note it sits on (key 83 is B5, 987.8 Hz, inside the bell), and Scale at 0 % puts
/// it back. The device's own tests cover the response; this checks the chain's wiring of it.
#[test]
fn an_eq_bell_lifts_its_note_in_the_track_chain() {
    let notes = vec![note(0.0, 2.0, 83)];
    let steady = |out: &[f32]| peak(&left(out)[BEAT..2 * BEAT]);
    let plain = steady(
        &render_offline(&project(notes.clone(), 2.0, vec![]), SR, 512, suhina_device_registry::factory()).unwrap(),
    );
    let lifted = steady(
        &render_offline(
            &project(notes.clone(), 2.0, vec![device("eq", &[("a3Gain", 12.0)])]),
            SR,
            512,
            suhina_device_registry::factory(),
        )
        .unwrap(),
    );
    let in_db = 20.0 * f64::from(lifted / plain).log10();
    assert!((in_db - 12.0).abs() < 0.5, "{in_db}");
    let scaled = steady(
        &render_offline(
            &project(notes, 2.0, vec![device("eq", &[("a3Gain", 12.0), ("scale", 0.0)])]),
            SR,
            512,
            suhina_device_registry::factory(),
        )
        .unwrap(),
    );
    assert!(20.0 * f64::from(scaled / plain).log10().abs() < 0.1, "{}", 20.0 * f64::from(scaled / plain).log10());
}

#[test]
fn an_sd_effect_plays_its_stored_parameter_value() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.gain", "Test Gain", suhina_device_sdk::DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 2.0), 1.0));
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("in"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "gain"), suhina_device_sdk::Connection::new("gain", "out")];
    // Out of range values are limited as the parameter takes them: 3 plays as 2.
    for (stored, gain) in [(0.5, 0.5_f32), (3.0, 2.0)] {
        let mut effect = device("sd", &[("gain", stored)]);
        effect.kind = DeviceKind::Sd;
        effect.state = graph.to_sd().ok().map(String::into_bytes).map(Into::into);
        let notes = vec![note(0.0, 1.0, 69)];
        let plain = render_offline(
            &project(notes.clone(), 1.0, vec![device("fm-synth", &[])]),
            SR,
            512,
            suhina_device_registry::factory(),
        )
        .unwrap();
        let processed = render_offline(
            &project(notes, 1.0, vec![device("fm-synth", &[]), effect]),
            SR,
            512,
            suhina_device_registry::factory(),
        )
        .unwrap();
        let expected: Vec<f32> = plain.iter().map(|sample| sample * gain).collect();
        assert!(max_diff(&processed[..plain.len()], &expected) < 1e-5);
    }
}

#[test]
fn an_sd_gain_graph_runs_in_the_offline_device_chain() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.gain", "Test Gain", suhina_device_sdk::DeviceRole::Effect);
    let mut gain = suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 1.0), 1.0);
    gain.control = suhina_device_sdk::ParameterControl::Toggle;
    graph.parameters.push(gain);
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("in"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "gain"), suhina_device_sdk::Connection::new("gain", "out")];
    let mut effect = device("sd", &[]);
    effect.kind = DeviceKind::Sd;
    effect.state = graph.to_sd().ok().map(String::into_bytes).map(Into::into);
    effect.automation = vec![AutomationLane {
        param: "gain".into(),
        points: vec![AutomationPoint::new(0.0, 1.0), AutomationPoint::new(0.5, 0.0)].into(),
        enabled: true,
    }];
    let notes = vec![note(0.0, 1.0, 69)];
    let plain = render_offline(
        &project(notes.clone(), 1.0, vec![device("fm-synth", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let processed = render_offline(
        &project(notes, 1.0, vec![device("fm-synth", &[]), effect]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    assert!(max_diff(&processed[..BEAT], &plain[..BEAT]) < 1e-5);
    assert!(processed[BEAT..].iter().all(|sample| sample.abs() < 1e-6));
}

#[test]
fn an_sd_midi_effect_transposes_notes_before_the_instrument() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.transpose", "Transpose", suhina_device_sdk::DeviceRole::MidiEffect);
    let mut transpose_param = suhina_device_sdk::Parameter::new("semitones", "Semitones", (-12.0, 12.0), 12.0);
    transpose_param.control = suhina_device_sdk::ParameterControl::Integer;
    graph.parameters.push(transpose_param);
    graph.nodes = vec![
        suhina_device_sdk::Node::new("in", suhina_device_sdk::NodeKind::MidiInput),
        suhina_device_sdk::Node::new(
            "up",
            suhina_device_sdk::NodeKind::MidiTransposeParameter { parameter: "semitones".into() },
        ),
        suhina_device_sdk::Node::new("out", suhina_device_sdk::NodeKind::MidiOutput),
    ];
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "up"), suhina_device_sdk::Connection::new("up", "out")];
    let mut transpose = device("sd", &[]);
    transpose.kind = DeviceKind::Sd;
    transpose.state = graph.to_sd().ok().map(String::into_bytes).map(Into::into);
    transpose.automation = vec![AutomationLane {
        param: "semitones".into(),
        points: vec![AutomationPoint::new(0.0, 12.0), AutomationPoint::new(0.5, 0.0)].into(),
        enabled: true,
    }];
    let notes = vec![note(0.0, 0.75, 48), note(0.8, 0.2, 48)];
    let original = render_offline(
        &project(notes.clone(), 1.0, vec![device("fm-synth", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let shifted = render_offline(
        &project(notes, 1.0, vec![transpose, device("fm-synth", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    let expected = render_offline(
        &project(vec![note(0.0, 0.75, 60), note(0.8, 0.2, 48)], 1.0, vec![device("fm-synth", &[])]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    assert!(peak(&shifted) > 1e-3);
    assert!(max_diff(&expected, &shifted) < 1e-6);
    assert!(max_diff(&original, &shifted) > 1e-3);
}

#[test]
fn an_sd_instrument_renders_from_timestamped_note_events() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.gated-tone", "Gated Tone", suhina_device_sdk::DeviceRole::Instrument);
    graph.nodes = vec![
        suhina_device_sdk::Node::new("gate", suhina_device_sdk::NodeKind::MidiGate),
        suhina_device_sdk::Node::new("frequency", suhina_device_sdk::NodeKind::Constant { value: 440.0 }),
        suhina_device_sdk::Node::new(
            "osc",
            suhina_device_sdk::NodeKind::Oscillator { shape: suhina_device_sdk::Waveform::Sine },
        ),
        suhina_device_sdk::Node::new("amp", suhina_device_sdk::NodeKind::Multiply),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections = vec![
        suhina_device_sdk::Connection::ports("frequency", "out", "osc", "frequency"),
        suhina_device_sdk::Connection::ports("gate", "out", "amp", "a"),
        suhina_device_sdk::Connection::ports("osc", "out", "amp", "b"),
        suhina_device_sdk::Connection::new("amp", "out"),
    ];
    let mut instrument = device("sd", &[]);
    instrument.kind = DeviceKind::Sd;
    instrument.state = graph.to_sd().ok().map(String::into_bytes).map(Into::into);
    let audio = render_offline(
        &project(vec![note(0.0, 0.1, 60)], 1.0, vec![instrument]),
        SR,
        512,
        suhina_device_registry::factory(),
    )
    .unwrap();
    assert!(audio.iter().any(|sample| sample.abs() > 0.01));
    assert!(audio.iter().skip(BEAT / 10 * 2).all(|sample| sample.abs() < 1e-6));
}

#[test]
fn unknown_and_disabled_devices_pass_the_sound_through() {
    let notes = vec![note(0.0, 1.0, 60)];
    let plain =
        render_offline(&project(notes.clone(), 1.0, vec![]), SR, 512, suhina_device_registry::factory()).unwrap();
    let mut off = device("utility", &[("gain", -40.0)]);
    off.enabled = false;
    let mut plugin = device("x", &[]);
    plugin.kind = DeviceKind::Clap { id: "com.example.reverb".into() };
    for devices in [vec![device("no-such-device", &[])], vec![off], vec![plugin]] {
        assert_eq!(
            render_offline(&project(notes.clone(), 1.0, devices), SR, 512, suhina_device_registry::factory()).unwrap(),
            plain
        );
    }
}

#[test]
fn an_instrument_plays_the_tracks_notes() {
    let notes = vec![note(0.0, 1.0, 69), note(2.0, 1.0, 81)];
    let out =
        render_offline(&project(notes, 4.0, vec![device("fm-synth", &[])]), SR, 512, suhina_device_registry::factory())
            .unwrap();
    let out = left(&out);
    // Key 69 is 440 Hz, key 81 an octave up; the synth's sine, not the fallback voices.
    assert!((frequency(&out[2_400..BEAT - 2_400]) - 440.0).abs() < 1.0);
    assert!((frequency(&out[BEAT * 2 + 2_400..BEAT * 3 - 2_400]) - 880.0).abs() < 2.0);
    // One operator at full level is -18 dB (an eighth), at the track's unity gain.
    let level = peak(&out[2_400..BEAT - 2_400]);
    assert!((0.11..0.14).contains(&level), "{level}");
    // Released after its beat: silent between the notes and at the end.
    assert!(peak(&out[BEAT + 4_800..BEAT * 2]) < 1e-4);
    assert!(peak(&out[BEAT * 3 + 4_800..]) < 1e-4);
}

#[test]
fn disabled_instruments_and_instrument_groups_stay_silent_until_enabled() {
    let synth = device("fm-synth", &[]);
    let group = Device::group(
        "Instrument group",
        DeviceGroup::with_branches(vec![Branch { devices: vec![synth.clone()], ..Branch::new("Voice") }]),
    );
    for mut instrument in [synth, group, device("sampler", &[])] {
        let sampler = instrument.kind == DeviceKind::Builtin("sampler".into());
        instrument.enabled = false;
        let mut p = project(vec![note(0., 1., 60)], 1., vec![instrument, device("utility", &[])]);
        let silent = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap();
        assert_eq!(peak(&silent), 0., "disabled instruments never become fallback tones");
        p.channels[0].devices[0].enabled = true;
        let enabled = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap();
        if !sampler {
            assert!(peak(&enabled) > 0.01, "enabling the retained synth restores sound");
        }
        assert!(!p.channels[0].mute);
    }
}

#[test]
fn a_chain_sounds_the_same_in_any_block_size() {
    let notes = vec![note(0.0, 0.5, 60), note(0.31, 0.7, 64), note(1.13, 0.2, 67), note(1.5, 1.0, 60)];
    for devices in [
        vec![device("fm-synth", &[("feedback", 5.0)]), device("overdrive", &[])],
        vec![device("auto-pan", &[]), device("utility", &[("width", 0.0)])],
    ] {
        let p = project(notes.clone(), 3.0, devices);
        let reference = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap();
        for size in [1, 64, 333, 4_096] {
            let other = render_offline(&p, SR, size, suhina_device_registry::factory()).unwrap();
            assert!(max_diff(&reference, &other) < 1e-6, "block {size}: {}", max_diff(&reference, &other));
        }
    }
}

#[test]
fn launched_clips_play_on_the_instrument_and_stop() {
    let p = project(vec![note(0.0, 0.5, 69)], 1.0, vec![device("fm-synth", &[])]);
    let commands = [
        (0.0, LaunchCommand::SetQuantization(crate::Quantization::None)),
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
        (2.0, LaunchCommand::StopColumn { column: 0 }),
    ];
    let out = left(
        &render_launches(&p, &crate::AudioPool::new(), SR, &commands, 3.0, suhina_device_registry::factory()).unwrap(),
    );
    // The clip loops every beat (0.5 s): a note in each.
    for beat in 0..4 {
        let from = beat * BEAT + 1_000;
        assert!(peak(&out[from..from + 4_000]) > 0.05, "beat {beat}");
    }
    assert!(peak(&out[SR as usize * 5 / 2..]) < 1e-4, "stopped");
}

#[test]
fn stopping_the_transport_releases_an_instruments_notes() {
    let p = project(vec![note(0.0, 8.0, 60)], 8.0, vec![device("fm-synth", &[])]);
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let before = blocks(&mut renderer, 20, 480);
    assert!(peak(&before[9_600..]) > 0.05);
    renderer.handle(LaunchCommand::Stop);
    let after = blocks(&mut renderer, 100, 480);
    assert!(peak(&after[24_000..]) < 1e-4, "{}", peak(&after[24_000..]));
}

/// A watched device's output lands in its spectrum ring, after the device's own controls, and
/// only the watched device's ring has it (docs/spec/eq.md › The panel › The analyser).
#[test]
fn a_watched_devices_ring_holds_its_output() {
    let loud = project(vec![note(0.0, 8.0, 60)], 8.0, vec![device("utility", &[])]);
    let mut renderer = Renderer::build(
        &loud,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    let spectrum = monitor.spectrum();
    spectrum.watch(0, TrackId(1), 0);
    let out = blocks(&mut renderer, 4, 480);
    assert!(peak(&out) > 0.05, "the tone plays");
    let (samples, valid) = spectrum.samples(TrackId(1), 0).expect("the watched device has output");
    assert!(valid >= 4 * 480, "{valid} frames of a 4-block play");
    let loud_ring = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(loud_ring > 0.01, "the tone's output is in the ring, peak {loud_ring}");
    assert!(
        (loud_ring - peak(&out)).abs() < 0.02,
        "the ring is the device's output, {loud_ring} against {}",
        peak(&out)
    );
    assert!(spectrum.samples(TrackId(1), 1).is_none(), "another device's ring reads nothing");

    // With the utility 12 dB down, the ring is 12 dB down with it: it is what the device
    // made of the sound, not what went in.
    let quiet = project(vec![note(0.0, 8.0, 60)], 8.0, vec![device("utility", &[("gain", -12.0)])]);
    let mut renderer = Renderer::build(
        &quiet,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    monitor.spectrum().watch(0, TrackId(1), 0);
    blocks(&mut renderer, 4, 480);
    let (samples, _) = monitor.spectrum().samples(TrackId(1), 0).expect("the watched device has output");
    let quiet_ring = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((quiet_ring - loud_ring * 0.25).abs() < 0.02, "the ring heard the gain, {quiet_ring} against {loud_ring}");
}

/// While a panel asks for it, a watched device's input lands in its input ring, before the device
/// runs: with the utility 12 dB down the input ring holds the tone at full level and the output
/// ring 12 dB under it; asked no more, the input ring is not appended to (#1745).
#[test]
fn a_watched_devices_input_ring_holds_what_went_in() {
    let quiet = project(vec![note(0.0, 8.0, 60)], 8.0, vec![device("utility", &[("gain", -12.0)])]);
    let mut renderer = Renderer::build(
        &quiet,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    let spectrum = monitor.spectrum();
    spectrum.watch(0, TrackId(1), 0);
    blocks(&mut renderer, 2, 480);
    assert!(spectrum.input_samples(TrackId(1), 0).is_none(), "no input until a panel asks for it");
    spectrum.hear_input(0, true);
    blocks(&mut renderer, 4, 480);
    let ring_peak = |samples: [f32; crate::spectrum::RING]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let (input, valid) = spectrum.input_samples(TrackId(1), 0).expect("the input ring has the device's input");
    assert_eq!(valid, 4 * 480, "every block since the ask");
    let (output, _) = spectrum.samples(TrackId(1), 0).expect("the output ring");
    let (input, output) = (ring_peak(input), ring_peak(output));
    assert!(input > 0.01, "the tone went in, peak {input}");
    assert!((output - input * 0.25).abs() < 0.02, "the output is 12 dB under what went in: {output} against {input}");
    spectrum.hear_input(0, false);
    blocks(&mut renderer, 2, 480);
    let (_, still) = spectrum.input_samples(TrackId(1), 0).expect("the input ring keeps what it has");
    assert_eq!(still, valid, "asked no more, nothing more is appended");
}

/// A watched EQ's live response holds its Spectral band's cut, on the band's placement, for the
/// panel to draw; an EQ nobody watches hands none (#1746).
#[test]
fn a_watched_eqs_live_response_holds_its_spectral_cut() {
    let eq = device(
        "eq",
        &[
            ("a3Mode", 2.0),
            ("a3Frequency", 262.0),
            ("a3Q", 0.5),
            ("a3Range", -12.0),
            ("a3Threshold", -60.0),
            ("a3Detail", 0.9),
        ],
    );
    let tone = project(vec![note(0.0, 8.0, 60)], 8.0, vec![eq]);
    let mut renderer = Renderer::build(
        &tone,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    let spectrum = monitor.spectrum();
    blocks(&mut renderer, 10, 480);
    assert!(spectrum.response(TrackId(1), 0).is_none(), "nobody watches it yet");
    spectrum.watch(0, TrackId(1), 0);
    blocks(&mut renderer, 60, 480);
    let response = spectrum.response(TrackId(1), 0).expect("the watched EQ hands its live response");
    // Each of the EQ's placements holds 256 points (`suhina_device_eq::LIVE_RESPONSE_POINTS`).
    let points = 256;
    let stereo = &response[..points];
    assert!(stereo.iter().any(|g| *g < -3.0), "the tone's cut is in the stereo part");
    assert!(response[points..].iter().all(|g| *g == 0.0), "no other placement");
}

/// In the Low Latency way a band made Spectral on a playing EQ is heard after the swap: the
/// transform it needs has no delay, as no transform has, so the swap tells them apart by how the
/// EQ was built, not by its delay.
#[test]
fn a_band_made_spectral_in_the_low_latency_way_cuts_after_the_swap() {
    let eq = |mode: f64| {
        device(
            "eq",
            &[
                ("spectralWay", 0.0),
                ("a3Mode", mode),
                ("a3Frequency", 262.0),
                ("a3Q", 0.5),
                ("a3Range", -12.0),
                ("a3Threshold", -60.0),
                ("a3Detail", 0.9),
            ],
        )
    };
    let tone = project(vec![note(0.0, 8.0, 60)], 8.0, vec![eq(0.0)]);
    let mut renderer = Renderer::build(
        &tone,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    assert_eq!(renderer.latency(), 0);
    let mut controller = renderer.controller();
    let before = left(&blocks(&mut renderer, 40, 480));
    let before = peak(&before[9_600..]);
    controller.update(&project(vec![note(0.0, 8.0, 60)], 8.0, vec![eq(2.0)])).unwrap();
    let after = left(&blocks(&mut renderer, 100, 480));
    let after = peak(&after[24_000..]);
    assert!(before > 0.05, "the tone sounds: {before}");
    assert!(after < before * 0.7, "the Spectral band cuts it after the swap: {before} then {after}");
}

#[test]
fn a_skipped_device_keeps_the_watch_at_its_project_position() {
    // A disabled utility first: `build` omits it, so the chain's slot 0 is the enabled one
    // at project position 1. The watch is keyed by the position, so the second utility's own
    // output lands in its row and the first's ghost slot does not hand it its input instead
    // (the analyser's line shows the watched device, not its slot's neighbour).
    let muted = {
        let mut skipped = device("utility", &[]);
        skipped.enabled = false;
        skipped
    };
    let eager = project(vec![note(0.0, 8.0, 60)], 8.0, vec![muted, device("utility", &[])]);
    let mut renderer = Renderer::build(
        &eager,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let binding = renderer.controller().meter_monitor_arc();
    let spectrum = binding.spectrum();
    spectrum.watch(1, TrackId(1), 1);
    blocks(&mut renderer, 4, 480);
    let (samples, valid) = spectrum.samples(TrackId(1), 1).expect("the second device's ring holds its output");
    assert!(valid >= 4 * 480, "{valid} frames of a 4-block play");
    let ring = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(ring > 0.01, "the second utility's output is in its ring, peak {ring}");
    assert!(
        spectrum.samples(TrackId(1), 0).is_none(),
        "the slot at position 0 was never run, so its ring reads nothing"
    );
}

#[test]
fn a_stopped_transport_keeps_the_watched_ring_empty() {
    // The chain runs silent blocks while the transport is stopped; a device's output is then
    // silence, and appending it would pull the analyser's held spectrum to silence. The spec
    // asks the opposite: the line holds what it last read (docs/spec/eq.md › The analyser).
    let loud = project(vec![note(0.0, 8.0, 60)], 8.0, vec![device("utility", &[])]);
    let mut stopped = Renderer::build(
        &loud,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let binding = stopped.controller().meter_monitor_arc();
    let spectrum = binding.spectrum();
    spectrum.watch(0, TrackId(1), 0);
    blocks(&mut stopped, 4, 480);
    assert!(spectrum.samples(TrackId(1), 0).is_none(), "the silent blocks left the ring empty");
}

#[test]
fn a_held_note_ends_when_an_edit_takes_it_away_while_playing() {
    // An 8-beat note sounds; at 0.5 s an edit deletes its clip, deletes the note, or shortens it
    // to 1.5 beats (0.75 s): the instrument lets it go then, not at its old end (#916).
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![device("fm-synth", &[])]);
    let mut no_clip = p.clone();
    no_clip.arrangement.lanes[0].clips.clear();
    let mut no_note = p.clone();
    let mut shorter = p.clone();
    for (project, notes) in [(&mut no_note, vec![]), (&mut shorter, vec![note(0.0, 1.5, 69)])] {
        project.contents[0].lanes =
            vec![suhina_model::ContentLane { target: None, data: suhina_model::LaneData::Notes(notes.into()) }].into();
    }
    for (name, edited, silent_from) in
        [("clip deleted", &no_clip, 24_000), ("note deleted", &no_note, 24_000), ("note shortened", &shorter, 36_000)]
    {
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut out = blocks(&mut renderer, 50, 480);
        assert!(peak(&left(&out)[9_600..]) > 0.05, "{name}: sounding");
        controller.update(edited).unwrap();
        out.extend(blocks(&mut renderer, 150, 480));
        let out = left(&out);
        // The synth's release, then silence.
        let after = silent_from + 9_600;
        assert!(peak(&out[after..]) < 1e-4, "{name}: {}", peak(&out[after..]));
        if silent_from > 24_000 {
            assert!(peak(&out[24_000..silent_from]) > 0.05, "{name}: plays on until its new end");
        }
    }
}

#[test]
fn an_edit_keeps_a_chain_playing_and_takes_its_new_values() {
    let p = project(vec![note(0.0, 8.0, 69)], 8.0, vec![device("fm-synth", &[]), device("utility", &[])]);
    let mut edited = p.clone();
    edited.channels[0].devices[1].params = vec![DeviceParam::new("gain", -6.0206)];
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480);
    controller.update(&edited).unwrap();
    out.extend(blocks(&mut renderer, 100, 480));
    let mut untouched = Renderer::build(
        &p,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut untouched, 150, 480);
    // The note carries on through the swap (no new attack): after the utility's 20 ms ramp the
    // output is the untouched render at half the level.
    // No stretched clips: the new graph takes the next block.
    let at = 50 * 480;
    assert_eq!(max_diff(&out[..at * 2], &reference[..at * 2]), 0.0);
    let settled = (at + 2_400) * 2;
    let half: Vec<f32> = reference[settled..].iter().map(|s| s * 0.5).collect();
    assert!(max_diff(&out[settled..], &half) < 1e-4, "{}", max_diff(&out[settled..], &half));
}

#[test]
fn hostile_notes_and_devices_do_not_break_a_render() {
    let mut notes: Vec<Note> = (0..200).map(|i| note(f64::from(i) * 0.001, 0.5, (i % 128) as u8)).collect();
    notes.push(Note { release_velocity: 0.0, channel: 9, ..Note::new(0.1, f64::NAN, 200, f32::NAN) });
    notes.push(Note { release_velocity: 0.0, ..Note::new(0.2, -1.0, 60, -3.0) });
    let devices = vec![
        device("fm-synth", &[("algorithm", 1e9), ("op1.level", f64::NAN), ("volume", f64::INFINITY)]),
        device("overdrive", &[("drive", -5.0)]),
        device("fm-synth", &[]),
    ];
    let out = render_offline(&project(notes, 1.0, devices), SR, 300, suhina_device_registry::factory()).unwrap();
    assert!(out.iter().all(|s| s.is_finite() && s.abs() < 100.0));
}

/// A project with one empty track, for tests that only need its channel.
pub(crate) fn empty_project() -> Project {
    project(Vec::new(), 1.0, Vec::new())
}

#[path = "../../device-sdk/tests/common/mod.rs"]
mod sdk_examples;

fn sdk_device(name: &str) -> Device {
    let graph = sdk_examples::build(name).unwrap();
    let mut stored = device("sd", &[]);
    stored.kind = DeviceKind::Sd;
    stored.state = Some(graph.to_sd().unwrap().into_bytes().into());
    stored
}

#[test]
fn sdk_effects_run_in_the_engine_independently_of_host_blocks() {
    for name in ["stereo-utility", "lfo-pan", "filter", "distortion", "delay", "compressor"] {
        let p = project(vec![note(0.01, 0.2, 69)], 0.5, vec![device("fm-synth", &[]), sdk_device(name)]);
        let reference = render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap();
        let odd = render_offline(&p, SR, 31, suhina_device_registry::factory()).unwrap();
        assert!(max_diff(&reference, &odd) < 1e-5, "{name}");
        assert!(reference.iter().all(|v| v.is_finite()));
        assert!(peak(&reference) > 1e-4, "{name} is silent");
    }
}

#[test]
fn sdk_delay_tail_and_oscillator_phase_carry_through_graph_swaps() {
    for name in ["lfo-pan", "delay"] {
        let p = project(vec![note(0.0, 0.4, 69)], 2.0, vec![device("fm-synth", &[]), sdk_device(name)]);
        let mut edited = p.clone();
        edited.tracks[0].name = "Renamed".into();
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut out = blocks(&mut renderer, 40, 480);
        controller.update(&edited).unwrap();
        out.extend(blocks(&mut renderer, 80, 480));
        let mut untouched = Renderer::build(
            &p,
            RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let reference = blocks(&mut untouched, 120, 480);
        assert!(max_diff(&out, &reference) < 1e-5, "{name}: {}", max_diff(&out, &reference));
    }
}

/// A device inserted before a delay: the synth and the delay keep running by their ids
/// (#763 › 1), so the echoes and the note carry on as if nothing changed, the new utility at
/// unity passing them through. Without ids the whole chain starts again.
#[test]
fn running_devices_survive_an_insert_before_them_by_their_ids() {
    let render = |ids: bool| {
        let mut p = project(vec![note(0.0, 0.25, 69)], 4.0, vec![device("fm-synth", &[]), device("delay", &[])]);
        if ids {
            p.assign_ids().unwrap();
        }
        let mut edited = p.clone();
        edited.channels[0].devices.insert(1, device("utility", &[]));
        if ids {
            edited.assign_ids().unwrap();
        }
        let inputs = || RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory());
        let mut renderer = Renderer::build(&p, inputs(), SR, RenderOptions::PLAYING).unwrap();
        let mut controller = renderer.controller();
        // The edit lands while the delay still echoes the note.
        let mut out = blocks(&mut renderer, 60, 480);
        controller.update(&edited).unwrap();
        out.extend(blocks(&mut renderer, 60, 480));
        let mut untouched = Renderer::build(&p, inputs(), SR, RenderOptions::PLAYING).unwrap();
        let reference = blocks(&mut untouched, 120, 480);
        max_diff(&out, &reference)
    };
    let kept = render(true);
    assert!(kept < 1e-4, "{kept}");
    let restarted = render(false);
    assert!(restarted > 1e-3, "without ids the delay starts empty: {restarted}");
}

/// Two devices of the same kind trading places: each keeps its running state by its id, not by
/// its place. The echoing delay moves behind a dry one, so the track sounds as if nothing moved;
/// kept by place, the echoes would stay in the first delay, now dry, and stop.
#[test]
fn identical_devices_that_trade_places_keep_their_own_running_state() {
    let echoing = device("delay", &[("feedback", 0.9), ("mix", 0.5)]);
    let dry = device("delay", &[("mix", 0.0)]);
    let mut p = project(vec![note(0.0, 0.25, 69)], 4.0, vec![device("fm-synth", &[]), echoing, dry]);
    p.assign_ids().unwrap();
    let mut edited = p.clone();
    edited.channels[0].devices.swap(1, 2);
    let inputs = || RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory());
    let mut renderer = Renderer::build(&p, inputs(), SR, RenderOptions::PLAYING).unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 60, 480);
    controller.update(&edited).unwrap();
    out.extend(blocks(&mut renderer, 60, 480));
    let mut untouched = Renderer::build(&p, inputs(), SR, RenderOptions::PLAYING).unwrap();
    let reference = blocks(&mut untouched, 120, 480);
    let diff = max_diff(&out, &reference);
    assert!(diff < 1e-4, "{diff}");
}

/// The same inside a device group: a group whose devices traded places starts again as a whole,
/// as one whose devices changed does, instead of keeping each running device by its place under
/// the other's settings. It sounds as a new group with the same devices would.
#[test]
fn a_group_whose_identical_devices_trade_places_starts_again() {
    let echoing = device("delay", &[("feedback", 0.9), ("mix", 0.5)]);
    let short = device("delay", &[("feedback", 0.0), ("mix", 0.5)]);
    let group = DeviceGroup::with_branches(vec![Branch { devices: vec![echoing, short], ..Branch::new("") }]);
    let mut p = project(vec![note(0.0, 0.25, 69)], 4.0, vec![device("fm-synth", &[]), Device::group("G", group)]);
    p.assign_ids().unwrap();
    let mut swapped = p.clone();
    if let Some(g) = swapped.channels[0].devices[1].as_group_mut() {
        g.branches[0].devices.swap(0, 1);
    }
    // The same group under an id the running one does not have: built new.
    let mut fresh = swapped.clone();
    fresh.channels[0].devices[1].id = DeviceId::NONE;
    fresh.assign_ids().unwrap();
    assert_ne!(fresh.channels[0].devices[1].id, p.channels[0].devices[1].id);
    let render = |edited: &Project| {
        let inputs = || RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory());
        let mut renderer = Renderer::build(&p, inputs(), SR, RenderOptions::PLAYING).unwrap();
        let mut controller = renderer.controller();
        let mut out = blocks(&mut renderer, 60, 480);
        controller.update(edited).unwrap();
        out.extend(blocks(&mut renderer, 60, 480));
        out
    };
    let diff = max_diff(&render(&swapped), &render(&fresh));
    assert!(diff < 1e-6, "{diff}");
}

/// #911: with the loop on over bars 3 to 10 and playback starting before a MIDI clip at bar 5,
/// the clip's first note sounds on its beat, not later.
#[test]
fn a_midi_clip_sounds_on_its_beat_after_play_with_the_loop_on() {
    let mut p = project(vec![note(0.0, 1.0, 60)], 4.0, vec![device("fm-synth", &[])]);
    if let Some(clip) = p.arrangement.lanes.get_mut(0).and_then(|l| l.clips.get_mut(0)) {
        clip.start = 16.0;
    }
    p.transport.loop_range = Some(LoopRange { start: 8.0, end: 36.0 });
    p.transport.loop_enabled = true;
    let mut renderer = Renderer::stopped(&p, &crate::AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(crate::LaunchCommand::SetPosition { beat: 4.0 }).unwrap();
    blocks(&mut renderer, 2, 256);
    controller.send(crate::LaunchCommand::Play).unwrap();
    let out = blocks(&mut renderer, (14 * BEAT) / 256, 256);
    let first = out.iter().position(|s| s.abs() > 1e-4).map(|i| i / 2).expect("the note sounds");
    // Twelve beats from the start at beat 4 to the clip at beat 16, give or take a block.
    let expected = 12 * BEAT;
    assert!(first + 256 >= expected && first <= expected + 512, "first sound at frame {first}, expected {expected}");
}

#[test]
fn a_missing_instrument_takes_the_notes_and_plays_nothing() {
    let render = |devices: Vec<Device>| {
        let p = project(vec![note(0., 1., 60)], 1., devices);
        peak(&render_offline(&p, SR, 512, suhina_device_registry::factory()).unwrap())
    };
    // The control: a track with no instrument plays its notes with the default voice.
    assert!(render(vec![]) > 0.01);
    // A hosted instrument whose plug-in is not installed, kept as an instrument.
    let mut hosted = Device::new("Synth", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    hosted.mark_external_instrument();
    assert_eq!(render(vec![hosted.clone(), device("utility", &[])]), 0.0);
    // A Faust instrument the host cannot compile takes the notes silently too, after its MIDI effects.
    let faust_instrument =
        Device { instrument: true, ..Device::new("Synth", DeviceKind::Faust { path: "/none/synth.dsp".into() }) };
    assert_eq!(render(vec![device("pitch", &[]), faust_instrument]), 0.0);
    // The same device without the mark is an unknown device, not an instrument: the notes sound.
    let unmarked = Device::new("Synth", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    assert!(render(vec![unmarked]) > 0.01);
    // An imported instrument this Suhina cannot run, kept as a silent placeholder.
    let mut foreign = Device::new("Synth", DeviceKind::Foreign { format: "flp".into(), id: "Synth".into() });
    foreign.mark_missing_instrument();
    assert_eq!(render(vec![foreign]), 0.0);
}

/// Track 1 plays a quiet note through `devices`; track 2, muted, plays a loud one at the same
/// time, so only track 1 is heard and track 2 can only reach it as a key.
fn keyed_pair(devices: Vec<Device>) -> Project {
    let mut p = project(vec![Note::new(0.0, 2.0, 69, 0.05)], 2.0, devices);
    p.tracks.push(Track {
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(2)),
        ..Track::new(TrackId(2), "Kick")
    });
    p.channels.push(Channel { mute: true, ..Channel::new(ChannelId(2), "Kick") });
    p.contents.push(ClipContent {
        linked: false,
        id: ContentId(2),
        name: "k".into(),
        length: 2.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![Note::new(0.0, 2.0, 45, 1.0)].into()) }]
            .into(),
        extensions: Extensions::default(),
        scale: None,
    });
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: "k".into(),
        track: Some(TrackId(2)),
        clips: vec![Clip::new(ContentId(2), 0.0, 2.0)],
    });
    p
}

#[test]
fn a_compressor_keyed_by_a_muted_track_ducks_and_its_render_does_not_depend_on_block_size() {
    let compressor = || device("compressor", &[("threshold", -30.0), ("ratio", 20.0), ("knee", 0.0), ("attack", 0.1)]);
    let render = |p: &Project, block: usize| render_offline(p, SR, block, suhina_device_registry::factory()).unwrap();
    // Without a key the quiet note is under the threshold and passes as it is.
    let plain = render(&keyed_pair(vec![compressor()]), 512);
    let mut keyed = keyed_pair(vec![compressor()]);
    keyed.channels[0].devices[0].inputs = vec![DeviceInput::key(ChannelId(2), TapPoint::PostFx)];
    assert_eq!(keyed.validate(), Ok(()));
    let ducked = render(&keyed, 512);
    // A muted source still keys at Post FX: the loud note ducks the quiet one.
    // The middle of the notes, past the attack: frames 0.4 s to 0.8 s (they last 1 s at 120 bpm).
    let tail = |out: &[f32]| peak(out.get(SR as usize * 4 / 5..SR as usize * 8 / 5).unwrap_or_default());
    assert!(tail(&plain) > 0.0);
    assert!(tail(&ducked) < tail(&plain) * 0.5, "ducked {} vs plain {}", tail(&ducked), tail(&plain));
    // The same render at other block sizes, sample for sample.
    for block in [1usize, 333, 4096] {
        let other = render(&keyed, block);
        assert_eq!(other.len(), ducked.len());
        let worst = other.iter().zip(&ducked).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "block {block}: {worst}");
    }
    // At Post Fader the muted source is silence: nothing is ducked.
    keyed.channels[0].devices[0].inputs = vec![DeviceInput::key(ChannelId(2), TapPoint::PostFader)];
    let after_fader = render(&keyed, 512);
    assert!((tail(&after_fader) - tail(&plain)).abs() < 1e-5);
    // A switched-off key source device makes no difference to a silent key either way; a key
    // from a track with no notes reduces nothing.
    let mut empty = keyed_pair(vec![compressor()]);
    empty.arrangement.lanes[1].clips.clear();
    empty.channels[0].devices[0].inputs = vec![DeviceInput::key(ChannelId(2), TapPoint::PostFx)];
    assert!((tail(&render(&empty, 512)) - tail(&plain)).abs() < 1e-5);
}

#[test]
fn modal_profile_identity_changes_without_losing_sample_identity() {
    use suhina_dsp::modal::profile::{ModalProfile, ProfileMode};
    let mut stored = device("instrument", &[("model_revision", 2.0)]);
    stored.set_sample_file("sample.wav");
    let audio = crate::AudioPool::default();
    let factory = suhina_device_registry::factory();
    let identity = |stored: &Device| crate::chain::device_identity("instrument", stored, &audio, &*factory, None);
    let before = identity(&stored);
    let make =
        |hz| ModalProfile::new(60, hz, &[ProfileMode { ratio: 1.0, magnitude: 1.0, decay_seconds: 1.0 }]).unwrap();
    stored.set_instrument_modal_profile(&make(263.1).encode()).unwrap();
    let first = identity(&stored);
    assert_ne!(before, first);
    assert_eq!(first, identity(&stored.clone()));
    stored.set_instrument_modal_profile(&make(337.0).encode()).unwrap();
    assert_ne!(first, identity(&stored));
    let second = identity(&stored);
    stored.set_sample_file("different.wav");
    assert_ne!(second, identity(&stored));
}

/// A key switched off (`DeviceInput::enabled`) is not read: the compressor hears its own input, as
/// without a key, and switched back on it ducks again.
#[test]
fn a_key_switched_off_is_not_read() {
    let compressor = || device("compressor", &[("threshold", -30.0), ("ratio", 20.0), ("knee", 0.0), ("attack", 0.1)]);
    let render = |p: &Project| render_offline(p, SR, 512, suhina_device_registry::factory()).unwrap();
    let tail = |out: &[f32]| peak(out.get(SR as usize * 4 / 5..SR as usize * 8 / 5).unwrap_or_default());
    let plain = render(&keyed_pair(vec![compressor()]));
    let mut off = keyed_pair(vec![compressor()]);
    off.channels[0].devices[0].inputs =
        vec![DeviceInput { enabled: false, ..DeviceInput::key(ChannelId(2), TapPoint::PostFx) }];
    assert!((tail(&render(&off)) - tail(&plain)).abs() < 1e-5, "switched off, nothing is ducked");
    off.channels[0].devices[0].inputs[0].enabled = true;
    assert!(tail(&render(&off)) < tail(&plain) * 0.5, "switched on, it ducks");
}

/// A watched device inside a group lands in its spectrum ring as one on the top level does,
/// watched by its path's key ([`crate::spectrum::device_key`]): the utility in the group's branch
/// 12 dB down, its ring holds the tone 12 dB under the group's input (docs/spec/eq.md › The
/// analyser).
#[test]
fn a_watched_device_inside_a_group_holds_its_output() {
    let inner = device("utility", &[("gain", -12.0)]);
    let group =
        Device::group("Group", DeviceGroup::with_branches(vec![Branch { devices: vec![inner], ..Branch::new("") }]));
    let grouped = project(vec![note(0.0, 8.0, 60)], 8.0, vec![group]);
    let mut renderer = Renderer::build(
        &grouped,
        RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.controller().meter_monitor_arc();
    let spectrum = monitor.spectrum();
    let key = crate::spectrum::device_key(&[0, 0, 0]);
    assert!(key >= 1 << 31, "a grouped device's key is apart from the top level's indices: {key}");
    spectrum.watch(key % crate::spectrum::ROWS, TrackId(1), key);
    spectrum.hear_input(key % crate::spectrum::ROWS, true);
    blocks(&mut renderer, 4, 480);
    let (samples, valid) = spectrum.samples(TrackId(1), key).expect("the grouped device has output");
    assert!(valid >= 4 * 480, "{valid} frames of a 4-block play");
    let output = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let (input, _) = spectrum.input_samples(TrackId(1), key).expect("and its input");
    let input = input.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(input > 0.01, "the tone reaches the grouped device, peak {input}");
    assert!((output - input * 0.25).abs() < 0.02, "the ring heard the grouped device's gain, {output} against {input}");
    assert_ne!(crate::spectrum::device_key(&[0, 0, 0]), crate::spectrum::device_key(&[0, 1, 0]), "another branch");
    assert_ne!(crate::spectrum::device_key(&[0, 0, 0]), crate::spectrum::device_key(&[1, 0, 0]), "another group");
}

#[test]
fn a_device_or_group_turned_off_and_on_while_playing_plays_again() {
    // Notes every quarter beat for 16 beats, so the instrument has fresh notes after each edit.
    let notes: Vec<Note> = (0..64).map(|i| note(f64::from(i) * 0.25, 0.2, 60)).collect();
    let synth = device("fm-synth", &[]);
    let group = |inner: Vec<Device>| {
        Device::group("Group", DeviceGroup::with_branches(vec![Branch { devices: inner, ..Branch::new("B") }]))
    };
    type Edit = fn(&mut Project, bool);
    let first: Edit = |p, on| p.channels[0].devices[0].enabled = on;
    let inner: Edit = |p, on| {
        if let DeviceKind::Group(g) = &mut p.channels[0].devices[0].kind {
            g.branches[0].devices[0].enabled = on;
        }
    };
    let second: Edit = |p, on| p.channels[0].devices[1].enabled = on;
    for (name, devices, edit) in [
        ("synth", vec![synth.clone()], first),
        ("group of the synth", vec![group(vec![synth.clone()])], first),
        ("synth in its group", vec![group(vec![synth.clone()])], inner),
        ("effect", vec![synth.clone(), device("utility", &[])], second),
        ("group of an effect", vec![synth.clone(), group(vec![device("utility", &[])])], second),
    ] {
        let p = project(notes.clone(), 16.0, devices);
        let mut renderer = Renderer::build(
            &p,
            RenderInputs::from_audio(&crate::AudioPool::new(), suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let before = peak(&left(&blocks(&mut renderer, 50, 480)));
        assert!(before > 0.05, "{name}: plays first: {before}");
        let mut off = p.clone();
        edit(&mut off, false);
        controller.update(&off).unwrap();
        blocks(&mut renderer, 50, 480);
        controller.update(&p).unwrap();
        let after = left(&blocks(&mut renderer, 100, 480));
        let after = peak(&after[24_000..]);
        assert!(after > before * 0.5, "{name}: plays again after off and on: {before} then {after}");
    }
}
