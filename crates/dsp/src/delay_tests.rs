// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn whole_frame_delays_are_exact() {
    let mut line = DelayLine::new(16);
    let mut out = Vec::new();
    for n in 0..10 {
        out.push(line.read(3));
        line.push(n as f32 + 1.0);
    }
    assert_eq!(out, [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    assert_eq!(line.read_linear(3.0), 8.0);
    assert_eq!(line.read_hermite(3.0), 8.0);
}

#[test]
fn fractional_delays_interpolate() {
    let mut line = DelayLine::new(16);
    for n in 0..8 {
        line.push(n as f32);
    }
    // The last push was 7, so a delay of 2.5 lies between 6 and 5.
    assert_eq!(line.read_linear(2.5), 5.5);
    // A straight line is reproduced exactly by the cubic too.
    assert!((line.read_hermite(2.5) - 5.5).abs() < 1e-6);
    assert!((line.read_hermite(3.25) - 4.75).abs() < 1e-6);
}

#[test]
fn reads_across_the_end_of_the_buffer_match_reads_inside_it() {
    // Fill a short line past its end, so some reads wrap and some do not.
    let mut line = DelayLine::new(12);
    let mut history = Vec::new();
    for n in 0..40 {
        let x = ((n * 7) % 11) as f32 - 5.0;
        history.push(x);
        line.push(x);
        if n < 16 {
            continue;
        }
        for delay in [2.0, 2.5, 3.75, 6.2, 9.9, 11.0] {
            // The four samples around the read, from the history: a delay of d is the sample
            // pushed d frames before the next one.
            let whole = delay as usize;
            let t = (delay - whole as f64) as f32;
            let at = |d: usize| history[history.len() - d];
            let (before, y0, y1, y2) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
            let c1 = 0.5 * (y1 - before);
            let c2 = before - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
            let c3 = 0.5 * (y2 - before) + 1.5 * (y0 - y1);
            let expected = ((c3 * t + c2) * t + c1) * t + y0;
            assert!((line.read_hermite(delay) - expected).abs() < 1e-5, "{n} {delay}");
            assert!((line.read_linear(delay) - (y0 + (y1 - y0) * t)).abs() < 1e-5, "{n} {delay}");
        }
    }
}

#[test]
fn weighted_reads_match_the_plain_delay_reads() {
    let mut line = DelayLine::new(24);
    for n in 0..80 {
        line.push(((n * 5) % 17) as f32 / 8.0 - 1.0);
    }
    let capacity = line.capacity();
    for delay in [1.2f64, 1.9, 2.0, 2.6, 5.25, 11.75, 21.4] {
        let delay = delay.min(capacity);
        let linear = delay < 2.0;
        let delay = if linear { delay.clamp(1.0, capacity) } else { delay.clamp(2.0, capacity) };
        let whole = delay as usize;
        let t = (delay - whole as f64) as f32;
        if linear {
            let got = line.read_linear_weights(whole, [1.0 - t, t]);
            let want = line.read_linear(delay);
            assert!((got - want).abs() < 1e-5, "{delay}: {got} vs {want}");
        } else {
            let t2 = t * t;
            let t3 = t2 * t;
            let weights = [
                1.0 - 2.5 * t2 + 1.5 * t3,
                0.5 * t + 2.0 * t2 - 1.5 * t3,
                -0.5 * t2 + 0.5 * t3,
                -0.5 * t + t2 - 0.5 * t3,
            ];
            let got = line.read_hermite_weights(whole, weights);
            let want = line.read_hermite(delay);
            assert!((got - want).abs() < 1e-5, "{delay}: {got} vs {want}");
        }
    }
}

#[test]
fn hermite_keeps_a_high_sine_better_than_linear() {
    let sr = 48_000.0;
    let hz = 12_000.0;
    let mut line = DelayLine::new(64);
    let (mut lin, mut cubic) = (0.0f64, 0.0f64);
    for n in 0..4_800 {
        let x = (std::f64::consts::TAU * hz * n as f64 / sr).sin() as f32;
        if n > 100 {
            lin = lin.max(f64::from(line.read_linear(10.5)).abs());
            cubic = cubic.max(f64::from(line.read_hermite(10.5)).abs());
        }
        line.push(x);
    }
    assert!(cubic > lin + 0.1, "linear {lin}, cubic {cubic}");
}

#[test]
fn delays_are_limited_and_input_cleaned() {
    let mut line = DelayLine::new(8);
    assert!(line.capacity() >= 8.0);
    line.push(f32::NAN);
    line.push(f32::INFINITY);
    assert_eq!(line.read(1), 0.0);
    line.push(1e-35);
    assert_eq!(line.read(1), 0.0);
    for delay in [f64::NAN, -5.0, 0.0, 1e12, f64::INFINITY] {
        assert!(line.read_linear(delay).is_finite());
        assert!(line.read_hermite(delay).is_finite());
    }
    assert!(DelayLine::for_seconds(f64::NAN, 48_000.0).capacity() >= 1.0);
    assert!(DelayLine::for_seconds(1.0, 48_000.0).capacity() >= 48_000.0);
    assert_eq!(frames_for_seconds(f64::MAX, 48_000.0), MAX_FRAMES - 3);
    assert_eq!(frames_for_seconds(1e305, 48_000.0), MAX_FRAMES - 3);
    assert!(DelayLine::new(MAX_FRAMES).capacity() >= (MAX_FRAMES - 3) as f64);
    assert_eq!(frames_for_seconds(f64::INFINITY, 48_000.0), 0);
    line.push(1.0);
    line.clear();
    assert_eq!(line.read(1), 0.0);
}

#[test]
fn an_allpass_keeps_the_energy_of_an_impulse() {
    let mut allpass = Allpass::for_seconds(0.01, 48_000.0);
    let mut energy = 0.0f64;
    for n in 0..48_000 {
        let y = allpass.process(if n == 0 { 1.0 } else { 0.0 }, 113.0, 0.7);
        energy += f64::from(y) * f64::from(y);
    }
    assert!((energy - 1.0).abs() < 1e-4, "{energy}");
    assert!(allpass.process(1.0, f64::NAN, f32::NAN).is_finite());
}

#[test]
fn a_lossy_allpass_loses_its_loss_on_every_pass() {
    // Echo n has passed the delay n times: (1 - g²) gⁿ⁻¹ lossⁿ.
    let (gain, loss) = (0.6f32, 0.5f32);
    let mut allpass = Allpass::for_seconds(0.01, 48_000.0);
    let out: Vec<f32> =
        (0..40).map(|n| allpass.process_lossy(if n == 0 { 1.0 } else { 0.0 }, 10.0, gain, loss)).collect();
    assert_eq!(out[0], -gain);
    for echo in 1..4 {
        let want = (1.0 - gain * gain) * gain.powi(echo - 1) * loss.powi(echo);
        assert!(
            (out[10 * echo as usize] - want).abs() < 1e-6,
            "echo {echo}: {} against {want}",
            out[10 * echo as usize]
        );
    }
    assert!(allpass.process_lossy(1.0, 10.0, gain, f32::NAN).is_finite());
}
