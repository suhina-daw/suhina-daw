// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 48_000.0;
const RATES: [f64; 6] = [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0, 384_000.0];

fn chroma(sample_rate: f64, settings: &[(usize, f64)]) -> Chroma {
    let mut c = Chroma::new();
    for &(index, value) in settings {
        c.set_param(index, value);
    }
    let _ = c.prepare(sample_rate);
    c
}

/// `frames` frames of a sine of `hz` at `level` on both sides, at `sample_rate`.
fn sine(hz: f64, level: f64, frames: usize, sample_rate: f64) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let v = ((std::f64::consts::TAU * hz * n as f64 / sample_rate).sin() * level) as f32;
            [v, v]
        })
        .collect()
}

/// Loud, nasty input: noise with sudden spikes up to +60 dB, a different side each time,
/// steps and silences.
fn hostile(frames: usize) -> Vec<f32> {
    let mut seed = 0x1234_5678_u32;
    let mut out = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        for side in 0..2 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            let v = match (n / 997) % 4 {
                0 => noise * 4.0,
                1 if (n + side * 13) % 61 == 0 => noise.signum() * 1_000.0,
                1 => noise * 0.01,
                2 => 30.0,
                _ => 0.0,
            };
            out.push(v);
        }
    }
    out
}

/// Amplitude of `hz` on the left side from frame `from` on, from one DFT bin.
fn level(signal: &[f32], hz: f64, from: usize, sample_rate: f64) -> f64 {
    let frames = signal.as_chunks::<2>().0.get(from..).unwrap_or_default();
    let (mut re, mut im) = (0.0, 0.0);
    for (n, [l, _]) in frames.iter().enumerate() {
        let w = std::f64::consts::TAU * hz * n as f64 / sample_rate;
        re += f64::from(*l) * w.cos();
        im += f64::from(*l) * w.sin();
    }
    2.0 * re.hypot(im) / frames.len().max(1) as f64
}

fn rms(signal: &[f32], from_frame: usize) -> f64 {
    let frames = signal.as_chunks::<2>().0.get(from_frame..).unwrap_or_default();
    (frames.iter().map(|[l, r]| (f64::from(*l).powi(2) + f64::from(*r).powi(2)) * 0.5).sum::<f64>()
        / frames.len().max(1) as f64)
        .sqrt()
}

suhina_device_api::conformance_test!(Chroma::with_rate);

#[test]
fn reports_the_lookahead_plus_oversampler_as_latency_at_every_rate() {
    // At 48 kHz: 120 frames of lookahead + 2 frames of half-band oversampler.
    assert_eq!(Chroma::new().latency(), 122);
    assert_eq!(Chroma::new().latency(), latency_frames(SR) as u32);
    for (sr, lookahead) in RATES.into_iter().zip([20, 56, 111, 240, 480, 960]) {
        assert_eq!(lookahead_frames(sr), lookahead, "{sr}");
        assert_eq!(latency_frames(sr), lookahead + 2, "{sr}");
        assert_eq!(chroma(sr, &[]).latency(), (lookahead + 2) as u32, "{sr}");
    }
}

#[test]
fn reports_the_fixed_lookahead_in_milliseconds() {
    assert_eq!(LOOKAHEAD_SECONDS, 0.0025);
    assert_eq!(crate::panel::WIDTH, 420.0);
}

#[test]
fn never_exceeds_the_ceiling_at_any_rate_and_setting() {
    let settings = [
        [
            (param::LOUDNESS, 24.0),
            (param::SATURATION, 1.0),
            (param::COLOR, 1.0),
            (param::CEILING, 0.0),
            (param::HALO, 1.0),
        ],
        [
            (param::LOUDNESS, 12.0),
            (param::SATURATION, 0.8),
            (param::COLOR, -1.0),
            (param::CEILING, -12.0),
            (param::HALO, 0.8),
        ],
        [
            (param::LOUDNESS, -12.0),
            (param::SATURATION, 0.0),
            (param::COLOR, 0.0),
            (param::CEILING, -0.3),
            (param::HALO, 0.0),
        ],
        [
            (param::LOUDNESS, 24.0),
            (param::SATURATION, 1.0),
            (param::COLOR, 0.0),
            (param::CEILING, -0.3),
            (param::HALO, 1.0),
        ],
    ];
    for sr in RATES {
        for settings in settings {
            let mut c = chroma(sr, &settings);
            let limit =
                db_to_gain(settings.iter().find(|&&(i, _)| i == param::CEILING).map_or(0.0, |&(_, v)| v as f32));
            let mut s = hostile(12_000);
            for (i, block) in s.chunks_mut(2 * 257).enumerate() {
                if i % 5 == 3 {
                    let release = if i % 2 == 0 { 0.005 } else { 1.0 };
                    c.set_param(param::RELEASE, release);
                    c.set_param(param::HALO, if i % 2 == 0 { 1.0 } else { 0.0 });
                }
                c.process(&ProcessContext::default(), block);
            }
            if let Some(n) = s.iter().position(|v| !v.is_finite() || v.abs() > limit) {
                panic!("{sr} Hz, {settings:?}: sample {n} is {:?} over {limit} (ceiling)", s.get(n));
            }
        }
    }
}

#[test]
fn stays_finite_and_bounded_under_hostile_input_and_parameters() {
    for sr in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 384_000.0] {
        let mut c = chroma(sr, &[]);
        for step in 0..8 {
            for (index, parameter) in INFO.params.iter().enumerate() {
                let value = match (step + index) % 4 {
                    0 => parameter.min,
                    1 => parameter.max,
                    2 => parameter.default,
                    _ => f64::NAN,
                };
                c.set_param(index, value);
            }
            let mut s = hostile(2_000);
            c.process(&ProcessContext { tempo: f64::NAN, beat: -1e300, playing: true }, &mut s);
            assert!(s.iter().all(|v| v.is_finite() && v.abs() <= 1.0 + 1e-6), "{sr} step {step}");
        }
        let mut silly = [f32::NAN, f32::INFINITY, 1e30, -1e30, 0.5, f32::NEG_INFINITY];
        c.process(&ProcessContext::default(), &mut silly);
        assert!(silly.iter().all(|v| v.is_finite()), "{sr}: hostile input left the device non-finite");
        let readouts = c.readouts().expect("Chroma publishes readouts");
        assert!(readouts[..4].iter().all(|v| v.is_finite()), "{sr}: non-finite readout");
        let mut odd = [0.1f32, 0.2, 0.7];
        c.reset();
        c.process(&ProcessContext::default(), &mut odd);
        assert_eq!(odd.get(2), Some(&0.7));
    }
}

#[test]
fn saturation_adds_harmonic_weight_to_peaks() {
    let harmonics = |saturation| {
        let mut c = chroma(
            SR,
            &[
                (param::LOUDNESS, 6.0),
                (param::SATURATION, saturation),
                (param::COLOR, 0.0),
                (param::CEILING, 0.0),
                (param::HALO, 0.0),
                (param::RESIDUAL, 1.0),
            ],
        );
        let mut s = sine(200.0, 0.3, 48_000, SR);
        c.process(&ProcessContext::default(), &mut s);
        let fundamental = level(&s, 200.0, 4_800, SR);
        let third = level(&s, 600.0, 4_800, SR);
        let second = level(&s, 400.0, 4_800, SR);
        (third / fundamental.max(1e-9), second / fundamental.max(1e-9))
    };
    let (clean, clean_even) = harmonics(0.0);
    let (driven, driven_even) = harmonics(0.8);
    assert!(clean < 1e-4, "clean saturation should be linear: {clean}");
    assert!(driven > 0.01, "saturation should add third harmonic: {driven}");
    assert!(driven > 10.0 * clean, "{driven} {clean}");
    assert!(driven_even > 0.001, "the asymmetric curve should add even harmonics: {driven_even}");
    assert!(driven_even > 5.0 * clean_even, "{driven_even} {clean_even}");
}

#[test]
fn color_tilts_the_spectrum_around_the_pivot() {
    let ratio = |color| {
        let mut c = chroma(
            SR,
            &[
                (param::LOUDNESS, 0.0),
                (param::SATURATION, 0.0),
                (param::COLOR, color),
                (param::CEILING, 0.0),
                (param::HALO, 0.0),
                (param::RESIDUAL, 1.0),
            ],
        );
        let mut s: Vec<f32> = (0..48_000)
            .flat_map(|n| {
                let t = n as f64 / SR;
                let lf = 0.05 * (std::f64::consts::TAU * 120.0 * t).sin();
                let hf = 0.05 * (std::f64::consts::TAU * 4_000.0 * t).sin();
                [(lf + hf) as f32, (lf + hf) as f32]
            })
            .collect();
        c.process(&ProcessContext::default(), &mut s);
        level(&s, 4_000.0, 4_800, SR) / level(&s, 120.0, 4_800, SR).max(1e-9)
    };
    let warm = ratio(-0.8);
    let bright = ratio(0.8);
    assert!(bright > 2.0 * warm, "warm {warm} bright {bright}");
}

#[test]
fn color_glides_in_the_parameter_ramp_time() {
    let mut c = chroma(SR, &[(param::COLOR, -0.5)]);
    c.set_param(param::COLOR, 1.0);
    let ramp = Smoother::ramp_frames(RAMP_SECONDS, SR) as usize;
    let mut block = vec![0.0f32; 2 * (ramp + 2)];
    c.process(&ProcessContext::default(), &mut block);
    assert!(
        (c.color.current() - 1.0).abs() < 1e-6,
        "Color did not reach its target in its ramp: {}",
        c.color.current()
    );
    assert_eq!(c.tuned_color, 1.0, "the filters should be tuned to the final Color");
    assert_eq!(c.retune_in, 0);
}

#[test]
fn residual_at_zero_is_the_phase_aligned_dry_path() {
    let input: Vec<f32> = test_signal(4_096).into_iter().map(|v| v * 0.05).collect();
    let mut output = input.clone();
    let mut c = chroma(
        SR,
        &[
            (param::LOUDNESS, 12.0),
            (param::SATURATION, 1.0),
            (param::CEILING, 0.0),
            (param::HALO, 0.0),
            (param::RESIDUAL, 0.0),
        ],
    );
    c.process(&ProcessContext::default(), &mut output);
    let mut oversamplers = [IirOversampler2x::new(); 2];
    let mut dry = Vec::with_capacity(input.len());
    for &[left, right] in input.as_chunks::<2>().0 {
        dry.push(oversamplers[0].process(f64::from(left), |sample| sample) as f32);
        dry.push(oversamplers[1].process(f64::from(right), |sample| sample) as f32);
    }
    let delay = lookahead_frames(SR) * 2;
    let mut expected = vec![0.0f32; input.len()];
    expected[delay..].copy_from_slice(&dry[..input.len() - delay]);
    assert_eq!(output, expected);
}

#[test]
fn residual_at_half_keeps_high_frequencies_phase_aligned() {
    let input = sine(18_000.0, 0.05, 48_000, SR);
    let mut output = input.clone();
    let mut c = chroma(
        SR,
        &[
            (param::LOUDNESS, 0.0),
            (param::SATURATION, 0.0),
            (param::COLOR, 0.0),
            (param::CEILING, 0.0),
            (param::HALO, 0.0),
            (param::RESIDUAL, 0.5),
        ],
    );
    c.process(&ProcessContext::default(), &mut output);
    let ratio = level(&output, 18_000.0, 4_800, SR) / level(&input, 18_000.0, 4_800, SR).max(1e-9);
    assert!((ratio - 1.0).abs() < 0.03, "18 kHz at 50% Residual: {ratio}");
}

#[test]
fn non_finite_input_matches_zero_in_both_paths() {
    let clean: Vec<f32> = test_signal(4_096).into_iter().map(|v| v * 0.05).collect();
    let mut zeroed = clean.clone();
    zeroed[200] = 0.0;
    zeroed[201] = 0.0;
    let mut corrupted = clean;
    corrupted[200] = f32::NAN;
    corrupted[201] = f32::INFINITY;
    let mut a = zeroed.clone();
    let mut b = corrupted;
    chroma(SR, &[(param::RESIDUAL, 0.5)]).process(&ProcessContext::default(), &mut a);
    chroma(SR, &[(param::RESIDUAL, 0.5)]).process(&ProcessContext::default(), &mut b);
    assert_eq!(a, b);
}

#[test]
fn the_saturation_dc_blocker_has_its_documented_five_hertz_corner() {
    let mut path = Path::new(SR);
    path.set_color(SR, 0.0);
    let tau_frames = (SR / (std::f64::consts::TAU * 5.0)).round() as usize;
    let mut last = 0.0;
    for _ in 0..tau_frames {
        last = path.process(1.0, 0.0);
    }
    let expected = (-1.0f64).exp();
    assert!((last - expected).abs() < 0.03, "decayed to {last}, expected {expected}");
}

#[test]
fn release_recovers_fast_or_slow_as_asked() {
    let recovery = |release| {
        let mut c = chroma(
            SR,
            &[
                (param::LOUDNESS, 12.0),
                (param::SATURATION, 0.35),
                (param::CEILING, -6.0),
                (param::RELEASE, release),
                (param::HALO, 0.0),
            ],
        );
        let mut burst = sine(1_000.0, 4.0, 4_800, SR);
        c.process(&ProcessContext::default(), &mut burst);
        let after = (0.02 * SR) as usize;
        let mut quiet = sine(1_000.0, 0.01, after, SR);
        c.process(&ProcessContext::default(), &mut quiet);
        c.gain_reduction_db()
    };
    let (fast, slow) = (recovery(0.005), recovery(0.8));
    assert!(fast < 1.5, "{fast}");
    assert!(slow > 8.0, "{slow}");
}

#[test]
fn halo_adds_a_blurred_tail_after_the_direct_sound_stops() {
    let tail_energy = |halo| {
        let mut c = chroma(
            SR,
            &[
                (param::LOUDNESS, 0.0),
                (param::SATURATION, 0.0),
                (param::COLOR, 0.0),
                (param::CEILING, 0.0),
                (param::HALO, halo),
                (param::RESIDUAL, 1.0),
            ],
        );
        let mut tone = sine(500.0, 0.3, 24_000, SR);
        c.process(&ProcessContext::default(), &mut tone);
        let mut tail = vec![0.0f32; 2 * 14_400];
        c.process(&ProcessContext::default(), &mut tail);
        rms(&tail, 4_800)
    };
    let off = tail_energy(0.0);
    let on = tail_energy(1.0);
    assert!(off < 1e-3, "Halo off should leave no appreciable tail: {off}");
    assert!(on > 5e-3, "Halo on should leave a tail: {on}");
    assert!(on > 20.0 * off, "{on} {off}");
}

#[test]
fn freeze_latches_the_halo_texture_and_crossfades_both_ways() {
    let mut c = chroma(
        SR,
        &[
            (param::LOUDNESS, 0.0),
            (param::SATURATION, 0.0),
            (param::COLOR, 0.0),
            (param::CEILING, 0.0),
            (param::HALO, 1.0),
            (param::RESIDUAL, 1.0),
        ],
    );
    let mut tone = sine(500.0, 0.3, 24_000, SR);
    c.process(&ProcessContext::default(), &mut tone);
    // Hold the tone into the latch and process small blocks to see the crossfade move.
    c.set_param(param::FREEZE, 1.0);
    let mut introduce = sine(500.0, 0.3, 16, SR);
    c.process(&ProcessContext::default(), &mut introduce);
    let rising = c.freeze_crossfade();
    assert!(rising > 0.0 && rising < 1.0, "engage crossfade should be part-way after 16 frames: {rising}");
    let mut settle = sine(500.0, 0.3, 2_400, SR);
    c.process(&ProcessContext::default(), &mut settle);
    assert!((c.freeze_crossfade() - 1.0).abs() < 1e-6, "crossfade should settle at held: {}", c.freeze_crossfade());
    assert!((c.readouts().expect("readouts")[readout::FREEZE] - 1.0).abs() < 1e-6, "readout shows the latch is held");
    // While frozen, silence still keeps the held texture sounding.
    let mut silence = vec![0.0f32; 2 * 24_000];
    c.process(&ProcessContext::default(), &mut silence);
    let held_energy = rms(&silence, 12_000);
    assert!(held_energy > 1e-3, "frozen Halo texture should keep sounding: {held_energy}");
    assert!((c.freeze_crossfade() - 1.0).abs() < 1e-6);
    // Toggling off crossfades back to live Halo and releases the latch.
    c.set_param(param::FREEZE, 0.0);
    let mut release = vec![0.0f32; 2 * 16];
    c.process(&ProcessContext::default(), &mut release);
    let falling = c.freeze_crossfade();
    assert!((0.0..1.0).contains(&falling), "release crossfade should move away from held: {falling}");
    let mut rest = vec![0.0f32; 2 * 48_000];
    c.process(&ProcessContext::default(), &mut rest);
    assert_eq!(c.freeze_crossfade(), 0.0, "crossfade returns to live");
    assert_eq!(c.readouts().expect("readouts")[readout::FREEZE], 0.0);
    let live_energy = rms(&rest, 36_000);
    assert!(
        live_energy < held_energy * 0.05,
        "live Halo should have released the held texture: {live_energy} vs {held_energy}"
    );
}

#[test]
fn freeze_crossfade_does_not_click_and_resets_with_the_latch() {
    let mut c = chroma(
        SR,
        &[
            (param::LOUDNESS, 0.0),
            (param::SATURATION, 0.0),
            (param::COLOR, 0.0),
            (param::CEILING, 0.0),
            (param::HALO, 1.0),
            (param::RESIDUAL, 1.0),
        ],
    );
    let mut tone = sine(440.0, 0.25, 24_000, SR);
    c.process(&ProcessContext::default(), &mut tone);
    c.set_param(param::FREEZE, 1.0);
    let mut around = sine(440.0, 0.25, 512, SR);
    let before = c.freeze_crossfade();
    let mut previous =
        [tone.get(tone.len().saturating_sub(2)).copied().unwrap_or(0.0), tone.last().copied().unwrap_or(0.0)];
    let mut max_step = 0.0f32;
    for block in around.chunks_mut(2 * 32) {
        c.process(&ProcessContext::default(), block);
        for &[l, r] in block.as_chunks::<2>().0 {
            max_step = max_step.max((l - previous[0]).abs()).max((r - previous[1]).abs());
            previous = [l, r];
        }
    }
    assert!(before == 0.0 && c.freeze_crossfade() > 0.0);
    assert!(max_step < 0.5, "crossfade should not jump: {max_step}");

    c.set_param(param::FREEZE, 1.0);
    c.reset();
    assert_eq!(c.freeze_crossfade(), 1.0, "reset settles the latch at its parameter");
    c.set_param(param::FREEZE, 0.0);
    let mut block = vec![0.0f32; 2 * 2_400];
    c.process(&ProcessContext::default(), &mut block);
    assert_eq!(c.freeze_crossfade(), 0.0);
}

#[test]
fn readouts_start_idle_and_track_the_meter() {
    let mut c = chroma(SR, &[(param::CEILING, -0.5)]);
    let idle = c.readouts().expect("readouts");
    assert_eq!(idle[readout::GAIN_REDUCTION], 0.0);
    assert_eq!(idle[readout::OUTPUT], -60.0);
    assert_eq!(idle[readout::CEILING], -0.5);
    assert_eq!(idle[readout::FREEZE], 0.0);
    let mut loud = sine(1_000.0, 4.0, 4_800, SR);
    c.process(&ProcessContext::default(), &mut loud);
    let live = c.readouts().expect("readouts");
    assert!(live[readout::GAIN_REDUCTION] > 1.0, "hot signal should show gain reduction: {:?}", live[0]);
    assert!(live[readout::OUTPUT] <= 0.01, "output readout should respect the ceiling: {:?}", live[1]);
    c.reset();
    let cleared = c.readouts().expect("readouts");
    assert_eq!(cleared[readout::GAIN_REDUCTION], 0.0);
    assert_eq!(cleared[readout::OUTPUT], -60.0);
}
