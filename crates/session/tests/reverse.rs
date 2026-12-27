// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `clip.reverse`: audio clips played backwards from a reversed copy of their file.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_model::{Clip, ClipId, Device, DeviceId, DeviceKind, LaneData, TrackId};
use suhina_session::{Session, blank_project, is_reversed};
use suhina_test_support::{WavFormat, write_wav};

use crate::support::run;

const SR: u32 = 48_000;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-reverse-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A second of a mono ramp from 0 up to almost 0.5: every frame says where in the file it is.
fn ramp(dir: &Path) -> PathBuf {
    let path = dir.join("ramp.wav");
    let samples: Vec<f32> = (0..SR).map(|i| i as f32 / SR as f32 * 0.5).collect();
    write_wav(&path, SR, 1, WavFormat::Float32, &samples);
    path
}

/// A project with the ramp at beat 4 of track 3 (two beats at 120 BPM), saved in `dir` when
/// `saved`.
fn session(dir: &Path, saved: bool) -> Session {
    let file = ramp(dir);
    let mut session = Session::new(blank_project());
    run(&mut session, "clip.addFiles", json!({ "paths": [file.display().to_string()], "track": 3, "start": 4.0 }))
        .unwrap();
    run(&mut session, "clip.setAudio", json!({ "track": 3, "index": 0, "warp": false })).unwrap();
    if saved {
        session.save(&dir.join("song.suhina"), false).unwrap();
    }
    session
}

fn clips(session: &Session) -> Vec<Clip> {
    let p = session.project();
    p.arrangement.lanes.iter().find(|l| l.track == Some(TrackId(3))).unwrap().clips.clone()
}

fn file_of(session: &Session, clip: &Clip) -> String {
    let content = session.project().content(clip.content).unwrap();
    let LaneData::Audio(region) = &content.lanes[0].data else { panic!("not audio") };
    region.file.clone()
}

/// The left channel of the file the clip plays.
fn heard(session: &Session, clip: &Clip) -> Vec<f32> {
    let data = session.audio().files.get(&file_of(session, clip)).expect("the file is in the pool").clone();
    data.samples.iter().step_by(usize::from(data.channels)).copied().collect()
}

#[test]
fn a_reversed_clip_plays_a_new_file_backwards_and_reverses_back_to_its_own() {
    let dir = temp_dir("there-and-back");
    let mut session = session(&dir, true);
    let before = clips(&session)[0].clone();
    let forwards = heard(&session, &before);

    let out = run(&mut session, "clip.reverse", json!({ "clips": [{ "clip": before.id.0 }] })).unwrap();
    let after = clips(&session)[0].clone();
    let file = PathBuf::from(out["files"][0].as_str().unwrap());
    assert_eq!(file.parent(), Some(dir.join("Reversed").as_path()));
    assert_eq!(file.file_name().and_then(|n| n.to_str()), Some("ramp reversed.wav"));
    assert!(is_reversed(session.project(), after.content));
    assert_eq!((after.start, after.length, after.offset), (before.start, before.length, 0.0));
    let backwards: Vec<f32> = forwards.iter().rev().copied().collect();
    assert_eq!(heard(&session, &after), backwards);
    assert_eq!(suhina_media::decode_file(&file).unwrap().frames(), forwards.len());

    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let again = clips(&session)[0].clone();
    assert!(!is_reversed(session.project(), again.content));
    assert_eq!(file_of(&session, &again), file_of(&session, &before), "the original file, not a third one");
    assert_eq!(heard(&session, &again), forwards);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_part_a_clip_plays_is_the_part_it_plays_backwards() {
    let dir = temp_dir("part");
    let mut session = session(&dir, true);
    // The second quarter of the file: half a beat from beat 0.5 of its content.
    run(&mut session, "clip.setStart", json!({ "track": 3, "index": 0, "offset": 0.5 })).unwrap();
    run(&mut session, "clip.setLength", json!({ "track": 3, "index": 0, "length": 0.5 })).unwrap();
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let clip = clips(&session)[0].clone();
    // Of the file's two beats that half beat now starts a beat before the end.
    assert_eq!((clip.offset, clip.length), (1.0, 0.5));
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let clip = clips(&session)[0].clone();
    assert_eq!((clip.offset, clip.length), (0.5, 0.5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn warp_markers_and_the_gain_envelope_turn_with_the_audio() {
    let dir = temp_dir("markers");
    let mut session = session(&dir, true);
    run(&mut session, "clip.setAudio", json!({ "track": 3, "index": 0, "warp": true })).unwrap();
    run(&mut session, "clip.setEnvelope", json!({ "track": 3, "index": 0, "points": [0, 0, 0.5, -12] })).unwrap();
    let before = clips(&session)[0].clone();
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let after = clips(&session)[0].clone();

    let points: Vec<(f64, f64)> = after.audio.gain_envelope.iter().map(|p| (p.beat, p.db)).collect();
    let markers: Vec<(f64, f64)> = after.audio.warp_markers.iter().map(|m| (m.time, m.audio_time)).collect();
    let beats = before.audio.warp_markers.iter().map(|m| m.time).fold(0.0, f64::max);
    let expected: Vec<(f64, f64)> =
        before.audio.warp_markers.iter().rev().map(|m| (beats - m.time, 1.0 - m.audio_time)).collect();
    assert_eq!(markers, expected);
    assert_eq!(points, [(beats - 0.5, -12.0), (beats, 0.0)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reversed_says_which_way_the_clips_end_up_and_undo_puts_them_back() {
    let dir = temp_dir("wanted");
    let mut session = session(&dir, true);
    let id = clips(&session)[0].id.0;
    run(&mut session, "clip.duplicate", json!({ "clips": [{ "clip": id }] })).unwrap();
    let all: Vec<Value> = clips(&session).iter().map(|c| json!({ "clip": c.id.0 })).collect();
    run(&mut session, "clip.reverse", json!({ "clips": [{ "clip": id }] })).unwrap();
    let before = session.project().clone();

    run(&mut session, "clip.reverse", json!({ "clips": all, "reversed": true })).unwrap();
    for clip in clips(&session) {
        assert!(is_reversed(session.project(), clip.content));
    }
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(session.project(), &before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reversed_clip_is_still_reversed_after_the_project_is_saved_and_opened() {
    let dir = temp_dir("reopen");
    let mut session = session(&dir, true);
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let song = dir.join("song.suhina");
    session.save(&song, false).unwrap();
    let text = std::fs::read_to_string(&song).unwrap();
    assert!(text.contains("reversedFrom") && text.contains("ramp reversed.wav"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_opened_project_reverses_back_to_the_source_file() {
    let dir = temp_dir("opened");
    let mut session = session(&dir, true);
    let forwards = heard(&session, &clips(&session)[0]);
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let song = dir.join("song.suhina");
    session.save(&song, false).unwrap();

    let (mut opened, _) = Session::open(&song).unwrap();
    let (audio, warnings) = suhina_media::decode_project_audio(opened.project(), &dir);
    assert!(warnings.is_empty(), "{warnings:?}");
    opened.set_audio(audio);
    run(&mut opened, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();

    let clip = clips(&opened)[0].clone();
    assert!(!is_reversed(opened.project(), clip.content));
    assert!(file_of(&opened, &clip).ends_with("ramp.wav"), "{}", file_of(&opened, &clip));
    assert_eq!(heard(&opened, &clip), forwards);
    assert!(!dir.join("Reversed").join("ramp reversed reversed.wav").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_looped_clip_turns_its_loop_with_it() {
    let dir = temp_dir("loop");
    let mut session = session(&dir, true);
    run(&mut session, "clip.setLoop", json!({ "track": 3, "index": 0, "start": 0.5, "end": 1.5 })).unwrap();
    run(&mut session, "clip.setStart", json!({ "track": 3, "index": 0, "offset": 0.5 })).unwrap();
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let loop_range = clips(&session)[0].loop_range.unwrap();
    assert_eq!((loop_range.start, loop_range.end), (0.5, 1.5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loops_that_cannot_be_said_backwards_are_refused_before_anything_is_written() {
    for (name, start, end, offset, says) in
        [("lead-in", 1.0, 1.5, 0.0, "before its loop"), ("past-end", 0.0, 4.0, 0.0, "past the end of its audio")]
    {
        let dir = temp_dir(name);
        let mut session = session(&dir, true);
        run(&mut session, "clip.setLoop", json!({ "track": 3, "index": 0, "start": start, "end": end })).unwrap();
        run(&mut session, "clip.setStart", json!({ "track": 3, "index": 0, "offset": offset })).unwrap();
        let before = session.project().clone();
        let error = run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap_err();
        assert!(error.contains(says), "{error}");
        assert_eq!(session.project(), &before);
        assert!(!dir.join("Reversed").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_gain_point_past_the_files_end_is_cut_at_the_end() {
    let dir = temp_dir("envelope-end");
    let mut session = session(&dir, true);
    // The file is two beats long: halfway to the second point the envelope is at -6 dB.
    run(&mut session, "clip.setEnvelope", json!({ "track": 3, "index": 0, "points": [0, 0, 4, -12] })).unwrap();
    run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap();
    let points: Vec<(f64, f64)> = clips(&session)[0].audio.gain_envelope.iter().map(|p| (p.beat, p.db)).collect();
    assert_eq!(points, [(0.0, -6.0), (2.0, 0.0)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_frozen_track_is_refused_before_anything_is_written() {
    let dir = temp_dir("frozen");
    let mut session = session(&dir, true);
    run(&mut session, "track.freeze", json!({ "track": 3 })).unwrap();
    let before = session.project().clone();
    let error = run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap_err();
    assert!(error.contains("frozen"), "{error}");
    assert_eq!(session.project(), &before);
    assert!(!dir.join("Reversed").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_linked_copy_is_checked_against_its_own_tracks_plug_in() {
    let dir = temp_dir("linked-ara");
    let first = session(&dir, true);
    let mut project = first.project().clone();
    let mut copy = clips(&first)[0].clone();
    project.contents.iter_mut().find(|c| c.id == copy.content).unwrap().linked = true;
    // A linked copy on track 4, which plays through a plug-in that only that track has.
    let channel = project.tracks.iter().find(|t| t.id == TrackId(4)).unwrap().channel.unwrap();
    let mut host = Device::new("Melodyne", DeviceKind::Vst3 { id: "melodyne".into() });
    host.clip_host = true;
    host.id = DeviceId(9000);
    project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices.insert(0, host);
    copy.id = ClipId(9001);
    copy.ara = Some(DeviceId(9000));
    project.arrangement.lanes.iter_mut().find(|l| l.track == Some(TrackId(4))).unwrap().clips.push(copy);

    let mut session = Session::new(project);
    session.set_audio(first.audio().clone());
    session.save(&dir.join("song.suhina"), false).unwrap();
    let before = session.project().clone();
    let error = run(&mut session, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap_err();
    assert!(error.contains("linked copy"), "{error}");
    assert_eq!(session.project(), &before);
    assert!(!dir.join("Reversed").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_cannot_be_reversed_is_refused_and_changes_nothing() {
    let dir = temp_dir("refused");
    let mut unsaved = session(&dir, false);
    let before = unsaved.project().clone();
    let error = run(&mut unsaved, "clip.reverse", json!({ "track": 3, "index": 0 })).unwrap_err();
    assert!(error.contains("save the project first"), "{error}");
    assert_eq!(unsaved.project(), &before);

    for params in [
        json!({}),
        json!({ "clips": [] }),
        json!({ "clips": "all" }),
        json!({ "clips": [{ "clip": 9999 }] }),
        json!({ "track": 3, "index": 7 }),
        json!({ "track": 3, "scene": 0 }),
        json!({ "track": 3, "index": 0, "reversed": "yes" }),
    ] {
        assert!(run(&mut unsaved, "clip.reverse", params.clone()).is_err(), "{params}");
    }
    assert_eq!(unsaved.project(), &before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reverse_keeps_mono_and_reopens_with_the_same_samples() {
    let dir = temp_dir("mono");
    let mut s = session(&dir, true);
    let mut expected = heard(&s, &clips(&s)[0]);
    expected.reverse();
    run(&mut s, "clip.reverse", json!({"track":3,"index":0})).unwrap();
    let song = dir.join("song.suhina");
    s.save(&song, false).unwrap();
    let (mut opened, _) = Session::open(&song).unwrap();
    let (audio, warnings) = suhina_media::decode_project_audio(opened.project(), &dir);
    assert!(warnings.is_empty(), "{warnings:?}");
    opened.set_audio(audio);
    let clip = &clips(&opened)[0];
    assert_eq!(opened.audio().files[&file_of(&opened, clip)].channels, 1);
    assert_eq!(heard(&opened, clip), expected);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reverse_switch_does_not_accumulate_contents_or_decoded_files() {
    let dir = temp_dir("toggle");
    let mut s = session(&dir, true);
    let count = s.project().contents.len();
    let clip = clips(&s)[0].id.0;
    for _ in 0..5 {
        for reversed in [true, false] {
            run(&mut s, "clip.reverse", json!({"clip":clip, "reversed":reversed})).unwrap();
        }
    }
    assert_eq!(s.project().contents.len(), count);
    assert_eq!(s.audio().files.len(), 2);
    assert_eq!(std::fs::read_dir(dir.join("Reversed")).unwrap().count(), 1);
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert!(is_reversed(s.project(), clips(&s)[0].content));
    run(&mut s, "edit.redo", json!({})).unwrap();
    let song = dir.join("song.suhina");
    s.save(&song, false).unwrap();
    let (opened, _) = Session::open(&song).unwrap();
    let (audio, warnings) = suhina_media::decode_project_audio(opened.project(), &dir);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(audio.files.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

fn render(session: &Session) -> Vec<f32> {
    suhina_engine::render_offline_from(
        session.project(),
        suhina_engine::RenderInputs::from_audio(session.audio(), suhina_session::devices()),
        SR,
        512,
        None,
    )
    .unwrap()
}

#[test]
fn reverse_plays_the_whole_unwarped_range_after_a_tempo_step() {
    let dir = temp_dir("step");
    let mut s = session(&dir, true);
    let id = clips(&s)[0].id.0;
    run(&mut s, "tempo.addPoint", json!({"beat":2, "bpm":60})).unwrap();
    run(&mut s, "clip.setLength", json!({"clip":id,"length":1})).unwrap();
    let before = render(&s);
    run(&mut s, "clip.reverse", json!({"clip":id})).unwrap();
    let after = render(&s);
    // Beat 4 starts at 3 s. The ramp should now fall from its full height.
    let index = |frame: usize| 2 * (3 * SR as usize + frame);
    for f in [4800, 24000, 43200] {
        assert!((after[index(f)] - before[index(SR as usize - f - 1)]).abs() < 1e-5);
    }
    run(&mut s, "clip.reverse", json!({"clip":id})).unwrap();
    assert!(render(&s) == before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unwarped_cuts_follow_playback_across_steps_and_ramps() {
    for ramp in [false, true] {
        let dir = temp_dir(if ramp { "cut-ramp" } else { "cut-step" });
        let mut s = session(&dir, true);
        let id = clips(&s)[0].id.0;
        run(&mut s, "tempo.addPoint", json!({"beat":2, "bpm":60})).unwrap();
        if ramp {
            run(&mut s, "tempo.addPoint", json!({"beat":6,"bpm":120,"ramp":true})).unwrap();
        }
        let map = s.project().transport.tempo_map(1.0);
        let start = map.time_at(4.0);
        let at = map.beat_at(start + 0.5);
        let params = json!({"clip":id,"transients":[0.5]});
        let before = render(&s);
        let read = run(&mut s, "clip.transients", params.clone()).unwrap();
        assert!((read["transients"][0]["at"].as_f64().unwrap() - at).abs() < 1e-9);
        let split = run(&mut s, "clip.splitAtTransients", params).unwrap();
        assert!((split["ats"][0].as_f64().unwrap() - at).abs() < 1e-9);
        assert!((clips(&s)[1].offset - 1.0).abs() < 1e-9);
        let after = render(&s);
        let index = ((start + 0.75) * f64::from(SR)).round() as usize * 2;
        assert!((before[index] - after[index]).abs() < 0.0001);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn reversing_one_split_part_leaves_the_other_on_its_own_file() {
    let dir = temp_dir("shared");
    let mut s = session(&dir, true);
    let original = clips(&s)[0].clone();
    run(&mut s, "clip.split", json!({"clip":original.id.0, "at":5.0})).unwrap();
    assert_eq!(clips(&s)[1].content, original.content);
    let result = run(&mut s, "clip.reverse", json!({"clip":original.id.0})).unwrap();
    let pieces = clips(&s);
    assert_ne!(pieces[0].content, pieces[1].content);
    assert_eq!(pieces[1].content, original.content);
    assert!(file_of(&s, &pieces[1]).ends_with("ramp.wav"));
    run(&mut s, "clip.reverse", json!({"clip":original.id.0})).unwrap();
    // A changed file in the user's project must never be reused or overwritten.
    let old = PathBuf::from(result["files"][0].as_str().unwrap());
    std::fs::write(&old, b"changed").unwrap();
    run(&mut s, "clip.reverse", json!({"clip":original.id.0})).unwrap();
    assert_ne!(PathBuf::from(file_of(&s, &clips(&s)[0])), old);
    assert_eq!(std::fs::read(&old).unwrap(), b"changed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_reversed_file_can_still_be_switched_off() {
    let dir = temp_dir("unreadable");
    let mut s = session(&dir, true);
    let forwards = heard(&s, &clips(&s)[0]);
    run(&mut s, "clip.reverse", json!({"track":3,"index":0})).unwrap();
    let song = dir.join("song.suhina");
    s.save(&song, false).unwrap();
    std::fs::write(file_of(&s, &clips(&s)[0]), b"broken WAV").unwrap();
    let (mut opened, _) = Session::open(&song).unwrap();
    let (audio, warnings) = suhina_media::decode_project_audio(opened.project(), &dir);
    assert!(!warnings.is_empty());
    opened.set_audio(audio);
    run(&mut opened, "clip.reverse", json!({"track":3,"index":0, "reversed":false})).unwrap();
    assert_eq!(heard(&opened, &clips(&opened)[0]), forwards);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_oversized_second_source_refuses_the_whole_reverse_before_writing() {
    let dir = temp_dir("batch-limit");
    let mut s = session(&dir, true);
    let path = dir.join("second.wav");
    std::fs::copy(dir.join("ramp.wav"), &path).unwrap();
    run(&mut s, "clip.addFiles", json!({"paths":[path],"track":3,"start":8})).unwrap();
    let both = clips(&s);
    // Stand in for a generated source just over two hours. At the lowest decoded
    // rate the duration check can be exercised without allocating a GiB.
    let mut pool = s.audio().clone();
    let data = suhina_engine::AudioData { sample_rate: 1000, channels: 1, samples: vec![0.; 7_200_001] };
    pool.files.insert(file_of(&s, &both[1]), std::sync::Arc::new(data));
    s.set_audio(pool);
    let before = s.project().clone();
    let params = json!({"clips":[{"clip":both[0].id.0},{"clip":both[1].id.0}]});
    let error = run(&mut s, "clip.reverse", params).unwrap_err();
    assert!(error.contains("duration"), "{error}");
    assert_eq!(s.project(), &before);
    assert!(!dir.join("Reversed").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
