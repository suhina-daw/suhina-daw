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
    let saved = |session: &Session| suhina_project_file::to_json(session.project());
    let file = saved(&session);
    let steps = session.undo_steps();

    let tried = run(&mut session, "preset.try", json!({ "track": 1, "preset": preset })).unwrap();
    assert_eq!((tried["active"].as_bool(), tried["name"].as_str()), (Some(true), Some("Hush")));
    peak(&mut renderer);
    assert!(peak(&mut renderer) < 0.001, "the silent preset is heard");
    assert_eq!(session.undo_steps(), steps, "a trial is no undo step");
    assert_eq!(session.project().channels, before.channels, "the project keeps the old sound");
    assert_eq!(saved(&session), file, "and nothing of the trial is in its file");

    run(&mut session, "preset.endTry", json!({})).unwrap();
    peak(&mut renderer);
    assert!(peak(&mut renderer) > 0.01, "the old sound is back");
    assert_eq!(saved(&session), file);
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

    run(&mut session, "preset.try", json!({ "track": track, "device": 0, "preset": saved["preset"] })).unwrap();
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

/// A session with the preset Lift (+3 dB) tried on a plain EQ.
fn trying_lift(name: &str) -> (TempDir, Session, u64) {
    let (dir, mut session, track) = library(name);
    set(&mut session, track, "output", 3.0);
    let saved = run(&mut session, "device.savePreset", json!({ "track": track, "device": 0, "name": "Lift" })).unwrap();
    run(&mut session, "device.remove", json!({ "track": track, "device": 0 })).unwrap();
    run(&mut session, "device.add", json!({ "track": track, "id": "eq" })).unwrap();
    run(&mut session, "preset.try", json!({ "track": track, "device": 0, "preset": saved["preset"] })).unwrap();
    (dir, session, track)
}

#[test]
fn only_an_edit_that_goes_through_and_is_heard_keeps_a_trial() {
    let (_dir, mut session, track) = trying_lift("preset-try-keeps-not");
    let plain = session.project().channels.clone();
    let steps = session.undo_steps();
    let device = json!({ "track": track, "device": 0 });
    let with = |extra: Value| {
        let mut params = device.clone();
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        params
    };
    for (id, bad) in [
        ("device.setParam", with(json!({ "param": "nothing", "value": 1.0 }))),
        ("device.setParam", with(json!({ "param": "output" }))),
        ("device.savePreset", with(json!({ "name": "lift" }))),
        ("device.savePreset", with(json!({ "name": "a/b" }))),
    ] {
        assert!(run(&mut session, id, bad.clone()).is_err(), "{id} {bad}");
        assert!(session.tried_preset().is_some(), "{id} {bad}: the trial goes on");
        assert_eq!((session.undo_steps(), &session.project().channels), (steps, &plain), "{id} {bad}");
    }
    // The value it has already changes nothing.
    run(&mut session, "device.setParam", with(json!({ "param": "output", "value": 3.0 }))).unwrap();
    assert!(session.tried_preset().is_some());
    run(&mut session, "device.setCollapsed", with(json!({ "collapsed": true }))).unwrap();
    assert!(session.tried_preset().is_some(), "folding the panel is not about the sound");
    run(&mut session, "preset.endTry", json!({})).unwrap();
    assert_eq!(session.project().channels, plain);

    // Taking the device away is taking the project's own away.
    for (id, params) in
        [("device.remove", device.clone()), ("device.removeMany", json!({ "track": track, "devices": [0] }))]
    {
        let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "eq").unwrap();
        run(&mut session, "preset.try", json!({ "track": track, "device": 0, "stock": stock.key })).unwrap();
        run(&mut session, id, params).unwrap();
        assert!(session.tried_preset().is_none());
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert_eq!(session.project().channels, plain, "{id}: undo brings the plain EQ back");
    }
}

#[test]
fn a_tried_instrument_before_other_devices_leaves_their_places() {
    let dir = TempDir::new("preset-try-shift");
    let mut session = Session::new(blank_project());
    session.set_library_base(dir.to_path_buf());
    let id = suhina_model::TrackId(1);
    for value in [3.0, -4.0] {
        let at = session.project().channel_of_track(id).unwrap().devices.len();
        run(&mut session, "device.add", json!({ "track": 1, "id": "eq" })).unwrap();
        run(&mut session, "device.setParam", json!({ "track": 1, "device": at, "param": "output", "value": value }))
            .unwrap();
    }
    let outputs = |session: &Session| -> Vec<f64> {
        let devices = &session.project().channel_of_track(id).unwrap().devices;
        devices.iter().filter_map(|d| d.params.iter().rev().find(|p| p.id == "output")).map(|p| p.value).collect()
    };
    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "fm-synth").unwrap();
    let tried = run(&mut session, "preset.try", json!({ "track": 1, "stock": stock.key })).unwrap();
    assert_eq!((tried["device"].as_u64(), session.devices_with_trial(id).unwrap().len()), (Some(0), 3));
    let synth = json!({ "id": tried["device_id"] });

    // An index is the project's, as track.devices gives it, and an id is the same device always.
    let first = session.project().channel_of_track(id).unwrap().devices[0].id.0;
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "output", "value": 2.0 })).unwrap();
    let named = json!({ "track": 1, "device": { "id": first }, "param": "output", "value": 1.0 });
    run(&mut session, "device.setParam", named).unwrap();
    assert_eq!(outputs(&session), [1.0, -4.0]);
    assert!(session.tried_preset().is_some(), "another device's edit leaves the trial");

    // What is added meanwhile gets an id of its own, and the trial's device keeps its id when kept.
    run(&mut session, "device.add", json!({ "track": 1, "id": "eq" })).unwrap();
    run(&mut session, "device.setCollapsed", json!({ "track": 1, "device": synth, "collapsed": true })).unwrap();
    assert!(session.tried_preset().is_some());
    let kept = run(&mut session, "preset.keep", json!({})).unwrap();
    assert_eq!(kept["device"], 0);
    let devices = &session.project().channel_of_track(id).unwrap().devices;
    let ids: std::collections::HashSet<_> = devices.iter().map(|device| device.id).collect();
    assert_eq!((devices.len(), ids.len(), json!(devices[0].id.0)), (4, 4, synth["id"].clone()));
    assert!(session.project().collapsed_devices.contains(&devices[0].id), "it is folded still");
    let text = suhina_project_file::to_json(session.project());
    let opened = suhina_project_file::from_json(&text).unwrap();
    assert_eq!(opened.channels, session.project().channels);

    // Taken away while it is only tried, there is nothing to undo.
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "preset.try", json!({ "track": 1, "stock": stock.key })).unwrap();
    let steps = session.undo_steps();
    let synth = run(&mut session, "preset.tryState", json!({})).unwrap()["device_id"].clone();
    run(&mut session, "device.removeMany", json!({ "track": 1, "devices": [{ "id": synth }] })).unwrap();
    assert!(session.tried_preset().is_none());
    assert_eq!((session.undo_steps(), outputs(&session)), (steps, vec![1.0, -4.0]));
}

#[test]
fn removing_a_tried_instrument_removes_the_one_it_plays_for() {
    let dir = TempDir::new("preset-try-replace");
    let mut session = Session::new(blank_project());
    session.set_library_base(dir.to_path_buf());
    run(&mut session, "device.add", json!({ "track": 1, "id": "sampler" })).unwrap();
    let plain = session.project().channels.clone();
    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "fm-synth").unwrap();
    for (many, by_id) in [(false, false), (false, true), (true, false), (true, true)] {
        let tried = run(&mut session, "preset.try", json!({ "track": 1, "stock": stock.key })).unwrap();
        let named = if by_id { json!({ "id": tried["device_id"] }) } else { json!(0) };
        let wrong = json!({ "track": 1, "device": { "id": 4_000_000 } });
        assert!(run(&mut session, "device.remove", wrong).is_err());
        assert!(session.tried_preset().is_some(), "a device that is not there ends nothing");
        let made = session.undo_steps().1;
        match many {
            true => run(&mut session, "device.removeMany", json!({ "track": 1, "devices": [named] })),
            false => run(&mut session, "device.remove", json!({ "track": 1, "device": named })),
        }
        .unwrap();
        assert!(session.tried_preset().is_none() && session.project().channels[0].devices.is_empty());
        assert_eq!(session.undo_steps().1, made + 1, "one step");
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert_eq!(session.project().channels, plain, "the Sampler is back, not the synth");
    }
}

#[test]
fn a_device_that_runs_another_file_of_the_same_name_has_changed() {
    let (dir, mut session, track) = library("preset-held-file");
    let made = json!({ "track": track, "id": "nam-cab-loader" });
    for folder in ["A", "B"] {
        let path = dir.join("Sounds").join(folder).join("cab.wav");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&path, spec).unwrap();
        (0..64).for_each(|i| wav.write_sample(if i == 0 { 9000i16 } else { 0 }).unwrap());
        wav.finalize().unwrap();
    }
    run(&mut session, "device.add", made).unwrap();
    let file = |session: &mut Session, folder: &str| {
        let path = dir.join("Sounds").join(folder).join("cab.wav");
        run(session, "device.setNamFile", json!({ "track": track, "device": 1, "path": path })).unwrap();
    };
    let state = |session: &mut Session| {
        let state = run(session, "device.presetState", json!({ "track": track, "device": 1 })).unwrap();
        (state["changed"] == true, state["can_update"] == true)
    };
    file(&mut session, "A");
    run(&mut session, "device.savePreset", json!({ "track": track, "device": 1, "name": "Cab" })).unwrap();
    assert_eq!(state(&mut session), (false, false));
    file(&mut session, "B");
    assert_eq!(state(&mut session), (true, true));
    file(&mut session, "A");
    assert_eq!(state(&mut session), (false, false));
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
    assert_eq!(tried["device"], 1);
    let id = suhina_model::TrackId(u32::try_from(track).unwrap());
    assert_eq!(session.devices_with_trial(id).unwrap().len(), 2);
    assert_eq!(session.devices_with_trial(suhina_model::TrackId(1)), None);

    // An instrument does not play on an audio track, and the trial stays where it was.
    let refused = run(&mut session, "preset.try", json!({ "track": track, "stock": stock("fm-synth").key }));
    assert!(refused.unwrap_err().contains("MIDI track"));
    assert_eq!(run(&mut session, "preset.tryState", json!({})).unwrap()["device"], 1);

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

#[test]
fn try_a_second_eq_after_a_compressor_and_target_either_slot() {
    let (_dir, mut session, track) = library("preset-try-second-eq");
    run(&mut session, "device.add", json!({"track": track, "id": "compressor"})).unwrap();
    let id = suhina_model::TrackId(u32::try_from(track).unwrap());
    let before = session.project().channel_of_track(id).unwrap().devices.clone();
    let mut eq = suhina_device_registry::stock_presets().iter().filter(|s| s.preset.device == "eq");
    let (a, b) = (eq.next().unwrap().key, eq.next().unwrap().key);
    let add = json!({"track":track,"stock":a,"append":true});
    for _ in 0..2 {
        let tried = run(&mut session, "preset.try", add.clone()).unwrap();
        assert_eq!(tried["device"], 2);
        let heard = session.devices_with_trial(id).unwrap();
        assert_eq!(heard.len(), 3);
        assert_eq!(heard[..2], before);
        assert_eq!(session.project().channel_of_track(id).unwrap().devices, before);
        assert!(run(&mut session, "preset.try", json!({"track":track,"stock":b,"append":true,"device":0})).is_err());
        assert_eq!(session.devices_with_trial(id).unwrap(), heard);
        run(&mut session, "preset.endTry", json!({})).unwrap();
        assert_eq!(session.project().channel_of_track(id).unwrap().devices, before);
    }
    run(&mut session, "preset.try", add).unwrap();
    run(&mut session, "preset.keep", json!({})).unwrap();
    let kept = session.project().channel_of_track(id).unwrap().devices.clone();
    assert_eq!(kept.len(), 3);
    for slot in [2, 0] {
        let trial = run(&mut session, "preset.try", json!({"track":track,"stock":b,"device":slot})).unwrap();
        assert_eq!(trial["device"], slot);
        let heard = session.devices_with_trial(id).unwrap();
        assert_eq!(heard[2 - slot], kept[2 - slot]);
        assert_eq!(heard[1], kept[1]);
        assert_ne!(heard[slot], kept[slot]);
    }
    run(&mut session, "preset.endTry", json!({})).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().channel_of_track(id).unwrap().devices, before);
}

#[test]
fn an_eq_compressor_eq_trial_leaves_existing_eq_alone_and_keeps_or_discards_all_three() {
    let (_dir, mut session, track) = library("preset-try-chain");
    let id = suhina_model::TrackId(u32::try_from(track).unwrap());
    set(&mut session, track, "output", 4.0);
    let original = session.project().channel_of_track(id).unwrap().devices.clone();
    let before = suhina_project_file::to_json(session.project());
    let steps = session.undo_steps();
    let start = json!({"track":track,"stock":"eq/bass-room"});
    let add = json!({"track":track,"effect":"compressor","append":true});
    for keep in [false, true] {
        let first = run(&mut session, "preset.try", start.clone()).unwrap();
        assert_eq!(first["device"], 1);
        run(&mut session, "device.setParam", json!({"track":track,"device":1,"param":"output","value":-4.0})).unwrap();
        let second = run(&mut session, "preset.try", add.clone()).unwrap();
        assert_eq!(second["device"], 2);
        let last =
            run(&mut session, "preset.try", json!({"track":track,"stock":"eq/bass-room","append":true})).unwrap();
        assert_eq!(last["count"], 3);
        assert_ne!(first["device_id"], last["device_id"]);
        let heard = session.devices_with_trial(id).unwrap();
        assert_eq!(heard.len(), 4);
        assert_eq!(heard[..1], original);
        assert_eq!(heard[1].params.iter().rev().find(|p| p.id == "output").unwrap().value, -4.0);
        assert_eq!(heard[2].kind, suhina_model::DeviceKind::Builtin("compressor".into()));
        let browsed = run(&mut session, "preset.try", json!({"track":track,"stock":"eq/telephone"})).unwrap();
        assert_eq!(browsed["device"], 3);
        assert_eq!(session.devices_with_trial(id).unwrap()[..3], heard[..3]);
        run(
            &mut session,
            "device.setEnabled",
            json!({"track":track,"device":{"id":second["device_id"]},"enabled":false}),
        )
        .unwrap();
        let final_chain = session.devices_with_trial(id).unwrap();
        assert!(!final_chain[2].enabled);
        for bad in [
            json!({"track":track,"effect":"fm-synth","append":true}),
            json!({"track":track,"stock":"missing","append":true}),
            json!({"track":1,"effect":"eq","append":true}),
            json!({"track":track,"stock":"eq/telephone","effect":"eq","append":true}),
        ] {
            assert!(run(&mut session, "preset.try", bad).is_err());
            assert_eq!(session.devices_with_trial(id).unwrap(), final_chain);
        }
        assert_eq!(session.undo_steps(), steps);
        assert_eq!(suhina_project_file::to_json(session.project()), before);
        if keep {
            assert_eq!(run(&mut session, "preset.keep", json!({})).unwrap()["count"], 3);
            assert_eq!(session.project().channel_of_track(id).unwrap().devices, final_chain);
            assert_eq!(session.undo_steps(), (steps.0 + 1, steps.1 + 1));
            run(&mut session, "edit.undo", json!({})).unwrap();
            assert_eq!(session.project().channel_of_track(id).unwrap().devices, original);
            run(&mut session, "edit.redo", json!({})).unwrap();
            assert_eq!(session.project().channel_of_track(id).unwrap().devices, final_chain);
        } else {
            run(&mut session, "preset.endTry", json!({})).unwrap();
            assert_eq!(session.undo_steps(), steps);
            assert_eq!(suhina_project_file::to_json(session.project()), before);
        }
        assert!(session.tried_preset().is_none());
    }
}

#[test]
fn removing_an_effect_shortens_only_the_trial() {
    let (_dir, mut session, track) = library("preset-trial-remove");
    let steps = session.undo_steps();
    for effect in ["eq", "compressor", "eq"] {
        run(&mut session, "preset.try", json!({"track":track,"effect":effect,"append":true})).unwrap();
    }
    run(&mut session, "device.setCollapsed", json!({"track":track,"device":2,"collapsed":true})).unwrap();
    assert!(run(&mut session, "device.removeMany", json!({"track":track,"devices":[0,1]})).is_err());
    run(&mut session, "device.remove", json!({"track":track,"device":2})).unwrap();
    assert_eq!(session.tried_preset().unwrap().count, 2);
    assert!(session.project_with_trial().unwrap().collapsed_devices.is_empty());
    run(&mut session, "device.removeMany", json!({"track":track,"devices":[1,2]})).unwrap();
    assert!(session.tried_preset().is_none());
    assert_eq!(session.undo_steps(), steps);
}

#[test]
fn the_player_hears_the_whole_trial_and_discard_restores_the_original() {
    let (_dir, mut session, mut renderer, _) = playing("preset-trial-player");
    run(&mut session, "transport.play", json!({})).unwrap();
    let before = peak(&mut renderer);
    assert!(before > 0.01);
    for _ in 0..3 {
        let added = run(&mut session, "preset.try", json!({"track":1,"effect":"utility","append":true})).unwrap();
        run(&mut session, "device.setParam", json!({"track":1,"device":added["device"],"param":"gain","value":-20.0}))
            .unwrap();
        peak(&mut renderer);
    }
    assert!(peak(&mut renderer) < before * 0.005);
    run(&mut session, "preset.endTry", json!({})).unwrap();
    peak(&mut renderer);
    assert!(peak(&mut renderer) > 0.01);
}
