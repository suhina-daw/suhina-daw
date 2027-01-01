// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chroma: a characterful, saturation-forward stereo limiter (docs/spec/chroma.md).
//!
//! Signal path per frame:
//!
//! ```text
//! input ─► Loudness ─► Color tilt ─► Saturation (2x) ─► lookahead delay ─► gain ─┐
//!                                                                              ├─► Ceiling ─► Halo ─► Residual ─► out
//! input (delayed by the same latency) ─────────────────────────────────────────┘
//! ```
//!
//! **Dynamics.** Loudness drives the input in decibels. The tilt filters Color the signal before
//! the waveshaper, then the smooth asymmetric saturation curve runs at twice the sample rate,
//! followed by a DC blocker. A textbook lookahead limiter watches the post-saturation peak: the
//! smallest gain needed over the lookahead window, released with the Release time constant and
//! averaged over the window, is applied to the delayed signal so a peak arrives already turned
//! down by exactly the gain it needs. The Ceiling then bounds the wet path and, at the very end,
//! catches any residual or halo overshoot so no output sample leaves above it.
//!
//! **Halo and Freeze.** Halo is a windowed grain cloud reading a short history of the limited
//! signal; it blurs and smears what is playing without delaying the direct signal. Freeze latches
//! a second copy of that history, continuing its grains while the input is ignored, and crossfades
//! between the live and held clouds when toggled on and off.
//!
//! **Latency.** The lookahead is [`LOOKAHEAD_SECONDS`] (2.50 ms, rounded up to whole frames) and
//! the saturation half-band adds [`IirOversampler2x::LATENCY`] frames, so [`Chroma::latency`]
//! reports both. The dry path runs through an identity copy of the same half-band oversampler
//! and the lookahead delay, so its phase tracks the wet path across the band. Input that is not a
//! number becomes silence, and every state is cleared without allocating on `reset`.

pub mod panel;

mod halo;

use halo::StereoHalo;
use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, ParamBank, ParamInfo, ProcessContext, Role,
    Scale, Unit, check_sample_rate,
};
use suhina_dsp::gain::{db_to_gain, db_to_gain_f64};
use suhina_dsp::shape::Curve;
use suhina_dsp::{
    DcBlocker, FirstOrder, FirstOrderCoefficients, IirOversampler2x, LookaheadLimiter, Smoother, time_constant,
};

/// The limiter's lookahead in seconds (2.50 ms), reported through [`Chroma::latency`] together
/// with the saturation oversampler's delay.
pub const LOOKAHEAD_SECONDS: f64 = 0.0025;
/// Ramp for continuous parameter changes that would otherwise step, in seconds.
pub const RAMP_SECONDS: f64 = 0.02;
/// Ramp for Halo amount changes, in seconds.
pub const HALO_RAMP_SECONDS: f64 = 0.03;
/// Ramp for the Freeze crossfade, in seconds.
pub const FREEZE_RAMP_SECONDS: f64 = 0.03;
/// The largest Color tilt, in decibels, at Color ±1.
pub const COLOR_TILT_DB: f64 = 8.0;
/// The center frequency the Color tilt balances around, in hertz.
pub const COLOR_PIVOT_HZ: f64 = 900.0;
/// How far Saturation drives the waveshaper at 100 %, as an addition to unity gain.
pub const SATURATION_DRIVE: f64 = 4.0;
/// Makeup applied inside the saturation curve at 100 %, keeping its average level near unity.
pub const SATURATION_MAKEUP: f64 = 1.1;
/// Asymmetry of the saturation curve: enough even harmonics for warmth without a hard edge.
pub const SATURATION_BIAS: f64 = 0.18;
/// Frames between Color filter coefficient updates while Color moves.
const COLOR_RETUNE_FRAMES: u32 = 16;
/// How fast the panel's gain-reduction and output peaks fall back, in seconds.
const METER_FALL_SECONDS: f64 = 0.18;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const LOUDNESS: usize = 0;
    pub const SATURATION: usize = 1;
    pub const COLOR: usize = 2;
    pub const RELEASE: usize = 3;
    pub const CEILING: usize = 4;
    pub const HALO: usize = 5;
    pub const FREEZE: usize = 6;
    pub const RESIDUAL: usize = 7;
    pub(crate) const COUNT: usize = 8;
}

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::continuous("loudness", "Loudness", (-12.0, 24.0), 4.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("saturation", "Saturation", (0.0, 1.0), 0.35, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("color", "Color", (-1.0, 1.0), 0.25, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("release", "Release", (0.005, 1.0), 0.25, Unit::Seconds, Scale::Logarithmic),
    ParamInfo::continuous("ceiling", "Ceiling", (-12.0, 0.0), -0.3, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("halo", "Halo", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("freeze", "Freeze", false),
    ParamInfo::continuous("residual", "Residual", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("chroma", "Chroma", Role::Effect, &PARAMS);

/// What the device hands its panel after each block (`Device::readouts`, `docs/spec/chroma.md`).
pub mod readout {
    /// Gain reduction now, in decibels (0 to 24, a falling peak), for the arc meter.
    pub const GAIN_REDUCTION: usize = 0;
    /// Output peak, in dBFS (−60 to 0, a falling peak), for the ceiling meter.
    pub const OUTPUT: usize = 1;
    /// The Ceiling parameter, in dB, for the meter's ceiling marker.
    pub const CEILING: usize = 2;
    /// The Freeze crossfade's position: 0 live, 1 held.
    pub const FREEZE: usize = 3;
}

/// Lookahead in frames at `sample_rate`: [`LOOKAHEAD_SECONDS`] rounded up, at least one.
pub fn lookahead_frames(sample_rate: f64) -> usize {
    let frames = (LOOKAHEAD_SECONDS * sample_rate - 1e-6).ceil();
    if frames.is_finite() && frames >= 1.0 { (frames as usize).min(1 << 16) } else { 1 }
}

/// Total added latency in frames at `sample_rate`: the lookahead plus the saturation
/// oversampler's whole-frame delay. This is what [`Device::latency`] reports.
pub fn latency_frames(sample_rate: f64) -> usize {
    lookahead_frames(sample_rate).saturating_add(IirOversampler2x::LATENCY as usize)
}

/// The saturation curve at `v` for `saturation` from 0 to 1. At 0 it is the identity; above it,
/// drives an asymmetric `tanh` and mixes the result in with makeup, giving both odd and even
/// harmonics. Non-finite input becomes silence.
#[inline]
pub fn saturation_curve(v: f64, saturation: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let amount = if saturation.is_finite() { saturation.clamp(0.0, 1.0) } else { 0.0 };
    if amount <= 0.0 {
        return v;
    }
    let x = v.clamp(-1.0e6, 1.0e6);
    let drive = 1.0 + SATURATION_DRIVE * amount;
    let makeup = 1.0 + SATURATION_MAKEUP * amount;
    let shaped = Curve::Soft.asymmetric(x * drive, SATURATION_BIAS) / drive * makeup;
    x + amount * (shaped - x)
}

/// One side's zero-latency Color filters and oversampled saturation path.
#[derive(Clone, Copy)]
struct Path {
    low_shelf: FirstOrder,
    high_shelf: FirstOrder,
    oversampler: IirOversampler2x,
    dc: DcBlocker,
}

impl Path {
    fn new(sample_rate: f64) -> Self {
        Self {
            low_shelf: FirstOrder::new(FirstOrderCoefficients::IDENTITY),
            high_shelf: FirstOrder::new(FirstOrderCoefficients::IDENTITY),
            oversampler: IirOversampler2x::new(),
            dc: DcBlocker::new(sample_rate),
        }
    }

    /// Sets the two tilt shelves for `color` from −1 (warm) to +1 (bright). The state is kept so
    /// retuning while running does not click.
    fn set_color(&mut self, sample_rate: f64, color: f64) {
        let color = if color.is_finite() { color.clamp(-1.0, 1.0) } else { 0.0 };
        let tilt = color * COLOR_TILT_DB;
        self.low_shelf.set(FirstOrderCoefficients::low_shelf(sample_rate, COLOR_PIVOT_HZ, db_to_gain_f64(-tilt)));
        self.high_shelf.set(FirstOrderCoefficients::high_shelf(sample_rate, COLOR_PIVOT_HZ, db_to_gain_f64(tilt)));
    }

    /// Color, saturation at twice the rate, the DC blocker and the saturation latency.
    #[inline]
    fn process(&mut self, x: f64, saturation: f64) -> f64 {
        let colored = self.high_shelf.process(self.low_shelf.process(x));
        let shaped = self.oversampler.process(colored, |sample| saturation_curve(sample, saturation));
        self.dc.process(shaped)
    }
}

pub struct Chroma {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    loudness: Smoother,
    saturation: Smoother,
    color: Smoother,
    ceiling: Smoother,
    halo_amount: Smoother,
    residual: Smoother,
    paths: [Path; 2],
    limiter: LookaheadLimiter,
    halo: StereoHalo,
    /// The dry path's identity oversampler, matching the wet path's phase.
    dry_oversampler: [IirOversampler2x; 2],
    /// Oversampled dry input delayed by the lookahead for the Residual blend.
    dry: Vec<[f32; 2]>,
    dry_at: usize,
    lookahead: usize,
    total_latency: usize,
    /// Frames until the next Color filter retune while Color glides.
    retune_in: u32,
    /// The Color value the filters were last tuned for.
    tuned_color: f32,
    /// Gain reduction and output peak followers for the panel's meters, and their fall factor.
    meter_gr: f64,
    meter_out: f64,
    meter_fall: f64,
    readouts: [f32; MAX_READOUTS],
}

impl Default for Chroma {
    fn default() -> Self {
        Self::new()
    }
}

impl Chroma {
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
        let lookahead = lookahead_frames(sample_rate);
        let total_latency = latency_frames(sample_rate);
        let mut chroma = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            loudness: Smoother::new(1.0, 1),
            saturation: Smoother::new(0.0, 1),
            color: Smoother::new(0.0, 1),
            ceiling: Smoother::new(1.0, 1),
            halo_amount: Smoother::new(0.0, 1),
            residual: Smoother::new(1.0, 1),
            paths: [Path::new(sample_rate); 2],
            limiter: LookaheadLimiter::new(lookahead),
            halo: StereoHalo::new(sample_rate),
            dry_oversampler: [IirOversampler2x::new(); 2],
            dry: vec![[0.0; 2]; lookahead.max(1)],
            dry_at: 0,
            lookahead,
            total_latency,
            retune_in: 0,
            tuned_color: 0.0,
            meter_gr: 0.0,
            meter_out: 0.0,
            meter_fall: time_constant(METER_FALL_SECONDS, sample_rate),
            readouts: [0.0; MAX_READOUTS],
        };
        chroma.rebuild();
        chroma
    }

    /// The gain reduction applied to the last frame that came out, in decibels (zero or
    /// positive), for a meter or a test.
    pub fn gain_reduction_db(&self) -> f64 {
        self.limiter.gain_reduction_db()
    }

    /// How far the Freeze crossfade currently is from live (0) to held (1).
    pub fn freeze_crossfade(&self) -> f32 {
        self.halo.freeze_mix()
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn targets_loudness(&self) -> f32 {
        db_to_gain(self.value(param::LOUDNESS) as f32)
    }

    fn targets_ceiling(&self) -> f32 {
        db_to_gain(self.value(param::CEILING) as f32)
    }

    fn tune_color(&mut self, color: f64) {
        let sample_rate = self.sample_rate;
        let color = if color.is_finite() { color.clamp(-1.0, 1.0) } else { 0.0 };
        for path in &mut self.paths {
            path.set_color(sample_rate, color);
        }
        self.tuned_color = color as f32;
    }

    /// Smoothers, filters, limiter, halo and meters at their parameters for `sample_rate`.
    /// Clears every state and never allocates.
    fn rebuild(&mut self) {
        let sample_rate = self.sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sample_rate);
        let halo_ramp = Smoother::ramp_frames(HALO_RAMP_SECONDS, sample_rate);
        let release = self.value(param::RELEASE);
        let color = self.value(param::COLOR);
        let freeze = self.params.on(param::FREEZE);
        self.loudness.set_ramp(ramp);
        self.loudness.reset(self.targets_loudness());
        self.saturation.set_ramp(ramp);
        self.saturation.reset(self.value(param::SATURATION) as f32);
        self.color.set_ramp(ramp);
        self.color.reset(color as f32);
        self.ceiling.set_ramp(ramp);
        self.ceiling.reset(self.targets_ceiling());
        self.halo_amount.set_ramp(halo_ramp);
        self.halo_amount.reset(self.value(param::HALO) as f32);
        self.residual.set_ramp(ramp);
        self.residual.reset(self.value(param::RESIDUAL) as f32);

        self.paths = [Path::new(sample_rate); 2];
        self.tune_color(color);
        self.limiter.reset(release, sample_rate);
        self.halo.reset(freeze);
        self.dry_oversampler = [IirOversampler2x::new(); 2];
        self.dry.fill([0.0; 2]);
        self.dry_at = 0;
        self.retune_in = 0;
        self.tuned_color = color as f32;
        self.meter_gr = 0.0;
        self.meter_out = 0.0;
        self.meter_fall = time_constant(METER_FALL_SECONDS, sample_rate);
        self.readouts = [0.0; MAX_READOUTS];
        self.readouts[readout::GAIN_REDUCTION] = 0.0;
        self.readouts[readout::OUTPUT] = -60.0;
        self.readouts[readout::CEILING] = self.value(param::CEILING) as f32;
        self.readouts[readout::FREEZE] = if freeze { 1.0 } else { 0.0 };
    }

    /// Rebuilds the rate-dependent buffers for `sample_rate`. Allocates: called from `with_rate`
    /// and `prepare`, never from `reset` or `process`.
    fn allocate(&mut self, sample_rate: f64) {
        self.lookahead = lookahead_frames(sample_rate);
        self.total_latency = latency_frames(sample_rate);
        self.paths = [Path::new(sample_rate); 2];
        self.limiter = LookaheadLimiter::new(self.lookahead);
        self.halo = StereoHalo::new(sample_rate);
        self.dry_oversampler = [IirOversampler2x::new(); 2];
        self.dry = vec![[0.0; 2]; self.lookahead.max(1)];
    }
}

impl Device for Chroma {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;
        self.allocate(sample_rate);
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
        match index {
            param::LOUDNESS => self.loudness.set_target(self.targets_loudness()),
            param::SATURATION => self.saturation.set_target(self.value(param::SATURATION) as f32),
            param::COLOR => {
                self.color.set_target(self.value(param::COLOR) as f32);
                self.retune_in = 0;
            }
            param::RELEASE => self.limiter.set_release(self.value(param::RELEASE), self.sample_rate),
            param::CEILING => self.ceiling.set_target(self.targets_ceiling()),
            param::HALO => self.halo_amount.set_target(self.value(param::HALO) as f32),
            param::FREEZE => self.halo.set_freeze_target(self.params.on(param::FREEZE)),
            param::RESIDUAL => self.residual.set_target(self.value(param::RESIDUAL) as f32),
            _ => {}
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        u32::try_from(self.total_latency).unwrap_or(u32::MAX)
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        Some(self.readouts)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        let freeze_on = self.params.on(param::FREEZE);
        let dry_len = self.dry.len();
        let ceiling_fallback = f64::from(db_to_gain(self.value(param::CEILING) as f32));
        for frame in buffer.as_chunks_mut::<2>().0 {
            let loudness = f64::from(self.loudness.next_value());
            let saturation = f64::from(self.saturation.next_value());
            let color = f64::from(self.color.next_value());
            let ceiling = f64::from(self.ceiling.next_value());
            let halo_amount = f64::from(self.halo_amount.next_value());
            let residual = f64::from(self.residual.next_value());

            // Retune Color every 16 frames while it glides, and once on its exact target.
            if !self.color.is_settled() {
                if self.retune_in == 0 {
                    self.tune_color(color);
                    self.retune_in = COLOR_RETUNE_FRAMES - 1;
                } else {
                    self.retune_in -= 1;
                }
            } else if self.tuned_color != self.color.current() {
                self.tune_color(color);
                self.retune_in = 0;
            }

            let input_f32 = [frame[0], frame[1]];
            let mut input = [0.0f64; 2];
            for (slot, value) in input.iter_mut().zip(input_f32) {
                let value = f64::from(value);
                *slot = if value.is_finite() { value } else { 0.0 };
            }

            let mut shaped = [0.0f64; 2];
            for (side, value) in shaped.iter_mut().enumerate() {
                let x = input[side] * loudness;
                *value = self.paths.get_mut(side).map_or(0.0, |path| path.process(x, saturation));
                if !value.is_finite() {
                    *value = 0.0;
                }
            }

            let ceiling_f64 = if ceiling.is_finite() { ceiling.clamp(1.0e-4, 1.0) } else { ceiling_fallback };
            let (limited, gain) = self.limiter.process(shaped, ceiling_f64);
            let halo_out = self.halo.process(limited, freeze_on);
            let halo_share = 0.5 * halo_amount.clamp(0.0, 1.0);
            let mut wet = [0.0f64; 2];
            for (slot, (limited, haloed)) in wet.iter_mut().zip(limited.into_iter().zip(halo_out)) {
                *slot = limited * (1.0 - halo_share) + haloed * halo_share;
            }

            let dry_now = [
                self.dry_oversampler
                    .get_mut(0)
                    .map_or(0.0, |oversampler| oversampler.process(input[0], |sample| sample)) as f32,
                self.dry_oversampler
                    .get_mut(1)
                    .map_or(0.0, |oversampler| oversampler.process(input[1], |sample| sample)) as f32,
            ];
            let dry_at = self.dry_at;
            let dry_delayed = self.dry.get(dry_at).copied().unwrap_or([0.0; 2]);
            if let Some(slot) = self.dry.get_mut(dry_at) {
                *slot = [
                    if dry_now[0].is_finite() { dry_now[0] } else { 0.0 },
                    if dry_now[1].is_finite() { dry_now[1] } else { 0.0 },
                ];
            }
            if dry_len > 0 {
                self.dry_at = (dry_at + 1) % dry_len;
            }

            let residual = residual.clamp(0.0, 1.0);
            let mut peak = 0.0f64;
            for (side, &wet_sample) in wet.iter().enumerate() {
                let delayed = f64::from(dry_delayed.get(side).copied().unwrap_or(0.0));
                let mixed = delayed * (1.0 - residual) + wet_sample * residual;
                let y = if mixed.is_finite() { mixed.clamp(-ceiling_f64, ceiling_f64) } else { 0.0 };
                if let Some(sample) = frame.get_mut(side) {
                    *sample = y as f32;
                }
                peak = peak.max(y.abs());
            }

            let reduction = if gain > 0.0 && gain < 1.0 { (-20.0 * gain.log10()).clamp(0.0, 24.0) } else { 0.0 };
            self.meter_gr = reduction.max(self.meter_gr * self.meter_fall);
            self.meter_out = peak.max(self.meter_out * self.meter_fall);
        }

        let gr = if self.meter_gr.is_finite() { self.meter_gr.clamp(0.0, 24.0) } else { 0.0 };
        let output = if self.meter_out.is_finite() && self.meter_out > 1.0e-6 {
            (20.0 * self.meter_out.log10()).clamp(-60.0, 0.0)
        } else {
            -60.0
        };
        self.readouts[readout::GAIN_REDUCTION] = gr as f32;
        self.readouts[readout::OUTPUT] = output as f32;
        self.readouts[readout::CEILING] = self.value(param::CEILING) as f32;
        self.readouts[readout::FREEZE] = self.halo.freeze_mix().clamp(0.0, 1.0);
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
