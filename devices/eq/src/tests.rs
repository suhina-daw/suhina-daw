// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 44_100.0;

/// Band `band` (from 1): (field, value) pairs.
fn a(band: usize, field: usize, value: f64) -> (usize, f64) {
    (param::band(band - 1, field), value)
}

/// Every band off.
fn all_off() -> Vec<(usize, f64)> {
    (1..=BANDS).map(|n| a(n, param::ON, 0.0)).collect()
}

/// The types before the cut slopes, the imported EQ's own order: the measurements below name
/// their bands by these.
const LEGACY_NAMES: [&str; 10] = [
    "Low Cut 48",
    "Low Cut 12",
    "Low Shelf",
    "Bell",
    "Notch",
    "High Shelf",
    "High Cut 12",
    "High Cut 48",
    "Tilt Shelf",
    "Flat Tilt",
];

/// Band `band` set to the type `kind` of [`LEGACY_NAMES`]: its type now and, for a cut, its Slope
/// (`suhina_model::eq_legacy_type`).
fn kind_of(band: usize, kind: usize) -> [(usize, f64); 2] {
    let (type_index, slope) = match kind {
        0 => (LOW_CUT, STEEP_SLOPE),
        1 => (LOW_CUT, DEFAULT_SLOPE),
        2 => (1, DEFAULT_SLOPE),
        4 => (3, DEFAULT_SLOPE),
        5 => (4, DEFAULT_SLOPE),
        6 => (HIGH_CUT, DEFAULT_SLOPE),
        7 => (HIGH_CUT, STEEP_SLOPE),
        8 => (6, DEFAULT_SLOPE),
        9 => (7, DEFAULT_SLOPE),
        _ => (2, DEFAULT_SLOPE),
    };
    [a(band, param::TYPE, type_index as f64), a(band, param::SLOPE, slope as f64)]
}

/// Only band 3 of curve A on, as the measurements were made: `kind` (of [`LEGACY_NAMES`]) at
/// 1 kHz, Q and gain.
fn single(kind: usize, q: f64, gain: f64) -> Vec<(usize, f64)> {
    let mut s = all_off();
    s.extend(kind_of(3, kind));
    s.extend([
        a(3, param::ON, 1.0),
        a(3, param::FREQUENCY, 1_000.0),
        a(3, param::Q, q),
        a(3, param::GAIN, gain),
        (param::ADAPTIVE_Q, 0.0),
    ]);
    s
}

fn eq(settings: &[(usize, f64)]) -> Eq {
    let mut e = Eq::new();
    for &(index, value) in settings {
        e.set_param(index, value);
    }
    let _ = e.prepare(SR);
    e
}

/// A sine of `hz` at `left` on the left and `right` on the right, `frames` long.
fn sine(hz: f64, left: f64, right: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let v = (std::f64::consts::TAU * hz * n as f64 / SR).sin();
            [(v * left) as f32, (v * right) as f32]
        })
        .collect()
}

/// Amplitude of `hz` on `side` over the second half of `signal`.
fn level(signal: &[f32], hz: f64, side: usize) -> f64 {
    let frames = signal.as_chunks::<2>().0;
    let half = frames.get(frames.len() / 2..).unwrap_or_default();
    let (mut re, mut im) = (0.0, 0.0);
    for (n, frame) in half.iter().enumerate() {
        let w = std::f64::consts::TAU * hz * n as f64 / SR;
        let v = f64::from(frame[side]);
        re += v * w.cos();
        im += v * w.sin();
    }
    2.0 * re.hypot(im) / half.len().max(1) as f64
}

/// The gain of `e` at `hz` on the left, in dB, from a steady sine.
fn gain_db(e: &mut Eq, hz: f64) -> f64 {
    let mut s = sine(hz, 0.1, 0.1, 44_100);
    e.process(&ProcessContext::default(), &mut s);
    20.0 * (level(&s, hz, 0) / 0.1).log10()
}

suhina_device_api::conformance_test!(Eq::with_rate);

#[test]
fn every_type_has_the_measured_response() {
    // At 1 kHz, Q 0.71, +12 dB where the type has gain: the measured table (dB) at 250 Hz,
    // 500 Hz, 707 Hz, 1 kHz, 1.41 kHz, 2 kHz and 4 kHz. The notch's center is left out (a bin).
    let hz = [250.0, 500.0, 707.0, 1_000.0, 1_414.0, 2_000.0, 4_000.0];
    let measured: [(usize, [f64; 7]); 8] = [
        (0, [-96.4, -48.3, -24.2, -3.01, -0.02, 0.0, 0.0]),
        (1, [-24.1, -12.3, -7.0, -3.01, -0.96, -0.26, -0.02]),
        (2, [11.9, 11.1, 9.3, 6.0, 2.7, 0.9, 0.06]),
        (3, [1.8, 5.7, 9.3, 12.0, 9.3, 5.7, 1.7]),
        (4, [-0.58, -2.75, -6.97, f64::NAN, -6.96, -2.73, -0.55]),
        (5, [0.06, 0.9, 2.7, 6.0, 9.3, 11.1, 11.9]),
        (6, [-0.02, -0.26, -0.97, -3.01, -7.0, -12.4, -24.6]),
        (7, [0.0, 0.0, -0.02, -3.01, -24.2, -48.5, -98.1]),
    ];
    for (kind, row) in measured {
        for (f, expected) in hz.iter().zip(row) {
            if expected.is_nan() {
                continue;
            }
            let got = gain_db(&mut eq(&single(kind, DEFAULT_Q, 12.0)), *f);
            // The table's own rounding, and a little more far down the steep cuts.
            let tolerance = if expected < -40.0 { 0.6 } else { 0.1 };
            assert!((got - expected).abs() < tolerance, "{} at {f} Hz: {got} against {expected}", LEGACY_NAMES[kind]);
        }
    }
}

#[test]
fn shelf_q_has_the_measured_shape() {
    // 1 kHz, +12 dB: the measured response (dB) at 508 Hz, 640 Hz, 806 Hz, 1.016 kHz, 1.28 kHz and
    // 1.613 kHz, for a low shelf at Q 6 and high shelves at Q 0.1, 2 and 18. A cookbook shelf
    // with the Q itself is up to 11 dB off these.
    let hz = [508.0, 640.0, 806.3, 1_015.9, 1_280.0, 1_612.7];
    let measured: [(usize, f64, [f64; 6]); 4] = [
        (2, 6.0, [14.46, 14.6, 11.61, 5.66, -0.17, -2.71]),
        (5, 0.1, [4.32, 4.94, 5.51, 6.04, 6.57, 7.14]),
        (5, 2.0, [-1.03, -0.32, 2.23, 6.34, 10.3, 12.52]),
        (5, 18.0, [-3.31, -4.43, -0.92, 6.7, 13.96, 16.4]),
    ];
    for (kind, q, row) in measured {
        for (f, expected) in hz.iter().zip(row) {
            let got = gain_db(&mut eq(&single(kind, q, 12.0)), *f);
            assert!((got - expected).abs() < 0.35, "{} at Q {q}, {f} Hz: {got} against {expected}", LEGACY_NAMES[kind]);
        }
    }
}

#[test]
fn cut_q_raises_a_peak_at_the_corner() {
    // Measured: the 12 dB low-pass peaks at about 20 log10 Q at the corner; the 48 dB one at
    // +6.9 dB near 901 Hz for Q 2 and +13.5 dB near 941 Hz for Q 6.
    for (q, at_corner) in [(2.0, 6.0), (6.0, 15.6), (18.0, 25.1)] {
        let got = gain_db(&mut eq(&single(6, q, 0.0)), 1_000.0);
        assert!((got - at_corner).abs() < 0.15, "Q {q}: {got}");
    }
    for (q, peak_hz, peak_db) in [(2.0, 901.0, 6.9), (6.0, 941.0, 13.5)] {
        let got = gain_db(&mut eq(&single(7, q, 0.0)), peak_hz);
        assert!((got - peak_db).abs() < 0.3, "48 dB at Q {q}: {got}");
    }
}

#[test]
fn adaptive_q_narrows_big_bells_and_leaves_shelves() {
    // A bell's half-gain point (500 Hz side) moves in at +12 dB and out at +3 dB, as measured:
    // at +12 dB the half-gain points are 706 Hz and 1.42 kHz with Adaptive Q.
    let with = |kind, gain| {
        let mut s = single(kind, DEFAULT_Q, gain);
        s.push((param::ADAPTIVE_Q, 1.0));
        s
    };
    let at_706 = gain_db(&mut eq(&with(3, 12.0)), 706.0);
    assert!((at_706 - 6.0).abs() < 0.1, "{at_706}");
    let wide = gain_db(&mut eq(&with(3, 3.0)), 418.0);
    assert!((wide - 1.5).abs() < 0.1, "{wide}");
    for hz in [500.0, 1_000.0, 2_000.0] {
        let on = gain_db(&mut eq(&with(5, 12.0)), hz);
        let off = gain_db(&mut eq(&single(5, DEFAULT_Q, 12.0)), hz);
        assert!((on - off).abs() < 1e-9, "{hz}");
    }
}

#[test]
fn scale_multiplies_the_gains() {
    let scaled = |scale| {
        let mut s = single(3, 2.0, 12.0);
        s.push((param::SCALE, scale));
        gain_db(&mut eq(&s), 1_000.0)
    };
    assert!((scaled(0.5) - 6.0).abs() < 0.05);
    assert!(scaled(0.0).abs() < 0.05);
    assert!((scaled(-1.0) + 12.0).abs() < 0.05);
    assert!((scaled(2.0) - 24.0).abs() < 0.05);
    // A cut has no gain to scale.
    let mut cut = single(1, DEFAULT_Q, 0.0);
    cut.push((param::SCALE, 0.0));
    assert!((gain_db(&mut eq(&cut), 1_000.0) + 3.01).abs() < 0.05);
}

#[test]
fn a_band_switched_on_after_scale_moved_plays_at_the_new_scale() {
    // Band 3 is off while Scale moves and settles, so nothing retunes it; switching it on must
    // tune it with the settled Scale before it fades in.
    let mut off = all_off();
    off.extend(kind_of(3, 3));
    off.extend([a(3, param::FREQUENCY, 1_000.0), a(3, param::Q, 0.71), a(3, param::GAIN, 12.0)]);
    let mut e = eq(&off);
    e.set_param(param::SCALE, 0.0);
    let mut settle = vec![[0.0f32; 2]; 4_096].concat();
    e.process(&ProcessContext::default(), &mut settle);
    e.set_param(a(3, param::ON, 1.0).0, 1.0);
    assert!(gain_db(&mut e, 1_000.0).abs() < 0.05, "the woken band plays at the Scale it now has");
}

#[test]
fn defaults_and_bands_off_leave_the_sound_alone() {
    // At its defaults every band that is on has no gain, and Output is 0 dB.
    let input = test_signal(4_096);
    for settings in [vec![], all_off()] {
        let mut output = input.clone();
        eq(&settings).process(&ProcessContext::default(), &mut output);
        let worst = input.iter().zip(&output).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
    }
    let mut quieter = all_off();
    quieter.push((param::OUTPUT, -12.0));
    assert!((gain_db(&mut eq(&quieter), 1_000.0) + 12.0).abs() < 0.01);
}

#[test]
fn each_placement_runs_where_it_says() {
    // Band 9, in use, a bell of +12 dB at 1 kHz, placed in turn.
    let placed = |place: f64| {
        let mut s = all_off();
        s.extend(kind_of(9, 3));
        s.extend([
            a(9, param::IN_USE, 1.0),
            a(9, param::ON, 1.0),
            a(9, param::FREQUENCY, 1_000.0),
            a(9, param::GAIN, 12.0),
            a(9, param::PLACE, place),
            (param::ADAPTIVE_Q, 0.0),
        ]);
        s
    };
    let run = |settings: &[(usize, f64)], left, right| {
        let mut signal = sine(1_000.0, left, right, 44_100);
        eq(settings).process(&ProcessContext::default(), &mut signal);
        (level(&signal, 1_000.0, 0), level(&signal, 1_000.0, 1))
    };
    let boost = 3.981;
    let (l, r) = run(&placed(0.0), 0.1, 0.1);
    assert!((l / 0.1 - boost).abs() < 0.01 && (r / 0.1 - boost).abs() < 0.01, "stereo: {l} {r}");
    let (l, r) = run(&placed(1.0), 0.1, 0.1);
    assert!((l / 0.1 - boost).abs() < 0.01 && (r - 0.1).abs() < 1e-4, "left: {l} {r}");
    let (l, r) = run(&placed(2.0), 0.1, 0.1);
    assert!((l - 0.1).abs() < 1e-4 && (r / 0.1 - boost).abs() < 0.01, "right: {l} {r}");
    // On the side a centered sound has none and passes unchanged; a sound on one side only is
    // half side, so a 1 kHz boost there spreads it.
    let (l, r) = run(&placed(4.0), 0.1, 0.1);
    assert!((l - 0.1).abs() < 1e-4 && (r - 0.1).abs() < 1e-4, "side, centered: {l} {r}");
    let (l, r) = run(&placed(4.0), 0.1, 0.0);
    // Mid 0.05, side 0.05 × 3.98: left 0.249, right 0.149 (out of phase).
    assert!((l - 0.249).abs() < 0.002 && (r - 0.149).abs() < 0.002, "side, one side: {l} {r}");
    // The right side is the mid less the side: out of phase with the left.
    let mut signal = sine(1_000.0, 0.1, 0.0, 44_100);
    eq(&placed(4.0)).process(&ProcessContext::default(), &mut signal);
    let half = signal.as_chunks::<2>().0.len() / 2;
    let correlation: f64 = signal.as_chunks::<2>().0[half..].iter().map(|f| f64::from(f[0]) * f64::from(f[1])).sum();
    assert!(correlation < 0.0, "the right is out of phase: {correlation}");
    // On the mid a centered sound is all mid.
    let (l, r) = run(&placed(3.0), 0.1, 0.1);
    assert!((l / 0.1 - boost).abs() < 0.01 && (r / 0.1 - boost).abs() < 0.01, "mid: {l} {r}");
}

#[test]
fn a_slot_not_in_use_is_silent_whatever_its_values() {
    let mut s = single(3, DEFAULT_Q, 12.0);
    s.push(a(3, param::IN_USE, 0.0));
    assert!(gain_db(&mut eq(&s), 1_000.0).abs() < 0.01);
    // A new EQ uses the first eight slots, and only those.
    let e = Eq::new();
    for band in 0..BANDS {
        let in_use = e.param(param::band(band, param::IN_USE)).unwrap_or_default() >= 0.5;
        assert_eq!(in_use, band < FIRST_BANDS, "band {}", band + 1);
    }
}

#[test]
fn the_tilts_tip_the_spectrum_around_their_frequency() {
    // +12 dB at 1 kHz: a tilt shelf is 6 dB down far below and 6 dB up far above, 0 at the
    // frequency; a flat tilt also rises evenly between, so an octave above it is part way up.
    for kind in [8, 9] {
        let e = |hz| gain_db(&mut eq(&single(kind, DEFAULT_Q, 12.0)), hz);
        let (low, middle, high) = (e(30.0), e(1_000.0), e(16_000.0));
        assert!(low < -4.0 && high > 4.0, "{}: {low} {high}", LEGACY_NAMES[kind]);
        assert!(middle.abs() < 1.0, "{}: {middle}", LEGACY_NAMES[kind]);
        assert!(has_gain(kind - 2), "the tilts are 6 and 7 now");
    }
    let flat = |hz| gain_db(&mut eq(&single(9, DEFAULT_Q, 12.0)), hz);
    let (octave_up, two_up) = (flat(2_000.0), flat(4_000.0));
    assert!(octave_up > 0.3 && two_up > octave_up, "{octave_up} {two_up}");
}

/// The largest step between two frames on the left side in `frames`.
fn largest_step(frames: &[[f32; 2]]) -> f32 {
    frames.windows(2).fold(0.0f32, |m, w| m.max((w[1][0] - w[0][0]).abs()))
}

#[test]
fn changes_while_playing_do_not_click() {
    // A tone through a narrow +15 dB bell; each change ramps or fades, so no step between frames
    // is much larger than in the steady sound before or after it. A bell whose Q falls from 6
    // releases the energy its resonance held, a smooth swell of up to half again the steady
    // level while it glides (the same when retuned every frame), not a click.
    let base = single(3, 6.0, 15.0);
    let changes = [
        (param::band(2, param::FREQUENCY), 3_000.0),
        (param::band(2, param::GAIN), -15.0),
        (param::band(2, param::Q), 0.3),
        (param::band(2, param::ON), 0.0),
        (param::band(2, param::IN_USE), 0.0),
        (param::band(2, param::TYPE), HIGH_CUT as f64),
        (param::band(2, param::SLOPE), 8.0),
        (param::band(2, param::TYPE), 1.0),
        (param::band(2, param::TYPE), 7.0),
        (param::band(2, param::PLACE), 3.0),
        (param::band(2, param::PLACE), 1.0),
        (param::SCALE, -1.0),
        (param::OUTPUT, -12.0),
        (param::ADAPTIVE_Q, 1.0),
        (param::AUDITION, 3.0),
    ];
    for (index, value) in changes {
        let mut e = eq(&base);
        let mut signal = sine(1_000.0, 0.05, 0.03, 44_100);
        let (before, after) = signal.split_at_mut(2 * 22_050);
        e.process(&ProcessContext::default(), before);
        e.set_param(index, value);
        e.process(&ProcessContext::default(), after);
        let frames = signal.as_chunks::<2>().0;
        let steady = largest_step(&frames[11_000..22_050]).max(largest_step(&frames[33_000..]));
        let moving = largest_step(&frames[22_049..24_000]);
        assert!(moving <= 1.5 * steady, "{index} to {value}: {moving} against {steady}");
    }
}

#[test]
fn the_same_response_at_any_rate_below_the_top() {
    // The bilinear transform bends responses near Nyquist (as measured at 44.1 kHz), but at 1 kHz
    // a bell is the same at every rate.
    for rate in [22_050.0, 48_000.0, 96_000.0, 192_000.0] {
        let mut e = eq(&single(3, 2.0, 9.0));
        let _ = e.prepare(rate);
        let mut s: Vec<f32> = (0..rate as usize)
            .flat_map(|n| {
                let v = ((std::f64::consts::TAU * 1_000.0 * n as f64 / rate).sin() * 0.1) as f32;
                [v, v]
            })
            .collect();
        e.process(&ProcessContext::default(), &mut s);
        let frames = s.as_chunks::<2>().0;
        let half = frames.get(frames.len() / 2..).unwrap_or_default();
        let peak = half.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
        assert!((20.0 * (f64::from(peak) / 0.1).log10() - 9.0).abs() < 0.05, "{rate}: {peak}");
    }
}

#[test]
fn extreme_settings_stay_stable() {
    // Every band on, at the top of its Q and gain, the corners near both ends: finite and bounded.
    let mut s = Vec::new();
    for n in 1..=BANDS {
        s.extend([
            a(n, param::IN_USE, 1.0),
            a(n, param::ON, 1.0),
            a(n, param::TYPE, ((n - 1) % TYPE_NAMES.len()) as f64),
            a(n, param::SLOPE, ((n - 1) % SLOPE_NAMES.len()) as f64),
            a(n, param::PLACE, ((n - 1) % PLACE_NAMES.len()) as f64),
            a(n, param::FREQUENCY, if n % 2 == 0 { 10.0 } else { 22_000.0 }),
            a(n, param::Q, 18.0),
            a(n, param::GAIN, 15.0),
        ]);
    }
    s.push((param::SCALE, 2.0));
    let mut e = eq(&s);
    let mut signal = test_signal(44_100);
    e.process(&ProcessContext::default(), &mut signal);
    // The boosts stack (several shelves and resonant bells on one side lift everything by far
    // more than 100 dB together), so loudness proves nothing; an unstable filter grows without
    // bound, so the last quarter would be far louder than the second.
    assert!(signal.iter().all(|v| v.is_finite()));
    let peak = |part: &[f32]| part.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let quarter = signal.len() / 4;
    assert!(peak(&signal[3 * quarter..]) <= 2.0 * peak(&signal[quarter..2 * quarter]));
    let mut silence = vec![0.0f32; 44_100];
    eq(&s).process(&ProcessContext::default(), &mut silence);
    assert!(silence.iter().all(|v| *v == 0.0));
}

/// One instance at its defaults (four bands on), then with all 24 bands in use as 48 dB cuts,
/// half of them on the mid and side, 60 s at 48 kHz each:
/// `cargo test --release -p suhina-device-eq cost -- --ignored --nocapture`.
#[test]
#[ignore = "a timing measurement; run it on its own in release"]
fn cost() {
    let heavy: Vec<(usize, f64)> = (1..=BANDS)
        .flat_map(|n| {
            [
                a(n, param::IN_USE, 1.0),
                a(n, param::ON, 1.0),
                a(n, param::TYPE, if n % 2 == 0 { LOW_CUT as f64 } else { HIGH_CUT as f64 }),
                a(n, param::SLOPE, STEEP_SLOPE as f64),
                a(n, param::PLACE, if n > 12 { 3.0 + (n % 2) as f64 } else { 0.0 }),
            ]
        })
        .collect();
    for (what, settings) in [("defaults", Vec::new()), ("24 bands of 48 dB cuts", heavy)] {
        let mut e = eq(&settings);
        let _ = e.prepare(48_000.0);
        let mut block = test_signal(512);
        let start = std::time::Instant::now();
        for _ in 0..(60 * 48_000 / 256) {
            e.process(&ProcessContext::default(), &mut block);
        }
        let seconds = start.elapsed().as_secs_f64();
        println!("{what}: 60 s rendered in {seconds:.3} s, {:.2} % of one core", seconds / 60.0 * 100.0);
    }
    // Dynamic and Spectral bands, 64-frame buffers, 20 s at 48 kHz: the mean and the worst
    // buffer, since a Spectral band does a whole transform's work in one buffer every 256 frames
    // (docs/spec/eq.md › Cost).
    let moving_bands = |count: usize, mode: f64, way: f64| -> Vec<(usize, f64)> {
        let mut settings = all_off();
        settings.push((param::SPECTRAL_WAY, way));
        for n in 1..=count {
            settings.extend([
                a(n, param::IN_USE, 1.0),
                a(n, param::ON, 1.0),
                a(n, param::TYPE, 2.0),
                a(n, param::FREQUENCY, 60.0 * 1.25f64.powi(n as i32)),
                a(n, param::Q, 2.0),
                a(n, param::MODE, mode),
                a(n, param::THRESHOLD, -60.0),
            ]);
        }
        settings
    };
    let budget = 64.0 / 48_000.0;
    let runs = [
        ("24 Dynamic bands", moving_bands(24, 1.0, 2.0)),
        ("1 Spectral band, Linear Phase", moving_bands(1, 2.0, 2.0)),
        ("8 Spectral bands, Linear Phase", moving_bands(8, 2.0, 2.0)),
        ("24 Spectral bands, Linear Phase", moving_bands(24, 2.0, 2.0)),
        ("1 Spectral band, Look-ahead", moving_bands(1, 2.0, 1.0)),
        ("8 Spectral bands, Look-ahead", moving_bands(8, 2.0, 1.0)),
        ("24 Spectral bands, Look-ahead", moving_bands(24, 2.0, 1.0)),
        ("24 Spectral bands, Low Latency", moving_bands(24, 2.0, 0.0)),
    ];
    for (what, settings) in runs {
        let mut e = eq(&settings);
        let _ = e.prepare(48_000.0);
        let mut block = test_signal(64);
        let buffers = 20 * 48_000 / 64;
        let mut took = Vec::with_capacity(buffers);
        let start = std::time::Instant::now();
        for _ in 0..buffers {
            let one = std::time::Instant::now();
            e.process(&ProcessContext::default(), &mut block);
            took.push(one.elapsed().as_secs_f64());
        }
        let seconds = start.elapsed().as_secs_f64();
        // The worst buffers but the very worst, which the system's own interruptions decide: the
        // 99.9th percentile beside the worst.
        let first = took.iter().take(48_000 / 64).copied().fold(0.0, f64::max);
        took.sort_by(f64::total_cmp);
        let rare = took.get(took.len() * 999 / 1000).copied().unwrap_or(0.0);
        let worst = took.last().copied().unwrap_or(0.0);
        println!(
            "{what}: {:.2} % of one core on average; 64-frame buffers ({:.0} µs): 99.9 % within {:.0} µs ({:.1} %), the worst {:.0} µs, in the first second {:.0} µs",
            seconds / 20.0 * 100.0,
            budget * 1e6,
            rare * 1e6,
            rare / budget * 100.0,
            worst * 1e6,
            first * 1e6
        );
    }
}

#[test]
fn audition_plays_only_the_range_the_band_works_on() {
    // Band 3, a +12 dB bell at 1 kHz: auditioned, a 1 kHz tone passes at its own level (no
    // boost) and a 100 Hz one is far down; let go, the whole EQ returns with its boost.
    let mut settings = single(3, 2.0, 12.0);
    settings.push((param::AUDITION, 3.0));
    let at = |settings: &[(usize, f64)], hz| gain_db(&mut eq(settings), hz);
    assert!(at(&settings, 1_000.0).abs() < 0.3, "the band's center at unity");
    assert!(at(&settings, 100.0) < -12.0, "far from it, quiet");
    let mut e = eq(&settings);
    e.set_param(param::AUDITION, 0.0);
    assert!((gain_db(&mut e, 1_000.0) - 12.0).abs() < 0.1, "let go: the bell's boost again");
    // A low cut's audition is what the cut removes: the lows.
    let mut cut = single(0, DEFAULT_Q, 0.0);
    cut.push((param::AUDITION, 3.0));
    assert!(at(&cut, 100.0) > -1.0 && at(&cut, 10_000.0) < -20.0);
    // Heard at -6 dB, the band's range plays 6 dB down (#1745: the listening level).
    let mut quieter = single(3, 2.0, 12.0);
    quieter.extend([(param::AUDITION, 3.0), (param::AUDITION_LEVEL, -6.0)]);
    assert!((at(&quieter, 1_000.0) + 6.0).abs() < 0.3, "{}", at(&quieter, 1_000.0));
    // A slot not in use cannot be auditioned: the EQ plays as it is.
    let mut unused = single(3, 2.0, 12.0);
    unused.push((param::AUDITION, 20.0));
    assert!((at(&unused, 1_000.0) - 12.0).abs() < 0.1);
}

/// Band 3 as a 1 kHz band of `kind` with no gain of its own, in `mode` (1 Dynamic, 2 Spectral),
/// range −12 dB, threshold −30 dB and a quick follower.
fn moving(kind: usize, mode: f64, q: f64) -> Vec<(usize, f64)> {
    let mut s = single(kind, q, 0.0);
    s.extend([
        a(3, param::MODE, mode),
        a(3, param::RANGE, -12.0),
        a(3, param::THRESHOLD, -30.0),
        a(3, param::ATTACK, 0.002),
        a(3, param::RELEASE, 0.05),
        a(3, param::DETAIL, 1.0),
    ]);
    s
}

/// The gain at `hz` on the left of a steady sine of `amplitude` through `e`, in dB.
fn gain_at(e: &mut Eq, hz: f64, amplitude: f64) -> f64 {
    let mut s = sine(hz, amplitude, amplitude, 44_100);
    e.process(&ProcessContext::default(), &mut s);
    20.0 * (level(&s, hz, 0) / amplitude).log10()
}

#[test]
fn a_dynamic_band_turns_down_as_its_band_gets_loud() {
    // The sine peaks at −20 dB, 10 dB over the threshold: 10/12 of the −12 dB range. The peak
    // follower sags a little between the sine's peaks, so it reads about 1 dB under them.
    let loud = gain_at(&mut eq(&moving(3, 1.0, 1.0)), 1_000.0, 0.1);
    assert!((-11.0..=-8.0).contains(&loud), "loud in the band: about −9 dB, got {loud}");
    let quiet = gain_at(&mut eq(&moving(3, 1.0, 1.0)), 1_000.0, 0.001);
    assert!(quiet.abs() < 0.1, "quiet: untouched, got {quiet}");
    let elsewhere = gain_at(&mut eq(&moving(3, 1.0, 4.0)), 100.0, 0.1);
    assert!(elsewhere.abs() < 0.5, "loud but far below a narrow band: untouched, got {elsewhere}");
    // The panel's readout is the band's gain change.
    let mut e = eq(&moving(3, 1.0, 1.0));
    gain_at(&mut e, 1_000.0, 0.1);
    let change = e.readouts().map_or(0.0, |r| r[2]);
    assert!((-11.0..=-8.0).contains(&f64::from(change)), "{change}");
}

#[test]
fn a_cut_or_notch_stays_static_whatever_its_mode() {
    for kind in [0, 4, 7] {
        let still = gain_at(&mut eq(&single(kind, DEFAULT_Q, 0.0)), 2_000.0, 0.1);
        let asked = gain_at(&mut eq(&moving(kind, 1.0, DEFAULT_Q)), 2_000.0, 0.1);
        assert!((still - asked).abs() < 1e-9, "{}: {still} against {asked}", LEGACY_NAMES[kind]);
    }
}

#[test]
fn bypassed_audition_filters_start_from_silence_when_used_again() {
    // A free detector's second low-pass runs, then is bypassed by the Band detector and
    // enabled again: it must not resume the old low-pass state.
    let mut settings = moving(3, 1.0, 1.0);
    settings.extend([
        a(3, param::DETECTOR, 1.0),
        a(3, param::DETECT_LOW, 4_000.0),
        a(3, param::DETECT_HIGH, 9_000.0),
        (param::AUDITION, 3.0),
        (param::AUDITION_KIND, 1.0),
    ]);
    let mut e = eq(&settings);
    let mut s = sine(6_000.0, 0.5, 0.5, 4_410);
    e.process(&ProcessContext::default(), &mut s);
    let detector = param::band(2, param::DETECTOR);
    e.set_param(detector, 0.0);
    e.set_param(detector, 1.0);
    let fresh = Svf::new(SvfCoefficients::lowpass(SR, 9_000.0, DEFAULT_Q));
    assert_eq!(e.audition_filters[0][1], fresh);
    assert_eq!(e.audition_filters[1][1], fresh);

    // Delta's filter sections beyond the new type's count are cleared too: leaving a
    // multi-section type and returning must not resume stale integrator state.
    let mut settings = moving(9, 1.0, DEFAULT_Q); // Flat Tilt, Dynamic, delta auditioned
    settings.extend([(param::AUDITION, 3.0), (param::AUDITION_KIND, 2.0)]);
    let mut e = eq(&settings);
    assert_eq!(e.delta_count, 4);
    let mut charged = sine(1_000.0, 0.5, 0.5, 2_000);
    e.process(&ProcessContext::default(), &mut charged);
    let kind = param::band(2, param::TYPE);
    e.set_param(kind, 2.0); // Bell: one section
    let mut silence = vec![0.0f32; 2 * 2_000];
    e.process(&ProcessContext::default(), &mut silence);
    assert_eq!(e.delta_count, 1);
    for side in &e.delta_filters {
        for filter in side.iter().skip(1) {
            assert_eq!(*filter, Svf::default(), "a disabled delta section keeps no state");
        }
    }
    e.set_param(kind, 7.0); // Flat Tilt again: four sections
    let mut silence = vec![0.0f32; 2 * 2_000];
    e.process(&ProcessContext::default(), &mut silence);
    assert_eq!(e.delta_count, 4);
    for side in &e.delta_filters {
        for filter in side.iter() {
            assert_eq!(*filter, Svf::new(filter.coefficients()), "a re-enabled delta section starts from silence");
        }
    }
}

#[test]
fn deleting_the_auditioned_band_fades_back_to_the_whole_eq() {
    let mut settings = single(3, 2.0, 12.0);
    settings.push((param::AUDITION, 3.0));
    let mut e = eq(&settings);
    e.set_param(param::band(2, param::IN_USE), 0.0);
    assert_eq!(e.param(param::AUDITION), Some(0.0), "the audition is let go");
    // The slot is gone and nothing else has gain: a 1 kHz tone passes unchanged.
    assert!(gain_db(&mut e, 1_000.0).abs() < 0.1);
}

#[test]
fn a_keyed_band_moves_with_the_key_and_not_its_own_sound() {
    // A quiet 1 kHz tone through a Dynamic bell whose Trigger is Key: a loud key in the band cuts
    // it; without a key connected it hears its own (quiet) sound and leaves it alone.
    let mut settings = moving(3, 1.0, 1.0);
    settings.push(a(3, param::TRIGGER, 1.0));
    let tone = sine(1_000.0, 0.01, 0.01, 44_100);
    let key = sine(1_000.0, 0.5, 0.5, 44_100);
    let mut keyed = tone.clone();
    eq(&settings).process_keyed(&ProcessContext::default(), &key, &mut keyed);
    let cut = 20.0 * (level(&keyed, 1_000.0, 0) / 0.01).log10();
    assert!(cut < -6.0, "the key drives the cut: {cut}");
    let mut alone = tone.clone();
    eq(&settings).process(&ProcessContext::default(), &mut alone);
    let left = 20.0 * (level(&alone, 1_000.0, 0) / 0.01).log10();
    assert!(left.abs() < 0.2, "no key: its own quiet sound moves nothing: {left}");
    // A band whose Trigger is Band ignores the key.
    let mut own = tone.clone();
    eq(&moving(3, 1.0, 1.0)).process_keyed(&ProcessContext::default(), &key, &mut own);
    assert!((20.0 * (level(&own, 1_000.0, 0) / 0.01).log10()).abs() < 0.2);
}

/// A quiet bed of many tones with one loud resonance at `hz`, through `e`; the resonance's and a
/// quiet neighbour's change in dB.
fn resonance_through(e: &mut Eq, hz: f64) -> (f64, f64) {
    let frames = 96_000;
    let mut signal: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let t = n as f64 / SR;
            let bed: f64 = (1..40).map(|i| 0.004 * (std::f64::consts::TAU * (200.0 * i as f64 + 37.0) * t).sin()).sum();
            let v = (bed + 0.2 * (std::f64::consts::TAU * hz * t).sin()) as f32;
            [v, v]
        })
        .collect();
    e.process(&ProcessContext::default(), &mut signal);
    let resonance = 20.0 * (level(&signal, hz, 0) / 0.2).log10();
    let neighbour = 20.0 * (level(&signal, 1_637.0, 0) / 0.004).log10();
    (resonance, neighbour)
}

/// Band 3 as a Spectral bell at 2 kHz, wide, range −12 dB.
fn spectral() -> Vec<(usize, f64)> {
    let mut s = moving(3, 2.0, 0.5);
    s.extend([a(3, param::FREQUENCY, 2_000.0), a(3, param::THRESHOLD, -60.0), a(3, param::DETAIL, 0.9)]);
    s
}

#[test]
fn a_spectral_band_cuts_a_resonance_and_leaves_its_neighbours() {
    let mut e = eq(&spectral());
    assert_eq!(e.latency(), spectral_dynamics::FRAME as u32, "a Spectral band adds the transform's delay");
    let (resonance, neighbour) = resonance_through(&mut e, 2_200.0);
    assert!(resonance < -6.0, "the resonance is cut: {resonance} dB");
    assert!(neighbour > -2.0, "a quiet neighbour in the band is left alone: {neighbour} dB");
    // The live cut reaches the panel after the bands' readouts, and the band's own readout is its
    // deepest cut.
    let readouts = e.readouts().unwrap_or([0.0; suhina_device_api::MAX_READOUTS]);
    assert!(readouts[BANDS..BANDS + SPECTRAL_READOUTS].iter().any(|g| *g < -6.0));
    assert!(readouts[2] < -6.0);
    const { assert!(BANDS + SPECTRAL_READOUTS <= suhina_device_api::MAX_READOUTS) };
}

/// A lane that makes a band Spectral while the graph plays needs the transform from the start:
/// told what the lane reaches when it is built, the EQ builds the transform and reports its delay
/// though the band is not Spectral now (#1747). A lane of In Use that turns a Spectral band on
/// does too; a lane of a parameter that cannot make a band Spectral changes nothing.
#[test]
fn a_lane_that_reaches_spectral_builds_the_transform() {
    let frame = spectral_dynamics::FRAME as u32;
    let mut now_static = spectral();
    now_static.push(a(3, param::MODE, 0.0));
    let mut e = eq(&now_static);
    assert_eq!(e.latency(), 0, "Static now and no lane: no delay");
    e.reachable(param::band(2, param::MODE), &[0.0, 2.0]);
    e.built();
    e.reset();
    assert_eq!(e.latency(), frame, "a Mode lane that reaches Spectral");
    let mut gain_lane = eq(&now_static);
    gain_lane.reachable(param::band(2, param::GAIN), &[0.0, 6.0]);
    gain_lane.built();
    gain_lane.reset();
    assert_eq!(gain_lane.latency(), 0, "a Gain lane makes nothing Spectral");
    let mut unused = spectral();
    unused.push(a(3, param::IN_USE, 0.0));
    let mut off = eq(&unused);
    assert_eq!(off.latency(), 0);
    off.reachable(param::band(2, param::IN_USE), &[0.0, 1.0]);
    off.built();
    off.reset();
    assert_eq!(off.latency(), frame, "an In Use lane that puts a Spectral band in use");
}

/// With a Spectral band in use the output is the transform's delay late, and so is a band heard
/// alone: it comes from the input as late, not ahead of the other tracks (#1747).
#[test]
fn a_band_heard_alone_is_as_late_as_the_spectral_output() {
    let frame = spectral_dynamics::FRAME;
    let mut settings = spectral();
    settings.push((param::AUDITION, 3.0));
    let mut e = eq(&settings);
    let mut block = vec![0.0f32; 2 * (frame + 400)];
    block[0] = 1.0;
    block[1] = 1.0;
    e.process(&ProcessContext::default(), &mut block);
    let early = block[..2 * frame].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let late = block[2 * frame..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(early < 1e-6, "nothing before the delay: {early}");
    assert!(late > 1e-3, "the band's range of the impulse after it: {late}");
}

#[test]
fn an_eq_without_a_spectral_band_adds_no_delay() {
    assert_eq!(Eq::new().latency(), 0);
    assert_eq!(eq(&moving(3, 1.0, 1.0)).latency(), 0, "a Dynamic band adds none");
    // A Spectral band in a slot not in use does not count.
    let mut unused = spectral();
    unused.push(a(3, param::IN_USE, 0.0));
    assert_eq!(eq(&unused).latency(), 0);
}

#[test]
fn scale_multiplies_a_spectral_bands_range() {
    let mut zero = spectral();
    zero.push((param::SCALE, 0.0));
    let (resonance, _) = resonance_through(&mut eq(&zero), 2_200.0);
    assert!(resonance.abs() < 0.5, "at Scale 0 % nothing moves: {resonance}");
}

/// A cut's Slope sets its steepness: an octave beyond its corner it is about as many dB down as
/// the Slope says (a little less, as the corner is still near), and two octaves on twice that,
/// every slope from 6 to 96 dB/octave, at the default Q 3 dB down at the corner (#1745).
#[test]
fn a_cuts_slope_sets_how_steeply_it_falls() {
    for (slope, db) in SLOPES_DB.iter().enumerate() {
        let mut settings = all_off();
        settings.extend([
            a(3, param::ON, 1.0),
            a(3, param::TYPE, HIGH_CUT as f64),
            a(3, param::SLOPE, slope as f64),
            a(3, param::FREQUENCY, 1_000.0),
            a(3, param::Q, DEFAULT_Q),
        ]);
        let at = |hz| gain_db(&mut eq(&settings), hz);
        let (corner, one, two) = (at(1_000.0), at(2_000.0), at(4_000.0));
        let db = f64::from(*db);
        assert!((corner + 3.01).abs() < 0.1, "{db} dB/oct at the corner: {corner}");
        assert!(one < -(db - 3.5) && one > -(db + 1.5), "{db} dB/oct an octave on: {one}");
        // The next octave falls by the whole slope (the bilinear transform steepens it a little).
        let step = one - two;
        assert!(step > db - 1.0 && step < db * 1.06 + 1.0, "{db} dB/oct: the second octave falls {step} dB");
    }
}

/// The 12 and 48 dB/octave cuts are exactly the cuts the EQ always had: the measured responses of
/// `the_types_have_the_measured_responses` hold, and a 12 dB cut keeps its Q as its one section's,
/// so its corner rises 20 log₁₀ Q at it (`cut_q_raises_a_peak_at_the_corner`).
#[test]
fn every_slope_takes_the_bands_q_at_its_corner() {
    // A higher Q sharpens the corner of every slope steeper than 6 dB: the response just below
    // the corner of a high cut rises.
    for (slope, db) in SLOPES_DB.iter().enumerate().skip(1) {
        let at = |q: f64| {
            let mut settings = all_off();
            settings.extend([
                a(3, param::ON, 1.0),
                a(3, param::TYPE, HIGH_CUT as f64),
                a(3, param::SLOPE, slope as f64),
                a(3, param::FREQUENCY, 1_000.0),
                a(3, param::Q, q),
            ]);
            gain_db(&mut eq(&settings), 900.0)
        };
        assert!(at(4.0) > at(DEFAULT_Q) + 1.0, "{db} dB/oct: Q 4 {} against {}", at(4.0), at(DEFAULT_Q));
    }
}

/// With Auto Threshold a Dynamic bell's threshold sits at the band's own averaged RMS level: a
/// steady tone is cut hard at its onset and, once the average has caught up, only a little (#1746).
#[test]
fn an_automatic_threshold_cuts_the_onset_hard_and_a_steady_band_a_little() {
    let mut settings = moving(3, 1.0, 1.0);
    settings.push(a(3, param::AUTO_THRESHOLD, 1.0));
    let mut e = eq(&settings);
    let mut onset = sine(1_000.0, 0.1, 0.1, 4_410);
    e.process(&ProcessContext::default(), &mut onset);
    let early = 20.0 * (level(&onset, 1_000.0, 0) / 0.1).log10();
    assert!(early < -3.0, "the onset is over the band's average: {early}");
    let mut held = sine(1_000.0, 0.1, 0.1, 10 * 44_100);
    e.process(&ProcessContext::default(), &mut held);
    let late = 20.0 * (level(&held, 1_000.0, 0) / 0.1).log10();
    assert!(late < -0.3 && late > early / 2.0, "seconds on, the steady band is cut a little: {early} {late}");
}

/// A free detector moves a Dynamic band from its own range: a loud tone in the band alone moves
/// nothing, and a loud tone in the free range cuts the band (#1746).
#[test]
fn a_free_detector_moves_the_band_from_its_own_range() {
    let mut settings = moving(3, 1.0, 1.0);
    settings.extend([a(3, param::DETECTOR, 1.0), a(3, param::DETECT_LOW, 4_000.0), a(3, param::DETECT_HIGH, 9_000.0)]);
    let alone = gain_at(&mut eq(&settings), 1_000.0, 0.1);
    assert!(alone.abs() < 0.5, "nothing in 4 – 9 kHz: the band is left alone, {alone}");
    let mut both: Vec<f32> =
        sine(1_000.0, 0.1, 0.1, 44_100).iter().zip(sine(6_000.0, 0.3, 0.3, 44_100)).map(|(a, b)| a + b).collect();
    eq(&settings).process(&ProcessContext::default(), &mut both);
    let cut = 20.0 * (level(&both, 1_000.0, 0) / 0.1).log10();
    assert!(cut < -6.0, "a loud 6 kHz tone cuts the band at 1 kHz: {cut}");
}

/// A Soft Spectral band cuts by how far a frequency stands out alone: with a threshold the band
/// never passes, Hard moves nothing and Soft still cuts the resonance (#1746).
#[test]
fn a_soft_spectral_band_cuts_by_how_far_a_frequency_stands_out() {
    let mut hard = spectral();
    hard.push(a(3, param::THRESHOLD, 0.0));
    let (untouched, _) = resonance_through(&mut eq(&hard), 2_200.0);
    assert!(untouched > -0.5, "Hard, under its threshold: {untouched}");
    let mut soft = hard.clone();
    soft.push(a(3, param::SOFT, 1.0));
    let (cut, neighbour) = resonance_through(&mut eq(&soft), 2_200.0);
    assert!(cut < -6.0, "Soft cuts the resonance: {cut}");
    assert!(neighbour > -2.0, "and leaves the quiet neighbour: {neighbour}");
}

/// The spectral way and resolution set the delay: Linear Phase the frame, Look-ahead its analysis
/// window's half-sum point (about a third of it), Low Latency none (#1746).
#[test]
fn the_spectral_way_and_resolution_set_the_delay() {
    let with = |way: usize, resolution: usize| {
        let mut settings = spectral();
        settings.extend([(param::SPECTRAL_WAY, way as f64), (param::SPECTRAL_RESOLUTION, resolution as f64)]);
        eq(&settings).latency()
    };
    assert_eq!(with(2, 1), 2048, "Linear Phase at 2048");
    assert_eq!(with(2, 2), 4096, "Linear Phase at 4096");
    assert_eq!(with(1, 1), 655, "Look-ahead: the window's half-sum point");
    assert_eq!(with(1, 3), 2623);
    assert_eq!(with(0, 3), 0, "Low Latency: none");
    // Without a Spectral band the way adds nothing.
    let mut none = moving(3, 1.0, 1.0);
    none.push((param::SPECTRAL_WAY, 1.0));
    assert_eq!(eq(&none).latency(), 0);
}

/// The filter ways cut a resonance with bells and leave the quiet neighbour alone, as the Linear
/// Phase way does (#1746).
#[test]
fn the_filter_ways_cut_a_resonance_too() {
    for way in [0.0, 1.0] {
        let mut settings = spectral();
        settings.push((param::SPECTRAL_WAY, way));
        let (resonance, neighbour) = resonance_through(&mut eq(&settings), 2_200.0);
        assert!(resonance < -6.0, "way {way}: the resonance is cut: {resonance} dB");
        assert!(neighbour > -2.0, "way {way}: the quiet neighbour is left: {neighbour} dB");
    }
}

/// In the Look-ahead way the output is late by the analysis window's half-sum point, 655 frames at
/// 2048, and so is a band heard alone (#1746).
#[test]
fn the_look_ahead_way_delays_the_sound_by_the_windows_half_sum() {
    for audition in [0.0, 3.0] {
        let mut settings = spectral();
        settings.extend([(param::SPECTRAL_WAY, 1.0), (param::AUDITION, audition)]);
        let mut e = eq(&settings);
        let half = 655;
        let mut block = vec![0.0f32; 2 * (half + 400)];
        block[0] = 1.0;
        block[1] = 1.0;
        e.process(&ProcessContext::default(), &mut block);
        let early = block[..2 * half].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let late = block[2 * half..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(early < 1e-6, "audition {audition}: nothing before the delay, {early}");
        assert!(late > 1e-3, "audition {audition}: the impulse after it, {late}");
    }
}

/// Heard alone with Audition Kind on Detector, a Dynamic band plays what its detector hears: a
/// free range's tone passes, the band's own frequency outside it does not (#1746).
#[test]
fn a_bands_detector_is_heard_alone() {
    let mut settings = moving(3, 1.0, 1.0);
    settings.extend([
        a(3, param::DETECTOR, 1.0),
        a(3, param::DETECT_LOW, 4_000.0),
        a(3, param::DETECT_HIGH, 9_000.0),
        (param::AUDITION, 3.0),
        (param::AUDITION_KIND, 1.0),
    ]);
    // A 2nd-order high pass at 4 kHz and low pass at 9 kHz each take 0.8 dB at 6 kHz.
    let passed = gain_at(&mut eq(&settings), 6_000.0, 0.1);
    assert!((passed + 1.6).abs() < 0.5, "the free range's tone passes: {passed}");
    assert!(gain_at(&mut eq(&settings), 1_000.0, 0.1) < -20.0, "the band's own frequency is not its detector");
    // A keyed band's detector hears the key.
    let mut keyed = moving(3, 1.0, 1.0);
    keyed.extend([a(3, param::TRIGGER, 1.0), (param::AUDITION, 3.0), (param::AUDITION_KIND, 1.0)]);
    let mut quiet = sine(1_000.0, 0.0, 0.0, 44_100);
    eq(&keyed).process_keyed(&ProcessContext::default(), &sine(1_000.0, 0.3, 0.3, 44_100), &mut quiet);
    let heard = level(&quiet, 1_000.0, 0);
    assert!((heard - 0.3).abs() < 0.03, "the key through the band's detector: {heard}");
}

/// Heard alone with Audition Kind on Delta, a Dynamic band plays what its moving gain takes away:
/// with the tone cut by g, what is left over is (1 − g) of it (#1746).
#[test]
fn a_dynamic_bands_delta_is_what_its_moving_gain_takes() {
    let settings = moving(3, 1.0, 1.0);
    let cut = gain_at(&mut eq(&settings), 1_000.0, 0.1);
    assert!(cut < -6.0, "the band cuts the tone: {cut}");
    let mut delta = settings.clone();
    delta.extend([(param::AUDITION, 3.0), (param::AUDITION_KIND, 2.0)]);
    let mut s = sine(1_000.0, 0.1, 0.1, 44_100);
    eq(&delta).process(&ProcessContext::default(), &mut s);
    let removed = level(&s, 1_000.0, 0) / 0.1;
    let expected = 1.0 - 10f64.powf(cut / 20.0);
    assert!((removed - expected).abs() < 0.05, "removed {removed} of the tone, the cut takes {expected}");
    // A Static band removes nothing: it plays its range.
    let mut range = single(3, 2.0, 12.0);
    range.extend([(param::AUDITION, 3.0), (param::AUDITION_KIND, 2.0)]);
    assert!(gain_at(&mut eq(&range), 1_000.0, 0.1).abs() < 0.3, "a Static band's range");
}

/// A Spectral band's Delta, in the Linear Phase way, is what the transform took from the
/// resonance, in time with the output (#1746).
#[test]
fn a_spectral_bands_delta_holds_the_resonance() {
    let mut settings = spectral();
    settings.extend([(param::AUDITION, 3.0), (param::AUDITION_KIND, 2.0)]);
    let mut e = eq(&settings);
    let frames = 96_000;
    let mut signal: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let t = n as f64 / SR;
            let bed: f64 = (1..40).map(|i| 0.004 * (std::f64::consts::TAU * (200.0 * i as f64 + 37.0) * t).sin()).sum();
            let v = (bed + 0.2 * (std::f64::consts::TAU * 2_200.0 * t).sin()) as f32;
            [v, v]
        })
        .collect();
    e.process(&ProcessContext::default(), &mut signal);
    let resonance = level(&signal, 2_200.0, 0) / 0.2;
    let neighbour = level(&signal, 1_637.0, 0) / 0.004;
    assert!(resonance > 0.4, "most of the resonance is what the band takes: {resonance}");
    assert!(neighbour < 0.2, "little of the quiet neighbour: {neighbour}");
}

/// Opening another tab on Windows builds a regular track's EQ deep in the
/// window callback. Leave headroom on the default 1 MiB stack for its callers.
#[test]
fn eq_construction_fits_a_small_stack() {
    let bytes = std::mem::size_of::<Eq>();
    // The overflowing build held 94,616 bytes inline on x64. Guard against putting
    // all 24 bands back into each temporary, even when the optimizer elides copies.
    assert!(bytes <= 80 * 1024, "EQ holds {bytes} bytes inline");
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let mut eq = Eq::with_rate(SR).unwrap();
            assert_eq!(eq.bands.len(), BANDS);
            eq.reset();
        })
        .unwrap()
        .join()
        .unwrap();
}
