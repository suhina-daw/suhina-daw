// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum Enhancer: an all-in-one drum bus processor (`docs/spec/drum-enhancer.md`).
//!
//! Each side is processed on its own. In order, the input passes through Trim, an optional
//! fixed compressor, the drive stage (a fixed tone curve, a Hard-only bass lift, and one of
//! three waveshaper curves selected by Drive Type and amount), Crunch (a band-limited sine-like
//! saturation), Damp (a first-order low-pass), a transient shaper on the signal over 100 Hz
//! (a fast and a slow envelope follower drive the gain), and the low-end section: a resonant
//! branch tuned to Boom Freq, with Boom setting its height and Decay its Q, summed with the
//! direct signal (or alone while Boom Audition is on). Dry/Wet blends the trimmed input with
//! the processed side, Output scales the processed side, and the result is written out.
//!
//! The compressor, tone curve and drive curves are fitted to the measured static curves and
//! distortion of the reference device; the resonator and transient shaper are our own designs
//! that match the measured frequency, decay and burst behavior. There is no oversampling and
//! no latency, as in the reference. Every continuous control is smoothed over 20 ms and every
//! filter is retuned on a fixed frame count while its control glides, so changes while playing
//! do not click and every block size renders the same samples.

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, ParamBank, ParamInfo, ProcessContext, Role,
    Scale, Unit, check_sample_rate,
};
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::gain::{db_to_gain_f64, db_to_gain_or_silence};
use suhina_dsp::shape::Curve;
use suhina_dsp::{AttackRelease, Biquad, Coefficients, FirstOrder, FirstOrderCoefficients, Smoother};

pub mod panel;

/// Ramp for every continuous control change.
pub const RAMP_SECONDS: f64 = 0.02;
/// Frames between filter retunes while a frequency, drive or resonance control glides.
const RETUNE_FRAMES: u32 = 16;
/// State magnitude below which decaying follower and meter states are flushed to zero.
const STATE_FLOOR: f64 = 1e-30;

/// How many decibels the fixed compressor adds at low levels.
pub const COMP_MAKEUP_DB: f64 = 11.1;
/// The fixed compressor's threshold, in dBFS of a sine's peak.
const COMP_THRESHOLD_DB: f64 = -19.0;
const COMP_RATIO: f64 = 3.5;
const COMP_KNEE_DB: f64 = 7.5;
const COMP_ATTACK_SECONDS: f64 = 0.0019;
const COMP_RELEASE_SECONDS: f64 = 0.397;
const COMP_MAX_REDUCTION_DB: f64 = 120.0;
const COMP_LEVEL_FLOOR: f64 = 1e-10;

/// The fixed tone curve before Drive: three broad bells and a 20 Hz high-pass, fitted to the
/// measured small-signal response relative to 1 kHz.
const TONE_LOW: (f64, f64, f64) = (170.0, 0.284, 3.25);
const TONE_MID: (f64, f64, f64) = (628.0, 0.693, -2.74);
const TONE_HIGH: (f64, f64, f64) = (4071.0, 0.39, 3.35);
const TONE_HIGH_PASS_HZ: f64 = 19.7;

/// Hard's bass lift: a broad bell at 80 Hz whose gain grows with Drive.
const HARD_BOOST_HZ: f64 = 80.0;
const HARD_BOOST_Q: f64 = 0.8;

/// Crunch's band: a 24 dB/octave high-pass at 100 Hz and a 24 dB/octave low-pass at 8.8 kHz.
const CRUNCH_HIGH_PASS_HZ: f64 = 100.0;
const CRUNCH_LOW_PASS_HZ: f64 = 8_800.0;
const CRUNCH_MAX_GAIN: f64 = 2.68;

/// The transient shaper's split and envelope followers.
const TRANSIENT_SPLIT_HZ: f64 = 100.0;
const TRANSIENT_FAST_ATTACK_SECONDS: f64 = 0.0005;
const TRANSIENT_FAST_RELEASE_SECONDS: f64 = 0.005;
const TRANSIENT_SLOW_ATTACK_SECONDS: f64 = 0.025;
const TRANSIENT_SLOW_RELEASE_SECONDS: f64 = 1.5;
const TRANSIENT_ATTACK_GAIN_DB: f64 = 5.7;
const TRANSIENT_ATTACK_POSITIVE_DB: f64 = 2.3;
const TRANSIENT_SUSTAIN_POSITIVE_DB: f64 = 13.2;
const TRANSIENT_SUSTAIN_NEGATIVE_DB: f64 = 19.0;
const TRANSIENT_GAIN_CEILING: f64 = 12.0;
const TRANSIENT_GAIN_FLOOR: f64 = -22.0;

/// Boom's resonator: a resonant high-pass at Boom Freq followed by two low-pass sections at
/// 2.05 times the frequency. Decay sets Q from 16 to 74; Boom narrows it and raises its peak.
const BOOM_LP_RATIO: f64 = 2.05;
const BOOM_LP_Q: f64 = 0.662;
const BOOM_Q_AT_DECAY_ZERO: f64 = 16.0;
const BOOM_Q_AT_DECAY_ONE: f64 = 74.0;
/// Inverse of the two low-pass sections' magnitude at the center frequency, so the branch's
/// peak is exactly `Q × Boom³`.
const BOOM_LP_NORMALIZE: f64 = 1.123_7;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const TRIM: usize = 0;
    pub const COMP: usize = 1;
    pub const DRIVE_TYPE: usize = 2;
    pub const DRIVE: usize = 3;
    pub const CRUNCH: usize = 4;
    pub const DAMP: usize = 5;
    pub const TRANSIENTS: usize = 6;
    pub const BOOM: usize = 7;
    pub const BOOM_FREQUENCY: usize = 8;
    pub const BOOM_DECAY: usize = 9;
    pub const BOOM_AUDITION: usize = 10;
    pub const MIX: usize = 11;
    pub const OUTPUT: usize = 12;
    pub(crate) const COUNT: usize = 13;
}

/// Options of Drive Type, in [`param::DRIVE_TYPE`] order.
pub const DRIVE_TYPES: [&str; 3] = ["Soft", "Medium", "Hard"];
/// Hard's option index in [`DRIVE_TYPES`].
const HARD_TYPE: usize = 2;

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::continuous("trim", "Trim", (-70.0, 0.0), 0.0, Unit::Decibels, Scale::Gain),
    ParamInfo::toggle("comp", "Comp", false),
    ParamInfo::choice("driveType", "Drive Type", &DRIVE_TYPES, 0),
    ParamInfo::continuous("drive", "Drive", (0.0, 1.0), 0.2, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("crunch", "Crunch", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("damp", "Damp", (500.0, 20_000.0), 9_200.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("transients", "Transients", (-1.0, 1.0), 0.0, Unit::None, Scale::Linear),
    ParamInfo::continuous("boom", "Boom", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("boomFrequency", "Boom Freq", (30.0, 90.0), 50.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("boomDecay", "Boom Decay", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("boomAudition", "Boom Audition", false),
    ParamInfo::continuous("mix", "Dry/Wet", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("output", "Output", (-40.0, 3.0), 0.0, Unit::Decibels, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("drum-enhancer", "Drum Enhancer", Role::Effect, &PARAMS);

/// What the panel's meters read ([`Device::readouts`]), each 0 to 1.
pub mod readout {
    /// The Boom resonator branch's peak, mapped from -60 to +6 dBFS.
    pub const BASS: usize = 0;
    /// The output's falling peak, left and right, mapped from -60 to +6 dBFS.
    pub const OUT_LEFT: usize = 1;
    pub const OUT_RIGHT: usize = 2;
}

/// A decaying state made safe to keep: tiny, non-finite or absurd values become zero.
#[inline]
fn flush_tail(value: f64) -> f64 {
    if value.is_finite() && value.abs() >= STATE_FLOOR { value } else { 0.0 }
}

/// A linear peak as the meters' 0 to 1 over -60 to +6 dBFS.
fn meter_unit(peak: f64) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * peak.max(1e-9).log10();
    ((db + 60.0) / 66.0).clamp(0.0, 1.0) as f32
}

/// Drive's small-signal gain in decibels, before the curve's ceiling, for each Drive Type.
fn drive_small_db(kind: usize, drive: f64) -> f64 {
    let d = if drive.is_finite() { drive.clamp(0.0, 1.0) } else { 0.0 };
    match kind {
        // Four measured points, joined smoothly enough after the control's ramp.
        0 => {
            const POINTS: [(f64, f64); 4] = [(0.0, 1.99), (0.2, 3.29), (0.5, 8.91), (1.0, 11.52)];
            let mut out = POINTS[0].1;
            for pair in POINTS.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                if d >= x0 {
                    let t = ((d - x0) / (x1 - x0)).clamp(0.0, 1.0);
                    out = y0 + (y1 - y0) * t;
                }
            }
            out
        }
        1 => 1.99 + 14.97 * d,
        _ => 4.71 + 2.66 * d + 6.88 * d * d,
    }
}

/// Hard's low-frequency lift in decibels, from the measured small-signal gains at 100 Hz.
fn hard_boost_db(drive: f64) -> f64 {
    let d = if drive.is_finite() { drive.clamp(0.0, 1.0) } else { 0.0 };
    2.07 + 1.35 * d + 8.06 * d * d
}

/// The waveshaper ceiling for a Drive amount.
fn drive_ceiling(drive: f64) -> f64 {
    let d = if drive.is_finite() { drive.clamp(0.0, 1.0) } else { 0.0 };
    0.94 - 0.13 * d.sqrt()
}

/// The curve's ceiling and input gain for `kind` at `drive`.
fn drive_coeffs(kind: usize, drive: f64) -> (f64, f64) {
    let db = drive_small_db(kind, drive);
    let ceiling = drive_ceiling(drive).max(0.1);
    (ceiling, 10.0f64.powf(db / 20.0) / ceiling)
}

/// One sample through the drive curve with the given ceiling and input gain.
#[inline]
fn drive_apply(ceiling: f64, gain: f64, x: f64) -> f64 {
    ceiling * Curve::Soft.apply(gain * x)
}

/// The compressor's gain reduction in decibels (zero or positive) at `level_db`.
#[inline]
fn comp_reduction_db(level_db: f64) -> f64 {
    let over = level_db - COMP_THRESHOLD_DB;
    let slope = 1.0 - 1.0 / COMP_RATIO;
    let half = COMP_KNEE_DB / 2.0;
    if over >= half {
        (slope * over).max(0.0)
    } else if over > -half {
        (slope * (over + half) * (over + half) / (2.0 * COMP_KNEE_DB)).max(0.0)
    } else {
        0.0
    }
}

/// The transient shaper's gain in decibels for envelope difference `d` and setting `t`.
#[inline]
fn transient_gain_db(d: f64, t: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    let d = if d.is_finite() { d.clamp(-2.0, 2.0) } else { 0.0 };
    let db = if d >= 0.0 {
        let strength = t.abs().sqrt();
        strength * (TRANSIENT_ATTACK_GAIN_DB + TRANSIENT_ATTACK_POSITIVE_DB * t.max(0.0)) * (d * 0.5)
    } else {
        let amount = t.abs() * if t >= 0.0 { TRANSIENT_SUSTAIN_POSITIVE_DB } else { TRANSIENT_SUSTAIN_NEGATIVE_DB };
        let magnitude = amount * (-d * 0.5);
        if t >= 0.0 { magnitude } else { -magnitude }
    };
    db.clamp(TRANSIENT_GAIN_FLOOR, TRANSIENT_GAIN_CEILING)
}

/// Boom's resonator Q at a Decay setting: 16 at 0 %, 74 at 100 %.
fn boom_decay_q(decay: f64) -> f64 {
    let d = if decay.is_finite() { decay.clamp(0.0, 1.0) } else { 0.0 };
    BOOM_Q_AT_DECAY_ZERO * (BOOM_Q_AT_DECAY_ONE / BOOM_Q_AT_DECAY_ZERO).powf(d)
}

/// The state of one side's filters, followers and the resonator.
#[derive(Clone, Copy)]
struct Side {
    tone_high_pass: FirstOrder,
    tone_low: Biquad,
    tone_mid: Biquad,
    tone_high: Biquad,
    hard_low: Biquad,
    crunch_high: [Biquad; 2],
    crunch_low: [Biquad; 2],
    damp: FirstOrder,
    transient_low: FirstOrder,
    fast_env: f64,
    slow_env: f64,
    boom_high: Biquad,
    boom_low: [Biquad; 2],
}

impl Side {
    fn silent() -> Self {
        Self {
            tone_high_pass: FirstOrder::new(FirstOrderCoefficients::IDENTITY),
            tone_low: Biquad::default(),
            tone_mid: Biquad::default(),
            tone_high: Biquad::default(),
            hard_low: Biquad::default(),
            crunch_high: [Biquad::default(); 2],
            crunch_low: [Biquad::default(); 2],
            damp: FirstOrder::new(FirstOrderCoefficients::IDENTITY),
            transient_low: FirstOrder::new(FirstOrderCoefficients::IDENTITY),
            fast_env: 0.0,
            slow_env: 0.0,
            boom_high: Biquad::default(),
            boom_low: [Biquad::default(); 2],
        }
    }
}

/// The targets of every continuous smoother, read from the parameter bank.
#[derive(Clone, Copy)]
struct Targets {
    trim: f32,
    comp: f32,
    drive: f32,
    crunch: f32,
    transients: f32,
    damp_octave: f32,
    boom: f32,
    boom_decay: f32,
    boom_octave: f32,
    audition: f32,
    mix: f32,
    output: f32,
}

pub struct DrumEnhancer {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    sides: [Side; 2],
    trim: Smoother,
    comp_mix: Smoother,
    drive: Smoother,
    crunch: Smoother,
    transients: Smoother,
    damp_octave: Smoother,
    boom: Smoother,
    boom_decay: Smoother,
    boom_octave: Smoother,
    audition: Smoother,
    mix: Smoother,
    output: Smoother,
    fade: Smoother,
    current_type: usize,
    previous_type: usize,
    /// A Drive Type requested while a crossfade is still running; it follows that fade in turn.
    pending_type: Option<usize>,
    drive_current: (f64, f64),
    drive_previous: (f64, f64),
    damp_hz: f64,
    boom_hz: f64,
    comp_dynamics: AttackRelease,
    fast_dynamics: AttackRelease,
    slow_dynamics: AttackRelease,
    comp_reduction: [f64; 2],
    hard_settled: bool,
    damp_settled: bool,
    boom_settled: bool,
    hard_countdown: u32,
    damp_countdown: u32,
    boom_countdown: u32,
    crunch_cleared: bool,
    transient_cleared: bool,
    resonator_engaged: bool,
    meter_fall: f64,
    meter_bass: f64,
    meter_out: [f64; 2],
    readouts: [f32; MAX_READOUTS],
}

impl Default for DrumEnhancer {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumEnhancer {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// The same, made for `sample_rate` (ADR 0004 › Amendment: a device is made at its rate);
    /// fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    /// Everything for `sample_rate`, which has been checked.
    fn at(sample_rate: f64) -> Self {
        let params = ParamBank::new(&PARAMS);
        let mut device = Self {
            sample_rate,
            params,
            sides: [Side::silent(); 2],
            trim: Smoother::new(1.0, 1),
            comp_mix: Smoother::new(0.0, 1),
            drive: Smoother::new(0.2, 1),
            crunch: Smoother::new(0.0, 1),
            transients: Smoother::new(0.0, 1),
            damp_octave: Smoother::new(0.0, 1),
            boom: Smoother::new(0.0, 1),
            boom_decay: Smoother::new(1.0, 1),
            boom_octave: Smoother::new(0.0, 1),
            audition: Smoother::new(0.0, 1),
            mix: Smoother::new(1.0, 1),
            output: Smoother::new(1.0, 1),
            fade: Smoother::new(1.0, 1),
            current_type: 0,
            previous_type: 0,
            pending_type: None,
            drive_current: (0.88, 1.66),
            drive_previous: (0.88, 1.66),
            damp_hz: 9_200.0,
            boom_hz: 50.0,
            comp_dynamics: AttackRelease::default(),
            fast_dynamics: AttackRelease::default(),
            slow_dynamics: AttackRelease::default(),
            comp_reduction: [0.0; 2],
            hard_settled: true,
            damp_settled: true,
            boom_settled: true,
            hard_countdown: 0,
            damp_countdown: 0,
            boom_countdown: 0,
            crunch_cleared: true,
            transient_cleared: true,
            resonator_engaged: false,
            meter_fall: 0.0,
            meter_bass: 0.0,
            meter_out: [0.0; 2],
            readouts: [0.0; MAX_READOUTS],
        };
        device.rebuild();
        device
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn targets(&self) -> Targets {
        Targets {
            trim: db_to_gain_or_silence(self.value(param::TRIM) as f32) as f32,
            comp: self.value(param::COMP) as f32,
            drive: self.value(param::DRIVE) as f32,
            crunch: self.value(param::CRUNCH) as f32,
            transients: self.value(param::TRANSIENTS) as f32,
            damp_octave: self.value(param::DAMP).max(1.0).log2() as f32,
            boom: self.value(param::BOOM) as f32,
            boom_decay: self.value(param::BOOM_DECAY) as f32,
            boom_octave: self.value(param::BOOM_FREQUENCY).max(1.0).log2() as f32,
            audition: self.value(param::BOOM_AUDITION) as f32,
            mix: self.value(param::MIX) as f32,
            output: db_to_gain_f64(self.value(param::OUTPUT)) as f32,
        }
    }

    /// Sets every side's fixed filters from the sample rate and the current parameters.
    fn tune_fixed(&mut self) {
        let sr = self.sample_rate;
        let tone_high_pass = FirstOrderCoefficients::highpass(sr, TONE_HIGH_PASS_HZ);
        let tone_low = Coefficients::peak(sr, TONE_LOW.0, TONE_LOW.1, TONE_LOW.2);
        let tone_mid = Coefficients::peak(sr, TONE_MID.0, TONE_MID.1, TONE_MID.2);
        let tone_high = Coefficients::peak(sr, TONE_HIGH.0, TONE_HIGH.1, TONE_HIGH.2);
        let crunch_high = Coefficients::highpass(sr, CRUNCH_HIGH_PASS_HZ, BUTTERWORTH_Q);
        let crunch_low = Coefficients::lowpass(sr, CRUNCH_LOW_PASS_HZ, BUTTERWORTH_Q);
        let transient_low = FirstOrderCoefficients::lowpass(sr, TRANSIENT_SPLIT_HZ);
        for side in &mut self.sides {
            side.tone_high_pass.set(tone_high_pass);
            side.tone_low.set(tone_low);
            side.tone_mid.set(tone_mid);
            side.tone_high.set(tone_high);
            side.crunch_high = [Biquad::new(crunch_high); 2];
            side.crunch_low = [Biquad::new(crunch_low); 2];
            side.transient_low.set(transient_low);
        }
    }

    /// Starts a 20 ms crossfade from the current Drive Type to `kind`.
    fn begin_type_fade(&mut self, kind: usize) {
        self.previous_type = self.current_type;
        self.current_type = kind;
        self.fade.reset(0.0);
        self.fade.set_target(1.0);
        self.hard_settled = false;
        self.hard_countdown = 0;
    }

    /// Retunes the Hard low-frequency boost for the given Drive.
    fn tune_hard(&mut self, drive: f64) {
        let sr = self.sample_rate;
        let c = Coefficients::peak(sr, HARD_BOOST_HZ, HARD_BOOST_Q, hard_boost_db(drive));
        for side in &mut self.sides {
            side.hard_low.set(c);
        }
    }

    /// Retunes Damp's first-order low-pass from a frequency in hertz.
    fn tune_damp(&mut self, hertz: f64) {
        let c = FirstOrderCoefficients::lowpass(self.sample_rate, hertz);
        for side in &mut self.sides {
            side.damp.set(c);
        }
    }

    /// Retunes Boom's resonator from its frequency, Decay and amount.
    fn tune_boom(&mut self, hertz: f64, decay: f64, amount: f64) {
        let sr = self.sample_rate;
        let q_decay = boom_decay_q(decay);
        let q_eff = (q_decay * amount.clamp(0.0, 1.0)).clamp(0.1, 100.0);
        let high = Coefficients::highpass(sr, hertz, q_eff);
        let low = Coefficients::lowpass(sr, hertz * BOOM_LP_RATIO, BOOM_LP_Q);
        for side in &mut self.sides {
            side.boom_high.set(high);
            for section in &mut side.boom_low {
                section.set(low);
            }
        }
    }

    fn rebuild(&mut self) {
        let sr = self.sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sr);
        let targets = self.targets();
        for (smoother, target) in [
            (&mut self.trim, targets.trim),
            (&mut self.comp_mix, targets.comp),
            (&mut self.drive, targets.drive),
            (&mut self.crunch, targets.crunch),
            (&mut self.transients, targets.transients),
            (&mut self.damp_octave, targets.damp_octave),
            (&mut self.boom, targets.boom),
            (&mut self.boom_decay, targets.boom_decay),
            (&mut self.boom_octave, targets.boom_octave),
            (&mut self.audition, targets.audition),
            (&mut self.mix, targets.mix),
            (&mut self.output, targets.output),
        ] {
            smoother.set_ramp(ramp);
            smoother.reset(target);
        }
        self.fade.set_ramp(ramp);
        self.fade.reset(1.0);
        let kind = self.value(param::DRIVE_TYPE).round() as usize;
        self.current_type = kind.min(DRIVE_TYPES.len() - 1);
        self.previous_type = self.current_type;
        self.pending_type = None;
        self.sides = [Side::silent(); 2];
        self.tune_fixed();
        self.comp_dynamics = AttackRelease::new(COMP_ATTACK_SECONDS, COMP_RELEASE_SECONDS, sr);
        self.fast_dynamics = AttackRelease::new(TRANSIENT_FAST_ATTACK_SECONDS, TRANSIENT_FAST_RELEASE_SECONDS, sr);
        self.slow_dynamics = AttackRelease::new(TRANSIENT_SLOW_ATTACK_SECONDS, TRANSIENT_SLOW_RELEASE_SECONDS, sr);
        self.comp_reduction = [0.0; 2];
        self.hard_settled = true;
        self.damp_settled = true;
        self.boom_settled = true;
        self.hard_countdown = 0;
        self.damp_countdown = 0;
        self.boom_countdown = 0;
        self.crunch_cleared = true;
        self.transient_cleared = self.value(param::TRANSIENTS) == 0.0;
        self.resonator_engaged = self.value(param::BOOM) > 0.0 || self.value(param::BOOM_AUDITION) >= 0.5;
        let drive = self.value(param::DRIVE);
        let kind = self.current_type;
        self.drive_current = drive_coeffs(kind, drive);
        self.drive_previous = self.drive_current;
        self.tune_hard(drive);
        let damp = self.value(param::DAMP);
        self.damp_hz = damp;
        self.tune_damp(damp);
        let (freq, decay, amount) =
            (self.value(param::BOOM_FREQUENCY), self.value(param::BOOM_DECAY), self.value(param::BOOM));
        self.boom_hz = freq;
        self.tune_boom(freq, decay, amount);
        let fall = (-1.0 / (0.145 * sr.max(1.0))).exp();
        self.meter_fall = if fall.is_finite() { fall } else { 0.0 };
        self.meter_bass = 0.0;
        self.meter_out = [0.0; 2];
        self.readouts = [0.0; MAX_READOUTS];
    }
}

impl Device for DrumEnhancer {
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
        if self.params.set(index, value).is_none() {
            return;
        }
        let targets = self.targets();
        for (smoother, target) in [
            (&mut self.trim, targets.trim),
            (&mut self.comp_mix, targets.comp),
            (&mut self.drive, targets.drive),
            (&mut self.crunch, targets.crunch),
            (&mut self.transients, targets.transients),
            (&mut self.damp_octave, targets.damp_octave),
            (&mut self.boom, targets.boom),
            (&mut self.boom_decay, targets.boom_decay),
            (&mut self.boom_octave, targets.boom_octave),
            (&mut self.audition, targets.audition),
            (&mut self.mix, targets.mix),
            (&mut self.output, targets.output),
        ] {
            smoother.set_target(target);
        }
        match index {
            param::DRIVE_TYPE => {
                let kind = self.value(param::DRIVE_TYPE).round() as usize;
                let kind = kind.min(DRIVE_TYPES.len() - 1);
                if kind == self.current_type {
                    self.pending_type = None;
                } else if self.fade.is_settled() {
                    self.pending_type = None;
                    self.begin_type_fade(kind);
                } else {
                    self.pending_type = Some(kind);
                }
            }
            param::DRIVE => {
                if self.hard_settled {
                    self.hard_countdown = 0;
                }
                self.hard_settled = false;
            }
            param::DAMP => {
                if self.damp_settled {
                    self.damp_countdown = 0;
                }
                self.damp_settled = false;
            }
            param::BOOM | param::BOOM_FREQUENCY | param::BOOM_DECAY => {
                if self.boom_settled {
                    self.boom_countdown = 0;
                }
                self.boom_settled = false;
            }
            param::BOOM_AUDITION if self.value(param::BOOM_AUDITION) >= 0.5 => {
                self.resonator_engaged = true;
            }
            _ => {}
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        Some(self.readouts)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        let comp_dynamics = self.comp_dynamics;
        let fast_dynamics = self.fast_dynamics;
        let slow_dynamics = self.slow_dynamics;
        for frame in buffer.as_chunks_mut::<2>().0 {
            let raw = [f64::from(frame[0]), f64::from(frame[1])];
            let input = [if raw[0].is_finite() { raw[0] } else { 0.0 }, if raw[1].is_finite() { raw[1] } else { 0.0 }];

            // Read every smoother once per frame: block sizes cannot change the ramp timing.
            let trim = f64::from(self.trim.next_value());
            let comp_mix = f64::from(self.comp_mix.next_value());
            let drive_moving = !self.drive.is_settled();
            let drive = f64::from(self.drive.next_value());
            let crunch = f64::from(self.crunch.next_value());
            let transients = f64::from(self.transients.next_value());
            let damp_moving = !self.damp_octave.is_settled();
            let damp_octave = f64::from(self.damp_octave.next_value());
            if damp_moving {
                self.damp_hz = 2.0f64.powf(damp_octave);
            }
            let boom_amt = f64::from(self.boom.next_value());
            let boom_decay_v = f64::from(self.boom_decay.next_value());
            let boom_octave_moving = !self.boom_octave.is_settled();
            let boom_octave = f64::from(self.boom_octave.next_value());
            if boom_octave_moving {
                self.boom_hz = 2.0f64.powf(boom_octave);
            }
            let audition = f64::from(self.audition.next_value());
            let mix = f64::from(self.mix.next_value());
            let output = f64::from(self.output.next_value());
            if self.fade.is_settled()
                && let Some(kind) = self.pending_type.take()
            {
                self.begin_type_fade(kind);
            }
            let fade = f64::from(self.fade.next_value());
            let current_type = self.current_type;
            let previous_type = self.previous_type;
            let fade_moving = !self.fade.is_settled();
            let hard_active = current_type == HARD_TYPE || (fade < 1.0 && previous_type == HARD_TYPE);
            if drive_moving || fade_moving {
                self.drive_current = drive_coeffs(current_type, drive);
                self.drive_previous = drive_coeffs(previous_type, drive);
            }
            let (damp_hz, boom_hz) = (self.damp_hz, self.boom_hz);

            // Retune filters on a fixed frame count while their controls glide, and once more
            // when they settle.
            if !self.damp_octave.is_settled() {
                if self.damp_countdown == 0 {
                    self.tune_damp(damp_hz);
                    self.damp_countdown = RETUNE_FRAMES - 1;
                } else {
                    self.damp_countdown -= 1;
                }
                self.damp_settled = false;
            } else if !self.damp_settled {
                self.tune_damp(damp_hz);
                self.damp_settled = true;
            }
            if !self.drive.is_settled() || !self.fade.is_settled() {
                if self.hard_countdown == 0 {
                    self.tune_hard(drive);
                    self.hard_countdown = RETUNE_FRAMES - 1;
                } else {
                    self.hard_countdown -= 1;
                }
                self.hard_settled = false;
            } else if !self.hard_settled {
                self.tune_hard(drive);
                self.hard_settled = true;
            }
            if !hard_active {
                for side in &mut self.sides {
                    side.hard_low.reset();
                }
            }
            if self.resonator_engaged || boom_amt > 0.0 || audition > 0.0 {
                self.resonator_engaged = true;
                if !self.boom.is_settled() || !self.boom_decay.is_settled() || !self.boom_octave.is_settled() {
                    if self.boom_countdown == 0 {
                        self.tune_boom(boom_hz, boom_decay_v, boom_amt);
                        self.boom_countdown = RETUNE_FRAMES - 1;
                    } else {
                        self.boom_countdown -= 1;
                    }
                    self.boom_settled = false;
                } else if !self.boom_settled {
                    self.tune_boom(boom_hz, boom_decay_v, boom_amt);
                    self.boom_settled = true;
                }
            }
            if crunch <= 0.0 && !self.crunch_cleared {
                for side in &mut self.sides {
                    for filter in side.crunch_high.iter_mut().chain(&mut side.crunch_low) {
                        filter.reset();
                    }
                }
                self.crunch_cleared = true;
            } else if crunch > 0.0 {
                self.crunch_cleared = false;
            }

            let crunch_ceiling = (0.95 - 0.10 * crunch).max(0.2);
            let crunch_gain = if crunch > 0.0 { 1.0 + CRUNCH_MAX_GAIN * crunch.powf(0.24) } else { 1.0 };
            let mut branch_peaks = [0.0f64; 2];
            let mut out = [0.0f64; 2];
            for (side_index, sample_in) in input.into_iter().enumerate() {
                let dry = sample_in * trim;
                // Comp: fixed threshold, ratio, knee and makeup, per side (not linked).
                let mut comp_gain = 1.0;
                if comp_mix > 0.0 {
                    let level = dry.abs();
                    let level_db = 20.0 * level.max(COMP_LEVEL_FLOOR).log10();
                    let wanted = comp_reduction_db(level_db).clamp(0.0, COMP_MAX_REDUCTION_DB);
                    let reduction = comp_dynamics.rise(self.comp_reduction[side_index], wanted);
                    self.comp_reduction[side_index] =
                        if reduction > 1e-12 { reduction.min(COMP_MAX_REDUCTION_DB) } else { 0.0 };
                    let gain = db_to_gain_f64(COMP_MAKEUP_DB - self.comp_reduction[side_index]);
                    comp_gain = 1.0 + comp_mix * (gain - 1.0);
                } else {
                    self.comp_reduction[side_index] = 0.0;
                }
                let mut x = dry * comp_gain;

                // Drive: the fixed tone curve, then Hard's bass lift on the Hard path only.
                let tone = {
                    let side = &mut self.sides[side_index];
                    let tone = side.tone_high_pass.process(x);
                    let tone = side.tone_low.process(tone);
                    let tone = side.tone_mid.process(tone);
                    side.tone_high.process(tone)
                };
                let hard_tone = if hard_active { self.sides[side_index].hard_low.process(tone) } else { tone };
                let (current_ceiling, current_gain) = self.drive_current;
                let driven = if fade < 1.0 && previous_type != current_type {
                    let (previous_ceiling, previous_gain) = self.drive_previous;
                    let current_input = if current_type == HARD_TYPE { hard_tone } else { tone };
                    let previous_input = if previous_type == HARD_TYPE { hard_tone } else { tone };
                    let current = drive_apply(current_ceiling, current_gain, current_input);
                    let previous = drive_apply(previous_ceiling, previous_gain, previous_input);
                    previous + (current - previous) * fade
                } else {
                    let input = if current_type == HARD_TYPE { hard_tone } else { tone };
                    drive_apply(current_ceiling, current_gain, input)
                };
                x = driven;

                // Crunch: the band-limited saturation, blended in by its amount.
                if crunch > 0.0 {
                    let side = &mut self.sides[side_index];
                    let mut band = side.crunch_high[0].process(x);
                    band = side.crunch_high[1].process(band);
                    band = side.crunch_low[0].process(band);
                    band = side.crunch_low[1].process(band);
                    let shaped = crunch_ceiling * Curve::Soft.apply(crunch_gain / crunch_ceiling * band);
                    x += crunch * (shaped - band);
                }

                // Damp: a first-order low-pass.
                {
                    let side = &mut self.sides[side_index];
                    x = side.damp.process(x);
                }

                // Transients: above 100 Hz the high band is shaped by the envelope difference.
                if transients == 0.0 {
                    if !self.transient_cleared {
                        for side in &mut self.sides {
                            side.transient_low.reset();
                            side.fast_env = 0.0;
                            side.slow_env = 0.0;
                        }
                        self.transient_cleared = true;
                    }
                } else {
                    self.transient_cleared = false;
                    let side = &mut self.sides[side_index];
                    let low = side.transient_low.process(x);
                    let high = x - low;
                    let magnitude = high.abs();
                    side.fast_env = flush_tail(fast_dynamics.rise(side.fast_env, magnitude));
                    side.slow_env = flush_tail(slow_dynamics.rise(side.slow_env, magnitude));
                    let (fast, slow) = (side.fast_env, side.slow_env);
                    let difference = (fast - slow) / (0.5 * (fast + slow) + 1e-12);
                    let gain = db_to_gain_f64(transient_gain_db(difference, transients));
                    x = low + high * gain;
                }

                // Boom: a resonant branch added to the direct signal, or alone in Audition.
                if self.resonator_engaged {
                    let side = &mut self.sides[side_index];
                    let mut branch = side.boom_high.process(x);
                    branch = side.boom_low[0].process(branch);
                    branch = side.boom_low[1].process(branch);
                    let branch_gain = boom_amt * boom_amt * BOOM_LP_NORMALIZE;
                    let branch = branch * branch_gain;
                    branch_peaks[side_index] = branch.abs();
                    let normal = x + branch;
                    x = normal + audition * (branch - normal);
                }

                // Output applies to the processed side only; Dry/Wet blends linearly.
                let wet = x * output;
                out[side_index] = dry + (wet - dry) * mix;
            }
            frame[0] = out[0] as f32;
            frame[1] = out[1] as f32;
            let fall = self.meter_fall;
            self.meter_bass = flush_tail(branch_peaks[0].max(branch_peaks[1]).max(self.meter_bass * fall));
            self.meter_out[0] = flush_tail(out[0].abs().max(self.meter_out[0] * fall));
            self.meter_out[1] = flush_tail(out[1].abs().max(self.meter_out[1] * fall));
        }
        self.readouts[readout::BASS] = meter_unit(self.meter_bass);
        self.readouts[readout::OUT_LEFT] = meter_unit(self.meter_out[0]);
        self.readouts[readout::OUT_RIGHT] = meter_unit(self.meter_out[1]);
    }
}

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;
