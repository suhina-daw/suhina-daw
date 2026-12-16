// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading `.wav` impulse responses (docs/spec/nam-amp-and-cab.md). I/O happens where this
//! module is called — the session, at command time or a project's load — never on the audio
//! thread. A file at another rate than the project's is resampled here, once at load, in whole
//! buffers, so the device's convolution always runs at the project's rate.

use std::path::Path;

use crate::Ir;
use suhina_device_api::SAMPLE_RATE_RANGE;
use suhina_dsp::convolver::MAX_FRAMES;

/// The largest `.wav` read, in bytes.
pub const MAX_BYTES: usize = 64 << 20;

/// The IR file at `path`, decoded and, when the project runs at another rate, resampled to
/// `project_rate`. A file over [`MAX_BYTES`], longer than [`MAX_FRAMES`], unreadable or not a
/// `.wav` Suhina reads comes back as the message the panel shows.
pub fn read(path: impl AsRef<Path>, project_rate: u32) -> Result<Ir, String> {
    let path = path.as_ref();
    let data = suhina_fs::read_plain(path, MAX_BYTES).map_err(|e| e.message(path, MAX_BYTES))?;
    read_bytes(&data, project_rate).map_err(|e| format!("{}: {e}", path.display()))
}

/// The IR in `data`, decoded and, when the project runs at another rate, resampled to
/// `project_rate`. The pack's irs reach the device this way ([ADR 0036]: the starter pack is
/// inside the executable), and a file the user drops in names a path that [`read`] calls
/// [`read_bytes`] through.
pub fn read_bytes(data: &[u8], project_rate: u32) -> Result<Ir, String> {
    if data.len() > MAX_BYTES {
        return Err(format!("the IR is larger than the {} MiB Suhina reads", MAX_BYTES >> 20));
    }
    let mut reader = hound::WavReader::new(std::io::Cursor::new(data)).map_err(|e| format!("not a wav file ({e})"))?;
    let spec = reader.spec();
    if f64::from(spec.sample_rate) < SAMPLE_RATE_RANGE.0 || f64::from(spec.sample_rate) > SAMPLE_RATE_RANGE.1 {
        return Err(format!(
            "the IR's sample rate {} Hz is outside the {}–{} Hz Suhina reads",
            spec.sample_rate, SAMPLE_RATE_RANGE.0 as u32, SAMPLE_RATE_RANGE.1 as u32
        ));
    }
    if spec.channels == 0 || spec.channels > 2 {
        return Err(format!("the IR has {} channels; Suhina reads one or two", spec.channels));
    }
    let channels = usize::from(spec.channels);
    let frames = reader.duration() as usize;
    if frames > MAX_FRAMES {
        return Err(format!("the IR is longer than the {MAX_FRAMES} frames Suhina reads"));
    }
    let bytes_per_sample = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => 4,
        (hound::SampleFormat::Float, 64) => 8,
        (hound::SampleFormat::Int, 16) => 2,
        (hound::SampleFormat::Int, 24) => 3,
        (hound::SampleFormat::Int, 32) => 4,
        _ => return Err("a wav format Suhina does not read".into()),
    };
    let wanted = frames.saturating_mul(channels).min(data.len() / bytes_per_sample);
    let mut samples: Vec<f32> = Vec::with_capacity(wanted);
    let mut push = |value: Result<f32, hound::Error>| -> Result<(), String> {
        if samples.len() < frames.saturating_mul(channels) {
            samples.push(value.map_err(|e| format!("not a wav file Suhina reads ({e})"))?);
        }
        Ok(())
    };
    match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, bits) if bits == 32 || bits == 64 => {
            for sample in reader.samples::<f32>() {
                push(sample)?;
            }
        }
        (hound::SampleFormat::Int, bits) if bits == 16 || bits == 24 || bits == 32 => {
            for sample in reader.samples::<i32>() {
                // hound widens every integer to i32 at its own width: a 24-bit sample runs
                // ±8 388 608, so the divisor is the width's own range, not i32's (a 24-bit
                // file divided by i32::MAX would come out 48 dB too quiet).
                let scale = (1_i64 << (bits - 1)) as f64;
                push(sample.map(|v| (f64::from(v) / scale) as f32))?;
            }
        }
        _ => return Err("a wav format Suhina does not read".into()),
    }
    if samples.len() != frames.saturating_mul(channels) {
        return Err("the wav ends before its declared frames".into());
    }
    let mut ir = Ir::from_interleaved(spec.channels, frames, spec.sample_rate, &samples);
    if ir.sample_rate != project_rate.max(1) {
        ir = ir.resampled_to(project_rate.max(1));
    }
    Ok(ir)
}
