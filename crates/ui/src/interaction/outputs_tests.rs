// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_engine::model::{ChannelId, Send};

/// Bass into bus One, One into bus Two, Two into Main; the group Drums and the return A Return,
/// both into Main. Every channel is numbered as its track, and Main is channel 100.
fn project() -> Project {
    let track =
        |id: u32, name: &str, bus: bool| Track { channel: Some(ChannelId(id)), bus, ..Track::new(TrackId(id), name) };
    let channel = |id: u32, role: ChannelRole, output: Option<u32>| Channel {
        role,
        output: output.map(ChannelId),
        ..Channel::new(ChannelId(id), format!("C{id}"))
    };
    Project {
        tracks: vec![
            track(1, "Drums", false),
            track(2, "Bass", false),
            track(3, "One", true),
            track(4, "Two", true),
            track(5, "A Return", false),
        ],
        channels: vec![
            channel(100, ChannelRole::Master, None),
            channel(1, ChannelRole::Submix, Some(100)),
            channel(2, ChannelRole::Regular, Some(3)),
            channel(3, ChannelRole::Submix, Some(4)),
            channel(4, ChannelRole::Submix, Some(100)),
            channel(5, ChannelRole::Effect, Some(100)),
        ],
        ..Project::default()
    }
}

fn of<'a>(track: u32, name: &'a str, selection: &'a [TrackId]) -> OutputOf<'a> {
    OutputOf { track: TrackId(track), name, output: None, main: true, selection }
}

#[test]
fn the_targets_are_the_groups_and_buses_with_what_each_plays_into() {
    let targets = output_targets(&project());
    let found: Vec<_> = targets.iter().map(|t| (t.name.as_str(), t.bus, t.plays_into.clone())).collect();
    assert_eq!(found, [("Drums", false, vec![]), ("One", true, vec![TrackId(4)]), ("Two", true, vec![])]);
}

#[test]
fn a_target_that_plays_into_the_track_is_refused_and_says_why() {
    let targets = output_targets(&project());
    let (one, two) = (&targets[1], &targets[2]);
    let selection = [];
    // Two into One would close the loop; One into Two is what it does already.
    let why = refusal(one, &[TrackId(4)], &of(4, "Two", &selection)).unwrap();
    assert!(why.contains("One already plays into Two"), "{why}");
    assert_eq!(refusal(two, &[TrackId(3)], &of(3, "One", &selection)), None);
    assert_eq!(refusal(one, &[TrackId(2)], &of(2, "Bass", &selection)), None);
}

/// A pick routes every selected track, so one that cannot play there refuses it for them all.
#[test]
fn one_selected_track_that_cannot_play_there_refuses_the_target() {
    let targets = output_targets(&project());
    let one = &targets[1];
    let with_two = [TrackId(2), TrackId(4)];
    let why = refusal(one, &with_two, &of(2, "Bass", &with_two)).unwrap();
    assert!(why.contains("a selected track"), "{why}");
    let with_itself = [TrackId(2), TrackId(3)];
    let why = refusal(one, &with_itself, &of(2, "Bass", &with_itself)).unwrap();
    assert!(why.contains("cannot play into itself"), "{why}");
}

/// Every bus has a send knob, silent until it is sent to; a group has one once something sends to
/// it; no track has one to itself.
#[test]
fn sends_go_to_the_returns_then_the_buses_and_to_groups_already_sent_to() {
    let mut project = project();
    let names = |project: &Project| -> Vec<String> {
        send_destinations(project).iter().map(|track| track.name.clone()).collect()
    };
    assert_eq!(names(&project), ["A Return", "One", "Two"]);
    project.channels[2].sends = vec![Send { target: ChannelId(1), level: 1.0, pre_fader: true }];
    assert_eq!(names(&project), ["Drums", "A Return", "One", "Two"]);

    let destinations = send_destinations(&project);
    let bass = send_knobs(&project, &destinations, &project.tracks[1], &project.channels[2]);
    let levels: Vec<_> = bass.iter().map(|knob| (knob.target.0, knob.level_db, knob.pre_fader)).collect();
    let silent = f64::NEG_INFINITY;
    assert_eq!(levels, [(1, 0.0, true), (5, silent, false), (3, silent, false), (4, silent, false)]);
    let one = send_knobs(&project, &destinations, &project.tracks[2], &project.channels[3]);
    assert!(one.iter().all(|knob| knob.target != TrackId(3)), "none to itself");
}
