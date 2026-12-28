// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{RenderInputs, RenderOptions};
use std::sync::Arc;

use suhina_model::*;

use super::*;
use crate::{AudioData, render_launches};

pub(super) const SR: u32 = 48_000;
/// Frames per beat at 120 bpm.
pub(super) const BEAT: usize = SR as usize / 2;
pub(super) const BAR: usize = 4 * BEAT;

pub(super) fn note(time: f64, key: u8) -> Note {
    Note {
        time,
        duration: 0.25,
        key,
        velocity: 1.0,
        release_velocity: 0.5,
        channel: 0,
        muted: false,
        velocity_range: 0,
        expression: None,
    }
}

/// A clip of `length` beats that loops over its whole length, or plays once.
pub(super) fn clip(content: u32, length: f64, looping: bool) -> Clip {
    Clip {
        id: Default::default(),
        content: ContentId(content),
        start: 0.0,
        length,
        offset: 0.0,
        loop_range: looping.then_some(LoopRange { start: 0.0, end: length }),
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

pub(super) fn notes(id: u32, notes: Vec<Note>) -> ClipContent {
    ClipContent {
        linked: false,
        id: ContentId(id),
        name: format!("c{id}"),
        length: 4.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into(),
        extensions: Extensions::default(),
        scale: None,
    }
}

/// Tracks 1..=n with one launcher column each; `slots[column][scene]`.
pub(super) fn project(contents: Vec<ClipContent>, slots: Vec<Vec<Slot>>) -> Project {
    let n = u32::try_from(slots.len()).unwrap();
    let scenes = slots.iter().map(Vec::len).max().unwrap_or(0);
    Project {
        tracks: (1..=n)
            .map(|i| Track {
                folder: false,
                crossfade_assign: Default::default(),
                frozen: false,
                bus: false,
                among_tracks: false,
                id: TrackId(i),
                name: format!("T{i}"),
                color: None,
                content: ContentKinds { notes: true, audio: true },
                channel: Some(ChannelId(i)),
                parent: None,
                midi_input: Default::default(),
                midi_output: Default::default(),
                audio_input: Default::default(),
                extensions: Extensions::default(),
            })
            .collect(),
        channels: (1..=n)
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
        contents,
        launcher: suhina_model::Launcher {
            scenes: vec![Scene::default(); scenes],
            columns: slots
                .into_iter()
                .zip(1..)
                .map(|(slots, track)| LauncherColumn { track: TrackId(track), slots })
                .collect(),
        },
        ..Project::default()
    }
}

pub(super) fn with(clip: Clip) -> Slot {
    Slot { clip: Some(clip), has_stop: true }
}

/// Frames where sound starts after more than 100 silent frames.
pub(super) fn onsets(out: &[f32]) -> Vec<usize> {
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

pub(super) fn assert_onsets(out: &[f32], expected: &[usize]) {
    let actual = onsets(out);
    assert_eq!(actual.len(), expected.len(), "onsets {actual:?}, expected {expected:?}");
    for (a, e) in actual.iter().zip(expected) {
        assert!(a.abs_diff(*e) <= 2, "onsets {actual:?}, expected {expected:?}");
    }
}

pub(super) fn render(project: &Project, commands: &[(f64, LaunchCommand)], seconds: f64) -> Vec<f32> {
    render_launches(project, &AudioPool::new(), SR, commands, seconds, suhina_device_registry::factory()).unwrap()
}

/// One column: scene 1 loops a note on every beat, scene 2 a note on every off-beat.
pub(super) fn two_loops() -> Project {
    project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![vec![with(clip(1, 1.0, true)), with(clip(2, 1.0, true))]],
    )
}

#[test]
fn nothing_plays_until_something_is_launched() {
    assert!(render(&two_loops(), &[], 2.0).iter().all(|s| *s == 0.0));
}

#[test]
fn a_muted_note_is_never_planned_by_the_launcher() {
    // A one-beat loop with a note on the beat and one off it. Muting the off-beat note leaves
    // half the notes sounding; the launcher never plans a voice for it.
    let with_offbeat_muted = || {
        let mut content = notes(1, vec![note(0.0, 60), note(0.5, 72)]);
        if let Some(LaneData::Notes(list)) = content.lanes.first_mut().map(|lane| &mut lane.data)
            && let Some(note) = list.get_mut(1)
        {
            note.muted = true;
        }
        project(vec![content], vec![vec![with(clip(1, 1.0, true))]])
    };
    let unmuted = || project(vec![notes(1, vec![note(0.0, 60), note(0.5, 72)])], vec![vec![with(clip(1, 1.0, true))]]);
    let launch = [(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 })];

    let heard = render(&unmuted(), &launch, 2.0);
    let quiet = render(&with_offbeat_muted(), &launch, 2.0);
    assert_onsets(
        &heard,
        &[0, BEAT / 2, BEAT, BEAT + BEAT / 2, 2 * BEAT, 2 * BEAT + BEAT / 2, 3 * BEAT, 3 * BEAT + BEAT / 2],
    );
    assert_onsets(&quiet, &[0, BEAT, 2 * BEAT, 3 * BEAT]);
    assert_eq!(onsets(&quiet).len() * 2, onsets(&heard).len());
}

#[test]
fn launching_while_stopped_starts_at_once_and_the_clip_loops() {
    let out = render(&two_loops(), &[(0.1, LaunchCommand::LaunchClip { column: 0, slot: 0 })], 2.1);
    let start = SR as usize / 10;
    assert_onsets(&out, &[start, start + BEAT, start + 2 * BEAT, start + 3 * BEAT]);
}

#[test]
fn a_launch_waits_for_the_next_bar_and_replaces_the_playing_clip() {
    let commands = [
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
        (0.3, LaunchCommand::LaunchClip { column: 0, slot: 1 }),
    ];
    let out = render(&two_loops(), &commands, 3.0);
    // Clip 1 on beats 0-3, then clip 2 from bar 2 on its off-beats.
    let off = BEAT / 2;
    assert_onsets(&out, &[0, BEAT, 2 * BEAT, 3 * BEAT, BAR + off, BAR + BEAT + off]);
}

#[test]
fn quantisation_can_be_a_note_value_or_off() {
    let mut commands = vec![
        (0.0, LaunchCommand::SetQuantization(Quantization::Beats(1.0))),
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
        (0.3, LaunchCommand::LaunchClip { column: 0, slot: 1 }),
    ];
    let out = render(&two_loops(), &commands, 1.5);
    // The second launch waits for beat 2 (0.5 s at 120 bpm) instead of the bar.
    assert_onsets(&out, &[0, BEAT + BEAT / 2, 2 * BEAT + BEAT / 2]);

    commands[0].1 = LaunchCommand::SetQuantization(Quantization::None);
    commands[2].0 = 0.1;
    let out = render(&two_loops(), &commands, 1.0);
    // Clip 2 starts at 0.1 s from its beginning: its off-beat note follows a quarter second later.
    let at = SR as usize / 10;
    assert_onsets(&out, &[0, at + BEAT / 2, at + BEAT + BEAT / 2]);
}

#[test]
fn the_bar_follows_the_time_signature() {
    let mut p = two_loops();
    p.transport.time_signature = TimeSignature { numerator: 3, denominator: 4 };
    let commands = [
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
        (0.3, LaunchCommand::LaunchClip { column: 0, slot: 1 }),
    ];
    let out = render(&p, &commands, 2.0);
    assert_onsets(&out, &[0, BEAT, 2 * BEAT, 3 * BEAT + BEAT / 2]);
}

#[test]
fn stops_are_quantised_and_transport_stop_is_immediate() {
    let out = render(
        &two_loops(),
        &[(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }), (0.3, LaunchCommand::StopColumn { column: 0 })],
        3.0,
    );
    assert_onsets(&out, &[0, BEAT, 2 * BEAT, 3 * BEAT]);

    let out = render(
        &two_loops(),
        &[(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }), (0.6, LaunchCommand::Stop)],
        3.0,
    );
    assert_onsets(&out, &[0, BEAT]);
    // Silent soon after the stop: only the 50 ms release tail is left.
    let after = (0.6 + 0.06) * f64::from(SR);
    assert!(out.iter().skip(after as usize * 2).all(|s| *s == 0.0));
}

#[test]
fn scenes_launch_their_row_and_stop_buttons_stop_columns() {
    // Column 1: scene 1 clip, scene 2 empty with a stop button.
    // Column 2: scene 1 clip, scene 2 empty without one, so it keeps playing.
    let p = project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![
            vec![with(clip(1, 1.0, true)), Slot { clip: None, has_stop: true }],
            vec![with(clip(2, 1.0, true)), Slot { clip: None, has_stop: false }],
        ],
    );
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::LaunchScene { scene: 0 });
    let monitor = renderer.monitor();
    assert!(monitor.running());
    let mut block = vec![0.0f32; 2 * 256];
    renderer.process(&mut block);
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
    assert_eq!(monitor.column(1).unwrap().playing, Some(0));

    renderer.handle(LaunchCommand::LaunchScene { scene: 1 });
    assert_eq!(monitor.column(0).unwrap().queued, Some(Queued::Stop));
    assert_eq!(monitor.column(1).unwrap().queued, None);
    let mut bar = vec![0.0f32; 2 * BAR];
    renderer.process(&mut bar);
    assert_eq!(monitor.column(0).unwrap().playing, None);
    assert_eq!(monitor.column(1).unwrap().playing, Some(0));
    assert!(monitor.column(0).unwrap().overrides_arrangement);
}

/// Stopping a scene stops every track whose slot in the row has a clip, at the next
/// quantisation point; a track whose slot in the row is empty keeps playing, and a row
/// without clips stops nothing.
#[test]
fn stopping_a_scene_stops_its_rows_clips_and_leaves_the_empty_slots_tracks() {
    // Column 1: scene 1 clip, scene 2 empty with a stop button.
    // Column 2: scene 1 clip, scene 2 empty without one, so it keeps playing.
    let p = project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![
            vec![with(clip(1, 1.0, true)), Slot { clip: None, has_stop: true }],
            vec![with(clip(2, 1.0, true)), Slot { clip: None, has_stop: false }],
        ],
    );
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::LaunchScene { scene: 0 });
    let mut block = vec![0.0f32; 2 * 256];
    renderer.process(&mut block);
    let monitor = renderer.monitor();
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
    assert_eq!(monitor.column(1).unwrap().playing, Some(0));

    renderer.handle(LaunchCommand::StopScene { scene: 0 });
    assert_eq!(monitor.column(0).unwrap().queued, Some(Queued::Stop));
    assert_eq!(monitor.column(1).unwrap().queued, Some(Queued::Stop));
    let mut bar = vec![0.0f32; 2 * BAR];
    renderer.process(&mut bar);
    assert_eq!(monitor.column(0).unwrap().playing, None);
    assert_eq!(monitor.column(1).unwrap().playing, None);
    // Scene 2's row has no clips: stopping it touches nothing.
    renderer.handle(LaunchCommand::StopScene { scene: 1 });
    assert_eq!(monitor.column(0).unwrap().queued, None);
    assert_eq!(monitor.column(1).unwrap().queued, None);
}

/// A slot whose clip is deactivated does nothing when launched, alone or in a scene: the
/// column playing keeps playing, where an empty slot's stop button would stop it (#154).
#[test]
fn a_deactivated_clip_neither_plays_nor_stops_its_column() {
    let off = Clip { enabled: false, ..clip(2, 1.0, true) };
    let p = project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![vec![with(clip(1, 1.0, true)), with(off)]],
    );
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::LaunchScene { scene: 0 });
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    renderer.handle(LaunchCommand::LaunchScene { scene: 1 });
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 1 });
    let monitor = renderer.monitor();
    assert_eq!(monitor.column(0).unwrap().queued, None);
    let mut out = vec![0.0f32; 2 * 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
    assert_onsets(&out, &(0..8).map(|b| b * BEAT).collect::<Vec<_>>());
}

/// A launched note with a NaN velocity is silent instead of making the mix NaN (#161).
#[test]
fn a_nan_velocity_note_leaves_the_launcher_finite() {
    let bad = Note { velocity: f32::NAN, ..note(0.0, 60) };
    let p = project(vec![notes(1, vec![bad, note(0.5, 72)])], vec![vec![with(clip(1, 1.0, true))]]);
    let out = render(&p, &[(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 })], 1.0);
    assert!(out.iter().all(|s| s.is_finite()));
    assert_onsets(&out, &[BEAT / 2, BEAT + BEAT / 2]);
}

/// A launched clip whose offset is past its loop end starts at the loop start (#166).
#[test]
fn a_launched_offset_past_the_loop_end_starts_at_the_loop_start() {
    let late = Clip { offset: 1.75, ..clip(1, 1.0, true) };
    let p = project(vec![notes(1, vec![note(0.0, 60), note(0.5, 72)])], vec![vec![with(late)]]);
    let out = render(&p, &[(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 })], 1.0);
    assert_onsets(&out, &[0, BEAT / 2, BEAT, BEAT + BEAT / 2]);
}

#[test]
fn a_scene_tempo_changes_the_tempo_at_the_launch() {
    let mut p = two_loops();
    p.launcher.scenes[1].tempo_bpm = Some(60.0);
    let commands = [(0.0, LaunchCommand::LaunchScene { scene: 0 }), (0.3, LaunchCommand::LaunchScene { scene: 1 })];
    let out = render(&p, &commands, 5.0);
    // From bar 2 a beat lasts a second: off-beats at 2.5 s and 3.5 s.
    let second = SR as usize;
    let off = second / 2;
    assert_onsets(&out, &[0, BEAT, 2 * BEAT, 3 * BEAT, BAR + off, BAR + second + off, BAR + 2 * second + off]);
}

#[test]
fn a_clip_without_a_loop_plays_once_and_the_column_stops() {
    let p = project(vec![notes(1, vec![note(0.0, 60), note(1.0, 64)])], vec![vec![with(clip(1, 2.0, false))]]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.monitor();
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    let mut out = vec![0.0f32; 2 * 3 * BEAT];
    renderer.process(&mut out);
    assert_onsets(&out, &[0, BEAT]);
    assert_eq!(monitor.column(0).unwrap().playing, None);
    // The transport keeps running.
    assert!(monitor.running());
}

#[test]
fn notes_are_cut_at_the_loop_end() {
    let long = Note { duration: 4.0, ..note(0.0, 60) };
    let p = project(vec![notes(1, vec![long])], vec![vec![with(clip(1, 1.0, true))]]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    let mut out = vec![0.0f32; 2 * (BEAT + 100)];
    renderer.process(&mut out);
    // Two voices: the first pass releasing and the second pass sounding.
    let sounding = renderer.voices.iter().filter(|v| v.active).count();
    assert_eq!(sounding, 2);
    assert!(renderer.voices.iter().filter(|v| v.active).any(|v| v.end <= BEAT as u64 + 1));
}

#[test]
fn a_launched_clip_takes_its_track_over_from_the_arrangement() {
    let mut p = two_loops();
    let looped = Clip { length: 32.0, ..clip(1, 1.0, true) };
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![looped],
    });
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    // The arrangement plays every beat of bar 1, then the off-beat clip takes over at bar 2.
    let mut out = vec![0.0f32; 2 * (BAR + 2 * BEAT)];
    let (first, rest) = out.split_at_mut(2 * (BEAT / 4));
    renderer.process(first);
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 1 });
    renderer.process(rest);
    let off = BEAT / 2;
    assert_onsets(&out, &[0, BEAT, 2 * BEAT, 3 * BEAT, BAR + off, BAR + BEAT + off]);

    // Stopping the clip (at the next bar) leaves the track silent until it goes back to the
    // arrangement.
    renderer.handle(LaunchCommand::StopColumn { column: 0 });
    let mut out = vec![0.0f32; 2 * 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(onsets(&out).len(), 2, "{:?}", onsets(&out));
    renderer.handle(LaunchCommand::BackToArrangement);
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(onsets(&out).len(), 4);
}

/// Back to arrangement while a launched clip plays stops that clip, so the track plays its
/// arrangement alone rather than both at once (#153).
#[test]
fn back_to_arrangement_stops_the_launched_clip() {
    let mut p = two_loops();
    let looped = Clip { length: 32.0, ..clip(1, 1.0, true) };
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![looped],
    });
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut out = vec![0.0f32; 2 * (BAR + BEAT)];
    let (first, rest) = out.split_at_mut(2 * (BEAT / 4));
    renderer.process(first);
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 1 });
    renderer.process(rest);
    renderer.handle(LaunchCommand::BackToArrangement);
    let status = renderer.monitor().column(0).unwrap();
    assert_eq!((status.playing, status.queued, status.overrides_arrangement), (None, None, false));
    // Only the arrangement's on-beat notes sound from here, none of the clip's off-beats.
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    let found = onsets(&out);
    assert!(found.len() >= 3, "{found:?}");
    for onset in &found {
        let from_beat = (onset + BEAT / 2) % BEAT;
        assert!(from_beat.abs_diff(BEAT / 2) <= 2, "an off-beat onset at {onset}: {found:?}");
    }
}

/// A track recording into the arrangement does not play its arrangement clips meanwhile, so an
/// old clip under the take is not heard; it plays again when the recording ends, and a stop ends
/// it too. The launcher's own override is untouched.
#[test]
fn a_track_recording_into_the_arrangement_does_not_play_its_arrangement() {
    let mut p = two_loops();
    let looped = Clip { length: 32.0, ..clip(1, 1.0, true) };
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![looped],
    });
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&AudioPool::new(), suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).len() >= 3, "the arrangement plays: {:?}", onsets(&out));

    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: true });
    let status = renderer.monitor().column(0).unwrap();
    assert!(!status.overrides_arrangement, "no launched clip takes over");
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(onsets(&out), Vec::<usize>::new(), "silent while it records");

    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: false });
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).len() >= 3, "it plays again: {:?}", onsets(&out));

    // An out-of-range column is ignored; a stop ends a recording.
    renderer.handle(LaunchCommand::RecordArrangement { column: 99, on: true });
    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: true });
    renderer.handle(LaunchCommand::Stop);
    renderer.handle(LaunchCommand::Play);
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(!onsets(&out).is_empty(), "a stop ended the recording: {:?}", onsets(&out));
}

/// Two tracks, each with a one-beat loop in its slot and in the arrangement for 32 beats.
fn two_loops_in_the_arrangement() -> Project {
    let mut p = project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![vec![with(clip(1, 1.0, true))], vec![with(clip(2, 1.0, true))]],
    );
    for track in [1, 2] {
        p.arrangement.lanes.push(ArrangementLane {
            id: Default::default(),
            name: String::new(),
            track: Some(TrackId(track)),
            clips: vec![Clip { length: 32.0, ..clip(track, 1.0, true) }],
        });
    }
    p
}

/// A recording into the arrangement abandoned during its count-in, or one whose own end never
/// reached the engine, leaves the arrangement playing: a stop during the count-in ends it, and so
/// does the recorder turned off.
#[test]
fn an_abandoned_or_lost_arrangement_recording_leaves_the_arrangement_playing() {
    let p = two_loops_in_the_arrangement();
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: true });
    renderer.handle(LaunchCommand::CountIn { beats: 4.0, bar_beats: 4.0 });
    let mut out = vec![0.0f32; 2 * BEAT];
    renderer.process(&mut out);
    renderer.handle(LaunchCommand::Stop);
    renderer.handle(LaunchCommand::Play);
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).len() >= 3, "a stop in the count-in ended the recording: {:?}", onsets(&out));

    renderer.handle(LaunchCommand::SetRecording { on: true });
    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: true });
    renderer.handle(LaunchCommand::RecordArrangement { column: 1, on: true });
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(onsets(&out), Vec::<usize>::new(), "silent while both record");
    renderer.handle(LaunchCommand::SetRecording { on: false });
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).len() >= 3, "the recorder off ended both: {:?}", onsets(&out));
}

/// A track deleted before one that records into the arrangement does not hand its column's
/// state to the next track: the recording track stays silent and the other plays.
#[test]
fn an_arrangement_recording_follows_its_track_through_a_graph_swap() {
    let p = two_loops_in_the_arrangement();
    let mut without_first = p.clone();
    without_first.tracks.retain(|t| t.id != TrackId(1));
    without_first.channels.retain(|c| c.id != ChannelId(1));
    without_first.arrangement.lanes.retain(|l| l.track != Some(TrackId(1)));
    without_first.launcher.columns.retain(|c| c.track != TrackId(1));
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::Play).unwrap();
    // Track 1 records: track 2, left alone, plays on after track 1 is deleted.
    controller.send(LaunchCommand::RecordArrangement { column: 0, on: true }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    controller.update(&without_first).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    assert_eq!(controller.monitor().columns(), 1, "the swap took place");
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).len() >= 3, "track 2 plays: {:?}", onsets(&out));

    // Track 2 records: deleting track 1 before it keeps it silent.
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::Play).unwrap();
    controller.send(LaunchCommand::RecordArrangement { column: 1, on: true }).unwrap();
    renderer.process(&mut block);
    controller.update(&without_first).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    assert_eq!(controller.monitor().columns(), 1, "the swap took place");
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert_eq!(onsets(&out), Vec::<usize>::new(), "track 2 still records");
}

/// Moving a track keeps its column's playing clip and queued stop with its track, not with its
/// old column index.
#[test]
fn a_playing_clip_and_queued_stop_follow_their_track_through_a_reordered_swap() {
    let p = two_loops_in_the_arrangement();
    let mut moved = p.clone();
    moved.tracks.swap(0, 1);
    moved.channels.swap(0, 1);
    moved.launcher.columns.swap(0, 1);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    assert_eq!(controller.monitor().column(0).and_then(|c| c.playing), Some(0));
    controller.send(LaunchCommand::StopColumn { column: 0 }).unwrap();
    renderer.process(&mut block);
    assert_eq!(controller.monitor().column(0).and_then(|c| c.queued), Some(Queued::Stop));
    // Before the swap the monitor still reports the old graph's order, with each column's
    // track identity and status together.
    let before = controller.monitor().snapshot().expect("a completed snapshot");
    assert_eq!(before.iter().map(|column| column.track).collect::<Vec<_>>(), [TrackId(1), TrackId(2)]);
    let track1 = controller.monitor().track_status(TrackId(1)).unwrap();
    assert_eq!((track1.status.playing, track1.status.queued), (Some(0), Some(Queued::Stop)));
    assert_eq!(controller.monitor().track_status(TrackId(2)).unwrap().status.playing, None);
    controller.update(&moved).unwrap();
    for _ in 0..16 {
        renderer.process(&mut block);
    }
    let status = controller.monitor().column(1).expect("track 1's new column");
    assert_eq!((status.playing, status.queued), (Some(0), Some(Queued::Stop)));
    assert_eq!(controller.monitor().column(0).and_then(|c| c.playing), None, "track 2's column stays empty");
    assert_eq!(controller.monitor().column(0).and_then(|c| c.queued), None, "track 2 has no queued stop");
    let after = controller.monitor().snapshot().expect("a completed snapshot");
    assert_eq!(after.iter().map(|column| column.track).collect::<Vec<_>>(), [TrackId(2), TrackId(1)]);
    let track1 = controller.monitor().track_status(TrackId(1)).unwrap();
    assert_eq!((track1.status.playing, track1.status.queued), (Some(0), Some(Queued::Stop)));
    assert_eq!(controller.monitor().track_status(TrackId(2)).unwrap().status.playing, None);
}

/// A launch queued before a track move reaches the engine is still for its track, not the
/// column that held it before the move: the graph swap takes over before the queued command
/// runs on the next block.
#[test]
fn a_queued_launch_follows_its_track_across_a_reordered_swap() {
    let p = two_loops_in_the_arrangement();
    let mut moved = p.clone();
    moved.tracks.swap(0, 1);
    moved.channels.swap(0, 1);
    moved.launcher.columns.swap(0, 1);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::LaunchClipOnTrack { track: TrackId(1), slot: 0 }).unwrap();
    controller.update(&moved).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    assert_eq!(controller.monitor().column(1).and_then(|c| c.playing), Some(0), "track 1 plays from its new column");
    assert_eq!(controller.monitor().column(0).and_then(|c| c.playing), None, "track 2's column stays empty");
}

/// A stop queued by track before a swap that moves the track reaches that track after the swap.
#[test]
fn a_queued_stop_follows_its_track_across_a_reordered_swap() {
    let p = two_loops_in_the_arrangement();
    let mut moved = p.clone();
    moved.tracks.swap(0, 1);
    moved.channels.swap(0, 1);
    moved.launcher.columns.swap(0, 1);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::LaunchClipOnTrack { track: TrackId(1), slot: 0 }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    controller.send(LaunchCommand::StopTrack { track: TrackId(1) }).unwrap();
    controller.update(&moved).unwrap();
    for _ in 0..64 {
        renderer.process(&mut block);
    }
    let status = controller.monitor().column(1).expect("track 1's new column");
    assert_eq!(status.queued, Some(Queued::Stop), "track 1's stop is queued on its new column");
    assert_eq!(controller.monitor().column(0).and_then(|c| c.queued), None, "track 2 has no queued stop");
}

/// A track that plays a launched clip when its recording into the arrangement starts keeps that
/// clip's sounding notes: only the arrangement's are released.
#[test]
fn an_arrangement_recording_keeps_a_launched_clips_notes() {
    let long = notes(1, vec![Note { duration: 4.0, ..note(0.0, 60) }]);
    let p = project(vec![long], vec![vec![with(clip(1, 4.0, true))]]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::Play);
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    let mut out = vec![0.0f32; 2 * BEAT];
    renderer.process(&mut out);
    assert!(!onsets(&out).is_empty(), "the launched note sounds");
    renderer.handle(LaunchCommand::RecordArrangement { column: 0, on: true });
    let mut out = vec![0.0f32; 2 * (BEAT / 2)];
    renderer.process(&mut out);
    let tail = &out[out.len() - 200..];
    assert!(tail.iter().any(|s| s.abs() > 1e-6), "the launched note sounds on");
}

/// A clip resumed on a new renderer from what the monitor reports plays on exactly where
/// the old one was, and the play start marker stays (#178).
#[test]
fn a_resumed_clip_plays_on_where_it_was() {
    const BLOCK: usize = 512;
    let p = project(
        vec![notes(1, vec![note(0.0, 60), note(1.0, 62), note(2.0, 64), note(3.0, 65)])],
        vec![vec![with(clip(1, 4.0, true))]],
    );
    let blocks = 9 * BEAT / BLOCK;
    let start = |renderer: &mut Renderer| {
        renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
        renderer.handle(LaunchCommand::Play);
        renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    };
    let mut reference = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    start(&mut reference);
    let mut expected = vec![0.0f32; 2 * BLOCK * blocks];
    for block in expected.chunks_mut(2 * BLOCK) {
        reference.process(block);
    }

    // The old renderer plays 5.3 beats from the marker, the clip launched at the next bar
    // (beat 4).
    let mut old = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    start(&mut old);
    let split = 53 * BEAT / 10 / BLOCK;
    let mut out = vec![0.0f32; 2 * BLOCK * blocks];
    for block in out.chunks_mut(2 * BLOCK).take(split) {
        old.process(block);
    }
    let monitor = old.monitor();
    let (beat, marker) = (monitor.beat(), monitor.start_beat());
    let elapsed = monitor.elapsed_beats(0).unwrap();
    assert!(elapsed > 2.0 && elapsed < 2.5, "{elapsed}");
    assert_eq!(marker, 1.0);

    // The monitor's numbers are the last block's start: the new renderer plays from there.
    let mut new = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    for command in [
        LaunchCommand::SetPosition { beat: marker },
        LaunchCommand::Play,
        LaunchCommand::Locate { beat },
        LaunchCommand::ResumeColumn { column: 0, slot: Some(0), elapsed_beats: elapsed },
    ] {
        new.handle(command);
    }
    for block in out.chunks_mut(2 * BLOCK).skip(split - 1) {
        new.process(block);
    }
    let expected_onsets = onsets(&expected);
    assert_eq!(expected_onsets.len(), 6, "{expected_onsets:?}");
    assert_onsets(&out, &expected_onsets);
    let monitor = new.monitor();
    assert_eq!(monitor.start_beat(), 1.0, "the marker stays");
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
    let status = monitor.column(0).unwrap();
    assert!(status.overrides_arrangement);
    // Stopping goes back to the marker, not to where the new renderer started.
    new.handle(LaunchCommand::Stop);
    assert_eq!(new.monitor().beat(), 1.0);
}

#[test]
fn locate_moves_the_playhead_but_not_the_marker() {
    let mut renderer =
        Renderer::stopped(&two_loops(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::SetPosition { beat: 2.0 });
    // Stopped: the playhead is at the marker, and stays there.
    renderer.handle(LaunchCommand::Locate { beat: 8.0 });
    assert_eq!(renderer.monitor().beat(), 2.0);
    renderer.handle(LaunchCommand::Play);
    renderer.handle(LaunchCommand::Locate { beat: 8.0 });
    renderer.handle(LaunchCommand::Locate { beat: f64::NAN });
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    let monitor = renderer.monitor();
    assert!((8.0..8.1).contains(&monitor.beat()), "{}", monitor.beat());
    assert_eq!(monitor.start_beat(), 2.0);
    assert_eq!(monitor.elapsed_beats(0), None, "nothing plays");
}

#[test]
fn a_column_resumes_without_a_clip_and_the_tempo_carries_over() {
    let mut p = two_loops();
    let looped = Clip { length: 32.0, ..clip(1, 1.0, true) };
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![looped],
    });
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    // Stopped: ignored.
    renderer.handle(LaunchCommand::ResumeColumn { column: 0, slot: None, elapsed_beats: 0.0 });
    assert!(!renderer.monitor().column(0).unwrap().overrides_arrangement);
    renderer.handle(LaunchCommand::Play);
    for hostile in [
        LaunchCommand::ResumeColumn { column: 9, slot: None, elapsed_beats: 0.0 },
        LaunchCommand::ResumeColumn { column: 0, slot: Some(7), elapsed_beats: 1.0 },
        LaunchCommand::SetLaunchTempo { bpm: f64::NAN },
        LaunchCommand::SetLaunchTempo { bpm: 0.0 },
    ] {
        renderer.handle(hostile);
    }
    assert!(!renderer.monitor().column(0).unwrap().overrides_arrangement);
    assert_eq!(renderer.monitor().tempo_bpm(), 120.0);
    renderer.handle(LaunchCommand::ResumeColumn { column: 0, slot: None, elapsed_beats: f64::INFINITY });
    renderer.handle(LaunchCommand::SetLaunchTempo { bpm: 90.0 });
    let status = renderer.monitor().column(0).unwrap();
    assert_eq!((status.playing, status.overrides_arrangement), (None, true));
    // The track's arrangement stays silent, as after a stop of its launched clip.
    let mut out = vec![0.0f32; 2 * BAR];
    renderer.process(&mut out);
    assert!(onsets(&out).is_empty(), "{:?}", onsets(&out));
    assert_eq!(renderer.monitor().tempo_bpm(), 90.0);
}

#[test]
fn commands_from_a_controller_take_the_same_path() {
    let p = two_loops();
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap();
    let mut out = vec![0.0f32; 2 * 2 * BEAT];
    for block in out.chunks_mut(2 * 128) {
        renderer.process(block);
    }
    assert_onsets(&out, &[0, BEAT]);
    let monitor = controller.monitor();
    assert!(monitor.running());
    assert!((monitor.beat() - 2.0).abs() < 0.01, "{}", monitor.beat());
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
}

/// A track added while the engine plays reports its column: the monitor other threads hold
/// is the first graph's, and it must grow with the grid (#155).
#[test]
fn a_column_added_while_playing_reports_its_state() {
    let p = two_loops();
    let mut grown = p.clone();
    let mut more = project(
        vec![notes(1, vec![note(0.0, 60)]), notes(2, vec![note(0.5, 72)])],
        vec![
            vec![with(clip(1, 1.0, true)), with(clip(2, 1.0, true))],
            vec![with(clip(1, 1.0, true)), with(clip(2, 1.0, true))],
        ],
    );
    std::mem::swap(&mut grown.tracks, &mut more.tracks);
    std::mem::swap(&mut grown.channels, &mut more.channels);
    std::mem::swap(&mut grown.launcher, &mut more.launcher);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    assert_eq!(controller.monitor().columns(), 1);
    controller.update(&grown).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    controller.send(LaunchCommand::LaunchClip { column: 1, slot: 1 }).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    let monitor = controller.monitor();
    assert_eq!(monitor.columns(), 2);
    assert_eq!(monitor.column(0).unwrap().playing, Some(0));
    assert_eq!(monitor.column(1).unwrap().playing, Some(1));
    assert_eq!(monitor.column(2), None);
}

#[test]
fn a_bar_before_where_a_scene_set_the_bars_starts_before_the_playhead() {
    // Off the map (a scene's time signature), bars count from beat 8; a locate back to beat
    // 5 is in the bar from beat 4, not at beat 8 after the playhead.
    let p = project(Vec::new(), vec![Vec::new()]);
    let map = Arc::new(p.transport.tempo_map(f64::from(SR)));
    let mut launcher = super::ClipLauncher::new(&p, &AudioPool::new(), SR, &[], map);
    launcher.bars.follows_map = false;
    launcher.bars.bar_beats = 4.0;
    launcher.bars.bar_origin = 8.0;
    launcher.bars.bars_before = 2.0;
    launcher.beat = 5.0;
    let (bar, start, _) = launcher.bar();
    assert_eq!((bar, start), (1, 4.0));
    launcher.beat = 9.0;
    assert_eq!(launcher.bar().0, 2);
    assert_eq!(launcher.bar().1, 8.0);
}

#[test]
fn launched_audio_loops_from_its_start_marker() {
    // A one-second ramp: the sample value tells the file position in seconds.
    let samples = (0..SR).map(|i| i as f32 / SR as f32).collect();
    let mut audio = AudioPool::new();
    audio.files.insert("ramp.wav".into(), Arc::new(AudioData { sample_rate: SR, channels: 1, samples }));
    // Warped at the file's own speed, so it is read directly rather than stretched.
    let region = AudioRegion {
        file: "ramp.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(1),
        duration_seconds: Some(1.0),
        stream: None,
    };
    let region_audio = ClipAudio {
        warped: true,
        stretch: StretchMode::Smooth,
        warp_markers: vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 2.0, audio_time: 1.0 }],
        gain: 1.0,
        transpose: 0.0,
        ..ClipAudio::default()
    };
    let content = ClipContent {
        linked: false,
        id: ContentId(1),
        name: "ramp".into(),
        length: 2.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        extensions: Extensions::default(),
        scale: None,
    };
    // Loop beats 0..1 (0..0.5 s of the file), starting at beat 0.5.
    let c = Clip { offset: 0.5, audio: region_audio, ..clip(1, 1.0, true) };
    let p = project(vec![content], vec![vec![with(c)]]);
    let launch = [(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 })];
    let out = render_launches(&p, &audio, SR, &launch, 1.0, suhina_device_registry::factory()).unwrap();
    // A centered track at unity gain: the left sample is the ramp value.
    let left = |frame: usize| out[2 * frame];
    assert!((left(BEAT / 4) - 0.375).abs() < 0.01, "{}", left(BEAT / 4));
    // After half a beat the loop wraps to its start.
    assert!((left(BEAT / 2 + BEAT / 4) - 0.125).abs() < 0.01, "{}", left(BEAT / 2 + BEAT / 4));
    assert!((left(BEAT + BEAT / 2 + BEAT / 4) - 0.125).abs() < 0.01);
}

#[test]
fn a_launched_clip_s_plan_leaves_its_stretcher_to_the_stretch_thread() {
    // Stretched to 1.5 times its length, so it needs a stretcher. A graph build makes the
    // plan without one: the preparer builds it on the stretch thread (`prepare`), never the
    // audio thread, and not at every graph build.
    let samples = (0..SR).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let mut audio = AudioPool::new();
    audio.files.insert("sine.wav".into(), Arc::new(AudioData { sample_rate: SR, channels: 1, samples }));
    let region = AudioRegion {
        file: "sine.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(1),
        duration_seconds: Some(1.0),
        stream: None,
    };
    let region_audio = ClipAudio {
        warped: true,
        stretch: StretchMode::Smooth,
        warp_markers: vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 3.0, audio_time: 1.0 }],
        gain: 1.0,
        transpose: 0.0,
        ..ClipAudio::default()
    };
    let content = ClipContent {
        linked: false,
        id: ContentId(1),
        name: "sine".into(),
        length: 3.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        extensions: Extensions::default(),
        scale: None,
    };
    let c = Clip { audio: region_audio, ..clip(1, 3.0, true) };
    let p = project(vec![content], vec![vec![with(c.clone())]]);
    let Some(plan) = plan_clip(&p, &audio, &[], &c, p.tracks[0].id, BEAT as f64, SR) else { panic!("no plan") };
    let Some(voice) = plan.audio.first().and_then(|a| a.stretch.as_ref()) else { panic!("no stretch voice") };
    assert!(!voice.is_prepared());
}

#[test]
fn launched_unwarped_audio_loops_over_the_whole_file() {
    // A sample with no known tempo in a slot (`docs/spec/browser.md` › Warping): unwarped,
    // looping over its whole length. A 0.75 s ramp is 1.5 beats at 120 bpm, not a whole bar.
    let frames = SR as usize * 3 / 4;
    let samples = (0..frames).map(|i| i as f32 / SR as f32).collect();
    let mut audio = AudioPool::new();
    audio.files.insert("hit.wav".into(), Arc::new(AudioData { sample_rate: SR, channels: 1, samples }));
    let region = AudioRegion {
        file: "hit.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(1),
        duration_seconds: Some(0.75),
        stream: None,
    };
    let region_audio = ClipAudio {
        warped: false,
        stretch: StretchMode::default(),
        warp_markers: Default::default(),
        gain: 1.0,
        transpose: 0.0,
        ..ClipAudio::default()
    };
    let content = ClipContent {
        linked: false,
        id: ContentId(1),
        name: "hit".into(),
        length: 1.5,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        extensions: Extensions::default(),
        scale: None,
    };
    let launch = [(0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 })];
    let looping =
        project(vec![content.clone()], vec![vec![with(Clip { audio: region_audio.clone(), ..clip(1, 1.5, true) })]]);
    let out = render_launches(&looping, &audio, SR, &launch, 2.0, suhina_device_registry::factory()).unwrap();
    let left = |out: &[f32], seconds: f64| out[2 * (seconds * f64::from(SR)) as usize];
    assert!((left(&out, 0.25) - 0.25).abs() < 0.01, "{}", left(&out, 0.25));
    // Past the end of the file it starts again from its beginning, pass after pass.
    assert!((left(&out, 1.0) - 0.25).abs() < 0.01, "{}", left(&out, 1.0));
    assert!((left(&out, 1.85) - 0.35).abs() < 0.01, "{}", left(&out, 1.85));
    // With its loop off the same clip plays once and the column falls silent.
    let once = project(vec![content], vec![vec![with(Clip { audio: region_audio, ..clip(1, 1.5, false) })]]);
    let out = render_launches(&once, &audio, SR, &launch, 2.0, suhina_device_registry::factory()).unwrap();
    assert!((left(&out, 0.25) - 0.25).abs() < 0.01);
    assert!(out[2 * SR as usize..].iter().all(|s| *s == 0.0), "silent after the end");
}

/// A project whose only slot loops a 440 Hz sine warped to play at 0.9 times its speed.
fn stretched_sine() -> (Project, AudioPool) {
    let samples = (0..2 * SR as usize)
        .map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(SR)).sin() as f32 * 0.5)
        .collect();
    let mut audio = AudioPool::new();
    audio.files.insert("sine.wav".into(), Arc::new(AudioData { sample_rate: SR, channels: 1, samples }));
    let region = AudioRegion {
        file: "sine.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(1),
        duration_seconds: Some(2.0),
        stream: None,
    };
    let region_audio = ClipAudio {
        warped: true,
        stretch: StretchMode::Smooth,
        // Two beats (1 s at 120 bpm) play 0.9 s of the file.
        warp_markers: vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 2.0, audio_time: 0.9 }],
        gain: 1.0,
        transpose: 0.0,
        ..ClipAudio::default()
    };
    let content = ClipContent {
        linked: false,
        id: ContentId(1),
        name: "sine".into(),
        length: 2.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        extensions: Extensions::default(),
        scale: None,
    };
    (project(vec![content], vec![vec![with(Clip { audio: region_audio, ..clip(1, 2.0, true) })]]), audio)
}

/// Upward zero crossings per second in the left channel of `out[from..to]` (frames).
fn hz(out: &[f32], from: usize, to: usize) -> f64 {
    let left: Vec<f32> = out[2 * from..2 * to].iter().step_by(2).copied().collect();
    let crossings = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    crossings as f64 * f64::from(SR) / (to - from) as f64
}

#[test]
fn launched_warped_clips_are_stretched_and_keep_their_pitch() {
    let (p, audio) = stretched_sine();
    let launches = [
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
        (1.0, LaunchCommand::Stop),
        (1.5, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
    ];
    let out = render_launches(&p, &audio, SR, &launches, 2.5, suhina_device_registry::factory()).unwrap();
    // Read directly at 0.9 times its speed the sine would sound at 396 Hz.
    let first = hz(&out, SR as usize / 5, 4 * SR as usize / 5);
    assert!((first - 440.0).abs() < 8.0, "{first} Hz");
    // Relaunched after a stop, the rewound voice plays again from the start.
    let again = hz(&out, 17 * SR as usize / 10, 23 * SR as usize / 10);
    assert!((again - 440.0).abs() < 8.0, "{again} Hz");
    // Between the stop and the relaunch: silence once the fade is over.
    assert!(out[2 * (11 * SR as usize / 10)..2 * (14 * SR as usize / 10)].iter().all(|s| *s == 0.0));
}

#[test]
fn after_a_tempo_change_warped_clips_follow_by_re_pitching() {
    let (mut p, audio) = stretched_sine();
    p.launcher.scenes[0].tempo_bpm = Some(60.0);
    let launches = [(0.0, LaunchCommand::LaunchScene { scene: 0 })];
    let out = render_launches(&p, &audio, SR, &launches, 2.0, suhina_device_registry::factory()).unwrap();
    // At half the tempo the direct reader plays the file at 0.9 x 0.5 = 0.45 times its speed:
    // 198 Hz. (Keeping the pitch at another tempo needs
    // real-time retargeting: docs/spec/clip-launching.md › Tempo changes.)
    let pitch = hz(&out, SR as usize / 5, 9 * SR as usize / 5);
    assert!((pitch - 198.0).abs() < 6.0, "{pitch} Hz");
}

#[test]
fn stretched_arrangement_clips_rewind_with_the_transport_and_give_way_to_launches() {
    let (mut p, audio) = stretched_sine();
    let looped = p.launcher.columns[0].slots[0].clip.clone().unwrap();
    p.arrangement.lanes.push(ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![Clip { length: 16.0, ..looped }],
    });
    // A second scene with a silent clip, to take the track over without sound of its own.
    p.contents.push(notes(2, Vec::new()));
    p.launcher.scenes.push(Scene::default());
    p.launcher.columns[0].slots.push(with(clip(2, 1.0, true)));
    let mut renderer = Renderer::build(
        &p,
        RenderInputs::from_audio(&audio, suhina_device_registry::factory()),
        SR,
        RenderOptions::PLAYING,
    )
    .unwrap();
    let half = SR as usize / 2;
    let mut first = vec![0.0f32; 2 * half];
    renderer.process(&mut first);
    assert!((hz(&first, half / 4, half) - 440.0).abs() < 10.0);

    // Stop and play again: the stretched clip starts over, sample for sample.
    renderer.handle(LaunchCommand::Stop);
    let mut gap = vec![0.0f32; 2 * 4800];
    renderer.process(&mut gap);
    renderer.handle(LaunchCommand::Play);
    let mut again = vec![0.0f32; 2 * half];
    renderer.process(&mut again);
    let diff = first.iter().zip(&again).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(diff < 1e-4, "restart differs by {diff}");

    // Launching the silent clip at the next bar takes the track over: silence from there.
    renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 1 });
    let mut rest = vec![0.0f32; 2 * 2 * SR as usize];
    renderer.process(&mut rest);
    let bar = BAR - half;
    assert!(rest[..2 * (bar - 10)].iter().any(|s| s.abs() > 0.1));
    assert!(rest[2 * bar..].iter().all(|s| *s == 0.0), "the arrangement clip still sounds");
}

#[test]
fn hostile_commands_are_ignored() {
    let p = two_loops();
    let commands = [
        (f64::NAN, LaunchCommand::StopAll),
        (0.0, LaunchCommand::LaunchClip { column: 99, slot: 0 }),
        (0.0, LaunchCommand::LaunchClip { column: 0, slot: usize::MAX }),
        (0.0, LaunchCommand::LaunchScene { scene: 7 }),
        (0.0, LaunchCommand::StopColumn { column: usize::MAX }),
        (0.0, LaunchCommand::SetQuantization(Quantization::Beats(f64::NAN))),
        (0.1, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
    ];
    let out = render(&p, &commands, 0.5);
    assert_eq!(onsets(&out).len(), 1);
    assert!(render_launches(&p, &AudioPool::new(), SR, &[], f64::INFINITY, suhina_device_registry::factory()).is_err());
}

#[test]
fn a_scene_time_signature_changes_the_bar_at_the_launch() {
    let mut p = two_loops();
    p.launcher.scenes[1].time_signature = Some(TimeSignature { numerator: 3, denominator: 4 });
    // Scene 2 waits for bar 2 (beat 4) and switches to 3/4 there, so the launch of scene 1
    // at beat 4.4 waits for beat 7, one 3/4 bar later, not for beat 8.
    let commands = [
        (0.0, LaunchCommand::LaunchScene { scene: 0 }),
        (0.3, LaunchCommand::LaunchScene { scene: 1 }),
        (2.2, LaunchCommand::LaunchScene { scene: 0 }),
    ];
    let out = render(&p, &commands, 4.5);
    let off = BEAT / 2;
    assert_onsets(
        &out,
        &[0, BEAT, 2 * BEAT, 3 * BEAT, BAR + off, BAR + BEAT + off, BAR + 2 * BEAT + off, 7 * BEAT, 8 * BEAT],
    );
}

#[test]
fn a_clip_s_own_bar_quantisation_counts_bars_from_a_scene_time_signature() {
    let mut p = two_loops();
    p.launcher.scenes[1].time_signature = Some(TimeSignature { numerator: 3, denominator: 4 });
    if let Some(clip) = p.launcher.columns[0].slots[0].clip.as_mut() {
        clip.launch.quantization = LaunchQuantization::Bars(1);
    }
    // Scene 2 switches to 3/4 at beat 4. With the global quantisation a quarter note, the
    // first clip, quantised to a bar of its own, launched at beat 5.2 waits for the 3/4 bar
    // line at beat 7, not for beat 6 (a 3-beat grid from beat 0).
    let commands = [
        (0.0, LaunchCommand::LaunchScene { scene: 0 }),
        (0.3, LaunchCommand::LaunchScene { scene: 1 }),
        (2.2, LaunchCommand::SetQuantization(Quantization::Beats(1.0))),
        (2.6, LaunchCommand::LaunchClip { column: 0, slot: 0 }),
    ];
    let out = render(&p, &commands, 4.3);
    let off = BEAT / 2;
    assert_onsets(
        &out,
        &[0, BEAT, 2 * BEAT, 3 * BEAT, BAR + off, BAR + BEAT + off, BAR + 2 * BEAT + off, 7 * BEAT, 8 * BEAT],
    );
}

#[test]
fn the_meter_counts_bars_across_a_scene_time_signature() {
    let mut p = two_loops();
    p.launcher.scenes[1].time_signature = Some(TimeSignature { numerator: 3, denominator: 4 });
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let monitor = renderer.monitor();
    assert_eq!(monitor.meter(), PlayingMeter::default());
    renderer.handle(LaunchCommand::LaunchScene { scene: 1 });
    let mut out = vec![0.0f32; 2 * 5 * BEAT];
    renderer.process(&mut out);
    let meter = monitor.meter();
    let project = p.transport.meter();
    assert!(!meter.follows_map, "the scene's time signature takes the clock off the map");
    assert_eq!(meter.time_signature, TimeSignature { numerator: 3, denominator: 4 });
    assert_eq!((meter.origin, meter.bars_before), (0.0, 0.0));
    // Beat 5 is the second beat of bar 2 in 3/4.
    assert_eq!(meter.locate(5.0, &project), (2, 2.0));
    // A meter that changed at beat 6, after one 4/4 bar and half of another, counts both.
    let changed = PlayingMeter { origin: 6.0, bars_before: 2.0, ..meter };
    assert_eq!(changed.locate(6.0, &project), (3, 0.0));
    assert_eq!(changed.locate(10.0, &project), (4, 1.0));
    // Stopping keeps the time signature and counts bars from the start again.
    renderer.handle(LaunchCommand::Stop);
    renderer.process(&mut out[..2]);
    assert_eq!(monitor.meter().time_signature, TimeSignature { numerator: 3, denominator: 4 });
    // Starting again plays the project's bars: beat 5 is in bar 2 of 4/4.
    renderer.handle(LaunchCommand::Play);
    renderer.process(&mut out[..2]);
    let meter = monitor.meter();
    assert!(meter.follows_map);
    assert_eq!(meter.locate(5.0, &project), (2, 1.0));
}

#[test]
fn a_scene_shift_is_found_between_two_launchers() {
    let p = two_loops();
    let before = &p.launcher;
    let mut inserted = before.clone();
    inserted.scenes.insert(1, Scene { name: "New".into(), ..Scene::default() });
    for column in &mut inserted.columns {
        column.slots.insert(1, Slot { clip: None, has_stop: true });
    }
    assert_eq!(SceneShift::between(before, &inserted), Some(SceneShift::Inserted(1)));
    assert_eq!(SceneShift::between(&inserted, before), Some(SceneShift::Removed(1)));
    // A duplicate below its scene: the scene above keeps its index.
    let mut duplicated = before.clone();
    duplicated.scenes.insert(1, duplicated.scenes[0].clone());
    for column in &mut duplicated.columns {
        column.slots.insert(1, column.slots[0].clone());
    }
    assert_eq!(SceneShift::between(before, &duplicated), Some(SceneShift::Inserted(1)));
    // Anything else changed, or no scene count change: no shift.
    assert_eq!(SceneShift::between(before, before), None);
    let mut renamed = inserted.clone();
    renamed.scenes[0].name = "Other".into();
    assert_eq!(SceneShift::between(before, &renamed), None);
    assert_eq!(SceneShift::Removed(1).map(1), None);
    assert_eq!(SceneShift::Removed(1).map(2), Some(1));
    assert_eq!(SceneShift::Inserted(1).map(0), Some(0));
    assert_eq!(SceneShift::Inserted(1).map(usize::MAX), None);
}

/// A monitor whose column publication stays unfinished reports failure instead of returning a
/// partial or torn snapshot that output restoration could act on.
#[test]
fn a_monitor_snapshot_reports_failure_when_publication_stays_unfinished() {
    let monitor =
        LauncherMonitor::new(&[TrackId(1), TrackId(2)], 120.0, TimeSignature { numerator: 4, denominator: 4 });
    let stable = monitor.snapshot().expect("a completed publication");
    assert_eq!(stable.iter().map(|column| column.track).collect::<Vec<_>>(), [TrackId(1), TrackId(2)]);
    assert!(
        stable.iter().all(|column| {
            column.status == ColumnStatus { playing: None, queued: None, overrides_arrangement: false }
        })
    );
    // Hold the writer mid-publication (odd sequence) through every retry.
    monitor.columns_published.store(1, std::sync::atomic::Ordering::Release);
    assert_eq!(monitor.snapshot(), None, "an unfinished publication is reported as failure");
    assert_eq!(monitor.track_status(TrackId(1)), None, "a track lookup never reads a torn column");
    monitor.columns_published.store(2, std::sync::atomic::Ordering::Release);
    assert!(monitor.snapshot().is_some(), "a completed publication reads again");
}

/// A held gate clip follows its scene through an inserted scene: after the swap its release
/// names the new row and stops the clip that moved down.
#[test]
fn a_held_gate_clip_follows_its_scene_across_an_inserted_scene() {
    let mut p = two_loops();
    p.launcher.columns[0].slots[0].clip.as_mut().unwrap().launch.mode = LaunchMode::Gate;
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::SetQuantization(Quantization::None)).unwrap();
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    assert_eq!(controller.monitor().column(0).and_then(|c| c.playing), Some(0));

    let mut inserted = p.clone();
    inserted.launcher.scenes.insert(0, Scene { name: "New".into(), ..Scene::default() });
    for column in &mut inserted.launcher.columns {
        column.slots.insert(0, Slot { clip: None, has_stop: true });
    }
    let shift = SceneShift::between(&p.launcher, &inserted.launcher);
    assert_eq!(shift, Some(SceneShift::Inserted(0)));
    controller.update_with_scenes(&inserted, shift).unwrap();
    for _ in 0..16 {
        renderer.process(&mut block);
    }
    assert_eq!(controller.monitor().column(0).unwrap().playing, Some(1), "the held clip moved to row 1");
    controller.send(LaunchCommand::ReleaseClipOnTrack { track: TrackId(1), slot: 1 }).unwrap();
    renderer.process(&mut block);
    assert_eq!(controller.monitor().column(0).unwrap().playing, None, "release stops the moved clip");
}

/// A sounding implicit-tone voice follows its track's move, so Stop releases the moved track's
/// note instead of missing it because the voice kept its old column.
#[test]
fn stopping_a_moved_track_releases_its_sounding_sine_voice() {
    let long = notes(1, vec![Note { duration: 8.0, ..note(0.0, 60) }]);
    let p = project(vec![long], vec![vec![with(clip(1, 8.0, false))], vec![Slot { clip: None, has_stop: true }]]);
    let mut moved = p.clone();
    moved.tracks.swap(0, 1);
    moved.channels.swap(0, 1);
    moved.launcher.columns.swap(0, 1);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    controller.send(LaunchCommand::SetQuantization(Quantization::None)).unwrap();
    controller.send(LaunchCommand::LaunchClip { column: 0, slot: 0 }).unwrap();
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    controller.update(&moved).unwrap();
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    controller.send(LaunchCommand::StopTrack { track: TrackId(1) }).unwrap();
    let mut tail = vec![0.0f32; 2 * BEAT];
    renderer.process(&mut tail);
    let after_release = 2 * (BEAT / 2);
    assert!(
        tail[after_release..].iter().all(|s| s.abs() < 1e-6),
        "the moved track's voice was released: {:?}",
        tail[after_release..].iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
    );
}

/// A click in the track area while playing moves the play start marker and leaves playback
/// where it is; the next start begins at the marker (#657).
#[test]
fn set_start_moves_the_marker_but_not_playback() {
    let mut renderer =
        Renderer::stopped(&two_loops(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut block = vec![0.0f32; 2 * 512];
    renderer.process(&mut block);
    let before = renderer.monitor().beat();
    renderer.handle(LaunchCommand::SetStart { beat: 12.0 });
    renderer.process(&mut block);
    let monitor = renderer.monitor();
    assert!(monitor.beat() < 1.0 && monitor.beat() > before, "{}", monitor.beat());
    assert_eq!(monitor.start_beat(), 12.0);
    renderer.handle(LaunchCommand::Stop);
    assert_eq!(renderer.monitor().beat(), 12.0, "stopped at the marker");
    // Stopped, it moves the playhead with the marker, as SetPosition does.
    renderer.handle(LaunchCommand::SetStart { beat: 4.0 });
    assert_eq!(renderer.monitor().beat(), 4.0);
}

/// A seek on the playback strip while playing waits for the next bar of the global launch
/// quantisation (1 bar by default), shows as pending until then, and lands on it; a stop
/// cancels it, and with no quantisation it jumps at once (#657).
#[test]
fn a_jump_on_the_grid_waits_for_the_next_bar() {
    let mut renderer =
        Renderer::stopped(&two_loops(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut block = vec![0.0f32; 2 * 512];
    // Half a bar in (two beats at 120 BPM, a second).
    for _ in 0..(2 * BEAT / 512) {
        renderer.process(&mut block);
    }
    renderer.handle(LaunchCommand::JumpOnGrid { beat: 16.0 });
    renderer.process(&mut block);
    let monitor = renderer.monitor();
    assert_eq!(monitor.pending_jump(), Some(16.0));
    assert!(monitor.beat() < 4.0, "still playing on: {}", monitor.beat());
    // Past the bar line: playback is at the target, the marker with it, nothing pending.
    for _ in 0..(2 * BEAT / 512 + 2) {
        renderer.process(&mut block);
    }
    let monitor = renderer.monitor();
    assert_eq!(monitor.pending_jump(), None);
    assert!((16.0..16.5).contains(&monitor.beat()), "{}", monitor.beat());
    assert_eq!(monitor.start_beat(), 16.0);
    // A stop cancels one that waits.
    renderer.handle(LaunchCommand::JumpOnGrid { beat: 2.0 });
    renderer.process(&mut block);
    assert_eq!(renderer.monitor().pending_jump(), Some(2.0));
    renderer.handle(LaunchCommand::Stop);
    renderer.process(&mut block);
    assert_eq!(renderer.monitor().pending_jump(), None);
    // With no quantisation it jumps at once.
    renderer.handle(LaunchCommand::SetQuantization(Quantization::None));
    renderer.handle(LaunchCommand::Play);
    renderer.handle(LaunchCommand::JumpOnGrid { beat: 8.0 });
    renderer.process(&mut block);
    assert!((8.0..8.1).contains(&renderer.monitor().beat()), "{}", renderer.monitor().beat());
}

#[test]
fn reopening_during_stretch_preparation_resumes_at_the_playhead() {
    let mut renderer =
        Renderer::stopped(&two_loops(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    // Hold the real read-ahead worker so Play must wait, as on a reopened device.
    let _worker = renderer.graph.ahead.take_worker_unfilled().unwrap();
    renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
    renderer.handle(LaunchCommand::Play);
    assert!(renderer.transport.start_waiting.is_some());
    renderer.handle(LaunchCommand::Locate { beat: 8.0 });
    renderer.handle(LaunchCommand::ResumeColumn { column: 0, slot: Some(0), elapsed_beats: 2.0 });
    renderer.handle(LaunchCommand::SetLaunchTempo { bpm: 135.0 });
    // Exhaust the bounded preparation wait without relying on thread scheduling.
    renderer.wait_to_start(SR as u64);
    renderer.wait_to_start(0);
    assert!(renderer.transport.running);
    assert_eq!(renderer.graph.launcher.beat, 8.0, "resume must not go back to the marker");
    assert_eq!(renderer.transport.start_beat, 1.0, "the play start marker stays");
    assert_eq!(renderer.graph.launcher.tempo_bpm, 135.0, "a restored scene tempo stays");
    assert_eq!(renderer.graph.launcher.columns[0].playing.as_ref().map(|p| p.slot), Some(0));
}

#[test]
fn cancelling_a_restored_waiting_start_does_not_keep_the_resume_target() {
    let mut renderer =
        Renderer::stopped(&two_loops(), &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let _worker = renderer.graph.ahead.take_worker_unfilled().unwrap();
    renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
    renderer.handle(LaunchCommand::Play);
    renderer.handle(LaunchCommand::Locate { beat: 8.0 });
    renderer.handle(LaunchCommand::ResumeColumn { column: 0, slot: Some(0), elapsed_beats: 2.0 });
    renderer.handle(LaunchCommand::Stop);
    assert!(!renderer.transport.running);
    assert!(renderer.transport.start_waiting.is_none());
    assert_eq!(renderer.transport.start_beat, 1.0);
    renderer.handle(LaunchCommand::Play);
    renderer.wait_to_start(SR as u64);
    renderer.wait_to_start(0);
    assert_eq!(renderer.graph.launcher.beat, 1.0);
    assert!(renderer.graph.launcher.columns[0].playing.is_none());
}

/// A clip that resumes, or takes over a position with legato, counts the loop passes the
/// uninterrupted playback would have made, so its notes roll the same velocities (ADR 0037).
#[test]
fn a_resumed_clip_counts_the_loop_passes_already_played() {
    // Offset 0, loop 0 to 4: beat 8.5 is in the third pass.
    assert_eq!(super::loop_passes(0.0, Some((0.0, 4.0)), 8.5), 2);
    assert_eq!(super::loop_passes(0.0, Some((0.0, 4.0)), 3.9), 0);
    assert_eq!(super::loop_passes(0.0, Some((0.0, 4.0)), 4.0), 1);
    // A start marker before the loop: the first pass ends at the loop's end, 6 beats in.
    assert_eq!(super::loop_passes(2.0, Some((4.0, 8.0)), 6.0), 1);
    // No loop, or an empty one: one pass.
    assert_eq!(super::loop_passes(0.0, None, 100.0), 0);
    assert_eq!(super::loop_passes(0.0, Some((4.0, 4.0)), 100.0), 0);
    // A start marker past the loop turns into it at once, one pass, as a fresh launch counts:
    // loop 1 to 3, marker 7 plays from 1.
    assert_eq!(super::loop_passes(7.0, Some((1.0, 3.0)), 0.1), 1);
    assert_eq!(super::loop_passes(7.0, Some((1.0, 3.0)), 2.5), 2);
    // A loop vanishingly short for the time played: the count saturates, never wraps.
    assert_eq!(super::loop_passes(0.0, Some((0.0, 1e-20)), 1e6), u64::MAX);
}

/// A clip resumed after two loops rolls its notes' velocities as the uninterrupted playback does
/// (ADR 0037): the pass through the loop is part of the roll, so a resume that counted from 0
/// would play other velocities.
#[test]
fn a_resumed_clip_rolls_the_velocities_the_uninterrupted_playback_rolls() {
    let rolled = |time: f64, key: u8| Note { velocity: 0.5, velocity_range: 60, ..note(time, key) };
    resumed_rolls_as_uninterrupted(
        vec![rolled(0.0, 60), rolled(1.0, 62), rolled(2.0, 64), rolled(3.0, 65)],
        clip(1, 4.0, true),
    );
    // A start marker two loop lengths past the loop's end: the clip turns into the loop at once,
    // and a resume counts that pass as the launch did.
    let past = Clip { offset: 7.0, loop_range: Some(LoopRange { start: 1.0, end: 3.0 }), ..clip(1, 8.0, true) };
    resumed_rolls_as_uninterrupted(vec![rolled(1.0, 60), rolled(1.5, 62), rolled(2.0, 64), rolled(2.5, 65)], past);
}

/// Renders `clip` of `notes` uninterrupted, and again resumed in a new renderer more than two
/// loops in, and checks each note after the resume plays as loud as it did uninterrupted.
fn resumed_rolls_as_uninterrupted(notes_of_clip: Vec<Note>, clip: Clip) {
    const BLOCK: usize = 512;
    let p = suhina_test_support::ProjectBuilder::new()
        .midi_track(1, "T1")
        .notes(1, "c1", 8.0, notes_of_clip)
        .slot(1, 0, clip)
        .build();
    let blocks = 17 * BEAT / BLOCK;
    let start = |renderer: &mut Renderer| {
        renderer.handle(LaunchCommand::SetPosition { beat: 1.0 });
        renderer.handle(LaunchCommand::Play);
        renderer.handle(LaunchCommand::LaunchClip { column: 0, slot: 0 });
    };
    let mut reference = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    start(&mut reference);
    let mut expected = vec![0.0f32; 2 * BLOCK * blocks];
    for block in expected.chunks_mut(2 * BLOCK) {
        reference.process(block);
    }
    // The clip launches at beat 4; 14.3 beats of playback later it is more than two loops in.
    let mut old = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    start(&mut old);
    let split = 143 * BEAT / 10 / BLOCK;
    let mut out = vec![0.0f32; 2 * BLOCK * blocks];
    for block in out.chunks_mut(2 * BLOCK).take(split) {
        old.process(block);
    }
    let monitor = old.monitor();
    let (beat, marker) = (monitor.beat(), monitor.start_beat());
    let elapsed = monitor.elapsed_beats(0).unwrap();
    // Played from the marker at beat 1, the clip launched at beat 4: 11.3 beats in, its third pass.
    assert!(elapsed > 8.0 && elapsed < 12.0, "{elapsed}");
    let mut new = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    for command in [
        LaunchCommand::SetPosition { beat: marker },
        LaunchCommand::Play,
        LaunchCommand::Locate { beat },
        LaunchCommand::ResumeColumn { column: 0, slot: Some(0), elapsed_beats: elapsed },
    ] {
        new.handle(command);
    }
    for block in out.chunks_mut(2 * BLOCK).skip(split - 1) {
        new.process(block);
    }
    // Each note's loudness: the peak of its first quarter beat.
    let peak = |out: &[f32], frame: usize| {
        out.get(2 * frame..2 * (frame + BEAT / 4)).unwrap_or(&[]).iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    let resumed_from = split * BLOCK;
    let after: Vec<usize> = onsets(&expected).into_iter().filter(|at| *at > resumed_from + BEAT / 4).collect();
    assert!(after.len() >= 2, "notes after the resume: {after:?}");
    for at in &after {
        let (want, got) = (peak(&expected, *at), peak(&out, *at));
        assert!((want - got).abs() <= want * 1e-3, "at {at}: {got} played, {want} uninterrupted");
    }
    // The range is at work: the passes roll different loudnesses for the same note.
    let all: Vec<f32> = onsets(&expected).iter().map(|at| peak(&expected, *at)).collect();
    assert!(all.windows(2).any(|w| (w[0] - w[1]).abs() > 1e-3), "{all:?}");
}
