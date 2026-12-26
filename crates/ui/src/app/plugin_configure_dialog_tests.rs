// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use suhina_engine::model::{Device, DeviceKind};
use suhina_session::{PluginReport, PluginStatus};

use crate::detail::detail_view::{Detail, build_with_configured};
use crate::interaction::device_at::DeviceAt;

fn param(id: u32, name: &str) -> suhina_plugins::ParamInfo {
    suhina_plugins::ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    }
}

/// A running plug-in on the demo project's first track, with a Mix and a Drive parameter.
fn device(hidden: Vec<u32>) -> (TrackId, DeviceBox) {
    device_with_params(hidden, vec![param(1, "Mix"), param(2, "Drive")])
}

/// A running plug-in on the demo project's first track with the given listed parameters.
fn device_with_params(hidden: Vec<u32>, params: Vec<suhina_plugins::ParamInfo>) -> (TrackId, DeviceBox) {
    let mut project = crate::demo::demo_project();
    let mut verb = Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() });
    verb.hidden_params = hidden;
    let track = project.tracks[0].id;
    let channel = project.tracks[0].channel.expect("the demo track has a channel");
    let devices = &mut project.channels.iter_mut().find(|c| c.id == channel).expect("the track's channel").devices;
    devices.push(verb);
    let at = DeviceAt(vec![devices.len() - 1]);
    let report = PluginReport {
        status: PluginStatus::Running,
        plugin: Some(("Verb".into(), "Vendor".into(), "same")),
        instrument: false,
        latency: 0,
        editor_open: false,
        editor_embedded: None,
        blocks: 0,
        late_blocks: 0,
        longest_us: 0,
        no_time: 0,
        longest_process_us: 0,
        average_process_us: 0,
        state_refused: None,
        ara: false,
        can_edit_clips: false,
        params: Some(params.into()),
    };
    let Detail::Devices(chain) = build_with_configured(
        &project,
        Some(track),
        None,
        &mut |_, _| Some(report.clone()),
        crate::detail::device_widgets::Lists::default(),
        Some((track, at)),
    ) else {
        panic!()
    };
    let device = chain.devices.iter().find(|d| d.name == "Verb").expect("the plug-in").clone();
    (track, device)
}

#[test]
fn the_title_bar_drags_the_parameter_manager() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    let from = harness.get_by_label("Move the parameter manager").rect().center();
    let to = from + Vec2::new(60.0, 30.0);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let offset = harness
        .ctx
        .data(|d| d.get_temp::<Vec2>(detail_view::configure_offset_id(track, &device.at)))
        .expect("the dialog moved");
    assert!(offset.x > 0.0 && offset.y > 0.0, "{offset:?}");
}

#[test]
fn a_row_check_box_works_without_the_detail_panel() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(700.0, 500.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Show Mix on Verb").click();
    harness.run();
    let action = harness.state().iter().find(|a| a.id == "device.setPluginParamShown");
    assert_eq!(
        action.map(|a| a.params.clone()),
        Some(json!({ "track": track.0, "device": 0, "param": "1", "shown": false }))
    );
}

#[test]
fn a_short_dialog_drops_the_detail_panel() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 400.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    assert!(harness.query_by_label("Show Mix on Verb").is_some(), "the table still lists the parameters");
    assert!(
        harness.query_by_label("Shown in panel: Mix").is_none(),
        "the detail panel, whose lower controls would be cut off, is dropped"
    );
}

#[test]
fn a_parameter_is_hidden_from_its_check_box() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Show Mix on Verb").click();
    harness.run();
    let actions = harness.state();
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].id, "device.setPluginParamShown");
    assert_eq!(actions[0].params, json!({ "track": track.0, "device": 0, "param": "1", "shown": false }));
}

#[test]
fn a_hidden_parameter_can_be_shown_and_all_of_them_again() {
    let (track, device) = device(vec![1]);
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Show Mix on Verb").click();
    harness.run();
    assert_eq!(harness.state()[0].params, json!({ "track": track.0, "device": 0, "param": "1", "shown": true }));
    harness.get_by_label("Show every parameter again").click();
    harness.run();
    let show_all = harness.state().iter().find(|a| a.id == "device.showAllPluginParams");
    assert_eq!(show_all.map(|a| a.params.clone()), Some(json!({ "track": track.0, "device": 0 })));
}

#[test]
fn the_header_check_box_hides_every_filtered_parameter() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Hide every filtered parameter").click();
    harness.run();
    let action = harness.state().iter().find(|a| a.id == "device.setPluginParamsShown");
    assert_eq!(
        action.map(|a| a.params.clone()),
        Some(json!({ "track": track.0, "device": 0, "params": ["1", "2"], "shown": false }))
    );
}

/// The heading check box handles a plug-in with more than 4096 listed parameters: hiding all
/// sends every shown id in one command, and showing again after one was hidden sends only the
/// hidden id, not the whole catalogue (#1829).
#[test]
fn the_header_check_box_handles_more_than_4096_parameters() {
    let parameters = || (1..=4417).map(|id| param(id, &format!("Parameter {id}"))).collect::<Vec<_>>();
    for (hidden, label, shown, expected) in [
        (Vec::new(), "Hide every filtered parameter", false, 4417usize),
        (vec![1], "Show every filtered parameter", true, 1),
    ] {
        let (track, device) = device_with_params(hidden, parameters());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
        let action = harness.state().iter().find(|a| a.id == "device.setPluginParamsShown");
        let params = &action.expect("the bulk command").params;
        assert_eq!(params["shown"], json!(shown));
        let listed = params["params"].as_array().expect("the ids");
        assert_eq!(listed.len(), expected, "{label}: {listed:?}");
        assert_eq!(listed.first(), Some(&json!("1")));
        if expected > 1 {
            assert_eq!(listed.last(), Some(&json!("4417")));
        }
    }
}

#[test]
fn bulk_selection_honors_the_filter() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Search parameters").click();
    harness.get_by_label("Search parameters").type_text("Mix");
    harness.run();
    assert!(harness.query_by_label("Show Drive on Verb").is_none(), "only Mix is filtered in");
    harness.get_by_label("Hide every filtered parameter").click();
    harness.run();
    let action = harness.state().iter().find(|a| a.id == "device.setPluginParamsShown");
    assert_eq!(
        action.map(|a| a.params.clone()),
        Some(json!({ "track": track.0, "device": 0, "params": ["1"], "shown": false }))
    );
}

#[test]
fn a_control_word_draws_a_parameter_as_a_knob() {
    let (track, device) = device(Vec::new());
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1100.0, 760.0))
        .build_ui_state(|ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions), Vec::new());
    harness.run();
    harness.get_by_label("Draw Mix as a knob").click();
    harness.run();
    let action = harness.state().iter().find(|a| a.id == "device.setPluginParamControl");
    assert_eq!(
        action.map(|a| a.params.clone()),
        Some(json!({ "track": track.0, "device": 0, "param": "1", "control": "knob" }))
    );
}

#[test]
fn a_parameters_value_prefers_the_plugins_text() {
    let (_, device) = device(Vec::new());
    let plugin = device.plugin.as_ref().expect("the plug-in");
    let mut parameter = plugin.parameters[0].clone();
    parameter.value = 0.5;
    assert_eq!(value_text(&parameter), "0.50", "no text: the number");
    parameter.text = "-3.2 dB".into();
    assert_eq!(value_text(&parameter), "-3.2 dB", "the plug-in's text for the value");
}
