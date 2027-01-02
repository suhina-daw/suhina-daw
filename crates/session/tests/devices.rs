// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::{Value, json};
use suhina_model::*;
use suhina_session::Session;

use crate::support::run;
use suhina_test_support::ProjectBuilder;

fn project() -> Project {
    suhina_test_support::with_ids(project_built())
}

fn project_built() -> Project {
    ProjectBuilder::new().midi_track(1, "Keys").build_without_ids()
}

#[test]
fn an_als_file_with_a_roar_opens_it_as_a_lion_device() {
    let dir = crate::temp_dir::TempDir::new("roar-lion");
    let file = dir.join("Roar.als");
    let xml = r#"<Ableton><LiveSet><Tracks>
      <AudioTrack Id="8"><Name><EffectiveName Value="Audio"/></Name><DeviceChain>
        <Mixer><Sends><TrackSendHolder Id="0"><Send><Manual Value="0"/></Send></TrackSendHolder></Sends>
          <Speaker><Manual Value="true"/></Speaker><Pan><Manual Value="0"/></Pan><Volume><Manual Value="1"/></Volume></Mixer>
        <DeviceChain><Devices>
          <Roar Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
            <Input_ToneAmount><Manual Value="0.5"/><AutomationTarget Id="9002"/></Input_ToneAmount>
            <Stage1_Shaper_Type><Manual Value="6"/></Stage1_Shaper_Type>
          </Roar>
        </Devices></DeviceChain>
      </DeviceChain></AudioTrack>
      <ReturnTrack Id="9"><Name><EffectiveName Value="A-Return"/></Name><DeviceChain>
        <Mixer><Sends/><Speaker><Manual Value="true"/></Speaker><Pan><Manual Value="0"/></Pan>
          <Volume><Manual Value="1"/></Volume></Mixer>
      </DeviceChain></ReturnTrack>
    </Tracks><MainTrack><DeviceChain><Mixer>
      <Speaker><Manual Value="true"/></Speaker><Pan><Manual Value="0"/></Pan><Volume><Manual Value="1"/></Volume>
      <Tempo><Manual Value="120"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature>
    </Mixer></DeviceChain></MainTrack></LiveSet></Ableton>"#;
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(xml.as_bytes()).unwrap();
    std::fs::write(&file, gz.finish().unwrap()).unwrap();
    let mut projects = suhina_session::Projects::new();
    let (session, warnings) = projects.open_path(&file, suhina_session::OpenOptions { audio: false }).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(session.project().validate(), Ok(()));
    let channel = session.project().channels.iter().find(|c| c.name == "Audio").unwrap();
    let device = &channel.devices[0];
    assert_eq!(device.kind, DeviceKind::Builtin("lion".into()));
    assert_eq!(device.name, "Lion");
    assert_eq!(device.params.iter().find(|p| p.id == "toneAmount").map(|p| p.value), Some(0.5));
    assert_eq!(device.params.iter().find(|p| p.id == "stage1ShaperType").map(|p| p.value), Some(6.0));
}

#[test]
fn lists_the_built_in_devices_and_their_parameters() {
    let mut session = Session::new(project());
    let list = run(&mut session, "device.list", json!({})).unwrap();
    let fm = list.as_array().unwrap().iter().find(|d| d["id"] == "fm-synth").unwrap();
    assert_eq!(fm["role"], "instrument");
    let algorithm = fm["params"].as_array().unwrap().iter().find(|p| p["id"] == "algorithm").unwrap();
    assert_eq!(
        (algorithm["kind"].as_str(), algorithm["min"].as_f64(), algorithm["max"].as_f64()),
        (Some("integer"), Some(1.0), Some(43.0))
    );
    let utility = list.as_array().unwrap().iter().find(|d| d["id"] == "utility").unwrap();
    assert_eq!(utility["role"], "effect");
    let gain = utility["params"].as_array().unwrap().iter().find(|p| p["id"] == "gain").unwrap();
    assert_eq!(gain["unit"], "dB");
}

#[test]
fn devices_are_added_set_switched_and_removed_with_undo() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "overdrive" })).unwrap();
    // An instrument always goes first.
    let added = run(&mut session, "device.add", json!({ "track": "Keys", "id": "fm-synth" })).unwrap();
    assert_eq!(added["device"], 0);
    let set =
        run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "algorithm", "value": 400 }))
            .unwrap();
    assert_eq!(set["value"], 43.0, "limited to the range");
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "algorithm", "value": 5.4 }))
        .unwrap();
    run(&mut session, "device.setEnabled", json!({ "track": 1, "device": 2, "enabled": false })).unwrap();

    let devices = run(&mut session, "track.devices", json!({ "track": "Keys" })).unwrap();
    let names: Vec<&str> = devices.as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["FM Synth", "Utility", "Overdrive"]);
    let algorithm = devices[0]["params"].as_array().unwrap().iter().find(|p| p["id"] == "algorithm").unwrap();
    assert_eq!(algorithm["value"], 5.0);
    assert_eq!(devices[2]["enabled"], false);
    let stored = &session.project().channels[0].devices[0].params;
    assert!(stored.contains(&DeviceParam::new("algorithm", 5.0)));
    assert!(stored.contains(&DeviceParam::new("op1.envMode", 1.0)), "a new FM Synth starts with envelopes in time");
    run(&mut session, "device.remove", json!({ "track": 1, "device": 1 })).unwrap();
    assert_eq!(session.project().channels[0].devices.len(), 2);
    for _ in 0..7 {
        run(&mut session, "edit.undo", json!({})).unwrap();
    }
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..project() });
}

/// The page a device's panel shows is kept with the project and is no undo step: undo and redo
/// step past it, leaving it as it is, and a page out of range is refused.
#[test]
fn a_panels_page_is_kept_with_the_project_outside_the_undo_history() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "instrument" })).unwrap();
    let device = session.project().channels[0].devices[0].id;
    let shown = run(&mut session, "device.showPage", json!({ "track": "Keys", "device": 0, "page": 2 })).unwrap();
    assert_eq!(shown["changed"], true);
    assert_eq!(session.project().panel_page(device), 2);
    // No undo step: the next undo takes the device away, not the page.
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "gain", "value": -3.0 })).unwrap();
    run(&mut session, "device.showPage", json!({ "track": "Keys", "device": 0, "page": 3 })).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().panel_page(device), 3, "undoing the gain keeps the page");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project().panel_page(device), 3, "so does redoing it");
    run(&mut session, "device.showPage", json!({ "track": "Keys", "device": 0, "page": 0 })).unwrap();
    assert!(session.project().panel_pages.is_empty(), "the first page is kept by keeping nothing");
    assert!(run(&mut session, "device.showPage", json!({ "track": "Keys", "device": 0, "page": 16 })).is_err());
    assert!(run(&mut session, "device.showPage", json!({ "track": "Keys", "device": 4, "page": 1 })).is_err());
}

/// A duplicate parameter id in a project file: the panel shows the last value, the same one the
/// engine runs and the preset saves (the last wins).
#[test]
fn a_duplicate_parameter_id_shows_the_last_value() {
    let mut device = Device::new("Utility", DeviceKind::Builtin("utility".into()));
    device.params.push(DeviceParam::new("gain", 3.0));
    device.params.push(DeviceParam::new("gain", 6.0));
    let mut project = ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(device);
    let mut session = Session::new(suhina_test_support::with_ids(project));
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    let gain = listed[0]["params"].as_array().unwrap().iter().find(|p| p["id"] == "gain").unwrap();
    assert_eq!(gain["value"], 6.0, "the panel shows the last value, the engine's and the preset's");
}

#[test]
fn continuous_parameter_updates_share_one_undo_step() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    for value in [1.0, 2.0, 3.0] {
        run(
            &mut session,
            "device.setParam",
            json!({ "track": 1, "device": 0, "param": "gain", "value": value, "gesture": "knob" }),
        )
        .unwrap();
    }
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "gain", "value": 3.0 })).unwrap();

    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(session.project().channels[0].devices[0].params.is_empty());
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(session.project().channels[0].devices.is_empty());
}

fn stored(session: &Session, id: &str) -> Option<f64> {
    session.project().channels[0].devices[0].params.iter().find(|p| p.id == id).map(|p| p.value)
}

#[test]
fn several_parameters_are_set_in_one_call_and_one_undo_step() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "eq" })).unwrap();
    let set = run(
        &mut session,
        "device.setParams",
        json!({ "track": 1, "device": 0, "ids": ["a1Gain", "a1Frequency", "a2Gain"], "values": [99.0, 440.0, -3.0] }),
    )
    .unwrap();
    assert_eq!(set["params"].as_array().map(Vec::len), Some(3), "each value's result: {set}");
    assert!(stored(&session, "a1Gain").is_some_and(|v| v < 99.0), "limited to the range, as device.setParam does");
    assert_eq!(stored(&session, "a1Frequency"), Some(440.0));
    assert_eq!(stored(&session, "a2Gain"), Some(-3.0));
    // A drag's calls share one step with the setParam calls of the same gesture.
    for (gain, mode) in [(1.0, 1.0), (2.0, 2.0)] {
        run(
            &mut session,
            "device.setParams",
            json!({ "track": 1, "device": 0, "ids": ["a3Gain", "a3Mode"], "values": [gain, mode], "gesture": "drag" }),
        )
        .unwrap();
    }
    run(
        &mut session,
        "device.setParam",
        json!({ "track": 1, "device": 0, "param": "a3Q", "value": 2.0, "gesture": "drag" }),
    )
    .unwrap();
    assert_eq!((stored(&session, "a3Gain"), stored(&session, "a3Mode")), (Some(2.0), Some(2.0)));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_ne!(stored(&session, "a3Gain"), Some(2.0), "the drag is one step");
    assert_ne!(stored(&session, "a3Q"), Some(2.0));
    assert_eq!(stored(&session, "a2Gain"), Some(-3.0), "the first call is a step of its own");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_ne!(stored(&session, "a2Gain"), Some(-3.0), "the first call's three values go together");
    assert_ne!(stored(&session, "a1Frequency"), Some(440.0));
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!((stored(&session, "a1Frequency"), stored(&session, "a2Gain")), (Some(440.0), Some(-3.0)));
}

#[test]
fn set_params_refuses_malformed_lists_and_changes_nothing() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "eq" })).unwrap();
    let before = session.project().clone();
    let call = |ids: Value, values: Value| json!({ "track": 1, "device": 0, "ids": ids, "values": values });
    for (ids, values) in [
        (json!([]), json!([])),
        (json!(["a1Gain", "a2Gain"]), json!([1.0])),
        (json!("a1Gain"), json!([1.0])),
        (json!(["a1Gain"]), json!(["loud"])),
        (json!([1]), json!([1.0])),
        (json!(vec!["a1Gain"; 513]), json!(vec![1.0; 513])),
    ] {
        assert!(run(&mut session, "device.setParams", call(ids.clone(), values)).is_err(), "{ids} is refused");
    }
    // An unknown id among good ones: none of the values is kept.
    let unknown = run(&mut session, "device.setParams", call(json!(["a1Gain", "nothing"]), json!([3.0, 1.0])));
    assert!(unknown.unwrap_err().contains("nothing"));
    assert_eq!(session.project(), &before);
    assert!(
        run(&mut session, "device.setParams", json!({ "track": 1, "device": 5, "ids": ["a1Gain"], "values": [1.0] }))
            .is_err()
    );
    assert!(run(&mut session, "device.setParams", json!({ "track": 1, "device": 0, "values": [1.0] })).is_err());
}

/// A drag's later calls take the light path (only the device's values kept and compared): the
/// drag is still one undo step back to where it began, a value that does not move is no change,
/// and a call that fails changes nothing.
#[test]
fn a_drags_later_value_calls_are_one_step_and_change_only_what_moved() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "gain", "value": -2.0 })).unwrap();
    let before = session.project().clone();
    let path = std::env::temp_dir().join(format!("suhina-light-values-{}.suhina", std::process::id()));
    let set = |session: &mut Session, value: f64| {
        run(
            session,
            "device.setParam",
            json!({ "track": 1, "device": 0, "param": "gain", "value": value, "gesture": "drag" }),
        )
    };
    set(&mut session, 1.0).unwrap();
    set(&mut session, 2.0).unwrap();
    run(&mut session, "project.save", json!({ "path": path })).unwrap();
    set(&mut session, 2.0).unwrap();
    assert!(!session.has_unsaved_changes(), "a value that does not move changes nothing");
    let refused = run(
        &mut session,
        "device.setParam",
        json!({ "track": 1, "device": 0, "param": "nothing", "value": 1.0, "gesture": "drag" }),
    );
    assert!(refused.is_err());
    assert_eq!(session.project().channels[0].devices[0].params[0].value, 2.0, "a refused call changes nothing");
    set(&mut session, 3.0).unwrap();
    assert!(session.has_unsaved_changes());
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before, "the whole drag is one step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project().channels[0].devices[0].params[0].value, 3.0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn saving_during_a_parameter_gesture_keeps_later_updates_dirty() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let path = std::env::temp_dir().join(format!("suhina-param-gesture-{}.suhina", std::process::id()));
    for value in [1.0, 2.0, 3.0] {
        run(
            &mut session,
            "device.setParam",
            json!({ "track": 1, "device": 0, "param": "gain", "value": value, "gesture": "knob" }),
        )
        .unwrap();
        assert!(session.has_unsaved_changes());
        if value < 3.0 {
            run(&mut session, "project.save", json!({ "path": path })).unwrap();
            assert!(!session.has_unsaved_changes());
        }
    }
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "gain", "value": 3.0 })).unwrap();
    assert!(session.has_unsaved_changes());
    let (saved, _) = Session::open(&path).unwrap();
    assert_eq!(saved.project().channels[0].devices[0].params[0].value, 2.0);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(session.project().channels[0].devices[0].params.is_empty());
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project().channels[0].devices[0].params[0].value, 3.0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn bad_device_edits_are_refused_and_change_nothing() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap();
    let before = session.project().clone();
    for (id, params) in [
        ("device.add", json!({ "track": 1, "id": "no-such-device" })),
        ("device.add", json!({ "track": 1, "id": "utility", "position": 0 })),
        ("device.add", json!({ "track": 1, "id": "utility", "position": 5 })),
        ("device.add", json!({ "track": 9, "id": "utility" })),
        ("device.remove", json!({ "track": 1, "device": 3 })),
        ("device.setParam", json!({ "track": 1, "device": 0, "param": "nothing", "value": 1 })),
        ("device.setParam", json!({ "track": 1, "device": 0, "param": "feedback", "value": "a lot" })),
        ("device.setParam", json!({ "track": 1, "device": 1, "param": "feedback", "value": 1 })),
        ("device.setEnabled", json!({ "track": 1, "device": 0, "enabled": "yes" })),
    ] {
        assert!(run(&mut session, id, params.clone()).is_err(), "{id} {params}");
        assert_eq!(session.project(), &before);
    }
    // One undo step for the one good edit.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(run(&mut session, "edit.undo", json!({})).is_err());
}

#[test]
fn sd_effects_load_into_tracks_and_expose_their_parameters() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("org.example.sd-gain", "SDK Gain", suhina_device_sdk::DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Output", (0.0, 2.0), 1.0));
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("input"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("output"),
    ];
    graph.nodes[1].visible = false;
    graph.connections =
        vec![suhina_device_sdk::Connection::new("input", "gain"), suhina_device_sdk::Connection::new("gain", "output")];
    let path = std::env::temp_dir().join(format!("suhina-test-{}-gain.sd", std::process::id()));
    std::fs::write(&path, graph.to_sd().unwrap_or_default()).unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    let added = run(&mut session, "device.addSd", json!({ "track": 1, "path": path })).unwrap();
    assert_eq!(added["name"], "SDK Gain");
    assert_eq!(session.project().channels[0].devices[0].kind, DeviceKind::Sd);
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert_eq!(listed[0]["params"][0]["name"], "Output");
    assert_eq!(listed[0]["nodes"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        run(
            &mut session,
            "device.setParam",
            json!({
                "track": 1, "device": 0, "param": "gain", "value": 0.25
            })
        )
        .unwrap()["value"],
        0.25
    );
    assert_eq!(session.project().channels[0].devices[0].params[0].value, 0.25);
    let created = run(&mut session, "track.add", json!({ "sd": path.display().to_string() })).unwrap();
    assert_eq!(created["kind"], "audio");
    assert_eq!(created["device"]["kind"], "sd");
    let _ = std::fs::remove_file(path);
}

#[test]
fn sd_device_updates_migrate_values_atomically_and_undo_to_the_embedded_revision() {
    use suhina_device_sdk::{
        Connection, DeviceGraph, DeviceMigration, DeviceRole, Node, Parameter, ParameterIdMigration,
    };

    let mut old = DeviceGraph::new("org.example.versioned", "Old Gain", DeviceRole::Effect);
    old.parameters.push(Parameter::new("gain", "Gain", (0.0, 2.0), 1.0));
    old.nodes = vec![Node::audio_input("in"), Node::gain("gain", "gain"), Node::audio_output("out")];
    old.connections = vec![Connection::new("in", "gain"), Connection::new("gain", "out")];

    let mut newer = DeviceGraph::new("org.example.versioned", "New Gain", DeviceRole::Effect);
    newer.device_version = 2;
    newer.migrations.push(DeviceMigration {
        from_version: 1,
        parameter_ids: vec![ParameterIdMigration { from: "gain".into(), to: "level".into() }],
    });
    newer.parameters.push(Parameter::new("level", "Level", (0.0, 4.0), 0.5));
    newer.nodes = vec![Node::audio_input("in"), Node::gain("gain", "level"), Node::audio_output("out")];
    newer.connections = vec![Connection::new("in", "gain"), Connection::new("gain", "out")];

    let old_path = std::env::temp_dir().join(format!("suhina-test-{}-old.sd", std::process::id()));
    let new_path = std::env::temp_dir().join(format!("suhina-test-{}-new.sd", std::process::id()));
    std::fs::write(&old_path, old.to_sd().expect("old device serializes")).expect("write old device");
    std::fs::write(&new_path, newer.to_sd().expect("new device serializes")).expect("write new device");

    let mut session = Session::new(project());
    run(&mut session, "device.addSd", json!({"track":1,"path":old_path})).unwrap();
    run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":"gain","value":1.75})).unwrap();
    let result = run(&mut session, "device.updateSd", json!({"track":1,"device":0,"path":new_path})).unwrap();
    assert_eq!(result["from_version"], 1);
    assert_eq!(result["to_version"], 2);
    let device = &session.project().channels[0].devices[0];
    assert_eq!(device.name, "New Gain");
    assert_eq!(device.params, vec![DeviceParam::new("level", 1.75)]);
    let state = String::from_utf8(device.state.clone().expect("updated graph is embedded").to_vec()).unwrap();
    assert_eq!(DeviceGraph::from_sd(&state).unwrap().device_version, 2);

    run(&mut session, "edit.undo", json!({})).unwrap();
    let device = &session.project().channels[0].devices[0];
    assert_eq!(device.name, "Old Gain");
    assert_eq!(device.params, vec![DeviceParam::new("gain", 1.75)]);
    let _ = std::fs::remove_file(old_path);
    let _ = std::fs::remove_file(new_path);
}

#[test]
fn sd_midi_effects_and_instruments_insert_on_midi_tracks_in_chain_order() {
    let mut midi_effect =
        suhina_device_sdk::DeviceGraph::new("test.transpose", "Transpose", suhina_device_sdk::DeviceRole::MidiEffect);
    midi_effect.nodes = vec![
        suhina_device_sdk::Node::new("in", suhina_device_sdk::NodeKind::MidiInput),
        suhina_device_sdk::Node::new("transpose", suhina_device_sdk::NodeKind::MidiTranspose { semitones: 12 }),
        suhina_device_sdk::Node::new("out", suhina_device_sdk::NodeKind::MidiOutput),
    ];
    midi_effect.connections = vec![
        suhina_device_sdk::Connection::new("in", "transpose"),
        suhina_device_sdk::Connection::new("transpose", "out"),
    ];
    let midi_path = std::env::temp_dir().join(format!("suhina-test-{}-midi.sd", std::process::id()));
    std::fs::write(&midi_path, midi_effect.to_sd().expect("valid MIDI effect")).expect("write test file");
    let mut session = Session::new(project());
    assert_eq!(run(&mut session, "device.addSd", json!({ "track": 1, "path": midi_path })).unwrap()["device"], 0);
    assert_eq!(run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap()["device"], 1);
    assert_eq!(run(&mut session, "track.devices", json!({ "track": 1 })).unwrap()[0]["role"], "midi_effect");
    assert_eq!(
        session.project().channels[0].devices[0]
            .state
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).contains("midi_effect")),
        Some(true)
    );

    let mut instrument =
        suhina_device_sdk::DeviceGraph::new("test.instrument", "Instrument", suhina_device_sdk::DeviceRole::Instrument);
    instrument.nodes = vec![
        suhina_device_sdk::Node::new("gate", suhina_device_sdk::NodeKind::MidiGate),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    instrument.connections = vec![suhina_device_sdk::Connection::new("gate", "out")];
    let instrument_path = std::env::temp_dir().join(format!("suhina-test-{}-instrument.sd", std::process::id()));
    std::fs::write(&instrument_path, instrument.to_sd().expect("valid instrument")).expect("write test file");
    let mut blank = project();
    blank.channels[0].devices.clear();
    let mut session = Session::new(blank);
    assert_eq!(run(&mut session, "device.addSd", json!({ "track": 1, "path": instrument_path })).unwrap()["device"], 0);
    assert_eq!(run(&mut session, "track.devices", json!({ "track": 1 })).unwrap()[0]["role"], "instrument");
    assert_eq!(
        session.project().channels[0].devices[0]
            .state
            .as_ref()
            .map(|s| String::from_utf8_lossy(s).contains("instrument")),
        Some(true)
    );
    let _ = std::fs::remove_file(midi_path);
    let _ = std::fs::remove_file(instrument_path);
}

/// The pitch effect is listed as a MIDI effect, goes before the instrument and the audio
/// effects, keeps its values in range and goes only on MIDI tracks.
#[test]
fn the_pitch_midi_effect_goes_before_the_instrument_on_midi_tracks() {
    let mut session = Session::new(project());
    let list = run(&mut session, "device.list", json!({})).unwrap();
    let pitch = list.as_array().unwrap().iter().find(|d| d["id"] == "pitch").unwrap();
    assert_eq!(pitch["role"], "midi_effect");
    let unit = |id: &str| pitch["params"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["unit"].clone();
    assert_eq!(
        (unit("pitch"), unit("pitchDegrees"), unit("lowest")),
        (json!("semitones"), json!("scale degrees"), json!("key"))
    );

    assert_eq!(run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap()["device"], 0);
    // A MIDI effect goes before the audio effects, the instrument after the MIDI effects.
    assert_eq!(run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap()["device"], 0);
    assert_eq!(run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap()["device"], 1);
    assert_eq!(run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap()["device"], 1);
    let devices = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    let order: Vec<(&str, &str)> =
        devices.as_array().unwrap().iter().map(|d| (d["id"].as_str().unwrap(), d["role"].as_str().unwrap())).collect();
    assert_eq!(
        order,
        [("pitch", "midi_effect"), ("pitch", "midi_effect"), ("fm-synth", "instrument"), ("utility", "effect")]
    );
    let error = run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": 3 })).unwrap_err();
    assert!(error.contains("before the instrument"), "{error}");
    let set = run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "pitch", "value": 200 }))
        .unwrap();
    assert_eq!(set["value"], 128.0, "limited to the range");

    // Not on an audio track; a new track for it is a MIDI track.
    run(&mut session, "track.add", json!({ "kind": "audio", "name": "Drums" })).unwrap();
    let error = run(&mut session, "device.add", json!({ "track": "Drums", "id": "pitch" })).unwrap_err();
    assert!(error.contains("MIDI track"), "{error}");
    let error = run(&mut session, "track.add", json!({ "kind": "audio", "device": "pitch" })).unwrap_err();
    assert!(error.contains("MIDI track"), "{error}");
    let added = run(&mut session, "track.add", json!({ "device": "pitch" })).unwrap();
    let track = session.project().tracks.iter().find(|t| t.name == "Pitch").unwrap();
    assert!(track.content.notes, "{added}");
}

/// No audio effect, from any of the three add commands, and no `.sd` instrument goes before the
/// MIDI effects, with or without an instrument, and no audio effect before the instrument.
#[test]
fn nothing_goes_before_the_midi_effects_but_a_midi_effect() {
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node};
    let mut effect = DeviceGraph::new("test.pass", "Pass", DeviceRole::Effect);
    effect.nodes = vec![Node::audio_input("in"), Node::audio_output("out")];
    effect.connections = vec![Connection::new("in", "out")];
    let effect_path = std::env::temp_dir().join(format!("suhina-test-{}-order-effect.sd", std::process::id()));
    std::fs::write(&effect_path, effect.to_sd().expect("valid effect")).expect("write test file");
    let mut instrument = DeviceGraph::new("test.order-instrument", "Instrument", DeviceRole::Instrument);
    instrument.nodes = vec![Node::new("gate", suhina_device_sdk::NodeKind::MidiGate), Node::audio_output("out")];
    instrument.connections = vec![Connection::new("gate", "out")];
    let instrument_path = std::env::temp_dir().join(format!("suhina-test-{}-order-instrument.sd", std::process::id()));
    std::fs::write(&instrument_path, instrument.to_sd().expect("valid instrument")).expect("write test file");

    let mut session = Session::new(project());
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap();
    let before = session.project().clone();
    // Without an instrument, an effect still goes after the MIDI effects.
    for (id, params) in [
        ("device.add", json!({ "track": 1, "id": "utility", "position": 0 })),
        ("device.addSd", json!({ "track": 1, "path": effect_path, "position": 0 })),
        ("device.addPlugin", json!({ "track": 1, "plugin": "Verb", "position": 0 })),
        // An instrument goes right after them, not before.
        ("device.addSd", json!({ "track": 1, "path": instrument_path, "position": 0 })),
    ] {
        let error = run(&mut session, id, params.clone()).unwrap_err();
        assert!(error.contains("after the track's"), "{id} {params}: {error}");
        assert_eq!(session.project(), &before);
    }
    assert_eq!(
        run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": 1 })).unwrap()["device"],
        1
    );
    assert_eq!(
        run(&mut session, "device.addSd", json!({ "track": 1, "path": instrument_path, "position": 1 })).unwrap()["device"],
        1
    );
    // With the instrument there, effects go after it too.
    for (id, params) in [
        ("device.add", json!({ "track": 1, "id": "utility", "position": 1 })),
        ("device.addSd", json!({ "track": 1, "path": effect_path, "position": 1 })),
        ("device.addPlugin", json!({ "track": 1, "plugin": "Verb", "position": 1 })),
    ] {
        let error = run(&mut session, id, params.clone()).unwrap_err();
        assert!(error.contains("position 2 to 3"), "{id} {params}: {error}");
    }
    assert_eq!(
        run(&mut session, "device.addSd", json!({ "track": 1, "path": effect_path, "position": 2 })).unwrap()["device"],
        2
    );
    assert_eq!(
        run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Verb", "position": 2 })).unwrap()["device"],
        2
    );
    let _ = std::fs::remove_file(effect_path);
    let _ = std::fs::remove_file(instrument_path);
}

/// A built-in or `.sd` MIDI effect goes among the MIDI effects at the start of the chain, never
/// after an audio effect, also on a track with no instrument.
#[test]
fn a_midi_effect_never_goes_after_an_audio_effect() {
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, NodeKind};
    let mut transpose = DeviceGraph::new("test.order-transpose", "Transpose", DeviceRole::MidiEffect);
    transpose.nodes = vec![
        Node::new("in", NodeKind::MidiInput),
        Node::new("transpose", NodeKind::MidiTranspose { semitones: 12 }),
        Node::new("out", NodeKind::MidiOutput),
    ];
    transpose.connections = vec![Connection::new("in", "transpose"), Connection::new("transpose", "out")];
    let path = std::env::temp_dir().join(format!("suhina-test-{}-order-transpose.sd", std::process::id()));
    std::fs::write(&path, transpose.to_sd().expect("valid MIDI effect")).expect("write test file");

    // Pitch then Utility, and no instrument.
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let before = session.project().clone();
    for (id, params) in [
        ("device.addSd", json!({ "track": 1, "path": path, "position": 2 })),
        ("device.add", json!({ "track": 1, "id": "pitch", "position": 2 })),
    ] {
        let error = run(&mut session, id, params.clone()).unwrap_err();
        assert!(error.contains("position 0 to 1"), "{id} {params}: {error}");
        assert_eq!(session.project(), &before);
    }
    // Without a position it goes after the MIDI effects, before the audio effect.
    assert_eq!(run(&mut session, "device.addSd", json!({ "track": 1, "path": path })).unwrap()["device"], 1);
    assert_eq!(
        run(&mut session, "device.addSd", json!({ "track": 1, "path": path, "position": 0 })).unwrap()["device"],
        0
    );
    let roles: Vec<Value> = run(&mut session, "track.devices", json!({ "track": 1 }))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["role"].clone())
        .collect();
    assert_eq!(roles, [json!("midi_effect"), json!("midi_effect"), json!("midi_effect"), json!("effect")]);
    let _ = std::fs::remove_file(path);
}

/// A catalog with one installed effect and one instrument, as a scan would have found them.
fn plugin_env() -> std::sync::Arc<suhina_session::PluginEnv> {
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let mut catalog = Catalog::new();
    let plugin = |file: &str, id: &str, name: &str, features: &[&str]| PluginInfo {
        path: std::path::PathBuf::from(file),
        id: id.into(),
        name: name.into(),
        vendor: "Vendor".into(),
        version: "1.0".into(),
        features: features.iter().map(|f| f.to_string()).collect(),
        replaces: Vec::new(),
        ara: false,
    };
    let verb = plugin("Verb.vst3", "ABCDEF0123456789ABCDEF0123456789", "Verb", &["Fx|Reverb"]);
    let synth = plugin("Synth.clap", "com.vendor.synth", "Synth", &["instrument", "synthesizer"]);
    catalog.insert(verb.path.clone(), vec![verb]);
    catalog.insert(synth.path.clone(), vec![synth]);
    let tune = PluginInfo {
        ara: true,
        ..plugin("Tune.vst3", "00112233445566778899AABBCCDDEEFF", "Tune", &["Fx|Pitch Shift"])
    };
    catalog.insert(tune.path.clone(), vec![tune]);
    std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into()))
}

/// A new track with a plug-in is named after it, however the plug-in is named: its id, its name
/// or its spec, as the browser and the quick-add palette give it.
#[test]
fn a_track_added_with_a_plug_in_takes_its_name_by_any_of_its_names() {
    let env = plugin_env();
    let spec = env.catalog.plugins().find(|p| p.name == "Synth").map(|p| p.spec()).unwrap();
    for device in ["com.vendor.synth", "Synth", spec.as_str()] {
        let mut session = Session::new(project());
        session.rack_mut().set_env(plugin_env());
        let added = run(&mut session, "track.add", json!({ "device": device })).unwrap();
        assert_eq!((added["name"].clone(), added["kind"].clone()), (json!("Synth"), json!("midi")), "{device}");
    }
}

#[test]
fn effect_plugins_go_in_a_drum_kit_return_and_instrument_plugins_do_not() {
    let mut session = Session::new(project());
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0, "name": "Hall" })).unwrap();
    let added =
        run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Verb", "position": "0/128/0" })).unwrap();
    assert_eq!(added["device"], "0/128/0");
    assert_eq!(added["instrument"], false);
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert_eq!(listed[0]["returns"][0]["devices"][0]["name"], "Verb");
    assert_eq!(listed[0]["returns"][0]["devices"][0]["path"], "0/128/0");
    let after = session.project().clone();
    assert!(
        run(
            &mut session,
            "device.addPlugin",
            json!({ "track": 1, "plugin": "com.vendor.synth", "position": "0/128/1" })
        )
        .is_err(),
        "an instrument plug-in stays out of a return"
    );
    assert_eq!(session.project(), &after);
    run(&mut session, "edit.undo", json!({})).unwrap();
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert!(listed[0]["returns"][0]["devices"].as_array().unwrap().is_empty());
}

#[test]
fn installed_plug_ins_are_added_from_the_catalog() {
    let mut session = Session::new(project());
    // Without a catalog there is nothing to add from.
    let error = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Verb" })).unwrap_err();
    assert!(error.contains("catalog"), "{error}");
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let verb = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "verb" })).unwrap();
    assert_eq!(
        (verb["device"].clone(), verb["format"].clone(), verb["instrument"].clone()),
        (json!(1), json!("vst3"), json!(false))
    );
    // An instrument goes first, and only first.
    let synth = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "com.vendor.synth" })).unwrap();
    assert_eq!(synth["device"], 0);
    assert!(run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Synth", "position": 2 })).is_err());
    assert!(run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Nothing" })).is_err());
    let devices = &session.project().channels[0].devices;
    assert_eq!(devices[0].kind, DeviceKind::Clap { id: "com.vendor.synth".into() });
    assert_eq!(devices[2].kind, DeviceKind::Vst3 { id: "ABCDEF0123456789ABCDEF0123456789".into() });
    // One undo step each.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().channels[0].devices.len(), 2);
}

#[test]
fn a_clip_opens_in_the_installed_plug_in_that_edits_clips() {
    let mut session = Session::new(project());
    assert_eq!(session.ara_plugin(), None, "no catalog");
    session.rack_mut().set_env(plugin_env());
    let (name, spec) = session.ara_plugin().unwrap();
    assert_eq!(name, "Tune");
    assert!(spec.starts_with("vst3:"), "{spec}");
    // A scan that missed it: Melodyne is still chosen by its name, and the host finds it
    // supports ARA when it loads.
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let melodyne = PluginInfo {
        path: "Melodyne.vst3".into(),
        id: "5653544D656C6F6D656C6F64796E6535".into(),
        name: "Melodyne".into(),
        vendor: "Celemony".into(),
        version: "5.4.2".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    catalog.insert(melodyne.path.clone(), vec![melodyne]);
    session.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into())));
    assert_eq!(session.ara_plugin().map(|(name, _)| name).as_deref(), Some("Melodyne"));
}

/// A plug-in that supports ARA, put in a chain, is an insert there like any other (ADR 0033,
/// amendment): it stays where it was asked for and is no clip host. Only `clip.setAra` makes a
/// clip host, first in its chain (`clip_ara.rs`).
#[test]
fn a_plug_in_that_edits_clips_is_an_insert_in_a_chain() {
    let mut session = Session::new(project());
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let tune = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Tune", "position": 1 })).unwrap();
    assert_eq!(
        (tune["device"].clone(), tune["ara"].clone(), tune["clip_host"].clone(), tune["moved_first"].clone()),
        (json!(1), json!(true), json!(false), json!(false))
    );
    let devices = &session.project().channels[0].devices;
    assert_eq!(devices[1].name, "Tune");
    assert!(devices.iter().all(|d| !d.clip_host));
    // Without a position it goes last, as an effect does.
    run(&mut session, "edit.undo", json!({})).unwrap();
    let tune = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Tune" })).unwrap();
    assert_eq!((tune["device"].clone(), tune["clip_host"].clone()), (json!(1), json!(false)));
}

/// A chain an earlier build left with two plain effects marked as clip hosts before the
/// instrument (#1673): the next device edit takes the marks off in its own undo step, and the
/// chain is then repaired a move at a time, while a move that makes it worse is still refused.
#[test]
fn a_false_clip_host_is_let_go_and_its_broken_chain_can_be_repaired() {
    let mut project = project_built();
    let verb = || {
        let mut device = Device::new("Verb", DeviceKind::Vst3 { id: "ABCDEF0123456789ABCDEF0123456789".into() });
        device.clip_host = true;
        device
    };
    let channel = project.tracks[0].channel.unwrap();
    let chain = &mut project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices;
    chain.extend([
        verb(),
        verb(),
        Device::new("FM Synth", DeviceKind::Builtin("fm-synth".into())),
        Device::new("Utility", DeviceKind::Builtin("utility".into())),
        Device::new("Overdrive", DeviceKind::Builtin("overdrive".into())),
    ]);
    let mut session = Session::new(suhina_test_support::with_ids(project));
    session.rack_mut().set_env(plugin_env());
    let chain = |s: &Session| {
        let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
        devices.iter().map(|d| (d.name.clone(), d.clip_host)).collect::<Vec<_>>()
    };
    let named = |list: &[(&str, bool)]| list.iter().map(|(n, h)| (n.to_string(), *h)).collect::<Vec<_>>();

    // Any device edit lets go of the marks first, in its undo step.
    run(&mut session, "device.setEnabled", json!({ "track": 1, "device": 3, "enabled": false })).unwrap();
    assert_eq!(
        chain(&session),
        named(&[("Verb", false), ("Verb", false), ("FM Synth", false), ("Utility", false), ("Overdrive", false)])
    );
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(chain(&session)[0].1 && chain(&session)[1].1, "one undo puts them back");

    // A move that leaves the chain as broken as it was goes through (the trace's move of an
    // effect after the instrument); the marks go with it.
    run(&mut session, "device.move", json!({ "track": 1, "device": 4, "to": 3 })).unwrap();
    assert_eq!(
        chain(&session),
        named(&[("Verb", false), ("Verb", false), ("FM Synth", false), ("Overdrive", false), ("Utility", false)])
    );
    // One that adds a fault (one effect more before the instrument) is refused.
    let worse = run(&mut session, "device.move", json!({ "track": 1, "device": 4, "to": 0 })).unwrap_err();
    assert!(worse.contains("goes first in the chain"), "{worse}");
    // Moves that take the effects after the instrument repair it, one fault at a time.
    run(&mut session, "device.move", json!({ "track": 1, "device": 0, "to": 5 })).unwrap();
    run(&mut session, "device.move", json!({ "track": 1, "device": 0, "to": 5 })).unwrap();
    let names: Vec<String> = chain(&session).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["FM Synth", "Overdrive", "Utility", "Verb", "Verb"]);
    // Repaired, the rules hold again: an effect before the instrument is refused.
    assert!(run(&mut session, "device.move", json!({ "track": 1, "device": 3, "to": 0 })).is_err());
}

/// The clip host of an ARA plug-in keeps its mark through device edits.
#[test]
fn a_real_clip_host_keeps_its_mark() {
    let project = ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let mut session = Session::new(project);
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Tune" }))
        .unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let devices = &session.project().channels[0].devices;
    assert!(devices[0].clip_host && devices[0].name == "Tune");
}

#[test]
fn plug_in_commands_need_a_plug_in_and_a_playing_project() {
    let mut session = Session::new(project());
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Verb" })).unwrap();
    let device = json!({ "track": 1, "device": 1 });
    // Not playing: its plug-in does not run, and there is no editor to open.
    assert_eq!(run(&mut session, "device.plugin", device.clone()).unwrap()["status"], "stopped");
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert_eq!(listed[1]["plugin"]["status"], "stopped");
    assert!(listed[0].get("plugin").is_none(), "a built-in effect or instrument has no plug-in");
    assert!(run(&mut session, "device.openEditor", device.clone()).is_err());
    assert!(run(&mut session, "device.restart", device).is_err());
    let built_in = run(&mut session, "device.openEditor", json!({ "track": 1, "device": 0 })).unwrap_err();
    assert!(built_in.contains("not a plug-in"), "{built_in}");
    let kinds: Vec<(&str, &str)> = suhina_session::commands()
        .iter()
        .filter(|c| c.id.starts_with("device.") && c.id.contains("Editor") || c.id == "device.restart")
        .map(|c| (c.id, c.kind.target.name()))
        .collect();
    assert_eq!(
        kinds,
        [("device.openEditor", "plugin"), ("device.closeEditor", "plugin"), ("device.restart", "plugin")]
    );
}

#[test]
fn sdk_catalog_is_a_read_command_and_matches_the_sdk() {
    let mut session = Session::new(project());
    let catalog = run(&mut session, "device.sdNodes", json!({})).unwrap();
    assert_eq!(catalog["version"], suhina_device_sdk::VERSION);
    assert_eq!(catalog["nodes"].as_array().unwrap().len(), suhina_device_sdk::NODE_CATALOG.len());
    assert!(
        catalog["nodes"].as_array().unwrap().iter().any(|n| n["kind"] == "delay" && n["inputs"][1]["name"] == "time")
    );
    assert!(run(&mut session, "edit.undo", json!({})).is_err());
}

#[test]
fn branching_sd_graph_and_discrete_parameters_survive_project_save_and_source_removal() {
    use suhina_device_sdk::{
        Connection as C, DeviceGraph, DeviceRole, Node as N, NodeKind as K, Parameter, ParameterControl,
    };
    let mut g = DeviceGraph::new("org.test.stereo", "Stereo", DeviceRole::Effect);
    let mut p = Parameter::new("gain", "Gain", (0.0, 2.0), 1.0);
    p.control = ParameterControl::Integer;
    p.unit = "steps".into();
    g.parameters.push(p);
    g.nodes = vec![N::audio_input("in"), N::new("stereo", K::Stereo), N::gain("gain", "gain"), N::audio_output("out")];
    g.connections = vec![
        C::ports("in", "left", "stereo", "right"),
        C::ports("in", "right", "stereo", "left"),
        C::new("stereo", "gain"),
        C::new("gain", "out"),
    ];
    g.editor = Some(suhina_device_sdk::editor::Editor {
        graph: suhina_device_sdk::editor::GraphLayout {
            nodes: vec![],
            wires: vec![suhina_device_sdk::editor::WireLayout {
                connection: C::ports("in", "left", "stereo", "right"),
                points: vec![[50.0, 60.0]],
                from_anchor: None,
                to_anchor: None,
            }],
        },
    });
    let path = std::env::temp_dir().join(format!("suhina-sdk-branching-{}.sd", std::process::id()));
    g.write_file(&path).unwrap();
    let mut session = Session::new(project());
    run(&mut session, "device.addSd", json!({"track":1,"path":path})).unwrap();
    std::fs::remove_file(&path).unwrap();
    let listed = run(&mut session, "track.devices", json!({"track":1})).unwrap();
    assert_eq!(listed[0]["params"][0]["control"], "integer");
    assert_eq!(listed[0]["params"][0]["unit"], "steps");
    let changed =
        run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":"gain","value":1.6})).unwrap();
    assert_eq!(changed["value"], 2.0);
    let restored = suhina_project_file::from_json(&suhina_project_file::to_json(session.project())).unwrap();
    let device = &restored.channels[0].devices[0];
    let graph = DeviceGraph::from_sd(std::str::from_utf8(device.state.as_deref().unwrap()).unwrap()).unwrap();
    assert_eq!(graph, g);
    assert_eq!(device.params[0].value, 2.0);
    let mut effect = graph.compile().unwrap();
    effect.set_parameter(0, device.params[0].value);
    let mut out = [1.0, 2.0];
    effect.process(&mut out);
    assert_eq!(out, [4.0, 2.0]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().channels[0].devices[0].params[0].value, 1.0);
    run(&mut session, "edit.redo", json!({})).unwrap();
    let state = session.project().channels[0].devices[0].state.as_deref().unwrap();
    assert_eq!(DeviceGraph::from_sd(std::str::from_utf8(state).unwrap()).unwrap(), g);
}

#[test]
fn xy_gesture_groups_axes_and_ends_on_unchanged_value() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({"track":1,"id":"utility"})).unwrap();
    let before = session.project().clone();
    for (param, value) in [("gain", 2.0), ("balance", 0.5), ("balance", 0.5)] {
        run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":param,"value":value,"gesture":"xy"}))
            .unwrap();
    }
    run(&mut session, "history.endGesture", json!({"gesture":"xy"})).unwrap();
    let after = session.project().clone();
    run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":"gain","value":3.0,"gesture":"xy"}))
        .unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &after);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before);
    assert!(
        run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":"gain","value":3.0,"gesture":""}))
            .is_err()
    );
}

#[path = "../../device-sdk/examples/delay.rs"]
pub(crate) mod delay_panel_example;

#[test]
fn sdk_linked_delay_values_update_both_directions_and_undo_together() {
    let graph = delay_panel_example::build().unwrap();
    let path = std::env::temp_dir().join(format!("suhina-linked-delay-{}.sd", std::process::id()));
    graph.write_file(&path).unwrap();
    let mut session = Session::new(project());
    run(&mut session, "device.addSd", json!({"track":1,"path":path})).unwrap();
    std::fs::remove_file(path).unwrap();
    fn value(session: &Session, id: &str) -> f64 {
        session.project().channels[0].devices[0].params.iter().find(|p| p.id == id).unwrap().value
    }
    fn edit(session: &mut Session, id: &str, value: f64) {
        run(session, "device.setParam", json!({"track":1,"device":0,"param":id,"value":value})).unwrap();
    }
    edit(&mut session, "time_right", 427.);
    assert_eq!(value(&session, "time_left"), 427.);
    assert_eq!(value(&session, "time_right"), 427.);
    edit(&mut session, "sync_right", 0.);
    assert_eq!(value(&session, "sync_left"), 0.);
    let saved = suhina_project_file::to_json(session.project());
    assert_eq!(suhina_project_file::from_json(&saved).unwrap(), *session.project());
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(value(&session, "sync_left"), 1.);
    assert_eq!(value(&session, "sync_right"), 1.);
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(value(&session, "sync_left"), 0.);
    edit(&mut session, "link", 0.);
    edit(&mut session, "time_right", 640.);
    assert_eq!(value(&session, "time_left"), 427.);
    edit(&mut session, "link", 1.);
    assert_eq!(value(&session, "time_right"), 427.);
    for v in [500., 520., 550.] {
        run(
            &mut session,
            "device.setParam",
            json!({"track":1,"device":0,"param":"time_right","value":v,"gesture":"linked-time"}),
        )
        .unwrap();
    }
    run(&mut session, "history.endGesture", json!({"gesture":"linked-time"})).unwrap();
    assert_eq!(value(&session, "time_left"), 550.);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(value(&session, "time_left"), 427.);
    assert_eq!(value(&session, "time_right"), 427.);
    edit(&mut session, "division_left", 16.);
    assert_eq!(value(&session, "division_right"), 16.);
    let saved_path = std::env::temp_dir().join(format!("suhina-sdk-delay-panel-{}.suhina", std::process::id()));
    run(&mut session, "project.save", json!({ "path": saved_path })).unwrap();
    let (reopened, _) = Session::open(&saved_path).unwrap();
    assert_eq!(reopened.project(), session.project(), "panel and linked values survive save/reopen");
    std::fs::remove_file(saved_path).unwrap();
}

/// The NAM devices take a file each: the model's or IR's path in `Device::state`, saved with the
/// project ([docs/spec/nam-amp-and-cab.md] › What the project stores).
#[test]
fn a_nam_device_loads_its_file_with_the_command() {
    let dir = std::env::temp_dir().join(format!("suhina-devices-nam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let models = dir.join("NAM models");
    std::fs::create_dir_all(&models).expect("the models folder is made");
    let irs = dir.join("IRs");
    std::fs::create_dir_all(&irs).expect("the IR folder is made");
    // A tiniest WaveNet model, the same fixture the device's tests run on.
    let model_json = r#"{
        "version": "0.5.4", "architecture": "WaveNet",
        "config": {
            "layers": [{
                "input_size": 1, "condition_size": 1, "channels": 1, "head_size": 1,
                "kernel_size": 1, "dilations": [1], "activation": "ReLU",
                "gated": false, "head_bias": false
            }],
            "head": null, "head_scale": 1.0
        },
        "weights": [1.0, 2.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0],
        "metadata": { "name": "Test amp 1965" }
    }"#;
    let model_path = models.join("test-amp.nam");
    std::fs::write(&model_path, model_json).unwrap();
    // A two-tap IR mono wav.
    let ir_path = irs.join("cabinet.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&ir_path, spec).unwrap();
    writer.write_sample(16_384_i16).unwrap();
    drop(writer);

    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "nam-amp-modeler" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "nam-cab-loader" })).unwrap();

    let amp_path = model_path.display().to_string();
    run(&mut session, "device.setNamFile", json!({ "track": 1, "device": 0, "path": &amp_path })).unwrap();
    // The state holds the absolute path; the parsed model is in the session's assets.
    let file_info = run(&mut session, "device.file", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(file_info["file"], amp_path);
    assert_eq!(file_info["name"], "Test amp 1965");
    let asset = session.device_asset(&amp_path).unwrap();
    assert_eq!(asset.device(), "nam-amp-modeler");

    let ir_file = ir_path.display().to_string();
    run(&mut session, "device.setNamFile", json!({ "track": 1, "device": 1, "path": &ir_file })).unwrap();
    let ir = run(&mut session, "device.file", json!({ "track": 1, "device": 1 })).unwrap();
    assert_eq!(ir["file"], ir_file);
    // The cab's shown name is its own, never its folder's (a folder sharing its file's name
    // once made the two panel pickers read alike).
    assert_eq!(ir["name"], "cabinet");
    assert_eq!(session.device_asset(&ir_file).map(|a| a.device()), Some("nam-cab-loader"));

    // A wrong extension is refused with a message that names what it wants.
    let error =
        run(&mut session, "device.setNamFile", json!({ "track": 1, "device": 0, "path": &ir_file })).unwrap_err();
    assert!(error.contains(".nam"), "{error}");

    // A behavior after a failed read: a file that is not a model leaves a note.
    let broken = models.join("broken.nam");
    std::fs::write(&broken, "{not json").unwrap();
    let error = run(
        &mut session,
        "device.setNamFile",
        json!({ "track": 1, "device": 0, "path": broken.display().to_string() }),
    )
    .unwrap_err();
    assert!(error.contains("not a NAM model"), "{error}");

    // One command, one undo step: two undos take both files back to none.
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(run(&mut session, "device.file", json!({ "track": 1, "device": 0 })).unwrap()["file"], "");
    assert_eq!(run(&mut session, "device.file", json!({ "track": 1, "device": 1 })).unwrap()["file"], "");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A project's stored path gets the extension check the command makes: opening a project whose
/// NAM device points at, say, another kind of file leaves a note and no asset.
#[test]
fn a_projects_stored_path_gets_the_extension_check() {
    let dir = std::env::temp_dir().join(format!("suhina-devices-nam-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let impostor = dir.join("not-a-model.wav");
    std::fs::write(&impostor, b"RIFF....").unwrap();

    let mut project = project();
    project.channels[0].devices.push(Device {
        state: Some(impostor.display().to_string().into_bytes().into()),
        ..Device::new("Amp", DeviceKind::Builtin("nam-amp-modeler".into()))
    });
    let file = dir.join("with-nam.suhina");
    suhina_project_file::write_file(&file, &project).expect("the project is written");
    let (session, _) = Session::open(&file).expect("the project opens");
    assert!(session.device_asset(&impostor.display().to_string()).is_none(), "no asset was read");
    let note = session.device_asset_note(&impostor.display().to_string());
    assert!(note.is_some_and(|n| n.contains(".nam")), "{note:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `device.add` with a `file`: the device it adds runs the file at once — the state and the
/// asset land with the add ([docs/spec/nam-amp-and-cab.md]), one undo step takes the whole add
/// back, and a wrong extension, a plug-in's file or an unreadable file changes nothing.
#[test]
fn a_device_added_with_a_file_starts_on_it() {
    let dir = std::env::temp_dir().join(format!("suhina-devices-nam-add-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let irs = dir.join("IRs");
    std::fs::create_dir_all(&irs).expect("the IR folder is made");
    let ir_path = irs.join("cabinet.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&ir_path, spec).unwrap();
    writer.write_sample(16_384_i16).unwrap();
    drop(writer);

    let mut session = Session::new(project());
    let ir_file = ir_path.display().to_string();
    let added =
        run(&mut session, "device.add", json!({ "track": 1, "id": "nam-cab-loader", "file": &ir_file })).unwrap();
    assert_eq!(added["file"], ir_file);
    let file_info = run(&mut session, "device.file", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(file_info["file"], ir_file);
    assert_eq!(session.device_asset(&ir_file).map(|a| a.device()), Some("nam-cab-loader"));

    // A wrong extension, a plug-in's device or an unreadable file leave the project alone.
    let before = session.project().clone();
    let wrong =
        run(&mut session, "device.add", json!({ "track": 1, "id": "nam-amp-modeler", "file": &ir_file })).unwrap_err();
    assert!(wrong.contains(".nam"), "{wrong}");
    let broken = irs.join("broken.nam");
    std::fs::write(&broken, "{not json").unwrap();
    let fault = run(
        &mut session,
        "device.add",
        json!({ "track": 1, "id": "nam-amp-modeler", "file": broken.display().to_string() }),
    )
    .unwrap_err();
    assert!(fault.contains("not a NAM model"), "{fault}");
    assert_eq!(session.project(), &before, "a refused file added nothing");

    // One undo step takes the whole add back.
    run(&mut session, "edit.undo", json!({})).unwrap();
    let channel = session.project().tracks.iter().find(|t| t.id.0 == 1).and_then(|t| t.channel);
    let devices = channel.map(|ch| session.project().channel(ch).map_or(0, |c| c.devices.len())).unwrap_or(0);
    assert_eq!(devices, 0, "the undo takes the device with its file off");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn devices_are_copied_pasted_and_removed_together_in_one_step_each() {
    let mut session = Session::new(project());
    for id in ["utility", "overdrive", "utility"] {
        run(&mut session, "device.add", json!({ "track": "Keys", "id": id })).unwrap();
    }
    let names = |s: &Session| {
        let p = s.project();
        let channel = p.tracks.iter().find(|t| t.name == "Keys").and_then(|t| t.channel).unwrap();
        p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    let before = names(&session);
    assert_eq!(before.len(), 3);
    // The overdrive's drive changed, then copied with the first device, and pasted after it.
    run(&mut session, "device.copy", json!({ "track": "Keys", "devices": [1, 0] })).unwrap();
    assert_eq!(session.copied_devices(), 2);
    let pasted = run(&mut session, "device.paste", json!({ "track": "Keys", "position": 1 })).unwrap();
    assert_eq!(pasted["devices"], json!([1, 2]));
    let after = names(&session);
    assert_eq!(
        after,
        [before[0].clone(), before[0].clone(), before[1].clone(), before[1].clone(), before[2].clone()],
        "in the chain's order"
    );
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&session), before, "one undo step");
    run(&mut session, "device.removeMany", json!({ "track": "Keys", "devices": [0, 2] })).unwrap();
    assert_eq!(names(&session), [before[1].clone()]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&session), before, "one undo step");
    assert!(run(&mut session, "device.removeMany", json!({ "track": "Keys", "devices": [7] })).is_err());
}

#[test]
fn picked_devices_are_duplicated_after_the_last_in_one_step_and_the_clipboard_stays() {
    let mut session = Session::new(project());
    for id in ["utility", "overdrive", "delay"] {
        run(&mut session, "device.add", json!({ "track": "Keys", "id": id })).unwrap();
    }
    let names = |s: &Session| {
        let p = s.project();
        let channel = p.tracks.iter().find(|t| t.name == "Keys").and_then(|t| t.channel).unwrap();
        p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    let before = names(&session);
    run(&mut session, "device.copy", json!({ "track": "Keys", "devices": [2] })).unwrap();
    let made = run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [1, 0] })).unwrap();
    assert_eq!(made["devices"], json!([2, 3]));
    let after = names(&session);
    assert_eq!(after, [&before[0], &before[1], &before[0], &before[1], &before[2]].map(String::clone));
    assert_eq!(session.copied_devices(), 1, "the clipboard is as it was");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&session), before, "one undo step");
}

/// A track playing notes with a MIDI effect, an instrument and an effect, in the chain's order.
fn keys_with_the_whole_chain() -> Session {
    let mut session = Session::new(project());
    for id in ["utility", "fm-synth", "pitch"] {
        let added = run(&mut session, "device.add", json!({ "track": "Keys", "id": id }));
        assert!(added.is_ok(), "{added:?}");
    }
    session
}

fn chain_names(session: &Session) -> Vec<String> {
    session.project().channels[0].devices.iter().map(|d| d.name.clone()).collect()
}

#[test]
fn duplicating_devices_keeps_the_chains_rules() {
    let mut session = keys_with_the_whole_chain();
    let before = session.project().clone();
    // The MIDI effect with the instrument: a second instrument, and a MIDI effect after one.
    let error = run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [0, 1] })).unwrap_err();
    assert!(error.contains("MIDI effects go first"), "{error}");
    assert_eq!(session.project(), &before, "a refused duplicate changes nothing");
    // The instrument alone.
    assert!(run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [1] })).is_err());
    assert_eq!(session.project(), &before);
    // The MIDI effect and the effect: the copy of the MIDI effect would come after the effect.
    assert!(run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [0, 2] })).is_err());
    assert_eq!(session.project(), &before);
    // What keeps the rules still works: a MIDI effect that leads the chain, an effect at the end.
    run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [0] })).unwrap();
    assert_eq!(chain_names(&session).len(), 4);
    run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [3] })).unwrap();
    assert_eq!(chain_names(&session).len(), 5);
}

#[test]
fn pasting_devices_keeps_the_chains_rules() {
    let mut session = keys_with_the_whole_chain();
    let before = session.project().clone();
    let copy = |session: &mut Session, device: usize| {
        run(session, "device.copy", json!({ "track": "Keys", "devices": [device] })).unwrap();
    };
    // A second instrument.
    copy(&mut session, 1);
    assert!(run(&mut session, "device.paste", json!({ "track": "Keys" })).is_err());
    // A MIDI effect after the instrument.
    copy(&mut session, 0);
    assert!(run(&mut session, "device.paste", json!({ "track": "Keys" })).is_err());
    assert_eq!(session.project(), &before, "a refused paste changes nothing");
    // A MIDI effect where the MIDI effects are, and an effect at the end, are fine.
    run(&mut session, "device.paste", json!({ "track": "Keys", "position": 0 })).unwrap();
    copy(&mut session, 3);
    run(&mut session, "device.paste", json!({ "track": "Keys" })).unwrap();
    assert_eq!(chain_names(&session).len(), 5);
    // An instrument and a MIDI effect go on a track that plays notes only.
    run(&mut session, "track.add", json!({ "kind": "audio", "name": "Bus" })).unwrap();
    for device in [0, 2] {
        copy(&mut session, device);
        assert!(run(&mut session, "device.paste", json!({ "track": "Bus" })).is_err(), "{device}");
    }
    // A MIDI effect does not go into a group.
    run(&mut session, "device.group", json!({ "track": "Keys", "device": 4 })).unwrap();
    copy(&mut session, 0);
    assert!(run(&mut session, "device.paste", json!({ "track": "Keys", "position": "4/0/0" })).is_err());
}

/// Fills the Keys track's chain with effects up to the most devices a track holds.
fn keys_with_a_full_chain() -> Session {
    let mut session = keys_with_the_whole_chain();
    while chain_names(&session).len() < suhina_model::MAX_DEVICES {
        let added = run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" }));
        assert!(added.is_ok(), "{added:?}");
    }
    session
}

#[test]
fn duplicating_and_pasting_devices_stay_within_the_device_limit() {
    let mut session = keys_with_a_full_chain();
    let before = session.project().clone();
    let error = run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": [3] })).unwrap_err();
    assert!(error.contains("at most"), "{error}");
    assert_eq!(session.project(), &before, "a refused duplicate changes nothing");
    run(&mut session, "device.copy", json!({ "track": "Keys", "devices": [3] })).unwrap();
    let error = run(&mut session, "device.paste", json!({ "track": "Keys" })).unwrap_err();
    assert!(error.contains("at most"), "{error}");
    assert_eq!(session.project(), &before, "a refused paste changes nothing");
    // One place free: the same copy goes in.
    run(&mut session, "device.remove", json!({ "track": "Keys", "device": 3 })).unwrap();
    run(&mut session, "device.paste", json!({ "track": "Keys" })).unwrap();
    assert_eq!(chain_names(&session).len(), suhina_model::MAX_DEVICES);
}

#[test]
fn pasting_devices_stays_within_the_group_depth_limit() {
    let mut session = keys_with_the_whole_chain();
    // Group the utility four times over: a group nested to the deepest level.
    for _ in 0..suhina_model::MAX_DEVICE_GROUP_DEPTH {
        run(&mut session, "device.group", json!({ "track": "Keys", "device": 2 })).unwrap();
    }
    let before = session.project().clone();
    // A copy of the outer group, put in its innermost branch, would nest one level deeper.
    run(&mut session, "device.copy", json!({ "track": "Keys", "devices": [2] })).unwrap();
    let error = run(&mut session, "device.paste", json!({ "track": "Keys", "position": "2/0/0/0/0/0/0/0/0" }));
    assert!(error.as_ref().is_err_and(|e| e.contains("nest")), "{error:?}");
    assert_eq!(session.project(), &before, "a refused paste changes nothing");
    // Duplicating copies a device beside itself, which never nests deeper than it already is.
    run(&mut session, "device.duplicateMany", json!({ "track": "Keys", "devices": ["2/0/0/0/0/0/0/0/0"] })).unwrap();
}

#[test]
fn a_device_moves_or_copies_to_another_track_in_one_step() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "delay" })).unwrap();
    let chain = |s: &Session, name: &str| {
        let p = s.project();
        let channel = p.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel).unwrap();
        p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    run(&mut session, "track.add", json!({ "kind": "audio", "name": "Bus" })).unwrap();
    let other = "Bus".to_string();
    let (keys, there) = (chain(&session, "Keys"), chain(&session, &other));
    let at = keys.len() - 1;
    run(&mut session, "device.moveToTrack", json!({ "track": "Keys", "device": at, "toTrack": other, "copy": true }))
        .unwrap();
    assert_eq!(chain(&session, "Keys"), keys, "a copy leaves it");
    assert_eq!(chain(&session, &other).len(), there.len() + 1);
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "device.moveToTrack", json!({ "track": "Keys", "device": at, "toTrack": other })).unwrap();
    assert_eq!(chain(&session, "Keys").len(), keys.len() - 1, "moved away");
    assert_eq!(chain(&session, &other).last().map(String::as_str), keys.last().map(String::as_str));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!((chain(&session, "Keys"), chain(&session, &other)), (keys, there), "one step");
    assert!(
        run(&mut session, "device.moveToTrack", json!({ "track": "Keys", "device": 0, "toTrack": "Keys" })).is_err()
    );
}

/// Several devices dragged together keep their order, on another track or along their own, in one
/// undo step; two instruments are refused whole rather than one replacing the other.
#[test]
fn several_devices_move_together_in_their_order_in_one_step() {
    let mut session = Session::new(project());
    run(&mut session, "track.add", json!({ "kind": "audio", "name": "From" })).unwrap();
    run(&mut session, "track.add", json!({ "kind": "audio", "name": "To" })).unwrap();
    for id in ["eq", "delay", "utility", "compressor"] {
        run(&mut session, "device.add", json!({ "track": "From", "id": id })).unwrap();
    }
    run(&mut session, "device.add", json!({ "track": "To", "id": "limiter" })).unwrap();
    let chain = |s: &Session, name: &str| {
        let p = s.project();
        let channel = p.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel).unwrap();
        p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    let (from, to) = (chain(&session, "From"), chain(&session, "To"));
    let pick = |list: &[String], at: &[usize]| at.iter().map(|i| list[*i].clone()).collect::<Vec<_>>();
    let both = [to.clone(), pick(&from, &[0, 2, 3])].concat();

    let went = json!({ "track": "From", "devices": [3, 0, 2], "toTrack": "To" });
    let went = run(&mut session, "device.moveMany", went).unwrap();
    assert_eq!(went["devices"], json!([1, 2, 3]), "where they are now: {went}");
    assert_eq!((chain(&session, "From"), chain(&session, "To")), (pick(&from, &[1]), both.clone()));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!((chain(&session, "From"), chain(&session, "To")), (from.clone(), to.clone()), "one step");

    let copy = json!({ "track": "From", "devices": [0, 2, 3], "toTrack": "To", "copy": true });
    run(&mut session, "device.moveMany", copy).unwrap();
    assert_eq!((chain(&session, "From"), chain(&session, "To")), (from.clone(), both), "copies leave them");
    run(&mut session, "edit.undo", json!({})).unwrap();

    run(&mut session, "device.moveMany", json!({ "track": "From", "devices": [0, 1], "to": 3 })).unwrap();
    assert_eq!(chain(&session, "From"), pick(&from, &[2, 0, 1, 3]), "along their own chain");
    run(&mut session, "device.moveMany", json!({ "track": "From", "devices": [1, 3], "to": 0 })).unwrap();
    assert_eq!(chain(&session, "From"), pick(&from, &[0, 3, 2, 1]));
    let there = chain(&session, "From");
    run(&mut session, "device.moveMany", json!({ "track": "From", "devices": [3, 1], "to": 1, "copy": true })).unwrap();
    assert_eq!(chain(&session, "From"), pick(&there, &[0, 1, 3, 1, 2, 3]), "copied along their own chain");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(chain(&session, "From"), there, "one step");
    let past = json!({ "track": "From", "devices": [0], "to": 5, "copy": true });
    assert!(run(&mut session, "device.moveMany", past).is_err());
    for bad in [json!({ "to": 9 }), json!({}), json!({ "to": 0, "toTrack": "To" }), json!({ "toTrack": "From" })] {
        let mut params = json!({ "track": "From", "devices": [0, 1] });
        params.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(run(&mut session, "device.moveMany", params.clone()).is_err(), "{params}");
    }

    // Two groups that each hold an instrument.
    for name in ["One", "Two", "Three"] {
        run(&mut session, "track.add", json!({ "kind": "midi", "name": name })).unwrap();
    }
    run(&mut session, "device.add", json!({ "track": "One", "id": "fm-synth" })).unwrap();
    run(&mut session, "device.group", json!({ "track": "One", "device": 0, "name": "Layer" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "One", "id": "delay" })).unwrap();
    run(&mut session, "device.moveMany", json!({ "track": "One", "devices": ["0/0/0", 1], "toTrack": "Two" })).unwrap();
    assert_eq!(chain(&session, "Two").len(), 2, "out of a group and off the track: {:?}", chain(&session, "Two"));
}

#[test]
fn an_instrument_group_moved_to_another_track_takes_its_instrument_s_place() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "fm-synth" })).unwrap();
    run(&mut session, "device.group", json!({ "track": "Keys", "device": 0, "name": "Layer" })).unwrap();
    run(&mut session, "track.add", json!({ "kind": "midi", "name": "Lead" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "Lead", "id": "fm-synth" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "Lead", "id": "delay" })).unwrap();
    let chain = |s: &Session, name: &str| {
        let p = s.project();
        let channel = p.tracks.iter().find(|t| t.name == name).and_then(|t| t.channel).unwrap();
        p.channel(channel).unwrap().devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>()
    };
    let lead = chain(&session, "Lead");
    // A group whose branches start with an instrument is an instrument: it goes where Lead's
    // instrument was, before its effects, and takes its place.
    run(&mut session, "device.moveToTrack", json!({ "track": "Keys", "device": 0, "toTrack": "Lead" })).unwrap();
    let moved = chain(&session, "Lead");
    assert_eq!(moved.len(), lead.len(), "{moved:?}");
    assert_eq!(moved.first().map(String::as_str), Some("Layer"));
    assert_eq!(moved.last(), lead.last(), "the effect stays after it");
    // The group is the track's instrument for an effect added after it too: none goes before it.
    let before = run(&mut session, "device.add", json!({ "track": "Lead", "id": "utility", "position": 0 }));
    assert!(before.is_err(), "{before:?}");
    run(&mut session, "device.add", json!({ "track": "Lead", "id": "utility", "position": 1 })).unwrap();
    assert_eq!(chain(&session, "Lead").first().map(String::as_str), Some("Layer"));
}

/// A track plays one instrument: one added to a track that has one takes its place, with the
/// effects after it kept, as one undo step; built-in and plug-in instruments alike.
#[test]
fn an_added_instrument_replaces_the_one_on_the_track() {
    let names = |session: &Session| -> Vec<String> {
        session.project().channels[0].devices.iter().map(|d| d.name.clone()).collect()
    };
    let mut session = Session::new(project());
    session.rack_mut().set_env(plugin_env());
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "sampler" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    assert_eq!(names(&session), ["Pitch", "Sampler", "Utility"]);

    let synth = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Synth" })).unwrap();
    assert_eq!((synth["device"].as_u64(), synth["replaced"].as_str()), (Some(1), Some("Sampler")));
    assert_eq!(names(&session), ["Pitch", "Synth", "Utility"]);

    let fm = run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth" })).unwrap();
    assert_eq!(fm["replaced"], "Synth");
    assert_eq!(names(&session), ["Pitch", "FM Synth", "Utility"]);

    // An effect replaces nothing.
    let verb = run(&mut session, "device.addPlugin", json!({ "track": 1, "plugin": "Verb" })).unwrap();
    assert!(verb["replaced"].is_null());
    assert_eq!(names(&session), ["Pitch", "FM Synth", "Utility", "Verb"]);

    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&session), ["Pitch", "Synth", "Utility"]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(names(&session), ["Pitch", "Sampler", "Utility"]);
}

/// What a built-in device's old `.sd` wrapper looked like: one `native_device` node between the
/// input and the output.
const UTILITY_WRAPPER: &str = r#"{"format":"suhina-device","version":4,
  "device":{"id":"utility","name":"Utility","role":"effect","parameters":[]},
  "nodes":[{"id":"in","kind":"audio_input"},{"id":"device","kind":"native_device","device":"utility"},
           {"id":"out","kind":"audio_output"}],
  "connections":[{"from":"in","to":"device"},{"from":"device","to":"out"}]}"#;

#[test]
fn a_wrapper_file_is_no_longer_a_device_to_add() {
    let path = std::env::temp_dir().join(format!("suhina-wrapper-{}.sd", std::process::id()));
    std::fs::write(&path, UTILITY_WRAPPER).unwrap();
    let mut session = Session::new(project());
    let refused = run(&mut session, "device.addSd", json!({ "track": 1, "path": path }));
    std::fs::remove_file(&path).unwrap();
    assert!(refused.is_err(), "{refused:?}");
    assert!(session.project().channels[0].devices.is_empty());
}

#[test]
fn composed_sampler_persists_relocates_and_renders_through_the_project_chain() {
    let root = std::env::temp_dir().join(format!("suhina-composed-project-{}", std::process::id()));
    let original = root.join("original");
    let moved = root.join("moved");
    std::fs::create_dir_all(&original).unwrap();
    std::fs::create_dir_all(&moved).unwrap();
    let wav = original.join("tone.wav");
    let mut writer = hound::WavWriter::create(
        &wav,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for i in 0..4800 {
        writer.write_sample((i as f32 * 0.07).sin() * 0.2).unwrap();
    }
    writer.finalize().unwrap();
    let graph = suhina_device_sdk::sampler_template("sample", 2).unwrap();
    let sd = original.join("sampler.sd");
    std::fs::write(&sd, graph.to_sd().unwrap()).unwrap();
    let mut new_track_session = Session::new(project());
    let added = run(&mut new_track_session, "track.add", json!({"sd":sd,"sample":wav})).unwrap();
    assert_eq!(added["device"]["kind"], "sd");
    let mut session = Session::new(project());
    let before = session.project().clone();
    assert!(run(&mut session, "device.addSd", json!({"track":1,"path":sd})).is_err());
    assert_eq!(session.project(), &before);
    run(&mut session, "device.addSd", json!({"track":1,"path":sd,"sample":wav})).unwrap();
    let old_graph = session.project().channels[0].devices[0].state.clone();
    let replacement = original.join("replacement.wav");
    std::fs::copy(&wav, &replacement).unwrap();
    run(&mut session, "device.loadSample", json!({"track":1,"device":0,"path":replacement})).unwrap();
    assert_eq!(session.project().channels[0].devices[0].state, old_graph);
    run(&mut session, "edit.undo", json!({})).unwrap();
    let mut saved = session.project().clone();
    let state = saved.channels[0].devices[0].state.clone();
    saved.channels[0].devices[0].set_sample_reference("tone.wav", &wav.display().to_string());
    assert_eq!(saved.channels[0].devices[0].state, state, "asset reference must not replace graph data");
    saved.contents.push(ClipContent {
        linked: false,
        id: ContentId(1),
        name: "Note".into(),
        length: 1.,
        scale: None,
        extensions: Default::default(),
        lanes: vec![ContentLane {
            target: None,
            data: LaneData::Notes(
                vec![Note {
                    time: 0.,
                    duration: 0.5,
                    key: 60,
                    velocity: 1.,
                    release_velocity: 0.,
                    channel: 0,
                    muted: false,
                    velocity_range: 0,
                    expression: None,
                }]
                .into(),
            ),
        }]
        .into(),
    });
    saved.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: "Notes".into(),
        track: Some(TrackId(1)),
        clips: vec![Clip {
            id: Default::default(),
            content: ContentId(1),
            start: 0.,
            length: 1.,
            offset: 0.,
            loop_range: None,
            enabled: true,
            fade_in: 0.,
            fade_out: 0.,
            fade_in_curve: Default::default(),
            fade_out_curve: Default::default(),
            follow_action: Default::default(),
            launch: Default::default(),
            color: None,
            ara: None,
            audio: Default::default(),
            swing: Default::default(),
            extensions: Default::default(),
        }],
    });
    saved.assign_ids().unwrap();
    let json = suhina_project_file::to_json(&saved);
    // Keep a reproducible fixture only when a manual QA run requests one.
    if let Some(directory) = std::env::var_os("SUHINA_SAMPLER_QA_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::copy(&wav, directory.join("tone.wav")).unwrap();
        std::fs::write(directory.join("sampler.suhina"), &json).unwrap();
        std::fs::write(directory.join("sampler.sd"), graph.to_sd().unwrap()).unwrap();
    }
    let restored = suhina_project_file::from_json(&json).unwrap();
    assert_eq!(restored, saved);
    std::fs::copy(&wav, moved.join("tone.wav")).unwrap();
    std::fs::remove_file(&wav).unwrap();
    let (audio, warnings) = suhina_media::decode_project_audio(&restored, &moved);
    assert!(warnings.is_empty(), "{warnings:?}");
    let expected = suhina_engine::render_offline_from(
        &restored,
        suhina_engine::RenderInputs::from_audio(&audio, suhina_session::devices()),
        48000,
        64,
        None,
    )
    .unwrap();
    assert!(expected.iter().any(|v| v.abs() > 0.01));
    let actual = suhina_engine::render_offline_from(
        &restored,
        suhina_engine::RenderInputs::from_audio(&audio, suhina_session::devices()),
        48000,
        257,
        None,
    )
    .unwrap();
    assert_eq!(expected, actual);
    std::fs::remove_file(moved.join("tone.wav")).unwrap();
    let (_, warnings) = suhina_media::decode_project_audio(&restored, &moved);
    assert!(!warnings.is_empty(), "missing resource must be reported");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before });
    let _ = std::fs::remove_dir_all(root);
}

/// A device has an id from the project's counter: an adding command returns it, a command names
/// the device by it wherever the device has gone, and a copy gets a new one (#763 › 1).
#[test]
fn a_device_is_named_by_its_id_wherever_it_moves() {
    let mut session = Session::new(project());
    let utility = run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let overdrive = run(&mut session, "device.add", json!({ "track": "Keys", "id": "overdrive" })).unwrap();
    let (u, o) = (utility["device_id"].as_u64().unwrap(), overdrive["device_id"].as_u64().unwrap());
    assert_ne!(u, o);
    // The overdrive moved before the utility: its id still names it, its old index does not.
    run(&mut session, "device.move", json!({ "track": "Keys", "device": 1, "to": 0 })).unwrap();
    run(&mut session, "device.setEnabled", json!({ "track": "Keys", "device": { "id": u }, "enabled": false }))
        .unwrap();
    let list = run(&mut session, "track.devices", json!({ "track": "Keys" })).unwrap();
    assert_eq!(list[1]["device_id"], json!(u));
    assert_eq!(list[1]["enabled"], json!(false));
    assert_eq!(list[0]["enabled"], json!(true));
    // A copy is a new device.
    let copy = run(&mut session, "device.duplicate", json!({ "track": "Keys", "device": { "id": o } })).unwrap();
    let ids: Vec<u64> = run(&mut session, "track.devices", json!({ "track": "Keys" }))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["device_id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] == o && ids[1] != o && ids[1] != u, "{ids:?} {copy}");
    // An id the track does not have is refused, and undo brings ids back as they were.
    let missing =
        run(&mut session, "device.setEnabled", json!({ "track": "Keys", "device": { "id": 9999 }, "enabled": true }));
    assert!(missing.unwrap_err().contains("device_id 9999"));
    run(&mut session, "edit.undo", json!({})).unwrap();
    let list = run(&mut session, "track.devices", json!({ "track": "Keys" })).unwrap();
    assert_eq!((list[0]["device_id"].as_u64(), list[1]["device_id"].as_u64()), (Some(o), Some(u)));
    // A duplicated track's devices are new devices too.
    let ids_of = |session: &mut Session, track: Value| -> Vec<u64> {
        let list = run(session, "track.devices", json!({ "track": track })).unwrap();
        list.as_array().unwrap().iter().map(|d| d["device_id"].as_u64().unwrap()).collect()
    };
    let duplicated = run(&mut session, "track.duplicate", json!({ "tracks": ["Keys"] })).unwrap();
    let new_track = duplicated["tracks"][0].clone();
    let (old_ids, new_ids) = (ids_of(&mut session, json!("Keys")), ids_of(&mut session, new_track));
    assert_eq!(new_ids.len(), old_ids.len());
    assert!(new_ids.iter().all(|id| !old_ids.contains(id)), "{old_ids:?} {new_ids:?}");
}

/// Sets `calls` as one gesture on `device`, the last call ending it, as a preset does.
fn one_gesture(session: &mut Session, device: Value, calls: &[(&str, f64)]) {
    for (param, value) in calls {
        let set = run(
            session,
            "device.setParam",
            json!({"track":1,"device":device,"param":param,"value":value,"gesture":"preset"}),
        );
        assert!(set.is_ok(), "{set:?}");
    }
    let ended = run(session, "history.endGesture", json!({"gesture":"preset"}));
    assert!(ended.is_ok(), "{ended:?}");
}

#[test]
fn a_gesture_that_turns_a_lane_off_is_still_one_undo_step() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({"track":1,"id":"utility"})).unwrap();
    run(&mut session, "automation.addPoint", json!({"track":1,"device":0,"param":"gain","beat":0,"value":6})).unwrap();
    let before = session.project().clone();
    one_gesture(&mut session, json!(0), &[("balance", 0.5), ("gain", 3.0), ("balance", 0.25)]);
    assert_ne!(session.project(), &before);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before);
}

#[test]
fn a_gesture_on_a_device_in_a_group_is_one_undo_step() {
    let mut session = Session::new(project());
    for _ in 0..2 {
        run(&mut session, "device.add", json!({"track":1,"id":"utility"})).unwrap();
    }
    run(&mut session, "device.group", json!({"track":1,"device":0,"count":2,"name":"G"})).unwrap();
    let before = session.project().clone();
    one_gesture(&mut session, json!("0/0/1"), &[("gain", 3.0), ("balance", 0.5), ("gain", 6.0)]);
    assert_ne!(session.project(), &before);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before);
}

#[test]
fn the_randomizer_moves_a_device_as_one_undo_step_and_repeats_from_a_seed() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "fm-synth" })).unwrap();
    let added = session.project().channels[0].devices[0].params.clone();
    let randomized = run(&mut session, "device.randomize", json!({ "track": 1, "device": 0, "seed": 5 })).unwrap();
    assert!(randomized["changed"].as_u64().unwrap() > 0);
    let params = session.project().channels[0].devices[0].params.clone();
    assert_ne!(params, added);

    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().channels[0].devices[0].params, added);
    run(&mut session, "device.randomize", json!({ "track": 1, "device": 0, "seed": 5 })).unwrap();
    assert_eq!(session.project().channels[0].devices[0].params, params);
}

#[test]
fn the_randomizer_refuses_what_it_cannot_do() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "fm-synth" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    assert!(run(&mut session, "device.randomize", json!({ "track": 1, "device": 1 })).is_err());
    assert!(run(&mut session, "device.randomize", json!({ "track": 1, "device": 9 })).is_err());
    assert!(run(&mut session, "device.randomize", json!({ "track": 1, "device": 0, "seed": -1 })).is_err());
    assert!(run(&mut session, "device.randomize", json!({ "track": 1, "device": 0, "amount": 2 })).is_err());
}

/// `device.setPluginParamShown`: a plug-in parameter leaves its generated panel and comes back,
/// one undo step, keeping the device's values and automation; `device.showAllPluginParams` shows
/// every one again.
#[test]
fn plug_in_parameters_are_hidden_and_shown_in_its_panel() {
    let mut project = project_built();
    let mut verb = Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() });
    verb.params.push(DeviceParam::new("3", 0.5));
    verb.automation.push(AutomationLane::new("3"));
    project.channels[0].devices.push(verb);
    let mut session = Session::new(suhina_test_support::with_ids(project));
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let hidden = |s: &Session| s.project().channels[0].devices[0].hidden_params.clone();
    let hide = |session: &mut Session, param: &str| {
        run(
            session,
            "device.setPluginParamShown",
            json!({ "track": "Keys", "device": 0, "param": param, "shown": false }),
        )
    };
    hide(&mut session, "3").unwrap();
    hide(&mut session, "1").unwrap();
    assert_eq!(hidden(&session), [1, 3], "in id order");
    let verb = &session.project().channels[0].devices[0];
    assert!(verb.params.contains(&DeviceParam::new("3", 0.5)), "a hidden parameter keeps its value");
    assert!(verb.automation.iter().any(|lane| lane.param == "3"), "and its automation");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(hidden(&session), [3], "one undo step each");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(hidden(&session), [1, 3]);
    run(
        &mut session,
        "device.setPluginParamShown",
        json!({ "track": "Keys", "device": 0, "param": "3", "shown": true }),
    )
    .unwrap();
    assert_eq!(hidden(&session), [1], "shown again");
    let out = run(&mut session, "device.showAllPluginParams", json!({ "track": "Keys", "device": 0 })).unwrap();
    assert_eq!(out["shown"], 1);
    assert!(hidden(&session).is_empty());
    for bad in [
        json!({ "track": "Keys", "device": 0, "param": "1" }),
        json!({ "track": "Keys", "device": 0, "param": "x", "shown": false }),
        json!({ "track": "Keys", "device": 0, "param": "99999999999", "shown": false }),
        json!({ "track": "Keys", "device": 1, "param": "1", "shown": false }),
        json!({ "track": "Keys", "device": 9, "param": "1", "shown": false }),
    ] {
        assert!(run(&mut session, "device.setPluginParamShown", bad.clone()).is_err(), "{bad}");
    }
    assert!(run(&mut session, "device.showAllPluginParams", json!({ "track": "Keys", "device": 1 })).is_err());
}

/// `device.setPluginParamsShown`: several plug-in parameters leave the generated panel or come
/// back as one undo step.
#[test]
fn plug_in_parameters_are_hidden_and_shown_in_bulk() {
    let mut project = project_built();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    let mut session = Session::new(suhina_test_support::with_ids(project));
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let hidden = |s: &Session| s.project().channels[0].devices[0].hidden_params.clone();
    let out = run(
        &mut session,
        "device.setPluginParamsShown",
        json!({ "track": "Keys", "device": 0, "params": ["4", "1", "1"], "shown": false }),
    )
    .unwrap();
    assert_eq!(out["params"], json!([1, 4]), "each once, in id order");
    assert_eq!(hidden(&session), [1, 4]);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(hidden(&session).is_empty(), "one undo step for the lot");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(hidden(&session), [1, 4]);
    run(
        &mut session,
        "device.setPluginParamsShown",
        json!({ "track": "Keys", "device": 0, "params": ["1", "4"], "shown": true }),
    )
    .unwrap();
    assert!(hidden(&session).is_empty(), "shown again together");
    for bad in [
        json!({ "track": "Keys", "device": 0, "params": [], "shown": false }),
        json!({ "track": "Keys", "device": 0, "params": ["x"], "shown": false }),
        json!({ "track": "Keys", "device": 0, "params": ["1"] }),
        json!({ "track": "Keys", "device": 1, "params": ["1"], "shown": false }),
        json!({ "track": "Keys", "device": 9, "params": ["1"], "shown": false }),
    ] {
        assert!(run(&mut session, "device.setPluginParamsShown", bad.clone()).is_err(), "{bad}");
    }
}

/// Hiding and showing more than the old 4096-parameter cap works in one command and one undo
/// step, since a plug-in may list up to the protocol's 65,536 parameters (#1829).
#[test]
fn plug_in_parameters_hide_and_show_in_bulk_past_4096() {
    let mut project = project_built();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    let mut session = Session::new(suhina_test_support::with_ids(project));
    let ids: Vec<String> = (1..=4417).map(|id| id.to_string()).collect();
    let ids_text: Vec<&str> = ids.iter().map(String::as_str).collect();
    let hidden = |s: &Session| s.project().channels[0].devices[0].hidden_params.clone();
    let out = run(
        &mut session,
        "device.setPluginParamsShown",
        json!({ "track": 1, "device": 0, "params": ids_text, "shown": false }),
    )
    .unwrap();
    assert_eq!(out["params"].as_array().map(Vec::len), Some(4417), "every id is accepted");
    let stored = hidden(&session);
    assert_eq!(stored.len(), 4417);
    assert_eq!((stored.first(), stored.last()), (Some(&1), Some(&4417)));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(hidden(&session).is_empty(), "one undo step for all of them");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(hidden(&session).len(), 4417);
    run(
        &mut session,
        "device.setPluginParamsShown",
        json!({ "track": 1, "device": 0, "params": ids_text, "shown": true }),
    )
    .unwrap();
    assert!(hidden(&session).is_empty(), "shown again together");
}

/// `device.setPluginParamControl`: a plug-in parameter is drawn as a knob or a slider again, one
/// undo step, and a built-in or an unknown control is refused.
#[test]
fn plug_in_parameters_are_drawn_as_knobs_or_sliders() {
    let mut project = project_built();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    let mut session = Session::new(suhina_test_support::with_ids(project));
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let knobs = |s: &Session| s.project().channels[0].devices[0].knob_params.clone();
    let set = |session: &mut Session, param: &str, control: &str| {
        run(
            session,
            "device.setPluginParamControl",
            json!({ "track": "Keys", "device": 0, "param": param, "control": control }),
        )
    };
    let out = set(&mut session, "2", "knob").unwrap();
    assert_eq!((out["control"].clone(), knobs(&session)), (json!("knob"), vec![2]));
    set(&mut session, "1", "knob").unwrap();
    assert_eq!(knobs(&session), [1, 2], "in id order");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(knobs(&session), [2], "one undo step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(knobs(&session), [1, 2]);
    set(&mut session, "2", "slider").unwrap();
    assert_eq!(knobs(&session), [1], "a slider again");
    for bad in [
        json!({ "track": "Keys", "device": 0, "param": "1" }),
        json!({ "track": "Keys", "device": 0, "param": "x", "control": "knob" }),
        json!({ "track": "Keys", "device": 0, "param": "1", "control": "dial" }),
        json!({ "track": "Keys", "device": 1, "param": "1", "control": "knob" }),
        json!({ "track": "Keys", "device": 9, "param": "1", "control": "knob" }),
    ] {
        assert!(run(&mut session, "device.setPluginParamControl", bad.clone()).is_err(), "{bad}");
    }
}

/// A device's folded strip stays one however the device is copied or moved, a device inside a group
/// too, and an open device's copy is open.
#[test]
fn a_copy_of_a_folded_device_is_folded() {
    // Each device of the track, those in groups too, as "f" folded or "o" open, in chain order.
    let folds = |s: &Session, track: &str| -> String {
        let p = s.project();
        let id = p.tracks.iter().find(|t| t.name == track).unwrap().id;
        suhina_model::walk_devices(&p.channel_of_track(id).unwrap().devices)
            .into_iter()
            .map(|(_, d)| if p.collapsed_devices.contains(&d.id) { 'f' } else { 'o' })
            .collect()
    };
    // Keys: a folded utility and an open one; Bass empty.
    let start = || {
        let project = ProjectBuilder::new().midi_track(1, "Keys").midi_track(2, "Bass").build();
        let mut session = Session::new(project);
        for _ in 0..2 {
            run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
        }
        run(&mut session, "device.setCollapsed", json!({ "track": "Keys", "device": 0, "collapsed": true })).unwrap();
        assert_eq!(folds(&session, "Keys"), "fo");
        session
    };
    for (id, params, keys, bass) in [
        ("device.duplicate", json!({ "track": "Keys", "device": 0 }), "ffo", ""),
        ("device.duplicateMany", json!({ "track": "Keys", "devices": [0, 1] }), "fofo", ""),
        ("device.move", json!({ "track": "Keys", "device": 0, "to": 2 }), "of", ""),
        ("device.moveToTrack", json!({ "track": "Keys", "device": 0, "toTrack": "Bass" }), "o", "f"),
        ("device.moveToTrack", json!({ "track": "Keys", "device": 0, "toTrack": "Bass", "copy": true }), "fo", "f"),
        ("device.moveMany", json!({ "track": "Keys", "devices": [0, 1], "toTrack": "Bass", "copy": true }), "fo", "fo"),
    ] {
        let mut session = start();
        run(&mut session, id, params.clone()).unwrap();
        assert_eq!((folds(&session, "Keys").as_str(), folds(&session, "Bass").as_str()), (keys, bass), "{id} {params}");
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert_eq!((folds(&session, "Keys").as_str(), folds(&session, "Bass").as_str()), ("fo", ""), "{id}: one step");
    }

    // Copied, then opened or cut away: the paste is as the copy was.
    let mut session = start();
    run(&mut session, "device.copy", json!({ "track": "Keys", "devices": [0, 1] })).unwrap();
    run(&mut session, "device.setCollapsed", json!({ "track": "Keys", "device": 0, "collapsed": false })).unwrap();
    run(&mut session, "device.removeMany", json!({ "track": "Keys", "devices": [0, 1] })).unwrap();
    run(&mut session, "device.paste", json!({ "track": "Bass" })).unwrap();
    assert_eq!((folds(&session, "Keys").as_str(), folds(&session, "Bass").as_str()), ("", "fo"));

    // In a group: the group's copy, a branch's, and the whole track's.
    let mut session = start();
    run(&mut session, "device.group", json!({ "track": "Keys", "device": 0, "count": 2 })).unwrap();
    assert_eq!(folds(&session, "Keys"), "ofo");
    run(&mut session, "branch.duplicate", json!({ "track": "Keys", "device": 0, "branch": 0 })).unwrap();
    assert_eq!(folds(&session, "Keys"), "ofofo");
    run(&mut session, "device.duplicate", json!({ "track": "Keys", "device": 0 })).unwrap();
    assert_eq!(folds(&session, "Keys"), "ofofoofofo");
    let copied = |s: &Session| {
        let p = s.project();
        let last = p.tracks.iter().rfind(|t| t.name.starts_with("Keys")).unwrap().name.clone();
        assert_ne!(last, "Keys");
        folds(s, &last)
    };
    run(&mut session, "track.duplicate", json!({ "tracks": ["Keys"] })).unwrap();
    assert_eq!(copied(&session), "ofofoofofo");
    run(&mut session, "edit.undo", json!({})).unwrap();
    run(&mut session, "track.copy", json!({ "tracks": ["Keys"] })).unwrap();
    run(&mut session, "track.paste", json!({ "after": "Bass" })).unwrap();
    assert_eq!(copied(&session), "ofofoofofo");
}

/// A drum kit pad's copy has the pad's devices folded as they were.
#[test]
fn a_copied_pads_devices_are_folded_as_the_pads_were() {
    let mut project = ProjectBuilder::new().midi_track(1, "Kit").build();
    let mut pads: Vec<Branch> = (0..MAX_DRUM_PADS).map(|n| Branch::pad(format!("Pad {}", n + 1), n as u8)).collect();
    pads[3].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    project.channels.iter_mut().find(|c| c.id == ChannelId(1)).unwrap().devices = vec![Device::drum_kit("Kit", pads)];
    let mut session = Session::new(project);
    let folded = json!({ "track": "Kit", "device": "0/3/0", "collapsed": true });
    run(&mut session, "device.setCollapsed", folded).unwrap();
    run(&mut session, "pad.copy", json!({ "track": "Kit", "device": 0, "pad": 3, "to": 1 })).unwrap();
    let p = session.project();
    let kit = p.channel_of_track(TrackId(1)).unwrap().devices[0].as_group().unwrap();
    for pad in [1, 3] {
        assert!(p.collapsed_devices.contains(&kit.branches[pad].devices[0].id), "pad {pad}");
    }
    assert_eq!(p.collapsed_devices.len(), 2);
}

/// `device.setCollapsed` (#1082): a device folds to a strip and opens again, kept by its id in the
/// project's `collapsed_devices`, one undo step that leaves the device as it was; malformed
/// requests are refused.
#[test]
fn a_device_folds_to_a_strip_and_opens_again() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let devices = |s: &Session| s.project().channels.iter().flat_map(|c| &c.devices).cloned().collect::<Vec<_>>();
    let before = devices(&session);
    let second = before[1].id;
    let out =
        run(&mut session, "device.setCollapsed", json!({ "track": "Keys", "device": 1, "collapsed": true })).unwrap();
    assert_eq!(out["collapsed"], true);
    assert_eq!(session.project().collapsed_devices, [second]);
    assert_eq!(devices(&session), before, "the device itself is left as it was");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(session.project().collapsed_devices.is_empty(), "one undo step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project().collapsed_devices, [second]);
    // Folding it again keeps it once.
    run(&mut session, "device.setCollapsed", json!({ "track": "Keys", "device": 1, "collapsed": true })).unwrap();
    assert_eq!(session.project().collapsed_devices, [second]);
    run(&mut session, "device.setCollapsed", json!({ "track": "Keys", "device": 1, "collapsed": false })).unwrap();
    assert!(session.project().collapsed_devices.is_empty(), "open again");
    for bad in [
        json!({ "track": "Keys", "device": 1 }),
        json!({ "track": "Keys", "device": 1, "collapsed": "yes" }),
        json!({ "track": "Keys", "device": 9, "collapsed": true }),
        json!({ "track": "Nowhere", "device": 0, "collapsed": true }),
    ] {
        assert!(run(&mut session, "device.setCollapsed", bad.clone()).is_err(), "{bad}");
    }
}

/// `device.rename`: the panel's name changes, one undo step; an empty or too long name is refused;
/// a renamed plug-in is still found among the installed ones by the name it had.
#[test]
fn a_device_is_renamed_and_a_renamed_plug_in_is_still_found() {
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    let out = run(&mut session, "device.rename", json!({ "track": "Keys", "device": 0, "name": "  Source level  " }))
        .unwrap();
    assert_eq!(out["name"], "Source level");
    let name = |s: &Session| s.project().channels.iter().flat_map(|c| &c.devices).next().map(|d| d.name.clone());
    assert_eq!(name(&session).as_deref(), Some("Source level"));
    assert!(run(&mut session, "device.rename", json!({ "track": "Keys", "device": 0, "name": " " })).is_err());
    let long = "x".repeat(201);
    assert!(run(&mut session, "device.rename", json!({ "track": "Keys", "device": 0, "name": long })).is_err());
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(name(&session).as_deref(), Some("Utility"));
    // A built-in keeps no second name.
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert!(session.project().channels.iter().flat_map(|c| &c.devices).all(|d| d.extensions.0.is_empty()));

    // A plug-in saved by name only (its id is not installed) is found by that name after a rename.
    let mut catalog = Catalog::new();
    let verb = PluginInfo {
        path: std::path::PathBuf::from("Verb.vst3"),
        id: "ABCDEF0123456789ABCDEF0123456789".into(),
        name: "Verb".into(),
        vendor: "Vendor".into(),
        version: "1".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: false,
    };
    catalog.insert(verb.path.clone(), vec![verb]);
    let mut project = project();
    let keys = project.tracks[0].channel.unwrap();
    project.channel_mut(keys).unwrap().devices.push(Device::new("Verb", DeviceKind::Vst2 { id: 7, inputs: None }));
    let mut session = Session::new(project);
    for name in ["Long tail", "Hall"] {
        run(&mut session, "device.rename", json!({ "track": "Keys", "device": 0, "name": name })).unwrap();
        let device = &session.project().channel(keys).unwrap().devices[0];
        assert_eq!((device.name.as_str(), device.plugin_name()), (name, "Verb"));
        let found = suhina_session::device_plugin(&catalog, device).map(|(m, _)| m.plugin.name.clone());
        assert_eq!(found.as_deref(), Some("Verb"));
    }
    // Saved and opened again, it keeps both.
    let saved = suhina_project_file::from_json(&suhina_project_file::to_json(session.project())).unwrap();
    assert_eq!(saved.channel(keys).unwrap().devices[0].plugin_name(), "Verb");
}

/// `device.audition` reaches an EQ inside a device group too, through its group's number, its
/// branch and its place there (`MIXER_NESTED`), and the playing engine takes it (#1745).
#[test]
fn a_grouped_eq_is_auditioned() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "eq" })).unwrap();
    run(&mut session, "device.group", json!({ "track": "Keys", "device": 0 })).unwrap();
    let mut renderer = suhina_engine::Renderer::stopped(
        session.project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let heard = run(&mut session, "device.audition", json!({ "track": "Keys", "device": "0/0/0", "band": 3 }));
    assert_eq!(heard.unwrap()["band"], json!(3.0), "a grouped EQ is heard alone");
    // A level comes with the band, held to the EQ's range.
    let loud =
        run(&mut session, "device.audition", json!({ "track": "Keys", "device": "0/0/0", "band": 3, "level": 40 }));
    assert_eq!(loud.unwrap()["level"], json!(12.0), "held to +12 dB");
    // What it plays comes with the band too: its range, its detector or what it removes (#1746).
    let delta = run(
        &mut session,
        "device.audition",
        json!({ "track": "Keys", "device": "0/0/0", "band": 3, "listen": "delta" }),
    );
    assert_eq!(delta.unwrap()["listen"], json!("delta"));
    let wrong =
        run(&mut session, "device.audition", json!({ "track": "Keys", "device": "0/0/0", "band": 3, "listen": "all" }));
    assert!(wrong.is_err_and(|e| e.contains("range, detector or delta")));
    assert!(
        run(&mut session, "device.audition", json!({ "track": "Keys", "device": "0/0/0", "band": 3, "level": "loud" }))
            .is_err()
    );
    run(&mut session, "device.audition", json!({ "track": "Keys", "device": "0/0/0", "band": 0 })).unwrap();
    assert!(
        run(
            &mut session,
            "device.setParam",
            json!({ "track": "Keys", "device": "0/0/0", "param": "auditionLevel", "value": 3 })
        )
        .is_err(),
        "the level is never stored"
    );
    let mut block = [0.0f32; 2 * 256];
    renderer.process(&mut block);
    assert!(block.iter().all(|s| s.is_finite()));
}

/// `device.audition` owns the EQ's audition controls: none of them is offered as a switch a
/// controller's encoder may turn, while the EQ's own switches still are.
#[test]
fn an_eqs_audition_controls_are_not_controller_switches() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "eq" })).unwrap();
    let read = run(&mut session, "device.read", json!({ "track": "Keys", "device": 0 })).unwrap();
    let switches = read["switches"].as_array().unwrap_or_else(|| panic!("the switches: {read}"));
    for name in ["audition", "auditionKind"] {
        assert!(!switches.iter().any(|s| s == name), "{name} is not a switch: {switches:?}");
    }
    assert!(!switches.is_empty(), "the EQ still offers its own switches: {switches:?}");
}

/// `device.audition` reaches only the engine: the project keeps no audition value, so nothing is
/// saved or undone; `device.setParam` cannot store one either (docs/spec/eq.md › Audition).
#[test]
fn an_eqs_audition_is_never_stored() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "eq" })).unwrap();
    let err = run(&mut session, "device.audition", json!({ "track": "Keys", "device": 0, "band": 3 })).unwrap_err();
    assert!(err.contains("no audio engine"), "without a player it is refused, as every transport command: {err}");
    let devices = run(&mut session, "track.devices", json!({ "track": "Keys" })).unwrap();
    let audition =
        devices[0]["params"].as_array().unwrap().iter().find(|p| p["id"] == "audition").map(|p| p["value"].clone());
    assert!(audition.is_none() || audition == Some(json!(0.0)), "the project holds no audition: {audition:?}");
    for param in ["audition", "auditionKind"] {
        assert!(
            run(&mut session, "device.setParam", json!({ "track": "Keys", "device": 0, "param": param, "value": 2 }))
                .is_err(),
            "{param} is never stored"
        );
    }
    assert!(
        run(
            &mut session,
            "device.setAutomation",
            json!({ "track": "Keys", "device": 0, "param": "audition", "points": [[0, 3], [4, 0]] })
        )
        .is_err(),
        "audition has no lane"
    );
    assert!(run(&mut session, "device.audition", json!({ "track": "Keys", "device": 0, "band": 25 })).is_err());
    assert!(run(&mut session, "device.audition", json!({ "track": "Keys", "device": 0, "band": 1.5 })).is_err());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "utility" })).unwrap();
    assert!(run(&mut session, "device.audition", json!({ "track": "Keys", "device": 1, "band": 1 })).is_err());
}

/// The EQ's spectral way and resolution are stored like any value, and have no lane: they set the
/// delay, which the engine reads when it builds (#1746).
#[test]
fn an_eqs_spectral_way_is_stored_and_has_no_lane() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "eq" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": "Keys", "device": 0, "param": "spectralWay", "value": 1 }))
        .unwrap();
    let stored = |session: &Session, id: &str| {
        let keys = session.project().tracks.iter().find(|t| t.name == "Keys").and_then(|t| t.channel);
        let channel = session.project().channels.iter().find(|c| Some(c.id) == keys).unwrap();
        channel.devices[0].params.iter().find(|p| p.id == id).map(|p| p.value)
    };
    assert_eq!(stored(&session, "spectralWay"), Some(1.0));
    for param in ["spectralWay", "spectralResolution"] {
        let refused = run(
            &mut session,
            "device.setAutomation",
            json!({ "track": "Keys", "device": 0, "param": param, "points": [[0, 0], [4, 2]] }),
        );
        assert!(refused.is_err_and(|e| e.contains("cannot be automated")), "{param} has no lane");
    }
}

/// A Bus Compressor's oversampling sets its 31 frames of delay, so it is stored like a value but
/// cannot have an automation lane; changing it takes a new graph, whose compensation follows.
#[test]
fn a_bus_compressors_oversampling_is_stored_and_has_no_lane() {
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": "Keys", "id": "bus-compressor" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": "Keys", "device": 0, "param": "oversample", "value": 1 }))
        .unwrap();
    let keys = session.project().tracks.iter().find(|t| t.name == "Keys").and_then(|t| t.channel);
    let channel = session.project().channels.iter().find(|c| Some(c.id) == keys).unwrap();
    let stored = channel.devices[0].params.iter().find(|p| p.id == "oversample").map(|p| p.value);
    assert_eq!(stored, Some(1.0));
    let refused = run(
        &mut session,
        "device.setAutomation",
        json!({ "track": "Keys", "device": 0, "param": "oversample", "points": [[0, 0], [4, 1]] }),
    );
    assert!(refused.as_ref().is_err_and(|e| e.contains("cannot be automated")), "{refused:?}");

    let mut renderer = suhina_engine::Renderer::stopped(
        session.project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    assert_eq!(renderer.latency(), 31, "stored oversampling starts at its delay");
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    run(&mut session, "device.setParam", json!({ "track": "Keys", "device": 0, "param": "oversample", "value": 0 }))
        .unwrap();
    let mut out = vec![0.0f32; 256 * 2];
    for _ in 0..8 {
        renderer.process(&mut out);
    }
    assert_eq!(renderer.latency(), 0, "the new graph has no oversampling delay");
    run(&mut session, "device.setParam", json!({ "track": "Keys", "device": 0, "param": "oversample", "value": 1 }))
        .unwrap();
    for _ in 0..8 {
        renderer.process(&mut out);
    }
    assert_eq!(renderer.latency(), 31, "turning it back on compensates the graph again");
}

#[test]
fn a_stored_oversample_lane_does_not_change_the_renderers_latency() {
    let mut p = project();
    let mut device = Device::new("Bus Compressor", DeviceKind::Builtin("bus-compressor".into()));
    let mut lane = AutomationLane::new("oversample");
    lane.insert(AutomationPoint::new(0.0, 1.0));
    device.automation.push(lane);
    p.channels[0].devices.push(device);
    let renderer =
        suhina_engine::Renderer::stopped(&p, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    assert_eq!(renderer.latency(), 0, "an existing oversample lane must not play");
}

#[test]
fn faust_effects_load_into_tracks_with_their_source() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    let added = run(&mut session, "device.addFaust", json!({ "track": 1, "path": path })).unwrap();
    assert_eq!(added["name"], "gain");
    assert_eq!(session.project().channels[0].devices[0].kind, DeviceKind::Faust { path: path.display().to_string() });
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert_eq!(listed[0]["kind"], "faust");
    let created = run(&mut session, "track.add", json!({ "faust": path.display().to_string() })).unwrap();
    assert_eq!(created["kind"], "audio");
    assert_eq!(created["device"]["kind"], "faust");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn collect_and_save_copies_a_faust_source_into_the_project() {
    let root = std::env::temp_dir().join(format!("suhina-test-{}-faust-collect", std::process::id()));
    let outside = root.join("outside");
    let project_folder = root.join("project");
    std::fs::create_dir_all(&outside).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(&project_folder).unwrap_or_else(|e| panic!("{e}"));
    let source = outside.join("gain.dsp");
    std::fs::write(&source, "process = _ * 0.5;\n").unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    run(&mut session, "device.addFaust", json!({ "track": 1, "path": source })).unwrap();
    let collected = run(&mut session, "project.collect", json!({ "folder": project_folder })).unwrap();
    let copy = project_folder.join("Samples").join("Collected").join("gain.dsp");
    assert_eq!(collected["devices"], json!([copy.display().to_string()]));
    assert!(copy.is_file(), "the source is in the project folder");
    assert_eq!(session.project().channels[0].devices[0].kind, DeviceKind::Faust { path: copy.display().to_string() });
    let saved = session.save(&project_folder.join("song.suhina"), false).unwrap();
    let reread = suhina_project_file::read_file(&saved).unwrap();
    assert_eq!(
        reread.channels[0].devices[0].kind,
        DeviceKind::Faust { path: "Samples/Collected/gain.dsp".into() },
        "the saved project names the source inside its folder"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn collect_refuses_a_faust_path_that_is_not_a_dsp() {
    let root = std::env::temp_dir().join(format!("suhina-test-{}-faust-collect-ext", std::process::id()));
    let outside = root.join("outside");
    let project_folder = root.join("project");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&project_folder).unwrap();
    let source = outside.join("model.bin");
    std::fs::write(&source, b"not a dsp").unwrap();
    let mut project = project();
    project.channels[0].devices.push(Device::new("Not DSP", DeviceKind::Faust { path: source.display().to_string() }));
    let mut session = Session::new(project);
    let error = run(&mut session, "project.collect", json!({ "folder": project_folder })).unwrap_err();
    assert!(error.contains(".dsp"), "{error:?}");
    assert!(!project_folder.join("Samples").join("Collected").join("model.bin").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn collect_refuses_a_relative_faust_path_that_leaves_the_folder() {
    let root = std::env::temp_dir().join(format!("suhina-test-{}-faust-collect-parent", std::process::id()));
    let project_folder = root.join("project");
    std::fs::create_dir_all(&project_folder).unwrap();
    std::fs::write(root.join("secret.dsp"), "process = _;\n").unwrap();
    let mut project = project();
    project.channels[0].devices.push(Device::new("Outside", DeviceKind::Faust { path: "../secret.dsp".into() }));
    let mut session = Session::new(project);
    let error = run(&mut session, "project.collect", json!({ "folder": project_folder })).unwrap_err();
    assert!(error.contains("inside the project folder"), "{error:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_relative_faust_source_reports_the_device_missing() {
    let mut project = project();
    project.channels[0].devices.push(Device::new("Outside", DeviceKind::Faust { path: "../secret.dsp".into() }));
    let mut session = Session::new(project);
    let error = run(&mut session, "device.faustSource", json!({ "track": 1, "device": 0 })).unwrap_err();
    assert!(error.contains("source path is relative"), "{error}");
}

#[test]
fn collect_refuses_a_faust_source_over_one_mib() {
    let root = std::env::temp_dir().join(format!("suhina-test-{}-faust-collect-big", std::process::id()));
    let outside = root.join("outside");
    let project_folder = root.join("project");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&project_folder).unwrap();
    let source = outside.join("big.dsp");
    std::fs::write(&source, vec![b' '; 1024 * 1024 + 1]).unwrap();
    let mut project = project();
    project.channels[0].devices.push(Device::new("Big", DeviceKind::Faust { path: source.display().to_string() }));
    let mut session = Session::new(project);
    let error = run(&mut session, "project.collect", json!({ "folder": project_folder })).unwrap_err();
    assert!(error.contains("1 MiB"), "{error:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_source_save_clears_every_device_that_names_the_same_file() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-shared", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap();
    let mut project = project();
    for _ in 0..2 {
        project.channels[0].devices.push(Device {
            state: Some(vec![1, 2, 3].into()),
            ..Device::new("Gain", DeviceKind::Faust { path: path.display().to_string() })
        });
    }
    let mut session = Session::new(project);
    run(
        &mut session,
        "device.setFaustSource",
        json!({
            "track": 1, "device": 0, "source": "process = _ * 0.25;\n"
        }),
    )
    .unwrap();
    assert!(
        session.project().channels[0].devices.iter().all(|device| device.state.is_none()),
        "both devices lose the state of the old text"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "process = _ * 0.25;\n");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_faust_instrument_goes_after_midi_effects_and_needs_a_midi_track() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-synth", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let path = folder.join("synth.dsp");
    std::fs::write(
        &path,
        "declare role \"instrument\";\n\
         freq = hslider(\"freq\", 440, 20, 20000, 0.01);\n\
         gate = button(\"gate\");\n\
         process = gate * 0.5 + freq * 1e-9;\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch" })).unwrap();
    let added = run(&mut session, "device.addFaust", json!({ "track": 1, "path": path })).unwrap();
    assert_eq!(added["instrument"], true);
    assert_eq!(added["device"], 1, "an instrument follows the MIDI effects");
    assert!(session.project().channels[0].devices[1].instrument);
    let created = run(&mut session, "track.add", json!({ "faust": path.display().to_string() })).unwrap();
    assert_eq!(created["kind"], "midi");
    assert_eq!(created["device"]["instrument"], true);

    let audio = suhina_test_support::ProjectBuilder::new().audio_track(1, "Audio").build_without_ids();
    let mut audio = Session::new(suhina_test_support::with_ids(audio));
    assert!(
        run(&mut audio, "device.addFaust", json!({ "track": 1, "path": path })).is_err(),
        "an instrument cannot go on an audio track"
    );
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_faust_source_reads_and_writes_and_its_role_stays() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-source", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    run(&mut session, "device.addFaust", json!({ "track": 1, "path": path })).unwrap();
    let read = run(&mut session, "device.faustSource", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(read["path"], path.display().to_string());
    assert_eq!(read["source"], "process = _ * 0.5;\n");
    assert_eq!(read["metadata"]["role"], "effect");
    let id = read["id"].as_u64().unwrap_or_else(|| panic!("the source names its device id"));
    let written = "process = _ * 0.25;\n";
    run(&mut session, "device.setFaustSource", json!({ "track": 1, "device": 0, "id": id, "source": written }))
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), written);
    let same =
        run(&mut session, "device.setFaustSource", json!({ "track": 1, "device": 0, "id": id, "source": written }))
            .unwrap();
    assert_eq!(
        (same["saved"].as_bool(), same["restarted"].as_bool(), same["unchanged"].as_bool()),
        (Some(false), Some(false), Some(true))
    );
    assert!(
        run(
            &mut session,
            "device.setFaustSource",
            json!({ "track": 1, "device": 0, "id": id + 1, "source": written }),
        )
        .is_err(),
        "a stale editor cannot write a device that took the old device's place"
    );
    let role = "declare role \"instrument\";\nprocess = _ * 0.25;\n";
    assert!(
        run(&mut session, "device.setFaustSource", json!({ "track": 1, "device": 0, "id": id, "source": role }),)
            .is_err(),
        "a role change is refused"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), written, "the refused text is not written");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_faust_source_declares_its_name_author_version_license_and_description() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-metadata", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let path = folder.join("ember.dsp");
    std::fs::write(
        &path,
        "declare  name \"Ember Poly\";\n\
         declare\tauthor \"A person\";\n\
         declare version \"1.0.0\";\n\
         declare license \"MIT\";\n\
         declare copyright \"(c) A person\";\n\
         declare description \"A two-oscillator polysynth.\";\n\
         declare  role \"instrument\";\n\
         freq = hslider(\"freq\", 440, 20, 20000, 0.01);\n\
         gate = button(\"gate\");\n\
         process = gate * 0.5 + freq * 1e-9;\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(project());
    let added = run(&mut session, "device.addFaust", json!({ "track": 1, "path": path })).unwrap();
    assert_eq!(added["name"], "Ember Poly", "the declared name names the device");
    assert_eq!(added["instrument"], true);
    let read = run(&mut session, "device.faustSource", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(read["name"], "Ember Poly");
    assert_eq!(read["metadata"]["name"], "Ember Poly");
    assert_eq!(read["metadata"]["author"], "A person");
    assert_eq!(read["metadata"]["version"], "1.0.0");
    assert_eq!(read["metadata"]["license"], "MIT");
    assert_eq!(read["metadata"]["copyright"], "(c) A person");
    assert_eq!(read["metadata"]["description"], "A two-oscillator polysynth.");
    assert_eq!(read["metadata"]["role"], "instrument");
    let created = run(&mut session, "track.add", json!({ "faust": path.display().to_string() })).unwrap();
    assert_eq!(created["kind"], "midi", "a declared instrument makes a MIDI track");
    assert_eq!(created["device"]["instrument"], true);
    assert_eq!(created["device"]["name"], "Ember Poly");
    let _ = std::fs::remove_dir_all(folder);
}
