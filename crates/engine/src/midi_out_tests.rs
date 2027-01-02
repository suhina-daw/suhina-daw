// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A track's MIDI output (`docs/spec/midi-output.md`): the bytes, the routing to a port and to
//! another track, the timing from the block's frames, the cycle refusal and the channel filter.

use super::*;
use crate::midi_out::{channel_takes, decode, encode};
use suhina_device_api::NoteEvent;
use suhina_model::*;

const SR: u32 = 48_000;
/// The live clock as the first block starts, in microseconds.
const T0: u64 = 1_000_000;
const BLOCK: usize = 64;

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

fn track(i: u32) -> Track {
    Track {
        folder: false,
        crossfade_assign: Default::default(),
        id: TrackId(i),
        name: format!("T{i}"),
        color: None,
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(i)),
        parent: None,
        midi_input: Default::default(),
        midi_output: Default::default(),
        audio_input: Default::default(),
        frozen: false,
        bus: false,
        among_tracks: false,
        extensions: Extensions::default(),
    }
}

fn channel(i: u32) -> Channel {
    Channel {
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
    }
}

/// Tracks 1 to `tracks`, track 1 playing `notes` in a four-beat clip from beat 0.
fn project(notes: Vec<Note>, tracks: u32) -> Project {
    Project {
        tracks: (1..=tracks).map(track).collect(),
        channels: (1..=tracks).map(channel).collect(),
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length: 4.0,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "l".into(),
                track: Some(TrackId(1)),
                clips: vec![Clip {
                    id: Default::default(),
                    content: ContentId(1),
                    start: 0.0,
                    length: 4.0,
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
                }],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

fn to_port(project: &mut Project, track: u32, port: &str, channel: Option<u8>) {
    if let Some(t) = project.tracks.iter_mut().find(|t| t.id == TrackId(track)) {
        t.midi_output = MidiOutput { target: MidiTarget::Port(port.into()), channel };
    }
}

fn to_track(project: &mut Project, track: u32, to: u32, channel: Option<u8>) {
    if let Some(t) = project.tracks.iter_mut().find(|t| t.id == TrackId(track)) {
        t.midi_output = MidiOutput { target: MidiTarget::Track(TrackId(to)), channel };
    }
}

/// Plays `project` for `blocks` blocks with the live clock at [`T0`] as it starts, and gives
/// back every message the MIDI output queue got.
fn play(project: &Project, blocks: usize) -> Vec<MidiOutMessage> {
    let mut renderer = Renderer::stopped(project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut receiver = renderer.midi_out_receiver();
    renderer.set_live_clock(T0, 0);
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    let mut got = Vec::new();
    for _ in 0..blocks {
        renderer.process(&mut block);
        while let Some(message) = receiver.pop() {
            got.push(message);
        }
    }
    got
}

/// The frame a message's time falls on, counted from the first block.
fn frame(message: &MidiOutMessage) -> u64 {
    ((message.time - T0) as f64 * f64::from(SR) / 1e6).round() as u64
}

#[test]
fn events_become_midi_bytes_on_their_channel() {
    assert_eq!(encode(NoteEvent::On { key: 60, velocity: 1.0 }, 1), Some(([0x91, 60, 127], 3)));
    assert_eq!(encode(NoteEvent::On { key: 60, velocity: 0.0 }, 0), Some(([0x80, 60, 64], 3)));
    assert_eq!(encode(NoteEvent::Off { key: 61, velocity: 0.5 }, 15), Some(([0x8F, 61, 64], 3)));
    assert_eq!(encode(NoteEvent::Controller { number: 1, value: 1.0 }, 0), Some(([0xB0, 1, 127], 3)));
    assert_eq!(encode(NoteEvent::PitchBend(0.0), 0), Some(([0xE0, 0x00, 0x40], 3)));
    assert_eq!(encode(NoteEvent::Pressure(1.0), 2), Some(([0xD2, 127, 0], 2)));
    assert_eq!(encode(NoteEvent::AllNotesOff, 3), Some(([0xB3, 123, 0], 3)));
    assert_eq!(encode(NoteEvent::On { key: 200, velocity: 1.0 }, 0), None);
    assert_eq!(encode(NoteEvent::Scale(None), 0), None);
    for event in [
        NoteEvent::On { key: 60, velocity: 1.0 },
        NoteEvent::Off { key: 60, velocity: 0.0 },
        NoteEvent::PitchBend(0.0),
        NoteEvent::AllNotesOff,
    ] {
        let (bytes, _) = encode(event, 0).unwrap();
        assert_eq!(decode(bytes), Some(event));
    }
}

#[test]
fn clip_notes_go_to_the_port_at_their_frames() {
    let mut project = project(vec![note(0.0, 1.0, 60), note(0.5, 0.25, 64)], 1);
    to_port(&mut project, 1, "Synth", Some(2));
    let got = play(&project, 400);
    let port = port_id("Synth");
    assert!(got.iter().all(|m| m.port == port));
    let notes: Vec<_> = got.iter().map(|m| (m.data().to_vec(), frame(m))).collect();
    // 120 BPM at 48 kHz: a beat is 24 000 frames, wherever the blocks of 64 split them.
    assert_eq!(
        notes,
        vec![
            (vec![0x91, 60, 127], 0),
            (vec![0x91, 64, 127], 12_000),
            (vec![0x81, 64, 64], 18_000),
            (vec![0x81, 60, 64], 24_000),
        ]
    );
}

#[test]
fn a_track_without_an_output_sends_nothing() {
    let got = play(&project(vec![note(0.0, 1.0, 60)], 1), 50);
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn every_channel_goes_to_a_port_on_channel_one() {
    let mut project = project(vec![note(0.0, 0.1, 60)], 1);
    to_port(&mut project, 1, "P", None);
    let got = play(&project, 10);
    assert_eq!(got.first().map(|m| m.bytes[0]), Some(0x90));
}

#[test]
fn a_stop_releases_the_held_notes_and_sends_all_notes_off() {
    let mut project = project(vec![note(0.0, 4.0, 60)], 1);
    to_port(&mut project, 1, "P", Some(1));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut receiver = renderer.midi_out_receiver();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..10 {
        renderer.process(&mut block);
    }
    renderer.handle(LaunchCommand::Stop);
    renderer.process(&mut block);
    let mut got = Vec::new();
    while let Some(message) = receiver.pop() {
        got.push(message.data().to_vec());
    }
    assert_eq!(got.first(), Some(&vec![0x90, 60, 127]));
    assert!(got.contains(&vec![0x80, 60, 64]), "{got:?}");
    assert_eq!(got.last(), Some(&vec![0xB0, 123, 0]), "{got:?}");
}

#[test]
fn the_destination_input_channel_filters_routed_notes() {
    let heard = |sent: Option<u8>, listens: Option<u8>| {
        let mut project = project(vec![note(0.0, 0.1, 60)], 2);
        to_track(&mut project, 1, 2, sent);
        to_port(&mut project, 2, "P", Some(1));
        project.tracks[1].midi_input.channel = listens;
        !play(&project, 20).is_empty()
    };
    assert!(heard(Some(3), Some(3)));
    assert!(!heard(Some(3), Some(4)));
    assert!(heard(Some(3), None));
    assert!(heard(None, Some(4)));
    assert!(channel_takes(None, Some(2)) && channel_takes(Some(2), None) && !channel_takes(Some(1), Some(2)));
}

#[test]
fn a_route_back_to_the_source_is_refused() {
    let mut project = project(vec![note(0.0, 0.5, 60)], 3);
    to_track(&mut project, 1, 2, None);
    to_track(&mut project, 2, 1, None);
    assert!(project.midi_route_cycles(TrackId(2), TrackId(1)));
    assert!(project.validate().unwrap_err().iter().any(|e| matches!(e, ValidationError::BadMidiOutput(_))));
    assert!(crate::midi_out::target_of(&project, TrackId(1)).is_none());
    assert!(crate::midi_out::target_of(&project, TrackId(2)).is_none());
    // A chain through a third track is a loop too; a track to itself is one.
    to_track(&mut project, 2, 3, None);
    assert!(project.midi_route_cycles(TrackId(3), TrackId(1)));
    assert!(project.midi_route_cycles(TrackId(3), TrackId(2)));
    assert!(!project.midi_route_cycles(TrackId(1), TrackId(3)));
    assert!(project.midi_route_cycles(TrackId(1), TrackId(1)));
    assert!(
        project.validate().err().unwrap_or_default().iter().all(|e| !matches!(e, ValidationError::BadMidiOutput(_)))
    );
}

#[test]
fn a_changed_output_sends_all_notes_off_to_where_it_went() {
    let mut project = project(vec![note(0.0, 4.0, 60)], 1);
    to_port(&mut project, 1, "Old", Some(1));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut receiver = controller.take_midi_out().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    to_port(&mut project, 1, "New", Some(1));
    controller.update(&project).unwrap();
    // The swap is due about a tenth of a second ahead.
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).collect();
    let old = port_id("Old");
    assert!(got.iter().any(|m| m.port == old && m.data() == [0xB0, 123, 0]), "{got:?}");
}

#[test]
fn notes_played_through_a_monitored_track_go_out_too() {
    let mut project = project(Vec::new(), 1);
    to_port(&mut project, 1, "P", Some(1));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut live = controller.take_live_input().unwrap();
    let mut receiver = controller.take_midi_out().unwrap();
    controller
        .send(LaunchCommand::SetMidiInput {
            track: TrackId(1),
            armed: false,
            monitoring: true,
            input: Default::default(),
        })
        .unwrap();
    let mut block = [0.0; BLOCK * 2];
    renderer.process(&mut block);
    live.send(LiveEvent::NoteOn { key: 62, velocity: 1.0 });
    live.send(LiveEvent::PitchBend(0.0));
    renderer.process(&mut block);
    live.send(LiveEvent::NoteOff { key: 62 });
    renderer.process(&mut block);
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).map(|m| m.data().to_vec()).collect();
    assert_eq!(got, vec![vec![0x90, 62, 127], vec![0xE0, 0x00, 0x40], vec![0x80, 62, 64]]);
}

/// Adds a lane for `track` playing `notes` in a four-beat clip from beat 0.
fn add_clip(project: &mut Project, track: u32, notes: Vec<Note>) {
    let content = ContentId(100 + track);
    let mut clip_content = project.contents[0].clone();
    clip_content.id = content;
    clip_content.lanes = vec![ContentLane { target: None, data: LaneData::Notes(notes.into()) }].into();
    project.contents.push(clip_content);
    let mut lane = project.arrangement.lanes[0].clone();
    lane.track = Some(TrackId(track));
    lane.clips[0].content = content;
    project.arrangement.lanes.push(lane);
}

#[test]
fn a_routed_note_reaches_the_destination_on_its_channel() {
    // Track 1 sends to track 2 on channel 3. Track 2 sends on with *All channels*, which keeps
    // each note's own channel: what track 2's devices got is what its port gets.
    let mut project = project(vec![note(0.0, 0.5, 60)], 2);
    to_track(&mut project, 1, 2, Some(3));
    to_port(&mut project, 2, "P", None);
    let got: Vec<_> = play(&project, 400).iter().map(|m| m.data().to_vec()).collect();
    assert_eq!(got, vec![vec![0x92, 60, 127], vec![0x82, 60, 64]]);
    // Through a third track with *All*, the channel the first route gave is kept.
    let mut project = self::project(vec![note(0.0, 0.5, 60)], 3);
    to_track(&mut project, 1, 2, Some(3));
    to_track(&mut project, 2, 3, None);
    to_port(&mut project, 3, "P", None);
    let got: Vec<_> = play(&project, 400).iter().map(|m| m.data().to_vec()).collect();
    assert_eq!(got, vec![vec![0x92, 60, 127], vec![0x82, 60, 64]]);
    // A route with a channel puts every note on it.
    to_port(&mut project, 3, "P", Some(7));
    let got: Vec<_> = play(&project, 400).iter().map(|m| m.data().to_vec()).collect();
    assert_eq!(got, vec![vec![0x96, 60, 127], vec![0x86, 60, 64]]);
}

#[test]
fn two_senders_on_one_key_never_end_each_others_notes() {
    // Tracks 1 and 2 send to track 3 on channels 1 and 2, the same key, overlapping: each
    // note lasts its own length.
    let mut project = project(vec![note(0.0, 2.0, 60)], 3);
    add_clip(&mut project, 2, vec![note(1.0, 2.0, 60)]);
    to_track(&mut project, 1, 3, Some(1));
    to_track(&mut project, 2, 3, Some(2));
    to_port(&mut project, 3, "P", None);
    let got: Vec<_> = play(&project, 1300).iter().map(|m| (m.data().to_vec(), frame(m))).collect();
    assert_eq!(
        got,
        vec![
            (vec![0x90, 60, 127], 0),
            (vec![0x91, 60, 127], 24_000),
            (vec![0x80, 60, 64], 48_000),
            (vec![0x81, 60, 64], 72_000),
        ]
    );
}

/// Like [`play`], in blocks of `block` frames, for `frames` frames in all.
fn play_in(project: &Project, block: usize, frames: usize) -> Vec<MidiOutMessage> {
    let mut renderer = Renderer::stopped(project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut receiver = renderer.midi_out_receiver();
    renderer.set_live_clock(T0, 0);
    renderer.handle(LaunchCommand::Play);
    let mut buffer = vec![0.0; block * 2];
    let mut got = Vec::new();
    let mut done = 0;
    while done < frames {
        renderer.process(&mut buffer);
        done += block;
        while let Some(message) = receiver.pop() {
            got.push(message);
        }
    }
    got
}

#[test]
fn a_track_drives_another_track_in_the_same_block_whatever_its_size() {
    let mut project = project(vec![note(0.0, 1.0, 60), note(0.5, 0.25, 64)], 2);
    to_track(&mut project, 1, 2, Some(3));
    to_port(&mut project, 2, "P", Some(5));
    for block in [1, 64, 333, 512, 4_096] {
        let got = play_in(&project, block, 30_000);
        let notes: Vec<_> = got.iter().map(|m| (m.data().to_vec(), frame(m))).collect();
        assert_eq!(
            notes,
            vec![
                (vec![0x94, 60, 127], 0),
                (vec![0x94, 64, 127], 12_000),
                (vec![0x84, 64, 64], 18_000),
                (vec![0x84, 60, 64], 24_000),
            ],
            "block {block}"
        );
    }
}

/// A track that sends its notes to an instrument on another track sounds as the instrument
/// playing them itself, in every block size: no block of delay (docs/spec/sidechain.md).
#[test]
fn a_routed_instrument_renders_as_if_it_played_the_clip_itself() {
    use crate::chain_tests::{device, max_diff, peak};
    let notes = vec![note(0.0, 1.0, 60), note(0.5, 0.75, 67)];
    let mut routed = project(notes.clone(), 2);
    routed.channels[1].devices.push(device("fm-synth", &[]));
    to_track(&mut routed, 1, 2, None);
    let mut direct = project(notes, 2);
    direct.channels[1].devices.push(device("fm-synth", &[]));
    direct.arrangement.lanes[0].track = Some(TrackId(2));
    let reference = render_offline(&direct, SR, 512, suhina_device_registry::factory()).unwrap();
    assert!(peak(&reference) > 0.05);
    for block in [1, 333, 512, 4_096] {
        let out = render_offline(&routed, SR, block, suhina_device_registry::factory()).unwrap();
        assert!(max_diff(&out, &reference) < 1e-6, "block {block}: {}", max_diff(&out, &reference));
    }
}

/// Routed notes reach a destination with only a MIDI effect through its implicit tones while they
/// are on, and not while they are off (#1384), as the destination's own notes do.
#[test]
fn routed_notes_skip_implicit_tones_that_are_off() {
    use crate::chain_tests::{device, peak};
    let mut routed = project(vec![note(0.0, 1.0, 60)], 2);
    routed.channels[1].devices.push(device("pitch", &[("pitch", 12.0)]));
    to_track(&mut routed, 1, 2, None);
    let render_with = |on: bool| {
        let mut renderer = crate::Renderer::build(
            &routed,
            crate::RenderInputs::new(suhina_device_registry::factory()),
            SR,
            crate::RenderOptions::PLAYING,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        renderer.set_offline(true);
        renderer.set_implicit_tones(on);
        let mut out = vec![0.0f32; SR as usize * 2];
        for block in out.chunks_mut(1024) {
            renderer.process(block);
        }
        out
    };
    assert!(peak(&render_with(true)) > 0.05, "the routed note sounds as a tone while the tones are on");
    assert_eq!(peak(&render_with(false)), 0.0, "and not at all while they are off");
}

#[test]
fn a_muted_track_sends_no_new_notes() {
    let mut project = project(vec![note(0.0, 1.0, 60)], 2);
    to_port(&mut project, 1, "P", Some(1));
    project.channels[0].mute = true;
    assert!(play(&project, 400).is_empty());
    // To a track as well: nothing reaches it.
    to_track(&mut project, 1, 2, Some(1));
    to_port(&mut project, 2, "Q", Some(1));
    assert!(play(&project, 400).is_empty());
    // A solo elsewhere leaves a track's MIDI output alone: only its own mute stops it.
    project.channels[0].mute = false;
    project.channels[1].solo = true;
    assert_eq!(play(&project, 400).len(), 2);
}

#[test]
fn a_track_muted_while_its_note_is_held_still_ends_it() {
    let mut project = project(vec![note(0.0, 1.0, 60)], 1);
    to_port(&mut project, 1, "P", Some(1));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut receiver = controller.take_midi_out().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    project.channels[0].mute = true;
    controller.update(&project).unwrap();
    for _ in 0..400 {
        renderer.process(&mut block);
    }
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).map(|m| m.data().to_vec()).collect();
    assert_eq!(got.first(), Some(&vec![0x90, 60, 127]), "{got:?}");
    assert!(got.contains(&vec![0x80, 60, 64]), "{got:?}");
    assert!(!got.iter().skip(1).any(|m| m[0] & 0xF0 == 0x90), "{got:?}");
}

#[test]
fn two_senders_on_one_channel_never_end_each_others_notes() {
    // Tracks 1 and 2 send to track 3 with *All channels*, the same key, overlapping: the key
    // ends when the last of them lets go, and no stray note-off follows.
    let mut project = project(vec![note(0.0, 2.0, 60)], 3);
    add_clip(&mut project, 2, vec![note(1.0, 2.0, 60)]);
    to_track(&mut project, 1, 3, None);
    to_track(&mut project, 2, 3, None);
    to_port(&mut project, 3, "P", None);
    let got: Vec<_> = play(&project, 1300).iter().map(|m| (m.data().to_vec(), frame(m))).collect();
    assert_eq!(
        got,
        vec![
            (vec![0x90, 60, 127], 0),
            (vec![0x80, 60, 64], 24_000),
            (vec![0x90, 60, 127], 24_000),
            (vec![0x80, 60, 64], 72_000),
        ]
    );
}

#[test]
fn a_changed_route_ends_each_held_note_on_its_channel() {
    // A port route with *All channels* that played on channel 1 (as a port takes it): the note
    // gets its own note-off, then every channel gets an all-notes-off, after the notes sent.
    let mut project = project(vec![note(0.0, 4.0, 60)], 1);
    to_port(&mut project, 1, "Old", None);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut receiver = controller.take_midi_out().unwrap();
    renderer.set_live_clock(T0, 0);
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    to_port(&mut project, 1, "New", None);
    controller.update(&project).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    let old = port_id("Old");
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).filter(|m| m.port == old).collect();
    let bytes: Vec<_> = got.iter().map(|m| m.data().to_vec()).collect();
    assert_eq!(bytes.get(..2), Some(&[vec![0x90, 60, 127], vec![0x80, 60, 64]][..]), "{bytes:?}");
    for channel in 0..16u8 {
        assert!(bytes.contains(&vec![0xB0 | channel, 123, 0]), "{bytes:?}");
    }
    assert!(got.windows(2).all(|w| w[0].time <= w[1].time), "{got:?}");
}

#[test]
fn a_route_change_while_a_routed_note_is_held_releases_it_by_key() {
    // Track 1 holds a note on track 2; the route goes away during an edit that swaps the graph:
    // track 2's instrument gets that key's note-off, not only an all-notes-off.
    let mut project = project(vec![note(0.0, 4.0, 60)], 2);
    to_track(&mut project, 1, 2, Some(3));
    to_port(&mut project, 2, "P", None);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut controller = renderer.controller();
    let mut receiver = controller.take_midi_out().unwrap();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    project.tracks[0].midi_output = MidiOutput::default();
    controller.update(&project).unwrap();
    for _ in 0..200 {
        renderer.process(&mut block);
    }
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).map(|m| m.data().to_vec()).collect();
    assert_eq!(got.first(), Some(&vec![0x92, 60, 127]), "{got:?}");
    assert!(got.contains(&vec![0x82, 60, 64]), "{got:?}");
}

#[test]
fn a_small_velocity_stays_a_note_on() {
    assert_eq!(encode(NoteEvent::On { key: 60, velocity: 0.001 }, 0), Some(([0x90, 60, 1], 3)));
    assert_eq!(encode(NoteEvent::On { key: 60, velocity: 0.0 }, 0), Some(([0x80, 60, 64], 3)));
    assert_eq!(encode(NoteEvent::On { key: 60, velocity: f32::NAN }, 0), Some(([0x80, 60, 64], 3)));
}

#[test]
fn the_silent_instrument_leaves_what_else_reached_the_track() {
    use suhina_device_api::Device;
    let mut buffer = [0.25f32; 8];
    let context = suhina_device_api::ProcessContext { tempo: 120.0, beat: 0.0, playing: true };
    crate::midi_out::SilentInstrument.process(&context, &mut buffer);
    assert_eq!(buffer, [0.25; 8]);
}

#[test]
fn the_tap_keeps_identified_notes_whole() {
    use suhina_device_api::Device;
    let tap = crate::midi_out::MidiTap::new(std::sync::Arc::new(crate::midi_out::TapBuffer::new()), None);
    assert!(tap.preserves_note_instances());
}

#[test]
fn a_suspended_project_ends_the_notes_its_ports_hold() {
    let mut project = project(vec![note(0.0, 4.0, 60)], 1);
    to_port(&mut project, 1, "P", Some(2));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_device_registry::factory()).unwrap();
    let mut receiver = renderer.midi_out_receiver();
    renderer.handle(LaunchCommand::Play);
    let mut block = [0.0; BLOCK * 2];
    for _ in 0..4 {
        renderer.process(&mut block);
    }
    renderer.suspend_project();
    let got: Vec<_> = std::iter::from_fn(|| receiver.pop()).map(|m| m.data().to_vec()).collect();
    assert_eq!(got, vec![vec![0x91, 60, 127], vec![0x81, 60, 64], vec![0xB1, 123, 0]]);
}

#[test]
fn a_midi_effect_on_the_destination_keeps_two_senders_channels_apart() {
    // Pitch at 0 on track 3; track 1 holds C3 on channel 2 from beat 0 to 2, track 2 plays C3
    // on channel 3 from beat 1 to 3: each note keeps its channel and ends on it.
    use crate::chain_tests::device;
    let mut project = project(vec![note(0.0, 2.0, 60)], 3);
    add_clip(&mut project, 2, vec![note(1.0, 2.0, 60)]);
    to_track(&mut project, 1, 3, Some(2));
    to_track(&mut project, 2, 3, Some(3));
    project.channels[2].devices.push(device("pitch", &[]));
    to_port(&mut project, 3, "P", None);
    let got: Vec<_> = play(&project, 1300).iter().map(|m| (m.data().to_vec(), frame(m))).collect();
    assert_eq!(
        got,
        vec![
            (vec![0x91, 60, 127], 0),
            (vec![0x92, 60, 127], 24_000),
            (vec![0x81, 60, 64], 48_000),
            (vec![0x82, 60, 64], 72_000),
        ]
    );
}

#[test]
fn a_sending_track_keeps_its_note_route_across_rebuilds() {
    // Held identified notes end at an edit only when the devices before the instrument change:
    // the tap made anew with each graph is not such a change.
    use crate::chain::Chain;
    use crate::chain_tests::device;
    let mut project = project(Vec::new(), 1);
    project.channels[0].devices.push(device("fm-synth", &[]));
    to_port(&mut project, 1, "P", None);
    let build = || {
        Chain::build(
            &project,
            &AudioPool::new(),
            TrackId(1),
            crate::NO_COLUMN,
            (1.0, 1.0),
            SR,
            &mut crate::Plugins::new(),
            (&crate::DeviceAssets::new(), suhina_device_registry::factory().as_ref()),
        )
        .unwrap()
    };
    let (first, second) = (build(), build());
    assert!(first.same_note_route(&second));
}
