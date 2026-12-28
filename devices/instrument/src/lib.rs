// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Public native Instrument runtime, shared by stock and export adapters. The struck-modal
//! model is experimental revision 1; accepted modal profiles use revision 2; revision 3 keeps
//! revision 1's struck body and adds two struck-bar bodies; fitted model sets (recordings fused
//! in parameter space, with attacks) use revision 4. Sample playback uses the existing SDK
//! runtime.

use std::sync::Arc;
use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, NoteEvent, ParamBank, ParamInfo, ProcessContext, Role,
    SampleSource, Scale, Unit, check_sample_rate,
};
use suhina_device_sdk::sample_continuation::ContinuationControls;
use suhina_device_sdk::sample_instrument::{self, Sampler};
use suhina_dsp::continuation::Continuation;
use suhina_dsp::grain_hold::GrainHold;
use suhina_dsp::{
    Smoother,
    bar::StruckBar,
    envelope::{LinearEnvelope, LinearEnvelopeSettings},
    modal::{
        ModalBank, Mode,
        glide::{Glide, MAX_GLIDE_CENTS},
        model::{
            Controls, MAX_VOICE_SINES, MODEL_MAGIC, MODEL_REVISION as SET_MODEL_REVISION, ModelSet, Voice as SetVoice,
        },
        profile::{ModalProfile, PROFILE_MODEL_REVISION},
        sustain::{CONTROL, Performer},
        tail::TailPlayer,
    },
};

pub mod bars;
pub mod panel;

use bars::Profile;

/// Model revision a new Instrument stores in project parameter state. Revision 1 is read as
/// revision 3, whose Struck body is revision 1's renderer; revisions 2 and 4 render an accepted
/// profile or fitted set and ignore Body; unknown revisions stay silent.
pub const MODEL_REVISION: u16 = 3;
/// The original struck-modal revision, still accepted and read as [`MODEL_REVISION`].
pub const ORIGINAL_MODEL_REVISION: u16 = 1;
pub const MAX_VOICES: usize = 16;
pub const MAX_MODES: usize = 16;

pub mod param {
    pub const SOURCE: usize = 0;
    pub const REVISION: usize = 1;
    pub const QUALITY: usize = 2;
    pub const DECAY: usize = 3;
    pub const BRIGHTNESS: usize = 4;
    pub const STRUCTURE: usize = 5;
    pub const STRIKE: usize = 6;
    pub const RELEASE: usize = 7;
    pub const BLEND: usize = 8;
    pub const GAIN: usize = 9;
    pub const ROOT: usize = 10;
    pub const KEY_LOW: usize = 11;
    pub const KEY_HIGH: usize = 12;
    pub const START: usize = 13;
    pub const END: usize = 14;
    pub const LOOP_START: usize = 15;
    pub const LOOP_END: usize = 16;
    pub const PLAYBACK: usize = 17;
    pub const ATTACK: usize = 18;
    pub const SUSTAIN: usize = 19;
    pub const VELOCITY_LOW: usize = 20;
    pub const VELOCITY_HIGH: usize = 21;
    /// Amplitude envelope decay, shared by the Sample layer and fitted models.
    pub const ENVELOPE_DECAY: usize = 22;
    pub const MORPH: usize = 23;
    pub const VELOCITY_BRIGHTNESS: usize = 24;
    pub const DAMPER_NOISE: usize = 25;
    pub const PEDAL_RESONANCE: usize = 26;
    pub const SOFT_PEDAL: usize = 27;
    pub const MODEL_TUNE: usize = 28;
    /// Legato notes glide from the held note's pitch, over Glide time.
    pub const GLIDE: usize = 29;
    pub const GLIDE_TIME: usize = 30;
    /// Continue playback: the side's scale, the vibrato's depth (a factor) and rate (Hz, 0 for
    /// the recorded), and the morph toward the second continuation.
    pub const WIDTH: usize = 31;
    pub const VIBRATO_DEPTH: usize = 32;
    pub const VIBRATO_RATE: usize = 33;
    pub const CONTINUATION_MORPH: usize = 34;
    pub const BODY: usize = 35;
    pub const HARDNESS: usize = 36;
    pub const MALLET_MODEL: usize = 37;
    pub const RESONATOR: usize = 38;
    pub const STEREO_WIDTH: usize = 39;
    pub const TUNING: usize = 40;
    pub const RING: usize = 41;
    pub const TORSION: usize = 42;
    pub const MALLET_WEIGHT: usize = 43;
    pub const HOLD_STYLE: usize = 44;
    pub const COUNT: usize = 45;
}

const fn control(id: &'static str, name: &'static str, range: (f64, f64), default: f64, unit: Unit) -> ParamInfo {
    ParamInfo::continuous(id, name, range, default, unit, Scale::Linear)
}

pub static PARAMS: [ParamInfo; param::COUNT] = [
    ParamInfo::choice("source", "Source", &["Modal", "Sample", "Hybrid"], 0),
    ParamInfo::integer("model_revision", "Experimental model revision", (1, 65535), 1, Unit::None),
    ParamInfo::choice("quality", "Modes per voice", &["8", "16"], 1),
    ParamInfo::continuous("body_decay", "Body decay", (0.05, 20.0), 2.0, Unit::Seconds, Scale::Logarithmic),
    control("brightness", "Brightness", (0.0, 1.0), 0.5, Unit::Percent),
    control("structure", "Structure", (0.0, 0.05), 0.002, Unit::None),
    control("strike", "Strike position", (0.02, 0.98), 0.25, Unit::Percent),
    control("release", "Release", (0.005, 10.0), 0.25, Unit::Seconds),
    control("blend", "Hybrid sample blend", (0.0, 1.0), 0.5, Unit::Percent),
    control("gain", "Gain", (-60.0, 12.0), -6.0, Unit::Decibels),
    ParamInfo::integer("root", "Sample root key", (0, 127), 60, Unit::Key),
    ParamInfo::integer("key_low", "Lowest key", (0, 127), 0, Unit::Key),
    ParamInfo::integer("key_high", "Highest key", (0, 127), 127, Unit::Key),
    control("start", "Sample start", (0.0, 1.0), 0.0, Unit::Percent),
    control("end", "Sample end", (0.0, 1.0), 1.0, Unit::Percent),
    control("loop_start", "Loop start", (0.0, 1.0), 0.0, Unit::Percent),
    control("loop_end", "Loop end", (0.0, 1.0), 1.0, Unit::Percent),
    ParamInfo::choice("playback", "Sample playback", &["Gate", "One shot", "Loop", "Sustain", "Continue"], 0),
    control("attack", "Attack", (0.0, 10.0), 0.005, Unit::Seconds),
    control("sustain", "Sustain", (0.0, 1.0), 1.0, Unit::Percent),
    control("velocity_low", "Lowest velocity", (0.0, 1.0), 0.0, Unit::Percent),
    control("velocity_high", "Highest velocity", (0.0, 1.0), 1.0, Unit::Percent),
    control("decay", "Decay", (0.0, 10.0), 0.2, Unit::Seconds),
    control("morph", "Source morph", (0.0, 1.0), 0.5, Unit::Percent),
    control("velocity_brightness", "Velocity to brightness", (0.0, 1.0), 0.35, Unit::Percent),
    control("damper_noise", "Damper noise", (0.0, 1.0), 0.2, Unit::Percent),
    control("pedal_resonance", "Pedal resonance", (0.0, 1.0), 0.3, Unit::Percent),
    ParamInfo::toggle("soft_pedal", "Soft pedal", false),
    control("model_tune", "Model tune", (-24.0, 24.0), 0.0, Unit::Semitones),
    ParamInfo::toggle("glide", "Legato glide", false),
    control("glide_time", "Glide time", (0.01, 2.0), 0.15, Unit::Seconds),
    control("width", "Width", (0.0, 2.0), 1.0, Unit::Percent),
    control("vibrato_depth", "Vibrato depth", (0.0, 4.0), 1.0, Unit::None),
    control("vibrato_rate", "Vibrato rate", (0.0, 10.0), 0.0, Unit::Hertz),
    control("continuation_morph", "Hold morph", (0.0, 1.0), 0.0, Unit::Percent),
    ParamInfo::choice(
        "body",
        "Body",
        &["Struck", "Marimba bar", "Vibraphone bar", "Xylophone bar", "Glockenspiel bar", "Kalimba tine"],
        0,
    ),
    control("mallet_hardness", "Mallet hardness", (0.0, 1.0), 0.5, Unit::Percent),
    ParamInfo::choice("mallet_model", "Mallet model", &["Contact", "Pulse"], 0),
    control("resonator", "Resonator", (0.0, 1.0), 1.0, Unit::Percent),
    control("stereo_width", "Stereo width", (0.0, 1.0), 0.5, Unit::Percent),
    control("tuning", "Tuning", (0.0, 1.0), 1.0, Unit::Percent),
    control("ring", "Ring", (0.0, 1.0), 0.5, Unit::Percent),
    control("torsion", "Torsion", (0.0, 1.0), 0.5, Unit::Percent),
    control("mallet_weight", "Mallet weight", (0.0, 1.0), 0.5, Unit::Percent),
    ParamInfo::choice("hold_style", "Hold style", &["Model", "Recording"], 0),
];

pub static INFO: DeviceInfo = DeviceInfo::new("instrument", "Instrument (experimental)", Role::Instrument, &PARAMS);

/// What a voice sounds: revision 1's struck bank, a struck bar, or revision 4's fused fitted
/// sines with their phases. Voices live inline in a fixed array, so the size of the largest
/// variant is the bounded per-voice storage; boxing one would allocate on the audio thread
/// whenever a voice changes body.
#[derive(Clone, Copy)]
#[allow(
    clippy::large_enum_variant,
    reason = "fixed-capacity voice storage; boxing would allocate in the audio callback"
)]
enum Body {
    Struck(ModalBank<MAX_MODES>),
    Bar(StruckBar<MAX_MODES>),
    Fitted(ModalBank<MAX_VOICE_SINES>),
}

impl Body {
    fn is_active(&self) -> bool {
        match self {
            Self::Struck(bank) => bank.is_active(),
            Self::Bar(bar) => bar.is_active(),
            Self::Fitted(bank) => bank.is_active(),
        }
    }

    fn next_sample(&mut self) -> f32 {
        match self {
            Self::Struck(bank) => bank.next_sample(),
            Self::Bar(bar) => bar.next_sample(),
            Self::Fitted(bank) => bank.next_sample(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Struck(bank) => bank.reset(),
            Self::Bar(bar) => bar.reset(),
            Self::Fitted(bank) => bank.reset(),
        }
    }

    fn transpose(&mut self, sample_rate: f64, semitones: f64) {
        match self {
            Self::Struck(bank) => bank.transpose(sample_rate, semitones),
            Self::Bar(bar) => bar.transpose(semitones),
            Self::Fitted(bank) => bank.transpose(sample_rate, semitones),
        }
    }

    /// The amplitudes of the body's first [`LIVE_MODES`] modes (docs/spec/instrument.md › Live
    /// values for the panel): a bar's lowest bending modes come first.
    fn levels(&self) -> [f64; LIVE_MODES] {
        std::array::from_fn(|n| match self {
            Self::Struck(bank) => bank.level(n),
            Self::Bar(bar) => bar.mode_level(n),
            Self::Fitted(bank) => bank.level(n),
        })
    }
}

/// How many modes' energies the panel reads (`#r0` to `#r4`).
const LIVE_MODES: usize = 5;
/// The longest time since a note-on the panel is told (`#r5`), in seconds.
const SINCE_CAP: f64 = 60.0;

#[derive(Clone, Copy)]
struct Voice {
    body: Body,
    /// The bar profile this voice sounds; `None` for Struck.
    profile: Option<Profile>,
    /// Revision 4: (recording, read position, step) of the attack still playing.
    attack: Option<(usize, f64, f64)>,
    attack_gain: f32,
    /// Revision 4: the held layer (vibrato, per-partial onsets, noise) playing on the fitted body.
    layer: Performer,
    /// Revision 4: the recording's decaying noise tail, fitted channel and other channel.
    tail: TailPlayer,
    /// Revision 4: the recording's glide into the note, the samples since the note-on, and the
    /// glide's current offset in semitones and as a frequency ratio (for the attack's reading).
    glide: Glide,
    glide_at: u32,
    glide_semitones: f64,
    glide_ratio: f64,
    /// Revision 4: the amplitude envelope's attack, decay and sustain; its release is the damper.
    envelope: LinearEnvelope,
    fitted_voice: bool,
    damped: bool,
    damper: Option<Damper>,
    key: u8,
    held: bool,
    serial: u64,
    amplitude: f32,
    gate: Smoother,
    /// Revision 4: the channel the fitted sines and the attack play in (0 left, 1 right); the
    /// other channel plays them with the recording's stereo weights.
    reference: u8,
    last_output: [f32; 2],
    stolen_tail: [f32; 2],
    stolen_fade: Smoother,
    /// Left and right gains: a bar's place in the row, unity for every other body.
    pan: (f32, f32),
    /// The largest sum of the first modes' amplitudes since the last strike, the panel's scale.
    level_reference: f64,
    /// The last strike's velocity, for the panel's energies.
    strike_velocity: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            body: Body::Struck(ModalBank::default()),
            profile: None,
            attack: None,
            attack_gain: 1.0,
            layer: Performer::default(),
            tail: TailPlayer::default(),
            glide: Glide::NONE,
            glide_at: 0,
            glide_semitones: 0.0,
            glide_ratio: 1.0,
            envelope: LinearEnvelope::default(),
            fitted_voice: false,
            damped: false,
            damper: None,
            key: 0,
            held: false,
            serial: 0,
            amplitude: 0.0,
            gate: Smoother::new(0.0, 1),
            reference: 0,
            last_output: [0.0; 2],
            stolen_tail: [0.0; 2],
            stolen_fade: Smoother::new(0.0, 1),
            pan: (1.0, 1.0),
            level_reference: 0.0,
            strike_velocity: 0.0,
        }
    }
}

/// The complete public core. Construction, preparation and sample loading run off the audio
/// thread. Device rendering/events/reset use fixed storage and delegate sample voices to the SDK.
pub struct Instrument {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    sampler: Sampler,
    sample_silent: bool,
    /// On the heap, allocated once at construction: sixteen voices are about 240 KB, which a
    /// debug build copying the Instrument through its constructors would put on the stack
    /// several times over (a plug-in scanner's 1 MB stack overflowed).
    voices: Box<[Voice]>,
    serial: u64,
    pedal: bool,
    bend_semitones: f64,
    gain: Smoother,
    sample_mix: Smoother,
    modal_mix: Smoother,
    profile: Option<ModalProfile>,
    /// The soft pedal (controller 67) is down.
    soft_pedal: bool,
    /// Revision 4. Prepared off the audio thread; the callback only reads it.
    set: Option<Arc<ModelSet>>,
    /// Scratch for a revision-4 note-on: no allocation in the callback.
    set_voice: SetVoice,
    invalid_profile: bool,
    /// The panel's live values (docs/spec/instrument.md › Live values for the panel): the first
    /// modes' energies, the seconds since the last note-on and its velocity.
    live: [f32; LIVE_MODES],
    since_strike: f64,
    last_velocity: f32,
}

impl Default for Instrument {
    fn default() -> Self {
        Self::new()
    }
}

impl Instrument {
    pub fn new() -> Self {
        Self::at_rate(DEFAULT_SAMPLE_RATE, Sampler::new())
    }

    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        let sample_rate = check_sample_rate(sample_rate)?;
        Ok(Self::at_rate(sample_rate, Sampler::with_rate(sample_rate)?))
    }

    fn at_rate(sample_rate: f64, sampler: Sampler) -> Self {
        let ramp = Smoother::ramp_frames(0.01, sample_rate);
        let mut core = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            sampler,
            sample_silent: true,
            voices: vec![Voice::default(); MAX_VOICES].into_boxed_slice(),
            serial: 0,
            pedal: false,
            bend_semitones: 0.0,
            gain: Smoother::new(0.0, ramp),
            sample_mix: Smoother::new(0.0, ramp),
            modal_mix: Smoother::new(1.0, ramp),
            profile: None,
            soft_pedal: false,
            set: None,
            set_voice: SetVoice::default(),
            invalid_profile: false,
            live: [0.0; LIVE_MODES],
            since_strike: SINCE_CAP,
            last_velocity: 0.0,
        };
        core.set_sample_parameter("poly", MAX_VOICES as f64);
        for (index, info) in PARAMS.iter().enumerate() {
            core.set_param(index, info.default);
        }
        core.reset();
        core
    }

    /// What a continuing note follows: Continue playback on, and its controls.
    fn continuation_controls(&self) -> ContinuationControls {
        ContinuationControls {
            enabled: self.params.get(param::PLAYBACK) == 4.0,
            width: self.params.get(param::WIDTH),
            depth: self.params.get(param::VIBRATO_DEPTH),
            rate: self.params.get(param::VIBRATO_RATE),
            morph: self.params.get(param::CONTINUATION_MORPH),
            recording: self.params.get(param::HOLD_STYLE) == 1.0,
        }
    }

    fn set_sample_parameter(&mut self, id: &str, value: f64) {
        if let Some(index) = sample_instrument::PARAMS.iter().position(|info| info.id == id) {
            self.sampler.set_param(index, value);
        }
    }

    fn mix_targets(&self) -> (f32, f32) {
        match self.params.get(param::SOURCE) as u8 {
            1 => (1.0, 0.0),
            2 => {
                let sample = self.params.get(param::BLEND) as f32;
                (sample, 1.0 - sample)
            }
            _ => (0.0, 1.0),
        }
    }

    /// Whether the persisted model revision is supported. Unsupported modal bodies remain
    /// silent instead of silently changing their sound; sample playback remains available.
    pub fn model_supported(&self) -> bool {
        if self.invalid_profile {
            return false;
        }
        match self.params.get(param::REVISION) as u16 {
            ORIGINAL_MODEL_REVISION | MODEL_REVISION => self.profile.is_none() && self.set.is_none(),
            PROFILE_MODEL_REVISION => self.profile.is_some(),
            SET_MODEL_REVISION => self.set.is_some(),
            _ => false,
        }
    }

    /// Adopt validated modes off the audio thread. Preparation and reset retain this profile.
    pub fn set_modal_profile(&mut self, profile: ModalProfile) {
        self.profile = Some(profile);
        self.set = None;
        self.invalid_profile = false;
        let _ = self.params.set(param::REVISION, f64::from(PROFILE_MODEL_REVISION));
        self.reset();
    }

    pub fn modal_profile(&self) -> Option<&ModalProfile> {
        self.profile.as_ref()
    }

    /// Adopt a fitted model set off the audio thread (revision 4); any profile is cleared.
    pub fn set_model_set(&mut self, set: ModelSet) {
        self.set = Some(Arc::new(set));
        self.profile = None;
        self.invalid_profile = false;
        let _ = self.params.set(param::REVISION, f64::from(SET_MODEL_REVISION));
        self.reset();
    }

    pub fn model_set(&self) -> Option<&ModelSet> {
        self.set.as_deref()
    }

    /// Release `key` (or every key): a struck voice fades over Release; a fitted voice's damper
    /// lands; a bar that damps on release, or every bar when `all`, is damped to Release.
    fn release(&mut self, key: Option<u8>, all: bool) {
        let release = self.params.get(param::RELEASE);
        let noise = self.params.get(param::DAMPER_NOISE);
        let frames = Smoother::ramp_frames(release, self.sample_rate);
        for voice in &mut self.voices {
            if key.is_none_or(|key| key == voice.key) {
                voice.held = false;
                if !self.pedal {
                    voice.damp(self.sample_rate, frames, release, noise, all);
                }
            }
        }
    }

    /// Semitones every modal voice is moved by: the pitch wheel's bend plus Model tune.
    fn modal_shift(&self) -> f64 {
        self.bend_semitones + self.params.get(param::MODEL_TUNE)
    }

    /// Moves the sounding modal voices to the current bend and Model tune, keeping their phase.
    fn retune(&mut self) {
        let shift = self.modal_shift();
        for voice in &mut self.voices {
            if voice.body.is_active() {
                if matches!(voice.body, Body::Fitted(_)) {
                    voice.tune_fitted(self.sample_rate, shift);
                } else {
                    voice.body.transpose(self.sample_rate, shift);
                }
            }
        }
    }

    fn strike(&mut self, key: u8, velocity: f32) {
        if !self.model_supported() {
            return;
        }
        let before = self.serial;
        if self.set.is_some() {
            self.strike_fitted(key, velocity);
        } else {
            // An accepted profile (revision 2) or fitted set is rendered whatever Body says.
            match Profile::from_body(self.params.get(param::BODY)).filter(|_| self.profile.is_none()) {
                Some(profile) => self.strike_bar(profile, key, velocity),
                None => self.strike_struck(key, velocity),
            }
        }
        // The struck voice is the one with the newest serial: its panel scale starts again.
        if self.serial != before {
            let serial = self.serial;
            if let Some(voice) = self.voices.iter_mut().find(|voice| voice.serial == serial) {
                voice.level_reference = 0.0;
                voice.strike_velocity = velocity;
            }
            self.since_strike = 0.0;
            self.last_velocity = velocity;
        }
    }

    /// The panel's live values after a block of `frames`: each of the first modes' energy is
    /// its amplitude over the voice's largest sum since its strike, times that strike's
    /// velocity, the largest over the sounding voices; zero while no modal layer sounds.
    fn update_live(&mut self, frames: usize) {
        self.since_strike = (self.since_strike + frames as f64 / self.sample_rate).min(SINCE_CAP);
        let mut live = [0.0_f32; LIVE_MODES];
        if self.modal_mix.current() > 0.0 {
            for voice in self.voices.iter_mut().filter(|voice| voice.body.is_active()) {
                let levels = voice.body.levels();
                let sum: f64 = levels.iter().sum();
                if sum.is_finite() {
                    voice.level_reference = voice.level_reference.max(sum);
                }
                if voice.level_reference <= 0.0 {
                    continue;
                }
                for (energy, level) in live.iter_mut().zip(levels) {
                    let value = (level / voice.level_reference) as f32 * voice.strike_velocity;
                    if value.is_finite() {
                        *energy = energy.max(value.clamp(0.0, 1.0));
                    }
                }
            }
        }
        self.live = live;
    }

    /// Revision 4: the set fuses its recordings for this key and velocity.
    fn strike_fitted(&mut self, key: u8, velocity: f32) {
        let Some(set) = self.set.as_deref() else {
            return;
        };
        let controls = Controls {
            decay: self.params.get(param::DECAY),
            brightness: self.params.get(param::BRIGHTNESS),
            structure: self.params.get(param::STRUCTURE),
            strike: self.params.get(param::STRIKE),
            sines: if self.params.get(param::QUALITY) < 0.5 { MAX_VOICE_SINES / 2 } else { MAX_VOICE_SINES },
            morph: self.params.get(param::MORPH),
            velocity_brightness: self.params.get(param::VELOCITY_BRIGHTNESS),
            pedal_resonance: if self.pedal { self.params.get(param::PEDAL_RESONANCE) } else { 0.0 },
            // Controller 67 or the switch: either holds the soft pedal down.
            soft: self.soft_pedal || self.params.get(param::SOFT_PEDAL) >= 0.5,
        };
        set.voice(key, velocity, &controls, self.sample_rate, &mut self.set_voice);
        // Legato with Glide on: the newest key still held, a fitted note sounding, and where its
        // pitch is now.
        let legato_from = (self.params.get(param::GLIDE) >= 0.5)
            .then(|| {
                self.voices
                    .iter()
                    .filter(|v| {
                        v.held
                            && v.fitted_voice
                            && matches!(v.body, Body::Fitted(_))
                            && v.body.is_active()
                            && v.key != key
                    })
                    .max_by_key(|v| v.serial)
                    .map(|v| f64::from(v.key) + v.glide_semitones)
            })
            .flatten();
        let glide_time = self.params.get(param::GLIDE_TIME);
        let slot = self.free_or_oldest();
        self.serial = self.serial.saturating_add(1);
        let shift = self.modal_shift();
        let Some(voice) = slot.and_then(|index| self.voices.get_mut(index)) else {
            return;
        };
        voice.start_steal_fade(self.sample_rate);
        let count = self.set_voice.count;
        let mut fitted = ModalBank::default();
        fitted.strike_phased_exact(
            self.sample_rate,
            self.set_voice.modes.get(..count).unwrap_or(&[]),
            self.set_voice.phases.get(..count).unwrap_or(&[]),
        );
        fitted.set_other(self.set_voice.other.get(..count).unwrap_or(&[]));
        // Played legato, the note glides from the held note's pitch with the shape of the
        // recorded glide; otherwise it starts on its pitch.
        voice.stop_glide();
        voice.glide = legato_glide(&self.set_voice.glide, legato_from.map(|from| from - f64::from(key)), glide_time);
        voice.glide_semitones = voice.glide.cents_at(0.0) / 100.0;
        voice.glide_ratio = 2.0_f64.powf(voice.glide_semitones / 12.0);
        fitted.transpose(self.sample_rate, shift + voice.glide_semitones);
        voice.body = Body::Fitted(fitted);
        voice.reference = self.set_voice.reference;
        voice.pan = (1.0, 1.0);
        voice.profile = None;
        voice.attack = self.set_voice.attack.map(|(recording, step)| (recording, 0.0, step));
        voice.attack_gain = self.set_voice.attack_gain as f32;
        // Seeded by the note's serial and key, so a render repeats exactly.
        let seed = (self.serial as u32).wrapping_mul(0x0100_0193) ^ u32::from(key);
        voice.layer.start(&self.set_voice.held, self.sample_rate, shift + voice.glide_semitones, seed);
        // The tail comes in over the attack's second half, as the attack fades out.
        let fade = match (self.set_voice.attack, self.set.as_deref()) {
            (Some((recording, step)), Some(set)) if step > 0.0 => {
                let end = (set.attack(recording).len() as f64 / step) as usize;
                (end / 2, end)
            }
            _ => (0, 0),
        };
        voice.tail.start(
            &self.set_voice.tail,
            self.set_voice.tail_decay_scale,
            self.sample_rate,
            fade,
            self.set_voice.tail_stereo,
            seed ^ 0x5bd1_e995,
        );
        voice.envelope.start();
        voice.fitted_voice = true;
        voice.damped = false;
        voice.damper = None;
        voice.amplitude = (f64::from(velocity) * self.set_voice.level) as f32;
        // The attack reproduces the recorded onset; only a click guard remains.
        voice.gate = Smoother::new(0.0, Smoother::ramp_frames(0.00025, self.sample_rate));
        voice.key = key;
        voice.held = true;
        voice.serial = self.serial;
        voice.gate.set_target(1.0);
    }

    /// One body per bar: a ringing bar of this key and profile is struck again.
    fn strike_bar(&mut self, profile: Profile, key: u8, velocity: f32) {
        let count = if self.params.get(param::QUALITY) < 0.5 { 8 } else { MAX_MODES };
        let modes: [_; MAX_MODES] = profile.modes(
            key,
            count,
            self.params.get(param::DECAY),
            self.params.get(param::BRIGHTNESS),
            self.params.get(param::STRIKE),
            bars::Shaping {
                tuning: self.params.get(param::TUNING),
                ring: self.params.get(param::RING),
                torsion: self.params.get(param::TORSION),
            },
        );
        let excitation = profile.excitation(self.params.get(param::MALLET_MODEL));
        let hardness = bars::graded_hardness(key, self.params.get(param::HARDNESS)) + profile.added_hardness();
        let mallet = bars::mallet(hardness.min(1.0), self.params.get(param::MALLET_WEIGHT));
        let same = self
            .voices
            .iter()
            .position(|voice| voice.key == key && voice.profile == Some(profile) && voice.body.is_active());
        let slot = same.or_else(|| self.free_or_oldest());
        self.serial = self.serial.saturating_add(1);
        let shift = self.modal_shift();
        let Some(voice) = slot.and_then(|index| self.voices.get_mut(index)) else {
            return;
        };
        if same.is_none() {
            voice.start_steal_fade(self.sample_rate);
            voice.body = Body::Bar(StruckBar::default());
            voice.layer = Performer::default();
            voice.stop_glide();
            voice.tail.reset();
            voice.reference = 0;
            voice.pan = bar_pan(key, self.params.get(param::STEREO_WIDTH));
        }
        if let Body::Bar(bar) = &mut voice.body {
            bar.set_modes(self.sample_rate, &modes);
            bar.set_tube(profile.tube(self.params.get(param::RESONATOR), key));
            bar.transpose(shift);
            bar.set_mallet_noise(profile.noise_gain(key));
            bar.strike(excitation, mallet, bars::MAX_SPEED * f64::from(velocity));
        }
        voice.profile = Some(profile);
        voice.attack = None;
        voice.fitted_voice = false;
        voice.damper = None;
        voice.key = key;
        voice.held = true;
        voice.serial = self.serial;
        voice.amplitude = 1.0;
        voice.gate = Smoother::new(1.0, 1);
    }

    fn free_or_oldest(&self) -> Option<usize> {
        self.voices
            .iter()
            .position(|voice| !voice.sounding())
            .or_else(|| self.voices.iter().enumerate().min_by_key(|(_, voice)| voice.serial).map(|(index, _)| index))
    }

    /// Revision 1's struck body, unchanged, or an accepted profile's modes.
    fn strike_struck(&mut self, key: u8, velocity: f32) {
        let shift = self.modal_shift();
        let mut modes = [Mode { frequency_hz: 0.0, decay_seconds: 0.0, amplitude: 0.0 }; MAX_MODES];
        let fundamental = 440.0 * 2.0_f64.powf((f64::from(key) - 69.0) / 12.0);
        let structure = self.params.get(param::STRUCTURE);
        let count = if self.params.get(param::QUALITY) < 0.5 { 8 } else { MAX_MODES };
        if self.profile.is_none() {
            for (index, mode) in modes.iter_mut().take(count).enumerate() {
                let harmonic = (index + 1) as f64;
                mode.frequency_hz =
                    fundamental * harmonic * ((1.0 + structure * harmonic * harmonic) / (1.0 + structure)).sqrt();
                mode.decay_seconds = self.params.get(param::DECAY) / (1.0 + 0.12 * (harmonic - 1.0));
                mode.amplitude = (std::f64::consts::PI * harmonic * self.params.get(param::STRIKE)).sin()
                    / harmonic.powf(2.0 - 1.5 * self.params.get(param::BRIGHTNESS));
            }
        }
        if let Some(profile) = self.profile.as_ref() {
            modes.fill(Mode { frequency_hz: 0.0, decay_seconds: 0.0, amplitude: 0.0 });
            let reference =
                profile.reference_hz() * 2.0_f64.powf((f64::from(key) - f64::from(profile.reference_key())) / 12.0);
            let mut magnitude_sum = 0.0;
            for (index, (mode, fitted)) in modes.iter_mut().take(count).zip(profile.modes()).enumerate() {
                let ratio = fitted.ratio;
                let dispersion = |s: f64| ((1.0 + s * ratio * ratio) / (1.0 + s)).sqrt();
                let excitation =
                    |strike: f64| 0.25 + 0.75 * (std::f64::consts::PI * (index + 1) as f64 * strike).sin().abs();
                mode.frequency_hz = reference * ratio * dispersion(structure) / dispersion(0.002);
                mode.decay_seconds = fitted.decay_seconds * self.params.get(param::DECAY) / 2.0;
                mode.amplitude = fitted.magnitude
                    * ratio.powf(1.5 * (self.params.get(param::BRIGHTNESS) - 0.5))
                    * excitation(self.params.get(param::STRIKE))
                    / excitation(0.25);
                magnitude_sum += mode.amplitude;
            }
            for mode in &mut modes {
                mode.amplitude /= magnitude_sum.max(1.0);
            }
        }
        let slot = self.free_or_oldest();
        self.serial = self.serial.saturating_add(1);
        if let Some(voice) = slot.and_then(|index| self.voices.get_mut(index)) {
            voice.start_steal_fade(self.sample_rate);
            let mut bank = ModalBank::default();
            bank.strike(self.sample_rate, &modes);
            bank.transpose(self.sample_rate, shift);
            voice.body = Body::Struck(bank);
            voice.layer = Performer::default();
            voice.stop_glide();
            voice.tail.reset();
            voice.reference = 0;
            voice.pan = (1.0, 1.0);
            voice.profile = None;
            voice.attack = None;
            voice.fitted_voice = false;
            voice.damper = None;
            voice.key = key;
            voice.held = true;
            voice.serial = self.serial;
            voice.amplitude = velocity * 0.25;
            voice.gate = Smoother::new(0.0, Smoother::ramp_frames(0.002, self.sample_rate));
            voice.gate.set_target(1.0);
        }
    }
}

/// A bar's left and right gains: its key's place in the row, scaled by `width`, by the shared
/// equal-power law at unity in the center.
fn bar_pan(key: u8, width: f64) -> (f32, f32) {
    let place = ((f64::from(key) - 60.0) / 36.0).clamp(-1.0, 1.0);
    let pan = if width.is_finite() { width.clamp(0.0, 1.0) * place } else { 0.0 };
    if pan == 0.0 {
        return (1.0, 1.0);
    }
    let (left, right) = suhina_dsp::pan::gains(pan);
    ((left * std::f64::consts::SQRT_2) as f32, (right * std::f64::consts::SQRT_2) as f32)
}

/// The glide of a note played legato `offset` semitones from the held note, over `seconds`
/// (Glide time): the recorded glide's shape, its times stretched to `seconds` and each point's
/// cents scaled so it starts at `offset` (its cents over its start, clamped to 0..1, so an
/// overshoot holds at the held note's pitch); without a recorded glide, or one that starts
/// within a cent of its note, a straight line from `offset` to the note. None without an offset.
fn legato_glide(recorded: &Glide, offset: Option<f64>, seconds: f64) -> Glide {
    let Some(offset) = offset.filter(|o| o.is_finite() && o.abs() >= 0.01) else { return Glide::NONE };
    let seconds = if seconds.is_finite() { seconds.clamp(0.01, 2.0) } else { 0.15 };
    let target = (offset * 100.0).clamp(-f64::from(MAX_GLIDE_CENTS), f64::from(MAX_GLIDE_CENTS));
    let start = recorded.cents_at(0.0);
    if recorded.is_empty() || start.abs() < 1.0 || recorded.end() <= 0.0 {
        return Glide::from_points(&[(0.0, target as f32), (seconds as f32, 0.0)]);
    }
    let stretch = seconds / recorded.end();
    let mut glide = *recorded;
    let count = usize::from(glide.count);
    for (time, cents) in glide.times.iter_mut().zip(glide.cents.iter_mut()).take(count) {
        *time = (f64::from(*time) * stretch) as f32;
        *cents = ((f64::from(*cents) / start).clamp(0.0, 1.0) * target) as f32;
    }
    glide
}

/// The noise of a damper landing: 40 ms of low-passed noise fading out.
#[derive(Clone, Copy)]
struct Damper {
    remaining: u32,
    total: u32,
    level: f32,
    lowpass: f32,
    seed: u32,
}

impl Voice {
    /// Moves the fitted sines to `semitones` (bend and Model tune) plus the glide's offset,
    /// through the held layer when it plays, keeping their phase.
    fn tune_fitted(&mut self, sample_rate: f64, semitones: f64) {
        let total = semitones + self.glide_semitones;
        if let Body::Fitted(bank) = &mut self.body {
            if self.layer.is_active() {
                self.layer.bend(bank, total);
            } else {
                bank.transpose(sample_rate, total);
            }
        }
    }

    /// Ends the glide: the note holds its pitch.
    fn stop_glide(&mut self) {
        self.glide = Glide::NONE;
        self.glide_at = 0;
        self.glide_semitones = 0.0;
        self.glide_ratio = 1.0;
    }

    /// Whether any modal layer of this voice still sounds.
    fn sounding(&self) -> bool {
        self.body.is_active()
            || self.attack.is_some()
            || self.damper.is_some()
            || self.layer.sounding()
            || self.tail.is_active()
    }

    /// A revision-4 damper lands once: every sine's T60 is capped at `release`, and its noise
    /// starts at `noise * 0.05` of the voice's level now.
    fn damp_fitted(&mut self, sample_rate: f64, release: f64, noise: f64) {
        if self.damped {
            return;
        }
        self.damped = true;
        // A held recording's measured release, scaled by Release against its default, caps the
        // sines instead; its noise layer fades with the same T60.
        let cap = self.layer.release(release);
        if let Body::Fitted(bank) = &mut self.body {
            bank.cap_decay(sample_rate, cap);
        }
        self.tail.cap_decay(sample_rate, cap);
        let level = (f64::from(self.amplitude) * self.envelope.value() * noise * 0.05).abs() as f32;
        let total = (0.04 * sample_rate) as u32;
        if level > 0.0 && total > 0 {
            self.damper =
                Some(Damper { remaining: total, total, level, lowpass: 0.0, seed: 0x9e37_79b9 ^ (self.serial as u32) });
        }
    }

    /// The previous output fades for 2 ms while the voice starts another body.
    fn start_steal_fade(&mut self, sample_rate: f64) {
        if !self.sounding() && self.stolen_fade.current() == 0.0 {
            // A voice stopped by retuning may not have gone through `process`'s silent path
            // yet; its last output is silence to keep, not a tail to steal.
            self.last_output = [0.0; 2];
        }
        self.stolen_tail = self.last_output;
        self.stolen_fade = Smoother::new(
            if self.last_output == [0.0; 2] { 0.0 } else { 1.0 },
            Smoother::ramp_frames(0.002, sample_rate),
        );
        self.stolen_fade.set_target(0.0);
    }

    /// Damp a released voice: Struck and profiles fade over `frames`; a fitted voice's damper
    /// lands; a bar is damped to `release` seconds when its profile damps on release, or always
    /// when `all`.
    fn damp(&mut self, sample_rate: f64, frames: u32, release: f64, noise: f64, all: bool) {
        if self.fitted_voice {
            self.damp_fitted(sample_rate, release, noise);
            return;
        }
        match (&mut self.body, self.profile) {
            (Body::Bar(bar), Some(profile)) => {
                if all || profile.damps_on_release() {
                    bar.damp(release);
                }
            }
            _ => {
                self.gate.set_ramp(frames);
                self.gate.set_target(0.0);
            }
        }
    }
}

impl Device for Instrument {
    /// `#r0` to `#r4` the first modes' energies, `#r5` the seconds since the last note-on,
    /// `#r6` its velocity (docs/spec/instrument.md › Live values for the panel).
    fn readouts(&self) -> Option<[f32; suhina_device_api::MAX_READOUTS]> {
        let mut out = [0.0; suhina_device_api::MAX_READOUTS];
        for (slot, energy) in out.iter_mut().zip(self.live) {
            *slot = energy;
        }
        if let Some(slot) = out.get_mut(LIVE_MODES) {
            *slot = self.since_strike as f32;
        }
        if let Some(slot) = out.get_mut(LIVE_MODES + 1) {
            *slot = self.last_velocity;
        }
        Some(out)
    }

    fn info(&self) -> &DeviceInfo {
        &INFO
    }
    fn load_model_state(&mut self, state: &[u8]) -> Result<(), DeviceError> {
        let loaded = if state.starts_with(MODEL_MAGIC) {
            ModelSet::decode(state).map(|set| self.set_model_set(set)).map_err(|error| error.0)
        } else {
            ModalProfile::decode(state).map(|profile| self.set_modal_profile(profile)).map_err(|error| error.0)
        };
        loaded.map_err(|error| {
            self.profile = None;
            self.set = None;
            self.invalid_profile = true;
            self.reset();
            DeviceError::InvalidModelState(error)
        })
    }
    fn load_continuation_state(
        &mut self,
        state: &[u8],
        morph: Option<&[u8]>,
        grains: Option<&[u8]>,
    ) -> Result<(), DeviceError> {
        match Continuation::decode(state) {
            Ok(own) => {
                // A morph target or grains that do not decode are left out; the note plays its
                // own model.
                let other = morph.and_then(|bytes| Continuation::decode(bytes).ok()).map(Arc::new);
                let grains = grains.and_then(|bytes| GrainHold::decode(bytes).ok()).map(Arc::new);
                self.sampler.set_continuation(Some(Arc::new(own)), other, grains);
                self.sampler.set_continuation_controls(self.continuation_controls());
                Ok(())
            }
            Err(error) => {
                self.sampler.set_continuation(None, None, None);
                Err(DeviceError::InvalidModelState(error.0))
            }
        }
    }
    fn samples(&mut self) -> Option<&mut dyn SampleSource> {
        Some(&mut self.sampler)
    }
    fn samples_ref(&self) -> Option<&dyn SampleSource> {
        Some(&self.sampler)
    }
    fn set_context(&mut self, context: &ProcessContext) {
        self.sampler.set_context(context);
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        self.sampler.prepare(sample_rate)?;
        let ramp = Smoother::ramp_frames(0.01, sample_rate);
        self.gain.set_ramp(ramp);
        self.sample_mix.set_ramp(ramp);
        self.modal_mix.set_ramp(ramp);
        self.reset();
        Ok(())
    }

    fn reset(&mut self) {
        self.voices.fill(Voice::default());
        self.live = [0.0; LIVE_MODES];
        self.since_strike = SINCE_CAP;
        self.last_velocity = 0.0;
        self.serial = 0;
        self.pedal = false;
        self.bend_semitones = 0.0;
        self.sampler.reset();
        self.sample_silent = true;
        let (sample, modal) = self.mix_targets();
        self.sample_mix.reset(sample);
        self.modal_mix.reset(modal);
        self.gain.reset(suhina_dsp::gain::db_to_gain(self.params.get(param::GAIN) as f32));
    }

    fn set_param(&mut self, index: usize, value: f64) {
        let Some(value) = self.params.set(index, value) else {
            return;
        };
        if index == param::MODEL_TUNE {
            self.retune();
        }
        if index == param::GAIN {
            self.gain.set_target(suhina_dsp::gain::db_to_gain(value as f32));
        }
        if matches!(index, param::SOURCE | param::BLEND) {
            let (sample, modal) = self.mix_targets();
            self.sample_mix.set_target(sample);
            self.modal_mix.set_target(modal);
        }
        // Native sample controls keep the SDK's names/semantics; global gain is applied once.
        if matches!(index, param::RELEASE | param::ROOT..=param::VELOCITY_HIGH | param::ENVELOPE_DECAY)
            && let Some(info) = PARAMS.get(index)
        {
            // The Sample layer's Sustain is the sampler's fifth playback (after its Slices);
            // Continue is Sustain with the continuation taking over.
            let value = if index == param::PLAYBACK && value >= 3.0 { 4.0 } else { value };
            self.set_sample_parameter(&info.id, value);
        }
        if matches!(index, param::PLAYBACK | param::WIDTH..=param::CONTINUATION_MORPH | param::HOLD_STYLE) {
            self.sampler.set_continuation_controls(self.continuation_controls());
        }
        if index == param::REVISION && !self.model_supported() {
            self.voices.fill(Voice::default());
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, context: &ProcessContext, buffer: &mut [f32]) {
        // Hybrid is a live blend: both layers advance even at an endpoint, so opening the
        // blend reveals a held note at its current phase, never a frozen or restarted source.
        let hybrid = self.params.get(param::SOURCE) == 2.0;
        if hybrid || self.sample_mix.current() > 0.0 || self.sample_mix.target() > 0.0 {
            self.sampler.process(context, buffer);
            self.sample_silent = false;
        } else {
            for frame in buffer.as_chunks_mut::<2>().0 {
                frame.fill(0.0);
            }
        }
        // The attack is read at the modal voices' pitch: the wheel's bend plus Model tune, and
        // each voice's glide.
        let shift = self.modal_shift();
        let bend_ratio = 2.0_f64.powf(shift / 12.0);
        let set = self.set.as_deref();
        let envelope = LinearEnvelopeSettings {
            attack: self.params.get(param::ATTACK),
            decay: self.params.get(param::ENVELOPE_DECAY),
            sustain: self.params.get(param::SUSTAIN),
            release: 0.0,
        };
        let damper_lowpass = (1.0 - (-std::f64::consts::TAU * 600.0 / self.sample_rate).exp()) as f32;
        for frame in buffer.as_chunks_mut::<2>().0 {
            let (mut left, mut right) = (0.0, 0.0);
            for voice in &mut self.voices {
                if !voice.sounding() && voice.stolen_fade.current() == 0.0 {
                    voice.last_output = [0.0; 2];
                    continue;
                }
                let gate = voice.gate.next_value();
                if gate == 0.0 && voice.gate.is_settled() {
                    voice.body.reset();
                    voice.attack = None;
                    voice.damper = None;
                    voice.layer = Performer::default();
                    voice.stop_glide();
                    voice.tail.reset();
                }
                // The glide moves the fitted sines every CONTROL samples until the note holds.
                if !voice.glide.is_empty() {
                    if voice.glide_at.is_multiple_of(CONTROL as u32) {
                        let t = f64::from(voice.glide_at) / self.sample_rate;
                        voice.glide_semitones = voice.glide.cents_at(t) / 100.0;
                        voice.glide_ratio = 2.0_f64.powf(voice.glide_semitones / 12.0);
                        if voice.body.is_active() {
                            voice.tune_fitted(self.sample_rate, shift);
                        }
                        if t >= voice.glide.end() {
                            voice.stop_glide();
                        }
                    }
                    voice.glide_at = voice.glide_at.saturating_add(1);
                }
                let shape =
                    if voice.fitted_voice { voice.envelope.next(&envelope, self.sample_rate) as f32 } else { 1.0 };
                // Without a held layer the performer plays the fitted body unchanged: the
                // reference channel and the other channel with the recording's stereo weights.
                let (mut reference, mut other) = match &mut voice.body {
                    Body::Fitted(bank) => {
                        let [reference, other] = voice.layer.next_stereo(bank);
                        (reference, other)
                    }
                    body => {
                        let plain = body.next_sample();
                        (plain, plain)
                    }
                };
                // A fitted recording's noise tail; silent for every other body.
                let [tail_reference, tail_other] = voice.tail.next_frame();
                reference += tail_reference;
                other += tail_other;
                let mut attack_done = false;
                if let Some((recording, position, step)) = voice.attack.as_mut() {
                    let (first, second) =
                        set.map_or((&[][..], &[][..]), |set| (set.attack(*recording), set.attack_other(*recording)));
                    let index = *position as usize;
                    let fraction = (*position - index as f64) as f32;
                    let read = |x: &[f32]| match (x.get(index), x.get(index + 1)) {
                        (Some(a), Some(b)) => Some(a + (b - a) * fraction),
                        _ => None,
                    };
                    if let (Some(a), Some(b)) = (read(first), read(second)) {
                        reference += a * voice.attack_gain;
                        other += b * voice.attack_gain;
                        *position += *step * bend_ratio * voice.glide_ratio;
                    } else {
                        attack_done = true;
                    }
                }
                let body = if voice.reference == 1 { [other, reference] } else { [reference, other] };
                if attack_done {
                    voice.attack = None;
                }
                let mut noise = 0.0;
                let mut damper_done = false;
                if let Some(damper) = voice.damper.as_mut() {
                    damper.seed = damper.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let white = (damper.seed >> 8) as f32 / 8_388_608.0 - 1.0;
                    damper.lowpass += damper_lowpass * (white - damper.lowpass);
                    noise = damper.lowpass * damper.level * damper.remaining as f32 / damper.total as f32;
                    damper.remaining = damper.remaining.saturating_sub(1);
                    damper_done = damper.remaining == 0;
                }
                if damper_done {
                    voice.damper = None;
                }
                let stolen = voice.stolen_fade.next_value();
                let pan = [voice.pan.0, voice.pan.1];
                for (((output, body), tail), pan) in
                    voice.last_output.iter_mut().zip(body).zip(voice.stolen_tail).zip(pan)
                {
                    *output = (body * shape * voice.amplitude + noise) * gate * pan + tail * stolen;
                }
                left += voice.last_output[0];
                right += voice.last_output[1];
            }
            let sample_mix = self.sample_mix.next_value();
            let modal_mix = self.modal_mix.next_value();
            let modal = [left * modal_mix, right * modal_mix];
            let gain = self.gain.next_value();
            for (sample, modal) in frame.iter_mut().zip(modal) {
                // Imported float audio may already reach the finite f32 limit. Preserve normal
                // mixing exactly, but saturate an overflow from the final positive gain.
                *sample = ((*sample * sample_mix + modal) * gain).clamp(-f32::MAX, f32::MAX);
            }
            if !hybrid && self.modal_mix.current() == 0.0 && self.modal_mix.is_settled() {
                for voice in &mut self.voices {
                    if voice.sounding() || voice.stolen_fade.current() != 0.0 {
                        *voice = Voice::default();
                    }
                }
            }
        }
        self.update_live(buffer.len() / 2);
        // Once its fade is inaudible, retire the source instead of freezing a hidden playhead
        // that could reappear on a later Source switch. The callback reset never frees storage.
        if !hybrid && !self.sample_silent && self.sample_mix.current() == 0.0 && self.sample_mix.is_settled() {
            self.sampler.reset();
            self.sampler.event(NoteEvent::PitchBend((self.bend_semitones / 2.0) as f32));
            self.sampler.event(NoteEvent::Controller { number: 64, value: if self.pedal { 1.0 } else { 0.0 } });
            self.sample_silent = true;
        }
    }

    fn event(&mut self, event: NoteEvent) {
        let event = match event {
            NoteEvent::On { key, velocity } if velocity.is_finite() && velocity <= 0.0 => {
                NoteEvent::Off { key, velocity: 0.0 }
            }
            NoteEvent::On { key, velocity } if velocity.is_finite() => {
                NoteEvent::On { key, velocity: velocity.min(1.0) }
            }
            NoteEvent::Off { velocity, .. } if !velocity.is_finite() => return,
            _ => event,
        };
        // A mode change applies to the next played note. Off/pedal messages still release
        // existing voices during the crossfade, even if their source is now inaudible.
        if self.params.get(param::SOURCE) != 0.0 || !matches!(event, NoteEvent::On { .. }) {
            self.sampler.event(event);
        }
        match event {
            NoteEvent::On { key, velocity } if key <= 127 && velocity.is_finite() => {
                if velocity <= 0.0 {
                    self.release(Some(key), false);
                } else if self.params.get(param::SOURCE) != 1.0
                    && f64::from(key) >= self.params.get(param::KEY_LOW)
                    && f64::from(key) <= self.params.get(param::KEY_HIGH)
                    && f64::from(velocity) >= self.params.get(param::VELOCITY_LOW)
                    && f64::from(velocity.min(1.0)) <= self.params.get(param::VELOCITY_HIGH)
                {
                    self.strike(key, velocity.clamp(0.0, 1.0));
                }
            }
            NoteEvent::Off { key, .. } if key <= 127 => self.release(Some(key), false),
            NoteEvent::Controller { number: 64, value } if value.is_finite() => {
                let old = self.pedal;
                self.pedal = value >= 0.5;
                if old && !self.pedal {
                    let release = self.params.get(param::RELEASE);
                    let noise = self.params.get(param::DAMPER_NOISE);
                    let frames = Smoother::ramp_frames(release, self.sample_rate);
                    for voice in &mut self.voices {
                        if !voice.held {
                            voice.damp(self.sample_rate, frames, release, noise, false);
                        }
                    }
                }
            }
            NoteEvent::Controller { number: 67, value } if value.is_finite() => {
                // The soft pedal changes the notes struck while it is down.
                self.soft_pedal = value >= 0.5;
            }
            NoteEvent::AllNotesOff => {
                self.pedal = false;
                self.release(None, true);
            }
            NoteEvent::PitchBend(value) if value.is_finite() => {
                self.bend_semitones = f64::from(value.clamp(-1.0, 1.0)) * 2.0;
                self.retune();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod hold_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod profile_tests;

#[cfg(test)]
mod set_tests;
