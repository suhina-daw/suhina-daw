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

/// [`string`] damped: silent from `cut` seconds on, after a fade of 50 ms (so the cut is no
/// strike of its own), and played so that the output's moment `t` holds what the string does
/// at `read(t)` while every partial turns at its own frequency.
fn damped(key: u8, ratio: f64, cut: f64, read: impl Fn(f64) -> f64) -> Vec<f64> {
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
            let at = read(t);
            let rise = if at < 0.003 { 0.5 - 0.5 * (PI * at / 0.003).cos() } else { 1.0 };
            let level = rise * (-1000.0_f64.ln() * at / t60).exp() * ((cut - at) / 0.05).clamp(0.0, 1.0);
            *slot += level * amplitude * (TAU * hz * ratio * t + phase).sin();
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
    let output =
        analysis(&mix, keys).apply(&to_f32(&mix), &[Edit { key: edited, semitones, gain: 1.0, length: None }]).unwrap();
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
    let muted = analysis.apply(&to_f32(&mix), &[Edit { key: 60, semitones: 0.0, gain: 0.0, length: None }]).unwrap();
    assert!(sdr(&without, &muted) > MUTED_DB, "{:.1} dB", sdr(&without, &muted));
    let alone = analysis.solo(60).unwrap();
    assert!(sdr(&note, &alone) > MUTED_DB, "{:.1} dB", sdr(&note, &alone));
}

#[test]
fn a_note_let_go_early_fades_out_and_leaves_the_others() {
    let keys = [57, 60, 64];
    let mix = chord(&keys);
    let note = string(60, 1.0);
    let rate = f64::from(RATE);
    // The string as it would sound let go at half a second: gone over the 0.15 seconds before.
    let held = |n: usize| {
        let left = ((0.5 * rate - n as f64) / (0.15 * rate)).clamp(0.0, 1.0);
        0.5 - 0.5 * (std::f64::consts::PI * left).cos()
    };
    let expected: Vec<f64> = mix.iter().zip(&note).enumerate().map(|(n, (m, x))| m - x + x * held(n)).collect();
    let analysis = analysis(&mix, &keys);
    let edit = Edit { key: 60, semitones: 0.0, gain: 1.0, length: Some(0.5) };
    let output = analysis.apply(&to_f32(&mix), &[edit]).unwrap();
    assert!(sdr(&expected, &output) > MUTED_DB, "{:.1} dB", sdr(&expected, &output));
    // Before it is let go nothing is changed, and after it the chord is as with the note muted.
    let early = (0.3 * rate) as usize;
    assert!(sdr(&mix[..early], &output[..early]) > 40.0, "{:.1} dB", sdr(&mix[..early], &output[..early]));
    let muted = analysis.apply(&to_f32(&mix), &[Edit { gain: 0.0, length: None, ..edit }]).unwrap();
    let late = (0.5 * rate) as usize;
    assert_eq!(output[late..], muted[late..]);

    // Moved as well, it fades where it is moved to.
    let moved = analysis.apply(&to_f32(&mix), &[Edit { semitones: 1.0, ..edit }]).unwrap();
    let higher = string(60, 2.0_f64.powf(1.0 / 12.0));
    let expected: Vec<f64> =
        mix.iter().zip(&note).zip(&higher).enumerate().map(|(n, ((m, x), y))| m - x + y * held(n)).collect();
    assert!(sdr(&expected, &moved) > MOVED_TRIAD_DB, "{:.1} dB", sdr(&expected, &moved));
    for length in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let broken = Edit { length: Some(length), ..edit };
        assert_eq!(analysis.apply(&to_f32(&mix), &[broken]).unwrap_err(), Error::InvalidSettings);
    }
}

#[test]
fn a_note_played_as_measured_is_the_note_that_is_taken_away() {
    let keys = [57, 60, 64];
    let analysis = analysis(&chord(&keys), &keys);
    let index = analysis.index(60).unwrap();
    let share = |owners: &[(usize, f64)]| owners.iter().filter(|(n, _)| *n == index).map(|(_, s)| *s).sum::<f64>();
    for ratio in [1.0, 2.0_f64.powf(1.0 / 12.0)] {
        let summed = analysis.sum(0, ratio, 0.0, |owners| (0.0, share(owners)));
        let put = analysis.put(0, &Put { note: index, ratio, gain: 1.0, seconds: None, origin: 0.0 });
        assert_eq!(put.len(), summed.len());
        // All but the last 10 ms, over which the note that is put fades out.
        let whole = summed.len() - RATE as usize / 100;
        let loudest = summed.iter().map(|x| x.abs()).fold(0.0, f64::max);
        let apart = summed[..whole].iter().zip(&put).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(apart < loudest * 1e-9, "{apart} of {loudest}");
        assert!(put[put.len() - 1].abs() < loudest * 1e-3, "it ends silent");
    }
}

#[test]
fn a_note_made_longer_decays_slower_and_leaves_the_others() {
    // The middle string is damped after half a second; the others ring on.
    let keys = [57, 60, 64];
    let rate = f64::from(RATE);
    let note = damped(60, 1.0, 0.5, |t| t);
    let mix: Vec<f64> = chord(&[57, 64]).iter().zip(&note).map(|(m, x)| m + x).collect();
    let analysis = analysis(&mix, &keys);
    let found = analysis.notes().iter().find(|n| n.note.key == 60).unwrap().seconds;
    assert!((0.3..0.7).contains(&found), "damped at half a second: {found:.2} s");

    // Made to sound for 1.2 seconds: its first tenth of a second as it was, the rest spread out.
    let length = 1.2;
    let read = |t: f64| if t <= 0.1 { t } else { 0.1 + (t - 0.1) * (found - 0.1) / (length - 0.1) };
    let edit = Edit { key: 60, semitones: 0.0, gain: 1.0, length: Some(length) };
    let output = analysis.apply(&to_f32(&mix), &[edit]).unwrap();
    let longer = damped(60, 1.0, 0.5, read);
    let expected: Vec<f64> = mix.iter().zip(&note).zip(&longer).map(|((m, x), y)| m - x + y).collect();
    let (made, left) = (sdr(&expected, &output), sdr(&expected, &to_f32(&mix)));
    assert!(made > left + 6.0 && made > 15.0, "made longer {made:.1} dB, left as it was {left:.1} dB");
    // Where the note was silent it now sounds, and its start is as it was.
    let between = (0.7 * rate) as usize..(1.0 * rate) as usize;
    let power = |samples: &[f32], other: &[f64]| -> f64 {
        samples.iter().zip(other).map(|(a, b)| (f64::from(*a) - b).powi(2)).sum::<f64>()
    };
    let added = power(&output[between.clone()], &mix[between.clone()]);
    let wanted: f64 = longer[between].iter().map(|x| x * x).sum();
    assert!((0.5..2.0).contains(&(added / wanted)), "the note between 0.7 and 1 s: {:.2} of it", added / wanted);
    let early = (0.08 * rate) as usize;
    assert!(sdr(&mix[..early], &output[..early]) > 35.0, "{:.1} dB", sdr(&mix[..early], &output[..early]));
    // After its new length it is silent: the chord is as with the note muted.
    let muted = analysis.apply(&to_f32(&mix), &[Edit { gain: 0.0, length: None, ..edit }]).unwrap();
    let late = (length * rate) as usize + 1;
    assert_eq!(output[late..], muted[late..]);

    // Moved as well, it is made longer where it is moved to.
    let ratio = 2.0_f64.powf(1.0 / 12.0);
    let moved = analysis.apply(&to_f32(&mix), &[Edit { semitones: 1.0, ..edit }]).unwrap();
    let higher = damped(60, ratio, 0.5, read);
    let expected: Vec<f64> = mix.iter().zip(&note).zip(&higher).map(|((m, x), y)| m - x + y).collect();
    assert!(sdr(&expected, &moved) > 12.0, "{:.1} dB", sdr(&expected, &moved));
}

#[test]
fn a_note_made_longer_rings_past_the_end_of_what_was_measured() {
    // The first second of two is the chord; the damped string is made to ring into the second.
    let keys = [57, 60, 64];
    let rate = f64::from(RATE);
    let note = damped(60, 1.0, 0.5, |t| t);
    let mix: Vec<f64> = chord(&[57, 64]).iter().zip(&note).map(|(m, x)| m + x).collect();
    let pcm = to_f32(&mix);
    let half = pcm.len() / 2;
    let report = fit(&pcm, RATE, 1, 0..half, 60, |_, _| true).unwrap();
    let analysis = analyze(&pcm, RATE, 1, &report, &notes_from_keys(&report, &keys)).unwrap();
    let output = analysis.apply(&pcm, &[Edit { key: 60, semitones: 0.0, gain: 1.0, length: Some(1.5) }]).unwrap();
    assert_eq!(output.len(), pcm.len());
    let changed = |from: f64, to: f64| -> f64 {
        let range = (from * rate) as usize..(to * rate) as usize;
        output[range.clone()].iter().zip(&pcm[range]).map(|(a, b)| f64::from(a - b).powi(2)).sum()
    };
    assert!(changed(1.05, 1.3) > 1e-4, "the note sounds past the measured second: {}", changed(1.05, 1.3));
    assert_eq!(changed(1.5, 2.0), 0.0, "and is silent after its length");
    // A length past the end of the file is cut there.
    let long = analysis.apply(&pcm, &[Edit { key: 60, semitones: 0.0, gain: 1.0, length: Some(15.0) }]).unwrap();
    assert_eq!(long.len(), pcm.len());
}

#[test]
fn an_added_note_plays_a_found_one_once_more_and_leaves_it() {
    let keys = [57, 60, 64];
    let mix = chord(&keys);
    let rate = f64::from(RATE);
    let analysis = analysis(&mix, &keys);
    // The C a fifth higher, from the strike: the chord with a G string as well.
    let ratio = 2.0_f64.powf(7.0 / 12.0);
    let fifth = Added { from: 60, semitones: 7.0, gain: 1.0, at: 0.0, length: None };
    let output = analysis.apply_with(&to_f32(&mix), &[], &[fifth]).unwrap();
    let expected: Vec<f64> = mix.iter().zip(string(60, ratio)).map(|(m, x)| m + x).collect();
    let (made, left) = (sdr(&expected, &output), sdr(&expected, &to_f32(&mix)));
    assert!(made > left + 6.0 && made > 15.0, "added {made:.1} dB, without it {left:.1} dB");

    // Half a second later and half as loud: nothing before it, and the same note from there.
    let later = Added { at: 0.5, gain: 0.5, ..fifth };
    let output = analysis.apply_with(&to_f32(&mix), &[], &[later]).unwrap();
    let at = (0.5 * rate) as usize;
    assert_eq!(output[..at], to_f32(&mix)[..at]);
    let delayed: Vec<f64> = std::iter::repeat_n(0.0, at).chain(string(60, ratio)).collect();
    let expected: Vec<f64> = mix.iter().zip(&delayed).map(|(m, x)| m + 0.5 * x).collect();
    // It is cut where the file ends, 10 ms after a fade of its own would start.
    let whole = mix.len() - RATE as usize / 50;
    assert!(
        sdr(&expected[at..whole], &output[at..whole]) > 15.0,
        "{:.1} dB",
        sdr(&expected[at..whole], &output[at..whole])
    );

    // With a length it is let go as a found note is, and an edit of the note it is made from
    // does not move it.
    let short = Added { length: Some(0.4), ..fifth };
    let output = analysis.apply_with(&to_f32(&mix), &[], &[short]).unwrap();
    let after = (0.4 * rate) as usize + 1;
    assert_eq!(output[after..], to_f32(&mix)[after..]);
    let muted = Edit { key: 60, semitones: 0.0, gain: 0.0, length: None };
    let both = analysis.apply_with(&to_f32(&mix), &[muted], &[fifth]).unwrap();
    let expected: Vec<f64> =
        mix.iter().zip(string(60, 1.0)).zip(string(60, ratio)).map(|((m, x), y)| m - x + y).collect();
    assert!(sdr(&expected, &both) > 12.0, "{:.1} dB", sdr(&expected, &both));

    // A silent one adds nothing; what makes no sense is refused.
    let silent = analysis.apply_with(&to_f32(&mix), &[], &[Added { gain: 0.0, ..fifth }]).unwrap();
    assert_eq!(silent, to_f32(&mix));
    for broken in [
        Added { from: 61, ..fifth },
        Added { at: -0.1, ..fifth },
        Added { at: f64::NAN, ..fifth },
        Added { semitones: f64::INFINITY, ..fifth },
        Added { gain: -1.0, ..fifth },
        Added { length: Some(0.0), ..fifth },
    ] {
        assert_eq!(
            analysis.apply_with(&to_f32(&mix), &[], &[broken]).unwrap_err(),
            Error::InvalidSettings,
            "{broken:?}"
        );
    }
    // One that starts after the end of the file adds nothing.
    let past = analysis.apply_with(&to_f32(&mix), &[], &[Added { at: 60.0, ..fifth }]).unwrap();
    assert_eq!(past, to_f32(&mix));
}

#[test]
fn the_changes_of_two_notes_add_up_to_the_change_of_both() {
    let keys = [57, 60, 64];
    let mix = chord(&keys);
    let analysis = analysis(&mix, &keys);
    let frames = mix.len();
    let moved = Edit { key: 60, semitones: -1.0, gain: 1.0, length: None };
    let muted = Edit { key: 64, semitones: 0.0, gain: 0.0, length: Some(0.4) };
    let fifth = Added { from: 57, semitones: 7.0, gain: 0.5, at: 0.25, length: None };
    let both = analysis.change(frames, &[moved, muted], &[fifth]).unwrap();
    let mut summed = vec![0.0; both.len()];
    for one in [
        analysis.change(frames, &[moved], &[]).unwrap(),
        analysis.change(frames, &[muted], &[]).unwrap(),
        analysis.change(frames, &[], &[fifth]).unwrap(),
    ] {
        assert!(one.len() <= both.len());
        for (slot, value) in summed.iter_mut().zip(&one) {
            *slot += value;
        }
    }
    let worst = both.iter().zip(&summed).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-9, "{worst}");

    // Applying is adding the change; nothing to change is no change at all.
    let input = to_f32(&mix);
    let applied = analysis.apply_with(&input, &[moved, muted], &[fifth]).unwrap();
    let added: Vec<f32> = input.iter().zip(&both).map(|(x, change)| (f64::from(*x) + change) as f32).collect();
    assert_eq!(applied, added);
    assert!(analysis.change(frames, &[], &[]).unwrap().is_empty());
    // The file must hold what was measured.
    assert_eq!(analysis.change(frames - 1, &[moved], &[]), Err(Error::InvalidRange));
}

#[test]
fn a_note_is_heard_alone_where_a_move_takes_it() {
    let keys = [57, 60, 64];
    let mix = chord(&keys);
    let analysis = analysis(&mix, &keys);
    let second = RATE as usize;
    // Where it is: the C string alone, for the second asked for.
    let heard = analysis.heard(60, 0.0, 1.0, second).unwrap();
    assert_eq!(heard.len(), second);
    let whole = second - RATE as usize / 50;
    let alone = string(60, 1.0);
    assert!(sdr(&alone[..whole], &heard[..whole]) > 15.0, "{:.1} dB", sdr(&alone[..whole], &heard[..whole]));
    // A fourth up and half as loud: that string, not the one it was found as.
    let ratio = 2.0_f64.powf(5.0 / 12.0);
    let heard = analysis.heard(60, 5.0, 0.5, second).unwrap();
    let there: Vec<f64> = string(60, ratio).iter().map(|x| 0.5 * x).collect();
    let (made, left) = (sdr(&there[..whole], &heard[..whole]), sdr(&alone[..whole], &heard[..whole]));
    assert!(made > 12.0 && made > left + 6.0, "moved {made:.1} dB, as found {left:.1} dB");
    // It ends without a step, and is no longer than what was measured.
    assert!(heard.last().is_some_and(|x| x.abs() < 1e-3), "{:?}", heard.last());
    assert_eq!(analysis.heard(60, 0.0, 1.0, usize::MAX).unwrap().len(), mix.len());
    assert!(analysis.heard(60, 0.0, 1.0, 0).unwrap().is_empty());
    for (key, semitones, gain) in [(61, 0.0, 1.0), (60, f64::NAN, 1.0), (60, 0.0, -1.0), (60, 0.0, f64::INFINITY)] {
        assert_eq!(analysis.heard(key, semitones, gain, second), Err(Error::InvalidSettings));
    }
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
    let output = analysis.apply(&pcm, &[Edit { key: 64, semitones: -1.0, gain: 1.0, length: None }]).unwrap();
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
    let output = analysis.apply(&stereo, &[Edit { key: 64, semitones: -1.0, gain: 1.0, length: None }]).unwrap();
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
    let edit = Edit { key: 64, semitones: -1.0, gain: 1.0, length: None };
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
const RUNG_DB: f64 = 17.0;

/// `chords` struck `apart` seconds after each other, each ringing on under the next, mono.
fn struck_apart(chords: &[&[u8]], apart: f64) -> Vec<f32> {
    let step = (apart * f64::from(RATE)) as usize;
    let mut mix = vec![0.0_f32; step * (chords.len() - 1) + (SECONDS * f64::from(RATE)) as usize];
    for (index, keys) in chords.iter().enumerate() {
        for key in *keys {
            for (slot, x) in mix.iter_mut().skip(index * step).zip(string(*key, 1.0)) {
                *slot += x as f32;
            }
        }
    }
    mix
}

fn keys_of(notes: &[SourceNote]) -> Vec<u8> {
    notes.iter().map(|note| note.key).collect()
}

#[test]
fn the_notes_struck_are_found_however_short_the_chord() {
    let chord = struck_apart(&[&[57, 60, 64]], 0.0);
    for seconds in [0.2, 0.3, 0.6, 1.0, 2.0] {
        let frames = (seconds * f64::from(RATE)) as usize;
        let notes = struck_notes(&chord, RATE, 1, 0..frames).unwrap();
        assert_eq!(keys_of(&notes), [57, 60, 64], "{seconds} s");
        for note in &notes {
            let hz = 440.0 * 2.0_f64.powf((f64::from(note.key) - 69.0) / 12.0);
            assert!((note.f0_hz / hz - 1.0).abs() < 0.005, "{note:?}");
        }
    }
    // The same on both channels of a stereo file.
    let stereo: Vec<f32> = chord.iter().flat_map(|x| [*x, *x]).collect();
    assert_eq!(keys_of(&struck_notes(&stereo, RATE, 2, 0..RATE as usize).unwrap()), [57, 60, 64]);
}

#[test]
fn a_note_that_rings_on_is_no_note_of_the_next_strike() {
    // The second chord is struck while the first rings: what is struck there is its notes, and
    // no note of the first is. (Two ringing partials that beat can add a note of their own.)
    for apart in [0.5, 0.8, 1.2] {
        let mix = struck_apart(&[&[57, 60, 64], &[55, 59, 62]], apart);
        let second = (apart * f64::from(RATE)) as usize;
        assert_eq!(keys_of(&struck_notes(&mix, RATE, 1, 0..second).unwrap()), [57, 60, 64], "{apart} s apart");
        let found = keys_of(&struck_notes(&mix, RATE, 1, second..mix.len()).unwrap());
        assert!([55, 59, 62].iter().all(|key| found.contains(key)), "{apart} s apart: {found:?}");
        assert!([57, 60, 64].iter().all(|key| !found.contains(key)), "{apart} s apart: {found:?}");
        assert!(found.len() <= 4, "{apart} s apart: {found:?}");
    }
    // Where nothing is struck, nothing is found: inside the ringing chord, and in silence.
    let chord = struck_apart(&[&[57, 60, 64]], 0.0);
    assert!(struck_notes(&chord, RATE, 1, RATE as usize / 2..chord.len()).unwrap().is_empty());
    assert!(struck_notes(&vec![0.0; RATE as usize], RATE, 1, 0..RATE as usize).unwrap().is_empty());
}

#[test]
fn struck_notes_take_any_range_and_refuse_a_format_that_is_none() {
    let chord = struck_apart(&[&[57, 60, 64]], 0.0);
    // A range that is empty, too short to tell anything in, backwards or past the end.
    #[allow(clippy::reversed_empty_ranges)]
    for range in [0..0, 0..32, 500..100, chord.len()..chord.len() + 9, usize::MAX - 1..usize::MAX] {
        assert!(struck_notes(&chord, RATE, 1, range.clone()).unwrap().is_empty(), "{range:?}");
    }
    // A range that ends past the end is heard to the end.
    assert_eq!(keys_of(&struck_notes(&chord, RATE, 1, 0..usize::MAX).unwrap()), [57, 60, 64]);
    // A sample that is no number is silence, not a failure.
    let mut broken = chord.clone();
    (broken[10], broken[200], broken[3000]) = (f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
    assert_eq!(keys_of(&struck_notes(&broken, RATE, 1, 0..RATE as usize).unwrap()), [57, 60, 64]);
    assert!(struck_notes(&[], RATE, 1, 0..10).unwrap().is_empty());
    for (channels, rate, samples) in
        [(0, RATE, &chord[..]), (3, RATE, &chord[..]), (1, 0, &chord[..]), (2, RATE, &chord[..3])]
    {
        assert_eq!(struck_notes(samples, rate, channels, 0..2), Err(Error::InvalidFormat));
    }
}

#[test]
fn strikes_over_ringing_sound_are_found_where_they_are() {
    let apart = 0.6;
    let mix = struck_apart(&[&[57, 60, 64], &[55, 59, 62], &[53, 58, 63]], apart);
    let step = (apart * f64::from(RATE)) as usize;
    let gap = RATE as usize / 10;
    let found = strikes(&mix, RATE, 1, 0..mix.len(), gap);
    assert_eq!(found.len(), 2, "{found:?}");
    for (at, strike) in found.iter().zip([step, 2 * step]) {
        assert!(at.abs_diff(strike) <= RATE as usize / 100, "{at} for the strike at {strike}");
    }
    // The same in a stereo file, and in a range that starts later: frames of the file.
    let stereo: Vec<f32> = mix.iter().flat_map(|x| [*x, *x]).collect();
    assert_eq!(strikes(&stereo, RATE, 2, 0..mix.len(), gap), found);
    let later = strikes(&mix, RATE, 1, step + gap..mix.len(), gap);
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].abs_diff(2 * step) <= RATE as usize / 100, "{later:?}");
    // Strikes closer than `apart` count as one.
    assert_eq!(strikes(&mix, RATE, 1, 0..mix.len(), step * 3 / 2).len(), 1);
}

#[test]
fn a_chord_that_only_rings_has_no_strikes() {
    let chord = struck_apart(&[&[57, 60, 64]], 0.0);
    let gap = RATE as usize / 10;
    assert!(strikes(&chord, RATE, 1, 0..chord.len(), gap).is_empty());
    assert!(strikes(&vec![0.0; RATE as usize], RATE, 1, 0..RATE as usize, gap).is_empty());
    // Ranges that are empty, backwards or past the end, no channels, no rate, samples that are
    // no numbers: nothing is found and nothing fails.
    #[allow(clippy::reversed_empty_ranges)]
    for range in [0..0, 500..100, chord.len()..chord.len() + 9, 0..usize::MAX, usize::MAX - 1..usize::MAX] {
        assert!(strikes(&chord, RATE, 1, range.clone(), gap).is_empty(), "{range:?}");
        assert!(strikes(&chord, RATE, 2, range.clone(), gap).is_empty(), "{range:?}");
    }
    assert!(strikes(&chord, RATE, 0, 0..chord.len(), gap).is_empty());
    assert!(strikes(&chord, 0, 1, 0..chord.len(), 0).is_empty());
    let mut broken = chord.clone();
    (broken[5000], broken[9000]) = (f32::NAN, f32::INFINITY);
    assert!(strikes(&broken, RATE, 1, 0..broken.len(), gap).is_empty());
}

/// A note struck `apart` seconds before another, both ringing on: the mix, and the two chords
/// measured, the second with the first's note ringing into it.
fn rung_into(first: u8, second: u8, apart: f64) -> (Vec<f32>, Analysis, Analysis) {
    let mix = struck_apart(&[&[first], &[second]], apart);
    let step = (apart * f64::from(RATE)) as usize;
    let report = fit(&mix, RATE, 1, 0..step, 60, |_, _| true).unwrap();
    let before = analyze(&mix, RATE, 1, &report, &notes_from_keys(&report, &[first])).unwrap();
    let report = fit(&mix, RATE, 1, step..mix.len(), 60, |_, _| true).unwrap();
    let ringing = [Ringing { note: before.notes()[0].note, since: apart }];
    let after = analyze_with(&mix, RATE, 1, &report, &notes_from_keys(&report, &[second]), &ringing).unwrap();
    (mix, before, after)
}

#[test]
fn a_note_that_rings_into_the_next_chord_moves_through_it() {
    for (first, second, apart, semitones) in [(48, 64, 0.6, 2.0), (57, 62, 0.4, -3.0)] {
        let (mix, before, after) = rung_into(first, second, apart);
        let step = (apart * f64::from(RATE)) as usize;
        let edit = [Edit { key: first, semitones, gain: 1.0, length: None }];
        let early = before.change_through(mix.len(), &edit, &[], &[first]).unwrap();
        let late = after.change(mix.len() - step, &edit, &[]).unwrap();
        let with = |early: &[f64], late: &[f64]| -> Vec<f32> {
            let mut output: Vec<f64> = mix.iter().map(|x| f64::from(*x)).collect();
            output.iter_mut().zip(early).for_each(|(slot, x)| *slot += x);
            output.iter_mut().skip(step).zip(late).for_each(|(slot, x)| *slot += x);
            to_f32(&output)
        };
        // The same move made on the note's own string, under the second note as it was.
        let mut ideal = string(first, 2.0_f64.powf(semitones / 12.0));
        ideal.resize(mix.len(), 0.0);
        ideal.iter_mut().skip(step).zip(string(second, 1.0)).for_each(|(slot, x)| *slot += x);
        let output = with(&early, &late);
        let whole = sdr(&ideal, &output);
        // Where the two chords meet nothing is heard of the seam.
        let near = step - RATE as usize / 20..step + RATE as usize / 20;
        let seam = sdr(&ideal[near.clone()], &output[near]);
        assert!(whole >= RUNG_DB && seam >= RUNG_DB, "{first} under {second}: {whole:.1} dB, {seam:.1} dB at the seam");
        // Moved in its own chord alone, the note is back where it was when the next is struck.
        let alone = with(&before.change(mix.len(), &edit, &[]).unwrap(), &[]);
        assert!(sdr(&ideal, &alone) < whole - 10.0, "{first} under {second}: {:.1} dB alone", sdr(&ideal, &alone));
    }
}

#[test]
fn a_ringing_note_holds_no_more_of_a_partial_than_stood_before_the_strike() {
    let note =
        |key: u8| SourceNote { key, f0_hz: 440.0 * 2.0_f64.powf((f64::from(key) - 69.0) / 12.0), inharmonicity: 0.0 };
    // A3 rings on (held); F3 and E4 are struck.
    let (notes, held) = ([note(53), note(57), note(64)], [false, true, false]);
    let after = |owners: &[(usize, f64)], hz: f64, share: f64| {
        let mut owners = owners.to_vec();
        hold_back(&mut owners, hz, share, &notes, &held);
        owners
    };
    let same = |found: &[(usize, f64)], expected: &[(usize, f64)]| {
        let close = found.iter().zip(expected).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 1e-12);
        assert!(found.len() == expected.len() && close, "{found:?}, expected {expected:?}");
    };
    // A shared partial that rose with the strike: the ringing note keeps what stood there
    // before, and the struck notes take the rest by their shares.
    same(&after(&[(0, 0.3), (1, 0.6), (2, 0.1)], 660.0, 0.2), &[(0, 0.6), (1, 0.2), (2, 0.2)]);
    // One that did not rise stays as it was shared.
    same(&after(&[(0, 0.4), (1, 0.6)], 660.0, 0.6), &[(0, 0.4), (1, 0.6)]);
    same(&after(&[(0, 0.4), (1, 0.6)], 660.0, 3.0), &[(0, 0.4), (1, 0.6)]);
    // One the ringing note had alone goes to the struck note whose series lies nearest: the
    // tenth partial of F3, the second of E4.
    same(&after(&[(1, 1.0)], 1746.0, 0.25), &[(1, 0.25), (0, 0.75)]);
    same(&after(&[(1, 1.0)], 659.0, 0.0), &[(1, 0.0), (2, 1.0)]);
    // A struck note's own partial is not touched, and no number holds nothing back.
    same(&after(&[(0, 1.0)], 1746.0, 0.0), &[(0, 1.0)]);
    same(&after(&[(1, 1.0)], 1746.0, f64::NAN), &[(1, 1.0)]);
    same(&after(&[(1, 1.0)], 1746.0, -1.0), &[(1, 1.0)]);
    // With nothing struck there is nobody to give it to.
    let mut owners = vec![(0, 1.0)];
    hold_back(&mut owners, 220.0, 0.1, &[note(57)], &[true]);
    same(&owners, &[(0, 1.0)]);
}

#[test]
fn what_stood_before_a_strike_is_measured_on_each_carrier() {
    let rate = f64::from(RATE);
    let start = RATE as usize;
    // 440 Hz sounds all along, 660 Hz from the strike on, and 446 Hz faintly before it.
    let tone = |hz: f64, level: f64, n: usize| level * (TAU * hz * n as f64 / rate).sin();
    let pcm: Vec<f32> = (0..2 * start)
        .map(|n| {
            (tone(440.0, 0.3, n) + tone(446.0, 0.03, n) + if n >= start { tone(660.0, 0.3, n) } else { 0.0 }) as f32
        })
        .collect();
    let carrier = |hz: f64| Carrier { hz, owners: Vec::new(), frames: Vec::new() };
    let size = frame_size(0.372, rate);
    let bands = [
        Band { size, hop: size / 4, carriers: vec![carrier(440.0), carrier(446.0), carrier(660.0)] },
        Band { size: size / 2, hop: size / 8, carriers: Vec::new() },
    ];
    let stood = stood_before(&pcm, 1, 0, start, start, rate, &bands);
    let [low, beside, high] = stood[..] else { panic!("{stood:?}") };
    // Each carrier's own level, where the frame tells them apart.
    assert!((low - 0.3).abs() < 0.01 && (beside - 0.03).abs() < 0.01 && high < 0.003, "{stood:?}");
    // In a shorter frame the two close ones are one: each may hold what both do.
    let stood = stood_before(&pcm, 1, 0, start, size / 2, rate, &bands);
    let [low, beside, high] = stood[..] else { panic!("{stood:?}") };
    assert!((0.28..0.36).contains(&low) && (0.28..0.36).contains(&beside) && high < 0.003, "{stood:?}");
    // Too short a frame, or none at all, says nothing: everything may have rung on.
    assert_eq!(stood_before(&pcm, 1, 0, start, size / 8, rate, &bands), [f64::INFINITY; 3]);
    assert_eq!(stood_before(&pcm, 1, 0, start, 0, rate, &bands), [f64::INFINITY; 3]);
    // Before the file starts there is silence.
    let stood = stood_before(&pcm, 1, 0, 0, start, rate, &bands);
    assert!(stood.iter().all(|level| *level < 1e-9), "{stood:?}");
}

#[test]
fn a_ringing_note_keeps_the_series_it_was_struck_with() {
    let (_, before, after) = rung_into(57, 53, 1.2);
    let series = |analysis: &Analysis, key: u8| analysis.notes().into_iter().find(|n| n.note.key == key).unwrap().note;
    // Measured where it was struck, and not again where it has faded under another note.
    assert_eq!(series(&after, 57), series(&before, 57));
    // What is struck there takes the partials that rose with it: the ringing note owns none of
    // a carrier that stands well above what stood before the strike.
    let step = (1.2 * f64::from(RATE)) as usize;
    let mix = struck_apart(&[&[57], &[53]], 1.2);
    let levels: Vec<f64> = after.bands.iter().flat_map(|b| b.carriers.iter().map(|c| level(c, 0))).collect();
    let stood = stood_before(&mix, 1, 0, step, step, f64::from(RATE), &after.bands);
    let ringing = after.notes.iter().position(|n| n.key == 57).unwrap();
    let mut risen = 0;
    for ((carrier, level), stood) in after.bands.iter().flat_map(|b| &b.carriers).zip(&levels).zip(&stood) {
        let held: f64 = carrier.owners.iter().filter(|(note, _)| *note == ringing).map(|(_, share)| share).sum();
        assert!(held * level <= stood * (1.0 + 1e-9) + 1e-12, "{} Hz: {held} of {level}, {stood} stood", carrier.hz);
        risen += usize::from(*level > 4.0 * stood && *level > 1e-3);
    }
    assert!(risen >= 10, "{risen} carriers rose");
}

#[test]
fn a_ringing_note_is_followed_through_the_next_chord() {
    let (mix, before, mut after) = rung_into(48, 64, 0.6);
    // In its own chord it sounds to the end, and has fallen a little by then.
    let (seconds, fallen) = before.sounding(48, 0.0).unwrap();
    assert!((seconds - 0.6).abs() < 0.021, "{seconds}");
    assert!((2.0..15.0).contains(&fallen), "{fallen}");
    // In the next it sounds on from there; the further it had fallen, the shorter.
    let (on, end) = after.sounding(48, fallen).unwrap();
    assert!(on > 1.0 && end > fallen, "{on} s, {end} dB");
    let (less, _) = after.sounding(48, fallen + 20.0).unwrap();
    assert!(less < on - 0.2, "{less} after {on}");
    assert_eq!(after.sounding(48, 45.0).unwrap().0, 0.0);
    // The chord says which of its notes rings on, and that one sounds as long as it is told.
    let summary = |analysis: &Analysis, key: u8| analysis.notes().into_iter().find(|n| n.note.key == key).unwrap();
    assert_eq!(summary(&after, 48).since, Some(0.6));
    assert_eq!(summary(&after, 64).since, None);
    after.found(48, 0.8).unwrap();
    assert_eq!(summary(&after, 48).seconds, 0.8);
    after.found(48, 99.0).unwrap();
    assert!((summary(&after, 48).seconds - (mix.len() as f64 / f64::from(RATE) - 0.6)).abs() < 1e-3);
    // What cannot be: a time for a note struck here or one that is not there, no number.
    assert_eq!(after.found(64, 0.5), Err(Error::InvalidSettings));
    assert_eq!(after.found(99, 0.5), Err(Error::InvalidSettings));
    assert_eq!(after.found(48, f64::NAN), Err(Error::InvalidSettings));
    assert_eq!(after.found(48, -1.0), Err(Error::InvalidSettings));
    assert_eq!(after.sounding(48, -1.0), Err(Error::InvalidSettings));
    assert_eq!(after.sounding(48, f64::NAN), Err(Error::InvalidSettings));
    assert_eq!(after.sounding(99, 0.0), Err(Error::InvalidSettings));
    let step = (0.6 * f64::from(RATE)) as usize;
    let report = fit(&mix, RATE, 1, step..mix.len(), 60, |_, _| true).unwrap();
    let struck = notes_from_keys(&report, &[64]);
    for since in [f64::NAN, -0.1, f64::INFINITY] {
        let ringing = [Ringing { note: summary(&before, 48).note, since }];
        assert_eq!(analyze_with(&mix, RATE, 1, &report, &struck, &ringing).err(), Some(Error::InvalidSettings));
    }
    // A ringing note on a key struck again: the struck one stands for both.
    let again = [Ringing { note: struck[0], since: 0.6 }];
    let analysis = analyze_with(&mix, RATE, 1, &report, &struck, &again).unwrap();
    assert_eq!(analysis.notes().len(), 1);
    assert_eq!(analysis.notes()[0].since, None);
}

#[test]
fn a_chord_too_short_to_fit_is_measured_from_its_spectrum() {
    let keys = [52, 59, 64];
    let mix = struck_apart(&[&keys], 0.0);
    let whole = analysis(&mix.iter().map(|x| f64::from(*x)).collect::<Vec<_>>(), &keys).notes();
    for seconds in [0.12, 0.2] {
        let frames = (seconds * f64::from(RATE)) as usize;
        let report = fit(&mix, RATE, 1, 0..frames, 60, |_, _| true).unwrap();
        let short = analyze(&mix, RATE, 1, &report, &notes_from_keys(&report, &keys)).unwrap();
        // Each note is as loud as in the chord measured whole, and sounds to the chord's end.
        for (note, long) in short.notes().iter().zip(&whole) {
            assert!(note.carriers >= 8, "{seconds} s: {note:?}");
            assert!((note.level / long.level - 1.0).abs() < 0.3, "{seconds} s: {note:?} for {long:?}");
            assert!((note.seconds - seconds).abs() < 0.021, "{seconds} s: {note:?}");
        }
        // A note taken away leaves the others.
        let muted = short.apply(&mix, &[Edit { key: 59, semitones: 0.0, gain: 0.0, length: None }]).unwrap();
        let ideal: Vec<f64> = mix.iter().zip(string(59, 1.0)).map(|(m, x)| f64::from(*m) - x).collect();
        let inside = frames - RATE as usize / 50;
        let (muted, left) = (sdr(&ideal[..inside], &muted[..inside]), sdr(&ideal[..inside], &mix[..inside]));
        assert!(muted >= left + 2.0, "{seconds} s: {muted:.1} dB muted, {left:.1} dB left as it was");
    }
}

#[test]
fn a_pitch_estimate_from_part_of_a_chord_does_not_trim_the_edit() {
    let string = to_f32(&chord(&[60]));
    let pcm = string.repeat(5);
    let mut report = fit(&pcm, RATE, 1, 0..pcm.len(), 60, |_, _| true).unwrap();
    let notes = notes_from_keys(&report, &[60]);
    report.range = RATE as usize / 4..8 * RATE as usize;
    let end = pcm.len() - 128;
    let analysis = analyze_range(&pcm, RATE, 1, &report, 0..end, &notes, &[]).unwrap();
    let muted = analysis.apply(&pcm, &[Edit { key: 60, semitones: 0.0, gain: 0.0, length: None }]).unwrap();
    assert_ne!(muted[..report.range.start], pcm[..report.range.start]);
    assert_ne!(muted[report.range.end..end], pcm[report.range.end..end]);
    assert_eq!(muted[end..], pcm[end..]);
}

#[test]
fn swapping_left_and_right_preserves_a_notes_duration_and_level() {
    let mono = to_f32(&chord(&[60]));
    let measure = |right: bool| {
        let pcm: Vec<_> = mono.iter().flat_map(|&x| if right { [0.0, x] } else { [x, 0.0] }).collect();
        let report = fit(&pcm, RATE, 2, 0..mono.len(), 60, |_, _| true).unwrap();
        analyze(&pcm, RATE, 2, &report, &notes_from_keys(&report, &[60])).unwrap().notes()[0]
    };
    let left = measure(false);
    let right = measure(true);
    assert!(right.seconds > 0.5 && right.level > 0.0);
    assert_eq!((right.seconds, right.level), (left.seconds, left.level));
}
