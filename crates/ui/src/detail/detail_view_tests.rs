// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#[test]
fn a_loop_shorter_than_a_quarter_beat_gives_bounds_that_do_not_cross() {
    use super::{ClipEdit, loop_bounds};
    // A loop ending at beat 0.1 (from `clip.setLoop` or an import): the start's bounds were
    // 0 to -0.15, and the first drag panicked in `f64::clamp`.
    let (min, max) = loop_bounds(ClipEdit::LoopStart, 0.0, 0.1);
    assert!(min <= max, "{min} > {max}");
    assert_eq!(0.3f64.clamp(min, max), 0.0);
    let (min, max) = loop_bounds(ClipEdit::LoopEnd, 119_999.9, 120_000.0);
    assert!(min <= max, "{min} > {max}");
    assert!(max <= 120_000.0 && min <= 120_000.0, "never past the longest loop: {min} to {max}");
    // A loop ending past the limit (an import) gives a start no further than it either.
    assert_eq!(loop_bounds(ClipEdit::LoopStart, 0.0, 130_000.0), (0.0, 120_000.0));
    assert_eq!(loop_bounds(ClipEdit::LoopStart, 0.0, 4.0), (0.0, 3.75));
    assert_eq!(loop_bounds(ClipEdit::LoopEnd, 1.0, 4.0), (1.25, 120_000.0));
}

#[test]
fn sample_name_is_in_header_once() {
    let mut device =
        suhina_engine::model::Device::new("Sampler", suhina_engine::model::DeviceKind::Builtin("sampler".into()));
    assert_eq!(super::device_display_name(&device), "Sampler");
    device.set_sample_file("samples/Piano.wav");
    assert_eq!(super::device_display_name(&device), "Sampler \u{b7} Piano.wav");
    device.name = "Piano".into();
    assert_eq!(super::device_display_name(&device), "Piano");
}

use super::*;

#[test]
fn top_label_places_value_below_control_and_reserves_height() {
    let mut parameter = GraphParameter {
        text: String::new(),
        default: 1.0,
        control: suhina_device_sdk::ParameterControl::Knob,
        unit: String::new(),
        id: "gain".into(),
        name: "Gain".into(),
        min: 0.0,
        max: 2.0,
        value: 1.0,
        ui: suhina_device_sdk::ParameterUi::default(),
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    };
    parameter.ui.label_position = suhina_device_sdk::LabelPosition::Top;
    let with_value = parameter_height(&parameter);
    parameter.ui.show_value = false;
    assert!(with_value > parameter_height(&parameter));
}
use crate::demo::demo_project;
use suhina_engine::model::{Device, DeviceParam};

#[test]
fn a_selected_clip_shows_its_properties() {
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    assert_eq!(project.arrangement.lanes[0].track, Some(TrackId(1)));
    let detail = build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)));
    let Detail::Clip(info, chain) = detail else { panic!("expected the clip") };
    assert_eq!(chain.track, TrackId(1));
    assert_eq!((info.name.as_str(), info.start.as_str(), info.length.as_str()), ("Beat B", "17.1", "12.0"));
    assert!(info.looping && !info.audio && !info.scene);
    assert_eq!(info.notes, 4);
}

/// The clip column's loop, warp and mode rows ask for the clip's commands (#699).
#[test]
fn the_clip_column_edits_the_clip() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let Detail::Clip(mut info, chain) =
        build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)))
    else {
        panic!("expected the clip")
    };
    assert_eq!(info.at, Some(ClipRef::Arrangement(TrackId(1), beat_b)));
    // Shown as an audio clip, to reach the warp rows.
    info.audio = true;
    info.gain_db = Some(0.0);
    let detail = Detail::Clip(info, chain);
    // The mode is a drop-down: its menu's choice sets it.
    for (label, choice, command, key, value) in [
        ("Loop: On", None, "clip.setLoop", "loop", json!(false)),
        ("Warp: Off", None, "clip.setAudio", "warp", json!(true)),
        ("Mode: Smooth", Some("High quality"), "clip.setAudio", "mode", json!("high-quality")),
    ] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
        harness.get_by_label(label).click();
        harness.run();
        if let Some(choice) = choice {
            harness.get_by_label(choice).click();
            harness.run();
        }
        let actions = harness.state();
        assert_eq!(actions.len(), 1, "{label}");
        assert_eq!(actions[0].id, command);
        assert_eq!(actions[0].params["clip"], json!(beat_b.0));
        assert_eq!(actions[0].params[key], value, "{label}");
    }
    // A slot's clip is named by its track and its scene, from 1.
    assert_eq!(
        on_clip(ClipRef::Slot(TrackId(2), 1), json!({ "loop": true })),
        json!({ "track": 2, "scene": 1, "loop": true })
    );
}

/// Several arrangement clips selected: Loop turns every one of them as it turns the one shown, one
/// `clip.setLoop` each, all with one gesture so they are one undo step.
#[test]
fn the_loop_switch_turns_every_selected_clip() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let Detail::Clip(mut info, chain) =
        build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)))
    else {
        panic!("expected the clip")
    };
    info.audio = true;
    info.gain_db = Some(0.0);
    info.others = vec![41, 42];
    let detail = Detail::Clip(info, chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            show_row(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.get_by_label("Loop: On").click();
    harness.run();
    let actions = harness.state();
    let clips: Vec<serde_json::Value> =
        actions.iter().filter(|a| a.id == "clip.setLoop").map(|a| a.params["clip"].clone()).collect();
    assert_eq!(clips, [json!(41), json!(42), json!(beat_b.0)]);
    assert!(actions.iter().all(|a| a.params["loop"] == json!(false)), "all of them off: {actions:?}");
    let gesture = &actions[0].params["gesture"];
    assert!(
        gesture.is_string() && actions.iter().all(|a| &a.params["gesture"] == gesture),
        "one undo step: {actions:?}"
    );
}

/// An audio clip's column shows its start marker, and its end marker when it does not loop; a
/// slot's clip edits its gain too (#699).
#[test]
fn an_audio_clips_column_shows_its_markers_and_gain() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let Detail::Clip(mut info, chain) =
        build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)))
    else {
        panic!("expected the clip")
    };
    info.audio = true;
    info.gain_db = Some(0.0);
    info.markers = (1.0, 5.0);
    info.looping = false;
    info.loop_range = None;
    info.at = Some(ClipRef::Slot(TrackId(1), 0));
    let detail = Detail::Clip(info, chain);
    let harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 500.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            show_row(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    // Bars, beats and sixteenths, counted from 1.
    harness.get_by_label("Start marker: 1.2.1");
    harness.get_by_label("End marker: 2.2.1");
    // The slot's gain is a control to drag, not only a value shown.
    let gain = harness.get_by_label("Gain: 0.0 dB");
    assert_eq!(gain.accesskit_node().role(), egui::accesskit::Role::Slider);
}

fn lfo_project(mapped: bool) -> (Project, suhina_engine::model::DeviceId, suhina_engine::model::DeviceId) {
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("sync", 1.0)],
        ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
    });
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    if mapped {
        project.modulations.push(suhina_engine::model::ModulationMapping {
            source,
            target,
            slot: 1,
            param: "gain".into(),
            min: 0.2,
            max: 0.8,
            bipolar: true,
        });
    }
    (project, source, target)
}

/// The status bar's picture of the devices leaves the rows the panels on show watch alone: an EQ's
/// analyser and an LFO's scope keep what they have heard when an edit draws the picture again.
#[test]
fn the_picture_of_the_devices_takes_no_analyser_or_scope_row() {
    use std::sync::Arc;
    use suhina_engine::{MeterMonitor, model::DeviceId};
    let (mut project, _, _) = lfo_project(true);
    project.channels[0].devices.push(Device::new("EQ", DeviceKind::Builtin("eq".into())));
    project.assign_ids().unwrap();
    let monitor = Arc::new(MeterMonitor::default());
    let eq = suhina_engine::spectrum::device_key(&[2]);
    let row = eq % suhina_engine::spectrum::ROWS;
    let analyser = monitor.spectrum().watch(row, TrackId(1), eq);
    // Every scope row is taken, so one more LFO would have to take another's.
    let watch_scopes = |monitor: &MeterMonitor| -> Vec<(usize, u32)> {
        (0..suhina_engine::scope::ROWS).map(|n| monitor.scope().watch(TrackId(1), DeviceId(n as u32 + 1), n)).collect()
    };
    let scopes = watch_scopes(&monitor);
    let given = Arc::clone(&monitor);
    let mut harness = egui_kittest::Harness::builder().allow_missing_glyphs().build_ui_state(
        move |ui, drawn: &mut Option<usize>| {
            let _frame = crate::kit::native_css::frame(ui);
            let _window = crate::kit::element::WINDOW.enter();
            let ids = ["eq-spectrum", "lfo-scope-monitor"].map(Id::unique);
            for id in ids {
                ui.data_mut(|d| {
                    d.insert_temp(id, Arc::clone(&given));
                });
            }
            let picture = chain_picture(
                ui,
                &project,
                TrackId(1),
                &mut |_, _| None,
                crate::detail::device_widgets::Lists::default(),
            );
            *drawn = picture.map(|picture| picture.panels.len());
            for id in ids {
                assert!(ui.data(|d| d.get_temp::<Arc<MeterMonitor>>(id)).is_some(), "the panels on show get it back");
            }
        },
        None,
    );
    harness.run_steps(2);
    assert_eq!(*harness.state(), Some(3), "the picture shows the LFO, the Utility and the EQ");
    assert_eq!(monitor.spectrum().watch(row, TrackId(1), eq), analyser, "the EQ's row kept its owner");
    assert_eq!(watch_scopes(&monitor), scopes, "every LFO kept its row");
}

/// The picture has a running plug-in's parameters in it, and its panel is as wide as the one on show.
#[test]
fn the_picture_of_the_devices_has_a_plug_ins_parameters() {
    let (mut project, _, _) = lfo_project(false);
    let plugin = suhina_engine::model::DeviceKind::Vst3 { id: "ABC".into() };
    project.channels[0].devices = vec![Device::new("Verb", plugin)];
    project.assign_ids().unwrap();
    let words = |running: bool| {
        let project = project.clone();
        let mut harness = egui_kittest::Harness::builder().allow_missing_glyphs().build_ui_state(
            move |ui, drawn: &mut Vec<String>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let report = || listing(if running { PluginStatus::Running } else { PluginStatus::Missing });
                let nam = crate::detail::device_widgets::Lists::default();
                let picture = chain_picture(ui, &project, TrackId(1), &mut |_, _| Some(report()), nam).unwrap();
                assert_eq!(picture.panels.len(), 1);
                let text = |shape: &egui::Shape| match shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                };
                *drawn = picture.shapes.iter().filter_map(|entry| text(&entry.shape)).collect();
            },
            Vec::new(),
        );
        harness.run_steps(2);
        harness.state().clone()
    };
    let has = |words: &[String], word: &str| words.iter().any(|w| w == word);
    let running = words(true);
    assert!(has(&running, "Mix") && has(&running, "Open editor"), "{running:?}");
    assert!(!has(&words(false), "Mix"), "one that is missing has none");
}

/// A screen reader passes over the picture's controls, in the frame it is drawn too.
#[test]
fn the_picture_of_the_devices_has_nothing_to_press() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let (mut project, _, _) = lfo_project(false);
    project.channels[0].devices = vec![Device::new("Verb", DeviceKind::Builtin("utility".into()))];
    project.assign_ids().unwrap();
    let mut harness = egui_kittest::Harness::builder().allow_missing_glyphs().build_ui(move |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        let _window = crate::kit::element::WINDOW.enter();
        let nam = crate::detail::device_widgets::Lists::default();
        assert!(chain_picture(ui, &project, TrackId(1), &mut |_, _| None, nam).is_some());
        ui.label("After");
    });
    harness.run_steps(2);
    let hidden = |label: &str| harness.get_by_label(label).accesskit_node().is_hidden();
    assert!(hidden("Device Verb"));
    assert!(!hidden("After"), "what is drawn after it is still told");
}

/// The LFO panel's Map button arms a slot; clicking a target parameter on another device of the
/// track emits `lfo.map` for that slot, target and parameter.
#[test]
fn the_lfo_panel_maps_a_slot_to_a_clicked_parameter() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(false);
    let detail = generated_list_detail(&project);
    let mut harness = panel_harness_tall(detail, 300.0);
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    // The target keeps its parameter name and control, and takes the mapping click.
    assert!(harness.query_by_label("Gain").is_some(), "the mapped control's name stays visible");
    // The generated list's Gain control is now a mapping target.
    harness.get_by_label("Map Gain to LFO slot 1").click();
    harness.run();
    let actions = harness.state();
    let mapped =
        actions.iter().find(|a| a.id == "lfo.map").unwrap_or_else(|| panic!("no lfo.map action in {actions:?}"));
    assert_eq!(mapped.params["track"], 1);
    assert_eq!(mapped.params["device"], 0);
    assert_eq!(mapped.params["slot"], 1);
    assert_eq!(mapped.params["target"], 1);
    assert_eq!(mapped.params["param"], "gain");
}

#[test]
fn utility_accepts_lfo_mapping_on_its_dials_and_sliders() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(false);
    let mut harness = panel_harness_tall(build(&project, Some(TrackId(1)), None), 300.0);
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    for label in ["Gain", "Width"] {
        harness.get_by_label(&format!("Map {label} to LFO slot 1"));
    }
    // Both the slider and its number are mapping targets. Click the wider one, the slider.
    for label in ["Balance", "Mid/Side", "Bass Mono Frequency"] {
        assert_eq!(harness.query_all_by_label(&format!("Map {label} to LFO slot 1")).count(), 2, "{label}");
    }
    assert!(harness.query_by_label("Map Mono to LFO slot 1").is_none());
    harness
        .query_all_by_label("Map Balance to LFO slot 1")
        .max_by(|a, b| a.rect().width().total_cmp(&b.rect().width()))
        .unwrap()
        .click();
    harness.run();
    assert!(
        harness.state().iter().any(|a| a.id == "lfo.map" && a.params["target"] == 1 && a.params["param"] == "balance")
    );
}

/// On a custom canvas only knobs, dials, sliders and number controls take a mapping click;
/// clicking the Subtractive Shape dial emits `lfo.map` for its parameter.
#[test]
fn the_lfo_panel_maps_a_subtractive_shape_dial() {
    use egui_kittest::kittest::Queryable;
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.assign_ids().unwrap();
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = panel_harness_tall(detail, 520.0);
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Map Oscillator 1 waveform to LFO slot 1").count(), 0);
    let target = harness
        .query_all_by_label("Map Shape to LFO slot 1")
        .next()
        .unwrap_or_else(|| panic!("no Shape mapping target"));
    target.click();
    harness.run();
    let actions = harness.state();
    let mapped =
        actions.iter().find(|a| a.id == "lfo.map").unwrap_or_else(|| panic!("no lfo.map action in {actions:?}"));
    assert_eq!(mapped.params["target"], 1);
    assert_eq!(mapped.params["param"], "osc1_shape");
}

/// A mapped parameter shows its slot's target and range in the LFO panel, is marked on its own
/// device, keeps its base value, and gets live effective feedback from the engine monitor.
#[test]
fn a_mapped_parameter_shows_its_slot_and_follows_the_live_value() {
    let (project, _, target) = lfo_project(true);
    let detail = build(&project, Some(TrackId(1)), None);
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let lfo = &chain.devices[0];
    let slot = lfo.lfo_slots.iter().find(|s| s.slot == 1).and_then(|s| s.mapping.as_ref()).expect("slot 1");
    assert_eq!((slot.target_name.as_str(), slot.param_name.as_str()), ("Utility", "Gain"));
    assert_eq!((slot.min, slot.max), (0.2, 0.8));
    assert!(slot.bipolar);
    assert_eq!(chain.devices[1].modulated_params.len(), 1);
    assert_eq!(chain.devices[1].modulated_params[0].param, "gain");
    assert_eq!(chain.devices[1].modulated_params[0].slot, 1);
    assert_eq!(chain.devices[1].modulated_params[0].source, DeviceAt::at(0));

    let mut renderer = suhina_engine::Renderer::new(&project, 48_000, suhina_device_registry::factory()).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let monitor = renderer.meter_monitor();
    let index = suhina_device_registry::info("utility").unwrap().param_index("gain").unwrap();
    let (shown, clamped) = monitor.modulation_state(TrackId(1), target, index).expect("live value");
    let mut detail = detail;
    detail.follow_modulation(&project, Some(&monitor));
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let gain = chain.devices[1].graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "gain").unwrap();
    assert_eq!(gain.value, 0.0, "the base value is not overwritten by modulation");
    let modulation = gain.modulation.expect("secondary modulation readout");
    assert!((modulation.effective - f64::from(shown)).abs() < 1e-6, "{modulation:?} against {shown}");
    assert_eq!(modulation.clamped, clamped);
    let slot =
        chain.devices[0].lfo_slots.iter().find(|s| s.slot == 1).and_then(|s| s.mapping.as_ref()).expect("slot 1");
    assert_eq!(slot.effective, Some(f64::from(shown)));
}

/// A mapped instrument dial shows the target on the LFO, keeps its base value and gets the
/// engine's live effective value beside it.
#[test]
fn a_mapped_subtractive_shape_follows_the_live_value() {
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    assert_eq!(chain.devices[1].modulated_params.len(), 1);
    assert_eq!(chain.devices[1].modulated_params[0].param, "osc1_shape");
    let mut renderer = suhina_engine::Renderer::new(&project, 48_000, suhina_device_registry::factory()).unwrap();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let monitor = renderer.meter_monitor();
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let shown = monitor.modulation_value(TrackId(1), target, index).expect("live value");
    let mut detail = detail;
    let base_before = match &detail {
        Detail::Devices(chain) => {
            chain.devices[1].graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "osc1_shape").unwrap().value
        }
        _ => panic!("expected the chain"),
    };
    detail.follow_modulation(&project, Some(&monitor));
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let shape = chain.devices[1].graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "osc1_shape").unwrap();
    assert_eq!(shape.value, base_before, "the base Shape value stays");
    let modulation = shape.modulation.expect("live modulation readout");
    assert!((modulation.effective - f64::from(shown)).abs() < 1e-6, "{modulation:?} against {shown}");
}

/// While the transport runs, a panel shows what its automation plays: a toggle holds each
/// point's value, a continuous parameter moves between them (#706).
#[test]
fn panels_follow_automation_as_the_engine_plays_it() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = demo_project();
    let mut utility = Device::new("Utility", DeviceKind::Builtin("utility".into()));
    for param in ["mono", "balance"] {
        let mut lane = AutomationLane::new(param);
        lane.points = vec![AutomationPoint::new(0.0, 1.0), AutomationPoint::new(4.0, -1.0)].into();
        utility.automation.push(lane);
    }
    project.channels[0].devices.push(utility);
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation(&project, 1.0);
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let value = |id: &str| chain.devices.last().and_then(|d| d.values.iter().find(|(p, _)| p == id)).map(|v| v.1);
    assert_eq!(value("mono"), Some(1.0), "a toggle holds its point's value");
    assert_eq!(value("balance"), Some(0.5), "a continuous one is a quarter of the way down");
    detail.follow_automation(&project, 5.0);
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let value = |id: &str| chain.devices.last().and_then(|d| d.values.iter().find(|(p, _)| p == id)).map(|v| v.1);
    assert_eq!((value("mono"), value("balance")), (Some(0.0), Some(-1.0)), "the last point, kept in range");
}

/// While a device parameter's lane is dragged, its knob shows what the line as it is dragged
/// plays at the playhead; a drag on another track or device changes nothing (#811).
#[test]
fn panels_follow_a_dragged_line_at_the_playhead() {
    use crate::arrangement::automation_lanes::{Dragged, LaneKey};
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = demo_project();
    let mut utility = Device::new("Utility", DeviceKind::Builtin("utility".into()));
    let mut lane = AutomationLane::new("balance");
    lane.points = vec![AutomationPoint::new(0.0, 1.0), AutomationPoint::new(4.0, -1.0)].into();
    utility.automation.push(lane);
    project.channels[0].devices.push(utility);
    let index = project.channels[0].devices.len() - 1;
    let balance = |detail: &Detail| {
        let Detail::Devices(chain) = detail else { return None };
        chain.devices.last().and_then(|d| d.values.iter().find(|(p, _)| p == "balance")).map(|v| v.1)
    };
    // The first point dragged from full right down to the center: at beat 2 the line is half way
    // from it to the second point, -0.5, where it played 0 before.
    let points = vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(4.0, -1.0)];
    let key = LaneKey { device: Some(index), param: "balance".into() };
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation_dragged(&project, 2.0, None);
    assert_eq!(balance(&detail), Some(0.0), "the project's line");
    let other_track = Dragged { track: TrackId(2), key: key.clone(), points: points.clone(), at: None };
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation_dragged(&project, 2.0, Some(&other_track));
    assert_eq!(balance(&detail), Some(0.0), "another track's drag");
    let elsewhere = LaneKey { device: Some(index + 1), param: "balance".into() };
    let other_device = Dragged { track: TrackId(1), key: elsewhere, points: points.clone(), at: None };
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation_dragged(&project, 2.0, Some(&other_device));
    assert_eq!(balance(&detail), Some(0.0), "another device's drag");
    let held = Dragged { track: TrackId(1), key: key.clone(), points: points.clone(), at: None };
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation_dragged(&project, 2.0, Some(&held));
    assert_eq!(balance(&detail), Some(-0.5));
    // A range being painted: the knob shows the line at its moving edge, not at the playhead.
    let painting = Dragged { track: TrackId(1), key, points, at: Some(4.0) };
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation_dragged(&project, 2.0, Some(&painting));
    assert_eq!(balance(&detail), Some(-1.0));
}

#[test]
fn a_clips_start_counts_bars_through_the_time_signature_changes() {
    // Eight bars of 4/4 (32 beats), then 3/4: beat 64 is beat 3 of bar 19, not bar 17.
    let mut project = demo_project();
    project.transport.time_signature_changes = vec![suhina_engine::model::TimeSignatureChange {
        bar: 8,
        time_signature: suhina_engine::model::TimeSignature { numerator: 3, denominator: 4 },
    }];
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let detail = build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)));
    let Detail::Clip(info, _) = detail else { panic!("expected the clip") };
    assert_eq!(info.start, "19.3");
}

#[test]
fn a_selected_slot_clip_shows_its_scene_loop_and_fades() {
    let mut project = demo_project();
    let column = project.launcher.columns.iter_mut().find(|c| c.track == TrackId(2)).expect("Bass has slots");
    let clip = column.slots[1].clip.as_mut().expect("Bass has a clip in scene 2");
    clip.fade_in = 1.5;
    clip.fade_out = 0.25;
    let content = clip.content;
    let name = project.content(content).map(|c| c.name.clone()).unwrap_or_default();
    let Detail::Clip(info, chain) = build(&project, None, Some(ClipRef::Slot(TrackId(2), 1))) else {
        panic!("expected the slot's clip")
    };
    assert_eq!(chain.track, TrackId(2));
    assert_eq!((info.name, info.start.as_str(), info.scene), (name, "2", true));
    assert_eq!(info.fades, (1.5, 0.25));
    // An empty slot, a scene past the last, or a track without slots shows the track, or nothing.
    let Detail::Devices(chain) = build(&project, Some(TrackId(3)), Some(ClipRef::Slot(TrackId(3), 0))) else {
        panic!("an empty slot shows the track")
    };
    assert_eq!(chain.track, TrackId(3));
    assert_eq!(build(&project, None, Some(ClipRef::Slot(TrackId(2), 99))), Detail::Nothing);
    assert_eq!(build(&project, None, Some(ClipRef::Slot(TrackId(10), 0))), Detail::Nothing);
}

/// The clip host (the plug-in that edits a track's clips) is not in the chain's devices but is
/// its host, so the clip editor finds it (#990).
#[test]
fn a_clip_host_is_the_chains_host_not_one_of_its_devices() {
    let mut project = demo_project();
    project.channels[0]
        .devices
        .insert(0, Device { clip_host: true, ..Device::new("Melodyne", DeviceKind::Builtin("utility".into())) });
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    assert_eq!(chain.devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Utility"]);
    let host = chain.hosts.first().expect("the clip host");
    assert_eq!((host.name.as_str(), host.index), ("Melodyne", 0));
}

/// A track with clip hosts shows the ARA / Devices tabs on its device area's left edge (ADR 0033 ›
/// Amendment: several ARA plug-ins on a track): Devices at first, its chain as before; ARA, its
/// clip hosts' panels. A track without one shows no tabs.
#[test]
fn a_track_with_clip_hosts_shows_them_under_an_ara_tab() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    for name in ["Pitch", "Melodyne"] {
        project.channels[0]
            .devices
            .insert(0, Device { clip_host: true, ..Device::new(name, DeviceKind::Builtin("utility".into())) });
    }
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            show_row(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some(), "the chain at first");
    assert!(harness.query_by_label("Device Melodyne").is_none());
    harness.get_by_label("ARA tab").click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Device Melodyne").is_some() && harness.query_by_label("Device Pitch").is_some());
    assert!(harness.query_by_label("Device Utility").is_none(), "the clip hosts only");
    assert!(harness.query_by_label("Pitch: No clips").is_some());
    // A clip host's ARA button makes it an insert again.
    harness.get_by_label("Melodyne edits clips (ARA): click to make it an insert").click();
    harness.run();
    let off = harness.state().iter().find(|a| a.id == "device.setAra").cloned().expect("the switch");
    assert_eq!((off.params["device"].clone(), off.params["on"].clone()), (json!(0), json!(false)));
    harness.get_by_label("Devices tab").click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Device Utility").is_some());
    drop(harness);
    // No clip host, no tabs.
    let detail = build(&demo_project(), Some(TrackId(1)), None);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            show_row(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.run();
    assert!(harness.query_by_label("ARA tab").is_none());
}

#[test]
fn a_selected_track_shows_its_devices() {
    let mut project = demo_project();
    project.channels[0].devices.push(Device {
        enabled: false,
        params: vec![DeviceParam::new("gain", -3.5)],
        ..Device::new("Utility", DeviceKind::Builtin("utility".into()))
    });
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    assert_eq!(chain.devices.len(), 1);
    assert_eq!(chain.devices[0].params, [("gain".to_string(), "-3.5".to_string())]);
    assert!(!chain.devices[0].enabled);
    // A clip on the track shows the same chain beside its properties.
    let first = project.arrangement.lanes.iter().find(|l| l.track == Some(TrackId(1))).unwrap().clips[0].id;
    let Detail::Clip(_, with_clip) = build(&project, None, Some(ClipRef::Arrangement(TrackId(1), first))) else {
        panic!()
    };
    assert_eq!(with_clip, chain);
    assert_eq!(build(&project, None, None), Detail::Nothing);
}

/// Exercise the generated list independently of Utility's custom panel. Its thirteen
/// parameters fill two columns, and the gain slider can be mapped to an LFO.
fn generated_list_detail(project: &Project) -> Detail {
    let mut detail = build(project, Some(TrackId(1)), None);
    if let Detail::Devices(chain) = &mut detail {
        for device in &mut chain.devices {
            if device.theme_id == "utility"
                && let Some(graph) = &mut device.graph
            {
                graph.canvas = None;
            }
        }
    }
    detail
}

#[test]
fn a_built_ins_generated_list_fits_the_compact_panel() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Saturator", DeviceKind::Builtin("saturator".into()))];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    for device in &chain.devices {
        let graph = device.graph.as_ref().unwrap_or_else(|| panic!("{} has a panel", device.name));
        assert!(graph.canvas.is_none() && graph.nodes.is_empty(), "the generated list, no graph");
        let height = panel_height(device, None);
        assert!(height <= ROW + PAD * 2.0 + COMPACT_HEIGHT, "{}: {height}", device.name);
    }
    // The remaining parameters continue to the right, with every column inside the standard height.
    let saturator = &chain.devices[0];
    let graph = saturator.graph.as_ref().unwrap();
    let cells = parameter_layout(&graph.parameters, COMPACT_WIDTH, list_height(saturator, graph), &[]);
    assert!(cells.iter().all(|c| c.bottom() <= COMPACT_HEIGHT + 0.5), "{cells:?}");
    assert_eq!(cells.first().unwrap().left(), 0.0);
    assert_eq!(cells.last().unwrap().left(), COMPACT_WIDTH * 2.0);
    assert_eq!(STACK_WIDTH, 272.0);
}

#[test]
fn a_stacked_generated_list_keeps_its_width_in_any_column() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(chain) = generated_list_detail(&project) else { panic!() };
    let detail = Detail::Devices(chain);
    // A narrow column, the default one and a wide one: Gain's slider is in the same place
    // each time, its row 260 px wide, scrolled past the narrow column's edge, not squeezed.
    let gain = |column: f32| {
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(column, 220.0)).build_ui(|ui| {
                show_stack(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
            });
        harness.run();
        harness.get_by_label("Gain").rect()
    };
    let default = gain(STACK_WIDTH);
    assert!(default.right() <= PAD + COMPACT_WIDTH && default.right() > STACK_WIDTH / 2.0, "{default:?}");
    assert_eq!(gain(200.0), default, "a narrow column scrolls the list");
    assert_eq!(gain(600.0), default, "a wide column leaves it 260 px wide");
}

#[test]
fn an_audio_effect_shows_its_label_and_only_visible_nodes() {
    let mut graph =
        suhina_device_sdk::DeviceGraph::new("org.example.gain", "Example Gain", suhina_device_sdk::DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 2.0), 1.0));
    graph.nodes = vec![
        suhina_device_sdk::Node::audio_input("in"),
        suhina_device_sdk::Node::gain("gain", "gain"),
        suhina_device_sdk::Node::audio_output("out"),
    ];
    graph.nodes[0].visible = false;
    graph.nodes[2].visible = false;
    graph.connections =
        vec![suhina_device_sdk::Connection::new("in", "gain"), suhina_device_sdk::Connection::new("gain", "out")];
    let mut project = demo_project();
    project.channels[0].devices.push(Device {
        state: graph.to_sd().ok().map(String::into_bytes).map(Into::into),
        ..Device::new("Example Gain", DeviceKind::Sd)
    });
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    assert_eq!(chain.devices[0].kind, "AudioEffect");
    assert_eq!(chain.devices[0].graph.as_ref().map(|graph| graph.nodes.as_slice()), Some(["Gain".into()].as_slice()));
    assert_eq!(chain.devices[0].graph.as_ref().map(|graph| graph.parameters.len()), Some(1));
}

#[test]
fn every_sdk_control_renders_in_a_scrollable_device_panel() {
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, Parameter, ParameterControl::*};
    for control in [Slider, LogSlider, Integer, Toggle, Knob, LogKnob, Number, VerticalSlider, Button, Choice, Radio] {
        let mut graph = DeviceGraph::new("org.test.ui", "UI", DeviceRole::Effect);
        let mut p = Parameter::new("gain", "Gain", (0.0, 2.0), 1.0);
        p.control = control;
        if matches!(control, LogSlider | LogKnob) {
            p.min = 0.01;
        }
        if matches!(control, Toggle | Button) {
            p.max = 1.0;
        }
        if matches!(control, Choice | Radio) {
            p.ui.options = vec!["Off".into(), "Unity".into(), "Boost".into()];
        }
        p.ui.size = Some([240.0, 140.0]);
        p.ui.position = Some([180.0, 40.0]);
        p.ui.font_size = 16.0;
        p.ui.monospace = true;
        p.ui.shape = suhina_device_sdk::ControlShape::Square;
        p.ui.label_position = suhina_device_sdk::LabelPosition::Top;
        if matches!(control, Knob | LogKnob) {
            p.ui.size = Some([40.0, 40.0]);
            p.ui.font_size = 12.0;
            p.ui.label_position = suhina_device_sdk::LabelPosition::Hidden;
            p.ui.show_value = false;
        }
        graph.parameters.push(p);
        graph.nodes = vec![Node::audio_input("in"), Node::gain("gain", "gain"), Node::audio_output("out")];
        graph.connections = vec![Connection::new("in", "gain"), Connection::new("gain", "out")];
        let mut project = demo_project();
        project.channels[0].devices.push(Device {
            state: Some(graph.to_sd().unwrap().into_bytes().into()),
            ..Device::new("UI", DeviceKind::Sd)
        });
        let detail = build(&project, Some(TrackId(1)), None);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_stack(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
        assert!(!output.shapes.is_empty(), "{control:?}");
        output.textures_delta.clear();
    }
}

#[test]
fn authored_control_positions_and_auto_flow_have_the_expected_extent() {
    use suhina_device_sdk::{ParameterControl, ParameterUi};
    let mut p = GraphParameter {
        text: String::new(),
        default: 1.0,
        control: ParameterControl::Knob,
        unit: String::new(),
        id: "gain".into(),
        name: "Gain".into(),
        min: 0.0,
        max: 2.0,
        value: 1.0,
        ui: ParameterUi::default(),
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    };
    p.ui.size = Some([240.0, 120.0]);
    p.ui.position = Some([300.0, 10.0]);
    let mut next = p.clone();
    next.ui.position = None;
    next.ui.size = Some([200.0, 60.0]);
    let cells = parameter_layout(&[p, next.clone()], 320.0, f32::INFINITY, &[]);
    assert_eq!(cells[0].min, Pos2::new(300.0, 10.0));
    assert_eq!(cells[0].max, Pos2::new(540.0, 130.0));
    assert_eq!(cells[1].min, Pos2::new(0.0, 130.0));
    assert_eq!(cells[1].max, Pos2::new(200.0, 190.0));
    // A cell placed in the second column, listed first: the list continues under it there.
    let mut placed = next.clone();
    placed.ui.position = Some([320.0, 0.0]);
    let auto = |id: &str| GraphParameter {
        id: id.into(),
        ui: ParameterUi { size: Some([200.0, 60.0]), ..ParameterUi::default() },
        ..next.clone()
    };
    let cells = parameter_layout(&[placed, auto("a"), auto("b"), auto("c")], 320.0, 130.0, &[]);
    assert_eq!(cells[1].min, Pos2::new(0.0, 0.0));
    assert_eq!(cells[2].min, Pos2::new(0.0, 60.0));
    assert_eq!(cells[3].min, Pos2::new(320.0, 60.0), "{cells:?}");
    // A second column as tall as the limit too: the list goes on to the first with room.
    let mut tall = next.clone();
    tall.ui.position = Some([320.0, 0.0]);
    tall.ui.size = Some([200.0, 130.0]);
    let cells = parameter_layout(&[tall, auto("a"), auto("b"), auto("c")], 320.0, 130.0, &[]);
    assert_eq!(cells[3].min, Pos2::new(640.0, 0.0), "{cells:?}");
    // A cell wider than its column keeps the next column clear of it.
    let mut wide = auto("w");
    wide.ui.size = Some([400.0, 100.0]);
    let cells = parameter_layout(&[wide, auto("a")], 320.0, 130.0, &[]);
    assert_eq!(cells[1].min, Pos2::new(400.0, 0.0), "{cells:?}");
}

#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_the_authored_control_gallery() {
    let graph = styled_gallery::build().unwrap();
    for parameter in &graph.parameters {
        assert_eq!(parameter.ui.position.map(|position| position[1]), Some(0.0));
        assert_eq!(parameter.ui.label_position, suhina_device_sdk::LabelPosition::Top);
    }
    let mut project = demo_project();
    project.channels[0].devices.push(Device {
        state: Some(graph.to_sd().unwrap().into_bytes().into()),
        ..Device::new(graph.name.clone(), DeviceKind::Sd)
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((1180.0, 180.0))
        .with_pixels_per_point(1.0)
        .wgpu()
        .build_ui(|ui| {
            show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
    theme::install(&harness.ctx);
    harness.run();
    let image = harness.render().unwrap();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join("sdk-controls.png")).unwrap();
}

#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_sdk_example_with_stock_controls() {
    let graph = custom_panel::build().unwrap();
    let mut project = demo_project();
    project.channels[0].devices.push(Device {
        state: Some(graph.to_sd().unwrap().into_bytes().into()),
        ..Device::new(graph.name.clone(), DeviceKind::Sd)
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((660.0, 340.0))
        .with_pixels_per_point(1.0)
        .wgpu()
        .build_ui(|ui| {
            show_stack(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
    theme::install(&harness.ctx);
    harness.run();
    let image = harness.render().unwrap();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join("sdk-example-controls.png")).unwrap();
}

#[test]
#[ignore = "needs a GPU adapter; run with --ignored"]
fn render_sdk_example_in_a_narrow_panel() {
    let graph = custom_panel::build().unwrap();
    let mut project = demo_project();
    project.channels[0].devices.push(Device {
        state: Some(graph.to_sd().unwrap().into_bytes().into()),
        ..Device::new(graph.name.clone(), DeviceKind::Sd)
    });
    let detail = build(&project, Some(TrackId(1)), None);
    if let Detail::Devices(chain) = &detail {
        assert_eq!(sdk_viewport(&chain.devices[0]), None);
    } else {
        panic!("expected device chain");
    }
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size((660.0, 340.0))
        .with_pixels_per_point(1.0)
        .wgpu()
        .build_ui(|ui| {
            show_stack(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
    theme::install(&harness.ctx);
    harness.run();
    let image = harness.render().unwrap();
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join("sdk-example-narrow.png")).unwrap();
}

fn report(status: PluginStatus, editor_open: bool) -> PluginReport {
    PluginReport {
        status,
        plugin: Some(("Verb".into(), "Vendor".into(), "same")),
        instrument: false,
        latency: 0,
        editor_open,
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
        params: None,
    }
}

fn param(id: u32, name: &str, steps: u32, value: f64) -> suhina_plugins::ParamInfo {
    suhina_plugins::ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value,
        text: format!("{name} at {value}"),
        steps,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    }
}

/// A running plug-in that listed a mix, a bypass switch, a hidden and a read-only one.
fn listing(status: PluginStatus) -> PluginReport {
    let hidden = suhina_plugins::ParamInfo { hidden: true, ..param(3, "Secret", 0, 0.0) };
    let meter = suhina_plugins::ParamInfo { read_only: true, ..param(4, "Meter", 0, 0.0) };
    let list = vec![param(1, "Mix", 0, 0.5), param(2, "Bypass", 1, 0.0), hidden, meter];
    PluginReport { params: Some(list.into()), ..report(status, false) }
}

/// A pass-through stand-in hosted plug-in for the UI's live feedback test.
struct UiPluginProbe;

impl suhina_engine::PluginProcessor for UiPluginProbe {
    fn process(
        &mut self,
        _buffer: &mut [f32],
        _events: &[(usize, suhina_device_api::NoteEvent)],
        _timeout: std::time::Duration,
    ) -> bool {
        true
    }
}

fn lfo_plugin_project() -> (Project, suhina_engine::model::DeviceId, suhina_engine::model::DeviceId) {
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("sync", 1.0)],
        ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
    });
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("1", 0.25)],
        ..Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() })
    });
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "1".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    (project, source, target)
}

/// A hosted plug-in parameter can be mapped by the LFO, keeps its base value, and receives the
/// same secondary live effective/clamp feedback as a built-in parameter.
#[test]
fn a_plugin_parameter_is_mapped_and_gets_live_feedback() {
    use std::sync::Arc;
    let (project, _source, target) = lfo_plugin_project();
    let mut detail = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![1]))),
    );
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let plugin = &chain.devices[1];
    assert_eq!(plugin.modulated_params.len(), 1);
    assert_eq!(plugin.modulated_params[0].param, "1");
    assert_eq!(plugin.modulated_params[0].source_name, "LFO");
    assert_eq!(plugin.modulated_params[0].slot, 1);
    assert_eq!((plugin.modulated_params[0].min_bound, plugin.modulated_params[0].max_bound), (0.0, 1.0));
    let graph = plugin.graph.as_ref().unwrap();
    let mix = graph.parameters.iter().find(|p| p.id == "1").unwrap();
    let bypass = graph.parameters.iter().find(|p| p.id == "2").unwrap();
    assert_eq!(mix.value, 0.25, "the base value is the project's stored value");
    assert!(mix.modulatable && !bypass.modulatable, "only the continuous parameter can be mapped");

    let found = suhina_engine::plugin_devices(&project)[0].key;
    let mut plugins = suhina_engine::Plugins::new();
    plugins.set_param_info(
        found,
        Arc::from([suhina_engine::PluginParamInfo { id: 1, min: 0.0, max: 1.0, default: 0.0, value: 0.25 }]),
    );
    plugins.insert(found, suhina_engine::PluginSlotInfo::default(), Box::new(UiPluginProbe));
    let mut renderer = suhina_engine::Renderer::build(
        &project,
        suhina_engine::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        48_000,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    for _ in 0..30 {
        renderer.process(&mut block);
    }
    detail.follow_modulation(&project, Some(&monitor));
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let plugin = &chain.devices[1];
    let mix = plugin.graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "1").unwrap();
    assert_eq!(mix.value, 0.25, "live modulation feedback never overwrites the base value");
    let live = mix.modulation.expect("plugin live modulation feedback");
    let (effective, clamped) = monitor.modulation_state(TrackId(1), target, 1).expect("plugin monitor value");
    assert!((live.effective - f64::from(effective)).abs() < 1e-6);
    assert_eq!(live.clamped, clamped);
    let catalog = plugin.plugin.as_ref().unwrap().parameters.iter().find(|p| p.id == "1").unwrap();
    assert!(catalog.modulation.is_some(), "Configure's catalog gets the same feedback");
    let mapped = plugin.modulated_params.iter().find(|m| m.param == "1").unwrap();
    assert!(mapped.effective.is_some());
}

/// The LFO's armed slot maps a generated plug-in parameter and skips the plug-in's toggle.
#[test]
fn the_lfo_panel_maps_a_plugin_parameter() {
    use egui_kittest::kittest::Queryable;
    let (mut project, _, _) = lfo_plugin_project();
    project.modulations.clear();
    let detail = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    );
    let mut harness = panel_harness_tall(detail, 520.0);
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    assert_eq!(harness.query_all_by_label("Map Bypass to LFO slot 1").count(), 0);
    harness.get_by_label("Map Mix to LFO slot 1").click();
    harness.run();
    let actions = harness.state();
    let mapped =
        actions.iter().find(|a| a.id == "lfo.map").unwrap_or_else(|| panic!("no lfo.map action in {actions:?}"));
    assert_eq!(mapped.params["target"], 1);
    assert_eq!(mapped.params["param"], "1");
}

#[test]
fn a_running_plug_in_shows_the_parameters_it_lists_as_a_generated_list() {
    let mut project = with_plugin();
    // A value the project keeps wins over the one the plug-in listed, without its text.
    project.channels[0].devices[0].params.push(suhina_engine::model::DeviceParam::new("1", 0.25));
    let graph = |status: PluginStatus| {
        let Detail::Devices(chain) = build_with(
            &project,
            Some(TrackId(1)),
            None,
            &mut |_, _| Some(listing(status.clone())),
            crate::detail::device_widgets::Lists::default(),
        ) else {
            panic!()
        };
        chain.devices[0].graph.clone()
    };
    let running = graph(PluginStatus::Running).unwrap();
    let shown: Vec<_> = running.parameters.iter().map(|p| (p.id.as_str(), p.name.as_str(), p.control)).collect();
    assert_eq!(
        shown,
        [
            ("1", "Mix", suhina_device_sdk::ParameterControl::Slider),
            ("2", "Bypass", suhina_device_sdk::ParameterControl::Toggle)
        ],
        "hidden and read-only ones are left out"
    );
    assert_eq!((running.parameters[0].value, running.parameters[0].text.as_str()), (0.25, ""));
    assert_eq!(running.parameters[1].text, "Bypass at 0");
    assert!(running.canvas.is_none() && running.expanded.is_none());
    // A plug-in that does not run has no controls to send to.
    assert_eq!(graph(PluginStatus::Crashed("gone".into())), None);
}

/// A plug-in parameter the project draws as a knob uses the generated panel's native knob.
#[test]
fn a_plugin_parameter_drawn_as_a_knob_uses_the_native_knob() {
    let mut project = with_plugin();
    project.channels[0].devices[0].knob_params = vec![1];
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    let controls: Vec<_> = graph.parameters.iter().map(|p| (p.id.as_str(), p.control)).collect();
    assert_eq!(
        controls,
        [("1", suhina_device_sdk::ParameterControl::Knob), ("2", suhina_device_sdk::ParameterControl::Toggle)],
        "Mix is a knob, the bypass switch stays a switch"
    );
}

/// A parameter the project leaves out of a plug-in's panel is not in its generated list, while
/// Configure still lists it to show again.
#[test]
fn a_projects_hidden_plug_in_parameter_leaves_the_generated_list() {
    let mut project = with_plugin();
    project.channels[0].devices[0].hidden_params = vec![1];
    let Detail::Devices(chain) = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![0]))),
    ) else {
        panic!()
    };
    let device = &chain.devices[0];
    let shown: Vec<_> = device.graph.as_ref().unwrap().parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(shown, ["2"], "Mix is left out, Bypass stays");
    let plugin = device.plugin.as_ref().unwrap();
    assert_eq!(plugin.hidden, [1]);
    let all: Vec<_> = plugin.parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(all, ["1", "2"], "Configure still offers the hidden one");
    assert!(plugin.can_configure());
}

/// A plug-in's full catalog is built only for the device whose Configure dialog is open; another
/// plug-in's panel still has the parameters it draws, and its Configure button.
#[test]
fn a_full_catalog_is_built_only_for_the_open_configure_dialog() {
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let device = &chain.devices[0];
    let plugin = device.plugin.as_ref().unwrap();
    assert!(plugin.parameters.is_empty(), "no Configure dialog, no catalog");
    assert!(plugin.can_configure(), "its button still shows");
    let graph: Vec<_> = device.graph.as_ref().unwrap().parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(graph, ["1", "2"], "the panel is still built");
}

/// While automation plays, a plug-in's list shows the automated value, kept in range, and
/// drops the text the plug-in gave for the value it listed.
#[test]
fn automation_replaces_a_plug_ins_listed_text_with_the_value_it_plays() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = with_plugin();
    let point = |beat, value| AutomationPoint { beat, value, curve: Default::default() };
    project.channels[0].devices[0].automation = vec![
        AutomationLane { param: "1".into(), points: vec![point(0.0, 0.75), point(8.0, 0.75)].into(), enabled: true },
        AutomationLane { param: "2".into(), points: vec![point(0.0, 3.0), point(8.0, 3.0)].into(), enabled: true },
    ];
    let mut detail = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![0]))),
    );
    detail.follow_automation(&project, 4.0);
    let Detail::Devices(chain) = detail else { panic!() };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    let shown: Vec<_> = graph.parameters.iter().map(|p| (p.value, p.text.as_str())).collect();
    assert_eq!(shown, [(0.75, ""), (1.0, "")]);
    let plugin = chain.devices[0].plugin.as_ref().unwrap();
    let catalog: Vec<_> = plugin.parameters.iter().map(|p| (p.value, p.text.as_str())).collect();
    assert_eq!(catalog, [(0.75, ""), (1.0, "")], "the Configure copy follows automation too");
    assert_eq!(value_text(&graph.parameters[0], 0.75), "0.75");
}

/// The Configure catalog follows an automated parameter the generated panel leaves out too.
#[test]
fn automation_updates_a_hidden_parameters_configure_copy() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = with_plugin();
    project.channels[0].devices[0].hidden_params = vec![1];
    project.channels[0].devices[0].automation = vec![AutomationLane {
        param: "1".into(),
        points: vec![AutomationPoint { beat: 0.0, value: 0.8, curve: Default::default() }].into(),
        enabled: true,
    }];
    let mut detail = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![0]))),
    );
    detail.follow_automation(&project, 4.0);
    let Detail::Devices(chain) = detail else { panic!() };
    assert!(chain.devices[0].graph.as_ref().unwrap().parameters.iter().all(|p| p.id != "1"));
    let hidden = chain.devices[0].plugin.as_ref().unwrap().parameters.iter().find(|p| p.id == "1").unwrap();
    assert_eq!(hidden.value, 0.8, "the hidden parameter's Configure row shows the played value");
}

/// Hiding the first 4096 parameters does not hide the 4097th: the catalog is as large as the
/// plug-in protocol allows, and the panel's own cap applies after the hidden ids are removed.
#[test]
fn the_parameter_catalog_covers_the_protocol_limit_before_the_panel_cap() {
    let mut project = with_plugin();
    project.channels[0].devices[0].hidden_params = (1..=4096).collect();
    let list: Vec<suhina_plugins::ParamInfo> =
        (1..=4097).map(|id| param(id, &format!("Parameter {id}"), 0, 0.0)).collect();
    let report = PluginReport { params: Some(list.into()), ..report(PluginStatus::Running, false) };
    let Detail::Devices(chain) = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report.clone()),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![0]))),
    ) else {
        panic!()
    };
    let device = &chain.devices[0];
    assert_eq!(device.plugin.as_ref().unwrap().parameters.len(), 4097);
    let shown: Vec<_> = device.graph.as_ref().unwrap().parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(shown, ["4097"]);
}

/// A plug-in parameter whose played value is the one the panel already shows, without a text
/// (the project keeps a value the plug-in did not list), still takes the plug-in's text for it, or
/// asks for it; a listed text for the value played stays (#1482).
#[test]
fn an_unmoved_automated_value_still_takes_the_plug_ins_text() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = with_plugin();
    let point = |beat, value| AutomationPoint { beat, value, curve: Default::default() };
    let flat = |param: &str, value: f64| AutomationLane {
        param: param.into(),
        points: vec![point(0.0, value), point(8.0, value)].into(),
        enabled: true,
    };
    // Mix keeps 0.25 in the project (listed at 0.5 with its text); Bypass plays what it listed.
    project.channels[0].devices[0].params.push(suhina_engine::model::DeviceParam::new("1", 0.25));
    project.channels[0].devices[0].automation = vec![flat("1", 0.25), flat("2", 0.0)];
    let build = || {
        build_with(
            &project,
            Some(TrackId(1)),
            None,
            &mut |_, _| Some(listing(PluginStatus::Running)),
            crate::detail::device_widgets::Lists::default(),
        )
    };
    let texts = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let text_of = |detail: &Detail, id: &str| {
        let Detail::Devices(chain) = detail else { panic!() };
        let graph = chain.devices[0].graph.as_ref().unwrap();
        graph.parameters.iter().find(|p| p.id == id).map(|p| (p.value, p.text.clone())).unwrap()
    };
    // Not named yet: the number, and asked about.
    let mut detail = build();
    assert_eq!(text_of(&detail, "1"), (0.25, String::new()), "the value kept, without a text");
    let wanted = detail.follow_automation_texts(&project, 4.0, None, &mut |_, _| Some(std::sync::Arc::clone(&texts)));
    assert_eq!(wanted, [(TrackId(1), vec![0], 1, 0.25)]);
    assert_eq!(text_of(&detail, "2"), (0.0, "Bypass at 0".to_string()), "the listed text stays");
    // Named: its text, and nothing more to ask.
    texts.lock().unwrap().insert((1, 0.25f64.to_bits()), "-12.0 dB".to_string());
    let mut detail = build();
    let wanted = detail.follow_automation_texts(&project, 4.0, None, &mut |_, _| Some(std::sync::Arc::clone(&texts)));
    assert!(wanted.is_empty(), "{wanted:?}");
    assert_eq!(text_of(&detail, "1"), (0.25, "-12.0 dB".to_string()));
}

/// With the plug-in's own texts at hand, an automated parameter shows the plug-in's text for the
/// value it plays, and a value it has not named yet shows the number and is given back to be
/// asked about, on the step the plug-in plays; a knob listed with steps moves along the line,
/// and only a list of choices holds its value until the next point (#1482).
#[test]
fn automation_shows_a_plug_ins_own_text_for_the_value_it_plays() {
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = with_plugin();
    let point = |beat, value| AutomationPoint { beat, value, curve: Default::default() };
    let lane = |param: &str| AutomationLane {
        param: param.into(),
        points: vec![point(0.0, 0.0), point(8.0, 1.0)].into(),
        enabled: true,
    };
    project.channels[0].devices[0].automation = vec![lane("1"), lane("5"), lane("6")];
    let knob = suhina_plugins::ParamInfo { steps: 1024, ..param(5, "Cutoff", 0, 1.0) };
    let choice = suhina_plugins::ParamInfo { steps: 3, list: true, ..param(6, "Shape", 0, 0.0) };
    let report = || {
        let mut report = listing(PluginStatus::Running);
        let mut list = report.params.as_deref().unwrap_or_default().to_vec();
        list.extend([knob.clone(), choice.clone()]);
        report.params = Some(list.into());
        report
    };
    let mut detail = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report()),
        crate::detail::device_widgets::Lists::default(),
    );
    let mut known = std::collections::HashMap::new();
    known.insert((1, 0.25f64.to_bits()), "-12.0 dB".to_string());
    let texts = std::sync::Arc::new(std::sync::Mutex::new(known));
    let mut looked_up = Vec::new();
    let wanted = detail.follow_automation_texts(&project, 2.0, None, &mut |track, path| {
        looked_up.push((track, path.to_vec()));
        Some(std::sync::Arc::clone(&texts))
    });
    assert_eq!(looked_up, [(TrackId(1), vec![0])], "looked up once for the device");
    let Detail::Devices(chain) = &detail else { panic!() };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    let shown = |id: &str| graph.parameters.iter().find(|p| p.id == id).map(|p| (p.value, p.text.clone())).unwrap();
    assert_eq!(shown("1"), (0.25, "-12.0 dB".to_string()), "the plug-in's text for the value played");
    assert_eq!(shown("5"), (0.25, String::new()), "a quarter of the way along the line, not held at 0");
    assert_eq!(shown("6"), (0.0, "Shape at 0".to_string()), "a list of choices holds the value it listed");
    assert_eq!(wanted, [(TrackId(1), vec![0], 5, 0.25)], "the knob's value is asked about");
    // Between two steps, the knob plays and is asked about on the nearest one.
    let step = |beat: f64| ((beat / 8.0) * 1024.0).round() / 1024.0;
    let wanted = detail.follow_automation_texts(&project, 2.01, None, &mut |_, _| Some(std::sync::Arc::clone(&texts)));
    assert!(wanted.contains(&(TrackId(1), vec![0], 5, step(2.01))), "{wanted:?}");
    // A value the plug-in named with an empty text shows the number and is not asked about again.
    texts.lock().unwrap().insert((5, step(2.02).to_bits()), String::new());
    let wanted = detail.follow_automation_texts(&project, 2.02, None, &mut |_, _| Some(std::sync::Arc::clone(&texts)));
    assert!(!wanted.iter().any(|(_, _, id, _)| *id == 5), "{wanted:?}");
    let Detail::Devices(chain) = &detail else { panic!() };
    let knob = chain.devices[0].graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "5").unwrap();
    assert_eq!((knob.value, knob.text.as_str()), (step(2.02), ""));
}

/// A panel showing what automation plays sends nothing by itself, also where the value
/// falls between the control's steps or decimals: egui's slider rounds the value it draws,
/// and that rounding was sent as a change, which turned the lane off as soon as playback
/// reached it (reported on Discord).
#[test]
fn a_followed_value_between_steps_is_not_sent_as_an_edit() {
    use egui_kittest::Harness;
    use suhina_engine::model::{AutomationLane, AutomationPoint};
    let mut project = demo_project();
    let mut utility = Device::new("Utility", DeviceKind::Builtin("utility".into()));
    for param in ["mono", "balance", "gain", "width"] {
        let mut lane = AutomationLane::new(param);
        lane.points = vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(4.0, 1.0)].into();
        utility.automation.push(lane);
    }
    project.channels[0].devices.push(utility);
    let mut detail = build(&project, Some(TrackId(1)), None);
    detail.follow_automation(&project, 1.234_567);
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &[], actions, &mut places);
                } else {
                    show_row(ui, &detail, &[], actions, &mut places);
                }
            },
            Vec::new(),
        );
        harness.run_steps(3);
        let set: Vec<_> = harness.state().iter().filter(|a| a.id == "device.setParam").collect();
        assert!(set.is_empty(), "stacked {stacked}: {set:?}");
    }
}

#[test]
fn a_plug_ins_generated_list_sets_its_parameters_by_id() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let detail = Detail::Devices(chain);
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 220.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &[], actions, &mut places);
                } else {
                    show_row(ui, &detail, &[], actions, &mut places);
                }
            },
            Vec::new(),
        );
        harness.get_by_label("Bypass").click();
        harness.run();
        let actions = harness.state();
        let set: Vec<_> = actions.iter().filter(|a| a.id == "device.setParam").collect();
        assert_eq!(set.len(), 1, "stacked {stacked}: {actions:?}");
        assert_eq!((&set[0].params["param"], &set[0].params["value"]), (&json!("2"), &json!(1.0)));
        assert!(harness.query_by_label("Open editor Verb").is_some(), "the editor button stays");
    }
}

/// A running plug-in's Configure button opens its parameter dialog for that device.
#[test]
fn a_plug_ins_configure_button_opens_its_dialog() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let (at, id) = chain.devices.iter().find(|d| d.name == "Verb").map(|d| (d.at.clone(), d.id)).expect("the plug-in");
    let detail = Detail::Devices(chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 260.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let mut places = Vec::new();
            show_row(ui, &detail, &[], actions, &mut places);
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Configure Verb parameters").click();
    harness.run();
    assert_eq!(configured(&harness.ctx), Some((TrackId(1), at.clone(), id)));
    harness.get_by_label("Configure Verb parameters").click();
    harness.run();
    assert_eq!(configured(&harness.ctx), None, "a second click closes the dialog");
}

/// A clip host on the ARA tab opens its Configure dialog too, and switching back to the track's
/// Devices closes it because the host is no longer shown.
#[test]
fn a_clip_hosts_configure_button_opens_its_dialog() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = with_plugin();
    project.channels[0].devices[0].clip_host = true;
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let host = chain.hosts.iter().find(|d| d.name == "Verb").cloned().expect("the clip host");
    let detail = Detail::Devices(chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 300.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let mut places = Vec::new();
            show_row(ui, &detail, &[], actions, &mut places);
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("ARA tab").click();
    harness.run();
    harness.run();
    harness.get_by_label("Configure Verb parameters").click();
    harness.run();
    assert_eq!(configured(&harness.ctx), Some((TrackId(1), host.at.clone(), host.id)));
    assert!(configure_device(&harness.ctx, &detail).is_some(), "the ARA tab shows the clip host");
    harness.get_by_label("Devices tab").click();
    harness.run();
    harness.run();
    assert!(configure_device(&harness.ctx, &detail).is_none(), "the host is hidden on the Devices tab");
    assert_eq!(configured(&harness.ctx), None, "the dialog closes");
}

/// A device that moves into the configured device's place is not taken for it: the dialog closes
/// rather than changing the next plug-in's parameters.
#[test]
fn a_configured_device_is_not_a_different_one_moved_into_its_place() {
    let mut project = with_plugin();
    for name in ["Delay", "Chorus"] {
        project.channels[0].devices.push(Device::new(name, DeviceKind::Vst3 { id: name.into() }));
    }
    project.assign_ids().unwrap();
    let build = |project: &Project| {
        let Detail::Devices(chain) = build_with(
            project,
            Some(TrackId(1)),
            None,
            &mut |_, _| Some(listing(PluginStatus::Running)),
            crate::detail::device_widgets::Lists::default(),
        ) else {
            panic!()
        };
        chain
    };
    let chain = build(&project);
    let target = chain.devices[1].clone();
    let ctx = egui::Context::default();
    open_configure(&ctx, TrackId(1), target.at.clone(), target.id);
    // Removing the device above moves the target up; another plug-in takes its old place.
    project.channels[0].devices.remove(0);
    let chain = build(&project);
    assert_eq!(chain.devices[1].name, "Chorus", "the next plug-in took the old place");
    assert!(
        configure_device(&ctx, &Detail::Devices(chain)).is_none(),
        "the dialog closes instead of configuring the plug-in that moved into the place"
    );
    assert_eq!(configured(&ctx), None, "and its target is cleared");
}

/// A plug-in's button is painted in its panel's scope, in a row and stacked: a panel that hides
/// its overflow cuts it at its padding box, as it does the rest of what it holds (#1336).
#[test]
fn a_plug_in_s_button_is_cut_by_its_panel_s_overflow() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report(PluginStatus::Running, false)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let detail = Detail::Devices(chain);
    crate::kit::native_css::set_user_sheet(Some("device { overflow: hidden; border-width: 3px; }".into()));
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 260.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &[], actions, &mut places);
                } else {
                    show_row(ui, &detail, &[], actions, &mut places);
                }
            },
            Vec::new(),
        );
        harness.run_steps(3);
        let button = harness.get_by_label("Open editor Verb").rect();
        let panel = harness.get_by_label("Device Verb").rect().shrink(3.0);
        let clips: Vec<_> = harness
            .output()
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect == button))
            .map(|s| s.clip_rect)
            .collect();
        assert!(!clips.is_empty(), "stacked {stacked}: the button is painted");
        assert!(
            clips.iter().all(|clip| panel.contains_rect(*clip)),
            "stacked {stacked}: cut at the panel's padding box {panel:?}: {clips:?}"
        );
    }
    crate::kit::native_css::set_user_sheet(None);
}

/// A selected device's outline runs along its panel's edge, round its border box, as it did
/// before panels had padding, and a panel that hides its overflow does not cut it (#1336).
#[test]
fn a_selected_device_s_outline_runs_along_its_panel_s_edge() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report(PluginStatus::Running, false)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let at = chain.devices.iter().find(|d| d.name == "Verb").map(|d| d.at.clone()).expect("the plug-in");
    let selected = [(TrackId(1), at)];
    let detail = Detail::Devices(chain);
    crate::kit::native_css::set_user_sheet(Some(
        "device { padding: 10px; border-width: 2px; overflow: hidden; }".into(),
    ));
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &selected, actions, &mut places);
                } else {
                    show_row(ui, &detail, &selected, actions, &mut places);
                }
            },
            Vec::new(),
        );
        harness.run_steps(3);
        let panel = harness.get_by_label("Device Verb").rect();
        let outline = harness.output().shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.stroke.color == crate::kit::theme::studio("selection") && r.stroke.width > 0.0 =>
            {
                Some((r.rect, s.clip_rect))
            }
            _ => None,
        });
        let (rect, clip) = outline.unwrap_or_else(|| panic!("stacked {stacked}: the selected device's outline"));
        assert_eq!(rect, panel, "stacked {stacked}: along the panel's edge");
        assert!(clip.contains_rect(panel), "stacked {stacked}: not cut at the padding box: {clip:?}");
    }
    crate::kit::native_css::set_user_sheet(None);
}

/// A device group's panel lays out inside its `device` border and padding, in a row and stacked,
/// as a device's panel does: its header and its rows sit in its content box, the panel grows by
/// them, and its selection outline still runs along its edge (#1477).
#[test]
fn a_group_s_panel_lays_out_inside_its_border_and_padding() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use suhina_engine::model::{Branch, Channel, ChannelId, Device, DeviceGroup, Track};
    let mut project = Project::default();
    project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
    let mut channel = Channel::new(ChannelId(1), "T");
    channel.devices = vec![Device::group("G", DeviceGroup::with_branches(vec![Branch::new("B")]))];
    project.channels.push(channel);
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!("the track's devices") };
    let selected = [(TrackId(1), chain.devices[0].at.clone())];
    let detail = Detail::Devices(chain);
    let panel_of = |sheet: Option<&str>, stacked: bool| {
        crate::kit::native_css::set_user_sheet(sheet.map(Into::into));
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &selected, actions, &mut places);
                } else {
                    show_row(ui, &detail, &selected, actions, &mut places);
                }
            },
            Vec::new(),
        );
        harness.run_steps(3);
        let panel = harness.get_by_label("Device G").rect();
        let inner: Vec<Rect> = ["Bypass G", "Remove G", "Show branch B", "Add a branch to G"]
            .into_iter()
            .map(|label| harness.get_by_label(label).rect())
            .collect();
        let outline = harness.output().shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.stroke.color == crate::kit::theme::studio("selection") && r.stroke.width > 0.0 =>
            {
                Some(r.rect)
            }
            _ => None,
        });
        crate::kit::native_css::set_user_sheet(None);
        (panel, inner, outline)
    };
    for stacked in [false, true] {
        let (plain, plain_inner, _) = panel_of(None, stacked);
        let (panel, inner, outline) =
            panel_of(Some("device[kind=\"group\"] { padding: 10px; border-width: 2px; }"), stacked);
        let content = panel.shrink(12.0);
        for rect in &inner {
            assert!(content.contains_rect(*rect), "stacked {stacked}: {rect:?} inside the content box {content:?}");
        }
        // The header's switch and the last row move in by the border and padding.
        assert_eq!(inner[0].min - plain_inner[0].min, Vec2::splat(12.0), "stacked {stacked}: the switch");
        assert_eq!(inner[3].left() - plain_inner[3].left(), 12.0, "stacked {stacked}: + Branch");
        // The panel grows by them: taller stacked, wider in a row (where the row's height is the
        // tallest panel's or the row's own).
        if stacked {
            assert_eq!(panel.height() - plain.height(), 24.0, "stacked: taller by the insets");
        } else {
            assert_eq!(panel.width() - plain.width(), 24.0, "row: wider by the insets");
            assert!(panel.height() >= inner[3].bottom() - panel.top() + 12.0, "row: room for the last row");
        }
        assert_eq!(outline, Some(panel), "stacked {stacked}: the outline runs along the panel's edge");
    }
}

fn with_plugin() -> Project {
    let mut project = demo_project();
    project.channels[0]
        .devices
        .push(Device { state: Some(vec![1, 2].into()), ..Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }) });
    project
}

#[test]
fn a_plug_in_shows_where_it_stands_and_what_its_button_does() {
    let project = with_plugin();
    let shown = |status: Option<PluginStatus>, open: bool| {
        let Detail::Devices(chain) = build_with(
            &project,
            Some(TrackId(1)),
            None,
            &mut |_, _| status.clone().map(|s| report(s, open)),
            crate::detail::device_widgets::Lists::default(),
        ) else {
            panic!()
        };
        chain.devices[0].plugin.clone().unwrap()
    };
    let running = shown(Some(PluginStatus::Running), false);
    assert_eq!((running.state, running.line.as_str()), (PluginState::Running, "Verb by Vendor"));
    assert_eq!(running.button(), Some(("Open editor", "device.openEditor")));
    assert_eq!(shown(Some(PluginStatus::Running), true).button(), Some(("Close editor", "device.closeEditor")));
    let crashed = shown(Some(PluginStatus::Crashed("its host process exited".into())), false);
    assert_eq!(crashed.button(), Some(("Restart", "device.restart")));
    assert!(crashed.line.contains("exited"));
    let missing = shown(Some(PluginStatus::Missing), false);
    assert_eq!((missing.state, missing.button()), (PluginState::Missing, None));
    assert_eq!(shown(Some(PluginStatus::Loading), false).button(), None);
    // Not playing: nothing runs, nothing to press.
    let stopped = shown(None, false);
    assert_eq!((stopped.state, stopped.button()), (PluginState::Stopped, None));
    // A built-in effect or instrument has no plug-in part.
    let Detail::Devices(chain) = build(&demo_project(), Some(TrackId(1)), None) else { panic!() };
    assert!(chain.devices.iter().all(|d| d.plugin.is_none()));
}

#[test]
fn a_faust_device_opens_its_source_from_the_panel() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0]
        .devices
        .push(Device { instrument: true, ..Device::new("Synth", DeviceKind::Faust { path: "/tmp/synth.dsp".into() }) });
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report(PluginStatus::Running, false)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    assert!(chain.devices.last().is_some_and(|device| device.faust));
    let detail = Detail::Devices(chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 200.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            show_stack(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Edit source Synth").click();
    harness.run();
    assert_eq!(harness.state()[0].id, "ui.editFaustSource");
    assert_eq!(harness.state()[0].params, json!({ "track": 1, "device": 0 }));
}

#[test]
fn a_clips_ara_editor_lands_in_the_clip_view_or_offers_to_open() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let chain_with = |report: PluginReport| {
        let Detail::Devices(chain) = build_with(
            &project,
            Some(TrackId(1)),
            None,
            &mut |_, _| Some(report.clone()),
            crate::detail::device_widgets::Lists::default(),
        ) else {
            panic!()
        };
        chain
    };
    let bound = PluginReport { ara: true, ..report(PluginStatus::Running, false) };
    assert!(chain_with(bound.clone()).devices[0].plugin.as_ref().unwrap().ara);
    // Embedded: it lands at the area's corner, the whole of it showing.
    let embedded =
        chain_with(PluginReport { editor_embedded: Some((300, 200)), ..report(PluginStatus::Running, true) });
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
        |ui, (places, actions): &mut (Vec<EditorPlace>, Vec<Action>)| {
            places.clear();
            let area = ui.available_rect_before_wrap();
            show_ara_editor(ui, area, &embedded, 0, actions, places);
        },
        (Vec::new(), Vec::new()),
    );
    harness.run();
    let place = harness.state().0[0];
    assert_eq!((place.track, place.device), (TrackId(1), 0));
    assert_eq!((place.placement.clip_width, place.placement.clip_height), (300, 200));
    // Float above it takes it out to a window of its own.
    harness.get_by_label("Float Verb").click();
    harness.run();
    let float = &harness.state().1[0];
    assert_eq!((float.id, float.params.clone()), ("view.araFloat", json!({ "track": 1, "device": 0, "float": true })));
    // Closed: the area offers to open it, and the button opens that plug-in's editor.
    let closed = chain_with(bound);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let area = ui.available_rect_before_wrap();
            show_ara_editor(ui, area, &closed, 0, actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Open editor Verb").click();
    harness.run();
    assert_eq!(harness.state()[0].id, "device.openEditor");
    assert_eq!(harness.state()[0].params, json!({ "track": 1, "device": 0 }));
}

#[test]
fn an_embedded_editor_takes_its_room_and_says_where_it_lands() {
    use egui_kittest::Harness;
    let project = with_plugin();
    let embedded = PluginReport { editor_embedded: Some((300, 200)), ..report(PluginStatus::Running, true) };
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(embedded.clone()),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    assert_eq!(chain.devices[0].plugin.as_ref().unwrap().embedded, Some((300, 200)));
    let detail = Detail::Devices(chain);
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
            |ui, places: &mut Vec<EditorPlace>| {
                places.clear();
                let mut actions = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &[], &mut actions, places);
                } else {
                    show_row(ui, &detail, &[], &mut actions, places);
                }
            },
            Vec::new(),
        );
        harness.run();
        let places = harness.state();
        assert_eq!(places.len(), 1, "stacked {stacked}");
        let place = places[0];
        assert_eq!((place.track, place.device), (TrackId(1), 0));
        // Under the plug-in's line and button (past the harness's own margin), the whole
        // editor showing (at 1 pixel a point).
        let p = place.placement;
        let margin = p.y - EDITOR_TOP as i32;
        assert!(margin >= 0, "stacked {stacked}: {p:?}");
        assert_eq!((p.x, p.clip_x, p.clip_y), (PAD as i32 + margin, p.x, p.y), "stacked {stacked}");
        assert_eq!((p.clip_width, p.clip_height), (300, 200), "stacked {stacked}");
    }
    // A panel too short for it shows what fits; one with no room hides it.
    let margin = {
        let mut probe = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 300.0)).build_ui_state(
            |ui, places: &mut Vec<EditorPlace>| {
                places.clear();
                show_row(ui, &detail, &[], &mut Vec::new(), places);
            },
            Vec::new(),
        );
        probe.run();
        probe.state()[0].placement.y as f32 - EDITOR_TOP
    };
    let mut short = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(egui::vec2(600.0, EDITOR_TOP + 50.0 + margin * 2.0))
        .build_ui_state(
            |ui, places: &mut Vec<EditorPlace>| {
                places.clear();
                show_row(ui, &detail, &[], &mut Vec::new(), places);
            },
            Vec::new(),
        );
    short.run();
    assert_eq!((short.state()[0].placement.clip_width, short.state()[0].placement.clip_height), (300, 50));
    let mut none = Harness::builder()
        .allow_missing_glyphs()
        .allow_missing_glyphs()
        .with_size(egui::vec2(600.0, EDITOR_TOP - 1.0 + margin * 2.0))
        .build_ui_state(
            |ui, places: &mut Vec<EditorPlace>| {
                places.clear();
                show_row(ui, &detail, &[], &mut Vec::new(), places);
            },
            Vec::new(),
        );
    none.run();
    assert_eq!(none.state()[0].placement, Placement::HIDDEN);
}

#[test]
fn the_editor_button_asks_for_the_device_command() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let project = with_plugin();
    let Detail::Devices(chain) = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report(PluginStatus::Running, false)),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let detail = Detail::Devices(chain);
    for stacked in [false, true] {
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, 200.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let mut places = Vec::new();
                if stacked {
                    show_stack(ui, &detail, &[], actions, &mut places);
                } else {
                    show_row(ui, &detail, &[], actions, &mut places);
                }
                assert!(places.is_empty());
            },
            Vec::new(),
        );
        harness.get_by_label("Open editor Verb").click();
        harness.run();
        let actions = harness.state();
        assert_eq!(actions.len(), 1, "stacked {stacked}");
        assert_eq!(actions[0].id, "device.openEditor");
        assert_eq!(actions[0].params, json!({ "track": 1, "device": 0 }));
    }
}

#[test]
fn a_theme_lays_a_generated_list_side_by_side() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    let (theme, _) = crate::kit::theme::from_css(
        "device { grid-template-columns: repeat(3, 1fr); } device-control { height: 48px; }",
    );
    crate::kit::skin::configure(&theme.skin);
    let cells = parameter_layout(&graph.parameters, 300.0, f32::INFINITY, &[]);
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    let lefts: Vec<f32> = cells.iter().take(4).map(|c| c.left()).collect();
    assert_eq!(lefts, [0.0, 100.0, 200.0, 0.0], "three to a line, then the next line");
    assert!(cells[0].height() >= 48.0 && cells[3].top() >= 48.0, "{cells:?}");
}

#[test]
fn stock_value_text_drops_the_minus_of_a_negative_that_rounds_to_zero() {
    let mut parameter = GraphParameter {
        text: String::new(),
        default: 0.0,
        control: suhina_device_sdk::ParameterControl::Knob,
        unit: "dB".into(),
        id: "gain".into(),
        name: "Gain".into(),
        min: -1.0,
        max: 1.0,
        value: 0.0,
        ui: suhina_device_sdk::ParameterUi::default(),
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    };
    parameter.ui.decimals = 2;
    assert_eq!(super::parameters::value_text(&parameter, -0.004), "0.00 dB");
    assert_eq!(super::parameters::value_text(&parameter, -0.014), "-0.01 dB");
}

#[test]
fn an_embedded_editor_hides_the_list_so_the_list_takes_no_room() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(mut chain) = generated_list_detail(&project) else { panic!() };
    let Detail::Devices(plugin) = build_with(
        &with_plugin(),
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(PluginReport { editor_embedded: Some((300, 200)), ..report(PluginStatus::Running, true) }),
        crate::detail::device_widgets::Lists::default(),
    ) else {
        panic!()
    };
    let device = &mut chain.devices[0];
    let graph = device.graph.clone().unwrap();
    assert!(list_right(device, &graph) > COMPACT_WIDTH, "two columns");
    device.plugin = plugin.devices[0].plugin.clone();
    assert_eq!(list_right(device, &graph), 0.0);
}

#[test]
fn a_long_list_shows_its_first_two_columns() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    // Utility's list fills two columns of this height, so nothing is left out.
    assert_eq!(list_fit(&graph.parameters, COMPACT_HEIGHT), None);
    // Three rows a column: the rest wait behind the chevron.
    let row = parameter_height(&graph.parameters[0]);
    let fit = list_fit(&graph.parameters, row * 3.0).unwrap();
    assert!((1..graph.parameters.len()).contains(&fit), "{fit}");
    let cells = parameter_layout(&graph.parameters, COMPACT_WIDTH, row * 3.0, &[]);
    assert!(cells[..fit].iter().all(|c| c.left() < COMPACT_WIDTH * 2.0), "{cells:?}");
    assert!(cells[fit].left() >= COMPACT_WIDTH * 2.0, "{cells:?}");
}

#[test]
fn a_tall_list_stays_in_two_columns() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let graph = chain.devices[0].graph.as_ref().unwrap();
    let mut parameters = graph.parameters.clone();
    for _ in 0..5 {
        parameters.extend_from_slice(&graph.parameters);
    }
    let cells = parameter_layout(&parameters, COMPACT_WIDTH, tall_list_height(&parameters), &[]);
    assert!(cells.iter().all(|c| c.left() < COMPACT_WIDTH * 2.0), "{cells:?}");
    assert!(cells.iter().any(|c| c.left() >= COMPACT_WIDTH), "{cells:?}");
}

#[test]
fn columns_get_room_between_them_as_many_as_there_are() {
    let cell = |left: f32| Rect::from_min_size(Pos2::new(left, 0.0), Vec2::new(100.0, 20.0));
    let mut cells = [cell(0.0), cell(100.0), cell(200.0), cell(200.0)];
    let lines = spread_columns(&mut cells, 100.0);
    let lefts: Vec<f32> = cells.iter().map(|c| c.left()).collect();
    assert_eq!(lefts, [0.0, 100.0 + LIST_GAP, 200.0 + LIST_GAP * 2.0, 200.0 + LIST_GAP * 2.0]);
    assert_eq!(lines, [100.0 + LIST_GAP / 2.0, 200.0 + LIST_GAP * 1.5]);
    // Each line stands between the end of a column and the start of the next.
    assert!(cells[0].right() < lines[0] && lines[0] < cells[1].left());
    assert!(cells[1].right() < lines[1] && lines[1] < cells[2].left());
}

#[test]
fn a_theme_s_cells_in_one_column_stay_together() {
    // Three cells to a 300 point column: no room and no line between them.
    let cell = |left: f32| Rect::from_min_size(Pos2::new(left, 0.0), Vec2::new(100.0, 48.0));
    let mut cells = [cell(0.0), cell(100.0), cell(200.0), cell(0.0)];
    let before = cells;
    assert!(spread_columns(&mut cells, 300.0).is_empty());
    assert_eq!(cells, before);
}

#[test]
fn a_list_with_a_canvas_or_placed_cells_keeps_its_positions() {
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))];
    let Detail::Devices(chain) = generated_list_detail(&project) else { panic!() };
    let mut graph = chain.devices[0].graph.clone().unwrap();
    assert!(list_spreads(&graph));
    // Two columns: the panel is as wide as them and the room between them.
    assert_eq!(list_right(&chain.devices[0], &graph), COMPACT_WIDTH * 2.0 + LIST_GAP);
    graph.parameters[0].ui.position = Some([0.0, 0.0]);
    assert!(!list_spreads(&graph));
    assert!(list_spreads(&chain.devices[0].graph.clone().unwrap()));
}

#[test]
fn host_values_reach_devices_inside_groups_with_or_without_live_values() {
    use super::{Detail, DeviceAt, DeviceBox, build, give_host_values};
    use suhina_engine::model::{Branch, Channel, ChannelId, Device, DeviceGroup, DeviceKind, Project, Track, TrackId};
    let multiband = || Device::new("Multiband", DeviceKind::Builtin("multiband".into()));
    let mut project = Project::default();
    project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
    let mut channel = Channel::new(ChannelId(1), "T");
    let branch = Branch { devices: vec![multiband()], ..Branch::new("B") };
    channel.devices = vec![multiband(), Device::group("G", DeviceGroup::with_branches(vec![branch]))];
    project.channels.push(channel);
    let Detail::Devices(mut chain) = build(&project, Some(TrackId(1)), None) else {
        panic!("the track's devices");
    };
    let top = DeviceAt::at(0);
    let inner = DeviceAt(vec![1, 0, 0]);
    let value = |devices: &[DeviceBox], at: &DeviceAt, id: &str| {
        let device = if *at == top {
            &devices[0]
        } else {
            &devices[1].group.as_ref().expect("the group").branches[0].devices[0]
        };
        let graph = device.graph.as_ref().expect("its panel");
        graph.parameters.iter().rfind(|p| p.id == id).map(|p| p.value)
    };

    // No player: the panel still knows it is open, and nothing is live.
    assert!(!give_host_values(&mut chain.devices, Some(&inner), &|_| 0, &mut |_| None));
    assert_eq!(value(&chain.devices, &inner, suhina_device_sdk::ui::EXPANDED_ID), Some(1.0));
    assert_eq!(value(&chain.devices, &top, suhina_device_sdk::ui::EXPANDED_ID), Some(0.0));
    assert_eq!(value(&chain.devices, &inner, "#r0"), None);

    // A player whose monitor holds the device inside the group's values.
    let live = give_host_values(&mut chain.devices, None, &|_| 0, &mut |at| {
        (*at == inner).then_some([-3.0; suhina_device_api::MAX_READOUTS])
    });
    assert!(live);
    assert_eq!(value(&chain.devices, &inner, "#r0"), Some(-3.0));
    assert_eq!(value(&chain.devices, &top, "#r0"), None);
}

/// The demo's Beat B shown as an audio clip with `panel`, gain `db`, transpose `transpose`, and
/// its start marker at 1 beat.
fn audio_detail(panel: AudioPanel, db: f64, transpose: f64) -> (Detail, ClipId) {
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let Detail::Clip(mut info, chain) =
        build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)))
    else {
        panic!("expected the clip")
    };
    info.audio = true;
    info.gain_db = Some(db);
    info.transpose = transpose;
    info.warped = true;
    info.markers = (1.0, 5.0);
    info.looping = false;
    info.loop_range = None;
    info.panel = Some(AudioPanel { clip: beat_b, ..panel });
    (Detail::Clip(info, chain), beat_b)
}

fn panel_harness(detail: Detail) -> egui_kittest::Harness<'static, Vec<Action>> {
    panel_harness_tall(detail, 260.0)
}

/// [`panel_harness`] in a window `height` points tall.
fn panel_harness_tall(detail: Detail, height: f32) -> egui_kittest::Harness<'static, Vec<Action>> {
    egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1000.0, height))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        )
}

/// Two presses at `at` close together: a double-click. It waits first, as a person would, so a
/// click just before does not make it a triple click.
/// One click at `at`, well after any earlier one (so it is no double-click).
fn click(harness: &mut egui_kittest::Harness<'static, Vec<Action>>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run();
    for _ in 0..40 {
        harness.step();
    }
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
}

fn double_click(harness: &mut egui_kittest::Harness<'static, Vec<Action>>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run();
    for _ in 0..40 {
        harness.step();
    }
    for _ in 0..2 {
        harness.hover_at(at);
        harness.drag_at(at);
        harness.drop_at(at);
        harness.step();
    }
    harness.run();
}

/// The Gain group's fader: dragged up it raises the gain in one command when let go; a
/// double-click puts it at 0 dB (`docs/spec/clip-panel.md` › Groups).
#[test]
fn the_gain_fader_drags_and_resets() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let (detail, beat_b) = audio_detail(AudioPanel::default(), -6.0, 0.0);
    let mut harness = panel_harness(detail);
    let fader = harness.get_by_label("Gain fader: -6.0 dB");
    assert_eq!(fader.accesskit_node().role(), egui::accesskit::Role::Slider);
    let at = fader.rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    for dy in [5.0, 10.0, 20.0] {
        harness.hover_at(at - egui::vec2(0.0, dy));
        harness.run();
    }
    assert!(!harness.state().is_empty(), "the gain follows while it is dragged");
    harness.drop_at(at - egui::vec2(0.0, 20.0));
    harness.run();
    let actions = std::mem::take(harness.state_mut());
    assert!(actions.len() >= 2, "{actions:?}");
    assert!(actions.iter().all(|a| a.id == "clip.setGain" && a.params["clip"] == json!(beat_b.0)));
    // One undo step: every call of the drag carries its gesture.
    assert!(actions.iter().all(|a| a.params["gesture"] == json!("clip-panel")), "{actions:?}");
    let last = actions.last().and_then(|a| a.params["db"].as_f64());
    assert!(last.is_some_and(|db| db > -6.0), "{last:?}");
    double_click(&mut harness, at);
    let reset = harness.state().last().map(|a| a.params["db"].clone());
    assert_eq!(reset, Some(json!(0.0)));
}

/// The clip's Gain, clicked, takes the keys as the tempo does: a number typed over it and Enter
/// set it, no text field opens, and a double-click puts it back at 0 dB.
#[test]
fn the_gain_field_is_typed_over_and_a_double_click_zeroes_it() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), -4.0, 0.0);
    let mut harness = panel_harness(detail);
    let field = harness.get_by_label("Gain: -4.0 dB").rect().center();
    click(&mut harness, field);
    assert!(harness.query_by_label("Gain value").is_none(), "no text field opens");
    harness.input_mut().events.push(egui::Event::Text("-10".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let gains = |actions: &[Action]| -> Vec<f64> {
        actions.iter().filter(|a| a.id == "clip.setGain").filter_map(|a| a.params["db"].as_f64()).collect()
    };
    assert_eq!(gains(harness.state()), [-10.0]);
    double_click(&mut harness, field);
    assert_eq!(gains(harness.state()).last().copied(), Some(0.0), "a double-click zeroes it");
}

/// The Pitch group's knob moves whole semitones and keeps the cents; the Cents field typed after
/// a double-click keeps the semitones.
#[test]
fn the_pitch_knob_and_the_cents_field_set_the_transpose() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 2.25);
    let mut harness = panel_harness(detail);
    let at = harness.get_by_label("Pitch: +2 st").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    harness.hover_at(at - egui::vec2(0.0, 6.0));
    harness.run();
    harness.hover_at(at - egui::vec2(0.0, 12.0));
    harness.run();
    harness.drop_at(at - egui::vec2(0.0, 12.0));
    harness.run();
    let actions = std::mem::take(harness.state_mut());
    assert!(actions.iter().all(|a| a.id == "clip.setAudio"));
    // Up by whole semitones (a quarter semitone a point, counted once the drag has started past
    // egui's threshold), the 25 cents kept.
    let last = actions.last().and_then(|a| a.params["transpose"].as_f64()).unwrap_or(0.0);
    assert!(last > 2.25 && ((last - 0.25) - (last - 0.25).round()).abs() < 1e-9, "{last}");
    // A double-click puts the cents at 0; a number typed over the field and Enter sets them.
    let cents = harness.get_by_label("Cents: +25").rect().center();
    double_click(&mut harness, cents);
    let reset = harness.state().last().map(|a| a.params["transpose"].clone());
    assert_eq!(reset, Some(json!(2.0)), "the cents at 0, the semitones kept");
    harness.input_mut().events.push(egui::Event::Text("-10".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let typed = harness.state().last().map(|a| a.params["transpose"].clone());
    assert_eq!(typed, Some(json!(1.9)), "2 semitones less 10 cents");
}

/// The Pitch knob, clicked, steps a semitone with an arrow key and an octave with Shift, the
/// cents kept; so does the Semitones field, opened by its click. Each key starts from +2: the
/// harness sends the actions but does not apply them to the panel.
#[test]
fn shift_and_an_arrow_move_the_pitch_by_an_octave() {
    use egui_kittest::kittest::Queryable;
    for label in ["Pitch: +2 st", "Semitones: +2"] {
        for (modifiers, key, wanted) in
            [(egui::Modifiers::NONE, egui::Key::ArrowUp, 3.25), (egui::Modifiers::SHIFT, egui::Key::ArrowDown, -9.75)]
        {
            let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 2.25);
            let mut harness = panel_harness(detail);
            harness.get_by_label(label).click();
            harness.run();
            harness.state_mut().clear();
            harness.key_press_modifiers(modifiers, key);
            harness.run();
            let transpose = harness.state().last().and_then(|a| a.params["transpose"].as_f64());
            assert_eq!(transpose, Some(wanted), "{label}: {modifiers:?} {key:?} from +2");
        }
    }
}

/// A number typed into the Pitch knob shows on the Semitones field under it, not over the knob,
/// which stays in sight; Enter sets it.
#[test]
fn a_number_typed_into_the_pitch_knob_shows_on_the_semitones_field() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 2.0);
    let mut harness = panel_harness(detail);
    let knob = harness.get_by_label("Pitch: +2 st").rect();
    let semitones = harness.get_by_label("Semitones: +2").rect();
    harness.get_by_label("Pitch: +2 st").click();
    harness.run();
    harness.input_mut().events.push(egui::Event::Text("17".into()));
    harness.run();
    let shown: Vec<Pos2> = harness
        .output()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "17" => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(semitones.contains(shown[0]), "{shown:?} on the Semitones field {semitones:?}");
    assert!(!knob.contains(shown[0]), "{shown:?} not on the knob {knob:?}");
    harness.key_press(egui::Key::Enter);
    harness.run();
    let transpose = harness.state().last().and_then(|a| a.params["transpose"].as_f64());
    assert_eq!(transpose, Some(17.0));
}

/// The Semitones field, clicked, takes the keys as the control bar's tempo does: the arrows step
/// it from the value as applied (the harness never applies a step, so each Up from +2 sends +3),
/// and a number typed over it and Enter set it.
#[test]
fn the_open_semitones_field_steps_from_the_applied_value() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 2.25);
    let mut harness = panel_harness(detail);
    harness.get_by_label("Semitones: +2").click();
    harness.run();
    harness.state_mut().clear();
    for _ in 0..2 {
        harness.key_press(egui::Key::ArrowUp);
        harness.run();
    }
    let sent: Vec<f64> = harness.state().iter().filter_map(|a| a.params["transpose"].as_f64()).collect();
    assert_eq!(sent, [3.25, 3.25], "each step from the applied +2");

    harness.state_mut().clear();
    assert!(harness.query_by_label("Semitones value").is_none(), "no text field opens");
    harness.input_mut().events.push(egui::Event::Text("7".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let sent = harness.state().last().and_then(|a| a.params["transpose"].as_f64());
    assert_eq!(sent, Some(7.25), "7 typed, the cents kept");
}

/// With each step applied to the clip as the window applies it, repeated Shift+Up in the open
/// Semitones field adds exactly an octave each time on a fractional transpose: -0.5 (-1 st and
/// +50 ct), then 11.5, then 23.5, the cents kept.
#[test]
fn shift_up_in_the_open_semitones_field_adds_an_octave_each_time_on_a_fractional_transpose() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, -0.5);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1000.0, 260.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            |ui, (detail, actions): &mut (Detail, Vec<Action>)| {
                // The last transpose sent is the clip's, as the project would have it.
                let sent = actions.iter().rev().find_map(|a| a.params["transpose"].as_f64());
                if let (Some(transpose), Detail::Clip(info, _)) = (sent, &mut *detail) {
                    info.transpose = transpose;
                }
                show_row(ui, detail, &[], actions, &mut Vec::new());
            },
            (detail, Vec::new()),
        );
    // -0.5 shows as -1 semitone and +50 cents.
    harness.get_by_label("Semitones: -1").click();
    harness.run();
    for wanted in [11.5, 23.5] {
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowUp);
        harness.run();
        let sent = harness.state().1.iter().rev().find_map(|a| a.params["transpose"].as_f64());
        assert_eq!(sent, Some(wanted));
    }
}

/// The Cents field dragged past +50 goes on into the next semitones, and dragged down past -50
/// into the ones under, smoothly: each value sent applied as the window applies it, every frame
/// moves on from the last, never stuck at a semitone's edge and never jumping a semitone a frame.
#[test]
fn the_cents_field_drags_smoothly_across_semitones() {
    use egui_kittest::kittest::Queryable;
    for (way, beyond) in [(-1.0_f32, 1.0), (1.0, -1.0)] {
        let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 0.0);
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(1000.0, 260.0))
            .with_step_dt(1.0 / 60.0)
            .with_max_steps(60)
            .build_ui_state(
                |ui, (detail, actions): &mut (Detail, Vec<Action>)| {
                    let sent = actions.iter().rev().find_map(|a| a.params["transpose"].as_f64());
                    if let (Some(transpose), Detail::Clip(info, _)) = (sent, &mut *detail) {
                        info.transpose = transpose;
                    }
                    show_row(ui, detail, &[], actions, &mut Vec::new());
                },
                (detail, Vec::new()),
            );
        harness.run();
        let at = harness.get_by_label("Cents: 0").rect().center();
        harness.hover_at(at);
        harness.step();
        harness.drag_at(at);
        harness.step();
        for step in 1..=40 {
            harness.hover_at(at + egui::vec2(0.0, way * step as f32 * 8.0));
            harness.step();
        }
        harness.drop_at(at + egui::vec2(0.0, way * 320.0));
        harness.step();
        harness.run();
        let sent: Vec<f64> = harness.state().1.iter().filter_map(|a| a.params["transpose"].as_f64()).collect();
        let last = sent.last().copied().unwrap_or(0.0);
        assert!(last * beyond > 1.0, "{way}: past a whole semitone: {sent:?}");
        let steps: Vec<f64> = sent.windows(2).map(|w| (w[1] - w[0]) * beyond).collect();
        assert!(steps.iter().all(|d| *d >= -1e-9 && *d < 0.5), "{way}: smooth, one way: {sent:?}");
    }
}

/// The tempo is typed over the field once clicked (no text field opens), halved and doubled, each
/// a `clip.setTempo` set by hand; Escape leaves a typed tempo unset.
#[test]
fn the_tempo_is_typed_halved_and_doubled() {
    use egui_kittest::kittest::Queryable;
    let panel = AudioPanel {
        tempo: Some(96.0),
        tempo_source: Some(suhina_engine::model::TempoSource::Name),
        ..AudioPanel::default()
    };
    let (detail, beat_b) = audio_detail(panel, 0.0, 0.0);
    let mut harness = panel_harness(detail);
    assert!(harness.query_by_label("Tempo: 96.000").is_some());
    harness.get_by_label("Halve the tempo").click();
    harness.run();
    harness.get_by_label("Double the tempo").click();
    harness.run();
    // One click takes the keys; the number is typed over the field.
    let field = harness.get_by_label("Tempo: 96.000").rect().center();
    click(&mut harness, field);
    assert!(harness.query_by_label("Tempo value").is_none(), "no text field opens");
    harness.input_mut().events.push(egui::Event::Text("124.5".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let sets: Vec<(f64, String)> = harness
        .state()
        .iter()
        .filter(|a| a.id == "clip.setTempo")
        .map(|a| (a.params["bpm"].as_f64().unwrap_or(0.0), a.params["source"].as_str().unwrap_or("").into()))
        .collect();
    assert_eq!(sets, [(48.0, "manual".into()), (192.0, "manual".into()), (124.5, "manual".into())]);
    assert!(harness.state().iter().all(|a| a.params["clip"] == json!(beat_b.0)));
    let before = harness.state().len();
    click(&mut harness, field);
    harness.input_mut().events.push(egui::Event::Text("80".into()));
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(harness.state().len(), before);
}

/// The tempo field, clicked, steps with the arrows, a whole BPM each, with no text field open.
#[test]
fn the_tempo_field_clicked_steps_with_the_arrows() {
    use egui_kittest::kittest::Queryable;
    let panel = AudioPanel {
        tempo: Some(96.0),
        tempo_source: Some(suhina_engine::model::TempoSource::Name),
        ..AudioPanel::default()
    };
    let (detail, _) = audio_detail(panel, 0.0, 0.0);
    let mut harness = panel_harness(detail);
    let field = harness.get_by_label("Tempo: 96.000").rect().center();
    click(&mut harness, field);
    assert!(harness.query_by_label("Tempo value").is_none(), "no text field opens");
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    let sets: Vec<f64> =
        harness.state().iter().filter(|a| a.id == "clip.setTempo").filter_map(|a| a.params["bpm"].as_f64()).collect();
    assert_eq!(sets, [97.0]);
}

/// Set beside a marker puts it at the playhead, as a beat of the clip's content, on a quarter beat.
#[test]
fn set_puts_a_marker_at_the_playhead() {
    use egui_kittest::kittest::Queryable;
    let panel = AudioPanel { playhead: Some(3.3), set_buttons: true, ..AudioPanel::default() };
    let (detail, _) = audio_detail(panel, 0.0, 0.0);
    let mut harness = panel_harness(detail);
    harness.get_by_label("Set Start marker to the playhead").click();
    harness.run();
    harness.get_by_label("Set End marker to the playhead").click();
    harness.run();
    let actions = harness.state();
    assert_eq!(actions[0].id, "clip.setStart");
    assert_eq!(actions[0].params["offset"], json!(3.25));
    assert_eq!(actions[1].id, "clip.setLength");
    assert_eq!(actions[1].params["length"], json!(2.25), "the end at 3.25, from the start marker at 1");
}

/// A slot's clip has no place on the arrangement's timeline: no Set buttons.
#[test]
fn a_slots_clip_has_no_set_buttons() {
    use egui_kittest::kittest::Queryable;
    let (Detail::Clip(mut info, chain), _) = audio_detail(AudioPanel::default(), 0.0, 0.0) else {
        panic!("expected the clip")
    };
    info.at = Some(ClipRef::Slot(TrackId(1), 0));
    let harness = panel_harness(Detail::Clip(info, chain));
    assert!(harness.query_by_label("Set Start marker to the playhead").is_none());
    assert!(harness.query_by_label("Start marker: 1.2.1").is_some());
}

/// The fields keep a gap between them: the column is no longer one gray box over its rows
/// (#1190). Start and End sit side by side, Warp over Mode.
#[test]
fn the_panels_fields_do_not_touch() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel { tempo: Some(120.0), ..AudioPanel::default() }, 0.0, 0.0);
    let harness = panel_harness(detail);
    let start = harness.get_by_label("Start marker: 1.2.1").rect();
    let end = harness.get_by_label("End marker: 2.2.1").rect();
    assert!(end.left() - start.right() >= 4.0, "{start:?} {end:?}");
    let warp = harness.get_by_label("Warp: On").rect();
    let mode = harness.get_by_label("Mode: Smooth").rect();
    assert!(mode.top() - warp.bottom() >= 4.0, "{warp:?} {mode:?}");
}

/// The scale: a switch, then its root and mode as lists under their fields. Off, the fields show
/// the scale the switch turns on (the default, C major); a pick turns the scale on with it.
#[test]
fn the_scale_is_switched_and_picked_from_lists_under_its_fields() {
    use egui_kittest::kittest::Queryable;
    let (detail, beat_b) = audio_detail(AudioPanel::default(), 0.0, 0.0);
    // Tall enough for the list to open under its field (with no room it opens over it).
    let mut harness = panel_harness_tall(detail, 600.0);
    assert!(harness.query_by_label("Scale switch: Off").is_some());
    let field = harness.get_by_label("Scale mode: Major").rect();
    harness.get_by_label("Scale mode: Major").click();
    harness.run();
    let minor = harness.get_by_label("Minor").rect();
    assert!(
        minor.top() >= field.bottom() && (minor.left() - field.left()).abs() < 80.0,
        "under its field: {minor:?} {field:?}"
    );
    harness.get_by_label("Minor").click();
    harness.run();
    harness.get_by_label("Scale root: C").click();
    harness.run();
    harness.get_by_label("F#").click();
    harness.run();
    harness.get_by_label("Scale switch: Off").click();
    harness.run();
    let actions = harness.state();
    assert_eq!(actions.len(), 3, "{actions:?}");
    let set = |i: usize| (actions[i].id, actions[i].params["root"].clone(), actions[i].params["mode"].clone());
    assert_eq!(set(0), ("clip.setScale", json!("C"), json!("minor")));
    assert_eq!(set(1), ("clip.setScale", json!("F#"), json!("major")));
    assert_eq!(set(2), ("clip.setScale", json!("C"), json!("major")), "the switch turns on the default");
    assert!(actions.iter().all(|a| a.params["clip"] == json!(beat_b.0)));
}

#[test]
fn a_transpose_splits_into_semitones_and_cents_and_the_fader_maps_both_ways() {
    assert_eq!(super::clip_panel::split_transpose(2.25), (2.0, 25.0));
    assert_eq!(super::clip_panel::split_transpose(-0.4), (-0.0, -40.0));
    // Half way reads as the lower semitone and +50, and a whole number as no cents, never "-0".
    use super::clip_panel::split_transpose as split;
    assert_eq!(split(0.5), (0.0, 50.0));
    assert_eq!(split(11.5), (11.0, 50.0));
    assert_eq!(split(0.51), (1.0, -49.0));
    assert_eq!(split(-0.5), (-1.0, 50.0));
    assert!(split(0.0).0.is_sign_positive() && split(-0.3).0.is_sign_positive(), "0, not -0");
    // What the fields compose splits back into the same fields, for every cent of a semitone.
    for st in [-3.0, 0.0, 7.0] {
        for ct in -49..=50 {
            let ct = f64::from(ct);
            assert_eq!(split(st + ct / 100.0), (st, ct), "{st} st {ct} ct");
        }
    }
    for db in [-70.0, -40.0, -24.0, -6.0, 0.0, 12.0, 24.0] {
        let back = super::clip_panel::fader_db(super::clip_panel::fader_position(db));
        assert!((back - db).abs() < 1e-9, "{db} {back}");
    }
    assert_eq!(super::clip_panel::fader_position(0.0), 0.5, "0 dB half-way");
    assert_eq!(super::clip_panel::fader_position(24.0), 1.0);
    assert_eq!(super::clip_panel::fader_position(-70.0), 0.0);
}

/// Markers read and type as bars, beats and sixteenths (4/4 here; 6/8 has three beats a bar).
#[test]
fn markers_are_bars_beats_and_sixteenths() {
    use super::clip_panel::{bars_parse, bars_text};
    assert_eq!(bars_text(0.0, 4.0, true), "1.1.1");
    assert_eq!(bars_text(9.25, 4.0, true), "3.2.2");
    assert_eq!(bars_text(196.65, 4.0, true), "50.1.3");
    assert_eq!(bars_text(4.5, 4.0, false), "1.0.2");
    assert_eq!(bars_text(3.0, 3.0, true), "2.1.1");
    assert_eq!(bars_parse("3.2.2", 4.0, true), Some(9.25));
    assert_eq!(bars_parse("3", 4.0, true), Some(8.0), "a bar alone is its start");
    assert_eq!(bars_parse("1.0.2", 4.0, false), Some(4.5));
    assert_eq!(bars_parse("x", 4.0, true), None);
}

/// A marker dragged by the beat number under the pointer moves by whole beats, following as it
/// goes, in one undo step, as the project's tempo field steps the place it was grabbed by.
#[test]
fn a_marker_is_dragged_by_the_place_under_the_pointer() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 0.0);
    let mut harness = panel_harness(detail);
    let field = harness.get_by_label("Start marker: 1.2.1").rect();
    // The text is right-aligned: "1.2.1", its beat the third character from the right.
    let width = 7.0;
    let at = egui::pos2(field.right() - 3.0 - width * 2.5, field.center().y);
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    for dy in [4.0, 8.0] {
        harness.hover_at(at - egui::vec2(0.0, dy));
        harness.run();
    }
    harness.drop_at(at - egui::vec2(0.0, 8.0));
    harness.run();
    let offsets: Vec<f64> = harness
        .state()
        .iter()
        .filter(|a| a.id == "clip.setStart")
        .filter_map(|a| a.params["offset"].as_f64())
        .collect();
    assert!(offsets.last().is_some_and(|o| (o - o.round()).abs() < 1e-9 && *o > 1.0), "whole beats: {offsets:?}");
}

/// A slot's clip opens the palette, as an arrangement clip's does: `clip.setColor` takes either.
#[test]
fn a_slots_clip_has_the_color_palette() {
    use egui_kittest::kittest::Queryable;
    let (Detail::Clip(mut info, chain), _) = audio_detail(AudioPanel::default(), 0.0, 0.0) else {
        panic!("expected the clip")
    };
    info.at = Some(ClipRef::Slot(TrackId(1), 0));
    let harness = panel_harness(Detail::Clip(info, chain));
    assert!(harness.query_by_label("Clip color").is_some(), "a slot's clip opens the palette too");
}

/// Semitones at the top and cents added stay in the transpose's range.
#[test]
fn the_transpose_stays_within_48_semitones() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel::default(), 0.0, 48.0);
    let mut harness = panel_harness(detail);
    let cents = harness.get_by_label("Cents: 0").rect().center();
    double_click(&mut harness, cents);
    harness.input_mut().events.push(egui::Event::Text("25".into()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let sent = harness.state().last().map(|a| a.params["transpose"].clone());
    assert!(sent.is_none() || sent == Some(json!(48.0)), "{sent:?}");
}

/// With the playhead outside the clip the Set buttons stay, grayed: a click sets nothing.
#[test]
fn set_buttons_stay_grayed_while_the_playhead_is_outside_the_clip() {
    use egui_kittest::kittest::Queryable;
    let (detail, _) = audio_detail(AudioPanel { set_buttons: true, ..AudioPanel::default() }, 0.0, 0.0);
    let mut harness = panel_harness(detail);
    harness.get_by_label("Set Start marker to the playhead").click();
    harness.run();
    assert!(harness.state().is_empty());
}

/// A MIDI clip's panel with its note tools, as the detail area shows it beside the piano roll:
/// the demo's Beat B (four notes), `scale` its scale, `stacked` the layout.
fn midi_harness(
    scale: Option<suhina_engine::model::Scale>,
    selected: &[usize],
    size: egui::Vec2,
    stacked: bool,
) -> egui_kittest::Harness<'static, (Vec<Action>, crate::detail::piano_roll::PianoRollState)> {
    let project = demo_project();
    let beat_b = project.arrangement.lanes[0].clips[1].id;
    let notes: Vec<Note> = project
        .content(project.arrangement.lanes[0].clips[1].content)
        .and_then(|c| {
            c.lanes.iter().find_map(|l| match &l.data {
                LaneData::Notes(notes) => Some(notes.to_vec()),
                LaneData::Audio(_) => None,
            })
        })
        .unwrap_or_default();
    let Detail::Clip(mut info, _) = build(&project, Some(TrackId(1)), Some(ClipRef::Arrangement(TrackId(1), beat_b)))
    else {
        panic!("expected the clip")
    };
    if let Some(panel) = info.panel.as_mut() {
        panel.scale = scale;
    }
    let selected: std::collections::BTreeSet<usize> = selected.iter().copied().collect();
    let address = json!({ "clip": beat_b.0 });
    egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(size)
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, (actions, state): &mut (Vec<Action>, crate::detail::piano_roll::PianoRollState)| {
                let tools = crate::detail::midi_tools::Tools {
                    address: &address,
                    notes: &notes,
                    selected: &selected,
                    length: 16.0,
                    bar_beats: 4.0,
                    nothing: false,
                };
                let midi = MidiTools { tools: &tools, state, show_tools: true };
                let editor = crate::kit::element::CLIP_EDITOR.enter();
                show_clip_column(ui, &editor, &info, stacked, Some(midi), actions);
            },
            (Vec::new(), crate::detail::piano_roll::PianoRollState::default()),
        )
}

/// The tools' tabs: the Notes tab's one-click tools, then the Transform tab's Humanise with its
/// settings in milliseconds, applied with a button that says to what
/// (#1214, #1222).
#[test]
fn the_midi_panels_tabs_run_the_note_tools() {
    use egui_kittest::kittest::Queryable;
    let mut harness = midi_harness(None, &[1, 2], egui::vec2(1000.0, 320.0), false);
    assert!(harness.query_by_label("Selection").is_some(), "the chip says what the tools act on");
    assert!(harness.query_by_label("2 of 4").is_some(), "and how many");
    // The figures are under the Clip part, the tools beside them.
    let scale = harness.get_by_label_contains("Scale mode: ").rect();
    let chip = harness.get_by_label("Selection").rect();
    let reverse = harness.get_by_label("Reverse").rect();
    assert!(chip.top() >= scale.bottom() && chip.right() <= reverse.left(), "{scale:?} {chip:?} {reverse:?}");
    harness.get_by_label("Reverse").click();
    harness.run();
    let reversed = harness.state().0.last().cloned();
    assert_eq!(reversed.as_ref().map(|a| a.id), Some("note.reverse"));
    assert_eq!(reversed.map(|a| a.params["notes"].clone()), Some(json!([1, 2])));
    harness.get_by_label("Transform tab").click();
    harness.run();
    assert!(harness.query_by_label("Reverse").is_none(), "the Notes tab's tools are away");
    assert!(harness.query_by_label_contains("Keep chords").is_none(), "Humanise has no chords setting");
    harness.get_by_label("Humanise 2 notes").click();
    harness.run();
    let humanise = harness.state().0.last().cloned();
    assert_eq!(humanise.as_ref().map(|a| a.id), Some("note.humanize"));
    let params = humanise.map(|a| a.params).unwrap_or_default();
    assert_eq!((&params["ms"], &params["velocity"]), (&json!(10.0), &json!(8.0)));
    assert!(params.get("chords").is_none(), "each note moves on its own: {params}");
    // Ramp velocity from the list: its own settings and its own command.
    harness.get_by_label("Transformation: Humanise").click();
    harness.run();
    harness.get_by_label("Ramp velocity").click();
    harness.run();
    assert!(harness.query_by_label("Ramp from: 20").is_some(), "{:?}", harness.state().1.transform);
    harness.get_by_label("Ramp 2 notes").click();
    harness.run();
    assert_eq!(harness.state().0.last().map(|a| a.id), Some("note.rampVelocity"));
}

/// Dragging Humanise's Timing changes the setting and leaves the panel where it is (#1214).
#[test]
fn dragging_humanises_timing_does_not_move_the_panel() {
    use egui_kittest::kittest::Queryable;
    let mut harness = midi_harness(None, &[], egui::vec2(1000.0, 260.0), false);
    harness.state_mut().1.tools_tab = crate::detail::midi_tools::ToolsTab::Transform;
    harness.run();
    let field = harness.get_by_label("Timing: 10 ms").rect();
    let apply = harness.get_by_label("Humanise clip").rect();
    harness.hover_at(field.center());
    harness.run();
    harness.drag_at(field.center());
    harness.run();
    for dy in [8.0, 16.0, 24.0] {
        harness.hover_at(field.center() - egui::vec2(0.0, dy));
        harness.run();
    }
    harness.drop_at(field.center() - egui::vec2(0.0, 24.0));
    harness.run();
    assert!(harness.state().1.tools.humanize_ms > 10.0, "dragged up, the timing grows");
    assert!(harness.state().0.is_empty(), "a setting is no command");
    assert_eq!(harness.get_by_label("Humanise clip").rect(), apply, "nothing moved");
}

/// Fit to scale fits to the clip's own scale: the command names no root or mode.
#[test]
fn fit_to_scale_uses_the_clips_scale() {
    use egui_kittest::kittest::Queryable;
    let scale = suhina_engine::model::Scale::new(2, suhina_engine::model::ScaleMode::Minor);
    let mut harness = midi_harness(scale, &[], egui::vec2(1000.0, 260.0), false);
    assert!(harness.query_by_label("Scale mode: Minor").is_some(), "the Clip part shows the scale");
    harness.get_by_label("Fit to scale").click();
    harness.run();
    let fit = harness.state().0.last().cloned();
    assert_eq!(fit.as_ref().map(|a| a.id), Some("note.fitToScale"));
    let params = fit.map(|a| a.params).unwrap_or_default();
    assert!(params.get("root").is_none() && params.get("scale").is_none(), "{params}");
}

/// Stacked, the tools part goes under the Clip part, the two not overlapping.
#[test]
fn a_stacked_midi_panel_puts_the_tools_under_the_clip_part() {
    use egui_kittest::kittest::Queryable;
    let harness = midi_harness(None, &[], egui::vec2(260.0, 700.0), true);
    let scale = harness.get_by_label("Scale mode: Major").rect();
    let head = harness.get_by_label("Whole clip").rect();
    assert!(head.top() >= scale.bottom(), "{scale:?} {head:?}");
    assert!(harness.query_by_label("Fit to scale").is_some());
}

/// The Swing row: following the project's swing, its slider sets the project's (every clip that
/// follows changes with it); the Global switch gives the clip its own (#1221).
#[test]
fn the_swing_row_sets_the_projects_swing_or_the_clips_own() {
    use egui_kittest::kittest::Queryable;
    let mut harness = midi_harness(None, &[], egui::vec2(1000.0, 320.0), false);
    assert!(harness.query_by_label("Use global swing: On").is_some(), "a clip follows the project's swing");
    let slider = harness.get_by_label("Swing (global): 0 %").rect();
    harness.hover_at(slider.center());
    harness.run();
    harness.drag_at(slider.center());
    harness.run();
    // Past egui's drag threshold, so it is a drag and not a click.
    for dx in [10.0, 20.0, 30.0] {
        harness.hover_at(slider.center() + egui::vec2(dx, 0.0));
        harness.run();
    }
    harness.drop_at(slider.center() + egui::vec2(30.0, 0.0));
    harness.run();
    let sets: Vec<Action> = harness.state().0.iter().filter(|a| a.id == "transport.setSwing").cloned().collect();
    assert!(!sets.is_empty(), "{:?}", harness.state().0);
    assert!(sets.iter().all(|a| a.params["amount"].as_f64().is_some_and(|v| v > 0.0)));
    assert!(sets.iter().all(|a| a.params.get("gesture").is_some()), "a drag is one gesture, one undo step");
    harness.get_by_label("Use global swing: On").click();
    harness.run();
    let last = harness.state().0.last().cloned();
    assert_eq!(last.as_ref().map(|a| a.id), Some("clip.setSwing"));
    assert_eq!(last.map(|a| a.params["global"].clone()), Some(json!(false)));
}

/// A plug-in's panel, a generated list and a canvas panel in one row are as tall as each other,
/// the tallest's height, never under a compact panel's (#1238).
#[test]
fn the_panels_in_a_row_are_one_height() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = with_plugin();
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    project.channels[0].devices.push(Device::new("EQ", DeviceKind::Builtin("eq".into())));
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(2400.0, 500.0)).build_ui(|ui| {
        show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
    });
    harness.run_steps(3);
    let heights: Vec<f32> = ["Verb", "Utility", "EQ"]
        .iter()
        .map(|name| harness.get_by_label(&format!("Device {name}")).rect().height())
        .collect();
    assert!(heights.iter().all(|h| (h - heights[0]).abs() < 0.5), "one height: {heights:?}");
    assert!(heights[0] >= device_row_height() - 0.5, "at least a compact panel's: {heights:?}");
}

/// Stacked lists each keep their own scroll, also when a device before them goes: the scroll is
/// the device's, not its place's (#826). Stacked, a list shows one column, and opened it scrolls
/// down.
#[test]
fn a_stacked_list_keeps_its_scroll_when_a_device_before_it_goes() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices = vec![Device::new("Pitch", DeviceKind::Builtin("pitch".into()))];
    for _ in 0..2 {
        project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    }
    let _ = project.assign_ids();
    let mut harness =
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(STACK_WIDTH, 700.0)).build_ui_state(
            |ui, detail: &mut Detail| {
                show_stack(ui, detail, &[], &mut Vec::new(), &mut Vec::new());
            },
            generated_list_detail(&project),
        );
    harness.run_steps(10);
    // Stacked, a list shows its first page; its chevron opens the rest down the column, where it
    // scrolls.
    for _ in 0..3 {
        let clicked = harness.query_all_by_label_contains("more parameters").next().map(|chevron| chevron.click());
        if clicked.is_some() {
            harness.run_steps(5);
        }
    }
    let gains = |harness: &Harness<'_, Detail>| {
        // Each Gain from the top of its own panel: the panels move up when one before them goes.
        let panels: Vec<f32> = harness.query_all_by_label("Device Utility").map(|n| n.rect().top()).collect();
        harness.query_all_by_label("Gain").zip(panels).map(|(n, top)| n.rect().top() - top).collect::<Vec<_>>()
    };
    let start = gains(&harness);
    // The second Utility's list, scrolled down.
    let second = harness.query_all_by_label("Device Utility").nth(1).unwrap().rect().center();
    harness.hover_at(second);
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -150.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run_steps(10);
    let scrolled = gains(&harness);
    assert!(
        scrolled[1] < start[1] - 10.0 && scrolled[0] == start[0],
        "only the second list scrolls: {start:?} {scrolled:?}"
    );
    // Pitch goes: the Utilities move up a place each and keep their own scroll.
    project.channels[0].devices.remove(0);
    *harness.state_mut() = generated_list_detail(&project);
    harness.hover_at(egui::pos2(1.0, 699.0));
    harness.run_steps(10);
    assert_eq!(gains(&harness), scrolled, "each list keeps its own scroll");
}

/// The fills a clip panel's switch paints under the theme `css`, on or off.
fn switch_fills(css: &str, on: bool) -> Vec<egui::Color32> {
    use egui::{Pos2, Rect, Vec2};
    let (theme, _) = crate::kit::theme::from_css(css);
    crate::kit::skin::configure(&theme.skin);
    let ctx = egui::Context::default();
    let input = || egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
        ..Default::default()
    };
    ctx.run_ui(input(), |ui| crate::kit::native_css::begin_frame(ui)).textures_delta.clear();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let mut output = ctx.run_ui(input(), |ui| {
            let _frame = crate::kit::native_css::frame(ui);
            let _window = crate::kit::element::WINDOW.enter();
            let painter = ui.painter().clone();
            let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(80.0, 20.0));
            super::clip_panel::toggle(ui, &painter, rect, "Loop", "Loop", on);
        });
        output.textures_delta.clear();
        shapes = std::mem::take(&mut output.shapes);
    }
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) => Some(rect.fill),
            _ => None,
        })
        .collect()
}

/// A clip panel's switch is a toggle as every view's is: `button[kind="toggle"]`, lit by its
/// `[checked]` rule.
#[test]
fn a_clip_panel_switch_is_a_toggle_lit_by_its_checked_rule() {
    let red = egui::Color32::from_rgb(0xFF, 0, 0);
    let green = egui::Color32::from_rgb(0, 0xFF, 0);
    // Drawn as CSS shapes (`image: none`), so a fill is a rectangle's color.
    let sheet = "button { image: none; } button[kind=\"toggle\"] { background-color: #FF0000; } \
                 button[kind=\"toggle\"][checked] { background-color: #00FF00; }";
    let off = switch_fills(sheet, false);
    assert!(off.contains(&red) && !off.contains(&green), "off: {off:?}");
    let on = switch_fills(sheet, true);
    assert!(on.contains(&green) && !on.contains(&red), "on: {on:?}");
}

/// A check box shows its whole name where it fits and its short one where it does not, so a
/// narrow tools part never cuts the name with an ellipsis.
#[test]
fn a_check_box_shows_its_short_name_where_the_whole_one_does_not_fit() {
    let width = |text: &str| text.chars().count() as f32 * 6.0;
    let (name, short) = ("Move ends too", "Ends too");
    assert_eq!(midi_panel::check_text(name, short, 78.0, width), name);
    assert_eq!(midi_panel::check_text(name, short, 77.0, width), short);
}

/// A stacked chain taller than its column scrolls, and a list in it shows its first page with
/// the chevron for the rest, as in a row.
#[test]
fn a_stacked_chain_taller_than_its_column_scrolls() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices =
        (0..5).map(|_| Device::new("Utility", DeviceKind::Builtin("utility".into()))).collect();
    let _ = project.assign_ids();
    let mut harness =
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(STACK_WIDTH, 400.0)).build_ui_state(
            |ui, detail: &mut Detail| {
                show_stack(ui, detail, &[], &mut Vec::new(), &mut Vec::new());
            },
            generated_list_detail(&project),
        );
    harness.run_steps(10);
    assert!(harness.query_all_by_label_contains("more parameters").next().is_some(), "a first page and a chevron");
    let first = harness.query_all_by_label("Device Utility").next().unwrap().rect();
    // Over the first panel's header, away from its list.
    harness.hover_at(egui::pos2(first.center().x, first.top() + 6.0));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -100.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run_steps(10);
    let moved = harness.query_all_by_label("Device Utility").next().map(|n| n.rect().top());
    assert!(moved.is_some_and(|top| top < first.top() - 50.0), "the column scrolls: {first:?} to {moved:?}");
}

/// The extra height a padded device panel asks for lasts one frame: a frame that shows no chain
/// with devices (an empty track, a clip editor) leaves none, so the detail area shrinks back.
#[test]
fn the_height_a_padded_panel_asks_for_does_not_outlive_its_frame() {
    let ctx = egui::Context::default();
    ctx.data_mut(|d| d.insert_temp(shown_device_extra_id(), 40.0_f32));
    assert_eq!(shown_device_insets(&ctx, 6.0), 40.0, "the frame after the panel was shown");
    assert_eq!(shown_device_insets(&ctx, 6.0), 6.0, "gone when nothing leaves it again");
}

/// #1262: a plug-in that is late with blocks shows, beside how many, the longest time it took
/// itself, as its host measured it.
#[test]
fn a_late_plug_in_shows_its_own_longest_time() {
    let late = |longest_process_us| PluginReport {
        blocks: 200,
        late_blocks: 98,
        longest_process_us,
        ..report(PluginStatus::Running, false)
    };
    assert_eq!(
        PluginBox::from_report(Some(late(31_200))).line,
        "Verb by Vendor · 49% of blocks late · plug-in up to 31 ms"
    );
    assert_eq!(
        PluginBox::from_report(Some(late(2_450))).line,
        "Verb by Vendor · 49% of blocks late · plug-in up to 2.5 ms"
    );
    assert_eq!(
        PluginBox::from_report(Some(late(640))).line,
        "Verb by Vendor · 49% of blocks late · plug-in up to 640 µs"
    );
    // Not timed yet (an older host, or no block answered): no time is shown.
    assert_eq!(PluginBox::from_report(Some(late(0))).line, "Verb by Vendor · 49% of blocks late");
    // A plug-in that is never late shows no time either.
    let on_time = PluginReport { blocks: 200, longest_process_us: 900, ..report(PluginStatus::Running, false) };
    assert_eq!(PluginBox::from_report(Some(on_time)).line, "Verb by Vendor");
}

/// After a chain's last panel, the slot a dropped effect goes in: as tall as the panels, right of
/// them, never over one however little room is left, and no hint text in its place
/// (#1487 L11, B13).
#[test]
fn the_slot_after_a_chains_last_device_never_covers_it() {
    let mut project = demo_project();
    for _ in 0..2 {
        project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    }
    let Detail::Devices(chain) = generated_list_detail(&project) else { panic!() };
    let label = append_label(&chain.name);
    let css = "device { background-color: #0000FF; } drop-target[kind=\"append\"] { background-color: #00FF00; }";
    let draw = |width: f32| {
        crate::kit::skin::configure(&crate::kit::skin::Skin { css: Some(css.into()), ..Default::default() });
        let area = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(width, 300.0));
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let _frame = crate::kit::native_css::frame_with_motion(ui, false);
                let painter = ui.painter().clone();
                chain_row(ui, &painter, area, &chain, &[], &mut Vec::new(), &mut Vec::new());
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        crate::kit::skin::configure(&crate::kit::skin::Skin::default());
        let fills = |color: egui::Color32| -> Vec<Rect> {
            shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == color => Some(r.rect),
                    _ => None,
                })
                .collect()
        };
        let texts = shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label));
        (fills(egui::Color32::BLUE), fills(egui::Color32::from_rgb(0, 0xFF, 0)), texts)
    };
    let (panels, slots, hint_text) = draw(1400.0);
    assert_eq!(panels.len(), 2, "{panels:?}");
    assert_eq!(slots.len(), 1, "{slots:?}");
    let (last, slot) = (panels[1], slots[0]);
    assert!(slot.left() > last.right(), "{slot:?} after {last:?}");
    assert_eq!((slot.top(), slot.height()), (last.top(), last.height()), "as tall as the panels");
    assert!(!hint_text, "the slot is named, not written over the chain");
    // Room for the panels and a few points more: the slot is cut at the area's edge, not drawn
    // back over the last panel.
    let (panels, slots, _) = draw(last.right() + 8.0);
    for slot in &slots {
        assert!(panels.iter().all(|p| !p.intersects(slot.shrink(0.5))), "{slot:?} over {panels:?}");
    }
}

/// A compressor reads a key (sidechain): its panel's SC button lists the other tracks, and a
/// pick runs `device.setKey`; once it reads one, the button names it, and Sidechain to on the
/// source's menu lists the compressor as keyed from there.
#[test]
fn a_compressors_sidechain_button_picks_a_source_track() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    let reader = project.track(TrackId(1)).and_then(|t| t.channel).unwrap();
    project
        .channel_mut(reader)
        .unwrap()
        .devices
        .push(Device::new("Compressor", DeviceKind::Builtin("compressor".into())));
    let source_name = project.shown_track_name(TrackId(2));
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let side = chain.devices[0].sidechain.clone().expect("a compressor reads a key");
    assert_eq!(side.key, None);
    assert!(side.sources.iter().any(|(t, _)| *t == TrackId(2)), "{:?}", side.sources);
    assert!(side.sources.iter().all(|(t, _)| *t != TrackId(1)), "not its own track: {:?}", side.sources);
    let detail = Detail::Devices(chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(700.0, 500.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let mut places = Vec::new();
            show_row(ui, &detail, &[], actions, &mut places);
        },
        Vec::new(),
    );
    harness.get_by_label("Compressor sidechain: none").click();
    harness.run();
    harness.get_by_label(&source_name).click();
    harness.run();
    let set: Vec<_> = harness.state().iter().filter(|a| a.id == "device.setKey").cloned().collect();
    assert_eq!(set.len(), 1, "{:?}", harness.state());
    assert_eq!((&set[0].params["track"], &set[0].params["source"]), (&json!(1), &json!(2)));

    // Keyed: the button says from where, and the source's Sidechain to has it ticked.
    let source = project.track(TrackId(2)).and_then(|t| t.channel).unwrap();
    project.channel_mut(reader).unwrap().devices[0].inputs =
        vec![suhina_engine::model::DeviceInput::key(source, suhina_engine::model::TapPoint::PostFader)];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let key = chain.devices[0].sidechain.as_ref().and_then(|s| s.key.clone()).unwrap();
    assert_eq!((key.track, key.tap, key.gain_db), (TrackId(2), suhina_engine::model::TapPoint::PostFader, 0.0));
    let readers = crate::interaction::menus::key_readers(&project);
    let compressor = readers.iter().find(|r| r.track == TrackId(1)).unwrap();
    assert_eq!((compressor.device, compressor.source), (0, Some(TrackId(2))));
    assert!(compressor.refused.contains(&TrackId(1)), "its own track is no source");
}

/// A device's menu renames it: the name typed in its field, applied with Enter, is one
/// `device.rename`; Enter on the unchanged name sends nothing.
#[test]
fn a_devices_menu_renames_it() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let at = crate::detail::detail_view::DeviceAt(vec![2]);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(300.0, 300.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::interaction::menus::device_menu(
                ui,
                TrackId(3),
                &at,
                None,
                true,
                false,
                false,
                "Utility",
                None,
                actions,
            );
        },
        Vec::new(),
    );
    harness.get_by_label("Rename Utility").click();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().iter().all(|a| a.id != "device.rename"), "{:?}", harness.state());
    harness.get_by_label("Rename Utility").click();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Rename Utility").type_text("Source level");
    harness.key_press(egui::Key::Enter);
    harness.run();
    let renamed: Vec<_> = harness.state().iter().filter(|a| a.id == "device.rename").collect();
    assert_eq!(renamed.len(), 1, "{:?}", harness.state());
    assert_eq!(renamed[0].params, json!({ "track": 3, "device": 2, "name": "Source level" }));
}

#[test]
fn instrument_menu_saves_a_collected_preset_with_the_entered_name() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let at = crate::detail::detail_view::DeviceAt(vec![0]);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(360.0, 450.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::interaction::menus::device_menu(
                ui,
                TrackId(1),
                &at,
                None,
                true,
                true,
                false,
                "Instrument",
                None,
                actions,
            );
        },
        Vec::new(),
    );
    harness.get_by_label("Preset name for Instrument").click();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Preset name for Instrument").type_text("My bell");
    harness.get_by_label("Save collected preset…").click();
    harness.run();
    let saves: Vec<_> = harness.state().iter().filter(|a| a.id == "device.savePreset").collect();
    assert_eq!(saves.len(), 1, "{:?}", harness.state());
    assert_eq!(saves[0].params, json!({"track":1,"device":0,"name":"My bell","collect":true}));
}

/// A track's Sidechain to has a search field over a list that scrolls: typed words keep the
/// devices whose "Track › Device" has them all, and a pick runs `device.setKey` from this track.
#[test]
fn sidechain_to_searches_the_keyed_devices() {
    use crate::interaction::menus::{KeyReader, TrackMenu, track_menu};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let readers: Vec<KeyReader> = (0..10)
        .map(|i| KeyReader {
            track: TrackId(10 + i),
            device: 0,
            label: format!("{} › Compressor", if i == 7 { "Bass".to_string() } else { format!("Pad {i}") }),
            source: None,
            refused: vec![TrackId(10 + i)],
        })
        .collect();
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(700.0, 600.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let menu = TrackMenu {
                track: TrackId(1),
                name: "Kick",
                color: suhina_engine::model::Rgb(200, 100, 50),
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
                key_readers: &readers,
                frozen: Some(false),
                freeze_with: &[],
            };
            // Inside a right-click menu, as the views open it.
            ui.button("Kick").context_menu(|ui| track_menu(ui, &menu, actions));
        },
        Vec::new(),
    );
    harness.run();
    harness.get_by_label("Kick").click_secondary();
    harness.run();
    harness.get_by_label("Sidechain to").hover();
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Pad 3 › Compressor").is_some(), "every device is listed");
    harness.get_by_label("Search devices").type_text("bass");
    harness.run();
    harness.run();
    assert!(harness.query_by_label("Pad 3 › Compressor").is_none(), "the others are filtered out");
    harness.get_by_label("Bass › Compressor").click();
    harness.run();
    let set: Vec<_> = harness.state().iter().filter(|a| a.id == "device.setKey").cloned().collect();
    assert_eq!(set.len(), 1, "{:?}", harness.state());
    assert_eq!((&set[0].params["track"], &set[0].params["source"]), (&json!(17), &json!(1)));
}

#[test]
fn generated_controls_stop_at_the_default_and_release_on_it() {
    use suhina_device_sdk::ParameterControl::{LogKnob, Slider, VerticalSlider};
    for control in [LogKnob, Slider, VerticalSlider] {
        let mut p =
            suhina_device_sdk::Parameter::new("x", "Level", (1.0, 100.0), if control == LogKnob { 10. } else { 50.5 });
        p.control = control;
        let start = if control == LogKnob { 100_f64.powf(0.47) } else { p.min };
        let default = p.default;
        let parameter = GraphParameter::new(&p, start);
        let mut h = egui_kittest::Harness::builder().with_size(Vec2::splat(200.)).build_ui_state(
            move |ui, (value, rect): &mut (f64, Rect)| {
                ui.spacing_mut().slider_width = 160.;
                let response = parameters::parameter_widget(ui, &parameter, ui.max_rect(), None, None, false, value);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &parameter.name));
                *rect = response.rect;
            },
            (start, Rect::NOTHING),
        );
        h.run();
        let center = h.state().1.center();
        let axis = if control == Slider { Vec2::X } else { -Vec2::Y };
        let from = if control == LogKnob { center } else { center - axis * 24. };
        let near = if control == LogKnob { center + axis * 11. } else { center - axis };
        h.hover_at(from);
        h.step();
        h.drag_at(from);
        h.step();
        h.hover_at(near);
        h.step();
        assert_eq!(h.state().0, default, "{control:?}");
        for step in 1..=7 {
            h.hover_at(near + axis * step as f32);
            h.step();
        }
        assert!(h.state().0 > default, "{control:?} stuck at {default}");
        h.hover_at(near);
        h.step();
        h.drop_at(near);
        h.run();
        assert_eq!(h.state().0, default, "{control:?} on release");
    }
}

/// A device's knob in semitones (the Pitch MIDI effect's Pitch and Range), clicked, steps a
/// semitone with an arrow key and an octave with Shift; a knob in other units keeps its step.
#[test]
fn a_semitone_knob_steps_an_octave_with_shift() {
    let knob_of = |unit: &str| GraphParameter {
        text: String::new(),
        default: 0.0,
        control: suhina_device_sdk::ParameterControl::Knob,
        unit: unit.into(),
        id: "pitch".into(),
        name: "Pitch".into(),
        min: -128.0,
        max: 128.0,
        value: 0.0,
        ui: suhina_device_sdk::ParameterUi::default(),
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    };
    for (unit, wanted) in [("st", [1.0, 13.0]), ("", [2.56, 5.12])] {
        let parameter = knob_of(unit);
        let mut harness =
            egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(80.0, 80.0)).build_ui_state(
                move |ui, value: &mut f64| {
                    let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(40.0));
                    let _ = parameters::knob(ui, &parameter, rect, None, None, value);
                },
                0.0,
            );
        harness.run();
        let center = Pos2::new(30.0, 30.0);
        harness.hover_at(center);
        harness.drag_at(center);
        harness.drop_at(center);
        harness.run();
        harness.key_press(egui::Key::ArrowUp);
        harness.run();
        assert!((*harness.state() - wanted[0]).abs() < 1e-9, "{unit:?}: an arrow: {}", harness.state());
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowUp);
        harness.run();
        assert!((*harness.state() - wanted[1]).abs() < 1e-9, "{unit:?}: Shift and an arrow: {}", harness.state());
    }
}

/// A device's on/off parameter draws its tick box in the middle of its cell, as the device's
/// panel places it.
#[test]
fn a_toggle_parameter_s_tick_box_is_in_the_middle_of_its_cell() {
    use super::parameters::parameter_widget;
    use suhina_device_sdk::{ParameterControl, ParameterUi};
    let parameter = GraphParameter {
        text: String::new(),
        default: 0.0,
        control: ParameterControl::Toggle,
        unit: String::new(),
        id: "on".into(),
        name: "On".into(),
        min: 0.0,
        max: 1.0,
        value: 1.0,
        ui: ParameterUi::default(),
        modulation: None,
        modulatable: false,
        travel: Default::default(),
    };
    let cell = egui::Rect::from_min_size(Pos2::new(40.0, 20.0), egui::Vec2::new(120.0, 30.0));
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut value = 1.0;
    let mut hit = None;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        hit = Some(parameter_widget(ui, &parameter, cell, None, None, false, &mut value).rect);
    });
    output.textures_delta.clear();
    // The mark: the 11-point square drawn for it.
    let mark = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if (rect.rect.width() - 11.0).abs() < 0.01 => Some(rect.rect),
            _ => None,
        })
        .unwrap();
    assert!((mark.center().x - cell.center().x).abs() < 0.5, "{mark:?} in {cell:?}");
    assert!((mark.center().y - cell.center().y).abs() < 0.5, "{mark:?} in {cell:?}");
    assert!(hit.unwrap().contains(mark.center()));
}

/// The chain's scroll bar takes the pointer as a scroll area's does: a drag on it moves the chain
/// with the pointer, and a click in its track brings the thumb there. A bar only painted, or one
/// under the panels, takes no press (#867).
#[test]
fn the_chain_scroll_bar_is_clicked_and_dragged() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices =
        (0..4).map(|i| Device::new(format!("Scroll {i}"), DeviceKind::Builtin("utility".into()))).collect();
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness =
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, device_row_height())).build_ui(|ui| {
            show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
    harness.run_steps(3);
    // The chain's scroll is its own state, moved by the bar and read back by the view.
    let offset = |harness: &Harness| {
        harness.ctx.data(|d| d.get_temp::<f32>(egui::Id::unique(("chain-scroll", 1u64)))).unwrap_or(0.0)
    };
    assert_eq!(offset(&harness), 0.0);
    // The thumb is at the bar's left end: drag it to the right, and the chain follows.
    let bar = harness.get_by_label("Device chain scroll bar").rect();
    let from = egui::pos2(bar.left() + 2.0, bar.center().y);
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    for x in [20.0, 60.0, 100.0] {
        harness.hover_at(from + egui::vec2(x, 0.0));
        harness.step();
    }
    harness.drop_at(from + egui::vec2(100.0, 0.0));
    harness.run();
    let dragged = offset(&harness);
    assert!(dragged > 20.0, "a drag moves the chain: {dragged}");
    // A click in the track, left of the thumb, brings the thumb to the pointer.
    let bar = harness.get_by_label("Device chain scroll bar").rect();
    let at = egui::pos2(bar.left() + 2.0, bar.center().y);
    harness.hover_at(at);
    harness.step();
    harness.drag_at(at);
    harness.drop_at(at);
    harness.run();
    let clicked = offset(&harness);
    assert!(clicked < dragged - 20.0, "a click moves the chain back: {dragged} to {clicked}");
}

/// A bar narrower than a thumb's least width has nowhere for the thumb to travel: a press keeps
/// the chain where it is, rather than jumping it to an end.
#[test]
fn a_chain_scroll_bar_with_no_travel_keeps_the_chain_where_it_is() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices =
        (0..2).map(|i| Device::new(format!("Narrow {i}"), DeviceKind::Builtin("utility".into()))).collect();
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness =
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(20.0, device_row_height())).build_ui(|ui| {
            show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
        });
    harness.run_steps(3);
    let offset = |harness: &Harness| {
        harness.ctx.data(|d| d.get_temp::<f32>(egui::Id::unique(("chain-scroll", 1u64)))).unwrap_or(0.0)
    };
    let bar = harness.get_by_label("Device chain scroll bar").rect();
    harness.hover_at(bar.center());
    harness.step();
    harness.drag_at(bar.center());
    harness.drop_at(bar.center());
    harness.run();
    assert_eq!(offset(&harness), 0.0, "a thumb that fills the bar leaves the scroll alone");
}

/// A press on the chain's scroll bar does not pick the device panel it lies over: the bar is the
/// view's, not the panel's. A press on the panel just above the bar still picks that device.
#[test]
fn a_press_on_the_chain_scroll_bar_picks_no_device() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices =
        (0..4).map(|i| Device::new(format!("Bar {i}"), DeviceKind::Builtin("utility".into()))).collect();
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let first = chain.devices[0].at.clone();
    let detail = Detail::Devices(chain);
    let mut harness =
        Harness::builder().allow_missing_glyphs().with_size(egui::vec2(600.0, device_row_height())).build_ui_state(
            move |ui, pressed: &mut Option<(TrackId, DeviceAt)>| {
                *pressed = show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new()).pressed;
            },
            None,
        );
    harness.run_steps(3);
    let bar = harness.get_by_label("Device chain scroll bar").rect();
    let panel = harness.get_by_label("Device Bar 0").rect();
    let x = panel.left() + 20.0;
    // Just above the bar, inside the first panel, the press picks that device.
    let at_panel = egui::pos2(x, bar.top() - 2.0);
    harness.hover_at(at_panel);
    harness.step();
    harness.drag_at(at_panel);
    harness.step();
    assert_eq!(*harness.state(), Some((TrackId(1), first)), "a press on the panel picks it");
    harness.drop_at(at_panel);
    harness.run();
    // The bar lies over the panels' bottom edge: a press there is the bar's, not a panel's.
    let at_bar = egui::pos2(x, bar.center().y);
    harness.hover_at(at_bar);
    harness.step();
    harness.drag_at(at_bar);
    harness.step();
    assert_eq!(*harness.state(), None, "a press on the bar picks no device");
    harness.drop_at(at_bar);
    harness.run();
}

/// A newly picked device is scrolled into view only as far as it needs: a panel that shows whole
/// keeps the scroll; one past the right edge brings its right edge in; one before the left edge,
/// or one wider than the area, brings its left edge to the start.
#[test]
fn a_picked_device_is_scrolled_into_view() {
    // The area is 600 wide, scrolled 100 in.
    assert_eq!(reveal(100.0, 200.0, 200.0, 600.0), 100.0, "shown whole");
    assert_eq!(reveal(100.0, 900.0, 300.0, 600.0), 600.0, "past the right edge");
    assert_eq!(reveal(100.0, 40.0, 200.0, 600.0), 40.0, "before the left edge");
    assert_eq!(reveal(100.0, 900.0, 800.0, 600.0), 900.0, "wider than the area");
}

/// A device's on switch is a power symbol in its ink: a ring open at the top and a stroke from
/// the top down into its middle, both inside the switch.
#[test]
fn the_on_switch_is_a_power_symbol() {
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(Pos2::new(10.0, 10.0), egui::Vec2::splat(11.0));
    let ink = egui::Color32::from_rgb(40, 200, 90);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| paint_power(ui.painter(), rect, ink));
    output.textures_delta.clear();
    let shapes: Vec<&egui::Shape> = output.shapes.iter().map(|s| &s.shape).collect();
    let ring = shapes.iter().find_map(|s| match s {
        egui::Shape::Path(path) => Some(path),
        _ => None,
    });
    let ring = ring.expect("the ring");
    assert!(!ring.closed, "open at the top");
    assert!(ring.points.iter().all(|p| rect.expand(0.5).contains(*p)), "inside the switch");
    assert!(
        ring.points.iter().all(|p| p.y > rect.top() + 1.0 || (p.x - rect.center().x).abs() > 2.0),
        "no ring at the top"
    );
    let stroke = shapes.iter().find_map(|s| match s {
        egui::Shape::LineSegment { points, stroke } => Some((points, stroke)),
        _ => None,
    });
    let (points, stroke) = stroke.expect("the stroke down");
    assert_eq!(stroke.color, ink);
    assert_eq!(points[0].x, points[1].x, "upright");
    assert_eq!(points[1], rect.center(), "down into the middle");
}

/// A device folded to a strip (#1082): a thin strip in the row with its switch and name, no
/// panel; a double-click on it opens the panel again, and a double-click on an open panel's
/// header folds it, one elsewhere in the panel does not.
#[test]
fn a_device_folds_to_a_strip_and_a_double_click_opens_it() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = demo_project();
    project.channels[0].devices = vec![
        Device::new("Utility", DeviceKind::Builtin("utility".into())),
        Device::new("Second", DeviceKind::Builtin("utility".into())),
    ];
    project.assign_ids().unwrap();
    let first = project.channels[0].devices[0].id;
    project.collapsed_devices = vec![first];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    let detail = Detail::Devices(chain);
    // Frames close enough together for two clicks to be a double-click.
    let mut harness = Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1200.0, 260.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
    harness.run();
    let strip = harness.get_by_label("Device Utility").rect();
    assert!(strip.width() < 40.0, "a strip, not a panel: {strip:?}");
    assert!(harness.query_by_label("Bypass Utility").is_some(), "its switch stays");
    assert_eq!(harness.query_all_by_label("Gain").count(), 1, "its controls are folded away, the open one's shown");
    let panel = harness.get_by_label("Device Second").rect();
    assert!(panel.left() > strip.right(), "the next device beside the strip");
    // A double-click on the strip opens it.
    double_click(&mut harness, strip.center() + egui::vec2(0.0, 40.0));
    let open = harness.state().iter().any(|a| {
        a.id == "device.setCollapsed" && a.params["collapsed"] == json!(false) && a.params["device"] == json!(0)
    });
    assert!(open, "{:?}", harness.state());
    // A double-click on an open panel's body does not fold it; one on its header does.
    harness.state_mut().clear();
    double_click(&mut harness, panel.center() + egui::vec2(0.0, 40.0));
    assert!(!harness.state().iter().any(|a| a.id == "device.setCollapsed"), "the body leaves it open");
    let name = harness.get_by_label("Bypass Second").rect();
    double_click(&mut harness, egui::pos2(panel.center().x, name.center().y));
    let folded = harness.state().iter().any(|a| {
        a.id == "device.setCollapsed" && a.params["collapsed"] == json!(true) && a.params["device"] == json!(1)
    });
    assert!(folded, "{:?}", harness.state());
}

/// A folded strip's name sits in the middle of the room under its switch, across and along the
/// strip; a name as long as the room starts at its bottom and ends at its top.
#[test]
fn a_folded_strips_name_is_centered_under_its_switch() {
    let room = Rect::from_min_max(Pos2::new(0.0, 30.0), Pos2::new(20.0, 230.0));
    // 40 points long, 12 high: from 150 up to 110, the middle of 30..230.
    let at = strip_name_origin(room, Vec2::new(40.0, 12.0));
    assert_eq!(at, Pos2::new(4.0, 150.0));
    // As long as the room: never above its top.
    let at = strip_name_origin(room, Vec2::new(200.0, 12.0));
    assert_eq!(at.y, 230.0);
    let at = strip_name_origin(room, Vec2::new(260.0, 12.0));
    assert_eq!(at.y, 290.0, "the clip cuts what would not fit");
}

/// A device group's macros in its panel (docs/spec/device-groups.md › The device panel): the row
/// of knobs shows once a macro maps a parameter, a knob's drag sets `macro.N`, and the devices
/// inside know which of their parameters follow a macro and which group's macros to offer.
#[test]
fn a_group_shows_its_macros_once_one_maps_a_parameter() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use suhina_engine::model::{Branch, Channel, ChannelId, DeviceGroup, MacroMapping, MappedDevice, Track};
    let project_with = |mapped: bool| {
        let mut project = Project::default();
        project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
        let mut channel = Channel::new(ChannelId(1), "T");
        let branch = Branch {
            devices: vec![Device::new("Overdrive", DeviceKind::Builtin("overdrive".into()))],
            ..Branch::new("B")
        };
        let mut group = DeviceGroup::with_branches(vec![branch]);
        group.macros[1].name = "Crunch".into();
        if mapped {
            group.macros[1].mappings.push(MacroMapping {
                device: MappedDevice::Nth(0),
                param: "drive".into(),
                min: 0.0,
                max: 1.0,
                legacy_controls: false,
            });
        }
        channel.devices = vec![Device::group("G", group)];
        project.channels.push(channel);
        assert!(project.assign_ids().is_ok());
        project
    };
    let detail_of = |mapped: bool| {
        let Detail::Devices(chain) = build(&project_with(mapped), Some(TrackId(1)), None) else {
            panic!("the track's devices")
        };
        chain
    };
    let chain = detail_of(true);
    let group = chain.devices[0].group.as_ref().unwrap();
    assert!(group.shows_macros());
    assert_eq!((group.macros[1].name.as_str(), group.macros[1].mappings), ("Crunch", 1));
    let inner = &group.branches[0].devices[0];
    let (at, target, names) = inner.macros.group.clone().unwrap();
    assert_eq!((at, target.as_str(), names.len()), (serde_json::json!(0), "0/0", 8));
    let mapped = inner.macros.mapping("drive").unwrap();
    assert_eq!((mapped.number, mapped.name.as_str(), mapped.target.as_str()), (2, "Crunch", "0/0"));
    assert!(inner.macros.mapping("tone").is_none());
    assert!(!detail_of(false).devices[0].group.as_ref().unwrap().shows_macros());

    let harness_of = |mapped: bool| {
        let detail = Detail::Devices(detail_of(mapped));
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 300.0)).build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let mut places = Vec::new();
                show_row(ui, &detail, &[], actions, &mut places);
            },
            Vec::new(),
        );
        harness.run_steps(3);
        harness
    };
    // Without a mapping the row is folded away.
    assert!(harness_of(false).query_by_label("Crunch 0%").is_none());
    let mut harness = harness_of(true);
    let at = harness.get_by_label("Crunch 0%").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    for dy in [10.0, 30.0, 60.0] {
        harness.hover_at(at - Vec2::new(0.0, dy));
        harness.run();
    }
    harness.drop_at(at - Vec2::new(0.0, 60.0));
    harness.run();
    let set: Vec<_> = harness.state().iter().filter(|a| a.id == "device.setParam").collect();
    assert!(!set.is_empty(), "the drag sets the macro");
    assert!(set.iter().all(|a| a.params["param"] == "macro.2" && a.params["device"] == 0));
    assert!(set.last().unwrap().params["value"].as_f64().unwrap() > 0.0);
}

/// A track whose chain is the group "G" holding an Overdrive, with macro 2 named Crunch; `drive`
/// maps the Overdrive's Drive to it. `nested` puts the group inside an outer group "Outer" whose
/// macro 1 maps the inner group's Mix.
fn macro_project(drive: bool, nested: bool) -> Project {
    use suhina_engine::model::{Branch, Channel, ChannelId, DeviceGroup, MacroMapping, MappedDevice, Track};
    let mut project = Project::default();
    project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
    let mut channel = Channel::new(ChannelId(1), "T");
    let branch =
        Branch { devices: vec![Device::new("Overdrive", DeviceKind::Builtin("overdrive".into()))], ..Branch::new("B") };
    let mut group = DeviceGroup::with_branches(vec![branch]);
    group.macros[1].name = "Crunch".into();
    if drive {
        group.macros[1].mappings.push(MacroMapping {
            device: MappedDevice::Nth(0),
            param: "drive".into(),
            min: 0.0,
            max: 1.0,
            legacy_controls: false,
        });
    }
    let mut device = Device::group("G", group);
    if nested {
        let mut outer = DeviceGroup::with_branches(vec![Branch { devices: vec![device], ..Branch::new("O") }]);
        outer.macros[0].name = "Wet".into();
        outer.macros[0].mappings.push(MacroMapping {
            device: MappedDevice::Nth(0),
            param: "mix".into(),
            min: 0.0,
            max: 1.0,
            legacy_controls: false,
        });
        device = Device::group("Outer", outer);
    }
    channel.devices = vec![device];
    project.channels.push(channel);
    assert!(project.assign_ids().is_ok());
    project
}

/// The chain of [`macro_project`] in a harness that keeps the actions it sends.
fn macro_harness(project: Project) -> egui_kittest::Harness<'static, Vec<Action>> {
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!("the track's devices") };
    let detail = Detail::Devices(chain);
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1400.0, 400.0)).build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                let _frame = crate::kit::native_css::frame(ui);
                let _window = crate::kit::element::WINDOW.enter();
                let mut places = Vec::new();
                show_row(ui, &detail, &[], actions, &mut places);
            },
            Vec::new(),
        );
    harness.run_steps(3);
    harness
}

/// Drags the control labeled `label` up by 40 points.
fn drag_up(harness: &mut egui_kittest::Harness<'static, Vec<Action>>, label: &str) {
    use egui_kittest::kittest::Queryable;
    let at = harness.get_by_label(label).rect().center();
    harness.drag_at(at);
    harness.run();
    for dy in [10.0, 25.0, 40.0] {
        harness.hover_at(at - Vec2::new(0.0, dy));
        harness.run();
    }
    harness.drop_at(at - Vec2::new(0.0, 40.0));
    harness.run();
}

/// The right-click menu of a parameter of a device inside a group (docs/spec/device-groups.md ›
/// The device panel): Map to macro sends `macro.map` for the group's macro; mapped, the
/// parameter's drag sends nothing and its menu sends `macro.unmap`.
#[test]
fn a_parameter_s_menu_maps_it_to_a_macro_and_unmaps_it() {
    use egui_kittest::kittest::Queryable;
    let mut harness = macro_harness(macro_project(false, false));
    harness.get_by_label("Drive").click_secondary();
    harness.run();
    harness.get_by_label("Map to macro").hover();
    harness.run();
    harness.get_by_label("Crunch").click();
    harness.run();
    let map: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.map").collect();
    assert_eq!(map.len(), 1, "{:?}", harness.state());
    assert_eq!(
        map[0].params,
        serde_json::json!({ "track": 1, "device": 0, "macro": 2, "target": "0/0", "param": "drive" })
    );

    let mut harness = macro_harness(macro_project(true, false));
    drag_up(&mut harness, "Drive");
    assert!(
        !harness.state().iter().any(|a| a.id.starts_with("device.setParam")),
        "a mapped parameter's drag sends nothing: {:?}",
        harness.state()
    );
    harness.get_by_label("Drive").click_secondary();
    harness.run();
    harness.get_by_label("Unmap from Crunch").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1, "{:?}", harness.state());
    assert_eq!(unmap[0].params["param"], "drive");
}

/// A plug-in parameter's id is a number: a project mapping stored as "07" matches the control
/// whose id is "7", as the model and session already treat them as one parameter.
#[test]
fn a_plugin_mapping_with_a_noncanonical_id_matches_its_parameter() {
    use suhina_engine::model::{Branch, Channel, ChannelId, DeviceGroup, MacroMapping, MappedDevice, Track};
    let mut project = Project::default();
    project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
    let branch =
        Branch { devices: vec![Device::new("Plug", DeviceKind::Clap { id: "test:plug".into() })], ..Branch::new("B") };
    let mut group = DeviceGroup::with_branches(vec![branch]);
    group.macros[0].mappings.push(MacroMapping {
        device: MappedDevice::Nth(0),
        param: "07".into(),
        min: 0.0,
        max: 1.0,
        legacy_controls: false,
    });
    let mut channel = Channel::new(ChannelId(1), "T");
    channel.devices = vec![Device::group("G", group)];
    project.channels.push(channel);
    assert!(project.assign_ids().is_ok());
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!("the track's devices") };
    let inner = &chain.devices[0].group.as_ref().unwrap().branches[0].devices[0];
    let mapped = inner.macros.mapping("7").expect("the plug-in control's parameter id finds its mapping");
    assert_eq!(mapped.param, "7");
}

/// A nested group's Mix that an outer macro maps follows that macro: its drag sends nothing and
/// its right-click unmaps it.
#[test]
fn a_nested_group_s_mapped_mix_follows_the_outer_macro() {
    use egui_kittest::kittest::Queryable;
    let mut harness = macro_harness(macro_project(false, true));
    let mix = harness.get_all_by_label_contains("Mix").last().map(|n| n.rect().center()).unwrap();
    harness.drag_at(mix);
    harness.run();
    for dx in [10.0, 25.0, 40.0] {
        harness.hover_at(mix + Vec2::new(dx, 0.0));
        harness.run();
    }
    harness.drop_at(mix + Vec2::new(40.0, 0.0));
    harness.run();
    assert!(
        !harness
            .state()
            .iter()
            .any(|a| a.id == "device.setParam" && a.params["param"] == "mix" && a.params["device"] == "0/0/0"),
        "{:?}",
        harness.state()
    );
    harness.get_all_by_label_contains("Mix").last().unwrap().click_secondary();
    harness.run();
    harness.get_by_label("Unmap from Wet").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1, "{:?}", harness.state());
    assert_eq!((unmap[0].params["param"].as_str(), unmap[0].params["target"].as_str()), (Some("mix"), Some("0/0")));
}

/// A mapped parameter in the parameter list is drawn disabled and keeps the macro's value: a drag
/// neither moves it nor sends anything, and its right-click still unmaps it.
#[test]
fn a_mapped_parameter_in_the_list_is_disabled_and_follows_its_macro() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::{NodeT, Queryable};
    let parameter = GraphParameter {
        text: String::new(),
        default: 0.0,
        control: suhina_device_sdk::ParameterControl::Slider,
        unit: String::new(),
        id: "gain".into(),
        name: "Gain".into(),
        min: 0.0,
        max: 1.0,
        value: 0.25,
        ui: suhina_device_sdk::ParameterUi::default(),
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    };
    let at = DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "gain".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 1,
            name: "Macro 1".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(300.0, 80.0)).build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                let painter = ui.painter().clone();
                let row = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(260.0, 24.0));
                super::parameters::parameter_cell(ui, &painter, row, &parameter, TrackId(1), &at, actions, None, None);
            },
            Vec::new(),
        );
    harness.run_steps(2);
    assert!(harness.get_by_label("Gain").accesskit_node().is_disabled());
    let at = harness.get_by_label("Gain").rect().center();
    harness.drag_at(at);
    harness.run();
    harness.hover_at(at + Vec2::new(60.0, 0.0));
    harness.run();
    harness.drop_at(at + Vec2::new(60.0, 0.0));
    harness.run();
    assert!(harness.state().is_empty(), "{:?}", harness.state());
    // A pointer's right-click: the disabled slider passes it to the control's menu.
    harness.hover_at(at);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
        harness.run();
    }
    harness.run();
    harness.get_by_label("Unmap from Macro 1").click();
    harness.run();
    assert_eq!(harness.state().iter().filter(|a| a.id == "macro.unmap").count(), 1);
}

#[test]
fn the_ara_panels_list_their_clips_after_reassignment() {
    use suhina_engine::model::*;
    let mut p = suhina_test_support::ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
        .build();
    for name in ["Tune", "Pitch"] {
        let mut host = Device::new(name, DeviceKind::Vst3 { id: name.into() });
        host.clip_host = true;
        p.channels[0].devices.push(host);
    }
    p.assign_ids().unwrap();
    let lists = |p: &Project| {
        let Detail::Devices(chain) = build(p, Some(TrackId(1)), None) else { panic!() };
        chain.hosts.into_iter().map(|d| d.ara.unwrap().clips).collect::<Vec<_>>()
    };
    p.arrangement.lanes[0].clips[0].ara = Some(DeviceId::NONE);
    p.arrangement.lanes[0].clips[1].ara = Some(p.channels[0].devices[1].id);
    assert_eq!(lists(&p), [vec!["Take (beat 0)"], vec!["Take (beat 4)"]]);
    p.arrangement.lanes[0].clips[0].ara = Some(p.channels[0].devices[1].id);
    assert_eq!(lists(&p), [vec![], vec!["Take (beat 0)", "Take (beat 4)"]]);
}

#[test]
fn the_ara_tab_can_float_and_dock_the_editor_of_its_own_host() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut project = with_plugin();
    project.channels[0].devices[0].clip_host = true;
    for (embedded, label, float) in [(Some((300, 180)), "Float Verb", true), (None, "Dock Verb", false)] {
        let detail = build_with(
            &project,
            Some(TrackId(1)),
            None,
            &mut |_, _| {
                Some(PluginReport { ara: true, editor_embedded: embedded, ..report(PluginStatus::Running, true) })
            },
            crate::detail::device_widgets::Lists::default(),
        );
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
        harness.run();
        harness.get_by_label("ARA tab").click();
        harness.run();
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
        assert!(
            harness
                .state()
                .iter()
                .any(|a| a.id == "view.araFloat" && a.params == json!({"track":1,"device":0,"float":float}))
        );
    }
}

#[test]
fn ara_stage_buttons_address_the_selected_editor() {
    use egui_kittest::kittest::Queryable;
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(650.0, 300.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                let area = ui.available_rect_before_wrap();
                show_ara_steps(
                    ui,
                    area,
                    (TrackId(2), suhina_engine::model::ClipId(7), 3, true),
                    &[(3, "Tune".into(), false), (1, "Pitch".into(), true)],
                    &StageInfo { live: Some(1), printed: vec![3], ..StageInfo::default() },
                    false,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run();
    harness.get_by_label("Render this state").click();
    harness.run();
    assert_eq!(harness.state()[0].id, "view.araRender");
    assert_eq!(harness.state()[0].params, json!({"track":2,"clip":7,"device":3}));
    harness.get_by_label_contains("Pitch").click();
    harness.run();
    assert_eq!(harness.state()[1].id, "view.araStage");
    assert_eq!(harness.state()[1].params["device"], 1);
    harness.get_by_label("Listen live").click();
    harness.run();
    assert_eq!(harness.state()[2].id, "view.araListen");
    harness.get_by_label_contains("Pitch").click_secondary();
    harness.run();
    harness.get_by_label("Render").click();
    harness.run();
    assert_eq!(harness.state()[3].id, "view.araRender");
    assert_eq!(harness.state()[3].params["device"], 1);
}

#[test]
fn ara_tab_without_regions_can_navigate_but_cannot_render() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 400.0)).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            let steps = [(3, "Tune".to_owned(), false), (1, "Pitch".to_owned(), false)];
            show_ara_steps(
                ui,
                ui.available_rect_before_wrap(),
                (TrackId(2), suhina_engine::model::ClipId::NONE, 3, false),
                &steps,
                &StageInfo::default(),
                false,
                actions,
            );
        },
        Vec::new(),
    );
    harness.run();
    assert!(harness.query_by_label("Render this state").is_none());
    harness.get_by_label("No clips").click();
    harness.run();
    assert!(harness.state().is_empty());
    harness.get_by_label_contains("Pitch").click();
    harness.run();
    assert_eq!(harness.state()[0].id, "view.araStage");
    assert_eq!(harness.state()[0].params["device"], 1);
}

#[test]
fn ara_editor_limits_pending_fits_and_always_sends_the_final_size() {
    let size = egui::vec2(960.0, 600.0);
    let changed = egui::vec2(640.0, 400.0);
    let mut resize = AraResize::default();
    assert!(resize.allow_fit(true, size, 0.0));
    assert!(!resize.allow_fit(true, changed, 0.01));
    assert!(!resize.allow_fit(true, size, 0.05));
    assert!(resize.allow_fit(true, changed, 0.06));
    assert!(resize.allow_fit(true, changed, 0.17));
    assert!(resize.allow_fit(false, changed, 0.18));
    assert!(resize.allow_fit(true, changed, 0.19));
}

#[cfg(not(target_os = "windows"))]
#[test]
fn ara_right_menu_keeps_the_left_of_the_editor_visible() {
    let mut p =
        Placement { x: 80, y: 200, clip_x: 80, clip_y: 200, clip_width: 900, clip_height: 600, menus: [[0; 4]; 4] };
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(760.5, 120.0), egui::pos2(1100.0, 900.0)));
    assert_eq!((p.x, p.y, p.clip_x, p.clip_y, p.clip_width, p.clip_height), (80, 200, 80, 200, 680, 600));
}

#[cfg(not(target_os = "windows"))]
#[test]
fn ara_editor_stays_visible_under_a_tab_menu() {
    let mut p =
        Placement { x: 80, y: 200, clip_x: 80, clip_y: 200, clip_width: 900, clip_height: 600, menus: [[0; 4]; 4] };
    let original = p;
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(100.0, 12.0), egui::pos2(250.0, 180.0)));
    assert_eq!(p, original);
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(110.0, 100.0), egui::pos2(270.0, 240.0)));
    assert_eq!((p.x, p.y, p.clip_y, p.clip_height), (80, 200, 240, 560));
}

#[cfg(target_os = "windows")]
#[test]
fn ara_menu_and_submenu_only_cover_their_own_pixels() {
    let mut p =
        Placement { x: 70, y: 180, clip_x: 80, clip_y: 200, clip_width: 900, clip_height: 600, menus: [[0; 4]; 4] };
    let original = p;
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(90.0, 1.0), egui::pos2(100.0, 190.0)));
    assert_eq!(p, original);
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(110.5, 100.0), egui::pos2(270.0, 240.2)));
    clip_for_menu(&mut p, Rect::from_min_max(egui::pos2(270.0, 215.0), egui::pos2(410.0, 900.0)));
    assert_eq!(p, Placement { menus: [[30, 0, 190, 41], [190, 15, 330, 600], [0; 4], [0; 4]], ..original });
}

/// egui lists its open menus in either order from frame to frame: the placement is the same
/// either way, so the host is not sent it again every frame while a menu and its submenu are open.
#[test]
fn open_menus_give_one_placement_whatever_order_they_are_listed_in() {
    use super::settle_menus;
    let (menu, submenu) = ([697, 0, 926, 399], [927, 172, 1073, 398]);
    let base =
        Placement { x: 25, y: 456, clip_x: 25, clip_y: 456, clip_width: 1889, clip_height: 549, menus: [[0; 4]; 4] };
    let mut one = Placement { menus: [menu, submenu, [0; 4], [0; 4]], ..base };
    let mut other = Placement { menus: [submenu, menu, [0; 4], [0; 4]], ..base };
    settle_menus(&mut one);
    settle_menus(&mut other);
    assert_eq!(one, other);
    assert_eq!(one.menus[2..], [[0; 4], [0; 4]], "the empty slots stay last");
    let mut none = base;
    settle_menus(&mut none);
    assert_eq!(none, base, "no menu open: nothing changes");
}

#[test]
fn ara_stage_announces_the_destination_before_its_tab_exists() {
    use egui_kittest::kittest::Queryable;
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(egui::vec2(650.0, 300.0)).build_ui_state(
            |ui, progress: &mut u8| {
                let area = ui.available_rect_before_wrap();
                show_ara_steps(
                    ui,
                    area,
                    (TrackId(2), suhina_engine::model::ClipId(7), 3, true),
                    &[(3, "Auto-Tune".into(), false)],
                    &StageInfo {
                        opening: Some(("Auto-Tune".into(), "Melodyne".into())),
                        progress: Some(*progress),
                        ..StageInfo::default()
                    },
                    true,
                    &mut Vec::new(),
                );
            },
            u8::MAX,
        );
    for (progress, phase) in [(u8::MAX, "Preparing Auto-Tune…"), (42, "Rendering Auto-Tune 42%"), (100, "Saving WAV…")]
    {
        *harness.state_mut() = progress;
        harness.run();
        harness.get_by_label(&format!("Opening Melodyne · {phase}"));
    }
}

#[test]
fn embedded_editor_yields_to_open_popups_and_returns_on_close() {
    for kind in [egui::PopupKind::Menu, egui::PopupKind::Popup, egui::PopupKind::Tooltip] {
        let ctx = egui::Context::default();
        let original =
            Placement { x: 0, y: 0, clip_x: 0, clip_y: 0, clip_width: 800, clip_height: 600, menus: [[0; 4]; 4] };
        let mut place = EditorPlace { track: TrackId(1), device: 0, placement: original, fit: None };
        for open in [true, true, true, false] {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                if open {
                    egui::Popup::new(
                        egui::Id::unique("over-editor"),
                        ui.ctx().clone(),
                        egui::pos2(100.0, 100.0),
                        ui.layer_id(),
                    )
                    .kind(kind)
                    .open(true)
                    .show(|ui| ui.set_min_size(egui::vec2(100.0, 100.0)));
                }
                place.placement = original;
                make_room_for_menus(ui.ctx(), std::slice::from_mut(&mut place));
            });
            output.textures_delta.clear();
            if !open {
                assert_eq!(place.placement, original);
            } else if ctx.cumulative_frame_nr() >= 3 {
                assert_ne!(place.placement, original, "{kind:?}");
            }
        }
    }
}

#[test]
fn the_subtractive_shape_mapping_action_maps_the_session_project() {
    use egui_kittest::kittest::Queryable;
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.assign_ids().unwrap();
    let mut session = suhina_session::Session::new(project);
    let detail = build(session.project(), Some(TrackId(1)), None);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(2400.0, 220.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    let target = harness
        .query_all_by_label("Map Shape to LFO slot 1")
        .next()
        .unwrap_or_else(|| panic!("no Shape mapping target"));
    target.click();
    harness.run();
    let action =
        harness.state().iter().find(|a| a.id == "lfo.map").cloned().unwrap_or_else(|| panic!("no lfo.map action"));
    session
        .execute(action.id, &action.params)
        .unwrap_or_else(|e| panic!("lfo.map failed with {:?}: {}", action.params, e.message()));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].param, "osc1_shape");
}

#[test]
fn the_subtractive_panel_draws_live_modulation_beside_the_base_value() {
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new()
            .midi_track(1, "Keys")
            .notes(1, "Riff", 4.0, vec![suhina_engine::model::Note::new(0.0, 4.0, 60, 1.0)])
            .clip(1, suhina_engine::model::Clip::new(suhina_engine::model::ContentId(1), 0.0, 4.0))
            .build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut detail = build(&project, Some(TrackId(1)), None);
    let mut renderer = suhina_engine::Renderer::build(
        &project,
        suhina_engine::RenderInputs::new(suhina_device_registry::factory()),
        48_000,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let drawn = |detail: &Detail| {
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(2200.0, 220.0))),
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show_row(ui, detail, &[], &mut Vec::new(), &mut Vec::new());
            },
        );
        output.textures_delta.clear();
        let mut texts = Vec::new();
        let mut marks = Vec::new();
        fn collect(shape: &egui::Shape, texts: &mut Vec<String>, marks: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::Shape::LineSegment { points, .. } => marks.push(format!("{points:?}")),
                egui::Shape::Path(path) => marks.push(format!("{:?}", path.points)),
                egui::Shape::Circle(circle) => marks.push(format!("{:?}", circle.center)),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, texts, marks)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut texts, &mut marks);
        }
        (texts, marks)
    };
    renderer.process(&mut block);
    detail.follow_modulation(&project, Some(&monitor));
    let (first_texts, first_marks) = drawn(&detail);
    for _ in 0..20 {
        renderer.process(&mut block);
    }
    detail.follow_modulation(&project, Some(&monitor));
    let (second_texts, second_marks) = drawn(&detail);
    // The base readout stays anchored while the live readouts (pill and mapping row) move.
    let base = |texts: &[String]| -> Vec<String> {
        texts
            .iter()
            .filter(|text| !text.starts_with("Subtractive · Shape") && !text.starts_with("live "))
            .cloned()
            .collect()
    };
    assert_eq!(base(&first_texts), base(&second_texts), "the base readout stays anchored");
    let live = |texts: &[String]| -> Vec<String> {
        texts
            .iter()
            .filter(|text| text.starts_with("live ") || text.starts_with("Subtractive · Shape"))
            .cloned()
            .collect()
    };
    let first_live = live(&first_texts);
    let second_live = live(&second_texts);
    assert!(
        first_live.iter().any(|text| text.starts_with("live ")),
        "the mapped knob shows a labeled live readout: {first_live:?}"
    );
    assert_ne!(first_live, second_live, "the live readouts move with the engine");
    let slot = |texts: &[String]| texts.iter().find(|text| text.starts_with("Subtractive · Shape")).cloned();
    assert!(
        slot(&first_texts).is_some_and(|text| text.contains(" · live ")),
        "the mapping row shows a labeled live value"
    );
    assert_ne!(slot(&first_texts), slot(&second_texts), "the mapping row's live value moves");
    assert_ne!(first_marks, second_marks, "the secondary modulation indicator moves with the LFO");
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let shape = chain.devices[1].graph.as_ref().unwrap().parameters.iter().find(|p| p.id == "osc1_shape").unwrap();
    assert_eq!(shape.value, shape.default, "base Shape value stays at its default");
}

/// A mapped parameter in a generated list keeps its base readout and shows a labeled live
/// effective value beside it.
#[test]
fn a_mapped_generated_parameter_shows_a_live_readout_beside_its_base() {
    let (project, _, _) = lfo_project(true);
    let mut detail = generated_list_detail(&project);
    let Detail::Devices(chain) = &mut detail else { panic!("expected the chain") };
    let gain = chain.devices[1].graph.as_mut().unwrap().parameters.iter_mut().find(|p| p.id == "gain").unwrap();
    gain.value = -6.0;
    gain.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: -3.0,
        delta: 3.0,
        normalized_delta: 0.0,
        clamped: 0,
    });
    let mut render = |effective: f64| {
        let Detail::Devices(chain) = &mut detail else { panic!("expected the chain") };
        let gain = chain.devices[1].graph.as_mut().unwrap().parameters.iter_mut().find(|p| p.id == "gain").unwrap();
        gain.value = -6.0;
        gain.modulation = Some(crate::detail::detail_view::ParamModulation {
            effective,
            delta: effective + 6.0,
            normalized_delta: 0.0,
            clamped: 0,
        });
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 240.0))),
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
            },
        );
        output.textures_delta.clear();
        let mut texts = Vec::new();
        let mut rects = Vec::new();
        fn collect(shape: &egui::Shape, texts: &mut Vec<String>, rects: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    texts.push(text.galley.job.text.clone());
                    rects.push((text.galley.job.text.clone(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, texts, rects)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut texts, &mut rects);
        }
        (texts, rects)
    };
    let (first, _) = render(-3.0);
    let (second, rects) = render(-1.5);
    assert!(first.iter().any(|t| t.contains("-6")), "base value stays: {first:?}");
    assert!(first.iter().any(|t| t.contains("live -3")), "live readout appears: {first:?}");
    assert!(second.iter().any(|t| t.contains("live -1.5")), "live readout moves: {second:?}");
    let base =
        |texts: &[String]| -> Vec<String> { texts.iter().filter(|t| !t.starts_with("live ")).cloned().collect() };
    assert_eq!(base(&first), base(&second), "the live readout does not rewrite base text");
    let live = rects.iter().find(|(text, _)| text.starts_with("live ")).map(|(_, rect)| *rect).expect("live text rect");
    let base_value =
        rects.iter().find(|(text, _)| text.contains("-6")).map(|(_, rect)| *rect).expect("base value rect");
    assert!(
        !live.intersects(base_value),
        "the live readout gets its own line instead of covering the base value: live {live:?}, base {base_value:?}"
    );
}

/// Clicking a mapped parameter in a generated list opens its mapping menu; Delete unmaps it.
#[test]
fn clicking_a_mapped_parameter_in_a_generated_list_offers_delete() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let detail = generated_list_detail(&project);
    let mut harness = panel_harness_tall(detail, 300.0);
    harness.run();
    harness.get_by_label("Gain mapped by LFO").click();
    harness.run();
    harness.get_by_label("Unmap Gain from LFO slot 1").click();
    harness.run();
    let actions = harness.state();
    let unmap =
        actions.iter().find(|a| a.id == "lfo.unmap").unwrap_or_else(|| panic!("no lfo.unmap action in {actions:?}"));
    assert_eq!(unmap.params["track"], 1);
    assert_eq!(unmap.params["device"], 0);
    assert_eq!(unmap.params["slot"], 1);
}

/// The panel of an LFO mapped to a Utility's Gain, with the mapping's menu open: from the mapped
/// parameter, or from the LFO's own row.
fn with_the_mapping_menu_open(from_the_lfo: bool) -> egui_kittest::Harness<'static, Vec<Action>> {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let mut harness = panel_harness_tall(build(&project, Some(TrackId(1)), None), 500.0);
    harness.run();
    if from_the_lfo {
        harness.get_by_label("LFO slot 1 drives Gain of Utility").click_secondary();
    } else {
        harness.get_by_label("Gain mapped by LFO").click();
    }
    harness.run();
    harness
}

/// The `lfo.*` actions sent since the last call: a press on a panel may also select its device.
fn lfo_actions(harness: &mut egui_kittest::Harness<'static, Vec<Action>>) -> Vec<Action> {
    std::mem::take(harness.state_mut()).into_iter().filter(|a| a.id.starts_with("lfo.")).collect()
}

/// A mapping's menu, opened from the parameter or from the LFO, types its range and turns its
/// polarity, each writing only what it changes, and stays open meanwhile.
#[test]
fn a_mappings_menu_edits_its_range_and_polarity() {
    use egui_kittest::kittest::Queryable;
    for from_the_lfo in [false, true] {
        let mut harness = with_the_mapping_menu_open(from_the_lfo);
        for (end, text, expected) in [("Minimum", "35", (0.35, 0.8)), ("Maximum", "10 %", (0.2, 0.1))] {
            let field = format!("{end} of Gain from LFO slot 1 value");
            harness.get_by_label(&field).click();
            harness.run();
            harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            harness.run();
            harness.get_by_label(&field).type_text(text);
            harness.run();
            harness.key_press(egui::Key::Enter);
            harness.run();
            let edits = lfo_actions(&mut harness);
            let [edit] = edits.as_slice() else { panic!("one edit for {end}: {edits:?}") };
            assert_eq!(edit.id, "lfo.setRange");
            assert_eq!(
                (edit.params["min"].as_f64(), edit.params["max"].as_f64()),
                (Some(expected.0), Some(expected.1))
            );
            assert_eq!((&edit.params["device"], &edit.params["slot"]), (&json!(0), &json!(1)));
            assert_eq!(edit.params["bipolar"], true, "the polarity stays");
        }
        harness.get_by_label("Bipolar modulation of Gain from LFO slot 1").click();
        harness.run();
        let edits = lfo_actions(&mut harness);
        let [edit] = edits.as_slice() else { panic!("one edit for the polarity: {edits:?}") };
        assert_eq!((edit.id, &edit.params["bipolar"]), ("lfo.setRange", &json!(false)));
        assert_eq!((edit.params["min"].as_f64(), edit.params["max"].as_f64()), (Some(0.2), Some(0.8)));
        assert!(harness.query_by_label("Unmap Gain from LFO slot 1").is_some(), "the menu stays open");
        harness.get_by_label("Unmap Gain from LFO slot 1").click();
        harness.run();
        assert_eq!(lfo_actions(&mut harness).iter().map(|a| a.id).collect::<Vec<_>>(), ["lfo.unmap"]);
        assert!(harness.query_by_label("Unmap Gain from LFO slot 1").is_none(), "Delete closes it");
    }
}

/// Dragging an end of the range in the menu is one gesture, so one undo step.
#[test]
fn dragging_a_range_in_a_mappings_menu_is_one_gesture() {
    use egui_kittest::kittest::Queryable;
    let mut harness = with_the_mapping_menu_open(false);
    let rail = harness.get_by_label("Minimum of Gain from LFO slot 1").rect();
    harness.hover_at(rail.center());
    harness.step();
    harness.drag_at(rail.center());
    harness.step();
    for part in [0.6, 0.7, 0.8] {
        harness.hover_at(egui::pos2(rail.left() + rail.width() * part, rail.center().y));
        harness.step();
    }
    harness.drop_at(egui::pos2(rail.left() + rail.width() * 0.8, rail.center().y));
    harness.run();
    let edits: Vec<&Action> = harness.state().iter().filter(|a| a.id == "lfo.setRange").collect();
    assert!(edits.len() > 1, "the range follows the pointer: {:?}", harness.state());
    let gesture = &edits[0].params["gesture"];
    assert!(gesture.is_string(), "a drag has a gesture: {edits:?}");
    for edit in &edits {
        assert_eq!(&edit.params["gesture"], gesture);
        assert_eq!(edit.params["max"].as_f64(), Some(0.8), "the other end stays");
    }
}

/// "Choose another target" starts Map mode for the mapping's slot, and a click on another parameter
/// moves the slot there, leaving the range to the command, which keeps it.
#[test]
fn a_mappings_menu_moves_its_slot_to_another_parameter() {
    use egui_kittest::kittest::Queryable;
    for from_the_lfo in [false, true] {
        let mut harness = with_the_mapping_menu_open(from_the_lfo);
        harness.get_by_label("Choose another target for LFO slot 1").click();
        harness.run();
        assert!(harness.query_by_label("Unmap Gain from LFO slot 1").is_none(), "the menu closes");
        assert!(harness.query_by_label("Cancel mapping LFO slot 1").is_some(), "the slot waits for its target");
        let before = lfo_actions(&mut harness);
        assert!(before.is_empty(), "nothing changes before a target is picked: {before:?}");
        harness.get_by_label("Map Width to LFO slot 1").click();
        harness.run();
        let actions = lfo_actions(&mut harness);
        let [mapped] = actions.as_slice() else { panic!("one action: {actions:?}") };
        assert_eq!(mapped.id, "lfo.map");
        assert_eq!((&mapped.params["slot"], &mapped.params["param"]), (&json!(1), &json!("width")));
        assert!(mapped.params.get("min").is_none() && mapped.params.get("max").is_none());
        assert!(harness.query_by_label("Cancel mapping LFO slot 1").is_none(), "Map mode ends");
    }
}

/// Clicking a mapped canvas control opens its mapping menu; Delete unmaps it.
#[test]
fn clicking_a_mapped_canvas_control_offers_delete() {
    use egui_kittest::kittest::Queryable;
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(2400.0, 220.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
    harness.run();
    harness.get_by_label("Shape mapped by LFO").click();
    harness.run();
    harness.get_by_label("Unmap Shape from LFO slot 1").click();
    harness.run();
    let actions = harness.state();
    let unmap =
        actions.iter().find(|a| a.id == "lfo.unmap").unwrap_or_else(|| panic!("no lfo.unmap action in {actions:?}"));
    assert_eq!(unmap.params["track"], 1);
    assert_eq!(unmap.params["device"], 0);
    assert_eq!(unmap.params["slot"], 1);
}

/// Clicking a mapped canvas control while Map mode is active opens its inspection menu instead of
/// remapping it; Delete unmaps it and no duplicate `lfo.map` is emitted.
#[test]
fn clicking_a_mapped_canvas_control_in_map_mode_unmaps_without_remapping() {
    use egui_kittest::kittest::Queryable;
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(2400.0, 220.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    assert_eq!(
        harness.query_all_by_label("Map Shape to LFO slot 1").count(),
        0,
        "the already-mapped Shape is not offered as a duplicate target"
    );
    harness.get_by_label("Shape mapped by LFO").click();
    harness.run();
    assert!(harness.query_by_label("Unmap Shape from LFO slot 1").is_some());
    assert!(!harness.state().iter().any(|action| action.id == "lfo.map"));
    harness.get_by_label("Unmap Shape from LFO slot 1").click();
    harness.run();
    assert!(harness.state().iter().any(|action| action.id == "lfo.unmap"));
}

#[test]
fn the_lfo_panel_traces_the_live_engine_scope() {
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("Subtractive", DeviceKind::Builtin("subtractive".into())));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.assign_ids().unwrap();
    let mut renderer = suhina_engine::Renderer::build(
        &project,
        suhina_engine::RenderInputs::new(suhina_device_registry::factory()),
        48_000,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor();
    let mut block = vec![0.0f32; 4800 * 2];
    let draw = |project: &Project, monitor: &std::sync::Arc<suhina_engine::MeterMonitor>| {
        let mut detail = build(project, Some(TrackId(1)), None);
        if let Detail::Devices(chain) = &mut detail {
            give_host_values(&mut chain.devices, None, &|_| 0, &mut |at| monitor.readouts(TrackId(1), &at.0));
        }
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(2200.0, 220.0))),
                ..Default::default()
            },
            |ui| {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::unique("lfo-scope-monitor"), std::sync::Arc::clone(monitor));
                });
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
            },
        );
        output.textures_delta.clear();
        let mut traces = Vec::new();
        fn collect(shape: &egui::Shape, traces: &mut Vec<Vec<Pos2>>) {
            match shape {
                egui::Shape::Path(path) if path.points.len() > 8 => traces.push(path.points.clone()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, traces)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut traces);
        }
        // The widest path is the LFO scope's scrolling history (knob arcs are much narrower).
        let width = |p: &Vec<Pos2>| p.last().unwrap().x - p.first().unwrap().x;
        traces
            .into_iter()
            .filter(|points| points.len() <= 153 && width(points) > 0.0 && width(points) <= 152.5)
            .max_by(|a, b| width(a).total_cmp(&width(b)))
            .unwrap_or_default()
    };
    // The panel claims the scope watch on its first frame; then the engine appends history.
    let _ = draw(&project, &monitor);
    for _ in 0..12 {
        renderer.process(&mut block);
    }
    let first = draw(&project, &monitor);
    let readouts = monitor.readouts(TrackId(1), &[1]).expect("the engine published the LFO's readouts");
    assert_eq!(readouts[6], 1.0, "the LFO reports playing");
    assert!(first.len() > 8, "the LFO panel draws the scope history: {}", first.len());
    for _ in 0..6 {
        renderer.process(&mut block);
    }
    let second = draw(&project, &monitor);
    assert!(second.len() > 8);
    assert_ne!(first, second, "the scrolling history moves as the engine appends samples");
}

/// Map mode marks every mapped parameter in a generated list with the active LFO's badge, and
/// exiting Map mode clears the badges again.
#[test]
fn map_mode_marks_mapped_generated_parameters_until_exited() {
    let (project, source, _) = lfo_project(true);
    let detail = generated_list_detail(&project);
    let context = egui::Context::default();
    let rings = |context: &egui::Context| -> usize {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 360.0))),
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show_row(ui, &detail, &[], &mut Vec::new(), &mut Vec::new());
            },
        );
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, rings: &mut usize) {
            match shape {
                egui::Shape::Circle(circle) if (circle.radius - 4.5).abs() < 0.01 && circle.stroke.width > 1.5 => {
                    *rings += 1;
                }
                egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, rings)),
                _ => {}
            }
        }
        let mut rings = 0;
        for shape in &output.shapes {
            collect(&shape.shape, &mut rings);
        }
        rings
    };
    crate::detail::lfo_modulation::arm(&context, TrackId(1), &DeviceAt::at(0), source, 1);
    assert_eq!(rings(&context), 1, "the mapped Gain shows the active Map-mode badge");
    crate::detail::lfo_modulation::disarm(&context);
    assert_eq!(rings(&context), 0, "exiting Map mode clears the badge");
}

/// While Map mode is active, clicking an already-mapped parameter opens its inspection menu
/// instead of remapping it; the menu's Delete unmaps it without emitting a duplicate `lfo.map`.
#[test]
fn clicking_a_mapped_parameter_in_map_mode_unmaps_without_remapping() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let detail = generated_list_detail(&project);
    let mut harness = panel_harness_tall(detail, 300.0);
    harness.run();
    harness.get_by_label("Map LFO slot 1").click();
    harness.run();
    assert_eq!(
        harness.query_all_by_label("Map Gain to LFO slot 1").count(),
        0,
        "an already-mapped parameter is not offered as a duplicate mapping target"
    );
    harness.get_by_label("Gain mapped by LFO").click();
    harness.run();
    assert!(
        harness.query_by_label("Unmap Gain from LFO slot 1").is_some(),
        "clicking a mapped parameter in Map mode inspects it with an unmap action"
    );
    assert!(
        !harness.state().iter().any(|action| action.id == "lfo.map"),
        "clicking a mapped parameter never emits a duplicate mapping: {:?}",
        harness.state()
    );
    harness.get_by_label("Unmap Gain from LFO slot 1").click();
    harness.run();
    let unmap = harness.state().iter().find(|a| a.id == "lfo.unmap").unwrap_or_else(|| panic!("no lfo.unmap action"));
    assert_eq!(unmap.params["slot"], 1);
}

/// Dragging a mapped generated-list knob edits the base anchor through `device.setParam` and
/// never remaps or turns the drag into an unmap menu action.
#[test]
fn dragging_a_mapped_generated_knob_edits_its_base() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let detail = generated_list_detail(&project);
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1000.0, 300.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                show_row(ui, &detail, &[], actions, &mut Vec::new());
            },
            Vec::new(),
        );
    harness.run();
    let at = harness.get_by_label("Gain mapped by LFO").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    harness.hover_at(at + egui::vec2(40.0, 0.0));
    harness.run();
    harness.hover_at(at + egui::vec2(80.0, 0.0));
    harness.run();
    harness.drop_at(at + egui::vec2(80.0, 0.0));
    harness.run();
    let actions = harness.state();
    let edits: Vec<&Action> =
        actions.iter().filter(|a| a.id == "device.setParam" && a.params["param"] == "gain").collect();
    assert!(!edits.is_empty(), "dragging the mapped Gain edits its base: {actions:?}");
    assert!(
        edits.iter().any(|a| a.params["value"].as_f64().is_some_and(|v| v > 0.0)),
        "the dragged base follows the pointer: {edits:?}"
    );
    assert!(edits.iter().all(|a| a.params["gesture"].as_str().is_some_and(|g| g.contains("gain"))));
    assert!(!actions.iter().any(|a| a.id == "lfo.map" || a.id == "lfo.unmap"), "drag never remaps: {actions:?}");
}

/// Hosted clip-host devices clear their live modulation fields when the monitor is gone.
#[test]
fn follow_modulation_clears_stale_clip_host_feedback() {
    let (mut project, _source, _target) = lfo_plugin_project();
    project.channels[0].devices[1].clip_host = true;
    let mut detail = build_with_configured(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(listing(PluginStatus::Running)),
        crate::detail::device_widgets::Lists::default(),
        Some((TrackId(1), DeviceAt(vec![1]))),
    );
    let Detail::Devices(chain) = &mut detail else { panic!("expected the chain") };
    let host = chain.hosts.first_mut().expect("clip host shown separately");
    assert_eq!(host.modulated_params.len(), 1);
    host.modulated_params[0].effective = Some(7.0);
    host.modulated_params[0].clamped = 2;
    if let Some(parameter) = host.graph.as_mut().and_then(|g| g.parameters.iter_mut().find(|p| p.id == "1")) {
        parameter.modulation =
            Some(ParamModulation { effective: 7.0, delta: 7.0 - parameter.value, normalized_delta: 0.0, clamped: 2 });
    }
    detail.follow_modulation(&project, None);
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let host = &chain.hosts[0];
    assert!(host.modulated_params[0].effective.is_none());
    assert_eq!(host.modulated_params[0].clamped, 0);
    let parameter = host.graph.as_ref().and_then(|g| g.parameters.iter().find(|p| p.id == "1")).expect("parameter");
    assert!(parameter.modulation.is_none());
}

/// A mapped plug-in parameter without a running report (a resting frozen track, or no player)
/// gets its name, bounds and monitor key from the session's cached listing, not numeric ID/0..1.
#[test]
fn a_mapped_plugin_parameter_without_a_report_uses_the_cached_listing_metadata() {
    let (project, _, _) = lfo_plugin_project();
    let listed = suhina_plugins::ParamInfo {
        id: 1,
        name: "Cutoff".into(),
        group: String::new(),
        min: 20.0,
        max: 20_000.0,
        default: 1_000.0,
        value: 1_000.0,
        text: "1000 Hz".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let detail = build_with_plugin_params(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| None,
        &mut |track, path| (track == TrackId(1) && path == [1]).then(|| vec![listed.clone()]),
        crate::detail::device_widgets::Lists::default(),
        None,
    );
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let plugin = &chain.devices[1];
    assert_eq!(plugin.modulated_params.len(), 1);
    let mapped = &plugin.modulated_params[0];
    assert_eq!((mapped.min_bound, mapped.max_bound), (20.0, 20_000.0));
    assert_eq!(mapped.monitor_index, Some(1));
    let slot = chain.devices[0].lfo_slots.iter().find(|s| s.slot == 1).and_then(|s| s.mapping.as_ref()).unwrap();
    assert_eq!(slot.param_name, "Cutoff");
    assert_eq!((slot.min_bound, slot.max_bound), (20.0, 20_000.0));
    assert_eq!(slot.monitor_index, Some(1));
}

/// The expanded panel's polarity toggle names its state for assistive readers and flips it.
#[test]
fn the_expanded_polarity_toggle_names_its_state_and_toggles() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!("expected the chain") };
    let device = chain.devices[0].clone();
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(egui::vec2(1200.0, 600.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_ui_state(
            move |ui, actions: &mut Vec<Action>| {
                let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 600.0));
                crate::detail::detail_view::show_expanded(ui, area, area, TrackId(1), &device, actions, false);
            },
            Vec::new(),
        );
    harness.run();
    assert!(harness.query_by_label("LFO slot 1 polarity: bipolar").is_some());
    harness.get_by_label("LFO slot 1 polarity: bipolar").click();
    harness.run();
    let action = harness
        .state()
        .iter()
        .find(|action| action.id == "lfo.setRange" && action.params["bipolar"] == json!(false))
        .unwrap_or_else(|| panic!("the polarity toggle emits lfo.setRange: {:?}", harness.state()));
    assert_eq!((action.params["slot"].clone(), action.params["bipolar"].clone()), (json!(1), json!(false)));
}

/// The compact LFO panel carries the live scope, primary shape/timing/range controls, Hold and
/// Retrigger and the mapping summary; the advanced fade-in and shaping dials belong to the
/// expanded panel, where Smooth and Jitter stay available while Sync is on.
#[test]
fn lfo_panel_splits_primary_and_advanced_controls_between_views() {
    let panel = suhina_device_registry::panel("lfo").expect("lfo panel");
    let compact = panel.ui.clone().expect("compact");
    let expanded = panel.expanded.clone().expect("expanded");
    assert_eq!(compact.size, [560.0, 168.0], "the compact LFO panel takes less horizontal space");
    let mappings = compact.controls.iter().find(|c| c.id == "lfo_mappings").expect("compact mappings");
    assert_eq!(mappings.bounds, [4.0, 94.0, 552.0, 68.0], "the compact mapping rows are narrower");
    for control in &compact.controls {
        assert!(
            control.bounds[0] + control.bounds[2] <= compact.size[0],
            "{} fits inside the compact LFO canvas",
            control.id
        );
    }
    for id in
        ["lfo_scope", "wave", "sync", "time", "rate", "depth", "offset", "phase", "hold", "retrigger", "lfo_mappings"]
    {
        assert!(compact.controls.iter().any(|c| c.id == id), "compact LFO panel has {id}");
    }
    for id in ["delay", "attack", "smooth", "jitter"] {
        assert!(!compact.controls.iter().any(|c| c.id == id), "compact LFO panel leaves {id} to the expanded panel");
        let control =
            expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("expanded LFO panel missing {id}"));
        assert!(control.visible_when.is_none(), "expanded {id} must stay visible with Sync on");
    }
    for id in [
        "lfo_scope",
        "wave",
        "sync",
        "time",
        "rate",
        "depth",
        "offset",
        "phase",
        "delay",
        "attack",
        "smooth",
        "jitter",
        "hold",
        "retrigger",
        "lfo_mappings",
    ] {
        assert!(expanded.controls.iter().any(|c| c.id == id), "expanded LFO panel has {id}");
    }
}

/// A mapping targeting an `.sd` graph caches the engine parameter index at model build so
/// per-frame live feedback never re-parses the graph.
#[test]
fn an_sd_target_mapping_caches_its_monitor_parameter_index() {
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node};

    let mut graph = DeviceGraph::new("org.example.two", "Two Gain", DeviceRole::Effect);
    graph.parameters.push(suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 2.0), 1.0));
    graph.parameters.push(suhina_device_sdk::Parameter::new("mix", "Mix", (0.0, 1.0), 0.5));
    graph.nodes =
        vec![Node::audio_input("in"), Node::gain("g1", "gain"), Node::gain("g2", "mix"), Node::audio_output("out")];
    graph.connections = vec![Connection::new("in", "g1"), Connection::new("g1", "g2"), Connection::new("g2", "out")];
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device {
        state: graph.to_sd().ok().map(String::into_bytes).map(Into::into),
        ..Device::new("Two Gain", DeviceKind::Sd)
    });
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.assign_ids().unwrap();
    let target = project.channels[0].devices[0].id;
    let source = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "mix".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!("expected devices") };
    assert_eq!(chain.devices[0].modulated_params[0].monitor_index, Some(1));
    let slot = chain.devices[1].lfo_slots.iter().find(|s| s.slot == 1).and_then(|s| s.mapping.as_ref()).unwrap();
    assert_eq!(slot.monitor_index, Some(1));
}

/// A mapped plug-in parameter hidden in Configure's dialog (or from the generated panel) gets its
/// name, range and monitor key from the full plug-in listing.
#[test]
fn a_hidden_mapped_plugin_parameter_uses_the_listed_metadata() {
    let (mut project, source, target) = lfo_plugin_project();
    project.modulations.clear();
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "3".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let hidden = suhina_plugins::ParamInfo {
        id: 3,
        name: "Secret Cutoff".into(),
        group: String::new(),
        min: 20.0,
        max: 20_000.0,
        default: 1_000.0,
        value: 1_000.0,
        text: "1000 Hz".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: true,
    };
    let report = PluginReport { params: Some(vec![hidden].into()), ..listing(PluginStatus::Running) };
    let detail = build_with(
        &project,
        Some(TrackId(1)),
        None,
        &mut |_, _| Some(report.clone()),
        crate::detail::device_widgets::Lists::default(),
    );
    let Detail::Devices(chain) = &detail else { panic!("expected the chain") };
    let plugin = &chain.devices[1];
    assert!(plugin.graph.as_ref().unwrap().parameters.is_empty(), "the hidden parameter is not in the panel");
    let mapped = plugin.modulated_params.iter().find(|m| m.param == "3").expect("mapped box");
    assert_eq!((mapped.min_bound, mapped.max_bound), (20.0, 20_000.0));
    assert_eq!(mapped.monitor_index, Some(3));
    let slot = chain.devices[0].lfo_slots.iter().find(|s| s.slot == 1).and_then(|s| s.mapping.as_ref()).unwrap();
    assert_eq!(slot.param_name, "Secret Cutoff");
    assert_eq!((slot.min_bound, slot.max_bound), (20.0, 20_000.0));
    assert_eq!(slot.monitor_index, Some(3));
    assert_eq!((slot.shape.min, slot.shape.max), (20.0, 20_000.0));
}

/// A plain click on a mapped vertical slider opens the mapping menu instead of writing its base;
/// dragging it still edits the base.
#[test]
fn a_plain_click_on_a_mapped_vertical_slider_opens_the_menu_without_writing_the_base() {
    use egui_kittest::kittest::Queryable;
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, Parameter, ParameterControl};
    let mut graph = DeviceGraph::new("org.test.vertical", "Vertical", DeviceRole::Effect);
    let mut parameter = Parameter::new("gain", "Gain", (0.0, 1.0), 0.5);
    parameter.control = ParameterControl::VerticalSlider;
    parameter.ui.size = Some([80.0, 160.0]);
    parameter.ui.label_position = suhina_device_sdk::LabelPosition::Top;
    graph.parameters.push(parameter);
    graph.nodes = vec![Node::audio_input("in"), Node::gain("gain", "gain"), Node::audio_output("out")];
    graph.connections = vec![Connection::new("in", "gain"), Connection::new("gain", "out")];
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device {
        params: vec![DeviceParam::new("sync", 1.0)],
        ..Device::new("LFO", DeviceKind::Builtin("lfo".into()))
    });
    project.channels[0].devices.push(Device {
        state: graph.to_sd().ok().map(String::into_bytes).map(Into::into),
        ..Device::new("Vertical", DeviceKind::Sd)
    });
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(suhina_engine::model::ModulationMapping {
        source,
        target,
        slot: 1,
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let detail = build(&project, Some(TrackId(1)), None);
    let mut harness = panel_harness_tall(detail.clone(), 400.0);
    harness.run();
    let at = harness.get_by_label("Gain mapped by LFO").rect().center();
    harness.hover_at(at);
    harness.run();
    // A real click is separate press and release frames; the press frame must not commit a
    // device.setParam action before the release opens the mapping menu.
    harness.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    harness.step();
    assert!(
        !harness.state().iter().any(|a| a.id == "device.setParam" && a.params["param"] == "gain"),
        "the press frame alone writes nothing: {:?}",
        harness.state()
    );
    harness.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    harness.step();
    harness.run();
    assert!(harness.query_by_label("Unmap Gain from LFO slot 1").is_some(), "the click opens the mapping menu");
    assert!(
        !harness.state().iter().any(|a| a.id == "device.setParam" && a.params["param"] == "gain"),
        "a plain click never writes the slider's base value: {:?}",
        harness.state()
    );

    let mut harness = panel_harness_tall(detail, 400.0);
    harness.run();
    let at = harness.get_by_label("Gain mapped by LFO").rect().center();
    harness.hover_at(at);
    harness.run();
    harness.drag_at(at);
    harness.run();
    harness.hover_at(at + egui::vec2(0.0, -30.0));
    harness.run();
    harness.hover_at(at + egui::vec2(0.0, -60.0));
    harness.run();
    harness.drop_at(at + egui::vec2(0.0, -60.0));
    harness.run();
    let edits: Vec<&Action> =
        harness.state().iter().filter(|a| a.id == "device.setParam" && a.params["param"] == "gain").collect();
    assert!(!edits.is_empty(), "dragging the vertical slider edits its base: {:?}", harness.state());
}

/// Removing the armed LFO cancels Map mode even when another LFO shifts into its address.
#[test]
fn removing_the_armed_lfo_cancels_map_mode_even_when_another_takes_its_address() {
    use crate::detail::lfo_modulation::{arm, armed, validate_armed};
    let mut project = suhina_test_support::with_ids(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids(),
    );
    project.channels[0].devices.push(Device::new("LFO A", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("LFO B", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices.push(Device::new("Utility", DeviceKind::Builtin("utility".into())));
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let replacement = project.channels[0].devices[1].id;
    let context = egui::Context::default();
    arm(&context, TrackId(1), &DeviceAt::at(0), source, 1);
    assert_eq!(armed(&context).unwrap().source_id, source);
    // Remove A: B shifts to address 0 and is still an LFO, but has another stable id.
    project.channels[0].devices.remove(0);
    validate_armed(&context, Some(&project));
    assert!(armed(&context).is_none(), "removing A cancels Map mode instead of arming B");
    // Arming B at the same address is a distinct, valid identity.
    arm(&context, TrackId(1), &DeviceAt::at(0), replacement, 2);
    validate_armed(&context, Some(&project));
    assert_eq!(armed(&context).map(|a| a.source_id), Some(replacement));
}

/// Clicking a mapped generated-list value control opens its mapping menu and releases kit
/// value-key ownership, so ArrowUp does not edit the base behind the menu.
#[test]
fn clicking_a_mapped_generated_parameter_releases_value_keys_so_arrows_do_not_edit() {
    use egui_kittest::kittest::Queryable;
    let (project, _, _) = lfo_project(true);
    let detail = generated_list_detail(&project);
    let mut harness = panel_harness_tall(detail, 300.0);
    harness.run();
    harness.get_by_label("Gain mapped by LFO").click();
    harness.run();
    assert!(harness.query_by_label("Unmap Gain from LFO slot 1").is_some(), "the menu is open");
    assert!(!crate::kit::widgets::value_active(&harness.ctx), "the mapped click released value keys");
    harness.state_mut().clear();
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    assert!(
        !harness.state().iter().any(|a| a.id == "device.setParam" && a.params["param"] == "gain"),
        "ArrowUp must not edit behind the menu: {:?}",
        harness.state()
    );
}

/// Escape cancels an armed Map mode even when a non-text control holds egui focus.
#[test]
fn escape_cancels_map_mode_even_when_a_non_text_control_has_focus() {
    let ctx = egui::Context::default();
    let source = suhina_engine::model::DeviceId(1);
    crate::detail::lfo_modulation::arm(&ctx, TrackId(1), &DeviceAt::at(0), source, 1);
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        },
        |ui| {
            let response = ui.interact(
                Rect::from_min_size(Pos2::ZERO, Vec2::splat(40.0)),
                egui::Id::unique("non-text-focused"),
                egui::Sense::click(),
            );
            response.request_focus();
            assert!(ui.ctx().egui_wants_keyboard_input());
            crate::detail::lfo_modulation::handle_escape(ui.ctx());
        },
    );
    output.textures_delta.clear();
    assert!(crate::detail::lfo_modulation::armed(&ctx).is_none(), "a focused button does not own Escape");
}

/// Escape belongs to a focused text field on the frame egui has already dropped that focus, so
/// Map mode stays armed and the press is left for the field.
#[test]
fn escape_is_left_to_a_text_edit_on_the_frame_it_loses_focus() {
    let ctx = egui::Context::default();
    let source = suhina_engine::model::DeviceId(1);
    crate::detail::lfo_modulation::arm(&ctx, TrackId(1), &DeviceAt::at(0), source, 1);
    let mut text = String::from("name");
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let field = ui.add(egui::TextEdit::singleline(&mut text));
        field.request_focus();
        crate::kit::widgets::note_text_edit_focus(ui.ctx());
    });
    output.textures_delta.clear();
    assert!(ctx.text_edit_focused());
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        },
        |ui| {
            assert!(!ui.ctx().text_edit_focused(), "egui dropped the focus before widgets see Escape");
            crate::detail::lfo_modulation::handle_escape(ui.ctx());
            assert!(ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)), "Escape is left to the field");
        },
    );
    output.textures_delta.clear();
    assert!(
        crate::detail::lfo_modulation::armed(&ctx).is_some(),
        "Map mode stays armed while a text field owns Escape"
    );
}

/// A drum kit on a track with pads 1 (an FM Synth) and 2 (a Sampler with no sample) filled and
/// the others empty, and one return.
fn kit_project() -> Project {
    use suhina_engine::model::{Branch, Channel, ChannelId, Track};
    let mut project = Project::default();
    project.tracks.push(Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "T") });
    let mut channel = Channel::new(ChannelId(1), "T");
    let mut pads: Vec<Branch> = (0..128).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    pads[0].velocity_high = 90;
    pads[0].devices.push(Device::new("FM Synth", DeviceKind::Builtin("fm-synth".into())));
    pads[1].devices.push(Device::new("Sampler", DeviceKind::Builtin("sampler".into())));
    channel.devices = vec![Device::drum_kit("Kit", pads)];
    project.channels.push(channel);
    assert!(project.assign_ids().is_ok());
    project
}

/// A pad's play button sounds the pad and leaves the selection where it was; a pad with nothing
/// to sound has none to press, and a click in its place picks the pad.
#[test]
fn a_pads_play_button_sounds_it_without_picking_it() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let Detail::Devices(chain) = build(&kit_project(), Some(TrackId(1)), None) else { panic!("the track's devices") };
    let at = chain.devices[0].at.clone();
    let detail = Detail::Devices(chain);
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(900.0, 300.0)).build_ui_state(
        move |ui, actions: &mut Vec<Action>| {
            let _frame = crate::kit::native_css::frame(ui);
            let _window = crate::kit::element::WINDOW.enter();
            show_row(ui, &detail, &[], actions, &mut Vec::new());
        },
        Vec::new(),
    );
    harness.run_steps(3);
    let picked = |harness: &Harness<'_, Vec<Action>>| {
        harness.ctx.data(|d| d.get_temp::<usize>(Id::unique(("group-branch", 1u64, &at))))
    };
    let pad = |harness: &Harness<'_, Vec<Action>>, name: &str| harness.get_by_label_contains(name).rect();
    // Pick pad 3, so that a play button that picked its own pad would show.
    harness.get_by_label_contains("Pad 3 ").click();
    harness.run();
    let selected = picked(&harness);
    assert_eq!(selected, Some(2));
    harness.state_mut().clear();
    let play = harness.get_by_label("Play pad 1").rect();
    assert!(pad(&harness, "Pad 1 ").contains_rect(play), "the button is on its pad");
    harness.get_by_label("Play pad 1").click();
    harness.run();
    let played: Vec<_> = harness.state().iter().map(|a| (a.id, a.params["key"].as_u64())).collect();
    assert_eq!(played, [("preview.noteOn", Some(0))]);
    assert_eq!(harness.state()[0].params["velocity"], 90, "inside the pad's own velocity range");
    assert_eq!(picked(&harness), selected, "the selection stays");
    // Pad 2's Sampler has no sample and pad 3 is empty.
    assert!(harness.query_by_label("Play pad 2").is_none());
    assert!(harness.query_by_label("Play pad 3").is_none());
    let there = pad(&harness, "Pad 2 ").min + (play.center() - pad(&harness, "Pad 1 ").min);
    harness.hover_at(there);
    harness.run();
    harness.drag_at(there);
    harness.run();
    harness.drop_at(there);
    harness.run();
    assert_eq!(picked(&harness), Some(1), "a click there picks the pad");
}
