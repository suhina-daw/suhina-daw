// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SR: f64 = 48_000.0;

fn settings(kind: FilterKind, cutoff: f64, resonance: f64) -> SynthFilterSettings {
    SynthFilterSettings { sample_rate: SR, kind, cutoff, resonance, high_pass: 10.0 }
}

fn gain_at(kind: FilterKind, cutoff: f64, resonance: f64, hz: f64) -> f64 {
    let mut filter = SynthFilter::new();
    filter.set(&settings(kind, cutoff, resonance));
    let mut peak = 0.0f64;
    for n in 0..48_000 {
        let x = (std::f64::consts::TAU * hz * n as f64 / SR).sin();
        let y = filter.process(x);
        if n >= 24_000 {
            peak = peak.max(y.abs());
        }
    }
    peak
}

fn db(kind: FilterKind, cutoff: f64, resonance: f64, low_hz: f64, high_hz: f64) -> f64 {
    20.0 * (gain_at(kind, cutoff, resonance, high_hz) / gain_at(kind, cutoff, resonance, low_hz)).log10()
}

#[test]
fn standard_filter_modes_shape_their_slopes() {
    // Low-pass: flat below cutoff, falling above it.
    let lowpass = db(FilterKind::LowPass, 1_000.0, 0.0, 100.0, 4_000.0);
    assert!(lowpass < -20.0 && lowpass > -30.0, "low-pass falls {lowpass} dB");
    assert!((gain_at(FilterKind::LowPass, 1_000.0, 0.0, 100.0) - 1.0).abs() < 0.05);

    // High-pass: cut below cutoff, passing above it.
    let highpass = db(FilterKind::HighPass, 1_000.0, 0.0, 100.0, 4_000.0);
    assert!(highpass > 35.0 && highpass < 45.0, "high-pass rises {highpass} dB");
    assert!((gain_at(FilterKind::HighPass, 1_000.0, 0.0, 4_000.0) - 1.0).abs() < 0.05);

    // Band-pass: peak at cutoff and falling on both sides.
    let band_low = db(FilterKind::BandPass, 1_000.0, 0.0, 100.0, 1_000.0);
    let band_high = db(FilterKind::BandPass, 1_000.0, 0.0, 4_000.0, 1_000.0);
    assert!(band_low > 10.0 && band_high > 6.0, "band-pass rises {band_low}/{band_high} dB");

    // Notch: a null at cutoff with both sides passing.
    let notch_at_cutoff = gain_at(FilterKind::Notch, 1_000.0, 0.0, 1_000.0);
    let notch_low = gain_at(FilterKind::Notch, 1_000.0, 0.0, 100.0);
    let notch_high = gain_at(FilterKind::Notch, 1_000.0, 0.0, 4_000.0);
    assert!(notch_at_cutoff < 0.1, "notch at cutoff {notch_at_cutoff}");
    assert!(notch_low > 0.8 && notch_high > 0.8, "notch sides {notch_low}, {notch_high}");

    // The 24 dB/octave low-pass is flat below cutoff and falls roughly twice as steeply as the
    // 12 dB/octave mode.
    let lowpass24 = db(FilterKind::LowPass24, 1_000.0, 0.0, 100.0, 4_000.0);
    assert!(
        lowpass24 < lowpass * 1.8 && lowpass24 > lowpass * 2.2 - 4.0,
        "24 dB low-pass falls {lowpass24} dB vs {lowpass} dB"
    );
    assert!((gain_at(FilterKind::LowPass24, 1_000.0, 0.0, 100.0) - 1.0).abs() < 0.05);
}

#[test]
fn high_pass_cuts_below_its_corner_and_leaves_highs() {
    let measure = |hz: f64| {
        let mut filter = SynthFilter::new();
        filter.set(&SynthFilterSettings {
            sample_rate: SR,
            kind: FilterKind::LowPass,
            cutoff: 20_000.0,
            resonance: 0.0,
            high_pass: 1_000.0,
        });
        let mut peak = 0.0f64;
        for n in 0..48_000 {
            let x = (std::f64::consts::TAU * hz * n as f64 / SR).sin();
            let y = filter.process(x);
            if n >= 24_000 {
                peak = peak.max(y.abs());
            }
        }
        peak
    };
    let low = measure(50.0);
    let high = measure(5_000.0);
    assert!(low < 0.02, "{low}");
    assert!(high > 0.9, "{high}");
}

#[test]
fn response_magnitude_matches_the_modes_and_stays_finite() {
    for kind in FilterKind::ALL {
        let at_cutoff = response_magnitude(kind, 1_000.0, 0.5, SR, 1_000.0);
        assert!(at_cutoff.is_finite() && at_cutoff >= 0.0, "{kind:?} at cutoff {at_cutoff}");
        let beside =
            response_magnitude(kind, 1_000.0, 0.5, SR, 200.0) + response_magnitude(kind, 1_000.0, 0.5, SR, 5_000.0);
        assert!(beside > 0.0, "{kind:?} has a response beside cutoff");
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1e9] {
            let magnitude = response_magnitude(kind, value, value, value, value);
            assert!(magnitude.is_finite(), "{kind:?} response for {value}");
        }
    }
    assert!(
        response_magnitude(FilterKind::LowPass, 1_000.0, 0.0, SR, 4_000.0)
            < response_magnitude(FilterKind::LowPass, 1_000.0, 0.0, SR, 100.0) * 0.1
    );
    assert!(
        response_magnitude(FilterKind::LowPass24, 1_000.0, 0.0, SR, 4_000.0)
            < response_magnitude(FilterKind::LowPass24, 1_000.0, 0.0, SR, 100.0) * 0.015
    );
    assert!(
        response_magnitude(FilterKind::HighPass, 1_000.0, 0.0, SR, 100.0)
            < response_magnitude(FilterKind::HighPass, 1_000.0, 0.0, SR, 4_000.0) * 0.1
    );
    assert!(response_magnitude(FilterKind::Notch, 1_000.0, 0.0, SR, 1_000.0) < 1e-3);
}

#[test]
fn resonance_builds_a_bounded_peak_and_self_oscillates() {
    for kind in FilterKind::ALL {
        let quiet = gain_at(kind, 1_000.0, 0.0, 1_000.0);
        let resonant = gain_at(kind, 1_000.0, 0.75, 1_000.0);
        assert!(resonant > quiet * 1.4, "{kind:?} resonance {resonant} vs {quiet}");
        let mut filter = SynthFilter::new();
        filter.set(&settings(kind, 440.0, 1.1));
        filter.excite(0.3);
        let mut peak = 0.0f64;
        for _ in 0..96_000 {
            let y = filter.process(0.0);
            peak = peak.max(y.abs());
        }
        assert!(peak > 0.01 && peak < 4.0, "{kind:?} self-oscillation peak {peak}");
    }
}

#[test]
fn zero_damping_at_cutoff_is_a_finite_peak_not_a_null() {
    for kind in [FilterKind::LowPass, FilterKind::LowPass24, FilterKind::HighPass, FilterKind::BandPass] {
        for cutoff in [20.0, 20_000.0] {
            let peak = response_magnitude(kind, cutoff, 1.0, SR, cutoff);
            assert_eq!(peak, RESPONSE_PEAK, "{kind:?} at {cutoff} Hz");
        }
    }
    assert_eq!(response_magnitude(FilterKind::Notch, 20.0, 1.0, SR, 20.0), 0.0);
}

#[test]
fn hostile_settings_and_inputs_stay_finite() {
    let mut filter = SynthFilter::new();
    for kind in FilterKind::ALL {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, 1.3, 1e9] {
            filter.set(&SynthFilterSettings {
                sample_rate: value,
                kind,
                cutoff: value,
                resonance: value,
                high_pass: value,
            });
            for x in [0.5, -0.5, 1e6, f64::NAN, f64::INFINITY] {
                let y = filter.process(x);
                assert!(y.is_finite(), "{kind:?} settings {value} input {x}");
            }
        }
    }
}
