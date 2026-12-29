// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The VST2 host through the engine's whole boundary, with the built-in mock: a host process
//! started, the instance loaded over the control protocol, blocks with events and automation
//! through the link, parameters, state as the standard bank, and the edit a plug-in reports
//! of itself. Everything here is behind the `vst2` feature, as the host is (ADR 0022); the
//! mock stands for an installed plug-in, so these prove the boundary, and the *assumed*
//! interface facts are settled by the ignored probe test.
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions
#![cfg(feature = "vst2")]

mod common;

use common::user_closes_windows;

use std::path::PathBuf;
use std::time::Duration;

use suhina_ipc::{Event, EventKind, Outcome};
use suhina_plugins::{Launch, Plugin};

/// How long anything waits for the host process.
const PATIENT: Duration = Duration::from_secs(20);
/// The gain the mock starts with, and the one its idle knob turns it to.
const DEFAULT_GAIN: f32 = 0.5;
/// The latency the mock reports, in the field the host assumes holds it.
const LATENCY: u32 = 32;

/// The mock, loaded into a host process of its own.
fn start() -> (Plugin, suhina_plugins::PluginAudio) {
    let launch = Launch {
        host: PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host")),
        plugin: "test:vst2".into(),
        channels: 2,
        max_frames: 256,
        sample_rate: 48_000.0,
        timeout: PATIENT,
        group: None,
        ara: None,
    };
    let (plugin, audio) = Plugin::start(launch).unwrap_or_else(|e| panic!("{e}"));
    (plugin, audio)
}

/// One block through the link, with `events` at their frames.
fn block(audio: &mut suhina_plugins::PluginAudio, input: &[f32], events: &[Event]) -> Vec<f32> {
    let mut output = vec![0.0f32; input.len()];
    let mut all: Vec<Event> =
        vec![Event { frame: 0, note: -1, kind: EventKind::Transport { playing: true, position: 0 } }];
    all.extend(events.iter().copied());
    assert_eq!(audio.process_with_events(input, &all, &mut output, PATIENT), Outcome::Done, "the block came back");
    output
}

/// The mock loads over the boundary, plays a block with its gain, a note at its frame, and
/// follows a parameter the block carries.
#[test]
fn the_mock_runs_through_the_boundary() {
    let (mut plugin, mut audio) = start();
    assert_eq!(plugin.latency(), LATENCY, "the latency the assumed field holds");

    let params = plugin.params().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name, "Gain");
    assert_eq!(params[0].value, f64::from(DEFAULT_GAIN));

    let input: Vec<f32> = (0..512).map(|i| (i % 24) as f32 / 24.0).collect();
    let output = block(&mut audio, &input, &[]);
    for (out, sample) in output.iter().zip(&input) {
        assert!((out - sample * DEFAULT_GAIN).abs() < 1e-6, "{out} vs {sample}");
    }

    // A note at its frame, as `test:vst3` plays it, so either format's events path is
    // audible through the same boundary.
    let note = Event { frame: 10, note: -1, kind: EventKind::NoteOn { channel: 0, key: 60, velocity: 1.0 } };
    let output = block(&mut audio, &input, &[note]);
    assert!((output[10 * 2] - input[10 * 2] * DEFAULT_GAIN - 1.0).abs() < 1e-6, "{}", output[20]);
    assert!((output[11 * 2] - input[11 * 2] * DEFAULT_GAIN).abs() < 1e-6, "only the note's frame");

    // A parameter the block carries (automation) reaches the plug-in before its audio.
    let change = Event { frame: 0, note: -1, kind: EventKind::Param { id: 0, value: 0.9 } };
    let output = block(&mut audio, &input, &[change]);
    for (out, sample) in output.iter().zip(&input) {
        assert!((out - sample * 0.9).abs() < 1e-6, "{out} vs {sample}");
    }
}

/// A state saved as the standard bank comes back through a second instance, both bank forms:
/// the plug-in's own chunk, and a program bank's values set as parameters.
#[test]
fn a_state_round_trips_over_the_boundary() {
    let (mut plugin, _audio) = start();
    plugin.set_param(0, 0.25).unwrap_or_else(|e| panic!("{e}"));
    let state = plugin.save_state().unwrap_or_else(|e| panic!("{e}"));
    let bank = state.data.clone();
    assert_eq!(&bank[..4], b"CcnK", "the standard bank");
    assert_eq!(&bank[8..12], b"FBCh", "the mock has a chunk");
    assert_eq!(suhina_plugins::vst2::chunk(&bank), Some(0.25f32.to_le_bytes().to_vec().as_slice()));

    let (mut reopened, _audio) = start();
    reopened.load_state(state).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reopened.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.25);

    // A program bank, as an imported project holds one.
    let preset = suhina_plugins::vst2::Preset {
        kind: suhina_plugins::vst2::PROGRAM_BANK,
        id: 7,
        version: 1,
        programs: 1,
        current: 0,
        parameters: 1,
        little_endian: false,
    };
    let mut buffer = vec![0u8; 28];
    buffer.extend_from_slice(&0.75f32.to_bits().to_be_bytes());
    let program_bank = suhina_plugins::vst2::bank(&preset, &buffer).unwrap_or_else(|e| panic!("{e}"));
    reopened.load_state(program_bank).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reopened.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.75);
}

/// A state given to the running plug-in takes and is NOT reported back as a parameter
/// change: reading a state is neither a change nor an undo step (ADR 0010 decision 7), so a
/// project that opens does not mark itself unsaved through its plug-in's own report of the
/// restored value.
#[test]
fn a_state_given_to_a_running_plug_in_is_not_reported_as_an_edit() {
    let (mut plugin, _audio) = start();
    let bank = suhina_plugins::vst2::bank(
        &suhina_plugins::vst2::Preset {
            kind: suhina_plugins::vst2::CHUNK_BANK,
            id: 7,
            version: 1,
            programs: 1,
            current: 0,
            parameters: 1,
            little_endian: false,
        },
        &0.25f32.to_le_bytes(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    plugin.load_state(bank).unwrap_or_else(|e| panic!("{e}"));
    // The value took (the listing reads it) and no edit comes back for it.
    assert_eq!(plugin.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.25);
    // Two round trips: the host's main loop has run a whole turn, its reports sent, by the second.
    assert!(plugin.ping() && plugin.ping());
    assert!(plugin.take_param_edits().is_empty(), "the restore is not an edit");
}

// ---- The acceptance test -------------------------------------------------------------------

use std::sync::Arc;

use serde_json::json;
use suhina_engine::{AudioPool, RenderInputs, Renderer, render_offline, render_offline_from};
use suhina_model::*;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_session::{Player, PluginEnv, Session, start_offline};

const SR: u32 = 48_000;

/// The gain the project's saved bank holds.
const SAVED_GAIN: f32 = 0.25;

/// The catalog with the scanned VST2 plug-in and no VST3 or CLAP copy of it.
fn vst2_env() -> Arc<PluginEnv> {
    let path = PathBuf::from("test:vst2");
    let info = PluginInfo {
        path: path.clone(),
        id: "53685447".into(),
        name: "Suhina Test Gain".into(),
        vendor: "Suhina".into(),
        version: "1".into(),
        features: vec!["audio-effect".into(), "stereo".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    catalog.insert(path.clone(), vec![info]);
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

/// A project as an imported one is saved: a note track, and the plug-in on its channel as a
/// VST2 device with its id and its saved state, the standard bank.
fn project() -> Project {
    let state = suhina_plugins::vst2::bank(
        &suhina_plugins::vst2::Preset {
            kind: suhina_plugins::vst2::CHUNK_BANK,
            id: 0x5368_5447,
            version: 1,
            programs: 1,
            current: 0,
            parameters: 1,
            little_endian: false,
        },
        &SAVED_GAIN.to_le_bytes(),
    )
    .unwrap_or_default();
    let note = Note::new(0.0, 0.5, 69, 1.0);
    Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "T")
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
            devices: vec![Device {
                instrument: false,
                inputs: Vec::new(),
                id: Default::default(),
                name: "Suhina Test Gain".into(),
                kind: DeviceKind::Vst2 { id: 0x5368_5447, inputs: None },
                enabled: true,
                state: Some(state.into()),
                params: Vec::new(),
                hidden_params: Vec::new(),
                knob_params: Vec::new(),
                clip_host: false,
                extensions: Extensions::default(),
                automation: Vec::new(),
            }],
            extensions: Extensions::default(),
            automation: Vec::new(),
        }],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "c".into(),
            length: 1.0,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![note].into()) }].into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "l".into(),
                track: Some(TrackId(1)),
                clips: vec![Clip::new(ContentId(1), 0.0, 1.0)],
            }],
            markers: Vec::new().into(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

/// The bank's chunk a project's device state holds, as a gain.
fn saved_gain(project: &Project) -> Option<f32> {
    let state = project.channels[0].devices[0].state.as_deref()?;
    let bytes: [u8; 4] = suhina_plugins::vst2::chunk(state)?.try_into().ok()?;
    Some(f32::from_le_bytes(bytes))
}

/// Only the stereo entry runs. Resolving by id alone would try the missing mono library first.
#[test]
fn playback_and_rendering_use_the_selected_vst2_build() {
    let mut env = vst2_env();
    let catalog = &mut Arc::get_mut(&mut env).unwrap().catalog;
    let stereo = catalog.plugins().next().unwrap().clone();
    let mut mono = stereo.clone();
    mono.path = "missing-mono".into();
    mono.path.set_extension(if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    });
    mono.features = vec!["audio-effect".into(), "mono".into()];
    catalog.insert(mono.path.clone(), vec![mono]);
    catalog.insert(stereo.path.clone(), vec![stereo]);

    let mut project = project();
    project.channels[0].devices[0].kind = DeviceKind::Vst2 { id: 0x5368_5447, inputs: Some(Vst2Inputs::Stereo) };
    project.assign_ids().unwrap();
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env.clone());
    session.wait_for_plugins();
    let heard = session.execute("device.plugin", &json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(heard["status"], "running", "{heard}");
    let rendered = start_offline(session.project(), session.audio(), &env, SR);
    assert_eq!(rendered.running(), 1, "{:?}", rendered.notices);
}

/// The central test of #1066: a project naming a VST2 plug-in that only exists as VST2 opens,
/// the installed plug-in loads with its saved settings, plays with them, and the state read
/// back is the settings, unchanged, to save.
#[test]
fn a_project_s_vst2_plug_in_plays_with_its_saved_settings() {
    let mut project = project();
    assert_eq!(project.assign_ids(), Ok(()));
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project.clone());
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(vst2_env());
    let device = json!({ "track": 1, "device": 0 });
    // The device is found and starts — the direct host, no VST3 or CLAP copy standing in.
    // The start itself is bounded by the launch's timeout, so this only waits for its answer.
    session.wait_for_plugins();
    let heard = session.execute("device.plugin", &device).unwrap();
    assert_eq!(heard["status"], "running", "the device got going: {heard}");
    assert_eq!(heard["plugin"]["found"], "itself", "the VST2 plug-in itself, not a stand-in: {heard}");

    // It plays with the saved settings: the render's gain is the bank's.
    let gain = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let started = start_offline(session.project(), &AudioPool::new(), &vst2_env(), SR);
    assert_eq!(started.running(), 1, "{:?}", started.notices);
    let wet = render_offline_from(
        session.project(),
        RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(started.plugins),
        SR,
        256,
        None,
    )
    .unwrap_or_default();
    let dry = render_offline(session.project(), SR, 256, suhina_session::devices()).unwrap_or_default();
    assert!(gain(&dry) > 0.1, "the note plays without the plug-in");
    assert!((gain(&wet) / gain(&dry) - SAVED_GAIN).abs() < 1e-4, "the saved gain is the one it plays with");

    // The state read back, to save, is the settings — the same bank, and no undo step of its
    // own.
    let heard = session.project_as_heard();
    assert_eq!(saved_gain(&heard), Some(SAVED_GAIN));
    assert!(!session.can_undo());
}

// ---- The editor ----------------------------------------------------------------------------

/// The editor the mock declares, as `effEditGetRect`'s assumed shape reads it.
const EDITOR_SIZE: (u32, u32) = (300, 200);

/// The editor window code needs a display; on this runner there is one (Windows, or Linux
/// under Xvfb), the check runs, macOS checks editors by hand (its editor tests open with the
/// build's own window code, which the CI check job runs the Linux/Windows arms of).
fn window_system() -> bool {
    cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()))
}

/// The mock's editor opens in a window of its own at the size its rect declared, stays open
/// across the boundary, and closes, its window taken down.
#[test]
fn the_mock_s_editor_opens_and_closes() {
    if !window_system() {
        eprintln!("no window system for editors; the editor part is skipped here");
        return;
    }
    let (mut plugin, _audio) = start();
    let (width, height) = plugin.open_editor().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((width, height), EDITOR_SIZE, "the size the rect declared");
    assert!(plugin.editor_open(), "the editor is open as the engine sees it");
    assert_eq!(plugin.editor_size(), Some(EDITOR_SIZE));
    plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
    assert!(!plugin.editor_open(), "closed as the engine sees it");
}

/// The editor the user closed from its own window goes down as a close through the engine
/// does: the host takes the editor down when the window asks to close — the op-code out, the
/// window off the screen, the engine told — so "Open Editor" is live again. Whether the test
/// can ask the close from here is *user_closes_windows'*; where it cannot (macOS: another
/// process's window is beyond its reach), the close is the engine's own, and a real plug-in
/// there is the hand check.
#[test]
fn the_editor_the_user_closed_is_taken_down_and_opens_again() {
    if !window_system() {
        eprintln!("no window system for editors; the editor part is skipped here");
        return;
    }
    let (mut plugin, _audio) = start();
    plugin.open_editor().unwrap_or_else(|e| panic!("{e}"));
    assert!(plugin.editor_open(), "opened");
    if user_closes_windows() {
        common::close_editor_window(plugin.process_id());
        // The close is queued for the window now. Two round trips: the host's main loop has run
        // a whole turn over it, and said so, by the second.
        assert!(plugin.ping() && plugin.ping());
        assert!(!plugin.editor_open(), "the editor the user closed closed for the host");
    } else {
        plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
        assert!(!plugin.editor_open());
    }
    // And the editor opens again: the one it had is gone, so the open asks the plug-in
    // afresh — the window of its own, the size the rect declares.
    let (width, height) = plugin.open_editor().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((width, height), EDITOR_SIZE, "the size the rect declared");
    assert!(plugin.editor_open());
    assert_eq!(plugin.editor_size(), Some(EDITOR_SIZE));
    plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
    assert!(!plugin.editor_open(), "closed once more, as the engine sees it");
}

/// An embedded editor opens (Windows and X11; macOS reports its own kind and the rack falls
/// back once to a window of its own, ADR 0006) and takes the placement.
#[test]
fn the_mock_s_embedded_editor_opens_and_takes_its_placement() {
    if !window_system() {
        eprintln!("no window system for editors; the editor part is skipped here");
        return;
    }
    let parent = common::ParentWindow::open();
    let (mut plugin, _audio) = start();
    if !common::embeds_editors_here() {
        let refused = plugin.open_editor_embedded(parent.id()).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(refused.contains("window of its own"), "the embedded open says why it cannot: {refused:?}");
        return;
    }
    let (width, height) = plugin.open_editor_embedded(parent.id()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((width, height), EDITOR_SIZE, "the size the rect declared");
    let placement = suhina_plugins::Placement {
        x: 0,
        y: 0,
        clip_x: 0,
        clip_y: 0,
        clip_width: 100,
        clip_height: 100,
        menus: [[0; 4]; 4],
    };
    assert!(plugin.place_editor(placement).unwrap_or_else(|e| panic!("{e}")), "the placement went out");
    assert!(plugin.fit_editor(EDITOR_SIZE.0, EDITOR_SIZE.1).unwrap_or_else(|e| panic!("{e}")), "the fit went out");
    plugin.close_editor().unwrap_or_else(|e| panic!("{e}"));
}

/// The mock plug-in's id, `ShTG`.
const MOCK_ID: u32 = u32::from_be_bytes(*b"ShTG");

/// An `.fxp` file of `kind` for plug-in `id`: the header, the name, then `rest`.
fn fxp_for(id: u32, kind: &[u8; 4], count: u32, rest: &[u8]) -> Vec<u8> {
    let mut out = b"CcnK".to_vec();
    out.extend_from_slice(&u32::try_from(4 * 5 + 28 + rest.len()).unwrap().to_be_bytes());
    out.extend_from_slice(kind);
    for value in [1, id, 1, count] {
        out.extend_from_slice(&u32::to_be_bytes(value));
    }
    out.extend_from_slice(&[0; 28]);
    out.extend_from_slice(rest);
    out
}

/// An `.fxp` file of `kind` for the mock plug-in.
fn fxp(kind: &[u8; 4], count: u32, rest: &[u8]) -> Vec<u8> {
    fxp_for(MOCK_ID, kind, count, rest)
}

/// A single program, as an `.fxp` file holds it, loads: a program chunk (`FPCh`) through
/// `effSetChunk`, a program of values (`FxCk`) as parameters; one cut short is refused (#1167).
#[test]
fn a_single_program_loads_as_a_chunk_or_as_values() {
    let (mut plugin, _audio) = start();
    let chunk = fxp(b"FPCh", 1, &[&4u32.to_be_bytes()[..], &0.375f32.to_le_bytes()].concat());
    plugin.load_state(chunk.clone()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plugin.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.375);
    let values = fxp(b"FxCk", 1, &0.625f32.to_be_bytes());
    plugin.load_state(values).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plugin.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.625);
    assert!(plugin.load_state(chunk[..chunk.len() - 2].to_vec()).is_err(), "cut short");
    assert_eq!(plugin.params().unwrap_or_else(|e| panic!("{e}"))[0].value, 0.625);
}

/// A program of values made for another plug-in, or for one with other parameters, sets nothing
/// and is refused (#1167).
#[test]
fn a_program_for_another_plug_in_or_other_parameters_is_refused() {
    let (mut plugin, _audio) = start();
    let value = |plugin: &mut Plugin| plugin.params().unwrap_or_else(|e| panic!("{e}"))[0].value;
    let before = value(&mut plugin);
    let other = fxp_for(MOCK_ID + 1, b"FxCk", 1, &0.875f32.to_be_bytes());
    assert!(plugin.load_state(other).is_err(), "another plug-in's program");
    // A chunk program too: the plug-in's own state, not for any other.
    let chunk = fxp_for(MOCK_ID + 1, b"FPCh", 1, &[&4u32.to_be_bytes()[..], &0.25f32.to_le_bytes()].concat());
    assert!(plugin.load_state(chunk).is_err(), "another plug-in's chunk program");
    let two = fxp(b"FxCk", 2, &[&0.875f32.to_be_bytes()[..], &0.5f32.to_be_bytes()].concat());
    assert!(plugin.load_state(two).is_err(), "a program of two parameters");
    assert_eq!(value(&mut plugin), before);
}
