// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Low-frequency oscillator waveforms.
//!
//! The waveforms are pure functions of a position in cycles, so a device can derive the position
//! from the song position (for tempo-synced modulation that lands on the same spot however
//! playback got there) or accumulate it itself. The random waveform is a hash of the cycle
//! number, so it is repeatable too.

use crate::usable_sample_rate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    /// A new random value at the start of every cycle, held for the cycle.
    Random,
}

impl Shape {
    /// Every shape, in the order devices list them.
    pub const ALL: [Shape; 6] =
        [Shape::Sine, Shape::Triangle, Shape::SawUp, Shape::SawDown, Shape::Square, Shape::Random];
}

/// The waveform at `cycles` (any real number; the integer part counts cycles), from -1.0 to 1.0.
/// Sine and triangle start at their center, rising, so a phase offset of a quarter cycle reaches
/// the top. The saws sweep the whole range each cycle, square is high for the first half and low
/// for the second, and random holds a hash of the cycle number. Non-finite input gives 0.0.
pub fn wave(shape: Shape, cycles: f64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let phase = cycles - cycles.floor();
    match shape {
        Shape::Sine => (std::f64::consts::TAU * phase).sin(),
        Shape::Triangle => {
            if phase < 0.25 {
                4.0 * phase
            } else if phase < 0.75 {
                2.0 - 4.0 * phase
            } else {
                4.0 * phase - 4.0
            }
        }
        Shape::SawUp => 2.0 * phase - 1.0,
        Shape::SawDown => 1.0 - 2.0 * phase,
        Shape::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        Shape::Random => random(cycles.floor()),
    }
}

/// A smoothly wandering random curve from -1.0 to 1.0 at `cycles`: a new random value at the
/// start of every cycle (the same ones [`Shape::Random`] holds), reached from the one before by
/// a cosine glide over the cycle, so it never jumps. Non-finite input gives 0.0.
pub fn wander(cycles: f64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    let cycle = cycles.floor();
    let glide = (1.0 - (std::f64::consts::PI * (cycles - cycle)).cos()) / 2.0;
    let (from, to) = (random(cycle - 1.0), random(cycle));
    from + (to - from) * glide
}

/// A repeatable pseudo-random value from -1.0 to 1.0 for cycle number `cycle` (splitmix64).
fn random(cycle: f64) -> f64 {
    random_seeded(cycle, 0)
}

/// A repeatable pseudo-random value from -1.0 to 1.0 for cycle number `cycle`, mixed with
/// `seed` so each voice or oscillator can have its own sequence.
pub fn random_seeded(cycle: f64, seed: u64) -> f64 {
    if !cycle.is_finite() {
        return 0.0;
    }
    let mut x = (cycle as i64 as u64)
        .wrapping_add(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(seed.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// The nine modulation shapes of the Subtractive instrument's LFO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModShape {
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    SampleHold,
    Wander,
    LinearEnvelope,
    ExponentialEnvelope,
}

impl ModShape {
    /// The shape at an LFO wave choice index.
    pub fn from_index(index: usize) -> Option<Self> {
        Some(match index {
            0 => Self::Sine,
            1 => Self::Triangle,
            2 => Self::SawUp,
            3 => Self::SawDown,
            4 => Self::Square,
            5 => Self::SampleHold,
            6 => Self::Wander,
            7 => Self::LinearEnvelope,
            8 => Self::ExponentialEnvelope,
            _ => return None,
        })
    }

    /// Whether this shape is a one-shot envelope rather than a repeating wave.
    pub fn is_one_shot(self) -> bool {
        matches!(self, Self::LinearEnvelope | Self::ExponentialEnvelope)
    }
}

/// A modulation waveform at `cycles`, from -1 to 1 for periodic shapes and 0 to 1 for the
/// one-shot envelopes (which finish after one cycle and then hold zero). `seed` gives Sample &
/// Hold and Wander their own sequence.
pub fn mod_wave(shape: ModShape, cycles: f64, seed: u64) -> f64 {
    if !cycles.is_finite() {
        return 0.0;
    }
    match shape {
        ModShape::Sine => wave(Shape::Sine, cycles),
        ModShape::Triangle => wave(Shape::Triangle, cycles),
        ModShape::SawUp => wave(Shape::SawUp, cycles),
        ModShape::SawDown => wave(Shape::SawDown, cycles),
        ModShape::Square => wave(Shape::Square, cycles),
        ModShape::SampleHold => random_seeded(cycles.floor(), seed),
        ModShape::Wander => {
            let cycle = cycles.floor();
            let glide = (1.0 - (std::f64::consts::PI * (cycles - cycle)).cos()) / 2.0;
            let (from, to) = (random_seeded(cycle - 1.0, seed), random_seeded(cycle, seed));
            from + (to - from) * glide
        }
        ModShape::LinearEnvelope => {
            if cycles < 0.0 || cycles >= 1.0 {
                0.0
            } else {
                1.0 - cycles
            }
        }
        ModShape::ExponentialEnvelope => {
            if cycles < 0.0 || cycles >= 1.0 {
                0.0
            } else {
                let end = (-5.0f64).exp();
                ((cycles * -5.0).exp() - end) / (1.0 - end)
            }
        }
    }
}

/// The waveforms of Suhina's LFO device, in the order its shape parameter lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfoWave {
    Sine,
    Triangle,
    Square,
    SawUp,
    SawDown,
    SampleHold,
    SmoothRandom,
}

impl LfoWave {
    /// Every waveform, in parameter order.
    pub const ALL: [Self; 7] =
        [Self::Sine, Self::Triangle, Self::Square, Self::SawUp, Self::SawDown, Self::SampleHold, Self::SmoothRandom];

    /// The waveform at a shape parameter's index, clamped to the list.
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index.min(Self::ALL.len() - 1)).copied().unwrap_or(Self::Sine)
    }

    /// The waveform at `cycles` (any real number), from -1.0 to 1.0.
    pub fn value(self, cycles: f64) -> f64 {
        match self {
            Self::Sine => wave(Shape::Sine, cycles),
            Self::Triangle => wave(Shape::Triangle, cycles),
            Self::Square => wave(Shape::Square, cycles),
            Self::SawUp => wave(Shape::SawUp, cycles),
            Self::SawDown => wave(Shape::SawDown, cycles),
            Self::SampleHold => mod_wave(ModShape::SampleHold, cycles, 0),
            Self::SmoothRandom => mod_wave(ModShape::Wander, cycles, 0),
        }
    }
}

/// Names of the LFO's tempo-synced cycle lengths, in the order the time parameter lists them.
pub const LFO_TIME_NAMES: [&str; 16] = [
    "4 Bars",
    "2 Bars",
    "1 Bar",
    "1/2 Dotted",
    "1/2",
    "1/2 Triplet",
    "1/4 Dotted",
    "1/4",
    "1/4 Triplet",
    "1/8 Dotted",
    "1/8",
    "1/8 Triplet",
    "1/16 Dotted",
    "1/16",
    "1/16 Triplet",
    "1/32",
];

/// Length of each synced LFO cycle in beats, matching [`LFO_TIME_NAMES`].
pub const LFO_TIME_BEATS: [f64; 16] =
    [16.0, 8.0, 4.0, 3.0, 2.0, 4.0 / 3.0, 1.5, 1.0, 2.0 / 3.0, 0.75, 0.5, 1.0 / 3.0, 0.375, 0.25, 1.0 / 6.0, 0.125];

/// Index of "1/4" in [`LFO_TIME_NAMES`], the LFO's default synced length.
pub const DEFAULT_LFO_TIME: usize = 7;

/// One synced LFO cycle's length in beats at a time parameter's index, clamped to the list.
pub fn lfo_time_beats(index: f64) -> f64 {
    let index = if index.is_nan() { DEFAULT_LFO_TIME } else { index.round().clamp(0.0, 15.0) as usize };
    LFO_TIME_BEATS.get(index).copied().unwrap_or(1.0)
}

/// The settings of the LFO device's signal: its waveform, speed, depth, offset, phase, fade-in,
/// smoothing, jitter and hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoSettings {
    pub wave: LfoWave,
    /// Tempo-synced (one cycle per `cycle_beats` song beats) when true, else `rate_hz` cycles a second.
    pub synced: bool,
    pub rate_hz: f64,
    pub cycle_beats: f64,
    /// Depth of the swing, 0 to 1.
    pub depth: f64,
    /// Bias of the center, -1 to 1: the output is `0.5 + 0.5 * (offset + wave * depth * gate)`.
    pub offset: f64,
    /// Phase shift in cycles.
    pub phase: f64,
    /// Seconds of transport playing before the LFO's swing starts.
    pub delay: f64,
    /// Seconds the swing takes to fade in after the delay.
    pub attack: f64,
    /// Width of the moving average applied to the waveform, 0 (off) to 1.
    pub smooth: f64,
    /// Repeatable per-cycle timing jitter, 0 (none) to 1 (up to five percent of a cycle).
    pub jitter: f64,
    /// Freeze the output at its held value; new samples stay flat at that value.
    pub hold: bool,
}

impl Default for LfoSettings {
    fn default() -> Self {
        Self {
            wave: LfoWave::Sine,
            synced: false,
            rate_hz: 1.0,
            cycle_beats: 1.0,
            depth: 1.0,
            offset: 0.0,
            phase: 0.0,
            delay: 0.0,
            attack: 0.0,
            smooth: 0.0,
            jitter: 0.0,
            hold: false,
        }
    }
}

impl LfoSettings {
    /// Finite, in-range settings; invalid numbers become their defaults.
    pub fn sanitized(self) -> Self {
        let default = Self::default();
        let finite = |v: f64, fallback: f64| if v.is_finite() { v } else { fallback };
        Self {
            wave: self.wave,
            synced: self.synced,
            rate_hz: finite(self.rate_hz, default.rate_hz).clamp(0.01, 20.0),
            cycle_beats: finite(self.cycle_beats, default.cycle_beats).clamp(1.0e-6, 1.0e6),
            depth: finite(self.depth, default.depth).clamp(0.0, 1.0),
            offset: finite(self.offset, default.offset).clamp(-1.0, 1.0),
            phase: finite(self.phase, default.phase),
            delay: finite(self.delay, default.delay).clamp(0.0, 3_600.0),
            attack: finite(self.attack, default.attack).clamp(0.0, 3_600.0),
            smooth: finite(self.smooth, default.smooth).clamp(0.0, 1.0),
            jitter: finite(self.jitter, default.jitter).clamp(0.0, 1.0),
            hold: self.hold,
        }
    }

    /// The signed waveform value (-1 to 1) at absolute cycle position `cycles`, with the settings'
    /// jitter and smoothing applied. This is the raw sine/wave swing before depth and offset.
    pub fn wave_at(&self, cycles: f64) -> f64 {
        let jitter = if self.jitter > 0.0 && cycles.is_finite() {
            self.jitter * 0.05 * random_seeded(cycles.floor(), 0x4a49_5454)
        } else {
            0.0
        };
        let cycle = cycles + jitter;
        let smooth = self.smooth.clamp(0.0, 1.0);
        if smooth <= 0.0 {
            return self.wave.value(cycle);
        }
        // Five weighted samples over a window of at most 8% of a cycle each way.
        const WEIGHTS: [f64; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
        let radius = smooth * 0.08;
        let mut sum = 0.0;
        for (index, weight) in WEIGHTS.iter().enumerate() {
            let offset = (index as f64 - 2.0) * 0.5 * radius;
            sum += self.wave.value(cycle + offset) * weight;
        }
        sum / 9.0
    }

    /// The output (0 to 1) at absolute cycle position `cycles` with fade-in `gate`, applying
    /// `depth` and `offset` to [`Self::wave_at`]. Bipolar and unipolar parameter mappings both
    /// start from this normalized output.
    pub fn output_at(&self, cycles: f64, gate: f64) -> f64 {
        (0.5 + 0.5 * (self.offset + self.wave_at(cycles) * self.depth * gate)).clamp(0.0, 1.0)
    }
}

/// One value of the LFO: its output 0 to 1, its cycle position 0 to 1, its fade-in gate 0 to 1,
/// and its absolute cycle position (cycle number plus phase, so random waveforms stay
/// repeatable across the cycle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoSample {
    pub value: f64,
    pub phase: f64,
    pub gate: f64,
    pub cycles: f64,
}

/// An LFO's position and output across blocks. Synced cycles follow the song beat; free cycles
/// advance in hertz while the transport plays and keep their phase across stops. While stopped
/// the last output is held. Delay and attack count seconds of playing since the transport started.
#[derive(Debug, Clone, PartialEq)]
pub struct Lfo {
    settings: LfoSettings,
    free_cycles: f64,
    /// Synced mode: beats added to the song beat so a retrigger or hold resumes at its phase.
    sync_offset: f64,
    elapsed: f64,
    was_playing: bool,
    output: f64,
    phase: f64,
    gate: f64,
    cycles: f64,
    /// Whether hold was active while playing, so leaving it restores the frozen synced phase.
    held: bool,
    /// Whether this playback run has already cleared a synced offset on its first block.
    run_started: bool,
}

impl Lfo {
    /// A new LFO at `settings`, holding its first value (the cycle at beat 0, before any delay).
    pub fn new(settings: LfoSettings) -> Self {
        let settings = settings.sanitized();
        let mut lfo = Self {
            settings,
            free_cycles: 0.0,
            sync_offset: 0.0,
            elapsed: 0.0,
            was_playing: false,
            output: lfo_center(settings),
            phase: settings.phase.rem_euclid(1.0),
            gate: 0.0,
            cycles: settings.phase,
            held: false,
            run_started: false,
        };
        // Hold freezes an LFO that is already running, but a new LFO still starts at its real
        // first sample instead of the center placeholder.
        let hold = lfo.settings.hold;
        lfo.settings.hold = false;
        let first = lfo.sample(120.0, 0.0, true, 0, 48_000.0);
        lfo.settings.hold = hold;
        lfo.output = first.value;
        lfo.phase = first.phase;
        lfo.gate = first.gate;
        lfo.cycles = first.cycles;
        lfo
    }

    /// Replaces the settings, keeping the running position and held output. A Phase change
    /// shifts the frozen absolute cycle position too, so releasing Hold resumes at the shifted
    /// phase and the displayed cycle stays in step with the new setting.
    pub fn set_settings(&mut self, settings: LfoSettings) {
        let settings = settings.sanitized();
        let shift = settings.phase - self.settings.phase;
        if shift.is_finite() && shift != 0.0 {
            self.cycles += shift;
            self.phase = self.cycles.rem_euclid(1.0);
        }
        self.settings = settings;
    }

    pub fn settings(&self) -> LfoSettings {
        self.settings
    }

    /// The output at the last block processed, 0 to 1.
    pub fn value(&self) -> f64 {
        self.output
    }

    /// The cycle position at the last block processed, 0 to 1.
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// The fade-in gate at the last block processed, 0 to 1.
    pub fn gate(&self) -> f64 {
        self.gate
    }

    /// The absolute cycle position at the last block processed (cycle number plus phase).
    pub fn cycles(&self) -> f64 {
        self.cycles
    }

    /// Seconds of transport playing since the last start, up to the last block processed.
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }

    /// Notes the block's song position before sampling it: entering hold records that the phase
    /// stopped, and leaving it shifts synced phase so playback resumes at the frozen absolute
    /// cycle position, whatever beat the frozen phase came from. A playback start from a stop
    /// clears a synced retrigger/hold-release offset unless Hold is still on, so the next run
    /// returns to the song's beat. Calling it more than once for the same block is harmless.
    /// Never allocates.
    pub fn begin_block(&mut self, beat: f64, playing: bool) {
        if !playing {
            self.run_started = false;
            return;
        }
        if !beat.is_finite() {
            return;
        }
        if self.settings.hold {
            self.held = true;
            return;
        }
        if !self.was_playing && !self.run_started {
            self.sync_offset = 0.0;
            self.held = false;
        } else if std::mem::take(&mut self.held) && self.settings.synced {
            // Put this beat's cycle at the frozen absolute position: cycles = (beat +
            // sync_offset) / cycle_beats + phase.
            self.sync_offset = (self.cycles - self.settings.phase) * self.settings.cycle_beats - beat;
        }
        self.run_started = true;
    }

    /// Jumps the current cycle to the `phase` setting: free cycles restart at zero and synced
    /// cycles get an offset that puts them at `phase` on `beat`. Never allocates.
    pub fn retrigger(&mut self, beat: f64) {
        self.free_cycles = 0.0;
        self.sync_offset = if beat.is_finite() { -beat } else { 0.0 };
        self.cycles = self.settings.phase;
        self.phase = self.cycles.rem_euclid(1.0);
        self.held = self.settings.hold;
    }

    /// Advances the playing clock (fade-in elapsed time and free-running phase) without
    /// evaluating a synced beat, for a stopped source whose delayed target still hears its
    /// playing tail. Hold keeps the fade and free phase frozen, as in [`Lfo::advance`]. Never
    /// allocates.
    pub fn advance_playing_clock(&mut self, frames: usize, sample_rate: f64) {
        if frames == 0 {
            return;
        }
        if self.settings.hold {
            if !self.was_playing {
                self.elapsed = 0.0;
            }
            self.was_playing = true;
            return;
        }
        let sample_rate = usable_sample_rate(sample_rate);
        let started = !self.was_playing;
        let elapsed0 = if started { 0.0 } else { self.elapsed };
        self.elapsed = (elapsed0 + frames as f64 / sample_rate).min(1.0e9);
        if !self.settings.synced {
            let cycles = self.free_cycles + self.settings.rate_hz / sample_rate * frames as f64;
            self.free_cycles = if cycles.is_finite() { cycles.rem_euclid(1.0e12) } else { 0.0 };
        }
        self.was_playing = true;
    }

    /// The sample at `frame` of the block starting at (`tempo`, `beat`), before [`Self::advance`]
    /// moves the state across the block. While stopped or held, returns the held sample.
    pub fn sample(&self, tempo: f64, beat: f64, playing: bool, frame: usize, sample_rate: f64) -> LfoSample {
        if !playing || self.settings.hold {
            return LfoSample { value: self.output, phase: self.phase, gate: self.gate, cycles: self.cycles };
        }
        let sample_rate = usable_sample_rate(sample_rate);
        let tempo = tempo_or_default(tempo);
        let elapsed = if self.was_playing { self.elapsed } else { 0.0 } + frame as f64 / sample_rate;
        let gate = gate_at(elapsed, self.settings.delay, self.settings.attack);
        let cycles = if self.settings.synced {
            let beat = if beat.is_finite() { beat } else { 0.0 };
            (beat + self.sync_offset + frame as f64 * beats_per_frame(tempo, sample_rate)) / self.settings.cycle_beats
                + self.settings.phase
        } else {
            self.free_cycles + frame as f64 * self.settings.rate_hz / sample_rate + self.settings.phase
        };
        let value = self.settings.output_at(cycles, gate);
        let cycles = if cycles.is_finite() { cycles } else { 0.0 };
        let phase = cycles.rem_euclid(1.0);
        LfoSample { value, phase, gate, cycles }
    }

    /// Moves the state across a block of `frames` frames starting at (`tempo`, `beat`). While
    /// stopped the held value and position stay; a new start resets the delay/attack clock. Hold
    /// freezes the output and position until released.
    pub fn advance(&mut self, tempo: f64, beat: f64, playing: bool, frames: usize, sample_rate: f64) {
        if !playing {
            self.was_playing = false;
            self.run_started = false;
            return;
        }
        if frames == 0 {
            self.run_started = false;
            return;
        }
        self.begin_block(beat, playing);
        if self.settings.hold {
            if !self.was_playing {
                self.elapsed = 0.0;
            }
            self.was_playing = true;
            return;
        }
        let started = !self.was_playing;
        let elapsed0 = if started { 0.0 } else { self.elapsed };
        let sample_rate = usable_sample_rate(sample_rate);
        let last = self.sample(tempo, beat, true, frames - 1, sample_rate);
        self.output = last.value;
        self.phase = last.phase;
        self.gate = last.gate;
        self.cycles = last.cycles;
        self.elapsed = (elapsed0 + frames as f64 / sample_rate).min(1.0e9);
        if !self.settings.synced {
            let cycles = self.free_cycles + self.settings.rate_hz / sample_rate * frames as f64;
            self.free_cycles = if cycles.is_finite() { cycles.rem_euclid(1.0e12) } else { 0.0 };
        }
        self.was_playing = true;
    }
}

fn lfo_center(settings: LfoSettings) -> f64 {
    (0.5 + 0.5 * settings.offset).clamp(0.0, 1.0)
}

/// The delay-and-attack fade-in gate of an LFO whose transport has played `elapsed` seconds.
pub fn gate_at(elapsed: f64, delay: f64, attack: f64) -> f64 {
    if elapsed < delay {
        0.0
    } else if attack <= 0.0 {
        1.0
    } else {
        ((elapsed - delay) / attack).clamp(0.0, 1.0)
    }
}

fn tempo_or_default(tempo: f64) -> f64 {
    if tempo.is_finite() && tempo > 0.0 { tempo.clamp(1.0, 1_000.0) } else { 120.0 }
}

fn beats_per_frame(tempo: f64, sample_rate: f64) -> f64 {
    tempo / 60.0 / sample_rate
}

#[cfg(test)]
#[path = "lfo_tests.rs"]
mod tests;
