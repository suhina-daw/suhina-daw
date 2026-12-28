// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Audio Units through the real host and the engine's side: the registry scan, one AUv2 effect
//! rendered offline, and one AUv2 instrument played. macOS only: the units come with the system.

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use suhina_engine::{AudioPool, RenderInputs, plugin_devices, render_offline_from};
use suhina_model::*;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_plugins::{Event, Launch, offline};
use suhina_session::{PluginEnv, Session, start_offline, start_offline_device};

fn host() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))
}

#[test]
fn the_registry_scan_finds_the_system_audio_units() {
    let mut catalog = Catalog::new();
    let report = catalog.scan_audio_units(&host(), Duration::from_secs(30));
    assert!(report.read.iter().any(|path| path.to_string_lossy().starts_with("au:")), "{report:?}");
    assert!(
        catalog.plugins().any(|plugin| plugin.format() == "au" && plugin.id == "aufx/lpas/appl"),
        "AULowpass is a system Audio Unit"
    );
}

#[test]
fn a_system_audio_unit_renders_through_the_host() {
    let launch = Launch {
        host: host(),
        plugin: "au:aufx/lpas/appl".into(),
        channels: 2,
        max_frames: 512,
        sample_rate: 48_000.0,
        timeout: Duration::from_secs(30),
        group: None,
        ara: None,
    };
    let input = vec![0.25f32; 2048];
    let rendered = offline::render(launch, &input, 0).unwrap_or_else(|e| panic!("AULowpass did not render: {e}"));
    assert_eq!(rendered.samples.len(), input.len());
    assert!(rendered.samples.iter().any(|sample| sample.abs() > 0.0), "the low-pass passed the input");
}

#[test]
fn an_audio_unit_editor_opens_in_a_window_and_closes() {
    let (mut plugin, mut audio) = {
        let launch = Launch {
            host: host(),
            plugin: "au:aufx/lpas/appl".into(),
            channels: 2,
            max_frames: 512,
            sample_rate: 48_000.0,
            timeout: Duration::from_secs(30),
            group: None,
            ara: None,
        };
        suhina_plugins::Plugin::start(launch).unwrap_or_else(|e| panic!("AULowpass did not start: {e}"))
    };
    let size = plugin.open_editor().unwrap_or_else(|e| panic!("AULowpass editor did not open: {e}"));
    assert!(size.0 > 0 && size.1 > 0, "the editor has a size");
    assert!(plugin.editor_open());
    assert_eq!(plugin.open_editor().unwrap_or_else(|e| panic!("{e}")), size, "the same editor");
    let mut output = [0.0f32; 256];
    let outcome = audio.process(&[0.25f32; 256], &mut output, Duration::from_secs(30));
    assert_eq!(outcome, suhina_ipc::Outcome::Done);
    plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
    assert!(!plugin.editor_open());
    assert_eq!(plugin.open_editor().unwrap_or_else(|e| panic!("{e}")), size, "it opens again");
    plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn an_audio_unit_state_loads_on_a_running_instance_and_renders_again() {
    let (mut plugin, mut audio) = suhina_plugins::Plugin::start(Launch {
        host: host(),
        plugin: "au:aufx/lpas/appl".into(),
        channels: 2,
        max_frames: 512,
        sample_rate: 48_000.0,
        timeout: Duration::from_secs(30),
        group: None,
        ara: None,
    })
    .unwrap_or_else(|e| panic!("AULowpass did not start: {e}"));
    let state = plugin.save_state().unwrap_or_else(|e| panic!("{e}"));
    plugin.load_state(state).unwrap_or_else(|e| panic!("{e}"));
    // The host stops and restarts the audio thread around the state; the link still answers.
    let mut output = [0.0f32; 256];
    let outcome = audio.process(&[0.25f32; 256], &mut output, Duration::from_secs(30));
    assert_eq!(outcome, suhina_ipc::Outcome::Done, "the audio thread did not start again after the state");
    assert!(output.iter().any(|sample| sample.abs() > 0.0), "the low-pass produced no sound after the state load");
}

/// AUMIDISynth is a system instrument, not just an effect: notes and their releases reach it,
/// and it makes sound from them.
#[test]
fn a_system_audio_unit_instrument_plays_a_note() {
    let launch = Launch {
        host: host(),
        plugin: "au:aumu/msyn/appl".into(),
        channels: 2,
        max_frames: 512,
        sample_rate: 48_000.0,
        timeout: Duration::from_secs(30),
        group: None,
        ara: None,
    };
    let input = vec![0.0f32; 48_000 * 2];
    let events = [Event::note_on(0, 0, 60, 0.8), Event::note_off(24_000, 0, 60, 0.0)];
    let rendered = offline::render_with_events(launch, None, &input, &events, 24_000)
        .unwrap_or_else(|e| panic!("AUMIDISynth did not render: {e}"));
    assert!(rendered.samples.iter().any(|sample| sample.abs() > 1e-4), "AUMIDISynth made sound from the note");
}

/// A catalog with just the system AULowpass, for a project that uses it.
fn au_catalog() -> Catalog {
    let mut catalog = Catalog::new();
    let info = PluginInfo {
        path: PathBuf::from("au:aufx/lpas/appl"),
        id: "aufx/lpas/appl".into(),
        name: "AULowpass".into(),
        vendor: "Apple".into(),
        version: "1".into(),
        features: vec!["audio-effect".into()],
        replaces: Vec::new(),
        ara: false,
    };
    catalog.insert(info.path.clone(), vec![info]);
    catalog
}

fn au_env() -> Arc<PluginEnv> {
    Arc::new(PluginEnv::new(au_catalog(), host()))
}

/// One note-playing track with AULowpass on its channel.
fn au_project() -> Project {
    let length = 1.0;
    let note = Note {
        time: 0.0,
        duration: 0.5,
        key: 69,
        velocity: 1.0,
        release_velocity: 0.5,
        channel: 0,
        muted: false,
        velocity_range: 0,
        expression: None,
    };
    let device = Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: "AULowpass".into(),
        kind: DeviceKind::Au { id: "aufx/lpas/appl".into() },
        enabled: true,
        state: None,
        params: Vec::new(),
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    };
    Project {
        tracks: vec![Track {
            folder: false,
            frozen: false,
            bus: false,
            among_tracks: false,
            crossfade_assign: Default::default(),
            id: TrackId(1),
            name: "T".into(),
            color: None,
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            parent: None,
            midi_input: Default::default(),
            midi_output: Default::default(),
            audio_input: Default::default(),
            extensions: Extensions::default(),
        }],
        channels: vec![Channel {
            id: ChannelId(1),
            name: "C".into(),
            role: ChannelRole::Regular,
            volume: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            cue: false,
            output: None,
            sends: Vec::new(),
            devices: vec![device],
            extensions: Extensions::default(),
            automation: Vec::new(),
        }],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![note].into()) }].into(),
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
                }],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

/// An AU effect in a project survives save and reopen, keeps its state, and renders after the
/// reopen.
#[test]
fn an_audio_unit_project_saves_reopens_and_restores_its_state() {
    let mut project = au_project();
    let env = au_env();
    let key = plugin_devices(&project).first().map(|device| device.key).unwrap_or_else(|| panic!("no device"));
    let mut started = start_offline_device(&project, &AudioPool::new(), &env, key, 48_000, None)
        .unwrap_or_else(|e| panic!("AULowpass did not start: {e}"))
        .unwrap_or_else(|| panic!("AULowpass was not found"));
    let id = started.control.params().unwrap_or_else(|e| panic!("{e}"))[0].id;
    let info = started.control.set_param(id, 0.25).unwrap_or_else(|e| panic!("{e}"));
    let wanted = info.value;
    let state = started.control.save_state().unwrap_or_else(|e| panic!("{e}"));
    project.channels[0].devices[0].state = Some(state.data.into());
    drop(started);

    let folder = std::env::temp_dir().join(format!("suhina-au-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("au.suhina");
    Session::new(project).save(&path, false).unwrap_or_else(|e| panic!("{e}"));
    let (session, warnings) = Session::open(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    let reopened = session.project();
    assert!(matches!(reopened.channels[0].devices[0].kind, DeviceKind::Au { .. }));
    let key = plugin_devices(reopened).first().map(|device| device.key).unwrap_or_else(|| panic!("no device"));
    let mut started = start_offline_device(reopened, &AudioPool::new(), &env, key, 48_000, None)
        .unwrap_or_else(|e| panic!("AULowpass did not reopen: {e}"))
        .unwrap_or_else(|| panic!("AULowpass was not found after reopening"));
    let restored = started
        .control
        .params()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|param| param.id == id)
        .unwrap_or_else(|| panic!("no parameter {id}"));
    assert!((restored.value - wanted).abs() < 1e-6, "state restored {} not {wanted}", restored.value);
    drop(started);

    let started = start_offline(reopened, &AudioPool::new(), &env, 48_000);
    assert_eq!(started.running(), 1, "{:?}", started.notices);
    let rendered = render_offline_from(
        reopened,
        RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(started.plugins),
        48_000,
        512,
        None,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(rendered.iter().any(|sample| sample.abs() > 1e-4), "AULowpass passed a note through");
    let _ = std::fs::remove_dir_all(&folder);
}
