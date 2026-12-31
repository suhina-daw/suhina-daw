// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preset commands, source identity and relocation use the actual offline renderer.
#![allow(clippy::unwrap_used)] // deterministic test helpers

use super::temp_dir::TempDir;
use crate::support::sound_of;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use suhina_engine::{AudioPool, Renderer};
use suhina_model::*;
use suhina_session::{Player, Session};

fn session() -> Session {
    Session::new(Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Instrument")
        }],
        channels: vec![Channel::new(ChannelId(1), "Instrument")],
        ..Project::default()
    })
}

fn source(path: &Path) {
    let data: Vec<_> = (0..9600).map(|i| (i as f32 * 0.031).sin() * 0.2).collect();
    suhina_test_support::write_wav(path, 48000, 1, suhina_test_support::WavFormat::Int16, &data);
}

fn loaded(library: &Path, sample: Option<&Path>) -> Session {
    let mut session = session();
    session.set_library_base(library.to_path_buf());
    session.execute("device.add", &json!({"track":1,"id":"instrument"})).unwrap();
    if let Some(path) = sample {
        session.execute("device.loadSample", &json!({"track":1,"device":0,"path":path})).unwrap();
    }
    session
        .execute(
            "instrument.adoptModalProfile",
            &json!({"track":1,"device":0,"source":"Hybrid","profile":{
                "referenceKey":60,"referenceHz":263.1,"modes":[
                    {"ratio":1.0,"magnitude":0.7,"decaySeconds":1.2},
                    {"ratio":2.756,"magnitude":0.3,"decaySeconds":0.35}
                ]
            }}),
        )
        .unwrap();
    session
}

fn save(session: &mut Session, collect: bool) -> PathBuf {
    let before = session.project().clone();
    let result = session
        .execute("device.savePreset", &json!({"track":1,"device":0,"name":"Bell","collect":collect,"replace":true}))
        .unwrap();
    assert_eq!(sound_of(session.project()), sound_of(&before), "saving leaves the sound as it is");
    PathBuf::from(result["preset"].as_str().unwrap())
}

fn render(project: &Project, audio: &AudioPool) -> Vec<f32> {
    let mut renderer = Renderer::stopped(project, audio, 48000, suhina_session::devices()).unwrap();
    let mut controller = renderer.controller();
    let mut live = controller.take_live_input().unwrap();
    let mut session = Session::new(project.clone());
    session.set_audio(audio.clone());
    session.attach_player(Player::new(controller, None));
    session.execute("track.setArm", &json!({"track":1,"armed":true})).unwrap();
    live.send(suhina_engine::LiveEvent::NoteOn { key: 60, velocity: 0.8 });
    let mut output = vec![0.0; 8192];
    for block in output.chunks_mut(256) {
        renderer.process(block);
    }
    output
}

#[test]
fn collected_folder_moves_with_profile_sample_hybrid_and_undo_exact_render() {
    let root = TempDir::new("instrument-collected-preset");
    let original = root.join("original.wav");
    source(&original);
    let library = root.join("library");
    let mut author = loaded(&library, Some(&original));
    for mode in [0, 1, 2] {
        author.execute("device.setParam", &json!({"track":1,"device":0,"param":"source","value":mode})).unwrap();
        let expected = render(author.project(), author.audio());
        assert!(expected.iter().any(|v| v.abs() > 0.001));
        let preset = save(&mut author, true);
        let moved = root.join(format!("moved-{mode}"));
        std::fs::rename(preset.parent().unwrap(), &moved).unwrap();
        let preset = moved.join(preset.file_name().unwrap());
        let mut receiver = session();
        let before = receiver.project().clone();
        receiver.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
        let added = receiver.project().clone();
        let device = &added.channels[0].devices[0];
        assert!(device.sample_file().unwrap().contains(&format!("moved-{mode}")));
        assert!(device.instrument_source_identity().unwrap().is_some());
        assert_eq!(
            device.instrument_modal_profile(),
            author.project().channels[0].devices[0].instrument_modal_profile()
        );
        assert_eq!(render(&added, receiver.audio()), expected);
        receiver.execute("edit.undo", &json!({})).unwrap();
        // Undo keeps the id counter, so an id is never given out twice.
        assert_eq!(receiver.project(), &Project { next_id: receiver.project().next_id, ..before.clone() });
        receiver.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(receiver.project(), &added);
        let song = moved.join("song.suhina");
        suhina_project_file::write_file(&song, &added).unwrap();
        let reopened = suhina_project_file::read_file(&song).unwrap();
        let trusted = suhina_media::Trusted::default();
        // The collected source is below this project folder, never an absolute fallback.
        let decoded = suhina_media::decode_project_audio_found(&reopened, &moved, &trusted);
        assert!(decoded.warnings.is_empty(), "{:?}", decoded.warnings);
        assert_eq!(render(&reopened, &decoded.pool), expected);
        let mut new_track = Session::new(Project::default());
        new_track.execute("track.add", &json!({"preset":preset})).unwrap();
        assert_eq!(render(new_track.project(), new_track.audio()), expected);
    }
}

#[test]
fn referenced_source_and_missing_matching_relink_keep_identity() {
    let root = TempDir::new("instrument-reference-preset");
    let original = root.join("own.wav");
    source(&original);
    let mut author = loaded(&root, Some(&original));
    let preset = save(&mut author, false);
    let expected = render(author.project(), author.audio());
    let mut receiver = session();
    receiver.set_library_base(root.to_path_buf());
    receiver.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
    assert_eq!(render(receiver.project(), receiver.audio()), expected);
    let moved = root.join("renamed.wav");
    std::fs::rename(&original, &moved).unwrap();
    let mut missing = session();
    missing.set_library_base(root.to_path_buf());
    let result = missing.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
    assert!(result["file_missing"].is_string());
    let before = missing.project().clone();
    let wrong = root.join("wrong.wav");
    suhina_test_support::write_wav(&wrong, 48000, 1, suhina_test_support::WavFormat::Int16, &[0.1; 9600]);
    assert!(missing.execute("project.relinkFiles", &json!({"files":[original],"to":[wrong]})).is_err());
    assert_eq!(missing.project(), &before);
    missing.execute("project.relinkFiles", &json!({"files":[original],"to":[moved]})).unwrap();
    assert_eq!(render(missing.project(), missing.audio()), expected);
    missing.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(missing.project(), &before);
    missing.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(render(missing.project(), missing.audio()), expected);
}

#[test]
fn changed_sources_and_unknown_models_leave_previous_preset_and_project_whole() {
    let root = TempDir::new("instrument-preset-refusals");
    let source_path = root.join("own.wav");
    source(&source_path);
    let mut author = loaded(&root, Some(&source_path));
    let preset = save(&mut author, false);
    let saved = std::fs::read(&preset).unwrap();
    let before = author.project().clone();
    suhina_test_support::write_wav(&source_path, 48000, 1, suhina_test_support::WavFormat::Int16, &[0.1; 9600]);
    assert!(author.execute("device.savePreset", &json!({"track":1,"device":0,"name":"Bell","replace":true})).is_err());
    assert_eq!(author.project(), &before);
    assert_eq!(std::fs::read(&preset).unwrap(), saved);
    let mut receiver = session();
    receiver.set_library_base(root.to_path_buf());
    let empty = receiver.project().clone();
    assert!(receiver.execute("device.add", &json!({"track":1,"preset":preset})).is_err());
    assert_eq!(receiver.project(), &empty);
    let decoded = suhina_media::decode_project_audio_found(&before, &root, &suhina_media::Trusted::default());
    assert!(decoded.pool.files.is_empty());
    assert!(!decoded.warnings.is_empty());
    let mut value: Value = serde_json::from_slice(&saved).unwrap();
    value["params"]["model_revision"] = json!(99);
    std::fs::write(&preset, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(receiver.execute("track.add", &json!({"preset":preset})).is_err());
    assert_eq!(receiver.project(), &empty);
}

#[test]
fn profile_only_and_nested_insert_preserve_state_without_a_source() {
    let root = TempDir::new("instrument-profile-only-preset");
    let mut author = loaded(&root, None);
    let preset = save(&mut author, false);
    let expected = render(author.project(), author.audio());
    let mut receiver = session();
    receiver.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
    assert_eq!(render(receiver.project(), receiver.audio()), expected);
    receiver.execute("device.group", &json!({"track":1,"device":0})).unwrap();
    receiver.execute("device.remove", &json!({"track":1,"device":"0/0/0"})).unwrap();
    receiver.execute("device.add", &json!({"track":1,"position":"0/0/0","preset":preset})).unwrap();
    assert_eq!(render(receiver.project(), receiver.audio()), expected);
}

#[test]
fn outside_sources_require_collection_and_conflicting_assets_do_not_replace_a_saved_preset() {
    let root = TempDir::new("instrument-asset-conflict");
    let sample = root.join("outside.wav");
    source(&sample);
    let library = root.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let mut author = loaded(&library, Some(&sample));
    assert!(
        author
            .execute("device.savePreset", &json!({"track":1,"device":0,"name":"Bell","replace":true}))
            .unwrap_err()
            .to_string()
            .contains("outside the library")
    );
    let preset = save(&mut author, true);
    let encoded = std::fs::read(&preset).unwrap();
    let state = suhina_device_registry::preset(&encoded, 1).unwrap().instrument.unwrap();
    let target = preset.parent().unwrap().join(state.sample.unwrap().path);
    std::fs::write(&target, b"conflicting bytes").unwrap();
    assert!(
        author
            .execute("device.savePreset", &json!({"track":1,"device":0,"name":"Bell","collect":true,"replace":true}))
            .is_err()
    );
    assert_eq!(std::fs::read(&preset).unwrap(), encoded);
    assert_eq!(std::fs::read(target).unwrap(), b"conflicting bytes");
}

/// Saves the Instrument on track 1 as "Bell" with no source, reloads it in a clean session and
/// returns what was saved, the preset and the reload.
fn round_trip(author: &mut Session) -> (Project, PathBuf, Session) {
    let preset = save(author, false);
    let mut receiver = session();
    receiver.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
    (author.project().clone(), preset, receiver)
}

fn value(device: &Device, id: &str) -> Option<f64> {
    device.params.iter().find(|p| p.id == id).map(|p| p.value)
}

#[test]
fn a_new_instrument_and_a_bar_body_save_and_reload_at_revision_three() {
    let root = TempDir::new("instrument-default-body-preset");
    let mut author = session();
    author.set_library_base(root.to_path_buf());
    author.execute("device.add", &json!({"track":1,"id":"instrument"})).unwrap();
    for body in [0.0, 1.0] {
        author.execute("device.setParam", &json!({"track":1,"device":0,"param":"body","value":body})).unwrap();
        let expected = render(author.project(), author.audio());
        assert!(expected.iter().any(|v| v.abs() > 0.001), "body {body} sounds");
        let (saved, _, receiver) = round_trip(&mut author);
        let device = &receiver.project().channels[0].devices[0];
        assert_eq!(value(device, "model_revision"), Some(3.0));
        assert_eq!(value(device, "body"), Some(body));
        assert!(device.instrument_modal_profile().is_none());
        assert_eq!(value(device, "model_revision"), value(&saved.channels[0].devices[0], "model_revision"));
        assert_eq!(render(receiver.project(), receiver.audio()), expected);
    }
}

/// An Instrument playing a one-recording fitted model set (revision 4).
fn fitted(library: &Path) -> Session {
    use suhina_dsp::modal::model::{ModelMode, ModelRecording, ModelSet};
    let mut author = session();
    author.execute("device.add", &json!({"track":1,"id":"instrument"})).unwrap();
    let recording = ModelRecording {
        key: 60,
        source: 0,
        velocity: 0.8,
        level: 0.5,
        modes: vec![ModelMode::plain(1.0, 0.6, 1.2), ModelMode::plain(2.756, 0.3, 0.4)],
        attack_rate: 22050,
        attack: (0..2205).map(|i| (i as f32 * 0.01).sin() * 0.1).collect(),
        sustain: None,
        stereo: None,
        tail: None,
        glide: None,
    };
    let mut project = author.project().clone();
    let device = &mut project.channels[0].devices[0];
    device.set_instrument_modal_profile(&ModelSet::new(vec![recording]).unwrap().encode()).unwrap();
    for (id, value) in [("model_revision", 4.0), ("source", 0.0)] {
        match device.params.iter_mut().find(|p| p.id == id) {
            Some(param) => param.value = value,
            None => device.params.push(DeviceParam::new(id, value)),
        }
    }
    let mut author = Session::new(project);
    author.set_library_base(library.to_path_buf());
    author
}

#[test]
fn a_fitted_model_set_is_saved_beside_the_preset_and_moves_with_it() {
    let root = TempDir::new("instrument-fitted-model-preset");
    let library = root.join("library");
    let mut author = fitted(&library);
    let expected = render(author.project(), author.audio());
    assert!(expected.iter().any(|v| v.abs() > 0.001));
    let preset = save(&mut author, false);
    let state = suhina_device_registry::preset(&std::fs::read(&preset).unwrap(), 1).unwrap().instrument.unwrap();
    let model = state.model.unwrap();
    assert!(state.profile.is_none());
    assert!(model.path.starts_with("Bell.assets/") && model.path.ends_with("/fitted-model.bin"), "{}", model.path);
    let set = author.project().channels[0].devices[0].instrument_modal_profile().unwrap().to_vec();
    assert_eq!(std::fs::read(preset.parent().unwrap().join(&model.path)).unwrap(), set);
    // Saving again reuses the same asset.
    assert_eq!(save(&mut author, false), preset);

    let moved = root.join("moved");
    std::fs::rename(preset.parent().unwrap(), &moved).unwrap();
    let preset = moved.join(preset.file_name().unwrap());
    let mut receiver = session();
    let before = receiver.project().clone();
    receiver.execute("device.add", &json!({"track":1,"preset":preset})).unwrap();
    let device = &receiver.project().channels[0].devices[0];
    assert_eq!(device.instrument_modal_profile(), Some(set.as_slice()));
    assert_eq!(value(device, "model_revision"), Some(4.0));
    assert_eq!(render(receiver.project(), receiver.audio()), expected);
    receiver.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(receiver.project(), &Project { next_id: receiver.project().next_id, ..before.clone() });

    // A model file that changed, or is gone, refuses the preset and changes nothing.
    let file = moved.join(&model.path);
    let mut changed = set.clone();
    changed[16] ^= 1;
    std::fs::write(&file, &changed).unwrap();
    let mut refused = session();
    let empty = refused.project().clone();
    assert!(refused.execute("device.add", &json!({"track":1,"preset":preset})).is_err());
    std::fs::remove_file(&file).unwrap();
    assert!(refused.execute("track.add", &json!({"preset":preset})).is_err());
    assert_eq!(refused.project(), &empty);
}

/// A project whose Instrument came from a collected preset names the preset's source. Once the
/// preset has moved into the User folder, the project still opens with its sound (ADR 0036 ›
/// Amendment: the preset folders Suhina and User).
#[test]
fn a_project_finds_a_collected_source_after_its_preset_moved_to_user() {
    let root = TempDir::new("instrument-moved-preset");
    let original = root.join("original.wav");
    source(&original);
    let library = root.join("library");
    let saved = save(&mut loaded(&library, Some(&original)), true);
    // As it lay before the User folder.
    let user = saved.parent().unwrap().to_path_buf();
    let device = user.parent().unwrap().to_path_buf();
    let old = device.join(saved.file_name().unwrap());
    std::fs::rename(&saved, &old).unwrap();
    std::fs::rename(user.join("Bell.assets"), device.join("Bell.assets")).unwrap();
    let mut receiver = session();
    receiver.set_library_base(library.clone());
    receiver.execute("device.add", &json!({"track":1,"preset":old})).unwrap();
    let expected = render(receiver.project(), receiver.audio());
    let folder = root.join("song");
    std::fs::create_dir_all(&folder).unwrap();
    let song = folder.join("song.suhina");
    suhina_project_file::write_file(&song, receiver.project()).unwrap();

    suhina_session::move_old_presets(&library, &mut suhina_library::Library::new(None));
    assert!(saved.exists() && !old.exists() && !device.join("Bell.assets").exists());
    let reopened = suhina_project_file::read_file(&song).unwrap();
    let trusted = suhina_media::Trusted { local: true, ..Default::default() };
    let decoded = suhina_media::decode_project_audio_found(&reopened, &folder, &trusted);
    assert!(decoded.warnings.is_empty(), "{:?}", decoded.warnings);
    assert_eq!(render(&reopened, &decoded.pool), expected);
}

/// A second preset that names the first one's collected source by its place in the library finds it
/// after the first has moved into User, and still refuses another file there.
#[test]
fn a_preset_that_shares_a_moved_presets_source_still_plays() {
    let root = TempDir::new("instrument-shared-source");
    let original = root.join("original.wav");
    source(&original);
    let library = root.join("library");
    let device = library.join("Presets").join("instrument");
    let bell = save(&mut loaded(&library, Some(&original)), true);
    // As they lay before the User folder: Bell with its assets, and Echo naming them.
    let old_bell = device.join(bell.file_name().unwrap());
    std::fs::rename(&bell, &old_bell).unwrap();
    std::fs::rename(device.join("User").join("Bell.assets"), device.join("Bell.assets")).unwrap();
    let mut author = session();
    author.set_library_base(library.clone());
    author.execute("device.add", &json!({"track":1,"preset":old_bell})).unwrap();
    let expected = render(author.project(), author.audio());
    assert!(expected.iter().any(|v| v.abs() > 0.001));
    let echo = author.execute("device.savePreset", &json!({"track":1,"device":0,"name":"Echo"})).unwrap();
    let echo = PathBuf::from(echo["preset"].as_str().unwrap());
    assert!(std::fs::read_to_string(&echo).unwrap().contains("Presets/instrument/Bell.assets/"));

    suhina_session::move_old_presets(&library, &mut suhina_library::Library::new(None));
    assert!(!device.join("Bell.assets").exists());
    let add = |preset: &Path| {
        let mut receiver = session();
        receiver.set_library_base(library.clone());
        let added = receiver.execute("device.add", &json!({"track":1,"preset":preset}));
        (added, receiver)
    };
    for preset in [&bell, &echo] {
        let (added, receiver) = add(preset);
        assert!(added.unwrap()["file_missing"].is_null(), "{}", preset.display());
        assert_eq!(render(receiver.project(), receiver.audio()), expected, "{}", preset.display());
    }
    let assets = device.join("User").join("Bell.assets");
    let digest = std::fs::read_dir(&assets).unwrap().next().unwrap().unwrap().path();
    suhina_test_support::write_wav(
        &digest.join("original.wav"),
        48000,
        1,
        suhina_test_support::WavFormat::Int16,
        &[0.1; 9600],
    );
    assert!(add(&echo).0.is_err(), "a file with other bytes is not the source");
}
