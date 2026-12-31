// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Golden renders: every scenario below is rendered and compared with its file in
//! `tests/golden` (see the README there).

use std::path::{Path, PathBuf};

use super::*;

/// Largest difference from a golden file. Above the last bits of an f32, so the libm of another
/// platform (sin, exp, pow) does not fail it; far below anything a change to the sound gives.
const TOLERANCE: f32 = 1e-6;
/// Frames per block, as a host gives them; a change splits the block it falls in.
const BLOCK: usize = 256;

/// The stereo signal fed in: a function of the sample rate and the frame.
type Input = fn(f64, usize) -> [f32; 2];

struct Scenario {
    name: &'static str,
    sample_rate: f64,
    seconds: f64,
    /// Every n-th frame is kept in the file, both sides.
    keep: usize,
    input: Input,
    /// Set before `prepare`.
    settings: &'static [(usize, f64)],
    /// (seconds, parameter, value), set while playing, in time order.
    changes: &'static [(f64, usize, f64)],
}

const SOFT_SINE: [(usize, f64); 13] = [
    (param::ROUTING, 0.0),
    (param::DRIVE, 12.0),
    (param::COMPAMOUNT, 0.0),
    (param::FEEDBACKAMOUNT, 0.0),
    (param::STAGE1SHAPERON, 1.0),
    (param::STAGE1SHAPERTYPE, 0.0),
    (param::STAGE1SHAPERAMOUNT, 0.5),
    (param::STAGE1FILTERON, 0.0),
    (param::STAGE2ON, 0.0),
    (param::STAGE3ON, 0.0),
    (param::TONEAMOUNT, 0.3),
    (param::COLOR, 1.0),
    (param::MIX, 1.0),
];

const FILTERED: [(usize, f64); 11] = [
    (param::ROUTING, 0.0),
    (param::COMPAMOUNT, 0.0),
    (param::FEEDBACKAMOUNT, 0.0),
    (param::STAGE1SHAPERON, 0.0),
    (param::STAGE1FILTERON, 1.0),
    (param::STAGE1FILTERTYPE, 5.0),
    (param::STAGE1FILTERFREQUENCY, 1200.0),
    (param::STAGE1FILTERRESONANCE, 0.6),
    (param::STAGE1FILTERMORPH, 0.2),
    (param::STAGE2ON, 0.0),
    (param::STAGE3ON, 0.0),
];

const FEEDBACK: [(usize, f64); 11] = [
    (param::ROUTING, 0.0),
    (param::COMPAMOUNT, 0.0),
    (param::FEEDBACKAMOUNT, 0.5),
    (param::FEEDBACKTIMEMODE, 0.0),
    (param::FEEDBACKTIME, 0.02),
    (param::FEEDBACKGATE, 0.0),
    (param::STAGE1SHAPERON, 0.0),
    (param::STAGE1FILTERON, 0.0),
    (param::STAGE2ON, 0.0),
    (param::STAGE3ON, 0.0),
    (param::MIX, 1.0),
];

const MODULATED: [(usize, f64); 10] = [
    (param::ROUTING, 0.0),
    (param::COMPAMOUNT, 0.0),
    (param::STAGE1SHAPERON, 0.0),
    (param::STAGE1FILTERON, 0.0),
    (param::STAGE2ON, 0.0),
    (param::STAGE3ON, 0.0),
    (param::OUTPUT, -24.0),
    (param::LFO1RATEMODE, 0.0),
    (param::LFO1RATE, 2.0),
    (param::MODOUTPUTLFO1, 0.5),
];

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "defaults",
        sample_rate: 48_000.0,
        seconds: 0.25,
        keep: 12,
        input: tone,
        settings: &[],
        changes: &[],
    },
    Scenario {
        name: "single-soft-sine",
        sample_rate: 16_000.0,
        seconds: 0.25,
        keep: 4,
        input: tone,
        settings: &SOFT_SINE,
        changes: &[],
    },
    Scenario {
        name: "filter-morph",
        sample_rate: 16_000.0,
        seconds: 0.25,
        keep: 4,
        input: noise,
        settings: &FILTERED,
        changes: &[],
    },
    Scenario {
        name: "feedback",
        sample_rate: 16_000.0,
        seconds: 0.25,
        keep: 4,
        input: shot,
        settings: &FEEDBACK,
        changes: &[],
    },
    Scenario {
        name: "modulated",
        sample_rate: 16_000.0,
        seconds: 0.5,
        keep: 8,
        input: tone,
        settings: &MODULATED,
        changes: &[],
    },
    Scenario {
        name: "changes",
        sample_rate: 16_000.0,
        seconds: 0.5,
        keep: 8,
        input: tone,
        settings: &SOFT_SINE,
        changes: &[
            (0.15, param::STAGE1SHAPERTYPE, 1.0),
            (0.25, param::STAGE1SHAPERAMOUNT, 0.8),
            (0.35, param::MIX, 0.5),
            (0.40, param::OUTPUT, -6.0),
        ],
    },
];

/// 110 Hz on the left and 165 Hz on the right at a third of full scale.
fn tone(sample_rate: f64, frame: usize) -> [f32; 2] {
    let t = frame as f64 / sample_rate;
    let left = 0.33 * (std::f64::consts::TAU * 110.0 * t).sin();
    let right = 0.33 * (std::f64::consts::TAU * 165.0 * t).sin();
    [left as f32, right as f32]
}

/// A short broadband impulse followed by silence.
fn shot(sample_rate: f64, frame: usize) -> [f32; 2] {
    let _ = sample_rate;
    if frame == 0 { [0.25, 0.25] } else { [0.0, 0.0] }
}

/// Repeatable white noise at a quarter scale, different on each side.
fn noise(sample_rate: f64, frame: usize) -> [f32; 2] {
    let _ = sample_rate;
    let mut x = (frame as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 31;
    let a = (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
    let mut y = x.wrapping_mul(0xbf58_476d_1ce4_e5b9).wrapping_add(0x1234_5678);
    y ^= y >> 29;
    let b = (y >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
    [0.25 * a, 0.25 * b]
}

/// A harmonic tone with noise, to let every preset show its sound.
fn preset_bed(sample_rate: f64, frame: usize) -> [f32; 2] {
    let [left, right] = tone(sample_rate, frame);
    let [noise_left, noise_right] = noise(sample_rate, frame);
    [left * 0.7 + noise_left * 0.6, right * 0.7 + noise_right * 0.6]
}

fn render(scenario: &Scenario) -> Vec<f32> {
    render_with(scenario, scenario.settings)
}

fn render_with(scenario: &Scenario, settings: &[(usize, f64)]) -> Vec<f32> {
    let mut device = Lion::new();
    for &(index, value) in settings {
        device.set_param(index, value);
    }
    device.prepare(scenario.sample_rate).expect("a supported rate");
    let frames = (scenario.seconds * scenario.sample_rate) as usize;
    let mut buffer = vec![0.0f32; frames * 2];
    for (frame, pair) in buffer.as_chunks_mut::<2>().0.iter_mut().enumerate().take(frames) {
        let [left, right] = (scenario.input)(scenario.sample_rate, frame);
        pair[0] = left;
        pair[1] = right;
    }
    let mut changes = scenario.changes.to_vec();
    changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut at = 0usize;
    let mut frame = 0usize;
    while frame < frames {
        let end = (frame + BLOCK).min(frames);
        while let Some(&(seconds, index, value)) = changes.get(at) {
            let change_frame = (seconds * scenario.sample_rate).round() as usize;
            if change_frame <= frame {
                device.set_param(index, value);
                at += 1;
            } else {
                break;
            }
        }
        let mut next = end;
        if let Some(&(seconds, _, _)) = changes.get(at) {
            let change_frame = (seconds * scenario.sample_rate).round() as usize;
            if change_frame > frame && change_frame < end {
                next = change_frame;
            }
        }
        device.process(&ProcessContext::default(), &mut buffer[frame * 2..next * 2]);
        frame = next;
        if frame == end {
            while let Some(&(seconds, index, value)) = changes.get(at) {
                let change_frame = (seconds * scenario.sample_rate).round() as usize;
                if change_frame <= frame {
                    device.set_param(index, value);
                    at += 1;
                } else {
                    break;
                }
            }
        }
    }
    buffer.as_chunks::<2>().0.iter().step_by(scenario.keep).flat_map(|frame| [frame[0], frame[1]]).collect()
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// A golden file holds exactly one little-endian f32 per rendered sample, all finite, and each
/// differs from the fresh render by at most [`TOLERANCE`].
fn compare_golden(label: &str, rendered: &[f32], bytes: &[u8]) {
    assert_eq!(bytes.len(), rendered.len() * 4, "{label}: size");
    let golden: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    assert_eq!(rendered.len(), golden.len(), "{label}: length");
    assert!(golden.iter().all(|v| v.is_finite()), "{label}: non-finite golden reference");
    let mut worst = 0.0f32;
    for (a, b) in rendered.iter().zip(&golden) {
        let difference = (a - b).abs();
        assert!(difference.is_finite(), "{label}: non-finite difference");
        worst = worst.max(difference);
    }
    assert!(worst <= TOLERANCE, "{label}: differs by {worst}");
}

#[test]
fn renders_like_the_golden_files() {
    let bless = std::env::var_os("SUHINA_BLESS").is_some();
    let dir = golden_dir();
    std::fs::create_dir_all(&dir).expect("golden directory");
    for scenario in SCENARIOS {
        let rendered = render(scenario);
        assert!(rendered.iter().all(|v| v.is_finite()), "{}: non-finite output", scenario.name);
        assert!(rendered.iter().any(|v| v.abs() > 0.01), "{}: silent output", scenario.name);
        let path = dir.join(format!("{}.f32", scenario.name));
        if bless {
            let bytes: Vec<u8> = rendered.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(&path, bytes).expect("write golden");
            continue;
        }
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        compare_golden(scenario.name, &rendered, &bytes);
    }
}

/// The golden files of the stock presets are named this, then the preset's name.
const PRESET_PREFIX: &str = "preset-";

/// The stock presets of `presets/lion`, by name, each with its values by index.
fn stock_presets() -> Vec<(String, Vec<(usize, f64)>)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets/lion");
    let mut presets: Vec<(String, Vec<(usize, f64)>)> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|entry| {
            let path = entry.path();
            let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let values = file["params"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(id, value)| {
                    let index =
                        INFO.param_index(id).unwrap_or_else(|| panic!("{}: unknown parameter {id}", path.display()));
                    let value = value.as_f64().unwrap_or_else(|| panic!("{}: {id} is not a number", path.display()));
                    (index, value)
                })
                .collect();
            (file["name"].as_str().unwrap().to_string(), values)
        })
        .collect();
    presets.sort_by(|a, b| a.0.cmp(&b.0));
    presets
}

/// Each stock preset renders like its golden file: the preset bed through it, 0.6 s at 48 kHz
/// (ADR 0014 › 5: a render of each preset where the device has golden renders). A preset without
/// its file, or a file without its preset, fails too.
#[test]
fn every_stock_preset_renders_like_its_golden_file() {
    let bless = std::env::var_os("SUHINA_BLESS").is_some();
    let presets = stock_presets();
    assert!(!presets.is_empty(), "Lion ships presets");
    for (name, values) in &presets {
        let scenario = Scenario {
            name: "preset",
            sample_rate: 48_000.0,
            seconds: 0.6,
            keep: 24,
            input: preset_bed,
            settings: &[],
            changes: &[],
        };
        let ours = render_with(&scenario, values);
        assert!(ours.iter().all(|v| v.is_finite()), "{name}: non-finite output");
        assert!(ours.iter().any(|v| v.abs() > 0.01), "{name}: silent output");
        let path = golden_dir().join(format!("{PRESET_PREFIX}{name}.f32"));
        if bless {
            std::fs::write(&path, ours.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            continue;
        }
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}; run with SUHINA_BLESS=1", path.display()));
        compare_golden(name, &ours, &bytes);
    }
    let mut files: Vec<String> = std::fs::read_dir(golden_dir())
        .unwrap()
        .filter_map(|e| {
            e.ok()?.file_name().into_string().ok()?.strip_prefix(PRESET_PREFIX)?.strip_suffix(".f32").map(str::to_owned)
        })
        .collect();
    files.sort_unstable();
    let names: Vec<String> = presets.into_iter().map(|(name, _)| name).collect();
    assert_eq!(files, names, "a preset's golden file without its preset, or the other way round");
}

#[test]
#[should_panic(expected = "non-finite golden reference")]
fn a_nan_golden_reference_is_refused() {
    let bytes = f32::NAN.to_le_bytes();
    compare_golden("nan", &[0.0], &bytes);
}

#[test]
#[should_panic(expected = "size")]
fn a_golden_with_a_trailing_byte_is_refused() {
    let mut bytes = 0.0f32.to_le_bytes().to_vec();
    bytes.push(0);
    compare_golden("trailing", &[0.0], &bytes);
}

#[test]
fn every_scenario_has_its_own_file() {
    let dir = golden_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|e| e.file_name().into_string().ok())
                .filter_map(|name| name.strip_suffix(".f32").map(str::to_owned))
                .filter(|name| !name.starts_with(PRESET_PREFIX))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut scenarios: Vec<String> = SCENARIOS.iter().map(|s| s.name.to_owned()).collect();
    scenarios.sort();
    assert_eq!(names, scenarios);
}
