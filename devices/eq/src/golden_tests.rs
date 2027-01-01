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
    /// Bands 1 to 8 placed at the first placement and bands 9 to 16 in use at the second, as a
    /// project saved with two curves loads (docs/spec/eq.md › Projects saved with two curves).
    split: Option<(f64, f64)>,
    /// (seconds, parameter, value), set while playing, in time order.
    changes: &'static [(f64, usize, f64)],
}

/// Band `band` (from 1): `field` set to `value`.
const fn at(band: usize, field: usize, value: f64) -> (usize, f64) {
    (param::band(band - 1, field), value)
}

/// The default bands switched off, so a scenario hears only the bands it sets.
const QUIET: [(usize, f64); 4] =
    [at(1, param::ON, 0.0), at(2, param::ON, 0.0), at(3, param::ON, 0.0), at(4, param::ON, 0.0)];

/// The placements of [`PLACE_NAMES`].
const LEFT: f64 = 1.0;
const RIGHT: f64 = 2.0;
const MID: f64 = 3.0;
const SIDE: f64 = 4.0;

/// Band 3, the defaults' bell at 1 kHz, Dynamic: −12 dB over a −24 dB threshold, quick.
const DYNAMIC_BELL: [(usize, f64); 10] = [
    QUIET[0],
    QUIET[1],
    QUIET[2],
    QUIET[3],
    at(3, param::ON, 1.0),
    at(3, param::MODE, 1.0),
    at(3, param::RANGE, -12.0),
    at(3, param::THRESHOLD, -24.0),
    at(3, param::ATTACK, 0.005),
    at(3, param::RELEASE, 0.08),
];

/// Band 3, a wide Spectral bell at 2 kHz cutting what stands out by up to 12 dB, far over a low
/// threshold, in the way `way` (`WAY_NAMES`).
const fn spectral_band(way: f64) -> [(usize, f64); 12] {
    [
        QUIET[0],
        QUIET[1],
        QUIET[2],
        QUIET[3],
        at(3, param::ON, 1.0),
        at(3, param::FREQUENCY, 2_000.0),
        at(3, param::Q, 0.5),
        at(3, param::MODE, 2.0),
        at(3, param::RANGE, -12.0),
        at(3, param::THRESHOLD, -60.0),
        at(3, param::DETAIL, 0.9),
        (param::SPECTRAL_WAY, way),
    ]
}

const SPECTRAL_LINEAR: [(usize, f64); 12] = spectral_band(2.0);
const SPECTRAL_LOOK_AHEAD: [(usize, f64); 12] = spectral_band(1.0);
const SPECTRAL_LOW_LATENCY: [(usize, f64); 12] = spectral_band(0.0);
/// The Linear Phase band Soft, its threshold out of reach: how far the resonance stands out
/// decides alone.
const SPECTRAL_SOFT: [(usize, f64); 14] = {
    let band = spectral_band(2.0);
    [
        band[0],
        band[1],
        band[2],
        band[3],
        band[4],
        band[5],
        band[6],
        band[7],
        band[8],
        band[9],
        band[10],
        band[11],
        at(3, param::THRESHOLD, 0.0),
        at(3, param::SOFT, 1.0),
    ]
};

const SCENARIOS: &[Scenario] = &[
    // Every control at its default: four bands on, none with gain, so the noise passes.
    Scenario {
        name: "defaults",
        sample_rate: 48_000.0,
        seconds: 0.2,
        keep: 12,
        input: noise_bed,
        settings: &[],
        split: None,
        changes: &[],
    },
    Scenario {
        name: "every-type",
        sample_rate: 44_100.0,
        seconds: 0.2,
        keep: 9,
        input: noise_bed,
        settings: &[
            QUIET[0],
            QUIET[1],
            QUIET[2],
            QUIET[3],
            at(1, param::ON, 1.0),
            at(1, param::TYPE, LOW_CUT as f64),
            at(1, param::SLOPE, STEEP_SLOPE as f64),
            at(1, param::FREQUENCY, 60.0),
            at(2, param::ON, 1.0),
            at(2, param::TYPE, LOW_CUT as f64),
            at(2, param::FREQUENCY, 120.0),
            at(2, param::Q, 3.0),
            at(3, param::ON, 1.0),
            at(3, param::TYPE, 1.0),
            at(3, param::FREQUENCY, 250.0),
            at(3, param::GAIN, 6.0),
            at(4, param::ON, 1.0),
            at(4, param::TYPE, 2.0),
            at(4, param::FREQUENCY, 900.0),
            at(4, param::GAIN, -9.0),
            at(5, param::ON, 1.0),
            at(5, param::TYPE, 3.0),
            at(5, param::FREQUENCY, 2_500.0),
            at(5, param::Q, 4.0),
            at(6, param::ON, 1.0),
            at(6, param::TYPE, 4.0),
            at(6, param::FREQUENCY, 6_000.0),
            at(6, param::GAIN, 4.0),
            at(7, param::ON, 1.0),
            at(7, param::TYPE, HIGH_CUT as f64),
            at(7, param::FREQUENCY, 14_000.0),
            at(7, param::Q, 2.0),
            at(8, param::ON, 1.0),
            at(8, param::TYPE, HIGH_CUT as f64),
            at(8, param::SLOPE, STEEP_SLOPE as f64),
            at(8, param::FREQUENCY, 18_000.0),
        ],
        split: None,
        changes: &[],
    },
    Scenario {
        name: "adaptive-q-and-scale",
        sample_rate: 16_000.0,
        seconds: 0.2,
        keep: 4,
        input: noise_bed,
        settings: &[at(2, param::GAIN, 12.0), at(3, param::GAIN, -4.0), at(4, param::GAIN, 8.0), (param::SCALE, -1.5)],
        split: None,
        changes: &[],
    },
    Scenario {
        name: "left-right",
        sample_rate: 16_000.0,
        seconds: 0.2,
        keep: 4,
        input: noise_bed,
        settings: &[at(3, param::GAIN, 9.0), at(11, param::GAIN, -9.0), at(14, param::GAIN, 6.0)],
        split: Some((LEFT, RIGHT)),
        changes: &[],
    },
    Scenario {
        name: "mid-side",
        sample_rate: 16_000.0,
        seconds: 0.2,
        keep: 4,
        input: noise_bed,
        settings: &[at(3, param::GAIN, 6.0), at(12, param::GAIN, 12.0), (param::OUTPUT, -6.0)],
        split: Some((MID, SIDE)),
        changes: &[],
    },
    // Changes while playing: a frequency sweep, a type change, a band off, the bands moved to the
    // mid.
    Scenario {
        name: "changes",
        sample_rate: 16_000.0,
        seconds: 0.5,
        keep: 4,
        input: noise_bed,
        settings: &[at(3, param::GAIN, 10.0), at(3, param::Q, 4.0)],
        split: None,
        changes: &[
            (0.1, param::band(2, param::FREQUENCY), 4_000.0),
            (0.2, param::band(2, param::SLOPE), STEEP_SLOPE as f64),
            (0.2, param::band(2, param::TYPE), HIGH_CUT as f64),
            (0.3, param::band(1, param::ON), 0.0),
            (0.4, param::band(0, param::PLACE), MID),
            (0.4, param::band(1, param::PLACE), MID),
            (0.4, param::band(2, param::PLACE), MID),
            (0.4, param::band(3, param::PLACE), MID),
        ],
    },
    // The bands the EQ did not always have: a tilt shelf and a flat tilt, a bell on the left and
    // one on the side in slots past the eighth, and a slot not in use whose boost is not heard.
    Scenario {
        name: "tilts-and-placements",
        sample_rate: 44_100.0,
        seconds: 0.2,
        keep: 9,
        input: noise_bed,
        settings: &[
            QUIET[0],
            QUIET[1],
            QUIET[2],
            QUIET[3],
            at(5, param::ON, 1.0),
            at(5, param::TYPE, 6.0),
            at(5, param::FREQUENCY, 800.0),
            at(5, param::GAIN, 9.0),
            at(6, param::ON, 1.0),
            at(6, param::TYPE, 7.0),
            at(6, param::FREQUENCY, 2_000.0),
            at(6, param::GAIN, -12.0),
            at(17, param::IN_USE, 1.0),
            at(17, param::FREQUENCY, 300.0),
            at(17, param::GAIN, 10.0),
            at(17, param::PLACE, LEFT),
            at(20, param::IN_USE, 1.0),
            at(20, param::FREQUENCY, 5_000.0),
            at(20, param::Q, 3.0),
            at(20, param::GAIN, 14.0),
            at(20, param::PLACE, SIDE),
            at(24, param::GAIN, 20.0),
        ],
        split: None,
        changes: &[],
    },
    // A Dynamic bell turning a 1 kHz tone burst down: 100 ms on, 100 ms off, over a quiet bed.
    Scenario {
        name: "dynamic-bell-burst",
        sample_rate: 48_000.0,
        seconds: 0.6,
        keep: 9,
        input: tone_burst,
        settings: &DYNAMIC_BELL,
        split: None,
        changes: &[],
    },
    // A Spectral band cutting a resonance at 2.2 kHz out of a quiet bed, each way, and Soft.
    Scenario {
        name: "spectral-resonance-linear-phase",
        sample_rate: 48_000.0,
        seconds: 0.5,
        keep: 6,
        input: resonant_bed,
        settings: &SPECTRAL_LINEAR,
        split: None,
        changes: &[],
    },
    Scenario {
        name: "spectral-resonance-look-ahead",
        sample_rate: 48_000.0,
        seconds: 0.5,
        keep: 6,
        input: resonant_bed,
        settings: &SPECTRAL_LOOK_AHEAD,
        split: None,
        changes: &[],
    },
    Scenario {
        name: "spectral-resonance-low-latency",
        sample_rate: 48_000.0,
        seconds: 0.5,
        keep: 6,
        input: resonant_bed,
        settings: &SPECTRAL_LOW_LATENCY,
        split: None,
        changes: &[],
    },
    Scenario {
        name: "spectral-resonance-soft",
        sample_rate: 48_000.0,
        seconds: 0.5,
        keep: 6,
        input: resonant_bed,
        settings: &SPECTRAL_SOFT,
        split: None,
        changes: &[],
    },
];

/// A 1 kHz tone at 0.4 for 100 ms, then 100 ms of rest, again, over noise at 0.02.
fn tone_burst(sample_rate: f64, frame: usize) -> [f32; 2] {
    let on = ((frame as f64 / sample_rate * 5.0) as usize).is_multiple_of(2);
    let tone = if on { 0.4 * (std::f64::consts::TAU * 1_000.0 * frame as f64 / sample_rate).sin() } else { 0.0 };
    [tone as f32 + 0.02 * noise(frame, 1), tone as f32 + 0.02 * noise(frame, 2)]
}

/// Noise at 0.05 with a resonance at 2.2 kHz, at 0.2.
fn resonant_bed(sample_rate: f64, frame: usize) -> [f32; 2] {
    let tone = (0.2 * (std::f64::consts::TAU * 2_200.0 * frame as f64 / sample_rate).sin()) as f32;
    [tone + 0.05 * noise(frame, 1), tone + 0.05 * noise(frame, 2)]
}

/// Repeatable white noise from -1.0 to 1.0 (xorshift on the frame and side), the same on every
/// platform.
fn noise(frame: usize, side: u64) -> f32 {
    let mut x = (frame as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ side.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 29;
    ((x >> 40) as f32 / (1u64 << 23) as f32) - 1.0
}

/// Noise at a quarter of full scale, different on each side.
fn noise_bed(_sample_rate: f64, frame: usize) -> [f32; 2] {
    [0.25 * noise(frame, 1), 0.25 * noise(frame, 2)]
}

/// The scenario rendered, interleaved, every `keep`-th frame.
fn render(s: &Scenario) -> Vec<f32> {
    render_with(s, s.settings)
}

/// [`render`] with `settings` in place of the scenario's own.
fn render_with(s: &Scenario, settings: &[(usize, f64)]) -> Vec<f32> {
    let mut d = Eq::new();
    if let Some((first, second)) = s.split {
        for band in 0..8 {
            d.set_param(param::band(band, param::PLACE), first);
            d.set_param(param::band(band + 8, param::PLACE), second);
            d.set_param(param::band(band + 8, param::IN_USE), 1.0);
        }
    }
    for &(index, value) in settings {
        d.set_param(index, value);
    }
    d.prepare(s.sample_rate).unwrap();
    let frames = (s.seconds * s.sample_rate) as usize;
    let mut buffer: Vec<f32> = (0..frames).flat_map(|n| (s.input)(s.sample_rate, n)).collect();
    let changes: Vec<(usize, usize, f64)> =
        s.changes.iter().map(|&(at, index, value)| ((at * s.sample_rate) as usize, index, value)).collect();
    let mut start = 0;
    while start < frames {
        for &(_, index, value) in changes.iter().filter(|c| c.0 == start) {
            d.set_param(index, value);
        }
        let next_change = changes.iter().map(|c| c.0).filter(|&at| at > start).min().unwrap_or(frames);
        let end = (start + BLOCK).min(next_change).min(frames);
        d.process(&ProcessContext::default(), &mut buffer[start * 2..end * 2]);
        start = end;
    }
    buffer.as_chunks::<2>().0.iter().step_by(s.keep).flatten().copied().collect()
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

#[test]
fn renders_like_the_golden_files() {
    let bless = std::env::var_os("SUHINA_BLESS").is_some();
    let mut failures = Vec::new();
    for s in SCENARIOS {
        let ours = render(s);
        assert!(ours.iter().all(|v| v.is_finite()), "{}: not finite", s.name);
        assert!(ours.iter().any(|v| v.abs() > 0.01), "{} is silent", s.name);
        let path = golden_dir().join(format!("{}.f32", s.name));
        if bless {
            std::fs::write(&path, ours.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            continue;
        }
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}; run with SUHINA_BLESS=1", path.display()));
        let theirs: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        if theirs.len() != ours.len() {
            failures.push(format!("{}: {} samples, the golden file has {}", s.name, ours.len(), theirs.len()));
            continue;
        }
        let (at, worst) = ours
            .iter()
            .zip(&theirs)
            .map(|(a, b)| (a - b).abs())
            .enumerate()
            .fold((0, 0.0f32), |m, d| if d.1 > m.1 { d } else { m });
        if worst > TOLERANCE {
            let frame = at / 2 * s.keep;
            failures.push(format!(
                "{}: differs by {worst} at frame {frame} ({} side)",
                s.name,
                ["left", "right"][at % 2]
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The amplitude of `hz` on the left of a render kept every `keep`-th frame at `rate`, over its kept
/// frames `from` to `to`.
fn kept_level(render: &[f32], hz: f64, rate: f64, keep: usize, from: usize, to: usize) -> f64 {
    let frames = render.as_chunks::<2>().0;
    let span = frames.get(from..to.min(frames.len())).unwrap_or_default();
    let (mut re, mut im) = (0.0, 0.0);
    for (i, frame) in span.iter().enumerate() {
        let w = std::f64::consts::TAU * hz * ((from + i) * keep) as f64 / rate;
        re += f64::from(frame[0]) * w.cos();
        im += f64::from(frame[0]) * w.sin();
    }
    2.0 * re.hypot(im) / span.len().max(1) as f64
}

/// The dynamics' scenarios do what their names say before their files are trusted: the Dynamic
/// bell turns the tone burst down by most of its range, and each Spectral scenario cuts the
/// resonance by 6 dB or more (#1746).
#[test]
fn the_dynamics_scenarios_do_what_they_show() {
    let scenario = |name: &str| SCENARIOS.iter().find(|s| s.name == name).unwrap();
    let kept = |s: &Scenario, seconds: f64| (seconds * s.sample_rate) as usize / s.keep;
    let burst = scenario("dynamic-bell-burst");
    let out = render(burst);
    let level = kept_level(&out, 1_000.0, burst.sample_rate, burst.keep, kept(burst, 0.45), kept(burst, 0.5));
    assert!(level < 0.4 * 0.5, "the burst's end is turned down: {level} of 0.4");
    for name in [
        "spectral-resonance-linear-phase",
        "spectral-resonance-look-ahead",
        "spectral-resonance-low-latency",
        "spectral-resonance-soft",
    ] {
        let s = scenario(name);
        let out = render(s);
        let level = kept_level(&out, 2_200.0, s.sample_rate, s.keep, kept(s, 0.3), kept(s, 0.5));
        assert!(level < 0.2 * 0.5, "{name}: the resonance is cut: {level} of 0.2");
    }
}

#[test]
fn every_scenario_has_its_own_file() {
    let mut names: Vec<_> = SCENARIOS.iter().map(|s| s.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), SCENARIOS.len());
    let mut files: Vec<String> = std::fs::read_dir(golden_dir())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".f32").map(str::to_owned))
        .filter(|name| !name.starts_with(PRESET_PREFIX))
        .collect();
    files.sort_unstable();
    assert_eq!(files, names, "a golden file without its scenario, or the other way round");
}

/// The golden files of the stock presets are named this, then the preset's name.
const PRESET_PREFIX: &str = "preset-";
/// The presets that keep a golden file; a new one needs none.
const FIRST_PRESETS: [&str; 8] = [
    "Bass Room",
    "De-Esser",
    "Gentle Master Tilt",
    "Kick Punch",
    "Mid-Side Widening",
    "Resonance Tamer",
    "Telephone",
    "Vocal Clean-Up",
];

/// The stock presets of `presets/eq`, by name, each with its values by index, as their files hold
/// them (Audition, which a preset holds at 0, is never set).
fn stock_presets() -> Vec<(String, Vec<(usize, f64)>)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets/eq");
    let mut presets: Vec<(String, Vec<(usize, f64)>)> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|entry| {
            let file: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap();
            let values = file["params"]
                .as_object()
                .unwrap()
                .iter()
                .filter_map(|(id, value)| Some((INFO.param_index(id)?, value.as_f64()?)))
                .filter(|(index, _)| *index != param::AUDITION)
                .collect();
            (file["name"].as_str().unwrap().to_string(), values)
        })
        .collect();
    presets.sort_by(|a, b| a.0.cmp(&b.0));
    presets
}

/// Each stock preset with a golden file renders like it: the noise bed through it, 0.2 s at 48 kHz.
/// A new preset needs none: that every stock preset is heard and stays under full scale is checked
/// in the device registry (ADR 0014 › 5). A golden file without its preset fails, and so does one
/// of the first presets without its golden file.
#[test]
fn the_stock_presets_render_like_their_golden_files() {
    let bless = std::env::var_os("SUHINA_BLESS").is_some();
    let presets = stock_presets();
    let mut files: Vec<String> = std::fs::read_dir(golden_dir())
        .unwrap()
        .filter_map(|e| {
            e.ok()?.file_name().to_str()?.strip_prefix(PRESET_PREFIX)?.strip_suffix(".f32").map(str::to_owned)
        })
        .collect();
    files.sort_unstable();
    for first in FIRST_PRESETS {
        assert!(files.iter().any(|name| name == first), "{PRESET_PREFIX}{first}.f32 is gone");
    }
    for name in &files {
        let Some((_, values)) = presets.iter().find(|(preset, _)| preset == name) else {
            panic!("{PRESET_PREFIX}{name}.f32 is the golden file of a preset there is not");
        };
        let scenario = Scenario {
            name: "preset",
            sample_rate: 48_000.0,
            seconds: 0.2,
            keep: 12,
            input: noise_bed,
            settings: &[],
            split: None,
            changes: &[],
        };
        let ours = render_with(&scenario, values);
        assert!(ours.iter().all(|v| v.is_finite()) && ours.iter().any(|v| v.abs() > 0.01), "{name}");
        let path = golden_dir().join(format!("{PRESET_PREFIX}{name}.f32"));
        if bless {
            std::fs::write(&path, ours.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
            continue;
        }
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let theirs: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        assert_eq!(theirs.len(), ours.len(), "{name}");
        let worst = ours.iter().zip(&theirs).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst <= TOLERANCE, "{name}: differs by {worst}");
    }
}
