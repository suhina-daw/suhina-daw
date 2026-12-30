// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn note(time: f64, key: u8) -> Note {
    Note::new(time, 0.25, key, 0.8)
}

fn track(id: u32, channel: u32) -> Track {
    Track {
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(channel)),
        ..Track::new(TrackId(id), format!("Track {id}"))
    }
}

fn channel(id: u32) -> Channel {
    Channel::new(ChannelId(id), format!("Channel {id}"))
}

fn clip(content: u32, start: f64) -> Clip {
    Clip::new(ContentId(content), start, 4.0)
}

/// The preset-origin marker stores a trimmed name within its byte bound and never splits a
/// UTF-8 character, so every stored name reads back.
#[test]
fn a_preset_origin_name_is_bounded_and_stays_readable() {
    let mut device = Device::new("Warm FM Bass", DeviceKind::Builtin("fm-synth".into()));
    assert_eq!(device.preset_of(), None);
    device.set_preset_of("  FM Synth  ");
    assert_eq!(device.preset_of(), Some("FM Synth"));
    let mut accented = "é".repeat(600);
    device.set_preset_of(&accented);
    let expected = "é".repeat(MAX_PRESET_OF_BYTES / 2);
    assert_eq!(device.preset_of(), Some(expected.as_str()));
    accented = "€".repeat(400);
    device.set_preset_of(&accented);
    assert_eq!(device.preset_of().map(str::len), Some(MAX_PRESET_OF_BYTES - 1));
    let long = "x".repeat(MAX_PRESET_OF_BYTES + 1);
    device.set_preset_of(&long);
    assert_eq!(device.preset_of(), Some(&long[..MAX_PRESET_OF_BYTES]));
    device.set_preset_of("  ");
    assert_eq!(device.preset_of(), None);
}

#[test]
fn follow_kinds_read_back_their_names() {
    for kind in FollowKind::NAMED.into_iter().chain([FollowKind::Jump(0), FollowKind::Jump(41)]) {
        assert_eq!(FollowKind::from_name(&kind.name()), Some(kind));
    }
    assert_eq!(FollowKind::Jump(2).name(), "jump 3");
    assert_eq!(FollowKind::from_name(" Jump  12 "), Some(FollowKind::Jump(11)));
    for bad in ["", "jump", "jump 0", "jump -1", "jump 1.5", "jump 99999999999", "nextt", "stop 2"] {
        assert_eq!(FollowKind::from_name(bad), None, "{bad}");
    }
}

#[test]
fn a_follow_action_needs_a_time_and_chances_in_range() {
    assert!(FollowAction::default().is_valid());
    for time in [0.0, -1.0, f64::NAN, f64::INFINITY, FollowAction::MAX_TIME * 2.0] {
        assert!(!FollowAction { time, ..FollowAction::default() }.is_valid(), "{time}");
    }
    assert!(!FollowAction { chance_a: 101, ..FollowAction::default() }.is_valid());
    assert!(!FollowAction { chance_b: 101, ..FollowAction::default() }.is_valid());
}

#[test]
fn default_transport_is_120_bpm_in_four_four() {
    let t = Project::default().transport;
    assert_eq!(t.tempo_bpm, 120.0);
    assert_eq!(t.time_signature, TimeSignature { numerator: 4, denominator: 4 });
}

/// Per-track clips: each clip has its own content with one untargeted lane, arrangement
/// lanes are bound to tracks, and the same track has a launcher column.
#[test]
fn per_track_clip_project_validates() {
    let project = Project {
        tracks: vec![track(1, 1)],
        channels: vec![channel(1)],
        contents: vec![
            ClipContent {
                linked: false,
                id: ContentId(1),
                name: "Bass A".into(),
                length: 4.0,
                lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![note(0.0, 36)].into()) }].into(),
                extensions: Extensions::default(),
                scale: None,
            },
            ClipContent {
                linked: false,
                id: ContentId(2),
                name: "Bass B".into(),
                length: 4.0,
                lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![note(1.0, 38)].into()) }].into(),
                extensions: Extensions::default(),
                scale: None,
            },
        ],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "Bass".into(),
                track: Some(TrackId(1)),
                clips: vec![clip(1, 0.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        launcher: Launcher {
            scenes: vec![Scene::default(), Scene::default()],
            columns: vec![LauncherColumn {
                track: TrackId(1),
                slots: vec![
                    Slot { clip: Some(clip(1, 0.0)), has_stop: true },
                    Slot { clip: Some(clip(2, 0.0)), has_stop: true },
                ],
            }],
        },
        ..Project::default()
    };
    assert_eq!(project.validate(), Ok(()));
}

/// Shared pattern: one content drives two tracks and is placed twice on a free arrangement
/// lane; both placements share the same content.
#[test]
fn shared_pattern_project_validates_and_shares_content() {
    let pattern = ClipContent {
        linked: false,
        id: ContentId(1),
        name: "Pattern 1".into(),
        length: 4.0,
        lanes: vec![
            ContentLane { target: Some(TrackId(1)), data: LaneData::Notes(vec![note(0.0, 36), note(2.0, 36)].into()) },
            ContentLane { target: Some(TrackId(2)), data: LaneData::Notes(vec![note(1.0, 38), note(3.0, 38)].into()) },
        ]
        .into(),
        extensions: Extensions::default(),
        scale: None,
    };
    let project = Project {
        tracks: vec![track(1, 1), track(2, 2)],
        channels: vec![channel(1), channel(2)],
        contents: vec![pattern],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "Track 1".into(),
                track: None,
                clips: vec![clip(1, 0.0), clip(1, 4.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    assert_eq!(project.validate(), Ok(()));

    let placements = &project.arrangement.lanes[0].clips;
    assert_eq!(placements[0].content, placements[1].content);
    assert_eq!(project.content(ContentId(1)).map(|c| c.lanes.len()), Some(2));
}

#[test]
fn dangling_references_are_reported() {
    let mut ch = channel(1);
    ch.output = Some(ChannelId(9));
    ch.sends.push(Send { target: ChannelId(8), level: 0.5, pre_fader: false });
    let project = Project {
        tracks: vec![track(1, 7)],
        channels: vec![ch],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: String::new(),
                track: Some(TrackId(5)),
                clips: vec![clip(3, 0.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    let errors = project.validate().unwrap_err();
    assert!(errors.contains(&ValidationError::MissingChannel(ChannelId(7))));
    assert!(errors.contains(&ValidationError::MissingChannel(ChannelId(9))));
    assert!(errors.contains(&ValidationError::MissingChannel(ChannelId(8))));
    assert!(errors.contains(&ValidationError::MissingTrack(TrackId(5))));
    assert!(errors.contains(&ValidationError::MissingContent(ContentId(3))));
}

/// Each shape's gain at the ends and half-way, as the spec's table gives it, and how the
/// curve bends it (`docs/spec/arrangement-editing.md` › Fades).
#[test]
fn fade_shapes_and_curves_follow_the_spec() {
    let half = [
        (FadeShape::Linear, 0.5),
        (FadeShape::EqualPower, std::f64::consts::FRAC_1_SQRT_2),
        (FadeShape::Fast, 0.75),
        (FadeShape::Slow, 0.25),
        (FadeShape::SCurve, 0.5),
    ];
    for (shape, at_half) in half {
        for curve in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let fade = FadeCurve { shape, curve };
            let expected = at_half.powf(4f64.powf(-curve));
            assert!((fade.gain(0.5) - expected).abs() < 1e-12, "{shape:?} {curve}: {}", fade.gain(0.5));
            assert_eq!((fade.gain(0.0), fade.gain(1.0)), (0.0, 1.0), "{shape:?} {curve}");
            // It rises the whole way.
            let gains: Vec<f64> = (0..=100).map(|i| fade.gain(f64::from(i) / 100.0)).collect();
            assert!(gains.windows(2).all(|w| w[1] >= w[0]), "{shape:?} {curve}");
        }
        assert_eq!(FadeShape::from_name(shape.name()), Some(shape));
    }
    // +1 starts faster than the shape, −1 slower.
    let linear = |curve| FadeCurve { shape: FadeShape::Linear, curve };
    assert!((linear(1.0).gain(0.5) - 0.5f64.powf(0.25)).abs() < 1e-12);
    assert!((linear(-1.0).gain(0.5) - 0.0625).abs() < 1e-12);
    // Hostile input stays within 0 … 1.
    assert_eq!(linear(0.0).gain(f64::NAN), 0.0);
    assert_eq!(linear(0.0).gain(7.0), 1.0);
    assert_eq!(linear(f64::NAN).gain(0.5), 0.5);
    assert_eq!(FadeShape::from_name("wobbly"), None);
    // The curve that puts the half-way gain at a height gives back that height.
    for shape in FadeShape::ALL {
        for curve in [-0.9, -0.3, 0.0, 0.4, 0.95] {
            let gain = FadeCurve { shape, curve }.gain(0.5);
            assert!((FadeCurve::through(shape, gain) - curve).abs() < 1e-9, "{shape:?} {curve}");
        }
        assert_eq!((FadeCurve::through(shape, 0.0), FadeCurve::through(shape, 1.0)), (-1.0, 1.0));
        assert_eq!(FadeCurve::through(shape, f64::NAN), 0.0);
    }
}

#[test]
fn cosine_fades_keep_endpoints_tension_and_mirror_symmetry() {
    for tension in [-255f64, -4.83, 0., 3.36, 255.] {
        let curve = tension.signum() * tension.abs().ln_1p() / (32. * std::f64::consts::LN_2);
        let fade = FadeCurve { shape: FadeShape::Cosine, curve };
        assert_eq!((fade.gain(0.), fade.gain(1.)), (0., 1.));
        let mirror = FadeCurve { curve: -curve, ..fade };
        let mut previous = 0.;
        for i in 0..=100 {
            let t = f64::from(i) / 100.;
            let actual = fade.gain(t);
            assert!(actual >= previous && actual <= 1.);
            assert!((actual + mirror.gain(1. - t) - 1.).abs() < 1e-12);
            previous = actual;
        }
    }
    let fade = FadeCurve { shape: FadeShape::Cosine, curve: 4.36f64.ln() / (32. * std::f64::consts::LN_2) };
    assert!((fade.gain(0.5) - 0.676).abs() < 0.0005);
}

#[test]
fn fades_must_be_non_negative_and_fit_the_clip() {
    let with = |fade_in: f64, fade_out: f64| Clip { fade_in, fade_out, ..clip(1, 0.0) };
    assert!(with(0.0, 0.0).fades_valid());
    assert!(with(1.5, 2.5).fades_valid(), "together exactly the clip's length");
    assert!(!with(-0.1, 0.0).fades_valid());
    assert!(!with(0.0, f64::NAN).fades_valid());
    assert!(!with(f64::INFINITY, 0.0).fades_valid());
    assert!(!with(3.0, 1.5).fades_valid(), "4.5 beats of fades on a 4-beat clip");
    let bent = |curve: f64| Clip { fade_out_curve: FadeCurve { shape: FadeShape::Slow, curve }, ..with(1.0, 1.0) };
    assert!(bent(1.0).fades_valid() && bent(-1.0).fades_valid());
    assert!(!bent(1.5).fades_valid() && !bent(f64::NAN).fades_valid(), "a curve outside -1 … +1");

    let content = ClipContent {
        linked: false,
        id: ContentId(1),
        name: String::new(),
        length: 4.0,
        lanes: Vec::new().into(),
        extensions: Extensions::default(),
        scale: None,
    };
    let project = Project {
        contents: vec![content],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: String::new(),
                track: None,
                clips: vec![with(1.0, 1.0), with(3.0, 3.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    let mut project = project;
    project.assign_ids().unwrap();
    // The lane is object 1, its clips 2 and 3.
    assert_eq!(project.validate(), Err(vec![ValidationError::BadFades { lane: LaneId(1), clip: ClipId(3) }]));
}

#[test]
fn fitting_fades_keeps_them_inside_the_clip() {
    let mut c = Clip { fade_in: 3.0, fade_out: 1.0, length: 2.0, ..clip(1, 0.0) };
    c.fit_fades();
    assert_eq!((c.fade_in, c.fade_out), (1.5, 0.5), "both shrink in proportion");
    let mut c = Clip { fade_in: -1.0, fade_out: f64::NAN, ..clip(1, 0.0) };
    c.fit_fades();
    assert_eq!((c.fade_in, c.fade_out), (0.0, 0.0));
    let mut c = Clip { fade_in: 1.0, fade_out: 0.5, ..clip(1, 0.0) };
    c.fit_fades();
    assert_eq!((c.fade_in, c.fade_out), (1.0, 0.5), "fades that fit are kept");
}

#[test]
fn the_loop_region_repeats_only_while_on_and_must_end_after_it_starts() {
    let mut transport = Transport { loop_range: Some(LoopRange { start: 4.0, end: 8.0 }), ..Transport::default() };
    assert_eq!(transport.looping(), None, "off: kept, not repeated");
    transport.loop_enabled = true;
    assert_eq!(transport.looping(), Some(LoopRange { start: 4.0, end: 8.0 }));

    for bad in [(4.0, 4.0), (8.0, 4.0), (-1.0, 4.0), (0.0, f64::INFINITY), (f64::NAN, 1.0)] {
        let project = Project {
            transport: Transport { loop_range: Some(LoopRange { start: bad.0, end: bad.1 }), ..Transport::default() },
            ..Project::default()
        };
        assert_eq!(project.validate(), Err(vec![ValidationError::BadLoop]), "{bad:?}");
        assert_eq!(Transport { loop_enabled: true, ..project.transport }.looping(), None);
    }
}

#[test]
fn markers_stay_in_beat_order_and_must_be_at_a_beat_from_0() {
    let mut arrangement = Arrangement::default();
    assert_eq!(arrangement.insert_marker(Marker::new(8.0, "Chorus")), 0);
    assert_eq!(arrangement.insert_marker(Marker::new(0.0, "Intro")), 0);
    assert_eq!(arrangement.insert_marker(Marker::new(8.0, "Drop")), 2, "after the one already on beat 8");
    let names: Vec<&str> = arrangement.markers.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Intro", "Chorus", "Drop"]);
    arrangement.markers[0].beat = 12.0;
    arrangement.sort_markers();
    let names: Vec<&str> = arrangement.markers.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Chorus", "Drop", "Intro"]);

    let project = Project {
        arrangement: Arrangement {
            lanes: Vec::new(),
            markers: vec![Marker::new(0.0, "ok"), Marker::new(-1.0, "before"), Marker::new(f64::NAN, "nan")].into(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    assert_eq!(project.validate(), Err(vec![ValidationError::BadMarker(1), ValidationError::BadMarker(2)]));
}

#[test]
fn duplicate_ids_are_reported() {
    let project = Project { tracks: vec![track(1, 1), track(1, 1)], channels: vec![channel(1)], ..Project::default() };
    assert_eq!(project.validate(), Err(vec![ValidationError::DuplicateTrack(TrackId(1))]));
}
/// Tracks 1..=n, each inside the one before it.
fn chain_of_groups(n: u32) -> Project {
    let tracks = (1..=n).map(|id| Track { parent: (id > 1).then(|| TrackId(id - 1)), ..track(id, id) }).collect();
    Project { tracks, channels: (1..=n).map(channel).collect(), ..Project::default() }
}

#[test]
fn nested_groups_report_their_ancestors_depth_and_descendants() {
    let project = chain_of_groups(4);
    assert_eq!(project.ancestors(TrackId(4)), vec![TrackId(3), TrackId(2), TrackId(1)]);
    assert_eq!(project.group_depth(TrackId(4)), Some(3));
    assert_eq!(project.group_depth(TrackId(1)), Some(0));
    assert_eq!(project.with_descendants(TrackId(2)), vec![TrackId(2), TrackId(3), TrackId(4)]);
    assert_eq!(project.nesting_below(TrackId(2)), 2);
    assert_eq!(project.nesting_below(TrackId(4)), 0);
    assert_eq!(project.validate(), Ok(()));
    // A track that does not exist is at the top level and holds nothing.
    assert_eq!(project.ancestors(TrackId(9)), Vec::<TrackId>::new());
    assert_eq!(project.with_descendants(TrackId(9)), vec![]);
}

#[test]
fn groups_may_nest_up_to_the_cap_and_no_deeper() {
    let deepest = u32::try_from(MAX_GROUP_DEPTH).unwrap() + 1;
    assert_eq!(chain_of_groups(deepest).validate(), Ok(()));
    let too_deep = chain_of_groups(deepest + 1);
    assert_eq!(too_deep.validate(), Err(vec![ValidationError::GroupTooDeep(TrackId(deepest + 1))]));
}

#[test]
fn a_group_cycle_is_reported_and_walking_it_ends() {
    let mut project = chain_of_groups(3);
    project.tracks[0].parent = Some(TrackId(3));
    assert_eq!(project.group_depth(TrackId(2)), None);
    assert_eq!(project.ancestors(TrackId(2)), vec![TrackId(1), TrackId(3)]);
    assert_eq!(project.with_descendants(TrackId(1)).len(), 3);
    let errors = project.validate().unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors.iter().all(|e| matches!(e, ValidationError::GroupCycle(_))));
    // A track that is its own parent too.
    let mut own = chain_of_groups(1);
    own.tracks[0].parent = Some(TrackId(1));
    assert_eq!(own.validate(), Err(vec![ValidationError::GroupCycle(TrackId(1))]));
    assert_eq!(own.ancestors(TrackId(1)), vec![]);
}

#[test]
fn a_key_reads_a_channel_that_exists_and_never_closes_a_loop() {
    // Track 1 plays into group 3; track 2 plays to the output on its own.
    let mut p = Project::default();
    for (id, output) in [(1, Some(3)), (2, None), (3, None)] {
        let mut channel = Channel::new(ChannelId(id), format!("C{id}"));
        channel.output = output.map(ChannelId);
        channel.devices.push(Device::new("Compressor", DeviceKind::Builtin("compressor".into())));
        p.channels.push(channel);
        p.tracks.push(Track { channel: Some(ChannelId(id)), ..Track::new(TrackId(id), format!("T{id}")) });
    }
    let keyed = |p: &mut Project, reader: u32, input: DeviceInput| {
        let mut p = p.clone();
        p.channel_mut(ChannelId(reader)).unwrap().devices[0].inputs = vec![input];
        p.validate()
    };
    // Another track, the own track before its devices, a group from a track that is not in it.
    assert_eq!(keyed(&mut p, 1, DeviceInput::key(ChannelId(2), TapPoint::PostFx)), Ok(()));
    assert_eq!(keyed(&mut p, 1, DeviceInput::key(ChannelId(1), TapPoint::PreFx)), Ok(()));
    assert_eq!(keyed(&mut p, 2, DeviceInput::key(ChannelId(3), TapPoint::PostFader)), Ok(()));
    // A group keyed by a track inside it runs after it: no loop.
    assert_eq!(keyed(&mut p, 3, DeviceInput::key(ChannelId(1), TapPoint::PostFx)), Ok(()));
    let cycle = |errors: Result<(), Vec<ValidationError>>| {
        errors.is_err_and(|e| e.iter().any(|e| matches!(e, ValidationError::KeyCycle { .. })))
    };
    // A track keyed by the group it plays into, or by itself after its devices: a loop.
    assert!(cycle(keyed(&mut p, 1, DeviceInput::key(ChannelId(3), TapPoint::PostFx))));
    assert!(cycle(keyed(&mut p, 1, DeviceInput::key(ChannelId(1), TapPoint::PostFx))));
    let bad = |errors: Result<(), Vec<ValidationError>>| {
        errors.is_err_and(|e| e.iter().any(|e| matches!(e, ValidationError::BadKey { .. })))
    };
    assert!(bad(keyed(&mut p, 1, DeviceInput::key(ChannelId(99), TapPoint::PostFx))));
    let loud = DeviceInput { gain: DeviceInput::MAX_GAIN * 2.0, ..DeviceInput::key(ChannelId(2), TapPoint::PostFx) };
    assert!(bad(keyed(&mut p, 1, loud)));
    let mut two = p.clone();
    two.channel_mut(ChannelId(1)).unwrap().devices[0].inputs =
        vec![DeviceInput::key(ChannelId(2), TapPoint::PostFx), DeviceInput::key(ChannelId(2), TapPoint::PreFx)];
    assert!(bad(two.validate()));
    for tap in TapPoint::ALL {
        assert_eq!(TapPoint::from_name(tap.name()), Some(tap));
    }
}

#[test]
fn a_start_marker_past_the_loop_plays_from_inside_the_loop() {
    // Loop 1 to 3: a marker at 5 or 7 turns into beat 1, one at 4.5 into 2.5.
    assert_eq!(played_from(5.0, Some((1.0, 3.0))), 1.0);
    assert_eq!(played_from(7.0, Some((1.0, 3.0))), 1.0);
    assert_eq!(played_from(4.5, Some((1.0, 3.0))), 2.5);
    // Before the loop's end, or with no loop (or an empty one), the marker is where it plays from.
    assert_eq!(played_from(2.0, Some((1.0, 3.0))), 2.0);
    assert_eq!(played_from(0.5, Some((1.0, 3.0))), 0.5);
    assert_eq!(played_from(9.0, None), 9.0);
    assert_eq!(played_from(9.0, Some((3.0, 3.0))), 9.0);
}

/// A project whose one content holds `notes`, for the per-note checks.
fn with_notes(notes: Vec<Note>) -> Project {
    Project {
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "Curves".into(),
            length: 4.0,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        ..Project::default()
    }
}

/// A note `MAX_CURVE_POINTS` beats long with a full pitch curve.
fn curved_note() -> Note {
    let pitch = (0..MAX_CURVE_POINTS).map(|i| ExpressionPoint::new(i as f64, 0.0)).collect();
    Note {
        duration: MAX_CURVE_POINTS as f64,
        expression: Some(Shared::new(NoteExpression { pitch, ..NoteExpression::default() })),
        ..note(0.0, 60)
    }
}

/// What the file reader refuses of a note's curves the validator refuses too, so an edit that
/// would leave such a curve (a stretch rounding past the end, a duplicate past the content's
/// total) is undone instead of saved into a file that does not open (ADR 0039 › 6).
#[test]
fn validate_checks_note_curves_and_the_content_total() {
    let per_content = MAX_CONTENT_EXPRESSION_POINTS / MAX_CURVE_POINTS;
    assert_eq!(with_notes(vec![curved_note(); per_content]).validate(), Ok(()));
    let over = with_notes(vec![curved_note(); per_content + 1]).validate().unwrap_err();
    assert_eq!(
        over,
        vec![ValidationError::TooManyExpressionPoints {
            content: ContentId(1),
            count: MAX_CONTENT_EXPRESSION_POINTS + MAX_CURVE_POINTS
        }]
    );

    let mut past_end = note(0.0, 60);
    past_end.expression_mut().pitch = vec![ExpressionPoint::new(0.0, 0.0), ExpressionPoint::new(0.25000001, 1.0)];
    let errors = with_notes(vec![note(1.0, 60), past_end]).validate().unwrap_err();
    assert!(
        matches!(
            errors.as_slice(),
            [ValidationError::BadExpression {
                content: ContentId(1),
                lane: 0,
                note: 1,
                error: ExpressionError::OffsetOutside { .. }
            }]
        ),
        "{errors:?}"
    );
    let mut too_many = curved_note();
    too_many.expression_mut().pitch.push(ExpressionPoint::new(MAX_CURVE_POINTS as f64, 0.0));
    let errors = with_notes(vec![too_many]).validate().unwrap_err();
    assert!(
        matches!(errors.as_slice(), [ValidationError::BadExpression { error: ExpressionError::TooManyPoints(_), .. }]),
        "{errors:?}"
    );
}

#[test]
fn a_faust_instrument_is_external_and_marks_its_role() {
    let instrument =
        Device { instrument: true, ..Device::new("Synth", DeviceKind::Faust { path: "/tmp/synth.dsp".into() }) };
    assert!(instrument.is_external_instrument());
    assert!(!Device::new("Gain", DeviceKind::Faust { path: "/tmp/gain.dsp".into() }).is_external_instrument());
    let mut marked = Device::new("Synth", DeviceKind::Faust { path: "/tmp/synth.dsp".into() });
    marked.mark_external_instrument();
    assert!(marked.instrument && marked.is_external_instrument());
}

#[test]
fn a_devices_parameter_map_round_trips_and_rejects_malformed_data() {
    let mut device = Device::new("Subtractive", DeviceKind::Builtin("subtractive".into()));
    assert_eq!(device.parameter_map(), None);
    device.set_parameter_map(&["volume".into(), "filter_freq".into(), "osc1_oct".into()]).unwrap();
    assert_eq!(device.parameter_map(), Some(vec!["volume".into(), "filter_freq".into(), "osc1_oct".into()]));
    // An empty map is stored and reads back as enabled none, not as no map.
    device.set_parameter_map(&[]).unwrap();
    assert_eq!(device.parameter_map(), Some(vec![]));
    assert!(device.set_parameter_map(&["volume".into(), "volume".into()]).is_err());
    assert!(device.set_parameter_map(&["".into()]).is_err());
    assert!(device.set_parameter_map(&["x".repeat(129)]).is_err());
    assert!(device.set_parameter_map(&vec!["x".into(); 513]).is_err());
    device.clear_parameter_map();
    assert_eq!(device.parameter_map(), None);
    device.set_parameter_map(&["volume".into()]).unwrap();
    // Malformed stored bytes (wrong version, truncated, duplicate, non-UTF-8) mean no map.
    for data in [
        vec![1],
        vec![2, 1, 0, 6, 0, b'v', b'o', b'l', b'u', b'm', b'e'],
        vec![1, 1, 0, 6, 0, b'v', b'o', b'l'],
        vec![1, 2, 0, 1, 0, b'a', 1, 0, b'a'],
        vec![1, 1, 0, 1, 0, 0xff],
        // Version 2: active names a configuration that is missing, or duplicate names.
        vec![2, 0, 0, 1, 1, 0, b'X', 0, 0],
        vec![2, 0, 0, 0, 2, 0, 1, 0, b'A', 0, 0, 1, 0, b'A', 0, 0],
    ] {
        device.extensions.0.iter_mut().find(|e| e.key == Device::PARAMETER_MAP).unwrap().data = data;
        assert_eq!(device.parameter_map(), None);
    }
    // A version-1 map still reads as the current map with no named configurations.
    device.extensions.0.iter_mut().find(|e| e.key == Device::PARAMETER_MAP).unwrap().data =
        vec![1, 1, 0, 6, 0, b'v', b'o', b'l', b'u', b'm', b'e'];
    assert_eq!(
        device.parameter_map_state(),
        Some(ParameterMapState { current: vec!["volume".into()], active: None, configs: vec![] })
    );
}

#[test]
fn a_devices_parameter_map_saves_selects_and_updates_named_configurations() {
    let mut device = Device::new("Subtractive", DeviceKind::Builtin("subtractive".into()));
    let default = vec!["volume".into(), "filter_freq".into(), "osc1_oct".into()];
    device.save_parameter_map_config("Live", &["volume".into(), "filter_freq".into()]).unwrap();
    assert_eq!(
        device.parameter_map_state(),
        Some(ParameterMapState {
            current: vec!["volume".into(), "filter_freq".into()],
            active: Some("Live".into()),
            configs: vec![("Live".into(), vec!["volume".into(), "filter_freq".into()])],
        })
    );
    // Editing leaves the selected configuration as saved until it is saved over.
    device.set_parameter_map(&["filter_freq".into(), "volume".into()]).unwrap();
    let state = device.parameter_map_state().unwrap();
    assert_eq!(state.active.as_deref(), Some("Live"));
    assert_eq!(state.configs[0].1, ["volume", "filter_freq"]);
    assert_eq!(state.current, ["filter_freq", "volume"]);
    // A second configuration can be saved and chosen; overwriting changes it in place.
    device.save_parameter_map_config("Studio", &["osc1_oct".into()]).unwrap();
    assert_eq!(device.parameter_map_state().unwrap().configs.len(), 2);
    device.activate_parameter_map_config(Some("Live"), &default).unwrap();
    let state = device.parameter_map_state().unwrap();
    assert_eq!(state.current, ["volume", "filter_freq"], "Live keeps its saved order until overwritten");
    assert_eq!(state.active.as_deref(), Some("Live"));
    device.save_parameter_map_config("Live", &["filter_freq".into(), "volume".into()]).unwrap();
    assert_eq!(device.parameter_map_state().unwrap().configs[0].1, ["filter_freq", "volume"]);
    // Default restores the panel order and keeps saved configurations.
    device.activate_parameter_map_config(None, &default).unwrap();
    let state = device.parameter_map_state().unwrap();
    assert_eq!(state.current, default);
    assert_eq!(state.active, None);
    assert_eq!(state.configs.len(), 2);
    device.activate_parameter_map_config(Some("Studio"), &default).unwrap();
    assert_eq!(device.parameter_map().unwrap(), ["osc1_oct"]);
    assert!(device.activate_parameter_map_config(Some("missing"), &default).is_err());
    assert!(device.save_parameter_map_config("", &["volume".into()]).is_err());
    assert!(device.save_parameter_map_config("Bad name ", &["volume".into()]).is_err());
    assert!(device.save_parameter_map_config("Live", &["volume".into(), "volume".into()]).is_err());
    assert!(device.save_parameter_map_config(&"x".repeat(65), &["volume".into()]).is_err());
    for index in 2..MAX_PARAMETER_MAP_CONFIGS {
        device.save_parameter_map_config(&format!("Map {index}"), &["volume".into()]).unwrap();
    }
    assert!(device.save_parameter_map_config("One more", &["volume".into()]).is_err());
    // Configurations loaded from disk replace the named list and keep the current map.
    device
        .replace_parameter_map_configs(vec![("Disk".into(), vec!["volume".into(), "filter_freq".into()])], &default)
        .unwrap();
    let state = device.parameter_map_state().unwrap();
    assert_eq!(state.configs, [("Disk".into(), vec!["volume".into(), "filter_freq".into()])]);
    assert_eq!(state.current, ["volume"]);
    assert_eq!(state.active, None, "an active configuration no longer saved is released");
    // Deleting a configuration releases an active selection but keeps the current map; a map
    // matching the default with no configurations left clears the extension.
    assert!(device.delete_parameter_map_config("Missing", &default).is_err());
    device.activate_parameter_map_config(Some("Disk"), &default).unwrap();
    device.delete_parameter_map_config("Disk", &default).unwrap();
    let state = device.parameter_map_state().unwrap();
    assert_eq!(state.configs, []);
    assert_eq!(state.active, None);
    assert_eq!(state.current, ["volume", "filter_freq"], "the deleted active map stays as Custom");
    device.activate_parameter_map_config(None, &default).unwrap();
    assert_eq!(device.parameter_map(), None);
    device.save_parameter_map_config("Live", &default).unwrap();
    device.delete_parameter_map_config("Live", &default).unwrap();
    assert_eq!(device.parameter_map(), None, "deleting the last configuration of the default map clears it");
    assert!(device.delete_parameter_map_config("", &default).is_err());
}
