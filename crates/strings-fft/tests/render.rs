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
    engine.set_vibrato(0.5);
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
