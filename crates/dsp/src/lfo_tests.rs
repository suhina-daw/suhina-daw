// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn signed_sine_oscillates_across_the_full_range_before_depth_and_offset() {
    let settings = LfoSettings {
        wave: LfoWave::Sine,
        depth: 1.0,
        offset: 0.0,
        smooth: 0.0,
        jitter: 0.0,
        ..LfoSettings::default()
    };
    let signed: Vec<f64> = (0..=64).map(|i| settings.wave_at(i as f64 / 64.0)).collect();
    let high = signed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let low = signed.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(high > 0.999, "sine reaches the positive lobe: {high}");
    assert!(low < -0.999, "sine reaches the negative lobe: {low}");
    // Depth and offset reshape the normalized 0..1 output after the signed wave.
    let shaped = LfoSettings { depth: 0.5, offset: 0.25, ..settings };
    assert!((shaped.output_at(0.25, 1.0) - 0.875).abs() < 1e-9);
    assert!((shaped.output_at(0.75, 1.0) - 0.375).abs() < 1e-9);
    let quiet = LfoSettings { depth: 0.0, offset: 0.0, ..settings };
    assert!((quiet.output_at(0.25, 1.0) - 0.5).abs() < 1e-9);
    // Smoothing and jitter enabled still produce finite, bounded samples.
    let shaped = LfoSettings { depth: 1.0, offset: 0.0, smooth: 1.0, jitter: 1.0, ..settings };
    for i in 0..64 {
        let v = shaped.wave_at(i as f64 / 64.0);
        assert!(v.is_finite() && (-1.0..=1.0).contains(&v));
    }
}

#[test]
fn shapes_have_their_values() {
    let at = |shape, c| wave(shape, c);
    assert!(at(Shape::Sine, 0.25) > 0.999_999);
    assert!(at(Shape::Sine, 0.0).abs() < 1e-12);
    assert_eq!(at(Shape::Triangle, 0.25), 1.0);
    assert_eq!(at(Shape::Triangle, 0.75), -1.0);
    assert_eq!(at(Shape::Triangle, 0.125), 0.5);
    assert_eq!(at(Shape::SawUp, 0.0), -1.0);
    assert_eq!(at(Shape::SawDown, 0.5), 0.0);
    assert_eq!(at(Shape::Square, 0.49), 1.0);
    assert_eq!(at(Shape::Square, 0.51), -1.0);
    // Whole cycles and negative positions wrap.
    assert_eq!(at(Shape::Triangle, 3.25), 1.0);
    assert_eq!(at(Shape::Triangle, -0.75), 1.0);
}

#[test]
fn every_shape_stays_in_range() {
    for shape in Shape::ALL {
        for n in -2_000..2_000 {
            let v = wave(shape, n as f64 * 0.0137);
            assert!((-1.0..=1.0).contains(&v), "{shape:?} {n}: {v}");
        }
        assert_eq!(wave(shape, f64::NAN), 0.0);
        assert_eq!(wave(shape, f64::INFINITY), 0.0);
    }
}

#[test]
fn wander_glides_through_the_random_values() {
    assert_eq!(wander(4.0), wave(Shape::Random, 3.0));
    assert!((wander(5.0 - 1e-9) - wave(Shape::Random, 4.0)).abs() < 1e-6);
    let mut last = wander(0.0);
    for n in 1..10_000 {
        let v = wander(n as f64 * 0.001);
        assert!((-1.0..=1.0).contains(&v));
        assert!((v - last).abs() < 0.01, "{n}: a jump from {last} to {v}");
        last = v;
    }
    assert_eq!(wander(f64::NAN), 0.0);
}

#[test]
fn modulation_waves_cover_the_nine_shapes_and_seeded_random() {
    assert_eq!(ModShape::from_index(8), Some(ModShape::ExponentialEnvelope));
    assert_eq!(ModShape::from_index(9), None);
    assert!(ModShape::LinearEnvelope.is_one_shot() && !ModShape::Sine.is_one_shot());
    assert!((mod_wave(ModShape::LinearEnvelope, 0.0, 0) - 1.0).abs() < 1e-12);
    assert_eq!(mod_wave(ModShape::LinearEnvelope, 1.0, 0), 0.0);
    assert!(mod_wave(ModShape::ExponentialEnvelope, 0.5, 0) > 0.0);
    assert_eq!(mod_wave(ModShape::ExponentialEnvelope, 1.5, 0), 0.0);
    let a = mod_wave(ModShape::SampleHold, 3.2, 1);
    let b = mod_wave(ModShape::SampleHold, 3.8, 1);
    let c = mod_wave(ModShape::SampleHold, 3.2, 2);
    assert_eq!(a, b);
    assert_ne!(a, c);
    let w = mod_wave(ModShape::Wander, 2.5, 7);
    assert!((-1.0..=1.0).contains(&w));
    let base = wave(Shape::Sine, 0.25);
    assert!((mod_wave(ModShape::Sine, 0.25, 0) - base).abs() < 1e-12);
    assert_eq!(mod_wave(ModShape::Sine, f64::NAN, 0), 0.0);
}

#[test]
fn random_holds_per_cycle_and_repeats() {
    assert_eq!(wave(Shape::Random, 5.1), wave(Shape::Random, 5.9));
    assert_ne!(wave(Shape::Random, 5.5), wave(Shape::Random, 6.5));
    let values: Vec<f64> = (0..1_000).map(|c| wave(Shape::Random, f64::from(c))).collect();
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    assert!(mean.abs() < 0.1, "{mean}");
    assert!(values.iter().any(|&v| v > 0.9) && values.iter().any(|&v| v < -0.9));
}

#[test]
fn device_waves_cover_seven_shapes_in_order() {
    assert_eq!(LfoWave::ALL.len(), 7);
    assert_eq!(LfoWave::from_index(0), LfoWave::Sine);
    assert_eq!(LfoWave::from_index(6), LfoWave::SmoothRandom);
    assert_eq!(LfoWave::from_index(99), LfoWave::SmoothRandom);
    assert_eq!(LfoWave::ALL[2], LfoWave::Square);
    assert_eq!(LfoWave::ALL[3], LfoWave::SawUp);
    assert_eq!(LfoWave::ALL[4], LfoWave::SawDown);
    assert!((LfoWave::Sine.value(0.25) - 1.0).abs() < 1e-12);
    assert!((LfoWave::Square.value(0.1) - 1.0).abs() < 1e-12);
    assert!((LfoWave::SawUp.value(0.25) + 0.5).abs() < 1e-12);
    assert!((LfoWave::SawDown.value(0.25) - 0.5).abs() < 1e-12);
    assert_eq!(LfoWave::SampleHold.value(3.2), LfoWave::SampleHold.value(3.8));
    assert_eq!(LFO_TIME_NAMES.len(), LFO_TIME_BEATS.len());
    assert_eq!(lfo_time_beats(DEFAULT_LFO_TIME as f64), 1.0);
    assert_eq!(lfo_time_beats(f64::NAN), 1.0);
    assert_eq!(lfo_time_beats(0.0), 16.0);
}

#[test]
fn lfo_synced_follows_the_beat_and_holds_when_stopped() {
    let settings = LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    // Beat 0.25 is the top of the sine, output 1.
    let top = lfo.sample(120.0, 0.25, true, 0, 48_000.0);
    assert!((top.value - 1.0).abs() < 1e-9, "{top:?}");
    assert!((top.phase - 0.25).abs() < 1e-9);
    lfo.advance(120.0, 0.25, true, 100, 48_000.0);
    assert!(lfo.value() > 0.99);
    // Stopped holds the last value, even at another beat.
    let held = lfo.sample(120.0, 99.0, false, 0, 48_000.0);
    assert_eq!(held.value, lfo.value());
    lfo.advance(120.0, 99.0, false, 100, 48_000.0);
    assert!(lfo.value() > 0.99);
}

#[test]
fn lfo_free_rate_advances_only_while_playing() {
    let settings = LfoSettings { rate_hz: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    // One second at 48 kHz is a whole cycle: before and after match.
    let before = lfo.sample(120.0, 0.0, true, 0, 48_000.0);
    lfo.advance(120.0, 0.0, true, 48_000, 48_000.0);
    let after = lfo.sample(120.0, 0.0, true, 0, 48_000.0);
    assert!((after.phase - before.phase).abs() < 0.01, "{before:?} {after:?}");
    let kept = lfo.phase();
    // A stopped block advances nothing.
    lfo.advance(120.0, 0.0, false, 48_000, 48_000.0);
    assert_eq!(lfo.phase(), kept);
}

#[test]
fn lfo_depth_offset_phase_delay_and_attack_shape_the_output() {
    let base = LfoSettings {
        wave: LfoWave::Sine,
        synced: true,
        rate_hz: 1.0,
        cycle_beats: 1.0,
        depth: 0.5,
        offset: 0.0,
        phase: 0.25,
        delay: 0.0,
        attack: 0.0,
        ..LfoSettings::default()
    };
    let lfo = Lfo::new(base);
    let at_top = lfo.sample(120.0, 0.0, true, 0, 48_000.0);
    assert!((at_top.value - 0.75).abs() < 1e-9, "{at_top:?}");
    let offset = Lfo::new(LfoSettings { offset: 0.5, ..base });
    let shifted = offset.sample(120.0, 0.0, true, 0, 48_000.0);
    assert!((shifted.value - 1.0).abs() < 1e-9);
    let delayed = Lfo::new(LfoSettings { delay: 1.0, attack: 1.0, depth: 1.0, ..base });
    let before = delayed.sample(120.0, 0.0, true, 0, 48_000.0);
    assert!(before.gate.abs() < 1e-9, "{before:?}");
    let mut running = delayed.clone();
    running.advance(120.0, 0.0, true, 24_000, 48_000.0); // 0.5 s: still in the delay
    assert_eq!(running.gate(), 0.0);
    let mut mid = delayed.clone();
    mid.advance(120.0, 0.0, true, 72_000, 48_000.0); // 1.5 s: half-way through the attack
    assert!((mid.gate() - 0.5).abs() < 1e-3, "{}", mid.gate());
}

#[test]
fn lfo_settings_and_samples_are_safe_for_bad_numbers() {
    let bad = LfoSettings {
        wave: LfoWave::SmoothRandom,
        synced: false,
        rate_hz: f64::NAN,
        cycle_beats: f64::INFINITY,
        depth: f64::INFINITY,
        offset: f64::NAN,
        phase: f64::NAN,
        delay: -5.0,
        attack: f64::NAN,
        smooth: f64::NAN,
        jitter: f64::INFINITY,
        hold: false,
    }
    .sanitized();
    assert_eq!(bad.rate_hz, 1.0);
    assert_eq!(bad.cycle_beats, 1.0);
    assert_eq!(bad.depth, 1.0);
    assert_eq!(bad.offset, 0.0);
    assert_eq!(bad.delay, 0.0);
    let mut lfo = Lfo::new(bad);
    lfo.advance(120.0, f64::NAN, true, 128, 0.0);
    assert!(lfo.value().is_finite() && (0.0..=1.0).contains(&lfo.value()));
    let s = lfo.sample(f64::NAN, f64::INFINITY, true, 5, -1.0);
    assert!(s.value.is_finite() && s.phase.is_finite() && s.gate.is_finite());
}

#[test]
fn hold_freezes_output_and_retrigger_jumps_to_phase() {
    let settings =
        LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, phase: 0.25, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(0.5, true);
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    let held = lfo.value();
    let next_beat = 0.5 + 480.0 * 120.0 / 60.0 / 48_000.0;
    lfo.set_settings(LfoSettings { hold: true, ..settings });
    lfo.begin_block(next_beat, true);
    let before = lfo.sample(120.0, next_beat, true, 0, 48_000.0);
    assert_eq!(before.value, held);
    lfo.advance(120.0, next_beat, true, 480, 48_000.0);
    assert_eq!(lfo.value(), held);
    let later = lfo.sample(120.0, 2.5, true, 0, 48_000.0);
    assert_eq!(later.value, held, "hold keeps the output frozen at another beat");
    lfo.set_settings(LfoSettings { hold: false, ..settings });
    lfo.begin_block(3.0, true);
    let resumed = lfo.sample(120.0, 3.0, true, 0, 48_000.0);
    assert!(
        (resumed.value - held).abs() < 1e-3,
        "resuming hold continues from the frozen phase: {resumed:?} vs {held}"
    );
    lfo.retrigger(4.0);
    let jumped = lfo.sample(120.0, 4.0, true, 0, 48_000.0);
    assert!((jumped.phase - 0.25).abs() < 1e-9, "retrigger jumps to the phase setting: {jumped:?}");
    assert!((jumped.value - 1.0).abs() < 1e-9);
}

/// A Phase change or Retrigger while synced Hold is active survives the release instead of
/// being canceled by the old frozen cycle position.
#[test]
fn synced_hold_release_keeps_phase_changes_and_retrigger() {
    let base = LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(base);
    lfo.begin_block(0.25, true);
    lfo.advance(120.0, 0.25, true, 480, 48_000.0);
    let frozen = lfo.cycles();
    lfo.set_settings(LfoSettings { hold: true, ..base });
    lfo.begin_block(0.5, true);
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    lfo.set_settings(LfoSettings { hold: true, phase: 0.75, ..base });
    assert!((lfo.cycles() - (frozen + 0.75)).abs() < 1e-9, "phase shift moves the frozen cycle");
    lfo.set_settings(LfoSettings { phase: 0.75, ..base });
    lfo.begin_block(0.75, true);
    let resumed = lfo.sample(120.0, 0.75, true, 0, 48_000.0);
    assert!((resumed.cycles - (frozen + 0.75)).abs() < 1e-9, "release keeps the phase edit: {resumed:?}");

    // A retrigger while Hold is still active jumps to the Phase setting and survives release.
    lfo.set_settings(LfoSettings { hold: true, phase: 0.75, ..base });
    lfo.begin_block(1.0, true);
    lfo.advance(120.0, 1.0, true, 480, 48_000.0);
    lfo.retrigger(1.0);
    lfo.begin_block(1.0, true);
    lfo.advance(120.0, 1.0, true, 480, 48_000.0);
    lfo.set_settings(LfoSettings { phase: 0.75, ..base });
    lfo.begin_block(2.0, true);
    let jumped = lfo.sample(120.0, 2.0, true, 0, 48_000.0);
    assert!((jumped.cycles - 0.75).abs() < 1e-9, "retrigger during Hold survives release: {jumped:?}");
    assert!((jumped.phase - 0.75).abs() < 1e-9, "{jumped:?}");
}

/// A synced Hold retriggered while stopped keeps its frozen cycle when playback resumes under
/// Hold and Hold is released later while playing.
#[test]
fn synced_hold_retrigger_while_stopped_keeps_the_frozen_cycle_on_release() {
    let base = LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(LfoSettings { hold: true, ..base });
    let frozen = lfo.cycles();
    lfo.advance(120.0, 0.0, true, 480, 48_000.0);
    lfo.advance(120.0, 0.0, false, 480, 48_000.0);
    lfo.retrigger(0.5);
    lfo.advance(120.0, 0.5, false, 480, 48_000.0);
    // Playback starts while Hold is still on, then Hold is released at a different beat.
    lfo.begin_block(3.0, true);
    lfo.advance(120.0, 3.0, true, 480, 48_000.0);
    lfo.set_settings(base);
    lfo.begin_block(3.0 + 480.0 * 120.0 / 60.0 / 48_000.0, true);
    let resumed = lfo.sample(120.0, 3.0 + 480.0 * 120.0 / 60.0 / 48_000.0, true, 0, 48_000.0);
    assert!((resumed.cycles - frozen).abs() < 1e-9, "retriggered stopped Hold keeps cycle {frozen}: {resumed:?}");
    assert!((resumed.phase - frozen.rem_euclid(1.0)).abs() < 1e-9, "{resumed:?}");
}

/// A synced retrigger or hold-release offset does not outlive a stop: starting playback again
/// with Hold off follows the song's beat like a new LFO.
#[test]
fn a_synced_offset_clears_when_playback_starts_again_from_a_stop() {
    let settings = LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(0.25, true);
    lfo.advance(120.0, 0.25, true, 6_000, 48_000.0);
    // Retrigger off the beat while playing: half a beat later the cycle reads 0.5.
    lfo.retrigger(1.5);
    lfo.advance(120.0, 1.5, true, 12_000, 48_000.0);
    assert!((lfo.phase() - 0.5).abs() < 0.001, "the retrigger offset moves the cycle: {}", lfo.phase());
    lfo.advance(120.0, 1.5, false, 12_000, 48_000.0);
    lfo.begin_block(0.0, true);
    lfo.advance(120.0, 0.0, true, 12_000, 48_000.0);
    let mut fresh = Lfo::new(settings);
    fresh.begin_block(0.0, true);
    fresh.advance(120.0, 0.0, true, 12_000, 48_000.0);
    assert!((lfo.phase() - 0.5).abs() < 0.001, "start at beat 0 is back on the song's beat: {}", lfo.phase());
    assert_eq!(lfo, fresh);
}

#[test]
fn smooth_and_jitter_shape_the_wave_without_changing_depth_rules() {
    let base = LfoSettings { wave: LfoWave::Square, synced: false, rate_hz: 1.0, ..LfoSettings::default() };
    let raw = Lfo::new(base).sample(120.0, 0.0, true, 0, 48_000.0).value;
    let smooth = Lfo::new(LfoSettings { smooth: 1.0, ..base }).sample(120.0, 0.0, true, 0, 48_000.0).value;
    assert!(raw > 0.99);
    assert!((smooth - raw).abs() > 0.02, "smoothing softens the square edge: {raw} vs {smooth}");
    let clean = LfoSettings { wave: LfoWave::Triangle, synced: true, ..base };
    let jittered = LfoSettings { jitter: 1.0, ..clean };
    let a = Lfo::new(clean).sample(120.0, 0.123, true, 0, 48_000.0).value;
    let b = Lfo::new(jittered).sample(120.0, 0.123, true, 0, 48_000.0).value;
    assert!(a.is_finite() && b.is_finite());
    assert!((a - b).abs() > 1e-4, "jitter offsets the cycle: {a} vs {b}");
    let quiet = Lfo::new(LfoSettings { depth: 0.0, ..clean }).sample(120.0, 0.0, true, 0, 48_000.0);
    assert!((quiet.value - 0.5).abs() < 1e-9, "zero depth stays at the center");
}

/// Hold keeps its frozen synced phase when the transport stops and starts again under Hold,
/// and releasing Hold resumes from that frozen phase rather than from the restart beat.
#[test]
fn hold_keeps_the_frozen_synced_phase_across_a_stop_and_restart() {
    let settings = LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(0.25, true);
    lfo.advance(120.0, 0.25, true, 480, 48_000.0);
    let next_beat = 0.25 + 480.0 * 120.0 / 60.0 / 48_000.0;
    lfo.set_settings(LfoSettings { hold: true, ..settings });
    lfo.begin_block(next_beat, true);
    lfo.advance(120.0, next_beat, true, 480, 48_000.0);
    let frozen = lfo.phase();
    // The held transport reaches 0.5, stops there, and restarts while still held.
    lfo.begin_block(0.5, true);
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    lfo.advance(120.0, 0.5, false, 480, 48_000.0);
    lfo.begin_block(0.5, true);
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    assert!(
        (lfo.phase() - frozen).abs() < 1e-9,
        "held phase stays frozen across the stop: {} vs {frozen}",
        lfo.phase()
    );
    // Releasing Hold at 0.75 continues from the frozen phase.
    lfo.set_settings(LfoSettings { hold: false, ..settings });
    lfo.begin_block(0.75, true);
    let resumed = lfo.sample(120.0, 0.75, true, 0, 48_000.0);
    assert!(
        (resumed.phase - frozen).abs() < 1e-3,
        "resuming hold continues from its frozen phase: {resumed:?} vs {frozen}"
    );
}

/// A new playback start under Hold resets the delay/attack clock, so releasing Hold starts the
/// fade-in from the new playback rather than continuing the old playback's elapsed time.
#[test]
fn restarting_under_hold_resets_the_fade_clock() {
    let running = LfoSettings { synced: false, rate_hz: 1.0, delay: 1.0, attack: 0.0, ..LfoSettings::default() };
    let held = LfoSettings { hold: true, ..running };
    let mut lfo = Lfo::new(running);
    lfo.advance(120.0, 0.0, true, 96_000, 48_000.0); // 2 s: past the 1 s delay, gate 1
    assert_eq!(lfo.gate(), 1.0);
    lfo.set_settings(held);
    lfo.begin_block(2.0, true);
    lfo.advance(120.0, 2.0, true, 480, 48_000.0);
    lfo.advance(120.0, 2.0, false, 480, 48_000.0);
    lfo.begin_block(2.0, true);
    lfo.advance(120.0, 2.0, true, 480, 48_000.0);
    lfo.set_settings(running);
    lfo.begin_block(3.0, true);
    let resumed = lfo.sample(120.0, 3.0, true, 0, 48_000.0);
    assert_eq!(resumed.gate, 0.0, "the restarted playback waits through its delay again");
}

/// A synced LFO created under Hold at its real beat-0 phase resumes from that frozen phase when
/// released, even when playback starts at a nonzero beat.
#[test]
fn releasing_hold_after_starting_at_a_nonzero_beat_resumes_at_the_frozen_phase() {
    let settings = LfoSettings {
        wave: LfoWave::Sine,
        synced: true,
        cycle_beats: 1.0,
        phase: 0.25,
        hold: true,
        ..LfoSettings::default()
    };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(0.5, true);
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    assert!((lfo.cycles() - 0.25).abs() < 1e-9, "hold keeps the beat-0 frozen cycle: {}", lfo.cycles());
    lfo.set_settings(LfoSettings { hold: false, ..settings });
    lfo.begin_block(0.75, true);
    let resumed = lfo.sample(120.0, 0.75, true, 0, 48_000.0);
    assert!((resumed.cycles - 0.25).abs() < 1e-9, "release resumes at the frozen position: {resumed:?}");
    assert!((resumed.phase - 0.25).abs() < 1e-9, "{resumed:?}");
    assert!((resumed.value - 1.0).abs() < 1e-9, "{resumed:?}");
}

/// A saved LFO created with Hold already on holds its real first wave value, not the center
/// placeholder, and a gated start holds the gate-0 value.
#[test]
fn hold_at_start_holds_the_real_first_sample() {
    let settings = LfoSettings { wave: LfoWave::Sine, synced: true, phase: 0.25, hold: true, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    assert!((lfo.value() - 1.0).abs() < 1e-9, "{}", lfo.value());
    assert_eq!(lfo.gate(), 1.0);
    let before = lfo.value();
    lfo.advance(120.0, 0.5, true, 480, 48_000.0);
    assert_eq!(lfo.value(), before, "Hold keeps the first value frozen while playing");
    let delayed = LfoSettings { delay: 1.0, attack: 0.5, ..settings };
    let lfo = Lfo::new(delayed);
    assert!((lfo.value() - 0.5).abs() < 1e-9, "before the delay the gated output is center");
    assert_eq!(lfo.gate(), 0.0);
}

/// A zero-frame playing block does not reset the LFO's held sample.
#[test]
fn a_zero_frame_block_keeps_the_lfo_state() {
    let settings = LfoSettings { synced: true, phase: 0.25, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.advance(120.0, 0.0, true, 480, 48_000.0);
    let before = (lfo.value(), lfo.phase(), lfo.gate(), lfo.cycles(), lfo.elapsed());
    lfo.advance(120.0, 0.5, true, 0, 48_000.0);
    assert_eq!((lfo.value(), lfo.phase(), lfo.gate(), lfo.cycles(), lfo.elapsed()), before);
}

/// A synced retrigger at the first playing block keeps its offset through the block.
#[test]
fn a_synced_retrigger_at_the_playback_start_keeps_its_offset() {
    let settings =
        LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, phase: 0.25, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(2.6, true);
    lfo.retrigger(2.6);
    lfo.advance(120.0, 2.6, true, 480, 48_000.0);
    let after = lfo.sample(120.0, 2.6, true, 0, 48_000.0);
    assert!((after.phase - 0.25).abs() < 1e-9, "the retrigger phase stays through advance: {after:?}");
}

/// A zero-frame playing block does not count as playback starting, so the next real block
/// still clears a stopped retrigger offset and follows the song's beat.
#[test]
fn a_zero_frame_block_does_not_start_playback() {
    let settings = LfoSettings { synced: true, cycle_beats: 1.0, phase: 0.25, ..LfoSettings::default() };
    let mut lfo = Lfo::new(settings);
    lfo.begin_block(2.6, true);
    lfo.retrigger(2.6);
    lfo.advance(120.0, 2.6, true, 0, 48_000.0);
    lfo.advance(120.0, 2.6, true, 480, 48_000.0);
    let after = lfo.sample(120.0, 2.6, true, 0, 48_000.0);
    assert!((after.phase - 0.85).abs() < 1e-9, "a real playback start follows the beat: {after:?}");
}
