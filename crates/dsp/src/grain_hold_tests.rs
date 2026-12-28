// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Self-authored material: `harmonics` partials of a 220 Hz tone falling 6 dB per harmonic,
/// `seconds` long at 300 frames per second, a vibrato of `vibrato` cents at 5.5 Hz, the right
/// channel `right_db` from the left with harmonic 1 a quarter turn behind, and a quiet residual.
pub(crate) fn material(harmonics: usize, channels: usize, seconds: f64, vibrato: f64, right_db: f64) -> Measured {
    let frame_rate = 300.0;
    let rate = 48_000.0;
    let frames = (seconds * frame_rate) as usize;
    let cents: Vec<f64> = (0..frames).map(|n| vibrato * (TAU * 5.5 * n as f64 / frame_rate).sin()).collect();
    let level = |c: usize, h: usize| -20.0 - 6.0 * h as f64 + if c == 1 { right_db } else { 0.0 };
    let levels_db = (0..channels).map(|c| (0..harmonics).map(|h| vec![level(c, h); frames]).collect()).collect();
    let phases = if channels == 2 {
        (0..2)
            .map(|c| (0..harmonics).map(|h| vec![if c == 1 && h == 0 { -PI / 2.0 } else { 0.0 }; frames]).collect())
            .collect()
    } else {
        Vec::new()
    };
    let samples = (seconds * rate) as usize;
    let residual = (0..channels)
        .map(|c| (0..samples).map(|i| 1e-4 * ((i * 7919 + c * 31) % 97) as f64 / 97.0 - 0.5e-4).collect())
        .collect();
    Measured {
        recording_rate: rate,
        f0: 220.0,
        frame_rate,
        material_start: 1.0,
        join: 1.0 + seconds * 0.4,
        join_phase: 0.5,
        cents: cents.clone(),
        feature: cents,
        eligible: vec![true; frames],
        start_phase: (0..harmonics).map(|h| 0.1 * h as f64).collect(),
        levels_db,
        phases,
        residual,
    }
}

#[test]
fn grains_round_trip_through_their_encoding() {
    for channels in [1, 2] {
        let hold = GrainHold::quantize(&material(12, channels, 2.0, 25.0, -6.0)).unwrap();
        let bytes = hold.encode();
        assert_eq!(GrainHold::decode(&bytes).unwrap(), hold);
        assert_eq!(GrainHold::decode(&bytes).unwrap().encode(), bytes);
    }
}

#[test]
fn quantizing_keeps_levels_phases_and_the_residual_close() {
    let measured = material(4, 2, 1.0, 10.0, -6.0);
    let hold = GrainHold::quantize(&measured).unwrap();
    let frames = hold.frames;
    let level = |c: usize, h: usize| f64::from(hold.levels[(c * 4 + h) * frames]) * LEVEL_STEP_DB;
    assert!((level(0, 0) + 20.0).abs() < 0.01 && (level(1, 1) + 32.0).abs() < 0.01);
    let phase = f64::from(hold.phases[4 * frames]) / 32767.0 * PI;
    assert!((phase + PI / 2.0).abs() < 1e-3);
    let original = measured.residual[0][123];
    let stored = f64::from(hold.residual[123]) * f64::from(hold.residual_scale[0]);
    assert!((original - stored).abs() < 1e-8);
}

#[test]
fn hostile_or_out_of_bounds_bytes_are_refused() {
    let hold = GrainHold::quantize(&material(6, 2, 1.0, 25.0, 0.0)).unwrap();
    let bytes = hold.encode();
    assert!(GrainHold::decode(&bytes[..bytes.len() - 1]).is_err());
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(GrainHold::decode(&longer).is_err());
    let mut magic = bytes.clone();
    magic[0] = b'X';
    assert!(GrainHold::decode(&magic).is_err());
    let mut channels = bytes.clone();
    channels[12] = 3;
    assert!(GrainHold::decode(&channels).is_err());
    let mut frames = bytes.clone();
    frames[HEADER + 4 * SCALARS..HEADER + 4 * SCALARS + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(GrainHold::decode(&frames).is_err());
    // A NaN in the cents.
    let mut cents = bytes.clone();
    let at = HEADER + 4 * SCALARS + 8;
    cents[at..at + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(GrainHold::decode(&cents).is_err());
    // An eligible flag that is not 0 or 1.
    let mut flag = bytes.clone();
    flag[at + 8 * hold.frames] = 2;
    assert!(GrainHold::decode(&flag).is_err());
    // A join outside the material.
    let mut late = hold.clone();
    late.join = late.material_start + 10.0;
    assert!(GrainHold::decode(&late.encode()).is_err());
    // Material too short.
    assert!(GrainHold::quantize(&material(6, 1, 0.2, 0.0, 0.0)).is_err());
    assert!(GrainHold::decode(&[]).is_err());
}

#[test]
fn mismatched_measurements_are_refused() {
    let mut m = material(6, 2, 1.0, 0.0, 0.0);
    m.phases.clear();
    assert!(GrainHold::quantize(&m).is_err());
    let mut m = material(6, 1, 1.0, 0.0, 0.0);
    m.start_phase.pop();
    assert!(GrainHold::quantize(&m).is_err());
    let mut m = material(6, 1, 1.0, 0.0, 0.0);
    m.residual[0].truncate(1000);
    assert!(GrainHold::quantize(&m).is_err());
}
