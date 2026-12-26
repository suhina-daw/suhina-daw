// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const BLOCK: f32 = 64.0 / 48_000.0;

fn run(env: &mut TimeEnvelope, s: &TimeEnvelopeSettings, seconds: f32, down: bool) -> Vec<f32> {
    let blocks = (seconds / BLOCK) as usize;
    (0..blocks).map(|_| env.next(s, BLOCK, 1.0, down, &EnvelopeClock::default())).collect()
}

fn settings() -> TimeEnvelopeSettings {
    TimeEnvelopeSettings {
        attack: 0.01,
        decay: 0.1,
        release: 0.1,
        initial: 0.0,
        peak: 1.0,
        sustain: 0.5,
        end: 0.25,
        ..TimeEnvelopeSettings::default()
    }
}

#[test]
fn it_goes_through_its_stages_and_ends_at_the_end_level() {
    let s = settings();
    let mut env = TimeEnvelope::default();
    env.start(&s, 0.5, 60.0, false, &EnvelopeClock::default());
    let up = run(&mut env, &s, 0.5, true);
    assert!(up.iter().any(|v| (*v - 1.0).abs() < 0.2));
    assert_eq!(up.last().copied(), Some(0.5));
    let released = run(&mut env, &s, 0.2, false);
    assert_eq!(released.last().copied(), Some(0.25));
    assert!(env.is_done());
}

#[test]
fn release_starts_from_where_it_is() {
    let s = settings();
    let mut env = TimeEnvelope::default();
    env.start(&s, 0.5, 60.0, false, &EnvelopeClock::default());
    let before = run(&mut env, &s, 0.03, true).last().copied().unwrap_or(0.0);
    let after = env.next(&s, BLOCK, 1.0, false, &EnvelopeClock::default());
    assert!((before - after).abs() < 0.1, "{before} {after}");
}

#[test]
fn loop_starts_over_after_its_time_and_trigger_ignores_the_key() {
    let mut s = settings();
    s.mode = LoopMode::Loop;
    s.loop_time = 0.05;
    let mut env = TimeEnvelope::default();
    env.start(&s, 0.5, 60.0, false, &EnvelopeClock::default());
    let out = run(&mut env, &s, 0.6, true);
    assert!(out[200..].iter().any(|v| *v > 0.9));

    s.mode = LoopMode::Trigger;
    env.start(&s, 0.5, 60.0, false, &EnvelopeClock::default());
    let early = run(&mut env, &s, 0.05, false);
    assert!(early.iter().any(|v| *v > 0.5));
    run(&mut env, &s, 0.3, false);
    assert!(env.is_done());
}

#[test]
fn beat_repeats_by_the_tempo_and_time_does_not_move_it() {
    let mut s = settings();
    s.mode = LoopMode::Beat;
    s.repeat_beats = 1.0;
    let count = |scale: f32| {
        let mut env = TimeEnvelope::default();
        env.start(&s, 0.5, 60.0, false, &EnvelopeClock::default());
        let mut last = 0.0;
        let mut rises = 0;
        for _ in 0..(2.0 / BLOCK) as usize {
            let v = env.next(&s, BLOCK, scale, true, &EnvelopeClock::default());
            if v > 0.9 && last <= 0.9 {
                rises += 1;
            }
            last = v;
        }
        rises
    };
    assert_eq!(count(1.0), count(0.5));
    assert!((3..=5).contains(&count(1.0)));
}

#[test]
fn sync_first_repeats_at_the_nearest_sixteenth_and_then_by_the_repeat() {
    let mut s = settings();
    s.mode = LoopMode::Sync;
    s.repeat_beats = 1.0;
    let at = |beat: f64| EnvelopeClock { tempo: 120.0, beat, playing: true };
    let mut env = TimeEnvelope::default();
    env.start(&s, 0.5, 60.0, false, &at(0.1));
    assert_eq!(env.next_beat, 1.0);
    for beat in [0.2, 0.5, 0.9] {
        env.next(&s, BLOCK, 1.0, true, &at(beat));
    }
    assert_eq!(env.next_beat, 1.0);
    env.next(&s, BLOCK, 1.0, true, &at(1.01));
    assert_eq!(env.next_beat, 2.0);
}

#[test]
fn an_operator_envelope_runs_in_decibels_and_falls_to_silence() {
    let s = TimeEnvelopeSettings { initial: -70.0, peak: 0.0, sustain: -6.0, release: 0.05, end: -70.0, ..settings() };
    let mut env = TimeEnvelope::default();
    env.start(&s, 0.5, 60.0, true, &EnvelopeClock::default());
    assert_eq!(run(&mut env, &s, 0.5, true).last().copied(), Some(-6.0));
    assert!(run(&mut env, &s, 0.1, false).last().copied().unwrap_or(0.0) <= SILENCE_DB);
    assert!(env.is_done());
}

#[test]
fn slopes_bend_a_stage() {
    assert!(bend(0.5, 1.0) > 0.5);
    assert!(bend(0.5, -1.0) < 0.5);
    assert_eq!(bend(0.5, 0.0), 0.5);
}

#[test]
fn tiny_steps_past_four_seconds_do_not_stall() {
    // Slow envelope, 384 kHz blocks: about 1.3e-7 seconds of stage per frame, below the
    // half-ULP of an f32 at 4 seconds.
    let block = 64.0 / 384_000.0;
    let slow = TimeEnvelopeSettings { attack: 10.0, time_by_velocity: -1.0, time_by_key: 1.0, ..settings() };
    let clock = EnvelopeClock::default();
    let mut env = TimeEnvelope::default();
    env.start(&slow, 1.0, 0.0, false, &clock);
    env.position = 4.0;
    for _ in 0..10_000 {
        env.next(&slow, block, 0.1, true, &clock);
    }
    assert!(env.position > 4.001, "{}", env.position);

    let mut looped = TimeEnvelopeSettings { mode: LoopMode::Loop, loop_time: 10.0, ..slow };
    looped.time_by_velocity = 0.0;
    looped.time_by_key = 0.0;
    let mut env = TimeEnvelope::default();
    env.start(&looped, 1.0, 0.0, false, &clock);
    env.stage = Stage::Sustain;
    env.timer = 4.0;
    env.next(&looped, 1e-7, 0.1, true, &clock);
    assert!(env.timer > 4.0, "loop timer stuck at {}", env.timer);

    let mut beat = TimeEnvelopeSettings { mode: LoopMode::Beat, repeat_beats: 1024.0, ..looped };
    beat.mode = LoopMode::Beat;
    let mut env = TimeEnvelope::default();
    env.start(&beat, 1.0, 0.0, false, &clock);
    env.stage = Stage::Sustain;
    env.timer = 4.0;
    env.next(&beat, 1e-7, 1.0, true, &EnvelopeClock { tempo: 1000.0, ..clock });
    assert!(env.timer > 4.0, "beat timer stuck at {}", env.timer);
}
