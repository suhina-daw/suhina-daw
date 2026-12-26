// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A track's MIDI output (`docs/spec/midi-output.md`) through `track.setMidiOutput`: a port or
//! another track and a channel, saved as an edit that undo takes back, and a route that would
//! send notes back round refused. The routing and timing themselves are tested in the engine.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::json;
use suhina_session::{Projects, Session};

use crate::support::run;

/// A project with three MIDI tracks, and their ids.
fn three_midi_tracks() -> (Projects, Vec<u64>) {
    let mut projects = Projects::new();
    projects.add(Session::new(suhina_session::blank_project()), None).unwrap();
    run(&mut projects, "track.add", json!({ "kind": "midi", "count": 3 })).unwrap();
    let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
    let ids = tracks
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["plays"] == json!("notes"))
        .map(|t| t["id"].as_u64().unwrap())
        .collect();
    (projects, ids)
}

#[test]
fn a_track_sends_to_a_port_or_a_track_and_undo_takes_it_back() {
    let (mut projects, ids) = three_midi_tracks();
    assert!(ids.len() >= 3, "{ids:?}");
    let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
    assert_eq!(tracks[0]["midi_output"], json!({ "to": "none", "channel": null }));

    let set =
        run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": "Synth", "channel": 9 })).unwrap();
    assert_eq!(set["midi_output"], json!({ "to": "Synth", "channel": 9 }));
    let to_track = format!("track:{}", ids[1]);
    let set = run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to_track })).unwrap();
    assert_eq!(set["midi_output"], json!({ "to": { "track": ids[1] }, "channel": 9 }));
    run(&mut projects, "edit.undo", json!({})).unwrap();
    let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
    let first = tracks.as_array().unwrap().iter().find(|t| t["id"] == json!(ids[0])).unwrap();
    assert_eq!(first["midi_output"], json!({ "to": "Synth", "channel": 9 }));
}

#[test]
fn a_route_that_would_go_round_is_refused() {
    let (mut projects, ids) = three_midi_tracks();
    let to = |id: u64| format!("track:{id}");
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to(ids[1]) })).unwrap();
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[1], "to": to(ids[2]) })).unwrap();
    for (from, back) in [(ids[1], ids[0]), (ids[2], ids[0]), (ids[2], ids[1]), (ids[0], ids[0])] {
        let refused = run(&mut projects, "track.setMidiOutput", json!({ "track": from, "to": to(back) }));
        assert!(refused.is_err(), "{from} to {back}");
    }
    for bad in [
        json!({ "track": ids[0], "channel": 17 }),
        json!({ "track": ids[0], "to": "" }),
        json!({ "track": ids[0], "to": "track:999" }),
        json!({ "track": ids[0], "to": 3 }),
    ] {
        assert!(run(&mut projects, "track.setMidiOutput", bad.clone()).is_err(), "{bad}");
    }
}

/// The MIDI output of track `id` in `project.tracks`.
fn output_of(projects: &mut Projects, id: u64) -> serde_json::Value {
    let tracks = run(projects, "project.tracks", json!({})).unwrap();
    tracks.as_array().unwrap().iter().find(|t| t["id"] == json!(id)).unwrap()["midi_output"].clone()
}

#[test]
fn redo_brings_a_changed_output_back() {
    let (mut projects, ids) = three_midi_tracks();
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": "Synth", "channel": 9 })).unwrap();
    run(&mut projects, "edit.undo", json!({})).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "none", "channel": null }));
    run(&mut projects, "edit.redo", json!({})).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "Synth", "channel": 9 }));

    // A track destination comes back too, with the channel the route kept.
    let to_track = format!("track:{}", ids[1]);
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to_track })).unwrap();
    run(&mut projects, "edit.undo", json!({})).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "Synth", "channel": 9 }));
    run(&mut projects, "edit.redo", json!({})).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": { "track": ids[1] }, "channel": 9 }));
}

#[test]
fn malformed_tracks_and_channels_are_refused() {
    let (mut projects, ids) = three_midi_tracks();
    for bad in [
        json!({ "to": "Synth" }),
        json!({ "track": [1], "to": "Synth" }),
        json!({ "track": 999, "to": "Synth" }),
        json!({ "track": ids[0], "channel": "9" }),
        json!({ "track": ids[0], "channel": -1 }),
    ] {
        assert!(run(&mut projects, "track.setMidiOutput", bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "none", "channel": null }));
}

#[test]
fn a_port_named_like_a_keyword_is_chosen_with_port() {
    let (mut projects, ids) = three_midi_tracks();
    for name in ["none", "track:Keys", " Spaced "] {
        let to = format!("port:{name}");
        let set = run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to })).unwrap();
        assert_eq!(set["midi_output"]["to"], json!(name));
    }
    assert!(run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": "port:" })).is_err());
}

#[test]
fn deleting_the_destination_clears_the_route_and_undo_brings_it_back() {
    let (mut projects, ids) = three_midi_tracks();
    let to = format!("track:{}", ids[2]);
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to, "channel": 3 })).unwrap();
    run(&mut projects, "track.delete", json!({ "track": ids[2] })).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "none", "channel": 3 }));
    // A track added now (which may take the deleted track's id) gets nothing from it.
    run(&mut projects, "track.add", json!({ "kind": "midi" })).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": "none", "channel": 3 }));
    run(&mut projects, "edit.undo", json!({})).unwrap();
    run(&mut projects, "edit.undo", json!({})).unwrap();
    assert_eq!(output_of(&mut projects, ids[0]), json!({ "to": { "track": ids[2] }, "channel": 3 }));
}

#[test]
fn copies_of_a_sender_and_its_destination_send_to_each_other() {
    let (mut projects, ids) = three_midi_tracks();
    let to = format!("track:{}", ids[1]);
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to })).unwrap();
    let before: Vec<u64> = {
        let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
        tracks.as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect()
    };
    let new_ids = |projects: &mut Projects, known: &[u64]| -> Vec<u64> {
        let tracks = run(projects, "project.tracks", json!({})).unwrap();
        tracks.as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).filter(|id| !known.contains(id)).collect()
    };
    run(&mut projects, "track.duplicate", json!({ "tracks": [ids[0], ids[1]] })).unwrap();
    let copies = new_ids(&mut projects, &before);
    assert_eq!(copies.len(), 2, "{copies:?}");
    assert_eq!(output_of(&mut projects, copies[0])["to"], json!({ "track": copies[1] }));
    // A copy of the sender alone sends where the sender does.
    let known: Vec<u64> = before.iter().chain(&copies).copied().collect();
    run(&mut projects, "track.copy", json!({ "tracks": [ids[0]] })).unwrap();
    run(&mut projects, "track.paste", json!({})).unwrap();
    let pasted = new_ids(&mut projects, &known);
    assert_eq!(output_of(&mut projects, pasted[0])["to"], json!({ "track": ids[1] }));
    // Cut together and pasted, the pair keeps its route.
    run(&mut projects, "track.cut", json!({ "tracks": [ids[0], ids[1]] })).unwrap();
    let known: Vec<u64> = known.iter().chain(&pasted).copied().filter(|id| *id != ids[0] && *id != ids[1]).collect();
    run(&mut projects, "track.paste", json!({})).unwrap();
    let back = new_ids(&mut projects, &known);
    assert_eq!(back.len(), 2, "{back:?}");
    assert_eq!(output_of(&mut projects, back[0])["to"], json!({ "track": back[1] }));
}

#[test]
fn a_copied_sender_does_not_send_to_a_track_that_took_its_deleted_destinations_id() {
    let (mut projects, ids) = three_midi_tracks();
    // The destination is the track with the highest id, the one a new track takes once it is gone.
    let destination = {
        let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
        tracks.as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).max().unwrap()
    };
    assert!(destination != ids[0]);
    let to = format!("track:{destination}");
    run(&mut projects, "track.setMidiOutput", json!({ "track": ids[0], "to": to, "channel": 5 })).unwrap();
    run(&mut projects, "track.copy", json!({ "tracks": [ids[0]] })).unwrap();
    run(&mut projects, "track.delete", json!({ "track": destination })).unwrap();
    run(&mut projects, "track.add", json!({ "kind": "midi" })).unwrap();
    let after: Vec<u64> = {
        let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
        tracks.as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect()
    };
    assert!(after.contains(&destination), "the new track takes the deleted destination's id: {after:?}");
    run(&mut projects, "track.paste", json!({})).unwrap();
    let tracks = run(&mut projects, "project.tracks", json!({})).unwrap();
    let pasted = tracks.as_array().unwrap().iter().find(|t| !after.contains(&t["id"].as_u64().unwrap())).unwrap();
    assert_eq!(pasted["midi_output"], json!({ "to": "none", "channel": 5 }));
}
