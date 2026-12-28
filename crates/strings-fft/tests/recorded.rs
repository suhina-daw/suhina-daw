// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use strings_fft::{FftArticulation, FftInstrument, FftStringsEngine};

const RANGES: [(FftInstrument, u8, u8); 4] = [
    (FftInstrument::Violin, 55, 96),
    (FftInstrument::Viola, 48, 88),
    (FftInstrument::Cello, 36, 79),
    (FftInstrument::Bass, 24, 67),
];

fn render(engine: &mut FftStringsEngine, frames: usize) -> Vec<f32> {
    let mut buffer = vec![0.0; frames * 2];
    engine.process_block(&mut buffer);
    buffer
}

fn peak(audio: &[f32]) -> f32 {
    audio.iter().map(|x| x.abs()).fold(0.0, f32::max)
}

#[test]
fn both_recorded_layers_cover_the_full_range_and_stop_at_its_edges() {
    for (instrument, low, high) in RANGES {
        let mut engine = FftStringsEngine::new_at_default_rate(instrument);
        engine.set_articulation(FftArticulation::Recorded);
        for key in low - 1..=high + 1 {
            let mut play = |velocity| {
                engine.reset();
                engine.note_on(key, velocity);
                render(&mut engine, 14_400)
            };
            let quiet = play(0.3);
            let strong = play(0.9);
            if !(low..=high).contains(&key) {
                assert_eq!(peak(&quiet).max(peak(&strong)), 0.0);
                continue;
            }
            for audio in [&quiet, &strong] {
                assert!(audio.iter().all(|x| x.is_finite()));
                assert!((0.001..1.0).contains(&peak(audio)), "{instrument:?} key {key}");
            }
            assert!(quiet.iter().zip(&strong).any(|(x, y)| (3.0 * x - y).abs() > 0.01));
        }
    }
}

#[test]
fn loops_bend_release_and_reset_at_different_host_rates() {
    for (instrument, low, _) in RANGES {
        for rate in [44_100, 48_000, 96_000] {
            let mut engine = FftStringsEngine::new(instrument, rate as f64).unwrap();
            engine.set_articulation(FftArticulation::Recorded);
            engine.note_on(low, 0.8);
            let onset = render(&mut engine, 16_000);
            engine.set_pitch_bend_semitones(2.0);
            let held = render(&mut engine, rate * 5);
            assert!(held.iter().all(|x| x.is_finite() && x.abs() < 1.1));
            for chunk in held.chunks_exact(rate / 4) {
                assert!(peak(chunk) > 0.001, "gap in {instrument:?} at {rate}");
            }
            engine.note_off(low);
            let released = render(&mut engine, rate / 2);
            assert!(peak(&released) > 0.001);
            assert_eq!(peak(&released[rate * 3 / 4..]), 0.0);
            engine.set_pitch_bend_semitones(0.0);
            engine.note_on(low, 0.8);
            render(&mut engine, rate);
            engine.choke();
            assert_eq!(peak(&render(&mut engine, 512)), 0.0);
            // Rendering silence also advances the fractional resampler clock.
            engine.reset();
            engine.note_on(low, 0.8);
            assert!(onset == render(&mut engine, 16_000));
        }
    }
}

#[test]
fn recorded_and_synthesized_notes_share_the_same_four_held_slots() {
    let mut engine = FftStringsEngine::new_at_default_rate(FftInstrument::Violin);
    let mut chord = |fifth: bool, release: bool| {
        engine.reset();
        engine.set_articulation(FftArticulation::Arco);
        engine.note_on(60, 0.7);
        engine.note_on(64, 0.7);
        engine.set_articulation(FftArticulation::Recorded);
        engine.note_on(67, 0.7);
        engine.note_on(72, 0.7);
        render(&mut engine, 9_600);
        if release {
            engine.note_off(64);
        }
        if fifth {
            engine.note_on(76, 0.7);
        }
        render(&mut engine, 12_000)
    };
    assert!(chord(false, false) == chord(true, false));
    assert!(chord(false, true) != chord(true, true));
    engine.all_notes_off();
    render(&mut engine, 96_000);
    assert!(peak(&render(&mut engine, 1024)) < 0.0001);
}

#[test]
fn an_untransposed_strong_a4_matches_the_recording_at_coincident_sample_times() {
    let source = include_bytes!("../recordings/LLVln_ArcoVib_A4_f.wav");
    let mut engine = FftStringsEngine::new_at_default_rate(FftInstrument::Violin);
    engine.set_articulation(FftArticulation::Recorded);
    engine.note_on(69, 0.8);
    let output = render(&mut engine, 48_000);
    // Every third 48 kHz frame lands on every second 32 kHz source sample.
    for i in 0..16_000 {
        let start = 44 + i * 4;
        let pcm = i16::from_le_bytes([source[start], source[start + 1]]);
        let expected = 0.8 * f32::from(pcm) / 32768.0;
        assert!((output[i * 6] - expected).abs() < 1e-6, "sample {i}");
    }
}

#[test]
fn short_bows_alternate_per_region_ring_out_once_and_reset() {
    for (instrument, low, high) in RANGES {
        let mut engine = FftStringsEngine::new_at_default_rate(instrument);
        engine.set_articulation(FftArticulation::ShortBow);
        for key in low..=high {
            engine.reset();
            let strike = |engine: &mut FftStringsEngine| {
                engine.note_on(key, 0.75);
                let sound = render(engine, 48_000);
                engine.note_off(key);
                assert!(sound.iter().all(|x| x.is_finite()));
                assert!(peak(&sound[..19_200]) > 0.001, "missing {instrument:?} key {key}");
                assert_eq!(peak(&sound[86_400..]), 0.0, "short take looped");
                sound
            };
            let first = strike(&mut engine);
            assert!(first != strike(&mut engine));
            assert!(first == strike(&mut engine));
            engine.reset();
            assert!(first == strike(&mut engine));
        }
    }
}
