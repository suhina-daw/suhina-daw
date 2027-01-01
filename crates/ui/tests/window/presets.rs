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
    assert!(h.query_by_label("Try on Drums").is_some(), "a second copy can use the same preset");
    click(&mut h, "Browser One");
    click(&mut h, "Try on Drums");
    let id = suhina_engine::model::TrackId(drums(&h));
    let gain = |h: &Harness<'static, App>| {
        let session = h.state().session().unwrap();
        let devices = session
            .devices_with_trial(id)
            .unwrap_or_else(|| session.project().channel_of_track(id).unwrap().devices.clone());
        devices.last().unwrap().params.iter().rev().find(|p| p.id == "gain").unwrap().value
    };
    assert_eq!(gain(&h), 1.0, "{:?}", h.state().status());
    assert_eq!(gain_heard(&h), 3.0);
    // The arrow keys move through the presets; Three is the next in the list.
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(gain(&h), 3.0);
    click(&mut h, "Discard the whole trial chain");
    assert_eq!(gain(&h), 3.0, "the old sound");
    assert!(matches!(h.state().status(), Status::Hint(text) if text.contains("as before")));
    click(&mut h, "Browser Two");
    click(&mut h, "Try on Drums");
    assert_eq!(gain(&h), 2.0);
    click(&mut h, "Keep the whole chain on the track");
    assert!(matches!(h.state().status(), Status::Done(text) if text.contains("Kept")), "{:?}", h.state().status());
    assert!(h.state().session().unwrap().tried_preset().is_none());
    assert_eq!(gain(&h), 2.0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(gain(&h), 3.0, "one step back");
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

    // A tried preset that an edit keeps is a step of its own, before the edit's.
    pick(&mut h, "Browser One", Modifiers::NONE);
    let track = drums(&h);
    h.state_mut().run(&Action::new("preset.try", json!({"track": track,"preset":preset(&dir,"One"),"device":0})));
    h.run();
    set_gain(&mut h, 8.0);
    let step = |h: &mut Harness<'static, App>, id: &'static str| {
        h.state_mut().run(&Action::new(id, json!({})));
        h.run();
        (gain_heard(h), details(&dir, "Three").tags.len())
    };
    assert_eq!([(); 3].map(|()| step(&mut h, "edit.undo")), [(1.0, 1), (3.0, 1), (3.0, 0)]);
    assert_eq!([(); 3].map(|()| step(&mut h, "edit.redo")), [(3.0, 1), (1.0, 1), (8.0, 1)]);
    assert_eq!([(); 2].map(|()| step(&mut h, "edit.undo")), [(1.0, 1), (3.0, 1)]);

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
    let zip = dir.join("Night Drive.collection.zip");
    assert!(zip.exists(), "{:?}", h.state().status());
    for _ in 0..2 {
        h.state_mut().projects_mut().execute("preset.import", &json!({"path":zip})).unwrap();
    }
    h.run();
    for label in ["Browser Night Drive", "Browser Night Drive 2", "Browser Night Drive 3"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_text_left_by_choosing_another_row_is_saved_for_the_row_it_was_typed_for() {
    let (dir, mut h) = view("view-left");
    let made = |h: &Harness<'static, App>| h.state().projects().preset_changes_made();
    let typed = |h: &mut Harness<'static, App>, field: &str, text: &str| {
        click(h, field);
        h.event(egui::Event::Text(text.into()));
        h.run();
    };
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    typed(&mut h, "Artist", "Me");
    pick(&mut h, "Browser Three", Modifiers::NONE);
    let artists = |dir: &std::path::Path| ["One", "Two", "Three"].map(|name| details(dir, name).artist);
    assert_eq!((artists(&dir), made(&h)), (["Me", "Me", ""].map(String::from), 1));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(artists(&dir), [""; 3].map(String::from), "one step back");
    // Back on them, the field has what the presets have, and Escape gives a text up.
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    typed(&mut h, "Artist", "No");
    h.key_press(Key::Escape);
    h.run();
    pick(&mut h, "Browser Three", Modifiers::NONE);
    assert_eq!((artists(&dir), made(&h)), ([""; 3].map(String::from), 1));

    // A collection's text, and one saved with Enter once only.
    click(&mut h, "New collection with the selected preset");
    typed(&mut h, "Artist", "Kivi");
    pick(&mut h, "Browser One", Modifiers::NONE);
    let artist = |h: &mut Harness<'static, App>| {
        h.state_mut().projects_mut().collections()[0].collection.as_ref().unwrap().artist.clone()
    };
    assert_eq!((artist(&mut h), made(&h), details(&dir, "One").artist), ("Kivi".into(), 3, String::new()));
    pick(&mut h, "Browser New collection", Modifiers::NONE);
    typed(&mut h, "Description", "Slow");
    h.key_press(Key::Enter);
    h.run();
    pick(&mut h, "Browser One", Modifiers::NONE);
    assert_eq!(made(&h), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_fault_and_every_tag_can_be_reached() {
    let (dir, mut h) = view("view-reach");
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    pick(&mut h, "Browser Three", Modifiers::COMMAND);
    click(&mut h, "New collection with the 3 selected presets");
    click(&mut h, "Export the collection as one file");
    assert_eq!(h.query_all_by_label_contains("Cannot export").count(), 6);
    let scroll = |h: &mut Harness<'static, App>, over: &str| {
        let at = h.get_by_label_contains(over).rect().center();
        h.hover_at(at);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Unknown,
            delta: egui::vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(20);
    };
    scroll(&mut h, "Cannot export: One: Author");
    h.get_by_label_contains("Cannot export: Two: Tags").click();
    h.run();
    assert_eq!(h.state().browser.selected.first().map(|item| &*item.name), Some("Two"));
    assert!(h.state_mut().take_pick_request().is_none());

    // Eight long tags on one of two presets: the last is given to both, and taken off.
    let tags: Vec<String> = (1..=8).map(|n| format!("a rather long tag number {n}")).collect();
    let key = preset(&dir, "One").display().to_string();
    h.state_mut().projects_mut().execute("device.setPresetDetails", &json!({ "preset": key, "tags": tags })).unwrap();
    pick(&mut h, "Browser One", Modifiers::NONE);
    pick(&mut h, "Browser Two", Modifiers::COMMAND);
    h.run();
    scroll(&mut h, "Tag a rather long tag number 1");
    click(&mut h, "Tag a rather long tag number 8, on 1 of 2: give it to all");
    assert_eq!(details(&dir, "Two").tags, tags[7..]);
    click(&mut h, "Take tag a rather long tag number 8 off all of them");
    assert_eq!((details(&dir, "One").tags.len(), details(&dir, "Two").tags.len()), (7, 0));
    h.state_mut().run(&Action::new("edit.undo", json!({})));
    assert_eq!((details(&dir, "One").tags.len(), details(&dir, "Two").tags.len()), (8, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_details_undo_takes_back_only_that_presets_details() {
    let (dir, mut h) = view("view-details-undo");
    pick(&mut h, "Browser One", Modifiers::NONE);
    click(&mut h, "New collection with the selected preset");
    pick(&mut h, "Browser Two", Modifiers::NONE);
    click(&mut h, "Edit preset details");
    assert!(h.query_by_label("Undo preset details").is_none(), "nothing of its own was changed");
    click(&mut h, "Preset artist name");
    type_name(&mut h, "Me");
    // A later change to another preset does not stand in the way.
    pick(&mut h, "Browser Three", Modifiers::NONE);
    click(&mut h, "New collection with the selected preset");
    pick(&mut h, "Browser Two", Modifiers::NONE);
    click(&mut h, "Edit preset details");
    set_gain(&mut h, 9.0);
    click(&mut h, "Undo preset details");
    assert_eq!((&*details(&dir, "Two").artist, gain_heard(&h)), ("", 9.0));
    assert!(h.query_by_label("Undo preset details").is_none());
    let undo = |h: &mut Harness<'static, App>, id: &'static str| {
        h.state_mut().run(&Action::new(id, json!({})));
        h.run();
        h.state_mut().projects_mut().collections().len()
    };
    assert_eq!(undo(&mut h, "edit.redo"), 2);
    assert_eq!(details(&dir, "Two").artist, "Me");
    assert_eq!(undo(&mut h, "edit.undo"), 2);
    assert_eq!((&*details(&dir, "Two").artist, gain_heard(&h)), ("", 9.0));
    assert_eq!((undo(&mut h, "edit.undo"), gain_heard(&h)), (2, 3.0));
    assert_eq!(undo(&mut h, "edit.undo"), 1);
    assert_eq!(undo(&mut h, "edit.undo"), 0, "then the collection");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn devices_keep_their_places_while_an_instrument_is_tried_before_them() {
    let (dir, mut h) = library("trial-places");
    let stock = suhina_device_registry::stock_presets().iter().find(|s| s.preset.device == "fm-synth").unwrap();
    let run = |h: &mut Harness<'static, App>, id: &'static str, params: serde_json::Value| {
        h.state_mut().run(&Action::new(id, params));
        h.run();
        assert!(!matches!(h.state().status(), Status::Error(_)), "{id}: {:?}", h.state().status());
    };
    let track = h.state_mut().projects_mut().execute("track.add", &json!({ "kind": "midi" })).unwrap()["track"].clone();
    let id = suhina_engine::model::TrackId(u32::try_from(track.as_u64().unwrap()).unwrap());
    for (at, value) in [3.0, -4.0].into_iter().enumerate() {
        run(&mut h, "device.add", json!({ "track": track, "id": "eq" }));
        run(&mut h, "device.setParam", json!({ "track": track, "device": at, "param": "output", "value": value }));
    }
    let own = |h: &Harness<'static, App>| -> Vec<(String, f64)> {
        let session = h.state().session().unwrap();
        let devices = &session.project().channel_of_track(id).unwrap().devices;
        let output =
            |d: &suhina_engine::model::Device| d.params.iter().rev().find(|p| p.id == "output").map(|p| p.value);
        devices.iter().map(|d| (d.name.clone(), output(d).unwrap_or(0.0))).collect()
    };
    run(&mut h, "track.rename", json!({ "track": track, "name": "Tried on" }));
    click(&mut h, "Track Tried on");
    assert_eq!(h.query_all_by_label("Device EQ").count(), 2);
    run(&mut h, "preset.try", json!({ "track": track, "stock": stock.key }));
    // The synth is heard, and shown once it is kept: no device moves meanwhile.
    let session = h.state().session().unwrap();
    assert_eq!(session.devices_with_trial(id).unwrap().len(), 3);
    assert!(h.query_by_label(&format!("Device {}", stock.preset.name)).is_none());
    run(&mut h, "device.savePreset", json!({ "track": track, "device": 0, "name": "First" }));
    let saved = std::fs::read(preset(&dir, "First")).unwrap();
    let saved = suhina_device_registry::preset(&saved, 1).unwrap();
    assert_eq!(saved.params.iter().find(|(id, _)| *id == "output").unwrap().1, 3.0);
    run(&mut h, "device.setParam", json!({ "track": track, "device": 0, "param": "output", "value": 1.0 }));
    run(&mut h, "device.move", json!({ "track": track, "device": 1, "to": 0 }));
    // A number that is no device's place is not touched either: the second of two groups.
    let group = |h: &mut Harness<'static, App>| {
        let made = h.state_mut().projects_mut().execute("track.add", &json!({ "kind": "audio" })).unwrap();
        let tracks = json!({ "tracks": [made["track"]] });
        h.state_mut().projects_mut().execute("track.group", &tracks).unwrap()["track"].clone()
    };
    let (_, second) = (group(&mut h), group(&mut h));
    run(&mut h, "track.setOutput", json!({ "track": track, "to": second }));
    let project = h.state().session().unwrap().project();
    let of = |track: &serde_json::Value| suhina_engine::model::TrackId(u32::try_from(track.as_u64().unwrap()).unwrap());
    let to = project.track(of(&second)).unwrap().channel.unwrap();
    assert_eq!(project.channel_of_track(id).unwrap().output, Some(to));
    assert!(h.state().session().unwrap().tried_preset().is_some());
    assert_eq!(own(&h), [("EQ".to_owned(), -4.0), ("First".to_owned(), 1.0)]);
    run(&mut h, "preset.keep", json!({}));
    assert_eq!(own(&h)[1..], [("EQ".to_owned(), -4.0), ("First".to_owned(), 1.0)]);
    assert_eq!(own(&h)[0].0, stock.preset.name);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replacing_a_preset_keeps_the_choice_to_collect_its_sample() {
    let (dir, mut h) = library("header-collect");
    let run = |h: &mut Harness<'static, App>, id: &'static str, params: serde_json::Value| {
        h.state_mut().run(&Action::new(id, params));
        h.run();
        assert!(!matches!(h.state().status(), Status::Error(_)), "{id}: {:?}", h.state().status());
    };
    let kick = dir.with_extension("outside").join("kick.wav");
    std::fs::create_dir_all(kick.parent().unwrap()).unwrap();
    std::fs::write(&kick, wave()).unwrap();
    let track = h.state_mut().projects_mut().execute("track.add", &json!({ "kind": "midi" })).unwrap()["track"].clone();
    run(&mut h, "track.select", json!({ "track": track }));
    run(&mut h, "device.add", json!({ "track": track, "id": "instrument" }));
    run(&mut h, "device.loadSample", json!({ "track": track, "device": 0, "path": kick }));
    let save = |name: &str| json!({ "track": track, "device": 0, "name": name, "collect": true });
    let collected = |name: &str| {
        let read = suhina_device_registry::preset(&std::fs::read(preset(&dir, name)).unwrap(), 1).unwrap();
        let sample = read.instrument.unwrap().sample.unwrap();
        let file = preset(&dir, name).with_file_name("").join(&sample.path);
        assert!(sample.path.starts_with(&format!("{name}.assets/")) && sample.path.ends_with("/kick.wav"));
        assert_eq!(std::fs::read(file).unwrap(), std::fs::read(&kick).unwrap());
    };
    run(&mut h, "device.savePreset", save("Bell"));
    collected("Bell");
    run(&mut h, "device.savePreset", save("Bell"));
    click(&mut h, "Replace preset Bell");
    assert!(!matches!(h.state().status(), Status::Error(_)), "{:?}", h.state().status());
    collected("Bell");
    run(&mut h, "device.savePreset", save("Bell"));
    type_name(&mut h, "Gong");
    collected("Gong");
    // Updating a preset that has its sample beside it needs no choice.
    run(&mut h, "device.updatePreset", json!({ "track": track, "device": 0 }));
    collected("Gong");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(kick.parent().unwrap());
}

/// A short click as a WAV file.
fn wave() -> Vec<u8> {
    let samples: Vec<u8> = (0..4800i32).flat_map(|i| (((i * 37) % 2000 - 1000) as i16).to_le_bytes()).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + samples.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for (value, bytes) in [(16u32, 4), (1, 2), (1, 2), (48_000, 4), (96_000, 4), (2, 2), (16, 2)] {
        out.extend(&value.to_le_bytes()[..bytes]);
    }
    out.extend(b"data");
    out.extend((samples.len() as u32).to_le_bytes());
    out.extend(samples);
    out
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

#[test]
fn trying_another_effect_keeps_the_first_and_follows_the_selection() {
    let (dir, mut h) = view("view-append");
    click(&mut h, "Browser Three");
    click(&mut h, "Try on Drums");
    let track = suhina_engine::model::TrackId(drums(&h));
    for (name, gain) in [("Three", 3.0), ("One", 1.0)] {
        if name == "One" {
            click(&mut h, "Browser One");
        }
        let session = h.state().session().unwrap();
        let devices = session.devices_with_trial(track).unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(gain_heard(&h), 3.0);
        assert_eq!(devices[1].params.iter().rev().find(|p| p.id == "gain").unwrap().value, gain);
        assert_eq!(session.project().channel_of_track(track).unwrap().devices.len(), 1);
    }
    click(&mut h, "Discard the whole trial chain");
    assert!(h.state().session().unwrap().tried_preset().is_none());
    click(&mut h, "Try on Drums");
    click(&mut h, "Keep the whole chain on the track");
    assert_eq!(h.state().session().unwrap().project().channel_of_track(track).unwrap().devices.len(), 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert_eq!(h.state().session().unwrap().project().channel_of_track(track).unwrap().devices.len(), 1);
    click(&mut h, "Try on Drums");
    h.state_mut().run(&Action::new("device.setParam", json!({"track":track.0,"device":1,"param":"gain","value":0.5})));
    h.run();
    assert!(h.state().session().unwrap().tried_preset().is_some());
    click(&mut h, "Discard the whole trial chain");
    assert!(h.state().session().unwrap().tried_preset().is_none());
    assert!(!matches!(h.state().status(),Status::Hint(text) if text.contains("Trying")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_collection_groups_by_device_and_lends_its_author_only_to_its_rows() {
    let (dir, mut h) = view("view-group");
    let file = preset(&dir, "One");
    h.state_mut().projects_mut().execute("device.setPresetDetails", &json!({"preset":file,"tags":["warm"]})).unwrap();
    h.run();
    click(&mut h, "Browser One");
    click(&mut h, "New collection with the selected preset");
    click(&mut h, "Author");
    type_name(&mut h, "Aino");
    assert_eq!(h.state_mut().projects_mut().collections()[0].collection.as_ref().unwrap().author, "Aino");
    click(&mut h, "Browser My presets");
    // Open the collection with its chevron, one indent in from Collections.
    let at = h.get_by_label("Browser New collection").rect().left_center() + egui::vec2(21.0, 0.0);
    h.hover_at(at);
    h.run();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run();
    assert!(h.query_by_label("Browser One").is_none());
    click(&mut h, "Browser Utility");
    click(&mut h, "Browser One");
    assert!(h.query_by_label("Made: by Aino").is_some());
    assert!(details(&dir, "One").author.is_empty());
    h.get_by_label("Browser One").click_secondary();
    h.run();
    click(&mut h, "Export…");
    let asked = h.state_mut().take_pick_request().expect("the collection supplied the missing author");
    let copy = dir.join("Exported.utility.preset.suhina");
    h.state_mut().set_picked(asked.field, copy.clone());
    assert_eq!(suhina_session::preset_file_details(&copy).unwrap().author, "Aino");
    assert!(details(&dir, "One").author.is_empty());
    h.run();
    h.get_by_label("Browser One").click_secondary();
    h.run();
    click(&mut h, "Take out of the collection");
    assert!(h.state_mut().projects_mut().collections()[0].collection.as_ref().unwrap().presets.is_empty());
    click(&mut h, "Browser My presets");
    click(&mut h, "Browser One");
    assert!(h.query_by_label("Made: by Aino").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_effect_picker_extends_a_trial_without_intermediate_keeps() {
    // The compressor keeps repainting its meters. Check the effect of each click
    // without waiting for the whole window to stop repainting.
    fn press(h: &mut Harness<'static, App>, label: &str) {
        h.get_by_label(label).click();
        h.run_steps(4);
    }

    let (dir, mut h) = view("view-trial-chain");
    let track = suhina_engine::model::TrackId(drums(&h));
    let original = h.state().session().unwrap().project().channel_of_track(track).unwrap().devices.clone();
    let steps = h.state().session().unwrap().undo_steps();
    let add = |h: &mut Harness<'static, App>, name: &str| {
        press(h, "Add an effect to the trial chain");
        assert!(h.state().quick_add_open());
        h.event(egui::Event::Text(name.into()));
        h.run_steps(4);
        press(h, &format!("Try {name} in the chain"));
        assert!(!h.state().quick_add_open());
    };
    for keep in [false, true] {
        press(&mut h, "Browser One");
        press(&mut h, "Try on Drums");
        press(&mut h, "Add a device to Drums");
        assert!(h.query_by_label("Track: Drums · Add to trial chain").is_some());
        h.key_press(Key::Escape);
        h.run_steps(4);
        assert_eq!(h.state().session().unwrap().tried_preset().unwrap().count, 1);
        add(&mut h, "Compressor");
        if keep {
            add(&mut h, "Telephone");
        } else {
            press(&mut h, "Add Two to the trial chain");
            assert_eq!(h.state().session().unwrap().tried_preset().unwrap().name, "Two");
            press(&mut h, "Browser Three");
        }
        let session = h.state().session().unwrap();
        let heard = session.devices_with_trial(track).unwrap();
        assert_eq!(heard.len(), 4);
        assert_eq!(heard[..1], original);
        assert_eq!(heard[2].name, "Compressor");
        assert_eq!(session.tried_preset().unwrap().name, if keep { "Telephone" } else { "Three" });
        assert_eq!(session.undo_steps(), steps);
        assert_eq!(session.project().channel_of_track(track).unwrap().devices, original);
        if keep {
            press(&mut h, "Keep the whole chain on the track");
            assert_eq!(h.state().session().unwrap().project().channel_of_track(track).unwrap().devices, heard);
            h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
            h.run_steps(4);
        } else {
            press(&mut h, "Discard the whole trial chain");
        }
        let session = h.state().session().unwrap();
        assert!(session.tried_preset().is_none());
        assert_eq!(session.project().channel_of_track(track).unwrap().devices, original);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
