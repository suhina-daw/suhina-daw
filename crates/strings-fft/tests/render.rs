// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use strings_fft::{FftArticulation, FftEngineError, FftInstrument, FftStringsEngine};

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
fn always_on_polyphony_holds_four_notes_and_ignores_a_fifth() {
    let render = |keys: &[u8]| {
        let mut engine = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
        for &key in keys {
            engine.note_on(key, 0.8);
        }
        let mut output = vec![0.0f32; 2_048];
        engine.process_block(&mut output);
        output
    };
    let four = render(&[55, 62, 69, 76]);
    assert!(four.iter().any(|sample| sample.abs() > 1e-5), "four-note chord was silent");
    let five = render(&[55, 62, 69, 76, 84]);
    assert_eq!(four, five, "a fifth held note must not replace or change the four sounding voices");

    let mut engine = FftStringsEngine::new(FftInstrument::Violin, 48_000.0).expect("supported rate");
    for key in [55, 62, 69, 76] {
        engine.note_on(key, 0.8);
    }
    let mut before = vec![0.0f32; 512];
    engine.process_block(&mut before);
    engine.note_off(55);
    engine.note_on(84, 0.8);
    let mut after = vec![0.0f32; 512];
    engine.process_block(&mut after);
    assert_ne!(before, after, "a released voice must be reusable for the next note");
}
