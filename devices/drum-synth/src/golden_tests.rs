// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Golden renders: each scenario below is rendered through the device and compared with its file
//! in `tests/golden` (see the README there).

use std::path::PathBuf;

use super::*;
use suhina_device_api::{Device, NoteEvent, ProcessContext};

/// Largest difference from a golden file: above the last bits of an f32 across platforms' libm
/// (sin, exp, tan), far below any sound change.
const TOLERANCE: f32 = 1e-5;
const SR: f64 = 48_000.0;
const BLOCK: usize = 256;

struct Scenario {
    name: &'static str,
    /// Voice option index: Kick, Snare, Hi-hat, Clap, Tom, Cymbal.
    voice: usize,
    seconds: f64,
    /// Every n-th frame is kept, both sides.
    keep: usize,
    velocity: f32,
    settings: &'static [(&'static str, f64)],
}

const SCENARIOS: &[Scenario] = &[
    Scenario { name: "kick-default", voice: 0, seconds: 0.8, keep: 16, velocity: 1.0, settings: &[] },
    Scenario {
        name: "kick-tight",
        voice: 0,
        seconds: 0.4,
        keep: 8,
        velocity: 0.8,
        settings: &[
            ("kick_pitch", 90.0),
            ("kick_sweep", 1.0),
            ("kick_sweep_time", 0.015),
            ("kick_decay", 0.12),
            ("kick_click", 0.7),
            ("kick_drive", 0.8),
            ("kick_tone", 20_000.0),
        ],
    },
    Scenario {
        name: "kick-deep",
        voice: 0,
        seconds: 1.8,
        keep: 32,
        velocity: 1.0,
        settings: &[
            ("kick_pitch", 40.0),
            ("kick_sweep", 3.5),
            ("kick_sweep_time", 0.12),
            ("kick_decay", 1.2),
            ("kick_click", 0.0),
            ("kick_drive", 0.0),
            ("kick_tone", 800.0),
        ],
    },
    Scenario { name: "snare-default", voice: 1, seconds: 0.8, keep: 16, velocity: 1.0, settings: &[] },
    Scenario {
        name: "snare-crisp",
        voice: 1,
        seconds: 0.5,
        keep: 10,
        velocity: 0.9,
        settings: &[
            ("snare_tune", 280.0),
            ("snare_body_decay", 0.06),
            ("snare_noise_level", 1.0),
            ("snare_noise_decay", 0.09),
            ("snare_noise_color", 9_000.0),
            ("snare_balance", 0.8),
        ],
    },
    Scenario {
        name: "snare-fat",
        voice: 1,
        seconds: 1.2,
        keep: 24,
        velocity: 1.0,
        settings: &[
            ("snare_tune", 140.0),
            ("snare_body_decay", 0.35),
            ("snare_noise_level", 0.5),
            ("snare_noise_decay", 0.6),
            ("snare_noise_color", 1_800.0),
            ("snare_balance", 0.3),
        ],
    },
    Scenario { name: "hihat-default", voice: 2, seconds: 0.5, keep: 10, velocity: 1.0, settings: &[] },
    Scenario {
        name: "hihat-tight",
        voice: 2,
        seconds: 0.25,
        keep: 6,
        velocity: 0.8,
        settings: &[
            ("hihat_tune", 7.0),
            ("hihat_decay", 0.02),
            ("hihat_bandpass", 13_000.0),
            ("hihat_highpass", 8_000.0),
            ("hihat_noise", 0.8),
            ("hihat_choke", 1.0),
        ],
    },
    Scenario {
        name: "hihat-open",
        voice: 2,
        seconds: 1.8,
        keep: 32,
        velocity: 1.0,
        settings: &[
            ("hihat_tune", -12.0),
            ("hihat_decay", 1.2),
            ("hihat_bandpass", 5_000.0),
            ("hihat_highpass", 2_000.0),
            ("hihat_noise", 0.2),
            ("hihat_choke", 2.0),
        ],
    },
    Scenario { name: "clap-default", voice: 3, seconds: 0.9, keep: 16, velocity: 1.0, settings: &[] },
    Scenario {
        name: "clap-tight",
        voice: 3,
        seconds: 0.4,
        keep: 8,
        velocity: 0.9,
        settings: &[
            ("clap_bursts", 2.0),
            ("clap_spacing", 0.004),
            ("clap_tail", 0.08),
            ("clap_bandpass", 3_000.0),
            ("clap_width", 0.4),
        ],
    },
    Scenario {
        name: "clap-wide",
        voice: 3,
        seconds: 1.3,
        keep: 24,
        velocity: 1.0,
        settings: &[
            ("clap_bursts", 6.0),
            ("clap_spacing", 0.025),
            ("clap_tail", 0.7),
            ("clap_bandpass", 800.0),
            ("clap_width", 2.5),
        ],
    },
    Scenario { name: "tom-default", voice: 4, seconds: 1.0, keep: 16, velocity: 1.0, settings: &[] },
    Scenario {
        name: "tom-high",
        voice: 4,
        seconds: 0.5,
        keep: 10,
        velocity: 0.9,
        settings: &[
            ("tom_pitch", 320.0),
            ("tom_bend", 0.2),
            ("tom_bend_time", 0.02),
            ("tom_decay", 0.2),
            ("tom_skin", 0.9),
        ],
    },
    Scenario {
        name: "tom-low",
        voice: 4,
        seconds: 2.0,
        keep: 32,
        velocity: 1.0,
        settings: &[
            ("tom_pitch", 70.0),
            ("tom_bend", 1.8),
            ("tom_bend_time", 0.3),
            ("tom_decay", 1.4),
            ("tom_skin", 0.0),
        ],
    },
    Scenario { name: "cymbal-default", voice: 5, seconds: 4.5, keep: 64, velocity: 1.0, settings: &[] },
    Scenario {
        name: "cymbal-bright",
        voice: 5,
        seconds: 2.0,
        keep: 32,
        velocity: 0.9,
        settings: &[
            ("cymbal_tune", 12.0),
            ("cymbal_decay", 1.2),
            ("cymbal_brightness", 9_000.0),
            ("cymbal_ring", 0.9),
            ("cymbal_noise", 0.8),
        ],
    },
    Scenario {
        name: "cymbal-dark",
        voice: 5,
        seconds: 8.0,
        keep: 128,
        velocity: 1.0,
        settings: &[
            ("cymbal_tune", -12.0),
            ("cymbal_decay", 6.0),
            ("cymbal_brightness", 1_500.0),
            ("cymbal_ring", 0.0),
            ("cymbal_noise", 0.0),
        ],
    },
];

fn render(scenario: &Scenario) -> Vec<f32> {
    let mut device = DrumSynth::with_rate(SR).expect("48 kHz is a supported rate");
    let set = |device: &mut DrumSynth, id: &str, value: f64| {
        let index = INFO.param_index(id).unwrap_or_else(|| panic!("parameter {id} exists"));
        device.set_param(index, value);
    };
    set(&mut device, "voice", scenario.voice as f64);
    for &(id, value) in scenario.settings {
        set(&mut device, id, value);
    }
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: scenario.velocity });
    let frames = (scenario.seconds * SR) as usize;
    let mut full = vec![0.0f32; frames * 2];
    let mut cursor = 0;
    while cursor < frames {
        let size = (frames - cursor).min(BLOCK);
        device.process(&ProcessContext::default(), &mut full[cursor * 2..(cursor + size) * 2]);
        cursor += size;
    }
    let mut kept = Vec::with_capacity((frames / scenario.keep + 1) * 2);
    for frame in (0..frames).step_by(scenario.keep) {
        kept.push(full[frame * 2]);
        kept.push(full[frame * 2 + 1]);
    }
    kept
}

#[test]
fn renders_like_the_golden_files() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    for scenario in SCENARIOS {
        let rendered = render(scenario);
        assert!(rendered.iter().all(|sample| sample.is_finite()), "{}", scenario.name);
        let path = dir.join(format!("{}.f32", scenario.name));
        suhina_test_support::assert_golden_f32(&path, &rendered, TOLERANCE);
    }
}

#[test]
fn every_scenario_has_its_own_file() {
    if suhina_test_support::blessing() {
        return;
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("golden directory exists")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".f32"))
        .map(|name| name.trim_end_matches(".f32").to_owned())
        .collect();
    files.sort();
    let mut names: Vec<String> = SCENARIOS.iter().map(|scenario| scenario.name.to_owned()).collect();
    names.sort();
    assert_eq!(files, names, "every scenario has one golden file and no stray .f32 files remain");
}
