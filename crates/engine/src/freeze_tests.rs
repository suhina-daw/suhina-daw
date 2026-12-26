// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The render a freeze plays (`docs/spec/track-freeze.md` › The render): the track's chain
//! before its fader, the node render with the strip neutral, and the tail past the end.

use suhina_model::*;

use super::{FreezeRender, TAIL_MAX_SECONDS, TAIL_QUIET_SECONDS};
use crate::chain_tests::{SR, device, max_diff, note, peak, project};
use crate::{AudioPool, DeviceAssets, Plugins, RenderError, RenderInputs, render_offline_from};

fn inputs() -> RenderInputs {
    RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
        .with_assets(&DeviceAssets::new())
        .with_plugins(Plugins::new())
}

fn frozen(project: &Project, block: usize) -> Vec<f32> {
    let mut job = FreezeRender::new(project, inputs(), SR, TrackId(1)).unwrap_or_else(|e| panic!("{e}"));
    let mut out = Vec::new();
    while let Some(samples) = job.step(block) {
        out.extend_from_slice(samples);
    }
    out
}

/// The node render of track 1 as it is: with its fader, pan and mute.
fn node(project: &Project) -> Vec<f32> {
    render_offline_from(project, inputs(), SR, 512, Some(TrackId(1))).unwrap_or_else(|e| panic!("{e}"))
}

fn lane(param: &str, points: &[(f64, f64)]) -> AutomationLane {
    AutomationLane {
        param: param.into(),
        points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
        enabled: true,
    }
}

#[test]
fn the_strips_fader_pan_mute_solo_and_lanes_are_not_in_the_render() {
    let plain = project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[])]);
    let mut strip = plain.clone();
    let channel = strip.channel_mut(ChannelId(1)).unwrap_or_else(|| panic!("channel 1"));
    channel.volume = 0.25;
    channel.pan = -1.0;
    channel.mute = true;
    channel.automation.push(lane("volume", &[(0.0, 0.1), (4.0, 1.5)]));
    // Another track soloed would silence track 1 in the mix.
    strip.channels.push(Channel { solo: true, ..Channel::new(ChannelId(2), "solo") });
    strip.tracks.push(Track { channel: Some(ChannelId(2)), ..Track::new(TrackId(2), "solo") });
    strip.tracks[0].crossfade_assign = CrossfadeAssign::A;

    let expected = node(&plain);
    let got = frozen(&strip, 512);
    assert!(peak(&expected) > 0.1, "the track plays");
    assert_eq!(got.len(), expected.len(), "no tail: the arrangement's length");
    assert_eq!(max_diff(&got, &expected), 0.0, "the chain's output, bit for bit");
}

#[test]
fn a_delays_tail_is_kept_past_the_end_and_its_silence_is_cut() {
    let echo = project(vec![note(0.0, 0.25, 69)], 1.0, vec![device("delay", &[("feedback", 0.5), ("mix", 0.5)])]);
    let length = node(&echo).len();
    let got = frozen(&echo, 512);
    let most = length + 2 * (SR * TAIL_MAX_SECONDS) as usize;
    assert!(got.len() > length, "the echoes go on after the clip: {} after {length}", got.len());
    assert!(got.len() < most, "the tail ends once it is silent");
    let last = got.get(got.len() - 2..).unwrap_or_default();
    assert!(peak(last) > 0.0, "the file ends with the last sound, not with silence");
}

#[test]
fn the_render_is_the_same_in_any_block_size() {
    let echo = project(vec![note(0.0, 0.5, 60), note(1.0, 0.5, 64)], 2.0, vec![device("delay", &[])]);
    let small = frozen(&echo, 64);
    let large = frozen(&echo, 1024);
    assert_eq!(small.len(), large.len());
    assert_eq!(max_diff(&small, &large), 0.0);
}

#[test]
fn a_track_without_a_channel_is_refused() {
    let plain = project(vec![note(0.0, 1.0, 69)], 1.0, vec![]);
    let got = FreezeRender::new(&plain, inputs(), SR, TrackId(99)).map(|_| ());
    assert!(matches!(got, Err(RenderError::UnknownSource(TrackId(99)))), "{got:?}");
}

#[test]
fn the_job_reports_progress_and_holds_only_the_silent_tail() {
    let echo = project(vec![note(0.0, 0.5, 60)], 2.0, vec![device("delay", &[])]);
    let mut job = FreezeRender::new(&echo, inputs(), SR, TrackId(1)).unwrap_or_else(|e| panic!("{e}"));
    let mut seen = vec![job.progress()];
    let quiet_most = 2 * ((SR * TAIL_QUIET_SECONDS) as usize + 512);
    while job.step(512).is_some() {
        assert!(job.held.len() <= quiet_most, "no more than the silence that ends the tail: {}", job.held.len());
        seen.push(job.progress());
    }
    assert_eq!(seen.first().copied(), Some(0.0));
    assert_eq!(seen.last().copied(), Some(1.0));
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress only grows");
    assert!(job.step(512).is_none(), "a complete job renders nothing more");
}

/// Track 1 of `project` with track 2 beside it: a limiter (which has latency) on its own channel.
fn with_limiter_track(one: &Project) -> Project {
    let mut two = one.clone();
    two.channels.push(Channel { devices: vec![device("limiter", &[])], ..Channel::new(ChannelId(2), "lim") });
    two.tracks.push(Track { channel: Some(ChannelId(2)), ..Track::new(TrackId(2), "lim") });
    two
}

#[test]
fn another_tracks_latency_does_not_move_the_render() {
    let one = project(vec![note(0.0, 1.0, 69)], 2.0, vec![]);
    let two = with_limiter_track(&one);
    assert_eq!(max_diff(&frozen(&one, 512), &frozen(&two, 512)), 0.0);
    assert_eq!(frozen(&one, 512).len(), frozen(&two, 512).len());
}

#[test]
fn the_chains_own_latency_is_cut_from_the_start() {
    // A limiter far below its ceiling only delays.
    let plain = project(vec![note(0.0, 1.0, 69)], 2.0, vec![device("utility", &[("gain", -24.0)])]);
    let mut limited = plain.clone();
    limited.channels[0].devices.push(device("limiter", &[]));
    let inputs = inputs();
    let job = FreezeRender::new(&limited, inputs, SR, TrackId(1)).unwrap_or_else(|e| panic!("{e}"));
    assert!(job.latency > 0, "the limiter has latency");
    let (expected, got) = (frozen(&plain, 512), frozen(&limited, 512));
    let onset = |samples: &[f32]| samples.iter().position(|s| s.abs() > 1e-4);
    assert!(onset(&expected).is_some());
    assert_eq!(onset(&got), onset(&expected), "the first note starts where it did");
    assert_eq!(got.len(), expected.len());
}

#[test]
fn a_freeze_project_is_its_own_freeze_project() {
    let one = with_limiter_track(&project(vec![note(0.0, 1.0, 69)], 2.0, vec![device("utility", &[])]));
    let mut one = one;
    one.assign_ids().unwrap_or_else(|e| panic!("{e:?}"));
    let once = super::freeze_project(&one, TrackId(1));
    assert_eq!(once.validate(), Ok(()), "its id counter is above its ids");
    assert_eq!(super::freeze_project(&once, TrackId(1)), once);
}

#[test]
fn the_freeze_project_changes_with_what_is_heard_and_not_with_the_rest() {
    let one = project(vec![note(0.0, 1.0, 69)], 2.0, vec![device("utility", &[])]);
    let of = |p: &Project| format!("{:?}", super::freeze_project(p, TrackId(1)));
    let base = of(&one);

    // Not heard in the render: another track, names, the strip, the loop region, the launcher.
    let mut same = with_limiter_track(&one);
    same.tracks[0].name = "renamed".into();
    same.channels[0].name = "renamed".into();
    same.channels[0].volume = 0.3;
    same.transport.loop_range = Some(LoopRange { start: 1.0, end: 2.0 });
    same.launcher = Launcher::default();
    assert_eq!(of(&same), base);

    // Heard: the tempo, a device's parameter, a note.
    let mut tempo = one.clone();
    tempo.transport.tempo_bpm = 90.0;
    assert_ne!(of(&tempo), base);
    let mut param = one.clone();
    param.channels[0].devices = vec![device("utility", &[("gain", 0.5)])];
    assert_ne!(of(&param), base);
    let other_note = project(vec![note(0.0, 1.0, 70)], 2.0, vec![device("utility", &[])]);
    assert_ne!(of(&other_note), base);
}

#[test]
fn a_device_keys_source_track_is_kept() {
    let mut keyed = with_limiter_track(&project(vec![note(0.0, 1.0, 69)], 2.0, vec![]));
    keyed.channels[0].devices =
        vec![Device { inputs: vec![DeviceInput::key(ChannelId(2), TapPoint::PostFx)], ..device("compressor", &[]) }];
    let frozen = super::freeze_project(&keyed, TrackId(1));
    let tracks: Vec<TrackId> = frozen.tracks.iter().map(|t| t.id).collect();
    assert_eq!(tracks, vec![TrackId(1), TrackId(2)]);
}

/// A frozen track's render keeps the LFO mappings on its kept channels, and an edit to a
/// mapping changes the freeze project so a stale frozen file is not reused.
#[test]
fn freeze_keeps_lfo_mappings_on_its_kept_channels() {
    let mut project = project(
        vec![note(0.0, 4.0, 69)],
        4.0,
        vec![device("lfo", &[("sync", 1.0), ("wave", 0.0), ("depth", 1.0)]), device("utility", &[("gain", 0.0)])],
    );
    project.assign_ids().unwrap_or_else(|e| panic!("{e:?}"));
    let source = project.channels[0].devices[0].id;
    let target = project.channels[0].devices[1].id;
    let mapping =
        ModulationMapping { source, target, slot: 1, param: "gain".into(), min: 0.0, max: 1.0, bipolar: true };
    project.modulations.push(mapping.clone());
    let frozen_project = super::freeze_project(&project, TrackId(1));
    assert_eq!(frozen_project.modulations, vec![mapping], "the freeze project keeps the mapping");
    let rendered = frozen(&project, 512);
    let live = node(&project);
    assert_eq!(rendered.len(), live.len());
    assert_eq!(max_diff(&rendered, &live), 0.0, "the frozen render applies the mapping like the live chain");
    let mut edited = project.clone();
    edited.modulations[0].max = 0.5;
    assert_ne!(
        super::freeze_project(&edited, TrackId(1)),
        frozen_project,
        "editing a mapping invalidates the frozen render"
    );
}
