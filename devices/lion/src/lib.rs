// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lion: a multi-stage saturation and coloring effect (docs/spec/lion.md).
//!
//! An input drive and tilt tone feed up to three stages, each a shaper after or before a
//! multimode filter, wired by seven routings (single, serial, parallel, multi-band, mid/side,
//! feedback and delay). After the stages come a mirrored tone compensation, a soft-knee
//! compressor, the output gain with a hard clip, and a dry/wet mix. A feedback loop with its own
//! band-pass, tempo-synced or note-tuned delay and gate surrounds it, and two LFOs, an envelope
//! follower and a noise source run through a 36 by 4 modulation matrix.

#[cfg(test)]
mod golden_tests;
pub mod panel;
pub mod params;
mod shapers;
#[cfg(test)]
mod tests;

pub use params::{INFO, param};
use params::{MATRIX_SOURCES, MATRIX_TARGETS};

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ProcessContext, check_sample_rate,
};
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::lfo::{self, Shape};
use suhina_dsp::noise;
use suhina_dsp::shape::Curve;
use suhina_dsp::{
    Biquad, Coefficients, DelayLine, Emphasis, FirstOrder, FirstOrderCoefficients, IirOversampler4x, LinkwitzRiley,
    Smoother, Svf, SvfCoefficients,
};

/// Ramp time for continuous controls, in seconds.
pub const RAMP_SECONDS: f64 = 0.02;
/// Fade for a discrete switch change, in seconds.
const SWITCH_FADE_SECONDS: f64 = 0.01;
/// Time constant for opening the feedback gate again, in seconds.
const FEEDBACK_GATE_OPEN_SECONDS: f64 = 0.01;
/// Frames between control updates. The update grid is tied to the device's frame counter, so
/// the output does not depend on how the host splits blocks.
const CONTROL_INTERVAL: u32 = 8;
/// Largest delay the feedback and delay routings can use, in seconds; synced times at very low
/// tempos stop here.
const MAX_DELAY_SECONDS: f64 = 8.0;
/// The fixed delay reported and compensated by the device, in frames: two oversampled shapers
/// in series (Serial). Dry and wet, and the routing branches whose shaper latency differs, are
/// aligned to this latency.
pub const LATENCY: u32 = 2 * IirOversampler4x::LATENCY;
/// Frames the small alignment delay lines can hold.
const ALIGN_FRAMES: usize = 8;
/// Below this a decaying state is flushed to zero so it never reaches subnormal numbers.
const STATE_FLOOR: f64 = 1e-30;
/// The DC blocker after a shaper, in hertz.
const SHAPER_DC_HZ: f64 = 20.0;
/// The DC blocker on the output, in hertz.
const OUTPUT_DC_HZ: f64 = 5.0;
/// Compressor knee and gain-reduction slope: the fraction of an input decibel above the
/// threshold taken off the output (the output rises by `1 - COMP_SLOPE` dB per input dB).
const COMP_THRESHOLD_BASE_DB: f64 = -0.9;
const COMP_THRESHOLD_PER_AMOUNT_DB: f64 = -21.76;
const COMP_SLOPE: f64 = 0.695;
const COMP_KNEE_DB: f64 = 0.2;
const COMP_ATTACK_S: f64 = 0.011;
const COMP_RELEASE_S: f64 = 0.030;
const COMP_SIDECHAIN_HP_HZ: f64 = 80.0;
/// Tuning for the note lengths of the feedback delay.
const A4_HZ: f64 = 440.0;
/// The smallest positive Tone Amount whose high-pass and fitted compensation shelf corners are
/// both at least 1 Hz; below it both filters stay off so Color Compensation stays flat.
const TONE_HP_MIN_AMOUNT: f64 = 0.08;

mod stage_param {
    use crate::params::param;

    pub const ON: [usize; 3] = [param::STAGE1ON, param::STAGE2ON, param::STAGE3ON];
    pub const SHAPER_ON: [usize; 3] = [param::STAGE1SHAPERON, param::STAGE2SHAPERON, param::STAGE3SHAPERON];
    pub const SHAPER_TYPE: [usize; 3] = [param::STAGE1SHAPERTYPE, param::STAGE2SHAPERTYPE, param::STAGE3SHAPERTYPE];
    pub const SHAPER_AMOUNT: [usize; 3] =
        [param::STAGE1SHAPERAMOUNT, param::STAGE2SHAPERAMOUNT, param::STAGE3SHAPERAMOUNT];
    pub const SHAPER_BIAS: [usize; 3] = [param::STAGE1SHAPERBIAS, param::STAGE2SHAPERBIAS, param::STAGE3SHAPERBIAS];
    pub const SHAPER_LEVEL: [usize; 3] = [param::STAGE1SHAPERLEVEL, param::STAGE2SHAPERLEVEL, param::STAGE3SHAPERLEVEL];
    pub const FILTER_ON: [usize; 3] = [param::STAGE1FILTERON, param::STAGE2FILTERON, param::STAGE3FILTERON];
    pub const FILTER_TYPE: [usize; 3] = [param::STAGE1FILTERTYPE, param::STAGE2FILTERTYPE, param::STAGE3FILTERTYPE];
    pub const FILTER_FREQ: [usize; 3] =
        [param::STAGE1FILTERFREQUENCY, param::STAGE2FILTERFREQUENCY, param::STAGE3FILTERFREQUENCY];
    pub const FILTER_RES: [usize; 3] =
        [param::STAGE1FILTERRESONANCE, param::STAGE2FILTERRESONANCE, param::STAGE3FILTERRESONANCE];
    pub const FILTER_MORPH: [usize; 3] = [param::STAGE1FILTERMORPH, param::STAGE2FILTERMORPH, param::STAGE3FILTERMORPH];
    pub const FILTER_PEAK: [usize; 3] = [param::STAGE1FILTERPEAK, param::STAGE2FILTERPEAK, param::STAGE3FILTERPEAK];
    pub const FILTER_PRE: [usize; 3] = [param::STAGE1FILTERPRE, param::STAGE2FILTERPRE, param::STAGE3FILTERPRE];
}

/// Modulation matrix target indices, in [`params::TARGET_NAMES`] order.
mod target {
    pub const INPUT: usize = 0;
    pub const TONE_AMOUNT: usize = 1;
    pub const TONE_FREQUENCY: usize = 2;
    pub const BLEND: usize = 3;
    pub const DRY_WET: usize = 4;
    pub const STAGE_AMOUNT: usize = 0;
    pub const STAGE_BIAS: usize = 1;
    pub const STAGE_TRIM: usize = 2;
    pub const STAGE_FREQUENCY: usize = 3;
    pub const STAGE_RESONANCE: usize = 4;
    pub const STAGE_MORPH: usize = 5;
    pub const STAGE_PEAK_GAIN: usize = 6;
    pub const FEEDBACK_AMOUNT: usize = 26;
    pub const FEEDBACK_BANDWIDTH: usize = 27;
    pub const FEEDBACK_FREQUENCY: usize = 28;
    pub const FEEDBACK_TIME: usize = 29;
    pub const LFO1_MORPH: usize = 30;
    pub const LFO1_RATE: usize = 31;
    pub const LFO2_MORPH: usize = 32;
    pub const LFO2_RATE: usize = 33;
    pub const NOISE_RATE: usize = 34;
    pub const OUTPUT: usize = 35;

    pub const fn stage(stage: usize, kind: usize) -> usize {
        5 + (stage.saturating_sub(1)) * 7 + kind
    }
}

const SMOOTHED: [usize; 51] = [
    param::DRIVE,
    param::TONEAMOUNT,
    param::TONEFREQUENCY,
    param::BLEND,
    param::LOWCROSSOVER,
    param::HIGHCROSSOVER,
    param::STAGE1SHAPERAMOUNT,
    param::STAGE1SHAPERBIAS,
    param::STAGE1SHAPERLEVEL,
    param::STAGE1FILTERFREQUENCY,
    param::STAGE1FILTERRESONANCE,
    param::STAGE1FILTERMORPH,
    param::STAGE1FILTERPEAK,
    param::STAGE2SHAPERAMOUNT,
    param::STAGE2SHAPERBIAS,
    param::STAGE2SHAPERLEVEL,
    param::STAGE2FILTERFREQUENCY,
    param::STAGE2FILTERRESONANCE,
    param::STAGE2FILTERMORPH,
    param::STAGE2FILTERPEAK,
    param::STAGE3SHAPERAMOUNT,
    param::STAGE3SHAPERBIAS,
    param::STAGE3SHAPERLEVEL,
    param::STAGE3FILTERFREQUENCY,
    param::STAGE3FILTERRESONANCE,
    param::STAGE3FILTERMORPH,
    param::STAGE3FILTERPEAK,
    param::FEEDBACKAMOUNT,
    param::FEEDBACKTIME,
    param::FEEDBACKFREQUENCY,
    param::FEEDBACKWIDTH,
    param::COMPAMOUNT,
    param::OUTPUT,
    param::MIX,
    param::GLOBALMODAMOUNT,
    param::SIDECHAINGAIN,
    param::SIDECHAINMIX,
    param::LFO1RATE,
    param::LFO1MORPH,
    param::LFO1SMOOTH,
    param::LFO2RATE,
    param::LFO2MORPH,
    param::LFO2SMOOTH,
    param::ENVATTACK,
    param::ENVRELEASE,
    param::ENVTHRESHOLD,
    param::ENVGAIN,
    param::ENVFREQUENCY,
    param::ENVWIDTH,
    param::NOISERATE,
    param::NOISESMOOTH,
];

const SMOOTHED_COUNT: usize = SMOOTHED.len();

const ROUTING_SINGLE: usize = 0;
const ROUTING_SERIAL: usize = 1;
const ROUTING_PARALLEL: usize = 2;
const ROUTING_MULTI_BAND: usize = 3;
const ROUTING_MID_SIDE: usize = 4;
const ROUTING_FEEDBACK: usize = 5;
const ROUTING_DELAY: usize = 6;

/// A control value for one stage, already mapped from the parameter and any modulation.
#[derive(Clone, Copy, PartialEq)]
struct StageControls {
    on: bool,
    shaper_on: bool,
    shaper_type: usize,
    shaper_amount: f64,
    shaper_bias: f64,
    shaper_pre_gain: f64,
    shaper_bias_offset: f64,
    shaper_level_gain: f64,
    filter_on: bool,
    filter_type: usize,
    filter_freq: f64,
    filter_res: f64,
    filter_morph: f64,
    filter_peak_db: f64,
    filter_pre: bool,
    filter_gain: f64,
    comb_gain: f64,
    comb_delay: f64,
    hi_quality: bool,
}

impl Default for StageControls {
    fn default() -> Self {
        Self {
            on: true,
            shaper_on: true,
            shaper_type: 0,
            shaper_amount: 0.0,
            shaper_bias: 0.0,
            shaper_pre_gain: 1.0,
            shaper_bias_offset: 0.0,
            shaper_level_gain: 1.0,
            filter_on: true,
            filter_type: 0,
            filter_freq: 16_000.0,
            filter_res: 0.1,
            filter_morph: 0.0,
            filter_peak_db: 0.0,
            filter_pre: false,
            filter_gain: 1.0,
            comb_gain: 0.5,
            comb_delay: 24.0,
            hi_quality: false,
        }
    }
}

/// A stage's discrete switches: changes hold the old ones until the wet fade is down.
#[derive(Clone, Copy, PartialEq, Eq)]
struct StageSwitches {
    on: bool,
    shaper_on: bool,
    shaper_type: usize,
    filter_on: bool,
    filter_type: usize,
    filter_pre: bool,
}

/// A control's discrete switches, separated from its continuous parameters.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Switches {
    color: bool,
    routing: usize,
    feedback_invert: bool,
    hi_quality: bool,
    stages: [StageSwitches; 3],
}

impl StageControls {
    fn switches(&self) -> StageSwitches {
        StageSwitches {
            on: self.on,
            shaper_on: self.shaper_on,
            shaper_type: self.shaper_type,
            filter_on: self.filter_on,
            filter_type: self.filter_type,
            filter_pre: self.filter_pre,
        }
    }

    fn set_switches(&mut self, switches: StageSwitches) {
        self.on = switches.on;
        self.shaper_on = switches.shaper_on;
        self.shaper_type = switches.shaper_type;
        self.filter_on = switches.filter_on;
        self.filter_type = switches.filter_type;
        self.filter_pre = switches.filter_pre;
    }

    fn refresh_derived(&mut self) {
        self.shaper_pre_gain = shapers::pre_gain(self.shaper_type, self.shaper_amount);
        self.filter_gain = stage_filter_gain(self.filter_type, self.filter_res, self.filter_morph);
    }
}

fn stage_filter_gain(filter_type: usize, filter_res: f64, filter_morph: f64) -> f64 {
    let filter_q = (0.5 + 1.93 * filter_res.clamp(0.0, 1.0)).max(0.05);
    match filter_type {
        1 => filter_q,
        5 => {
            let p = filter_morph.clamp(0.0, 1.0);
            if p <= 0.5 {
                let x = (4.0 * p - 1.0).abs().clamp(0.0, 1.0);
                1.0 + (filter_q - 1.0) * (1.0 - x)
            } else {
                1.0
            }
        }
        _ => 1.0,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct EnvControls {
    attack: f64,
    release: f64,
    hold: bool,
    frequency: f64,
    width: f64,
    attack_coeff: f64,
    release_coeff: f64,
    hold_frames: u32,
}

impl Default for EnvControls {
    fn default() -> Self {
        Self {
            attack: 0.001,
            release: 0.1,
            hold: true,
            frequency: 1000.0,
            width: 8.0,
            attack_coeff: 0.0,
            release_coeff: 0.0,
            hold_frames: 0,
        }
    }
}

/// A linear ramp in frames kept in `f64`: at the delay lines' frame counts an `f32` step can
/// round away until the end of the ramp, jumping the read tap.
#[derive(Debug, Clone, Copy)]
struct DelaySmoother {
    current: f64,
    target: f64,
    step: f64,
    remaining: u32,
    ramp: u32,
}

impl DelaySmoother {
    fn new(value: f64, ramp: u32) -> Self {
        let value = if value.is_finite() { value } else { 0.0 };
        Self { current: value, target: value, step: 0.0, remaining: 0, ramp: ramp.max(1) }
    }

    fn set_ramp(&mut self, ramp: u32) {
        self.ramp = ramp.max(1);
    }

    fn reset(&mut self, value: f64) {
        if value.is_finite() {
            *self = Self { current: value, target: value, step: 0.0, remaining: 0, ramp: self.ramp };
        }
    }

    fn set_target(&mut self, target: f64) {
        if !target.is_finite() || target == self.target {
            return;
        }
        self.target = target;
        self.remaining = self.ramp;
        let difference = target - self.current;
        self.step = if difference.is_finite() { difference / f64::from(self.ramp) } else { 0.0 };
    }

    fn next_value(&mut self) -> f64 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.current = if self.remaining == 0 { self.target } else { self.current + self.step };
        }
        self.current
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Controls {
    drive_gain: f64,
    tone_amount: f64,
    tone_frequency: f64,
    color: bool,
    blend: f64,
    low_crossover: f64,
    high_crossover: f64,
    routing: usize,
    stages: [StageControls; 3],
    feedback_amount: f64,
    feedback_frequency: f64,
    feedback_width: f64,
    feedback_invert: bool,
    feedback_gate: bool,
    comp_amount: f64,
    comp_high_pass: bool,
    output_gain: f64,
    mix: f64,
    sidechain_on: bool,
    sidechain_gain: f64,
    sidechain_mix: f64,
    env: EnvControls,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            drive_gain: 1.0,
            tone_amount: 0.0,
            tone_frequency: 180.0,
            color: false,
            blend: 0.5,
            low_crossover: 200.0,
            high_crossover: 2000.0,
            routing: ROUTING_MULTI_BAND,
            stages: [StageControls::default(); 3],
            feedback_amount: 0.0,
            feedback_frequency: 1000.0,
            feedback_width: 8.0,
            feedback_invert: false,
            feedback_gate: true,
            comp_amount: 0.25,
            comp_high_pass: true,
            output_gain: 1.0,
            mix: 1.0,
            sidechain_on: false,
            sidechain_gain: 1.0,
            sidechain_mix: 1.0,
            env: EnvControls::default(),
        }
    }
}

impl Controls {
    fn switches(&self) -> Switches {
        Switches {
            color: self.color,
            routing: self.routing,
            feedback_invert: self.feedback_invert,
            hi_quality: self.stages[0].hi_quality,
            stages: self.stages.map(|stage| stage.switches()),
        }
    }

    fn keep_switches_of(&mut self, other: &Controls) {
        self.color = other.color;
        self.routing = other.routing;
        self.feedback_invert = other.feedback_invert;
        for (stage, old) in self.stages.iter_mut().zip(&other.stages) {
            stage.set_switches(old.switches());
            stage.hi_quality = old.hi_quality;
            stage.refresh_derived();
        }
    }

    fn set_switches(&mut self, switches: &Switches) {
        self.color = switches.color;
        self.routing = switches.routing;
        self.feedback_invert = switches.feedback_invert;
        for (stage, old) in self.stages.iter_mut().zip(&switches.stages) {
            stage.set_switches(*old);
            stage.hi_quality = switches.hi_quality;
            stage.refresh_derived();
        }
    }
}

/// One side of one stage: its filter state, comb line, dispersion allpasses, resampling phase,
/// shaper DC blocker and oversampler.
struct StageChannel {
    svf: Svf,
    comb: DelayLine,
    allpasses: [Biquad; 4],
    resample_phase: f64,
    resample_hold: f64,
    shaper_dc: FirstOrder,
    oversampler: IirOversampler4x,
}

impl StageChannel {
    fn new(sample_rate: f64) -> Self {
        Self {
            svf: Svf::default(),
            comb: DelayLine::for_seconds(1.0 / (2.0 * 20.0) + 0.01, sample_rate),
            allpasses: [Biquad::default(); 4],
            resample_phase: 1.0,
            resample_hold: 0.0,
            shaper_dc: FirstOrder::new(FirstOrderCoefficients::highpass(sample_rate, SHAPER_DC_HZ)),
            oversampler: IirOversampler4x::new(),
        }
    }

    fn reset(&mut self) {
        self.svf.reset();
        self.comb.clear();
        for ap in &mut self.allpasses {
            ap.reset();
        }
        self.resample_phase = 1.0;
        self.resample_hold = 0.0;
        self.shaper_dc.reset();
        self.oversampler.reset();
    }

    #[inline]
    fn filter(&mut self, ctrl: &StageControls, x: f64, sample_rate: f64) -> f64 {
        if !ctrl.filter_on {
            return x;
        }
        match ctrl.filter_type {
            0..=5 => self.svf.process(x) * ctrl.filter_gain,
            6 => {
                let delay = ctrl.comb_delay.clamp(1.0, self.comb.capacity().max(1.0));
                let delayed = f64::from(self.comb.read_linear(delay));
                self.comb.push(x as f32);
                let g = ctrl.comb_gain;
                (x + g * delayed) / (1.0 + g)
            }
            7 => {
                self.resample_phase += ctrl.filter_freq / sample_rate;
                if self.resample_phase >= 1.0 {
                    self.resample_phase -= self.resample_phase.floor();
                    self.resample_hold = x;
                } else if self.resample_phase < 0.0 {
                    self.resample_phase = 0.0;
                }
                self.resample_hold
            }
            8 => {
                let mut y = x;
                for ap in &mut self.allpasses {
                    y = ap.process(y);
                }
                y
            }
            _ => x,
        }
    }

    #[inline]
    fn shape(&mut self, ctrl: &StageControls, side: usize, x: f64, time: f64, frame: u64, sample_rate: f64) -> f64 {
        let kind = ctrl.shaper_type;
        let amount = ctrl.shaper_amount;
        let pre = ctrl.shaper_pre_gain;
        let offset = ctrl.shaper_bias_offset;
        let high_rate_step = 1.0 / (4.0 * sample_rate);
        let mut substep = 0u32;
        let mut run = |sample: f64| {
            let driven = sample * pre;
            let (t, f) = if ctrl.hi_quality {
                (time + f64::from(substep) * high_rate_step, frame.wrapping_mul(4).wrapping_add(u64::from(substep)))
            } else {
                (time, frame)
            };
            substep = substep.wrapping_add(1);
            shapers::raw(kind, driven + offset, amount, side as u64, t, f, driven)
        };
        let shaped = if ctrl.hi_quality { self.oversampler.process(x, run) } else { run(x) };
        self.shaper_dc.process(shaped)
    }
}

pub struct Lion {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    slot_of_param: [u8; param::COUNT],
    smoothers: [Smoother; SMOOTHED_COUNT],
    /// Fades the wet signal out before a discrete switch changes and back in after it.
    switch_fade: Smoother,
    /// Effective feedback/delay time in frames, glided so synced and note choices never jump.
    feedback_delay_smoother: DelaySmoother,
    target_switches: Switches,
    base_norm: [f64; param::COUNT],
    ramp_frames: u32,
    control_countdown: u32,
    controls_ready: bool,
    drive_coeff: f64,
    comp_detect_coeff: f64,
    comp_attack_coeff: f64,
    comp_release_coeff: f64,
    feedback_gate_open_coeff: f64,
    frame: u64,
    time: f64,
    ctrl: Controls,

    // Input section: mirrored tone shelves and their inverse, the HP of positive tone, its
    // compensating shelf, and the output DC blocker.
    tone_low: [Emphasis; 2],
    tone_high: [Emphasis; 2],
    tone_hp: [FirstOrder; 2],
    tone_comp: [Biquad; 2],
    output_dc: [FirstOrder; 2],

    // Stages and crossovers.
    stages: [[StageChannel; 2]; 3],
    crossover_low: [LinkwitzRiley; 2],
    crossover_high: [LinkwitzRiley; 2],
    /// Each side's low band through the high crossover's all-pass, so the three bands sum flat.
    crossover_low_allpass: [LinkwitzRiley; 2],

    // Feedback and delay line, its band-pass and gate, and the latency alignment lines.
    feedback_delay: [DelayLine; 2],
    feedback_band: [Svf; 2],
    feedback_gate: f64,
    align: [[DelayLine; 2]; 3],
    dry_align: [DelayLine; 2],
    output_pad: [DelayLine; 2],
    /// Dry/Wet delayed by the routing pad so its automation keeps the old output timing.
    mix_pad: DelayLine,

    // Drive-stage level limiter, the output compressor and whether the shapers are oversampling.
    oversampling_active: bool,
    drive_power: f64,
    comp_env: f64,
    comp_gain_db: f64,
    comp_highpass: [FirstOrder; 2],

    // Modulation sources.
    cell_values: [f64; params::param::MATRIX_COUNT],
    mods: [f64; MATRIX_TARGETS],
    lfo_phase: [f64; 2],
    lfo_sync_offset: [f64; 2],
    lfo_smooth: [f64; 2],
    lfo_value: [f64; 2],
    noise_phase: f64,
    noise_sync_offset: f64,
    noise_smooth: f64,
    noise_value: f64,
    env_band: [Svf; 2],
    env_follow: f64,
    env_hold_frames: u32,
    env_value: f64,
}

impl Default for Lion {
    fn default() -> Self {
        Self::new()
    }
}

impl Lion {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// Builds Lion for a sample rate; fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        Ok(Self::at(sample_rate))
    }

    fn at(sample_rate: f64) -> Self {
        let params = ParamBank::new(params::param_infos());
        let mut slot_of_param = [u8::MAX; param::COUNT];
        for (slot, &p) in SMOOTHED.iter().enumerate() {
            if let Some(entry) = slot_of_param.get_mut(p) {
                *entry = slot as u8;
            }
        }
        let ramp_frames = ((RAMP_SECONDS * sample_rate) / f64::from(CONTROL_INTERVAL)).round().max(1.0) as u32;
        let drive_coeff = one_pole_coeff(0.003, sample_rate);
        let comp_detect_coeff = drive_coeff;
        let comp_attack_coeff = one_pole_coeff(COMP_ATTACK_S, sample_rate);
        let comp_release_coeff = one_pole_coeff(COMP_RELEASE_S, sample_rate);
        let feedback_gate_open_coeff = one_pole_coeff(FEEDBACK_GATE_OPEN_SECONDS, sample_rate);
        let mut lion = Self {
            sample_rate,
            params,
            slot_of_param,
            smoothers: [Smoother::new(0.0, 1); SMOOTHED_COUNT],
            switch_fade: Smoother::new(1.0, Smoother::ramp_frames(SWITCH_FADE_SECONDS, sample_rate)),
            feedback_delay_smoother: DelaySmoother::new(0.0, 1),
            target_switches: Controls::default().switches(),
            base_norm: [0.0; param::COUNT],
            ramp_frames,
            control_countdown: 0,
            controls_ready: false,
            drive_coeff,
            comp_detect_coeff,
            comp_attack_coeff,
            comp_release_coeff,
            feedback_gate_open_coeff,
            frame: 0,
            time: 0.0,
            ctrl: Controls::default(),
            tone_low: [Emphasis::default(); 2],
            tone_high: [Emphasis::default(); 2],
            tone_hp: [FirstOrder::new(FirstOrderCoefficients::IDENTITY); 2],
            tone_comp: [Biquad::default(); 2],
            output_dc: [FirstOrder::new(FirstOrderCoefficients::highpass(sample_rate, OUTPUT_DC_HZ)); 2],
            stages: std::array::from_fn(|_| [StageChannel::new(sample_rate), StageChannel::new(sample_rate)]),
            crossover_low: [LinkwitzRiley::new(sample_rate, 200.0), LinkwitzRiley::new(sample_rate, 200.0)],
            crossover_high: [LinkwitzRiley::new(sample_rate, 2000.0), LinkwitzRiley::new(sample_rate, 2000.0)],
            crossover_low_allpass: [LinkwitzRiley::new(sample_rate, 2000.0), LinkwitzRiley::new(sample_rate, 2000.0)],
            feedback_delay: [
                DelayLine::for_seconds(MAX_DELAY_SECONDS, sample_rate),
                DelayLine::for_seconds(MAX_DELAY_SECONDS, sample_rate),
            ],
            feedback_band: [Svf::default(); 2],
            feedback_gate: 1.0,
            align: std::array::from_fn(|_| std::array::from_fn(|_| DelayLine::new(ALIGN_FRAMES))),
            dry_align: std::array::from_fn(|_| DelayLine::new(ALIGN_FRAMES)),
            output_pad: std::array::from_fn(|_| DelayLine::new(ALIGN_FRAMES)),
            mix_pad: DelayLine::new(ALIGN_FRAMES),
            oversampling_active: false,
            drive_power: 0.0,
            comp_env: 0.0,
            comp_gain_db: 0.0,
            comp_highpass: [FirstOrder::new(FirstOrderCoefficients::highpass(sample_rate, COMP_SIDECHAIN_HP_HZ)); 2],
            cell_values: [0.0; params::param::MATRIX_COUNT],
            mods: [0.0; MATRIX_TARGETS],
            lfo_phase: [0.0; 2],
            lfo_sync_offset: [0.0; 2],
            lfo_smooth: [0.0; 2],
            lfo_value: [0.0; 2],
            noise_phase: 0.0,
            noise_sync_offset: 0.0,
            noise_smooth: 0.0,
            noise_value: 0.0,
            env_band: [Svf::default(); 2],
            env_follow: 0.0,
            env_hold_frames: 0,
            env_value: 0.0,
        };
        lion.reset_state();
        lion
    }

    fn flag(&self, index: usize) -> bool {
        self.params.on(index)
    }

    fn choice(&self, index: usize) -> usize {
        let value = self.params.get(index);
        if !value.is_finite() || value <= 0.0 { 0 } else { value.round() as usize }
    }

    fn integer(&self, index: usize) -> f64 {
        self.params.get(index).round()
    }

    /// The effective value of a parameter after smoothing and the matrix modulation target.
    fn value(&self, index: usize, target: Option<usize>) -> f64 {
        let mut normalized = self.base_norm.get(index).copied().unwrap_or(0.0);
        if let Some(t) = target {
            normalized += self.mods.get(t).copied().unwrap_or(0.0);
        }
        if !normalized.is_finite() {
            return 0.0;
        }
        let normalized = normalized.clamp(0.0, 1.0);
        params::param_infos().get(index).map_or(0.0, |info| info.from_normalized(normalized))
    }

    /// Resets all signal state without allocating, reading the current parameters.
    fn reset_state(&mut self) {
        for (&p, slot) in SMOOTHED.iter().zip(self.smoothers.iter_mut()) {
            let normalized = params::param_infos().get(p).map_or(0.0, |info| info.to_normalized(self.params.get(p)));
            slot.set_ramp(self.ramp_frames);
            slot.reset(normalized as f32);
            if let Some(entry) = self.base_norm.get_mut(p) {
                *entry = normalized;
            }
        }
        for (i, cell) in self.cell_values.iter_mut().enumerate() {
            let p = param::MATRIX_START + i;
            *cell = if p < param::COUNT { self.params.get(p) } else { 0.0 };
        }
        self.mods = [0.0; MATRIX_TARGETS];
        self.control_countdown = 0;
        self.controls_ready = false;
        self.frame = 0;
        self.time = 0.0;
        self.ctrl = Controls::default();
        self.target_switches = self.ctrl.switches();
        self.switch_fade.set_ramp(Smoother::ramp_frames(SWITCH_FADE_SECONDS, self.sample_rate));
        self.switch_fade.reset(1.0);
        self.feedback_delay_smoother.set_ramp(Smoother::ramp_frames(RAMP_SECONDS, self.sample_rate));
        self.feedback_delay_smoother.reset(0.0);
        self.tone_low.iter_mut().for_each(Emphasis::reset);
        self.tone_high.iter_mut().for_each(Emphasis::reset);
        self.tone_hp.iter_mut().for_each(FirstOrder::reset);
        self.tone_comp.iter_mut().for_each(Biquad::reset);
        self.output_dc.iter_mut().for_each(FirstOrder::reset);
        for stage in &mut self.stages {
            for channel in stage {
                channel.reset();
            }
        }
        self.clear_routing_history();
        for line in self.dry_align.iter_mut().chain(&mut self.output_pad) {
            line.clear();
        }
        self.mix_pad.clear();
        self.feedback_gate = 1.0;
        self.oversampling_active = false;
        self.drive_power = 0.0;
        self.comp_env = 0.0;
        self.comp_gain_db = 0.0;
        self.comp_highpass.iter_mut().for_each(FirstOrder::reset);
        self.lfo_phase = [0.0; 2];
        self.lfo_sync_offset = [0.0; 2];
        self.lfo_smooth = [0.0; 2];
        self.lfo_value = [0.0; 2];
        self.noise_phase = 0.0;
        self.noise_sync_offset = 0.0;
        self.noise_smooth = 0.0;
        self.noise_value = 0.0;
        self.env_follow = 0.0;
        self.env_hold_frames = 0;
        self.env_value = 0.0;
        self.env_band.iter_mut().for_each(Svf::reset);
    }

    fn update_control(&mut self, context: &ProcessContext, frame_index: usize) {
        let dt = f64::from(CONTROL_INTERVAL) / self.sample_rate;
        let tempo = context.tempo_or_default();
        let song_beat = if context.playing && context.beat.is_finite() {
            let beat = context.beat + frame_index as f64 * tempo / (60.0 * self.sample_rate);
            beat.is_finite().then_some(beat)
        } else {
            None
        };

        // Advance the smoothed control values one control tick.
        for (slot, &p) in SMOOTHED.iter().enumerate() {
            if let Some(smoother) = self.smoothers.get_mut(slot) {
                let value = f64::from(smoother.next_value());
                if let Some(entry) = self.base_norm.get_mut(p) {
                    *entry = value;
                }
            }
        }

        let global_mod = self.value(param::GLOBALMODAMOUNT, None);
        let rate_for_lfo = |lion: &Lion, index: usize, target_rate: usize, target_morph: usize| {
            let rate_mode = lion.choice(if index == 0 { param::LFO1RATEMODE } else { param::LFO2RATEMODE });
            let control = if index == 0 {
                (
                    lion.value(param::LFO1RATE, Some(target_rate)),
                    lion.value(param::LFO1MORPH, Some(target_morph)),
                    lion.value(param::LFO1SMOOTH, None),
                    lion.integer(param::LFO1SYNCED) as usize,
                    lion.integer(param::LFO1SIXTEENTH),
                    lion.choice(param::LFO1WAVE),
                )
            } else {
                (
                    lion.value(param::LFO2RATE, Some(target_rate)),
                    lion.value(param::LFO2MORPH, Some(target_morph)),
                    lion.value(param::LFO2SMOOTH, None),
                    lion.integer(param::LFO2SYNCED) as usize,
                    lion.integer(param::LFO2SIXTEENTH),
                    lion.choice(param::LFO2WAVE),
                )
            };
            (rate_mode, control.0, control.1, control.2, control.3, control.4, control.5)
        };

        // Advance each LFO and compute its shape and smoothing.
        for index in 0..2 {
            let (rate_mode, rate, morph, smooth, synced, sixteenth, wave) = if index == 0 {
                rate_for_lfo(self, 0, target::LFO1_RATE, target::LFO1_MORPH)
            } else {
                rate_for_lfo(self, 1, target::LFO2_RATE, target::LFO2_MORPH)
            };
            let rate_target = if index == 0 { target::LFO1_RATE } else { target::LFO2_RATE };
            let rate_scale = synced_rate_scale(self.mods.get(rate_target).copied().unwrap_or(0.0));
            let synced_mode = rate_mode != 0;
            let beats = if synced_mode { synced_beats(rate_mode, synced, sixteenth).max(1e-6) } else { 1.0 };
            let base_hz = if synced_mode { synced_rate_hz(beats, tempo) } else { 0.0 };
            let rate_hz = if synced_mode { base_hz * rate_scale } else { rate.clamp(0.01, 10.0) };
            let mut phase = self.lfo_phase.get(index).copied().unwrap_or(0.0);
            let mut offset = self.lfo_sync_offset.get(index).copied().unwrap_or(0.0);
            let phase = if !synced_mode {
                phase += rate_hz * dt;
                offset = 0.0;
                if phase.is_finite() {
                    phase
                } else {
                    phase = 0.0;
                    phase
                }
            } else if let Some(locked) =
                synced_phase(&mut phase, &mut offset, song_beat, beats, base_hz, rate_scale, dt)
            {
                locked
            } else {
                offset = 0.0;
                phase += rate_hz * dt;
                if phase.is_finite() {
                    phase
                } else {
                    phase = 0.0;
                    phase
                }
            };
            if let Some(entry) = self.lfo_phase.get_mut(index) {
                *entry = phase;
            }
            if let Some(entry) = self.lfo_sync_offset.get_mut(index) {
                *entry = offset;
            }
            let raw_value = lfo_wave(wave, phase, morph);
            let previous = self.lfo_smooth.get(index).copied().unwrap_or(0.0);
            let tau = 0.154 * smooth.max(0.0) / rate_hz.max(1e-9);
            let value = if tau > 1e-6 {
                let k = (1.0 - (-dt / tau).exp()).clamp(0.0, 1.0);
                previous + (raw_value - previous) * k
            } else {
                raw_value
            };
            if let Some(entry) = self.lfo_smooth.get_mut(index) {
                *entry = value;
            }
            if let Some(entry) = self.lfo_value.get_mut(index) {
                *entry = value;
            }
        }

        // Noise source, smoothed like the LFOs.
        let noise_rate_mode = self.choice(param::NOISERATEMODE);
        let noise_rate = self.value(param::NOISERATE, Some(target::NOISE_RATE));
        let noise_smooth_amount = self.value(param::NOISESMOOTH, None);
        let noise_synced = self.integer(param::NOISESYNCED) as usize;
        let noise_sixteenth = self.integer(param::NOISESIXTEENTH);
        let noise_kind = self.choice(param::NOISETYPE);
        let noise_rate_scale = synced_rate_scale(self.mods.get(target::NOISE_RATE).copied().unwrap_or(0.0));
        let noise_synced_mode = noise_rate_mode != 0;
        let noise_beats = if noise_synced_mode {
            synced_beats(noise_rate_mode, noise_synced, noise_sixteenth).max(1e-6)
        } else {
            1.0
        };
        let noise_base_hz = if noise_synced_mode { synced_rate_hz(noise_beats, tempo) } else { 0.0 };
        let noise_rate_hz =
            if noise_synced_mode { noise_base_hz * noise_rate_scale } else { noise_rate.clamp(0.01, 10.0) };
        let mut noise_phase = self.noise_phase;
        let mut noise_offset = self.noise_sync_offset;
        let noise_phase = if !noise_synced_mode {
            noise_phase += noise_rate_hz * dt;
            noise_offset = 0.0;
            if noise_phase.is_finite() {
                noise_phase
            } else {
                noise_phase = 0.0;
                noise_phase
            }
        } else if let Some(locked) = synced_phase(
            &mut noise_phase,
            &mut noise_offset,
            song_beat,
            noise_beats,
            noise_base_hz,
            noise_rate_scale,
            dt,
        ) {
            locked
        } else {
            noise_offset = 0.0;
            noise_phase += noise_rate_hz * dt;
            if noise_phase.is_finite() {
                noise_phase
            } else {
                noise_phase = 0.0;
                noise_phase
            }
        };
        self.noise_phase = noise_phase;
        self.noise_sync_offset = noise_offset;
        let raw_noise = noise::sample(noise::Kind::from_index(noise_kind), noise_phase, 0x1a0f_cafe);
        let tau = 0.154 * noise_smooth_amount.max(0.0) / noise_rate_hz.max(1e-9);
        self.noise_value = if tau > 1e-6 {
            let k = (1.0 - (-dt / tau).exp()).clamp(0.0, 1.0);
            self.noise_smooth + (raw_noise - self.noise_smooth) * k
        } else {
            raw_noise
        };
        self.noise_smooth = self.noise_value;

        // Envelope follower threshold and gain are applied to the follower's level.
        self.env_follow = self.env_follow.clamp(0.0, 1e12);
        let mut env_value = (2.0 * self.env_follow).sqrt();
        let env_threshold = self.value(param::ENVTHRESHOLD, None);
        if env_threshold > -69.5 {
            let threshold = db_to_gain_f64(env_threshold);
            env_value = (env_value - threshold).max(0.0);
        }
        env_value *= db_to_gain_f64(self.value(param::ENVGAIN, None));
        self.env_value = if env_value.is_finite() { env_value } else { 0.0 };

        // Update the modulation matrix cells and sum the sources into each target.
        let sources = [self.lfo_value[0], self.lfo_value[1], self.env_value, self.noise_value];
        let cell_smoothing = (1.0 - (-dt / 0.02).exp()).clamp(0.0, 1.0);
        let mut cells = [0.0; params::param::MATRIX_COUNT];
        for (i, cell) in self.cell_values.iter_mut().enumerate() {
            let p = param::MATRIX_START + i;
            let target_value = if p < param::COUNT { self.params.get(p) } else { 0.0 };
            *cell += (target_value - *cell) * cell_smoothing;
            if let Some(out) = cells.get_mut(i) {
                *out = *cell;
            }
        }
        let mut mods = [0.0; MATRIX_TARGETS];
        for t in 0..MATRIX_TARGETS {
            let mut sum = 0.0;
            for s in 0..MATRIX_SOURCES {
                let i = t * MATRIX_SOURCES + s;
                if let (Some(&cell), Some(&source)) = (cells.get(i), sources.get(s)) {
                    sum += cell * source;
                }
            }
            if let Some(m) = mods.get_mut(t) {
                *m = sum * global_mod;
            }
        }
        self.mods = mods;

        // Build the effective control values.
        let mut stages = [StageControls::default(); 3];
        for (n, stage) in stages.iter_mut().enumerate() {
            let target_base = target::stage(n + 1, 0);
            let stage_on = self.flag(stage_param::ON.get(n).copied().unwrap_or(0));
            let shaper_on = self.flag(stage_param::SHAPER_ON.get(n).copied().unwrap_or(0));
            let shaper_type = self.choice(stage_param::SHAPER_TYPE.get(n).copied().unwrap_or(0));
            let filter_on = self.flag(stage_param::FILTER_ON.get(n).copied().unwrap_or(0));
            let filter_type = self.choice(stage_param::FILTER_TYPE.get(n).copied().unwrap_or(0));
            let filter_pre = self.flag(stage_param::FILTER_PRE.get(n).copied().unwrap_or(0));
            let shaper_amount = self.value(
                stage_param::SHAPER_AMOUNT.get(n).copied().unwrap_or(0),
                Some(target_base + target::STAGE_AMOUNT),
            );
            let shaper_bias = self
                .value(stage_param::SHAPER_BIAS.get(n).copied().unwrap_or(0), Some(target_base + target::STAGE_BIAS));
            let shaper_level_db = self
                .value(stage_param::SHAPER_LEVEL.get(n).copied().unwrap_or(0), Some(target_base + target::STAGE_TRIM));
            let filter_freq = self.value(
                stage_param::FILTER_FREQ.get(n).copied().unwrap_or(0),
                Some(target_base + target::STAGE_FREQUENCY),
            );
            let filter_res = self.value(
                stage_param::FILTER_RES.get(n).copied().unwrap_or(0),
                Some(target_base + target::STAGE_RESONANCE),
            );
            let filter_morph = self
                .value(stage_param::FILTER_MORPH.get(n).copied().unwrap_or(0), Some(target_base + target::STAGE_MORPH));
            let filter_peak_db = self.value(
                stage_param::FILTER_PEAK.get(n).copied().unwrap_or(0),
                Some(target_base + target::STAGE_PEAK_GAIN),
            );
            let filter_gain = stage_filter_gain(filter_type, filter_res, filter_morph);
            let shaper_pre_gain = shapers::pre_gain(shaper_type, shaper_amount);
            let shaper_bias_offset = shapers::bias_offset(shaper_bias);
            *stage = StageControls {
                on: stage_on,
                shaper_on,
                shaper_type,
                shaper_amount,
                shaper_bias,
                shaper_pre_gain,
                shaper_bias_offset,
                shaper_level_gain: db_to_gain_f64(shaper_level_db),
                filter_on,
                filter_type,
                filter_freq,
                filter_res,
                filter_morph,
                filter_peak_db,
                filter_pre,
                filter_gain,
                comb_gain: filter_res.clamp(0.0, 1.0) * 1.09,
                comb_delay: self.sample_rate / (2.0 * filter_freq.clamp(20.0, 20_000.0)),
                hi_quality: self.flag(param::HIQUALITY),
            };
        }

        let feedback_amount = self.value(param::FEEDBACKAMOUNT, Some(target::FEEDBACK_AMOUNT));
        let feedback_time = self.value(param::FEEDBACKTIME, Some(target::FEEDBACK_TIME));
        let feedback_time_mode = self.choice(param::FEEDBACKTIMEMODE);
        let feedback_synced = self.choice(param::FEEDBACKSYNCED);
        let feedback_note = self.integer(param::FEEDBACKNOTE);
        let feedback_frequency = self.value(param::FEEDBACKFREQUENCY, Some(target::FEEDBACK_FREQUENCY));
        let feedback_width = self.value(param::FEEDBACKWIDTH, Some(target::FEEDBACK_BANDWIDTH));
        let feedback_invert = self.flag(param::FEEDBACKINVERT);
        let feedback_gate = self.flag(param::FEEDBACKGATE);
        let feedback_seconds =
            feedback_delay_seconds(feedback_time_mode, feedback_time, feedback_synced, feedback_note, tempo);
        let feedback_delay_frames = (feedback_seconds * self.sample_rate).max(2.0);
        let env_attack = self.value(param::ENVATTACK, None);
        let env_release = self.value(param::ENVRELEASE, None);

        let ctrl = Controls {
            drive_gain: db_to_gain_f64(self.value(param::DRIVE, Some(target::INPUT))),
            tone_amount: self.value(param::TONEAMOUNT, Some(target::TONE_AMOUNT)),
            tone_frequency: self.value(param::TONEFREQUENCY, Some(target::TONE_FREQUENCY)),
            color: self.flag(param::COLOR),
            blend: self.value(param::BLEND, Some(target::BLEND)),
            low_crossover: self.value(param::LOWCROSSOVER, None),
            high_crossover: self.value(param::HIGHCROSSOVER, None),
            routing: self.choice(param::ROUTING),
            stages,
            feedback_amount,
            feedback_frequency,
            feedback_width,
            feedback_invert,
            feedback_gate,
            comp_amount: self.value(param::COMPAMOUNT, None),
            comp_high_pass: self.flag(param::COMPHIGHPASS),
            output_gain: db_to_gain_f64(self.value(param::OUTPUT, Some(target::OUTPUT))),
            mix: self.value(param::MIX, Some(target::DRY_WET)),
            sidechain_on: self.flag(param::SIDECHAINON),
            sidechain_gain: db_to_gain_f64(self.value(param::SIDECHAINGAIN, None)),
            sidechain_mix: self.value(param::SIDECHAINMIX, None),
            env: EnvControls {
                attack: env_attack,
                release: env_release,
                hold: self.flag(param::ENVHOLD),
                frequency: self.value(param::ENVFREQUENCY, None),
                width: self.value(param::ENVWIDTH, None),
                attack_coeff: one_pole_coeff(env_attack.max(1e-5), self.sample_rate),
                release_coeff: one_pole_coeff(env_release.max(1e-5), self.sample_rate),
                hold_frames: (env_attack.max(1e-5) * self.sample_rate).round().min(4_000_000.0) as u32,
            },
        };
        if !self.controls_ready {
            self.feedback_delay_smoother.reset(feedback_delay_frames);
            self.ctrl = ctrl;
            self.target_switches = self.ctrl.switches();
            self.controls_ready = true;
            self.apply_controls(&ctrl);
            return;
        }
        self.feedback_delay_smoother.set_target(feedback_delay_frames);
        let mut ctrl = ctrl;
        let desired = ctrl.switches();
        let active = self.ctrl.switches();
        if desired != active {
            self.target_switches = desired;
            if self.switch_fade.target() > 0.0 {
                self.switch_fade.set_target(0.0);
            }
            ctrl.keep_switches_of(&self.ctrl);
        } else {
            self.target_switches = desired;
            if self.switch_fade.target() < 1.0 {
                self.switch_fade.set_target(1.0);
            }
        }
        let changed = ctrl != self.ctrl;
        self.ctrl = ctrl;
        if changed {
            self.apply_controls(&ctrl);
        }
    }

    /// Clears the filters, delay line and alignment lines that belong to a routing, leaving the
    /// always-running tone, compressor, detector and output history alone.
    fn clear_routing_history(&mut self) {
        for xover in &mut self.crossover_low {
            xover.reset();
        }
        for xover in &mut self.crossover_high {
            xover.reset();
        }
        for xover in &mut self.crossover_low_allpass {
            xover.reset();
        }
        for line in &mut self.feedback_delay {
            line.clear();
        }
        for band in &mut self.feedback_band {
            band.reset();
        }
        for branch in &mut self.align {
            for line in branch {
                line.clear();
            }
        }
    }

    /// Runs the wet fade one sample and, when it reaches zero, applies the queued switches while
    /// the wet path is silent before fading it back in.
    fn step_switch_fade(&mut self) {
        let fade = self.switch_fade.next_value();
        if fade <= 0.0 && self.switch_fade.is_settled() && self.switch_fade.target() <= 0.0 {
            let previous = self.ctrl.switches();
            if self.target_switches != previous {
                let next = self.target_switches;
                if next.routing != previous.routing {
                    for stage in &mut self.stages {
                        for channel in stage {
                            channel.reset();
                        }
                    }
                    self.clear_routing_history();
                } else {
                    for (index, (old, new)) in previous.stages.iter().zip(&next.stages).enumerate() {
                        if old != new
                            && let Some(stage) = self.stages.get_mut(index)
                        {
                            for channel in stage {
                                channel.reset();
                            }
                        }
                    }
                }
                self.ctrl.set_switches(&next);
                let ctrl = self.ctrl;
                self.apply_controls(&ctrl);
                self.switch_fade.set_target(1.0);
            }
        }
    }

    fn apply_controls(&mut self, ctrl: &Controls) {
        let sr = self.sample_rate;
        let hi_quality = ctrl.stages.first().is_some_and(|stage| stage.hi_quality);
        if hi_quality != self.oversampling_active {
            self.oversampling_active = hi_quality;
            for stage in &mut self.stages {
                for channel in stage {
                    channel.oversampler.reset();
                }
            }
        }
        let amount = ctrl.tone_amount.clamp(-1.0, 1.0);
        let tone_freq = ctrl.tone_frequency.clamp(1.0, sr * 0.49);
        let fc = (50.3 * tone_freq.sqrt()).clamp(1.0, sr * 0.49);
        let slope = (0.14 + 0.102 * (tone_freq / 180.0).max(1e-6).log2()).clamp(0.05, 1.0);
        let low_gain = -12.0 * amount;
        let high_gain = 12.0 * amount;
        let low_coeff = Coefficients::low_shelf_with_slope(sr, fc, slope, low_gain);
        let high_coeff = Coefficients::high_shelf_with_slope(sr, fc, slope, high_gain);
        let hp_active = amount >= TONE_HP_MIN_AMOUNT;
        let hp_coeff = if hp_active {
            FirstOrderCoefficients::highpass(sr, 200.0 * amount)
        } else {
            FirstOrderCoefficients::IDENTITY
        };
        let comp_coeff = if hp_active {
            Coefficients::low_shelf_with_slope(sr, 12.6 * amount, 0.5, 48.0)
        } else {
            Coefficients::IDENTITY
        };
        for side in 0..2 {
            self.tone_low[side].set(low_coeff);
            self.tone_high[side].set(high_coeff);
            if !hp_active {
                self.tone_hp[side].reset();
                self.tone_comp[side].reset();
            }
            self.tone_hp[side].set(hp_coeff);
            self.tone_comp[side].set(comp_coeff);
        }

        for side in 0..2 {
            let low = ctrl.low_crossover.clamp(20.0, sr * 0.49);
            let high = ctrl.high_crossover.clamp(20.0, sr * 0.49);
            self.crossover_low[side].set_frequency(sr, low);
            self.crossover_high[side].set_frequency(sr, high);
            self.crossover_low_allpass[side].set_frequency(sr, high);
        }

        for (n, stage) in ctrl.stages.iter().enumerate() {
            let q = (0.5 + 1.93 * stage.filter_res.clamp(0.0, 1.0)).max(0.05);
            let freq = stage.filter_freq.clamp(1.0, sr * 0.49);
            let svf = match stage.filter_type {
                0 => SvfCoefficients::lowpass(sr, freq, q),
                1 => SvfCoefficients::bandpass(sr, freq, q),
                2 => SvfCoefficients::highpass(sr, freq, q),
                3 => SvfCoefficients::notch(sr, freq, q),
                4 => SvfCoefficients::bell(sr, freq, q, stage.filter_peak_db),
                5 => SvfCoefficients::morph(sr, freq, q, stage.filter_morph.clamp(0.0, 1.0)),
                _ => SvfCoefficients::IDENTITY,
            };
            for side in 0..2 {
                if let Some(pair) = self.stages.get_mut(n)
                    && let Some(channel) = pair.get_mut(side)
                {
                    channel.svf.set(svf);
                    if stage.filter_type == 8 {
                        let spread = [0.55, 0.78, 1.0, 1.32];
                        for (k, ap) in channel.allpasses.iter_mut().enumerate() {
                            let f = freq * spread.get(k).copied().unwrap_or(1.0);
                            let aq = 0.6 + 3.0 * stage.filter_res.clamp(0.0, 1.0);
                            ap.set(Coefficients::allpass(sr, f.clamp(20.0, sr * 0.49), aq));
                        }
                    }
                }
            }
        }

        for band in &mut self.feedback_band {
            let q = Coefficients::q_for_octaves(ctrl.feedback_width.clamp(0.5, 9.0));
            band.set(SvfCoefficients::bandpass(sr, ctrl.feedback_frequency.clamp(20.0, sr * 0.49), q));
        }

        for hp in &mut self.comp_highpass {
            if !ctrl.comp_high_pass {
                hp.reset();
            }
            hp.set(if ctrl.comp_high_pass {
                FirstOrderCoefficients::highpass(sr, COMP_SIDECHAIN_HP_HZ)
            } else {
                FirstOrderCoefficients::IDENTITY
            });
        }

        for side in 0..2 {
            if let Some(band) = self.env_band.get_mut(side) {
                let q = Coefficients::q_for_octaves(ctrl.env.width.clamp(0.5, 9.0));
                band.set(SvfCoefficients::bandpass(sr, ctrl.env.frequency.clamp(20.0, sr * 0.49), q));
            }
        }
    }

    #[inline]
    fn process_detector(&mut self, raw: [f64; 2], key: Option<[f64; 2]>, ctrl: &Controls) {
        let mut peak = [0.0; 2];
        for (side, slot) in peak.iter_mut().enumerate() {
            let mut input = raw.get(side).copied().unwrap_or(0.0);
            // An absent key (cleared, switched off, or a plain unkeyed process) falls back to the
            // device's own input, as other keyed built-ins do.
            if ctrl.sidechain_on
                && let Some(key) = key
            {
                let external = key.get(side).copied().unwrap_or(0.0) * ctrl.sidechain_gain;
                let mix = ctrl.sidechain_mix.clamp(0.0, 1.0);
                input = input * (1.0 - mix) + external * mix;
            }
            let filtered = self.env_band.get_mut(side).map_or(0.0, |band| band.process(input));
            *slot = filtered.abs();
        }
        let target = (peak[0] * peak[0]).max(peak[1] * peak[1]);
        if !ctrl.env.hold {
            self.env_hold_frames = 0;
        }
        if target > self.env_follow {
            self.env_hold_frames = if ctrl.env.hold { ctrl.env.hold_frames } else { 0 };
            self.env_follow += (target - self.env_follow) * ctrl.env.attack_coeff;
        } else if self.env_hold_frames > 0 {
            self.env_hold_frames -= 1;
        } else {
            self.env_follow += (target - self.env_follow) * ctrl.env.release_coeff;
        }
        self.env_follow = flush_state(self.env_follow);
    }

    #[inline]
    fn process_stage(&mut self, stage_index: usize, side: usize, x: f64, ctrl: &Controls, time: f64) -> f64 {
        let stage = ctrl.stages.get(stage_index).copied().unwrap_or_default();
        if !stage.on {
            return x;
        }
        let sr = self.sample_rate;
        let frame = self.frame;
        let Some(pair) = self.stages.get_mut(stage_index) else {
            return x;
        };
        let Some(channel) = pair.get_mut(side) else {
            return x;
        };
        let mut y = x;
        if stage.filter_pre && stage.filter_on {
            y = channel.filter(&stage, y, sr);
        }
        if stage.shaper_on {
            y = channel.shape(&stage, side, y, time, frame, sr);
        }
        if !stage.filter_pre && stage.filter_on {
            y = channel.filter(&stage, y, sr);
        }
        y * stage.shaper_level_gain
    }

    fn process_frame(&mut self, raw: [f64; 2], ctrl: &Controls) -> [f64; 2] {
        let time = self.time;
        let l1 = shaper_latency(&ctrl.stages[0]);
        let l2 = shaper_latency(&ctrl.stages[1]);
        let l3 = shaper_latency(&ctrl.stages[2]);
        let (route_latency, loop_latency) = routing_latencies(l1, l2, l3, ctrl.routing);
        if ctrl.routing == ROUTING_SINGLE
            || ctrl.routing == ROUTING_SERIAL
            || ctrl.routing == ROUTING_PARALLEL
            || ctrl.routing == ROUTING_MULTI_BAND
            || ctrl.routing == ROUTING_MID_SIDE
            || ctrl.routing == ROUTING_FEEDBACK
            || ctrl.routing == ROUTING_DELAY
        {
            // The feedback gate follows whether there is input signal.
            let input_peak = raw[0].abs().max(raw[1].abs());
            if !ctrl.feedback_gate || input_peak > 1e-4 {
                self.feedback_gate += (1.0 - self.feedback_gate) * self.feedback_gate_open_coeff;
                self.feedback_gate = flush_state(self.feedback_gate);
            } else {
                let decay = (-1.0 / (2.0 * self.sample_rate)).exp();
                self.feedback_gate = flush_state(self.feedback_gate * decay);
            }
        }

        // Feedback and delay line: read the delayed tap before writing this frame's input.
        // The ending of the previous frame pushed the filtered compressor output into the line,
        // so a sample arrives after exactly the chosen delay once the loop's shaper latency is
        // taken out of the tap.
        let capacity = self.feedback_delay.first().map_or(2.0, |line| line.capacity().max(2.0));
        let delay_frames = self.feedback_delay_smoother.next_value().clamp(2.0, capacity);
        let read_frames = feedback_read_frames(delay_frames, loop_latency, capacity);
        let mut loop_signal = [0.0; 2];
        let mut routing_delayed = [0.0; 2];
        if ctrl.routing != ROUTING_DELAY {
            for side in 0..2 {
                if let Some(line) = self.feedback_delay.get_mut(side) {
                    routing_delayed[side] = f64::from(read_delay(line, read_frames));
                }
                let sign = if ctrl.feedback_invert { -1.0 } else { 1.0 };
                loop_signal[side] = routing_delayed[side] * ctrl.feedback_amount * sign * self.feedback_gate;
            }
        }

        // Input section: Drive, its gentle level limiter, then Tone.
        let mut driven = [0.0; 2];
        for side in 0..2 {
            let feedback_in =
                if ctrl.routing == ROUTING_FEEDBACK || ctrl.routing == ROUTING_DELAY { 0.0 } else { loop_signal[side] };
            driven[side] = (raw[side] + feedback_in) * ctrl.drive_gain;
        }
        let drive_peak = driven[0].abs().max(driven[1].abs());
        let drive_target = drive_peak * drive_peak;
        self.drive_power += (drive_target - self.drive_power) * self.drive_coeff;
        self.drive_power = flush_state(self.drive_power);
        let drive_gain = if self.drive_power > 0.5 {
            let drive_level = 10.0 * (2.0 * self.drive_power).log10();
            let shaped = 2.96 * (1.0 + 0.185 * drive_level).ln();
            db_to_gain_f64(shaped - drive_level)
        } else {
            1.0
        };
        let mut pre = [0.0; 2];
        for side in 0..2 {
            let mut y = driven[side] * drive_gain;
            if let Some(low) = self.tone_low.get_mut(side) {
                y = low.emphasise(y);
            }
            if let Some(high) = self.tone_high.get_mut(side) {
                y = high.emphasise(y);
            }
            if let Some(hp) = self.tone_hp.get_mut(side) {
                y = hp.process(y);
            }
            pre[side] = y;
        }

        let mut routed = [0.0; 2];
        match ctrl.routing {
            ROUTING_SINGLE => {
                for side in 0..2 {
                    routed[side] = self.process_stage(0, side, pre[side], ctrl, time);
                }
            }
            ROUTING_SERIAL => {
                for side in 0..2 {
                    let first = self.process_stage(0, side, pre[side], ctrl, time);
                    let y2 = self.process_stage(1, side, first, ctrl, time);
                    let y1 = delayed(&mut self.align[2][side], first, l2);
                    routed[side] = ctrl.blend * y1 + (1.0 - ctrl.blend) * y2;
                }
            }
            ROUTING_PARALLEL => {
                for side in 0..2 {
                    let y1 = self.process_stage(0, side, pre[side], ctrl, time);
                    let y2 = self.process_stage(1, side, pre[side], ctrl, time);
                    let y1 = delayed(&mut self.align[0][side], y1, route_latency - l1);
                    let y2 = delayed(&mut self.align[1][side], y2, route_latency - l2);
                    routed[side] = ctrl.blend * y1 + (1.0 - ctrl.blend) * y2;
                }
            }
            ROUTING_MULTI_BAND => {
                for side in 0..2 {
                    let (low, rest) = self.crossover_low.get_mut(side).map_or((pre[side], 0.0), |x| x.split(pre[side]));
                    let low = self.crossover_low_allpass.get_mut(side).map_or(low, |ap| ap.allpass(low));
                    let (mid, high) = self.crossover_high.get_mut(side).map_or((rest, 0.0), |x| x.split(rest));
                    let low_out = if ctrl.stages[0].on { self.process_stage(0, side, low, ctrl, time) } else { 0.0 };
                    let mid_out = if ctrl.stages[1].on { self.process_stage(1, side, mid, ctrl, time) } else { 0.0 };
                    let high_out = if ctrl.stages[2].on { self.process_stage(2, side, high, ctrl, time) } else { 0.0 };
                    let low_out = delayed(&mut self.align[0][side], low_out, route_latency - l1);
                    let mid_out = delayed(&mut self.align[1][side], mid_out, route_latency - l2);
                    let high_out = delayed(&mut self.align[2][side], high_out, route_latency - l3);
                    routed[side] = low_out + mid_out + high_out;
                }
            }
            ROUTING_MID_SIDE => {
                let mid = 0.5 * (pre[0] + pre[1]);
                let side = 0.5 * (pre[0] - pre[1]);
                let mid_out = if ctrl.stages[0].on { self.process_stage(0, 0, mid, ctrl, time) } else { mid };
                let side_out = if ctrl.stages[1].on { self.process_stage(1, 1, side, ctrl, time) } else { side };
                let mid_out = delayed(&mut self.align[0][0], mid_out, route_latency - l1);
                let side_out = delayed(&mut self.align[0][1], side_out, route_latency - l2);
                let b = ctrl.blend;
                routed = [b * mid_out + (1.0 - b) * side_out, b * mid_out - (1.0 - b) * side_out];
            }
            ROUTING_FEEDBACK => {
                for side in 0..2 {
                    let y1 = self.process_stage(0, side, pre[side], ctrl, time);
                    let y2 = self.process_stage(1, side, loop_signal[side], ctrl, time);
                    routed[side] = ctrl.blend * y1 + (1.0 - ctrl.blend) * y2;
                }
            }
            ROUTING_DELAY => {
                for side in 0..2 {
                    let y1 = self.process_stage(0, side, pre[side], ctrl, time);
                    let delayed_sample =
                        self.feedback_delay.get_mut(side).map_or(0.0, |line| f64::from(read_delay(line, read_frames)));
                    let y2 = self.process_stage(1, side, delayed_sample, ctrl, time);
                    if let Some(line) = self.feedback_delay.get_mut(side) {
                        let sign = if ctrl.feedback_invert { -1.0 } else { 1.0 };
                        let write = y1 + y2 * ctrl.feedback_amount * sign * self.feedback_gate;
                        line.push(write as f32);
                    }
                    routed[side] = ctrl.blend * y1 + (1.0 - ctrl.blend) * y2;
                }
            }
            _ => {}
        }

        // Mirrored tone compensation and its shelf for positive tone. The inverse and its shelf
        // always advance on the routed signal so enabling Color Compensation starts from the
        // state they would have had while it was on; the result is kept only when it is on.
        for (side, slot) in routed.iter_mut().enumerate() {
            let mut y = *slot;
            if let Some(high) = self.tone_high.get_mut(side) {
                y = high.deemphasise(y);
            }
            if let Some(low) = self.tone_low.get_mut(side) {
                y = low.deemphasise(y);
            }
            if let Some(comp) = self.tone_comp.get_mut(side) {
                y = comp.process(y);
            }
            if ctrl.color {
                *slot = y;
            }
        }

        // Output compressor: stereo-linked detector on a high-passed side-chain.
        let mut detector = [0.0; 2];
        for side in 0..2 {
            let filtered = self.comp_highpass.get_mut(side).map_or(routed[side], |hp| hp.process(routed[side]));
            detector[side] = filtered;
        }
        let peak = detector[0].abs().max(detector[1].abs());
        let target_power = peak * peak;
        self.comp_env += (target_power - self.comp_env) * self.comp_detect_coeff;
        self.comp_env = flush_state(self.comp_env);
        let target_gain_db = if ctrl.comp_amount <= 1e-6 {
            0.0
        } else {
            let level_db = 10.0 * (2.0 * self.comp_env).max(1e-24).log10();
            let threshold = COMP_THRESHOLD_BASE_DB + COMP_THRESHOLD_PER_AMOUNT_DB * ctrl.comp_amount.clamp(0.0, 1.0);
            compression_gain_db(level_db - threshold)
        };
        let gain_coeff =
            if target_gain_db < self.comp_gain_db { self.comp_attack_coeff } else { self.comp_release_coeff };
        self.comp_gain_db += (target_gain_db - self.comp_gain_db) * gain_coeff;
        self.comp_gain_db = flush_state(self.comp_gain_db);
        let mut compressed = if self.comp_gain_db == 0.0 {
            routed
        } else {
            let comp_gain = db_to_gain_f64(self.comp_gain_db);
            [routed[0] * comp_gain, routed[1] * comp_gain]
        };
        if !compressed[0].is_finite() {
            compressed[0] = 0.0;
        }
        if !compressed[1].is_finite() {
            compressed[1] = 0.0;
        }
        // The feedback path is fed after this frame's compression, so the next frame's read
        // delays it by exactly the chosen time.
        if ctrl.routing != ROUTING_DELAY {
            for (side, &level) in compressed.iter().enumerate() {
                let band = self.feedback_band.get_mut(side).map_or(0.0, |filter| filter.process(level));
                if let Some(line) = self.feedback_delay.get_mut(side) {
                    line.push(band as f32);
                }
            }
        }

        // Output gain, hard clip, output DC blocker and Dry/Wet. Dry stays at the fixed reported
        // latency, so changes in the routing's shaper latency never shift it; wet gets the routing
        // alignment and is padded to the same total latency before mixing. The mix control follows
        // that pad too, so its automation takes effect at the same output frame as before.
        let pad = (LATENCY as usize).saturating_sub(route_latency);
        let mix = delayed(&mut self.mix_pad, ctrl.mix.clamp(0.0, 1.0), pad);
        let fade = f64::from(self.switch_fade.current());
        let mut output = [0.0; 2];
        for side in 0..2 {
            let wet = (compressed[side] * ctrl.output_gain).clamp(-1.0, 1.0);
            let wet = self.output_dc.get_mut(side).map_or(wet, |dc| dc.process(wet));
            let dry = delayed(&mut self.dry_align[side], raw[side], LATENCY as usize);
            let wet = delayed(&mut self.output_pad[side], wet, pad) * fade;
            let mixed = dry + (wet - dry) * mix;
            output[side] = if mixed.is_finite() { mixed } else { 0.0 };
        }
        output
    }
}

impl Device for Lion {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        let saved = *self.params.values();
        let mut fresh = Self::at(sample_rate);
        for (index, value) in saved.iter().enumerate() {
            fresh.params.set(index, *value);
        }
        *self = fresh;
        self.reset_state();
        Ok(())
    }

    fn reset(&mut self) {
        self.reset_state();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_none() {
            return;
        }
        if let Some(&slot) = self.slot_of_param.get(index)
            && slot != u8::MAX
        {
            let normalized =
                params::param_infos().get(index).map_or(0.0, |info| info.to_normalized(self.params.get(index)));
            if let Some(smoother) = self.smoothers.get_mut(slot as usize) {
                smoother.set_target(normalized as f32);
            }
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        LATENCY
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        self.process_keyed(context, &[], buffer);
    }

    fn process_keyed(&mut self, context: &ProcessContext, key: &[f32], buffer: &mut [f32]) {
        let key_frames = key.len() / 2;
        for (frame_index, frame) in buffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            if self.control_countdown == 0 {
                self.update_control(context, frame_index);
                self.control_countdown = CONTROL_INTERVAL;
            }
            self.control_countdown = self.control_countdown.saturating_sub(1);
            let raw = [f64::from(frame[0]), f64::from(frame[1])];
            let raw = [if raw[0].is_finite() { raw[0] } else { 0.0 }, if raw[1].is_finite() { raw[1] } else { 0.0 }];
            let key_frame = if frame_index < key_frames {
                let a = key.get(frame_index * 2).copied().unwrap_or(0.0);
                let b = key.get(frame_index * 2 + 1).copied().unwrap_or(0.0);
                let a = f64::from(a);
                let b = f64::from(b);
                Some([if a.is_finite() { a } else { 0.0 }, if b.is_finite() { b } else { 0.0 }])
            } else {
                None
            };
            self.step_switch_fade();
            let ctrl = self.ctrl;
            self.process_detector(raw, key_frame, &ctrl);
            let output = self.process_frame(raw, &ctrl);
            frame[0] = output[0] as f32;
            frame[1] = output[1] as f32;
            self.frame = self.frame.wrapping_add(1);
            self.time = self.frame as f64 / self.sample_rate;
        }
    }
}

/// The one-pole step for time constant `seconds` at `sample_rate`.
fn one_pole_coeff(seconds: f64, sample_rate: f64) -> f64 {
    1.0 - suhina_dsp::smooth::time_constant(seconds, sample_rate)
}

/// Flushes a decaying state away from subnormal values and keeps it finite.
#[inline]
fn flush_state(value: f64) -> f64 {
    if value.is_finite() && value.abs() >= STATE_FLOOR { value } else { 0.0 }
}

/// The factor a Rate matrix target applies to a synced source's rate: a bipolar offset over the
/// normalized 0.01–10 Hz travel (`1000^offset`), limited to one third of the range either way
/// (10× faster or 10× slower). A zero offset leaves the synced rate unchanged, and the factor
/// does not depend on the hidden free Rate setting.
fn synced_rate_scale(offset: f64) -> f64 {
    const RATE_SPAN: f64 = 10.0 / 0.01;
    if offset.is_finite() { RATE_SPAN.powf(offset.clamp(-1.0 / 3.0, 1.0 / 3.0)) } else { 1.0 }
}

/// The oversampler latency a stage adds when High Quality is on and its shaper runs.
#[inline]
fn shaper_latency(stage: &StageControls) -> usize {
    if stage.on && stage.shaper_on && stage.hi_quality { IirOversampler4x::LATENCY as usize } else { 0 }
}

/// The shaper latency of a routing's output branch and of its feedback path, in frames. The
/// output branch sets the routing latency that dry and wet are aligned to; the loop path is the
/// latency between a sample written to the delay line and the same sample returning, which the
/// delay tap takes out so the chosen feedback time stays exact.
fn routing_latencies(l1: usize, l2: usize, l3: usize, routing: usize) -> (usize, usize) {
    match routing {
        ROUTING_SINGLE => (l1, l1),
        ROUTING_SERIAL => (l1 + l2, l1 + l2),
        ROUTING_PARALLEL | ROUTING_MID_SIDE => (l1.max(l2), l1.max(l2)),
        ROUTING_MULTI_BAND => {
            let latency = l1.max(l2).max(l3);
            (latency, latency)
        }
        ROUTING_FEEDBACK | ROUTING_DELAY => (l1, l2),
        _ => (0, 0),
    }
}

/// The tap position for a feedback delay `delay_frames` long whose loop adds `loop_latency`
/// frames: subtracting the loop latency keeps the chosen spacing, down to the shortest
/// interpolated read the delay line supports (one frame).
fn feedback_read_frames(delay_frames: f64, loop_latency: usize, capacity: f64) -> f64 {
    (delay_frames - loop_latency as f64).clamp(1.0, capacity)
}

/// Reads the delay line at `frames`, using cubic Hermite interpolation where it has the taps for
/// it and linear interpolation down to one frame.
#[inline]
fn read_delay(line: &DelayLine, frames: f64) -> f32 {
    if frames >= 2.0 { line.read_hermite(frames) } else { line.read_linear(frames) }
}

/// One sample through a small alignment delay of `frames` frames (0 passes through), keeping the
/// line's history current for later frames.
#[inline]
fn delayed(line: &mut DelayLine, x: f64, frames: usize) -> f64 {
    if frames == 0 {
        line.push(x as f32);
        x
    } else {
        let y = f64::from(line.read(frames));
        line.push(x as f32);
        y
    }
}

fn synced_beats(rate_mode: usize, synced: usize, sixteenth: f64) -> f64 {
    match rate_mode {
        0 => 0.0,
        1..=3 => {
            // The LFO and Noise labels run from 1/64 note to 8 whole notes.
            let divisions = [1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 1.0, 2.0, 4.0, 8.0];
            let base = 4.0 * divisions.get(synced).copied().unwrap_or(1.0 / 4.0);
            match rate_mode {
                2 => base * 2.0 / 3.0,
                3 => base * 1.5,
                _ => base,
            }
        }
        4 => (sixteenth.clamp(1.0, 64.0) * 0.25).max(0.01),
        _ => 1.0,
    }
}

fn synced_rate_hz(beats: f64, tempo: f64) -> f64 {
    let beats = if beats.is_finite() { beats.max(1e-6) } else { 1.0 };
    let rate = tempo / (60.0 * beats);
    if rate.is_finite() { rate.max(1e-6) } else { 1.0 }
}

/// The phase of a synced source locked to `song_beat`. The base phase follows the song's beat
/// position; a rate ratio adds a phase offset integrated over time, so changing the ratio changes
/// the rate smoothly instead of jumping. `None` when the transport is not playing a usable
/// position, letting the caller free-run from its own phase.
#[allow(clippy::too_many_arguments)]
fn synced_phase(
    phase: &mut f64,
    offset: &mut f64,
    song_beat: Option<f64>,
    beats: f64,
    base_hz: f64,
    rate_scale: f64,
    dt: f64,
) -> Option<f64> {
    let beat = song_beat?;
    let beats = if beats.is_finite() { beats.max(1e-6) } else { 1e-6 };
    let base = if base_hz.is_finite() { base_hz } else { 0.0 };
    let scale = if rate_scale.is_finite() { rate_scale } else { 1.0 };
    let base_cycles = beat / beats;
    if !base_cycles.is_finite() {
        return None;
    }
    *offset += (scale - 1.0) * base * dt;
    if !offset.is_finite() {
        *offset = 0.0;
    }
    let locked = base_cycles + *offset;
    if !locked.is_finite() {
        return None;
    }
    *phase = locked;
    Some(locked)
}

/// Gain reduction in dB for `over` decibels above the threshold: zero below the knee, a quadratic
/// entry through the knee and the compressor's slope above it.
fn compression_gain_db(over: f64) -> f64 {
    let knee = COMP_KNEE_DB * 0.5;
    if over <= -knee {
        0.0
    } else if over >= knee {
        -COMP_SLOPE * over
    } else {
        -COMP_SLOPE * (over + knee).powi(2) / (2.0 * COMP_KNEE_DB)
    }
}

fn feedback_delay_seconds(mode: usize, time: f64, synced: usize, note: f64, tempo: f64) -> f64 {
    let seconds = match mode {
        1..=3 => {
            let divisions = [1.0 / 128.0, 1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0, 1.0 / 2.0, 1.0];
            let beats = 4.0 * divisions.get(synced).copied().unwrap_or(1.0 / 16.0);
            let beats = match mode {
                2 => beats * 2.0 / 3.0,
                3 => beats * 1.5,
                _ => beats,
            };
            beats * 60.0 / tempo.max(0.001)
        }
        4 => {
            let midi = note.clamp(-12.0, 127.0);
            let frequency = A4_HZ * 2.0f64.powf((midi - 69.0) / 12.0);
            if frequency.is_finite() && frequency > 0.0 { 1.0 / frequency } else { time }
        }
        _ => time,
    };
    if seconds.is_finite() { seconds.clamp(0.0005, MAX_DELAY_SECONDS) } else { 0.0182 }
}

/// The waveform of an LFO at `cycles`, with its morph amount.
fn lfo_wave(wave: usize, cycles: f64, morph: f64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let shape = match wave {
        1 => Shape::Triangle,
        2 => Shape::Square,
        3 => Shape::SawUp,
        4 => Shape::SawDown,
        _ => Shape::Sine,
    };
    let morph = if morph.is_finite() { morph.clamp(-1.0, 1.0) } else { 0.0 };
    let phase = cycles - cycles.floor();
    let warped = if morph.abs() > 1e-9 {
        // Keep the warp slope below one so the phase never folds backward at ±100 % Morph.
        const MAX_WARP: f64 = 0.159;
        let shift = (0.16 * morph).clamp(-MAX_WARP, MAX_WARP) * (std::f64::consts::TAU * phase).sin();
        let p = phase + shift;
        p - p.floor()
    } else {
        phase
    };
    let base = match wave {
        3 | 4 => (lfo::wave(shape, warped) * 0.5 + 0.5).clamp(0.0, 1.0),
        _ => lfo::wave(shape, warped),
    };
    if morph.abs() <= 1e-9 {
        return base;
    }
    if morph > 0.0 {
        // Sharpen the waveform toward a bounded pulse.
        let gain = 1.0 + 3.0 * morph;
        Curve::Soft.asymmetric((base * gain).clamp(-8.0, 8.0), 0.0)
    } else {
        base * (1.0 + 0.5 * morph)
    }
}
