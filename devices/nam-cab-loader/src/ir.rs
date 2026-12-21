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

/// The WAVEFORMATEXTENSIBLE subformat GUID for IEEE float samples.
const IEEE_FLOAT_GUID: [u8; 16] =
    [0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71];

/// A 64-bit float WAV that hound cannot decode: its header fields and raw sample bytes.
struct Float64Wav<'a> {
    channels: u16,
    sample_rate: u32,
    samples: &'a [u8],
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

/// The 64-bit float WAV layout when `data` is one; `None` for other formats and truncated
/// files, which hound reports with its own error.
fn float64_wav(data: &[u8]) -> Result<Option<Float64Wav<'_>>, String> {
    if data.len() < 12 || data.get(..4) != Some(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return Ok(None);
    }
    let Some(riff_size) = le_u32(data, 4) else { return Ok(None) };
    let Some(riff_end) = (riff_size as usize).checked_add(8) else {
        return Err("not a wav file (chunk too large)".into());
    };
    // Chunks live in the declared RIFF container; bytes after it are not part of the file.
    let limit = riff_end.min(data.len());
    let mut at = 12usize;
    let mut format: Option<(bool, u16, u32, u16, u16)> = None;
    let mut samples: Option<&[u8]> = None;
    while at.checked_add(8).is_some_and(|end| end <= limit) {
        let Some(id) = data.get(at..at + 4) else { break };
        let Some(size) = le_u32(data, at + 4).map(|size| size as usize) else { break };
        let Some(start) = at.checked_add(8) else { break };
        let Some(end) = start.checked_add(size) else { return Err("not a wav file (chunk too large)".into()) };
        if end > limit {
            return Ok(None);
        }
        let Some(chunk) = data.get(start..end) else { return Ok(None) };
        if id == b"fmt " {
            let Some(tag) = le_u16(chunk, 0) else { return Ok(None) };
            let Some(channels) = le_u16(chunk, 2) else { return Ok(None) };
            let Some(sample_rate) = le_u32(chunk, 4) else { return Ok(None) };
            let Some(block_align) = le_u16(chunk, 12) else { return Ok(None) };
            let Some(bits) = le_u16(chunk, 14) else { return Ok(None) };
            let parsed = match tag {
                0x0003 => Some((true, bits)),
                0xfffe if chunk.len() >= 40 => {
                    let valid = le_u16(chunk, 18).unwrap_or(0);
                    let float = chunk.get(24..40) == Some(IEEE_FLOAT_GUID.as_slice());
                    Some((float, if valid > 0 { valid } else { bits }))
                }
                _ => None,
            };
            if let Some((float, bits)) = parsed {
                format = Some((float, channels, sample_rate, block_align, bits));
            }
        } else if id == b"data" && samples.is_none() {
            samples = Some(chunk);
        }
        let Some(next) = end.checked_add(size & 1) else { break };
        if next > limit {
            break;
        }
        at = next;
    }
    let Some((float, channels, sample_rate, block_align, bits)) = format else { return Ok(None) };
    if !float || bits != 64 {
        return Ok(None);
    }
    let Some(samples) = samples else { return Err("not a wav file (missing data chunk)".into()) };
    if usize::from(block_align) != usize::from(channels).saturating_mul(8) {
        return Ok(None);
    }
    Ok(Some(Float64Wav { channels, sample_rate, samples }))
}

fn check_rate(sample_rate: u32) -> Result<(), String> {
    if f64::from(sample_rate) < SAMPLE_RATE_RANGE.0 || f64::from(sample_rate) > SAMPLE_RATE_RANGE.1 {
        return Err(format!(
            "the IR's sample rate {sample_rate} Hz is outside the {}–{} Hz Suhina reads",
            SAMPLE_RATE_RANGE.0 as u32, SAMPLE_RATE_RANGE.1 as u32
        ));
    }
    Ok(())
}

fn check_channels(channels: u16) -> Result<(), String> {
    if channels == 0 || channels > 2 {
        return Err(format!("the IR has {channels} channels; Suhina reads one or two"));
    }
    Ok(())
}

fn finish(mut ir: Ir, project_rate: u32) -> Ir {
    if ir.sample_rate != project_rate.max(1) {
        ir = ir.resampled_to(project_rate.max(1));
    }
    ir
}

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
    if let Some(wav) = float64_wav(data)? {
        check_rate(wav.sample_rate)?;
        check_channels(wav.channels)?;
        let layout = usize::from(wav.channels) * 8;
        if wav.samples.len() % layout != 0 {
            return Err("the wav ends before its declared frames".into());
        }
        let frames = wav.samples.len() / layout;
        if frames > MAX_FRAMES {
            return Err(format!("the IR is longer than the {MAX_FRAMES} frames Suhina reads"));
        }
        let mut decoded: Vec<f32> = Vec::with_capacity(frames.saturating_mul(usize::from(wav.channels)));
        for sample in wav.samples.as_chunks::<8>().0 {
            decoded.push(f64::from_le_bytes(*sample) as f32);
        }
        let ir = Ir::from_interleaved(wav.channels, frames, wav.sample_rate, &decoded);
        return Ok(finish(ir, project_rate));
    }
    let mut reader = hound::WavReader::new(std::io::Cursor::new(data)).map_err(|e| format!("not a wav file ({e})"))?;
    let spec = reader.spec();
    check_rate(spec.sample_rate)?;
    check_channels(spec.channels)?;
    let channels = usize::from(spec.channels);
    let frames = reader.duration() as usize;
    if frames > MAX_FRAMES {
        return Err(format!("the IR is longer than the {MAX_FRAMES} frames Suhina reads"));
    }
    let bytes_per_sample = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => 4,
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
        (hound::SampleFormat::Float, 32) => {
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
    let ir = Ir::from_interleaved(spec.channels, frames, spec.sample_rate, &samples);
    Ok(finish(ir, project_rate))
}
