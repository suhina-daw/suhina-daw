// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A frozen track's file in place of its chain (`docs/spec/track-freeze.md` › The player): the
//! same output bit for bit, never a stale file, and what a stop, a jump and a new graph do to it.

use std::sync::Arc;

use suhina_model::*;

use super::{FADE_SECONDS, FrozenAudio, FrozenTracks, PART_FRAMES};
use crate::chain_tests::{BEAT, SR, blocks, device, max_diff, note, peak, project};
use crate::{AudioPool, FreezeRender, LaunchCommand, RenderInputs, RenderOptions, Renderer};

const TRACK: TrackId = TrackId(1);

fn inputs() -> RenderInputs {
    RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory())
}

/// `project` with track 1 frozen, and its file as a freeze renders it.
fn freeze(project: &Project) -> (Project, FrozenTracks) {
    let mut project = project.clone();
    project.tracks[0].frozen = true;
    let mut render = FreezeRender::new(&project, inputs(), SR, TRACK).unwrap_or_else(|e| panic!("{e}"));
    let mut audio = FrozenAudio::new(SR);
    while let Some(samples) = render.step(512) {
        audio.push(samples);
    }
    let mut frozen = FrozenTracks::default();
    frozen.insert(&project, TRACK, Arc::new(audio));
    (project, frozen)
}

/// `project` with track 1 frozen and a file that is told apart from anything it could play live:
/// each frame is its own number, left, and minus that, right.
fn numbered(project: &Project, frames: usize) -> (Project, FrozenTracks) {
    let mut project = project.clone();
    project.tracks[0].frozen = true;
    let mut audio = FrozenAudio::new(SR);
    let samples: Vec<f32> = (0..frames).flat_map(|i| [number(i), -number(i)]).collect();
    audio.push(&samples);
    let mut frozen = FrozenTracks::default();
    frozen.insert(&project, TRACK, Arc::new(audio));
    (project, frozen)
}

fn number(frame: usize) -> f32 {
    (frame + 1) as f32 / 1_048_576.0
}

fn build(project: &Project, frozen: &FrozenTracks, options: RenderOptions) -> Renderer {
    let inputs = inputs().with_frozen(frozen.clone());
    let mut renderer = Renderer::build(project, inputs, SR, options).unwrap_or_else(|e| panic!("{e}"));
    renderer.set_offline(true);
    renderer
}

/// The whole of `project` in blocks of `block` frames, its latency cut from the start.
fn render(project: &Project, frozen: &FrozenTracks, block: usize) -> Vec<f32> {
    let mut renderer = build(project, frozen, RenderOptions::PLAYING);
    let frames = renderer.length() as usize;
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(block * 2) {
        renderer.process(block);
    }
    out.split_off(renderer.latency() as usize * 2)
}

fn lane(param: &str, points: &[(f64, f64)]) -> AutomationLane {
    AutomationLane {
        param: param.into(),
        points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
        enabled: true,
    }
}

/// A track of built-in devices with a moving fader and pan and a send, a return with a delay, and
/// a second track playing beside it.
fn busy() -> Project {
    let notes = vec![note(0.0, 0.5, 57), note(1.0, 1.0, 64), note(2.5, 1.0, 69)];
    let mut project = project(notes, 4.0, vec![device("utility", &[("gain", -6.0)]), device("delay", &[])]);
    let channel = &mut project.channels[0];
    channel.volume = 0.7;
    channel.automation.push(lane("volume", &[(0.0, 0.2), (3.0, 1.2)]));
    channel.automation.push(lane("pan", &[(0.0, -1.0), (4.0, 1.0)]));
    channel.sends.push(Send { target: ChannelId(2), level: 0.5, pre_fader: false });
    project.channels.push(Channel {
        role: ChannelRole::Effect,
        devices: vec![device("delay", &[])],
        ..Channel::new(ChannelId(2), "return")
    });
    project.tracks.push(Track { channel: Some(ChannelId(2)), ..Track::new(TrackId(2), "return") });
    project.channels.push(Channel { pan: 0.3, ..Channel::new(ChannelId(3), "other") });
    project.tracks.push(Track {
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(3)),
        ..Track::new(TrackId(3), "other")
    });
    let mut other = project.arrangement.lanes[0].clone();
    other.track = Some(TrackId(3));
    project.arrangement.lanes.push(other);
    project
}

#[test]
fn a_frozen_track_sounds_as_its_live_chain_bit_for_bit_in_any_block_size() {
    let live = render(&busy(), &FrozenTracks::default(), 512);
    let (project, frozen) = freeze(&busy());
    assert!(peak(&live) > 0.05, "it plays");
    for block in [1024, 512, 333, 64] {
        let got = render(&project, &frozen, block);
        assert_eq!(got.len(), live.len(), "as long as live");
        assert_eq!(max_diff(&got, &live), 0.0, "blocks of {block}");
    }
    // It is the file that plays: without the devices' sound it is another one.
    let (project, frozen) = numbered(&busy(), 4 * BEAT);
    assert!(max_diff(&render(&project, &frozen, 512), &live) > 0.01);
}

#[test]
fn the_fader_of_a_frozen_track_is_not_in_its_file() {
    let (mut project, frozen) = freeze(&busy());
    project.channels[0].automation.clear();
    project.channels[0].volume = 0.4;
    project.channels[0].pan = -0.5;
    project.channels[0].sends[0].level = 0.1;
    assert!(frozen.current(&project, TRACK).is_some(), "the file still plays");
    let mut live = project.clone();
    live.tracks[0].frozen = false;
    assert!(frozen.current(&live, TRACK).is_none(), "not frozen: the devices play");
    let none = FrozenTracks::default();
    assert_eq!(max_diff(&render(&project, &frozen, 512), &render(&live, &none, 512)), 0.0);
}

/// A change to a project, for a test that tries several.
type Edit = fn(&mut Project);

#[test]
fn a_file_of_another_state_of_the_track_never_plays() {
    let (project, frozen) = numbered(&busy(), 4 * BEAT);
    let edits: [(&str, Edit); 4] = [
        ("a note", |p| {
            p.contents[0].lanes =
                vec![ContentLane { target: None, data: LaneData::Notes(vec![note(0.0, 1.0, 50)].into()) }].into()
        }),
        ("a device", |p| p.channels[0].devices[0] = device("utility", &[("gain", -9.0)])),
        ("the tempo", |p| p.transport.tempo_bpm = 97.0),
        ("the clip", |p| p.arrangement.lanes[0].clips[0].start = 1.0),
    ];
    for (what, edit) in edits {
        let mut edited = project.clone();
        edit(&mut edited);
        let live = render(&edited, &FrozenTracks::default(), 512);
        assert_eq!(max_diff(&render(&edited, &frozen, 512), &live), 0.0, "{what}");
        let mut left = frozen.clone();
        assert!(left.drop_stale(&edited), "{what}");
        assert!(left.is_empty());
    }
    let mut kept = frozen.clone();
    assert!(!kept.drop_stale(&project));
}

#[test]
fn a_file_at_another_sample_rate_does_not_play() {
    let (project, _) = numbered(&busy(), BEAT);
    let mut audio = FrozenAudio::new(44_100);
    audio.push(&[0.5; 2000]);
    let mut frozen = FrozenTracks::default();
    frozen.insert(&project, TRACK, Arc::new(audio));
    let live = render(&project, &FrozenTracks::default(), 512);
    assert_eq!(max_diff(&render(&project, &frozen, 512), &live), 0.0);
}

#[test]
fn a_start_and_a_jump_play_the_file_from_there_and_a_stop_fades_it_out() {
    let one = self::project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[])]);
    let (project, frozen) = numbered(&one, 4 * BEAT);
    let mut renderer = build(&project, &frozen, RenderOptions::STOPPED);
    let mut controller = renderer.controller();
    let mut send = |command| controller.send(command).unwrap_or_else(|e| panic!("{e}"));
    let fade = (FADE_SECONDS * f64::from(SR)) as usize;
    assert_eq!(peak(&blocks(&mut renderer, 2, 256)), 0.0, "silent while stopped");

    send(LaunchCommand::SetPosition { beat: 1.0 });
    send(LaunchCommand::Play);
    let out = blocks(&mut renderer, 2, 512);
    for (frame, [l, r]) in out.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!((*l, *r), (number(BEAT + frame), -number(BEAT + frame)), "frame {frame}");
    }

    // The sound the jump cuts off fades out under the new one.
    send(LaunchCommand::Locate { beat: 3.0 });
    let out = blocks(&mut renderer, 1, 1024);
    let left = |frame: usize| out[frame * 2];
    assert!((left(0) - (number(3 * BEAT) + number(BEAT + 1024))).abs() < 1e-6);
    assert!(left(fade / 2) > number(3 * BEAT + fade / 2));
    assert_eq!(left(fade), number(3 * BEAT + fade), "the old sound is gone");

    send(LaunchCommand::Stop);
    let out = blocks(&mut renderer, 1, 1024);
    assert!(out[0] > 0.0 && out.as_chunks::<2>().0[1..].iter().zip(out.as_chunks::<2>().0).all(|(b, a)| b[0] <= a[0]));
    assert_eq!(peak(&out[fade * 2..]), 0.0, "stopped");
}

#[test]
fn the_loop_repeats_the_file() {
    let mut one = self::project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[])]);
    one.transport.loop_enabled = true;
    one.transport.loop_range = Some(LoopRange { start: 1.0, end: 2.0 });
    let (project, frozen) = numbered(&one, 4 * BEAT);
    let mut renderer = build(&project, &frozen, RenderOptions::PLAYING);
    let out = blocks(&mut renderer, 3 * BEAT / 500, 500);
    let fade = (FADE_SECONDS * f64::from(SR)) as usize;
    assert_eq!(out[(2 * BEAT - 1) * 2], number(2 * BEAT - 1));
    assert_eq!(out[(2 * BEAT + fade) * 2], number(BEAT + fade), "from the loop's start after its end");
}

/// Live, then its file from a new graph on while it plays: with a track beside
/// it whose limiter has latency, the compensation delay after the track is as long as that.
#[test]
fn going_to_the_file_while_playing_is_not_heard() {
    let mut live = self::project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[("gain", -3.0)])]);
    live.channels.push(Channel { devices: vec![device("limiter", &[])], ..Channel::new(ChannelId(2), "lim") });
    live.tracks.push(Track { channel: Some(ChannelId(2)), ..Track::new(TrackId(2), "lim") });
    let expected = {
        let mut renderer = build(&live, &FrozenTracks::default(), RenderOptions::PLAYING);
        assert!(renderer.latency() > 0);
        blocks(&mut renderer, 60, 512)
    };
    let (project, frozen) = freeze(&live);
    let mut renderer = build(&live, &FrozenTracks::default(), RenderOptions::PLAYING);
    let mut controller = renderer.controller();
    let mut got = blocks(&mut renderer, 20, 512);
    controller.set_frozen(frozen);
    controller.update(&project).unwrap_or_else(|e| panic!("{e}"));
    got.extend(blocks(&mut renderer, 20, 512));
    assert!(renderer.graph.chains.iter().any(|c| c.frozen.is_some()), "the file plays");
    assert_eq!(max_diff(&got, &expected), 0.0);
    controller.update(&project).unwrap_or_else(|e| panic!("{e}"));
    got.extend(blocks(&mut renderer, 20, 512));
    assert_eq!(max_diff(&got, &expected), 0.0, "a new graph with the same file");
}

#[test]
fn the_latency_of_the_tracks_devices_is_gone_with_them() {
    let one = self::project(vec![note(0.0, 2.0, 69)], 2.0, vec![device("limiter", &[])]);
    let live = render(&one, &FrozenTracks::default(), 512);
    let (project, frozen) = freeze(&one);
    assert!(build(&one, &FrozenTracks::default(), RenderOptions::PLAYING).latency() > 0);
    assert_eq!(build(&project, &frozen, RenderOptions::PLAYING).latency(), 0);
    let got = render(&project, &frozen, 512);
    assert_eq!(got.len(), live.len());
    assert_eq!(max_diff(&got, &live), 0.0);
}

/// Track 2 with a compressor whose key listens to track 1 at `tap`.
fn keyed(tap: TapPoint) -> Project {
    let mut project = self::project(vec![note(0.0, 2.0, 45)], 4.0, vec![device("utility", &[("gain", -12.0)])]);
    let key = Device { inputs: vec![DeviceInput::key(ChannelId(1), tap)], ..device("compressor", &[]) };
    project.channels.push(Channel { devices: vec![key], ..Channel::new(ChannelId(2), "keyed") });
    project.tracks.push(Track {
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(2)),
        ..Track::new(TrackId(2), "keyed")
    });
    let mut lane = project.arrangement.lanes[0].clone();
    lane.track = Some(TrackId(2));
    project.arrangement.lanes.push(lane);
    project
}

#[test]
fn a_key_hears_a_frozen_track_after_its_devices_and_keeps_it_live_before_them() {
    for (tap, plays) in [(TapPoint::PostFx, true), (TapPoint::PostFader, true), (TapPoint::PreFx, false)] {
        let live = render(&keyed(tap), &FrozenTracks::default(), 512);
        let (project, frozen) = freeze(&keyed(tap));
        assert_eq!(frozen.playing(&project, SR).contains_key(&TRACK), plays, "{tap:?}");
        assert_eq!(max_diff(&render(&project, &frozen, 512), &live), 0.0, "{tap:?}");
    }
}

#[test]
fn no_clip_of_a_frozen_track_launches_and_a_scene_leaves_its_file_playing() {
    let one = self::project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[])]);
    let (project, frozen) = numbered(&one, 4 * BEAT);
    let mut renderer = build(&project, &frozen, RenderOptions::PLAYING);
    let mut controller = renderer.controller();
    let mut send = |command| controller.send(command).unwrap_or_else(|e| panic!("{e}"));
    send(LaunchCommand::SetQuantization(crate::Quantization::None));
    blocks(&mut renderer, 1, 512);
    send(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    let out = blocks(&mut renderer, 1, 512);
    assert_eq!(out[1022], number(512 * 2 - 1));
    send(LaunchCommand::LaunchScene { scene: 0 });
    let out = blocks(&mut renderer, 1, 512);
    assert_eq!(out[1022], number(512 * 3 - 1));
    // With no clip launched there is nothing to stop.
    send(LaunchCommand::StopColumn { column: 0 });
    let out = blocks(&mut renderer, 1, 512);
    assert_eq!(out[1022], number(512 * 4 - 1));
}

#[test]
fn a_track_frozen_while_its_launched_clip_plays_goes_back_to_its_arrangement() {
    let live = self::project(vec![note(0.0, 4.0, 69)], 4.0, vec![device("utility", &[])]);
    let (project, frozen) = numbered(&live, 4 * BEAT);
    let mut renderer = build(&live, &FrozenTracks::default(), RenderOptions::PLAYING);
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::SetQuantization(crate::Quantization::None)).unwrap_or_else(|e| panic!("{e}"));
    blocks(&mut renderer, 1, 512);
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap_or_else(|e| panic!("{e}"));
    blocks(&mut renderer, 1, 512);
    controller.set_frozen(frozen);
    controller.update(&project).unwrap_or_else(|e| panic!("{e}"));
    let out = blocks(&mut renderer, 2, 512);
    assert_eq!(out[2046], number(512 * 4 - 1));
}

#[test]
fn a_clip_on_another_tracks_lane_that_plays_here_is_in_the_file_once() {
    let mut project = busy();
    // Track 3's lane plays a content whose second lane is for track 1.
    let mut shared = project.contents[0].clone();
    shared.id = ContentId(2);
    let own = ContentLane { target: None, data: LaneData::Notes(vec![note(0.0, 1.0, 40)].into()) };
    let here = ContentLane { target: Some(TRACK), data: LaneData::Notes(vec![note(1.0, 1.0, 76)].into()) };
    shared.lanes = vec![own, here].into();
    project.contents.push(shared);
    let clip = Clip::new(ContentId(2), 0.0, 4.0);
    project.arrangement.lanes[1].clips = vec![clip];
    let live = render(&project, &FrozenTracks::default(), 512);
    let (project, frozen) = freeze(&project);
    assert_eq!(max_diff(&render(&project, &frozen, 512), &live), 0.0);
}

#[test]
fn silence_takes_no_memory_and_a_damaged_sample_is_silent() {
    let mut audio = FrozenAudio::new(SR);
    audio.push(&vec![0.0; PART_FRAMES * 20]);
    assert_eq!(audio.bytes(), 0);
    // In pieces that end inside a part and inside the next one.
    audio.push(&[0.25; 10]);
    audio.push(&vec![0.5; PART_FRAMES * 2]);
    audio.push(&[f32::NAN, 1.0]);
    let at = PART_FRAMES as u64 * 10;
    assert_eq!(audio.frame(at - 1), [0.0; 2]);
    assert_eq!(audio.frame(at + 4), [0.25; 2]);
    assert_eq!(audio.frame(at + 5), [0.5; 2]);
    assert_eq!(audio.frame(at + 4 + PART_FRAMES as u64), [0.5; 2]);
    assert_eq!(audio.frame(at + 5 + PART_FRAMES as u64), [0.0, 1.0]);
    assert_eq!(audio.frame(at + 6 + PART_FRAMES as u64), [0.0; 2], "past the end");
    assert_eq!(audio.frame(u64::MAX), [0.0; 2]);
}

#[test]
fn a_lingering_sound_plays_on_an_unfrozen_track_until_it_is_edited() {
    let (mut project, mut frozen) = numbered(&busy(), 4 * BEAT);
    project.tracks[0].frozen = false;
    assert!(frozen.replaced(&project, SR).is_empty());
    assert!(frozen.set_lingering(TRACK, true));
    assert!(!frozen.set_lingering(TRACK, true), "it does already");
    assert_eq!(frozen.replaced(&project, SR), vec![TRACK]);
    project.transport.tempo_bpm = 97.0;
    assert!(frozen.replaced(&project, SR).is_empty());
}
