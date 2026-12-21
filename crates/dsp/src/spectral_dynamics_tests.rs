// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const RATE: f64 = 48_000.0;

fn tone(hz: f64, amplitude: f64, n: usize) -> f64 {
    amplitude * (std::f64::consts::TAU * hz * n as f64 / RATE).sin()
}

/// The amplitude of `hz` in the second half of `signal`.
fn level(signal: &[f64], hz: f64) -> f64 {
    let half = &signal[signal.len() / 2..];
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in half.iter().enumerate() {
        let w = std::f64::consts::TAU * hz * (n + signal.len() / 2) as f64 / RATE;
        re += x * w.cos();
        im += x * w.sin();
    }
    2.0 * re.hypot(im) / half.len() as f64
}

fn run(block: &mut SpectralDynamics, frames: usize, f: impl Fn(usize) -> f64) -> Vec<f64> {
    (0..frames)
        .map(|n| {
            let x = f(n);
            block.process([x, x], None)[0]
        })
        .collect()
}

#[test]
fn with_nothing_moving_it_is_a_pure_delay() {
    let mut block = SpectralDynamics::new(RATE);
    let input: Vec<f64> = (0..20_000).map(|n| tone(440.0, 0.3, n) + tone(3_000.0, 0.1, n)).collect();
    let output: Vec<f64> = input.iter().map(|&x| block.process([x, x], None)[0]).collect();
    let worst = (FRAME * 2..input.len()).map(|n| (output[n] - input[n - FRAME]).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-4, "the output is the input FRAME frames later: {worst}");
}

#[test]
fn a_resonance_inside_the_band_is_cut_and_its_neighbours_are_not() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(
        0,
        Settings {
            on: true,
            frequency: 2_000.0,
            q: 0.5,
            range: -12.0,
            threshold: -60.0,
            density: 0.9,
            tilt: false,
            ..Settings::default()
        },
    );
    // Quiet noise-like bed of many tones, one loud resonance at 2.2 kHz.
    let bed = |n: usize| (1..40).map(|i| tone(200.0 * i as f64 + 37.0, 0.004, n)).sum::<f64>();
    let out = run(&mut block, 96_000, |n| bed(n) + tone(2_200.0, 0.2, n));
    let resonance = 20.0 * (level(&out, 2_200.0) / 0.2).log10();
    assert!(resonance < -6.0, "the resonance is cut: {resonance} dB");
    let neighbour = 20.0 * (level(&out, 1_637.0) / 0.004).log10();
    assert!(neighbour > -2.0, "a quiet neighbour in the band is left alone: {neighbour} dB");
    assert!(block.live(0).iter().any(|g| *g < -6.0), "the live cut shows it");
}

/// A dense bed of tones 37 Hz apart over 1 – 4 kHz, each 0.01 (−40 dBFS), and a resonance of
/// 0.06 (−24.4 dBFS) at 2.21 kHz: as a mix's band holds it, every bin under −24 dBFS while
/// the band itself is over it.
fn mix(n: usize) -> f64 {
    (0..81).map(|i| tone(1_000.0 + 37.0 * i as f64 + 3.0, 0.01, n)).sum::<f64>() + tone(2_210.0, 0.06, n)
}

fn mix_band(threshold: f64) -> Settings {
    Settings {
        on: true,
        frequency: 2_000.0,
        q: 0.5,
        range: -12.0,
        threshold,
        density: 0.5,
        tilt: false,
        ..Settings::default()
    }
}

#[test]
fn the_threshold_is_the_bands_level_not_a_bins() {
    // At −24 dB, each bin of the mix lies under the threshold; the band as a whole is over it,
    // so the resonance is cut by about as much as it rises past its neighbours.
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, mix_band(-24.0));
    let out = run(&mut block, 96_000, mix);
    let resonance = 20.0 * (level(&out, 2_210.0) / 0.06).log10();
    assert!(resonance < -3.0, "the resonance is cut with the band over its threshold: {resonance} dB");
}

/// With the band far over a low threshold, a resonance is cut by about the whole range: the
/// range is how far it goes, not how far the resonance rises past its neighbours.
#[test]
fn far_over_a_low_threshold_a_resonance_takes_the_whole_range() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, Settings { range: -18.0, ..mix_band(-60.0) });
    let out = run(&mut block, 96_000, mix);
    let resonance = 20.0 * (level(&out, 2_210.0) / 0.06).log10();
    assert!(resonance < -12.0, "the resonance goes most of the 18 dB: {resonance} dB");
    let bed = 20.0 * (level(&out, 1_299.0) / 0.01).log10();
    assert!(bed > -3.0, "the bed, which does not stand out, stays near where it was: {bed} dB");
}

#[test]
fn a_bin_stands_out_over_a_soft_step() {
    assert_eq!(stands_out(3.0), 0.0, "a few dB over the mean is ripple");
    assert_eq!(stands_out(14.0), 1.0);
    assert!(stands_out(8.0) < stands_out(10.0));
}

#[test]
fn a_band_under_its_threshold_moves_nothing() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, mix_band(-3.0));
    let out = run(&mut block, 96_000, mix);
    let resonance = 20.0 * (level(&out, 2_210.0) / 0.06).log10();
    assert!(resonance > -0.5, "the band is under −3 dB, so nothing moves: {resonance} dB");
    assert!(block.live(0).iter().all(|g| g.abs() < 0.1));
}

#[test]
fn a_band_opens_over_a_soft_knee_around_its_threshold() {
    assert_eq!(opening(-3.0), 0.0);
    assert_eq!(opening(3.0), 1.0);
    assert!((opening(0.0) - 0.5).abs() < 1e-12);
    assert!(opening(-1.0) < opening(1.0));
}

#[test]
fn a_band_off_or_with_no_range_moves_nothing() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, Settings { on: true, range: 0.0, threshold: -80.0, ..Settings::default() });
    let out = run(&mut block, 48_000, |n| tone(1_000.0, 0.5, n));
    assert!((level(&out, 1_000.0) / 0.5 - 1.0).abs() < 0.01);
    assert!(block.live(0).iter().all(|g| *g == 0.0));
}

#[test]
fn low_density_spreads_a_cut_wider_than_high_density() {
    let width = |density: f64| {
        let mut block = SpectralDynamics::new(RATE);
        block.set(
            0,
            Settings {
                on: true,
                frequency: 2_000.0,
                q: 0.3,
                range: -12.0,
                threshold: -60.0,
                density,
                tilt: false,
                ..Settings::default()
            },
        );
        let bed = |n: usize| (1..40).map(|i| tone(200.0 * i as f64 + 37.0, 0.004, n)).sum::<f64>();
        run(&mut block, 48_000, |n| bed(n) + tone(2_200.0, 0.2, n));
        block.live(0).iter().filter(|g| **g < -1.0).count()
    };
    let (wide, narrow) = (width(0.1), width(0.9));
    assert!(narrow >= 1, "a narrow cut still shows");
    assert!(wide > narrow, "low density spreads the cut: {wide} points against {narrow}");
}

#[test]
fn a_bins_times_are_faster_in_the_highs() {
    assert!((bin_time(0.01, 1_000.0) - 0.01).abs() < 1e-12, "the band's time is its time at 1 kHz");
    assert!(bin_time(0.01, 10_000.0) < 0.004, "about three times as fast at 10 kHz");
    assert!(bin_time(0.01, 100.0) > 0.03, "about three times as slow at 100 Hz");
    assert_eq!(bin_time(0.01, 10.0), bin_time(0.01, 40.0), "held below 40 Hz");
}

#[test]
fn a_smoothed_notch_keeps_its_depth_in_the_middle_and_softens_its_edges() {
    let mut gains = [0.0f32, 0.0, -12.0, -12.0, -12.0, 0.0, 0.0];
    smooth_across(&mut gains);
    assert_eq!(gains[3], -12.0);
    assert_eq!(gains[2], -9.0);
    assert_eq!(gains[1], -3.0);
    assert_eq!(gains[0], 0.0, "the ends are left as they are");
}

#[test]
fn shapes_weigh_their_own_bins() {
    assert!((shape_weight(Shape::Bell, 1_000.0, 1_000.0, 1.0) - 1.0).abs() < 1e-9);
    assert!(shape_weight(Shape::Bell, 4_000.0, 1_000.0, 2.0) < 0.05);
    assert!(shape_weight(Shape::LowShelf, 100.0, 1_000.0, 1.0) > 0.99);
    assert!(shape_weight(Shape::HighShelf, 100.0, 1_000.0, 1.0) < 0.01);
}

/// Soft decides by how far a bin stands out alone: the same mix 40 dB quieter has its resonance
/// cut as deep, where Hard, with its threshold over the quiet band, moves nothing (#1746).
#[test]
fn soft_cuts_a_resonance_at_any_level_and_hard_by_its_threshold() {
    let cut = |soft: bool, gain: f64| {
        let mut block = SpectralDynamics::new(RATE);
        block.set(0, Settings { soft, ..mix_band(-30.0) });
        let out = run(&mut block, 96_000, |n| gain * mix(n));
        20.0 * (level(&out, 2_210.0) / (0.06 * gain)).log10()
    };
    let (loud, quiet) = (cut(true, 1.0), cut(true, 0.01));
    assert!(loud < -9.0 && quiet < -9.0, "Soft: the whole range at either level, {loud} and {quiet} dB");
    assert!(cut(false, 0.01) > -0.5, "Hard: the quiet band is under its threshold");
}

/// A free detector reads the band's level over its own range: with nothing there the band stays
/// shut, and a loud tone there opens it, so the resonance in the band is cut (#1746).
#[test]
fn a_free_detector_opens_the_band_from_its_own_range() {
    let cut = |with_low_tone: bool| {
        let mut block = SpectralDynamics::new(RATE);
        block.set(0, Settings { detect: Some((100.0, 300.0)), ..mix_band(-30.0) });
        let low = if with_low_tone { 0.3 } else { 0.0 };
        let out = run(&mut block, 96_000, |n| mix(n) + tone(200.0, low, n));
        20.0 * (level(&out, 2_210.0) / 0.06).log10()
    };
    assert!(cut(false) > -0.5, "nothing in 100 – 300 Hz: the band stays shut");
    assert!(cut(true) < -3.0, "a loud tone there opens it");
}

/// The automatic threshold sits over the band's own averaged level: the mix's onset is cut, and
/// once the average has caught up the steady band is under it (#1746).
#[test]
fn the_automatic_threshold_follows_the_bands_level() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, Settings { auto_threshold: true, ..mix_band(0.0) });
    let early = run(&mut block, 9_600, mix);
    assert!(block.live(0).iter().any(|g| *g < -3.0), "the onset is far over the band's average");
    let late = run(&mut block, 480_000, |n| mix(n + early.len()));
    assert!(block.live(0).iter().all(|g| g.abs() < 0.5), "ten seconds on, nothing moves");
    assert!((20.0 * (level(&late, 2_210.0) / 0.06).log10()).abs() < 0.5);
}

/// The automatic times let a cut go faster than a long release set by hand (#1746).
#[test]
fn the_automatic_times_let_go_faster_than_a_long_release() {
    let after = |auto_times: bool| {
        let mut block = SpectralDynamics::new(RATE);
        block.set(0, Settings { auto_times, release: 2.0, ..mix_band(-60.0) });
        run(&mut block, 48_000, mix);
        // The resonance stops: how deep the cut still is half a second on.
        run(&mut block, 24_000, |n| mix(n) - tone(2_210.0, 0.06, n));
        // The live points around 2.21 kHz.
        let at =
            ((2_210.0f64 / LIVE_RANGE.0).ln() / (LIVE_RANGE.1 / LIVE_RANGE.0).ln() * (LIVE_POINTS - 1) as f64) as usize;
        block.live(0)[at - 1..=at + 1].iter().copied().fold(0.0f32, f32::min)
    };
    let (auto, manual) = (after(true), after(false));
    assert!(auto > manual + 3.0, "auto has let go ({auto} dB), a 2 s release has not ({manual} dB)");
}

#[test]
fn a_free_range_hears_its_own_bins() {
    assert!(free_weight(1_000.0, 200.0, 5_000.0) > 0.99);
    assert!(free_weight(50.0, 200.0, 5_000.0) < 0.01);
    assert!(free_weight(20_000.0, 200.0, 5_000.0) < 0.01);
    assert!((free_weight(200.0, 200.0, 5_000.0) - 0.5).abs() < 0.01, "half the power at the corner");
}

/// The tilt weighs the detector by 3 dB per octave around 1 kHz: a Hard band at 8 kHz, under
/// its threshold without it, is over it with its 9 dB, and its resonance is cut (#1746).
#[test]
fn the_tilt_makes_the_highs_move_more() {
    let bed = |n: usize| (0..100).map(|i| tone(6_000.0 + 37.0 * i as f64 + 3.0, 0.01, n)).sum::<f64>();
    let cut = |tilt: bool| {
        let mut block = SpectralDynamics::new(RATE);
        block.set(0, Settings { frequency: 8_000.0, threshold: -15.0, tilt, ..mix_band(0.0) });
        let out = run(&mut block, 96_000, |n| bed(n) + tone(8_210.0, 0.06, n));
        20.0 * (level(&out, 8_210.0) / 0.06).log10()
    };
    let (with, without) = (cut(true), cut(false));
    assert!(with < without - 3.0, "tilted {with} dB against {without} dB");
}

/// The resolution sets the frame and, with the way, the delay: Linear Phase delays by the frame,
/// Look-ahead by its window's half-sum point (about a third of the frame), Low Latency not at
/// all; a length between two resolutions takes the next (#1746).
#[test]
fn the_resolution_and_the_way_set_the_delay() {
    assert_eq!(SpectralDynamics::with(RATE, 4096, Way::LinearPhase).latency(), 4096);
    assert_eq!(SpectralDynamics::with(RATE, 4096, Way::LookAhead).latency(), 1311);
    assert_eq!(SpectralDynamics::with(RATE, 2048, Way::LookAhead).latency(), 655);
    assert_eq!(SpectralDynamics::with(RATE, 4096, Way::LowLatency).latency(), 0);
    assert_eq!(SpectralDynamics::with(RATE, 1000, Way::LinearPhase).frame(), 1024);
    assert_eq!(SpectralDynamics::with(RATE, 100_000, Way::LinearPhase).frame(), 8192);
    // Linear Phase at 4096 is a pure delay of 4096 where nothing moves.
    let mut block = SpectralDynamics::with(RATE, 4096, Way::LinearPhase);
    let input: Vec<f64> = (0..30_000).map(|n| tone(440.0, 0.3, n)).collect();
    let output: Vec<f64> = input.iter().map(|&x| block.process([x, x], None)[0]).collect();
    let worst = (8192..input.len()).map(|n| (output[n] - input[n - 4096]).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-4, "{worst}");
}

/// The filter ways' window leans to the newest frames: its half-sum point is about a third of the
/// frame back, where the square-root Hann's is half of it; Linear Phase keeps the square-root Hann
/// it transforms back with.
#[test]
fn the_filter_ways_window_leans_to_the_newest_frames() {
    for frame in RESOLUTIONS {
        let leaning = half_sum(&analysis_window(frame, Way::LowLatency));
        let hann = half_sum(&analysis_window(frame, Way::LinearPhase));
        assert!(hann.abs_diff(frame / 2) <= 1, "{frame}: the square-root Hann's is half the frame: {hann}");
        assert!(leaning * 3 < frame + frame / 8, "{frame}: about a third: {leaning}");
        assert_eq!(analysis_window(frame, Way::LookAhead), analysis_window(frame, Way::LowLatency));
    }
    let window = analysis_window(FRAME, Way::LowLatency);
    let peak = window.iter().enumerate().fold((0, 0.0f32), |m, (i, &w)| if w > m.1 { (i, w) } else { m });
    assert_eq!(peak.0, FRAME - FRAME / 8, "the peak a hop before the newest frame");
    assert!(window[0] < 1e-6 && window[FRAME - 1] < 1e-3, "both ends near nothing");
}

/// A band reads a sine's level the same through either window: its summed powers are turned
/// into a level by the window's own energy, not the square-root Hann's.
#[test]
fn every_way_reads_a_bands_level_alike() {
    let average = |way: Way| {
        let mut block = SpectralDynamics::with(RATE, FRAME, way);
        block.set(0, Settings { on: true, frequency: 1_000.0, q: 0.71, tilt: false, ..Settings::default() });
        // The average follows over a second: six of them leave it within a hundredth of a dB.
        run(&mut block, 6 * 48_000, |n| tone(1_000.0, 0.25, n));
        10.0 * block.bands[0].average.log10()
    };
    let (linear, low) = (average(Way::LinearPhase), average(Way::LowLatency));
    // A sine of amplitude 0.25 has a mean square of 0.03125, −15.05 dB.
    assert!((linear + 15.05).abs() < 0.3, "Linear Phase: {linear} dB");
    assert!((low - linear).abs() < 0.3, "Low Latency {low} dB, Linear Phase {linear} dB");
}

/// How many frames after a resonance starts over a steady bed band 0's cut at it reaches `depth`
/// dB, in `way`.
fn onset_lag(way: Way, depth: f32) -> usize {
    let mut block = SpectralDynamics::with(RATE, FRAME, way);
    block.set(0, Settings { range: -12.0, ..mix_band(-60.0) });
    let bed = |n: usize| (0..81).map(|i| tone(1_000.0 + 37.0 * i as f64 + 3.0, 0.01, n)).sum::<f64>();
    let onset = 48_000;
    run(&mut block, onset, bed);
    let bin = (2_210.0 * FRAME as f64 / RATE).round() as usize;
    (0..FRAME * 4)
        .find(|&n| {
            let x = bed(onset + n) + tone(2_210.0, 0.06, n);
            block.process([x, x], None);
            block.bands[0].gains[bin - 1..=bin + 1].iter().any(|g| *g <= -depth)
        })
        .unwrap_or(FRAME * 4)
}

/// A resonance that starts is cut sooner in the filter ways than the Linear Phase analysis finds
/// it: their window leans to the newest frames and their bins' levels rise at once, so the cut is
/// 3 dB deep 384 frames (8 ms) after the onset at 2048 frames, where through the square-root Hann
/// and a level that rises over its average it took 1152 (24 ms).
#[test]
fn the_filter_ways_cut_a_resonance_that_starts_sooner() {
    let (low, linear) = (onset_lag(Way::LowLatency, 3.0), onset_lag(Way::LinearPhase, 3.0));
    assert!(low <= 960, "Low Latency: 3 dB down {low} frames after the onset");
    assert!(low + 256 <= linear, "Low Latency {low} frames, the Linear Phase analysis {linear}");
    assert_eq!(onset_lag(Way::LookAhead, 3.0), low, "Look-ahead analyses as Low Latency does");
}

/// In the filter ways the block hands the sound back as it came and fits bells to each band's cut:
/// the resonance gets a bell near its frequency, as deep as the cut (#1746).
#[test]
fn the_filter_ways_fit_bells_to_a_resonance() {
    for way in [Way::LowLatency, Way::LookAhead] {
        let mut block = SpectralDynamics::with(RATE, FRAME, way);
        block.set(0, Settings { range: -12.0, ..mix_band(-60.0) });
        let mut hops = block.hops();
        for n in 0..96_000 {
            let x = mix(n);
            assert_eq!(block.process([x, x], None), [x, x], "{way:?}: the sound comes back as it went in");
            hops = block.hops();
        }
        assert!(hops > 300, "a transform every 256 frames");
        let bells = block.bells(0);
        let near =
            bells.iter().filter(|b| (b.frequency / 2_210.0).log2().abs() < 0.1).fold(0.0f64, |m, b| m.min(b.gain_db));
        assert!(near < -6.0, "{way:?}: a bell at the resonance: {bells:?}");
    }
}

/// A fitted bell takes a notch's frequency, depth and width; what is left after it is taken out
/// fits no more bells (#1746).
#[test]
fn a_fitted_bell_takes_a_notchs_shape() {
    let mut block = SpectralDynamics::with(RATE, FRAME, Way::LowLatency);
    block.set(0, Settings { on: true, ..Settings::default() });
    let (center, q, depth) = (3_000.0, 4.0, -10.0);
    let frequencies = block.frequencies.clone();
    if let Some(band) = block.bands.get_mut(0) {
        for (gain, f) in band.gains.iter_mut().zip(&frequencies) {
            let ratio = (f / center).max(1e-9);
            let x = q * (ratio - 1.0 / ratio);
            *gain = (depth / (1.0 + x * x)) as f32;
        }
    }
    block.fit(0);
    let bells = block.bells(0);
    let fitted: Vec<&Bell> = bells.iter().filter(|b| b.gain_db != 0.0).collect();
    assert_eq!(fitted.len(), 1, "one notch, one bell: {bells:?}");
    let bell = fitted[0];
    assert!((bell.frequency / center - 1.0).abs() < 0.01, "{bell:?}");
    assert!((bell.gain_db - depth).abs() < 0.3, "{bell:?}");
    assert!((bell.q / q - 1.0).abs() < 0.15, "{bell:?}");
}

#[test]
fn a_band_off_has_no_bells() {
    let mut block = SpectralDynamics::with(RATE, FRAME, Way::LookAhead);
    block.set(0, Settings { range: -12.0, ..mix_band(-60.0) });
    run(&mut block, 48_000, mix);
    assert!(block.bells(0).iter().any(|b| b.gain_db != 0.0));
    block.set(0, Settings { on: false, ..mix_band(-60.0) });
    assert!(block.bells(0).iter().all(|b| b.gain_db == 0.0));
}

/// Listening to what a band removes: the output plus what the band removed is the input again,
/// in time with the output, so the delta of a cut resonance is the resonance's lost part (#1746).
#[test]
fn a_bands_delta_is_what_it_removed() {
    let mut block = SpectralDynamics::new(RATE);
    block.set(0, Settings { range: -12.0, ..mix_band(-60.0) });
    block.set_delta(Some(0));
    let frames = 96_000;
    let (mut out, mut delta) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    for n in 0..frames {
        let x = mix(n);
        out.push(block.process([x, x], None)[0]);
        delta.push(block.delta()[0]);
    }
    let whole: Vec<f64> = out.iter().zip(&delta).map(|(o, d)| o + d).collect();
    let input: Vec<f64> = (0..frames).map(|n| if n >= FRAME { mix(n - FRAME) } else { 0.0 }).collect();
    let worst = (frames / 2..frames).map(|n| (whole[n] - input[n]).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-3, "output and delta make the input again: {worst}");
    let lost = level(&delta, 2_210.0) / 0.06;
    assert!(lost > 0.5, "most of the resonance is in the delta: {lost}");
    block.set_delta(None);
    run(&mut block, 4_096, mix);
    assert_eq!(block.delta(), [0.0, 0.0], "no band, no delta");
}

/// A chord of detuned saws: two notes of seven voices each, their partials beating against each
/// other as a pad's do, and a band over its middle. Its cut moves with the chord, not with every
/// beat: the bins' levels are averaged before they are compared, and read from one transform
/// alone the cut moved a third again as much from hop to hop (#1746). The filter ways, whose
/// levels rise at once and fall over the average, hold the cut as steady.
#[test]
fn a_detuned_chord_gets_a_steady_cut() {
    for way in [Way::LinearPhase, Way::LowLatency] {
        detuned_chord_cut(way);
    }
}

fn detuned_chord_cut(way: Way) {
    let mut block = SpectralDynamics::with(RATE, FRAME, way);
    block.set(
        0,
        Settings { on: true, frequency: 1_000.0, q: 0.3, range: -12.0, threshold: -60.0, ..Settings::default() },
    );
    let voices = [-0.011, -0.006, -0.002, 0.0, 0.003, 0.007, 0.012];
    let saw =
        |hz: f64, amplitude: f64, n: usize| (1..30).map(|h| tone(hz * h as f64, amplitude / h as f64, n)).sum::<f64>();
    let chord = |n: usize| {
        voices.iter().map(|d| saw(220.0 * (1.0 + d), 0.02, n) + saw(329.6 * (1.0 - d), 0.015, n)).sum::<f64>()
    };
    let mut before: Option<[f32; LIVE_POINTS]> = None;
    let (mut moved, mut depth, mut hops) = (0.0f64, 0.0f64, 0usize);
    for n in 0..4 * 48_000 {
        let x = chord(n);
        block.process([x, x], None);
        if n >= 48_000 && n % 256 == 0 {
            let now = block.live(0);
            if let Some(before) = before {
                moved += before.iter().zip(&now).map(|(a, b)| f64::from((a - b).abs())).sum::<f64>();
                depth += now.iter().map(|g| f64::from(g.abs())).sum::<f64>();
                hops += 1;
            }
            before = Some(now);
        }
    }
    let (moved, depth) = (moved / (hops * LIVE_POINTS) as f64, depth / (hops * LIVE_POINTS) as f64);
    assert!(depth > 0.5, "{way:?}: the chord's peaks are cut: {depth} dB on average");
    assert!(moved < 0.035 * depth, "{way:?}: the cut moves {moved} dB a hop at {depth} dB deep");
}

/// One non-finite sample, in the input or the key, does not stop a band: it cuts the resonance
/// again once the sample has passed.
#[test]
fn left_right_bands_apply_before_mid_side_bands() {
    let mut block = SpectralDynamics::with(RATE, 1024, Way::LinearPhase);
    let k = 10;
    block.spectra[0][k] = Complex::new(2.0, 0.0);
    block.spectra[1][k] = Complex::new(0.0, 0.0);
    block.bands[0].settings = Settings { on: true, place: Place::Side, ..Settings::default() };
    block.bands[0].factors[k] = 2.0;
    block.bands[1].settings = Settings { on: true, place: Place::Left, ..Settings::default() };
    block.bands[1].factors[k] = 0.5;
    block.apply();
    // Left gain first: (2, 0) -> (1, 0). Then Side gain 2: M = 0.5, S = 0.5 -> (1.5, -0.5).
    assert!((block.spectra[0][k].re - 1.5).abs() < 1e-6, "{:?}", block.spectra[0][k]);
    assert!((block.spectra[1][k].re + 0.5).abs() < 1e-6, "{:?}", block.spectra[1][k]);
}

#[test]
fn turning_a_band_off_before_its_analysis_leaves_its_cut_clear() {
    let mut block = SpectralDynamics::with(RATE, 1024, Way::LinearPhase);
    let settings = Settings {
        on: true,
        frequency: 1_000.0,
        q: 0.5,
        range: -12.0,
        threshold: -60.0,
        soft: true,
        attack: 0.0,
        release: 0.0,
        density: 0.9,
        tilt: false,
        ..Settings::default()
    };
    block.set(1, settings);
    let hop = block.hop;
    for n in 0..hop {
        let x = tone(1_000.0, 0.5, n);
        block.process([x, x], None);
    }
    block.set(1, Settings { on: false, ..settings });
    let x = tone(1_000.0, 0.5, hop);
    block.process([x, x], None);
    assert!(block.live(1).iter().all(|g| *g == 0.0), "a switched-off band's pending analysis must not restore its cut");
    assert!(block.bells(1).iter().all(|b| b.gain_db == 0.0));
}

#[test]
fn a_cliff_holds_the_reference_twelve_db_below_the_louder_side() {
    let cliff = 10f64.powf(-CLIFF_DB / 10.0);
    for spread in [6.0, 12.0, 15.0, 24.0, 30.0, 36.0] {
        let loud = 1.0f64;
        let quiet = 10f64.powf(-spread / 10.0);
        let got = reference_power(quiet, loud, cliff);
        // The mean is used unless it would lie more than 12 dB below the louder side.
        let want = 10f64.powf((-spread / 2.0).max(-CLIFF_DB) / 10.0);
        assert!((10.0 * (got / want).log10()).abs() < 1e-9, "spread {spread}: {got} against {want}");
    }
}

#[test]
fn spectral_band_frequency_is_held_below_nyquist() {
    let run = |frequency: f64| {
        let mut block = SpectralDynamics::with(8_000.0, 1024, Way::LinearPhase);
        block.set(
            0,
            Settings {
                on: true,
                shape: Shape::HighShelf,
                frequency,
                q: 0.71,
                range: -12.0,
                threshold: -60.0,
                attack: 0.0,
                release: 0.0,
                density: 0.5,
                tilt: false,
                ..Settings::default()
            },
        );
        for n in 0..4_096 {
            let x = 0.5 * (std::f64::consts::TAU * 3_500.0 * n as f64 / 8_000.0).sin();
            block.process([x, x], None);
        }
        block.bands[0].gains.clone()
    };
    let high = run(22_000.0);
    let edge = run(0.49 * 8_000.0);
    assert_eq!(high, edge, "frequencies above 0.49 of the rate are held at it");
    assert!(edge.iter().any(|g| *g < -1.0), "the high shelf's spectral cut opens at the usable edge");
}

#[test]
fn clearing_bells_moves_the_fitted_counter() {
    let mut block = SpectralDynamics::with(RATE, FRAME, Way::LookAhead);
    block.set(0, Settings { range: -12.0, ..mix_band(-60.0) });
    run(&mut block, 48_000, mix);
    assert!(block.bells(0).iter().any(|b| b.gain_db != 0.0));
    let before = block.fitted(0);
    block.set(0, Settings { on: false, ..mix_band(-60.0) });
    assert!(block.bells(0).iter().all(|b| b.gain_db == 0.0));
    assert_ne!(block.fitted(0), before, "clearing a band's bells must move its fitted counter");
    let after_set = block.fitted(0);
    block.reset();
    assert_ne!(block.fitted(0), after_set, "reset must move the fitted counter when it clears bells");
}

#[test]
fn a_non_finite_sample_leaves_the_band_cutting() {
    for bad in [f64::NAN, f64::INFINITY, f64::MAX] {
        let mut block = SpectralDynamics::new(RATE);
        block.set(
            0,
            Settings {
                on: true,
                frequency: 2_000.0,
                q: 0.5,
                range: -12.0,
                threshold: -60.0,
                tilt: false,
                ..Settings::default()
            },
        );
        let bed = |n: usize| (1..40).map(|i| tone(200.0 * i as f64 + 37.0, 0.004, n)).sum::<f64>();
        let out: Vec<f64> = (0..96_000)
            .map(|n| {
                let x = if n == 1_000 { bad } else { bed(n) + tone(2_200.0, 0.2, n) };
                let key = if n == 2_000 { [bad, bad] } else { [x, x] };
                block.process([x, x], (1_500..2_500).contains(&n).then_some(key))[0]
            })
            .collect();
        assert!(out[48_000..].iter().all(|x| x.is_finite()), "{bad}: the output is finite again");
        let resonance = 20.0 * (level(&out, 2_200.0) / 0.2).log10();
        assert!(resonance < -6.0, "{bad}: the resonance is still cut: {resonance} dB");
        assert!(block.live(0).iter().all(|g| g.is_finite()), "{bad}: the live cut is a number");
    }
}
