// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device groups through the commands (docs/spec/device-groups.md › Commands): device paths,
//! grouping, ungrouping, moving, duplicating, branches, the instrument rules and undo.
#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions and fixtures

use serde_json::json;
use suhina_model::*;
use suhina_session::Session;

use crate::support::run;

fn project(notes: bool) -> Project {
    Project {
        tracks: vec![Track {
            content: ContentKinds { notes, audio: !notes },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Keys")
        }],
        channels: vec![Channel::new(ChannelId(1), "C1")],
        ..Project::default()
    }
}

fn add(session: &mut Session, id: &str) {
    let added = run(session, "device.add", json!({ "track": 1, "id": id }));
    assert!(added.is_ok(), "{added:?}");
}

fn names(devices: &[Device]) -> Vec<&str> {
    devices.iter().map(|d| d.name.as_str()).collect()
}

fn devices(session: &Session) -> &[Device] {
    &session.project().channels[0].devices
}

fn undo_all(session: &mut Session, steps: usize) {
    for _ in 0..steps {
        let undone = run(session, "edit.undo", json!({}));
        assert!(undone.is_ok(), "{undone:?}");
    }
}

#[test]
fn devices_are_grouped_and_ungrouped_with_undo() {
    let mut session = Session::new(project(false));
    for id in ["utility", "overdrive", "compressor", "limiter"] {
        add(&mut session, id);
    }
    let before = session.project().clone();
    let grouped =
        run(&mut session, "device.group", json!({ "track": 1, "device": 1, "count": 2, "name": "Crush" })).unwrap();
    assert_eq!(grouped["device"], 1);
    assert_eq!(names(devices(&session)), ["Utility", "Crush", "Limiter"]);
    let group = devices(&session)[1].as_group().cloned().unwrap();
    assert_eq!(group.branches.len(), 1);
    assert_eq!(names(&group.branches[0].devices), ["Overdrive", "Compressor"]);

    // Paths reach inside: switch the compressor off, set a parameter in the group.
    run(&mut session, "device.setEnabled", json!({ "track": 1, "device": "1/0/1", "enabled": false })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": 1, "device": "1/0/0", "param": "drive", "value": 0.9 }))
        .unwrap();
    let inner = device_at(devices(&session), &[1, 0, 0]).unwrap();
    assert_eq!(inner.params, [DeviceParam::new("drive", 0.9)]);
    assert!(!device_at(devices(&session), &[1, 0, 1]).unwrap().enabled);
    // The group's own parameters.
    let mix =
        run(&mut session, "device.setParam", json!({ "track": 1, "device": 1, "param": "mix", "value": 2 })).unwrap();
    assert_eq!(mix["value"], 1.0, "limited to 0..1");
    assert!(
        run(&mut session, "device.setParam", json!({ "track": 1, "device": 1, "param": "width", "value": 1 })).is_err()
    );

    run(&mut session, "device.ungroup", json!({ "track": 1, "device": 1 })).unwrap();
    assert_eq!(names(devices(&session)), ["Utility", "Overdrive", "Compressor", "Limiter"]);
    undo_all(&mut session, 5);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before.clone() });
}

#[test]
fn track_devices_lists_branches_with_paths() {
    let mut session = Session::new(project(false));
    add(&mut session, "utility");
    add(&mut session, "overdrive");
    run(&mut session, "device.group", json!({ "track": 1, "device": 1 })).unwrap();
    run(&mut session, "branch.add", json!({ "track": 1, "device": 1, "name": "Dry" })).unwrap();
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    let group = &listed[1];
    assert_eq!(group["kind"], "group");
    assert_eq!(group["path"], 1);
    assert_eq!(group["branches"][0]["devices"][0]["path"], "1/0/0");
    assert_eq!(group["branches"][0]["devices"][0]["name"], "Overdrive");
    assert_eq!(group["branches"][1]["name"], "Dry");
    assert_eq!(group["macros"].as_array().map(Vec::len), Some(8));
    let mix = group["params"].as_array().unwrap().iter().find(|p| p["id"] == "mix").unwrap();
    assert_eq!(mix["value"], 1.0);
}

#[test]
fn branches_are_added_set_duplicated_and_removed() {
    let mut session = Session::new(project(false));
    run(&mut session, "device.addGroup", json!({ "track": 1 })).unwrap();
    let before = session.project().clone();
    run(&mut session, "device.add", json!({ "track": 1, "id": "overdrive", "position": "0/0/0" })).unwrap();
    run(&mut session, "branch.add", json!({ "track": 1, "device": 0 })).unwrap();
    run(&mut session, "branch.setVolume", json!({ "track": 1, "device": 0, "branch": 1, "db": -6.0206 })).unwrap();
    run(&mut session, "branch.setPan", json!({ "track": 1, "device": 0, "branch": 1, "pan": -0.5 })).unwrap();
    run(&mut session, "branch.setMute", json!({ "track": 1, "device": 0, "branch": 0, "mute": true })).unwrap();
    run(&mut session, "branch.setSolo", json!({ "track": 1, "device": 0, "branch": 1, "solo": true })).unwrap();
    run(&mut session, "branch.rename", json!({ "track": 1, "device": 0, "branch": 1, "name": "Quiet" })).unwrap();
    run(&mut session, "branch.duplicate", json!({ "track": 1, "device": 0, "branch": 0 })).unwrap();
    let group = devices(&session)[0].as_group().cloned().unwrap();
    assert_eq!(group.branches.len(), 3);
    assert_eq!(names(&group.branches[1].devices), ["Overdrive"], "the copy holds its devices");
    let quiet = &group.branches[2];
    assert_eq!(quiet.name, "Quiet");
    assert!((quiet.volume - 0.5).abs() < 1e-4 && quiet.pan == -0.5 && quiet.solo);
    assert!(group.branches[0].mute);
    assert!(run(&mut session, "branch.setPan", json!({ "track": 1, "device": 0, "branch": 0, "pan": 2 })).is_err());
    assert!(
        run(&mut session, "branch.setMute", json!({ "track": 1, "device": 0, "branch": 9, "mute": true })).is_err()
    );
    run(&mut session, "branch.remove", json!({ "track": 1, "device": 0, "branch": 0 })).unwrap();
    run(&mut session, "branch.remove", json!({ "track": 1, "device": 0, "branch": 0 })).unwrap();
    let last = run(&mut session, "branch.remove", json!({ "track": 1, "device": 0, "branch": 0 }));
    assert!(last.unwrap_err().contains("at least one branch"));
    undo_all(&mut session, 10);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before.clone() });
}

#[test]
fn devices_move_into_out_of_and_between_branches() {
    let mut session = Session::new(project(false));
    for id in ["utility", "overdrive", "limiter"] {
        add(&mut session, id);
    }
    run(&mut session, "device.addGroup", json!({ "track": 1, "position": 1 })).unwrap();
    run(&mut session, "branch.add", json!({ "track": 1, "device": 1 })).unwrap();
    // [Utility, Group, Overdrive, Limiter]: the overdrive goes into branch 1, the limiter too.
    let moved = run(&mut session, "device.move", json!({ "track": 1, "device": 2, "to": "1/1/0" })).unwrap();
    assert_eq!(moved["device"], "1/1/0");
    run(&mut session, "device.move", json!({ "track": 1, "device": 2, "to": "1/1/1" })).unwrap();
    assert_eq!(names(devices(&session)), ["Utility", "Group"]);
    // Between branches, then out of the group to the front.
    run(&mut session, "device.move", json!({ "track": 1, "device": "1/1/1", "to": "1/0/0" })).unwrap();
    let group = devices(&session)[1].as_group().cloned().unwrap();
    assert_eq!(names(&group.branches[0].devices), ["Limiter"]);
    assert_eq!(names(&group.branches[1].devices), ["Overdrive"]);
    let out = run(&mut session, "device.move", json!({ "track": 1, "device": "1/1/0", "to": 0 })).unwrap();
    assert_eq!(out["device"], 0);
    assert_eq!(names(devices(&session)), ["Overdrive", "Utility", "Group"]);
    // Along the chain, after itself.
    run(&mut session, "device.move", json!({ "track": 1, "device": 0, "to": 2 })).unwrap();
    assert_eq!(names(devices(&session)), ["Utility", "Overdrive", "Group"]);
    // A group never goes into itself.
    let refused = run(&mut session, "device.move", json!({ "track": 1, "device": 2, "to": "2/0/0" }));
    assert!(refused.unwrap_err().contains("into itself"));
}

#[test]
fn a_mapping_follows_its_device_and_goes_when_it_leaves_the_group() {
    let mut p = project(false);
    let branch = Branch {
        devices: vec![
            Device::new("Overdrive", DeviceKind::Builtin("overdrive".into())),
            Device::new("Limiter", DeviceKind::Builtin("limiter".into())),
        ],
        ..Branch::new("A")
    };
    let mut group = DeviceGroup::with_branches(vec![branch]);
    // Built before the project has device ids: the limiter is the group's second device.
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(1),
        param: "ceiling".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    group.macros[1].mappings.push(MacroMapping {
        device: MappedDevice::Nth(0),
        param: "drive".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    p.channels[0].devices = vec![Device::group("G", group)];
    let mut session = Session::new(p);
    let inner = |session: &Session| {
        let g = devices(session)[0].as_group().cloned().unwrap();
        let ids: Vec<_> = g.branches[0].devices.iter().map(|d| (d.name.clone(), d.id)).collect();
        (g, ids)
    };
    let (g, ids) = inner(&session);
    let (overdrive, limiter) = (ids[0].1, ids[1].1);
    assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(limiter));
    assert_eq!(g.macros[1].mappings[0].device, MappedDevice::Id(overdrive));
    // The limiter moves to the front of its branch: the mappings still name the same devices.
    run(&mut session, "device.move", json!({ "track": 1, "device": "0/0/1", "to": "0/0/0" })).unwrap();
    let (g, ids) = inner(&session);
    assert_eq!(ids, [("Limiter".to_string(), limiter), ("Overdrive".to_string(), overdrive)]);
    assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(limiter));
    assert_eq!(g.macros[1].mappings[0].device, MappedDevice::Id(overdrive));
    // The overdrive leaves the group: its mapping goes.
    run(&mut session, "device.move", json!({ "track": 1, "device": "0/0/1", "to": 1 })).unwrap();
    let (g, _) = inner(&session);
    assert_eq!(g.macros[0].mappings.len(), 1);
    assert!(g.macros[1].mappings.is_empty());
    // The limiter is removed: its mapping goes too, in the same undo step.
    run(&mut session, "device.remove", json!({ "track": 1, "device": "0/0/0" })).unwrap();
    let (g, _) = inner(&session);
    assert!(g.macros[0].mappings.is_empty());
    run(&mut session, "edit.undo", json!({})).unwrap();
    let (g, _) = inner(&session);
    assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(limiter));
}

#[test]
fn a_copied_groups_mappings_name_the_copys_devices() {
    let mut p = project(false);
    let branch = Branch {
        devices: vec![
            Device::new("Overdrive", DeviceKind::Builtin("overdrive".into())),
            Device::new("Limiter", DeviceKind::Builtin("limiter".into())),
        ],
        ..Branch::new("A")
    };
    let mut group = DeviceGroup::with_branches(vec![branch]);
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(1),
        param: "ceiling".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    p.channels[0].devices = vec![Device::group("G", group)];
    let mut session = Session::new(p);
    run(&mut session, "device.duplicate", json!({ "track": 1, "device": 0 })).unwrap();
    for g in devices(&session).iter().map(|d| d.as_group().unwrap()) {
        let limiter = g.branches[0].devices[1].id;
        assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(limiter));
    }
    let ids: Vec<_> = devices(&session).iter().map(|d| d.as_group().unwrap().branches[0].devices[1].id).collect();
    assert_ne!(ids[0], ids[1], "the copy's limiter is a new device");
    // A branch copied inside the group keeps the mapping on the first branch's limiter.
    run(&mut session, "branch.duplicate", json!({ "track": 1, "device": 0, "branch": 0 })).unwrap();
    let g = devices(&session)[0].as_group().cloned().unwrap();
    assert_eq!(g.macros[0].mappings.len(), 1);
    assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(ids[0]));
    // Removing that first branch takes the mapping with it.
    run(&mut session, "branch.remove", json!({ "track": 1, "device": 0, "branch": 0 })).unwrap();
    assert!(devices(&session)[0].as_group().unwrap().macros[0].mappings.is_empty());
}

#[test]
fn a_device_is_duplicated_with_everything_in_it() {
    let mut session = Session::new(project(false));
    add(&mut session, "overdrive");
    run(&mut session, "device.group", json!({ "track": 1, "device": 0 })).unwrap();
    run(&mut session, "device.duplicate", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(devices(&session).len(), 2);
    // The copy is the same device under a new id.
    assert_eq!(devices(&session)[0].copied(), devices(&session)[1].copied());
    assert_ne!(devices(&session)[0].id, devices(&session)[1].id);
    run(&mut session, "device.duplicate", json!({ "track": 1, "device": "1/0/0" })).unwrap();
    assert_eq!(names(&devices(&session)[1].as_group().unwrap().branches[0].devices), ["Overdrive", "Overdrive"]);
}

#[test]
fn several_devices_are_duplicated_only_from_one_chain_or_branch() {
    let mut session = Session::new(project(false));
    for id in ["utility", "overdrive", "compressor"] {
        add(&mut session, id);
    }
    run(&mut session, "device.group", json!({ "track": 1, "device": 1, "count": 2 })).unwrap();
    // The chain is now Utility and a group; the top-level device and one inside the group are
    // in different places, and neither is copied.
    let before = session.project().clone();
    let mixed = run(&mut session, "device.duplicateMany", json!({ "track": 1, "devices": [0, "1/0/1"] }));
    assert!(mixed.is_err(), "{mixed:?}");
    assert_eq!(session.project(), &before, "nothing changed");
    // Two devices of the same branch are copied into it.
    let made = run(&mut session, "device.duplicateMany", json!({ "track": 1, "devices": ["1/0/0", "1/0/1"] })).unwrap();
    assert_eq!(made["devices"], json!(["1/0/2", "1/0/3"]));
    assert_eq!(devices(&session).len(), 2);
    assert_eq!(
        names(&devices(&session)[1].as_group().unwrap().branches[0].devices),
        ["Overdrive", "Compressor", "Overdrive", "Compressor"]
    );
}

#[test]
fn instruments_in_groups_follow_the_chain_rules() {
    let mut session = Session::new(project(true));
    add(&mut session, "fm-synth");
    add(&mut session, "overdrive");
    // The instrument and its effect make an instrument group, first in the chain.
    run(&mut session, "device.group", json!({ "track": 1, "device": 0, "count": 2 })).unwrap();
    run(&mut session, "branch.add", json!({ "track": 1, "device": 0 })).unwrap();
    // Layering: a second instrument goes first in the new branch.
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/1/0" })).unwrap();
    // An effect cannot start a branch of an instrument group, and an instrument cannot follow
    // an effect in a branch.
    assert!(run(&mut session, "branch.add", json!({ "track": 1, "device": 0 })).is_ok());
    let effect_first = run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/2/0" }));
    assert!(effect_first.unwrap_err().contains("instrument first"));
    let late = run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/0/2" }));
    assert!(late.unwrap_err().contains("goes first in its branch"));
    // MIDI effects may lead an instrument group branch, before its instrument, and not follow it.
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/0" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/1/0" })).unwrap();
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(names(&group.branches[0].devices), ["Pitch", "FM Synth", "Overdrive"]);
    assert_eq!(names(&group.branches[1].devices), ["Pitch", "FM Synth"]);
    let after_midi = session.project().clone();
    let late_midi = run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/2" }));
    assert!(late_midi.unwrap_err().contains("MIDI effects go first"));
    assert_eq!(session.project(), &after_midi, "a refused MIDI effect changes nothing");
    // A second instrument on the track, outside the group, is refused.
    let second = run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": 1 }));
    assert!(second.is_err());
    // An instrument group stays first: moving an effect in front of it is refused.
    add(&mut session, "utility");
    let in_front = run(&mut session, "device.move", json!({ "track": 1, "device": 1, "to": 0 }));
    assert!(in_front.unwrap_err().contains("goes first"));
}

#[test]
fn groups_nest_four_deep_and_a_track_holds_512_devices() {
    let mut session = Session::new(project(false));
    run(&mut session, "device.addGroup", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.addGroup", json!({ "track": 1, "position": "0/0/0" })).unwrap();
    run(&mut session, "device.addGroup", json!({ "track": 1, "position": "0/0/0/0/0" })).unwrap();
    run(&mut session, "device.addGroup", json!({ "track": 1, "position": "0/0/0/0/0/0/0" })).unwrap();
    let fifth = run(&mut session, "device.addGroup", json!({ "track": 1, "position": "0/0/0/0/0/0/0/0/0" }));
    assert!(fifth.is_err(), "{fifth:?}");
    for _ in 0..508 {
        run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/0/0" })).unwrap();
    }
    assert_eq!(count_devices(devices(&session)), 512);
    assert!(run(&mut session, "device.add", json!({ "track": 1, "id": "utility" })).is_err());
    assert!(run(&mut session, "device.duplicate", json!({ "track": 1, "device": "0/0/0" })).is_err());
}

#[test]
fn bad_paths_are_refused_and_change_nothing() {
    let mut session = Session::new(project(false));
    add(&mut session, "utility");
    run(&mut session, "device.group", json!({ "track": 1, "device": 0 })).unwrap();
    let before = session.project().clone();
    for (id, params) in [
        ("device.setEnabled", json!({ "track": 1, "device": "0/1/0", "enabled": false })),
        ("device.setEnabled", json!({ "track": 1, "device": "0/0", "enabled": false })),
        ("device.setEnabled", json!({ "track": 1, "device": "x", "enabled": false })),
        ("device.remove", json!({ "track": 1, "device": "0/0/5" })),
        ("device.ungroup", json!({ "track": 1, "device": "0/0/0" })),
        ("branch.add", json!({ "track": 1, "device": "0/0/0" })),
        ("device.move", json!({ "track": 1, "device": 0, "to": "0/3/0" })),
        ("device.addGroup", json!({ "track": 1, "position": "0/0/9" })),
        ("device.group", json!({ "track": 1, "device": 0, "count": 3 })),
    ] {
        assert!(run(&mut session, id, params.clone()).is_err(), "{id} {params}");
        assert_eq!(session.project(), &before, "{id} {params}");
    }
    // A group of several branches is not ungrouped.
    run(&mut session, "branch.add", json!({ "track": 1, "device": 0 })).unwrap();
    assert!(run(&mut session, "device.ungroup", json!({ "track": 1, "device": 0 })).is_err());
}

#[test]
fn devices_in_groups_are_removed_copied_and_pasted_by_path() {
    let mut session = Session::new(project(false));
    for id in ["utility", "overdrive", "compressor"] {
        add(&mut session, id);
    }
    run(&mut session, "device.group", json!({ "track": 1, "device": 1, "count": 2 })).unwrap();
    run(&mut session, "device.copy", json!({ "track": 1, "devices": ["1/0/1"] })).unwrap();
    run(&mut session, "device.paste", json!({ "track": 1, "position": "1/0/0" })).unwrap();
    assert_eq!(
        names(&devices(&session)[1].as_group().unwrap().branches[0].devices),
        ["Compressor", "Overdrive", "Compressor"]
    );
    // A group and a device inside it: the group goes, once.
    run(&mut session, "device.removeMany", json!({ "track": 1, "devices": [1, "1/0/0"] })).unwrap();
    assert_eq!(names(devices(&session)), ["Utility"]);
}

/// A file-backed device inside a group runs its file the same as a top-level one: the sync
/// reads it (`docs/spec/nam-amp-and-cab.md` › The device panels).
#[test]
fn a_nam_device_in_a_group_loads_its_file() {
    let dir = std::env::temp_dir().join(format!("suhina-groups-nam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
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
    let model_path = dir.join("test-amp.nam");
    std::fs::write(&model_path, model_json).unwrap();

    let mut session = Session::new(project(false));
    run(&mut session, "device.addGroup", json!({ "track": 1 })).unwrap();
    let added = run(
        &mut session,
        "device.add",
        json!({ "track": 1, "id": "nam-amp-modeler", "position": "0/0/0", "file": model_path.display().to_string() }),
    )
    .unwrap();
    assert!(added["file"].is_string(), "{added}");
    let group = devices(&session)[0].as_group().unwrap();
    let state = group.branches[0].devices[0]
        .state
        .as_deref()
        .map(|s| std::str::from_utf8(s).map(str::to_owned).unwrap_or_default());
    assert_eq!(state, Some(model_path.display().to_string()));
    session.sync_device_files();
    assert_eq!(
        session.device_asset(&model_path.display().to_string()).map(|a| a.device()),
        Some("nam-amp-modeler"),
        "the sync reads a file-backed device inside a group too"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_drum_kit_is_added_with_128_sampler_pads_and_undoes() {
    let mut session = Session::new(project(true));
    let before = session.project().clone();
    let added = run(&mut session, "device.addDrumKit", json!({ "track": 1, "name": "Kit" })).unwrap();
    assert_eq!(added["device"], 0);
    assert_eq!(added["pads"], 128);
    let group = devices(&session)[0].as_group().cloned().unwrap();
    assert!(group.drum_kit);
    assert_eq!(group.branches.len(), 128);
    for (i, pad) in group.branches.iter().enumerate() {
        let key = i as u8;
        assert_eq!(pad.key_low, key);
        assert_eq!(pad.key_high, key);
        assert_eq!((pad.velocity_low, pad.velocity_high, pad.choke), (1, 127, 0));
        let sampler = pad.devices.first().expect("a Sampler on every pad");
        assert_eq!(sampler.kind, DeviceKind::Builtin("sampler".into()));
        assert_eq!(sampler.params, [DeviceParam::new("root", f64::from(key)), DeviceParam::new("playback", 1.0)]);
    }
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    assert_eq!(listed[0]["drum_kit"], true);
    assert_eq!(listed[0]["branches"][0]["key_low"], 0);
    assert_eq!(listed[0]["branches"][0]["key_high"], 0);
    assert_eq!(listed[0]["branches"][0]["velocity_low"], 1);
    assert_eq!(listed[0]["branches"][127]["key_low"], 127);
    assert_eq!(listed[0]["branches"][127]["choke"], 0);
    let added_project = session.project().clone();
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before });
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..added_project });
    // A kit needs a real MIDI track; bad input leaves the project as it is.
    for params in [json!({}), json!({ "track": 999 }), json!({ "track": 1, "position": "0/999/0" })] {
        let unchanged = session.project().clone();
        assert!(run(&mut session, "device.addDrumKit", params.clone()).is_err(), "{params}");
        assert_eq!(session.project(), &unchanged, "{params}");
    }
}

#[test]
fn a_drum_kit_replaces_the_tracks_instrument_and_keeps_its_effects() {
    let mut session = Session::new(project(true));
    add(&mut session, "sampler");
    add(&mut session, "utility");
    let before = session.project().clone();
    let added = run(&mut session, "device.addDrumKit", json!({ "track": 1, "name": "Kit" })).unwrap();
    assert_eq!((added["device"].as_u64(), added["replaced"].as_str()), (Some(0), Some("Sampler")));
    assert!(devices(&session)[0].as_group().is_some_and(|group| group.drum_kit));
    assert_eq!(names(devices(&session)), ["Kit", "Utility"], "the effects after the instrument stay");
    // One undo step puts the old instrument back where it was.
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before });
}

#[test]
fn a_pad_moves_its_note_and_joins_a_choke_group() {
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let before = session.project().clone();
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 40 })).unwrap();
    let group = devices(&session)[0].as_group().cloned().unwrap();
    assert_eq!((group.branches[0].key_low, group.branches[0].key_high), (40, 40));
    assert_eq!(
        group.branches[0].devices[0].params,
        [DeviceParam::new("root", 40.0), DeviceParam::new("playback", 1.0)],
        "the Sampler keeps the sample's pitch on its new note"
    );
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 1, "choke": 2 })).unwrap();
    assert_eq!(devices(&session)[0].as_group().unwrap().branches[1].choke, 2);
    // A bad pad, note or choke group changes nothing.
    let after = session.project().clone();
    for (id, params) in [
        ("pad.setNote", json!({ "track": 1, "device": 0, "pad": 128, "key": 40 })),
        ("pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 128 })),
        ("pad.setNote", json!({ "track": 1, "device": 0, "pad": 0 })),
        ("pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": "40" })),
        ("pad.setNote", json!({ "track": 999, "device": 0, "pad": 0, "key": 40 })),
        ("pad.setNote", json!({ "track": 1, "device": 99, "pad": 0, "key": 40 })),
        ("pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": 17 })),
        ("pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0 })),
        ("pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": "2" })),
    ] {
        assert!(run(&mut session, id, params).is_err(), "{id} accepted a bad value");
        assert_eq!(session.project(), &after, "{id} changed the project");
    }
    undo_all(&mut session, 2);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before });
    run(&mut session, "edit.redo", json!({})).unwrap();
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..after });
}

#[test]
fn a_drum_kit_refuses_branches_ungrouping_and_a_second_instrument() {
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    for (id, params) in [
        ("branch.add", json!({ "track": 1, "device": 0 })),
        ("branch.remove", json!({ "track": 1, "device": 0, "branch": 0 })),
        ("branch.duplicate", json!({ "track": 1, "device": 0, "branch": 0 })),
        ("device.ungroup", json!({ "track": 1, "device": 0 })),
    ] {
        assert!(run(&mut session, id, params).is_err(), "{id} was allowed on a drum kit");
    }
    // The kit is an instrument even when its pads are empty, so it goes first in the chain.
    add(&mut session, "utility");
    assert!(run(&mut session, "device.addDrumKit", json!({ "track": 1, "position": 1 })).is_err());
    let audio = Session::new(project(false));
    let mut audio = audio;
    assert!(run(&mut audio, "device.addDrumKit", json!({ "track": 1 })).is_err(), "no instruments on an audio track");
}

#[test]
fn a_sample_loads_into_a_sampler_inside_a_drum_kit() {
    let folder = std::env::temp_dir().join(format!("suhina-drum-kit-load-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("kick.wav");
    let mut writer = hound::WavWriter::create(
        &file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..4_800 {
        writer.write_sample(1_000i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let loaded =
        run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/1/0", "path": file })).unwrap();
    assert_eq!(loaded["device"], "0/1/0");
    let sampler = device_at(devices(&session), &[0, 1, 0]).expect("the pad's Sampler");
    assert_eq!(sampler.sample_file(), Some(file.display().to_string().as_str()));
    // A path that is not a Sampler still refuses the load.
    assert!(run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/1", "path": file })).is_err());
}

/// A short mono WAV in `folder` for the pad sample commands.
#[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
fn sample_wav(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let file = folder.join(name);
    let mut writer = hound::WavWriter::create(
        &file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..4_800 {
        writer.write_sample(1_000_i16).unwrap();
    }
    writer.finalize().unwrap();
    file
}

#[test]
fn a_pad_load_sample_adds_a_sampler_to_an_empty_pad_in_one_undo() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-load-{}", std::process::id()));
    let file = sample_wav(&folder, "kick.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.remove", json!({ "track": 1, "device": "0/1/0" })).unwrap();
    let before = session.project().clone();
    let loaded =
        run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 1, "path": file })).unwrap();
    assert_eq!(loaded["pad"], 1);
    assert_eq!(loaded["device"], "0/1/0");
    let sampler = device_at(devices(&session), &[0, 1, 0]).expect("the pad's new Sampler");
    assert_eq!(loaded["device_id"], sampler.id.0, "the result names the device it added");
    assert_eq!(sampler.sample_file(), Some(file.display().to_string().as_str()));
    assert_eq!(&sampler.params[..2], [DeviceParam::new("root", 1.0), DeviceParam::new("playback", 1.0)]);
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before }, "one undo step");
    // A pad holding another instrument is refused, changing nothing.
    run(&mut session, "device.remove", json!({ "track": 1, "device": "0/2/0" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "position": "0/2/0", "id": "fm-synth" })).unwrap();
    let after = session.project().clone();
    assert!(run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 2, "path": file })).is_err());
    assert_eq!(session.project(), &after);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_clear_removes_the_pads_devices_in_one_undo() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-clear-{}", std::process::id()));
    let file = sample_wav(&folder, "snare.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/1/0", "path": file })).unwrap();
    let before = session.project().clone();
    assert_eq!(run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 1 })).unwrap()["pad"], 1);
    assert!(devices(&session)[0].as_group().unwrap().branches[1].devices.is_empty());
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_move_and_copy_carry_the_chain_note_and_choke() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-move-{}", std::process::id()));
    let file = sample_wav(&folder, "hat.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": file })).unwrap();
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 40 })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": 2 })).unwrap();
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 1 })).unwrap();
    let before = session.project().clone();

    // Move to the empty pad; the note and choke group travel, and the source is empty.
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 1 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert!(group.branches[0].devices.is_empty());
    assert_eq!(group.branches[0].key_low, 0, "the source falls back to its own pad note");
    assert_eq!(group.branches[1].key_low, 40);
    assert_eq!(group.branches[1].choke, 2);
    assert_eq!(group.branches[1].devices[0].sample_file(), Some(file.display().to_string().as_str()));
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &before);

    // A copy leaves the source and gives the destination's devices new ids.
    let before_copy = session.project().clone();
    run(&mut session, "pad.copy", json!({ "track": 1, "device": 0, "pad": 0, "to": 1 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(group.branches[0].devices[0].sample_file(), Some(file.display().to_string().as_str()));
    assert_eq!(group.branches[1].devices[0].sample_file(), Some(file.display().to_string().as_str()));
    assert_ne!(group.branches[0].devices[0].id, group.branches[1].devices[0].id);
    let after_copy = session.project().clone();
    assert!(
        run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 1 })).is_err(),
        "destination not empty"
    );
    assert_eq!(session.project(), &after_copy);
    undo_all(&mut session, 1);
    // The copy gave devices new ids, so undo leaves next_id where the copy put it.
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before_copy }, "one undo step");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_move_or_copy_onto_an_unused_pad_retunes_the_chain_and_keeps_its_id() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-unused-{}", std::process::id()));
    let file = sample_wav(&folder, "kick.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": file })).unwrap();
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 36 })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": 3 })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/0/1" })).unwrap();
    let original = session.project().clone();
    let source_id = device_at(devices(&session), &[0, 0, 0]).unwrap().id;
    let effect_id = device_at(devices(&session), &[0, 0, 1]).unwrap().id;
    // Map the pad's effect through a group macro; the mapping follows its device id.
    let mut mapped = original.clone();
    mapped.channels[0].devices[0].as_group_mut().unwrap().macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Id(effect_id),
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    let mut session = Session::new(mapped.clone());
    // Moving across banks onto an untouched pad (pad 75, key 75): the chain plays the
    // destination key, the Sampler root follows and the device ids stay.
    let before = session.project().clone();
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 75 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(group.branches[75].key_low, 75);
    assert_eq!(group.branches[75].key_high, 75);
    assert_eq!(group.branches[75].choke, 3);
    assert_eq!(group.branches[75].devices.len(), 2, "the effect follows its instrument");
    assert_eq!(group.branches[75].devices[0].id, source_id);
    assert_eq!(group.branches[75].devices[0].params[0], DeviceParam::new("root", 75.0));
    assert_eq!(group.branches[75].devices[1].id, effect_id);
    assert!(group.branches[0].devices.is_empty(), "the source becomes an empty pad");
    assert_eq!(group.macros[0].mappings[0].device, MappedDevice::Id(effect_id));
    let moved = session.project().clone();
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &before, "move is one undo step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &moved, "and one redo step");

    // Copying onto an untouched pad (pad 16, key 16) retunes the copy and gives its devices new ids.
    run(&mut session, "pad.copy", json!({ "track": 1, "device": 0, "pad": 75, "to": 16 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(group.branches[16].key_low, 16);
    assert_eq!(group.branches[16].devices[0].params[0], DeviceParam::new("root", 16.0));
    assert_eq!(group.branches[16].devices.len(), 2);
    assert_ne!(group.branches[16].devices[0].id, source_id);
    assert_ne!(group.branches[16].devices[1].id, effect_id);
    assert_eq!(group.macros[0].mappings[0].device, MappedDevice::Id(effect_id), "the source stays mapped");
    // A configured destination refuses both move and copy without changing anything.
    let after = session.project().clone();
    assert!(run(&mut session, "pad.copy", json!({ "track": 1, "device": 0, "pad": 16, "to": 75 })).is_err());
    assert!(run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 16, "to": 75 })).is_err());
    assert_eq!(session.project(), &after);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_swap_is_lossless_across_banks_and_keeps_identity_effects_and_mappings() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-swap-{}", std::process::id()));
    let kick = sample_wav(&folder, "kick.wav");
    let snare = sample_wav(&folder, "snare.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/3/0", "path": kick })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/80/0", "path": snare })).unwrap();
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 3, "key": 36 })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 3, "choke": 1 })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 80, "choke": 2 })).unwrap();
    run(&mut session, "branch.setVolume", json!({ "track": 1, "device": 0, "branch": 3, "db": -6.0206 })).unwrap();
    run(&mut session, "branch.rename", json!({ "track": 1, "device": 0, "branch": 80, "name": "Snare" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/3/1" })).unwrap();
    let effect = device_at(devices(&session), &[0, 3, 1]).unwrap().id;
    let mut project = session.project().clone();
    project.channels[0].devices[0].as_group_mut().unwrap().macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Id(effect),
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    let mut session = Session::new(project);
    let before_project = session.project().clone();
    run(&mut session, "pad.swap", json!({ "track": 1, "device": 0, "pad": 3, "to": 80 })).unwrap();
    let g = devices(&session)[0].as_group().unwrap().clone();
    // Slots keep their key ranges (pad 4's key 36, pad 81's key 80); everything else travels.
    assert_eq!(g.branches[3].devices[0].sample_file(), Some(snare.display().to_string().as_str()));
    assert_eq!(g.branches[3].devices[0].params[0], DeviceParam::new("root", 36.0));
    assert_eq!(g.branches[3].key_low, 36);
    assert_eq!(g.branches[3].choke, 2, "pad 81's choke group travels");
    assert_eq!(g.branches[3].name, "Snare");
    assert_eq!(g.branches[3].devices.len(), 1, "the snare has no effect; the kick's effect stays with the kick");
    assert_eq!(g.branches[3].volume, 1.0);
    assert_eq!(g.branches[80].devices[0].sample_file(), Some(kick.display().to_string().as_str()));
    assert_eq!(g.branches[80].devices[0].params[0], DeviceParam::new("root", 80.0));
    assert_eq!(g.branches[80].key_low, 80);
    assert_eq!(g.branches[80].choke, 1);
    assert_eq!(g.branches[80].name, "Pad 4");
    assert!((g.branches[80].volume - 0.5).abs() < 1e-4);
    assert_eq!(g.branches[80].devices.len(), 2);
    assert_eq!(g.macros[0].mappings.len(), 1);
    assert_eq!(g.macros[0].mappings[0].device, MappedDevice::Id(effect), "the macro mapping follows the effect's id");
    let swapped = session.project().clone();
    assert_ne!(before_project, swapped);
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &before_project, "swap is one undo step");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &swapped, "and one redo step");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_kit_sends_to_shared_returns_through_commands_and_undo() {
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let before = session.project().clone();
    let added = run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0, "name": "Echo" })).unwrap();
    assert_eq!((added["return"].as_u64(), added["name"].as_str()), (Some(0), Some("Echo")));
    // The return is a device group branch addressed after the 128 pads: 128 is return 0.
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/128/0" })).unwrap();
    run(&mut session, "device.setParam", json!({ "track": 1, "device": "0/128/0", "param": "gain", "value": -6.0206 }))
        .unwrap();
    run(&mut session, "pad.setSend", json!({ "track": 1, "device": 0, "pad": 1, "return": 0, "amount": 0.75 }))
        .unwrap();
    run(&mut session, "pad.setSend", json!({ "track": 1, "device": 0, "pad": 2, "return": 0, "amount": 0.25 }))
        .unwrap();
    run(&mut session, "pad.setReturnVolume", json!({ "track": 1, "device": 0, "return": 0, "db": -3 })).unwrap();
    run(&mut session, "pad.setReturnMute", json!({ "track": 1, "device": 0, "return": 0, "mute": true })).unwrap();
    run(&mut session, "pad.renameReturn", json!({ "track": 1, "device": 0, "return": 0, "name": "Hall" })).unwrap();
    let listed = run(&mut session, "track.devices", json!({ "track": 1 })).unwrap();
    let group = &listed[0];
    assert_eq!(group["returns"][0]["name"], "Hall");
    assert_eq!(group["returns"][0]["mute"], true);
    assert_eq!(group["returns"][0]["devices"][0]["path"], "0/128/0");
    assert_eq!(group["returns"][0]["devices"][0]["name"], "Utility");
    assert_eq!(group["branches"][1]["sends"], json!([0.75]));
    assert_eq!(group["branches"][2]["sends"], json!([0.25]));
    assert_eq!(group["branches"][0]["sends"], json!([0.0]));
    // Invalid routing is refused before it can be heard, changing nothing.
    let after = session.project().clone();
    for bad in [
        json!({ "track": 1, "device": 0, "pad": 0, "return": 0, "amount": 2.0 }),
        json!({ "track": 1, "device": 0, "pad": 0, "return": 9, "amount": 0.5 }),
        json!({ "track": 1, "device": 0, "pad": 128, "return": 0, "amount": 0.5 }),
    ] {
        assert!(run(&mut session, "pad.setSend", bad).is_err());
    }
    assert!(run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/128/1" })).is_err());
    assert_eq!(session.project(), &after);
    // Removing the return drops the send from every pad; undo restores both.
    run(&mut session, "pad.removeReturn", json!({ "track": 1, "device": 0, "return": 0 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert!(group.returns.is_empty());
    assert!(group.branches.iter().all(|b| b.sends.is_empty()));
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &after);
    undo_all(&mut session, 8);
    assert_eq!(session.project(), &Project { next_id: session.project().next_id, ..before });
    // Four returns at most, and only on a drum kit.
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    for _ in 0..4 {
        run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0 })).unwrap();
    }
    assert!(run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0 })).is_err());
    let mut other = Session::new(project(true));
    add(&mut other, "utility");
    // Not a drum kit: no returns.
    assert!(run(&mut other, "pad.addReturn", json!({ "track": 1, "device": 0 })).is_err());
}

#[test]
fn a_kit_preset_round_trips_returns_and_sends() {
    let dir = std::env::temp_dir().join(format!("suhina-kit-returns-preset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::new(project(true));
    session.set_library_base(dir.clone());
    run(&mut session, "device.addDrumKit", json!({ "track": 1, "name": "Send Kit" })).unwrap();
    run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0, "name": "Room" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/128/0" })).unwrap();
    run(&mut session, "pad.setSend", json!({ "track": 1, "device": 0, "pad": 3, "return": 0, "amount": 0.6 })).unwrap();
    run(&mut session, "pad.setReturnMute", json!({ "track": 1, "device": 0, "return": 0, "mute": true })).unwrap();
    run(&mut session, "device.savePreset", json!({ "track": 1, "device": 0, "name": "Send Kit" })).unwrap();
    let preset = dir.join("Presets/drum-kit/User/Send Kit.drum-kit.preset.suhina");
    assert!(preset.is_file());
    let mut target = Session::new(project(true));
    target.set_library_base(dir.clone());
    run(&mut target, "device.add", json!({ "track": 1, "preset": preset })).unwrap();
    let group = devices(&target)[0].as_group().unwrap().clone();
    assert_eq!(group.returns.len(), 1);
    assert_eq!(group.returns[0].name, "Room");
    assert!(group.returns[0].mute);
    assert_eq!(group.returns[0].devices[0].name, "Utility");
    assert_eq!(group.branches[3].sends, vec![0.6]);
    assert!(group.branches[2].sends.iter().all(|s| *s == 0.0), "dry pads stay dry");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_kit_preset_round_trips_midi_effects_and_layered_pads() {
    let dir = std::env::temp_dir().join(format!("suhina-kit-layers-preset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::new(project(true));
    session.set_library_base(dir.clone());
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/0" })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/4/0" })).unwrap();
    run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 4, "to": 0 })).unwrap();
    run(&mut session, "pad.setVelocityRange", json!({ "track": 1, "device": 0, "pad": 0, "low": 20, "high": 100 }))
        .unwrap();
    run(&mut session, "device.savePreset", json!({ "track": 1, "device": 0, "name": "Layer Kit" })).unwrap();
    let preset = dir.join("Presets/drum-kit/User/Layer Kit.drum-kit.preset.suhina");
    let mut target = Session::new(project(true));
    target.set_library_base(dir.clone());
    run(&mut target, "device.add", json!({ "track": 1, "preset": preset })).unwrap();
    let group = devices(&target)[0].as_group().unwrap().clone();
    let pad = &group.branches[0];
    assert_eq!((pad.velocity_low, pad.velocity_high), (20, 100));
    let layers = pad.devices[0].as_group().expect("the layered pad keeps its nested instrument group");
    assert_eq!(layers.branches.len(), 2);
    assert_eq!(names(&layers.branches[0].devices), ["Pitch", "Sampler"]);
    assert_eq!(names(&layers.branches[1].devices), ["FM Synth"]);
    assert!(group.branches[4].devices.is_empty(), "the emptied source pad stays empty");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pad_out_note_is_set_validated_and_survives_gestures_and_presets() {
    let dir = std::env::temp_dir().join(format!("suhina-pad-out-note-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::new(project(true));
    session.set_library_base(dir.clone());
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let set = run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 0, "note": 60 })).unwrap();
    assert_eq!(set["out_note"], 60);
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(group.branches[0].out_note, Some(60));
    let after = session.project().clone();
    assert!(run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 0, "note": 128 })).is_err());
    assert_eq!(session.project(), &after);
    // Moving the pad carries its outgoing note.
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 40 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(group.branches[40].out_note, Some(60));
    assert_eq!(group.branches[0].out_note, None);
    // Clearing with no note sets pass-through again.
    run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 40 })).unwrap();
    assert_eq!(devices(&session)[0].as_group().unwrap().branches[40].out_note, None);
    run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 40, "note": 61 })).unwrap();
    run(&mut session, "device.savePreset", json!({ "track": 1, "device": 0, "name": "Note Kit" })).unwrap();
    let mut target = Session::new(project(true));
    target.set_library_base(dir.clone());
    run(
        &mut target,
        "device.add",
        json!({ "track": 1, "preset": dir.join("Presets/drum-kit/User/Note Kit.drum-kit.preset.suhina") }),
    )
    .unwrap();
    assert_eq!(devices(&target)[0].as_group().unwrap().branches[40].out_note, Some(61));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sample_replacement_previews_cancels_and_commits_one_undoable_change() {
    let folder = std::env::temp_dir().join(format!("suhina-sample-replace-{}", std::process::id()));
    let original = sample_wav(&folder, "original.wav");
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": original })).unwrap();
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/0/1" })).unwrap();
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 36 })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": 2 })).unwrap();
    run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 0, "note": 40 })).unwrap();
    run(&mut session, "pad.addReturn", json!({ "track": 1, "device": 0 })).unwrap();
    run(&mut session, "pad.setSend", json!({ "track": 1, "device": 0, "pad": 0, "return": 0, "amount": 0.5 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/1/0", "path": original })).unwrap();
    let before = session.project().clone();
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let token = started["token"].as_u64().unwrap();
    assert_eq!(started["sample"].as_str(), Some(original.display().to_string().as_str()));
    assert_eq!(run(&mut session, "pad.sampleReplaceState", json!({})).unwrap()["active"], true);

    // An unreadable file leaves the pad unchanged and the replacement session open.
    let unreadable = folder.join("missing.wav");
    assert!(
        run(
            &mut session,
            "pad.previewSample",
            json!({ "track": 1, "device": 0, "pad": 0, "path": unreadable, "token": token })
        )
        .is_err()
    );
    assert_eq!(session.project().branches_at(0), before.branches_at(0));

    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate, "token": token }),
    )
    .unwrap();
    // The preview stays beside the project: the project still names the original sample until
    // it is accepted, while the replacement session names the candidate.
    assert_eq!(session.project(), &before, "a preview changes no project data");
    let replacement = session.sample_replacement().expect("the replacement session is active");
    assert_eq!(replacement.path.as_deref(), Some(candidate.as_path()));
    let state = run(&mut session, "pad.sampleReplaceState", json!({})).unwrap();
    assert_eq!(state["sample"].as_str(), Some(candidate.display().to_string().as_str()));
    assert_eq!(state["path"].as_str(), Some(candidate.display().to_string().as_str()));
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(group.branches[0].devices[0].sample_file(), Some(original.display().to_string().as_str()));
    assert_eq!(group.branches[0].devices.len(), 2, "the effect survives");
    assert_eq!(group.branches[0].key_low, 36);
    assert_eq!(group.branches[0].choke, 2);
    assert_eq!(group.branches[0].out_note, Some(40));
    assert_eq!(group.branches[0].sends, vec![0.5]);
    assert_eq!(group.returns.len(), 1);
    assert_eq!(group.branches[1].devices[0].sample_file(), Some(original.display().to_string().as_str()));

    // Cancel restores the original sound without an undo entry.
    let changes = session.change_count();
    run(&mut session, "pad.cancelSampleReplace", json!({ "track": 1, "device": 0, "pad": 0, "token": token })).unwrap();
    assert_eq!(session.project(), &before);
    assert_eq!(session.change_count(), changes, "cancel is not an edit");
    assert_eq!(run(&mut session, "pad.sampleReplaceState", json!({})).unwrap()["active"], false);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_ne!(session.project(), &before, "cancel left no undo entry: undo reaches the previous real edit");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &before);

    // A stale token and a newer replacement are refused without changing the project.
    let again = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let token2 = again["token"].as_u64().unwrap();
    assert_ne!(token, token2);
    let after_begin = session.project().clone();
    assert!(
        run(
            &mut session,
            "pad.previewSample",
            json!({ "track": 1, "device": 0, "pad": 0, "path": candidate, "token": token })
        )
        .is_err()
    );
    assert_eq!(session.project(), &after_begin);

    // Accept commits the previewed source as one undoable change.
    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate, "token": token2 }),
    )
    .unwrap();
    run(&mut session, "pad.acceptSampleReplace", json!({ "track": 1, "device": 0, "pad": 0, "token": token2 }))
        .unwrap();
    let accepted = session.project().clone();
    assert_eq!(
        devices(&session)[0].as_group().unwrap().branches[0].devices[0].sample_file(),
        Some(candidate.display().to_string().as_str())
    );
    undo_all(&mut session, 1);
    assert_eq!(session.project(), &before, "one undo step returns to the original sound");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &accepted);
    // Cancelling with no target names the active replacement and leaves the sound as it was.
    run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    run(&mut session, "pad.cancelSampleReplace", json!({})).unwrap();
    assert_eq!(run(&mut session, "pad.sampleReplaceState", json!({})).unwrap()["active"], false);
    assert_eq!(session.project(), &accepted);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn sample_replacement_preview_stays_out_of_saves_and_other_edits_undo() {
    let folder = std::env::temp_dir().join(format!("suhina-sample-preview-{}", std::process::id()));
    let original = sample_wav(&folder, "original.wav");
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": original })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/1/0", "path": original })).unwrap();
    let before = session.project().clone();
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let token = started["token"].as_u64().unwrap();
    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate, "token": token }),
    )
    .unwrap();
    // Saving the project during the audition writes the original sample, not the candidate.
    let saved = suhina_project_file::to_json(session.project());
    assert!(!saved.contains(&candidate.display().to_string()), "a preview is never saved");
    assert_eq!(suhina_project_file::from_json(&saved).unwrap(), before);
    // Another edit made during the audition keeps its own undo step, and undoing it never
    // resurrects the preview.
    run(&mut session, "branch.setVolume", json!({ "track": 1, "device": 0, "branch": 1, "db": -6.0 })).unwrap();
    let edited = session.project().clone();
    run(&mut session, "pad.cancelSampleReplace", json!({})).unwrap();
    assert_eq!(session.project(), &edited);
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before, "undoing another edit reaches the original sample");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(session.project(), &edited);
    // Beginning and cancelling without a preview does not change the project or its history.
    let changes = session.change_count();
    run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    run(&mut session, "pad.cancelSampleReplace", json!({})).unwrap();
    assert_eq!(session.project(), &edited);
    assert_eq!(session.change_count(), changes);
    // Accepting after another edit commits one step over the original sound with that edit kept.
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let token = started["token"].as_u64().unwrap();
    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate, "token": token }),
    )
    .unwrap();
    run(&mut session, "branch.setPan", json!({ "track": 1, "device": 0, "branch": 1, "pan": 0.5 })).unwrap();
    let with_pan = session.project().clone();
    run(&mut session, "pad.acceptSampleReplace", json!({ "track": 1, "device": 0, "pad": 0, "token": token })).unwrap();
    assert_eq!(
        devices(&session)[0].as_group().unwrap().branches[0].devices[0].sample_file(),
        Some(candidate.display().to_string().as_str())
    );
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &with_pan, "undo restores the original sample and keeps the pan");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &edited, "the earlier pan step's undo never holds the preview");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn sample_replacement_refuses_a_frozen_track() {
    let folder = std::env::temp_dir().join(format!("suhina-sample-frozen-{}", std::process::id()));
    let original = sample_wav(&folder, "original.wav");
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": original })).unwrap();
    let mut frozen_project = session.project().clone();
    frozen_project.tracks[0].frozen = true;
    let before = frozen_project.clone();
    let mut frozen = Session::new(frozen_project);
    let err = run(&mut frozen, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap_err();
    assert!(err.contains("frozen"), "{err}");
    let err = run(&mut frozen, "pad.previewSample", json!({ "track": 1, "device": 0, "pad": 0, "path": candidate }))
        .unwrap_err();
    assert!(err.contains("frozen"), "{err}");
    let err = run(&mut frozen, "pad.acceptSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap_err();
    assert!(err.contains("frozen"), "{err}");
    assert_eq!(frozen.project(), &before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn sample_replacement_refuses_a_removed_target_and_cleans_up() {
    let folder = std::env::temp_dir().join(format!("suhina-sample-remove-{}", std::process::id()));
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 2 })).unwrap();
    let token = started["token"].as_u64().unwrap();
    // Removing the target while a decode is pending makes the preview stale.
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 2 })).unwrap();
    let after_remove = session.project().clone();
    let err = run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 2, "path": candidate, "token": token }),
    )
    .unwrap_err();
    assert!(err.contains("pad changed") || err.contains("stale"), "{err}");
    assert_eq!(session.project(), &after_remove);
    assert_eq!(run(&mut session, "pad.sampleReplaceState", json!({})).unwrap()["active"], false);
    // Cancelling after the target is gone does not resurrect it.
    run(&mut session, "pad.cancelSampleReplace", json!({})).unwrap();
    assert_eq!(session.project(), &after_remove);
    // Removing the whole kit is the same: nothing is restored or written into another device.
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 3 })).unwrap();
    let token = started["token"].as_u64().unwrap();
    run(&mut session, "device.remove", json!({ "track": 1, "device": 0 })).unwrap();
    let after_kit_remove = session.project().clone();
    assert!(
        run(
            &mut session,
            "pad.previewSample",
            json!({ "track": 1, "device": 0, "pad": 3, "path": candidate, "token": token })
        )
        .is_err()
    );
    assert_eq!(session.project(), &after_kit_remove);
    assert!(run(&mut session, "pad.acceptSampleReplace", json!({})).is_err());
    let _ = std::fs::remove_dir_all(&folder);
}

trait ProjectBranches {
    fn branches_at(&self, index: usize) -> Branch;
}
impl ProjectBranches for Project {
    #[allow(clippy::unwrap_used)] // a test helper outside #[test] functions
    fn branches_at(&self, index: usize) -> Branch {
        self.channels[0].devices[index].as_group().unwrap().branches[0].clone()
    }
}

#[test]
fn moving_and_copying_to_a_slot_can_take_its_key_and_protects_configured_empty_pads() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-slot-key-{}", std::process::id()));
    let file = sample_wav(&folder, "kick.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 0, "path": file })).unwrap();
    // A round trip through an untouched pad restores slot 0's key and the Sampler root.
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 2, "destinationKey": true }))
        .unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(
        (
            group.branches[2].key_low,
            group.branches[2].devices[0].params.iter().find(|p| p.id == "root").map(|p| p.value)
        ),
        (2, Some(2.0))
    );
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 2, "to": 0, "destinationKey": true }))
        .unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(
        (
            group.branches[0].key_low,
            group.branches[0].devices[0].params.iter().find(|p| p.id == "root").map(|p| p.value)
        ),
        (0, Some(0.0))
    );
    assert!(group.branches[2].is_empty_untouched_pad(2));
    // A copy takes the destination slot's key too; the source stays.
    run(&mut session, "pad.copy", json!({ "track": 1, "device": 0, "pad": 0, "to": 3, "destinationKey": true }))
        .unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(
        (
            group.branches[3].key_low,
            group.branches[3].devices[0].params.iter().find(|p| p.id == "root").map(|p| p.value)
        ),
        (3, Some(3.0))
    );
    assert_eq!(
        (
            group.branches[0].key_low,
            group.branches[0].devices[0].params.iter().find(|p| p.id == "root").map(|p| p.value)
        ),
        (0, Some(0.0))
    );
    std::fs::remove_file(&file).unwrap();
    // A cleared pad keeps the original command's contract: its source key travels.
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 5 })).unwrap();
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 3, "to": 5 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap().clone();
    assert_eq!(group.branches[5].key_low, 3, "without destinationKey the moved pad keeps its key");
    // A cleared pad with edited settings is configured: copy and move refuse it rather than
    // overwrite the edits.
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 4 })).unwrap();
    run(&mut session, "branch.rename", json!({ "track": 1, "device": 0, "branch": 4, "name": "Edited" })).unwrap();
    let before = session.project().clone();
    assert!(
        run(&mut session, "pad.copy", json!({ "track": 1, "device": 0, "pad": 0, "to": 4 })).is_err(),
        "a configured empty destination refuses a copy"
    );
    assert!(
        run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 4 })).is_err(),
        "a configured empty destination refuses a move"
    );
    assert_eq!(session.project(), &before);
    let _ = std::fs::remove_dir_all(&folder);
}

fn render_session(session: &mut Session) -> suhina_engine::Renderer {
    let mut renderer = suhina_engine::Renderer::stopped(
        session.project(),
        &suhina_engine::AudioPool::default(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap_or_else(|e| panic!("renderer: {e:?}"));
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    renderer
}

fn rendered_peak(renderer: &mut suhina_engine::Renderer, blocks_count: usize) -> f32 {
    let mut peak = 0.0f32;
    let mut block = vec![0.0f32; 512 * 2];
    for _ in 0..blocks_count {
        block.fill(0.0);
        renderer.process(&mut block);
        peak = peak.max(block.iter().fold(0.0f32, |m, s| m.max(s.abs())));
    }
    peak
}

#[test]
fn a_replacement_preview_drop_auditions_while_stopped_and_a_failed_one_stays_silent() {
    let folder = std::env::temp_dir().join(format!("suhina-audition-drop-{}", std::process::id()));
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let mut renderer = render_session(&mut session);
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate.display().to_string(), "token": started["token"] }),
    )
    .unwrap();
    assert!(rendered_peak(&mut renderer, 5) > 0.001, "the previewed candidate sounds while the transport is stopped");

    // A failed or stale candidate starts no audition and leaves the output silent.
    let mut other = Session::new(project(true));
    run(&mut other, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let mut other_renderer = render_session(&mut other);
    let started = run(&mut other, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    assert!(
        run(
            &mut other,
            "pad.previewSample",
            json!({ "track": 1, "device": 0, "pad": 0, "path": folder.join("missing.wav").display().to_string(), "token": started["token"] }),
        )
        .is_err()
    );
    assert!(rendered_peak(&mut other_renderer, 5) < 1e-6);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn rejecting_a_changed_audition_target_removes_its_preview_from_playback() {
    let folder = std::env::temp_dir().join(format!("suhina-audition-stale-{}", std::process::id()));
    let candidate = sample_wav(&folder, "candidate.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let mut renderer = render_session(&mut session);
    let started = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": candidate.display().to_string(), "token": started["token"] }),
    )
    .unwrap();
    // Let the audition's bounded preview note and short sample finish.
    let _ = rendered_peak(&mut renderer, 25);
    // A live mixer edit changes the pad branch while the preview overlay remains in playback.
    run(&mut session, "branch.setPan", json!({ "track": 1, "device": 0, "branch": 0, "pan": 0.25 })).unwrap();
    assert!(
        run(&mut session, "pad.acceptSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).is_err(),
        "the changed pad makes the audition stale"
    );
    assert!(session.sample_replacement().is_none());
    assert_eq!(
        session.project().channels[0].devices[0].as_group().unwrap().branches[0].pan,
        0.25,
        "the pan edit stays"
    );
    let _ = rendered_peak(&mut renderer, 2);
    // Triggering the (originally silent) pad now plays the project, not the rejected candidate.
    run(&mut session, "preview.noteOn", json!({ "track": 1, "key": 0, "velocity": 100, "length": 0.5 })).unwrap();
    assert!(rendered_peak(&mut renderer, 8) < 1e-6, "the rejected preview is no longer heard");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_takes_midi_effects_before_its_instrument_and_sample_loading_follows_them() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-midi-effects-{}", std::process::id()));
    let first = sample_wav(&folder, "kick.wav");
    let second = sample_wav(&folder, "snare.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let added = run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/0" })).unwrap();
    assert_eq!(added["device"], "0/0/0");
    run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/1" })).unwrap();
    let branch = devices(&session)[0].as_group().unwrap().branches[0].clone();
    assert_eq!(names(&branch.devices), ["Pitch", "Pitch", "Sampler"]);
    let before = session.project().clone();
    assert!(
        run(&mut session, "device.add", json!({ "track": 1, "id": "pitch", "position": "0/0/3" })).is_err(),
        "a MIDI effect after the pad's instrument is refused"
    );
    assert_eq!(session.project(), &before);
    let loaded =
        run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 0, "path": first })).unwrap();
    assert_eq!(loaded["device"], "0/0/2", "the sample loads into the Sampler after the MIDI effects");
    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 5 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap();
    let sampler = &group.branches[0].devices[2];
    assert_eq!(sampler.sample_file(), Some(first.display().to_string().as_str()));
    assert_eq!(sampler.params.iter().find(|p| p.id == "root").unwrap().value, 5.0);
    // Replacement audition works through the MIDI effects in front of the Sampler.
    let begin = run(&mut session, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let preview = run(
        &mut session,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": second, "token": begin["token"] }),
    )
    .unwrap();
    assert_eq!(preview["path"], second.display().to_string());
    run(&mut session, "pad.acceptSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(names(&group.branches[0].devices), ["Pitch", "Pitch", "Sampler"]);
    assert_eq!(group.branches[0].devices[2].sample_file(), Some(second.display().to_string().as_str()));
    undo_all(&mut session, 1);
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(group.branches[0].devices[2].sample_file(), Some(first.display().to_string().as_str()));
    // An audio effect still appends after the instrument, and clearing removes the whole chain.
    run(&mut session, "device.add", json!({ "track": 1, "id": "utility", "position": "0/0/3" })).unwrap();
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!(names(&group.branches[0].devices), ["Pitch", "Pitch", "Sampler", "Utility"]);
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    assert!(devices(&session)[0].as_group().unwrap().branches[0].devices.is_empty());
    undo_all(&mut session, 1);
    assert_eq!(
        names(&devices(&session)[0].as_group().unwrap().branches[0].devices),
        ["Pitch", "Pitch", "Sampler", "Utility"]
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_layers_another_pad_in_a_nested_instrument_group_and_reuses_it() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-layer-{}", std::process::id()));
    let first = sample_wav(&folder, "kick.wav");
    let second = sample_wav(&folder, "click.wav");
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 0, "path": first })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 4, "path": second })).unwrap();
    run(&mut session, "branch.rename", json!({ "track": 1, "device": 0, "branch": 0, "name": "Kick" })).unwrap();
    run(&mut session, "pad.setChoke", json!({ "track": 1, "device": 0, "pad": 0, "choke": 2 })).unwrap();
    run(&mut session, "pad.setOutNote", json!({ "track": 1, "device": 0, "pad": 0, "note": 60 })).unwrap();
    run(&mut session, "pad.setVelocityRange", json!({ "track": 1, "device": 0, "pad": 0, "low": 10, "high": 100 }))
        .unwrap();
    let before = session.project().clone();
    let layered = run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 4, "to": 0 })).unwrap();
    assert_eq!(layered["layered"], true);
    let group = devices(&session)[0].as_group().unwrap().clone();
    let destination = &group.branches[0];
    assert_eq!(
        (destination.name.as_str(), destination.key_low, destination.choke, destination.out_note),
        ("Kick", 0, 2, Some(60))
    );
    assert_eq!((destination.velocity_low, destination.velocity_high), (10, 100));
    let layers = destination.devices[0].as_group().expect("a nested Layers instrument group");
    assert_eq!(layers.branches.len(), 2);
    assert_eq!(layers.branches[0].devices[0].sample_file(), Some(first.display().to_string().as_str()));
    assert_eq!(layers.branches[1].devices[0].sample_file(), Some(second.display().to_string().as_str()));
    assert_eq!(
        layers.branches[1].devices[0].params.iter().find(|p| p.id == "root").unwrap().value,
        0.0,
        "the layered Sampler root follows the destination key"
    );
    assert!(group.branches[4].is_empty_untouched_pad(4), "the source pad is empty at its own index");
    // Another layer joins the same nested group instead of nesting deeper.
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/5/0" })).unwrap();
    run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 5, "to": 0 })).unwrap();
    let layers = devices(&session)[0].as_group().unwrap().branches[0].devices[0].as_group().unwrap().clone();
    assert_eq!(layers.branches.len(), 3);
    assert!(matches!(&layers.branches[2].devices[0].kind, DeviceKind::Builtin(id) if id == "fm-synth"));
    // Moving the layered pad retunes every Sampler that followed its old key.
    run(&mut session, "pad.move", json!({ "track": 1, "device": 0, "pad": 0, "to": 2, "destinationKey": true }))
        .unwrap();
    let moved = devices(&session)[0].as_group().unwrap().branches[2].clone();
    let layers = moved.devices[0].as_group().unwrap();
    let roots: Vec<f64> = layers
        .branches
        .iter()
        .filter_map(|branch| {
            branch.devices.iter().find_map(|device| {
                matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
                    .then(|| device.params.iter().find(|p| p.id == "root").unwrap().value)
            })
        })
        .collect();
    assert_eq!(roots, vec![2.0, 2.0]);
    undo_all(&mut session, 4);
    assert_eq!(session.project().channels[0].devices, before.channels[0].devices);
    // Empty pads and the same pad are refused without changing anything.
    run(&mut session, "pad.clear", json!({ "track": 1, "device": 0, "pad": 1 })).unwrap();
    let after = session.project().clone();
    assert!(run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 0, "to": 0 })).is_err());
    assert!(run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 1, "to": 0 })).is_err());
    assert!(run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 0, "to": 1 })).is_err());
    assert_eq!(session.project(), &after);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn changing_or_layering_a_pad_does_not_retune_a_nested_drum_kit() {
    let inner_pads: Vec<Branch> = (0..MAX_DRUM_PADS)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
            sampler.params = vec![DeviceParam::new("root", f64::from(i as u8)), DeviceParam::new("playback", 1.0)];
            pad.devices.push(sampler);
            pad
        })
        .collect();
    let inner = Device::drum_kit("Nested", inner_pads);
    let mut outer_pads: Vec<Branch> =
        (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    outer_pads[2].devices.push(inner);
    let mut project = project(true);
    project.channels[0].devices.push(Device::drum_kit("Kit", outer_pads));
    project.assign_ids().unwrap();
    let mut session = Session::new(project);

    run(&mut session, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 2, "key": 5 })).unwrap();
    let inner = devices(&session)[0].as_group().unwrap().branches[2].devices[0].as_group().unwrap().clone();
    let root = |pad: usize| inner.branches[pad].devices[0].params.iter().find(|p| p.id == "root").unwrap().value;
    assert_eq!(root(2), 2.0, "the nested kit's pad keeps its own root");
    assert_eq!(root(5), 5.0);

    // Layering the pad into another keeps the nested kit's pad roots too.
    run(&mut session, "device.add", json!({ "track": 1, "id": "fm-synth", "position": "0/4/0" })).unwrap();
    run(&mut session, "pad.layer", json!({ "track": 1, "device": 0, "pad": 4, "to": 2 })).unwrap();
    let layered = devices(&session)[0].as_group().unwrap().branches[2].devices[0].as_group().unwrap().clone();
    let nested = layered.branches[0].devices[0].as_group().expect("the nested drum kit travels in a layer");
    assert_eq!(
        nested.branches[2].devices[0].params.iter().find(|p| p.id == "root").unwrap().value,
        2.0,
        "layering the outer pad does not retune the nested kit"
    );
    assert_eq!(nested.branches[5].devices[0].params.iter().find(|p| p.id == "root").unwrap().value, 5.0);
}

#[test]
fn pad_velocity_range_is_validated_and_undoes_one_step() {
    let mut session = Session::new(project(true));
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    let before = session.project().clone();
    let set =
        run(&mut session, "pad.setVelocityRange", json!({ "track": 1, "device": 0, "pad": 0, "low": 30, "high": 90 }))
            .unwrap();
    assert_eq!(set, json!({ "pad": 0, "velocity_low": 30, "velocity_high": 90 }));
    let group = devices(&session)[0].as_group().unwrap();
    assert_eq!((group.branches[0].velocity_low, group.branches[0].velocity_high), (30, 90));
    let after = session.project().clone();
    for bad in [
        json!({ "track": 1, "device": 0, "pad": 0, "low": 0, "high": 90 }),
        json!({ "track": 1, "device": 0, "pad": 0, "low": 30, "high": 128 }),
        json!({ "track": 1, "device": 0, "pad": 0, "low": 90, "high": 30 }),
        json!({ "track": 1, "device": 0, "pad": 0, "low": 30 }),
        json!({ "track": 1, "device": 0, "pad": 128, "low": 30, "high": 90 }),
    ] {
        assert!(run(&mut session, "pad.setVelocityRange", bad).is_err());
    }
    assert_eq!(session.project(), &after);
    // A drag's calls with one gesture make one undo step.
    run(
        &mut session,
        "pad.setVelocityRange",
        json!({ "track": 1, "device": 0, "pad": 0, "low": 20, "high": 90, "gesture": "velocity-drag" }),
    )
    .unwrap();
    run(
        &mut session,
        "pad.setVelocityRange",
        json!({ "track": 1, "device": 0, "pad": 0, "low": 10, "high": 90, "gesture": "velocity-drag" }),
    )
    .unwrap();
    run(&mut session, "history.endGesture", json!({ "gesture": "velocity-drag" })).unwrap();
    undo_all(&mut session, 1);
    assert_eq!(session.project().channels[0].devices, after.channels[0].devices);
    undo_all(&mut session, 1);
    assert_eq!(session.project().channels[0].devices, before.channels[0].devices);
}

#[test]
fn a_c1_clip_note_plays_the_sample_loaded_on_its_pad() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-c1-play-{}", std::process::id()));
    let kick = sample_wav(&folder, "kick.wav");
    let make = |key: u8| {
        let project = suhina_test_support::ProjectBuilder::new()
            .midi_track(1, "Drums")
            .notes(1, "Drums", 4.0, vec![Note::new(1.0, 0.25, key, 100.0 / 127.0)])
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .build_without_ids();
        let mut session = Session::new(project);
        run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
        run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 36, "path": kick })).unwrap();
        let out = suhina_engine::render_offline_from(
            session.project(),
            suhina_engine::RenderInputs::from_audio(session.audio(), suhina_session::devices()),
            48_000,
            512,
            None,
        )
        .unwrap();
        out.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    let c1 = make(36);
    let unused = make(37);
    assert!(c1 > 0.001, "the C1 clip note plays the kick loaded on Pad 37");
    assert!(unused < 1e-6, "an unused key's clip note stays silent");

    // The pad's play button (preview.noteOn) plays the same kick through the same pad.
    let project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids();
    let mut session = Session::new(project);
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 36, "path": kick })).unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    run(&mut session, "preview.noteOn", json!({ "track": 1, "key": 36, "velocity": 100, "length": 0.5 })).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    let mut audition = 0.0f32;
    for _ in 0..8 {
        renderer.process(&mut block);
        audition = audition.max(block.iter().fold(0.0f32, |m, s| m.max(s.abs())));
    }
    let _ = std::fs::remove_dir_all(&folder);
    assert!(audition > 0.001, "the pad audition plays the same kick");
}

#[test]
fn a_drum_kits_pad_read_heads_publish_at_their_own_paths_for_clip_playback() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-heads-clip-{}", std::process::id()));
    let kick = sample_wav(&folder, "kick.wav");
    let snare = sample_wav(&folder, "snare.wav");
    let project = suhina_test_support::ProjectBuilder::new()
        .midi_track(1, "Drums")
        .notes(
            1,
            "Take",
            4.0,
            vec![Note::new(0.0, 1.0, 36, 1.0), Note::new(0.0, 0.5, 36, 0.8), Note::new(0.0, 0.5, 38, 1.0)],
        )
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build_without_ids();
    let mut session = Session::new(project);
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 36, "path": kick })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 38, "path": snare })).unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    run(&mut session, "transport.play", json!({})).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let monitor = session.player().unwrap().meter_monitor_arc();
    let kick_path = [0, 36, 0];
    let snare_path = [0, 38, 0];
    let kick_heads = monitor.sample_positions_at(TrackId(1), &kick_path);
    let snare_heads = monitor.sample_positions_at(TrackId(1), &snare_path);
    assert!(kick_heads.iter().flatten().count() >= 2, "two overlapping hits have two voices");
    assert!(snare_heads.iter().flatten().count() >= 1, "the other pad's voice is its own");
    assert_eq!(monitor.sample_positions_at(TrackId(1), &[0, 0, 0]), [None; 32], "an untouched pad has none");
    assert_eq!(monitor.sample_positions_at(TrackId(1), &[0]), [None; 32], "the kit is not a Sampler itself");
    assert_eq!(monitor.sample_positions(TrackId(1), 0), [None; 32], "the top-level device is the kit");
    let first_kick = kick_heads.into_iter().flatten().next().unwrap();
    let first_snare = snare_heads.into_iter().flatten().next().unwrap();
    renderer.process(&mut block);
    let later_kick = monitor.sample_positions_at(TrackId(1), &kick_path).into_iter().flatten().next().unwrap();
    let later_snare = monitor.sample_positions_at(TrackId(1), &snare_path).into_iter().flatten().next().unwrap();
    assert!(later_kick > first_kick, "the kick's voice advances");
    assert!(later_snare > first_snare, "the snare's voice advances");
    // The short samples end; no stale head stays on either pad.
    for _ in 0..20 {
        renderer.process(&mut block);
    }
    assert_eq!(monitor.sample_positions_at(TrackId(1), &kick_path), [None; 32]);
    assert_eq!(monitor.sample_positions_at(TrackId(1), &snare_path), [None; 32]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_pad_audition_and_another_pads_hit_keep_their_own_read_heads() {
    let folder = std::env::temp_dir().join(format!("suhina-pad-heads-preview-{}", std::process::id()));
    let kick = sample_wav(&folder, "kick.wav");
    let snare = sample_wav(&folder, "snare.wav");
    let project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids();
    let mut session = Session::new(project);
    run(&mut session, "device.addDrumKit", json!({ "track": 1 })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 36, "path": kick })).unwrap();
    run(&mut session, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 38, "path": snare })).unwrap();
    let mut renderer =
        suhina_engine::Renderer::stopped(session.project(), session.audio(), 48_000, suhina_session::devices())
            .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    run(&mut session, "preview.noteOn", json!({ "track": 1, "key": 36, "velocity": 100, "length": 0.5 })).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let monitor = session.player().unwrap().meter_monitor_arc();
    let (kick_path, snare_path) = ([0, 36, 0], [0, 38, 0]);
    let before = monitor.sample_positions_at(TrackId(1), &kick_path).into_iter().flatten().next().unwrap();
    assert_eq!(monitor.sample_positions_at(TrackId(1), &snare_path), [None; 32], "the other pad is silent");
    renderer.process(&mut block);
    let after = monitor.sample_positions_at(TrackId(1), &kick_path).into_iter().flatten().next().unwrap();
    assert!(after > before, "the pad audition advances its own read head");
    // A second pad hit alongside the first does not move the first Sampler's head.
    run(&mut session, "preview.noteOn", json!({ "track": 1, "key": 38, "velocity": 100, "length": 0.5, "add": true }))
        .unwrap();
    renderer.process(&mut block);
    let kick_now = monitor.sample_positions_at(TrackId(1), &kick_path).into_iter().flatten().next().unwrap();
    let snare_now = monitor.sample_positions_at(TrackId(1), &snare_path).into_iter().flatten().next().unwrap();
    assert!(kick_now > after, "the first pad's head keeps advancing");
    assert!(snare_now < kick_now, "the second pad's head started at its own sample position");
    // A standalone Sampler still publishes at its top-level path.
    let mut plain = Session::new(suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids());
    run(&mut plain, "device.add", json!({ "track": 1, "id": "sampler" })).unwrap();
    run(&mut plain, "device.loadSample", json!({ "track": 1, "device": 0, "path": kick })).unwrap();
    let mut plain_renderer =
        suhina_engine::Renderer::stopped(plain.project(), plain.audio(), 48_000, suhina_session::devices()).unwrap();
    plain.attach_player(suhina_session::Player::new(plain_renderer.controller(), None));
    run(&mut plain, "preview.noteOn", json!({ "track": 1, "key": 60, "velocity": 100, "length": 0.5 })).unwrap();
    plain_renderer.process(&mut block);
    let plain_monitor = plain.player().unwrap().meter_monitor_arc();
    assert!(plain_monitor.sample_positions_at(TrackId(1), &[0]).into_iter().flatten().next().is_some());
    assert!(plain_monitor.sample_position(TrackId(1), 0).is_some());
    let _ = std::fs::remove_dir_all(&folder);
}
