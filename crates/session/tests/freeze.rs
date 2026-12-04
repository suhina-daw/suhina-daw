// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The freeze commands (`docs/spec/track-freeze.md` › Commands): freezing and unfreezing a track
//! with undo, which tracks can be frozen, a frozen track and arming, and the malformed inputs.

use serde_json::json;
use suhina_model::TrackId;
use suhina_session::{Session, blank_project};

use crate::support::run;

fn frozen(session: &Session, track: TrackId) -> bool {
    session.project().track(track).is_some_and(|t| t.frozen)
}

#[test]
fn freeze_and_unfreeze_set_the_flag_with_undo_and_redo() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let answer = run(&mut session, "track.freeze", json!({ "track": track.0 })).unwrap();
    assert_eq!(answer, json!({ "track": track.0, "frozen": true }));
    assert!(frozen(&session, track));
    let listed = run(&mut session, "project.tracks", json!({})).unwrap();
    let entry = listed.as_array().unwrap().iter().find(|t| t["id"] == track.0).unwrap();
    assert_eq!(entry["frozen"], true);

    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(!frozen(&session, track), "undo unfreezes");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert!(frozen(&session, track), "redo freezes again");

    let answer = run(&mut session, "track.unfreeze", json!({ "track": track.0 })).unwrap();
    assert_eq!(answer, json!({ "track": track.0, "frozen": false }));
    assert!(!frozen(&session, track));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(frozen(&session, track), "undoing an unfreeze freezes again");
}

#[test]
fn a_track_is_named_by_id_or_name_and_freezing_twice_changes_nothing() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    run(&mut session, "track.rename", json!({ "track": track.0, "name": "Pads" })).unwrap();
    run(&mut session, "track.freeze", json!({ "track": "Pads" })).unwrap();
    run(&mut session, "track.freeze", json!({ "track": track.0 })).unwrap();
    assert!(frozen(&session, track));
}

#[test]
fn a_group_a_return_and_a_folder_cannot_be_frozen() {
    let mut session = Session::new(blank_project());
    let first = session.project().tracks[0].id;
    let returns: Vec<TrackId> = session
        .project()
        .tracks
        .iter()
        .filter(|t| {
            t.channel
                .and_then(|c| session.project().channel(c))
                .is_some_and(|c| c.role == suhina_model::ChannelRole::Effect)
        })
        .map(|t| t.id)
        .collect();
    assert!(!returns.is_empty(), "the blank project has returns");
    for id in &returns {
        assert!(run(&mut session, "track.freeze", json!({ "track": id.0 })).is_err(), "return {id:?}");
    }

    let group = run(&mut session, "track.group", json!({ "tracks": [first.0], "name": "Band" })).unwrap();
    let group = group["track"].as_u64().unwrap();
    let error = run(&mut session, "track.freeze", json!({ "track": group })).unwrap_err();
    assert!(error.contains("not a group"), "{error}");

    let second = session
        .project()
        .tracks
        .iter()
        .find(|t| t.parent.is_none() && t.id.0 != group as u32 && t.channel.is_some())
        .map(|t| t.id)
        .unwrap();
    let folder = run(&mut session, "track.folder", json!({ "tracks": [second.0] })).unwrap();
    let folder = folder["track"].as_u64().unwrap();
    let error = run(&mut session, "track.freeze", json!({ "track": folder })).unwrap_err();
    assert!(error.contains("folder"), "{error}");

    assert!(session.project().tracks.iter().all(|t| !t.frozen), "nothing was frozen");
}

#[test]
fn an_armed_track_is_not_frozen_and_a_frozen_one_is_not_armed() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    run(&mut session, "track.setArm", json!({ "track": track.0, "armed": true })).unwrap();
    let error = run(&mut session, "track.freeze", json!({ "track": track.0 })).unwrap_err();
    assert!(error.contains("armed"), "{error}");
    run(&mut session, "track.setArm", json!({ "track": track.0, "armed": false })).unwrap();

    run(&mut session, "track.freeze", json!({ "track": track.0 })).unwrap();
    let error = run(&mut session, "track.setArm", json!({ "track": track.0, "armed": true })).unwrap_err();
    assert!(error.contains("frozen"), "{error}");
    assert!(!session.is_armed(track));
    // Disarming a frozen track is fine.
    run(&mut session, "track.setArm", json!({ "track": track.0, "armed": false })).unwrap();
}

#[test]
fn malformed_parameters_are_refused() {
    let mut session = Session::new(blank_project());
    for id in ["track.freeze", "track.unfreeze"] {
        assert!(run(&mut session, id, json!({})).is_err(), "{id}: no track");
        assert!(run(&mut session, id, json!({ "track": 9999 })).is_err(), "{id}: unknown id");
        assert!(run(&mut session, id, json!({ "track": "No such track" })).is_err(), "{id}: unknown name");
        assert!(run(&mut session, id, json!({ "track": [1, 2] })).is_err(), "{id}: wrong type");
    }
    assert!(session.project().tracks.iter().all(|t| !t.frozen));
}
