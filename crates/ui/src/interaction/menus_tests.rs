// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A track's menu is as wide as its widest row, a long MIDI input's here, and every row
/// reaches its right edge: none stops short at a width of its own.
#[test]
fn every_row_of_a_track_menu_reaches_its_edge() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let input =
        MidiInput { port: MidiPort::Named("A very long name for a MIDI keyboard port".into()), ..MidiInput::default() };
    let ports = vec!["A very long name for a MIDI keyboard port".to_string()];
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 700.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            let menu = TrackMenu {
                track: TrackId(1),
                name: "Keys",
                color: Rgb(200, 100, 50),
                is_group: false,
                folder: false,
                sends: None,
                selection: &[],
                into: &[],
                out: None,
                midi: Some((&input, &ports)),
                midi_out: None,
                audio: None,
                tracks_copied: false,
                key_readers: &[],
                frozen: Some(false),
                freeze_with: &[],
            };
            ui.button("Keys").context_menu(|ui| track_menu(ui, &menu, actions));
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Keys").click_secondary();
    harness.run();
    harness.run();
    let long = harness.get_by_label_contains("MIDI input: A very long name").rect();
    let delete = harness.get_by_label("Delete track").rect();
    assert!(long.width() > 220.0, "wider than the old cap: {}", long.width());
    assert!((delete.right() - long.right()).abs() < 0.5, "{delete:?} reaches {long:?}");
}

/// A track's right-click menu adds a Faust device to that track, even when it is not the
/// selected one.
#[test]
fn a_track_menu_adds_a_faust_device_to_its_track() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(500.0, 700.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            let menu = TrackMenu {
                track: TrackId(3),
                name: "Bells",
                color: Rgb(200, 100, 50),
                is_group: false,
                folder: false,
                sends: None,
                selection: &[],
                into: &[],
                out: None,
                midi: None,
                midi_out: None,
                audio: None,
                tracks_copied: false,
                key_readers: &[],
                frozen: Some(false),
                freeze_with: &[],
            };
            ui.button("Bells").context_menu(|ui| track_menu(ui, &menu, actions));
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Bells").click_secondary();
    harness.run();
    harness.run();
    harness.get_by_label("Add Faust device…").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!((action.id, action.params.clone()), ("ui.addFaust", json!({ "track": 3 })));
}

/// A clip's menu adds a Faust device to the track the clip is on.
#[test]
fn a_clip_menu_adds_a_faust_device_to_its_track() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(500.0, 700.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            ui.button("Clip").context_menu(|ui| {
                clip_menu(
                    ui,
                    TrackId(4),
                    &[(TrackId(4), ClipId(9))],
                    false,
                    true,
                    ClipLinks { linked: false, linkable: false },
                    "Clip",
                    actions,
                );
            });
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.run();
    harness.get_by_label("Add Faust device…").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!((action.id, action.params.clone()), ("ui.addFaust", json!({ "track": 4 })));
}

/// The strip's dropdown and the track's menu both offer the same list, pairs included: with
/// no device open, the first eight channels, mono and one pair each, are there to set a
/// project with before the interface arrives.
#[test]
fn audio_input_picks_offer_monos_and_pairs() {
    let picks = audio_input_picks(&AudioInput::default(), 0);
    let labels: Vec<&str> = picks.iter().map(|(l, _)| l.as_str()).collect();
    assert!(labels.contains(&"In 1"), "{labels:?}");
    assert!(labels.contains(&"In 8"), "{labels:?}");
    assert!(labels.contains(&"In 1/2"), "{labels:?}");
    assert!(labels.contains(&"In 3/4"), "{labels:?}");
    let ticked = audio_is(&AudioInput::default(), &picks[0].1);
    assert!(ticked, "no device yet, so no input ticked");
    let monitors = audio_monitor_picks();
    assert_eq!(monitors.len(), 3);
}

/// An audio clip's menu for its ARA plug-in (ADR 0033 › Amendment: several ARA plug-ins on a
/// track): **ARA ›** lists every plug-in that edits clips, the clip's own checked, and a pick opens
/// the clip in it; an edited clip has **Open in** and **Stop editing with** its own.
fn ara_harness(edited: Option<&'static str>) -> egui_kittest::Harness<'static, Vec<Action>> {
    let edited = edited.map(|name| {
        let spec = match name {
            "Melodyne" => "vst3:mel#1",
            "Tune" => "vst3:tune#2",
            _ => "",
        };
        (name, (!spec.is_empty()).then_some(spec))
    });
    egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480.0, 320.0)).build_ui_state(
        move |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            let plugins =
                [("Melodyne".to_string(), "vst3:mel#1".to_string()), ("Tune".to_string(), "vst3:tune#2".to_string())];
            let used = if edited.is_some() {
                vec![(TrackId(2), "vst3:tune#2".to_owned()), (TrackId(2), "vst3:mel#1".to_owned())]
            } else {
                vec![]
            };
            ui.button("Clip").context_menu(|ui| ara_menu(ui, TrackId(2), ClipId(7), &plugins, &used, edited, actions));
        },
        Vec::new(),
    )
}

#[test]
fn an_audio_clip_picks_its_ara_plug_in_from_a_submenu() {
    use egui_kittest::kittest::Queryable;
    // Not edited yet: only the submenu, which lists both and opens the clip in the one picked.
    let mut harness = ara_harness(None);
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    assert!(
        harness.query_by_label_contains("Open in").is_none() && harness.query_by_label_contains("Edit with").is_none()
    );
    harness.get_by_label("ARA").hover();
    harness.run();
    harness.run();
    harness.get_by_label("Melodyne");
    harness.get_by_label("Tune").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!(
        (action.id, action.params.clone()),
        ("view.araEditor", json!({ "track": 2, "clip": 7, "plugin": "vst3:tune#2" }))
    );
}

#[test]
fn an_edited_clip_opens_in_its_ara_plug_in_and_can_stop() {
    use egui_kittest::kittest::Queryable;
    let mut harness = ara_harness(Some("Tune"));
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.get_by_label_contains("Open in Tune").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!((action.id, action.params.clone()), ("view.araEditor", json!({ "track": 2, "clip": 7 })));
    drop(harness);
    let mut harness = ara_harness(Some("Tune"));
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.get_by_label_contains("Stop editing with Tune").click();
    harness.run();
    let action = &harness.state()[0];
    assert_eq!((action.id, action.params.clone()), ("clip.setAra", json!({ "clips": [{ "clip": 7 }], "on": false })));
}

#[test]
fn scene_fields_become_commands() {
    let action = |field, text| scene_field_action(field, 2, text).map(|a| (a.id, a.params));
    assert_eq!(action("name", " Drop "), Some(("scene.rename", json!({ "scene": 2, "name": "Drop" }))));
    assert_eq!(action("tempo", "128"), Some(("scene.setTempo", json!({ "scene": 2, "bpm": 128.0 }))));
    assert_eq!(action("tempo", ""), Some(("scene.setTempo", json!({ "scene": 2 }))));
    assert_eq!(
        action("signature", "7/8"),
        Some(("scene.setTimeSignature", json!({ "scene": 2, "numerator": 7, "denominator": 8 })))
    );
    assert_eq!(action("signature", " "), Some(("scene.setTimeSignature", json!({ "scene": 2 }))));
    // Not a number: sent as text, so the command's error says what is wrong.
    assert_eq!(action("tempo", "fast"), Some(("scene.setTempo", json!({ "scene": 2, "bpm": "fast" }))));
    assert_eq!(action("color", "red"), None);
}

/// A time signature from a menu: the start signature at bar 1, a change at a later bar
/// (#1259, #1264); typed text that is not a signature goes to the command as it is.
#[test]
fn a_time_signature_becomes_the_command_for_its_bar() {
    let four = TimeSignature { numerator: 4, denominator: 4 };
    let typed =
        |bar, text| typed_time_signature_action(bar, four, SameSignature::Nothing, text).map(|a| (a.id, a.params));
    assert_eq!(typed(1, " 6/8 "), Some(("transport.setTimeSignature", json!({ "numerator": 6, "denominator": 8 }))));
    assert_eq!(
        typed(5, "15 / 16"),
        Some(("timeSignature.add", json!({ "bar": 5, "numerator": 15, "denominator": 16 })))
    );
    assert_eq!(
        typed(1, "waltz"),
        Some(("transport.setTimeSignature", json!({ "numerator": "waltz", "denominator": "" })))
    );
    assert_eq!(typed(3, "  "), None);
    let picked = time_signature_action(0, json!(3), json!(4));
    assert_eq!((picked.id, picked.params), ("transport.setTimeSignature", json!({ "numerator": 3, "denominator": 4 })));
}

/// The signature already in effect: nothing where it is set, a change of its own at a bar
/// that only inherits it, and the tempo map again while a launched scene's drives the clock.
#[test]
fn the_signature_in_effect_does_what_its_place_needs() {
    let four = TimeSignature { numerator: 4, denominator: 4 };
    let choose = |bar, same| signature_choice(bar, four, same, json!(4), json!(4)).map(|a| (a.id, a.params));
    assert_eq!(choose(1, SameSignature::Nothing), None);
    assert_eq!(
        choose(9, SameSignature::Set),
        Some(("timeSignature.add", json!({ "bar": 9, "numerator": 4, "denominator": 4 })))
    );
    assert_eq!(choose(1, SameSignature::FollowMap), Some(("transport.followTempoMap", json!({}))));
    assert_eq!(
        typed_time_signature_action(9, four, SameSignature::Set, "4/4").map(|a| a.id),
        Some("timeSignature.add")
    );
    // Another signature is set whatever `same` says.
    assert_eq!(
        signature_choice(1, four, SameSignature::FollowMap, json!(3), json!(4)).map(|a| a.id),
        Some("transport.setTimeSignature")
    );
}

/// MIDI To names each track as its header shows it: a numbered name with its number.
#[test]
fn midi_destinations_are_named_as_their_headers_show_them() {
    let mut project = suhina_engine::model::Project::default();
    let track = |id: u32, name: &str| suhina_engine::model::Track {
        folder: false,
        crossfade_assign: Default::default(),
        id: TrackId(id),
        name: name.into(),
        color: None,
        content: suhina_engine::model::ContentKinds { notes: true, audio: false },
        channel: None,
        parent: None,
        midi_input: Default::default(),
        midi_output: Default::default(),
        audio_input: Default::default(),
        frozen: false,
        bus: false,
        among_tracks: false,
        extensions: Default::default(),
    };
    project.tracks = vec![track(1, "Lead"), track(2, "# MIDI")];
    let targets = midi_targets(&project, TrackId(1));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].1, project.shown_track_name(TrackId(2)));
    assert_ne!(targets[0].1, "# MIDI");
}

/// Freeze on a selected track takes the other selected ones that can be frozen and are not.
#[test]
fn freeze_takes_the_selected_tracks_in_the_same_state() {
    let frozen = |track: TrackId| match track.0 {
        1 | 2 => Some(false),
        3 | 4 => Some(true),
        _ => None,
    };
    let selection: Vec<TrackId> = (1..=5).map(TrackId).collect();
    assert_eq!(freeze_with(TrackId(1), &selection, frozen), [TrackId(2)]);
    assert_eq!(freeze_with(TrackId(4), &selection, frozen), [TrackId(3)]);
    assert!(freeze_with(TrackId(5), &selection, frozen).is_empty(), "a group");
    assert!(freeze_with(TrackId(1), &[TrackId(2)], frozen).is_empty(), "not selected itself");
}

#[test]
fn an_edited_clip_can_render_into_another_editor() {
    use egui_kittest::kittest::Queryable;
    let mut harness = ara_harness(Some("Tune"));
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.get_by_label("Render Tune into").hover();
    harness.run();
    harness.run();
    harness.get_by_label("Melodyne").click();
    harness.run();
    assert_eq!(harness.state()[0].params, json!({"track":2,"clip":7,"plugin":"vst3:mel#1","render":true}));
}

#[test]
fn ara_menu_marks_all_editors_on_the_track() {
    use egui_kittest::kittest::Queryable;
    let mut harness = ara_harness(Some("Tune"));
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.get_by_label("ARA").hover();
    harness.run();
    harness.run();
    harness.get_by_label_contains("Tune  ·  In use");
    harness.get_by_label_contains("Melodyne  ·  In use").click();
    harness.run();
    assert_eq!(harness.state()[0].params["plugin"], "vst3:mel#1");
}

/// Two editors with the same display name stay distinct in the ARA menu: the clip's own is
/// chosen by its spec, and a different spec with the same name is not chosen.
#[test]
fn ara_menu_chooses_by_spec_and_separates_same_names() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let plugins = [
        ("Echo (VST3 · A)".to_string(), "vst3:echo#a".to_string()),
        ("Echo (VST3 · B)".to_string(), "vst3:echo#b".to_string()),
    ];
    let edited = Some(("Echo", Some("vst3:echo#b")));
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(480.0, 320.0)).build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                crate::kit::theme::install(ui.ctx());
                ui.button("Clip")
                    .context_menu(|ui| ara_menu(ui, TrackId(2), ClipId(7), &plugins, &[], edited, actions));
            },
            Vec::new(),
        );
    harness.run();
    harness.get_by_label("Clip").click_secondary();
    harness.run();
    harness.get_by_label("ARA").hover();
    harness.run();
    harness.run();
    assert_eq!(
        harness.get_by_label("Echo (VST3 · A)").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    assert_eq!(
        harness.get_by_label("Echo (VST3 · B)").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    harness.get_by_label("Echo (VST3 · A)").click();
    harness.run();
    assert_eq!(harness.state()[0].params["plugin"], "vst3:echo#a");
}

/// Every command of a track's and of a device's menu has an icon at its start.
#[test]
fn every_command_of_a_track_and_a_device_menu_has_an_icon() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 900.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            let menu = TrackMenu {
                track: TrackId(1),
                name: "Keys",
                color: Rgb(200, 100, 50),
                is_group: false,
                folder: false,
                among_tracks: false,
                sends: None,
                selection: &[],
                into: &[],
                out: None,
                midi: None,
                midi_out: None,
                audio: None,
                tracks_copied: false,
                key_readers: &[],
                frozen: Some(false),
                freeze_with: &[],
            };
            ui.button("Keys").context_menu(|ui| track_menu(ui, &menu, actions));
            let at = crate::detail::detail_view::DeviceAt(vec![0]);
            ui.button("Utility").context_menu(|ui| {
                device_menu(ui, TrackId(1), &at, None, true, false, "Utility", None, actions);
            });
        },
        Vec::new(),
    );
    harness.run();
    let track = ["Group", "Route to new bus", "Insert bus", "Cut", "Copy", "Paste", "Duplicate", "Delete track"];
    let device = ["Group", "Duplicate device", "Remove device"];
    for (button, commands) in [("Keys", track.as_slice()), ("Utility", device.as_slice())] {
        harness.get_by_label(button).click_secondary();
        harness.run();
        harness.run();
        for command in commands {
            let row = harness.get_by_label(command).rect();
            let icon = harness.output().shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect)
                    if rect.brush.is_some() && row.contains_rect(rect.rect) && rect.rect.right() < row.left() + 24.0)
            });
            assert!(icon, "{command} has an icon");
        }
        harness.key_press(egui::Key::Escape);
        harness.run();
        harness.run();
    }
}
