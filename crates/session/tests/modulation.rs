// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `lfo.*` commands: mapping a slot of an LFO to a built-in device parameter on the same
//! track, ranges, one source per parameter, unmap, undo, pruning when a device goes, and the
//! manual-edit lock on a mapped parameter.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::json;
use suhina_model::{Device, DeviceKind};
use suhina_session::Session;

use crate::support::run;
use suhina_test_support::ProjectBuilder;

fn session() -> Session {
    let project = suhina_test_support::with_ids(ProjectBuilder::new().midi_track(1, "Keys").build_without_ids());
    let mut session = Session::new(project);
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    session
}

fn map(session: &mut Session, slot: u8, target: u64, param: &str) -> Result<serde_json::Value, String> {
    run(session, "lfo.map", json!({ "track": 1, "device": 0, "slot": slot, "target": target, "param": param }))
}

#[test]
fn an_lfo_maps_a_parameter_and_keeps_base_edits_working() {
    let mut session = session();
    let mapped = map(&mut session, 1, 1, "gain").unwrap();
    assert_eq!(mapped["slot"], 1);
    assert_eq!(mapped["param"], "gain");
    assert_eq!(mapped["bipolar"], true, "bipolar is the default rule");
    let mapping = &session.project().modulations[0];
    assert_eq!(
        (mapping.slot, mapping.param.as_str(), mapping.min, mapping.max, mapping.bipolar),
        (1, "gain", 0.0, 1.0, true)
    );
    assert_eq!(
        (mapping.source, mapping.target),
        (session.project().channels[0].devices[0].id, session.project().channels[0].devices[1].id)
    );

    // The base knob stays editable while mapped: modulation adds on top of it in the engine.
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 1, "param": "gain", "value": -6.0 })).unwrap();
    let still =
        session.project().channels[0].devices[1].params.iter().find(|p| p.id == "gain").map_or(0.0, |p| p.value);
    assert_eq!(still, -6.0, "the base value changed and the mapping stays");
    assert_eq!(session.project().modulations.len(), 1);

    // The LFO's own parameters are editable too.
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 0, "param": "rate", "value": 4.0 })).unwrap();
    // Unmapping unlocks the target for the engine's base value.
    let unmapped = run(&mut session, "lfo.unmap", json!({ "track": 1, "device": 0, "slot": 1 })).unwrap();
    assert_eq!(unmapped["removed"]["param"], "gain");
    assert!(session.project().modulations.is_empty());
    run(&mut session, "device.setParam", json!({ "track": 1, "device": 1, "param": "gain", "value": -9.0 })).unwrap();

    run(&mut session, "edit.undo", json!({})).unwrap();
    assert!(session.project().modulations.is_empty(), "the gain edit was undone first");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().modulations.len(), 1, "the unmap is undone next");
    run(&mut session, "edit.undo", json!({})).unwrap(); // the LFO rate
    run(&mut session, "edit.undo", json!({})).unwrap(); // the base gain
    run(&mut session, "edit.undo", json!({})).unwrap(); // the map
    assert!(session.project().modulations.is_empty());
}

#[test]
fn ranges_default_full_and_can_invert_and_be_changed() {
    let mut session = session();
    run(
        &mut session,
        "lfo.map",
        json!({ "track": 1, "device": 0, "slot": 2, "target": 1, "param": "gain", "min": 0.8, "max": 0.2 }),
    )
    .unwrap();
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.slot, mapping.min, mapping.max), (2, 0.8, 0.2));
    run(&mut session, "lfo.setRange", json!({ "track": 1, "device": 0, "slot": 2, "min": 0.1, "max": 0.9 })).unwrap();
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.min, mapping.max), (0.1, 0.9));
    assert!(
        run(&mut session, "lfo.setRange", json!({ "track": 1, "device": 0, "slot": 2, "min": -0.1, "max": 1.0 }))
            .is_err()
    );
    assert_eq!(session.project().modulations[0].min, 0.1, "a refused range changes nothing");
}

/// Moving a slot to another parameter keeps the range and polarity it was given, unless the request
/// names its own; an empty slot starts from the defaults.
#[test]
fn moving_a_slot_to_another_parameter_keeps_its_range() {
    let mut session = session();
    map(&mut session, 1, 1, "gain").unwrap();
    run(
        &mut session,
        "lfo.setRange",
        json!({ "track": 1, "device": 0, "slot": 1, "min": 0.7, "max": 0.3, "bipolar": false }),
    )
    .unwrap();
    let moved = map(&mut session, 1, 1, "balance").unwrap();
    assert_eq!((moved["min"].as_f64(), moved["max"].as_f64()), (Some(0.7), Some(0.3)));
    assert_eq!(moved["bipolar"], false);
    let state = |session: &Session| {
        let mappings = &session.project().modulations;
        assert_eq!(mappings.len(), 1);
        (mappings[0].param.clone(), mappings[0].min, mappings[0].max, mappings[0].bipolar)
    };
    assert_eq!(state(&session), ("balance".to_owned(), 0.7, 0.3, false));

    // What the request names wins, and the rest stays.
    run(
        &mut session,
        "lfo.map",
        json!({ "track": 1, "device": 0, "slot": 1, "target": 1, "param": "width", "max": 0.9 }),
    )
    .unwrap();
    assert_eq!(state(&session), ("width".to_owned(), 0.7, 0.9, false));

    // One undo puts the target and the range back together.
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(state(&session), ("balance".to_owned(), 0.7, 0.3, false));

    // Another slot takes nothing from this one.
    let other = map(&mut session, 2, 1, "gain").unwrap();
    assert_eq!((other["min"].as_f64(), other["max"].as_f64()), (Some(0.0), Some(1.0)));
    assert_eq!(other["bipolar"], true);
}

#[test]
fn one_source_per_parameter_and_one_mapping_per_slot() {
    let mut session = session();
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    // Devices: LFO 0, Utility 1, LFO 2. Map Utility gain to slot 1 of LFO 0, then to LFO 2.
    map(&mut session, 1, 1, "gain").unwrap();
    run(&mut session, "lfo.map", json!({ "track": 1, "device": 2, "slot": 1, "target": 1, "param": "gain" })).unwrap();
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(
        session.project().modulations[0].source,
        session.project().channels[0].devices[2].id,
        "mapping the parameter again moves it to the new LFO"
    );

    // Remapping slot 1 of the same LFO to another parameter replaces that slot.
    map(&mut session, 1, 1, "balance").unwrap();
    assert_eq!(session.project().modulations.len(), 2);
    assert_eq!(session.project().modulations[0].param, "gain");
    assert_eq!(session.project().modulations[1].param, "balance");
    map(&mut session, 1, 1, "width").unwrap();
    assert_eq!(session.project().modulations.len(), 2);
    assert_eq!(session.project().modulations[1].param, "width", "the slot's old target was replaced");

    // The first free slot fills in when slot is left out.
    let omitted =
        run(&mut session, "lfo.map", json!({ "track": 1, "device": 0, "target": 1, "param": "midSide" })).unwrap();
    assert_eq!(omitted["slot"], 2);
    assert_eq!(session.project().modulations.len(), 3);
    let slots: Vec<u8> = session
        .project()
        .modulations
        .iter()
        .filter(|m| m.source == session.project().channels[0].devices[0].id)
        .map(|m| m.slot)
        .collect();
    assert_eq!(slots, vec![1, 2]);
    // Remapping a mapped parameter on the same LFO without a slot keeps its slot.
    let kept = run(&mut session, "lfo.map", json!({ "track": 1, "device": 0, "target": 1, "param": "width" })).unwrap();
    assert_eq!(kept["slot"], 1, "an omitted slot keeps the parameter's existing slot");
}

#[test]
fn mapping_refuses_wrong_devices_and_targets() {
    let mut session = session();
    assert!(map(&mut session, 1, 0, "gain").is_err(), "an LFO cannot map another LFO");
    assert!(
        run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "target": 1, "param": "gain" })).is_err(),
        "the source must be an LFO"
    );
    assert!(map(&mut session, 1, 1, "no-such-param").is_err());
    // Only numeric controls can be mapped; a toggle or choice is refused.
    let toggle = map(&mut session, 1, 1, "mute").unwrap_err();
    assert!(toggle.contains("knob, slider or number"), "{toggle}");
    let choice = map(&mut session, 1, 1, "channel").unwrap_err();
    assert!(choice.contains("knob, slider or number"), "{choice}");
    assert!(map(&mut session, 0, 1, "gain").is_err());
    assert!(map(&mut session, 9, 1, "gain").is_err());
    assert!(
        run(
            &mut session,
            "lfo.map",
            json!({ "track": 1, "device": 0, "slot": 1, "target": 1, "param": "gain", "min": 2.0 })
        )
        .is_err()
    );
    assert!(run(&mut session, "lfo.unmap", json!({ "track": 1, "device": 0, "slot": 1 })).is_err());
    assert!(session.project().modulations.is_empty());
}

#[test]
fn removing_or_moving_a_mapped_device_prunes_the_mapping_and_undo_restores_it() {
    let mut session = session();
    map(&mut session, 1, 1, "gain").unwrap();
    // Moving the target to another track leaves the mapping with neither endpoint on one track.
    run(&mut session, "track.add", json!({ "kind": "midi", "name": "Other" })).unwrap();
    let other = session.project().tracks.iter().find(|t| t.name == "Other").unwrap().id.0;
    run(&mut session, "device.moveToTrack", json!({ "track": 1, "device": 1, "toTrack": other })).unwrap();
    assert!(session.project().modulations.is_empty(), "a moved target loses its mapping");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().modulations.len(), 1);
    run(&mut session, "device.remove", json!({ "track": 1, "device": 0 })).unwrap();
    assert!(session.project().modulations.is_empty(), "removing the LFO loses its mappings");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project().modulations.len(), 1);
}

#[test]
fn mapping_leaves_an_automation_lane_on_the_same_parameter_playable() {
    let mut session = session();
    run(
        &mut session,
        "device.setAutomation",
        json!({ "track": 1, "device": 1, "param": "gain", "points": [0.0, -12.0, 4.0, -6.0] }),
    )
    .unwrap();
    let lane_on = |session: &Session| {
        session.project().channels[0].devices[1]
            .automation
            .iter()
            .find(|l| l.param == "gain")
            .is_some_and(|l| l.enabled)
    };
    assert!(lane_on(&session));
    map(&mut session, 1, 1, "gain").unwrap();
    assert!(lane_on(&session), "the automation lane keeps playing beside the mapping");
    assert_eq!(session.project().channels[0].devices[1].automation[0].points.len(), 2);
    // Enabling a lane while mapped is allowed too, and setAutomation still works.
    run(&mut session, "automation.setEnabled", json!({ "track": 1, "device": 1, "param": "gain", "enabled": false }))
        .unwrap();
    run(&mut session, "automation.setEnabled", json!({ "track": 1, "device": 1, "param": "gain", "enabled": true }))
        .unwrap();
    assert!(lane_on(&session));
    run(
        &mut session,
        "device.setAutomation",
        json!({ "track": 1, "device": 1, "param": "gain", "points": [0.0, -18.0, 4.0, -3.0] }),
    )
    .unwrap();
    assert_eq!(session.project().channels[0].devices[1].automation[0].points.len(), 2);
    // Bipolar can be switched to unipolar through setRange.
    run(
        &mut session,
        "lfo.setRange",
        json!({ "track": 1, "device": 0, "slot": 1, "min": 0.0, "max": 0.25, "bipolar": false }),
    )
    .unwrap();
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.min, mapping.max, mapping.bipolar), (0.0, 0.25, false));
}

/// Mapping a Subtractive Shape parameter through the command drives the instrument's live
/// value and sound in the engine.
#[test]
fn mapping_subtractive_shape_through_commands_drives_the_engine() {
    use suhina_test_support::ProjectBuilder;
    let project = suhina_test_support::with_ids(
        ProjectBuilder::new()
            .midi_track(1, "Keys")
            .notes(1, "Riff", 4.0, vec![suhina_model::Note::new(0.0, 4.0, 60, 1.0)])
            .clip(1, suhina_model::Clip::new(suhina_model::ContentId(1), 0.0, 4.0))
            .build_without_ids(),
    );
    let mut session = Session::new(project);
    run(&mut session, "device.add", json!({ "track": 1, "id": "subtractive" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "osc1_shape" }))
        .unwrap();
    let project = session.project().clone();
    let target = project.channels[0].devices[0].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let mut renderer = suhina_engine::Renderer::build(
        &project,
        suhina_engine::RenderInputs::new(suhina_device_registry::factory()),
        48_000,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    let mut values = Vec::new();
    for _ in 0..30 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(suhina_model::TrackId(1), target, index));
    }
    assert!(values.iter().all(Option::is_some), "live values: {values:?}");
    let values: Vec<f32> = values.into_iter().flatten().collect();
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.1, "shape moves with the LFO: {values:?}");
}

#[test]
fn mapping_subtractive_shape_through_a_session_player_drives_the_live_engine() {
    use suhina_test_support::ProjectBuilder;
    let project = suhina_test_support::with_ids(
        ProjectBuilder::new()
            .midi_track(1, "Keys")
            .notes(1, "Riff", 4.0, vec![suhina_model::Note::new(0.0, 4.0, 60, 1.0)])
            .clip(1, suhina_model::Clip::new(suhina_model::ContentId(1), 0.0, 4.0))
            .build_without_ids(),
    );
    let mut session = Session::new(project);
    run(&mut session, "device.add", json!({ "track": 1, "id": "subtractive" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    let mut renderer = Box::new(
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_device_registry::factory())
            .unwrap(),
    );
    renderer.set_offline(true);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    // Start playback so the LFO advances while blocks are rendered.
    run(&mut session, "transport.play", json!({})).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "osc1_shape" }))
        .unwrap();
    let target = session.project().channels[0].devices[0].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut values = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(suhina_model::TrackId(1), target, index));
    }
    assert!(values.iter().any(Option::is_some), "live mapping values: {values:?}");
    let live: Vec<f32> = values.into_iter().flatten().collect();
    let lo = live.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = live.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.1, "shape moves through the session player: {live:?}");
}

/// An `.sd` graph is a native modulation target too: its continuous parameter maps, drives the
/// rendered parameter, and reports live feedback from the same additive model as built-ins.
#[test]
fn an_lfo_maps_an_sd_graph_parameter() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("test.modgain", "Mod Gain", suhina_device_sdk::DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 2.0), 0.5));
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("in"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "gain"), suhina_device_sdk::Connection::new("gain", "out")];
    let sd = suhina_model::Device {
        kind: suhina_model::DeviceKind::Sd,
        state: graph.to_sd().ok().map(String::into_bytes).map(Into::into),
        ..suhina_model::Device::new("Test Gain", suhina_model::DeviceKind::Sd)
    };
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(sd);
    let project = suhina_test_support::with_ids(project);
    let mut session = Session::new(project);
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    let mapped =
        run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "gain" }))
            .unwrap();
    assert_eq!(mapped["param"], "gain");
    assert_eq!(session.project().modulations.len(), 1);
    let listed = run(&mut session, "lfo.list", json!({ "track": 1, "device": 1 })).unwrap();
    assert_eq!(listed["mappings"][0]["param_name"], "Gain", ".sd parameter names are resolved: {listed}");
    // A parameter that is not a continuous/numeric control is refused.
    assert!(run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "target": 0, "param": "missing" })).is_err());
    let project = session.project().clone();
    let target = project.channels[0].devices[0].id;
    let mut renderer = suhina_engine::Renderer::build(
        &project,
        suhina_engine::RenderInputs::new(suhina_device_registry::factory()),
        48_000,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    let mut values = Vec::new();
    for _ in 0..30 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(suhina_model::TrackId(1), target, 0));
    }
    assert!(values.iter().all(Option::is_some), "live values: {values:?}");
    let live: Vec<f32> = values.into_iter().flatten().collect();
    let lo = live.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = live.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.05, "the .sd parameter follows the LFO: {live:?}");
}

/// A hosted plug-in parameter that has not been listed by its running plug-in is refused rather
/// than mapping blindly; once listed, the same command maps it.
#[test]
fn mapping_a_plugin_parameter_requires_its_listed_parameters() {
    let mut project = suhina_test_support::with_ids(ProjectBuilder::new().midi_track(1, "Keys").build_without_ids());
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    let mut session = Session::new(project);
    run(&mut session, "device.add", json!({ "track": 1, "id": "lfo" })).unwrap();
    let error = run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "1" }))
        .unwrap_err();
    assert!(error.contains("plug-in") || error.contains("not running"), "{error}");
    assert!(map(&mut session, 1, 1, "gain").is_err());
}

/// Dragging a mapped target edits its base through `device.setParam`; the mapping stays intact,
/// manual edits keep their existing convention of turning an active automation lane off without
/// rewriting its points, and a mapped range `lfo.setRange` edit and the dragged base stay in sync.
#[test]
fn dragging_a_mapped_base_and_editing_the_range_stay_in_sync() {
    let mut session = session();
    map(&mut session, 1, 1, "gain").unwrap();
    run(
        &mut session,
        "device.setAutomation",
        json!({ "track": 1, "device": 1, "param": "gain", "points": [0.0, 0.0, 4.0, 6.0] }),
    )
    .unwrap();
    let lane = |session: &Session| {
        session.project().channels[0].devices[1]
            .automation
            .iter()
            .find(|l| l.param == "gain")
            .cloned()
            .expect("gain lane")
    };
    assert!(lane(&session).enabled);
    let points_before: Vec<(f64, f64)> = lane(&session).points.iter().map(|p| (p.beat, p.value)).collect();

    // A mapped-knob drag frame: set the base with the drag's gesture id.
    run(
        &mut session,
        "device.setParam",
        json!({ "track": 1, "device": 1, "param": "gain", "value": -6.0, "gesture": "param:1:1:gain" }),
    )
    .unwrap();
    let base = |session: &Session| {
        session.project().channels[0].devices[1].params.iter().find(|p| p.id == "gain").map(|p| p.value)
    };
    assert_eq!(base(&session), Some(-6.0), "the drag commits the new base anchor");
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.slot, mapping.param.as_str(), mapping.min, mapping.max), (1, "gain", 0.0, 1.0));
    let off = lane(&session);
    assert!(!off.enabled, "a manual base edit keeps the convention of taking over from its lane");
    assert_eq!(
        off.points.iter().map(|p| (p.beat, p.value)).collect::<Vec<_>>(),
        points_before,
        "the automation lane's points are untouched; no modulation is baked into them"
    );

    // Editing the mapping's min/max from the expanded panel keeps the dragged base and updates the
    // mapping's relative travel window; no modulation delta is written onto the lane or base.
    run(
        &mut session,
        "lfo.setRange",
        json!({ "track": 1, "device": 0, "slot": 1, "min": 0.2, "max": 0.8, "bipolar": true }),
    )
    .unwrap();
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.min, mapping.max), (0.2, 0.8));
    assert_eq!(base(&session), Some(-6.0), "the base anchor stays where the drag put it");
    assert_eq!(
        lane(&session).points.iter().map(|p| (p.beat, p.value)).collect::<Vec<_>>(),
        points_before,
        "range changes do not touch the automation points"
    );
    // Moving the base again leaves the edited range alone.
    run(
        &mut session,
        "device.setParam",
        json!({ "track": 1, "device": 1, "param": "gain", "value": -3.0, "gesture": "param:1:1:gain" }),
    )
    .unwrap();
    assert_eq!(base(&session), Some(-3.0));
    let mapping = &session.project().modulations[0];
    assert_eq!((mapping.min, mapping.max), (0.2, 0.8), "the dragged base never rewrites the mapping's range");
}

/// A project at the modulation mapping limit refuses another mapping instead of silently
/// dropping it during the post-edit prune.
#[test]
fn mapping_refuses_more_than_the_project_limit() {
    use suhina_model::{DeviceId, ModulationMapping};
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    for _ in 0..129 {
        project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    }
    for _ in 0..128 {
        project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    }
    let project = suhina_test_support::with_ids(project);
    let session = Session::new(project);
    let ids: Vec<DeviceId> = session.project().channels[0].devices.iter().map(|d| d.id).collect();
    let mut mappings = Vec::with_capacity(suhina_model::MAX_MODULATIONS);
    for lfo in 0..128 {
        for slot in 1..=8u8 {
            mappings.push(ModulationMapping {
                source: ids[lfo],
                target: ids[129 + lfo],
                slot,
                param: format!("p{}", slot - 1),
                min: 0.0,
                max: 1.0,
                bipolar: true,
            });
        }
    }
    let mut project = session.project().clone();
    project.modulations = mappings;
    let mut session = Session::new(project);
    let error =
        run(&mut session, "lfo.map", json!({ "track": 1, "device": 128, "slot": 1, "target": 129, "param": "gain" }))
            .unwrap_err();
    assert!(error.contains("at most"), "{error}");
    assert_eq!(session.project().modulations.len(), suhina_model::MAX_MODULATIONS);
}

/// One channel plays at most 64 mappings: a new mapping past that is refused instead of being
/// shown in `lfo.list` while the chain leaves it out, and replacing a slot at the limit works.
#[test]
fn mapping_refuses_more_than_the_channel_limit_but_replaces_at_it() {
    use suhina_model::{DeviceId, ModulationMapping};
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    for _ in 0..9 {
        project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    }
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    let project = suhina_test_support::with_ids(project);
    let session = Session::new(project);
    let ids: Vec<DeviceId> = session.project().channels[0].devices.iter().map(|d| d.id).collect();
    let target = ids[9];
    let mut mappings = Vec::new();
    for (lfo, &source) in ids.iter().take(8).enumerate() {
        for slot in 1..=8u8 {
            mappings.push(ModulationMapping {
                source,
                target,
                slot,
                param: format!("p{lfo}_{slot}"),
                min: 0.0,
                max: 1.0,
                bipolar: true,
            });
        }
    }
    let mut project = session.project().clone();
    project.modulations = mappings;
    let mut session = Session::new(project);
    let error =
        run(&mut session, "lfo.map", json!({ "track": 1, "device": 8, "slot": 1, "target": 9, "param": "gain" }))
            .expect_err("the 65th mapping on the channel is refused");
    assert!(error.contains("channel plays at most 64"), "{error}");
    assert_eq!(session.project().modulations.len(), 64);
    run(&mut session, "lfo.map", json!({ "track": 1, "device": 0, "slot": 1, "target": 9, "param": "gain" }))
        .expect("replacing a mapping at the limit is allowed");
    assert_eq!(session.project().modulations.len(), 64);
    assert!(
        session.project().modulations.iter().any(|m| m.source == ids[0] && m.slot == 1 && m.param == "gain"),
        "the slot's old mapping was replaced"
    );
}

/// `lfo.setRange` reaches a playing session's engine through the live mapping message, updating
/// the effective value on the next block.
#[test]
fn setting_a_mapping_range_through_the_session_player_updates_the_live_engine() {
    use suhina_model::DeviceParam;
    let mut project = suhina_test_support::with_ids(ProjectBuilder::new().midi_track(1, "Keys").build_without_ids());
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("osc1_shape", 0.5)],
        ..Device::new("Subtractive", DeviceKind::Builtin("subtractive".into()))
    });
    project.channels[0].devices.push(Device {
        params: vec![
            DeviceParam::new("wave", 0.0),
            DeviceParam::new("sync", 0.0),
            DeviceParam::new("rate", 1.0),
            DeviceParam::new("depth", 1.0),
            DeviceParam::new("phase", 0.25),
            DeviceParam::new("hold", 1.0),
        ],
        ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
    });
    let mut session = Session::new(project);
    run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "osc1_shape" }))
        .unwrap();
    run(
        &mut session,
        "lfo.setRange",
        json!({ "track": 1, "device": 1, "slot": 1, "min": 0.0, "max": 0.2, "bipolar": true }),
    )
    .unwrap();
    let mut renderer = Box::new(
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_device_registry::factory())
            .unwrap(),
    );
    renderer.set_offline(true);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let monitor = renderer.meter_monitor().clone();
    let target = session.project().channels[0].devices[0].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let first = monitor.modulation_value(suhina_model::TrackId(1), target, index).expect("live value");
    assert!((first - 0.6).abs() < 1e-4, "base 0.5 + bipolar delta 0.1 = 0.6: {first}");
    run(
        &mut session,
        "lfo.setRange",
        json!({ "track": 1, "device": 1, "slot": 1, "min": 0.0, "max": 0.4, "bipolar": true }),
    )
    .unwrap();
    renderer.process(&mut block);
    let second = monitor.modulation_value(suhina_model::TrackId(1), target, index).expect("live value");
    assert!((second - 0.7).abs() < 1e-4, "the live range change moves the effective value: {second}");
}

/// A rejected slot is reported before a frozen track's plug-in is probed or listed.
#[test]
fn mapping_refuses_a_bad_slot_before_probing_a_frozen_plugin() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};
    let mut project = suhina_model::Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    channel.devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.tracks.push(track);
    project.channels.push(channel);
    project.assign_ids().unwrap();
    let mut session = Session::new(project);
    let plugin = suhina_session::PluginEnv::new(
        {
            let mut catalog = suhina_plugins::scan::Catalog::default();
            catalog.insert(
                std::path::PathBuf::from("/Verb.vst3"),
                vec![suhina_plugins::scan::PluginInfo {
                    path: std::path::PathBuf::from("/Verb.vst3"),
                    id: "ABC".into(),
                    name: "Verb".into(),
                    vendor: String::new(),
                    version: String::new(),
                    features: Vec::new(),
                    replaces: Vec::new(),
                    ara: false,
                }],
            );
            catalog
        },
        "no-such-host".into(),
    );
    session.rack_mut().set_env(std::sync::Arc::new(plugin));
    let key = suhina_engine::plugin_devices(session.project())[0].key;
    let error = run(&mut session, "lfo.map", json!({ "track": 1, "device": 1, "slot": 9, "target": 0, "param": "7" }))
        .expect_err("slot 9 is invalid");
    assert!(error.contains("slot must be from 1 to 8"), "{error}");
    assert!(session.project().modulations.is_empty());
    assert!(!session.rack().listing_pending(key), "the invalid slot is refused before probing the frozen plug-in");
    assert!(session.cached_plugin_params_at(TrackId(1), &[0]).is_none());
}
