// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO modulation mappings: an LFO device on a channel driving parameters of native devices and
//! hosted plug-ins on the same channel (`docs/spec/lfo.md`). A mapping names its source and target
//! devices by id, so it follows a device when it moves within the channel's top-level chain.

use crate::{Channel, Device, DeviceId, DeviceKind, Project};

/// Most modulation mappings one project keeps.
pub const MAX_MODULATIONS: usize = 1024;

/// Most modulation mappings one channel plays (and therefore may hold).
pub const MAX_CHANNEL_MODULATIONS: usize = 64;

/// The most mappings one LFO device can hold (the eight mapping slots).
pub const MAX_LFO_MAPPINGS: usize = 8;

/// One LFO mapping: `source` drives parameter `param` of `target` over the given part of the
/// parameter's 0..1 travel, in mapping slot `slot` (1 to 8).
#[derive(Debug, Clone, PartialEq)]
pub struct ModulationMapping {
    /// The LFO device on the channel.
    pub source: DeviceId,
    /// The device on the same channel whose parameter it drives.
    pub target: DeviceId,
    /// The LFO's mapping slot, 1 to 8.
    pub slot: u8,
    /// The target parameter's stable id (a built-in or `.sd` parameter id, or a plug-in
    /// parameter id in decimal).
    pub param: String,
    /// Positions on the parameter's 0..1 travel; `min > max` inverts the mapping.
    pub min: f64,
    pub max: f64,
    /// Bipolar swings symmetrically around the base value across `max - min`; unipolar adds the
    /// `min..max` span directly.
    pub bipolar: bool,
}

impl ModulationMapping {
    /// Whether its range is finite and inside the target's 0..1 travel.
    pub fn valid_range(&self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && (0.0..=1.0).contains(&self.min)
            && (0.0..=1.0).contains(&self.max)
    }

    /// Whether its slot is one of the eight mapping slots (1 to 8).
    pub fn valid_slot(&self) -> bool {
        (1..=MAX_LFO_MAPPINGS as u8).contains(&self.slot)
    }

    /// Whether its parameter id is a non-blank text of bounded length.
    pub fn valid_param(&self) -> bool {
        !self.param.trim().is_empty() && self.param.len() <= 128
    }
}

/// The top-level device named `id` on `channel`, if there is one.
fn top_level(channel: &Channel, id: DeviceId) -> Option<(usize, &Device)> {
    id.is_some().then(|| channel.devices.iter().enumerate().find(|(_, d)| d.id == id)).flatten()
}

/// Whether `device` can be a modulation target: a built-in device other than an LFO, a `.sd`
/// graph or a hosted plug-in (VST3, AU/AUv3, CLAP, VST2 or Faust). A device group is not a
/// target (its branches hold their own devices), and an imported placeholder cannot be mapped.
pub fn modulation_target(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => id != "lfo",
        DeviceKind::Sd
        | DeviceKind::Clap { .. }
        | DeviceKind::Vst3 { .. }
        | DeviceKind::Vst2 { .. }
        | DeviceKind::Au { .. }
        | DeviceKind::Au3 { .. }
        | DeviceKind::Faust { .. } => true,
        DeviceKind::Foreign { .. } | DeviceKind::Group(_) => false,
    }
}

/// Whether `device` is a hosted plug-in whose parameter ids are decimal numbers.
fn is_hosted_plugin(device: &Device) -> bool {
    matches!(
        device.kind,
        DeviceKind::Clap { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Faust { .. }
    )
}

/// Whether `device` can be a modulation source: the built-in LFO effect.
pub fn modulation_source(device: &Device) -> bool {
    matches!(&device.kind, DeviceKind::Builtin(id) if id == "lfo")
}

/// The channel and top-level device holding `id`, when `id` is a top-level device of a channel.
pub fn top_level_device(project: &Project, id: DeviceId) -> Option<(&Channel, &Device)> {
    project
        .channels
        .iter()
        .find_map(|channel| channel.devices.iter().find(|d| d.id == id && id.is_some()).map(|device| (channel, device)))
}

impl Project {
    /// Drops modulation mappings whose source or target device is gone, was moved out of the
    /// channel's top-level chain, or is no longer a valid LFO/target; keeps at most one
    /// mapping per source slot and one source per target parameter. The session runs this after
    /// every edit, so removing, moving or grouping a mapped device takes its mappings with it.
    pub fn drop_lost_modulations(&mut self) {
        if self.modulations.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.modulations);
        for mut mapping in old {
            if self.modulations.len() >= MAX_MODULATIONS {
                break;
            }
            if let Some((_, target)) = top_level_device(self, mapping.target)
                && is_hosted_plugin(target)
                && let Ok(id) = mapping.param.trim().parse::<u32>()
            {
                mapping.param = id.to_string();
            }
            if !mapping.source.is_some()
                || !mapping.target.is_some()
                || mapping.source == mapping.target
                || !mapping.valid_slot()
                || !mapping.valid_range()
                || !mapping.valid_param()
            {
                continue;
            }
            let Some((source_channel, source)) = top_level_device(self, mapping.source) else { continue };
            let Some((target_channel, target)) = top_level_device(self, mapping.target) else { continue };
            if source_channel.id != target_channel.id || !modulation_source(source) || !modulation_target(target) {
                continue;
            }
            if self.modulations.iter().any(|m| m.source == mapping.source && m.slot == mapping.slot)
                || self.modulations.iter().any(|m| m.target == mapping.target && m.param == mapping.param)
            {
                continue;
            }
            self.modulations.push(mapping);
        }
    }
}

/// Why `project`'s modulation mappings are invalid, if any.
pub(crate) fn validate_modulations(project: &Project) -> Vec<crate::ValidationError> {
    let mut errors = Vec::new();
    if project.modulations.len() > MAX_MODULATIONS {
        errors.push(crate::ValidationError::TooManyModulations(project.modulations.len()));
    }
    let mut slots = std::collections::HashSet::new();
    let mut targets = std::collections::HashSet::new();
    let mut channels: std::collections::HashMap<crate::ChannelId, usize> = std::collections::HashMap::new();
    for (index, mapping) in project.modulations.iter().take(MAX_MODULATIONS).enumerate() {
        let source = top_level_device(project, mapping.source);
        let target = top_level_device(project, mapping.target);
        let valid_devices = source.zip(target).is_some_and(|((sc, s), (tc, t))| {
            sc.id == tc.id
                && mapping.source != mapping.target
                && modulation_source(s)
                && modulation_target(t)
                && target_exists(sc, mapping)
        });
        if !valid_devices || !mapping.valid_slot() || !mapping.valid_range() || !mapping.valid_param() {
            errors.push(crate::ValidationError::BadModulation { index });
            continue;
        }
        if let Some((channel, _)) = source {
            let count = channels.entry(channel.id).or_default();
            *count += 1;
            if *count == MAX_CHANNEL_MODULATIONS + 1 {
                errors.push(crate::ValidationError::TooManyChannelModulations { channel: channel.id, count: *count });
            }
        }
        if !slots.insert((mapping.source, mapping.slot)) {
            errors.push(crate::ValidationError::BadModulation { index });
        }
        let target = top_level_device(project, mapping.target).map(|(_, device)| device);
        let param = target
            .filter(|device| is_hosted_plugin(device))
            .and_then(|_| mapping.param.trim().parse::<u32>().ok())
            .map_or_else(|| mapping.param.clone(), |id| id.to_string());
        if !targets.insert((mapping.target, param)) {
            errors.push(crate::ValidationError::BadModulation { index });
        }
    }
    errors
}

fn target_exists(channel: &Channel, mapping: &ModulationMapping) -> bool {
    top_level(channel, mapping.target).is_some_and(|(_, d)| modulation_target(d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChannelId, ChannelRole, DeviceId};

    fn channel() -> Channel {
        let mut lfo = Device::new("LFO", DeviceKind::Builtin("lfo".into()));
        lfo.id = DeviceId(1);
        let mut utility = Device::new("Utility", DeviceKind::Builtin("utility".into()));
        utility.id = DeviceId(2);
        Channel {
            id: ChannelId(1),
            name: "C".into(),
            role: ChannelRole::Regular,
            volume: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            cue: false,
            output: None,
            sends: Vec::new(),
            devices: vec![lfo, utility],
            automation: Vec::new(),
            extensions: Default::default(),
        }
    }

    fn mapping(param: &str, slot: u8) -> ModulationMapping {
        ModulationMapping {
            source: DeviceId(1),
            target: DeviceId(2),
            slot,
            param: param.into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        }
    }

    #[test]
    fn one_channel_holds_at_most_64_modulation_mappings() {
        let mut channel = channel();
        channel.devices[1].id = DeviceId(10);
        for id in 2..=9 {
            let mut lfo = Device::new("LFO", DeviceKind::Builtin("lfo".into()));
            lfo.id = DeviceId(id);
            channel.devices.push(lfo);
        }
        let mut project = Project { channels: vec![channel], ..Project::default() };
        let mapping = |slot_source: u32, slot: u8, param: String| ModulationMapping {
            source: DeviceId(slot_source),
            target: DeviceId(10),
            slot,
            param,
            min: 0.0,
            max: 1.0,
            bipolar: true,
        };
        for index in 0..MAX_CHANNEL_MODULATIONS {
            project.modulations.push(mapping(1 + (index / 8) as u32, (index % 8 + 1) as u8, format!("p{index}")));
        }
        assert_eq!(super::validate_modulations(&project), Vec::new(), "64 mappings on one channel validate");
        project.modulations.push(mapping(9, 1, "p64".into()));
        let errors = super::validate_modulations(&project);
        assert!(
            errors.contains(&crate::ValidationError::TooManyChannelModulations { channel: ChannelId(1), count: 65 }),
            "{errors:?}"
        );
    }

    #[test]
    fn stale_and_duplicate_mappings_are_dropped() {
        let mut project = Project { channels: vec![channel()], ..Project::default() };
        project.modulations = vec![
            mapping("gain", 1),
            mapping("gain", 2),    // same target parameter twice: dropped
            mapping("balance", 1), // same source slot twice: dropped
            mapping("balance", 2),
            ModulationMapping { target: DeviceId(99), ..mapping("width", 3) },
            ModulationMapping { min: 2.0, ..mapping("width", 4) },
        ];
        project.drop_lost_modulations();
        let params: Vec<&str> = project.modulations.iter().map(|m| m.param.as_str()).collect();
        assert_eq!(params, ["gain", "balance"]);
        // Valid mappings pass validation; a slot outside 1..8 fails it.
        assert_eq!(super::validate_modulations(&project), Vec::new());
        project.modulations.push(mapping("width", 9));
        assert!(!super::validate_modulations(&project).is_empty());

        // An imported placeholder cannot be a target, and stale mappings to it are dropped.
        let mut foreign = Device::new("Placeholder", DeviceKind::Foreign { format: "amxd".into(), id: "x".into() });
        foreign.id = DeviceId(3);
        assert!(!modulation_target(&foreign));
        project.modulations.clear();
        project.channels[0].devices.push(foreign);
        project.modulations.push(ModulationMapping { target: DeviceId(3), param: "x".into(), ..mapping("x", 1) });
        assert!(!super::validate_modulations(&project).is_empty());
        project.drop_lost_modulations();
        assert!(project.modulations.is_empty());
    }
}

#[cfg(test)]
mod canonical_tests {
    use super::*;
    use crate::{ChannelId, ChannelRole};

    #[test]
    fn plugin_parameter_ids_are_canonicalized_when_mappings_are_pruned() {
        let mut lfo = Device::new("LFO", DeviceKind::Builtin("lfo".into()));
        lfo.id = DeviceId(1);
        let mut plugin = Device::new("Plug", DeviceKind::Clap { id: "x".into() });
        plugin.id = DeviceId(2);
        let mut project = Project {
            channels: vec![Channel {
                id: ChannelId(1),
                name: "C".into(),
                role: ChannelRole::Regular,
                volume: 1.0,
                pan: 0.0,
                mute: false,
                solo: false,
                cue: false,
                output: None,
                sends: Vec::new(),
                devices: vec![lfo, plugin],
                automation: Vec::new(),
                extensions: Default::default(),
            }],
            ..Project::default()
        };
        let mapping = |param: &str| ModulationMapping {
            source: DeviceId(1),
            target: DeviceId(2),
            slot: 1,
            param: param.into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        };
        project.modulations = vec![mapping("07"), mapping("7")];
        project.drop_lost_modulations();
        assert_eq!(project.modulations.len(), 1);
        assert_eq!(project.modulations[0].param, "7");
        // Leading and trailing whitespace canonicalizes the same as validation reads it, and a
        // blank parameter id is dropped instead of surviving as an inert mapping.
        project.modulations = vec![mapping(" 07 ")];
        project.drop_lost_modulations();
        assert_eq!(project.modulations.len(), 1);
        assert_eq!(project.modulations[0].param, "7");
        project.modulations = vec![mapping("   ")];
        project.drop_lost_modulations();
        assert!(project.modulations.is_empty());
    }
}
