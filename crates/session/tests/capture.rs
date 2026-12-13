// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `clip.capture`: the notes the MIDI inputs just played become the selected empty slot's clip.
#![allow(clippy::unwrap_used)] // a test harness

use serde_json::json;
use suhina_engine::{LiveEvent, LiveSource, live_now, port_id};
use suhina_model::{Clip, ContentId, LauncherColumn, Note, Scene, Slot, TrackId};
use suhina_session::{Projects, Session};
use suhina_test_support::ProjectBuilder;

use crate::support::run;

/// A MIDI track with an empty slot 0 and a clip in slot 1, and the tempo at 120 BPM.
fn project() -> suhina_model::Project {
    ProjectBuilder::new()
        .midi_track(1, "Keys")
        .notes(1, "Existing", 4.0, vec![Note::new(0.0, 1.0, 60, 0.8)])
        .slot(1, 1, Clip::new(ContentId(1), 0.0, 4.0))
        .build()
}

fn opened(project: suhina_model::Project) -> Projects {
    let mut projects = Projects::new();
    projects.add(Session::new(project), None).unwrap();
    projects
}

fn select_slot(projects: &mut Projects, scene: usize) {
    run(projects, "track.select", json!({ "track": 1 })).unwrap();
    run(projects, "slot.select", json!({ "track": 1, "scene": scene })).unwrap();
}

/// Plays each `(start, end, key, velocity)` on the Launchkey's performance port, in seconds from
/// `base` on the live clock. Future times are fine: the buffer keeps them, and the command lines
/// them up by the notes themselves.
fn play(projects: &Projects, base: u64, notes: &[(f64, f64, u8, f32)]) {
    let input = projects.live_input();
    let source = LiveSource { port: port_id("Launchkey MK4 61 MIDI"), channel: 0 };
    for &(start, end, key, velocity) in notes {
        let at = |seconds: f64| base + (seconds * 1_000_000.0) as u64;
        input.send_at(source, LiveEvent::NoteOn { key, velocity }, at(start));
        input.send_at(source, LiveEvent::NoteOff { key }, at(end));
    }
}

#[test]
fn capture_makes_a_clip_from_the_notes_played() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    let base = live_now();
    play(&projects, base, &[(1.0, 1.5, 60, 100.0 / 127.0), (1.5, 2.0, 64, 80.0 / 127.0)]);
    assert_eq!(run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"], 2);

    let made = run(&mut projects, "clip.capture", json!({})).unwrap();
    assert_eq!(made["track"], 1);
    assert_eq!(made["scene"], 0);
    assert_eq!(made["length"], 4.0, "two beats rounded up to one 4/4 bar");
    let clip = made["clip"].as_u64().unwrap();
    let notes = run(&mut projects, "note.list", json!({ "track": 1, "clip": clip })).unwrap();
    let notes = notes.as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["time"].as_f64(), Some(0.0));
    assert_eq!(notes[0]["length"].as_f64(), Some(1.0));
    assert_eq!(notes[0]["key"], 60);
    assert_eq!(notes[0]["velocity"], 100);
    assert_eq!(notes[1]["time"].as_f64(), Some(1.0));
    assert_eq!(notes[1]["length"].as_f64(), Some(1.0));
    assert_eq!(notes[1]["key"], 64);
    assert_eq!(notes[1]["velocity"], 80);
    assert_eq!(
        run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"],
        0,
        "the take empties the buffer"
    );

    let selection = run(&mut projects, "project.selection", json!({})).unwrap();
    assert_eq!(selection["clip"]["id"], clip, "the captured clip is selected");
    assert_eq!(selection["slot"]["scene"], 0);
}

#[test]
fn capture_refuses_a_frozen_track_and_keeps_the_notes() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    run(&mut projects, "track.freeze", json!({ "track": 1 })).unwrap();
    let base = live_now();
    play(&projects, base, &[(1.0, 1.5, 60, 1.0)]);
    let error = run(&mut projects, "clip.capture", json!({})).unwrap_err();
    assert!(error.contains("frozen"), "{error}");
    assert_eq!(
        run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"],
        1,
        "the refused capture did not take the buffer"
    );
    run(&mut projects, "track.unfreeze", json!({ "track": 1 })).unwrap();
    run(&mut projects, "clip.capture", json!({})).unwrap();
}

#[test]
fn a_capture_with_nothing_in_the_window_keeps_the_buffer() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    // At 120 BPM eight 4/4 bars are sixteen seconds; this note starts before that window and
    // ends thirty seconds in, so it is the newest end but nothing started inside the window.
    let base = live_now();
    play(&projects, base, &[(0.0, 30.0, 60, 1.0)]);
    assert_eq!(run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"], 1);
    let error = run(&mut projects, "clip.capture", json!({})).unwrap_err();
    assert!(error.contains("no notes"), "{error}");
    assert_eq!(
        run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"],
        1,
        "a failed capture changes nothing"
    );
}

#[test]
fn capture_creates_nothing_without_notes() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    let error = run(&mut projects, "clip.capture", json!({})).unwrap_err();
    assert!(error.contains("no notes"), "{error}");
    let info = run(&mut projects, "project.info", json!({})).unwrap();
    assert_eq!(info["launcher_clips"], 1, "the pre-existing clip is the only one");
}

#[test]
fn capture_keeps_only_the_last_eight_bars() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    let base = live_now();
    // At 120 BPM eight 4/4 bars are sixteen seconds; the first note is outside them, the second
    // is the newest and sets the window's end.
    play(&projects, base, &[(0.0, 0.5, 48, 1.0), (20.0, 20.5, 72, 1.0)]);
    let made = run(&mut projects, "clip.capture", json!({})).unwrap();
    let clip = made["clip"].as_u64().unwrap();
    let notes = run(&mut projects, "note.list", json!({ "track": 1, "clip": clip })).unwrap();
    let notes = notes.as_array().unwrap();
    assert_eq!(notes.len(), 1, "the note before the eight bars is left out");
    assert_eq!(notes[0]["key"], 72);
    assert_eq!(notes[0]["time"].as_f64(), Some(0.0));
}

#[test]
fn capture_refuses_a_filled_slot_and_keeps_the_notes() {
    let mut projects = opened(project());
    select_slot(&mut projects, 1);
    let base = live_now();
    play(&projects, base, &[(1.0, 1.5, 60, 1.0)]);
    let error = run(&mut projects, "clip.capture", json!({})).unwrap_err();
    assert!(error.contains("already has a clip"), "{error}");
    assert_eq!(run(&mut projects, "project.info", json!({})).unwrap()["capture_notes"], 1, "the take did not run");

    select_slot(&mut projects, 0);
    run(&mut projects, "clip.capture", json!({})).unwrap();
}

#[test]
fn capture_refuses_a_track_that_does_not_play_notes() {
    let project = ProjectBuilder::new()
        .audio_track(1, "Audio")
        .with(|project| {
            project.launcher.scenes.push(Scene { name: "Scene 1".into(), ..Scene::default() });
            project.launcher.columns.push(LauncherColumn { track: TrackId(1), slots: vec![Slot::default()] });
        })
        .build();
    let mut projects = opened(project);
    select_slot(&mut projects, 0);
    play(&projects, live_now(), &[(1.0, 1.5, 60, 1.0)]);
    let error = run(&mut projects, "clip.capture", json!({})).unwrap_err();
    assert!(error.contains("not a MIDI track"), "{error}");
}

#[test]
fn undo_removes_the_captured_clip_in_one_step() {
    let mut projects = opened(project());
    select_slot(&mut projects, 0);
    play(&projects, live_now(), &[(1.0, 1.5, 60, 1.0)]);
    run(&mut projects, "clip.capture", json!({})).unwrap();
    assert_eq!(run(&mut projects, "project.info", json!({})).unwrap()["launcher_clips"], 2);

    run(&mut projects, "edit.undo", json!({})).unwrap();
    let info = run(&mut projects, "project.info", json!({})).unwrap();
    assert_eq!(info["launcher_clips"], 1, "the captured clip and its notes went together");
    assert_eq!(info["capture_notes"], 0, "undo does not bring the notes back into the buffer");

    run(&mut projects, "edit.redo", json!({})).unwrap();
    assert_eq!(run(&mut projects, "project.info", json!({})).unwrap()["launcher_clips"], 2);
}
