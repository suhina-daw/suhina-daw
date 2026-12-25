// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_model::{
    AutomationLane, AutomationPoint, Channel, ChannelId, Device, DeviceKind, DeviceParam, Project, Track, TrackId,
};

use super::*;

/// A project with one MIDI track whose channel runs a VST3 plug-in device.
fn project() -> Project {
    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Synth");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    let mut channel = Channel::new(ChannelId(1), "Synth");
    channel.devices.push(Device::new("Serum", DeviceKind::Vst3 { id: "AABBCCDDEEFF0011AABBCCDDEEFF0011".into() }));
    project.tracks.push(track);
    project.channels.push(channel);
    project
}

#[test]
fn a_plugins_generated_panel_gives_its_sliders_to_the_knobs() {
    let mut project = project();
    // The project's own value for the Cutoff wins over the one the plug-in listed; a duplicate
    // parameter id takes its last value, as the engine does.
    project.channels[0].devices[0].params.push(DeviceParam::new("2", 0.25));
    project.channels[0].devices[0].params.push(DeviceParam::new("2", 0.4));
    let param =
        |id: u32, name: &str, min: f64, max: f64, value: f64, steps: u32, list: bool| suhina_plugins::ParamInfo {
            id,
            name: name.into(),
            group: String::new(),
            min,
            max,
            default: value,
            value,
            text: String::new(),
            steps,
            list,
            automatable: true,
            read_only: false,
            hidden: false,
        };
    let mut hidden = param(4, "Hidden", 0.0, 1.0, 0.0, 0, false);
    hidden.hidden = true;
    let mut read_only = param(5, "Read only", 0.0, 1.0, 0.0, 0, false);
    read_only.read_only = true;
    let mut cutoff = param(2, "Cutoff", 0.0, 1.0, 0.1, 0, false);
    cutoff.text = "0.1".into();
    let mut shape = param(3, "Shape", 0.0, 3.0, 1.0, 3, true);
    shape.text = "1".into();
    let list = vec![
        param(1, "Bypass", 0.0, 1.0, 0.0, 1, false),
        cutoff,
        shape,
        hidden,
        read_only,
        param(6, "Flat", 0.5, 0.5, 0.5, 0, false),
        param(7, "", 0.0, 1.0, 0.0, 0, false),
    ];
    let (params, dials, switches) = plugin_panel_params(&project.channels[0].devices[0], &list);
    assert_eq!(switches, json!([1]), "a toggle is a switch the encoders reach");
    // The panel's order, at most its parameters, with the hidden and read-only ones and an
    // empty range left out.
    let params = params.as_array().unwrap();
    let ids: Vec<u64> = params.iter().filter_map(|p| p["id"].as_u64()).collect();
    assert_eq!(ids, [1, 2, 3, 7]);
    assert_eq!(params[1]["value"], 0.4, "the project's last value: {}", params[1]);
    assert_eq!(params[0]["kind"], "toggle", "{}", params[0]);
    assert_eq!(params[1]["kind"], "continuous", "{}", params[1]);
    assert_eq!(params[2]["kind"], "continuous", "a list drawn as a slider: {}", params[2]);
    assert_eq!(params[1]["text"], "", "the plug-in's text is for its own value: {}", params[1]);
    assert_eq!(params[2]["text"], "1", "an unchanged value keeps its text: {}", params[2]);
    assert_eq!(params[3]["name"], "7", "an unnamed parameter names its id: {}", params[3]);
    // A switch stays on the panel; every slider is a dial, in the same order.
    assert_eq!(dials, json!([2, 3, 7]));
}

/// A parameter the project leaves out of a plug-in's panel is out of the reading a controller
/// follows too, and out of its dials.
#[test]
fn a_project_hidden_plugin_parameter_leaves_the_readings_panel() {
    let mut project = project();
    project.channels[0].devices[0].hidden_params = vec![2];
    let param = |id: u32, name: &str, steps: u32| suhina_plugins::ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let list = vec![param(1, "Bypass", 1), param(2, "Cutoff", 0), param(3, "Drive", 0)];
    let (params, dials, switches) = plugin_panel_params(&project.channels[0].devices[0], &list);
    let ids: Vec<u64> = params.as_array().unwrap().iter().filter_map(|p| p["id"].as_u64()).collect();
    assert_eq!(ids, [1, 3], "Cutoff is left out");
    assert_eq!(dials, json!([3]), "and is no dial either");
    assert_eq!(switches, json!([1]), "the toggle stays a switch");
}

#[test]
fn setting_a_duplicate_plugin_parameter_updates_the_value_that_plays() {
    let mut project = project();
    project.channels[0].devices[0].params.push(DeviceParam::new("2", 0.25));
    project.channels[0].devices[0].params.push(DeviceParam::new("2", 0.4));
    let mut session = Session::new(project);
    set_plugin_param(&mut session, &json!({ "track": 1, "device": 0 }), TrackId(1), &[0], "2", 0.75).unwrap();
    let values: Vec<f64> =
        session.project().channels[0].devices[0].params.iter().filter(|p| p.id == "2").map(|p| p.value).collect();
    assert_eq!(values, [0.25, 0.75], "the last value, which the engine plays, is the one set");
}

#[test]
fn a_reported_editor_edit_becomes_the_device_s_value() {
    let mut project = project();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    // The first edit the project has no stored parameter for yet: it gets one.
    assert!(take_in_param_edits(&mut project, &[(key, 0, 0.125)], None, &[]).0);
    let device = &project.channels[0].devices[0];
    assert_eq!(
        device.params.iter().find(|p| param_id(&p.id) == Some(0)).map(|p| p.value),
        Some(0.125),
        "a parameter the device had not stored yet gets one"
    );
    // The next edit of the same parameter replaces the stored value.
    assert!(take_in_param_edits(&mut project, &[(key, 0, 0.5)], None, &[]).0);
    assert_eq!(project.channels[0].devices[0].params[0].value, 0.5);
    // An edit that says what the device already keeps changes nothing.
    assert!(!take_in_param_edits(&mut project, &[(key, 0, 0.5)], None, &[]).0);
    assert_eq!(project.channels[0].devices[0].params.len(), 1);
}

#[test]
fn edits_for_devices_the_project_no_longer_holds_are_left_out() {
    let mut project = project();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let other = key ^ 1;
    assert!(!take_in_param_edits(&mut project, &[(other, 0, 0.125)], None, &[]).0);
    assert!(project.channels[0].devices[0].params.is_empty());
}

/// An AUv3 host reports only the unit editor's moves, so a value inside its lane's recent
/// range is still a move by hand and turns the lane off (#1205).
#[test]
fn an_au3_editors_move_inside_its_lanes_range_turns_the_lane_off() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    project.channels[0].devices[0].kind = DeviceKind::Au3 { id: "au3:aumu/0002/MBPX".into() };
    let key = suhina_engine::plugin_devices(&project)[0].key;
    // Stopped at beat 4 the lane plays 0.5; 0.75 is inside its 0..1 range, which an AUv3
    // reports only for a user's move.
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.75)], Some((false, 4.0)), &[]), (true, true));
    assert!(!enabled(&project));
    assert_eq!(project.channels[0].devices[0].params[0].value, 0.75);
}

/// A stale echo of the value the project already keeps changes nothing, so it cannot turn the
/// lane off even when it comes from an AUv3 whose reports are otherwise trusted.
#[test]
fn a_report_of_the_stored_value_does_not_turn_its_lane_off() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    project.channels[0].devices[0].kind = DeviceKind::Au3 { id: "au3:aumu/0002/MBPX".into() };
    project.channels[0].devices[0].params.push(DeviceParam::new("0", 0.75));
    let key = suhina_engine::plugin_devices(&project)[0].key;
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.75)], Some((false, 4.0)), &[]), (false, false));
    assert!(enabled(&project));
}

/// Other formats report their own moves, so a report equal to the stored value is still a move
/// by hand there: it turns the lane off, unlike an AUv3's stale sync.
#[test]
fn a_vst3_report_of_the_stored_value_still_turns_its_lane_off() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    project.channels[0].devices[0].params.push(DeviceParam::new("0", 0.75));
    let key = suhina_engine::plugin_devices(&project)[0].key;
    assert_eq!(
        touched_by_hand(&project, &[(key, 0, 0.75)], Some((false, 4.0)), &[]),
        [(TrackId(1), 0, 0)],
        "the move is shown for its lane"
    );
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.75)], Some((false, 4.0)), &[]), (false, true));
    assert!(!enabled(&project));
}

/// A plug-in project whose device has an enabled lane on parameter 0: 0 at beat 0 up to 1 at beat 8.
fn with_lane() -> Project {
    let mut project = project();
    let mut lane = AutomationLane::new("0");
    lane.points = vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(8.0, 1.0)].into();
    project.channels[0].devices[0].automation.push(lane);
    project
}

/// A move in the plug-in's own editor of a parameter a lane plays turns the lane off, as a change
/// in the parameter list does; a value the lane sent there and the plug-in reported back does not,
/// stopped or playing (#1205).
#[test]
fn an_editor_edit_turns_its_lane_off_but_an_echo_does_not() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    // Stopped at beat 4 the lane plays 0.5: the plug-in reporting 0.5 is the lane's own value.
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.5)], Some((false, 4.0)), &[]), (true, false));
    assert!(enabled(&project));
    // Playing at beat 4, a report of what it played a beat ago is an echo too.
    assert!(!take_in_param_edits(&mut project, &[(key, 0, 0.375)], Some((true, 4.0)), &[]).1);
    assert!(enabled(&project));
    // A value the lane does not play around there is a move by hand: the lane goes off.
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.95)], Some((false, 4.0)), &[]), (true, true));
    assert!(!enabled(&project));
    assert_eq!(project.channels[0].devices[0].params[0].value, 0.95, "the value set by hand holds");
    // Without a player nothing sends: any edit is by hand.
    let mut project = with_lane();
    assert!(take_in_param_edits(&mut project, &[(key, 0, 0.5)], None, &[]).1);
    // Another parameter leaves the lane alone.
    let mut project = with_lane();
    assert!(!take_in_param_edits(&mut project, &[(key, 1, 0.95)], Some((false, 4.0)), &[]).1);
    assert!(enabled(&project));
}

/// A parameter that takes steps holds each value of its lane until the next point, as the engine
/// plays it: stopped half-way between the points, the plug-in reporting the first point's value
/// is the lane's own, and the value half-way is a move by hand (#1205).
#[test]
fn a_stepped_parameters_echo_is_the_value_its_lane_holds() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let stepped = [(key, 0, Echo::Holds)];
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, 0.0)], Some((false, 4.0)), &stepped), (true, false));
    assert!(enabled(&project));
    assert!(take_in_param_edits(&mut project, &[(key, 0, 0.5)], Some((false, 4.0)), &stepped).1);
    assert!(!enabled(&project));
}

/// A knob listed with steps moves along its lane's line, and the plug-in may report the step it
/// rounded the line's value to: a report within a step of the value at the playhead is the lane's
/// own, stopped or playing, and one further away is a move by hand (#1482).
#[test]
fn a_stepped_knobs_echo_may_be_rounded_onto_a_step() {
    let enabled = |p: &Project| p.channels[0].devices[0].automation[0].enabled;
    let mut project = with_lane();
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let step = 1.0 / 1024.0;
    let knob = [(key, 0, Echo::Step(step))];
    // Stopped at beat 4.001 the line is at 0.500125; the plug-in plays and reports step 512.
    let rounded = 512.0 * step;
    assert_eq!(take_in_param_edits(&mut project, &[(key, 0, rounded)], Some((false, 4.001)), &knob), (true, false));
    assert!(enabled(&project));
    // Without the step the same report is a move by hand, as for a continuous knob.
    let mut continuous = with_lane();
    assert!(take_in_param_edits(&mut continuous, &[(key, 0, rounded)], Some((false, 4.001)), &[]).1);
    // Further than a step away, it is a move by hand.
    assert!(take_in_param_edits(&mut project, &[(key, 0, 0.51)], Some((false, 4.0)), &knob).1);
    assert!(!enabled(&project));
}

/// A parameter moved in a plug-in's own editor is reported for its track's lanes to show, once;
/// a value its lane sent there is not (#1205).
#[test]
fn a_parameter_moved_in_an_editor_is_reported_for_its_lanes() {
    let mut project = with_lane();
    // The track plays through the plug-in's channel, so its lanes are the track's.
    project.tracks[0].channel = Some(ChannelId(1));
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let edits = [(key, 0, 0.95), (key, 3, 0.2), (key, 3, 0.4)];
    assert_eq!(touched_by_hand(&project, &edits, Some((false, 4.0)), &[]), [(TrackId(1), 0, 0), (TrackId(1), 0, 3)]);
    // The lane's own value at the playhead, reported back.
    assert!(touched_by_hand(&project, &[(key, 0, 0.5)], Some((false, 4.0)), &[]).is_empty());
    // A device the project no longer holds.
    assert!(touched_by_hand(&project, &[(key ^ 1, 0, 0.5)], None, &[]).is_empty());
}

/// When a dragged point's preview ends, the plug-in goes back to what the project plays at the
/// playhead: the enabled lane's value there, held for a parameter that takes steps, else the value
/// set (#1205).
#[test]
fn what_the_project_plays_on_a_plug_in_parameter_now() {
    let mut project = with_lane();
    project.tracks[0].channel = Some(ChannelId(1));
    project.channels[0].devices[0].params.push(DeviceParam::new("3", 0.25));
    let session = crate::Session::new(project);
    assert_eq!(session.plugin_param_now(TrackId(1), 0, 0, 4.0, false), Some(0.5), "the lane at beat 4");
    assert_eq!(session.plugin_param_now(TrackId(1), 0, 0, 4.0, true), Some(0.0), "held until the next point");
    assert_eq!(session.plugin_param_now(TrackId(1), 0, 3, 4.0, false), Some(0.25), "no lane: the value set");
    assert_eq!(session.plugin_param_now(TrackId(1), 0, 7, 4.0, false), None);
    assert_eq!(session.plugin_param_now(TrackId(1), 5, 0, 4.0, false), None, "no such device");
}

/// A parameter of a device inside a group reaches a playing engine as a message, through its
/// group's number, its branch and its place there (`MIXER_NESTED`), as one on the chain's top
/// level does: no new graph, so a band moved while it is heard alone stays heard alone.
#[test]
fn a_grouped_devices_parameter_is_a_message_not_a_new_graph() {
    let mut project = project();
    project.channels[0].devices.clear();
    let mut session = Session::new(project);
    session.execute("device.add", &json!({ "track": "Synth", "id": "eq" })).unwrap();
    session.execute("device.group", &json!({ "track": "Synth", "device": 0 })).unwrap();
    let info = suhina_device_registry::info("eq").unwrap();
    let gain = info.param_index("a3Gain").unwrap();
    session.sync.param_edits.clear();
    set_param(&mut session, &json!({ "track": "Synth", "device": "0/0/0", "param": "a3Gain", "value": -6.0 })).unwrap();
    let group = suhina_engine::group_number(&session.project.channels[0].devices, &[0]).unwrap();
    let sent: Vec<(usize, usize, f64)> =
        session.sync.param_edits.iter().map(|e| (e.device, e.param, e.value)).collect();
    assert_eq!(
        sent,
        [(suhina_engine::MIXER_NESTED, suhina_engine::nested_param(group, 0, 0, gain), -6.0)],
        "one message for the grouped EQ's band"
    );
    // On the chain's top level, by its index, as before.
    session.execute("device.add", &json!({ "track": "Synth", "id": "eq" })).unwrap();
    session.sync.param_edits.clear();
    set_param(&mut session, &json!({ "track": "Synth", "device": 1, "param": "a3Gain", "value": -3.0 })).unwrap();
    let sent: Vec<(usize, usize, f64)> =
        session.sync.param_edits.iter().map(|e| (e.device, e.param, e.value)).collect();
    assert_eq!(sent, [(1, gain, -3.0)]);
}

#[test]
fn a_commented_role_is_not_a_role() {
    assert!(!faust_instrument_text("/*\ndeclare role \"instrument\";\n*/\nprocess = _;"));
    assert!(!faust_instrument_text("/* declare role \"instrument\"; */\nprocess = _;"));
    assert!(faust_instrument_text("declare role \"instrument\";\nprocess = _;"));
    assert!(faust_instrument_text("/* note */ declare role \"instrument\";\nprocess = _;"));
    assert!(!faust_instrument_text("process = \"/* not a comment */\";"));
    assert!(!faust_instrument_text("process = \"declare role \\\"instrument\\\";\";"));
}

#[test]
fn a_role_declaration_takes_any_whitespace_and_any_place() {
    assert!(faust_instrument_text("declare  role \"instrument\";\nprocess = _;"));
    assert!(faust_instrument_text("declare\trole \"instrument\";\nprocess = _;"));
    assert!(faust_instrument_text("\u{feff}declare role \"instrument\";\nprocess = _;"));
    assert!(faust_instrument_text("import(\"stdfaust.lib\"); declare role \"instrument\";\nprocess = _;"));
    assert!(!faust_instrument_text("declare\trole \"effect\";\nprocess = _;"));
}

#[test]
fn faust_metadata_reads_the_standard_declarations() {
    let source = "\
        // A comment says declare name \"Not this\";\n\
        declare  name \"Ember Poly\";\n\
        declare\tauthor \"A person\";\n\
        declare version \"1.0.0\";\n\
        declare license \"MIT\";\n\
        declare copyright \"(c) A person\";\n\
        declare description \"A two-oscillator synth.\";\n\
        declare role \"instrument\";\n\
        process = _;\n";
    let metadata = faust_metadata(source);
    assert_eq!(metadata.name, "Ember Poly");
    assert_eq!(metadata.author, "A person");
    assert_eq!(metadata.version, "1.0.0");
    assert_eq!(metadata.license, "MIT");
    assert_eq!(metadata.copyright, "(c) A person");
    assert_eq!(metadata.description, "A two-oscillator synth.");
    assert_eq!(metadata.role, Some(true));
    assert_eq!(metadata.json()["role"], serde_json::json!("instrument"), "the editor can show the role");
    assert_eq!(metadata.json()["name"], serde_json::json!("Ember Poly"));
    let effect = faust_metadata("declare  role \"effect\";\nprocess = _;");
    assert_eq!(effect.role, Some(false));
    assert_eq!(effect.json()["role"], serde_json::json!("effect"));
}

#[test]
fn a_faust_source_over_one_mib_is_refused() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-big", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("big.dsp");
    std::fs::write(&path, vec![b' '; MAX_FAUST_SOURCE_BYTES + 1]).unwrap();
    let error = faust_text(&path).unwrap_err();
    assert!(error.message().contains("1 MiB"), "{error:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[cfg(unix)]
#[test]
fn a_faust_source_that_is_not_a_plain_file_is_refused_at_once() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-pipe", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let pipe = folder.join("source.dsp");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    // The read is bounded: a named pipe with no writer is refused at once, not waited on.
    let error = faust_text(&pipe).unwrap_err();
    assert!(error.message().contains("not a file"), "{error:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[cfg(unix)]
#[test]
fn a_failed_source_save_leaves_the_old_text() {
    use std::os::unix::fs::PermissionsExt;
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-save-fail", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let source = folder.join("gain.dsp");
    let old = "process = _ * 0.5;\n";
    let new = "process = _ * 0.25;\n";
    std::fs::write(&source, old).unwrap();
    let mut session = Session::new(project());
    session.execute("device.addFaust", &json!({ "track": 1, "path": source })).unwrap();
    let mut permissions = std::fs::metadata(&folder).unwrap().permissions();
    permissions.set_mode(0o500);
    std::fs::set_permissions(&folder, permissions).unwrap();
    let result = session.execute("device.setFaustSource", &json!({ "track": 1, "device": 0, "source": new }));
    let mut permissions = std::fs::metadata(&folder).unwrap().permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&folder, permissions).unwrap();
    assert!(result.is_err(), "the save should fail in a read-only folder");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), old, "the old source is kept");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A mapped plug-in parameter reporting the LFO's effective value back is an echo, not a manual
/// base edit: it must not overwrite the stored base or turn an automation lane off.
#[test]
fn a_mapped_plugin_echo_of_the_effective_value_is_ignored() {
    let mut project = project();
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[1].id;
    let target = project.channels[0].devices[0].id;
    project.modulations.push(suhina_model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "0".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let devices = suhina_engine::plugin_devices(&project);
    let key = devices[0].key;
    assert!(
        super::plugin_value_is_modulation_echo(&project, &devices, key, 0, 0.75, Some(0.75), None),
        "the exact effective value is the LFO's echo"
    );
    assert!(
        super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            0.75,
            Some(0.754),
            Some(super::Echo::Step(0.01))
        ),
        "a stepped value rounded to its nearest step (within half a step) is an echo"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            0.74,
            Some(0.75),
            Some(super::Echo::Step(0.01))
        ),
        "an adjacent manual edit a full step away is not discarded as an echo"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            99.99,
            Some(100.0),
            Some(super::Echo::Step(0.01))
        ),
        "the relative tolerance does not swallow a full step at large parameter values"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            999_999.99,
            Some(1_000_000.0),
            Some(super::Echo::Step(0.01))
        ),
        "the stepped tolerance stays below a full step even where f32 spacing is wide"
    );
    assert!(
        super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            100.0,
            Some(100.004),
            Some(super::Echo::Step(0.01))
        ),
        "a half-step rounding at large parameter values is still an echo"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(
            &project,
            &devices,
            key,
            0,
            999_999.0,
            Some(999_999.6),
            Some(super::Echo::Step(1.0))
        ),
        "the stepped tolerance stays within half a step even where f32 spacing is wide"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(&project, &devices, key, 0, 0.25, Some(0.75), None),
        "a different value is a manual edit"
    );
    assert!(
        super::plugin_value_is_modulation_echo_any(&project, &devices, key, 0, 0.70, &[0.75, 0.70], None),
        "a deferred echo still matches the value published before the current one"
    );
    assert!(
        !super::plugin_value_is_modulation_echo_any(&project, &devices, key, 0, 0.50, &[0.75, 0.70], None),
        "a manual value matching neither recent effective value is kept"
    );
    assert!(
        !super::plugin_value_is_modulation_echo(&project, &devices, key, 1, 0.75, Some(0.75), None),
        "an unmapped parameter is never a modulation echo"
    );
    // AUv3 editor reports are manual moves, even when their value equals the LFO's effective one.
    project.channels[0].devices[0].kind = DeviceKind::Au3 { id: "au3:aumu/0002/MBPX".into() };
    assert!(
        !super::plugin_value_is_modulation_echo(&project, &devices, key, 0, 0.75, Some(0.75), None),
        "an AUv3 editor move is never discarded as a modulation echo"
    );
}

struct SilentPlugin;

impl suhina_engine::PluginProcessor for SilentPlugin {
    fn process(
        &mut self,
        _buffer: &mut [f32],
        _events: &[(usize, suhina_device_api::NoteEvent)],
        _timeout: std::time::Duration,
    ) -> bool {
        true
    }
}

/// A manual move in a mapped hosted plug-in's own editor becomes the project base and reaches
/// the running slot's base, without a new graph, so the LFO's effective value follows it.
#[test]
fn a_manual_editor_edit_of_a_mapped_plugin_parameter_updates_the_running_base() {
    use std::sync::Arc;
    use suhina_engine::{PluginParamInfo, PluginSlotInfo, Plugins, RenderInputs, RenderOptions, Renderer};

    let mut project = project();
    project.channels[0].devices[0].params.push(DeviceParam::new("7", 0.25));
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("depth", 0.0)],
        ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
    });
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[1].id;
    let target = project.channels[0].devices[0].id;
    project.modulations.push(suhina_model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.4,
        bipolar: false,
    });
    let key = suhina_engine::plugin_devices(&project)[0].key;
    let mut plugins = Plugins::new();
    plugins.set_param_info(key, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.0, value: 0.0 }]));
    plugins.insert(key, PluginSlotInfo::default(), Box::new(SilentPlugin));
    let mut renderer = Box::new(
        Renderer::build(
            &project,
            RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
            48_000,
            RenderOptions::PLAYING,
        )
        .unwrap(),
    );
    let monitor = renderer.meter_monitor().clone();
    let mut session = Session::new(project);
    session.attach_player(crate::Player::new(renderer.controller(), None));
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let before = monitor.modulation_value(TrackId(1), target, 7).expect("live effective value");
    assert!((before - 0.45).abs() < 1e-4, "base 0.25 plus delta 0.2: {before}");
    // A move reported by the plug-in's editor, distinct from the LFO's effective value.
    session.deferred_plugin_edits.push((key, 7, 0.5));
    session.sync_plugins();
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.5), "the editor move becomes the project base");
    renderer.process(&mut block);
    let after = monitor.modulation_value(TrackId(1), target, 7).expect("live effective value");
    assert!((after - 0.7).abs() < 1e-4, "the running slot's base follows the editor move: expected 0.7, got {after}");
}
