// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::conformance_test;

conformance_test!(DrumSynth::with_rate);

const SR: f64 = 48_000.0;

fn set(device: &mut DrumSynth, id: &str, value: f64) -> f64 {
    let index = INFO.param_index(id).expect("parameter id");
    device.set_param(index, value);
    device.param(index).expect("parameter value")
}

fn voice_device(kind: VoiceKind) -> DrumSynth {
    let mut device = DrumSynth::new();
    set(&mut device, "voice", kind.index() as f64);
    device.reset();
    device
}

fn trigger(device: &mut DrumSynth, key: u8, velocity: f32) {
    device.event(NoteEvent::On { key, velocity });
}

fn render(device: &mut DrumSynth, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    out
}

fn play(kind: VoiceKind, settings: &[(&str, f64)], frames: usize, velocity: f32) -> Vec<f32> {
    let mut device = voice_device(kind);
    for &(id, value) in settings {
        set(&mut device, id, value);
    }
    device.reset();
    trigger(&mut device, 60, velocity);
    render(&mut device, frames)
}

fn left(samples: &[f32]) -> Vec<f64> {
    samples.as_chunks::<2>().0.iter().map(|frame| f64::from(frame[0])).collect()
}

fn peak(samples: &[f32]) -> f64 {
    samples.iter().map(|s| f64::from(s.abs())).fold(0.0, f64::max)
}

fn rms_slice(signal: &[f64]) -> f64 {
    if signal.is_empty() {
        return 0.0;
    }
    (signal.iter().map(|s| s * s).sum::<f64>() / signal.len() as f64).sqrt()
}

fn rms(signal: &[f32]) -> f64 {
    rms_slice(&left(signal))
}

fn rms_frames(signal: &[f64], from: usize, to: usize) -> f64 {
    let to = to.min(signal.len());
    if from >= to {
        return 0.0;
    }
    rms_slice(&signal[from..to])
}

fn worst_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn zero_crossing_hz(signal: &[f64], sample_rate: f64) -> f64 {
    let crossings = signal.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
    crossings as f64 * sample_rate / signal.len() as f64 / 2.0
}

/// A Hann-windowed DFT magnitude at `hz`, normalized to a sine's amplitude.
fn magnitude(signal: &[f64], hz: f64, sample_rate: f64) -> f64 {
    let n = signal.len();
    if n < 2 {
        return 0.0;
    }
    let (mut re, mut im, mut weight) = (0.0, 0.0, 0.0);
    for (i, &sample) in signal.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos();
        let phase = std::f64::consts::TAU * hz * i as f64 / sample_rate;
        re += sample * w * phase.cos();
        im += sample * w * phase.sin();
        weight += w;
    }
    if weight <= 0.0 { 0.0 } else { 2.0 * re.hypot(im) / weight }
}

/// High-frequency content as a fraction of the signal: the RMS of the first difference over the
/// RMS of the signal.
fn brightness(signal: &[f64]) -> f64 {
    let energy = rms_slice(signal);
    if energy <= 1e-12 || signal.len() < 2 {
        return 0.0;
    }
    let difference = (1..signal.len()).map(|i| signal[i] - signal[i - 1]).collect::<Vec<_>>();
    rms_slice(&difference) / energy
}

fn main_decay(kind: VoiceKind) -> (&'static str, f64, f64) {
    match kind {
        VoiceKind::Kick => ("kick_decay", 0.02, 2.0),
        VoiceKind::Snare => ("snare_noise_decay", 0.01, 1.0),
        VoiceKind::HiHat => ("hihat_decay", 0.005, 2.0),
        VoiceKind::Clap => ("clap_tail", 0.02, 1.0),
        VoiceKind::Tom => ("tom_decay", 0.03, 2.0),
        VoiceKind::Cymbal => ("cymbal_decay", 0.1, 8.0),
    }
}

#[test]
fn every_voice_plays_and_decays_to_silence() {
    for kind in VoiceKind::ALL {
        let out = play(kind, &[], 6 * SR as usize, 1.0);
        assert!(out.iter().all(|s| s.is_finite()), "{kind:?}: non-finite output");
        let level = peak(&out);
        assert!(level > 0.05 && level < 4.0, "{kind:?}: peak {level}");
        for frame in out.as_chunks::<2>().0 {
            assert_eq!(frame[0], frame[1], "{kind:?}: centered mono output");
        }
        let tail = &out[out.len() - 4_800 * 2..];
        assert!(peak(tail) == 0.0, "{kind:?}: still sounding after 6 s (peak {})", peak(tail));
    }
}

#[test]
fn a_new_note_restarts_the_single_voice_and_any_key_plays_it() {
    for kind in VoiceKind::ALL {
        let mut device = voice_device(kind);
        trigger(&mut device, 60, 0.8);
        let _ = render(&mut device, 2_400);
        assert!(rms(&render(&mut device, 64)) > 1e-5, "{kind:?}: the first hit should still sound");
        // Play the same second hit on another key: it restarts the voice from its first sample.
        trigger(&mut device, 72, 0.8);
        let restarted = render(&mut device, 1_024);
        let fresh = play(kind, &[], 1_024, 0.8);
        let difference = worst_difference(&restarted, &fresh);
        assert!(difference <= 1e-6, "{kind:?}: a new note restarts the voice (diff {difference})");
    }
}

#[test]
fn velocity_scales_the_hit_and_invalid_notes_are_ignored() {
    for kind in VoiceKind::ALL {
        let full = play(kind, &[], 2_400, 1.0);
        let half = play(kind, &[], 2_400, 0.5);
        let ratio = rms(&half) / rms(&full);
        assert!((ratio - 0.5).abs() < 1e-4, "{kind:?}: half velocity ratio {ratio}");
        for (frame, (a, b)) in full.as_chunks::<2>().0.iter().zip(half.as_chunks::<2>().0).enumerate() {
            assert!((b[0] - 0.5 * a[0]).abs() < 1e-5, "{kind:?} frame {frame}: {} vs {}", b[0], 0.5 * a[0]);
        }
        for (velocity, key) in [(0.0f32, 60u8), (-0.5, 60), (f32::NAN, 60), (f32::INFINITY, 60), (1.0, 200)] {
            let mut device = voice_device(kind);
            trigger(&mut device, key, velocity);
            let out = render(&mut device, 1_024);
            assert_eq!(peak(&out), 0.0, "{kind:?}: velocity {velocity}, key {key} must be silent");
        }
        let clamped = play(kind, &[], 1_024, 5.0);
        let one = play(kind, &[], 1_024, 1.0);
        assert_eq!(worst_difference(&clamped, &one), 0.0, "{kind:?}: velocity clamps to 1");
    }
}

#[test]
fn note_off_is_ignored_and_all_notes_off_fades_the_one_shot_out() {
    let mut a = voice_device(VoiceKind::Cymbal);
    let mut b = voice_device(VoiceKind::Cymbal);
    set(&mut a, "cymbal_decay", 2.0);
    set(&mut b, "cymbal_decay", 2.0);
    trigger(&mut a, 60, 0.9);
    trigger(&mut b, 60, 0.9);
    let _ = render(&mut a, 4_800);
    let _ = render(&mut b, 4_800);
    a.event(NoteEvent::Off { key: 60, velocity: 0.5 });
    let after_a = render(&mut a, 2_400);
    let after_b = render(&mut b, 2_400);
    assert_eq!(worst_difference(&after_a, &after_b), 0.0, "a note-off does not stop a one-shot");
    assert!(rms(&after_a) > 1e-4);

    let mut device = voice_device(VoiceKind::Kick);
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 2_400);
    device.event(NoteEvent::AllNotesOff);
    let faded = render(&mut device, 480);
    assert!(faded.as_chunks::<2>().0[0][0] != 0.0, "the fade starts from the sounding level");
    let fade_frames = Smoother::ramp_frames(CHOKE_FADE_SECONDS, SR) as usize;
    assert!(peak(&faded[(fade_frames + 1) * 2..]) == 0.0, "silent after the 2 ms fade (frame {fade_frames})");

    // Controller 123 (All Notes Off) does the same, and a new note plays afterwards.
    let mut device = voice_device(VoiceKind::Tom);
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 1_200);
    device.event(NoteEvent::Controller { number: 123, value: 1.0 });
    let faded = render(&mut device, 480);
    assert!(peak(faded.as_chunks::<2>().0[fade_frames + 1..].as_flattened()) == 0.0);
    trigger(&mut device, 60, 1.0);
    assert!(rms(&render(&mut device, 512)) > 1e-4, "a note plays after all-notes-off");

    // Controller 120 (All Sound Off) fades a hit too.
    let mut device = voice_device(VoiceKind::Cymbal);
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 1_200);
    device.event(NoteEvent::Controller { number: 120, value: 1.0 });
    let faded = render(&mut device, 480);
    assert!(peak(faded.as_chunks::<2>().0[fade_frames + 1..].as_flattened()) == 0.0);
}

#[test]
fn the_choke_group_is_reported_only_for_the_hi_hat_and_clamps() {
    let mut device = voice_device(VoiceKind::Kick);
    set(&mut device, "hihat_choke", 4.0);
    assert_eq!(device.choke_group(), 0, "the Kick voice is not in a choke group");
    for kind in VoiceKind::ALL.into_iter().filter(|kind| *kind != VoiceKind::HiHat) {
        set(&mut device, "voice", kind.index() as f64);
        set(&mut device, "hihat_choke", 2.0);
        assert_eq!(device.choke_group(), 0, "{kind:?} is not in a choke group");
    }
    set(&mut device, "voice", VoiceKind::HiHat.index() as f64);
    for (value, expected) in [
        (0.0, 0u8),
        (1.0, 1),
        (2.0, 2),
        (3.0, 3),
        (4.0, 4),
        (99.0, 4),
        (-5.0, 0),
        (2.6, 3),
        (f64::NAN, 0),
        (f64::INFINITY, 0),
    ] {
        let stored = set(&mut device, "hihat_choke", value);
        assert_eq!(device.choke_group(), expected, "hihat_choke set to {value} stored as {stored}");
    }
}

#[test]
fn changing_voice_stops_the_old_hit_and_keeps_each_voices_settings() {
    let mut device = voice_device(VoiceKind::Kick);
    set(&mut device, "kick_pitch", 100.0);
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 2_400);
    set(&mut device, "voice", VoiceKind::Snare.index() as f64);
    let stopped = render(&mut device, 1_024);
    assert_eq!(peak(&stopped), 0.0, "changing Voice stops the sounding hit");
    set(&mut device, "snare_tune", 300.0);
    trigger(&mut device, 60, 1.0);
    assert!(rms(&render(&mut device, 1_024)) > 1e-4);
    set(&mut device, "voice", VoiceKind::Kick.index() as f64);
    assert_eq!(device.param(INFO.param_index("kick_pitch").expect("id")), Some(100.0));
    assert_eq!(device.param(INFO.param_index("snare_tune").expect("id")), Some(300.0));
}

#[test]
fn volume_scales_by_decibels_is_silent_at_the_bottom_and_glides() {
    let flat = play(VoiceKind::Kick, &[("volume", -6.0)], 4_800, 1.0);
    let reference = play(VoiceKind::Kick, &[], 4_800, 1.0);
    let expected = 10f64.powf(-6.0 / 20.0);
    for (i, (a, b)) in flat.iter().zip(&reference).enumerate() {
        assert!(
            (f64::from(*a) - expected * f64::from(*b)).abs() < 1e-5,
            "sample {i}: {a} vs {}",
            expected * f64::from(*b)
        );
    }
    let silent = play(VoiceKind::Kick, &[("volume", -70.0)], 4_800, 1.0);
    assert_eq!(peak(&silent), 0.0, "the bottom of Volume is silence");
    let loud = play(VoiceKind::Kick, &[("volume", 6.0)], 4_800, 1.0);
    assert!(peak(&loud) > peak(&reference), "the top of Volume boosts");

    // Moving Volume while a hit sounds glides over the 5 ms ramp instead of stepping.
    let mut device = voice_device(VoiceKind::Kick);
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 2_400);
    set(&mut device, "volume", -70.0);
    let changed = render(&mut device, 512);
    let frames = changed.as_chunks::<2>().0;
    assert!(frames[0][0] != 0.0, "the first sample is not zeroed immediately");
    assert!(frames.first().map_or(0.0, |f| f[0].abs()) > 0.0);
    let ramp = Smoother::ramp_frames(VOLUME_RAMP_SECONDS, SR) as usize;
    assert_eq!(peak(&changed[(ramp + 2) * 2..]), 0.0, "silent after the 5 ms ramp");
}

#[test]
fn every_voice_parameter_changes_the_sound_and_stays_bounded() {
    for kind in VoiceKind::ALL {
        let reference = play(kind, &[], 12_000, 0.9);
        for parameter in INFO.params.iter() {
            if parameter.group != kind.name() || parameter.id == "hihat_choke" {
                continue;
            }
            let alternative = if parameter.max != parameter.default { parameter.max } else { parameter.min };
            let mut device = voice_device(kind);
            let index = INFO.param_index(&parameter.id).expect("parameter id");
            device.set_param(index, alternative);
            device.reset();
            trigger(&mut device, 60, 0.9);
            let changed = render(&mut device, 12_000);
            assert!(changed.iter().all(|s| s.is_finite()), "{kind:?} {}: non-finite", parameter.id);
            assert!(peak(&changed) < 8.0, "{kind:?} {}: peak {}", parameter.id, peak(&changed));
            let difference = worst_difference(&reference, &changed);
            assert!(
                difference > 1e-4,
                "{kind:?} {} at {alternative}: the sound did not change (worst difference {difference})",
                parameter.id
            );
        }
    }
}

#[test]
fn decay_sets_how_long_each_voice_rings() {
    for kind in VoiceKind::ALL {
        let (id, low, high) = main_decay(kind);
        let short = play(kind, &[(id, low)], 17_280, 1.0);
        let long = play(kind, &[(id, high)], 17_280, 1.0);
        assert_eq!(
            short.as_chunks::<2>().0[12_000..].iter().map(|f| f[0]).fold(0.0f32, |m, s| m.max(s.abs())),
            0.0,
            "{kind:?} short decay tail"
        );
        let late = rms(&long[9_600 * 2..14_400 * 2]);
        assert!(late > 1e-5, "{kind:?}: the longest decay still rings at 0.25 s (rms {late})");
    }
}

#[test]
fn pitched_voices_tune_with_their_pitch_parameters() {
    // Kick body only (no click, no drive, wide open tone, no sweep).
    let kick = |pitch: f64, sweep: f64, sweep_time: f64| {
        let settings = [
            ("kick_pitch", pitch),
            ("kick_sweep", sweep),
            ("kick_sweep_time", sweep_time),
            ("kick_click", 0.0),
            ("kick_drive", 0.0),
            ("kick_tone", 20_000.0),
            ("kick_decay", 1.0),
        ];
        left(&play(VoiceKind::Kick, &settings, 48_000, 1.0))
    };
    let low = zero_crossing_hz(&kick(50.0, 0.0, 0.04)[4_800..28_800], SR);
    let high = zero_crossing_hz(&kick(100.0, 0.0, 0.04)[4_800..28_800], SR);
    assert!((low - 50.0).abs() < 3.0, "50 Hz kick body measured {low}");
    assert!((high - 100.0).abs() < 5.0, "100 Hz kick body measured {high}");

    // A sweep starts high and lands on the base pitch.
    let swept = kick(60.0, 2.0, 0.06);
    let early = zero_crossing_hz(&swept[0..1_200], SR);
    let late = zero_crossing_hz(&swept[12_000..22_800], SR);
    assert!(early > late * 1.8, "sweep: early {early} Hz, late {late} Hz");
    assert!((late - 60.0).abs() < 6.0, "sweep lands at 60 Hz, measured {late}");

    // Tom body without skin noise.
    let tom = |pitch: f64| {
        left(&play(
            VoiceKind::Tom,
            &[("tom_pitch", pitch), ("tom_bend", 0.0), ("tom_skin", 0.0), ("tom_decay", 1.0)],
            48_000,
            1.0,
        ))
    };
    let low = zero_crossing_hz(&tom(100.0)[4_800..28_800], SR);
    let high = zero_crossing_hz(&tom(200.0)[4_800..28_800], SR);
    assert!((low - 100.0).abs() < 5.0, "100 Hz tom measured {low}");
    assert!((high - 200.0).abs() < 10.0, "200 Hz tom measured {high}");
    let bent = left(&play(
        VoiceKind::Tom,
        &[("tom_pitch", 100.0), ("tom_bend", 2.0), ("tom_bend_time", 0.05), ("tom_skin", 0.0), ("tom_decay", 1.0)],
        48_000,
        1.0,
    ));
    let early = zero_crossing_hz(&bent[0..1_200], SR);
    let late = zero_crossing_hz(&bent[12_000..22_800], SR);
    assert!(early > 250.0 && (late - 100.0).abs() < 10.0, "tom bend: early {early}, late {late}");

    // Snare body only.
    let snare = |tune: f64| {
        left(&play(
            VoiceKind::Snare,
            &[("snare_tune", tune), ("snare_balance", 0.0), ("snare_noise_level", 0.0), ("snare_body_decay", 0.4)],
            12_000,
            1.0,
        ))
    };
    let low = zero_crossing_hz(&snare(150.0)[2_400..12_000], SR);
    let high = zero_crossing_hz(&snare(300.0)[2_400..12_000], SR);
    assert!((low - 150.0).abs() < 8.0, "150 Hz snare body measured {low}");
    assert!((high - 300.0).abs() < 15.0, "300 Hz snare body measured {high}");
}

#[test]
fn kick_click_drive_and_tone_shape_the_body() {
    let base = [("kick_pitch", 60.0), ("kick_sweep", 0.0), ("kick_decay", 0.5), ("kick_tone", 20_000.0)];
    let no_click = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 0.0), ("kick_drive", 0.0)]].concat(),
        4_800,
        1.0,
    ));
    let full_click = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 1.0), ("kick_drive", 0.0)]].concat(),
        4_800,
        1.0,
    ));
    // The click transient is high in the first few milliseconds.
    let click_only = full_click[..240].iter().zip(&no_click[..240]).map(|(a, b)| a - b).collect::<Vec<_>>();
    let early_difference = rms_slice(&click_only);
    assert!(early_difference > 0.05, "click adds a transient: {early_difference}");

    let clean = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 0.0), ("kick_drive", 0.0)]].concat(),
        9_600,
        1.0,
    ));
    let driven = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 0.0), ("kick_drive", 1.0)]].concat(),
        9_600,
        1.0,
    ));
    let fundamental_clean = magnitude(&clean[..4_800], 60.0, SR);
    let third_clean = magnitude(&clean[..4_800], 180.0, SR);
    let fundamental_driven = magnitude(&driven[..4_800], 60.0, SR);
    let third_driven = magnitude(&driven[..4_800], 180.0, SR);
    assert!(
        third_clean / fundamental_clean < 1e-3,
        "a clean kick has no odd harmonics: {}",
        third_clean / fundamental_clean
    );
    assert!(
        third_driven / fundamental_driven > 0.05,
        "Drive adds odd harmonics: {}",
        third_driven / fundamental_driven
    );

    let dark = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 0.5), ("kick_drive", 0.2), ("kick_tone", 200.0)]].concat(),
        4_800,
        1.0,
    ));
    let bright = left(&play(
        VoiceKind::Kick,
        &[base.as_slice(), &[("kick_click", 0.5), ("kick_drive", 0.2), ("kick_tone", 20_000.0)]].concat(),
        4_800,
        1.0,
    ));
    assert!(
        brightness(&dark) < brightness(&bright) * 0.7,
        "Tone low-passes the kick: {} vs {}",
        brightness(&dark),
        brightness(&bright)
    );
}

#[test]
fn cymbal_brightness_and_ring_mod_and_filters_change_the_tone() {
    let dark = left(&play(VoiceKind::Cymbal, &[("cymbal_brightness", 1_000.0)], 9_600, 1.0));
    let bright = left(&play(VoiceKind::Cymbal, &[("cymbal_brightness", 12_000.0)], 9_600, 1.0));
    assert!(
        brightness(&bright) > brightness(&dark) * 1.2,
        "high-pass brightness: {} vs {}",
        brightness(&bright),
        brightness(&dark)
    );
    let dry = left(&play(VoiceKind::Cymbal, &[("cymbal_ring", 0.0)], 9_600, 1.0));
    let wet = left(&play(VoiceKind::Cymbal, &[("cymbal_ring", 1.0)], 9_600, 1.0));
    assert!(
        worst_difference(
            &dry.iter().map(|s| *s as f32).collect::<Vec<_>>(),
            &wet.iter().map(|s| *s as f32).collect::<Vec<_>>()
        ) > 0.01
    );
    let hat_noise = left(&play(VoiceKind::HiHat, &[("hihat_noise", 1.0)], 4_800, 1.0));
    let hat_metal = left(&play(VoiceKind::HiHat, &[("hihat_noise", 0.0)], 4_800, 1.0));
    assert!(
        worst_difference(
            &hat_noise.iter().map(|s| *s as f32).collect::<Vec<_>>(),
            &hat_metal.iter().map(|s| *s as f32).collect::<Vec<_>>()
        ) > 0.05
    );
}

#[test]
fn clap_bursts_retrigger_before_the_tail() {
    let signal =
        left(&play(VoiceKind::Clap, &[("clap_bursts", 4.0), ("clap_spacing", 0.02), ("clap_tail", 0.3)], 14_400, 1.0));
    let spacing = (0.02 * SR) as usize;
    for burst in 0..4 {
        let start = burst * spacing;
        let attack = rms_frames(&signal, start + 16, start + 160);
        // Each burst rises from the decayed tail before it: the late one for the last burst,
        // and the tail before the next burst for the first three.
        let (quiet_from, quiet_to) =
            if burst < 3 { (start + spacing - 160, start + spacing - 16) } else { (start - 160, start - 16) };
        let quiet = rms_frames(&signal, quiet_from, quiet_to);
        assert!(attack > quiet * 3.0, "burst {burst}: attack {attack}, before {quiet}");
    }
    let one =
        left(&play(VoiceKind::Clap, &[("clap_bursts", 1.0), ("clap_spacing", 0.02), ("clap_tail", 0.3)], 3_840, 1.0));
    let four =
        left(&play(VoiceKind::Clap, &[("clap_bursts", 4.0), ("clap_spacing", 0.02), ("clap_tail", 0.3)], 3_840, 1.0));
    // One burst is already in its tail before the fourth burst starts; four bursts are quiet.
    let tail_one = rms_frames(&one, 3 * spacing - 160, 3 * spacing - 16);
    let tail_four = rms_frames(&four, 3 * spacing - 160, 3 * spacing - 16);
    assert!(tail_one > 0.001, "the single burst is still in its tail: {tail_one}");
    assert!(
        tail_one > tail_four * 3.0,
        "one burst rings while four wait for their last burst: {tail_one} vs {tail_four}"
    );
    // The tail keeps ringing after the last burst with its own decay.
    let late = rms_frames(&signal, 4 * spacing + 1_000, 4 * spacing + 3_000);
    assert!(late > 1e-4, "tail after bursts: {late}");
}

#[test]
fn clap_spacing_shortened_mid_hit_keeps_the_remaining_bursts_and_tail() {
    let mut device = voice_device(VoiceKind::Clap);
    set(&mut device, "clap_bursts", 3.0);
    set(&mut device, "clap_spacing", 0.01);
    set(&mut device, "clap_tail", 0.05);
    device.reset();
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 240);
    set(&mut device, "clap_spacing", 0.002);
    let out = left(&render(&mut device, 1_024));
    let after_change = rms_frames(&out, 150, 400);
    assert!(after_change > 1e-4, "the remaining clap bursts and tail sound after shortening spacing: {after_change}");
}

#[test]
fn clap_spacing_lengthened_mid_hit_keeps_the_remaining_bursts_and_tail() {
    let mut device = voice_device(VoiceKind::Clap);
    set(&mut device, "clap_bursts", 3.0);
    set(&mut device, "clap_spacing", 0.002);
    set(&mut device, "clap_tail", 0.05);
    device.reset();
    trigger(&mut device, 60, 1.0);
    let _ = render(&mut device, 96);
    set(&mut device, "clap_spacing", 0.03);
    let out = left(&render(&mut device, 4_800));
    // The second burst is at 30 ms (1440 frames), the third at 60 ms (2880 frames), and its
    // 50 ms tail is still ringing after it.
    let second = rms_frames(&out, 1_440 + 16, 1_440 + 160);
    let third = rms_frames(&out, 2_880 + 16, 2_880 + 160);
    let tail = rms_frames(&out, 2_880 + 600, 2_880 + 1_200);
    assert!(second > 1e-4, "second burst after lengthening spacing: {second}");
    assert!(third > 1e-4, "third burst after lengthening spacing: {third}");
    assert!(tail > 1e-4, "tail after the final burst: {tail}");
}

#[test]
fn extreme_and_malformed_parameter_values_stay_finite_and_bounded_with_a_hit_sounding() {
    let weird = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e300, 1e300, 0.0, -0.0];
    for kind in VoiceKind::ALL {
        for parameter in INFO.params.iter() {
            let relevant = parameter.id == "voice" || parameter.id == "volume" || parameter.group == kind.name();
            if !relevant {
                continue;
            }
            let index = INFO.param_index(&parameter.id).expect("id");
            for &value in &weird {
                let mut device = voice_device(kind);
                trigger(&mut device, 60, 1.0);
                let _ = render(&mut device, 128);
                // Change the parameters while the hit sounds, including this malformed value.
                for other in INFO.params.iter().filter(|other| other.group == kind.name()) {
                    let other_index = INFO.param_index(&other.id).expect("id");
                    device.set_param(other_index, if other.id == parameter.id { value } else { other.max });
                }
                device.set_param(index, value);
                assert_eq!(device.param(index), Some(parameter.clamp(value)), "{} clamped", parameter.id);
                let out = render(&mut device, 1_024);
                assert!(
                    out.iter().all(|s| s.is_finite() && s.abs() < 16.0),
                    "{kind:?} {} set to {value} while sounding: non-finite or runaway output (peak {})",
                    parameter.id,
                    peak(&out)
                );
                trigger(&mut device, 61, 0.7);
                let restarted = render(&mut device, 512);
                assert!(
                    restarted.iter().all(|s| s.is_finite() && s.abs() < 16.0),
                    "{kind:?} {} after restart with {value}: peak {}",
                    parameter.id,
                    peak(&restarted)
                );
            }
        }
    }
    // Out-of-range discrete values clamp to valid voices, bursts and choke groups.
    let mut device = DrumSynth::new();
    assert_eq!(set(&mut device, "voice", 99.0), 5.0);
    assert_eq!(set(&mut device, "voice", -3.0), 0.0);
    assert_eq!(set(&mut device, "voice", 2.6), 3.0);
    assert_eq!(set(&mut device, "clap_bursts", 0.0), 1.0);
    assert_eq!(set(&mut device, "clap_bursts", 99.0), 6.0);
    assert_eq!(set(&mut device, "hihat_choke", 99.0), 4.0);
    assert_eq!(set(&mut device, "hihat_choke", -1.0), 0.0);
}

#[test]
fn every_voice_runs_at_every_supported_sample_rate() {
    for rate in [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0, 384_000.0] {
        for kind in VoiceKind::ALL {
            let mut device = DrumSynth::with_rate(rate).expect("supported rate");
            set(&mut device, "voice", kind.index() as f64);
            device.reset();
            trigger(&mut device, 60, 1.0);
            let out = render(&mut device, 4_096);
            assert!(out.iter().all(|s| s.is_finite()), "{kind:?} at {rate} Hz");
            let level = peak(&out);
            assert!(level > 1e-6 && level < 16.0, "{kind:?} at {rate} Hz: peak {level}");
        }
    }
}
