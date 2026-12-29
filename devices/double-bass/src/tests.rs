// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_api::{NoteEvent, ProcessContext, controller};

fn set(device: &mut DoubleBass, id: &str, value: f64) {
    let index = INFO.param_index(id).expect("parameter id");
    device.set_param(index, value);
}

fn render(device: &mut DoubleBass, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; frames * 2];
    for block in out.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    out
}

fn rms(out: &[f32]) -> f64 {
    if out.is_empty() {
        return 0.0;
    }
    let sum: f64 = out
        .iter()
        .map(|sample| {
            let value = f64::from(*sample);
            value * value
        })
        .sum();
    (sum / out.len() as f64).sqrt()
}

fn out_of_range_is_silent(key: u8) -> bool {
    let mut device = DoubleBass::new();
    Device::event(&mut device, NoteEvent::On { key, velocity: 0.8 });
    render(&mut device, 4_800).iter().all(|sample| sample.abs() < 1e-5)
}

#[test]
fn only_the_spectral_parameters_are_exposed() {
    let ids: Vec<&str> = INFO.params.iter().map(|parameter| parameter.id.as_ref()).collect();
    assert_eq!(
        ids,
        [
            "bridge_distance",
            "bow_noise",
            "vibrato_depth",
            "release",
            "mute",
            "pizzicato",
            "articulation",
            "harmonic",
            "expression_cc",
            "pan",
            "volume",
            "mic_blend",
            "room",
            "finish",
            "post_on",
        ]
    );
    for removed in [
        "bow_force",
        "bow_speed",
        "rosin",
        "finger_pressure",
        "vibrato_rate",
        "damping",
        "body",
        "body_knock",
        "string_prep",
        "quality",
        "play_mode",
        "legato_time",
        "vibrato_delay",
        "attack_sharpness",
        "humanize",
        "auto_bow",
        "expression_min",
        "expression_max",
        "bow_reversal",
        "shift_feathering",
        "string_crossing_dip",
        "legato_threshold",
        "hair_tilt",
        "stroke_variation",
        "bow_engagement",
        "pressure_vibrato",
        "string_resonance",
        "body_air",
        "chord_roll",
        "performance_profile",
        "engine",
    ] {
        assert!(INFO.param_index(removed).is_none(), "{removed} should not be exposed");
    }
}

#[test]
fn a_note_sounds_and_releases_finite() {
    let mut device = DoubleBass::new();
    Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
    let out = render(&mut device, 24_000);
    assert!(out.iter().all(|sample| sample.is_finite()));
    assert!(rms(&out) > 1e-4, "silent render: {}", rms(&out));
    Device::event(&mut device, NoteEvent::Off { key: 43, velocity: 0.5 });
    let tail = render(&mut device, 4_800);
    assert!(tail.iter().all(|sample| sample.is_finite()));
}

#[test]
fn notes_outside_the_instrument_range_are_silent() {
    for key in [0, 23, 68, 127] {
        assert!(out_of_range_is_silent(key), "key {key} was not ignored");
    }
}

#[test]
fn supported_notes_sound() {
    for key in [24, 43, 67] {
        let mut device = DoubleBass::new();
        Device::event(&mut device, NoteEvent::On { key, velocity: 0.8 });
        let out = render(&mut device, 4_096);
        assert!(out.iter().all(|sample| sample.is_finite()), "key {key} was not finite");
        assert!(rms(&out) > 1e-5, "key {key} was silent: {}", rms(&out));
    }
}

#[test]
fn all_parameters_and_controllers_stay_bounded() {
    let mut device = DoubleBass::new();
    let params = INFO.params.clone();
    for (index, parameter) in params.iter().enumerate() {
        for value in [parameter.min, parameter.max, parameter.default, f64::NAN, f64::INFINITY, -1e300] {
            device.set_param(index, value);
            Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
            Device::event(&mut device, NoteEvent::Controller { number: controller::MODULATION, value: 0.5 });
            Device::event(&mut device, NoteEvent::Controller { number: 11, value: 0.6 });
            Device::event(&mut device, NoteEvent::PitchBend(0.5));
            Device::event(&mut device, NoteEvent::Pressure(0.4));
            let out = render(&mut device, 256);
            assert!(
                out.iter().all(|sample| sample.is_finite() && sample.abs() <= 4.0),
                "{} = {value:?} produced an invalid sample",
                parameter.id
            );
        }
        device.set_param(index, parameter.default);
        Device::event(&mut device, NoteEvent::Off { key: 43, velocity: 0.0 });
    }
}

#[test]
fn reset_and_panic_keep_the_output_finite() {
    let mut device = DoubleBass::new();
    Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
    let _ = render(&mut device, 1_024);
    Device::reset(&mut device);
    let reset_output = render(&mut device, 2_048);
    assert!(reset_output.iter().all(|sample| *sample == 0.0), "reset was not immediately silent: {reset_output:?}");
    Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
    let _ = render(&mut device, 1_024);
    Device::event(&mut device, NoteEvent::Controller { number: 120, value: 1.0 });
    let panic_output = render(&mut device, 2_048);
    assert!(panic_output.iter().all(|sample| *sample == 0.0), "panic was not immediately silent: {panic_output:?}");
    Device::event(&mut device, NoteEvent::AllNotesOff);
    let all_off = render(&mut device, 1_024);
    assert!(all_off.iter().all(|sample| sample.is_finite()));
}

#[test]
fn other_host_rates_render_finite_audio() {
    for rate in [44_100.0, 96_000.0] {
        let mut device = DoubleBass::with_rate(rate).expect("supported rate");
        Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
        let out = render(&mut device, 4_096);
        assert!(out.iter().all(|sample| sample.is_finite()), "non-finite output at {rate}");
        assert!(rms(&out) > 1e-6, "silent output at {rate}");
    }
}

#[test]
fn spectral_controls_do_not_break_audio() {
    let mut device = DoubleBass::new();
    set(&mut device, "post_on", 1.0);
    set(&mut device, "mic_blend", 0.7);
    set(&mut device, "room", 0.6);
    set(&mut device, "finish", 0.8);
    for articulation in 0..=3u8 {
        set(&mut device, "articulation", f64::from(articulation));
        set(&mut device, "pizzicato", if articulation == 2 { 1.0 } else { 0.0 });
        set(&mut device, "harmonic", if articulation % 2 == 0 { 1.0 } else { 0.0 });
        Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.7 });
        let out = render(&mut device, 1_024);
        assert!(out.iter().all(|sample| sample.is_finite()), "articulation {articulation}");
        Device::event(&mut device, NoteEvent::Off { key: 43, velocity: 0.4 });
    }
}

#[test]
fn room_and_finish_toggle_changes_the_default_sound() {
    let rendered = |post_on: f64| {
        let mut device = DoubleBass::new();
        set(&mut device, "post_on", post_on);
        Device::event(&mut device, NoteEvent::On { key: 43, velocity: 0.8 });
        render(&mut device, 24_000)
    };
    let dry = rendered(0.0);
    let wet = rendered(1.0);
    let dry_rms = rms(&dry);
    let wet_rms = rms(&wet);
    let difference: Vec<f32> = wet.iter().zip(&dry).map(|(on, off)| on - off).collect();
    let relative = rms(&difference) / dry_rms;
    assert!(
        wet_rms < dry_rms * 0.85,
        "Room / Finish on should clearly lower the default output: {wet_rms:.5} against {dry_rms:.5}"
    );
    assert!(
        relative > 0.3,
        "Room / Finish toggle should audibly change the default sound: relative difference {relative:.3}"
    );
}

#[test]
fn expression_readout_tracks_the_selected_controller() {
    let mut device = DoubleBass::new();
    assert!((device.readouts().expect("readout")[0] - 1.0).abs() < 1e-6);
    Device::event(&mut device, NoteEvent::Controller { number: 11, value: 0.35 });
    assert!((device.readouts().expect("readout")[0] - 0.35).abs() < 1e-6);
    set(&mut device, "expression_cc", 1.0);
    Device::event(&mut device, NoteEvent::Controller { number: controller::MODULATION, value: 0.6 });
    assert!((device.readouts().expect("readout")[0] - 0.6).abs() < 1e-6);
    set(&mut device, "expression_cc", 2.0);
    Device::event(&mut device, NoteEvent::Pressure(0.25));
    assert!((device.readouts().expect("readout")[0] - 0.25).abs() < 1e-6);
}

#[test]
fn release_and_vibrato_mappings_follow_documented_units() {
    let mut device = DoubleBass::new();
    set(&mut device, "release", 0.02);
    let fast = device.spectral_controls_now().release_rate;
    set(&mut device, "release", 0.12);
    let middle = device.spectral_controls_now().release_rate;
    set(&mut device, "release", 0.23);
    let slow = device.spectral_controls_now().release_rate;
    assert!(fast > middle && middle > slow, "release mapping must lengthen monotonically: {fast}, {middle}, {slow}");
    assert!((fast - 1.0).abs() < 1e-6 && slow.abs() < 1e-6);

    set(&mut device, "vibrato_depth", 80.0);
    assert!((device.spectral_controls_now().vibrato_cents - 80.0).abs() < 1e-6);
    Device::event(&mut device, NoteEvent::Controller { number: controller::MODULATION, value: 1.0 });
    assert!((device.spectral_controls_now().vibrato_cents - 130.0).abs() < 1e-6);
    set(&mut device, "vibrato_depth", 60.0);
    assert!((device.spectral_controls_now().vibrato_cents - 110.0).abs() < 1e-6);
}

#[test]
fn polyphony_is_always_on() {
    let render = |keys: &[u8]| {
        let mut device = DoubleBass::new();
        for &key in keys {
            Device::event(&mut device, NoteEvent::On { key, velocity: 0.8 });
        }
        render(&mut device, 2_048)
    };
    let keys = [24, 31, 38, 45];
    let four = render(&keys);
    assert!(four.iter().any(|sample| sample.abs() > 1e-5), "four-note chord was silent");
    assert_eq!(four, render(&[24, 31, 38, 45, 52]), "a fifth held note must not change four sounding voices");
    for omitted in 0..keys.len() {
        let subset: Vec<u8> = keys.iter().enumerate().filter(|(i, _)| *i != omitted).map(|(_, key)| *key).collect();
        assert_ne!(four, render(&subset), "omitted note {} must still contribute", keys[omitted]);
    }
}

#[test]
fn bow_lift_change_before_note_off_governs_release() {
    let high = 31;
    let tail = |change_before_off: bool| {
        let mut device = DoubleBass::new();
        set(&mut device, "release", 0.02);
        Device::event(&mut device, NoteEvent::On { key: high, velocity: 0.8 });
        let _ = render(&mut device, 1_024);
        if change_before_off {
            set(&mut device, "release", 0.23);
        }
        Device::event(&mut device, NoteEvent::Off { key: high, velocity: 0.0 });
        render(&mut device, 4_096)
    };
    assert_ne!(tail(false), tail(true), "Bow Lift set before note-off must govern the release tail");
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn process_enables_denormal_flushing() {
    #[inline(never)]
    fn halved_smallest() -> f32 {
        let value = std::hint::black_box(f32::MIN_POSITIVE) * std::hint::black_box(0.5);
        std::hint::black_box(value)
    }
    let bits = std::thread::spawn(|| {
        suhina_ipc::denormals::clear();
        let mut device = DoubleBass::new();
        device.process(&ProcessContext::default(), &mut [0.0f32; 64]);
        halved_smallest().to_bits()
    })
    .join()
    .expect("thread");
    assert_eq!(bits, 0, "device process did not enable flush-to-zero");
}
