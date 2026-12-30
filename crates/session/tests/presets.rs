// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Presets of your own (docs/spec/presets.md): which preset a device holds, saving and updating
//! one, and trying one on a track.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_session::{Player, Projects, Session, blank_project};

use crate::support::run;
use crate::temp_dir::TempDir;

/// A library folder of the test's own, and a session on it with a MIDI track 1 and an audio
/// track with an EQ.
fn library(name: &str) -> (TempDir, Session, u64) {
    let dir = crate::temp_dir::TempDir::new(name);
    let mut session = Session::new(blank_project());
    session.set_library_base(dir.to_path_buf());
    let track = run(&mut session, "track.add", json!({ "kind": "audio" })).unwrap()["track"].as_u64().unwrap();
    run(&mut session, "device.add", json!({ "track": track, "id": "eq" })).unwrap();
    (dir, session, track)
}

fn set(session: &mut Session, track: u64, param: &str, value: f64) {
    run(session, "device.setParam", json!({ "track": track, "device": 0, "param": param, "value": value })).unwrap();
}

fn held(session: &mut Session, track: u64) -> Value {
    run(session, "device.presetState", json!({ "track": track, "device": 0 })).unwrap()
}

fn param_of(session: &Session, track: u64, param: &str) -> f64 {
    let track = suhina_model::TrackId(u32::try_from(track).unwrap());
    let device = &session.project().channel_of_track(track).unwrap().devices[0];
    device.params.iter().rev().find(|p| p.id == param).unwrap().value
}

/// A parameter of the EQ and two values of it that are not its default.
const EQ_PARAM: (&str, f64, f64) = ("output", 3.0, -4.0);

#[test]
fn a_device_holds_the_preset_it_was_saved_as_until_it_changes() {
    let (dir, mut session, track) = library("preset-held");
    let (param, one, two) = EQ_PARAM;
    assert_eq!(held(&mut session, track)["name"], Value::Null);
    assert_eq!(held(&mut session, track)["can_save"], true);

    set(&mut session, track, param, one);
    let saved =
        run(&mut session, "device.savePreset", json!({ "track": track, "device": 0, "name": " Low Lift " })).unwrap();
    assert_eq!(saved["name"], "Low Lift");
    let state = held(&mut session, track);
    assert_eq!((state["name"].as_str(), state["changed"].as_bool()), (Some("Low Lift"), Some(false)));
    assert_eq!(state["preset"], saved["preset"]);

    // Changed, and put back by hand: it is the preset's sound again.
    set(&mut session, track, param, two);
    assert_eq!(held(&mut session, track)["changed"], true);
    assert_eq!(held(&mut session, track)["can_update"], true);
    set(&mut session, track, param, one);
    assert_eq!(held(&mut session, track)["changed"], false);

    // Undo takes back the edits after the save, and the preset stays on the disk and the device.
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(held(&mut session, track)["name"], "Low Lift");
    assert!(Path::new(saved["preset"].as_str().unwrap()).is_file());

    // The project keeps it.
    let file = dir.join("Song.suhina");
    session.save(&file, false).unwrap();
    let (mut opened, _) = Session::open_with_base(&file, Some(&dir)).unwrap();
    assert_eq!(held(&mut opened, track)["name"], "Low Lift");
    assert_eq!(held(&mut opened, track)["changed"], false);
}

#[test]
fn a_name_in_use_is_refused_until_replaced_and_keeps_its_details() {
    let (_dir, mut session, track) = library("preset-replace");
    let (param, one, two) = EQ_PARAM;
    set(&mut session, track, param, one);
    let save = |name: &str| json!({ "track": track, "device": 0, "name": name });
    let saved = run(&mut session, "device.savePreset", save("Low Lift")).unwrap();
    let path = PathBuf::from(saved["preset"].as_str().unwrap());
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["author"] = json!("kivi");
    file["description"] = json!("For a thin bass.");
    file["tags"] = json!(["warm"]);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();

    set(&mut session, track, param, two);
    let before = std::fs::read(&path).unwrap();
    // Whatever the case of its letters: two of the systems keep one file for both.
    let refused = run(&mut session, "device.savePreset", save("low lift")).unwrap_err();
    assert!(refused.contains("already have a preset called Low Lift"), "{refused}");
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing was written");

    let mut replace = save("low lift");
    replace["replace"] = json!(true);
    let replaced = run(&mut session, "device.savePreset", replace).unwrap();
    assert_eq!(replaced["replaced"], true);
    assert_eq!(replaced["preset"], saved["preset"]);
    let after: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(after["params"][param], two);
    assert_eq!(
        (&after["name"], &after["author"], &after["description"], &after["tags"]),
        (&json!("Low Lift"), &json!("kivi"), &json!("For a thin bass."), &json!(["warm"]))
    );

    // Updating does the same for the preset the device holds.
    set(&mut session, track, param, one);
    run(&mut session, "device.updatePreset", json!({ "track": track, "device": 0 })).unwrap();
    let after: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!((&after["params"][param], &after["description"]), (&json!(one), &json!("For a thin bass.")));
    assert_eq!(held(&mut session, track)["changed"], false);
}

#[test]
fn only_an_own_preset_that_is_there_is_updated() {
    let (_dir, mut session, track) = library("preset-update");
    let update = json!({ "track": track, "device": 0 });
    assert!(run(&mut session, "device.updatePreset", update.clone()).unwrap_err().contains("holds no preset"));

    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "eq").unwrap();
    run(&mut session, "device.remove", update.clone()).unwrap();
    run(&mut session, "device.add", json!({ "track": track, "stock": stock.key })).unwrap();
    let state = held(&mut session, track);
    assert_eq!((state["stock"].as_str(), state["changed"].as_bool()), (Some(stock.key), Some(false)));
    assert!(run(&mut session, "device.updatePreset", update.clone()).unwrap_err().contains("ships with Suhina"));

    let saved = run(&mut session, "device.savePreset", json!({ "track": track, "device": 0, "name": "Mine" })).unwrap();
    std::fs::remove_file(saved["preset"].as_str().unwrap()).unwrap();
    assert_eq!(held(&mut session, track)["name"], "Mine", "a missing preset leaves its name");
    assert!(run(&mut session, "device.updatePreset", update).unwrap_err().contains("missing"));
    for bad in [json!({ "track": track }), json!({ "track": track, "device": 9 }), json!({ "track": 999, "device": 0 })]
    {
        assert!(run(&mut session, "device.updatePreset", bad.clone()).is_err(), "{bad}");
        assert!(run(&mut session, "device.presetState", bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn a_drum_kit_holds_its_preset_and_a_pad_changes_it() {
    let (_dir, mut session, _) = library("preset-kit");
    let track = run(&mut session, "track.add", json!({ "device": "drum-kit" })).unwrap()["track"].as_u64().unwrap();
    run(&mut session, "device.savePreset", json!({ "track": track, "device": 0, "name": "Kit A" })).unwrap();
    assert_eq!(held(&mut session, track)["changed"], false);
    run(&mut session, "branch.setVolume", json!({ "track": track, "device": 0, "branch": 0, "db": -6.0 })).unwrap();
    assert_eq!(held(&mut session, track)["changed"], true);
    run(&mut session, "device.updatePreset", json!({ "track": track, "device": 0 })).unwrap();
    assert_eq!(held(&mut session, track)["changed"], false);
}

/// What a renderer plays of the session now.
fn peak(renderer: &mut suhina_engine::Renderer) -> f32 {
    let mut block = vec![0.0_f32; 2 * 512];
    let mut peak = 0.0_f32;
    for _ in 0..40 {
        renderer.process(&mut block);
        peak = block.iter().fold(peak, |peak, sample| peak.max(sample.abs()));
    }
    peak
}

/// A session with a note on its MIDI track, a renderer that plays it, and an own FM Synth preset
/// that is silent, so a trial is heard as silence.
fn playing(name: &str) -> (TempDir, Session, suhina_engine::Renderer, String) {
    let dir = crate::temp_dir::TempDir::new(name);
    let mut session = Session::new(suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new()
            .midi_track(1, "Keys")
            .notes(1, "Riff", 64.0, vec![suhina_model::Note::new(0.0, 64.0, 60, 0.8)])
            .clip(1, suhina_model::Clip::new(suhina_model::ContentId(1), 0.0, 64.0))
            .build_without_ids(),
    ));
    session.set_library_base(dir.to_path_buf());
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "volume", "normalized": 0.0 }))
        .unwrap();
    let saved = run(&mut session, "device.savePreset", json!({ "track": 1, "device": 0, "name": "Hush" })).unwrap();
    let preset = saved["preset"].as_str().unwrap().to_owned();
    run(&mut session, "device.remove", json!({ "track": 1, "device": 0 })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap();
    let mut renderer = suhina_engine::Renderer::new(session.project(), 48_000, suhina_session::devices()).unwrap();
    session.attach_player(Player::new(renderer.controller(), None));
    (dir, session, renderer, preset)
}

#[test]
fn a_tried_preset_is_heard_and_leaves_the_project_alone() {
    let (_dir, mut session, mut renderer, preset) = playing("preset-try");
    run(&mut session, "transport.play", json!({})).unwrap();
    assert!(peak(&mut renderer) > 0.01, "the track plays");
    let before = session.project().clone();
    let steps = session.undo_steps();

    let tried = run(&mut session, "preset.try", json!({ "track": 1, "preset": preset })).unwrap();
    assert_eq!((tried["active"].as_bool(), tried["name"].as_str()), (Some(true), Some("Hush")));
    peak(&mut renderer);
    assert!(peak(&mut renderer) < 0.001, "the silent preset is heard");
    assert_eq!(session.undo_steps(), steps, "a trial is no undo step");
    assert_eq!(session.project().channels, before.channels, "the project keeps the old sound");

    run(&mut session, "preset.endTry", json!({})).unwrap();
    peak(&mut renderer);
    assert!(peak(&mut renderer) > 0.01, "the old sound is back");
    assert_eq!(run(&mut session, "preset.tryState", json!({})).unwrap()["active"], false);
    assert_eq!(run(&mut session, "preset.endTry", json!({})).unwrap()["ended"], false);
}

#[test]
fn changing_a_tried_device_keeps_the_preset_in_a_step_of_its_own() {
    let (_dir, mut session, track) = library("preset-try-keep");
    let (param, one, two) = EQ_PARAM;
    set(&mut session, track, param, one);
    let saved = run(&mut session, "device.savePreset", json!({ "track": track, "device": 0, "name": "Lift" })).unwrap();
    run(&mut session, "device.remove", json!({ "track": track, "device": 0 })).unwrap();
    run(&mut session, "device.add", json!({ "track": track, "id": "eq" })).unwrap();
    let plain = session.project().channels.clone();

    run(&mut session, "preset.try", json!({ "track": track, "preset": saved["preset"] })).unwrap();
    // An edit elsewhere leaves the trial.
    run(&mut session, "track.setVolume", json!({ "tracks": [1], "db": -3.0 })).unwrap();
    assert!(session.tried_preset().is_some());
    run(&mut session, "edit.undo", json!({})).unwrap();

    set(&mut session, track, param, two);
    assert!(session.tried_preset().is_none());
    assert_eq!(param_of(&session, track, param), two);
    assert_eq!(held(&mut session, track)["name"], "Lift");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(param_of(&session, track, param), one, "the preset as it was tried");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().channels, plain, "and the old sound");
}

#[test]
fn a_trial_finds_its_place_and_ends_with_its_track() {
    let (_dir, mut session, track) = library("preset-try-place");
    let stock = |id: &str| suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == id).unwrap();
    let kind = |id: &str| suhina_device_registry::info(id).unwrap().role;
    // An effect the track does not have goes last; the moves of a trial leave nothing behind.
    let other = suhina_device_registry::stock_presets()
        .iter()
        .find(|s| s.preset.device != "eq" && kind(s.preset.device) == suhina_device_api::Role::Effect)
        .unwrap();
    let tried = run(&mut session, "preset.try", json!({ "track": track, "stock": other.key })).unwrap();
    assert_eq!(tried["device"], 1);
    let tried = run(&mut session, "preset.try", json!({ "track": track, "stock": stock("eq").key })).unwrap();
    assert_eq!(tried["device"], 0);
    let id = suhina_model::TrackId(u32::try_from(track).unwrap());
    assert_eq!(session.devices_with_trial(id).unwrap().len(), 1);
    assert_eq!(session.devices_with_trial(suhina_model::TrackId(1)), None);

    // An instrument does not play on an audio track, and the trial stays where it was.
    let refused = run(&mut session, "preset.try", json!({ "track": track, "stock": stock("fm-synth").key }));
    assert!(refused.unwrap_err().contains("MIDI track"));
    assert_eq!(run(&mut session, "preset.tryState", json!({})).unwrap()["device"], 0);

    run(&mut session, "track.delete", json!({ "track": track })).unwrap();
    assert!(session.tried_preset().is_none());
    assert!(run(&mut session, "preset.keep", json!({})).is_err());

    for bad in [
        json!({ "track": 1 }),
        json!({ "track": 1, "stock": "no/such" }),
        json!({ "track": 1, "preset": "/no/such.eq.preset.suhina" }),
        json!({ "track": 1, "preset": "/etc/passwd" }),
        json!({ "track": 1, "stock": stock("eq").key, "preset": "x" }),
        json!({ "track": 1, "stock": stock("eq").key, "device": 5 }),
    ] {
        assert!(run(&mut session, "preset.try", bad.clone()).is_err(), "{bad}");
        assert!(session.tried_preset().is_none(), "{bad}");
    }
}

#[test]
fn a_trial_ends_when_another_project_is_shown() {
    let mut projects = Projects::default();
    let first = projects.add(Session::new(blank_project()), None).unwrap();
    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "fm-synth").unwrap();
    run(&mut projects, "preset.try", json!({ "track": 1, "stock": stock.key })).unwrap();
    projects.add(Session::new(blank_project()), None).unwrap();
    projects.switch(first).unwrap();
    assert!(projects.get(first).unwrap().tried_preset().is_none());
}
