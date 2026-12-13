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

/// The demo project with a device on track 1, which is frozen when `frozen` says so.
fn demo(frozen: bool) -> Result<Session, String> {
    let mut session = Session::new(suhina_session::demo_project());
    for track in [1, 2] {
        run(&mut session, "device.add", json!({ "track": track, "id": "utility" }))?;
    }
    if frozen {
        run(&mut session, "track.freeze", json!({ "track": 1 }))?;
    }
    Ok(session)
}

#[test]
fn the_clips_and_devices_of_a_frozen_track_cannot_be_changed() {
    let note = json!([{ "time": 1.0, "length": 1.0, "key": 61 }]);
    let last = demo(false).unwrap().project().channel_of_track(TrackId(1)).unwrap().devices.len() - 1;
    let edits = [
        ("devices", "device.setParam", json!({ "track": 1, "device": last, "param": "gain", "value": -9.0 })),
        ("devices", "device.add", json!({ "track": 1, "id": "utility" })),
        ("devices", "device.remove", json!({ "track": 1, "device": last })),
        ("devices", "device.setEnabled", json!({ "track": 1, "device": last, "enabled": false })),
        ("clips", "note.add", json!({ "track": 1, "index": 0, "notes": note })),
        ("clips", "clip.move", json!({ "track": 1, "index": 0, "start": 64.0 })),
        ("clips", "clip.move", json!({ "track": 1, "index": 0, "start": 64.0, "toTrack": 2 })),
        ("clips", "clip.move", json!({ "track": 2, "index": 0, "start": 64.0, "toTrack": 1 })),
        ("clips", "clip.create", json!({ "track": 1, "start": 200.0 })),
        ("clips", "clip.delete", json!({ "clips": [{ "track": 1, "index": 0 }] })),
        // Ones that name no clip or device of the track.
        ("clips", "range.insertTime", json!({ "start": 0.0, "end": 4.0 })),
        ("clips", "scene.delete", json!({ "scene": 0 })),
    ];
    for (what, id, params) in edits {
        let mut live = demo(false).unwrap();
        run(&mut live, id, params.clone()).unwrap_or_else(|e| panic!("{id} {params} on a live track: {e}"));

        let mut session = demo(true).unwrap();
        let before = session.project().clone();
        let error = run(&mut session, id, params.clone()).unwrap_err();
        assert!(error.contains("is frozen") && error.contains(what), "{id} {params}: {error}");
        assert_eq!(*session.project(), before, "{id} {params} changed something");
        // No undo step either: the last one is the freeze.
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert!(!frozen(&session, TrackId(1)), "{id}");

        run(&mut session, "edit.redo", json!({})).unwrap();
        run(&mut session, "track.unfreeze", json!({ "track": 1 })).unwrap();
        run(&mut session, id, params).unwrap_or_else(|e| panic!("{id} once unfrozen: {e}"));
    }
}

#[test]
fn the_rest_of_a_frozen_track_and_the_other_tracks_can_be_changed() {
    let mut session = demo(true).unwrap();
    let note = json!([{ "time": 1.0, "length": 1.0, "key": 61 }]);
    for (id, params) in [
        ("track.setVolume", json!({ "tracks": [1], "db": -3.0 })),
        ("track.rename", json!({ "track": 1, "name": "Done" })),
        ("track.setColor", json!({ "track": 1, "color": "#336699" })),
        ("clip.setColor", json!({ "track": 1, "color": "#112233" })),
        ("transport.setTempo", json!({ "bpm": 97.0 })),
        ("scene.insert", json!({ "scene": 0 })),
        ("note.add", json!({ "track": 2, "index": 0, "notes": note })),
        ("device.setParam", json!({ "track": 2, "device": 0, "param": "gain", "value": -9.0 })),
        ("track.duplicate", json!({ "tracks": [1] })),
        ("track.delete", json!({ "track": 1 })),
    ] {
        let before = session.project().clone();
        run(&mut session, id, params).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_ne!(*session.project(), before, "{id} changed nothing");
    }
}

#[test]
fn a_drag_begun_on_another_device_does_not_reach_a_frozen_one() {
    let mut session = demo(true).unwrap();
    let knob = |track: u32, device: usize, value: f64| json!({ "track": track, "device": device, "param": "gain", "value": value, "gesture": "drag" });
    let last = |s: &Session, track| s.project().channel_of_track(TrackId(track)).unwrap().devices.len() - 1;
    let (one, two) = (last(&session, 1), last(&session, 2));
    run(&mut session, "device.setParam", knob(2, two, -3.0)).unwrap();
    let before = session.project().clone();
    let error = run(&mut session, "device.setParam", knob(1, one, -9.0)).unwrap_err();
    assert!(error.contains("is frozen"), "{error}");
    assert_eq!(*session.project(), before);
    run(&mut session, "device.setParam", knob(2, two, -6.0)).unwrap();
}

#[test]
fn a_clip_of_a_frozen_track_is_not_launched() {
    let mut session = demo(true).unwrap();
    let error = run(&mut session, "clip.launch", json!({ "track": 1, "scene": 0 })).unwrap_err();
    assert!(error.contains("unfreeze it to launch"), "{error}");
    let error = run(&mut session, "device.openEditor", json!({ "track": 1, "device": 0 })).unwrap_err();
    assert!(error.contains("is frozen"), "{error}");
}

#[test]
fn a_linked_copy_on_another_track_does_not_change_a_frozen_tracks_clip() {
    let mut session = demo(false).unwrap();
    run(&mut session, "clip.duplicate", json!({ "clips": [{ "track": 1, "index": 0 }], "linked": true })).unwrap();
    let copies: Vec<(usize, f64)> = {
        let p = session.project();
        let clips = &p.arrangement.lanes.iter().find(|l| l.track == Some(TrackId(1))).unwrap().clips;
        let content = clips[0].content;
        clips.iter().enumerate().filter(|(_, c)| c.content == content).map(|(i, c)| (i, c.start)).collect()
    };
    let &(copy, start) = copies.last().unwrap();
    assert!(copies.len() > 1 && copy > 0, "{copies:?}");
    run(&mut session, "clip.move", json!({ "track": 1, "index": copy, "start": start, "toTrack": 2 })).unwrap();
    let on_two = session.project().arrangement.lanes.iter().find(|l| l.track == Some(TrackId(2))).unwrap();
    let index = on_two.clips.iter().position(|c| c.start == start).unwrap();
    let add = json!({ "track": 2, "index": index, "notes": [{ "time": 1.0, "length": 1.0, "key": 61 }] });

    run(&mut session, "track.freeze", json!({ "track": 1 })).unwrap();
    let before = session.project().clone();
    let error = run(&mut session, "note.add", add.clone()).unwrap_err();
    assert!(error.contains("is frozen"), "{error}");
    assert_eq!(*session.project(), before);
    run(&mut session, "track.unfreeze", json!({ "track": 1 })).unwrap();
    run(&mut session, "note.add", add).unwrap();
}

#[test]
fn several_tracks_freeze_and_unfreeze_in_one_step_or_not_at_all() {
    let mut session = demo(false).unwrap();
    let both = |s: &Session| [frozen(s, TrackId(1)), frozen(s, TrackId(2))];
    let answer = run(&mut session, "track.freeze", json!({ "tracks": [1, 2] })).unwrap();
    assert_eq!(answer, json!({ "tracks": [1, 2], "frozen": true }));
    assert_eq!(both(&session), [true, true]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(both(&session), [false, false], "one undo step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    run(&mut session, "track.unfreeze", json!({ "tracks": [1, 2] })).unwrap();
    assert_eq!(both(&session), [false, false]);

    run(&mut session, "track.setArm", json!({ "track": 2, "armed": true })).unwrap();
    let error = run(&mut session, "track.freeze", json!({ "tracks": [1, 2] })).unwrap_err();
    assert!(error.contains("armed"), "{error}");
    assert_eq!(both(&session), [false, false], "one that cannot be frozen keeps them all live");
    for id in ["track.freeze", "track.unfreeze"] {
        for params in [json!({ "track": 1, "tracks": [2] }), json!({ "tracks": [1, 9999] }), json!({ "tracks": 1.5 })] {
            assert!(run(&mut session, id, params.clone()).is_err(), "{id} {params}");
        }
    }
}

#[test]
fn what_the_lock_refuses_names_the_frozen_track() {
    let mut session = demo(true).unwrap();
    for (id, params) in [
        ("device.add", json!({ "track": 1, "id": "utility" })),
        ("clip.launch", json!({ "track": 1, "scene": 0 })),
        ("track.setArm", json!({ "track": 1, "armed": true })),
        ("device.openEditor", json!({ "track": 1, "device": 0 })),
    ] {
        assert_eq!(session.execute(id, &params).unwrap_err().frozen_track(), Some(TrackId(1)), "{id}");
    }
    assert_eq!(session.execute("track.freeze", &json!({ "track": 9999 })).unwrap_err().frozen_track(), None);
}
