// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Converting a signal from one sample rate to another with a windowed-sinc polyphase
//! resampler: a fixed table of the filter's phases, a history of the last taps and the output's
//! exact position in input time. One channel; a device keeps one per side and per leg (into the
//! model's rate, and back).
//!
//! The output is the input rebuilt at the other rate. Any division of the input or output into
//! slices gives the same stream: [`Resampler::process_partial`] reports consumed input and keeps
//! pending outputs and history intact, and [`Resampler::flush`] drains the tail through any
//! output size without losing a frame. A device that resamples holds the signal back once while
//! going in and once while coming out ([`HALF_TAPS`] output frames each side), which it reports
//! to the engine's latency compensation.

/// Taps of the windowed-sinc kernel. Even, so the middle sits between the two center taps.
const TAPS: usize = 48;
/// Half the taps: how far ahead of an output's time the kernel reaches, in input frames.
/// This is the delay the conversion adds, in frames of the resampler's output rate.
pub const HALF_TAPS: usize = TAPS / 2;
/// The phases of the table; an output's fractional position picks the nearest of them.
const PHASES: usize = 64;

/// What one [`Resampler::process_partial`] call took from its input and wrote to its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Processed {
    /// Input frames consumed from the slice passed in.
    pub consumed: usize,
    /// Output frames written into the output slice.
    pub written: usize,
}

/// Converts one channel's signal from `from` Hz to `to` Hz.
#[derive(Debug, Clone, PartialEq)]
pub struct Resampler {
    from: f64,
    to: f64,
    /// `from / to`: fallback input frames per output frame when `produced * from` overflows.
    ratio: f64,
    /// `PHASES` rows of `TAPS` taps: `table[phase * TAPS + tap]`.
    table: Box<[f64]>,
    /// The last `TAPS` input frames, oldest first, newest last.
    history: Box<[f64]>,
    /// How many input frames were fed in total.
    fed: usize,
    /// How many output frames were produced in total; the next output's input time is given by
    /// [`Self::input_time`].
    produced: f64,
    /// Whether [`Resampler::flush`] has begun feeding the silence after the stream's end.
    flushing: bool,
    /// Padding frames [`Resampler::flush`] still has to feed.
    flush_left: usize,
    /// Input frames fed before [`Resampler::flush`] began: output times past this are not
    /// part of the stream.
    flush_end: usize,
}

impl Resampler {
    /// A resampler from `from` Hz to `to` Hz (a rate that is zero, negative or not finite is
    /// 48 kHz). Building the table allocates: run it off the audio thread, as a device's
    /// `prepare` runs. The fed and produced counts carry across calls, so the output never
    /// depends on how a stream is divided into calls.
    pub fn new(from: f64, to: f64) -> Self {
        let rate = |r: f64| if r.is_finite() && r > 0.0 { r } else { 48_000.0 };
        let (from, to) = (rate(from), rate(to));
        let mut table = vec![0.0; PHASES * TAPS].into_boxed_slice();
        // The cutoff keeps whatever the lower of the two rates can carry, in cycles per input
        // sample: the input's full range when upsampling, the target rate's Nyquist when
        // downsampling — half the target's rate over the input's, so nothing above the
        // target's Nyquist survives to be folded back in as an alias.
        let cutoff = (0.5 * to / from).min(0.5);
        let width = HALF_TAPS as f64;
        for phase in 0..PHASES {
            let mut row = [0.0; TAPS];
            let offset = phase as f64 / PHASES as f64 - 0.5;
            for (tap, value) in row.iter_mut().enumerate() {
                // The tap sits `u` input frames before (negative) or after the output's time.
                let u = tap as f64 - (HALF_TAPS as f64 - 1.0) + offset;
                let window = if u.abs() < width { 0.5 * (1.0 + (std::f64::consts::PI * u / width).cos()) } else { 0.0 };
                let argument = std::f64::consts::PI * 2.0 * cutoff * u;
                let sinc = if argument.abs() < 1e-9 { 1.0 } else { argument.sin() / argument };
                *value = 2.0 * cutoff * sinc * window;
            }
            // The row's sum is the gain a constant signal keeps: one, whatever the phase. The
            // guard is relative to the cutoff, since a very low cutoff makes every tap tiny.
            let sum: f64 = row.iter().sum();
            let threshold = cutoff * 1e-12;
            for (slot, value) in table[phase * TAPS..(phase + 1) * TAPS].iter_mut().zip(row) {
                *slot = if sum.is_finite() && sum.abs() > threshold { value / sum } else { 0.0 };
            }
        }
        Self {
            from,
            to,
            ratio: from / to,
            table,
            history: vec![0.0; TAPS].into_boxed_slice(),
            fed: 0,
            produced: 0.0,
            flushing: false,
            flush_left: 0,
            flush_end: 0,
        }
    }

    /// Whether both rates are the same: a device leaves such a stream alone.
    pub fn passthrough(&self) -> bool {
        self.from == self.to
    }

    /// How many frames at the output's rate the conversion trails the input: the half kernel
    /// an output has to wait for.
    pub fn delay_frames(&self) -> f64 {
        HALF_TAPS as f64
    }

    /// Feeds all of `input` in and writes every output frame it produces into `output`,
    /// returning how many frames were written. The call is lossless: if `output` is empty or
    /// too small for everything this input produces, nothing is consumed or written and it
    /// returns 0, leaving the resampler as it was for a retry with enough room. The last
    /// `HALF_TAPS + 1` input frames' outputs wait for the frames after them: [`Self::flush`] at
    /// the stream's end. Use [`Self::process_partial`] to stream through small output slices.
    pub fn process(&mut self, input: &[f64], output: &mut [f64]) -> usize {
        if output.is_empty() || self.flushing {
            return 0;
        }
        if self.outputs_for(input.len(), output.len()) > output.len() {
            return 0;
        }
        let done = self.process_partial(input, output);
        // The output slice was proved large enough for every output of the whole input, so
        // when `process_partial` stopped at a full slice the remaining frames produce no more
        // output yet; feed them into the history so all of `input` is consumed.
        for &x in &input[done.consumed..] {
            self.push_frame(x);
        }
        done.written
    }

    /// Streams `input` into `output` without losing work when either slice is short: drains
    /// any due outputs already waiting, then feeds input frames while `output` has room, and
    /// stops taking input when `output` fills. Returns the input frames consumed and the
    /// output frames written; pass the unconsumed tail of `input` again on the next call. A
    /// zero-length `output` consumes nothing and writes nothing. Outputs that became due for
    /// the last consumed frame but did not fit stay pending, with their history intact, until
    /// a later call has room, so any division into input and output slices gives the same
    /// stream. Allocation-free.
    pub fn process_partial(&mut self, input: &[f64], output: &mut [f64]) -> Processed {
        let mut consumed = 0usize;
        let mut written = 0usize;
        if self.flushing {
            return Processed { consumed, written };
        }
        loop {
            written += self.drain_due(&mut output[written..]);
            if written == output.len() {
                break;
            }
            let Some(&x) = input.get(consumed) else {
                break;
            };
            self.push_frame(x);
            consumed += 1;
        }
        Processed { consumed, written }
    }

    /// Ends the stream: feeds the silence that follows it, so the outputs that were waiting for
    /// the kernel's far half come out, and writes them into `output`: the output frames whose
    /// times fall before the end of the input, `ceil(fed * to / from)` in all (none for an empty
    /// stream). Returns how many frames were written. Lossless with any output slice: call it
    /// again with more room while it returns frames; an empty slice writes nothing and leaves
    /// the tail for the next call. Once flushing starts, [`Self::process`] and
    /// [`Self::process_partial`] take nothing; the resampler is spent once the tail is out, and
    /// [`Self::reset`] reuses it.
    pub fn flush(&mut self, output: &mut [f64]) -> usize {
        if output.is_empty() {
            return 0;
        }
        if !self.flushing {
            self.flushing = true;
            self.flush_left = HALF_TAPS + 1;
            self.flush_end = self.fed;
        }
        let mut written = 0usize;
        while written < output.len() {
            written += self.drain_due(&mut output[written..]);
            if written == output.len() || self.flush_left == 0 || self.at_stream_end() {
                break;
            }
            self.push_frame(0.0);
            self.flush_left -= 1;
        }
        written
    }

    /// Input time of output frame `produced`. Multiplying before dividing keeps an exact
    /// endpoint exact; when that product overflows, the precomputed ratio avoids overflow.
    #[inline]
    fn input_time(&self, produced: f64) -> f64 {
        let scaled = produced * self.from;
        if scaled.is_finite() { scaled / self.to } else { produced * self.ratio }
    }

    /// Whether the next output frame's time is at or past the end of the input stream.
    #[inline]
    fn at_stream_end(&self) -> bool {
        self.flushing && self.input_time(self.produced) >= self.flush_end as f64
    }

    /// Writes the outputs whose input window is complete, from `produced` on, into `output`
    /// until none more are due or it is full; returns how many were written.
    fn drain_due(&mut self, output: &mut [f64]) -> usize {
        let mut written = 0usize;
        // The kernel reaches `HALF_TAPS` frames behind and `HALF_TAPS` ahead of its center, and
        // the history holds `TAPS` frames, so an output whose center sits at
        // `fed - HALF_TAPS - 1` still reads exactly what is stored: produce it now, before the
        // next frame pushes it out. Outputs ahead of that center wait for the rest of the feed.
        let bound = self.fed as f64 - (HALF_TAPS + 1) as f64; // center <= bound
        while written < output.len() {
            if self.at_stream_end() {
                break;
            }
            let t = self.input_time(self.produced);
            let center = (t + 0.5).floor();
            if center > bound {
                break;
            }
            if let Some(slot) = output.get_mut(written) {
                *slot = self.output_at(t, center);
            }
            self.produced += 1.0;
            written += 1;
        }
        written
    }

    /// Shifts one input frame into the history and advances the input count.
    #[inline]
    fn push_frame(&mut self, x: f64) {
        self.history.copy_within(1.., 0);
        // A frame that is not a number or not finite is silence, so bad input cannot bleed
        // into the history and the output for good.
        self.history[TAPS - 1] = if x.is_finite() { x } else { 0.0 };
        self.fed += 1;
    }

    /// How many output frames feeding `input_len` more input frames would write, stopping and
    /// returning a number over `limit` once it exceeds `limit`.
    fn outputs_for(&self, input_len: usize, limit: usize) -> usize {
        let mut fed = self.fed;
        let mut produced = self.produced;
        let mut needed = 0usize;
        let mut frames = 0usize;
        loop {
            loop {
                let t = self.input_time(produced);
                let center = (t + 0.5).floor();
                let bound = fed as f64 - (HALF_TAPS + 1) as f64;
                if center > bound {
                    break;
                }
                if needed >= limit {
                    return limit.saturating_add(1);
                }
                needed += 1;
                produced += 1.0;
            }
            if frames == input_len {
                break;
            }
            fed += 1;
            frames += 1;
        }
        needed
    }

    /// Rebuilds the signal at input-time `t` (`center = (t + 0.5).floor()`); frames before the
    /// stream's start are silence.
    #[inline]
    fn output_at(&self, t: f64, center: f64) -> f64 {
        // The kernel sits `d` input frames off the frame at `center`; the table phase nearest
        // that does the fractional part.
        let d = center - t;
        let phase = (((d + 0.5) * PHASES as f64).round() as usize).min(PHASES - 1);
        let row = &self.table[phase * TAPS..(phase + 1) * TAPS];
        let first = center as i64 - (HALF_TAPS as i64 - 1);
        let base = self.fed as i64 - TAPS as i64;
        let mut sum = 0.0;
        for (tap, h) in row.iter().enumerate() {
            let frame = first + tap as i64;
            let value = if frame < 0 {
                0.0
            } else {
                let slot = (frame - base).max(0) as usize;
                self.history.get(slot).copied().unwrap_or(0.0)
            };
            sum += value * *h;
        }
        sum
    }

    /// Clears the history, both counts and any flushing state, as if the resampler was new.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.fed = 0;
        self.produced = 0.0;
        self.flushing = false;
        self.flush_left = 0;
        self.flush_end = 0;
    }
}

#[cfg(test)]
#[path = "resampler_tests.rs"]
mod tests;
