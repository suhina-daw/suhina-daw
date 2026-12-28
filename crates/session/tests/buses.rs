// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Buses (`docs/spec/buses.md`): adding one and routing tracks into it, loops through outputs and
//! sends, where buses stand, what is refused on one, and deleting, copying and pasting them.

#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions

use serde_json::{Value, json};
use suhina_model::*;
use suhina_session::{Projects, Session};

use crate::support::run;

/// Kick and Snare in the group Drums, Bass and Keys beside it, and A Return; every channel is
/// numbered as its track, and Main is channel 100.
fn session() -> Session {
    let track = |id: u32, name: &str, parent: Option<u32>, notes: bool| Track {
        content: ContentKinds { notes, audio: false },
        channel: Some(ChannelId(id)),
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), name)
    };
    let channel = |id: u32, role: ChannelRole, output: u32| Channel {
        role,
        output: (id != 100).then_some(ChannelId(output)),
        ..Channel::new(ChannelId(id), format!("C{id}"))
    };
    let mut project = Project {
        tracks: vec![
            track(1, "Drums", None, false),
            track(2, "Kick", Some(1), true),
            track(3, "Snare", Some(1), true),
            track(4, "Bass", None, true),
            track(5, "Keys", None, true),
            track(6, "A FX", None, false),
        ],
        channels: vec![
            channel(100, ChannelRole::Master, 0),
            channel(1, ChannelRole::Submix, 100),
            channel(2, ChannelRole::Regular, 1),
            channel(3, ChannelRole::Regular, 1),
            channel(4, ChannelRole::Regular, 100),
            channel(5, ChannelRole::Regular, 100),
            channel(6, ChannelRole::Effect, 100),
        ],
        ..Project::default()
    };
    project.assign_ids().unwrap();
    Session::new(project)
}

fn ok(session: &mut Session, id: &str, params: Value) -> Value {
    run(session, id, params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn names(session: &Session) -> Vec<&str> {
    session.project().tracks.iter().map(|t| t.name.as_str()).collect()
}

fn channel<'a>(session: &'a Session, name: &str) -> &'a Channel {
    let p = session.project();
    let track = p.tracks.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no track {name}"));
    p.channel_of_track(track.id).unwrap()
}

/// The name of the track `name` plays into, "Main" for the main channel.
fn plays_into(session: &Session, name: &str) -> String {
    let p = session.project();
    let Some(output) = channel(session, name).output.and_then(|id| p.channel(id)) else { return "Main".into() };
    p.tracks.iter().find(|t| t.channel == Some(output.id)).map_or_else(|| "Main".to_string(), |t| t.name.clone())
}

#[test]
fn a_bus_goes_after_the_tracks_and_before_the_returns() {
    let mut session = session();
    let before = session.project().clone();
    let first = ok(&mut session, "bus.add", json!({}));
    assert_eq!(first["name"], "Bus");
    ok(&mut session, "bus.add", json!({}));
    ok(&mut session, "bus.add", json!({ "name": " Glue " }));
    assert_eq!(names(&session), ["Drums", "Kick", "Snare", "Bass", "Keys", "Bus", "Bus 2", "Glue", "A FX"]);
    assert_eq!(plays_into(&session, "Bus"), "Main");
    assert_eq!(channel(&session, "Bus").role, ChannelRole::Submix);
    // The lowest free number is taken again.
    ok(&mut session, "track.delete", json!({ "track": "Bus 2" }));
    assert_eq!(ok(&mut session, "bus.add", json!({}))["name"], "Bus 2");

    // project.tracks says it is one.
    let listed = ok(&mut session, "project.tracks", json!({}));
    let roles: Vec<&str> = listed.as_array().unwrap().iter().filter_map(|t| t["role"].as_str()).collect();
    assert_eq!(roles, ["group", "regular", "regular", "regular", "regular", "bus", "bus", "bus", "return"]);

    for _ in 0..5 {
        ok(&mut session, "edit.undo", json!({}));
    }
    assert_eq!(session.project(), &before);

    for params in
        [json!({ "name": "  " }), json!({ "name": 4 }), json!({ "tracks": [] }), json!({ "tracks": ["Nope"] })]
    {
        assert!(run(&mut session, "bus.add", params.clone()).is_err(), "{params}");
        assert_eq!(session.project(), &before, "{params}");
    }
}

#[test]
fn a_new_track_and_a_new_return_keep_the_buses_in_their_place() {
    let mut session = session();
    let bus = ok(&mut session, "bus.add", json!({}))["track"].clone();
    ok(&mut session, "track.add", json!({ "kind": "audio", "name": "Vox" }));
    // One added after a bus goes after the tracks too.
    ok(&mut session, "track.add", json!({ "kind": "audio", "name": "Choir", "after": bus }));
    ok(&mut session, "return.add", json!({}));
    assert_eq!(names(&session), ["Drums", "Kick", "Snare", "Bass", "Keys", "Vox", "Choir", "Bus", "A FX", "B FX"]);
}

#[test]
fn tracks_are_routed_to_a_new_bus_in_one_step_and_stay_where_they_are() {
    let mut session = session();
    let before = session.project().clone();
    ok(&mut session, "bus.add", json!({ "tracks": ["Kick", "Bass"] }));
    assert_eq!(names(&session), ["Drums", "Kick", "Snare", "Bass", "Keys", "Bus", "A FX"]);
    assert_eq!(session.project().track(TrackId(2)).unwrap().parent, Some(TrackId(1)), "Kick stays in its group");
    assert_eq!(plays_into(&session, "Kick"), "Bus");
    assert_eq!(plays_into(&session, "Bass"), "Bus");
    assert_eq!(plays_into(&session, "Bus"), "Main", "they played into different places");
    ok(&mut session, "edit.undo", json!({}));
    assert_eq!(session.project(), &before);

    // Every track of one group: its processing stays in their path.
    ok(&mut session, "bus.add", json!({ "tracks": ["Kick", "Snare"] }));
    assert_eq!(plays_into(&session, "Bus"), "Drums");
    ok(&mut session, "edit.undo", json!({}));

    // A group with its tracks: they reach the bus through the group.
    ok(&mut session, "bus.add", json!({ "tracks": ["Drums", "Kick", "Snare", "A FX"] }));
    assert_eq!(plays_into(&session, "Drums"), "Bus");
    assert_eq!(plays_into(&session, "Kick"), "Drums");
    assert_eq!(plays_into(&session, "A FX"), "Bus", "a return may play into a bus");
    assert_eq!(plays_into(&session, "Bus"), "Main");
}

#[test]
fn several_tracks_are_routed_into_a_bus_in_one_step() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({}));
    let before = session.project().clone();
    assert_eq!(ok(&mut session, "track.setOutput", json!({ "tracks": ["Kick", "Bass"], "to": "Bus" }))["to"], "Bus");
    assert_eq!((plays_into(&session, "Kick"), plays_into(&session, "Bass")), ("Bus".into(), "Bus".into()));
    ok(&mut session, "edit.undo", json!({}));
    assert_eq!(session.project(), &before);
    for params in [
        json!({ "tracks": [], "to": "Bus" }),
        json!({ "track": "Kick", "tracks": ["Bass"], "to": "Bus" }),
        json!({ "to": "Bus" }),
        // One bad route refuses them all.
        json!({ "tracks": ["Bass", "Bus"], "to": "Bus" }),
    ] {
        assert!(run(&mut session, "track.setOutput", params.clone()).is_err(), "{params}");
        assert_eq!(session.project(), &before, "{params}");
    }
}

/// A loop through outputs, through sends and through both is refused, for a bus and for a group:
/// `track.setOutput` followed outputs only, so a group that sends into another could be made its
/// output.
#[test]
fn a_route_that_closes_a_loop_is_refused() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({ "name": "One" }));
    ok(&mut session, "bus.add", json!({ "name": "Two" }));
    ok(&mut session, "track.setOutput", json!({ "track": "One", "to": "Two" }));
    let refused = |session: &mut Session, track: &str, to: &str| {
        let before = session.project().clone();
        let error = run(session, "track.setOutput", json!({ "track": track, "to": to })).unwrap_err();
        assert!(error.contains(track) && error.contains(to), "{error}");
        assert_eq!(session.project(), &before);
    };
    refused(&mut session, "One", "One");
    refused(&mut session, "Two", "One");

    // Drums sends into One, which plays into Two: neither may play into Drums.
    ok(&mut session, "track.setSend", json!({ "track": "Drums", "return": "One", "level": -6 }));
    refused(&mut session, "One", "Drums");
    refused(&mut session, "Two", "Drums");
    // Nor may either send there.
    assert!(run(&mut session, "track.setSend", json!({ "track": "Two", "return": "Drums", "level": -6 })).is_err());

    // The same between two groups, by an output and by moving one into the other.
    ok(&mut session, "track.group", json!({ "tracks": ["Bass", "Keys"], "name": "Tonal" }));
    ok(&mut session, "track.setSend", json!({ "track": "Drums", "return": "Tonal", "level": 0 }));
    refused(&mut session, "Tonal", "Drums");
    let before = session.project().clone();
    assert!(run(&mut session, "track.setGroup", json!({ "track": "Tonal", "group": "Drums" })).is_err());
    assert_eq!(session.project(), &before);
}

#[test]
fn a_bus_takes_sends_from_the_start() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({}));
    ok(&mut session, "track.setSend", json!({ "track": "Bass", "return": "Bus", "level": -6 }));
    ok(&mut session, "track.setSendMode", json!({ "track": "Bass", "return": "Bus", "mode": "pre" }));
    let bus = channel(&session, "Bus").id;
    let sends = &channel(&session, "Bass").sends;
    assert_eq!(sends.len(), 1);
    assert!(sends[0].target == bus && sends[0].pre_fader);
}

#[test]
fn what_a_bus_cannot_be_or_hold_is_refused() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({}));
    let before = session.project().clone();
    for (id, params) in [
        ("track.setGroup", json!({ "track": "Bass", "group": "Bus" })),
        ("track.moveTo", json!({ "tracks": ["Bass"], "target": "Bus", "placement": "inside" })),
        ("track.ungroup", json!({ "track": "Bus" })),
        ("track.setArm", json!({ "track": "Bus", "armed": true })),
        ("track.freeze", json!({ "track": "Bus" })),
        ("track.setAudioInput", json!({ "track": "Bus", "input": "1" })),
        ("track.setMidiInput", json!({ "track": "Bus", "port": "none" })),
        ("track.setMidiOutput", json!({ "track": "Bus", "to": "Synth" })),
        ("clip.create", json!({ "track": "Bus", "start": 0, "length": 4 })),
        ("device.add", json!({ "track": "Bus", "id": "fm-synth" })),
        ("device.add", json!({ "track": "Bus", "id": "pitch" })),
    ] {
        assert!(run(&mut session, id, params.clone()).is_err(), "{id} {params}");
        assert_eq!(session.project(), &before, "{id} {params}");
    }
    assert!(!session.is_armed(before.tracks.iter().find(|t| t.bus).unwrap().id));
    // An effect goes on one.
    ok(&mut session, "device.add", json!({ "track": "Bus", "id": "utility" }));
    assert_eq!(channel(&session, "Bus").devices.len(), 1);
}

/// A bus and an FX track stand anywhere in the list, and moving one changes nothing it plays
/// (docs/spec/fx-tracks.md).
#[test]
fn buses_and_fx_tracks_stand_anywhere_and_play_as_before() {
    let mut session = session();
    for name in ["One", "Two"] {
        ok(&mut session, "bus.add", json!({ "name": name }));
    }
    let to = |tracks: &[&str], target: &str, placement: &str| json!({ "tracks": tracks, "target": target, "placement": placement });
    let channels = session.project().channels.clone();
    ok(&mut session, "track.moveTo", to(&["Two"], "Drums", "before"));
    ok(&mut session, "track.moveTo", to(&["A FX"], "Bass", "after"));
    assert_eq!(names(&session), ["Two", "Drums", "Kick", "Snare", "Bass", "A FX", "Keys", "One"]);
    // Back to the end, where a new track goes before them and a new bus after the last bus.
    ok(&mut session, "track.moveTo", to(&["A FX"], "One", "after"));
    assert_eq!(session.project().channels, channels, "only their places changed");
    ok(&mut session, "track.add", json!({ "kind": "midi", "name": "New" }));
    ok(&mut session, "bus.add", json!({ "name": "Three" }));
    assert_eq!(names(&session)[5..], ["Keys", "New", "One", "Three", "A FX"]);
    // One added after a track among them goes there, and one after an FX track at the end before them.
    ok(&mut session, "track.add", json!({ "kind": "midi", "name": "Up", "after": "Two" }));
    ok(&mut session, "track.add", json!({ "kind": "midi", "name": "Last", "after": "A FX" }));
    assert_eq!(names(&session)[..2], ["Two", "Up"]);
    assert_eq!(names(&session)[7..], ["New", "Last", "One", "Three", "A FX"]);
    // Out of its group with no place named: after the tracks, not after the buses.
    ok(&mut session, "track.setGroup", json!({ "track": "Kick", "group": "none" }));
    assert_eq!(names(&session)[7..10], ["Last", "Kick", "One"]);
    assert_eq!(session.project().validate(), Ok(()));
}

/// In a folder they play as before, and a copy of the folder has routes of its own.
#[test]
fn a_folder_holds_buses_and_fx_tracks_and_is_copied_with_them() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({}));
    ok(&mut session, "track.setOutput", json!({ "track": "A FX", "to": "Drums" }));
    let channels = session.project().channels.clone();
    ok(&mut session, "track.folder", json!({ "tracks": ["Bass", "Bus", "A FX"], "name": "Room" }));
    assert_eq!(inside(&session, "Room"), ["Bass", "Bus", "A FX"]);
    assert_eq!(session.project().channels, channels);
    ok(&mut session, "track.setSend", json!({ "track": "Bass", "return": "A FX", "level": -6 }));
    ok(&mut session, "track.duplicate", json!({ "tracks": ["Room"] }));
    assert_eq!(channel(&session, "Bass (2)").sends[0].target, channel(&session, "A FX (2)").id);
    assert_eq!(plays_into(&session, "A FX (2)"), "Drums");
    assert_eq!(session.project().validate(), Ok(()));
}

/// Grouped, they play into the group as every track does, whichever way they get there; one that
/// was given an output keeps it, and so does one the group itself sends to, as it would feed itself.
#[test]
fn buses_and_fx_tracks_are_grouped_as_other_tracks_are() {
    let mut session = session();
    ok(&mut session, "return.add", json!({}));
    ok(&mut session, "bus.add", json!({ "name": "One", "tracks": ["Bass", "Keys"] }));
    ok(&mut session, "bus.add", json!({ "name": "Two" }));

    // The FX tracks in a group of their own, one fader for them all.
    ok(&mut session, "track.group", json!({ "tracks": ["A FX", "B FX"], "name": "Effects" }));
    assert_eq!(inside(&session, "Effects"), ["A FX", "B FX"]);
    assert_eq!((plays_into(&session, "A FX"), plays_into(&session, "B FX")), ("Effects".into(), "Effects".into()));
    ok(&mut session, "track.setSend", json!({ "track": "Bass", "return": "A FX", "level": -6 }));
    // Out again it plays where the others do.
    ok(&mut session, "track.setGroup", json!({ "track": "A FX", "group": "none" }));
    assert_eq!(plays_into(&session, "A FX"), "Main");

    // A bus with the tracks that feed it: they reach the group through it.
    ok(&mut session, "track.group", json!({ "tracks": ["Bass", "Keys", "One"], "name": "Band" }));
    for (track, to) in [("Bass", "One"), ("Keys", "One"), ("One", "Band"), ("Band", "Main")] {
        assert_eq!(plays_into(&session, track), to, "{track}");
    }
    ok(&mut session, "edit.undo", json!({}));
    let params = json!({ "tracks": ["Bass", "Keys", "One"], "target": "Drums", "placement": "inside" });
    ok(&mut session, "track.moveTo", params);
    for (track, to) in [("Bass", "One"), ("Keys", "One"), ("One", "Drums")] {
        assert_eq!(plays_into(&session, track), to, "{track}");
    }
    ok(&mut session, "edit.undo", json!({}));

    // Given an output, it keeps it in and out of a group.
    ok(&mut session, "track.setOutput", json!({ "track": "A FX", "to": "Two" }));
    ok(&mut session, "track.setGroup", json!({ "track": "A FX", "group": "Drums" }));
    assert_eq!(plays_into(&session, "A FX"), "Two");
    ok(&mut session, "track.setGroup", json!({ "track": "A FX", "group": "none" }));
    assert_eq!(plays_into(&session, "A FX"), "Two");

    // The group sends to it: it goes in and plays past the group; into it, the send is refused.
    ok(&mut session, "track.setOutput", json!({ "track": "A FX", "to": "main" }));
    ok(&mut session, "track.setSend", json!({ "track": "Drums", "return": "A FX", "level": -6 }));
    ok(&mut session, "track.setGroup", json!({ "track": "A FX", "group": "Drums" }));
    assert_eq!((plays_into(&session, "A FX"), inside(&session, "Drums").len()), ("Main".into(), 3));
    assert!(run(&mut session, "track.setOutput", json!({ "track": "A FX", "to": "Drums" })).is_err());
    ok(&mut session, "track.setGroup", json!({ "track": "Two", "group": "Drums" }));
    assert!(run(&mut session, "track.setSend", json!({ "track": "Drums", "return": "Two", "level": -6 })).is_err());

    // Tracks that all play into a bus keep it after the group they are put in.
    ok(&mut session, "track.group", json!({ "tracks": ["Bass", "Keys"], "name": "Low" }));
    assert_eq!((plays_into(&session, "Bass"), plays_into(&session, "Low")), ("Low".into(), "One".into()));
    assert_eq!(session.project().validate(), Ok(()));
    ok(&mut session, "track.ungroup", json!({ "track": "Effects" }));
    assert_eq!(plays_into(&session, "B FX"), "Main");
}

/// The tracks directly inside the group or folder `name`.
fn inside(session: &Session, name: &str) -> Vec<String> {
    let p = session.project();
    let holder = p.tracks.iter().find(|t| t.name == name).map(|t| t.id);
    p.tracks.iter().filter(|t| t.parent.is_some() && t.parent == holder).map(|t| t.name.clone()).collect()
}

#[test]
fn the_only_track_moves_before_the_first_bus() {
    let mut session = Session::new(Project::default());
    ok(&mut session, "track.add", json!({ "kind": "midi", "name": "Solo" }));
    ok(&mut session, "bus.add", json!({}));
    ok(&mut session, "track.moveTo", json!({ "tracks": ["Solo"], "target": "Bus", "placement": "before" }));
    assert_eq!(names(&session), ["Solo", "Bus"]);
}

#[test]
fn a_deleted_bus_passes_its_tracks_on_to_where_it_played() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({ "name": "One", "tracks": ["Kick", "Bass"] }));
    ok(&mut session, "bus.add", json!({ "name": "Two", "tracks": ["One"] }));
    ok(&mut session, "track.setOutput", json!({ "track": "Two", "to": "Drums" }));
    // Kick and Bass play into One, One into Two and Two into Drums; Keys sends into One.
    ok(&mut session, "track.setSend", json!({ "track": "Keys", "return": "One", "level": -6 }));
    ok(&mut session, "device.add", json!({ "track": "One", "id": "utility" }));
    let before = session.project().clone();

    // Neither asks to confirm, whatever the bus holds and whoever plays into it.
    ok(&mut session, "track.delete", json!({ "track": "One" }));
    assert_eq!(plays_into(&session, "Bass"), "Two");
    assert!(channel(&session, "Keys").sends.is_empty(), "the send into it went with it");
    ok(&mut session, "edit.undo", json!({}));
    assert_eq!(session.project(), &before);

    // Both at once, in either order: past every deleted bus.
    for tracks in [["One", "Two"], ["Two", "One"]] {
        ok(&mut session, "track.delete", json!({ "tracks": tracks }));
        assert_eq!((plays_into(&session, "Kick"), plays_into(&session, "Bass")), ("Drums".into(), "Drums".into()));
        assert!(session.project().tracks.iter().all(|t| !t.bus));
        ok(&mut session, "edit.undo", json!({}));
        assert_eq!(session.project(), &before);
    }

    // An empty bus stays when its tracks leave.
    ok(&mut session, "track.setOutput", json!({ "tracks": ["Kick", "Bass"], "to": "main" }));
    ok(&mut session, "track.delete", json!({ "tracks": ["Kick", "Bass"] }));
    assert!(names(&session).contains(&"One"));
}

#[test]
fn a_duplicated_bus_starts_with_nothing_playing_into_it() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({ "name": "One", "tracks": ["Kick", "Snare"] }));
    ok(&mut session, "bus.add", json!({ "name": "Two" }));
    ok(&mut session, "track.setVolume", json!({ "tracks": ["One"], "db": -6 }));
    ok(&mut session, "track.setSend", json!({ "track": "One", "return": "A FX", "level": -12 }));
    ok(&mut session, "track.setSend", json!({ "track": "One", "return": "Two", "level": -12 }));
    ok(&mut session, "device.add", json!({ "track": "One", "id": "utility" }));
    ok(&mut session, "track.duplicate", json!({ "tracks": ["One"] }));
    assert_eq!(names(&session)[5..], ["One", "One (2)", "Two", "A FX"]);
    assert_eq!(plays_into(&session, "Kick"), "One", "the tracks stay with the original");
    assert_eq!(plays_into(&session, "One (2)"), "Drums", "its output is copied, a group's too");
    let (one, copy) = (channel(&session, "One"), channel(&session, "One (2)"));
    assert_eq!((copy.volume, &copy.sends, copy.devices.len()), (one.volume, &one.sends, 1));
    let copied = session.project().tracks.iter().find(|t| t.name == "One (2)").unwrap();
    assert!(copied.bus);
    assert!(session.project().launcher.columns.iter().all(|c| c.track != copied.id), "no clip slots");
}

#[test]
fn copied_tracks_play_into_the_copy_of_their_bus_or_stay_with_the_original() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({ "tracks": ["Bass", "Keys"] }));
    ok(&mut session, "track.setSend", json!({ "track": "Kick", "return": "Bus", "level": -6 }));

    // Without the bus: the copy plays where the original does, and sends there.
    ok(&mut session, "track.duplicate", json!({ "tracks": ["Bass", "Kick"] }));
    assert_eq!(plays_into(&session, "Bass (2)"), "Bus");
    let bus = channel(&session, "Bus").id;
    assert_eq!(channel(&session, "Kick (2)").sends.iter().map(|s| s.target).collect::<Vec<_>>(), [bus]);
    ok(&mut session, "edit.undo", json!({}));

    // With it: the copies play into the copy, each on its side of the border.
    ok(&mut session, "track.duplicate", json!({ "tracks": ["Bass", "Kick", "Bus"] }));
    assert_eq!(plays_into(&session, "Bass (2)"), "Bus (2)");
    assert_eq!(plays_into(&session, "Bass"), "Bus");
    let copy = channel(&session, "Bus (2)").id;
    assert_eq!(channel(&session, "Kick (2)").sends.iter().map(|s| s.target).collect::<Vec<_>>(), [copy]);
    let places = names(&session);
    assert_eq!(places[places.len() - 3..], ["Bus", "Bus (2)", "A FX"]);
}

/// A track copied from its bus and pasted after that bus is gone plays into Main, never into a
/// bus that has taken the old one's id since.
#[test]
fn a_paste_does_not_find_a_deleted_bus_again() {
    let mut session = session();
    ok(&mut session, "bus.add", json!({ "tracks": ["Bass"] }));
    let old = channel(&session, "Bus").id;
    ok(&mut session, "track.copy", json!({ "tracks": ["Bass"] }));
    ok(&mut session, "track.delete", json!({ "track": "Bus" }));
    ok(&mut session, "bus.add", json!({ "name": "Other" }));
    assert_eq!(channel(&session, "Other").id, old, "the id is used again");
    ok(&mut session, "track.paste", json!({}));
    assert_eq!(plays_into(&session, "Bass (2)"), "Main");
}

#[test]
fn a_track_pasted_in_another_project_plays_into_main() {
    let mut projects = Projects::new();
    let one = projects.add(session(), None).unwrap();
    let two = projects.add(session(), None).unwrap();
    projects.switch(one).unwrap();
    run(&mut projects, "bus.add", json!({ "tracks": ["Bass"] })).unwrap();
    run(&mut projects, "track.rename", json!({ "track": "Bass", "name": "Sub" })).unwrap();
    run(&mut projects, "track.rename", json!({ "track": "Keys", "name": "Pad" })).unwrap();
    run(&mut projects, "track.setSend", json!({ "track": "Pad", "return": "Bus", "level": -6 })).unwrap();
    run(&mut projects, "track.copy", json!({ "tracks": ["Sub", "Pad"] })).unwrap();
    projects.switch(two).unwrap();
    // A bus of this project under the ids the other one has.
    run(&mut projects, "bus.add", json!({ "name": "Here" })).unwrap();
    run(&mut projects, "track.paste", json!({})).unwrap();
    let there = projects.get(two).unwrap();
    assert_eq!(channel(there, "Here").id, channel(projects.get(one).unwrap(), "Bus").id);
    assert_eq!(plays_into(there, "Sub"), "Main");
    assert!(channel(there, "Pad").sends.is_empty());
}

/// An FX track put after the last track stays among the tracks, and one put beside an FX track at the
/// edge, or with `atEdge`, stays there (docs/spec/fx-tracks.md). New tracks go after the first kind and
/// before the second, and putting it in a group forgets it.
#[test]
fn an_fx_track_stays_among_the_tracks_or_at_the_edge() {
    let mut s = session();
    ok(&mut s, "return.add", json!({ "name": "B FX" }));
    let edge = |s: &Session| -> Vec<String> {
        let p = s.project();
        p.tracks.iter().filter(|t| p.at_the_edge(t.id)).map(|t| t.name.clone()).collect()
    };
    assert_eq!(edge(&s), ["A FX", "B FX"]);
    ok(&mut s, "track.moveTo", json!({ "tracks": ["A FX"], "target": "Keys", "placement": "after" }));
    assert_eq!(edge(&s), ["B FX"]);
    ok(&mut s, "track.add", json!({ "kind": "midi", "name": "New" }));
    assert_eq!(names(&s), ["Drums", "Kick", "Snare", "Bass", "Keys", "A FX", "New", "B FX"]);
    ok(&mut s, "track.moveTo", json!({ "tracks": ["A FX"], "target": "B FX", "placement": "before" }));
    assert_eq!(edge(&s), ["A FX", "B FX"], "beside one at the edge");
    ok(&mut s, "track.moveTo", json!({ "tracks": ["B FX", "A FX"], "target": "New", "placement": "after" }));
    assert_eq!(edge(&s), [""; 0], "both among the tracks");
    ok(&mut s, "track.moveTo", json!({ "tracks": ["B FX"], "target": "A FX", "placement": "after", "atEdge": true }));
    assert_eq!(edge(&s), ["B FX"]);
    ok(&mut s, "track.moveTo", json!({ "tracks": ["A FX"], "target": "Drums", "placement": "inside" }));
    ok(&mut s, "track.setGroup", json!({ "track": "A FX", "group": "none" }));
    assert_eq!(edge(&s), ["B FX", "A FX"], "out of a group it goes where a new one does");
    let refused =
        run(&mut s, "track.moveTo", json!({ "tracks": ["A FX"], "target": "Keys", "placement": "after", "atEdge": 1 }));
    assert!(refused.is_err());
}
