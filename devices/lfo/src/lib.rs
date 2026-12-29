// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO: a modulation source effect that passes audio through unchanged. Its output follows the
//! song position in tempo-synced mode or advances in hertz while the transport plays, and it
//! hands its live value, phase, fade gate, cycle position and rate to the host for the panel
//! and for mapped parameters (`docs/spec/lfo.md`).

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, MAX_SCOPE_BATCH, ParamBank, ParamInfo,
    ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::lfo::{DEFAULT_LFO_TIME, LFO_TIME_NAMES, Lfo, LfoSettings, LfoWave, lfo_time_beats};

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const WAVE: usize = 0;
    pub const SYNC: usize = 1;
    pub const RATE: usize = 2;
    pub const TIME: usize = 3;
    pub const DEPTH: usize = 4;
    pub const OFFSET: usize = 5;
    pub const PHASE: usize = 6;
    pub const DELAY: usize = 7;
    pub const ATTACK: usize = 8;
    pub const SMOOTH: usize = 9;
    pub const JITTER: usize = 10;
    pub const HOLD: usize = 11;
    pub const RETRIGGER: usize = 12;
    pub(crate) const COUNT: usize = 13;
}

const WAVE_NAMES: [&str; 7] = ["Sine", "Triangle", "Square", "Saw Up", "Saw Down", "Sample & Hold", "Smooth Random"];
const TIME_NAMES: [&str; 16] = LFO_TIME_NAMES;

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::choice("wave", "Waveform", &WAVE_NAMES, 0),
    ParamInfo::toggle("sync", "Sync", false),
    ParamInfo::continuous("rate", "Rate", (0.01, 20.0), 1.0, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::choice("time", "Time", &TIME_NAMES, DEFAULT_LFO_TIME),
    ParamInfo::continuous("depth", "Depth", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("offset", "Offset", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("phase", "Phase", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("delay", "Delay", (0.0, 10.0), 0.0, Unit::Seconds, Scale::Linear),
    ParamInfo::continuous("attack", "Attack", (0.0, 10.0), 0.0, Unit::Seconds, Scale::Linear),
    ParamInfo::continuous("smooth", "Smooth", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::continuous("jitter", "Jitter", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::toggle("hold", "Hold", false),
    ParamInfo::toggle("retrigger", "Retrigger", false),
];

pub static INFO: DeviceInfo = DeviceInfo::new("lfo", "LFO", Role::Effect, &PARAMS);

/// The values the LFO hands its panel, in [`Device::readouts`] order: output, phase, gate,
/// absolute cycles, cycles per second, seconds played since the last start, and whether the
/// transport is playing (`#r0` to `#r6`).
pub const READOUT_VALUE: usize = 0;
pub const READOUT_PHASE: usize = 1;
pub const READOUT_GATE: usize = 2;
pub const READOUT_CYCLES: usize = 3;
pub const READOUT_RATE: usize = 4;
pub const READOUT_ELAPSED: usize = 5;
pub const READOUT_PLAYING: usize = 6;

/// Rate of the scope's control-tick samples, in hertz. Above the Nyquist frequency of both the
/// 20 Hz free-rate maximum and the fastest synced rate (1/32 at 999 BPM, about 133 Hz), so the
/// stored history does not alias itself. Drawing decimates the ring across the graph's width
/// without changing the DSP output.
pub const SCOPE_SAMPLE_HZ: f64 = 300.0;

pub struct LfoDevice {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    lfo: Lfo,
    tempo: f64,
    playing: bool,
    readouts: [f32; MAX_READOUTS],
    /// Output samples since the host last called [`Device::take_scope`], at [`SCOPE_SAMPLE_HZ`].
    scope_pending: [f32; MAX_SCOPE_BATCH],
    scope_len: usize,
    /// Frames until the next scope tick, carried across blocks.
    scope_clock: f64,
    /// The display phase accumulator used by the scope while the transport is stopped, in
    /// cycles including the Phase setting. It keeps the scope's sine scrolling live without
    /// changing the stopped modulation output, which the DSP LFO still holds.
    scope_cycles: f64,
    /// The held scope value while Hold is active, so Hold freezes the trace at its level.
    scope_held: Option<f64>,
    /// A rising edge of `retrigger` waits for the next block's song position.
    retrigger_pending: bool,
}

impl Default for LfoDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl LfoDevice {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// The device made for `sample_rate` (ADR 0004 › Amendment: a device is made at its rate).
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    fn at(sample_rate: f64) -> Self {
        let params = ParamBank::new(&PARAMS);
        let lfo = Lfo::new(settings(&params));
        let scope_cycles = lfo.cycles();
        let scope_held = lfo.settings().hold.then(|| lfo.value());
        let mut device = Self {
            sample_rate,
            lfo,
            tempo: 120.0,
            playing: false,
            params,
            readouts: [0.0; MAX_READOUTS],
            scope_pending: [0.0; MAX_SCOPE_BATCH],
            scope_len: 0,
            scope_clock: 0.0,
            scope_cycles,
            scope_held,
            retrigger_pending: false,
        };
        device.write_readouts();
        device
    }

    fn settings(&self) -> LfoSettings {
        settings(&self.params)
    }

    /// Appends one scope sample, keeping the newest [`MAX_SCOPE_BATCH`] when the buffer is full.
    fn push_scope(&mut self, value: f32) {
        if self.scope_len >= MAX_SCOPE_BATCH {
            self.scope_pending.copy_within(1..MAX_SCOPE_BATCH, 0);
            self.scope_len = MAX_SCOPE_BATCH - 1;
        }
        if let Some(slot) = self.scope_pending.get_mut(self.scope_len) {
            *slot = value;
            self.scope_len += 1;
        }
    }

    fn write_readouts(&mut self) {
        self.readouts = [0.0; MAX_READOUTS];
        let settings = self.lfo.settings();
        let rate = if settings.synced { self.tempo / 60.0 / settings.cycle_beats } else { settings.rate_hz };
        self.readouts[READOUT_VALUE] = self.lfo.value() as f32;
        self.readouts[READOUT_PHASE] = self.lfo.phase() as f32;
        self.readouts[READOUT_GATE] = self.lfo.gate() as f32;
        self.readouts[READOUT_CYCLES] = self.lfo.cycles() as f32;
        self.readouts[READOUT_RATE] = rate as f32;
        self.readouts[READOUT_ELAPSED] = self.lfo.elapsed() as f32;
        self.readouts[READOUT_PLAYING] = if self.playing { 1.0 } else { 0.0 };
    }
}

fn settings(params: &ParamBank<{ param::COUNT }>) -> LfoSettings {
    LfoSettings {
        wave: LfoWave::from_index(params.get(param::WAVE).round().max(0.0) as usize),
        synced: params.on(param::SYNC),
        rate_hz: params.get(param::RATE),
        cycle_beats: lfo_time_beats(params.get(param::TIME)),
        depth: params.get(param::DEPTH),
        offset: params.get(param::OFFSET),
        phase: params.get(param::PHASE),
        delay: params.get(param::DELAY),
        attack: params.get(param::ATTACK),
        smooth: params.get(param::SMOOTH),
        jitter: params.get(param::JITTER),
        hold: params.on(param::HOLD),
    }
}

impl Device for LfoDevice {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.lfo = Lfo::new(self.settings());
        self.tempo = 120.0;
        self.playing = false;
        self.scope_len = 0;
        self.scope_clock = 0.0;
        self.scope_cycles = self.lfo.cycles();
        self.scope_held = self.lfo.settings().hold.then(|| self.lfo.value());
        self.retrigger_pending = false;
        self.write_readouts();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let was_retrigger = self.params.get(param::RETRIGGER);
        let old_phase = self.lfo.settings().phase;
        if self.params.set(index, value).is_none() {
            return;
        }
        if index == param::RETRIGGER && was_retrigger < 0.5 && self.params.on(param::RETRIGGER) {
            self.retrigger_pending = true;
        }
        let settings = self.settings();
        let shift = settings.phase - old_phase;
        if shift.is_finite() && shift != 0.0 {
            self.scope_cycles += shift;
        }
        self.lfo.set_settings(settings);
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        let frames = buffer.len() / 2;
        self.tempo = context.tempo_or_default();
        self.playing = context.playing;
        let settings = self.settings();
        self.lfo.set_settings(settings);
        self.lfo.begin_block(context.beat, context.playing);
        if self.retrigger_pending {
            self.lfo.retrigger(context.beat);
            self.retrigger_pending = false;
            self.scope_cycles = settings.phase;
            if !settings.hold {
                self.scope_held = None;
            }
        }
        let tick = (self.sample_rate / SCOPE_SAMPLE_HZ).max(1.0);
        let mut at = self.scope_clock.max(0.0);
        let limit = frames as f64;
        if context.playing {
            // Playback records the actual modulated LFO output (and a held flat line under Hold).
            while at < limit {
                let frame = (at.floor() as usize).min(frames.saturating_sub(1));
                let sample = self.lfo.sample(self.tempo, context.beat, context.playing, frame, self.sample_rate);
                let value = if sample.value.is_finite() { sample.value as f32 } else { 0.0 };
                self.push_scope(value);
                at += tick;
            }
            self.scope_clock = if frames == 0 { at } else { at - limit };
            self.scope_held = settings.hold.then(|| self.lfo.value());
        } else if settings.hold {
            // Hold freezes the live scope at its held level until released.
            let held = *self.scope_held.get_or_insert_with(|| settings.output_at(self.scope_cycles, 1.0));
            let value = if held.is_finite() { held as f32 } else { 0.0 };
            while at < limit {
                self.push_scope(value);
                at += tick;
            }
            self.scope_clock = if frames == 0 { at } else { at - limit };
        } else {
            // Stopped, the scope runs a live display waveform from the same settings (rate in
            // Hz or tempo-synced cycle length) so it scrolls in real time; the engine's mapping
            // plan follows the same phase to modulate live notes while the DSP LFO readouts hold.
            self.scope_held = None;
            let rate = if settings.synced { self.tempo / 60.0 / settings.cycle_beats } else { settings.rate_hz };
            let rate = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
            let start = self.scope_cycles;
            while at < limit {
                let frame = (at.floor() as usize).min(frames.saturating_sub(1));
                let cycles = start + frame as f64 / self.sample_rate * rate;
                let value = settings.output_at(cycles, 1.0) as f32;
                self.push_scope(if value.is_finite() { value } else { 0.0 });
                at += tick;
            }
            self.scope_clock = if frames == 0 { at } else { at - limit };
            if frames > 0 {
                self.scope_cycles = start + frames as f64 / self.sample_rate * rate;
            }
        }
        self.lfo.advance(self.tempo, context.beat, context.playing, frames, self.sample_rate);
        if context.playing {
            self.scope_cycles = self.lfo.cycles();
        }
        self.write_readouts();
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        Some(self.readouts)
    }

    fn take_scope(&mut self, out: &mut [f32]) -> usize {
        let count = self.scope_len.min(out.len());
        if let (Some(dst), Some(src)) = (out.get_mut(..count), self.scope_pending.get(..count)) {
            dst.copy_from_slice(src);
        }
        self.scope_len = 0;
        count
    }
}

#[cfg(test)]
mod tests;
