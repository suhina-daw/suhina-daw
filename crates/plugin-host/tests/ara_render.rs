// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A stage render through a real plug-in host: the saved settings bring a latency that is
//! settled once before the stage is planned, so the events, frame count and skip all use it.
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use suhina_engine::{AudioData, AudioPool, Renderer};
use suhina_model::*;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_session::{Player, PluginEnv, Session};

const SR: u32 = 48_000;
const DELAY: u32 = 3000;

/// The project and its decoded clip audio: one audio clip of `length` beats through a clip host
/// whose saved settings make it delay by `DELAY` frames.
fn project(length: f64) -> (Project, AudioPool, ClipId) {
    let region = AudioRegion {
        file: "take.wav".into(),
        absolute_file: None,
        sample_rate: Some(SR),
        channels: Some(2),
        duration_seconds: Some(2.0),
        stream: None,
    };
    let mut host = Device::new("Test delay tone", DeviceKind::Clap { id: "clap-delay-tone".into() });
    host.clip_host = true;
    host.state = Some(DELAY.to_le_bytes().to_vec().into());
    let mut channel = Channel::new(ChannelId(1), "C");
    channel.devices.push(host);
    let mut project = Project {
        tracks: vec![Track {
            content: ContentKinds { audio: true, notes: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "T")
        }],
        channels: vec![channel],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length,
            lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "l".into(),
                track: Some(TrackId(1)),
                clips: vec![Clip::new(ContentId(1), 0.0, length)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    assert_eq!(project.assign_ids(), Ok(()));
    let host_id = project.channels[0].devices[0].id;
    let clip_id = project.arrangement.lanes[0].clips[0].id;
    project.arrangement.lanes[0].clips[0].ara = Some(host_id);
    let mut audio = AudioPool::new();
    audio.files.insert(
        "take.wav".into(),
        Arc::new(AudioData { sample_rate: SR, channels: 2, samples: vec![0.1; SR as usize * 2] }),
    );
    (project, audio, clip_id)
}

/// Starts the clip host live, as the window does before a stage render reads its edit. `name`
/// keeps each test's folder its own: the tests run in parallel, and the clock can give both
/// the same time.
fn start(name: &str, project: Project, audio: AudioPool) -> (Session, Renderer, PathBuf) {
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(project);
    session.set_audio(audio);
    let dir = std::env::temp_dir().join(format!("suhina-ara-plan-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    session.save(&dir.join("song.suhina"), false).unwrap();
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    let notices = session.wait_for_plugins();
    let status = session.plugin_report(TrackId(1), 0).map(|r| r.status);
    assert_eq!(status, Some(suhina_session::PluginStatus::Running), "the test plug-in did not start: {notices:?}");
    (session, renderer, dir)
}

fn env() -> Arc<PluginEnv> {
    let path = PathBuf::from("test:clap-delay-tone");
    let info = PluginInfo {
        path: path.clone(),
        id: "clap-delay-tone".into(),
        name: "Test delay tone".into(),
        vendor: "Suhina".into(),
        version: "1".into(),
        features: vec!["audio-effect".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(path, vec![info]);
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

#[test]
fn an_ara_stage_render_plans_with_the_latency_its_saved_settings_bring() {
    let (project, audio, clip_id) = project(4.0);
    let (mut session, _renderer, dir) = start("latency", project, audio);
    let render = session.execute("clip.renderAra", &json!({ "clips": [{ "clip": clip_id.0 }], "device": 0 }));
    let _ = std::fs::remove_dir_all(&dir);
    render.unwrap_or_else(|e| panic!("the ARA stage did not render: {}", e.message()));
    let clip = session.project().clip(clip_id).unwrap();
    let content = session.project().content(clip.content).unwrap();
    let key = content
        .lanes
        .iter()
        .find_map(|lane| match &lane.data {
            LaneData::Audio(region) => Some(region.pool_key().into_owned()),
            _ => None,
        })
        .expect("the rendered stage's audio");
    let data = session.audio().files.get(&key).expect("the rendered audio in the session's pool");
    // Four beats at 120 bpm are 96000 frames; the plug-in's 3000-frame delay is taken out.
    assert_eq!(data.samples.len(), 2 * 96_000);
    assert!(data.samples.iter().all(|s| (s - 0.25).abs() < 1e-4), "the first frame is {}", data.samples[0]);
}

/// A clip at the one-hour limit fits the ARA length check, but with its plug-in's positive
/// latency the render would exceed the one-hour render limit; that is refused before planning
/// its transport events or sizing its buffers.
#[test]
fn a_clip_at_the_hour_limit_is_refused_once_its_latency_is_added() {
    // 7200 beats at 120 bpm are 3600 seconds.
    let (project, audio, clip_id) = project(7200.0);
    let (mut session, _renderer, dir) = start("hour-limit", project, audio);
    let render = session.execute("clip.renderAra", &json!({ "clips": [{ "clip": clip_id.0 }], "device": 0 }));
    let _ = std::fs::remove_dir_all(&dir);
    let error = render.unwrap_err().message().to_owned();
    assert!(
        error.contains("172803000 frames") && error.contains("172800000 frames"),
        "the clip plus latency did not hit the render limit: {error}"
    );
}

#[test]
fn an_ara_print_must_fit_the_project_reader_before_rendering() {
    // At 48 kHz a fifty-minute stereo stage fits the offline budget but not the project reader.
    let (project, audio, clip_id) = project(6000.0);
    let (mut session, _renderer, dir) = start("reopen-limit", project, audio);
    let before = session.project().clone();
    let result = session.execute("clip.renderAra", &json!({ "clips": [{ "clip": clip_id.0 }], "device": 0 }));
    let error = result.unwrap_err().message().to_owned();
    assert!(error.contains("1 GiB"), "{error}");
    assert_eq!(session.project(), &before);
    assert!(!dir.join("ARA").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
