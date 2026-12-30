// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Presets of your own in the window (docs/spec/presets.md): the header's controls.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers outside #[test] functions

use super::*;
use std::path::PathBuf;

/// A window on a project with a Utility on the track Drums, its library in a folder of its own.
fn library(name: &str) -> (PathBuf, Harness<'static, App>) {
    let dir = std::env::temp_dir().join(format!("suhina-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::new(project_with_a_device());
    session.set_library_base(dir.clone());
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    (dir, harness)
}

fn click(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

fn type_name(h: &mut Harness<'static, App>, name: &str) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(egui::Event::Text(name.into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
}

fn set_gain(h: &mut Harness<'static, App>, value: f64) {
    let track = drums(h);
    h.state_mut()
        .run(&Action::new("device.setParam", json!({ "track": track, "device": 0, "param": "gain", "value": value })));
    h.run();
}

fn drums(h: &Harness<'static, App>) -> u32 {
    h.state().session().unwrap().project().tracks.iter().find(|t| t.name == "Drums").unwrap().id.0
}

fn gain_in(path: &std::path::Path) -> f64 {
    let read = suhina_device_registry::preset(&std::fs::read(path).unwrap(), 1).unwrap();
    read.params.iter().find(|(id, _)| *id == "gain").unwrap().1
}

fn preset(dir: &std::path::Path, name: &str) -> PathBuf {
    suhina_session::user_presets(dir)
        .into_iter()
        .find(|(_, _, stem)| stem == name)
        .map(|(_, path, _)| path)
        .unwrap_or_else(|| dir.join("missing"))
}

#[test]
fn a_header_saves_a_preset_and_offers_to_update_it_once_it_changed() {
    let (dir, mut h) = library("header-save");
    assert!(h.query_by_label_contains("Update preset").is_none());
    click(&mut h, "Save Utility as a preset");
    // Escape leaves nothing behind.
    h.key_press(Key::Escape);
    h.run();
    assert!(suhina_session::user_presets(&dir).is_empty());
    click(&mut h, "Save Utility as a preset");
    type_name(&mut h, "Low Lift");
    assert!(preset(&dir, "Low Lift").exists(), "{:?}", h.state().status());
    assert!(h.query_by_label("Device Low Lift").is_some(), "the header has the preset's name");
    assert!(h.query_by_label_contains("as a new preset").is_none(), "nothing to save while nothing changed");

    set_gain(&mut h, 2.0);
    assert!(h.query_by_label("Save Low Lift as a new preset").is_some());
    click(&mut h, "Update preset Low Lift");
    assert_eq!(gain_in(&preset(&dir, "Low Lift")), 2.0);
    assert!(h.query_by_label("Update preset Low Lift").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_name_in_use_is_asked_about_in_the_header() {
    let (dir, mut h) = library("header-ask");
    click(&mut h, "Save Utility as a preset");
    type_name(&mut h, "Low Lift");
    set_gain(&mut h, 2.0);
    click(&mut h, "Save Low Lift as a new preset");
    type_name(&mut h, "low lift");
    assert_eq!(gain_in(&preset(&dir, "Low Lift")), -3.5, "nothing is replaced without asking");
    assert!(h.query_by_label("Replace preset Low Lift").is_some(), "{:?}", h.state().status());
    // Enter alone does not answer the question; another name saves under that one.
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(gain_in(&preset(&dir, "Low Lift")), -3.5);
    type_name(&mut h, "Second");
    assert_eq!(gain_in(&preset(&dir, "Second")), 2.0);

    set_gain(&mut h, 4.0);
    click(&mut h, "Save Second as a new preset");
    type_name(&mut h, "Low Lift");
    click(&mut h, "Replace preset Low Lift");
    assert_eq!(gain_in(&preset(&dir, "Low Lift")), 4.0);
    assert!(h.query_by_label("Device Low Lift").is_some());
    assert_eq!(suhina_session::user_presets(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_stock_preset_is_only_saved_as_new_and_a_tried_one_is_shown() {
    let (dir, mut h) = library("header-stock");
    let track = drums(&h);
    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "eq").unwrap();
    h.state_mut().run(&Action::new("preset.try", json!({ "track": track, "stock": stock.key })));
    h.run();
    let shown = format!("Device {}", stock.preset.name);
    assert!(h.query_by_label(&shown).is_some(), "the tried preset's device is shown");
    assert_eq!(
        h.state()
            .session()
            .unwrap()
            .project()
            .channel_of_track(suhina_engine::model::TrackId(track))
            .unwrap()
            .devices
            .len(),
        1
    );
    h.state_mut().run(&Action::new("preset.keep", json!({})));
    h.run();
    h.state_mut()
        .run(&Action::new("device.setParam", json!({ "track": track, "device": 1, "param": "output", "value": 5.0 })));
    h.run();
    assert!(h.query_by_label(&format!("Save {} as a new preset", stock.preset.name)).is_some());
    assert!(h.query_by_label_contains("Update preset").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Projects with a library of their own shown in the browser, the presets `One`, `Two` and `Three`
/// saved from the Utility on Drums, and the preset view open on them.
fn view(name: &str) -> (PathBuf, Harness<'static, App>) {
    let (dir, mut h) = library(name);
    for (preset, gain) in [("One", 1.0), ("Two", 2.0), ("Three", 3.0)] {
        set_gain(&mut h, gain);
        let track = drums(&h);
        h.state_mut().run(&Action::new("device.savePreset", json!({ "track": track, "device": 0, "name": preset })));
        h.run();
    }
    h.state_mut().set_library_base(dir.clone());
    h.state_mut().set_browser_open(true);
    h.run_steps(10);
    click(&mut h, "Show Presets");
    for heading in ["Browser My presets", "Browser Utility"] {
        if h.query_by_label("Browser One").is_none() {
            click(&mut h, heading);
        }
    }
    (dir, h)
}

fn gain_heard(h: &Harness<'static, App>) -> f64 {
    let session = h.state().session().unwrap();
    let track = suhina_engine::model::TrackId(drums(h));
    let devices = session
        .devices_with_trial(track)
        .unwrap_or_else(|| session.project().channel_of_track(track).unwrap().devices.clone());
    devices[0].params.iter().rev().find(|p| p.id == "gain").unwrap().value
}

fn pick(h: &mut Harness<'static, App>, label: &str, modifiers: Modifiers) {
    h.get_by_label(label).click_modifiers(modifiers);
    h.run();
}

fn details(dir: &std::path::Path, name: &str) -> suhina_device_registry::PresetDetails {
    suhina_session::preset_file_details(&preset(dir, name)).unwrap()
}

#[test]
fn a_preset_is_tried_from_the_list_and_the_old_sound_comes_back() {
    let (dir, mut h) = view("view-try");
    click(&mut h, "Browser Three");
    assert!(h.query_by_label("Try on Drums").is_none(), "the device holds Three already");
    click(&mut h, "Browser One");
    click(&mut h, "Try on Drums");
    assert_eq!(gain_heard(&h), 1.0, "{:?}", h.state().status());
    // The arrow keys move through the presets; Three is the next in the list.
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(gain_heard(&h), 3.0);
    click(&mut h, "Try on Drums");
    assert_eq!(gain_heard(&h), 3.0, "the old sound");
    assert!(matches!(h.state().status(), Status::Hint(text) if text.contains("as before")));
    click(&mut h, "Browser Two");
    click(&mut h, "Try on Drums");
    assert_eq!(gain_heard(&h), 2.0);
    click(&mut h, "Keep the preset on the track");
    assert!(h.state().session().unwrap().tried_preset().is_none());
    assert_eq!(gain_heard(&h), 2.0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(gain_heard(&h), 3.0, "one step back");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_presets_are_edited_together_and_undo_goes_back_in_turn() {
    let (dir, mut h) = view("view-many");
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    click(&mut h, "Artist");
    type_name(&mut h, "Kivi");
    assert_eq!((&*details(&dir, "One").artist, &*details(&dir, "Two").artist), ("Kivi", "Kivi"));
    assert_eq!(details(&dir, "Three").artist, "");
    click(&mut h, "Add tag");
    type_name(&mut h, "warm");
    assert_eq!(details(&dir, "Two").tags, ["warm"]);
    pick(&mut h, "Browser Three", Modifiers::COMMAND);
    click(&mut h, "Tag warm, on 2 of 3: give it to all");
    assert_eq!(details(&dir, "Three").tags, ["warm"]);

    // An edit of the project after them is taken back first.
    set_gain(&mut h, 9.0);
    let undo = |h: &mut Harness<'static, App>| {
        h.state_mut().run(&Action::new("edit.undo", json!({})));
        h.run();
    };
    undo(&mut h);
    assert_eq!((gain_heard(&h), &*details(&dir, "Three").tags), (3.0, &["warm".to_owned()][..]));
    undo(&mut h);
    assert!(details(&dir, "Three").tags.is_empty(), "{:?}", h.state().status());
    undo(&mut h);
    undo(&mut h);
    assert_eq!(details(&dir, "One"), Default::default());
    h.state_mut().run(&Action::new("edit.redo", json!({})));
    h.run();
    assert_eq!(details(&dir, "One").artist, "Kivi");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_collection_is_made_named_and_told_why_it_cannot_be_exported() {
    let (dir, mut h) = view("view-collection");
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    click(&mut h, "New collection with the 2 selected presets");
    click(&mut h, "Name");
    type_name(&mut h, "Night Drive");
    assert!(h.query_by_label("Browser Night Drive").is_some(), "{:?}", h.state().status());
    assert!(h.query_by_label("Description").is_some(), "the renamed collection stays selected");
    click(&mut h, "Export the collection as one file");
    assert!(h.query_by_label_contains("Cannot export: One: Author:").is_some(), "{:?}", h.state().status());
    assert!(h.state_mut().take_pick_request().is_none(), "nothing is written while something is wrong");

    for name in ["One", "Two"] {
        let key = preset(&dir, name).display().to_string();
        let params = json!({ "preset": key, "author": "me", "tags": ["a"] });
        h.state_mut().projects_mut().execute("device.setPresetDetails", &params).unwrap();
        h.run();
        let left = h.query_all_by_label_contains("Cannot export").count();
        assert_eq!(left, if name == "One" { 2 } else { 0 }, "a fault put right goes");
    }
    click(&mut h, "Export the collection as one file");
    let status = format!("{:?}", h.state().status());
    let asked = h.state_mut().take_pick_request().expect(&status);
    assert_eq!(asked.name.as_deref(), Some("Night Drive.collection.zip"));
    h.state_mut().set_picked(asked.field, dir.join("Night Drive.zip"));
    assert!(dir.join("Night Drive.collection.zip").exists(), "{:?}", h.state().status());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_view_moves_to_a_window_and_back_with_its_selection() {
    let (dir, mut h) = view("view-window");
    click(&mut h, "Browser Two");
    click(&mut h, "Show the presets in a window of their own");
    assert!(h.query_by_label("Put the presets back beside the project").is_some());
    assert!(h.state().settings().preset_window);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::P);
    h.run();
    assert!(h.query_by_label("Put the presets back beside the project").is_none());
    assert_eq!(h.state().browser.selected.first().map(|item| &*item.name), Some("Two"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Drags from the middle of one row to another, a step at a time, and lets go.
fn drag_row(h: &mut Harness<'static, App>, from: &str, to: &str) {
    let (from, to) = (h.get_by_label(from).rect().center(), h.get_by_label(to).rect().center());
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(from + egui::vec2(0.0, 12.0));
    h.step();
    h.hover_at(to);
    h.run_steps(2);
    h.drop_at(to);
    h.run();
}

#[test]
fn a_preset_dragged_onto_a_collection_is_in_it_and_stays_in_its_folder() {
    let (dir, mut h) = view("view-drag");
    h.state_mut().projects_mut().execute("collection.create", &json!({ "name": "Set" })).unwrap();
    h.run();
    click(&mut h, "Browser Collections");
    let presets = |h: &mut Harness<'static, App>| {
        h.state_mut().projects_mut().collections()[0].collection.as_ref().unwrap().presets.len()
    };
    assert_eq!(presets(&mut h), 0);
    drag_row(&mut h, "Browser Two", "Browser Set");
    assert_eq!(presets(&mut h), 1, "{:?}", h.state().status());
    assert!(preset(&dir, "Two").exists());
    drag_row(&mut h, "Browser Two", "Browser Set");
    assert_eq!(presets(&mut h), 1, "a preset is in a collection once");
    let _ = std::fs::remove_dir_all(&dir);
}
