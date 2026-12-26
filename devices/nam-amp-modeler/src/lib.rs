// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The NAM Amp Modeler: a signal through a trained NAM model (a `.nam` capture of an amp,
//! preamp or pedal), with an input trim, the EQ's shelves and mid peak, an HQ toggle, a trim
//! delay, an output trim and a Mono toggle (on by default) that feeds both sides the mean of
//! the two, so one model instance runs.
//!
//! Per side ([docs/spec/nam-amp-and-cab.md]): the Mono sum, the input trim, the EQ, — when the
//! project's rate differs from the model's — the resampler into the model's rate, the model, a
//! DC blocker, the resampler back, the trim delay and the output trim. The model runs on one
//! side at a time; the device keeps one running instance per side, fed by `nam-rs` (MIT), whose
//! `process_buffer` is allocation-free. Nothing on the audio path allocates.
//!
//! The stages run on the frames each call brings, as they arrive, and the output trails the
//! input by one chunk plus the resampler legs' holdback — [`CHUNK`] when the model's rate is
//! the project's, told through `latency()` — so a host's block sizes never change the sound:
//! the model, the DC blocker and the resampler legs all keep streaming state whose output
//! never depends on how a stream is divided into calls. Running the work as it arrives also
//! keeps its cost even — a whole chunk's model run inside one small block leaves the render
//! thread no room for anything else. A missing model, or one the runtime refuses, leaves the
//! trims, EQ and delay in place and the model silent, so the rest of the chain still works.

use std::sync::Arc;

use nam_rs::Model;
pub use nam_rs::NamModel;
use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::gain::db_to_gain;
use suhina_dsp::resampler::HALF_TAPS;
use suhina_dsp::{Biquad, Coefficients, DcBlocker, Resampler, Smoother, TrimDelay};

/// Ramp for the trims and the delay.
pub const RAMP_SECONDS: f64 = 0.02;
/// Where the EQ's bass keeps its weight, and the treble its edge.
pub const BASS_SHELF_HERTZ: f64 = 100.0;
pub const TREBLE_SHELF_HERTZ: f64 = 4_000.0;
/// The mid band's width, in Q.
pub const MID_Q: f64 = 0.8;
/// The longest delay the knob sets, in seconds.
pub const MAX_DELAY_SECONDS: f64 = 0.02;
/// Frames of one fixed chunk — the schedule the stream runs on and the delay the device tells
/// the engine's compensation. A power of two.
const CHUNK: usize = 512;
/// Slots of the delivery ring: one chunk's run plus the resampler legs' lead, safe for any
/// rate pair the devices prepare with.
const RING: usize = 2 * CHUNK;

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const INPUT_GAIN: usize = 0;
    pub const EQ_BASS: usize = 1;
    pub const EQ_MID: usize = 2;
    pub const EQ_TREBLE: usize = 3;
    pub const EQ_MID_FREQ: usize = 4;
    pub const EQ_ON: usize = 5;
    pub const DELAY: usize = 6;
    pub const HQ: usize = 7;
    pub const OUTPUT_VOLUME: usize = 8;
    pub const MONO: usize = 9;
    pub(crate) const COUNT: usize = 10;
}

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::continuous("inputGain", "Gain", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("eqBass", "Bass", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("eqMid", "Mid", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("eqTreble", "Treble", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::continuous("eqMidFreq", "Mid Freq", (200.0, 2_000.0), 600.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::toggle("eqOn", "EQ", true),
    ParamInfo::continuous("delay", "Delay", (0.0, 0.02), 0.0, Unit::Seconds, Scale::Linear),
    ParamInfo::toggle("hq", "HQ", false),
    ParamInfo::continuous("outputVolume", "Volume", (-24.0, 24.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::toggle("mono", "Mono", true),
];

pub static INFO: DeviceInfo = DeviceInfo::new("nam-amp-modeler", "NAM Amp Modeler", Role::Effect, &PARAMS);

/// Reading `.nam` files.
pub mod model;

/// One side's stages: the EQ's filters, the DC blocker and the two resampler legs. Built for the
/// rate with [`ForRate`], cleared by `reset`.
#[derive(Clone)]
struct Side {
    bass: Biquad,
    mid: Biquad,
    treble: Biquad,
    dc: DcBlocker,
    into_model: Resampler,
    out_of_model: Resampler,
}

impl Side {
    fn new(sample_rate: f64, model_rate: f64) -> Self {
        Self {
            bass: Biquad::new(Coefficients::low_shelf(sample_rate, BASS_SHELF_HERTZ, BUTTERWORTH_Q, 0.0)),
            mid: Biquad::new(Coefficients::peak(sample_rate, 600.0, MID_Q, 0.0)),
            treble: Biquad::new(Coefficients::high_shelf(sample_rate, TREBLE_SHELF_HERTZ, BUTTERWORTH_Q, 0.0)),
            dc: DcBlocker::new(model_rate.max(1.0)),
            into_model: Resampler::new(sample_rate, model_rate),
            out_of_model: Resampler::new(model_rate, sample_rate),
        }
    }
}

/// What an amp builds for its sample rate and its model, off the audio thread: when it is made
/// and when `prepare` moves it to another rate. `reset` only clears it.
struct ForRate {
    model_rate: f64,
    model_refused: bool,
    running: [Option<Model>; 2],
    sides: [Side; 2],
    delays: [TrimDelay; 2],
    chunk_f64: [Vec<f64>; 2],
    model_input: [Vec<f64>; 2],
    model_io: [Vec<f32>; 2],
    dc_staged: [Vec<f64>; 2],
    stage_out: [Vec<f64>; 2],
    leg_hold: u32,
}

impl ForRate {
    /// The resampler legs, the delays, the staging sized for the rate pair and the two running
    /// instances, for an amp at `sr` running `model`. Allocates.
    fn new(sr: f64, model: Option<&NamModel>) -> Self {
        let model_rate = model.map_or(0.0, |m| m.expected_sample_rate());
        // The rate gate runs before anything is sized or allocated: sizing asked the file's
        // rate no questions, and a hostile file could ask for staging that grows with the
        // ratio without a bound ([model::runnable_rate]). A refused model is sized as the
        // passthrough it plays as.
        let mut model_refused =
            model.is_some_and(|parsed| model::runnable_rate(sr, parsed.expected_sample_rate()).is_err());
        // The model's expected rate; a model absent keeps the project's.
        let model_hertz = if model.is_some() && model_rate > 0.0 { model_rate } else { sr };
        let staged_rate = if model_refused { sr } else { model_hertz.max(1.0) };
        // The legs' staging is sized for the rate pair: what the legs move is within a chunk
        // times the ratio, plus the kernels' halves — all four stage lists sized alike so a
        // path never runs out.
        let ratio = staged_rate / sr.max(1.0);
        let cap = CHUNK.max((CHUNK as f64 * ratio).ceil() as usize).max((CHUNK as f64 / ratio).ceil() as usize)
            + 2 * HALF_TAPS
            + 16;
        // The running model, two instances (one per side), or the refusal the gate decided
        // before any sizing. A model whose features the runtime refuses joins it here.
        let mut running = [None, None];
        if let Some(parsed) = model
            && !model_refused
        {
            for slot in running.iter_mut() {
                match Model::from_nam(parsed) {
                    Ok(instance) => *slot = Some(instance),
                    Err(_) => {
                        model_refused = true;
                        running = [None, None];
                        break;
                    }
                }
            }
        }
        // When the legs run, their produced stream trails the chunked feed by the two legs'
        // kernel halves — about `(HALF_TAPS + 2)·(1 + project/model)` frames, plus a frame or
        // two of each leg's tick-to-tick phase jitter. The delivery waits this much past the
        // chunk so it never reads a slot production has not reached yet; `latency()` reports
        // the same sum to the engine's compensation.
        let leg_hold = if !model_refused && running[0].is_some() && model_rate != sr {
            let ratio = sr / model_hertz.max(1.0);
            ((f64::from((HALF_TAPS + 3) as u32) * (1.0 + ratio) + 4.0).ceil()) as u32
        } else {
            0
        };
        Self {
            model_rate,
            model_refused,
            running,
            sides: [Side::new(sr, staged_rate), Side::new(sr, staged_rate)],
            delays: [TrimDelay::new(sr, MAX_DELAY_SECONDS), TrimDelay::new(sr, MAX_DELAY_SECONDS)],
            chunk_f64: [vec![0.0; CHUNK], vec![0.0; CHUNK]],
            model_input: [vec![0.0; cap], vec![0.0; cap]],
            model_io: [vec![0.0; cap], vec![0.0; cap]],
            dc_staged: [vec![0.0; cap], vec![0.0; cap]],
            stage_out: [vec![0.0; cap], vec![0.0; cap]],
            leg_hold,
        }
    }
}

/// The NAM Amp Modeler. [`NamAmp::with_model`] runs a parsed model ([`NamModel`], shared with
/// the session's cache); without one the trims, EQ and delay still run, the model silent.
pub struct NamAmp {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    /// The parsed model, which `prepare` builds the running instances from again.
    model: Option<Arc<NamModel>>,
    /// What the parse records as the model's rate.
    model_rate: f64,
    /// The running instances, built at rebuild time (off the audio thread).
    running: [Option<Model>; 2],
    /// Whether the two instances still stand where one would: every span so far fed both the
    /// same frames, so only the left one ran and its output stood for the right one too. The
    /// first span whose frames differ hands the right instance the left one's state and runs
    /// both from then on, so the output is the same as two instances running all along.
    /// **Mono** joins them whatever they hold.
    joined: bool,
    /// Whether the runtime refused the model: it stays silent, and the panel says so.
    model_refused: bool,
    sides: [Side; 2],
    /// One fixed chunk of frames going through the head stages, per side.
    chunk: [Box<[f32; CHUNK]>; 2],
    /// The readied outputs waiting for their delivery, a ring of [`RING`] frames.
    ready_left: Box<[f32; RING]>,
    ready_right: Box<[f32; RING]>,
    /// The stream positions of the next input frame and of the next produced output.
    in_pos: u64,
    produced_pos: u64,
    /// How many input frames have been pushed through the stages. The chunk array is the
    /// staging room (a span never crosses its end); what sits between this and `in_pos` is
    /// the frames this call brought, run as they arrive.
    staged_total: u64,
    /// Frames the two resampler legs' production trails the chunked feed, which the delivery
    /// waits for so it never reads a slot before production reaches it. Zero without a
    /// running model, when the model refuses to build, and when the rates match (no legs).
    leg_hold: u32,
    /// Staging per side: the chunk staged into the model's rate, the model's own f32 buffer,
    /// the DC's output, and the side's produced frames waiting for the tails.
    chunk_f64: [Vec<f64>; 2],
    model_input: [Vec<f64>; 2],
    model_io: [Vec<f32>; 2],
    dc_staged: [Vec<f64>; 2],
    stage_out: [Vec<f64>; 2],
    delays: [TrimDelay; 2],
    /// The trims and the delay, all smoothed.
    input_gain: Smoother,
    delay_frames: Smoother,
    output_volume: Smoother,
}

impl Default for NamAmp {
    fn default() -> Self {
        Self::new()
    }
}

impl NamAmp {
    /// An amp modeler with no model, made for the default sample rate.
    pub fn new() -> Self {
        Self::build(DEFAULT_SAMPLE_RATE, None)
    }

    /// An amp modeler with no model, made for `sample_rate` (ADR 0004 › Amendment: a device is
    /// made at its rate); fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(|rate| Self::build(rate, None))
    }

    /// An amp modeler that runs `model`, made for `sample_rate`; fails for a rate a device
    /// cannot run at. A model too far from that rate to resample plays as a passthrough.
    pub fn with_model(model: Arc<NamModel>, sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(|rate| Self::build(rate, Some(model)))
    }

    /// Everything for `sample_rate` and the parsed model, which `prepare` builds again for a new
    /// rate; `reset` only clears it.
    fn build(sample_rate: f64, model: Option<Arc<NamModel>>) -> Self {
        let ForRate {
            model_rate,
            model_refused,
            running,
            sides,
            delays,
            chunk_f64,
            model_input,
            model_io,
            dc_staged,
            stage_out,
            leg_hold,
        } = ForRate::new(sample_rate, model.as_deref());
        let mut amp = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            model,
            model_rate,
            running,
            joined: true,
            model_refused,
            sides,
            chunk: [Box::new([0.0; CHUNK]), Box::new([0.0; CHUNK])],
            ready_left: Box::new([0.0; RING]),
            ready_right: Box::new([0.0; RING]),
            in_pos: 0,
            produced_pos: 0,
            staged_total: 0,
            leg_hold,
            chunk_f64,
            model_input,
            model_io,
            dc_staged,
            stage_out,
            delays,
            input_gain: Smoother::new(1.0, 1),
            delay_frames: Smoother::new(0.0, 1),
            output_volume: Smoother::new(1.0, 1),
        };
        amp.clear();
        amp
    }

    /// The input trim's linear gain.
    fn input_target(&self) -> f32 {
        db_to_gain(self.value(param::INPUT_GAIN) as f32)
    }

    /// The output trim's linear gain.
    fn output_target(&self) -> f32 {
        db_to_gain(self.value(param::OUTPUT_VOLUME) as f32)
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    /// Whether **Mono** sums the sides into one signal for the model.
    fn mono(&self) -> bool {
        self.value(param::MONO) >= 0.5
    }

    /// Whether the project's rate is the model's, so the resampler legs stay out.
    fn rates_match(&self) -> bool {
        self.model.is_some() && self.model_rate == self.sample_rate
    }

    /// HQ's width dial where the model has one: off = the first (narrowest) sub-model, on = the
    /// last (widest). Plain WaveNet and LSTM models are untouched.
    fn apply_hq(&mut self) {
        let wide = self.value(param::HQ) >= 0.5;
        for slot in self.running.iter_mut().flatten() {
            if let Some(slim) = slot.as_slimmable_mut() {
                let widest = slim.len().saturating_sub(1);
                slim.select(if wide { widest } else { 0 });
            }
        }
    }

    /// Parts the sides from the start, as two instances running all along: the reference the
    /// tests hold the joined run against.
    #[cfg(test)]
    fn part_sides(&mut self) {
        self.joined = false;
    }

    /// Whether the two instances still run as one (`joined`).
    #[cfg(test)]
    fn sides_joined(&self) -> bool {
        self.joined
    }

    /// The EQ's coefficients for the current values.
    fn tune(&mut self) {
        let sr = self.sample_rate;
        let (bass, mid, mid_freq, treble) = (
            self.value(param::EQ_BASS),
            self.value(param::EQ_MID),
            self.value(param::EQ_MID_FREQ),
            self.value(param::EQ_TREBLE),
        );
        for side in &mut self.sides {
            side.bass.set(Coefficients::low_shelf(sr, BASS_SHELF_HERTZ, BUTTERWORTH_Q, bass));
            side.mid.set(Coefficients::peak(sr, mid_freq, MID_Q, mid));
            side.treble.set(Coefficients::high_shelf(sr, TREBLE_SHELF_HERTZ, BUTTERWORTH_Q, treble));
        }
    }

    /// Everything a new sample rate needs ([`ForRate`]), then [`Self::clear`]. Allocates: it
    /// runs at `prepare`, never on the audio thread.
    fn rebuild(&mut self) {
        let made = ForRate::new(self.sample_rate, self.model.as_deref());
        self.model_rate = made.model_rate;
        self.model_refused = made.model_refused;
        self.running = made.running;
        self.sides = made.sides;
        self.delays = made.delays;
        self.chunk_f64 = made.chunk_f64;
        self.model_input = made.model_input;
        self.model_io = made.model_io;
        self.dc_staged = made.dc_staged;
        self.stage_out = made.stage_out;
        self.leg_hold = made.leg_hold;
        self.clear();
    }

    /// Filters, resampler legs, delays, staging, the running instances and the schedule, all
    /// cleared as a new amp has them, and the smoothers at their targets. What `reset` runs:
    /// allocates nothing, so it is real-time safe.
    fn clear(&mut self) {
        let sr = self.sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sr);
        for side in &mut self.sides {
            side.bass.reset();
            side.mid.reset();
            side.treble.reset();
            side.dc.reset();
            side.into_model.reset();
            side.out_of_model.reset();
        }
        self.chunk[0].fill(0.0);
        self.chunk[1].fill(0.0);
        self.ready_left.fill(0.0);
        self.ready_right.fill(0.0);
        self.in_pos = 0;
        self.produced_pos = 0;
        self.staged_total = 0;
        for staging in
            [&mut self.model_input, &mut self.dc_staged, &mut self.stage_out, &mut self.chunk_f64].into_iter().flatten()
        {
            staging.fill(0.0);
        }
        for staging in &mut self.model_io {
            staging.fill(0.0);
        }
        let frames = (self.value(param::DELAY) * sr).clamp(0.0, (MAX_DELAY_SECONDS * sr).floor());
        self.input_gain.reset(self.input_target());
        self.input_gain.set_ramp(ramp);
        self.output_volume.reset(self.output_target());
        self.output_volume.set_ramp(ramp);
        self.delay_frames.reset(frames as f32);
        self.delay_frames.set_ramp(ramp);
        for delay in &mut self.delays {
            delay.reset();
            delay.set_frames(frames);
        }
        self.tune();
        // Both sides start on the left instance again until their frames differ.
        self.joined = true;
        for instance in self.running.iter_mut().flatten() {
            instance.reset();
        }
        self.apply_hq();
    }
}

impl NamAmp {
    /// The head stages of one incoming frame — the input trim, then the EQ — stored in the
    /// chunk. The trim's smoother moves once per frame, both sides mixed the same way.
    fn head(&mut self, sample: [f32; 2], slot: usize) {
        let eq_on = self.value(param::EQ_ON) >= 0.5;
        let trim = f64::from(self.input_gain.next_value());
        // Mono feeds both sides the mean of the two, as a sample of the stream: the model hears
        // one signal and one instance runs. A mono source's mean is its frame bit for bit
        // (`(x + x) / 2 == x`).
        let fed = if self.mono() {
            let mean = f64::from(((f64::from(sample[0]) + f64::from(sample[1])) * 0.5) as f32);
            [mean, mean]
        } else {
            [f64::from(sample[0]), f64::from(sample[1])]
        };
        for (side, x_in) in [(0usize, fed[0]), (1usize, fed[1])] {
            let mut x = x_in * trim;
            if eq_on {
                let fields = &mut self.sides[side];
                x = fields.bass.process(x);
                x = fields.mid.process(x);
                x = fields.treble.process(x);
            }
            self.chunk[side][slot] = x.clamp(-1e30, 1e30) as f32;
        }
    }

    /// Runs the stages over every frame the calls have brought since the last run, a span at
    /// a time (a span never crosses the chunk array's end, so one long call becomes several
    /// spans). Both sides' stages run per span, then the tails over what they produced, in
    /// stream order.
    fn run_stages(&mut self) {
        while self.staged_total < self.in_pos {
            let at = (self.staged_total % CHUNK as u64) as usize;
            let len = (self.in_pos - self.staged_total).min((CHUNK - at) as u64) as usize;
            self.run_span(at, len);
            self.staged_total += len as u64;
        }
    }

    /// One span of the stages, the chunk's frames `[at, at+len)`: each side's model stage — a
    /// copy of the span into the model's buffer when the rates match, the resampler legs
    /// around it when they do not — then the tail stages per produced frame, landing in the
    /// delivery ring at their stream positions. A model the runtime refuses passes the span
    /// through.
    fn run_span(&mut self, at: usize, len: usize) {
        let counts = self.model_stages(at, len);
        let count = counts[0].min(counts[1]).min(RING);
        for k in 0..count {
            self.delay_frames.next_value();
            self.output_volume.next_value();
            let volume = f64::from(self.output_volume.current());
            for side in 0..2 {
                self.delays[side].set_frames(f64::from(self.delay_frames.current()));
                let delayed = self.delays[side].process(self.stage_out[side][k]);
                let value = (delayed * volume) as f32;
                let slot = ((self.produced_pos + k as u64) as usize) & (RING - 1);
                if side == 0 {
                    self.ready_left[slot] = value;
                } else {
                    self.ready_right[slot] = value;
                }
            }
        }
        self.produced_pos += count as u64;
    }

    /// Both sides' stages between the head-stored chunk and the tails over the span, the
    /// produced counts back. While the sides stay joined and feed the model the same frames,
    /// the model runs once and its output stands for both; the first span that feeds them
    /// different frames parts them (`joined`). **Mono** keeps them joined.
    fn model_stages(&mut self, at: usize, len: usize) -> [usize; 2] {
        if self.running[0].is_none() || self.running[1].is_none() {
            return [self.model_stage(0, at, len), self.model_stage(1, at, len)];
        }
        let fed = [self.model_input(0, at, len), self.model_input(1, at, len)];
        // Mono joins the sides whatever they hold: the left instance's output stands for both
        // (a side's resampler leg may still carry the stereo it had before), and a later
        // stereo span parts them from the left one's state.
        if self.mono() {
            self.joined = true;
        }
        // Compared bit for bit (-0.0 and 0.0 count as different frames), and only while the
        // sides are still joined: once parted they stay apart until a reset or Mono.
        let same = self.joined
            && (self.mono()
                || (fed[0] == fed[1]
                    && self.model_io[0][..fed[0]]
                        .iter()
                        .zip(&self.model_io[1][..fed[1]])
                        .all(|(l, r)| l.to_bits() == r.to_bits())));
        if self.joined && !same {
            // The sides part here: the right instance takes the state the left one reached
            // for both, before either runs this span.
            if let [Some(left), Some(right)] = &mut self.running {
                right.copy_state_from(left);
            }
            self.joined = false;
        }
        if self.joined {
            if let Some(model) = self.running[0].as_mut() {
                model.process_buffer(&mut self.model_io[0][..fed[0]]);
            }
            let [left, right] = &mut self.model_io;
            right[..fed[0]].copy_from_slice(&left[..fed[0]]);
            // Both legs run at the same rates from the same start, so they feed alike; the right
            // side takes what the left one's model gave.
            return [self.model_output(0, fed[0]), self.model_output(1, fed[0])];
        }
        for (side, &n) in fed.iter().enumerate() {
            if let Some(model) = self.running.get_mut(side).and_then(|slot| slot.as_mut()) {
                model.process_buffer(&mut self.model_io[side][..n]);
            }
        }
        [self.model_output(0, fed[0]), self.model_output(1, fed[1])]
    }

    /// One side's stage without a running model: the trims and EQ stand in for it, with no DC
    /// blocker to run. The produced frames land in `stage_out[side]`; the count comes back.
    fn model_stage(&mut self, side: usize, at: usize, len: usize) -> usize {
        for (k, &value) in self.chunk[side][at..at + len].iter().enumerate() {
            self.stage_out[side][k] = f64::from(value);
        }
        len
    }

    /// One side's span into the model's buffer: a copy when the model's rate is the project's,
    /// else through the leg into the model's rate. The frames fed to the model come back.
    fn model_input(&mut self, side: usize, at: usize, len: usize) -> usize {
        if self.rates_match() {
            self.model_io[side][..len].copy_from_slice(&self.chunk[side][at..at + len]);
            return len;
        }
        for (k, &value) in self.chunk[side][at..at + len].iter().enumerate() {
            self.chunk_f64[side][k] = f64::from(value);
        }
        let fed = self.sides[side].into_model.process(&self.chunk_f64[side][..len], &mut self.model_input[side]);
        for (k, value) in self.model_input[side].iter().take(fed).enumerate() {
            self.model_io[side][k] = *value as f32;
        }
        fed
    }

    /// One side's model output (`fed` frames in `model_io[side]`) through its DC blocker, and
    /// back to the project's rate when the model runs at another one. The produced frames land
    /// in `stage_out[side]`; the count comes back.
    fn model_output(&mut self, side: usize, fed: usize) -> usize {
        if self.rates_match() {
            // The DC blocker only ever sees the span's frames: the staging list is longer
            // than a span, and feeding it the slots past the span would drag its state off
            // with old values.
            for (k, io) in self.model_io[side].iter().take(fed).enumerate() {
                self.stage_out[side][k] = self.sides[side].dc.process(f64::from(*io));
            }
            return fed;
        }
        for (k, io) in self.model_io[side].iter().take(fed).enumerate() {
            self.dc_staged[side][k] = self.sides[side].dc.process(f64::from(*io));
        }
        self.sides[side].out_of_model.process(&self.dc_staged[side][..fed], &mut self.stage_out[side])
    }
}

impl NamAmp {
    /// The stream's per-frame loop for [`Device::process`], in position terms.
    fn stream(&mut self, buffer: &mut [f32]) {
        for pair in buffer.as_chunks_mut::<2>().0 {
            let in_at = self.in_pos;
            let input = [pair[0], pair[1]];
            // The output CHUNK frames behind — plus the legs' holdback when they run: produced
            // the moment this frame is fed.
            match in_at.checked_sub(CHUNK as u64 + u64::from(self.leg_hold)) {
                Some(p) => {
                    let slot = (p as usize) & (RING - 1);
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

impl Device for NamAmp {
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
        let was_on = self.value(param::EQ_ON) >= 0.5;
        if self.params.set(index, value).is_none() {
            return;
        }
        match index {
            param::INPUT_GAIN => self.input_gain.set_target(self.input_target()),
            param::OUTPUT_VOLUME => self.output_volume.set_target(self.output_target()),
            param::DELAY => {
                let rate = self.sample_rate.max(1.0);
                let frames = (self.value(param::DELAY) * rate).clamp(0.0, (MAX_DELAY_SECONDS * rate).floor());
                self.delay_frames.set_target(frames as f32);
            }
            param::EQ_ON => {
                // A bypassed EQ has not seen the signal; do not resume from the state it held
                // before the bypass. A write that keeps it on keeps its history.
                if !was_on && self.value(param::EQ_ON) >= 0.5 {
                    for side in &mut self.sides {
                        side.bass.reset();
                        side.mid.reset();
                        side.treble.reset();
                    }
                }
            }
            param::EQ_BASS | param::EQ_MID | param::EQ_TREBLE | param::EQ_MID_FREQ => self.tune(),
            param::HQ => self.apply_hq(),
            _ => {}
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn latency(&self) -> u32 {
        // One fixed chunk, plus the resampler legs' holdback when they run: the delivery never
        // reads a slot the legs' production has not reached, and the engine's compensation
        // knows the stream's whole placement.
        CHUNK as u32 + self.leg_hold
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        self.stream(buffer);
    }
}

#[cfg(test)]
mod tests;
