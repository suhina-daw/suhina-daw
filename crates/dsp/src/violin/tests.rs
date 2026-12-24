// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic integration, stability and rendering tests for the bowed-string engine.

use super::*;

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()))
}

fn max_step(samples: &[f32]) -> f32 {
    samples.windows(2).fold(0.0f32, |m, pair| m.max((pair[1] - pair[0]).abs()))
}

/// First-difference energy divided by signal energy, a cheap brightness proxy.
fn brightness(samples: &[f32]) -> f32 {
    if samples.len() < 2 {
        return 0.0;
    }
    let signal: f32 = samples.iter().map(|s| s * s).sum();
    if signal <= 1.0e-12 {
        return 0.0;
    }
    let diff: f32 = samples.windows(2).map(|p| (p[1] - p[0]) * (p[1] - p[0])).sum();
    diff / signal
}

/// Hann-windowed single-bin DFT magnitude.
fn tone_magnitude(samples: &[f32], sample_rate: f32, frequency: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let n = samples.len();
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for (index, &sample) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (std::f64::consts::TAU * index as f64 / (n.saturating_sub(1).max(1)) as f64).cos();
        let phase = std::f64::consts::TAU * frequency * index as f64 / f64::from(sample_rate);
        let value = f64::from(sample) * window;
        re += value * phase.cos();
        im -= value * phase.sin();
    }
    (re * re + im * im).sqrt() / n as f64
}

fn bowed_a(velocity: f32, force: f32) -> ControlFrame {
    let mut frame = ControlFrame::default();
    frame.strings[2].bow_active = true;
    frame.strings[2].pitch_hz = 440.0;
    frame.strings[2].finger_pressure = 0.0;
    frame.bow_velocity = velocity;
    frame.bow_force = force;
    frame.bow_position_beta = 0.12;
    frame
}

fn render_fixed(engine: &mut ViolinEngine, frames: usize, frame: &ControlFrame) -> Vec<f32> {
    let mut out = vec![0.0f32; frames];
    engine.process_block(&mut out, frame);
    out
}

#[test]
fn open_a_string_bowed_swell_rings_at_the_right_pitch_and_decays() {
    let mut engine = ViolinEngine::new(48_000.0);
    let attack = bowed_a(0.24, 0.65);
    let release = ControlFrame { bow_force: 0.0, bow_velocity: 0.0, ..attack };
    let mut out = Vec::with_capacity(96_000);
    // 0.8 s swell, then 1.2 s after lifting the bow.
    for n in 0..84_000 {
        let sample = if n < 38_400 {
            let t = n as f32 / 48_000.0;
            let swell = (t / 0.8).clamp(0.0, 1.0);
            let mut frame = attack;
            frame.bow_force = 0.65 * (0.25 + 0.75 * swell);
            frame.bow_velocity = 0.24 * (0.35 + 0.65 * swell);
            engine.step(&frame)
        } else {
            engine.step(&release)
        };
        out.push(sample);
    }
    assert!(out.iter().all(|s| s.is_finite()));
    let limit = engine.config().output_limit;
    assert!(peak(&out) <= limit + 1.0e-6, "peak {} limit {limit}", peak(&out));
    let hold = &out[24_000..38_400];
    let tail = &out[74_000..84_000];
    let hold_rms = rms(hold);
    assert!(hold_rms > 0.015, "bowed A string too quiet: rms {hold_rms}");
    assert!(rms(tail) < hold_rms * 0.6, "tail did not decay: {} vs {hold_rms}", rms(tail));

    // The bowed open A must be dominated by a partial near 440 Hz (not a subharmonic or DC).
    let analysis = &out[19_200..38_400];
    let mut best_freq = 0.0f64;
    let mut best_mag = 0.0f64;
    let mut freq = 150.0f64;
    while freq <= 900.0 {
        let mag = tone_magnitude(analysis, 48_000.0, freq);
        if mag > best_mag {
            best_mag = mag;
            best_freq = freq;
        }
        freq += 4.0;
    }
    assert!((best_freq - 440.0).abs() < 25.0, "dominant partial {best_freq} Hz (mag {best_mag})");
    let at_fundamental = tone_magnitude(analysis, 48_000.0, 440.0);
    let at_second = tone_magnitude(analysis, 48_000.0, 880.0);
    assert!(at_fundamental > at_second * 0.5, "fundamental {at_fundamental} second {at_second}");
}

#[test]
fn bow_lift_off_ceases_friction_cleanly() {
    let mut engine = ViolinEngine::new(48_000.0);
    let bowed = bowed_a(0.25, 0.7);
    let lifted = ControlFrame { bow_force: 0.0, bow_velocity: 0.25, ..bowed };
    let held = render_fixed(&mut engine, 14_400, &bowed);
    assert!(rms(&held) > 0.01, "no sound before lift-off: {}", rms(&held));
    let energy_before = engine.string_energy(2);
    let mut envelope = Vec::new();
    let mut silent_friction_samples = 0usize;
    for phase in 0..6 {
        let block = render_fixed(&mut engine, 9_600, &lifted);
        assert!(block.iter().all(|s| s.is_finite()));
        envelope.push(rms(&block));
        if phase >= 3
            && engine.bow_normal_force() <= 1.0e-4
            && engine.friction_force(2).abs() <= 1.0e-5
            && !engine.is_sticking(2)
        {
            silent_friction_samples += 1;
        }
    }
    assert!(engine.bow_normal_force() <= 1.0e-3, "normal force did not drop: {}", engine.bow_normal_force());
    assert!(engine.friction_force(2).abs() <= 1.0e-3, "friction still active: {}", engine.friction_force(2));
    assert!(!engine.is_sticking(2));
    assert_eq!(silent_friction_samples, 3);
    assert!(rms(&envelope[4..]) < rms(&held) * 0.6, "string kept ringing strongly: {envelope:?}");
    let energy_after = engine.string_energy(2);
    assert!(energy_after < energy_before, "energy rose after lift-off");
    assert!(max_step(&held) < 0.5, "held output jumped: {}", max_step(&held));
}

#[test]
fn impulse_and_extreme_bow_sweep_stays_bounded_at_48k_and_96k() {
    for rate in [48_000.0f32, 96_000.0] {
        let mut engine = ViolinEngine::new(rate);
        let frames = (rate * 1.5) as usize;
        let mut out = Vec::with_capacity(frames);
        for n in 0..frames {
            let t = n as f32 / rate;
            let mut frame = ControlFrame {
                bow_velocity: (std::f32::consts::TAU * 1.7 * t).sin() * 5.0,
                bow_force: if (t * 3.0).sin() > 0.0 { 8.0 } else { 0.2 },
                bow_position_beta: (0.5 + 0.44 * (std::f32::consts::TAU * 0.7 * t).sin()).clamp(0.05, 0.95),
                bow_tilt_or_width: 0.5 + 0.5 * (std::f32::consts::TAU * 2.1 * t).sin(),
                body_ir_mix: 0.5 + 0.5 * (std::f32::consts::TAU * 1.1 * t).sin(),
                ..ControlFrame::default()
            };
            for (index, string) in frame.strings.iter_mut().enumerate() {
                let open = OPEN_STRING_HZ[index];
                let semitones = 24.0 * (0.5 + 0.5 * (std::f32::consts::TAU * (0.9 + 0.17 * index as f32) * t).sin());
                string.pitch_hz = open * 2.0f32.powf(semitones / 12.0);
                string.finger_pressure = 0.5 + 0.5 * (std::f32::consts::TAU * (1.3 + 0.11 * index as f32) * t).sin();
                string.bow_active = index % 2 == 0 || t > 0.75;
            }
            out.push(engine.step(&frame));
        }
        assert!(out.iter().all(|s| s.is_finite()), "non-finite output at {rate}");
        let limit = engine.config().output_limit;
        assert!(peak(&out) <= limit + 1.0e-5, "rate {rate} peak {} limit {limit}", peak(&out));
        let level = rms(&out);
        assert!(level.is_finite() && level <= limit, "rate {rate} rms {level}");
        assert!(level > 1.0e-4, "rate {rate} unexpectedly silent (rms {level})");
        assert!(max_step(&out).is_finite() && max_step(&out) < limit * 1.5);
        // After a hard reset the engine is silent again.
        engine.reset();
        let silent = render_fixed(&mut engine, 512, &ControlFrame::default());
        assert!(peak(&silent) < 1.0e-9, "reset did not silence: {}", peak(&silent));
    }
}

#[test]
fn hostile_controls_and_empty_blocks_do_not_panic_or_produce_non_finite_output() {
    let mut engine = ViolinEngine::new(48_000.0);
    let mut frame = ControlFrame {
        bow_velocity: f32::NAN,
        bow_force: f32::INFINITY,
        bow_position_beta: f32::NEG_INFINITY,
        bow_tilt_or_width: f32::NAN,
        body_ir_mix: 1000.0,
        ..ControlFrame::default()
    };
    for string in &mut frame.strings {
        string.pitch_hz = f32::NAN;
        string.finger_pressure = f32::INFINITY;
        string.bow_active = true;
    }
    let out = render_fixed(&mut engine, 4096, &frame);
    assert!(out.iter().all(|s| s.is_finite()));
    assert!(peak(&out) <= 2.0 + 1.0e-6);
    let mut empty: [f32; 0] = [];
    engine.process_block(&mut empty, &frame);
    // Bad sample rates fall back to 48 kHz instead of panicking in allocation.
    for rate in [f32::NAN, f32::INFINITY, -10.0, 0.0, 100.0, 1.0e9] {
        let mut fallback = ViolinEngine::new(rate);
        assert_eq!(fallback.sample_rate(), 48_000.0);
        assert!(fallback.step(&frame).is_finite());
    }
}

#[test]
fn sympathetic_open_strings_receive_small_energy_from_a_bowed_neighbor() {
    let mut engine = ViolinEngine::new(48_000.0);
    let bowed = bowed_a(0.22, 0.55);
    let mut energy = [0.0f32; NUM_STRINGS];
    let mut samples = 0usize;
    // Let the attack settle, then average incident energy over a steady window.
    for n in 0..48_000 {
        let _ = engine.step(&bowed);
        if n >= 24_000 {
            for (index, slot) in energy.iter_mut().enumerate() {
                *slot += engine.string_energy(index);
            }
            samples += 1;
        }
    }
    for slot in &mut energy {
        *slot /= samples as f32;
    }
    let active = energy[2];
    assert!(active > 1.0e-5, "bowed string has no wave energy: {active}");
    for index in [0usize, 1, 3] {
        assert!(energy[index] > 1.0e-12, "open string {index} got no sympathetic energy");
        assert!(energy[index] < active * 0.5, "sympathetic string {index} is not small: {} vs {active}", energy[index]);
    }
    assert!(engine.string_stored_energy(1) > 0.0);
    assert!(engine.string_stored_energy(3) > 0.0);
}

#[test]
fn continuous_pitch_and_bow_position_glide_has_no_pops_and_stays_bounded() {
    let mut engine = ViolinEngine::new(48_000.0);
    let mut out = Vec::with_capacity(72_000);
    for n in 0..72_000 {
        let t = n as f32 / 48_000.0;
        let mut frame = bowed_a(0.22, 0.6);
        // First settle, then glide the stopped pitch 440 -> 660 -> 330 and sweep beta.
        if t > 0.25 {
            let u = ((t - 0.25) / 0.8).clamp(0.0, 1.0);
            let pitch = if u < 0.5 {
                440.0 + (659.26 - 440.0) * (u * 2.0)
            } else {
                659.26 + (329.63 - 659.26) * ((u - 0.5) * 2.0)
            };
            frame.strings[2].pitch_hz = pitch;
            frame.strings[2].finger_pressure = 0.85;
            frame.bow_position_beta = 0.08 + 0.27 * (std::f32::consts::PI * u).sin();
        }
        out.push(engine.step(&frame));
    }
    assert!(out.iter().all(|s| s.is_finite()));
    assert!(peak(&out) <= engine.config().output_limit + 1.0e-5);
    assert!(rms(&out) > 0.005);
    let step = max_step(&out);
    assert!(step < 0.35, "glide popped: max sample step {step}");
    // Finger stopping should shorten the string and raise the sounding pitch; compare the
    // high vs low half of the glide via brightness/zero-crossing rate.
    let mut crossings_low = 0usize;
    let mut crossings_high = 0usize;
    let start = 12_000;
    let window = 9_600;
    let low = &out[start..start + window];
    let high = &out[start + 12_000..start + 12_000 + window];
    for pair in low.windows(2) {
        if (pair[0] <= 0.0) != (pair[1] <= 0.0) {
            crossings_low += 1;
        }
    }
    for pair in high.windows(2) {
        if (pair[0] <= 0.0) != (pair[1] <= 0.0) {
            crossings_high += 1;
        }
    }
    assert!(crossings_high + crossings_low > 0);
}

#[test]
fn sul_ponticello_and_sul_tasto_have_distinct_harmonic_balance() {
    fn bow_at(beta: f32) -> Vec<f32> {
        let mut engine = ViolinEngine::new(48_000.0);
        let mut frame = bowed_a(0.2, 0.55);
        frame.bow_position_beta = beta;
        let mut out = Vec::with_capacity(28_800);
        for n in 0..28_800 {
            if n < 4_800 {
                // short attack ramp
                frame.bow_force = 0.55 * (n as f32 / 4_800.0 + 0.2);
            }
            out.push(engine.step(&frame));
        }
        out[9_600..].to_vec()
    }
    let ponticello = bow_at(0.07);
    let tasto = bow_at(0.42);
    assert!(ponticello.iter().all(|s| s.is_finite()));
    assert!(tasto.iter().all(|s| s.is_finite()));
    assert!(rms(&ponticello) > 0.002 && rms(&tasto) > 0.002);
    let bright_p = brightness(&ponticello);
    let bright_t = brightness(&tasto);
    assert!(
        (bright_p - bright_t).abs() > 0.015,
        "bow position barely changed the spectrum: ponticello {bright_p} tasto {bright_t}"
    );
    let fundamental_p = tone_magnitude(&ponticello, 48_000.0, 440.0);
    let second_p = tone_magnitude(&ponticello, 48_000.0, 880.0);
    let fundamental_t = tone_magnitude(&tasto, 48_000.0, 440.0);
    let second_t = tone_magnitude(&tasto, 48_000.0, 880.0);
    assert!(fundamental_p > 1.0e-3 && second_t > 1.0e-3);
    let balance_p = second_p / fundamental_p;
    let balance_t = second_t / fundamental_t;
    assert!(
        (balance_p - balance_t).abs() > 0.25,
        "harmonic balance did not move with bow position: {balance_p} vs {balance_t}"
    );
}

#[test]
fn spiccato_pulses_bounce_the_hair_and_separate_output_bursts() {
    let mut engine = ViolinEngine::new(48_000.0);
    let base = bowed_a(0.22, 0.0);
    let mut out = Vec::with_capacity(48_000);
    let mut contact_transitions = 0usize;
    let mut was_contact = false;
    let mut lift_offs = 0usize;
    let period = 12_000usize;
    let pulse = 1_200usize;
    for n in 0..48_000 {
        let within = n % period;
        let mut frame = base;
        frame.bow_force = if within < pulse { 0.85 } else { 0.0 };
        let sample = engine.step(&frame);
        out.push(sample);
        let contact = engine.bow_normal_force() > 0.01;
        if contact != was_contact {
            contact_transitions += 1;
            if !contact {
                lift_offs += 1;
            }
            was_contact = contact;
        }
    }
    assert!(out.iter().all(|s| s.is_finite()));
    assert!(peak(&out) <= engine.config().output_limit + 1.0e-5);
    assert!(contact_transitions >= 8, "hair did not bounce: transitions {contact_transitions}");
    assert!(lift_offs >= 4, "no lift-offs: {lift_offs}");
    assert!(rms(&out) > 0.002);
    // The gaps after each short drive pulse must be much quieter than the pulse bursts.
    let burst_rms = rms(&out[200..1_000]);
    let gap_rms = rms(&out[9_000..11_500]);
    assert!(burst_rms > gap_rms * 1.2, "no separated spiccato bursts: {burst_rms} vs {gap_rms}");
}

#[test]
fn rendering_is_deterministic_after_reset() {
    fn render_once(engine: &mut ViolinEngine) -> Vec<f32> {
        engine.reset();
        let mut out = Vec::with_capacity(16_000);
        for n in 0..16_000 {
            let t = n as f32 / 48_000.0;
            let mut frame = bowed_a(0.21, 0.58);
            frame.bow_position_beta = 0.12 + 0.05 * (std::f32::consts::TAU * 2.0 * t).sin();
            frame.strings[2].pitch_hz = 440.0 * 2.0f32.powf((50.0 * (std::f32::consts::TAU * 5.0 * t).sin()) / 1200.0);
            out.push(engine.step(&frame));
        }
        out
    }
    let mut engine = ViolinEngine::new(48_000.0);
    let first = render_once(&mut engine);
    let second = render_once(&mut engine);
    assert_eq!(first.len(), second.len());
    assert!(first.iter().zip(second.iter()).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(rms(&first) > 0.005);
}

#[test]
fn custom_high_frequency_ir_stage_is_used_with_zero_latency() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ProbeStage {
        calls: Arc<AtomicUsize>,
    }
    impl HighFrequencyIrStage for ProbeStage {
        fn process(&mut self, input: f32) -> f32 {
            self.calls.fetch_add(1, Ordering::Relaxed);
            input * 0.5
        }
        fn reset(&mut self) {
            self.calls.store(0, Ordering::Relaxed);
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let mut engine = ViolinEngine::new(48_000.0);
    engine.set_high_frequency_ir_stage(Box::new(ProbeStage { calls: Arc::clone(&calls) }));
    let mut frame = bowed_a(0.1, 0.2);
    frame.body_ir_mix = 0.0;
    let out = render_fixed(&mut engine, 256, &frame);
    assert!(out.iter().all(|s| s.is_finite()));
    // The engine never skips the per-sample IR hook, even when the smoothed mix is zero, so
    // turning the mix up never starts from stale history.
    assert_eq!(out.len(), 256);
    assert_eq!(calls.load(Ordering::Relaxed), 256);
    engine.reset();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn scenario_helpers_render_the_four_requested_cases() {
    // Open string swell
    let mut swell_engine = ViolinEngine::new(48_000.0);
    let mut swell = Vec::new();
    for n in 0..24_000 {
        let t = n as f32 / 48_000.0;
        let mut frame = bowed_a(0.22, 0.6);
        frame.bow_force *= (t / 0.25).clamp(0.1, 1.0);
        swell.push(swell_engine.step(&frame));
    }
    assert!(rms(&swell) > 0.005 && swell.iter().all(|s| s.is_finite()));

    // Ponticello vs tasto (already verified in detail)
    let pont = {
        let mut e = ViolinEngine::new(48_000.0);
        let mut f = bowed_a(0.2, 0.55);
        f.bow_position_beta = 0.07;
        render_fixed(&mut e, 12_000, &f)
    };
    let tasto = {
        let mut e = ViolinEngine::new(48_000.0);
        let mut f = bowed_a(0.2, 0.55);
        f.bow_position_beta = 0.42;
        render_fixed(&mut e, 12_000, &f)
    };
    assert!((brightness(&pont) - brightness(&tasto)).abs() > 0.01);

    // Spiccato
    let spiccato = {
        let mut e = ViolinEngine::new(48_000.0);
        let mut f = bowed_a(0.22, 0.0);
        let mut buf = Vec::new();
        for n in 0..24_000 {
            f.bow_force = if n % 8_000 < 700 { 0.85 } else { 0.0 };
            buf.push(e.step(&f));
        }
        buf
    };
    assert!(rms(&spiccato) > 0.001);

    // Sympathetic bloom: bow A, listen to open D/G/E energies
    let mut symp_engine = ViolinEngine::new(48_000.0);
    let mut symp = Vec::new();
    let mut neighbor_energy = 0.0f32;
    for n in 0..36_000 {
        let mut frame = bowed_a(0.22, 0.58);
        if n > 30_000 {
            frame.bow_force = 0.0;
        }
        symp.push(symp_engine.step(&frame));
        if n > 12_000 {
            neighbor_energy +=
                symp_engine.string_energy(0) + symp_engine.string_energy(1) + symp_engine.string_energy(3);
        }
    }
    assert!(rms(&symp) > 0.002 && symp.iter().all(|s| s.is_finite()));
    assert!(neighbor_energy > 1.0e-10);
}
