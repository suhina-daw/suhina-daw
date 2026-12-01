// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The render a freeze plays (`docs/spec/track-freeze.md` › The render): the track's chain
//! before its fader, the node render with the strip neutral, and the tail past the end.

use suhina_model::*;

use super::{TAIL_MAX_SECONDS, render_before_fader};
use crate::chain_tests::{SR, device, max_diff, note, peak, project};
use crate::{AudioPool, DeviceAssets, Plugins, RenderError, RenderInputs, render_offline_from};

fn inputs() -> RenderInputs {
    RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
        .with_assets(&DeviceAssets::new())
        .with_plugins(Plugins::new())
}

fn frozen(project: &Project, block: usize) -> Vec<f32> {
    render_before_fader(project, inputs(), SR, block, TrackId(1)).unwrap_or_else(|e| panic!("{e}"))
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
    let got = render_before_fader(&plain, inputs(), SR, 512, TrackId(99));
    assert!(matches!(got, Err(RenderError::UnknownSource(TrackId(99)))), "{got:?}");
}

#[test]
fn the_job_reports_progress_and_ends_as_the_one_call_does() {
    let echo = project(vec![note(0.0, 0.5, 60)], 2.0, vec![device("delay", &[])]);
    let mut job = super::FreezeRender::new(&echo, inputs(), SR, TrackId(1)).unwrap_or_else(|e| panic!("{e}"));
    let mut seen = vec![job.progress()];
    while job.step(512) {
        seen.push(job.progress());
    }
    seen.push(job.progress());
    assert_eq!(seen.first().copied(), Some(0.0));
    assert_eq!(seen.last().copied(), Some(1.0));
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress only grows");
    assert!(!job.step(512), "a complete job renders nothing more");
    assert_eq!(max_diff(&job.finish(), &frozen(&echo, 512)), 0.0);
}
