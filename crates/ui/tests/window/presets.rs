// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Presets of your own in the window (docs/spec/presets.md): the header's controls.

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
