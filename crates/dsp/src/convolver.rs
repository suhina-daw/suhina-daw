// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Convolution with an impulse response (an IR), by uniform partitioned FFT convolution: the
//! IR's windows run through the frequency domain and the pieces add up, so a long IR costs a
//! small, even amount of CPU per sample. One channel; a device keeps one per side.
//!
//! The FFT work comes from `fft-convolver` (a port of the HiFi-LoFi FFTConvolver, MIT), whose
//! `process`, `set_response` and `reset` are allocation-free; everything that allocates happens
//! in [`Convolver::init`], which a device runs in its own `prepare`-time construction.

use std::sync::Arc;

use crate::Resampler;

pub use fft_convolver::FFTConvolverError;

/// How many frames one uniform partition spans. Smaller pairs with less CPU spent late; 256
/// keeps a cab IR's mix even at busy rates.
pub const PARTITION: usize = 256;
/// The longest IR a convolver holds, in frames at its own rate (about eight seconds at 48 kHz).
pub const MAX_FRAMES: usize = 400_000;
/// The most channels an IR keeps: its consumer reads one side per stereo side.
const MAX_CHANNELS: usize = 2;

/// An impulse response, split into one sample list per channel. The session makes it out of a
/// decoded `.wav`; a device's two sides each take one channel's list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ir {
    pub channels: u16,
    pub sample_rate: u32,
    /// One boxed list per channel, each `frames` long.
    pub sides: Arc<[Box<[f32]>]>,
}

impl Ir {
    /// An IR from interleaved samples. At most two channels are kept; channels the data cannot
    /// address and data that does not fill whole frames are dropped, never read past what is
    /// there, and each kept side is padded to `frames` (at most [`MAX_FRAMES`]) with silence.
    pub fn from_interleaved(channels: u16, frames: usize, sample_rate: u32, data: &[f32]) -> Ir {
        let declared = usize::from(channels.max(1));
        // Data cannot hold more channels than it has samples; drop the rest before allocating.
        let stride = declared.min(data.len().max(1));
        let channels = stride.min(MAX_CHANNELS);
        let frames = frames.min(MAX_FRAMES);
        let mut sides: Vec<Box<[f32]>> = vec![vec![0.0; frames].into_boxed_slice(); channels];
        let used = frames.min(data.len() / stride).saturating_mul(stride);
        for (index, &value) in data.iter().take(used).enumerate() {
            let side = index % stride;
            if let Some(side) = sides.get_mut(side) {
                let frame = index / stride;
                if let Some(slot) = side.get_mut(frame) {
                    *slot = if value.is_finite() { value } else { 0.0 };
                }
            }
        }
        Ir { channels: channels as u16, sample_rate, sides: sides.into() }
    }

    /// The frames each side holds.
    pub fn frames(&self) -> usize {
        self.sides.first().map_or(0, |side| side.len())
    }

    /// One side's samples.
    pub fn side(&self, side: usize) -> &[f32] {
        match self.sides.get(side) {
            Some(s) => s,
            None => &[],
        }
    }

    /// The IR with its samples moved to `project_rate`, when its own rate is another. Allocates
    /// and reads everything: run it off the audio thread, as an IR's load is. The same rate
    /// comes back unchanged. The result is held to [`MAX_FRAMES`] frames.
    pub fn resampled_to(&self, project_rate: u32) -> Ir {
        if self.sample_rate == project_rate || self.sample_rate == 0 {
            return self.clone();
        }
        let mut sides: Vec<Box<[f32]>> = Vec::with_capacity(usize::from(self.channels.max(1)));
        let project_rate = project_rate.max(1);
        for index in 0..usize::from(self.channels.max(1)) {
            let side = self.side(index);
            if side.is_empty() {
                sides.push(Vec::new().into_boxed_slice());
                continue;
            }
            let mut leg = Resampler::new(f64::from(self.sample_rate), f64::from(project_rate));
            // The IR keeps the length its time says, at least one frame when it had any, and
            // never more than a convolver holds. The output room is sized for the actual rate
            // ratio before any input is fed, and with the resampler's lossless contract nothing
            // can be dropped when it fills: the flush fills whatever the feed left.
            let length = resampled_length(side.len(), self.sample_rate, project_rate);
            let mut out: Vec<f64> = vec![0.0; length];
            let mut staged = vec![0.0f64; 1024];
            let (mut from, mut written) = (0usize, 0usize);
            while from < side.len() && written < out.len() {
                let take = 1024usize.min(side.len() - from);
                for (slot, value) in staged.iter_mut().zip(&side[from..from + take]) {
                    *slot = f64::from(*value);
                }
                let mut offset = 0usize;
                while offset < take && written < out.len() {
                    let done = leg.process_partial(&staged[offset..take], &mut out[written..]);
                    offset += done.consumed;
                    written += done.written;
                    if done.consumed == 0 && done.written == 0 {
                        break;
                    }
                }
                from += offset;
                if offset == 0 {
                    break;
                }
            }
            // The kernel's tail: what waited for input that now has all been fed.
            while written < out.len() {
                let n = leg.flush(&mut out[written..]);
                if n == 0 {
                    break;
                }
                written += n;
            }
            out.truncate(written);
            sides.push(out.into_iter().map(|v| v as f32).collect::<Vec<f32>>().into_boxed_slice());
        }
        Ir { channels: self.channels.max(1), sample_rate: project_rate.max(1), sides: sides.into() }
    }
}

/// How many frames a non-empty side of `frames` frames keeps when moved from `from` to `to`
/// Hz: its length in time, rounded, at least one, and capped at [`MAX_FRAMES`].
fn resampled_length(frames: usize, from: u32, to: u32) -> usize {
    let wanted = (frames as f64 * f64::from(to) / f64::from(from)).round();
    if wanted.is_finite() && wanted >= 1.0 { (wanted as usize).min(MAX_FRAMES) } else { 1 }
}

/// Convolves one channel's signal with an IR. Delay is the IR's own: the output sample at `n`
/// is the input around `n` through the IR's head, and what the IR holds back is its sound.
#[derive(Debug, Default)]
pub struct Convolver {
    inner: fft_convolver::FFTConvolver<f32>,
}

impl Convolver {
    /// Gets ready to convolve with `ir` at partitions of [`PARTITION`], allocating for the IR's
    /// length; run it off the audio thread. An empty IR passes the signal, scaled by nothing,
    /// silently.
    pub fn init(&mut self, ir: &[f32]) -> Result<(), FFTConvolverError> {
        self.inner.init(PARTITION, ir)
    }

    /// Convolves `input` into `output` in place, any buffer sizes, allocation-free. A call with
    /// mismatched buffer lengths writes silence.
    #[inline]
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        // The convolver errors only on mismatched lengths or a failed transform; either way
        // write no output this time rather than leave whatever `output` held.
        if self.inner.process(input, output).is_err() {
            output.fill(0.0);
        }
        for value in output.iter_mut() {
            *value = if value.is_finite() { *value } else { 0.0 };
        }
    }

    /// Empties the convolution's memory (its recent inputs and pending tails).
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

#[cfg(test)]
#[path = "convolver_tests.rs"]
mod tests;
