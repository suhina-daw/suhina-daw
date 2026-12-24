// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Render example WAVs with the real-time bowed-string engine.
//!
//! Run with:
//!
//! ```text
//! cargo run -p suhina-dsp --example violin_render -- /tmp/violin-renders
//! ```
//!
//! Writes mono 48 kHz 16-bit PCM WAV files for an open-string bowed swell, sul ponticello,
//! sul tasto, a spiccato bounce and a sympathetic open-string bloom. The default output folder
//! is `violin-renders` in the current directory. Each file is peak-normalized to 0.85 for easy
//! listening; the printed peak/RMS/brightness values come from the engine before normalization.

use std::error::Error;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use suhina_dsp::violin::{ControlFrame, ViolinEngine};

const SAMPLE_RATE: u32 = 48_000;

fn bowed_a(velocity: f32, force: f32, beta: f32) -> ControlFrame {
    let mut frame = ControlFrame::default();
    frame.strings[2].bow_active = true;
    frame.strings[2].pitch_hz = 440.0;
    frame.strings[2].finger_pressure = 0.0;
    frame.bow_velocity = velocity;
    frame.bow_force = force;
    frame.bow_position_beta = beta;
    frame.bow_tilt_or_width = 0.5;
    frame.body_ir_mix = 0.3;
    frame
}

fn render(seconds: f32, mut control: impl FnMut(f32) -> ControlFrame) -> Vec<f32> {
    let frames = (seconds * SAMPLE_RATE as f32).round().max(1.0) as usize;
    let mut engine = ViolinEngine::new(SAMPLE_RATE as f32);
    let mut out = Vec::with_capacity(frames);
    for index in 0..frames {
        let t = index as f32 / SAMPLE_RATE as f32;
        let frame = control(t);
        out.push(engine.step(&frame));
    }
    out
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()))
}

/// First-difference energy over signal energy: a cheap brightness / spectral-centroid proxy.
fn brightness(samples: &[f32]) -> f32 {
    if samples.len() < 2 {
        return 0.0;
    }
    let signal: f32 = samples.iter().map(|s| s * s).sum();
    if signal <= 1.0e-12 {
        return 0.0;
    }
    let diff: f32 = samples.windows(2).map(|pair| (pair[1] - pair[0]).powi(2)).sum();
    diff / signal
}

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

/// Writes mono 16-bit PCM WAV, peak-normalizing the finite samples to 0.85.
fn write_wav(path: &Path, samples: &[f32]) -> Result<(), Box<dyn Error>> {
    let raw_peak = peak(samples);
    let scale = if raw_peak > 1.0e-9 { 0.85 / raw_peak } else { 1.0 };
    let data_len = samples.len().saturating_mul(2).min(u32::MAX as usize) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    push_u32(&mut bytes, 36u32.saturating_add(data_len));
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    push_u32(&mut bytes, 16);
    push_u16(&mut bytes, 1); // PCM
    push_u16(&mut bytes, 1); // mono
    push_u32(&mut bytes, SAMPLE_RATE);
    push_u32(&mut bytes, SAMPLE_RATE.saturating_mul(2));
    push_u16(&mut bytes, 2);
    push_u16(&mut bytes, 16);
    bytes.extend_from_slice(b"data");
    push_u32(&mut bytes, data_len);
    for &sample in samples {
        let value = if sample.is_finite() { (sample * scale).clamp(-1.0, 1.0) } else { 0.0 };
        let quantized = (value * 32_767.0).round() as i16;
        bytes.extend_from_slice(&quantized.to_le_bytes());
    }
    let mut file = File::create(path)?;
    file.write_all(&bytes)?;
    Ok(())
}

fn save(out_dir: &Path, name: &str, samples: &[f32]) -> Result<(), Box<dyn Error>> {
    let path = out_dir.join(name);
    write_wav(&path, samples)?;
    println!(
        "wrote {} (rms {:.3}, peak {:.3}, brightness {:.4})",
        path.display(),
        rms(samples),
        peak(samples),
        brightness(samples)
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let out_dir = std::env::args().nth(1).map_or_else(|| PathBuf::from("violin-renders"), PathBuf::from);
    std::fs::create_dir_all(&out_dir)?;

    // 1. Open A-string bowed swell: soften in, hold, then lift the bow and let the body ring.
    let swell = render(3.2, |t| {
        let mut frame = bowed_a(0.24, 0.0, 0.12);
        let attack = (t / 0.75).clamp(0.0, 1.0);
        let release = (1.0 - ((t - 1.8) / 0.25).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        frame.bow_force = 0.68 * (0.15 + 0.85 * attack) * release;
        frame.strings[2].bow_active = t < 2.05;
        frame.body_ir_mix = 0.35;
        frame
    });
    save(&out_dir, "open_string_swell.wav", &swell)?;

    // 2. Sul ponticello (near the bridge, beta = 0.07) and sul tasto (beta = 0.42).
    let ponticello = render(2.2, |t| {
        let mut frame = bowed_a(0.22, 0.55, 0.07);
        let attack = (t / 0.12).clamp(0.15, 1.0);
        let release = (1.0 - ((t - 1.85) / 0.25).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        frame.bow_force = 0.55 * attack * release;
        frame.strings[2].bow_active = t < 2.0;
        frame
    });
    save(&out_dir, "sul_ponticello.wav", &ponticello)?;
    let tasto = render(2.2, |t| {
        let mut frame = bowed_a(0.22, 0.55, 0.42);
        let attack = (t / 0.12).clamp(0.15, 1.0);
        let release = (1.0 - ((t - 1.85) / 0.25).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        frame.bow_force = 0.55 * attack * release;
        frame.strings[2].bow_active = t < 2.0;
        frame
    });
    save(&out_dir, "sul_tasto.wav", &tasto)?;

    // 3. Spiccato / ricochet: short downward bow-force pulses on the open D string; the 1-DOF
    //    hair spring-damper lifts off and bounces between pulses.
    let spiccato = render(2.8, |t| {
        let mut frame = ControlFrame::default();
        frame.strings[1].bow_active = true;
        frame.strings[1].pitch_hz = 293.6648;
        frame.strings[1].finger_pressure = 0.0;
        frame.bow_velocity = 0.26;
        frame.bow_position_beta = 0.13;
        frame.bow_tilt_or_width = 0.5;
        frame.body_ir_mix = 0.28;
        let phase = t % 0.30;
        let pulse = (phase / 0.022).clamp(0.0, 1.0);
        let edge = (1.0 - pulse).clamp(0.0, 1.0);
        frame.bow_force = if t < 2.55 { 0.9 * pulse.min(edge * 4.0) } else { 0.0 };
        frame
    });
    save(&out_dir, "spiccato_bounce.wav", &spiccato)?;

    // 4. Sympathetic bloom: bow the open A string briefly with G/D/A/E all unmuted, then lift.
    //    The unplayed open strings keep ringing through the coupled bridge and body.
    let bloom = render(4.2, |t| {
        let mut frame = bowed_a(0.22, 0.0, 0.12);
        let attack = (t / 0.35).clamp(0.1, 1.0);
        let release = (1.0 - ((t - 1.2) / 0.2).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        frame.bow_force = 0.58 * attack * release;
        frame.strings[2].bow_active = t < 1.4;
        frame.body_ir_mix = 0.4;
        frame
    });
    save(&out_dir, "sympathetic_bloom.wav", &bloom)?;

    println!("all renders complete in {}", out_dir.display());
    Ok(())
}
