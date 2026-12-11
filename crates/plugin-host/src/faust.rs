// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Faust devices in the plug-in host (ADR 0042): a `.dsp` is compiled with the pinned faust-rs
//! when the instance loads, its UI tree becomes the instance's parameters, and its DSP runs on
//! the instance's audio thread. The engine never sees faust-rs: it sends a `faust:<path>` spec
//! and audio blocks like any other hosted effect.
//!
//! The compiler runs on the control thread at load. Parameter changes arrive from the control
//! thread as atomics and are written to the DSP at the start of a block; audio processing takes
//! no lock and allocates nothing. A program that compiles but produces a non-finite sample has
//! that sample replaced with zero, like a plug-in's bad output.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};

use faust::{Backend, CompileOptions, Dsp, Factory, ParamKind};
use suhina_ipc::Served;
use suhina_plugins::ParamInfo;

use crate::audio;
use crate::hosted::HostedPlugin;

/// The version of the state envelope this module writes.
const STATE_VERSION: u8 = 1;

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
            automatable: !self.read_only,
            read_only: self.read_only,
            hidden: false,
        }
    }
}

/// What the control and audio sides share: the parameters and the request to re-apply them.
struct Shared {
    slots: Vec<Slot>,
    dirty: AtomicBool,
    sample_rate: AtomicI32,
    /// The `.dsp` source the ids and state belong to.
    source_hash: u64,
}

/// One instance, as the host's loop drives it.
pub(crate) struct FaustPlugin {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    wake_audio: suhina_ipc::ServeWaker,
    audio: std::thread::JoinHandle<()>,
}

impl FaustPlugin {
    /// Loads and compiles the program `spec` names (`faust:<path>`), then starts its audio thread.
    pub(crate) fn load(spec: &str, instance: u32, served: Served, sample_rate: f64) -> Result<Self, String> {
        let path = spec.strip_prefix("faust:").ok_or_else(|| format!("not a Faust device: {spec:?}"))?;
        let source = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
        let source_hash = fnv1a64(&source);
        let factory = Factory::from_file(path, &CompileOptions::for_backend(Backend::Interp))
            .map_err(|error| error.to_string())?;
        let dsp = factory.create_dsp_instance(sample_rate.round() as i32).map_err(|error| error.to_string())?;
        if dsp.get_num_outputs() == 0 {
            return Err(format!("{path}: the program has no outputs"));
        }
        let shared = Arc::new(Shared {
            slots: slots(&dsp),
            dirty: AtomicBool::new(false),
            sample_rate: AtomicI32::new(sample_rate.round() as i32),
            source_hash,
        });
        let channels = served.channels() as usize;
        let max_frames = served.max_frames() as usize;
        let block = FaustBlock::new(dsp, Arc::clone(&shared), channels, max_frames);
        let stop = Arc::new(AtomicBool::new(false));
        let wake_audio = served.waker().map_err(|error| error.to_string())?;
        let audio_stop = Arc::clone(&stop);
        let audio = std::thread::Builder::new()
            .name("faust audio".into())
            .spawn(move || {
                let _realtime = crate::real_time_thread();
                let mut served = served;
                audio::serve(instance, block, &mut served, &audio_stop);
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { shared, stop, wake_audio, audio })
    }
}

impl HostedPlugin for FaustPlugin {
    fn latency(&self) -> u32 {
        0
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
        let value = value.clamp(slot.min, slot.max);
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
        if count != self.shared.slots.len() || data.len() != 13 + count * 8 {
            return Err("the state has the wrong number of parameters".into());
        }
        for (index, slot) in self.shared.slots.iter().enumerate() {
            let start = 13 + index * 8;
            let Ok(bytes) = data[start..start + 8].try_into() else {
                return Err("not a Faust device state".into());
            };
            slot.value.store(f64::from_le_bytes(bytes).to_bits(), Ordering::Relaxed);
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
        if crate::audio_stopped(&stop, Some(&wake_audio), Some(&audio), crate::UNLOAD_WAIT) {
            let _ = audio.join();
        }
    }
}

/// The instance's audio processing: its compiled DSP and the buffers its channels are fed from.
struct FaustBlock {
    dsp: Dsp,
    shared: Arc<Shared>,
    channels: usize,
    max_frames: usize,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    rate: i32,
}

impl FaustBlock {
    fn new(dsp: Dsp, shared: Arc<Shared>, channels: usize, max_frames: usize) -> Self {
        let input = vec![vec![0.0; max_frames]; dsp.get_num_inputs()];
        let output = vec![vec![0.0; max_frames]; dsp.get_num_outputs()];
        let rate = shared.sample_rate.load(Ordering::Relaxed);
        Self { dsp, shared, channels, max_frames, input, output, rate }
    }

    /// Writes every parameter to the DSP, after a state load or a sample-rate change.
    fn apply(&mut self) {
        for slot in &self.shared.slots {
            if !slot.read_only {
                let value = f64::from_bits(slot.value.load(Ordering::Relaxed));
                let _ = self.dsp.set_param_value(&slot.path, value);
            }
        }
    }
}

impl audio::Block for FaustBlock {
    fn process(&mut self, input: &[f32], _events: &[suhina_ipc::Event], output: &mut [f32]) {
        let frames = input.len().checked_div(self.channels).unwrap_or(0).min(self.max_frames);
        if frames == 0 || self.output.is_empty() {
            output.fill(0.0);
            return;
        }
        let rate = self.shared.sample_rate.load(Ordering::Relaxed);
        if rate != self.rate {
            self.dsp.init(rate);
            self.rate = rate;
            self.apply();
            self.shared.dirty.store(false, Ordering::Relaxed);
        } else if self.shared.dirty.swap(false, Ordering::Relaxed) {
            self.apply();
        }

        audio::feed_main(input, self.channels, frames, self.input.iter_mut().map(Vec::as_mut_slice));
        {
            let inputs: Vec<&[f32]> = self.input.iter().map(|channel| &channel[..frames]).collect();
            let mut outputs: Vec<&mut [f32]> = self.output.iter_mut().map(|channel| &mut channel[..frames]).collect();
            if self.dsp.compute::<f32>(frames, &inputs, &mut outputs).is_err() {
                output.fill(0.0);
                return;
            }
        }
        audio::collect_main(self.output.iter().map(Vec::as_slice), self.channels, frames, output);
        for sample in output.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
    }
}

/// The parameters a compiled program declares, with ids stable for a given path.
fn slots(dsp: &Dsp) -> Vec<Slot> {
    let mut used = HashSet::new();
    dsp.params()
        .map(|param| {
            let mut id = fnv1a32(param.path.as_bytes());
            while !used.insert(id) {
                id = id.wrapping_add(1);
            }
            let (group, name) = param.path.rsplit_once('/').unwrap_or(("", param.path.as_str()));
            let read_only = !param.kind.is_writable();
            let steps = if matches!(param.kind, ParamKind::Button | ParamKind::CheckButton) { 1 } else { 0 };
            Slot {
                id,
                path: param.path.clone(),
                name: if param.label.is_empty() { name.to_owned() } else { param.label.clone() },
                group: group.to_owned(),
                min: param.min,
                max: param.max,
                default: param.init,
                steps,
                read_only,
                value: AtomicU64::new(param.init.to_bits()),
            }
        })
        .collect()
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
