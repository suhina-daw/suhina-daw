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
//! highs than in the lows.
//!
//! The cuts are made one of three ways ([`Way`]): **Linear Phase** applies each bin's gain in the
//! transform and overlap-adds the result, so the output is the input delayed by the frame where
//! nothing moves; **Look-ahead** and **Low Latency** fit up to [`BELLS`] bells to each band's cut
//! ([`SpectralDynamics::bells`]) for the device to run as minimum-phase filters, on the sound
//! delayed by half the frame (so the cuts are in place when what they answer arrives) or not
//! delayed at all (the cuts come about half a frame late). The frame (the resolution, 1024 to
//! 8192 frames) is chosen when the block is made.
//!
//! `new` and `with` allocate (the plans, the buffers); everything else runs on the audio thread
//! without allocating, locking or panicking.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::band_dynamics::{
    AUTO_AVERAGE_SECONDS, AUTO_SUSTAIN_SECONDS, AUTO_SUSTAIN_STRETCH, FULL_RANGE_OVER_DB, KNEE_DB, auto_threshold,
    softened,
};

/// The transform's length in frames a block is made with unless told otherwise (about 43 ms at
/// 48 kHz): the Linear Phase way's delay.
pub const FRAME: usize = 2048;
/// The transform's lengths a block can be made with: the resolution.
pub const RESOLUTIONS: [usize; 4] = [1024, 2048, 4096, 8192];
/// The longest of them.
const MAX_FRAME: usize = 8192;
/// The most bells a band's cut is fitted with in the filter ways.
pub const BELLS: usize = 8;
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

/// A bell fitted to a band's cut fades in by less than this, in dB: smaller ones are not fitted.
const SMALLEST_BELL_DB: f64 = 0.2;
/// A fitted bell's Q is held between these.
const BELL_Q: (f64, f64) = (0.3, 40.0);

/// How the cuts are made, and with them the delay (docs/spec/eq.md › Dynamic and Spectral bands ›
/// The ways).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Bells on the sound as it comes: no delay, the cuts about half a frame late.
    LowLatency,
    /// Bells on the sound delayed by half the frame: the cuts on time.
    LookAhead,
    /// Each bin's gain in the transform: the frame's delay, no phase change.
    LinearPhase,
}

impl Way {
    /// The delay this way adds with a frame of `frame` frames.
    pub const fn latency(self, frame: usize) -> usize {
        match self {
            Self::LowLatency => 0,
            Self::LookAhead => frame / 2,
            Self::LinearPhase => frame,
        }
    }
}

/// One bell fitted to a band's cut: its frequency, its gain (0 for none) and its Q.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bell {
    pub frequency: f64,
    pub gain_db: f64,
    pub q: f64,
}

impl Default for Bell {
    fn default() -> Self {
        Self { frequency: 1000.0, gain_db: 0.0, q: 1.0 }
    }
}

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
/// sine's mean square, for the automatic threshold), the share of time it cut lately (for the
/// automatic release) and, in the filter ways, the bells fitted to its cut.
struct Band {
    settings: Settings,
    gains: Vec<f32>,
    average: f64,
    sustain: f64,
    bells: [Bell; BELLS],
}

/// The block: up to [`BANDS`] spectral bands over one stereo signal.
pub struct SpectralDynamics {
    sample_rate: f64,
    /// The transform's length, the hop (an eighth of it) and the bins up to and with Nyquist.
    frame: usize,
    hop: usize,
    bins: usize,
    way: Way,
    /// How many transforms have run: the device reads the bells again when it moves.
    hops: u64,
    /// What is left of a band's cut while bells are fitted to it.
    left: Vec<f64>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex<f32>>,
    window: Vec<f32>,
    /// The window's sum, which turns a bin's magnitude into a sine's amplitude.
    window_sum: f64,
    /// The last frame of input of each side, and of the key, as rings.
    input: [Vec<f32>; 2],
    key: [Vec<f32>; 2],
    /// What one band removes, for listening to it alone (Delta, Linear Phase): the band, its
    /// spectra, its overlap-added output read with the output, and the frame read last.
    delta_band: Option<usize>,
    delta_spectra: [Vec<Complex<f32>>; 2],
    delta_output: [Vec<f32>; 2],
    delta_now: [f64; 2],
    /// The overlap-added output of each side, read a frame later (Linear Phase).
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
    /// Every plan and buffer for `sample_rate`, the Linear Phase way at [`FRAME`]. Allocates.
    pub fn new(sample_rate: f64) -> Self {
        Self::with(sample_rate, FRAME, Way::LinearPhase)
    }

    /// Every plan and buffer for `sample_rate`, `way` at a frame of `frame` frames (the nearest of
    /// [`RESOLUTIONS`] at or over it). Allocates.
    pub fn with(sample_rate: f64, frame: usize, way: Way) -> Self {
        let frame = RESOLUTIONS.iter().copied().find(|&n| n >= frame).unwrap_or(MAX_FRAME);
        let bins = frame / 2 + 1;
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(frame);
        let inverse = planner.plan_fft_inverse(frame);
        let scratch_len = forward.get_inplace_scratch_len().max(inverse.get_inplace_scratch_len());
        let window: Vec<f32> = (0..frame)
            .map(|n| (0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / frame as f64).cos()).sqrt() as f32)
            .collect();
        let window_sum = window.iter().map(|w| f64::from(*w)).sum();
        let zeros = || vec![0.0f32; frame];
        let spectrum = || vec![Complex::new(0.0f32, 0.0); frame];
        Self {
            sample_rate,
            frame,
            hop: frame / 8,
            bins,
            way,
            hops: 0,
            left: vec![0.0; bins],
            forward,
            inverse,
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            window,
            window_sum,
            delta_band: None,
            delta_spectra: [spectrum(), spectrum()],
            delta_output: [zeros(), zeros()],
            delta_now: [0.0; 2],
            input: [zeros(), zeros()],
            key: [zeros(), zeros()],
            output: [zeros(), zeros()],
            at: 0,
            since_hop: 0,
            spectra: [spectrum(), spectrum()],
            key_spectra: [spectrum(), spectrum()],
            levels: vec![0.0; bins],
            sums: vec![0.0; bins + 1],
            cuts: vec![0.0; bins],
            cut_sums: vec![0.0; bins + 1],
            bands: (0..BANDS)
                .map(|_| Band {
                    settings: Settings::default(),
                    gains: vec![0.0; bins],
                    average: 0.0,
                    sustain: 0.0,
                    bells: [Bell::default(); BELLS],
                })
                .collect(),
            frequencies: (0..bins).map(|k| k as f64 * sample_rate / frame as f64).collect(),
            live_bins: std::array::from_fn(|i| {
                let f = LIVE_RANGE.0 * (LIVE_RANGE.1 / LIVE_RANGE.0).powf(i as f64 / (LIVE_POINTS - 1) as f64);
                ((f * frame as f64 / sample_rate).round() as usize).min(bins - 1)
            }),
        }
    }

    /// The delay the block's way adds, in frames: none, half the frame or the frame.
    pub fn latency(&self) -> usize {
        self.way.latency(self.frame)
    }

    /// The transform's length, in frames.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// How the cuts are made.
    pub fn way(&self) -> Way {
        self.way
    }

    /// How many transforms have run: the bells change only when this moves.
    pub fn hops(&self) -> u64 {
        self.hops
    }

    /// Adds band `band`'s cut now to `points`, spread logarithmically over [`LIVE_RANGE`] (the
    /// first at its low end, the last at its high end): each point the deepest gain of the bins
    /// between it and its neighbours, so a narrow notch between two points still shows.
    pub fn add_live(&self, band: usize, points: &mut [f32]) {
        let Some(b) = self.bands.get(band) else { return };
        let count = points.len();
        if count < 2 {
            return;
        }
        let bin_of = |at: f64| {
            let f = LIVE_RANGE.0 * (LIVE_RANGE.1 / LIVE_RANGE.0).powf(at / (count - 1) as f64);
            ((f * self.frame as f64 / self.sample_rate).round().max(0.0) as usize).min(self.bins - 1)
        };
        for (i, point) in points.iter_mut().enumerate() {
            let (lo, hi) = (bin_of(i as f64 - 0.5), bin_of(i as f64 + 0.5));
            let deepest = b
                .gains
                .get(lo..=hi.max(lo))
                .unwrap_or_default()
                .iter()
                .copied()
                .fold(0.0f32, |m, g| if g.abs() > m.abs() { g } else { m });
            *point += deepest;
        }
    }

    /// Listens to what band `band` removes (`None`: to nothing): in the Linear Phase way the block
    /// overlap-adds that alone beside its output ([`Self::delta`]).
    pub fn set_delta(&mut self, band: Option<usize>) {
        if band != self.delta_band {
            self.delta_band = band;
            for ring in &mut self.delta_output {
                ring.iter_mut().for_each(|x| *x = 0.0);
            }
            self.delta_now = [0.0; 2];
        }
    }

    /// What the band [`Self::set_delta`] names removed from the frame [`Self::process`] gave out
    /// last, in time with it (Linear Phase).
    pub fn delta(&self) -> [f64; 2] {
        self.delta_now
    }

    /// The bells fitted to band `band`'s cut in the filter ways (a bell with no gain is none).
    pub fn bells(&self, band: usize) -> [Bell; BELLS] {
        self.bands.get(band).map_or([Bell::default(); BELLS], |b| b.bells)
    }

    /// Band `band`'s settings.
    pub fn set(&mut self, band: usize, settings: Settings) {
        if let Some(b) = self.bands.get_mut(band) {
            if !settings.on && b.settings.on {
                b.gains.iter_mut().for_each(|g| *g = 0.0);
                b.average = 0.0;
                b.sustain = 0.0;
                b.bells = [Bell::default(); BELLS];
            }
            b.settings = settings;
        }
    }

    /// Back to silence: the rings, the overlap and every gain change cleared.
    pub fn reset(&mut self) {
        for ring in self
            .input
            .iter_mut()
            .chain(self.key.iter_mut())
            .chain(self.output.iter_mut())
            .chain(self.delta_output.iter_mut())
        {
            ring.iter_mut().for_each(|x| *x = 0.0);
        }
        self.delta_now = [0.0; 2];
        for band in &mut self.bands {
            band.gains.iter_mut().for_each(|g| *g = 0.0);
            band.average = 0.0;
            band.sustain = 0.0;
            band.bells = [Bell::default(); BELLS];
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

    /// One frame: `input` in, and in the Linear Phase way the processed frame a frame earlier out;
    /// in the filter ways `input` is analysed and comes out as it went in (the device runs the
    /// bells). `key` is the key's frame, when the device has one.
    pub fn process(&mut self, input: [f64; 2], key: Option<[f64; 2]>) -> [f64; 2] {
        let at = self.at;
        let mut out = [0.0f64; 2];
        for side in 0..2 {
            if let Some(cell) = self.output[side].get_mut(at) {
                out[side] = f64::from(*cell);
                *cell = 0.0;
            }
            if let Some(cell) = self.delta_output[side].get_mut(at) {
                self.delta_now[side] = f64::from(*cell);
                *cell = 0.0;
            }
            if let Some(cell) = self.input[side].get_mut(at) {
                *cell = input[side] as f32;
            }
            if let Some(cell) = self.key[side].get_mut(at) {
                *cell = key.map_or(0.0, |k| k[side] as f32);
            }
        }
        self.at = (at + 1) % self.frame;
        self.since_hop += 1;
        if self.since_hop >= self.hop {
            self.since_hop = 0;
            self.transform(key.is_some());
        }
        if self.way == Way::LinearPhase { out } else { input }
    }

    /// One transform: analyse the last frame and move each band's bins; then write the frame back
    /// (Linear Phase) or fit each band's bells (the filter ways).
    fn transform(&mut self, keyed: bool) {
        let start = self.at;
        let frame = self.frame;
        for side in 0..2 {
            for n in 0..frame {
                let ring = (start + n) % frame;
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
        self.hops = self.hops.wrapping_add(1);
        let hop_seconds = self.hop as f64 / self.sample_rate;
        // Every band decides from the input as it came in, then all are applied.
        for index in 0..self.bands.len() {
            let Some(settings) = self.bands.get(index).map(|b| b.settings) else { continue };
            if !settings.on || settings.range.abs() < 1e-6 {
                continue;
            }
            self.detect(index, settings, keyed, hop_seconds);
        }
        if self.way != Way::LinearPhase {
            for index in 0..self.bands.len() {
                self.fit(index);
            }
            return;
        }
        let delta = self.delta_band.filter(|&band| self.bands.get(band).is_some_and(|b| b.settings.on));
        if let Some(band) = delta {
            self.removed(band);
        }
        self.apply();
        // The inverse transform, windowed again and overlap-added (the square-root Hann windows'
        // product, at an eighth-frame hop, sums to 4; the transform is unnormalised).
        let scale = 0.25 / frame as f32;
        if delta.is_some() {
            for side in 0..2 {
                self.inverse.process_with_scratch(&mut self.delta_spectra[side], &mut self.scratch);
                for n in 0..frame {
                    let w = self.window.get(n).copied().unwrap_or(0.0);
                    let y = self.delta_spectra[side].get(n).map_or(0.0, |c| c.re) * w * scale;
                    if let Some(cell) = self.delta_output[side].get_mut((start + n) % frame) {
                        *cell += y;
                    }
                }
            }
        }
        for side in 0..2 {
            self.inverse.process_with_scratch(&mut self.spectra[side], &mut self.scratch);
            for n in 0..frame {
                let w = self.window.get(n).copied().unwrap_or(0.0);
                let y = self.spectra[side].get(n).map_or(0.0, |c| c.re) * w * scale;
                if let Some(cell) = self.output[side].get_mut((start + n) % frame) {
                    *cell += y;
                }
            }
        }
    }

    /// Fits up to [`BELLS`] bells to band `index`'s cut: the deepest point left, its Q from the
    /// width between its half-depth points, its shape taken out of what is left, again until what
    /// is left is under [`SMALLEST_BELL_DB`]. Each new bell takes the slot of the old one nearest
    /// in frequency, so a bell that moves a little keeps its filter. A band off has none.
    fn fit(&mut self, index: usize) {
        let Some(band) = self.bands.get_mut(index) else { return };
        if !band.settings.on {
            band.bells = [Bell::default(); BELLS];
            return;
        }
        for (left, gain) in self.left.iter_mut().zip(&band.gains) {
            *left = f64::from(*gain);
        }
        let spacing = self.sample_rate / self.frame as f64;
        let mut found = [Bell::default(); BELLS];
        let mut count = 0;
        while count < BELLS {
            let deepest = self.left.iter().enumerate().skip(1).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
            let Some((k, &depth)) = deepest else { break };
            if depth.abs() < SMALLEST_BELL_DB {
                break;
            }
            let at = |i: usize| self.left.get(i).copied().unwrap_or(0.0);
            let frequency = |i: usize| self.frequencies.get(i).copied().unwrap_or(0.0);
            // The half-depth points on each side, between the last bin over half and the first under.
            let half = depth.abs() / 2.0;
            let reaches = |i: usize| at(i) * depth.signum() > half;
            let mut lo = k;
            while lo > 1 && reaches(lo - 1) {
                lo -= 1;
            }
            let mut hi = k;
            while hi + 1 < self.bins && reaches(hi + 1) {
                hi += 1;
            }
            let crossing = |inside: usize, outside: usize| {
                let (a, b) = (at(inside).abs(), at(outside).abs());
                let t = if a > b { ((a - half) / (a - b)).clamp(0.0, 1.0) } else { 0.5 };
                frequency(inside) + (frequency(outside) - frequency(inside)) * t
            };
            let f_lo = if lo > 1 { crossing(lo, lo - 1) } else { frequency(lo) - spacing / 2.0 };
            let f_hi = if hi + 1 < self.bins { crossing(hi, hi + 1) } else { frequency(hi) + spacing / 2.0 };
            // The center between the bins around the deepest, from a parabola through the three.
            let (a, b, c) = (at(k.saturating_sub(1)).abs(), depth.abs(), at(k + 1).abs());
            let bend = a - 2.0 * b + c;
            let shift = if bend.abs() > 1e-12 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            let center = (frequency(k) + shift * spacing).max(1.0);
            let width = (f_hi - f_lo).max(spacing);
            let q = (center / width).clamp(BELL_Q.0, BELL_Q.1);
            if let Some(slot) = found.get_mut(count) {
                *slot = Bell { frequency: center, gain_db: depth, q };
            }
            count += 1;
            // The bell's own shape, in dB, out of what is left: a band pass's power, as the bands
            // weigh their bins, as far out as it reaches a hundredth of its depth.
            for (i, left) in self.left.iter_mut().enumerate().skip(1) {
                let ratio = (frequency(i) / center).max(1e-9);
                let x = q * (ratio - 1.0 / ratio);
                if x.abs() < 10.0 {
                    *left -= depth / (1.0 + x * x);
                }
            }
        }
        // Each new bell takes the old slot nearest in frequency; the slots left over fall silent.
        let old = band.bells;
        let mut taken = [false; BELLS];
        let mut bells = [Bell::default(); BELLS];
        for bell in found.iter().take(count) {
            let nearest = old
                .iter()
                .enumerate()
                .filter(|(slot, _)| !taken.get(*slot).copied().unwrap_or(true))
                .min_by(|a, b| {
                    let distance = |o: &Bell| {
                        if o.gain_db == 0.0 { f64::MAX } else { (bell.frequency / o.frequency.max(1.0)).log2().abs() }
                    };
                    distance(a.1).total_cmp(&distance(b.1))
                })
                .map(|(slot, _)| slot);
            if let Some(slot) = nearest {
                if let Some(t) = taken.get_mut(slot) {
                    *t = true;
                }
                if let Some(cell) = bells.get_mut(slot) {
                    *cell = *bell;
                }
            }
        }
        // A slot falling silent keeps its frequency, so its filter only loses its gain.
        for (bell, was) in bells.iter_mut().zip(old) {
            if bell.gain_db == 0.0 {
                *bell = Bell { gain_db: 0.0, ..was };
            }
        }
        band.bells = bells;
    }

    /// One band's gains: each bin's level (of the band's part of the signal, or of the key), held
    /// at the frame's floor; its reference from the neighbourhood on each side; the soft-knee cut
    /// of how far it rises past the reference, while the band's own level passes its threshold;
    /// spread over its neighbours, weighted by the band's shape and smoothed in time and across
    /// bins.
    fn detect(&mut self, index: usize, settings: Settings, keyed: bool, hop_seconds: f64) {
        let (frame, bins) = (self.frame, self.bins);
        let sources = if settings.keyed && keyed { &self.key_spectra } else { &self.spectra };
        let window_sum = self.window_sum;
        let mut loudest = f64::MIN;
        // The band's own level: the power of its bins, each weighed by how much of it the band
        // holds, as a sine's amplitude (a sine of amplitude A through the window gives one-sided
        // powers summing to A² · frame² / 8).
        let mut power = 0.0;
        for k in 0..bins {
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
        let band_db = 10.0 * (8.0 * power / (frame * frame) as f64).max(1e-18).log10();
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
        for k in 0..bins {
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
        for k in 0..bins {
            let f = self.frequencies.get(k).copied().unwrap_or(0.0);
            let level = self.levels.get(k).copied().unwrap_or(floor);
            let cut = if k == 0 || shape_weight(settings.shape, f, settings.frequency, settings.q) < 0.01 {
                0.0
            } else {
                let below_lo = ((k as f64 / reach).floor() as usize).min(k);
                let db = |power: f64| 10.0 * power.max(1e-30).log10();
                let below = mean(&self.sums, below_lo, k.saturating_sub(GAP_BINS)).map(db);
                let above_hi = ((k as f64 * reach).ceil() as usize).min(bins);
                let above = mean(&self.sums, (k + GAP_BINS + 1).min(bins), above_hi).map(db);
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
        for k in 0..bins {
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
        for k in 1..bins {
            let f = self.frequencies.get(k).copied().unwrap_or(0.0);
            let weight = shape_weight(settings.shape, f, settings.frequency, settings.q);
            let lo = ((k as f64 / spread).floor() as usize).min(k - 1);
            let hi = ((k as f64 * spread).ceil() as usize + 1).clamp(k + 1, bins);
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

    /// What band `band` removes from the spectra as they came in, on its placement, into the delta
    /// spectra: each bin times one less the band's gain there.
    fn removed(&mut self, band: usize) {
        let frame = self.frame;
        let Some(b) = self.bands.get(band) else { return };
        let place = b.settings.place;
        let [left, right] = &self.spectra;
        let [delta_left, delta_right] = &mut self.delta_spectra;
        for k in 0..frame {
            let (l, r) = (left.get(k).copied().unwrap_or_default(), right.get(k).copied().unwrap_or_default());
            // The upper half mirrors the lower: its gain is its mirror's.
            let bin = if k > frame / 2 { frame - k } else { k };
            let gain = b.gains.get(bin).copied().unwrap_or(0.0);
            let gone = 1.0 - 10f32.powf(gain / 20.0);
            let (dl, dr) = match place {
                Place::Stereo => (l * gone, r * gone),
                Place::Left => (l * gone, Complex::new(0.0, 0.0)),
                Place::Right => (Complex::new(0.0, 0.0), r * gone),
                Place::Mid => {
                    let m = (l + r) * 0.5 * gone;
                    (m, m)
                }
                Place::Side => {
                    let s = (l - r) * 0.5 * gone;
                    (s, -s)
                }
            };
            if let Some(cell) = delta_left.get_mut(k) {
                *cell = dl;
            }
            if let Some(cell) = delta_right.get_mut(k) {
                *cell = dr;
            }
        }
    }

    /// Every band's gains on the spectra: the left/right bands first, then the mid/side ones.
    fn apply(&mut self) {
        let frame = self.frame;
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
            for k in 1..frame / 2 {
                if let Some(c) = spectrum.get(k).copied()
                    && let Some(mirror) = spectrum.get_mut(frame - k)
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
