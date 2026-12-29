// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device group's macros through the commands (docs/spec/device-groups.md › Macros):
//! mapping, applying, the refusal on mapped parameters, nested groups, the file and undo.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::{Value, json};
use suhina_model::*;
use suhina_session::Session;

use crate::support::run;

/// One audio track whose chain is a group holding an overdrive and a compressor.
fn session() -> Session {
    let branch = Branch {
        devices: vec![
            Device::new("Overdrive", DeviceKind::Builtin("overdrive".into())),
            Device::new("Compressor", DeviceKind::Builtin("compressor".into())),
        ],
        ..Branch::new("A")
    };
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Drums")
        }],
        channels: vec![Channel {
            devices: vec![Device::group("Crush", DeviceGroup::with_branches(vec![branch]))],
            ..Channel::new(ChannelId(1), "C1")
        }],
        ..Project::default()
    };
    Session::new(project)
}

fn devices(session: &Session) -> &[Device] {
    &session.project().channels[0].devices
}

/// The stored value of `param` of the device at `path`.
fn value(session: &Session, path: &[usize], param: &str) -> Option<f64> {
    device_at(devices(session), path)?.params.iter().rev().find(|p| p.id == param).map(|p| p.value)
}

/// What a built-in device's parameter is at `travel` on its knob.
fn at_travel(device: &str, param: &str, travel: f64) -> f64 {
    let info = suhina_device_registry::info(device).unwrap();
    info.params[info.param_index(param).unwrap()].from_normalized(travel)
}

fn set_macro(session: &mut Session, device: Value, number: usize, value: f64) -> Value {
    run(
        session,
        "device.setParam",
        json!({ "track": 1, "device": device, "param": format!("macro.{number}"), "value": value }),
    )
    .unwrap()
}

#[test]
fn a_macro_moves_its_parameters_over_their_travel() {
    let mut s = session();
    let drive = at_travel("overdrive", "drive", 0.0);
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive" }))
        .unwrap();
    // Mapping sets the parameter for the macro's value now (0, the bottom of its range).
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(drive));
    // An inverted range on the compressor's threshold, by its device id.
    let id = device_at(devices(&s), &[0, 0, 1]).unwrap().id.0;
    let mapped = run(
        &mut s,
        "macro.map",
        json!({ "track": 1, "device": 0, "macro": 1, "target": { "id": id }, "param": "threshold", "min": 0.8, "max": 0.2 }),
    )
    .unwrap();
    assert_eq!(mapped["target"], "0/0/1");
    assert_eq!(mapped["mappings"], 2);

    set_macro(&mut s, json!(0), 1, 0.5);
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.5)));
    let threshold = value(&s, &[0, 0, 1], "threshold").unwrap();
    assert!((threshold - at_travel("compressor", "threshold", 0.5)).abs() < 1e-9);
    set_macro(&mut s, json!(0), 1, 1.0);
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 1.0)));
    let threshold = value(&s, &[0, 0, 1], "threshold").unwrap();
    assert!((threshold - at_travel("compressor", "threshold", 0.2)).abs() < 1e-9, "inverted: {threshold}");
    // A macro by its knob's position, as the panel sends it.
    run(&mut s, "device.setParam", json!({ "track": 1, "device": 0, "param": "macro.1", "normalized": 0.25 })).unwrap();
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.25)));

    let listed = run(&mut s, "macro.list", json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(listed["macros"].as_array().unwrap().len(), 8);
    let first = &listed["macros"][0];
    assert_eq!(first["name"], "Macro 1");
    assert_eq!(first["value"], 0.25);
    assert_eq!(first["mappings"][0]["name"], "Overdrive");
    assert_eq!(first["mappings"][0]["device"], "0/0/0");
    assert_eq!(first["mappings"][0]["target"], "0/0");
    assert_eq!(first["mappings"][0]["value"], at_travel("overdrive", "drive", 0.25));
    assert_eq!(first["mappings"][1]["min"], 0.8);
    assert!(listed["macros"][1]["mappings"].as_array().unwrap().is_empty());
}

#[test]
fn a_choice_takes_the_nearest_step() {
    let mut s = session();
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility", "position": "0/0/2" })).unwrap();
    // The Utility's channel is a choice of four.
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 2, "target": "0/2", "param": "channel" }))
        .unwrap();
    for (macro_, step) in [(0.0, 0.0), (0.3, 1.0), (0.37, 1.0), (0.5, 2.0), (0.9, 3.0)] {
        set_macro(&mut s, json!(0), 2, macro_);
        assert_eq!(value(&s, &[0, 0, 2], "channel"), Some(step), "macro at {macro_}");
    }
}

#[test]
fn a_mapped_parameter_has_one_source() {
    let mut s = session();
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 3, "target": "0/0", "param": "drive" }))
        .unwrap();
    // Set by hand: refused, naming the macro; several at once too.
    let error =
        run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "drive", "value": 0.5 }))
            .unwrap_err();
    assert!(error.contains("macro 3") && error.contains("Macro 3"), "{error}");
    let error =
        run(&mut s, "device.setParams", json!({ "track": 1, "device": "0/0/0", "ids": ["drive"], "values": [0.5] }))
            .unwrap_err();
    assert!(error.contains("macro 3"), "{error}");
    // Another parameter of the same device is free.
    assert!(
        run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "tone", "value": 0.5 })).is_ok()
    );
    // A second mapping of it, by the same macro or another, is refused.
    let twice = json!({ "track": 1, "device": 0, "macro": 4, "target": "0/0", "param": "drive" });
    assert!(run(&mut s, "macro.map", twice).unwrap_err().contains("mapped already"));
    let again = json!({ "track": 1, "device": 0, "macro": 3, "target": "0/0", "param": "drive" });
    assert!(run(&mut s, "macro.map", again).is_err());
    // Unmapped, it keeps its value and is set by hand again.
    set_macro(&mut s, json!(0), 3, 1.0);
    let top = value(&s, &[0, 0, 0], "drive");
    run(&mut s, "macro.unmap", json!({ "track": 1, "device": 0, "macro": 3, "target": "0/0", "param": "drive" }))
        .unwrap();
    assert_eq!(value(&s, &[0, 0, 0], "drive"), top);
    set_macro(&mut s, json!(0), 3, 0.0);
    assert_eq!(value(&s, &[0, 0, 0], "drive"), top, "no longer follows the macro");
    assert!(
        run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "drive", "value": 0.5 }))
            .is_ok()
    );
    let missing = json!({ "track": 1, "device": 0, "macro": 3, "target": "0/0", "param": "drive" });
    assert!(run(&mut s, "macro.unmap", missing).unwrap_err().contains("does not map"));
}

#[test]
fn bad_requests_are_refused_and_change_nothing() {
    let mut s = session();
    let before = s.project().clone();
    for (params, says) in [
        (json!({ "track": 1, "device": 0, "macro": 0, "target": "0/0", "param": "drive" }), "macro must be"),
        (json!({ "track": 1, "device": 0, "macro": 9, "target": "0/0", "param": "drive" }), "macro must be"),
        (json!({ "track": 1, "device": "0/0/0", "macro": 1, "target": "0/0", "param": "drive" }), "not a device group"),
        (json!({ "track": 1, "device": 0, "macro": 1, "target": "0/5", "param": "drive" }), "target must be"),
        (json!({ "track": 1, "device": 0, "macro": 1, "target": 0, "param": "drive" }), "target must be"),
        (json!({ "track": 1, "device": 0, "macro": 1, "target": { "id": 999 }, "param": "drive" }), "no device"),
        (json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "nope" }), "no parameter"),
        (json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive", "min": 1.5 }), "min must be"),
    ] {
        let error = run(&mut s, "macro.map", params.clone()).unwrap_err();
        assert!(error.contains(says), "{params}: {error}");
    }
    assert!(run(&mut s, "macro.rename", json!({ "track": 1, "device": 0, "macro": 9, "name": "x" })).is_err());
    assert_eq!(s.project(), &before);
}

#[test]
fn a_macro_holds_thirty_two_mappings() {
    let mut s = session();
    let info = suhina_device_registry::info("overdrive").unwrap();
    // Thirty-two overdrives in the branch, one mapping each.
    let mut group = devices(&s)[0].as_group().cloned().unwrap();
    group.branches[0].devices =
        (0..33).map(|_| Device::new("Overdrive", DeviceKind::Builtin("overdrive".into()))).collect();
    let mut p = s.project().clone();
    p.channels[0].devices[0].kind = DeviceKind::Group(Box::new(group));
    s = Session::new(p);
    let param = &info.params[0].id;
    for n in 0..32 {
        let mapped = json!({ "track": 1, "device": 0, "macro": 1, "target": format!("0/{n}"), "param": param });
        run(&mut s, "macro.map", mapped).unwrap();
    }
    let one_more = json!({ "track": 1, "device": 0, "macro": 1, "target": "0/32", "param": param });
    assert!(run(&mut s, "macro.map", one_more).unwrap_err().contains("at most 32"));
}

#[test]
fn an_outer_macro_drives_a_nested_groups_macro() {
    let mut s = session();
    // The group goes inside another: Outer › branch 0 › Crush › branch 0 › Overdrive.
    run(&mut s, "device.group", json!({ "track": 1, "device": 0, "name": "Outer" })).unwrap();
    run(&mut s, "macro.map", json!({ "track": 1, "device": "0/0/0", "macro": 1, "target": "0/0", "param": "drive" }))
        .unwrap();
    run(
        &mut s,
        "macro.map",
        json!({ "track": 1, "device": 0, "macro": 5, "target": "0/0", "param": "macro.1", "min": 0.0, "max": 0.5 }),
    )
    .unwrap();
    // The inner macro follows the outer one, and is refused when set by hand.
    let error =
        run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "macro.1", "value": 1 }))
            .unwrap_err();
    assert!(error.contains("Outer"), "{error}");
    set_macro(&mut s, json!(0), 5, 1.0);
    assert_eq!(value(&s, &[0, 0, 0], "macro.1"), Some(0.5));
    assert_eq!(value(&s, &[0, 0, 0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.5)));
    // The overdrive itself can be mapped by the outer group's macro only if the inner one does not
    // map it already.
    let deep = json!({ "track": 1, "device": 0, "macro": 6, "target": "0/0/0/0", "param": "drive" });
    assert!(run(&mut s, "macro.map", deep).unwrap_err().contains("mapped already"));
}

#[test]
fn macro_edits_are_undone_saved_and_read_back() {
    let mut s = session();
    let before = s.project().clone();
    run(&mut s, "macro.rename", json!({ "track": 1, "device": 0, "macro": 2, "name": "Crunch" })).unwrap();
    run(
        &mut s,
        "macro.map",
        json!({ "track": 1, "device": 0, "macro": 2, "target": "0/0", "param": "drive", "min": 0.1, "max": 0.9 }),
    )
    .unwrap();
    // A drag of the macro: one undo step for all its frames.
    for v in [0.2, 0.4, 0.6] {
        run(
            &mut s,
            "device.setParam",
            json!({ "track": 1, "device": 0, "param": "macro.2", "value": v, "gesture": "drag" }),
        )
        .unwrap();
    }
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.1 + 0.8 * 0.6)));

    // The file keeps the name, the mapping, the macro's value and the resulting value.
    let dir = std::env::temp_dir().join(format!("suhina-macros-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("macros.suhina");
    run(&mut s, "project.save", json!({ "path": path.display().to_string() })).unwrap();
    let (opened, _) = Session::open(&path).unwrap();
    let group = devices(&opened)[0].as_group().unwrap();
    assert_eq!(group.macros[1].name, "Crunch");
    assert_eq!(group.macros[1].mappings.len(), 1);
    assert_eq!((group.macros[1].mappings[0].min, group.macros[1].mappings[0].max), (0.1, 0.9));
    assert_eq!(value(&opened, &[0], "macro.2"), Some(0.6));
    assert_eq!(value(&opened, &[0, 0, 0], "drive"), value(&s, &[0, 0, 0], "drive"));
    let _ = std::fs::remove_dir_all(&dir);

    // Undo: the drag, the mapping (the drive goes back), the name.
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(value(&s, &[0], "macro.2"), None);
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.1)));
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert!(devices(&s)[0].as_group().unwrap().macros[1].mappings.is_empty());
    assert_eq!(value(&s, &[0, 0, 0], "drive"), None);
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(s.project(), &before);
}

#[test]
fn the_randomizer_leaves_a_mapped_parameter_to_its_macro() {
    // The group holds an FM synth, the one device with a randomizer.
    let synth = || {
        let mut p = session().project().clone();
        let group = p.channels[0].devices[0].as_group().cloned().unwrap();
        let mut group = group;
        group.branches[0].devices = vec![Device::new("FM", DeviceKind::Builtin("fm-synth".into()))];
        p.channels[0].devices[0].kind = DeviceKind::Group(Box::new(group));
        Session::new(p)
    };
    let randomize = json!({ "track": 1, "device": "0/0/0", "seed": 5 });
    // Which parameters the randomizer moves from this seed, unmapped.
    let mut free = synth();
    let before = device_at(devices(&free), &[0, 0, 0]).unwrap().params.clone();
    run(&mut free, "device.randomize", randomize.clone()).unwrap();
    let after = &device_at(devices(&free), &[0, 0, 0]).unwrap().params;
    let moved: Vec<String> = after
        .iter()
        .filter(|p| before.iter().rev().find(|b| b.id == p.id).is_none_or(|b| b.value != p.value))
        .map(|p| p.id.clone())
        .collect();
    assert!(moved.len() > 1, "{moved:?}");
    // Mapped, the first of them follows its macro alone; the others still move.
    let mut s = synth();
    let param = &moved[0];
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": param })).unwrap();
    let held = value(&s, &[0, 0, 0], param);
    let done = run(&mut s, "device.randomize", randomize).unwrap();
    assert_eq!(done["changed"].as_u64().unwrap() as usize, moved.len() - 1);
    assert_eq!(value(&s, &[0, 0, 0], param), held, "the macro's value stays");
    assert_eq!(value(&s, &[0, 0, 0], &moved[1]), value(&free, &[0, 0, 0], &moved[1]));
}

#[test]
fn a_failed_macro_drag_call_restores_the_group_s_inner_devices() {
    let mut s = session();
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive" }))
        .unwrap();
    let before_drag = s.project().clone();
    // The drag's first call opens the step; a later call takes the light path.
    run(
        &mut s,
        "device.setParam",
        json!({ "track": 1, "device": 0, "param": "macro.1", "value": 0.5, "gesture": "macro-drag" }),
    )
    .unwrap();
    let dragged = s.project().clone();
    assert_eq!(value(&s, &[0, 0, 0], "drive"), Some(at_travel("overdrive", "drive", 0.5)));
    // The later call moves the macro and its mapped drive, then fails on a missing parameter:
    // the light path restores both the macro and the device inside the group.
    let error = run(
        &mut s,
        "device.setParams",
        json!({
            "track": 1, "device": 0, "ids": ["macro.1", "missing"], "values": [1.0, 0.0],
            "gesture": "macro-drag"
        }),
    );
    assert!(error.is_err());
    assert_eq!(s.project(), &dragged);
    run(&mut s, "history.endGesture", json!({ "gesture": "macro-drag" })).unwrap();
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(s.project(), &before_drag);
}

#[test]
fn unmapping_a_macro_changes_nothing_the_engine_plays() {
    let spec = suhina_session::commands().iter().find(|c| c.id == "macro.unmap").unwrap();
    assert!(!spec.policy.heard, "unmapping changes only the mapping table");
}

#[test]
fn unmapping_undoes_and_every_macro_edit_redoes() {
    let mut s = session();
    let map = json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive" });
    run(&mut s, "macro.rename", json!({ "track": 1, "device": 0, "macro": 1, "name": "Heat" })).unwrap();
    run(&mut s, "macro.map", map.clone()).unwrap();
    set_macro(&mut s, json!(0), 1, 0.5);
    let mapped = s.project().clone();
    run(&mut s, "macro.unmap", map).unwrap();
    let unmapped = s.project().clone();
    // Undoing the unmap brings the mapping back, and the parameter is refused by hand again.
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(s.project(), &mapped);
    assert!(
        run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "drive", "value": 0.5 }))
            .is_err()
    );
    // Back to the start, then each edit redone in turn.
    for _ in 0..3 {
        run(&mut s, "edit.undo", json!({})).unwrap();
    }
    assert_eq!(devices(&s)[0].as_group().unwrap().macros[0].name, "Macro 1");
    run(&mut s, "edit.redo", json!({})).unwrap();
    assert_eq!(devices(&s)[0].as_group().unwrap().macros[0].name, "Heat");
    run(&mut s, "edit.redo", json!({})).unwrap();
    assert_eq!(devices(&s)[0].as_group().unwrap().macros[0].mappings.len(), 1);
    run(&mut s, "edit.redo", json!({})).unwrap();
    assert_eq!(s.project(), &mapped);
    run(&mut s, "edit.redo", json!({})).unwrap();
    assert_eq!(s.project(), &unmapped);
}

#[test]
fn malformed_unmap_rename_and_list_requests_are_refused() {
    let mut s = session();
    run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive" }))
        .unwrap();
    let before = s.project().clone();
    for (command, params) in [
        ("macro.unmap", json!({ "track": 1, "device": 0, "target": "0/0", "param": "drive" })),
        ("macro.unmap", json!({ "track": 1, "device": 0, "macro": "one", "target": "0/0", "param": "drive" })),
        ("macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0" })),
        ("macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/9", "param": "drive" })),
        ("macro.unmap", json!({ "track": 1, "device": "0/0/0", "macro": 1, "target": "0/0", "param": "drive" })),
        ("macro.rename", json!({ "track": 1, "device": 0, "macro": 1 })),
        ("macro.rename", json!({ "track": 1, "device": 0, "macro": 1, "name": 5 })),
        ("macro.rename", json!({ "track": 1, "device": "0/0/0", "macro": 1, "name": "x" })),
        ("macro.list", json!({ "track": 1 })),
        ("macro.list", json!({ "track": 1, "device": "0/0/0" })),
        ("macro.list", json!({ "track": 9, "device": 0 })),
    ] {
        assert!(run(&mut s, command, params.clone()).is_err(), "{command} {params}");
    }
    assert_eq!(s.project(), &before);
}

#[test]
fn removing_or_moving_a_mapped_device_out_drops_its_mapping_and_undo_brings_it_back() {
    for (command, params) in [
        ("device.remove", json!({ "track": 1, "device": "0/0/0" })),
        ("device.move", json!({ "track": 1, "device": "0/0/0", "to": 1 })),
    ] {
        let mut s = session();
        run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive" }))
            .unwrap();
        let mapped = s.project().clone();
        run(&mut s, command, params).unwrap();
        assert!(devices(&s)[0].as_group().unwrap().macros[0].mappings.is_empty(), "{command}");
        run(&mut s, "edit.undo", json!({})).unwrap();
        assert_eq!(s.project(), &mapped, "{command}");
    }
}

#[test]
fn a_macro_s_name_is_at_most_two_hundred_characters() {
    let mut s = session();
    let long = "x".repeat(201);
    let error = run(&mut s, "macro.rename", json!({ "track": 1, "device": 0, "macro": 1, "name": long })).unwrap_err();
    assert!(error.contains("at most 200"), "{error}");
    let fits = "x".repeat(200);
    run(&mut s, "macro.rename", json!({ "track": 1, "device": 0, "macro": 1, "name": fits })).unwrap();
}

/// One track whose chain is a group holding `device`.
fn session_with(device: Device) -> Session {
    let branch = Branch { devices: vec![device], ..Branch::new("A") };
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "T")
        }],
        channels: vec![Channel {
            devices: vec![Device::group("G", DeviceGroup::with_branches(vec![branch]))],
            ..Channel::new(ChannelId(1), "C1")
        }],
        ..Project::default()
    };
    Session::new(project)
}

fn map(session: &mut Session, number: usize, param: &str, min: f64, max: f64) {
    run(
        session,
        "macro.map",
        json!({ "track": 1, "device": 0, "macro": number, "target": "0/0", "param": param, "min": min, "max": max }),
    )
    .unwrap();
}

#[test]
fn an_edit_that_also_writes_a_mapped_parameter_is_refused() {
    // A sampler's beats clear its source tempo: with the tempo on a macro, the beats are refused.
    let mut s = session_with(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    map(&mut s, 1, "source_bpm", 0.5, 0.5);
    let bpm = value(&s, &[0, 0, 0], "source_bpm");
    let set = json!({ "track": 1, "device": "0/0/0", "param": "warp_beats", "value": 8.0 });
    assert!(run(&mut s, "device.setParam", set).is_err());
    assert_eq!(value(&s, &[0, 0, 0], "source_bpm"), bpm, "the mapped tempo keeps its value");
    assert_eq!(value(&s, &[0, 0, 0], "warp_beats"), None);
}

#[test]
fn a_macro_on_the_beats_leaves_the_mapped_tempo_to_its_own_mapping() {
    let sampler = || Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    let tempo = at_travel("sampler", "source_bpm", 0.5);
    // On the same macro: the beats do not clear the tempo the macro gave it.
    let mut s = session_with(sampler());
    map(&mut s, 1, "source_bpm", 0.5, 0.5);
    map(&mut s, 1, "warp_beats", 0.0, 1.0);
    set_macro(&mut s, json!(0), 1, 1.0);
    assert_eq!(value(&s, &[0, 0, 0], "source_bpm"), Some(tempo));
    assert_eq!(value(&s, &[0, 0, 0], "warp_beats"), Some(at_travel("sampler", "warp_beats", 1.0)));
    // On another macro: the beats move, the tempo keeps macro 1's value.
    let mut s = session_with(sampler());
    map(&mut s, 1, "source_bpm", 0.5, 0.5);
    map(&mut s, 2, "warp_beats", 0.0, 1.0);
    set_macro(&mut s, json!(0), 2, 1.0);
    assert_eq!(value(&s, &[0, 0, 0], "warp_beats"), Some(at_travel("sampler", "warp_beats", 1.0)));
    assert_eq!(value(&s, &[0, 0, 0], "source_bpm"), Some(tempo));
}

#[test]
fn a_linked_pair_keeps_each_macros_target() {
    let graph = crate::devices::delay_panel_example::build().unwrap();
    let mut delay = Device::new("Delay", DeviceKind::Sd);
    delay.state = Some(graph.to_sd().unwrap().into_bytes().into());
    delay.params = vec![DeviceParam::new("link", 1.0)];
    let mut s = session_with(delay);
    map(&mut s, 1, "time_right", 0.25, 0.25);
    let right = value(&s, &[0, 0, 0], "time_right");
    // The free left side would write the mapped right side too: refused.
    let set = json!({ "track": 1, "device": "0/0/0", "param": "time_left", "value": 427.0 });
    assert!(run(&mut s, "device.setParam", set).is_err());
    assert_eq!(value(&s, &[0, 0, 0], "time_right"), right);
    // The left side on another macro: that macro moves its own target and leaves the right
    // side to macro 1.
    map(&mut s, 2, "time_left", 0.0, 1.0);
    set_macro(&mut s, json!(0), 2, 1.0);
    let left_max = graph.parameters.iter().find(|p| p.id == "time_left").unwrap().max;
    assert_eq!(value(&s, &[0, 0, 0], "time_left"), Some(left_max), "macro 2 moves its own target");
    assert_eq!(value(&s, &[0, 0, 0], "time_right"), right, "macro 2 leaves macro 1's target");
    // Both sides on one macro: it sets both.
    run(&mut s, "macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "time_right" }))
        .unwrap();
    map(&mut s, 2, "time_right", 0.0, 1.0);
    set_macro(&mut s, json!(0), 2, 0.5);
    assert_eq!(value(&s, &[0, 0, 0], "time_left"), value(&s, &[0, 0, 0], "time_right"));
}

#[test]
fn loading_a_sample_refuses_to_overwrite_a_mapped_parameter() {
    let folder = crate::temp_dir::TempDir::new("macro-sample-load");
    let file = folder.join("sample.wav");
    suhina_test_support::write_wav(&file, 48_000, 1, suhina_test_support::WavFormat::Float32, &[0.25; 4_800]);
    let mut s = session_with(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    map(&mut s, 1, "warp_beats", 0.5, 0.5);
    let before = s.project().clone();
    let error =
        run(&mut s, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": file.display().to_string() }))
            .unwrap_err();
    assert!(error.contains("warp_beats") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);

    let mut s = session_with(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    map(&mut s, 1, "source_bpm", 0.5, 0.5);
    let before = s.project().clone();
    let error =
        run(&mut s, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": file.display().to_string() }))
            .unwrap_err();
    assert!(error.contains("source_bpm") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);
    // Unmapped, the sample loads; a mapped sampler can also be checked through a pad command.
    run(&mut s, "macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "source_bpm" }))
        .unwrap();
    run(&mut s, "device.loadSample", json!({ "track": 1, "device": "0/0/0", "path": file.display().to_string() }))
        .unwrap();
}

#[test]
fn a_pad_load_and_note_change_refuse_to_overwrite_mapped_parameters() {
    let folder = crate::temp_dir::TempDir::new("macro-pad-load");
    let file = folder.join("sample.wav");
    suhina_test_support::write_wav(&file, 48_000, 1, suhina_test_support::WavFormat::Float32, &[0.25; 4_800]);
    let drum_kit = || {
        let project = Project {
            tracks: vec![Track {
                content: ContentKinds { notes: true, audio: false },
                channel: Some(ChannelId(1)),
                ..Track::new(TrackId(1), "T")
            }],
            channels: vec![Channel::new(ChannelId(1), "C1")],
            ..Project::default()
        };
        let mut s = Session::new(project);
        run(&mut s, "device.addDrumKit", json!({ "track": 1 })).unwrap();
        s
    };
    let mut s = drum_kit();
    map(&mut s, 1, "warp_beats", 0.5, 0.5);
    let before = s.project().clone();
    let error =
        run(&mut s, "pad.loadSample", json!({ "track": 1, "device": 0, "pad": 0, "path": file.display().to_string() }))
            .unwrap_err();
    assert!(error.contains("warp_beats") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);
    let started = run(&mut s, "pad.beginSampleReplace", json!({ "track": 1, "device": 0, "pad": 0 })).unwrap();
    let error = run(
        &mut s,
        "pad.previewSample",
        json!({ "track": 1, "device": 0, "pad": 0, "path": file.display().to_string(), "token": started["token"] }),
    )
    .unwrap_err();
    assert!(error.contains("warp_beats") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);

    let mut s = drum_kit();
    map(&mut s, 1, "root", 0.0, 1.0);
    let before = s.project().clone();
    let error = run(&mut s, "pad.setNote", json!({ "track": 1, "device": 0, "pad": 0, "key": 40 })).unwrap_err();
    assert!(error.contains("root") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);
}

#[test]
fn the_eq_audition_is_not_mappable() {
    let mut s = session_with(Device::new("EQ", DeviceKind::Builtin("eq".into())));
    for param in ["audition", "auditionLevel", "auditionKind"] {
        let mapped =
            run(&mut s, "macro.map", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": param }));
        assert!(mapped.is_err(), "{param}");
    }
    let group = devices(&s)[0].as_group().unwrap();
    assert!(group.macros[0].mappings.is_empty());
    let info = suhina_device_registry::info("eq").unwrap();
    let ordinary = info.params.iter().find(|p| !p.id.starts_with("audition")).unwrap().id.to_string();
    map(&mut s, 1, &ordinary, 0.0, 1.0);
}

#[test]
fn a_slice_edit_refuses_to_switch_a_mapped_mode_to_slices() {
    let mut s = session_with(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    run(&mut s, "device.setParam", json!({ "track": 1, "device": "0/0/0", "param": "slice_by", "value": 2 })).unwrap();
    map(&mut s, 1, "mode", 0.0, 0.5);
    set_macro(&mut s, json!(0), 1, 0.0);
    let before = s.project().clone();
    let error = run(
        &mut s,
        "device.editSampleSlice",
        json!({ "track": 1, "device": "0/0/0", "operation": "add", "point": 0.5 }),
    )
    .unwrap_err();
    assert!(error.contains("mode") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);
    // Unmapped, the edit switches the playback to Slices.
    run(&mut s, "macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "mode" }))
        .unwrap();
    run(&mut s, "device.editSampleSlice", json!({ "track": 1, "device": "0/0/0", "operation": "add", "point": 0.5 }))
        .unwrap();
    assert_eq!(value(&s, &[0, 0, 0], "mode"), Some(2.0));
}

#[test]
fn an_sd_update_refuses_to_rename_a_mapped_parameter() {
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
    let folder = crate::temp_dir::TempDir::new("macro-sd-update");
    let new_path = folder.join("new.sd");
    std::fs::write(&new_path, newer.to_sd().unwrap()).unwrap();
    let mut device = Device::new("Old Gain", DeviceKind::Sd);
    device.state = Some(old.to_sd().unwrap().into_bytes().into());
    device.params = vec![DeviceParam::new("gain", 1.0)];
    let mut s = session_with(device);
    map(&mut s, 1, "gain", 0.0, 1.0);
    let before = s.project().clone();
    let error = run(
        &mut s,
        "device.updateSd",
        json!({ "track": 1, "device": "0/0/0", "path": new_path.display().to_string() }),
    )
    .unwrap_err();
    assert!(error.contains("remove gain") && error.contains("macro 1"), "{error}");
    assert_eq!(s.project(), &before);
    // Unmapped, the update migrates the parameter.
    run(&mut s, "macro.unmap", json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "gain" }))
        .unwrap();
    run(&mut s, "device.updateSd", json!({ "track": 1, "device": "0/0/0", "path": new_path.display().to_string() }))
        .unwrap();
    assert!(value(&s, &[0, 0, 0], "level").is_some());
}

/// A macro mapping saved before the compact bowed-string controls keeps travelling the old
/// choice scale: its saved min and max stay meaningful, including the old harmonic threshold
/// where a fifth of the travel still selected a harmonic interval, and reloading the project
/// keeps that behavior.
#[test]
fn a_saved_bowed_string_macro_mapping_keeps_its_old_scale() {
    let violin = Device::new("Violin", DeviceKind::Builtin("violin".into()));
    let mut group = DeviceGroup::with_branches(vec![Branch { devices: vec![violin], ..Branch::new("A") }]);
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(0),
        param: "articulation".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: true,
    });
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(0),
        param: "harmonic".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: true,
    });
    let project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: false, audio: true },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Strings")
        }],
        channels: vec![Channel {
            devices: vec![Device::group("Strings", group)],
            ..Channel::new(ChannelId(1), "Strings")
        }],
        ..Project::default()
    };
    let saved = suhina_project_file::to_json(&project);
    assert!(saved.contains("\"legacy_controls\": true"), "{saved}");
    let reloaded = suhina_project_file::from_json(&saved).expect("the saved project reads");
    let mut s = Session::new(reloaded);
    // Full-range articulation: old 6 choices go through old round(5 * travel):
    // 0.8 -> 4 Tremolo, 0.5 -> 3 Spiccato, 1.0 -> 5 Retake (Arco), 0.2 -> 1 Detache (Arco).
    for (macro_, articulation, harmonic) in
        [(0.8, 3.0, 1.0), (0.5, 2.0, 1.0), (1.0, 0.0, 1.0), (0.2, 0.0, 1.0), (0.0, 0.0, 0.0)]
    {
        set_macro(&mut s, json!(0), 1, macro_);
        assert_eq!(value(&s, &[0, 0, 0], "articulation"), Some(articulation), "articulation at {macro_}");
        assert_eq!(value(&s, &[0, 0, 0], "harmonic"), Some(harmonic), "harmonic at {macro_}");
    }
    // Harmonic at 20% was a harmonic interval on the old 0..6 choice scale; unchanged at head it
    // would round 0.2 on the 0..1 toggle scale to Off.
    set_macro(&mut s, json!(0), 1, 0.2);
    assert_eq!(value(&s, &[0, 0, 0], "harmonic"), Some(1.0), "old harmonic threshold kept");
    // Saving the migrated project and reopening it preserves the legacy mapping.
    let again = suhina_project_file::from_json(&suhina_project_file::to_json(s.project())).unwrap();
    let mut s = Session::new(again);
    set_macro(&mut s, json!(0), 1, 0.8);
    assert_eq!(value(&s, &[0, 0, 0], "articulation"), Some(3.0), "Tremolo after save and reload");
}
