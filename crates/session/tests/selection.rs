// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection (#1679, `docs/spec/selection.md`): the selected track and the selected device
//! of its chain — what controllers, mappings and agents point at.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::{Value, json};
use suhina_session::{Session, blank_project};

use crate::support::run;

/// A blank project with two FM Synths on its first track: a chain to step through.
fn with_devices() -> (Session, suhina_model::TrackId) {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "fm-synth" })).unwrap();
    run(&mut session, "device.add", json!({ "track": track.0, "id": "utility" })).unwrap();
    (session, track)
}

fn selection(session: &mut Session) -> Value {
    run(session, "project.selection", json!({})).unwrap()
}

/// Selecting a track selects its first device, and the answer carries the device's parameters
/// with the name, range and unit a controller's knob and ring need (#1679).
#[test]
fn selecting_a_track_selects_its_first_device_with_its_parameters() {
    let (mut session, track) = with_devices();
    let picked = run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    assert_eq!(picked["track"], track.0);
    assert_eq!(picked["main"], false);
    assert_eq!(picked["device"]["index"], 0, "{picked}");
    assert_eq!(picked["device"]["previous"], false, "the first device has no predecessor: {picked}");
    assert_eq!(picked["device"]["next"], true, "the first device has a successor: {picked}");
    let params = picked["device"]["params"].as_array().unwrap();
    assert!(!params.is_empty(), "{picked}");
    for param in params {
        assert!(param["name"].is_string(), "{param}");
        assert!(param["min"].is_number() && param["max"].is_number(), "{param}");
        assert!(param["unit"].is_string(), "{param}");
        assert!(param["kind"].is_string(), "a controller tells its dials from its switches: {param}");
    }
    // The dials a controller's knobs take, in the panel's order.
    let dials = picked["device"]["dials"].as_array().unwrap_or_else(|| panic!("the dials: {picked}"));
    assert!(!dials.is_empty(), "{picked}");
    for id in dials {
        let id = id.as_str().unwrap_or_default();
        let param = params.iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("dial {id} in {picked}"));
        assert!(matches!(param["kind"].as_str(), Some("continuous" | "integer")), "a dial, not a switch: {param}");
    }
    // The reading agrees with the command's answer, and one device reads the same directly.
    let read = selection(&mut session);
    assert_eq!(read["device"]["device_id"], picked["device"]["device_id"], "{read}");
    assert_eq!(read["track"], track.0);
    let one = run(&mut session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    assert_eq!(one, picked["device"], "device.read answers the selection's entry");
    // A device or track that is gone reads as nothing, so a live lock can release.
    let gone = run(&mut session, "device.read", json!({ "track": track.0, "device": 99 })).unwrap();
    assert_eq!(gone, Value::Null);
    let gone = run(&mut session, "device.read", json!({ "track": 999, "device": 0 })).unwrap();
    assert_eq!(gone, Value::Null);
}

/// A name several tracks share is still an ambiguity, not a device that is gone: only a name
/// no track has reads as nothing, so a controller's lock releases for a real removal.
#[test]
fn device_read_keeps_an_ambiguous_track_name_as_an_error() {
    let mut session = Session::new(blank_project());
    let [first, second] = [session.project().tracks[0].id, session.project().tracks[1].id];
    for track in [first, second] {
        run(&mut session, "device.add", json!({ "track": track.0, "id": "utility" })).unwrap();
    }
    let error = run(&mut session, "device.read", json!({ "track": "# MIDI", "device": 0 })).unwrap_err();
    assert!(error.contains("several tracks are named"), "{error}");
    let gone = run(&mut session, "device.read", json!({ "track": "No such track", "device": 0 })).unwrap();
    assert_eq!(gone, Value::Null);
}

/// Stepping: the project's track order for tracks (nothing at either end; the first or last
/// with nothing selected), and the chain for devices (nothing at its end).
#[test]
fn stepping_follows_the_project_order_and_the_chain() {
    let (mut session, track) = with_devices();
    let one = session.project().tracks[0].id;
    let two = session.project().tracks[1].id;
    assert_eq!(one, track);
    // Nothing selected: the first track, and its first device.
    let first = run(&mut session, "track.selectNext", json!({})).unwrap();
    assert_eq!(first["track"], one.0);
    assert_eq!(first["device"]["index"], 0, "{first}");
    // The chain: next, then its end holds, then back.
    let second = run(&mut session, "device.selectNext", json!({})).unwrap();
    assert_eq!(second["device"]["index"], 1, "{second}");
    assert_eq!(second["device"]["previous"], true, "{second}");
    assert_eq!(second["device"]["next"], false, "{second}");
    let end = run(&mut session, "device.selectNext", json!({})).unwrap();
    assert_eq!(end["device"]["index"], 1, "the end does nothing");
    let back = run(&mut session, "device.selectPrevious", json!({})).unwrap();
    assert_eq!(back["device"]["index"], 0, "{back}");
    // Tracks: next moves to the second track, whose chain is empty, so no device.
    let moved = run(&mut session, "track.selectNext", json!({})).unwrap();
    assert_eq!(moved["track"], two.0);
    assert_eq!(moved["device"], Value::Null, "{moved}");
    // The last track's end holds.
    for _ in 0..10 {
        run(&mut session, "track.selectNext", json!({})).unwrap();
    }
    assert_eq!(selection(&mut session)["track"], session.project().tracks.last().unwrap().id.0);
    // The already-selected track changes nothing: pick a device, select the track again.
    run(&mut session, "track.select", json!({ "track": one.0 })).unwrap();
    run(&mut session, "device.selectNext", json!({})).unwrap();
    let kept = run(&mut session, "track.select", json!({ "track": one.0 })).unwrap();
    assert_eq!(kept["device"]["index"], 1, "{kept}");
}

/// A device inside a group reports the neighbors of its own branch, not the track's top-level
/// chain.
#[test]
fn a_device_inside_a_group_reports_its_branch_neighbors() {
    let (mut session, track) = with_devices();
    run(&mut session, "device.group", json!({ "track": track.0, "device": 0, "count": 2 })).unwrap();
    let first = run(&mut session, "device.select", json!({ "track": track.0, "device": "0/0/0" })).unwrap();
    assert_eq!(first["device"]["previous"], false, "{first}");
    assert_eq!(first["device"]["next"], true, "{first}");
    let second = run(&mut session, "device.select", json!({ "track": track.0, "device": "0/0/1" })).unwrap();
    assert_eq!(second["device"]["previous"], true, "{second}");
    assert_eq!(second["device"]["next"], false, "{second}");
}

/// A removed device or track leaves nothing selected, and undo never restores the selection —
/// it is not an edit.
#[test]
fn a_removed_device_or_track_leaves_nothing_selected() {
    let (mut session, track) = with_devices();
    run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    run(&mut session, "device.remove", json!({ "track": track.0, "device": 0 })).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], track.0, "the track stays selected");
    assert_eq!(after["device"], Value::Null, "{after}");
    // Undo brings the device back; the selection stays as it was.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(selection(&mut session)["device"], Value::Null, "undo never restores the selection");
    // The track going clears all of it.
    run(&mut session, "track.delete", json!({ "track": track.0 })).unwrap();
    let gone = selection(&mut session);
    assert_eq!(gone["track"], Value::Null, "{gone}");
    assert_eq!(gone["device"], Value::Null, "{gone}");
}

/// The commands clear what they remove, not a later reading: undo before a read still leaves
/// the selection empty, for a device and for a whole track.
#[test]
fn undo_before_a_reading_does_not_restore_what_was_removed() {
    let (mut session, track) = with_devices();
    run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    run(&mut session, "device.remove", json!({ "track": track.0, "device": 0 })).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], track.0);
    assert_eq!(after["device"], Value::Null, "the device stays unselected after undo: {after}");

    run(&mut session, "track.delete", json!({ "track": track.0 })).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], Value::Null, "the track stays unselected after undo: {after}");
    assert_eq!(after["device"], Value::Null, "{after}");
}

/// A presentation folder has no channel but is a track: selecting one keeps it across the next
/// step, forward into its child and back, instead of restarting at the project's first track.
#[test]
fn stepping_reaches_a_folders_children_in_both_directions() {
    let mut session = Session::new(blank_project());
    let first = session.project().tracks[0].id;
    let made = run(&mut session, "track.folder", json!({ "tracks": [first.0], "name": "Folder" })).unwrap();
    let folder = suhina_model::TrackId(made["track"].as_u64().unwrap_or_default() as u32);
    run(&mut session, "track.select", json!({ "track": folder.0 })).unwrap();
    assert_eq!(selection(&mut session)["track"], folder.0, "the folder stays selected");
    let child = run(&mut session, "track.selectNext", json!({})).unwrap();
    assert_eq!(child["track"], first.0, "next leaves the folder for its child: {child}");
    let back = run(&mut session, "track.selectPrevious", json!({})).unwrap();
    assert_eq!(back["track"], folder.0, "previous goes back into the folder: {back}");
    // Main is a channel without a track and stays selected too.
    run(&mut session, "track.select", json!({ "track": "main" })).unwrap();
    assert_eq!(selection(&mut session)["track"], suhina_model::TrackId::MAIN.0);
}

/// Naming a device that is not there is refused with its reason, as every other device command
/// is; with no track selected and none named, `device.select` says so.
#[test]
fn selecting_a_missing_device_is_refused_with_its_reason() {
    let (mut session, track) = with_devices();
    let err = run(&mut session, "device.select", json!({ "device": 0 })).unwrap_err();
    assert!(err.contains("no track is selected"), "{err}");
    run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    let err = run(&mut session, "device.select", json!({ "device": 9 })).unwrap_err();
    assert!(err.contains("device"), "{err}");
    let err = run(&mut session, "device.select", json!({ "device": { "id": 99999 } })).unwrap_err();
    assert!(err.contains("99999"), "{err}");
}

/// The main channel is selectable, addressed as the device commands address it; stepping is
/// over the project's tracks, so it moves off it.
#[test]
fn the_main_channel_is_selectable() {
    let mut session = Session::new(blank_project());
    let picked = run(&mut session, "track.select", json!({ "track": "main" })).unwrap();
    assert_eq!(picked["track"], suhina_model::TrackId::MAIN.0);
    assert_eq!(picked["track_name"], "Main");
    assert_eq!(picked["main"], true);
    let moved = run(&mut session, "track.selectNext", json!({})).unwrap();
    assert_eq!(moved["track"], session.project().tracks[0].id.0, "{moved}");
    assert_eq!(moved["main"], false);
}

/// A clip is part of the selection: selecting one selects its track, reading it names where it
/// sits, and selecting another track lets it go. `off` clears it but keeps the track.
#[test]
fn selecting_a_clip_reads_it_and_a_track_change_lets_it_go() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let other = session.project().tracks[1].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap_or_else(|| panic!("the new clip: {made}"));

    let picked = run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    assert_eq!(picked["track"], track.0);
    assert_eq!(picked["clip"]["id"], clip, "{picked}");
    assert_eq!(picked["clip"]["track"], track.0);
    assert_eq!(picked["clip"]["kind"], "notes");
    assert_eq!(picked["clip"]["scene"], 0, "{picked}");
    assert_eq!(picked["clip"]["index"], Value::Null, "{picked}");
    assert!(picked["clip"]["color"].is_string(), "{picked}");
    assert_eq!(selection(&mut session)["clip"], picked["clip"], "the reading agrees");

    // The already-selected track keeps its clip, and selecting the clip by id keeps it too.
    let same = run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    assert_eq!(same["clip"]["id"], clip, "{same}");
    let again = run(&mut session, "clip.select", json!({ "clip": clip })).unwrap();
    assert_eq!(again["clip"]["id"], clip, "{again}");

    // Another track lets the clip go while keeping the track.
    let moved = run(&mut session, "track.select", json!({ "track": other.0 })).unwrap();
    assert_eq!(moved["track"], other.0);
    assert_eq!(moved["clip"], Value::Null, "{moved}");

    // Back on the clip's track, selecting it and then clearing it with off keeps the track.
    run(&mut session, "clip.select", json!({ "clip": clip })).unwrap();
    let cleared = run(&mut session, "clip.select", json!({ "off": true })).unwrap();
    assert_eq!(cleared["track"], track.0);
    assert_eq!(cleared["clip"], Value::Null, "{cleared}");
}

/// A clip moved in the Launcher stays selected on its track, and the selected slot follows it;
/// the clip swapped into the old slot is not the selection.
#[test]
fn a_moved_launcher_clip_keeps_its_selection_and_its_slot_follows() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let first = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let first = first["clip"].as_u64().unwrap();
    let second = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 1 })).unwrap();
    let second = second["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.moveSlot", json!({ "track": track.0, "scene": 0, "toScene": 1 })).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["clip"]["id"], first, "the moved clip stays selected: {after}");
    assert_eq!(after["slot"]["scene"], 1, "the slot follows the clip: {after}");
    assert_ne!(after["clip"]["id"], second, "the swapped-in clip is not selected: {after}");
}

/// A clip moved to another track leaves the clip selection, and the selected slot does not take
/// the clip swapped into it.
#[test]
fn a_clip_moved_to_another_track_leaves_the_selection() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let other = session.project().tracks[1].id;
    let moved = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let moved = moved["clip"].as_u64().unwrap();
    run(&mut session, "clip.create", json!({ "track": other.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.moveSlot", json!({ "track": track.0, "scene": 0, "toTrack": other.0 })).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], track.0);
    assert_eq!(after["slot"]["scene"], 0, "the source slot stays selected");
    assert_eq!(after["clip"], Value::Null, "the clip left the track: {after}");
    assert_ne!(after["slot"]["clip"], moved, "the swapped-in clip is not selected: {after}");
}

/// An arrangement clip moved to another track leaves the clip selection, and undo does not
/// bring it back: undo restores the project, never the selection.
#[test]
fn an_arrangement_clip_moved_to_another_track_is_not_selected_again_by_undo() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let other = session.project().tracks[1].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "start": 0.0, "length": 4.0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "clip": clip })).unwrap();
    run(&mut session, "clip.move", json!({ "clip": clip, "start": 8.0, "toTrack": other.0 })).unwrap();
    assert_eq!(selection(&mut session)["clip"], Value::Null, "the clip left the track");
    run(&mut session, "edit.undo", json!({})).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], track.0, "the track stays selected");
    assert_eq!(after["clip"], Value::Null, "undo does not reselect the restored clip: {after}");
}

/// The selection commands refuse malformed or contradictory parameters without moving the
/// selection.
#[test]
fn malformed_selection_commands_change_nothing() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    let before = selection(&mut session);
    for (id, params) in [
        ("clip.select", json!({})),
        ("clip.select", json!({ "track": track.0, "scene": "zero" })),
        ("clip.select", json!({ "clip": 999_999 })),
        ("clip.select", json!({ "track": track.0, "scene": 99 })),
        ("clip.select", json!({ "off": true, "clip": clip })),
        ("clip.select", json!({ "off": true, "track": track.0 })),
        ("slot.select", json!({})),
        ("slot.select", json!({ "track": track.0 })),
        ("slot.select", json!({ "track": track.0, "scene": "zero" })),
        ("slot.select", json!({ "track": track.0, "scene": 99 })),
        ("slot.select", json!({ "off": true, "track": track.0 })),
    ] {
        assert!(run(&mut session, id, params.clone()).is_err(), "{id} {params}");
        assert_eq!(selection(&mut session), before, "{id} {params}");
    }
}

/// A clip made in the selected slot after its earlier clip was deleted is selected, even though
/// undo would not have restored the deleted clip's selection.
#[test]
fn a_new_clip_in_a_selected_slot_after_a_deletion_is_selected() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let old = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.delete", json!({ "clip": old })).unwrap();
    assert_eq!(selection(&mut session)["clip"], Value::Null);
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let new = made["clip"].as_u64().unwrap();
    let after = selection(&mut session);
    assert_eq!(after["clip"]["id"], new, "the new clip is selected: {after}");
    assert_eq!(after["slot"]["clip"], new, "{after}");
}

/// Undo restores the project, never the selection: a restored Launcher clip is not selected
/// again while its slot remains selected.
#[test]
fn undo_after_deleting_a_launcher_clip_does_not_restore_its_selection() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.delete", json!({ "clip": clip })).unwrap();
    assert_eq!(selection(&mut session)["clip"], Value::Null);
    run(&mut session, "edit.undo", json!({})).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["slot"]["scene"], 0, "the slot is still selected");
    assert_eq!(after["clip"], Value::Null, "undo did not bring the selection back: {after}");
}

/// A clip pasted or moved into the selected slot after the slot's own clip went away is selected.
#[test]
fn a_clip_placed_in_a_selected_slot_after_a_loss_is_selected() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let other = session.project().tracks[1].id;
    run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let copied = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 1 })).unwrap();
    let copied = copied["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.moveSlot", json!({ "track": track.0, "scene": 0, "toTrack": other.0 })).unwrap();
    assert_eq!(selection(&mut session)["clip"], Value::Null);
    run(&mut session, "clip.copy", json!({ "track": track.0, "scene": 1 })).unwrap();
    let pasted = run(&mut session, "clip.paste", json!({ "track": track.0, "scene": 0 })).unwrap();
    let pasted = pasted["clip"].as_u64().unwrap();
    let after = selection(&mut session);
    assert_eq!(after["clip"]["id"], pasted, "the pasted clip is selected: {after}");

    // The same for a clip moved into the selected slot: move the pasted clip away first, so the
    // selected slot is empty and no clip is selected.
    run(&mut session, "clip.moveSlot", json!({ "track": track.0, "scene": 0, "toTrack": other.0, "toScene": 1 }))
        .unwrap();
    assert_eq!(selection(&mut session)["clip"], Value::Null);
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 2 })).unwrap();
    let made = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.moveSlot", json!({ "track": track.0, "scene": 2, "toScene": 0 })).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["clip"]["id"], made, "the moved clip is selected: {after}");
    assert_ne!(after["clip"]["id"], copied, "the copied source is not the selection: {after}");
}

/// Undo restores the project, never the selection, even when the slot was selected empty again
/// after the deletion before the undo.
#[test]
fn undo_does_not_adopt_a_clip_restored_into_an_empty_selected_slot() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap();
    run(&mut session, "clip.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "clip.delete", json!({ "clip": clip })).unwrap();
    run(&mut session, "slot.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["slot"]["scene"], 0);
    assert_eq!(after["clip"], Value::Null, "undo did not restore the selection: {after}");
}

/// Removing the selected clip clears the clip part of the selection, before a later read.
#[test]
fn removing_the_selected_clip_clears_it() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap_or_else(|| panic!("the new clip: {made}"));
    run(&mut session, "clip.select", json!({ "clip": clip })).unwrap();
    run(&mut session, "clip.delete", json!({ "clip": clip })).unwrap();
    let after = selection(&mut session);
    assert_eq!(after["track"], track.0, "the track stays selected");
    assert_eq!(after["clip"], Value::Null, "{after}");
}

/// A Launcher slot is selectable while empty, so a surface can create a clip in it; once the
/// slot holds a clip the reading carries it, and `off` clears the slot and its clip.
#[test]
fn an_empty_slot_is_selected_and_its_new_clip_follows() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    let empty = run(&mut session, "slot.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    assert_eq!(empty["slot"], json!({ "track": track.0, "scene": 0, "clip": Value::Null }), "{empty}");
    assert_eq!(empty["clip"], Value::Null, "{empty}");
    assert_eq!(empty["track"], track.0);

    let made = run(&mut session, "clip.create", json!({ "track": track.0, "scene": 0 })).unwrap();
    let clip = made["clip"].as_u64().unwrap_or_else(|| panic!("the new clip: {made}"));
    let filled = selection(&mut session);
    assert_eq!(filled["slot"]["clip"], clip, "{filled}");
    assert_eq!(filled["clip"]["id"], clip, "{filled}");

    let other = session.project().tracks[1].id;
    let moved = run(&mut session, "track.select", json!({ "track": other.0 })).unwrap();
    assert_eq!(moved["slot"], Value::Null, "another track lets the slot go: {moved}");

    run(&mut session, "slot.select", json!({ "track": track.0, "scene": 0 })).unwrap();
    let cleared = run(&mut session, "slot.select", json!({ "off": true })).unwrap();
    assert_eq!(cleared["slot"], Value::Null, "{cleared}");
    assert_eq!(cleared["clip"], Value::Null, "{cleared}");
    assert_eq!(cleared["track"], track.0, "the track stays selected");
}

/// A Subtractive's persisted parameter map reorders its controller dials and disables omitted
/// parameters in the selection and device readings; undo returns to the panel order.
#[test]
fn a_parameter_map_reorders_and_disables_subtractive_dials() {
    let mut session = Session::new(blank_project());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    run(&mut session, "track.select", json!({ "track": track.0 })).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let default = read(&mut session);
    assert_eq!(default["dials"].as_array().unwrap().len(), 54, "{default}");
    assert!(default.get("parameter_map").is_none());
    let mapped = run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "filter_freq", "osc1_oct"] }),
    )
    .unwrap();
    assert_eq!(mapped["dials"], json!(["volume", "filter_freq", "osc1_oct"]), "{mapped}");
    let current = read(&mut session);
    assert_eq!(current["dials"], json!(["volume", "filter_freq", "osc1_oct"]), "{current}");
    assert_eq!(current["parameter_map"], json!(["volume", "filter_freq", "osc1_oct"]), "{current}");
    let selected = selection(&mut session);
    assert_eq!(selected["device"]["dials"], json!(["volume", "filter_freq", "osc1_oct"]), "{selected}");
    // Empty is a real map: every dial is disabled, unlike having no map.
    run(&mut session, "device.setParameterMap", json!({ "track": track.0, "device": 0, "parameters": [] })).unwrap();
    let none = read(&mut session);
    assert_eq!(none["dials"], json!([]), "{none}");
    assert_eq!(none["parameter_map"], json!([]), "{none}");
    // Undo takes the map away and the default panel order is back.
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    let restored = read(&mut session);
    assert_eq!(restored["dials"].as_array().unwrap().len(), 54, "{restored}");
    assert!(restored.get("parameter_map").is_none(), "{restored}");
    // Unknown, repeated and non-dial ids are refused, as is a device without a map.
    for bad in [
        json!({ "track": track.0, "device": 0, "parameters": ["nothing"] }),
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "volume"] }),
        json!({ "track": track.0, "device": 0, "parameters": ["filter_type"] }),
    ] {
        assert!(run(&mut session, "device.setParameterMap", bad).is_err());
    }
    run(&mut session, "device.add", json!({ "track": track.0, "id": "utility" })).unwrap();
    assert!(
        run(&mut session, "device.setParameterMap", json!({ "track": track.0, "device": 1, "parameters": [] }))
            .is_err()
    );
}

/// Named Subtractive parameter map configurations save the current mapping under a chosen name,
/// stay saved when another configuration or the default is chosen, and update on save.
#[test]
fn a_parameter_map_saves_and_selects_named_configurations() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-saves", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    // Saving before any edit stores the default panel order under the name in JSON on disk.
    let saved = run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Stage" }))
        .unwrap();
    assert_eq!(saved["name"], "Stage", "{saved}");
    let file = base.join("Parameter Maps").join("subtractive.json");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["version"], 1, "{on_disk}");
    assert_eq!(on_disk["device"], "subtractive", "{on_disk}");
    assert_eq!(on_disk["maps"][0]["name"], "Stage", "{on_disk}");
    assert_eq!(on_disk["maps"][0]["parameters"].as_array().unwrap().len(), 54, "{on_disk}");
    let stage = read(&mut session);
    assert_eq!(stage["parameter_map_active"], "Stage", "{stage}");
    assert_eq!(stage["parameter_map_configs"][0]["name"], "Stage", "{stage}");
    assert_eq!(stage["dials"].as_array().unwrap().len(), 54, "{stage}");
    // Start from the default, choose a custom mapping and save it as a second configuration.
    run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0 })).unwrap();
    run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "filter_freq"] }),
    )
    .unwrap();
    let custom = read(&mut session);
    assert_eq!(custom["dials"], json!(["volume", "filter_freq"]), "{custom}");
    assert!(custom.get("parameter_map_active").is_none(), "{custom}");
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" })).unwrap();
    let both = read(&mut session);
    assert_eq!(both["parameter_map_active"], "Studio", "{both}");
    assert_eq!(both["parameter_map_configs"].as_array().unwrap().len(), 2, "{both}");
    // Choosing Stage brings its saved default order back; Studio keeps the custom two dials.
    let chosen =
        run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0, "name": "Stage" }))
            .unwrap();
    assert_eq!(chosen["parameter_map_active"], "Stage", "{chosen}");
    assert_eq!(chosen["dials"].as_array().unwrap().len(), 54, "{chosen}");
    let studio =
        run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" }))
            .unwrap();
    assert_eq!(studio["dials"], json!(["volume", "filter_freq"]), "{studio}");
    let default = run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0 })).unwrap();
    assert!(default.get("parameter_map_active").is_none(), "{default}");
    assert_eq!(default["dials"].as_array().unwrap().len(), 54, "{default}");
    let reset = read(&mut session);
    assert_eq!(reset["parameter_map_configs"].as_array().unwrap().len(), 2, "{reset}");
    assert_eq!(reset["dials"][0], "osc1_oct", "default is the panel order: {reset}");
    // Bad names and missing configurations are refused.
    for bad in [
        json!({ "track": track.0, "device": 0, "name": "Default" }),
        json!({ "track": track.0, "device": 0, "name": "Custom" }),
        json!({ "track": track.0, "device": 0, "name": "   " }),
    ] {
        assert!(run(&mut session, "device.saveParameterMap", bad).is_err());
    }
    assert!(
        run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0, "name": "Missing" }))
            .is_err()
    );
    // A fresh session loads the JSON configurations from disk and can choose one.
    let mut reopened = Session::new(blank_project());
    reopened.set_library_base(base.clone());
    let track = reopened.project().tracks[0].id;
    run(&mut reopened, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let loaded = run(&mut reopened, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let names: Vec<&str> =
        loaded["parameter_map_configs"].as_array().unwrap().iter().filter_map(|map| map["name"].as_str()).collect();
    assert_eq!(names, ["Stage", "Studio"], "{loaded}");
    let studio =
        run(&mut reopened, "device.selectParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" }))
            .unwrap();
    assert_eq!(studio["dials"], json!(["volume", "filter_freq"]), "{studio}");
    let reloaded: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(reloaded["maps"][1]["name"], "Studio", "{reloaded}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Editing a mapped device changes only its current map; the chosen saved configuration stays
/// untouched, both on the device and on disk, until device.saveParameterMap overwrites it.
#[test]
fn editing_a_mapped_device_leaves_its_saved_configuration_until_save() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-override", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "filter_freq"] }),
    )
    .unwrap();
    let edited = read(&mut session);
    assert_eq!(edited["parameter_map_active"], "Live", "{edited}");
    assert_eq!(edited["parameter_map"], json!(["volume", "filter_freq"]), "{edited}");
    assert_eq!(edited["dials"], json!(["volume", "filter_freq"]), "{edited}");
    assert_eq!(
        edited["parameter_map_configs"][0]["parameters"].as_array().unwrap().len(),
        54,
        "the saved configuration keeps its default order until saved: {edited}"
    );
    let file = base.join("Parameter Maps").join("subtractive.json");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["maps"][0]["parameters"].as_array().unwrap().len(), 54, "{on_disk}");
    // Saving under the selected configuration's name overwrites it on the device and on disk.
    let saved =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    assert_eq!(saved["name"], "Live", "{saved}");
    let after = read(&mut session);
    assert_eq!(after["parameter_map_configs"][0]["parameters"], json!(["volume", "filter_freq"]), "{after}");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["maps"][0]["parameters"], json!(["volume", "filter_freq"]), "{on_disk}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Saving a configuration keeps configurations the project carries when the library file is
/// missing, refuses a malformed file, and undo/redo restore and reapply both the project and
/// the file.
#[test]
fn a_parameter_map_save_merges_with_the_project_and_undoes_its_file() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-undo", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let names = |read: &Value| -> Vec<String> {
        read["parameter_map_configs"]
            .as_array()
            .map(|maps| maps.iter().filter_map(|map| map["name"].as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    };
    let file = base.join("Parameter Maps").join("subtractive.json");
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    std::fs::remove_file(&file).unwrap();
    // The device still carries Live from the project while the disk file is missing.
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" })).unwrap();
    let both = read(&mut session);
    assert_eq!(names(&both), ["Live", "Studio"], "{both}");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["maps"][0]["name"], "Live", "{on_disk}");
    assert_eq!(on_disk["maps"][1]["name"], "Studio", "{on_disk}");
    // Undo removes the file that did not exist before the save; redo writes it again.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(!file.exists(), "undo removes a file the save created");
    assert_eq!(names(&read(&mut session)), ["Live"]);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert!(file.exists(), "redo writes the file again");
    assert_eq!(names(&read(&mut session)), ["Live", "Studio"]);
    // Saving over the existing file keeps it undoable; redo writes the new configuration.
    let existing = std::fs::read(&file).unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Touring" })).unwrap();
    assert_eq!(names(&read(&mut session)), ["Live", "Studio", "Touring"]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), existing);
    assert_eq!(names(&read(&mut session)), ["Live", "Studio"]);
    run(&mut session, "edit.redo", json!({})).unwrap();
    let three: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(three["maps"][2]["name"], "Touring", "{three}");
    // A malformed library file is never overwritten; the save fails and leaves it byte for byte.
    std::fs::write(&file, b"not json").unwrap();
    let before_malformed = read(&mut session);
    let refused =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Broken" }))
            .unwrap_err();
    assert!(refused.contains("not a readable parameter map file"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), b"not json", "malformed file was overwritten");
    assert_eq!(read(&mut session), before_malformed, "refused save changed the project");
    let _ = std::fs::remove_dir_all(&base);
}

/// Opening a project keeps configurations the library lacks; same-name library entries win,
/// and a later save keeps both sets without dropping project-only configurations.
#[test]
fn opening_a_project_merges_library_and_project_parameter_maps() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-merge", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut writer = Session::new(blank_project());
    writer.set_library_base(base.clone());
    let track = writer.project().tracks[0].id;
    run(&mut writer, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    run(
        &mut writer,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "filter_freq"] }),
    )
    .unwrap();
    run(&mut writer, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    run(
        &mut writer,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["filter_freq", "osc1_oct"] }),
    )
    .unwrap();
    run(&mut writer, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "ProjectOnly" }))
        .unwrap();
    let project = writer.project().clone();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let configs = |read: &Value| -> Vec<(String, Value)> {
        read["parameter_map_configs"]
            .as_array()
            .map(|maps| {
                maps.iter()
                    .map(|map| (map["name"].as_str().unwrap_or_default().to_owned(), map["parameters"].clone()))
                    .collect()
            })
            .unwrap_or_default()
    };

    // Opening the project on a machine with an empty library keeps both project configurations.
    std::fs::remove_file(&file).unwrap();
    let mut opened = Session::new(project.clone());
    opened.set_library_base(base.clone());
    let empty_library = read(&mut opened);
    assert_eq!(
        configs(&empty_library).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        ["Live", "ProjectOnly"],
        "{empty_library}"
    );
    assert_eq!(empty_library["parameter_map_active"], "ProjectOnly", "{empty_library}");

    // Library same-name entries take precedence, library-only ones are added, and project-only
    // configurations survive opening as well as a subsequent save.
    let disk = json!({
        "version": 1,
        "device": "subtractive",
        "maps": [
            { "name": "Studio", "parameters": ["volume"] },
            { "name": "Live", "parameters": ["osc1_oct"] }
        ]
    });
    std::fs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
    let mut merged = Session::new(project);
    merged.set_library_base(base.clone());
    let loaded = read(&mut merged);
    let loaded_configs = configs(&loaded);
    assert_eq!(
        loaded_configs.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        ["Studio", "Live", "ProjectOnly"],
        "{loaded}"
    );
    let params =
        |name: &str| loaded_configs.iter().find(|(saved, _)| saved == name).map(|(_, parameters)| parameters.clone());
    assert_eq!(params("Live"), Some(json!(["osc1_oct"])), "library Live did not win: {loaded}");
    assert_eq!(params("Studio"), Some(json!(["volume"])));
    assert_eq!(params("ProjectOnly"), Some(json!(["filter_freq", "osc1_oct"])), "{loaded}");
    assert_eq!(loaded["parameter_map_active"], "ProjectOnly", "{loaded}");
    assert_eq!(loaded["dials"], json!(["filter_freq", "osc1_oct"]), "{loaded}");

    run(&mut merged, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Touring" })).unwrap();
    let saved = read(&mut merged);
    assert_eq!(
        configs(&saved).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        ["Studio", "Live", "ProjectOnly", "Touring"],
        "{saved}"
    );
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let disk_names: Vec<&str> =
        on_disk["maps"].as_array().unwrap().iter().filter_map(|map| map["name"].as_str()).collect();
    assert_eq!(disk_names, ["Studio", "Live", "ProjectOnly", "Touring"], "{on_disk}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A save whose merged configuration list would exceed 32 entries fails instead of dropping any
/// configuration from the project or the library file.
#[test]
fn a_parameter_map_save_refuses_to_drop_configs_past_the_limit() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-limit", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let maps: Vec<Value> =
        (0..32).map(|index| json!({ "name": format!("Map {index}"), "parameters": ["volume"] })).collect();
    let bytes = serde_json::to_vec(&json!({ "version": 1, "device": "subtractive", "maps": maps })).unwrap();
    std::fs::write(&file, &bytes).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let before = read(&mut session);
    let refused =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" }))
            .unwrap_err();
    assert!(refused.contains("more than 32"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "over-limit save changed the library file");
    assert_eq!(read(&mut session), before, "over-limit save changed the project");
    let names: Vec<String> = before["parameter_map_configs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|map| map["name"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(names, ["Live"], "{before}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Selecting a saved map refreshes only the selected device, so an unrelated frozen device does
/// not make the selection fail; the selected device's own freeze check still applies.
#[test]
fn selecting_a_parameter_map_ignores_an_unrelated_frozen_device() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-frozen-other", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let first = session.project().tracks[0].id;
    let second = session.project().tracks[1].id;
    run(&mut session, "device.add", json!({ "track": first.0, "id": "subtractive" })).unwrap();
    run(&mut session, "device.add", json!({ "track": second.0, "id": "subtractive" })).unwrap();
    run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": second.0, "device": 0, "parameters": ["volume", "filter_freq"] }),
    )
    .unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": second.0, "device": 0, "name": "Stage" })).unwrap();
    let read_first =
        |session: &mut Session| run(session, "device.read", json!({ "track": first.0, "device": 0 })).unwrap();
    let before_first = read_first(&mut session);
    run(&mut session, "track.freeze", json!({ "track": first.0 })).unwrap();
    let chosen =
        run(&mut session, "device.selectParameterMap", json!({ "track": second.0, "device": 0, "name": "Stage" }))
            .unwrap();
    assert_eq!(chosen["parameter_map_active"], "Stage", "{chosen}");
    assert_eq!(chosen["dials"], json!(["volume", "filter_freq"]), "{chosen}");
    assert_eq!(read_first(&mut session), before_first, "the unrelated frozen device changed");
    // The selected device's own freeze still refuses its edit.
    run(&mut session, "track.freeze", json!({ "track": second.0 })).unwrap();
    let refused =
        run(&mut session, "device.selectParameterMap", json!({ "track": second.0, "device": 0 })).unwrap_err();
    assert!(refused.contains("frozen"), "{refused}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A failed save or a save refused on a frozen track leaves the library file as it was, and
/// agents may not run the library-writing command.
#[test]
fn a_failed_parameter_map_save_leaves_the_file_untouched() {
    assert!(matches!(
        suhina_session::policy("device.saveParameterMap").unwrap().agents,
        suhina_session::Agents::Denied(_)
    ));
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-failed", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let original = std::fs::read(&file).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let before = read(&mut session);
    assert!(
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Bad\u{1}Name" }))
            .is_err()
    );
    assert_eq!(std::fs::read(&file).unwrap(), original, "invalid name leaves disk untouched");
    assert_eq!(read(&mut session), before, "the failed save leaves the project untouched");
    run(&mut session, "track.freeze", json!({ "track": track.0 })).unwrap();
    let refused =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "TooLate" }))
            .unwrap_err();
    assert!(refused.contains("frozen"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), original, "a frozen track leaves disk untouched");
    run(&mut session, "track.unfreeze", json!({ "track": track.0 })).unwrap();
    let after = read(&mut session);
    assert_eq!(after["parameter_map_active"], "Live", "{after}");
    assert_eq!(after["parameter_map_configs"].as_array().unwrap().len(), 1, "{after}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A library file over the 32-configuration limit, or holding an entry the reader cannot
/// represent, is refused whole: saving never rewrites it by dropping configurations or entries.
#[test]
fn a_parameter_map_save_refuses_an_over_limit_or_malformed_library_file() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-file-limit", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let before = read(&mut session);

    let over_limit: Vec<Value> =
        (0..33).map(|index| json!({ "name": format!("Map {index}"), "parameters": ["volume"] })).collect();
    let bytes = serde_json::to_vec(&json!({ "version": 1, "device": "subtractive", "maps": over_limit })).unwrap();
    std::fs::write(&file, &bytes).unwrap();
    let refused =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Map 0" }))
            .unwrap_err();
    assert!(refused.contains("not a readable parameter map file"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "an over-limit file was rewritten");
    assert_eq!(read(&mut session), before, "a refused save changed the project");

    let malformed = serde_json::to_vec(&json!({
        "version": 1,
        "device": "subtractive",
        "maps": [
            { "name": "Good", "parameters": ["volume"] },
            { "name": "Bad", "parameters": ["not-a-dial"] }
        ]
    }))
    .unwrap();
    std::fs::write(&file, &malformed).unwrap();
    let refused =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Good" }))
            .unwrap_err();
    assert!(refused.contains("not a readable parameter map file"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), malformed, "a malformed-entry file was rewritten");
    assert_eq!(read(&mut session), before, "a refused malformed save changed the project");
    let _ = std::fs::remove_dir_all(&base);
}

fn map_session(base: &std::path::Path) -> (Session, suhina_model::TrackId) {
    let mut session = Session::new(blank_project());
    session.set_library_base(base.to_path_buf());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    (session, track)
}

/// Different open sessions share the library folder but keep their own histories: undo in one
/// must not remove or restore bytes over a map another session saved later, and a refused step
/// stays on its stack until the file matches it again.
#[test]
fn cross_project_undo_and_redo_refuse_to_overwrite_another_sessions_map_file() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-cross", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (mut a, track_a) = map_session(&base);
    let (mut b, track_b) = map_session(&base);
    let file = base.join("Parameter Maps").join("subtractive.json");
    let read_a =
        |session: &mut Session| run(session, "device.read", json!({ "track": track_a.0, "device": 0 })).unwrap();
    let read_b =
        |session: &mut Session| run(session, "device.read", json!({ "track": track_b.0, "device": 0 })).unwrap();

    run(&mut a, "device.saveParameterMap", json!({ "track": track_a.0, "device": 0, "name": "A" })).unwrap();
    let after_a = std::fs::read(&file).unwrap();
    let a_saved = read_a(&mut a);
    run(&mut b, "device.saveParameterMap", json!({ "track": track_b.0, "device": 0, "name": "B" })).unwrap();
    let after_b = std::fs::read(&file).unwrap();
    assert_ne!(after_a, after_b);

    // A's undo would erase B's save: refused, with its step, project and B's file kept.
    let refused = run(&mut a, "edit.undo", json!({})).unwrap_err();
    assert!(refused.contains("changed outside this project's history"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), after_b, "A's refused undo overwrote B's file");
    assert!(a.can_undo() && !a.can_redo(), "the refused undo moved A's history");
    assert_eq!(read_a(&mut a), a_saved, "the refused undo changed A's project");

    // B's undo restores A's file (B's before), and A's undo may then remove its own file.
    run(&mut b, "edit.undo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), after_a, "B's undo did not restore the previous file");
    assert!(
        read_b(&mut b).get("parameter_map_configs").is_none(),
        "B's undo did not restore its project before the save"
    );
    run(&mut a, "edit.undo", json!({})).unwrap();
    assert!(!file.exists(), "A's undo did not remove the file A created");

    // B's redo would recreate A's file over the state A undid back to: refused and kept.
    let b_undone = read_b(&mut b);
    let b_history = (b.can_undo(), b.can_redo());
    let refused = run(&mut b, "edit.redo", json!({})).unwrap_err();
    assert!(refused.contains("changed outside this project's history"), "{refused}");
    assert!(!file.exists(), "B's refused redo recreated the file");
    assert_eq!((b.can_undo(), b.can_redo()), b_history, "the refused redo moved B's history");
    assert_eq!(read_b(&mut b), b_undone);
    // A's redo writes A's file; B's redo is now safe and writes the merged file.
    run(&mut a, "edit.redo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), after_a);
    run(&mut b, "edit.redo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), after_b);
    assert_eq!(read_b(&mut b)["parameter_map_active"], "B");
    let _ = std::fs::remove_dir_all(&base);
}

/// With an existing library file, undo restores the exact earlier bytes only while its step
/// still matches the file; another session's later save is not lost to stale bytes.
#[test]
fn cross_project_undo_restores_existing_map_bytes_only_when_they_match() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-existing", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let file = base.join("Parameter Maps").join("subtractive.json");
    let (mut seed, seed_track) = map_session(&base);
    run(&mut seed, "device.saveParameterMap", json!({ "track": seed_track.0, "device": 0, "name": "Seed" })).unwrap();
    let seeded = std::fs::read(&file).unwrap();

    let (mut a, track_a) = map_session(&base);
    let (mut b, track_b) = map_session(&base);
    run(&mut a, "device.saveParameterMap", json!({ "track": track_a.0, "device": 0, "name": "A" })).unwrap();
    let after_a = std::fs::read(&file).unwrap();
    run(&mut b, "device.saveParameterMap", json!({ "track": track_b.0, "device": 0, "name": "B" })).unwrap();
    let after_b = std::fs::read(&file).unwrap();
    assert_ne!(seeded, after_a);
    assert_ne!(after_a, after_b);

    // A's undo would restore the older seeded bytes and lose B's entry: refused whole.
    let refused = run(&mut a, "edit.undo", json!({})).unwrap_err();
    assert!(refused.contains("changed outside this project's history"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), after_b);
    // B's undo first puts A's exact save back; A's undo then restores the seeded bytes.
    run(&mut b, "edit.undo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), after_a);
    run(&mut a, "edit.undo", json!({})).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), seeded);
    let _ = std::fs::remove_dir_all(&base);
}

/// Deleting a saved parameter map configuration removes it from the device and the library file,
/// keeps the current map, releases an active selection, and is undoable/redoable with the file.
#[test]
fn deleting_a_parameter_map_configuration_updates_device_and_library_file() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-delete", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let names = |read: &Value| -> Vec<String> {
        read["parameter_map_configs"]
            .as_array()
            .map(|maps| maps.iter().filter_map(|map| map["name"].as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    };
    let disk_names = || -> Vec<String> {
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        value["maps"].as_array().unwrap().iter().filter_map(|map| map["name"].as_str().map(str::to_owned)).collect()
    };

    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["volume", "filter_freq"] }),
    )
    .unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" })).unwrap();
    assert_eq!(disk_names(), ["Live", "Studio"]);

    // Deleting an inactive configuration leaves the active one and current map alone.
    let deleted =
        run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" }))
            .unwrap();
    assert_eq!(deleted["deleted"], true, "{deleted}");
    assert_eq!(deleted["name"], "Live", "{deleted}");
    assert_eq!(deleted["parameter_map_active"], "Studio", "{deleted}");
    assert_eq!(deleted["parameters"], json!(["volume", "filter_freq"]), "{deleted}");
    let after = read(&mut session);
    assert_eq!(names(&after), ["Studio"], "{after}");
    assert_eq!(after["parameter_map"], json!(["volume", "filter_freq"]), "{after}");
    assert_eq!(after["parameter_map_active"], "Studio", "{after}");
    assert_eq!(disk_names(), ["Studio"]);

    // Undo restores both copies; redo deletes again.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&read(&mut session)), ["Live", "Studio"]);
    assert_eq!(disk_names(), ["Live", "Studio"]);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(names(&read(&mut session)), ["Studio"]);
    assert_eq!(disk_names(), ["Studio"]);

    // Deleting the active configuration releases the active name but keeps its map as Custom.
    let deleted_active =
        run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Studio" }))
            .unwrap();
    assert!(deleted_active.get("parameter_map_active").is_none(), "{deleted_active}");
    assert_eq!(deleted_active["parameters"], json!(["volume", "filter_freq"]), "{deleted_active}");
    let custom = read(&mut session);
    assert_eq!(names(&custom), Vec::<String>::new(), "{custom}");
    assert_eq!(custom["parameter_map"], json!(["volume", "filter_freq"]), "{custom}");
    assert!(custom.get("parameter_map_active").is_none(), "{custom}");
    assert_eq!(custom["dials"], json!(["volume", "filter_freq"]), "{custom}");
    assert_eq!(disk_names(), Vec::<String>::new());
    // Undo puts the configuration and file back.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&read(&mut session)), ["Studio"]);
    assert_eq!(disk_names(), ["Studio"]);
    let _ = std::fs::remove_dir_all(&base);
}

/// Deleting a configuration refuses a malformed library file without touching it or the project,
/// supports project-only configurations when the library file is absent, and clears the map
/// extension when its last configuration matching the default order is deleted.
#[test]
fn deleting_a_parameter_map_configuration_checks_the_file_and_clears_empty_maps() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-delete-checks", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    assert!(matches!(
        suhina_session::policy("device.deleteParameterMap").unwrap().agents,
        suhina_session::Agents::Denied(_)
    ));
    // Reserved, missing and malformed names are refused.
    for bad in ["Default", "Custom", "Missing", " bad", "bad\u{1}"] {
        let err = run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": bad }))
            .unwrap_err();
        assert!(!err.is_empty(), "{bad}");
    }
    assert!(!std::fs::read(&file).unwrap().is_empty());
    // A malformed library file is never overwritten; the delete fails and leaves project and file.
    std::fs::write(&file, b"not json").unwrap();
    let before = read(&mut session);
    let refused =
        run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" }))
            .unwrap_err();
    assert!(refused.contains("not a readable parameter map file"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), b"not json");
    assert_eq!(read(&mut session), before, "the refused delete changed the project");

    // Without a file the project-only configuration can be deleted; no library file is created
    // and deleting the default map's last configuration clears the device's map extension.
    std::fs::remove_file(&file).unwrap();
    run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    assert!(!file.exists(), "deleting a project-only configuration created a library file");
    let cleared = read(&mut session);
    assert!(cleared.get("parameter_map").is_none(), "{cleared}");
    assert!(cleared.get("parameter_map_configs").is_none(), "{cleared}");
    assert_eq!(cleared["dials"].as_array().unwrap().len(), 54, "{cleared}");
    // A library file whose last configuration is deleted stays a valid empty map list.
    run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["version"], 1, "{on_disk}");
    assert_eq!(on_disk["device"], "subtractive", "{on_disk}");
    assert_eq!(on_disk["maps"], json!([]), "{on_disk}");
    let cleared = read(&mut session);
    assert!(cleared.get("parameter_map").is_none(), "{cleared}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A project extension with a syntactically valid but unknown dial id is never copied into the
/// shared library file: saving refuses and leaves the valid library file byte for byte.
#[test]
fn saving_a_project_only_unknown_dial_leaves_the_library_file_unchanged() {
    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-unknown-dial", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (mut writer, track) = map_session(&base);
    run(&mut writer, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    let file = base.join("Parameter Maps").join("subtractive.json");
    let valid = std::fs::read(&file).unwrap();

    let mut project = writer.project().clone();
    let channel_id = project.tracks[0].channel.unwrap();
    let device = project
        .channels
        .iter_mut()
        .find(|channel| channel.id == channel_id)
        .and_then(|channel| channel.devices.first_mut())
        .expect("subtractive device");
    let mut configs = device.parameter_map_state().unwrap().configs;
    configs.push(("ProjectOnly".into(), vec!["not-a-dial".into()]));
    device.replace_parameter_map_configs(configs, &suhina_device_registry::dial_candidates("subtractive")).unwrap();
    let mut session = Session::new(project);
    session.set_library_base(base.clone());
    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let before = read(&mut session);
    assert_eq!(before["parameter_map_configs"][1]["name"], "ProjectOnly", "{before}");

    let refused = run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "New" }))
        .unwrap_err();
    assert!(refused.contains("not a controller dial"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), valid, "the refused save rewrote the library file");
    assert_eq!(read(&mut session), before, "the refused save changed the project");
    let _ = std::fs::remove_dir_all(&base);
}

/// Parameter-map metadata edits change controller readings and the library file without making
/// the playing engine rebuild its graph: with the new-graph queue full, every map command works.
#[test]
fn parameter_map_commands_do_not_rebuild_the_playing_graph() {
    use suhina_engine::{AudioPool, Renderer};
    use suhina_session::Player;

    let base = std::env::temp_dir().join(format!("suhina-parameter-maps-{}-unheard", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut session = Session::new(blank_project());
    session.set_library_base(base.clone());
    let track = session.project().tracks[0].id;
    run(&mut session, "device.add", json!({ "track": track.0, "id": "subtractive" })).unwrap();
    let project = session.project().clone();
    let mut renderer =
        Renderer::stopped(&project, &AudioPool::new(), 48_000, suhina_session::devices()).expect("renderer");
    session.attach_player(Player::new(renderer.controller(), None));
    let full = (0..64)
        .any(|i| run(&mut session, "track.setMute", json!({ "tracks": [track.0], "mute": i % 2 == 0 })).is_err());
    assert!(full, "the queue of new graphs is full");

    let read = |session: &mut Session| run(session, "device.read", json!({ "track": track.0, "device": 0 })).unwrap();
    let mapped = run(
        &mut session,
        "device.setParameterMap",
        json!({ "track": track.0, "device": 0, "parameters": ["filter_freq", "volume"] }),
    )
    .unwrap();
    assert_eq!(mapped["dials"], json!(["filter_freq", "volume"]), "{mapped}");
    assert_eq!(read(&mut session)["dials"], json!(["filter_freq", "volume"]));
    let saved =
        run(&mut session, "device.saveParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" })).unwrap();
    assert_eq!(saved["name"], "Live", "{saved}");
    assert_eq!(read(&mut session)["parameter_map_active"], "Live");
    let default = run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0 })).unwrap();
    assert_eq!(default["dials"].as_array().unwrap().len(), 54, "{default}");
    let chosen =
        run(&mut session, "device.selectParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" }))
            .unwrap();
    assert_eq!(chosen["dials"], json!(["filter_freq", "volume"]), "{chosen}");
    let deleted =
        run(&mut session, "device.deleteParameterMap", json!({ "track": track.0, "device": 0, "name": "Live" }))
            .unwrap();
    assert_eq!(deleted["deleted"], true, "{deleted}");
    let after_delete = read(&mut session);
    assert_eq!(after_delete["parameter_map"], json!(["filter_freq", "volume"]), "{after_delete}");
    assert!(after_delete.get("parameter_map_configs").is_none(), "{after_delete}");
    assert!(base.join("Parameter Maps").join("subtractive.json").is_file());
    let _ = std::fs::remove_dir_all(&base);
}
