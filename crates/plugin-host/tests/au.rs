// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Audio Units through the real host and the engine's side: the registry scan, one AUv2 effect
//! rendered offline, and one AUv2 instrument played. macOS only: the units come with the system.

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::time::Duration;

use suhina_plugins::scan::Catalog;
use suhina_plugins::{Event, Launch, offline};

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
