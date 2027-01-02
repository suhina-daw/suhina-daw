// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tries `chord_edit` on sound and says how close it comes (an experiment, not a tool).
//!
//! ```text
//! chord_edit synth OUT_DIR
//!     Chords of a made-up struck-string instrument, with their true notes, edited and measured.
//! chord_edit stems OUT_DIR INDEX SEMITONES NOTE.wav NOTE.wav [NOTE.wav ...]
//!     Recorded single notes mixed into a chord; the note at INDEX (from 0) is edited and the
//!     result measured against the same edit made with the note's own recording.
//! chord_edit edit IN.wav KEY SEMITONES OUT.wav [GAIN] [KEYS]
//!     A recorded chord: the note on MIDI KEY is moved by SEMITONES (GAIN 0 mutes it). KEYS names
//!     the chord's notes ("48,55,60,64"); without it the fit's own guess is used.
//! ```
//!
//! WAV files are PCM (16, 24 or 32 bits) or 32-bit float, mono or stereo.

use rustfft::{FftPlanner, num_complex::Complex64};
use std::{error::Error, f64::consts::TAU, fs, path::Path};
use suhina_dsp::Resampler;
use suhina_instrument_analysis::{
    chord_edit::{self, Edit, NoteSummary},
    modal::{self, Report},
};

type Fallible<T> = Result<T, Box<dyn Error>>;

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = |index: usize| args.get(index).map(String::as_str).ok_or("missing argument; see the file's header");
    match text(0)? {
        "synth" => synth(Path::new(text(1)?)),
        "stems" => {
            let paths: Vec<&str> = args.iter().skip(4).map(String::as_str).collect();
            stems(Path::new(text(1)?), text(2)?.parse()?, text(3)?.parse()?, &paths)
        }
        "edit" => {
            let gain = args.get(5).map(|g| g.parse()).transpose()?.unwrap_or(1.0);
            let keys = match args.get(6) {
                Some(list) => Some(list.split(',').map(str::parse).collect::<Result<Vec<u8>, _>>()?),
                None => None,
            };
            edit(Path::new(text(1)?), text(2)?.parse()?, text(3)?.parse()?, Path::new(text(4)?), gain, keys)
        }
        _ => Err("unknown mode; see the file's header".into()),
    }
}

// ---------------------------------------------------------------- a made-up instrument

/// A repeatable stream of numbers in 0..1.
struct Noise(u64);
impl Noise {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn key_hz(key: u8) -> f64 {
    440.0 * 2.0_f64.powf((f64::from(key) - 69.0) / 12.0)
}

/// One struck string of the made-up instrument: stiff-string partials with a body's resonances,
/// two-stage decays, a beating second string, a 3 ms rise and a short strike noise. `ratio`
/// moves every partial's frequency and nothing else, which is the edit the experiment makes.
fn string(key: u8, rate: u32, seconds: f64, ratio: f64) -> Vec<f64> {
    let rate_f = f64::from(rate);
    let frames = (seconds * rate_f) as usize;
    let mut out = vec![0.0; frames];
    let mut noise = Noise(0x5EED ^ (u64::from(key) << 20));
    let f0 = key_hz(key);
    let b = 2.5e-4 * 2.0_f64.powf((f64::from(key) - 60.0) / 24.0);
    let ln1000 = 1000.0_f64.ln();
    for k in 1..=48_usize {
        let kf = k as f64;
        let hz = kf * f0 * (1.0 + b * kf * kf).sqrt();
        if hz > 10_000.0 {
            break;
        }
        let body = 1.0 + 0.8 * (-((hz - 900.0) / 400.0).powi(2)).exp() - 0.4 * (-((hz - 2500.0) / 600.0).powi(2)).exp();
        let strike = (std::f64::consts::PI * kf / 7.3).sin().abs().max(0.05);
        let amplitude = 0.2 * body * strike / kf.powf(1.1);
        let slow = 0.3 + 6.0 * (f0 / 261.6).powf(-0.3) / (1.0 + (hz / 3000.0).powi(2));
        let fast = slow / 8.0;
        let phase = TAU * noise.next();
        let partner = (hz + 0.3 + 0.9 * noise.next(), TAU * noise.next());
        let played = hz * ratio;
        if played >= rate_f * 0.45 {
            continue;
        }
        for (n, slot) in out.iter_mut().enumerate() {
            let t = n as f64 / rate_f;
            let rise = if t < 0.003 { 0.5 - 0.5 * (std::f64::consts::PI * t / 0.003).cos() } else { 1.0 };
            let level = 0.5 * (-ln1000 * t / slow).exp() + 0.5 * (-ln1000 * t / fast).exp();
            *slot += rise
                * amplitude
                * (level * (TAU * played * t + phase).sin()
                    + 0.3 * (-ln1000 * t / slow).exp() * (TAU * partner.0 * ratio * t + partner.1).sin());
        }
    }
    // The strike: low-passed noise that is gone in a few hundredths of a second.
    let mut state = 0.0;
    for (n, slot) in out.iter_mut().enumerate() {
        let t = n as f64 / rate_f;
        if t > 0.12 {
            break;
        }
        state += 0.25 * ((noise.next() * 2.0 - 1.0) - state);
        *slot += 0.03 * state * (-t / 0.012).exp();
    }
    out
}

struct Case {
    name: &'static str,
    keys: &'static [u8],
    edited: u8,
    semitones: f64,
    noise_db: Option<f64>,
}

const CASES: &[Case] = &[
    Case { name: "triad_c_major_to_minor", keys: &[60, 64, 67], edited: 64, semitones: -1.0, noise_db: None },
    Case { name: "triad_with_noise_floor", keys: &[60, 64, 67], edited: 64, semitones: -1.0, noise_db: Some(-50.0) },
    Case { name: "octave_and_fifth_third_down", keys: &[48, 55, 60, 64], edited: 64, semitones: -1.0, noise_db: None },
    Case { name: "octave_doubled_note_up", keys: &[48, 55, 60, 64], edited: 60, semitones: 2.0, noise_db: None },
    Case {
        name: "open_a_voicing_third_down",
        keys: &[45, 52, 57, 61, 64],
        edited: 61,
        semitones: -1.0,
        noise_db: None,
    },
    Case { name: "minor_to_major_third_up", keys: &[57, 60, 64], edited: 60, semitones: 1.0, noise_db: None },
];

fn synth(out_dir: &Path) -> Fallible<()> {
    fs::create_dir_all(out_dir)?;
    let (rate, seconds) = (44_100_u32, 4.0);
    println!("made-up struck strings at {rate} Hz, {seconds} s; SDR in dB against the same edit on the true note");
    for case in CASES {
        let ratio = 2.0_f64.powf(case.semitones / 12.0);
        let stems: Vec<Vec<f64>> = case.keys.iter().map(|key| string(*key, rate, seconds, 1.0)).collect();
        let mut mix = sum(&stems);
        if let Some(db) = case.noise_db {
            let mut noise = Noise(7);
            let level = 10.0_f64.powf(db / 20.0);
            mix.iter_mut().for_each(|x| *x += level * (noise.next() * 2.0 - 1.0));
        }
        let position = case.keys.iter().position(|k| *k == case.edited).ok_or("case edits a key it lacks")?;
        let stem = stems.get(position).ok_or("no stem")?;
        let moved = string(case.edited, rate, seconds, ratio);
        let ideal: Vec<f64> = mix.iter().zip(stem).zip(&moved).map(|((m, s), v)| m - s + v).collect();
        let without: Vec<f64> = mix.iter().zip(stem).map(|(m, s)| m - s).collect();

        let pcm: Vec<f32> = mix.iter().map(|x| *x as f32).collect();
        let report = fit(&pcm, rate, 1, 0, case.keys.first().copied().unwrap_or(60))?;
        // The notes are given: finding them is not what this measures.
        let analysis = chord_edit::analyze(&pcm, rate, 1, &report, &chord_edit::notes_from_keys(&report, case.keys))?;
        let notes = analysis.notes();
        let found: Vec<u8> = report.source_notes.iter().map(|n| n.key).collect();
        println!("\n{}: keys {:?}, edit {} by {:+}", case.name, case.keys, case.edited, case.semitones);
        println!("  the fit's own guess at the notes {found:?}, modes {}", report.source_modes.len());
        let Some(note) = notes.iter().find(|n| n.note.key == case.edited) else {
            println!("  the edited note was not found: nothing to measure");
            continue;
        };
        describe(note);
        let edit = Edit { key: case.edited, semitones: case.semitones, gain: 1.0, length: None };
        let edited = to_f64(&analysis.apply(&pcm, &[edit])?);
        let muted = to_f64(&analysis.apply(&pcm, &[Edit { gain: 0.0, semitones: 0.0, ..edit }])?);
        let alone = to_f64(&analysis.solo(case.edited)?);
        println!("  note on its own against its true recording   {:6.1}", sdr(stem, &alone));
        println!("  muted against the chord without it            {:6.1}", sdr(&without, &muted));
        println!(
            "  moved against the true edit                   {:6.1}   (doing nothing {:.1})",
            sdr(&ideal, &edited),
            sdr(&ideal, &mix)
        );
        println!(
            "  moved, spectra only                           {:6.1}   (doing nothing {:.1})",
            spectral_snr(&ideal, &edited),
            spectral_snr(&ideal, &mix)
        );
        let file = |suffix: &str| out_dir.join(format!("{}_{suffix}.wav", case.name));
        write_wav(&file("1_chord"), rate, 1, &mix)?;
        write_wav(&file("2_edited"), rate, 1, &edited)?;
        write_wav(&file("3_true_edit"), rate, 1, &ideal)?;
        write_wav(&file("4_note_muted"), rate, 1, &muted)?;
        write_wav(&file("5_note_alone"), rate, 1, &alone)?;
        write_wav(&file("6_true_note"), rate, 1, stem)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- recorded notes

fn stems(out_dir: &Path, index: usize, semitones: f64, paths: &[&str]) -> Fallible<()> {
    fs::create_dir_all(out_dir)?;
    let mut rate = 0;
    let mut notes: Vec<Vec<f64>> = Vec::new();
    for path in paths {
        let (file_rate, channels, samples) = read_wav(Path::new(path))?;
        if rate != 0 && file_rate != rate {
            return Err(format!("{path}: {file_rate} Hz, the others {rate} Hz").into());
        }
        rate = file_rate;
        // One channel, from just before its strike, so the notes start together.
        let mono: Vec<f64> =
            samples.chunks_exact(usize::from(channels)).map(|f| f64::from(f.first().copied().unwrap_or(0.0))).collect();
        let start = strike(&mono, rate);
        notes.push(mono.get(start..).unwrap_or(&[]).iter().take(rate as usize * 6).copied().collect());
    }
    let length = notes.iter().map(Vec::len).min().unwrap_or(0);
    notes.iter_mut().for_each(|n| n.truncate(length));
    let peak = sum(&notes).iter().fold(0.0_f64, |a, x| a.max(x.abs())).max(1e-9);
    notes.iter_mut().for_each(|n| n.iter_mut().for_each(|x| *x *= 0.7 / peak));
    let mix = sum(&notes);
    let stem = notes.get(index).ok_or("INDEX is past the last note")?;
    let ratio = 2.0_f64.powf(semitones / 12.0);
    let moved = resample(stem, ratio, length);
    let ideal: Vec<f64> = mix.iter().zip(stem).zip(&moved).map(|((m, s), v)| m - s + v).collect();
    let without: Vec<f64> = mix.iter().zip(stem).map(|(m, s)| m - s).collect();

    let pcm: Vec<f32> = mix.iter().map(|x| *x as f32).collect();
    // Each note's own recording names its key: the notes are given, not searched for.
    let mut keys = Vec::new();
    for note in &notes {
        let own = fit(&note.iter().map(|x| *x as f32).collect::<Vec<f32>>(), rate, 1, 0, 60)?;
        keys.push(own.source_notes.first().map(|n| n.key).ok_or("no note found in one of the recordings")?);
    }
    let key = keys.get(index).copied().ok_or("INDEX is past the last note")?;
    let report = fit(&pcm, rate, 1, 0, key)?;
    let analysis = chord_edit::analyze(&pcm, rate, 1, &report, &chord_edit::notes_from_keys(&report, &keys))?;
    let split = analysis.notes();
    println!(
        "{} notes mixed at {rate} Hz, {:.1} s: keys {keys:?}; the edited one is {key}",
        notes.len(),
        length as f64 / f64::from(rate)
    );
    println!(
        "the fit's own guess at the notes {:?}, modes {}",
        report.source_notes.iter().map(|n| n.key).collect::<Vec<u8>>(),
        report.source_modes.len()
    );
    let note = split.iter().find(|n| n.note.key == key).ok_or("the edited note was not found in the chord")?;
    describe(note);
    let edit = Edit { key, semitones, gain: 1.0, length: None };
    let edited = to_f64(&analysis.apply(&pcm, &[edit])?);
    let muted = to_f64(&analysis.apply(&pcm, &[Edit { gain: 0.0, semitones: 0.0, ..edit }])?);
    let alone = to_f64(&analysis.solo(key)?);
    println!("note on its own against its recording       {:6.1} dB", sdr(stem, &alone));
    println!("muted against the chord without it          {:6.1} dB", sdr(&without, &muted));
    println!(
        "moved, spectra only, against the note's recording played {semitones:+} semitones   {:6.1} dB   (doing nothing {:.1})",
        spectral_snr(&ideal, &edited),
        spectral_snr(&ideal, &mix)
    );
    write_wav(&out_dir.join("1_chord.wav"), rate, 1, &mix)?;
    write_wav(&out_dir.join("2_edited.wav"), rate, 1, &edited)?;
    write_wav(&out_dir.join("3_reference_edit.wav"), rate, 1, &ideal)?;
    write_wav(&out_dir.join("4_note_muted.wav"), rate, 1, &muted)?;
    write_wav(&out_dir.join("5_note_alone.wav"), rate, 1, &alone)?;
    write_wav(&out_dir.join("6_true_note.wav"), rate, 1, stem)?;
    Ok(())
}

/// `input` played `ratio` times faster (and that much higher), cut or padded to `length`.
fn resample(input: &[f64], ratio: f64, length: usize) -> Vec<f64> {
    let mut resampler = Resampler::new(48_000.0 * ratio, 48_000.0);
    let mut output = vec![0.0; (input.len() as f64 / ratio) as usize + 4096];
    let mut written = resampler.process(input, &mut output);
    written += resampler.flush(output.get_mut(written..).unwrap_or(&mut []));
    output.truncate(written.min(length));
    output.resize(length, 0.0);
    output
}

// ---------------------------------------------------------------- a recorded chord

fn edit(input: &Path, key: u8, semitones: f64, output: &Path, gain: f64, keys: Option<Vec<u8>>) -> Fallible<()> {
    let (rate, channels, samples) = read_wav(input)?;
    let mono: Vec<f64> =
        samples.chunks_exact(usize::from(channels)).map(|f| f64::from(f.first().copied().unwrap_or(0.0))).collect();
    let start = strike(&mono, rate);
    let report = fit(&samples, rate, channels, start, key)?;
    let given = match &keys {
        Some(keys) => chord_edit::notes_from_keys(&report, keys),
        None => report.source_notes.clone(),
    };
    let analysis = chord_edit::analyze(&samples, rate, channels, &report, &given)?;
    let notes = analysis.notes();
    println!(
        "strike at {:.3} s; notes found {:?}; modes {}",
        start as f64 / f64::from(rate),
        notes.iter().map(|n| n.note.key).collect::<Vec<u8>>(),
        report.source_modes.len()
    );
    let note = notes.iter().find(|n| n.note.key == key).ok_or("that key is not among the notes found")?;
    describe(note);
    let edited = analysis.apply(&samples, &[Edit { key, semitones, gain, length: None }])?;
    write_wav(output, rate, channels, &to_f64(&edited))?;
    Ok(())
}

// ---------------------------------------------------------------- shared

fn fit(samples: &[f32], rate: u32, channels: u16, start: usize, key: u8) -> Fallible<Report> {
    let frames = samples.len() / usize::from(channels.max(1));
    Ok(modal::fit(samples, rate, channels, start..frames, key, |_, _| true)?)
}

fn describe(note: &NoteSummary) {
    println!(
        "  key {}: {:.2} Hz, inharmonicity {:.1e}, {} carriers of which {} shared",
        note.note.key, note.note.f0_hz, note.note.inharmonicity, note.carriers, note.shared
    );
}

/// The frame just before the first one louder than a twentieth of the loudest.
fn strike(mono: &[f64], rate: u32) -> usize {
    let peak = mono.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
    let first = mono.iter().position(|x| x.abs() > peak * 0.05).unwrap_or(0);
    first.saturating_sub(rate as usize / 500)
}

fn sum(notes: &[Vec<f64>]) -> Vec<f64> {
    let length = notes.iter().map(Vec::len).min().unwrap_or(0);
    (0..length).map(|n| notes.iter().map(|note| note.get(n).copied().unwrap_or(0.0)).sum()).collect()
}

fn to_f64(samples: &[f32]) -> Vec<f64> {
    samples.iter().map(|x| f64::from(*x)).collect()
}

/// Signal-to-distortion ratio of `estimate` against `reference`, in dB.
fn sdr(reference: &[f64], estimate: &[f64]) -> f64 {
    let signal: f64 = reference.iter().map(|x| x * x).sum();
    let error: f64 = reference.iter().zip(estimate).map(|(r, e)| (r - e) * (r - e)).sum();
    10.0 * (signal.max(1e-30) / error.max(1e-30)).log10()
}

/// [`sdr`] of the magnitude spectrograms (2048-sample Hann frames, hop 512): blind to phase.
fn spectral_snr(reference: &[f64], estimate: &[f64]) -> f64 {
    let (size, hop) = (2048_usize, 512_usize);
    let fft = FftPlanner::<f64>::new().plan_fft_forward(size);
    let window: Vec<f64> = (0..size).map(|n| 0.5 - 0.5 * (TAU * n as f64 / size as f64).cos()).collect();
    let magnitudes = |signal: &[f64]| -> Vec<f64> {
        let mut all = Vec::new();
        let mut at = 0;
        while at + size <= signal.len() {
            let mut frame: Vec<Complex64> = signal
                .get(at..at + size)
                .unwrap_or(&[])
                .iter()
                .zip(&window)
                .map(|(x, w)| Complex64::new(x * w, 0.0))
                .collect();
            fft.process(&mut frame);
            all.extend(frame.iter().take(size / 2).map(|c| c.norm()));
            at += hop;
        }
        all
    };
    sdr(&magnitudes(reference), &magnitudes(estimate))
}

fn read_wav(path: &Path) -> Fallible<(u32, u16, Vec<f32>)> {
    let bytes = fs::read(path)?;
    let word = |at: usize, size: usize| -> Option<u32> {
        let part = bytes.get(at..at.checked_add(size)?)?;
        Some(part.iter().rev().fold(0_u32, |value, byte| (value << 8) | u32::from(*byte)))
    };
    if bytes.get(..4) != Some(b"RIFF".as_slice()) || bytes.get(8..12) != Some(b"WAVE".as_slice()) {
        return Err(format!("{}: not a WAV file", path.display()).into());
    }
    let (mut at, mut format) = (12_usize, None);
    while let (Some(id), Some(size)) = (bytes.get(at..at + 4), word(at + 4, 4)) {
        let body = at + 8;
        if id == b"fmt " {
            let tag = word(body, 2).ok_or("short fmt chunk")?;
            let tag = if tag == 0xFFFE { word(body + 24, 2).ok_or("short fmt chunk")? } else { tag };
            let (channels, rate, bits) = (word(body + 2, 2), word(body + 4, 4), word(body + 14, 2));
            format = Some((
                tag,
                channels.ok_or("short fmt chunk")?,
                rate.ok_or("short fmt chunk")?,
                bits.ok_or("short fmt chunk")?,
            ));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = format.ok_or("data before fmt")?;
            let data =
                bytes.get(body..body.saturating_add(size as usize).min(bytes.len())).ok_or("short data chunk")?;
            let width = (bits / 8) as usize;
            let samples: Vec<f32> = match (tag, bits) {
                (3, 32) => data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect(),
                (1, 16 | 24 | 32) => data
                    .chunks_exact(width)
                    .map(|c| {
                        let raw = c.iter().rev().fold(0_i32, |value, byte| (value << 8) | i32::from(*byte));
                        let shift = 32 - bits;
                        ((raw << shift) >> shift) as f32 / (1_u64 << (bits - 1)) as f32
                    })
                    .collect(),
                _ => return Err(format!("{}: format {tag} with {bits} bits is not read", path.display()).into()),
            };
            if !(1..=2).contains(&channels) {
                return Err(format!("{}: {channels} channels", path.display()).into());
            }
            return Ok((rate, channels as u16, samples));
        }
        at = body.saturating_add(size as usize).saturating_add(size as usize & 1);
    }
    Err(format!("{}: no sound in it", path.display()).into())
}

/// 24-bit PCM.
fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[f64]) -> Fallible<()> {
    let data = (samples.len() * 3) as u32;
    let mut bytes = Vec::with_capacity(samples.len() * 3 + 44);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(channels) * 3).to_le_bytes());
    bytes.extend_from_slice(&(channels * 3).to_le_bytes());
    bytes.extend_from_slice(&24_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        bytes.extend_from_slice(&value.to_le_bytes()[..3]);
    }
    fs::write(path, bytes)?;
    Ok(())
}
