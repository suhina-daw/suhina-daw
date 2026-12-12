// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used)]

use super::*;
use crate::modal::fit;

const RATE: u32 = 22_050;
const SECONDS: f64 = 2.0;
/// The made-up string's stiffness at middle C; it rises with the key.
const STIFFNESS: f64 = 2.5e-4;

fn stiffness(key: u8) -> f64 {
    STIFFNESS * 2.0_f64.powf((f64::from(key) - 60.0) / 24.0)
}

/// One struck string: stiff-string partials that decay faster the higher they are, after a 3 ms
/// rise. `ratio` moves every partial's frequency and nothing else.
fn string(key: u8, ratio: f64) -> Vec<f64> {
    let rate = f64::from(RATE);
    let f0 = 440.0 * 2.0_f64.powf((f64::from(key) - 69.0) / 12.0);
    let b = stiffness(key);
    let mut out = vec![0.0; (SECONDS * rate) as usize];
    for k in 1..=40_usize {
        let kf = k as f64;
        let hz = kf * f0 * ((1.0 + b * kf * kf) / (1.0 + b)).sqrt();
        if hz * ratio > 9_000.0 {
            break;
        }
        let amplitude = 0.2 * (PI * kf / 7.3).sin().abs().max(0.05) / kf.powf(1.1);
        let t60 = 0.3 + 5.0 / (1.0 + (hz / 3000.0).powi(2));
        let phase = 1.7 * kf + f64::from(key);
        for (n, slot) in out.iter_mut().enumerate() {
            let t = n as f64 / rate;
            let rise = if t < 0.003 { 0.5 - 0.5 * (PI * t / 0.003).cos() } else { 1.0 };
            *slot += rise * amplitude * (-1000.0_f64.ln() * t / t60).exp() * (TAU * hz * ratio * t + phase).sin();
        }
    }
    out
}

fn chord(keys: &[u8]) -> Vec<f64> {
    let mut mix = vec![0.0; (SECONDS * f64::from(RATE)) as usize];
    for key in keys {
        mix.iter_mut().zip(string(*key, 1.0)).for_each(|(slot, x)| *slot += x);
    }
    mix
}

fn to_f32(samples: &[f64]) -> Vec<f32> {
    samples.iter().map(|x| *x as f32).collect()
}

/// `reference` against what `tried` gets wrong of it, in dB.
fn sdr(reference: &[f64], tried: &[f32]) -> f64 {
    let signal: f64 = reference.iter().map(|x| x * x).sum();
    let error: f64 = reference.iter().zip(tried).map(|(a, b)| (a - f64::from(*b)).powi(2)).sum();
    10.0 * (signal / error.max(1e-30)).log10()
}

fn analysis(mix: &[f64], keys: &[u8]) -> Analysis {
    let pcm = to_f32(mix);
    let report = fit(&pcm, RATE, 1, 0..pcm.len(), 60, |_, _| true).unwrap();
    analyze(&pcm, RATE, 1, &report, &notes_from_keys(&report, keys)).unwrap()
}

/// The chord on `keys` with the note on `edited` moved by `semitones`: (SDR of the edit against
/// the same edit made on the note's own string, SDR of leaving the chord as it was).
fn moved(keys: &[u8], edited: u8, semitones: f64) -> (f64, f64) {
    let mix = chord(keys);
    let ideal: Vec<f64> = mix
        .iter()
        .zip(string(edited, 1.0))
        .zip(string(edited, 2.0_f64.powf(semitones / 12.0)))
        .map(|((m, old), new)| m - old + new)
        .collect();
    let output = analysis(&mix, keys).apply(&to_f32(&mix), &[Edit { key: edited, semitones, gain: 1.0 }]).unwrap();
    (sdr(&ideal, &output), sdr(&ideal, &to_f32(&mix)))
}

#[test]
fn no_edits_return_the_input_sample_for_sample() {
    let mix = chord(&[60, 64, 67]);
    let pcm = to_f32(&mix);
    assert_eq!(analysis(&mix, &[60, 64, 67]).apply(&pcm, &[]).unwrap(), pcm);
}

#[test]
fn a_triads_third_moves_down_a_semitone() {
    let (edited, untouched) = moved(&[60, 64, 67], 64, -1.0);
    assert!(untouched < 3.0, "the edit is audible: {untouched:.1} dB");
    assert!(edited > MOVED_TRIAD_DB, "{edited:.1} dB");
}

#[test]
fn a_note_between_an_octave_and_a_fifth_moves() {
    // The low C's fifth partial lies 0.6 % under the E's second: the fit finds one of the two.
    let (edited, untouched) = moved(&[48, 55, 60, 64], 64, -1.0);
    assert!(untouched < 5.0, "the edit is audible: {untouched:.1} dB");
    assert!(edited > MOVED_VOICING_DB, "{edited:.1} dB");
}

#[test]
fn a_muted_note_leaves_the_others_and_stands_alone() {
    let keys = [57, 60, 64];
    let mix = chord(&keys);
    let note = string(60, 1.0);
    let without: Vec<f64> = mix.iter().zip(&note).map(|(m, x)| m - x).collect();
    let analysis = analysis(&mix, &keys);
    let muted = analysis.apply(&to_f32(&mix), &[Edit { key: 60, semitones: 0.0, gain: 0.0 }]).unwrap();
    assert!(sdr(&without, &muted) > MUTED_DB, "{:.1} dB", sdr(&without, &muted));
    let alone = analysis.solo(60).unwrap();
    assert!(sdr(&note, &alone) > MUTED_DB, "{:.1} dB", sdr(&note, &alone));
}

#[test]
fn a_notes_summary_says_how_loud_it_starts_and_how_long_it_sounds() {
    // The same string at two levels and a third that is cut off after half a second.
    let keys = [57, 60, 64];
    let rate = f64::from(RATE);
    let mut mix = vec![0.0; (SECONDS * rate) as usize];
    for (key, gain, seconds) in [(57, 1.0, SECONDS), (60, 0.25, SECONDS), (64, 1.0, 0.5)] {
        for (n, (slot, x)) in mix.iter_mut().zip(string(key, 1.0)).enumerate() {
            let t = n as f64 / rate;
            // A fade of 50 ms, so the cut is no strike of its own.
            *slot += gain * x * ((seconds - t) / 0.05).clamp(0.0, 1.0);
        }
    }
    let notes = analysis(&mix, &keys).notes();
    let of = |key: u8| notes.iter().find(|n| n.note.key == key).copied().unwrap();
    let ratio = of(60).level / of(57).level;
    assert!((0.15..0.4).contains(&ratio), "a quarter as loud: {ratio:.2}");
    assert!((0.3..0.9).contains(&of(64).seconds), "cut at half a second: {:.2} s", of(64).seconds);
    assert!(of(57).seconds > 1.5, "sounds on: {:.2} s", of(57).seconds);
}

#[test]
fn notes_given_by_key_carry_their_strings_pitch_and_stiffness() {
    let keys = [60, 64, 67];
    let pcm = to_f32(&chord(&keys));
    let report = fit(&pcm, RATE, 1, 0..pcm.len(), 60, |_, _| true).unwrap();
    let notes = notes_from_keys(&report, &keys);
    assert_eq!(notes.iter().map(|n| n.key).collect::<Vec<u8>>(), keys);
    for note in notes {
        let pitch = 440.0 * 2.0_f64.powf((f64::from(note.key) - 69.0) / 12.0);
        assert!((note.f0_hz / pitch - 1.0).abs() < 0.002, "key {}: {} Hz", note.key, note.f0_hz);
        let ratio = note.inharmonicity / stiffness(note.key);
        assert!((0.7..1.4).contains(&ratio), "key {}: {:e}", note.key, note.inharmonicity);
    }
}

#[test]
fn an_edit_stays_inside_the_fitted_range_and_ends_without_a_step() {
    // Half a second of silence, the chord, and from 1.5 s the same chord struck again.
    let keys = [60, 64, 67];
    let one = chord(&keys);
    let (lead, second) = (RATE as usize / 2, RATE as usize * 3 / 2);
    let mut pcm = vec![0.0_f32; lead + one.len()];
    for (n, x) in one.iter().enumerate() {
        pcm[lead + n] += *x as f32;
        if let Some(slot) = pcm.get_mut(second + n) {
            *slot += *x as f32;
        }
    }
    let start = strike(&pcm, RATE, 1, 0..second);
    assert!((lead - RATE as usize / 400..=lead).contains(&start), "the strike is found: {start} for {lead}");
    assert_eq!(strike(&pcm, RATE, 1, 100..200), 100, "silence has no strike");
    let report = fit(&pcm, RATE, 1, start..second, 60, |_, _| true).unwrap();
    let analysis = analyze(&pcm, RATE, 1, &report, &notes_from_keys(&report, &keys)).unwrap();
    let output = analysis.apply(&pcm, &[Edit { key: 64, semitones: -1.0, gain: 1.0 }]).unwrap();
    assert_eq!(output[..start], pcm[..start], "nothing before the strike");
    assert_eq!(output[second..], pcm[second..], "nothing after the range");
    let changed = |from: usize, to: usize| {
        output[from..to].iter().zip(&pcm[from..to]).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max)
    };
    assert!(changed(start, second) > 0.01, "the range is edited");
    // The last sample's change is a small part of what it is a hundredth of a second earlier.
    let (late, last) = (changed(second - 400, second - 200), changed(second - 2, second));
    assert!(last < late * 0.05, "the edit fades to its end: {last} after {late}");
}

#[test]
fn both_channels_are_edited_alike() {
    let keys = [60, 64, 67];
    let mix = chord(&keys);
    let stereo: Vec<f32> = mix.iter().flat_map(|x| [*x as f32, (*x * 0.5) as f32]).collect();
    let report = fit(&stereo, RATE, 2, 0..mix.len(), 60, |_, _| true).unwrap();
    let analysis = analyze(&stereo, RATE, 2, &report, &notes_from_keys(&report, &keys)).unwrap();
    let output = analysis.apply(&stereo, &[Edit { key: 64, semitones: -1.0, gain: 1.0 }]).unwrap();
    assert_eq!(output.len(), stereo.len());
    let changed = output.iter().zip(&stereo).filter(|(a, b)| (**a - **b).abs() > 1e-4).count();
    assert!(changed > stereo.len() / 4, "{changed} samples changed");
    for frame @ [left, right] in output.as_chunks::<2>().0 {
        assert!((right - 0.5 * left).abs() < 2e-3, "{frame:?}");
    }
}

#[test]
fn what_cannot_be_edited_is_refused() {
    let keys = [60, 64, 67];
    let mix = chord(&keys);
    let pcm = to_f32(&mix);
    let report = fit(&pcm, RATE, 1, 0..pcm.len(), 60, |_, _| true).unwrap();
    let notes = notes_from_keys(&report, &keys);
    assert_eq!(analyze(&pcm, RATE, 3, &report, &notes).unwrap_err(), Error::InvalidFormat);
    assert_eq!(analyze(&pcm, 0, 1, &report, &notes).unwrap_err(), Error::InvalidFormat);
    assert_eq!(analyze(&pcm[..pcm.len() - 1], RATE, 2, &report, &notes).unwrap_err(), Error::InvalidFormat);
    let mut broken = pcm.clone();
    broken[100] = f32::NAN;
    assert_eq!(analyze(&broken, RATE, 1, &report, &notes).unwrap_err(), Error::NonFinite);
    assert_eq!(
        analyze(&pcm[..10], RATE, 1, &Report { range: 20..30, ..report.clone() }, &notes).unwrap_err(),
        Error::InvalidRange
    );

    let analysis = analyze(&pcm, RATE, 1, &report, &notes).unwrap();
    let edit = Edit { key: 64, semitones: -1.0, gain: 1.0 };
    assert_eq!(analysis.apply(&pcm, &[Edit { key: 10, ..edit }]).unwrap_err(), Error::InvalidSettings);
    assert_eq!(analysis.apply(&pcm, &[Edit { semitones: f64::NAN, ..edit }]).unwrap_err(), Error::InvalidSettings);
    assert_eq!(analysis.apply(&pcm, &[Edit { gain: -1.0, ..edit }]).unwrap_err(), Error::InvalidSettings);
    assert_eq!(analysis.apply(&pcm[..100], &[edit]).unwrap_err(), Error::InvalidRange);
    assert_eq!(analysis.solo(10).unwrap_err(), Error::InvalidSettings);
}

#[test]
fn a_chord_without_notes_or_sound_changes_nothing() {
    let silence = vec![0.0_f32; 4000];
    let report = Report { source_modes: Vec::new(), source_notes: Vec::new(), ..fit_report() };
    let analysis = analyze(&silence, RATE, 1, &Report { range: 0..silence.len(), ..report }, &[]).unwrap();
    assert!(analysis.notes().is_empty());
    assert!(analysis.carriers().is_empty());
    assert_eq!(analysis.apply(&silence, &[]).unwrap(), silence);
}

/// Any fitted report, for the tests that replace what they need of it.
fn fit_report() -> Report {
    let pcm = to_f32(&chord(&[60]));
    fit(&pcm, RATE, 1, 0..pcm.len(), 60, |_, _| true).unwrap()
}

/// Set from what the tests measure, with room for another platform's rounding.
const MOVED_TRIAD_DB: f64 = 22.0;
const MOVED_VOICING_DB: f64 = 15.0;
const MUTED_DB: f64 = 20.0;
