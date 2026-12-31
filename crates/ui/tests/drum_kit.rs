// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The drum kit's piano roll rows in the window: only populated pads are shown, named by their
//! sounds and tied to their trigger keys, and sample drops highlight the pad they will fill.

#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use egui::{Pos2, Rect, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;
use suhina_engine::model::{
    Branch, Clip, ContentId, Device, DeviceGroup, DeviceKind, DeviceParam, LaneData, Note, Project,
};
use suhina_session::Session;
use suhina_ui::App;
use suhina_ui::kit::widgets::Action;

fn fresh_sampler(key: u8) -> Device {
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.params = vec![DeviceParam::new("root", f64::from(key)), DeviceParam::new("playback", 1.0)];
    sampler
}

/// One Drums track with a drum kit, an empty clip of `length` beats; `pads` names the sounds to
/// put on pads (pad index, sound), each a Sampler with that sample file or another device.
fn drum_project(length: f64, sounds: &[(usize, &str)]) -> Project {
    let mut project = suhina_test_support::ProjectBuilder::new()
        .midi_track(1, "Drums")
        .notes(1, "Take", length, Vec::new())
        .clip(1, Clip::new(ContentId(1), 0.0, length))
        .build();
    let mut pads: Vec<Branch> = (0..128)
        .map(|i| Branch { devices: vec![fresh_sampler(i as u8)], ..Branch::pad(format!("Pad {}", i + 1), i as u8) })
        .collect();
    for &(pad, name) in sounds {
        let mut sampler = fresh_sampler(pad as u8);
        sampler.set_sample_file(name);
        pads[pad].devices[0] = sampler;
    }
    project.channels[0].devices.push(Device::drum_kit("Kit", pads));
    project.assign_ids().unwrap();
    project
}

fn notes(h: &Harness<'static, App>) -> Vec<Note> {
    let project = h.state().session().unwrap().project();
    let content = project.content(project.arrangement.lanes[0].clips[0].content).unwrap();
    match &content.lanes[0].data {
        LaneData::Notes(notes) => notes.to_vec(),
        LaneData::Audio(_) => Vec::new(),
    }
}

fn open_clip_of(h: &mut Harness<'static, App>) {
    h.get_by_label("Arrangement view").click();
    h.run();
    crate::window::open_clip(h, "Clip Take on Drums at bar 1");
}

fn double_click(h: &mut Harness<'static, App>, pos: Pos2) {
    h.hover_at(pos);
    h.run();
    for _ in 0..2 {
        h.hover_at(pos);
        h.drag_at(pos);
        h.drop_at(pos);
        h.step();
    }
    h.run();
}

#[test]
fn drum_kit_piano_rows_show_named_pads_tied_to_their_keys_and_follow_edits() {
    let mut project = drum_project(4.0, &[(36, "Kick.wav"), (38, "Snare.wav"), (100, "Hat.wav")]);
    // Pad 60 (C4, in the next bank) gets an FM Synth instead of a Sampler.
    project.channels[0].devices[0].as_group_mut().unwrap().branches[60].devices =
        vec![Device::new("FM Synth", DeviceKind::Builtin("fm-synth".into()))];
    let mut session = Session::new(project);
    let mut renderer = suhina_engine::Renderer::stopped(
        session.project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut h = crate::window::window_with_step(app, 0.05);
    open_clip_of(&mut h);
    // The empty clip already shows only the populated pads, each named by its sound.
    let rows = ["Key Kick", "Key Snare", "Key FM Synth", "Key Hat"];
    for label in rows {
        assert!(h.query_by_label(label).is_some(), "{label} is shown");
    }
    for hidden in ["Key C-2", "Key C#1", "Key C1", "Key D1"] {
        assert!(h.query_by_label(hidden).is_none(), "{hidden} is a hidden untouched pad");
    }
    // Drawing on Snare's row stores D1 (key 38), and on Kick's row stores C1 (key 36), across
    // the gaps between the shown rows.
    let grid = h.get_by_label("Piano roll, 0 notes").rect();
    let snare_y = h.get_by_label("Key Snare").rect().center().y;
    double_click(&mut h, pos2(grid.left() + 20.0, snare_y));
    assert_eq!(notes(&h).len(), 1);
    assert_eq!(notes(&h)[0].key, 38, "the Snare row is D1");
    let kick_y = h.get_by_label("Key Kick").rect().center().y;
    double_click(&mut h, pos2(grid.left() + 60.0, kick_y));
    assert_eq!(notes(&h).iter().map(|n| n.key).collect::<Vec<_>>(), [38, 36], "the Kick row is C1");
    assert!(h.query_by_label("Piano roll, 2 notes").is_some());

    // Clearing Kick hides its row; the note on it stays in the clip, and Undo restores the row.
    h.state_mut().run(&Action::new("pad.clear", json!({ "track": 1, "device": 0, "pad": 36 })));
    h.run();
    assert!(h.query_by_label("Key Kick").is_none(), "a cleared pad's row is hidden");
    assert_eq!(notes(&h).iter().map(|n| n.key).collect::<Vec<_>>(), [38, 36], "the note stays in the clip");
    h.state_mut().run(&Action::new("edit.undo", json!({})));
    h.run();
    assert!(h.query_by_label("Key Kick").is_some(), "Undo puts the row back");

    // Replacing the sample changes its row's name.
    let folder = std::env::temp_dir().join(format!("suhina-ui-kit-row-{}", std::process::id()));
    let file = folder.join("Punch.wav");
    suhina_test_support::write_wav(&file, 8_000, 1, suhina_test_support::WavFormat::Int16, &vec![0.25; 800]);
    h.state_mut().run(&Action::new(
        "pad.loadSample",
        json!({ "track": 1, "device": 0, "pad": 36, "path": file.display().to_string() }),
    ));
    h.run();
    assert!(h.query_by_label("Key Punch").is_some(), "the replaced sample's name shows");
    assert!(h.query_by_label("Key Kick").is_none(), "the old name is gone");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Whether a 2 px or wider outline is painted around `cell` this frame.
fn highlighted(h: &Harness<'static, App>, cell: Rect) -> bool {
    fn walk(shape: &egui::Shape, cell: Rect, found: &mut bool) {
        match shape {
            egui::Shape::Rect(rect) => {
                if rect.stroke.width >= 2.0 && rect.rect.intersects(cell.shrink(2.0)) {
                    *found = true;
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, cell, found);
                }
            }
            _ => {}
        }
    }
    let mut found = false;
    for clipped in &h.output().shapes {
        walk(&clipped.shape, cell, &mut found);
    }
    found
}

#[test]
fn a_sample_dragged_from_the_system_highlights_the_pad_under_the_pointer() {
    let project = drum_project(4.0, &[]);
    let file = std::env::temp_dir().join(format!("suhina-ui-kit-highlight-{}.wav", std::process::id()));
    suhina_test_support::write_wav(&file, 8_000, 1, suhina_test_support::WavFormat::Int16, &vec![0.25; 800]);
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut h = crate::window::window_with_step(app, 0.05);
    h.get_by_label("Track Drums").click();
    h.run_steps(8);
    let pad1 = h.get_by_label("Pad 1 C-2").rect();
    let pad2 = h.get_by_label("Pad 2 C#-2").rect();
    h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(file.clone()), ..Default::default() });
    h.hover_at(pad1.center());
    h.step();
    assert!(highlighted(&h, pad1), "the pad under the dragged file is outlined");
    assert!(!highlighted(&h, pad2), "the other pad is not");
    h.hover_at(pad2.center());
    h.step();
    assert!(!highlighted(&h, pad1), "moving to another pad leaves the first");
    assert!(highlighted(&h, pad2), "the highlight moves to the second pad");
    h.hover_at(pos2(pad2.right() + 120.0, pad2.center().y));
    h.step();
    assert!(!highlighted(&h, pad2), "leaving the pads clears the highlight");
    h.input_mut().hovered_files.clear();
    h.step();
    assert!(!highlighted(&h, pad2));
    let _ = std::fs::remove_file(&file);
}

/// A long drum row's clipped label still exposes its full sound name in a tooltip.
#[test]
fn a_long_drum_row_name_is_available_in_a_tooltip() {
    let name = "A Very Long Kick Sample Name";
    let project = drum_project(4.0, &[(36, "A Very Long Kick Sample Name.wav")]);
    let mut session = Session::new(project);
    let mut renderer = suhina_engine::Renderer::stopped(
        session.project(),
        &suhina_engine::AudioPool::new(),
        48_000,
        suhina_session::devices(),
    )
    .unwrap();
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut h = crate::window::window_with_step(app, 0.05);
    open_clip_of(&mut h);
    let row = h.get_by_label(&format!("Key {name}")).rect();
    h.hover_at(row.center());
    h.run_steps(20);
    assert!(h.query_all_by_label(name).next().is_some(), "hovering the clipped row shows its full name in a tooltip");
}

/// A kit inside another group takes samples on its shown Sampler panel, not its pad grid, so its
/// pads do not highlight as drop targets.
#[test]
fn a_sample_dragged_over_a_nested_drum_kit_does_not_highlight_its_pad() {
    let mut project = drum_project(4.0, &[]);
    let kit = project.channels[0].devices.remove(0);
    let branch = Branch { devices: vec![kit], ..Branch::new("Kit branch") };
    project.channels[0].devices.push(Device::group("Outer", DeviceGroup::with_branches(vec![branch])));
    project.assign_ids().unwrap();
    let file = std::env::temp_dir().join(format!("suhina-ui-kit-nested-{}.wav", std::process::id()));
    suhina_test_support::write_wav(&file, 8_000, 1, suhina_test_support::WavFormat::Int16, &vec![0.25; 800]);
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    let mut h = crate::window::window_with_step(app, 0.05);
    h.get_by_label("Track Drums").click();
    h.run_steps(8);
    let pad = h.get_by_label("Pad 1 C-2").rect();
    h.input_mut().hovered_files.push(egui::HoveredFile { path: Some(file.clone()), ..Default::default() });
    h.hover_at(pad.center());
    h.step();
    assert!(!highlighted(&h, pad), "a nested kit's pad is not registered as a drop target");
    let _ = std::fs::remove_file(&file);
}
