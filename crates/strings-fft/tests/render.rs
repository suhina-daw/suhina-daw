// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use strings_fft::{FftArticulation, FftEngineError, FftInstrument, FftStringsEngine};
use synth::random::Random;

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()))
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn autocorrelation_lag(samples: &[f32], min_lag: usize, max_lag: usize) -> usize {
    let mono: Vec<f32> = samples.as_chunks::<2>().0.iter().map(|frame| frame[0]).collect();
    let start = 12_000usize;
    let window = 12_000usize;
    let mut best = (min_lag, f64::NEG_INFINITY);
    for lag in min_lag..=max_lag {
        let mut dot = 0.0f64;
        let mut left_energy = 0.0f64;
        let mut right_energy = 0.0f64;
        for index in start..start + window {
            let left = f64::from(mono[index]);
            let right = f64::from(mono[index + lag]);
            dot += left * right;
            left_energy += left * left;
            right_energy += right * right;
        }
        let correlation = dot / (left_energy * right_energy).sqrt();
        if correlation > best.1 {
            best = (lag, correlation);
        }
    }
    assert!(best.1 > 0.5, "no clear periodic peak: correlation {}", best.1);
    best.0
}

#[test]
fn a_violin_note_sounds_and_stays_bounded() {
    let mut engine = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("48 kHz is supported");
    engine.note_on(69, 0.8);
    let mut output = vec![0.0f32; 24_000];
    engine.process_block(&mut output);
    assert!(output.iter().all(|sample| sample.is_finite()));
    let level = rms(&output);
    let high = peak(&output);
    assert!(level > 1.0e-6, "FFT violin was silent: rms {level}");
    assert!(high < 100.0, "FFT violin ran away: peak {high}");
}

#[test]
fn other_host_rates_render_finite_audio() {
    for rate in [44_100.0, 96_000.0, 192_000.0] {
        let mut engine = FftStringsEngine::new(FftInstrument::Violin, rate).expect("supported rate");
        engine.note_on(69, 0.8);
        let frames = (rate * 0.1) as usize;
        let mut output = vec![0.0f32; frames * 2];
        engine.process_block(&mut output);
        assert!(output.iter().all(|sample| sample.is_finite()), "non-finite output at {rate}");
        assert!(rms(&output) > 1.0e-6, "silent output at {rate}");
    }
}

#[test]
fn controls_and_reset_keep_the_output_finite() {
    let mut engine =
        FftStringsEngine::new_with_instruments(FftInstrument::Viola, 2, 48_000.0).expect("two instruments at 48 kHz");
    engine.set_articulation(FftArticulation::Spiccato);
    engine.set_dynamics(0.8);
    engine.set_vibrato_cents(50.0);
    engine.set_bow_position(0.4);
    engine.set_bow_noise(0.3);
    engine.set_release_rate(0.4);
    engine.set_stereo_width(0.6);
    engine.set_time_spread_ms(20.0);
    engine.set_harmonics(true);
    engine.set_mute(false);
    engine.set_polyphonic(true);
    engine.set_pitch_bend_semitones(0.5);
    engine.note_on(62, 0.7);
    let mut output = vec![0.0f32; 4_800];
    engine.process_block(&mut output);
    assert!(output.iter().all(|sample| sample.is_finite()));
    engine.choke();
    engine.all_notes_off();
    engine.reset();
    engine.process_block(&mut output);
    assert!(output.iter().all(|sample| sample.is_finite()));
}

#[test]
fn invalid_configuration_is_rejected() {
    assert!(matches!(
        FftStringsEngine::new(FftInstrument::Violin, f64::NAN),
        Err(FftEngineError::UnsupportedSampleRate(rate)) if rate.is_nan()
    ));
    assert_eq!(
        FftStringsEngine::new_with_instruments(FftInstrument::Violin, 0, 48_000.0).err(),
        Some(FftEngineError::InvalidInstrumentCount(0))
    );
    assert_eq!(
        FftStringsEngine::new_with_instruments(FftInstrument::Violin, 9, 48_000.0).err(),
        Some(FftEngineError::InvalidInstrumentCount(9))
    );
}

#[test]
fn fresh_engines_render_identically() {
    for instrument in [FftInstrument::Violin, FftInstrument::Viola, FftInstrument::Cello, FftInstrument::Bass] {
        let render = || {
            let mut engine = FftStringsEngine::new(instrument, 48_000.0).expect("supported rate");
            engine.note_on(62, 0.8);
            let mut output = vec![0.0f32; 2_048];
            engine.process_block(&mut output);
            output
        };
        assert_eq!(render(), render(), "{instrument:?} rendered differently on two fresh engines");
    }
}

#[test]
fn reset_silences_immediately_and_matches_a_fresh_engine() {
    let mut silence_probe = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    silence_probe.note_on(69, 0.8);
    let mut sounding = vec![0.0f32; 1_024];
    silence_probe.process_block(&mut sounding);
    silence_probe.reset();
    let mut silent = vec![1.0f32; 1_024];
    silence_probe.process_block(&mut silent);
    assert!(silent.iter().all(|sample| *sample == 0.0), "reset left audio after a sounding block");

    let mut after_reset = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    let mut fresh = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    after_reset.note_on(69, 0.8);
    let mut warm = vec![0.0f32; 1_024];
    after_reset.process_block(&mut warm);
    after_reset.reset();
    after_reset.note_on(62, 0.7);
    fresh.note_on(62, 0.7);
    let mut rendered = vec![0.0f32; 2_048];
    let mut expected = vec![0.0f32; 2_048];
    after_reset.process_block(&mut rendered);
    fresh.process_block(&mut expected);
    assert_eq!(rendered, expected, "reset engine differs from a fresh engine");
}

#[test]
fn reset_preserves_controls_and_tremolo_matches_a_fresh_engine() {
    let configure = |engine: &mut FftStringsEngine| {
        engine.set_pitch_bend_semitones(-2.0);
        engine.set_vibrato_cents(50.0);
        engine.set_dynamics(0.7);
        engine.set_bow_position(0.4);
        engine.set_bow_noise(0.3);
        engine.set_release_rate(0.4);
        engine.set_stereo_width(0.6);
        engine.set_time_spread_ms(20.0);
        engine.set_harmonics(true);
        engine.set_mute(false);
        engine.set_polyphonic(true);
    };
    let mut after_reset = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    configure(&mut after_reset);
    after_reset.note_on(69, 0.8);
    let mut warm = vec![0.0f32; 2_048];
    after_reset.process_block(&mut warm);
    after_reset.reset();
    let mut fresh = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    configure(&mut fresh);
    after_reset.note_on(62, 0.7);
    fresh.note_on(62, 0.7);
    let mut rendered = vec![0.0f32; 2_048];
    let mut expected = vec![0.0f32; 2_048];
    after_reset.process_block(&mut rendered);
    fresh.process_block(&mut expected);
    assert_eq!(rendered, expected, "reset did not preserve global controls including pitch bend");

    let mut tremolo = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    tremolo.set_articulation(FftArticulation::Tremolo);
    tremolo.note_on(69, 0.8);
    let mut warm = vec![0.0f32; 2_048];
    tremolo.process_block(&mut warm);
    tremolo.reset();
    let mut fresh = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    fresh.set_articulation(FftArticulation::Tremolo);
    tremolo.note_on(62, 0.7);
    fresh.note_on(62, 0.7);
    let mut rendered = vec![0.0f32; 2_048];
    let mut expected = vec![0.0f32; 2_048];
    tremolo.process_block(&mut rendered);
    fresh.process_block(&mut expected);
    assert_eq!(rendered, expected, "Tremolo reset diverged from a fresh engine");
}

#[test]
fn always_on_polyphony_holds_four_notes_and_reuses_a_released_voice() {
    let render = |keys: &[u8]| {
        let mut engine = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
        for &key in keys {
            engine.note_on(key, 0.8);
        }
        let mut output = vec![0.0f32; 2_048];
        engine.process_block(&mut output);
        output
    };
    let keys = [55, 62, 69, 76];
    let four = render(&keys);
    assert!(four.iter().any(|sample| sample.abs() > 1e-5), "four-note chord was silent");
    assert_eq!(four, render(&[55, 62, 69, 76, 84]), "a fifth held note must not change four sounding voices");
    for omitted in 0..keys.len() {
        let subset: Vec<u8> = keys.iter().enumerate().filter(|(i, _)| *i != omitted).map(|(_, key)| *key).collect();
        assert_ne!(four, render(&subset), "omitted note {} must still contribute", keys[omitted]);
    }

    let render_after_release = |new_key: Option<u8>| {
        let mut engine = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
        for key in keys {
            engine.note_on(key, 0.8);
        }
        let mut before = vec![0.0f32; 512];
        engine.process_block(&mut before);
        engine.note_off(55);
        if let Some(key) = new_key {
            engine.note_on(key, 0.8);
        }
        let mut after = vec![0.0f32; 512];
        engine.process_block(&mut after);
        after
    };
    assert_ne!(
        render_after_release(None),
        render_after_release(Some(84)),
        "a released voice must be reusable for the new note"
    );
}

#[test]
fn bass_lowest_note_pitch_bend_is_not_clamped() {
    let mut engine = FftStringsEngine::new(FftInstrument::Bass, 48_000.0).expect("supported rate");
    engine.set_vibrato_cents(0.0);
    engine.set_bow_noise(0.0);
    engine.set_pitch_bend_semitones(-2.0);
    engine.note_on(24, 1.0);
    let mut output = vec![0.0f32; 48_000 * 2];
    engine.process_block(&mut output);
    let lag = autocorrelation_lag(&output, 1_500, 1_800);
    let expected = 48_000.0 / (32.703_197 * 2.0f64.powf(-2.0 / 12.0));
    assert!(
        (lag as f64 - expected).abs() < expected * 0.04,
        "Bass C1 bent down two semitones rendered at period {lag}, expected near {expected:.1}"
    );
}

#[test]
fn uniform_random_stays_below_one_for_rounding_edge_seed() {
    let mut random = Random::seeded(0xb5a9_ad65);
    for _ in 0..10_000 {
        let value = random.get_uniform();
        assert!((0.0..1.0).contains(&value), "get_uniform returned {value}");
    }
}
