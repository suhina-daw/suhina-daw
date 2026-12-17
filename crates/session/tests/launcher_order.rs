// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Launcher's columns follow the project's track order when tracks move, group, fold, are
//! added, copied or pasted, and when an older project whose columns were out of track order opens.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::json;
use suhina_model::*;
use suhina_session::{Session, blank_project};

use crate::support::run;
use suhina_test_support::ProjectBuilder;

fn project() -> Project {
    ProjectBuilder::new()
        .midi_track(1, "Bass")
        .midi_track(2, "Lead")
        .midi_track(3, "Pad")
        .notes(1, "Bass clip", 1.0, Vec::new())
        .notes(2, "Lead clip", 1.0, Vec::new())
        .notes(3, "Pad clip", 1.0, Vec::new())
        .slot(1, 0, Clip::new(ContentId(1), 0.0, 1.0))
        .slot(2, 0, Clip::new(ContentId(2), 0.0, 1.0))
        .slot(3, 0, Clip::new(ContentId(3), 0.0, 1.0))
        .build()
}

fn column_tracks(session: &Session) -> Vec<u32> {
    session.project().launcher.columns.iter().map(|column| column.track.0).collect()
}

fn slot_contents(session: &Session) -> Vec<Option<u32>> {
    session
        .project()
        .launcher
        .columns
        .iter()
        .map(|column| column.slots[0].clip.as_ref().map(|clip| clip.content.0))
        .collect()
}

#[test]
fn moving_a_track_moves_its_launcher_column_and_clip() {
    let mut session = Session::new(project());
    assert_eq!(column_tracks(&session), [1, 2, 3]);
    let moved = run(&mut session, "track.move", json!({ "track": "Pad", "to": 0 })).unwrap();
    assert_eq!(moved["position"], 0);
    assert_eq!(column_tracks(&session), [3, 1, 2]);
    assert_eq!(slot_contents(&session), [Some(3), Some(1), Some(2)]);
    let grid = run(&mut session, "project.launcher", json!({})).unwrap();
    let columns: Vec<u64> =
        grid["tracks"].as_array().unwrap().iter().map(|track| track["track"].as_u64().unwrap()).collect();
    assert_eq!(columns, [3, 1, 2]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(column_tracks(&session), [1, 2, 3]);
    assert_eq!(slot_contents(&session), [Some(1), Some(2), Some(3)]);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(column_tracks(&session), [3, 1, 2]);
    assert_eq!(slot_contents(&session), [Some(3), Some(1), Some(2)]);
}

#[test]
fn move_to_group_folder_and_ungroup_keep_columns_in_track_order() {
    let mut moved = Session::new(blank_project());
    assert_eq!(column_tracks(&moved), [1, 2, 3, 4]);
    run(&mut moved, "track.moveTo", json!({ "tracks": [4], "target": 1, "placement": "before" })).unwrap();
    assert_eq!(column_tracks(&moved), [4, 1, 2, 3]);
    run(&mut moved, "track.group", json!({ "tracks": [4, 1], "name": "Band" })).unwrap();
    assert_eq!(column_tracks(&moved), [4, 1, 2, 3], "a group has no column; its tracks stay in order");

    let mut folder = Session::new(blank_project());
    let made = run(&mut folder, "track.folder", json!({ "tracks": [1, 3], "name": "Gather" })).unwrap();
    assert_eq!(column_tracks(&folder), [1, 3, 2, 4]);
    run(&mut folder, "track.ungroup", json!({ "track": made["track"] })).unwrap();
    assert_eq!(column_tracks(&folder), [1, 3, 2, 4]);
    let group = run(&mut folder, "track.group", json!({ "tracks": [1, 4], "name": "Band" })).unwrap();
    assert_eq!(column_tracks(&folder), [1, 4, 3, 2]);
    run(&mut folder, "track.ungroup", json!({ "track": group["track"] })).unwrap();
    assert_eq!(column_tracks(&folder), [1, 4, 3, 2]);
}

#[test]
fn inserting_a_scene_after_a_presentation_folder_gives_the_folder_no_column() {
    let mut session = Session::new(blank_project());
    let made = run(&mut session, "track.folder", json!({ "tracks": [1, 3], "name": "Gather" })).unwrap();
    let folder = u32::try_from(made["track"].as_u64().unwrap()).unwrap();
    assert_eq!(column_tracks(&session), [1, 3, 2, 4]);
    run(&mut session, "scene.insert", json!({ "scene": 0 })).unwrap();
    assert_eq!(column_tracks(&session), [1, 3, 2, 4], "a presentation folder takes no Launcher column");
    assert!(session.project().launcher.columns.iter().all(|column| column.track.0 != folder));
    assert_eq!(session.project().validate(), Ok(()));
}

#[test]
fn added_duplicated_and_pasted_tracks_place_their_columns_with_their_track() {
    let mut session = Session::new(blank_project());
    let added = run(&mut session, "track.add", json!({ "kind": "midi", "name": "After 2", "after": 2 })).unwrap();
    let new_id = u32::try_from(added["track"].as_u64().unwrap()).unwrap();
    assert_eq!(column_tracks(&session), [1, 2, new_id, 3, 4]);

    let mut copied = Session::new(project());
    let duplicated = run(&mut copied, "track.duplicate", json!({ "tracks": [1] })).unwrap();
    let copy_id = u32::try_from(duplicated["tracks"][0].as_u64().unwrap()).unwrap();
    assert_eq!(column_tracks(&copied), [1, copy_id, 2, 3]);
    run(&mut copied, "edit.undo", json!({})).unwrap();
    assert_eq!(column_tracks(&copied), [1, 2, 3]);

    run(&mut copied, "track.copy", json!({ "tracks": [1] })).unwrap();
    let pasted = run(&mut copied, "track.paste", json!({ "after": "Bass" })).unwrap();
    let pasted_id = u32::try_from(pasted["tracks"][0].as_u64().unwrap()).unwrap();
    assert_eq!(column_tracks(&copied), [1, pasted_id, 2, 3]);
}

#[test]
fn an_opened_project_orders_columns_out_of_track_order() {
    let mut saved = project();
    saved.launcher.columns =
        vec![saved.launcher.columns.remove(2), saved.launcher.columns.remove(0), saved.launcher.columns.remove(0)];
    assert_eq!(saved.launcher.columns.iter().map(|column| column.track.0).collect::<Vec<_>>(), [3, 1, 2]);
    let session = Session::new(saved);
    assert_eq!(column_tracks(&session), [1, 2, 3]);
    assert_eq!(slot_contents(&session), [Some(1), Some(2), Some(3)]);
}
