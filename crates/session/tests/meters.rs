// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The level meters' commands read a real renderer's meters through its controller, rendered
//! offline here instead of on an audio device.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::json;
use suhina_engine::{AudioPool, Renderer};
use suhina_model::*;
use suhina_session::{Player, Session};

use crate::support::run;

const SR: u32 = 48_000;

/// Two tracks, "Lead" and "Quiet" (at -inf, so never heard), each playing an A4 for 16 beats.
fn project(volume: f64) -> Project {
    suhina_test_support::with_ids(project_built(volume))
}

fn project_built(volume: f64) -> Project {
    let track = |id: u32, name: &str| Track {
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(id)),
        ..Track::new(TrackId(id), name)
    };
    let channel = |id: u32, volume: f64| Channel { volume, ..Channel::new(ChannelId(id), format!("C{id}")) };
    let note = Note::new(0.0, 16.0, 69, 1.0);
    let clip = Clip::new(ContentId(1), 0.0, 16.0);
    Project {
        tracks: vec![track(1, "Lead"), track(2, "Quiet")],
        channels: vec![channel(1, volume), channel(2, 0.0)],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "A".into(),
            length: 16.0,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![note].into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: [1, 2]
                .iter()
                .map(|&t| ArrangementLane {
                    id: Default::default(),
                    name: format!("l{t}"),
                    track: Some(TrackId(t)),
                    clips: vec![clip.clone()],
                })
                .collect(),
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

/// A session at `volume` on "Lead", playing for two seconds in an offline renderer.
fn played(volume: f64) -> (Session, Renderer) {
    let project = project(volume);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = crate::support::toned(project);
    session.attach_player(Player::new(renderer.controller(), None));
    run(&mut session, "transport.play", json!({})).unwrap();
    let mut block = vec![0.0f32; 2 * 256];
    for _ in 0..(2 * SR as usize / 256) {
        renderer.process(&mut block);
    }
    (session, renderer)
}

#[test]
fn recent_playback_is_main_only_and_expires_on_project_switch() {
    let (session, mut renderer) = played(1.0);
    let mut projects = suhina_session::Projects::new();
    projects.set_implicit_tones(true);
    let id = projects.add(session, None).unwrap();
    projects.set_mcp_audio(true);
    let reader = projects.recent_playback(id).unwrap().reader();
    assert!(reader.read(1., 0.).is_err());
    let mut main = [0.; 512];
    renderer.set_offline(true);
    renderer.process(&mut main);
    assert!(reader.read(1., 0.).is_err());
    renderer.set_offline(false);
    renderer.process_with_cue(&mut main, &mut [0.; 512]);
    let (first, rate, samples) = reader.read(1., 0.).unwrap();
    assert_eq!((first, rate, samples.len()), (0, SR, main.len()));
    assert!(main.iter().any(|s| s.abs() > 0.01));
    assert!(samples.iter().zip(main).all(|(a, b)| (a - b).abs() <= 1. / 32768.));
    projects.add(crate::support::toned(project(0.5)), None).unwrap();
    assert!(projects.recent_playback(id).is_none());
    assert!(reader.read(1., 0.).is_err());
}

#[test]
fn offline_measurements_are_local_and_clip_ranges_are_source_relative() {
    let mut session = crate::support::toned(project(1.0));
    let before = session.project().clone();
    let id = before.all_clips().next().unwrap().id.0;
    let measurement = run(&mut session, "audio.analyze", json!({"clip":id,"start":1.0,"seconds":0.5})).unwrap();
    assert_eq!(measurement["seconds"], 0.5);
    assert_eq!(measurement["next_start"], 1.5);
    assert!((measurement["channels"][0]["peak_dbfs"].as_f64().unwrap() + 12.04).abs() < 0.1);
    assert!(measurement["loudness"]["short_term_lufs"].is_null());
    assert_eq!(session.project(), &before);
    let quiet = run(&mut session, "audio.analyze", json!({"track":"Quiet"})).unwrap();
    assert!(quiet["channels"][0]["peak_dbfs"].is_null());
    assert!(quiet["loudness"]["integrated_lufs"].is_null());
    assert!(quiet["stereo"]["correlation"].is_null());
    for bad in [
        json!({"track":1,"clip":id}),
        json!({"seconds":0}),
        json!({"start":-1}),
        json!({"start":1e80}),
        json!({"clip":"missing"}),
        json!({"track":900}),
        json!({"sample":false}),
        json!({"reference":""}),
        json!({"unknown":1}),
    ] {
        assert!(run(&mut session, "audio.analyze", bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn raw_sample_and_reference_measure_only_selected_frames() {
    let mut session = Session::new(Project::default());
    for rate in [8000, 44100, 96000] {
        let path = std::env::temp_dir().join(format!("suhina-analysis-{}-{rate}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..rate * 3 {
            let sample: i16 = if i == 0 || i == rate * 3 - 1 {
                30000
            } else if i == rate * 2 {
                8192
            } else {
                0
            };
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
        let selected = run(&mut session, "audio.analyze", json!({"sample":path,"start":0.5,"seconds":2.25})).unwrap();
        assert_eq!(selected["sample_rate"], rate);
        assert_eq!(selected["channels"][0], selected["channels"][1]);
        assert!((selected["channels"][0]["peak_dbfs"].as_f64().unwrap() + 12.04).abs() < 0.01);
        assert_eq!(selected["events"]["transient_seconds"], json!([1.5]));
        let full = run(&mut session, "audio.analyze", json!({"reference":path})).unwrap();
        assert_eq!(full["seconds"], 3.0);
        assert!(full["next_start"].is_null());
        assert!(full["channels"][0]["peak_dbfs"].as_f64().unwrap() > -1.0);
        let raw = suhina_session::excerpt::listen(
            session.export_data(),
            &json!({"reference":path,"start":2.0,"seconds":0.05}),
            || true,
        )
        .unwrap();
        assert_eq!(raw.samples[..2], [0.25, 0.25]);
        let last = suhina_session::excerpt::listen(
            session.export_data(),
            &json!({"sample":path,"start":2.5,"seconds":1.0}),
            || true,
        )
        .unwrap();
        assert_eq!(last.description["missing_tail"], json!({"start":3.0,"seconds":0.5}));
        assert!(last.description["next_start"].is_null());
        if rate == 96000 {
            let chunk =
                suhina_session::excerpt::listen(session.export_data(), &json!({"sample":path,"seconds":3.0}), || true)
                    .unwrap();
            assert!(chunk.description["missing_tail"].is_null());
            assert_eq!(chunk.samples.len(), 384000);
            assert_eq!(chunk.description["next_start"], 2.0);
        }
        std::fs::remove_file(path).unwrap();
    }
}

/// A low drum every 0.37 s for ten seconds, longer than the analysis holds at once: its events are
/// the note starts `clip.transients` finds in the whole file, one for each hit and none for the
/// swings of the drum's 50 Hz tone, which the level alone counts (85 for these 26).
#[test]
fn the_events_of_a_low_drum_are_its_hits() {
    let (rate, every) = (44_100u32, 0.37);
    let samples: Vec<i16> = (0..rate * 10)
        .flat_map(|i| {
            let age = (f64::from(i) / f64::from(rate)) % every;
            let fade = ((0.3 - age) / 0.15).clamp(0.0, 1.0);
            let level = 0.8 * (age * 50.0 * std::f64::consts::TAU).sin() * (-14.0 * age).exp() * fade;
            [(level * 32_767.0) as i16; 2]
        })
        .collect();
    let path = std::env::temp_dir().join(format!("suhina-analysis-drum-{}.wav", std::process::id()));
    let spec =
        hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for sample in &samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
    let mut session = Session::new(Project::default());
    let measured = run(&mut session, "audio.analyze", json!({"sample":path})).unwrap();
    std::fs::remove_file(path).unwrap();
    let events: Vec<f64> =
        measured["events"]["transient_seconds"].as_array().unwrap().iter().map(|s| s.as_f64().unwrap()).collect();
    // The hit the file starts on is not listed, as `clip.transients` does not list it.
    assert_eq!(events.len(), 26, "{events:?}");
    for (k, at) in (1u32..).zip(&events) {
        assert!((at - f64::from(k) * every).abs() < 0.005, "hit {k} at {at}");
    }
    let data = suhina_engine::AudioData {
        sample_rate: rate,
        channels: 2,
        samples: samples.iter().map(|s| f32::from(*s) / 32_768.0).collect(),
    };
    assert_eq!(events, suhina_session::transient_seconds(&data));
}

#[test]
fn isolated_launcher_and_arrangement_clips_ignore_overlaps_and_keep_the_same_phrase() {
    let mut project = project_built(1.0);
    let clip = Clip::new(ContentId(1), 0.0, 16.0);
    project.arrangement.lanes[0].clips.push(clip.clone());
    project.launcher = Launcher {
        scenes: vec![Scene::default()],
        columns: vec![LauncherColumn {
            track: TrackId(1),
            slots: vec![Slot { clip: Some(clip), ..Default::default() }],
        }],
    };
    let project = suhina_test_support::with_ids(project);
    let arrangement = project.arrangement.lanes[0].clips[0].id.0;
    let slot = project.launcher.columns[0].slots[0].clip.as_ref().unwrap().id.0;
    let mut session = crate::support::toned(project.clone());
    let original = session.project().clone();
    let render = |session: &mut Session, id| {
        suhina_session::excerpt::listen(session.export_data(), &json!({"clip":id,"seconds":0.5}), || true)
            .unwrap()
            .samples
    };
    let first = render(&mut session, arrangement);
    assert_eq!(first, render(&mut session, slot));
    assert!(first.iter().any(|x| x.abs() > 0.24));
    assert!(first.iter().all(|x| x.abs() < 0.26));
    assert_eq!(session.project(), &original);
    let mut alternate = project;
    alternate.channels[0].volume = 0.5;
    let second = render(&mut crate::support::toned(alternate), arrangement);
    assert!(first.iter().zip(second).all(|(a, b)| (a * 0.5 - b).abs() < 0.00001));
}

#[test]
fn two_synth_settings_use_the_same_phrase_without_adding_undo_steps() {
    let mut session = Session::new(project(1.0));
    let id = session.project().all_clips().next().unwrap().id.0;
    run(&mut session, "device.add", json!({"track":1,"id":"fm-synth"})).unwrap();
    let preview = |session: &mut Session| {
        let before = session.project().clone();
        let undo = session.undo_steps();
        let params = json!({"clip":id,"seconds":0.5});
        let audio = suhina_session::excerpt::listen(session.export_data(), &params, || true).unwrap();
        let measured = run(session, "audio.analyze", params).unwrap();
        assert_eq!(session.undo_steps(), undo);
        assert_eq!(session.project(), &before);
        assert!(measured["channels"][0]["peak_dbfs"].is_number());
        audio.samples
    };
    let original = preview(&mut session);
    run(&mut session, "device.setParam", json!({"track":1,"device":0,"param":"transpose","value":12})).unwrap();
    let octave = preview(&mut session);
    assert_eq!(original.len(), octave.len());
    assert!(original.iter().zip(&octave).any(|(a, b)| (a - b).abs() > 0.01));
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(original, preview(&mut session));
}

#[test]
fn previews_continue_without_skipping_frames_and_can_be_revoked() {
    let mut session = crate::support::toned(project(1.0));
    let mut projects = suhina_session::Projects::new();
    assert!(projects.mcp_audio_grant().is_none());
    projects.set_mcp_audio(true);
    let grant = projects.mcp_audio_grant().unwrap();
    let first = suhina_session::excerpt::listen(session.export_data(), &json!({}), || true).unwrap();
    assert_eq!(first.samples.len(), 4 * 48000 * 2);
    assert_eq!(first.description["next_start"], 4.0);
    let next = suhina_session::excerpt::listen(session.export_data(), &json!({"start":4.0}), || true).unwrap();
    assert_eq!(next.description["start"], 4.0);
    assert_eq!(first.description["end_frame"], next.description["start_frame"]);
    assert_eq!(next.description["start_frame"], 192000);
    let checks = std::cell::Cell::new(0);
    let cancelled = suhina_session::excerpt::listen(session.export_data(), &json!({}), || {
        checks.set(checks.get() + 1);
        checks.get() < 10
    });
    assert!(cancelled.is_err());
    assert_eq!(checks.get(), 10);
    projects.set_mcp_audio(false);
    projects.set_mcp_audio(true);
    assert!(suhina_session::excerpt::listen(session.export_data(), &json!({}), || grant.strong_count() > 0).is_err());
}

#[test]
fn levels_reads_the_main_output_and_every_track_in_db() {
    let (mut session, _renderer) = played(1.0);
    let levels = run(&mut session, "mixer.levels", json!({})).unwrap();
    // One centered note at unity: a quarter of full scale, -12 dB, its RMS 3 dB lower.
    assert_eq!(levels["main"]["peak_db"], json!([-12.0, -12.0]));
    assert_eq!(levels["main"]["rms_db"], json!([-15.1, -15.1]));
    assert_eq!(levels["main"]["clipped"], json!(false));
    let tracks = levels["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["track"], json!(1));
    assert_eq!(tracks[0]["track_name"], json!("Lead"));
    assert_eq!(tracks[0]["peak_db"], json!([-12.0, -12.0]));
    // Silence reads null.
    assert_eq!(tracks[1]["track_name"], json!("Quiet"));
    assert_eq!(tracks[1]["peak_db"], json!([null, null]));
    assert_eq!(tracks[1]["rms_db"], json!([null, null]));
}

#[test]
fn reset_clip_turns_off_a_track_the_main_output_or_every_indicator() {
    // +18 dB: twice full scale on the track and at the output.
    let (mut session, _renderer) = played(8.0);
    let clipped = |session: &mut Session| {
        let levels = run(session, "mixer.levels", json!({})).unwrap();
        (levels["tracks"][0]["clipped"].as_bool().unwrap(), levels["main"]["clipped"].as_bool().unwrap())
    };
    assert_eq!(clipped(&mut session), (true, true));
    run(&mut session, "mixer.resetClip", json!({ "track": "Lead" })).unwrap();
    assert_eq!(clipped(&mut session), (false, true));
    run(&mut session, "mixer.resetClip", json!({ "main": true })).unwrap();
    assert_eq!(clipped(&mut session), (false, false));

    let (mut session, _renderer) = played(8.0);
    run(&mut session, "mixer.resetClip", json!({})).unwrap();
    assert_eq!(clipped(&mut session), (false, false));
    assert!(run(&mut session, "mixer.resetClip", json!({ "track": "Nobody" })).is_err());
    assert!(run(&mut session, "mixer.resetClip", json!({ "main": "yes" })).is_err());
    // Neither command records an undo step.
    assert!(!session.can_undo());
}

#[test]
fn the_meters_need_a_playing_engine() {
    let mut session = crate::support::toned(project(1.0));
    let error = run(&mut session, "mixer.levels", json!({})).unwrap_err();
    assert!(error.contains("no audio engine"), "{error}");
    assert!(run(&mut session, "mixer.resetClip", json!({})).is_err());
}

#[test]
fn strip_meters_follow_live_controls_and_automation_without_rebuilding() {
    // A -12 dBFS tone sends half its level to a return. Check each strip
    // separately so a correct Main meter cannot mask a stale source meter.
    for (id, params, source, back, main) in [
        ("track.setVolume", json!({"tracks":[1],"db":-12,"gesture":"g"}), [-24.; 2], [-30.1; 2], [-20.5; 2]),
        ("track.setPan", json!({"tracks":[1],"pan":0.5,"gesture":"g"}), [-17.4, -9.7], [-23.4, -15.7], [-13.9, -6.2]),
        ("track.setSend", json!({"track":1,"return":3,"level":-12,"gesture":"g"}), [-12.; 2], [-24.; 2], [-10.1; 2]),
        ("track.setVolume", json!({"tracks":[3],"db":-12,"gesture":"g"}), [-12.; 2], [-30.1; 2], [-11.; 2]),
        ("track.setPan", json!({"tracks":[3],"pan":0.5,"gesture":"g"}), [-12.; 2], [-23.4, -15.7], [-10., -7.7]),
        ("mixer.setMainVolume", json!({"db":-12,"gesture":"g"}), [-12.; 2], [-18.1; 2], [-20.5; 2]),
        (
            "automation.addPoint",
            json!({"track":1,"param":"volume","beat":0,"value":-12}),
            [-24.; 2],
            [-30.1; 2],
            [-20.5; 2],
        ),
        (
            "automation.addPoint",
            json!({"track":1,"param":"pan","beat":0,"value":0.5}),
            [-17.4, -9.7],
            [-23.4, -15.7],
            [-13.9, -6.2],
        ),
    ] {
        let mut p = project_built(1.0);
        p.channels.push(Channel { role: ChannelRole::Master, ..Channel::new(ChannelId(9), "Main") });
        p.channels.push(Channel { role: ChannelRole::Effect, ..Channel::new(ChannelId(3), "Return") });
        p.tracks.push(Track { channel: Some(ChannelId(3)), ..Track::new(TrackId(3), "Return") });
        p.channels[0].sends.push(Send { target: ChannelId(3), level: 0.5, pre_fader: false });
        let p = suhina_test_support::with_ids(p);
        let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
        let mut session = crate::support::toned(p);
        session.attach_player(Player::new(renderer.controller(), None));
        run(&mut session, "transport.play", json!({})).unwrap();
        let mut block = [0f32; 1024];
        for _ in 0..24 {
            renderer.process(&mut block);
        }
        run(&mut session, id, params.clone()).unwrap();
        for end in [false, true] {
            if end {
                run(&mut session, "history.endGesture", json!({"gesture":"g"})).unwrap();
            }
            // Let the old peak fall away at the meter's normal decay rate.
            for _ in 0..160 {
                renderer.process(&mut block);
            }
            let l = run(&mut session, "mixer.levels", json!({})).unwrap();
            assert_eq!(l["tracks"][0]["peak_db"], json!(source), "{id} {params}");
            assert_eq!(l["tracks"][2]["peak_db"], json!(back), "{id} {params}");
            assert_eq!(l["main"]["peak_db"], json!(main), "{id} {params}");
        }
    }
}

#[test]
fn live_child_pan_and_volume_reach_the_group_meter_once() {
    let mut session = crate::support::toned(project(1.0));
    let group = run(&mut session, "track.group", json!({"tracks":[1],"name":"Bus"})).unwrap()["track"].clone();
    run(&mut session, "track.setVolume", json!({"tracks":[group],"db":-6})).unwrap();
    let mut renderer = Renderer::stopped(session.project(), &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    session.attach_player(Player::new(renderer.controller(), None));
    run(&mut session, "transport.play", json!({})).unwrap();
    let mut block = [0f32; 1024];
    for _ in 0..24 {
        renderer.process(&mut block);
    }
    run(&mut session, "track.setPan", json!({"tracks":[1],"pan":0.5})).unwrap();
    run(&mut session, "track.setVolume", json!({"tracks":[1],"db":-6})).unwrap();
    for _ in 0..160 {
        renderer.process(&mut block);
    }
    let l = run(&mut session, "mixer.levels", json!({})).unwrap();
    let rows = l["tracks"].as_array().unwrap();
    let strip = |id| &rows.iter().find(|row| row["track"] == id).unwrap()["peak_db"];
    assert_eq!(strip(json!(1)), &json!([-23.4, -15.7]));
    assert_eq!(strip(group), &json!([-29.4, -21.7]));
}
