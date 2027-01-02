// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! An export through `export_from` with a real plug-in host process: the plug-in's sound is
//! in the file (not passed through), the export finishes as fast as a render without one, and
//! the hosts stay alive through the render (the controls are not dropped early — dropping them
//! there ended every host process and made each block miss its answer, a 96 s export taking
//! an hour of misses; issue #601's export). The hosts end when the job does. And an export
//! from a session plays the running plug-ins' state as it is now (ADR 0006 decision 5), not
//! the state the project was opened with, without changing anything in the project.

#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use suhina_engine::{AudioPool, DeviceAssets, Renderer, render_offline};
use suhina_media::Trusted;
use suhina_model::*;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_session::{ExportData, Player, PluginEnv, Session, export_from};

/// The gain the VST3 test plug-in starts with, and the one its editor turns it to when it opens.
const DEFAULT_GAIN: f32 = 0.5;
const EDITOR_GAIN: f32 = 0.125;
const SR: u32 = 48_000;
const PATIENT: Duration = Duration::from_secs(20);

/// A catalog with the host's VST3 test plug-in, as an effect with the id `vst3`: a gain.
fn env() -> Arc<PluginEnv> {
    env_of("test:vst3")
}

/// [`env`] with `test:vst3-gate`, the test plug-in whose state reads honour the [`StateGate`]:
/// its host process is born after the gate is named and is no other test's, so the gate holds its
/// reads, and only its reads.
fn gated_env() -> Arc<PluginEnv> {
    env_of("test:vst3-gate")
}

fn env_of(spec: &str) -> Arc<PluginEnv> {
    let path = PathBuf::from(spec);
    let info = PluginInfo {
        path: path.clone(),
        id: "vst3".into(),
        name: "Test vst3".into(),
        vendor: "Suhina".into(),
        version: "1".into(),
        features: vec!["audio-effect".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    catalog.insert(path, vec![info]);
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

/// One note track with the test plug-in after its notes, playing two seconds of them.
fn project() -> Project {
    let note = |time: f64, duration: f64, key: u8, velocity: f32| Note {
        time,
        duration,
        key,
        velocity,
        release_velocity: 0.5,
        channel: 0,
        muted: false,
        velocity_range: 0,
        expression: None,
    };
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
                name: "Test vst3".into(),
                kind: DeviceKind::Clap { id: "vst3".into() },
                enabled: true,
                state: None,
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
            length: 4.0,
            lanes: vec![ContentLane {
                target: None,
                data: LaneData::Notes((0..8).map(|i| note(f64::from(i) * 0.5, 0.4, 43, 0.9)).collect()),
            }]
            .into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "l".into(),
                track: Some(TrackId(1)),
                clips: vec![Clip::new(ContentId(1), 0.0, 4.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

/// The export's peak, over the dry (passed-through) export's peak: the plug-in's gain, and
/// the blocks the render's plug-ins did not answer in time.
fn export_ratio(mut project: Project, plugins: Option<Arc<PluginEnv>>) -> (f32, u64) {
    assert_eq!(project.assign_ids(), Ok(()));
    let data = ExportData {
        warnings: Vec::new(),
        project,
        audio: AudioPool::new(),
        assets: DeviceAssets::new(),
        plugins,
        folder: None,
        trusted: Trusted::default(),
        title: String::new(),
        // The track's notes play as its sine tones through the plug-in effect.
        implicit_tones: true,
        frozen: Default::default(),
    };
    let path = std::env::temp_dir().join(format!("suhina-export-plugin-{}.wav", std::process::id()));
    let params = json!({ "path": path.display().to_string() });
    let summary = export_from(&data, &params).unwrap();
    let peak = summary["peak"].as_f64().unwrap_or(0.0) as f32;
    let misses = summary["misses"].as_u64().unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    (peak, misses)
}

#[test]
fn an_export_plays_the_plugin_and_finishes_like_a_render_without_one() {
    let (dry, dry_misses) = export_ratio(project(), None);
    assert!(dry > 0.1, "the notes sound without the plug-in: {dry}");
    let (wet, wet_misses) = export_ratio(project(), Some(env()));
    // The test plug-in is a gain of a half: its sound is in the file.
    let expected = 0.5 * dry;
    assert!((wet - expected).abs() < 1e-4, "{wet} against {expected}");
    // And no block missed its answer — a miss waits `OFFLINE_TIMEOUT` per block, and the
    // export would take an hour of them. The count, not a duration: a busy runner cannot
    // fail the test.
    assert_eq!(dry_misses, 0);
    assert_eq!(wet_misses, 0, "every block the hosted render sent was answered");
}

/// The peak an export from `session` renders, the file gone once its peak is read.
fn export_peak(session: &mut Session) -> f32 {
    static TRY: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "suhina-export-heard-{}-{}.wav",
        std::process::id(),
        TRY.fetch_add(1, Ordering::Relaxed)
    ));
    let params = json!({ "path": path.display().to_string() });
    let summary = export_from(&session.export_data(), &params).unwrap();
    let _ = std::fs::remove_file(&path);
    summary["peak"].as_f64().unwrap_or(0.0) as f32
}

/// The gain a project holds for its plug-in: its state is the gain as 4 bytes.
fn gain(project: &Project) -> Option<f32> {
    let state = project.channels[0].devices[0].state.as_deref()?;
    Some(f32::from_le_bytes(state.try_into().ok()?))
}

/// The gather a session offers an export over frames: pending while the state reads are out,
/// or ready with the data. The engine's blocks are pumped beside it, as the audio thread does
/// while a window gathers, and `deadline` is the one the caller holds across its frames — the
/// bounded wait's settle runs against it.
fn digs(session: &mut Session, renderer: &mut Renderer, deadline: Instant) -> suhina_session::ExportGather {
    let mut block = vec![0.0f32; 256 * 2];
    renderer.process(&mut block);
    session.gather_export_data(deadline)
}

#[test]
fn an_export_gathers_its_states_over_frames_without_the_window_waiting() {
    // Its lanes, clips and track colors are filled, as a session fills them, so it compares with the session's.
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    opened.fill_track_colors();
    let mut renderer = Renderer::stopped(&opened, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(opened.clone());
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    let device = json!({ "track": 1, "device": 0 });
    let deadline = Instant::now() + Duration::from_secs(30);

    // Before anything runs, a gather settles at once: there is nothing to read.
    assert!(
        matches!(digs(&mut session, &mut renderer, deadline), suhina_session::ExportGather::Ready(_)),
        "nothing runs: the states are as they stand"
    );

    // A frame's work starts the track's plug-in: its control half is out while it loads, and
    // a gather pumped then stays pending without waiting — the caller's frames keep running.
    session.sync_plugins();
    assert!(
        matches!(digs(&mut session, &mut renderer, deadline), suhina_session::ExportGather::Pending),
        "loading keeps the device's control out; the gather does not wait for it"
    );

    // Once it runs, the gather asks for the state (one frame), and the reply is pending
    // without waiting the next one.
    until(&mut session, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });
    assert!(
        matches!(digs(&mut session, &mut renderer, deadline), suhina_session::ExportGather::Pending),
        "the state read is out; the gather does not wait for its reply"
    );
    let data = loop {
        match digs(&mut session, &mut renderer, deadline) {
            suhina_session::ExportGather::Pending => std::thread::sleep(std::time::Duration::from_millis(10)),
            suhina_session::ExportGather::Ready(data) => break data,
        }
    };
    assert_eq!(gain(&data.project), Some(DEFAULT_GAIN), "the state read is in the exported data");
    assert!(data.plugins.is_some());

    // The read changed nothing in the project and recorded no undo step.
    assert!(!session.can_undo());
    assert_eq!(session.project(), &opened);
}

#[test]
fn a_gather_keeps_the_reads_across_a_project_switch() {
    // Its lanes, clips and track colors are filled, as a session fills them, so it compares with the session's.
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    // The project's saved state is the default gain; the plug-in loads with it.
    let gain_bytes = DEFAULT_GAIN.to_le_bytes().to_vec();
    opened.channels[0].devices[0].state = Some(gain_bytes.into());
    let mut projects = suhina_session::Projects::new();
    projects.set_implicit_tones(true);
    let id =
        projects.add(Session::new(opened.clone()), Some("gain".into())).map_err(|e| e.message().to_string()).unwrap();
    let mut renderer = Renderer::stopped(&opened, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let device = json!({ "track": 1, "device": 0 });
    projects.get_mut(id).unwrap().attach_player(Player::new(renderer.controller(), None));
    projects.get_mut(id).unwrap().rack_mut().set_env(env());
    projects.get_mut(id).unwrap().sync_plugins();
    until_with_projects(&mut projects, id, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });

    // The user changes the plug-in's gain in its editor without touching the project: the
    // running state (0.125) differs from the saved one (0.5). Editors open on Windows, and on
    // Linux with an X server.
    let editors =
        cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()));
    if !editors {
        eprintln!("no display for editors; the switch part is skipped");
        return;
    }
    projects.get_mut(id).unwrap().execute("device.openEditor", &device).unwrap();
    until_with_projects(&mut projects, id, &mut renderer, "the edit reaching the plug-in", |s| {
        gain(&s.project_as_heard()) == Some(EDITOR_GAIN)
    });
    projects.get_mut(id).unwrap().execute("device.closeEditor", &device).unwrap();

    // The export's gather goes out, and the project is switched from while the read is out:
    // the switch detaches the player, which stops the plug-ins and takes the instances, the
    // read's worker still holding its control. The gather keeps the read's answer — what is
    // heard — and not the saved state the fallback would hold.
    let deadline = Instant::now() + Duration::from_secs(30);
    assert!(
        matches!(digs(projects.get_mut(id).unwrap(), &mut renderer, deadline), suhina_session::ExportGather::Pending),
        "the read is out"
    );
    let other = projects_add_other(&mut projects);
    projects.switch(other).unwrap();
    let data = loop {
        match digs(projects.get_mut(id).unwrap(), &mut renderer, deadline) {
            suhina_session::ExportGather::Pending => std::thread::sleep(std::time::Duration::from_millis(10)),
            suhina_session::ExportGather::Ready(data) => break data,
        }
    };
    assert_eq!(gain(&data.project), Some(EDITOR_GAIN), "the read's answer, not the saved state");
    assert!(data.warnings.is_empty(), "a successful detached read must not time out: {:?}", data.warnings);
    assert!(!projects.get_mut(id).unwrap().can_undo());
}

/// A second project to switch to: an empty one, with the same display name as the first, so
/// the routing is caught if it ever goes by name instead of by id.
fn projects_add_other(projects: &mut suhina_session::Projects) -> suhina_session::ProjectId {
    projects
        .add(Session::new(suhina_session::blank_project()), Some("gain".into()))
        .map_err(|e| e.message().to_string())
        .unwrap()
}

/// Plays the active project's frames while its session looks after its plug-ins, until `done`
/// holds.
fn until_with_projects(
    projects: &mut suhina_session::Projects,
    id: suhina_session::ProjectId,
    renderer: &mut Renderer,
    what: &str,
    mut done: impl FnMut(&mut Session) -> bool,
) {
    let deadline = Instant::now() + PATIENT;
    let mut block = vec![0.0f32; 256 * 2];
    loop {
        let session = projects.get_mut(id).unwrap();
        session.sync_plugins();
        renderer.process(&mut block);
        if done(session) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_cancelled_gather_starts_nothing_on_a_late_reply() {
    // Its lanes, clips and track colors are filled, as a session fills them, so it compares with the session's.
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    opened.fill_track_colors();
    let mut renderer = Renderer::stopped(&opened, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(opened.clone());
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(gated_env());
    // The gate is known before the plug-in's host process is born, which inherits it.
    let mut gate = StateGate::new();
    let device = json!({ "track": 1, "device": 0 });
    let deadline = Instant::now() + Duration::from_secs(30);
    session.sync_plugins();
    until(&mut session, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });

    // The read is out and held out, so the cancel happens while it is genuinely out, not
    // racing its answer; the late reply then lands and starts nothing — the round is gone
    // with the cancel.
    gate.hold();
    assert!(matches!(digs(&mut session, &mut renderer, deadline), suhina_session::ExportGather::Pending));
    session.cancel_export_gather();
    gate.release();
    std::thread::sleep(Duration::from_millis(400));
    // A later export gathers its own round, and its read answers it: the job was cleaned up.
    let data = loop {
        match digs(&mut session, &mut renderer, deadline) {
            suhina_session::ExportGather::Pending => std::thread::sleep(std::time::Duration::from_millis(10)),
            suhina_session::ExportGather::Ready(data) => break data,
        }
    };
    assert_eq!(gain(&data.project), Some(DEFAULT_GAIN), "the later gather's own read answered");
    assert!(!session.can_undo());
    assert_eq!(session.project(), &opened);
}

#[test]
fn a_gather_past_its_deadline_says_which_plug_in_did_not_answer() {
    // Its lanes, clips and track colors are filled, as a session fills them, so it compares with the session's.
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    let mut renderer = Renderer::stopped(&opened, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(opened.clone());
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(gated_env());
    // The gate is known before the plug-in's host process is born, which inherits it.
    let mut gate = StateGate::new();
    session.sync_plugins();
    until(&mut session, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &json!({ "track": 1, "device": 0 })).unwrap()["status"] == "running"
    });

    // The read goes out and is held out (the start's own read was answered before the
    // plug-in ran), and the caller's deadline is already past: the round settles on the
    // launch-time fallback, and says which plug-in did not answer.
    gate.hold();
    let gone = Instant::now();
    let mut block = vec![0.0f32; 256 * 2];
    renderer.process(&mut block);
    assert!(
        matches!(session.gather_export_data(gone), suhina_session::ExportGather::Pending),
        "the first call launches the round"
    );
    renderer.process(&mut block);
    let suhina_session::ExportGather::Ready(data) = session.gather_export_data(gone) else {
        panic!("an expired gather must settle");
    };
    gate.release();
    let notices = data.warnings;
    assert!(
        notices
            .iter()
            .any(|n| n.contains("Test vst3 did not answer in time; the settings read are the last ones it gave")),
        "{notices:?}"
    );
    assert!(!session.can_undo());
}

/// The test plug-in's state-read gate (`SUHINA_TEST_PLUGIN_STATE_GATE`): while it is held,
/// `test:vst3-gate`'s state reads keep their replies, so a test holds a read out for as long as
/// it needs, never racing its answer. Only that plug-in honours it, in a host of its own that
/// only the tests holding the gate start ([`gated_env`]): a plain `test:vst3` host another test
/// started before the variable was named would never see it, and the other tests' reads are
/// never held. Hosts inherit the variable at their spawn, so it names one file for the whole
/// test binary, and the tests that hold it take turns. Dropped, it lets every read go.
struct StateGate {
    path: PathBuf,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl StateGate {
    fn new() -> Self {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static SET: std::sync::Once = std::sync::Once::new();
        let turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = std::env::temp_dir().join(format!("suhina-state-gate-{}", std::process::id()));
        // SAFETY: set once, to the same value for every test; the tests' hosts inherit it at
        // their spawn, and nothing inside this process reads it.
        SET.call_once(|| unsafe { std::env::set_var("SUHINA_TEST_PLUGIN_STATE_GATE", &path) });
        let _ = std::fs::remove_file(&path);
        Self { path, _turn: turn }
    }

    /// From now on, the plug-in's state reads hold their replies.
    fn hold(&mut self) {
        std::fs::write(&self.path, b"").unwrap();
    }

    /// The held reads answer.
    fn release(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for StateGate {
    fn drop(&mut self) {
        self.release();
    }
}

/// Plays blocks while the session looks after its plug-ins, until `done` holds.
fn until(session: &mut Session, renderer: &mut Renderer, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + PATIENT;
    let mut block = vec![0.0f32; 256 * 2];
    loop {
        session.sync_plugins();
        renderer.process(&mut block);
        if done(session) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_export_plays_the_running_plug_ins_state_without_a_project_change() {
    // Its lanes, clips and track colors are filled, as a session fills them, so it compares with the session's.
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    opened.fill_track_colors();
    let dry = render_offline(&opened, SR, 256, suhina_session::devices()).unwrap();
    let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak(&dry) > 0.1, "the notes sound: {}", peak(&dry));
    let mut renderer = Renderer::stopped(&opened, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(opened.clone());
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    let device = json!({ "track": 1, "device": 0 });
    until(&mut session, &mut renderer, "starting", |s| {
        s.execute("device.plugin", &device).unwrap()["status"] == "running"
    });

    // Untouched, the export plays the default gain through the running plug-in, its state read
    // as the export takes its data.
    let ratio = export_peak(&mut session) / peak(&dry);
    assert!((ratio - DEFAULT_GAIN).abs() < 1e-4, "{ratio}");

    // Editors open on Windows, and on Linux with an X server.
    let editors =
        cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()));
    if !editors {
        eprintln!("no display for editors; the edit part is skipped");
        return;
    }
    // The user turns the gain in the plug-in's editor, never touching the project (the test
    // plug-in does so when its editor opens). The export then plays what is heard, against the
    // project as opened.
    session.execute("device.openEditor", &device).unwrap();
    until(&mut session, &mut renderer, "the edit reaching the data", |s| {
        gain(&s.project_as_heard()) == Some(EDITOR_GAIN)
    });
    session.execute("device.closeEditor", &device).unwrap();
    let ratio = export_peak(&mut session) / peak(&dry);
    assert!((ratio - EDITOR_GAIN).abs() < 1e-4, "{ratio}");
    assert!(
        (render_offline(&opened, SR, 256, suhina_session::devices())
            .unwrap()
            .iter()
            .fold(0.0f32, |m, s| m.max(s.abs()))
            - peak(&dry))
        .abs()
            < 1e-4
    );

    // The export read the state; it changed nothing in the project: nothing to undo, the open
    // project as it was, and the dry render again as it was.
    assert!(!session.can_undo());
    assert_eq!(session.project(), &opened);
}

/// The project's plug-in devices' keys, in chain order.
fn plugin_keys(project: &Project) -> Vec<u64> {
    suhina_engine::plugin_devices(project).iter().map(|d| d.key).collect()
}

/// A rack limited to one device (`suhina-cli plugin edit-device`, #1155) starts only that one,
/// and reads its state as it is now; a device it did not start has no state to give.
#[test]
fn a_rack_limited_to_one_device_starts_only_it_and_reads_its_state_now() {
    let mut project = project();
    let second = project.channels[0].devices[0].clone();
    project.channels[0].devices.push(second);
    assert_eq!(project.assign_ids(), Ok(()));
    let keys = plugin_keys(&project);
    assert_eq!(keys.len(), 2);
    let mut renderer = Renderer::stopped(&project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    let mut session = Session::new(project);
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    session.rack_mut().only(Some(keys[1]));
    session.wait_for_plugins();

    let status = |session: &mut Session, device: usize| {
        session.execute("device.plugin", &json!({ "track": 1, "device": device })).unwrap()["status"].clone()
    };
    assert_eq!(status(&mut session, 0), "stopped", "the other device is not started");
    assert_eq!(status(&mut session, 1), "running", "the one asked for is");
    let state = session.rack_mut().state_now(keys[1]);
    assert!(state.is_ok_and(|s| !s.data.is_empty()), "the running plug-in gives its state");
    assert!(session.rack_mut().state_now(keys[0]).is_err(), "a device not started has none to give");
}

/// One device started as a project's offline render starts it (`suhina-cli plugin
/// run-device`, #1155) runs audio through as the plug-in on its own does; a key that is no
/// plug-in device of the project starts nothing.
#[test]
fn one_device_started_for_a_render_sounds_as_the_plug_in_alone() {
    let mut project = project();
    assert_eq!(project.assign_ids(), Ok(()));
    let key = plugin_keys(&project)[0];
    let env = env();
    let input: Vec<f32> = (0..SR as usize / 4).flat_map(|i| [((i as f32) * 0.05).sin() * 0.8; 2]).collect();

    let mut started = suhina_session::start_offline_device(&project, &AudioPool::new(), &env, key, SR, None)
        .unwrap()
        .expect("the test plug-in is installed");
    assert!(started.refused.is_none(), "no saved state to refuse");
    let through_session =
        suhina_plugins::offline::render_started(&mut started.control, &mut started.audio, &input, &[], 256).unwrap();

    let launch = suhina_plugins::Launch {
        host: env.host.clone(),
        plugin: "test:vst3".into(),
        channels: 2,
        max_frames: suhina_plugins::offline::BLOCK_FRAMES,
        sample_rate: f64::from(SR),
        timeout: PATIENT,
        group: None,
        ara: None,
    };
    let alone = suhina_plugins::offline::render_with_events(launch, None, &input, &[], 256).unwrap();
    assert_eq!(through_session.samples.len(), alone.samples.len());
    assert_eq!(through_session.samples, alone.samples, "the same sound either way");
    let peak = through_session.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((peak - 0.8 * DEFAULT_GAIN).abs() < 0.01, "the plug-in's gain is in the sound: {peak}");

    let none = suhina_session::start_offline_device(&project, &AudioPool::new(), &env, key ^ 1, SR, None).unwrap();
    assert!(none.is_none(), "no such device, nothing started");
}

/// A state given for one device's render (`run-device --state`, #1155) is loaded in place of
/// the one the project saved, not after it; without one, the saved state plays.
#[test]
fn a_state_given_for_one_device_replaces_the_saved_one() {
    let mut project = project();
    project.channels[0].devices[0].state = Some(0.25f32.to_le_bytes().to_vec().into());
    assert_eq!(project.assign_ids(), Ok(()));
    let key = plugin_keys(&project)[0];
    let env = env();
    let input: Vec<f32> = vec![0.8; 2 * 4096];
    let gain = |state: Option<suhina_plugins::SavedState>| {
        let mut started = suhina_session::start_offline_device(&project, &AudioPool::new(), &env, key, SR, state)
            .unwrap()
            .expect("the test plug-in is installed");
        assert!(started.refused.is_none());
        let rendered =
            suhina_plugins::offline::render_started(&mut started.control, &mut started.audio, &input, &[], 0).unwrap();
        rendered.samples.iter().fold(0.0f32, |m, s| m.max(s.abs())) / 0.8
    };
    assert!((gain(None) - 0.25).abs() < 1e-4, "the saved state plays");
    let given = suhina_plugins::SavedState { data: 0.125f32.to_le_bytes().to_vec(), controller: None };
    assert!((gain(Some(given)) - 0.125).abs() < 1e-4, "the given state replaces it");
}

/// A value set in the project before the plug-in ever ran is in no state yet: a device started for
/// one render plays it as an export does (#1966), over a saved state too. A state given in place
/// of the project's leaves it out.
#[test]
fn one_device_started_for_a_render_plays_the_values_the_project_holds() {
    let env = env();
    let input: Vec<f32> = vec![0.8; 2 * 4096];
    let gain = |saved: Option<f32>, given: Option<f32>| {
        let mut project = project();
        let device = &mut project.channels[0].devices[0];
        device.params = vec![DeviceParam::new("0", 0.25)];
        device.state = saved.map(|gain| gain.to_le_bytes().to_vec().into());
        assert_eq!(project.assign_ids(), Ok(()));
        let key = plugin_keys(&project)[0];
        let given = given.map(|gain| gain.to_le_bytes().to_vec().into());
        let mut started = suhina_session::start_offline_device(&project, &AudioPool::new(), &env, key, SR, given)
            .unwrap()
            .expect("the test plug-in is installed");
        let events = std::mem::take(&mut started.set_values);
        let rendered =
            suhina_plugins::offline::render_started(&mut started.control, &mut started.audio, &input, &events, 0)
                .unwrap();
        rendered.samples.iter().fold(0.0f32, |m, s| m.max(s.abs())) / 0.8
    };
    assert!((gain(None, None) - 0.25).abs() < 1e-4, "the value plays without a state");
    assert!((gain(Some(0.75), None) - 0.25).abs() < 1e-4, "and over the saved state");
    assert!((gain(Some(0.75), Some(0.125)) - 0.125).abs() < 1e-4, "a state given replaces both");
}

/// Removes the folder a test's frozen files are in.
struct Settings(PathBuf);

impl Drop for Settings {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The peak of the two seconds of notes as the engine plays them now, once nothing of before
/// sounds any more.
fn played_peak(session: &mut Session, renderer: &mut Renderer) -> f32 {
    let mut seconds = |session: &mut Session, command: &str, seconds: u32| {
        session.execute(command, &json!({})).unwrap();
        let mut out = vec![0.0f32; (SR * seconds * 2) as usize];
        out.chunks_mut(512).for_each(|block| renderer.process(block));
        out.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    seconds(session, "transport.stop", 1);
    let peak = seconds(session, "transport.play", 2);
    seconds(session, "transport.stop", 1);
    peak
}

/// Freezing a track (`docs/spec/track-freeze.md`) with a running plug-in: the state its editor
/// left is in the file, the plug-in goes once the file plays and comes back as it was, the file
/// plays on until it has, and a project opened with its file in the cache starts no plug-in.
#[test]
fn a_frozen_tracks_plug_in_is_unloaded_and_comes_back_as_it_was() {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let folder = Settings(std::env::temp_dir().join(format!("suhina-freeze-{}-{nanos}", std::process::id())));
    let mut opened = project();
    assert_eq!(opened.assign_ids(), Ok(()));
    let dry = render_offline(&opened, SR, 256, suhina_session::devices()).unwrap();
    let dry = dry.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let start = |project: &Project| {
        let mut renderer = Renderer::stopped(project, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
        // Every block waits for the plug-in's answer, however slow the machine is.
        renderer.set_offline(true);
        let mut session = Session::new(project.clone());
        session.set_implicit_tones(true);
        session.attach_player(Player::new(renderer.controller(), None));
        session.rack_mut().set_env(env());
        (session, renderer)
    };
    let track = TrackId(1);
    let device = json!({ "track": 1, "device": 0 });
    let runs = |s: &mut Session| s.plugin_report(track, 0).is_some_and(|r| r.status.name() == "running");
    let ready = |s: &mut Session| {
        let notices = s.sync_freezes(&folder.0, SR);
        assert!(notices.is_empty(), "{notices:?}");
        s.freeze_state(track) == Some(suhina_session::FreezeState::Ready)
    };

    let (mut session, mut renderer) = start(&opened);
    until(&mut session, &mut renderer, "starting", runs);
    let editors =
        cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()));
    let expected = if editors { EDITOR_GAIN } else { DEFAULT_GAIN };
    if editors {
        session.execute("device.openEditor", &device).unwrap();
        until(&mut session, &mut renderer, "the edit", |s| gain(&s.project_as_heard()) == Some(EDITOR_GAIN));
        session.execute("device.closeEditor", &device).unwrap();
    }
    let is_expected = |peak: f32, when: &str| {
        assert!((peak / dry - expected).abs() < 1e-3, "{when}: {} against {expected}", peak / dry);
    };
    is_expected(played_peak(&mut session, &mut renderer), "live");

    let editor_open = |s: &mut Session| s.plugin_report(track, 0).is_some_and(|r| r.editor_open);
    if editors {
        session.execute("device.openEditor", &device).unwrap();
        assert!(editor_open(&mut session));
    }
    session.execute("track.freeze", &json!({ "track": 1 })).unwrap();
    // Its editor closes before the file is there, and does not open again.
    session.sync_plugins();
    assert!(!editor_open(&mut session));
    assert!(session.execute("device.openEditor", &device).is_err());
    until(&mut session, &mut renderer, "the file", ready);
    until(&mut session, &mut renderer, "the plug-in going", |s| s.plugin_report(track, 0).is_none());
    is_expected(played_peak(&mut session, &mut renderer), "frozen");
    assert_eq!(gain(&session.project_as_heard()), Some(expected), "a save holds what the file was rendered with");

    // Unfrozen, the file plays until the plug-in runs.
    let frozen = session.project().clone();
    session.execute("track.unfreeze", &json!({ "track": 1 })).unwrap();
    assert!(!runs(&mut session));
    is_expected(played_peak(&mut session, &mut renderer), "unfrozen, its plug-in not there yet");
    until(&mut session, &mut renderer, "starting again", runs);
    is_expected(played_peak(&mut session, &mut renderer), "unfrozen");

    // Frozen again, and every step undone: the project's own state is the one it was opened
    // with, and the plug-in's is what its editor made it.
    session.execute("track.freeze", &json!({ "track": 1 })).unwrap();
    until(&mut session, &mut renderer, "the file again", ready);
    until(&mut session, &mut renderer, "the plug-in going again", |s| s.plugin_report(track, 0).is_none());
    for _ in 0..3 {
        session.execute("edit.undo", &json!({})).unwrap();
    }
    assert!(!session.project().tracks[0].frozen);
    assert_eq!(gain(session.project()), None);
    until(&mut session, &mut renderer, "starting after the undo", runs);
    until(&mut session, &mut renderer, "its state", |s| gain(&s.project_as_heard()) == Some(expected));
    is_expected(played_peak(&mut session, &mut renderer), "undone");

    // Opened again with its file in the cache: the plug-in never starts.
    let (mut session, mut renderer) = start(&frozen);
    assert!(!ready(&mut session), "the first look takes no keys");
    until(&mut session, &mut renderer, "the file from the cache", |s| {
        assert!(s.plugin_report(track, 0).is_none(), "its plug-in is not started");
        ready(s)
    });
    session.sync_plugins();
    assert!(session.plugin_report(track, 0).is_none());
    is_expected(played_peak(&mut session, &mut renderer), "opened frozen");
    // An export and the renders of the CLI start it neither, also where nothing is in memory.
    let mut unplayed = Session::new(frozen.clone());
    unplayed.set_implicit_tones(true);
    unplayed.rack_mut().set_env(env());
    let live = unplayed.frozen_files().start(&frozen, &AudioPool::new(), Some(&env()), SR, true).1;
    assert_eq!(live.running(), 1, "its file is not known");
    unplayed.set_freeze_folder(&folder.0);
    for session in [&mut session, &mut unplayed] {
        let (_, started) = session.frozen_files().start(&frozen, &AudioPool::new(), Some(&env()), SR, true);
        assert_eq!(started.running(), 0);
        is_expected(export_peak(session), "exported");
    }
    session.execute("track.unfreeze", &json!({ "track": 1 })).unwrap();
    until(&mut session, &mut renderer, "starting for the first time", runs);
    is_expected(played_peak(&mut session, &mut renderer), "unfrozen after opening");
}

/// A plug-in whose saved settings change its latency reports it only after taking them. The
/// export is planned with the latency it has then: its file is the one without the plug-in,
/// sample for sample, from the first frame, with the plug-in on a track or on Main, and a volume
/// lane on the track and one on Main stay on the sound they scale (#1780).
#[test]
fn an_export_follows_a_latency_the_saved_settings_bring() {
    const DELAY: u32 = 3000;
    let export = |on: Option<usize>| {
        let mut project = project();
        let mut device = project.channels[0].devices.remove(0);
        device.state = Some(DELAY.to_le_bytes().to_vec().into());
        // A dry track beside it, which shows whether the two are lined up.
        let (track, lane) = (project.tracks[0].clone(), project.arrangement.lanes[0].clone());
        project.tracks.push(Track { id: TrackId(2), channel: Some(ChannelId(2)), ..track });
        project.channels.push(Channel::new(ChannelId(2), "Dry"));
        project.arrangement.lanes.push(ArrangementLane { track: Some(TrackId(2)), ..lane });
        project.channels.push(Channel { role: ChannelRole::Master, ..Channel::new(ChannelId(3), "Main") });
        // The track is silent for the second beat, Main for the second half of the first.
        for (channel, from, to) in [(0, 1.0, 2.0), (2, 0.5, 1.0)] {
            project.channels[channel].automation.push(AutomationLane {
                param: "volume".into(),
                enabled: true,
                points: [(0.0, 1.0), (from, 1.0), (from, 0.0), (to, 0.0), (to, 1.0)]
                    .into_iter()
                    .map(|(beat, value)| AutomationPoint::new(beat, value))
                    .collect(),
            });
        }
        if let Some(channel) = on {
            project.channels[channel].devices.push(device);
        }
        assert_eq!(project.assign_ids(), Ok(()));
        let data = ExportData {
            warnings: Vec::new(),
            project,
            audio: AudioPool::new(),
            assets: DeviceAssets::new(),
            plugins: Some(env_of("test:clap-delay")),
            folder: None,
            trusted: Trusted::default(),
            title: String::new(),
            implicit_tones: true,
            frozen: Default::default(),
        };
        let path = std::env::temp_dir().join(format!("suhina-export-latency-{}-{on:?}.wav", std::process::id()));
        let params = json!({ "path": path.display().to_string(), "overwrite": true });
        let summary = export_from(&data, &params).unwrap();
        assert_eq!(summary["warnings"], json!([]));
        assert_eq!(summary["misses"], 0);
        let samples = suhina_media::decode_file(&path).unwrap().samples;
        let _ = std::fs::remove_file(&path);
        samples
    };
    let plain = export(None);
    assert!(plain.iter().any(|s| s.abs() > 0.1), "the notes sound");
    for (channel, name) in [(0, "the track"), (2, "Main")] {
        let delayed = export(Some(channel));
        // With a device the export runs on for its tail (silence here), so it is no shorter.
        assert!(
            delayed.len() >= plain.len(),
            "the plug-in on {name}: {} samples, {} without it",
            delayed.len(),
            plain.len()
        );
        assert!(delayed[plain.len()..].iter().all(|s| s.abs() < 1e-4), "the plug-in on {name}: silence after the end");
        let off = plain.iter().zip(&delayed).position(|(a, b)| (a - b).abs() > 1e-4);
        assert_eq!(off, None, "the plug-in on {name}: the first sample that differs");
    }
}

/// A render through one plug-in plans with the latency its saved settings bring, and refuses
/// one longer than the render's limit instead of sizing its buffers by it (#1780); a render
/// longer than an hour, one over the samples' memory cap and a sample rate no plug-in is
/// started at are refused the same way.
#[test]
fn a_plug_in_render_takes_the_latency_its_settings_bring_and_refuses_one_too_long() {
    let render = |sample_rate: f64, delay: u32, tail: usize| {
        let launch = suhina_plugins::Launch {
            host: env_of("test:clap-delay").host.clone(),
            plugin: "test:clap-delay".into(),
            channels: 2,
            max_frames: suhina_plugins::offline::BLOCK_FRAMES,
            sample_rate,
            timeout: PATIENT,
            group: None,
            ara: None,
        };
        let state = suhina_plugins::SavedState { data: delay.to_le_bytes().to_vec(), controller: None };
        let input: Vec<f32> = (0..4096).flat_map(|i| [((i as f32) * 0.05).sin() * 0.8; 2]).collect();
        suhina_plugins::offline::render_with_events(launch, Some(state), &input, &[], tail).map(|r| (input, r))
    };
    let (input, rendered) = render(f64::from(SR), 3000, 0).unwrap();
    assert!(rendered.state_refused.is_none());
    let off = input.iter().zip(&rendered.samples).position(|(a, b)| (a - b).abs() > 1e-4);
    assert_eq!(off, None, "the delay is taken out from the first frame");
    // 2 seconds at 1000 Hz are 2000 frames.
    let refused = render(1000.0, 3000, 0);
    assert!(matches!(&refused, Err(e) if e.to_string().contains("latency of 3000 frames")), "{:?}", refused.err());
    let endless = render(f64::from(SR), 0, usize::MAX);
    assert!(matches!(&endless, Err(e) if e.to_string().contains("the limit is")), "{:?}", endless.err());
    // An hour at 768 kHz is within the frame limit, but over the memory cap.
    let huge = render(768_000.0, 0, 768_000 * 3599);
    assert!(matches!(&huge, Err(e) if e.to_string().contains("GiB")), "{:?}", huge.err());
    let absurd = render(1e20, 0, usize::MAX);
    assert!(absurd.is_err(), "a sample rate over the limit is refused");
}

/// A render plan settles the plug-in's latency once and uses it for the total frame count, and
/// refuses a clip at the hour limit once its latency is added before any stage is planned.
#[test]
fn a_render_plan_uses_the_settled_latency_and_keeps_the_hour_limit() {
    let launch = || suhina_plugins::Launch {
        host: env_of("test:clap-delay").host.clone(),
        plugin: "test:clap-delay".into(),
        channels: 2,
        max_frames: suhina_plugins::offline::BLOCK_FRAMES,
        sample_rate: 1000.0,
        timeout: PATIENT,
        group: None,
        ara: None,
    };
    let state = |delay: u32| suhina_plugins::SavedState { data: delay.to_le_bytes().to_vec(), controller: None };
    let (mut plugin, mut audio) = suhina_plugins::Plugin::start(launch()).unwrap();
    plugin.load_state(state(100)).unwrap();
    let input: Vec<f32> = (0..64).flat_map(|i| [i as f32 / 64.0; 2]).collect();
    let plan = suhina_plugins::offline::plan_render(&mut plugin, 64, 0, suhina_plugins::offline::BLOCK_FRAMES).unwrap();
    assert_eq!((plan.latency(), plan.total_frames()), (100, 164));
    let rendered =
        suhina_plugins::offline::render_cancellable(&mut plugin, &mut audio, &input, &[], plan, |_| true).unwrap();
    assert_eq!(rendered.latency, 100);
    assert_eq!(rendered.samples, input, "the planned latency is the one skipped");
    // One hour at 1000 Hz is 3,600,000 frames: with 100 frames of latency the plan is over it,
    // while the same length with no latency fits.
    let refused =
        suhina_plugins::offline::plan_render(&mut plugin, 3_600_000, 0, suhina_plugins::offline::BLOCK_FRAMES);
    assert!(
        matches!(&refused, Err(e) if e.to_string().contains("the render would be 3600100 frames")
            && e.to_string().contains("the limit is 3600000 frames")),
        "{:?}",
        refused.err()
    );
    let (mut plain, _audio) = suhina_plugins::Plugin::start(launch()).unwrap();
    let plan =
        suhina_plugins::offline::plan_render(&mut plain, 3_600_000, 0, suhina_plugins::offline::BLOCK_FRAMES).unwrap();
    assert_eq!(plan.total_frames(), 3_600_000);
}
