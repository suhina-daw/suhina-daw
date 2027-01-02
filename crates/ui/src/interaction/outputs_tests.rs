// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_engine::model::ChannelId;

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

/// A track shows the sends it was given and no others, in the order of the tracks they go to.
#[test]
fn a_track_has_the_sends_it_was_given() {
    let mut project = project();
    let channel = |p: &Project, name: &str| p.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel).unwrap();
    let names = |p: &Project, id| send_knobs(p, p.channel(id).unwrap()).into_iter().map(|s| s.name).collect::<Vec<_>>();
    let from = channel(&project, "Bass");
    project.channel_mut(from).unwrap().sends.clear();
    assert!(names(&project, from).is_empty(), "none until one is added");
    for to in ["One", "A Return"] {
        let target = channel(&project, to);
        let sends = &mut project.channel_mut(from).unwrap().sends;
        sends.push(suhina_engine::model::Send { target, level: 0.0, pre_fader: true });
    }
    let order: Vec<String> = project.tracks.iter().map(|t| t.name.clone()).collect();
    let place = |name: &str| order.iter().position(|n| n == name);
    let shown = names(&project, from);
    assert_eq!(shown.len(), 2);
    assert!(place(&shown[0]) < place(&shown[1]), "{shown:?}");
    let knob = &send_knobs(&project, project.channel(from).unwrap())[0];
    assert!(knob.pre_fader && knob.level_db == f64::NEG_INFINITY, "a silent one is there too");
}

/// What a track can be given a send to: every FX track, group and bus.
#[test]
fn a_send_goes_to_any_fx_track_group_or_bus() {
    let project = project();
    let sums = |t: &&Track| {
        t.channel
            .and_then(|id| project.channel(id))
            .is_some_and(|c| matches!(c.role, ChannelRole::Effect | ChannelRole::Submix))
    };
    let expected: Vec<TrackId> = project.tracks.iter().filter(sums).map(|t| t.id).collect();
    assert_eq!(send_targets(&project).iter().map(|t| t.track).collect::<Vec<_>>(), expected);
    assert!(!expected.is_empty());
}
