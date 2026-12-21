// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The NAM Cab Loader: a signal through a speaker cabinet's impulse response, with a phase
//! invert, a high pass, bass/mid/treble cuts, a trim delay and a volume.
//!
//! Per side ([docs/spec/nam-amp-and-cab.md]): the phase invert, a second-order high pass at
//! 100 Hz when HP is on, the cuts — a low shelf below 100 Hz, a dip at the mid frequency and a
//! high shelf above 4 kHz, each to −24 dB — then the IR convolution, the delay line and the
//! volume. The convolution is entirely wet. An IR whose rate is not the project's is resampled
//! once, at load, before the device sees it; one handed to a device at another rate is
//! resampled when the device builds its convolutions. Nothing on the audio path allocates.
//!
//! The stages run on the frames each call brings, as they arrive, and the output trails the
//! input by one chunk — [`CHUNK`], told through `latency()` — so a host's block sizes never
//! change the sound, and no call carries a whole chunk's convolution work: the burst cost a
//! whole chunk ran with underran armed blocks ([#1290] › 4, whose Amp Modeler fix this
//! mirrors).

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::convolver::PARTITION;
use suhina_dsp::gain::db_to_gain;
use suhina_dsp::{Biquad, Coefficients, Convolver, Ir, Smoother, TrimDelay};

/// Ramp for the volume and the delay.
pub const RAMP_SECONDS: f64 = 0.02;
/// The high pass that HP turns on, and the bass cut's shelf.
pub const BASS_HERTZ: f64 = 100.0;
/// The treble cut's shelf.
pub const TREBLE_HERTZ: f64 = 4_000.0;
/// The mid cut dip's width, in Q.
pub const MID_Q: f64 = 0.8;
/// The longest delay the knob sets, in seconds.
pub const MAX_DELAY_SECONDS: f64 = 0.02;
/// Frames of one fixed chunk — the schedule the stream runs on, the convolver's partition size
/// and the delay the device tells the engine's compensation. A power of two.
const CHUNK: usize = 512;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const PHASE: usize = 0;
    pub const HP: usize = 1;
    pub const BASS: usize = 2;
    pub const MID: usize = 3;
    pub const TREBLE: usize = 4;
    pub const MID_FREQ: usize = 5;
    pub const DELAY: usize = 6;
    pub const VOLUME: usize = 7;
    pub(crate) const COUNT: usize = 8;
}

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::toggle("phase", "Phase", false),
    ParamInfo::toggle("hpOn", "HP", true),
    ParamInfo::continuous("cutBass", "Bass", (-24.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("cutMid", "Mid", (-24.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("cutTreble", "Treble", (-24.0, 0.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("cutMidFreq", "Mid Freq", (200.0, 2_000.0), 600.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::continuous("delay", "Delay", (0.0, 0.02), 0.0, Unit::Seconds, Scale::Linear),
    ParamInfo::continuous("volume", "Volume", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("nam-cab-loader", "NAM Cab Loader", Role::Effect, &PARAMS);

/// Reading `.wav` files.
pub mod ir;

/// One side's filters.
#[derive(Clone, Copy)]
struct Side {
    hp: Biquad,
    bass: Biquad,
    mid: Biquad,
    treble: Biquad,
}

impl Side {
    fn new(sample_rate: f64) -> Self {
        Self {
            hp: Biquad::new(Coefficients::highpass(sample_rate, BASS_HERTZ, BUTTERWORTH_Q)),
            bass: Biquad::new(Coefficients::low_shelf(sample_rate, BASS_HERTZ, BUTTERWORTH_Q, 0.0)),
            mid: Biquad::new(Coefficients::peak(sample_rate, 600.0, MID_Q, 0.0)),
            treble: Biquad::new(Coefficients::high_shelf(sample_rate, TREBLE_HERTZ, BUTTERWORTH_Q, 0.0)),
        }
    }
}

/// The NAM Cab Loader. [`CabLoader::with_ir`] convolves with a decoded IR ([`Ir`]); without one
/// the signal passes through the trims, whatever the cuts say.
pub struct CabLoader {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    /// The IR the loader was made with, which its convolutions are built from.
    ir: Option<Ir>,
    sides: [Side; 2],
    convs: [Option<Convolver>; 2],
    /// One fixed chunk of frames going through the head stages, per side.
    chunk: [Box<[f32; CHUNK]>; 2],
    /// The readied outputs waiting for their delivery, per side, a ring of one chunk each.
    ready_left: Box<[f32; CHUNK]>,
    ready_right: Box<[f32; CHUNK]>,
    /// The stream positions of the next input frame and delivery, in frames since the last
    /// reset.
    in_pos: u64,
    out_pos: u64,
    /// Staging for one chunk's convolution, per side.
    conv_in: [Vec<f32>; 2],
    conv_out: [Vec<f32>; 2],
    delay: [TrimDelay; 2],
    /// The volume in linear gain, and the delay in frames, both smoothed.
    volume: Smoother,
    delay_frames: Smoother,
}

impl Default for CabLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl CabLoader {
    /// A cab loader with no IR, made for the default sample rate.
    pub fn new() -> Self {
        Self::build(DEFAULT_SAMPLE_RATE, None)
    }

    /// A cab loader with no IR, made for `sample_rate` (ADR 0004 › Amendment: a device is made
    /// at its rate); fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(|rate| Self::build(rate, None))
    }

    /// A cab loader that convolves with `ir`, made for `sample_rate`; fails for a rate a device
    /// cannot run at.
    pub fn with_ir(ir: Ir, sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(|rate| Self::build(rate, Some(ir)))
    }

    /// Everything for `sample_rate` and `ir`, which `prepare` builds again for a new rate;
    /// `reset` only clears it.
    fn build(sample_rate: f64, ir: Option<Ir>) -> Self {
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sample_rate);
        let mut loader = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            ir,
            sides: [Side::new(sample_rate), Side::new(sample_rate)],
            convs: [None, None],
            chunk: [Box::new([0.0; CHUNK]), Box::new([0.0; CHUNK])],
            ready_left: Box::new([0.0; CHUNK]),
            ready_right: Box::new([0.0; CHUNK]),
            in_pos: 0,
            out_pos: 0,
            conv_in: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            conv_out: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            delay: [TrimDelay::new(sample_rate, MAX_DELAY_SECONDS), TrimDelay::new(sample_rate, MAX_DELAY_SECONDS)],
            volume: Smoother::new(1.0, 1),
            delay_frames: Smoother::new(0.0, 1),
        };
        loader.volume.set_ramp(ramp);
        loader.delay_frames.set_ramp(ramp);
        // The sides and delays above are sized for the rate already: only the convolutions are
        // left to build.
        loader.build_convs();
        loader.clear();
        loader
    }

    /// Makes the two sides' convolutions from the IR, resampled to this device's rate when it
    /// was read for another. A mono IR feeds both sides. One the convolver cannot hold stays
    /// out. Allocates.
    fn build_convs(&mut self) {
        self.convs = [None, None];
        let Some(ir) = self.ir.as_ref() else { return };
        if ir.channels.max(1) > 2 || ir.sample_rate == 0 {
            return;
        }
        let resampled;
        let ir = if f64::from(ir.sample_rate) != self.sample_rate {
            resampled = ir.resampled_to(self.sample_rate.round() as u32);
            &resampled
        } else {
            ir
        };
        for (side_index, conv_slot) in self.convs.iter_mut().enumerate() {
            let side = ir.side(if ir.channels.max(1) == 1 { 0 } else { side_index });
            if side.is_empty() {
                return;
            }
            let mut conv = Convolver::default();
            if conv.init(side).is_err() {
                return;
            }
            *conv_slot = Some(conv);
        }
    }

    /// The cuts' coefficients for the current values.
    fn tune(&mut self) {
        let sr = self.sample_rate;
        let (bass, mid, mid_freq, treble) =
            (self.value(param::BASS), self.value(param::MID), self.value(param::MID_FREQ), self.value(param::TREBLE));
        for side in &mut self.sides {
            side.bass.set(Coefficients::low_shelf(sr, BASS_HERTZ, BUTTERWORTH_Q, bass));
            side.mid.set(Coefficients::peak(sr, mid_freq, MID_Q, mid));
            side.treble.set(Coefficients::high_shelf(sr, TREBLE_HERTZ, BUTTERWORTH_Q, treble));
        }
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    /// Filters, delays and convolutions for a new sample rate, then [`Self::clear`]. Allocates:
    /// it runs at `prepare`, never on the audio thread.
    fn rebuild(&mut self) {
        let sr = self.sample_rate;
        self.sides = [Side::new(sr), Side::new(sr)];
        self.delay = [TrimDelay::new(sr, MAX_DELAY_SECONDS), TrimDelay::new(sr, MAX_DELAY_SECONDS)];
        self.build_convs();
        self.clear();
    }

    /// Filters, smoothers, delays, convolution memory and the schedule, everything cleared as a
    /// new loader has them. What `reset` runs: allocates nothing, so it is real-time safe.
    fn clear(&mut self) {
        let sr = self.sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sr);
        for side in &mut self.sides {
            side.hp.reset();
            side.bass.reset();
            side.mid.reset();
            side.treble.reset();
        }
        for conv in self.convs.iter_mut().flatten() {
            conv.reset();
        }
        for staging in self.conv_in.iter_mut().chain(&mut self.conv_out) {
            staging.fill(0.0);
        }
        self.chunk[0].fill(0.0);
        self.chunk[1].fill(0.0);
        self.ready_left.fill(0.0);
        self.ready_right.fill(0.0);
        self.in_pos = 0;
        self.out_pos = 0;
        let volume_now = db_to_gain(self.value(param::VOLUME) as f32);
        self.volume.reset(volume_now);
        self.volume.set_ramp(ramp);
        let frames = (self.value(param::DELAY) * sr).clamp(0.0, (MAX_DELAY_SECONDS * sr).floor());
        self.delay_frames.reset(frames as f32);
        self.delay_frames.set_ramp(ramp);
        for delay in &mut self.delay {
            delay.reset();
            delay.set_frames(frames);
        }
        self.tune();
    }
}

impl CabLoader {
    /// The heads' stages of one incoming frame, and its store in the filling chunk.
    fn head(&mut self, sample: [f32; 2], slot: usize) {
        let (hp_on, phase_on) = (self.value(param::HP) >= 0.5, self.value(param::PHASE) >= 0.5);
        for (side, x_in) in [(0usize, sample[0]), (1usize, sample[1])] {
            let mut x = f64::from(x_in);
            if phase_on {
                x = -x;
            }
            let side_fields = &mut self.sides[side];
            if hp_on {
                x = side_fields.hp.process(x);
            }
            x = side_fields.bass.process(x);
            x = side_fields.mid.process(x);
            x = side_fields.treble.process(x);
            let staged = x.clamp(-1e30, 1e30) as f32;
            self.chunk[side][slot] = staged;
        }
    }

    /// The stages over the frames staged so far but not yet run: one span per complete
    /// [`PARTITION`]-frame block, so the convolver's input chunking is fixed and its output
    /// bit-exact whatever the host's block size is, and no call carries a whole chunk's
    /// convolution — the burst that underran armed blocks ([#1290] › 4, whose Amp Modeler fix
    /// this mirrors). A span's remainder waits staged for its partition to fill; the delivery
    /// reads a whole chunk behind, so it never waits on one.
    fn run_stages(&mut self) {
        while self.in_pos - self.out_pos >= PARTITION as u64 {
            let at = (self.out_pos % CHUNK as u64) as usize;
            let len = ((self.in_pos - self.out_pos).min((CHUNK - at) as u64) as usize / PARTITION) * PARTITION;
            if len == 0 {
                break;
            }
            self.run_span(at, len);
            self.out_pos += len as u64;
        }
    }

    /// One span of the stages, the chunk's frames `[at, at+len)`: the convolution (which
    /// buffers to its own partitions, so the FFT work lands evenly), then the tail stages per
    /// frame in stream order, landing in the delivery ring at their stream positions. A
    /// loader with no IR passes the span through.
    fn run_span(&mut self, at: usize, len: usize) {
        for side in 0..2 {
            self.conv_in[side][at..at + len].copy_from_slice(&self.chunk[side][at..at + len]);
            match self.convs[side].as_mut() {
                Some(conv) => conv.process(&self.conv_in[side][at..at + len], &mut self.conv_out[side][at..at + len]),
                None => self.conv_out[side][at..at + len].copy_from_slice(&self.conv_in[side][at..at + len]),
            }
        }
        for index in at..at + len {
            self.delay_frames.next_value();
            self.volume.next_value();
            for side in 0..2 {
                self.delay[side].set_frames(f64::from(self.delay_frames.current()));
                let delayed = self.delay[side].process(f64::from(self.conv_out[side][index]));
                let value = (delayed * f64::from(self.volume.current())) as f32;
                if side == 0 {
                    self.ready_left[index] = value;
                } else {
                    self.ready_right[index] = value;
                }
            }
        }
    }

    /// Same as [`Device::process`]'s, per frame in stream order: the delivery reads one chunk
    /// behind, the heads stage as frames arrive, and the stages run on what each call brought.
    fn stream(&mut self, buffer: &mut [f32]) {
        for pair in buffer.as_chunks_mut::<2>().0 {
            let in_at = self.in_pos;
            let input = [pair[0], pair[1]];
            // The output CHUNK frames behind: ready the moment this frame arrives.
            match in_at.checked_sub(CHUNK as u64) {
                Some(p) => {
                    let slot = (p as usize) & (CHUNK - 1);
                    pair[0] = self.ready_left[slot];
                    pair[1] = self.ready_right[slot];
                }
                None => *pair = [0.0, 0.0],
            }
            let slot = (in_at as usize) & (CHUNK - 1);
            self.head(input, slot);
            self.in_pos = in_at.wrapping_add(1);
            // A call longer than the chunk keeps its stages moving inside the call, so the
            // frames it delivers later in the same call are already produced.
            if slot == CHUNK - 1 {
                self.run_stages();
            }
        }
        // The stages run over what this call brought, as it brought it.
        self.run_stages();
    }
}

impl Device for CabLoader {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        self.rebuild();
        Ok(())
    }

    fn reset(&mut self) {
        self.clear();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let was_on = self.value(param::HP) >= 0.5;
        if self.params.set(index, value).is_none() {
            return;
        }
        match index {
            param::VOLUME => self.volume.set_target(db_to_gain(self.value(param::VOLUME) as f32)),
            param::DELAY => {
                let rate = self.sample_rate.max(1.0);
                let frames = (self.value(param::DELAY) * rate).clamp(0.0, (MAX_DELAY_SECONDS * rate).floor());
                self.delay_frames.set_target(frames as f32);
            }
            param::HP => {
                // A filter that was bypassed has not seen the signal since; start its memory
                // again rather than restarting from the samples before the bypass. A write that
                // keeps it on keeps its history.
                if !was_on && self.value(param::HP) >= 0.5 {
                    for side in &mut self.sides {
                        side.hp.reset();
                    }
                }
            }
            param::BASS | param::MID | param::TREBLE | param::MID_FREQ => self.tune(),
            _ => {}
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        // One fixed chunk: the schedule holds the last chunk back, compensation aligns the rest.
        CHUNK as u32
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        self.stream(buffer);
    }
}

#[cfg(test)]
mod tests;
