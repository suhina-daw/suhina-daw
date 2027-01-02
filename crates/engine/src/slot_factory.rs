// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! [`SlotFactory`]: the one place a stored device becomes a running slot (#764 › 4). A chain
//! builds the devices at the top of a track with it, and a group the devices in its branches, so
//! a device behaves the same in both: its sample, its file, its automation lanes, its parameters
//! clamped and overlaid on the defaults, and its identity for graph swaps.

use suhina_device_api::{Device, Role};
use suhina_model::DeviceKind;

use crate::automation::DeviceLanes;
use crate::chain::DeviceSlot;
use crate::plugin::{PluginDevice, PluginSlot, Plugins};
use crate::plugin_params::SlotParams;

/// What builds a slot for a stored device, at the top of a chain or inside a group: the sample
/// rate, the decoded audio a Sampler plays, the files of file-backed devices, the plug-ins (their
/// slots and processors, by the keys of the channel's plug-in devices) and the tempo the lanes of
/// automated parameters are read at.
pub(crate) struct SlotFactory<'a> {
    pub(crate) sample_rate: u32,
    pub(crate) audio: &'a crate::AudioPool,
    pub(crate) assets: &'a crate::DeviceAssets,
    pub(crate) devices: &'a dyn suhina_device_sdk::DeviceFactory,
    pub(crate) plugins: &'a mut Plugins,
    pub(crate) keys: &'a [PluginDevice],
    pub(crate) channel: suhina_model::ChannelId,
    pub(crate) frames_per_beat: f64,
    /// The slots of the plug-ins inside the switched-off groups built so far, which never run
    /// ([`SlotFactory::keep_plugins`]); the chain keeps them.
    pub(crate) kept: Vec<DeviceSlot>,
}

/// A slot built for a stored device: the slot, its identity for graph swaps, its parameter
/// values, its latency and its manual sample slices.
pub(crate) struct Built {
    pub(crate) slot: DeviceSlot,
    pub(crate) id: String,
    pub(crate) values: Vec<f64>,
    pub(crate) latency: u32,
    pub(crate) slices: Option<std::sync::Arc<[f64]>>,
    pub(crate) edits: Option<std::sync::Arc<suhina_device_api::sample_edits::SampleEdits>>,
}

impl SlotFactory<'_> {
    /// The slot of the device at `path` on the channel (`[position]` at the top of a chain), or
    /// `None` for one that does not run: switched off, unknown, not compiling, or a plug-in that
    /// is not installed. A switched-off plug-in keeps its slot and process; instruments stay silent.
    /// The plug-ins inside a switched-off group keep a slot that never runs ([`Self::kept`]).
    /// `lanes` is the branch's, and `slot` the index the device takes there: the lanes of its
    /// automated parameters are added under it. Allocates.
    pub(crate) fn device(
        &mut self,
        stored: &suhina_model::Device,
        depth: usize,
        path: &[usize],
        (lanes, slot): (&mut DeviceLanes, usize),
    ) -> Option<Built> {
        if !stored.enabled
            && let DeviceKind::Group(group) = &stored.kind
        {
            self.keep_plugins(group, depth, path);
        }
        if matches!(
            stored.kind,
            DeviceKind::Clap { .. }
                | DeviceKind::Vst3 { .. }
                | DeviceKind::Vst2 { .. }
                | DeviceKind::Au { .. }
                | DeviceKind::Au3 { .. }
                | DeviceKind::Faust { .. }
        ) {
            let hosted = self.plugin(stored, path);
            if hosted.is_some() || !stored.is_external_instrument() {
                return hosted;
            }
        }
        if stored.is_missing_instrument()
            || stored.is_external_instrument()
            || (!stored.enabled && self.instrument(stored, depth, path))
        {
            return Some(Built {
                slot: DeviceSlot::Device(Box::new(crate::missing_instrument::MissingInstrument)),
                id: "silent-instrument".into(),
                values: Vec::new(),
                latency: 0,
                slices: None,
                edits: None,
            });
        }
        if !stored.enabled {
            return None;
        }
        match &stored.kind {
            DeviceKind::Builtin(id) => self.builtin(id, stored, lanes, slot),
            DeviceKind::Sd => self.sd(stored, lanes, slot),
            DeviceKind::Group(group) => self.group(stored, group, depth, path),
            _ => None,
        }
    }

    /// Classify a disabled device without taking any hosted processors from the next graph.
    /// Disabled instruments still consume notes; disabled effects are ordinary passthroughs.
    fn instrument(&self, stored: &suhina_model::Device, depth: usize, path: &[usize]) -> bool {
        if stored.is_missing_instrument() || stored.is_external_instrument() {
            return true;
        }
        match &stored.kind {
            DeviceKind::Builtin(id) => self
                .devices
                .create(id, f64::from(self.sample_rate), None)
                .is_some_and(|d| d.info().role == Role::Instrument),
            DeviceKind::Sd => stored
                .state
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok())
                .is_some_and(|graph| graph.role == suhina_device_sdk::DeviceRole::Instrument),
            DeviceKind::Group(group) if depth < suhina_model::MAX_DEVICE_GROUP_DEPTH => {
                group.drum_kit
                    || group.branches.iter().enumerate().take(suhina_model::MAX_DRUM_PADS).any(|(b, branch)| {
                        branch.devices.iter().enumerate().any(|(i, device)| {
                            let mut inner = path.to_vec();
                            inner.extend([b, i]);
                            self.instrument(device, depth + 1, &inner)
                        })
                    })
            }
            DeviceKind::Clap { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Faust { .. } => self
                .keys
                .iter()
                .find(|d| d.channel == self.channel && d.path == path)
                .and_then(|d| self.plugins.info.get(&d.key))
                .is_some_and(|info| info.instrument),
            _ => false,
        }
    }

    /// Keeps a slot that never runs for each plug-in inside `group`, a switched-off group at
    /// `path` (`depth` groups deep), in its nested groups, returns and effect returns too. A
    /// switched-off group has no slots of its own: without these, its plug-ins' processors went
    /// back with the graph it replaced and were dropped, and the group stayed silent once
    /// switched on again. Kept, a processor moves to its running slot with what it was sent, as
    /// at any edit, and goes back with the graph once its device is removed. Allocates.
    fn keep_plugins(&mut self, group: &suhina_model::DeviceGroup, depth: usize, path: &[usize]) {
        if depth >= suhina_model::MAX_DEVICE_GROUP_DEPTH {
            return;
        }
        for (b, branch) in group.branches.iter().enumerate().take(suhina_model::MAX_DRUM_PADS) {
            for (i, device) in branch.devices.iter().enumerate() {
                let mut inner = path.to_vec();
                inner.extend([b, i]);
                self.keep_plugin(device, depth, &inner);
            }
        }
        for (r, ret) in group.returns.iter().enumerate().take(suhina_model::MAX_RETURNS) {
            for (i, device) in ret.devices.iter().enumerate() {
                let mut inner = path.to_vec();
                inner.extend([suhina_model::MAX_DRUM_PADS + r, i]);
                self.keep_plugin(device, depth, &inner);
            }
        }
    }

    /// Keeps the hosted plug-in `device`, or the plug-ins of a nested group, at `path`.
    fn keep_plugin(&mut self, device: &suhina_model::Device, depth: usize, path: &[usize]) {
        match &device.kind {
            DeviceKind::Group(nested) => self.keep_plugins(nested, depth + 1, path),
            DeviceKind::Clap { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Faust { .. } => {
                if let Some(Built { slot: DeviceSlot::Plugin(mut slot), .. }) = self.plugin(device, path) {
                    slot.enabled = false;
                    self.kept.push(DeviceSlot::Plugin(slot));
                }
            }
            _ => {}
        }
    }

    /// A plug-in's slot, by its key: it takes its processor from the plug-ins, or waits for one.
    fn plugin(&mut self, stored: &suhina_model::Device, path: &[usize]) -> Option<Built> {
        let key = self.keys.iter().find(|d| d.channel == self.channel && d.path == path)?.key;
        let info = *self.plugins.info.get(&key)?;
        let slot = PluginSlot {
            keyed: false,
            song_delay: 0,
            key,
            processor: self.plugins.processors.remove(&key),
            instrument: info.instrument,
            note_instances: info.note_instances,
            latency: info.latency,
            enabled: stored.enabled,
            missed: 0,
            busy: 0,
            longest_us: 0,
            sent_at: None,
            late_followers: Box::default(),
            release: false,
            sounding: crate::plugin::Sounding::default(),
            pending_release: crate::plugin::Sounding::default(),
            released: PluginSlot::released_events(),
            params: SlotParams::holding(
                stored,
                self.frames_per_beat,
                self.plugins.steps.get(&key).map_or(&[][..], |ids| &ids[..]),
                self.plugins.held.get(&key).map_or(&[][..], |lanes| &lanes[..]),
            ),
        };
        let latency = if stored.enabled { info.latency } else { 0 };
        Some(Built {
            slot: DeviceSlot::Plugin(slot),
            id: format!("plugin:{key:016x}"),
            values: Vec::new(),
            latency,
            slices: None,
            edits: None,
        })
    }

    fn builtin(&self, id: &str, stored: &suhina_model::Device, lanes: &mut DeviceLanes, slot: usize) -> Option<Built> {
        let asset = crate::assets::stored_path(self.devices, id, stored.state.as_deref())
            .and_then(|path| self.assets.get(path));
        // Made at the renderer's rate, so nothing builds for 48 kHz and again here, and a Sampler
        // gets its stretch voices once, for this rate, when it is given its sample (#1402).
        let mut device = self.devices.create(id, f64::from(self.sample_rate), asset)?;
        if let Some(model) = stored.instrument_modal_profile() {
            // The device keeps an invalid model layer silent. Independent sample layers and
            // the persisted bytes remain available; never substitute another modal revision.
            let _ = device.load_model_state(model);
        }
        if let Some(continuation) = stored.instrument_continuation() {
            // A continuation that fails to load leaves held notes holding as before.
            let _ = device.load_continuation_state(
                continuation,
                stored.instrument_continuation_morph(),
                stored.instrument_hold_grains(),
            );
        }
        // What a chain gives a device that plays samples: the decoded sample, the manual slices
        // and the source corrections.
        let slices: Option<std::sync::Arc<[f64]>> = stored.sample_slices().map(std::sync::Arc::from);
        let edits = crate::assets::sample_edits(stored);
        if let Some(samples) = device.samples() {
            if let Some(source) = stored.sample_file().and_then(|file| self.audio.files.get(file)) {
                samples.load_shared_sample(source.sample_rate, source.channels, source.clone());
            }
            samples.load_sample_slices(slices.clone());
            samples.load_sample_edits(edits.clone());
        }
        let info = device.info().clone();
        let mut values: Vec<f64> = info.params.iter().map(|p| p.default).collect();
        for p in &stored.params {
            if let Some(slot) = info.param_index(&p.id).and_then(|i| values.get_mut(i)) {
                *slot = p.value;
            }
        }
        lanes.add(slot, device.as_ref(), &stored.automation, self.frames_per_beat);
        for (index, &value) in values.iter().enumerate() {
            // A parameter that follows a lane starts where the lane starts.
            device.set_param(index, lanes.initial(slot, index).unwrap_or(value));
        }
        // What each lane that plays reaches, for a device that builds something for some values
        // only (an EQ's spectral transform).
        for lane in stored.automation.iter().filter(|lane| lane.enabled) {
            let Some(index) = info.param_index(&lane.param) else { continue };
            let Some(param) = info.params.get(index).filter(|param| param.automatable) else { continue };
            let reached: Vec<f64> = lane.points.iter().map(|point| param.clamp(point.value)).collect();
            device.reachable(index, &reached);
        }
        device.built();
        device.reset();
        let latency = device.latency();
        // A built-in MIDI effect runs on the events, before the instrument (#678).
        let kind =
            if info.role == Role::MidiEffect { DeviceSlot::MidiDevice(device) } else { DeviceSlot::Device(device) };
        Some(Built {
            slot: kind,
            id: crate::chain::device_identity(id, stored, self.audio, self.devices, asset),
            values,
            latency,
            slices,
            edits,
        })
    }

    fn sd(&self, stored: &suhina_model::Device, lanes: &mut DeviceLanes, slot: usize) -> Option<Built> {
        let bytes = stored.state.as_deref()?;
        let text = std::str::from_utf8(bytes).ok()?;
        let graph = suhina_device_sdk::DeviceGraph::from_sd(text).ok()?;
        let mut samples = suhina_device_sdk::sample_resource::PreparedSamples::default();
        if let Some(source) = stored.sample_file().and_then(|file| self.audio.files.get(file)) {
            let asset = suhina_device_sdk::sample_resource::SampleAsset::new(
                source.clone(),
                source.sample_rate,
                source.channels,
            )
            .ok()?;
            samples.insert("sample", std::sync::Arc::new(asset)).ok()?;
        }
        let mut device = self.devices.graph_device(&graph, f64::from(self.sample_rate), samples).ok()?;
        let info = device.info().clone();
        lanes.add(slot, &device, &stored.automation, self.frames_per_beat);
        let mut values = Vec::with_capacity(info.params.len());
        for (index, parameter) in info.params.iter().enumerate() {
            let value = stored
                .params
                .iter()
                .find(|value| value.id == parameter.id)
                .map_or(parameter.default, |value| parameter.clamp(value.value));
            device.set_param(index, lanes.initial(slot, index).unwrap_or(value));
            values.push(value);
        }
        device.reset();
        let device: Box<dyn suhina_device_api::Device> = Box::new(device);
        let built =
            if info.role == Role::MidiEffect { DeviceSlot::MidiDevice(device) } else { DeviceSlot::Device(device) };
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        stored.sample_file().hash(&mut hasher);
        stored.sample_file().and_then(|file| self.audio.files.get(file)).map(std::sync::Arc::as_ptr).hash(&mut hasher);
        Some(Built {
            slot: built,
            id: format!("sd:{}:{:016x}", graph.id, hasher.finish()),
            values,
            latency: 0,
            slices: None,
            edits: None,
        })
    }
}
