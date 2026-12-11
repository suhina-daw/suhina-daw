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
    Launch {
        host: PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host")),
        plugin: format!("faust:{}", fixture(name).display()),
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
fn a_broken_faust_program_is_a_load_error() {
    let started = Plugin::start(launch("faust-broken.dsp"));
    assert!(started.is_err(), "a broken program loaded");
}
