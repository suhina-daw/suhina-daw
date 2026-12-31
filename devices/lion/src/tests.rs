// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

suhina_device_api::conformance_test!(Lion::with_rate);

const SR: f64 = 48_000.0;
const TAU: f64 = std::f64::consts::TAU;

fn lion(settings: &[(usize, f64)]) -> Lion {
    let mut device = Lion::new();
    for &(index, value) in settings {
        device.set_param(index, value);
    }
    device.reset();
    device
}

fn render(device: &mut Lion, frames: usize, input: impl Fn(usize) -> [f32; 2]) -> Vec<[f32; 2]> {
    let mut buffer = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let frame = input(n);
        buffer.push(frame[0]);
        buffer.push(frame[1]);
    }
    device.process(&ProcessContext::default(), &mut buffer);
    buffer.as_chunks::<2>().0.to_vec()
}

fn tone(freq: f64, amplitude: f64) -> impl Fn(usize) -> [f32; 2] {
    move |n| {
        let s = amplitude * (TAU * freq * n as f64 / SR).sin();
        [s as f32, s as f32]
    }
}

fn level_db(samples: &[[f32; 2]]) -> f64 {
    let power = samples.iter().flat_map(|f| [f64::from(f[0]), f64::from(f[1])]).map(|s| s * s).sum::<f64>();
    let count = samples.len().max(1) * 2;
    10.0 * (power / count as f64).max(1e-30).log10()
}

fn tone_gain(output: &[[f32; 2]], freq: f64, sample_rate: f64) -> f64 {
    let frames = output.len();
    if frames == 0 {
        return 0.0;
    }
    let mut c = 0.0;
    let mut s = 0.0;
    for (n, frame) in output.iter().enumerate() {
        let phase = TAU * freq * n as f64 / sample_rate;
        let x = f64::from(frame[0]);
        c += x * phase.cos();
        s += x * phase.sin();
    }
    let c = 2.0 * c / frames as f64;
    let s = 2.0 * s / frames as f64;
    20.0 * c.hypot(s).max(1e-30).log10()
}

fn harmonic_ratio(output: &[[f32; 2]], freq: f64, sample_rate: f64) -> f64 {
    let frames = output.len();
    let level = |hf: f64| {
        let mut c = 0.0;
        let mut s = 0.0;
        for (n, frame) in output.iter().enumerate() {
            let phase = TAU * hf * n as f64 / sample_rate;
            let x = f64::from(frame[0]);
            c += x * phase.cos();
            s += x * phase.sin();
        }
        let c = 2.0 * c / frames as f64;
        let s = 2.0 * s / frames as f64;
        c.hypot(s)
    };
    let fundamental = level(freq);
    let mut rest = 0.0;
    for h in 2..=8 {
        if freq * h as f64 >= sample_rate * 0.5 {
            break;
        }
        rest += level(freq * h as f64).powi(2);
    }
    rest.sqrt() / fundamental.max(1e-30)
}

fn bypass(settings: &[(usize, f64)]) -> Vec<(usize, f64)> {
    let mut all = vec![
        (param::ROUTING, 0.0),
        (param::DRIVE, 0.0),
        (param::TONEAMOUNT, 0.0),
        (param::COLOR, 0.0),
        (param::COMPAMOUNT, 0.0),
        (param::FEEDBACKAMOUNT, 0.0),
        (param::MIX, 1.0),
        (param::OUTPUT, 0.0),
        (param::STAGE1ON, 1.0),
        (param::STAGE2ON, 0.0),
        (param::STAGE3ON, 0.0),
        (param::STAGE1SHAPERON, 0.0),
        (param::STAGE1FILTERON, 0.0),
    ];
    all.extend_from_slice(settings);
    all
}

fn warm_and_measure(device: &mut Lion, freq: f64, amplitude: f64, seconds: f64) -> Vec<[f32; 2]> {
    let warmup = (0.2 * SR) as usize;
    let frames = (seconds * SR) as usize;
    let signal = tone(freq, amplitude);
    let _ = render(device, warmup, &signal);
    let start = warmup;
    render(device, frames, move |n| signal(n + start))
}

#[test]
fn silence_is_silent() {
    let mut device = lion(&[]);
    let output = render(&mut device, 4_800, |_| [0.0, 0.0]);
    assert!(output.iter().all(|f| f[0].abs() < 1e-6 && f[1].abs() < 1e-6));
}

#[test]
fn fractal_shaper_stays_silent_after_reset() {
    let mut device = lion(&bypass(&[
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 8.0),
        (param::STAGE1SHAPERAMOUNT, 0.5),
        (param::STAGE1SHAPERBIAS, 0.0),
    ]));
    for _ in 0..2 {
        device.reset();
        let output = render(&mut device, 4_800, |_| [0.0, 0.0]);
        assert!(output.iter().all(|f| f[0].abs() < 1e-6 && f[1].abs() < 1e-6), "Fractal has an onset transient");
    }
}

#[test]
fn bypass_path_keeps_a_mid_tone_clean() {
    let mut device = lion(&bypass(&[]));
    let output = warm_and_measure(&mut device, 1_000.0, 0.2, 0.2);
    let gain = tone_gain(&output, 1_000.0, SR) - 20.0 * 0.2f64.log10();
    assert!(gain.abs() < 0.15, "gain {gain}");
    assert!(harmonic_ratio(&output, 1_000.0, SR) < 1e-3);
}

#[test]
fn drive_and_shaper_add_gain_and_harmonics() {
    let base = bypass(&[]);
    let mut clean = lion(&base);
    let clean_out = warm_and_measure(&mut clean, 1_000.0, 0.1, 0.1);
    let clean_level = level_db(&clean_out);
    let mut dirty = lion(&bypass(&[
        (param::DRIVE, 12.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 1.0),
        (param::STAGE1SHAPERAMOUNT, 0.75),
    ]));
    let dirty_out = warm_and_measure(&mut dirty, 1_000.0, 0.1, 0.1);
    assert!(level_db(&dirty_out) > clean_level + 3.0);
    assert!(harmonic_ratio(&dirty_out, 1_000.0, SR) > harmonic_ratio(&clean_out, 1_000.0, SR) + 0.05);
}

#[test]
fn all_twelve_shapers_change_the_signal() {
    let signature = |output: &[[f32; 2]]| -> (i64, i64) {
        ((level_db(output) * 100.0).round() as i64, harmonic_ratio(output, 1_000.0, SR).mul_add(1000.0, 0.0) as i64)
    };
    let mut clean = lion(&bypass(&[(param::DRIVE, 12.0)]));
    let clean_output = warm_and_measure(&mut clean, 1_000.0, 0.1, 0.05);
    let clean_signature = signature(&clean_output);
    let mut signatures = Vec::new();
    for kind in 0..12 {
        let mut device = lion(&bypass(&[
            (param::DRIVE, 12.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERTYPE, kind as f64),
            (param::STAGE1SHAPERAMOUNT, 0.5),
        ]));
        let output = warm_and_measure(&mut device, 1_000.0, 0.1, 0.05);
        assert!(output.iter().all(|f| f[0].is_finite() && f[1].is_finite()), "type {kind}");
        let rms = level_db(&output);
        assert!(rms > -60.0 && rms < 6.0, "type {kind}: {rms}");
        let shape = signature(&output);
        assert_ne!(shape, clean_signature, "shaper type {kind} left the signal unchanged");
        signatures.push(shape);
    }
    signatures.sort_unstable();
    signatures.dedup();
    assert_eq!(signatures.len(), 12, "shaper types sound too alike: {signatures:?}");
}

#[test]
fn bias_moves_the_operating_point_toward_silence() {
    let mut mid = lion(&bypass(&[
        (param::DRIVE, 12.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 0.0),
        (param::STAGE1SHAPERAMOUNT, 0.5),
    ]));
    let mid_out = warm_and_measure(&mut mid, 1_000.0, 0.05, 0.2);
    let mid_level = level_db(&mid_out);
    let mut edge = lion(&bypass(&[
        (param::DRIVE, 12.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 0.0),
        (param::STAGE1SHAPERAMOUNT, 0.5),
        (param::STAGE1SHAPERBIAS, 1.0),
    ]));
    let edge_out = warm_and_measure(&mut edge, 1_000.0, 0.05, 0.2);
    assert!(level_db(&edge_out) < mid_level - 10.0, "{} vs {mid_level}", level_db(&edge_out));
    assert!(edge_out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
}

#[test]
fn tone_tilts_and_color_compensation_cancels_it() {
    let measure = |settings: &[(usize, f64)], freq: f64| -> f64 {
        let mut device = lion(&bypass(settings));
        let out = warm_and_measure(&mut device, freq, 0.05, 0.2);
        tone_gain(&out, freq, SR) - 20.0 * 0.05f64.log10()
    };
    let high = measure(&[(param::TONEAMOUNT, 1.0)], 8_000.0);
    let low = measure(&[(param::TONEAMOUNT, 1.0)], 63.0);
    assert!(high > 8.0 && low < -10.0, "high {high}, low {low}");
    let compensated_low = measure(&[(param::TONEAMOUNT, 1.0), (param::COLOR, 1.0)], 63.0);
    let compensated_high = measure(&[(param::TONEAMOUNT, 1.0), (param::COLOR, 1.0)], 8_000.0);
    assert!(compensated_low.abs() < 0.5 && compensated_high.abs() < 0.5, "{compensated_low} {compensated_high}");
    let negative_high = measure(&[(param::TONEAMOUNT, -1.0)], 8_000.0);
    assert!(negative_high < -8.0);
    for amount in [0.02, 0.05] {
        let mut device = lion(&bypass(&[(param::TONEAMOUNT, amount), (param::COLOR, 1.0)]));
        let out = warm_and_measure(&mut device, 20.0, 0.05, 0.5);
        let gain = tone_gain(&out, 20.0, SR) - 20.0 * 0.05f64.log10();
        assert!(
            gain.abs() < 0.35,
            "Color Compensation boosts small Tone Amount {amount}: {gain} dB (the output DC blocker is -0.26 dB at 20 Hz)"
        );
    }
}

#[test]
fn filter_types_have_their_shapes() {
    let gain_at = |filter_type: usize, freq: f64, extra: &[(usize, f64)]| -> f64 {
        let mut settings = bypass(&[
            (param::STAGE1FILTERON, 1.0),
            (param::STAGE1FILTERTYPE, filter_type as f64),
            (param::STAGE1FILTERFREQUENCY, 1_000.0),
            (param::STAGE1FILTERRESONANCE, 0.5),
        ]);
        settings.extend_from_slice(extra);
        let mut device = lion(&settings);
        let out = warm_and_measure(&mut device, freq, 0.1, 0.2);
        tone_gain(&out, freq, SR) - 20.0 * 0.1f64.log10()
    };
    let lp_low = gain_at(0, 125.0, &[]);
    let lp_high = gain_at(0, 4_000.0, &[]);
    assert!(lp_low > -1.0 && lp_high < -20.0, "LP {lp_low} {lp_high}");
    let hp_low = gain_at(2, 125.0, &[]);
    let hp_high = gain_at(2, 4_000.0, &[]);
    assert!(hp_low < -20.0 && hp_high > -1.0, "HP {hp_low} {hp_high}");
    let bp_center = gain_at(1, 1_000.0, &[]);
    assert!(bp_center > gain_at(1, 250.0, &[]) + 10.0);
    assert!(bp_center > gain_at(1, 4_000.0, &[]) + 10.0);
    let notch = gain_at(3, 1_000.0, &[]);
    assert!(notch < -30.0, "notch {notch}");
    let peak = gain_at(4, 1_000.0, &[(param::STAGE1FILTERPEAK, 12.0)]);
    assert!(peak > 10.0, "peak {peak}");
    let morph_half = gain_at(5, 125.0, &[(param::STAGE1FILTERMORPH, 0.5)]);
    assert!((morph_half - hp_low).abs() < 0.1, "morph HP {morph_half} vs {hp_low}");
    let comb_at_notch = gain_at(6, 1_000.0, &[]);
    let comb_at_peak = gain_at(6, 2_000.0, &[]);
    assert!(comb_at_notch < comb_at_peak - 5.0, "comb {comb_at_notch} {comb_at_peak}");
    let comb_full_resonance = gain_at(6, 1_000.0, &[(param::STAGE1FILTERRESONANCE, 1.0)]);
    assert!(
        comb_full_resonance.is_finite() && comb_full_resonance < comb_at_notch - 5.0,
        "comb at full resonance {comb_full_resonance} vs {comb_at_notch}"
    );
    let resample_low = gain_at(7, 125.0, &[]);
    let resample_high = gain_at(7, 4_000.0, &[]);
    assert!(resample_low > -3.0 && resample_high < resample_low - 10.0, "resampling {resample_low} {resample_high}");
    let dispersion_low = gain_at(8, 250.0, &[]);
    let dispersion_high = gain_at(8, 4_000.0, &[]);
    assert!((dispersion_low - dispersion_high).abs() < 0.2, "dispersion {dispersion_low} {dispersion_high}");
}

#[test]
fn dispersion_is_not_a_passthrough() {
    let impulse = |n: usize| if n == 0 { [0.2, 0.2] } else { [0.0, 0.0] };
    let mut dry_device = lion(&bypass(&[]));
    let dry = render(&mut dry_device, 256, impulse);
    let mut wet_device = lion(&bypass(&[
        (param::STAGE1FILTERON, 1.0),
        (param::STAGE1FILTERTYPE, 8.0),
        (param::STAGE1FILTERFREQUENCY, 1_000.0),
    ]));
    let wet = render(&mut wet_device, 256, impulse);
    let difference =
        dry.iter().zip(&wet).flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()]).fold(0.0f32, f32::max);
    assert!(difference > 1e-3, "dispersion passed an impulse unchanged: {difference}");
}

#[test]
fn filter_pre_changes_whether_harmonics_are_filtered() {
    let render_with = |pre: bool| {
        let mut device = lion(&bypass(&[
            (param::DRIVE, 12.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERTYPE, 1.0),
            (param::STAGE1SHAPERAMOUNT, 0.8),
            (param::STAGE1FILTERON, 1.0),
            (param::STAGE1FILTERTYPE, 0.0),
            (param::STAGE1FILTERFREQUENCY, 400.0),
            (param::STAGE1FILTERRESONANCE, 0.2),
            (param::STAGE1FILTERPRE, if pre { 1.0 } else { 0.0 }),
        ]));
        let out = warm_and_measure(&mut device, 500.0, 0.05, 0.06);
        let high = tone_gain(&out, 1_500.0, SR);
        (level_db(&out), high)
    };
    let (post_level, post_high) = render_with(false);
    let (pre_level, pre_high) = render_with(true);
    assert!(post_high < pre_high - 5.0, "post {post_high} pre {pre_high}");
    assert!(post_level.is_finite() && pre_level.is_finite());
}

#[test]
fn serial_and_parallel_blend_between_stages() {
    let render = |routing: usize, blend: f64| {
        let mut device = lion(&bypass(&[
            (param::ROUTING, routing as f64),
            (param::BLEND, blend),
            (param::DRIVE, 6.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERTYPE, 0.0),
            (param::STAGE1SHAPERAMOUNT, 0.5),
            (param::STAGE2ON, 1.0),
            (param::STAGE2SHAPERON, 1.0),
            (param::STAGE2SHAPERTYPE, 1.0),
            (param::STAGE2SHAPERAMOUNT, 0.5),
            (param::STAGE1FILTERON, 0.0),
            (param::STAGE2FILTERON, 0.0),
            (param::FEEDBACKAMOUNT, 0.0),
        ]));
        render(&mut device, 4_800, tone(500.0, 0.05))
    };
    let serial_one = level_db(&render(1, 1.0));
    let serial_both = level_db(&render(1, 0.0));
    let parallel_one = level_db(&render(2, 1.0));
    let parallel_two = level_db(&render(2, 0.0));
    assert!((serial_one - parallel_one).abs() < 0.2);
    assert!((serial_both - serial_one).abs() > 1.0, "{serial_both} {serial_one}");
    assert!((parallel_two - parallel_one).abs() > 0.5, "{parallel_two} {parallel_one}");
    assert!(
        (serial_both - parallel_two).abs() > 0.5,
        "serial s2(s1(x)) {serial_both} must differ from parallel s2(x) {parallel_two}"
    );
}

#[test]
fn mid_side_averages_a_mono_input() {
    let make = |routing: usize| {
        let mut device = lion(&bypass(&[
            (param::ROUTING, routing as f64),
            (param::DRIVE, 6.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERTYPE, 0.0),
            (param::STAGE1SHAPERAMOUNT, 0.5),
        ]));
        render(&mut device, 4_800, tone(500.0, 0.02))
    };
    let single = level_db(&make(0));
    let mid_side = level_db(&make(4));
    assert!((single - mid_side - 6.0).abs() < 1.0, "single {single}, mid/side {mid_side}");
}

#[test]
fn multiband_splits_the_bands() {
    let render = |freq: f64| {
        let mut device = lion(&bypass(&[
            (param::ROUTING, 3.0),
            (param::STAGE1ON, 1.0),
            (param::STAGE1SHAPERON, 0.0),
            (param::STAGE1FILTERON, 1.0),
            (param::STAGE1FILTERTYPE, 0.0),
            (param::STAGE1FILTERFREQUENCY, 300.0),
            (param::STAGE1FILTERRESONANCE, 0.2),
            (param::STAGE2ON, 1.0),
            (param::STAGE2SHAPERON, 0.0),
            (param::STAGE2FILTERON, 0.0),
            (param::STAGE3ON, 0.0),
        ]));
        let out = warm_and_measure(&mut device, freq, 0.1, 0.1);
        tone_gain(&out, freq, SR) - 20.0 * 0.1f64.log10()
    };
    assert!(render(100.0) > render(3_000.0) + 10.0);
}

#[test]
fn compression_lowers_loud_signals() {
    let level = |amount: f64| {
        let mut device = lion(&bypass(&[(param::COMPAMOUNT, amount), (param::COMPHIGHPASS, 1.0)]));
        let out = warm_and_measure(&mut device, 1_000.0, 0.5, 0.2);
        level_db(&out) - (20.0 * 0.5f64.log10() - 3.010_3)
    };
    let off = level(0.0);
    let full = level(1.0);
    assert!(off.abs() < 0.3, "{off}");
    assert!(full < -8.0, "{full}");
}

#[test]
fn sidechain_key_drives_the_envelope_follower() {
    let settings = bypass(&[
        (param::OUTPUT, -24.0),
        (param::SIDECHAINON, 1.0),
        (param::SIDECHAINMIX, 1.0),
        (param::MODOUTPUTENV, 1.0),
    ]);
    let frames = 4_800;
    let input: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let s = (0.02 * (TAU * 1_000.0 * n as f64 / SR).sin()) as f32;
            [s, s]
        })
        .collect();
    let key = |amplitude: f64| -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let s = (amplitude * (TAU * 1_000.0 * n as f64 / SR).sin()) as f32;
                [s, s]
            })
            .collect()
    };
    let mut quiet = lion(&settings);
    let mut quiet_out = input.clone();
    quiet.process_keyed(&ProcessContext::default(), &key(0.0), &mut quiet_out);
    let mut loud = lion(&settings);
    let mut loud_out = input;
    loud.process_keyed(&ProcessContext::default(), &key(0.5), &mut loud_out);
    let quiet_level = level_db(&quiet_out.as_chunks::<2>().0[2_400..]);
    let loud_level = level_db(&loud_out.as_chunks::<2>().0[2_400..]);
    assert!(loud_level > quiet_level + 6.0, "quiet {quiet_level}, loud {loud_level}");
}

#[test]
fn feedback_loops_around_at_the_set_time() {
    let mut device = lion(&bypass(&[
        (param::FEEDBACKAMOUNT, 0.6),
        (param::FEEDBACKTIMEMODE, 0.0),
        (param::FEEDBACKTIME, 0.02),
        (param::FEEDBACKGATE, 0.0),
        (param::FEEDBACKINVERT, 0.0),
    ]));
    let delay = (0.02 * SR).round() as usize;
    let frames = delay + 1_000;
    let output = render(&mut device, frames, move |n| if n == 0 { [0.2, 0.2] } else { [0.0, 0.0] });
    let early_peak = output[10..delay / 2].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    let repeat_peak = output[delay - 50..delay + 200].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    assert!(early_peak < 1e-3, "no sound should be heard before the repeat: {early_peak}");
    assert!(repeat_peak > 0.005, "repeat at {delay} frames: {repeat_peak}");
}

#[test]
fn delay_routing_puts_stage_two_after_the_delay() {
    let render_delay = |stage2_shaper: bool| {
        let mut device = lion(&bypass(&[
            (param::ROUTING, 6.0),
            (param::BLEND, 0.0),
            (param::FEEDBACKAMOUNT, 0.6),
            (param::FEEDBACKTIMEMODE, 0.0),
            (param::FEEDBACKTIME, 0.01),
            (param::FEEDBACKGATE, 0.0),
            (param::STAGE2ON, 1.0),
            (param::STAGE2SHAPERON, if stage2_shaper { 1.0 } else { 0.0 }),
            (param::STAGE2SHAPERTYPE, 1.0),
            (param::STAGE2SHAPERAMOUNT, 0.8),
            (param::STAGE2FILTERON, 0.0),
        ]));
        let delay = (0.01 * SR).round() as usize;
        let output = render(&mut device, delay * 3 + 500, move |n| if n == 0 { [0.2, 0.2] } else { [0.0, 0.0] });
        (delay, output)
    };
    let (delay, output) = render_delay(true);
    assert!(output[..delay / 2].iter().all(|f| f[0].abs() < 1e-4));
    let peak = output[delay - 10..delay + 100].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    assert!(peak > 0.01, "delayed stage 2 at {delay}: {peak}");
    let (_, linear) = render_delay(false);
    let difference = output.iter().zip(&linear).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0f32, f32::max);
    assert!(difference > 1e-3, "stage 2's shaper never ran in the delay routing: {difference}");
}

#[test]
fn modulation_matrix_drives_output_from_the_lfo() {
    let mut device = lion(&bypass(&[
        (param::OUTPUT, -12.0),
        (param::LFO1RATEMODE, 0.0),
        (param::LFO1RATE, 1.0),
        (param::LFO1WAVE, 2.0),
        (param::LFO1SYNCED, 6.0),
        (param::LFO1MORPH, 0.0),
        (param::LFO1SMOOTH, 0.0),
        (param::MODOUTPUTLFO1, 1.0),
    ]));
    let frames = (1.0 * SR) as usize;
    let out = render(&mut device, frames, tone(1_000.0, 0.02));
    let first = level_db(&out[2_400..9_600]);
    let second = level_db(&out[28_800..38_400]);
    assert!(first > second + 20.0, "first {first}, second {second}");
}

#[test]
fn envelope_follower_modulates_output() {
    let render = |cell: f64| {
        let mut device = lion(&bypass(&[
            (param::OUTPUT, -24.0),
            (param::ENVATTACK, 0.001),
            (param::ENVRELEASE, 0.1),
            (param::ENVGAIN, 0.0),
            (param::MODOUTPUTENV, cell),
        ]));
        let out = warm_and_measure(&mut device, 1_000.0, 0.25, 0.1);
        level_db(&out)
    };
    let without = render(0.0);
    let with = render(1.0);
    assert!(with > without + 6.0, "without {without}, with {with}");
}

#[test]
fn matrix_cell_is_bipolar_and_global_amount_scales_it() {
    let halves = |setting: &[(usize, f64)]| -> (f64, f64) {
        let mut settings = bypass(&[
            (param::OUTPUT, -30.0),
            (param::LFO1RATEMODE, 0.0),
            (param::LFO1RATE, 1.0),
            (param::LFO1WAVE, 2.0),
            (param::LFO1SMOOTH, 0.0),
        ]);
        settings.extend_from_slice(setting);
        let mut device = lion(&settings);
        let out = render(&mut device, (1.0 * SR) as usize, tone(1_000.0, 0.02));
        (level_db(&out[2_400..14_400]), level_db(&out[31_200..45_600]))
    };
    let (plus_first, plus_second) = halves(&[(param::MODOUTPUTLFO1, 1.0)]);
    let (minus_first, minus_second) = halves(&[(param::MODOUTPUTLFO1, -1.0)]);
    assert!((plus_first - plus_second).abs() > 20.0, "{plus_first} {plus_second}");
    assert!((minus_first - minus_second).abs() > 20.0, "{minus_first} {minus_second}");
    assert!(plus_first > minus_first + 20.0, "the cell is bipolar: {plus_first} {minus_first}");
    let (half_first, _) = halves(&[(param::MODOUTPUTLFO1, 1.0), (param::GLOBALMODAMOUNT, 0.5)]);
    assert!(
        (half_first - plus_first).abs() > 5.0,
        "global modulation should reduce the swing: {half_first} {plus_first}"
    );
}

#[test]
fn every_routing_runs_and_stays_finite() {
    for routing in 0..7 {
        let mut device = lion(&bypass(&[
            (param::ROUTING, routing as f64),
            (param::DRIVE, 6.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERAMOUNT, 0.4),
            (param::STAGE2ON, 1.0),
            (param::STAGE2SHAPERON, 1.0),
            (param::STAGE2SHAPERAMOUNT, 0.3),
            (param::STAGE3ON, 1.0),
            (param::STAGE3SHAPERON, 1.0),
            (param::STAGE3SHAPERAMOUNT, 0.2),
            (param::FEEDBACKAMOUNT, 0.25),
            (param::FEEDBACKGATE, 0.0),
        ]));
        let frames = 4_800;
        let buffer = render(&mut device, frames, tone(300.0, 0.1));
        assert!(buffer.iter().all(|f| f[0].is_finite() && f[1].is_finite()), "routing {routing}");
        assert!(buffer.iter().any(|f| f[0].abs() > 1e-4), "routing {routing} was silent");
    }
}

#[test]
fn high_quality_lowers_the_alias_of_a_hard_clipped_high_tone() {
    let alias_and_fundamental = |quality: f64| {
        let mut device = lion(&bypass(&[
            (param::DRIVE, 12.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERTYPE, 1.0),
            (param::STAGE1SHAPERAMOUNT, 1.0),
            (param::HIQUALITY, quality),
        ]));
        let out = warm_and_measure(&mut device, 10_000.0, 0.2, 0.1);
        (tone_gain(&out, 18_000.0, SR), tone_gain(&out, 10_000.0, SR))
    };
    let (off_alias, off_fundamental) = alias_and_fundamental(0.0);
    let (on_alias, on_fundamental) = alias_and_fundamental(1.0);
    assert!(on_alias < off_alias - 3.0, "alias off {off_alias}, on {on_alias}");
    assert!(
        (on_fundamental - off_fundamental).abs() < 0.5,
        "fundamental moved off {off_fundamental}, on {on_fundamental}"
    );
}

#[test]
fn block_sizes_do_not_change_the_render() {
    let settings = bypass(&[
        (param::LFO1RATEMODE, 0.0),
        (param::LFO1RATE, 2.0),
        (param::MODOUTPUTLFO1, 0.5),
        (param::COMPAMOUNT, 0.5),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERAMOUNT, 0.5),
    ]);
    let frames = 3_000;
    let input: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let s = 0.2 * (TAU * 300.0 * n as f64 / SR).sin() + 0.05 * (TAU * 1_700.0 * n as f64 / SR).cos();
            [s as f32, s as f32]
        })
        .collect();
    let mut one = lion(&settings);
    let mut whole = input.clone();
    one.process(&ProcessContext::default(), &mut whole);

    let mut split = lion(&settings);
    let mut pieces = input;
    let mut start = 0usize;
    let sizes = [1usize, 7, 64, 333, 1024];
    let mut which = 0usize;
    while start < frames {
        let len = sizes[which % sizes.len()].min(frames - start);
        split.process(&ProcessContext::default(), &mut pieces[start * 2..(start + len) * 2]);
        start += len;
        which += 1;
    }
    for (a, b) in whole.iter().zip(&pieces) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }
}

#[test]
fn reset_returns_to_a_fresh_device() {
    let settings = bypass(&[
        (param::ROUTING, 3.0),
        (param::DRIVE, 6.0),
        (param::COMPAMOUNT, 0.5),
        (param::FEEDBACKAMOUNT, 0.4),
        (param::FEEDBACKGATE, 0.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERAMOUNT, 0.4),
        (param::MODOUTPUTLFO1, 0.5),
    ]);
    let mut device = lion(&settings);
    let signal = tone(440.0, 0.2);
    let _ = render(&mut device, 2_000, &signal);
    device.reset();
    let after_reset = render(&mut device, 2_000, &signal);
    let mut fresh = lion(&settings);
    let fresh_out = render(&mut fresh, 2_000, &signal);
    for (a, b) in after_reset.iter().zip(&fresh_out) {
        assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    }
}

#[test]
fn multiband_sums_flat_with_identity_stages() {
    let settings = bypass(&[
        (param::ROUTING, 3.0),
        (param::LOWCROSSOVER, 1_000.0),
        (param::HIGHCROSSOVER, 1_200.0),
        (param::STAGE1ON, 1.0),
        (param::STAGE2ON, 1.0),
        (param::STAGE3ON, 1.0),
        (param::STAGE1SHAPERON, 0.0),
        (param::STAGE1FILTERON, 0.0),
        (param::STAGE2SHAPERON, 0.0),
        (param::STAGE2FILTERON, 0.0),
        (param::STAGE3SHAPERON, 0.0),
        (param::STAGE3FILTERON, 0.0),
    ]);
    for freq in [100.0, 500.0, 800.0, 1_000.0, 1_060.0, 1_100.0, 1_200.0, 1_400.0, 2_000.0, 5_000.0] {
        let mut device = lion(&settings);
        let out = warm_and_measure(&mut device, freq, 0.1, 0.1);
        let gain = tone_gain(&out, freq, SR) - 20.0 * 0.1f64.log10();
        assert!(gain.abs() < 0.5, "{freq} Hz: gain {gain} dB");
    }
}

#[test]
fn envelope_hold_holds_the_peak_before_releasing() {
    let settings = |hold: f64| {
        bypass(&[
            (param::ENVHOLD, hold),
            (param::ENVATTACK, 0.01),
            (param::ENVRELEASE, 0.01),
            (param::ENVTHRESHOLD, -70.0),
        ])
    };
    let peak_of = |device: &mut Lion| {
        let _ = render(device, 4_800, tone(1_000.0, 0.5));
        let peak = device.env_follow;
        assert!(peak > 1e-3, "the burst did not charge the follower: {peak}");
        peak
    };
    let mut held = lion(&settings(1.0));
    let peak = peak_of(&mut held);
    let _ = render(&mut held, 240, |_| [0.0, 0.0]);
    assert!(
        (held.env_follow - peak).abs() <= peak * 0.05,
        "the follower decayed during its attack-length hold: {} from {peak}",
        held.env_follow
    );
    let _ = render(&mut held, 480, |_| [0.0, 0.0]);
    assert!(
        held.env_follow < peak * 0.8,
        "the follower did not release after the hold: {} from {peak}",
        held.env_follow
    );
    let mut free = lion(&settings(0.0));
    let free_peak = peak_of(&mut free);
    let _ = render(&mut free, 240, |_| [0.0, 0.0]);
    assert!(
        free.env_follow < free_peak * 0.8,
        "without hold the follower should release at once: {} from {free_peak}",
        free.env_follow
    );
}

#[test]
fn disabling_envelope_hold_clears_its_countdown() {
    let settings = bypass(&[(param::ENVATTACK, 0.01), (param::ENVRELEASE, 0.01), (param::ENVTHRESHOLD, -70.0)]);
    let mut device = lion(&settings);
    let _ = render(&mut device, 4_800, tone(1_000.0, 0.5));
    let peak = device.env_follow;
    assert!(peak > 1e-3, "the burst did not charge the follower: {peak}");
    device.set_param(param::ENVHOLD, 0.0);
    let _ = render(&mut device, 240, |_| [0.0, 0.0]);
    assert!(
        device.env_follow < peak * 0.8,
        "the follower kept holding after Hold was turned off: {} from {peak}",
        device.env_follow
    );
}

#[test]
fn switching_a_stage_off_and_on_clears_its_history() {
    let filter = bypass(&[
        (param::STAGE1SHAPERON, 0.0),
        (param::STAGE1FILTERON, 1.0),
        (param::STAGE1FILTERTYPE, 6.0),
        (param::STAGE1FILTERFREQUENCY, 20.0),
        (param::STAGE1FILTERRESONANCE, 1.0),
    ]);
    let shaper =
        bypass(&[(param::STAGE1SHAPERON, 1.0), (param::STAGE1SHAPERTYPE, 6.0), (param::STAGE1SHAPERAMOUNT, 0.5)]);
    for (settings, toggle) in
        [(&filter, param::STAGE1FILTERON), (&filter, param::STAGE1ON), (&shaper, param::STAGE1SHAPERON)]
    {
        let mut device = lion(settings);
        let input = tone(110.0, 0.3);
        let _ = render(&mut device, 3_000, &input);
        device.set_param(toggle, 0.0);
        let _ = render(&mut device, 20_000, |_| [0.0, 0.0]);
        device.set_param(toggle, 1.0);
        let after = render(&mut device, 2_500, |_| [0.0, 0.0]);
        let peak = after.iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0f32, f32::max);
        assert!(peak < 1e-5, "param {toggle} replayed stale audio after re-enabling: {peak}");
    }
}

#[test]
fn identity_tone_and_compressor_filters_clear_their_history() {
    let mut device = lion(&bypass(&[]));
    let active = Controls { tone_amount: 0.5, comp_high_pass: true, ..Controls::default() };
    device.apply_controls(&active);
    device.tone_hp[0].process(1.0);
    device.tone_comp[0].process(1.0);
    device.comp_highpass[0].process(1.0);
    let inactive = Controls { tone_amount: 0.0, comp_high_pass: false, ..Controls::default() };
    device.apply_controls(&inactive);
    assert_eq!(device.tone_hp[0].process(0.0), 0.0, "tone high-pass history leaked");
    assert_eq!(device.tone_comp[0].process(0.0), 0.0, "tone compensation history leaked");
    assert_eq!(device.comp_highpass[0].process(0.0), 0.0, "compressor high-pass history leaked");
}

#[test]
fn lfo_morph_does_not_fold_the_phase_at_either_extreme() {
    for morph in [-1.0, -0.995, 0.995, 1.0] {
        let mut transitions = 0;
        let mut previous = lfo_wave(2, 0.0, morph);
        for step in 1..=1_000 {
            let value = lfo_wave(2, step as f64 / 1_000.0, morph);
            if value != previous {
                transitions += 1;
            }
            previous = value;
        }
        assert!(transitions <= 2, "square LFO at morph {morph} had {transitions} transitions in one cycle");
    }
}

#[test]
fn routing_changes_clear_their_history() {
    // Crossovers only run in Multi Band, so stale state would return with that routing.
    let mut multiband = lion(&bypass(&[(param::ROUTING, 3.0)]));
    let _ = render(&mut multiband, 2_000, tone(110.0, 0.3));
    multiband.set_param(param::ROUTING, 0.0);
    let _ = render(&mut multiband, 20_000, |_| [0.0, 0.0]);
    multiband.set_param(param::ROUTING, 3.0);
    let after = render(&mut multiband, 2_500, |_| [0.0, 0.0]);
    let peak = after.iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0f32, f32::max);
    assert!(peak < 1e-5, "routing history returned after entering Multi Band: {peak}");

    // Delay-line history from before a routing switch must not return with Delay.
    let delay_frames = (0.05 * SR) as usize;
    let mut delayed = lion(&bypass(&[
        (param::ROUTING, 6.0),
        (param::BLEND, 0.0),
        (param::FEEDBACKAMOUNT, 0.0),
        (param::FEEDBACKTIMEMODE, 0.0),
        (param::FEEDBACKTIME, 0.05),
    ]));
    let _ = render(&mut delayed, 1, |_| [0.3, 0.3]);
    delayed.set_param(param::ROUTING, 0.0);
    let _ = render(&mut delayed, 500, |_| [0.0, 0.0]);
    let _ = render(&mut delayed, 100, |_| [0.0, 0.0]);
    delayed.set_param(param::ROUTING, 6.0);
    let out = render(&mut delayed, delay_frames + 1_000, |_| [0.0, 0.0]);
    let echo = out.iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0f32, f32::max);
    assert!(echo < 1e-5, "Delay replayed history from before the routing switch: {echo}");
}

#[test]
fn delay_smoother_keeps_small_steps_at_long_frames() {
    // 76,800 frames is 0.4 s at 192 kHz; its f32 ULP would swallow a one-frame step.
    let mut smoother = DelaySmoother::new(76_800.0, 1);
    smoother.set_ramp(3_840);
    smoother.set_target(76_801.0);
    let first = smoother.next_value();
    assert!(first > 76_800.0 && first < 76_801.0, "small delay step rounded away: {first}");
    let mut previous = first;
    for _ in 1..3_839 {
        let next = smoother.next_value();
        assert!(next > previous && next < 76_801.0, "delay ramp stalled or overshot at {next}");
        previous = next;
    }
    assert_eq!(smoother.next_value(), 76_801.0);
}

#[test]
fn feedback_delay_glides_synced_tempo_and_mode_changes() {
    let settings = bypass(&[
        (param::ROUTING, 6.0),
        (param::FEEDBACKAMOUNT, 0.0),
        (param::FEEDBACKTIMEMODE, 1.0),
        (param::FEEDBACKSYNCED, 4.0),
    ]);
    let mut device = lion(&settings);
    let run = |device: &mut Lion, frames: usize, tempo: f64| {
        let mut buffer = vec![0.0f32; frames * 2];
        device.process(&ProcessContext { tempo, ..ProcessContext::default() }, &mut buffer);
    };
    run(&mut device, 32, 120.0);
    let synced_eighth = device.feedback_delay_smoother.current;
    assert!((synced_eighth - device.feedback_delay_smoother.target).abs() < 1e-9);
    // Synced division 1/8 -> 1/4 at 120 BPM: 0.25 s to 0.5 s (12,000 to 24,000 frames).
    device.set_param(param::FEEDBACKSYNCED, 5.0);
    run(&mut device, 32, 120.0);
    let mid = device.feedback_delay_smoother.current;
    assert!(mid > synced_eighth && mid < device.feedback_delay_smoother.target, "synced division jumped: {mid}");
    let quarter = device.feedback_delay_smoother.target;
    assert!((quarter - 24_000.0).abs() < 1e-6, "chosen synced delay: {quarter}");
    run(&mut device, 2_000, 120.0);
    // Tempo 120 -> 119 BPM extends the same division; it too glides from where it is.
    run(&mut device, 32, 119.0);
    let mid = device.feedback_delay_smoother.current;
    assert!(mid > quarter && mid < device.feedback_delay_smoother.target, "tempo change jumped: {mid}");
    let at_119 = device.feedback_delay_smoother.target;
    run(&mut device, 2_000, 119.0);
    // Switching to Time narrows the delay to the free Time value.
    device.set_param(param::FEEDBACKTIMEMODE, 0.0);
    run(&mut device, 32, 119.0);
    let mid = device.feedback_delay_smoother.current;
    assert!(mid < at_119 && mid > device.feedback_delay_smoother.target, "mode change jumped: {mid}");
}

#[test]
fn feedback_time_choices_glide_instead_of_jumping() {
    let settings = bypass(&[
        (param::ROUTING, 6.0),
        (param::BLEND, 0.5),
        (param::FEEDBACKAMOUNT, 0.0),
        (param::FEEDBACKTIMEMODE, 4.0),
        (param::FEEDBACKNOTE, 33.0),
    ]);
    let mut device = lion(&settings);
    let input = tone(110.0, 0.2);
    let before = render(&mut device, 4_000, &input);
    device.set_param(param::FEEDBACKNOTE, 34.0);
    let after = render(&mut device, 5_000, |n| input(n + 4_000));
    let max_step =
        |frames: &[[f32; 2]]| -> f32 { frames.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max) };
    let steady = max_step(&before[3_000..]);
    let boundary = (after[0][0] - before[before.len() - 1][0]).abs();
    let during = max_step(&after).max(boundary);
    assert!(
        during <= steady * 2.0,
        "changing Feedback Note jumped the delay tap: step {during} against steady {steady}"
    );
}

#[test]
fn feedback_gate_opens_over_a_short_ramp() {
    let mut switched = lion(&bypass(&[(param::FEEDBACKGATE, 0.0)]));
    switched.feedback_gate = 0.25;
    let _ = render(&mut switched, 1, |_| [0.0, 0.0]);
    let first = switched.feedback_gate;
    assert!(first > 0.25 && first < 1.0, "the gate jumped open in one frame: {first}");
    let _ = render(&mut switched, 4_800, |_| [0.0, 0.0]);
    assert!(switched.feedback_gate > 0.99, "the gate did not settle open: {}", switched.feedback_gate);

    let mut returning = lion(&bypass(&[]));
    returning.feedback_gate = 0.25;
    let _ = render(&mut returning, 1, |_| [0.5, 0.5]);
    assert!(
        returning.feedback_gate > 0.25 && returning.feedback_gate < 1.0,
        "returning input jumped the gate: {}",
        returning.feedback_gate
    );
}

#[test]
fn noise_injection_stays_silent_with_bias() {
    let settings = bypass(&[
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 10.0),
        (param::STAGE1SHAPERAMOUNT, 0.8),
        (param::STAGE1SHAPERBIAS, 0.5),
    ]);
    let mut device = lion(&settings);
    let output = render(&mut device, 48_000, |_| [0.0, 0.0]);
    let peak = output[40_000..].iter().flat_map(|f| [f[0], f[1]]).map(f32::abs).fold(0.0f32, f32::max);
    assert!(peak < 1e-5, "bias made Noise Injection hiss on silence: {peak}");
}

#[test]
fn resampling_latches_the_first_sample_from_the_start() {
    let settings =
        bypass(&[(param::STAGE1FILTERON, 1.0), (param::STAGE1FILTERTYPE, 7.0), (param::STAGE1FILTERFREQUENCY, 20.0)]);
    let mut device = lion(&settings);
    let output = render(&mut device, LATENCY as usize + 4, |_| [1.0, 1.0]);
    let first = LATENCY as usize;
    assert!(output[first][0] > 0.9, "resampling waited a whole period before its first sample: {}", output[first][0]);
}

#[test]
fn compressor_knee_joins_smoothly_and_monotonically() {
    let knee = COMP_KNEE_DB * 0.5;
    assert!(compression_gain_db(-knee - 1e-6).abs() < 1e-6);
    assert!(compression_gain_db(-knee).abs() < 1e-9);
    let mid = compression_gain_db(0.0);
    let at_high = compression_gain_db(knee);
    let above = compression_gain_db(knee + 1e-6);
    assert!(mid < 0.0 && at_high < mid, "mid {mid}, high {at_high}");
    assert!((at_high - above).abs() < 1e-5, "knee jumps at its upper edge: {at_high} vs {above}");
    assert!(compression_gain_db(knee + 1.0) < above, "compression must grow with level");
    let ten_over = compression_gain_db(knee + 10.0) - compression_gain_db(knee);
    assert!((ten_over + 10.0 * COMP_SLOPE).abs() < 1e-9, "gain-reduction slope {ten_over}");
    let output_rise = 10.0 + ten_over;
    assert!((output_rise - 10.0 * (1.0 - COMP_SLOPE)).abs() < 1e-9, "output slope {output_rise}");
}

#[test]
fn synced_rate_uses_the_actual_period() {
    let sample_32nd = synced_beats(1, 1, 8.0);
    let sample_64th = synced_beats(1, 0, 8.0);
    assert!((synced_rate_hz(sample_32nd, 120.0) - 16.0).abs() < 1e-9);
    assert!((synced_rate_hz(sample_64th, 120.0) - 32.0).abs() < 1e-9);
}

#[test]
fn shaper_curves_stay_finite_with_hostile_inputs() {
    for kind in 0..12 {
        for &time in &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let y = shapers::raw(kind, 0.5, 0.5, 1, time, 0, 0.5);
            assert!(y.is_finite(), "kind {kind} time {time}: {y}");
        }
        for &w in &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let y = shapers::raw(kind, w, f64::NAN, 0, f64::NAN, 0, f64::NAN);
            assert!(y.is_finite(), "kind {kind} w {w}: {y}");
        }
        for &w in &[f64::MAX, f64::MIN, 1e308, -1e308] {
            for &time in &[0.0, f64::MAX, f64::MIN] {
                let y = shapers::raw(kind, w, 0.8, 1, time, u64::MAX, 1.0);
                assert!(y.is_finite(), "kind {kind} w {w} time {time}: {y}");
            }
        }
    }
}

#[test]
fn sample_rates_agree_on_a_tone() {
    let settings = bypass(&[
        (param::DRIVE, 9.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1SHAPERTYPE, 4.0),
        (param::STAGE1SHAPERAMOUNT, 0.6),
        (param::STAGE1FILTERON, 1.0),
        (param::STAGE1FILTERTYPE, 0.0),
        (param::STAGE1FILTERFREQUENCY, 1_500.0),
    ]);
    let render_at = |rate: f64| {
        let mut device = Lion::with_rate(rate).unwrap_or_else(|e| panic!("rate {rate}: {e}"));
        for &(index, value) in &settings {
            device.set_param(index, value);
        }
        device.reset();
        let frames = (0.2 * rate) as usize;
        let mut buffer = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let s = (0.1 * (TAU * 500.0 * n as f64 / rate).sin()) as f32;
            buffer.extend_from_slice(&[s, s]);
        }
        device.process(&ProcessContext::default(), &mut buffer);
        let out: Vec<[f32; 2]> = buffer.as_chunks::<2>().0.to_vec();
        (level_db(&out[(frames / 2)..]), tone_gain(&out[(frames / 2)..], 500.0, rate))
    };
    let (low, low_tone) = render_at(44_100.0);
    let (high, high_tone) = render_at(96_000.0);
    assert!((low - high).abs() < 1.0, "{low} vs {high}");
    assert!((low_tone - high_tone).abs() < 0.5, "500 Hz at 44.1k {low_tone} vs 96k {high_tone}");
}

#[test]
fn parameter_changes_are_smoothed() {
    let mut device = lion(&bypass(&[(param::OUTPUT, 0.0)]));
    let mut all = Vec::new();
    let change_at = 4_812usize;
    let mut buffer: Vec<f32> = (0..change_at)
        .flat_map(|n| {
            let s = (0.2 * (TAU * 500.0 * n as f64 / SR).sin()) as f32;
            [s, s]
        })
        .collect();
    device.process(&ProcessContext::default(), &mut buffer);
    all.extend_from_slice(buffer.as_chunks::<2>().0);
    device.set_param(param::OUTPUT, -24.0);
    let mut rest: Vec<f32> = (change_at..9_600)
        .flat_map(|n| {
            let s = (0.2 * (TAU * 500.0 * n as f64 / SR).sin()) as f32;
            [s, s]
        })
        .collect();
    device.process(&ProcessContext::default(), &mut rest);
    all.extend_from_slice(rest.as_chunks::<2>().0);
    let max_step = |frames: &[[f32; 2]]| frames.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max);
    let steady = max_step(&all[1_000..3_000]);
    let during_change = max_step(&all[change_at - 100..9_600]);
    assert!(during_change <= steady * 1.15, "click: {during_change} against {steady}");
    assert!(level_db(&all[change_at - 1_000..change_at]) - level_db(&all[7_000..9_600]) > 20.0, "output fell");
}

#[test]
fn switch_changes_are_faded() {
    let frames = 8_000usize;
    let period = SR / 110.0;
    let cycle = (4_000.0 / period).ceil();
    let change_at = ((cycle + 0.25) * period).round() as usize;
    let base = |extra: &[(usize, f64)]| {
        let mut settings = bypass(&[
            (param::ROUTING, 0.0),
            (param::COMPAMOUNT, 0.0),
            (param::TONEAMOUNT, 0.5),
            (param::STAGE1ON, 1.0),
            (param::STAGE1SHAPERON, 1.0),
            (param::STAGE1SHAPERAMOUNT, 0.3),
            (param::STAGE1SHAPERTYPE, 0.0),
            (param::STAGE1FILTERON, 0.0),
            (param::STAGE1FILTERTYPE, 0.0),
            (param::STAGE1FILTERFREQUENCY, 1_000.0),
            (param::HIQUALITY, 0.0),
            (param::COLOR, 0.0),
        ]);
        settings.extend_from_slice(extra);
        settings
    };
    let input = |n: usize| {
        let s = (0.2 * (TAU * 110.0 * n as f64 / SR).sin()) as f32;
        [s, s]
    };
    let cases = [
        ("shaper type", vec![], param::STAGE1SHAPERTYPE, 6.0),
        ("shaper on", vec![], param::STAGE1SHAPERON, 0.0),
        ("filter type", vec![(param::STAGE1FILTERON, 1.0)], param::STAGE1FILTERTYPE, 2.0),
        ("filter on", vec![(param::STAGE1FILTERON, 1.0)], param::STAGE1FILTERON, 0.0),
        ("stage on", vec![], param::STAGE1ON, 0.0),
        ("routing", vec![], param::ROUTING, 3.0),
        ("high quality", vec![], param::HIQUALITY, 1.0),
        ("color", vec![], param::COLOR, 1.0),
    ];
    for (label, extra, change_param, change_value) in cases {
        let mut device = lion(&base(&extra));
        let mut output: Vec<f32> = (0..frames).map(|n| input(n)[0]).collect();
        let mut buffer: Vec<f32> = (0..change_at).flat_map(&input).collect();
        device.process(&ProcessContext::default(), &mut buffer);
        for (frame, value) in output.iter_mut().take(change_at).enumerate() {
            *value = buffer[frame * 2];
        }
        device.set_param(change_param, change_value);
        let mut rest: Vec<f32> = (change_at..frames).flat_map(&input).collect();
        device.process(&ProcessContext::default(), &mut rest);
        for (i, value) in output.iter_mut().skip(change_at).enumerate() {
            *value = rest[i * 2];
        }
        let max_step = |a: usize, b: usize| output[a..b].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let before = max_step(change_at - 1_000, change_at);
        let after = max_step(change_at + 1_000, change_at + 2_000);
        let during = max_step(change_at - 1, change_at + 1_000);
        let steady = before.max(after);
        assert!(
            during <= steady * 1.5,
            "{label}: click {during} against steady {steady} (before {before}, after {after})"
        );
    }
}

#[test]
fn high_quality_and_shaper_toggles_leave_the_dry_path_fixed() {
    let mut device = lion(&bypass(&[
        (param::ROUTING, 0.0),
        (param::MIX, 0.0),
        (param::STAGE1ON, 1.0),
        (param::STAGE1SHAPERON, 1.0),
        (param::STAGE1FILTERON, 0.0),
        (param::STAGE1SHAPERAMOUNT, 0.5),
        (param::HIQUALITY, 0.0),
    ]));
    let frames = 1_600usize;
    let input: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let s = (0.2 * (TAU * 700.0 * n as f64 / SR).sin()) as f32;
            [s, s]
        })
        .collect();
    let mut rendered = input.clone();
    device.process(&ProcessContext::default(), &mut rendered[..400 * 2]);
    device.set_param(param::HIQUALITY, 1.0);
    device.process(&ProcessContext::default(), &mut rendered[400 * 2..800 * 2]);
    device.set_param(param::STAGE1SHAPERON, 0.0);
    device.process(&ProcessContext::default(), &mut rendered[800 * 2..1_000 * 2]);
    device.set_param(param::STAGE1SHAPERON, 1.0);
    device.process(&ProcessContext::default(), &mut rendered[1_000 * 2..1_200 * 2]);
    device.set_param(param::STAGE1ON, 0.0);
    device.process(&ProcessContext::default(), &mut rendered[1_200 * 2..1_400 * 2]);
    device.set_param(param::STAGE1ON, 1.0);
    device.process(&ProcessContext::default(), &mut rendered[1_400 * 2..]);
    let latency = LATENCY as usize;
    for frame in latency..frames {
        let expected = input[(frame - latency) * 2];
        for side in 0..2 {
            let got = rendered[frame * 2 + side];
            assert!(
                (got - expected).abs() < 1e-6,
                "frame {frame} side {side}: dry output {got} is not input delayed by {latency}: {expected}"
            );
        }
    }
}

#[test]
fn bit_crusher_is_symmetric_continuous_and_uses_its_steps() {
    let raw = |w: f64, amount: f64| shapers::raw(2, w, amount, 0, 0.0, 0, w);
    for amount in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for w in [0.05, 0.2, 0.5, 0.8, 0.864, -0.05, -0.2, -0.5, -0.8, -0.864] {
            assert!((raw(w, amount) + raw(-w, amount)).abs() < 1e-9, "amount {amount} w {w}");
        }
        let edge = 0.865;
        for sign in [1.0, -1.0] {
            let inside = raw(sign * (edge - 1e-4), amount);
            let at = raw(sign * edge, amount);
            let beyond = raw(sign * (edge + 0.1), amount);
            assert!((inside - at).abs() < 1e-3, "continuous at range: amount {amount} sign {sign}: {inside} {at}");
            assert!((at - beyond).abs() < 1e-9, "clamped beyond range: {at} {beyond}");
        }
    }
    assert_eq!(raw(0.0, 0.5), 0.0, "exact zero stays silent");
    let distinct = |amount: f64| {
        let mut values: Vec<i64> = (-2_000..=2_000)
            .map(|i| raw(i as f64 * 0.9 / 2_000.0, amount))
            .filter(|value| value.abs() > 1e-9)
            .map(|value| (value * 1_000_000.0).round() as i64)
            .collect();
        values.sort_unstable();
        values.dedup();
        values.len()
    };
    assert_eq!(distinct(0.0), 2 * 7, "Amount 0 has seven steps per polarity");
    assert_eq!(distinct(1.0), 2 * 2, "Amount 1 has two steps per polarity");
}

#[test]
fn color_compensation_keeps_its_inverse_history_while_off() {
    let settings = |color: f64| bypass(&[(param::TONEAMOUNT, 1.0), (param::COLOR, color), (param::COMPAMOUNT, 0.0)]);
    let signal = tone(440.0, 0.2);
    let mut always = lion(&settings(1.0));
    let mut toggled = lion(&settings(0.0));
    let _ = render(&mut always, 2_000, &signal);
    let _ = render(&mut toggled, 2_000, &signal);
    assert_eq!(always.tone_low, toggled.tone_low, "inverse low shelf history");
    assert_eq!(always.tone_high, toggled.tone_high, "inverse high shelf history");
    assert_eq!(always.tone_comp, toggled.tone_comp, "compensating shelf state");
}

#[test]
fn missing_key_restores_internal_detection() {
    let settings = |sidechain: f64| {
        bypass(&[
            (param::OUTPUT, -24.0),
            (param::SIDECHAINON, sidechain),
            (param::SIDECHAINMIX, 1.0),
            (param::MODOUTPUTENV, 1.0),
        ])
    };
    let signal = tone(1_000.0, 0.5);
    let frames = 4_800;
    let mut keyed = lion(&settings(1.0));
    let with_sidechain = render(&mut keyed, frames, &signal);
    let mut unkeyed = lion(&settings(0.0));
    let without = render(&mut unkeyed, frames, &signal);
    for (a, b) in with_sidechain.iter().zip(&without) {
        assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6, "{a:?} vs {b:?}");
    }
}

#[test]
fn matrix_rate_targets_scale_synced_sources() {
    assert_eq!(synced_rate_scale(0.0), 1.0);
    assert!((synced_rate_scale(1.0) - 10.0).abs() < 1e-9);
    assert!((synced_rate_scale(-1.0) - 0.1).abs() < 1e-9);
    assert_eq!(synced_rate_scale(f64::NAN), 1.0);
    let transitions = |cell: f64| {
        let mut device = lion(&bypass(&[
            (param::LFO1RATEMODE, 1.0),
            (param::LFO1SYNCED, 0.0),
            (param::LFO1WAVE, 2.0),
            (param::LFO1SMOOTH, 0.0),
            (param::MODLFO1RATEENV, cell),
        ]));
        let mut previous = 0.0;
        let mut count = 0usize;
        let mut frame = 0usize;
        for tick in 0..600 {
            let mut buffer = Vec::with_capacity(16);
            for _ in 0..8 {
                let sample = (0.5 * (TAU * 500.0 * frame as f64 / SR).sin()) as f32;
                buffer.extend_from_slice(&[sample, sample]);
                frame += 1;
            }
            device.process(&ProcessContext::default(), &mut buffer);
            let value = device.lfo_value[0];
            if tick >= 50 && (value > 0.0) != (previous > 0.0) {
                count += 1;
            }
            previous = value;
        }
        count
    };
    let base = transitions(0.0);
    let modulated = transitions(1.0);
    assert!(base > 0, "the synced square should toggle: {base}");
    assert!(modulated > base * 2, "rate modulation in synced mode: {base} vs {modulated}");
}

#[test]
fn matrix_noise_rate_target_scales_synced_noise() {
    let changes = |cell: f64| {
        let mut device = lion(&bypass(&[
            (param::NOISERATEMODE, 1.0),
            (param::NOISESYNCED, 0.0),
            (param::NOISESIXTEENTH, 4.0),
            (param::NOISETYPE, 2.0),
            (param::NOISESMOOTH, 0.0),
            (param::MODNOISERATEENV, cell),
        ]));
        let mut previous = 0.0;
        let mut count = 0usize;
        let mut frame = 0usize;
        for tick in 0..600 {
            let mut buffer = Vec::with_capacity(16);
            for _ in 0..8 {
                let sample = (0.5 * (TAU * 500.0 * frame as f64 / SR).sin()) as f32;
                buffer.extend_from_slice(&[sample, sample]);
                frame += 1;
            }
            device.process(&ProcessContext::default(), &mut buffer);
            let value = device.noise_value;
            if tick >= 50 && value != previous {
                count += 1;
            }
            previous = value;
        }
        count
    };
    let base = changes(0.0);
    let modulated = changes(1.0);
    assert!(base > 0, "the held noise should change: {base}");
    assert!(modulated > base * 2, "noise rate modulation in synced mode: {base} vs {modulated}");
}

#[test]
fn synced_rate_modulation_works_in_both_directions_at_rate_endpoints() {
    let advance = |rate: f64, cell: f64| -> f64 {
        let mut device = lion(&bypass(&[
            (param::LFO1RATEMODE, 1.0),
            (param::LFO1SYNCED, 6.0),
            (param::LFO1RATE, rate),
            (param::LFO1SMOOTH, 0.0),
            (param::ENVRELEASE, 0.01),
            (param::MODLFO1RATEENV, cell),
        ]));
        let mut block = vec![0.0f32; 16];
        for tick in 0..1_000 {
            for k in 0..8 {
                let frame = tick * 8 + k;
                let sample = (0.5 * (TAU * 1_000.0 * frame as f64 / SR).sin()) as f32;
                block[k * 2] = sample;
                block[k * 2 + 1] = sample;
            }
            device.process(&ProcessContext::default(), &mut block);
        }
        device.lfo_phase[0]
    };
    let base_high = advance(10.0, 0.0);
    let faster = advance(10.0, 1.0);
    assert!(faster > base_high * 2.0, "positive modulation at Rate 10 should speed up: {faster} vs {base_high}");
    let base_low = advance(0.01, 0.0);
    let slower = advance(0.01, -1.0);
    assert!(slower < base_low * 0.5, "negative modulation at Rate 0.01 should slow down: {slower} vs {base_low}");
}

#[test]
fn slow_synced_smoothing_uses_the_full_time_constant() {
    let mut device = lion(&bypass(&[
        (param::LFO1RATEMODE, 1.0),
        (param::LFO1SYNCED, 6.0),
        (param::LFO1WAVE, 0.0),
        (param::LFO1SMOOTH, 1.0),
    ]));
    device.lfo_phase[0] = 0.25;
    let mut block = vec![0.0f32; 16];
    device.process(&ProcessContext { tempo: 1.0, ..ProcessContext::default() }, &mut block);
    let rate_hz = synced_rate_hz(synced_beats(1, 6, 0.0), 1.0);
    let phase = device.lfo_phase[0];
    let raw = lfo_wave(0, phase, 0.0);
    let dt = 8.0 / SR;
    let tau = 0.154 / rate_hz;
    let expected = raw * (1.0 - (-dt / tau).exp());
    assert!(
        (device.lfo_value[0] - expected).abs() < 1e-6,
        "smoothing used the wrong time constant: {} vs {expected} (rate {rate_hz}, tau {tau})",
        device.lfo_value[0]
    );
}

#[test]
fn huge_song_beats_leave_synced_sources_usable() {
    let settings = bypass(&[
        (param::LFO1RATEMODE, 1.0),
        (param::LFO1SYNCED, 0.0),
        (param::LFO1SMOOTH, 0.0),
        (param::NOISERATEMODE, 1.0),
        (param::NOISESYNCED, 0.0),
        (param::NOISESMOOTH, 0.0),
    ]);
    let mut device = lion(&settings);
    let mut block = vec![0.0f32; 16];
    device.process(&ProcessContext { tempo: 120.0, beat: 1e308, playing: true }, &mut block);
    assert!(device.lfo_phase[0].is_finite(), "LFO phase became non-finite: {}", device.lfo_phase[0]);
    assert!(device.noise_phase.is_finite(), "noise phase became non-finite: {}", device.noise_phase);
    let lfo_before = device.lfo_phase[0];
    let noise_before = device.noise_phase;
    device.process(&ProcessContext::default(), &mut block);
    assert!(device.lfo_phase[0].is_finite() && device.lfo_phase[0] > lfo_before);
    assert!(device.noise_phase.is_finite() && device.noise_phase > noise_before);
    assert!(device.lfo_value[0].is_finite() && device.noise_value.is_finite());
}

#[test]
fn synced_feedback_times_longer_than_two_seconds_keep_the_beat() {
    assert!((feedback_delay_seconds(1, 0.0182, 7, 33.0, 100.0) - 2.4).abs() < 1e-9);
    assert!((feedback_delay_seconds(3, 0.0182, 6, 33.0, 80.0) - 2.25).abs() < 1e-9);
    assert!((feedback_delay_seconds(1, 0.0182, 3, 33.0, 120.0) - 0.125).abs() < 1e-9);
    let mut device = lion(&bypass(&[
        (param::ROUTING, 6.0),
        (param::BLEND, 0.0),
        (param::FEEDBACKAMOUNT, 0.6),
        (param::FEEDBACKTIMEMODE, 1.0),
        (param::FEEDBACKSYNCED, 7.0),
        (param::FEEDBACKGATE, 0.0),
        (param::FEEDBACKINVERT, 0.0),
        (param::STAGE2ON, 0.0),
    ]));
    let delay = (2.4 * SR).round() as usize;
    let frames = delay + 2_000;
    let mut buffer = vec![0.0f32; frames * 2];
    buffer[0] = 0.2;
    buffer[1] = 0.2;
    device.process(&ProcessContext { tempo: 100.0, ..ProcessContext::default() }, &mut buffer);
    let output = buffer.as_chunks::<2>().0;
    let before = output[delay - 200..delay - 10].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    let echo = output[delay - 10..delay + 100].iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    assert!(before < 1e-4, "no sound before the 2.4 s echo: {before}");
    assert!(echo > 0.005, "echo at 2.4 s: {echo}");
}

#[test]
fn short_note_delays_use_sub_two_frame_reads() {
    let frames = feedback_read_frames(7.6445, 6, 16_000.0);
    assert!((frames - 1.6445).abs() < 1e-9, "short tap clamped late: {frames}");
    assert_eq!(feedback_read_frames(4.0, 6, 16_000.0), 1.0);
    let mut line = DelayLine::new(8);
    line.push(0.25);
    line.push(0.75);
    let sub_two = read_delay(&line, 1.6445);
    assert!((sub_two - line.read_linear(1.6445)).abs() < 1e-7, "sub-two frame read should interpolate linearly");
    let above_two = read_delay(&line, 2.5);
    assert!((above_two - line.read_hermite(2.5)).abs() < 1e-7);
}

#[test]
fn latency_is_reported_and_padded_for_bypass() {
    let mut device = lion(&bypass(&[]));
    assert_eq!(device.latency(), LATENCY);
    let output = render(&mut device, 20, |n| if n == 0 { [0.2, 0.2] } else { [0.0, 0.0] });
    let first = LATENCY as usize;
    assert!(output[..first].iter().all(|f| f[0].abs() < 1e-6 && f[1].abs() < 1e-6), "not silent before latency");
    assert!(output[first][0].abs() > 0.1, "impulse did not arrive after LATENCY: {:?}", output[first]);
    let mut quality = lion(&bypass(&[(param::STAGE1SHAPERON, 1.0), (param::HIQUALITY, 1.0)]));
    assert_eq!(quality.latency(), LATENCY);
    let out = render(&mut quality, 64, tone(1_000.0, 0.2));
    assert!(out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
}

#[test]
fn high_quality_loop_latency_keeps_feedback_and_delay_times_exact() {
    let delay_seconds = 0.02;
    let delay = (delay_seconds * SR).round() as usize;
    let frames = LATENCY as usize + delay + 400;
    let expected = LATENCY as usize + delay;
    for routing in 0..7 {
        for (s1, s2, s3) in [(true, true, true), (true, false, false), (false, true, true)] {
            let gap = |quality: f64| {
                let settings = bypass(&[
                    (param::ROUTING, routing as f64),
                    (param::HIQUALITY, quality),
                    (param::BLEND, 0.5),
                    (param::FEEDBACKAMOUNT, 0.5),
                    (param::FEEDBACKTIMEMODE, 0.0),
                    (param::FEEDBACKTIME, delay_seconds),
                    (param::FEEDBACKGATE, 0.0),
                    (param::FEEDBACKINVERT, 0.0),
                    (param::STAGE1ON, 1.0),
                    (param::STAGE2ON, 1.0),
                    (param::STAGE3ON, 1.0),
                    (param::STAGE1SHAPERON, if s1 { 1.0 } else { 0.0 }),
                    (param::STAGE2SHAPERON, if s2 { 1.0 } else { 0.0 }),
                    (param::STAGE3SHAPERON, if s3 { 1.0 } else { 0.0 }),
                    (param::STAGE1SHAPERTYPE, 1.0),
                    (param::STAGE2SHAPERTYPE, 1.0),
                    (param::STAGE3SHAPERTYPE, 1.0),
                    (param::STAGE1SHAPERAMOUNT, 0.0),
                    (param::STAGE2SHAPERAMOUNT, 0.0),
                    (param::STAGE3SHAPERAMOUNT, 0.0),
                    (param::STAGE1SHAPERLEVEL, 0.0),
                    (param::STAGE2SHAPERLEVEL, 0.0),
                    (param::STAGE3SHAPERLEVEL, 0.0),
                ]);
                let mut device = lion(&settings);
                let output = render(&mut device, frames, |n| if n == 0 { [0.05, 0.05] } else { [0.0, 0.0] });
                let peak_in = |at: usize| {
                    let start = at.saturating_sub(20);
                    let end = (at + 21).min(output.len());
                    let (peak_at, peak) = output[start..end]
                        .iter()
                        .enumerate()
                        .map(|(i, f)| (start + i, f[0].abs().max(f[1].abs())))
                        .fold((start, 0.0f32), |best, candidate| if candidate.1 > best.1 { candidate } else { best });
                    assert!(peak > 1e-4, "routing {routing} {s1}/{s2}/{s3} quality {quality}: no peak near {at}");
                    peak_at as i64
                };
                let direct = peak_in(LATENCY as usize);
                assert!(
                    (direct - i64::from(LATENCY)).abs() <= 3,
                    "routing {routing} {s1}/{s2}/{s3} quality {quality}: output arrived at {direct}, not near {LATENCY}"
                );
                let echo = peak_in(expected);
                echo - direct
            };
            let plain = gap(0.0);
            let high = gap(1.0);
            assert!(
                (plain - delay as i64).abs() <= 1,
                "routing {routing} {s1}/{s2}/{s3}: echo spacing {plain}, chosen {delay}"
            );
            assert!(
                (high - plain).abs() <= 2,
                "routing {routing} {s1}/{s2}/{s3}: High Quality echo spacing {high} against {plain} (chosen {delay})"
            );
        }
    }
}
#[test]
fn shaper_level_applies_with_the_shaper_bypassed() {
    let level = |db: f64| {
        let mut device = lion(&bypass(&[
            (param::STAGE1SHAPERON, 0.0),
            (param::STAGE1FILTERON, 0.0),
            (param::STAGE1SHAPERLEVEL, db),
        ]));
        let out = warm_and_measure(&mut device, 1_000.0, 0.05, 0.2);
        level_db(&out)
    };
    let gain = level(6.0) - level(0.0);
    assert!((gain - 6.0).abs() < 0.1, "bypassed shaper lost its stage level: {gain} dB");
}

#[test]
fn synced_sources_follow_song_beat_and_carry_phase_when_stopped() {
    let settings = bypass(&[
        (param::LFO1RATEMODE, 1.0),
        (param::LFO1SYNCED, 6.0),
        (param::LFO1WAVE, 0.0),
        (param::LFO1SMOOTH, 0.0),
        (param::NOISERATEMODE, 1.0),
        (param::NOISESYNCED, 6.0),
        (param::NOISESMOOTH, 0.0),
        (param::NOISETYPE, 2.0),
    ]);
    let play = |beat: f64| {
        let mut device = lion(&settings);
        let mut block = vec![0.0f32; 16];
        device.process(&ProcessContext { tempo: 120.0, beat, playing: true }, &mut block);
        (device.lfo_value[0], device.noise_value, device)
    };
    let (at_one, noise_one, mut device) = play(1.0);
    let expected = lfo_wave(0, 0.25, 0.0);
    assert!((at_one - expected).abs() < 1e-6, "beat 1 of a 4-beat cycle: {at_one} vs {expected}");
    let (at_zero, _, _) = play(0.0);
    assert!(at_zero.abs() < 1e-6, "beat 0 should be the start of the cycle: {at_zero}");
    let (_, noise_four, _) = play(4.0);
    assert_ne!(noise_one, noise_four, "noise should follow the song position too");

    let phase_after_song = device.lfo_phase[0];
    let mut stopped = vec![0.0f32; 16];
    device.process(&ProcessContext::default(), &mut stopped);
    let base_hz = synced_rate_hz(synced_beats(1, 6, 0.0), 120.0);
    let expected_phase = phase_after_song + base_hz * 8.0 / SR;
    assert!(
        (device.lfo_phase[0] - expected_phase).abs() < 1e-9,
        "stopped synced LFO should carry on from its song phase: {} vs {expected_phase}",
        device.lfo_phase[0]
    );
}

#[test]
fn song_locked_modulation_does_not_depend_on_block_size() {
    let settings = bypass(&[
        (param::LFO1RATEMODE, 1.0),
        (param::LFO1SYNCED, 0.0),
        (param::LFO1WAVE, 3.0),
        (param::LFO1SMOOTH, 0.0),
        (param::OUTPUT, -24.0),
        (param::MODOUTPUTLFO1, 0.5),
    ]);
    let frames = 2_000;
    let beats_per_frame = 120.0 / 60.0 / SR;
    let input: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let s = 0.2 * (TAU * 300.0 * n as f64 / SR).sin();
            [s as f32, s as f32]
        })
        .collect();
    let context = |start: usize| ProcessContext { tempo: 120.0, beat: start as f64 * beats_per_frame, playing: true };
    let mut whole = lion(&settings);
    let mut all = input.clone();
    whole.process(&context(0), &mut all);
    let mut split = lion(&settings);
    let mut pieces = input;
    let mut start = 0usize;
    let sizes = [1usize, 7, 64, 333, 1024];
    let mut which = 0usize;
    while start < frames {
        let len = sizes[which % sizes.len()].min(frames - start);
        split.process(&context(start), &mut pieces[start * 2..(start + len) * 2]);
        start += len;
        which += 1;
    }
    for (a, b) in all.iter().zip(&pieces) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }
}

#[test]
fn synced_rate_modulation_changes_phase_smoothly() {
    let check = |settings: &[(usize, f64)], phase: fn(&Lion) -> f64| -> f64 {
        let mut device = lion(settings);
        let mut previous = phase(&device);
        let mut largest = 0.0f64;
        let mut moved = 0.0f64;
        let mut block = vec![0.0f32; 16];
        let start = device.frame;
        for tick in 0..12_000 {
            let frame0 = start as usize + tick * 8;
            for k in 0..8 {
                let frame = frame0 + k;
                let sample =
                    if (frame / 480) % 2 == 0 { (0.5 * (TAU * 1_000.0 * frame as f64 / SR).sin()) as f32 } else { 0.0 };
                block[k * 2] = sample;
                block[k * 2 + 1] = sample;
            }
            let beat = frame0 as f64 * 120.0 / 60.0 / SR;
            device.process(&ProcessContext { tempo: 120.0, beat, playing: true }, &mut block);
            let now = phase(&device);
            let delta = (now - previous).rem_euclid(1.0);
            largest = largest.max(delta);
            moved += delta;
            previous = now;
        }
        assert!(moved > 1.0, "the source should keep moving: {moved} cycles");
        largest
    };
    let lfo_settings = bypass(&[
        (param::LFO1RATEMODE, 1.0),
        (param::LFO1SYNCED, 0.0),
        (param::LFO1WAVE, 0.0),
        (param::LFO1SMOOTH, 0.0),
        (param::ENVRELEASE, 0.01),
        (param::MODLFO1RATEENV, 1.0),
    ]);
    let lfo_step = check(&lfo_settings, |device| device.lfo_phase[0]);
    assert!(lfo_step < 0.08, "synced LFO phase jumped: {lfo_step} cycles in one tick");
    let noise_settings = bypass(&[
        (param::NOISERATEMODE, 1.0),
        (param::NOISESYNCED, 0.0),
        (param::NOISESMOOTH, 0.0),
        (param::NOISETYPE, 0.0),
        (param::ENVRELEASE, 0.01),
        (param::MODNOISERATEENV, 1.0),
    ]);
    let noise_step = check(&noise_settings, |device| device.noise_phase);
    assert!(noise_step < 0.08, "synced noise phase jumped: {noise_step} cycles in one tick");
}
