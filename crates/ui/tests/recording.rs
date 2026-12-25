// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The record controls (`docs/spec/recording.md` › In the window): the control bar's record
//! button and count-in menu, and the record button of an armed track's empty slot, clicked as a
//! user would, with an engine rendered offline.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::{AudioPool, Renderer};
use suhina_session::Session;
use suhina_ui::demo::demo_project;
use suhina_ui::{App, kit::theme};

fn app_with_engine(renderer: &mut Renderer) -> Harness<'static, App> {
    let mut session = Session::new(demo_project());
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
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
    harness
}

fn render_a_block(renderer: &mut Renderer) {
    renderer.process(&mut [0.0f32; 2 * 64]);
}

#[test]
fn an_armed_tracks_empty_slot_records_and_a_second_click_ends_the_take() {
    let mut renderer =
        Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut harness = app_with_engine(&mut renderer);
    let keys = suhina_engine::model::TrackId(3);
    assert!(harness.query_by_label("Record on Keys (scene 1)").is_none(), "only on armed tracks");
    harness.get_by_label("Arm Keys for recording").click();
    harness.run_steps(3);
    // A slot with a clip has no record button.
    assert!(harness.query_by_label("Record on Keys (scene 2)").is_none());
    harness.get_by_label("Record on Keys (scene 1)").click();
    harness.run_steps(3);
    assert_eq!(harness.state().session().and_then(|s| s.recording_slot(keys)), Some(0));
    render_a_block(&mut renderer);
    harness.run_steps(3);
    harness.get_by_label("End the recording on Keys (scene 1)").click();
    harness.run_steps(3);
    assert_eq!(harness.state().session().and_then(|s| s.recording_slot(keys)), None, "ending");
}

#[test]
fn the_control_bar_records_into_the_arrangement_and_sets_the_count_in() {
    let mut renderer =
        Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut harness = app_with_engine(&mut renderer);
    let records = |h: &Harness<'static, App>| h.state().session().is_some_and(Session::records_arrangement);
    // Nothing armed: the click says why.
    harness.get_by_label("Record into the arrangement").click();
    harness.run_steps(3);
    assert!(!records(&harness));
    match harness.state().status() {
        suhina_ui::Status::Error(message) => assert!(message.contains("arm"), "{message}"),
        other => panic!("expected an error, got {other:?}"),
    }
    harness.get_by_label("Arm Keys for recording").click();
    harness.run_steps(3);
    harness.get_by_label("Record into the arrangement").click();
    harness.run_steps(3);
    assert!(records(&harness));
    render_a_block(&mut renderer);
    harness.get_by_label("Stop recording").click();
    harness.run_steps(3);
    assert!(!records(&harness));

    harness.get_by_label("Count-in").click();
    harness.run_steps(3);
    harness.get_by_label("2 bars").click();
    harness.run_steps(3);
    assert_eq!(harness.state().session().map(Session::count_in_bars), Some(2));
}

#[test]
fn the_record_key_records_into_the_arrangement_and_ends_the_take() {
    let mut renderer =
        Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut harness = app_with_engine(&mut renderer);
    let records = |h: &Harness<'static, App>| h.state().session().is_some_and(Session::records_arrangement);
    assert_eq!(harness.state().keymap().binding_text("transport.toggleRecord").as_deref(), Some("F9"));
    harness.get_by_label("Arm Keys for recording").click();
    harness.run_steps(3);
    harness.key_press(egui::Key::F9);
    harness.run_steps(3);
    assert!(records(&harness), "the key starts recording, as the record button does");
    render_a_block(&mut renderer);
    harness.key_press(egui::Key::F9);
    harness.run_steps(3);
    assert!(!records(&harness), "and ends the take");
}

#[test]
fn the_arm_key_arms_the_selected_track_and_disarms_it() {
    use suhina_engine::model::TrackId;
    use suhina_ui::settings::keymap::{Keymap, Shortcut};
    let mut renderer =
        Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut harness = app_with_engine(&mut renderer);
    let key = Shortcut::new(egui::Modifiers::SHIFT, egui::Key::R);
    let mut keymap = Keymap::default();
    keymap.set("selection.arm", vec![key]);
    harness.state_mut().set_keymap(keymap);
    harness.run();
    let armed = |h: &Harness<'static, App>| {
        let mut armed = h.state().session().map(Session::armed).unwrap_or_default();
        armed.sort();
        armed
    };
    let press = |h: &mut Harness<'static, App>| {
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
        h.run_steps(3);
    };
    let select = |h: &mut Harness<'static, App>, name: &str| {
        h.get_by_label(&format!("Track {name}")).click();
        h.run_steps(3);
    };
    select(&mut harness, "Keys");
    press(&mut harness);
    assert_eq!(armed(&harness), [TrackId(3)]);
    // Arming another track disarms the one armed before, as a click on its arm button does.
    select(&mut harness, "Bass");
    press(&mut harness);
    assert_eq!(armed(&harness), [TrackId(2)]);
    press(&mut harness);
    assert_eq!(armed(&harness), [], "pressed again, it disarms");
    // A return track records nothing: the key leaves the arm and says why.
    select(&mut harness, "A Reverb");
    press(&mut harness);
    assert_eq!(armed(&harness), []);
    match harness.state().status() {
        suhina_ui::Status::Hint(message) => assert!(message.contains("arm"), "{message}"),
        other => panic!("expected a hint, got {other:?}"),
    }
}

#[test]
fn the_metronome_menu_picks_its_sound_and_where_it_plays() {
    let mut renderer =
        Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
    let mut harness = app_with_engine(&mut renderer);
    let metronome = |h: &Harness<'static, App>| h.state().session().map(|s| (s.metronome().sound, s.click_route()));
    // A submenu opens as the pointer rests on it.
    let hover = |h: &mut Harness<'static, App>, label: &str| {
        let at = h.get_by_label(label).rect().center();
        h.hover_at(at);
        h.run_steps(3);
    };
    harness.get_by_label("Metronome on").click_secondary();
    harness.run_steps(3);
    // The sounds by family: the recorded soft hit and what is made from it are one family.
    hover(&mut harness, "Sound");
    hover(&mut harness, "Soft");
    harness.get_by_label("Knock").click();
    harness.run_steps(3);
    assert_eq!(metronome(&harness), Some(("knock".to_string(), suhina_engine::ClickRoute::PreFader)));
    // The first beat of a bar can play a sound of its own.
    harness.get_by_label("Metronome on").click_secondary();
    harness.run_steps(3);
    hover(&mut harness, "Bar sound");
    hover(&mut harness, "Tones");
    harness.get_by_label("Wood").click();
    harness.run_steps(3);
    assert_eq!(harness.state().session().and_then(|s| s.metronome().accent), Some("wood".to_string()));
    harness.get_by_label("Metronome on").click_secondary();
    harness.run_steps(3);
    harness.get_by_label("Post-fader").click();
    harness.run_steps(3);
    assert_eq!(metronome(&harness), Some(("knock".to_string(), suhina_engine::ClickRoute::PostFader)));
    // The main strip's metronome has the same menu.
    harness.get_by_label("Main metronome").click_secondary();
    harness.run_steps(3);
    harness.get_by_label("Through Main").click();
    harness.run_steps(3);
    assert_eq!(metronome(&harness).map(|m| m.1), Some(suhina_engine::ClickRoute::ThroughMain));
}

/// Dragging the metronome's button moves its level from what it is, up or down, by either button:
/// the control bar's, whose slider opens under it, and Main's, whose slider opens over it. The
/// level is kept in the settings, for the next project and the next start.
#[test]
fn the_metronome_s_level_is_dragged_from_what_it_is_and_kept() {
    let level = |h: &Harness<'static, App>| h.state().session().unwrap().metronome().db;
    for button in ["Metronome on", "Main metronome"] {
        let mut renderer =
            Renderer::stopped(&demo_project(), &AudioPool::new(), 48_000, suhina_session::devices()).unwrap();
        let mut harness = app_with_engine(&mut renderer);
        assert!((level(&harness) + 6.0).abs() < 0.01, "{}", level(&harness));
        let at = harness.get_by_label(button).rect().center();
        for (points, down) in [(12.0, true), (9.0, false)] {
            let before = level(&harness);
            let to = at + egui::vec2(0.0, if down { points } else { -points });
            harness.hover_at(at);
            harness.run_steps(2);
            harness.drag_at(at);
            harness.run_steps(2);
            harness.hover_at(to);
            harness.run_steps(2);
            harness.drop_at(to);
            harness.run_steps(4);
            // 104 points of slider for 66 dB.
            let moved = level(&harness) - before;
            assert!((moved.abs() - f64::from(points) * 66.0 / 104.0).abs() < 0.8, "{button}: moved {moved}");
            assert_eq!(moved < 0.0, down, "{button}: moved {moved}");
        }
        let kept = f64::from(harness.state().settings().view.metronome_level) / 10.0;
        assert!((kept - level(&harness)).abs() < 0.06, "{kept}");
        harness.state_mut().set_session(suhina_session::Session::new(suhina_ui::demo::demo_project()), &[]);
        harness.run_steps(4);
        assert!((level(&harness) - kept).abs() < 0.06, "the next project has it: {}", level(&harness));
    }
}
