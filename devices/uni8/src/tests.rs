// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::params::PARAMS;
use crate::voice::unison_curve;
use suhina_device_api::{NoteEvent, conformance_test, controller};

conformance_test!(Uni8::with_rate);

const SR: f64 = 48_000.0;

fn set(device: &mut Uni8, id: &str, value: f64) {
    let index = INFO.param_index(id).expect("parameter id");
    device.set_param(index, value);
}

fn render(device: &mut Uni8, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    out
}

fn left(samples: &[f32]) -> Vec<f64> {
    samples.as_chunks::<2>().0.iter().map(|frame| f64::from(frame[0])).collect()
}

fn magnitude(signal: &[f64], hz: f64, sample_rate: f64) -> f64 {
    let n = signal.len();
    if n < 2 {
        return 0.0;
    }
    let (mut re, mut im) = (0.0, 0.0);
    let mut weight = 0.0;
    for (index, &sample) in signal.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * index as f64 / (n - 1) as f64).cos();
        let phase = std::f64::consts::TAU * hz * index as f64 / sample_rate;
        re += sample * w * phase.cos();
        im += sample * w * phase.sin();
        weight += w;
    }
    if weight <= 0.0 { 0.0 } else { 2.0 * re.hypot(im) / weight }
}

fn clean(device: &mut Uni8) {
    for (id, value) in [
        ("osc1_wave", 0.0),
        ("osc1_coarse", 0.0),
        ("osc1_fine", 0.0),
        ("osc1_pulse_width", 0.5),
        ("osc1_level", -6.0),
        ("osc2_level", -70.6),
        ("sub_level", -70.6),
        ("noise_level", -70.6),
        ("filter_mode", 0.0),
        ("filter_cutoff", 20_000.0),
        ("filter_resonance", 0.0),
        ("filter_key_track", 0.0),
        ("filter_env_amount", 0.0),
        ("filter_env_attack", 0.001),
        ("filter_env_decay", 0.1),
        ("filter_env_sustain", 1.0),
        ("filter_env_release", 0.05),
        ("amp_env_attack", 0.001),
        ("amp_env_decay", 0.1),
        ("amp_env_sustain", 1.0),
        ("amp_env_release", 0.05),
        ("lfo_pitch_amount", 0.0),
        ("lfo_filter_amount", 0.0),
        ("lfo_pwm_amount", 0.0),
        ("voice_mode", 0.0),
        ("legato", 0.0),
        ("unison_spread", 0.0),
        ("glide", 0.0),
        ("pitch_bend_range", 2.0),
        ("volume", 0.0),
        ("vel_to_amp", 0.0),
        ("vel_to_filter", 0.0),
        ("at_to_amp", 0.0),
        ("at_to_filter", 0.0),
    ] {
        set(device, id, value);
    }
    device.reset();
}

#[test]
fn default_patch_plays_and_releases() {
    let mut device = Uni8::new();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let out = render(&mut device, 4_800);
    let peak = out.iter().fold(0.0f32, |m, value| m.max(value.abs()));
    assert!(peak > 0.01 && peak <= 1.0, "peak {peak}");
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut device, 48_000);
    let end = tail.len().saturating_sub(4096);
    assert!(tail.iter().skip(end).all(|value| value.abs() < 1e-4), "note did not release");
    assert_eq!(active_voice_count(&device), 0);
}

#[test]
fn tuning_is_equal_tempered_at_a4() {
    let mut device = Uni8::new();
    clean(&mut device);
    device.event(NoteEvent::On { key: 69, velocity: 0.8 });
    let out = render(&mut device, 24_000);
    let tail = &left(&out)[4_000..];
    let a4 = magnitude(tail, 440.0, SR);
    let sharp = magnitude(tail, 466.16, SR);
    assert!(a4 > 0.05, "A4 magnitude {a4}");
    assert!(a4 > sharp * 10.0, "A4 {a4} vs sharp {sharp}");
}

#[test]
fn poly_uses_eight_voices_and_steals_the_oldest() {
    let mut device = Uni8::new();
    for key in 60..68u8 {
        device.event(NoteEvent::On { key, velocity: 0.8 });
    }
    assert_eq!(active_voice_count(&device), 8);
    assert!(device.voices.iter().any(|voice| voice.active && voice.key == 60));
    device.event(NoteEvent::On { key: 68, velocity: 0.8 });
    assert_eq!(active_voice_count(&device), 8, "no ninth voice is allocated");
    assert!(device.voices.iter().any(|voice| voice.active && voice.key == 68));
    assert!(!device.voices.iter().any(|voice| voice.active && voice.key == 60), "oldest note was stolen");
    for key in 61..68u8 {
        assert!(device.voices.iter().any(|voice| voice.active && voice.key == key), "key {key} kept");
    }
}

#[test]
fn unison_stacks_eight_voices_with_a_non_linear_spread_curve() {
    assert!((unison_curve(0.5) - 0.5f64.powf(1.4)).abs() < 1e-12);
    assert_eq!(unison_curve(0.0), 0.0);
    assert_eq!(unison_curve(1.0), 1.0);
    let (left_pan, left_detune, _) = unison_layout(0, 1.0);
    let (right_pan, right_detune, _) = unison_layout(UNISON_VOICES - 1, 1.0);
    assert!((left_pan + 1.0).abs() < 1e-6 && (right_pan - 1.0).abs() < 1e-6);
    assert!((left_detune + 30.0).abs() < 1e-9 && (right_detune - 30.0).abs() < 1e-9);
    for index in 0..UNISON_VOICES {
        assert_eq!(unison_layout(index, 0.0), (0.0, 0.0, 0.0), "zero spread collapses the stack");
    }
    let mut device = Uni8::new();
    set(&mut device, "voice_mode", 2.0);
    set(&mut device, "unison_spread", 0.5);
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(active_voice_count(&device), 8);
    assert!(device.voices.iter().all(|voice| voice.active && voice.key == 60));
    let pans: Vec<f32> = device.voices.iter().map(|voice| voice.pan).collect();
    let sum: f32 = pans.iter().sum();
    assert!(sum.abs() < 1e-5, "unison pans are symmetric: {sum}");
    let curve = unison_curve(0.5);
    let widest = pans.iter().fold(0.0f32, |m, pan| m.max(pan.abs()));
    assert!((widest - curve as f32).abs() < 1e-5, "widest pan {widest} follows the curve {curve}");
    assert!(pans.iter().all(|pan| pan.is_finite() && pan.abs() <= 1.0));
    assert!(device.voices.iter().all(|voice| voice.detune_cents.abs() <= 30.0 * curve + 1e-9));
}

#[test]
fn unison_gain_compensation_is_minus_eight_db_and_smoothed() {
    assert_eq!(UNISON_COMPENSATION_DB, -8.0);
    let expected = 10.0f64.powf(-8.0 / 20.0);
    assert!((mode_gain(0) - 1.0).abs() < 1e-12, "Poly is unity");
    assert!((mode_gain(1) - 1.0).abs() < 1e-12, "Mono is unity");
    assert!((mode_gain(2) - expected).abs() < 1e-12, "Unison is -8 dB");
    let mut device = Uni8::new();
    assert!((device.mode_gain.current() - 1.0).abs() < 1e-6);
    set(&mut device, "voice_mode", 2.0);
    assert!((device.mode_gain.target() - expected as f32).abs() < 1e-6);
    render(&mut device, 1);
    let first = device.mode_gain.current();
    assert!(first < 1.0 && first > expected as f32 + 0.01, "gain starts moving smoothly, not jumping: {first}");
    render(&mut device, 2_000);
    assert!((device.mode_gain.current() - expected as f32).abs() < 1e-6, "settles at -8 dB");
    for mode in [0.0, 1.0] {
        set(&mut device, "voice_mode", 2.0);
        render(&mut device, 2_000);
        assert!((device.mode_gain.current() - expected as f32).abs() < 1e-6);
        set(&mut device, "voice_mode", mode);
        render(&mut device, 1);
        let moving = device.mode_gain.current();
        assert!(moving > expected as f32 && moving < 1.0, "restores smoothly for mode {mode}: {moving}");
        render(&mut device, 2_000);
        assert!((device.mode_gain.current() - 1.0).abs() < 1e-6, "unity gain restored for mode {mode}");
    }
}

#[test]
fn mono_legato_retunes_without_retriggering_and_glides() {
    let mut device = Uni8::new();
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 1.0);
    set(&mut device, "amp_env_attack", 0.001);
    set(&mut device, "amp_env_decay", 0.01);
    set(&mut device, "amp_env_sustain", 0.7);
    set(&mut device, "amp_env_release", 0.05);
    set(&mut device, "glide", 0.05);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 2_000);
    assert_eq!(active_voice_count(&device), 1);
    assert_eq!(device.voices[0].key, 60);
    assert_eq!(device.voices[0].env_amp.stage(), suhina_dsp::envelope::AdsrStage::Sustain);
    device.event(NoteEvent::On { key: 67, velocity: 0.8 });
    assert_eq!(active_voice_count(&device), 1);
    assert_eq!(device.voices[0].key, 67);
    assert_eq!(
        device.voices[0].env_amp.stage(),
        suhina_dsp::envelope::AdsrStage::Sustain,
        "legato overlap does not retrigger the envelope"
    );
    render(&mut device, 1);
    let early = device.voices[0].pitch_now;
    assert!(early > 60.0 && early < 67.0, "glide starts between notes: {early}");
    render(&mut device, 4_000);
    assert!((device.voices[0].pitch_now - 67.0).abs() < 1e-3, "glide reaches the new pitch");
    device.event(NoteEvent::Off { key: 67, velocity: 0.0 });
    assert_eq!(device.voices[0].key, 60, "releasing the top note returns to the held note");
    assert_eq!(
        device.voices[0].env_amp.stage(),
        suhina_dsp::envelope::AdsrStage::Sustain,
        "returning to a held note keeps the envelope"
    );
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    render(&mut device, 12_000);
    assert_eq!(active_voice_count(&device), 0);
}

#[test]
fn sustain_pedal_holds_released_notes_until_lifted() {
    let mut device = Uni8::new();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 1_000);
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 1.0 });
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    render(&mut device, 4_000);
    assert_eq!(active_voice_count(&device), 1, "pedal holds the released voice");
    let held = render(&mut device, 2_000);
    assert!(held.iter().any(|sample| sample.abs() > 1e-3), "held voice is still audible");
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 0.0 });
    render(&mut device, 48_000);
    assert_eq!(active_voice_count(&device), 0, "lifting the pedal releases the voice");
}

#[test]
fn all_notes_off_releases_held_voices() {
    let mut device = Uni8::new();
    for key in [60u8, 64, 67] {
        device.event(NoteEvent::On { key, velocity: 0.8 });
    }
    render(&mut device, 2_000);
    assert_eq!(active_voice_count(&device), 3);
    device.event(NoteEvent::AllNotesOff);
    let tail = render(&mut device, 48_000);
    let end = tail.len().saturating_sub(4096);
    assert!(tail.iter().skip(end).all(|sample| sample.abs() < 1e-4));
    assert_eq!(active_voice_count(&device), 0);
    device.event(NoteEvent::Controller { number: 120, value: 1.0 });
    device.event(NoteEvent::Controller { number: 123, value: 1.0 });
    render(&mut device, 512);
    assert_eq!(active_voice_count(&device), 0);
}

#[test]
fn dsp_is_finite_and_bounded_under_extreme_settings() {
    let mut device = Uni8::new();
    for step in 0..24 {
        for (index, parameter) in PARAMS.iter().enumerate() {
            let value = match (step + index) % 4 {
                0 => parameter.min,
                1 => parameter.max,
                2 => parameter.default,
                _ => f64::NAN,
            };
            device.set_param(index, value);
        }
        device.event(NoteEvent::On { key: (step * 7 % 128) as u8, velocity: 1.0 });
        device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 1.0 });
        device.event(NoteEvent::PitchBend(-1.0));
        device.event(NoteEvent::Pressure(1.0));
        let mut out = vec![0.0f32; 2 * 512];
        device.process(&ProcessContext { tempo: 137.0, beat: step as f64, playing: true }, &mut out);
        for sample in &out {
            assert!(sample.is_finite(), "non-finite sample at step {step}");
            assert!(sample.abs() <= 1.000_001, "out of bounds at step {step}: {sample}");
        }
        device.event(NoteEvent::AllNotesOff);
    }
    for mode in 0..3 {
        let mut device = Uni8::new();
        set(&mut device, "voice_mode", f64::from(mode));
        set(&mut device, "unison_spread", 1.0);
        set(&mut device, "filter_resonance", 1.0);
        set(&mut device, "noise_level", 6.0);
        set(&mut device, "osc1_level", 6.0);
        set(&mut device, "osc2_level", 6.0);
        set(&mut device, "sub_level", 6.0);
        device.reset();
        device.event(NoteEvent::On { key: 48, velocity: 1.0 });
        let out = render(&mut device, 2_048);
        assert!(out.iter().all(|sample| sample.is_finite() && sample.abs() <= 1.000_001), "mode {mode}");
    }
}

#[test]
fn pitch_bend_moves_the_note() {
    let mut device = Uni8::new();
    clean(&mut device);
    device.event(NoteEvent::PitchBend(1.0));
    device.event(NoteEvent::On { key: 69, velocity: 0.8 });
    let out = render(&mut device, 24_000);
    let tail = &left(&out)[4_000..];
    let bent = magnitude(tail, 440.0 * 2.0f64.powf(2.0 / 12.0), SR);
    let straight = magnitude(tail, 440.0, SR);
    assert!(bent > straight * 5.0, "bent {bent} vs straight {straight}");
}

#[test]
fn lfo_wave_choice_changes_the_modulation() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "lfo_rate", 4.0);
    set(&mut device, "lfo_pitch_amount", 1.0);
    set(&mut device, "osc1_wave", 0.0);
    device.reset();
    set(&mut device, "lfo_wave", 0.0);
    device.event(NoteEvent::On { key: 57, velocity: 0.8 });
    let sine = render(&mut device, 12_000);
    let mut other = Uni8::new();
    clean(&mut other);
    set(&mut other, "lfo_rate", 4.0);
    set(&mut other, "lfo_pitch_amount", 1.0);
    set(&mut other, "lfo_wave", 3.0);
    other.reset();
    other.event(NoteEvent::On { key: 57, velocity: 0.8 });
    let square = render(&mut other, 12_000);
    let diff: f64 = sine.iter().zip(&square).map(|(a, b)| f64::from((a - b).abs())).sum();
    assert!(diff > 1.0, "LFO waveform changes the sound ({diff})");
}

#[test]
fn reused_inactive_voice_resets_the_filter_envelope() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "filter_env_attack", 0.001);
    set(&mut device, "filter_env_decay", 0.001);
    set(&mut device, "filter_env_sustain", 1.0);
    set(&mut device, "filter_env_release", 1.0);
    set(&mut device, "amp_env_attack", 0.001);
    set(&mut device, "amp_env_decay", 0.01);
    set(&mut device, "amp_env_sustain", 1.0);
    set(&mut device, "amp_env_release", 0.01);
    set(&mut device, "filter_env_amount", 1.0);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 300);
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    render(&mut device, 960);
    let slot = device.voices.iter().position(|voice| voice.key == 60).expect("voice slot");
    assert!(!device.voices[slot].active, "the amp envelope ended and the voice is inactive");
    assert!(device.voices[slot].env_filter.value() > 0.1, "the filter envelope is still releasing");
    device.event(NoteEvent::On { key: 67, velocity: 0.8 });
    let reused = device.voices.iter().find(|voice| voice.active && voice.key == 67).expect("new voice");
    assert_eq!(reused.env_filter.value(), 0.0, "a reused inactive voice starts from a zero filter envelope");
    assert_eq!(reused.env_filter.stage(), suhina_dsp::envelope::AdsrStage::Attack);
}

#[test]
fn mono_non_legato_reuses_a_releasing_voice() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 0.0);
    set(&mut device, "amp_env_attack", 0.001);
    set(&mut device, "amp_env_decay", 0.01);
    set(&mut device, "amp_env_sustain", 0.7);
    set(&mut device, "amp_env_release", 0.5);
    set(&mut device, "filter_env_release", 0.5);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 2_000);
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    render(&mut device, 2_000);
    assert_eq!(active_voice_count(&device), 1);
    let slot = device.voices.iter().position(|voice| voice.active && voice.key == 60).expect("releasing voice");
    let level = device.voices[slot].env_amp.value();
    assert!(level > 0.01, "the amp release tail is still sounding");
    device.event(NoteEvent::On { key: 67, velocity: 0.8 });
    assert_eq!(active_voice_count(&device), 1, "Mono reuses the releasing voice instead of allocating another");
    assert_eq!(device.voices[slot].key, 67);
    assert!(
        device.voices[slot].env_amp.value() >= level * 0.99,
        "the triggered envelope restarts from its current level"
    );
}

#[test]
fn glide_retrigger_starts_from_the_voice_current_pitch() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 0.0);
    set(&mut device, "glide", 0.2);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 1_000);
    device.event(NoteEvent::On { key: 67, velocity: 0.8 });
    render(&mut device, 4_800);
    let mid = device.voices.iter().find(|voice| voice.active && voice.key == 67).expect("gliding voice").pitch_now;
    assert!(mid > 60.5 && mid < 66.5, "the voice is mid-glide: {mid}");
    device.event(NoteEvent::On { key: 72, velocity: 0.8 });
    let voice = device.voices.iter().find(|voice| voice.active && voice.key == 72).expect("new voice");
    assert!((voice.pitch_now - mid).abs() < 1e-9, "glide continues from {mid} instead of jumping: {}", voice.pitch_now);

    let mut ensemble = Uni8::new();
    clean(&mut ensemble);
    set(&mut ensemble, "voice_mode", 2.0);
    set(&mut ensemble, "unison_spread", 0.0);
    set(&mut ensemble, "glide", 0.2);
    ensemble.reset();
    ensemble.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut ensemble, 1_000);
    ensemble.event(NoteEvent::On { key: 67, velocity: 0.8 });
    render(&mut ensemble, 4_800);
    let layer_pitch: Vec<f64> =
        ensemble.voices.iter().filter(|voice| voice.active && voice.key == 67).map(|voice| voice.pitch_now).collect();
    assert_eq!(layer_pitch.len(), 8);
    assert!(layer_pitch.iter().all(|pitch| *pitch > 60.5 && *pitch < 66.5));
    ensemble.event(NoteEvent::On { key: 72, velocity: 0.8 });
    for voice in ensemble.voices.iter().filter(|voice| voice.active && voice.key == 72) {
        assert!(
            layer_pitch.iter().any(|pitch| (voice.pitch_now - pitch).abs() < 1e-9),
            "a Unison layer keeps its current pitch as the new glide origin"
        );
    }
}

#[test]
fn mono_priority_return_glides_and_updates_the_glide_origin() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 0.0);
    set(&mut device, "glide", 0.05);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 1_000);
    device.event(NoteEvent::On { key: 67, velocity: 0.8 });
    render(&mut device, 4_000);
    let current = device.voices.iter().find(|voice| voice.active && voice.key == 67).expect("top voice");
    assert!((current.pitch_now - 67.0).abs() < 1e-6);
    device.event(NoteEvent::Off { key: 67, velocity: 0.0 });
    let returned = device.voices.iter().find(|voice| voice.active && voice.key == 60).expect("returned voice");
    assert!(returned.pitch_from > 60.0 && returned.pitch_from <= 67.0, "the return glides from the sounding pitch");
    assert_eq!(returned.pitch_target, 60.0);
    assert_eq!(device.last_pitch, Some(60.0), "the priority return updates the glide origin");
    render(&mut device, 1);
    let early = device.voices.iter().find(|voice| voice.active && voice.key == 60).expect("returned voice").pitch_now;
    assert!(early < 67.0 && early > 60.0, "the return glides instead of jumping: {early}");
    render(&mut device, 4_000);
    let settled = device.voices.iter().find(|voice| voice.active && voice.key == 60).expect("returned voice").pitch_now;
    assert!((settled - 60.0).abs() < 1e-6, "the return reaches the held note");
    device.event(NoteEvent::On { key: 72, velocity: 0.8 });
    let next = device.voices.iter().find(|voice| voice.active && voice.key == 72).expect("next voice");
    assert!(
        (next.pitch_from - 60.0).abs() < 1e-6 || (next.pitch_now - 60.0).abs() < 1e-6,
        "the next note starts from the held pitch 60, not the released 67"
    );
}

#[test]
fn synced_lfo_realigns_when_sync_or_division_changes() {
    let mut device = Uni8::new();
    set(&mut device, "lfo_sync", 0.0);
    set(&mut device, "lfo_rate", 5.0);
    set(&mut device, "lfo_synced_rate", 3.0);
    device.reset();
    let mut block = vec![0.0f32; 2 * 14_400];
    device.process(&ProcessContext { tempo: 120.0, beat: 0.0, playing: false }, &mut block);
    let beat = device.beat;
    assert!((beat - 0.6).abs() < 1e-9, "beat after 0.3 s at 120 BPM: {beat}");
    set(&mut device, "lfo_sync", 1.0);
    let mut empty: [f32; 0] = [];
    device.process(&ProcessContext { tempo: 120.0, beat, playing: true }, &mut empty);
    let expected = (beat / 0.5).rem_euclid(1.0);
    assert!(
        (device.lfo_phase - expected).abs() < 1e-9,
        "enabling Sync realigns the LFO phase: {} vs {expected}",
        device.lfo_phase
    );
    set(&mut device, "lfo_synced_rate", 2.0);
    device.process(&ProcessContext { tempo: 120.0, beat, playing: true }, &mut empty);
    let expected = beat.rem_euclid(1.0);
    assert!(
        (device.lfo_phase - expected).abs() < 1e-9,
        "changing division realigns the LFO phase: {} vs {expected}",
        device.lfo_phase
    );
}

#[test]
fn continuous_patch_controls_ramp_instead_of_stepping() {
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "amp_env_attack", 0.001);
    set(&mut device, "amp_env_decay", 0.01);
    set(&mut device, "amp_env_sustain", 1.0);
    set(&mut device, "amp_env_release", 0.05);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 2_000);
    set(&mut device, "amp_env_sustain", 0.0);
    assert!(device.smooth.amp_env_sustain.current() > 0.9);
    let start = render(&mut device, 1);
    let early_peak = start.iter().fold(0.0f32, |peak, value| peak.max(value.abs()));
    assert!(early_peak > 0.001, "the sustain change has not stepped the output to zero in one sample");
    assert!(device.smooth.amp_env_sustain.current() < 1.0 && device.smooth.amp_env_sustain.current() > 0.9);
    render(&mut device, 300);
    assert_eq!(device.smooth.amp_env_sustain.current(), 0.0);
    let silence = render(&mut device, 600);
    let late_peak = silence.iter().fold(0.0f32, |peak, value| peak.max(value.abs()));
    assert!(late_peak < 1e-4, "the output is silent once the sustain ramp settles: {late_peak}");

    device.event(NoteEvent::PitchBend(1.0));
    render(&mut device, 300);
    set(&mut device, "pitch_bend_range", 12.0);
    assert_eq!(device.smooth.pitch_bend_range.current(), 2.0);
    render(&mut device, 1);
    let partial = device.smooth.pitch_bend_range.current();
    assert!(partial > 2.0 && partial < 12.0, "the pitch-bend range ramps: {partial}");
    render(&mut device, 300);
    assert!((device.smooth.pitch_bend_range.current() - 12.0).abs() < 1e-4);
}

#[test]
fn unison_spread_updates_held_unison_voices_smoothly() {
    let mut device = Uni8::new();
    set(&mut device, "voice_mode", 2.0);
    set(&mut device, "unison_spread", 0.0);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    render(&mut device, 1);
    assert!(
        device
            .voices
            .iter()
            .all(|voice| voice.active && voice.key == 60 && voice.pan.abs() < 1e-6 && voice.detune_cents.abs() < 1e-6)
    );
    set(&mut device, "unison_spread", 1.0);
    assert_eq!(device.smooth.unison_spread.current(), 0.0);
    render(&mut device, 1);
    let early = device.voices.iter().map(|voice| voice.pan.abs()).fold(0.0f32, f32::max);
    assert!(early > 0.0 && early < 0.99, "spread ramps onto the held stack: {early}");
    render(&mut device, 300);
    let widest = device.voices.iter().map(|voice| voice.pan.abs()).fold(0.0f32, f32::max);
    assert!((widest - 1.0).abs() < 1e-4, "the held stack reaches full spread: {widest}");
    let max_detune = device.voices.iter().map(|voice| voice.detune_cents.abs()).fold(0.0f64, f64::max);
    assert!((max_detune - 30.0).abs() < 1e-3, "the held stack reaches full detune: {max_detune}");
}

#[test]
fn reapplying_unchanged_sync_settings_does_not_reset_synced_lfo_cycles() {
    fn configure() -> Uni8 {
        let mut device = Uni8::new();
        clean(&mut device);
        set(&mut device, "filter_cutoff", 1_000.0);
        set(&mut device, "lfo_sync", 1.0);
        set(&mut device, "lfo_wave", 4.0);
        set(&mut device, "lfo_synced_rate", 3.0);
        set(&mut device, "lfo_filter_amount", 1.0);
        device.reset();
        device.event(NoteEvent::On { key: 60, velocity: 0.8 });
        device
    }
    fn render_playing(device: &mut Uni8, start_frame: usize, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        let mut done = 0;
        while done < frames {
            let block = (frames - done).min(512);
            let beat = (start_frame + done) as f64 / SR * (120.0 / 60.0);
            device
                .process(&ProcessContext { tempo: 120.0, beat, playing: true }, &mut out[done * 2..(done + block) * 2]);
            done += block;
        }
        out
    }
    let mut uninterrupted = configure();
    let mut reapplied = configure();
    let split = 31_200;
    let total = 62_400;
    let mut expected = render_playing(&mut uninterrupted, 0, split);
    let mut actual = render_playing(&mut reapplied, 0, split);
    set(&mut reapplied, "lfo_sync", 1.0);
    set(&mut reapplied, "lfo_synced_rate", 3.0);
    expected.extend(render_playing(&mut uninterrupted, split, total - split));
    actual.extend(render_playing(&mut reapplied, split, total - split));
    assert_eq!(actual, expected, "reapplying unchanged sync settings keeps the synced LFO cycles");
}

#[test]
fn velocity_changes_on_reused_voices_ramp_instead_of_stepping() {
    let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |peak, value| peak.max(value.abs()));
    let mut device = Uni8::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 0.0);
    set(&mut device, "amp_env_attack", 0.001);
    set(&mut device, "amp_env_decay", 0.01);
    set(&mut device, "amp_env_sustain", 1.0);
    set(&mut device, "amp_env_release", 0.5);
    set(&mut device, "vel_to_amp", 1.0);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 1.0 });
    render(&mut device, 2_000);
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut device, 2_000);
    let before = peak(&tail);
    assert!(before > 0.05, "the release tail is sounding: {before}");
    device.event(NoteEvent::On { key: 60, velocity: 0.01 });
    let first = render(&mut device, 1);
    let after = peak(&first);
    assert!(
        after > before * 0.2,
        "a same-key retrigger ramps velocity instead of stepping 100x lower: before {before}, after {after}"
    );
    render(&mut device, 300);
    let settled = render(&mut device, 512);
    let settled_peak = peak(&settled);
    assert!(
        settled_peak < before * 0.05,
        "the lower velocity applies after the ramp: before {before}, settled {settled_peak}"
    );

    let mut legato = Uni8::new();
    clean(&mut legato);
    set(&mut legato, "voice_mode", 1.0);
    set(&mut legato, "legato", 1.0);
    set(&mut legato, "amp_env_attack", 0.001);
    set(&mut legato, "amp_env_decay", 0.01);
    set(&mut legato, "amp_env_sustain", 1.0);
    set(&mut legato, "vel_to_amp", 1.0);
    legato.reset();
    legato.event(NoteEvent::On { key: 60, velocity: 1.0 });
    render(&mut legato, 2_000);
    let held = render(&mut legato, 64);
    let before = peak(&held);
    assert!(before > 0.05, "the legato note is sounding: {before}");
    legato.event(NoteEvent::On { key: 67, velocity: 0.01 });
    let first = render(&mut legato, 1);
    let after = peak(&first);
    assert!(
        after > before * 0.2,
        "a legato retune ramps velocity instead of stepping 100x lower: before {before}, after {after}"
    );
}
