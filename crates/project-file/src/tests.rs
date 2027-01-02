// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Round trips of every part of the model, and files that are not projects or do not hold
//! together.

use super::*;
use suhina_model::automation::Curve;

/// A project with every kind of thing the model holds: a group, an audio and a note track, a
/// return, sends, built-in and plug-in devices with state, shared and audio contents, loops,
/// fades, a follow action, scenes with a tempo, stop buttons and extensions.
fn everything() -> Project {
    let ext =
        |key: &str| Extensions(vec![Extension { format: "als".into(), key: key.into(), data: vec![0, 1, 2, 255] }]);
    let clip = |content: u32, start: f64| Clip {
        offset: 0.5,
        loop_range: Some(LoopRange { start: 0.0, end: 2.0 }),
        fade_in: 0.25,
        fade_out: 1.0,
        fade_in_curve: FadeCurve { shape: FadeShape::SCurve, curve: -0.5 },
        fade_out_curve: FadeCurve { shape: FadeShape::EqualPower, curve: 0.75 },
        launch: LaunchSettings { mode: LaunchMode::Gate, legato: true, quantization: LaunchQuantization::Triplet(8) },
        ..Clip::new(ContentId(content), start, 4.0)
    };
    let follow = FollowAction {
        enabled: true,
        time: 6.0,
        linked: false,
        action_a: FollowKind::Jump(1),
        action_b: FollowKind::Other,
        chance_a: 30,
        chance_b: 70,
    };
    let channel = |id: u32, role: ChannelRole, output: Option<u32>| Channel {
        role,
        volume: 0.5,
        pan: -0.25,
        mute: id == 2,
        cue: id == 2,
        output: output.map(ChannelId),
        ..Channel::new(ChannelId(id), format!("Channel {id}"))
    };
    let mut keys = channel(2, ChannelRole::Regular, Some(4));
    keys.sends.push(Send { target: ChannelId(3), level: 0.7, pre_fader: true });
    keys.automation = vec![
        AutomationLane {
            param: "volume".into(),
            points: vec![
                AutomationPoint { beat: 0.0, value: 0.0, curve: Curve::bend(0.5) },
                AutomationPoint::new(8.0, 1.25),
            ]
            .into(),
            enabled: true,
        },
        AutomationLane { param: "mute".into(), points: vec![AutomationPoint::new(2.0, 1.0)].into(), enabled: false },
    ];
    keys.devices = vec![
        Device {
            params: vec![DeviceParam::new("volume", -6.0)],
            automation: vec![AutomationLane {
                param: "volume".into(),
                points: vec![
                    AutomationPoint { beat: 1.0, value: -12.0, curve: Curve::bend(-0.75) },
                    AutomationPoint::new(3.5, 0.0),
                ]
                .into(),
                enabled: false,
            }],
            ..Device::new("FM", DeviceKind::Builtin("fm-synth".into()))
        },
        Device {
            enabled: false,
            state: Some(vec![9, 8, 7, 0, 255].into()),
            extensions: ext("Vst3ControllerState"),
            ..Device::new("Verb", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() })
        },
        Device {
            state: Some(br#"{"format":"suhina-device","version":1}"#.to_vec().into()),
            params: vec![DeviceParam::new("gain", 0.5)],
            automation: vec![AutomationLane {
                param: "gain".into(),
                points: vec![AutomationPoint::new(0.0, 0.5), AutomationPoint::new(4.0, 1.0)].into(),
                enabled: true,
            }],
            ..Device::new("Community Gain", DeviceKind::Sd)
        },
        Device { ..Device::new("Faust Gain", DeviceKind::Faust { path: "/home/me/faust/gain.dsp".into() }) },
        Device {
            state: Some(Vec::new().into()),
            ..Device::new("Old", DeviceKind::Vst2 { id: 1_234_567, inputs: None })
        },
        Device {
            state: Some(vec![1, 2, 3].into()),
            ..Device::new("Lower", DeviceKind::Au { id: "aufx/lpas/appl".into() })
        },
        Device {
            state: Some(vec![4, 5, 6].into()),
            ..Device::new("Upper", DeviceKind::Au3 { id: "au3:aufx/lpas/appl".into() })
        },
        Device {
            state: Some(b"/home/me/Suhina/NAM models/edge.nam".to_vec().into()),
            params: vec![DeviceParam::new("inputGain", -3.5), DeviceParam::new("eqMidFreq", 800.0)],
            ..Device::new("Amp", DeviceKind::Builtin("nam-amp-modeler".into()))
        },
        Device {
            state: Some(b"/home/me/Suhina/IRs/marshall.wav".to_vec().into()),
            params: vec![DeviceParam::new("volume", -1.9)],
            ..Device::new("Cab", DeviceKind::Builtin("nam-cab-loader".into()))
        },
        Device {
            params: vec![DeviceParam::new("3", 0.25)],
            automation: vec![AutomationLane {
                param: "3".into(),
                points: vec![
                    // Two control points outside the mirrored family: from version 4.
                    AutomationPoint { beat: 0.0, value: 0.0, curve: Curve { x1: 0.1, y1: 0.7, x2: 0.825, y2: 0.525 } },
                    AutomationPoint::new(4.0, 1.0),
                    // A split's half, outside the unit square (version 4 too); the last point's
                    // curve plays nothing but is kept.
                    AutomationPoint {
                        beat: 4.0,
                        value: 0.5,
                        curve: Curve { x1: 1.195_800_350_656_066_6, y1: 0.0, x2: 0.5, y2: -0.293_128_413_857_272_2 },
                    },
                ]
                .into(),
                enabled: true,
            }],
            ..Device::new("Clap", DeviceKind::Clap { id: "com.example.clap".into() })
        },
        Device {
            extensions: ext("GlueCompressor"),
            ..Device::new("Glue", DeviceKind::Foreign { format: "als".into(), id: "GlueCompressor".into() })
        },
    ];
    let track = |id: u32, notes: bool, channel: Option<u32>, parent: Option<u32>| Track {
        color: Some(Rgb(0xD0, 0x8F, 0x6E)),
        content: ContentKinds { notes, audio: !notes },
        channel: channel.map(ChannelId),
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), format!("Track {id}"))
    };
    let mut project = Project {
        crossfader: Crossfader(0.25),
        transport: Transport {
            tempo_bpm: 128.5,
            time_signature: TimeSignature { numerator: 7, denominator: 8 },
            loop_range: Some(LoopRange { start: 4.0, end: 12.5 }),
            loop_enabled: true,
            tempo_changes: vec![
                TempoPoint { beat: 14.0, bpm: 90.0, ramp: false },
                TempoPoint { beat: 30.5, bpm: 140.25, ramp: true },
            ]
            .into(),
            time_signature_changes: vec![TimeSignatureChange {
                bar: 4,
                time_signature: TimeSignature { numerator: 3, denominator: 4 },
            }],
            swing: 0.25,
        },
        tracks: vec![
            Track {
                color: None,
                midi_output: MidiOutput { target: MidiTarget::Track(TrackId(2)), channel: None },
                audio_input: AudioInput { channels: InputChannels::Mono(3), monitor: Monitor::Off },
                ..track(1, false, Some(4), None)
            },
            Track {
                midi_input: MidiInput {
                    port: MidiPort::Named("Keys: Port 1, \"A\"".into()),
                    channel: Some(16),
                    ..Default::default()
                },
                midi_output: MidiOutput { target: MidiTarget::Port("Synth MIDI 1".into()), channel: Some(10) },
                ..track(2, true, Some(2), Some(1))
            },
            Track {
                midi_input: MidiInput { port: MidiPort::Nothing, channel: None, ..Default::default() },
                midi_output: Default::default(),
                audio_input: AudioInput { channels: InputChannels::Stereo(255), monitor: Monitor::In },
                ..track(3, false, Some(5), Some(1))
            },
            Track { extensions: ext("ReturnTrack"), ..track(4, false, Some(3), None) },
        ],
        channels: vec![
            channel(1, ChannelRole::Master, None),
            keys,
            channel(3, ChannelRole::Effect, None),
            channel(4, ChannelRole::Submix, None),
            channel(5, ChannelRole::Regular, Some(4)),
        ],
        contents: vec![
            ClipContent {
                linked: false,
                id: ContentId(1),
                name: "Chords".into(),
                length: 8.0,
                lanes: vec![ContentLane {
                    target: None,
                    data: LaneData::Notes(
                        vec![
                            Note::new(0.0, 1.0, 60, 0.75),
                            Note { release_velocity: 0.0, channel: 15, ..Note::new(1.5, 0.25, 127, 1.0) },
                        ]
                        .into(),
                    ),
                }]
                .into(),
                extensions: ext("MidiClip"),
                scale: None,
            },
            ClipContent {
                linked: false,
                id: ContentId(2),
                name: "Loop".into(),
                length: 16.0,
                lanes: vec![ContentLane {
                    target: Some(TrackId(3)),
                    data: LaneData::Audio(AudioRegion {
                        absolute_file: Some("C:/Music/Samples/loop.wav".into()),
                        sample_rate: Some(44_100),
                        channels: Some(2),
                        duration_seconds: Some(7.5),
                        stream: Some(3),
                        ..AudioRegion::new("Samples/loop.wav")
                    }),
                }]
                .into(),
                extensions: Extensions::default(),
                scale: None,
            },
        ],
        arrangement: Arrangement {
            lanes: vec![
                ArrangementLane {
                    id: Default::default(),
                    name: "Keys".into(),
                    track: Some(TrackId(2)),
                    clips: vec![clip(1, 0.0), clip(1, 8.0)],
                },
                ArrangementLane {
                    id: Default::default(),
                    name: "Free".into(),
                    track: None,
                    clips: vec![Clip {
                        enabled: false,
                        loop_range: None,
                        audio: ClipAudio {
                            ara_stages: Vec::new(),
                            warped: true,
                            stretch: StretchMode::HighQuality,
                            warp_markers: vec![
                                WarpMarker { time: 0.0, audio_time: 0.0 },
                                WarpMarker { time: 16.0, audio_time: 7.5 },
                            ],
                            gain: 0.8,
                            transpose: -1.5,
                            gain_envelope: vec![
                                GainPoint { curve: Curve::bend(0.5), ..GainPoint::new(0.0, 0.0) },
                                GainPoint::new(4.0, -12.5),
                                GainPoint::new(4.0, 3.0),
                            ],
                            tempo_source: Some(TempoSource::Name),
                            warp: WarpSettings {
                                slice: SliceAt::Sixteenth,
                                tail: SliceTail::BackAndForth,
                                envelope: 40.0,
                                grain: 120.0,
                                scatter: 60.0,
                                formants: 70.0,
                            },
                        },
                        ..clip(2, 4.0)
                    }],
                },
            ],
            markers: vec![Marker::new(0.0, "Intro"), Marker::new(16.0, "Verse"), Marker::new(16.0, "")].into(),
            takes: Vec::new(),
        },
        modulations: Vec::new(),
        controller_mappings: vec![
            ControllerMapping {
                source: MappingSource::key("Q").unwrap(),
                target: MappingTarget::Slot { track: TrackId(2), scene: 1 },
            },
            ControllerMapping {
                source: MappingSource::note(10, 36).unwrap(),
                target: MappingTarget::Scene { scene: 0 },
            },
            // Its track is gone: kept, unused.
            ControllerMapping {
                source: MappingSource::key("Space").unwrap(),
                target: MappingTarget::Stop { track: TrackId(99) },
            },
        ],
        launcher: Launcher {
            scenes: vec![
                Scene {
                    id: Default::default(),
                    name: "Intro".into(),
                    tempo_bpm: Some(100.0),
                    time_signature: Some(TimeSignature { numerator: 7, denominator: 8 }),
                },
                Scene::default(),
            ],
            columns: vec![LauncherColumn {
                track: TrackId(2),
                slots: vec![
                    Slot { clip: Some(Clip { follow_action: follow, ..clip(1, 0.0) }), has_stop: true },
                    Slot { clip: None, has_stop: false },
                ],
            }],
        },
        extensions: ext("LiveSet"),
        default_scale: None,
        lane_layouts: vec![LaneLayout {
            channel: ChannelId(1),
            lanes: vec![LaneRef::mixer("pan"), LaneRef { device: Some(DeviceId(5)), param: "7".into() }],
            groups: vec![LaneGroup {
                name: "Synth".into(),
                lanes: vec![LaneRef { device: Some(DeviceId(5)), param: "7".into() }],
                folded: true,
                device: Some(DeviceId(5)),
            }],
        }],
        panel_pages: vec![suhina_model::PanelPage { device: DeviceId(5), page: 3 }],
        collapsed_devices: Vec::new(),
        next_id: 0,
    };
    // Every lane, clip and scene gets an id, as a project in the app has.
    project.assign_ids().unwrap();
    project
}

#[test]
fn every_part_of_a_project_survives_a_round_trip() {
    let project = everything();
    assert_eq!(project.validate(), Ok(()));
    assert_eq!(from_json(&to_json(&project)), Ok(project));
}

#[test]
fn modulation_mappings_round_trip_and_bad_ones_are_refused() {
    let mut project = everything();
    project.channels[1].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.assign_ids().unwrap();
    let channel = &project.channels[1];
    let source = channel.devices.iter().find(|d| d.name == "LFO").unwrap().id;
    let target = channel.devices[0].id;
    project.modulations.push(suhina_model::ModulationMapping {
        source,
        target,
        slot: 2,
        param: "volume".into(),
        min: 0.25,
        max: 0.75,
        bipolar: true,
    });
    assert_eq!(from_json(&to_json(&project)), Ok(project.clone()));
    let text = to_json(&project);
    assert!(!text.contains("\"bipolar\""), "the default bipolar rule is omitted");
    project.modulations[0].bipolar = false;
    let text = to_json(&project);
    assert!(text.contains("\"bipolar\": false"), "unipolar is written explicitly");
    assert_eq!(from_json(&text), Ok(project.clone()));
    // A file without the mode reads as bipolar; a non-boolean mode is refused.
    let mut plain: Value = serde_json::from_str(&text).unwrap();
    plain["project"]["modulations"][0].as_object_mut().unwrap().remove("bipolar");
    let mut bipolar = project.clone();
    bipolar.modulations[0].bipolar = true;
    assert_eq!(from_json(&plain.to_string()), Ok(bipolar));
    let mut bad_mode: Value = serde_json::from_str(&to_json(&project)).unwrap();
    bad_mode["project"]["modulations"][0]["bipolar"] = json!("most");
    assert!(from_json(&bad_mode.to_string()).unwrap_err().to_string().contains("bipolar"));

    let mut bad: Value = serde_json::from_str(&to_json(&project)).unwrap();
    bad["project"]["modulations"][0]["slot"] = json!(9);
    assert!(from_json(&bad.to_string()).unwrap_err().to_string().contains("slot"));
    let mut bad: Value = serde_json::from_str(&to_json(&project)).unwrap();
    bad["project"]["modulations"][0]["min"] = json!(1.5);
    assert!(from_json(&bad.to_string()).unwrap_err().to_string().contains("min and max"));
    let mut bad: Value = serde_json::from_str(&to_json(&project)).unwrap();
    bad["project"]["modulations"][0]["source"] = json!(999);
    assert!(from_json(&bad.to_string()).is_err());
    let mut duplicate = project.clone();
    duplicate.modulations.push(duplicate.modulations[0].clone());
    assert!(duplicate.validate().is_err(), "one source per slot and one source per parameter");
}

#[test]
fn presentation_folders_colors_and_cosine_fades_survive_save_and_load() {
    let mut project = everything();
    let mut folder = Track::new(TrackId(900), "Folder");
    folder.color = Some(Rgb(96, 34, 32));
    folder.folder = true;
    for track in project.tracks.iter_mut().filter(|t| t.parent.is_none()) {
        track.parent = Some(folder.id);
    }
    project.tracks.insert(0, folder);
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.fade_in_curve = FadeCurve { shape: FadeShape::Cosine, curve: 0.2 };
        clip.color = Some(Rgb(73, 130, 185));
    }
    project.validate().unwrap();
    assert_eq!(from_json(&to_json(&project)), Ok(project));
}

/// Markers, automation points and tempo changes have ids only while the project is open
/// (#763 › 1): the file holds none, a reader gives new ones, and saving a project again after
/// reading it leaves `next_id` where it was.
#[test]
fn markers_points_and_tempo_changes_are_written_without_ids() {
    let project = everything();
    assert!(!project.arrangement.markers.is_empty() && !project.transport.tempo_changes.is_empty());
    assert!(project.channels.iter().any(|c| c.automation.iter().any(|lane| !lane.points.is_empty())));
    let text = to_json(&project);
    let file: Value = serde_json::from_str(&text).unwrap();
    let has_id = |v: &Value| v.get("id").is_some();
    assert!(!file["project"]["arrangement"]["markers"].as_array().unwrap().iter().any(has_id), "{text}");
    assert!(!file["project"]["transport"]["tempo_changes"].as_array().unwrap().iter().any(has_id), "{text}");
    for channel in file["project"]["channels"].as_array().unwrap() {
        let lanes = channel["automation"].as_array().into_iter().flatten();
        let device_lanes = channel["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|d| d["automation"].as_array().into_iter().flatten());
        for lane in lanes.chain(device_lanes) {
            assert!(!lane["points"].as_array().unwrap().iter().any(has_id), "{lane}");
        }
    }

    let read = from_json(&text).unwrap();
    assert_eq!(read.next_id, project.next_id);
    assert_eq!(to_json(&read), text, "a project read and written again is the same file");
    // Each read gives new ids: they live only while the project is open.
    let again = from_json(&text).unwrap();
    assert!(read.arrangement.markers.ids().iter().all(|id| !again.arrangement.markers.ids().contains(id)));

    // An id a file has anyway (one written by hand) is not taken: the reader gives its own.
    let mut file = file;
    file["project"]["arrangement"]["markers"][0]["id"] = json!(500);
    let read = from_json(&file.to_string()).unwrap();
    assert_ne!(read.arrangement.markers.id(0), Some(suhina_model::MarkerId(500)));
}

/// Notes have ids only while the project is open too (#1182): the file holds none, so its version
/// does not change, a read project writes the same file, and each read gives every note a new id.
#[test]
fn notes_are_written_without_ids_and_read_with_new_ones() {
    let project = everything();
    let notes_in = |p: &Project| -> Vec<suhina_model::Notes> {
        p.contents
            .iter()
            .flat_map(|c| c.lanes.iter())
            .filter_map(|l| match &l.data {
                LaneData::Notes(notes) => Some(notes.clone()),
                LaneData::Audio(_) => None,
            })
            .collect()
    };
    assert!(notes_in(&project).iter().any(|n| !n.is_empty()), "the fixture holds notes");
    let text = to_json(&project);
    let file: Value = serde_json::from_str(&text).unwrap();
    for content in file["project"]["contents"].as_array().unwrap() {
        for lane in content["lanes"].as_array().unwrap() {
            let mut notes = lane["notes"].as_array().into_iter().flatten();
            assert!(notes.all(|n| n.get("id").is_none()), "{lane}");
        }
    }

    let read = from_json(&text).unwrap();
    assert_eq!(to_json(&read), text, "a project read and written again is the same file");
    let again = from_json(&text).unwrap();
    let ids =
        |p: &Project| -> Vec<suhina_model::NoteId> { notes_in(p).iter().flat_map(|n| n.ids().to_vec()).collect() };
    let (first, second) = (ids(&read), ids(&again));
    assert_eq!(first.len(), second.len());
    assert!(first.iter().all(|id| !second.contains(id)), "each read gives new ids");

    // An id a file has on a note anyway (one written by hand) is not taken.
    let mut file = file;
    let lane = file["project"]["contents"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .flat_map(|c| c["lanes"].as_array_mut().unwrap().iter_mut())
        .find(|l| l.get("notes").is_some())
        .unwrap();
    lane["notes"][0]["id"] = json!(7);
    let read = from_json(&file.to_string()).unwrap();
    assert!(!ids(&read).contains(&suhina_model::NoteId(7)));
}

/// A channel's cue is written only when on, so a project without one reads and writes as it
/// did before the cue existed.
#[test]
fn the_cue_is_written_only_when_on() {
    let text = to_json(&everything());
    assert_eq!(text.matches("\"cue\"").count(), 1, "{text}");
    let mut quiet = everything();
    for channel in &mut quiet.channels {
        channel.cue = false;
    }
    assert!(!to_json(&quiet).contains("\"cue\""));
    assert_eq!(from_json(&to_json(&quiet)), Ok(quiet));
}

/// Mappings are written as `controller_mappings`, each target its command and the parameters it
/// fixes, scenes from 0 (version 9, #1162); the launcher's `mappings` is not written, and
/// nothing is when there are none.
#[test]
fn controller_mappings_are_written_with_their_target_commands() {
    let written: Value = serde_json::from_str(&to_json(&everything())).unwrap();
    assert_eq!(
        written["project"]["controller_mappings"],
        json!([
            { "source": "key:Q", "target": { "command": "clip.launch", "track": 2, "scene": 1 } },
            { "source": "note:10:36", "target": { "command": "scene.launch", "scene": 0 } },
            { "source": "key:Space", "target": { "command": "track.stop", "track": 99 } },
        ])
    );
    assert!(written["project"]["launcher"].get("mappings").is_none(), "{written}");
    let empty: Value = serde_json::from_str(&to_json(&Project::default())).unwrap();
    assert!(empty["project"].get("controller_mappings").is_none(), "{empty}");
}

/// An older file's launch mappings, in the launcher's `mappings`, are read into
/// `controller_mappings` (#1162); a version 9 file's launcher `mappings` is not read.
#[test]
fn an_older_files_launch_keys_are_read_as_controller_mappings() {
    let file = |version: u64| {
        format!(
            r#"{{ "format": "suhina", "version": {version}, "project": {{ "launcher": {{ "mappings": [
                {{ "source": "key:Q", "target": "slot", "track": 2, "scene": 1 }},
                {{ "source": "note:10:36", "target": "scene", "scene": 0 }},
                {{ "source": "key:Space", "target": "stop", "track": 99 }} ] }} }} }}"#
        )
    };
    let project = from_json(&file(8)).unwrap();
    assert_eq!(project.controller_mappings, everything().controller_mappings);
    assert_eq!(project.launcher, Launcher::default());
    // Saved again, they are written only as controller mappings.
    let written: Value = serde_json::from_str(&to_json(&project)).unwrap();
    assert!(written["project"]["launcher"].get("mappings").is_none(), "{written}");
    assert_eq!(from_json(&to_json(&project)), Ok(project));
    assert_eq!(from_json(&file(9)).map(|p| p.controller_mappings), Ok(Vec::new()));
}

/// A controller mapping that does not parse refuses the file, naming it, as a launch mapping
/// did; one whose track or scene is gone is kept.
#[test]
fn a_malformed_controller_mapping_is_refused() {
    let read = |mappings: &str| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": 9, "project": {{ "controller_mappings": {mappings} }} }}"#
        ))
        .map(|p| p.controller_mappings)
    };
    let kept = read(r#"[ { "source": "key:Q", "target": { "command": "scene.launch", "scene": 7 } } ]"#);
    assert_eq!(
        kept,
        Ok(vec![ControllerMapping {
            source: MappingSource::key("Q").unwrap(),
            target: MappingTarget::Scene { scene: 7 }
        }])
    );
    for bad in [
        r#"{}"#,
        r#"[ 5 ]"#,
        r#"[ { "target": { "command": "scene.launch", "scene": 0 } } ]"#,
        r#"[ { "source": "cc:1:20", "target": { "command": "scene.launch", "scene": 0 } } ]"#,
        r#"[ { "source": "key:Q" } ]"#,
        r#"[ { "source": "key:Q", "target": "scene" } ]"#,
        r#"[ { "source": "key:Q", "target": { "scene": 0 } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "track.setVolume", "track": 1 } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "clip.launch", "track": 1 } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "scene.launch", "scene": -1 } } ]"#,
        // A parameter its command does not take, as `mapping.add` refuses it.
        r#"[ { "source": "key:Q", "target": { "command": "track.stop", "track": 1, "scene": 3 } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "scene.launch", "track": 1, "scene": 3 } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "track.stop", "track": "Bass" } } ]"#,
        r#"[ { "source": "key:Q", "target": { "command": "track.stop", "track": 1 } },
             { "source": "key:Q", "target": { "command": "track.stop", "track": 2 } } ]"#,
    ] {
        let err = read(bad).unwrap_err().to_string();
        assert!(err.contains("project.controller_mappings"), "{bad}: {err}");
    }
}

/// A file keeps at most `MAX_MAPPINGS` mappings, as a project does, and reading them does not
/// compare every pair.
#[test]
fn a_file_with_more_than_the_most_mappings_is_refused() {
    let read = |count: usize| {
        let list: Vec<Value> = (0..count)
            .map(|i| {
                json!({ "source": format!("note:{}:{}", i / 128 % 16 + 1, i % 128),
                        "target": { "command": "scene.launch", "scene": 0 } })
            })
            .collect();
        let file = json!({ "format": "suhina", "version": 9, "project": { "controller_mappings": list } });
        from_json(&file.to_string()).map(|p| p.controller_mappings.len())
    };
    assert_eq!(read(MAX_MAPPINGS), Ok(MAX_MAPPINGS));
    let err = read(MAX_MAPPINGS + 1).unwrap_err().to_string();
    assert!(err.contains("at most"), "{err}");
}

/// A launch mapping's scene counts from 0 from version 8 (#763 › 1) and from 1 before, so a
/// file of either version plays the same scene.
#[test]
fn a_launch_mappings_scene_counts_from_0_from_version_8() {
    let read = |version: u64, scene: i64| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": {version}, "project": {{ "launcher": {{ "mappings": [ {{ "source": "key:Q", "target": "scene", "scene": {scene} }} ] }} }} }}"#
        ))
        .map(|p| p.controller_mappings[0].target)
    };
    assert_eq!(read(8, 0), Ok(MappingTarget::Scene { scene: 0 }));
    assert_eq!(read(7, 1), Ok(MappingTarget::Scene { scene: 0 }));
    assert!(read(7, 0).is_err());
    assert!(read(8, -1).is_err());
}

/// A clip edited by an ARA plug-in and the channel's clip host survive a round trip (#990); neither
/// is written when not set. The clip names its host by its device id (version 28); one from a file
/// before that, `true`, names the channel's first clip host and is written back as it was.
#[test]
fn a_clip_host_and_its_ara_clips_survive_a_round_trip() {
    let mut project = everything();
    assert!(!to_json(&project).contains("\"clip_host\"") && !to_json(&project).contains("\"ara\""));
    let channel = project.channels.iter_mut().find(|c| !c.devices.is_empty()).unwrap();
    channel.devices[0].clip_host = true;
    let host = channel.devices[0].id;
    assert!(host.is_some(), "the fixture's devices have ids");
    let lane = project.arrangement.lanes.iter_mut().find(|l| l.track.is_some() && l.clips.len() > 1).unwrap();
    lane.clips[0].ara = Some(host);
    lane.clips[1].ara = Some(DeviceId::NONE);
    let text = to_json(&project);
    assert!(text.contains("\"clip_host\": true"), "{text}");
    assert!(text.contains(&format!("\"ara\": {}", host.0)) && text.contains("\"ara\": true"), "{text}");
    assert_eq!(from_json(&text), Ok(project));
    assert!(from_json(&text.replace("\"ara\": true", "\"ara\": \"yes\"")).is_err());
}

/// Take lanes (#909) are written under the arrangement with their track, name and clips, the
/// clips without ids, and left out when there are none.
#[test]
fn take_lanes_survive_a_round_trip() {
    let mut project = everything();
    let lane = project.arrangement.lanes.iter().find(|l| l.track.is_some() && !l.clips.is_empty()).unwrap();
    let (track, clip) = (lane.track.unwrap(), lane.clips[0].clone());
    project.arrangement.takes = vec![
        TakeLane {
            track,
            name: "Take 1".into(),
            clips: vec![Clip { id: ClipId::NONE, ..clip.clone() }],
            color: Some(Rgb(0x12, 0x34, 0x56)),
        },
        TakeLane {
            track,
            name: "Take 2".into(),
            clips: vec![Clip { id: ClipId::NONE, start: 4.0, ..clip }],
            color: None,
        },
    ];
    assert_eq!(project.validate(), Ok(()));
    let text = to_json(&project);
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["project"]["arrangement"]["takes"][1]["name"], json!("Take 2"));
    assert_eq!(from_json(&text), Ok(project));
    assert!(!to_json(&everything()).contains("\"takes\""), "none, none written");
}

#[test]
fn an_empty_project_survives_a_round_trip() {
    assert_eq!(from_json(&to_json(&Project::default())), Ok(Project::default()));
}

/// The notes of content 1, to change.
fn notes_of(project: &mut Project) -> Option<&mut suhina_model::Notes> {
    match &mut project.contents.first_mut()?.lanes.first_mut()?.data {
        LaneData::Notes(notes) => Some(notes),
        LaneData::Audio(_) => None,
    }
}

#[test]
fn a_muted_note_survives_a_round_trip() {
    let mut project = everything();
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(1)) {
        note.muted = true;
    }
    let text = to_json(&project);
    assert!(text.contains(r#""muted": true"#), "{text}");
    // Only the muted note names a mute.
    assert_eq!(text.matches(r#""muted""#).count(), 1, "{text}");
    assert_eq!(from_json(&text), Ok(project));
}

/// A device's panel page is saved with the project; the first page and a page out of range or
/// given twice are not.
#[test]
fn panel_pages_survive_a_round_trip_and_bad_pages_are_refused() {
    let mut project = everything();
    let text = to_json(&project);
    assert!(text.contains(r#""panel_pages""#), "{text}");
    assert_eq!(from_json(&text), Ok(project.clone()));
    assert!(project.set_panel_page(DeviceId(5), 0));
    assert!(!to_json(&project).contains("panel_pages"), "the first page is kept by keeping nothing");
    for bad in [
        r#"[{"device": 5, "page": 0}]"#,
        r#"[{"device": 5, "page": 16}]"#,
        r#"[{"device": 5, "page": 1}, {"device": 5, "page": 2}]"#,
    ] {
        let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
        file["project"]["panel_pages"] = serde_json::from_str(bad).unwrap();
        assert!(from_json(&file.to_string()).is_err(), "{bad}");
    }
}

#[test]
fn a_project_without_muted_notes_writes_no_muted_key() {
    // The fixture holds notes, all of them unmuted: none of them names a mute, so a project
    // saved now is the file a version before muted notes wrote.
    let text = to_json(&everything());
    assert!(!text.contains(r#""muted""#), "{text}");
}

#[test]
fn a_note_without_the_muted_key_reads_as_unmuted() {
    let read = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "contents": [ { "id": 1, "length": 4,
        "lanes": [ { "notes": [ { "time": 0, "duration": 1, "key": 60 } ] } ] } ] } }"#,
    );
    let project = read.expect("a version-1 file reads");
    let muted = match project.contents.first().and_then(|c| c.lanes.first()).map(|lane| &lane.data) {
        Some(LaneData::Notes(notes)) => notes.first().map(|n| n.muted),
        _ => None,
    };
    assert_eq!(muted, Some(false), "a note from before this reads as unmuted");
}

#[test]
fn files_are_written_and_read() {
    let dir = std::env::temp_dir().join(format!("suhina-project-file-{}", std::process::id()));
    let path = dir.join("song.suhina");
    assert_eq!(write_file(&path, &everything()), Ok(()));
    assert_eq!(read_file(&path), Ok(everything()));
    // Nothing is left beside it.
    let names: Vec<_> =
        std::fs::read_dir(&dir).map(|d| d.filter_map(Result::ok).map(|e| e.file_name()).collect()).unwrap_or_default();
    assert_eq!(names, ["song.suhina"]);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_oversized_save_preserves_the_last_readable_project() {
    let dir = std::env::temp_dir().join(format!("suhina-save-limit-{}", std::process::id()));
    let path = dir.join("song.suhina");
    let old = Project::default();
    write_file(&path, &old).unwrap();
    let mut next = everything();
    next.extensions.0.push(Extension { format: "suhina".into(), key: "payload".into(), data: vec![0xab; 4096] });
    // Test the encoded size, including base64 and indentation, without a 512 MiB fixture.
    let text = to_json(&next);
    let size = text.len() as u64;
    let error = write_file_with_limit(&path, &next, size - 1).unwrap_err();
    assert!(error.0.contains("larger than"), "{error}");
    assert_eq!(read_file(&path).unwrap(), old);
    assert!(!suhina_fs::beside(&path).exists());
    write_file_with_limit(&path, &next, size).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert_eq!(read_file(&path).unwrap(), next);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_names_the_suhina_format() {
    let text = to_json(&Project::default());
    let root = serde_json::from_str::<Value>(&text).unwrap_or_default();
    assert_eq!(root.get("format").and_then(Value::as_str), Some("suhina"));
    assert_eq!(root.get("version").and_then(Value::as_u64), Some(VERSION));
}

#[test]
fn the_format_from_before_the_rename_is_refused_by_name() {
    // Files saved before October 2026 named another format; it is no longer read (ADR 0010
    // decision 12), and the message says what the file named.
    let old = to_json(&everything()).replacen(r#""format": "suhina""#, r#""format": "locr""#, 1);
    let error = from_json(&old).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(error.contains(r#""locr""#), "{error}");
    // A format longer than a name is cut short in the message.
    let long = format!(r#"{{ "format": "{}", "version": 1, "project": {{}} }}"#, "x".repeat(10_000));
    let error = from_json(&long).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(error.len() < 200, "{error}");
    assert!(from_json(r#"{ "format": 1, "version": 1, "project": {} }"#).is_err(), "a format that is not text");
}

#[test]
fn project_files_are_known_by_their_extension() {
    for name in ["a.suhina", "a.SUHINA", "dir/b c.suhina"] {
        assert!(is_project_file(Path::new(name)), "{name}");
    }
    for name in ["a.locr", "a.LOCR", "a.als", "a.json", "a", "suhina", "a.suhina.saving"] {
        assert!(!is_project_file(Path::new(name)), "{name}");
    }
    for name in ["Bass.fm-synth.preset.suhina", "Bass.PRESET.SUHINA", "dir/b c.preset.suhina"] {
        assert!(is_preset_file(Path::new(name)) && !is_project_file(Path::new(name)), "{name}");
    }
    for name in ["Bass.fm-synth.suhina", "preset.suhina", "song.reverb.suhina"] {
        assert!(!is_preset_file(Path::new(name)) && is_project_file(Path::new(name)), "{name}");
    }
}

#[test]
fn what_is_not_a_project_is_refused() {
    let refused = |text: &str| from_json(text).is_err();
    assert!(refused("not json"));
    assert!(refused("[1, 2]"));
    assert!(refused(r#"{ "version": 1, "project": {} }"#), "no format");
    assert!(refused(r#"{ "format": "als", "version": 1, "project": {} }"#));
    assert!(refused(r#"{ "format": "suhina", "project": {} }"#), "no version");
    let newer = format!(r#"{{ "format": "suhina", "version": {}, "project": {{}} }}"#, VERSION + 1);
    assert!(refused(&newer), "a newer version");
    assert!(
        from_json(&newer).unwrap_err().to_string().contains(&format!("reads up to version {VERSION}")),
        "the message names the newest version this Suhina reads"
    );
    assert!(refused(r#"{ "format": "suhina", "version": 1 }"#), "no project");
    assert_eq!(from_json(r#"{ "format": "suhina", "version": 1, "project": {} }"#), Ok(Project::default()));
    assert!(refused(r#"{ "format": "locr", "version": 1, "project": {} }"#), "the format from before the rename");
}

#[test]
fn hostile_values_are_errors_not_crashes() {
    let with = |project: &str| from_json(&format!(r#"{{ "format": "suhina", "version": 1, "project": {project} }}"#));
    for bad in [
        r#"{ "tracks": [ { "id": -1 } ] }"#,
        r#"{ "tracks": [ { "id": 99999999999 } ] }"#,
        r#"{ "tracks": [ { "id": 1, "color": "red" } ] }"#,
        r#"{ "tracks": "many" }"#,
        r#"{ "transport": { "tempo_bpm": 0 } }"#,
        r#"{ "transport": { "time_signature": [0, 4] } }"#,
        r#"{ "transport": { "time_signature": [300, 4] } }"#,
        r#"{ "transport": { "time_signature": [4, 32] } }"#,
        r#"{ "transport": { "time_signature": [4, 6] } }"#,
        r#"{ "launcher": { "scenes": [ { "name": "A", "time_signature": [4, 64] } ], "columns": [] } }"#,
        r#"{ "launcher": { "scenes": [ { "name": "A", "time_signature": [4, 0] } ], "columns": [] } }"#,
        r#"{ "launcher": { "scenes": [ { "name": "A", "time_signature": "4/4" } ], "columns": [] } }"#,
        r#"{ "transport": { "tempo_changes": 3 } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": 0, "bpm": 100 } ] } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": -4, "bpm": 100 } ] } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": 1e9, "bpm": 100 } ] } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": 4, "bpm": 1000 } ] } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": 4 } ] } }"#,
        r#"{ "transport": { "tempo_changes": [ { "beat": 4, "bpm": 100, "ramp": "yes" } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": 0, "time_signature": [3, 4] } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": -2, "time_signature": [3, 4] } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": 2, "time_signature": [3, 5] } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": 2, "time_signature": [3, 32] } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": 2, "time_signature": [3] } ] } }"#,
        r#"{ "transport": { "time_signature_changes": [ { "bar": 2 } ] } }"#,
        r#"{ "channels": [ { "id": 1, "role": "boss" } ] }"#,
        r#"{ "channels": [ { "id": 1, "pan": 3 } ] }"#,
        r#"{ "channels": [ { "id": 1, "cue": "on" } ] }"#,
        r#"{ "channels": [ { "id": 1, "devices": [ { "kind": { "type": "vst9" } } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "devices": [ { "kind": { "type": "clap", "id": "x" }, "automation": [ { "points": [] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "devices": [ { "kind": { "type": "clap", "id": "x" }, "automation": [ { "param": "1", "points": [ { "beat": "one", "value": 1 } ] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "devices": [ { "kind": { "type": "clap", "id": "x" }, "automation": 5 } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": 1.5 } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": "bent" } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": [0, 1.6, 0.5, 0.5] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": [-0.51, 0, 0.5, 0.5] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": [0, 1e300, 0.5, 0.5] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": [0, 0.5, 0.5] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "points": [ { "beat": 0, "value": 0, "curve": [0, "x", 0.5, 0.5] } ] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": [ { "param": "pan", "enabled": "yes", "points": [] } ] } ] }"#,
        r#"{ "channels": [ { "id": 1, "automation": { "param": "pan" } } ] }"#,
        r#"{ "channels": [ { "id": 1, "devices": [ { "kind": { "type": "vst3", "id": "x" }, "state": "***" } ] } ] }"#,
        r#"{ "contents": [ { "id": 1, "length": 4, "lanes": [ { "notes": [ { "time": 0, "duration": 1, "key": 200 } ] } ] } ] }"#,
        r#"{ "contents": [ { "id": 1, "length": 4, "lanes": [ { "notes": [ { "time": 0, "duration": 1, "key": 60, "muted": "yes" } ] } ] } ] }"#,
        r#"{ "contents": [ { "id": 1, "length": 4, "lanes": [ { } ] } ] }"#,
        r#"{ "contents": [ { "id": 1, "length": "long" } ] }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "loop": [3, 1] } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "fade_in_shape": "wobbly" } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "fade_out_shape": 3 } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "fade_in_curve": 2 } ] } ] } }"#,
        r#"{ "arrangement": { "markers": [ { "beat": -1, "name": "before" } ] } }"#,
        r#"{ "transport": { "loop": { "start": 4, "end": 4 } } }"#,
        r#"{ "transport": { "loop": { "start": -1, "end": 4 } } }"#,
        r#"{ "transport": { "loop": { "start": 8, "end": 4, "enabled": true } } }"#,
        r#"{ "transport": { "loop": { "start": 0 } } }"#,
        r#"{ "transport": { "loop": { "start": 0, "end": 4, "enabled": "yes" } } }"#,
        r#"{ "transport": { "loop": [0, 4] } }"#,
        r#"{ "arrangement": { "markers": [ { "beat": "soon" } ] } }"#,
        r#"{ "arrangement": { "markers": [ { "name": "nowhere" } ] } }"#,
        r#"{ "arrangement": { "markers": [ { "beat": 1, "name": 7 } ] } }"#,
        r#"{ "arrangement": { "markers": { "beat": 1 } } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": true } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "time": 0 } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "time": 1e9 } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "a": "up" } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "b": "jump 0" } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "chance_a": 101 } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "chance_b": -3 } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "enabled": "on" } } ] } ] } }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "channel": 0 } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "channel": 17 } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "channel": "one" } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "port": "some" } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "port": { "name": " " } } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": { "port": 3 } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "midi_input": "keys" } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": [0] } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": [257] } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": [1, 3] } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": [2, 1] } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": [1, 2, 3] } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "channels": 1 } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "monitor": "loud" } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": { "monitor": 1 } } ] }"#,
        r#"{ "tracks": [ { "id": 1, "audio_input": [1] } ] }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "launch": 3 } ] } ] } }"#,
        r#"{ "launcher": { "mappings": 3 } }"#,
        r#"{ "launcher": { "mappings": [ 3 ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q" } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "pad", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "slot", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "slot", "track": 1, "scene": 0 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "scene", "scene": -1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "stop" } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "stop", "track": 99999999999 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "Q", "target": "scene", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": 81, "target": "scene", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "note:17:60", "target": "scene", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "note:1:128", "target": "scene", "scene": 1 } ] } }"#,
        r#"{ "launcher": { "mappings": [ { "source": "key:Q", "target": "scene", "scene": 1 }, { "source": "key:Q", "target": "scene", "scene": 2 } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "launch": { "mode": "hold" } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "launch": { "mode": 1 } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "launch": { "legato": "yes" } } ] } ] } }"#,
        r#"{ "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "launch": { "quantization": "3 bars" } } ] } ] } }"#,
    ] {
        assert!(with(bad).is_err(), "{bad} was read");
    }
}

/// A scene written before scenes had a time signature has none, so it keeps the one playing.
#[test]
fn a_scene_without_a_time_signature_has_none() {
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "launcher": { "scenes": [ { "name": "A" } ], "columns": [] } } }"#,
    )
    .unwrap();
    assert_eq!(project.launcher.scenes[0].time_signature, None);
}

/// A lane's points are read in beat order, points at one beat in the order written.
#[test]
fn automation_points_are_read_in_beat_order() {
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "channels": [ { "id": 1, "devices": [ { "kind": { "type": "clap", "id": "x" },
            "automation": [ { "param": "2", "points": [ { "beat": 4, "value": 1 }, { "beat": 0, "value": 0 }, { "beat": 4, "value": 0.5 } ] } ] } ] } ] } }"#,
    )
    .unwrap();
    let points = &project.channels[0].devices[0].automation[0].points;
    let read: Vec<(f64, f64)> = points.iter().map(|p| (p.beat, p.value)).collect();
    assert_eq!(read, [(0.0, 0.0), (4.0, 1.0), (4.0, 0.5)]);
}

/// A curve and an enabled flag are written only when they are not the default, so a file
/// with straight lanes that play keeps its shape; missing, they read as a straight line that
/// plays. A channel without lanes writes none.
#[test]
fn automation_defaults_are_left_out_and_read_back() {
    let lane =
        AutomationLane { param: "pan".into(), points: vec![AutomationPoint::new(0.0, 0.5)].into(), enabled: true };
    let mut project =
        from_json(r#"{ "format": "suhina", "version": 1, "project": { "channels": [ { "id": 1 } ] } }"#).unwrap();
    assert!(project.channels[0].automation.is_empty());
    assert!(!to_json(&project).contains("automation"));
    project.channels[0].automation = vec![lane.clone()];
    let json = to_json(&project);
    assert!(json.contains("automation") && !json.contains("curve") && !json.contains("\"enabled\": false"), "{json}");
    assert_eq!(from_json(&json).unwrap().channels[0].automation, [lane]);
}

/// A track written before MIDI inputs existed hears every port and channel; the default is not
/// written.
#[test]
fn a_track_without_a_midi_input_hears_every_controller() {
    let project =
        from_json(r#"{ "format": "suhina", "version": 1, "project": { "tracks": [ { "id": 1 } ] } }"#).unwrap();
    assert_eq!(project.tracks[0].midi_input, MidiInput::default());
    assert_eq!(MidiInput::default(), MidiInput { port: MidiPort::All, channel: None, ..Default::default() });
    assert!(!to_json(&project).contains("midi_input"));
    assert_eq!(project.tracks[0].audio_input, AudioInput::default());
    assert_eq!(AudioInput::default(), AudioInput { channels: InputChannels::None, monitor: Monitor::Auto });
    assert!(!to_json(&project).contains("audio_input"));
    let all_on_one = r#"{ "format": "suhina", "version": 1, "project": { "tracks": [ { "id": 1, "midi_input": { "port": "all", "channel": 10 } } ] } }"#;
    assert_eq!(
        from_json(all_on_one).unwrap().tracks[0].midi_input,
        MidiInput { port: MidiPort::All, channel: Some(10), ..Default::default() }
    );
}

#[test]
fn midi_monitoring_round_trips_and_bad_modes_are_rejected() {
    let mut project =
        from_json(r#"{ "format": "suhina", "version": 1, "project": { "tracks": [ { "id": 1 } ] } }"#).unwrap();
    for mode in [Monitor::Auto, Monitor::In, Monitor::Off] {
        project.tracks[0].midi_input.monitor = mode;
        assert_eq!(from_json(&to_json(&project)).unwrap(), project);
    }
    for mode in [serde_json::json!("sometimes"), serde_json::json!(true), serde_json::json!(3)] {
        let text = serde_json::json!({"format": "suhina", "version": 1, "project": {"tracks": [{"id": 1, "midi_input": {"monitor": mode}}]}}).to_string();
        assert!(from_json(&text).is_err());
    }
}

/// A file written before MIDI monitoring has a `midi_input` without `monitor`: it reads as Auto
/// and keeps its port and channel through a round trip.
#[test]
fn a_midi_input_from_before_monitoring_is_monitored_automatically() {
    let older = r#"{ "format": "suhina", "version": 1, "project": { "tracks": [ { "id": 1, "midi_input": { "port": { "name": "Keys" }, "channel": 3 } } ] } }"#;
    let project = from_json(older).unwrap();
    let wanted = MidiInput { port: MidiPort::Named("Keys".into()), channel: Some(3), monitor: Monitor::Auto };
    assert_eq!(project.tracks[0].midi_input, wanted);
    let again = from_json(&to_json(&project)).unwrap();
    assert_eq!(again.tracks[0].midi_input, wanted);
}

/// A clip written before fade shapes existed has linear, unbent fades, so it sounds the same.
#[test]
fn a_clip_without_fade_shapes_has_linear_fades() {
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "contents": [ { "id": 1, "length": 4 } ],
            "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "fade_in": 1, "fade_out": 1 } ] } ] } } }"#,
    )
    .unwrap();
    let clip = &project.arrangement.lanes[0].clips[0];
    assert_eq!((clip.fade_in_curve, clip.fade_out_curve), (FadeCurve::default(), FadeCurve::default()));
    assert_eq!(FadeCurve::default(), FadeCurve { shape: FadeShape::Linear, curve: 0.0 });
}

/// A loop region is kept while looping is off; a project without one writes no `loop`.
#[test]
fn the_loop_region_is_kept_while_off_and_left_out_when_there_is_none() {
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "transport": { "loop": { "start": 2, "end": 6 } } } }"#,
    )
    .unwrap();
    assert_eq!(project.transport.loop_range, Some(LoopRange { start: 2.0, end: 6.0 }));
    assert!(!project.transport.loop_enabled, "off unless the file says so");
    assert_eq!(from_json(&to_json(&project)).unwrap().transport, project.transport);
    assert!(!to_json(&Project::default()).contains(r#""loop""#));
}

/// Markers come back in beat order, however the file lists them; a project without any writes
/// no `markers`, as files did before markers existed.
#[test]
fn markers_are_read_in_beat_order_and_left_out_when_there_are_none() {
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "arrangement": { "markers": [
            { "beat": 32, "name": "Outro" }, { "beat": 0.5 }, { "beat": 8, "name": "Verse" } ] } } }"#,
    )
    .unwrap();
    let markers: Vec<(f64, &str)> = project.arrangement.markers.iter().map(|m| (m.beat, m.name.as_str())).collect();
    assert_eq!(markers, [(0.5, ""), (8.0, "Verse"), (32.0, "Outro")]);
    assert!(!to_json(&Project::default()).contains("markers"));
    assert!(to_json(&project).contains(r#""markers""#));
}

/// A project without tempo or time-signature changes is written as it was before they existed,
/// and a file from before then reads with none.
#[test]
fn a_project_without_changes_writes_no_change_lists() {
    let text = to_json(&Project::default());
    assert!(!text.contains("tempo_changes") && !text.contains("time_signature_changes"), "{text}");
    let project = from_json(r#"{ "format": "suhina", "version": 1, "project": { "transport": { "tempo_bpm": 90 } } }"#);
    let transport = project.map(|p| p.transport).unwrap_or_default();
    assert!(transport.tempo_changes.is_empty() && transport.time_signature_changes.is_empty());
    let too_many = format!(
        r#"{{ "format": "suhina", "version": 1, "project": {{ "transport": {{ "tempo_changes": [{}] }} }} }}"#,
        vec![r#"{ "beat": 1, "bpm": 100 }"#; suhina_model::MAX_TEMPO_CHANGES + 1].join(",")
    );
    assert!(from_json(&too_many).is_err());
}

/// A clip without a follow action writes none, and a file written before follow actions reads
/// as off.
#[test]
fn a_clip_without_a_follow_action_has_it_off() {
    let mut project = everything();
    if let Some(clip) = project.launcher.columns[0].slots[0].clip.as_mut() {
        clip.follow_action = FollowAction::default();
    }
    let text = to_json(&project);
    assert!(!text.contains("\"follow\""), "{text}");
    let read = from_json(&text).unwrap();
    assert_eq!(read.launcher.columns[0].slots[0].clip.as_ref().unwrap().follow_action, FollowAction::default());
    // Only what is given changes from the default.
    let project = from_json(
        r#"{ "format": "suhina", "version": 1, "project": { "contents": [ { "id": 1, "length": 4 } ],
            "arrangement": { "lanes": [ { "clips": [ { "content": 1, "start": 0, "length": 4, "follow": { "enabled": true, "b": "STOP" } } ] } ] } } }"#,
    )
    .unwrap();
    let follow = project.arrangement.lanes[0].clips[0].follow_action;
    assert_eq!(follow, FollowAction { enabled: true, action_b: FollowKind::Stop, ..FollowAction::default() });
}

#[test]
fn nested_groups_survive_a_round_trip_and_a_group_cycle_is_refused() {
    // Track 3 moves into a group of its own (track 5), which sits inside group 1.
    let mut project = everything();
    let mut inner = project.tracks[0].clone();
    inner.id = TrackId(5);
    inner.channel = Some(ChannelId(6));
    inner.parent = Some(TrackId(1));
    project.tracks.insert(1, inner);
    project.tracks[3].parent = Some(TrackId(5));
    let mut bus = project.channels[3].clone();
    bus.id = ChannelId(6);
    bus.output = Some(ChannelId(4));
    project.channels.push(bus);
    project.channels[4].output = Some(ChannelId(6));
    assert_eq!(project.validate(), Ok(()));
    assert_eq!(project.group_depth(TrackId(3)), Some(2));
    assert_eq!(from_json(&to_json(&project)), Ok(project.clone()));

    project.tracks[0].parent = Some(TrackId(5));
    let error = from_json(&to_json(&project)).err().map(|e| e.0).unwrap_or_default();
    assert!(error.contains("inside itself"), "{error}");
}

/// A clip written before launch settings launches as before: trigger, no legato, the global
/// quantisation; one with some of the keys takes the defaults for the others. A clip with the
/// defaults is written without them.
#[test]
fn launch_settings_default_when_missing_and_are_written_only_when_changed() {
    let read = |launch: &str| {
        let text = format!(
            r#"{{ "format": "suhina", "version": 1, "project": {{ "contents": [ {{ "id": 1, "length": 4 }} ],
            "arrangement": {{ "lanes": [ {{ "clips": [ {{ "content": 1, "start": 0, "length": 4 {launch} }} ] }} ] }} }} }}"#
        );
        from_json(&text).unwrap().arrangement.lanes[0].clips[0].launch
    };
    assert_eq!(read(""), LaunchSettings::default());
    assert_eq!(read(r#", "launch": null"#), LaunchSettings::default());
    assert_eq!(
        read(r#", "launch": { "mode": "toggle" }"#),
        LaunchSettings { mode: LaunchMode::Toggle, ..LaunchSettings::default() }
    );
    assert_eq!(
        read(r#", "launch": { "legato": true, "quantization": "none" }"#),
        LaunchSettings { legato: true, quantization: LaunchQuantization::None, ..LaunchSettings::default() }
    );
    let mut project = everything();
    project.launcher.columns[0].slots[0].clip.as_mut().unwrap().launch = LaunchSettings::default();
    let json = to_json(&project);
    let written: Value = serde_json::from_str(&json).unwrap();
    let slot = &written["project"]["launcher"]["columns"][0]["slots"][0]["clip"];
    assert!(slot.get("launch").is_none(), "{slot}");
    let arrangement = &written["project"]["arrangement"]["lanes"][0]["clips"][0];
    assert_eq!(arrangement["launch"], json!({ "mode": "gate", "legato": true, "quantization": "1/8T" }));
}

#[test]
fn a_project_that_does_not_hold_together_is_refused() {
    let mut project = everything();
    project.tracks.push(project.tracks[0].clone());
    let error = from_json(&to_json(&project)).err().map(|e| e.0).unwrap_or_default();
    assert!(error.contains("used twice"), "{error}");
}

/// A track's `midi_output` that names nothing a reader can use, or that sends notes round in a
/// loop, is refused with an error, never a crash (docs/spec/midi-output.md).
#[test]
fn a_malformed_midi_output_is_refused() {
    let with = |output: serde_json::Value| {
        let mut root: serde_json::Value = serde_json::from_str(&to_json(&everything())).unwrap();
        root["project"]["tracks"][0]["midi_output"] = output;
        from_json(&root.to_string()).map(|p| p.tracks[0].midi_output.clone())
    };
    assert_eq!(with(serde_json::json!({ "to": "none", "channel": null })), Ok(MidiOutput::default()));
    for bad in [
        serde_json::json!({ "to": "somewhere" }),
        serde_json::json!({ "to": 7 }),
        serde_json::json!({ "to": { "port": "" } }),
        serde_json::json!({ "to": { "port": "A", "track": 1 } }),
        serde_json::json!({ "to": { "track": -1 } }),
        serde_json::json!({ "to": { "track": u64::MAX } }),
        serde_json::json!({ "to": { "port": "A" }, "channel": 0 }),
        serde_json::json!({ "to": { "port": "A" }, "channel": 17 }),
        serde_json::json!({ "to": { "port": "A" }, "channel": "one" }),
        serde_json::json!("none"),
    ] {
        assert!(with(bad.clone()).is_err(), "{bad} was read");
    }
    // A track that sends to itself, and two tracks that send to each other.
    let mut root: serde_json::Value = serde_json::from_str(&to_json(&everything())).unwrap();
    let first = root["project"]["tracks"][0]["id"].clone();
    root["project"]["tracks"][0]["midi_output"] = serde_json::json!({ "to": { "track": first } });
    assert!(from_json(&root.to_string()).is_err(), "a track that sends to itself was read");
    let mut project = everything();
    let (a, b) = (project.tracks[0].id, project.tracks[1].id);
    project.tracks[0].midi_output = MidiOutput { target: MidiTarget::Track(b), channel: None };
    project.tracks[1].midi_output = MidiOutput { target: MidiTarget::Track(a), channel: Some(2) };
    assert!(from_json(&to_json(&project)).is_err(), "a loop between two tracks was read");
}

/// A MIDI output to a track the file does not hold is read as no output, so a track added later
/// under that id is not sent notes by accident (docs/spec/midi-output.md).
#[test]
fn a_midi_output_to_a_missing_track_reads_as_none() {
    let mut root: serde_json::Value = serde_json::from_str(&to_json(&everything())).unwrap();
    root["project"]["tracks"][0]["midi_output"] = serde_json::json!({ "to": { "track": 4_000 }, "channel": 5 });
    let read = from_json(&root.to_string()).map(|p| p.tracks[0].midi_output.clone());
    assert_eq!(read, Ok(MidiOutput { target: MidiTarget::Nothing, channel: Some(5) }));
}

#[test]
fn numbers_that_are_not_finite_are_written_as_zero() {
    let mut project = everything();
    project.channels[0].volume = f64::NAN;
    let read = from_json(&to_json(&project)).map(|p| p.channels[0].volume);
    assert_eq!(read, Ok(0.0));
}

/// What a session's decoded files would say for a project in `from`: the relative path when that
/// file is there, else the absolute one when it is.
fn found_on_disk(from: PathBuf) -> impl Fn(&str, Option<&str>) -> Option<PathBuf> {
    move |file, absolute| {
        let here = from.join(file);
        if here.is_file() { Some(here) } else { absolute.map(PathBuf::from).filter(|p| p.is_file()) }
    }
}

#[test]
fn saving_to_a_bare_filename_keeps_media_relative_to_the_current_directory() {
    let mut project = everything();
    let to = Path::new("Song.suhina").parent().unwrap();
    let file = std::env::current_dir().unwrap().join("Samples/loop.wav");
    rebase_audio(&mut project, Path::new("."), to, &|_, _| Some(file.clone()));
    let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { panic!("missing audio fixture") };
    assert_eq!(region.file, "Samples/loop.wav");
}

#[test]
fn audio_paths_follow_a_project_saved_elsewhere() {
    let base = std::env::temp_dir().join(format!("suhina-project-file-rebase-{}", std::process::id()));
    let samples = base.join("old").join("Samples");
    std::fs::create_dir_all(&samples).unwrap_or_default();
    std::fs::write(samples.join("loop.wav"), b"RIFF").unwrap_or_default();
    let mut project = everything();
    rebase_audio(&mut project, &base.join("old"), &base.join("new").join("songs"), &found_on_disk(base.join("old")));
    let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { return };
    assert_eq!(region.file, "../../old/Samples/loop.wav");
    let absolute = region.absolute_file.clone().unwrap_or_default();
    assert!(Path::new(&absolute).ends_with("old/Samples/loop.wav"), "{absolute}");
    // Saved beside it again: the path is relative to the same folder.
    rebase_audio(
        &mut project,
        &base.join("new").join("songs"),
        &base.join("old"),
        &found_on_disk(base.join("new").join("songs")),
    );
    let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { return };
    assert_eq!(region.file, "Samples/loop.wav");
    let _clean = std::fs::remove_dir_all(&base);
}

#[test]
fn a_missing_audio_file_is_found_by_its_absolute_path() {
    let base = std::env::temp_dir().join(format!("suhina-project-file-absolute-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap_or_default();
    let file = base.join("kept.wav");
    std::fs::write(&file, b"RIFF").unwrap_or_default();
    let mut project = everything();
    if let LaneData::Audio(region) = &mut project.contents[1].lanes[0].data {
        region.file = "gone/kept.wav".into();
        region.absolute_file = Some(file.display().to_string());
    }
    rebase_audio(&mut project, &base.join("elsewhere"), &base, &found_on_disk(base.join("elsewhere")));
    let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { return };
    assert_eq!(region.file, "kept.wav");
    let _clean = std::fs::remove_dir_all(&base);
}

#[test]
fn a_path_no_decoded_file_came_from_is_moved_by_name_and_never_looked_at() {
    // A network share, a device path, a path out of the folder: nothing was decoded from them,
    // so saving keeps the absolute path as the project has it and asks only `found`.
    for (file, absolute) in [
        (r"\\server\share\x.wav", Some(r"\\server\share\x.wav")),
        ("x.wav", Some(r"\\?\C:\x.wav")),
        ("x.wav", Some("//server/share/x.wav")),
        ("../../x.wav", Some("../../x.wav")),
    ] {
        let mut project = everything();
        if let LaneData::Audio(region) = &mut project.contents[1].lanes[0].data {
            region.file = file.into();
            region.absolute_file = absolute.map(str::to_owned);
        }
        let asked = std::cell::RefCell::new(Vec::new());
        rebase_audio(&mut project, Path::new("/songs/old"), Path::new("/songs/new"), &|f, a| {
            asked.borrow_mut().push((f.to_string(), a.map(str::to_owned)));
            None
        });
        let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { return };
        assert_eq!(region.absolute_file.as_deref(), absolute, "{file}");
        assert!(asked.borrow().contains(&(file.to_string(), absolute.map(str::to_owned))), "{file}");
    }
}

#[test]
fn the_file_that_was_decoded_is_the_one_saved() {
    // The clip names a share as its absolute path, but its audio was decoded from the file in the
    // project's folder: that file is what the saved project points at.
    let mut project = everything();
    if let LaneData::Audio(region) = &mut project.contents[1].lanes[0].data {
        region.file = "Samples/loop.wav".into();
        region.absolute_file = Some(r"\\server\share\loop.wav".into());
    }
    let decoded = std::path::absolute("/songs/old/Samples/loop.wav").unwrap_or_default();
    let from = decoded.clone();
    rebase_audio(&mut project, Path::new("/songs/old"), Path::new("/songs/old"), &move |_, _| Some(from.clone()));
    let LaneData::Audio(region) = &project.contents[1].lanes[0].data else { return };
    assert_eq!(region.file, "Samples/loop.wav");
    assert_eq!(region.absolute_file, Some(decoded.display().to_string()));
}

/// A sampler inside a device group plays its file as one on the track does: saving into
/// another folder moves its relative path too.
#[test]
fn a_grouped_sampler_s_path_is_moved_like_a_track_s() {
    let mut project = everything();
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.set_sample_file("Samples/pad.wav");
    let mut branch = Branch::new("Branch 1");
    branch.devices.push(sampler);
    project.channels[0].devices.push(Device::group("Group", DeviceGroup::with_branches(vec![branch])));
    let decoded = std::path::absolute("/songs/old/Samples/pad.wav").unwrap_or_default();
    let from = decoded.clone();
    rebase_audio(&mut project, Path::new("/songs/old"), Path::new("/songs/new"), &move |_, _| Some(from.clone()));
    let group = project.channels[0].devices.last().and_then(Device::as_group);
    let sampler = group.and_then(|g| g.branches.first()).and_then(|b| b.devices.first());
    assert_eq!(sampler.and_then(Device::sample_file), Some("../old/Samples/pad.wav"));
    assert_eq!(sampler.and_then(Device::sample_absolute_file), Some(decoded.display().to_string().as_str()));
}

#[test]
fn an_empty_audio_region_is_left_alone_by_rebase_audio() {
    // An empty audio clip has no file yet; saving elsewhere does not invent one.
    let mut project = everything();
    project.contents.push(ClipContent {
        linked: false,
        id: ContentId(900),
        name: "Audio clip".into(),
        length: 4.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(AudioRegion { ..AudioRegion::new("") }) }].into(),
        extensions: Extensions::default(),
        scale: None,
    });
    rebase_audio(&mut project, Path::new("/nowhere"), Path::new("/elsewhere"), &|_, _| None);
    let LaneData::Audio(region) = &project.contents[2].lanes[0].data else { return };
    assert_eq!(region.file, "", "the empty clip still names no file");
    assert!(region.absolute_file.is_none(), "no absolute path is invented either: {:?}", region.absolute_file);
}

#[test]
fn clip_scales_and_the_default_scale_survive_a_round_trip() {
    let mut project = everything();
    let d_dorian = Scale::new(2, ScaleMode::Dorian).unwrap();
    let f_sharp_blues = Scale::new(6, ScaleMode::Blues).unwrap();
    if let Some(content) = project.contents.first_mut() {
        content.scale = Some(d_dorian);
    }
    project.default_scale = Some(f_sharp_blues);
    let text = to_json(&project);
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["project"]["contents"][0]["scale"], json!({ "root": 2, "mode": "dorian" }));
    assert_eq!(written["project"]["default_scale"], json!({ "root": 6, "mode": "blues" }));
    // Only the content with a scale names one.
    assert_eq!(text.matches(r#""scale""#).count(), 1, "{text}");
    assert_eq!(from_json(&text), Ok(project));
    for mode in ScaleMode::ALL {
        let one = Project { default_scale: Scale::new(11, mode), ..Project::default() };
        assert_eq!(from_json(&to_json(&one)), Ok(one), "{mode:?}");
    }
}

#[test]
fn a_project_without_scales_is_written_as_before() {
    // No content has a scale and there is no default: neither key appears, so the file is the
    // one a version before scales wrote, and it reads back with none.
    let text = to_json(&everything());
    assert!(!text.contains(r#""scale""#) && !text.contains(r#""default_scale""#), "{text}");
    let read = from_json(&text).unwrap();
    assert!(read.default_scale.is_none() && read.contents.iter().all(|c| c.scale.is_none()));
}

#[test]
fn a_bad_scale_is_an_error_naming_where_it_is() {
    let with = |project: &str| from_json(&format!(r#"{{ "format": "suhina", "version": 1, "project": {project} }}"#));
    let content =
        |scale: &str| format!(r#"{{ "contents": [ {{ "id": 1, "length": 4, "lanes": [], "scale": {scale} }} ] }}"#);
    for (bad, says) in [
        (content(r#"{ "root": 12, "mode": "major" }"#), "project.contents[0].scale.root: expected 0 to 11, got 12"),
        (content(r#"{ "root": -1, "mode": "major" }"#), "project.contents[0].scale.root"),
        (content(r#"{ "root": "C", "mode": "major" }"#), "project.contents[0].scale.root"),
        (content(r#"{ "mode": "major" }"#), "project.contents[0].scale.root"),
        (content(r#"{ "root": 0, "mode": "Major" }"#), r#"project.contents[0].scale.mode: unknown scale mode "Major""#),
        (content(r#"{ "root": 0, "mode": "wholeTone" }"#), "unknown scale mode"),
        (content(r#"{ "root": 0 }"#), "project.contents[0].scale.mode"),
        (content(r#"{ "root": 0, "mode": 3 }"#), "project.contents[0].scale.mode"),
        (content(r#""C major""#), "project.contents[0].scale: expected an object"),
        (r#"{ "default_scale": { "root": 99999999999, "mode": "minor" } }"#.to_string(), "project.default_scale.root"),
        (r#"{ "default_scale": [0, "minor"] }"#.to_string(), "project.default_scale: expected an object"),
    ] {
        match with(&bad) {
            Err(e) => assert!(e.0.contains(says), "{bad}: {e}"),
            Ok(_) => panic!("{bad} was read"),
        }
    }
    // `null` is the same as no scale.
    let read = with(&content("null")).unwrap();
    assert_eq!(read.contents.first().and_then(|c| c.scale), None);
}

/// `project` as text with the ids of its lanes, clips and scenes and its `next_id` taken out: a
/// file written before ids. Tracks, channels and contents keep theirs.
fn without_ids(project: &Project) -> String {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("id");
                map.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    // A device's own id, not its parameters' or its kind's.
    fn strip_devices(devices: &mut Value) {
        for device in devices.as_array_mut().into_iter().flatten() {
            device.as_object_mut().map(|d| d.remove("id"));
            strip(&mut device["automation"]);
            for branch in device["kind"]["branches"].as_array_mut().into_iter().flatten() {
                strip_devices(&mut branch["devices"]);
            }
        }
    }
    let mut file: Value = serde_json::from_str(&to_json(project)).unwrap();
    strip(&mut file["project"]["arrangement"]);
    strip(&mut file["project"]["launcher"]);
    strip(&mut file["project"]["transport"]);
    for channel in file["project"]["channels"].as_array_mut().into_iter().flatten() {
        strip(&mut channel["automation"]);
        strip_devices(&mut channel["devices"]);
    }
    file["project"].as_object_mut().unwrap().remove("next_id");
    file.to_string()
}

/// The first clip of the first arrangement lane of a project file.
fn first_clip(file: &mut Value) -> &mut Value {
    &mut file["project"]["arrangement"]["lanes"][0]["clips"][0]
}

#[test]
fn lanes_clips_and_scenes_keep_their_ids_through_a_round_trip() {
    let project = everything();
    let written: Value = serde_json::from_str(&to_json(&project)).unwrap();
    let lane = &written["project"]["arrangement"]["lanes"][0];
    assert_eq!(lane["id"], json!(project.arrangement.lanes[0].id.0));
    assert_eq!(lane["clips"][0]["id"], json!(project.arrangement.lanes[0].clips[0].id.0));
    assert_eq!(written["project"]["launcher"]["scenes"][1]["id"], json!(project.launcher.scenes[1].id.0));
    assert_eq!(written["project"]["next_id"], json!(project.next_id));

    // Ids chosen by hand, out of order and with gaps, stay as they are.
    let mut chosen = everything();
    chosen.arrangement.lanes[0].clips[0].id = ClipId(900);
    chosen.launcher.scenes[0].id = SceneId(40);
    chosen.next_id = 901;
    assert_eq!(from_json(&to_json(&chosen)), Ok(chosen));
}

#[test]
fn a_file_without_ids_gives_them_in_document_order_and_always_the_same() {
    let project = everything();
    let old = without_ids(&project);
    assert!(!old.contains("next_id"), "{old}");
    let read = from_json(&old).unwrap();
    assert_eq!(read, project, "everything() got its ids in document order, as the reader gives them");
    assert_eq!(from_json(&old).unwrap(), read, "the same file reads with the same ids every time");
    let lanes: Vec<u32> = read.arrangement.lanes.iter().map(|l| l.id.0).collect();
    let first_clips: Vec<u32> = read.arrangement.lanes[0].clips.iter().map(|c| c.id.0).collect();
    assert_eq!(lanes[0], 1);
    assert_eq!(first_clips.first(), Some(&2), "a lane's clips follow the lane");

    // The lane's two clips written the other way round, in a file without ids: ids come from
    // where things are written, so each place keeps its id and the clips swap them. The objects
    // after them (the scenes) keep theirs.
    let mut moved: Value = serde_json::from_str(&old).unwrap();
    let clips = moved["project"]["arrangement"]["lanes"][0]["clips"].as_array_mut().unwrap();
    assert_eq!(clips.len(), 2, "everything() has two clips on its first lane");
    clips.reverse();
    let moved = from_json(&moved.to_string()).unwrap();
    let (before, after) = (&read.arrangement.lanes[0].clips, &moved.arrangement.lanes[0].clips);
    assert_eq!((after[0].id, after[1].id), (before[0].id, before[1].id), "ids follow the places");
    assert_eq!((after[0].start, after[1].start), (before[1].start, before[0].start), "the clips swapped");
    assert_eq!(moved.launcher.scenes, read.launcher.scenes, "the scenes after the lanes keep their ids");
}

#[test]
fn an_object_without_an_id_in_a_file_with_ids_gets_one_after_them() {
    let mut file: Value = serde_json::from_str(&to_json(&everything())).unwrap();
    let next = file["project"]["next_id"].as_u64().unwrap();
    file["project"]["launcher"]["scenes"][0].as_object_mut().unwrap().remove("id");
    let read = from_json(&file.to_string()).unwrap();
    assert_eq!(u64::from(read.launcher.scenes[0].id.0), next, "the next id, not one of the others");
    assert_eq!(u64::from(read.next_id), next + 1);
    assert_eq!(read.validate(), Ok(()));

    // A next_id that falls behind the ids in use moves past them, so no new object repeats one.
    file["project"]["next_id"] = json!(1);
    let read = from_json(&file.to_string()).unwrap();
    assert!(read.next_id > read.max_object_id());
}

#[test]
fn bad_ids_are_errors_not_crashes() {
    let good: Value = serde_json::from_str(&to_json(&everything())).unwrap();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut file = good.clone();
        change(&mut file);
        from_json(&file.to_string())
    };
    let clip = first_clip;
    let refused = |result: Result<Project, ProjectFileError>, says: &str| match result {
        Err(e) => assert!(e.0.contains(says), "{e} should say {says:?}"),
        Ok(_) => panic!("a file with a bad id was read; it should say {says:?}"),
    };

    // The same id twice: two clips, two scenes, two lanes.
    let other = good["project"]["arrangement"]["lanes"][0]["clips"][1]["id"].clone();
    refused(with(&|f| clip(f)["id"] = other.clone()), "is used twice");
    let scene = good["project"]["launcher"]["scenes"][0]["id"].clone();
    refused(with(&|f| f["project"]["launcher"]["scenes"][1]["id"] = scene.clone()), "scene id");
    let lane = good["project"]["arrangement"]["lanes"][0]["id"].clone();
    refused(with(&|f| f["project"]["arrangement"]["lanes"][1]["id"] = lane.clone()), "lane id");
    // A slot's clip shares the counter with the arrangement's.
    let launched = good["project"]["launcher"]["columns"][0]["slots"][0]["clip"]["id"].clone();
    refused(with(&|f| clip(f)["id"] = launched.clone()), "is used twice");
    // Lanes, clips and scenes share the counter: a clip with a lane's id is refused too.
    refused(with(&|f| clip(f)["id"] = lane.clone()), "by a clip, a lane or a scene at once");

    // 0 is no id, and the largest value is never one.
    refused(with(&|f| clip(f)["id"] = json!(0)), "clips[0].id");
    refused(with(&|f| f["project"]["launcher"]["scenes"][0]["id"] = json!(u32::MAX)), "scenes[0].id");
    for bad in [json!(-1), json!(1.5), json!("7"), json!(u64::from(u32::MAX) + 1), json!([1])] {
        refused(with(&|f| clip(f)["id"] = bad.clone()), "clips[0].id");
    }

    // A counter beyond u32, or one too near the end to give the objects without ids theirs.
    refused(with(&|f| f["project"]["next_id"] = json!(u64::from(u32::MAX) + 1)), "next_id");
    refused(with(&|f| f["project"]["next_id"] = json!(-3)), "next_id");
    refused(
        with(&|f| {
            f["project"]["next_id"] = json!(u32::MAX);
            clip(f).as_object_mut().unwrap().remove("id");
        }),
        "every object id",
    );
    // The largest id there is opens, and the project then says it can name nothing new.
    let mut full = with(&|f| clip(f)["id"] = json!(u32::MAX - 1)).unwrap();
    assert_eq!(full.next_id, u32::MAX);
    assert_eq!(full.new_clip_id(), Err(suhina_model::IdsExhausted));
}

/// A channel whose chain holds a device group with two branches, one holding a nested group,
/// mapped macros and extensions on the group and a branch.
fn with_a_group() -> Project {
    let ext = Extensions(vec![Extension { format: "als".into(), key: "Rack".into(), data: vec![9, 8] }]);
    let compressor = Device::new("Compressor", DeviceKind::Builtin("compressor".into()));
    let mut inner = Device::group("Inner", DeviceGroup::default());
    if let Some(g) = inner.as_group_mut() {
        g.branches[0].devices.push(Device {
            state: Some(vec![1, 2, 3].into()),
            ..Device::new("Synth", DeviceKind::Clap { id: "com.example.synth".into() })
        });
    }
    let branches = vec![
        Branch { name: "Dry".into(), ..Branch::new("") },
        Branch {
            name: "Crushed".into(),
            volume: 0.5,
            pan: -0.25,
            mute: true,
            solo: true,
            devices: vec![compressor, inner],
            extensions: ext.clone(),
            ..Branch::new("")
        },
    ];
    let mut group = DeviceGroup::with_branches(branches);
    group.macros[0].name = "Crush".into();
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(0),
        param: "threshold".into(),
        min: 0.8,
        max: 0.2,
        legacy_controls: false,
    });
    group.macros[1].mappings.push(MacroMapping {
        device: MappedDevice::Nth(1),
        param: "macro.1".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    let mut device = Device::group("Parallel crush", group);
    device.params = vec![DeviceParam::new("mix", 0.75), DeviceParam::new("macro.1", 0.4)];
    device.extensions = ext;
    let mut channel = Channel::new(ChannelId(1), "Drums");
    channel.devices = vec![Device::new("EQ", DeviceKind::Builtin("dj-eq".into())), device];
    Project { channels: vec![channel], ..Project::default() }
}

#[test]
fn a_device_group_survives_a_round_trip() {
    let mut project = with_a_group();
    project.assign_ids().unwrap();
    // From version 7 a mapping names its device by id.
    let group = project.channels[0].devices[1].as_group().unwrap();
    let compressor = group.branches[1].devices[0].id;
    assert_eq!(group.macros[0].mappings[0].device, MappedDevice::Id(compressor));
    let written: serde_json::Value = serde_json::from_str(&to_json(&project)).unwrap();
    let macros = &written["project"]["channels"][0]["devices"][1]["kind"]["macros"];
    assert_eq!(macros[0]["mappings"][0]["device"], compressor.0);
    assert_eq!(from_json(&to_json(&project)), Ok(project));
}

/// A project written before its devices have ids (built by hand, not through a session) still
/// opens: a mapping whose device has no id is written by its path, which every version reads.
#[test]
fn a_drum_kit_survives_a_round_trip() {
    let pads: Vec<Branch> = (0..128)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            pad.choke = u8::from(i == 1);
            pad
        })
        .collect();
    let mut kit = Device::drum_kit("Kit", pads);
    if let Some(group) = kit.as_group_mut() {
        group.branches[1].velocity_low = 20;
        group.branches[1].velocity_high = 100;
        group.branches[2].key_high = 4;
        group.branches[2].devices = vec![
            Device::new("Pitch", DeviceKind::Builtin("pitch".into())),
            Device::new("FM Synth", DeviceKind::Builtin("fm-synth".into())),
        ];
        let layers = DeviceGroup::with_branches(vec![
            Branch {
                devices: vec![Device::new("Sampler", DeviceKind::Builtin("sampler".into()))],
                ..Branch::new("Pad 4")
            },
            Branch {
                devices: vec![Device::new("FM Synth", DeviceKind::Builtin("fm-synth".into()))],
                ..Branch::new("Pad 5")
            },
        ]);
        group.branches[3].devices = vec![Device::group("Layers", layers)];
    }
    let mut channel = Channel::new(ChannelId(1), "Drums");
    channel.devices = vec![kit];
    let mut project = Project { channels: vec![channel], ..Project::default() };
    project.assign_ids().unwrap();
    assert_eq!(project.validate(), Ok(()));
    let written = to_json(&project);
    let root: serde_json::Value = serde_json::from_str(&written).unwrap();
    let kind = &root["project"]["channels"][0]["devices"][0]["kind"];
    assert_eq!(kind["drum_kit"], serde_json::json!(true));
    assert_eq!(kind["branches"][1]["velocity_low"], serde_json::json!(20));
    assert_eq!(kind["branches"][1]["velocity_high"], serde_json::json!(100));
    assert_eq!(kind["branches"][2]["key_high"], serde_json::json!(4));
    assert_eq!(kind["branches"][0]["key_low"], serde_json::Value::Null, "0 is the default, left out");
    assert_eq!(kind["branches"][0]["key_high"], serde_json::json!(0));
    assert_eq!(kind["branches"][0]["choke"], serde_json::Value::Null);
    assert_eq!(kind["branches"][1]["choke"], serde_json::json!(1));
    assert_eq!(kind["branches"][2]["devices"][0]["name"], serde_json::json!("Pitch"));
    assert_eq!(kind["branches"][2]["devices"][1]["name"], serde_json::json!("FM Synth"));
    assert_eq!(kind["branches"][3]["devices"][0]["kind"]["type"], serde_json::json!("group"));
    assert_eq!(kind["branches"][3]["devices"][0]["kind"]["branches"].as_array().unwrap().len(), 2);
    assert_eq!(from_json(&written), Ok(project));
}

#[test]
fn a_drum_kit_preset_round_trips_and_refuses_a_bad_device() {
    let pads: Vec<Branch> = (0..128)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            pad.choke = u8::from(i == 1);
            pad
        })
        .collect();
    let kit = Device::drum_kit("Kit", pads);
    let bytes = group_preset_json(&kit, "My Kit").unwrap();
    let root: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(root["format"], GROUP_PRESET_FORMAT);
    assert_eq!(root["version"], GROUP_PRESET_VERSION);
    assert_eq!(root["name"], "My Kit");
    assert_eq!(read_group_preset(&bytes), Ok(Some(GroupPreset { name: "My Kit".into(), device: kit.copied() })));
    // Another preset format, and a voice bank that is not JSON, are left to their readers.
    assert_eq!(read_group_preset(br#"{ "format": "suhina-preset", "version": 1 }"#), Ok(None));
    assert_eq!(read_group_preset(b"\xf0\x43\x00\x09\x20\x00\xf7"), Ok(None));
    // A kit without its 128 pads, a preset without its name, and an oversized group preset, are refused.
    let bad = br#"{ "format": "suhina-device-group", "version": 1, "name": "Kit", "device": { "name": "Kit", "kind": { "type": "group", "branches": [], "macros": [], "drum_kit": true } } }"#;
    assert!(read_group_preset(bad).is_err());
    let unnamed = br#"{ "format": "suhina-device-group", "version": 1, "name": "  ", "device": { "name": "Kit", "kind": { "type": "group", "branches": [], "macros": [], "drum_kit": true } } }"#;
    assert!(read_group_preset(unnamed).is_err());
    let mut huge = bytes.clone();
    huge.resize(MAX_GROUP_PRESET_BYTES, b' ');
    assert!(read_group_preset(&huge).is_ok(), "the cap itself is allowed");
    huge.push(b' ');
    assert!(read_group_preset(&huge).is_err(), "one byte past the cap is refused");
    // An over-limit macro is refused before its path-form mappings are resolved.
    let mut over: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    over["device"]["kind"]["macros"][0]["mappings"] = (0..=suhina_model::MAX_MACRO_MAPPINGS)
        .map(|_| serde_json::json!({ "device": [0, 0], "param": "gain" }))
        .collect();
    assert!(read_group_preset(&serde_json::to_vec(&over).unwrap()).is_err());
}

/// A drum kit preset saved before version 2 keeps its bowed-string devices' old articulation and
/// harmonic choices on the compact controls; macro mappings saved with it stay on the old scale.
/// A new preset writes version 2 and reads its compact values back unchanged.
#[test]
fn a_drum_kit_preset_before_version_2_takes_the_compact_string_controls() {
    let pads: Vec<Branch> = (0..suhina_model::MAX_DRUM_PADS)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            if i == 0 {
                let mut violin = Device::new("Violin", DeviceKind::Builtin("violin".into()));
                violin.params = vec![
                    suhina_model::DeviceParam::new("articulation", 2.0),
                    suhina_model::DeviceParam::new("harmonic", 4.0),
                ];
                pad.devices.push(violin);
            }
            pad
        })
        .collect();
    let mut kit = Device::drum_kit("Kit", pads);
    if let Some(group) = kit.as_group_mut() {
        group.macros[0].mappings.push(MacroMapping {
            device: MappedDevice::Nth(0),
            param: "articulation".into(),
            min: 0.0,
            max: 1.0,
            legacy_controls: false,
        });
    }
    let bytes = group_preset_json(&kit, "Old Kit").unwrap();
    let mut old: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(old["version"], GROUP_PRESET_VERSION);
    old["version"] = serde_json::json!(1);
    let read = read_group_preset(&serde_json::to_vec(&old).unwrap()).unwrap().unwrap().device;
    let violin = &read.as_group().unwrap().branches[0].devices[0];
    let value = |id: &str| violin.params.iter().find(|p| p.id == id).map(|p| p.value);
    assert_eq!((value("articulation"), value("harmonic")), (Some(1.0), Some(1.0)), "Martele and harmonics on");
    assert!(read.as_group().unwrap().macros[0].mappings[0].legacy_controls);
    // Saving the migrated kit writes version 2 with the legacy mapping marker, and reloading keeps it.
    let saved = group_preset_json(&read, "Migrated").unwrap();
    let root: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(root["version"], GROUP_PRESET_VERSION);
    assert_eq!(root.pointer("/device/kind/macros/0/mappings/0/legacy_controls"), Some(&serde_json::json!(true)));
    assert_eq!(read_group_preset(&saved).unwrap().unwrap().device, read);
    // A new kit with Spiccato and Harmonic on keeps those compact values through save and reload.
    let mut current = read.clone();
    if let Some(group) = current.as_group_mut() {
        let violin = &mut group.branches[0].devices[0];
        violin.params =
            vec![suhina_model::DeviceParam::new("articulation", 2.0), suhina_model::DeviceParam::new("harmonic", 1.0)];
    }
    let saved = group_preset_json(&current, "Current").unwrap();
    let reloaded = read_group_preset(&saved).unwrap().unwrap().device;
    let value = |id: &str| {
        reloaded.as_group().unwrap().branches[0].devices[0].params.iter().find(|p| p.id == id).map(|p| p.value)
    };
    assert_eq!((value("articulation"), value("harmonic")), (Some(2.0), Some(1.0)), "Spiccato and Harmonic on");
}

#[test]
fn a_kit_preset_strips_sidechain_keys_and_refuses_instruments_in_returns() {
    let pads: Vec<Branch> = (0..suhina_model::MAX_DRUM_PADS)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            if i == 0 {
                let mut device = Device::new("Utility", DeviceKind::Builtin("utility".into()));
                device.inputs = vec![suhina_model::DeviceInput {
                    port: "key".into(),
                    source: suhina_model::SignalPoint::Channel {
                        channel: ChannelId(1),
                        tap: suhina_model::TapPoint::PostFx,
                    },
                    gain: 1.0,
                    enabled: true,
                }];
                pad.devices.push(device);
            }
            pad
        })
        .collect();
    let mut kit = Device::drum_kit("Kit", pads);
    let bytes = group_preset_json(&kit, "With Key").unwrap();
    let root: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(root["device"]["kind"]["branches"][0]["devices"][0].get("inputs").is_none());
    let mut expected = kit.copied();
    suhina_model::visit_devices_mut(std::slice::from_mut(&mut expected), &mut |inner| inner.inputs.clear());
    assert_eq!(read_group_preset(&bytes).unwrap().unwrap().device, expected);
    assert!(kit.as_group_mut().is_some_and(|group| group.branches[0].devices[0].inputs.len() == 1));

    // A preset carrying a sidechain key still reads without one.
    let mut with_key = root.clone();
    with_key["device"]["kind"]["branches"][0]["devices"][0]["inputs"] = serde_json::json!([{
        "port": "key", "source": { "channel": 1, "tap": "postFx" }, "gain": 1.0
    }]);
    assert_eq!(read_group_preset(&serde_json::to_vec(&with_key).unwrap()).unwrap().unwrap().device, expected);

    // A return may hold effects only: a built-in Sampler is refused on reading and in a project.
    let mut pads: Vec<Branch> =
        (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].sends = vec![0.5];
    let mut bad = Device::drum_kit("Kit", pads);
    if let Some(group) = bad.as_group_mut() {
        group.returns.push(suhina_model::ReturnChain {
            devices: vec![Device::new("Sampler", DeviceKind::Builtin("sampler".into()))],
            ..suhina_model::ReturnChain::new("Return 1")
        });
    }
    let bad_bytes = group_preset_json(&bad, "Bad Return").unwrap();
    assert!(read_group_preset(&bad_bytes).is_err());
    let mut channel = Channel::new(ChannelId(1), "Drums");
    channel.devices = vec![bad];
    let project = Project { channels: vec![channel], ..Project::default() };
    assert!(from_json(&to_json(&project)).is_err());
}

/// A stored graph's role counts on a return whatever else its text holds: a key no reader knows
/// does not let an instrument through.
#[test]
fn a_kit_return_reads_the_role_of_a_graph_with_an_unknown_key() {
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, NodeKind};
    let mut effect = DeviceGraph::new("org.test.through", "Through", DeviceRole::Effect);
    effect.nodes = vec![Node::audio_input("in"), Node::audio_output("out")];
    effect.connections = vec![Connection::new("in", "out")];
    let mut instrument = DeviceGraph::new("org.test.gate", "Gate", DeviceRole::Instrument);
    instrument.nodes = vec![Node::new("gate", NodeKind::MidiGate), Node::audio_output("out")];
    instrument.connections = vec![Connection::new("gate", "out")];
    for (graph, accepted) in [(effect, true), (instrument, false)] {
        let mut device = Device::new(&graph.name, DeviceKind::Sd);
        let text = graph.to_sd().unwrap().replacen('{', r#"{"smoothing":1e400,"#, 1);
        device.state = Some(text.into_bytes().into());
        assert_eq!(return_device_is_effect(&device), accepted, "{}", graph.name);
    }
}

#[test]
fn a_kit_return_accepts_an_effect_plugin_and_refuses_an_instrument_plugin() {
    let pads: Vec<Branch> =
        (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    let mut kit = Device::drum_kit("Kit", pads);
    let effect = Device::new("Verb", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    if let Some(group) = kit.as_group_mut() {
        group
            .returns
            .push(suhina_model::ReturnChain { devices: vec![effect], ..suhina_model::ReturnChain::new("Hall") });
    }
    let bytes = group_preset_json(&kit, "Verb Return").unwrap();
    let read = read_group_preset(&bytes).unwrap().unwrap().device;
    assert_eq!(read.as_group().unwrap().returns[0].devices[0].name, "Verb");
    let mut channel = Channel::new(ChannelId(1), "Drums");
    channel.devices = vec![kit];
    let project = Project { channels: vec![channel], ..Project::default() };
    assert!(from_json(&to_json(&project)).is_ok(), "a project round-trips an effect plug-in in a return");

    let mut bad = Device::drum_kit(
        "Kit",
        (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect(),
    );
    let mut instrument = Device::new("Synth", DeviceKind::Clap { id: "com.example.synth".into() });
    instrument.mark_external_instrument();
    if let Some(group) = bad.as_group_mut() {
        group
            .returns
            .push(suhina_model::ReturnChain { devices: vec![instrument], ..suhina_model::ReturnChain::new("Hall") });
    }
    let bytes = group_preset_json(&bad, "Bad Return").unwrap();
    assert!(read_group_preset(&bytes).is_err(), "a return refuses an instrument plug-in");
}

#[test]
fn a_group_preset_refuses_a_bad_kit_or_name() {
    let one_pad = Device::drum_kit("Kit", vec![Branch::pad("Pad 1", 0)]);
    assert!(group_preset_json(&one_pad, "Kit").is_err(), "a kit has 128 pads");
    let pads = (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    let kit = Device::drum_kit("Kit", pads);
    assert!(group_preset_json(&kit, "  ").is_err(), "a preset has a name");
}

#[test]
fn a_group_preset_over_the_cap_is_refused_when_it_is_written() {
    let pads = (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    let mut kit = Device::drum_kit("Kit", pads);
    // A state this large would be a preset its own reader refuses: base64 grows it past the cap.
    kit.state = Some(vec![0; MAX_GROUP_PRESET_BYTES * 3 / 4 + 1].into());
    assert!(group_preset_json(&kit, "Huge").is_err());
}

#[test]
fn a_branch_range_that_does_not_read_is_an_error() {
    let with = |range: &str| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": 27, "project": {{ "channels": [ {{ "id": 1, "devices": [ {{ "id": 1, "kind": {{ "type": "group",
              "branches": [ {{ "name": "Pad 1", {range}, "devices": [] }} ],
              "macros": [ {{}}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}} ] }} }} ] }} ] }} }}"#
        ))
        .map(|_| ())
    };
    assert!(with(r#""key_low": 60, "key_high": 40"#).is_err());
    assert!(with(r#""key_low": 0, "key_high": 200"#).is_err());
    assert!(with(r#""velocity_low": 0"#).is_err());
    assert!(with(r#""velocity_low": 100, "velocity_high": 20"#).is_err());
    assert!(with(r#""choke": 17"#).is_err());
    assert!(with(r#""key_low": 60, "key_high": 60"#).is_ok());
}

#[test]
fn a_mapping_to_a_device_with_no_id_is_written_by_its_path() {
    let project = with_a_group();
    let written: serde_json::Value = serde_json::from_str(&to_json(&project)).unwrap();
    let macros = &written["project"]["channels"][0]["devices"][1]["kind"]["macros"];
    assert_eq!(macros[0]["mappings"][0]["device"], serde_json::json!([1, 0]));
    assert_eq!(macros[1]["mappings"][0]["device"], serde_json::json!([1, 1]));
    let read = from_json(&to_json(&project)).expect("the file opens");
    let group = read.channels[0].devices[1].as_group().unwrap();
    let compressor = group.branches[1].devices[0].id;
    let mapped = group.macros[0].mappings[0].device;
    assert!(
        mapped == MappedDevice::Nth(0) || compressor.is_some() && mapped == MappedDevice::Id(compressor),
        "{mapped:?}"
    );
}

#[test]
fn a_mapping_to_a_place_or_an_id_with_no_device_is_an_error() {
    let with = |device: &str| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": 7, "project": {{ "channels": [ {{ "id": 1, "devices": [ {{ "id": 1, "kind": {{ "type": "group",
              "branches": [ {{ "devices": [ {{ "id": 2, "kind": {{ "type": "builtin", "id": "utility" }} }} ] }} ],
              "macros": [ {{ "mappings": [ {{ "device": {device}, "param": "gain" }} ] }}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}} ] }} }} ] }} ] }} }}"#
        ))
    };
    assert!(with("2").is_ok());
    assert!(with("[0, 0]").is_ok(), "a path, as before version 7");
    assert!(with("[0, 1]").is_err());
    assert!(with("0").is_err());
    assert!(with("9").is_err(), "no device inside the group has id 9");
}

/// Every feature at once: [`everything`] with [`with_a_group`]'s device group on its first
/// channel. A field added to the model is added here too, so the shape test below sees it.
fn every_feature() -> Project {
    let mut project = everything();
    // Version 17: the crossfader and one track's side.
    project.crossfader = Crossfader(0.25);
    project.tracks[0].crossfade_assign = CrossfadeAssign::B;
    // Version 20: one frozen track.
    project.tracks[0].frozen = true;
    project.channels[0].devices.extend(with_a_group().channels[0].devices.clone());
    // Version 4: take lanes (#909).
    let lane = project.arrangement.lanes.iter().find(|l| l.track.is_some() && !l.clips.is_empty()).unwrap();
    let (track, clip) = (lane.track.unwrap(), lane.clips[0].clone());
    project.arrangement.takes =
        vec![TakeLane { track, name: "Take 1".into(), clips: vec![Clip { id: ClipId::NONE, ..clip }], color: None }];
    let mut sample_edits = b"SSE1".to_vec();
    sample_edits.extend_from_slice(&1u32.to_le_bytes());
    sample_edits.extend_from_slice(&0.3f64.to_le_bytes());
    sample_edits.push(2);
    sample_edits.extend_from_slice(&1i64.to_le_bytes());
    project.channels[0].devices[0].set_sample_edit_data(sample_edits).unwrap();
    // Version 26: a built-in device's controller-dial parameter map extension.
    project.channels[0].devices[0].set_parameter_map(&["volume".into(), "filter_freq".into()]).unwrap();
    project.channels[0].devices[0].save_parameter_map_config("Live", &["filter_freq".into(), "volume".into()]).unwrap();
    // Version 36: the name a device had before a preset named it.
    project.channels[0].devices[0].set_preset_of("FM Synth");
    // Version 11: a clip's own swing (#1221).
    project.arrangement.lanes[0].clips[0].swing = ClipSwing { amount: 0.6, own: true };
    // Version 13: a note's velocity range (#1282).
    if let Some(LaneData::Notes(notes)) = project.contents[0].lanes.first_mut().map(|l| &mut l.data)
        && let Some(note) = notes.get_mut(0)
    {
        note.velocity_range = 20;
    }
    // Version 14: linked copies, the cosine fade shape and a device's key (sidechain).
    project.contents[0].linked = true;
    let key_source = project.channels.iter().map(|c| c.id).find(|id| *id != project.channels[0].id).unwrap();
    project.channels[0].devices[0].inputs =
        vec![DeviceInput { gain: 0.5, ..DeviceInput::key(key_source, TapPoint::PostFader) }];
    project.arrangement.lanes[0].clips[0].fade_out_curve = FadeCurve { shape: FadeShape::Cosine, curve: 0.25 };
    // Version 15: a presentation folder and a placeholder instrument as fields (#1416).
    let folder = TrackId(project.tracks.iter().map(|t| t.id.0).max().unwrap_or(0) + 1);
    project.tracks.push(Track { folder: true, ..Track::new(folder, "Folder") });
    let mut placeholder =
        Device::new("Lost synth", DeviceKind::Foreign { format: "flp".into(), id: "Lost synth".into() });
    placeholder.mark_missing_instrument();
    project.channels[0].devices.push(placeholder);
    // Version 19: an EQ whose band 1 is a 96 dB/octave low cut, its type moved by a lane.
    let mut eq = Device::new("Cut EQ", DeviceKind::Builtin("eq".into()));
    eq.params = vec![DeviceParam::new("a1Type", 0.0), DeviceParam::new("a1Slope", 8.0)];
    let mut lane = AutomationLane::new("a1Type");
    lane.insert(AutomationPoint::new(0.0, 0.0));
    lane.insert(AutomationPoint::new(8.0, 2.0));
    eq.automation.push(lane);
    project.channels[0].devices.push(eq);
    // Version 25: a note's expression curves (#928).
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(0)) {
        *note.expression_mut() = curves();
    }
    // Version 27: a drum kit with 128 pads, each on its own key, a velocity range and a choke
    // group.
    let pads: Vec<Branch> = (0..128)
        .map(|i| {
            let key = i as u8;
            let mut pad = Branch::pad(format!("Pad {}", i + 1), key);
            pad.choke = u8::from(i % 2 == 1);
            pad
        })
        .collect();
    let mut kit = Device::drum_kit("Kit", pads);
    if let Some(group) = kit.as_group_mut() {
        group.branches[1].velocity_low = 20;
        group.branches[1].velocity_high = 100;
        group.branches[2].key_high = 4;
        group.branches[0].devices.push(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    }
    project.channels[0].devices.push(kit);
    // Version 31: an LFO device and one modulation mapping of its channel's FM Synth.
    project.channels[1].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let mut project = renumbered(project);
    // Version 18: a device folded to a strip (#1082).
    project.collapsed_devices = vec![project.channels[0].devices[0].id];
    // Version 29: plug-in parameters left out of its generated panel, and one drawn as a knob.
    // The channel's second device is its VST3 "Verb", not the device group on channel 1.
    project.channels[1].devices[1].hidden_params = vec![2, 94];
    project.channels[1].devices[1].knob_params = vec![3];
    // Version 34: the selected VST2 build.
    let DeviceKind::Vst2 { inputs, .. } = &mut project.channels[1].devices[4].kind else { panic!() };
    *inputs = Some(Vst2Inputs::Mono);
    // Version 37: a bus, and tracks in the order they are in.
    let bus = TrackId(project.tracks.iter().map(|t| t.id.0).max().unwrap_or(0) + 1);
    let channel = ChannelId(project.channels.iter().map(|c| c.id.0).max().unwrap_or(0) + 1);
    project.channels.push(Channel { role: ChannelRole::Submix, ..Channel::new(channel, "Bus") });
    project.tracks.push(Track { channel: Some(channel), bus: true, ..Track::new(bus, "Bus") });
    project.returns_last();
    let source = project.channels[1].devices.iter().find(|d| d.name == "LFO").unwrap().id;
    let target = project.channels[1].devices.iter().find(|d| d.name == "FM").unwrap().id;
    project.modulations =
        vec![ModulationMapping { source, target, slot: 1, param: "volume".into(), min: 0.1, max: 0.9, bipolar: true }];
    project
}

/// `project`, an [`every_feature`], as a file without buses holds it: they came with version
/// 37 (docs/spec/buses.md), and with them the order of the tracks, which older files hold as
/// they were made.
fn without_buses(project: &mut Project) {
    let bus = project.tracks.iter().find(|t| t.bus).and_then(|t| t.channel);
    project.channels.retain(|c| Some(c.id) != bus);
    project.tracks.retain(|t| !t.bus);
    project.tracks.sort_by_key(|t| t.id.0);
}

/// A bus is refused when it is not one: without a channel or on another kind, with a track
/// inside it, or with a clip (docs/spec/buses.md › In the project file).
#[test]
fn a_damaged_bus_refuses_the_file() {
    let read = |bus: &str, more_tracks: &str, more: &str| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": {VERSION}, "project": {{
                "channels": [ {{ "id": 1, "role": "submix" }}, {{ "id": 2, "role": "regular" }}, {{ "id": 3, "role": "submix" }} ],
                "tracks": [ {{ "id": 1, "name": "Bus", "bus": true{bus} }}, {{ "id": 3, "name": "Group", "channel": 3 }}{more_tracks} ]{more} }} }}"#
        ))
    };
    assert!(read(r#", "channel": 1, "parent": 3"#, "", "").is_ok(), "in a group is fine");
    let fine = read(r#", "channel": 1"#, "", "").expect("a bus on a submix channel");
    // Where the file has it.
    assert_eq!(fine.tracks.iter().map(|t| (t.id.0, t.bus)).collect::<Vec<_>>(), [(1, true), (3, false)]);
    let clip = r#", "contents": [ { "id": 1, "length": 4 } ],
        "arrangement": { "lanes": [ { "id": 1, "track": 1, "clips": [ { "id": 2, "content": 1, "start": 0, "length": 4 } ] } ] }"#;
    for (why, file) in [
        ("no channel", read("", "", "")),
        ("a regular channel", read(r#", "channel": 2"#, "", "")),
        (
            "a track inside",
            read(r#", "channel": 1"#, r#", { "id": 2, "name": "Bass", "channel": 2, "parent": 1 }"#, ""),
        ),
        ("a clip", read(r#", "channel": 1"#, "", clip)),
    ] {
        let error = file.expect_err(why).to_string();
        assert!(error.contains("is a bus"), "{why}: {error}");
    }
    assert!(read(r#", "channel": 1, "bus": 1"#, "", "").is_err(), "bus is true or false");
}

/// The test builds of buses called their files version 32, 33 and then 35, as three versions
/// without buses are called: one that holds a bus is read as it was written, and one without as every older file is.
#[test]
fn a_test_builds_file_with_a_bus_keeps_its_order_and_its_sends() {
    let read = |version: u64, bus: &str| {
        let project = from_json(&format!(
            r#"{{ "format": "suhina", "version": {version}, "project": {{
                "channels": [ {{ "id": 1, "role": "effect" }}, {{ "id": 2, "role": "submix" }},
                    {{ "id": 3, "role": "regular", "sends": [ {{ "target": 1, "level": 0 }} ] }} ],
                "tracks": [ {{ "id": 1, "name": "FX", "channel": 1 }}, {{ "id": 2, "name": "Sum", "channel": 2{bus} }},
                    {{ "id": 3, "name": "Bass", "channel": 3 }} ] }} }}"#
        ))
        .expect("the file reads");
        let order: Vec<u32> = project.tracks.iter().map(|t| t.id.0).collect();
        (order, project.channels[2].sends.len())
    };
    for version in [32, 33, 35] {
        assert_eq!(read(version, r#", "bus": true"#), (vec![1, 2, 3], 1), "version {version}");
        assert_eq!(read(version, ""), (vec![2, 3, 1], 0), "version {version}");
    }
}

/// An FX track put among the other tracks is so when the file is read again, and only it says so.
#[test]
fn an_fx_track_among_the_tracks_is_read_as_it_was_written() {
    let mut project = every_feature();
    project.tracks[0].among_tracks = true;
    let text = to_json(&project);
    assert_eq!(text.matches("among_tracks").count(), 1);
    let read = from_json(&text).unwrap();
    assert!(read.tracks[0].among_tracks && read.tracks.iter().skip(1).all(|t| !t.among_tracks));
}

/// All three curves, for a note one beat long.
fn curves() -> NoteExpression {
    NoteExpression {
        pitch: vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(0.5, 2.0), ExpressionPoint::new(1.0, -1.5)],
        pressure: vec![ExpressionPoint::new(0.0, 0.2), ExpressionPoint::new(1.0, 0.9)],
        timbre: vec![ExpressionPoint::new(0.25, 0.5)],
        lfos: Vec::new(),
    }
}

/// `project` with its devices' ids given again in document order, right after the other objects'
/// ids, as a reader gives them to a file written before devices had ids (version 6).
fn renumbered(mut project: Project) -> Project {
    // `forget_ids` keeps each macro mapping on its device while the ids are gone.
    project.channels.iter_mut().flat_map(|c| &mut c.devices).for_each(Device::forget_ids);
    project.next_id = project.max_object_id() + 1;
    project.assign_ids().unwrap();
    project
}

fn version_file(version: u64) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/versions/v{version}.suhina"))
}

/// One file per version, as that version wrote it, and every one of them still reads: version 1
/// without the device group it could not hold, versions before 4 without take lanes.
#[test]
fn a_file_of_every_version_reads() {
    for version in 1..=VERSION {
        let path = version_file(version);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut expected = every_feature();
        if version == 1 {
            expected.channels[0].devices.retain(|d| d.as_group().is_none());
        }
        if version < 4 {
            // Take lanes came with version 4.
            expected.arrangement.takes.clear();
            // A curve outside the mirrored family needs two control points.
            for point in expected
                .channels
                .iter_mut()
                .flat_map(|c| &mut c.devices)
                .flat_map(|d| &mut d.automation)
                .flat_map(|l| &mut l.points)
            {
                if point.curve.bend_of().is_none() {
                    point.curve = Curve::STRAIGHT;
                }
            }
        }
        if version < 5 {
            expected.channels[0].devices[0].clear_sample_edits();
        }
        if version < 10 {
            // Before version 10 the audio state was the region's, which had no envelope and no
            // tempo source; each clip takes it from its content (#742).
            for clip in expected.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                clip.audio.gain_envelope.clear();
                clip.audio.tempo_source = None;
            }
        }
        if version < 11 {
            // Lane layouts came with version 11 (#1322).
            expected.lane_layouts.clear();
        }
        if version < 12 {
            // Swing came with version 12 (#1221).
            expected.transport.swing = 0.0;
            for clip in expected.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                clip.swing = ClipSwing::default();
            }
        }
        if version < 14 {
            // Linked copies, the cosine fade shape and keys came with version 14.
            expected.contents[0].linked = false;
            expected.channels[0].devices[0].inputs.clear();
            expected.arrangement.lanes[0].clips[0].fade_out_curve =
                everything().arrangement.lanes[0].clips[0].fade_out_curve;
        }
        if version < 15 {
            // Folders and instrument roles became fields with version 15 (#1416); before it they
            // were `suhina/*` extensions, which these files do not hold.
            expected.tracks.retain(|t| !t.folder);
            expected.channels[0].devices.retain(|d| d.name != "Lost synth");
        }
        if version < 32 {
            // Panel pages came with version 32.
            expected.panel_pages.clear();
        }
        if version < 13 {
            // A note's velocity range came with version 13 (#1282).
            for lane in expected.contents.iter_mut().flat_map(|c| c.lanes.iter_mut()) {
                if let LaneData::Notes(notes) = &mut lane.data {
                    notes.iter_mut().for_each(|n| n.velocity_range = 0);
                }
            }
        }
        if version < 18 {
            // Folded devices came with version 18 (#1082).
            expected.collapsed_devices.clear();
        }
        if version < 19 {
            // The EQ's cut slopes came with version 19.
            expected.channels[0].devices.retain(|d| d.name != "Cut EQ");
        }
        if version < 24 {
            // Faust devices came with version 24 (ADR 0043).
            for channel in &mut expected.channels {
                channel.devices.retain(|d| d.name != "Faust Gain");
            }
        }
        if version < 27 {
            // Drum kits and branch ranges came with version 27.
            for channel in &mut expected.channels {
                channel.devices.retain(|d| d.name != "Kit");
            }
        }
        if version < 23 {
            // AUv3 came with version 23.
            for channel in &mut expected.channels {
                channel.devices.retain(|d| d.name != "Upper");
            }
        }
        if version < 22 {
            // Audio Units came with version 22.
            for channel in &mut expected.channels {
                channel.devices.retain(|d| d.name != "Lower");
            }
        }
        if version < 16 {
            // The stretch modes' settings came with version 16.
            for clip in expected.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                clip.audio.warp = WarpSettings::default();
            }
        }
        if version < 25 {
            // A note's expression curves came with version 25 (#928).
            for lane in expected.contents.iter_mut().flat_map(|c| c.lanes.iter_mut()) {
                if let LaneData::Notes(notes) = &mut lane.data {
                    notes.iter_mut().for_each(|n| n.expression = None);
                }
            }
        }
        if version < 26 {
            // A device's controller-dial map extension came with version 26 (#1878).
            for channel in &mut expected.channels {
                for device in &mut channel.devices {
                    device.clear_parameter_map();
                }
            }
        }
        if version < 17 {
            // The crossfader and its assigns came with version 17.
            expected.crossfader = Crossfader::default();
            for track in &mut expected.tracks {
                track.crossfade_assign = CrossfadeAssign::Off;
            }
        }
        if version < 20 {
            // Frozen tracks came with version 20.
            for track in &mut expected.tracks {
                track.frozen = false;
            }
        }
        if version < 21 {
            // A track's MIDI output came with version 21 (docs/spec/midi-output.md).
            for track in &mut expected.tracks {
                track.midi_output = MidiOutput::default();
            }
        }
        if version < 29 {
            // A plug-in's hidden and knob parameters came with version 29 (docs/spec/plugin-hosting.md).
            for device in expected.channels.iter_mut().flat_map(|c| &mut c.devices) {
                device.hidden_params.clear();
                device.knob_params.clear();
            }
        }
        if version < 31 {
            // LFO modulation mappings came with version 31 (docs/spec/lfo.md).
            expected.modulations.clear();
            for channel in &mut expected.channels {
                channel.devices.retain(|d| d.name != "LFO");
            }
        }
        if !holds_buses(version) {
            without_buses(&mut expected);
            // Read with its FX tracks after every other track, where the views showed them.
            expected.returns_last();
        }
        if version < 34 {
            // The selected VST2 build came with version 34 (docs/spec/plugin-hosting.md).
            for device in expected.channels.iter_mut().flat_map(|c| &mut c.devices) {
                if let DeviceKind::Vst2 { inputs, .. } = &mut device.kind {
                    *inputs = None;
                }
            }
        }
        if version < 35 {
            for clip in expected.arrangement.takes.iter_mut().flat_map(|t| &mut t.clips) {
                clip.audio.warp.formants = 0.0;
            }
            for clip in expected.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                clip.audio.warp.formants = 0.0;
            }
            for clip in expected.launcher.columns.iter_mut().flat_map(|c| &mut c.slots).filter_map(|s| s.clip.as_mut())
            {
                clip.audio.warp.formants = 0.0;
            }
        }
        if version < 36 {
            // The preset-origin marker came with version 36 (docs/spec/suhina-format.md).
            expected.channels[0].devices[0].clear_preset_of();
        }
        // Devices get their ids in document order when a file before version 6 is read.
        assert_eq!(from_json(&text).map(renumbered), Ok(renumbered(expected)), "version {version}");
    }
    assert!(!version_file(VERSION + 1).exists(), "a file for a version this Suhina does not write");
}

#[test]
fn a_vst2_build_requires_one_or_two_inputs_when_specified() {
    let mut device = device_value(&Device::new("Comp", DeviceKind::Vst2 { id: 7, inputs: Some(Vst2Inputs::Stereo) }));
    assert_eq!(device["kind"]["inputs"], json!(2));
    assert!(read_device(&device, "device").is_ok());
    for bad in [json!(0), json!(3), json!(-1), json!(1.5), json!("1"), Value::Null] {
        device["kind"]["inputs"] = bad;
        assert!(read_device(&device, "device").unwrap_err().to_string().contains("kind.inputs"));
    }
}

/// What a file holds is pinned to its version: a change to what is written fails here until
/// [`VERSION`] is raised and the new version's file added (`SUHINA_BLESS=1` writes it, never
/// over the file of a version that shipped), with a migration for the files before it.
#[test]
fn what_is_written_is_the_current_versions_file() {
    let path = version_file(VERSION);
    let written = to_json(&every_feature());
    if suhina_test_support::blessing() && !path.exists() {
        std::fs::write(&path, &written).unwrap();
        return;
    }
    let pinned = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; write it with SUHINA_BLESS=1", path.display()))
        .replace("\r\n", "\n");
    assert!(
        written == pinned,
        "what a .suhina file holds changed, and version {VERSION}'s file is what that version shipped: \
         raise VERSION, add tests/versions/v{}.suhina (SUHINA_BLESS=1 writes it) and say what changed \
         in docs/spec/suhina-format.md › Versions",
        VERSION + 1
    );
}

/// An EQ saved before version 19 moves onto the types as they are now: a 48 dB low cut becomes a
/// Low Cut with a 48 dB/octave Slope, a bell the bell's new index, a lane of a type its points'
/// types, a 12 dB cut keeps the default Slope (docs/spec/eq.md › Projects saved before the cut
/// slopes).
#[test]
fn an_eq_before_version_19_takes_the_cut_slopes() {
    let text = r#"{ "format": "suhina", "version": 18, "project": { "channels": [ { "id": 1, "devices": [ {
        "name": "EQ", "kind": { "type": "builtin", "id": "eq" },
        "params": [ { "id": "a1Type", "value": 0 }, { "id": "a2Type", "value": 3 }, { "id": "a9Type", "value": 1 } ],
        "automation": [ { "param": "a2Type", "points": [ { "beat": 0, "value": 3 }, { "beat": 4, "value": 7 } ] } ]
    } ] } ] } }"#;
    let project = from_json(text).expect("a version 18 file reads");
    let eq = &project.channels[0].devices[0];
    let value = |id: &str| eq.params.iter().find(|p| p.id == id).map(|p| p.value);
    assert_eq!((value("a1Type"), value("a1Slope")), (Some(0.0), Some(6.0)), "Low Cut 48");
    assert_eq!(value("a2Type"), Some(2.0), "Bell");
    assert_eq!((value("a9Type"), value("a9Slope")), (Some(0.0), Some(1.0)), "Low Cut 12");
    let lane: Vec<f64> = eq.automation[0].points.iter().map(|p| p.value).collect();
    assert_eq!(lane, [2.0, 5.0], "a bell, then a high cut");
    assert_eq!(value("a2Slope"), Some(6.0), "48 dB/octave, as the lane's High Cut 48");
}

/// A bowed-string device saved before version 33 holds the old articulation and harmonic
/// choices: its values, lanes and group macro mappings move onto the compact controls, so each
/// saved sound stays the same. A version 33 file is read as it is.
#[test]
fn strings_before_version_33_take_the_compact_controls() {
    let file = |version: u32, articulation: u32, harmonic: u32| {
        format!(
            r#"{{ "format": "suhina", "version": {version}, "project": {{ "channels": [ {{ "id": 1, "devices": [ {{
                "id": 1, "name": "Violin", "kind": {{ "type": "builtin", "id": "violin" }},
                "params": [ {{ "id": "articulation", "value": {articulation} }}, {{ "id": "harmonic", "value": {harmonic} }} ],
                "automation": [
                    {{ "param": "articulation", "points": [ {{ "beat": 0, "value": 0 }}, {{ "beat": 1, "value": 2 }}, {{ "beat": 2, "value": 3 }}, {{ "beat": 3, "value": 4 }}, {{ "beat": 4, "value": 5 }} ] }},
                    {{ "param": "harmonic", "points": [ {{ "beat": 0, "value": 0 }}, {{ "beat": 1, "value": 6 }} ] }}
                ]
            }}, {{
                "id": 2, "name": "Group", "kind": {{ "type": "group",
                    "branches": [ {{ "devices": [ {{ "id": 3, "name": "Violin", "kind": {{ "type": "builtin", "id": "violin" }} }} ] }} ],
                    "macros": [ {{ "mappings": [
                        {{ "device": 3, "param": "articulation", "min": 0.0, "max": 1.0 }},
                        {{ "device": 3, "param": "harmonic", "min": 0.0, "max": 1.0 }}
                    ] }}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}} ] }}
            }} ] }} ] }} }}"#
        )
    };
    let old = from_json(&file(32, 2, 4)).expect("a version 32 file reads");
    let violin = &old.channels[0].devices[0];
    let value = |id: &str| violin.params.iter().find(|p| p.id == id).map(|p| p.value);
    assert_eq!((value("articulation"), value("harmonic")), (Some(1.0), Some(1.0)), "Martele and harmonics on");
    let articulation: Vec<f64> = violin.automation[0].points.iter().map(|p| p.value).collect();
    let harmonic: Vec<f64> = violin.automation[1].points.iter().map(|p| p.value).collect();
    assert_eq!(articulation, [0.0, 1.0, 2.0, 3.0, 0.0], "Arco, Martele, Spiccato, Tremolo, Retake");
    assert_eq!(harmonic, [0.0, 1.0]);
    let group = old.channels[0].devices[1].as_group().expect("the group");
    assert!(
        group.macros[0].mappings.iter().all(|mapping| mapping.legacy_controls),
        "old mappings stay on the old scale"
    );
    assert!(group.macros[1].mappings.is_empty());
    let written = to_json(&old);
    let json: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(
        json.pointer("/project/channels/0/devices/1/kind/macros/0/mappings/0/legacy_controls"),
        Some(&serde_json::json!(true))
    );
    let _ = json;
    let current = from_json(&file(33, 2, 1)).expect("a version 33 file reads");
    let violin = &current.channels[0].devices[0];
    assert_eq!(
        (violin.params[0].value, violin.params[1].value),
        (2.0, 1.0),
        "version 33 values are already compact: Spiccato and harmonics on"
    );
    let group = &current.channels[0].devices[1];
    let mappings = &group.as_group().unwrap().macros[0].mappings;
    assert!(mappings.iter().all(|mapping| !mapping.legacy_controls), "a new mapping stays on the compact scale");
    assert!(!to_json(&current).contains(r#""legacy_controls""#));
    // A test build of buses wrote version 33 with the old choices: its bus tells it apart.
    let bus = r#""tracks": [ { "id": 1, "name": "Bus", "channel": 2, "bus": true } ],
        "channels": [ { "id": 2, "role": "submix" }, "#;
    let test_build =
        from_json(&file(33, 2, 4).replacen(r#""channels": [ "#, bus, 1)).expect("a test build's file reads");
    let violin = &test_build.channels[1].devices[0];
    assert_eq!((violin.params[0].value, violin.params[1].value), (1.0, 1.0), "Martele and harmonics on");
    // The bus build that wrote version 35 already used the compact choices.
    let later = from_json(&file(35, 2, 1).replacen(r#""channels": [ "#, bus, 1)).unwrap();
    assert_eq!(later.channels[1].devices[0], current.channels[0].devices[0]);
}

/// A project never holds the EQ's audition: a file that does (written by hand or by another
/// program) is read without it, so no band is heard alone for good.
#[test]
fn an_eqs_stored_audition_is_dropped_when_read() {
    let text = r#"{ "format": "suhina", "version": 19, "project": { "channels": [ { "id": 1, "devices": [ {
        "name": "EQ", "kind": { "type": "builtin", "id": "eq" },
        "params": [ { "id": "audition", "value": 3 }, { "id": "auditionLevel", "value": 6 },
                    { "id": "auditionKind", "value": 1 }, { "id": "a3Gain", "value": 2 } ],
        "automation": [ { "param": "audition", "points": [ { "beat": 0, "value": 3 } ] } ]
    } ] } ] } }"#;
    let project = from_json(text).expect("the file reads");
    let eq = &project.channels[0].devices[0];
    let ids: Vec<&str> = eq.params.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["a3Gain"], "only the stored values stay");
    assert!(eq.automation.is_empty(), "and no lane of the audition");
}

#[test]
fn a_group_reads_from_the_spec_example_with_defaults_filled_in() {
    let text = r#"{ "format": "suhina", "version": 2, "project": { "channels": [ { "id": 1, "devices": [ {
        "name": "Parallel crush",
        "kind": { "type": "group",
          "branches": [ { "name": "Dry", "devices": [] },
                        { "name": "Crushed", "volume": 0.5, "devices": [ { "name": "Compressor", "kind": { "type": "builtin", "id": "compressor" } } ] } ],
          "macros": [ { "name": "Crush", "mappings": [ { "device": [1, 0], "param": "threshold", "min": 0.8, "max": 0.2 } ] },
                      { "name": "Macro 2" }, { "name": "Macro 3" }, { "name": "Macro 4" },
                      { "name": "Macro 5" }, { "name": "Macro 6" }, { "name": "Macro 7" }, { "name": "Macro 8" } ] },
        "params": [ { "id": "mix", "value": 1.0 } ] } ] } ] } }"#;
    let project = from_json(text).expect("the spec's example reads");
    let group = project.channels[0].devices[0].as_group().cloned().unwrap_or_default();
    assert_eq!(group.branches.len(), 2);
    assert_eq!((group.branches[0].volume, group.branches[0].pan, group.branches[0].mute), (1.0, 0.0, false));
    assert_eq!(group.branches[1].volume, 0.5);
    // An older file's path ([1, 0]: branch 1's first device) reads as the compressor's id.
    let compressor = group.branches[1].devices[0].id;
    assert!(compressor.is_some());
    assert_eq!(group.macros[0].mappings[0].device, MappedDevice::Id(compressor));
    assert_eq!(group.macros[1].mappings, vec![]);
}

#[test]
fn malformed_groups_are_errors_not_crashes() {
    let with = |kind: &str| {
        from_json(&format!(
            r#"{{ "format": "suhina", "version": 2, "project": {{ "channels": [ {{ "id": 1, "devices": [ {{ "kind": {kind} }} ] }} ] }} }}"#
        ))
    };
    let eight = r#"[ {}, {}, {}, {}, {}, {}, {}, {} ]"#;
    let fine = format!(r#"{{ "type": "group", "branches": [ {{ "devices": [] }} ], "macros": {eight} }}"#);
    assert!(with(&fine).is_ok(), "{:?}", with(&fine));
    let mapped = |mapping: &str, devices: &str| {
        format!(
            r#"{{ "type": "group", "branches": [ {{ "devices": {devices} }} ], "macros": [ {{ "mappings": [ {mapping} ] }}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}}, {{}} ] }}"#
        )
    };
    let one = r#"[ { "kind": { "type": "sd" } } ]"#;
    for bad in [
        r#"{ "type": "group" }"#.to_string(),
        r#"{ "type": "group", "branches": "two", "macros": [] }"#.to_string(),
        format!(r#"{{ "type": "group", "branches": [], "macros": {eight} }}"#),
        r#"{ "type": "group", "branches": [ { } ], "macros": [ {} ] }"#.to_string(),
        format!(r#"{{ "type": "group", "branches": [ {{ "volume": -1 }} ], "macros": {eight} }}"#),
        format!(r#"{{ "type": "group", "branches": [ {{ "volume": "loud" }} ], "macros": {eight} }}"#),
        format!(r#"{{ "type": "group", "branches": [ {{ "pan": 2 }} ], "macros": {eight} }}"#),
        format!(r#"{{ "type": "group", "branches": [ {{ "mute": 1 }} ], "macros": {eight} }}"#),
        format!(
            r#"{{ "type": "group", "branches": [ {{ "devices": [ {{ "kind": {{ "type": "warp-drive" }} }} ] }} ], "macros": {eight} }}"#
        ),
        mapped(r#"{ "device": [0, 0], "param": "gain" }"#, "[]"),
        mapped(r#"{ "device": [-1], "param": "gain" }"#, one),
        mapped(r#"{ "device": "0/0", "param": "gain" }"#, one),
        mapped(r#"{ "device": [0, 0] }"#, one),
        mapped(r#"{ "device": [0, 0], "param": "a", "min": 2 }"#, one),
    ] {
        assert!(with(&bad).is_err(), "{bad}");
    }
    assert!(with(&mapped(r#"{ "device": [0, 0], "param": "a" }"#, one)).is_ok());
}

#[test]
fn a_device_a_newer_suhina_knows_is_refused_by_name() {
    let text = r#"{ "format": "suhina", "version": 2, "project": { "channels": [ { "id": 1, "devices": [ { "kind": { "type": "hologram" } } ] } ] } }"#;
    let error = from_json(text).err().map(|e| e.0).unwrap_or_default();
    assert!(error.contains("this project uses a device a newer Suhina knows"), "{error}");
}

#[test]
fn groups_nested_past_the_parsers_limit_are_an_error() {
    // Deeper than serde_json reads at all: the parser refuses it before the reader recurses.
    let mut kind = r#"{ "type": "builtin", "id": "utility" }"#.to_string();
    for _ in 0..200 {
        kind = format!(r#"{{ "type": "group", "branches": [ {{ "devices": [ {{ "kind": {kind} }} ] }} ] }}"#);
    }
    let text = format!(
        r#"{{ "format": "suhina", "version": 2, "project": {{ "channels": [ {{ "id": 1, "devices": [ {{ "kind": {kind} }} ] }} ] }} }}"#
    );
    assert!(from_json(&text).is_err());
}

/// Before version 10 a region held the gain, transpose and warp; every clip that plays it takes
/// them, and a clip of another content keeps the starting state (#742).
#[test]
fn an_older_files_region_audio_moves_to_each_clip_that_plays_it() {
    let text = r#"{ "format": "suhina", "version": 7, "project": {
        "tracks": [ { "id": 1, "name": "Audio", "content": { "notes": false, "audio": true } } ],
        "contents": [
          { "id": 1, "name": "Loop", "length": 8.0, "lanes": [ { "audio": { "file": "loop.wav",
            "warped": true, "stretch": "tonal", "gain": 0.5, "transpose": 2.0,
            "warp_markers": [ { "time": 0.0, "audio_time": 0.0 }, { "time": 8.0, "audio_time": 4.0 } ] } } ] },
          { "id": 2, "name": "Hit", "length": 1.0, "lanes": [ { "audio": { "file": "hit.wav" } } ] } ],
        "arrangement": { "lanes": [ { "name": "Audio", "track": 1, "clips": [
          { "content": 1, "start": 0.0, "length": 8.0 }, { "content": 1, "start": 8.0, "length": 8.0 },
          { "content": 2, "start": 16.0, "length": 1.0 } ] } ] } } }"#;
    let project = from_json(text).expect("a version 7 file reads");
    let clips: Vec<&Clip> = project.arrangement.lanes[0].clips.iter().collect();
    for clip in &clips[..2] {
        assert_eq!((clip.audio.gain, clip.audio.transpose, clip.audio.warped), (0.5, 2.0, true));
        assert_eq!((clip.audio.stretch, clip.audio.warp_markers.len()), (StretchMode::Tonal, 2));
        assert_eq!(clip.audio.tempo(), Some(120.0));
    }
    assert_eq!(
        clips[2].audio,
        ClipAudio { warp: WarpSettings { formants: 0.0, ..WarpSettings::default() }, ..ClipAudio::default() },
        "a file before version 35 has no Formants setting: its clips read 0 %"
    );
    // Written again, the state is the clips' and the regions keep only the source.
    let written = to_json(&project);
    let again = from_json(&written).expect("it reads back");
    assert_eq!(again, project);
    let root: Value = serde_json::from_str(&written).unwrap();
    let region = &root["project"]["contents"][0]["lanes"][0]["audio"];
    assert!(region.get("warped").is_none() && region.get("gain").is_none(), "{region}");
    assert_eq!(root["project"]["arrangement"]["lanes"][0]["clips"][1]["audio"]["gain"], 0.5);
}

/// Two clips of one content keep their own gain and envelope through a save (#742).
#[test]
fn two_clips_of_one_audio_content_keep_their_own_state() {
    let mut project = every_feature();
    let lane = &mut project.arrangement.lanes[1];
    let mut second = lane.clips[0].clone();
    second.id = ClipId::NONE;
    second.start = 32.0;
    second.audio.gain = 0.25;
    second.audio.gain_envelope = vec![GainPoint::new(1.0, -6.0)];
    lane.clips.push(second);
    project.assign_ids().unwrap();
    let again = from_json(&to_json(&project)).expect("it reads back");
    let clips = &again.arrangement.lanes[1].clips;
    assert_eq!((clips[0].audio.gain, clips[1].audio.gain), (0.8, 0.25));
    assert_eq!(clips[1].audio.gain_envelope, vec![GainPoint::new(1.0, -6.0)]);
    assert_eq!(clips[0].audio.gain_envelope.len(), 3);
}

#[test]
fn a_bad_gain_envelope_or_tempo_source_is_an_error() {
    let file = |audio: &str| {
        format!(
            r#"{{ "format": "suhina", "version": 8, "project": {{
            "contents": [ {{ "id": 1, "name": "a", "length": 1.0, "lanes": [ {{ "audio": {{ "file": "a.wav" }} }} ] }} ],
            "arrangement": {{ "lanes": [ {{ "name": "a", "clips": [ {{ "content": 1, "start": 0.0, "length": 1.0, "audio": {audio} }} ] }} ] }} }} }}"#
        )
    };
    assert!(from_json(&file(r#"{ "tempo_source": "guess" }"#)).is_err());
    assert!(from_json(&file(r#"{ "gain_envelope": [ { "beat": 1.0 } ] }"#)).is_err());
    assert!(from_json(&file(r#"{ "gain_envelope": [ { "beat": 1.0, "db": 10000.0 } ] }"#)).is_err(), "dB out of range");
    assert!(from_json(&file(r#"{ "stretch": 42 }"#)).is_err(), "a stretch that is not a name");
    assert!(from_json(&file(r#"{ "gain": 1e300 }"#)).is_err(), "a gain past +24 dB");
    let ok = from_json(&file(r#"{ "gain": 0.5, "tempo_source": "manual" }"#)).expect("reads");
    let clip = &ok.arrangement.lanes[0].clips[0];
    assert_eq!((clip.audio.gain, clip.audio.tempo_source), (0.5, Some(TempoSource::Manual)));
}

/// A version 7 content whose audio lanes played with different settings is refused: its clips
/// take one state, which would change how a lane sounds.
#[test]
fn an_older_content_with_lanes_of_different_audio_is_refused() {
    let text = r#"{ "format": "suhina", "version": 7, "project": {
        "contents": [ { "id": 1, "name": "Two", "length": 4.0, "lanes": [
          { "audio": { "file": "a.wav", "gain": 0.5 } }, { "audio": { "file": "b.wav", "gain": 0.25 } } ] } ],
        "arrangement": { "lanes": [ { "name": "A", "clips": [ { "content": 1, "start": 0.0, "length": 4.0 } ] } ] } } }"#;
    let error = from_json(text).expect_err("refused");
    assert!(error.0.contains("different gain"), "{error}");
}

#[test]
fn linked_copies_survive_a_round_trip_and_older_files_read_unlinked() {
    let mut project = everything();
    if let Some(content) = project.contents.first_mut() {
        content.linked = true;
    }
    let text = to_json(&project);
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["project"]["contents"][0]["linked"], json!(true));
    // Only the linked content says so.
    let contents = written["project"]["contents"].as_array().unwrap();
    assert_eq!(contents.iter().filter(|c| c.get("linked").is_some()).count(), 1, "{text}");
    assert_eq!(from_json(&text), Ok(project.clone()));
    let mut older: Value = serde_json::from_str(&text).unwrap();
    older["project"]["contents"][0].as_object_mut().unwrap().remove("linked");
    let read = from_json(&older.to_string()).unwrap();
    assert!(read.contents.iter().all(|c| !c.linked));
    let mut wrong = written;
    wrong["project"]["contents"][0]["linked"] = json!("yes");
    assert!(from_json(&wrong.to_string()).is_err());
}

#[test]
fn a_key_survives_a_round_trip_and_a_bad_one_is_refused() {
    let mut project = everything();
    let source = project.channels.iter().map(|c| c.id).find(|id| *id != project.channels[0].id).unwrap();
    project.channels[0].devices.insert(0, Device::new("Compressor", DeviceKind::Builtin("compressor".into())));
    project.channels[0].devices[0].inputs =
        vec![DeviceInput { port: "Stereo Side Chain".into(), gain: 2.0, ..DeviceInput::key(source, TapPoint::PreFx) }];
    let text = to_json(&project);
    let written: Value = serde_json::from_str(&text).unwrap();
    let key = &written["project"]["channels"][0]["devices"][0]["inputs"][0];
    assert_eq!(key["source"], json!({ "channel": source.0, "tap": "preFx" }));
    let read = from_json(&text).unwrap();
    assert_eq!(read.channels[0].devices[0].inputs, project.channels[0].devices[0].inputs);
    // A file with an unknown tap point names it.
    let mut wrong = written.clone();
    wrong["project"]["channels"][0]["devices"][0]["inputs"][0]["source"]["tap"] = json!("sideways");
    assert!(from_json(&wrong.to_string()).unwrap_err().to_string().contains("sideways"));
    // No tap and no gain: the defaults, Post FX at unity.
    let mut plain = written;
    let input = plain["project"]["channels"][0]["devices"][0]["inputs"][0].as_object_mut().unwrap();
    input.remove("gain");
    input["source"].as_object_mut().unwrap().remove("tap");
    let read = from_json(&plain.to_string()).unwrap();
    let key = &read.channels[0].devices[0].inputs[0];
    assert_eq!((key.source.tap(), key.gain), (TapPoint::PostFx, 1.0));
    assert!(key.enabled, "a key that says nothing is read");
}

/// A key switched off is written with `enabled: false` (and a key that is read with nothing), is
/// read back off with its source kept, and a value that is not a boolean refuses the file.
#[test]
fn a_key_switched_off_round_trips_and_a_bad_switch_is_refused() {
    let mut project = everything();
    let source = project.channels.iter().map(|c| c.id).find(|id| *id != project.channels[0].id).unwrap();
    project.channels[0].devices.insert(0, Device::new("Compressor", DeviceKind::Builtin("compressor".into())));
    project.channels[0].devices[0].inputs =
        vec![DeviceInput { enabled: false, ..DeviceInput::key(source, TapPoint::PreFx) }];
    let text = to_json(&project);
    let written: Value = serde_json::from_str(&text).unwrap();
    let key = &written["project"]["channels"][0]["devices"][0]["inputs"][0];
    assert_eq!(key["enabled"], json!(false));
    let read = from_json(&text).unwrap();
    assert_eq!(read.channels[0].devices[0].inputs, project.channels[0].devices[0].inputs);
    // Switched on, the field is not written.
    project.channels[0].devices[0].inputs[0].enabled = true;
    let on: Value = serde_json::from_str(&to_json(&project)).unwrap();
    assert!(on["project"]["channels"][0]["devices"][0]["inputs"][0].get("enabled").is_none());
    let mut wrong = written;
    wrong["project"]["channels"][0]["devices"][0]["inputs"][0]["enabled"] = json!("no");
    assert!(from_json(&wrong.to_string()).is_err());
}

/// A note's velocity range is written only when it is not 0, read back as it was, and a value out
/// of range refuses the file (#1282).
#[test]
fn a_notes_velocity_range_round_trips_and_is_checked() {
    let mut project = every_feature();
    let written = to_json(&project);
    assert_eq!(written.matches("velocity_range").count(), 1, "only the note that has one");
    assert_eq!(from_json(&written).map(renumbered), Ok(renumbered(project.clone())));
    if let Some(LaneData::Notes(notes)) = project.contents[0].lanes.first_mut().map(|l| &mut l.data)
        && let Some(note) = notes.get_mut(0)
    {
        note.velocity_range = -127;
    }
    assert_eq!(from_json(&to_json(&project)).map(renumbered), Ok(renumbered(project)));
    let bad = written.replace("\"velocity_range\": 20", "\"velocity_range\": 128");
    assert!(from_json(&bad).is_err());
}

/// A plug-in's hidden parameters and its knobs are written only when it has some, read back as
/// they were, and a value that is not a parameter id refuses the file (version 29).
#[test]
fn a_devices_hidden_plugin_parameters_round_trip_and_are_checked() {
    let mut project = every_feature();
    let written = to_json(&project);
    let mut file: Value = serde_json::from_str(&written).unwrap();
    let at = file.pointer_mut("/project/channels/1/devices/1/hidden_params").expect("the plugged-in device");
    assert_eq!(at, &json!([2, 94]));
    assert_eq!(file.pointer("/project/channels/1/devices/1/knob_params"), Some(&json!([3])));
    assert_eq!(from_json(&written).map(renumbered), Ok(renumbered(project.clone())));
    // A hand-written file may list them in any order with duplicates; the reader keeps each once,
    // in order, as the writer does.
    let mut shuffled: Value = serde_json::from_str(&written).unwrap();
    *shuffled.pointer_mut("/project/channels/1/devices/1/hidden_params").unwrap() = json!([94, 2, 94]);
    *shuffled.pointer_mut("/project/channels/1/devices/1/knob_params").unwrap() = json!([3, 1, 3]);
    let read = from_json(&shuffled.to_string()).unwrap();
    assert_eq!(read.channels[1].devices[1].hidden_params, [2, 94]);
    assert_eq!(read.channels[1].devices[1].knob_params, [1, 3]);
    for (key, bad) in [
        ("hidden_params", json!([2, -1])),
        ("hidden_params", json!([2, 1.5])),
        ("hidden_params", json!([2, "3"])),
        ("hidden_params", json!("3")),
        ("knob_params", json!([3, -1])),
        ("knob_params", json!([3, 1.5])),
    ] {
        let mut file: Value = serde_json::from_str(&written).unwrap();
        *file.pointer_mut(&format!("/project/channels/1/devices/1/{key}")).unwrap() = bad.clone();
        assert!(from_json(&file.to_string()).is_err(), "{key} {bad} was read");
    }
    project.channels[1].devices[1].hidden_params.clear();
    project.channels[1].devices[1].knob_params.clear();
    let file: Value = serde_json::from_str(&to_json(&project)).unwrap();
    assert!(file.pointer("/project/channels/1/devices/1/hidden_params").is_none(), "left out when none is hidden");
    assert!(
        file.pointer("/project/channels/1/devices/1/knob_params").is_none(),
        "left out when none is drawn as a knob"
    );
}

/// A file before version 15 said a folder and an instrument role with `suhina/*` extensions
/// (#1416): they are read into the fields, and the extensions are gone.
#[test]
fn a_version_14_folder_and_instrument_role_become_fields() {
    let mut project = everything();
    let mut folder = Track::new(TrackId(900), "Folder");
    folder.extensions.0.push(Extension { format: "suhina".into(), key: "folder".into(), data: vec![1] });
    project.tracks.push(folder);
    let mut hosted = Device::new("Synth", DeviceKind::Vst2 { id: 1_234, inputs: None });
    hosted.extensions.0.push(Extension { format: "suhina".into(), key: "instrument".into(), data: Vec::new() });
    let mut lost = Device::new("Lost", DeviceKind::Foreign { format: "flp".into(), id: "Lost".into() });
    lost.extensions.0.push(Extension { format: "suhina".into(), key: "missing-instrument".into(), data: Vec::new() });
    project.channels[0].devices.extend([hosted, lost]);
    let old = to_json(&project).replacen(&format!("\"version\": {VERSION}"), "\"version\": 14", 1);
    assert!(old.contains("\"version\": 14"));
    let read = from_json(&old).unwrap();
    let folder = read.track(TrackId(900)).unwrap();
    assert!(folder.folder && folder.is_folder());
    assert!(folder.extensions.0.is_empty());
    let devices = &read.channels[0].devices;
    let named = |name: &str| devices.iter().find(|d| d.name == name).unwrap();
    assert!(named("Synth").is_external_instrument() && named("Synth").extensions.0.is_empty());
    assert!(named("Lost").is_missing_instrument() && named("Lost").extensions.0.is_empty());
}

/// A clip's stretch-mode settings are written only where one differs from its default, each field
/// may be left out, and a name or a number out of range is refused.
#[test]
fn warp_settings_are_written_when_changed_and_checked_when_read() {
    let mut project = everything();
    // The fixture's audio clip has its own settings; a clip at the defaults writes none.
    let text = to_json(&project);
    assert!(text.contains("\"warp_settings\""), "{text}");
    for lane in &mut project.arrangement.lanes {
        for clip in &mut lane.clips {
            clip.audio.warp = WarpSettings::default();
        }
    }
    assert!(!to_json(&project).contains("warp_settings"));
    let audio_clip = |file: &mut Value| -> Option<String> {
        let lanes = file["project"]["arrangement"]["lanes"].as_array()?;
        let lane = lanes.iter().position(|l| l["name"] == "Free")?;
        Some(format!("/project/arrangement/lanes/{lane}/clips/0/audio"))
    };
    let read_with = |settings: Value| {
        let mut file: Value = serde_json::from_str(&to_json(&everything())).unwrap();
        let at = audio_clip(&mut file).unwrap();
        file.pointer_mut(&at).unwrap()["warp_settings"] = settings;
        from_json(&file.to_string())
    };
    // Only the slice given: the rest at their defaults.
    let read = read_with(json!({ "slice": "1/8" })).unwrap();
    let warp =
        read.arrangement.lanes.iter().flat_map(|l| &l.clips).map(|c| c.audio.warp).find(|w| w.slice == SliceAt::Eighth);
    assert_eq!(warp, Some(WarpSettings { slice: SliceAt::Eighth, ..WarpSettings::default() }));
    for bad in [
        json!({ "slice": "1/7" }),
        json!({ "tail": "sideways" }),
        json!({ "slice": 4 }),
        json!({ "envelope": 101.0 }),
        json!({ "grain": 5.0 }),
        json!({ "scatter": -1.0 }),
        json!({ "formants": 101.0 }),
        json!({ "grain": "long" }),
        json!("loud"),
    ] {
        assert!(read_with(bad.clone()).is_err(), "{bad}");
    }
    assert!(read_with(Value::Null).is_ok(), "null is no settings");
}

/// High quality's Formants value is written with the other warp settings and reads back. A file
/// before version 35 reads it as 0 %, where the formants move with the pitch as they did then.
#[test]
fn formants_round_trip_and_files_before_35_read_them_at_zero() {
    let mut project = everything();
    for lane in &mut project.arrangement.lanes {
        for clip in &mut lane.clips {
            clip.audio.warp.formants = 37.0;
        }
    }
    for slot in project.launcher.columns.iter_mut().flat_map(|c| &mut c.slots) {
        if let Some(clip) = &mut slot.clip {
            clip.audio.warp.formants = 37.0;
        }
    }
    let written = to_json(&project);
    assert!(written.contains("\"formants\": 37.0"), "{written}");
    assert!(from_json(&written).unwrap().all_clips().all(|clip| clip.audio.warp.formants == 37.0));
    let old = written.replacen(&format!("\"version\": {VERSION}"), "\"version\": 34", 1);
    assert!(old.contains("\"version\": 34"));
    assert!(from_json(&old).unwrap().all_clips().all(|clip| clip.audio.warp.formants == 0.0));
    // A test build of buses called its files version 35 before it had Formants: its bus tells it apart.
    let with_bus = to_json(&every_feature());
    let test_build = with_bus.replacen(&format!("\"version\": {VERSION}"), "\"version\": 35", 1);
    assert!(from_json(&test_build).unwrap().all_clips().all(|clip| clip.audio.warp.formants == 0.0));
    assert!(from_json(&with_bus).unwrap().all_clips().any(|clip| clip.audio.warp.formants != 0.0));
}

/// Settings out of their ranges (a project built in code) are written as the engine plays them,
/// so the file reads back; settings in range are written as they are.
#[test]
fn warp_settings_out_of_range_save_as_they_play() {
    for (grain, envelope, scatter) in [(5.0, 50.0, 25.0), (f64::NAN, 50.0, 25.0), (60.0, f64::INFINITY, -3.0)] {
        let mut project = everything();
        for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
            clip.audio.warp = WarpSettings { grain, envelope, scatter, ..WarpSettings::default() };
        }
        let read = from_json(&to_json(&project)).unwrap_or_else(|e| panic!("{grain} {envelope} {scatter}: {e}"));
        let held = WarpSettings { grain, envelope, scatter, ..WarpSettings::default() }.held();
        for clip in read.arrangement.lanes.iter().flat_map(|l| &l.clips) {
            assert_eq!(clip.audio.warp, held, "{grain} {envelope} {scatter}");
        }
    }
    let mut project = everything();
    let own = WarpSettings { grain: 120.0, envelope: 40.0, scatter: 10.0, ..WarpSettings::default() };
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warp = own;
    }
    let read = from_json(&to_json(&project)).unwrap();
    assert!(read.arrangement.lanes.iter().flat_map(|l| &l.clips).all(|c| c.audio.warp == own));
}

/// A note's curves are written inside the note, only on a note that has one, and read back as
/// they were (#928).
#[test]
fn a_notes_expression_curves_round_trip() {
    let project = every_feature();
    let written = to_json(&project);
    assert_eq!(written.matches("\"expression\"").count(), 1, "only the note that has curves");
    for kind in ExpressionKind::ALL {
        assert!(written.contains(&format!("\"{}\"", kind.name())), "{written}");
    }
    let read = from_json(&written).unwrap();
    assert_eq!(renumbered(read.clone()), renumbered(project));
    let mut read = read;
    let note = notes_of(&mut read).and_then(|notes| notes.first().cloned()).unwrap();
    assert_eq!(note.expression(), Some(&curves()));
    // One curve alone writes only that curve.
    let mut project = everything();
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(0)) {
        note.expression_mut().timbre = vec![ExpressionPoint::new(0.0, 1.0)];
    }
    let written = to_json(&project);
    assert!(!written.contains("\"pitch\"") && !written.contains("\"pressure\""), "{written}");
    assert_eq!(from_json(&written), Ok(project));
    // A curved segment writes its curvature as a third number and reads it back; one outside -1
    // to 1 is refused.
    let mut project = everything();
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(0)) {
        note.expression_mut().pitch = vec![ExpressionPoint::curved(0.0, 0.0, 0.5), ExpressionPoint::new(0.25, 2.0)];
    }
    let written = to_json(&project);
    let read = from_json(&written).unwrap();
    assert_eq!(read, project);
    let mut read = read;
    let pitch =
        notes_of(&mut read).and_then(|notes| notes.first().cloned()).unwrap().expression().unwrap().pitch.clone();
    assert_eq!(pitch[0].curve, 0.5);
}

/// A kept LFO is written inside its note's expression and read back as it was: its stretch,
/// the cuts taken off it (only when there are some) and its settings.
#[test]
fn a_notes_kept_lfos_round_trip() {
    let lfo = |kind, (from, to), (lead, tail), wave| suhina_model::NoteLfo {
        kind,
        from,
        to,
        lead,
        tail,
        lfo: suhina_model::Lfo {
            wave,
            shape: 0.25,
            period: 0.125,
            shift: -0.5,
            amount: if kind == ExpressionKind::Pitch { 1.5 } else { 0.25 },
            base: kind.neutral(),
            attack: 0.2,
            decay: 0.3,
            seed: 7,
        },
    };
    let mut project = everything();
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(0)) {
        let duration = note.duration;
        note.expression_mut().lfos = vec![
            lfo(ExpressionKind::Pitch, (0.0, duration / 2.0), (0.0, 0.0), suhina_model::LfoWave::Sine),
            lfo(ExpressionKind::Timbre, (duration / 4.0, duration), (0.5, 0.25), suhina_model::LfoWave::Random),
        ];
    }
    let written = to_json(&project);
    assert!(written.contains("\"lfos\"") && written.contains("\"lead\""), "{written}");
    assert_eq!(written.matches("\"lead\"").count(), 1, "only the cut one writes its lead");
    assert_eq!(from_json(&written), Ok(project));
}

#[test]
fn malformed_kept_lfos_are_refused() {
    let good = r#""kind": "pitch", "from": 0, "to": 1, "wave": "sine", "period": 0.25, "amount": 1"#;
    assert!(with_expression(&format!(r#"{{ "lfos": [{{ {good} }}] }}"#)).is_ok());
    let at = "project.contents[0].lanes[0].notes[0].expression.lfos";
    for (lfo, why) in [
        (r#""kind": "volume", "from": 0, "to": 1, "wave": "sine", "period": 0.25, "amount": 1"#, "unknown curve"),
        (r#""kind": "pitch", "from": 0, "to": 1, "wave": "saw", "period": 0.25, "amount": 1"#, "unknown wave"),
        (r#""kind": "pitch", "from": 0, "to": 2, "wave": "sine", "period": 0.25, "amount": 1"#, "inside the note"),
        (r#""kind": "pitch", "from": 0.5, "to": 0.5, "wave": "sine", "period": 0.25, "amount": 1"#, "not empty"),
        (r#""kind": "pitch", "from": 0, "to": 1, "wave": "sine", "period": 0, "amount": 1"#, "period"),
        (r#""kind": "pressure", "from": 0, "to": 1, "wave": "sine", "period": 0.25, "amount": 2"#, "amount"),
        (r#""kind": "pitch", "from": 0, "to": 1, "wave": "sine", "period": 0.25, "amount": 1, "lead": -1"#, "lead"),
        (r#""kind": "pitch", "to": 1, "wave": "sine", "period": 0.25, "amount": 1"#, "expected a number"),
    ] {
        let error = with_expression(&format!(r#"{{ "lfos": [{{ {lfo} }}] }}"#)).unwrap_err().to_string();
        assert!(error.contains(&format!("{at}[0]")) && error.contains(why), "{lfo}: {error}");
    }
    let many = vec![format!("{{ {good} }}"); suhina_model::MAX_NOTE_LFOS + 1].join(",");
    let error = with_expression(&format!(r#"{{ "lfos": [{many}] }}"#)).unwrap_err().to_string();
    assert!(error.contains("LFOs, more than"), "{error}");
}

/// A project without curves writes byte for byte what version 24 wrote, apart from the version,
/// and an empty curve list writes nothing.
#[test]
fn a_project_without_curves_writes_what_version_24_wrote() {
    let mut project = every_feature();
    without_buses(&mut project);
    // Panel pages came after version 24 (version 32), so this project has none.
    project.panel_pages.clear();
    // A drum kit needs version 27 and an LFO with its mappings version 31; version 24 could not
    // hold either.
    for channel in &mut project.channels {
        channel.devices.retain(|d| d.name != "Kit" && d.name != "LFO");
    }
    project.modulations.clear();
    project = renumbered(project);
    if let Some(note) = notes_of(&mut project).and_then(|notes| notes.get_mut(0)) {
        note.expression = Some(Shared::new(NoteExpression::default()));
    }
    // Parameter display settings and the VST2 build came after version 24.
    for device in project.channels.iter_mut().flat_map(|c| &mut c.devices) {
        device.hidden_params.clear();
        device.knob_params.clear();
        if let DeviceKind::Vst2 { inputs, .. } = &mut device.kind {
            *inputs = None;
        }
    }
    // Formants came with version 35; at its default (100 %) it is left out.
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warp.formants = WarpSettings::default().formants;
    }
    for clip in project.launcher.columns.iter_mut().flat_map(|c| &mut c.slots).filter_map(|s| s.clip.as_mut()) {
        clip.audio.warp.formants = WarpSettings::default().formants;
    }
    project.channels[0].devices[0].clear_parameter_map();
    project.channels[0].devices[0].clear_preset_of();
    let written = to_json(&project).replacen(&format!("\"version\": {VERSION}"), "\"version\": 24", 1);
    let v24 = std::fs::read_to_string(version_file(24)).unwrap().replace("\r\n", "\n");
    assert!(written == v24, "a project without curves writes something else than version 24 did");
    assert!(!written.contains("expression"));
    assert!(!written.contains("hidden_params") && !written.contains("knob_params"));
}

/// A file with one note one beat long and `expression` as given.
fn with_expression(expression: &str) -> Result<Project, ProjectFileError> {
    from_json(&format!(
        r#"{{ "format": "suhina", "version": {VERSION}, "project": {{ "contents": [ {{ "id": 1, "length": 4,
        "lanes": [ {{ "notes": [ {{ "time": 0, "duration": 1, "key": 60, "expression": {expression} }} ] }} ] }} ] }} }}"#
    ))
}

#[test]
fn malformed_expression_curves_are_refused() {
    assert!(with_expression(r#"{ "pitch": [[0, -256], [1, 256]], "timbre": [[0.5, 0]] }"#).is_ok());
    assert!(with_expression("null").is_ok());
    let mut empty = with_expression(r#"{ "pitch": [] }"#).unwrap();
    assert!(notes_of(&mut empty).unwrap()[0].expression.is_none(), "no curves");
    let at = "project.contents[0].lanes[0].notes[0].expression";
    for (expression, path, why) in [
        (r#"[]"#, at.to_string(), "an object"),
        (r#"{ "pitch": 1 }"#, format!("{at}.pitch"), "a list"),
        (r#"{ "pitch": [[0, "x"]] }"#, format!("{at}.pitch[0]"), "numbers"),
        (r#"{ "pitch": [[0, null]] }"#, format!("{at}.pitch[0]"), "numbers"),
        (r#"{ "pitch": [[0]] }"#, format!("{at}.pitch[0]"), "numbers"),
        (r#"{ "pitch": [[0, 1, 2]] }"#, format!("{at}.pitch[0]"), "curvature 2 is outside -1 to 1"),
        (r#"{ "pitch": [[0, 1, 0, 0]] }"#, format!("{at}.pitch[0]"), "numbers"),
        (r#"{ "pressure": [[0, 1.5]] }"#, format!("{at}.pressure[0]"), "outside 0 to 1"),
        (r#"{ "timbre": [[0, -0.1]] }"#, format!("{at}.timbre[0]"), "outside 0 to 1"),
        (r#"{ "pitch": [[0, 300]] }"#, format!("{at}.pitch[0]"), "outside -256 to 256"),
        (r#"{ "pitch": [[1.5, 0]] }"#, format!("{at}.pitch[0]"), "outside the note"),
        (r#"{ "pitch": [[-0.5, 0]] }"#, format!("{at}.pitch[0]"), "outside the note"),
        (r#"{ "pitch": [[0.5, 0], [0.5, 1]] }"#, format!("{at}.pitch[1]"), "not after"),
        (r#"{ "pressure": [[0.5, 0], [0.25, 1]] }"#, format!("{at}.pressure[1]"), "not after"),
    ] {
        let error = with_expression(expression).unwrap_err().to_string();
        assert!(error.contains(&format!("{path}:")) && error.contains(why), "{expression}: {error}");
    }
    // A number JSON cannot hold as a finite one never reaches a curve.
    assert!(with_expression(r#"{ "pitch": [[0, 1e999]] }"#).is_err());
}

/// The points of one curve, offsets increasing inside a note one beat long.
fn points(count: usize) -> String {
    let list: Vec<String> = (0..count).map(|i| format!("[{}, 0.5]", i as f64 / 8192.0)).collect();
    format!("[{}]", list.join(","))
}

#[test]
fn a_curve_with_too_many_points_is_refused() {
    assert!(with_expression(&format!(r#"{{ "pitch": {} }}"#, points(MAX_CURVE_POINTS))).is_ok());
    let error = with_expression(&format!(r#"{{ "pitch": {} }}"#, points(MAX_CURVE_POINTS + 1))).unwrap_err();
    assert!(error.to_string().contains(&format!("more than {MAX_CURVE_POINTS}")), "{error}");
}

/// The limit is on all the curves of one content together, across its lanes.
#[test]
fn a_content_with_too_many_expression_points_is_refused() {
    let full = points(MAX_CURVE_POINTS);
    let note = format!(
        r#"{{ "time": 0, "duration": 1, "key": 60, "expression": {{ "pitch": {full}, "pressure": {full}, "timbre": {full} }} }}"#
    );
    // 22 notes of three full curves are 66 curves, two more than a content may hold.
    let notes = vec![note; 11].join(",");
    let text = format!(
        r#"{{ "format": "suhina", "version": {VERSION}, "project": {{ "contents": [ {{ "id": 1, "length": 4,
        "lanes": [ {{ "notes": [{notes}] }}, {{ "notes": [{notes}] }} ] }} ] }} }}"#
    );
    let error = from_json(&text).unwrap_err().to_string();
    assert!(error.contains(&format!("more than {MAX_CONTENT_EXPRESSION_POINTS} expression points")), "{error}");
    assert!(error.contains("project.contents[0].lanes[1]."), "{error}");
}

/// The project's crossfader and a track's assign refuse the wrong shape and name the field.
#[test]
fn a_malformed_crossfader_or_assign_is_refused() {
    let project = Project { tracks: vec![Track::new(TrackId(1), "A")], ..Project::default() };
    let written: Value = serde_json::from_str(&to_json(&project)).unwrap();
    let read = |field: &str, value: Value| {
        let mut bad = written.clone();
        match field {
            "crossfader" => bad["project"]["crossfader"] = value,
            _ => bad["project"]["tracks"][0]["crossfade_assign"] = value,
        }
        from_json(&bad.to_string())
    };
    let error = read("crossfader", json!("half")).unwrap_err().to_string();
    assert!(error.contains("project.crossfader"), "{error}");
    let error = read("assign", json!(1)).unwrap_err().to_string();
    assert!(error.contains(r#"project.tracks[0].crossfade_assign: expected "a", "b" or "off""#), "{error}");
    let error = read("assign", json!("center")).unwrap_err().to_string();
    assert!(error.contains(r#"got "center""#), "{error}");
    assert_eq!(read("assign", Value::Null).unwrap().tracks[0].crossfade_assign, CrossfadeAssign::Off);
}

/// Version 17: the crossfader and a track's assign survive a save and read, and their defaults
/// are centered and off.
#[test]
fn the_crossfader_and_its_assigns_round_trip() {
    let mut project = Project { crossfader: Crossfader(0.25), ..Project::default() };
    let mut track = Track::new(TrackId(1), "A");
    track.crossfade_assign = CrossfadeAssign::B;
    project.tracks.push(track);
    let read = from_json(&to_json(&project)).unwrap();
    assert_eq!(read.crossfader.0, 0.25);
    assert_eq!(read.track(TrackId(1)).map(|t| t.crossfade_assign), Some(CrossfadeAssign::B));
    let plain = from_json(&to_json(&Project::default())).unwrap();
    assert_eq!(plain.crossfader.0, Crossfader::CENTER);
    assert_eq!(plain.track(TrackId(1)).map(|t| t.crossfade_assign), None);
}

#[test]
fn a_frozen_track_round_trips_and_only_a_frozen_one_says_so() {
    let mut project = everything();
    project.tracks[0].frozen = true;
    let text = to_json(&project);
    assert_eq!(text.matches("\"frozen\"").count(), 1, "only the frozen track writes the field");
    let read = from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    assert!(read.tracks[0].frozen);
    assert!(read.tracks.iter().skip(1).all(|t| !t.frozen));
}

#[test]
fn a_frozen_that_is_not_a_bool_is_refused() {
    let mut project = everything();
    project.tracks[0].frozen = true;
    let text = to_json(&project).replacen("\"frozen\": true", "\"frozen\": 1", 1);
    let error = from_json(&text).unwrap_err().to_string();
    assert!(error.contains("project.tracks[0].frozen"), "{error}");
}

/// A device lane's mark ([`AutomationLane::fingerprint`]), which an importer keeps to know the
/// lane it made, is the same after a save and a load, with values that print long (#1810).
#[test]
fn a_device_lanes_fingerprint_survives_a_round_trip() {
    let mut lane = suhina_model::AutomationLane::new("0");
    lane.insert(suhina_model::AutomationPoint::new(0.1, 0.7071067691));
    lane.insert(suhina_model::AutomationPoint {
        beat: 8.0 / 3.0,
        value: 0.1000000015,
        curve: suhina_model::automation::Curve { x1: 0.1015625, y1: 0.6953125, x2: 0.3046875, y2: 0.8984375 },
    });
    // A straight segment whose control points sit on the diagonal but are not the ones
    // `Curve::STRAIGHT` holds: the file leaves the curve out and a load puts `Curve::STRAIGHT`
    // back, so the mark must not move (#1810).
    lane.insert(suhina_model::AutomationPoint {
        beat: 16.0,
        value: 0.25,
        curve: suhina_model::automation::Curve { x1: 0.125, y1: 0.125, x2: 0.875, y2: 0.875 },
    });
    let mut device = suhina_model::Device::new("Gain", suhina_model::DeviceKind::Vst2 { id: 1, inputs: None });
    device.automation.push(lane.clone());
    let mut project = suhina_model::Project::default();
    project.channels.push(suhina_model::Channel {
        devices: vec![device],
        ..suhina_model::Channel::new(suhina_model::ChannelId(1), "C")
    });
    let back = from_json(&to_json(&project)).unwrap();
    assert_eq!(back.channels[0].devices[0].automation[0].fingerprint(), lane.fingerprint());
}

#[test]
fn faust_paths_round_trip_beside_a_bare_project_filename() {
    let folder = Path::new("Song.suhina").parent().unwrap();
    let source = std::env::current_dir().unwrap().join("Devices/gain.dsp");
    let mut project = Project {
        channels: vec![Channel {
            devices: vec![
                Device::new("Gain", DeviceKind::Faust { path: source.display().to_string() }),
                Device::new("Outside", DeviceKind::Faust { path: "../hidden.dsp".into() }),
            ],
            ..Channel::new(ChannelId(1), "C")
        }],
        ..Project::default()
    };
    rebase_faust(&mut project, folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(path, "Devices/gain.dsp");
    resolve_faust(&mut project, folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(Path::new(path), source);
    let DeviceKind::Faust { path } = &project.channels[0].devices[1].kind else { panic!() };
    assert_eq!(path, "../hidden.dsp");
}

#[test]
fn faust_source_paths_are_relative_inside_the_project_folder() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-path", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let source = folder.join("Devices").join("gain.dsp");
    let mut project = Project {
        channels: vec![Channel {
            devices: vec![Device::new("Gain", DeviceKind::Faust { path: source.display().to_string() })],
            ..Channel::new(ChannelId(1), "C")
        }],
        ..Project::default()
    };
    rebase_faust(&mut project, &folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(path, "Devices/gain.dsp");
    resolve_faust(&mut project, &folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(std::path::Path::new(path), source);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_faust_source_that_climbs_out_of_the_project_folder_stays_missing() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-climb", std::process::id()));
    let mut project = Project {
        channels: vec![Channel {
            devices: vec![Device::new("Gain", DeviceKind::Faust { path: "../hidden.dsp".into() })],
            ..Channel::new(ChannelId(1), "C")
        }],
        ..Project::default()
    };
    resolve_faust(&mut project, &folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(path, "../hidden.dsp", "the project opens with the source still missing");
}

#[test]
fn a_faust_source_outside_the_project_folder_stays_absolute() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-outside", std::process::id()));
    let outside = std::env::temp_dir().join(format!("suhina-test-{}-faust-outside-source", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let source = outside.join("gain.dsp");
    std::fs::write(&source, "process = _;\n").unwrap();
    let mut project = Project {
        channels: vec![Channel {
            devices: vec![Device::new("Gain", DeviceKind::Faust { path: source.display().to_string() })],
            ..Channel::new(ChannelId(1), "C")
        }],
        ..Project::default()
    };
    rebase_faust(&mut project, &folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(path, &source.display().to_string(), "an outside source stays absolute");
    resolve_faust(&mut project, &folder);
    let DeviceKind::Faust { path } = &project.channels[0].devices[0].kind else { panic!() };
    assert_eq!(std::path::Path::new(path), source);
    let _ = std::fs::remove_dir_all(folder);
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn drum_kit_returns_and_sends_round_trip_and_old_kits_load_dry() {
    let mut pads: Vec<Branch> =
        (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].sends = vec![0.5];
    pads[0].out_note = Some(60);
    let mut device = Device::drum_kit("Kit", pads);
    if let DeviceKind::Group(group) = &mut device.kind {
        group.returns.push(suhina_model::ReturnChain {
            name: "Room".into(),
            volume: 0.5,
            mute: true,
            devices: vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))],
            ..suhina_model::ReturnChain::new("Room")
        });
    }
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Kit")
        }],
        channels: vec![Channel { devices: vec![device], ..Channel::new(ChannelId(1), "C") }],
        ..Project::default()
    };
    let text = to_json(&project);
    let root: Value = serde_json::from_str(&text).unwrap();
    let branch = &root["project"]["channels"][0]["devices"][0]["kind"]["branches"][0];
    assert_eq!(branch["sends"], serde_json::json!([0.5]));
    assert_eq!(branch["out_note"], 60);
    let returns = &root["project"]["channels"][0]["devices"][0]["kind"]["returns"];
    assert_eq!(returns[0]["name"], "Room");
    assert_eq!(returns[0]["mute"], true);
    assert_eq!(returns[0]["devices"][0]["name"], "Utility");
    let back = from_json(&text).unwrap();
    assert_eq!(back.channels[0].devices[0].as_group().unwrap().returns.len(), 1);
    assert_eq!(back.channels[0].devices[0].as_group().unwrap().branches[0].sends, vec![0.5]);
    assert_eq!(back.channels[0].devices[0].as_group().unwrap().branches[0].out_note, Some(60));
    // An old kit without returns or sends fields reads with sends off.
    let old_kit = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Kit")
        }],
        channels: vec![Channel {
            devices: vec![Device::drum_kit(
                "Kit",
                (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect(),
            )],
            ..Channel::new(ChannelId(1), "C")
        }],
        ..Project::default()
    };
    old_kit.validate().unwrap();
    let mut value: Value = serde_json::from_str(&to_json(&old_kit)).unwrap();
    let kind = &mut value["project"]["channels"][0]["devices"][0]["kind"];
    kind.as_object_mut().unwrap().remove("returns");
    for b in kind["branches"].as_array_mut().unwrap() {
        b.as_object_mut().unwrap().remove("sends");
    }
    let reopened = from_json(&serde_json::to_string(&value).unwrap()).unwrap();
    let group = reopened.channels[0].devices[0].as_group().unwrap();
    assert!(group.returns.is_empty());
    assert!(group.branches.iter().all(|b| b.sends.is_empty()));
}

#[test]
fn a_missing_instrument_placeholder_is_refused_in_a_return() {
    let pads: Vec<Branch> =
        (0..suhina_model::MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    let mut kit = Device::drum_kit("Kit", pads);
    let mut lost = Device::new("Lost", DeviceKind::Foreign { format: "flp".into(), id: "Lost".into() });
    lost.mark_missing_instrument();
    if let Some(group) = kit.as_group_mut() {
        group
            .returns
            .push(suhina_model::ReturnChain { devices: vec![lost], ..suhina_model::ReturnChain::new("Return 1") });
    }
    let bytes = group_preset_json(&kit, "Bad Return").unwrap();
    assert!(read_group_preset(&bytes).is_err(), "a return refuses a missing instrument placeholder");
    let mut channel = Channel::new(ChannelId(1), "Drums");
    channel.devices = vec![kit];
    let project = Project { channels: vec![channel], ..Project::default() };
    assert!(from_json(&to_json(&project)).is_err());
}
