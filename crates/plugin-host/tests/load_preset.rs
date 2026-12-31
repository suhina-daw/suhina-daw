// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `device.loadPreset` with a real plug-in host process: a `.vstpreset` file saved from the
//! plug-in becomes its state, and a file for another plug-in, a file that is no preset and a
//! device that is no plug-in are refused with the plug-in's state as it was
//! (`docs/spec/plugin-hosting.md` › Preset files).

#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use suhina_engine::{AudioPool, Renderer};
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_plugins::vstpreset;
use suhina_session::{Player, PluginEnv, Session};

/// The class id the catalog gives the host's VST3 test plug-in here.
const CLASS_ID: &str = "5375680000000000000000000000A001";
const OTHER_ID: &str = "5375680000000000000000000000B002";
/// The gain the VST3 test plug-in starts with; its state is that gain as four bytes.
const DEFAULT_GAIN: f32 = 0.5;
const PRESET_GAIN: f32 = 0.25;
const SR: u32 = 48_000;
const PATIENT: Duration = Duration::from_secs(20);

/// A catalog with the host's VST3 test plug-in (a gain) under [`CLASS_ID`].
fn env() -> Arc<PluginEnv> {
    env_with(CLASS_ID, "Test vst3")
}

/// [`env`] with the test plug-in under the class id `id`.
fn env_with(id: &str, name: &str) -> Arc<PluginEnv> {
    let path = PathBuf::from("test:vst3");
    let info = PluginInfo {
        path: path.clone(),
        id: id.into(),
        name: name.into(),
        vendor: "Suhina".into(),
        version: "1".into(),
        features: vec!["audio-effect".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    catalog.insert(path, vec![info]);
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

/// Plays frames while the session looks after its plug-ins, until `done` holds.
fn until(session: &mut Session, renderer: &mut Renderer, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + PATIENT;
    let mut block = vec![0.0f32; 256 * 2];
    loop {
        session.sync_plugins();
        renderer.process(&mut block);
        if done(session) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A file of this test's own in the temporary folder, holding `bytes`.
fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("suhina-load-preset-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The test plug-in's gain as it reports it now.
fn gain(session: &mut Session) -> f32 {
    let key = suhina_engine::plugin_devices(session.project()).first().map(|d| d.key).unwrap();
    let state = session.rack_mut().state_now(key).unwrap();
    f32::from_le_bytes(state.data.as_slice().try_into().unwrap())
}

#[test]
fn a_preset_file_becomes_the_running_plug_ins_state_and_other_files_are_refused() {
    let project = suhina_session::blank_project();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    let device = json!({ "track": 1, "device": 0 });
    let added = session.execute("device.addPlugin", &json!({ "track": 1, "plugin": "Test vst3" })).unwrap();
    assert_eq!(added["format"], "vst3");
    until(&mut session, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });
    assert_eq!(gain(&mut session), DEFAULT_GAIN);
    let load = |session: &mut Session, path: &PathBuf| -> Result<Value, String> {
        session
            .execute("device.loadPreset", &json!({ "track": 1, "device": 0, "path": path.display().to_string() }))
            .map_err(|e| e.message().to_string())
    };

    // A preset saved from another plug-in: refused by its class id, before the plug-in hears of it.
    let foreign = file("foreign.vstpreset", &vstpreset::write(OTHER_ID, &PRESET_GAIN.to_le_bytes(), None).unwrap());
    let refused = load(&mut session, &foreign).unwrap_err();
    assert!(refused.contains("another plug-in"), "{refused}");
    assert_eq!(gain(&mut session), DEFAULT_GAIN);

    // A file that is no preset, and one that does not exist.
    let text = file("notes.txt", b"not a preset at all");
    let refused = load(&mut session, &text).unwrap_err();
    assert!(refused.contains(".vstpreset"), "{refused}");
    assert!(load(&mut session, &std::env::temp_dir().join("suhina-load-preset-no-such-file.vstpreset")).is_err());
    assert_eq!(gain(&mut session), DEFAULT_GAIN);

    // Its own preset: the plug-in takes the state.
    let own = file("own.vstpreset", &vstpreset::write(CLASS_ID, &PRESET_GAIN.to_le_bytes(), None).unwrap());
    let loaded = load(&mut session, &own).unwrap();
    assert_eq!(loaded["read_as"], "vstpreset");
    assert_eq!(loaded["device"], 0);
    assert_eq!(gain(&mut session), PRESET_GAIN);

    // A device that is not a plug-in has no preset file to load.
    session.execute("device.add", &json!({ "track": 2, "id": "utility" })).unwrap();
    let builtin = session
        .execute("device.loadPreset", &json!({ "track": 2, "device": 0, "path": own.display().to_string() }))
        .unwrap_err();
    assert!(builtin.message().contains("not a plug-in"), "{}", builtin.message());

    for path in [foreign, text, own] {
        let _gone = std::fs::remove_file(path);
    }
}

/// A plug-in's preset file as the `preset` of `device.add` and `track.add` adds the plug-in it was
/// saved from, starting on the preset, in one undo step; a preset of a plug-in that is not
/// installed adds nothing.
#[test]
fn a_preset_file_adds_its_plug_in_starting_on_the_preset() {
    let project = suhina_session::blank_project();
    let tracks = project.tracks.len();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    let own = file("add-own.vstpreset", &vstpreset::write(CLASS_ID, &PRESET_GAIN.to_le_bytes(), None).unwrap());
    let foreign = file("add-foreign.vstpreset", &vstpreset::write(OTHER_ID, &PRESET_GAIN.to_le_bytes(), None).unwrap());
    let text = |path: &PathBuf| path.display().to_string();

    let refused = session.execute("device.add", &json!({ "track": 1, "preset": text(&foreign) })).unwrap_err();
    assert!(refused.message().contains("not installed"), "{}", refused.message());
    let refused = session.execute("track.add", &json!({ "preset": text(&foreign) })).unwrap_err();
    assert!(refused.message().contains("not installed"), "{}", refused.message());
    assert_eq!(session.project().tracks.len(), tracks, "and no track is left behind");

    let added = session.execute("device.add", &json!({ "track": 1, "preset": text(&own) })).unwrap();
    let preset_name = own.file_stem().unwrap().to_string_lossy();
    assert_eq!((&added["format"], &added["name"]), (&json!("vst3"), &json!(preset_name.as_ref())));
    let preset_device = &session.project().channels[0].devices[0];
    assert_eq!((preset_device.name.as_str(), preset_device.plugin_name()), (preset_name.as_ref(), "Test vst3"));
    assert_eq!(preset_device.preset_of(), Some("Test vst3"));
    let device = json!({ "track": 1, "device": 0 });
    until(&mut session, &mut renderer, "starting on the preset", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });
    assert_eq!(gain(&mut session), PRESET_GAIN, "it starts on the preset, not on its defaults");
    session.execute("edit.undo", &json!({})).unwrap();
    assert!(suhina_engine::plugin_devices(session.project()).is_empty(), "one undo step takes the device back");

    // On a track of its own: an effect's preset makes an audio track, named after the preset.
    let track = session.execute("track.add", &json!({ "preset": text(&own) })).unwrap();
    assert_eq!(track["kind"], "audio");
    assert!(track["name"].as_str().is_some_and(|name| name.contains("add-own")), "{track}");
    assert_eq!(session.project().tracks.len(), tracks + 1);
    assert_eq!(suhina_engine::plugin_devices(session.project()).len(), 1);

    for path in [own, foreign] {
        let _gone = std::fs::remove_file(path);
    }
}

/// A malformed file for the exact class is refused on every platform before
/// the command can add a device, start a host or insert a track.
#[test]
fn instrument_presets_resolve_to_state_before_changing_the_project() {
    let own = &suhina_plugins::preset_file::OWN[0];
    let mut session = Session::new(suhina_session::blank_project());
    session.rack_mut().set_env(env_with(own.vst3, own.plugin));
    let path = file("instrument.SerumPreset", b"broken");
    let tracks = session.project().tracks.len();
    let add = json!({ "track": 1, "preset": path.display().to_string() });
    let new_track = json!({ "preset": path.display().to_string() });
    for (command, args) in [("device.add", &add), ("track.add", &new_track)] {
        let err = session.execute(command, args).unwrap_err();
        assert!(err.message().contains("invalid Serum 2 preset"), "{}", err.message());
        assert_eq!(session.project().tracks.len(), tracks);
        assert!(suhina_engine::plugin_devices(session.project()).is_empty());
    }
    // A single raw block in a Zstandard frame, independent of the state writer.
    let header = br#"{"fileType":"SerumPreset","version":10,"productVersion":"2.1.4"}"#;
    let raw = b"\xa3\x67version\x0a\x6eproductVersion\x652.1.4\x6apresetName\x64Test";
    let mut bytes = b"XferJson\0".to_vec();
    bytes.extend_from_slice(&(header.len() as u64).to_le_bytes());
    bytes.extend_from_slice(header);
    bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&[0x28, 0xb5, 0x2f, 0xfd, 0x20, raw.len() as u8]);
    bytes.extend_from_slice(&(((raw.len() as u32) << 3) | 1).to_le_bytes()[..3]);
    bytes.extend_from_slice(raw);
    std::fs::write(&path, bytes).unwrap();
    let result = session.execute("track.add", &new_track).unwrap();
    assert_eq!(result["device"]["read_as"], "serumpreset");
    assert!(result["device"]["preset_loads"].is_null());
    let _gone = std::fs::remove_file(path);
}

/// An alternative opener matched only by name still gets the original file.
/// One 'device.add' adds the plug-in, opens its window as soon as
/// it runs and hands the file to it. The test plug-in's window takes no files, which is told. On
/// the systems where no file can be handed over the command says so and adds nothing.
#[test]
fn a_preset_only_the_plug_in_reads_opens_its_window_and_is_handed_to_it() {
    let project = suhina_session::blank_project();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    session.attach_player(Player::new(renderer.controller(), None));
    let own = &suhina_plugins::preset_file::OWN[0];
    let preset = file(&format!("lead.{}", own.extension), b"only the plug-in reads this");
    let add = json!({ "track": 1, "preset": preset.display().to_string() });

    if !suhina_plugins::preset_file::HANDS_FILES {
        session.rack_mut().set_env(env_with(CLASS_ID, own.plugin));
        let refused = session.execute("device.add", &add).unwrap_err();
        assert!(refused.message().contains("Windows only"), "{}", refused.message());
        assert!(suhina_engine::plugin_devices(session.project()).is_empty());
        let _gone = std::fs::remove_file(preset);
        return;
    }
    session.rack_mut().set_env(env());
    let refused = session.execute("device.add", &add).unwrap_err();
    assert!(refused.message().contains("not installed"), "{}", refused.message());

    session.rack_mut().set_env(env_with(CLASS_ID, own.plugin));
    let added = session.execute("device.add", &add).unwrap();
    assert_eq!(added["format"], "vst3");
    let mut told = Vec::new();
    let mut block = vec![0.0f32; 256 * 2];
    let deadline = Instant::now() + PATIENT;
    while !told.iter().any(|notice: &String| notice.contains("the preset was not loaded")) {
        assert!(Instant::now() < deadline, "the window is never offered the file: {told:?}");
        told.extend(session.sync_plugins());
        renderer.process(&mut block);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(told.iter().any(|notice| notice.contains("takes no dropped files")), "{told:?}");
    let shown = session.execute("device.plugin", &json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!((&shown["status"], &shown["editor_open"]), (&json!("running"), &json!(true)), "{shown}");
    let _gone = std::fs::remove_file(preset);
}
