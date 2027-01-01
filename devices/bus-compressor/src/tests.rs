// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 48_000.0;

fn bus(settings: &[(usize, f64)]) -> BusCompressor {
    let mut c = BusCompressor::new();
    for &(index, value) in settings {
        c.set_param(index, value);
    }
    c.reset();
    c
}

/// `frames` frames of a sine at `hz` and linear peak `level` on both sides.
fn sine_both(hz: f64, level: f64, frames: usize, sample_rate: f64) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let v = ((std::f64::consts::TAU * hz * n as f64 / sample_rate).sin() * level) as f32;
            [v, v]
        })
        .collect()
}

fn peak(signal: &[f32], from_frame: usize) -> f64 {
    signal
        .as_chunks::<2>()
        .0
        .iter()
        .skip(from_frame)
        .fold(0.0, |m, [l, r]| m.max(f64::from(l.abs())).max(f64::from(r.abs())))
}

fn rms(signal: &[f32], from_frame: usize) -> f64 {
    let frames = signal.as_chunks::<2>().0;
    let part = frames.get(from_frame..).unwrap_or_default();
    if part.is_empty() {
        return 0.0;
    }
    let sum: f64 = part.iter().map(|[l, r]| f64::from(*l).powi(2) + f64::from(*r).powi(2)).sum();
    (sum / (2.0 * part.len() as f64)).sqrt()
}

fn db(gain: f64) -> f64 {
    20.0 * gain.log10()
}

suhina_device_api::conformance_test!(BusCompressor::with_rate);

#[test]
fn defaults_leave_a_quiet_signal_alone() {
    let input = sine_both(440.0, 0.01, 4_800, SR);
    let mut output = input.clone();
    let mut c = bus(&[]);
    c.process(&ProcessContext::default(), &mut output);
    let worst = input.iter().zip(&output).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-6, "{worst}");
    assert_eq!(c.gain_reduction_db(), 0.0);
}

#[test]
fn static_curves_match_the_measured_points() {
    // Measured gain in dB of the 1 kHz staircase at -12, -6 and 0 dBFS, threshold -20 dB.
    let cases = [
        (0.0, 0.0, [-8.02, -11.44, -15.26]), // ratio 2
        (1.0, 0.0, [-5.41, -9.77, -14.35]),  // ratio 4
        (2.0, 0.0, [-3.88, -9.25, -14.68]),  // ratio 10
    ];
    for (ratio, attack, expected) in cases {
        for (i, level_db) in [-12.0, -6.0, 0.0].into_iter().enumerate() {
            let mut c = bus(&[
                (param::THRESHOLD, -20.0),
                (param::RATIO, ratio),
                (param::ATTACK, attack),
                (param::RELEASE, 0.0),
            ]);
            let mut s = sine_both(1_000.0, db_to_gain_f64(level_db), 24_000, SR);
            let before = rms(&s, 0);
            c.process(&ProcessContext::default(), &mut s);
            let gain = db(rms(&s, 12_000) / before);
            assert!(
                (gain - expected[i]).abs() < 0.5,
                "ratio {ratio}, {level_db} dBFS: measured {expected:?}, got {gain:.2}"
            );
        }
    }
}

#[test]
fn slow_attack_lowers_the_steady_reduction_as_measured() {
    for (attack, expected) in [(4.0, -8.70), (5.0, -7.61), (6.0, -5.76)] {
        let mut c =
            bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, attack), (param::RELEASE, 0.0)]);
        let mut s = sine_both(1_000.0, db_to_gain_f64(-6.0), SR as usize, SR);
        let before = rms(&s, 0);
        c.process(&ProcessContext::default(), &mut s);
        let gain = db(rms(&s, SR as usize / 2) / before);
        assert!((gain - expected).abs() < 0.5, "attack {attack}: measured {expected}, got {gain:.2}");
    }
}

#[test]
fn attack_and_release_run_at_the_measured_times() {
    // Attack 10 ms, threshold -20, ratio 4: the measured 63 % time is 9.7 ms at -6 dBFS.
    let attack = 5.0;
    let mut c = bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, attack), (param::RELEASE, 0.0)]);
    let mut warm = sine_both(1_000.0, db_to_gain_f64(-30.0), 4_800, SR);
    c.process(&ProcessContext::default(), &mut warm);
    let mut s = sine_both(1_000.0, db_to_gain_f64(-6.0), 48_000, SR);
    let before = rms(&s, 0);
    // Compare gain after 9.7 ms with 63 % of the settled reduction.
    let mut first = s[..(0.0097 * SR) as usize * 2].to_vec();
    c.process(&ProcessContext::default(), &mut first);
    let early = db(rms(&first, (0.0085 * SR) as usize) / before);
    let mut rest = s.split_off((0.0097 * SR) as usize * 2);
    c.process(&ProcessContext::default(), &mut rest);
    let settled = db(rms(&rest, rest.as_chunks::<2>().0.len().saturating_sub(480)) / before);
    assert!(settled < -5.0, "{settled}");
    assert!((early / settled - 0.63).abs() < 0.18, "early {early}, settled {settled}");

    // Fixed release 0.1 s has a time constant of 80 ms: after 80 ms, 37 % of the reduction is left.
    let mut r = bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)]);
    let mut loud = sine_both(1_000.0, db_to_gain_f64(-6.0), 24_000, SR);
    r.process(&ProcessContext::default(), &mut loud);
    let full = r.gain_reduction_db();
    let mut quiet = sine_both(1_000.0, db_to_gain_f64(-30.0), (0.08 * SR) as usize, SR);
    r.process(&ProcessContext::default(), &mut quiet);
    let fraction = r.gain_reduction_db() / full;
    assert!((fraction - (-1.0f64).exp()).abs() < 0.04, "fraction {fraction}");
}

#[test]
fn auto_release_has_a_fast_and_a_slow_part() {
    let mut c = bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, 0.0), (param::RELEASE, 6.0)]);
    let mut burst = sine_both(1_000.0, db_to_gain_f64(-6.0), SR as usize, SR);
    c.process(&ProcessContext::default(), &mut burst);
    let full = c.gain_reduction_db();
    assert!((full - 9.8).abs() < 0.5, "full {full}");
    let mut quiet = sine_both(1_000.0, db_to_gain_f64(-30.0), (0.5 * SR) as usize, SR);
    c.process(&ProcessContext::default(), &mut quiet);
    let at_half_second = c.gain_reduction_db();
    assert!((at_half_second - 7.6).abs() < 0.7, "at 0.5 s {at_half_second}");
    assert!(at_half_second > 5.0 && at_half_second < full - 1.0);
}

#[test]
fn range_limits_the_reduction_and_zero_is_bypass() {
    let input = sine_both(1_000.0, db_to_gain_f64(-6.0), 24_000, SR);
    let mut bypass = input.clone();
    bus(&[
        (param::THRESHOLD, -30.0),
        (param::RATIO, 2.0),
        (param::ATTACK, 0.0),
        (param::RELEASE, 0.0),
        (param::RANGE, 0.0),
    ])
    .process(&ProcessContext::default(), &mut bypass);
    assert_eq!(input, bypass, "Range 0 is no compression");
    let reduction = |range: f64| {
        let mut c = bus(&[
            (param::THRESHOLD, -30.0),
            (param::RATIO, 2.0),
            (param::ATTACK, 0.0),
            (param::RELEASE, 0.0),
            (param::RANGE, range),
        ]);
        let mut s = input.clone();
        c.process(&ProcessContext::default(), &mut s);
        c.gain_reduction_db()
    };
    let unlimited = reduction(70.0);
    let limited = reduction(15.0);
    assert!(unlimited > 17.0, "{unlimited}");
    assert!(limited <= 15.0 && limited > 13.5, "{limited}");
    let small = reduction(6.0);
    assert!(small <= 6.0 && small > 4.5, "{small}");
}

#[test]
fn makeup_is_exact_and_feeds_the_soft_clip() {
    let input = sine_both(1_000.0, 0.2, 4_800, SR);
    let mut output = input.clone();
    bus(&[(param::THRESHOLD, 0.0), (param::MAKEUP, 6.0)]).process(&ProcessContext::default(), &mut output);
    let gain = db_to_gain_f64(6.0);
    let worst =
        input.iter().zip(&output).map(|(a, b)| (f64::from(*b) - f64::from(*a) * gain).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-4, "{worst}");

    // Soft clip on: 0 dBFS into the clipper comes out with the -0.5 dB ceiling on peaks.
    let hot = sine_both(1_000.0, db_to_gain_f64(-10.0), 48_000, SR);
    let mut clipped = hot.clone();
    bus(&[(param::THRESHOLD, 0.0), (param::MAKEUP, 12.0), (param::SOFT_CLIP, 1.0)])
        .process(&ProcessContext::default(), &mut clipped);
    let out_peak = peak(&clipped, 24_000);
    let ceiling = 10.0f64.powf(-0.5 / 20.0);
    assert!(out_peak <= ceiling + 1e-5, "{out_peak} > {ceiling}");
    assert!(out_peak > ceiling * 0.99, "{out_peak}");

    // Below the knee the soft clip is transparent.
    let quiet = sine_both(1_000.0, 0.1, 4_800, SR);
    let mut passed = quiet.clone();
    bus(&[(param::THRESHOLD, 0.0), (param::SOFT_CLIP, 1.0)]).process(&ProcessContext::default(), &mut passed);
    let worst = quiet.iter().zip(&passed).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "{worst}");
}

#[test]
fn dry_wet_is_a_linear_mix_with_the_dry_signal() {
    let input = sine_both(1_000.0, db_to_gain_f64(-6.0), 24_000, SR);
    let mut dry_out = input.clone();
    let settings = [(param::THRESHOLD, -30.0), (param::RATIO, 2.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)];
    bus(&settings.iter().copied().chain([(param::MIX, 0.0)]).collect::<Vec<_>>())
        .process(&ProcessContext::default(), &mut dry_out);
    assert_eq!(input, dry_out, "Dry/Wet 0 is the dry signal exactly");
    let mut wet = input.clone();
    bus(&settings.iter().copied().chain([(param::MIX, 1.0)]).collect::<Vec<_>>())
        .process(&ProcessContext::default(), &mut wet);
    let mut half = input.clone();
    bus(&settings.iter().copied().chain([(param::MIX, 0.5)]).collect::<Vec<_>>())
        .process(&ProcessContext::default(), &mut half);
    for ((h, i), w) in half.iter().zip(&input).zip(&wet) {
        assert!((f64::from(*h) - (0.5 * f64::from(*i) + 0.5 * f64::from(*w))).abs() < 1e-5);
    }
}

#[test]
fn a_loud_key_ducks_and_a_silent_key_does_not() {
    let settings = [(param::THRESHOLD, -30.0), (param::RATIO, 2.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)];
    let quiet = sine_both(220.0, 0.01, 9_600, SR);
    let loud = sine_both(60.0, 0.9, 9_600, SR);
    let mut own = quiet.clone();
    bus(&settings).process(&ProcessContext::default(), &mut own);
    let mut ducked = quiet.clone();
    bus(&settings).process_keyed(&ProcessContext::default(), &loud, &mut ducked);
    let p = |s: &[f32]| peak(s, 4_800);
    assert!(p(&ducked) < p(&own) * 0.5, "ducked {} vs own {}", p(&ducked), p(&own));

    let mut silent = quiet.clone();
    let silence = vec![0.0f32; quiet.len()];
    bus(&settings).process_keyed(&ProcessContext::default(), &silence, &mut silent);
    assert!(p(&silent) > p(&own) * 0.99, "silent key should not reduce: {} vs {}", p(&silent), p(&own));

    let mut short = quiet.clone();
    bus(&settings).process_keyed(&ProcessContext::default(), &loud[..100], &mut short);
}

#[test]
fn sidechain_mix_is_equal_power_and_gain_moves_the_key() {
    let input = sine_both(1_000.0, db_to_gain_f64(-12.0), 24_000, SR);
    let silent_key = vec![0.0f32; input.len()];
    let reduction = |settings: &[(usize, f64)], key: Option<&[f32]>| {
        let base = [(param::THRESHOLD, -30.0), (param::RATIO, 2.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)];
        let mut c = bus(&base.iter().copied().chain(settings.iter().copied()).collect::<Vec<_>>());
        let mut s = input.clone();
        match key {
            Some(k) => c.process_keyed(&ProcessContext::default(), k, &mut s),
            None => c.process(&ProcessContext::default(), &mut s),
        }
        c.gain_reduction_db()
    };
    let own = reduction(&[], None);
    let keyed_silent = reduction(&[(param::SIDECHAIN_MIX, 0.5)], Some(&silent_key));
    let keyed_full = reduction(&[(param::SIDECHAIN_MIX, 1.0)], Some(&silent_key));
    // Half of the own signal in equal power is 3 dB down, so the reduction is less.
    assert!(keyed_silent < own - 1.5 && keyed_silent > own - 4.5, "own {own}, half {keyed_silent}");
    assert!(keyed_full < 0.5, "a silent key at 100 % leaves nothing to detect: {keyed_full}");

    let loud_key = sine_both(1_000.0, 0.5, input.len(), SR);
    let at_0 = reduction(&[(param::SIDECHAIN_MIX, 1.0), (param::SIDECHAIN_GAIN, 0.0)], Some(&loud_key));
    let at_12 = reduction(&[(param::SIDECHAIN_MIX, 1.0), (param::SIDECHAIN_GAIN, 12.0)], Some(&loud_key));
    assert!(at_12 > at_0 + 3.0, "gain +12: {at_0} -> {at_12}");
}

#[test]
fn listen_plays_the_sidechain_signal_and_its_eq() {
    let input = sine_both(1_000.0, 0.25, 48_000, SR);
    let key = sine_both(440.0, 0.2, 48_000, SR);
    let mut output = input.clone();
    bus(&[(param::SIDECHAIN_LISTEN, 1.0), (param::SIDECHAIN_MIX, 1.0)]).process_keyed(
        &ProcessContext::default(),
        &key,
        &mut output,
    );
    let worst = output.iter().zip(&key).skip(2_000 * 2).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "listen should pass the key: {worst}");

    let level = |eq_type: f64, freq: f64, gain: f64, hz: f64| {
        let mut c = bus(&[
            (param::SIDECHAIN_LISTEN, 1.0),
            (param::SIDECHAIN_MIX, 0.0),
            (param::SIDECHAIN_EQ, 1.0),
            (param::SIDECHAIN_EQ_TYPE, eq_type),
            (param::SIDECHAIN_EQ_FREQ, freq),
            (param::SIDECHAIN_EQ_GAIN, gain),
            (param::SIDECHAIN_EQ_Q, 2.0),
        ]);
        let mut s = sine_both(hz, 0.5, 24_000, SR);
        c.process(&ProcessContext::default(), &mut s);
        db(rms(&s, 12_000) / rms(&sine_both(hz, 0.5, 24_000, SR), 0))
    };
    // High pass at 1 kHz and low pass at 1 kHz both cut the corner by 3 dB (Q = 0.71 default).
    let hp_low = level(5.0, 1_000.0, 0.0, 100.0);
    let hp_high = level(5.0, 1_000.0, 0.0, 5_000.0);
    assert!(hp_low < -15.0 && hp_high.abs() < 0.8, "HP {hp_low} {hp_high}");
    let lp_low = level(3.0, 1_000.0, 0.0, 100.0);
    let lp_high = level(3.0, 1_000.0, 0.0, 5_000.0);
    assert!(lp_low.abs() < 0.8 && lp_high < -15.0, "LP {lp_low} {lp_high}");
    let band = level(1.0, 1_000.0, 12.0, 1_000.0);
    assert!((band - 12.0).abs() < 1.5, "Bell boost {band}");
}

#[test]
fn the_channels_are_linked_and_the_louder_one_drives() {
    let frames = 24_000;
    let mut s = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let t = n as f64 / SR;
        let loud = (std::f64::consts::TAU * 1_000.0 * t).sin() * db_to_gain_f64(-6.0);
        let quiet = (std::f64::consts::TAU * 1_000.0 * t).sin() * db_to_gain_f64(-18.0);
        s.push(quiet as f32);
        s.push(loud as f32);
    }
    let mut out = s.clone();
    bus(&[(param::THRESHOLD, -24.0), (param::RATIO, 2.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)])
        .process(&ProcessContext::default(), &mut out);
    let ratio = |signal: &[f32], from: usize| {
        let mut l = 0.0f64;
        let mut r = 0.0f64;
        for [left, right] in signal.as_chunks::<2>().0.iter().skip(from) {
            l = l.max(f64::from(left.abs()));
            r = r.max(f64::from(right.abs()));
        }
        l / r
    };
    // Both sides get the same gain, so the 12 dB difference stays 12 dB and both fall.
    let before = ratio(&s, 12_000);
    let after = ratio(&out, 12_000);
    assert!((after / before - 1.0).abs() < 0.01, "{before} -> {after}");
    let level = |signal: &[f32]| peak(signal, 12_000);
    assert!(level(&out) < level(&s) * 0.5, "loud side {} -> {}", level(&s), level(&out));
}

#[test]
fn oversampling_reports_latency_and_suppresses_clip_aliasing() {
    assert_eq!(bus(&[]).latency(), 0);
    let mut c = bus(&[(param::THRESHOLD, 0.0), (param::RANGE, 0.0), (param::OVERSAMPLE, 1.0), (param::MIX, 1.0)]);
    assert_eq!(c.latency(), StereoOversampler2x::LATENCY);
    let mut impulse = vec![0.0f32; 200];
    impulse[0] = 0.5;
    impulse[1] = 0.5;
    c.process(&ProcessContext::default(), &mut impulse);
    let first = impulse.as_chunks::<2>().0.iter().position(|[l, _]| l.abs() > 0.1).unwrap_or(usize::MAX);
    assert_eq!(first, StereoOversampler2x::LATENCY as usize);

    let alias_db = |oversample: f64| {
        let mut c = bus(&[
            (param::THRESHOLD, 0.0),
            (param::RANGE, 0.0),
            (param::MAKEUP, 12.0),
            (param::SOFT_CLIP, 1.0),
            (param::OVERSAMPLE, oversample),
            (param::MIX, 1.0),
        ]);
        let mut s = sine_both(10_000.0, db_to_gain_f64(-6.0), 48_000, SR);
        c.process(&ProcessContext::default(), &mut s);
        let skip = (StereoOversampler2x::LATENCY as usize + 100) * 2;
        let part: Vec<f64> = s.as_chunks::<2>().0.iter().skip(skip / 2).map(|[left, _]| f64::from(*left)).collect();
        let n = part.len();
        let (mut re, mut im) = (0.0, 0.0);
        // 3rd harmonic of 10 kHz is 30 kHz, which folds to 18 kHz at 48 kHz.
        for (i, x) in part.iter().enumerate() {
            let w = std::f64::consts::TAU * 18_000.0 * i as f64 / SR;
            re += x * w.cos();
            im += x * w.sin();
        }
        db(2.0 * re.hypot(im) / n as f64)
    };
    let off = alias_db(0.0);
    let on = alias_db(1.0);
    assert!(off - on > 20.0, "alias {off} dB off, {on} dB on");
}

#[test]
fn the_same_signal_gives_the_same_output_in_any_block_size() {
    let input = sine_both(997.0, db_to_gain_f64(-3.0), 9_600, SR);
    let settings = [
        (param::THRESHOLD, -24.0),
        (param::RATIO, 1.0),
        (param::ATTACK, 4.0),
        (param::RELEASE, 2.0),
        (param::SOFT_CLIP, 1.0),
        (param::MAKEUP, 6.0),
        (param::MIX, 0.8),
    ];
    let mut one = input.clone();
    bus(&settings).process(&ProcessContext::default(), &mut one);
    for block in [64usize, 256, 1024] {
        let mut product = input.clone();
        let mut c = bus(&settings);
        for chunk in product.chunks_mut(block * 2) {
            c.process(&ProcessContext::default(), chunk);
        }
        let worst = one.iter().zip(&product).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "block {block}: {worst}");
    }
    let mut levels = Vec::new();
    for rate in [44_100.0, 96_000.0] {
        let frames = (0.4 * rate) as usize;
        let input = sine_both(1_000.0, 0.3, frames, rate);
        let mut output = input.clone();
        let mut c = bus(&settings);
        c.prepare(rate).unwrap();
        c.process(&ProcessContext::default(), &mut output);
        let gain = db(rms(&output, (0.2 * rate) as usize) / rms(&input, 0));
        assert!(gain.is_finite(), "{rate}: {gain}");
        levels.push(gain);
    }
    assert!((levels[0] - levels[1]).abs() < 0.5, "steady gain at 44.1 against 96 kHz: {levels:?}");
}

#[test]
fn readouts_follow_reduction_and_clip() {
    let mut c = bus(&[]);
    let idle = c.readouts().unwrap();
    assert_eq!(idle[readout::REDUCTION], 0.0);
    assert_eq!(idle[readout::CLIP], 0.0);
    let mut loud = sine_both(1_000.0, 1.0, 4_800, SR);
    c.set_param(param::THRESHOLD, -30.0);
    c.set_param(param::RATIO, 2.0);
    c.set_param(param::ATTACK, 0.0);
    c.set_param(param::MAKEUP, 15.0);
    c.process(&ProcessContext::default(), &mut loud);
    let r = c.readouts().unwrap();
    assert!(r[readout::REDUCTION] > 10.0, "reduction {}", r[readout::REDUCTION]);
    assert_eq!(r[readout::CLIP], 1.0);

    // A reset clears both.
    c.reset();
    let idle = c.readouts().unwrap();
    assert_eq!(idle[readout::REDUCTION], 0.0);
    assert_eq!(idle[readout::CLIP], 0.0);
    assert_eq!(c.gain_reduction_db(), 0.0);
}

#[test]
fn silence_in_silence_out_and_hostile_inputs_stay_finite() {
    let mut c = bus(&[]);
    let mut silence = vec![0.0f32; 4_800];
    c.process(&ProcessContext::default(), &mut silence);
    assert!(silence.iter().all(|&v| v == 0.0));
    let hostile = test_signal(4_096);
    let mut c = bus(&[
        (param::THRESHOLD, -40.0),
        (param::RATIO, 2.0),
        (param::ATTACK, 0.0),
        (param::SOFT_CLIP, 1.0),
        (param::OVERSAMPLE, 1.0),
    ]);
    let mut signal = hostile;
    c.process(&ProcessContext::default(), &mut signal);
    assert!(signal.iter().all(|v| v.is_finite()));
}

#[test]
fn non_finite_inputs_and_keys_stay_finite_and_do_not_poison_the_detector() {
    let threshold = [(param::THRESHOLD, -40.0), (param::RATIO, 2.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)];
    for oversample in [0.0, 1.0] {
        let settings: Vec<_> = threshold.iter().copied().chain([(param::OVERSAMPLE, oversample)]).collect();
        let mut c = bus(&settings);
        let mut hostile = vec![f32::NAN, 0.0, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -f32::MAX, 0.5, f32::NAN];
        c.process(&ProcessContext::default(), &mut hostile);
        assert!(hostile.iter().all(|v| v.is_finite()), "oversample {oversample}: {hostile:?}");
        let mut tone = sine_both(1_000.0, 0.9, 2_400, SR);
        c.process(&ProcessContext::default(), &mut tone);
        assert!(c.gain_reduction_db() > 5.0, "oversample {oversample}: reduction {}", c.gain_reduction_db());
    }
    for mix in [0.0, 1.0] {
        let settings: Vec<_> =
            threshold.iter().copied().chain([(param::SIDECHAIN_MIX, mix), (param::SIDECHAIN_GAIN, 0.0)]).collect();
        let mut c = bus(&settings);
        let mut hostile_key = vec![f32::NAN; 16];
        hostile_key[1] = f32::INFINITY;
        let mut own = vec![0.5f32; 16];
        c.process_keyed(&ProcessContext::default(), &hostile_key, &mut own);
        assert!(own.iter().all(|v| v.is_finite()), "mix {mix}: {own:?}");
        let mut tone = sine_both(1_000.0, 0.9, 2_400, SR);
        let quiet = vec![0.0f32; 0];
        if mix >= 1.0 {
            c.process_keyed(&ProcessContext::default(), &sine_both(1_000.0, 0.9, 2_400, SR), &mut tone);
        } else {
            c.process_keyed(&ProcessContext::default(), &quiet, &mut tone);
        }
        assert!(c.gain_reduction_db() > 5.0, "mix {mix}: reduction {}", c.gain_reduction_db());
    }
    let mut c = bus(&[(param::SIDECHAIN_LISTEN, 1.0), (param::SIDECHAIN_MIX, 1.0)]);
    let mut listen = vec![f32::NAN, f32::INFINITY, 0.5, 0.5];
    let key = vec![f32::INFINITY, f32::NAN, 0.5, 0.5];
    c.process_keyed(&ProcessContext::default(), &key, &mut listen);
    assert!(listen.iter().all(|v| v.is_finite()), "listen: {listen:?}");
    let mut hot = bus(&[(param::MAKEUP, 20.0), (param::MIX, 0.5)]);
    let mut huge = vec![f32::MAX; 64];
    hot.process(&ProcessContext::default(), &mut huge);
    assert!(huge.iter().all(|v| v.is_finite()), "huge finite input: {:?}", &huge[..4]);
}

#[test]
fn an_impulse_takes_the_measured_rounding() {
    // A single -6 dBFS sample through the default and stepped settings, measured on the
    // reference at 44.1 kHz: the attack slew cap rounds the sample to at most about 0.9 dB.
    let sr = 44_100.0;
    let input_peak = db_to_gain_f64(-6.0);
    let tap = |settings: &[(usize, f64)]| {
        let mut c = BusCompressor::new();
        c.prepare(sr).unwrap();
        for (index, value) in
            [(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)]
                .into_iter()
                .chain(settings.iter().copied())
        {
            c.set_param(index, value);
        }
        c.reset();
        let mut s = vec![0.0f32; 16];
        s[0] = input_peak as f32;
        s[1] = input_peak as f32;
        c.process(&ProcessContext::default(), &mut s);
        db(f64::from(s[0]) / input_peak)
    };
    type TapCase<'a> = (&'a str, &'a [(usize, f64)], f64);
    let cases: &[TapCase] = &[
        ("default", &[], -0.736),
        ("2:1", &[(param::RATIO, 0.0)], -0.363),
        ("10:1", &[(param::RATIO, 2.0)], -0.898),
        ("threshold -10", &[(param::THRESHOLD, -10.0)], -0.107),
        ("Range 15", &[(param::THRESHOLD, -30.0), (param::RATIO, 2.0), (param::RANGE, 15.0)], -0.169),
    ];
    for (name, settings, expected) in cases {
        let got = tap(settings);
        assert!((got - expected).abs() < 0.5, "{name}: measured {expected}, got {got:.3}");
    }
}

#[test]
fn a_lower_range_slows_the_attack() {
    // Measured: the Range 15 dB case takes longer to attack than the open Range.
    let measure = |range: f64| {
        let mut c = bus(&[
            (param::THRESHOLD, -30.0),
            (param::RATIO, 2.0),
            (param::ATTACK, 0.0),
            (param::RELEASE, 0.0),
            (param::RANGE, range),
        ]);
        let mut s = sine_both(1_000.0, db_to_gain_f64(-6.0), (0.03 * SR) as usize, SR);
        c.process(&ProcessContext::default(), &mut s);
        c.gain_reduction_db()
    };
    let open = measure(70.0);
    let low = measure(15.0);
    assert!(low < open - 0.3, "Range 15 should reduce and attack slower: {low} against {open}");
}

#[test]
fn changing_release_between_fixed_and_auto_keeps_the_reduction() {
    let mut fixed = bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)]);
    let mut loud = sine_both(1_000.0, db_to_gain_f64(-6.0), 24_000, SR);
    fixed.process(&ProcessContext::default(), &mut loud);
    let before = fixed.gain_reduction_db();
    assert!(before > 5.0, "{before}");
    fixed.set_param(param::RELEASE, 6.0);
    assert!((fixed.gain_reduction_db() - before).abs() < 1e-9, "{before} -> {}", fixed.gain_reduction_db());
    let mut one = vec![0.0f32; 2];
    fixed.process(&ProcessContext::default(), &mut one);
    assert!((fixed.gain_reduction_db() - before).abs() < 0.5, "Auto jumped: {before} -> {}", fixed.gain_reduction_db());

    let mut auto = bus(&[(param::THRESHOLD, -20.0), (param::RATIO, 1.0), (param::ATTACK, 0.0), (param::RELEASE, 6.0)]);
    let mut loud = sine_both(1_000.0, db_to_gain_f64(-6.0), 24_000, SR);
    auto.process(&ProcessContext::default(), &mut loud);
    let before = auto.gain_reduction_db();
    assert!(before > 5.0, "{before}");
    auto.set_param(param::RELEASE, 0.0);
    assert!((auto.gain_reduction_db() - before).abs() < 1e-9, "{before} -> {}", auto.gain_reduction_db());
    let mut one = vec![0.0f32; 2];
    auto.process(&ProcessContext::default(), &mut one);
    assert!((auto.gain_reduction_db() - before).abs() < 0.5, "Fixed jumped: {before} -> {}", auto.gain_reduction_db());
}

#[test]
fn clip_hold_lasts_about_three_tenths_of_a_second() {
    let mut c = bus(&[]);
    let mut hit = vec![1.5f32, 1.5];
    c.process(&ProcessContext::default(), &mut hit);
    assert_eq!(c.readouts().unwrap()[readout::CLIP], 1.0);
    let mut almost = vec![0.0f32; (0.29 * SR) as usize * 2];
    c.process(&ProcessContext::default(), &mut almost);
    assert_eq!(c.readouts().unwrap()[readout::CLIP], 1.0, "still lit at 0.29 s");
    let mut past = vec![0.0f32; (0.03 * SR) as usize * 2];
    c.process(&ProcessContext::default(), &mut past);
    assert_eq!(c.readouts().unwrap()[readout::CLIP], 0.0, "off by 0.32 s");
}

#[test]
fn leaving_listen_keeps_the_delayed_dry_signal_aligned() {
    let settings = [(param::OVERSAMPLE, 1.0), (param::MIX, 0.5), (param::THRESHOLD, 0.0)];
    let mut listening = bus(&settings.iter().copied().chain([(param::SIDECHAIN_LISTEN, 1.0)]).collect::<Vec<_>>());
    let mut plain = bus(&settings);
    let mut a = sine_both(1_000.0, 0.5, 400, SR);
    let mut b = a.clone();
    listening.process(&ProcessContext::default(), &mut a);
    plain.process(&ProcessContext::default(), &mut b);
    listening.set_param(param::SIDECHAIN_LISTEN, 0.0);
    let next = sine_both(1_000.0, 0.5, 64, SR);
    let mut a = next.clone();
    let mut b = next;
    listening.process(&ProcessContext::default(), &mut a);
    plain.process(&ProcessContext::default(), &mut b);
    let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "leaving Listen replayed stale dry audio: {worst}");
}

#[test]
fn writing_the_same_value_does_not_reset_state() {
    let settings = [
        (param::OVERSAMPLE, 1.0),
        (param::MIX, 0.5),
        (param::SIDECHAIN_EQ, 1.0),
        (param::SIDECHAIN_LISTEN, 1.0),
        (param::SIDECHAIN_MIX, 0.0),
        (param::SIDECHAIN_EQ_TYPE, 1.0),
        (param::SIDECHAIN_EQ_GAIN, 12.0),
        (param::SIDECHAIN_EQ_FREQ, 1_000.0),
    ];
    let mut a = bus(&settings);
    let mut b = bus(&settings);
    let first = sine_both(1_000.0, 0.5, 200, SR);
    let mut x = first.clone();
    let mut y = first;
    a.process(&ProcessContext::default(), &mut x);
    b.process(&ProcessContext::default(), &mut y);
    a.set_param(param::OVERSAMPLE, 1.0);
    a.set_param(param::SIDECHAIN_EQ_FREQ, 1_000.0);
    let next = sine_both(700.0, 0.3, 200, SR);
    let mut x = next.clone();
    let mut y = next;
    a.process(&ProcessContext::default(), &mut x);
    b.process(&ProcessContext::default(), &mut y);
    let worst = x.iter().zip(&y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-6, "same-value writes reset state: {worst}");
}

#[test]
fn sidechain_eq_frequency_glides_and_clearing_eq_resets_it() {
    let mut c = bus(&[
        (param::SIDECHAIN_EQ, 1.0),
        (param::SIDECHAIN_EQ_TYPE, 1.0),
        (param::SIDECHAIN_EQ_FREQ, 1_000.0),
        (param::SIDECHAIN_EQ_GAIN, 12.0),
    ]);
    let mut signal = sine_both(1_000.0, 0.5, 2_400, SR);
    c.process(&ProcessContext::default(), &mut signal);
    assert!(c.eq_fitted);
    let before = c.sidechain_eq[0];
    c.set_param(param::SIDECHAIN_EQ_FREQ, 5_000.0);
    assert_eq!(c.sidechain_eq[0], before, "the filter is not cleared or jumped at once");
    assert!(!c.eq_frequency.is_settled());
    let mut early = sine_both(1_000.0, 0.5, 96, SR);
    c.process(&ProcessContext::default(), &mut early);
    let mid = c.sidechain_eq[0];
    assert_ne!(mid.coefficients(), before.coefficients(), "the filter retunes while gliding");
    assert_ne!(mid, before, "the filter state is kept while it glides");
    let mut finish = vec![0.0f32; (RAMP_SECONDS * SR) as usize * 2 + 256];
    c.process(&ProcessContext::default(), &mut finish);
    assert!(c.eq_frequency.is_settled());
    assert_ne!(c.sidechain_eq[0].coefficients(), mid.coefficients());
    c.set_param(param::SIDECHAIN_EQ, 0.0);
    assert_eq!(c.sidechain_eq[0], Biquad::default());
    assert!(!c.eq_fitted);
    c.set_param(param::SIDECHAIN_EQ, 1.0);
    let mut on = sine_both(1_000.0, 0.5, 2_400, SR);
    c.process(&ProcessContext::default(), &mut on);
    assert!(c.eq_fitted);
}

#[test]
fn sidechain_eq_works_at_high_base_rates_with_oversampling() {
    let level = |hz: f64| {
        let rate = 384_000.0;
        let mut c = bus(&[
            (param::OVERSAMPLE, 1.0),
            (param::SIDECHAIN_LISTEN, 1.0),
            (param::SIDECHAIN_MIX, 0.0),
            (param::SIDECHAIN_EQ, 1.0),
            (param::SIDECHAIN_EQ_TYPE, 5.0),
            (param::SIDECHAIN_EQ_FREQ, 1_000.0),
        ]);
        c.prepare(rate).unwrap();
        let input = sine_both(hz, 0.5, (0.05 * rate) as usize, rate);
        let mut output = input.clone();
        c.process(&ProcessContext::default(), &mut output);
        db(rms(&output, (0.025 * rate) as usize) / rms(&input, 0))
    };
    let low = level(100.0);
    let high = level(5_000.0);
    assert!(low < -20.0, "high pass at 1 kHz does not cut 100 Hz at 384 kHz + 2x: {low}");
    assert!(high.abs() < 0.8, "high pass at 1 kHz attenuates 5 kHz at 384 kHz + 2x: {high}");
}

#[test]
fn a_correlated_key_at_half_mix_aligns_with_scaled_own_input_when_oversampling() {
    let settings = [
        (param::OVERSAMPLE, 1.0),
        (param::SIDECHAIN_LISTEN, 1.0),
        (param::SIDECHAIN_MIX, 0.5),
        (param::SIDECHAIN_GAIN, 0.0),
    ];
    let input = sine_both(1_000.0, db_to_gain_f64(-12.0), 4_800, SR);
    let mut keyed = input.clone();
    bus(&settings).process_keyed(&ProcessContext::default(), &input, &mut keyed);
    let gain = std::f64::consts::SQRT_2;
    let mut reference = sine_both(1_000.0, db_to_gain_f64(-12.0) * gain, 4_800, SR);
    bus(&settings).process(&ProcessContext::default(), &mut reference);
    let worst = keyed.iter().zip(&reference).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "key and own signals are not aligned: {worst}");
}

#[test]
fn a_keyed_listen_output_with_oversampling_has_the_full_latency() {
    let mut c = bus(&[
        (param::OVERSAMPLE, 1.0),
        (param::SIDECHAIN_LISTEN, 1.0),
        (param::SIDECHAIN_MIX, 1.0),
        (param::SIDECHAIN_GAIN, 0.0),
    ]);
    let mut key = vec![0.0f32; 256 * 2];
    key[0] = 0.5;
    key[1] = 0.5;
    let mut output = vec![0.0f32; 256 * 2];
    c.process_keyed(&ProcessContext::default(), &key, &mut output);
    let first = output.as_chunks::<2>().0.iter().position(|[left, _]| left.abs() > 0.1).unwrap_or(usize::MAX);
    assert_eq!(first, StereoOversampler2x::LATENCY as usize);
}

#[test]
fn the_attack_slew_cap_scales_with_the_sample_period() {
    let measure = |rate: f64| {
        let mut c = BusCompressor::new();
        c.prepare(rate).unwrap();
        for (index, value) in
            [(param::THRESHOLD, -40.0), (param::RATIO, 0.0), (param::ATTACK, 0.0), (param::RELEASE, 0.0)]
        {
            c.set_param(index, value);
        }
        c.reset();
        let input = 0.9f32;
        let mut s = vec![0.0f32; 16];
        s[0] = input;
        s[1] = input;
        c.process(&ProcessContext::default(), &mut s);
        -db(f64::from(s[0]) / f64::from(input))
    };
    let at_44 = measure(44_100.0);
    let at_96 = measure(96_000.0);
    assert!((at_44 - ATTACK_STEP_CAP_DB).abs() < 0.01, "44.1 kHz cap: {at_44}");
    let expected_96 = ATTACK_STEP_CAP_DB * 44_100.0 / 96_000.0;
    assert!((at_96 - expected_96).abs() < 0.01, "96 kHz cap: {at_96}, expected {expected_96}");
}

#[test]
fn dry_wet_glides_in_twenty_milliseconds_with_oversampling() {
    let mut c = bus(&[(param::OVERSAMPLE, 1.0), (param::MIX, 0.0)]);
    c.set_param(param::MIX, 1.0);
    let mut half = sine_both(500.0, 0.2, 480, SR);
    c.process(&ProcessContext::default(), &mut half);
    assert!((f64::from(c.mix.current()) - 0.5).abs() < 0.01, "after 10 ms: {}", c.mix.current());
    c.set_param(param::OVERSAMPLE, 0.0);
    let mut more = sine_both(500.0, 0.2, 240, SR);
    c.process(&ProcessContext::default(), &mut more);
    assert!((f64::from(c.mix.current()) - 0.75).abs() < 0.01, "after 15 ms: {}", c.mix.current());
    let mut rest = sine_both(500.0, 0.2, 240, SR);
    c.process(&ProcessContext::default(), &mut rest);
    assert!(c.mix.is_settled());
    assert!((f64::from(c.mix.current()) - 1.0).abs() < 1e-6);
}
