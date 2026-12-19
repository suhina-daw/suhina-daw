// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::conformance_test;
use suhina_device_api::{NoteExpressionKind, NoteIdAllocator, controller};

conformance_test!(Subtractive::with_rate);

const SR: f64 = 48_000.0;

fn set(device: &mut Subtractive, id: &str, value: f64) {
    let index = INFO.param_index(id).expect("parameter id");
    device.set_param(index, value);
}

fn render(device: &mut Subtractive, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    out
}

fn render_with_tempo(device: &mut Subtractive, frames: usize, tempo: f64, playing: bool) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    let mut beat = 0.0;
    for block in out.chunks_mut(512) {
        let frames_in_block = block.len() / 2;
        let context = ProcessContext { tempo, beat, playing };
        device.process(&context, block);
        if playing {
            beat += frames_in_block as f64 * tempo / 60.0 / SR;
        }
    }
    out
}

fn left(samples: &[f32]) -> Vec<f64> {
    samples.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect()
}

fn right(samples: &[f32]) -> Vec<f64> {
    samples.as_chunks::<2>().0.iter().map(|f| f64::from(f[1])).collect()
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
    let (mut re, mut im) = (0.0, 0.0);
    let mut weight = 0.0;
    for (i, &x) in signal.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos();
        let phase = std::f64::consts::TAU * hz * i as f64 / sample_rate;
        re += x * w * phase.cos();
        im += x * w * phase.sin();
        weight += w;
    }
    if weight <= 0.0 { 0.0 } else { 2.0 * re.hypot(im) / weight }
}

/// A clean, steady, mostly bypassed sound for isolated tests.
fn clean(device: &mut Subtractive) {
    for (id, value) in [
        ("osc1_on", 1.0),
        ("osc1_wave", 4.0),
        ("osc1_oct", 0.0),
        ("osc1_shape", 0.0),
        ("osc1_shape_mod_src", 0.0),
        ("osc1_shape_mod_amount", 0.0),
        ("osc1_gain", 0.0),
        ("osc1_to_filter", 0.0),
        ("osc2_on", 0.0),
        ("noise_on", 0.0),
        ("sub_on", 0.0),
        ("sub_to_filter", 1.0),
        ("sub_gain", -12.0),
        ("sub_oct", -1.0),
        ("pitch_mod1_src", 0.0),
        ("pitch_mod1_amount", 0.0),
        ("pitch_mod2_src", 0.0),
        ("pitch_mod2_amount", 0.0),
        ("filter_mod1_src", 0.0),
        ("filter_mod1_amount", 0.0),
        ("filter_mod2_src", 0.0),
        ("filter_mod2_amount", 0.0),
        ("env1_attack", 0.001),
        ("env1_decay", 0.1),
        ("env1_sustain", 1.0),
        ("env1_release", 0.05),
        ("env2_cycling", 0.0),
        ("lfo_on", 1.0),
        ("lfo_amount", 0.0),
        ("lfo_amount_mod_src", 0.0),
        ("lfo_amount_mod_amount", 0.0),
        ("lfo2_on", 0.0),
        ("lfo2_amount", 0.0),
        ("lfo2_amount_mod_src", 0.0),
        ("lfo2_amount_mod_amount", 0.0),
        ("mod1_src", 0.0),
        ("mod1_dst", 0.0),
        ("mod1_amount", 0.0),
        ("mod2_src", 0.0),
        ("mod2_dst", 0.0),
        ("mod2_amount", 0.0),
        ("mod3_src", 0.0),
        ("mod3_dst", 0.0),
        ("mod3_amount", 0.0),
        ("voice_mode", 0.0),
        ("voices", 2.0),
        ("mono_thickness", 0.0),
        ("stereo_spread", 0.0),
        ("unison_strength", 0.0),
        ("legato", 0.0),
        ("glide", 0.0),
        ("variation", 0.0),
        ("variation_seed", 1.0),
        ("transpose", 0.0),
        ("pitch_bend_range", 2.0),
        ("note_pb", 1.0),
        ("volume", 0.0),
        ("vel_to_vol", 0.0),
    ] {
        set(device, id, value);
    }
    device.reset();
}

fn play_clean(device: &mut Subtractive, key: u8, frames: usize) -> Vec<f64> {
    device.event(NoteEvent::On { key, velocity: 0.8 });
    let out = render(device, frames);
    left(&out)
}

#[test]
fn default_patch_uses_saw_shape_zero_and_sine_one_octave_down() {
    let default = |id: &str| INFO.params.iter().find(|p| p.id == id).expect("parameter").default;
    assert_eq!(default("osc1_wave"), 4.0, "Osc 1 Saw");
    assert_eq!(default("osc1_shape"), 0.0, "Osc 1 Shape 0%");
    assert_eq!(default("osc2_wave"), 0.0, "Osc 2 Sine");
    assert_eq!(default("osc2_oct"), -1.0, "Osc 2 one octave down");
    assert_eq!(default("lfo_on"), 1.0, "LFO on by default");
    let device = Subtractive::new();
    for id in ["osc1_wave", "osc1_shape", "osc2_wave", "osc2_oct", "lfo_on"] {
        let index = INFO.param_index(id).expect("parameter index");
        assert_eq!(device.param(index), Some(default(id)), "{id}");
    }
}

#[test]
fn default_patch_plays_and_releases() {
    let mut device = Subtractive::new();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let out = render(&mut device, 4_800);
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.01 && peak.is_finite(), "peak {peak}");
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut device, 96_000);
    assert!(tail.iter().skip(tail.len() - 4096).all(|v| v.abs() < 1e-4), "note did not release");
}

#[test]
fn tuning_is_equal_tempered_at_a4() {
    let mut device = Subtractive::new();
    clean(&mut device);
    let out = play_clean(&mut device, 69, 24_000);
    let tail = &out[4_000..];
    let a4 = magnitude(tail, 440.0, SR);
    let sharp = magnitude(tail, 466.16, SR);
    assert!(a4 > 0.05, "A4 magnitude {a4}");
    assert!(a4 > sharp * 10.0, "A4 {a4} vs sharp {sharp}");
}

#[test]
fn every_oscillator_shape_changes_the_wave_and_stays_clean() {
    for wave in 0..7 {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", wave as f64);
        set(&mut device, "osc1_shape", 0.15);
        device.reset();
        let a = play_clean(&mut device, 57, 8_000);
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", wave as f64);
        set(&mut device, "osc1_shape", 0.85);
        device.reset();
        let b = play_clean(&mut device, 57, 8_000);
        assert!(a.iter().all(|v| v.is_finite()) && b.iter().all(|v| v.is_finite()));
        let diff: f64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 20.0, "wave {wave}: Shape made little difference ({diff})");
        assert!(rms(&a[2_000..]) > 0.01 && rms(&b[2_000..]) > 0.01, "wave {wave} is silent");
    }
}

#[test]
fn shape_modulation_moves_the_shape_from_zero() {
    let mut plain = Subtractive::new();
    clean(&mut plain);
    set(&mut plain, "osc1_wave", 0.0);
    set(&mut plain, "osc1_shape", 0.0);
    set(&mut plain, "osc1_shape_mod_src", 1.0); // Env 1
    set(&mut plain, "osc1_shape_mod_amount", 0.0);
    plain.reset();
    let a = play_clean(&mut plain, 60, 4_800);

    let mut moved = Subtractive::new();
    clean(&mut moved);
    set(&mut moved, "osc1_wave", 0.0);
    set(&mut moved, "osc1_shape", 0.0);
    set(&mut moved, "osc1_shape_mod_src", 1.0);
    set(&mut moved, "osc1_shape_mod_amount", 0.9);
    moved.reset();
    let b = play_clean(&mut moved, 60, 4_800);
    let diff: f64 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
    assert!(diff > 10.0, "shape modulation did nothing ({diff})");
}

#[test]
fn noise_is_available_and_has_its_own_gain() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "osc1_on", 0.0);
    set(&mut device, "noise_on", 1.0);
    set(&mut device, "noise_gain", -6.0);
    device.reset();
    let out = play_clean(&mut device, 60, 8_000);
    assert!(rms(&out[2_000..]) > 0.02, "noise is silent");
    set(&mut device, "noise_gain", -70.6);
    device.reset();
    let quiet = play_clean(&mut device, 60, 8_000);
    let peak = quiet.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(peak < 1e-6, "noise at minimum gain is not silent: {peak}");
}

#[test]
fn oscillator_routing_and_gain_staging_distort_the_filtered_path() {
    // Filtered vs bypassed: with the filter at 200 Hz the bypassed saw keeps its harmonics.
    let mut bypassed = Subtractive::new();
    clean(&mut bypassed);
    set(&mut bypassed, "filter_freq", 200.0);
    set(&mut bypassed, "filter_res", 0.0);
    set(&mut bypassed, "osc1_to_filter", 0.0);
    bypassed.reset();
    let bypass = play_clean(&mut bypassed, 57, 12_000);

    let mut filtered = Subtractive::new();
    clean(&mut filtered);
    set(&mut filtered, "filter_freq", 200.0);
    set(&mut filtered, "filter_res", 0.0);
    set(&mut filtered, "osc1_to_filter", 1.0);
    filtered.reset();
    let filtered_out = play_clean(&mut filtered, 57, 12_000);
    let high = magnitude(&bypass[4_000..], 880.0, SR);
    let filtered_high = magnitude(&filtered_out[4_000..], 880.0, SR);
    assert!(high > 0.02 && filtered_high < high * 0.2, "bypass {high} filtered {filtered_high}");

    // Saturation: pushing the filtered sine into the filter adds odd harmonics.
    let harmonics = |gain: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", 0.0);
        set(&mut device, "osc1_to_filter", 1.0);
        set(&mut device, "osc1_gain", gain);
        set(&mut device, "filter_freq", 20_000.0);
        set(&mut device, "filter_res", 0.0);
        set(&mut device, "filter_type", 0.0);
        device.reset();
        let out = play_clean(&mut device, 69, 24_000);
        let window = &out[8_000..];
        let fundamental = magnitude(window, 440.0, SR);
        let third = magnitude(window, 1_320.0, SR);
        third / fundamental.max(1e-9)
    };
    let clean_ratio = harmonics(-30.0);
    let driven_ratio = harmonics(6.0);
    assert!(driven_ratio > clean_ratio * 4.0, "clean {clean_ratio} driven {driven_ratio}");
}

#[test]
fn filter_modes_shape_the_same_source_differently() {
    let render_type = |kind: f64, cutoff: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_to_filter", 1.0);
        set(&mut device, "filter_type", kind);
        set(&mut device, "filter_freq", cutoff);
        set(&mut device, "filter_res", 0.25);
        device.reset();
        play_clean(&mut device, 57, 12_000)
    };
    let rendered: Vec<Vec<f64>> = (0..5).map(|kind| render_type(f64::from(kind), 600.0)).collect();
    for (kind, output) in rendered.iter().enumerate() {
        assert!(rms(&output[4_000..]) > 0.01, "mode {kind} is silent");
    }
    // The 24 dB low-pass cuts highs more than the 12 dB low-pass.
    let high = |output: &[f64]| magnitude(&output[4_000..], 2_400.0, SR);
    assert!(
        high(&rendered[4]) < high(&rendered[0]) * 0.5,
        "24 dB mode is not steeper: {} vs {}",
        high(&rendered[4]),
        high(&rendered[0])
    );
    for first in 0..rendered.len() {
        for second in first + 1..rendered.len() {
            let diff: f64 = rendered[first].iter().zip(&rendered[second]).map(|(a, b)| (a - b).abs()).sum();
            assert!(diff > 5.0, "filter modes {first} and {second} sound the same");
        }
    }
}

#[test]
fn high_resonance_self_oscillates_without_oscillators() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "osc1_on", 0.0);
    set(&mut device, "filter_type", 0.0);
    set(&mut device, "filter_freq", 440.0);
    set(&mut device, "filter_res", 1.1);
    set(&mut device, "filter_key", 1.0);
    set(&mut device, "env1_attack", 0.001);
    set(&mut device, "env1_sustain", 1.0);
    set(&mut device, "volume", 0.0);
    device.reset();
    let out = play_clean(&mut device, 60, 96_000);
    let tail = &out[48_000..];
    assert!(tail.iter().all(|v| v.is_finite() && v.abs() < 2.0), "self-oscillation is unbounded");
    let level = rms(tail);
    assert!(level > 0.001, "self-oscillation stayed silent: {level}");
    let near = (380..=500).step_by(2).map(|hz| magnitude(tail, f64::from(hz), SR)).fold(0.0f64, f64::max);
    assert!(near > 0.01, "self-oscillation is not near its cutoff: {near}");
}

#[test]
fn envelopes_and_release_shape_the_note() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "env1_attack", 0.2);
    set(&mut device, "env1_decay", 1.0);
    set(&mut device, "env1_sustain", 0.0);
    set(&mut device, "env1_release", 0.02);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 1.0 });
    let out = left(&render(&mut device, 48_000));
    let early = rms(&out[..1_000]);
    let peak = rms(&out[8_400..11_400]);
    let late = rms(&out[40_000..]);
    assert!(peak > early * 1.5, "attack did not rise: {early} {peak}");
    assert!(late < peak * 0.5, "decay did not fall: {peak} {late}");
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = left(&render(&mut device, 4_800));
    assert!(rms(&tail[3_000..]) < 0.005, "release did not finish");
}

#[test]
fn env2_cycling_and_all_lfo_shapes_modulate_sound() {
    // Cycling Env routed to main volume creates periodic amplitude movement.
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "env2_cycling", 1.0);
    set(&mut device, "env2_rate_mode", 0.0);
    set(&mut device, "env2_rate", 8.0);
    set(&mut device, "mod1_src", 2.0); // Env 2
    set(&mut device, "mod1_dst", 11.0); // Main Volume
    set(&mut device, "mod1_amount", -0.8);
    device.reset();
    let out = play_clean(&mut device, 60, 24_000);
    let windows: Vec<f64> = out[6_000..].as_chunks::<1_000>().0.iter().map(|chunk| rms(chunk)).collect();
    let high = windows.iter().copied().fold(0.0f64, f64::max);
    let low = windows.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(high > low * 2.0, "cycling envelope did not modulate volume: {low}..{high}");

    // Every LFO wave shapes the modulation. A square wave into volume gives two states.
    for wave in 0..9 {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "lfo_wave", wave as f64);
        set(&mut device, "lfo_rate", 12.0);
        set(&mut device, "lfo_amount", 1.0);
        set(&mut device, "mod1_src", 3.0); // LFO
        set(&mut device, "mod1_dst", 11.0); // Main Volume
        set(&mut device, "mod1_amount", -0.7);
        device.reset();
        let out = play_clean(&mut device, 60, 24_000);
        let windows: Vec<f64> = out[1_200..20_000].as_chunks::<400>().0.iter().map(|chunk| rms(chunk)).collect();
        let high = windows.iter().copied().fold(0.0f64, f64::max);
        let low = windows.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(high > low * 1.2, "LFO wave {wave} did not modulate: {low}..{high}");
    }
}

/// A bare Osc 2 sine an octave down, bypassing the filter, for isolating LFO modulation.
fn sine_sub_osc2(device: &mut Subtractive) {
    clean(device);
    set(device, "osc1_on", 0.0);
    set(device, "osc2_on", 1.0);
    set(device, "osc2_wave", 0.0);
    set(device, "osc2_oct", -1.0);
    set(device, "osc2_detune", 0.0);
    set(device, "osc2_gain", 0.0);
    set(device, "osc2_to_filter", 0.0);
    set(device, "lfo_wave", 0.0);
    set(device, "lfo_rate", 4.0);
}

/// Turning LFO Amount to zero or switching the LFO off leaves Osc 2 unmodulated, including
/// through both the matrix's Osc 2 Detune destination and the local pitch modulation slots.
#[test]
fn lfo_amount_zero_and_lfo_off_leave_osc2_alone() {
    let render = |route: u8, amount: f64, on: f64, amount_mod: f64| {
        let mut device = Subtractive::new();
        sine_sub_osc2(&mut device);
        match route {
            1 => {
                set(&mut device, "mod1_src", 3.0); // LFO
                set(&mut device, "mod1_dst", 4.0); // Osc 2 Detune
                set(&mut device, "mod1_amount", 0.5);
            }
            2 => {
                set(&mut device, "pitch_mod1_src", 3.0); // LFO
                set(&mut device, "pitch_mod1_amount", 0.25);
            }
            _ => {}
        }
        set(&mut device, "lfo_amount", amount);
        set(&mut device, "lfo_on", on);
        set(&mut device, "lfo_amount_mod_src", 1.0); // Env 1
        set(&mut device, "lfo_amount_mod_amount", amount_mod);
        device.reset();
        play_clean(&mut device, 60, 8_000)
    };
    let plain = render(0, 0.0, 1.0, 0.0);
    for route in [1, 2] {
        let zero = render(route, 0.0, 1.0, 0.0);
        assert_eq!(zero, plain, "route {route}: LFO Amount 0 still changed Osc 2");
        let active = render(route, 1.0, 1.0, 0.0);
        let diff: f64 = active.iter().zip(&plain).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "route {route}: an active LFO did not modulate Osc 2 ({diff})");
        let off = render(route, 1.0, 0.0, 0.0);
        assert_eq!(off, plain, "route {route}: LFO Off still modulated Osc 2");
        let off_with_mod = render(route, 1.0, 0.0, 1.0);
        assert_eq!(off_with_mod, plain, "route {route}: LFO Off still let Amount Mod through");
    }
}

#[test]
fn ratio_mode_lfo_produces_audio_rate_pitch_sidebands() {
    let render_fm = |amount: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", 0.0);
        set(&mut device, "pitch_mod1_src", 3.0); // LFO
        set(&mut device, "pitch_mod1_amount", amount);
        set(&mut device, "lfo_rate_mode", 1.0); // Ratio
        set(&mut device, "lfo_ratio", 2.0);
        set(&mut device, "lfo_wave", 0.0); // Sine
        set(&mut device, "lfo_amount", 1.0);
        device.reset();
        play_clean(&mut device, 69, 24_000)
    };
    let plain = render_fm(0.0);
    let fm = render_fm(0.25);
    let sideband_plain = magnitude(&plain[4_000..], 440.0 * 3.0, SR);
    let sideband_fm = magnitude(&fm[4_000..], 440.0 * 3.0, SR);
    assert!(sideband_fm > sideband_plain * 10.0, "FM sideband did not appear: {sideband_plain} -> {sideband_fm}");
}

#[test]
fn lfo_sync_follows_tempo_and_rate_modulation_moves_it() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "lfo_wave", 4.0); // square
    set(&mut device, "lfo_rate_mode", 3.0); // sync
    set(&mut device, "lfo_sync", 10.0); // 1/8
    set(&mut device, "lfo_amount", 1.0);
    set(&mut device, "mod1_src", 3.0);
    set(&mut device, "mod1_dst", 11.0);
    set(&mut device, "mod1_amount", -1.0);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let out = render_with_tempo(&mut device, 24_000, 120.0, true);
    let windows: Vec<f64> = out[6_000..]
        .as_chunks::<600>()
        .0
        .iter()
        .map(|chunk| chunk.iter().map(|v| f64::from(*v)).sum::<f64>().abs())
        .collect();
    let high = windows.iter().copied().fold(0.0f64, f64::max);
    let low = windows.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(high > low * 2.0, "synced LFO did not toggle: {low}..{high}");

    let a = render_with_tempo(&mut device, 8_000, 120.0, true);
    let mut moved = Subtractive::new();
    clean(&mut moved);
    set(&mut moved, "lfo_wave", 4.0);
    set(&mut moved, "lfo_rate_mode", 3.0);
    set(&mut moved, "lfo_sync", 10.0);
    set(&mut moved, "lfo_amount", 1.0);
    set(&mut moved, "mod1_src", 3.0);
    set(&mut moved, "mod1_dst", 11.0);
    set(&mut moved, "mod1_amount", -1.0);
    set(&mut moved, "mod2_src", 1.0);
    set(&mut moved, "mod2_dst", 9.0);
    set(&mut moved, "mod2_amount", 0.8);
    moved.reset();
    moved.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let b = render_with_tempo(&mut moved, 8_000, 120.0, true);
    let diff: f64 = a.iter().zip(&b).map(|(x, y)| (f64::from(*x) - f64::from(*y)).abs()).sum();
    assert!(diff > 1.0, "LFO Rate modulation changed nothing ({diff})");
}

#[test]
fn voice_modes_spend_the_expected_number_of_voices() {
    // Stereo: two voices, left and right differ.
    let mut stereo = Subtractive::new();
    set(&mut stereo, "voice_mode", 2.0);
    set(&mut stereo, "stereo_spread", 1.0);
    stereo.reset();
    stereo.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(voice_count(&stereo), 2);
    let out = render(&mut stereo, 4_800);
    let (l, r) = (left(&out), right(&out));
    let diff: f64 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f64>();
    assert!(diff > 1.0, "Stereo mode is not stereo ({diff})");

    // Unison: four voices.
    let mut unison = Subtractive::new();
    set(&mut unison, "voice_mode", 3.0);
    set(&mut unison, "unison_strength", 0.8);
    unison.reset();
    unison.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(voice_count(&unison), 4);

    // Mono: four voices, thickness 0 uses only the first audibly.
    let mut mono = Subtractive::new();
    set(&mut mono, "voice_mode", 1.0);
    set(&mut mono, "mono_thickness", 0.0);
    mono.reset();
    mono.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(voice_count(&mono), 4);
    let levels: Vec<f32> = mono.voices.iter().map(|v| v.level).collect();
    assert!((levels[0] - 1.0).abs() < 1e-6 && levels[1] == 0.0 && levels[2] == 0.0 && levels[3] == 0.0);

    // Poly: one voice per note.
    let mut poly = Subtractive::new();
    poly.reset();
    poly.event(NoteEvent::On { key: 60, velocity: 0.8 });
    poly.event(NoteEvent::On { key: 64, velocity: 0.8 });
    assert_eq!(voice_count(&poly), 2);
}

#[test]
fn mono_legato_retunes_without_retriggering_and_glides() {
    let mut device = Subtractive::new();
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 1.0);
    set(&mut device, "glide", 0.2);
    set(&mut device, "mono_thickness", 0.5);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 4_800);
    let before = device.voices.iter().find(|v| v.is_held()).expect("held mono voice").env1.value();
    assert!(before > 0.2, "mono voice did not sound: {before}");
    let pitch_before = device.voices.iter().find(|v| v.is_held()).expect("held").pitch_now;
    device.event(NoteEvent::On { key: 72, velocity: 0.8 });
    let after = device.voices.iter().find(|v| v.is_held()).expect("held mono voice").env1.value();
    assert!((after - before).abs() < 1e-6, "legato reset the envelope: {before} -> {after}");
    let pitch_at_start = device.voices.iter().find(|v| v.is_held()).expect("held").pitch_now;
    assert!((pitch_at_start - pitch_before).abs() < 1e-6, "glide jumped immediately");
    let _ = render(&mut device, 4_800);
    let pitch_mid = device.voices.iter().find(|v| v.is_held()).expect("held").pitch_now;
    assert!(pitch_mid > pitch_before + 1.0 && pitch_mid < 72.0, "glide did not move: {pitch_mid}");
    let _ = render(&mut device, 12_000);
    let pitch_end = device.voices.iter().find(|v| v.is_held()).expect("held").pitch_now;
    assert!((pitch_end - 72.0).abs() < 0.01, "glide did not arrive: {pitch_end}");
}

#[test]
fn voice_stealing_keeps_the_voice_budget_and_bounds_output() {
    let mut device = Subtractive::new();
    set(&mut device, "voices", 0.0); // 4 voices
    device.reset();
    for key in 48..60u8 {
        device.event(NoteEvent::On { key, velocity: 0.8 });
        let _ = render(&mut device, 400);
        assert!(voice_count(&device) <= 4, "key {key}: {} voices", voice_count(&device));
    }
    let held: Vec<u8> = device.voices.iter().filter(|v| v.is_held()).map(|v| v.key).collect();
    assert_eq!(held.len(), 4, "held keys {held:?}");
    assert!(held.contains(&59) && !held.contains(&48), "oldest voices were not stolen: {held:?}");
    let out = render(&mut device, 4_800);
    assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.01));
}

#[test]
fn sustain_pedal_holds_released_notes_until_lifted() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "env1_release", 0.02);
    device.reset();
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 0.9 });
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 4_800);
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let held = render(&mut device, 12_000);
    assert!(rms(&left(&held)[6_000..]) > 0.001, "sustain pedal did not hold the note");
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 0.0 });
    let tail = left(&render(&mut device, 24_000));
    assert!(rms(&tail[18_000..]) < 1e-4, "lifting the pedal did not release the note");
}

#[test]
fn sustain_pedal_holds_identified_notes_until_lifted() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "env1_release", 0.02);
    device.reset();
    let mut ids = NoteIdAllocator::new(50).expect("allocator");
    let id = ids.allocate().expect("id");
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 0.9 });
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("identified on");
    let _ = render(&mut device, 2_400);
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
        .expect("identified off");
    let held = render(&mut device, 12_000);
    assert!(rms(&left(&held)[6_000..]) > 0.001, "sustain pedal did not hold the identified note");
    device.event(NoteEvent::Controller { number: controller::SUSTAIN, value: 0.0 });
    let tail = render(&mut device, 24_000);
    assert!(rms(&left(&tail)[18_000..]) < 1e-4, "lifting the pedal did not release the identified note");
    let mut drained = [None; 4];
    assert!(
        device.note_instances().expect("instances").drain_finished(&mut drained) >= 1,
        "released identified note did not retire"
    );
}

#[test]
fn variation_offsets_are_deterministic_per_serial_and_slot() {
    let render_variation = |seed: f64, variation: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "variation", variation);
        set(&mut device, "variation_seed", seed);
        device.reset();
        play_clean(&mut device, 60, 4_800)
    };
    let a = render_variation(1.0, 1.0);
    let b = render_variation(1.0, 1.0);
    let c = render_variation(2.0, 1.0);
    let zero = render_variation(1.0, 0.0);
    assert_eq!(a, b, "the same serial did not reproduce the same offsets");
    let diff_seed: f64 = a.iter().zip(&c).map(|(x, y)| (x - y).abs()).sum();
    let diff_zero: f64 = a.iter().zip(&zero).map(|(x, y)| (x - y).abs()).sum();
    assert!(diff_seed > 1.0, "changing the serial changed nothing ({diff_seed})");
    assert!(diff_zero > 1.0, "Variation at 100% matched Variation at 0% ({diff_zero})");
}

#[test]
fn identified_notes_keep_expression_and_retire_only_when_finished() {
    let mut device = Subtractive::new();
    clean(&mut device);
    device.reset();
    let mut ids = NoteIdAllocator::new(1).expect("allocator");
    let id = ids.allocate().expect("id");
    let expression = NoteExpressionState::new(0.0, 0.0, 0.5).expect("neutral");
    let _ = device
        .note_instances()
        .expect("note instances supported")
        .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression });
    assert_eq!(voice_count(&device), 1);
    // Duplicate identity is refused without disturbing the sounding voice.
    let duplicate = device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::On { key: 64, velocity: 0.8, expression });
    assert_eq!(duplicate, Err(NoteInstanceDispatchError::AlreadyActive));
    assert_eq!(voice_count(&device), 1);
    // Per-note expression updates only the addressed voice.
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pitch, value: 2.0 })
        .expect("expression");
    let voice = device.voices.iter().find(|v| v.instance == Some(id)).expect("voice");
    assert!((voice.expression.value(NoteExpressionKind::Pitch) - 2.0).abs() < 1e-9);
    let out = render(&mut device, 4_800);
    assert!(rms(&left(&out)[2_000..]) > 0.001);
    // Release, then render the release; retirement arrives once finished.
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
        .expect("off");
    let mut drained = [None; 4];
    assert_eq!(device.note_instances().expect("instances").drain_finished(&mut drained), 0);
    let _ = render(&mut device, 96_000);
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained[..count].contains(&Some(id)), "id was not retired: {drained:?}");
    let unknown = device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pressure, value: 0.5 });
    assert_eq!(unknown, Err(NoteInstanceDispatchError::UnknownInstance));
}

#[test]
fn identified_choke_silences_and_retires_at_once() {
    let mut device = Subtractive::new();
    let mut ids = NoteIdAllocator::new(2).expect("allocator");
    let id = ids.allocate().expect("id");
    let expression = NoteExpressionState::NEUTRAL;
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression })
        .expect("on");
    let _ = render(&mut device, 2_400);
    device.note_instances().expect("instances").event(id, NoteInstanceEvent::Choke { key: 60 }).expect("choke");
    let out = render(&mut device, 4_800);
    assert!(out.iter().all(|v| v.abs() < 1e-6), "choke left sound behind");
    let mut drained = [None; 4];
    assert!(device.note_instances().expect("instances").drain_finished(&mut drained) >= 1);
}

#[test]
fn identified_mono_notes_leave_no_stale_mono_stack() {
    for legato in [0.0, 1.0] {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "voice_mode", 1.0);
        set(&mut device, "legato", legato);
        set(&mut device, "mono_thickness", 0.5);
        set(&mut device, "env1_release", 0.01);
        device.reset();
        let mut ids = NoteIdAllocator::new(30 + legato as u64).expect("allocator");
        let id = ids.allocate().expect("id");
        device
            .note_instances()
            .expect("instances")
            .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
            .expect("identified on");
        let _ = render(&mut device, 2_400);
        device
            .note_instances()
            .expect("instances")
            .event(id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
            .expect("identified off");
        let _ = render(&mut device, 4_800);
        assert_eq!(voice_count(&device), 0, "legato {legato}: identified tail did not finish");
        device.event(NoteEvent::On { key: 64, velocity: 0.8 });
        let out = render(&mut device, 2_400);
        assert!(rms(&left(&out)[200..]) > 0.001, "legato {legato}: ordinary note after an identified note was silent");
        device.event(NoteEvent::Off { key: 64, velocity: 0.0 });
        let tail = render(&mut device, 4_800);
        assert!(rms(&left(&tail)[4_000..]) < 1e-4, "legato {legato}: ordinary note after an identified note stuck");
    }
}

#[test]
fn ordinary_note_off_does_not_release_identified_voices() {
    for (mode, label) in [(0.0, "Poly"), (1.0, "Mono")] {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "voice_mode", mode);
        set(&mut device, "env1_release", 0.01);
        device.reset();
        let mut ids = NoteIdAllocator::new(40 + mode as u64).expect("allocator");
        let id = ids.allocate().expect("id");
        device
            .note_instances()
            .expect("instances")
            .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
            .expect("identified on");
        let _ = render(&mut device, 2_400);
        device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
        let held = render(&mut device, 4_800);
        assert!(
            device.voices.iter().any(|v| v.instance == Some(id) && v.is_playing()),
            "{label}: ordinary note-off released an identified voice"
        );
        assert!(rms(&left(&held)[2_000..]) > 0.001, "{label}: identified voice went silent");
        device
            .note_instances()
            .expect("instances")
            .event(id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
            .expect("identified off");
        let tail = render(&mut device, 4_800);
        assert!(rms(&left(&tail)[4_000..]) < 1e-4, "{label}: identified note did not release");
        let mut drained = [None; 4];
        assert!(
            device.note_instances().expect("instances").drain_finished(&mut drained) >= 1,
            "{label}: identified note did not retire"
        );
    }
}

#[test]
fn mono_thickness_zero_counts_only_the_audible_voice() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "mono_thickness", 0.0);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 2_400);
    let readouts = device.readouts().expect("readouts");
    assert_eq!(readouts[2], 1.0, "active voice count with zero thickness");
}

#[test]
fn voice_mode_shaping_controls_apply_while_sounding() {
    // Mono Thickness changes the levels and detunes of held voices.
    let mut mono = Subtractive::new();
    clean(&mut mono);
    set(&mut mono, "voice_mode", 1.0);
    set(&mut mono, "mono_thickness", 0.0);
    mono.reset();
    mono.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut mono, 1_024);
    let before: Vec<f32> = mono.voices.iter().take(4).map(|v| v.level).collect();
    assert!((before[0] - 1.0).abs() < 1e-6 && before[1..].iter().all(|&l| l == 0.0), "{before:?}");
    set(&mut mono, "mono_thickness", 1.0);
    let _ = render(&mut mono, 1_024);
    let after: Vec<f32> = mono.voices.iter().take(4).map(|v| v.level).collect();
    assert!(after[1] > 0.1 && after[1] < after[0], "mono levels did not follow Thickness: {after:?}");
    assert!(mono.voices[1].detune_cents.abs() > 1.0, "mono detune did not follow Thickness");

    // Stereo Spread changes pan and detune of a held pair.
    let mut stereo = Subtractive::new();
    clean(&mut stereo);
    set(&mut stereo, "voice_mode", 2.0);
    set(&mut stereo, "stereo_spread", 0.0);
    stereo.reset();
    stereo.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut stereo, 1_024);
    let mut pairs: Vec<(f32, f64)> =
        stereo.voices.iter().filter(|v| v.active).map(|v| (v.pan, v.detune_cents)).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(pairs.len(), 2);
    assert!((pairs[0].0 + 0.25).abs() < 1e-3 && (pairs[1].0 - 0.25).abs() < 1e-3, "{pairs:?}");
    assert!(pairs[0].1.abs() < 1e-9 && pairs[1].1.abs() < 1e-9);
    set(&mut stereo, "stereo_spread", 1.0);
    let _ = render(&mut stereo, 1_024);
    let mut pairs: Vec<(f32, f64)> =
        stereo.voices.iter().filter(|v| v.active).map(|v| (v.pan, v.detune_cents)).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!((pairs[0].0 + 1.0).abs() < 0.01 && (pairs[1].0 - 1.0).abs() < 0.01, "{pairs:?}");
    assert!((pairs[0].1 + 2.5).abs() < 0.01 && (pairs[1].1 - 2.5).abs() < 0.01, "{pairs:?}");

    // Unison Strength changes the detune of held voices.
    let mut unison = Subtractive::new();
    clean(&mut unison);
    set(&mut unison, "voice_mode", 3.0);
    set(&mut unison, "unison_strength", 0.0);
    unison.reset();
    unison.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut unison, 1_024);
    assert!(unison.voices.iter().filter(|v| v.active).all(|v| v.detune_cents == 0.0));
    set(&mut unison, "unison_strength", 1.0);
    let _ = render(&mut unison, 1_024);
    let mut detunes: Vec<f64> = unison.voices.iter().filter(|v| v.active).map(|v| v.detune_cents).collect();
    detunes.sort_by(|a, b| a.total_cmp(b));
    assert_eq!(detunes.len(), 4);
    assert!((detunes[0] + 30.0).abs() < 0.01 && (detunes[3] - 30.0).abs() < 0.01, "{detunes:?}");
}

#[test]
fn ratio_mode_lfo_and_cycling_follow_pitch_modulation() {
    let measure = |env2: bool, amount: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "lfo_rate_mode", 1.0);
        set(&mut device, "lfo_ratio", 0.25);
        set(&mut device, "lfo_wave", 0.0);
        set(&mut device, "env1_sustain", 1.0);
        if env2 {
            set(&mut device, "env2_cycling", 1.0);
            set(&mut device, "env2_rate_mode", 1.0);
            set(&mut device, "env2_ratio", 0.25);
        }
        set(&mut device, "pitch_mod1_src", 6.0); // Mod Wheel
        set(&mut device, "pitch_mod1_amount", amount);
        device.reset();
        device.event(NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
        device.event(NoteEvent::On { key: 48, velocity: 0.8 });
        let _ = render(&mut device, 480);
        let voice = device.voices.iter().find(|v| v.is_playing()).expect("playing voice");
        if env2 { voice.cyc_phase } else { voice.lfo_phase }
    };
    for env2 in [false, true] {
        let plain = measure(env2, 0.0);
        let shifted = measure(env2, 0.25); // +12 semitones doubles the ratio frequency
        assert!(plain > 0.05, "env2 {env2}: plain phase {plain}");
        assert!(shifted > plain * 1.5 && shifted < plain * 2.5, "env2 {env2}: {plain} -> {shifted}");
    }
}

#[test]
fn aliasing_of_the_bypassed_saw_is_low() {
    let mut device = Subtractive::new();
    clean(&mut device);
    device.reset();
    let out = play_clean(&mut device, 69, 48_000);
    let tail = &out[4_000..];
    let fundamental = magnitude(tail, 440.0, SR);
    let mut worst_alias = 0.0f64;
    // Harmonics above Nyquist fold back to these bins at 48 kHz for a 440 Hz saw.
    for k in 55..120 {
        let harmonic = 440.0 * f64::from(k);
        let folded = (harmonic % SR - if (harmonic / SR) as i64 % 2 == 0 { 0.0 } else { SR }).abs();
        let folded = folded.min(SR - folded);
        if (100.0..20_000.0).contains(&folded) {
            worst_alias = worst_alias.max(magnitude(tail, folded, SR));
        }
    }
    let db = 20.0 * (worst_alias / fundamental.max(1e-12)).log10();
    assert!(db < -35.0, "worst folded harmonic {db:.1} dB below the fundamental");
}

#[test]
fn readouts_report_peaks_and_active_voices() {
    let mut device = Subtractive::new();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 2_400);
    let readouts = device.readouts().expect("readouts");
    assert!(readouts[0] > -60.0 && readouts[0] <= 6.0, "peak {}", readouts[0]);
    assert_eq!(readouts[2], 1.0);
}

#[test]
fn change_of_parameters_while_sounding_does_not_explode() {
    let mut device = Subtractive::new();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 1_000);
    for (id, value) in [
        ("filter_freq", 40.0),
        ("filter_freq", 18_000.0),
        ("filter_res", 1.1),
        ("osc1_wave", 6.0),
        ("osc1_shape", 1.0),
        ("voice_mode", 3.0),
        ("volume", -70.6),
        ("volume", 0.0),
    ] {
        set(&mut device, id, value);
        let out = render(&mut device, 500);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 2.01), "{id}={value}");
    }
    device.event(NoteEvent::AllNotesOff);
    let _ = render(&mut device, 48_000);
}

#[test]
fn identified_mono_layers_retire_only_after_their_last_layer_ends() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voices", 0.0); // budget 4
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "mono_thickness", 0.0);
    set(&mut device, "env1_release", 0.01);
    device.reset();
    let mut ids = NoteIdAllocator::new(60).expect("allocator");
    let id = ids.allocate().expect("id");
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("identified on");
    let _ = render(&mut device, 2_400);
    assert_eq!(voice_count(&device), 4);
    // Slot 0 steals the held note while Mono's zero-level layers 1..3 still own it.
    set(&mut device, "voice_mode", 0.0);
    device.event(NoteEvent::On { key: 72, velocity: 0.8 });
    let mut drained = [None; 4];
    assert_eq!(
        device.note_instances().expect("instances").drain_finished(&mut drained),
        0,
        "zero-level retained layers retired early: {drained:?}"
    );
    let retained = device.voices.iter().filter(|v| v.instance == Some(id) && v.active).count();
    assert_eq!(retained, 3, "expected the three zero-level layers to stay active");
    // Raising Thickness makes those retained layers audible again.
    set(&mut device, "mono_thickness", 1.0);
    let _ = render(&mut device, 480);
    let levels: Vec<f32> =
        device.voices.iter().filter(|v| v.instance == Some(id) && v.active).map(|v| v.level).collect();
    assert_eq!(levels.len(), 3);
    assert!(levels.iter().all(|&level| level > 0.0), "retained layers stayed silent: {levels:?}");
    // A still ends through its own release and retires only after the tail is finished.
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
        .expect("off");
    let _ = render(&mut device, 12_000);
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(drained[..count].contains(&Some(id)), "A did not retire after its final layer: {drained:?}");
}

#[test]
fn identified_mono_legato_preserves_voices_and_routes_events_by_id() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 1.0);
    set(&mut device, "glide", 0.2);
    set(&mut device, "mono_thickness", 0.5);
    set(&mut device, "env1_release", 0.02);
    device.reset();
    let mut ids = NoteIdAllocator::new(61).expect("allocator");
    let id_a = ids.allocate().expect("a");
    let id_b = ids.allocate().expect("b");
    let expression_a = NoteExpressionState::new(0.0, 0.25, 0.5).expect("expr a");
    let expression_b = NoteExpressionState::new(0.0, 0.75, 0.5).expect("expr b");
    device
        .note_instances()
        .expect("instances")
        .event(id_a, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: expression_a })
        .expect("a on");
    let _ = render(&mut device, 4_800);
    let env_before = device.voices.iter().find(|v| v.instance == Some(id_a)).expect("a voice").env1.value();
    assert!(env_before > 0.2, "{env_before}");
    let pitch_before = device.voices.iter().find(|v| v.instance == Some(id_a)).expect("a voice").pitch_now;
    // Overlapping identified note B enters Mono's legato path and takes over A's voices.
    device
        .note_instances()
        .expect("instances")
        .event(id_b, NoteInstanceEvent::On { key: 72, velocity: 0.8, expression: expression_b })
        .expect("b on");
    assert_eq!(voice_count(&device), 4, "legato started another voice group");
    for voice in device.voices.iter().filter(|v| v.active) {
        assert_eq!(voice.instance, Some(id_b), "voice was not routed to B");
        assert_eq!(voice.key, 72);
        assert!((voice.env1.value() - env_before).abs() < 1e-9, "legato restarted the envelope");
        assert!((voice.pitch_now - pitch_before).abs() < 1e-9, "glide jumped at note-on");
        assert!((voice.expression.value(NoteExpressionKind::Pressure) - 0.75).abs() < 1e-9);
    }
    let _ = render(&mut device, 4_800);
    let mid_pitch = device.voices.iter().find(|v| v.instance == Some(id_b)).expect("b voice").pitch_now;
    assert!(mid_pitch > pitch_before + 1.0 && mid_pitch < 72.0, "glide did not move: {mid_pitch}");
    // A's expression while shadowed updates A's state and not B's sounding layers.
    device
        .note_instances()
        .expect("instances")
        .event(id_a, NoteInstanceEvent::Expression { kind: NoteExpressionKind::Pressure, value: 0.4 })
        .expect("a expression");
    for voice in device.voices.iter().filter(|v| v.active) {
        assert!(
            (voice.expression.value(NoteExpressionKind::Pressure) - 0.75).abs() < 1e-9,
            "A changed B's sounding voice"
        );
    }
    // Releasing B returns to held A by occurrence ID and restores A's expression.
    device
        .note_instances()
        .expect("instances")
        .event(id_b, NoteInstanceEvent::Off { key: 72, velocity: 0.0 })
        .expect("b off");
    for voice in device.voices.iter().filter(|v| v.is_held()) {
        assert_eq!(voice.instance, Some(id_a), "voice did not return to A");
        assert_eq!(voice.key, 60);
        assert!((voice.expression.value(NoteExpressionKind::Pressure) - 0.4).abs() < 1e-9);
    }
    let mut drained = [None; 4];
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(count >= 1 && drained[..count].contains(&Some(id_b)), "B did not retire: {drained:?}");
    assert!(!drained[..count].contains(&Some(id_a)), "A retired while still held");
    // Release A: its envelope releases and A retires after the tail.
    device
        .note_instances()
        .expect("instances")
        .event(id_a, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
        .expect("a off");
    let tail = render(&mut device, 12_000);
    assert!(rms(&left(&tail)[8_000..]) < 1e-4, "A did not release");
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(drained[..count].contains(&Some(id_a)), "A did not retire after release: {drained:?}");
}

#[test]
fn identified_mono_legato_choke_routes_by_occurrence_id() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voice_mode", 1.0);
    set(&mut device, "legato", 1.0);
    set(&mut device, "glide", 0.2);
    device.reset();
    let mut ids = NoteIdAllocator::new(62).expect("allocator");
    let id_a = ids.allocate().expect("a");
    let id_b = ids.allocate().expect("b");
    device
        .note_instances()
        .expect("instances")
        .event(id_a, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("a on");
    let _ = render(&mut device, 2_400);
    device
        .note_instances()
        .expect("instances")
        .event(id_b, NoteInstanceEvent::On { key: 72, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("b on");
    // Choking shadowed A leaves B's held voices sounding and retires only A.
    device.note_instances().expect("instances").event(id_a, NoteInstanceEvent::Choke { key: 60 }).expect("a choke");
    assert!(device.voices.iter().filter(|v| v.active).all(|v| v.instance == Some(id_b)));
    let out = render(&mut device, 2_400);
    assert!(rms(&left(&out)[400..]) > 0.001, "choking A silenced B");
    let mut drained = [None; 4];
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(drained[..count].contains(&Some(id_a)), "A did not retire on choke: {drained:?}");
    assert!(!drained[..count].contains(&Some(id_b)), "B retired when A was choked");
    // Choking current B silences B and retires B.
    device.note_instances().expect("instances").event(id_b, NoteInstanceEvent::Choke { key: 72 }).expect("b choke");
    let out = render(&mut device, 2_400);
    assert!(out.iter().all(|v| v.abs() < 1e-6), "choking B left sound behind");
    let count = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(drained[..count].contains(&Some(id_b)), "B did not retire on choke: {drained:?}");

    // Choking the newest note with an older held identified note restarts that older note.
    let mut restart = Subtractive::new();
    clean(&mut restart);
    set(&mut restart, "voice_mode", 1.0);
    set(&mut restart, "legato", 1.0);
    set(&mut restart, "glide", 0.2);
    restart.reset();
    let mut ids = NoteIdAllocator::new(63).expect("allocator");
    let older = ids.allocate().expect("older");
    let newer = ids.allocate().expect("newer");
    restart
        .note_instances()
        .expect("instances")
        .event(older, NoteInstanceEvent::On { key: 60, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("older on");
    let _ = render(&mut restart, 2_400);
    restart
        .note_instances()
        .expect("instances")
        .event(newer, NoteInstanceEvent::On { key: 72, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("newer on");
    restart
        .note_instances()
        .expect("instances")
        .event(newer, NoteInstanceEvent::Choke { key: 72 })
        .expect("newer choke");
    assert!(restart.voices.iter().filter(|v| v.active).all(|v| v.instance == Some(older) && v.key == 60));
    let out = render(&mut restart, 2_400);
    assert!(rms(&left(&out)[400..]) > 0.001, "choking the newer note left the older held note silent");
    let mut drained = [None; 4];
    let count = restart.note_instances().expect("instances").drain_finished(&mut drained);
    assert!(drained[..count].contains(&Some(newer)), "newer did not retire: {drained:?}");
    assert!(!drained[..count].contains(&Some(older)), "older retired while still held");
}

#[test]
fn voice_mode_changes_and_same_value_writes_keep_held_notes_releasable() {
    // A Poly note held across a switch to Mono still releases on Note Off.
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "env1_release", 0.02);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 2_400);
    assert!(device.voices.iter().any(|v| v.key == 60 && v.down));
    set(&mut device, "voice_mode", 1.0);
    let before_off = render(&mut device, 480);
    assert!(rms(&left(&before_off)) > 0.001, "the mode change silenced the held note");
    device.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut device, 12_000);
    assert!(rms(&left(&tail)[8_000..]) < 1e-4, "the held Poly note never released after switching to Mono");

    // Writing Mono again while a Mono note is held changes nothing, so Note Off releases it.
    let mut mono = Subtractive::new();
    clean(&mut mono);
    set(&mut mono, "voice_mode", 1.0);
    set(&mut mono, "env1_release", 0.02);
    mono.reset();
    mono.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut mono, 2_400);
    set(&mut mono, "voice_mode", 1.0);
    mono.event(NoteEvent::Off { key: 60, velocity: 0.0 });
    let tail = render(&mut mono, 12_000);
    assert!(rms(&left(&tail)[8_000..]) < 1e-4, "rewriting Mono left the held note stuck");
}

#[test]
fn lowering_the_voice_budget_retires_excess_voices_by_stealing_priority() {
    // Held Poly notes: lowering Voices from 8 to 4 retires the oldest held voices first.
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voices", 1.0); // 8 voices
    device.reset();
    for key in 48..56u8 {
        device.event(NoteEvent::On { key, velocity: 0.8 });
    }
    assert_eq!(voice_count(&device), 8);
    set(&mut device, "voices", 0.0); // 4 voices
    assert_eq!(voice_count(&device), 4);
    let held: Vec<u8> = device.voices.iter().filter(|v| v.active).map(|v| v.key).collect();
    assert_eq!(held, [52, 53, 54, 55], "held notes retired from the oldest: {held:?}");
    let out = render(&mut device, 2_400);
    assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    // A new note still steals an active voice rather than exceeding the lowered budget.
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(voice_count(&device), 4);
    let keys: Vec<u8> = device.voices.iter().filter(|v| v.active).map(|v| v.key).collect();
    assert!(keys.contains(&60) && !keys.contains(&52), "the oldest held voice was not stolen: {keys:?}");

    // Released voices retire before held ones when the budget shrinks.
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voices", 1.0);
    set(&mut device, "env1_release", 0.5);
    device.reset();
    for key in 48..56u8 {
        device.event(NoteEvent::On { key, velocity: 0.8 });
    }
    device.event(NoteEvent::Off { key: 54, velocity: 0.0 });
    device.event(NoteEvent::Off { key: 55, velocity: 0.0 });
    set(&mut device, "voices", 0.0);
    let keys: Vec<u8> = device.voices.iter().filter(|v| v.active).map(|v| v.key).collect();
    assert_eq!(keys, [50, 51, 52, 53], "released voices retire before the oldest held: {keys:?}");
}

#[test]
fn lowering_the_voice_budget_finishes_identified_notes_after_their_last_layer() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voices", 1.0);
    set(&mut device, "env1_release", 0.05);
    device.reset();
    let mut ids = NoteIdAllocator::new(70).expect("allocator");
    let mut allocated = Vec::new();
    for key in 48..56u8 {
        let id = ids.allocate().expect("id");
        device
            .note_instances()
            .expect("instances")
            .event(id, NoteInstanceEvent::On { key, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
            .expect("identified on");
        allocated.push(id);
    }
    assert_eq!(voice_count(&device), 8);
    set(&mut device, "voices", 0.0);
    assert_eq!(voice_count(&device), 4);
    let mut drained = [None; 8];
    let retired = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert_eq!(retired, 4, "the retired layers' identities were not drained: {drained:?}");
    for id in &allocated[..4] {
        assert!(drained[..retired].contains(&Some(*id)), "oldest identified note {id:?} did not retire");
    }
    for id in &allocated[4..] {
        assert!(!drained[..retired].contains(&Some(*id)), "still-sounding identified note {id:?} retired early");
        device
            .note_instances()
            .expect("instances")
            .event(*id, NoteInstanceEvent::Off { key: 60, velocity: 0.0 })
            .expect("remaining off");
    }
    let _ = render(&mut device, 12_000);
    let retired = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert_eq!(retired, 4, "remaining identified notes did not retire after release: {drained:?}");
    for id in &allocated[4..] {
        assert!(drained[..retired].contains(&Some(*id)), "remaining identified note {id:?} did not retire");
    }
    assert_eq!(voice_count(&device), 0);
}

#[test]
fn mono_returning_notes_restore_the_held_velocity() {
    for identified in [false, true] {
        for route in 0..2 {
            let mut device = Subtractive::new();
            clean(&mut device);
            set(&mut device, "voice_mode", 1.0);
            set(&mut device, "legato", 0.0);
            set(&mut device, "env1_attack", 0.001);
            set(&mut device, "env1_release", 0.05);
            set(&mut device, "mod1_src", 0.0);
            set(&mut device, "mod1_dst", 0.0);
            set(&mut device, "mod1_amount", 0.0);
            if route == 0 {
                set(&mut device, "vel_to_vol", 1.0);
            } else {
                set(&mut device, "vel_to_vol", 0.0);
                set(&mut device, "mod1_src", 5.0); // Velocity
                set(&mut device, "mod1_dst", 11.0); // Main Volume
                set(&mut device, "mod1_amount", 0.5);
            }
            device.reset();
            let mut ids = NoteIdAllocator::new(90 + u64::from(identified) * 2 + route).expect("allocator");
            let id_a = identified.then(|| ids.allocate().expect("a"));
            let id_b = identified.then(|| ids.allocate().expect("b"));
            let on = |device: &mut Subtractive, key: u8, velocity: f32, id: Option<NoteInstanceId>| match id {
                Some(id) => device
                    .note_instances()
                    .expect("instances")
                    .event(id, NoteInstanceEvent::On { key, velocity, expression: NoteExpressionState::NEUTRAL })
                    .expect("identified on"),
                None => device.event(NoteEvent::On { key, velocity }),
            };
            let off = |device: &mut Subtractive, key: u8, id: Option<NoteInstanceId>| match id {
                Some(id) => device
                    .note_instances()
                    .expect("instances")
                    .event(id, NoteInstanceEvent::Off { key, velocity: 0.0 })
                    .expect("identified off"),
                None => device.event(NoteEvent::Off { key, velocity: 0.0 }),
            };
            let (soft, loud) = (0.25f32, 0.95f32);
            on(&mut device, 60, soft, id_a);
            let initial = left(&render(&mut device, 4_800));
            on(&mut device, 72, loud, id_b);
            let _ = render(&mut device, 1_000);
            off(&mut device, 72, id_b);
            let returned = left(&render(&mut device, 4_800));
            assert!(
                device.voices.iter().filter(|v| v.is_held()).all(|v| v.key == 60 && (v.velocity - soft).abs() < 1e-6),
                "identified {identified} route {route}: held velocity was not restored: {:?}",
                device.voices.iter().filter(|v| v.is_held()).map(|v| (v.key, v.velocity)).collect::<Vec<_>>()
            );
            let before = rms(&initial[2_000..]);
            let after = rms(&returned[2_000..]);
            assert!(
                (after / before - 1.0).abs() < 0.05,
                "identified {identified} route {route}: returning note kept the loud level: {before} -> {after}"
            );
        }
    }
}

#[test]
fn minimum_volume_is_silent_and_low_note_compensation_stays_above_it() {
    for key in [24u8, 60] {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", 0.0);
        set(&mut device, "volume", -70.6);
        device.reset();
        device.event(NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut device, 4_800);
        assert!(out.iter().all(|v| *v == 0.0), "key {key} leaked through minimum Volume");
    }
    let render_at = |volume: f64, key: u8| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_wave", 0.0);
        set(&mut device, "volume", volume);
        device.reset();
        device.event(NoteEvent::On { key, velocity: 0.8 });
        left(&render(&mut device, 4_800))
    };
    let low = render_at(-69.9, 24);
    let middle = render_at(-69.9, 60);
    let (low, middle) = (rms(&low[2_000..]), rms(&middle[2_000..]));
    assert!(low > 0.0 && middle > 0.0, "above the floor the voice must sound: {low}, {middle}");
    let boost_db = 20.0 * (low / middle).log10();
    assert!((boost_db - 2.5).abs() < 0.15, "low-note compensation is {boost_db} dB above the floor");
}

#[test]
fn resonance_crossings_start_self_oscillation_without_any_source() {
    let setup = |device: &mut Subtractive| {
        clean(device);
        set(device, "osc1_on", 0.0);
        set(device, "osc2_on", 0.0);
        set(device, "noise_on", 0.0);
        set(device, "filter_type", 0.0);
        set(device, "filter_freq", 440.0);
        set(device, "filter_key", 1.0);
        set(device, "filter_res", 0.2);
        set(device, "volume", 0.0);
    };
    let mut device = Subtractive::new();
    setup(&mut device);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert!(render(&mut device, 2_400).iter().all(|v| v.abs() < 1e-9), "low resonance should stay silent");
    set(&mut device, "filter_res", 1.1);
    let out = left(&render(&mut device, 48_000));
    let tail = &out[24_000..];
    assert!(tail.iter().all(|v| v.is_finite() && v.abs() < 2.0), "crossing produced unbounded output");
    assert!(rms(tail) > 0.001, "the upward resonance crossing did not start self-oscillation");
    assert!(device.voices.iter().any(|v| v.active && v.filter_oscillating), "crossing was not seeded");
    set(&mut device, "filter_res", 0.2);
    let _ = render(&mut device, 4_800);
    assert!(
        device.voices.iter().any(|v| v.active && !v.filter_oscillating),
        "falling below the threshold did not clear"
    );

    // Modulation can carry an effective resonance across the threshold too.
    let mut modulated = Subtractive::new();
    setup(&mut modulated);
    set(&mut modulated, "filter_res", 0.3);
    set(&mut modulated, "mod1_src", 6.0); // Mod Wheel
    set(&mut modulated, "mod1_dst", 7.0); // Filter Resonance
    set(&mut modulated, "mod1_amount", 0.9);
    modulated.reset();
    modulated.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert!(render(&mut modulated, 2_400).iter().all(|v| v.abs() < 1e-9));
    modulated.event(NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
    let out = left(&render(&mut modulated, 48_000));
    assert!(rms(&out[24_000..]) > 0.001, "modulated resonance crossing did not start self-oscillation");
    assert!(modulated.voices.iter().any(|v| v.active && v.filter_oscillating));
}

#[test]
fn a_parameter_change_while_sounding_does_not_leave_the_filter_unseeded() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "osc1_on", 0.0);
    set(&mut device, "filter_freq", 440.0);
    set(&mut device, "filter_res", 1.1);
    device.reset();
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    let _ = render(&mut device, 24_000);
    // A down and up crossing seeds again rather than leaving the zero state.
    set(&mut device, "filter_res", 0.2);
    let _ = render(&mut device, 8_000);
    set(&mut device, "filter_res", 1.1);
    let out = left(&render(&mut device, 48_000));
    assert!(rms(&out[24_000..]) > 0.001, "re-crossing above the threshold did not start oscillation again");
}

#[test]
fn sub_oscillator_sounds_below_both_oscillators_and_routes_independently() {
    let render = |oct: f64, to_filter: bool, osc2: bool, on: bool| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "osc1_on", 0.0);
        set(&mut device, "sub_on", if on { 1.0 } else { 0.0 });
        set(&mut device, "sub_oct", oct);
        set(&mut device, "sub_gain", 0.0);
        set(&mut device, "sub_to_filter", if to_filter { 1.0 } else { 0.0 });
        set(&mut device, "filter_freq", 110.0);
        set(&mut device, "filter_res", 0.0);
        if osc2 {
            set(&mut device, "osc2_on", 1.0);
            set(&mut device, "osc2_wave", 0.0);
            set(&mut device, "osc2_oct", 0.0);
            set(&mut device, "osc2_detune", 0.0);
            set(&mut device, "osc2_gain", 0.0);
            set(&mut device, "osc2_to_filter", 0.0);
        }
        device.reset();
        play_clean(&mut device, 69, 24_000)
    };
    let silent = render(-1.0, false, false, false);
    assert!(rms(&silent[4_000..]) < 1e-6, "the sub oscillator sounded while Off");
    let octave_down = render(-1.0, false, false, true);
    let sub = magnitude(&octave_down[4_000..], 220.0, SR);
    let played = magnitude(&octave_down[4_000..], 440.0, SR);
    assert!(sub > 0.05 && played < sub * 0.1, "sub oct -1: 220 {sub}, 440 {played}");
    let two_down = render(-2.0, false, false, true);
    let deep = magnitude(&two_down[4_000..], 110.0, SR);
    let old = magnitude(&two_down[4_000..], 220.0, SR);
    assert!(deep > 0.05 && old < deep * 0.1, "sub oct -2: 110 {deep}, 220 {old}");
    // A playing Osc 2 at unison does not consume or retune the sub.
    let both = render(-1.0, false, true, true);
    let osc2 = magnitude(&both[4_000..], 440.0, SR);
    let with_osc2 = magnitude(&both[4_000..], 220.0, SR);
    assert!(osc2 > 0.05 && with_osc2 > 0.05, "sub with Osc 2: 440 {osc2}, 220 {with_osc2}");
    // Routed into a low-pass at 110 Hz, the 220 Hz sub is filtered; bypassed it is not.
    let filtered = render(-1.0, true, false, true);
    let bypass = render(-1.0, false, false, true);
    assert!(
        rms(&filtered[4_000..]) < rms(&bypass[4_000..]) * 0.6,
        "sub routing to the filter changed nothing: {} vs {}",
        rms(&filtered[4_000..]),
        rms(&bypass[4_000..])
    );
}

#[test]
fn second_lfo_modulates_independently_across_its_waves_and_modes() {
    let run_lfo = |wave: f64, rate: f64, on: f64, amount: f64, source: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "lfo2_wave", wave);
        set(&mut device, "lfo2_rate", rate);
        set(&mut device, "lfo2_on", on);
        set(&mut device, "lfo2_amount", amount);
        set(&mut device, "mod1_src", source);
        set(&mut device, "mod1_dst", 11.0); // Main Volume
        set(&mut device, "mod1_amount", -0.8);
        device.reset();
        play_clean(&mut device, 60, 24_000)
    };
    let none = run_lfo(0.0, 8.0, 0.0, 1.0, 0.0);
    let off = run_lfo(0.0, 8.0, 0.0, 1.0, 9.0);
    assert_eq!(off, none);
    for wave in 0..9 {
        let active = run_lfo(wave as f64, 12.0, 1.0, 1.0, 9.0);
        let windows: Vec<f64> = active[1_200..20_000].as_chunks::<400>().0.iter().map(|chunk| rms(chunk)).collect();
        let high = windows.iter().copied().fold(0.0f64, f64::max);
        let low = windows.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(high > low * 1.2, "LFO 2 wave {wave} did not modulate: {low}..{high}");
    }
    let silent_amount = run_lfo(4.0, 8.0, 1.0, 0.0, 9.0);
    assert_eq!(silent_amount, none, "zero LFO 2 amount changed the signal");
    let off_with_amount = run_lfo(4.0, 8.0, 0.0, 1.0, 9.0);
    assert_eq!(off_with_amount, none, "LFO 2 Off still modulated the signal");
    // The matrix's LFO 2 Rate destination changes its rate.
    let unmoved = run_lfo(4.0, 4.0, 1.0, 1.0, 9.0);
    let mut moved_device = Subtractive::new();
    clean(&mut moved_device);
    set(&mut moved_device, "lfo2_wave", 4.0);
    set(&mut moved_device, "lfo2_rate", 4.0);
    set(&mut moved_device, "lfo2_on", 1.0);
    set(&mut moved_device, "lfo2_amount", 1.0);
    set(&mut moved_device, "mod1_src", 9.0);
    set(&mut moved_device, "mod1_dst", 11.0);
    set(&mut moved_device, "mod1_amount", -0.8);
    set(&mut moved_device, "mod2_src", 6.0); // Mod Wheel
    set(&mut moved_device, "mod2_dst", 12.0); // LFO 2 Rate
    set(&mut moved_device, "mod2_amount", 0.8);
    moved_device.reset();
    moved_device.event(NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
    let moved = play_clean(&mut moved_device, 60, 24_000);
    let diff: f64 = unmoved.iter().zip(&moved).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1.0, "LFO 2 Rate modulation changed nothing ({diff})");

    // Ratio mode follows pitch modulation, as LFO 1's and the cycling envelope's do.
    let ratio_phase = |amount: f64| {
        let mut device = Subtractive::new();
        clean(&mut device);
        set(&mut device, "lfo2_rate_mode", 1.0);
        set(&mut device, "lfo2_ratio", 0.25);
        set(&mut device, "lfo2_wave", 0.0);
        set(&mut device, "lfo2_on", 1.0);
        set(&mut device, "lfo2_amount", 1.0);
        set(&mut device, "pitch_mod1_src", 6.0); // Mod Wheel
        set(&mut device, "pitch_mod1_amount", amount);
        device.reset();
        device.event(NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
        device.event(NoteEvent::On { key: 48, velocity: 0.8 });
        let _ = render(&mut device, 480);
        device.voices.iter().find(|v| v.is_playing()).expect("playing voice").lfo2_phase
    };
    let plain_phase = ratio_phase(0.0);
    let shifted_phase = ratio_phase(0.25);
    assert!(plain_phase > 0.05, "plain LFO 2 phase {plain_phase}");
    assert!(
        shifted_phase > plain_phase * 1.5 && shifted_phase < plain_phase * 2.5,
        "LFO 2 ratio phase {plain_phase} -> {shifted_phase}"
    );
}

#[test]
fn lowering_the_voice_budget_keeps_an_identified_note_until_its_last_layer_ends() {
    let mut device = Subtractive::new();
    clean(&mut device);
    set(&mut device, "voices", 1.0); // 8 voices
    set(&mut device, "voice_mode", 3.0); // Unison: four layers for the identified note
    set(&mut device, "env1_release", 0.05);
    device.reset();
    let mut ids = NoteIdAllocator::new(80).expect("allocator");
    let id = ids.allocate().expect("id");
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::On { key: 48, velocity: 0.8, expression: NoteExpressionState::NEUTRAL })
        .expect("identified on");
    assert_eq!(voice_count(&device), 4);
    // Leave Unison but keep its held layers sounding, and add one Poly note for five active slots.
    set(&mut device, "voice_mode", 0.0);
    device.event(NoteEvent::On { key: 60, velocity: 0.8 });
    assert_eq!(voice_count(&device), 5);
    // Shrinking to four retires only the oldest Unison layer; the occurrence still owns 3 layers.
    set(&mut device, "voices", 0.0);
    assert_eq!(voice_count(&device), 4);
    let mut drained = [None; 8];
    let retired = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert_eq!(retired, 0, "the identified note retired while layers still owned it: {drained:?}");
    assert!(device.voices.iter().filter(|v| v.active && v.instance == Some(id)).count() == 3);
    // Releasing the identified note lets its remaining layers finish, and only then retires it.
    device
        .note_instances()
        .expect("instances")
        .event(id, NoteInstanceEvent::Off { key: 48, velocity: 0.0 })
        .expect("identified off");
    let _ = render(&mut device, 12_000);
    let retired = device.note_instances().expect("instances").drain_finished(&mut drained);
    assert_eq!(retired, 1, "the identified note did not retire after its last layer: {drained:?}");
    assert_eq!(drained[0], Some(id));
}
