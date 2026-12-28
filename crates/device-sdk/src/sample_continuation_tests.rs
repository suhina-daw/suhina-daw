// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use suhina_device_api::{Device, NoteEvent, ProcessContext, SampleSource};
use suhina_dsp::continuation::{Continuation, NOISE_POINTS, Partial};
use suhina_dsp::grain_hold::{GrainHold, Measured};

use super::ContinuationControls;
use crate::sample_instrument::{INFO, Sampler};

const RATE: f64 = 48000.0;

/// One second of a 220 Hz tone (root key 57), and a continuation of it: one partial matching
/// the tone, taking over at 0.6 s.
fn setup(enabled: bool) -> Sampler {
    build(enabled, 0.0, 0.1, false, false)
}

/// [`setup`] with the recording's release starting at `release_start` seconds (0 for none) and
/// the Release control at `release` seconds.
fn setup_with(enabled: bool, release_start: f32, release: f64) -> Sampler {
    build(enabled, release_start, release, false, false)
}

/// [`setup`], with the tone's grains when `with_grains` and Hold style Recording when `recording`.
fn setup_grains(with_grains: bool, recording: bool) -> Sampler {
    build(true, 0.0, 0.1, with_grains, recording)
}

/// The tone's grains: its one harmonic over 0.1..0.6 s, at its phase at the join.
fn grains() -> GrainHold {
    let frames = 150;
    let samples = (0.5 * RATE) as usize;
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
        residual: vec![vec![0.0; samples]],
    })
    .unwrap()
}

fn build(enabled: bool, release_start: f32, release: f64, with_grains: bool, recording: bool) -> Sampler {
    let frames = RATE as usize;
    let tone: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let x = (0.3 * (std::f64::consts::TAU * 220.0 * n as f64 / RATE).sin()) as f32;
            [x, x]
        })
        .collect();
    let mut sampler = Sampler::with_rate(RATE).unwrap();
    sampler.load_sample(RATE as u32, 2, tone.into());
    for (id, value) in [("playback", 4.0), ("root", 57.0), ("loop_start", 0.2), ("loop_end", 0.6), ("release", release)]
    {
        sampler.set_param(INFO.param_index(id).unwrap(), value);
    }
    let continuation = Continuation {
        recording_rate: RATE as f32,
        f0: 220.0,
        vibrato_hz: 5.5,
        vibrato_cents: 10.0,
        vibrato_phase: 0.0,
        phase: 0.0,
        deviation_phase: 0.0,
        join: 0.6,
        release_start,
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
        partials: vec![Partial { carrier: [0.3, 0.0], mean_log: 0.3_f32.ln(), ..Partial::NONE }],
    };
    continuation.validate().unwrap();
    sampler.set_continuation(Some(Arc::new(continuation)), None, with_grains.then(|| Arc::new(grains())));
    sampler.set_continuation_controls(ContinuationControls { enabled, recording, ..ContinuationControls::default() });
    sampler.prepare(RATE).unwrap();
    sampler
}

fn render(sampler: &mut Sampler, seconds: f64, block: usize) -> Vec<f32> {
    let context = ProcessContext::default();
    let mut out = Vec::new();
    let total = (seconds * RATE) as usize * 2;
    let mut buffer = vec![0.0; block * 2];
    while out.len() < total {
        let length = (total - out.len()).min(block * 2);
        let part = &mut buffer[..length];
        part.fill(0.0);
        sampler.process(&context, part);
        out.extend_from_slice(part);
    }
    out
}

fn rms(values: &[f32]) -> f64 {
    (values.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / values.len().max(1) as f64).sqrt()
}

#[test]
fn a_held_note_continues_past_its_recording() {
    let mut sampler = setup(true);
    assert!(sampler.has_continuation());
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let out = render(&mut sampler, 3.0, 256);
    assert!(out.iter().all(|v| v.is_finite()));
    // Two seconds after the recording ended, the note still sounds near its level.
    let late = &out[(2.0 * RATE) as usize * 2..];
    let early = &out[(0.3 * RATE) as usize * 2..(0.5 * RATE) as usize * 2];
    let ratio = 20.0 * (rms(late) / rms(early)).log10();
    assert!(ratio.abs() < 4.0, "the continuation is {ratio} dB from the recording");
    // Released, it fades out.
    sampler.event(NoteEvent::Off { key: 57, velocity: 0.0 });
    let after = render(&mut sampler, 1.0, 256);
    assert!(rms(&after[(0.8 * RATE) as usize * 2..]) < 1e-3);
}

#[test]
fn a_continuing_note_renders_the_same_for_every_block_split() {
    let mut a = setup(true);
    a.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let first = render(&mut a, 2.0, 64);
    let mut b = setup(true);
    b.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let second = render(&mut b, 2.0, 500);
    assert_eq!(first, second);
}

#[test]
fn without_continue_the_note_holds_in_segments() {
    let mut sampler = setup(false);
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let out = render(&mut sampler, 2.0, 256);
    assert!(out.iter().all(|v| v.is_finite()));
    // Sustain's segments hold the note too: what continues is the recording's own sound.
    assert!(rms(&out[(1.5 * RATE) as usize * 2..]) > 0.05);
}

#[test]
fn after_the_release_splice_the_recording_plays_out_and_ends() {
    // A long Release, so the envelope would keep a note held in segments sounding: only the
    // recording reaching its end silences this one.
    let mut sampler = setup_with(true, 0.8, 10.0);
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let held = render(&mut sampler, 1.5, 256);
    assert!(rms(&held[(1.2 * RATE) as usize * 2..]) > 0.05, "the model holds the note");
    sampler.event(NoteEvent::Off { key: 57, velocity: 0.0 });
    let after = render(&mut sampler, 1.2, 256);
    assert!(after.iter().all(|v| v.is_finite()));
    // The splice comes within 0.25 s, and the release from 0.8 s to the recording's end lasts
    // 0.2 s: then the note has ended, never held in the loop region's segments.
    assert!(rms(&after[..(0.1 * RATE) as usize * 2]) > 0.05, "the release starts from the model's level");
    assert!(rms(&after[(0.8 * RATE) as usize * 2..]) < 1e-4, "the release played out to the recording's end");
}

#[test]
fn a_note_started_right_after_a_playback_change_gets_a_generator() {
    let mut sampler = setup(true);
    for key in 50..58 {
        sampler.event(NoteEvent::On { key, velocity: 1.0 });
    }
    render(&mut sampler, 0.1, 256);
    assert_eq!(sampler.claimed_generators(), 8, "every note continues");
    // Leaving Continue and coming back drops the voices; a note before the next block must
    // find their generators free.
    let playback = INFO.param_index("playback").unwrap();
    sampler.set_param(playback, 0.0);
    sampler.set_param(playback, 4.0);
    assert_eq!(sampler.claimed_generators(), 0);
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    assert_eq!(sampler.claimed_generators(), 1);
}

#[test]
fn reusing_a_finished_voice_does_not_take_another_notes_generator() {
    // Sustain and Continue share sampler playback 4. Voice 0 plays segments, so voice 1
    // gets generator 0. Both notes end before the join, without a release splice.
    let mut sampler = setup(false);
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    sampler.set_continuation_controls(ContinuationControls { enabled: true, ..ContinuationControls::default() });
    sampler.event(NoteEvent::On { key: 58, velocity: 1.0 });
    render(&mut sampler, 0.05, 256);
    assert_eq!(sampler.claimed_generators(), 1);
    sampler.event(NoteEvent::AllNotesOff);
    render(&mut sampler, 0.2, 256);
    assert_eq!(sampler.claimed_generators(), 0);

    // This time voice 0 claims generator 0. Restarting voice 1 must leave it alone.
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    sampler.event(NoteEvent::On { key: 60, velocity: 1.0 });
    assert_eq!(sampler.claimed_generators(), 2);
    render(&mut sampler, 1.2, 256);
    sampler.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut sampler, 0.3, 256);
    assert_eq!(sampler.claimed_generators(), 1);
    assert!(rms(&tail[tail.len() / 2..]) > 0.05, "the first note is still playing");
}

#[test]
fn hold_style_recording_plays_the_grains_past_the_recording() {
    let mut sampler = setup_grains(true, true);
    sampler.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let out = render(&mut sampler, 3.0, 256);
    assert!(out.iter().all(|v| v.is_finite()));
    let late = &out[(2.0 * RATE) as usize * 2..];
    let early = &out[(0.3 * RATE) as usize * 2..(0.5 * RATE) as usize * 2];
    let ratio = 20.0 * (rms(late) / rms(early)).log10();
    assert!(ratio.abs() < 3.0, "the grains are {ratio} dB from the recording");
    // The join is seamless: no sample steps more than the tone itself does.
    let join = (0.6 * RATE) as usize;
    let steepest = out[(join - 2000) * 2..(join + 2000) * 2]
        .chunks(2)
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0_f32, f32::max);
    let tone_step = 0.3 * std::f32::consts::TAU * 220.0 / RATE as f32;
    assert!(steepest < 1.2 * tone_step, "{steepest} against {tone_step}");
    sampler.event(NoteEvent::Off { key: 57, velocity: 0.0 });
    let after = render(&mut sampler, 1.0, 256);
    assert!(rms(&after[(0.8 * RATE) as usize * 2..]) < 1e-3);
}

#[test]
fn grains_render_the_same_for_every_block_split() {
    let mut a = setup_grains(true, true);
    a.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let first = render(&mut a, 2.0, 64);
    let mut b = setup_grains(true, true);
    b.event(NoteEvent::On { key: 57, velocity: 1.0 });
    assert_eq!(first, render(&mut b, 2.0, 500));
}

#[test]
fn hold_style_recording_without_grains_plays_the_model() {
    let mut model = setup_grains(false, false);
    model.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let mut fallback = setup_grains(false, true);
    fallback.event(NoteEvent::On { key: 57, velocity: 1.0 });
    assert_eq!(render(&mut model, 2.0, 256), render(&mut fallback, 2.0, 256));
    // With grains, Recording plays something else than the model.
    let mut grains = setup_grains(true, true);
    grains.event(NoteEvent::On { key: 57, velocity: 1.0 });
    let mut model = setup_grains(true, false);
    model.event(NoteEvent::On { key: 57, velocity: 1.0 });
    assert_ne!(render(&mut grains, 2.0, 256), render(&mut model, 2.0, 256));
}
