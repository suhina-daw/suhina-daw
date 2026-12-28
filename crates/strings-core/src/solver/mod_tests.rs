// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::voice::{NoteEventError, NoteExpressionState, NoteId};

#[test]
fn midi_frequencies_match_equal_temperament() {
    assert!((midi_frequency(69) - 440.0).abs() < 1e-9);
    assert!((midi_frequency(55) - 195.997_7).abs() < 1e-3);
    assert!((midi_frequency(76) - 659.255).abs() < 1e-3);
}

#[test]
fn water_fill_keeps_the_total_and_minimum() {
    let out = water_fill([0.01, 0.3, 0.3, 0.39], 100.0, 2.0);
    assert!(out.iter().all(|v| *v >= 2.0 - 1e-9));
    assert!((out.iter().sum::<f64>() - 100.0).abs() < 1e-9);
    let small = water_fill([0.25; 4], 3.0, 1.0);
    assert_eq!(small, [1.0; 4]);
}

fn string_energy(string: &StringState) -> f64 {
    let mut energy = 0.0;
    for lines in string.right.iter().chain(string.left.iter()) {
        for line in lines {
            let cap = (line.capacity() as usize).min(2048);
            for d in 1..=cap {
                let v = f64::from(line.read(d));
                energy += v * v;
            }
        }
    }
    energy
}

fn default_controls() -> Controls {
    Controls {
        bow_force: 0.75,
        bow_speed: 0.35,
        bridge_distance_m: 0.027,
        rosin: 0.5,
        bow_noise: 0.12,
        finger_pressure: 0.8,
        vibrato_depth_cents: 0.0,
        vibrato_rate: 5.5,
        damping: 0.4,
        release_seconds: 0.12,
        body: 0.25,
        mute: 0.0,
        pitch_bend: 0.0,
        pressure: 0.0,
        expression: 1.0,
        cc74: 0.5,
        body_knock: 0.0,
        string_prep: 0.0,
        hair_tilt: 0.5,
        bow_engagement: 0.5,
        pressure_vibrato: 0.0,
        string_resonance: 1.0,
        body_air: 0.0,
    }
}

#[test]
fn sympathetic_open_strings_ring_with_the_bowed_string() {
    let mut model = Solver::new(192_000.0);
    model.note_on(64, 0.8); // E4 on the D string; its octave is the open E string.
    let controls = default_controls();
    for _ in 0..96_000 {
        let _ = model.process_sample(&controls);
    }
    let energies: Vec<f64> = model.strings.iter().map(string_energy).collect();
    assert!(energies[1] > 1.0, "played D string energy {energies:?}");
    assert!(energies[3] > energies[1] * 0.015, "idle E string did not ring: {energies:?}");
}

#[test]
fn a_third_bowed_note_releases_the_oldest_string() {
    let mut model = Solver::new(192_000.0);
    let controls = default_controls();
    model.note_on(62, 0.8);
    model.note_on(69, 0.8);
    let _ = model.process_sample(&controls);
    model.note_on(76, 0.8);
    let _ = model.process_sample(&controls);
    let held = model.bowed_strings_for_test();
    assert!(!held[1].1, "D string should be released: {held:?}");
    assert!(held[2].1, "A string should still be bowed: {held:?}");
    assert!(held[3].1, "E string should be bowed: {held:?}");
}

#[test]
fn releasing_a_note_returns_its_string_to_rest() {
    let mut model = Solver::new(192_000.0);
    let controls = default_controls();
    model.note_on(69, 0.8);
    for _ in 0..4_000 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(69);
    for _ in 0..192_000 {
        let _ = model.process_sample(&controls);
    }
    let note = model.strings[2].note;
    assert!(!note.active, "released open A string did not clear");
    assert_eq!(model.strings[2].pad_pressure, 0.0);
    let held = model.bowed_strings_for_test();
    assert!(held.iter().all(|(_, down)| !*down));
}

#[test]
fn sparse_sympathetic_budget_wakes_only_nearby_open_strings() {
    let mut model = Solver::new(192_000.0);
    model.note_on(64, 0.8); // E4 on the D string; open E is its octave match.
    let controls = default_controls();
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let awake = model.strings_awake_for_test();
    assert!(awake[1], "active D string is asleep: {awake:?}");
    assert!(awake[3], "octave-matching open E string did not wake: {awake:?}");
    assert!(awake.iter().filter(|&&a| a).count() <= 3, "sympathetic budget exceeded: {awake:?}");
    let midi = model.strings[3].open_freq;
    assert!(midi > 600.0 && midi < 700.0);
}

#[test]
fn weighted_line_taps_match_the_plain_delay_reads() {
    let mut line = DelayLine::new(32);
    for n in 0..80 {
        line.push((((n * 7) % 19) as f32 - 9.0) / 8.0);
    }
    let capacity = line.capacity();
    for delay in [1.0, 1.4, 2.0, 2.25, 3.7, 9.9, 17.2, 20.5] {
        let tap = LineTap::new(capacity, delay);
        let got = tap.read(&line);
        let want = if delay >= 2.0 { f64::from(line.read_hermite(delay)) } else { f64::from(line.read_linear(delay)) };
        assert!((got - want).abs() < 1e-5, "delay {delay}: {got} vs {want}");
    }
}

#[test]
fn legato_mono_reuses_the_same_string_and_portamentos() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::LegatoMono);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    let controls = default_controls();
    model.note_on(62, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(69, 0.8);
    assert!(model.strings[1].note.active && model.strings[1].note.down);
    assert_eq!(model.strings[1].note.key, 69);
    assert!(!model.strings[2].note.down, "A string should not start a second voice in LegatoMono");
    assert!(model.strings[1].note.legato);
    assert!(model.strings[1].note.gliding);
    let start = model.strings[1].note.glide_key;
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let mid = model.strings[1].note.glide_key;
    assert!(mid > start + 1.0 && mid < 69.0, "glide did not move smoothly: {start} -> {mid}");
    for _ in 0..24_000 {
        let _ = model.process_sample(&controls);
    }
    assert!(!model.strings[1].note.gliding);
    assert!((model.strings[1].note.glide_key - 69.0).abs() < 1e-9);
}

#[test]
fn legato_mono_explicit_articulation_releases_other_strings() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::LegatoMono);
    model.set_articulation(Articulation::Detache);
    let controls = default_controls();
    model.note_on(55, 0.8);
    for _ in 0..960 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(62, 0.8);
    assert!(model.strings[1].note.active && model.strings[1].note.down);
    assert_eq!(model.strings[1].note.key, 62);
    assert!(
        !model.strings[0].note.down,
        "LegatoMono must release the previous string even for an explicit articulation"
    );
}

#[test]
fn legato_mono_entered_with_a_double_stop_leaves_one_bowed_string() {
    for next_key in [62u8, 76u8] {
        let mut model = Solver::new(192_000.0);
        let controls = default_controls();
        model.note_on(55, 0.8);
        model.note_on(62, 0.8);
        for _ in 0..960 {
            let _ = model.process_sample(&controls);
        }
        assert_eq!(model.bowed_strings().iter().filter(|(_, held)| *held).count(), 2);
        model.set_play_mode(PlayMode::LegatoMono);
        model.note_on(next_key, 0.8);
        assert_eq!(
            model.bowed_strings().iter().filter(|(_, held)| *held).count(),
            1,
            "LegatoMono left another string bowed after key {next_key}"
        );
    }
}

#[test]
fn legato_mono_crossing_strings_uses_a_bow_crossing_transition() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::LegatoMono);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    let controls = default_controls();
    model.note_on(62, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(55, 0.8);
    assert!(model.strings[0].note.active && model.strings[0].note.down);
    assert_eq!(model.strings[0].note.key, 55);
    assert!(model.strings[0].note.crossing);
    assert!(model.strings[1].note.releasing && model.strings[1].note.lifting);
    assert!(!model.strings[1].note.down);
    for _ in 0..960 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.strings[0].note.bowing());
}

#[test]
fn separated_notes_alternate_bow_direction_and_phrase_gaps_reset_down() {
    let mut model = Solver::new(192_000.0);
    model.set_auto_bow(true);
    model.set_performance_params(0.08, 0.2, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 0.0);
    let controls = default_controls();
    model.note_on(69, 0.8);
    let _ = model.process_sample(&controls);
    assert_eq!(model.bow_direction, BowDirection::Down);
    model.note_off(69);
    let _ = model.process_sample(&controls);
    model.note_on(69, 0.8);
    let _ = model.process_sample(&controls);
    assert_eq!(model.bow_direction, BowDirection::Up, "second separated stroke should be up-bow");
    model.note_off(69);
    for _ in 0..96_000 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(69, 0.8);
    let _ = model.process_sample(&controls);
    assert_eq!(model.bow_direction, BowDirection::Down, "phrase gap should reset to down-bow");
}

#[test]
fn humanize_scales_stroke_variation_and_zero_is_neutral() {
    let controls = default_controls();
    let mut neutral = Solver::new(192_000.0);
    neutral.set_auto_bow(false);
    neutral.set_performance_params(0.08, 0.2, 0.55, 0.0);
    neutral.set_transition_params(0.02, 0.35, 0.35, 0.0);
    neutral.note_on(69, 0.8);
    let _ = neutral.process_sample(&controls);
    assert_eq!(neutral.strings[2].note.force_scale, 1.0);
    assert_eq!(neutral.strings[2].note.attack_time_scale, 1.0);
    assert_eq!(neutral.strings[2].note.intonation_cents, 0.0);

    let mut human = Solver::new(192_000.0);
    human.set_auto_bow(false);
    human.set_performance_params(0.08, 0.2, 0.55, 1.0);
    human.set_transition_params(0.02, 0.35, 0.35, 0.0);
    human.note_on(69, 0.8);
    let first = human.strings[2].note;
    let _ = human.process_sample(&controls);
    human.note_off(69);
    let _ = human.process_sample(&controls);
    human.note_on(69, 0.8);
    let second = human.strings[2].note;
    assert!(
        (first.force_scale - second.force_scale).abs() > 1e-4
            || (first.attack_time_scale - second.attack_time_scale).abs() > 1e-4
            || (first.rosin_scale - second.rosin_scale).abs() > 1e-4
    );
}

#[test]
fn bow_lift_ramps_force_down_then_releases_the_bow() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.2, 0.55, 0.0);
    let controls = default_controls();
    model.note_on(69, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(69);
    assert!(model.strings[2].note.lifting);
    assert!(model.strings[2].note.bowing());
    for _ in 0..1_920 {
        let _ = model.process_sample(&controls);
    }
    let scale = model.strings[2].note.lift_scale();
    assert!(scale < 1.0 && scale > 0.2, "lift scale {scale}");
    assert!(model.strings[2].note.bowing());
    for _ in 0..24_000 {
        let _ = model.process_sample(&controls);
    }
    assert!(!model.strings[2].note.lifting);
    assert!(!model.strings[2].note.bowing());
}

#[test]
fn expression_same_string_overlap_is_legato_without_a_new_stroke() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    let next_before = model.next_bow_direction;
    model.note_on(67, 0.8);
    let note = model.strings[1].note;
    assert!(note.legato && note.gliding);
    assert_eq!(note.key, 67);
    assert_eq!(model.next_bow_direction, next_before, "legato must not advance the stroke direction");
    for _ in 0..24_000 {
        let _ = model.process_sample(&controls);
    }
    assert!((model.strings[1].note.glide_key - 67.0).abs() < 1e-9);
}

#[test]
fn legato_transition_preserves_string_and_friction_state() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    let energy_before = string_energy(&model.strings[1]);
    let temperature_before = model.strings[1].friction.temperature;
    let rng_before = model.strings[1].friction.rng;
    model.note_on(67, 0.8);
    assert!(model.strings[1].note.legato && model.strings[1].note.gliding);
    assert_eq!(model.strings[1].friction.temperature, temperature_before);
    assert_eq!(model.strings[1].friction.rng, rng_before);
    assert!(string_energy(&model.strings[1]) > energy_before * 0.7, "note-on zeroed string state");
    let _ = model.process_sample(&controls);
}

#[test]
fn legato_threshold_turns_close_notes_into_legato_and_far_ones_into_strokes() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.2, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(64);
    for _ in 0..1_920 {
        let _ = model.process_sample(&controls); // 10 ms, inside 30 ms threshold
    }
    let next_before = model.next_bow_direction;
    model.note_on(67, 0.8);
    assert!(model.strings[1].note.legato && model.strings[1].note.gliding);
    assert_eq!(model.next_bow_direction, next_before);
    assert_eq!(model.bow_reversal_left, 0.0);

    model.note_off(67);
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls); // 50 ms, outside threshold
    }
    model.note_on(67, 0.8);
    assert!(!model.strings[1].note.legato, "far note should re-attack");
    assert!(model.bow_reversal_left > 0.0, "far note should execute a bow reversal");
}

#[test]
fn bow_reversal_ramps_down_and_back_up_over_its_window() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.2, 0.55, 0.0);
    model.set_transition_params(0.03, 0.35, 0.35, 0.0);
    let controls = default_controls();
    model.note_on(69, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    let captured = model.bow_speed_now;
    assert!(captured > 0.05);
    model.note_off(69);
    let _ = model.process_sample(&controls);
    model.note_on(69, 0.8);
    assert!(model.bow_reversal_left > 0.0);
    assert!(model.bow_reversal_window > 0.0);
    assert!(model.strings[2].note.attack_delay > 0.0);
    for _ in 0..1_920 {
        let _ = model.process_sample(&controls); // 10 ms into down ramp
    }
    assert!(model.reversal_damping > 0.0);
    assert!(model.bow_speed_now < captured * 0.55, "speed did not ramp down: {} vs {captured}", model.bow_speed_now);
    for _ in 0..5_760 {
        let _ = model.process_sample(&controls); // past 30 ms window
    }
    assert_eq!(model.bow_reversal_left, 0.0);
    assert_eq!(model.reversal_damping, 0.0);
    assert!(model.bow_speed_now > captured * 0.4, "speed did not ramp back up: {}", model.bow_speed_now);
}

#[test]
fn string_crossing_applies_dip_and_preserves_ringing_tail() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::LegatoMono);
    model.set_performance_params(0.08, 0.2, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(62, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    let old_energy = string_energy(&model.strings[1]);
    model.note_on(55, 0.8);
    assert!(model.strings[0].note.crossing);
    assert!(model.strings[1].note.releasing && model.strings[1].note.lifting);
    assert!(model.strings[1].note.release_time > model.strings[1].note.lift_time, "tail should outlast the lift");
    assert!(model.crossing_dip_left > 0.0);
    for _ in 0..1_000 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.crossing_dip_envelope > 0.0 && model.crossing_dip_envelope < 1.0);
    assert!(model.strings[0].note.bowing());
    assert!(string_energy(&model.strings[1]) > old_energy * 0.05, "crossing cut the old string tail");
    for _ in 0..6_000 {
        let _ = model.process_sample(&controls);
    }
    assert_eq!(model.crossing_dip_left, 0.0);
    assert_eq!(model.crossing_dip_envelope, 0.0);
}

#[test]
fn shift_feathering_softens_pads_during_wide_glides_with_a_safe_floor() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::LegatoMono);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    model.set_transition_params(0.02, 1.0, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    let baseline = model.strings[1].cache.pad_r;
    model.note_on(76, 0.8); // 12-semitone glide on the D string
    assert!(model.strings[1].note.gliding);
    for _ in 0..1_920 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.strings[1].feather_now > 0.8, "feather {}", model.strings[1].feather_now);
    let feathered = model.strings[1].cache.pad_r;
    assert!(feathered < baseline * 0.5, "pad did not soften: {feathered} vs {baseline}");
    assert!(feathered >= 1500.0 * 0.5f64.powi(4) * 0.99, "below safe firm floor: {feathered}");

    let mut soft = Solver::new(192_000.0);
    soft.set_play_mode(PlayMode::LegatoMono);
    soft.set_performance_params(0.12, 0.0, 0.55, 0.0);
    soft.set_transition_params(0.02, 1.0, 0.35, 30.0);
    let mut soft_controls = default_controls();
    soft_controls.finger_pressure = 0.55;
    soft.note_on(64, 0.8);
    for _ in 0..9_600 {
        let _ = soft.process_sample(&soft_controls);
    }
    soft.note_on(76, 0.8);
    for _ in 0..1_920 {
        let _ = soft.process_sample(&soft_controls);
    }
    let clamped = soft.strings[1].cache.pad_r;
    assert!(clamped >= 1500.0 * 0.5f64.powi(4) * 0.99, "slide pressure was not clamped: {clamped}");
}

#[test]
fn raw_physics_bypasses_legato_and_stroke_humanization() {
    let mut model = Solver::new(192_000.0);
    model.set_play_mode(PlayMode::RawPhysics);
    model.set_performance_params(0.12, 0.0, 0.55, 1.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..2_400 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(67, 0.8);
    let note = model.strings[1].note;
    assert!(!note.legato);
    assert!(!note.gliding);
    assert_eq!(note.force_scale, 1.0);
    model.note_off(67);
    assert!(!note.lifting || !model.strings[1].note.lifting);
}

#[test]
fn ids_and_delay_lines_are_stable_sizes() {
    // Keep the fixed storage visible to the compiler's dead-code analysis: a chapter of
    // notes is not a per-device voice pool.
    let mut model = Solver::new(192_000.0);
    model.prepare(192_000.0);
    model.reset();
    assert_eq!(model.strings.len(), STRINGS);
}
#[test]
fn choking_a_stopped_note_resets_the_string_lengths() {
    let mut model = Solver::new(192_000.0);
    let id = NoteId::from_parts(1, 1).expect("note id");
    model.note_on_instance(id, 100, 0.8, NoteExpressionState::NEUTRAL).expect("note on");
    let controls = default_controls();
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let open_len = 192_000.0 / (2.0 * model.strings[3].open_freq);
    assert!(model.strings[3].sound_len_now < open_len * 0.5, "note did not stop the string");
    model.choke_instance(id).expect("choke");
    assert!((model.strings[3].sound_len_now - open_len).abs() < 1e-9);
    assert!((model.strings[3].full_len_now - open_len).abs() < 1e-9);
}

#[test]
fn pressure_vibrato_depth_develops_before_rate_and_settles() {
    let mut model = Solver::new(192_000.0);
    let mut controls = default_controls();
    controls.pressure_vibrato = 1.0;
    controls.finger_pressure = 0.8;
    controls.vibrato_depth_cents = 40.0;
    model.note_on(69, 0.8);
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let depth_mid = model.pressure_vibrato_depth;
    let rate_mid = model.pressure_vibrato_rate;
    assert!(depth_mid > 0.35 && rate_mid > 0.15, "{depth_mid} {rate_mid}");
    assert!(depth_mid > rate_mid, "width should lead rate: {depth_mid} vs {rate_mid}");
    let depth_scale = model.vibrato_pressure_depth_scale;
    let rate_scale = model.vibrato_pressure_rate_scale;
    assert!(depth_scale > 1.05 && rate_scale > 1.0);
    controls.finger_pressure = 0.0;
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.pressure_vibrato_depth < depth_mid * 0.75);
    assert!(model.pressure_vibrato_rate < rate_mid * 0.9);
    assert!(
        model.pressure_vibrato_rate / rate_mid > model.pressure_vibrato_depth / depth_mid,
        "released rate should settle slower than width"
    );
}

#[test]
fn chord_roll_schedules_and_cancels_pending_notes() {
    let mut model = Solver::new(192_000.0);
    model.set_chord_roll_ms(30.0);
    let controls = default_controls();
    model.note_on(55, 0.8);
    model.note_on(62, 0.8);
    model.note_on(69, 0.8);
    assert!(model.strings[0].note.active && model.strings[0].note.key == 55);
    assert!(!model.strings[1].note.active && !model.strings[2].note.active);
    assert_eq!(model.pending.iter().filter(|p| p.active).count(), 2);
    for _ in 0..6_400 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.strings[1].note.active && model.strings[1].note.key == 62);
    assert!(!model.strings[2].note.active);
    for _ in 0..6_400 {
        let _ = model.process_sample(&controls);
    }
    assert!(model.strings[2].note.active && model.strings[2].note.key == 69);

    let mut cancel = Solver::new(192_000.0);
    cancel.set_chord_roll_ms(40.0);
    cancel.note_on(55, 0.8);
    cancel.note_on(62, 0.8);
    cancel.note_off(62);
    assert!(cancel.pending.iter().all(|pending| !pending.active));
    for _ in 0..9_600 {
        let _ = cancel.process_sample(&controls);
    }
    assert!(!cancel.strings[1].note.active);
}

#[test]
fn articulation_retake_resets_bow_direction_and_marks_spiccato() {
    let mut auto = Solver::new(192_000.0);
    auto.set_auto_bow(true);
    auto.set_performance_params(0.08, 0.2, 0.55, 0.0);
    auto.set_transition_params(0.02, 0.35, 0.35, 0.0);
    let controls = default_controls();
    auto.note_on(69, 0.8);
    let _ = auto.process_sample(&controls);
    auto.note_off(69);
    let _ = auto.process_sample(&controls);
    auto.note_on(69, 0.8);
    let _ = auto.process_sample(&controls);
    assert_eq!(auto.bow_direction, BowDirection::Up);

    let mut retake = Solver::new(192_000.0);
    retake.set_auto_bow(true);
    retake.set_articulation(Articulation::Retake);
    retake.set_performance_params(0.08, 0.2, 0.55, 0.0);
    retake.set_transition_params(0.02, 0.35, 0.35, 0.0);
    retake.note_on(69, 0.8);
    let _ = retake.process_sample(&controls);
    retake.note_off(69);
    let _ = retake.process_sample(&controls);
    retake.note_on(69, 0.8);
    let _ = retake.process_sample(&controls);
    assert_eq!(retake.bow_direction, BowDirection::Down);
    assert_eq!(retake.next_bow_direction, BowDirection::Down);

    let mut spiccato = Solver::new(192_000.0);
    spiccato.set_articulation(Articulation::Spiccato);
    spiccato.note_on(69, 0.8);
    assert!(spiccato.strings[2].note.spiccato_left > 0.0);
    for _ in 0..24_000 {
        let _ = spiccato.process_sample(&controls);
    }
    assert!(!spiccato.strings[2].note.down, "spiccato should lift after its short stroke");

    let mut detache = Solver::new(192_000.0);
    detache.set_articulation(Articulation::Detache);
    detache.note_on(69, 0.8);
    let _ = detache.process_sample(&controls);
    detache.note_on(72, 0.8);
    let note = detache.strings[2].note;
    assert!(!note.legato && !note.gliding, "detache should re-attack without slurring: {note:?}");
}

#[test]
fn string_resonance_control_scales_the_sympathetic_response() {
    let run = |resonance: f64| {
        let mut model = Solver::new(192_000.0);
        let mut controls = default_controls();
        controls.string_resonance = resonance;
        model.note_on(64, 0.8);
        for _ in 0..24_000 {
            let _ = model.process_sample(&controls);
        }
        string_energy(&model.strings[3])
    };
    let ringing = run(1.0);
    let muted = run(0.0);
    assert!(ringing > muted * 3.0 + 1e-6, "resonance {ringing} vs muted {muted}");
}

#[test]
fn performance_profile_tuning_changes_smoothing_coupling_and_resonance() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_profile(PerformanceStyle::ExpressiveLive);
    assert_eq!(model.smoothing_scale, 1.0);
    assert!(model.vibrato_coupling_scale > 1.2);
    assert!(model.resonance_balance > 1.0);
    let live_force_alpha = model.force_alpha;
    let live_contact_alpha = model.contact_alpha;
    model.set_performance_profile(PerformanceStyle::DryIntimate);
    assert!(model.smoothing_scale < 0.8);
    assert!(model.vibrato_coupling_scale < 1.0);
    assert!(model.resonance_balance < 0.8);
    assert!(model.force_alpha > live_force_alpha || model.contact_alpha < live_contact_alpha);
    model.set_performance_profile(PerformanceStyle::Manual);
    assert_eq!(model.smoothing_scale, 1.0);
    assert_eq!(model.bow_noise_floor, 0.0);
    assert_eq!(model.resonance_balance, 1.0);
}

#[test]
fn body_air_blend_stays_finite_and_brightens() {
    let run = |air: f64| {
        let mut model = Solver::new(192_000.0);
        let mut controls = default_controls();
        controls.body_air = air;
        model.note_on(64, 0.8);
        let mut signal = Vec::with_capacity(24_000);
        for _ in 0..24_000 {
            signal.push(model.process_sample(&controls));
        }
        let tail = &signal[9_600..];
        let rms = (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt();
        let diff = (tail.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f64>() / (tail.len() - 1) as f64).sqrt();
        assert!(rms.is_finite() && diff.is_finite());
        (rms, diff / rms.max(1e-12))
    };
    let (dry_rms, dry_bright) = run(0.0);
    let (air_rms, air_bright) = run(1.0);
    assert!(dry_rms > 1e-3 && air_rms > 1e-3);
    assert!(air_bright > dry_bright * 1.02, "air did not brighten: {air_bright} vs {dry_bright}");
}

#[test]
fn delay_capacity_is_bounded_before_allocation() {
    let budget = MAX_OPEN_STRING_DELAY_FRAMES * 2 + 16;
    assert_eq!(string_delay_capacity_frames(f64::INFINITY, 0.0), 144);
    assert_eq!(string_delay_capacity_frames(1e300, 1.0), budget);
    let bass = string_delay_capacity_frames(384_000.0, 41.2);
    assert!(bass > 9_300 && bass <= budget, "bass capacity {bass}");
    assert!(string_delay_capacity_frames(384_000.0, f64::NAN) <= budget);
}

#[test]
fn reprofile_reloads_active_sympathetic_scale() {
    let mut model = Solver::new(192_000.0);
    let mut profile = crate::profile::presets::viola();
    profile.quality.balanced.sympathetic_scale = 0.0;
    profile.quality.high.sympathetic_scale = 0.5;
    model.set_quality(QualityLevel::Balanced);
    model.reprofile(profile).expect("reprofile");
    assert_eq!(model.sympathetic_scale, 0.0, "balanced tier scale was not reloaded");
    model.set_quality(QualityLevel::High);
    assert_eq!(model.sympathetic_scale, 0.5, "high tier scale was not loaded");
}

struct StrokeHook {
    scale: f64,
}

impl InstrumentHooks for StrokeHook {
    fn stroke_force_scale(&self, _profile: &InstrumentProfile, _string: usize) -> f64 {
        self.scale
    }
}

#[test]
fn stroke_force_hook_scales_both_force_paths() {
    let force = |raw: bool, hook: Option<f64>| {
        let profile = crate::profile::presets::violin();
        let mut model = match hook {
            Some(scale) => Solver::with_profile_and_hooks(
                192_000.0,
                profile,
                Some(Box::new(StrokeHook { scale }) as Box<dyn InstrumentHooks>),
            )
            .expect("hook solver"),
            None => Solver::with_profile_and_hooks(192_000.0, profile, None).expect("plain solver"),
        };
        if raw {
            model.set_play_mode(PlayMode::RawPhysics);
        }
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..8_000 {
            let _ = model.process_sample(&controls);
        }
        model.strings[2].cache.normal_force
    };
    for raw in [false, true] {
        let plain = force(raw, None);
        let hooked = force(raw, Some(2.0));
        assert!(plain > 1e-4, "raw {raw} plain {plain}");
        assert!((hooked / plain - 2.0).abs() < 0.1, "raw {raw}: stroke hook did not apply ({hooked} vs {plain})");
    }
}

#[test]
fn profile_performance_scales_and_strokes_reach_the_solver() {
    let force_cache = |scale: f64, raw: bool| {
        let mut model = Solver::new(192_000.0);
        if raw {
            model.set_play_mode(PlayMode::RawPhysics);
        }
        model.profile.performance.stroke_force_scale = scale;
        model.set_performance_params(0.08, 0.2, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..8_000 {
            let _ = model.process_sample(&controls);
        }
        model.strings[2].cache.normal_force
    };
    let expr_one = force_cache(1.0, false);
    let expr_two = force_cache(2.0, false);
    assert!(expr_one > 1e-4 && (expr_two / expr_one - 2.0).abs() < 0.1, "{expr_one} {expr_two}");
    let raw_one = force_cache(1.0, true);
    let raw_two = force_cache(2.0, true);
    assert!(raw_one > 1e-4 && (raw_two / raw_one - 2.0).abs() < 0.1, "{raw_one} {raw_two}");

    let noise_cache = |scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.stroke_noise_scale = scale;
        let mut controls = default_controls();
        controls.bow_noise = 0.0;
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        model.strings[2].cache.noise_boost
    };
    let noise_one = noise_cache(1.0);
    let noise_two = noise_cache(2.0);
    assert!(noise_one > 1e-4 && (noise_two / noise_one - 2.0).abs() < 0.05, "{noise_one} {noise_two}");

    let vibrato_rate = |scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.vibrato_rate_scale = scale;
        let controls = default_controls();
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        model.vibrato_phase
    };
    let rate_one = vibrato_rate(1.0);
    let rate_two = vibrato_rate(2.0);
    assert!(rate_one > 0.0 && (rate_two / rate_one - 2.0).abs() < 0.05, "{rate_one} {rate_two}");

    let vibrato_render = |scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.vibrato_depth_scale = scale;
        model.set_performance_params(0.08, 0.0, 0.55, 0.0);
        let mut controls = default_controls();
        controls.vibrato_depth_cents = 60.0;
        controls.vibrato_rate = 5.5;
        model.note_on(64, 0.8);
        (0..24_000).map(|_| model.process_sample(&controls)).collect::<Vec<_>>()
    };
    let shallow = vibrato_render(0.5);
    let deep = vibrato_render(1.5);
    let depth_diff = shallow.iter().zip(&deep).fold(0.0f64, |max, (a, b)| max.max((a - b).abs()));
    assert!(depth_diff > 1e-4, "vibrato depth scale was inaudible: {depth_diff}");

    let glide_time = |scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.legato_time_scale = scale;
        model.set_performance_params(0.12, 0.0, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_on(64, 0.8);
        model.strings[1].note.glide_time
    };
    let legato_one = glide_time(1.0);
    let legato_two = glide_time(2.0);
    assert!(legato_one > 0.0 && (legato_two / legato_one - 2.0).abs() < 0.05, "{legato_one} {legato_two}");

    let mut spiccato = Solver::new(192_000.0);
    spiccato.set_articulation(Articulation::Spiccato);
    spiccato.profile.character.spiccato_seconds = 0.25;
    spiccato.note_on(69, 0.8);
    assert_eq!(spiccato.strings[2].note.spiccato_left, 0.25);

    let tremolo_phase = |hz: f64| {
        let mut model = Solver::new(192_000.0);
        model.set_articulation(Articulation::Tremolo);
        model.profile.character.tremolo_hz = hz;
        let controls = default_controls();
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        model.tremolo_phase
    };
    let tremolo_low = tremolo_phase(10.0);
    let tremolo_high = tremolo_phase(20.0);
    assert!(tremolo_low > 0.0 && (tremolo_high / tremolo_low - 2.0).abs() < 0.05, "{tremolo_low} {tremolo_high}");

    let mut retake = Solver::new(192_000.0);
    retake.set_articulation(Articulation::Retake);
    retake.profile.performance.strokes.retake_lift_seconds = 0.12;
    retake.set_performance_params(0.08, 0.2, 0.55, 0.0);
    retake.set_transition_params(0.02, 0.35, 0.35, 0.0);
    let controls = default_controls();
    retake.note_on(69, 0.8);
    let _ = retake.process_sample(&controls);
    assert_eq!(retake.strings[2].note.attack_delay, 0.0, "first retake note needs no lift");
    retake.note_off(69);
    let _ = retake.process_sample(&controls);
    retake.note_on(69, 0.8);
    assert_eq!(retake.strings[2].note.attack_delay, 0.12);
}

#[test]
fn expression_updates_apply_to_pending_rolled_notes() {
    let mut model = Solver::new(192_000.0);
    model.set_chord_roll_ms(40.0);
    let controls = default_controls();
    let first = NoteId::from_parts(1, 1).expect("note id");
    let second = NoteId::from_parts(1, 2).expect("note id");
    model.note_on_instance(first, 55, 0.8, NoteExpressionState::NEUTRAL).expect("first note");
    model.note_on_instance(second, 62, 0.8, NoteExpressionState::NEUTRAL).expect("second note");
    assert!(model.pending.iter().any(|pending| pending.active && pending.instance.is_some_and(|(id, _)| id == second)));
    model.expression_instance(second, NoteExpressionKind::Pitch, 2.0).expect("pending expression");
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let note = model
        .strings
        .iter()
        .find(|string| string.note.active && string.note.instance == Some(second))
        .expect("rolled note started");
    assert!((note.note.expression.value(NoteExpressionKind::Pitch) - 2.0).abs() < 1e-9);
}

#[test]
fn choking_the_last_note_clears_orphaned_knock_state() {
    let mut model = Solver::new(192_000.0);
    let id = NoteId::from_parts(1, 1).expect("note id");
    model.note_on_instance(id, 69, 0.8, NoteExpressionState::NEUTRAL).expect("note on");
    assert!(model.knock_pending > 0.0);
    assert!(model.choke_instance(id).expect("choke"));
    assert_eq!(model.knock_pending, 0.0);
    assert_eq!(model.knock_tail, 0.0);
    assert!(model.is_idle());

    let mut ringing = Solver::new(192_000.0);
    let id = NoteId::from_parts(2, 1).expect("note id");
    let mut controls = default_controls();
    controls.body_knock = 0.8;
    ringing.note_on_instance(id, 69, 0.8, NoteExpressionState::NEUTRAL).expect("note on");
    let _ = ringing.process_sample(&controls);
    assert!(ringing.knock_tail > 0.0, "knock tail did not start");
    assert!(ringing.choke_instance(id).expect("choke"));
    assert_eq!(ringing.knock_pending, 0.0);
    assert_eq!(ringing.knock_tail, 0.0);
    assert!(ringing.is_idle());
}

#[test]
fn choking_a_note_preserves_another_releasing_note() {
    let mut model = Solver::new(192_000.0);
    let first = NoteId::from_parts(1, 1).expect("note id");
    let second = NoteId::from_parts(1, 2).expect("note id");
    let controls = default_controls();
    model.note_on_instance(first, 55, 0.8, NoteExpressionState::NEUTRAL).expect("first note");
    model.note_on_instance(second, 62, 0.8, NoteExpressionState::NEUTRAL).expect("second note");
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_off_instance(second).expect("release second");
    assert!(model.strings[1].note.active && model.strings[1].note.releasing);
    assert!(model.choke_instance(first).expect("choke first"));
    assert!(model.strings[1].note.active, "another releasing note was cleared");
    assert!(model.strings[1].note.releasing);
    assert!(model.lifetimes.contains(second), "another note's lifetime was finished");
    assert!(!model.lifetimes.contains(first));
}

#[test]
fn separated_notes_do_not_glide_during_a_release_tail() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.12, 0.0, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(64);
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(67, 0.8);
    let note = model.strings.iter().find(|string| string.note.active && string.note.key == 67).expect("new note");
    assert!(!note.note.gliding, "separated note glided from {:?}", note.note.glide_key);
    assert_eq!(note.note.glide_key, 67.0);
}

#[test]
fn threshold_legato_uses_the_last_released_string() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.0, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(62, 0.8);
    for _ in 0..4_800 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(69, 0.8);
    for _ in 0..2_400 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(69);
    for _ in 0..480 {
        let _ = model.process_sample(&controls);
    }
    model.note_off(62);
    for _ in 0..480 {
        let _ = model.process_sample(&controls);
    }
    model.note_on(64, 0.8);
    let note = model.strings[1].note;
    assert!(note.active && note.key == 64);
    assert!(note.legato, "new note should legato from the last released D-string note");
    assert!(!note.crossing, "new note should not cross from the older A-string note");
}

#[test]
fn all_notes_off_uses_the_most_recent_held_string_for_threshold_legato() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.0, 0.55, 0.0);
    model.set_transition_params(0.02, 0.35, 0.35, 30.0);
    let controls = default_controls();
    model.note_on(76, 0.8);
    let _ = model.process_sample(&controls);
    model.note_on(69, 0.8);
    let _ = model.process_sample(&controls);
    assert!(model.strings[2].note.active && model.strings[3].note.active);
    model.all_notes_off();
    assert_eq!(model.last_string, Some(2));
    assert_eq!(model.last_key, 69);
    model.note_on(71, 0.8);
    let note = model.strings[2].note;
    assert!(note.active && note.key == 71);
    assert!(note.legato, "new note should legato from the most recent held string");
    assert!(!note.crossing, "new note should not cross from the older E string");
}

#[test]
fn cancelling_a_pending_rolled_note_does_not_move_the_legato_boundary() {
    let mut model = Solver::new(192_000.0);
    model.set_chord_roll_ms(120.0);
    model.note_on(55, 0.8);
    model.note_on(62, 0.8);
    assert!(model.pending.iter().any(|pending| pending.active));
    let before = model.last_note_off_time;
    model.note_off(62);
    assert!(model.pending.iter().all(|pending| !pending.active));
    assert_eq!(model.last_note_off_time, before);
}

#[test]
fn quality_switch_keeps_a_held_notes_bookkeeping_and_time() {
    let mut model = Solver::new(192_000.0);
    model.set_performance_params(0.08, 0.0, 0.55, 0.0);
    let controls = default_controls();
    model.note_on(64, 0.8);
    for _ in 0..9_600 {
        let _ = model.process_sample(&controls);
    }
    let old_sound_len = model.strings[1].sound_len_now;
    let old_full_len = model.strings[1].full_len_now;
    let old_pad = model.strings[1].pad_pressure;
    let old_bow = model.strings[1].bow_contact;
    let old_time = model.time;
    model.strings[1].friction.temperature = 17.5;
    model.strings[1].friction.sliding = true;
    model.strings[1].friction.slip_sign = 1.0;
    model.strings[1].friction.slip_speed = 0.4;
    model.strings[1].friction.rng = 0x1234_5678;
    let old_temperature = model.strings[1].friction.temperature;
    let old_sliding = model.strings[1].friction.sliding;
    let old_slip_sign = model.strings[1].friction.slip_sign;
    let old_slip_speed = model.strings[1].friction.slip_speed;
    let old_rng = model.strings[1].friction.rng;
    assert!(model.set_quality(QualityLevel::High));
    assert_eq!(model.time, old_time, "quality change reset the time base");
    assert!((model.strings[1].sound_len_now - old_sound_len * 2.0).abs() < 1e-6);
    assert!((model.strings[1].full_len_now - old_full_len * 2.0).abs() < 1e-6);
    assert!(model.strings[1].pad_pressure > old_pad * 0.9);
    assert!(model.strings[1].bow_contact > old_bow * 0.9);
    assert_eq!(model.strings[1].friction.temperature, old_temperature);
    assert_eq!(model.strings[1].friction.sliding, old_sliding);
    assert_eq!(model.strings[1].friction.slip_sign, old_slip_sign);
    assert_eq!(model.strings[1].friction.slip_speed, old_slip_speed);
    assert_eq!(model.strings[1].friction.rng, old_rng);
    assert!(model.strings[1].note.active, "quality change dropped the held note");
    let sample = model.process_sample(&controls);
    assert!(sample.is_finite());
}

#[test]
fn output_trim_scales_the_solver_output() {
    let mut low = crate::profile::presets::violin();
    low.body.output_trim = 1.0;
    let mut high = low.clone();
    high.body.output_trim = 4.5;
    let mut low_model = Solver::with_profile(192_000.0, low).expect("low profile");
    let mut high_model = Solver::with_profile(192_000.0, high).expect("high profile");
    let controls = default_controls();
    low_model.note_on(69, 0.8);
    high_model.note_on(69, 0.8);
    let mut low_sample = 0.0;
    let mut high_sample = 0.0;
    for _ in 0..4_800 {
        low_sample = low_model.process_sample(&controls);
        high_sample = high_model.process_sample(&controls);
    }
    assert!(low_sample.abs() > 1e-6, "trim test rendered silence: {low_sample}");
    assert!((high_sample / low_sample - 4.5).abs() < 1e-4, "output trim not applied: {low_sample} vs {high_sample}");
}

#[test]
fn bow_reversal_adds_measurable_loop_damping() {
    let run = |window: f64| {
        let mut model = Solver::new(192_000.0);
        model.set_performance_params(0.08, 0.0, 0.55, 0.0);
        model.set_transition_params(window, 0.35, 0.35, 0.0);
        let controls = default_controls();
        model.note_on(69, 0.8);
        for _ in 0..4_800 {
            let _ = model.process_sample(&controls);
        }
        model.note_off(69);
        let _ = model.process_sample(&controls);
        model.note_on(69, 0.8);
        for _ in 0..128 {
            let _ = model.process_sample(&controls);
        }
        (model.strings[2].cache.release_gain, model.reversal_damping)
    };
    let (plain, plain_damping) = run(0.0);
    let (reversed, reversal_damping) = run(0.02);
    assert_eq!(plain_damping, 0.0);
    assert!(reversal_damping > 0.0);
    assert!(reversed < plain * 0.95, "reversal damping was negligible: {reversed} vs {plain}");
}

#[test]
fn overlapping_double_stop_uses_the_slur_force_scale() {
    let force = |slur_scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.strokes.slur_force_scale = slur_scale;
        model.profile.performance.strokes.detache_force_scale = 1.0;
        model.set_performance_params(0.08, 0.0, 0.55, 0.0);
        let controls = default_controls();
        model.note_on(62, 0.8);
        let _ = model.process_sample(&controls);
        model.note_on(69, 0.8);
        let _ = model.process_sample(&controls);
        assert!(model.strings[2].note.active && model.strings[2].note.slurred);
        model.strings[2].cache.normal_force
    };
    let one = force(1.0);
    let two = force(2.0);
    assert!(one > 1e-9 && (two / one - 2.0).abs() < 0.1, "{one} {two}");
}

#[test]
fn performance_sympathetic_scale_scales_sympathetic_energy() {
    let run = |scale: f64| {
        let mut model = Solver::new(192_000.0);
        model.profile.performance.sympathetic_scale = scale;
        let controls = default_controls();
        model.note_on(64, 0.8);
        for _ in 0..24_000 {
            let _ = model.process_sample(&controls);
        }
        string_energy(&model.strings[3])
    };
    let low = run(0.0);
    let high = run(2.0);
    assert!(high > low * 2.0 + 1e-9, "sympathetic scale was ignored: {low} {high}");
}

#[test]
fn wolf_frequency_clamps_to_the_nearest_body_mode_when_requested() {
    let profile = crate::profile::presets::cello();
    let wolf = profile.performance.wolf.expect("cello wolf");
    let clamped = effective_wolf_frequency(&profile, None, &wolf);
    let nearest = profile
        .body
        .modes
        .iter()
        .min_by(|a, b| {
            (a.frequency_hz - wolf.frequency_hz).abs().total_cmp(&(b.frequency_hz - wolf.frequency_hz).abs())
        })
        .expect("body modes")
        .frequency_hz;
    assert!((clamped - nearest).abs() < 1e-9);
    let mut free = wolf;
    free.clamp_to_body_mode = false;
    assert!((effective_wolf_frequency(&profile, None, &free) - wolf.frequency_hz).abs() < 1e-9);
}

#[test]
fn tiny_solver_rates_are_sanitized_instead_of_panicking() {
    let mut model = Solver::new(80.0);
    assert_eq!(model.solver_rate(), 48_000.0);
    let controls = default_controls();
    assert!(model.process_sample(&controls).is_finite());
    model.prepare(80.0);
    assert_eq!(model.solver_rate(), 48_000.0);
    assert!(model.process_sample(&controls).is_finite());
}

#[test]
fn extreme_downward_pitch_is_clamped_to_delay_line_capacity() {
    let mut model = Solver::with_profile(192_000.0, crate::profile::presets::violin()).expect("profile");
    model.set_quality(QualityLevel::High);
    let id = NoteId::from_parts(4, 1).expect("note id");
    let expression = NoteExpressionState::new(-24.0, 0.0, 0.5).expect("expression");
    model.note_on_instance(id, 55, 0.8, expression).expect("note on");
    let controls = default_controls();
    let _ = model.process_sample(&controls);
    let string = &model.strings[0];
    let raw = string.cache.open_raw;
    let sum: f64 = raw.iter().sum();
    let max = raw.iter().copied().fold(0.0_f64, f64::max);
    let max_full = string.right[H][0].capacity() * sum / max;
    assert!(
        string.cache.full_target <= max_full + 1e-6 && string.cache.sound_target <= max_full + 1e-6,
        "target {} exceeds capacity limit {max_full}",
        string.cache.full_target
    );
}

#[test]
fn stopped_notes_can_bend_below_their_open_string() {
    let mut model = Solver::with_profile(192_000.0, crate::profile::presets::violin()).expect("profile");
    let id = NoteId::from_parts(5, 1).expect("note id");
    let expression = NoteExpressionState::new(-12.0, 0.0, 0.5).expect("expression");
    model.note_on_instance(id, 77, 0.8, expression).expect("note on");
    let controls = default_controls();
    for _ in 0..2_400 {
        let _ = model.process_sample(&controls);
    }
    let string = &model.strings[3];
    assert_eq!(string.note.key, 77);
    assert!(string.note.active);
    let open_len = 192_000.0 / (2.0 * string.open_freq);
    assert!(
        string.sound_len_now > open_len * 1.5 && string.full_len_now > open_len * 1.5,
        "downward bend stayed clamped to open length: sound {} full {} open {open_len}",
        string.sound_len_now,
        string.full_len_now
    );
}

#[test]
fn idle_state_waits_for_ringing_strings_and_body_modes() {
    let mut model = Solver::new(192_000.0);
    assert!(model.is_idle());
    model.strings[0].awake = true;
    assert!(!model.is_idle(), "ringing string tail must keep the engine awake");
    model.strings[0].awake = false;
    assert!(model.is_idle());
    model.body.wake();
    assert!(!model.is_idle(), "awake body modes must keep the engine awake");
}

#[test]
fn manual_smoothing_scale_matches_the_performance_profile_solver_state() {
    let mut profile = Solver::new(192_000.0);
    profile.set_performance_profile(PerformanceStyle::DryIntimate);
    let mut manual = Solver::new(192_000.0);
    manual.set_smoothing_scale(PerformanceStyle::DryIntimate.tuning().smoothing_scale);
    assert_eq!(profile.smoothing_scale, manual.smoothing_scale);
    assert_eq!(profile.pos_alpha, manual.pos_alpha);
    assert_eq!(profile.pad_alpha, manual.pad_alpha);
    assert_eq!(profile.force_alpha, manual.force_alpha);
}

#[test]
fn reset_preserves_recorded_release_and_pizzicato_settings() {
    let mut model = Solver::new(192_000.0);
    model.set_release(0.5);
    model.set_pizzicato(true);
    model.reset();
    assert_eq!(model.last_release, 0.5);
    assert!(model.last_pizzicato);
}

#[test]
fn chord_roll_overflow_drops_instead_of_playing_out_of_order() {
    let mut model = Solver::new(192_000.0);
    model.set_chord_roll_ms(100.0);
    model.note_on(55, 0.8);
    model.note_on(57, 0.8);
    model.note_on(59, 0.8);
    model.note_on(60, 0.8);
    model.note_on(62, 0.8);
    model.note_on(64, 0.8);
    model.note_on(65, 0.8);
    model.note_on(67, 0.8);
    model.note_on(69, 0.8);
    assert_eq!(model.pending.iter().filter(|pending| pending.active).count(), 8);
    model.note_on(77, 0.8);
    assert!(
        model.strings.iter().all(|string| !string.note.active || string.note.key != 77),
        "overflowing rolled note started ahead of the pending notes"
    );
    assert_eq!(model.pending.iter().filter(|pending| pending.active).count(), 8);
}

#[test]
fn identified_chord_roll_overflow_is_rejected_without_a_retirement() {
    let mut model = Solver::new(192_000.0);
    model.set_chord_roll_ms(100.0);
    for serial in 1..=9u64 {
        let id = NoteId::from_parts(11, serial).expect("note id");
        model
            .note_on_instance(id, 55, 0.8, NoteExpressionState::NEUTRAL)
            .expect("the first nine notes fit: one starts and eight wait");
    }
    let rejected = NoteId::from_parts(11, 10).expect("note id");
    assert_eq!(model.note_on_instance(rejected, 57, 0.8, NoteExpressionState::NEUTRAL), Err(NoteEventError::Capacity));
    assert!(!model.lifetimes.contains(rejected), "rejected note stayed active");
    let mut drained = [None; 16];
    assert_eq!(model.drain_finished(&mut drained), 0, "rejected note was reported finished");
    assert_eq!(model.pending.iter().filter(|pending| pending.active).count(), 8);
}
