// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Spectral dynamics: an equaliser band that moves only the frequencies inside it that stand out
//! (docs/spec/eq.md › Dynamic and Spectral bands › Spectral). The stereo signal runs through a
//! short-time Fourier transform (an eighth-frame hop; a square-root Hann window and overlap-add in
//! the Linear Phase way, a window that leans to the newest frames in the filter ways). For
//! each band whose own level passes its threshold, every bin's level (averaged over a few hops,
//! so beating partials do not read as resonances that come and go) is compared with a reference
//! made of the spectrum around it (the mean level of a neighbourhood on each side, the bin itself
//! left out): a bin that stands out from its neighbours moves as a Dynamic band would, by as much
//! as it is over the threshold, up to the whole range (down, or up with a positive range), and the
//! rest of the band is left alone; each cut
//! is spread over the bins next to it and follows the band's attack and release, faster in the
//! highs than in the lows.
//!
//! The bands' analysis of a transform is spread over the hop that follows it, one band at a time,
//! so no audio buffer carries every band's work at once; a band's cut is applied from the next
//! transform on, a hop (about 5 ms at 2048 frames) after what it answers.
//!
//! The cuts are made one of three ways ([`Way`]): **Linear Phase** applies each bin's gain in the
//! transform and overlap-adds the result, so the output is the input delayed by the frame where
//! nothing moves; **Look-ahead** and **Low Latency** fit up to [`BELLS`] bells to each band's cut
//! ([`SpectralDynamics::bells`]) for the device to run as minimum-phase filters, on the sound
//! delayed by the window's half-sum point (so the cuts are in place when what they answer
//! arrives) or not delayed at all (the cuts come that much late). The filter ways never transform
//! back, so their window is free to lean to the newest frames ([`analysis_window`]): a sound that
//! starts reads in the spectrum about a third of the frame after it starts, not half of it. The
//! frame (the resolution, 1024 to 8192 frames) is chosen when the block is made.
//!
//! `new` and `with` allocate (the plans, the buffers); everything else runs on the audio thread
//! without allocating, locking or panicking.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::band_dynamics::{
    AUTO_AVERAGE_SECONDS, AUTO_SUSTAIN_SECONDS, AUTO_SUSTAIN_STRETCH, FULL_RANGE_OVER_DB, KNEE_DB,
    SPECTRAL_AUTO_OFFSET_DB, auto_threshold_at, softened,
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
/// How long a bin's level is averaged over before it is compared with its neighbours, in seconds
/// at 1 kHz (scaled with frequency as the times are): partials that beat (a chord of detuned saws)
/// rise and fall by several dB within a few hops, and a level read from one transform alone made
/// their cuts jump with every beat. In the filter ways the level rises at once and falls over this.
const LEVEL_SECONDS: f64 = 0.06;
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
    /// Bells on the sound as it comes: no delay, the cuts late by about the window's half-sum
    /// point (about a third of the frame, [`analysis_window`]).
    LowLatency,
    /// Bells on the sound delayed by the window's half-sum point: the cuts on time.
    LookAhead,
    /// Each bin's gain in the transform: the frame's delay, no phase change.
    LinearPhase,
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
    /// The gains as factors, worked out with them in the band's analysis, so the transform's own
    /// buffer only multiplies.
    factors: Vec<f32>,
    average: f64,
    sustain: f64,
    bells: [Bell; BELLS],
    /// How many times its bells were fitted: the device sets its filters again when it moves.
    fitted: u32,
    /// Each bin's attack and release step for one hop, worked out for the times at 1 kHz they
    /// hold (`times`) and again only when those change.
    attack: Vec<f32>,
    release: Vec<f32>,
    times: (f64, f64),
    /// Each bin's level as the band's detector hears it, averaged over [`LEVEL_SECONDS`].
    heard: Vec<f64>,
}

impl Band {
    /// Lets go of the cut now and every smoothing state that carried it.
    fn clear_cut(&mut self) {
        self.gains.iter_mut().for_each(|g| *g = 0.0);
        self.factors.iter_mut().for_each(|f| *f = 1.0);
        self.heard.iter_mut().for_each(|h| *h = 0.0);
        self.average = 0.0;
        self.sustain = 0.0;
    }

    /// Clears the fitted bells and moves the fit counter, so a reader of [`Band::bells`] sees
    /// the change through [`SpectralDynamics::fitted`].
    fn clear_bells(&mut self) {
        self.bells = [Bell::default(); BELLS];
        self.fitted = self.fitted.wrapping_add(1);
    }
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
    /// The analysis window ([`analysis_window`]), oldest frame first.
    window: Vec<f32>,
    /// The window's sum, which turns a bin's magnitude into a sine's amplitude, and the sum of its
    /// squares, which turns a band's summed powers into one.
    window_sum: f64,
    window_energy: f64,
    /// How many frames back from the newest the window's sum reaches half ([`half_sum`]): the
    /// Look-ahead way's delay.
    half_sum: usize,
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
    /// The last transform's spectra as they came in, and the key's, for the bands' analysis
    /// spread over the hop; whether the key's were made; the bands still to analyse (a bit each),
    /// how many frames apart and the frame of the hop the next is due at.
    analysis: [Vec<Complex<f32>>; 2],
    analysis_key: [Vec<Complex<f32>>; 2],
    analysis_keyed: bool,
    pending: u32,
    spacing: usize,
    next_due: usize,
    /// Each bin's tilt (the power weight of 3 dB per octave around 1 kHz) and its times' scale,
    /// `(1 kHz / f)^0.5` (held below 40 Hz).
    tilts: Vec<f64>,
    time_scales: Vec<f64>,
    /// Each bin's step for one hop of its level's average.
    level_steps: Vec<f64>,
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
        let window = analysis_window(frame, way);
        let window_sum = window.iter().map(|w| f64::from(*w)).sum();
        let window_energy = window.iter().map(|w| f64::from(*w).powi(2)).sum();
        let half_sum = half_sum(&window);
        let zeros = || touched(frame, 0.0f32, 1.0);
        let spectrum = || touched(frame, Complex::new(0.0f32, 0.0), Complex::new(1.0, 0.0));
        let frequencies: Vec<f64> = (0..bins).map(|k| k as f64 * sample_rate / frame as f64).collect();
        Self {
            sample_rate,
            frame,
            hop: frame / 8,
            bins,
            way,
            hops: 0,
            left: touched(bins, 0.0, 1.0),
            forward,
            inverse,
            scratch: vec![Complex::new(0.0, 0.0); scratch_len],
            window,
            window_sum,
            window_energy,
            half_sum,
            delta_band: None,
            delta_spectra: [spectrum(), spectrum()],
            delta_output: [zeros(), zeros()],
            delta_now: [0.0; 2],
            input: [zeros(), zeros()],
            key: [zeros(), zeros()],
            output: [zeros(), zeros()],
            analysis: [spectrum(), spectrum()],
            analysis_key: [spectrum(), spectrum()],
            analysis_keyed: false,
            pending: 0,
            spacing: 1,
            next_due: 0,
            tilts: frequencies.iter().map(|f| (f.max(1.0) / 1000.0).powf(TILT_POWER)).collect(),
            time_scales: frequencies.iter().map(|f| (1000.0 / f.max(40.0)).powf(TIME_EXPONENT)).collect(),
            level_steps: frequencies
                .iter()
                .map(|f| {
                    let seconds = LEVEL_SECONDS * (1000.0 / f.max(40.0)).powf(TIME_EXPONENT);
                    (-(frame as f64 / 8.0) / sample_rate / seconds).exp()
                })
                .collect(),
            at: 0,
            since_hop: 0,
            spectra: [spectrum(), spectrum()],
            key_spectra: [spectrum(), spectrum()],
            levels: touched(bins, 0.0, 1.0),
            sums: touched(bins + 1, 0.0, 1.0),
            cuts: touched(bins, 0.0, 1.0),
            cut_sums: touched(bins + 1, 0.0, 1.0),
            bands: (0..BANDS)
                .map(|_| Band {
                    settings: Settings::default(),
                    gains: touched(bins, 0.0, 1.0),
                    factors: touched(bins, 1.0, 0.0),
                    average: 0.0,
                    sustain: 0.0,
                    bells: [Bell::default(); BELLS],
                    fitted: 0,
                    attack: touched(bins, 0.0, 1.0),
                    release: touched(bins, 0.0, 1.0),
                    times: (f64::NAN, f64::NAN),
                    heard: touched(bins, 0.0, 1.0),
                })
                .collect(),
            frequencies,
            live_bins: std::array::from_fn(|i| {
                let f = LIVE_RANGE.0 * (LIVE_RANGE.1 / LIVE_RANGE.0).powf(i as f64 / (LIVE_POINTS - 1) as f64);
                ((f * frame as f64 / sample_rate).round() as usize).min(bins - 1)
            }),
        }
    }

    /// The delay the block's way adds, in frames: none, the window's half-sum point or the frame.
    pub fn latency(&self) -> usize {
        match self.way {
            Way::LowLatency => 0,
            Way::LookAhead => self.half_sum,
            Way::LinearPhase => self.frame,
        }
    }

    /// The transform's length, in frames.
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// How the cuts are made.
    pub fn way(&self) -> Way {
        self.way
    }

    /// How many transforms have run.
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

    /// How many times band `band`'s bells have changed (fitted or cleared): `bells` changes only
    /// when this moves.
    pub fn fitted(&self, band: usize) -> u32 {
        self.bands.get(band).map_or(0, |b| b.fitted)
    }

    /// The bells fitted to band `band`'s cut in the filter ways (a bell with no gain is none).
    pub fn bells(&self, band: usize) -> [Bell; BELLS] {
        self.bands.get(band).map_or([Bell::default(); BELLS], |b| b.bells)
    }

    /// Band `band`'s settings.
    pub fn set(&mut self, band: usize, settings: Settings) {
        if let Some(b) = self.bands.get_mut(band) {
            if !settings.on && b.settings.on {
                b.clear_cut();
                b.clear_bells();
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
            band.clear_cut();
            band.clear_bells();
        }
        self.at = 0;
        self.since_hop = 0;
        self.pending = 0;
        self.next_due = 0;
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
            // A non-finite sample is written as silence: one would stay in every spectrum it is in,
            // and in the levels held from them.
            if let Some(cell) = self.input[side].get_mut(at) {
                *cell = finite(input[side]) as f32;
            }
            if let Some(cell) = self.key[side].get_mut(at) {
                *cell = key.map_or(0.0, |k| finite(k[side]) as f32);
            }
        }
        self.at = (at + 1) % self.frame;
        self.since_hop += 1;
        if self.since_hop >= self.hop {
            self.since_hop = 0;
            self.transform(key.is_some());
        }
        // The last transform's bands, one at a time, spread over the hop.
        if self.pending != 0 && self.since_hop >= self.next_due {
            self.next_due += self.spacing;
            self.analyse_next();
        }
        if self.way == Way::LinearPhase { out } else { input }
    }

    /// One transform of the last frame: its spectra kept for the bands' analysis over the coming
    /// hop, and in the Linear Phase way each band's cut applied and the frame written back.
    fn transform(&mut self, keyed: bool) {
        // A band the last hop left unanalysed is done first (none, as the bands keep to their
        // slots).
        while self.pending != 0 {
            self.analyse_next();
        }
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
        // Every band decides from the input as it came in: the spectra kept, and the bands on
        // analysed one by one over the hop, the first a frame from now.
        for (kept, spectrum) in self.analysis.iter_mut().zip(&self.spectra) {
            for (cell, bin) in kept.iter_mut().zip(spectrum) {
                *cell = *bin;
            }
        }
        if keyed {
            for (kept, spectrum) in self.analysis_key.iter_mut().zip(&self.key_spectra) {
                for (cell, bin) in kept.iter_mut().zip(spectrum) {
                    *cell = *bin;
                }
            }
        }
        self.analysis_keyed = keyed;
        self.pending =
            self.bands.iter().enumerate().filter(|(_, b)| b.settings.on).fold(0u32, |mask, (i, _)| mask | (1 << i));
        self.spacing = (self.hop / (self.pending.count_ones() as usize).max(1)).max(1);
        self.next_due = 1;
        if self.way != Way::LinearPhase {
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

    /// Analyses the next band of the last transform, and in the filter ways fits its bells. A band
    /// with no range moves nothing, and what it moved lets go at once.
    fn analyse_next(&mut self) {
        if self.pending == 0 {
            return;
        }
        let index = self.pending.trailing_zeros() as usize;
        self.pending &= !(1u32 << index);
        let Some(settings) = self.bands.get(index).map(|b| b.settings) else { return };
        if !settings.on {
            if let Some(band) = self.bands.get_mut(index) {
                band.clear_cut();
            }
            return;
        }
        if settings.range.abs() < 1e-6 {
            if let Some(band) = self.bands.get_mut(index) {
                band.gains.iter_mut().for_each(|g| *g = 0.0);
                band.factors.iter_mut().for_each(|f| *f = 1.0);
            }
        } else {
            let hop_seconds = self.hop as f64 / self.sample_rate;
            self.detect(index, settings, self.analysis_keyed, hop_seconds);
        }
        if self.way != Way::LinearPhase {
            self.fit(index);
        }
    }

    /// The bins a band's shape holds at least a hundredth of, first and last: its cuts are asked
    /// for there alone.
    fn region(&self, settings: Settings) -> (usize, usize) {
        let to_bin = |f: f64| ((f * self.frame as f64 / self.sample_rate).max(0.0) as usize).min(self.bins - 1);
        let center = crate::usable_frequency(settings.frequency, self.sample_rate);
        // A band pass's power is a hundredth where q·(r − 1/r) is √99; a shelf's where r⁴ is 99.
        let shelf = 99f64.powf(0.25);
        let (low, high) = match settings.shape {
            Shape::Bell => {
                let y = 99f64.sqrt() / settings.q.max(0.1);
                let r = (y + (y * y + 4.0).sqrt()) / 2.0;
                (center / r, center * r)
            }
            Shape::LowShelf => (0.0, center * shelf),
            Shape::HighShelf => (center / shelf, f64::MAX),
        };
        (to_bin(low).max(1), (to_bin(high) + 1).min(self.bins - 1))
    }

    /// Fits up to [`BELLS`] bells to band `index`'s cut: the deepest point left, its Q from the
    /// width between its half-depth points, its shape taken out of what is left, again until what
    /// is left is under [`SMALLEST_BELL_DB`]. Each new bell takes the slot of the old one nearest
    /// in frequency, so a bell that moves a little keeps its filter. A band off has none.
    fn fit(&mut self, index: usize) {
        let Some(band) = self.bands.get_mut(index) else { return };
        if !band.settings.on {
            band.clear_cut();
            band.clear_bells();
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
        band.fitted = band.fitted.wrapping_add(1);
    }

    /// One band's gains: each bin's power (of the band's part of the signal, or of the key), held
    /// at the frame's floor; its reference from the neighbourhood on each side; the soft-knee cut
    /// of how far it rises past the reference, while the band's own level passes its threshold;
    /// spread over its neighbours, weighted by the band's shape and smoothed in time and across
    /// bins. The levels stay powers, as a sine's squared amplitude: a dB is worked out only where
    /// a bin's rise over its reference is, inside the band.
    fn detect(&mut self, index: usize, settings: Settings, keyed: bool, hop_seconds: f64) {
        let (frame, bins) = (self.frame, self.bins);
        let band_frequency = crate::usable_frequency(settings.frequency, self.sample_rate);
        let sources = if settings.keyed && keyed { &self.analysis_key } else { &self.analysis };
        // A bin's power as a sine's squared amplitude, (2·|X| / the window's sum)².
        let to_power = 4.0 / (self.window_sum * self.window_sum);
        // The band's own level: the power of its bins, each weighed by how much of it the band (or
        // its free range) holds and by the tilt, as a sine's amplitude (a sine of amplitude A
        // through the window gives one-sided powers summing to A² · frame · Σw² / 4, A² · frame² / 8
        // through the square-root Hann window); and the loudest.
        let mut band_power = 0.0;
        let mut loudest = 0.0f64;
        let Some(heard) = self.bands.get_mut(index).map(|b| &mut b.heard) else { return };
        for k in 0..bins {
            let (l, r) =
                (sources[0].get(k).copied().unwrap_or_default(), sources[1].get(k).copied().unwrap_or_default());
            let squared = f64::from(match settings.place {
                Place::Stereo => l.norm_sqr().max(r.norm_sqr()),
                Place::Left => l.norm_sqr(),
                Place::Right => r.norm_sqr(),
                Place::Mid => ((l + r) * 0.5).norm_sqr(),
                Place::Side => ((l - r) * 0.5).norm_sqr(),
            });
            if k > 0 {
                let f = self.frequencies.get(k).copied().unwrap_or(1.0).max(1.0);
                let weight = match settings.detect {
                    Some((low, high)) => {
                        let (low, high) = if low <= high { (low, high) } else { (high, low) };
                        let low = crate::usable_frequency(low, self.sample_rate);
                        let high = crate::usable_frequency(high, self.sample_rate);
                        free_weight(f, low, high)
                    }
                    None => shape_weight(settings.shape, f, band_frequency, settings.q),
                };
                // The tilt weighs the detector: 3 dB per octave around 1 kHz.
                let tilt = if settings.tilt { self.tilts.get(k).copied().unwrap_or(1.0) } else { 1.0 };
                band_power += weight * tilt * squared;
            }
            // The bin's level, averaged over LEVEL_SECONDS, is what it is compared by. In the filter
            // ways, whose cuts come as late as the analysis is, it rises at once and only falls
            // over that time: beats still read as the level of their peaks, and a resonance that
            // starts is not held back by the average.
            let step = self.level_steps.get(k).copied().unwrap_or(0.0);
            let now = squared * to_power;
            let rises_at_once = self.way != Way::LinearPhase;
            let level = heard.get_mut(k).map_or(0.0, |h| {
                *h = crate::flush(if rises_at_once && now > *h { now } else { now + (*h - now) * step });
                *h
            });
            if k > 0 {
                loudest = loudest.max(level);
            }
            if let Some(cell) = self.levels.get_mut(k) {
                *cell = level;
            }
        }
        // Bins more than FLOOR_DB below the frame's loudest count as being at that floor.
        let floor = (loudest * 10f64.powf(-FLOOR_DB / 10.0)).max(1e-30);
        let band_db = 10.0 * (4.0 * band_power / (frame as f64 * self.window_energy)).max(1e-18).log10();
        // The band's own level averaged as a sine's mean square (half its squared amplitude), for
        // the automatic threshold.
        let mean_square = 0.5 * 10f64.powf(band_db / 10.0);
        let average_step = (-hop_seconds / AUTO_AVERAGE_SECONDS).exp();
        let average = self.bands.get(index).map_or(0.0, |b| b.average);
        let average = mean_square + (average - mean_square) * average_step;
        if let Some(band) = self.bands.get_mut(index) {
            band.average = crate::flush(average);
        }
        let threshold = if settings.auto_threshold {
            auto_threshold_at(average, SPECTRAL_AUTO_OFFSET_DB)
        } else {
            settings.threshold
        };
        let open = if settings.soft { opening(band_db - SOFT_FLOOR_DB) } else { opening(band_db - threshold) };
        // Running sums of the floored powers, so a neighbourhood's mean is one subtraction. The
        // mean is of the powers, not of the dB: dips between close tones (a dense mix, a rich
        // harmonic series) would pull a mean of dB far down and make every tone over them look as
        // if it stood out.
        let mut total = 0.0;
        if let Some(first) = self.sums.get_mut(0) {
            *first = 0.0;
        }
        for k in 0..bins {
            if let Some(level) = self.levels.get_mut(k) {
                *level = level.max(floor);
                total += *level;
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
        // The cut each bin of the band asks for now, before spreading.
        let (first, last) = self.region(settings);
        let cliff = 10f64.powf(-CLIFF_DB / 10.0);
        self.cuts.iter_mut().for_each(|cut| *cut = 0.0);
        for k in first..=last {
            let f = self.frequencies.get(k).copied().unwrap_or(0.0);
            if shape_weight(settings.shape, f, band_frequency, settings.q) < 0.01 {
                continue;
            }
            let level = self.levels.get(k).copied().unwrap_or(floor);
            let below_lo = ((k as f64 / reach).floor() as usize).min(k);
            let below = mean(&self.sums, below_lo, k.saturating_sub(GAP_BINS));
            let above_hi = ((k as f64 * reach).ceil() as usize).min(bins);
            let above = mean(&self.sums, (k + GAP_BINS + 1).min(bins), above_hi);
            // The mean of the two sides in dB (their powers' geometric mean), or where they differ
            // by more than CLIFF_DB the louder side less it, so a slope never reads as a peak.
            let reference = match (below, above) {
                (Some(b), Some(a)) => reference_power(b, a, cliff),
                (Some(one), None) | (None, Some(one)) => one,
                (None, None) => level,
            };
            // How much the bin stands out, 0 to 1, times how far it moves: Hard, as a Dynamic
            // band moves, by how far its level (the band's, tilted, raised by how much the bin
            // rises over its neighbours) is over the threshold, the whole range 12 dB over it;
            // Soft, the whole range, so how far it stands out alone decides, the tilt lowering
            // the step in the highs by half its weight.
            let rise = 10.0 * (level / reference.max(1e-30)).log10();
            let cut = if settings.soft {
                let tilt = if settings.tilt { 3.0 * (f.max(1.0) / 1000.0).log2() } else { 0.0 };
                open * stands_out(rise + tilt / 2.0) * settings.range.abs()
            } else {
                let over = band_db + rise.max(0.0) - threshold;
                let depth = (softened(over) / FULL_RANGE_OVER_DB).clamp(0.0, 1.0) * settings.range.abs();
                open * stands_out(rise) * depth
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
        // The bins a spread cut of the band can reach.
        let reached = ((first as f64 / spread).floor() as usize).max(1)..=((last as f64 * spread).ceil() as usize + 1);
        let Some(band) = self.bands.get_mut(index) else { return };
        // The automatic times: short at 1 kHz, the release stretched while the band keeps cutting
        // (in eighths, so each bin's steps are worked out again only when the stretch moves).
        let (attack_1k, release_1k) = if settings.auto_times {
            let sustain = (band.sustain * 8.0).round() / 8.0;
            (AUTO_ATTACK_SECONDS, AUTO_RELEASE_SECONDS * (1.0 + AUTO_SUSTAIN_STRETCH * sustain))
        } else {
            (settings.attack, settings.release)
        };
        if band.times != (attack_1k, release_1k) {
            band.times = (attack_1k, release_1k);
            for ((attack, release), scale) in band.attack.iter_mut().zip(band.release.iter_mut()).zip(&self.time_scales)
            {
                *attack = (-hop_seconds / (attack_1k * scale).max(1e-4)).exp() as f32;
                *release = (-hop_seconds / (release_1k * scale).max(1e-3)).exp() as f32;
            }
        }
        let mut asked = 0.0f64;
        for k in 1..bins {
            let target = if reached.contains(&k) {
                let f = self.frequencies.get(k).copied().unwrap_or(0.0);
                let weight = shape_weight(settings.shape, f, band_frequency, settings.q);
                let lo = ((k as f64 / spread).floor() as usize).min(k - 1);
                let hi = ((k as f64 * spread).ceil() as usize + 1).clamp(k + 1, bins);
                // The power mean's root, the eighth, as three square roots.
                let spread_cut = mean(&self.cut_sums, lo, hi).map_or(0.0, |m| m.max(0.0).sqrt().sqrt().sqrt());
                (sign * spread_cut.min(most) * weight) as f32
            } else {
                0.0
            };
            asked = asked.max(f64::from(target.abs()));
            let (attack, release) =
                (band.attack.get(k).copied().unwrap_or(0.0), band.release.get(k).copied().unwrap_or(0.0));
            if let Some(gain) = band.gains.get_mut(k) {
                let keep = if target.abs() > gain.abs() { attack } else { release };
                *gain = crate::flush(f64::from(target + (*gain - target) * keep)) as f32;
            }
        }
        smooth_across(&mut band.gains);
        for (factor, gain) in band.factors.iter_mut().zip(&band.gains) {
            *factor = if gain.abs() < 1e-3 { 1.0 } else { 10f32.powf(gain / 20.0) };
        }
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
            let gone = 1.0 - b.factors.get(bin).copied().unwrap_or(1.0);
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
        let [left, right] = &mut self.spectra;
        for mid_side in [false, true] {
            for band in self
                .bands
                .iter()
                .filter(|b| b.settings.on && matches!(b.settings.place, Place::Mid | Place::Side) == mid_side)
            {
                match band.settings.place {
                    Place::Stereo | Place::Left | Place::Right => {
                        let (to_left, to_right) = match band.settings.place {
                            Place::Left => (true, false),
                            Place::Right => (false, true),
                            _ => (true, true),
                        };
                        for (k, &factor) in band.factors.iter().enumerate() {
                            if factor == 1.0 {
                                continue;
                            }
                            if to_left && let Some(c) = left.get_mut(k) {
                                *c *= factor;
                            }
                            if to_right && let Some(c) = right.get_mut(k) {
                                *c *= factor;
                            }
                        }
                    }
                    Place::Mid | Place::Side => {
                        for (k, &factor) in band.factors.iter().enumerate() {
                            if factor == 1.0 {
                                continue;
                            }
                            let (Some(l), Some(r)) = (left.get(k).copied(), right.get(k).copied()) else { continue };
                            let (mut m, mut s) = ((l + r) * 0.5, (l - r) * 0.5);
                            if band.settings.place == Place::Mid {
                                m *= factor;
                            } else {
                                s *= factor;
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

/// The reference power of a bin whose two neighbourhood sides have powers `below` and `above`:
/// their geometric mean, or when they differ by more than [`CLIFF_DB`] the louder side less that
/// much, with `cliff` = `10^(-CLIFF_DB / 10)`.
fn reference_power(below: f64, above: f64, cliff: f64) -> f64 {
    let (loud, quiet) = if below >= above { (below, above) } else { (above, below) };
    if loud * cliff > quiet { loud * cliff } else { (below * above).sqrt() }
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
/// the lows (below 40 Hz it stays at 40 Hz's). The block keeps each bin's scale (`time_scales`).
#[cfg(test)]
fn bin_time(seconds: f64, f: f64) -> f64 {
    seconds * (1000.0 / f.max(40.0)).powf(TIME_EXPONENT)
}

/// The analysis window of `frame` frames for `way`, oldest frame first. Linear Phase transforms
/// back and overlap-adds, so its window is a square-root Hann, the analysis and synthesis
/// windows' product a Hann that sums to a constant at the eighth-frame hop. The filter ways only
/// analyse, so theirs leans to the newest frames, as low-delay analysis windows do (speech
/// coders' linear prediction has long used one): a Hann's rising half over the first seven
/// eighths of the frame, its falling half over the last eighth, the hop. A sound that starts then
/// reads in the spectrum after about a third of the frame instead of half of it, the main lobe
/// as wide as the square-root Hann's and the far side lobes about 30 dB down instead of 45.
fn analysis_window(frame: usize, way: Way) -> Vec<f32> {
    use std::f64::consts::{PI, TAU};
    if way == Way::LinearPhase {
        return (0..frame).map(|n| (0.5 - 0.5 * (TAU * n as f64 / frame as f64).cos()).sqrt() as f32).collect();
    }
    let fall = (frame / 8).max(1);
    let rise = frame.saturating_sub(fall).max(1);
    (0..frame)
        .map(|n| {
            let w = if n < rise {
                0.5 - 0.5 * (PI * n as f64 / rise as f64).cos()
            } else {
                0.5 + 0.5 * (PI * (n - rise) as f64 / fall as f64).cos()
            };
            w as f32
        })
        .collect()
}

/// How many frames back from the newest `window` (oldest frame first) holds half its sum: where a
/// sound that starts reads at half its level, and so the delay that puts the filter ways' cuts in
/// place when what they answer arrives. The square-root Hann's is half the frame.
fn half_sum(window: &[f32]) -> usize {
    let total: f64 = window.iter().map(|w| f64::from(*w)).sum();
    let mut sum = 0.0;
    for (back, w) in window.iter().rev().enumerate() {
        sum += f64::from(*w);
        if sum >= total / 2.0 {
            return back;
        }
    }
    window.len() / 2
}

/// `len` copies of `zero`, every page of it written once now (with `one`, then `zero`), so the
/// audio thread never takes the first touch of memory a block was made with.
fn touched<T: Copy>(len: usize, zero: T, one: T) -> Vec<T> {
    let mut cells = vec![one; len];
    std::hint::black_box(&mut cells);
    cells.iter_mut().for_each(|cell| *cell = zero);
    cells
}

/// The mean of the values whose running sums are `sums`, over `lo..hi`; none for an empty range.
fn mean(sums: &[f64], lo: usize, hi: usize) -> Option<f64> {
    (hi > lo).then(|| (sums.get(hi).copied().unwrap_or(0.0) - sums.get(lo).copied().unwrap_or(0.0)) / (hi - lo) as f64)
}

/// A light (1, 2, 1) / 4 smoothing across bins, so a notch has no hard edges.
/// `x`, or silence when it is not a number, infinite, or too large to fit the block's f32 FFT.
fn finite(x: f64) -> f64 {
    if x.is_finite() && x.abs() <= f64::from(f32::MAX) { x } else { 0.0 }
}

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
