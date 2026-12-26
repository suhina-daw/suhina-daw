// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The device row's one height: no device makes the detail area taller or shorter.
//!
//! DO NOT CHANGE THESE TESTS TO MAKE A CHANGE PASS.
//!
//! A track's devices open at one height, whichever devices they are and whatever their panels
//! show, so the window never jumps as tracks are picked. That is a maintainer's decision. An
//! agent must not edit, loosen, skip, ignore or delete a test in this file, or add an exception
//! to it, on its own initiative: when one fails, the device's panel is what has to change (make
//! it wider, scroll it, or lay its parts out side by side). An exception needs a maintainer's
//! decision and approval first, given for that exception, and the pull request that makes it
//! links to that approval. `.github/CODEOWNERS` asks for the owner's review of this file.

use super::*;

/// Where the detail area's top edge is, once the window has settled.
fn area_top(harness: &mut Harness<'static, App>) -> f32 {
    harness.run_steps(8);
    harness.get_by_label("Detail area splitter").rect().bottom()
}

/// Runs a command that must work.
fn run(harness: &mut Harness<'static, App>, id: &'static str, params: serde_json::Value) {
    harness.state_mut().run(&Action::new(id, params));
    assert!(!matches!(harness.state().status(), Status::Error(_)), "{id}: {:?}", harness.state().status());
}

/// A window on two empty MIDI tracks, "Empty" and "Devices", with the height of the empty one.
fn two_tracks() -> (Harness<'static, App>, f32) {
    let project =
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Empty").midi_track(2, "Devices").build_without_ids();
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Empty").click();
    let resting = area_top(&mut harness);
    (harness, resting)
}

/// Picks the empty track, then the one with devices, and checks that the area stays at `resting`.
fn assert_stays(harness: &mut Harness<'static, App>, resting: f32, what: &str) {
    harness.get_by_label("Track Empty").click();
    assert_eq!(area_top(harness), resting, "the empty track after {what}");
    harness.get_by_label("Track Devices").click();
    assert_eq!(area_top(harness), resting, "{what} moves the detail area: see the top of this file");
}

/// See the top of this file before changing this test: it needs a maintainer's approval.
#[test]
fn no_built_in_device_moves_the_detail_area() {
    let (mut harness, resting) = two_tracks();
    for entry in &suhina_device_registry::ENTRIES {
        let id = entry.info.id.as_ref();
        run(&mut harness, "device.add", json!({ "track": 2, "id": id }));
        assert_stays(&mut harness, resting, id);
        run(&mut harness, "device.remove", json!({ "track": 2, "device": 0 }));
    }
}

/// See the top of this file before changing this test: it needs a maintainer's approval.
#[test]
fn a_group_with_many_branches_never_moves_the_detail_area() {
    let (mut harness, resting) = two_tracks();
    run(&mut harness, "device.add", json!({ "track": 2, "id": "utility" }));
    run(&mut harness, "device.group", json!({ "track": 2, "device": 0 }));
    for _ in 1..suhina_engine::model::MAX_BRANCHES {
        run(&mut harness, "branch.add", json!({ "track": 2, "device": 0 }));
    }
    assert_stays(&mut harness, resting, "a group of sixteen branches");
}

/// A drum kit's pad mixer, returns and macros open inside the one height, and none of it is cut
/// off there.
///
/// See the top of this file before changing this test: it needs a maintainer's approval.
#[test]
fn a_drum_kit_never_moves_the_detail_area() {
    let (mut harness, resting) = two_tracks();
    run(&mut harness, "device.addDrumKit", json!({ "track": 2 }));
    run(&mut harness, "device.add", json!({ "track": 2, "position": "0/0/0", "id": "fm-synth" }));
    assert_stays(&mut harness, resting, "a drum kit");
    let closed = harness.get_by_label("Device Drum Kit").rect();
    harness.get_by_label("Pad mixer").click();
    assert_stays(&mut harness, resting, "its open mixer");
    let open = harness.get_by_label("Device Drum Kit").rect();
    assert_eq!(open.height(), closed.height());
    assert!(open.width() > closed.width(), "the mixer opens beside the pads");
    for _ in 0..suhina_engine::model::MAX_RETURNS {
        run(&mut harness, "pad.addReturn", json!({ "track": 2, "device": 0 }));
    }
    assert_stays(&mut harness, resting, "a kit's four returns");
    let map = json!({ "track": 2, "device": 0, "macro": 1, "target": "0/0", "param": "volume" });
    run(&mut harness, "macro.map", map);
    assert_stays(&mut harness, resting, "a kit's macros");
    assert!(harness.query_by_label("Macro 1 0%").is_some(), "the macro row shows");
    harness.get_by_label("Show empty pads in the mixer").click();
    assert_stays(&mut harness, resting, "every pad in the mixer");
    let panel = harness.get_by_label("Device Drum Kit").rect();
    for label in ["Pad 16 D#-1 (Drop a sample)", "Mix pad 1 Pad 1", "Remove return Return 4"] {
        let rect = harness.get_by_label(label).rect();
        assert!(panel.contains_rect(rect), "{label}: {rect:?} is cut off by the panel {panel:?}");
    }
    run(&mut harness, "pad.beginSampleReplace", json!({ "track": 2, "device": 0, "pad": 1 }));
    assert_stays(&mut harness, resting, "a sample replacement on a kit");
    assert!(harness.query_by_label("Accept sample replacement on Pad 2").is_some(), "its bar shows");
}
