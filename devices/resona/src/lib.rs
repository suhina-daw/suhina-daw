// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Resona: a stereo physical-modeling resonator effect (docs/spec/resona.md).
//!
//! Incoming audio drives one resonator per side: a bank of damped modes for Beam, Marimba,
//! String, Membrane and Plate, or a dispersive delay-line waveguide for Pipe and Tube. The two
//! sides are detuned by Spread and heard at Pos. L and Pos. R, and a stereo Width blends them.
//! The resonator output passes through Bleed, an optional band-pass (Filter), Gain and a
//! stereo-linked limiter before it joins the dry path. Dry/Wet scales the excitation into the
//! resonators and the dry signal, as a player's touch does, so lowering it does not cut a ring
//! already sounding.
//!
//! A two-channel LFO can swing each side's resonator pitch (Phase, Spin and sync included), and
//! MIDI notes can set the pitch when Frequency is on (Transpose, Fine, pitch bend, Off Decay).
//! Sound parameters are smoothed; the modal and waveguide coefficients glide at the control
//! rate. Nothing on the audio path allocates, locks or logs.

pub mod panel;

#[cfg(test)]
mod tests;

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, MAX_READOUTS, NoteEvent, ParamBank, ParamInfo,
    ProcessContext, Role, Scale, Unit, check_sample_rate,
};
use suhina_dsp::biquad::BUTTERWORTH_Q;
use suhina_dsp::gain::db_to_gain_f64;
use suhina_dsp::lfo::{Shape, wander, wave};
use suhina_dsp::peak_limiter::PeakLimiter;
use suhina_dsp::resonator::{MAX_MODAL_MODES, ModalMode, Waveguide, WaveguideConfig, allpass_for_delay, allpass_phase};
use suhina_dsp::sync::beats_per_frame;
use suhina_dsp::{Biquad, Coefficients, DrivenModal, Smoother, time_constant};

/// Ramp for levels, mix, width, bleed and the filter blend.
pub const RAMP_SECONDS: f64 = 0.02;
/// Time constant of the pitch glide when Tune, Spread, a note or the LFO moves.
pub const PITCH_SMOOTH_SECONDS: f64 = 0.003;
/// Time constant of the crossfade between the modal bank and the waveguide models.
pub const MODEL_BLEND_SECONDS: f64 = 0.015;
/// Time constant of a released note's extra damping approaching its target.
pub const OFF_DECAY_SMOOTH_SECONDS: f64 = 0.003;
/// Control-rate update period in frames: absolute-frame aligned, so block sizes never change the
/// sound.
pub const CONTROL_FRAMES: u64 = 16;
/// How fast modal coefficients move toward a new target at each control tick.
const MODAL_COEFFICIENT_STEP: f64 = 0.2;
/// How fast waveguide coefficients other than its delay move toward a new target.
const WAVEGUIDE_COEFFICIENT_STEP: f64 = 0.25;
/// Longest delay line a waveguide needs (Pipe at its lowest Tune plus end corrections).
const WAVEGUIDE_MAX_SECONDS: f64 = 0.08;
/// Look-ahead and release of the output limiter.
const LIMITER_LOOKAHEAD_SECONDS: f64 = 0.001;
const LIMITER_RELEASE_SECONDS: f64 = 0.05;
/// Gain into the modal bank. Calibrated so a default Beam impulse leaves the resonator near the
/// level observed for the reference device.
const MODAL_INPUT_GAIN: f64 = 0.14;
/// Gain into and out of a waveguide. The output gain makes up for the output low-pass's broad
/// impulse response, so a default Pipe or Tube impulse leaves the resonator near -16 dB.
const WAVEGUIDE_INPUT_GAIN: f64 = 0.2;
const WAVEGUIDE_OUTPUT_GAIN: f64 = 50.0;
/// Fundamental T60 at the default Material, relative to the Decay setting (observed: 0.86).
const DECAY_SCALE: f64 = 0.86;
/// How far Off Decay at 100 % speeds a released note's damping (about 35 times, observed).
const MAX_OFF_DECAY: f64 = 35.0;

/// Resonator type indices, in [`TYPE_NAMES`] order.
pub mod resonator_type {
    pub const BEAM: usize = 0;
    pub const MARIMBA: usize = 1;
    pub const STRING: usize = 2;
    pub const MEMBRANE: usize = 3;
    pub const PLATE: usize = 4;
    pub const PIPE: usize = 5;
    pub const TUBE: usize = 6;
}

/// Parameter indices, in [`INFO`] order.
pub mod param {
    pub const TYPE: usize = 0;
    pub const QUALITY: usize = 1;
    pub const DECAY: usize = 2;
    pub const MATERIAL: usize = 3;
    pub const RADIUS: usize = 4;
    pub const BRIGHTNESS: usize = 5;
    pub const INHARMONICS: usize = 6;
    pub const OPENING: usize = 7;
    pub const RATIO: usize = 8;
    pub const HIT: usize = 9;
    pub const POS_L: usize = 10;
    pub const POS_R: usize = 11;
    pub const TUNE: usize = 12;
    pub const TRANSPOSE: usize = 13;
    pub const FINE: usize = 14;
    pub const SPREAD: usize = 15;
    pub const LFO_AMOUNT: usize = 16;
    pub const LFO_ON: usize = 17;
    pub const LFO_RATE: usize = 18;
    pub const LFO_SYNC: usize = 19;
    pub const LFO_SYNC_RATE: usize = 20;
    pub const LFO_SHAPE: usize = 21;
    pub const LFO_MODE: usize = 22;
    pub const LFO_SPIN: usize = 23;
    pub const LFO_PHASE: usize = 24;
    pub const LFO_OFFSET: usize = 25;
    pub const FILTER_ON: usize = 26;
    pub const FILTER_FREQ: usize = 27;
    pub const FILTER_WIDTH: usize = 28;
    pub const MIDI_FREQUENCY: usize = 29;
    pub const MIDI_MODE: usize = 30;
    pub const PITCH_BEND_RANGE: usize = 31;
    pub const NOTE_OFF: usize = 32;
    pub const OFF_DECAY: usize = 33;
    pub const GAIN: usize = 34;
    pub const BLEED: usize = 35;
    pub const MIX: usize = 36;
    pub const WIDTH: usize = 37;
    pub(crate) const COUNT: usize = 38;
}

/// Readouts returned to the panel.
pub mod readout {
    /// Limiter gain reduction in decibels (zero or positive), for the limiter LED.
    pub const LIMITER: usize = 0;
    /// The nearest MIDI key of the current base pitch, for the note readout.
    pub const NOTE: usize = 1;
    /// The cents from that key to the base pitch.
    pub const CENTS: usize = 2;
    /// 1 while the device publishes live readouts, so a panel can tell a missing readout (0)
    /// from a real key 0 or a real zero reading.
    pub const LIVE: usize = 3;
}

const TYPE_NAMES: [&str; 7] = ["Beam", "Marimba", "String", "Membrane", "Plate", "Pipe", "Tube"];
const QUALITY_NAMES: [&str; 4] = ["Eco", "Low", "Med", "High"];
const LFO_SHAPE_NAMES: [&str; 7] = ["Sine", "Square", "Triangle", "SawUp", "SawDown", "Sample & Hold", "Random Ramp"];
const LFO_MODE_NAMES: [&str; 2] = ["Phase", "Spin"];
const MIDI_MODE_NAMES: [&str; 2] = ["Last", "Low"];

/// Synced LFO rates: their labels and length in bars, in the reference device's order.
const LFO_SYNC_RATES: [(&str, f64); 22] = [
    ("8", 8.0),
    ("6", 6.0),
    ("4", 4.0),
    ("3", 3.0),
    ("2", 2.0),
    ("1.5", 1.5),
    ("1", 1.0),
    ("3/4", 0.75),
    ("1/2", 0.5),
    ("3/8", 0.375),
    ("1/3", 1.0 / 3.0),
    ("5/16", 0.3125),
    ("1/4", 0.25),
    ("3/16", 0.1875),
    ("1/6", 1.0 / 6.0),
    ("1/8", 0.125),
    ("1/12", 1.0 / 12.0),
    ("1/16", 1.0 / 16.0),
    ("1/24", 1.0 / 24.0),
    ("1/32", 1.0 / 32.0),
    ("1/48", 1.0 / 48.0),
    ("1/64", 1.0 / 64.0),
];
const LFO_SYNC_RATE_NAMES: [&str; 22] = {
    let mut names = [""; 22];
    let mut i = 0;
    while i < LFO_SYNC_RATES.len() {
        names[i] = LFO_SYNC_RATES[i].0;
        i += 1;
    }
    names
};

static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::in_group("Resonator").choice("type", "Resonance Type", &TYPE_NAMES, resonator_type::BEAM),
    ParamInfo::in_group("Resonator").choice("quality", "Resonator Quality", &QUALITY_NAMES, 2),
    ParamInfo::in_group("Resonator").continuous(
        "decay",
        "Decay",
        (0.05, 35.0),
        1.32,
        Unit::Seconds,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Resonator").continuous("material", "Material", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("radius", "Radius", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("brightness", "Bright", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous(
        "inharmonics",
        "Inharm",
        (-1.0, 1.0),
        0.0,
        Unit::Percent,
        Scale::Linear,
    ),
    ParamInfo::in_group("Resonator").continuous("opening", "Opening", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("ratio", "Ratio", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("hit", "Hit", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("posL", "Pos. L", (0.0, 1.0), 0.1, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous("posR", "Pos. R", (0.0, 1.0), 0.9, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Resonator").continuous(
        "tune",
        "Tune",
        (16.35, 4_186.0),
        261.63,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Resonator").integer("transpose", "Transpose", (-48, 48), 0, Unit::Semitones),
    ParamInfo::in_group("Resonator").integer("fine", "Fine", (-50, 50), 0, Unit::None),
    ParamInfo::in_group("Resonator").continuous("spread", "Spread", (-1.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("LFO").continuous("lfoAmount", "LFO Amount", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("LFO").toggle("lfoOn", "LFO On/Off", false),
    ParamInfo::in_group("LFO").continuous("lfoRate", "LFO Rate", (0.01, 10.0), 0.32, Unit::Hertz, Scale::Logarithmic),
    ParamInfo::in_group("LFO").toggle("lfoSync", "LFO Sync", false),
    ParamInfo::in_group("LFO").choice("lfoSyncRate", "LFO Sync Rate", &LFO_SYNC_RATE_NAMES, 4),
    ParamInfo::in_group("LFO").choice("lfoShape", "LFO Shape", &LFO_SHAPE_NAMES, 0),
    ParamInfo::in_group("LFO").choice("lfoMode", "LFO Stereo Mode", &LFO_MODE_NAMES, 0),
    ParamInfo::in_group("LFO").continuous("lfoSpin", "Spin", (0.0, 0.5), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("LFO").continuous("lfoPhase", "Phase", (0.0, 360.0), 180.0, Unit::None, Scale::Linear),
    ParamInfo::in_group("LFO").continuous("lfoOffset", "Offset", (0.0, 360.0), 0.0, Unit::None, Scale::Linear),
    ParamInfo::in_group("Filter").toggle("filterOn", "Filter On/Off", false),
    ParamInfo::in_group("Filter").continuous(
        "filterFreq",
        "Freq",
        (50.0, 18_000.0),
        1_000.0,
        Unit::Hertz,
        Scale::Logarithmic,
    ),
    ParamInfo::in_group("Filter").continuous("filterWidth", "Bdwidth", (0.5, 9.0), 4.0, Unit::None, Scale::Linear),
    ParamInfo::in_group("MIDI").toggle("midiFrequency", "MIDI Frequency", false),
    ParamInfo::in_group("MIDI").choice("midiMode", "MIDI Mode", &MIDI_MODE_NAMES, 0),
    ParamInfo::in_group("MIDI").integer("pitchBendRange", "PB Range", (0, 24), 5, Unit::Semitones),
    ParamInfo::in_group("MIDI").toggle("noteOff", "Note Off", false),
    ParamInfo::in_group("MIDI").continuous("offDecay", "Off Decay", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Output").continuous("gain", "Gain", (-15.0, 15.0), 0.0, Unit::Decibels, Scale::Linear),
    ParamInfo::in_group("Output").continuous("bleed", "Bleed", (0.0, 1.0), 0.0, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Output").continuous("mix", "Dry/Wet", (0.0, 1.0), 0.5, Unit::Percent, Scale::Linear),
    ParamInfo::in_group("Output").continuous("width", "Width", (0.0, 1.0), 1.0, Unit::Percent, Scale::Linear),
];

pub static INFO: DeviceInfo = DeviceInfo::new("resona", "Resona", Role::Effect, &PARAMS);

/// Ratio tables of the tuned bar and the marimba's undercut bar, as multiples of the
/// fundamental (the first marimba ratios are the measured ones; the tail follows the bar's
/// spacing).
const MARIMBA_RATIOS: [f64; MAX_MODAL_MODES] =
    [1.0, 3.96, 10.67, 19.17, 37.27, 48.64, 58.34, 68.93, 80.40, 92.75, 106.0, 120.0, 135.0, 151.0, 168.0, 186.0];

/// The kinds of modal object that have a waveguide rather than modes.
fn is_waveguide(kind: usize) -> bool {
    kind == resonator_type::PIPE || kind == resonator_type::TUBE
}

/// The modal coefficient count of a quality: Eco keeps four modes, Low and Med twelve, High
/// sixteen. Low softens its top (as the measured Low quality does).
fn quality_modes(quality: usize, kind: usize) -> usize {
    if is_waveguide(kind) {
        return MAX_MODAL_MODES;
    }
    match quality {
        0 => 4,
        1 => 12,
        2 => 12,
        _ => 16,
    }
}

fn quality_index(value: f64) -> usize {
    value.round().clamp(0.0, 3.0) as usize
}

fn type_index(value: f64) -> usize {
    value.round().clamp(0.0, 6.0) as usize
}

/// How much faster partial `octaves` above the fundamental loses energy for `material` (-1..1).
fn damping_multiplier(material: f64, octaves: f64) -> f64 {
    let x = if octaves.is_finite() { octaves.max(0.0) } else { 0.0 };
    let base = 1.0 + 0.045 * x;
    let m = if material.is_finite() { material.clamp(-1.0, 1.0) } else { 0.0 };
    let extra = if m < 0.0 {
        // Soft materials: upper partials damp out quickly.
        (-m) * 7.0 * (x / 3.16).powi(3)
    } else if m > 0.0 {
        // Metallic materials: low partials damp out first, high ones ring longer.
        m * 7.0 * (-((x - 0.8) / 2.2).powi(2)).exp()
    } else {
        0.0
    };
    (base + extra).max(0.05)
}

/// T60 multiplier against Decay for a Pipe at `radius` (measured at 0, 50 and 100 %).
fn pipe_decay_factor(radius: f64) -> f64 {
    let r = radius.clamp(0.0, 1.0);
    let factor = 2.875 * r * r - 3.0875 * r + 1.675;
    factor.max(0.05)
}

/// T60 multiplier against Decay for a Tube at `radius`.
fn tube_decay_factor(radius: f64) -> f64 {
    let r = radius.clamp(0.0, 1.0);
    let factor = -0.2675 * r * r + 0.97625 * r + 0.04125;
    factor.max(0.005)
}

/// End correction in seconds of a Pipe or Tube at `radius` (0..1), added to the tuned period.
/// At the default Radius 50 % this puts Pipe at 251 Hz and Tube at 241 Hz for C4, as measured.
fn end_correction_seconds(kind: usize, radius: f64) -> f64 {
    let r = radius.clamp(0.0, 1.0);
    let fall = (1.0 - r).powi(3);
    if kind == resonator_type::TUBE { 0.000098 + 0.001916 * fall } else { 0.000049 + 0.000816 * fall }
}

/// The 4th-order Butterworth output-low-pass corner of a Pipe or Tube as a multiple of its
/// fundamental, against Radius. It gives the reference's dark default Pipe/Tube (the second
/// harmonic about -22 dB for a Pipe, the third about -38 dB), brightened toward Radius ends.
fn wave_output_cutoff_ratio(kind: usize, radius: f64) -> f64 {
    let r = radius.clamp(0.0, 1.0);
    let points: &[(f64, f64)] = if kind == resonator_type::TUBE {
        &[(0.0, 1.4), (0.5, 1.36), (0.75, 2.5), (1.0, 6.5)]
    } else {
        &[(0.0, 1.7), (0.25, 1.45), (0.5, 1.36), (0.75, 2.2), (1.0, 9.0)]
    };
    for pair in points.windows(2) {
        let (r0, f0) = pair[0];
        let (r1, f1) = pair[1];
        if r <= r1 {
            let t = if r1 > r0 { ((r - r0) / (r1 - r0)).clamp(0.0, 1.0) } else { 0.0 };
            return f0 + (f1 - f0) * t;
        }
    }
    points.last().map_or(1.0, |p| p.1)
}

/// The three Butterworth Q values of a 6th-order low-pass.
const SIXTH_ORDER_Q: [f64; 3] = [0.517_638_09, std::f64::consts::FRAC_1_SQRT_2, 1.931_851_65];

/// LFO shape index to the shared waveform; the last two are the noise shapes.
fn lfo_value(shape: usize, cycles: f64) -> f64 {
    match shape {
        0 => wave(Shape::Sine, cycles),
        1 => wave(Shape::Square, cycles),
        2 => wave(Shape::Triangle, cycles),
        3 => wave(Shape::SawUp, cycles),
        4 => wave(Shape::SawDown, cycles),
        5 => wave(Shape::Random, cycles),
        _ => wander(cycles),
    }
}

fn shape_is_noise(shape: usize) -> bool {
    shape >= 5
}

/// One LFO's cycles advanced for a control tick, with its damping filter (a one-pole approach
/// used for the off-decay multiplier and the model blend).
fn approach_tick(value: f64, target: f64, seconds: f64, sample_rate: f64) -> f64 {
    if !target.is_finite() {
        return value;
    }
    let coefficient = time_constant(seconds, sample_rate).powi(CONTROL_FRAMES as i32);
    target + (value - target) * coefficient
}

/// One channel's resonator model state and the smoothed parameters that steer it.
struct ChannelState {
    modal: DrivenModal,
    waveguides: [Waveguide; 2],
    /// Smoothed waveguide configurations (lane 0 open, lane 1 closed), matched to the targets.
    wave_config: [WaveguideConfig; 2],
    /// 6th-order output low-pass plus DC-blocking high-pass that shapes a Pipe's or Tube's
    /// partial amplitudes; the loop itself stays lossless so its harmonics stay exact.
    wave_low: [Biquad; 4],
}

impl ChannelState {
    fn new(sample_rate: f64) -> Self {
        Self {
            modal: DrivenModal::new(),
            waveguides: [
                Waveguide::for_seconds(WAVEGUIDE_MAX_SECONDS, sample_rate),
                Waveguide::for_seconds(WAVEGUIDE_MAX_SECONDS, sample_rate),
            ],
            wave_config: [WaveguideConfig::default(); 2],
            wave_low: [Biquad::default(); 4],
        }
    }
}

pub struct Resona {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    channels: [ChannelState; 2],
    /// Base partial ratios of the current type and aspect ratio; m/n for the rectangular types.
    base_ratios: [f64; MAX_MODAL_MODES],
    mode_m: [u8; MAX_MODAL_MODES],
    mode_n: [u8; MAX_MODAL_MODES],
    active_modes: usize,
    /// Per channel and mode, the normalized excitation/listening weight (with Bright tilt).
    weights: [[f64; MAX_MODAL_MODES]; 2],
    structure_dirty: bool,
    weights_dirty: bool,
    /// 0 = modal bank, 1 = waveguide, smoothly blended when the type changes category.
    model_blend: f64,
    /// Modal bank cleared after a blend to waveguide.
    modal_cleared: bool,
    /// Waveguides cleared after a blend to the modal bank.
    wave_cleared: bool,
    /// LFO free-running phases in cycles (per channel) and the current smoothed pitch.
    lfo_phase: [f64; 2],
    log_freq: [f64; 2],
    log_freq_keep: f64,
    off_decay_multiplier: f64,
    /// Pitch and LFO read at the last control tick, to derive the current pitch target.
    snap_next: bool,
    /// Level and mix smoothers.
    mix: Smoother,
    gain: Smoother,
    bleed: Smoother,
    width: Smoother,
    filter_on: Smoother,
    filter_freq_log2: Smoother,
    filter_width: Smoother,
    /// Band-pass filters (always running; the smoothed Filter switch blends them in).
    high_pass: [Biquad; 2],
    low_pass: [Biquad; 2],
    /// MIDI note tracking.
    held: [bool; 128],
    selected_key: Option<u8>,
    bend: f64,
    gate_closed: bool,
    /// Stereo-linked output limiter (look-ahead; its delay is the reported latency).
    limiter: PeakLimiter,
    readouts: [f32; MAX_READOUTS],
    frame_counter: u64,
}

impl Default for Resona {
    fn default() -> Self {
        Self::new()
    }
}

impl Resona {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// A new device for `sample_rate` at its defaults; fails for a rate it cannot run at.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    fn at(sample_rate: f64) -> Self {
        let sr = sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sr);
        let params = ParamBank::new(&PARAMS);
        let resona = Self {
            sample_rate: sr,
            params,
            channels: [ChannelState::new(sr), ChannelState::new(sr)],
            base_ratios: [1.0; MAX_MODAL_MODES],
            mode_m: [1; MAX_MODAL_MODES],
            mode_n: [1; MAX_MODAL_MODES],
            active_modes: 0,
            weights: [[0.0; MAX_MODAL_MODES]; 2],
            structure_dirty: true,
            weights_dirty: true,
            model_blend: 0.0,
            modal_cleared: false,
            wave_cleared: true,
            lfo_phase: [0.0; 2],
            log_freq: [261.63_f64.log2(); 2],
            log_freq_keep: time_constant(PITCH_SMOOTH_SECONDS, sr).powi(CONTROL_FRAMES as i32),
            off_decay_multiplier: 1.0,
            snap_next: true,
            mix: Smoother::new(0.5, ramp),
            gain: Smoother::new(1.0, ramp),
            bleed: Smoother::new(0.0, ramp),
            width: Smoother::new(1.0, ramp),
            filter_on: Smoother::new(0.0, ramp),
            filter_freq_log2: Smoother::new(1_000.0_f64.log2() as f32, ramp),
            filter_width: Smoother::new(4.0, ramp),
            high_pass: [Biquad::default(); 2],
            low_pass: [Biquad::default(); 2],
            held: [false; 128],
            selected_key: None,
            bend: 0.0,
            gate_closed: false,
            limiter: PeakLimiter::new(sr, LIMITER_LOOKAHEAD_SECONDS, LIMITER_RELEASE_SECONDS, 1.0),
            readouts: [0.0; MAX_READOUTS],
            frame_counter: 0,
        };
        let mut resona = resona;
        resona.reset();
        resona
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    fn kind(&self) -> usize {
        type_index(self.value(param::TYPE))
    }

    /// Rebuilds the partial ratios and mode indices from Type, Quality and Ratio.
    fn rebuild_structure(&mut self) {
        let kind = self.kind();
        let ratio = self.value(param::RATIO).clamp(0.0, 1.0);
        self.base_ratios = [1.0; MAX_MODAL_MODES];
        self.mode_m = [1; MAX_MODAL_MODES];
        self.mode_n = [1; MAX_MODAL_MODES];
        match kind {
            resonator_type::BEAM => {
                for i in 0..MAX_MODAL_MODES {
                    let n = i + 1;
                    self.base_ratios[i] = suhina_dsp::bar::uniform_ratio(n).max(1.0);
                    self.mode_m[i] = n as u8;
                }
            }
            resonator_type::MARIMBA => {
                self.base_ratios = MARIMBA_RATIOS;
                for (i, m) in self.mode_m.iter_mut().enumerate() {
                    *m = (i + 1) as u8;
                }
            }
            resonator_type::STRING => {
                for i in 0..MAX_MODAL_MODES {
                    self.base_ratios[i] = (i + 1) as f64;
                    self.mode_m[i] = (i + 1) as u8;
                }
            }
            resonator_type::MEMBRANE | resonator_type::PLATE => {
                // A rectangle whose long side is 20^ratio times its short side. Modes are
                // m^2 + n^2 / R^2 with m, n >= 1, sorted; a membrane takes the square root and
                // a plate the value itself, both normalized by the lowest mode.
                let sides = 20.0_f64.powf(ratio);
                let inv_r2 = 1.0 / (sides * sides);
                let mut order = [(f64::INFINITY, 0u8, 0u8); MAX_MODAL_MODES];
                for m in 1..=12u8 {
                    for n in 1..=12u8 {
                        let value = f64::from(m) * f64::from(m) + f64::from(n) * f64::from(n) * inv_r2;
                        let at = order.iter().position(|slot| value < slot.0).unwrap_or(MAX_MODAL_MODES);
                        if at < MAX_MODAL_MODES {
                            let mut i = MAX_MODAL_MODES - 1;
                            while i > at {
                                order[i] = order[i - 1];
                                i -= 1;
                            }
                            order[at] = (value, m, n);
                        }
                    }
                }
                let lowest = (1.0 + inv_r2).max(1e-12);
                for (i, slot) in order.iter().enumerate() {
                    let value = slot.0 / lowest;
                    self.base_ratios[i] = if kind == resonator_type::MEMBRANE {
                        value.max(0.0).sqrt().max(1e-6)
                    } else {
                        value.max(1e-6)
                    };
                    self.mode_m[i] = slot.1;
                    self.mode_n[i] = slot.2;
                }
            }
            _ => {
                for i in 0..MAX_MODAL_MODES {
                    let n = i + 1;
                    self.base_ratios[i] = n as f64;
                    self.mode_m[i] = n as u8;
                }
            }
        }
        self.active_modes = quality_modes(quality_index(self.value(param::QUALITY)), kind).min(MAX_MODAL_MODES);
    }

    /// Builds each mode's normalized amplitude weight for both sides from Hit, Pos. L/R,
    /// Brightness, Quality and the object's mode shapes.
    fn rebuild_weights(&mut self) {
        let kind = self.kind();
        let quality = quality_index(self.value(param::QUALITY));
        let hit = self.value(param::HIT).clamp(0.0, 1.0);
        let brightness = self.value(param::BRIGHTNESS).clamp(-1.0, 1.0);
        let positions = [self.value(param::POS_L).clamp(0.0, 1.0), self.value(param::POS_R).clamp(0.0, 1.0)];
        for ch in 0..2 {
            let pos = positions[ch];
            let mut raw = [0.0; MAX_MODAL_MODES];
            let mut sum = 0.0;
            for i in 0..MAX_MODAL_MODES {
                if i >= self.active_modes {
                    continue;
                }
                let spatial = match kind {
                    resonator_type::BEAM | resonator_type::MARIMBA | resonator_type::STRING => {
                        let n = (i + 1) as f64;
                        let x_hit = 0.5 - 0.45 * hit;
                        let x_pos = 0.5 - 0.45 * pos;
                        (std::f64::consts::PI * n * x_hit).sin() * (std::f64::consts::PI * n * x_pos).sin()
                    }
                    resonator_type::MEMBRANE | resonator_type::PLATE => {
                        let m = f64::from(self.mode_m[i]);
                        let n = f64::from(self.mode_n[i]);
                        let x_hit = 0.5 - 0.45 * hit;
                        let y_hit = 0.5 - 0.30 * hit;
                        let x_pos = 0.5 - 0.45 * pos;
                        let y_pos = 0.5 - 0.30 * pos;
                        (std::f64::consts::PI * m * x_hit).sin()
                            * (std::f64::consts::PI * n * y_hit).sin()
                            * (std::f64::consts::PI * m * x_pos).sin()
                            * (std::f64::consts::PI * n * y_pos).sin()
                    }
                    _ => 1.0,
                };
                let softened = if kind != resonator_type::PIPE && kind != resonator_type::TUBE && quality == 1 && i >= 4
                {
                    0.55
                } else {
                    1.0
                };
                raw[i] = spatial * softened;
                sum += raw[i].abs();
            }
            if sum > 1e-12 {
                for (i, weight) in raw.iter().enumerate() {
                    let octaves = ratio_log2(self.base_ratios[i]);
                    let tilt = 10.0_f64.powf(brightness * 6.0 * octaves / 20.0);
                    self.weights[ch][i] = weight / sum * tilt;
                }
            } else {
                self.weights[ch] = [0.0; MAX_MODAL_MODES];
            }
        }
    }

    /// The current base frequency (Hz) before Spread and LFO, from Tune or a held MIDI note.
    fn base_frequency(&self) -> f64 {
        let tune = self.value(param::TUNE).clamp(16.35, 4_186.0);
        if self.value(param::MIDI_FREQUENCY) < 0.5 {
            return tune;
        }
        let transpose = self.value(param::TRANSPOSE);
        let fine = self.value(param::FINE);
        let bend_semitones = self.bend * self.value(param::PITCH_BEND_RANGE);
        if let Some(key) = self.selected_key {
            let semitones = f64::from(key) - 69.0 + transpose + fine / 100.0 + bend_semitones;
            440.0 * 2.0_f64.powf(semitones / 12.0)
        } else {
            tune * 2.0_f64.powf((transpose + fine / 100.0 + bend_semitones) / 12.0)
        }
    }

    /// The pitch modulation in cents for both sides at this control tick; advances the
    /// free-running LFO phases when the clock does not follow the song.
    fn lfo_cents(&mut self, shape: usize, synced: bool, following: bool, beat_at: f64, context_tempo: f64) -> [f64; 2] {
        if self.value(param::LFO_ON) < 0.5 {
            return [0.0; 2];
        }
        let amount = self.value(param::LFO_AMOUNT).clamp(0.0, 1.0);
        let rate = self.value(param::LFO_RATE).clamp(0.01, 10.0);
        let sync_rate = self.value(param::LFO_SYNC_RATE);
        let sync_bars = LFO_SYNC_RATES
            .get(sync_rate.round().clamp(0.0, (LFO_SYNC_RATES.len() - 1) as f64) as usize)
            .map_or(1.0, |entry| entry.1);
        let cycle_beats = (sync_bars * 4.0).max(1e-6);
        let sr = self.sample_rate;
        let tempo = if context_tempo.is_finite() && context_tempo > 0.0 { context_tempo } else { 120.0 };
        let beats_frame = beats_per_frame(tempo, sr);
        let cycle_per_frame_base = if synced { beats_frame / cycle_beats } else { rate / sr };
        let spin = self.value(param::LFO_SPIN).clamp(0.0, 0.5);
        let spin_mode = self.value(param::LFO_MODE).round() >= 0.5;
        let noise = shape_is_noise(shape);
        let right_multiplier = if spin_mode && !synced && !noise { 1.0 + spin } else { 1.0 };
        let offset = if synced { self.value(param::LFO_OFFSET) / 360.0 } else { 0.0 };
        let phase = if noise { 0.0 } else { self.value(param::LFO_PHASE) / 360.0 };
        let left_cycles = if following { beat_at / cycle_beats } else { self.lfo_phase[0] };
        let right_base = if following { left_cycles } else { self.lfo_phase[1] };
        let left_wave = lfo_value(shape, left_cycles + offset);
        let right_wave = lfo_value(shape, right_base + offset + phase);
        let cents = [1_200.0 * amount * left_wave, 1_200.0 * amount * right_wave];
        if !following {
            self.lfo_phase[0] += cycle_per_frame_base * CONTROL_FRAMES as f64;
            self.lfo_phase[1] += cycle_per_frame_base * right_multiplier * CONTROL_FRAMES as f64;
        }
        cents
    }

    /// Runs one control tick at absolute frame `frame`, with `frame_in_block` its offset in the
    /// block whose context is `context`.
    fn control_tick(&mut self, context: &ProcessContext, frame_in_block: usize) {
        let snap = self.snap_next;
        let sr = self.sample_rate;
        if self.structure_dirty {
            self.rebuild_structure();
            self.structure_dirty = false;
            self.weights_dirty = true;
        }
        if self.weights_dirty {
            self.rebuild_weights();
            self.weights_dirty = false;
        }
        let kind = self.kind();
        let wave_kind = is_waveguide(kind);
        let target_blend = if wave_kind { 1.0 } else { 0.0 };
        if snap {
            self.model_blend = target_blend;
        } else {
            self.model_blend = approach_tick(self.model_blend, target_blend, MODEL_BLEND_SECONDS, sr);
        }
        let modal_mix = 1.0 - self.model_blend;
        let wave_mix = self.model_blend;

        // LFO and tuning.
        let tempo = if context.tempo.is_finite() && context.tempo > 0.0 { context.tempo } else { 120.0 };
        let beats_frame = beats_per_frame(tempo, sr);
        let synced = self.value(param::LFO_SYNC) >= 0.5;
        let beat_at =
            if context.beat.is_finite() { context.beat + frame_in_block as f64 * beats_frame } else { f64::NAN };
        let following = synced && context.playing && beat_at.is_finite();
        let shape = self.value(param::LFO_SHAPE).round().clamp(0.0, 6.0) as usize;
        let cents = self.lfo_cents(shape, synced, following, beat_at, tempo);
        let base = self.base_frequency();
        let base_log2 = base.max(1e-3).log2();
        // Panel note readout: nearest key and cents, as on the reference's tuning display.
        let note_float = 69.0 + 12.0 * (base.max(1e-3) / 440.0).log2();
        let nearest = note_float.round().clamp(0.0, 127.0);
        let cents_offset = ((note_float - nearest) * 100.0).round().clamp(-99.0, 99.0);
        if let Some(slot) = self.readouts.get_mut(readout::NOTE) {
            *slot = nearest as f32;
        }
        if let Some(slot) = self.readouts.get_mut(readout::CENTS) {
            *slot = cents_offset as f32;
        }
        let spread = self.value(param::SPREAD).clamp(-1.0, 1.0) * 100.0;
        let targets = [base_log2 + (spread + cents[0]) / 1_200.0, base_log2 + (-spread + cents[1]) / 1_200.0];
        for ch in 0..2 {
            self.log_freq[ch] =
                if snap { targets[ch] } else { targets[ch] + (self.log_freq[ch] - targets[ch]) * self.log_freq_keep };
        }

        // Off Decay damping of a released note.
        let off_target =
            if self.value(param::MIDI_FREQUENCY) >= 0.5 && self.value(param::NOTE_OFF) >= 0.5 && self.gate_closed {
                MAX_OFF_DECAY.powf(self.value(param::OFF_DECAY).clamp(0.0, 1.0))
            } else {
                1.0
            };
        self.off_decay_multiplier = if snap {
            off_target
        } else {
            approach_tick(self.off_decay_multiplier, off_target, OFF_DECAY_SMOOTH_SECONDS, sr)
        };

        // Band-pass filter coefficients from the smoothed Freq and Bdwidth.
        let freq = 2.0_f64.powf(f64::from(self.filter_freq_log2.current()));
        let width = f64::from(self.filter_width.current()).clamp(0.5, 9.0);
        let ratio = 2.0_f64.powf(width / 2.0);
        let high = Coefficients::highpass(sr, (freq / ratio).max(1.0), BUTTERWORTH_Q);
        let low = Coefficients::lowpass(sr, (freq * ratio).min(sr * 0.49), BUTTERWORTH_Q);
        for ch in 0..2 {
            self.high_pass[ch].set(high);
            self.low_pass[ch].set(low);
        }

        // Modal bank targets.
        if modal_mix > 1e-6 || target_blend < 0.5 {
            let inharm = self.value(param::INHARMONICS).clamp(-1.0, 1.0);
            let exponent = (1.0 + inharm * inharm * inharm).max(0.02);
            let material = self.value(param::MATERIAL).clamp(-1.0, 1.0);
            let decay = self.value(param::DECAY).clamp(0.05, 35.0);
            let off = self.off_decay_multiplier.max(0.01);
            for ch in 0..2 {
                let f0 = 2.0_f64.powf(self.log_freq[ch]).clamp(1.0, sr * 0.48);
                let mut modes = [ModalMode::default(); MAX_MODAL_MODES];
                for i in 0..self.active_modes.min(MAX_MODAL_MODES) {
                    let base_ratio = self.base_ratios[i].max(1e-6);
                    let ratio = base_ratio.powf(exponent).max(1e-6);
                    let frequency = f0 * ratio;
                    let octaves = ratio.max(1.0).log2();
                    let t60 = (decay * DECAY_SCALE / damping_multiplier(material, octaves) / off).clamp(0.0005, 60.0);
                    modes[i] = ModalMode::new(sr, frequency, t60, MODAL_INPUT_GAIN * self.weights[ch][i]);
                }
                self.channels[ch].modal.set_targets(&modes);
                if snap {
                    self.channels[ch].modal.reset_and_snap();
                } else {
                    self.channels[ch].modal.smooth(MODAL_COEFFICIENT_STEP);
                }
            }
        }

        // Waveguide targets and smoothed configurations.
        if wave_mix > 1e-6 || target_blend > 0.0 {
            let radius = self.value(param::RADIUS).clamp(0.0, 1.0);
            let opening = self.value(param::OPENING).clamp(0.0, 1.0);
            let decay = self.value(param::DECAY).clamp(0.05, 35.0);
            let off = self.off_decay_multiplier.max(0.01);
            let lane_targets = if kind == resonator_type::PIPE { [opening, 1.0 - opening] } else { [0.0, 1.0] };
            let pipe = kind == resonator_type::PIPE;
            let t60_decay = if pipe { pipe_decay_factor(radius) } else { tube_decay_factor(radius) };
            let t60 = (decay * t60_decay / off).clamp(0.001, 60.0);
            let dispersion_seconds = if pipe {
                0.00072 * (1.0 - (radius / 0.45).min(1.0)).powi(2)
            } else {
                0.000956 * (1.0 - (radius / 0.45).min(1.0)).powi(2)
            };
            let dispersion = allpass_for_delay(dispersion_seconds * sr);
            for ch in 0..2 {
                let f_tune = 2.0_f64.powf(self.log_freq[ch]);
                let extra = end_correction_seconds(kind, radius);
                let f_open = (1.0 / (1.0 / f_tune.max(1e-3) + extra)).clamp(1.0, sr / 8.0);
                let mut targets = [WaveguideConfig::default(); 2];
                for lane in 0..2 {
                    let sign = if lane == 0 { 1.0 } else { -1.0 };
                    let weight = lane_targets[lane];
                    let (f_target, lane_dispersion) = if lane == 0 {
                        (f_open, dispersion)
                    } else if pipe {
                        (f_open * 0.5, 0.0)
                    } else {
                        (f_open, dispersion)
                    };
                    let omega = std::f64::consts::TAU * f_target.max(1.0) / sr;
                    // The loop has only the lossless dispersion all-pass; the output low-pass
                    // below shapes the partial amplitudes without touching the harmonic spacing.
                    let phase = allpass_phase(lane_dispersion, omega);
                    let fundamental_phase = if sign > 0.0 { std::f64::consts::TAU } else { std::f64::consts::PI };
                    let loop_delay = ((fundamental_phase + phase) / omega).clamp(4.0, 1e6);
                    let loop_seconds = loop_delay / sr;
                    let loop_gain = (-1_000.0_f64.ln() * loop_seconds / t60.max(0.0001)).exp().clamp(0.0, 0.999_999);
                    targets[lane] = WaveguideConfig {
                        loop_delay,
                        output_delay: (loop_delay * 0.5).max(2.0),
                        damping: 0.0,
                        filter: [Coefficients::IDENTITY; 4],
                        loop_gain,
                        dispersion: lane_dispersion,
                        sign,
                        input_gain: WAVEGUIDE_INPUT_GAIN * weight,
                        output_gain: WAVEGUIDE_OUTPUT_GAIN,
                    };
                }
                for lane in 0..2 {
                    let target = targets[lane];
                    let current = &mut self.channels[ch].wave_config[lane];
                    if snap {
                        *current = target;
                    } else {
                        // The delay follows the smoothed pitch at once; the other coefficients
                        // glide, so radius, decay and opening moves do not click.
                        let factor = WAVEGUIDE_COEFFICIENT_STEP;
                        current.loop_delay = target.loop_delay;
                        current.output_delay = target.output_delay;
                        current.damping = target.damping;
                        current.filter = target.filter;
                        current.loop_gain += (target.loop_gain - current.loop_gain) * factor;
                        current.dispersion += (target.dispersion - current.dispersion) * factor;
                        current.sign = target.sign;
                        current.input_gain += (target.input_gain - current.input_gain) * factor;
                        current.output_gain = target.output_gain;
                    }
                    self.channels[ch].waveguides[lane].configure(*current);
                }
                // Output shaping: 6th-order Butterworth low-pass against Radius, plus a DC-blocking
                // high-pass. Its corner follows the pitched fundamental so the timbre tracks the
                // Tune, Spread and LFO.
                let ratio_hz = wave_output_cutoff_ratio(kind, radius);
                let corner = (f_open * ratio_hz).clamp(40.0, sr * 0.45);
                let dc_block = (f_open * 0.1).clamp(12.0, 200.0);
                let output_filter = [
                    Coefficients::lowpass(sr, corner, SIXTH_ORDER_Q[0]),
                    Coefficients::lowpass(sr, corner, SIXTH_ORDER_Q[1]),
                    Coefficients::lowpass(sr, corner, SIXTH_ORDER_Q[2]),
                    Coefficients::highpass(sr, dc_block, BUTTERWORTH_Q),
                ];
                for (stage, coefficients) in self.channels[ch].wave_low.iter_mut().zip(output_filter) {
                    stage.set(coefficients);
                }
            }
        }

        // Clear the model that has faded out so a stale tail never returns later.
        if wave_kind && self.model_blend > 0.9999 {
            if !self.modal_cleared {
                for channel in &mut self.channels {
                    channel.modal.reset();
                }
                self.modal_cleared = true;
            }
        } else {
            self.modal_cleared = false;
        }
        if !wave_kind && self.model_blend < 0.0001 {
            if !self.wave_cleared {
                for channel in &mut self.channels {
                    for waveguide in &mut channel.waveguides {
                        waveguide.reset();
                    }
                    channel.wave_low = [Biquad::default(); 4];
                }
                self.wave_cleared = true;
            }
        } else {
            self.wave_cleared = false;
        }

        self.snap_next = false;
    }

    /// Processes the coupled stage of one frame: resonators, width, bleed, filter, gain and dry
    /// path, writing the un-limited result to `frame`.
    #[inline]
    fn process_frame(&mut self, frame: &mut [f32; 2]) {
        let mix = f64::from(self.mix.next_value()).clamp(0.0, 1.0);
        let gain = f64::from(self.gain.next_value()).max(0.0);
        let bleed = f64::from(self.bleed.next_value()).clamp(0.0, 1.0);
        let width = f64::from(self.width.next_value()).clamp(0.0, 1.0);
        let filter_blend = f64::from(self.filter_on.next_value()).clamp(0.0, 1.0);
        let _ = self.filter_freq_log2.next_value();
        let _ = self.filter_width.next_value();
        let dry_gain = (1.0 - mix).max(0.0).sqrt().sqrt();
        let wet_gain = mix.max(0.0).sqrt().sqrt();
        let input = [
            if frame[0].is_finite() { f64::from(frame[0]).clamp(-16.0, 16.0) } else { 0.0 },
            if frame[1].is_finite() { f64::from(frame[1]).clamp(-16.0, 16.0) } else { 0.0 },
        ];
        let kind = self.kind();
        let wave_kind = is_waveguide(kind);
        let blend = self.model_blend.clamp(0.0, 1.0);
        let modal_mix = 1.0 - blend;
        let wave_mix = blend;
        let mut modal_out = [0.0; 2];
        let mut wave_out = [0.0; 2];
        if modal_mix > 1e-6 {
            for ch in 0..2 {
                let x = input[ch] * wet_gain * modal_mix;
                modal_out[ch] = self.channels[ch].modal.process(x) * modal_mix;
            }
        }
        if wave_mix > 1e-6 && (wave_kind || blend > 0.0) {
            for ch in 0..2 {
                let x = input[ch] * wet_gain * wave_mix;
                let lane0 = self.channels[ch].waveguides[0].process(x);
                let lane1 = self.channels[ch].waveguides[1].process(x);
                let mut filtered = lane0 + lane1;
                for stage in &mut self.channels[ch].wave_low {
                    filtered = stage.process(filtered);
                }
                wave_out[ch] = filtered * wave_mix;
            }
        }
        let res = [modal_out[0] + wave_out[0], modal_out[1] + wave_out[1]];
        // M/S width law: left = (1+w)/2 L + (1-w)/2 R, and the mirror.
        let wl = 0.5 * ((1.0 + width) * res[0] + (1.0 - width) * res[1]);
        let wr = 0.5 * ((1.0 - width) * res[0] + (1.0 + width) * res[1]);
        let bleed_gain = if wave_kind { 0.0 } else { bleed };
        let base = [wl + bleed_gain * input[0], wr + bleed_gain * input[1]];
        let filtered = [
            self.low_pass[0].process(self.high_pass[0].process(base[0])),
            self.low_pass[1].process(self.high_pass[1].process(base[1])),
        ];
        let wet = [base[0] + filter_blend * (filtered[0] - base[0]), base[1] + filter_blend * (filtered[1] - base[1])];
        let dry = [input[0] * dry_gain, input[1] * dry_gain];
        let left = wet[0] * gain + dry[0];
        let right = wet[1] * gain + dry[1];
        frame[0] = if left.is_finite() { left as f32 } else { 0.0 };
        frame[1] = if right.is_finite() { right as f32 } else { 0.0 };
    }
}

/// Marker helper returning its input; keeps the LFO helper readable.
fn ratio_log2(ratio: f64) -> f64 {
    if ratio.is_finite() && ratio > 0.0 { ratio.log2() } else { 0.0 }
}

impl Device for Resona {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        let sr = check_sample_rate(sample_rate)?;
        let values: Vec<f64> = (0..param::COUNT).map(|i| self.value(i)).collect();
        let mut fresh = Self::at(sr);
        for (i, value) in values.into_iter().enumerate() {
            fresh.set_param(i, value);
        }
        fresh.reset();
        *self = fresh;
        Ok(())
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.modal.reset();
            for waveguide in &mut channel.waveguides {
                waveguide.reset();
            }
            channel.wave_config = [WaveguideConfig::default(); 2];
            channel.wave_low = [Biquad::default(); 4];
        }
        self.structure_dirty = true;
        self.weights_dirty = true;
        self.model_blend = 0.0;
        self.modal_cleared = false;
        self.wave_cleared = true;
        self.lfo_phase = [0.0; 2];
        self.off_decay_multiplier = 1.0;
        self.log_freq = [261.63_f64.log2(); 2];
        self.snap_next = true;
        self.held = [false; 128];
        self.selected_key = None;
        self.bend = 0.0;
        self.gate_closed = false;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, self.sample_rate);
        let gain = db_to_gain_f64(self.value(param::GAIN).clamp(-15.0, 15.0)) as f32;
        let mix = self.value(param::MIX).clamp(0.0, 1.0) as f32;
        let bleed = self.value(param::BLEED).clamp(0.0, 1.0) as f32;
        let width = self.value(param::WIDTH).clamp(0.0, 1.0) as f32;
        let filter_on = if self.value(param::FILTER_ON) >= 0.5 { 1.0 } else { 0.0 };
        let filter_width = self.value(param::FILTER_WIDTH).clamp(0.5, 9.0) as f32;
        let filter_freq = self.value(param::FILTER_FREQ).max(50.0).log2() as f32;
        let targets: [(&mut Smoother, f32); 6] = [
            (&mut self.mix, mix),
            (&mut self.gain, gain),
            (&mut self.bleed, bleed),
            (&mut self.width, width),
            (&mut self.filter_on, filter_on),
            (&mut self.filter_width, filter_width),
        ];
        for (smoother, target) in targets {
            smoother.set_ramp(ramp);
            smoother.reset(target);
        }
        self.filter_freq_log2.set_ramp(ramp);
        self.filter_freq_log2.reset(filter_freq);
        self.high_pass = [Biquad::default(); 2];
        self.low_pass = [Biquad::default(); 2];
        self.limiter.reset();
        self.readouts = [0.0; MAX_READOUTS];
        for (slot, value) in
            [(readout::LIMITER, 0.0), (readout::NOTE, 60.0), (readout::CENTS, 0.0), (readout::LIVE, 1.0)]
        {
            if let Some(entry) = self.readouts.get_mut(slot) {
                *entry = value;
            }
        }
        self.frame_counter = 0;
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let Some(value) = self.params.set(index, value) else { return };
        match index {
            param::TYPE | param::QUALITY | param::RATIO => {
                self.structure_dirty = true;
                self.weights_dirty = true;
            }
            param::HIT | param::POS_L | param::POS_R | param::BRIGHTNESS => self.weights_dirty = true,
            param::INHARMONICS => {}
            param::GAIN => self.gain.set_target(db_to_gain_f64(value) as f32),
            param::BLEED => self.bleed.set_target(value as f32),
            param::MIX => self.mix.set_target(value as f32),
            param::WIDTH => self.width.set_target(value as f32),
            param::FILTER_ON => self.filter_on.set_target(if value >= 0.5 { 1.0 } else { 0.0 }),
            param::FILTER_FREQ => self.filter_freq_log2.set_target(value.max(50.0).log2() as f32),
            param::FILTER_WIDTH => self.filter_width.set_target(value as f32),
            // Switching Note Off off lets a closed gate open again.
            param::NOTE_OFF | param::OFF_DECAY => {
                if value < 0.5 && index == param::NOTE_OFF {
                    self.gate_closed = false;
                }
            }
            // When MIDI note tracking is switched on, a currently held note's gate opens if
            // one is selected; the control tick reads the parameters each block.
            param::MIDI_FREQUENCY => {}
            _ => {}
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn event(&mut self, event: NoteEvent) {
        match event {
            NoteEvent::On { key, velocity } => {
                if velocity <= 0.0 {
                    self.event(NoteEvent::Off { key, velocity: 0.0 });
                    return;
                }
                let key = usize::from(key.min(127));
                self.held[key] = true;
                let low = self.params.get(param::MIDI_MODE).round() >= 0.5;
                if low {
                    if let Some(lowest) = self.held.iter().position(|&on| on) {
                        self.selected_key = u8::try_from(lowest).ok();
                    }
                } else {
                    self.selected_key = u8::try_from(key).ok();
                }
                if let Some(selected) = self.selected_key {
                    self.gate_closed = !self.held.get(usize::from(selected)).copied().unwrap_or(false);
                }
            }
            NoteEvent::Off { key, .. } => {
                let key = usize::from(key.min(127));
                self.held[key] = false;
                let low = self.params.get(param::MIDI_MODE).round() >= 0.5;
                if self.selected_key == u8::try_from(key).ok() {
                    if low && let Some(lowest) = self.held.iter().position(|&on| on) {
                        self.selected_key = u8::try_from(lowest).ok();
                    }
                    let held = self
                        .selected_key
                        .and_then(|selected| self.held.get(usize::from(selected)).copied())
                        .unwrap_or(false);
                    if self.value(param::NOTE_OFF) >= 0.5 {
                        self.gate_closed = !held;
                    }
                }
            }
            NoteEvent::PitchBend(value) => {
                self.bend = if value.is_finite() { f64::from(value).clamp(-1.0, 1.0) } else { 0.0 };
            }
            NoteEvent::AllNotesOff => {
                self.held = [false; 128];
                if self.value(param::NOTE_OFF) >= 0.5 {
                    self.gate_closed = self.selected_key.is_some();
                }
            }
            _ => {}
        }
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        for (frame_in_block, frame) in buffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            if self.frame_counter.is_multiple_of(CONTROL_FRAMES) {
                self.control_tick(context, frame_in_block);
            }
            self.process_frame(frame);
            self.frame_counter = self.frame_counter.wrapping_add(1);
        }
        self.limiter.process(buffer);
        self.readouts[readout::LIMITER] = self.limiter.gain_reduction_db() as f32;
    }

    fn readouts(&self) -> Option<[f32; MAX_READOUTS]> {
        Some(self.readouts)
    }

    fn latency(&self) -> u32 {
        self.limiter.latency()
    }

    fn build_key(&self) -> u64 {
        0
    }
}
