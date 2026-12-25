// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::{
    NoteEvent, NoteExpressionKind, NoteExpressionState, NoteIdAllocator, NoteInstanceEvent, ProcessContext, controller,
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

fn set(violin: &mut Violin, id: &str, value: f64) {
    let index = INFO.param_index(id).expect("parameter id");
    violin.set_param(index, value);
}

fn render(violin: &mut Violin, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        violin.process(&ProcessContext::default(), block);
    }
    out
}

fn waveguide(mut device: Violin) -> Violin {
    set(&mut device, "engine", 0.0);
    device
}

fn with_rate_waveguide(rate: f64) -> Result<Violin, DeviceError> {
    let mut device = Violin::with_rate(rate)?;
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

/// Windowed single-frequency magnitude at `hz`.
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

/// The best frequency near `expected`, in cents error, from a windowed scan.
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
    let mut violin = waveguide(Violin::new());
    Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
    let out = render(&mut violin, 4_800);
    out.iter().all(|v| v.abs() < 1e-5)
}

#[test]
fn a_default_note_sounds_and_releases() {
    let mut violin = waveguide(Violin::new());
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = render(&mut violin, 24_000);
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.05 && peak.is_finite(), "peak {peak}");
    Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.5 });
    let tail = render(&mut violin, 96_000);
    assert!(tail.iter().skip(tail.len() - 4_096).all(|v| v.abs() < 1e-4));
}

#[test]
fn notes_below_and_above_the_instrument_are_ignored() {
    assert!(out_of_range_note_is_silent(54));
    assert!(out_of_range_note_is_silent(0));
    assert!(out_of_range_note_is_silent(101));
    assert!(out_of_range_note_is_silent(127));
}

#[test]
fn every_semitone_in_the_violin_range_sounds() {
    for key in 55..=100u8 {
        let mut violin = waveguide(Violin::new());
        Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut violin, 24_000);
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.005 && peak.is_finite(), "key {key} peak {peak}");
    }
}

#[test]
fn open_and_stopped_notes_are_in_tune() {
    for key in [55u8, 62, 60, 64, 67, 69, 72, 76, 81, 88, 92, 96, 100] {
        let mut violin = waveguide(Violin::new());
        Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut violin, 57_600);
        let m = mono(&out);
        let tail = &m[16_800..55_200];
        let expected = midi_hz(key);
        let (level, cents) = pitch_error_cents(tail, expected);
        assert!(level > 0.002, "key {key} too quiet at {expected:.2} Hz: {level}");
        assert!(cents.abs() <= 10.0, "key {key} ({expected:.2} Hz) is {cents:+.2} cents off");
    }
}

#[test]
fn bowing_starts_the_open_strings_at_their_tapped_pitch() {
    let mut a = waveguide(Violin::new());
    Device::event(&mut a, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = mono(&render(&mut a, 48_000));
    let tail = &out[9_600..];
    assert!(magnitude(tail, 440.0, SR) > magnitude(tail, 440.0 * 1.01, SR) * 5.0);
    assert!(magnitude(tail, 440.0, SR) > magnitude(tail, 440.0 * 0.99, SR) * 5.0);
}

#[test]
fn bowed_double_stop_sounds_both_strings() {
    let mut double = waveguide(Violin::new());
    Device::event(&mut double, NoteEvent::On { key: 62, velocity: 0.8 });
    Device::event(&mut double, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = mono(&render(&mut double, 48_000));
    let tail = &out[9_600..];
    let d4 = magnitude(tail, midi_hz(62), SR);
    let a4 = magnitude(tail, midi_hz(69), SR);
    assert!(d4 > 0.02, "D4 {d4}");
    assert!(a4 > 0.02, "A4 {a4}");
    // A single D4 does not produce the unplayed A4.
    let mut single = waveguide(Violin::new());
    Device::event(&mut single, NoteEvent::On { key: 62, velocity: 0.8 });
    let single = mono(&render(&mut single, 48_000));
    let single_a4 = magnitude(&single[9_600..], midi_hz(69), SR);
    assert!(single_a4 < a4 * 0.05, "single A4 {single_a4} vs double {a4}");
}

#[test]
fn third_note_steals_the_oldest_bowed_string() {
    let mut violin = waveguide(Violin::new());
    Device::event(&mut violin, NoteEvent::On { key: 62, velocity: 0.8 });
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    Device::event(&mut violin, NoteEvent::On { key: 76, velocity: 0.8 });
    let out = render(&mut violin, 24_000);
    // The D string was released; the A and E strings hold the two active notes.
    let busy = violin.bowed_strings_for_test();
    assert!(!busy[1].1, "D string should be released");
    assert!(busy[2].1, "A string should be bowed");
    assert!(busy[3].1, "E string should be bowed");
    let m = mono(&out);
    let tail = &m[9_600..];
    assert!(magnitude(tail, midi_hz(69), SR) > 0.01);
    assert!(magnitude(tail, midi_hz(76), SR) > 0.01);
}

#[test]
fn pizzicato_plucks_a_decaying_note_and_releases() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "pizzicato", 1.0);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = mono(&render(&mut violin, 48_000));
    let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(peak > 0.05 && peak < 4.0, "pluck peak {peak}");
    let early = rms(&out[0..2_400]);
    let mid = rms(&out[9_600..14_400]);
    let late = rms(&out[33_600..38_400]);
    assert!(early > mid * 2.0, "early {early} mid {mid}");
    assert!(mid > late, "mid {mid} late {late}");
    let peak_time = out.iter().position(|v| v.abs() >= peak * 0.9).unwrap_or(0);
    assert!(peak_time < 4_800, "pluck peak at frame {peak_time}");
    Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.5 });
    let tail = mono(&render(&mut violin, 48_000));
    assert!(rms(&tail[40_800..48_000]) < 5e-4);
}

#[test]
fn mute_darkens_and_quietens_the_tone() {
    let tone = |mute: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "mute", mute);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let out = mono(&render(&mut violin, 48_000));
        let tail = &out[9_600..];
        let h1 = magnitude(tail, 440.0, SR);
        let upper = magnitude(tail, 880.0, SR) + magnitude(tail, 1_320.0, SR) + magnitude(tail, 1_760.0, SR);
        (rms(tail), upper / h1)
    };
    let (off_rms, off_bright) = tone(0.0);
    let (mute_rms, mute_bright) = tone(1.0);
    assert!(mute_rms < off_rms * 0.9, "mute rms {mute_rms} vs {off_rms}");
    assert!(mute_bright < off_bright * 0.95, "mute brightness {mute_bright} vs {off_bright}");
}

#[test]
fn light_finger_pressure_damps_a_stopped_note_and_zero_pressure_opens_the_string() {
    let stopped = |pressure: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "finger_pressure", pressure);
        Device::event(&mut violin, NoteEvent::On { key: 64, velocity: 0.8 }); // E4 on the D string
        let out = mono(&render(&mut violin, 48_000));
        let tail = &out[9_600..];
        (magnitude(tail, midi_hz(64), SR), magnitude(tail, midi_hz(62), SR), rms(&out[38_400..48_000]))
    };
    let (firm_e4, _, firm_tail) = stopped(0.8);
    let (soft_e4, _, soft_tail) = stopped(0.3);
    let (open_e4, open_d4, _) = stopped(0.0);
    assert!(firm_e4 > 0.05, "firm E4 {firm_e4}");
    assert!(soft_e4 < firm_e4 * 0.4, "soft E4 {soft_e4} vs firm {firm_e4}");
    assert!(soft_tail < firm_tail * 0.6, "soft tail {soft_tail} vs firm {firm_tail}");
    assert!(open_d4 > 0.05, "open D4 {open_d4}");
    assert!(open_e4 < 0.001, "no finger should not sound E4: {open_e4}");
}

#[test]
fn pitch_bend_bends_a_sounding_open_string() {
    let mut violin = waveguide(Violin::new());
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    Device::event(&mut violin, NoteEvent::PitchBend(1.0));
    let out = mono(&render(&mut violin, 48_000));
    let tail = &out[9_600..];
    let bent = magnitude(tail, midi_hz(71), SR);
    let unbent = magnitude(tail, 440.0, SR);
    assert!(bent > 0.05, "bent B4 {bent}");
    assert!(bent > unbent * 20.0, "bent {bent} unbent {unbent}");
}

#[test]
fn expression_scales_the_bow_and_pressure_adds_force() {
    let level = |expression: f32, pressure: f32| {
        let mut violin = waveguide(Violin::new());
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        Device::event(&mut violin, NoteEvent::Controller { number: 11, value: expression });
        if pressure > 0.0 {
            Device::event(&mut violin, NoteEvent::Pressure(pressure));
        }
        let out = mono(&render(&mut violin, 48_000));
        rms(&out[9_600..])
    };
    let full = level(1.0, 0.0);
    let soft = level(0.4, 0.0);
    let pressed = level(1.0, 0.8);
    assert!(soft < full * 0.8, "expression soft {soft} full {full}");
    assert!(pressed > full * 1.05, "pressure {pressed} full {full}");
}

#[test]
fn vibrato_and_the_mod_wheel_modulate_a_stopped_note() {
    let sidebands = |depth: f64, mod_wheel: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "vibrato_depth", depth);
        set(&mut violin, "vibrato_rate", 5.5);
        Device::event(&mut violin, NoteEvent::On { key: 72, velocity: 0.8 });
        if mod_wheel > 0.0 {
            Device::event(&mut violin, NoteEvent::Controller { number: controller::MODULATION, value: mod_wheel });
        }
        let out = mono(&render(&mut violin, 72_000));
        let tail = &out[24_000..60_000];
        let f0 = midi_hz(72);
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
    assert!(flat_center > 0.02, "flat center {flat_center}");
    assert!(vib_side > flat_side * 20.0, "vibrato sidebands {vib_side} vs flat {flat_side}");
    assert!(lo > 0.003 && hi > 0.003, "sidebands {lo} {hi}");
    assert!(vib_center < flat_center, "vibrato spreads the carrier: {vib_center} vs {flat_center}");
    let (_, mod_side, _, _) = sidebands(0.0, 1.0);
    assert!(mod_side > flat_side * 10.0, "mod wheel sidebands {mod_side} vs {flat_side}");
}

#[test]
fn identified_notes_take_expression_and_finish() {
    let mut violin = waveguide(Violin::new());
    let mut allocator = NoteIdAllocator::new(1).expect("allocator");
    let id = allocator.allocate().expect("note id");
    let expression = NoteExpressionState::new(2.0, 0.0, 0.5).expect("expression");
    {
        let instances = violin.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::On { key: 69, velocity: 0.8, expression }).expect("note on");
    }
    let out = mono(&render(&mut violin, 48_000));
    let tail = &out[9_600..];
    let sharp = magnitude(tail, midi_hz(71), SR);
    let natural = magnitude(tail, midi_hz(69), SR);
    assert!(sharp > 0.03, "per-note bend {sharp}");
    assert!(sharp > natural * 10.0, "per-note bend {sharp} natural {natural}");
    {
        let instances = violin.note_instances().expect("instances");
        instances
            .event(id, NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pitch, value: 0.0 })
            .expect("expression");
    }
    let out = mono(&render(&mut violin, 48_000));
    let natural = magnitude(&out[9_600..], midi_hz(69), SR);
    assert!(natural > 0.03, "expression release {natural}");
    let mut drained = [None; 4];
    assert_eq!(violin.note_instances().expect("instances").drain_finished(&mut drained), 0);
    {
        let instances = violin.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::Off { key: 69, velocity: 0.0 }).expect("note off");
    }
    let _ = render(&mut violin, 48_000);
    let count = violin.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained.iter().take(count).any(|slot| *slot == Some(id)), "finished {drained:?}");
}

#[test]
fn a_choked_identified_note_is_silenced() {
    let mut violin = waveguide(Violin::new());
    let mut allocator = NoteIdAllocator::new(2).expect("allocator");
    let id = allocator.allocate().expect("note id");
    {
        let instances = violin.note_instances().expect("instances");
        instances
            .event(id, NoteInstanceEvent::On { key: 69, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
            .expect("note on");
    }
    let _ = render(&mut violin, 12_000);
    {
        let instances = violin.note_instances().expect("instances");
        instances.event(id, NoteInstanceEvent::Choke { key: 69 }).expect("choke");
    }
    let tail = mono(&render(&mut violin, 24_000));
    assert!(rms(&tail[4_800..]) < 0.001, "choked tail rms {}", rms(&tail[4_800..]));
    let mut drained = [None; 4];
    let count = violin.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained.iter().take(count).any(|slot| *slot == Some(id)));
}

#[test]
fn a_note_after_silence_matches_a_fresh_note() {
    let mut fresh = waveguide(Violin::new());
    set(&mut fresh, "humanize", 0.0);
    Device::event(&mut fresh, NoteEvent::On { key: 69, velocity: 0.8 });
    let first = mono(&render(&mut fresh, 4_800));
    let mut reused = waveguide(Violin::new());
    set(&mut reused, "humanize", 0.0);
    Device::event(&mut reused, NoteEvent::On { key: 69, velocity: 0.8 });
    let _ = render(&mut reused, 24_000);
    Device::event(&mut reused, NoteEvent::Off { key: 69, velocity: 0.5 });
    let _ = render(&mut reused, 48_000);
    Device::event(&mut reused, NoteEvent::On { key: 69, velocity: 0.8 });
    let again = mono(&render(&mut reused, 4_800));
    let worst = first.iter().zip(&again).fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 1e-5, "note after silence differs from a fresh one by {worst}");
}

#[test]
fn body_knock_is_audible_while_idle() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "body_knock", 0.8);
    let out = mono(&render(&mut violin, 4_800));
    let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(peak > 1e-4 && peak.is_finite(), "body knock peak {peak}");
    let tail = mono(&render(&mut violin, 48_000));
    assert!(rms(&tail[40_000..]) < 1e-4, "knock did not decay: {}", rms(&tail[40_000..]));
}

#[test]
fn string_prep_changes_the_string_response() {
    let sound = |prep: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "string_prep", prep);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let out = mono(&render(&mut violin, 48_000));
        rms(&out[28_000..44_000])
    };
    let plain = sound(0.0);
    let prepared = sound(1.0);
    assert!(plain > 0.001 && prepared > 0.001);
    assert!((prepared - plain).abs() > plain * 0.03, "prepared {prepared} plain {plain}");
}

#[test]
fn quality_levels_change_modal_bank_rate_and_still_sound() {
    let mut violin = waveguide(Violin::new());
    assert_eq!(violin.active_modal_count(), 26);
    assert_eq!(violin.solver_rate_hz(), 192_000.0);
    set(&mut violin, "quality", 0.0);
    assert_eq!(violin.active_modal_count(), 10);
    assert_eq!(violin.solver_rate_hz(), 96_000.0);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let low = render(&mut violin, 24_000);
    let low_peak = low.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(low_peak > 0.05 && low_peak.is_finite(), "low quality peak {low_peak}");
    set(&mut violin, "quality", 2.0);
    assert_eq!(violin.active_modal_count(), 26);
    assert_eq!(violin.solver_rate_hz(), 384_000.0);
    Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.0 });
    set(&mut violin, "quality", 1.0);
    assert_eq!(violin.active_modal_count(), 26);
    assert_eq!(violin.solver_rate_hz(), 192_000.0);
}

#[test]
fn all_sound_off_and_transport_stop_panic_immediately() {
    let mut violin = waveguide(Violin::new());
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let _ = render(&mut violin, 12_000);
    Device::event(&mut violin, NoteEvent::Controller { number: 120, value: 0.0 });
    let after = mono(&render(&mut violin, 4_096));
    assert!(rms(&after[512..]) < 1e-3, "CC 120 panic left {}", rms(&after[512..]));

    let mut transport = waveguide(Violin::new());
    Device::event(&mut transport, NoteEvent::On { key: 69, velocity: 0.8 });
    let playing = ProcessContext { playing: true, ..ProcessContext::default() };
    let mut warm = vec![0.0f32; 12_000 * 2];
    transport.process(&playing, &mut warm);
    let stopping = ProcessContext { playing: false, ..ProcessContext::default() };
    let mut stopped = vec![0.0f32; 2_048 * 2];
    transport.process(&stopping, &mut stopped);
    assert!(stopped.iter().all(|v| v.abs() < 1e-4), "transport stop left sound");
}

#[test]
fn a_frame_zero_live_note_survives_a_transport_stop_boundary() {
    let mut violin = waveguide(Violin::new());
    let playing = ProcessContext { playing: true, ..ProcessContext::default() };
    Device::set_context(&mut violin, &playing);
    let mut warm = vec![0.0f32; 2_400 * 2];
    violin.process(&playing, &mut warm);

    let stopping = ProcessContext { playing: false, ..ProcessContext::default() };
    Device::set_context(&mut violin, &stopping);
    // The engine dispatches frame-zero notes after set_context and before process.
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let mut block = vec![0.0f32; 4_800 * 2];
    violin.process(&stopping, &mut block);
    assert!(block.iter().any(|v| v.abs() > 1e-3), "frame-zero live note was cleared by the stop");
}

#[test]
fn a_second_profile_drives_the_same_solver() {
    let mut profile = violin_profile();
    profile.id = "violin-small".into();
    profile.body.modes.truncate(8);
    profile.body.admittance.truncate(4);
    profile.quality.low.modes = 4;
    profile.quality.balanced.modes = 6;
    profile.quality.high.modes = 8;
    profile.quality.balanced.solver_rate_hz = 192_000.0;
    profile.quality.high.solver_rate_hz = 384_000.0;
    profile.body.output_trim = 2.0;
    let mut violin = waveguide(Violin::with_profile(48_000.0, profile).expect("valid profile"));
    assert_eq!(violin.active_modal_count(), 6);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = render(&mut violin, 12_000);
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.01 && peak.is_finite(), "profile render peak {peak}");
}

#[test]
fn high_notes_stay_in_tune_at_other_host_rates() {
    fn pitch_cents(violin: &mut Violin, rate: f64, key: u8) -> f64 {
        Device::event(violin, NoteEvent::On { key, velocity: 0.8 });
        let frames = (rate * 1.2) as usize;
        let out = mono(&render(violin, frames));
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
        best.1
    }
    for rate in [44_100.0, 96_000.0] {
        for key in [94u8, 100] {
            let mut violin = waveguide(Violin::with_rate(rate).expect("supported rate"));
            let cents = pitch_cents(&mut violin, rate, key);
            assert!(cents.abs() <= 10.0, "rate {rate} key {key}: {cents:+.2} cents");
        }
    }
}

#[test]
fn hostile_model_controls_stay_bounded() {
    let mut model = strings_core::solver::Solver::new(192_000.0);
    model.note_on(69, 0.8);
    let mut controls = strings_core::Controls::DEFAULT;
    let defaults = controls;
    controls.bow_force = f64::NAN;
    controls.bow_speed = 1e300;
    controls.bridge_distance_m = f64::INFINITY;
    controls.rosin = -1e300;
    controls.bow_noise = f64::NAN;
    controls.finger_pressure = f64::INFINITY;
    controls.expression = f64::NAN;
    controls.body_knock = f64::INFINITY;
    controls.string_prep = f64::NAN;
    controls.hair_tilt = f64::NAN;
    controls.bow_engagement = f64::INFINITY;
    controls.pressure_vibrato = f64::NAN;
    controls.string_resonance = f64::INFINITY;
    controls.body_air = f64::NAN;
    for _ in 0..2_000 {
        let sample = model.process_sample(&controls);
        assert!(sample.is_finite() && sample.abs() < 1e4);
    }
    let mut sane = defaults;
    sane.body_knock = 1.0;
    model.trigger_body_knock(1.0);
    for _ in 0..1_000 {
        let sample = model.process_sample(&sane);
        assert!(sample.is_finite() && sample.abs() < 1e4);
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn processing_flushes_subnormals_on_the_audio_thread() {
    #[inline(never)]
    fn halved_smallest() -> f32 {
        let value = std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.5);
        std::hint::black_box(value)
    }
    let violin = waveguide(Violin::new());
    let seen = std::thread::spawn(move || {
        suhina_ipc::denormals::clear();
        let before = halved_smallest();
        let mut violin = violin;
        let mut out = [0.0f32; 2];
        violin.process(&ProcessContext::default(), &mut out);
        let after = halved_smallest();
        (before, after)
    });
    let (before, after) = seen.join().expect("audio thread");
    assert!(before > 0.0 && before < f32::MIN_POSITIVE, "fresh thread did not keep subnormals: {before:e}");
    assert_eq!(after.to_bits(), 0, "process did not enable FTZ/DAZ: {after:e}");
}

#[test]
fn quality_choices_keep_high_notes_in_tune() {
    let mut violin = waveguide(Violin::with_rate(48_000.0).expect("48 kHz"));
    set(&mut violin, "quality", 0.0);
    Device::event(&mut violin, NoteEvent::On { key: 100, velocity: 0.8 });
    let out = mono(&render(&mut violin, 24_000));
    let tail = &out[8_000..22_000];
    let expected = midi_hz(100);
    let (level, error) = pitch_error_cents(tail, expected);
    assert!(level > 0.002, "Low quality E7 too quiet: {level}");
    assert!(error.abs() <= 10.0, "Low quality E7 is {error:+.2} cents off");
}

#[test]
fn expression_velocity_shapes_attack_not_static_sustain() {
    let sound = |mode: f64, velocity: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "play_mode", mode);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity });
        let out = mono(&render(&mut violin, 48_000));
        (rms(&out[400..2_800]), rms(&out[30_000..46_000]))
    };
    let (soft_early, soft_late) = sound(0.0, 0.25);
    let (loud_early, loud_late) = sound(0.0, 0.95);
    assert!(loud_early > soft_early * 1.05, "accented attack {loud_early} vs {soft_early}");
    assert!((loud_late / soft_late).abs() < 1.35, "velocity held static in sustain: loud {loud_late} soft {soft_late}");
    let (raw_soft, _) = sound(2.0, 0.25);
    let (raw_loud, _) = sound(2.0, 0.95);
    assert!(raw_loud > raw_soft * 1.25, "RawPhysics should keep static velocity force: {raw_loud} vs {raw_soft}");
}

#[test]
fn configurable_expression_cc_and_aftertouch_drive_bow_energy() {
    let cc1 = |value: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "expression_cc", 1.0);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        Device::event(&mut violin, NoteEvent::Controller { number: 1, value });
        let out = mono(&render(&mut violin, 48_000));
        rms(&out[9_600..])
    };
    assert!(cc1(0.35) < cc1(1.0) * 0.85);

    let pressure = |value: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "expression_cc", 2.0);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        Device::event(&mut violin, NoteEvent::Pressure(value));
        let out = mono(&render(&mut violin, 48_000));
        rms(&out[9_600..])
    };
    assert!(pressure(0.3) < pressure(1.0) * 0.85);
}

#[test]
fn vibrato_delay_holds_back_modulation_until_the_sustain() {
    let modulation = |delay: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "vibrato_depth", 60.0);
        set(&mut violin, "vibrato_rate", 5.5);
        set(&mut violin, "vibrato_delay", delay);
        Device::event(&mut violin, NoteEvent::On { key: 72, velocity: 0.8 });
        let out = mono(&render(&mut violin, 120_000));
        let f0 = midi_hz(72);
        let sides = |part: &[f64]| magnitude(part, f0 - 5.5, SR).min(magnitude(part, f0 + 5.5, SR));
        (sides(&out[12_000..42_000]), sides(&out[76_000..116_000]))
    };
    let (delayed_early, delayed_late) = modulation(1.0);
    let (immediate_early, immediate_late) = modulation(0.0);
    assert!(delayed_early < immediate_early * 0.4, "delay early {delayed_early} immediate {immediate_early}");
    assert!(delayed_late > delayed_early * 5.0, "delayed late {delayed_late} early {delayed_early}");
    assert!(immediate_late > immediate_early * 0.7, "immediate late {immediate_late} early {immediate_early}");
}

#[test]
fn bow_lift_decay_parameter_controls_the_release_ramp() {
    let after_off = |release: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "release", release);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let _ = render(&mut violin, 24_000);
        Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.0 });
        let tail = mono(&render(&mut violin, 24_000));
        (rms(&tail[0..2_400]), rms(&tail[9_600..21_600]))
    };
    let (short_early, short_late) = after_off(0.02);
    let (long_early, long_late) = after_off(0.6);
    assert!(long_early > short_early * 1.5, "long lift {long_early} short {short_early}");
    assert!(long_late > short_late * 2.0, "long tail {long_late} short {short_late}");
}

#[test]
fn attack_sharpness_changes_the_entry_time() {
    let rise_frame = |sharpness: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "attack_sharpness", sharpness);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let out = mono(&render(&mut violin, 12_000));
        let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let threshold = peak * 0.2;
        out.iter().position(|v| v.abs() >= threshold).unwrap_or(out.len())
    };
    let sharp = rise_frame(1.0);
    let soft = rise_frame(0.0);
    assert!(sharp < soft, "sharp rise {sharp} soft {soft}");
}

#[test]
fn play_mode_and_auto_bow_parameters_are_wired_through_the_device() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "play_mode", 1.0);
    set(&mut violin, "auto_bow", 0.0);
    set(&mut violin, "humanize", 0.0);
    Device::event(&mut violin, NoteEvent::On { key: 62, velocity: 0.8 });
    let _ = render(&mut violin, 4_800);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let _ = render(&mut violin, 4_800);
    let strings = violin.bowed_strings_for_test();
    assert!(strings[1].1 && strings[1].0 == 69, "LegatoMono should stay on the D string: {strings:?}");
    assert!(!strings[2].1, "A string should not start in LegatoMono: {strings:?}");
    Device::reset(&mut violin);
    assert_eq!(Device::param(&violin, p::PLAY_MODE), Some(1.0));
    assert_eq!(Device::param(&violin, p::AUTO_BOW), Some(0.0));
}

#[test]
fn expression_readout_tracks_the_controlled_expression_value() {
    let mut violin = waveguide(Violin::new());
    assert_eq!(Device::readouts(&violin).map(|r| r[0]), Some(1.0));
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    Device::event(&mut violin, NoteEvent::Controller { number: 11, value: 0.4 });
    let _ = render(&mut violin, 6_000);
    let value = Device::readouts(&violin).expect("readouts")[0];
    assert!((value - 0.4).abs() < 0.01, "expression readout {value}");

    set(&mut violin, "expression_cc", 2.0);
    Device::event(&mut violin, NoteEvent::Pressure(0.75));
    let _ = render(&mut violin, 6_000);
    let value = Device::readouts(&violin).expect("readouts")[0];
    assert!((value - 0.75).abs() < 0.01, "aftertouch expression readout {value}");
}

#[test]
fn expression_ui_keeps_full_range_while_bow_energy_stays_clean() {
    let level = |expression: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        Device::event(&mut violin, NoteEvent::Controller { number: 11, value: expression });
        let out = mono(&render(&mut violin, 48_000));
        let tail = &out[12_000..];
        let derivative = rms(&tail.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        let readout = Device::readouts(&violin).expect("readouts")[0];
        (rms(tail), derivative / rms(tail).max(1e-9), readout)
    };
    let (low, low_rough, low_readout) = level(0.0);
    let (mid, mid_rough, mid_readout) = level(0.3);
    let (full, full_rough, full_readout) = level(1.0);
    assert_eq!(low_readout, 0.0);
    assert!((mid_readout - 0.3).abs() < 0.01);
    assert_eq!(full_readout, 1.0);
    assert!(low > 0.03, "0% expression collapsed the bow: {low}");
    assert!(low < mid && mid < full, "expression is not monotonic: {low} {mid} {full}");
    assert!(low_rough < 0.28, "low expression is glitchy: {low_rough}");
    assert!(mid_rough < 0.28, "low-mid expression is glitchy: {mid_rough}");
    assert!((low_rough - full_rough).abs() < 0.05, "roughness jumps: {low_rough} vs {full_rough}");
}

#[test]
fn expression_min_and_max_set_the_physical_energy_range() {
    let level = |min: f64, max: f64, expression: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "expression_min", min);
        set(&mut violin, "expression_max", max);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        Device::event(&mut violin, NoteEvent::Controller { number: 11, value: expression });
        let out = mono(&render(&mut violin, 48_000));
        let readout = Device::readouts(&violin).expect("readouts")[0];
        (rms(&out[12_000..]), readout)
    };
    let (default_low, default_low_readout) = level(0.4, 1.0, 0.0);
    let (default_full, _) = level(0.4, 1.0, 1.0);
    let (narrow_low, narrow_low_readout) = level(0.7, 0.9, 0.0);
    let (narrow_full, narrow_full_readout) = level(0.7, 0.9, 1.0);
    assert_eq!(default_low_readout, 0.0);
    assert_eq!(narrow_low_readout, 0.0);
    assert_eq!(narrow_full_readout, 1.0);
    assert!(narrow_low > default_low * 1.25, "min did not raise floor: {narrow_low} vs {default_low}");
    assert!(narrow_full < default_full * 0.97, "max did not cap ceiling: {narrow_full} vs {default_full}");
    assert!(narrow_low < narrow_full);
    let (inverted_low, _) = level(0.8, 0.4, 0.0);
    let (inverted_full, _) = level(0.8, 0.4, 1.0);
    assert!((inverted_low - inverted_full).abs() < inverted_low * 0.08, "inverted range should stay at its minimum");
}

#[test]
fn transition_parameters_are_wired_through_the_device() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "play_mode", 1.0);
    set(&mut violin, "humanize", 0.0);
    set(&mut violin, "legato_time", 0.12);
    set(&mut violin, "bow_reversal", 0.03);
    set(&mut violin, "shift_feathering", 0.5);
    set(&mut violin, "string_crossing_dip", 0.6);
    set(&mut violin, "legato_threshold", 80.0);
    Device::event(&mut violin, NoteEvent::On { key: 62, velocity: 0.8 });
    let _ = render(&mut violin, 4_800);
    Device::event(&mut violin, NoteEvent::On { key: 55, velocity: 0.8 });
    let out = mono(&render(&mut violin, 9_600));
    let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(peak > 0.005 && peak.is_finite(), "crossing render peak {peak}");
    let strings = violin.bowed_strings_for_test();
    assert!(strings[0].1, "crossed-to G string should bow: {strings:?}");
    assert!(!strings[1].1, "old D string should release: {strings:?}");
    Device::reset(&mut violin);
    assert_eq!(Device::param(&violin, p::BOW_REVERSAL), Some(0.03));
    assert_eq!(Device::param(&violin, p::SHIFT_FEATHERING), Some(0.5));
    assert_eq!(Device::param(&violin, p::STRING_CROSSING_DIP), Some(0.6));
    assert_eq!(Device::param(&violin, p::LEGATO_THRESHOLD), Some(80.0));
}

#[test]
fn note_transitions_do_not_clip_or_step_the_waveform() {
    fn jump(samples: &[f64], center: usize, half: usize) -> f64 {
        let lo = center.saturating_sub(half);
        let hi = (center + half).min(samples.len().saturating_sub(1));
        if lo >= hi {
            return 0.0;
        }
        samples[lo..=hi].windows(2).fold(0.0f64, |max, pair| max.max((pair[1] - pair[0]).abs()))
    }

    // Same-string overlap legato, open-to-stopped legato, crossing, and note-off.
    let scenarios: [(&str, f64, bool, u8, u8); 5] = [
        ("stopped legato", 0.0, true, 64, 67),
        ("open-to-stopped legato", 0.0, true, 62, 64),
        ("high stopped legato", 0.0, true, 94, 98),
        ("string crossing", 1.0, true, 62, 55),
        ("note off", 0.0, false, 64, 0),
    ];
    for (label, mode, second_attack, first, second) in scenarios {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "play_mode", mode);
        Device::event(&mut violin, NoteEvent::On { key: first, velocity: 0.8 });
        let before = mono(&render(&mut violin, 12_000));
        if second_attack {
            if label == "string crossing" {
                set(&mut violin, "play_mode", 1.0);
            }
            Device::event(&mut violin, NoteEvent::On { key: second, velocity: 0.8 });
        } else {
            Device::event(&mut violin, NoteEvent::Off { key: first, velocity: 0.0 });
        }
        let after = mono(&render(&mut violin, 4_000));
        let mut all = before.clone();
        all.extend(after);
        let event = 12_000usize;
        let steady = jump(&all, event - 512, 256);
        let local = jump(&all, event, 48);
        assert!(local <= (steady * 1.35).max(0.004), "{label}: transition jump {local:.5} vs steady {steady:.5}");
    }
}

#[test]
fn high_notes_keep_a_clean_fundamental_across_dynamics() {
    for key in [94u8, 97, 98, 100] {
        for expression in [0.0f32, 1.0] {
            let mut violin = waveguide(Violin::new());
            set(&mut violin, "humanize", 0.0);
            Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
            Device::event(&mut violin, NoteEvent::Controller { number: 11, value: expression });
            let out = mono(&render(&mut violin, 72_000));
            let tail = &out[24_000..];
            let f0 = midi_hz(key);
            let (fundamental, cents) = pitch_error_cents(tail, f0);
            let actual = f0 * 2f64.powf(cents / 1200.0);
            let second = magnitude(tail, 2.0 * actual, SR);
            assert!(fundamental > 0.015, "key {key} expression {expression}: weak fundamental {fundamental}");
            assert!(cents.abs() <= 12.0, "key {key} expression {expression}: pitch {cents:+.2} cents off");
            assert!(
                fundamental > second * 0.8,
                "key {key} expression {expression}: overtone dominates {fundamental} vs {second}"
            );
        }
    }
}

#[test]
fn raw_physics_uses_unscaled_expression_and_bow_speed() {
    let raw = |expression_min: f64, expression_max: f64, expression: f32| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "play_mode", 2.0);
        set(&mut violin, "expression_min", expression_min);
        set(&mut violin, "expression_max", expression_max);
        Device::event(&mut violin, NoteEvent::Controller { number: 11, value: expression });
        let _ = render(&mut violin, 24_000);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let out = mono(&render(&mut violin, 24_000));
        rms(&out[9_600..])
    };
    let silent = raw(1.0, 1.0, 0.0);
    assert!(silent < 1e-4, "RawPhysics expression 0 should silence bow speed: {silent}");
    let loud = raw(0.45, 1.0, 1.0);
    assert!(loud > 0.01, "RawPhysics expression 1 should sound: {loud}");
}

#[test]
fn mod_wheel_headroom_survives_control_sanitizing() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "vibrato_depth", 80.0);
    set(&mut violin, "vibrato_rate", 9.0);
    Device::event(&mut violin, NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
    let target = violin.target_controls();
    assert!((target.vibrato_depth_cents - 130.0).abs() < 1e-9, "{}", target.vibrato_depth_cents);
    assert!((target.vibrato_rate - 9.2).abs() < 1e-9, "{}", target.vibrato_rate);
    let sanitized = target.sanitized();
    assert!((sanitized.vibrato_depth_cents - 130.0).abs() < 1e-9);
    assert!((sanitized.vibrato_rate - 9.2).abs() < 1e-9);
}

#[test]
fn threshold_legato_from_a_released_string_keeps_the_new_pitch() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "humanize", 0.0);
    set(&mut violin, "body_knock", 0.1);
    set(&mut violin, "release", 0.02);
    set(&mut violin, "legato_threshold", 200.0);
    set(&mut violin, "legato_time", 0.2);
    set(&mut violin, "auto_bow", 0.0);
    set(&mut violin, "bow_reversal", 0.0);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let _ = render(&mut violin, 24_000);
    Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.0 });
    let _ = render(&mut violin, 8_000);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let out = mono(&render(&mut violin, 2_400));
    let level = magnitude(&out[512..], midi_hz(69), SR);
    assert!(level > 0.015, "close-gap legato did not start at the new pitch: {level}");
}

fn render_note(settings: &[(&str, f64)], key: u8, frames: usize) -> Vec<f64> {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "humanize", 0.0);
    for &(id, value) in settings {
        set(&mut violin, id, value);
    }
    Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
    mono(&render(&mut violin, frames))
}

#[test]
fn natural_and_artificial_harmonics_sound_at_their_node_pitches() {
    let natural = render_note(&[("harmonic", 1.0)], 64, 48_000);
    let tail = &natural[9_600..];
    let d5 = magnitude(tail, midi_hz(74), SR);
    let e5 = magnitude(tail, midi_hz(76), SR);
    assert!(d5 > 0.003, "natural octave harmonic too quiet: {d5}");
    assert!(d5 > e5 * 3.0, "natural harmonic did not move the open D string: D5 {d5} E5 {e5}");

    let artificial = render_note(&[("harmonic", 4.0)], 64, 48_000);
    let tail = &artificial[9_600..];
    let d5 = magnitude(tail, midi_hz(74), SR);
    let e5 = magnitude(tail, midi_hz(76), SR);
    assert!(e5 > 0.003, "artificial octave harmonic too quiet: {e5}");
    assert!(e5 > d5 * 3.0, "artificial harmonic did not follow the stopped key: E5 {e5} D5 {d5}");

    let twelfth = render_note(&[("harmonic", 5.0)], 64, 48_000);
    let tail = &twelfth[9_600..];
    let b5 = magnitude(tail, midi_hz(83), SR); // E4 stopped + twelfth = B5
    let e5 = magnitude(tail, midi_hz(76), SR);
    assert!(b5 > 0.002, "artificial twelfth harmonic too quiet: {b5}");
    assert!(b5 > e5 * 2.0, "artificial twelfth did not sound its fifth above: B5 {b5} E5 {e5}");
}

#[test]
fn changing_harmonic_nodes_glides_without_a_step() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "humanize", 0.0);
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let before = mono(&render(&mut violin, 12_000));
    set(&mut violin, "harmonic", 4.0);
    let after = mono(&render(&mut violin, 6_000));
    let mut all = before.clone();
    all.extend(after);
    let jump = |center: usize, half: usize| {
        let lo = center.saturating_sub(half);
        let hi = (center + half).min(all.len() - 1);
        all[lo..=hi].windows(2).fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs()))
    };
    let steady = jump(12_000 - 512, 256);
    let local = jump(12_000, 48);
    assert!(local <= (steady * 1.35).max(0.004), "harmonic switch stepped: {local:.5} vs {steady:.5}");
    let tail = &all[14_400..];
    let octave = magnitude(tail, midi_hz(81), SR);
    let base = magnitude(tail, midi_hz(69), SR);
    assert!(octave > 0.002 && octave > base * 1.5, "held note did not glide to the harmonic: {octave} vs {base}");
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
        let out = render_note(
            &[
                ("vibrato_depth", 8.0),
                ("vibrato_rate", 5.5),
                ("vibrato_delay", 0.0),
                ("pressure_vibrato", coupling),
                ("finger_pressure", 0.85),
            ],
            72,
            72_000,
        );
        let tail = &out[24_000..60_000];
        vibrato_sideband(tail, midi_hz(72))
    };
    let free = sidebands(0.0);
    let coupled = sidebands(1.0);
    assert!(coupled > free * 1.08, "pressure coupling did not deepen vibrato: {coupled} vs {free}");
}

#[test]
fn output_finish_adds_room_and_tone_only_when_enabled() {
    let render_full = |post_on: f64, mic: f64, room: f64, finish: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "post_on", post_on);
        set(&mut violin, "mic_blend", mic);
        set(&mut violin, "room", room);
        set(&mut violin, "finish", finish);
        Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
        let attack = render(&mut violin, 24_000);
        Device::event(&mut violin, NoteEvent::Off { key: 69, velocity: 0.0 });
        let tail = render(&mut violin, 60_000);
        (attack, tail)
    };
    let (dry_attack, dry_tail) = render_full(0.0, 0.4, 0.6, 0.65);
    let dry_stereo_diff = dry_attack.chunks(2).map(|f| (f[0] - f[1]).abs()).fold(0.0f32, f32::max);
    assert_eq!(dry_stereo_diff, 0.0, "dry violin should stay mono without the finish stage");
    let dry_tail_rms = {
        let x: Vec<f64> = dry_tail.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
        rms(&x[x.len() - 8_000..])
    };

    let (wet_attack, wet_tail) = render_full(1.0, 0.4, 0.6, 0.65);
    let wet_stereo_diff = wet_attack.chunks(2).map(|f| (f[0] - f[1]).abs()).fold(0.0f32, f32::max);
    assert!(wet_stereo_diff > 1e-4, "finish room did not produce stereo reflections: {wet_stereo_diff}");
    let wet_tail_rms = {
        let x: Vec<f64> = wet_tail.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
        rms(&x[x.len() - 8_000..])
    };
    assert!(wet_tail_rms > dry_tail_rms * 3.0, "finish room tail missing: {wet_tail_rms} vs {dry_tail_rms}");

    let brightness = |finish: f64| {
        let (attack, _) = render_full(1.0, 0.0, 0.0, finish);
        let x: Vec<f64> = attack.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
        let tail = &x[9_600..];
        let r = rms(tail);
        let d = rms(&tail.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        d / r.max(1e-9)
    };
    let dark = brightness(0.2);
    let bright = brightness(0.85);
    assert!(bright > dark * 1.05, "finish tilt did not brighten: {bright} vs {dark}");
}

#[test]
fn articulations_change_attack_spiccato_and_tremolo() {
    let envelope = |articulation: f64, key: u8, frames: usize| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "bow_noise", 0.0);
        set(&mut violin, "articulation", articulation);
        Device::event(&mut violin, NoteEvent::On { key, velocity: 0.8 });
        mono(&render(&mut violin, frames))
    };
    let auto = envelope(0.0, 69, 72_000);
    let martele = envelope(2.0, 69, 72_000);
    assert!(rms(&martele[400..2_400]) > rms(&auto[400..2_400]) * 1.05, "martele lacked an accented bite");

    let detache = envelope(1.0, 69, 72_000);
    assert!((rms(&detache[400..2_400]) - rms(&auto[400..2_400])).abs() > 1e-4, "detache attack matched Auto exactly");

    let auto_long = envelope(0.0, 69, 48_000);
    let spiccato = envelope(3.0, 69, 48_000);
    let late_auto = rms(&auto_long[24_000..36_000]);
    let late_spiccato = rms(&spiccato[24_000..36_000]);
    assert!(late_spiccato < late_auto * 0.45, "spiccato did not lift off: {late_spiccato} vs {late_auto}");

    let auto_long = envelope(0.0, 69, 72_000);
    let tremolo = envelope(4.0, 69, 72_000);
    let f0 = midi_hz(69);
    let side = |x: &[f64]| {
        let tail = &x[24_000..60_000];
        magnitude(tail, f0 - 9.5, SR) + magnitude(tail, f0 + 9.5, SR)
    };
    assert!(side(&tremolo) > side(&auto_long) * 2.0, "tremolo did not pulse the bow");
}

#[test]
fn bow_contact_controls_shape_the_tone() {
    let measure = |id: &str, value: f64| {
        let out = render_note(&[(id, value), ("bow_noise", 0.0)], 64, 24_000);
        let tail = &out[9_600..];
        let level = rms(tail);
        let brightness = rms(&tail.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()) / level.max(1e-9);
        (level, brightness)
    };
    let (soft_level, soft_bright) = measure("hair_tilt", 0.1);
    let (edge_level, edge_bright) = measure("hair_tilt", 0.9);
    assert!(soft_level > 1e-4 && edge_level > 1e-4);
    assert!((edge_level - soft_level).abs() > soft_level * 0.02);
    let _ = soft_bright;
    let _ = edge_bright;

    let (lifted, lifted_bright) = measure("bow_engagement", 0.1);
    let (planted, planted_bright) = measure("bow_engagement", 0.9);
    assert!(planted > lifted * 1.1, "bow engagement did not raise contact force: {planted} vs {lifted}");
    assert!(lifted_bright > 0.0 && planted_bright > 0.0);
}

#[test]
fn body_air_and_string_resonance_are_audible_without_instability() {
    let dry = render_note(&[("body_air", 0.0)], 64, 24_000);
    let air = render_note(&[("body_air", 1.0)], 64, 24_000);
    let ratio = |x: &[f64]| {
        let tail = &x[9_600..];
        let r = rms(tail);
        let d = rms(&tail.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        d / r.max(1e-9)
    };
    assert!(air.iter().all(|x| x.is_finite()));
    assert!(ratio(&air) > ratio(&dry) * 1.02, "body/air blend did not add presence");

    let with_ring = render_note(&[("string_resonance", 1.0)], 64, 48_000);
    let no_ring = render_note(&[("string_resonance", 0.0)], 64, 48_000);
    let max_diff = with_ring.iter().zip(&no_ring).fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff > 1e-3, "string resonance control was inaudible: {max_diff}");
}

#[test]
fn performance_profiles_change_render_and_preserve_stored_controls() {
    let render = |profile: f64| {
        let mut violin = waveguide(Violin::new());
        set(&mut violin, "humanize", 0.0);
        set(&mut violin, "performance_profile", profile);
        set(&mut violin, "string_resonance", 1.0);
        assert_eq!(Device::param(&violin, p::STRING_RESONANCE), Some(1.0), "profile rewrote a stored control");
        assert_eq!(Device::param(&violin, p::PERFORMANCE_PROFILE), Some(profile));
        Device::reset(&mut violin);
        Device::event(&mut violin, NoteEvent::On { key: 64, velocity: 0.8 });
        mono(&render(&mut violin, 36_000))
    };
    let dry = render(2.0);
    let expressive = render(3.0);
    let max_diff = dry.iter().zip(&expressive).fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff > 1e-3, "profile change was inaudible: {max_diff}");
}

#[test]
fn chord_roll_staggers_attacks_in_order() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "humanize", 0.0);
    set(&mut violin, "bow_noise", 0.0);
    set(&mut violin, "chord_roll", 0.10);
    set(&mut violin, "auto_bow", 0.0);
    set(&mut violin, "string_resonance", 0.0);
    Device::reset(&mut violin);
    Device::event(&mut violin, NoteEvent::On { key: 55, velocity: 0.8 });
    Device::event(&mut violin, NoteEvent::On { key: 64, velocity: 0.8 });
    let out = mono(&render(&mut violin, 14_000));
    let early = &out[1_000..4_500];
    let late = &out[6_000..11_000];
    let g_early = magnitude(early, midi_hz(55), SR);
    let e_early = magnitude(early, midi_hz(64), SR);
    let g_late = magnitude(late, midi_hz(55), SR);
    let e_late = magnitude(late, midi_hz(64), SR);
    assert!(g_early > e_early * 2.0, "rolled second note started too early: G {g_early} E {e_early}");
    assert!(e_late > e_early * 2.0 && g_late > 0.0, "rolled second note did not start later: E {e_late}");
}

#[test]
fn sustained_slur_and_detached_renders_are_distinct() {
    // Sustained cantabile: a held note with gentle vibrato and pressure coupling stays steady.
    let mut sustained = waveguide(Violin::new());
    set(&mut sustained, "performance_profile", 1.0);
    set(&mut sustained, "humanize", 0.0);
    set(&mut sustained, "vibrato_depth", 12.0);
    set(&mut sustained, "pressure_vibrato", 0.5);
    Device::event(&mut sustained, NoteEvent::On { key: 69, velocity: 0.8 });
    let held = mono(&render(&mut sustained, 48_000));
    let steady = rms(&held[12_000..44_000]);
    assert!(steady > 0.01 && steady.is_finite(), "sustained cantabile too weak: {steady}");

    // Slur: a same-string overlapping transition keeps energy through the shift.
    let mut slur = waveguide(Violin::new());
    set(&mut slur, "humanize", 0.0);
    set(&mut slur, "legato_time", 0.12);
    Device::event(&mut slur, NoteEvent::On { key: 69, velocity: 0.8 });
    let before = mono(&render(&mut slur, 24_000));
    Device::event(&mut slur, NoteEvent::On { key: 72, velocity: 0.8 });
    let after = mono(&render(&mut slur, 24_000));
    let mut slurred = before.clone();
    slurred.extend(after);
    let slur_window = &slurred[22_000..26_000];
    let slur_min = slur_window.chunks(240).map(rms).fold(f64::INFINITY, f64::min);
    assert!(slur_min > steady * 0.15, "slur dropped energy through the transition: {slur_min}");
    let slur_tail = &slurred[36_000..];
    assert!(
        magnitude(slur_tail, midi_hz(72), SR) > magnitude(slur_tail, midi_hz(69), SR) * 1.5,
        "slur did not arrive at the new pitch"
    );

    // Detached: a note-off gap separates two strokes with a re-attacked onset.
    let mut detached = waveguide(Violin::new());
    set(&mut detached, "humanize", 0.0);
    set(&mut detached, "release", 0.06);
    Device::event(&mut detached, NoteEvent::On { key: 69, velocity: 0.8 });
    let first = mono(&render(&mut detached, 24_000));
    Device::event(&mut detached, NoteEvent::Off { key: 69, velocity: 0.4 });
    let gap = mono(&render(&mut detached, 12_000));
    Device::event(&mut detached, NoteEvent::On { key: 69, velocity: 0.8 });
    let second = mono(&render(&mut detached, 12_000));
    assert!(rms(&first[12_000..]) > steady * 0.2);
    let gap_min = gap[3_000..].chunks(240).map(rms).fold(f64::INFINITY, f64::min);
    assert!(gap_min < rms(&first[12_000..]) * 0.5, "detached gap never released");
    let second_early = rms(&second[600..2_400]);
    assert!(second_early > gap_min * 3.0, "second detached stroke did not re-attack");
}

#[test]
fn repeating_a_body_knock_value_does_not_retrigger_the_body() {
    let mut violin = waveguide(Violin::new());
    set(&mut violin, "body_knock", 0.6);
    Device::reset(&mut violin);
    assert!(violin.engine.is_idle());
    let index = INFO.param_index("body_knock").expect("body_knock");
    Device::set_param(&mut violin, index, 0.6);
    assert!(violin.engine.is_idle(), "setting the same body_knock value retriggered the knock");
    Device::set_param(&mut violin, index, 0.7);
    assert!(!violin.engine.is_idle(), "moving body_knock did not trigger a knock");
}

#[test]
fn custom_profile_sounding_point_seeds_the_device_parameter() {
    let mut profile = violin_profile();
    profile.bow.bridge_distance_m = 0.040;
    let violin = waveguide(Violin::with_profile(48_000.0, profile).expect("valid profile"));
    let index = INFO.param_index("bridge_distance").expect("bridge_distance");
    assert!((violin.param(index) - 40.0).abs() < 1e-9);
}

#[test]
fn engine_choice_defaults_to_spectral_and_switches_to_waveguide_and_back() {
    let mut violin = Violin::new();
    let engine = INFO.param_index("engine").expect("engine parameter");
    assert_eq!(Device::param(&violin, engine), Some(1.0), "Spectral is the default engine");
    Device::event(&mut violin, NoteEvent::On { key: 69, velocity: 0.8 });
    let spectral = render(&mut violin, 24_000);
    assert!(spectral.iter().all(|value| value.is_finite()));
    let spectral_rms = rms(&mono(&spectral));
    assert!(spectral_rms > 1.0e-4, "spectral engine was silent: {spectral_rms}");

    // Switching while a note is held clears the engines cleanly.
    set(&mut violin, "engine", 0.0);
    let cleared = render(&mut violin, 4_800);
    assert!(cleared.iter().all(|value| value.is_finite()));
    Device::event(&mut violin, NoteEvent::On { key: 62, velocity: 0.8 });
    let waveguide_sound = render(&mut violin, 24_000);
    let waveguide_rms = rms(&mono(&waveguide_sound));
    assert!(waveguide_rms > 1.0e-4, "waveguide engine was silent after switch: {waveguide_rms}");

    set(&mut violin, "engine", 1.0);
    Device::event(&mut violin, NoteEvent::On { key: 55, velocity: 0.8 });
    let again = render(&mut violin, 24_000);
    assert!(again.iter().all(|value| value.is_finite()));
    assert!(rms(&mono(&again)) > 1.0e-4, "spectral engine was silent after switching back");
}
