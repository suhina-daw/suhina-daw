// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The held-note continuation's controls, set on the device as a project's are.

use suhina_dsp::continuation::{NOISE_POINTS, Partial};
use suhina_dsp::grain_hold::Measured;

use super::*;

const RATE: f64 = 48_000.0;

/// A 220 Hz tone's continuation from 0.6 s, `gain` times as loud as the tone.
fn continuation(gain: f32) -> Vec<u8> {
    let level = 0.3 * gain;
    let continuation = Continuation {
        recording_rate: RATE as f32,
        f0: 220.0,
        vibrato_hz: 5.5,
        vibrato_cents: 0.0,
        vibrato_phase: 0.0,
        phase: 0.0,
        deviation_phase: 0.0,
        join: 0.6,
        release_start: 0.0,
        jitter_ar: [0.0; 4],
        jitter_innovation: 0.0,
        jitter_cents: 0.0,
        jitter_gain: 0.0,
        level_db: 0.0,
        coef_target: [0.0; 3],
        coef_model: [0.0; 3],
        noise_db: [0.0; NOISE_POINTS],
        noise_rms: 0.0,
        side_noise_db: [0.0; NOISE_POINTS],
        side_noise_rms: 0.0,
        stereo: false,
        partials: vec![Partial { carrier: [level, 0.0], mean_log: level.ln(), ..Partial::NONE }],
    };
    continuation.validate().unwrap();
    continuation.encode()
}

/// The same tone's grains over 0.1..0.6 s, at the tone's own level.
fn grains() -> Vec<u8> {
    let frames = 150;
    GrainHold::quantize(&Measured {
        recording_rate: RATE,
        f0: 220.0,
        frame_rate: 300.0,
        material_start: 0.1,
        join: 0.6,
        join_phase: 0.0,
        cents: vec![0.0; frames],
        feature: vec![0.0; frames],
        eligible: vec![true; frames],
        start_phase: vec![-std::f64::consts::FRAC_PI_2],
        levels_db: vec![vec![vec![20.0 * 0.3_f64.log10(); frames]]],
        phases: Vec::new(),
        residual: vec![vec![0.0; (0.5 * RATE) as usize]],
    })
    .unwrap()
    .encode()
}

/// The level of a held note two seconds in, long past its one-second recording. The parameters
/// are set as the engine sets a project's: after the states, every one, in index order. `live`
/// sets Hold style once more after that, as turning the control does.
fn held_level(hold_style: f64, live: Option<f64>) -> f64 {
    let mut instrument = Instrument::with_rate(RATE).unwrap();
    // The model is a tenth of the tone's level, so the two hold styles are told apart.
    instrument.load_continuation_state(&continuation(0.1), None, Some(&grains())).unwrap();
    let tone: Vec<f32> =
        (0..RATE as usize).map(|n| (0.3 * (std::f64::consts::TAU * 220.0 * n as f64 / RATE).sin()) as f32).collect();
    instrument.samples().unwrap().load_sample(RATE as u32, 1, tone.into());
    let mut values: Vec<f64> = PARAMS.iter().map(|p| p.default).collect();
    for (id, value) in [
        ("source", 1.0),
        ("playback", 4.0),
        ("root", 57.0),
        ("loop_start", 0.2),
        ("loop_end", 0.6),
        ("hold_style", hold_style),
    ] {
        values[INFO.param_index(id).unwrap()] = value;
    }
    for (index, value) in values.into_iter().enumerate() {
        instrument.set_param(index, value);
    }
    instrument.reset();
    if let Some(value) = live {
        instrument.set_param(param::HOLD_STYLE, value);
    }
    instrument.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let mut block = vec![0.0f32; 2 * 480];
    let mut energy = 0.0;
    for n in 0..200 {
        instrument.process(&ProcessContext::default(), &mut block);
        if n >= 150 {
            energy += block.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
        }
    }
    (energy / (50.0 * 960.0)).sqrt()
}

#[test]
fn hold_style_is_heard_when_a_project_opens_and_when_it_is_turned() {
    let model = held_level(0.0, None);
    let recording = held_level(1.0, None);
    assert!(model > 1e-4, "the model holds the note: {model}");
    assert!(recording > 5.0 * model, "Recording plays the grains, not the model: {recording} against {model}");
    assert_eq!(held_level(0.0, Some(1.0)), recording, "turned to Recording");
    assert_eq!(held_level(1.0, Some(0.0)), model, "turned back to Model");
}
