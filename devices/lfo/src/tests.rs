// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::test_signal;

use super::*;

const SR: f64 = 48_000.0;

fn device(settings: &[(usize, f64)]) -> LfoDevice {
    let mut device = LfoDevice::new();
    for &(index, value) in settings {
        device.set_param(index, value);
    }
    device.reset();
    device
}

fn playing(beat: f64) -> ProcessContext {
    ProcessContext { tempo: 120.0, beat, playing: true }
}

fn run(device: &mut LfoDevice, context: &ProcessContext, frames: usize) {
    let mut buffer = vec![0.0; frames * 2];
    device.process(context, &mut buffer);
}

suhina_device_api::conformance_test!(LfoDevice::with_rate);

#[test]
fn readouts_track_cycles_rate_elapsed_and_playing() {
    let mut free = device(&[(param::SYNC, 0.0), (param::RATE, 2.0)]);
    assert_eq!(free.readouts().expect("readouts")[READOUT_PLAYING], 0.0);
    // A quarter second at 2 Hz advances half a cycle.
    run(&mut free, &playing(0.0), SR as usize / 4);
    let values = free.readouts().expect("readouts");
    assert!((values[READOUT_CYCLES] - 0.5).abs() < 0.01, "{}", values[READOUT_CYCLES]);
    assert_eq!(values[READOUT_RATE], 2.0);
    assert!((values[READOUT_ELAPSED] - 0.25).abs() < 0.01, "{}", values[READOUT_ELAPSED]);
    assert_eq!(values[READOUT_PLAYING], 1.0);
    // A tempo-synced LFO reports its cycles per second from the tempo.
    let mut synced = device(&[(param::SYNC, 1.0), (param::TIME, DEFAULT_LFO_TIME as f64)]);
    synced.process(&ProcessContext { tempo: 120.0, beat: 0.0, playing: true }, &mut [0.0; 2]);
    assert_eq!(synced.readouts().expect("readouts")[READOUT_RATE], 2.0);
    // Stopped, it holds its position and reports that it is not playing.
    let held = free.readouts().expect("readouts")[READOUT_CYCLES];
    run(&mut free, &ProcessContext { beat: 9.0, playing: false, ..playing(0.0) }, 480);
    let stopped = free.readouts().expect("readouts");
    assert_eq!(stopped[READOUT_CYCLES], held);
    assert_eq!(stopped[READOUT_PLAYING], 0.0);
}

/// Resetting a synced LFO restores its default readout rate (120 BPM) instead of keeping the
/// tempo of the block it last processed.
#[test]
fn reset_restores_the_default_tempo_for_synced_rate_readouts() {
    let mut synced = device(&[(param::SYNC, 1.0), (param::TIME, DEFAULT_LFO_TIME as f64)]);
    synced.process(&ProcessContext { tempo: 240.0, beat: 0.0, playing: true }, &mut [0.0; 2]);
    assert_eq!(synced.readouts().expect("readouts")[READOUT_RATE], 4.0);
    synced.reset();
    assert_eq!(synced.readouts().expect("readouts")[READOUT_RATE], 2.0);
}

#[test]
fn audio_passes_through_unchanged() {
    let input = test_signal(4_096);
    let mut output = input.clone();
    device(&[]).process(&playing(0.0), &mut output);
    assert_eq!(input, output);
}

#[test]
fn synced_sine_follows_the_song_position() {
    let mut device = device(&[(param::SYNC, 1.0), (param::TIME, DEFAULT_LFO_TIME as f64)]);
    // Beat 0.25 is a quarter of a cycle: the sine is at the top of its 0..1 output.
    device.process(&playing(0.25), &mut [0.0; 2]);
    let values = device.readouts().expect("readouts");
    assert!(values[READOUT_VALUE] > 0.99, "{}", values[READOUT_VALUE]);
    assert!((values[READOUT_PHASE] - 0.25).abs() < 0.01, "{}", values[READOUT_PHASE]);
    assert_eq!(values[READOUT_GATE], 1.0);
    // Beat 0.75 is the bottom.
    device.process(&playing(0.75), &mut [0.0; 2]);
    let values = device.readouts().expect("readouts");
    assert!(values[READOUT_VALUE] < 0.01, "{}", values[READOUT_VALUE]);
}

#[test]
fn free_rate_advances_while_playing_and_holds_when_stopped() {
    let mut device = device(&[(param::RATE, 2.0)]);
    let before = device.readouts().expect("readouts")[READOUT_PHASE];
    // 2 Hz for half a second is one whole cycle.
    run(&mut device, &playing(0.0), SR as usize / 2);
    let after = device.readouts().expect("readouts")[READOUT_PHASE];
    let wrapped = (after - before).rem_euclid(1.0);
    assert!(wrapped < 0.01 || wrapped > 0.99, "{before} {after}");
    let held = device.readouts().expect("readouts");
    run(&mut device, &ProcessContext { beat: 4.0, playing: false, ..playing(0.0) }, 4_800);
    let stopped = device.readouts().expect("readouts");
    assert_eq!(&stopped[..=READOUT_ELAPSED], &held[..=READOUT_ELAPSED]);
    assert_eq!(stopped[READOUT_PLAYING], 0.0);
}

#[test]
fn depth_offset_phase_and_waveform_shape_the_output() {
    let stopped = device(&[(param::WAVE, 2.0), (param::DEPTH, 0.5), (param::OFFSET, -0.5), (param::PHASE, 0.25)]);
    let values = stopped.readouts().expect("readouts");
    // Square at phase 0.25 is high: 0.5 + 0.5 * (-0.5 + 0.5) = 0.5.
    assert!((values[READOUT_VALUE] - 0.5).abs() < 1e-6, "{}", values[READOUT_VALUE]);
    let mut shifted = device(&[(param::WAVE, 2.0), (param::PHASE, 0.75)]);
    shifted.process(&playing(0.0), &mut [0.0; 2]);
    // Square at phase 0.75 is low: output 0.
    assert!(shifted.readouts().expect("readouts")[READOUT_VALUE] < 1e-3);
}

#[test]
fn delay_and_attack_fade_the_swing_in() {
    let mut device = device(&[(param::SYNC, 1.0), (param::DELAY, 1.0), (param::ATTACK, 1.0), (param::PHASE, 0.25)]);
    run(&mut device, &playing(0.0), SR as usize); // 1 s: still in the delay
    assert!(device.readouts().expect("readouts")[READOUT_GATE] < 0.01);
    let mut half = self::device(&[(param::DELAY, 1.0), (param::ATTACK, 1.0)]);
    run(&mut half, &playing(0.0), SR as usize * 3 / 2); // 1.5 s: half-way through the attack
    let gate = half.readouts().expect("readouts")[READOUT_GATE];
    assert!((gate - 0.5).abs() < 0.02, "{gate}");
}

#[test]
fn random_waveforms_stay_in_range() {
    for wave in [5.0, 6.0] {
        let mut device = device(&[(param::WAVE, wave), (param::RATE, 10.0)]);
        let mut buffer = vec![0.0; 4_800];
        for block in 0..10 {
            device.process(&playing(block as f64), &mut buffer);
            let value = device.readouts().expect("readouts")[READOUT_VALUE];
            assert!((0.0..=1.0).contains(&value), "{wave} {block}: {value}");
        }
    }
}

#[test]
fn hold_freezes_and_retrigger_jumps_the_phase() {
    let mut device = device(&[(param::SYNC, 1.0), (param::PHASE, 0.25), (param::DEPTH, 1.0)]);
    device.process(&playing(0.5), &mut [0.0; 2]);
    let held = device.readouts().expect("readouts")[READOUT_VALUE];
    device.set_param(param::HOLD, 1.0);
    device.process(&playing(1.0), &mut [0.0; 2]);
    assert_eq!(device.readouts().expect("readouts")[READOUT_VALUE], held);
    device.set_param(param::HOLD, 0.0);
    device.set_param(param::RETRIGGER, 1.0);
    device.process(&playing(2.0), &mut [0.0; 2]);
    let values = device.readouts().expect("readouts");
    assert!((values[READOUT_PHASE] - 0.25).abs() < 0.01, "retrigger jumps to phase: {}", values[READOUT_PHASE]);
    device.set_param(param::RETRIGGER, 0.0);
}

#[test]
fn scope_samples_move_scroll_and_flatline_under_hold() {
    let mut device = device(&[(param::RATE, 2.0), (param::DEPTH, 1.0), (param::SMOOTH, 0.0), (param::JITTER, 0.0)]);
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    let mut block = vec![0.0f32; 4_800 * 2]; // 0.1 s at 48 kHz: 30 ticks at 300 Hz
    device.process(&playing(0.0), &mut block);
    let n = device.take_scope(&mut out);
    assert!(n >= 10, "{n} ticks in a 0.1 s block");
    assert!(out[..n].windows(2).any(|w| w[0] != w[1]), "moving LFO scope: {:?}", &out[..n]);
    // Hold flatlines newly appended samples at the held value.
    device.set_param(param::HOLD, 1.0);
    device.process(&playing(0.0), &mut block);
    let n = device.take_scope(&mut out);
    assert!(n > 0);
    assert!(out[..n].iter().all(|&v| (v - out[0]).abs() < 1e-5), "hold: {:?}", &out[..n]);
    // Retrigger can step the trace discontinuously.
    device.set_param(param::HOLD, 0.0);
    device.set_param(param::RETRIGGER, 1.0);
    device.process(&playing(0.0), &mut block);
    let n = device.take_scope(&mut out);
    assert!(n > 0);
    device.set_param(param::RETRIGGER, 0.0);
}

#[test]
fn stopped_scope_scrolls_live_and_hold_freezes_only_while_active() {
    let mut device = device(&[(param::SYNC, 0.0), (param::WAVE, 0.0), (param::RATE, 1.0), (param::DEPTH, 1.0)]);
    let stopped = ProcessContext { tempo: 120.0, beat: 0.0, playing: false };
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    let mut block = vec![0.0f32; 4_800 * 2]; // 0.1 s: 30 ticks at 300 Hz
    let mut history = Vec::new();
    let mut blocks = Vec::new();
    for _ in 0..12 {
        device.process(&stopped, &mut block);
        let n = device.take_scope(&mut out);
        assert!(n >= 10, "{n} live ticks while stopped");
        blocks.push(out[..n].to_vec());
        history.extend_from_slice(&out[..n]);
    }
    let lo = history.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = history.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.8, "the stopped sine scope paints a full swing: {lo}..{hi}");
    let mid = history.len() / 2;
    assert_ne!(&history[..mid], &history[mid..mid * 2], "consecutive stopped frames produce different buffer contents");
    assert!(blocks.windows(2).all(|w| w[0] != w[1]), "every stopped 0.1 s frame advances the wave");
    // Hold freezes only while active.
    let held = history.last().copied().unwrap_or(0.5);
    device.set_param(param::HOLD, 1.0);
    device.process(&stopped, &mut block);
    let n = device.take_scope(&mut out);
    assert!(n >= 10);
    assert!(out[..n].iter().all(|&v| (v - out[0]).abs() < 1e-5), "hold flatlines: {:?}", &out[..n]);
    assert!((out[0] - held).abs() < 0.1, "held near the frozen level: {} vs {held}", out[0]);
    device.set_param(param::HOLD, 0.0);
    device.process(&stopped, &mut block);
    let n = device.take_scope(&mut out);
    assert!(out[..n].windows(2).any(|w| (w[0] - w[1]).abs() > 1e-3), "releasing hold resumes the live wave");
    // Synced mode has a nonzero cycle rate too while stopped.
    let mut synced = self::device(&[(param::SYNC, 1.0), (param::TIME, DEFAULT_LFO_TIME as f64), (param::DEPTH, 1.0)]);
    let mut synced_history = Vec::new();
    for _ in 0..12 {
        synced.process(&stopped, &mut block);
        let n = synced.take_scope(&mut out);
        synced_history.extend_from_slice(&out[..n]);
    }
    let lo = synced_history.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = synced_history.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(hi - lo > 0.8, "synced stopped scope advances too: {lo}..{hi}");
}

#[test]
fn stopped_scope_follows_phase_and_retrigger_changes() {
    let stopped = ProcessContext { tempo: 120.0, beat: 0.0, playing: false };
    let mut device =
        device(&[(param::WAVE, 0.0), (param::SYNC, 0.0), (param::RATE, 1.0), (param::DEPTH, 1.0), (param::PHASE, 0.0)]);
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    device.process(&stopped, &mut vec![0.0; 480 * 2]);
    let _ = device.take_scope(&mut out);
    device.set_param(param::PHASE, 0.25);
    device.process(&stopped, &mut vec![0.0; 480 * 2]);
    let n = device.take_scope(&mut out);
    assert!(n > 0);
    assert!(out[0] > 0.95, "phase edit shifts stopped scope: {}", out[0]);
    // Let the stopped display run away from the phase, then retrigger it back.
    device.process(&stopped, &mut vec![0.0; 4800 * 2]);
    let _ = device.take_scope(&mut out);
    device.set_param(param::RETRIGGER, 1.0);
    device.process(&stopped, &mut vec![0.0; 480 * 2]);
    let n = device.take_scope(&mut out);
    assert!(n > 0);
    assert!(out[0] > 0.95, "retrigger jumps stopped scope back to phase: {}", out[0]);
}

#[test]
fn saved_hold_and_zero_length_blocks_keep_the_first_value() {
    let stopped = ProcessContext { tempo: 120.0, beat: 0.0, playing: false };
    let mut held = device(&[(param::SYNC, 1.0), (param::PHASE, 0.25), (param::DEPTH, 1.0), (param::HOLD, 1.0)]);
    let values = held.readouts().expect("readouts");
    assert!((values[READOUT_VALUE] - 1.0).abs() < 1e-5, "{}", values[READOUT_VALUE]);
    assert!((values[READOUT_GATE] - 1.0).abs() < 1e-5, "{}", values[READOUT_GATE]);
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    held.process(&stopped, &mut vec![0.0; 480 * 2]);
    let n = held.take_scope(&mut out);
    assert!(n > 0 && out[..n].iter().all(|&v| (v - 1.0).abs() < 1e-4), "stopped Hold holds: {:?}", &out[..n]);
    held.process(&playing(0.5), &mut []);
    let after = held.readouts().expect("readouts");
    assert!((after[READOUT_VALUE] - 1.0).abs() < 1e-5, "a zero-length block keeps the output");
}

/// A block with more ticks than `MAX_SCOPE_BATCH` keeps the newest samples and leaves the
/// sampling clock in step for the next block.
#[test]
fn scope_batch_over_flow_keeps_the_newest_samples_and_the_clock() {
    let mut device = device(&[(param::WAVE, 2.0), (param::SYNC, 0.0), (param::RATE, 1.0), (param::DEPTH, 1.0)]);
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    let mut block = vec![0.0f32; 48_000 * 2]; // 1 s at 48 kHz: 300 ticks
    device.process(&playing(0.0), &mut block);
    let n = device.take_scope(&mut out);
    assert_eq!(n, MAX_SCOPE_BATCH, "a full batch is kept");
    assert!(
        out[..n].iter().all(|&value| value < 0.01),
        "the newest ticks (the low half of the square) are kept: {:?}",
        &out[..n]
    );
    assert!(device.scope_clock.abs() < 1e-6, "the clock ends the block in step: {}", device.scope_clock);
    let mut small = vec![0.0f32; 4_800 * 2]; // 0.1 s: 30 ticks at 300 Hz
    device.process(&playing(0.0), &mut small);
    let n = device.take_scope(&mut out);
    assert_eq!(n, 30, "the clock keeps advancing after an overflowed block");
}

/// The scope tick stays above the Nyquist frequency of the fastest synced rate (1/32 at
/// 999 BPM), and samples at 300 Hz across that rate's cycles.
#[test]
fn synced_scope_sampling_stays_above_the_fastest_rate_nyquist() {
    let fastest = 999.0 / 60.0 / lfo_time_beats(15.0);
    assert!(SCOPE_SAMPLE_HZ > 2.0 * fastest, "{SCOPE_SAMPLE_HZ} Hz against fastest {fastest} Hz");
    let mut device = device(&[(param::SYNC, 1.0), (param::TIME, 15.0), (param::WAVE, 2.0), (param::DEPTH, 1.0)]);
    let mut out = [0.0f32; MAX_SCOPE_BATCH];
    let mut block = vec![0.0f32; 2_400 * 2]; // 0.05 s at 48 kHz: 15 ticks at 300 Hz
    let context = ProcessContext { tempo: 999.0, beat: 0.0, playing: true };
    device.process(&context, &mut block);
    let n = device.take_scope(&mut out);
    assert_eq!(n, 15, "0.05 s at 300 Hz gives 15 samples");
    assert!(
        out[..n].iter().any(|&v| v > 0.99) && out[..n].iter().any(|&v| v < 0.01),
        "the fastest synced square shows both lobes: {:?}",
        &out[..n]
    );
}

/// A synced Retrigger pressed while stopped and consumed at playback start keeps its phase
/// through the first block instead of being cleared by the playback-start reset.
#[test]
fn synced_retrigger_at_playback_start_keeps_its_phase() {
    let mut device = device(&[
        (param::SYNC, 1.0),
        (param::TIME, DEFAULT_LFO_TIME as f64),
        (param::PHASE, 0.25),
        (param::DEPTH, 1.0),
    ]);
    device.set_param(param::RETRIGGER, 1.0);
    let context = ProcessContext { tempo: 120.0, beat: 2.6, playing: true };
    device.process(&context, &mut [0.0f32; 2 * 2]);
    let values = device.readouts().expect("readouts");
    assert!(
        (values[READOUT_PHASE] - 0.25).abs() < 0.01,
        "retrigger at playback start lands at phase 0.25: {}",
        values[READOUT_PHASE]
    );
    assert!(values[READOUT_VALUE] > 0.99, "and plays the top of the sine: {}", values[READOUT_VALUE]);
}
