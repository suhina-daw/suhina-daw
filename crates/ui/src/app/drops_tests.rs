// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn covered_lane(items: &[BrowserItem]) -> App {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(suhina_session::blank_project()), &[]);
    app.shown = View::Arrangement;
    let mut probe = DropProbe::new(Pos2::ZERO, items);
    probe.target = Some(DropTarget::NewTracks { beat: Some(0.0), scene: None });
    app.arrangement.drop = Some(probe);
    app
}

fn drag_input(held: bool, key: Option<Key>) -> egui::RawInput {
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::PointerButton {
        pos: Pos2::ZERO,
        button: egui::PointerButton::Primary,
        pressed: held,
        modifiers: egui::Modifiers::NONE,
    });
    if let Some(key) = key {
        input.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    input
}

#[test]
fn system_drop_without_a_release_event_ignores_the_later_cursor() {
    egui::Context::default()
        .run_ui(egui::RawInput::default(), |ui| {
            assert!(system_over_editor(ui, false, || true, |_| false));
            assert!(!system_over_editor(ui, true, || true, |_| false));
        })
        .textures_delta
        .clear();
}

#[test]
fn queued_release_uses_scaled_desktop_coordinates_even_after_the_pointer_moves() {
    let mut input = drag_input(false, None);
    let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
    viewport.inner_rect = Some(Rect::from_min_size(egui::pos2(-640., 30.), egui::vec2(600., 400.)));
    viewport.native_pixels_per_point = Some(1.5);
    input.events.push(egui::Event::PointerMoved(egui::pos2(210., 50.)));
    egui::Context::default()
        .run_ui(input, |ui| {
            assert_eq!(ui.input(release_position), Some((-960, 45)));
            assert!(!system_over_editor(ui, true, || true, |_| false));
            assert!(system_over_editor(ui, true, || false, |p| p == (-960, 45)));
            assert_eq!(ui.input(release_point), Some(Pos2::ZERO));
            let map = ui.input(|i| RemoteDrag::read(i, false));
            assert_eq!(map.release, Some((-960, 45)));
            for remote in [None, Some(map)] {
                assert!(!browser_over_editor(ui, remote, || true, |_| false));
                assert!(browser_over_editor(ui, remote, || false, |p| p == (-960, 45)));
            }
        })
        .textures_delta
        .clear();
}

#[cfg(windows)]
#[test]
fn f4_in_the_detached_map_hands_off_even_when_the_main_window_has_no_key() {
    let path = std::env::temp_dir().join("map.wav");
    let items = vec![drop::system_file(&path).unwrap()];
    let mut app = covered_lane(&items);
    app.browser.drag = Some(items);
    app.keymap.set("file.save", vec![crate::settings::keymap::Shortcut::parse("F4").unwrap()]);
    egui::Context::default()
        .run_ui(drag_input(true, Some(Key::F4)), |ui| {
            let manual = manual_handoff(ui, app.browser.drag.as_deref());
            assert!(manual);
            assert!(!manual_handoff(ui, app.browser.drag.as_deref()));
            assert!(ui.input_mut(|i| app.keymap.pressed(i, |_| true)).is_empty());
            app.map_window.drag = Some(ui.input(|i| RemoteDrag::read(i, manual)));
        })
        .textures_delta
        .clear();
    egui::Context::default()
        .run_ui(egui::RawInput::default(), |ui| {
            app.browser_drag(ui, false, false);
        })
        .textures_delta
        .clear();
    assert_eq!(app.take_drag_out().unwrap(), [path]);
    assert!(app.map_window.drag.is_none() && app.arrangement.drop.is_none());
}

#[test]
fn editor_consumes_browser_drag_once_even_on_rejection_escape_or_early_release() {
    let files = ["first.wav", "second.wav"].map(|name| std::env::temp_dir().join(name));
    let items: Vec<_> = files.iter().map(|path| drop::system_file(path).unwrap()).collect();
    for (held, key, accepted) in
        [(true, None, true), (true, None, false), (false, None, false), (true, Some(Key::Escape), false)]
    {
        let mut app = covered_lane(&items);
        let before = app.session().unwrap().project().clone();
        app.browser.drag = Some(items.clone());
        app.browser.drop_tag = Some("covered".into());
        app.browser.drop_folder = Some(std::env::temp_dir());
        let ctx = egui::Context::default();
        ctx.run_ui(drag_input(held, key), |ui| app.browser_drag(ui, true, false)).textures_delta.clear();
        if held && key.is_none() {
            assert_eq!(app.take_drag_out().unwrap(), files);
            app.drag_out_ended(Ok(accepted));
        }
        ctx.run_ui(drag_input(false, None), |ui| app.browser_drag(ui, false, false)).textures_delta.clear();
        assert!(app.browser.drag.is_none() && app.take_drag_out().is_none());
        assert!(app.browser.drop_tag.is_none() && app.browser.drop_folder.is_none());
        assert!(app.arrangement.drop.is_none() && app.pending_drop.is_none());
        assert_eq!(app.session().unwrap().project(), &before);
    }
}

#[cfg(windows)]
#[test]
fn f4_held_before_the_drag_does_not_handoff() {
    let items = [drop::system_file(&std::env::temp_dir().join("loop.wav")).unwrap()];
    let ctx = egui::Context::default();
    ctx.run_ui(drag_input(true, Some(Key::F4)), |ui| assert!(!manual_handoff(ui, None))).textures_delta.clear();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(ui.input(|i| i.key_down(Key::F4)));
        assert!(!manual_handoff(ui, Some(&items)));
    })
    .textures_delta
    .clear();
}

#[test]
fn instrument_crosses_editor_and_lands_once_on_the_uncovered_lane() {
    let items = vec![BrowserItem {
        key: "device:fm-synth".into(),
        name: "FM Synth".into(),
        kind: drop::ItemKind::Instrument,
        plugin: false,
    }];
    let mut app = covered_lane(&items);
    let before = app.session().unwrap().project().tracks.len();
    app.browser.drag = Some(items);
    let ctx = egui::Context::default();
    for (held, over_editor) in [(true, true), (false, false), (false, false)] {
        ctx.run_ui(drag_input(held, None), |ui| app.browser_drag(ui, over_editor, false)).textures_delta.clear();
    }
    assert_eq!(app.session().unwrap().project().tracks.len(), before + 1);
    assert!(app.browser.drag.is_none() && app.take_drag_out().is_none());
}

#[test]
fn editor_blocks_returned_system_files_and_partial_browser_selections() {
    let sample = drop::system_file(&std::env::temp_dir().join("loop.wav")).unwrap();
    let midi = drop::system_file(&std::env::temp_dir().join("notes.mid")).unwrap();
    let mut app = covered_lane(std::slice::from_ref(&sample));
    let before = app.session().unwrap().project().clone();
    let ctx = egui::Context::default();
    ctx.run_ui(drag_input(false, None), |ui| app.system_drag(ui, vec![sample.clone()], true, true, Some(Pos2::ZERO)))
        .textures_delta
        .clear();
    assert!(app.arrangement.drop.is_none() && app.pending_drop.is_none());
    let mut device = midi.clone();
    device.kind = drop::ItemKind::Instrument;
    for items in [vec![device], vec![midi.clone()], vec![sample, midi]] {
        app.browser.drag = Some(items);
        ctx.run_ui(drag_input(true, None), |ui| app.browser_drag(ui, true, false)).textures_delta.clear();
        assert!(app.browser.drag.is_some() && app.take_drag_out().is_none());
        ctx.run_ui(drag_input(true, None), |ui| app.browser_drag(ui, false, false)).textures_delta.clear();
        assert!(app.browser.drag.is_some());
        ctx.run_ui(drag_input(false, None), |ui| app.browser_drag(ui, true, false)).textures_delta.clear();
        assert!(app.browser.drag.is_none());
    }
    assert!(app.browser.drag.is_none() && app.take_drag_out().is_none());
    assert_eq!(app.session().unwrap().project(), &before);
}

#[test]
fn release_refreshes_a_faust_role_cached_during_hover() {
    let path = std::env::temp_dir().join(format!("suhina-drop-role-{}.dsp", std::process::id()));
    std::fs::File::create_new(&path).unwrap();
    let item = drop::system_file(&path).unwrap();
    let items = std::slice::from_ref(&item);
    let app = covered_lane(items);
    egui::Context::default()
        .run_ui(egui::RawInput::default(), |ui| {
            std::fs::write(&path, "process = _;").unwrap();
            assert_eq!(pad_item_role(&item), Some(PadItemRole::Effect));
            std::fs::write(&path, r#"declare role "instrument"; process = _;"#).unwrap();
            app.pointer_drop_target(ui, items, None, true);
            assert_eq!(pad_item_role(&item), Some(PadItemRole::Instrument));
        })
        .textures_delta
        .clear();
    std::fs::remove_file(path).unwrap();
}
