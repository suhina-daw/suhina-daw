// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::{RenderInputs, RenderOptions, render_offline_from};
use suhina_model::*;

const SR: u32 = 48_000;

fn note(time: f64, duration: f64, key: u8) -> Note {
    Note {
        time,
        duration,
        key,
        velocity: 1.0,
        release_velocity: 0.5,
        channel: 0,
        muted: false,
        velocity_range: 0,
        expression: None,
    }
}

fn project_with(lanes: Vec<ContentLane>, clips: Vec<Clip>, tracks: u32) -> Project {
    Project {
        tracks: (1..=tracks)
            .map(|i| Track {
                folder: false,
                crossfade_assign: Default::default(),
                frozen: false,
                bus: false,
                among_tracks: false,
                id: TrackId(i),
                name: format!("T{i}"),
                color: None,
                content: ContentKinds { notes: true, audio: false },
                channel: Some(ChannelId(i)),
                parent: None,
                midi_input: Default::default(),
                midi_output: Default::default(),
                audio_input: Default::default(),
                extensions: Extensions::default(),
            })
            .collect(),
        channels: (1..=tracks)
            .map(|i| Channel {
                id: ChannelId(i),
                name: format!("C{i}"),
                role: ChannelRole::Regular,
                volume: 1.0,
                pan: 0.0,
                mute: false,
                solo: false,
                cue: false,
                output: None,
                sends: Vec::new(),
                devices: Vec::new(),
                extensions: Extensions::default(),
                automation: Vec::new(),
            })
            .collect(),
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length: 4.0,
            lanes: lanes.into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane { id: Default::default(), name: "l".into(), track: Some(TrackId(1)), clips }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

fn clip(start: f64, length: f64) -> Clip {
    Clip {
        id: Default::default(),
        content: ContentId(1),
        start,
        length,
        offset: 0.0,
        loop_range: None,
        enabled: true,
        fade_in: 0.0,
        fade_out: 0.0,
        fade_in_curve: Default::default(),
        fade_out_curve: Default::default(),
        follow_action: Default::default(),
        launch: Default::default(),
        color: None,
        ara: None,
        audio: Default::default(),
        swing: Default::default(),
        extensions: Extensions::default(),
    }
}

fn untargeted(notes: Vec<Note>) -> Vec<ContentLane> {
    vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }]
}

/// Frames where sound starts after more than 100 silent frames.
fn onsets(out: &[f32]) -> Vec<usize> {
    let mut result = Vec::new();
    let mut silent_run = usize::MAX;
    for (i, frame) in out.as_chunks::<2>().0.iter().enumerate() {
        let loud = frame.iter().any(|s| s.abs() > 1e-6);
        if loud && silent_run > 100 {
            result.push(i);
        }
        silent_run = if loud { 0 } else { silent_run.saturating_add(1) };
    }
    result
}

/// A sine starts at phase zero, so the first audible frame lands a frame or two after note-on.
fn assert_onsets(out: &[f32], expected: &[usize]) {
    let actual = onsets(out);
    assert_eq!(actual.len(), expected.len(), "onsets {actual:?}, expected {expected:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!(a.abs_diff(*e) <= 2, "onsets {actual:?}, expected {expected:?}");
    }
}

#[test]
fn empty_project_renders_nothing() {
    assert_eq!(render_offline(&Project::default(), SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
}

#[test]
fn a_suspended_project_has_no_held_note_release_on_return() {
    let project = project_with(untargeted(vec![note(0.0, 4.0, 60)]), vec![clip(0.0, 4.0)], 1);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; 128];
    for _ in 0..16 {
        renderer.process(&mut block);
    }
    assert!(block.iter().any(|sample| sample.abs() > 0.01));
    renderer.settle_suspended(&mut controller);
    renderer.process(&mut block);
    assert!(block.iter().all(|sample| *sample == 0.0), "an old note release resumed after suspension");
    renderer.handle(LaunchCommand::Play);
    for _ in 0..16 {
        renderer.process(&mut block);
    }
    assert!(block.iter().any(|sample| sample.abs() > 0.01), "new playback remains audible");
}

#[test]
fn note_on_beat_two_starts_half_a_second_in_at_120_bpm() {
    let project = project_with(untargeted(vec![note(1.0, 1.0, 69)]), vec![clip(0.0, 4.0)], 1);
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    assert_onsets(&out, &[SR as usize / 2]);
}

#[test]
fn a4_plays_at_440_hz() {
    let project = project_with(untargeted(vec![note(0.0, 2.0, 69)]), vec![clip(0.0, 4.0)], 1);
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    // Count upward zero crossings over one second of the left channel.
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).take(SR as usize).collect();
    let crossings = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((439..=441).contains(&crossings), "{crossings} crossings");
}

#[test]
fn block_size_does_not_change_the_output() {
    let project = project_with(
        untargeted(vec![note(0.0, 0.5, 60), note(0.25, 1.0, 64), note(1.5, 0.3, 67)]),
        vec![clip(0.0, 4.0)],
        1,
    );
    let reference = render_offline(&project, SR, 1, suhina_device_registry::factory()).unwrap();
    for block in [7, 64, 256, 1024, 100_000] {
        assert_eq!(
            render_offline(&project, SR, block, suhina_device_registry::factory()).unwrap(),
            reference,
            "block {block}"
        );
    }
}

#[test]
fn muted_channel_is_silent() {
    let mut project = project_with(untargeted(vec![note(0.0, 1.0, 60)]), vec![clip(0.0, 4.0)], 1);
    project.channels[0].mute = true;
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
}

/// Mutes note `index` of the first content's first note lane.
fn mute_note(project: &mut Project, index: usize) {
    if let Some(lane) = project.contents.first_mut().and_then(|c| c.lanes.first_mut())
        && let LaneData::Notes(notes) = &mut lane.data
        && let Some(note) = notes.get_mut(index)
    {
        note.muted = true;
    }
}

#[test]
fn a_muted_note_is_silent_and_does_not_shorten_the_render() {
    // The long first note covers the short second one's span, so the render lasts the same
    // whether the second note plays or not.
    let notes = vec![note(0.0, 2.0, 60), note(0.5, 0.5, 64)];
    let mut project = project_with(untargeted(notes.clone()), vec![clip(0.0, 4.0)], 1);
    let all = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let ends = SR as usize + (RELEASE_SECONDS * f64::from(SR)) as usize;
    assert_eq!(all.len() / 2, ends);

    mute_note(&mut project, 1);
    let muted = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    assert_eq!(muted.len(), all.len(), "muting does not change the render length");
    assert!(rms(&muted, 0, muted.len() / 2) < rms(&all, 0, all.len() / 2));
    // The muted note is not there at all: the render is the other note's alone.
    let alone = project_with(untargeted(vec![notes[0].clone()]), vec![clip(0.0, 4.0)], 1);
    assert_eq!(muted, render_offline(&alone, SR, 256, suhina_device_registry::factory()).unwrap());

    // Every note muted: silence, and no length at all.
    mute_note(&mut project, 0);
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
}

#[test]
fn muting_one_of_two_notes_halves_the_sounding_notes() {
    // Two notes sounding together: muting one leaves a single voice, so its RMS is about
    // 1/sqrt(2) of the pair's, and the render is what the other note alone would give.
    let notes = vec![note(0.0, 1.0, 60), note(0.0, 1.0, 64)];
    let mut project = project_with(untargeted(notes.clone()), vec![clip(0.0, 4.0)], 1);
    let all = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let all_rms = rms(&all, 0, all.len() / 2);

    mute_note(&mut project, 0);
    let muted = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let muted_rms = rms(&muted, 0, muted.len() / 2);
    assert!(muted_rms < all_rms * 0.9 && muted_rms > all_rms * 0.5, "one of two voices: {muted_rms} against {all_rms}");

    let alone = project_with(untargeted(vec![notes[1].clone()]), vec![clip(0.0, 4.0)], 1);
    assert_eq!(
        muted,
        render_offline(&alone, SR, 256, suhina_device_registry::factory()).unwrap(),
        "the muted note is not there"
    );
    assert_eq!(onsets(&all).len(), 1, "the two notes start together");
}

#[test]
fn hard_left_pan_leaves_right_silent() {
    let mut project = project_with(untargeted(vec![note(0.0, 1.0, 60)]), vec![clip(0.0, 4.0)], 1);
    project.channels[0].pan = -1.0;
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    assert!(out.as_chunks::<2>().0.iter().all(|f| f[1].abs() < 1e-6));
    assert!(out.as_chunks::<2>().0.iter().any(|f| f[0].abs() > 0.1));
}

#[test]
fn clip_cuts_notes_at_its_end_and_skips_notes_after_it() {
    let project = project_with(untargeted(vec![note(0.0, 4.0, 60), note(2.0, 1.0, 64)]), vec![clip(0.0, 1.0)], 1);
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    // One beat at 120 bpm plus the release tail.
    let expected = SR as usize / 2 + (RELEASE_SECONDS * f64::from(SR)) as usize;
    assert_eq!(out.len() / 2, expected);
    assert_eq!(onsets(&out).len(), 1);
}

#[test]
fn loop_range_repeats_until_the_clip_ends() {
    let mut looped = clip(0.0, 4.0);
    looped.loop_range = Some(LoopRange { start: 0.0, end: 1.0 });
    let project = project_with(untargeted(vec![note(0.0, 0.25, 60)]), vec![looped], 1);
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let beat = SR as usize / 2;
    assert_onsets(&out, &[0, beat, 2 * beat, 3 * beat]);
}

/// A shared pattern drives two tracks and is placed twice on a free lane.
#[test]
fn shared_pattern_plays_every_placement_on_its_target_tracks() {
    let lanes = vec![
        ContentLane { target: Some(TrackId(1)), data: LaneData::Notes(vec![note(0.0, 0.25, 36)].into()) },
        ContentLane { target: Some(TrackId(2)), data: LaneData::Notes(vec![note(0.5, 0.25, 38)].into()) },
    ];
    let mut project = project_with(lanes, vec![clip(0.0, 1.0), clip(2.0, 1.0)], 2);
    project.arrangement.lanes[0].track = None;
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let beat = SR as usize / 2;
    assert_onsets(&out, &[0, beat / 2, 2 * beat, 2 * beat + beat / 2]);

    // Muting track 2 removes only its notes.
    project.channels[1].mute = true;
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    assert_onsets(&out, &[0, 2 * beat]);
}

#[test]
fn solo_leaves_only_soloed_tracks_their_groups_and_returns() {
    let lanes = vec![
        ContentLane { target: Some(TrackId(1)), data: LaneData::Notes(vec![note(0.0, 0.25, 36)].into()) },
        ContentLane { target: Some(TrackId(2)), data: LaneData::Notes(vec![note(0.5, 0.25, 38)].into()) },
    ];
    let mut project = project_with(lanes, vec![clip(0.0, 1.0)], 2);
    project.arrangement.lanes[0].track = None;
    let beat = SR as usize / 2;

    project.channels[1].solo = true;
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[beat / 2]);

    // A return track stays audible.
    project.channels[0].role = ChannelRole::Effect;
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[0, beat / 2]);
    project.channels[0].role = ChannelRole::Regular;

    // Soloing a group plays what is routed into it.
    project.channels[1].solo = false;
    project.channels.push(Channel { id: ChannelId(5), solo: true, ..project.channels[1].clone() });
    project.channels[0].output = Some(ChannelId(5));
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[0]);

    // A track muted is silent though the group it plays into is soloed.
    project.channels[0].mute = true;
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
    // Soloed itself, a muted track is heard: a solo outranks the track's own mute.
    project.channels[0].solo = true;
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[0]);
}

#[test]
fn a_muted_track_soloed_is_heard_but_its_muted_clips_are_not() {
    let mut project = project_with(untargeted(vec![note(0.0, 0.25, 36)]), vec![clip(0.0, 1.0), clip(1.0, 1.0)], 2);
    let beat = SR as usize / 2;
    project.channels[0].mute = true;
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
    project.channels[0].solo = true;
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[0, beat]);
    // A clip turned off stays silent.
    project.arrangement.lanes[0].clips[1].enabled = false;
    assert_onsets(&render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap(), &[0]);
}

#[test]
fn group_and_master_volume_and_mute_apply_to_the_tracks_routed_through_them() {
    let mut project = project_with(untargeted(vec![note(0.0, 1.0, 69)]), vec![clip(0.0, 4.0)], 2);
    let peak = |p: &Project| {
        render_offline(p, SR, 256, suhina_device_registry::factory())
            .unwrap()
            .iter()
            .fold(0.0f32, |m, s| m.max(s.abs()))
    };
    let alone = peak(&project);

    // Track 1 plays into channel 2 (a group) at half volume.
    project.channels[0].output = Some(ChannelId(2));
    project.channels[1].volume = 0.5;
    assert!((peak(&project) - alone * 0.5).abs() < 1e-3);

    project.channels[1].mute = true;
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
    project.channels[1].mute = false;

    // A master channel scales everything that does not route to it explicitly.
    project.channels.push(Channel {
        id: ChannelId(9),
        role: ChannelRole::Master,
        volume: 0.5,
        ..project.channels[1].clone()
    });
    assert!((peak(&project) - alone * 0.25).abs() < 1e-3);

    // A routing cycle is silence, not a hang.
    project.channels[1].output = Some(ChannelId(1));
    assert_eq!(render_offline(&project, SR, 256, suhina_device_registry::factory()), Ok(Vec::new()));
}

/// A warped audio clip of a sine at `hz` (44.1 kHz file) whose warp markers put `seconds` of
/// audio on `beats` beats, played by a 48 kHz renderer at `bpm`.
fn stretched_project(hz: f64, seconds: f64, beats: f64, bpm: f64, mode: StretchMode) -> (Project, AudioPool) {
    let file_rate = 44_100u32;
    let frames = (seconds * f64::from(file_rate)) as usize;
    let samples = (0..frames)
        .map(|i| (std::f64::consts::TAU * hz * i as f64 / f64::from(file_rate)).sin() as f32 * 0.5)
        .collect();
    let data = AudioData { sample_rate: file_rate, channels: 1, samples };
    let region = AudioRegion {
        file: "sine.wav".into(),
        absolute_file: None,
        sample_rate: Some(file_rate),
        channels: Some(1),
        duration_seconds: Some(seconds),
        stream: None,
    };
    let region_audio = ClipAudio {
        warped: true,
        stretch: mode,
        warp_markers: vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: beats, audio_time: seconds }],
        ..ClipAudio::default()
    };
    let mut project = project_with(
        vec![ContentLane { target: None, data: LaneData::Audio(region) }],
        vec![Clip { audio: region_audio, ..clip(0.0, beats) }],
        1,
    );
    project.transport.tempo_bpm = bpm;
    let mut pool = AudioPool::new();
    pool.files.insert("sine.wav".into(), std::sync::Arc::new(data));
    (project, pool)
}

/// Upward zero crossings per second over the middle half of the left channel.
fn frequency(out: &[f32]) -> f64 {
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let middle = &left[left.len() / 4..left.len() * 3 / 4];
    let ups = middle.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    ups as f64 / (middle.len() as f64 / f64::from(SR))
}

#[test]
fn warped_audio_is_stretched_in_time_not_pitch() {
    // 4 s of audio on 8 beats at 100 bpm lasts 4.8 s: 0.83× speed, pitch must stay 440 Hz.
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 100.0, StretchMode::Smooth);
    let out = render_offline_from(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        512,
        None,
    )
    .unwrap();
    assert!((out.len() as f64 / 2.0 / f64::from(SR) - 4.8).abs() < 0.01);
    let hz = frequency(&out);
    assert!((hz - 440.0).abs() < 440.0 * 0.01, "{hz} Hz");

    // Re-pitch for comparison: the same clip plays 0.83× lower.
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 100.0, StretchMode::Repitch);
    let hz = frequency(
        &render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    assert!((hz - 440.0 * 100.0 / 120.0).abs() < 440.0 * 0.01, "{hz} Hz");
}

#[test]
fn rhythmic_mode_keeps_pitch_within_its_range() {
    // 2 s on 4 beats at 126 bpm: 1.05× speed.
    let (project, pool) = stretched_project(330.0, 2.0, 4.0, 126.0, StretchMode::Rhythmic);
    let hz = frequency(
        &render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            512,
            None,
        )
        .unwrap(),
    );
    assert!((hz - 330.0).abs() < 330.0 * 0.02, "{hz} Hz");
}

#[test]
fn stretched_audio_does_not_depend_on_the_block_size() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    let reference = render_offline_from(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        1024,
        None,
    )
    .unwrap();
    for block in [64, 333, 4096] {
        let out = render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            block,
            None,
        )
        .unwrap();
        assert_eq!(out.len(), reference.len());
        let worst = out.iter().zip(&reference).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "block {block}: differs by {worst}");
    }
}

/// A NaN velocity is silence for its note, not NaN in the whole mix (#161).
#[test]
fn a_nan_velocity_note_leaves_the_mix_finite() {
    let mut bad = note(0.0, 1.0, 60);
    bad.velocity = f32::NAN;
    let project = project_with(untargeted(vec![bad, note(1.0, 1.0, 69)]), vec![clip(0.0, 4.0)], 1);
    let out = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    assert!(out.iter().all(|s| s.is_finite()));
    assert_onsets(&out, &[SR as usize / 2]);
}

#[test]
fn hostile_input_returns_errors_or_silence_instead_of_panicking() {
    assert_eq!(
        render_offline(&Project::default(), 0, 256, suhina_device_registry::factory()).err(),
        Some(RenderError::InvalidSampleRate(0))
    );
    let mut project = Project::default();
    project.transport.tempo_bpm = f64::NAN;
    assert!(matches!(
        render_offline(&project, SR, 256, suhina_device_registry::factory()),
        Err(RenderError::InvalidTempo(_))
    ));

    let weird = vec![note(f64::NAN, 1.0, 60), note(0.0, f64::INFINITY, 127), note(-5.0, 1.0, 0)];
    let mut project = project_with(untargeted(weird), vec![clip(0.0, 1.0)], 1);
    project.channels[0].volume = f64::NAN;
    assert!(render_offline(&project, SR, 256, suhina_device_registry::factory()).is_ok());

    let project = project_with(untargeted(vec![note(0.0, 1.0, 60)]), vec![clip(0.0, 1e12)], 1);
    let mut looped = clip(0.0, 1e12);
    looped.loop_range = Some(LoopRange { start: 0.0, end: 1e-9 });
    let looping = project_with(untargeted(vec![note(0.0, 1.0, 60)]), vec![looped], 1);
    assert!(render_offline(&project, SR, 256, suhina_device_registry::factory()).is_ok());
    assert!(render_offline(&looping, SR, 256, suhina_device_registry::factory()).is_ok());
}

/// Renders `blocks` blocks of `frames` from `renderer`, calling `between` before each.
fn blocks(renderer: &mut Renderer, blocks: usize, frames: usize, mut between: impl FnMut(usize)) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; frames * 2];
    for i in 0..blocks {
        between(i);
        renderer.process(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

/// Renders fixed blocks through the real background worker, waiting for its acknowledgement
/// before each block instead of guessing how long it needs to fill the rings.
fn blocks_with_worker(renderer: &mut Renderer, controller: &Controller, count: usize, frames: usize) -> Vec<f32> {
    blocks(renderer, count, frames, |_| controller.sync_stretch_worker())
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
}

#[test]
fn a_stretch_worker_renders_the_same_audio_as_offline() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    let mut offline = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut offline, 200, 441, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut worker = renderer.take_stretch_worker().unwrap();
    assert!(renderer.take_stretch_worker().is_none());
    let out = blocks(&mut renderer, 200, 441, |_| worker.fill());
    assert!(reference.iter().any(|s| s.abs() > 0.1));
    assert_eq!(max_diff(&reference, &out), 0.0);
    assert_eq!(renderer.stretch_underruns(), 0);
}

#[test]
fn a_late_stretch_worker_costs_silence_but_not_timing() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    let mut offline = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut offline, 200, 441, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut worker = renderer.take_stretch_worker().unwrap();
    // The worker stalls for 1 s (blocks 0-99), longer than it renders ahead.
    let out = blocks(&mut renderer, 200, 441, |i| {
        if i >= 100 {
            worker.fill();
        }
    });
    assert!(renderer.stretch_underruns() > 0);
    let stalled = &out[2 * 441 * 70..2 * 441 * 100];
    assert!(stalled.iter().all(|s| *s == 0.0), "a stalled worker plays silence");
    // Once it catches up the clip plays where it should, not where it left off: the voice
    // jumped ahead of the playhead rather than rendering the second it missed, so it sounds
    // again within a few blocks, as loud as the clip is there. Its stretcher started again
    // at the jump, so the samples are not the reference's to the bit.
    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let block = |samples: &[f32], i: usize| samples[2 * 441 * i..2 * 441 * (i + 1)].to_vec();
    for i in 115..200 {
        let (heard, wanted) = (rms(&block(&out, i)), rms(&block(&reference, i)));
        assert!((heard - wanted).abs() <= wanted * 0.1 + 1e-3, "block {i}: {heard} against {wanted}");
    }
}

#[test]
fn a_stretch_worker_rewinds_with_the_transport() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut worker = renderer.take_stretch_worker().unwrap();
    let first = blocks(&mut renderer, 50, 441, |_| worker.fill());
    renderer.handle(LaunchCommand::Stop);
    // The rewind handshake: the worker pauses, the audio side empties the rings, the worker
    // rewinds and fills them again, all while the transport is stopped.
    blocks(&mut renderer, 3, 441, |_| worker.fill());
    renderer.handle(LaunchCommand::Play);
    let again = blocks(&mut renderer, 50, 441, |_| worker.fill());
    assert_eq!(max_diff(&first, &again), 0.0);
    assert_eq!(renderer.stretch_underruns(), 0);
}

/// A jump of the playhead while playing is silent until the worker has moved its voices, but
/// that silence is intended, not an underrun (#169). Two block sizes, since the engine's
/// block follows the device's buffer.
#[test]
fn a_transport_jump_is_not_counted_as_underruns() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    for frames in [128, 441] {
        let mut renderer = Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut worker = renderer.take_stretch_worker().unwrap();
        blocks(&mut renderer, 20, frames, |_| worker.fill());
        renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
        let after = blocks(&mut renderer, 40, frames, |_| worker.fill());
        assert!(after.iter().any(|s| s.abs() > 0.1), "the clip plays on from the new place");
        assert_eq!(renderer.stretch_underruns(), 0, "blocks of {frames}");
    }
}

#[test]
fn a_stretch_worker_thread_renders_the_same_audio_as_offline() {
    let (project, pool) = stretched_project(440.0, 2.0, 4.0, 110.0, StretchMode::Smooth);
    let mut offline = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut offline, 100, 441, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    controller.run_stretch_worker(&mut renderer).unwrap();
    let out = blocks_with_worker(&mut renderer, &controller, 100, 441);
    assert_eq!(controller.stretch_underruns(), 0);
    assert_eq!(max_diff(&reference, &out), 0.0);
}

/// RMS of the left channel over frames `from..to`.
fn rms(out: &[f32], from: usize, to: usize) -> f64 {
    let left: Vec<f64> = out[from * 2..to * 2].iter().step_by(2).map(|s| f64::from(*s)).collect();
    (left.iter().map(|s| s * s).sum::<f64>() / left.len() as f64).sqrt()
}

/// Frame where an update sent after `blocks` blocks of 480 frames takes over, for a project
/// with stretched clips; one without takes over at the next block, `blocks * 480`.
fn swap_frame(blocks: usize) -> usize {
    blocks * 480 + (0.08 * f64::from(SR)) as usize
}

/// Frames a volume or pan that an edit changes while playing takes to be where it goes: 40 ms, over
/// six times the time constant of a fader's smoothing.
const LEVEL_GLIDE: usize = 1_920;

#[test]
fn an_edit_is_heard_from_the_frame_it_takes_over() {
    // Read directly (re-pitch), and stretched.
    for mode in [StretchMode::Repitch, StretchMode::Smooth] {
        let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, mode);
        let mut edited = project.clone();
        edited.channels[0].volume = 0.5;
        let mut renderer = Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let mut out = blocks(&mut renderer, 50, 480, |_| {});
        controller.update(&edited).unwrap();
        out.extend(blocks(&mut renderer, 100, 480, |_| {}));
        // Read directly, there are no stretch voices to prepare: the edit takes the next block.
        let at = if mode == StretchMode::Repitch { 50 * 480 } else { swap_frame(50) };
        // It moves there as a fader does, from that frame on.
        let there = at + LEVEL_GLIDE;
        let ratio = rms(&out, there, there + 9_600) / rms(&out, at - 9_600, at);
        assert!((ratio - 0.5).abs() < 0.01, "{mode:?}: level changed by {ratio}");
        let mut original = Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let original = blocks(&mut original, 150, 480, |_| {});
        assert_eq!(max_diff(&out[..at * 2], &original[..at * 2]), 0.0, "{mode:?}: before the swap");
        if mode == StretchMode::Repitch {
            // Read directly, the edited project's own render is the oracle, sample for sample.
            let mut reference = Renderer::build(
                &edited,
                RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
                SR,
                RenderOptions::PLAYING,
            )
            .unwrap();
            let reference = blocks(&mut reference, 150, 480, |_| {});
            // Sample for sample once the level has settled where the edit put it.
            let settled = (at + 3 * LEVEL_GLIDE) * 2;
            assert_eq!(max_diff(&out[settled..], &reference[settled..]), 0.0);
        }
    }
}

#[test]
fn the_playhead_keeps_its_beat_when_the_tempo_changes() {
    // A short note on every beat, at 120 bpm (24 000 frames per beat).
    let notes = (0..8).map(|b| note(f64::from(b), 0.05, 69)).collect();
    let project = project_with(untargeted(notes), vec![clip(0.0, 8.0)], 1);
    let mut slower = project.clone();
    slower.transport.tempo_bpm = 60.0;
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 90, 480, |_| {});
    controller.update(&slower).unwrap();
    out.extend(blocks(&mut renderer, 285, 480, |_| {}));
    // With no stretched clips the swap takes the next block: frame 43 200, beat 1.8; beat 2
    // then comes 0.2 beats of 60 bpm later.
    let at = 90 * 480;
    assert_eq!(at, 43_200);
    let expected = [1, 24_001, at + 9_601, at + 9_601 + 48_000, at + 9_601 + 96_000];
    assert_eq!(onsets(&out)[..5], expected);
}

#[test]
fn a_launched_clip_plays_on_through_an_edit() {
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    // The clip goes to the launcher instead of the arrangement; a second, silent track gets
    // the edit.
    let looped =
        Clip { loop_range: Some(LoopRange { start: 0.0, end: 8.0 }), ..project.arrangement.lanes[0].clips[0].clone() };
    project.arrangement.lanes[0].clips.clear();
    project.launcher.columns =
        vec![LauncherColumn { track: TrackId(1), slots: vec![Slot { clip: Some(looped), has_stop: true }] }];
    project.launcher.scenes = vec![Scene::default()];
    let mut edited = project.clone();
    edited.transport.time_signature = project.transport.time_signature;
    edited.tracks[0].name = "renamed".into();
    let render = |update: bool| {
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        let mut controller = renderer.controller();
        renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
        let mut out = blocks(&mut renderer, 50, 480, |_| {});
        if update {
            controller.update(&edited).unwrap();
        }
        out.extend(blocks(&mut renderer, 100, 480, |_| {}));
        out
    };
    let (plain, edited_out) = (render(false), render(true));
    assert!(rms(&plain, 30_000, 40_000) > 0.1);
    // The playing clip keeps its stretch voice: not a sample differs.
    assert_eq!(max_diff(&plain, &edited_out), 0.0);
}

#[test]
fn an_edit_while_stopped_is_heard_from_the_next_start() {
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    let mut edited = project.clone();
    edited.channels[0].volume = 0.25;
    let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.update(&edited).unwrap();
    blocks(&mut renderer, 2, 480, |_| {});
    renderer.handle(LaunchCommand::Play);
    let out = blocks(&mut renderer, 50, 480, |_| {});
    let mut reference = Renderer::build(
        &edited,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut reference, 50, 480, |_| {});
    assert_eq!(max_diff(&out, &reference), 0.0);
}

#[test]
fn stretched_clips_carry_on_through_a_tempo_edit() {
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    let mut slower = project.clone();
    slower.transport.tempo_bpm = 95.0;
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    controller.run_stretch_worker(&mut renderer).unwrap();
    let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
    controller.update(&slower).unwrap();
    out.extend(blocks_with_worker(&mut renderer, &controller, 100, 480));
    // The new graph's stretch voices were ready where the playhead went: no gap.
    assert_eq!(renderer.stretch_underruns(), 0);
    let at = swap_frame(50);
    assert!(rms(&out, at, at + 4_800) > 0.9 * rms(&out, at - 4_800, at));
}

#[test]
fn a_stretched_clip_keeps_its_voice_through_an_edit_that_leaves_it_alone() {
    // An edit elsewhere (a solo, a fader) sends a new graph: the clip's voice carries over to
    // it, stretcher and ring, so what plays is the same to the sample (#743).
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    let mut offline = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut offline, 150, 480, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    controller.run_stretch_worker(&mut renderer).unwrap();
    let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
    controller.update(&project).unwrap();
    out.extend(blocks_with_worker(&mut renderer, &controller, 100, 480));
    assert_eq!(renderer.stretch_underruns(), 0);
    assert_eq!(controller.stretch_moves(), 0);
    assert_eq!(max_diff(&reference, &out), 0.0, "the voice went on as it was");
}

#[test]
fn an_edit_refused_by_a_full_queue_leaves_the_playing_voices_alone() {
    // Edits faster than the audio thread takes them (a fader drag) fill the swap queue; the
    // one refused must not hand the playing clip's voice to a graph that is then dropped.
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    let mut offline = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut offline, 150, 480, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    controller.run_stretch_worker(&mut renderer).unwrap();
    let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
    let mut refused = false;
    for _ in 0..64 {
        // Each worker is accepted before the next edit: only the swap queue fills up.
        controller.sync_stretch_worker();
        match controller.update(&project) {
            Ok(()) => {}
            Err(ControlError::Full("edits")) => {
                refused = true;
                // Finish anything the refused edit might incorrectly have handed over.
                controller.sync_stretch_worker();
                break;
            }
            other => panic!("expected a queued edit or a full swap queue, got {other:?}"),
        }
    }
    assert!(refused, "the queue filled up");
    out.extend(blocks_with_worker(&mut renderer, &controller, 100, 480));
    assert_eq!(renderer.stretch_underruns(), 0);
    assert_eq!(max_diff(&reference, &out), 0.0, "the voice went on as it was");
}

#[test]
fn an_unwarped_clip_carries_on_through_a_tempo_edit() {
    // Unwarped audio plays at its own speed: a tempo edit must not move it in its file.
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warped = false;
    }
    let mut slower = project.clone();
    slower.transport.tempo_bpm = 90.0;
    let mut original = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let original = blocks(&mut original, 150, 480, |_| {});
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    controller.update(&slower).unwrap();
    out.extend(blocks(&mut renderer, 100, 480, |_| {}));
    assert!(rms(&out, 40_000, 70_000) > 0.1);
    // The same file positions as without the edit (to rounding).
    assert!(max_diff(&out, &original) < 1e-6);
    // A new start plays the clip from its start in the file again, as drawn at the new tempo:
    // the carry-over held the file position only while it went on playing. Kept, the clip
    // started at minus the beats the edit moved, silent until it caught up.
    renderer.handle(LaunchCommand::Stop);
    renderer.handle(LaunchCommand::Play);
    let restarted = blocks(&mut renderer, 150, 480, |_| {});
    let mut fresh = Renderer::build(
        &slower,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let fresh = blocks(&mut fresh, 150, 480, |_| {});
    assert!(rms(&restarted, 0, 20_000) > 0.1, "sound from the start");
    // After the start's short ramp (the stop before it sounded the clip), sample for sample.
    let after_ramp = 480 * 2;
    assert!(max_diff(&restarted[after_ramp..], &fresh[after_ramp..]) < 1e-6, "as the project at the new tempo plays");
}

/// A point dragged fast while the clip plays, as the window sends it: a new envelope every 30 ms
/// (`SEND_GAP` in the envelope's view), its point swinging between 0 and -40 dB right where the
/// clip plays. The sound never steps from one frame to the next more than the clip itself does,
/// read directly or stretched; a stretched clip's voice that starts afresh at each edit fades in
/// over the old one, and the fade ends before the next edit.
#[test]
fn an_envelope_dragged_fast_while_its_clip_plays_never_clicks() {
    // 30 ms of frames: the window's least time between two sends of a drag.
    let gap = SR as usize * 3 / 100;
    let edits = 60;
    for warped in [false, true] {
        let tempo = if warped { 100.0 } else { 120.0 };
        let (mut project, pool) = stretched_project(220.0, 4.0, 8.0, tempo, StretchMode::Smooth);
        for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
            clip.audio.warped = warped;
        }
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        let mut controller = renderer.controller();
        let mut worker = renderer.take_stretch_worker();
        let mut fill = |_| {
            if let Some(w) = worker.as_mut() {
                w.fill();
            }
        };
        renderer.handle(LaunchCommand::Play);
        let plain = blocks(&mut renderer, edits, gap, &mut fill);
        let clean = largest_step(&plain, 1_000, edits * gap - 1_000);
        let mut out = Vec::new();
        for k in 0..edits {
            let beat = ((edits + k) * gap) as f64 / f64::from(SR) * tempo / 60.0;
            let db = -((k as f64 * 7.0) % 40.0);
            let mut edited = project.clone();
            for clip in edited.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
                clip.audio.gain_envelope = vec![GainPoint::new(beat, 0.0), GainPoint::new(beat + 0.125, db)];
            }
            let _ = controller.update(&edited);
            out.extend(blocks(&mut renderer, 1, gap, &mut fill));
        }
        let worst = largest_step(&out, 1_000, edits * gap - 1_000);
        assert!(worst <= clean * 1.5 + 1e-3, "warped {warped}: a step of {worst}, the clip's own largest {clean}");
    }
}

/// An unwarped clip of rich sound (noise, as a voice's consonants are) swapped into a new graph
/// every 30 ms, as a drag of its envelope does, plays every sample where it would without the
/// swaps: a read position that slipped a few samples at a swap was no click on a sine and a
/// click on a voice.
#[test]
fn an_unwarped_clip_swapped_often_reads_on_without_a_slip() {
    let gap = SR as usize * 3 / 100;
    let (mut project, mut pool) = stretched_project(220.0, 4.0, 8.0, 120.0, StretchMode::Smooth);
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..176_400)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect();
    pool.files
        .insert("sine.wav".into(), std::sync::Arc::new(AudioData { sample_rate: 44_100, channels: 1, samples: noise }));
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warped = false;
    }
    let build = || Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
    let mut plain = build();
    plain.handle(LaunchCommand::Play);
    let plain = blocks(&mut plain, 60, gap, |_| {});
    let mut renderer = build();
    let mut controller = renderer.controller();
    renderer.handle(LaunchCommand::Play);
    let mut out = Vec::new();
    for _ in 0..60 {
        let _ = controller.update(&project);
        out.extend(blocks(&mut renderer, 1, gap, |_| {}));
    }
    assert!(max_diff(&out, &plain) < 1e-6, "differs by {}", max_diff(&out, &plain));
}

/// A clip's envelope sent as a message (`Controller::set_clip_envelope`) takes effect on the
/// playing graph, gliding, with no new graph: the level falls by 12 dB without a step.
#[test]
fn an_envelope_sent_as_a_message_glides_on_the_playing_graph() {
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 120.0, StretchMode::Smooth);
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warped = false;
    }
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    clip.audio.gain_envelope = vec![GainPoint::new(0.0, -12.0)];
    controller.set_clip_envelope(0, 0, &clip).unwrap();
    out.extend(blocks(&mut renderer, 20, 480, |_| {}));
    let peaks: Vec<f32> = out[22_000 * 2..32_000 * 2]
        .chunks(220)
        .map(|w| w.iter().step_by(2).fold(0.0f32, |m, s| m.max(s.abs())))
        .collect();
    let (first, last) = (peaks[0], peaks[peaks.len() - 1]);
    assert!(last < first * 0.3, "down by 12 dB: {first} -> {last}");
    let steepest = peaks.windows(2).map(|w| w[1] / w[0]).fold(1.0f32, f32::min);
    assert!(steepest > 0.8, "no step: {steepest}");
    // The replaced envelopes go back to the controller, which frees them.
    controller.collect();
}

/// A graph built before an envelope message and swapped in after it keeps the message's
/// envelope: a stretched clip's graph takes over 0.08 s ahead, the message arrives in between,
/// and the clip stays 12 dB down after the swap instead of going back up.
#[test]
fn a_graph_built_before_an_envelope_message_keeps_the_message() {
    let (project, pool) = stretched_project(220.0, 4.0, 8.0, 100.0, StretchMode::Smooth);
    let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut worker = renderer.take_stretch_worker().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut fill = |_| worker.fill();
    let before = blocks(&mut renderer, 40, 480, &mut fill);
    // A graph of the project as it was (no envelope), on its way while the message passes it.
    controller.update(&project).unwrap();
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    clip.audio.gain_envelope = vec![GainPoint::new(0.0, -12.0)];
    controller.set_clip_envelope(0, 0, &clip).unwrap();
    let after = blocks(&mut renderer, 100, 480, &mut fill);
    controller.collect();
    let level = |out: &[f32], from: usize, to: usize| rms(out, from, to);
    let (was, now) = (level(&before, 9_000, 19_000), level(&after, 38_000, 48_000));
    assert!(now < was * 0.3, "still 12 dB down after the swap: {was} -> {now}");
}

/// A stretched clip under the whole loop, its envelope sent as messages every 30 ms through
/// several wraps (a drag): its voice is never handed over or moved, so not a frame is late and
/// every pass sounds.
#[test]
fn envelope_messages_through_loop_wraps_leave_a_stretched_clip_playing() {
    let beat = SR as usize / 2;
    let gap = SR as usize * 3 / 100;
    let (mut project, pool) = stretched_project(220.0, 2.0, 3.0, 120.0, StretchMode::Smooth);
    project.arrangement.lanes[0].clips[0].start = 1.0;
    project.transport.loop_range = Some(LoopRange { start: 1.0, end: 4.0 });
    project.transport.loop_enabled = true;
    let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut worker = renderer.take_stretch_worker().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut out = Vec::new();
    let passes = 4;
    let mut clip = project.arrangement.lanes[0].clips[0].clone();
    for k in 0..(passes * 3 + 1) * beat / gap {
        clip.audio.gain_envelope = vec![GainPoint::new(1.0, -((k % 7) as f64))];
        controller.set_clip_envelope(0, 0, &clip).unwrap();
        out.extend(blocks(&mut renderer, 1, gap, |_| worker.fill()));
        controller.collect();
    }
    for k in 1..passes {
        let at = (k * 3 + 1) * beat;
        assert!(rms(&out, at + beat / 2, at + beat) > 0.05, "pass {k} sounds");
    }
    assert_eq!(renderer.stretch_underruns(), 0, "the voice was never moved");
}

#[test]
fn an_envelope_edited_while_its_clip_plays_glides_to_the_new_gain() {
    // A drag of the envelope swaps in a graph per frame; each step cut in at once crackled.
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 120.0, StretchMode::Smooth);
    for clip in project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.warped = false;
    }
    let mut lower = project.clone();
    for clip in lower.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        clip.audio.gain_envelope = vec![GainPoint::new(0.0, -12.0)];
    }
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    controller.update(&lower).unwrap();
    out.extend(blocks(&mut renderer, 20, 480, |_| {}));
    // The peak of each 110-frame window (a period of 440 Hz is 109 frames) around the edit.
    let peaks: Vec<f32> = out[22_000 * 2..32_000 * 2]
        .chunks(220)
        .map(|w| w.iter().step_by(2).fold(0.0f32, |m, s| m.max(s.abs())))
        .collect();
    let (first, last) = (peaks[0], peaks[peaks.len() - 1]);
    assert!(last < first * 0.3, "down by 12 dB: {first} -> {last}");
    let steepest = peaks.windows(2).map(|w| w[1] / w[0]).fold(1.0f32, f32::min);
    assert!(steepest > 0.8, "no step from one window to the next: {steepest} in {peaks:?}");
}

/// Zero crossings per second of the left channel over frames `from..to`.
fn hz_between(out: &[f32], from: usize, to: usize) -> f64 {
    let left: Vec<f32> = out[from * 2..to * 2].iter().step_by(2).copied().collect();
    let ups = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    ups as f64 / ((to - from) as f64 / f64::from(SR))
}

#[test]
fn the_metronome_clicks_on_every_beat_and_marks_the_bar() {
    // An empty project in 3/4 at 120 bpm: 24 000 frames to a beat.
    let mut project = Project::default();
    project.transport.time_signature = TimeSignature { numerator: 3, denominator: 4 };
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::SetMetronome { on: true, gain: Some(0.5) });
    renderer.handle(LaunchCommand::Play);
    let out = blocks(&mut renderer, 200, 480, |_| {});
    assert_eq!(onsets(&out), [1, 24_001, 48_001, 72_001]);
    // The bar's first beat is higher than the others.
    let (bar, beat) = (hz_between(&out, 0, 2_000), hz_between(&out, 24_000, 26_000));
    assert!((bar - 1_600.0).abs() < 50.0 && (beat - 1_000.0).abs() < 50.0, "{bar} Hz, {beat} Hz");
    assert!(rms(&out, 0, 2_400) > 0.05);
    // Off: silence, including through a restart.
    renderer.handle(LaunchCommand::SetMetronome { on: false, gain: None });
    renderer.handle(LaunchCommand::Stop);
    renderer.handle(LaunchCommand::Play);
    assert!(blocks(&mut renderer, 200, 480, |_| {}).iter().all(|s| *s == 0.0));
}

#[test]
fn the_metronome_follows_a_tempo_edit() {
    let mut project = Project::default();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    renderer.handle(LaunchCommand::SetMetronome { on: true, gain: Some(0.5) });
    renderer.handle(LaunchCommand::Play);
    let mut out = blocks(&mut renderer, 90, 480, |_| {});
    project.transport.tempo_bpm = 60.0;
    controller.update(&project).unwrap();
    out.extend(blocks(&mut renderer, 285, 480, |_| {}));
    // As with notes: the swap at frame 43 200 is beat 1.8; beat 2 comes 0.2 s later at 60 bpm.
    // The beat clock adds up per frame, so a click may land a frame late.
    let found = onsets(&out);
    for (got, expected) in found.iter().zip([1, 24_001, 52_801, 100_801]) {
        assert!(got.abs_diff(expected) <= 1, "{found:?}");
    }
}

fn with_utility(project: &mut Project) {
    project.channels[0].devices.push(Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "Utility".into(),
        kind: DeviceKind::Builtin("utility".into()),
        enabled: true,
        state: None,
        params: Vec::new(),
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    });
}

#[test]
fn edits_sent_together_all_take_the_next_block() {
    // Audio read directly: a volume edit is heard on the playing clip at once.
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Repitch);
    let mut half = project.clone();
    half.channels[0].volume = 0.5;
    let mut quarter = project.clone();
    quarter.channels[0].volume = 0.25;
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let first = blocks(&mut renderer, 20, 480, |_| {});
    controller.update(&half).unwrap();
    controller.update(&quarter).unwrap();
    // One long block: both graphs are taken at its first frame, the second one winning.
    let next = blocks(&mut renderer, 1, 24_000, |_| {});
    let ratio = rms(&next, LEVEL_GLIDE, 24_000) / rms(&first, 4_800, 9_600);
    assert!((ratio - 0.25).abs() < 0.01, "{ratio}");
}

/// A device's own parameter, changed and undone between two callbacks: the graph of the undo comes
/// before the older message, which must not set the undone value again.
#[test]
fn a_queued_device_parameter_does_not_override_an_undo_graph() {
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    with_utility(&mut project);
    let play = || {
        Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let (mut renderer, mut untouched) = (play(), play());
    let mut controller = renderer.controller();
    controller.set_device_param(TrackId(1), 0, 0, -6.0206).unwrap();
    controller.update(&project).unwrap();
    renderer.receive_swap();
    renderer.apply_swap();
    renderer.receive_params();
    let level = |out: &[f32], reference: &[f32]| rms(out, 12_000, 24_000) / rms(reference, 12_000, 24_000);
    let undone = level(&blocks(&mut renderer, 50, 480, |_| {}), &blocks(&mut untouched, 50, 480, |_| {}));
    assert!((undone - 1.0).abs() < 0.01, "the undone gain is heard: {undone}");
    // A change after the undo is heard as ever.
    controller.set_device_param(TrackId(1), 0, 0, -6.0206).unwrap();
    let later = level(&blocks(&mut renderer, 50, 480, |_| {}), &blocks(&mut untouched, 50, 480, |_| {}));
    assert!((later - 0.5).abs() < 0.01, "{later}");
}

#[test]
fn a_device_parameter_is_heard_from_the_next_block_and_outlives_an_older_graph() {
    // Stretched audio, so a new graph waits 0.08 s before it takes over.
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    with_utility(&mut project);
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    // A graph built from the project before the change (here with no other edit), then the
    // parameter: -6 dB on the utility's gain, index 0.
    controller.update(&project).unwrap();
    controller.set_device_param(TrackId(1), 0, 0, -6.0206).unwrap();
    out.extend(blocks(&mut renderer, 100, 480, |_| {}));
    let mut untouched = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let reference = blocks(&mut untouched, 150, 480, |_| {});
    let now = 50 * 480;
    // Heard from the next block, after the utility's 20 ms ramp...
    let soon = rms(&out, now + 1_200, now + 6_000) / rms(&reference, now + 1_200, now + 6_000);
    assert!((soon - 0.5).abs() < 0.01, "{soon}");
    // ... and still after the older graph took over at 0.08 s.
    let at = swap_frame(50);
    let later = rms(&out, at + 2_400, at + 12_000) / rms(&reference, at + 2_400, at + 12_000);
    assert!((later - 0.5).abs() < 0.01, "{later}");
}

/// A Utility on the main channel hears its gain turned while playing, as a track's does (#687).
#[test]
fn a_device_parameter_on_the_main_channel_is_heard_from_the_next_block() {
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    let mut main = Channel { id: ChannelId(9), role: ChannelRole::Master, ..project.channels[0].clone() };
    main.devices.clear();
    main.output = None;
    project.channels.push(main);
    if let Some(main) = project.channels.last_mut() {
        main.devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: "Utility".into(),
            kind: DeviceKind::Builtin("utility".into()),
            enabled: true,
            state: None,
            params: Vec::new(),
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            extensions: Extensions::default(),
        });
    }
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    controller.set_device_param(TrackId::MAIN, 0, 0, -6.0206).unwrap();
    out.extend(blocks(&mut renderer, 50, 480, |_| {}));
    let now = 50 * 480;
    let ratio = rms(&out, now + 1_200, now + 6_000) / rms(&out, now - 6_000, now - 1_200);
    assert!((ratio - 0.5).abs() < 0.02, "{ratio}");
}

#[test]
fn a_mix_edit_reaches_a_sounding_note_at_the_next_block() {
    let project = project_with(untargeted(vec![note(0.0, 8.0, 69)]), vec![clip(0.0, 8.0)], 1);
    for (edit, expected) in [
        ((0.5, 0.0, false), (0.5, 0.5)),
        ((1.0, 1.0, false), (0.0, std::f64::consts::SQRT_2)),
        ((1.0, 0.0, true), (0.0, 0.0)),
    ] {
        let mut edited = project.clone();
        (edited.channels[0].volume, edited.channels[0].pan, edited.channels[0].mute) = edit;
        let mut renderer = Renderer::build(
            &project,
            RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        let before = blocks(&mut renderer, 20, 480, |_| {});
        controller.update(&edited).unwrap();
        let after = blocks(&mut renderer, 10, 480, |_| {});
        let side = |out: &[f32], right: usize| {
            let s: Vec<f64> = out.iter().skip(right).step_by(2).map(|s| f64::from(*s)).collect();
            (s.iter().map(|x| x * x).sum::<f64>() / s.len() as f64).sqrt()
        };
        for (right, want) in [(0, expected.0), (1, expected.1)] {
            // Once it has glided there from the next block on.
            let ratio = side(&after[LEVEL_GLIDE * 2..], right) / side(&before[4_800 * 2..], right);
            assert!((ratio - want).abs() < 0.01, "{edit:?} side {right}: {ratio}");
        }
    }
}

/// Renders `frames` frames from `renderer` in 333-frame blocks.
fn frames(renderer: &mut Renderer, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(333 * 2) {
        renderer.process(block);
    }
    out
}

/// Notes before beat 2 end well before it; notes from beat 2 on.
fn notes_around_beat_two() -> Project {
    let notes = vec![note(0.0, 0.25, 60), note(1.0, 0.25, 62), note(2.0, 0.5, 64), note(3.25, 0.5, 67)];
    project_with(untargeted(notes), vec![clip(0.0, 4.0)], 1)
}

/// A note sounding at the loop end is released there, and the notes of the loop region
/// start again from the loop start (`docs/spec/arrangement-editing.md` › Loop region).
#[test]
fn a_note_over_the_loop_end_is_released_and_the_loop_plays_its_notes_again() {
    let beat = SR as usize / 2;
    let notes = vec![note(0.0, 0.25, 60), note(1.0, 1.5, 62)];
    let mut project = project_with(untargeted(notes), vec![clip(0.0, 4.0)], 1);
    project.transport.loop_range = Some(LoopRange { start: 1.0, end: 2.0 });
    project.transport.loop_enabled = true;
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    let out = frames(&mut renderer, 4 * beat);
    // Once the cut note's release has faded, each pass is the first pass again.
    let release = (RELEASE_SECONDS * f64::from(SR)) as usize + 1;
    let first = &out[(beat + release) * 2..2 * beat * 2];
    for pass in 1..3 {
        let at = (beat + pass * beat + release) * 2;
        assert!(max_diff(&out[at..at + first.len()], first) < 1e-6, "pass {pass}");
    }
    assert!(first.iter().any(|s| s.abs() > 0.1));
}

#[test]
fn playing_from_a_beat_renders_the_tail_of_the_whole_render() {
    let beat = SR as usize / 2;
    let project = notes_around_beat_two();
    let whole = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    // Running from the start, jumped to beat 2 before the first block.
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::SetPosition { beat: 2.0 });
    let tail = frames(&mut renderer, whole.len() / 2 - 2 * beat);
    assert!(tail.iter().any(|s| s.abs() > 0.1));
    assert_eq!(max_diff(&tail, &whole[2 * beat * 2..]), 0.0);
    // Stopped, the marker set, then started: the same.
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::SetPosition { beat: 2.0 });
    renderer.handle(LaunchCommand::Play);
    let started = frames(&mut renderer, whole.len() / 2 - 2 * beat);
    assert_eq!(max_diff(&started, &whole[2 * beat * 2..]), 0.0);
}

#[test]
fn audio_clips_play_from_their_middle_when_the_transport_starts_inside_them() {
    let beat = SR as usize / 2;
    for mode in [StretchMode::Repitch, StretchMode::Smooth] {
        // 4 s on 8 beats at 120 bpm: the clip runs from beat 0 to 8.
        let (project, pool) = stretched_project(440.0, 4.0, 8.0, 120.0, mode);
        let whole = render_offline_from(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            333,
            None,
        )
        .unwrap();
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        renderer.handle(LaunchCommand::SetPosition { beat: 3.0 });
        renderer.handle(LaunchCommand::Play);
        let tail = frames(&mut renderer, whole.len() / 2 - 3 * beat);
        let reference = &whole[3 * beat * 2..];
        assert!(tail.iter().any(|s| s.abs() > 0.1), "{mode:?}");
        let worst = max_diff(&tail, reference);
        // A stretcher started mid-clip has no history yet: close, not identical.
        let allowed = if mode == StretchMode::Repitch { 0.0 } else { 0.05 };
        assert!(worst <= allowed, "{mode:?}: differs by {worst}");
        assert_eq!(renderer.stretch_underruns(), 0, "{mode:?}");
    }
}

#[test]
fn a_jump_while_playing_plays_on_from_the_new_beat() {
    let beat = SR as usize / 2;
    let project = notes_around_beat_two();
    let whole = render_offline(&project, SR, 256, suhina_device_registry::factory()).unwrap();
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    // Half a beat in (nothing sounding), jump to beat 2.
    let before = frames(&mut renderer, beat / 2);
    assert_eq!(max_diff(&before, &whole[..beat]), 0.0);
    renderer.handle(LaunchCommand::SetPosition { beat: 2.0 });
    let after = frames(&mut renderer, whole.len() / 2 - 2 * beat);
    assert_eq!(max_diff(&after, &whole[2 * beat * 2..]), 0.0);
    let monitor = renderer.monitor();
    assert!(monitor.running());
    assert_eq!(monitor.start_beat(), 2.0);
}

/// A jump into a note while playing plays it, whether the marker moves with it
/// (`SetPosition`, a click on the ruler) or not (`Locate`).
#[test]
fn a_jump_into_a_sounding_note_plays_it_either_way() {
    let beat = SR as usize / 2;
    let project = notes_around_beat_two();
    let jumped = |command: LaunchCommand| {
        let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
        frames(&mut renderer, beat / 2);
        renderer.handle(command);
        // A quarter of a beat: the note from beat 2 to 2.5, nothing else.
        frames(&mut renderer, beat / 4)
    };
    let set = jumped(LaunchCommand::SetPosition { beat: 2.25 });
    assert!(set.iter().any(|s| s.abs() > 0.1), "the note from beat 2 sounds");
    assert_eq!(max_diff(&set, &jumped(LaunchCommand::Locate { beat: 2.25 })), 0.0);
}

#[test]
fn stop_returns_to_the_marker_and_a_second_stop_to_the_start() {
    let project = notes_around_beat_two();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.monitor();
    renderer.handle(LaunchCommand::SetPosition { beat: 1.5 });
    frames(&mut renderer, 10);
    assert_eq!((monitor.start_beat(), monitor.beat()), (1.5, 1.5), "stopped, the playhead is at the marker");
    renderer.handle(LaunchCommand::Play);
    frames(&mut renderer, SR as usize / 2);
    assert!((monitor.beat() - 2.5).abs() < 1e-3, "{}", monitor.beat());
    renderer.handle(LaunchCommand::Stop);
    frames(&mut renderer, 10);
    assert_eq!((monitor.start_beat(), monitor.beat()), (1.5, 1.5));
    renderer.handle(LaunchCommand::Stop);
    frames(&mut renderer, 10);
    assert_eq!((monitor.start_beat(), monitor.beat()), (0.0, 0.0));
}

#[test]
fn stop_here_moves_the_marker_to_the_playhead() {
    let project = notes_around_beat_two();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.monitor();
    renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
    renderer.handle(LaunchCommand::Play);
    frames(&mut renderer, SR as usize);
    renderer.handle(LaunchCommand::StopHere);
    frames(&mut renderer, 10);
    assert!((monitor.start_beat() - 3.0).abs() < 1e-3, "{}", monitor.start_beat());
    // The next start carries on from there.
    renderer.handle(LaunchCommand::Play);
    frames(&mut renderer, 10);
    assert!(monitor.beat() > 3.0 - 1e-3 && monitor.beat() < 3.01, "{}", monitor.beat());
    // Stopped already, it goes to the start like Stop.
    renderer.handle(LaunchCommand::StopHere);
    renderer.handle(LaunchCommand::StopHere);
    frames(&mut renderer, 10);
    assert_eq!(monitor.start_beat(), 0.0);
}

#[test]
fn hostile_positions_are_ignored_or_kept_in_range() {
    let project = notes_around_beat_two();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.monitor();
    for (beat, want) in [(f64::NAN, 0.0), (-4.0, 0.0), (f64::INFINITY, 0.0), (1e300, MAX_START_BEAT)] {
        renderer.handle(LaunchCommand::SetPosition { beat });
        frames(&mut renderer, 1);
        assert_eq!(monitor.start_beat(), want, "{beat}");
    }
    // Far past the end: plays silence, never panics.
    renderer.handle(LaunchCommand::Play);
    assert!(frames(&mut renderer, 1000).iter().all(|s| *s == 0.0));
}

#[test]
fn the_metronome_waits_for_the_next_beat_after_a_start_between_beats() {
    let project = project_with(untargeted(Vec::new()), vec![clip(0.0, 4.0)], 1);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::SetMetronome { on: true, gain: Some(0.5) });
    renderer.handle(LaunchCommand::SetPosition { beat: 1.5 });
    renderer.handle(LaunchCommand::Play);
    let out = frames(&mut renderer, SR as usize / 2);
    // The first click is at beat 2, a quarter of a second in.
    assert_onsets(&out, &[SR as usize / 4]);
}

#[test]
fn the_cpu_load_is_measured_only_in_real_time() {
    let mut renderer =
        Renderer::stopped(&Project::default(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let controller = renderer.controller();
    let mut block = vec![0.0f32; 2 * 256];
    // Offline renders run flat out: nothing is measured.
    renderer.set_offline(true);
    for _ in 0..100 {
        renderer.process(&mut block);
    }
    assert!(!renderer.cpu.measured_any());
    assert_eq!(controller.cpu_monitor().load_milli(), 0);
    // Real-time playback is measured, and what it measures reaches the controller. The
    // block's own work is tiny, so the test gives the meter known busy times, as an
    // audio thread busy with a big project would have.
    renderer.set_offline(false);
    renderer.process(&mut block);
    assert!(renderer.cpu.measured_any());
    for _ in 0..30 {
        let started = Instant::now();
        renderer.process(&mut block);
        renderer.cpu.measured(started, started + Duration::from_millis(10));
    }
    assert!(controller.cpu_monitor().load_milli() > 200);
}

/// An edit that jumps the sound (warp turned off moves where a clip reads) does not click: the
/// step between the old graph's last frame and the new one's first is eased away over a few
/// frames, and sound that goes on smoothly through an edit is left exact (#916).
#[test]
fn an_edit_that_jumps_the_sound_is_eased_and_smooth_sound_is_left_exact() {
    let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Repitch);
    let mut silent = project.clone();
    silent.channels[0].volume = 0.0;
    let mut renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    controller.update(&silent).unwrap();
    out.extend(blocks(&mut renderer, 10, 480, |_| {}));
    let at = 50 * 480;
    // The largest step between two frames around the edit stays near the sine's own.
    let steps =
        |from: usize, to: usize| (from..to).map(|f| (out[(f + 1) * 2] - out[f * 2]).abs()).fold(0.0f32, f32::max);
    let before = steps(at - 960, at - 1);
    let around = steps(at - 1, at + crate::DECLICK_FRAMES);
    assert!(around <= before * 1.5 + 1e-3, "a step of {around} at the edit, {before} before it");
    // And silence after it.
    assert!(out[(at + crate::DECLICK_FRAMES + 1) * 2..].iter().all(|s| s.abs() < 1e-6));
}

#[test]
fn a_clip_deleted_or_moved_while_playing_stops_where_it_was() {
    // Deleted, the clip falls silent from the edit; moved later, it plays only at its new place.
    for mode in [StretchMode::Repitch, StretchMode::Smooth] {
        for moved in [false, true] {
            let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, mode);
            let mut edited = project.clone();
            if moved {
                edited.arrangement.lanes[0].clips[0].start = 100.0;
            } else {
                edited.arrangement.lanes[0].clips.clear();
            }
            let mut renderer = Renderer::build(
                &project,
                RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
                SR,
                RenderOptions::PLAYING,
            )
            .unwrap();
            let mut controller = renderer.controller();
            controller.run_stretch_worker(&mut renderer).unwrap();
            let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
            controller.update(&edited).unwrap();
            out.extend(blocks_with_worker(&mut renderer, &controller, 100, 480));
            let at = swap_frame(50) + crate::DECLICK_FRAMES;
            let after = rms(&out, at, at + 9_600);
            assert!(after < 1e-4, "{mode:?}, moved {moved}: still playing at {after}");
        }
    }
}

/// The largest step between two frames of the left channel in `out[from..to]` (frames).
fn largest_step(out: &[f32], from: usize, to: usize) -> f32 {
    let left: Vec<f32> = out.get(from * 2..to * 2).unwrap_or_default().iter().step_by(2).copied().collect();
    left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// The largest second difference of the left channel in `out[from..to]` (frames): a smooth
/// sound bends a little from frame to frame, a click breaks the line at once.
fn largest_bend(out: &[f32], from: usize, to: usize) -> f32 {
    let left: Vec<f32> = out.get(from * 2..to * 2).unwrap_or_default().iter().step_by(2).copied().collect();
    left.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
}

/// A stretched clip played again and again by the arrangement's loop, through the stretch worker
/// as the app plays it: every pass starts as the first, with no click at the clip's start.
#[test]
fn a_stretched_clip_starts_each_loop_pass_as_cleanly_as_the_first() {
    let beat = SR as usize / 2;
    for mode in [StretchMode::Smooth, StretchMode::Rhythmic, StretchMode::HighQuality] {
        // Two seconds of a 220 Hz sine squeezed onto one beat (four times its speed), at beat 1;
        // the loop runs from beat 0 to beat 3.
        let (mut project, mut pool) = stretched_project(220.0, 2.0, 1.0, 120.0, mode);
        // A kick: a sharp attack, a falling pitch, a decay.
        let kick: Vec<f32> = (0..88_200)
            .map(|i| {
                let t = i as f64 / 44_100.0;
                ((std::f64::consts::TAU * (50.0 + 150.0 * (-t * 30.0).exp()) * t).sin() * (-t * 6.0).exp() * 0.9) as f32
            })
            .collect();
        pool.files.insert(
            "sine.wav".into(),
            std::sync::Arc::new(AudioData { sample_rate: 44_100, channels: 1, samples: kick }),
        );
        project.arrangement.lanes[0].clips[0].start = 1.0;
        project.transport.loop_range = Some(LoopRange { start: 1.0, end: 4.0 });
        project.transport.loop_enabled = true;
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        let mut worker = renderer.take_stretch_worker().unwrap();
        renderer.handle(LaunchCommand::Play);
        // Blocks of 2048, as an ASIO device asks for them, the worker filling between them.
        let out = blocks(&mut renderer, (10 * beat) / 2048 + 1, 2048, |_| worker.fill());
        // The first pass from beat 1, then every three beats the loop starts again at the clip.
        let pass = |k: usize| (k * 3 + 1) * beat;
        let first = &out[pass(0) * 2..(pass(0) + beat) * 2];
        let clean = largest_step(&out, pass(0), pass(0) + beat);
        for k in 1..3 {
            let at = pass(k);
            let step = largest_step(&out, at.saturating_sub(64), at + beat);
            assert!(
                step <= clean * 1.5 + 1e-3,
                "{mode:?} pass {k}: a step of {step}, the first pass's largest {clean}"
            );
            let worst = max_diff(&out[at * 2..(at + beat) * 2], first);
            assert!(worst < 0.05, "{mode:?} pass {k}: differs from the first by {worst}");
        }
        assert_eq!(renderer.stretch_underruns(), 0, "{mode:?}");
    }
}

/// Swing delays the second sixteenth of each eighth on every pass of a loop, by half a sixteenth at
/// full swing, and leaves the eighths where they are; a note's end swings as its start does, so
/// sixteenths that touch keep touching (#1221): no gap opens before a delayed note.
#[test]
fn swing_moves_the_second_sixteenth_of_every_pass() {
    let notes = vec![Note::new(0.0, 0.25, 60, 1.0), Note::new(0.25, 0.25, 62, 1.0)];
    let lane = ContentLane { target: None, data: LaneData::Notes(notes.into()) };
    let mut placed = clip(0.0, 1.0);
    placed.loop_range = Some(LoopRange { start: 0.0, end: 0.5 });
    // 120 BPM at 48 kHz: 24 000 frames a beat.
    let map = Transport::default().tempo_map(48_000.0);
    let events = |swing: f64| {
        let mut events = Vec::new();
        collect_notes(
            &placed,
            &lane,
            &map,
            (TrackId(1), 1.0, 1.0, 0, 0, 0),
            None,
            swing,
            (&mut events, &mut crate::chain::mpe::Curves::default()),
        );
        let mut spans: Vec<(u64, u64)> = events.iter().map(|e| (e.start, e.end)).collect();
        spans.sort_unstable();
        spans
    };
    assert_eq!(events(0.0), [(0, 6_000), (6_000, 12_000), (12_000, 18_000), (18_000, 24_000)]);
    // Full swing: the second sixteenth half a sixteenth late, three eighths of a beat in; the first
    // ends where it starts and it ends on the next eighth, so the line stays unbroken.
    assert_eq!(events(1.0), [(0, 9_000), (9_000, 12_000), (12_000, 21_000), (21_000, 24_000)]);
    // Half way.
    assert_eq!(events(0.5)[..2], [(0, 7_500), (7_500, 12_000)]);
    for swing in [0.25, 0.5, 0.75, 1.0] {
        let spans = events(swing);
        for pair in spans.windows(2) {
            assert_eq!(pair[0].1, pair[1].0, "{swing}: no gap and no overlap between touching notes");
        }
    }
}

/// A loop that ends off an eighth (on 3.75) with full swing: a note in its last sixteenth would
/// start past the loop end, in the next pass; it is left out, as a launched clip's loop leaves it.
#[test]
fn swing_leaves_out_a_note_it_would_take_past_the_loop_end() {
    let notes = vec![Note::new(0.0, 0.25, 60, 1.0), Note::new(3.7, 0.05, 62, 1.0)];
    let lane = ContentLane { target: None, data: LaneData::Notes(notes.into()) };
    let mut placed = clip(0.0, 7.5);
    placed.loop_range = Some(LoopRange { start: 0.0, end: 3.75 });
    let map = Transport::default().tempo_map(48_000.0);
    let keys = |swing: f64| {
        let mut events = Vec::new();
        collect_notes(
            &placed,
            &lane,
            &map,
            (TrackId(1), 1.0, 1.0, 0, 0, 0),
            None,
            swing,
            (&mut events, &mut crate::chain::mpe::Curves::default()),
        );
        let mut keys: Vec<(u64, u8)> = events.iter().map(|e| (e.start, e.key)).collect();
        keys.sort_unstable();
        keys
    };
    // Straight, both play in each pass (3.75 beats are 90 000 frames).
    assert_eq!(keys(0.0), [(0, 60), (88_800, 62), (90_000, 60), (178_800, 62)]);
    // Full swing would put the second at 3.8, past the loop end: only the first plays.
    assert_eq!(keys(1.0), [(0, 60), (90_000, 60)]);
}

/// Notes that start together go out lowest first, whatever order they were drawn in, so an
/// instrument that plays one note at a time (the last one it is given) plays the highest of them.
#[test]
fn notes_that_start_together_go_out_lowest_first() {
    let notes =
        vec![note(0.0, 2.0, 65), note(0.0, 0.25, 64), note(0.25, 0.25, 64), note(0.0, 1.0, 72), note(0.0, 1.0, 60)];
    let project = project_with(untargeted(notes), vec![clip(0.0, 4.0)], 1);
    let renderer =
        Renderer::stopped(&project, &crate::AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let together: Vec<u8> = renderer.graph.events.iter().filter(|e| e.start == 0).map(|e| e.key).collect();
    assert_eq!(together, [60, 64, 65, 72]);
}

/// A stretched clip that plays right up to the loop end (the loop drawn over the clip, the most
/// common loop) starts every pass at once too: its voice is read until the wrap, so a second
/// voice of the clip waits at the loop start (#1268). It was silent for blocks after each wrap.
#[test]
fn a_stretched_clip_under_the_whole_loop_plays_each_pass_without_a_gap() {
    let beat = SR as usize / 2;
    for mode in [StretchMode::Smooth, StretchMode::HighQuality] {
        // Two seconds of 220 Hz squeezed onto three beats from beat 1; the loop is the clip.
        let (mut project, pool) = stretched_project(220.0, 2.0, 4.0, 120.0, mode);
        // A part cut from the middle of the clip: it starts a beat into its audio.
        let clip = &mut project.arrangement.lanes[0].clips[0];
        clip.start = 1.0;
        clip.offset = 1.0;
        clip.length = 3.0;
        project.transport.loop_range = Some(LoopRange { start: 1.0, end: 4.0 });
        project.transport.loop_enabled = true;
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        let mut worker = renderer.take_stretch_worker().unwrap();
        renderer.handle(LaunchCommand::Play);
        // Blocks of 2048, as an ASIO device asks for them, the worker filling between them.
        let out = blocks(&mut renderer, (10 * beat) / 2048 + 1, 2048, |_| worker.fill());
        let pass = |k: usize| (k * 3 + 1) * beat;
        let first = &out[pass(0) * 2..(pass(0) + beat) * 2];
        let clean = largest_step(&out, pass(0) + 512, pass(1) - 512);
        for k in 1..3 {
            let at = pass(k);
            let step = largest_step(&out, at - 512, at + 512);
            assert!(step <= clean * 1.5 + 1e-3, "{mode:?} pass {k}: a step of {step} at the wrap, {clean} inside");
            assert!(rms(&out, at, at + 2_048) > 0.1, "{mode:?} pass {k}: sound from the wrap on");
            let worst = max_diff(&out[at * 2..(at + beat) * 2], first);
            assert!(worst < 0.05, "{mode:?} pass {k}: differs from the first by {worst}");
        }
        assert_eq!(renderer.stretch_underruns(), 0, "{mode:?}");
    }
}

/// A stretched clip under the whole loop, its envelope dragged (a new graph every 30 ms) through
/// several wraps: every pass sounds. A swap after a wrap could leave the clip reading its voice
/// that waited at the loop end, ahead of the playhead, and a whole pass was silent.
#[test]
fn a_stretched_loop_whose_envelope_is_dragged_sounds_on_every_pass() {
    let beat = SR as usize / 2;
    let gap = SR as usize * 3 / 100;
    let (mut project, pool) = stretched_project(220.0, 2.0, 3.0, 120.0, StretchMode::Smooth);
    project.arrangement.lanes[0].clips[0].start = 1.0;
    project.transport.loop_range = Some(LoopRange { start: 1.0, end: 4.0 });
    project.transport.loop_enabled = true;
    let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut worker = renderer.take_stretch_worker().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut out = Vec::new();
    let passes = 4;
    for k in 0..(passes * 3 + 1) * beat / gap {
        let mut edited = project.clone();
        for clip in edited.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
            clip.audio.gain_envelope = vec![GainPoint::new(1.0, -((k % 7) as f64))];
        }
        let _ = controller.update(&edited);
        out.extend(blocks(&mut renderer, 1, gap, |_| worker.fill()));
    }
    for k in 1..passes {
        let at = (k * 3 + 1) * beat;
        assert!(rms(&out, at + beat / 2, at + beat) > 0.05, "pass {k} sounds: {}", rms(&out, at + beat / 2, at + beat));
    }
}

/// Dragging a playing clip's tempo sends a new graph for every step: each one plays the clip's
/// new voice on from the old one's sound, with no click where the two meet.
#[test]
fn a_stretched_clip_changes_its_tempo_while_playing_without_a_click() {
    // Rhythmic cuts a held tone into slices, whose starts are meant to be heard: it is checked on
    // a drum loop instead (`rhythmic_mode_keeps_hits_on_the_beat_and_their_length`).
    for mode in [StretchMode::Smooth, StretchMode::Tonal, StretchMode::HighQuality] {
        let (project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, mode);
        let mut renderer = Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        controller.run_stretch_worker(&mut renderer).unwrap();
        let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
        let clean = largest_bend(&out, 12_000, 24_000);
        // Six steps of a drag, a tenth of a second apart: the clip's tempo up by 3 % each.
        let mut edited = project.clone();
        for _ in 0..6 {
            for marker in &mut edited.arrangement.lanes[0].clips[0].audio.warp_markers {
                marker.time *= 1.03;
            }
            controller.update(&edited).unwrap();
            out.extend(blocks_with_worker(&mut renderer, &controller, 10, 480));
        }
        out.extend(blocks_with_worker(&mut renderer, &controller, 30, 480));
        let step = largest_bend(&out, 24_000, out.len() / 2);
        assert!(step <= clean * 3.0, "{mode:?}: a bend of {step}, before the drag {clean}");
        assert_eq!(renderer.stretch_underruns(), 0, "{mode:?}");
    }
}

/// The project's tempo changed from 100 to 90 BPM while a stretched clip plays: its voice for the
/// new tempo takes over without a click.
#[test]
fn a_project_tempo_change_under_a_stretched_clip_does_not_click() {
    for mode in [StretchMode::Smooth, StretchMode::HighQuality] {
        // The clip's audio is at 120 BPM: stretched at 100 and at 90 alike.
        let (project, pool) = stretched_project(440.0, 4.0, 8.0, 100.0, mode);
        let mut slower = project.clone();
        slower.transport.tempo_bpm = 90.0;
        let mut renderer = Renderer::stopped(&project, &pool, SR, suhina_device_registry::factory()).unwrap();
        let mut controller = renderer.controller();
        let mut worker = renderer.take_stretch_worker().unwrap();
        renderer.handle(LaunchCommand::Play);
        let mut fill = |_| worker.fill();
        let mut out = blocks(&mut renderer, 50, 480, &mut fill);
        let clean = largest_bend(&out, 12_000, 24_000);
        controller.update(&slower).unwrap();
        out.extend(blocks(&mut renderer, 60, 480, &mut fill));
        let step = largest_bend(&out, 24_000, out.len() / 2);
        assert!(step <= clean * 3.0, "{mode:?}: a bend of {step}, before {clean}");
    }
}

/// A clip dragged from the project's tempo (read from the file directly) to another (stretched),
/// and back, while it plays: the sound fades from one way of playing to the other, no click.
#[test]
fn a_clip_goes_between_direct_and_stretched_while_playing_without_a_click() {
    // Four seconds of a sine on 110 bpm beats: at the project's 110 bpm it plays as it is.
    let beats = 4.0 * 110.0 / 60.0;
    let (project, pool) = stretched_project(440.0, 4.0, beats, 110.0, StretchMode::Smooth);
    let mut stretched = project.clone();
    for marker in &mut stretched.arrangement.lanes[0].clips[0].audio.warp_markers {
        marker.time *= 1.03;
    }
    for (from, to) in [(&project, &stretched), (&stretched, &project)] {
        let mut renderer = Renderer::build(
            from,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap();
        let mut controller = renderer.controller();
        controller.run_stretch_worker(&mut renderer).unwrap();
        let mut out = blocks_with_worker(&mut renderer, &controller, 50, 480);
        let clean = largest_bend(&out, 12_000, 24_000);
        controller.update(to).unwrap();
        out.extend(blocks_with_worker(&mut renderer, &controller, 60, 480));
        let step = largest_bend(&out, 24_000, out.len() / 2);
        assert!(step <= clean * 3.0, "a bend of {step}, before {clean}");
        assert_eq!(renderer.stretch_underruns(), 0);
    }
}

/// The registry, counting the devices it is asked to make.
struct Counting(std::sync::atomic::AtomicUsize);

impl DeviceFactory for Counting {
    fn create(&self, id: &str, rate: f64, asset: Option<&DeviceAsset>) -> Option<Box<dyn suhina_device_api::Device>> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        suhina_device_registry::factory().create(id, rate, asset)
    }

    fn graph_device(
        &self,
        graph: &suhina_device_sdk::DeviceGraph,
        rate: f64,
        samples: suhina_device_sdk::sample_resource::PreparedSamples,
    ) -> Result<suhina_device_sdk::GraphDevice, suhina_device_sdk::DeviceSdkError> {
        suhina_device_registry::factory().graph_device(graph, rate, samples)
    }

    fn runs_a_file(&self, id: &str) -> bool {
        suhina_device_registry::factory().runs_a_file(id)
    }

    fn preview_instrument(&self, rate: f64) -> Option<Box<dyn suhina_device_api::Device>> {
        suhina_device_registry::factory().preview_instrument(rate)
    }
}

/// The engine makes its devices with the factory it is handed (#1147): the first graph and each
/// graph a controller builds after an edit.
#[test]
fn devices_are_made_by_the_factory_the_renderer_is_given() {
    let mut project = project_with(Vec::new(), Vec::new(), 1);
    with_utility(&mut project);
    let counting = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
    let mut renderer = Renderer::new(&project, SR, counting.clone()).unwrap();
    assert_eq!(counting.0.load(std::sync::atomic::Ordering::Relaxed), 1);
    let mut controller = renderer.controller();
    with_utility(&mut project);
    controller.update(&project).unwrap();
    assert!(counting.0.load(std::sync::atomic::Ordering::Relaxed) >= 3);
}

/// A sample player that writes down what the engine does to it, in order.
struct Recorder(Arc<std::sync::Mutex<Vec<String>>>);

static RECORDER: suhina_device_api::DeviceInfo =
    suhina_device_api::DeviceInfo::new("recorder", "Recorder", suhina_device_api::Role::Instrument, &[]);

impl Recorder {
    fn note(&self, what: impl Into<String>) {
        if let Ok(mut done) = self.0.lock() {
            done.push(what.into());
        }
    }
}

impl suhina_device_api::SampleSource for Recorder {
    fn load_shared_sample(&mut self, _: u32, _: u16, _: Arc<dyn AsRef<[f32]> + std::marker::Send + Sync>) {
        self.note("load");
    }
}

impl suhina_device_api::Device for Recorder {
    fn info(&self) -> &suhina_device_api::DeviceInfo {
        &RECORDER
    }
    fn prepare(&mut self, _: f64) -> Result<(), suhina_device_api::DeviceError> {
        self.note("prepare");
        Ok(())
    }
    fn reset(&mut self) {}
    fn set_param(&mut self, _: usize, _: f64) {}
    fn param(&self, _: usize) -> Option<f64> {
        None
    }
    fn process(&mut self, _: &suhina_device_api::ProcessContext, _: &mut [f32]) {}
    fn samples(&mut self) -> Option<&mut dyn suhina_device_api::SampleSource> {
        Some(self)
    }
}

/// Makes a [`Recorder`] for the id `sampler` (the id a stored sample is read for), sharing one
/// list of what was done, which starts with the rate it was made for.
struct Recorders(Arc<std::sync::Mutex<Vec<String>>>);

impl DeviceFactory for Recorders {
    fn create(&self, id: &str, rate: f64, asset: Option<&DeviceAsset>) -> Option<Box<dyn suhina_device_api::Device>> {
        if id == "sampler" {
            let recorder = Recorder(self.0.clone());
            recorder.note(format!("made at {rate}"));
            return Some(Box::new(recorder));
        }
        suhina_device_registry::factory().create(id, rate, asset)
    }

    fn graph_device(
        &self,
        graph: &suhina_device_sdk::DeviceGraph,
        rate: f64,
        samples: suhina_device_sdk::sample_resource::PreparedSamples,
    ) -> Result<suhina_device_sdk::GraphDevice, suhina_device_sdk::DeviceSdkError> {
        suhina_device_registry::factory().graph_device(graph, rate, samples)
    }

    fn runs_a_file(&self, _: &str) -> bool {
        false
    }

    fn preview_instrument(&self, _: f64) -> Option<Box<dyn suhina_device_api::Device>> {
        None
    }
}

/// A device is made at the engine's rate, is never prepared on the way, and only then gets its
/// sample, so a Sampler builds its stretch voices once, for that rate (#1396, #1402).
#[test]
fn a_device_is_made_at_the_engines_rate_before_it_gets_its_sample() {
    let mut project = project_with(Vec::new(), Vec::new(), 1);
    with_utility(&mut project);
    let device = &mut project.channels[0].devices[0];
    device.kind = DeviceKind::Builtin("sampler".into());
    device.set_sample_file("a.wav");
    let mut pool = AudioPool::default();
    pool.files.insert("a.wav".into(), Arc::new(AudioData { sample_rate: SR, channels: 1, samples: vec![0.25; 4800] }));
    let done = Arc::new(std::sync::Mutex::new(Vec::new()));
    let renderer = Renderer::build(
        &project,
        RenderInputs::from_audio(&pool, Arc::new(Recorders(done.clone()))),
        44_100,
        RenderOptions::STOPPED,
    );
    assert!(renderer.is_ok());
    assert_eq!(*done.lock().unwrap(), ["made at 44100", "load"]);
}

/// A main channel with volume 0.5 and nothing else: its volume reaches every track's gains.
fn with_main(project: &mut Project, volume: f64) {
    let mut main = project_with(Vec::new(), Vec::new(), 1).channels.remove(0);
    (main.id, main.role, main.volume, main.output) = (ChannelId(9), ChannelRole::Master, volume, None);
    main.devices.clear();
    project.channels.push(main);
}

/// The main fader of a main channel with no chain moves as a message, from the next block and
/// smoothed, without a new graph; the metronome is not scaled by it (#763 › 4).
#[test]
fn the_main_fader_moves_while_playing_and_leaves_the_click_alone() {
    let (mut project, pool) = stretched_project(440.0, 4.0, 8.0, 110.0, StretchMode::Smooth);
    with_main(&mut project, 0.5);
    let play = || {
        Renderer::build(
            &project,
            RenderInputs::from_audio(&pool, suhina_device_registry::factory()),
            SR,
            RenderOptions::PLAYING,
        )
        .unwrap()
    };
    let mut renderer = play();
    let mut controller = renderer.controller();
    let mut out = blocks(&mut renderer, 50, 480, |_| {});
    controller.set_device_param(TrackId::MAIN, MIXER_VOLUME, 0, 0.25).unwrap();
    out.extend(blocks(&mut renderer, 50, 480, |_| {}));
    let now = 50 * 480;
    let ratio = rms(&out, now + 6_000, now + 12_000) / rms(&out, now - 6_000, now - 1_200);
    assert!((ratio - 0.5).abs() < 0.02, "{ratio}");
    // A muted main channel takes a new graph.
    let mut muted = project.clone();
    muted.channels.last_mut().unwrap().mute = true;
    let mut renderer = Renderer::new(&muted, SR, suhina_device_registry::factory()).unwrap();
    assert!(renderer.controller().set_device_param(TrackId::MAIN, MIXER_VOLUME, 0, 0.25).is_err());

    // The click of an empty project with a main fader moved to silence still sounds.
    let mut empty = Project::default();
    with_main(&mut empty, 1.0);
    let mut renderer = Renderer::stopped(&empty, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.set_device_param(TrackId::MAIN, MIXER_VOLUME, 0, 0.0).unwrap();
    renderer.handle(LaunchCommand::SetMetronome { on: true, gain: Some(0.5) });
    renderer.handle(LaunchCommand::Play);
    let clicks = blocks(&mut renderer, 120, 480, |_| {});
    assert_eq!(onsets(&clicks), [1, 24_001, 48_001]);
}

/// A track with a volume lane pans live: its pan is not on the lane (#763 › 4).
#[test]
fn a_track_with_a_volume_lane_pans_without_a_new_graph() {
    let mut project = project_with(Vec::new(), Vec::new(), 1);
    with_utility(&mut project);
    project.channels[0].automation = vec![AutomationLane {
        param: "volume".into(),
        points: vec![AutomationPoint::new(0.0, 0.8)].into(),
        enabled: true,
    }];
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    assert!(controller.set_device_param(TrackId(1), MIXER_PAN, 0, -1.0).is_ok());
    // A pan lane keeps the knob off the message path.
    project.channels[0].automation.push(AutomationLane {
        param: "pan".into(),
        points: vec![AutomationPoint::new(0.0, 0.0)].into(),
        enabled: true,
    });
    let mut renderer = Renderer::new(&project, SR, suhina_device_registry::factory()).unwrap();
    assert!(renderer.controller().set_device_param(TrackId(1), MIXER_PAN, 0, -1.0).is_err());
}

/// A note's velocity range is rolled on each pass of a looping arrangement clip, within the range,
/// and the same again when the notes are laid out again: an offline render repeats (ADR 0037).
#[test]
fn a_velocity_range_rolls_on_each_pass_and_repeats() {
    let note = Note { velocity_range: 20, ..Note::new(0.0, 0.25, 60, 100.0 / 127.0) };
    let lane = ContentLane { target: None, data: LaneData::Notes(vec![note].into()) };
    let mut placed = clip(0.0, 64.0);
    placed.loop_range = Some(LoopRange { start: 0.0, end: 1.0 });
    let map = Transport::default().tempo_map(48_000.0);
    let velocities = || {
        let mut events = Vec::new();
        collect_notes(
            &placed,
            &lane,
            &map,
            (TrackId(1), 1.0, 1.0, 0, 0, 0),
            None,
            0.0,
            (&mut events, &mut crate::chain::mpe::Curves::default()),
        );
        events.sort_by_key(|e| e.start);
        events.iter().map(|e| (e.velocity * 127.0).round() as i32).collect::<Vec<_>>()
    };
    let first = velocities();
    assert_eq!(first.len(), 64);
    assert!(first.iter().all(|v| (100..=120).contains(v)), "{first:?}");
    assert!(first.windows(2).any(|w| w[0] != w[1]), "the passes vary: {first:?}");
    assert_eq!(first, velocities(), "laid out again, the same velocities");
    // Without a range every pass plays the note's own velocity.
    let plain =
        ContentLane { target: None, data: LaneData::Notes(vec![Note::new(0.0, 0.25, 60, 100.0 / 127.0)].into()) };
    let mut events = Vec::new();
    collect_notes(
        &placed,
        &plain,
        &map,
        (TrackId(1), 1.0, 1.0, 0, 0, 0),
        None,
        0.0,
        (&mut events, &mut crate::chain::mpe::Curves::default()),
    );
    assert!(events.iter().all(|e| e.velocity == 100.0 / 127.0));
}

fn render(project: &Project, pool: &AudioPool) -> Vec<f32> {
    render_offline_from(project, RenderInputs::from_audio(pool, suhina_device_registry::factory()), SR, 512, None)
        .unwrap()
}

/// A loop of four hits a second (each a 5 ms burst of a 2 kHz tone), its file at 120 BPM.
fn drum_loop(mode: StretchMode, bpm: f64) -> (Project, AudioPool) {
    let (mut project, mut pool) = stretched_project(440.0, 2.0, 4.0, bpm, mode);
    let rate = 44_100usize;
    let samples: Vec<f32> = (0..2 * rate)
        .map(|i| {
            let into = i % (rate / 2);
            if into < rate / 200 {
                ((std::f64::consts::TAU * 2_000.0 * into as f64 / rate as f64).sin() * 0.8) as f32
            } else {
                0.0
            }
        })
        .collect();
    pool.files.insert("sine.wav".into(), std::sync::Arc::new(AudioData { sample_rate: 44_100, channels: 1, samples }));
    project.arrangement.lanes[0].clips[0].length = 4.0;
    (project, pool)
}

/// Where the hits start in `out` (left channel), and how long each stays loud.
fn hits(out: &[f32]) -> Vec<(usize, usize)> {
    let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0].abs()).collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < left.len() {
        if left[i] > 0.3 {
            let start = i;
            let mut last = i;
            while i < left.len() && i < last + 64 {
                if left[i] > 0.3 {
                    last = i;
                }
                i += 1;
            }
            found.push((start, last - start));
        } else {
            i += 1;
        }
    }
    found
}

/// Rhythmic slices a drum loop at its hits: played at 60 BPM (half its speed) each hit starts on
/// its beat and is as short as in the file, where a spectral stretch smears it.
#[test]
fn rhythmic_mode_keeps_hits_on_the_beat_and_their_length() {
    let (project, pool) = drum_loop(StretchMode::Rhythmic, 60.0);
    let found = hits(&render(&project, &pool));
    // The file's hits are half a second apart at 120 BPM, a beat; at 60 BPM a beat is a second.
    let want: Vec<usize> = (0..4).map(|k| k * SR as usize).collect();
    assert_eq!(found.len(), want.len(), "{found:?}");
    for ((start, length), w) in found.iter().zip(&want) {
        assert!(start.abs_diff(*w) <= SR as usize / 1_000, "a hit at {start}, its beat at {w}");
        // 5 ms in the file, 5 ms played (the tail is off once the burst has died away).
        assert!(*length < SR as usize / 100, "a hit {length} frames long");
    }
}

/// Tonal and Texture keep a tone's pitch at 0.7 times its speed, as Smooth does.
#[test]
fn grain_modes_keep_the_pitch() {
    for mode in [StretchMode::Tonal, StretchMode::Texture] {
        let (project, pool) = stretched_project(330.0, 2.0, 4.0, 84.0, mode);
        let hz = frequency(&render(&project, &pool));
        assert!((hz - 330.0).abs() < 330.0 * 0.03, "{mode:?}: {hz} Hz");
    }
}

/// Each stretch mode sounds its own way: the same clip at the same tempo renders differently in
/// each of them.
#[test]
fn every_stretch_mode_sounds_different() {
    let modes = [
        StretchMode::Rhythmic,
        StretchMode::Tonal,
        StretchMode::Texture,
        StretchMode::Smooth,
        StretchMode::HighQuality,
    ];
    let renders: Vec<Vec<f32>> = modes
        .iter()
        .map(|mode| {
            let (project, pool) = drum_loop(*mode, 90.0);
            render(&project, &pool)
        })
        .collect();
    for (i, a) in renders.iter().enumerate() {
        for (j, b) in renders.iter().enumerate().skip(i + 1) {
            let differ = a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
            assert!(differ > 0.05, "{:?} and {:?} sound the same ({differ})", modes[i], modes[j]);
        }
    }
}

/// Texture's scatter and grain change its sound; Rhythmic's settings change its sound.
#[test]
fn a_modes_settings_change_its_sound() {
    // Grains on the drum loop; slices on a held tone, whose tails and envelope are heard.
    let with = |mode, warp: WarpSettings| {
        let (mut project, pool) = if mode == StretchMode::Rhythmic {
            stretched_project(330.0, 2.0, 4.0, 75.0, mode)
        } else {
            drum_loop(mode, 75.0)
        };
        project.arrangement.lanes[0].clips[0].audio.warp = warp;
        render(&project, &pool)
    };
    let base = WarpSettings::default();
    let pairs = [
        (StretchMode::Texture, WarpSettings { scatter: 0.0, ..base }, WarpSettings { scatter: 90.0, ..base }),
        (StretchMode::Texture, WarpSettings { grain: 20.0, ..base }, WarpSettings { grain: 300.0, ..base }),
        (StretchMode::Tonal, WarpSettings { grain: 20.0, ..base }, WarpSettings { grain: 300.0, ..base }),
        (
            StretchMode::Rhythmic,
            WarpSettings { tail: SliceTail::Off, ..base },
            WarpSettings { tail: SliceTail::Loop, ..base },
        ),
        (StretchMode::Rhythmic, WarpSettings { envelope: 100.0, ..base }, WarpSettings { envelope: 0.0, ..base }),
        (StretchMode::Rhythmic, base, WarpSettings { slice: SliceAt::Eighth, ..base }),
    ];
    for (mode, a, b) in pairs {
        let (one, two) = (with(mode, a), with(mode, b));
        let differ = one.iter().zip(&two).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(differ > 0.01, "{mode:?}: {a:?} and {b:?} sound the same");
    }
}

/// A caller that hands over a buffer with an odd sample count gets the whole frames rendered
/// and the trailing sample left alone, rather than a loop that never makes progress.
#[test]
fn an_odd_length_buffer_does_not_hang() {
    let mut renderer =
        Renderer::new(&Project::default(), SR, suhina_device_registry::factory()).expect("an empty project renders");
    let mut out = [0.0f32; 3];
    renderer.process(&mut out);
    assert_eq!(out, [0.0; 3]);
}

/// The trailing sample of an odd buffer is not part of a frame: it must not enter the declick
/// history and turn into a transient on the next graph swap.
#[test]
fn an_odd_trailing_sample_is_not_part_of_the_declick_history() {
    let mut declick = Declick::default();
    let mut odd = [0.0, 0.0, 0.0, 0.0, 1.0];
    declick.ease(&mut odd);
    assert_eq!(odd, [0.0, 0.0, 0.0, 0.0, 1.0], "the trailing sample is left alone");
    declick.pending = true;
    let mut next = [0.0; 4];
    declick.ease(&mut next);
    assert_eq!(next, [0.0; 4], "the trailing sample does not ease a step into the next block");
}
