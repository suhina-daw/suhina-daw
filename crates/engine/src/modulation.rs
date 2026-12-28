// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO parameter modulation on a chain (`docs/spec/lfo.md`): each mapping adds a normalized
//! modulation delta to a target's base or automated value. Base values stay in the project and
//! automation lanes keep playing; the plan combines them in [`crate::automation::DeviceLanes`]
//! for built-in and `.sd` devices, or in [`crate::plugin_params::SlotParams`] for hosted plug-ins,
//! before sending effective values to devices. Changes are planned with the block's transport
//! context on an absolute beat-aligned grid (`MOD_STEP` frames' worth of beats), so the sound
//! does not depend on the block size. Nothing here allocates after the graph is built.

use suhina_device_api::{Device, ParamShape, ProcessContext, Scale, ShapeKind, Unit};
use suhina_dsp::lfo::{Lfo, LfoSettings, LfoWave, lfo_time_beats};
use suhina_model::{Channel, DeviceId, DeviceKind, Project};

use crate::PluginParams;
use crate::automation::DeviceLanes;
use crate::chain::{DeviceSlot, MAX_BLOCK};

/// Frames between modulation values inside a block (about 0.67 ms at 48 kHz).
pub(crate) const MOD_STEP: usize = 32;
/// Most LFO modulation mappings one chain plays; mappings past this are left out.
pub(crate) const MAX_CHAIN_MODULATIONS: usize = suhina_model::MAX_CHANNEL_MODULATIONS;

/// The LFO's own parameters by id, in the order [`Modulation`] reads them.
const PARAM_IDS: [&str; 13] = [
    "wave",
    "sync",
    "rate",
    "time",
    "depth",
    "offset",
    "phase",
    "delay",
    "attack",
    "smooth",
    "jitter",
    "hold",
    "retrigger",
];
const PARAM_COUNT: usize = PARAM_IDS.len();
const PARAM_RETRIGGER: usize = 12;

struct Source {
    /// The LFO device's index among the channel's stored top-level devices.
    position: usize,
    /// The LFO device's stable id, for carrying its running modulation state over graph swaps.
    device_id: DeviceId,
    /// The index of each of [`PARAM_IDS`] in the built LFO device's parameters, or `usize::MAX`.
    indices: [usize; PARAM_COUNT],
    /// Their defaults, used for a missing parameter.
    defaults: [f64; PARAM_COUNT],
    /// The parameter values this source reads, updated from live edits and automation changes.
    values: [f64; PARAM_COUNT],
    lfo: Lfo,
    /// Display-phase cycle position while stopped, kept in step with the device panel's live
    /// scope so modulation feedback, stopped modulation and the knob sweep share the same tick.
    visual_cycles: f64,
    /// The held stopped-display value while Hold is active, matching the device scope's held
    /// level rather than re-evaluating an ungated waveform.
    visual_held: Option<f64>,
    /// Frames processed while the transport has been stopped, for the stopped modulation grid.
    stopped_frames: u64,
    /// The last retrigger button state, so only its rising edge jumps the phase.
    last_retrigger: bool,
    /// A rising edge seen between audio blocks, consumed on the next transport span.
    retrigger_pending: bool,
}

impl Source {
    fn new(
        position: usize,
        device_id: DeviceId,
        indices: [usize; PARAM_COUNT],
        defaults: [f64; PARAM_COUNT],
        device: &dyn Device,
    ) -> Self {
        let mut values = defaults;
        for slot in 0..PARAM_COUNT {
            if indices[slot] != usize::MAX {
                values[slot] = device.param(indices[slot]).unwrap_or(defaults[slot]);
            }
        }
        let mut source = Self {
            position,
            device_id,
            indices,
            defaults,
            values,
            lfo: Lfo::new(LfoSettings::default()),
            visual_cycles: 0.0,
            visual_held: None,
            stopped_frames: 0,
            last_retrigger: false,
            retrigger_pending: false,
        };
        let settings = source.settings();
        source.lfo = Lfo::new(settings);
        source.visual_cycles = source.lfo.cycles();
        source.visual_held = settings.hold.then(|| source.lfo.value());
        source.last_retrigger = source.values[PARAM_RETRIGGER] >= 0.5;
        source
    }

    fn settings(&self) -> LfoSettings {
        LfoSettings {
            wave: LfoWave::from_index(self.values[0].max(0.0).round() as usize),
            synced: self.values[1] >= 0.5,
            rate_hz: self.values[2],
            cycle_beats: lfo_time_beats(self.values[3]),
            depth: self.values[4],
            offset: self.values[5],
            phase: self.values[6],
            delay: self.values[7],
            attack: self.values[8],
            smooth: self.values[9],
            jitter: self.values[10],
            hold: self.values[11] >= 0.5,
        }
    }

    /// Reads the device's current settings and retrigger edge. Settings that shift the phase
    /// move the stopped live-display accumulator so the scope and feedback change at once.
    fn prepare(&mut self, device: Option<&dyn Device>) {
        let Some(device) = device else {
            self.last_retrigger = false;
            return;
        };
        for slot in 0..PARAM_COUNT {
            let index = self.indices[slot];
            self.values[slot] = if index == usize::MAX {
                self.defaults[slot]
            } else {
                device.param(index).unwrap_or(self.defaults[slot])
            };
        }
        self.refresh();
    }

    /// Applies one automation change of a parameter of the LFO device, as the device will see
    /// it when its own run splits at the same frame.
    fn apply_change(&mut self, param: usize, value: f64) {
        if !value.is_finite() {
            return;
        }
        for slot in 0..PARAM_COUNT {
            if self.indices[slot] == param {
                if self.values[slot] != value {
                    self.values[slot] = value;
                    self.refresh();
                }
                return;
            }
        }
    }

    fn refresh(&mut self) {
        let settings = self.settings();
        let previous_phase = self.lfo.settings().phase;
        if settings.phase != previous_phase {
            let shift = settings.phase - previous_phase;
            if shift.is_finite() {
                self.visual_cycles += shift;
            }
        }
        self.lfo.set_settings(settings);
        let retrigger = self.values[PARAM_RETRIGGER] >= 0.5;
        if retrigger && !self.last_retrigger {
            self.retrigger_pending = true;
        }
        self.last_retrigger = retrigger;
    }

    /// Prepares one transport span: a pending retrigger jumps the cycle to the phase setting
    /// before the span's first sample, then hold/continuity state notes the span's position.
    fn begin_span(&mut self, beat: f64, playing: bool) {
        self.lfo.begin_block(beat, playing);
        if self.retrigger_pending {
            self.lfo.retrigger(beat);
            let settings = self.lfo.settings();
            self.visual_cycles = settings.phase;
            if !settings.hold {
                self.visual_held = None;
            }
            self.retrigger_pending = false;
        }
    }
}

/// What a mapping drives: a parameter index of a built-in or `.sd` device, or a host parameter
/// id of a hosted plug-in.
enum MappingTarget {
    Native { param: usize },
    Plugin { id: u32 },
}

fn same_mapping_target(a: &MappingTarget, b: &MappingTarget) -> bool {
    match (a, b) {
        (MappingTarget::Native { param: a }, MappingTarget::Native { param: b }) => a == b,
        (MappingTarget::Plugin { id: a }, MappingTarget::Plugin { id: b }) => a == b,
        _ => false,
    }
}

struct Mapping {
    source: usize,
    /// The LFO's mapping slot (1 to 8), for live range updates on the graph.
    lfo_slot: u8,
    /// The target device's slot in the chain.
    slot: usize,
    /// The target device's stable id, for carrying its applied delta across graph swaps.
    target_device: DeviceId,
    target: MappingTarget,
    min: f64,
    max: f64,
    bipolar: bool,
    /// The last normalized delta sent in this plan, `NaN` before the first.
    last: f64,
    /// The target input beat expected at the start of the next playing span for this mapping.
    expected_beat: Option<f64>,
}

impl Mapping {
    /// The normalized modulation delta at LFO output `output` (0 to 1): unipolar spans
    /// `min..max`; bipolar swings symmetrically around zero across `max - min`.
    fn delta(&self, output: f64) -> f64 {
        let u = output.clamp(0.0, 1.0);
        if self.bipolar { (u - 0.5) * (self.max - self.min) } else { self.min + (self.max - self.min) * u }
    }
}

/// Sends one normalized delta change to the target's effective-value plan. Returns whether it
/// was accepted; a full plan leaves the mapping's last value unchanged so a later frame retries it.
fn emit_delta(mapping: &Mapping, slots: &mut [DeviceSlot], lanes: &mut DeviceLanes, frame: usize, delta: f64) -> bool {
    match mapping.target {
        MappingTarget::Native { param } => lanes.push_modulation(frame, mapping.slot, param, delta),
        MappingTarget::Plugin { id } => {
            if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(mapping.slot) {
                plugin.params.push_modulation(id, frame, delta)
            } else {
                false
            }
        }
    }
}

/// Sets the normalized delta the panel's live feedback shows for `mapping` without sending
/// anything to its target. Never allocates.
fn set_feedback(mapping: &Mapping, slots: &mut [DeviceSlot], lanes: &mut DeviceLanes, delta: f64) {
    match mapping.target {
        MappingTarget::Native { param } => {
            lanes.set_modulation_feedback(mapping.slot, param, delta);
        }
        MappingTarget::Plugin { id } => {
            if let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(mapping.slot) {
                plugin.params.set_modulation_feedback(id, delta);
            }
        }
    }
}

/// The LFO modulation plan of one chain: its sources and its target mappings.
pub(crate) struct Modulation {
    sources: Vec<Source>,
    mappings: Vec<Mapping>,
}

impl Modulation {
    pub(crate) fn none() -> Self {
        Self { sources: Vec::new(), mappings: Vec::new() }
    }

    /// Carries the running LFO modulation state of the same devices from `old` onto this new
    /// plan when a graph is swapped, keeping free phases, fade clocks, hold and retrigger edges
    /// continuous across edits. Unchanged mappings keep their applied delta so a stopped target
    /// does not step to a new value. Never allocates.
    pub(crate) fn adopt(&mut self, old: &mut Self) {
        for source in &mut self.sources {
            let Some(old_source) = old.sources.iter_mut().find(|s| s.device_id == source.device_id) else {
                continue;
            };
            std::mem::swap(&mut source.lfo, &mut old_source.lfo);
            std::mem::swap(&mut source.visual_cycles, &mut old_source.visual_cycles);
            std::mem::swap(&mut source.visual_held, &mut old_source.visual_held);
            std::mem::swap(&mut source.stopped_frames, &mut old_source.stopped_frames);
            std::mem::swap(&mut source.last_retrigger, &mut old_source.last_retrigger);
            std::mem::swap(&mut source.retrigger_pending, &mut old_source.retrigger_pending);
        }
        let Self { sources, mappings } = self;
        let old_sources = &old.sources;
        let old_mappings = &old.mappings;
        for mapping in mappings.iter_mut() {
            let source_device = sources.get(mapping.source).map(|source| source.device_id);
            let Some(old_mapping) = old_mappings.iter().find(|candidate| {
                candidate.lfo_slot == mapping.lfo_slot
                    && candidate.target_device == mapping.target_device
                    && candidate.min == mapping.min
                    && candidate.max == mapping.max
                    && candidate.bipolar == mapping.bipolar
                    && same_mapping_target(&candidate.target, &mapping.target)
                    && old_sources.get(candidate.source).map(|source| source.device_id) == source_device
            }) else {
                continue;
            };
            mapping.last = old_mapping.last;
            mapping.expected_beat = old_mapping.expected_beat;
        }
    }

    /// Updates the range and polarity of the mapping from an LFO source device's slot, without
    /// rebuilding the plan. Resets its last delta so the next block sends the new effective value.
    /// Returns whether a mapping matched. Never allocates.
    pub(crate) fn set_range(&mut self, source: DeviceId, lfo_slot: u8, min: f64, max: f64, bipolar: bool) -> bool {
        if !min.is_finite() || !max.is_finite() || !(0.0..=1.0).contains(&min) || !(0.0..=1.0).contains(&max) {
            return false;
        }
        let mut matched = false;
        for mapping in &mut self.mappings {
            if mapping.lfo_slot == lfo_slot
                && self.sources.get(mapping.source).is_some_and(|state| state.device_id == source)
            {
                mapping.min = min;
                mapping.max = max;
                mapping.bipolar = bipolar;
                mapping.last = f64::NAN;
                matched = true;
            }
        }
        matched
    }

    /// Latches a retrigger rising edge reported as a live parameter edit, so a momentary press
    /// released between two audio blocks still triggers the mapped LFO.
    pub(crate) fn note_param_set(&mut self, position: usize, param: usize, value: f64) {
        let on = value.is_finite() && value >= 0.5;
        for source in &mut self.sources {
            if source.position == position && source.indices[PARAM_RETRIGGER] == param {
                if on && !source.last_retrigger {
                    source.retrigger_pending = true;
                }
                source.last_retrigger = on;
            }
        }
    }

    /// Builds the plan of `channel` from `project.modulations`, leaving out mappings whose
    /// devices are disabled, missing, moved off the top level of the chain, or not a supported
    /// target, and mappings past [`MAX_CHAIN_MODULATIONS`]. Native targets (built-ins and `.sd`
    /// graphs) are added to `lanes`; hosted plug-in targets get their shape and base in the
    /// plug-in slot's own parameter plan. Keeps automation lanes and base values separate;
    /// reserves room for the block's changes. Allocates: call off the audio thread.
    pub(crate) fn build(
        project: &Project,
        channel: &Channel,
        slots: &mut [DeviceSlot],
        positions: &[usize],
        lanes: &mut DeviceLanes,
        plugin_params: &PluginParams,
    ) -> Self {
        let mut plan = Self::none();
        // Keep a source for every runnable top-level LFO, even before its first mapping, so a
        // mapping added while it runs adopts its current phase, fade, hold and retrigger state.
        for (slot_index, _slot) in slots.iter().enumerate() {
            let Some(&position) = positions.get(slot_index) else { continue };
            let Some(stored) = channel.devices.get(position) else { continue };
            if !matches!(&stored.kind, DeviceKind::Builtin(id) if id == "lfo") || !stored.enabled {
                continue;
            }
            let Some(DeviceSlot::Device(device)) = slots.get(slot_index) else { continue };
            let info = device.info();
            let mut indices = [usize::MAX; PARAM_COUNT];
            let mut defaults = [0.0; PARAM_COUNT];
            for (index, id) in PARAM_IDS.iter().enumerate() {
                if let Some(found) = info.param_index(id)
                    && let Some(spec) = info.params.get(found)
                {
                    indices[index] = found;
                    defaults[index] = spec.default;
                }
            }
            plan.sources.push(Source::new(position, stored.id, indices, defaults, device.as_ref()));
        }
        let mut targets: Vec<(usize, usize)> = Vec::new();
        for mapping in &project.modulations {
            if plan.mappings.len() >= MAX_CHAIN_MODULATIONS {
                break;
            }
            let Some((source_position, source_stored)) = top_level(&channel.devices, mapping.source) else { continue };
            let Some((target_position, target_stored)) = top_level(&channel.devices, mapping.target) else { continue };
            if !matches!(&source_stored.kind, DeviceKind::Builtin(id) if id == "lfo")
                || !source_stored.enabled
                || !target_stored.enabled
            {
                continue;
            }
            let native_target = matches!(&target_stored.kind, DeviceKind::Builtin(id) if id != "lfo")
                || matches!(&target_stored.kind, DeviceKind::Sd);
            let plugin_target = matches!(
                &target_stored.kind,
                DeviceKind::Clap { .. }
                    | DeviceKind::Vst3 { .. }
                    | DeviceKind::Vst2 { .. }
                    | DeviceKind::Au { .. }
                    | DeviceKind::Au3 { .. }
                    | DeviceKind::Faust { .. }
            );
            if !native_target && !plugin_target {
                continue;
            }
            let Some(target_slot) = slot_for(positions, slots, target_position) else { continue };
            // Resolve the target's shape and monitor key before touching any plug-in state.
            enum ResolvedTarget {
                Native { slot: usize, param: usize, shape: ParamShape, base: f64, key: usize },
                Plugin { slot: usize, id: u32, shape: ParamShape, base: f64, key: usize, device_id: DeviceId },
            }
            let resolved = if native_target {
                let device = match slots.get(target_slot) {
                    Some(DeviceSlot::Device(device) | DeviceSlot::MidiDevice(device)) => device.as_ref(),
                    _ => continue,
                };
                let info = device.info();
                let Some(param) = info.param_index(&mapping.param) else { continue };
                let Some(spec) = info.params.get(param) else { continue };
                if !spec.is_modulatable() || !spec.min.is_finite() || !spec.max.is_finite() || spec.min >= spec.max {
                    continue;
                }
                let shape = spec.shape();
                let base = device.param(param).unwrap_or(spec.default).clamp(spec.min, spec.max);
                ResolvedTarget::Native { slot: target_slot, param, shape, base, key: param }
            } else {
                let key = match slots.get(target_slot) {
                    Some(DeviceSlot::Plugin(plugin)) => plugin.key,
                    _ => continue,
                };
                let Some(id) = crate::plugin_params::param_id(&mapping.param) else { continue };
                let Some(meta) = plugin_params.get(&key).and_then(|list| list.iter().find(|p| p.id == id)).copied()
                else {
                    continue;
                };
                if !meta.min.is_finite()
                    || !meta.max.is_finite()
                    || !meta.default.is_finite()
                    || !meta.value.is_finite()
                    || meta.min >= meta.max
                {
                    continue;
                }
                let shape = ParamShape {
                    kind: ShapeKind::Continuous(Scale::Linear),
                    min: meta.min,
                    max: meta.max,
                    default: meta.default,
                    unit: Unit::None,
                };
                let stored = target_stored
                    .params
                    .iter()
                    .rev()
                    .find(|p| crate::plugin_params::param_id(&p.id) == Some(id))
                    .map(|p| p.value)
                    .filter(|value| value.is_finite())
                    .unwrap_or(meta.value);
                ResolvedTarget::Plugin {
                    slot: target_slot,
                    id,
                    shape,
                    base: stored,
                    key: id as usize,
                    device_id: target_stored.id,
                }
            };
            let (slot, key) = match &resolved {
                ResolvedTarget::Native { slot, key, .. } | ResolvedTarget::Plugin { slot, key, .. } => (*slot, *key),
            };
            if targets.iter().any(|&(s, k)| s == slot && k == key) {
                continue;
            }
            let Some(source) = plan.sources.iter().position(|s| s.position == source_position) else { continue };
            match resolved {
                ResolvedTarget::Native { slot, param, shape, base, .. } => {
                    lanes.add_modulated(slot, param, target_stored.id, shape, base);
                    plan.mappings.push(Mapping {
                        source,
                        lfo_slot: mapping.slot,
                        slot,
                        target_device: target_stored.id,
                        target: MappingTarget::Native { param },
                        min: mapping.min,
                        max: mapping.max,
                        bipolar: mapping.bipolar,
                        last: f64::NAN,
                        expected_beat: None,
                    });
                }
                ResolvedTarget::Plugin { slot, id, shape, base, device_id, .. } => {
                    let Some(DeviceSlot::Plugin(plugin)) = slots.get_mut(slot) else { continue };
                    plugin.params.add_modulated(id, shape, base, device_id);
                    plan.mappings.push(Mapping {
                        source,
                        lfo_slot: mapping.slot,
                        slot,
                        target_device: device_id,
                        target: MappingTarget::Plugin { id },
                        min: mapping.min,
                        max: mapping.max,
                        bipolar: mapping.bipolar,
                        last: f64::NAN,
                        expected_beat: None,
                    });
                }
            }
            targets.push((slot, key));
        }
        if !plan.mappings.is_empty() {
            let changes = plan.mappings.len().saturating_mul(2 * (MAX_BLOCK / MOD_STEP + 2));
            lanes.reserve_modulation(changes);
        }
        plan
    }

    /// Plans the block's modulation deltas into `lanes` and the target plug-in slots: each
    /// source LFO advances across its transport spans, its own automation changes and each
    /// mapping's target transport spans, and each mapping gets a normalized delta at the target
    /// input beat's frame grid. While the source and target are stopped, the live display
    /// waveform drives the target and the monitor's feedback together; a stopped target still
    /// hearing a playing source's latency tail keeps its last received delta. Never allocates.
    pub(crate) fn plan(
        &mut self,
        lanes: &mut DeviceLanes,
        slots: &mut [DeviceSlot],
        positions: &[usize],
        context: &ProcessContext,
        frames: usize,
        sample_rate: f64,
    ) {
        if self.mappings.is_empty() && self.sources.is_empty() {
            return;
        }
        let frames = frames.min(MAX_BLOCK);
        if frames == 0 {
            return;
        }
        for slot in slots.iter_mut() {
            if let DeviceSlot::Plugin(plugin) = slot {
                plugin.params.begin_modulation_block();
            }
        }
        lanes.clear_modulation();
        let sample_rate = if sample_rate.is_finite() && sample_rate >= 1_000.0 { sample_rate } else { 48_000.0 };
        let Self { sources, mappings } = self;
        for (source_index, source) in sources.iter_mut().enumerate() {
            let source_slot = slot_for(positions, slots, source.position);
            {
                let device = source_slot.and_then(|slot| match slots.get(slot) {
                    Some(DeviceSlot::Device(device)) => Some(device.as_ref()),
                    _ => None,
                });
                source.prepare(device);
            }
            let span_count = source_slot.map_or(0, |slot| lanes.span_count(slot));
            let total_spans = span_count.max(1);
            let change_count = source_slot.map_or(0, |slot| lanes.slot_change_count(slot));
            let mut change_cursor = 0usize;
            for span_index in 0..total_spans {
                let (span_offset, span_frames, span_context) = if span_count > 0 {
                    let Some((from, to, context)) = source_slot.and_then(|slot| lanes.span_at(slot, span_index)) else {
                        break;
                    };
                    (from, to.saturating_sub(from).min(frames), context)
                } else {
                    (0, frames, *context)
                };
                if span_frames == 0 {
                    continue;
                }
                let source_tempo = span_context.tempo_or_default();
                let source_beats_per_frame = source_tempo / (60.0 * sample_rate);
                let span_beat = if span_context.beat.is_finite() { span_context.beat } else { 0.0 };
                let span_end = span_offset.saturating_add(span_frames);
                let mut local = 0usize;
                while local < span_frames {
                    let global_start = span_offset.saturating_add(local);
                    if let Some(slot_index) = source_slot {
                        while change_cursor < change_count {
                            let Some(change) = lanes.slot_change_at(slot_index, change_cursor) else { break };
                            if change.frame > global_start {
                                break;
                            }
                            source.apply_change(change.param, change.value);
                            change_cursor += 1;
                        }
                    }
                    let mut next_boundary = span_end;
                    if let Some(slot_index) = source_slot
                        && change_cursor < change_count
                        && let Some(change) = lanes.slot_change_at(slot_index, change_cursor)
                        && change.frame > global_start
                        && change.frame < next_boundary
                    {
                        next_boundary = change.frame;
                    }
                    for mapping in mappings.iter() {
                        if mapping.source != source_index {
                            continue;
                        }
                        let (_, next) = lanes.context_span(mapping.slot, global_start, span_end, context, sample_rate);
                        if next > global_start && next < next_boundary {
                            next_boundary = next;
                        }
                    }
                    if next_boundary <= global_start {
                        next_boundary = span_end;
                    }
                    let piece_frames =
                        next_boundary.saturating_sub(global_start).min(span_frames.saturating_sub(local));
                    if piece_frames == 0 {
                        break;
                    }
                    let piece_beat = if span_context.playing {
                        span_beat + local as f64 * source_beats_per_frame
                    } else {
                        span_beat
                    };
                    source.begin_span(piece_beat, span_context.playing);
                    let stopped_settings = source.lfo.settings();
                    let stopped_hold = stopped_settings.hold;
                    let stopped_output = if stopped_hold {
                        *source.visual_held.get_or_insert_with(|| stopped_settings.output_at(source.visual_cycles, 1.0))
                    } else {
                        source.visual_held = None;
                        stopped_settings.output_at(source.visual_cycles, 1.0)
                    };
                    let stopped_rate = if stopped_settings.synced {
                        source_tempo / 60.0 / stopped_settings.cycle_beats
                    } else {
                        stopped_settings.rate_hz
                    };
                    let stopped_rate = if stopped_rate.is_finite() && stopped_rate > 0.0 { stopped_rate } else { 1.0 };
                    let stopped_cycles = source.visual_cycles;
                    let stopped_frames = source.stopped_frames;
                    // The real target keeps the LFO's last running output through a latency tail
                    // while its source is still playing; while both are stopped, the live display
                    // waveform drives the target as well as the feedback.
                    let held_output = source.lfo.value();
                    let mut target_playing_tail = false;
                    for mapping_index in 0..mappings.len() {
                        let Some(mapping) = mappings.get_mut(mapping_index) else { continue };
                        if mapping.source != source_index {
                            continue;
                        }
                        let (target_context, _) = lanes.context_span(
                            mapping.slot,
                            global_start,
                            global_start + piece_frames,
                            context,
                            sample_rate,
                        );
                        if !target_context.playing {
                            if !span_context.playing {
                                if stopped_hold {
                                    let delta = mapping.delta(stopped_output);
                                    if (mapping.last.is_nan() || delta != mapping.last)
                                        && emit_delta(mapping, slots, lanes, global_start, delta)
                                    {
                                        mapping.last = delta;
                                    }
                                } else {
                                    if mapping.last.is_nan() {
                                        let delta = mapping.delta(stopped_settings.output_at(stopped_cycles, 1.0));
                                        if emit_delta(mapping, slots, lanes, global_start, delta) {
                                            mapping.last = delta;
                                        }
                                    }
                                    let mut frame = (MOD_STEP - (stopped_frames as usize % MOD_STEP)) % MOD_STEP;
                                    while frame < piece_frames {
                                        let cycles = stopped_cycles + frame as f64 / sample_rate * stopped_rate;
                                        let delta = mapping.delta(stopped_settings.output_at(cycles, 1.0));
                                        if delta != mapping.last
                                            && emit_delta(mapping, slots, lanes, global_start + frame, delta)
                                        {
                                            mapping.last = delta;
                                        }
                                        frame += MOD_STEP;
                                    }
                                }
                                if mapping.last.is_finite() {
                                    set_feedback(mapping, slots, lanes, mapping.last);
                                }
                                mapping.expected_beat = None;
                                continue;
                            }
                            // A running mapping keeps the exact last delta it sent (including
                            // through a latency tail); a new or range-edited mapping starts
                            // from the LFO's held output and is sent once.
                            if mapping.last.is_nan() {
                                let delta = mapping.delta(held_output);
                                if emit_delta(mapping, slots, lanes, global_start, delta) {
                                    mapping.last = delta;
                                }
                            }
                            set_feedback(mapping, slots, lanes, mapping.last);
                            mapping.expected_beat = None;
                            continue;
                        }
                        target_playing_tail |= !span_context.playing;
                        let target_tempo = target_context.tempo_or_default();
                        let target_beat = if target_context.beat.is_finite() { target_context.beat } else { 0.0 };
                        let frames_per_beat = 60.0 * sample_rate / target_tempo;
                        let step_beats = MOD_STEP as f64 / frames_per_beat;
                        let continuous =
                            mapping.expected_beat.is_some_and(|expected| (expected - target_beat).abs() <= 1e-4);
                        if mapping.last.is_nan() || !continuous {
                            let sample = source.lfo.sample(target_tempo, target_beat, true, 0, sample_rate);
                            let delta = mapping.delta(sample.value);
                            if delta != mapping.last && emit_delta(mapping, slots, lanes, global_start, delta) {
                                mapping.last = delta;
                            }
                        }
                        if step_beats > 0.0 && target_beat.is_finite() {
                            let ratio = target_beat / step_beats;
                            let rounded = ratio.round();
                            let mut k = if (ratio - rounded).abs() < 1e-6 {
                                rounded.max(0.0) as i64
                            } else {
                                ratio.ceil().max(0.0) as i64
                            };
                            for _ in 0..(MAX_BLOCK / MOD_STEP + 2) {
                                let grid_beat = k as f64 * step_beats;
                                let offset = (grid_beat - target_beat) * frames_per_beat;
                                if !offset.is_finite() || offset >= piece_frames as f64 {
                                    break;
                                }
                                if offset < -1.0 {
                                    k = k.saturating_add(1);
                                    continue;
                                }
                                let frame = offset.round().max(0.0) as usize;
                                if frame >= piece_frames {
                                    break;
                                }
                                let sample = source.lfo.sample(target_tempo, target_beat, true, frame, sample_rate);
                                let delta = mapping.delta(sample.value);
                                if delta != mapping.last
                                    && emit_delta(mapping, slots, lanes, global_start + frame, delta)
                                {
                                    mapping.last = delta;
                                }
                                k = k.saturating_add(1);
                            }
                        }
                        mapping.expected_beat =
                            Some(target_beat + piece_frames as f64 * target_tempo / (60.0 * sample_rate));
                        if mapping.last.is_finite() {
                            set_feedback(mapping, slots, lanes, mapping.last);
                        }
                    }
                    if span_context.playing {
                        source.visual_held = source.lfo.settings().hold.then(|| source.lfo.value());
                        source.lfo.advance(source_tempo, piece_beat, true, piece_frames, sample_rate);
                        source.visual_cycles = source.lfo.cycles();
                    } else {
                        if !stopped_settings.hold {
                            source.visual_held = None;
                            let rate = if stopped_settings.synced {
                                source_tempo / 60.0 / stopped_settings.cycle_beats
                            } else {
                                stopped_settings.rate_hz
                            };
                            let rate = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
                            source.visual_cycles += piece_frames as f64 / sample_rate * rate;
                        }
                        source.stopped_frames = source.stopped_frames.saturating_add(piece_frames as u64);
                        if target_playing_tail {
                            source.lfo.advance_playing_clock(piece_frames, sample_rate);
                        } else {
                            source.lfo.advance(source_tempo, span_context.beat, false, piece_frames, sample_rate);
                        }
                    }
                    local += piece_frames;
                }
            }
        }
    }
}

fn top_level(devices: &[suhina_model::Device], id: DeviceId) -> Option<(usize, &suhina_model::Device)> {
    id.is_some().then(|| devices.iter().enumerate().find(|(_, d)| d.id == id)).flatten()
}

fn slot_for(positions: &[usize], slots: &[DeviceSlot], position: usize) -> Option<usize> {
    let slot = positions.iter().position(|&p| p == position)?;
    slots.get(slot).map(|_| slot)
}

#[cfg(test)]
mod source_tests {
    use super::*;

    /// A synced retrigger edge on the first playing block keeps its offset through the block's
    /// begin_block calls instead of being cleared as a fresh playback start.
    #[test]
    fn a_synced_retrigger_at_playback_start_keeps_its_offset() {
        let settings =
            LfoSettings { wave: LfoWave::Sine, synced: true, cycle_beats: 1.0, phase: 0.25, ..LfoSettings::default() };
        let mut source = Source {
            position: 0,
            device_id: DeviceId(1),
            indices: [usize::MAX; PARAM_COUNT],
            defaults: [0.0; PARAM_COUNT],
            values: [0.0; PARAM_COUNT],
            lfo: Lfo::new(settings),
            visual_cycles: 0.0,
            visual_held: None,
            stopped_frames: 0,
            last_retrigger: true,
            retrigger_pending: true,
        };
        source.begin_span(2.6, true);
        let jumped = source.lfo.sample(120.0, 2.6, true, 0, 48_000.0);
        assert!((jumped.phase - 0.25).abs() < 1e-9, "retrigger at playback start lands at phase: {jumped:?}");
        source.lfo.advance(120.0, 2.6, true, 480, 48_000.0);
        let after = source.lfo.sample(120.0, 2.6, true, 0, 48_000.0);
        assert!(
            (after.phase - 0.25).abs() < 1e-9,
            "advance's begin_block keeps the retrigger offset through the block: {after:?}"
        );
    }
}
