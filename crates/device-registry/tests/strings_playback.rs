// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Spectral bowed-string playback regressions.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test helpers

use suhina_device_api::{Device, NoteEvent, ProcessContext};
use suhina_device_registry::create;

fn set(device: &mut dyn Device, id: &str, value: f64) {
    let index = device.info().param_index(id).expect("parameter");
    device.set_param(index, value);
}

fn render(device: &mut dyn Device, frames: usize) -> Vec<f32> {
    let mut buffer = vec![0.0; frames * 2];
    for block in buffer.chunks_mut(512) {
        device.process(&ProcessContext::default(), block);
    }
    buffer
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().copied().map(f32::abs).fold(0.0, f32::max)
}

fn pizzicato_velocity(id: &str, low: u8, high: u8) {
    let mut device = create(id, 48_000.0).unwrap();
    let d = device.as_mut();
    set(d, "pizzicato", 1.0);
    set(d, "bow_noise", 0.0);
    let mut play = |preceded: bool, velocity| {
        d.reset();
        if preceded {
            d.event(NoteEvent::On { key: low, velocity: 0.8 });
            render(d, 2_400);
            d.event(NoteEvent::Off { key: low, velocity: 0.0 });
            render(d, 9_600);
        }
        d.event(NoteEvent::On { key: high, velocity });
        render(d, 24_000)
    };
    assert!(play(false, 0.1) != play(false, 1.0), "velocity control failed on a fresh voice");
    let quiet = play(true, 0.1);
    let loud = play(true, 1.0);
    assert!(quiet != loud, "{id} {low} -> {high}: second pluck is independent of velocity");
}

#[test]
fn bass_reused_voice_still_responds_to_pluck_velocity() {
    pizzicato_velocity("double-bass", 24, 67);
}

#[test]
fn violin_reused_voice_still_responds_to_pluck_velocity() {
    pizzicato_velocity("violin", 55, 96);
}

#[test]
fn short_bowed_note_sounds_on_both_sides_of_a_control_tick() {
    let mut device = create("violin", 48_000.0).unwrap();
    let d = device.as_mut();
    let mut play = |offset| {
        d.reset();
        render(d, offset);
        d.event(NoteEvent::On { key: 69, velocity: 1.0 });
        let attack = render(d, 48);
        d.event(NoteEvent::Off { key: 69, velocity: 0.0 });
        peak(&attack).max(peak(&render(d, 24_000)))
    };
    for offset in 0..100 {
        let level = play(offset);
        assert!(level > 0.0, "missing 48-frame note at offset {offset}");
    }
}

#[test]
fn switching_on_pizzicato_does_not_change_an_already_held_tremolo() {
    let mut device = create("violin", 48_000.0).unwrap();
    let d = device.as_mut();
    let index = d.info().param_index("articulation").unwrap();
    let suhina_device_api::ParamKind::Choice(labels) = &d.info().params[index].kind else {
        panic!("missing articulation choices");
    };
    let tremolo = labels.iter().position(|label| label == "Tremolo").unwrap();
    set(d, "articulation", tremolo as f64);
    let mut play = |pizzicato, offset| {
        set(d, "pizzicato", 0.0);
        d.reset();
        d.event(NoteEvent::On { key: 69, velocity: 0.8 });
        render(d, offset);
        set(d, "pizzicato", pizzicato);
        render(d, 24_000)
    };
    for offset in [24_000, 24_037, 24_099] {
        let held = play(0.0, offset);
        let switched = play(1.0, offset);
        let difference = held.iter().zip(&switched).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(difference < 1e-6, "a held tremolo changed at {offset}, peak delta {difference}");
    }
}

#[test]
fn every_offered_choice_has_an_effect() {
    for id in ["violin", "viola", "cello", "double-bass"] {
        let mut device = create(id, 48_000.0).unwrap();
        let d = device.as_mut();
        for parameter in ["harmonic", "articulation"] {
            let index = d.info().param_index(parameter).unwrap();
            let maximum = d.info().params[index].max as usize;
            assert!(maximum >= 1, "{id} {parameter} has no alternatives");
            let mut renders: Vec<Vec<f32>> = Vec::new();
            for choice in 0..=maximum {
                set(d, parameter, choice as f64);
                d.reset();
                d.event(NoteEvent::On { key: 60, velocity: 0.8 });
                let audio = render(d, 24_000);
                assert!(audio.iter().all(|sample| sample.is_finite()));
                assert!(peak(&audio) > 1e-6, "{id} {parameter} {choice} is silent");
                for (other, previous) in renders.iter().enumerate() {
                    assert!(audio != *previous, "{id} {parameter} choices {choice} and {other} render identically");
                }
                renders.push(audio);
            }
            set(d, parameter, 0.0);
        }
    }
}
