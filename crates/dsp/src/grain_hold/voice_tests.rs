// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::grain_hold::tests::material;
use crate::grain_hold::{GrainHold, Measured};

const RATE: f64 = 48000.0;

fn generator(measured: &Measured, ratio: f64, seed: u64) -> Generator {
    let hold = GrainHold::quantize(measured).unwrap();
    let prepared = Arc::new(Prepared::new(&hold, RATE));
    let mut generator = Generator::new(&prepared);
    generator.start(ratio, seed);
    generator
}

fn render(generator: &mut Generator, frames: usize) -> Vec<[f32; 2]> {
    (0..frames).map(|_| generator.next_sample()).collect()
}

fn channels(out: &[[f32; 2]]) -> (Vec<f64>, Vec<f64>) {
    out.iter().map(|[m, s]| (f64::from(m + s), f64::from(m - s))).unzip()
}

fn rms(values: &[f64]) -> f64 {
    (values.iter().map(|v| v * v).sum::<f64>() / values.len().max(1) as f64).sqrt()
}

/// The expected RMS of `harmonics` partials falling 6 dB each from -20 dB.
fn expected(harmonics: usize, offset_db: f64) -> f64 {
    (0..harmonics).map(|h| 10f64.powf((-20.0 - 6.0 * h as f64 + offset_db) / 10.0) / 2.0).sum::<f64>().sqrt()
}

/// Upward zero crossings' instantaneous frequencies of a signal.
fn frequencies(signal: &[f64]) -> Vec<f64> {
    let mut times = Vec::new();
    for i in 1..signal.len() {
        let (a, b) = (signal[i - 1], signal[i]);
        if a < 0.0 && b >= 0.0 {
            times.push(i as f64 - 1.0 + a / (a - b));
        }
    }
    times.windows(2).map(|w| RATE / (w[1] - w[0])).collect()
}

#[test]
fn a_held_tone_plays_on_at_its_level() {
    for channels_count in [1, 2] {
        let mut g = generator(&material(8, channels_count, 2.0, 0.0, 0.0), 1.0, 3);
        let out = render(&mut g, 4 * 48000);
        let (left, right) = channels(&out);
        let want = expected(8, 0.0);
        for signal in [&left, &right] {
            let got = rms(&signal[4800..]);
            assert!((20.0 * (got / want).log10()).abs() < 1.0, "{channels_count}: {got} against {want}");
        }
    }
}

#[test]
fn the_right_channel_keeps_its_level_and_phase_off_the_left() {
    let mut g = generator(&material(1, 2, 2.0, 0.0, -6.0), 1.0, 5);
    let out = render(&mut g, 3 * 48000);
    let (left, right) = channels(&out);
    let ratio = rms(&right[4800..]) / rms(&left[4800..]);
    assert!((20.0 * ratio.log10() + 6.0).abs() < 0.5, "{ratio}");
    // A quarter turn behind: the right's upward crossing a quarter period after the left's.
    let period = RATE / 220.0;
    let crossing = |s: &[f64]| (24000..s.len()).find(|&i| s[i - 1] < 0.0 && s[i] >= 0.0).unwrap() as f64;
    let lag = (crossing(&right) - crossing(&left)).rem_euclid(period) / period;
    assert!((lag - 0.25).abs() < 0.03, "{lag}");
}

#[test]
fn a_transposed_note_plays_at_its_pitch() {
    let ratio = 2f64.powf(5.0 / 12.0);
    let mut g = generator(&material(1, 1, 2.0, 0.0, 0.0), ratio, 1);
    let out = render(&mut g, 2 * 48000);
    let (left, _) = channels(&out);
    let f = frequencies(&left[4800..]);
    let mean = f.iter().sum::<f64>() / f.len() as f64;
    assert!((mean / (220.0 * ratio) - 1.0).abs() < 0.002, "{mean}");
}

#[test]
fn the_recorded_vibrato_runs_on_with_its_depth_and_rate() {
    let mut g = generator(&material(1, 1, 3.0, 25.0, 0.0), 1.0, 11);
    let out = render(&mut g, 6 * 48000);
    let (left, _) = channels(&out);
    let f = frequencies(&left);
    let cents: Vec<f64> = f.iter().map(|f| 1200.0 * (f / 220.0).log2()).collect();
    let tail = &cents[cents.len() / 4..];
    let (low, high) = tail.iter().fold((f64::MAX, f64::MIN), |(l, h), c| (l.min(*c), h.max(*c)));
    assert!(high > 20.0 && low < -20.0 && high < 30.0 && low > -30.0, "{low}..{high}");
    // The rate: upward crossings of the cents through zero, one per vibrato cycle.
    let cycles = tail.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f64;
    let seconds = tail.len() as f64 / 220.0;
    assert!((cycles / seconds - 5.5).abs() < 0.4, "{}", cycles / seconds);
    // Matched grains: the pitch never jumps between neighbouring periods by much more than the
    // vibrato itself moves.
    let steepest = tail.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    let vibrato_step = 25.0 * TAU * 5.5 / 220.0;
    assert!(steepest < 2.5 * vibrato_step, "{steepest} against {vibrato_step}");
}

#[test]
fn vibrato_depth_scales_the_recorded_vibrato() {
    let mut g = generator(&material(1, 1, 3.0, 20.0, 0.0), 1.0, 2);
    g.set_vibrato(0.0);
    let out = render(&mut g, 6 * 48000);
    let (left, _) = channels(&out);
    let cents: Vec<f64> = frequencies(&left[4 * 48000..]).iter().map(|f| 1200.0 * (f / 220.0).log2()).collect();
    let spread = cents.iter().fold(0.0_f64, |m, c| m.max(c.abs()));
    assert!(spread < 3.0, "{spread}");
}

#[test]
fn looking_ahead_does_not_change_what_is_heard() {
    let measured = material(6, 2, 2.0, 25.0, -3.0);
    let mut plain = generator(&measured, 1.0, 9);
    let expected = render(&mut plain, 48000);
    let mut peeking = generator(&measured, 1.0, 9);
    let mut ahead = vec![0.0; 12000];
    let mut got = Vec::new();
    while got.len() < 48000 {
        peeking.upcoming(&mut ahead);
        got.extend(render(&mut peeking, 777.min(48000 - got.len())));
    }
    assert_eq!(got, expected);
    let mut again = generator(&measured, 1.0, 9);
    assert_eq!(render(&mut again, 48000), expected);
}

#[test]
fn the_first_grain_is_the_join_and_continues_its_phase() {
    let measured = material(1, 1, 2.0, 0.0, 0.0);
    let mut g = generator(&measured, 1.0, 4);
    let first = g.next_sample();
    // Harmonic 1 at -20 dB with its start phase 0 and phi(J) counted from the join.
    let want = 10f64.powf(-20.0 / 20.0);
    assert!((f64::from(first[0]) - want).abs() < 2e-3, "{first:?}");
}

#[test]
fn a_join_too_late_for_a_grain_takes_a_matched_one() {
    let mut measured = material(1, 1, 1.0, 25.0, 0.0);
    measured.join = measured.material_start + 0.95;
    let g = generator(&measured, 1.0, 4);
    let p = &g.prepared;
    let first = g.starts[0];
    assert!(first + p.grain_frames <= p.frames as f64 - 1.0, "{first}");
}

#[test]
fn flat_stretches_are_not_chosen_when_vibrato_lives_elsewhere() {
    let mut measured = material(1, 1, 3.0, 25.0, 0.0);
    let frames = measured.cents.len();
    for n in frames / 2..frames {
        measured.cents[n] = 0.0;
        measured.feature[n] = 0.0;
        measured.eligible[n] = false;
    }
    measured.join = measured.material_start + 0.2;
    let mut g = generator(&measured, 1.0, 6);
    for _ in 0..40 {
        render(&mut g, 8160);
        let start = g.starts[(g.chosen % 4) as usize];
        assert!((start as usize) < frames / 2, "{start}");
    }
}

#[test]
fn hostile_controls_stay_finite() {
    let mut g = generator(&material(20, 2, 1.0, 25.0, 0.0), 1e9, 1);
    g.set_pitch_ratio(f64::NAN);
    g.set_vibrato(f64::INFINITY);
    assert!(render(&mut g, 48000).iter().all(|s| s[0].is_finite() && s[1].is_finite()));
    let mut idle = generator(&material(2, 1, 1.0, 0.0, 0.0), 1.0, 1);
    idle.stop();
    assert_eq!(idle.next_sample(), [0.0; 2]);
}
