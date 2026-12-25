// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::{
    NoteEvent, NoteExpressionKind, NoteExpressionState, NoteIdAllocator, NoteInstanceEvent, ProcessContext,
};

/// The deterministic conformance checks run on the Waveguide engine; the default Spectral path
/// is covered by the engine-choice test below, and only the expected engine-default difference is
/// filtered here.
#[test]
fn passes_the_device_conformance_checks() {
    let failures: Vec<String> = suhina_device_api::conformance::check(&|rate| {
        with_rate_waveguide(rate).map(|device| Box::new(device) as Box<dyn Device>)
    })
    .into_iter()
    .filter(|failure| !failure.starts_with("parameter \"engine\" starts at Some(0.0), not its default"))
    .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

const SR: f64 = 48_000.0;

fn set(double_bass: &mut DoubleBass, id: &str, value: f64) {
    let index = INFO.param_index(id).expect("parameter id");
    double_bass.set_param(index, value);
}

fn render(double_bass: &mut DoubleBass, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        double_bass.process(&ProcessContext::default(), block);
    }
    out
}

fn waveguide(mut device: DoubleBass) -> DoubleBass {
    set(&mut device, "engine", 0.0);
    device
}

fn with_rate_waveguide(rate: f64) -> Result<DoubleBass, DeviceError> {
    let mut device = DoubleBass::with_rate(rate)?;
    set(&mut device, "engine", 0.0);
    Ok(device)
}

fn mono(out: &[f32]) -> Vec<f64> {
    out.as_chunks::<2>().0.iter().map(|f| 0.5 * (f64::from(f[0]) + f64::from(f[1]))).collect()
}

fn rms(signal: &[f64]) -> f64 {
    if signal.is_empty() {
        return 0.0;
    }
    (signal.iter().map(|s| s * s).sum::<f64>() / signal.len() as f64).sqrt()
}

fn magnitude(signal: &[f64], hz: f64, sample_rate: f64) -> f64 {
    let n = signal.len();
    if n < 2 {
        return 0.0;
    }
    let (mut re, mut im, mut weight) = (0.0, 0.0, 0.0);
    for (i, &x) in signal.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos();
        let phase = std::f64::consts::TAU * hz * i as f64 / sample_rate;
        re += x * w * phase.cos();
        im += x * w * phase.sin();
        weight += w;
    }
    2.0 * re.hypot(im) / weight
}

fn midi_hz(key: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0)
}

fn pitch_error_cents(signal: &[f64], expected: f64) -> (f64, f64) {
    let mut best = (f64::NEG_INFINITY, 0.0f64);
    for tenth in -120..=120 {
        let cents = tenth as f64 * 0.25;
        let hz = expected * 2f64.powf(cents / 1200.0);
        let m = magnitude(signal, hz, SR);
        if m > best.0 {
            best = (m, cents);
        }
    }
    best
}

fn out_of_range_note_is_silent(key: u8) -> bool {
    let mut double_bass = waveguide(DoubleBass::new());
    Device::event(&mut double_bass, NoteEvent::On { key, velocity: 0.8 });
    let out = render(&mut double_bass, 4_800);
    out.iter().all(|v| v.abs() < 1e-5)
}

fn peak(out: &[f32]) -> f32 {
    out.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn a_default_note_sounds_and_releases() {
    let mut double_bass = waveguide(DoubleBass::new());
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = render(&mut double_bass, 24_000);
    let p = peak(&out);
    assert!(p > 0.03 && p.is_finite(), "peak {p}");
    Device::event(&mut double_bass, NoteEvent::Off { key: 43, velocity: 0.5 });
    let tail = render(&mut double_bass, 96_000);
    assert!(tail.iter().rev().take(4_096).all(|v| v.abs() < 1e-3), "release tail did not decay");
}

#[test]
fn notes_below_and_above_the_instrument_are_ignored() {
    assert!(out_of_range_note_is_silent(27));
    assert!(out_of_range_note_is_silent(0));
    assert!(out_of_range_note_is_silent(56));
    assert!(out_of_range_note_is_silent(127));
}

#[test]
fn every_semitone_in_the_double_bass_range_sounds() {
    for key in 28..=55u8 {
        let mut double_bass = waveguide(DoubleBass::new());
        Device::event(&mut double_bass, NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut double_bass, 12_000);
        let p = peak(&out);
        assert!(p > 0.002 && p.is_finite(), "key {key} peak {p}");
    }
}

#[test]
fn open_and_stopped_notes_are_in_tune() {
    for key in [28u8, 33, 38, 43, 30, 35, 40, 45, 47, 50, 52, 55] {
        let mut double_bass = waveguide(DoubleBass::new());
        Device::event(&mut double_bass, NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut double_bass, 96_000);
        let m = mono(&out);
        let tail = &m[24_000..96_000];
        let expected = midi_hz(key);
        let (level, cents) = pitch_error_cents(tail, expected);
        assert!(level > 0.001, "key {key} too quiet at {expected:.2} Hz: {level}");
        assert!(cents.abs() <= 20.0, "key {key} ({expected:.2} Hz) is {cents:+.2} cents off");
    }
}

#[test]
fn bowing_starts_the_open_strings_at_their_tapped_pitch() {
    let mut a = waveguide(DoubleBass::new());
    Device::event(&mut a, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = mono(&render(&mut a, 48_000));
    let tail = &out[9_600..];
    let f0 = midi_hz(43);
    let (level, cents) = pitch_error_cents(tail, f0);
    assert!(level > 0.01, "open G2 too quiet: {level}");
    assert!(cents.abs() <= 10.0, "open G2 is {cents:+.2} cents off");
    assert!(magnitude(tail, f0, SR) > magnitude(tail, f0 * 1.06, SR) * 4.0);
}

#[test]
fn bowed_double_stop_sounds_both_strings() {
    let mut double = waveguide(DoubleBass::new());
    Device::event(&mut double, NoteEvent::On { key: 38, velocity: 0.8 });
    Device::event(&mut double, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = mono(&render(&mut double, 48_000));
    let tail = &out[9_600..];
    let d2 = magnitude(tail, midi_hz(38), SR);
    let g2 = magnitude(tail, midi_hz(43), SR);
    assert!(d2 > 0.005, "D2 {d2}");
    assert!(g2 > 0.005, "G2 {g2}");
    let mut single = waveguide(DoubleBass::new());
    Device::event(&mut single, NoteEvent::On { key: 38, velocity: 0.8 });
    let single = mono(&render(&mut single, 48_000));
    let single_g2 = magnitude(&single[9_600..], midi_hz(43), SR);
    assert!(single_g2 < g2 * 0.15, "single G2 {single_g2} vs double {g2}");
}

#[test]
fn a_third_note_keeps_at_most_two_bowed_strings() {
    let mut double_bass = waveguide(DoubleBass::new());
    Device::event(&mut double_bass, NoteEvent::On { key: 33, velocity: 0.8 });
    Device::event(&mut double_bass, NoteEvent::On { key: 38, velocity: 0.8 });
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = render(&mut double_bass, 24_000);
    let busy = double_bass.bowed_strings_for_test();
    assert_eq!(busy.iter().filter(|(_, down)| *down).count(), 2, "bowed slots {busy:?}");
    let m = mono(&out);
    let tail = &m[9_600..];
    assert!(magnitude(tail, midi_hz(43), SR) > 0.003, "third note sounding");
}

#[test]
fn pizzicato_plucks_a_decaying_note_and_releases() {
    let mut double_bass = waveguide(DoubleBass::new());
    set(&mut double_bass, "pizzicato", 1.0);
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = mono(&render(&mut double_bass, 48_000));
    let p = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(p > 0.03 && p.is_finite(), "pluck peak {p}");
    let early = rms(&out[0..2_400]);
    let mid = rms(&out[9_600..14_400]);
    let late = rms(&out[33_600..38_400]);
    assert!(early > mid * 1.5, "early {early} mid {mid}");
    assert!(mid > late, "mid {mid} late {late}");
    Device::event(&mut double_bass, NoteEvent::Off { key: 43, velocity: 0.5 });
    let tail = mono(&render(&mut double_bass, 48_000));
    assert!(rms(&tail[40_800..48_000]) < 2e-3);
}

#[test]
fn mute_lowers_the_level_and_changes_the_tone() {
    let tone = |mute: f64| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "mute", mute);
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        let out = mono(&render(&mut double_bass, 48_000));
        let tail = &out[9_600..];
        let f0 = midi_hz(43);
        let h1 = magnitude(tail, f0, SR);
        let upper = magnitude(tail, 2.0 * f0, SR) + magnitude(tail, 3.0 * f0, SR) + magnitude(tail, 4.0 * f0, SR);
        (rms(tail), upper / h1.max(1e-9))
    };
    let (off_rms, off_bright) = tone(0.0);
    let (mute_rms, mute_bright) = tone(1.0);
    assert!(mute_rms < off_rms * 0.85, "mute rms {mute_rms} vs {off_rms}");
    assert!((mute_bright - off_bright).abs() > 0.05, "mute did not change the harmonic balance");
}

#[test]
fn pitch_bend_bends_a_sounding_open_string() {
    let mut double_bass = waveguide(DoubleBass::new());
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    Device::event(&mut double_bass, NoteEvent::PitchBend(1.0));
    let out = mono(&render(&mut double_bass, 48_000));
    let tail = &out[9_600..];
    let bent = magnitude(tail, midi_hz(45), SR);
    let unbent = magnitude(tail, midi_hz(43), SR);
    assert!(bent > 0.005, "bent A2 {bent}");
    assert!(bent > unbent * 10.0, "bent {bent} unbent {unbent}");
}

#[test]
fn expression_scales_the_bow_and_pressure_adds_force() {
    let level = |expression: f32, pressure: f32| {
        let mut double_bass = waveguide(DoubleBass::new());
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        Device::event(&mut double_bass, NoteEvent::Controller { number: 11, value: expression });
        if pressure > 0.0 {
            Device::event(&mut double_bass, NoteEvent::Pressure(pressure));
        }
        let out = mono(&render(&mut double_bass, 48_000));
        rms(&out[9_600..])
    };
    let full = level(1.0, 0.0);
    let soft = level(0.4, 0.0);
    let pressed = level(1.0, 1.0);
    assert!(soft < full * 0.9, "expression soft {soft} full {full}");
    assert!(pressed > full * 1.02, "pressure {pressed} full {full}");
}

#[test]
fn identified_notes_take_expression_and_finish() {
    let mut double_bass = waveguide(DoubleBass::new());
    let mut allocator = NoteIdAllocator::new(1).expect("allocator");
    let id = allocator.allocate().expect("note id");
    let expression = NoteExpressionState::new(2.0, 0.0, 0.5).expect("expression");
    {
        let instances = double_bass.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::On { key: 43, velocity: 0.8, expression }).expect("note on");
    }
    let out = mono(&render(&mut double_bass, 48_000));
    let tail = &out[9_600..];
    let sharp = magnitude(tail, midi_hz(45), SR);
    let natural = magnitude(tail, midi_hz(43), SR);
    assert!(sharp > 0.005, "per-note bend {sharp}");
    assert!(sharp > natural * 5.0, "per-note bend {sharp} natural {natural}");
    {
        let instances = double_bass.note_instances().expect("instances");
        instances
            .event(id, NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pitch, value: 0.0 })
            .expect("expression");
    }
    let out = mono(&render(&mut double_bass, 48_000));
    let natural = magnitude(&out[9_600..], midi_hz(43), SR);
    assert!(natural > 0.005, "expression release {natural}");
    let mut drained = [None; 4];
    assert_eq!(double_bass.note_instances().expect("instances").drain_finished(&mut drained), 0);
    {
        let instances = double_bass.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::Off { key: 43, velocity: 0.0 }).expect("note off");
    }
    let _ = render(&mut double_bass, 96_000);
    let count = double_bass.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained.iter().take(count).any(|slot| *slot == Some(id)), "finished {drained:?}");
}

#[test]
fn a_choked_identified_note_is_silenced() {
    let mut double_bass = waveguide(DoubleBass::new());
    let mut allocator = NoteIdAllocator::new(2).expect("allocator");
    let id = allocator.allocate().expect("note id");
    {
        let instances = double_bass.note_instances().expect("instances");
        instances
            .event(id, NoteInstanceEvent::On { key: 43, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
            .expect("note on");
    }
    let _ = render(&mut double_bass, 12_000);
    {
        let instances = double_bass.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::Choke { key: 43 }).expect("choke");
    }
    let tail = mono(&render(&mut double_bass, 24_000));
    assert!(rms(&tail[4_800..]) < 0.002, "choked tail rms {}", rms(&tail[4_800..]));
    let mut drained = [None; 4];
    let count = double_bass.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained.iter().take(count).any(|slot| *slot == Some(id)));
}

#[test]
fn body_knock_is_audible_while_idle() {
    let mut double_bass = waveguide(DoubleBass::new());
    set(&mut double_bass, "body_knock", 0.8);
    let out = mono(&render(&mut double_bass, 12_000));
    let p = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(p > 0.002 && p.is_finite(), "knock peak {p}");
}

#[test]
fn quality_levels_change_modal_bank_rate_and_still_sound() {
    let mut double_bass = waveguide(DoubleBass::new());
    assert_eq!(double_bass.active_modal_count(), 26);
    assert_eq!(double_bass.solver_rate_hz(), 192_000.0);
    set(&mut double_bass, "quality", 0.0);
    assert_eq!(double_bass.active_modal_count(), 10);
    assert_eq!(double_bass.solver_rate_hz(), 96_000.0);
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let low = render(&mut double_bass, 24_000);
    let low_peak = peak(&low);
    assert!(low_peak > 0.01 && low_peak.is_finite(), "low quality peak {low_peak}");
    set(&mut double_bass, "quality", 2.0);
    assert_eq!(double_bass.active_modal_count(), 26);
    assert_eq!(double_bass.solver_rate_hz(), 384_000.0);
    Device::event(&mut double_bass, NoteEvent::Off { key: 43, velocity: 0.0 });
    set(&mut double_bass, "quality", 1.0);
    assert_eq!(double_bass.active_modal_count(), 26);
    assert_eq!(double_bass.solver_rate_hz(), 192_000.0);
}

#[test]
fn all_sound_off_and_transport_stop_panic_immediately() {
    let mut double_bass = waveguide(DoubleBass::new());
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let _ = render(&mut double_bass, 12_000);
    Device::event(&mut double_bass, NoteEvent::Controller { number: 120, value: 0.0 });
    let after = mono(&render(&mut double_bass, 4_096));
    assert!(rms(&after[512..]) < 2e-3, "CC 120 panic left {}", rms(&after[512..]));

    let mut transport = waveguide(DoubleBass::new());
    Device::event(&mut transport, NoteEvent::On { key: 43, velocity: 0.8 });
    let playing = ProcessContext { playing: true, ..ProcessContext::default() };
    let mut warm = vec![0.0f32; 12_000 * 2];
    transport.process(&playing, &mut warm);
    let stopping = ProcessContext { playing: false, ..ProcessContext::default() };
    let mut stopped = vec![0.0f32; 2_048 * 2];
    transport.process(&stopping, &mut stopped);
    assert!(stopped.iter().all(|v| v.abs() < 1e-4), "transport stop left sound");
}

#[test]
fn a_second_profile_drives_the_same_solver() {
    let mut profile = double_bass_profile();
    profile.id = "double_bass-small".into();
    profile.body.modes.truncate(8);
    profile.body.admittance.truncate(4);
    profile.quality.low.modes = 4;
    profile.quality.balanced.modes = 6;
    profile.quality.high.modes = 8;
    profile.quality.balanced.solver_rate_hz = 192_000.0;
    profile.quality.high.solver_rate_hz = 384_000.0;
    profile.body.output_trim = 2.0;
    let mut double_bass = waveguide(DoubleBass::with_profile(48_000.0, profile).expect("valid profile"));
    assert_eq!(double_bass.active_modal_count(), 6);
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = render(&mut double_bass, 12_000);
    let p = peak(&out);
    assert!(p > 0.002 && p.is_finite(), "profile render peak {p}");
}

#[test]
fn double_bass_sounds_at_other_host_rates() {
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        let mut double_bass = waveguide(DoubleBass::with_rate(rate).expect("supported rate"));
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        let mut block = vec![0.0f32; (rate * 2.0) as usize * 2];
        for chunk in block.chunks_mut(512) {
            double_bass.process(&ProcessContext::default(), chunk);
        }
        let p = peak(&block);
        assert!(p > 0.005 && p.is_finite(), "rate {rate} peak {p}");
    }
}

#[test]
fn output_finish_adds_room_and_tone_only_when_enabled() {
    let render_with = |post: f64| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "post_on", post);
        set(&mut double_bass, "room", 0.7);
        set(&mut double_bass, "finish", 0.85);
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        let out = mono(&render(&mut double_bass, 24_000));
        rms(&out[9_600..24_000])
    };
    let dry = render_with(0.0);
    let wet = render_with(1.0);
    assert!(dry > 1e-4 && wet > 1e-4);
    assert!((wet - dry).abs() > dry * 1e-3, "finish did not change the output: {dry} vs {wet}");
}

#[test]
fn performance_profiles_and_articulations_change_the_render() {
    let tone = |profile: f64, articulation: f64| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "performance_profile", profile);
        set(&mut double_bass, "articulation", articulation);
        set(&mut double_bass, "humanize", 0.0);
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        let out = mono(&render(&mut double_bass, 48_000));
        (rms(&out[9_600..]), magnitude(&out[9_600..], midi_hz(43), SR))
    };
    let (plain, plain_f) = tone(0.0, 0.0);
    let (cantabile, _) = tone(1.0, 0.0);
    let (spiccato, _) = tone(0.0, 3.0);
    assert!(plain > 1e-3 && plain_f > 1e-4);
    assert!((cantabile - plain).abs() > plain * 0.005, "profile {cantabile} vs {plain}");
    assert!((spiccato - plain).abs() > plain * 0.01, "spiccato {spiccato} vs {plain}");
}

#[test]
fn shipped_profile_json_matches_the_default_double_bass() {
    let shipped =
        InstrumentProfile::from_json(include_str!("../profiles/double-bass.json")).expect("shipped profile JSON");
    let built = double_bass_profile();
    let round_tripped = InstrumentProfile::from_json(&built.to_json().expect("serialize")).expect("parse");
    assert_eq!(shipped, round_tripped);
}

#[test]
fn vibrato_and_the_mod_wheel_modulate_a_stopped_note() {
    let sidebands = |depth: f64, mod_wheel: f32| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "vibrato_depth", depth);
        set(&mut double_bass, "vibrato_rate", 5.5);
        Device::event(&mut double_bass, NoteEvent::On { key: 50, velocity: 0.8 });
        if mod_wheel > 0.0 {
            Device::event(&mut double_bass, NoteEvent::Controller { number: 1, value: mod_wheel });
        }
        let out = mono(&render(&mut double_bass, 72_000));
        let tail = &out[24_000..60_000];
        let f0 = midi_hz(50);
        let center = magnitude(tail, f0, SR);
        let at = |offset: f64| {
            let lo = magnitude(tail, f0 - offset, SR);
            let hi = magnitude(tail, f0 + offset, SR);
            (lo.min(hi), lo, hi)
        };
        let first = at(5.5);
        let second = at(11.0);
        let best = if second.0 > first.0 { second } else { first };
        (center, best.0, best.1, best.2)
    };
    let (flat_center, flat_side, _, _) = sidebands(0.0, 0.0);
    let (vib_center, vib_side, lo, hi) = sidebands(60.0, 0.0);
    assert!(flat_center > 0.005, "flat center {flat_center}");
    assert!(vib_side > flat_side * 20.0, "vibrato sidebands {vib_side} vs flat {flat_side}");
    assert!(lo > 0.001 && hi > 0.001, "sidebands {lo} {hi}");
    assert!(vib_center < flat_center, "vibrato spreads the carrier: {vib_center} vs {flat_center}");
    let (_, mod_side, _, _) = sidebands(0.0, 1.0);
    assert!(mod_side > flat_side * 10.0, "mod wheel sidebands {mod_side} vs {flat_side}");
}

#[test]
fn natural_and_artificial_harmonics_sound_at_their_node_pitches() {
    let natural = {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "humanize", 0.0);
        set(&mut double_bass, "harmonic", 1.0);
        Device::event(&mut double_bass, NoteEvent::On { key: 35, velocity: 0.8 });
        mono(&render(&mut double_bass, 48_000))
    };
    let tail = &natural[9_600..];
    let a2 = magnitude(tail, midi_hz(45), SR);
    let b2 = magnitude(tail, midi_hz(47), SR);
    assert!(a2 > 0.003, "natural octave harmonic too quiet: {a2}");
    assert!(a2 > b2 * 3.0, "natural harmonic did not move the open A1 string: A2 {a2} B2 {b2}");

    let artificial = {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "humanize", 0.0);
        set(&mut double_bass, "harmonic", 4.0);
        Device::event(&mut double_bass, NoteEvent::On { key: 35, velocity: 0.8 });
        mono(&render(&mut double_bass, 48_000))
    };
    let tail = &artificial[9_600..];
    let a2 = magnitude(tail, midi_hz(45), SR);
    let b2 = magnitude(tail, midi_hz(47), SR);
    assert!(b2 > 0.003, "artificial octave harmonic too quiet: {b2}");
    assert!(b2 > a2 * 3.0, "artificial harmonic did not follow the stopped key: B2 {b2} A2 {a2}");
}

fn vibrato_sideband(signal: &[f64], f0: f64) -> f64 {
    let mut best = 0.0f64;
    for step in 0..=20 {
        let offset = 4.0 + step as f64 * 0.15;
        let lo = magnitude(signal, f0 - offset, SR);
        let hi = magnitude(signal, f0 + offset, SR);
        best = best.max(lo.min(hi));
    }
    best
}

#[test]
fn pressure_coupled_vibrato_widens_with_finger_pressure() {
    let sidebands = |coupling: f64| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "humanize", 0.0);
        set(&mut double_bass, "vibrato_depth", 8.0);
        set(&mut double_bass, "vibrato_rate", 5.5);
        set(&mut double_bass, "vibrato_delay", 0.0);
        set(&mut double_bass, "pressure_vibrato", coupling);
        set(&mut double_bass, "finger_pressure", 0.85);
        Device::event(&mut double_bass, NoteEvent::On { key: 50, velocity: 0.8 });
        let out = mono(&render(&mut double_bass, 72_000));
        vibrato_sideband(&out[24_000..60_000], midi_hz(50))
    };
    let free = sidebands(0.0);
    let coupled = sidebands(1.0);
    assert!(coupled > free * 1.08, "pressure coupling did not deepen vibrato: {coupled} vs {free}");
}

#[test]
fn chord_roll_staggers_attacks_in_order() {
    let mut double_bass = waveguide(DoubleBass::new());
    set(&mut double_bass, "humanize", 0.0);
    set(&mut double_bass, "bow_noise", 0.0);
    set(&mut double_bass, "chord_roll", 0.10);
    set(&mut double_bass, "auto_bow", 0.0);
    set(&mut double_bass, "string_resonance", 0.0);
    Device::reset(&mut double_bass);
    Device::event(&mut double_bass, NoteEvent::On { key: 50, velocity: 0.8 });
    Device::event(&mut double_bass, NoteEvent::On { key: 55, velocity: 0.8 });
    let out = mono(&render(&mut double_bass, 24_000));
    let early = &out[1_000..4_500];
    let late = &out[6_000..15_000];
    let d_early = magnitude(early, midi_hz(50), SR);
    let g_early = magnitude(early, midi_hz(55), SR);
    let d_late = magnitude(late, midi_hz(50), SR);
    let g_late = magnitude(late, midi_hz(55), SR);
    assert!(d_early > g_early * 2.0, "rolled second note started too early: D {d_early} G {g_early}");
    assert!(g_late > g_early * 2.0 && d_late > 0.0, "rolled second note did not start later: G {g_late}");
}

#[test]
fn string_prep_changes_the_string_response() {
    let sound = |prep: f64| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "string_prep", prep);
        Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
        let out = mono(&render(&mut double_bass, 48_000));
        rms(&out[28_000..44_000])
    };
    let plain = sound(0.0);
    let prepared = sound(1.0);
    assert!(plain > 0.001 && prepared > 0.001);
    assert!((prepared - plain).abs() > plain * 0.03, "prepared {prepared} plain {plain}");
}

#[test]
fn body_air_and_string_resonance_are_audible_without_instability() {
    let render_note = |settings: &[(&str, f64)], key: u8, frames: usize| {
        let mut double_bass = waveguide(DoubleBass::new());
        set(&mut double_bass, "humanize", 0.0);
        for &(id, value) in settings {
            set(&mut double_bass, id, value);
        }
        Device::event(&mut double_bass, NoteEvent::On { key, velocity: 0.8 });
        mono(&render(&mut double_bass, frames))
    };
    let dry = render_note(&[("body_air", 0.0)], 43, 24_000);
    let air = render_note(&[("body_air", 1.0)], 43, 24_000);
    let ratio = |x: &[f64]| {
        let tail = &x[9_600..];
        let r = rms(tail);
        let d = rms(&tail.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        d / r.max(1e-9)
    };
    assert!(air.iter().all(|x| x.is_finite()));
    assert!(ratio(&air) > ratio(&dry) * 1.02, "body/air blend did not add presence");

    let with_ring = render_note(&[("string_resonance", 1.0)], 43, 48_000);
    let no_ring = render_note(&[("string_resonance", 0.0)], 43, 48_000);
    let max_diff = with_ring.iter().zip(&no_ring).fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff > 1e-3, "string resonance control was inaudible: {max_diff}");
}

#[test]
fn high_notes_stay_in_tune_at_other_host_rates() {
    for rate in [44_100.0, 96_000.0] {
        for key in [50u8, 55] {
            let mut double_bass = waveguide(DoubleBass::with_rate(rate).expect("supported rate"));
            Device::event(&mut double_bass, NoteEvent::On { key, velocity: 0.8 });
            let frames = (rate * 1.2) as usize;
            let out = mono(&render(&mut double_bass, frames));
            let tail = &out[(rate * 0.35) as usize..(rate * 1.15) as usize];
            let expected = midi_hz(key);
            let n = tail.len();
            let w: Vec<f64> =
                (0..n).map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos()).collect();
            let mag = |hz: f64| -> f64 {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, &x) in tail.iter().enumerate() {
                    let ph = std::f64::consts::TAU * hz * i as f64 / rate;
                    re += x * w[i] * ph.cos();
                    im += x * w[i] * ph.sin();
                }
                2.0 * re.hypot(im) / w.iter().sum::<f64>()
            };
            let mut best = (0.0, f64::NEG_INFINITY);
            for tenth in -160..=160 {
                let cents = tenth as f64 * 0.25;
                let level = mag(expected * 2f64.powf(cents / 1200.0));
                if level > best.0 {
                    best = (level, cents);
                }
            }
            assert!(best.0 > 0.001, "rate {rate} key {key} too quiet: {}", best.0);
            assert!(best.1.abs() <= 15.0, "rate {rate} key {key}: {:+.2} cents", best.1);
        }
    }
}

#[test]
fn engine_choice_defaults_to_spectral_and_switches_to_waveguide_and_back() {
    let mut double_bass = DoubleBass::new();
    let engine = INFO.param_index("engine").expect("engine parameter");
    assert_eq!(Device::param(&double_bass, engine), Some(1.0), "Spectral is the default engine");
    Device::event(&mut double_bass, NoteEvent::On { key: 43, velocity: 0.8 });
    let spectral = render(&mut double_bass, 24_000);
    assert!(spectral.iter().all(|value| value.is_finite()));
    let spectral_rms = rms(&mono(&spectral));
    assert!(spectral_rms > 1.0e-4, "spectral engine was silent: {spectral_rms}");

    // Switching while a note is held clears the engines cleanly.
    set(&mut double_bass, "engine", 0.0);
    let cleared = render(&mut double_bass, 4_800);
    assert!(cleared.iter().all(|value| value.is_finite()));
    Device::event(&mut double_bass, NoteEvent::On { key: 38, velocity: 0.8 });
    let waveguide_sound = render(&mut double_bass, 24_000);
    let waveguide_rms = rms(&mono(&waveguide_sound));
    assert!(waveguide_rms > 1.0e-4, "waveguide engine was silent after switch: {waveguide_rms}");

    set(&mut double_bass, "engine", 1.0);
    Device::event(&mut double_bass, NoteEvent::On { key: 31, velocity: 0.8 });
    let again = render(&mut double_bass, 24_000);
    assert!(again.iter().all(|value| value.is_finite()));
    assert!(rms(&mono(&again)) > 1.0e-4, "spectral engine was silent after switching back");
}
