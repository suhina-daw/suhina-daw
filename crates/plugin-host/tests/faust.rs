// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Faust devices in the plug-in host (ADR 0043): a `.dsp` loads in a sandboxed process, runs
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
fn an_all_notes_off_controller_releases_a_faust_instrument() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "the note plays: {}", output[0]);
    let off = [suhina_ipc::Event {
        frame: 0,
        note: -1,
        kind: suhina_ipc::EventKind::Controller { channel: 0, number: 123, value: 0.0 },
    }];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!(output[0].abs() < 1e-5, "all notes off releases the voice: {}", output[0]);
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
fn an_ordinary_note_on_keeps_an_identified_voice_on_its_key() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let identified = [suhina_ipc::Event {
        frame: 0,
        note: 7,
        kind: suhina_ipc::EventKind::NoteOn { channel: 0, key: 60, velocity: 1.0 },
    }];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &identified, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "identified: {}", output[0]);
    // Another channel's ordinary note at the key is another note: both voices sound.
    let ordinary = [suhina_ipc::Event::note_on(0, 1, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &ordinary, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 1.0).abs() < 1e-5, "both: {}", output[0]);
    let off = [suhina_ipc::Event::note_off(0, 1, 60, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "the identified note still sounds: {}", output[0]);
}

#[test]
fn an_ordinary_note_off_keeps_an_identified_voice_on_its_key() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let identified = [suhina_ipc::Event {
        frame: 0,
        note: 7,
        kind: suhina_ipc::EventKind::NoteOn { channel: 0, key: 60, velocity: 1.0 },
    }];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &identified, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "identified: {}", output[0]);
    // An ordinary note-off at the same channel and key names the ordinary note, not this one.
    let off = [suhina_ipc::Event::note_off(0, 0, 60, 0.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &off, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 0.5).abs() < 1e-5, "the identified note still sounds: {}", output[0]);
}

#[test]
fn ordinary_notes_at_one_key_on_two_channels_stay_independent() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let first = [suhina_ipc::Event::note_on(0, 2, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &first, &mut output, PATIENT), Outcome::Done);
    let second = [suhina_ipc::Event::note_on(0, 3, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &second, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 1.0).abs() < 1e-5, "both channels: {}", output[0]);
    // A retrigger on channel 2 replaces only that channel's voice.
    let again = [suhina_ipc::Event::note_on(0, 2, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &again, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 1.0).abs() < 1e-5, "the other channel stays: {}", output[0]);
}

#[test]
fn a_sample_rate_change_reinitialises_the_spare_voice() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-rate.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    audio.reconfigure(96_000.0, PATIENT).unwrap();
    let first = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &first, &mut output, PATIENT), Outcome::Done);
    assert!((output[0] - 2.0).abs() < 1e-5, "the active voice at 96 kHz: {}", output[0]);
    // The one voice is stolen: the old one fades over 256 frames while the note starts on the
    // spare. A spare left at 48 kHz would read 1.0 instead of 2.0 here.
    let second = [suhina_ipc::Event::note_on(0, 0, 64, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &second, &mut output, PATIENT), Outcome::Done);
    assert!(output[0] > 3.5, "the spare runs at 96 kHz: {}", output[0]);
}

#[test]
fn a_faust_control_marked_hidden_stays_out_of_the_panel() {
    let (mut plugin, _audio) = Plugin::start(launch("faust-hidden.dsp")).unwrap();
    let params = plugin.params().unwrap();
    assert!(params.iter().any(|param| param.name == "gain" && !param.hidden), "{params:?}");
    assert!(params.iter().any(|param| param.name == "bend" && param.hidden), "{params:?}");
}

#[test]
fn two_faust_controls_with_one_label_in_different_groups_keep_their_groups() {
    let (mut plugin, _audio) = Plugin::start(launch("faust-groups.dsp")).unwrap();
    let params = plugin.params().unwrap();
    let groups: Vec<&str> =
        params.iter().filter(|param| param.name == "Gain").map(|param| param.group.as_str()).collect();
    assert_eq!(groups.len(), 2, "{params:?}");
    assert!(groups.contains(&"Osc 1"), "{params:?}");
    assert!(groups.contains(&"Osc 2"), "{params:?}");
    let mix = params.iter().find(|param| param.name == "Mix").expect("the Mix control");
    assert!(mix.group.is_empty(), "a label that is not repeated keeps its name alone: {mix:?}");
}

#[test]
fn a_faust_state_is_brought_into_its_parameters_range() {
    let (mut plugin, _audio) = Plugin::start(launch("faust-gain.dsp")).unwrap();
    let mut state = plugin.save_state().unwrap();
    state.data[13..21].copy_from_slice(&f64::NAN.to_le_bytes());
    plugin.load_state(state).unwrap();
    let value = plugin.params().unwrap()[0].value;
    assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{value}");
    let mut state = plugin.save_state().unwrap();
    state.data[13..21].copy_from_slice(&2.0f64.to_le_bytes());
    plugin.load_state(state).unwrap();
    assert_eq!(plugin.params().unwrap()[0].value, 1.0);
}

#[test]
fn a_dattorro_demo_plays_from_the_packaged_set() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-dattorro.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let mut input = [0.0f32; FRAMES * 2];
    input[0] = 1.0;
    input[1] = 1.0;
    let mut heard = false;
    for _ in 0..8 {
        assert_eq!(audio.process(&input, &mut output, PATIENT), Outcome::Done);
        heard |= output.iter().any(|sample| sample.abs() > 1e-6);
        input.fill(0.0);
    }
    assert!(heard, "the dattorro demo is silent");
}

#[test]
fn a_broken_faust_program_is_a_load_error() {
    let started = Plugin::start(launch("faust-broken.dsp"));
    assert!(started.is_err(), "a broken program loaded");
}

#[test]
fn a_faust_program_with_too_many_channels_is_a_load_error() {
    let error = Plugin::start(launch("faust-channels.dsp")).err().expect("a 65-channel program loaded");
    assert!(error.to_string().contains("more than 64"), "{error}");
}

#[test]
fn a_faust_instrument_needs_a_writable_gate() {
    let error = Plugin::start(launch("faust-gate-read-only.dsp")).err().expect("a read-only gate loaded");
    assert!(error.to_string().contains("writable"), "{error}");
}

#[test]
fn a_faust_source_over_one_mib_is_a_load_error() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-big", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("big.dsp");
    std::fs::write(&path, format!("{}process = _;\n", " ".repeat(1024 * 1024))).unwrap();
    let error = Plugin::start(launch_file(&path)).err().expect("a source over 1 MiB loaded");
    assert!(error.to_string().contains("1 MiB"), "{error}");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_faust_audio_reset_clears_every_voice_and_its_id() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-synth.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let on = [suhina_ipc::Event::note_on(0, 0, 60, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &on, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|sample| sample.abs() > 1e-6), "the note sounds");
    audio.reset_audio(PATIENT).unwrap();
    assert_eq!(audio.process(&[0.0; FRAMES * 2], &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().all(|sample| *sample == 0.0), "the reset leaves no voice or tail: {output:?}");
    // The session starts its host note ids again at 1: a voice that kept id 1 would meet the
    // new note as a duplicate, so the id is cleared too.
    let again = [suhina_ipc::Event::note_on(0, 0, 64, 1.0)];
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &again, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|sample| sample.abs() > 1e-6), "a note after the reset sounds: {output:?}");
}

#[test]
fn a_faust_soundfile_call_is_a_load_error() {
    let error = Plugin::start(launch("faust-soundfile.dsp")).err().expect("a soundfile program loaded");
    assert!(error.to_string().contains("soundfile"), "{error}");
}

#[test]
fn a_faust_soundfile_call_in_a_local_import_is_a_load_error() {
    let error =
        Plugin::start(launch("faust-soundfile-import.dsp")).err().expect("an imported soundfile program loaded");
    assert!(error.to_string().contains("soundfile"), "{error}");
}

#[test]
fn the_ember_sixteen_voice_instrument_plays() {
    let (_plugin, mut audio) = Plugin::start(launch("faust-ember.dsp")).unwrap();
    let mut output = [0.0f32; FRAMES * 2];
    let mut notes = Vec::new();
    for key in 60..68 {
        notes.push(suhina_ipc::Event::note_on(0, 0, key, 0.8));
    }
    assert_eq!(audio.process_with_events(&[0.0; FRAMES * 2], &notes, &mut output, PATIENT), Outcome::Done);
    assert!(output.iter().any(|sample| sample.abs() > 1e-5), "the eight notes are silent: {output:?}");
}

#[test]
fn a_relative_faust_path_is_a_load_error() {
    let error =
        Plugin::start(launch_file(std::path::Path::new("../outside.dsp"))).err().expect("a relative Faust path loaded");
    assert!(error.to_string().contains("absolute"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_faust_source_that_is_not_a_plain_file_is_a_load_error() {
    let folder = std::env::temp_dir().join(format!("suhina-test-{}-faust-pipe", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("source.dsp");
    let made = std::process::Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(made.success());
    // The read is bounded: a named pipe with no writer is refused at once, not waited on.
    let error = Plugin::start(launch_file(&path)).err().expect("a named pipe loaded");
    assert!(error.to_string().contains("not a file"), "{error}");
    let _ = std::fs::remove_dir_all(folder);
}
