// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The dynamics of one band of an equaliser: a detector filter on the band's range (or a free
//! range of its own), a peak follower in decibels, and a gain computer with a soft knee that moves
//! the band's gain by up to its range once the band's level passes the threshold
//! (docs/spec/eq.md › Dynamic and Spectral bands). Negative range turns the band down as it gets
//! louder, positive turns it up. The threshold can follow the band's own averaged level, and the
//! attack and release can follow the band's frequency and how long it stays over the threshold.
//!
//! Real-time safe: no allocation, no locks; every method runs on the audio thread except `new`.

use crate::follower::{AttackRelease, approach};
use crate::smooth::time_constant;
use crate::svf::{Svf, SvfCoefficients};

/// The knee's width in dB: the gain change starts 3 dB under the threshold and is fully on the
/// slope 3 dB over it.
pub const KNEE_DB: f64 = 6.0;
/// How far over the threshold, in dB, the band reaches its whole range.
pub const FULL_RANGE_OVER_DB: f64 = 12.0;
/// How long the band's own level is averaged over for the automatic threshold, in seconds.
pub const AUTO_AVERAGE_SECONDS: f64 = 1.0;
/// Where the automatic threshold sits against the level a sine of the band's averaged mean square
/// peaks at, in dB: 3 dB under it, at the band's RMS level, so a steady sound is turned down a
/// little (its peaks stand 3 dB over its RMS) and whatever rises over the band's usual level more.
pub const AUTO_OFFSET_DB: f64 = -3.0;
/// The same for a Spectral band, 3 dB over that level: its bins open fully 3 dB over their
/// threshold (a smooth step, not a slope), so at the RMS level a steady band would be cut by
/// nearly its whole range; over it, only what rises over the band's usual level opens.
pub const SPECTRAL_AUTO_OFFSET_DB: f64 = 3.0;
/// The lowest the automatic threshold goes, in dB (the Threshold's own lowest): silence moves
/// nothing.
pub const AUTO_THRESHOLD_FLOOR_DB: f64 = -60.0;
/// The automatic attack: this many periods of the band's frequency, held within
/// [`AUTO_ATTACK`], so a low band does not follow its own waveform.
pub const AUTO_ATTACK_PERIODS: f64 = 2.0;
/// The automatic attack's shortest and longest, in seconds.
pub const AUTO_ATTACK: (f64, f64) = (0.0005, 0.05);
/// The automatic release: this many times the automatic attack, at least 20 ms...
pub const AUTO_RELEASE_TIMES: f64 = 15.0;
/// ...and up to `1 + this` times as long while the band keeps over its threshold, so a sustained
/// sound does not pump and a short one lets go quickly.
pub const AUTO_SUSTAIN_STRETCH: f64 = 3.0;
/// How long the share of time over the threshold is averaged over, in seconds.
pub const AUTO_SUSTAIN_SECONDS: f64 = 0.5;
/// The level the follower rests at with silence in, in dB.
const FLOOR_DB: f64 = -120.0;
/// How many frames apart the automatic times are worked out again.
const AUTO_EVERY: u32 = 64;

/// The dynamics of one band, on up to two channels whose levels are linked (the louder decides).
#[derive(Clone, Copy, Debug)]
pub struct BandDynamics {
    /// Each channel's detector: two filters in a row (the second the identity for a band's own
    /// range, a low pass after a high pass for a free one).
    detectors: [[Svf; 2]; 2],
    follower: AttackRelease,
    envelope_db: f64,
    gain_db: f64,
    sample_rate: f64,
    /// The times set by hand, kept for when the automatic times are off.
    attack: f64,
    release: f64,
    /// The automatic threshold: on or off, the detector's averaged power (as a sine's mean
    /// square) and the step that averages it.
    auto_threshold: bool,
    average_power: f64,
    average_step: f64,
    /// The automatic times: the band's frequency while they are on, the share of time the band
    /// was over its threshold lately, the step that averages it, and frames to the next update.
    auto_times: Option<f64>,
    sustain: f64,
    sustain_step: f64,
    auto_in: u32,
}

impl Default for BandDynamics {
    fn default() -> Self {
        Self::new()
    }
}

impl BandDynamics {
    /// At rest: no level, no gain change, a 10 ms attack and 120 ms release at 48 kHz until
    /// [`set_times`](Self::set_times) says otherwise.
    pub fn new() -> Self {
        let mut dynamics = Self {
            detectors: [[Svf::default(); 2]; 2],
            follower: AttackRelease::default(),
            envelope_db: FLOOR_DB,
            gain_db: 0.0,
            sample_rate: 48_000.0,
            attack: 0.01,
            release: 0.12,
            auto_threshold: false,
            average_power: 0.0,
            average_step: 0.0,
            auto_times: None,
            sustain: 0.0,
            sustain_step: 0.0,
            auto_in: 0,
        };
        dynamics.set_times(0.01, 0.12, 48_000.0);
        dynamics
    }

    /// The detector's filter: the range of the sound whose level moves the band.
    pub fn set_detector(&mut self, coefficients: SvfCoefficients) {
        self.set_detectors(coefficients, SvfCoefficients::IDENTITY);
    }

    /// The detector's two filters in a row: a free range's high pass, then its low pass. A stage
    /// set to [`SvfCoefficients::IDENTITY`] is cleared, so it starts from silence if a later
    /// detector makes it filter again.
    pub fn set_detectors(&mut self, first: SvfCoefficients, second: SvfCoefficients) {
        let (first_identity, second_identity) =
            (first == SvfCoefficients::IDENTITY, second == SvfCoefficients::IDENTITY);
        for [one, two] in &mut self.detectors {
            one.set(first);
            if first_identity {
                one.reset();
            }
            two.set(second);
            if second_identity {
                two.reset();
            }
        }
    }

    /// The follower's attack and release, in seconds, at `sample_rate` (while the automatic times
    /// are off; they are kept for when they go off).
    pub fn set_times(&mut self, attack: f64, release: f64, sample_rate: f64) {
        self.attack = attack;
        self.release = release;
        self.sample_rate = sample_rate;
        self.average_step = time_constant(AUTO_AVERAGE_SECONDS, sample_rate);
        self.sustain_step = time_constant(AUTO_SUSTAIN_SECONDS, sample_rate);
        self.follower = match self.auto_times {
            Some(frequency) => auto_follower(frequency, self.sustain, sample_rate),
            None => AttackRelease::new(attack, release, sample_rate),
        };
    }

    /// The automatic threshold on or off, and the automatic times for a band at `frequency`
    /// (`None`: the times set by hand).
    pub fn set_auto(&mut self, threshold: bool, times: Option<f64>) {
        self.auto_threshold = threshold;
        let was = self.auto_times;
        self.auto_times = times.filter(|f| f.is_finite() && *f > 0.0);
        if self.auto_times != was {
            self.set_times(self.attack, self.release, self.sample_rate);
        }
    }

    /// Back to rest, the filters' state cleared.
    pub fn reset(&mut self) {
        self.detectors.iter_mut().flatten().for_each(Svf::reset);
        self.envelope_db = FLOOR_DB;
        self.gain_db = 0.0;
        self.average_power = 0.0;
        self.sustain = 0.0;
        self.auto_in = 0;
    }

    /// The gain change in dB the band has now.
    pub fn gain_db(&self) -> f64 {
        self.gain_db
    }

    /// The level the band's detector follows now, in dB.
    pub fn level_db(&self) -> f64 {
        self.envelope_db
    }

    /// The threshold the automatic threshold sits at now, in dB.
    pub fn auto_threshold_db(&self) -> f64 {
        auto_threshold(self.average_power)
    }

    /// One frame: the detector runs on the channels `listen` picks out of `input`, the follower
    /// follows the louder, and the gain change is computed from `threshold` (or the automatic one)
    /// and `range` (dB). Returns the gain change in dB, between 0 and `range`.
    pub fn process(&mut self, input: [f64; 2], listen: [bool; 2], threshold: f64, range: f64) -> f64 {
        let mut level = 0.0f64;
        for (([one, two], x), on) in self.detectors.iter_mut().zip(input).zip(listen) {
            if on {
                level = level.max(two.process(one.process(x)).abs());
            }
        }
        let level_db = 20.0 * level.max(1e-9).log10();
        self.envelope_db = self.follower.rise(self.envelope_db, level_db).max(FLOOR_DB);
        // The band's own level, averaged as a mean square: the automatic threshold sits over it.
        self.average_power = approach(self.average_power, level * level, self.average_step);
        let threshold = if self.auto_threshold { auto_threshold(self.average_power) } else { threshold };
        if let Some(frequency) = self.auto_times {
            let over = if self.envelope_db > threshold - KNEE_DB / 2.0 { 1.0 } else { 0.0 };
            self.sustain = approach(self.sustain, over, self.sustain_step);
            if self.auto_in == 0 {
                self.auto_in = AUTO_EVERY - 1;
                self.follower = auto_follower(frequency, self.sustain, self.sample_rate);
            } else {
                self.auto_in -= 1;
            }
        }
        self.gain_db = gain_change(self.envelope_db, threshold, range);
        self.gain_db
    }
}

/// The automatic threshold over an averaged mean square: the level a sine of that mean square
/// peaks at, plus [`AUTO_OFFSET_DB`] (the band's RMS level), never under
/// [`AUTO_THRESHOLD_FLOOR_DB`].
pub fn auto_threshold(mean_square: f64) -> f64 {
    auto_threshold_at(mean_square, AUTO_OFFSET_DB)
}

/// The automatic threshold `offset` dB from the level a sine of `mean_square` peaks at, never
/// under [`AUTO_THRESHOLD_FLOOR_DB`].
pub fn auto_threshold_at(mean_square: f64, offset: f64) -> f64 {
    (10.0 * (2.0 * mean_square).max(1e-18).log10() + offset).max(AUTO_THRESHOLD_FLOOR_DB)
}

/// The automatic attack and release for a band at `frequency`, `sustain` (0 to 1) being the share
/// of time it was over its threshold lately: [`AUTO_ATTACK_PERIODS`] periods, the release
/// [`AUTO_RELEASE_TIMES`] times that (at least 20 ms), stretched while the band stays over.
pub fn auto_times(frequency: f64, sustain: f64) -> (f64, f64) {
    let attack = (AUTO_ATTACK_PERIODS / frequency.max(1.0)).clamp(AUTO_ATTACK.0, AUTO_ATTACK.1);
    let release = (attack * AUTO_RELEASE_TIMES).max(0.02) * (1.0 + AUTO_SUSTAIN_STRETCH * sustain.clamp(0.0, 1.0));
    (attack, release)
}

fn auto_follower(frequency: f64, sustain: f64, sample_rate: f64) -> AttackRelease {
    let (attack, release) = auto_times(frequency, sustain);
    AttackRelease::new(attack, release, sample_rate)
}

/// The gain change in dB for a level against a threshold: none below the knee, the whole `range`
/// [`FULL_RANGE_OVER_DB`] over the threshold, a soft knee of [`KNEE_DB`] around it.
pub fn gain_change(level_db: f64, threshold: f64, range: f64) -> f64 {
    range * (softened(level_db - threshold) / FULL_RANGE_OVER_DB).clamp(0.0, 1.0)
}

/// How far a level is over a threshold, in dB, softened in a [`KNEE_DB`] knee around it: none
/// under the knee, `over` itself above it, a curve joining the two inside it.
pub fn softened(over: f64) -> f64 {
    let half = KNEE_DB / 2.0;
    if over <= -half {
        0.0
    } else if over >= half {
        over
    } else {
        (over + half).powi(2) / (2.0 * KNEE_DB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: f64, hz: f64, n: usize) -> f64 {
        amplitude * (std::f64::consts::TAU * hz * n as f64 / 48_000.0).sin()
    }

    #[test]
    fn the_gain_change_follows_the_level_over_the_threshold() {
        assert_eq!(gain_change(-40.0, -24.0, -6.0), 0.0, "below the knee, none");
        assert_eq!(gain_change(-24.0 + FULL_RANGE_OVER_DB, -24.0, -6.0), -6.0, "the whole range");
        assert_eq!(gain_change(0.0, -24.0, -6.0), -6.0, "never past the range");
        assert_eq!(gain_change(0.0, -24.0, 9.0), 9.0, "a positive range lifts");
        let at_threshold = gain_change(-24.0, -24.0, -12.0);
        assert!(at_threshold < 0.0 && at_threshold > -2.0, "the knee starts softly: {at_threshold}");
    }

    #[test]
    fn a_loud_tone_in_the_band_moves_it_and_a_quiet_one_does_not() {
        let rate = 48_000.0;
        let run = |amplitude: f64, hz: f64| {
            let mut dynamics = BandDynamics::new();
            dynamics.set_detector(SvfCoefficients::bandpass(rate, 1_000.0, 2.0));
            dynamics.set_times(0.005, 0.1, rate);
            let mut gain = 0.0;
            for n in 0..24_000 {
                let x = tone(amplitude, hz, n);
                gain = dynamics.process([x, x], [true, true], -30.0, -10.0);
            }
            gain
        };
        assert!((run(0.5, 1_000.0) + 10.0).abs() < 0.5, "loud in the band: the whole range");
        assert!(run(0.005, 1_000.0).abs() < 0.01, "quiet: nothing");
        assert!(run(0.5, 100.0) > -2.0, "loud but far outside the band: little");
    }

    #[test]
    fn silence_brings_it_back_to_rest() {
        let mut dynamics = BandDynamics::new();
        dynamics.set_detector(SvfCoefficients::bandpass(48_000.0, 1_000.0, 1.0));
        for n in 0..4_800 {
            let x = tone(1.0, 1_000.0, n);
            dynamics.process([x, 0.0], [true, false], -20.0, -6.0);
        }
        assert!(dynamics.gain_db() < -5.0);
        for _ in 0..96_000 {
            dynamics.process([0.0, 0.0], [true, true], -20.0, -6.0);
        }
        assert!(dynamics.gain_db().abs() < 1e-6, "{}", dynamics.gain_db());
        dynamics.reset();
        assert_eq!(dynamics.level_db(), FLOOR_DB);
    }

    /// The automatic threshold sits over the band's own averaged level: a tone that rises out of
    /// silence moves the band at first, and once the average has caught up with it, a steady tone
    /// moves it no more; silence moves nothing (#1746).
    #[test]
    fn the_automatic_threshold_follows_the_bands_own_level() {
        let mut dynamics = BandDynamics::new();
        dynamics.set_detector(SvfCoefficients::bandpass(48_000.0, 1_000.0, 2.0));
        dynamics.set_times(0.002, 0.05, 48_000.0);
        dynamics.set_auto(true, None);
        for _ in 0..4_800 {
            assert_eq!(dynamics.process([0.0, 0.0], [true, true], 0.0, -10.0), 0.0, "silence moves nothing");
        }
        let mut early = 0.0f64;
        for n in 0..4_800 {
            early = early.min(dynamics.process([tone(0.5, 1_000.0, n); 2], [true, true], 0.0, -10.0));
        }
        assert!(early < -8.0, "the onset is far over the band's average: {early}");
        let mut late = 0.0;
        for n in 4_800..480_000 {
            late = dynamics.process([tone(0.5, 1_000.0, n); 2], [true, true], 0.0, -10.0);
        }
        // Ten seconds of the same tone: the threshold sits at its RMS level, 3 dB under its
        // peaks, so it is turned down by a quarter of the range, far less than at its onset.
        assert!(late < -0.5 && late > -3.0, "a steady tone is turned down a little: {late}");
        let threshold = dynamics.auto_threshold_db();
        assert!((threshold - (-6.0 + AUTO_OFFSET_DB)).abs() < 1.0, "a −6 dB tone's RMS level: {threshold}");
    }

    /// The automatic times follow the band's frequency, and the release stretches while the band
    /// stays over its threshold (#1746).
    #[test]
    fn the_automatic_times_follow_the_frequency_and_the_sustain() {
        let (attack, release) = auto_times(1_000.0, 0.0);
        assert!((attack - 0.002).abs() < 1e-9 && (release - 0.03).abs() < 1e-9, "{attack} {release}");
        assert_eq!(auto_times(10.0, 0.0).0, AUTO_ATTACK.1, "a low band's attack is held");
        assert_eq!(auto_times(20_000.0, 0.0).0, AUTO_ATTACK.0, "a high band's too");
        assert!((auto_times(1_000.0, 1.0).1 - 0.12).abs() < 1e-9, "sustained, four times as long");
        // A burst lets go faster than the same level held for a while.
        let release_after = |held: usize| {
            let mut dynamics = BandDynamics::new();
            dynamics.set_detector(SvfCoefficients::bandpass(48_000.0, 1_000.0, 2.0));
            dynamics.set_auto(false, Some(1_000.0));
            for n in 0..held {
                dynamics.process([tone(0.5, 1_000.0, n); 2], [true, true], -30.0, -10.0);
            }
            (0..4_800).take_while(|_| dynamics.process([0.0; 2], [true, true], -30.0, -10.0) < -1.0).count()
        };
        let (short, long) = (release_after(960), release_after(96_000));
        assert!(short < long, "a 20 ms burst lets go in {short} frames, two seconds held in {long}");
    }

    /// The identity stage of a single-filter detector is cleared while it is bypassed, so
    /// returning to a free detector starts its low-pass from silence instead of stale state.
    #[test]
    fn returning_to_a_free_detector_starts_with_a_clear_second_stage() {
        let free =
            (SvfCoefficients::highpass(48_000.0, 4_000.0, 0.707), SvfCoefficients::lowpass(48_000.0, 9_000.0, 0.707));
        let band = SvfCoefficients::bandpass(48_000.0, 1_000.0, 2.0);
        let mut dynamics = BandDynamics::new();
        dynamics.set_detectors(free.0, free.1);
        for n in 0..1_000 {
            dynamics.process([tone(0.5, 6_000.0, n); 2], [true, true], -30.0, -10.0);
        }
        dynamics.set_detector(band);
        for n in 0..1_000 {
            dynamics.process([tone(0.5, 1_000.0, n); 2], [true, true], -30.0, -10.0);
        }
        dynamics.set_detectors(free.0, free.1);
        assert_eq!(dynamics.detectors[0][1], Svf::new(free.1));
        assert_eq!(dynamics.detectors[1][1], Svf::new(free.1));
    }

    /// A free detector hears its own range: a high pass then a low pass (#1746).
    #[test]
    fn a_free_detector_hears_its_own_range() {
        let run = |hz: f64| {
            let mut dynamics = BandDynamics::new();
            dynamics.set_detectors(
                SvfCoefficients::highpass(48_000.0, 4_000.0, 0.707),
                SvfCoefficients::lowpass(48_000.0, 9_000.0, 0.707),
            );
            let mut gain = 0.0;
            for n in 0..24_000 {
                gain = dynamics.process([tone(0.5, hz, n); 2], [true, true], -30.0, -10.0);
            }
            gain
        };
        assert!(run(6_000.0) < -9.5, "inside the range: the whole range");
        assert!(run(500.0) > -1.0, "under it: little");
    }
}
