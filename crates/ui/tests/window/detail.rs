// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The detail area: devices, their selection and removal, and the piano roll a clip opens.

use super::*;

#[test]
fn utility_arrow_steps_use_displayed_units_and_follow_settings() {
    use egui_kittest::kittest::NodeT;
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut h = window(app);
    h.get_by_label("Track Drums").click();
    h.run();
    let value =
        |h: &Harness<'static, App>, label: &str| h.get_by_label(label).accesskit_node().numeric_value().unwrap();
    let check = |h: &mut Harness<'static, App>, label: &str, key, normal, fine| {
        h.get_by_label(label).click();
        h.run();
        h.key_press(key);
        h.run();
        assert_eq!(value(h, label), normal, "{label} arrow");
        h.key_press_modifiers(Modifiers::SHIFT, key);
        h.run();
        assert_eq!(value(h, label), fine, "{label} with Shift");
    };
    check(&mut h, "Balance", Key::ArrowRight, 0.05, 0.06);
    check(&mut h, "Mid/Side", Key::ArrowLeft, -0.01, -0.011);
    check(&mut h, "Width", Key::ArrowUp, 1.25, 1.26);
    check(&mut h, "Crossover", Key::ArrowDown, 115., 114.);

    // A change in the Settings window takes effect on an open device and is handed out for saving.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    h.run();
    h.get_by_label("Settings page: Keys").click();
    h.run();
    for label in ["Whole numbers: 10", "Whole numbers with Shift: 2", "Decimals: 0.5", "Decimals with Shift: 0.2"] {
        h.get_by_label(label).click();
        h.run();
    }
    let saved = h.state_mut().take_changed_settings().unwrap().to_text();
    let (settings, warnings) = suhina_ui::settings::Settings::from_text(&saved);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(&settings, h.state().settings());
    h.get_by_label("Close settings").click();
    h.run();
    check(&mut h, "Balance value", Key::ArrowDown, -0.04, -0.06);
    check(&mut h, "Mid/Side value", Key::ArrowUp, -0.006, -0.004);
    check(&mut h, "Bass Mono Frequency", Key::ArrowRight, 124., 126.);

    // At a half step the readout rounds to -51.6%. A custom 0.2 point step must reach -51.4%.
    h.get_by_label("Mid/Side").click();
    h.run();
    h.event(egui::Event::Text("-51.55".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(value(&h, "Mid/Side"), -0.5155);
    // Enter ends number entry. Click again to focus the slider for arrow edits.
    h.get_by_label("Mid/Side").click();
    h.run();
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run();
    assert_eq!(value(&h, "Mid/Side"), -0.514);
}

#[test]
fn utility_crossover_takes_all_four_arrows_and_typed_hertz_in_the_docked_panel() {
    use egui_kittest::kittest::NodeT;
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut h = window(app);
    h.get_by_label("Track Drums").click();
    h.run();
    let label = "Bass Mono Frequency";
    let frequency = |h: &Harness<'static, App>| h.get_by_label(label).accesskit_node().numeric_value().unwrap();
    let start = frequency(&h);
    h.get_by_label(label).click();
    h.run();
    assert_eq!(frequency(&h), start);
    for (key, steps) in [(Key::ArrowRight, 1), (Key::ArrowLeft, 0), (Key::ArrowUp, 1), (Key::ArrowDown, 0)] {
        h.key_press(key);
        h.run();
        let wanted = start + f64::from(steps) * 5.;
        assert!((frequency(&h) - wanted).abs() < 1e-6, "{key:?} gave {} instead of {wanted}", frequency(&h));
    }
    h.event(egui::Event::Text("185".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(frequency(&h), 185.);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run();
    assert!((frequency(&h) - start).abs() < 1e-6);
}

#[test]
fn a_devices_menu_removes_it_and_undo_brings_it_back() {
    let device_count =
        |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[0].devices.len()).unwrap_or(0);
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some());
    // The panel's right-click menu: Remove device takes it off the track.
    harness.get_by_label("Device Utility").click_secondary();
    harness.run();
    harness.get_by_label("Remove device").click();
    harness.run();
    assert_eq!(device_count(&harness), 0, "the device is gone");
    assert!(harness.query_by_label("Device Utility").is_none());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(device_count(&harness), 1, "the device is back");
    assert!(harness.query_by_label("Device Utility").is_some());
    // A click selects the device, and the Delete key takes it off the track the same way.
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(device_count(&harness), 0, "the selected device is gone");
    assert!(harness.query_by_label("Device Utility").is_none());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(device_count(&harness), 1, "the device is back");
}

/// Removing a selected device and undoing it brings the device back without selecting it
/// again: the selection is not an edit. A later click selects it as any click does.
#[test]
fn undoing_a_removed_selected_device_does_not_select_it_again() {
    let selected = |h: &Harness<'static, App>| h.state().session().and_then(Session::selected_device_path);
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    assert_eq!(selected(&harness), Some(vec![0]));
    harness.get_by_label("Device Utility").click_secondary();
    harness.run();
    harness.get_by_label("Remove device").click();
    harness.run();
    assert_eq!(selected(&harness), None, "the removed device left the selection");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some(), "undo brought the device back");
    assert_eq!(selected(&harness), None, "undo did not select the restored device");
    harness.get_by_label("Device Utility").click();
    harness.run();
    assert_eq!(selected(&harness), Some(vec![0]), "a click selects it");
}

/// A header clicked with no device picked gives Delete to its track: following the session's
/// first device does not turn Delete into a device removal.
#[test]
fn a_header_click_alone_gives_delete_to_the_track() {
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(!names(&harness).iter().any(|n| n == "Drums"), "Delete removed the track: {:?}", names(&harness));
}

/// Save as preset… on the device's menu (`device.savePreset`, docs/decisions/
/// 0036-library-and-shipped-content.md › 5): the preset field starts empty, a typed
/// name saves the device's values into the library, and the status bar says where.
#[test]
fn a_devices_menu_saves_a_preset_under_the_typed_name() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-save-preset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::new(project_with_a_device());
    session.set_library_base(dir.clone());
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Device Utility").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Device name").is_some());
    assert!(harness.query_by_label("Preset name").is_some());
    // Each field is on its label's line, the labels where the entries' words start, 8 points in.
    let left = harness.get_by_label("Group").rect().left() + 8.0;
    for (label, field) in [("Device name", "Rename Utility"), ("Preset name", "Preset name for Utility")] {
        let (label, field) = (harness.get_by_label(label).rect(), harness.get_by_label(field).rect());
        assert!((label.left() - left).abs() < 0.5, "{label} starts at {left}");
        assert!(field.left() > label.right() && field.y_range().contains(label.center().y), "{field} beside {label}");
    }
    harness.get_by_label("Preset name for Utility").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Preset name for Utility").type_text("Home Squeeze");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let path = dir.join("Presets/utility/Home Squeeze.utility.preset.suhina");
    assert!(path.exists(), "the preset saved into the library, but the status bar says {:?}", harness.state().status());
    let read = suhina_device_registry::preset(&std::fs::read(&path).unwrap(), 1).unwrap();
    assert_eq!(read.name, "Home Squeeze");
    assert!(read.params.iter().any(|(id, value)| *id == "gain" && *value == -3.5), "{read:?}");
    assert!(
        matches!(harness.state().status(), Status::Hint(text) if text.contains("saved into the library's Presets folder")),
        "{:?}",
        harness.state().status()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A device added from a preset shows the preset's name in its header; the device added without
/// one keeps its own name.
#[test]
fn a_device_header_shows_the_presets_name() {
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.add", &json!({ "track": 1, "stock": "fm-synth/warm-fm-bass" })).unwrap();
    session.execute("device.add", &json!({ "track": 2, "id": "fm-synth" })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track 1 Warm FM Bass").click();
    harness.run();
    assert!(harness.query_by_label("Device Warm FM Bass").is_some(), "the preset's name is the header");
    assert!(harness.query_by_label("Device FM Synth").is_none());
    let panel = harness.get_by_label("Device Warm FM Bass").rect();
    harness.hover_at(egui::pos2(panel.left() + 50.0, panel.top() + 10.0));
    for _ in 0..8 {
        harness.step();
    }
    harness.run();
    assert!(
        harness.query_by_label("Preset of FM Synth").is_some(),
        "hovering the title says which device the preset is for"
    );
    harness.get_by_label("Track 2 FM Synth").click();
    harness.run();
    assert!(harness.query_by_label("Device FM Synth").is_some(), "a device without a preset keeps its name");
    let panel = harness.get_by_label("Device FM Synth").rect();
    harness.hover_at(egui::pos2(panel.left() + 50.0, panel.top() + 10.0));
    for _ in 0..8 {
        harness.step();
    }
    harness.run();
    assert!(
        harness.query_by_label_contains("Preset of").is_none(),
        "a device added without a preset has no preset hover text"
    );
}

/// A folded strip keeps its double-click hint under the preset hover line; a plain strip shows
/// only the hint.
#[test]
fn a_folded_strip_keeps_its_hint_under_the_preset_hover_text() {
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.add", &json!({ "track": 1, "stock": "fm-synth/warm-fm-bass" })).unwrap();
    session.execute("device.setCollapsed", &json!({ "track": 1, "device": 0, "collapsed": true })).unwrap();
    session.execute("device.add", &json!({ "track": 2, "id": "fm-synth" })).unwrap();
    session.execute("device.setCollapsed", &json!({ "track": 2, "device": 0, "collapsed": true })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track 1 Warm FM Bass").click();
    harness.run();
    let strip = harness.get_by_label("Device Warm FM Bass").rect();
    harness.hover_at(strip.center());
    for _ in 0..8 {
        harness.step();
    }
    harness.run();
    assert!(harness.query_by_label_contains("Preset of FM Synth").is_some());
    assert!(harness.query_by_label_contains("double-click to open its panel again").is_some());
    harness.get_by_label("Track 2 FM Synth").click();
    harness.run();
    let strip = harness.get_by_label("Device FM Synth").rect();
    harness.hover_at(strip.center());
    for _ in 0..8 {
        harness.step();
    }
    harness.run();
    assert!(harness.query_by_label_contains("double-click to open its panel again").is_some());
    assert!(harness.query_by_label_contains("Preset of").is_none());
}

/// The device menu's name fields drop a draft from another device at the same place, so a
/// preset that replaces it shows its own name in Rename and Save as preset….
#[test]
fn a_devices_menu_fields_follow_a_new_device_at_the_same_place() {
    let mut session = Session::new(suhina_session::blank_project());
    session.execute("device.add", &json!({ "track": 1, "stock": "fm-synth/warm-fm-bass" })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track 1 Warm FM Bass").click();
    harness.run();
    harness.get_by_label("Device Warm FM Bass").click_secondary();
    harness.run();
    assert_eq!(harness.get_by_label("Rename Warm FM Bass").value().as_deref(), Some("Warm FM Bass"));
    assert_eq!(harness.get_by_label("Preset name for Warm FM Bass").value().as_deref(), Some("Warm FM Bass"));
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Preset name for Warm FM Bass").is_none());
    harness.state_mut().run(&Action::new("device.add", json!({ "track": 1, "stock": "fm-synth/struck-fm-keys" })));
    harness.run();
    harness.get_by_label("Device Struck FM Keys").click_secondary();
    harness.run();
    assert_eq!(harness.get_by_label("Rename Struck FM Keys").value().as_deref(), Some("Struck FM Keys"));
    assert_eq!(harness.get_by_label("Preset name for Struck FM Keys").value().as_deref(), Some("Struck FM Keys"));
    // What is typed into the open menu survives the frames while typing.
    harness.get_by_label("Preset name for Struck FM Keys").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Preset name for Struck FM Keys").type_text("My Keys");
    harness.run();
    harness.run();
    assert_eq!(harness.get_by_label("Preset name for Struck FM Keys").value().as_deref(), Some("My Keys"));
}

#[test]
fn clicking_a_second_device_moves_the_selection_so_delete_takes_it() {
    use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions};
    let mut project = project_with_a_device();
    project.channels[0].devices.push(Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "Utility 2".into(),
        kind: DeviceKind::Builtin("utility".into()),
        enabled: true,
        state: None,
        params: vec![DeviceParam::new("gain", -3.5)],
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    // Click the FIRST device, then the second: the selection moves to the second, so the
    // Delete key takes the second off the track and the first stays.
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.get_by_label("Device Utility 2").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    let devices = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    assert_eq!(devices(&harness), ["Utility"], "the SECOND device went, not the first");
    // And clicking the first again moves the selection back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), ["Utility 2"], "now the first went");
}

#[test]
fn a_removals_undo_puts_the_selection_back_on_its_device() {
    use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions};
    let mut project = project_with_a_device();
    project.channels[0].devices.push(Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "Utility 2".into(),
        kind: DeviceKind::Builtin("utility".into()),
        enabled: true,
        state: None,
        params: vec![DeviceParam::new("gain", -3.5)],
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    let devices = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    harness.get_by_label("Track Drums").click();
    harness.run();
    // The second device is selected; the first is REMOVED from its menu: the selection follows
    // what it pointed at ("Utility 2"), which stood an index up afterwards.
    harness.get_by_label("Device Utility 2").click();
    harness.run();
    harness.get_by_label("Device Utility").click_secondary();
    harness.run();
    harness.get_by_label("Remove device").click();
    harness.run();
    assert_eq!(devices(&harness), ["Utility 2"], "the FIRST device went");
    // The undo restores it: the selection is back where it was, so the next Delete takes the
    // SELECTED device, not whatever index pointed at meanwhile.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(devices(&harness), ["Utility", "Utility 2"], "the undo put the device back");
    // Redo, straight after, repeats the removal: the selection follows that too, so Delete
    // takes the same selected device again.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    harness.run();
    assert_eq!(devices(&harness), ["Utility 2"], "the redo repeated the removal");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), Vec::<String>::new(), "delete takes the selected device again");
}

#[test]
fn the_detail_area_shows_the_selected_tracks_devices_in_a_row_or_stacked() {
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    assert!(harness.query_by_label("Device Utility").is_none());
    harness.get_by_label("Track Drums").click();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some());

    let ctx = harness.ctx.clone();
    let settings =
        suhina_ui::settings::Settings { device_layout: suhina_ui::settings::DeviceLayout::Stack, ..Default::default() };
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some());

    harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_none(), "Shift+Tab hides the detail area");
    // Closed stacked, it keeps its splitter along the window's right edge, to drag it open again.
    let splitter = harness.get_by_label("Detail area splitter").rect();
    assert!(splitter.height() > splitter.width(), "an upright splitter at the right: {splitter:?}");
}

#[test]
fn the_piano_roll_playhead_follows_a_launched_clip_not_the_transport() {
    let project = demo_project();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.run();
    // One-bar quantisation: a launch waits for the next bar.
    harness.state_mut().projects_mut().execute("launcher.setQuantization", &json!({ "value": "1 bar" })).unwrap();
    harness.state_mut().projects_mut().execute("transport.play", &json!({})).unwrap();
    let mut block = vec![0.0f32; 2 * 256];
    let mut pump = |harness: &mut Harness<'static, App>, renderer: &mut suhina_engine::Renderer, times: usize| {
        for _ in 0..times {
            harness.step();
            for _ in 0..8 {
                renderer.process(&mut block);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    // Two beats in: a click on the clip's name selects it without launching, and opened (as a
    // double-click opens it) the detail area shows its piano roll. Frames, not a run to rest: the
    // transport plays.
    pump(&mut harness, &mut renderer, 24);
    harness.get_by_label("Select Beat A on Drums (scene 1)").click();
    pump(&mut harness, &mut renderer, 1);
    harness.state_mut().open_selected_clip();
    pump(&mut harness, &mut renderer, 3);
    assert!(harness.query_by_label_contains("Piano roll,").is_some(), "the double-click opened the piano roll");
    // The clip is only selected, not playing: no playhead.
    assert!(harness.query_by_label_contains("Playhead at beat").is_none(), "no playhead while the clip is not playing");
    // Launch it on the mark: queued until the next bar, then playing.
    harness.get_by_label("Launch Beat A on Drums (scene 1)").click();
    let mut playing = false;
    for _ in 0..200 {
        pump(&mut harness, &mut renderer, 1);
        if harness.query_by_label("Stop Beat A on Drums (scene 1)").is_some() {
            playing = true;
            break;
        }
    }
    assert!(playing, "the clip plays at the bar");
    // The playhead is the clip's own position (the beats since its launch), not the transport's,
    // which by now is past the clip's end — the arrangement mapping would show none at all.
    assert!(
        harness.query_by_label_contains("Playhead at beat").is_some(),
        "the piano roll shows the launched clip's playhead"
    );
    // Stopped, there is none.
    harness.state_mut().projects_mut().execute("transport.stop", &json!({})).unwrap();
    pump(&mut harness, &mut renderer, 5);
    assert!(
        harness.query_by_label_contains("Playhead at beat").is_none(),
        "no playhead while the transport is stopped"
    );
}

#[test]
fn a_double_click_opens_the_new_clips_piano_roll() {
    let mut harness = window_with_step(demo_app(), 1.0 / 60.0);
    // The double-click selects the clip it makes: the detail area opens its properties and its
    // piano roll, empty.
    let at = harness.get_by_label("Stop Keys (scene 1)").rect().center();
    double_click_at(&mut harness, at);
    assert!(harness.query_by_label("Clip MIDI clip, scene 1").is_some(), "the properties show");
    assert!(harness.query_by_label("Piano roll, 0 notes").is_some(), "the piano roll opens");
    // One undo takes the clip off again, and the piano roll with it.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(harness.query_by_label("Piano roll, 0 notes").is_none(), "the piano roll closed");
}

/// One click on a slot only selects it, the detail area keeping the track's devices; a
/// double-click opens it there, and the keys move the selection, the clip view following it, and
/// launch it.
#[test]
fn a_selected_slot_shows_in_the_detail_area_and_keys_move_and_launch_it() {
    let mut harness = window(demo_app());
    assert!(harness.query_by_label("Clip Walk, scene 2").is_none());
    harness.get_by_label("Select Walk on Bass (scene 2)").click();
    harness.run();
    assert!(harness.query_by_label("Clip Walk, scene 2").is_none(), "a click only selects the slot");
    open_clip(&mut harness, "Select Walk on Bass (scene 2)");
    assert!(harness.query_by_label("Clip Walk, scene 2").is_some(), "a double-click opens it");

    harness.key_press(Key::ArrowDown);
    harness.run();
    assert!(harness.query_by_label("Clip Walk, scene 3").is_some());
    harness.key_press(Key::ArrowRight);
    harness.run();
    assert!(harness.query_by_label("Clip Chords 2, scene 3").is_some());

    // Enter launches it: here without an audio engine, which the status says.
    harness.key_press(Key::Enter);
    harness.run();
    match harness.state().status() {
        Status::Error(message) => assert!(message.contains("no audio engine"), "{message}"),
        other => panic!("expected the launch to be tried, got {other:?}"),
    }

    // The Arrangement view keeps its own selection.
    harness.get_by_label("Arrangement view").click();
    harness.run();
    assert!(harness.query_by_label("Clip Chords 2, scene 3").is_none());
}

/// With the clip view showing (a slot opened with a double-click), a launch selects its slot and
/// the view shows it; with Select on launch off, the selection stays.
#[test]
fn with_select_on_launch_off_a_launch_leaves_the_detail_area_alone() {
    let mut harness = window(demo_app());
    open_clip(&mut harness, "Select Beat A on Drums (scene 1)");
    assert!(harness.query_by_label("Clip Beat A, scene 1").is_some(), "the clip view shows");
    harness.get_by_label("Launch Walk on Bass (scene 2)").click();
    harness.run();
    assert!(harness.query_by_label("Clip Walk, scene 2").is_some(), "on by default: a launch selects");

    let ctx = harness.ctx.clone();
    let settings = suhina_ui::settings::Settings { select_on_launch: false, ..Default::default() };
    harness.state_mut().set_settings(&ctx, settings);
    harness.state_mut().set_browser_open(false);
    harness.get_by_label("Launch Chords 1 on Keys (scene 2)").click();
    harness.run();
    assert!(harness.query_by_label("Clip Walk, scene 2").is_some(), "the selection stays");
    assert!(harness.query_by_label("Clip Chords 1, scene 2").is_none());
}

#[test]
fn a_device_selects_and_deletes_even_beside_a_shown_clip() {
    let devices =
        |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[0].devices.len()).unwrap_or(0);
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    // A slot's clip opened (a double-click): the detail shows its properties and its piano roll.
    // The switch's Devices brings the track's chain up, whose panels pick as they do with the
    // chain alone.
    open_clip(&mut harness, "Select Beat A on Drums (scene 1)");
    harness.get_by_label("Show Devices").click();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some(), "the chain shows beside the clip");
    // The panel's click selects the device there too, and Delete takes it off the track.
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), 0, "the device went, the clip staying selected");
    // One undo puts it back.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(devices(&harness), 1, "the device is back");
}

/// Whether the detail area paints `text` (a hint such as "No clip selected", which is painted, not
/// a control with a label).
fn paints_text(harness: &Harness<'static, App>, text: &str) -> bool {
    fn has(shape: &egui::Shape, text: &str) -> bool {
        match shape {
            egui::Shape::Vec(inner) => inner.iter().any(|s| has(s, text)),
            egui::Shape::Text(t) => t.galley.text() == text,
            _ => false,
        }
    }
    harness.output().shapes.iter().any(|clipped| has(&clipped.shape, text))
}

/// With a track's devices showing, one click on a clip only selects it: the devices stay, those of
/// the clip's track, and no piano roll opens. A double-click opens the clip's piano roll
/// (`docs/spec/ui-clip-editor.md` › Where it opens).
#[test]
fn one_click_on_a_clip_keeps_the_devices_and_a_double_click_opens_its_piano_roll() {
    const CLIP: &str = "Clip Beat B on Drums at bar 17";
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    // Drums' devices, from a double-click on its header (clear of the header's buttons).
    let header = harness.get_by_label("Track Drums").rect();
    let fold = harness.get_by_label("Collapse Drums").rect();
    double_click_at(&mut harness, egui::pos2(fold.center().x, header.center().y));
    assert!(harness.query_by_label("Device Utility").is_some(), "Drums' devices show");
    assert!(harness.query_by_label_contains("Piano roll,").is_none());

    harness.get_by_label(CLIP).click();
    harness.run();
    assert!(harness.state().selected_clip().is_some(), "the click selected the clip");
    assert!(harness.query_by_label("Device Utility").is_some(), "the devices stay");
    assert!(harness.query_by_label_contains("Piano roll,").is_none(), "one click opens no piano roll");

    open_clip(&mut harness, CLIP);
    assert!(harness.query_by_label_contains("Piano roll,").is_some(), "a double-click opens the piano roll");
    assert!(harness.query_by_label("Device Utility").is_none(), "in the devices' place");
}

/// With the clip view showing, a click on an empty lane lets the clip go and keeps the clip view,
/// which says "No clip selected", at the height it had.
#[test]
fn a_click_on_an_empty_lane_keeps_the_clip_view_and_its_height() {
    const CLIP: &str = "Clip Beat B on Drums at bar 17";
    let mut harness = arrangement_app();
    open_clip(&mut harness, CLIP);
    assert!(harness.query_by_label_contains("Piano roll,").is_some(), "the clip view shows");
    assert!(!paints_text(&harness, "No clip selected"));
    let splitter = harness.get_by_label("Detail area splitter").rect();
    // A spot of a lane no clip covers, above the detail area.
    let clips: Vec<egui::Rect> = harness.query_all_by_label_contains("Clip ").map(|n| n.rect()).collect();
    let empty = harness
        .query_all_by_label_contains("Lane ")
        .map(|n| n.rect())
        .flat_map(|lane| {
            (0..100)
                .map(move |i| egui::pos2(lane.left() + 4.0 + i as f32 * (lane.width() - 8.0) / 100.0, lane.center().y))
        })
        .find(|p| !clips.iter().any(|c| c.expand(2.0).contains(*p)) && p.x < SIZE.0 - 8.0 && p.y < splitter.top() - 4.0)
        .expect("an empty spot on some lane");
    click_once_at(&mut harness, empty);
    assert_eq!(harness.state().selected_clip(), None, "the click let the clip go");
    assert!(harness.query_by_label_contains("Piano roll,").is_none(), "no clip to show");
    assert!(paints_text(&harness, "No clip selected"), "the clip view stays and says so");
    let kept = harness.get_by_label("Detail area splitter").rect();
    assert!((kept.top() - splitter.top()).abs() < 0.5, "the detail area keeps its height: {splitter:?} then {kept:?}");
}

/// In the Launcher view too, a header clicked after a device was picked gives Delete to its
/// track: the track goes, the device picked before stays (`docs/spec/arrangement-editing.md` ›
/// the track headers).
#[test]
fn a_launcher_header_click_after_a_device_pick_gives_delete_to_the_track() {
    let devices =
        |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[0].devices.len()).unwrap_or(0);
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    harness.get_by_label("Device Utility").click();
    harness.run();
    harness.get_by_label("Track Bass").click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(!names(&harness).iter().any(|n| n == "Bass"), "Delete removed the track: {:?}", names(&harness));
    assert_eq!(devices(&harness), 1, "the device picked before the header click stays");
}

/// `project` with every device of Drums' channel folded to a strip, so the whole chain shows in the
/// window even with several devices.
#[allow(clippy::expect_used)] // a test helper outside #[test] functions
fn folded(mut project: suhina_engine::model::Project) -> suhina_engine::model::Project {
    project.assign_ids().expect("the demo's ids");
    project.collapsed_devices = project.channels[0].devices.iter().map(|d| d.id).collect();
    project
}

/// Delete on the last device picks the one before it, so Delete again takes that one; on one with
/// a device after it, that device, now in its place.
#[test]
fn delete_picks_the_device_beside_the_one_removed() {
    use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions};
    let devices = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let mut project = project_with_a_device();
    for name in ["Utility 2", "Utility 3", "Utility 4"] {
        project.channels[0].devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: name.into(),
            kind: DeviceKind::Builtin("utility".into()),
            enabled: true,
            state: None,
            params: vec![DeviceParam::new("gain", -3.5)],
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    let mut app = App::new();
    app.set_session(Session::new(folded(project)), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let names = devices(&harness);
    // The last one: Delete takes it, and the one before is picked, so Delete takes it next.
    harness.get_by_label(&format!("Device {}", names[names.len() - 1])).click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), names[..names.len() - 1], "the last went");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), names[..names.len() - 2], "then the one before it");
    // The first one: the device after it, now first, is picked next.
    let left = devices(&harness);
    harness.get_by_label(&format!("Device {}", left[0])).click();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), left[1..], "the first went");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(devices(&harness), left[2..], "then the one after it");
}

/// Ctrl+X on the last device cuts it and picks the one before, once the cut has run, so Ctrl+X
/// again cuts that one: the pick moves as the panel goes, not a frame before it (the device beside
/// was lit while the cut panel and the chain's scroll still stood).
#[test]
fn a_cut_picks_the_device_beside_once_it_has_run() {
    use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions};
    let devices = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let mut project = project_with_a_device();
    for name in ["Utility 2", "Utility 3"] {
        project.channels[0].devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: name.into(),
            kind: DeviceKind::Builtin("utility".into()),
            enabled: true,
            state: None,
            params: vec![DeviceParam::new("gain", -3.5)],
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    let mut app = App::new();
    app.set_session(Session::new(folded(project)), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let names = devices(&harness);
    harness.get_by_label(&format!("Device {}", names[names.len() - 1])).click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(devices(&harness), names[..names.len() - 1], "the last was cut");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::X);
    harness.run();
    assert_eq!(devices(&harness), names[..names.len() - 2], "then the one before it, picked once the cut ran");
}

#[test]
fn removing_a_device_below_the_selected_one_moves_the_selection_with_it() {
    use suhina_engine::model::{Device, DeviceKind, DeviceParam, Extensions};
    let devices = |h: &Harness<'static, App>| {
        h.state()
            .session()
            .map(|s| s.project().channels[0].devices.iter().map(|d| d.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let mut project = project_with_a_device();
    project.channels[0].devices.push(Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "Utility 2".into(),
        kind: DeviceKind::Builtin("utility".into()),
        enabled: true,
        state: None,
        params: vec![DeviceParam::new("gain", -3.5)],
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let names = devices(&harness);
    let last = names.len() - 1;
    // The LAST device selected, then the FIRST removed: the selection follows its device up an
    // index, so Delete takes the same device off, not its neighbour.
    harness.get_by_label(&format!("Device {}", names[last])).click();
    harness.run();
    harness.get_by_label(&format!("Device {}", names[0])).click_secondary();
    harness.run();
    harness.get_by_label("Remove device").click();
    harness.run();
    assert_eq!(devices(&harness).len(), names.len() - 1, "the first device went");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(
        devices(&harness),
        Vec::<String>::new(),
        "the selected device went with the shift; a stale selection would have deleted nothing"
    );
    // One undo brings the Delete back, another the menu's removal.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(devices(&harness), ["Utility 2"], "the Delete undone: the removed device back");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(devices(&harness), ["Utility", "Utility 2"], "the menu's removal undone too");
}

#[test]
fn a_devices_switch_bypasses_it_and_a_click_again_enables_it() {
    let enabled = |h: &Harness<'static, App>| {
        h.state().session().map(|s| s.project().channels[0].devices[0].enabled).unwrap_or_default()
    };
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    // The switch bypasses: the device keeps its settings, the sound passes through.
    harness.get_by_label("Bypass Utility").click();
    harness.run();
    assert!(!enabled(&harness), "the device is bypassed");
    // A click again enables it.
    harness.get_by_label("Enable Utility").click();
    harness.run();
    assert!(enabled(&harness), "the device is enabled again");
    // One undo takes the enable off again; the bypass was an edit too.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(!enabled(&harness), "the undo undid the enable");
}

/// Without a player (no audio output), a device's automated parameter still shows the
/// automation's value at the start, not its own (#811).
#[test]
fn an_automated_parameter_shows_its_lane_without_a_player() {
    use egui_kittest::kittest::NodeT;
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = project_with_a_device();
    let mut lane = AutomationLane::new("gain");
    lane.points = vec![AutomationPoint::new(0.0, -12.0)].into();
    project.channels[0].devices[0].automation.push(lane);
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run();
    let gain = harness.get_by_label("Gain").accesskit_node().numeric_value();
    assert_eq!(gain, Some(-12.0), "the lane's value, not the device's -3.5");
}

/// The window on the Arrangement view with the audio project (one clip, `Loop`, warped on two
/// markers at beats 0 and 4), not opened yet.
#[allow(clippy::unwrap_used)]
fn audio_window() -> Harness<'static, App> {
    let (project, waveforms) = super::project_with_audio();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(Session::new(project), &[]);
    app.set_waveforms(waveforms);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    harness
}

/// [`audio_window`] with the clip opened in the audio editor.
fn opened_audio_editor() -> Harness<'static, App> {
    let mut harness = audio_window();
    let at = harness.get_by_label("Clip Loop on Loop at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    harness
}

/// [`opened_audio_editor`] with a software engine behind the session, so the transport commands
/// the editor sends reach a play start marker the test reads (`renderer.monitor()`).
fn opened_audio_editor_with_engine(renderer: &mut suhina_engine::Renderer) -> Harness<'static, App> {
    let (project, waveforms) = super::project_with_audio();
    let mut session = Session::new(project);
    session.attach_player(suhina_session::Player::new(renderer.controller(), None));
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    app.set_waveforms(waveforms);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let at = harness.get_by_label("Clip Loop on Loop at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    // The play start marker far past the clip, where no click in the editor can put it.
    harness.state_mut().run(&Action::new("transport.setStart", json!({ "beats": 40.0 })));
    harness.run();
    renderer.process(&mut [0.0f32; 2 * 64]);
    harness
}

/// The warp markers of the `Loop` clip as (beat, seconds).
#[allow(clippy::unwrap_used)]
fn loop_markers(harness: &Harness<'static, App>) -> Vec<(f64, f64)> {
    let project = harness.state().session().unwrap().project();
    let lane = project.arrangement.lanes.iter().find(|l| l.name == "Loop").unwrap();
    lane.clips[0].audio.warp_markers.iter().map(|m| (m.time, m.audio_time)).collect()
}

#[allow(clippy::unwrap_used)]
fn loop_clip_id(harness: &Harness<'static, App>) -> u32 {
    let project = harness.state().session().unwrap().project();
    project.arrangement.lanes.iter().find(|l| l.name == "Loop").unwrap().clips[0].id.0
}

fn drag_from_to(harness: &mut Harness<'static, App>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
}

/// An audio clip opened with a double-click shows its waveform in the detail area, where a MIDI
/// clip shows its piano roll (`docs/spec/ui-audio-editor.md`).
#[test]
fn a_double_clicked_audio_clip_opens_the_audio_editor() {
    let mut harness = audio_window();
    assert!(harness.query_by_label("Audio editor").is_none(), "nothing is opened yet");
    let at = harness.get_by_label("Clip Loop on Loop at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    assert!(harness.query_by_label("Audio editor").is_some(), "the waveform is on show");
    // Its two warp markers, and the buttons along its ruler.
    assert!(harness.query_by_label("Warp marker 1").is_some() && harness.query_by_label("Warp marker 2").is_some());
    assert!(harness.query_by_label("Fit").is_some() && harness.query_by_label("Reset warp…").is_some());
}

/// A double-click on the waveform pins a warp marker where the sound is, a double-click on a
/// marker takes it away, and each is one undo step.
#[test]
fn a_double_click_adds_a_warp_marker_and_a_double_click_on_it_removes_it() {
    let mut harness = opened_audio_editor();
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (4.0, 2.0)]);
    let (first, last) = (
        harness.get_by_label("Warp marker 1").rect().center().x,
        harness.get_by_label("Warp marker 2").rect().center().x,
    );
    // Halfway between them is beat 2, where the sound is second 1.
    let wave = harness.get_by_label("Audio editor").rect();
    let at = egui::pos2((first + last) / 2.0, wave.center().y + 20.0);
    double_click_at(&mut harness, at);
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (2.0, 1.0), (4.0, 2.0)]);
    // The new marker is the middle one; a double-click on its flag takes it away again (its line
    // is the waveform's unless "Drag markers by line" is on).
    let on_it = harness.get_by_label("Warp marker 2").rect().center();
    double_click_at(&mut harness, on_it);
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (4.0, 2.0)]);
    // A warped clip keeps two: a double-click on one of them does nothing.
    let on_last = harness.get_by_label("Warp marker 2").rect().center();
    double_click_at(&mut harness, on_last - egui::vec2(2.0, 0.0));
    assert_eq!(loop_markers(&harness).len(), 2);
}

/// Dragging a warp marker moves it, on the grid, and the sound it is pinned to goes with it.
#[test]
fn dragging_a_warp_marker_moves_the_sound_pinned_to_it() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    harness.state_mut().run(&Action::new("clip.addWarpMarker", json!({ "clip": id, "beat": 2.0 })));
    harness.run();
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (2.0, 1.0), (4.0, 2.0)]);
    let (first, last) = (
        harness.get_by_label("Warp marker 1").rect().center().x,
        harness.get_by_label("Warp marker 3").rect().center().x,
    );
    let per_beat = (last - first) / 4.0;
    let from = harness.get_by_label("Warp marker 2").rect().center();
    // Half a beat to the right: beat 2.5 on the grid, the same second of the file.
    drag_from_to(&mut harness, from, from + egui::vec2(per_beat / 2.0, 0.0));
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (2.5, 1.0), (4.0, 2.0)]);
    // Dragged past its neighbor it stops short of it.
    let from = harness.get_by_label("Warp marker 2").rect().center();
    drag_from_to(&mut harness, from, from + egui::vec2(per_beat * 3.0, 0.0));
    let markers = loop_markers(&harness);
    assert!(markers[1].0 < 4.0 && markers[1].0 > 3.9, "{markers:?}");
    assert_eq!(markers.len(), 3);
}

/// The Reset warp button asks whether to keep the warp markers or reset them; keeping changes
/// nothing, resetting puts back the two markers at the ends.
#[test]
fn the_reset_dialog_keeps_the_markers_or_resets_them() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    harness.state_mut().run(&Action::new("clip.addWarpMarker", json!({ "clip": id, "beat": 2.0 })));
    harness.run();
    assert!(harness.query_by_label("Keep warp markers").is_none(), "no dialog yet");
    harness.get_by_label("Reset warp…").click();
    harness.run();
    assert!(harness.query_by_label("Keep warp markers").is_some(), "the dialog asks");
    harness.get_by_label("Keep warp markers").click();
    harness.run();
    assert!(harness.query_by_label("Keep warp markers").is_none(), "and goes");
    assert_eq!(loop_markers(&harness).len(), 3, "the markers are as they were");
    harness.get_by_label("Reset warp…").click();
    harness.run();
    harness.get_by_label("Reset to clip tempo").click();
    harness.run();
    assert!(harness.query_by_label("Keep warp markers").is_none());
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (4.0, 2.0)]);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 3, "one undo step brings the markers back");
}

/// The audio editor's right-click menu is the kit's rows: an item with nothing to act on is grayed
/// and takes no click, one that has adds its command.
#[test]
fn the_audio_editors_menu_grays_what_has_nothing_to_act_on() {
    let mut harness = opened_audio_editor();
    harness.get_by_label("Audio editor").click_secondary();
    harness.run();
    // Two markers, which a warped clip keeps, and no time selection.
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Delete")).is_disabled(),
        "Delete is grayed"
    );
    assert!(egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Loop selection")).is_disabled());
    harness.get_by_label("Delete").click();
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 2, "a grayed item does nothing");
    // The menu is still open: a click on a grayed item does not close it.
    assert!(!egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Add warp marker here")).is_disabled());
    harness.get_by_label("Add warp marker here").click();
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 3, "a marker where the menu was opened");
}

/// The Clip / Devices switch's key works for an audio clip as for a MIDI clip: the editor gives
/// way to the track's devices and comes back.
#[test]
fn the_devices_switch_takes_an_audio_clip_to_its_devices_and_back() {
    let mut harness = opened_audio_editor();
    assert!(harness.query_by_label("Audio editor").is_some());
    // A window action (Ctrl+Shift+D), not a command: it runs on the next frame.
    harness.state_mut().queue_action("view.devices");
    harness.run();
    assert!(harness.query_by_label("Audio editor").is_none(), "the devices took the editor's place");
    // A window action (Ctrl+Shift+D), not a command: it runs on the next frame.
    harness.state_mut().queue_action("view.devices");
    harness.run();
    assert!(harness.query_by_label("Audio editor").is_some(), "and the editor is back");
}

/// With the devices stacked the audio editor still lies along the bottom, as the piano roll does:
/// closed, its splitter runs along the bottom, not up the window's side.
#[test]
fn with_the_devices_stacked_the_audio_editor_stays_along_the_bottom() {
    let mut harness = opened_audio_editor();
    let ctx = harness.ctx.clone();
    let settings =
        suhina_ui::settings::Settings { device_layout: suhina_ui::settings::DeviceLayout::Stack, ..Default::default() };
    harness.state_mut().set_settings(&ctx, settings);
    harness.run();
    let editor = harness.get_by_label("Audio editor").rect();
    assert!(editor.width() > editor.height(), "along the bottom: {editor:?}");
    harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    harness.run();
    let splitter = harness.get_by_label("Detail area splitter").rect();
    assert!(splitter.width() > splitter.height(), "a splitter along the bottom: {splitter:?}");
}

/// Presses and lets go once at `at`, a second after anything before it, so it is a click and not
/// part of a double-click.
/// A click at `at` long after any other, with only the frame of its release run after it: what
/// it does is done in that frame, with no wait.
fn click_in_one_frame(harness: &mut Harness<'static, App>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run();
    let ready = harness.ctx.input(|i| i.time) + 1.0;
    while harness.ctx.input(|i| i.time) < ready {
        harness.step();
    }
    harness.hover_at(at);
    harness.drag_at(at);
    harness.drop_at(at);
    harness.step();
}

fn click_once_at(harness: &mut Harness<'static, App>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run();
    let ready = harness.ctx.input(|i| i.time) + 1.0;
    while harness.ctx.input(|i| i.time) < ready {
        harness.step();
    }
    harness.hover_at(at);
    harness.drag_at(at);
    harness.drop_at(at);
    harness.step();
    harness.run();
}

#[allow(clippy::unwrap_used)]
fn loop_clips(harness: &Harness<'static, App>) -> usize {
    let project = harness.state().session().unwrap().project();
    project.arrangement.lanes.iter().find(|l| l.name == "Loop").unwrap().clips.len()
}

/// With the audio editor holding the keyboard, Delete removes the warp marker clicked and never
/// the clip behind the editor; with the two markers a warped clip keeps, it does nothing.
#[test]
fn delete_in_the_audio_editor_removes_the_marker_not_the_clip() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    harness.state_mut().run(&Action::new("clip.addWarpMarker", json!({ "clip": id, "beat": 2.0 })));
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 3);
    // On its flag in the marker lane (its line takes the pointer only with the setting on).
    let on_it = harness.get_by_label("Warp marker 2").rect().center();
    click_once_at(&mut harness, on_it);
    assert!(harness.state().audio_editor().focused(), "the click gave the editor the keyboard");
    assert_eq!(harness.state().audio_editor().picked(), [2.0], "the marker clicked is picked");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (4.0, 2.0)], "the picked marker is gone");
    assert_eq!(loop_clips(&harness), 1, "the clip is still there");
    // Two markers left: the end one picked on its flag, Delete does nothing, and still not to
    // the clip.
    let on_last = harness.get_by_label("Warp marker 2").rect().center();
    click_once_at(&mut harness, on_last);
    assert_eq!(harness.state().audio_editor().picked(), [4.0], "the end marker is picked");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 2);
    assert_eq!(loop_clips(&harness), 1, "the clip is still there");
}

/// With the audio editor pressed last, Ctrl+A selects the whole file and picks its warp markers.
#[test]
fn ctrl_a_in_the_audio_editor_selects_the_whole_file() {
    let mut harness = opened_audio_editor();
    harness.get_by_label("Audio editor").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    let editor = harness.state().audio_editor();
    let (start, end) = editor.span().expect("a time selection");
    let beats: Vec<f64> = loop_markers(&harness).iter().map(|m| m.0).collect();
    assert!(start <= beats[0] + 1e-9 && end >= beats[beats.len() - 1] - 1e-9, "{start}..{end} covers {beats:?}");
    assert_eq!(editor.picked(), beats.as_slice(), "every marker is picked");
}

#[test]
fn ctrl_click_picks_several_warp_markers_and_delete_removes_them_in_one_step() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    for beat in [1.0, 2.0, 3.0] {
        harness.state_mut().run(&Action::new("clip.addWarpMarker", json!({ "clip": id, "beat": beat })));
    }
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 5);
    let second = harness.get_by_label("Warp marker 2").rect().center();
    click_once_at(&mut harness, second);
    harness.get_by_label("Warp marker 4").click_modifiers(Modifiers::COMMAND);
    harness.run();
    assert_eq!(harness.state().audio_editor().picked(), [1.0, 3.0], "Ctrl adds the second");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(loop_markers(&harness), [(0.0, 0.0), (2.0, 1.0), (4.0, 2.0)], "both picked markers are gone");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert_eq!(loop_markers(&harness).len(), 5, "one undo brings both back");
}

/// A warp marker dragged past the editor's right edge still moves when the button is let go
/// there, and the editor shows no drag afterwards.
#[test]
fn a_marker_dragged_past_the_editors_edge_still_moves() {
    let mut harness = opened_audio_editor();
    let wave = harness.get_by_label("Audio editor").rect();
    // From its flag on the marker lane: its line takes the pointer only with the setting on.
    let flag = harness.get_by_label("Warp marker 2").rect().center();
    let from = egui::pos2(flag.x - 2.0, flag.y);
    drag_from_to(&mut harness, from, egui::pos2(wave.right() + 60.0, from.y));
    let markers = loop_markers(&harness);
    assert_eq!(markers.len(), 2);
    assert!(markers[1].0 > 4.0, "the end marker moved later: {markers:?}");
    assert_eq!(markers[1].1, 2.0, "with the same second of the file");
    assert!(!harness.state().audio_editor().dragging(), "no drag is left over");
}

/// An audio clip with a color of its own is drawn in the editor in that color, not its track's.
#[test]
#[allow(clippy::unwrap_used)]
fn the_audio_editor_takes_the_clips_own_color() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    let track = {
        let project = harness.state().session().unwrap().project();
        project.arrangement.lanes.iter().find(|l| l.name == "Loop").unwrap().track.unwrap()
    };
    let shown = |harness: &Harness<'static, App>| {
        let project = harness.state().session().unwrap().project();
        suhina_ui::detail::audio_editor::arrangement_clip(project, track, suhina_engine::model::ClipId(id))
            .unwrap()
            .color
    };
    let before = shown(&harness);
    harness.state_mut().run(&Action::new("clip.setColor", json!({ "track": track.0, "clip": id, "color": "#123456" })));
    harness.run();
    assert_eq!(shown(&harness), egui::Color32::from_rgb(0x12, 0x34, 0x56));
    harness.state_mut().run(&Action::new("clip.setColor", json!({ "track": track.0, "clip": id, "color": "none" })));
    harness.run();
    assert_eq!(shown(&harness), before, "back to the track's color");
}

/// The Transients button pins markers on the file's transients: one command, one undo step.
#[test]
fn the_transients_button_places_markers_in_one_step() {
    let mut harness = opened_audio_editor();
    let before = loop_markers(&harness);
    harness.get_by_label("Add warp markers at transients").click();
    harness.run();
    // The click waits for the note starts the editor finds in the background, then goes.
    suhina_ui::detail::audio_editor::await_transients(&harness.ctx);
    harness.run();
    let after = loop_markers(&harness);
    assert!(after.len() >= before.len(), "{after:?}");
    // Every marker it adds keeps its sound where it plays: beat and second on the clip's tempo.
    for (beat, seconds) in &after {
        assert!((beat - seconds * 2.0).abs() < 1e-6, "{beat} beats for {seconds} s");
    }
    if after.len() > before.len() {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        assert_eq!(loop_markers(&harness), before, "one undo step");
    }
}

/// The clip panel's Warp part shows the settings of the clip's warp mode, and its editor buttons
/// while the audio editor shows the clip; the editor's ruler has none of them.
#[test]
fn the_warp_part_shows_the_modes_settings_and_the_editors_buttons() {
    let mut harness = opened_audio_editor();
    let id = loop_clip_id(&harness);
    // The default mode, Smooth, has no settings; the editor's buttons are there.
    assert!(harness.query_by_label("Fit").is_some() && harness.query_by_label("Reset warp…").is_some());
    assert!(harness.query_by_label("Snap to grid: On").is_some(), "the editor's grid snaps");
    harness.state_mut().run(&Action::new("clip.setAudio", json!({ "clip": id, "mode": "texture" })));
    harness.run();
    assert!(harness.query_by_label("Grain: 60 ms").is_some() && harness.query_by_label("Scatter: 25 %").is_some());
    harness.state_mut().run(&Action::new("clip.setAudio", json!({ "clip": id, "mode": "rhythmic", "tail": "off" })));
    harness.run();
    assert!(harness.query_by_label("Grain: 60 ms").is_none(), "Rhythmic has its own settings");
    assert!(harness.query_by_label("Envelope: 100 %").is_some());
    // High quality has one setting: Formants. It takes a typed number like the other fields.
    harness.state_mut().run(&Action::new("clip.setAudio", json!({ "clip": id, "mode": "high-quality" })));
    harness.run();
    assert!(harness.query_by_label("Formants: 100 %").is_some());
    assert!(harness.query_by_label("Envelope: 100 %").is_none(), "High quality has only Formants");
    harness.get_by_label("Formants: 100 %").click();
    harness.run();
    harness.get_by_label("Formants: 100 %").type_text("50");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let formants = harness
        .state()
        .session()
        .unwrap()
        .project()
        .all_clips()
        .find(|clip| clip.id == suhina_engine::model::ClipId(id))
        .unwrap()
        .audio
        .warp
        .formants;
    assert_eq!(formants, 50.0);
    assert!(harness.query_by_label("Formants: 50 %").is_some());
    // Snap off from the panel: the editor's grid stops snapping.
    harness.get_by_label("Snap to grid: On").click();
    harness.run();
    assert!(!harness.state().audio_editor().grid().snap);
}

/// With the audio editor pressed last, Ctrl+1 and Ctrl+2 make its grid finer and coarser and
/// Ctrl+4 turns snapping off, leaving the Arrangement's grid alone.
#[test]
fn the_grid_keys_change_the_audio_editors_grid() {
    let mut harness = opened_audio_editor();
    let arrangement = harness.state().arrangement().grid;
    let wave = harness.get_by_label("Audio editor").rect();
    harness.get_by_label("Audio editor").click();
    harness.run();
    let _ = wave;
    let before = harness.state().audio_editor().grid();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
    harness.run();
    let finer = harness.state().audio_editor().grid();
    assert_ne!(finer, before, "Ctrl+1 made it finer");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num2);
    harness.run();
    assert_eq!(harness.state().audio_editor().grid(), before, "Ctrl+2 made it coarser again");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    harness.run();
    assert!(!harness.state().audio_editor().grid().snap, "Ctrl+4 turned snapping off");
    assert_eq!(harness.state().arrangement().grid, arrangement, "the Arrangement's grid is left alone");
}

/// The audio clip's panel is made narrower by its right edge: its parts fold into fewer columns,
/// every one still there, and the audio editor takes the room; a double-click makes it as wide
/// as it goes again (`docs/spec/clip-panel.md` › Layout).
#[test]
fn the_audio_clips_panel_narrows_and_folds_its_parts() {
    let mut harness = opened_audio_editor();
    let wide = harness.get_by_label("Audio editor").rect();
    let gain = harness.get_by_label("Envelope: Off").rect();
    let handle = harness.get_by_label("Clip panel width").rect().center();
    drag_from_to(&mut harness, handle, egui::pos2(handle.x - 300.0, handle.y));
    let narrow = harness.get_by_label("Audio editor").rect();
    assert!(narrow.left() < wide.left() - 150.0, "the editor took the room: {wide:?} -> {narrow:?}");
    assert!(narrow.left() > wide.left() - 320.0, "the panel stops at its narrowest: {narrow:?}");
    // Every part is still there, some under others.
    for label in ["Fit", "Reset warp…", "Snap to grid: On", "Envelope: Off"] {
        assert!(harness.query_by_label(label).is_some(), "{label}");
    }
    assert_ne!(harness.get_by_label("Envelope: Off").rect(), gain, "the parts moved as they folded");
    // A double-click makes it as wide as it goes.
    let handle = harness.get_by_label("Clip panel width").rect().center();
    harness.hover_at(handle);
    harness.step();
    double_click_at(&mut harness, handle);
    harness.run();
    assert_eq!(harness.get_by_label("Audio editor").rect().left(), wide.left());
}

#[test]
fn the_audio_ruler_tracks_the_drag_back_to_fit_through_release() {
    let mut h = opened_audio_editor();
    let fitted = h.state().audio_editor().beat_width();
    let editor = h.get_by_label("Audio editor").rect();
    let origin = egui::pos2(editor.center().x, editor.top() + 34.0);
    h.hover_at(origin);
    h.step();
    h.drag_at(origin);
    h.step();
    h.hover_at(origin - egui::vec2(0.0, 20.0));
    h.step();
    h.hover_at(origin);
    h.step();
    assert!((h.state().audio_editor().beat_width() - fitted).abs() < 1e-3);
    h.hover_at(origin + egui::vec2(0.0, 40.0));
    h.step();
    assert!(h.state().audio_editor().beat_width() > fitted * 1.5);
    h.drop_at(origin);
    h.run();
    assert!((h.state().audio_editor().beat_width() - fitted).abs() < 1e-3);
}

/// A double-click on the audio editor's ruler fits the file again; a click on the ruler seeks at
/// once, in the frame it is made, as on the Arrangement's ruler, with no wait for a second click
/// (`docs/spec/ui-audio-editor.md` › Zoom and scroll).
#[test]
fn a_click_on_the_audio_editors_ruler_seeks_at_once_and_a_double_click_fits() {
    let (project, _) = super::project_with_audio();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let monitor = renderer.monitor();
    let mut harness = opened_audio_editor_with_engine(&mut renderer);
    assert_eq!(monitor.start_beat(), 40.0);
    let fitted = harness.state().audio_editor().beat_width();
    let editor = harness.get_by_label("Audio editor").rect();
    // Zoomed in first, so the fit shows.
    harness.hover_at(editor.center());
    harness.run();
    harness.event(egui::Event::Zoom(2.0));
    harness.run();
    assert!(harness.state().audio_editor().beat_width() > fitted * 1.5, "zoomed in");
    // The ruler is under the editor's header bar.
    let on_ruler = egui::pos2(editor.center().x, editor.top() + 20.0 + 14.0);
    double_click_at(&mut harness, on_ruler);
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert!((harness.state().audio_editor().beat_width() - fitted).abs() < 1e-3, "fitted again");
    // The playback marker far away again, then one click: it is there after that frame alone.
    harness.state_mut().run(&Action::new("transport.setStart", json!({ "beats": 40.0 })));
    harness.run();
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert_eq!(monitor.start_beat(), 40.0);
    click_in_one_frame(&mut harness, on_ruler);
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert!(monitor.start_beat() < 40.0, "a click seeks at once: {}", monitor.start_beat());
}

/// A double-click on the waveform adds a warp marker; a click there moves the play start marker at
/// once, as a click in a clip's body in the Arrangement does (`docs/spec/ui-audio-editor.md`).
#[test]
fn a_double_click_on_the_waveform_adds_a_marker_and_a_click_moves_the_play_start_at_once() {
    let (project, _) = super::project_with_audio();
    let mut renderer =
        suhina_engine::Renderer::stopped(&project, &suhina_engine::AudioPool::new(), 48_000, suhina_session::devices())
            .unwrap();
    let monitor = renderer.monitor();
    let mut harness = opened_audio_editor_with_engine(&mut renderer);
    let (first, last) = (
        harness.get_by_label("Warp marker 1").rect().center().x,
        harness.get_by_label("Warp marker 2").rect().center().x,
    );
    let wave = harness.get_by_label("Audio editor").rect();
    let at = egui::pos2((first + last) / 2.0, wave.center().y + 20.0);
    double_click_at(&mut harness, at);
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert_eq!(loop_markers(&harness).len(), 3, "a marker was added");
    harness.state_mut().run(&Action::new("transport.setStart", json!({ "beats": 40.0 })));
    harness.run();
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert_eq!(monitor.start_beat(), 40.0);
    click_in_one_frame(&mut harness, egui::pos2((first + at.x) / 2.0, at.y));
    renderer.process(&mut [0.0f32; 2 * 64]);
    assert!(monitor.start_beat() < 40.0, "a click moves it at once: {}", monitor.start_beat());
}

/// The commands that place markers on note starts take those the editor found in the background
/// (`transients`), so the window never analyses the file itself: one made before they are found
/// waits and goes once they are; one that brings its own list goes as it is
/// (`docs/spec/ui-audio-editor.md` › Note starts found once).
#[test]
fn the_transient_commands_take_the_note_starts_found_in_the_background() {
    let mut harness = opened_audio_editor();
    let ctx = harness.ctx.clone();
    let id = loop_clip_id(&harness);
    let quantize =
        Action::new("clip.quantizeWarpMarkers", json!({ "track": 30, "clip": id, "grid": "1/16", "amount": 100.0 }));
    let markers = Action::new("clip.addWarpMarkersAtTransients", json!({ "track": 30, "clip": id }));
    // Sent now if they are found already, else held until they are.
    let mut sent = harness.state_mut().with_transients(&ctx, vec![quantize, markers]);
    suhina_ui::detail::audio_editor::await_transients(&ctx);
    sent.extend(harness.state_mut().with_transients(&ctx, Vec::new()));
    let ids: Vec<&str> = sent.iter().map(|a| a.id).collect();
    assert_eq!(ids, ["clip.quantizeWarpMarkers", "clip.addWarpMarkersAtTransients"], "each sent once, in order");
    for action in &sent {
        let seconds = action.params.get("transients").and_then(serde_json::Value::as_array);
        let seconds = seconds.unwrap_or_else(|| panic!("{} carries the note starts: {}", action.id, action.params));
        assert!(seconds.iter().all(|s| s.as_f64().is_some_and(|s| (0.0..=2.0).contains(&s))), "{seconds:?}");
    }
    // A list of its own is kept.
    let own = Action::new("clip.addWarpMarkersAtTransients", json!({ "track": 30, "clip": id, "transients": [0.5] }));
    assert_eq!(harness.state_mut().with_transients(&ctx, vec![own.clone()]), [own]);
}

/// The duplicate key of each keymap preset (Ctrl+D, Ctrl+B in Draw-first) duplicates the device
/// the user is working on: one clicked on its panel's background, and one whose panel had a
/// control pressed (a knob takes the press for itself, so no click reaches the panel). Each is
/// one undo step (#1355).
#[test]
fn the_duplicate_key_duplicates_a_device_picked_by_its_panel_or_a_control_on_it() {
    use suhina_ui::settings::keymap::{Keymap, Preset};
    let device_count =
        |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[0].devices.len()).unwrap_or(0);
    for (preset, key) in [(Preset::SelectFirst, Key::D), (Preset::DrawFirst, Key::B)] {
        let mut app = App::new();
        app.set_session(Session::new(project_with_a_device()), &[]);
        let mut keymap = Keymap::default();
        keymap.set_preset(preset);
        app.set_keymap(keymap);
        let mut harness = window(app);
        harness.get_by_label("Track Drums").click();
        harness.run();

        harness.get_by_label("Device Utility").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, key);
        harness.run();
        assert_eq!(device_count(&harness), 2, "{preset:?}: a click on the panel, then the duplicate key");
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        assert_eq!(device_count(&harness), 1, "{preset:?}: one undo step");

        // A header click gives the keys to the tracks; a press on one of the panel's controls
        // takes them back for the device.
        harness.get_by_label("Track Drums").click();
        harness.run();
        let panel = harness.get_by_label("Device Utility").rect();
        let control = [egui::accesskit::Role::Slider, egui::accesskit::Role::SpinButton]
            .into_iter()
            .flat_map(|role| harness.query_all_by_role(role).map(|n| n.rect()).collect::<Vec<_>>())
            .find(|rect| panel.contains_rect(*rect))
            .expect("a control on the Utility's panel");
        harness.hover_at(control.center());
        harness.run();
        harness.drag_at(control.center());
        harness.run();
        harness.drop_at(control.center());
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, key);
        harness.run();
        assert_eq!(device_count(&harness), 2, "{preset:?}: a press on a control, then the duplicate key");
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        assert_eq!(device_count(&harness), 1, "{preset:?}: one undo step");
    }
}

/// The kit's mixer opens beside the pads. Its controls, returns and macro row fit inside
/// the same device panel through every change of state.
#[test]
fn a_drum_kit_never_moves_the_detail_area() {
    use super::detail_height::{assert_stays, run, two_tracks, widget};
    use suhina_engine::model::MAX_RETURNS;
    use suhina_ui::detail::detail_view::DeviceAt;

    let (mut harness, resting) = two_tracks();
    let kit = DeviceAt::at(0);
    run(&mut harness, "device.addDrumKit", json!({ "track": 2 }));
    run(&mut harness, "device.add", json!({ "track": 2, "position": "0/0/0", "id": "fm-synth" }));
    let closed = assert_stays(&mut harness, resting, "a drum kit");
    widget(&harness, ("drum-mixer-toggle", 2_u32, &kit)).click();
    let open = assert_stays(&mut harness, resting, "its open mixer");
    assert_eq!(open.height(), closed.height());
    assert!(open.width() > closed.width(), "the mixer opens beside the pads");
    for _ in 0..MAX_RETURNS {
        run(&mut harness, "pad.addReturn", json!({ "track": 2, "device": 0 }));
    }
    assert_stays(&mut harness, resting, "all the kit's returns");
    let map = json!({ "track": 2, "device": 0, "macro": 1, "target": "0/0", "param": "volume" });
    run(&mut harness, "macro.map", map);
    let panel = assert_stays(&mut harness, resting, "a kit's macros");
    let knob = widget(&harness, ("group-macro", 2_u32, &kit, 0_usize)).rect();
    assert!(panel.contains_rect(knob), "the macro row fits");
    widget(&harness, ("drum-mixer-empty-toggle", 2_u32, &kit)).click();
    let panel = assert_stays(&mut harness, resting, "every pad in the mixer");
    for (control, index) in [("drum-pad", 15), ("mixer-pad", 0), ("return-remove", MAX_RETURNS - 1)] {
        let rect = widget(&harness, (control, 2_u32, &kit, index)).rect();
        assert!(panel.contains_rect(rect), "{control} {index}: {rect:?} is cut off by the panel {panel:?}");
    }
    run(&mut harness, "pad.beginSampleReplace", json!({ "track": 2, "device": 0, "pad": 1 }));
    let panel = assert_stays(&mut harness, resting, "a sample replacement on a kit");
    let accept = widget(&harness, ("replace-accept", 2_u32, &kit)).rect();
    assert!(panel.contains_rect(accept), "the sample replacement bar fits");
}

#[test]
fn a_drum_kit_shows_a_pad_grid_and_a_click_picks_its_chain() {
    let dir = std::env::temp_dir().join(format!("suhina-ui-kit-preset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::new(project_with_a_device());
    session.set_library_base(dir.clone());
    let track = session.project().tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    session.execute("device.addDrumKit", &serde_json::json!({ "track": track.0, "position": 0 })).unwrap();
    // The pad's sound names it in the grid, and its chain shows once the pad is picked.
    session
        .execute("device.rename", &serde_json::json!({ "track": track.0, "device": "0/1/0", "name": "Kick" }))
        .unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run_steps(8);
    assert!(harness.query_by_label("Device Drum Kit").is_some());
    assert!(harness.query_by_label("Pad 1 C-2").is_some());
    assert!(harness.query_by_label("Pad 16 D#-1").is_some());
    // The group's header answers a right-click with the device menu, its preset field included.
    let header = harness.get_by_label("Device Drum Kit").rect();
    let at = egui::pos2(header.center().x, header.top() + 12.0);
    harness.hover_at(at);
    harness.step();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::default(),
        });
        harness.step();
    }
    harness.run();
    assert!(harness.query_by_label("Preset name for Drum Kit").is_some());
    assert!(harness.query_by_label("Rename Drum Kit").is_some());
    assert!(harness.query_by_label("Save as preset…").is_some());
    assert!(harness.query_by_label("Add branch").is_none(), "a kit's pads are fixed");
    // Clicking the name's field leaves the menu open, so the name can be typed there.
    harness.get_by_label("Preset name for Drum Kit").click();
    harness.run();
    assert!(harness.query_by_label("Preset name for Drum Kit").is_some(), "the field's click keeps the menu");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness.get_by_label("Preset name for Drum Kit").type_text("Kit A");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(
        dir.join("Presets/drum-kit/Kit A.drum-kit.preset.suhina").exists(),
        "the kit preset saved into the library, but the status bar says {:?}",
        harness.state().status()
    );
    assert!(matches!(harness.state().status(), Status::Hint(text) if text.contains("saved into the library")));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(harness.query_by_label("Add a branch to Drum Kit").is_none(), "a kit has its 128 pads");
    // Pad 2 holds the Sampler renamed Kick; picking it shows that chain.
    harness.get_by_label("Pad 2 C#-2").click();
    harness.run();
    assert!(harness.query_by_label("Device Kick").is_some());
}

#[test]
fn a_drum_kit_scrolls_to_the_later_banks() {
    let mut session = Session::new(project_with_a_device());
    let track = session.project().tracks.iter().find(|t| t.name == "Drums").map(|t| t.id).unwrap();
    session.execute("device.addDrumKit", &serde_json::json!({ "track": track.0, "position": 0 })).unwrap();
    let mut app = App::new();
    app.set_session(session, &[]);
    let mut harness = window(app);
    harness.get_by_label("Track Drums").click();
    harness.run_steps(8);
    let pad = harness.get_by_label("Pad 1 C-2").rect();
    harness.hover_at(pad.center());
    harness.step();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -136.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run_steps(8);
    assert!(harness.query_by_label("Pad 17 E-1").is_some(), "the next bank shows");
    assert!(harness.query_by_label("Pad 1 C-2").is_none(), "the first bank scrolled away");
}

/// [`audio_window`] on a saved project with the loop's audio decoded, as reversing needs both:
/// the reversed copy is written next to the project.
#[allow(clippy::unwrap_used)]
fn saved_audio_window(name: &str) -> (Harness<'static, App>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("suhina-ui-reverse-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (project, waveforms) = super::project_with_audio();
    let mut session = Session::new(project);
    let mut pool = suhina_engine::AudioPool::new();
    let samples = (0..16_000).map(|i| i as f32 / 16_000.0).collect();
    let data = suhina_engine::AudioData { sample_rate: 8000, channels: 1, samples };
    pool.files.insert("loop.wav".into(), std::sync::Arc::new(data));
    session.set_audio(pool);
    session.save(&dir.join("song.suhina"), false).unwrap();
    let mut app = App::new();
    app.set_browser_open(false);
    app.set_session(session, &[]);
    app.set_waveforms(waveforms);
    let mut harness = window_with_step(app, 1.0 / 60.0);
    harness.get_by_label("Arrangement view").click();
    harness.run();
    (harness, dir)
}

/// The clip panel's Reverse switch turns the clip round and back.
#[test]
fn the_clip_panels_reverse_switch_turns_the_clip_round_and_back() {
    let (mut harness, dir) = saved_audio_window("panel");
    let at = harness.get_by_label("Clip Loop on Loop at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    harness.get_by_label("Reverse: Off").click();
    harness.run();
    assert!(dir.join("Reversed").join("loop reversed.wav").is_file());
    harness.get_by_label("Reverse: On").click();
    harness.run();
    assert!(harness.query_by_label("Reverse: Off").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// An audio clip's menu in the Arrangement reverses it.
#[test]
fn an_audio_clips_menu_reverses_it() {
    let (mut harness, dir) = saved_audio_window("menu");
    harness.get_by_label("Clip Loop on Loop at bar 1").click_secondary();
    harness.run();
    harness.get_by_label("Reverse audio").click();
    harness.run();
    assert!(dir.join("Reversed").join("loop reversed.wav").is_file());
    // The clip plays it: its panel's switch reads on.
    let at = harness.get_by_label("Clip Loop on Loop at bar 1").rect().center();
    double_click_at(&mut harness, at);
    harness.run();
    harness.get_by_label("Reverse: On");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renaming_through_the_device_menu_keeps_the_preset_name_separate() {
    use egui_kittest::kittest::NodeT;
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let mut h = window(app);
    h.get_by_label("Track Drums").click();
    h.run();
    h.get_by_label("Device Utility").click_secondary();
    h.run();
    assert!(h.get_by_label("Save as preset…").accesskit_node().is_disabled());
    h.get_by_label("Rename Utility").click();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    h.get_by_label("Rename Utility").type_text("Trim");
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert!(h.query_by_label("Device Trim").is_some());
}
