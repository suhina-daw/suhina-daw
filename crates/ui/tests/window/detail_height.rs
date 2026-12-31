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
use suhina_device_sdk::builtin::COMPACT_HEIGHT;
use suhina_ui::detail::detail_view::DeviceAt;

/// Geometry depends on the widget's identity. Its name, value or hint can change independently.
#[track_caller]
pub(super) fn widget<'a>(
    harness: &'a Harness<'static, App>,
    key: impl std::hash::Hash + std::fmt::Debug,
) -> egui_kittest::Node<'a> {
    let id = egui::Id::unique(key).accesskit_id();
    harness.get_by(move |node| node.locate().0 == id)
}

/// Where the detail area's top edge is, once the window has settled.
fn area_top(harness: &mut Harness<'static, App>) -> f32 {
    harness.run_steps(8);
    widget(harness, "detail-splitter").rect().bottom()
}

/// Runs a command that must work.
pub(super) fn run(harness: &mut Harness<'static, App>, id: &'static str, params: serde_json::Value) {
    harness.state_mut().run(&Action::new(id, params));
    assert!(!matches!(harness.state().status(), Status::Error(_)), "{id}: {:?}", harness.state().status());
}

/// A window on two empty MIDI tracks, "Empty" and "Devices", with the height of the empty one.
pub(super) fn two_tracks() -> (Harness<'static, App>, f32) {
    let project =
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Empty").midi_track(2, "Devices").build_without_ids();
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    widget(&harness, ("session-header", 1_u32)).click();
    let resting = area_top(&mut harness);
    (harness, resting)
}

/// Picks the empty track, then the one with devices, and checks that the area stays at `resting`.
/// Returns the first panel so a device's own tests can check what fits inside it.
pub(super) fn assert_stays(harness: &mut Harness<'static, App>, resting: f32, what: &str) -> egui::Rect {
    widget(harness, ("session-header", 1_u32)).click();
    assert_eq!(area_top(harness), resting, "the empty track after {what}");
    widget(harness, ("session-header", 2_u32)).click();
    assert_eq!(area_top(harness), resting, "{what} moves the detail area: see the top of this file");
    let panel = widget(harness, ("device-panel", 2_u32, DeviceAt::at(0))).rect();
    // ADR 0021 fixes the whole row, including the header and padding, at 200 points.
    assert_eq!(panel.height(), 200.0, "{what} changed the device row height");
    panel
}

/// The window caps the row at the space available. Check the requested height too, before
/// clipping or a fallback to the generated list can hide an oversized compact layout.
#[test]
fn every_built_in_compact_layout_fits_the_device_row() {
    for entry in &suhina_device_registry::ENTRIES {
        let id = entry.info.id.as_ref();
        let Some(layout) = suhina_device_registry::layout(id) else { continue };
        let layout = layout.as_ref().unwrap_or_else(|error| panic!("{id}: {error}"));
        if let Some(ui) = &layout.ui {
            let height = ui.size[1];
            assert!(height <= COMPACT_HEIGHT, "{id}: compact canvas is {height} high, maximum {COMPACT_HEIGHT}");
            if let Some([_, height]) = ui.viewport_size {
                assert!(height <= COMPACT_HEIGHT, "{id}: compact viewport is {height} high, maximum {COMPACT_HEIGHT}");
            }
        }
    }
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
