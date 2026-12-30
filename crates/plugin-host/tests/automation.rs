// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in parameters from the engine (#109), with the plug-ins built into the host: an offline
//! render whose automation lane turns the test plug-ins' gain up (CLAP and VST3), and a session
//! that lists a running plug-in's parameters, sets one while it plays and automates it, by
//! command.
#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use suhina_engine::{RenderInputs, render_offline_from};

use serde_json::json;
use suhina_engine::{AudioPool, Renderer, render_offline};
use suhina_model::*;
use suhina_plugins::scan::{Catalog, PluginInfo};
use suhina_session::{Player, PluginEnv, Session};

const SR: u32 = 48_000;
const BEAT: usize = SR as usize / 2;
const PATIENT: Duration = Duration::from_secs(20);

/// The host's test gains under their own names (`test:clap` has the id `clap`), as effects.
fn env() -> Arc<PluginEnv> {
    let mut catalog = Catalog::new();
    for name in ["clap", "vst3"] {
        let path = PathBuf::from(format!("test:{name}"));
        let info = PluginInfo {
            path: path.clone(),
            id: name.into(),
            name: format!("Test {name}"),
            vendor: "Suhina".into(),
            version: "1".into(),
            features: vec!["audio-effect".into()],
            replaces: Vec::new(),
            ara: false,
        };
        catalog.insert(path, vec![info]);
    }
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

/// The test gain `id` with its gain (parameter 0) automated through `points` (beat, value).
fn gain(id: &str, points: &[(f64, f64)]) -> Device {
    Device {
        automation: vec![AutomationLane {
            param: "0".into(),
            points: points
                .iter()
                .map(|&(beat, value)| AutomationPoint { beat, value, curve: Default::default() })
                .collect(),
            enabled: true,
        }],
        ..Device::new(format!("Test {id}"), DeviceKind::Clap { id: id.into() })
    }
}

/// One track playing a note for `length` beats through `devices`.
fn project(length: f64, devices: Vec<Device>) -> Project {
    let note = Note::new(0.0, length, 69, 1.0);
    Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "T")
        }],
        channels: vec![Channel { devices, ..Channel::new(ChannelId(1), "C") }],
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
                clips: vec![Clip::new(ContentId(1), 0.0, length)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    }
}

/// The level of the left side of `out` over frames `from..to`.
fn rms(out: &[f32], from: usize, to: usize) -> f64 {
    let sum: f64 = out.chunks(2).skip(from).take(to - from).map(|f| f64::from(f[0]).powi(2)).sum();
    (sum / (to - from) as f64).sqrt()
}

#[test]
fn an_offline_render_plays_a_plug_ins_automation() {
    // The gain rises from 0 at beat 0 to 1 at beat 4, then jumps to 0.25 at beat 6.
    let points = [(0.0, 0.0), (4.0, 1.0), (6.0, 1.0), (6.0, 0.25)];
    let expected = |frame: usize| {
        let beat = frame as f64 / BEAT as f64;
        if beat < 4.0 {
            beat / 4.0
        } else if beat < 6.0 {
            1.0
        } else {
            0.25
        }
    };
    let dry = render_offline(&project(8.0, Vec::new()), SR, 512, suhina_session::devices()).unwrap();
    for id in ["clap", "vst3"] {
        let p = project(8.0, vec![gain(id, &points)]);
        let started = suhina_session::start_offline(&p, &AudioPool::new(), &env(), SR);
        assert_eq!(started.running(), 1, "{id}: {:?}", started.notices);
        let wet = render_offline_from(
            &p,
            RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(started.plugins),
            SR,
            512,
            None,
        )
        .unwrap();
        // A tenth of a beat at a time, away from the jump: the level follows the lane.
        let window = BEAT / 10;
        for start in (0..8 * BEAT - window).step_by(window) {
            if (6 * BEAT - 2 * window..6 * BEAT + window).contains(&start) {
                continue;
            }
            let heard = rms(&wet, start, start + window) / rms(&dry, start, start + window);
            let wanted = expected(start + window / 2);
            assert!((heard - wanted).abs() < 0.03, "{id} at frame {start}: {heard} for {wanted}");
        }
    }
}

/// Plays `blocks` blocks of 480 frames.
fn play(renderer: &mut Renderer, blocks: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..blocks {
        renderer.process(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

#[test]
fn a_session_sets_and_automates_a_running_plug_ins_parameter() {
    let mut device = gain("clap", &[]);
    device.automation.clear();
    let p = project(512.0, vec![device]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(p);
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    session.execute("transport.play", &json!({})).unwrap();
    let device = json!({ "track": 1, "device": 0 });
    let deadline = Instant::now() + PATIENT;
    while session.execute("device.plugin", &device).unwrap()["status"] != "running" {
        session.sync_plugins();
        play(&mut renderer, 2);
        assert!(Instant::now() < deadline, "the plug-in did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    play(&mut renderer, 10);

    // Its parameters, with their ids and ranges.
    let listed = session.execute("device.pluginParams", &device).unwrap();
    assert_eq!(listed[0]["id"], 0);
    assert_eq!((listed[0]["min"].as_f64(), listed[0]["max"].as_f64()), (Some(0.0), Some(1.0)));

    // Set while it plays: heard from the next block, kept in the project, limited to the range.
    let level = |out: &[f32]| rms(out, 0, out.len() / 2);
    let before = level(&play(&mut renderer, 10));
    let set = session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "0", "value": 0.25 }));
    assert_eq!(set.unwrap()["value"], 0.25);
    let after = level(&play(&mut renderer, 10));
    assert!((after / before - 0.5).abs() < 0.02, "{before} then {after}");
    assert_eq!(session.project().channels[0].devices[0].params, [DeviceParam::new("0", 0.25)]);
    let set = session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "0", "value": 7.0 }));
    assert_eq!(set.unwrap()["value"], 1.0);
    let error = session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "9", "value": 0.5 }));
    assert!(error.unwrap_err().message().to_owned().contains("no parameter 9"));
    let error = session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "gain", "value": 0.5 }));
    assert!(error.unwrap_err().message().to_owned().contains("not a plug-in parameter id"));

    // A lane: the gain at 0 from here on, heard once the new graph plays.
    let automate = json!({ "track": 1, "device": 0, "param": "0", "points": [0, 0.0, 1000, 0.0] });
    assert_eq!(session.execute("device.setAutomation", &automate).unwrap()["points"], 2);
    play(&mut renderer, 100);
    assert!(level(&play(&mut renderer, 10)) < 1e-6);
    let listed = session.execute("track.devices", &json!({ "track": 1 })).unwrap();
    assert_eq!(listed[0]["automation"][0]["param"], 0);
    // Undone: the gain as set before comes back.
    session.execute("edit.undo", &json!({})).unwrap();
    play(&mut renderer, 100);
    assert!(level(&play(&mut renderer, 10)) > 0.01);
    for bad in [json!([0, 0.5, 1]), json!([-1, 0.5]), json!([0, "x"]), json!("0, 1")] {
        let error =
            session.execute("device.setAutomation", &json!({ "track": 1, "device": 0, "param": "0", "points": bad }));
        assert!(error.is_err(), "{bad}");
    }
}

/// A plug-in lists its parameters as it starts, on the thread that starts it (#1205), and the
/// window has a shown plug-in list them again in the background for its generated panel (#679):
/// the report carries the list, and commands never find the plug-in busy for it.
#[test]
fn a_shown_plug_ins_parameters_are_listed_in_the_background_for_its_panel() {
    let mut device = gain("clap", &[]);
    device.automation.clear();
    let p = project(512.0, vec![device]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(p);
    // Its notes play as the track's sine tones (#1384).
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(env());
    session.execute("transport.play", &json!({})).unwrap();
    let device = json!({ "track": 1, "device": 0 });
    let deadline = Instant::now() + PATIENT;
    while session.execute("device.plugin", &device).unwrap()["status"] != "running" {
        session.sync_plugins();
        play(&mut renderer, 2);
        assert!(Instant::now() < deadline, "the plug-in did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    let track = suhina_model::TrackId(1);
    let started = session.plugin_report_at(track, &[0]).unwrap().params;
    assert_eq!(started.map(|list| (list[0].id, list[0].min, list[0].max)), Some((0, 0.0, 1.0)), "listed as it started");
    session.list_plugin_params_at(track, &[0]);
    // While it lists, commands still answer.
    assert!(
        session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "0", "value": 0.5 })).is_ok()
    );
    let listed = loop {
        session.sync_plugins();
        play(&mut renderer, 2);
        if let Some(list) = session.plugin_report_at(track, &[0]).unwrap().params {
            break list;
        }
        assert!(Instant::now() < deadline, "the list did not come");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((listed[0].id, listed[0].min, listed[0].max), (0, 0.0, 1.0));
    assert!(session.execute("device.pluginParams", &device).is_ok());
    // Asked again at once, it is not listed again: the list is fresh for a couple of seconds.
    session.list_plugin_params_at(track, &[0]);
    assert!(session.execute("device.pluginParams", &device).is_ok());
    // A restart forgets the old process's list: the panel waits for the new one's. Rendered in
    // real time from here, a block does not wait the offline timeout on the stopped process, and
    // the new one has its own deadline.
    renderer.set_offline(false);
    session.execute("device.restart", &device).unwrap();
    assert_eq!(session.plugin_report_at(track, &[0]).unwrap().params, None, "a restarting plug-in lists nothing");
    let deadline = Instant::now() + PATIENT;
    while session.execute("device.plugin", &device).unwrap()["status"] != "running" {
        session.sync_plugins();
        play(&mut renderer, 2);
        assert!(Instant::now() < deadline, "the plug-in did not start again");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The new process listed its own parameters as it started.
    let listed = session.plugin_report_at(track, &[0]).unwrap().params;
    assert_eq!(listed.map(|list| list[0].id), Some(0), "the new process's list");
}

/// The VST2 gain the test VST3 plug-in says it replaces, which plays it ([`stand_in_env`]), with
/// its gain (parameter 0) set to 0.25 and an imported lane on it that holds it at 0, which the
/// import named `name`.
fn imported_gain(name: &str) -> Device {
    let lane = AutomationLane {
        param: "0".into(),
        points: [(0.0, 0.0), (512.0, 0.0)].iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect(),
        enabled: true,
    };
    let ids = format!("0\t{name}\t{:016x}\n", lane.fingerprint());
    let mut device = Device::new("Gain", DeviceKind::Vst2 { id: 0x4761_696E, inputs: None });
    device.params = vec![DeviceParam::new("0", 0.25)];
    device.automation = vec![lane];
    device.extensions.0.push(Extension { format: "als".into(), key: "ParameterIds".into(), data: ids.into_bytes() });
    device
}

/// The test VST3 plug-in `spec`, which says it replaces the VST2 gain `Gain`.
fn stand_in_env(spec: &str) -> Arc<PluginEnv> {
    let mut catalog = Catalog::new();
    let path = PathBuf::from(spec);
    let info = PluginInfo {
        path: path.clone(),
        id: "vst3".into(),
        name: "Test vst3".into(),
        vendor: "Suhina".into(),
        version: "1".into(),
        features: vec!["audio-effect".into()],
        replaces: vec!["5653544761696E6761696E0000000000".into()],
        ara: false,
    };
    catalog.insert(path, vec![info]);
    Arc::new(PluginEnv::new(catalog, PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))))
}

/// The level of `device` rendered offline on its stand-in `spec`, as a share of the dry sound.
fn rendered_level(spec: &str, device: Device) -> (f64, Vec<String>) {
    let dry = render_offline(&project(4.0, Vec::new()), SR, 512, suhina_session::devices()).unwrap();
    let p = project(4.0, vec![device]);
    let started = suhina_session::start_offline(&p, &AudioPool::new(), &stand_in_env(spec), SR);
    assert_eq!(started.running(), 1, "{:?}", started.notices);
    let notices = started.notices.clone();
    let inputs = RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(started.plugins);
    let wet = render_offline_from(&p, inputs, SR, 512, None).unwrap();
    (rms(&wet, BEAT, 3 * BEAT) / rms(&dry, BEAT, 3 * BEAT), notices)
}

/// On a plug-in standing in, an imported lane of a parameter it lists under another name is held
/// back and the set value plays; one it lists by the same name plays; a lane drawn in its place
/// plays (#1810).
#[test]
fn an_offline_render_holds_back_only_an_imported_lane_its_stand_in_does_not_match() {
    // Its id 0 is "Gain", not "Volume": the imported lane waits, the set value 0.25 plays.
    let (level, notices) = rendered_level("test:vst3", imported_gain("Volume"));
    assert!((level - 0.25).abs() < 0.02, "{level}");
    assert!(notices.iter().any(|n| n.contains("Volume")), "{notices:?}");
    // The same name: the lane plays, holding the gain at 0.
    let (level, notices) = rendered_level("test:vst3", imported_gain("Gain"));
    assert!(level < 1e-3, "{level}");
    assert!(notices.is_empty(), "{notices:?}");
    // A lane drawn in place of the imported one plays, though the name still differs.
    let mut drawn = imported_gain("Volume");
    drawn.automation[0].points[1].value = 1.0;
    drawn.automation[0].points[0].value = 1.0;
    let (level, _) = rendered_level("test:vst3", drawn);
    assert!((level - 1.0).abs() < 0.02, "{level}");
}

/// While a plug-in standing in plays, a value set by hand on a parameter whose imported lane
/// waits is heard, and so is a lane drawn on it in Suhina; undone, the imported lane waits again
/// (#1810).
#[test]
fn a_held_imported_lane_leaves_its_parameter_to_set_values_and_drawn_lanes() {
    let p = project(512.0, vec![imported_gain("Volume")]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(p);
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(stand_in_env("test:vst3"));
    session.execute("transport.play", &json!({})).unwrap();
    let notices = session.wait_for_plugins();
    assert!(notices.iter().any(|n| n.contains("Volume")), "{notices:?}");
    let device = json!({ "track": 1, "device": 0 });
    assert_eq!(session.execute("device.plugin", &device).unwrap()["status"], "running");
    play(&mut renderer, 100);
    let level = |out: &[f32]| rms(out, 0, out.len() / 2);
    // The imported lane (gain 0) waits: the set value 0.25 plays.
    let held = level(&play(&mut renderer, 10));
    assert!(held > 0.01, "{held}");
    // Set by hand to 0.5: twice as loud.
    session.execute("device.setParam", &json!({ "track": 1, "device": 0, "param": "0", "value": 0.5 })).unwrap();
    session.sync_plugins();
    play(&mut renderer, 100);
    let set = level(&play(&mut renderer, 10));
    assert!((set / held - 2.0).abs() < 0.05, "{held} then {set}");
    // A manual change turns the lane off (`automation.override_lane`); turn it on again, so what
    // plays is the value set by hand beside a lane that is on and waits, and the undo below
    // restores a lane that is on rather than one that is off and so left out anyway (#1810).
    session
        .execute("automation.setEnabled", &json!({ "track": 1, "device": 0, "param": "0", "enabled": true }))
        .unwrap();
    session.sync_plugins();
    play(&mut renderer, 100);
    let on = level(&play(&mut renderer, 10));
    assert!((on / held - 2.0).abs() < 0.05, "{held} then {on}");
    // A lane drawn in its place, at 0: silent.
    let automate = json!({ "track": 1, "device": 0, "param": "0", "points": [0, 0.0, 1000, 0.0] });
    session.execute("device.setAutomation", &automate).unwrap();
    session.sync_plugins();
    play(&mut renderer, 100);
    assert!(level(&play(&mut renderer, 10)) < 1e-6);
    // Undone: the imported lane is back, and waits again.
    session.execute("edit.undo", &json!({})).unwrap();
    session.sync_plugins();
    play(&mut renderer, 100);
    let restored = &session.project().channels[0].devices[0].automation[0];
    assert!(restored.enabled, "the undone imported lane is on");
    let imported = imported_gain("Volume").automation[0].fingerprint();
    assert_eq!(restored.fingerprint(), imported, "it is the lane imported, with its mark");
    assert!(level(&play(&mut renderer, 10)) > 0.01);
}

/// A stand-in that lists no parameters as it starts holds its imported lane back, and plays it
/// once a later listing has the parameter, live and in an offline render (#1810).
#[test]
fn a_stand_in_that_lists_its_parameters_late_plays_the_lane_it_matches() {
    let (level, notices) = rendered_level("test:vst3-late", imported_gain("Gain"));
    assert!(level < 1e-3, "the render plays the lane, which holds the gain at 0: {level}");
    assert!(notices.is_empty(), "{notices:?}");

    let p = project(512.0, vec![imported_gain("Gain")]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(p);
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(stand_in_env("test:vst3-late"));
    session.execute("transport.play", &json!({})).unwrap();
    let notices = session.wait_for_plugins();
    assert!(notices.iter().any(|n| n.contains("Gain")), "the lane waits: {notices:?}");
    play(&mut renderer, 100);
    let level = |out: &[f32]| rms(out, 0, out.len() / 2);
    let held = level(&play(&mut renderer, 10));
    assert!(held > 0.01, "the set value plays: {held}");
    let listed = session.execute("device.pluginParams", &json!({ "track": 1, "device": 0 })).unwrap();
    assert_eq!(listed.as_array().map(Vec::len), Some(2));
    session.sync_plugins();
    play(&mut renderer, 100);
    let after = level(&play(&mut renderer, 10));
    assert!(after < 1e-6, "the lane plays: {after}");
}

/// An engine for `project` that takes over `plugins`.
fn engine_with(project: &Project, plugins: suhina_engine::Plugins) -> Renderer {
    let inputs = RenderInputs::from_audio(&AudioPool::new(), suhina_session::devices()).with_plugins(plugins);
    let mut renderer = Renderer::build(project, inputs, SR, suhina_engine::RenderOptions::STOPPED).unwrap();
    renderer.set_offline(true);
    renderer
}

/// The level `session` plays at on `renderer`, once its plug-ins run and have settled.
fn heard(session: &mut Session, renderer: &mut Renderer) -> f64 {
    session.wait_for_plugins();
    session.execute("transport.play", &json!({})).unwrap();
    play(renderer, 100);
    let out = play(renderer, 10);
    rms(&out, 0, out.len() / 2)
}

/// A lane released by a later listing still plays when another engine takes over, also one handed
/// the list from when the lane was held back (#1810).
#[test]
fn a_released_lane_still_plays_when_the_engine_is_replaced() {
    let mut session = Session::new(project(512.0, vec![imported_gain("Gain")]));
    session.set_implicit_tones(true);
    session.rack_mut().set_env(stand_in_env("test:vst3-late"));
    let mut first = engine_with(session.project(), suhina_engine::Plugins::new());
    session.attach_player(Player::new(first.controller(), None));
    let held = heard(&mut session, &mut first);
    assert!(held > 0.01, "the set value plays: {held}");
    session.execute("device.pluginParams", &json!({ "track": 1, "device": 0 })).unwrap();
    assert!(heard(&mut session, &mut first) < 1e-6, "released, the lane holds the gain at 0");
    let mut plugins = first.into_plugins();
    let key = suhina_engine::plugin_devices(session.project())[0].key;
    plugins.set_held(key, Arc::from(vec![(0, None)]));
    let mut second = engine_with(session.project(), plugins);
    session.attach_player(Player::new(second.controller(), None));
    let kept = heard(&mut session, &mut second);
    assert!(kept < 1e-6, "the lane still plays: {kept}");
    // Turned off, the set value is back: it was the lane that silenced the plug-in.
    let off = json!({ "track": 1, "device": 0, "param": "0", "enabled": false });
    session.execute("automation.setEnabled", &off).unwrap();
    let set = heard(&mut session, &mut second);
    assert!((set / held - 1.0).abs() < 0.05, "{held} then {set}");
}

/// Inserting empty time moves an imported lane's points without editing it: its mark follows
/// the move, so the lane stays held on the stand-in's unmatched parameter (#1810).
#[test]
fn inserting_time_keeps_an_imported_lane_held() {
    let p = project(512.0, vec![imported_gain("Volume")]);
    let mut renderer = Renderer::stopped(&p, &AudioPool::new(), SR, suhina_session::devices()).unwrap();
    renderer.set_offline(true);
    let mut session = Session::new(p);
    session.set_implicit_tones(true);
    session.attach_player(Player::new(renderer.controller(), None));
    session.rack_mut().set_env(stand_in_env("test:vst3"));
    session.execute("transport.play", &json!({})).unwrap();
    let notices = session.wait_for_plugins();
    assert!(notices.iter().any(|n| n.contains("Volume")), "{notices:?}");
    play(&mut renderer, 100);
    let level = |out: &[f32]| rms(out, 0, out.len() / 2);
    let held = level(&play(&mut renderer, 10));
    assert!(held > 0.01, "the set value plays: {held}");
    session.execute("range.insertTime", &json!({ "start": 256.0, "end": 260.0 })).unwrap();
    let repeated = session.sync_plugins();
    assert!(repeated.iter().all(|notice| !notice.contains("Volume")), "the same held lane is named once: {repeated:?}");
    play(&mut renderer, 100);
    let after = level(&play(&mut renderer, 10));
    assert!((after / held - 1.0).abs() < 0.05, "the imported lane stays held: {held} then {after}");
    let beats: Vec<f64> =
        session.project().channels[0].devices[0].automation[0].points.iter().map(|point| point.beat).collect();
    assert_eq!(beats, [0.0, 516.0]);
    // Undo restores the old points and mark together; the lane still waits.
    session.execute("edit.undo", &json!({})).unwrap();
    session.sync_plugins();
    play(&mut renderer, 100);
    let undone = level(&play(&mut renderer, 10));
    assert!((undone / held - 1.0).abs() < 0.05, "the imported lane stays held after undo: {held} then {undone}");
}

/// A lane held back stays so when another engine takes over, as on a change of the audio output:
/// with the running plug-ins handed on, and with them started again (#1810).
#[test]
fn a_held_lane_stays_held_when_the_engine_is_replaced() {
    let mut session = Session::new(project(512.0, vec![imported_gain("Volume")]));
    session.set_implicit_tones(true);
    session.rack_mut().set_env(stand_in_env("test:vst3"));
    let mut first = engine_with(session.project(), suhina_engine::Plugins::new());
    session.attach_player(Player::new(first.controller(), None));
    let held = heard(&mut session, &mut first);
    assert!(held > 0.01, "the set value plays: {held}");
    // The plug-ins as the first engine was built with them, before any lane was held back.
    let mut second = engine_with(session.project(), first.into_plugins());
    session.attach_player(Player::new(second.controller(), None));
    let kept = heard(&mut session, &mut second);
    assert!((kept / held - 1.0).abs() < 0.05, "{held} then {kept}");
    session.detach_player();
    let mut third = engine_with(session.project(), suhina_engine::Plugins::new());
    session.attach_player(Player::new(third.controller(), None));
    let restarted = heard(&mut session, &mut third);
    assert!((restarted / held - 1.0).abs() < 0.05, "{held} then {restarted}");
}
