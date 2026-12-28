// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Launch keys in the window (`docs/spec/ui-session-view.md` › Launch keys): the mapping mode
//! maps a key to the picked slot, scene or stop button with `mapping.add`, and the key then launches it while the
//! Launcher view is shown, ahead of a shortcut on the same key.

#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::{
    ControllerMapping, LaunchMode, LaunchQuantization, MappingSource, MappingTarget, Project, TrackId,
};
use suhina_engine::{AudioPool, Renderer};
use suhina_session::{Player, Session};
use suhina_ui::demo::demo_project;
use suhina_ui::{App, Status, View, kit::theme};

/// The demo project in the window with an engine that is attached but not playing, so a
/// launch is taken and says so. The renderer is kept so the engine's queue stays open.
fn window() -> (Harness<'static, App>, Renderer) {
    window_with_project(demo_project())
}

fn window_with_project(project: Project) -> (Harness<'static, App>, Renderer) {
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    session.attach_player(Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1280.0, 800.0))
        .with_step_dt(0.25)
        .with_max_steps(4)
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    theme::install(&harness.ctx);
    harness.run();
    (harness, renderer)
}

#[test]
fn focusing_the_color_picker_releases_a_held_gate_launch() {
    use serde_json::json;
    use suhina_ui::kit::widgets::Action;

    let mut project = demo_project();
    let clip = project.launcher.columns[0].slots[0].clip.as_mut().unwrap();
    clip.launch.mode = LaunchMode::Gate;
    clip.launch.quantization = LaunchQuantization::None;
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::key("Q").unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    let (mut h, mut renderer) = window_with_project(project);
    h.state_mut().run(&Action::new("ui.colorPicker", json!({"tracks":[1]})));
    h.run();
    h.get_by_label("View: Field").click();
    h.run();
    h.get_by_label("Track Drums").click();
    h.run();
    h.key_down(Key::Q);
    h.run();
    let mut samples = [0.0; 256];
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, Some(0));

    // A non-text control takes the keys while Q is still physically held.
    // Playback keeps requesting repaints: advance fixed UI frames, never wait for it to settle.
    h.get_by_label("Color field").click();
    h.run_steps(2);
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, None);
    h.key_up(Key::Q);
    h.run_steps(2);
    h.get_by_label("Track Drums").click();
    h.run_steps(2);
    h.key_down(Key::Q);
    h.run_steps(2);
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, Some(0));
    h.key_up(Key::Q);
    h.run_steps(2);
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, None);
}

fn mappings(harness: &Harness<'static, App>) -> Vec<(MappingSource, MappingTarget)> {
    let session = harness.state().session().unwrap();
    session.project().controller_mappings.iter().map(|m| (m.source.clone(), m.target)).collect()
}

fn status(harness: &Harness<'static, App>) -> String {
    match harness.state().status() {
        Status::Hint(text) | Status::Done(text) | Status::Error(text) => text.clone(),
    }
}

fn press(harness: &mut Harness<'static, App>, key: Key) {
    harness.key_press(key);
    harness.run();
}

#[test]
fn the_mapping_mode_maps_a_key_that_then_launches_the_slot() {
    let (mut harness, _renderer) = window();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::M);
    harness.run();
    assert!(status(&harness).contains("Mapping:"), "{}", status(&harness));

    // In the mapping mode a click picks the slot and launches nothing.
    harness.get_by_label("Map a key to Drums scene 1").click();
    harness.run();
    press(&mut harness, Key::Q);
    let slot = MappingTarget::Slot { track: TrackId(1), scene: 0 };
    assert_eq!(mappings(&harness), [(MappingSource::key("Q").unwrap(), slot)]);
    assert_eq!(status(&harness), "Mapped Q to track 1 scene 1");

    // Escape leaves the mode; Q now launches the slot.
    press(&mut harness, Key::Escape);
    assert!(harness.query_by_label("Map a key to Drums scene 1").is_none());
    press(&mut harness, Key::Q);
    assert_eq!(status(&harness), "Launched scene 1 on Drums");

    // Undo takes the mapping back: Q launches nothing.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(mappings(&harness).is_empty());
}

/// Plays `key` on channel 10 of a pad controller's input port, down or up, and draws a frame.
fn pad(harness: &mut Harness<'static, App>, key: u8, down: bool) {
    let source = suhina_engine::LiveSource { port: suhina_engine::port_id("Pads"), channel: 9 };
    let event = if down {
        suhina_engine::LiveEvent::NoteOn { key, velocity: 0.8 }
    } else {
        suhina_engine::LiveEvent::NoteOff { key }
    };
    harness.state().projects().live_input().send_from(source, event);
    // Playback keeps asking for frames: draw a fixed number, never wait for it to settle.
    harness.run_steps(2);
}

#[test]
fn the_mapping_mode_maps_a_pad_that_then_launches_the_slot() {
    let (mut harness, _renderer) = window();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::M);
    harness.run();
    harness.get_by_label("Map a key to Drums scene 1").click();
    harness.run();
    pad(&mut harness, 36, true);
    pad(&mut harness, 36, false);
    let slot = MappingTarget::Slot { track: TrackId(1), scene: 0 };
    assert_eq!(mappings(&harness), [(MappingSource::note(10, 36).unwrap(), slot)]);
    assert_eq!(status(&harness), "Mapped Ch 10 Note 36 to track 1 scene 1");
    assert_eq!(harness.state().projects().live_input().held_mapped_notes(), 0);

    // Out of the mode the pad launches the slot, in the Arrangement view too.
    press(&mut harness, Key::Escape);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    pad(&mut harness, 36, true);
    assert_eq!(status(&harness), "Launched scene 1 on Drums");
    assert_eq!(harness.state().projects().live_input().held_mapped_notes(), 1, "the pad is the mapping's");
    pad(&mut harness, 36, false);
    // A pad nothing maps is not taken: it plays the armed tracks as before.
    pad(&mut harness, 37, true);
    assert_eq!(harness.state().projects().live_input().held_mapped_notes(), 0);
}

#[test]
fn a_pad_whose_track_was_deleted_plays_until_an_undo_brings_the_track_back() {
    use suhina_ui::kit::widgets::Action;

    let mut project = demo_project();
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::note(10, 36).unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    let (mut h, _renderer) = window_with_project(project);
    h.state_mut().run(&Action::new("track.delete", serde_json::json!({ "track": 1 })));
    h.run_steps(2);
    pad(&mut h, 36, true);
    assert_eq!(h.state().projects().live_input().held_mapped_notes(), 0, "the note is not taken: it plays");
    pad(&mut h, 36, false);
    h.state_mut().run(&Action::new("edit.undo", serde_json::json!({})));
    h.run_steps(2);
    pad(&mut h, 36, true);
    assert_eq!(h.state().projects().live_input().held_mapped_notes(), 1);
    assert_eq!(status(&h), "Launched scene 1 on Drums");
}

#[test]
fn a_pad_let_go_while_a_dialog_is_open_still_releases_its_gate_clip() {
    use suhina_ui::kit::widgets::Action;

    let mut project = demo_project();
    let clip = project.launcher.columns[0].slots[0].clip.as_mut().unwrap();
    clip.launch.mode = LaunchMode::Gate;
    clip.launch.quantization = LaunchQuantization::None;
    project.controller_mappings.push(ControllerMapping {
        source: MappingSource::note(10, 36).unwrap(),
        target: MappingTarget::Slot { track: TrackId(1), scene: 0 },
    });
    let (mut h, mut renderer) = window_with_project(project);
    let mut samples = [0.0; 256];
    pad(&mut h, 36, true);
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, Some(0));

    // The About dialog holds the frame's actions; the pad's release is not one of them.
    h.state_mut().run(&Action::new("help.about", serde_json::json!({})));
    h.run_steps(2);
    pad(&mut h, 36, false);
    renderer.process(&mut samples);
    assert_eq!(renderer.monitor().column(0).unwrap().playing, None);
}

#[test]
fn a_mapped_key_wins_over_a_shortcut_only_in_the_session_view() {
    let (mut harness, _renderer) = window();
    // Tab switches the views; mapped to scene 2, it launches the scene in the Launcher view.
    harness.get_by_label("Map keys to slots and scenes").click();
    harness.run();
    harness.get_by_label("Launch scene 2 Groove").click();
    harness.run();
    press(&mut harness, Key::Tab);
    assert_eq!(mappings(&harness), [(MappingSource::key("Tab").unwrap(), MappingTarget::Scene { scene: 1 })]);
    assert_eq!(harness.state().view(), View::Session, "the mapping mode took Tab");
    harness.get_by_label("Map keys to slots and scenes").click();
    harness.run();

    press(&mut harness, Key::Tab);
    assert_eq!(status(&harness), "Launched scene 2");
    assert_eq!(harness.state().view(), View::Session);

    // In the Arrangement view Tab is the shortcut again.
    harness.get_by_label("Arrangement view").click();
    harness.run();
    press(&mut harness, Key::Tab);
    assert_eq!(harness.state().view(), View::Session);
}

#[test]
fn delete_in_the_mapping_mode_removes_the_keys_of_the_picked_control() {
    let (mut harness, _renderer) = window();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::M);
    harness.run();
    harness.get_by_label("Stop Drums").click();
    harness.run();
    press(&mut harness, Key::S);
    assert_eq!(mappings(&harness), [(MappingSource::key("S").unwrap(), MappingTarget::Stop { track: TrackId(1) })]);
    press(&mut harness, Key::Delete);
    assert!(mappings(&harness).is_empty());
    assert_eq!(status(&harness), "Removed the keys of the stop button of track 1");
}

#[test]
fn a_text_field_keeps_a_mapped_key() {
    let (mut harness, _renderer) = window();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::M);
    harness.run();
    harness.get_by_label("Map a key to Drums scene 1").click();
    harness.run();
    press(&mut harness, Key::Q);
    press(&mut harness, Key::Escape);
    // Ctrl+F shows the browser and puts the keys in its search field: Q is typed, not launched.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
    harness.run();
    assert!(harness.ctx.text_edit_focused());
    let before = status(&harness);
    press(&mut harness, Key::Q);
    assert_eq!(status(&harness), before);
}
