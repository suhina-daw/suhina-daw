// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Spectral dynamics: an equaliser band that moves only the frequencies inside it that stand out
//! (docs/spec/eq.md › Dynamic and Spectral bands › Spectral). The stereo signal runs through a
//! short-time Fourier transform (a square-root Hann window, an eighth-frame hop, overlap-add). For
//! each band whose own level passes its threshold, every bin's level is compared with a reference
//! made of the spectrum around it (the mean level of a neighbourhood on each side, the bin itself
//! left out): a bin that stands out from its neighbours moves as a Dynamic band would, by as much
//! as it is over the threshold, up to the whole range (down, or up with a positive range), and the
//! rest of the band is left alone; each cut
//! is spread over the bins next to it and follows the band's attack and release, faster in the
//! highs than in the lows. The output is the input delayed by [`FRAME`] frames where nothing
//! moves.
//!
//! `new` allocates (the plans, the buffers); everything else runs on the audio thread without
//! allocating, locking or panicking.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::band_dynamics::{
    AUTO_AVERAGE_SECONDS, AUTO_SUSTAIN_SECONDS, AUTO_SUSTAIN_STRETCH, FULL_RANGE_OVER_DB, KNEE_DB, auto_threshold,
    softened,
};

/// The transform's length in frames: the delay it adds (about 43 ms at 48 kHz).
pub const FRAME: usize = 2048;
/// The hop between two transforms: an eighth of the frame.
pub const HOP: usize = FRAME / 8;
/// The bins of one transform, up to and with Nyquist.
pub const BINS: usize = FRAME / 2 + 1;
/// How many bands the block holds.
pub const BANDS: usize = 24;
/// The points the live cut is read at, spread logarithmically over 10 Hz – 22 kHz.
pub const LIVE_POINTS: usize = 100;
/// The live points' frequency range.
pub const LIVE_RANGE: (f64, f64) = (10.0, 22_000.0);
/// How far above its reference a bin must rise, in dB, to stand out at all, and how far to stand
/// out in full: between the two it moves part of what it would. A noisy spectrum's own ripple, a
/// bin now and then a few dB over the mean, stays under the first.
const STANDS_OUT_DB: (f64, f64) = (6.0, 12.0);
/// The bins next to a bin that its reference leaves out, each side (a tone's main lobe).
const GAP_BINS: usize = 2;
/// The tilt's weight on a bin's power: `(f / 1 kHz)^this` is 3 dB per octave.
const TILT_POWER: f64 = 0.3 / std::f64::consts::LOG10_2;
/// A Soft band's own level must pass this, in dB, for its bins to move: near silence moves
/// nothing.
const SOFT_FLOOR_DB: f64 = -90.0;
/// The automatic attack and release at 1 kHz, in seconds (a bin's own times scale with its
/// frequency); the release stretches while the band keeps cutting, as a Dynamic band's does.
const AUTO_ATTACK_SECONDS: f64 = 0.005;
const AUTO_RELEASE_SECONDS: f64 = 0.08;
/// A band asking for a cut of more than this, in dB, somewhere, counts as cutting for its
/// sustain.
const CUTTING_DB: f32 = 1.0;

// SPDX-SnippetBegin
// SPDX-SnippetCopyrightText: 2026 Michael Chen (saltyeg)
// SPDX-License-Identifier: AGPL-3.0-only
// From resonance-suppressor src/dsp/Suppressor.h (Tuning) at
// db2fc4ac0de1e363938c1317f57282760985800d: cliffTolerance, floorRange, cutPower, freqExp,
// refOctBase and refOctSlope, cutOctBase and cutOctSlope, rounded; names changed.
/// Where the two sides of a bin's neighborhood differ by more than this, in dB (a cliff in the
/// spectrum), the reference is the louder side less this, so a slope never reads as a peak.
const CLIFF_DB: f64 = 12.0;
/// Bins more than this far below the frame's loudest bin, in dB, count as being at that floor:
/// silence between tones never makes a quiet tone stand out.
const FLOOR_DB: f64 = 40.0;
/// The power mean that spreads a cut over its neighbors: high, so the deepest cut nearby decides.
const SPREAD_POWER: i32 = 8;
/// How the attack and release scale with frequency: `(1 kHz / f)^this`, so a bin at 10 kHz moves
/// about three times as fast as one at 1 kHz.
const TIME_EXPONENT: f64 = 0.5;
/// A bin's neighborhood, both sides together: this many octaves at Detail 0, halved every this
/// many Detail steps (of 10).
const NEIGHBORHOOD_OCTAVES: (f64, f64) = (4.5, 12.3);
/// How far a cut spreads, both sides together: this many octaves at Detail 0, halved every this
/// many Detail steps (of 10).
const SPREAD_OCTAVES: (f64, f64) = (1.0, 2.3);
// SPDX-SnippetEnd

/// A band's shape, which sets how much of each bin belongs to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Bell,
    LowShelf,
    HighShelf,
}

/// Where a band works in the stereo image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Stereo,
    Left,
    Right,
    Mid,
    Side,
}

/// One band's settings, set from its parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub shape: Shape,
    pub frequency: f64,
    pub q: f64,
    /// The most a bin may move, in dB (negative turns down).
    pub range: f64,
    /// The level, in dBFS, the band's own part of the signal (or of the key) must pass for its bins
    /// to move, read as a sine of that amplitude reads: the same level a Dynamic band's detector
    /// reads. It opens over a soft knee around the threshold.
    pub threshold: f64,
    /// Seconds, at 1 kHz (a bin's own times scale with its frequency).
    pub attack: f64,
    pub release: f64,
    /// 0 to 1: how selective the detector is; low compares each bin with a wide neighbourhood and
    /// spreads its cut wide (broad humps move), high with a narrower one and cuts narrow notches.
    pub density: f64,
    /// Weights the detector by 3 dB per octave around 1 kHz, so the highs trigger a little more:
    /// the band's own level is read so weighted, and a Soft band's step to stand out is lowered
    /// by half that weight.
    pub tilt: bool,
    pub place: Place,
    /// Whether the detector hears the key instead of the band's own signal.
    pub keyed: bool,
    /// The threshold follows the band's own averaged level instead of `threshold`.
    pub auto_threshold: bool,
    /// The attack and release follow the band instead of `attack` and `release`.
    pub auto_times: bool,
    /// Soft: how far a bin stands out from its neighbours alone decides its cut, at any level
    /// (no threshold); Hard (false): its level over the threshold does, the band opening only
    /// while its own level passes it.
    pub soft: bool,
    /// A free detector range, low and high in hertz: the band's own level is read there instead
    /// of over the band's shape.
    pub detect: Option<(f64, f64)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            shape: Shape::Bell,
            frequency: 1000.0,
            q: 0.71,
            range: -6.0,
            threshold: -40.0,
            attack: 0.01,
            release: 0.12,
            density: 0.5,
            tilt: true,
            place: Place::Stereo,
            keyed: false,
            auto_threshold: false,
            auto_times: false,
            soft: false,
            detect: None,
        }
    }
}

/// One band's state: its settings, every bin's gain change now (dB), its own level averaged (as a
/// sine's mean square, for the automatic threshold) and the share of time it cut lately (for the
/// automatic release).
struct Band {
    settings: Settings,
    gains: Vec<f32>,
    average: f64,
    sustain: f64,
}

/// The block: up to [`BANDS`] spectral bands over one stereo signal.
pub struct SpectralDynamics {
    sample_rate: f64,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex<f32>>,
    window: Vec<f32>,
    /// The window's sum, which turns a bin's magnitude into a sine's amplitude.
    window_sum: f64,
    /// The last [`FRAME`] input frames of each side, and of the key, as rings.
    input: [Vec<f32>; 2],
    key: [Vec<f32>; 2],
    /// The overlap-added output of each side, read [`FRAME`] frames later.
    output: [Vec<f32>; 2],
    at: usize,
    since_hop: usize,
    spectra: [Vec<Complex<f32>>; 2],
    key_spectra: [Vec<Complex<f32>>; 2],
    levels: Vec<f64>,
    sums: Vec<f64>,
    /// Each bin's cut before spreading, and the running sums of its power mean.
    cuts: Vec<f64>,
    cut_sums: Vec<f64>,
    bands: Vec<Band>,
    /// Each bin's frequency.
    frequencies: Vec<f64>,
    /// The bin each live point reads ([`Self::live`]), worked out once for the rate.
    live_bins: [usize; LIVE_POINTS],
}

impl SpectralDynamics {
    /// Every plan and buffer for `sample_rate`. Allocates.
    pub fn new(sample_rate: f64) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(FRAME);
        let inverse = planner.plan_fft_inverse(FRAME);
        let scratch_len = forward.get_inplace_scratch_len().max(inverse.get_inplace_scratch_len());
        let window: Vec<f32> = (0..FRAME)
            .map(|n| (0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / FRAME as f64).cos()).sqrt() as f32)
            .collect();
        let window_sum = window.iter().map(|w| f64::from(*w)).sum();
        let zeros = || vec![0.0f32; FRAME];
        let spectrum = || vec![Complex::new(0.0f32, 0.0); FRAME];
        Self {
            sample_rate,
            forward,
            inverse,
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            window,
            window_sum,
            input: [zeros(), zeros()],
            key: [zeros(), zeros()],
            output: [zeros(), zeros()],
            at: 0,
            since_hop: 0,
            spectra: [spectrum(), spectrum()],
            key_spectra: [spectrum(), spectrum()],
            levels: vec![0.0; BINS],
            sums: vec![0.0; BINS + 1],
            cuts: vec![0.0; BINS],
            cut_sums: vec![0.0; BINS + 1],
            bands: (0..BANDS)
                .map(|_| Band { settings: Settings::default(), gains: vec![0.0; BINS], average: 0.0, sustain: 0.0 })
                .collect(),
            frequencies: (0..BINS).map(|k| k as f64 * sample_rate / FRAME as f64).collect(),
            live_bins: std::array::from_fn(|i| {
                let f = LIVE_RANGE.0 * (LIVE_RANGE.1 / LIVE_RANGE.0).powf(i as f64 / (LIVE_POINTS - 1) as f64);
                ((f * FRAME as f64 / sample_rate).round() as usize).min(BINS - 1)
            }),
        }
    }

    /// The delay the block adds, in frames.
    pub const fn latency() -> usize {
        FRAME
    }

    /// Band `band`'s settings.
    pub fn set(&mut self, band: usize, settings: Settings) {
        if let Some(b) = self.bands.get_mut(band) {
            if !settings.on && b.settings.on {
                b.gains.iter_mut().for_each(|g| *g = 0.0);
                b.average = 0.0;
                b.sustain = 0.0;
            }
            b.settings = settings;
        }
    }

    /// Back to silence: the rings, the overlap and every gain change cleared.
    pub fn reset(&mut self) {
        for ring in self.input.iter_mut().chain(self.key.iter_mut()).chain(self.output.iter_mut()) {
            ring.iter_mut().for_each(|x| *x = 0.0);
        }
        for band in &mut self.bands {
            band.gains.iter_mut().for_each(|g| *g = 0.0);
            band.average = 0.0;
            band.sustain = 0.0;
        }
        self.at = 0;
        self.since_hop = 0;
    }

    /// Band `band`'s gain change now at each of the [`LIVE_POINTS`] frequencies, in dB.
    pub fn live(&self, band: usize) -> [f32; LIVE_POINTS] {
        let Some(b) = self.bands.get(band) else { return [0.0; LIVE_POINTS] };
        std::array::from_fn(|i| {
            let bin = self.live_bins.get(i).copied().unwrap_or(0);
            b.gains.get(bin).copied().unwrap_or(0.0)
        })
    }

    /// One frame: `input` in, the processed frame [`FRAME`] frames earlier out. `key` is the
    /// key's frame, when the device has one.
    pub fn process(&mut self, input: [f64; 2], key: Option<[f64; 2]>) -> [f64; 2] {
        let at = self.at;
        let mut out = [0.0f64; 2];
        for side in 0..2 {
            if let Some(cell) = self.output[side].get_mut(at) {
                out[side] = f64::from(*cell);
                *cell = 0.0;
            }
            if let Some(cell) = self.input[side].get_mut(at) {
                *cell = input[side] as f32;
            }
            if let Some(cell) = self.key[side].get_mut(at) {
                *cell = key.map_or(0.0, |k| k[side] as f32);
            }
        }
        self.at = (at + 1) % FRAME;
        self.since_hop += 1;
        if self.since_hop >= HOP {
            self.since_hop = 0;
            self.hop(key.is_some());
        }
        out
    }

    /// One transform: analyse the last frame, move each band's bins, write the frame back.
    fn hop(&mut self, keyed: bool) {
        let start = self.at;
        for side in 0..2 {
            for n in 0..FRAME {
                let ring = (start + n) % FRAME;
                let w = self.window.get(n).copied().unwrap_or(0.0);
                let x = self.input[side].get(ring).copied().unwrap_or(0.0);
                let k = self.key[side].get(ring).copied().unwrap_or(0.0);
                if let Some(cell) = self.spectra[side].get_mut(n) {
                    *cell = Complex::new(x * w, 0.0);
                }
                if let Some(cell) = self.key_spectra[side].get_mut(n) {
                    *cell = Complex::new(k * w, 0.0);
                }
            }
            self.forward.process_with_scratch(&mut self.spectra[side], &mut self.scratch);
            if keyed {
                self.forward.process_with_scratch(&mut self.key_spectra[side], &mut self.scratch);
            }
        }
        let hop_seconds = HOP as f64 / self.sample_rate;
        // Every band decides from the input as it came in, then all are applied.
        for index in 0..self.bands.len() {
            let Some(settings) = self.bands.get(index).map(|b| b.settings) else { continue };
            if !settings.on || settings.range.abs() < 1e-6 {
                continue;
            }
            self.detect(index, settings, keyed, hop_seconds);
        }
        self.apply();
        // The inverse transform, windowed again and overlap-added (the square-root Hann windows'
        // product, at an eighth-frame hop, sums to 4; the transform is unnormalised).
        let scale = 0.25 / FRAME as f32;
        for side in 0..2 {
            self.inverse.process_with_scratch(&mut self.spectra[side], &mut self.scratch);
            for n in 0..FRAME {
                let w = self.window.get(n).copied().unwrap_or(0.0);
                let y = self.spectra[side].get(n).map_or(0.0, |c| c.re) * w * scale;
                if let Some(cell) = self.output[side].get_mut((start + n) % FRAME) {
                    *cell += y;
                }
            }
        }
    }

    /// One band's gains: each bin's level (of the band's part of the signal, or of the key), held
    /// at the frame's floor; its reference from the neighbourhood on each side; the soft-knee cut
    /// of how far it rises past the reference, while the band's own level passes its threshold;
    /// spread over its neighbours, weighted by the band's shape and smoothed in time and across
    /// bins.
    fn detect(&mut self, index: usize, settings: Settings, keyed: bool, hop_seconds: f64) {
        let sources = if settings.keyed && keyed { &self.key_spectra } else { &self.spectra };
        let window_sum = self.window_sum;
        let mut loudest = f64::MIN;
        // The band's own level: the power of its bins, each weighed by how much of it the band
        // holds, as a sine's amplitude (a sine of amplitude A through the window gives one-sided
        // powers summing to A² · FRAME² / 8).
        let mut power = 0.0;
        for k in 0..BINS {
            let (l, r) =
                (sources[0].get(k).copied().unwrap_or_default(), sources[1].get(k).copied().unwrap_or_default());
            let magnitude = match settings.place {
                Place::Stereo => l.norm().max(r.norm()),
                Place::Left => l.norm(),
                Place::Right => r.norm(),
                Place::Mid => ((l + r) * 0.5).norm(),
                Place::Side => ((l - r) * 0.5).norm(),
            };
            let f = self.frequencies.get(k).copied().unwrap_or(1.0).max(1.0);
            if k > 0 {
                let heard = match settings.detect {
                    Some((low, high)) => free_weight(f, low, high),
                    None => shape_weight(settings.shape, f, settings.frequency, settings.q),
                };
                // The tilt weighs the detector: 3 dB per octave around 1 kHz.
                let tilt = if settings.tilt { (f / 1000.0).powf(TILT_POWER) } else { 1.0 };
                power += heard * tilt * f64::from(magnitude).powi(2);
            }
            let level = 20.0 * (2.0 * f64::from(magnitude) / window_sum).max(1e-9).log10();
            if k > 0 {
                loudest = loudest.max(level);
            }
            if let Some(cell) = self.levels.get_mut(k) {
                *cell = level;
            }
        }
        let floor = loudest - FLOOR_DB;
        let band_db = 10.0 * (8.0 * power / (FRAME * FRAME) as f64).max(1e-18).log10();
        // The band's own level averaged as a sine's mean square (half its squared amplitude), for
        // the automatic threshold.
        let mean_square = 0.5 * 10f64.powf(band_db / 10.0);
        let average_step = (-hop_seconds / AUTO_AVERAGE_SECONDS).exp();
        let average = self.bands.get(index).map_or(0.0, |b| b.average);
        let average = mean_square + (average - mean_square) * average_step;
        if let Some(band) = self.bands.get_mut(index) {
            band.average = average;
        }
        let threshold = if settings.auto_threshold { auto_threshold(average) } else { settings.threshold };
        let open = if settings.soft { opening(band_db - SOFT_FLOOR_DB) } else { opening(band_db - threshold) };
        // Running sums of the floored levels' powers, so a neighbourhood's mean is one
        // subtraction. The mean is of the powers, not of the dB: dips between close tones (a
        // dense mix, a rich harmonic series) would pull a mean of dB far down and make every
        // tone over them look as if it stood out.
        let mut total = 0.0;
        if let Some(first) = self.sums.get_mut(0) {
            *first = 0.0;
        }
        for k in 0..BINS {
            if let Some(level) = self.levels.get_mut(k) {
                *level = level.max(floor);
                total += 10f64.powf(*level / 10.0);
            }
            if let Some(cell) = self.sums.get_mut(k + 1) {
                *cell = total;
            }
        }
        // Density 0 – 1: the neighbourhood is 4.5 octaves wide in all at 0 and 2.6 at 1; the cut
        // spreads over an octave at 0 and a twentieth of one at 1.
        let density = settings.density.clamp(0.0, 1.0);
        let octaves = |(base, halving): (f64, f64)| base * 2f64.powf(-density * 10.0 / halving);
        let reach = 2f64.powf(octaves(NEIGHBORHOOD_OCTAVES) / 2.0);
        let spread = 2f64.powf(octaves(SPREAD_OCTAVES) / 2.0);
        // The cut each bin asks for now, before spreading.
        for k in 0..BINS {
            let f = self.frequencies.get(k).copied().unwrap_or(0.0);
            let level = self.levels.get(k).copied().unwrap_or(floor);
            let cut = if k == 0 || shape_weight(settings.shape, f, settings.frequency, settings.q) < 0.01 {
                0.0
            } else {
                let below_lo = ((k as f64 / reach).floor() as usize).min(k);
                let db = |power: f64| 10.0 * power.max(1e-30).log10();
                let below = mean(&self.sums, below_lo, k.saturating_sub(GAP_BINS)).map(db);
                let above_hi = ((k as f64 * reach).ceil() as usize).min(BINS);
                let above = mean(&self.sums, (k + GAP_BINS + 1).min(BINS), above_hi).map(db);
                let reference = match (below, above) {
                    (Some(b), Some(a)) => (0.5 * (a + b)).max(a.max(b) - CLIFF_DB),
                    (Some(one), None) | (None, Some(one)) => one,
                    (None, None) => level,
                };
                // How much the bin stands out, 0 to 1, times how far it moves: Hard, as a Dynamic
                // band moves, by how far its level (the band's, tilted, raised by how much the bin
                // rises over its neighbours) is over the threshold, the whole range 12 dB over it;
                // Soft, the whole range, so how far it stands out alone decides, the tilt lowering
                // the step in the highs by half its weight.
                let rise = level - reference;
                if settings.soft {
                    let tilt = if settings.tilt { 3.0 * (f.max(1.0) / 1000.0).log2() } else { 0.0 };
                    open * stands_out(rise + tilt / 2.0) * settings.range.abs()
                } else {
                    let over = band_db + rise.max(0.0) - threshold;
                    let depth = (softened(over) / FULL_RANGE_OVER_DB).clamp(0.0, 1.0) * settings.range.abs();
                    open * stands_out(rise) * depth
                }
            };
            if let Some(cell) = self.cuts.get_mut(k) {
                *cell = cut;
            }
        }
        // Running sums of the cuts' powers, for the power mean that spreads them.
        let mut total = 0.0;
        if let Some(first) = self.cut_sums.get_mut(0) {
            *first = 0.0;
        }
        for k in 0..BINS {
            total += self.cuts.get(k).copied().unwrap_or(0.0).powi(SPREAD_POWER);
            if let Some(cell) = self.cut_sums.get_mut(k + 1) {
                *cell = total;
            }
        }
        let sign = settings.range.signum();
        let most = settings.range.abs();
        let Some(band) = self.bands.get_mut(index) else { return };
        // The automatic times: short at 1 kHz, the release stretched while the band keeps cutting.
        let (attack_1k, release_1k) = if settings.auto_times {
            (AUTO_ATTACK_SECONDS, AUTO_RELEASE_SECONDS * (1.0 + AUTO_SUSTAIN_STRETCH * band.sustain))
        } else {
            (settings.attack, settings.release)
        };
        let mut asked = 0.0f64;
        for k in 1..BINS {
            let f = self.frequencies.get(k).copied().unwrap_or(0.0);
            let weight = shape_weight(settings.shape, f, settings.frequency, settings.q);
            let lo = ((k as f64 / spread).floor() as usize).min(k - 1);
            let hi = ((k as f64 * spread).ceil() as usize + 1).clamp(k + 1, BINS);
            let spread_cut =
                mean(&self.cut_sums, lo, hi).map_or(0.0, |m| m.max(0.0).powf(1.0 / f64::from(SPREAD_POWER)));
            let target = (sign * spread_cut.min(most) * weight) as f32;
            asked = asked.max(f64::from(target.abs()));
            let attack = (-hop_seconds / bin_time(attack_1k, f).max(1e-4)).exp() as f32;
            let release = (-hop_seconds / bin_time(release_1k, f).max(1e-3)).exp() as f32;
            if let Some(gain) = band.gains.get_mut(k) {
                let keep = if target.abs() > gain.abs() { attack } else { release };
                *gain = target + (*gain - target) * keep;
            }
        }
        smooth_across(&mut band.gains);
        // The band keeps cutting while it asks for a cut, not while a cut it no longer asks for
        // lets go.
        let cutting = if asked > f64::from(CUTTING_DB) { 1.0 } else { 0.0 };
        band.sustain = cutting + (band.sustain - cutting) * (-hop_seconds / AUTO_SUSTAIN_SECONDS).exp();
    }

    /// Every band's gains on the spectra: the left/right bands first, then the mid/side ones.
    fn apply(&mut self) {
        let gain = |db: f32| 10f32.powf(db / 20.0);
        let [left, right] = &mut self.spectra;
        for band in self.bands.iter().filter(|b| b.settings.on) {
            match band.settings.place {
                Place::Stereo | Place::Left | Place::Right => {
                    for (k, g) in band.gains.iter().enumerate() {
                        if g.abs() < 1e-3 {
                            continue;
                        }
                        let (to_left, to_right) = match band.settings.place {
                            Place::Left => (true, false),
                            Place::Right => (false, true),
                            _ => (true, true),
                        };
                        if to_left && let Some(c) = left.get_mut(k) {
                            *c *= gain(*g);
                        }
                        if to_right && let Some(c) = right.get_mut(k) {
                            *c *= gain(*g);
                        }
                    }
                }
                Place::Mid | Place::Side => {
                    for (k, g) in band.gains.iter().enumerate() {
                        if g.abs() < 1e-3 {
                            continue;
                        }
                        let (Some(l), Some(r)) = (left.get(k).copied(), right.get(k).copied()) else { continue };
                        let (mut m, mut s) = ((l + r) * 0.5, (l - r) * 0.5);
                        if band.settings.place == Place::Mid {
                            m *= gain(*g);
                        } else {
                            s *= gain(*g);
                        }
                        if let Some(c) = left.get_mut(k) {
                            *c = m + s;
                        }
                        if let Some(c) = right.get_mut(k) {
                            *c = m - s;
                        }
                    }
                }
            }
        }
        // The upper half mirrors the lower, so the inverse transform stays real.
        for spectrum in [left, right] {
            for k in 1..FRAME / 2 {
                if let Some(c) = spectrum.get(k).copied()
                    && let Some(mirror) = spectrum.get_mut(FRAME - k)
                {
                    *mirror = c.conj();
                }
            }
        }
    }
}

/// How much a bin rising `rise` dB over its reference stands out, 0 to 1: not at all under
/// [`STANDS_OUT_DB`]'s first, in full from its second, a smooth step between.
fn stands_out(rise: f64) -> f64 {
    let (from, full) = STANDS_OUT_DB;
    let t = ((rise - from) / (full - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How open a band is, 0 to 1, with its level `over` dB over its threshold: shut under the knee,
/// open over it, a smooth step through it.
fn opening(over: f64) -> f64 {
    let t = ((over + KNEE_DB / 2.0) / KNEE_DB).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A bin's attack or release at `f`, from the band's time at 1 kHz: faster in the highs, slower in
/// the lows (below 40 Hz it stays at 40 Hz's).
fn bin_time(seconds: f64, f: f64) -> f64 {
    seconds * (1000.0 / f.max(40.0)).powf(TIME_EXPONENT)
}

/// The mean of the values whose running sums are `sums`, over `lo..hi`; none for an empty range.
fn mean(sums: &[f64], lo: usize, hi: usize) -> Option<f64> {
    (hi > lo).then(|| (sums.get(hi).copied().unwrap_or(0.0) - sums.get(lo).copied().unwrap_or(0.0)) / (hi - lo) as f64)
}

/// A light (1, 2, 1) / 4 smoothing across bins, so a notch has no hard edges.
fn smooth_across(gains: &mut [f32]) {
    let mut previous = gains.first().copied().unwrap_or(0.0);
    for k in 1..gains.len().saturating_sub(1) {
        let (Some(here), Some(next)) = (gains.get(k).copied(), gains.get(k + 1).copied()) else { continue };
        if let Some(cell) = gains.get_mut(k) {
            *cell = 0.25 * previous + 0.5 * here + 0.25 * next;
        }
        previous = here;
    }
}

/// How much of a bin at `f` a free detector range from `low` to `high` hears, 0 to 1: a 2nd-order
/// high pass's power at `low` times a 2nd-order low pass's at `high`.
pub fn free_weight(f: f64, low: f64, high: f64) -> f64 {
    let f = f.max(1e-9);
    1.0 / (1.0 + (low.max(1.0) / f).powi(4)) / (1.0 + (f / high.max(1.0)).powi(4))
}

/// How much of a bin at `f` belongs to a band of `shape` at `center` and `q`, 0 to 1: a band
/// pass's power for a bell, a 4th-order low or high pass's for a shelf.
pub fn shape_weight(shape: Shape, f: f64, center: f64, q: f64) -> f64 {
    let ratio = (f / center.max(1.0)).max(1e-9);
    match shape {
        Shape::Bell => {
            let x = q.max(0.1) * (ratio - 1.0 / ratio);
            1.0 / (1.0 + x * x)
        }
        Shape::LowShelf => 1.0 / (1.0 + ratio.powi(4)),
        Shape::HighShelf => 1.0 / (1.0 + ratio.powi(-4)),
    }
}

#[cfg(test)]
#[path = "spectral_dynamics_tests.rs"]
mod tests;
