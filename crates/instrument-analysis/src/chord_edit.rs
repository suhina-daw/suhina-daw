// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Experimental: one note of a struck chord re-pitched, re-leveled or muted in place.
//!
//! `modal::fit` says which partials the chord has and which notes they belong to. Their
//! waveforms are then measured on the recording itself: in overlapping frames from the strike,
//! every partial is a carrier at its frequency with a complex amplitude and a slope, and all the
//! carriers of a frame are solved together by least squares (the quasi-harmonic model of
//! Pantazis, Rosec and Stylianou 2008, whose slope also corrects each carrier's frequency).
//! An edit replaces only the edited note's carriers: the output is the input, less those
//! carriers as measured, plus the same carriers at their new frequencies. Nothing else is
//! synthesized, so an empty edit list returns the input sample for sample, and what the carriers
//! do not describe (the strike, noise, the room) stays where it was. Preparation only.
//!
//! A partial two notes share (an octave's, a fifth's) is split by what each note's neighbouring
//! partials lead one to expect of it (spectral smoothness, Klapuri 2003).
//!
//! Limits of this first version: one strike at the start of the fitted range, and only partials
//! the fit found. The notes can be given by key, since finding them is a problem of its own;
//! [`struck_notes`] finds those struck at a strike, and [`strikes`] the strikes of a stretch with
//! several, so each is a chord of its own.

use crate::{
    Error,
    modal::{Report, SourceNote},
};
use rustfft::{FftPlanner, num_complex::Complex64};
use std::f64::consts::{PI, TAU};

/// A mode no note predicts goes to the nearest series, lower partial numbers first.
const ORDER_COST: f64 = 2e-4;
const SERIES_PARTIALS: usize = 32;
/// For a note given by key: a mode this close (relative) to a partial of its series is that
/// partial, and the inharmonicities tried (0, then this many from 1e-5 to 4e-3).
const KEY_TOLERANCE: f64 = 0.003;
const KEY_GRID: usize = 40;
/// Frame lengths in seconds for carriers below each frequency: long frames tell a third's
/// partials apart (0.8 % of their frequency, 1.5 frame bins at each band's lower end), short ones
/// follow the fast upper partials.
const BANDS: [(f64, f64); 4] = [(1000.0, 0.372), (2000.0, 0.186), (4000.0, 0.093), (f64::INFINITY, 0.046)];
/// Carriers this many frame bins outside a band still take part in its frames.
const CONTEXT_BINS: f64 = 16.0;
/// Carriers closer than this many frame bins are one carrier.
const MERGE_BINS: f64 = 0.75;
/// What stood on a carrier before a strike counts what stood this many bins of the frame it is
/// measured in around it: closer than that, the frame shares a partial out between them.
const STOOD_BINS: f64 = 1.5;
/// Frequency corrections from the slopes, each at most half a bin: for the fit's modes, and again
/// once the notes' missing partials joined them.
const REFINE_PASSES: usize = 2;
const JOINT_PASSES: usize = 1;
/// Rounds of fitting the notes' series to the measured carriers: each reaches further up.
const REFIT_PASSES: usize = 4;
/// A carrier this far below its band's strongest (amplitude) keeps its frequency: its slopes
/// are noise.
const REFINE_FLOOR: f64 = 1e-3;
/// Added to the diagonal (relative): every unknown, and the slopes, which must not stand in for a
/// neighbouring carrier.
const RIDGE: f64 = 1e-9;
const SLOPE_RIDGE: f64 = 1e-3;
/// The first frame's window rises over this long and then stays up to the frame's centre, so the
/// strike's first moments weigh as much as what follows.
const RISE_SECONDS: f64 = 0.002;
/// A note counts as sounding until it is this far under its level at the strike.
pub const HEARD_DB: f64 = 40.0;
/// An edit fades out over this long before the end of what was measured, so the sound after it
/// goes on without a step.
const FADE_SECONDS: f64 = 0.01;
/// Sound after this long from the strike is left as it is.
const MAX_SECONDS: f64 = 20.0;

/// A note let go early fades out over this long before it is silent, at most over its length.
const RELEASE_SECONDS: f64 = 0.15;
/// A note made longer keeps its first moments as they were measured: this long, at most half of
/// the time it was found to sound.
const ONSET_SECONDS: f64 = 0.1;

/// One change to the note on `key`: `semitones` up or down, a linear `gain` (0 mutes), and with
/// a `length` the seconds from the strike after which it is silent (it sounds on as measured
/// without one). A length under the time the note was found to sound lets it go early; a longer
/// one slows its decay, so it reaches there what it was found to reach at its end, and may ring
/// past the end of what was measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub key: u8,
    pub semitones: f64,
    pub gain: f64,
    pub length: Option<f64>,
}

/// A note added to the chord: the note found on `from` played once more, `semitones` from where
/// it was found, at a linear `gain`, starting `at` seconds after the strike, for `length`
/// seconds (as long as the note was found without one). The note it is made from stays as it
/// is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Added {
    pub from: u8,
    pub semitones: f64,
    pub gain: f64,
    pub at: f64,
    pub length: Option<f64>,
}

/// How one note is put into the sound: which note, how much higher and louder, and how long it
/// sounds, if that is not as long as it was measured.
struct Put {
    note: usize,
    ratio: f64,
    gain: f64,
    seconds: Option<f64>,
    /// The frames from the note's strike to the start of what was measured.
    origin: f64,
}

/// One note of the chord: how many carriers it owns, alone or with another note, how loud it
/// starts (the root of its carriers' mean stereo power, in source units) and how
/// long it takes to fall [`HEARD_DB`] below that, at most the measured length. A note that rings
/// on from an earlier strike says how long before the chord it was struck (`since`), and sounds
/// as long as [`Analysis::found`] was told, where it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteSummary {
    pub note: SourceNote,
    pub carriers: usize,
    pub shared: usize,
    pub level: f64,
    pub seconds: f64,
    pub since: Option<f64>,
}

/// A note that rings on into the chord measured from a strike `since` seconds before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ringing {
    pub note: SourceNote,
    pub since: f64,
}

/// What is known of a note that rings on from an earlier strike: the seconds from that strike
/// to the start of what was measured, and how long it sounds on from there, once that is told.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rung {
    since: f64,
    found: Option<f64>,
}

/// One partial as measured: per channel and frame, the cosine and sine amplitudes at the frame's
/// centre and their change towards its end.
#[derive(Clone, Debug)]
struct Carrier {
    hz: f64,
    /// (note index, share of this carrier).
    owners: Vec<(usize, f64)>,
    frames: Vec<Vec<[f64; 4]>>,
}

#[derive(Clone, Debug)]
struct Band {
    size: usize,
    hop: usize,
    carriers: Vec<Carrier>,
}

/// A chord measured for editing.
#[derive(Clone, Debug)]
pub struct Analysis {
    sample_rate: u32,
    channels: usize,
    /// First frame of the strike, and how many frames from it were measured.
    start: usize,
    length: usize,
    notes: Vec<SourceNote>,
    /// Per note: what is known of one that rings on from an earlier strike.
    ringing: Vec<Option<Rung>>,
    bands: Vec<Band>,
}

/// The notes on `keys` as the fit's modes show them: the fundamental is the mode nearest the
/// key's pitch (within 70 cents; the key's own pitch without one), and the inharmonicity the one
/// whose stiff-string series meets the most of the modes' level, searched over a grid and then
/// fitted by least squares through the modes it meets.
pub fn notes_from_keys(report: &Report, keys: &[u8]) -> Vec<SourceNote> {
    let modes: Vec<(f64, f64)> = report
        .source_modes
        .iter()
        .map(|mode| (mode.parts[0].0, mode.parts.iter().map(|p| p.2.abs()).sum::<f64>()))
        .filter(|(hz, level)| *hz > 0.0 && level.is_finite())
        .collect();
    let series = |k: f64, b: f64| k * ((1.0 + b * k * k) / (1.0 + b)).sqrt();
    let mut notes: Vec<SourceNote> = keys
        .iter()
        .map(|key| {
            let pitch = 440.0 * 2.0_f64.powf((f64::from(*key) - 69.0) / 12.0);
            let f1 = modes
                .iter()
                .map(|(hz, _)| *hz)
                .filter(|hz| (1200.0 * (hz / pitch).log2()).abs() <= 70.0)
                .min_by(|a, b| (a / pitch).ln().abs().total_cmp(&(b / pitch).ln().abs()))
                .unwrap_or(pitch);
            // Per partial, the nearest mode within the tolerance: (k, ratio to f1, level).
            let met = |b: f64| -> Vec<(f64, f64, f64)> {
                (2..=SERIES_PARTIALS)
                    .filter_map(|k| {
                        let kf = k as f64;
                        modes
                            .iter()
                            .map(|(hz, level)| (hz / f1, *level))
                            .filter(|(ratio, _)| (ratio / series(kf, b) - 1.0).abs() <= KEY_TOLERANCE)
                            .min_by(|x, y| (x.0 - series(kf, b)).abs().total_cmp(&(y.0 - series(kf, b)).abs()))
                            .map(|(ratio, level)| (kf, ratio, level))
                    })
                    .collect()
            };
            // The square root keeps a few loud low partials, which say little about stiffness,
            // from deciding alone.
            let score = |b: f64| -> f64 {
                met(b)
                    .iter()
                    .map(|(k, ratio, level)| level.sqrt() * (1.0 - (ratio / series(*k, b) - 1.0).abs() / KEY_TOLERANCE))
                    .sum()
            };
            let grid = (0..=KEY_GRID).map(|step| {
                if step == 0 { 0.0 } else { 1e-5 * 400.0_f64.powf((step - 1) as f64 / (KEY_GRID - 1) as f64) }
            });
            let coarse = grid.map(|b| (b, score(b))).max_by(|x, y| x.1.total_cmp(&y.1)).map_or(0.0, |(b, _)| b);
            // (ratio / k)^2 - 1 = B (k^2 - (ratio / k)^2), through the modes the best one meets.
            let (mut xy, mut xx, mut points) = (0.0, 0.0, 0);
            for (k, ratio, level) in met(coarse) {
                let (x, y) = (k * k - (ratio / k).powi(2), (ratio / k).powi(2) - 1.0);
                xy += level.sqrt() * x * y;
                xx += level.sqrt() * x * x;
                points += 1;
            }
            let fine = if points >= 3 && xx > 0.0 { (xy / xx).clamp(0.0, 0.01) } else { coarse };
            let inharmonicity = if score(fine) >= score(coarse) { fine } else { coarse };
            SourceNote { key: *key, f0_hz: f1, inharmonicity }
        })
        .collect();
    notes.sort_by(|a, b| a.f0_hz.total_cmp(&b.f0_hz));
    notes
}

/// A note's partial `k` by the stiff-string series.
fn partial_hz(note: &SourceNote, k: usize) -> f64 {
    let kf = k as f64;
    kf * note.f0_hz * ((1.0 + note.inharmonicity * kf * kf) / (1.0 + note.inharmonicity)).sqrt()
}

/// Per carrier, the notes whose series has a partial there, with the partial's number: each
/// partial claims the carrier nearest to it, when that is as close as a frame can tell or as the
/// series is trusted. Two notes' partials on one carrier are what no frame of this length parts.
fn claims(carriers: &[f64], notes: &[SourceNote], rate: f64) -> Vec<Vec<(usize, usize)>> {
    let mut claims = vec![Vec::new(); carriers.len()];
    let top = carriers.iter().copied().fold(0.0, f64::max);
    for (index, note) in notes.iter().enumerate() {
        for k in 1..=SERIES_PARTIALS {
            let hz = partial_hz(note, k);
            if !(hz > 0.0 && hz <= top * 1.01) {
                break;
            }
            let within = (KEY_TOLERANCE * hz).max(MERGE_BINS * rate / frame_size(band_seconds(hz), rate) as f64);
            let nearest = carriers
                .iter()
                .enumerate()
                .map(|(carrier, other)| (carrier, (other - hz).abs()))
                .filter(|(_, distance)| *distance <= within)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some(claim) = nearest.and_then(|(carrier, _)| claims.get_mut(carrier))
                && claim.iter().all(|(note, _)| *note != index)
            {
                claim.push((index, k));
            }
        }
    }
    claims
}

/// Each carrier's owners among `notes`: (note index, share). A carrier one note claims is that
/// note's; one that several claim is shared by what each note's nearest unshared partials below
/// and above lead one to expect of it; one that none claims goes to the nearest series. `levels`
/// are the carriers' measured levels.
fn assign(carriers: &[f64], levels: &[f64], notes: &[SourceNote], rate: f64) -> Vec<Vec<(usize, f64)>> {
    let claims = claims(carriers, notes, rate);
    // Per note: the level of each partial it alone claims.
    let mut alone = vec![[0.0_f64; SERIES_PARTIALS + 1]; notes.len()];
    for (claim, level) in claims.iter().zip(levels) {
        if let [(note, k)] = claim.as_slice()
            && let Some(slot) = alone.get_mut(*note).and_then(|row| row.get_mut(*k))
        {
            *slot = slot.max(*level);
        }
    }
    let expected = |note: usize, k: usize| -> Option<f64> {
        let row = alone.get(note)?;
        let below = (1..k).rev().take(4).find_map(|j| row.get(j).filter(|v| **v > 0.0).map(|v| (j, *v)));
        let above = (k + 1..=SERIES_PARTIALS).take(4).find_map(|j| row.get(j).filter(|v| **v > 0.0).map(|v| (j, *v)));
        match (below, above) {
            (Some((i, a)), Some((j, b))) => {
                let position = (k - i) as f64 / (j - i) as f64;
                Some((a.ln() * (1.0 - position) + b.ln() * position).exp())
            }
            (Some((_, a)), None) | (None, Some((_, a))) => Some(a),
            (None, None) => None,
        }
    };
    carriers
        .iter()
        .zip(levels)
        .zip(&claims)
        .map(|((hz, level), claim)| match claim.as_slice() {
            [] => notes
                .iter()
                .enumerate()
                .map(|(index, note)| (index, series_distance(note, *hz)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(index, _)| vec![(index, 1.0)])
                .unwrap_or_default(),
            [(note, _)] => vec![(*note, 1.0)],
            several => {
                let guesses: Vec<Option<f64>> = several.iter().map(|(note, k)| expected(*note, *k)).collect();
                let known: f64 = guesses.iter().flatten().map(|g| g * g).sum();
                let unknown = guesses.iter().filter(|g| g.is_none()).count();
                // Notes with no unshared neighbour to judge by share what the others leave, as
                // powers: partials of unrelated phase add that way on average.
                let rest = if unknown == several.len() {
                    1.0
                } else {
                    ((level * level - known).max(0.0) / unknown.max(1) as f64).sqrt()
                };
                let weights: Vec<f64> = guesses.iter().map(|g| g.unwrap_or(rest).max(1e-12)).collect();
                let sum: f64 = weights.iter().sum();
                let shares: Vec<f64> = weights.iter().map(|w| (w / sum).clamp(0.05, 0.95)).collect();
                let total: f64 = shares.iter().sum();
                several.iter().zip(&shares).map(|((note, _), share)| (*note, share / total)).collect()
            }
        })
        .collect()
}

/// The relative distance from `hz` to the note's nearest partial, lower partial numbers first;
/// a mode below the fundamental is far from it.
fn series_distance(note: &SourceNote, hz: f64) -> f64 {
    let (f0, b) = (note.f0_hz, note.inharmonicity);
    if !(f0 > 0.0 && hz > 0.0) {
        return f64::INFINITY;
    }
    if hz < f0 * 0.99 {
        return f0 / hz;
    }
    (1..=SERIES_PARTIALS)
        .map(|k| {
            let kf = k as f64;
            (hz / (kf * f0 * ((1.0 + b * kf * kf) / (1.0 + b)).sqrt()) - 1.0).abs() + ORDER_COST * kf
        })
        .fold(f64::INFINITY, f64::min)
}

fn frame_size(seconds: f64, rate: f64) -> usize {
    let exponent = (seconds * rate).max(64.0).log2().round().clamp(6.0, 16.0);
    1_usize << exponent as u32
}

/// The frame in `range` the chord is struck at: two milliseconds before the first frame louder
/// than a twentieth of the range's loudest, on any channel. The start of the range when it holds
/// no sound or lies outside the samples.
pub fn strike(samples: &[f32], sample_rate: u32, channels: u16, range: std::ops::Range<usize>) -> usize {
    let channels = usize::from(channels.max(1));
    let frames = || samples.chunks_exact(channels).enumerate().skip(range.start).take(range.len());
    let loudest = |frame: &[f32]| frame.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
    let peak = frames().map(|(_, frame)| loudest(frame)).fold(0.0_f32, f32::max);
    let first = frames().find(|(_, frame)| loudest(frame) > peak * 0.05).map_or(range.start, |(index, _)| index);
    first.saturating_sub(sample_rate as usize / 500).max(range.start)
}

/// What the strikes in a range are found with: the hop the sound's change is measured over, in
/// seconds, the hops after and before a point that are compared, how many times the sound must
/// rise from one to the other, and how much of the range's loudest rise a strike must reach.
const STRIKE_HOP: f64 = 0.005;
const STRIKE_AFTER: usize = 4;
const STRIKE_BEFORE: usize = 12;
const STRIKE_RISE: f64 = 4.0;
const STRIKE_FLOOR: f64 = 0.01;

/// The frames in `range` where something is struck over sound that still rings, in order, each
/// at least `apart` frames after the one before and after the start of the range. A strike is
/// where the energy of the sound's change from sample to sample (which a ringing string has
/// little of and an attack much) is [`STRIKE_RISE`] times over the next 20 milliseconds what it
/// was over the 60 before, and at least a hundredth of the loudest such stretch in the range.
pub fn strikes(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    range: std::ops::Range<usize>,
    apart: usize,
) -> Vec<usize> {
    if channels == 0 || sample_rate == 0 {
        return Vec::new();
    }
    let channels = usize::from(channels);
    let hop = ((STRIKE_HOP * f64::from(sample_rate)) as usize).max(8);
    if range.start >= range.end || range.end > samples.len() / channels {
        return Vec::new();
    }
    let part = samples.get(range.start * channels..range.end * channels).unwrap_or_default();
    // Each hop's energy of change, averaged over the channels; a sample that is not finite counts
    // as silence.
    let energy: Vec<f64> = part
        .chunks_exact(hop * channels)
        .map(|chunk| {
            let pairs = chunk.iter().zip(chunk.iter().skip(channels));
            let sum: f64 = pairs.map(|(a, b)| f64::from(b - a).powi(2)).filter(|e| e.is_finite()).sum();
            sum / (hop * channels) as f64
        })
        .collect();
    let mean = |from: usize, to: usize| {
        let hops = energy.get(from..to.min(energy.len())).unwrap_or_default();
        hops.iter().sum::<f64>() / hops.len().max(1) as f64
    };
    let loudest = (0..energy.len()).map(|h| mean(h, h + STRIKE_AFTER)).fold(0.0, f64::max);
    let apart = apart.div_ceil(hop).max(STRIKE_AFTER);
    let mut found = Vec::new();
    let mut last = 0;
    for h in STRIKE_BEFORE..energy.len() {
        let (before, after) = (mean(h - STRIKE_BEFORE, h), mean(h, h + STRIKE_AFTER));
        // Silence has no strike: nothing is over nothing.
        let risen = after > 0.0 && after >= loudest * STRIKE_FLOOR && after >= before * STRIKE_RISE;
        if h < last + apart || !risen {
            continue;
        }
        // The attack lies in the hops compared: at the first of them that is a quarter of their
        // loudest.
        let peak =
            energy.get(h..(h + STRIKE_AFTER).min(energy.len())).unwrap_or_default().iter().copied().fold(0.0, f64::max);
        let at = (h..h + STRIKE_AFTER).find(|i| energy.get(*i).is_some_and(|e| *e >= peak * 0.25)).unwrap_or(h);
        found.push(range.start + at * hop);
        last = at;
    }
    found
}

/// How long a stretch from a strike its notes are looked for in, and the same before it for
/// what was ringing already, in seconds: long enough to tell the lowest notes' partials apart.
const STRUCK_SECONDS: f64 = 0.37;
/// A partial counts when at least this share of its level after the strike is new, and it
/// stands at least this share of the strongest such partial (-40 dB).
const STRUCK_RISE: f64 = 0.15;
const STRUCK_FLOOR: f64 = 0.01;
/// The lowest and highest partial looked at, in Hz.
const STRUCK_LOW_HZ: f64 = 27.0;
const STRUCK_HIGH_HZ: f64 = 10_000.0;
/// The strongest partials the notes are looked for among, and the longest transform.
const STRUCK_PARTIALS: usize = 200;
const STRUCK_SIZE: usize = 1 << 18;

/// The notes struck at the start of `range`: those whose partials rise there. The spectrum of
/// the first [`STRUCK_SECONDS`] of the range (less in a shorter range) is compared with that of
/// the same stretch before it; a partial that rose by [`STRUCK_RISE`] of its level counts, at
/// its level after the strike, and those partials are split into notes as a fit's modes are. A
/// note that only rings on from an earlier strike has no partial that rises, so it is no note
/// of this one. A note struck again while it rings as loud can be missed: its new sound may
/// meet the old in opposite phase. Two ringing partials close enough to beat can rise between
/// the two stretches and pass for a note that is not there.
pub fn struck_notes(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    range: std::ops::Range<usize>,
) -> Result<Vec<SourceNote>, Error> {
    Ok(crate::modal::notes_among(&partials(samples, sample_rate, channels, range, true)?))
}

/// The partials in the first [`STRUCK_SECONDS`] of `range` (less in a shorter range), lowest
/// first, as (frequency, amplitude): the peaks of its spectrum that stand within
/// [`STRUCK_FLOOR`] of the strongest, the [`STRUCK_PARTIALS`] strongest at most. With `risen`,
/// only those that rose by [`STRUCK_RISE`] of their level over the same stretch before the
/// range. Each channel is heard on its own and their powers summed: two channels that cancel
/// in a sum would pass for silence.
fn partials(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    range: std::ops::Range<usize>,
    risen: bool,
) -> Result<Vec<(f64, f64)>, Error> {
    let channels = usize::from(channels);
    if !(1..=2).contains(&channels) || sample_rate == 0 || !samples.len().is_multiple_of(channels) {
        return Err(Error::InvalidFormat);
    }
    let rate = f64::from(sample_rate);
    let total = samples.len() / channels;
    let (start, end) = (range.start.min(total), range.end.min(total));
    let longest = ((STRUCK_SECONDS * rate) as usize).min(STRUCK_SIZE / 2);
    let length = end.saturating_sub(start).min(longest);
    if length < 64 {
        return Ok(Vec::new());
    }
    let size = (length * 2).next_power_of_two();
    let fft = FftPlanner::<f64>::new().plan_fft_forward(size);
    let mut scratch = vec![Complex64::default(); fft.get_inplace_scratch_len()];
    // A four-term window: its side lobes lie 92 dB down, so none passes for a partial.
    let window = |i: usize| {
        let x = TAU * i as f64 / length as f64;
        0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
    };
    // What a partial of amplitude 1 stands at in the spectrum.
    let unit = (0..length).map(window).sum::<f64>() / 2.0;
    // The level in each bin of the `length` frames from `from`; before the file starts there
    // is silence, and a sample that is no number counts as silence.
    let mut spectrum = |from: isize| -> Vec<f64> {
        let mut powers = vec![0.0_f64; size / 2];
        let mut bins = vec![Complex64::default(); size];
        for channel in 0..channels {
            bins.fill(Complex64::default());
            for (i, bin) in bins.iter_mut().take(length).enumerate() {
                let frame = from.checked_add_unsigned(i).and_then(|at| usize::try_from(at).ok());
                let heard = frame.and_then(|at| samples.get(at * channels + channel)).map_or(0.0, |x| f64::from(*x));
                *bin = Complex64::new(if heard.is_finite() { heard * window(i) } else { 0.0 }, 0.0);
            }
            fft.process_with_scratch(&mut bins, &mut scratch);
            for (power, bin) in powers.iter_mut().zip(&bins) {
                *power += bin.norm_sqr();
            }
        }
        powers.iter().map(|power| power.sqrt() / unit.max(1e-300)).collect()
    };
    let after = spectrum(start as isize);
    let before = if risen { spectrum(start as isize - length as isize) } else { Vec::new() };
    let bin_hz = rate / size as f64;
    // A partial's level after the strike when enough of it is new, else nothing.
    let level = |bin: usize| -> f64 {
        let (now, was) = (after.get(bin).copied().unwrap_or(0.0), before.get(bin).copied().unwrap_or(0.0));
        if now - was >= STRUCK_RISE * now { now } else { 0.0 }
    };
    let mut partials: Vec<(f64, f64)> = Vec::new();
    for (bin, triple) in after.windows(3).enumerate().map(|(i, w)| (i + 1, w)) {
        let &[low, here, high] = triple else { continue };
        let hz = bin as f64 * bin_hz;
        if !(hz >= STRUCK_LOW_HZ && hz <= STRUCK_HIGH_HZ.min(rate * 0.45)) || here <= low || here < high {
            continue;
        }
        let level = level(bin);
        if level > 0.0 {
            // The peak's place between the bins, from the three levels around it.
            let (a, b, c) = (low.max(1e-300).ln(), here.max(1e-300).ln(), high.max(1e-300).ln());
            let bend = a - 2.0 * b + c;
            let offset = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            partials.push(((bin as f64 + offset) * bin_hz, level));
        }
    }
    let strongest = partials.iter().map(|(_, level)| *level).fold(0.0_f64, f64::max);
    partials.retain(|(_, level)| *level >= strongest * STRUCK_FLOOR);
    partials.sort_by(|a, b| b.1.total_cmp(&a.1));
    partials.truncate(STRUCK_PARTIALS);
    partials.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(partials)
}

/// Measures the chord `report` was fitted on, from its strike (`report.range.start`) to the end
/// of the fitted range, with its partials shared out among `notes` (`report.source_notes`, or
/// [`notes_from_keys`]).
pub fn analyze(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    report: &Report,
    notes: &[SourceNote],
) -> Result<Analysis, Error> {
    analyze_with(samples, sample_rate, channels, report, notes, &[])
}

/// [`analyze`], with the notes that ring on into the chord from earlier strikes: `ringing`
/// notes take their share of the partials as the chord's own notes do, so what rings on is no
/// part of a note struck here, and can be changed on through the chord. A ringing note on the
/// key of one of `notes` was struck again: the struck one stands for both.
pub fn analyze_with(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    report: &Report,
    notes: &[SourceNote],
    ringing: &[Ringing],
) -> Result<Analysis, Error> {
    analyze_range(samples, sample_rate, channels, report, report.range.clone(), notes, ringing)
}

/// Measures the actual chord, including any sustain after the instrument fit's shorter
/// window. A fit may restart at a later pitch, but that cannot move the chord's strike.
pub fn analyze_range(
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    report: &Report,
    range: std::ops::Range<usize>,
    notes: &[SourceNote],
    ringing: &[Ringing],
) -> Result<Analysis, Error> {
    if ringing.iter().any(|rung| !(rung.since.is_finite() && rung.since >= 0.0)) {
        return Err(Error::InvalidSettings);
    }
    let mut rings: Vec<Option<Rung>> = vec![None; notes.len()];
    let mut all = notes.to_vec();
    for rung in ringing {
        if all.iter().all(|note| note.key != rung.note.key) {
            all.push(rung.note);
            rings.push(Some(Rung { since: rung.since, found: None }));
        }
    }
    let notes = &all[..];
    let channels = usize::from(channels);
    if !(1..=2).contains(&channels) || sample_rate == 0 || !samples.len().is_multiple_of(channels) {
        return Err(Error::InvalidFormat);
    }
    if samples.iter().any(|x| !x.is_finite()) {
        return Err(Error::NonFinite);
    }
    let rate = f64::from(sample_rate);
    let total = samples.len() / channels;
    let start = range.start;
    if start > total {
        return Err(Error::InvalidRange);
    }
    let length = (range.end.min(total).max(start) - start).min((MAX_SECONDS * rate) as usize);
    let fitted = usize::from(report.channel).min(channels - 1);
    let signals: Vec<Vec<f64>> = (0..channels)
        .map(|channel| {
            samples
                .chunks_exact(channels)
                .skip(start)
                .take(length)
                .map(|frame| f64::from(frame.get(channel).copied().unwrap_or(0.0)))
                .collect()
        })
        .collect();

    // The fit's modes as (frequency, magnitude), measured and their frequencies corrected.
    let mut modes: Vec<(f64, f64)> = report
        .source_modes
        .iter()
        .map(|mode| (mode.parts[0].0, mode.parts.iter().map(|p| p.2.abs()).sum::<f64>()))
        .filter(|(hz, magnitude)| *hz > 0.0 && *hz < rate * 0.49 && magnitude.is_finite())
        .collect();
    // A chord too short to follow a partial's decay in has no modes: the partials its spectrum
    // shows stand in for them.
    if modes.is_empty() {
        let heard = partials(samples, sample_rate, channels as u16, start..start + length, false)?;
        modes.extend(heard.into_iter().filter(|(hz, _)| *hz < rate * 0.49));
    }
    let top = modes.iter().map(|(hz, _)| *hz).fold(0.0, f64::max);
    let first = build(&signals, rate, fitted, modes, REFINE_PASSES);
    let measured: Vec<(f64, f64)> =
        first.iter().flat_map(|b| b.carriers.iter().map(|c| (c.hz, level(c, fitted)))).collect();

    // The notes again from the corrected frequencies, and the partials their series predict
    // where the fit found none: a partial close to another note's stronger one, mostly.
    let held: Vec<bool> = rings.iter().map(Option::is_some).collect();
    let notes = refit(notes, &held, &measured, rate);
    let mut wanted = measured;
    for note in &notes {
        for k in 1..=SERIES_PARTIALS {
            let hz = partial_hz(note, k);
            if !(hz > 0.0 && hz <= top * 1.01) {
                break;
            }
            let bin = rate / frame_size(band_seconds(hz), rate) as f64;
            if wanted.iter().all(|(other, _)| (other - hz).abs() >= MERGE_BINS * bin) {
                wanted.push((hz, 0.0));
            }
        }
    }
    let mut bands = build(&signals, rate, fitted, wanted, JOINT_PASSES);

    let frequencies: Vec<f64> = bands.iter().flat_map(|b| b.carriers.iter().map(|c| c.hz)).collect();
    let levels: Vec<f64> = bands.iter().flat_map(|b| b.carriers.iter().map(|c| level(c, fitted))).collect();
    let mut owners = assign(&frequencies, &levels, &notes, rate);
    // A note that rings on has no more of a partial than stood there before the strike: what
    // rose with the strike is the struck notes'. Without this a ringing note's series, which
    // fits its faded upper partials loosely, takes a struck note's partial that lies near.
    if held.contains(&true) {
        let since = rings.iter().flatten().map(|rung| rung.since).fold(f64::INFINITY, f64::min);
        let stood = stood_before(samples, channels, fitted, start, (since * rate) as usize, rate, &bands);
        for (((owners, hz), level), stood) in owners.iter_mut().zip(&frequencies).zip(&levels).zip(stood) {
            hold_back(owners, *hz, stood / level.max(1e-300), &notes, &held);
        }
    }
    let mut owners = owners.into_iter();
    for carrier in bands.iter_mut().flat_map(|b| b.carriers.iter_mut()) {
        carrier.owners = owners.next().unwrap_or_default();
    }
    Ok(Analysis { sample_rate, channels, start, length, notes, ringing: rings, bands })
}

/// What can have rung on in each carrier, in the bands' order: its level on channel `fitted`
/// before frame `start`, measured as the chord is, in one frame of each band that ends at the
/// strike, with what stood on the carriers too close to it for that frame to tell apart. The
/// frame is twice as long as the band's own, since nothing is struck in it, and no longer than
/// `within` frames, in which every ringing note sounded. Before the file starts there is
/// silence.
fn stood_before(
    samples: &[f32],
    channels: usize,
    fitted: usize,
    start: usize,
    within: usize,
    rate: f64,
    bands: &[Band],
) -> Vec<f64> {
    let mut stood = Vec::new();
    for (index, band) in bands.iter().enumerate() {
        let size = (band.size * 2).min(within);
        let hop = size / 4;
        // Too short a frame tells nothing apart: every carrier may have rung on whole.
        if band.carriers.is_empty() || size < band.size / 2 || hop == 0 {
            stood.extend(band.carriers.iter().map(|_| f64::INFINITY));
            continue;
        }
        let signal: Vec<f64> = (0..size)
            .map(|n| {
                let frame = (start + n).checked_sub(size);
                frame.and_then(|at| samples.get(at * channels + fitted)).map_or(0.0, |x| f64::from(*x))
            })
            .collect();
        let bin = rate / size as f64;
        let reach = CONTEXT_BINS * bin;
        let (low, high) = (band.carriers.first().map_or(0.0, |c| c.hz), band.carriers.last().map_or(0.0, |c| c.hz));
        let context: Vec<f64> = bands
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .flat_map(|(_, band)| band.carriers.iter().map(|c| c.hz))
            .filter(|hz| *hz > low - reach && *hz < high + reach)
            .collect();
        let mut own: Vec<f64> = band.carriers.iter().map(|c| c.hz).collect();
        let measured = measure(&signal, rate, size, hop, false, &mut own, &context, 0);
        let powers: Vec<f64> = (0..own.len())
            .map(|carrier| {
                measured.get(carrier).and_then(|frames| frames.last()).map_or(0.0, |[p, q, ..]| p * p + q * q)
            })
            .collect();
        for hz in &own {
            let near = own.iter().zip(&powers).filter(|(other, _)| (*other - hz).abs() < STOOD_BINS * bin);
            stood.push(near.map(|(_, power)| power).sum::<f64>().sqrt());
        }
    }
    stood
}

/// Takes from the ringing notes (`held`) among a carrier's `owners` what they hold over
/// `share` of it together, and gives that to its struck owners by their shares; a carrier no
/// struck note owns gives it to the struck note whose series lies nearest. A chord with no
/// struck note keeps its owners.
fn hold_back(owners: &mut Vec<(usize, f64)>, hz: f64, share: f64, notes: &[SourceNote], held: &[bool]) {
    let rings = |note: usize| held.get(note).copied().unwrap_or(false);
    let ringing: f64 = owners.iter().filter(|(note, _)| rings(*note)).map(|(_, share)| share).sum();
    // No number, as nothing over nothing, holds nothing back.
    if !(share >= 0.0 && ringing > share) {
        return;
    }
    let struck: f64 = owners.iter().filter(|(note, _)| !rings(*note)).map(|(_, share)| share).sum();
    let freed = ringing - share;
    let nearest = notes
        .iter()
        .enumerate()
        .filter(|(index, _)| !rings(*index))
        .map(|(index, note)| (index, series_distance(note, hz)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index);
    if struck <= 0.0 && nearest.is_none() {
        return;
    }
    for (note, part) in owners.iter_mut() {
        if rings(*note) {
            *part *= share / ringing;
        } else if struck > 0.0 {
            *part += freed * *part / struck;
        }
    }
    if let (true, Some(note)) = (struck <= 0.0, nearest) {
        owners.push((note, freed));
    }
}

/// The frame length of the band `hz` is in.
fn band_seconds(hz: f64) -> f64 {
    BANDS.iter().find(|(high, _)| hz < *high).or(BANDS.last()).map_or(0.05, |(_, seconds)| *seconds)
}

/// A carrier's level over its first frames on one channel.
fn level(carrier: &Carrier, channel: usize) -> f64 {
    let frames = carrier.frames.get(channel).map_or(&[][..], Vec::as_slice);
    let early = frames.get(..frames.len().min(4)).unwrap_or(&[]);
    (early.iter().map(|[p, q, ..]| p * p + q * q).sum::<f64>() / early.len().max(1) as f64).sqrt()
}

/// Each note's fundamental and inharmonicity by least squares through the carriers its series
/// claims, `(f_k / k)^2 = F (1 + B k^2)`: through those it claims alone when there are enough,
/// since a shared carrier's frequency is a blend. A note with too few carriers, or whose
/// fundamental would move by more than 1 %, stays. So does a note that is `held`: one that rings
/// on from an earlier strike, whose series was measured there, where it was loudest.
fn refit(notes: &[SourceNote], held: &[bool], carriers: &[(f64, f64)], rate: f64) -> Vec<SourceNote> {
    let frequencies: Vec<f64> = carriers.iter().map(|(hz, _)| *hz).collect();
    let mut current = notes.to_vec();
    for _ in 0..REFIT_PASSES {
        let claims = claims(&frequencies, &current, rate);
        for (index, note) in current.iter_mut().enumerate() {
            if held.get(index).copied().unwrap_or(false) {
                continue;
            }
            // (k, frequency, level, alone)
            let points: Vec<(usize, f64, f64, bool)> = claims
                .iter()
                .zip(carriers)
                .filter_map(|(claim, (hz, level))| {
                    claim.iter().find(|(n, _)| *n == index).map(|(_, k)| (*k, *hz, *level, claim.len() == 1))
                })
                .collect();
            let alone = points.iter().filter(|point| point.3).count();
            let (mut sw, mut sx, mut sy, mut sxx, mut sxy, mut used) = (0.0, 0.0, 0.0, 0.0, 0.0, 0);
            for (k, hz, level, _) in points.iter().filter(|point| point.3 || alone < 4) {
                let (weight, x, y) = (level.sqrt(), (k * k) as f64, (hz / *k as f64).powi(2));
                sw += weight;
                sx += weight * x;
                sy += weight * y;
                sxx += weight * x * x;
                sxy += weight * x * y;
                used += 1;
            }
            let determinant = sw * sxx - sx * sx;
            if used < 4 || determinant.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let slope = (sw * sxy - sx * sy) / determinant;
            let intercept = (sy - slope * sx) / sw;
            if intercept.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let inharmonicity = (slope / intercept).clamp(0.0, 0.01);
            let f0_hz = (intercept * (1.0 + inharmonicity)).sqrt();
            let given = notes.get(index).map_or(note.f0_hz, |n| n.f0_hz);
            if (f0_hz / given - 1.0).abs() <= 0.01 {
                *note = SourceNote { f0_hz, inharmonicity, ..*note };
            }
        }
    }
    current
}

/// Carriers on `frequencies` (frequency, weight) in their bands, measured on every channel. Ones
/// closer than a band's frames tell apart become one; the fitted channel's `passes` corrections
/// set the frequencies the other channel is measured at.
fn build(signals: &[Vec<f64>], rate: f64, fitted: usize, mut frequencies: Vec<(f64, f64)>, passes: usize) -> Vec<Band> {
    frequencies.sort_by(|a, b| a.0.total_cmp(&b.0));
    let channels = signals.len();
    let mut bands = Vec::new();
    let mut low = 0.0;
    for (high, seconds) in BANDS {
        let size = frame_size(seconds, rate);
        let bin = rate / size as f64;
        let mut carriers: Vec<Carrier> = Vec::new();
        let mut weights: Vec<f64> = Vec::new();
        for (hz, magnitude) in frequencies.iter().filter(|(hz, _)| *hz >= low && *hz < high) {
            let weight = magnitude.max(1e-12);
            match (carriers.last_mut(), weights.last_mut()) {
                (Some(carrier), Some(sum)) if hz - carrier.hz < MERGE_BINS * bin => {
                    carrier.hz = (carrier.hz * *sum + hz * weight) / (*sum + weight);
                    *sum += weight;
                }
                _ => {
                    carriers.push(Carrier { hz: *hz, owners: Vec::new(), frames: Vec::new() });
                    weights.push(weight);
                }
            }
        }
        bands.push(Band { size, hop: size / 4, carriers });
        low = high;
    }
    let order: Vec<usize> = std::iter::once(fitted).chain((0..channels).filter(|c| *c != fitted)).collect();
    for index in 0..bands.len() {
        let (size, hop) = bands.get(index).map_or((0, 0), |band| (band.size, band.hop));
        let reach = CONTEXT_BINS * rate / size.max(1) as f64;
        let (band_low, band_high) = (
            bands.get(index).and_then(|b| b.carriers.first()).map_or(0.0, |c| c.hz),
            bands.get(index).and_then(|b| b.carriers.last()).map_or(0.0, |c| c.hz),
        );
        let context: Vec<f64> = bands
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .flat_map(|(_, band)| band.carriers.iter().map(|c| c.hz))
            .filter(|hz| *hz > band_low - reach && *hz < band_high + reach)
            .collect();
        let Some(band) = bands.get_mut(index) else { continue };
        if band.carriers.is_empty() {
            continue;
        }
        let mut own: Vec<f64> = band.carriers.iter().map(|c| c.hz).collect();
        band.carriers.iter_mut().for_each(|c| c.frames = vec![Vec::new(); channels]);
        for (position, channel) in order.iter().enumerate() {
            let signal = signals.get(*channel).map_or(&[][..], Vec::as_slice);
            let passes = if position == 0 { passes } else { 0 };
            let measured = measure(signal, rate, size, hop, true, &mut own, &context, passes);
            for (carrier, frames) in band.carriers.iter_mut().zip(measured) {
                if let Some(slot) = carrier.frames.get_mut(*channel) {
                    *slot = frames;
                }
            }
        }
        for (carrier, hz) in band.carriers.iter_mut().zip(&own) {
            carrier.hz = *hz;
        }
    }
    bands
}

/// The window of frame `first` or of any later frame: a Hann window, whose first half in the
/// first frame is a short rise and then one.
fn window(size: usize, rate: f64, first: bool) -> Vec<f64> {
    let rise = ((RISE_SECONDS * rate) as usize).clamp(1, (size / 8).max(1));
    (0..size)
        .map(|n| {
            if first && n < size / 2 {
                if n < rise { 0.5 - 0.5 * (PI * n as f64 / rise as f64).cos() } else { 1.0 }
            } else {
                0.5 - 0.5 * (TAU * n as f64 / size as f64).cos()
            }
        })
        .collect()
}

/// `signal` measured in Hann frames of `size` every `hop` samples from its start: for each of
/// `own`'s carriers and each frame, the cosine and sine amplitudes at the frame's centre and
/// their change to its end. `context` carriers take part in the solve and are dropped. Each
/// refinement pass moves `own` by the frequency error the slopes show and measures again. A
/// signal that is `struck` starts at a strike, and its first frame has the strike's window;
/// one that is not is measured in Hann frames throughout.
#[allow(clippy::too_many_arguments)]
fn measure(
    signal: &[f64],
    rate: f64,
    size: usize,
    hop: usize,
    struck: bool,
    own: &mut [f64],
    context: &[f64],
    passes: usize,
) -> Vec<Vec<[f64; 4]>> {
    let half = size as f64 / 2.0;
    let frames = if signal.len() <= size { 1 } else { (signal.len() - size).div_ceil(hop.max(1)) + 1 };
    let bin = rate / size as f64;
    let mut result = vec![vec![[0.0; 4]; frames]; own.len()];
    for pass in 0..=passes {
        let all: Vec<f64> = own.iter().chain(context).copied().collect();
        let unknowns = all.len() * 4;
        // Columns: per carrier cos, sin, and both times the position in the frame (-1..1), each
        // under the root of the window so that plain dot products weigh by the window. The
        // first frame's window is not a Hann window, so there every pair of carriers counts.
        // `valid` is how many of the frame's samples the signal has: what lies past its end is
        // left out of the solve, not taken for silence.
        let system = |first: bool, valid: usize| -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
            // What is left of the window falls to nothing over its last moments, as the first
            // frame's rises: a step there would let every carrier meet every other.
            let fall = ((RISE_SECONDS * rate) as usize).clamp(1, (size / 8).max(1));
            let cut = |n: usize| match valid.checked_sub(n) {
                None | Some(0) => 0.0,
                Some(left) if valid < size && left < fall => 0.5 - 0.5 * (PI * left as f64 / fall as f64).cos(),
                Some(_) => 1.0,
            };
            let root: Vec<f64> =
                window(size, rate, first).iter().enumerate().map(|(n, w)| (w * cut(n)).sqrt()).collect();
            // Under a Hann window carriers far from each other do not meet.
            let whole = !first;
            let mut columns = vec![0.0; unknowns * size];
            for (k, hz) in all.iter().enumerate() {
                let omega = TAU * hz / rate;
                for n in 0..size {
                    let offset = n as f64 - half;
                    let (sin, cos) = (omega * offset).sin_cos();
                    let (weight, slope) = (root.get(n).copied().unwrap_or(0.0), offset / half);
                    for (part, value) in [cos, sin, slope * cos, slope * sin].into_iter().enumerate() {
                        if let Some(slot) = columns.get_mut((k * 4 + part) * size + n) {
                            *slot = weight * value;
                        }
                    }
                }
            }
            let column = |index: usize| columns.get(index * size..(index + 1) * size).unwrap_or(&[]);
            let mut gram = vec![0.0; unknowns * unknowns];
            for i in 0..unknowns {
                for j in 0..=i {
                    let (hz_i, hz_j) = (all.get(i / 4).copied().unwrap_or(0.0), all.get(j / 4).copied().unwrap_or(0.0));
                    if whole && (hz_i - hz_j).abs() > CONTEXT_BINS * bin {
                        continue;
                    }
                    let dot: f64 = column(i).iter().zip(column(j)).map(|(a, b)| a * b).sum();
                    let ridge = if i == j { 1.0 + RIDGE + if i % 4 >= 2 { SLOPE_RIDGE } else { 0.0 } } else { 1.0 };
                    if let Some(slot) = gram.get_mut(i * unknowns + j) {
                        *slot = dot * ridge;
                    }
                }
            }
            Some((root, columns, cholesky(gram, unknowns)?))
        };
        let valid = |f: usize| signal.len().saturating_sub(f * hop).min(size);
        let Some(steady) = system(false, size) else { return result };
        let opening = match struck.then(|| system(true, valid(0))) {
            Some(None) => return result,
            opening => opening.flatten(),
        };
        // The last frame reaches past the end of the signal; solved with what it has of it, when
        // that can be solved.
        let closing =
            Some(valid(frames - 1)).filter(|valid| frames > 1 && *valid < size).and_then(|v| system(false, v));
        let mut frame = vec![0.0; size];
        let mut right = vec![0.0; unknowns];
        // Per own carrier: the slopes' frequency evidence, weighted by level.
        let mut evidence = vec![(0.0, 0.0); own.len()];
        for f in 0..frames {
            let from = f * hop;
            let (root, columns, factor) = match (&opening, &closing, f) {
                (Some(opening), _, 0) => opening,
                (_, Some(closing), f) if f + 1 == frames => closing,
                _ => &steady,
            };
            for (n, slot) in frame.iter_mut().enumerate() {
                *slot = signal.get(from + n).copied().unwrap_or(0.0) * root.get(n).copied().unwrap_or(0.0);
            }
            for (index, slot) in right.iter_mut().enumerate() {
                let column = columns.get(index * size..(index + 1) * size).unwrap_or(&[]);
                *slot = column.iter().zip(&frame).map(|(a, b)| a * b).sum();
            }
            solve(factor, unknowns, &mut right);
            for (k, frames_of) in result.iter_mut().enumerate() {
                let value = |part: usize| right.get(k * 4 + part).copied().unwrap_or(0.0);
                let (p, q, ps, qs) = (value(0), value(1), value(2), value(3));
                if let Some(slot) = frames_of.get_mut(f) {
                    *slot = [p, q, ps, qs];
                }
                if let Some((turn, level)) = evidence.get_mut(k) {
                    *turn += ps * q - qs * p;
                    *level += p * p + q * q;
                }
            }
        }
        if pass == passes {
            break;
        }
        let strongest = evidence.iter().map(|(_, level)| *level).fold(0.0, f64::max);
        let before = own.to_vec();
        for (index, (turn, level)) in evidence.iter().enumerate() {
            if !(*level > 0.0 && *level >= REFINE_FLOOR * REFINE_FLOOR * strongest) {
                continue;
            }
            // Radians per half frame to Hz.
            let delta = turn / level / half * rate / TAU;
            let Some(old) = before.get(index).copied() else { continue };
            let moved = (old + delta.clamp(-0.5 * bin, 0.5 * bin)).clamp(1.0, rate * 0.49);
            // Never into a neighbour: two carriers on one frequency cannot be told apart.
            let clear = before
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, hz)| *hz)
                .chain(context.iter().copied())
                .all(|other| (other - moved).abs() >= MERGE_BINS * bin || (other - moved).abs() >= (other - old).abs());
            if clear && let Some(slot) = own.get_mut(index) {
                *slot = moved;
            }
        }
    }
    result
}

/// The lower Cholesky factor of a symmetric matrix given by its lower triangle, in place; none
/// when it is not positive definite.
fn cholesky(mut matrix: Vec<f64>, size: usize) -> Option<Vec<f64>> {
    for j in 0..size {
        let mut diagonal = *matrix.get(j * size + j)?;
        for k in 0..j {
            let value = *matrix.get(j * size + k)?;
            diagonal -= value * value;
        }
        if !(diagonal > 0.0 && diagonal.is_finite()) {
            return None;
        }
        let root = diagonal.sqrt();
        *matrix.get_mut(j * size + j)? = root;
        for i in j + 1..size {
            let mut value = *matrix.get(i * size + j)?;
            if value != 0.0 || j > 0 {
                let (row_i, row_j) = (matrix.get(i * size..i * size + j)?, matrix.get(j * size..j * size + j)?);
                value -= row_i.iter().zip(row_j).map(|(a, b)| a * b).sum::<f64>();
            }
            *matrix.get_mut(i * size + j)? = value / root;
        }
    }
    Some(matrix)
}

/// Solves `L Lᵀ x = right` in place.
fn solve(factor: &[f64], size: usize, right: &mut [f64]) {
    for i in 0..size {
        let row = factor.get(i * size..i * size + i).unwrap_or(&[]);
        let sum: f64 = row.iter().zip(right.iter()).map(|(a, b)| a * b).sum();
        let diagonal = factor.get(i * size + i).copied().unwrap_or(1.0);
        if let Some(slot) = right.get_mut(i) {
            *slot = (*slot - sum) / diagonal;
        }
    }
    for i in (0..size).rev() {
        let mut sum = 0.0;
        for k in i + 1..size {
            sum += factor.get(k * size + i).copied().unwrap_or(0.0) * right.get(k).copied().unwrap_or(0.0);
        }
        let diagonal = factor.get(i * size + i).copied().unwrap_or(1.0);
        if let Some(slot) = right.get_mut(i) {
            *slot = (*slot - sum) / diagonal;
        }
    }
}

impl Analysis {
    /// The notes found in the chord, lowest first.
    pub fn notes(&self) -> Vec<NoteSummary> {
        self.notes
            .iter()
            .enumerate()
            .map(|(index, note)| {
                let owned =
                    self.bands.iter().flat_map(|b| &b.carriers).filter(|c| c.owners.iter().any(|(n, _)| *n == index));
                let (mut carriers, mut shared) = (0, 0);
                for carrier in owned {
                    carriers += 1;
                    shared += usize::from(carrier.owners.len() > 1);
                }
                let (level, seconds) = self.envelope(index);
                let since = self.rung(index).map(|rung| rung.since);
                NoteSummary { note: *note, carriers, shared, level, seconds, since }
            })
            .collect()
    }

    fn rung(&self, note: usize) -> Option<Rung> {
        self.ringing.get(note).copied().flatten()
    }

    /// A note's level at the strike and the seconds it stays within [`HEARD_DB`] of it; a note
    /// that rings on from an earlier strike sounds as long as [`Self::found`] was told.
    fn envelope(&self, note: usize) -> (f64, f64) {
        let (level, seconds, _) = self.sounds(note, 0.0);
        (level, self.rung(note).and_then(|rung| rung.found).unwrap_or(seconds))
    }

    /// A note's level where the measurement starts, the seconds it stays within [`HEARD_DB`]
    /// of the level it was struck at, and how far under that level it is at the end, in dB:
    /// `fallen` is how far under it the note is at the start already (0 for a note struck
    /// here). Average powers across channels on a grid of 20 ms. The time is read from
    /// the carriers the note owns alone when it has some: a shared one sounds on with the other
    /// note. A note that rings on is followed in the carriers it owns alone only, from their
    /// mean level over the first tenth of a second (the strike it rings into reaches every
    /// carrier for a moment): with none, nothing says it still sounds.
    fn sounds(&self, note: usize, fallen: f64) -> (f64, f64, f64) {
        const STEP_SECONDS: f64 = 0.02;
        let rate = f64::from(self.sample_rate);
        let total = self.length as f64 / rate;
        let steps = (total / STEP_SECONDS).ceil() as usize;
        let mut power = vec![0.0_f64; steps.max(1)];
        let mut alone = vec![0.0_f64; steps.max(1)];
        let mut unshared = 0;
        for band in &self.bands {
            let (half, hop) = (band.size as f64 / 2.0, band.hop.max(1) as f64);
            for carrier in &band.carriers {
                let share: f64 = carrier.owners.iter().filter(|(n, _)| *n == note).map(|(_, s)| *s).sum();
                if share <= 0.0 {
                    continue;
                };
                let own = carrier.owners.len() == 1;
                unshared += usize::from(own);
                // Keep both sides of a stereo recording, even when their phases cancel.
                for frames in carrier.frames.iter().filter(|frames| !frames.is_empty()) {
                    for (step, (slot, alone)) in power.iter_mut().zip(alone.iter_mut()).enumerate() {
                        // The frame whose center is nearest, read at this moment through its slope.
                        let at = step as f64 * STEP_SECONDS * rate;
                        let frame = (((at - half) / hop).round().max(0.0) as usize).min(frames.len() - 1);
                        let Some([p, q, ps, qs]) = frames.get(frame) else { continue };
                        let slope = ((at - (frame as f64 * hop + half)) / half).clamp(-1.0, 1.0);
                        let value = share * share * ((p + slope * ps).powi(2) + (q + slope * qs).powi(2))
                            / self.channels as f64;
                        *slot += value;
                        if own {
                            *alone += value;
                        }
                    }
                }
            }
        }
        let early =
            |power: &[f64]| power.get(..power.len().min((0.1 / STEP_SECONDS) as usize + 1)).unwrap_or(&[]).to_vec();
        // The loudest of the first tenth of a second stands for the strike.
        let strike = |power: &[f64]| early(power).iter().copied().fold(0.0, f64::max);
        let rings = self.rung(note).is_some();
        let (timed, start) = match (rings, unshared) {
            (false, 3..) => (&alone, strike(&alone)),
            (false, _) => (&power, strike(&power)),
            (true, 1..) => (&alone, early(&alone).iter().sum::<f64>() / early(&alone).len().max(1) as f64),
            (true, 0) => return (strike(&power).sqrt(), 0.0, fallen.max(HEARD_DB)),
        };
        let left = HEARD_DB - fallen;
        let floor = start * 10.0_f64.powf(-left / 10.0);
        let last = timed.iter().rposition(|value| *value > floor && floor > 0.0 && left > 0.0);
        let seconds = last.map_or(0.0, |step| ((step + 1) as f64 * STEP_SECONDS).min(total));
        // How far it fell by the end: from the mean of the last steps, and never back up.
        let ending = timed.get(timed.len().saturating_sub(3)..).unwrap_or(&[]);
        let end = ending.iter().sum::<f64>() / ending.len().max(1) as f64;
        let drop = if start > 0.0 && end > 0.0 { 10.0 * (start / end).log10() } else { HEARD_DB };
        (strike(&power).sqrt(), seconds, fallen + drop.clamp(0.0, 10.0 * HEARD_DB))
    }

    /// How long the note on `key` sounds from where the measurement starts, and how far under
    /// the level it was struck at it is at the end, in dB. `fallen` is how far under that level
    /// it is at the start: 0 for a note struck here, and for one that rings on, what this gave
    /// for it in the chord before.
    pub fn sounding(&self, key: u8, fallen: f64) -> Result<(f64, f64), Error> {
        if !(fallen.is_finite() && fallen >= 0.0) {
            return Err(Error::InvalidSettings);
        }
        let (_, seconds, fallen) = self.sounds(self.index(key)?, fallen);
        Ok((seconds, fallen))
    }

    /// Says how long the note on `key`, which rings on from an earlier strike, sounds on from
    /// where the measurement starts: [`Self::sounding`] gives it, from how far the note fell
    /// before. A note struck here is refused: it sounds as long as it is measured to.
    pub fn found(&mut self, key: u8, seconds: f64) -> Result<(), Error> {
        let index = self.index(key)?;
        let total = self.length as f64 / f64::from(self.sample_rate);
        match self.ringing.get_mut(index) {
            Some(Some(rung)) if seconds.is_finite() && seconds >= 0.0 => {
                rung.found = Some(seconds.min(total));
                Ok(())
            }
            _ => Err(Error::InvalidSettings),
        }
    }

    /// Every carrier, lowest first in each band: its frequency and its owners as (key, share).
    pub fn carriers(&self) -> Vec<(f64, Vec<(u8, f64)>)> {
        self.bands
            .iter()
            .flat_map(|band| &band.carriers)
            .map(|carrier| {
                let owners = carrier
                    .owners
                    .iter()
                    .filter_map(|(note, share)| self.notes.get(*note).map(|n| (n.key, *share)))
                    .collect();
                (carrier.hz, owners)
            })
            .collect()
    }

    /// One channel's carriers summed over the measured length, each weighed by `weight` of its
    /// owners and played `ratio` times higher when `moved` says so: `weight` gives (amount of the
    /// carrier as measured, amount of it moved). `origin` is how many frames before the
    /// measurement the moved note was struck: a moved carrier keeps the phase it had there, so
    /// a note moved in two chords after each other goes on in the second where the first left it.
    fn sum(&self, channel: usize, ratio: f64, origin: f64, weight: impl Fn(&[(usize, f64)]) -> (f64, f64)) -> Vec<f64> {
        self.sum_until(self.length, channel, ratio, origin, weight)
    }

    /// [`Self::sum`] for the first `until` frames alone: the frames that start later are left
    /// out, so what comes after `until` is not whole.
    fn sum_until(
        &self,
        until: usize,
        channel: usize,
        ratio: f64,
        origin: f64,
        weight: impl Fn(&[(usize, f64)]) -> (f64, f64),
    ) -> Vec<f64> {
        let rate = f64::from(self.sample_rate);
        let mut output = vec![0.0; self.length];
        for band in &self.bands {
            let (size, hop) = (band.size, band.hop.max(1));
            let half = size as f64 / 2.0;
            let windows = [window(size, rate, true), window(size, rate, false)];
            let window_of = |f: usize| windows.get(usize::from(f > 0)).map_or(&[][..], Vec::as_slice);
            let mut part = vec![0.0; self.length];
            let mut cover = vec![0.0; self.length];
            let frames = band.carriers.first().and_then(|c| c.frames.get(channel)).map_or(0, Vec::len);
            let frames = frames.min(until.div_ceil(hop));
            for f in 0..frames {
                for (n, w) in window_of(f).iter().enumerate() {
                    if let Some(slot) = cover.get_mut(f * hop + n) {
                        *slot += w;
                    }
                }
            }
            for carrier in &band.carriers {
                let (plain, moved) = weight(&carrier.owners);
                let Some(frames) = carrier.frames.get(channel) else { continue };
                for (amount, played) in [(plain, 1.0), (moved, ratio)] {
                    let omega = TAU * carrier.hz * played / rate;
                    if amount == 0.0 || !(omega > 0.0 && omega < PI) {
                        continue;
                    }
                    let (step_sin, step_cos) = omega.sin_cos();
                    for (f, [p, q, ps, qs]) in frames.iter().enumerate().take(until.div_ceil(hop)) {
                        // The moved carrier keeps the phase it had at the strike.
                        let centre = (f * hop) as f64 + half;
                        let turn = (played - 1.0) * TAU * carrier.hz / rate * (centre + origin);
                        let (mut sin, mut cos) = (turn - omega * half).sin_cos();
                        for (n, w) in window_of(f).iter().enumerate() {
                            let slope = (n as f64 - half) / half;
                            if let Some(slot) = part.get_mut(f * hop + n) {
                                *slot += amount * w * ((p + slope * ps) * cos + (q + slope * qs) * sin);
                            }
                            (sin, cos) = (sin * step_cos + cos * step_sin, cos * step_cos - sin * step_sin);
                        }
                    }
                }
            }
            for ((slot, value), covered) in output.iter_mut().zip(&part).zip(&cover) {
                if *covered > 1e-6 {
                    *slot += value / covered;
                }
            }
        }
        output
    }

    /// One channel of a note played from the strike as `put` says, for as many frames as it
    /// sounds: the frames [`Self::sum`] adds up, read at a moment that runs slower than the
    /// output when the note is made longer. Its first moments run as measured; after them the
    /// time the note was found to sound is spread over the rest of its new length, each carrier
    /// turning at its own frequency all the while. Played as long as it was measured, this is
    /// what `sum` gives for the note. The note is silent at its end: let go over
    /// [`RELEASE_SECONDS`] with a length, over [`FADE_SECONDS`] without.
    fn put(&self, channel: usize, put: &Put) -> Vec<f64> {
        let rate = f64::from(self.sample_rate);
        let found = self.envelope(put.note).1 * rate;
        let measured = self.length as f64;
        // The frames it sounds for, and the frame of the measurement each is read at.
        let wanted = put.seconds.map(|seconds| seconds * rate);
        let longer = wanted.filter(|frames| *frames > found && found >= 1.0);
        let onset = (ONSET_SECONDS * rate).min(found / 2.0);
        let slower = longer.map_or(1.0, |frames| (found - onset) / (frames - onset).max(1.0));
        let read = |n: f64| if n <= onset { n } else { onset + (n - onset) * slower };
        let length = match (wanted, longer) {
            (Some(frames), None) => frames.min(measured),
            (Some(frames), Some(_)) => frames.min(MAX_SECONDS * rate),
            (None, _) => measured,
        };
        let frames_out = length.ceil().max(0.0) as usize;
        let release = match wanted {
            Some(frames) => frames.min(RELEASE_SECONDS * rate),
            None => (FADE_SECONDS * rate).min(measured / 2.0),
        }
        .max(1.0);
        let held = |n: usize| {
            let left = ((length - n as f64) / release).clamp(0.0, 1.0);
            if wanted.is_some() { 0.5 - 0.5 * (PI * left).cos() } else { left }
        };
        let mut output = vec![0.0; frames_out];
        for band in &self.bands {
            let (size, hop) = (band.size, band.hop.max(1));
            let half = size as f64 / 2.0;
            let windows = [window(size, rate, true), window(size, rate, false)];
            // A window's value between two of its samples.
            let window_at = |f: usize, at: f64| -> f64 {
                let table = windows.get(usize::from(f > 0)).map_or(&[][..], Vec::as_slice);
                let (low, part) = (at.floor().max(0.0) as usize, at - at.floor());
                let value = |i: usize| table.get(i).copied().unwrap_or(0.0);
                value(low) * (1.0 - part) + value(low + 1) * part
            };
            let count = band.carriers.first().and_then(|c| c.frames.get(channel)).map_or(0, Vec::len);
            if count == 0 {
                continue;
            }
            // For each output frame, the measured frames that cover the moment it is read at:
            // the first of them, and each one's share of the cover and how far the moment lies
            // from its centre.
            let reach = size.div_ceil(hop);
            let mut cover: Vec<(usize, Vec<(f64, f64)>)> = Vec::with_capacity(frames_out);
            for n in 0..frames_out {
                let at = read(n as f64);
                let last = ((at / hop as f64).floor().max(0.0) as usize).min(count - 1);
                let first = last.saturating_sub(reach);
                let mut parts: Vec<(f64, f64)> = (first..=last)
                    .map(|f| (window_at(f, at - (f * hop) as f64), at - ((f * hop) as f64 + half)))
                    .collect();
                let whole: f64 = parts.iter().map(|(weight, _)| weight).sum();
                for (weight, _) in &mut parts {
                    *weight = if whole > 1e-6 { *weight / whole } else { 0.0 };
                }
                cover.push((first, parts));
            }
            for carrier in &band.carriers {
                let share: f64 = carrier.owners.iter().filter(|(n, _)| *n == put.note).map(|(_, s)| *s).sum();
                let amount = share * put.gain;
                let (turn, played) = (TAU * carrier.hz / rate, TAU * carrier.hz * put.ratio / rate);
                let Some(frames) = carrier.frames.get(channel) else { continue };
                if amount == 0.0 || !(played > 0.0 && played < PI) {
                    continue;
                }
                // Each frame's carrier keeps the phase it had at the strike.
                let centres: Vec<(f64, f64)> =
                    (0..frames.len()).map(|f| (turn * ((f * hop) as f64 + half)).sin_cos()).collect();
                for ((n, slot), (first, parts)) in output.iter_mut().enumerate().zip(&cover) {
                    let (sin, cos) = (played * n as f64 + (played - turn) * put.origin).sin_cos();
                    let mut value = 0.0;
                    for (f, (weight, from_centre)) in (*first..).zip(parts) {
                        let (Some([p, q, ps, qs]), Some((centre_sin, centre_cos))) = (frames.get(f), centres.get(f))
                        else {
                            continue;
                        };
                        let slope = (from_centre / half).clamp(-1.0, 1.0);
                        let (along, across) =
                            (cos * centre_cos + sin * centre_sin, sin * centre_cos - cos * centre_sin);
                        value += weight * ((p + slope * ps) * along + (q + slope * qs) * across);
                    }
                    *slot += amount * value * held(n);
                }
            }
        }
        output
    }

    fn index(&self, key: u8) -> Result<usize, Error> {
        self.notes.iter().position(|note| note.key == key).ok_or(Error::InvalidSettings)
    }

    /// The note on `key` on its own: interleaved like the input, from the strike.
    pub fn solo(&self, key: u8) -> Result<Vec<f32>, Error> {
        let index = self.index(key)?;
        let share = |owners: &[(usize, f64)]| (owners.iter().filter(|(n, _)| *n == index).map(|(_, s)| *s).sum(), 0.0);
        let parts: Vec<Vec<f64>> = (0..self.channels).map(|channel| self.sum(channel, 1.0, 0.0, share)).collect();
        Ok((0..self.length)
            .flat_map(|n| parts.iter().map(move |part| part.get(n).copied().unwrap_or(0.0) as f32))
            .collect())
    }

    /// The note on `key` on its own, played `semitones` from where it was found at a linear
    /// `gain`: what moving it there would be heard as. Interleaved like the input, from the
    /// strike, for `frames` frames at most, the last hundredth of a second fading out.
    pub fn heard(&self, key: u8, semitones: f64, gain: f64, frames: usize) -> Result<Vec<f32>, Error> {
        if !(semitones.is_finite() && gain.is_finite() && gain >= 0.0) {
            return Err(Error::InvalidSettings);
        }
        let index = self.index(key)?;
        let ratio = 2.0_f64.powf(semitones / 12.0);
        let length = frames.min(self.length);
        let share =
            |owners: &[(usize, f64)]| -> f64 { owners.iter().filter(|(n, _)| *n == index).map(|(_, s)| *s).sum() };
        let parts: Vec<Vec<f64>> = (0..self.channels)
            .map(|channel| self.sum_until(length, channel, ratio, 0.0, |owners| (0.0, share(owners) * gain)))
            .collect();
        let fade = ((FADE_SECONDS * f64::from(self.sample_rate)) as usize).clamp(1, (length / 2).max(1));
        Ok((0..length)
            .flat_map(|n| {
                let left = ((length - n) as f64 / fade as f64).min(1.0);
                parts.iter().map(move |part| (part.get(n).copied().unwrap_or(0.0) * left) as f32)
            })
            .collect())
    }

    /// `samples` (the analyzed recording) with `edits` applied. An edit naming a key that is not
    /// among the notes is refused.
    pub fn apply(&self, samples: &[f32], edits: &[Edit]) -> Result<Vec<f32>, Error> {
        self.apply_with(samples, edits, &[])
    }

    /// [`Self::apply`], and `added` notes played into the sound as well. A note made longer, and
    /// an added one, may sound past the end of what was measured, to the end of `samples` at
    /// most.
    pub fn apply_with(&self, samples: &[f32], edits: &[Edit], added: &[Added]) -> Result<Vec<f32>, Error> {
        if samples.len() / self.channels < self.start + self.length || !samples.len().is_multiple_of(self.channels) {
            return Err(Error::InvalidRange);
        }
        let change = self.change(samples.len() / self.channels - self.start, edits, added)?;
        let mut output = samples.to_vec();
        for (slot, value) in output.iter_mut().skip(self.start * self.channels).zip(&change) {
            *slot = (f64::from(*slot) + value) as f32;
        }
        Ok(output)
    }

    /// What `edits` and `added` change in the sound, from the strike on: interleaved like the
    /// input, to be added to it. It is as long as the change reaches, `frames` frames at most
    /// (the frames the file has left from the strike, which must hold what was measured); with
    /// nothing to change it is empty. The changes of two notes add up: the change of both is the
    /// sum of the change of each.
    pub fn change(&self, frames: usize, edits: &[Edit], added: &[Added]) -> Result<Vec<f64>, Error> {
        self.change_through(frames, edits, added, &[])
    }

    /// [`Self::change`] for a chord whose notes on the keys `through` ring on into the next
    /// chord, where the same change is made to them: what is changed of those notes does not
    /// fade out at the end of what was measured, so it meets the next chord's change whole.
    pub fn change_through(
        &self,
        frames: usize,
        edits: &[Edit],
        added: &[Added],
        through: &[u8],
    ) -> Result<Vec<f64>, Error> {
        if frames < self.length {
            return Err(Error::InvalidRange);
        }
        let mut output: Vec<f64> = Vec::new();
        let rate = f64::from(self.sample_rate);
        let fits = |semitones: f64, gain: f64, length: Option<f64>| {
            let length_fits = length.is_none_or(|seconds| seconds.is_finite() && seconds > 0.0);
            semitones.is_finite() && gain.is_finite() && gain >= 0.0 && length_fits
        };
        // `values` added to one channel from `delay` frames after the strike, as far as the file
        // goes.
        let add = |output: &mut Vec<f64>, channel: usize, delay: usize, values: &[f64]| {
            let reach = (delay.saturating_add(values.len())).min(frames) * self.channels;
            if output.len() < reach {
                output.resize(reach, 0.0);
            }
            let slots = output.iter_mut().skip(delay * self.channels + channel).step_by(self.channels);
            for (slot, value) in slots.zip(values) {
                *slot += value;
            }
        };
        let fade = ((FADE_SECONDS * rate) as usize).clamp(1, (self.length / 2).max(1));
        // What is taken away or changed in place fades out before the end of what was measured.
        let ended = |values: &mut [f64]| {
            for (n, value) in values.iter_mut().enumerate() {
                *value *= ((self.length - n.min(self.length)) as f64 / fade as f64).min(1.0);
            }
        };
        for edit in edits {
            if !fits(edit.semitones, edit.gain, edit.length) {
                return Err(Error::InvalidSettings);
            }
            let index = self.index(edit.key)?;
            let ratio = 2.0_f64.powf(edit.semitones / 12.0);
            let origin = self.rung(index).map_or(0.0, |rung| rung.since * rate);
            let share =
                |owners: &[(usize, f64)]| -> f64 { owners.iter().filter(|(n, _)| *n == index).map(|(_, s)| *s).sum() };
            let found = self.envelope(index).1;
            let longer = edit.length.filter(|seconds| *seconds > found && found * rate >= 1.0);
            // How much of the note is left at each frame: all of it until it is let go.
            let held = edit.length.filter(|_| longer.is_none()).map(|seconds| {
                let (end, release) = (seconds * rate, seconds.min(RELEASE_SECONDS) * rate);
                move |n: usize| {
                    let left = ((end - n as f64) / release.max(1.0)).clamp(0.0, 1.0);
                    0.5 - 0.5 * (PI * left).cos()
                }
            });
            for channel in 0..self.channels {
                let mut change = match (&held, longer) {
                    (None, None) => {
                        self.sum(channel, ratio, origin, |owners| (-share(owners), share(owners) * edit.gain))
                    }
                    // The note as it is taken away, and as it is put back, which alone fades.
                    (Some(held), _) => {
                        let mut change = self.sum(channel, 1.0, 0.0, |owners| (-share(owners), 0.0));
                        let back = self.sum(channel, ratio, origin, |owners| (0.0, share(owners) * edit.gain));
                        for (n, (slot, value)) in change.iter_mut().zip(&back).enumerate() {
                            *slot += value * held(n);
                        }
                        change
                    }
                    // Made longer, it is put back apart, past the end of what was measured.
                    (None, Some(_)) => self.sum(channel, 1.0, 0.0, |owners| (-share(owners), 0.0)),
                };
                if !through.contains(&edit.key) {
                    ended(&mut change);
                }
                add(&mut output, channel, 0, &change);
                if longer.is_some() && edit.gain > 0.0 {
                    let put = Put { note: index, ratio, gain: edit.gain, seconds: longer, origin };
                    add(&mut output, channel, 0, &self.put(channel, &put));
                }
            }
        }
        for note in added {
            if !(fits(note.semitones, note.gain, note.length) && note.at.is_finite() && note.at >= 0.0) {
                return Err(Error::InvalidSettings);
            }
            let index = self.index(note.from)?;
            let put = Put {
                note: index,
                ratio: 2.0_f64.powf(note.semitones / 12.0),
                gain: note.gain,
                seconds: note.length,
                origin: 0.0,
            };
            let delay = (note.at * rate).round() as usize;
            if note.gain == 0.0 {
                continue;
            }
            for channel in 0..self.channels {
                add(&mut output, channel, delay, &self.put(channel, &put));
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
#[path = "chord_edit_tests.rs"]
mod tests;
