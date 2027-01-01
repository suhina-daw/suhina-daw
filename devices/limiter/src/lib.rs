// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Limiter: a stereo-linked brickwall peak limiter with a short lookahead.
//!
//! The threshold works as a drive: the input is raised by `ceiling - threshold` decibels, so a
//! peak at the threshold comes out at the ceiling, and nothing comes out above the ceiling.
//! Per frame, the gain needed to keep the louder side at the ceiling is worked out as the
//! frame goes into a delay line [`LOOKAHEAD_SECONDS`] long. The gain that is applied is the
//! smallest needed gain in the lookahead window, let back up with the release time (a time
//! constant), then averaged over the window. Every gain averaged for a frame is at or below
//! the gain that frame needs, so the average is too: the gain starts to fall a whole window
//! before a peak and reaches what the peak needs exactly when it comes out, a smooth fade
//! instead of a clip. A final clip at the ceiling only catches rounding and a ceiling moving
//! down while frames are in the delay line. This is the textbook lookahead design (a sliding
//! minimum and a moving average); the code is our own.
//!
//! The device always reports [`Limiter::latency`] frames: the lookahead, rounded up to whole
//! frames at the sample rate. Under the threshold the output is the input delayed exactly,
//! times the drive.

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::gain::db_to_gain;
use suhina_dsp::{LookaheadLimiter, Smoother};

/// How far ahead the limiter looks, in seconds.
pub const LOOKAHEAD_SECONDS: f64 = 0.0015;
/// Ramp for threshold and ceiling changes.
pub const RAMP_SECONDS: f64 = 0.02;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const THRESHOLD: usize = 0;
    pub const CEILING: usize = 1;
    pub const RELEASE: usize = 2;
    pub(crate) const COUNT: usize = 3;
}

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::continuous("threshold", "Threshold", (-30.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("ceiling", "Ceiling", (-12.0, 0.0), -0.3, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("release", "Release", (0.001, 1.0), 0.05, Unit::Seconds, Scale::Logarithmic),
];

pub static INFO: DeviceInfo = DeviceInfo::new("limiter", "Limiter", Role::Effect, &PARAMS);

/// Lookahead in frames at `sample_rate`: [`LOOKAHEAD_SECONDS`] rounded up, at least one.
pub fn lookahead_frames(sample_rate: f64) -> usize {
    // The small margin keeps a product such as 144.00000000000003 from rounding up a frame.
    let frames = (LOOKAHEAD_SECONDS * sample_rate - 1e-6).ceil();
    if frames.is_finite() && frames >= 1.0 { (frames as usize).min(1 << 16) } else { 1 }
}

pub struct Limiter {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    /// Linear gain into the limiter (`ceiling - threshold` dB).
    drive: Smoother,
    /// The ceiling as a linear level.
    ceiling: Smoother,
    /// The shared lookahead limiter: its lookahead is the device's latency.
    limiter: LookaheadLimiter,
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

impl Limiter {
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
        let mut limiter = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            drive: Smoother::new(1.0, 1),
            ceiling: Smoother::new(1.0, 1),
            limiter: LookaheadLimiter::new(lookahead_frames(sample_rate)),
        };
        limiter.rebuild();
        limiter
    }

    /// The gain reduction applied to the last frame that came out, in decibels (zero or
    /// positive), for a meter.
    pub fn gain_reduction_db(&self) -> f64 {
        self.limiter.gain_reduction_db()
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn targets(&self) -> [f32; 2] {
        let (threshold, ceiling) = (self.value(param::THRESHOLD), self.value(param::CEILING));
        [db_to_gain((ceiling - threshold) as f32), db_to_gain(ceiling as f32)]
    }

    /// Smoothers and limiter at their values, every state cleared. Does not allocate.
    fn rebuild(&mut self) {
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, self.sample_rate);
        let [drive, ceiling] = self.targets();
        for (smoother, target) in [(&mut self.drive, drive), (&mut self.ceiling, ceiling)] {
            smoother.set_ramp(ramp);
            smoother.reset(target);
        }
        self.limiter.reset(self.value(param::RELEASE), self.sample_rate);
    }
}

impl Device for Limiter {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        self.sample_rate = sample_rate;
        self.limiter = LookaheadLimiter::new(lookahead_frames(sample_rate));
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
        let [drive, ceiling] = self.targets();
        self.drive.set_target(drive);
        self.ceiling.set_target(ceiling);
        if index == param::RELEASE {
            self.limiter.set_release(self.value(param::RELEASE), self.sample_rate);
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        u32::try_from(self.limiter.latency()).unwrap_or(u32::MAX)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let drive = self.drive.next_value();
            let ceiling = self.ceiling.next_value();
            // Raised input; anything that is not a number goes in as silence.
            let raised = frame.map(|s| {
                let x = s * drive;
                if x.is_finite() { x } else { 0.0 }
            });
            let (limited, _) = self.limiter.process([f64::from(raised[0]), f64::from(raised[1])], f64::from(ceiling));
            for (sample, x) in frame.iter_mut().zip(limited) {
                *sample = x as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests;
