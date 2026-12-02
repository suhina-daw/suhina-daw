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
