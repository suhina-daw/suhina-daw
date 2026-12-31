// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bus Compressor: a stereo-linked, feed-forward bus compressor with stepped Ratio, Attack and
//! Release controls, an Auto release made of a fast and a slow stage, a Range limit on the gain
//! reduction, Makeup gain, a switchable soft clip at the output and a selectable 2x oversampling
//! of the whole path.
//!
//! The detector reads the louder channel's rectified amplitude (a peak detector, so a steady sine
//! of any frequency reads its peak level and a single impulse reads its sample at once). Its
//! static gain curve depends on Ratio and on Attack: slower Attack settings let the 1 kHz ripple
//! through, so the steady curve is lower and softer, as measured on the reference device. The
//! gain reduction is smoothed in decibels with the Attack and Release times; the attack step is
//! limited by a slew ceiling proportional to Range, which rounds a single sample (an impulse) and
//! slows the fastest attack at a lower Range, as measured. Release A is a weighted sum of a fast
//! (42 ms) and a slow (5 s) follower,
//! so a burst loses a little reduction quickly and the rest slowly. Range is a smooth limit on the
//! reduction before the smoothing.
//! The side-chain can read a key instead of the device's own input, apply a gain and a six-type
//! EQ to the detector signal whose dry/wet equal-power blend joins the key with the own input,
//! and Listen plays that detector signal. Soft clip is the measured fixed waveshaper with a
//! quadratic knee from -2 dB to a -0.5 dB ceiling; oversampling runs the whole device at twice the
//! rate with a half-band FIR pair.
//!
//! The device models the observed controls and measured responses recorded in Suhina's device
//! notes; the DSP is written from scratch and its fitted tables come from those measurements.
//! The spec is `docs/spec/bus-compressor.md`.

mod panel;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, ParamBank, ParamInfo, ProcessContext, Role,
    Scale, Unit, check_sample_rate,
};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::{Biquad, Coefficients, Smoother, StereoOversampler2x};

pub use panel::layout;

/// Ramp for continuous parameter changes.
pub const RAMP_SECONDS: f64 = 0.02;
/// One-pole smoothing of the rectified detector signal, seconds. It averages the very shortest
/// peaks (a few microseconds), which trims the crest of noise without moving steady tones.
pub const DETECTOR_SECONDS: f64 = 0.000_008;
/// Fixed release time constants in seconds, by Release choice (0.1, 0.2, 0.4, 0.6, 0.8, 1.2 s).
pub const RELEASE_SECONDS: [f64; 6] = [0.080, 0.117, 0.160, 0.225, 0.302, 0.413];
/// Auto release: the fast stage, the slow stage and the fraction of the reduction that is fast.
pub const AUTO_FAST_SECONDS: f64 = 0.042;
pub const AUTO_SLOW_SECONDS: f64 = 5.0;
pub const AUTO_FAST_WEIGHT: f64 = 0.15;
/// Attack time constants in milliseconds at the reference level (14 dB above threshold), by
/// Attack choice. Fitted to the measured attack times and impulse responses (see the spec).
pub const ATTACK_SECONDS_MS: [f64; 7] =
    [0.148_791_8, 0.228_537_19, 0.436_965_1, 0.995_119_9, 2.634_345_5, 6.837_554_8, 17.917_37];
/// How the attack time changes with the detector level above the threshold: `base + rise *
/// exp(-(level - center) / span)` with `level` in dB above the threshold. A small reduction above
/// the threshold attacks slower than a deep one.
const ATTACK_LEVEL_BASE: f64 = 0.885_492_1;
const ATTACK_LEVEL_RISE: f64 = 0.128_237_86;
const ATTACK_LEVEL_SPAN: f64 = 3.419_710_9;
const ATTACK_LEVEL_CENTER: f64 = 13.992_048;
/// Attack time factor by Ratio choice: 2:1 attacks slower and 10:1 faster than 4:1.
const RATIO_ATTACK_FACTOR: [f64; 3] = [1.754_583, 1.0, 0.475_960_02];
/// Largest attack step in decibels at 44.1 kHz for Range at 70 dB, scaled by the sample period and
/// by Range / 70. It rounds off a single hot sample (the measured impulse response) and keeps the
/// measured attack slower at a smaller Range.
const ATTACK_STEP_CAP_DB: f64 = 0.808_238_56;
/// Soft clip knee: linear up to -2 dB, quadratic knee to the -0.5 dB ceiling.
const SOFT_CLIP_START_DB: f64 = -2.0;
const SOFT_CLIP_CEILING_DB: f64 = -0.5;
const SOFT_CLIP_KNEE_DB: f64 = 3.0;
/// Smooth limit of Range: a 1 dB knee.
const RANGE_KNEE_DB: f64 = 1.0;
/// Side-chain Gain at or below this is silence.
const SIDECHAIN_SILENCE_DB: f64 = -70.0;
/// Meter ballistics: the panel's reduction needle falls with this time constant.
const METER_FALL_SECONDS: f64 = 0.12;
/// Clip indicator time lit, and the level it falls below to turn off.
const CLIP_HOLD_SECONDS: f64 = 0.30;
const CLIP_OFF_LEVEL: f64 = 0.02;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const THRESHOLD: usize = 0;
    pub const RATIO: usize = 1;
    pub const ATTACK: usize = 2;
    pub const RELEASE: usize = 3;
    pub const RANGE: usize = 4;
    pub const MAKEUP: usize = 5;
    pub const SOFT_CLIP: usize = 6;
    pub const MIX: usize = 7;
    pub const OVERSAMPLE: usize = 8;
    pub const SIDECHAIN_GAIN: usize = 9;
    pub const SIDECHAIN_MIX: usize = 10;
    pub const SIDECHAIN_LISTEN: usize = 11;
    pub const SIDECHAIN_EQ: usize = 12;
    pub const SIDECHAIN_EQ_TYPE: usize = 13;
    pub const SIDECHAIN_EQ_FREQ: usize = 14;
    pub const SIDECHAIN_EQ_Q: usize = 15;
    pub const SIDECHAIN_EQ_GAIN: usize = 16;
    pub(crate) const COUNT: usize = 17;
}

/// The choices of the stepped controls and the side-chain EQ type.
pub const RATIO_LABELS: [&str; 3] = ["2", "4", "10"];
pub const ATTACK_LABELS: [&str; 7] = ["0.01", "0.1", "0.3", "1", "3", "10", "30"];
pub const RELEASE_LABELS: [&str; 7] = ["0.1", "0.2", "0.4", "0.6", "0.8", "1.2", "A"];
pub const EQ_TYPE_LABELS: [&str; 6] = ["Low Shelf", "Bell", "High Shelf", "Low pass", "Peak", "High pass"];

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::continuous("threshold", "Threshold", (-40.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::choice("ratio", "Ratio", &RATIO_LABELS, 1),
    ParamInfo::choice("attack", "Attack", &ATTACK_LABELS, 3),
    ParamInfo::choice("release", "Release", &RELEASE_LABELS, 3),
    ParamInfo::continuous("range", "Range", (0.0, 70.0), 70.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("makeup", "Makeup", (0.0, 20.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::toggle("softClip", "Soft Clip", false),
    ParamInfo::continuous("mix", "Dry/Wet", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("oversample", "Oversampling", false).not_automatable(),
    ParamInfo::continuous(
        "sidechainGain",
        "Side-chain Gain",
        (SIDECHAIN_SILENCE_DB, 24.0),
        0.0,
        Unit::Decibels,
        Scale::Linear,
    ),
    ParamInfo::continuous("sidechainMix", "S/C Mix", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("sidechainListen", "Listen", false),
    ParamInfo::toggle("sidechainEQ", "S/C EQ", false),
    ParamInfo::choice("sidechainEQType", "S/C EQ Type", &EQ_TYPE_LABELS, 5),
    ParamInfo::continuous(
        "sidechainEQFrequency",
        "S/C EQ Frequency",
        (30.0, 15_000.0),
        200.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::continuous(
        "sidechainEQQ",
        "S/C EQ Q",
        (0.1, 12.0),
        std::f64::consts::FRAC_1_SQRT_2,
        Unit::None,
        Scale::Logarithmic,
    ),
    ParamInfo::continuous("sidechainEQGain", "S/C EQ Gain", (-15.0, 15.0), 0.0, Unit::Decibels, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("bus-compressor", "Bus Compressor", Role::Effect, &PARAMS);

/// What the device hands its panel after each block (`Device::readouts`).
pub mod readout {
    /// Gain reduction in dB, zero or positive, with the needle's falling ballistics.
    pub const REDUCTION: usize = 0;
    /// 1 while the clip indicator is lit (the signal passed 0 dBFS before the soft clip), else 0.
    pub const CLIP: usize = 1;
}

/// One effective static curve: a sum of at most two soft-plus ramps in decibels above the
/// threshold. `knee` is shared; `second == 0.0` leaves out the second ramp.
#[derive(Clone, Copy, Debug)]
struct Curve {
    first: f64,
    first_offset: f64,
    second: f64,
    second_offset: f64,
    knee: f64,
}

impl Curve {
    #[inline]
    fn gain_reduction(&self, above_db: f64) -> f64 {
        let k = self.knee;
        let first = soft_plus((above_db - self.first_offset) / k);
        let mut out = self.first * k * first;
        if self.second > 0.0 {
            out += self.second * k * soft_plus((above_db - self.second_offset) / k);
        }
        out.max(0.0)
    }
}

/// `ln(1 + exp(z))`, stable at both infinities.
#[inline]
fn soft_plus(z: f64) -> f64 {
    if z > 40.0 {
        z
    } else if z < -40.0 {
        0.0
    } else if z > 0.0 {
        z + (-z).exp().ln_1p()
    } else {
        z.exp().ln_1p()
    }
}

/// The measured effective static curves of the three ratios at the seven Attack settings: the
/// entries at Attack 0.01 ms are the base curves; the ratio 4 entries at the other six Attack
/// settings were fitted to the measured staircase and ramp curves; the ratio 10 entry at 10 ms
/// was measured, and its other Attack entries and the ratio 2 entries at other Attack settings
/// are the base curves with the ratio 4 level affine transform applied (rounded marks in the
/// spec). Pressure to one table keeps parameter changes allocation-free.
const CURVES: [[Curve; 7]; 3] = [
    [
        Curve {
            first: 0.390_589,
            first_offset: -6.251_025,
            second: 0.299_889,
            second_offset: 11.910_493,
            knee: 5.104_468,
        },
        Curve {
            first: 0.345_383,
            first_offset: -7.256_447,
            second: 0.306_284,
            second_offset: 8.968_077,
            knee: 4.929_587,
        },
        Curve {
            first: 0.354_658,
            first_offset: -7.065_953,
            second: 0.296_920,
            second_offset: 9.338_280,
            knee: 4.948_989,
        },
        Curve {
            first: 0.367_044,
            first_offset: -6.904_844,
            second: 0.282_320,
            second_offset: 10.111_928,
            knee: 4.932_397,
        },
        Curve {
            first: 0.368_203,
            first_offset: -7.253_327,
            second: 0.270_787,
            second_offset: 11.427_822,
            knee: 4.740_327,
        },
        Curve {
            first: 0.364_456,
            first_offset: -8.086_315,
            second: 0.349_253,
            second_offset: 17.295_075,
            knee: 4.327_833,
        },
        Curve {
            first: 0.290_490,
            first_offset: -10.891_100,
            second: 0.268_971,
            second_offset: 15.256_388,
            knee: 3.093_779,
        },
    ],
    [
        Curve {
            first: 0.699_475,
            first_offset: 3.953_497,
            second: 0.091_348,
            second_offset: 17.042_955,
            knee: 0.707_229,
        },
        Curve {
            first: 0.674_572,
            first_offset: 3.757_674,
            second: 0.083_086,
            second_offset: 13.325_085,
            knee: 0.355_704,
        },
        Curve {
            first: 0.669_422,
            first_offset: 3.706_277,
            second: 0.087_492,
            second_offset: 13.305_358,
            knee: 0.350_790,
        },
        Curve {
            first: 0.656_912,
            first_offset: 3.616_733,
            second: 0.096_609,
            second_offset: 13.269_613,
            knee: 0.348_237,
        },
        Curve {
            first: 0.625_369,
            first_offset: 3.478_123,
            second: 0.116_143,
            second_offset: 13.183_191,
            knee: 0.354_909,
        },
        Curve {
            first: 0.644_724,
            first_offset: 4.197_705,
            second: 0.161_572,
            second_offset: 20.377_334,
            knee: 1.516_519,
        },
        Curve {
            first: 0.469_088,
            first_offset: 3.385_579,
            second: 0.193_550,
            second_offset: 13.792_985,
            knee: 1.050_848,
        },
    ],
    [
        Curve {
            first: 0.897_962,
            first_offset: 7.524_427,
            second: 0.012_707,
            second_offset: 16.286_604,
            knee: 0.350_136,
        },
        Curve {
            first: 0.842_256,
            first_offset: 7.558_192,
            second: 0.044_618,
            second_offset: 4.711_563,
            knee: 0.221_733,
        },
        Curve {
            first: 0.840_666,
            first_offset: 7.587_176,
            second: 0.045_194,
            second_offset: 4.269_048,
            knee: 0.232_264,
        },
        Curve {
            first: 0.837_352,
            first_offset: 7.648_627,
            second: 0.044_574,
            second_offset: 3.656_674,
            knee: 0.256_669,
        },
        Curve {
            first: 0.835_067,
            first_offset: 7.775_600,
            second: 0.033_881,
            second_offset: 2.761_599,
            knee: 0.321_377,
        },
        Curve {
            first: 0.850_519,
            first_offset: 7.461_397,
            second: 0.033_064,
            second_offset: 16.134_073,
            knee: 0.431_038,
        },
        Curve {
            first: 0.674_964,
            first_offset: 8.360_653,
            second: 0.110_579,
            second_offset: 12.240_939,
            knee: 0.122_044,
        },
    ],
];

/// Effective attack time constant in seconds at `level_above_db` above the threshold.
fn attack_seconds(attack: usize, ratio: usize, level_above_db: f64) -> f64 {
    let base = ATTACK_SECONDS_MS.get(attack).copied().unwrap_or(ATTACK_SECONDS_MS[3]) / 1000.0;
    let level = level_above_db.clamp(0.0, 60.0);
    let factor = ATTACK_LEVEL_BASE + ATTACK_LEVEL_RISE * (-(level - ATTACK_LEVEL_CENTER) / ATTACK_LEVEL_SPAN).exp();
    let ratio_factor = RATIO_ATTACK_FACTOR.get(ratio).copied().unwrap_or(1.0);
    (base * factor * ratio_factor).max(1e-7)
}

/// The soft clip curve: linear to -2 dB, quadratic knee to a -0.5 dB ceiling.
#[inline]
fn soft_clip(x: f64) -> f64 {
    let u = x.abs();
    let start = 10.0f64.powf(SOFT_CLIP_START_DB / 20.0);
    if u <= start {
        return x;
    }
    let ceiling = 10.0f64.powf(SOFT_CLIP_CEILING_DB / 20.0);
    let level = 20.0 * u.log10();
    let knee_end = SOFT_CLIP_CEILING_DB + SOFT_CLIP_KNEE_DB * 0.5;
    let out = if level >= knee_end {
        ceiling
    } else {
        let into = level - SOFT_CLIP_START_DB;
        let reduction = into * into / (2.0 * SOFT_CLIP_KNEE_DB);
        10.0f64.powf((level - reduction) / 20.0)
    };
    out.copysign(x)
}

/// The smoothly limited gain reduction for a Range in dB.
#[inline]
fn limit_by_range(target: f64, range: f64) -> f64 {
    let d = (range - target) / RANGE_KNEE_DB;
    let limited = range - RANGE_KNEE_DB * soft_plus(d);
    if limited > 0.0 { limited } else { 0.0 }
}

/// A linear gain from a dB value, zero at or below the side-chain floor.
fn sidechain_gain(db: f64) -> f32 {
    if db <= SIDECHAIN_SILENCE_DB { 0.0 } else { 10.0f32.powf(db as f32 / 20.0) }
}

/// The smoothed control values of one processed frame.
#[derive(Clone, Copy)]
struct Controls {
    threshold: f64,
    range: f64,
    makeup: f64,
    mix: f64,
    sidechain_gain: f64,
    sidechain_mix: f64,
    eq_frequency: f64,
    eq_q: f64,
    eq_gain: f64,
}

#[inline]
fn finite_input(sample: f32) -> f64 {
    if sample.is_finite() { f64::from(sample) } else { 0.0 }
}

#[inline]
fn finite_output(value: f64) -> f32 {
    if value.is_finite() { value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32 } else { 0.0 }
}

pub struct BusCompressor {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    threshold: Smoother,
    range: Smoother,
    makeup: Smoother,
    mix: Smoother,
    sidechain_gain: Smoother,
    sidechain_mix: Smoother,
    eq_frequency: Smoother,
    eq_q: Smoother,
    eq_gain: Smoother,
    /// Fixed release follower state, or the fast and slow states of Auto release.
    reduction: f64,
    reduction_fast: f64,
    reduction_slow: f64,
    last_reduction: f64,
    /// Release smoothing coefficients for the active rate.
    release_alpha: f64,
    auto_fast_alpha: f64,
    auto_slow_alpha: f64,
    detector_env: f64,
    detector_coeff: f64,
    sidechain_eq: [Biquad; 2],
    /// The side-chain EQ settings its coefficients were last designed for.
    eq_key: [f64; 5],
    eq_fitted: bool,
    oversampler: StereoOversampler2x,
    /// Interpolates an external key at the same high-rate times as the input, keeping the blend
    /// and Listened key aligned with the wet path.
    key_oversampler: StereoOversampler2x,
    /// Delayed dry signal for Dry/Wet when oversampling adds latency.
    dry_delay: [[f32; StereoOversampler2x::LATENCY as usize]; 2],
    dry_at: usize,
    /// Meter and clip readout states.
    meter_reduction: f64,
    meter_fall: f64,
    clip_hold: f64,
    clip_fall: f64,
    clip_hit: bool,
    readouts: [f32; MAX_READOUTS],
}

impl Default for BusCompressor {
    fn default() -> Self {
        Self::new()
    }
}

impl BusCompressor {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// The same, made for `sample_rate` (ADR 0004 › Amendment: a device is made at its rate).
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    /// Everything for `sample_rate`, which has been checked. Allocates nothing: every buffer is
    /// inline.
    fn at(sample_rate: f64) -> Self {
        let mut compressor = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            threshold: Smoother::new(0.0, 1),
            range: Smoother::new(70.0, 1),
            makeup: Smoother::new(1.0, 1),
            mix: Smoother::new(1.0, 1),
            sidechain_gain: Smoother::new(1.0, 1),
            sidechain_mix: Smoother::new(1.0, 1),
            eq_frequency: Smoother::new(200.0, 1),
            eq_q: Smoother::new(std::f64::consts::FRAC_1_SQRT_2 as f32, 1),
            eq_gain: Smoother::new(0.0, 1),
            reduction: 0.0,
            reduction_fast: 0.0,
            reduction_slow: 0.0,
            last_reduction: 0.0,
            release_alpha: 0.0,
            auto_fast_alpha: 0.0,
            auto_slow_alpha: 0.0,
            detector_env: 0.0,
            detector_coeff: 0.0,
            sidechain_eq: [Biquad::default(); 2],
            eq_key: [0.0; 5],
            eq_fitted: false,
            oversampler: StereoOversampler2x::new(),
            key_oversampler: StereoOversampler2x::new(),
            dry_delay: [[0.0; StereoOversampler2x::LATENCY as usize]; 2],
            dry_at: 0,
            meter_reduction: 0.0,
            meter_fall: 0.0,
            clip_hold: 0.0,
            clip_fall: 0.0,
            clip_hit: false,
            readouts: idle_readouts(),
        };
        compressor.rebuild();
        compressor
    }

    /// The current effective sample rate (doubled while Oversampling is on).
    fn active_rate(&self) -> f64 {
        if self.params.on(param::OVERSAMPLE) { self.sample_rate * 2.0 } else { self.sample_rate }
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn choice(&self, index: usize, count: usize) -> usize {
        let v = self.value(index).round();
        if v.is_finite() && v >= 0.0 && (v as usize) < count { v as usize } else { 0 }
    }

    fn targets(&self) -> [f32; 9] {
        [
            self.value(param::THRESHOLD) as f32,
            self.value(param::RANGE) as f32,
            db_to_gain_f64(self.value(param::MAKEUP)) as f32,
            self.value(param::MIX) as f32,
            sidechain_gain(self.value(param::SIDECHAIN_GAIN)),
            self.value(param::SIDECHAIN_MIX) as f32,
            self.value(param::SIDECHAIN_EQ_FREQ) as f32,
            self.value(param::SIDECHAIN_EQ_Q) as f32,
            self.value(param::SIDECHAIN_EQ_GAIN) as f32,
        ]
    }

    fn smoothers(&mut self) -> [&mut Smoother; 9] {
        [
            &mut self.threshold,
            &mut self.range,
            &mut self.makeup,
            &mut self.mix,
            &mut self.sidechain_gain,
            &mut self.sidechain_mix,
            &mut self.eq_frequency,
            &mut self.eq_q,
            &mut self.eq_gain,
        ]
    }

    fn tune_dynamics(&mut self) {
        let rate = self.active_rate();
        let release = self.choice(param::RELEASE, 7);
        let fixed_tau = RELEASE_SECONDS.get(release).copied().unwrap_or(RELEASE_SECONDS[0]);
        let alpha = |seconds: f64| {
            if seconds > 0.0 { 1.0 - (-1.0 / (seconds * rate)).exp() } else { 1.0 }
        };
        self.release_alpha = alpha(fixed_tau);
        self.auto_fast_alpha = alpha(AUTO_FAST_SECONDS);
        self.auto_slow_alpha = alpha(AUTO_SLOW_SECONDS);
        self.detector_coeff = (-1.0 / (DETECTOR_SECONDS * rate)).exp();
    }

    /// Gives the side-chain filters coefficients for the smoothed EQ controls and active rate,
    /// keeping their state, so a parameter glide retunes without a click. Does nothing when the
    /// coefficients are already current.
    fn tune_eq(&mut self, controls: Controls) {
        let kind = self.choice(param::SIDECHAIN_EQ_TYPE, 6);
        let rate = self.active_rate();
        let key = [kind as f64, rate, controls.eq_frequency, controls.eq_q, controls.eq_gain];
        if self.eq_fitted && self.eq_key == key {
            return;
        }
        let (frequency, q, gain) = (controls.eq_frequency, controls.eq_q, controls.eq_gain);
        let coefficients = match kind {
            0 => Coefficients::low_shelf(rate, frequency, q, gain),
            1 | 4 => Coefficients::peak(rate, frequency, q, gain),
            2 => Coefficients::high_shelf(rate, frequency, q, gain),
            3 => Coefficients::lowpass(rate, frequency, q),
            _ => Coefficients::highpass(rate, frequency, q),
        };
        for filter in &mut self.sidechain_eq {
            filter.set(coefficients);
        }
        self.eq_key = key;
        self.eq_fitted = true;
    }

    /// Ranges, smoothers and all rate-dependent coefficients at their current parameters, every
    /// state cleared. Never allocates.
    fn rebuild(&mut self) {
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, self.sample_rate);
        let targets = self.targets();
        for (smoother, target) in self.smoothers().into_iter().zip(targets) {
            smoother.set_ramp(ramp);
            smoother.reset(target);
        }
        self.reduction = 0.0;
        self.reduction_fast = 0.0;
        self.reduction_slow = 0.0;
        self.last_reduction = 0.0;
        self.detector_env = 0.0;
        self.tune_dynamics();
        self.sidechain_eq = [Biquad::default(); 2];
        self.eq_fitted = false;
        self.oversampler.reset();
        self.key_oversampler.reset();
        self.dry_delay = [[0.0; StereoOversampler2x::LATENCY as usize]; 2];
        self.dry_at = 0;
        let base = self.sample_rate;
        self.meter_fall = (-1.0 / (METER_FALL_SECONDS * base)).exp();
        self.clip_fall = CLIP_OFF_LEVEL.powf(1.0 / (CLIP_HOLD_SECONDS * base));
        self.meter_reduction = 0.0;
        self.clip_hold = 0.0;
        self.clip_hit = false;
        self.readouts = idle_readouts();
    }

    /// The gain reduction the device applied to the last frame, in decibels (zero or positive).
    pub fn gain_reduction_db(&self) -> f64 {
        self.last_reduction
    }

    /// Processes one stereo frame at the active rate: detector, dynamics and wet path before
    /// Dry/Wet. Returns the wet sample (or the side-chain signal while Listen is on).
    #[inline]
    fn process_core(&mut self, input: [f64; 2], key: Option<[f64; 2]>, controls: Controls) -> [f64; 2] {
        let eq_on = self.params.on(param::SIDECHAIN_EQ);
        let listen = self.params.on(param::SIDECHAIN_LISTEN);
        // Detector source: the device's own input, or an equal-power blend with the key.
        let Controls { threshold, range, makeup, sidechain_gain: sc_gain, sidechain_mix: sc_mix, .. } = controls;
        let source = match key {
            Some(key) if sc_mix >= 1.0 => [key[0] * sc_gain, key[1] * sc_gain],
            Some(key) if sc_mix > 0.0 => {
                let own = (1.0 - sc_mix).sqrt();
                let ext = sc_mix.sqrt() * sc_gain;
                [input[0] * own + key[0] * ext, input[1] * own + key[1] * ext]
            }
            Some(_) | None => input,
        };
        let source = if eq_on {
            self.tune_eq(controls);
            [self.sidechain_eq[0].process(source[0]), self.sidechain_eq[1].process(source[1])]
        } else {
            source
        };

        // Detector: the louder channel's rectified sample, smoothed by a very short one-pole
        // (a few microseconds) and scaled from a sine's mean rectified value to its peak.
        let rectified = source[0].abs().max(source[1].abs());
        let rectified = if rectified.is_finite() { rectified } else { 0.0 };
        self.detector_env = rectified + (self.detector_env - rectified) * self.detector_coeff;
        if !self.detector_env.is_finite() {
            self.detector_env = 0.0;
        }
        let detected = self.detector_env * std::f64::consts::FRAC_PI_2;
        let level_db = if detected > 1e-12 { 20.0 * detected.log10() } else { -240.0 };
        let level_above = level_db - threshold;

        let ratio = self.choice(param::RATIO, 3);
        let attack = self.choice(param::ATTACK, 7);
        let release = self.choice(param::RELEASE, 7);
        let auto_release = release == 6;
        let curve_index = if auto_release { 0 } else { attack };
        let curve = CURVES.get(ratio).and_then(|row| row.get(curve_index)).copied().unwrap_or(CURVES[1][3]);
        let target = limit_by_range(curve.gain_reduction(level_above), range);

        // Attack and release smoothing in decibels of reduction. The attack step is scaled by
        // Range / 70 and capped by a slew ceiling, so a single hot sample cannot move the gain
        // by more than the measured amount and a low Range attacks more slowly.
        let rate = self.active_rate();
        let range_scale = (range / 70.0).clamp(0.0, 1.0);
        let tau = attack_seconds(attack, ratio, level_above);
        let attack_alpha = (1.0 - (-1.0 / (tau * rate)).exp()) * range_scale;
        let step_cap = ATTACK_STEP_CAP_DB * (44_100.0 / rate) * range_scale;
        let attack_step = |gap: f64| -> f64 {
            let step = gap * attack_alpha;
            if step > step_cap { step_cap } else { step }
        };
        if auto_release {
            if target > self.reduction_fast {
                self.reduction_fast += attack_step(target - self.reduction_fast);
            } else {
                self.reduction_fast -= self.reduction_fast * self.auto_fast_alpha;
            }
            if target > self.reduction_slow {
                self.reduction_slow += attack_step(target - self.reduction_slow);
            } else {
                self.reduction_slow -= self.reduction_slow * self.auto_slow_alpha;
            }
            self.reduction_fast = self.reduction_fast.clamp(0.0, 120.0);
            self.reduction_slow = self.reduction_slow.clamp(0.0, 120.0);
            if self.reduction_fast < 1e-12 {
                self.reduction_fast = 0.0;
            }
            if self.reduction_slow < 1e-12 {
                self.reduction_slow = 0.0;
            }
            self.last_reduction =
                AUTO_FAST_WEIGHT * self.reduction_fast + (1.0 - AUTO_FAST_WEIGHT) * self.reduction_slow;
        } else {
            if target > self.reduction {
                self.reduction += attack_step(target - self.reduction);
            } else {
                // Release discharges toward zero: when the gain computer's target is not zero
                // (Ratio 2's wide knee), the attack catches the reduction at the target again.
                self.reduction -= self.reduction * self.release_alpha;
            }
            self.reduction = self.reduction.clamp(0.0, 120.0);
            if self.reduction < 1e-12 {
                self.reduction = 0.0;
            }
            self.last_reduction = self.reduction;
        }
        if !self.last_reduction.is_finite() {
            self.last_reduction = 0.0;
        }
        if listen {
            return source;
        }

        let gain =
            if self.last_reduction > 0.0 { (-self.last_reduction * std::f64::consts::LN_10 / 20.0).exp() } else { 1.0 };
        let scale = gain * makeup;
        let mut wet = [input[0] * scale, input[1] * scale];
        let peak = wet[0].abs().max(wet[1].abs());
        if peak > 1.0 {
            self.clip_hit = true;
        }
        if self.params.on(param::SOFT_CLIP) {
            wet[0] = soft_clip(wet[0]);
            wet[1] = soft_clip(wet[1]);
        }
        [if wet[0].is_finite() { wet[0] } else { 0.0 }, if wet[1].is_finite() { wet[1] } else { 0.0 }]
    }

    fn run(&mut self, buffer: &mut [f32], key: Option<&[f32]>) {
        let frames = buffer.len() / 2;
        if frames == 0 {
            return;
        }
        let oversample = self.params.on(param::OVERSAMPLE);
        let listen = self.params.on(param::SIDECHAIN_LISTEN);
        let key_frames = key.map(|k| k.as_chunks::<2>().0);
        if key_frames.is_none() {
            self.key_oversampler.reset();
        }
        let frames_slice = buffer.as_chunks_mut::<2>().0;
        for (index, frame) in frames_slice.iter_mut().enumerate() {
            let input = [finite_input(frame[0]), finite_input(frame[1])];
            let key_frame = key_frames
                .map(|keys| keys.get(index).map_or([0.0, 0.0], |[l, r]| [finite_input(*l), finite_input(*r)]));
            // Smoothers advance once per base-rate frame whether or not the device oversamples,
            // so every continuous control keeps its 20 ms glide on the device's own clock.
            let controls = Controls {
                threshold: f64::from(self.threshold.next_value()),
                range: f64::from(self.range.next_value()),
                makeup: f64::from(self.makeup.next_value()),
                mix: f64::from(self.mix.next_value()),
                sidechain_gain: f64::from(self.sidechain_gain.next_value()),
                sidechain_mix: f64::from(self.sidechain_mix.next_value()),
                eq_frequency: f64::from(self.eq_frequency.next_value()),
                eq_q: f64::from(self.eq_q.next_value()),
                eq_gain: f64::from(self.eq_gain.next_value()),
            };
            let wet = if oversample {
                let input = self.oversampler.high_rate(input);
                let key = key_frame.map(|key| self.key_oversampler.high_rate(key));
                let a = self.process_core(input[0], key.map(|[key, _]| key), controls);
                let b = self.process_core(input[1], key.map(|[_, key]| key), controls);
                self.oversampler.low_rate([a, b])
            } else {
                self.process_core(input, key_frame, controls)
            };
            // The dry line runs even while Listen is on, so leaving Listen finds the delayed dry
            // signal in phase and does not replay stale audio.
            let dry = if oversample {
                let slot = self.dry_at % StereoOversampler2x::LATENCY as usize;
                let delayed = [f64::from(self.dry_delay[0][slot]), f64::from(self.dry_delay[1][slot])];
                self.dry_delay[0][slot] = input[0] as f32;
                self.dry_delay[1][slot] = input[1] as f32;
                self.dry_at = (slot + 1) % StereoOversampler2x::LATENCY as usize;
                delayed
            } else {
                input
            };
            let output = if listen {
                wet
            } else {
                let mix = controls.mix;
                [dry[0] + (wet[0] - dry[0]) * mix, dry[1] + (wet[1] - dry[1]) * mix]
            };
            frame[0] = finite_output(output[0]);
            frame[1] = finite_output(output[1]);

            // Meter and clip readouts, once per base-rate frame.
            let reduction = self.last_reduction.max(0.0);
            if reduction >= self.meter_reduction {
                self.meter_reduction = reduction;
            } else {
                self.meter_reduction = reduction + (self.meter_reduction - reduction) * self.meter_fall;
            }
            if self.clip_hit {
                self.clip_hold = 1.0;
                self.clip_hit = false;
            } else {
                self.clip_hold *= self.clip_fall;
            }
            self.readouts[readout::REDUCTION] = self.meter_reduction as f32;
            self.readouts[readout::CLIP] = if self.clip_hold > CLIP_OFF_LEVEL { 1.0 } else { 0.0 };
        }
    }
}

/// The readouts of a device that has heard nothing.
fn idle_readouts() -> [f32; MAX_READOUTS] {
    [0.0; MAX_READOUTS]
}

impl Device for BusCompressor {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        self.rebuild();
        Ok(())
    }

    fn reset(&mut self) {
        self.rebuild();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let previous = self.params.param(index);
        let previous_auto = self.choice(param::RELEASE, 7) == 6;
        let value = match index {
            param::RATIO | param::ATTACK | param::RELEASE | param::SIDECHAIN_EQ_TYPE => value.round(),
            _ => value,
        };
        let Some(value) = self.params.set(index, value) else {
            return;
        };
        if previous == Some(value) {
            return;
        }
        if matches!(
            index,
            param::THRESHOLD
                | param::RANGE
                | param::MAKEUP
                | param::MIX
                | param::SIDECHAIN_GAIN
                | param::SIDECHAIN_MIX
                | param::SIDECHAIN_EQ_FREQ
                | param::SIDECHAIN_EQ_Q
                | param::SIDECHAIN_EQ_GAIN
        ) {
            let targets = self.targets();
            for (smoother, target) in self.smoothers().into_iter().zip(targets) {
                smoother.set_target(target);
            }
        }
        if index == param::OVERSAMPLE {
            self.detector_env = 0.0;
            self.oversampler.reset();
            self.key_oversampler.reset();
            self.dry_delay = [[0.0; StereoOversampler2x::LATENCY as usize]; 2];
            self.dry_at = 0;
            self.sidechain_eq = [Biquad::default(); 2];
            self.eq_fitted = false;
            self.tune_dynamics();
        } else if index == param::RELEASE {
            let auto_now = self.choice(param::RELEASE, 7) == 6;
            match (previous_auto, auto_now) {
                (false, true) => {
                    let current = self.last_reduction.clamp(0.0, 120.0);
                    self.reduction_fast = current;
                    self.reduction_slow = current;
                    self.last_reduction = current;
                }
                (true, false) => {
                    self.reduction = self.last_reduction.clamp(0.0, 120.0);
                }
                _ => {}
            }
            self.tune_dynamics();
        } else if matches!(index, param::SIDECHAIN_EQ | param::SIDECHAIN_EQ_TYPE) {
            self.sidechain_eq = [Biquad::default(); 2];
            self.eq_fitted = false;
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        Some(self.readouts)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        self.run(buffer, None);
    }

    fn process_keyed(&mut self, _context: &ProcessContext, key: &[f32], buffer: &mut [f32]) {
        self.run(buffer, Some(key));
    }

    fn latency(&self) -> u32 {
        if self.params.on(param::OVERSAMPLE) { StereoOversampler2x::LATENCY } else { 0 }
    }
}

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;
