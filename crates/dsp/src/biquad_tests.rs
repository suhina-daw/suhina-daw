// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) const SR: f64 = 48_000.0;

/// Gain of a unit sine at `frequency` through `process` once it has settled, from the RMS
/// level, so it does not depend on where the samples fall on the wave.
pub(crate) fn measured_gain(frequency: f64, mut process: impl FnMut(f64) -> f64) -> f64 {
    let frames = SR as usize;
    let mut sum = 0.0f64;
    for n in 0..frames {
        let y = process((std::f64::consts::TAU * frequency * n as f64 / SR).sin());
        if n >= frames / 2 {
            sum += y * y;
        }
    }
    (sum / (frames / 2) as f64 * 2.0).sqrt()
}

fn db(gain: f64) -> f64 {
    20.0 * gain.log10()
}

#[test]
fn lowpass_and_highpass_responses() {
    let lp = Coefficients::lowpass(SR, 1_000.0, BUTTERWORTH_Q);
    assert!((lp.magnitude(SR, 0.0) - 1.0).abs() < 1e-9);
    assert!((db(lp.magnitude(SR, 1_000.0)) + 3.01).abs() < 0.05);
    assert!(db(lp.magnitude(SR, 10_000.0)) < -38.0);
    let hp = Coefficients::highpass(SR, 1_000.0, BUTTERWORTH_Q);
    assert!(hp.magnitude(SR, 0.0) < 1e-9);
    assert!((db(hp.magnitude(SR, 1_000.0)) + 3.01).abs() < 0.05);
    assert!((hp.magnitude(SR, 20_000.0) - 1.0).abs() < 0.01);
}

#[test]
fn running_filter_matches_its_response() {
    let c = Coefficients::lowpass(SR, 500.0, BUTTERWORTH_Q);
    for f in [100.0, 500.0, 2_000.0] {
        let mut filter = Biquad::new(c);
        let measured = measured_gain(f, |x| filter.process(x));
        assert!((measured - c.magnitude(SR, f)).abs() < 0.01, "{f} Hz: {measured}");
    }
}

#[test]
fn peak_and_shelves_reach_their_gain() {
    let peak = Coefficients::peak(SR, 2_000.0, 1.0, 6.0);
    assert!((db(peak.magnitude(SR, 2_000.0)) - 6.0).abs() < 0.01);
    assert!(db(peak.magnitude(SR, 50.0)).abs() < 0.05);
    let low = Coefficients::low_shelf(SR, 200.0, BUTTERWORTH_Q, -12.0);
    assert!((db(low.magnitude(SR, 10.0)) + 12.0).abs() < 0.1);
    assert!(db(low.magnitude(SR, 10_000.0)).abs() < 0.1);
    let high = Coefficients::high_shelf(SR, 5_000.0, BUTTERWORTH_Q, 9.0);
    assert!((db(high.magnitude(SR, 22_000.0)) - 9.0).abs() < 0.2);
    assert!(db(high.magnitude(SR, 50.0)).abs() < 0.05);
}

#[test]
fn shelf_slope_matches_the_standard_shelf_at_one() {
    let standard = Coefficients::low_shelf(SR, 400.0, BUTTERWORTH_Q, -24.0);
    let sloped = Coefficients::low_shelf_with_slope(SR, 400.0, 1.0, -24.0);
    for f in [20.0, 100.0, 400.0, 2_000.0, 16_000.0] {
        assert!((standard.magnitude(SR, f) - sloped.magnitude(SR, f)).abs() < 1e-9, "{f}");
    }
    // Half the gain in decibels at the corner, and a gentler slope still reaches it.
    let gentle = Coefficients::low_shelf_with_slope(SR, 400.0, 0.2, 12.0);
    assert!((db(gentle.magnitude(SR, 400.0)) - 6.0).abs() < 0.3);
    assert!((db(gentle.magnitude(SR, 10.0)) - 12.0).abs() < 0.5);
    let high = Coefficients::high_shelf_with_slope(SR, 400.0, 1.0, -12.0);
    assert!((db(high.magnitude(SR, 400.0)) + 6.0).abs() < 0.3);
    assert!(db(high.magnitude(SR, 10.0)).abs() < 0.5);
    // Slopes above 1 clamp to the standard shelf instead of reaching undamped poles.
    for (sloped, standard) in [
        (
            Coefficients::low_shelf_with_slope(SR, 1_000.0, 2.0, 24.0),
            Coefficients::low_shelf_with_slope(SR, 1_000.0, 1.0, 24.0),
        ),
        (
            Coefficients::high_shelf_with_slope(SR, 1_000.0, 2.0, 24.0),
            Coefficients::high_shelf_with_slope(SR, 1_000.0, 1.0, 24.0),
        ),
    ] {
        for f in [20.0, 500.0, 1_000.0, 4_000.0, 16_000.0] {
            assert!((sloped.magnitude(SR, f) - standard.magnitude(SR, f)).abs() < 1e-9, "{f}");
        }
        let mut filter = Biquad::new(sloped);
        assert!((measured_gain(1_000.0, |x| filter.process(x)) - standard.magnitude(SR, 1_000.0)).abs() < 0.01);
    }
}

#[test]
fn allpass_keeps_every_frequency_level() {
    let ap = Coefficients::allpass(SR, 1_000.0, 2.0);
    for f in [20.0, 100.0, 1_000.0, 5_000.0, 20_000.0] {
        assert!((ap.magnitude(SR, f) - 1.0).abs() < 1e-6, "{f}");
    }
    let mut filter = Biquad::new(ap);
    assert!((measured_gain(1_000.0, |x| filter.process(x)) - 1.0).abs() < 0.01);
    let hostile = Coefficients::allpass(SR, f64::NAN, f64::NAN);
    assert!(hostile.magnitude(SR, 500.0).is_finite());
}

#[test]
fn bandpass_peaks_at_its_frequency() {
    let q = Coefficients::q_for_octaves(1.0);
    assert!((q - 1.414).abs() < 0.001, "{q}");
    let bp = Coefficients::bandpass(SR, 1_000.0, q);
    assert!((bp.magnitude(SR, 1_000.0) - 1.0).abs() < 1e-6);
    // One octave wide: the -3 dB points are half an octave either side.
    let edge = bp.magnitude(SR, 1_000.0 * 2.0f64.sqrt());
    assert!((db(edge) + 3.01).abs() < 0.2, "{}", db(edge));
    assert!(bp.magnitude(SR, 0.0) < 1e-9);
}

#[test]
fn hostile_parameters_give_a_stable_filter() {
    for (f, q, sr) in [(f64::NAN, 1.0, SR), (1e9, 1.0, SR), (-5.0, 0.0, SR), (1_000.0, f64::NAN, 0.0)] {
        let mut filter = Biquad::new(Coefficients::lowpass(sr, f, q));
        let mut out = 0.0;
        for n in 0..10_000 {
            out = filter.process(if n % 2 == 0 { 1.0 } else { -1.0 });
            assert!(out.is_finite());
        }
        assert!(out.abs() < 100.0);
    }
    let c = Coefficients::peak(SR, 1_000.0, 1.0, f64::INFINITY);
    assert!(c.magnitude(SR, 1_000.0).is_finite());
    // Rates outside the shared 1..768 kHz range use the 48 kHz fallback instead of
    // collapsing a low-pass at a huge rate to zero.
    let huge = Coefficients::lowpass(1e12, 1_000.0, 1.0);
    assert!((huge.magnitude(1e12, 0.0) - 1.0).abs() < 1e-6);
    assert!(huge.magnitude(1e12, 1_000.0) > 0.5);
    // Twice the highest device rate is designed at that rate, not the 48 kHz fallback.
    let oversampled = Coefficients::lowpass(768_000.0, 1_000.0, BUTTERWORTH_Q);
    assert!((db(oversampled.magnitude(768_000.0, 1_000.0)) + 3.01).abs() < 0.05);
}

#[test]
fn broken_input_does_not_stick() {
    let mut filter = Biquad::new(Coefficients::lowpass(SR, 250.0, 1.3));
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e30, -1e300] {
        filter.process(x);
    }
    let mut out = 0.0;
    for n in 0..100 {
        out = filter.process((n as f64 * 0.05).sin());
    }
    assert!(out.is_finite() && out.abs() < 2.0, "{out}");
}

#[test]
fn decaying_state_flushes_to_zero() {
    let mut filter = Biquad::new(Coefficients::lowpass(SR, 100.0, BUTTERWORTH_Q));
    filter.process(1.0);
    for _ in 0..200_000 {
        filter.process(0.0);
    }
    assert_eq!((filter.z1, filter.z2), (0.0, 0.0));
}
