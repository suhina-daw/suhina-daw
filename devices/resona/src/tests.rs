// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::f64::consts::TAU;

use suhina_device_api::conformance::test_signal;
use suhina_device_api::{Device, NoteEvent, ProcessContext};

use super::*;

const SR: f64 = 48_000.0;

fn resona(settings: &[(usize, f64)]) -> Resona {
    let mut r = Resona::new();
    for &(index, value) in settings {
        r.set_param(index, value);
    }
    r.reset();
    r
}

fn processing(r: &mut Resona, samples: &mut [f32]) {
    r.process(&ProcessContext::default(), samples);
}

fn left_peak(signal: &[f32], from: usize) -> f32 {
    signal.as_chunks::<2>().0.iter().skip(from).fold(0.0f32, |m, [l, _]| m.max(l.abs()))
}

/// One side's samples from an interleaved stereo buffer.
fn side(signal: &[f32], right: bool) -> Vec<f64> {
    signal.as_chunks::<2>().0.iter().map(|frame| f64::from(frame[usize::from(right)])).collect()
}

/// Magnitude of `hz` over `frames` samples from `from` (complex DFT at one bin).
fn magnitude(samples: &[f64], from: usize, frames: usize, hz: f64, rate: f64) -> f64 {
    let end = (from + frames).min(samples.len());
    let slice = samples.get(from..end).unwrap_or_default();
    let (mut re, mut im) = (0.0, 0.0);
    for (n, &v) in slice.iter().enumerate() {
        let phase = TAU * hz * n as f64 / rate;
        re += v * phase.cos();
        im += v * phase.sin();
    }
    2.0 * re.hypot(im) / slice.len().max(1) as f64
}

/// The strongest frequency in `low..=high` scanned in small steps.
fn peak_frequency(samples: &[f64], from: usize, frames: usize, low: f64, high: f64, step: f64, rate: f64) -> f64 {
    let mut best = (0.0, low);
    let mut hz = low;
    while hz <= high {
        let level = magnitude(samples, from, frames, hz, rate);
        if level > best.0 {
            best = (level, hz);
        }
        hz += step;
    }
    best.1
}

/// Renders an impulse (both sides) after `pre_roll` frames of silence at `SR`.
fn impulse_response(r: &mut Resona, pre_roll: usize, frames: usize) -> Vec<f32> {
    let mut signal = vec![0.0f32; frames * 2];
    if let Some(frame) = signal.get_mut(pre_roll * 2..pre_roll * 2 + 2) {
        frame.copy_from_slice(&[1.0, 1.0]);
    }
    for block in signal.chunks_mut(2048) {
        r.process(&ProcessContext::default(), block);
    }
    signal
}

/// A held sine, different on each side, rendered in blocks.
fn sine_input(hz: f64, frames: usize, rate: f64) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let v = 0.2 * (TAU * hz * n as f64 / rate).sin() as f32;
            [v, -v]
        })
        .collect()
}

fn all_notes_off(r: &mut Resona) {
    r.event(NoteEvent::AllNotesOff);
}

suhina_device_api::conformance_test!(Resona::with_rate);

#[test]
fn default_impulse_rings_and_is_bounded() {
    let mut r = resona(&[]);
    let frames = 48_000;
    let mut signal = vec![0.0f32; frames * 2];
    signal[0] = 0.5;
    signal[1] = 0.5;
    processing(&mut r, &mut signal);
    let peak = signal.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.01 && peak <= 1.0, "peak {peak}");
    let early = left_peak(&signal, 60);
    let late = left_peak(&signal, 40_000);
    assert!(early > late * 10.0, "early {early}, late {late}");
    assert!(signal.iter().all(|v| v.is_finite()));
}

#[test]
fn all_types_are_stable_under_loud_noise_and_extreme_settings() {
    for kind in 0..=6_i32 {
        let kind_value = f64::from(kind);
        let mut r = resona(&[
            (param::TYPE, kind_value),
            (param::QUALITY, 3.0),
            (param::DECAY, 35.0),
            (param::MATERIAL, 1.0),
            (param::RADIUS, 0.0),
            (param::BRIGHTNESS, 1.0),
            (param::INHARMONICS, 1.0),
            (param::OPENING, 0.0),
            (param::HIT, 0.0),
            (param::POS_L, 1.0),
            (param::POS_R, 0.0),
            (param::GAIN, 15.0),
            (param::MIX, 1.0),
            (param::WIDTH, 0.0),
        ]);
        let mut signal = test_signal(24_000);
        for frame in signal.chunks_mut(2 * 1024) {
            r.process(&ProcessContext::default(), frame);
        }
        assert!(signal.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-5), "type {kind_value}");
    }
}

#[test]
fn extreme_controls_stay_finite_and_bounded() {
    let mut r = Resona::new();
    let mut signal = test_signal(16_000);
    for (step, block) in signal.chunks_mut(2 * 512).enumerate() {
        for (i, p) in INFO.params.iter().enumerate() {
            let value = match (step + i) % 4 {
                0 => p.min,
                1 => p.max,
                2 => p.default,
                _ => f64::NAN,
            };
            r.set_param(i, value);
        }
        r.process(&ProcessContext::default(), block);
    }
    assert!(signal.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-5));
    // Hostile input values produce a finite, bounded output too.
    let mut hostile = [f32::NAN, f32::INFINITY, 1e30, -1e30, f32::NEG_INFINITY, 0.5, 0.25];
    r.process(&ProcessContext::default(), &mut hostile);
    assert!(hostile.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-5));
}

#[test]
fn switching_models_does_not_click() {
    let mut r = resona(&[(param::DECAY, 2.0)]);
    let mut signal = vec![0.0f32; 48_000 * 2];
    for (i, f) in signal.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        let v = if i < 4_800 { ((t * 261.63 * std::f32::consts::TAU).sin()) * 0.5 } else { 0.0 };
        f[0] = v;
        f[1] = v;
    }
    r.process(&ProcessContext::default(), &mut signal[..2 * 4_800]);
    for (type_value, at) in [(resonator_type::PIPE as f64, 4_800usize), (resonator_type::BEAM as f64, 24_000)] {
        r.set_param(param::TYPE, type_value);
        let end = (at + 8_000).min(48_000);
        r.process(&ProcessContext::default(), &mut signal[2 * at..2 * end]);
    }
    assert!(signal.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-5));
    let largest_step =
        signal.chunks(2).collect::<Vec<_>>().windows(2).map(|w| (w[0][0] - w[1][0]).abs()).fold(0.0f32, f32::max);
    assert!(largest_step < 0.2, "largest step {largest_step}");
}

#[test]
fn tune_and_modal_ratios_match_the_measured_laws() {
    // Each type's base ratios.
    let mut r = resona(&[(param::TYPE, resonator_type::BEAM as f64)]);
    r.rebuild_structure();
    let beam: Vec<f64> = r.base_ratios[..5].to_vec();
    for (got, want) in beam.iter().zip([1.0, 2.7565, 5.4039, 8.9330, 13.344]) {
        assert!((got - want).abs() < 0.01, "beam ratio {got} vs {want}");
    }
    r.set_param(param::TYPE, resonator_type::MEMBRANE as f64);
    r.set_param(param::RATIO, 0.5);
    r.rebuild_structure();
    // Membrane at Ratio 50 %: 1, 1.067, 1.303, ...
    assert!((r.base_ratios[0] - 1.0).abs() < 1e-9);
    assert!((r.base_ratios[1] - 1.067).abs() < 0.01, "membrane second {}", r.base_ratios[1]);
    assert!((r.base_ratios[3] - 1.303).abs() < 0.02, "membrane fourth {}", r.base_ratios[3]);
    r.set_param(param::TYPE, resonator_type::PLATE as f64);
    r.rebuild_structure();
    // Plate at Ratio 50 %: 1, 1.140, 1.698, ...
    assert!((r.base_ratios[1] - 1.140).abs() < 0.01, "plate second {}", r.base_ratios[1]);
    assert!((r.base_ratios[3] - 1.698).abs() < 0.02, "plate fourth {}", r.base_ratios[3]);

    // Tune C4 and C5 fundamentals, measured from the impulse response.
    for (hz, tolerance) in [(261.63, 1.0), (523.25, 1.5)] {
        let mut r = resona(&[
            (param::TYPE, resonator_type::STRING as f64),
            (param::TUNE, hz),
            (param::QUALITY, 3.0),
            (param::DECAY, 1.0),
            (param::BRIGHTNESS, -1.0),
            (param::MIX, 1.0),
            (param::HIT, 0.0),
            (param::POS_L, 0.0),
            (param::POS_R, 0.0),
        ]);
        let signal = impulse_response(&mut r, 0, 24_000);
        let left = side(&signal, false);
        let found = peak_frequency(&left, 64, 12_000, hz * 0.9, hz * 1.1, 0.25, SR);
        assert!((found - hz).abs() < tolerance, "tune {hz}: found {found}");
    }
}

#[test]
fn pipe_and_tube_tuning_and_radius_follow_the_end_correction() {
    let mut r = resona(&[
        (param::TYPE, resonator_type::PIPE as f64),
        (param::RADIUS, 0.5),
        (param::DECAY, 0.8),
        (param::MIX, 1.0),
    ]);
    let signal = impulse_response(&mut r, 0, 24_000);
    let left = side(&signal, false);
    // 251 Hz at C4, Radius 50 %.
    let found = peak_frequency(&left, 64, 12_000, 230.0, 270.0, 0.25, SR);
    assert!((found - 251.1).abs() < 3.0, "pipe {found}");

    let mut r = resona(&[
        (param::TYPE, resonator_type::TUBE as f64),
        (param::RADIUS, 0.5),
        (param::DECAY, 0.8),
        (param::MIX, 1.0),
    ]);
    let signal = impulse_response(&mut r, 0, 24_000);
    let left = side(&signal, false);
    let found = peak_frequency(&left, 64, 12_000, 220.0, 260.0, 0.25, SR);
    assert!((found - 241.4).abs() < 4.0, "tube {found}");

    // Pipe at Radius 100 % sounds at Tune (258 Hz after the small end correction).
    let mut r = resona(&[
        (param::TYPE, resonator_type::PIPE as f64),
        (param::RADIUS, 1.0),
        (param::DECAY, 0.8),
        (param::MIX, 1.0),
    ]);
    let signal = impulse_response(&mut r, 0, 24_000);
    let left = side(&signal, false);
    let found = peak_frequency(&left, 64, 12_000, 235.0, 275.0, 0.25, SR);
    assert!((found - 258.3).abs() < 3.0, "pipe radius 100 {found}");

    // Opening 0 % closes the Pipe at one end: its fundamental drops an octave.
    let mut r = resona(&[
        (param::TYPE, resonator_type::PIPE as f64),
        (param::OPENING, 0.0),
        (param::RADIUS, 0.5),
        (param::DECAY, 0.8),
        (param::MIX, 1.0),
    ]);
    let signal = impulse_response(&mut r, 0, 24_000);
    let left = side(&signal, false);
    let found = peak_frequency(&left, 64, 12_000, 100.0, 160.0, 0.25, SR);
    assert!((found - 125.5).abs() < 5.0, "closed pipe {found}");
}

#[test]
fn decay_scales_ring_time_and_material_tilts_damping() {
    // Internal damping law: soft Material damps highs, metallic Material damps lows.
    assert!(damping_multiplier(-1.0, 4.0) > damping_multiplier(0.0, 4.0) * 2.0);
    assert!(damping_multiplier(1.0, 0.0) > damping_multiplier(0.0, 0.0) * 3.0);
    assert!(damping_multiplier(1.0, 5.0) < damping_multiplier(1.0, 1.0));

    let ring_time = |decay: f64| {
        let mut r = resona(&[
            (param::TYPE, resonator_type::BEAM as f64),
            (param::DECAY, decay),
            (param::QUALITY, 3.0),
            (param::MIX, 1.0),
        ]);
        let frames = SR as usize;
        let signal = impulse_response(&mut r, 0, frames);
        let left = side(&signal, false);
        // Find the amplitude at the fundamental early and late (same window, whole cycles).
        let early = magnitude(&left, 480, 4_800, 261.63, SR);
        let late = magnitude(&left, 14_400, 4_800, 261.63, SR);
        early / late.max(1e-12)
    };
    let short = ring_time(0.3);
    let long = ring_time(1.2);
    assert!(short > long * 2.0, "short {short}, long {long}");
}

#[test]
fn midi_note_tracking_sets_pitch_and_tracking_modes() {
    let pitch = |key: u8, extra: &[(usize, f64)]| {
        let mut settings = vec![
            (param::TYPE, resonator_type::STRING as f64),
            (param::MIDI_FREQUENCY, 1.0),
            (param::DECAY, 1.0),
            (param::BRIGHTNESS, -1.0),
            (param::MIX, 1.0),
            (param::HIT, 0.0),
            (param::POS_L, 0.0),
            (param::POS_R, 0.0),
        ];
        settings.extend_from_slice(extra);
        let mut r = resona(&settings);
        r.event(NoteEvent::On { key, velocity: 1.0 });
        let signal = impulse_response(&mut r, 0, 24_000);
        let left = side(&signal, false);
        peak_frequency(&left, 64, 12_000, 180.0, 480.0, 0.25, SR)
    };
    let a3 = pitch(57, &[]);
    assert!((a3 - 220.0).abs() < 1.0, "A3 {a3}");
    let up = pitch(57, &[(param::TRANSPOSE, 12.0)]);
    assert!((up - 440.0).abs() < 2.0, "transpose {up}");
    let fine = pitch(57, &[(param::FINE, 50.0)]);
    assert!((fine - 226.45).abs() < 1.5, "fine {fine}");

    // Low keeps the lowest held note; Last follows the newest and does not fall back.
    let mut r = resona(&[(param::MIDI_FREQUENCY, 1.0), (param::MIDI_MODE, 1.0)]);
    r.event(NoteEvent::On { key: 57, velocity: 1.0 });
    r.event(NoteEvent::On { key: 60, velocity: 1.0 });
    r.event(NoteEvent::On { key: 64, velocity: 1.0 });
    assert_eq!(r.selected_key, Some(57));
    r.event(NoteEvent::Off { key: 57, velocity: 0.0 });
    assert_eq!(r.selected_key, Some(60));
    r.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    assert_eq!(r.selected_key, Some(64));
    r.set_param(param::MIDI_MODE, 0.0);
    r.reset();
    r.event(NoteEvent::On { key: 60, velocity: 1.0 });
    r.event(NoteEvent::On { key: 64, velocity: 1.0 });
    assert_eq!(r.selected_key, Some(64));
    r.event(NoteEvent::Off { key: 64, velocity: 0.0 });
    assert_eq!(r.selected_key, Some(64), "Last does not go back to an older held note");
    r.event(NoteEvent::On { key: 62, velocity: 1.0 });
    r.event(NoteEvent::PitchBend(0.5));
    r.set_param(param::PITCH_BEND_RANGE, 12.0);
    let expected = 440.0 * 2.0_f64.powf((f64::from(62u8) - 69.0 + 6.0) / 12.0);
    assert!((r.base_frequency() - expected).abs() < 0.1, "{} vs {expected}", r.base_frequency());
    r.event(NoteEvent::AllNotesOff);
    all_notes_off(&mut r);
}

#[test]
fn note_off_decay_stops_the_ring() {
    let tail = |off_decay: f64| {
        let mut r = resona(&[
            (param::TYPE, resonator_type::STRING as f64),
            (param::MIDI_FREQUENCY, 1.0),
            (param::NOTE_OFF, 1.0),
            (param::OFF_DECAY, off_decay),
            (param::DECAY, 2.0),
            (param::MIX, 1.0),
        ]);
        r.event(NoteEvent::On { key: 57, velocity: 1.0 });
        let mut signal = vec![0.0f32; 24_000 * 2];
        signal[0] = 1.0;
        signal[1] = 1.0;
        for block in signal.chunks_mut(1024) {
            r.process(&ProcessContext::default(), block);
        }
        r.event(NoteEvent::Off { key: 57, velocity: 0.0 });
        let mut release = vec![0.0f32; 24_000 * 2];
        for block in release.chunks_mut(1024) {
            r.process(&ProcessContext::default(), block);
        }
        let start = 16_000;
        let end = 24_000;
        release.as_chunks::<2>().0[start..end].iter().map(|[l, _]| f64::from(l * l)).sum::<f64>().sqrt()
    };
    let open = tail(0.0);
    let damped = tail(100.0);
    assert!(open > 1e-4, "open tail {open}");
    assert!(damped < open * 0.2, "damped {damped} vs open {open}");
}

#[test]
fn lfo_modulates_pitch_by_amount_phase_and_spin() {
    let pitched = |phase: f64, mode_spin: bool, spin: f64, pre_roll_frames: usize| {
        let mut r = resona(&[
            (param::TYPE, resonator_type::STRING as f64),
            (param::TUNE, 440.0),
            (param::DECAY, 0.5),
            (param::BRIGHTNESS, -1.0),
            (param::MIX, 1.0),
            (param::HIT, 0.0),
            (param::POS_L, 0.0),
            (param::POS_R, 0.0),
            (param::LFO_ON, 1.0),
            (param::LFO_AMOUNT, 1.0),
            (param::LFO_RATE, 1.0),
            (param::LFO_SHAPE, 0.0),
            (param::LFO_PHASE, phase),
            (param::LFO_MODE, if mode_spin { 1.0 } else { 0.0 }),
            (param::LFO_SPIN, spin),
        ]);
        let frames = pre_roll_frames + 20_000;
        let signal = impulse_response(&mut r, pre_roll_frames, frames);
        let left = side(&signal, false);
        let right = side(&signal, true);
        let from = pre_roll_frames + 256;
        let left_hz = peak_frequency(&left, from, 10_000, 180.0, 1_000.0, 0.5, SR);
        let right_hz = peak_frequency(&right, from, 10_000, 180.0, 1_000.0, 0.5, SR);
        (left_hz, right_hz)
    };
    // A quarter of a second at 1 Hz is the sine's positive peak: +1200 cents on the left;
    // Phase 180 puts the right side at -1200 cents.
    let (left, right) = pitched(180.0, false, 0.0, 12_000);
    assert!((left - 880.0).abs() < 20.0, "left {left}");
    assert!((right - 220.0).abs() < 15.0, "right {right}");
    let (left, right) = pitched(0.0, false, 0.0, 12_000);
    assert!((left - 880.0).abs() < 20.0 && (right - 880.0).abs() < 20.0, "{left} {right}");
    // Spin at 50 % runs the right LFO at 1.5 Hz: 3/8 cycle at 0.25 s, sin(0.75 pi) = 0.707.
    let (left, right) = pitched(0.0, true, 0.5, 12_000);
    assert!((left - 880.0).abs() < 20.0, "spin left {left}");
    assert!(right > 620.0 && right < 800.0, "spin right {right}");
}

#[test]
fn steady_tone_filter_shapes_the_resonated_output() {
    let ratio = |filter_on: bool| {
        let mut r = resona(&[
            (param::TYPE, resonator_type::STRING as f64),
            (param::DECAY, 5.0),
            (param::INHARMONICS, 0.0),
            (param::BRIGHTNESS, 0.0),
            (param::MIX, 1.0),
            (param::FILTER_ON, if filter_on { 1.0 } else { 0.0 }),
            (param::FILTER_FREQ, 1_000.0),
            (param::FILTER_WIDTH, 1.0),
        ]);
        let frames = 24_000;
        let mut signal: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let t = n as f64 / SR;
                let v = 0.05 * ((TAU * 1_000.0 * t).sin() + (TAU * 5_000.0 * t).sin());
                [v as f32, v as f32]
            })
            .collect();
        for block in signal.chunks_mut(2048) {
            r.process(&ProcessContext::default(), block);
        }
        let left = side(&signal, false);
        let from = frames - 8_192;
        magnitude(&left, from, 8_192, 5_000.0, SR) / magnitude(&left, from, 8_192, 1_000.0, SR).max(1e-12)
    };
    let off = ratio(false);
    let on = ratio(true);
    // The 1 kHz / 1 octave band-pass cuts 5 kHz well below 1 kHz.
    assert!(on < off * 0.35, "filter off {off}, on {on}");
}

#[test]
fn parameter_changes_are_smoothed() {
    // Mix jump from dry to wet while a steady continuous tone plays: the first frame moves only
    // by the 20 ms ramp, not by the whole step.
    let mut r = resona(&[(param::TYPE, resonator_type::STRING as f64), (param::DECAY, 1.0), (param::MIX, 0.0)]);
    let frames = 2_000;
    let mut whole = sine_input(200.0, frames * 2, SR);
    r.process(&ProcessContext::default(), &mut whole[..frames * 2]);
    let before = whole[frames * 2 - 2];
    r.set_param(param::MIX, 1.0);
    r.process(&ProcessContext::default(), &mut whole[frames * 2..frames * 4]);
    let first = whole[frames * 2];
    assert!((first - before).abs() < 0.03, "jump {before} -> {first}");
    // The ramp finishes: after 40 ms the mix has reached its target.
    let mut r = resona(&[(param::MIX, 0.0)]);
    let mut whole = sine_input(200.0, 8_000, SR);
    r.process(&ProcessContext::default(), &mut whole[..4_000]);
    r.set_param(param::MIX, 1.0);
    r.process(&ProcessContext::default(), &mut whole[4_000..8_000]);
    assert!(r.mix.is_settled());
    // Width smoothing on the same principle.
    let mut r = resona(&[(param::WIDTH, 0.0)]);
    let mut whole = sine_input(300.0, 2_000, SR);
    r.process(&ProcessContext::default(), &mut whole[..1_000]);
    let before = whole[998];
    r.set_param(param::WIDTH, 1.0);
    r.process(&ProcessContext::default(), &mut whole[1_000..2_000]);
    assert!((whole[1_000] - before).abs() < 0.05, "width jump {before} -> {}", whole[1_000]);
}

#[test]
fn smooth_width_and_width_law_follow_the_measured_mix() {
    // With a left-only impulse, Width 100 % sends nothing to the right; Width 0 % sends the sum
    // equally to both sides.
    let render = |width: f64| {
        let mut r = resona(&[
            (param::TYPE, resonator_type::STRING as f64),
            (param::DECAY, 1.0),
            (param::MIX, 1.0),
            (param::WIDTH, width),
        ]);
        let mut signal = vec![0.0f32; 24_000 * 2];
        signal[0] = 1.0;
        for block in signal.chunks_mut(1024) {
            r.process(&ProcessContext::default(), block);
        }
        let left = signal.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect::<Vec<_>>();
        let right = signal.as_chunks::<2>().0.iter().map(|f| f64::from(f[1])).collect::<Vec<_>>();
        (left, right)
    };
    let (left, right) = render(1.0);
    assert!(left.iter().map(|v| v.abs()).fold(0.0, f64::max) > 0.01);
    assert!(right.iter().all(|v| v.abs() < 1e-6), "right should be silent at Width 100 %");
    let (left, right) = render(0.0);
    for (l, r) in left.iter().zip(&right) {
        assert!((l - r).abs() < 1e-6, "mono sum expected, {l} vs {r}");
    }
}

#[test]
fn readouts_publish_note_and_limiter_values() {
    let mut r = resona(&[(param::TUNE, 261.63), (param::GAIN, 15.0)]);
    let mut signal = vec![0.0f32; 4_096 * 2];
    signal[0] = 1.0;
    signal[1] = 1.0;
    processing(&mut r, &mut signal);
    let readouts = r.readouts().unwrap_or([0.0; MAX_READOUTS]);
    // C4 in Live's naming is key 60 (C3 in Suhina's key names).
    assert_eq!(readouts[readout::NOTE], 60.0);
    assert!(readouts[readout::CENTS].abs() < 1.0);
    assert!(readouts[readout::LIMITER] >= 0.0);
    assert_eq!(readouts[readout::LIVE], 1.0);
}
