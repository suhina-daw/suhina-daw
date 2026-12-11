// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Faust devices in the plug-in host (ADR 0042): a `.dsp` loads in a sandboxed process, runs
//! audio, exposes its UI tree as parameters and carries them in its state.

#![allow(clippy::panic, clippy::unwrap_used)] // test helpers outside #[test] functions

use std::path::PathBuf;
use std::time::Duration;

use suhina_ipc::Outcome;
use suhina_plugins::{Launch, Plugin};

const FRAMES: usize = 64;
const PATIENT: Duration = Duration::from_secs(5);

fn launch(name: &str) -> Launch {
    launch_file(&fixture(name))
}

fn launch_file(path: &std::path::Path) -> Launch {
    Launch {
        host: PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host")),
        plugin: format!("faust:{}", path.display()),
        channels: 2,
        max_frames: FRAMES as u32,
        sample_rate: 48_000.0,
        timeout: PATIENT,
        group: None,
        ara: None,
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

#[test]
fn a_faust_gain_runs_and_its_parameter_moves() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-gain.dsp")).unwrap();
    let params = plugin.params().unwrap();
    assert_eq!(params.len(), 1);
    let gain = params[0].id;
    assert!((params[0].value - 0.5).abs() < 1e-9, "{:?}", params[0]);

    let mut output = [0.0f32; FRAMES * 2];
    assert_eq!(audio.process(&[1.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-6, "{}", output[0]);
    assert!((output[1] - 0.5).abs() < 1e-6, "{}", output[1]);

    let updated = plugin.set_param(gain, 0.25).unwrap();
    assert!((updated.value - 0.25).abs() < 1e-9, "{:?}", updated);
    assert_eq!(audio.process(&[1.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.25).abs() < 1e-6, "{}", output[0]);

    let state = plugin.save_state().unwrap();
    let (mut second, mut second_audio) = Plugin::start(launch("faust-gain.dsp")).unwrap();
    second.load_state(state).unwrap();
    assert_eq!(second_audio.process(&[1.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.25).abs() < 1e-6, "{}", output[0]);
}

#[test]
fn a_saved_faust_source_reloads_in_a_restarted_host() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-reload", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("gain.dsp");
    std::fs::write(&path, "process = _ * 0.5;\n").unwrap();
    let (mut plugin, mut audio) = Plugin::start(launch_file(&path)).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    assert_eq!(audio.process(&[1.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-6, "{}", output[0]);
    plugin.save_state().unwrap();
    plugin.forget_state();

    std::fs::write(&path, "process = _ * 0.25;\n").unwrap();
    let mut audio = plugin.restart().unwrap();
    assert_eq!(audio.process(&[1.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.25).abs() < 1e-6, "{}", output[0]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_stdfaust_program_restarts_with_its_library() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-stdfaust.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 69, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|s| s.abs() > 1e-4), "the first instance is silent");
    let mut audio = plugin.restart().unwrap();
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|s| s.abs() > 1e-4), "the restarted instance is silent");
}

#[test]
fn one_faust_note_releases() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "held: {}", output[0]);
    let off = [suhina_ipc::Event::note_off(0, 0, 60, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-5, "released: {}", output[0]);
}

#[test]
fn a_faust_instrument_plays_notes_and_releases_them() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let params = plugin.params().unwrap();
    assert!(params.iter().any(|param| param.name == "freq" && param.hidden), "{params:?}");
    assert!(params.iter().any(|param| param.name == "gate" && param.hidden), "{params:?}");

    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-6, "one note: {}", output[0]);

    // A second note adds a voice.
    let second = [suhina_ipc::Event::note_on(0, 0, 64, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &second, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 1.0).abs() < 1e-6, "two notes: {}", output[0]);

    let off = [suhina_ipc::Event::note_off(0, 0, 60, 0.0), suhina_ipc::Event::note_off(0, 0, 64, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-6, "released: {}", output[0]);
}

#[test]
fn an_unpitched_faust_instrument_plays_without_a_frequency_parameter() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-gate.dsp")).unwrap();
    let params = plugin.params().unwrap();
    assert!(params.iter().any(|param| param.name == "gate" && param.hidden), "{params:?}");
    assert!(!params.iter().any(|param| param.name == "freq"), "{params:?}");
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-6, "the gate opened: {}", output[0]);
    let off = [suhina_ipc::Event::note_off(0, 0, 60, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-6, "the gate closed: {}", output[0]);
}

#[test]
fn a_faust_note_sets_its_velocity() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 0.5)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.25).abs() < 1e-5, "half velocity: {}", output[0]);
}

#[test]
fn a_faust_device_finds_a_library_beside_the_host() {
    let host = PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"));
    let folder = host.parent().unwrap().join("faust");
    std::fs::create_dir_all(&folder).unwrap();
    let name = format!("suhina-test-{}-lib", std::process::id());
    let library = folder.join(format!("{name}.lib"));
    std::fs::write(&library, "suhina_test_value = 0.375;\n").unwrap();
    let dsp = std::env::temp_dir().join(format!("suhina-test-{}-import.dsp", std::process::id()));
    std::fs::write(&dsp, format!("import(\"{name}.lib\"); process = suhina_test_value;\n")).unwrap();

    let (_plugin, mut audio) = Plugin::start(launch_file(&dsp)).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    assert_eq!(audio.process(&[0.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.375).abs() < 1e-5, "imported library: {}", output[0]);

    let _ = std::fs::remove_file(library);
    let _ = std::fs::remove_file(dsp);
    let _ = std::fs::remove_dir(folder);
}

#[test]
fn an_identified_faust_note_follows_its_expressions() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-pitch.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event {
        frame: 0,
        note: 7,
        kind: suhina_ipc::EventKind::NoteOn { channel: 0, key: 69, velocity: 1.0 },
    }];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.445).abs() < 1e-4, "base pitch: {}", output[0]);

    let up = [suhina_ipc::Event::expression(0, 7, 0, 12.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &up, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.885).abs() < 1e-4, "an octave up: {}", output[0]);

    let pressure = [suhina_ipc::Event::expression(0, 7, 1, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &pressure, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.985).abs() < 1e-4, "full pressure: {}", output[0]);

    let timbre = [suhina_ipc::Event::expression(0, 7, 2, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &timbre, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.99).abs() < 1e-4, "full timbre: {}", output[0]);

    let off = [suhina_ipc::Event {
        frame: 0,
        note: 7,
        kind: suhina_ipc::EventKind::NoteOff { channel: 0, key: 69, velocity: 0.0 },
    }];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-5, "released: {}", output[0]);
}

#[test]
fn a_parameter_event_reaches_a_running_faust_effect() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-gain.dsp")).unwrap();
    let gain = plugin.params().unwrap()[0].id;
    let mut output = [0.0f32; FRAMES * 2];
    let change = [suhina_ipc::Event::param(0, gain, 0.25)];
    assert_eq!(audio.process_with_events(&[1.0; FRAMES * 2], &change, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.25).abs() < 1e-6, "{}", output[0]);
}

#[test]
fn a_parameter_event_reaches_a_running_faust_instrument() {
    let (mut plugin, mut audio) = Plugin::start(launch("faust-gate.dsp")).unwrap();
    let gain = plugin.params().unwrap().into_iter().find(|param| param.name == "gain").expect("gain").id;
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-6, "{}", output[0]);
    let change = [suhina_ipc::Event::param(0, gain, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &change, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-6, "{}", output[0]);
}

#[test]
fn a_faust_device_uses_the_packaged_libraries() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-stdfaust.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|sample| sample.abs() > 1e-4), "the stdfaust oscillator is silent");
}

#[test]
fn a_broken_faust_program_is_a_load_error() {
    let started = Plugin::start(launch("faust-broken.dsp"));
    assert!(started.is_err(), "a broken program loaded");
}
