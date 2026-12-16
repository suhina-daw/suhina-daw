// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! AUv3 through the real host: a system extension is instantiated out of process, renders
//! through its render block, lists its parameter tree and round-trips its `fullState`. macOS
//! only: the extension comes with the system.

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::time::Duration;

use suhina_plugins::Launch;

/// SiriAUSP is an AUv3 speech-synthesis extension macOS ships; its render block is silent until
/// a voice speaks, but it exercises instantiation, the buses and the parameter tree.
const SPEC: &str = "au3:ausp/axsr/appl";

fn host() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_suhina-plugin-host"))
}

fn launch(max_frames: u32) -> Launch {
    Launch {
        host: host(),
        plugin: SPEC.into(),
        channels: 2,
        max_frames,
        sample_rate: 48_000.0,
        timeout: Duration::from_secs(30),
        group: None,
        ara: None,
    }
}

#[test]
fn an_au_v3_extension_lists_its_parameters_and_round_trips_its_state() {
    let (mut plugin, mut audio) =
        suhina_plugins::Plugin::start(launch(512)).unwrap_or_else(|e| panic!("{SPEC} did not start: {e}"));
    let params = plugin.params().unwrap_or_else(|e| panic!("{e}"));
    assert!(!params.is_empty(), "SiriAUSP has parameters");
    assert!(params.iter().all(|param| param.max >= param.min), "{params:?}");
    let state = plugin.save_state().unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.data.is_empty(), "fullState is written as a property list");
    plugin.load_state(state).unwrap_or_else(|e| panic!("{e}"));
    let again = plugin.params().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again.len(), params.len());
    // The state was loaded with the audio thread stopped to replace the host's watch; it runs
    // again afterwards.
    let mut output = [0.0f32; 512];
    let outcome = audio.process(&[0.0f32; 512], &mut output, Duration::from_secs(30));
    assert_eq!(outcome, suhina_ipc::Outcome::Done, "the audio thread did not start again after the state");
}

#[test]
fn an_au_v3_extension_renders_through_its_render_block() {
    let input = vec![0.0f32; 4096];
    let rendered = suhina_plugins::offline::render(launch(512), &input, 0)
        .unwrap_or_else(|e| panic!("{SPEC} did not render: {e}"));
    assert_eq!(rendered.samples.len(), input.len());
    assert!(rendered.latency < 48_000, "a speech unit's latency stays under a second");
}

#[test]
fn an_au_v3_extension_without_a_view_has_no_editor() {
    let (mut plugin, _audio) =
        suhina_plugins::Plugin::start(launch(512)).unwrap_or_else(|e| panic!("{SPEC} did not start: {e}"));
    assert!(plugin.open_editor().is_err(), "SiriAUSP publishes no Cocoa view controller");
}
