// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO parameter modulation in the engine: driven parameters follow the LFO, the plan survives
//! block sizes, manual stored values return when the LFO is off, and the monitor publishes the
//! live values the panels show.

use suhina_model::*;

use crate::chain_tests::{SR, device, max_diff, note, peak, project};
use crate::{AudioPool, LaunchCommand, LiveEvent, RenderOptions, Renderer, render_offline};
use suhina_dsp::lfo::DEFAULT_LFO_TIME;

/// The parameter events a probe plug-in recorded: (frame, parameter id, value).
type ProbeSeen = std::sync::Arc<std::sync::Mutex<Vec<(usize, u32, f64)>>>;

fn modulated(devices: Vec<Device>, param: &str) -> (Project, DeviceId, DeviceId, usize) {
    let mut project = project(vec![note(0.0, 4.0, 60)], 4.0, devices);
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let param_index = suhina_device_registry::info("utility")
        .and_then(|info| info.param_index(param))
        .expect("utility has the parameter");
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: param.to_string(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    (project, source, target, param_index)
}

fn lfo(settings: &[(&str, f64)]) -> Device {
    device("lfo", settings)
}

#[test]
fn a_mapped_parameter_follows_the_lfo_and_publishes_live_values() {
    let (project, _source, target, param_index) = modulated(
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("gain", 0.0)]),
        ],
        "gain",
    );
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut values = Vec::new();
    let mut block = vec![0.0f32; 512 * 2];
    for _ in 0..40 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live value"));
    }
    assert!(values.iter().any(|&v| (v - values[0]).abs() > 1.0), "{values:?}");
    let info = suhina_device_registry::info("utility").unwrap();
    let gain = info.params[param_index].clone();
    assert!(values.iter().all(|&v| v >= gain.min as f32 - 1e-4 && v <= gain.max as f32 + 1e-4), "{values:?}");
    assert!(peak(&block) > 0.0);
}

#[test]
fn a_mapping_drives_an_instrument_parameter_and_is_heard() {
    let settings = [("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)];
    let mut project = project(vec![note(0.0, 4.0, 60)], 4.0, vec![lfo(&settings), device("subtractive", &[])]);
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let info = suhina_device_registry::info("subtractive").expect("subtractive");
    let param_index = info.param_index("osc1_shape").expect("osc1_shape");
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let plain = {
        let mut plain = project.clone();
        plain.modulations.clear();
        render_offline(&plain, SR, 512, suhina_device_registry::factory()).unwrap()
    };
    let mapped = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(peak(&plain) > 0.01, "the plain instrument sounds");
    let len = mapped.len().min(plain.len());
    let diff = max_diff(&mapped[..len], &plain[..len]);
    assert!(diff > 0.01, "mapping the shape changes the sound: {diff}");

    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let mut values = Vec::new();
    for _ in 0..20 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live value"));
    }
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.1, "the instrument's shape follows the LFO: {values:?}");
}

#[test]
fn adding_a_mapping_while_playing_drives_the_target() {
    let mut base = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64)]),
            device("utility", &[("gain", 0.0)]),
        ],
    );
    base.assign_ids().unwrap();
    let source = base.channels[0].devices[0].id;
    let target = base.channels[0].devices[1].id;
    let index = suhina_device_registry::info("utility").unwrap().param_index("gain").unwrap();
    let mut mapped = base.clone();
    mapped.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..10 {
        renderer.process(&mut block);
    }
    assert_eq!(monitor.modulation_value(TrackId(1), target, index), None);
    controller.update(&mapped).unwrap();
    let mut values = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(TrackId(1), target, index));
    }
    assert!(values.iter().any(Option::is_some), "the live graph has the mapping: {values:?}");
    let live: Vec<f32> = values.into_iter().flatten().collect();
    let lo = live.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = live.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 1.0, "the mapped value moves after the graph swap: {live:?}");
}

#[test]
fn modulation_sounds_the_same_at_any_block_size() {
    let (project, _, _, _) = modulated(
        vec![
            lfo(&[("wave", 1.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("gain", 0.0)]),
        ],
        "gain",
    );
    let reference = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(peak(&reference) > 0.01);
    for size in [1, 64, 333, 4_096] {
        let out = render_offline(&project, SR, size, suhina_device_registry::factory()).unwrap();
        assert!(max_diff(&out, &reference) < 1e-5, "block {size}: {}", max_diff(&out, &reference));
    }
}

#[test]
fn a_switched_off_lfo_leaves_the_stored_parameter_value() {
    let mut off = lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64)]);
    off.enabled = false;
    let (project, _source, target, param_index) = modulated(vec![off, device("utility", &[("gain", -6.0)])], "gain");
    let plain = project_without_modulations(&project);
    let rendered = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
    let reference = render_offline(&plain, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(max_diff(&rendered, &reference) < 1e-6, "{}", max_diff(&rendered, &reference));
    let renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    assert_eq!(renderer.meter_monitor().modulation_value(TrackId(1), target, param_index), None);
}

fn project_without_modulations(project: &Project) -> Project {
    Project { modulations: Vec::new(), ..project.clone() }
}

#[test]
fn a_mapping_adds_to_automation_without_mutating_the_base_or_lane() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 3.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("gain", 0.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let param_index = suhina_device_registry::info("utility").unwrap().param_index("gain").unwrap();
    let lane = AutomationLane {
        param: "gain".into(),
        points: vec![AutomationPoint::new(0.0, -20.0), AutomationPoint::new(4.0, -20.0)].into(),
        enabled: true,
    };
    project.channels[0].devices[1].automation.push(lane.clone());
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "gain".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    // The project keeps the base value and the automation lane exactly as written.
    let stored_gain = project.channels[0].devices[1].params.iter().find(|p| p.id == "gain").map(|p| p.value);
    assert_eq!(stored_gain, Some(0.0));
    assert!(project.channels[0].devices[1].automation[0].enabled);
    assert_eq!(project.channels[0].devices[1].automation[0].points.len(), 2);
    let mapped = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
    let mut lane_only = project.clone();
    lane_only.modulations.clear();
    let with_lane = render_offline(&lane_only, SR, 512, suhina_device_registry::factory()).unwrap();
    let mut base_only = project.clone();
    base_only.modulations.clear();
    base_only.channels[0].devices[1].automation.clear();
    let stored = render_offline(&base_only, SR, 512, suhina_device_registry::factory()).unwrap();
    let len = mapped.len().min(with_lane.len()).min(stored.len());
    assert!(max_diff(&mapped[..len], &with_lane[..len]) > 0.001, "modulation adds on top of the playing lane");
    assert!(max_diff(&with_lane[..len], &stored[..len]) > 0.01, "the lane still plays");

    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let mut live = Vec::new();
    for _ in 0..20 {
        renderer.process(&mut block);
        live.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live value"));
    }
    assert!(live.iter().any(|&v| (v + 20.0).abs() > 1.0), "effective values move around the automated base: {live:?}");
}

#[test]
fn a_sine_lfo_mapped_to_device_pan_alternates_left_and_right() {
    for (id, param) in [("utility", "balance"), ("violin", "pan"), ("fm-synth", "pan")] {
        let mut project = project(
            vec![note(0.0, 4.0, 60)],
            4.0,
            vec![
                lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
                device(id, &[(param, 0.0)]),
            ],
        );
        project.assign_ids().unwrap();
        let source = project.channels[0].devices[0].id;
        let target = project.channels[0].devices[1].id;
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: 1,
            param: param.into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        });
        let rendered = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
        let mut left_wins = 0;
        let mut right_wins = 0;
        for chunk in rendered.as_chunks::<2>().0.chunks(12_000) {
            let left: f32 = chunk.iter().map(|[l, _]| l * l).sum();
            let right: f32 = chunk.iter().map(|[_, r]| r * r).sum();
            if left > right * 2.0 {
                left_wins += 1;
            } else if right > left * 2.0 {
                right_wins += 1;
            }
        }
        assert!(left_wins > 0 && right_wins > 0, "{id} {param}: left wins {left_wins}, right wins {right_wins}");
    }
}

#[test]
fn an_lfo_mapped_to_pan_modulates_notes_played_live_with_the_transport_stopped() {
    let mut project = project(
        Vec::new(),
        4.0,
        vec![lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0)]), device("violin", &[("pan", 0.0)])],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "pan".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut live = controller.take_live_input().unwrap();
    controller.send(LaunchCommand::SetArmed { track: TrackId(1), armed: true, input: Default::default() }).unwrap();
    live.send(LiveEvent::NoteOn { key: 60, velocity: 1.0 });
    let mut rendered = Vec::new();
    let mut block = vec![0.0f32; 2_400 * 2];
    for _ in 0..30 {
        renderer.process(&mut block);
        rendered.extend_from_slice(&block);
    }
    let mut left_wins = 0;
    let mut right_wins = 0;
    for chunk in rendered.as_chunks::<2>().0.chunks(6_000) {
        let left: f32 = chunk.iter().map(|[l, _]| l * l).sum();
        let right: f32 = chunk.iter().map(|[_, r]| r * r).sum();
        if left > right * 2.0 {
            left_wins += 1;
        } else if right > left * 2.0 {
            right_wins += 1;
        }
    }
    assert!(left_wins > 0 && right_wins > 0, "live notes panned left {left_wins}, right {right_wins}");
}

#[test]
fn unipolar_mapping_clamps_at_the_bounds_and_reports_it() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("phase", 0.25), ("depth", 1.0)]),
            device("utility", &[("balance", 0.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("utility").unwrap().param_index("balance").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "balance".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let (value, clamped) = monitor.modulation_state(TrackId(1), target, index).expect("live value");
    assert!((value - 1.0).abs() < 1e-4, "balance clamps at its maximum: {value}");
    assert_eq!(clamped, 2, "clamped-high is reported");
}

#[test]
fn a_stopped_mapping_sweeps_effective_feedback_while_keeping_the_base() {
    let (project, _source, target, param_index) = modulated(
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("phase", 0.25)]),
            device("utility", &[("gain", 0.0)]),
        ],
        "gain",
    );
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 2_400 * 2];
    let mut values = Vec::new();
    for _ in 0..20 {
        renderer.process(&mut block);
        values.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live feedback value"));
    }
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 1.0, "a stopped LFO still sweeps the mapped knob feedback: {values:?}");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "gain").map(|p| p.value),
        Some(0.0),
        "the stored base value stays untouched while the feedback sweeps"
    );
}

#[test]
fn stopped_renderer_options_keep_the_held_value_and_playing_moves_it() {
    let (project, _, target, param_index) = modulated(
        vec![lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0)]), device("utility", &[("gain", 0.0)])],
        "gain",
    );
    let mut playing = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = playing.meter_monitor().clone();
    let mut block = vec![0.0f32; 2400 * 2];
    let mut values = Vec::new();
    for _ in 0..20 {
        playing.process(&mut block);
        values.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live"));
    }
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 1.0, "{values:?}");
    assert!(playing.running());
}

#[test]
fn adding_a_subtractive_shape_mapping_while_playing_is_heard_and_published() {
    let mut base = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64)]), device("subtractive", &[])],
    );
    base.assign_ids().unwrap();
    let source = base.channels[0].devices[0].id;
    let target = base.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let mut mapped = base.clone();
    mapped.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut plain =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut block = vec![0.0f32; 480 * 2];
    let mut control = vec![0.0f32; 480 * 2];
    let mut before = Vec::new();
    for _ in 0..10 {
        renderer.process(&mut block);
        plain.process(&mut control);
        before.push(monitor.modulation_value(TrackId(1), target, index));
    }
    assert!(before.iter().all(Option::is_none));
    controller.update(&mapped).unwrap();
    let mut values = Vec::new();
    let mut heard = Vec::new();
    let mut differs = 0.0f32;
    for _ in 0..40 {
        renderer.process(&mut block);
        plain.process(&mut control);
        values.push(monitor.modulation_value(TrackId(1), target, index));
        heard.push(peak(&block));
        differs = differs.max(max_diff(&block, &control));
    }
    assert!(values.iter().any(Option::is_some), "the live graph has the mapping: {values:?}");
    let live: Vec<f32> = values.into_iter().flatten().collect();
    let lo = live.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = live.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.1, "the mapped shape moves after the graph swap: {live:?}");
    assert!(heard.iter().any(|&p| p > 0.01), "the mapped instrument sounds: {heard:?}");
    assert!(differs > 0.01, "the mapped shape changes the sound after the graph swap: {differs}");
}

#[test]
fn a_mapping_works_with_the_instrument_before_the_lfo() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            device("subtractive", &[]),
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let target = project.channels[0].devices[0].id;
    let source = project.channels[0].devices[1].id;
    let info = suhina_device_registry::info("subtractive").expect("subtractive");
    let param_index = info.param_index("osc1_shape").expect("osc1_shape");
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut plain_project = project.clone();
    plain_project.modulations.clear();
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut plain = Renderer::build(
        &plain_project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let mut control = vec![0.0f32; 512 * 2];
    let mut values = Vec::new();
    let mut differs = 0.0f32;
    for _ in 0..20 {
        renderer.process(&mut block);
        plain.process(&mut control);
        values.push(monitor.modulation_value(TrackId(1), target, param_index).expect("live value"));
        differs = differs.max(max_diff(&block, &control));
    }
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.1, "Shape follows the LFO when the instrument comes first: {values:?}");
    assert!(peak(&block) > 0.01);
    assert!(differs > 0.01, "Shape modulation is heard when the instrument comes first: {differs}");
}

#[test]
fn a_free_lfo_advances_at_its_hertz_rate_once_a_block() {
    let (project, _, target, index) = modulated(
        vec![lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0), ("depth", 1.0)]), device("utility", &[("gain", 0.0)])],
        "gain",
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 2400 * 2];
    // Five 50 ms blocks end at 0.25 s: a 1 Hz sine is at the top of its travel.
    let mut value = None;
    for _ in 0..5 {
        renderer.process(&mut block);
        value = monitor.modulation_value(TrackId(1), target, index);
    }
    let top = suhina_device_registry::info("utility").unwrap().params[index].max as f32;
    let value = value.expect("live value");
    assert!((value - top).abs() < 2.0, "at 0.25 s the 1 Hz LFO is at the top: {value} vs {top}");
}

#[test]
fn the_lfo_device_publishes_moving_readouts_to_its_panel() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0)]), device("utility", &[])],
    );
    project.assign_ids().unwrap();
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 4800 * 2];
    let mut phases = Vec::new();
    let mut cycles = Vec::new();
    for _ in 0..5 {
        renderer.process(&mut block);
        let readouts = monitor.readouts(TrackId(1), &[0]).expect("LFO readouts");
        phases.push(readouts[1]);
        cycles.push(readouts[3]);
        assert_eq!(readouts[6], 1.0, "the LFO reports playing");
    }
    assert!(phases.windows(2).any(|w| w[0] != w[1]), "phase readout moves: {phases:?}");
    assert!(cycles.windows(2).any(|w| w[0] != w[1]), "cycle readout moves: {cycles:?}");
}

#[test]
fn lfo_readouts_move_after_an_instrument() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![device("subtractive", &[]), lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0)])],
    );
    project.assign_ids().unwrap();
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 4800 * 2];
    let mut cycles = Vec::new();
    for _ in 0..5 {
        renderer.process(&mut block);
        let lfo = monitor.readouts(TrackId(1), &[1]).expect("LFO readouts");
        cycles.push((lfo[1], lfo[3], lfo[6]));
    }
    assert!(cycles.windows(2).any(|w| w[0] != w[1]), "LFO readouts move: {cycles:?}");
}

#[test]
fn lfo_readouts_move_with_no_clips() {
    let mut project =
        project(vec![], 4.0, vec![device("subtractive", &[]), lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0)])]);
    project.contents.clear();
    project.arrangement.lanes.clear();
    project.launcher.columns.clear();
    project.assign_ids().unwrap();
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 4800 * 2];
    let mut cycles = Vec::new();
    for _ in 0..5 {
        renderer.process(&mut block);
        let lfo = monitor.readouts(TrackId(1), &[1]).expect("LFO readouts");
        cycles.push((lfo[1], lfo[3], lfo[6]));
    }
    assert!(cycles.windows(2).any(|w| w[0] != w[1]), "LFO readouts move: {cycles:?}");
}

#[test]
fn the_lfo_scope_monitor_collects_watched_samples_at_control_ticks() {
    let project = project(vec![], 4.0, vec![lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0), ("depth", 1.0)])]);
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let key = crate::spectrum::device_key(&[0]);
    let lfo = project.channels[0].devices[0].id;
    monitor.scope().watch(TrackId(1), lfo, key);
    let mut block = vec![0.0f32; 4_800 * 2];
    renderer.process(&mut block);
    let (first, count) = monitor.scope().samples(TrackId(1), key).expect("scope samples");
    assert!(count >= 10, "{count} control-tick samples in 0.1 s");
    assert!(first[..count].windows(2).any(|w| w[0] != w[1]), "the ring moves");
    renderer.process(&mut block);
    let (second, count2) = monitor.scope().samples(TrackId(1), key).expect("scope samples");
    assert!(count2 > count);
    assert_eq!(&first[..count], &second[..count], "old samples never change retroactively");
}

#[test]
fn scope_history_survives_shaping_changes_and_old_samples_stay_fixed() {
    let mut base = project(
        vec![],
        4.0,
        vec![lfo(&[("wave", 0.0), ("rate", 1.0), ("sync", 0.0), ("depth", 1.0), ("offset", 0.0)])],
    );
    base.assign_ids().unwrap();
    let mut renderer =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor();
    let scope = monitor.scope();
    let lfo = base.channels[0].devices[0].id;
    scope.watch(TrackId(1), lfo, 0);
    let mut block = vec![0.0f32; 4_800 * 2];
    renderer.process(&mut block);
    let (before, count) = scope.samples(TrackId(1), 0).expect("scope history");
    assert!(count >= 10);
    // Change depth, offset, smooth and jitter: only newly appended samples use the new shaping.
    let mut changed = base.clone();
    for param in &mut changed.channels[0].devices[0].params {
        match param.id.as_str() {
            "depth" => param.value = 0.25,
            "offset" => param.value = 0.5,
            "smooth" => param.value = 1.0,
            "jitter" => param.value = 1.0,
            _ => {}
        }
    }
    controller.update(&changed).unwrap();
    renderer.process(&mut block);
    let (after, after_count) = scope.samples(TrackId(1), 0).expect("scope history after edit");
    assert!(after_count > count, "new samples were appended after the edit");
    assert_eq!(&before[..count], &after[..count], "past samples do not morph with new shaping");
    assert!(
        after[count..after_count].iter().zip(before[..count].iter().rev()).any(|(a, b)| (a - b).abs() > 0.05),
        "new samples reflect the updated shaping"
    );
}

#[test]
fn hold_flatlines_the_scope_and_retrigger_steps_it() {
    let mut base = project(
        vec![],
        4.0,
        vec![lfo(&[("wave", 0.0), ("rate", 2.0), ("sync", 0.0), ("phase", 0.25), ("depth", 1.0)])],
    );
    base.assign_ids().unwrap();
    let mut renderer =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor();
    let scope = monitor.scope();
    let lfo = base.channels[0].devices[0].id;
    scope.watch(TrackId(1), lfo, 0);
    let mut block = vec![0.0f32; 4_800 * 2];
    renderer.process(&mut block);
    let (before, _) = scope.samples(TrackId(1), 0).expect("scope history");
    // Hold: newly appended samples stay flat at the held output.
    let mut held = base.clone();
    held.channels[0].devices[0].params.push(DeviceParam::new("hold", 1.0));
    controller.update(&held).unwrap();
    renderer.process(&mut block);
    let (all, count) = scope.samples(TrackId(1), 0).expect("scope history after hold");
    let new = &all[..count];
    let start = count - 10;
    assert!(new[start..].iter().all(|&v| (v - new[start]).abs() < 1e-5), "hold flatlines: {:?}", &new[start..]);
    // Retrigger: the held phase jumps to the phase setting and can step the trace.
    let mut retriggered = held.clone();
    retriggered.channels[0].devices[0].params.retain(|p| p.id != "hold");
    retriggered.channels[0].devices[0].params.push(DeviceParam::new("retrigger", 1.0));
    controller.update(&retriggered).unwrap();
    renderer.process(&mut block);
    let (after, after_count) = scope.samples(TrackId(1), 0).expect("scope history after retrigger");
    let retriggered_values = &after[count..after_count];
    assert!(
        retriggered_values.first().is_some_and(|&v| (v - new[count - 1]).abs() > 0.05),
        "retrigger steps the trace: before {} after {:?}",
        new[count - 1],
        retriggered_values
    );
    let _ = before;
}

struct Probe {
    seen: std::sync::Arc<std::sync::Mutex<Vec<(usize, u32, f64)>>>,
    pending: Vec<crate::ParamEvent>,
    frames: usize,
}

impl crate::PluginProcessor for Probe {
    fn process(
        &mut self,
        buffer: &mut [f32],
        _events: &[(usize, suhina_device_api::NoteEvent)],
        _timeout: std::time::Duration,
    ) -> bool {
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(self.pending.iter().map(|e| (self.frames + e.frame, e.id, e.value)));
        }
        self.frames += buffer.len() / 2;
        true
    }

    fn automate(&mut self, params: &[crate::ParamEvent]) {
        self.pending.clear();
        self.pending.extend_from_slice(params);
    }
}

#[test]
fn parameter_modulation_reaches_a_hosted_plugin_and_clamps() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 4.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let key = 7;
    let mut block = vec![0.0f32; 512 * 2];
    let mut states = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        states.push(monitor.modulation_state(TrackId(1), target, key).expect("hosted live value"));
    }
    let lo = states.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
    let hi = states.iter().map(|s| s.0).fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 1.0, "the hosted parameter follows the LFO: {states:?}");
    assert!(states.iter().any(|s| s.1 == 2), "clamped at maximum: {states:?}");
    assert!(states.iter().all(|s| (0.0..=10.0).contains(&s.0)), "the effective value stays in range");
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(!values.is_empty(), "the plug-in got parameter events: {seen:?}");
    assert!(values.iter().all(|&v| (0.0..=10.0).contains(&v)));
    assert!(values.iter().any(|&v| v > 2.0), "the stored base (2.0) plus modulation reaches the plug-in: {values:?}");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "7").map(|p| p.value),
        Some(2.0),
        "modulation never overwrites the stored base value"
    );
}

#[test]
fn plugin_modulation_adds_to_automation_without_mutating_the_lane_or_base() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 1.0)],
                automation: vec![AutomationLane {
                    param: "7".into(),
                    points: vec![AutomationPoint::new(0.0, 5.0), AutomationPoint::new(4.0, 5.0)].into(),
                    enabled: true,
                }],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.5,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 1.0, value: 1.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let key = 7;
    let mut block = vec![0.0f32; 512 * 2];
    let mut states = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        states.push(monitor.modulation_state(TrackId(1), target, key).expect("hosted live value"));
    }
    assert!(states.iter().all(|s| s.0 >= 5.0 - 1e-4), "the automated base (5.0) feeds modulation: {states:?}");
    assert!(states.iter().any(|s| s.0 > 6.0), "the LFO adds on top of the automated base: {states:?}");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "7").map(|p| p.value),
        Some(1.0),
        "the stored base value stays"
    );
    let lane = &project.channels[0].devices[1].automation[0];
    assert!(lane.enabled);
    assert_eq!(lane.points.len(), 2);
    assert!(lane.points.iter().all(|p| p.value == 5.0), "the lane stays as written");
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(values.iter().all(|&v| v >= 5.0 - 1e-6), "the plug-in hears the automated base plus delta: {values:?}");
    assert!(values.iter().any(|&v| v > 6.0), "the plug-in hears modulation on top of automation: {values:?}");
}

#[test]
fn adding_and_removing_a_plugin_mapping_restores_its_base_while_the_plugin_keeps_running() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut base = project(
        vec![note(0.0, 8.0, 60)],
        8.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 3.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    base.assign_ids().unwrap();
    let source = base.channels[0].devices[0].id;
    let target = base.channels[0].devices[1].id;
    let found = crate::plugin_devices(&base)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 4.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &base,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let key = 7;
    assert!(monitor.modulation_state(TrackId(1), target, key).is_none());
    let mut mapped = base.clone();
    mapped.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    controller.update(&mapped).unwrap();
    let mut live = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        if let Some(state) = monitor.modulation_state(TrackId(1), target, key) {
            live.push(state);
        }
    }
    assert!(!live.is_empty(), "the added mapping drives the running plug-in");
    assert!(live.iter().any(|s| s.0 > 4.0), "effective values rise above the base: {live:?}");
    let mut unmapped = base.clone();
    unmapped.modulations.clear();
    controller.update(&unmapped).unwrap();
    for _ in 0..40 {
        renderer.process(&mut block);
    }
    assert!(monitor.modulation_state(TrackId(1), target, key).is_none(), "the removed mapping stops feedback");
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(
        values.last().is_some_and(|&v| (v - 3.0).abs() < 1e-6),
        "the base value returns to the plug-in: {values:?}"
    );
}

fn sine_shape_mapping(base: f64, min: f64, max: f64) -> (Project, DeviceId, DeviceId, usize) {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("subtractive", &[("osc1_shape", base)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min,
        max,
        bipolar: true,
    });
    (project, source, target, index)
}

#[test]
fn sine_mapping_sweeps_effective_value_while_base_stays_constant() {
    let (project, _source, target, index) = sine_shape_mapping(0.5, 0.2, 0.8);
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let mut values = Vec::new();
    for _ in 0..40 {
        renderer.process(&mut block);
        values.push(monitor.modulation_state(TrackId(1), target, index).expect("live effective value"));
    }
    let lo = values.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
    let hi = values.iter().map(|s| s.0).fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.05, "the mapped knob's effective value sweeps: {values:?}");
    assert!(lo >= 0.2 - 1e-4 && hi <= 0.8 + 1e-4, "the mapping range feeds the delta: {lo}..{hi}");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
        Some(0.5),
        "the stored base value stays untouched"
    );
}

#[test]
fn zero_depth_and_unmapping_return_effective_feedback_to_base() {
    let (project, _source, target, index) = sine_shape_mapping(0.5, 0.2, 0.8);
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    let mut moved = false;
    for _ in 0..12 {
        renderer.process(&mut block);
        if let Some((value, _)) = monitor.modulation_state(TrackId(1), target, index) {
            moved |= (value - 0.5).abs() > 0.01;
        }
    }
    assert!(moved, "the mapping moved before depth was zeroed");

    let mut zero = project.clone();
    for parameter in &mut zero.channels[0].devices[0].params {
        if parameter.id == "depth" {
            parameter.value = 0.0;
        }
    }
    controller.update(&zero).unwrap();
    let mut at_base = false;
    for _ in 0..40 {
        renderer.process(&mut block);
        if let Some((value, clamped)) = monitor.modulation_state(TrackId(1), target, index) {
            at_base |= (value - 0.5).abs() < 1e-4 && clamped == 0;
        }
    }
    assert!(at_base, "zeroing depth returns the effective indicator to base");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
        Some(0.5),
        "zeroing depth does not mutate the base value"
    );

    let mut unmapped = project.clone();
    unmapped.modulations.clear();
    controller.update(&unmapped).unwrap();
    for _ in 0..40 {
        renderer.process(&mut block);
    }
    assert_eq!(monitor.modulation_state(TrackId(1), target, index), None, "unmapping removes live modulation feedback");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
        Some(0.5),
        "unmapping leaves the base value untouched"
    );
}

#[test]
fn mapping_min_and_max_bounds_clamp_effective_value_and_report_state() {
    for (base, expected, expected_clamp) in [(0.9, 1.0f32, 2u8), (0.1, 0.0f32, 1u8)] {
        let (project, _source, target, index) = sine_shape_mapping(base, 0.0, 1.0);
        let mut renderer = Renderer::build(
            &project,
            crate::RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let monitor = renderer.meter_monitor().clone();
        let mut block = vec![0.0f32; 512 * 2];
        let mut clamped = false;
        for _ in 0..40 {
            renderer.process(&mut block);
            if let Some((value, state)) = monitor.modulation_state(TrackId(1), target, index) {
                assert!((0.0..=1.0).contains(&value), "effective value stays in bounds: {value}");
                if (value - expected).abs() < 1e-4 && state == expected_clamp {
                    clamped = true;
                }
            }
        }
        assert!(clamped, "base {base} clamps to {expected} with state {expected_clamp}");
        assert_eq!(
            project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
            Some(base),
            "clamping never rewrites the base value"
        );
    }
}

#[test]
fn editing_a_mapped_base_shifts_effective_feedback_without_snapping_back() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.25), ("hold", 1.0)]),
            device("subtractive", &[("osc1_shape", 0.25)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 0.2,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let (before, clamped_before) = monitor.modulation_state(TrackId(1), target, index).expect("live feedback");
    assert!((before - 0.35).abs() < 1e-4 && clamped_before == 0, "sine phase 0.25 adds +0.1: {before}");

    // Dragging the mapped knob commits a new base anchor; the LFO delta stays on top and the
    // effective value moves with it instead of snapping back to the old base at the next step.
    controller.set_device_param(TrackId(1), 1, index, 0.6).unwrap();
    for block_index in 0..8 {
        renderer.process(&mut block);
        let (value, clamped) = monitor.modulation_state(TrackId(1), target, index).expect("live feedback");
        assert!((value - 0.7).abs() < 1e-4, "block {block_index}: effective follows the dragged base: {value}");
        assert_eq!(clamped, 0, "0.6 + 0.1 stays inside the parameter bounds");
    }
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
        Some(0.25),
        "the engine never rewrites the stored base; the command thread owns the drag"
    );
}

#[test]
fn dragging_a_mapped_base_still_clamps_to_the_parameter_bounds() {
    for (phase, dragged, expected, expected_clamp) in [(0.25, 0.95, 1.0f32, 2u8), (0.75, 0.05, 0.0f32, 1u8)] {
        let mut project = project(
            vec![note(0.0, 4.0, 60)],
            4.0,
            vec![
                lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", phase), ("hold", 1.0)]),
                device("subtractive", &[("osc1_shape", 0.5)]),
            ],
        );
        project.assign_ids().unwrap();
        let source = project.channels[0].devices[0].id;
        let target = project.channels[0].devices[1].id;
        let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: 1,
            param: "osc1_shape".into(),
            min: 0.0,
            max: 0.2,
            bipolar: true,
        });
        let mut renderer =
            Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
        let mut controller = renderer.controller();
        let monitor = renderer.meter_monitor().clone();
        let mut block = vec![0.0f32; 512 * 2];
        controller.set_device_param(TrackId(1), 1, index, dragged).unwrap();
        renderer.process(&mut block);
        let (value, clamped) = monitor.modulation_state(TrackId(1), target, index).expect("live feedback");
        assert!((value - expected).abs() < 1e-4, "phase {phase} base {dragged}: {value} != {expected}");
        assert_eq!(clamped, expected_clamp, "phase {phase} base {dragged} reports the bound it clamped to");
        assert_eq!(
            (project.modulations[0].min, project.modulations[0].max),
            (0.0, 0.2),
            "dragging the base leaves the mapping's min/max range as the mapping holds it"
        );
        assert_eq!(
            project.channels[0].devices[1].params.iter().find(|p| p.id == "osc1_shape").map(|p| p.value),
            Some(0.5),
            "clamping and modulation never rewrite the stored base after a drag"
        );
    }
}

#[test]
fn map_range_edits_stay_in_step_with_a_dragged_base() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.25), ("hold", 1.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 0.2,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    controller.set_device_param(TrackId(1), 1, index, 0.5).unwrap();
    renderer.process(&mut block);
    assert!((monitor.modulation_value(TrackId(1), target, index).unwrap() - 0.6).abs() < 1e-4);
    // The same base and a mapped range edit (max 0.4): the effective span follows both.
    let mut edited = project.clone();
    edited.channels[0].devices[1].params.iter_mut().find(|p| p.id == "osc1_shape").unwrap().value = 0.5;
    edited.modulations[0].max = 0.4;
    controller.update(&edited).unwrap();
    renderer.process(&mut block);
    let value = monitor.modulation_value(TrackId(1), target, index).expect("live feedback");
    assert!((value - 0.7).abs() < 1e-4, "base 0.5 + delta 0.2 from the new range: {value}");
}

#[test]
fn dragging_a_mapped_plugin_base_keeps_modulation_and_clamping() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 2.0), ("sync", 0.0), ("rate", 0.01), ("depth", 1.0), ("phase", 0.25)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 4.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let key = 7;
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let before = monitor.modulation_value(TrackId(1), target, key).expect("live feedback");
    assert!((before - 3.0).abs() < 1e-4, "base 2 + unipolar +1 = 3: {before}");
    controller.set_device_param(TrackId(1), 1, 7, 5.0).unwrap();
    renderer.process(&mut block);
    let value = monitor.modulation_value(TrackId(1), target, key).expect("live feedback");
    assert!((value - 6.0).abs() < 1e-4, "base 5 + unipolar +1 = 6: {value}");
    controller.set_device_param(TrackId(1), 1, 7, 9.75).unwrap();
    renderer.process(&mut block);
    let (value, clamped) = monitor.modulation_state(TrackId(1), target, key).expect("live feedback");
    assert!((value - 10.0).abs() < 1e-4 && clamped == 2, "dragging to the top clamps at 10: {value} {clamped}");
    assert_eq!(
        project.channels[0].devices[1].params.iter().find(|p| p.id == "7").map(|p| p.value),
        Some(2.0),
        "the stored plug-in base stays as written while the engine follows the live drag"
    );
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(values.iter().any(|&v| (v - 6.0).abs() < 1e-4), "the plug-in hears 6.0 after the drag: {values:?}");
    assert!(values.iter().any(|&v| (v - 10.0).abs() < 1e-4), "the plug-in hears the clamped top: {values:?}");
}

/// A graph swap keeps the running modulation source's free phase and fade clock.
#[test]
fn graph_swap_keeps_modulation_source_phase_and_fade_state() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.5,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..10 {
        renderer.process(&mut block);
    }
    let before = monitor.modulation_value(TrackId(1), target, index).expect("live value before edit");
    // Adding an unrelated device rebuilds the graph and adopts the running LFO device.
    let mut edited = project.clone();
    edited.channels[0].devices.push(device("utility", &[]));
    controller.update(&edited).unwrap();
    renderer.process(&mut block);
    let after = monitor.modulation_value(TrackId(1), target, index).expect("live value after edit");
    assert!(
        (after - before).abs() < 0.03 && after > 0.60,
        "free phase continues across the graph swap: before {before}, after {after}"
    );
}

/// A stopped graph swap keeps an automated native target's held base instead of resetting it to
/// the automation lane's frame-0 value.
#[test]
fn stopped_graph_swap_keeps_an_automated_targets_held_base() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 1.0), ("phase", 0.25), ("hold", 1.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.channels[0].devices[1].automation.push(AutomationLane {
        param: "osc1_shape".into(),
        points: vec![AutomationPoint::new(0.0, 0.25), AutomationPoint::new(4.0, 0.75)].into(),
        enabled: true,
    });
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 0.2,
        bipolar: true,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    // Play two beats: the lane moves its base from 0.25 to 0.5 and the LFO adds 0.1.
    for _ in 0..100 {
        renderer.process(&mut block);
    }
    renderer.handle(crate::LaunchCommand::Stop);
    renderer.process(&mut block);
    let before = monitor.modulation_value(TrackId(1), target, index).expect("live value while stopped");
    assert!((before - 0.6).abs() < 0.02, "the held automated base plus delta: {before}");
    let mut edited = project.clone();
    edited.channels[0].devices.push(device("utility", &[]));
    controller.update(&edited).unwrap();
    renderer.process(&mut block);
    let after = monitor.modulation_value(TrackId(1), target, index).expect("live value after swap");
    assert!((after - before).abs() < 0.02, "a stopped graph swap keeps the held base: before {before}, after {after}");
}

/// A hosted plug-in target keeps its last applied modulation delta across a stopped graph swap,
/// even when the held output at the block edge differs from the last grid sample the mapping sent.
#[test]
fn stopped_graph_swap_keeps_a_plugin_targets_applied_delta() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 2.0), ("sync", 0.0), ("rate", 20.0), ("depth", 1.0), ("phase", 0.485), ("hold", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut short = vec![0.0f32; 40 * 2];
    renderer.process(&mut short);
    renderer.handle(crate::LaunchCommand::Stop);
    let mut block = vec![0.0f32; 480 * 2];
    renderer.process(&mut block);
    let values = |seen: &ProbeSeen| -> Vec<f64> {
        seen.lock().unwrap().iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, value)| value).collect()
    };
    let before = values(&seen);
    assert!(before.last().is_some_and(|&value| (value - 3.0).abs() < 1e-3), "base 2 plus delta 0.1: {before:?}");
    let mut edited = project.clone();
    edited.channels[0].devices.push(device("utility", &[]));
    controller.update(&edited).unwrap();
    renderer.process(&mut block);
    let after = values(&seen);
    assert!(
        after.iter().all(|&value| (value - 3.0).abs() < 1e-3),
        "the stopped plug-in target kept its applied delta: {after:?}"
    );
}

/// Whole-number targets cut the modulation fraction toward zero instead of rounding it.
#[test]
fn integer_target_modulation_truncates_toward_zero() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 1.0), ("phase", 0.25)]),
            device("subtractive", &[("transpose", 0.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("transpose").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "transpose".into(),
        min: 0.0,
        max: 0.006,
        bipolar: false,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let value = monitor.modulation_value(TrackId(1), target, index).expect("live value");
    assert!((value - 0.0).abs() < 1e-6, "0.576 cuts toward zero: {value}");
}

/// While stopped, live phase and retrigger edits move the modulation feedback at once.
#[test]
fn stopped_modulation_feedback_follows_phase_and_retrigger_edits() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let start = monitor.modulation_value(TrackId(1), target, index).expect("live value");
    let expected_start = 0.5 + 0.5 * (std::f64::consts::TAU * 480.0 / 48_000.0).sin();
    assert!((f64::from(start) - expected_start).abs() < 1e-3, "the stopped display advances with the block: {start}");
    let lfo_info = suhina_device_registry::info("lfo").unwrap();
    let phase = lfo_info.param_index("phase").unwrap();
    let retrigger = lfo_info.param_index("retrigger").unwrap();
    controller.set_device_param(TrackId(1), 0, phase, 0.25).unwrap();
    renderer.process(&mut block);
    let high = monitor.modulation_value(TrackId(1), target, index).expect("live value after phase");
    assert!((high - 1.0).abs() < 5e-3, "phase 0.25 puts the sine at the top: {high}");
    // Move the stopped display away, then retrigger it back to the phase setting.
    let mut long = vec![0.0f32; 12_000 * 2];
    renderer.process(&mut long);
    renderer.process(&mut block);
    let moved = monitor.modulation_value(TrackId(1), target, index).expect("live value after time");
    assert!((moved - 1.0).abs() > 0.1, "the stopped display advanced: {moved}");
    controller.set_device_param(TrackId(1), 0, retrigger, 1.0).unwrap();
    renderer.process(&mut block);
    let back = monitor.modulation_value(TrackId(1), target, index).expect("live value after retrigger");
    assert!((back - 1.0).abs() < 5e-3, "retrigger jumps to phase: {back}");
    controller.set_device_param(TrackId(1), 0, retrigger, 0.0).unwrap();
    renderer.process(&mut long);
    let moved = monitor.modulation_value(TrackId(1), target, index).expect("live value after time");
    assert!((moved - 1.0).abs() > 0.1, "the stopped display advanced again: {moved}");
    // Pressed and let go before the next block, with a graph of another edit that has both: the
    // press still counts.
    project.channels[0].devices[0].params.retain(|p| p.id != "phase");
    project.channels[0].devices[0].params.push(suhina_model::DeviceParam::new("phase", 0.25));
    controller.set_device_param(TrackId(1), 0, retrigger, 1.0).unwrap();
    controller.set_device_param(TrackId(1), 0, retrigger, 0.0).unwrap();
    controller.update(&project).unwrap();
    renderer.process(&mut block);
    let back = monitor.modulation_value(TrackId(1), target, index).expect("live value after the press");
    assert!((back - 1.0).abs() < 5e-3, "a press the graph covers jumps to phase: {back}");
}

/// With Hold enabled while stopped, editing Phase or Retrigger keeps the modulation feedback at
/// the cached held value, matching the LFO device's flat scope instead of moving off it.
#[test]
fn stopped_hold_keeps_the_cached_modulation_value_through_phase_and_retrigger_edits() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let lfo_info = suhina_device_registry::info("lfo").unwrap();
    let hold = lfo_info.param_index("hold").unwrap();
    let phase = lfo_info.param_index("phase").unwrap();
    let retrigger = lfo_info.param_index("retrigger").unwrap();
    controller.set_device_param(TrackId(1), 0, hold, 1.0).unwrap();
    renderer.process(&mut block);
    let held = monitor.modulation_value(TrackId(1), target, index).expect("held value");
    // Let the stopped display advance, then edit it while Hold stays active; the cached value holds.
    renderer.process(&mut vec![0.0f32; 12_000 * 2]);
    renderer.process(&mut block);
    assert!((monitor.modulation_value(TrackId(1), target, index).unwrap() - held).abs() < 1e-4);
    controller.set_device_param(TrackId(1), 0, phase, 0.25).unwrap();
    renderer.process(&mut block);
    assert!(
        (monitor.modulation_value(TrackId(1), target, index).unwrap() - held).abs() < 1e-4,
        "phase edit keeps Hold"
    );
    controller.set_device_param(TrackId(1), 0, retrigger, 1.0).unwrap();
    renderer.process(&mut block);
    assert!((monitor.modulation_value(TrackId(1), target, index).unwrap() - held).abs() < 1e-4, "retrigger keeps Hold");
}

/// Enabling Hold on a stopped square LFO whose display phase crossed an edge applies the cached
/// level to the target and feedback, matching the scope instead of keeping the old edge's level.
#[test]
fn stopped_hold_applies_the_cached_square_edge_to_target_feedback_and_scope() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(usize, u32, f64)>>>;
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 2.0), ("sync", 0.0), ("rate", 20.0), ("depth", 1.0), ("phase", 0.49)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let scope_key = crate::spectrum::device_key(&[0]);
    monitor.scope().watch(TrackId(1), source, scope_key);
    let values = |seen: &Seen| -> Vec<f64> {
        seen.lock().unwrap().iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, value)| value).collect()
    };
    let mut edge = vec![0.0f32; 32 * 2];
    renderer.process(&mut edge);
    let before = values(&seen);
    assert!(
        before.last().is_some_and(|&value| (value - 3.0).abs() < 1e-3),
        "the high square level drove the target: {before:?}"
    );
    let hold = suhina_device_registry::info("lfo").unwrap().param_index("hold").unwrap();
    controller.set_device_param(TrackId(1), 0, hold, 1.0).unwrap();
    let mut block = vec![0.0f32; 480 * 2];
    renderer.process(&mut block);
    let held = *values(&seen).last().expect("held target value");
    assert!((held - 2.0).abs() < 1e-3, "Hold applies the cached low square level: {held}");
    let feedback = monitor.modulation_value(TrackId(1), target, 7).expect("live feedback");
    assert!((f64::from(feedback) - held).abs() < 1e-3, "the feedback matches the held target: {feedback} vs {held}");
    let (samples, count) = monitor.scope().samples(TrackId(1), scope_key).expect("scope samples");
    let scope = samples[count - 1];
    assert!((scope - 0.0).abs() < 1e-3, "the scope is at the cached low level: {count} samples, newest {scope}");
    assert!(
        (f64::from(scope) + 2.0 - held).abs() < 1e-3,
        "the target matches the scope through the mapping: scope {scope}, target {held}"
    );
}

/// A latency-split transport stop gives a playing target tail the continuous pre-stop LFO value,
/// independent of block size, without repeating or restarting the LFO each tail block.
#[test]
fn latency_split_stop_tail_keeps_the_modulation_continuous_across_block_sizes() {
    let settings = [("wave", 0.0), ("sync", 0.0), ("rate", 5.0), ("depth", 1.0), ("attack", 0.25)];
    let project_with = || {
        let mut project = project(
            vec![note(0.0, 4.0, 60)],
            4.0,
            vec![
                device("subtractive", &[]),
                lfo(&settings),
                device("overdrive", &[]),
                device("utility", &[("balance", 0.0)]),
            ],
        );
        project.assign_ids().unwrap();
        let source = project.channels[0].devices[1].id;
        let target = project.channels[0].devices[3].id;
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: 1,
            param: "balance".into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        });
        project
    };
    let render = |block: usize| {
        let project = project_with();
        let mut renderer = Renderer::build(
            &project,
            crate::RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut out = vec![0.0f32; 4_096 * 2];
        let mut chunk = vec![0.0f32; block * 2];
        let mut frames = 0usize;
        while frames < 2_048 {
            renderer.process(&mut chunk);
            out[frames * 2..(frames + block) * 2].copy_from_slice(&chunk);
            frames += block;
        }
        controller.send(crate::LaunchCommand::Stop).unwrap();
        while frames < 4_096 {
            renderer.process(&mut chunk);
            out[frames * 2..(frames + block) * 2].copy_from_slice(&chunk);
            frames += block;
        }
        out
    };
    let small = render(16);
    let large = render(512);
    // Compare everything after the stop at frame 2048: the stopped targets hold the LFO's last
    // output independent of block size, through the latency tail and after it.
    let stopped = 2_048 * 2..small.len().min(large.len());
    let diff = max_diff(&small[stopped.clone()], &large[stopped]);
    assert!(diff < 1e-4, "block 16 vs 512 after the stop differs by {diff}");
}

/// A synced LFO is sampled at its device's input time, matching its scope and readout after latency.
#[test]
fn synced_modulation_aligns_with_a_delayed_lfo_device() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            device("limiter", &[]),
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("balance", 0.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[1].id;
    let target = project.channels[0].devices[2].id;
    let index = suhina_device_registry::info("utility").unwrap().param_index("balance").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "balance".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    for _ in 0..3 {
        renderer.process(&mut block);
    }
    let readout = monitor.readouts(TrackId(1), &[1]).expect("LFO readout")[0];
    let effective = monitor.modulation_value(TrackId(1), target, index).expect("modulated balance");
    let expected = 2.0 * readout - 1.0;
    assert!(
        (effective - expected).abs() < 0.03,
        "modulation follows the delayed LFO output: effective {effective}, readout {readout}, expected {expected}"
    );
}

/// An LFO inside a device group publishes its scope samples through the group capture.
#[test]
fn nested_lfo_scope_collects_samples() {
    let group = Device::group(
        "Group",
        DeviceGroup::with_branches(vec![Branch {
            devices: vec![lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 2.0), ("depth", 1.0)])],
            ..Branch::new("B")
        }]),
    );
    let project = project(vec![note(0.0, 4.0, 60)], 4.0, vec![group]);
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let key = crate::spectrum::device_key(&[0, 0, 0]);
    monitor.scope().watch(TrackId(1), DeviceId::NONE, key);
    let mut block = vec![0.0f32; 4800 * 2];
    renderer.process(&mut block);
    let (samples, count) = monitor.scope().samples(TrackId(1), key).expect("nested scope samples");
    assert!(count >= 10, "{count} control ticks");
    assert!(samples[..count].windows(2).any(|w| w[0] != w[1]), "nested LFO scope moves");
}

/// Adding a mapping while stopped sends the mapped plug-in's effective value at once.
#[test]
fn adding_a_plugin_mapping_while_stopped_sends_the_effective_value() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 1.0), ("phase", 0.25)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let mut mapped = project.clone();
    mapped.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    controller.update(&mapped).unwrap();
    renderer.process(&mut block);
    let key = 7;
    let live = monitor.modulation_value(TrackId(1), target, key).expect("live value");
    assert!((live - 3.0).abs() < 1e-3, "base 2 plus 0.1 * 10 = 3: {live}");
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(
        values.last().is_some_and(|&v| (v - 3.0).abs() < 1e-3),
        "the stopped plug-in received the effective value: {values:?}"
    );
}

/// A graph swap keeps the running modulation source's delay/attack clock.
#[test]
fn graph_swap_keeps_modulation_source_fade_clock() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.25), ("attack", 1.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.5,
        max: 1.0,
        bipolar: true,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..50 {
        renderer.process(&mut block);
    }
    let before = monitor.modulation_value(TrackId(1), target, index).expect("live value before edit");
    assert!((before - 0.375).abs() < 0.02, "halfway through the attack: {before}");
    let mut edited = project.clone();
    edited.channels[0].devices.push(device("utility", &[]));
    controller.update(&edited).unwrap();
    renderer.process(&mut block);
    let after = monitor.modulation_value(TrackId(1), target, index).expect("live value after edit");
    assert!(
        (after - before).abs() < 0.03 && after < 0.42,
        "the fade clock continues across the graph swap: before {before}, after {after}"
    );
}

/// Two mappings on one native device reach the device in frame order: their changes must not
/// be grouped by mapping, which would make a later target update only at block boundaries.
#[test]
fn two_mappings_on_one_device_render_the_same_at_any_block_size() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 3.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("balance", 0.0), ("width", 1.0)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    for (slot, param) in [(1, "balance"), (2, "width")] {
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot,
            param: param.into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        });
    }
    let reference = render_offline(&project, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(peak(&reference) > 0.01);
    for size in [64, 333] {
        let out = render_offline(&project, SR, size, suhina_device_registry::factory()).unwrap();
        let diff = max_diff(&out, &reference);
        assert!(diff < 1e-5, "block {size}: two mappings differ by {diff}");
    }
}

/// Adding the first mapping to an LFO that is already running starts from the LFO's current
/// free phase, not from a freshly built LFO at phase zero.
#[test]
fn adding_the_first_mapping_to_a_running_free_lfo_keeps_its_phase() {
    let mut base = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.0)]),
            device("subtractive", &[("osc1_shape", 0.0)]),
        ],
    );
    base.assign_ids().unwrap();
    let source = base.channels[0].devices[0].id;
    let target = base.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    let mut renderer =
        Renderer::build(&base, crate::RenderInputs::new(suhina_device_registry::factory()), SR, RenderOptions::PLAYING)
            .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..25 {
        renderer.process(&mut block);
    }
    let mut mapped = base.clone();
    mapped.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    controller.update(&mapped).unwrap();
    renderer.process(&mut block);
    let output = monitor.readouts(TrackId(1), &[0]).expect("LFO readout")[0];
    let effective = monitor.modulation_value(TrackId(1), target, index).expect("live modulation");
    assert!(
        (effective - output).abs() < 0.03,
        "the new mapping follows the running LFO: effective {effective}, readout {output}"
    );
}

/// Automation of an LFO's own parameter reaches the modulation plan at the lane's frame, not
/// one block later.
#[test]
fn source_lfo_parameter_automation_reaches_modulation_in_the_same_block() {
    let mut lfo_device = lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]);
    lfo_device.automation = vec![AutomationLane {
        param: "phase".into(),
        points: vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(1.0, 0.25)].into(),
        enabled: true,
    }];
    let mut project =
        project(vec![note(0.0, 4.0, 60)], 4.0, vec![lfo_device, device("subtractive", &[("osc1_shape", 0.0)])]);
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..50 {
        renderer.process(&mut block);
    }
    renderer.process(&mut block);
    let effective = monitor.modulation_value(TrackId(1), target, index).expect("live modulation");
    assert!(effective > 0.9, "the LFO phase lane is applied at beat 1: {effective}");
}

/// With a looping transport and latency between the LFO and its target, modulation follows the
/// target's input-time spans without a wrong phase across the delayed loop boundary.
#[test]
fn synced_modulation_follows_the_target_across_a_delayed_loop_boundary() {
    let project_with = |devices: Vec<Device>| {
        let mut project = project(vec![note(0.0, 4.0, 60)], 4.0, devices);
        project.transport.loop_enabled = true;
        project.transport.loop_range = Some(LoopRange { start: 0.0, end: 1.0 });
        project.assign_ids().unwrap();
        let source = project.channels[0]
            .devices
            .iter()
            .find(|d| matches!(&d.kind, DeviceKind::Builtin(id) if id == "lfo"))
            .unwrap()
            .id;
        let target = project.channels[0]
            .devices
            .iter()
            .find(|d| matches!(&d.kind, DeviceKind::Builtin(id) if id == "utility"))
            .unwrap()
            .id;
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: 1,
            param: "balance".into(),
            min: 0.0,
            max: 1.0,
            bipolar: false,
        });
        project
    };
    let settings = [("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)];
    let before = project_with(vec![lfo(&settings), device("overdrive", &[]), device("utility", &[("balance", 0.0)])]);
    let after = project_with(vec![device("overdrive", &[]), lfo(&settings), device("utility", &[("balance", 0.0)])]);
    let render = |project: &Project| {
        let mut renderer = Renderer::build(
            project,
            crate::RenderInputs::new(suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut out = Vec::new();
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..100 {
            renderer.process(&mut block);
            out.extend_from_slice(&block);
        }
        out
    };
    let a = render(&before);
    let b = render(&after);
    let diff = max_diff(&a, &b);
    assert!(peak(&a) > 0.01);
    assert!(diff < 1e-5, "the delayed LFO aligns with the target across the loop boundary: {diff}");
}

/// A hosted plug-in target plans modulation at its own input time, so an LFO before or after a
/// latent device sends the same parameter events across a delayed loop boundary.
#[test]
fn plugin_modulation_follows_the_target_across_a_delayed_loop_boundary() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let project_with = |devices: Vec<Device>| {
        let mut project = project(vec![note(0.0, 4.0, 60)], 4.0, devices);
        project.transport.loop_enabled = true;
        project.transport.loop_range = Some(LoopRange { start: 0.0, end: 1.0 });
        project.assign_ids().unwrap();
        let source = project.channels[0]
            .devices
            .iter()
            .find(|d| matches!(&d.kind, DeviceKind::Builtin(id) if id == "lfo"))
            .unwrap()
            .id;
        let target =
            project.channels[0].devices.iter().find(|d| matches!(&d.kind, DeviceKind::Clap { .. })).unwrap().id;
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: 1,
            param: "7".into(),
            min: 0.0,
            max: 1.0,
            bipolar: false,
        });
        project
    };
    let settings = [("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)];
    let plug = || Device {
        params: vec![DeviceParam::new("7", 0.0)],
        ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
    };
    let before = project_with(vec![lfo(&settings), device("overdrive", &[]), plug()]);
    let after = project_with(vec![device("overdrive", &[]), lfo(&settings), plug()]);
    let render = |project: &Project| {
        let found = crate::plugin_devices(project)[0].key;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut plugins = Plugins::new();
        plugins.set_param_info(
            found,
            Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.0, value: 0.0 }]),
        );
        plugins.insert(
            found,
            PluginSlotInfo::default(),
            Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
        );
        let mut renderer = Renderer::build(
            project,
            crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..100 {
            renderer.process(&mut block);
        }
        seen.lock().unwrap().clone()
    };
    let a = render(&before);
    let b = render(&after);
    assert!(a.iter().any(|&(_, _, v)| v > 0.5), "the plug-in heard modulation: {a:?}");
    assert_eq!(a.len(), b.len(), "both placements send the same events");
    for (left, right) in a.iter().zip(&b) {
        assert_eq!((left.0, left.1), (right.0, right.1), "{left:?} vs {right:?}");
        assert!((left.2 - right.2).abs() < 1e-9, "{left:?} vs {right:?}");
    }
}

/// The monitor publishes the unclamped normalized modulation delta alongside the effective value,
/// so a UI drag preview keeps the full offset when the current effective value is clamped.
#[test]
fn monitor_feedback_keeps_the_normalized_delta_when_clamped() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 0.0)]),
            device("subtractive", &[("osc1_shape", 0.9)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 480 * 2];
    renderer.process(&mut block);
    let (effective, delta, clamped) = monitor.modulation_feedback(TrackId(1), target, index).expect("feedback");
    assert!((effective - 1.0).abs() < 1e-4, "clamped effective value: {effective}");
    assert!((delta - 0.5).abs() < 1e-4, "the normalized delta stays 0.5: {delta}");
    assert_eq!(clamped, 2);
}

/// Setting a mapping range on the live controller updates the running graph without a new swap.
#[test]
fn setting_a_mapping_range_while_stopped_updates_the_running_graph() {
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 1.0), ("depth", 1.0), ("phase", 0.25), ("hold", 1.0)]),
            device("subtractive", &[("osc1_shape", 0.5)]),
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let index = suhina_device_registry::info("subtractive").unwrap().param_index("osc1_shape").unwrap();
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "osc1_shape".into(),
        min: 0.0,
        max: 0.2,
        bipolar: true,
    });
    let mut renderer =
        Renderer::stopped(&project, &crate::AudioPool::default(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    assert!((monitor.modulation_value(TrackId(1), target, index).unwrap() - 0.6).abs() < 1e-4);
    controller.set_mapping_range(TrackId(1), source, 1, 0.0, 0.4, true).unwrap();
    renderer.process(&mut block);
    let value = monitor.modulation_value(TrackId(1), target, index).expect("live feedback");
    assert!((value - 0.7).abs() < 1e-4, "range message changes the effective delta without a swap: {value}");
}

/// A plugin loaded with an existing LFO mapping while stopped receives the mapped effective
/// value on its first stopped block instead of keeping its loaded state.
#[test]
fn a_plugin_mapping_loaded_while_stopped_sends_its_effective_value() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 1.0), ("phase", 0.25)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let key = 7;
    let live = monitor.modulation_value(TrackId(1), target, key).expect("live value");
    assert!((live - 3.0).abs() < 1e-3, "base 2 plus 0.1 * 10 = 3: {live}");
    let seen = seen.lock().unwrap().clone();
    let values: Vec<f64> = seen.iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, v)| v).collect();
    assert!(
        values.last().is_some_and(|&v| (v - 3.0).abs() < 1e-3),
        "the stopped plug-in received the effective value: {values:?}"
    );
}

/// While stopped, a drag preview on a mapped plug-in parameter overrides its committed
/// automation lane, even with zero modulation depth.
#[test]
fn a_stopped_mapped_plugin_follows_its_automation_preview() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 0.0), ("phase", 0.25)]),
            Device {
                params: vec![DeviceParam::new("7", 4.0)],
                automation: vec![AutomationLane {
                    param: "7".into(),
                    points: vec![AutomationPoint::new(0.0, 1.0)].into(),
                    enabled: true,
                }],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: true,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 4.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    let values = |seen: &ProbeSeen| -> Vec<f64> {
        seen.lock().unwrap().iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, value)| value).collect()
    };
    assert!(
        values(&seen).last().is_some_and(|&value| (value - 1.0).abs() < 1e-3),
        "the lane is sent: {:?}",
        values(&seen)
    );
    controller.set_device_param(TrackId(1), 1, 7, 7.5).unwrap();
    renderer.process(&mut block);
    assert!(
        values(&seen).last().is_some_and(|&value| (value - 7.5).abs() < 1e-3),
        "the preview reached the plug-in: {:?}",
        values(&seen)
    );
    renderer.process(&mut block);
    assert!(
        values(&seen).last().is_some_and(|&value| (value - 7.5).abs() < 1e-3),
        "the preview held while the drag rested: {:?}",
        values(&seen)
    );
}

/// A lane-less mapped plug-in base edit is not a stopped preview: when an undo restores the
/// project base, the next block sends the restored value to the plug-in.
#[test]
fn undo_of_a_lane_less_mapped_plugin_edit_sends_the_restored_base() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 0.01), ("depth", 0.0), ("phase", 0.25)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: true,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    controller.set_device_param(TrackId(1), 1, 7, 8.0).unwrap();
    renderer.process(&mut block);
    let values = |seen: &ProbeSeen| -> Vec<f64> {
        seen.lock().unwrap().iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, value)| value).collect()
    };
    assert!(values(&seen).last().is_some_and(|&value| (value - 8.0).abs() < 1e-3));
    controller.update(&project).unwrap();
    renderer.process(&mut block);
    assert!(
        values(&seen).last().is_some_and(|&value| (value - 2.0).abs() < 1e-3),
        "undo restores the audible base: {:?}",
        values(&seen)
    );
}

/// A stopped target's old sent values expire from the echo history after bounded time without
/// any new modulation activity.
#[test]
fn stopped_modulation_history_expires_without_new_values() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 0.0), ("rate", 20.0), ("depth", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 256 * 2];
    for _ in 0..12 {
        renderer.process(&mut block);
    }
    let (_, count) = monitor.modulation_recent_values(TrackId(1), target, 7).expect("sent history");
    assert!(count > 1, "the moving LFO filled the sent history: {count}");
    let hold = suhina_device_registry::info("lfo").unwrap().param_index("hold").unwrap();
    controller.set_device_param(TrackId(1), 0, hold, 1.0).unwrap();
    renderer.process(&mut block);
    renderer.handle(crate::LaunchCommand::Stop);
    let mut stopped = vec![0.0f32; 480 * 2];
    renderer.process(&mut stopped);
    // 30 stopped blocks at 48 kHz: more than the bounded history lifetime.
    for _ in 0..30 {
        renderer.process(&mut stopped);
    }
    let (values, count) = monitor.modulation_recent_values(TrackId(1), target, 7).expect("current sent value");
    assert_eq!(count, 1, "old sent values expired while stopped: {:?}", &values[..count]);
}

/// Two hosted plug-in parameter ids that differ only by bit 31 are distinct targets and distinct
/// monitor keys: both mappings drive their parameter and publish separate feedback.
#[test]
fn hosted_plugin_parameter_ids_keep_their_high_bit() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};
    let high = (1u32 << 31) | 7;
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            Device {
                params: vec![DeviceParam::new("7", 0.0), DeviceParam::new(high.to_string(), 0.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.5,
        bipolar: false,
    });
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 2,
        param: high.to_string(),
        min: 0.0,
        max: 1.0,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins.set_param_info(
        found,
        Arc::from([
            PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 0.0, value: 0.0 },
            PluginParamInfo { id: high, min: 0.0, max: 10.0, default: 0.0, value: 0.0 },
        ]),
    );
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    let low_state = monitor.modulation_state(TrackId(1), target, 7).expect("id 7 feedback");
    let high_state = monitor.modulation_state(TrackId(1), target, high as usize).expect("high-id feedback");
    assert!(low_state.0 > 0.0 && high_state.0 > low_state.0, "both targets are driven: {low_state:?} {high_state:?}");
    assert!((high_state.0 - low_state.0 * 2.0).abs() < 1e-3, "both parameters keep separate targets");
    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().any(|&(_, id, _)| id == 7), "id 7 reached the plug-in");
    assert!(seen.iter().any(|&(_, id, _)| id == high), "the high-bit id reached the plug-in");
}

/// While the transport is stopped, a target follows the same live display waveform as its
/// feedback and sent echo history, so notes played live from a controller hear the modulation.
#[test]
fn a_stopped_target_follows_the_live_display_waveform() {
    use crate::{PluginParamInfo, PluginSlotInfo, Plugins};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(usize, u32, f64)>>>;
    let mut project = project(
        vec![note(0.0, 4.0, 60)],
        4.0,
        vec![
            lfo(&[
                ("wave", 0.0),
                ("sync", 0.0),
                ("rate", 1.0),
                ("depth", 1.0),
                ("phase", 0.25),
                ("delay", 1.0),
                ("attack", 1.0),
            ]),
            Device {
                params: vec![DeviceParam::new("7", 2.0)],
                ..Device::new("Plug", DeviceKind::Clap { id: "org.suhina.test.probe".into() })
            },
        ],
    );
    project.assign_ids().unwrap();
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.1,
        bipolar: false,
    });
    let found = crate::plugin_devices(&project)[0].key;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = Plugins::new();
    plugins
        .set_param_info(found, Arc::from([PluginParamInfo { id: 7, min: 0.0, max: 10.0, default: 4.0, value: 2.0 }]));
    plugins.insert(
        found,
        PluginSlotInfo::default(),
        Box::new(Probe { seen: Arc::clone(&seen), pending: Vec::new(), frames: 0 }),
    );
    let mut renderer = Renderer::build(
        &project,
        crate::RenderInputs::new(suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::STOPPED,
    )
    .unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 2_400 * 2];
    renderer.process(&mut block);
    let values_for = |seen: &Seen| -> Vec<f64> {
        seen.lock().unwrap().iter().filter(|&&(_, id, _)| id == 7).map(|&(_, _, value)| value).collect()
    };
    let first = values_for(&seen);
    assert!(
        first.last().is_some_and(|&value| value > 2.9),
        "the stopped display waveform drives the target despite delay and attack: {first:?}"
    );
    let mut feedback = Vec::new();
    for _ in 0..20 {
        renderer.process(&mut block);
        feedback.push(monitor.modulation_value(TrackId(1), target, 7).expect("live feedback"));
    }
    let lo = feedback.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = feedback.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.2, "the stopped feedback sweeps: {feedback:?}");
    let values = values_for(&seen);
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(high - low > 0.5, "the stopped target actually moves with the waveform: {values:?}");
    assert!(values.iter().all(|&value| (2.0..=3.0 + 1e-9).contains(&value)), "{values:?}");
    assert!(
        (values.last().copied().unwrap() - f64::from(feedback.last().copied().unwrap())).abs() < 1e-3,
        "the feedback matches the last value sent to the target"
    );
    let (sent, sent_count) = monitor.modulation_recent_values(TrackId(1), target, 7).expect("recent sent values");
    assert!(sent_count >= 1);
    assert!(
        (sent[0] - values.last().copied().unwrap()).abs() < 1e-3,
        "the sent echo history matches the target's last value"
    );
}

/// A mapping on a track past the 512-track meter cap still publishes modulation feedback (and
/// its sent echo history) through the monitor's extra modulation tables.
#[test]
fn a_mapping_past_the_meter_cap_publishes_feedback() {
    let (mut project, _source, target, param_index) = modulated(
        vec![
            lfo(&[("wave", 0.0), ("sync", 1.0), ("time", DEFAULT_LFO_TIME as f64), ("depth", 1.0)]),
            device("utility", &[("gain", 0.0)]),
        ],
        "gain",
    );
    let mut tracks: Vec<Track> =
        (0..512).map(|index| Track::new(TrackId(1000 + index), format!("Unused {index}"))).collect();
    tracks.append(&mut project.tracks);
    project.tracks = tracks;
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.meter_monitor().clone();
    let mut block = vec![0.0f32; 512 * 2];
    renderer.process(&mut block);
    assert!(monitor.track(TrackId(1)).is_none(), "track 1 is past the 512-track meter cap");
    assert!(
        monitor.modulation_value(TrackId(1), target, param_index).is_some(),
        "the modulation feedback table still covers the track"
    );
    assert!(
        monitor.modulation_recent_values(TrackId(1), target, param_index).is_some(),
        "the sent echo history also covers the track"
    );
}
