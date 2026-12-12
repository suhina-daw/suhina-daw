// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Faust devices in the plug-in host (ADR 0043): a `.dsp` is compiled with the pinned faust-rs
//! when the instance loads, its UI tree becomes the instance's parameters, and its DSP runs on
//! the instance's audio thread. The compiler takes the Cranelift JIT when it accepts the program
//! and the interpreter when it does not. The engine never sees faust-rs: it sends a `faust:<path>`
//! spec and audio blocks like any other hosted device.
//!
//! An effect runs one `Dsp`. An instrument, which says `declare role "instrument";`, runs one
//! `Dsp` per voice: the host allocates a voice for each note, sets its frequency and gate, mixes
//! the voices, and releases them when their sound is gone. The program names those parameters
//! with `declare voice_freq "freq";` and `declare voice_gate "gate";` (the defaults), and its
//! other parameters stay global controls, applied to every voice. A note's velocity goes to a
//! `velocity` parameter when the program has one, and an identified note's pitch (semitones),
//! pressure and timbre go to `pressure` and `timbre` (declared with `voice_pressure` and
//! `voice_timbre` when named otherwise). `import(...)` searches `FAUST_LIB`, the folders beside
//! the host (the packaged set and its `dx7/` folder), and the usual Faust installs.
//!
//! The compiler runs on the control thread at load. Parameter changes arrive from the control
//! thread as atomics and are written to the DSP at the start of a block; audio processing takes
//! no lock and allocates nothing. A program that compiles but produces a non-finite sample has
//! that sample replaced with zero, like a plug-in's bad output.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

use faust::{Backend, CompileOptions, Dsp, Factory, ParamKind};
use suhina_ipc::Served;
use suhina_plugins::ParamInfo;

use crate::audio;
use crate::hosted::HostedPlugin;

/// The version of the state envelope this module writes.
const STATE_VERSION: u8 = 1;
/// A `.dsp` source is at most this large: the session commands share the limit.
const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// The MIDI all-notes-off controller: it releases every voice on its channel.
const ALL_NOTES_OFF: u8 = 123;
/// Voices an instrument gets when it declares none.
const DEFAULT_VOICES: usize = 16;
/// The most voices one instrument gets.
const MAX_VOICES: usize = 32;
/// A released voice is let go after this long, even if it never goes silent.
const MAX_RELEASE_SECONDS: f64 = 10.0;
/// A released voice under this peak for [`SILENT_SEGMENTS`] segments is let go.
const SILENT_PEAK: f32 = 1e-5;
/// How many rendered segments a released voice stays under [`SILENT_PEAK`] before it is free.
const SILENT_SEGMENTS: u32 = 4;

/// A parameter of a compiled program: its stable id, its Faust path and range, and the value the
/// control thread writes and the audio thread reads.
struct Slot {
    id: u32,
    path: String,
    name: String,
    group: String,
    min: f64,
    max: f64,
    default: f64,
    steps: u32,
    read_only: bool,
    /// Set from the program's notes, not by the person (an instrument's frequency and gate).
    voice: bool,
    /// The program marks the control `[hidden:1]`: its design keeps it out of the panel.
    hidden: bool,
    value: AtomicU64,
}

impl Slot {
    fn info(&self) -> ParamInfo {
        ParamInfo {
            id: self.id,
            name: self.name.clone(),
            group: self.group.clone(),
            min: self.min,
            max: self.max,
            default: self.default,
            value: f64::from_bits(self.value.load(Ordering::Relaxed)),
            text: String::new(),
            steps: self.steps,
            list: false,
            automatable: !self.read_only && !self.voice,
            read_only: self.read_only,
            hidden: self.voice || self.hidden,
        }
    }

    /// `value` brought into the parameter's range, or its default when it is not a number: a
    /// state file or a hostile caller can carry anything, and the DSP must not see a NaN.
    fn clean(&self, value: f64) -> f64 {
        let default = if self.default.is_finite() { self.default } else { 0.0 };
        if !value.is_finite() {
            return default;
        }
        if self.min.is_finite() && self.max.is_finite() && self.min <= self.max {
            value.clamp(self.min, self.max)
        } else {
            default
        }
    }
}

/// A velocity parameter, when the program has one.
struct VoiceParam {
    path: String,
    min: f64,
    max: f64,
}

/// The parameters a note writes: their paths and ranges.
struct VoiceParams {
    /// The parameter a note's frequency is written to; an unpitched instrument has none.
    freq: Option<VoiceParam>,
    gate: String,
    freq_min: f64,
    freq_max: f64,
    gate_min: f64,
    gate_max: f64,
    /// Set from the note's velocity, when the program declares one.
    velocity: Option<VoiceParam>,
    /// Set from the note's pressure, when the program declares one.
    pressure: Option<VoiceParam>,
    /// Set from the note's timbre, when the program declares one.
    timbre: Option<VoiceParam>,
}

/// What the control and audio sides share: the parameters and the request to re-apply them.
struct Shared {
    slots: Vec<Slot>,
    dirty: AtomicBool,
    sample_rate: AtomicI32,
    /// The `.dsp` source the ids and state belong to.
    source_hash: u64,
    /// Whether the program plays notes.
    instrument: bool,
    /// The parameters a note sets, for an instrument.
    voice: Option<VoiceParams>,
}

/// What an audio thread hands back when it stops: the block to clear and the link to serve again.
type ServedBlock = (Option<FaustBlock>, Served);
/// An instance's audio thread, which returns its block and link when it stops.
type AudioThread = std::thread::JoinHandle<ServedBlock>;

/// One instance, as the host's loop drives it.
pub(crate) struct FaustPlugin {
    /// The host's own instance number, for the audio thread a reset starts again.
    instance: u32,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    wake_audio: suhina_ipc::ServeWaker,
    /// `None` while [`FaustPlugin::reset_audio`] holds the block to clear it.
    audio: Option<AudioThread>,
}

impl FaustPlugin {
    /// Loads and compiles the program `spec` names (`faust:<path>`), then starts its audio thread.
    pub(crate) fn load(spec: &str, instance: u32, served: Served, sample_rate: f64) -> Result<Self, String> {
        let path = spec.strip_prefix("faust:").ok_or_else(|| format!("not a Faust device: {spec:?}"))?;
        if std::path::Path::new(path).is_relative() {
            return Err(format!("{path}: a Faust source path must be absolute"));
        }
        // Read through the limit, not checked and then read whole: a file that grows, or is not
        // a plain file at all, cannot make the host wait or read without bound.
        let source =
            suhina_fs::read_plain(std::path::Path::new(path), MAX_SOURCE_BYTES).map_err(|error| match error {
                suhina_fs::ReadError::TooLarge(_) => format!("{path}: a .dsp source is at most 1 MiB"),
                other => other.message(std::path::Path::new(path), MAX_SOURCE_BYTES),
            })?;
        let source_hash = fnv1a64(&source);
        if uses_soundfile(&source) {
            return Err(format!(
                "{path}: soundfile() is not supported in a Faust device: the host does not load sound files"
            ));
        }
        let factory = compile_factory(path, import_dirs()).map_err(|error| error.to_string())?;
        // The compiled UI tree knows every soundfile control, including one an imported local
        // file declares; the text check above only sees this device's own source.
        if compiled_uses_soundfile(&factory.get_json()) {
            return Err(format!(
                "{path}: soundfile() is not supported in a Faust device: the host does not load sound files"
            ));
        }
        let rate = sample_rate.round() as i32;
        let first = factory.create_dsp_instance(rate).map_err(|error| error.to_string())?;
        if first.get_num_outputs() == 0 {
            return Err(format!("{path}: the program has no outputs"));
        }
        if first.get_num_inputs() > MAX_CHANNELS || first.get_num_outputs() > MAX_CHANNELS {
            return Err(format!("{path}: the program declares more than {MAX_CHANNELS} input or output channels"));
        }
        let metadata: HashMap<String, String> = first.metadata().into_iter().collect();
        let instrument = metadata.get("role").is_some_and(|role| role.eq_ignore_ascii_case("instrument"));
        let voice = if instrument {
            let freq_name = metadata.get("voice_freq").map_or("freq", String::as_str);
            let gate_name = metadata.get("voice_gate").map_or("gate", String::as_str);
            let freq = first.param(freq_name).filter(|param| param.kind.is_writable()).map(|param| VoiceParam {
                path: param.path.clone(),
                min: param.min,
                max: param.max,
            });
            let gate = first.param(gate_name).filter(|param| param.kind.is_writable()).ok_or_else(|| {
                format!(
                    "{path}: an instrument needs a writable {gate_name:?} parameter; declare voice_gate to name another"
                )
            })?;
            let velocity_name = metadata.get("voice_velocity").map_or("velocity", String::as_str);
            let velocity = first
                .param(velocity_name)
                .filter(|param| param.kind.is_writable())
                .map(|param| VoiceParam { path: param.path.clone(), min: param.min, max: param.max });
            let pressure_name = metadata.get("voice_pressure").map_or("pressure", String::as_str);
            let pressure = first
                .param(pressure_name)
                .filter(|param| param.kind.is_writable())
                .map(|param| VoiceParam { path: param.path.clone(), min: param.min, max: param.max });
            let timbre_name = metadata.get("voice_timbre").map_or("timbre", String::as_str);
            let timbre = first.param(timbre_name).filter(|param| param.kind.is_writable()).map(|param| VoiceParam {
                path: param.path.clone(),
                min: param.min,
                max: param.max,
            });
            let (freq_min, freq_max) = freq.as_ref().map_or((20.0, 20_000.0), |freq| (freq.min, freq.max));
            Some(VoiceParams {
                freq,
                gate: gate.path.clone(),
                freq_min,
                freq_max,
                gate_min: gate.min,
                gate_max: gate.max,
                velocity,
                pressure,
                timbre,
            })
        } else {
            None
        };
        let voices = if instrument {
            metadata
                .get("voices")
                .and_then(|count| count.parse::<usize>().ok())
                .unwrap_or(DEFAULT_VOICES)
                .clamp(1, MAX_VOICES)
        } else {
            1
        };
        // An instrument gets a spare Dsp per voice: a stolen voice fades out on the old one
        // while the new note starts on the spare, so the reuse does not click.
        let count = if instrument { voices.saturating_mul(2) } else { 1 };
        let mut dsps = Vec::with_capacity(count);
        dsps.push(first);
        for _ in 1..count {
            dsps.push(factory.create_dsp_instance(rate).map_err(|error| error.to_string())?);
        }
        let groups = group_labels(&source);
        let shared = Arc::new(Shared {
            slots: slots(&dsps[0], voice.as_ref(), &groups),
            dirty: AtomicBool::new(false),
            sample_rate: AtomicI32::new(rate),
            source_hash,
            instrument,
            voice,
        });
        let channels = served.channels() as usize;
        let max_frames = served.max_frames() as usize;
        let block = FaustBlock::new(dsps, Arc::clone(&shared), channels, max_frames);
        let (stop, wake_audio, audio) = start_audio(instance, block, served)?;
        Ok(Self { instance, shared, stop, wake_audio, audio: Some(audio) })
    }
}

/// Runs `block` on a new audio thread for `instance`, serving `served`. The thread hands the
/// block and the served link back when it stops, so a reset can clear the block and start it
/// again on the same link.
fn start_audio(
    instance: u32,
    block: FaustBlock,
    mut served: Served,
) -> Result<(Arc<AtomicBool>, suhina_ipc::ServeWaker, AudioThread), String> {
    let stop = Arc::new(AtomicBool::new(false));
    let wake_audio = served.waker().map_err(|error| error.to_string())?;
    let audio_stop = Arc::clone(&stop);
    let audio = std::thread::Builder::new()
        .name("faust audio".into())
        .spawn(move || {
            let _realtime = crate::real_time_thread();
            let block = audio::serve(instance, block, &mut served, &audio_stop);
            (block, served)
        })
        .map_err(|error| error.to_string())?;
    Ok((stop, wake_audio, audio))
}

impl HostedPlugin for FaustPlugin {
    fn latency(&self) -> u32 {
        0
    }

    /// Clears the effect or every voice, its tail and its host note id, and starts the audio
    /// thread again on the same link. The session restarts its host note ids at 1 after a reset,
    /// so a voice must not keep an old id.
    fn reset_audio(&mut self) -> Result<u32, String> {
        let Some(audio) = self.audio.as_ref() else { return Err("it has no audio thread".into()) };
        if !crate::audio_stopped(&self.stop, Some(&self.wake_audio), Some(audio), crate::UNLOAD_WAIT) {
            return Err("its audio thread does not stop".into());
        }
        let Some(audio) = self.audio.take() else { return Err("it has no audio thread".into()) };
        let (block, served) = audio.join().map_err(|_| "its audio thread failed".to_string())?;
        let Some(mut block) = block else { return Err("its audio thread stopped without its audio".into()) };
        block.reset();
        let (stop, wake_audio, audio) = start_audio(self.instance, block, served)?;
        self.stop = stop;
        self.wake_audio = wake_audio;
        self.audio = Some(audio);
        Ok(0)
    }

    fn latency_changed(&mut self) -> Option<u32> {
        None
    }

    fn params(&mut self) -> Result<Vec<ParamInfo>, String> {
        Ok(self.shared.slots.iter().map(Slot::info).collect())
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<ParamInfo, String> {
        let slot = self.shared.slots.iter().find(|slot| slot.id == id).ok_or_else(|| format!("no parameter {id}"))?;
        if slot.read_only {
            return Err(format!("parameter {id} is read-only"));
        }
        if !value.is_finite() {
            return Err(format!("parameter {id}: the value is not finite"));
        }
        let value = slot.clean(value);
        slot.value.store(value.to_bits(), Ordering::Relaxed);
        self.shared.dirty.store(true, Ordering::Relaxed);
        Ok(slot.info())
    }

    fn state(&mut self) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        let slots = &self.shared.slots;
        let mut data = Vec::with_capacity(13 + slots.len() * 8);
        data.push(STATE_VERSION);
        data.extend_from_slice(&self.shared.source_hash.to_le_bytes());
        data.extend_from_slice(&(slots.len() as u32).to_le_bytes());
        for slot in slots {
            data.extend_from_slice(&f64::from_bits(slot.value.load(Ordering::Relaxed)).to_le_bytes());
        }
        Ok((data, None))
    }

    fn set_state(&mut self, data: &[u8], _controller: Option<&[u8]>) -> Result<(), String> {
        if data.len() < 13 || data[0] != STATE_VERSION {
            return Err("not a Faust device state".into());
        }
        let (Ok(hash), Ok(count)) = (data[1..9].try_into(), data[9..13].try_into()) else {
            return Err("not a Faust device state".into());
        };
        let (hash, count) = (u64::from_le_bytes(hash), u32::from_le_bytes(count) as usize);
        if hash != self.shared.source_hash {
            return Err("the state belongs to a different Faust source".into());
        }
        let expected = count.checked_mul(8).and_then(|bytes| bytes.checked_add(13));
        if count != self.shared.slots.len() || expected != Some(data.len()) {
            return Err("the state has the wrong number of parameters".into());
        }
        for (index, slot) in self.shared.slots.iter().enumerate() {
            let start = 13 + index * 8;
            let Ok(bytes) = data[start..start + 8].try_into() else {
                return Err("not a Faust device state".into());
            };
            slot.value.store(slot.clean(f64::from_le_bytes(bytes)).to_bits(), Ordering::Relaxed);
        }
        self.shared.dirty.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn reconfigure(&mut self, sample_rate: f64) -> Result<u32, String> {
        self.shared.sample_rate.store(sample_rate.round() as i32, Ordering::Relaxed);
        Ok(0)
    }

    fn unload(self: Box<Self>) {
        let Self { stop, wake_audio, audio, .. } = *self;
        if crate::audio_stopped(&stop, Some(&wake_audio), audio.as_ref(), crate::UNLOAD_WAIT)
            && let Some(audio) = audio
        {
            let _ = audio.join();
        }
    }
}

/// Frames a stolen voice fades out over before its Dsp is free again.
const STEAL_FADE_FRAMES: u32 = 256;

/// The most input or output channels a Faust program may declare: the plug-in link's bound.
const MAX_CHANNELS: usize = suhina_ipc::MAX_CHANNELS as usize;

/// A voice stolen by a new note, fading out into the mix.
struct Tail {
    dsp: Dsp,
    left: u32,
}

/// One voice of an instrument: its own DSP, the note it holds and where its release is.
struct Voice {
    dsp: Dsp,
    /// A cleared Dsp for a new note while the stolen one fades; `None` while the tail runs.
    spare: Option<Dsp>,
    /// The stolen voice, if one is fading.
    tail: Option<Tail>,
    /// The host note id for an identified note, -1 for an ordinary one.
    id: i32,
    /// The MIDI channel of an ordinary note; identified notes match by id.
    channel: u8,
    key: u8,
    gate: bool,
    /// Frames since the note started, for stealing the oldest voice.
    age: u64,
    /// Frames since the note was released, `None` while it is held.
    released: Option<u32>,
    /// Rendered segments the released voice has been silent.
    silent: u32,
    /// The note's key frequency, and its pitch expression offset in semitones.
    base_hz: f64,
    pitch: f64,
}

impl Voice {
    fn new(dsp: Dsp, spare: Dsp) -> Self {
        Self {
            dsp,
            spare: Some(spare),
            tail: None,
            id: -1,
            channel: 0,
            key: 0,
            gate: false,
            age: 0,
            released: None,
            silent: 0,
            base_hz: 440.0,
            pitch: 0.0,
        }
    }
}

/// The instance's audio processing: an effect's DSP, or an instrument's voices and their mix.
struct FaustBlock {
    shared: Arc<Shared>,
    channels: usize,
    max_frames: usize,
    rate: i32,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    /// An instrument's sum of its voices.
    mix: Vec<Vec<f32>>,
    effect: Option<Dsp>,
    voices: Vec<Voice>,
}

impl FaustBlock {
    fn new(mut dsps: Vec<Dsp>, shared: Arc<Shared>, channels: usize, max_frames: usize) -> Self {
        let input = vec![vec![0.0; max_frames]; dsps[0].get_num_inputs()];
        let output = vec![vec![0.0; max_frames]; dsps[0].get_num_outputs()];
        let mix = if shared.instrument { vec![vec![0.0; max_frames]; dsps[0].get_num_outputs()] } else { Vec::new() };
        let (effect, voices) = if shared.instrument {
            let mut dsps = dsps.into_iter();
            let mut voices = Vec::new();
            while let (Some(dsp), Some(spare)) = (dsps.next(), dsps.next()) {
                voices.push(Voice::new(dsp, spare));
            }
            (None, voices)
        } else {
            (dsps.pop(), Vec::new())
        };
        let rate = shared.sample_rate.load(Ordering::Relaxed);
        Self { shared, channels, max_frames, rate, input, output, mix, effect, voices }
    }

    /// Writes every global parameter to the effect or every voice, after a state load or a
    /// sample-rate change. The voice parameters belong to the notes, not to this.
    fn apply(&mut self) {
        let slots = &self.shared.slots;
        let apply = |dsp: &mut Dsp| {
            for slot in slots {
                if !slot.read_only && !slot.voice {
                    let value = f64::from_bits(slot.value.load(Ordering::Relaxed));
                    let _ = dsp.set_param_value(&slot.path, value);
                }
            }
        };
        if let Some(dsp) = &mut self.effect {
            apply(dsp);
        }
        for voice in &mut self.voices {
            apply(&mut voice.dsp);
            if let Some(spare) = &mut voice.spare {
                apply(spare);
            }
            if let Some(tail) = &mut voice.tail {
                apply(&mut tail.dsp);
            }
        }
    }

    fn reset_voices(&mut self) {
        for voice in &mut self.voices {
            if let Some(tail) = voice.tail.take() {
                voice.spare = Some(tail.dsp);
            }
            voice.dsp.instance_clear();
            if let Some(spare) = &mut voice.spare {
                spare.instance_clear();
            }
            voice.gate = false;
            voice.id = -1;
            voice.key = 0;
            voice.released = None;
            voice.silent = 0;
            voice.age = 0;
            voice.pitch = 0.0;
        }
    }

    /// Clears the effect or all voices, their tails and host note ids, and puts the control values
    /// back: what an audio reset leaves, as a stopped renderer's retained device.
    fn reset(&mut self) {
        if let Some(dsp) = &mut self.effect {
            dsp.instance_clear();
        }
        self.reset_voices();
        self.apply();
    }

    /// Moves every `Dsp` to `rate`: the effect, each voice's current and spare `Dsp`, and one
    /// fading out. `reset_voices` returns a tail to the spare pool, so it is initialized too.
    fn reinit(&mut self, rate: i32) {
        if let Some(dsp) = &mut self.effect {
            dsp.init(rate);
        }
        for voice in &mut self.voices {
            voice.dsp.init(rate);
            if let Some(spare) = &mut voice.spare {
                spare.init(rate);
            }
            if let Some(tail) = &mut voice.tail {
                tail.dsp.init(rate);
            }
        }
        self.rate = rate;
        self.reset_voices();
        self.apply();
        self.shared.dirty.store(false, Ordering::Relaxed);
    }

    fn note_on(&mut self, id: i32, channel: u8, key: u8, velocity: f32) {
        let Some(params) = &self.shared.voice else { return };
        // An ordinary retrigger releases the ordinary voice already on this key and takes another;
        // an identified note is its own occurrence, even at the same key, and another channel's
        // note at the same key is another note.
        if id < 0 {
            for voice in &mut self.voices {
                if voice.gate && voice.id < 0 && voice.channel == channel && voice.key == key {
                    voice.gate = false;
                    voice.released = Some(0);
                    voice.silent = 0;
                    let _ = voice.dsp.set_param_value(&params.gate, params.gate_min);
                }
            }
        }
        // A free voice; else a released one; else the oldest.
        let free = self.voices.iter().position(|voice| !voice.gate && voice.released.is_none()).or_else(|| {
            self.voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| !voice.gate)
                .max_by_key(|(_, voice)| voice.released.unwrap_or(0))
                .map(|(index, _)| index)
        });
        let Some(index) =
            free.or_else(|| self.voices.iter().enumerate().max_by_key(|(_, voice)| voice.age).map(|(index, _)| index))
        else {
            return;
        };
        let base_hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
        let slots = &self.shared.slots;
        let voice = &mut self.voices[index];
        if voice.gate || voice.released.is_some() {
            // The voice still rings: fade it out on its old Dsp while the new note starts on
            // the spare. With no spare (a second steal within the fade), the old clear is the
            // fallback.
            if voice.tail.is_none()
                && let Some(spare) = voice.spare.take()
            {
                let old = std::mem::replace(&mut voice.dsp, spare);
                voice.tail = Some(Tail { dsp: old, left: STEAL_FADE_FRAMES });
            }
        }
        // The Dsp the new note starts on is either unused or returned by a finished tail.
        voice.dsp.instance_clear();
        if let Some(param) = &params.freq {
            let hz = base_hz.clamp(params.freq_min, params.freq_max);
            let _ = voice.dsp.set_param_value(&param.path, hz);
        }
        if let Some(param) = &params.velocity {
            let _ = voice.dsp.set_param_value(&param.path, f64::from(velocity).clamp(param.min, param.max));
        }
        if let Some(param) = &params.pressure {
            let _ = voice.dsp.set_param_value(&param.path, 0.0f64.clamp(param.min, param.max));
        }
        if let Some(param) = &params.timbre {
            let _ = voice.dsp.set_param_value(&param.path, 0.5f64.clamp(param.min, param.max));
        }
        for slot in slots {
            if !slot.read_only && !slot.voice {
                let value = f64::from_bits(slot.value.load(Ordering::Relaxed));
                let _ = voice.dsp.set_param_value(&slot.path, value);
            }
        }
        let _ = voice.dsp.set_param_value(&params.gate, params.gate_max);
        voice.id = id;
        voice.channel = channel;
        voice.key = key;
        voice.base_hz = base_hz;
        voice.pitch = 0.0;
        voice.gate = true;
        voice.released = None;
        voice.silent = 0;
        voice.age = 0;
    }

    fn note_off(&mut self, id: i32, channel: u8, key: u8) {
        let Some(params) = &self.shared.voice else { return };
        for voice in &mut self.voices {
            let ordinary = id < 0 && voice.id < 0 && voice.channel == channel && voice.key == key;
            let identified = id >= 0 && voice.id == id;
            if voice.gate && (ordinary || identified) {
                voice.gate = false;
                voice.released = Some(0);
                voice.silent = 0;
                let _ = voice.dsp.set_param_value(&params.gate, params.gate_min);
            }
        }
    }

    /// Releases every voice on `channel` for an all-notes-off (CC 123): the engine sends it as
    /// the backstop for a release that could not be sent, so a voice must not stay gated.
    fn all_notes_off(&mut self, channel: u8) {
        let Some(params) = &self.shared.voice else { return };
        for voice in &mut self.voices {
            if voice.gate && voice.channel == channel {
                voice.gate = false;
                voice.released = Some(0);
                voice.silent = 0;
                let _ = voice.dsp.set_param_value(&params.gate, params.gate_min);
            }
        }
    }

    /// Applies one per-note expression dimension to the identified voice.
    fn expression(&mut self, id: i32, kind: u8, value: f32) {
        if id < 0 || !value.is_finite() {
            return;
        }
        let Some(params) = &self.shared.voice else { return };
        let Some(voice) = self.voices.iter_mut().find(|voice| voice.id == id) else { return };
        match kind {
            0 => {
                let Some(param) = &params.freq else { return };
                voice.pitch = f64::from(value.clamp(-256.0, 256.0));
                let hz = (voice.base_hz * 2f64.powf(voice.pitch / 12.0)).clamp(params.freq_min, params.freq_max);
                let _ = voice.dsp.set_param_value(&param.path, hz);
            }
            1 => {
                if let Some(param) = &params.pressure {
                    let _ = voice.dsp.set_param_value(&param.path, f64::from(value).clamp(param.min, param.max));
                }
            }
            2 => {
                if let Some(param) = &params.timbre {
                    let _ = voice.dsp.set_param_value(&param.path, f64::from(value).clamp(param.min, param.max));
                }
            }
            _ => {}
        }
    }

    /// Renders the voices over `start..end` into the mix, letting go of the ones that are done.
    fn render_segment(&mut self, start: usize, end: usize) {
        let len = end - start;
        if len == 0 {
            return;
        }
        let mut inputs: [&[f32]; MAX_CHANNELS] = [&[]; MAX_CHANNELS];
        for (slot, channel) in inputs.iter_mut().zip(self.input.iter()) {
            *slot = &channel[..len];
        }
        let inputs = &inputs[..self.input.len()];
        let output_channels = self.output.len();
        let mut outputs: [&mut [f32]; MAX_CHANNELS] = std::array::from_fn(|_| &mut [] as &mut [f32]);
        for (slot, channel) in outputs.iter_mut().zip(self.output.iter_mut()) {
            *slot = &mut channel[..len];
        }
        let outputs = &mut outputs[..output_channels];
        let max_release = (MAX_RELEASE_SECONDS * f64::from(self.rate)).max(0.0) as u32;
        for voice in &mut self.voices {
            if let Some(tail) = &mut voice.tail {
                if tail.dsp.compute::<f32>(len, inputs, outputs).is_ok() {
                    for (mix, output) in self.mix.iter_mut().zip(outputs.iter()) {
                        for (index, (sum, &sample)) in mix[start..end].iter_mut().zip(output.iter()).enumerate() {
                            let gain = tail.left.saturating_sub(index as u32) as f32 / STEAL_FADE_FRAMES as f32;
                            *sum += sample * gain;
                        }
                    }
                }
                tail.left = tail.left.saturating_sub(len as u32);
                if tail.left == 0 {
                    let tail = voice.tail.take();
                    if let Some(tail) = tail {
                        voice.spare = Some(tail.dsp);
                    }
                }
            }
            if !voice.gate && voice.released.is_none() {
                continue;
            }
            if voice.dsp.compute::<f32>(len, inputs, outputs).is_err() {
                continue;
            }
            let mut peak = 0.0f32;
            for (mix, output) in self.mix.iter_mut().zip(outputs.iter()) {
                for (sum, &sample) in mix[start..end].iter_mut().zip(output.iter()) {
                    *sum += sample;
                    peak = peak.max(sample.abs());
                }
            }
            voice.age = voice.age.saturating_add(len as u64);
            if let Some(released) = voice.released {
                let released = released.saturating_add(len as u32);
                voice.silent = if peak <= SILENT_PEAK { voice.silent.saturating_add(1) } else { 0 };
                if voice.silent >= SILENT_SEGMENTS || released > max_release {
                    voice.gate = false;
                    voice.key = 0;
                    voice.released = None;
                    voice.silent = 0;
                } else {
                    voice.released = Some(released);
                }
            }
        }
    }

    /// Applies a parameter event from the engine, at its frame: the UI and automation reach a
    /// running device this way, not only through the control thread's `set_param`.
    fn set_global(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        let Some(slot) = self.shared.slots.iter().find(|slot| slot.id == id) else { return };
        if slot.read_only || slot.voice {
            return;
        }
        let value = slot.clean(f64::from(value));
        slot.value.store(value.to_bits(), Ordering::Relaxed);
        let path = slot.path.as_str();
        if let Some(dsp) = &mut self.effect {
            let _ = dsp.set_param_value(path, value);
        }
        for voice in &mut self.voices {
            let _ = voice.dsp.set_param_value(path, value);
            if let Some(spare) = &mut voice.spare {
                let _ = spare.set_param_value(path, value);
            }
            if let Some(tail) = &mut voice.tail {
                let _ = tail.dsp.set_param_value(path, value);
            }
        }
    }

    fn process_effect(&mut self, input: &[f32], frames: usize) -> bool {
        let Some(dsp) = &mut self.effect else { return false };
        audio::feed_main(input, self.channels, frames, self.input.iter_mut().map(Vec::as_mut_slice));
        {
            let mut inputs: [&[f32]; MAX_CHANNELS] = [&[]; MAX_CHANNELS];
            for (slot, channel) in inputs.iter_mut().zip(self.input.iter()) {
                *slot = &channel[..frames];
            }
            let inputs = &inputs[..self.input.len()];
            let output_channels = self.output.len();
            let mut outputs: [&mut [f32]; MAX_CHANNELS] = std::array::from_fn(|_| &mut [] as &mut [f32]);
            for (slot, channel) in outputs.iter_mut().zip(self.output.iter_mut()) {
                *slot = &mut channel[..frames];
            }
            let outputs = &mut outputs[..output_channels];
            if dsp.compute::<f32>(frames, inputs, outputs).is_err() {
                return false;
            }
        }
        true
    }
}

impl audio::Block for FaustBlock {
    fn process(&mut self, input: &[f32], events: &[suhina_ipc::Event], output: &mut [f32]) {
        let frames = input.len().checked_div(self.channels).unwrap_or(0).min(self.max_frames);
        if frames == 0 || self.output.is_empty() {
            output.fill(0.0);
            return;
        }
        let rate = self.shared.sample_rate.load(Ordering::Relaxed);
        if rate != self.rate {
            self.reinit(rate);
        } else if self.shared.dirty.swap(false, Ordering::Relaxed) {
            self.apply();
        }

        if !self.shared.instrument {
            let mut at = 0usize;
            for event in events {
                let frame = (event.frame as usize).min(frames);
                if frame > at {
                    let len = frame - at;
                    if !self.process_effect(&input[at * self.channels..], len) {
                        output.fill(0.0);
                        return;
                    }
                    audio::collect_main(
                        self.output.iter().map(Vec::as_slice),
                        self.channels,
                        len,
                        &mut output[at * self.channels..],
                    );
                    at = frame;
                }
                if let suhina_ipc::EventKind::Param { id, value } = event.kind {
                    self.set_global(id, value);
                }
            }
            let len = frames - at;
            if !self.process_effect(&input[at * self.channels..], len) {
                output.fill(0.0);
                return;
            }
            audio::collect_main(
                self.output.iter().map(Vec::as_slice),
                self.channels,
                len,
                &mut output[at * self.channels..],
            );
        } else {
            for channel in &mut self.mix {
                channel[..frames].fill(0.0);
            }
            let mut at = 0usize;
            for event in events {
                let frame = (event.frame as usize).min(frames);
                if frame > at {
                    self.render_segment(at, frame);
                    at = frame;
                }
                match event.kind {
                    suhina_ipc::EventKind::NoteOn { channel, key, velocity } => {
                        self.note_on(event.note, channel, key, velocity);
                    }
                    suhina_ipc::EventKind::NoteOff { channel, key, .. } => {
                        self.note_off(event.note, channel, key);
                    }
                    suhina_ipc::EventKind::Expression { kind, value } => {
                        self.expression(event.note, kind, value);
                    }
                    suhina_ipc::EventKind::Controller { channel, number, .. } if number == ALL_NOTES_OFF => {
                        self.all_notes_off(channel);
                    }
                    suhina_ipc::EventKind::Param { id, value } => self.set_global(id, value),
                    _ => {}
                }
            }
            self.render_segment(at, frames);
            audio::collect_main(self.mix.iter().map(Vec::as_slice), self.channels, frames, output);
        }
        for sample in output.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
    }
}

/// The labels of the program's groups as the source wrote them, keyed by the sanitized segment
/// a Faust path holds (`hgroup("Osc 1")` becomes `Osc_1` in a path). A path keeps only the
/// sanitized form, so the panel and automation lanes read the label from here.
fn group_labels(source: &[u8]) -> HashMap<String, String> {
    fn ident_start(byte: u8) -> bool {
        byte.is_ascii_alphabetic() || byte == b'_'
    }
    fn ident(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_'
    }
    fn sanitize(label: &str) -> String {
        label.chars().map(|c| if c == '/' || " #*,?[]{}()".contains(c) { '_' } else { c }).collect()
    }
    let mut labels = HashMap::new();
    let mut at = 0;
    while let Some(&byte) = source.get(at) {
        match byte {
            b'/' if source.get(at + 1) == Some(&b'/') => {
                at += 2;
                while source.get(at).is_some_and(|&b| b != b'\n') {
                    at += 1;
                }
            }
            b'/' if source.get(at + 1) == Some(&b'*') => {
                at += 2;
                let mut depth = 1usize;
                while let Some(&b) = source.get(at) {
                    match (b, source.get(at + 1)) {
                        (b'/', Some(b'*')) => {
                            depth += 1;
                            at += 2;
                        }
                        (b'*', Some(b'/')) => {
                            depth -= 1;
                            at += 2;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => at += 1,
                    }
                }
            }
            b'"' => {
                at += 1;
                while let Some(&b) = source.get(at) {
                    match b {
                        b'\\' => at += 2,
                        b'"' => {
                            at += 1;
                            break;
                        }
                        _ => at += 1,
                    }
                }
            }
            b if ident_start(b) => {
                let start = at;
                while source.get(at).is_some_and(|&b| ident(b)) {
                    at += 1;
                }
                if source.get(start..at).is_some_and(|name| matches!(name, b"hgroup" | b"vgroup" | b"tgroup")) {
                    while source.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
                        at += 1;
                    }
                    if source.get(at) == Some(&b'(') {
                        at += 1;
                        while source.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
                            at += 1;
                        }
                        if source.get(at) == Some(&b'"') {
                            let start = at + 1;
                            at += 1;
                            while let Some(&b) = source.get(at) {
                                match b {
                                    b'\\' => at += 2,
                                    b'"' => break,
                                    _ => at += 1,
                                }
                            }
                            if let Some(raw) = source.get(start..at) {
                                let label = String::from_utf8_lossy(raw);
                                labels.insert(sanitize(&label), label.into_owned());
                            }
                            at = at.saturating_add(1).min(source.len());
                        }
                    }
                }
            }
            _ => at += 1,
        }
    }
    labels
}

/// The parameters a compiled program declares, with ids stable for a given path. The frequency
/// and gate of an instrument are marked as the notes' own and hidden from the panel.
fn slots(dsp: &Dsp, voice: Option<&VoiceParams>, groups: &HashMap<String, String>) -> Vec<Slot> {
    let mut used = HashSet::new();
    let mut slots: Vec<Slot> = dsp
        .params()
        .map(|param| {
            let mut id = fnv1a32(param.path.as_bytes());
            while !used.insert(id) {
                id = id.wrapping_add(1);
            }
            let (_, name) = param.path.rsplit_once('/').unwrap_or(("", param.path.as_str()));
            let read_only = !param.kind.is_writable();
            let steps = if matches!(param.kind, ParamKind::Button | ParamKind::CheckButton) { 1 } else { 0 };
            let hidden =
                param.metadata.iter().any(|(key, value)| key.eq_ignore_ascii_case("hidden") && value.trim() == "1");
            let own = voice.is_some_and(|voice| {
                voice.freq.as_ref().is_some_and(|freq| param.path == freq.path)
                    || param.path == voice.gate
                    || voice.velocity.as_ref().is_some_and(|velocity| param.path == velocity.path)
                    || voice.pressure.as_ref().is_some_and(|pressure| param.path == pressure.path)
                    || voice.timbre.as_ref().is_some_and(|timbre| param.path == timbre.path)
            });
            Slot {
                id,
                path: param.path.clone(),
                name: if param.label.is_empty() { name.to_owned() } else { param.label.clone() },
                // The panel shows the parameter's own name; a repeated one, further down, also
                // shows its group so two controls of one label stay apart.
                group: String::new(),
                min: param.min,
                max: param.max,
                default: param.init,
                steps,
                read_only,
                voice: own,
                hidden,
                value: AtomicU64::new(param.init.to_bits()),
            }
        })
        .collect();
    let mut repeated: HashMap<String, usize> = HashMap::new();
    for slot in &slots {
        *repeated.entry(slot.name.clone()).or_default() += 1;
    }
    for slot in &mut slots {
        if repeated.get(&slot.name).copied().unwrap_or(0) > 1 {
            // The path starts with the program's own root, which is the file's name; the group
            // is what follows it, up to the label.
            let group = slot
                .path
                .rsplit_once('/')
                .map(|(group, _)| group)
                .unwrap_or("")
                .split('/')
                .filter(|part| !part.is_empty())
                .skip(1)
                .map(|part| groups.get(part).map(String::as_str).unwrap_or(part))
                .collect::<Vec<_>>()
                .join(" / ");
            if !group.is_empty() {
                slot.group = group;
            }
        }
    }
    slots
}

/// Whether a compiled program's JSON UI tree has a soundfile control, including one an
/// imported file declares.
fn compiled_uses_soundfile(json: &str) -> bool {
    let compact: String = json.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("\"type\":\"soundfile\"")
}

/// Whether `source` calls `soundfile(...)` outside its comments and strings. faust-rs has no
/// soundfile loader, so a program that calls it would read a null sound and can take the host
/// down on its first block; the host refuses the program instead.
fn uses_soundfile(source: &[u8]) -> bool {
    fn ident_start(byte: u8) -> bool {
        byte.is_ascii_alphabetic() || byte == b'_'
    }
    fn ident(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_'
    }
    let bytes = source;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at += 2;
                while bytes.get(at).is_some_and(|&b| b != b'\n') {
                    at += 1;
                }
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at += 2;
                let mut depth = 1usize;
                while let Some(&b) = bytes.get(at) {
                    match (b, bytes.get(at + 1)) {
                        (b'/', Some(b'*')) => {
                            depth += 1;
                            at += 2;
                        }
                        (b'*', Some(b'/')) => {
                            depth -= 1;
                            at += 2;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => at += 1,
                    }
                }
            }
            b'"' => {
                at += 1;
                while let Some(&b) = bytes.get(at) {
                    match b {
                        b'\\' => at += 2,
                        b'"' => {
                            at += 1;
                            break;
                        }
                        _ => at += 1,
                    }
                }
            }
            b if ident_start(b) => {
                let start = at;
                while bytes.get(at).is_some_and(|&b| ident(b)) {
                    at += 1;
                }
                if bytes.get(start..at).is_some_and(|name| name == b"soundfile") {
                    let mut next = at;
                    while bytes.get(next).is_some_and(|b| b.is_ascii_whitespace()) {
                        next += 1;
                    }
                    if bytes.get(next) == Some(&b'(') {
                        return true;
                    }
                }
            }
            _ => at += 1,
        }
    }
    false
}

/// Compiles `path` with the fastest backend that takes it. The Cranelift JIT runs a polyphonic
/// instrument several times faster than the interpreter, whose per-voice cost can overrun a block
/// ([ADR 0043](../../../docs/decisions/0043-faust-devices.md) › Which backend); a program the JIT
/// refuses, its lowering still moving, falls back to the interpreter.
fn compile_factory(path: &str, import_dirs: Vec<PathBuf>) -> Result<Factory, String> {
    let options = |backend| {
        let mut compile = CompileOptions::for_backend(backend);
        compile.import_dirs = import_dirs.clone();
        compile
    };
    match Factory::from_file(path, &options(Backend::Cranelift)) {
        Ok(factory) => Ok(factory),
        Err(jit) => {
            suhina_plugins::trace!("faust: the Cranelift backend refused {path}: {jit}; using the interpreter");
            Factory::from_file(path, &options(Backend::Interp))
                .map_err(|interpreted| format!("{interpreted} (the Cranelift backend: {jit})"))
        }
    }
}

/// The folders `import(...)` searches: `FAUST_LIB`, the folders beside the host, and the usual
/// install folders. The packaged set is `faust/` beside the host; its `dx7/` folder holds the
/// libraries that `all.lib` and `stdfaust.lib` import by their installed names.
fn import_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("FAUST_LIB") {
        let dir = PathBuf::from(dir);
        dirs.push(dir.join("dx7"));
        dirs.push(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(folder) = exe.parent()
    {
        for root in [folder.join("faust"), folder.join("share").join("faust")] {
            dirs.push(root.join("dx7"));
            dirs.push(root);
        }
        // A macOS bundle keeps the libraries in Contents/Resources, beside Contents/MacOS where
        // the host runs; the set there is signed with the bundle.
        if let Some(contents) = folder.parent() {
            let root = contents.join("Resources").join("faust");
            dirs.push(root.join("dx7"));
            dirs.push(root);
        }
    }
    // A development build reads the checked-in set; a release carries it beside the host.
    #[cfg(debug_assertions)]
    {
        let packaged = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party/faust-libraries");
        dirs.push(packaged.join("dx7"));
        dirs.push(packaged);
    }
    for folder in ["/opt/homebrew/share/faust", "/usr/local/share/faust", "/usr/share/faust"] {
        let folder = PathBuf::from(folder);
        dirs.push(folder.join("dx7"));
        dirs.push(folder);
    }
    for variable in ["HOME", "USERPROFILE"] {
        if let Some(home) = std::env::var_os(variable) {
            let folder = PathBuf::from(home).join(".local").join("share").join("faust");
            dirs.push(folder.join("dx7"));
            dirs.push(folder);
        }
    }
    dirs.retain(|dir| dir.is_dir());
    dirs
}

/// FNV-1a, 64 bit: the source identity in the state.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// FNV-1a, 32 bit: a parameter's stable id.
fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5u32;
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group label at the end of the source, or one the scanner thinks is still open at a
    /// trailing backslash, must not slice past the bytes.
    #[test]
    fn a_group_label_at_the_end_of_the_source_does_not_panic() {
        let labels = group_labels(b"hgroup(\"Osc 1\", _)");
        assert_eq!(labels.get("Osc_1").map(String::as_str), Some("Osc 1"));
        // The scanner must not slice past a trailing backslash the compiler may read otherwise.
        let _ = group_labels(b"hgroup(\"Osc 1\\");
        let _ = group_labels(b"hgroup(\"Osc 1\\\"");
        let _ = uses_soundfile(b"process = soundfile(\"x\\");
    }

    /// The host's own compiler path starts with the Cranelift JIT: the interpreter's per-voice
    /// cost runs a polyphonic instrument past its block.
    #[test]
    fn the_host_compiles_with_the_cranelift_jit() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/faust-gain.dsp");
        let factory = compile_factory(&path.display().to_string(), import_dirs()).unwrap();
        assert_eq!(factory.backend(), Backend::Cranelift);
    }

    /// The packaged folder alone, with its `dx7/` folder, compiles every shipped aggregator: a
    /// machine's installed Faust set must not fill a gap in the vendored files.
    #[test]
    fn the_packaged_libraries_are_self_contained() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../third_party/faust-libraries");
        for name in ["faust-all.dsp", "faust-dattorro.dsp"] {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name);
            if let Err(error) = compile_factory(&path.display().to_string(), vec![root.join("dx7"), root.clone()]) {
                panic!("{name}: {error}");
            }
        }
    }
}
