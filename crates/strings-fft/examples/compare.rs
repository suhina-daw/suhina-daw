// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline A/B render of the same phrase through `strings-core` and the vendored FFT engine.
//!
//! Run with an output folder to write two stereo WAV files for listening:
//!
//! ```sh
//! cargo run -p suhina-strings-fft --example compare -- /tmp/strings-fft-ab
//! ```

use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use strings_core::profile::presets;
use strings_core::{Controls, StringsEngine};
use strings_fft::{FftInstrument, FftStringsEngine};

const SAMPLE_RATE: u32 = 48_000;
const FRAMES: usize = SAMPLE_RATE as usize;
const SAMPLE_RATE_HZ: f64 = 48_000.0;

#[derive(Clone, Copy)]
enum Event {
    On(u8, f32),
    Off(u8),
    AllNotesOff,
}

const EVENTS: &[(usize, Event)] = &[
    (0, Event::On(69, 0.85)),
    (8_000, Event::On(62, 0.75)),
    (20_000, Event::Off(62)),
    (28_000, Event::Off(69)),
    (30_000, Event::On(55, 0.80)),
    (38_000, Event::Off(55)),
    (40_000, Event::AllNotesOff),
];

fn render_core() -> Result<Vec<f32>, Box<dyn Error>> {
    let mut engine = StringsEngine::new(presets::violin(), SAMPLE_RATE_HZ)?;
    let controls = Controls::DEFAULT;
    let mut stereo = vec![0.0f32; FRAMES * 2];
    let mut next_event = 0usize;
    let mut frame = 0usize;
    while frame < FRAMES {
        while let Some((at, event)) = EVENTS.get(next_event) {
            if *at > frame {
                break;
            }
            match event {
                Event::On(key, velocity) => engine.note_on(*key, *velocity),
                Event::Off(key) => engine.note_off(*key),
                Event::AllNotesOff => engine.all_notes_off(),
            }
            next_event += 1;
        }
        let until = EVENTS.get(next_event).map_or(FRAMES, |(at, _)| (*at).min(FRAMES));
        if until <= frame {
            break;
        }
        let count = until - frame;
        let mut mono = vec![0.0f32; count];
        engine.process_block(&mut mono, &controls);
        let (pairs, _) = stereo.as_chunks_mut::<2>();
        for (pair, sample) in pairs.iter_mut().skip(frame).take(count).zip(&mono) {
            *pair = [*sample, *sample];
        }
        frame = until;
    }
    Ok(stereo)
}

fn render_fft() -> Result<Vec<f32>, Box<dyn Error>> {
    let mut engine = FftStringsEngine::new(FftInstrument::Violin, SAMPLE_RATE_HZ)?;
    let mut stereo = vec![0.0f32; FRAMES * 2];
    let mut next_event = 0usize;
    let (pairs, _) = stereo.as_chunks_mut::<2>();
    for (frame, pair) in pairs.iter_mut().enumerate() {
        while let Some((at, event)) = EVENTS.get(next_event) {
            if *at > frame {
                break;
            }
            match event {
                Event::On(key, velocity) => engine.note_on(*key, *velocity),
                Event::Off(key) => engine.note_off(*key),
                Event::AllNotesOff => engine.all_notes_off(),
            }
            next_event += 1;
        }
        let (left, right) = engine.next_host_sample();
        *pair = [left, right];
    }
    Ok(stereo)
}

fn report(name: &str, samples: &[f32]) {
    let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let sum: f64 = samples.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum();
    let rms = if samples.is_empty() { 0.0 } else { (sum / samples.len() as f64).sqrt() };
    println!("{name}: peak {peak:.4}, rms {rms:.5}");
}

fn write_wav(path: &Path, samples: &[f32]) -> Result<(), Box<dyn Error>> {
    let mut writer = BufWriter::new(File::create(path)?);
    let data_bytes = u32::try_from(samples.len().saturating_mul(2))?;
    let channels = 2u16;
    let bits_per_sample = 16u16;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = SAMPLE_RATE * u32::from(block_align);
    writer.write_all(b"RIFF")?;
    writer.write_all(&(36u32.saturating_add(data_bytes)).to_le_bytes())?;
    writer.write_all(b"WAVEfmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?;
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&SAMPLE_RATE.to_le_bytes())?;
    writer.write_all(&byte_rate.to_le_bytes())?;
    writer.write_all(&block_align.to_le_bytes())?;
    writer.write_all(&bits_per_sample.to_le_bytes())?;
    writer.write_all(b"data")?;
    writer.write_all(&data_bytes.to_le_bytes())?;
    for &sample in samples {
        let value = (f64::from(sample.clamp(-1.0, 1.0)) * 32_767.0).round() as i16;
        writer.write_all(&value.to_le_bytes())?;
    }
    writer.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let output_dir = std::env::args().nth(1);
    let core = render_core()?;
    let fft = render_fft()?;
    report("strings-core", &core);
    report("strings-fft", &fft);
    if let Some(dir) = output_dir {
        let dir = Path::new(&dir);
        std::fs::create_dir_all(dir)?;
        let core_path = dir.join("strings-core.wav");
        let fft_path = dir.join("strings-fft.wav");
        write_wav(&core_path, &core)?;
        write_wav(&fft_path, &fft)?;
        println!("wrote {} and {}", core_path.display(), fft_path.display());
    }
    Ok(())
}
