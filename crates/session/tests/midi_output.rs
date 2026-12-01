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
