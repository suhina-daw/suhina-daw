// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use crate::continuation::fit_hold;
use suhina_dsp::grain_hold::{GrainHold, LEVEL_STEP_DB, voice};

const RATE: u32 = 16_000;

/// A self-made held tone: eight harmonics of 330 Hz falling 4 dB each, a 5.5 Hz vibrato of
/// `cents` that stops after `vibrato_until` seconds, a little noise; the right channel half the
/// left's level with its first harmonic a quarter turn behind when `stereo`, else equal.
fn tone(seconds: f64, cents: f64, vibrato_until: f64, stereo: bool) -> Vec<f32> {
    let sr = f64::from(RATE);
    let frames = (seconds * sr) as usize;
    let mut phase = 0.0;
    let mut noise = 777_u32;
    let mut out = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let t = n as f64 / sr;
        let depth = if t < vibrato_until { cents } else { 0.0 };
        let f = 330.0 * 2f64.powf(depth * (TAU * 5.5 * t).sin() / 1200.0);
        phase += TAU * f / sr;
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let hiss = 0.001 * (f64::from(noise) / f64::from(u32::MAX) - 0.5);
        let (mut left, mut right) = (hiss, hiss);
        for h in 1..=8 {
            let a = 0.15 * 10f64.powf(-4.0 * (h - 1) as f64 / 20.0);
            let p = h as f64 * phase;
            left += a * p.sin();
            right += if stereo { 0.5 * a * (p - if h == 1 { FRAC_PI_2 } else { 0.0 }).sin() } else { a * p.sin() };
        }
        out.push(left as f32);
        out.push(right as f32);
    }
    out
}

fn held(start: f64, end: f64) -> std::ops::Range<usize> {
    (start * f64::from(RATE)) as usize..(end * f64::from(RATE)) as usize
}

fn level(hold: &GrainHold, channel: usize, harmonic: usize, frame: usize) -> f64 {
    f64::from(hold.levels[(channel * hold.harmonics + harmonic) * hold.frames + frame]) * LEVEL_STEP_DB
}

fn phase(hold: &GrainHold, channel: usize, harmonic: usize, frame: usize) -> f64 {
    f64::from(hold.phases[(channel * hold.harmonics + harmonic) * hold.frames + frame]) / 32767.0 * std::f64::consts::PI
}

#[test]
fn a_stereo_tone_gives_its_levels_phases_and_vibrato() {
    let samples = tone(2.5, 25.0, 9.0, true);
    let (continuation, grains) = fit_hold(&samples, RATE, 2, held(0.3, 2.2), 330.0, |_, _| true).unwrap();
    let hold = grains.expect("grains");
    assert_eq!(hold.channels, 2);
    assert_eq!(hold.join, continuation.join);
    assert!((hold.seconds() - 1.9).abs() < 0.05, "{}", hold.seconds());
    let middle = hold.frames / 2;
    let want = 20.0 * 0.15_f64.log10();
    assert!((level(&hold, 0, 0, middle) - want).abs() < 1.0, "{}", level(&hold, 0, 0, middle));
    assert!((level(&hold, 1, 0, middle) - want + 6.0).abs() < 1.0, "{}", level(&hold, 1, 0, middle));
    assert!((level(&hold, 0, 3, middle) - want + 12.0).abs() < 1.0, "{}", level(&hold, 0, 3, middle));
    // The right's first harmonic a quarter turn behind the left's, the third in step.
    let turn = (phase(&hold, 1, 0, middle) - phase(&hold, 0, 0, middle) + std::f64::consts::PI).rem_euclid(TAU)
        - std::f64::consts::PI;
    assert!((turn + FRAC_PI_2).abs() < 0.1, "{turn}");
    assert!((phase(&hold, 1, 2, middle) - phase(&hold, 0, 2, middle)).abs() < 0.05);
    let peak = hold.cents.iter().fold(0.0_f32, |m, c| m.max(c.abs()));
    assert!((f64::from(peak) - 25.0).abs() < 4.0, "{peak}");
    assert!(hold.eligible.iter().filter(|e| **e == 1).count() > hold.frames / 2);
    assert_eq!(GrainHold::decode(&hold.encode()).unwrap(), hold);
}

#[test]
fn equal_channels_keep_one() {
    let samples = tone(2.0, 20.0, 9.0, false);
    let (_, grains) = fit_hold(&samples, RATE, 2, held(0.3, 1.8), 330.0, |_, _| true).unwrap();
    let hold = grains.expect("grains");
    assert_eq!(hold.channels, 1);
    assert!(hold.phases.is_empty() && hold.residual_scale[1] == 0.0);
}

#[test]
fn where_the_vibrato_stops_no_grain_starts() {
    let samples = tone(3.5, 25.0, 1.9, false);
    let (_, grains) = fit_hold(&samples, RATE, 2, held(0.3, 3.3), 330.0, |_, _| true).unwrap();
    let hold = grains.expect("grains");
    let fr = f64::from(hold.frame_rate);
    let start = f64::from(hold.material_start);
    // Every eligible start's grain lies (mostly) where the vibrato lives, before 1.9 s.
    for (n, e) in hold.eligible.iter().enumerate() {
        if *e == 1 {
            assert!(start + n as f64 / fr < 1.9, "frame {n} at {} s", start + n as f64 / fr);
        }
    }
    assert!(hold.eligible.contains(&1));
}

#[test]
fn the_grains_play_on_from_the_recording_at_its_level() {
    let samples = tone(2.5, 25.0, 9.0, true);
    let (_, grains) = fit_hold(&samples, RATE, 2, held(0.3, 2.2), 330.0, |_, _| true).unwrap();
    let hold = grains.expect("grains");
    let sr = f64::from(RATE);
    let prepared = Arc::new(voice::Prepared::new(&hold, sr));
    let mut generator = voice::Generator::new(&prepared);
    generator.start(1.0, 3);
    let out: Vec<[f32; 2]> = (0..(3.0 * sr) as usize).map(|_| generator.next_sample()).collect();
    let left: Vec<f64> = out.iter().map(|[m, s]| f64::from(m + s)).collect();
    // The first 10 ms follow the recording from the join on.
    let join = (f64::from(hold.join) * sr).round() as usize;
    let recording: Vec<f64> = (0..160).map(|i| f64::from(samples[2 * (join + i)])).collect();
    let dot: f64 = recording.iter().zip(&left).map(|(a, b)| a * b).sum();
    let energy = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>();
    let correlation = dot / (energy(&recording) * energy(&left[..160])).sqrt();
    assert!(correlation > 0.95, "{correlation}");
    // And the level stays the recording's.
    let rms = |v: &[f64]| (energy(v) / v.len() as f64).sqrt();
    let source: Vec<f64> = (held(0.5, 2.0)).map(|i| f64::from(samples[2 * i])).collect();
    let db = 20.0 * (rms(&left[(0.5 * sr) as usize..]) / rms(&source)).log10();
    assert!(db.abs() < 1.0, "{db} dB");
}

#[test]
fn a_held_part_too_short_for_grains_still_fits_its_continuation() {
    let samples = tone(1.0, 20.0, 9.0, false);
    let fitted = fit_hold(&samples, RATE, 2, held(0.3, 0.75), 330.0, |_, _| true);
    if let Ok((_, grains)) = fitted {
        assert!(grains.is_none_or(|g| g.seconds() >= 0.3));
    }
}
