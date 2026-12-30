// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in parameters from the engine (#109) with a stand-in processor: set values, values set
//! while playing, and automation lanes, heard at their frames in offline renders and in real
//! time.

use crate::{RenderInputs, RenderOptions, render_offline_from};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use suhina_device_api::NoteEvent;
use suhina_model::*;

use crate::chain_tests::{BEAT, SR, blocks, device, note, project};
use crate::plugin_params::value_at;
use crate::{AudioPool, ParamEvent, PluginProcessor, PluginSlotInfo, Plugins, RAMP_STEP, Renderer, plugin_devices};

/// The parameter values a stand-in got: frame in the output, id, value.
type Seen = Arc<Mutex<Vec<(usize, u32, f64)>>>;

/// A stand-in plug-in that plays its parameter 0 as a constant on both sides, changing it at
/// the frame each value arrives: what it plays is what the engine automated, frame by frame.
struct Level {
    value: f32,
    pending: Vec<ParamEvent>,
    /// Every parameter value it got, at its frame in the output.
    seen: Seen,
    frames: usize,
}

impl Level {
    fn new() -> (Self, Seen) {
        let seen = Arc::default();
        (Self { value: 1.0, pending: Vec::new(), seen: Arc::clone(&seen), frames: 0 }, seen)
    }
}

impl PluginProcessor for Level {
    fn process(&mut self, buffer: &mut [f32], _events: &[(usize, NoteEvent)], _timeout: Duration) -> bool {
        if let Ok(mut seen) = self.seen.lock() {
            seen.extend(self.pending.iter().map(|e| (self.frames + e.frame, e.id, e.value)));
        }
        let mut next = self.pending.iter().peekable();
        for (frame, pair) in buffer.chunks_mut(2).enumerate() {
            while let Some(event) = next.next_if(|e| e.frame <= frame) {
                if event.id == 0 {
                    self.value = event.value as f32;
                }
            }
            pair.iter_mut().for_each(|s| *s = self.value);
        }
        self.frames += buffer.len() / 2;
        true
    }

    fn automate(&mut self, params: &[ParamEvent]) {
        self.pending.clear();
        self.pending.extend_from_slice(params);
    }
}

fn clap() -> DeviceKind {
    DeviceKind::Clap { id: "org.suhina.test.level".into() }
}

/// A track playing a note for `beats` beats, with the stand-in on it: `params` set, `lane`
/// automating parameter 0.
fn automated(beats: f64, params: &[(&str, f64)], lane: &[(f64, f64)]) -> Project {
    let mut plug = device("plug-in", params);
    plug.kind = clap();
    if !lane.is_empty() {
        plug.automation = vec![AutomationLane {
            param: "0".into(),
            points: lane.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
            enabled: true,
        }];
    }
    project(vec![note(0.0, beats, 69)], beats, vec![plug])
}

fn with_level(project: &Project) -> (Plugins, Seen) {
    let (level, seen) = Level::new();
    let mut plugins = Plugins::new();
    if let Some(found) = plugin_devices(project).first() {
        plugins.insert(
            found.key,
            PluginSlotInfo { instrument: false, note_instances: false, latency: 0 },
            Box::new(level),
        );
    }
    (plugins, seen)
}

#[test]
fn an_offline_render_plays_the_automation() {
    // Parameter 0 rises from 0 at beat 1 to 1 at beat 3, then jumps to 0.5 at beat 3.
    let lane = [(1.0, 0.0), (3.0, 1.0), (3.0, 0.5)];
    let project = automated(4.0, &[], &lane);
    let points: Vec<(u64, f64)> = lane.iter().map(|&(beat, v)| ((beat * BEAT as f64) as u64, v)).collect();
    // Steepest change in RAMP_STEP frames.
    let step = RAMP_STEP as f64 / (2.0 * BEAT as f64);
    for block in [512, 333, 1024] {
        let (plugins, seen) = with_level(&project);
        let out = render_offline_from(
            &project,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            block,
            None,
        )
        .unwrap();
        // The track's gains scale what the plug-in plays; a frame that played 0.5 tells by how
        // much.
        let unit = f64::from(out[(3 * BEAT + 100) * 2]) / 0.5;
        assert!(unit > 0.1, "{unit}");
        for frame in 0..4 * BEAT {
            let heard = f64::from(out[frame * 2]) / unit;
            let wanted = value_at(&points, frame as u64).unwrap_or(1.0);
            assert!((heard - wanted).abs() <= step + 1e-4, "block {block}, frame {frame}: {heard} for {wanted}");
        }
        // The values came at their frames: every point exactly, the ramp every RAMP_STEP.
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|&(frame, id, v)| frame == BEAT * 3 && id == 0 && v == 0.5), "the jump at its frame");
        assert!(seen.iter().all(|&(frame, _, v)| (v - value_at(&points, frame as u64).unwrap_or(v)).abs() < 1e-9));
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "in frame order");
    }
}

#[test]
fn set_values_go_at_the_start_and_a_lane_wins_while_it_plays() {
    // Parameter 0 set to 0.25, parameter 4 to 0.75: both at the first frame.
    let project = automated(1.0, &[("0", 0.25), ("4", 0.75)], &[]);
    let (plugins, seen) = with_level(&project);
    let out = render_offline_from(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!(out.iter().step_by(2).take(BEAT).all(|&s| (s - out[0]).abs() < 1e-7 && s > 0.0));
    let seen = seen.lock().unwrap().clone();
    assert_eq!(&seen[..2], [(0, 0, 0.25), (0, 4, 0.75)]);

    // With a lane on parameter 0, the lane's value follows the set one at the first frame.
    let project = automated(1.0, &[("0", 0.25)], &[(0.0, 0.5)]);
    let (plugins, seen) = with_level(&project);
    let _ = render_offline_from(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        512,
        None,
    )
    .unwrap();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(&seen[..2], [(0, 0, 0.25), (0, 0, 0.5)]);
}

#[test]
fn a_value_set_while_playing_is_heard_from_the_next_block() {
    let project = automated(4.0, &[], &[]);
    let (plugins, seen) = with_level(&project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 10, 480);
    // Device 0, parameter id 0.
    controller.set_device_param(TrackId(1), 0, 0, 0.25).unwrap();
    out.extend(blocks(&mut renderer, 10, 480));
    let before = out[9 * 480 * 2];
    let after = out[10 * 480 * 2];
    assert!(before > 0.0 && (after / before - 0.25).abs() < 1e-6, "{before} {after}");
    assert_eq!(seen.lock().unwrap().as_slice(), [(4_800, 0, 0.25)]);
}

/// A plug-in's parameter and a graph that both came between two callbacks: the plug-in gets the
/// value the graph's project holds, not an older message's.
#[test]
fn a_queued_plug_in_parameter_takes_the_value_of_the_graph_that_covers_it() {
    let stored = automated(4.0, &[("0", 0.5)], &[]);
    let unset = automated(4.0, &[], &[]);
    // (The project, the value sent before its graph, what the plug-in gets after its start.)
    let cases: [(&Project, f64, &[f64]); 3] = [
        // Undone: the stored value stays.
        (&stored, 0.25, &[0.5]),
        // The first change of a parameter the project held no value for, undone: nothing.
        (&unset, 0.25, &[]),
        // The project's own value, sent to a plug-in whose editor moved it: it still goes out.
        (&stored, 0.5, &[0.5]),
    ];
    for (project, sent, expected) in cases {
        let (plugins, seen) = with_level(project);
        let mut renderer = Renderer::build(
            project,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let _ = blocks(&mut renderer, 2, 480);
        seen.lock().unwrap().clear();
        let key = crate::plugin_devices(project)[0].key;
        controller.set_plugin_param(TrackId(1), key, 0, sent).unwrap();
        controller.update(project).unwrap();
        renderer.receive_swap();
        renderer.apply_swap();
        renderer.receive_params();
        let _ = blocks(&mut renderer, 4, 480);
        let values: Vec<f64> = seen.lock().unwrap().iter().map(|&(_, _, value)| value).collect();
        assert_eq!(values, expected, "sent {sent}");
        // A change after it is heard as ever.
        controller.set_plugin_param(TrackId(1), key, 0, 0.75).unwrap();
        let _ = blocks(&mut renderer, 2, 480);
        assert_eq!(seen.lock().unwrap().last().map(|&(_, _, value)| value), Some(0.75));
    }
}

#[test]
fn an_edit_resends_only_the_values_that_changed() {
    let project = automated(4.0, &[("0", 0.5), ("1", 0.5)], &[]);
    let (plugins, seen) = with_level(&project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let _ = blocks(&mut renderer, 10, 480);
    let mut edited = project.clone();
    edited.channels[0].devices[0].params[1].value = 0.9;
    controller.update(&edited).unwrap();
    let _ = blocks(&mut renderer, 40, 480);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!((seen[2].1, seen[2].2), (1, 0.9));
}

/// A device added beside a running plug-in changes its chain, which is built again: the
/// plug-in keeps running with what it was sent, so a value turned in its own window meanwhile
/// is not set back to the project's (#916).
#[test]
fn a_device_added_beside_a_plug_in_does_not_send_its_set_values_again() {
    let project = automated(4.0, &[("0", 0.5), ("1", 0.5)], &[]);
    let (plugins, seen) = with_level(&project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let _ = blocks(&mut renderer, 10, 480);
    let mut edited = project.clone();
    edited.channels[0].devices.push(device("utility", &[]));
    controller.update(&edited).unwrap();
    let _ = blocks(&mut renderer, 40, 480);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "only the first two set values, at the start: {seen:?}");
}

/// A plug-in inside a group switched off and on again keeps what it was sent: only a value the
/// project changed while the group was off goes to it, not every set value again, which would
/// undo what was turned in its own window meanwhile (#916).
#[test]
fn a_plug_in_in_a_group_switched_off_and_on_gets_only_the_values_changed_meanwhile() {
    let mut project = automated(8.0, &[("0", 0.5), ("1", 0.5)], &[]);
    let plug = project.channels[0].devices.remove(0);
    project.channels[0]
        .devices
        .push(Device::group("G", DeviceGroup::with_branches(vec![Branch { devices: vec![plug], ..Branch::new("B") }])));
    project.assign_ids().unwrap();
    let (plugins, seen) = with_level(&project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let _ = blocks(&mut renderer, 10, 480);
    project.channels[0].devices[0].enabled = false;
    controller.update(&project).unwrap();
    let _ = blocks(&mut renderer, 20, 480);
    if let DeviceKind::Group(group) = &mut project.channels[0].devices[0].kind
        && let Some(param) = group.branches[0].devices[0].params.iter_mut().find(|p| p.id == "1")
    {
        param.value = 0.9;
    }
    controller.update(&project).unwrap();
    let _ = blocks(&mut renderer, 20, 480);
    project.channels[0].devices[0].enabled = true;
    controller.update(&project).unwrap();
    let _ = blocks(&mut renderer, 40, 480);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "the two set values at the start, then the changed one: {seen:?}");
    assert_eq!((seen[2].1, seen[2].2), (1, 0.9));
}

#[test]
fn clip_host_receives_saved_and_live_parameters_when_processing_alone() {
    let mut project = automated(4.0, &[("74", 0.5)], &[]);
    project.channels[0].devices[0].clip_host = true;
    let (plugins, seen) = with_level(&project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()).with_plugins(plugins),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let _ = blocks(&mut renderer, 2, 480);
    controller.set_device_param(TrackId(1), 0, 74, 1.0).unwrap();
    let _ = blocks(&mut renderer, 2, 480);
    assert_eq!(seen.lock().unwrap().as_slice(), [(0, 74, 0.5), (960, 74, 1.0)]);
}

/// A modulated parameter closes a historical span at its boundary even when its effective value
/// has not changed, so a VST3 plug-in does not ramp across the boundary.
#[test]
fn a_modulated_plugin_parameter_closes_a_historical_span_at_its_boundary() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    assert!(params.push_modulation(7, 0, 0.2));
    assert!(params.push_modulation(7, 40, 0.4));
    let mut songs = crate::plugin::SongHistory::new(SR);
    let position =
        |position| crate::SongPosition { playing: true, position, tempo: 120.0, beat: 0.0, ..Default::default() };
    songs.record(position(900), 64);
    songs.record(position(0), 64);
    params.plan_delayed(&songs, 32, 128);
    let frames: Vec<usize> = params.block().iter().filter(|event| event.id == 7).map(|event| event.frame).collect();
    assert!(frames.contains(&31), "closing point at the span boundary: {frames:?}");
    assert!(frames.contains(&40), "delta change in the second span: {frames:?}");
}

/// A non-advancing pre-roll span holds its value through its frames, and a modulated plug-in
/// parameter still closes the span at its last frame before the advancing span starts.
#[test]
fn a_modulated_plugin_parameter_closes_a_non_advancing_preroll_span_at_its_boundary() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    assert!(params.push_modulation(7, 0, 0.2));
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() }, 64);
    params.plan_delayed(&songs, 50, 128);
    let events: Vec<(usize, f64)> =
        params.block().iter().filter(|event| event.id == 7).map(|event| (event.frame, event.value)).collect();
    let start = events.iter().find(|&&(frame, _)| frame == 0).map(|&(_, value)| value).expect("span start");
    let boundary = events.iter().find(|&&(frame, _)| frame == 49).map(|&(_, value)| value).expect("pre-roll boundary");
    assert!((start - boundary).abs() < 1e-9, "the held value closes the pre-roll span: {events:?}");
}

/// A stopped plug-in span emits modulation deltas at their frames instead of dropping changes
/// after frame 0 and advancing the monitor ahead of the plug-in.
#[test]
fn a_stopped_modulated_plugin_parameter_sends_changes_after_frame_zero() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    assert!(params.push_modulation(7, 0, 0.2));
    assert!(params.push_modulation(7, 72, 0.4));
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(crate::SongPosition::default(), 512);
    params.plan_delayed(&songs, 0, 512);
    let events: Vec<(usize, f64)> =
        params.block().iter().filter(|event| event.id == 7).map(|event| (event.frame, event.value)).collect();
    assert_eq!(events, [(0, 0.7), (72, 0.9)], "a stopped span emits every modulation change at its frame");
}

/// A parked stopped plug-in (after its first block) still sends a modulation delta that changes
/// at frame 0, as a range edit or a held output change produces.
#[test]
fn a_parked_stopped_modulated_plugin_parameter_sends_frame_zero_changes() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(crate::SongPosition::default(), 512);
    params.plan_delayed(&songs, 0, 512);
    params.begin_modulation_block();
    assert!(params.push_modulation(7, 0, 0.2));
    assert!(params.push_modulation(7, 72, 0.4));
    params.plan_delayed(&songs, 0, 512);
    let events: Vec<(usize, f64)> =
        params.block().iter().filter(|event| event.id == 7).map(|event| (event.frame, event.value)).collect();
    assert_eq!(events, [(0, 0.7), (72, 0.9)], "a parked stopped span emits the frame-0 change and later changes");
    // A later stopped block with only a frame-0 change also emits it.
    params.begin_modulation_block();
    assert!(params.push_modulation(7, 0, 0.6));
    params.plan_delayed(&songs, 0, 512);
    let events: Vec<(usize, f64)> =
        params.block().iter().filter(|event| event.id == 7).map(|event| (event.frame, event.value)).collect();
    assert_eq!(events, [(0, 1.0)], "frame-0 change sent: {events:?}");
}

/// A full modulation change list does not advance the parameter's current delta, so the next
/// block retries the dropped change instead of losing it.
#[test]
fn a_full_modulation_change_list_keeps_the_previous_delta_for_a_retry() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    for frame in 0..64 {
        assert!(params.push_modulation(7, frame, 0.1));
    }
    assert!(!params.push_modulation(7, 64, 0.9), "the reserved change list is full");
    params.begin_modulation_block();
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() }, 64);
    params.plan_delayed(&songs, 0, 64);
    let first = params.block().iter().find(|event| event.id == 7).expect("modulated event");
    assert!((first.value - 0.6).abs() < 1e-9, "the dropped 0.9 did not become the current delta: {}", first.value);
}

/// Span boundaries keep priority over intermediate points when the block's event budget is full,
/// without crowding out later spans' starts.
#[test]
fn span_boundaries_keep_priority_when_the_block_is_full() {
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(crate::SongPosition { playing: true, ..Default::default() }, 64);
    songs.record(crate::SongPosition { position: 1000, playing: true, ..Default::default() }, 64);
    let mut device = unit_device(&[], &[]);
    device.automation = (0..128)
        .map(|id| AutomationLane {
            param: id.to_string(),
            enabled: true,
            points: vec![
                AutomationPoint::new(0.0, 0.0),
                AutomationPoint::new(1.0, 1.0),
                AutomationPoint::new(32.0, 0.5),
            ]
            .into(),
        })
        .collect();
    let mut params = crate::plugin_params::SlotParams::new(&device, 1.0, &[]);
    params.plan_delayed(&songs, 50, 64);
    let block = params.block();
    assert_eq!(block.len(), crate::MAX_BLOCK_PARAMS);
    for id in 0..128 {
        assert!(block.iter().any(|event| event.id == id && event.frame == 0), "lane {id} start");
        assert!(block.iter().any(|event| event.id == id && event.frame == 49), "lane {id} boundary");
        assert!(block.iter().any(|event| event.id == id && event.frame == 50), "lane {id} later span start");
    }
}

/// When many LFO mappings target one plug-in, the block's event budget is shared across them
/// instead of the first ~16 mappings consuming every event and starving the rest.
#[test]
fn many_modulated_parameters_share_the_block_event_budget() {
    const COUNT: u32 = 20;
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        unit: suhina_device_api::Unit::None,
    };
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    for id in 1..=COUNT {
        params.add_modulated(id, shape, 0.5, DeviceId(1));
        for frame in (0..1024).step_by(32) {
            assert!(params.push_modulation(id, frame, f64::from(id) * 0.01 + frame as f64 * 1e-4));
        }
    }
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(
        crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() },
        1024,
    );
    params.plan_delayed(&songs, 0, 1024);
    let block = params.block();
    assert!(block.len() <= crate::MAX_BLOCK_PARAMS);
    for id in 1..=COUNT {
        let frames: Vec<usize> = block.iter().filter(|e| e.id == id).map(|e| e.frame).collect();
        assert!(frames.len() >= 20, "parameter {id} got too few events: {frames:?}");
        assert!(frames.iter().any(|&frame| frame > 800), "parameter {id}'s events must span the block: {frames:?}");
    }
}

/// A modulated parameter that also has its own automation lane keeps its delta changes in the
/// block: its participant slot follows the lane, not the compact participant count.
#[test]
fn a_modulated_parameter_with_its_own_lane_keeps_its_delta_changes() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    plug.automation = vec![AutomationLane {
        param: "7".into(),
        points: vec![AutomationPoint::new(0.0, 0.5), AutomationPoint::new(100.0, 0.6)].into(),
        enabled: true,
    }];
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    for frame in (0..1024).step_by(32) {
        assert!(params.push_modulation(7, frame, 0.02 + frame as f64 * 1e-4));
    }
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(
        crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() },
        1024,
    );
    params.plan_delayed(&songs, 0, 1024);
    let frames: Vec<usize> = params.block().iter().filter(|e| e.id == 7).map(|e| e.frame).collect();
    assert!(frames.len() >= 20, "the lane's modulation changes still span the block: {frames:?}");
}

/// Constant automation lanes take no intermediate events, so they do not reserve budget away
/// from a modulated parameter that moves every 32 frames.
#[test]
fn constant_lanes_do_not_reserve_away_a_modulated_parameters_budget() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    plug.automation = (1..=20)
        .map(|id| AutomationLane {
            param: id.to_string(),
            points: vec![AutomationPoint::new(0.0, 0.5), AutomationPoint::new(100.0, 0.5)].into(),
            enabled: true,
        })
        .collect();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(100, shape, 0.5, DeviceId(1));
    for frame in (0..1024).step_by(32) {
        assert!(params.push_modulation(100, frame, 0.01 + frame as f64 * 1e-4));
    }
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(
        crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() },
        1024,
    );
    params.plan_delayed(&songs, 0, 1024);
    let frames: Vec<usize> = params.block().iter().filter(|e| e.id == 100).map(|e| e.frame).collect();
    assert!(frames.len() >= 30, "the modulated parameter kept its changes: {frames:?}");
    assert!(params.block().len() < crate::MAX_BLOCK_PARAMS, "with free block room still left");
}

/// Constant modulated parameters take no intermediate events, so a moving automation lane
/// beside them gets the budget they do not use.
#[test]
fn constant_modulated_parameters_do_not_starve_a_moving_lane() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    plug.automation = vec![AutomationLane {
        param: "1".into(),
        points: vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(10.0, 1.0)].into(),
        enabled: true,
    }];
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        unit: suhina_device_api::Unit::None,
    };
    for id in 2..=65 {
        params.add_modulated(id, shape, 0.5, DeviceId(1));
    }
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs.record(
        crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() },
        1024,
    );
    params.plan_delayed(&songs, 0, 1024);
    let lane: Vec<usize> = params.block().iter().filter(|e| e.id == 1).map(|e| e.frame).collect();
    assert!(lane.len() > 10, "the moving lane kept its ramp events: {lane:?}");
    assert!(params.block().len() < crate::MAX_BLOCK_PARAMS, "within the block cap");
}

fn unit_device(params: &[(&str, f64)], lanes: &[(&str, &[(f64, f64)])]) -> Device {
    Device {
        params: params.iter().map(|(id, v)| DeviceParam::new(*id, *v)).collect(),
        automation: lanes
            .iter()
            .map(|(param, points)| AutomationLane {
                param: (*param).into(),
                points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                enabled: true,
            })
            .collect(),
        ..Device::new("P", DeviceKind::Clap { id: "x".into() })
    }
}

#[test]
fn a_lane_is_a_line_between_its_points() {
    let points = [(100, 0.0), (200, 1.0), (200, 0.25), (300, 0.25)];
    assert_eq!(value_at(&points, 0), Some(0.0));
    assert_eq!(value_at(&points, 150), Some(0.5));
    // Two points at one frame: a jump, the later wins from there on.
    assert_eq!(value_at(&points, 199), Some(0.99));
    assert_eq!(value_at(&points, 200), Some(0.25));
    assert_eq!(value_at(&points, 1_000), Some(0.25));
    assert_eq!(value_at(&[], 5), None);
}

#[test]
fn set_values_go_first_then_the_lanes_at_their_frames() {
    // 1 beat = 100 frames.
    let mut params = crate::plugin_params::SlotParams::new(
        &unit_device(&[("7", 0.5), ("x", 1.0)], &[("3", &[(1.0, 0.0), (2.0, 1.0)])]),
        100.0,
        &[],
    );
    params.plan(None, 0, 256);
    // Stopped: the set value only (the id that is not a number is left out); the lane waits
    // for the transport to move.
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 7, value: 0.5 }]);
    params.plan(None, 0, 256);
    assert!(params.block().is_empty(), "sent once");
    // Playing from frame 0: flat until frame 100, then a ramp to frame 200, sent every
    // RAMP_STEP frames and at the points.
    params.plan(Some(0), 0, 256);
    let frames: Vec<usize> = params.block().iter().map(|e| e.frame).collect();
    assert_eq!(frames, [0, 128, 192, 200]);
    let values: Vec<f64> = params.block().iter().map(|e| e.value).collect();
    assert_eq!(values, [0.0, 0.28, 0.92, 1.0]);
    // A span of the block gets its own events, from its start.
    assert_eq!(
        params.span(150, 256),
        [ParamEvent { frame: 42, id: 3, value: 0.92 }, ParamEvent { frame: 50, id: 3, value: 1.0 }]
    );
    // A restart sends the set values again; a value set while playing goes next block.
    params.restart();
    params.set(9, 0.75);
    params.plan(None, 150, 64);
    assert_eq!(
        params.block(),
        [
            ParamEvent { frame: 0, id: 7, value: 0.5 },
            ParamEvent { frame: 0, id: 9, value: 0.75 },
            ParamEvent { frame: 0, id: 9, value: 0.75 }
        ]
    );
}

/// A parameter that takes steps holds each point's value until the next, as drawn (#1205).
#[test]
fn a_stepped_parameters_lane_holds_each_value() {
    let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    for (stepped, value) in [(&[4][..], 0.0), (&[][..], 0.75)] {
        let mut params = crate::plugin_params::SlotParams::new(&unit_device(&[], &[("4", lane)]), 100.0, stepped);
        params.plan(None, 50, 64);
        params.plan(None, 150, 64);
        assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value }], "{stepped:?}");
    }
}

/// Stopped, a lane sends its value where the transport stands when the transport is moved
/// and when the lanes change, so the plug-in's editor follows the lane while stopped too; a
/// processor that just started keeps the state it was given until then, so opening a
/// project changes nothing in its plug-ins (#1205).
#[test]
fn a_stopped_lane_sends_its_value_at_the_playhead_when_it_changes() {
    let lane: &[(f64, f64)] = &[(0.0, 0.0), (2.0, 1.0)];
    let mut params = crate::plugin_params::SlotParams::new(&unit_device(&[], &[("4", lane)]), 100.0, &[]);
    params.plan(None, 50, 64);
    assert!(params.block().is_empty(), "a processor just started keeps its state");
    params.plan(None, 150, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 0.75 }], "the playhead moved");
    params.plan(None, 150, 64);
    assert!(params.block().is_empty(), "standing still sends nothing more");
    // A graph built again with the same lane sends nothing; an edit of the lane sends the new
    // line's value there.
    let mut same = crate::plugin_params::SlotParams::new(&unit_device(&[], &[("4", lane)]), 100.0, &[]);
    params.adopt(&mut same);
    params.plan(None, 150, 64);
    assert!(params.block().is_empty(), "the same lane");
    let mut fresh = crate::plugin_params::SlotParams::new(&unit_device(&[], &[("4", &[(0.0, 1.0)])]), 100.0, &[]);
    params.adopt(&mut fresh);
    params.plan(None, 150, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
    // A new processor keeps the state it starts with until the transport moves.
    params.restart();
    params.plan(None, 150, 64);
    assert!(params.block().is_empty());
    params.plan(None, 50, 64);
    assert_eq!(params.block(), [ParamEvent { frame: 0, id: 4, value: 1.0 }]);
    // Stopping where it played to sends the value there once more.
    params.plan(Some(150), 150, 64);
    params.plan(None, 214, 64);
    assert_eq!(params.block().len(), 1);
}

#[test]
fn an_edit_sends_only_what_changed() {
    let mut running = crate::plugin_params::SlotParams::new(&unit_device(&[("1", 0.5), ("2", 0.5)], &[]), 100.0, &[]);
    running.plan(None, 0, 64);
    let mut fresh = crate::plugin_params::SlotParams::new(
        &unit_device(&[("1", 0.5), ("2", 0.9)], &[("1", &[(0.0, 0.1)])]),
        100.0,
        &[],
    );
    running.adopt(&mut fresh);
    running.plan(Some(0), 0, 64);
    assert_eq!(
        running.block(),
        [ParamEvent { frame: 0, id: 2, value: 0.9 }, ParamEvent { frame: 0, id: 1, value: 0.1 }]
    );
}

#[test]
fn hostile_lanes_stay_within_bounds() {
    let many: Vec<(f64, f64)> = (0..5_000).map(|i| (f64::from(i) * 0.001, f64::from(i % 2))).collect();
    let wild: &[(f64, f64)] = &[(f64::NAN, 1.0), (-5.0, f64::INFINITY), (1e300, 0.5)];
    let lanes: Vec<(String, &[(f64, f64)])> =
        (0..300).map(|i| (i.to_string(), if i == 0 { wild } else { many.as_slice() })).collect();
    let lanes: Vec<(&str, &[(f64, f64)])> = lanes.iter().map(|(p, l)| (p.as_str(), *l)).collect();
    let mut params = crate::plugin_params::SlotParams::new(&unit_device(&[], &lanes), 22_050.0, &[]);
    for time in [0, 1, u64::MAX / 2, u64::MAX - 10] {
        params.plan(Some(time), time, 1024);
        assert!(params.block().len() <= crate::MAX_BLOCK_PARAMS);
        assert!(params.block().windows(2).all(|w| w[0].frame <= w[1].frame));
        assert!(params.block().iter().all(|e| e.frame < 1024 && e.value.is_finite()));
    }
}
/// An automation point is not delayed when every lane's events fit in the block's budget.
#[test]
fn automation_points_that_fit_the_block_budget_are_not_delayed() {
    let points: &[(f64, f64)] = &[(0.0, 0.0), (8.0, 0.25), (16.0, 0.5), (512.0, 0.5)];
    let mut plug = unit_device(&[], &[]);
    plug.automation = (0..16)
        .map(|id| AutomationLane {
            param: id.to_string(),
            points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
            enabled: true,
        })
        .collect();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 1.0, &[]);
    params.plan(Some(0), 0, 512);
    for lane in 0..16 {
        let frames: Vec<usize> = params.block().iter().filter(|event| event.id == lane).map(|e| e.frame).collect();
        assert_eq!(frames, [0, 8, 16], "lane {lane} kept its point at frame 16: {frames:?}");
    }
}

/// A zero-depth mapping whose lane moves 0 -> 1 -> 0 at frames 0, 8 and 16 keeps all three
/// events without pacing, because demand counts only actual effective-value changes; the same
/// passage gives the same events at a smaller block size.
#[test]
fn mapped_automation_that_fits_keeps_its_events_at_two_block_sizes() {
    let events_for = |block: usize| -> Vec<Vec<usize>> {
        let points: &[(f64, f64)] = &[(0.0, 0.0), (8.0, 1.0), (16.0, 0.0), (1024.0, 0.0)];
        let mut plug = unit_device(&[], &[]);
        plug.automation = (1..=32)
            .map(|id| AutomationLane {
                param: id.to_string(),
                points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                enabled: true,
            })
            .collect();
        let mut params = crate::plugin_params::SlotParams::new(&plug, 1.0, &[]);
        let shape = suhina_device_api::ParamShape {
            kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
            min: 0.0,
            max: 1.0,
            default: 0.5,
            unit: suhina_device_api::Unit::None,
        };
        for id in 1..=32 {
            params.add_modulated(id, shape, 0.5, DeviceId(1));
            assert!(params.push_modulation(id, 0, 0.0), "zero-depth mapping has a frame-0 change");
        }
        let mut songs = crate::plugin::SongHistory::new(SR);
        songs.record(
            crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() },
            block,
        );
        params.plan_delayed(&songs, 0, block);
        (1..=32).map(|id| params.block().iter().filter(|event| event.id == id).map(|e| e.frame).collect()).collect()
    };
    assert_eq!(events_for(1024), vec![vec![0, 8, 16]; 32]);
    assert_eq!(events_for(128), vec![vec![0, 8, 16]; 32]);
}

/// A one-sample delay's pre-roll closes at its start frame, so no extra closing event is
/// reserved: all 32 lanes' 16 events fit in the 512-event budget at their exact offsets.
#[test]
fn a_one_sample_delay_keeps_every_event_that_fits_the_block_budget() {
    let points: Vec<(f64, f64)> =
        (0..=14).map(|step| (f64::from(step * 8), if step % 2 == 0 { 0.0 } else { 1.0 })).collect();
    let mut plug = unit_device(&[], &[]);
    plug.automation = (1..=32)
        .map(|id| AutomationLane {
            param: id.to_string(),
            points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
            enabled: true,
        })
        .collect();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 1.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        unit: suhina_device_api::Unit::None,
    };
    for id in 1..=32 {
        params.add_modulated(id, shape, 0.5, DeviceId(1));
        assert!(params.push_modulation(id, 0, 0.0), "zero-depth mapping has a frame-0 change");
    }
    let mut songs = crate::plugin::SongHistory::new(SR);
    songs
        .record(crate::SongPosition { playing: true, position: 0, tempo: 120.0, beat: 0.0, ..Default::default() }, 256);
    params.plan_delayed(&songs, 1, 256);
    let mut expected = vec![0, 1];
    expected.extend((1..=14).map(|step| 1 + step * 8));
    for id in 1..=32 {
        let frames: Vec<usize> =
            params.block().iter().filter(|event| event.id == id).map(|event| event.frame).collect();
        assert_eq!(frames, expected, "lane {id} kept every event in the 512-event budget");
    }
}

/// A paced-out lane point keeps the previous emitted value, so the same value at the next
/// eligible grid point is retried instead of being suppressed when demand exceeds the budget.
#[test]
fn a_rejected_lane_point_is_retried_at_the_next_eligible_frame() {
    let busy: Vec<(f64, f64)> = (0..32).map(|n| (f64::from(n) * 32.0, f64::from(n % 2))).collect();
    let mut plug = unit_device(&[], &[]);
    plug.automation = (0..32)
        .map(|id| {
            let points: Vec<(f64, f64)> =
                if id == 0 { vec![(0.0, 0.0), (64.0, 1.0), (65.0, 2.0), (1024.0, 2.0)] } else { busy.clone() };
            AutomationLane {
                param: id.to_string(),
                points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
                enabled: true,
            }
        })
        .collect();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 1.0, &[]);
    params.plan(Some(0), 0, 1024);
    let event = params
        .block()
        .iter()
        .find(|event| event.id == 0 && event.frame == 128)
        .unwrap_or_else(|| panic!("the held value is retried at frame 128: {:?}", params.block()));
    assert_eq!(event.value, 2.0);
}

/// Stopped display-only feedback sweeps the monitor value without becoming the last value
/// sent to the plug-in, so echo detection never sees the display waveform.
#[test]
fn stopped_modulation_feedback_stays_apart_from_the_sent_value() {
    let mut plug = device("plug-in", &[]);
    plug.kind = clap();
    let mut params = crate::plugin_params::SlotParams::new(&plug, 100.0, &[]);
    let shape = suhina_device_api::ParamShape {
        kind: suhina_device_api::ShapeKind::Continuous(suhina_device_api::Scale::Linear),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        unit: suhina_device_api::Unit::None,
    };
    params.add_modulated(7, shape, 0.5, DeviceId(1));
    assert!(params.push_modulation(7, 0, 0.1));
    assert!(params.set_modulation_feedback(7, 0.4));
    params.plan(None, 0, 64);
    let sampled = |params: &crate::plugin_params::SlotParams| {
        let mut values = Vec::new();
        params.modulation_values(&mut |_, id, value, delta, clamped, sent| {
            if id == 7 {
                values.push((value, delta, clamped, sent));
            }
        });
        values
    };
    let values = sampled(&params);
    assert_eq!(values.len(), 1);
    let (value, delta, clamped, sent) = values[0];
    assert!((f64::from(value) - 0.9).abs() < 1e-4, "display feedback uses feedback_delta: {value}");
    assert!((f64::from(delta) - 0.4).abs() < 1e-4);
    assert_eq!(clamped, 0);
    assert!((sent - 0.6).abs() < 1e-9, "sent is the effective value pushed: {sent}");
    params.begin_modulation_block();
    assert!(params.set_modulation_feedback(7, 0.2));
    params.plan(None, 0, 64);
    let values = sampled(&params);
    let (value, _, _, sent) = values[0];
    assert!((f64::from(value) - 0.7).abs() < 1e-4, "the display-only wave moved: {value}");
    assert!((sent - 0.6).abs() < 1e-9, "the sent value stayed at the last target value: {sent}");
}
