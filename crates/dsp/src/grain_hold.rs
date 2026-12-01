// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A held note carried past its recording by grains of its own held part
//! (`docs/spec/instrument-grain-hold.md`): the material (every harmonic's level and stereo phase
//! per control frame, the pitch in cents, the feature grains are matched on, which frames may
//! start a grain, and the residual per channel), its encoding `SHMGRAN1`, and in [`voice`] the
//! generator a note plays.

pub mod voice;

use std::f64::consts::{PI, TAU};

/// Harmonics at most, as for the continuation.
pub const MAX_PARTIALS: usize = 160;
/// Control frames at most, and the material's shortest and longest length in seconds.
pub const MAX_FRAMES: usize = 2000;
pub const MIN_SECONDS: f64 = 0.3;
pub const MAX_SECONDS: f64 = 4.5;
/// The encoding's size at most.
pub const MAX_BYTES: usize = 8 << 20;
/// A level's step in dB and its floor.
pub const LEVEL_STEP_DB: f64 = 1.0 / 128.0;
pub const LEVEL_FLOOR_DB: f64 = -127.0;
/// A grain's length, the time between grains and so the crossfade, in seconds.
pub const GRAIN_SECONDS: f64 = 0.25;
pub const HOP_SECONDS: f64 = 0.17;
pub const CROSSFADE_SECONDS: f64 = GRAIN_SECONDS - HOP_SECONDS;
/// The best candidates one grain is drawn from, and how far apart they are at least.
pub const CHOICES: usize = 8;
pub const SPACING_SECONDS: f64 = 0.05;

pub const MAGIC: &[u8; 8] = b"SHMGRAN1";
pub const VERSION: u16 = 1;
const HEADER: usize = 16;
/// The largest stored start phase: pi rounded down to an `f32`.
const PHASE_LIMIT: f32 = 3.141_592_5;
const SCALARS: usize = 8;

/// The material of a grain hold, as stored: levels, stereo phases and residual quantized.
#[derive(Debug, Clone, PartialEq)]
pub struct GrainHold {
    pub recording_rate: f32,
    /// The mean pitch the cents count from.
    pub f0: f32,
    /// Control frames per second.
    pub frame_rate: f32,
    /// Where the material starts and where the join is, in seconds of the recording.
    pub material_start: f32,
    pub join: f32,
    /// The pitch track's phase at the join, 0..2 pi.
    pub join_phase: f32,
    /// What a residual sample of each channel is multiplied by (the second 0 for mono).
    pub residual_scale: [f32; 2],
    /// 1 or 2.
    pub channels: usize,
    pub harmonics: usize,
    pub frames: usize,
    pub cents: Vec<f32>,
    pub feature: Vec<f32>,
    /// 0 or 1: whether a grain may start at the frame.
    pub eligible: Vec<u8>,
    /// Each harmonic's phase at the join.
    pub start_phase: Vec<f32>,
    /// Per channel, harmonic and frame, in [`LEVEL_STEP_DB`].
    pub levels: Vec<i16>,
    /// For two channels, per channel, harmonic and frame, in `pi / 32767`; empty for one.
    pub phases: Vec<i16>,
    /// Per channel, at the recording's rate.
    pub residual: Vec<i16>,
}

/// Why grains do not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrainHoldError(pub &'static str);

impl std::fmt::Display for GrainHoldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for GrainHoldError {}

/// What the analysis measured, unquantized: the input of [`GrainHold::quantize`].
#[derive(Debug, Clone, Default)]
pub struct Measured {
    pub recording_rate: f64,
    pub f0: f64,
    pub frame_rate: f64,
    pub material_start: f64,
    pub join: f64,
    pub join_phase: f64,
    pub cents: Vec<f64>,
    pub feature: Vec<f64>,
    pub eligible: Vec<bool>,
    pub start_phase: Vec<f64>,
    /// Per channel, per harmonic, per frame, in dB.
    pub levels_db: Vec<Vec<Vec<f64>>>,
    /// For two channels, per channel, per harmonic, per frame, in radians; empty for one.
    pub phases: Vec<Vec<Vec<f64>>>,
    /// Per channel.
    pub residual: Vec<Vec<f64>>,
}

impl GrainHold {
    /// Quantizes what the analysis measured and validates it.
    pub fn quantize(m: &Measured) -> Result<Self, GrainHoldError> {
        let bad = GrainHoldError("grain material out of bounds");
        let channels = m.levels_db.len();
        let harmonics = m.levels_db.first().map_or(0, Vec::len);
        let frames = m.cents.len();
        if m.residual.len() != channels || m.start_phase.len() != harmonics {
            return Err(bad);
        }
        if channels == 2 && m.phases.len() != 2 || channels == 1 && !m.phases.is_empty() {
            return Err(bad);
        }
        let level = |db: f64| {
            let db = if db.is_finite() { db.clamp(LEVEL_FLOOR_DB, 255.0) } else { LEVEL_FLOOR_DB };
            (db / LEVEL_STEP_DB).round() as i16
        };
        let angle = |a: f64| {
            let a = if a.is_finite() { (a + PI).rem_euclid(TAU) - PI } else { 0.0 };
            (a / PI * 32767.0).round().clamp(-32767.0, 32767.0) as i16
        };
        let mut levels = Vec::with_capacity(channels * harmonics * frames);
        for channel in &m.levels_db {
            if channel.len() != harmonics {
                return Err(bad);
            }
            for path in channel {
                if path.len() != frames {
                    return Err(bad);
                }
                levels.extend(path.iter().map(|db| level(*db)));
            }
        }
        let mut phases = Vec::with_capacity(m.phases.len() * harmonics * frames);
        for channel in &m.phases {
            if channel.len() != harmonics {
                return Err(bad);
            }
            for path in channel {
                if path.len() != frames {
                    return Err(bad);
                }
                phases.extend(path.iter().map(|a| angle(*a)));
            }
        }
        let samples = m.residual.first().map_or(0, Vec::len);
        let mut residual_scale = [0.0_f32; 2];
        let mut residual = Vec::with_capacity(channels * samples);
        for (c, channel) in m.residual.iter().enumerate() {
            if channel.len() != samples {
                return Err(bad);
            }
            let peak = channel.iter().filter(|v| v.is_finite()).fold(0.0_f64, |p, v| p.max(v.abs())).min(16.0);
            let scale = (peak / 32767.0) as f32;
            if let Some(slot) = residual_scale.get_mut(c) {
                *slot = scale;
            }
            let scale = f64::from(scale);
            residual.extend(channel.iter().map(|v| {
                if scale > 0.0 && v.is_finite() { (v / scale).round().clamp(-32767.0, 32767.0) as i16 } else { 0 }
            }));
        }
        let hold = Self {
            recording_rate: m.recording_rate as f32,
            f0: m.f0 as f32,
            frame_rate: m.frame_rate as f32,
            material_start: m.material_start as f32,
            join: m.join as f32,
            join_phase: m.join_phase.rem_euclid(TAU) as f32 % TAU as f32,
            residual_scale,
            channels,
            harmonics,
            frames,
            cents: m.cents.iter().map(|c| c.clamp(-2400.0, 2400.0) as f32).collect(),
            feature: m.feature.iter().map(|c| c.clamp(-2400.0, 2400.0) as f32).collect(),
            eligible: m.eligible.iter().map(|e| u8::from(*e)).collect(),
            start_phase: m
                .start_phase
                .iter()
                .map(|p| if p.is_finite() { (p.clamp(-PI, PI) as f32).clamp(-PHASE_LIMIT, PHASE_LIMIT) } else { 0.0 })
                .collect(),
            levels,
            phases,
            residual,
        };
        hold.validate()?;
        Ok(hold)
    }

    /// The material's length in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.frame_rate).max(1.0)
    }

    /// Residual samples per channel.
    pub fn residual_samples(&self) -> usize {
        self.residual.len() / self.channels.max(1)
    }

    /// Checks every bound decoding relies on.
    pub fn validate(&self) -> Result<(), GrainHoldError> {
        let bad = GrainHoldError("grain material out of bounds");
        let rate = f64::from(self.recording_rate);
        let f0 = f64::from(self.f0);
        let fr = f64::from(self.frame_rate);
        let finite = |v: f32| v.is_finite();
        if !(8000.0..=384_000.0).contains(&rate)
            || !(20.0..=5000.0).contains(&f0)
            || !(50.0..=1000.0).contains(&fr)
            || !(1..=2).contains(&self.channels)
            || !(1..=MAX_PARTIALS).contains(&self.harmonics)
            || self.harmonics as f64 * f0 > 0.5 * rate
            || !(2..=MAX_FRAMES).contains(&self.frames)
        {
            return Err(bad);
        }
        let seconds = self.seconds();
        let start = f64::from(self.material_start);
        let join = f64::from(self.join);
        if !(MIN_SECONDS..=MAX_SECONDS).contains(&seconds)
            || !(0.0..=3600.0).contains(&start)
            // Within a frame of the material, so `f32` rounding never refuses a join at its end.
            || !(join >= start - 1.0 / fr && join <= start + seconds + 1.0 / fr)
            || !(self.join_phase >= 0.0 && f64::from(self.join_phase) < TAU)
        {
            return Err(bad);
        }
        let samples = self.residual_samples();
        if self.residual.len() != samples * self.channels
            || ((samples as f64 / rate) - seconds).abs() > 2.0 / fr
            || self.cents.len() != self.frames
            || self.feature.len() != self.frames
            || self.eligible.len() != self.frames
            || self.start_phase.len() != self.harmonics
            || self.levels.len() != self.channels * self.harmonics * self.frames
            || self.phases.len() != if self.channels == 2 { 2 * self.harmonics * self.frames } else { 0 }
        {
            return Err(bad);
        }
        let in_cents = |v: &f32| finite(*v) && v.abs() <= 2400.0;
        if !self.cents.iter().all(in_cents)
            || !self.feature.iter().all(in_cents)
            || !self.eligible.iter().all(|e| *e <= 1)
            || !self.start_phase.iter().all(|p| finite(*p) && p.abs() <= PHASE_LIMIT)
            || !self.levels.iter().all(|l| f64::from(*l) * LEVEL_STEP_DB >= LEVEL_FLOOR_DB - 1e-9)
            || !self.phases.iter().all(|p| *p != i16::MIN)
            || !self.residual.iter().all(|r| *r != i16::MIN)
        {
            return Err(bad);
        }
        let [l, r] = self.residual_scale;
        if !(finite(l) && (0.0..=1.0).contains(&l))
            || !(finite(r) && (0.0..=1.0).contains(&r))
            || self.channels == 1 && r != 0.0
        {
            return Err(bad);
        }
        Ok(())
    }

    fn byte_len(channels: usize, harmonics: usize, frames: usize, samples: usize) -> usize {
        let phases = if channels == 2 { 2 * harmonics * frames } else { 0 };
        HEADER
            + 4 * SCALARS
            + 8
            + 9 * frames
            + 4 * harmonics
            + 2 * (channels * harmonics * frames + phases + channels * samples)
    }

    pub fn encode(&self) -> Vec<u8> {
        let samples = self.residual_samples();
        let mut bytes = Vec::with_capacity(Self::byte_len(self.channels, self.harmonics, self.frames, samples));
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&(self.harmonics as u16).to_le_bytes());
        bytes.extend_from_slice(&[self.channels as u8, 0, 0, 0]);
        for value in [
            self.recording_rate,
            self.f0,
            self.frame_rate,
            self.material_start,
            self.join,
            self.join_phase,
            self.residual_scale[0],
            self.residual_scale[1],
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&(self.frames as u32).to_le_bytes());
        bytes.extend_from_slice(&(samples as u32).to_le_bytes());
        for value in self.cents.iter().chain(&self.feature) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&self.eligible);
        for value in &self.start_phase {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.levels.iter().chain(&self.phases).chain(&self.residual) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// Decodes and validates; only canonical bytes (what [`encode`](Self::encode) writes) are
    /// accepted.
    pub fn decode(bytes: &[u8]) -> Result<Self, GrainHoldError> {
        let malformed = GrainHoldError("unsupported or malformed grain material");
        if bytes.len() > MAX_BYTES {
            return Err(malformed);
        }
        let mut reader = Reader { bytes, at: 0 };
        if reader.take(8) != Some(MAGIC.as_slice()) || reader.u16() != Some(VERSION) {
            return Err(malformed);
        }
        let harmonics = usize::from(reader.u16().ok_or(malformed)?);
        let channels = match reader.take(4) {
            Some([1, 0, 0, 0]) => 1,
            Some([2, 0, 0, 0]) => 2,
            _ => return Err(malformed),
        };
        let mut scalars = [0.0_f32; SCALARS];
        for slot in &mut scalars {
            *slot = reader.f32().ok_or(malformed)?;
        }
        let frames = reader.u32().ok_or(malformed)? as usize;
        let samples = reader.u32().ok_or(malformed)? as usize;
        if !(1..=MAX_PARTIALS).contains(&harmonics) || !(2..=MAX_FRAMES).contains(&frames) || samples > MAX_BYTES {
            return Err(malformed);
        }
        if bytes.len() != Self::byte_len(channels, harmonics, frames, samples) {
            return Err(malformed);
        }
        let floats = |reader: &mut Reader, n: usize| -> Option<Vec<f32>> { (0..n).map(|_| reader.f32()).collect() };
        let shorts = |reader: &mut Reader, n: usize| -> Option<Vec<i16>> { (0..n).map(|_| reader.i16()).collect() };
        let cents = floats(&mut reader, frames).ok_or(malformed)?;
        let feature = floats(&mut reader, frames).ok_or(malformed)?;
        let eligible = reader.take(frames).ok_or(malformed)?.to_vec();
        let start_phase = floats(&mut reader, harmonics).ok_or(malformed)?;
        let levels = shorts(&mut reader, channels * harmonics * frames).ok_or(malformed)?;
        let phases = shorts(&mut reader, if channels == 2 { 2 * harmonics * frames } else { 0 }).ok_or(malformed)?;
        let residual = shorts(&mut reader, channels * samples).ok_or(malformed)?;
        let [recording_rate, f0, frame_rate, material_start, join, join_phase, l, r] = scalars;
        let hold = Self {
            recording_rate,
            f0,
            frame_rate,
            material_start,
            join,
            join_phase,
            residual_scale: [l, r],
            channels,
            harmonics,
            frames,
            cents,
            feature,
            eligible,
            start_phase,
            levels,
            phases,
            residual,
        };
        hold.validate().map_err(|_| malformed)?;
        Ok(hold)
    }
}

/// Little-endian reads that never run past the end.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N).and_then(|s| s.try_into().ok())
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn i16(&mut self) -> Option<i16> {
        self.array().map(i16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn f32(&mut self) -> Option<f32> {
        self.array().map(f32::from_le_bytes)
    }
}

#[cfg(test)]
#[path = "grain_hold_tests.rs"]
mod tests;
