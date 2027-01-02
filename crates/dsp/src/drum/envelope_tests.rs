// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SR: f64 = 48_000.0;

#[test]
fn a_decay_falls_60_db_in_its_decay_time_and_stops() {
    let mut env = DecayEnvelope::new();
    env.set_decay(0.1, SR);
    env.trigger();
    let frames = (0.1 * SR).round() as usize;
    let mut level = 0.0;
    for _ in 0..frames {
        level = env.next_sample();
    }
    let db = 20.0 * level.log10();
    assert!((db + 60.0).abs() < 0.1, "{db} dB after the decay time");
    assert!(env.is_active(), "still above -100 dB");
    let mut extra = 0;
    while env.is_active() {
        level = env.next_sample();
        extra += 1;
        assert!(extra < 2 * frames + 10, "a decay to -100 dB takes about 1.7 times as long");
    }
    assert_eq!(level, 0.0);
    assert_eq!(env.next_sample(), 0.0);
}

#[test]
fn retriggering_restarts_at_full_level_and_reset_keeps_the_decay() {
    let mut env = DecayEnvelope::new();
    env.set_decay(0.05, SR);
    env.trigger();
    for _ in 0..2_000 {
        let _ = env.next_sample();
    }
    assert!(env.level() < 0.01);
    env.trigger();
    assert_eq!(env.level(), 1.0, "trigger sets the start level");
    assert!(env.next_sample() > 0.99);
    env.reset();
    assert!(!env.is_active());
    assert_eq!(env.next_sample(), 0.0);
    env.trigger();
    let after_reset = env.next_sample();
    let mut fresh = DecayEnvelope::new();
    fresh.set_decay(0.05, SR);
    fresh.trigger();
    assert_eq!(after_reset, fresh.next_sample(), "reset kept the decay time");
}

#[test]
fn a_burst_envelope_retriggers_the_set_number_of_times_then_decays() {
    let mut env = BurstEnvelope::new();
    env.configure(0.01, 0.05, SR);
    env.trigger(3);
    let spacing = 480usize;
    let mut peaks = Vec::new();
    let mut last = 0.0_f64;
    let mut samples = vec![0.0_f64; 4 * spacing + 4_800];
    for (i, sample) in samples.iter_mut().enumerate() {
        *sample = env.next_sample();
        // A burst attack jumps from the decayed tail to near full level.
        if *sample > 0.5 && last < 0.5 {
            peaks.push(i);
        }
        last = *sample;
    }
    assert_eq!(peaks, vec![0, spacing, 2 * spacing], "peaks {peaks:?}");
    let tail_start = 2 * spacing;
    // The tail falls -60 dB over its own 50 ms (2400 frames).
    let at_tail = samples[tail_start + 2400 - 1];
    let db = 20.0 * at_tail.log10();
    assert!(db < -59.0 && db > -61.0, "{db} dB after the tail");
}

#[test]
fn one_burst_decays_with_the_tail_from_the_start() {
    let mut env = BurstEnvelope::new();
    env.configure(0.01, 0.02, SR);
    env.trigger(1);
    let mut last = 0.0;
    for i in 0..(0.02 * SR) as usize {
        last = env.next_sample();
        if i > 5 {
            assert!(last < 0.99, "no second burst at sample {i}: {last}");
        }
    }
    let db = 20.0 * last.log10();
    assert!((db + 60.0).abs() < 0.2, "{db} dB after one tail");
}

#[test]
fn changing_spacing_during_bursts_reschedules_without_losing_them() {
    let mut env = BurstEnvelope::new();
    env.configure(0.01, 0.05, SR);
    env.trigger(3);
    let mut samples = vec![0.0_f64; 2_400];
    for sample in &mut samples[..240] {
        *sample = env.next_sample();
    }
    // Shorten the spacing mid-burst: the next burst must not be lost in the shorter decay.
    env.configure(0.002, 0.05, SR);
    for sample in &mut samples[240..] {
        *sample = env.next_sample();
    }
    let mut peaks = Vec::new();
    let mut last = 0.0_f64;
    for (i, &sample) in samples.iter().enumerate() {
        if sample > 0.5 && last < 0.5 {
            peaks.push(i);
        }
        last = sample;
    }
    assert_eq!(peaks.len(), 3, "three bursts fire after shortening spacing: {peaks:?}");
    assert_eq!(peaks[0], 0);
    assert_eq!(peaks[1], 240, "the overdue burst follows the shortened spacing at once");
    assert_eq!(peaks[2] - peaks[1], 96, "the next burst is spaced by 2 ms (96 frames): {peaks:?}");

    // Lengthening spacing while the burst phase runs waits for the new spacing from the
    // previous burst instead of firing at the old remainder.
    let mut env = BurstEnvelope::new();
    env.configure(0.01, 0.05, SR);
    env.trigger(2);
    let mut peaks = Vec::new();
    let mut last = 0.0_f64;
    for i in 0..2_000 {
        if i == 240 {
            env.configure(0.03, 0.05, SR);
        }
        let sample = env.next_sample();
        if sample > 0.5 && last < 0.5 {
            peaks.push(i);
        }
        last = sample;
    }
    assert_eq!(peaks, vec![0, 1_440], "two bursts, the second after the longer spacing");
}

#[test]
fn lengthening_spacing_late_in_a_three_burst_sequence_keeps_the_remaining_bursts_and_tail() {
    let mut env = BurstEnvelope::new();
    env.configure(0.002, 0.05, SR);
    env.trigger(3);
    let mut samples = vec![0.0_f64; 8_000];
    for sample in &mut samples[..96] {
        *sample = env.next_sample();
    }
    // At 2 ms spacing the level is near its floor; the 30 ms spacing now needs 1440 frames.
    env.configure(0.03, 0.05, SR);
    assert!(env.is_active(), "the burst phase stays active after lengthening spacing");
    for sample in &mut samples[96..1_440] {
        *sample = env.next_sample();
    }
    assert!(env.is_active(), "the burst phase stays active past the old floor, before the next burst");
    for sample in &mut samples[1_440..] {
        *sample = env.next_sample();
    }
    let mut peaks = Vec::new();
    let mut last = 0.0_f64;
    for (i, &sample) in samples.iter().enumerate() {
        if sample > 0.5 && last < 0.5 {
            peaks.push(i);
        }
        last = sample;
    }
    assert_eq!(peaks, vec![0, 1_440, 2_880], "all three bursts fire at the rescheduled spacing");
    let tail_level = samples[2_880 + 2_400 - 1];
    assert!(tail_level > 1e-4, "the tail rings after the final burst: {tail_level}");
    assert!(!env.is_active(), "the final tail still reaches the floor");
}

#[test]
fn huge_finite_sample_rates_fall_back_to_48_khz() {
    let mut env = DecayEnvelope::new();
    env.set_decay(0.02, 1e18);
    env.trigger();
    let mut last = 0.0;
    for _ in 0..6_000 {
        last = env.next_sample();
    }
    assert!(!env.is_active(), "a huge rate still decays to silence: {last}");
    let mut fast = BurstEnvelope::new();
    fast.configure(0.01, 0.05, 1e18);
    fast.trigger(3);
    let mut normal = BurstEnvelope::new();
    normal.configure(0.01, 0.05, SR);
    normal.trigger(3);
    for frame in 0..5_000 {
        assert_eq!(fast.next_sample(), normal.next_sample(), "frame {frame}");
    }
    assert_eq!(decay_coefficient(0.2, 1e18), decay_coefficient(0.2, SR));
}

#[test]
fn hostile_values_stay_finite_and_quiet_in_the_end() {
    for (spacing, tail, bursts) in
        [(f64::NAN, f64::NAN, 0u8), (f64::INFINITY, -f64::INFINITY, 255), (-1.0, 0.0, 3), (1e300, 1e300, 6)]
    {
        let mut env = BurstEnvelope::new();
        env.configure(spacing, tail, f64::NAN);
        env.trigger(bursts);
        for _ in 0..4_800 {
            let value = env.next_sample();
            assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{spacing} {tail} {bursts}: {value}");
        }
    }
    // Non-finite timing falls back to a default that still decays to silence.
    let mut env = BurstEnvelope::new();
    env.configure(f64::NAN, f64::NAN, f64::NAN);
    env.trigger(0);
    for _ in 0..20_000 {
        let value = env.next_sample();
        assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{value}");
    }
    assert!(!env.is_active());
    let mut env = DecayEnvelope::new();
    env.set_decay(f64::NAN, f64::NAN);
    env.trigger();
    for _ in 0..200_000 {
        let value = env.next_sample();
        assert!(value.is_finite() && (0.0..=1.0).contains(&value), "{value}");
    }
    assert!(!env.is_active());
    let coefficient = decay_coefficient(f64::NAN, 0.0);
    assert!(coefficient > 0.0 && coefficient < 1.0, "{coefficient}");
}
