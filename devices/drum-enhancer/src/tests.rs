// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 48_000.0;

fn device(settings: &[(usize, f64)]) -> DrumEnhancer {
    let mut d = DrumEnhancer::new();
    for &(index, value) in settings {
        d.set_param(index, value);
    }
    d.reset();
    d
}

/// `frames` frames of a sine at `hz` peaking at `peak_db`, the same on both sides.
fn sine(hz: f64, peak_db: f64, frames: usize) -> Vec<f32> {
    let amplitude = 10f64.powf(peak_db / 20.0);
    (0..frames)
        .flat_map(|n| {
            let v = (amplitude * (std::f64::consts::TAU * hz * n as f64 / SR).sin()) as f32;
            [v, v]
        })
        .collect()
}

/// Left-side RMS level in dB of frames `start..end`, as a sine peak level.
fn window_level_db(signal: &[f32], start: usize, end: usize) -> f64 {
    let frames = signal.as_chunks::<2>().0;
    let end = end.min(frames.len());
    let slice = &frames[start.min(end)..end];
    let power = slice.iter().map(|frame| f64::from(frame[0]).powi(2)).sum::<f64>() / slice.len().max(1) as f64;
    10.0 * power.max(1e-30).log10() + 3.010_299_956_639_811_6
}

fn level_db(signal: &[f32], skip: usize) -> f64 {
    window_level_db(signal, skip, signal.len() / 2)
}

/// Amplitude of `hz` on the left side after skipping `skip` frames, by one DFT bin.
fn tone_level(signal: &[f32], hz: f64, skip: usize) -> f64 {
    let frames = signal.as_chunks::<2>().0.get(skip..).unwrap_or_default();
    let (mut re, mut im) = (0.0, 0.0);
    for (n, frame) in frames.iter().enumerate() {
        let w = std::f64::consts::TAU * hz * n as f64 / SR;
        re += f64::from(frame[0]) * w.cos();
        im += f64::from(frame[0]) * w.sin();
    }
    2.0 * re.hypot(im) / frames.len().max(1) as f64
}

fn gain_db(settings: &[(usize, f64)], hz: f64, peak_db: f64) -> f64 {
    let mut d = device(settings);
    let input = sine(hz, peak_db, 48_000);
    let mut output = input.clone();
    d.process(&ProcessContext::default(), &mut output);
    level_db(&output, 24_000) - peak_db
}

fn harmonic_ratio(settings: &[(usize, f64)], hz: f64, peak_db: f64, harmonic: usize) -> f64 {
    let mut d = device(settings);
    let input = sine(hz, peak_db, 48_000);
    let mut output = input.clone();
    d.process(&ProcessContext::default(), &mut output);
    tone_level(&output, hz * harmonic as f64, 24_000) / tone_level(&output, hz, 24_000).max(1e-12)
}

suhina_device_api::conformance_test!(DrumEnhancer::with_rate);

#[test]
fn defaults_are_a_soft_drive_at_twenty_percent() {
    let gain = gain_db(&[], 1_000.0, -40.0);
    assert!((gain - 3.29).abs() < 0.3, "{gain}");
    // A softer Drive is closer to the device's minimum small-signal gain.
    let low = gain_db(&[(param::DRIVE, 0.0)], 1_000.0, -40.0);
    assert!((low - 1.99).abs() < 0.2, "{low}");
}

#[test]
fn drive_types_add_gain_and_harmonics() {
    let clean = gain_db(&[(param::DRIVE, 0.0)], 1_000.0, -40.0);
    let soft = gain_db(&[(param::DRIVE, 0.5)], 1_000.0, -40.0);
    let medium = gain_db(&[(param::DRIVE_TYPE, 1.0), (param::DRIVE, 1.0)], 1_000.0, -40.0);
    let hard = gain_db(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0)], 1_000.0, -40.0);
    assert!((soft - (clean + 6.9)).abs() < 0.5, "{clean} {soft}");
    assert!(medium > soft + 4.0, "{soft} {medium}");
    assert!(hard > soft + 2.0, "{soft} {hard}");
    // Hard distorts far more than Soft at the same Drive, and even harmonics are absent.
    let soft_thd = harmonic_ratio(&[(param::DRIVE, 1.0)], 1_000.0, -6.0, 3);
    let hard_thd = harmonic_ratio(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0)], 1_000.0, -6.0, 3);
    assert!(hard_thd > soft_thd * 1.2, "{soft_thd} {hard_thd}");
    let even = harmonic_ratio(&[(param::DRIVE, 1.0)], 1_000.0, -6.0, 2);
    assert!(even < 1e-4, "{even}");
}

#[test]
fn hard_drive_boosts_the_bass() {
    let soft_low = gain_db(&[(param::DRIVE, 1.0)], 100.0, -40.0);
    let hard_low = gain_db(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0)], 100.0, -40.0);
    let hard_high = gain_db(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0)], 2_000.0, -40.0);
    let soft_high = gain_db(&[(param::DRIVE, 1.0)], 2_000.0, -40.0);
    let low_lift = hard_low - soft_low;
    let high_lift = hard_high - soft_high;
    assert!(low_lift > high_lift + 5.0, "{low_lift} {high_lift}");
}

#[test]
fn changing_drive_type_crossfades_the_hard_bass_lift() {
    let mut d = device(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0), (param::DAMP, 20_000.0)]);
    let mut hard = sine(80.0, -40.0, 48_000);
    d.process(&ProcessContext::default(), &mut hard);
    // Switch Hard -> Soft and continue the same 80 Hz tone, with one cycle (12.5 ms) inside
    // the fade. The Hard path's boost must still be audible at the start of the crossfade.
    d.set_param(param::DRIVE_TYPE, 0.0);
    let mut softened = sine(80.0, -40.0, 48_000);
    d.process(&ProcessContext::default(), &mut softened);
    let mut reference = sine(80.0, -40.0, 48_000);
    device(&[(param::DRIVE, 1.0), (param::DAMP, 20_000.0)]).process(&ProcessContext::default(), &mut reference);
    let early = window_level_db(&softened, 0, 600);
    let steady = window_level_db(&softened, 24_000, 48_000);
    let soft_steady = window_level_db(&reference, 24_000, 48_000);
    assert!((steady - soft_steady).abs() < 0.05, "{steady} against {soft_steady}");
    assert!(early > soft_steady + 9.0, "early {early}, soft {soft_steady}");
}

#[test]
fn drive_type_changes_during_a_fade_follow_in_turn_without_a_jump() {
    let mut d = device(&[(param::DRIVE, 1.0), (param::DAMP, 20_000.0)]);
    let mut signal = sine(80.0, -40.0, 48_000);
    d.set_param(param::DRIVE_TYPE, 1.0);
    // 150 frames: 80 Hz reaches its peak and the Soft -> Medium fade is still early.
    d.process(&ProcessContext::default(), &mut signal[..300]);
    let before = signal[298];
    d.set_param(param::DRIVE_TYPE, 2.0);
    d.process(&ProcessContext::default(), &mut signal[300..]);
    let after = signal[300];
    assert!((after - before).abs() < before.abs() * 0.1 + 1e-4, "type change jumped from {before} to {after}");
    // The queued Hard type takes over after the Medium fade finishes and matches a steady Hard.
    let mut reference = sine(80.0, -40.0, 48_000);
    device(&[(param::DRIVE_TYPE, 2.0), (param::DRIVE, 1.0), (param::DAMP, 20_000.0)])
        .process(&ProcessContext::default(), &mut reference);
    let tail = window_level_db(&signal, 24_000, 48_000);
    let reference_tail = window_level_db(&reference, 24_000, 48_000);
    assert!((tail - reference_tail).abs() < 0.05, "{tail} against {reference_tail}");
}

#[test]
fn compressor_adds_makeup_and_compresses_loud_levels() {
    let quiet = gain_db(&[(param::DRIVE, 0.0), (param::COMP, 1.0)], 1_000.0, -45.0);
    let loud = gain_db(&[(param::DRIVE, 0.0), (param::COMP, 1.0)], 1_000.0, 0.0);
    assert!((quiet - 13.08).abs() < 0.4, "{quiet}");
    assert!(loud < quiet - 10.0, "{quiet} {loud}");
    // Trim lowers the level before the compressor.
    let trimmed = gain_db(&[(param::DRIVE, 0.0), (param::COMP, 1.0), (param::TRIM, -6.0)], 1_000.0, -12.0);
    let shifted = gain_db(&[(param::DRIVE, 0.0), (param::COMP, 1.0)], 1_000.0, -18.0);
    assert!((trimmed - shifted + 6.0).abs() < 0.4, "{trimmed} {shifted}");
}

#[test]
fn compressor_detects_each_side_on_its_own() {
    let mut d = device(&[(param::DRIVE, 0.0), (param::COMP, 1.0)]);
    let left_gain = 10f64.powf(-6.0 / 20.0);
    let right_gain = 10f64.powf(-18.0 / 20.0);
    let frames = 48_000;
    let mut signal: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let t = n as f64 / SR;
            let w = std::f64::consts::TAU * 1_000.0 * t;
            [(left_gain * w.sin()) as f32, (right_gain * w.sin()) as f32]
        })
        .collect();
    d.process(&ProcessContext::default(), &mut signal);
    let frames = signal.as_chunks::<2>().0;
    let tail = &frames[24_000..];
    let rms = |side: usize| {
        let power = tail.iter().map(|f| f64::from(f[side]).powi(2)).sum::<f64>() / tail.len() as f64;
        10.0 * power.max(1e-30).log10() + 3.010_299_956_639_811_6
    };
    let left_gain_db = rms(0) - (-6.0);
    let right_gain_db = rms(1) - (-18.0);
    assert!(left_gain_db < right_gain_db - 3.0, "{left_gain_db} {right_gain_db}");
    assert!(right_gain_db > 8.0, "{right_gain_db}");
}

#[test]
fn crunch_lifts_the_mid_band_and_adds_odd_harmonics() {
    let drive0 = [(param::DRIVE, 0.0)];
    let crunch = [(param::DRIVE, 0.0), (param::CRUNCH, 0.5)];
    let low = gain_db(&crunch, 30.0, -40.0) - gain_db(&drive0, 30.0, -40.0);
    let mid = gain_db(&crunch, 1_000.0, -40.0) - gain_db(&drive0, 1_000.0, -40.0);
    let high = gain_db(&crunch, 16_000.0, -40.0) - gain_db(&drive0, 16_000.0, -40.0);
    assert!(mid > 5.0, "{mid}");
    assert!(low < 1.0, "{low}");
    assert!(high < mid - 2.0, "{mid} {high}");
    // The band edges stay close to the direct signal: no frequency is scooped out by a phase
    // reversal at 100 Hz or 8.8 kHz.
    for hz in [63.0, 80.0, 94.0, 107.0, 120.0, 8_000.0, 8_400.0, 9_240.0] {
        let change = gain_db(&crunch, hz, -40.0) - gain_db(&drive0, hz, -40.0);
        assert!(change > -3.0, "Crunch cuts {hz} Hz by {change} dB");
    }
    // Odd harmonics only.
    let third = harmonic_ratio(&crunch, 1_000.0, -6.0, 3);
    let second = harmonic_ratio(&crunch, 1_000.0, -6.0, 2);
    assert!(third > 0.005, "{third}");
    assert!(second < 1e-4, "{second}");
}

#[test]
fn damp_is_a_first_order_low_pass() {
    let open = gain_db(&[(param::DAMP, 20_000.0)], 500.0, -20.0);
    let damped = gain_db(&[(param::DAMP, 500.0)], 500.0, -20.0);
    assert!((open - damped - 3.0).abs() < 0.15, "{open} {damped}");
    // Two octaves above its corner the first-order slope is 12.3 dB down.
    let open_2k = gain_db(&[(param::DAMP, 20_000.0)], 2_000.0, -20.0);
    let damped_2k = gain_db(&[(param::DAMP, 500.0)], 2_000.0, -20.0);
    assert!(((damped_2k - open_2k) + 12.3).abs() < 0.4, "{open_2k} {damped_2k}");
}

#[test]
fn transients_lift_or_cut_the_tail_of_a_burst() {
    let frames = 48_000;
    // Quiet, loud, quiet again: 0..1/3 s, 1/3..2/3 s, then 1/3 s quiet.
    let three_phase = |settings: &[(usize, f64)]| {
        let mut d = device(settings);
        let mut signal: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let t = n as f64 / SR;
                let gain = if n < 16_000 {
                    10f64.powf(-30.0 / 20.0)
                } else if n < 32_000 {
                    10f64.powf(-6.0 / 20.0)
                } else {
                    10f64.powf(-30.0 / 20.0)
                };
                let v = (gain * (std::f64::consts::TAU * 1_000.0 * t).sin()) as f32;
                [v, v]
            })
            .collect();
        d.process(&ProcessContext::default(), &mut signal);
        signal
    };
    let quiet = three_phase(&[(param::DRIVE, 0.0)]);
    let positive = three_phase(&[(param::DRIVE, 0.0), (param::TRANSIENTS, 1.0)]);
    let negative = three_phase(&[(param::DRIVE, 0.0), (param::TRANSIENTS, -1.0)]);
    // The settled loud part is unchanged for all settings.
    let settled = |s: &[f32]| window_level_db(s, 30_000, 32_000);
    assert!((settled(&positive) - settled(&quiet)).abs() < 0.6);
    assert!((settled(&negative) - settled(&quiet)).abs() < 0.6);
    // Both settings lift the first milliseconds after the step up.
    let onset = |s: &[f32]| window_level_db(s, 16_000, 16_960) - settled(s);
    assert!(onset(&positive) > 1.0, "{}", onset(&positive));
    assert!(onset(&negative) > 0.8, "{}", onset(&negative));
    // In the quiet tail after the loud part: positive lifts it, negative cuts it.
    let tail = |s: &[f32]| window_level_db(s, 44_000, 48_000);
    let base_tail = tail(&quiet);
    assert!(tail(&positive) > base_tail + 3.0, "{base_tail} {}", tail(&positive));
    assert!(tail(&negative) < base_tail - 3.0, "{base_tail} {}", tail(&negative));
}

#[test]
fn boom_resonates_at_its_frequency_and_audition_solos_it() {
    let base = [(param::DRIVE, 0.0)];
    let boom = [(param::DRIVE, 0.0), (param::BOOM, 1.0)];
    let at_50 = gain_db(&boom, 50.0, -40.0);
    let at_1k = gain_db(&boom, 1_000.0, -40.0);
    let base_50 = gain_db(&base, 50.0, -40.0);
    assert!(at_50 - base_50 > 20.0, "{base_50} {at_50}");
    assert!((at_1k - gain_db(&base, 1_000.0, -40.0)).abs() < 1.0);
    let at_90 = gain_db(&[(param::DRIVE, 0.0), (param::BOOM, 1.0), (param::BOOM_FREQUENCY, 90.0)], 90.0, -40.0);
    let at_50_wrong = gain_db(&[(param::DRIVE, 0.0), (param::BOOM, 1.0), (param::BOOM_FREQUENCY, 90.0)], 50.0, -40.0);
    assert!(at_90 > at_50_wrong + 15.0, "{at_90} {at_50_wrong}");
    // Audition alone: loud at the resonance, almost nothing at 1 kHz.
    let audition = [(param::DRIVE, 0.0), (param::BOOM, 1.0), (param::BOOM_AUDITION, 1.0)];
    assert!(gain_db(&audition, 50.0, -40.0) > 25.0);
    assert!(gain_db(&audition, 1_000.0, -40.0) < -20.0);
}

#[test]
fn boom_decay_sets_the_ring_time() {
    let tail_energy = |decay: f64| {
        let mut d =
            device(&[(param::DRIVE, 0.0), (param::BOOM, 1.0), (param::BOOM_AUDITION, 1.0), (param::BOOM_DECAY, decay)]);
        let frames = 96_000;
        let mut signal: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let v = if n < 100 { 0.5 * (std::f64::consts::TAU * 50.0 * n as f64 / SR).sin() } else { 0.0 };
                [v as f32, v as f32]
            })
            .collect();
        d.process(&ProcessContext::default(), &mut signal);
        signal.as_chunks::<2>().0[48_000..].iter().map(|f| f64::from(f[0]).powi(2)).sum::<f64>()
    };
    let short = tail_energy(0.0);
    let long = tail_energy(1.0);
    assert!(long > short * 10.0, "{short} {long}");
}

#[test]
fn dry_wet_and_output_scaling() {
    let input = test_signal(4_096);
    let mut dry = input.clone();
    device(&[(param::MIX, 0.0)]).process(&ProcessContext::default(), &mut dry);
    assert_eq!(dry, input, "Dry/Wet 0 is the input unchanged");
    let mut trimmed = input.clone();
    device(&[(param::MIX, 0.0), (param::TRIM, -6.0)]).process(&ProcessContext::default(), &mut trimmed);
    assert!((level_db(&trimmed, 0) - level_db(&input, 0) + 6.0).abs() < 0.5);

    // Output gain scales only the wet side: at Dry/Wet 0 it does nothing, at 100 % it is -10 dB.
    let wet_at_zero = level_db(
        &{
            let mut s = sine(1_000.0, -30.0, 24_000);
            device(&[(param::DRIVE, 0.0)]).process(&ProcessContext::default(), &mut s);
            s
        },
        12_000,
    );
    let wet_at_minus_10 = level_db(
        &{
            let mut s = sine(1_000.0, -30.0, 24_000);
            device(&[(param::DRIVE, 0.0), (param::OUTPUT, -10.0)]).process(&ProcessContext::default(), &mut s);
            s
        },
        12_000,
    );
    assert!((wet_at_zero - wet_at_minus_10 - 10.0).abs() < 0.4, "{wet_at_zero} {wet_at_minus_10}");
    let dry_at_zero = level_db(
        &{
            let mut s = sine(1_000.0, -30.0, 4_800);
            device(&[(param::DRIVE, 0.0), (param::MIX, 0.0)]).process(&ProcessContext::default(), &mut s);
            s
        },
        2_400,
    );
    let dry_at_minus_10 = level_db(
        &{
            let mut s = sine(1_000.0, -30.0, 4_800);
            device(&[(param::DRIVE, 0.0), (param::OUTPUT, -10.0), (param::MIX, 0.0)])
                .process(&ProcessContext::default(), &mut s);
            s
        },
        2_400,
    );
    assert_eq!(dry_at_zero, dry_at_minus_10);
    assert!((dry_at_zero + 30.0).abs() < 0.1, "{dry_at_zero}");

    // Half wet lies between the dry and the fully wet levels.
    let full = gain_db(&[], 1_000.0, -40.0);
    let half = {
        let mut s = sine(1_000.0, -40.0, 24_000);
        device(&[(param::MIX, 0.5)]).process(&ProcessContext::default(), &mut s);
        level_db(&s, 12_000) + 40.0
    };
    assert!(half > 0.1 && half < full, "{half} {full}");
}

#[test]
fn trim_at_its_minimum_is_silence() {
    let mut signal = sine(1_000.0, -6.0, 4_800);
    device(&[(param::TRIM, -70.0)]).process(&ProcessContext::default(), &mut signal);
    assert!(signal.iter().all(|v| *v == 0.0));
}

#[test]
fn filter_frequencies_reach_their_targets_after_a_glide() {
    let mut d = device(&[(param::BOOM, 1.0)]);
    d.set_param(param::DAMP, 20_000.0);
    d.set_param(param::BOOM_FREQUENCY, 90.0);
    let mut signal = sine(1_000.0, -40.0, 2_048);
    d.process(&ProcessContext::default(), &mut signal);
    // The smoother stores its target as f32, so the requested hertz reaches the cache within
    // f32 rounding (about 0.004 Hz at 20 kHz), not bit-exact.
    assert!((d.damp_hz - 20_000.0).abs() < 0.01, "damp_hz = {}", d.damp_hz);
    assert!((d.boom_hz - 90.0).abs() < 0.01, "boom_hz = {}", d.boom_hz);
}

#[test]
fn decaying_states_flush_to_zero() {
    assert_eq!(flush_tail(1e-31), 0.0);
    assert_eq!(flush_tail(-1e-31), 0.0);
    assert_eq!(flush_tail(f64::NAN), 0.0);
    assert_eq!(flush_tail(1e-20), 1e-20);
}

#[test]
fn the_meters_read_the_boom_branch_and_the_output() {
    let mut d = device(&[(param::BOOM, 1.0), (param::BOOM_AUDITION, 1.0)]);
    let mut signal = sine(50.0, -12.0, 4_800);
    d.process(&ProcessContext::default(), &mut signal);
    let readouts = d.readouts().unwrap();
    assert!(readouts[readout::BASS] > 0.5, "bass {}", readouts[readout::BASS]);
    assert!(readouts[readout::OUT_LEFT] > 0.5, "out {}", readouts[readout::OUT_LEFT]);
    assert!((readouts[readout::OUT_LEFT] - readouts[readout::OUT_RIGHT]).abs() < 1e-6);

    // Without Boom there is no resonator branch, so the Bass meter stays empty.
    let mut plain = device(&[]);
    let mut tone = sine(1_000.0, -12.0, 4_800);
    plain.process(&ProcessContext::default(), &mut tone);
    let readouts = plain.readouts().unwrap();
    assert_eq!(readouts[readout::BASS], 0.0);
    assert!(readouts[readout::OUT_LEFT] > 0.5);
}
