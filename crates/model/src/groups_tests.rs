// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::{Channel, DeviceParam, Project};

fn builtin(id: &str) -> Device {
    Device::new(id, DeviceKind::Builtin(id.into()))
}

fn branch(devices: Vec<Device>) -> Branch {
    Branch { devices, ..Branch::new("B") }
}

fn group(branches: Vec<Branch>) -> Device {
    Device::group("Group", DeviceGroup::with_branches(branches))
}

fn project(devices: Vec<Device>) -> Project {
    let mut channel = Channel::new(ChannelId(1), "A");
    channel.devices = devices;
    Project { channels: vec![channel], ..Project::default() }
}

fn errors(devices: Vec<Device>) -> Vec<ValidationError> {
    project(devices).validate().err().unwrap_or_default()
}

#[test]
fn a_default_group_is_one_empty_branch_and_eight_macros() {
    let group = DeviceGroup::default();
    assert_eq!(group.branches.len(), 1);
    assert!(group.branches[0].devices.is_empty());
    assert_eq!(group.macros.len(), MACROS);
    assert_eq!(group.macros[7].name, "Macro 8");
    assert_eq!(errors(vec![Device::group("G", group)]), vec![]);
}

#[test]
fn paths_find_devices_at_every_depth() {
    let inner = group(vec![branch(vec![builtin("utility")]), branch(vec![builtin("limiter")])]);
    let outer = group(vec![branch(vec![]), branch(vec![builtin("compressor"), inner])]);
    let devices = vec![builtin("dj-eq"), outer];
    assert_eq!(device_at(&devices, &[0]).map(|d| d.name.as_str()), Some("dj-eq"));
    assert_eq!(device_at(&devices, &[1, 1, 0]).map(|d| d.name.as_str()), Some("compressor"));
    assert_eq!(device_at(&devices, &[1, 1, 1, 1, 0]).map(|d| d.name.as_str()), Some("limiter"));
    assert!(device_at(&devices, &[]).is_none());
    assert!(device_at(&devices, &[1, 1]).is_none(), "a path that ends at a branch");
    assert!(device_at(&devices, &[0, 0, 0]).is_none(), "stepping into a device that is not a group");
    assert!(device_at(&devices, &[1, 5, 0]).is_none());
    let mut devices = devices;
    if let Some(d) = device_at_mut(&mut devices, &[1, 1, 1, 0, 0]) {
        d.enabled = false;
    }
    assert_eq!(device_at(&devices, &[1, 1, 1, 0, 0]).map(|d| d.enabled), Some(false));
    let paths: Vec<Vec<usize>> = walk_devices(&devices).into_iter().map(|(p, _)| p).collect();
    assert_eq!(
        paths,
        vec![vec![0], vec![1], vec![1, 1, 0], vec![1, 1, 1], vec![1, 1, 1, 0, 0], vec![1, 1, 1, 1, 0]],
        "depth-first, a group before what it holds"
    );
    assert_eq!(count_devices(&devices), 6);
    assert_eq!(group_depth(&devices), 2);
    let g = devices[1].as_group().map(|g| g.device_at(&[1, 1, 1, 0]).map(|d| d.name.clone()));
    assert_eq!(g, Some(Some("limiter".into())));
}

#[test]
fn a_drum_kit_is_128_pads_that_each_play_their_note() {
    let mut branch = Branch::pad("Pad 1", 36);
    assert!(branch.plays(36, 0.5));
    assert!(!branch.plays(35, 0.5));
    assert!(!branch.plays(37, 0.5));
    branch.velocity_low = 20;
    branch.velocity_high = 100;
    assert!(branch.plays(36, 20.0 / 127.0));
    assert!(!branch.plays(36, 19.0 / 127.0));
    let mut ordinary = Branch::new("B");
    assert!(ordinary.plays(60, 0.001), "a positive velocity is at least one step");
    assert!(!ordinary.plays(60, 0.0), "zero is a release");
    ordinary.velocity_low = 2;
    assert!(!ordinary.plays(60, 0.001), "a branch above step 1 still filters it");
    let pads: Vec<Branch> = (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
    let device = Device::drum_kit("Kit", pads);
    assert_eq!(errors(vec![device.clone()]), vec![]);
    assert!(device.as_group().is_some_and(|g| g.drum_kit));
}

#[test]
fn a_fresh_pad_is_unused_until_a_setting_or_device_changes() {
    let fresh = |i: usize| {
        let key = i as u8;
        let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
        sampler.params = vec![DeviceParam::new("root", f64::from(key)), DeviceParam::new("playback", 1.0)];
        let mut pad = Branch::pad(format!("Pad {}", i + 1), key);
        pad.devices.push(sampler);
        pad
    };
    let pad = fresh(5);
    assert!(pad.is_unused_pad(5));
    assert!(!pad.is_unused_pad(4), "the index is the pad's place and note");
    let mut renamed = pad.clone();
    renamed.name = "Kick".into();
    assert!(!renamed.is_unused_pad(5));
    let mut set = pad.clone();
    set.choke = 1;
    assert!(!set.is_unused_pad(5));
    let mut sampled = pad;
    sampled.devices[0].set_sample_file("kick.wav");
    assert!(!sampled.is_unused_pad(5), "a loaded Sampler is configured");
}

#[test]
fn a_drum_kit_keeps_exactly_128_pads() {
    let refused = ValidationError::DrumKitPads { channel: ChannelId(1), device: vec![0] };
    let pads = |n: usize| (0..n).map(|i| Branch::pad(format!("Pad {}", i + 1), (i % 128) as u8)).collect::<Vec<_>>();
    assert_eq!(errors(vec![Device::drum_kit("Kit", pads(127))]), vec![refused.clone()]);
    assert_eq!(errors(vec![Device::drum_kit("Kit", pads(129))]), vec![refused]);
    assert_eq!(errors(vec![Device::drum_kit("Kit", pads(MAX_DRUM_PADS))]), vec![]);
}

#[test]
fn branch_key_velocity_and_choke_ranges_are_checked() {
    let refused = ValidationError::BadBranchRange { channel: ChannelId(1), device: vec![0] };
    for (low, high, velocity_low, velocity_high, choke) in [
        (40, 30, 1, 127, 0),
        (0, 128, 1, 127, 0),
        (0, 127, 0, 127, 0),
        (0, 127, 100, 20, 0),
        (0, 127, 1, 200, 0),
        (0, 127, 1, 127, MAX_CHOKE_GROUP + 1),
    ] {
        let branch = Branch { key_low: low, key_high: high, velocity_low, velocity_high, choke, ..Branch::new("B") };
        assert_eq!(
            errors(vec![group(vec![branch])]),
            vec![refused.clone()],
            "{low}..{high}, {velocity_low}..{velocity_high}, {choke}"
        );
    }
}

#[test]
fn branch_counts_outside_one_to_sixteen_are_refused() {
    let at = vec![0];
    let refused = ValidationError::GroupBranches { channel: ChannelId(1), device: at };
    assert_eq!(errors(vec![group(vec![])]), vec![refused.clone()]);
    assert_eq!(errors(vec![group((0..17).map(|_| branch(vec![])).collect())]), vec![refused]);
    assert_eq!(errors(vec![group((0..16).map(|_| branch(vec![])).collect())]), vec![]);
}

#[test]
fn a_group_without_eight_macros_is_refused() {
    let mut device = group(vec![branch(vec![])]);
    if let Some(g) = device.as_group_mut() {
        g.macros.pop();
    }
    assert_eq!(errors(vec![device]), vec![ValidationError::GroupMacros { channel: ChannelId(1), device: vec![0] }]);
    let mut device = group(vec![branch(vec![builtin("utility")])]);
    if let Some(g) = device.as_group_mut() {
        g.macros[0].mappings = (0..=MAX_MACRO_MAPPINGS)
            .map(|i| MacroMapping {
                device: MappedDevice::Nth(0),
                param: format!("p{i}"),
                min: 0.0,
                max: 1.0,
                legacy_controls: false,
            })
            .collect();
    }
    assert_eq!(errors(vec![device]), vec![ValidationError::GroupMacros { channel: ChannelId(1), device: vec![0] }]);
}

#[test]
fn groups_nest_four_deep_and_no_deeper() {
    let nest = |levels: usize| {
        let mut device = builtin("utility");
        for _ in 0..levels {
            device = group(vec![branch(vec![device])]);
        }
        device
    };
    assert_eq!(errors(vec![nest(MAX_DEVICE_GROUP_DEPTH)]), vec![]);
    let deepest = vec![0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(
        errors(vec![nest(MAX_DEVICE_GROUP_DEPTH + 1)]),
        vec![ValidationError::DeviceGroupTooDeep { channel: ChannelId(1), device: deepest }]
    );
}

#[test]
fn a_channel_holds_512_devices_counting_every_depth() {
    let full = group(vec![branch((0..MAX_DEVICES - 1).map(|_| builtin("utility")).collect())]);
    assert_eq!(errors(vec![full.clone()]), vec![]);
    assert_eq!(errors(vec![full, builtin("utility")]), vec![ValidationError::TooManyDevices(ChannelId(1))]);
}

#[test]
fn branch_volumes_and_pans_out_of_range_are_refused() {
    let bad = ValidationError::BadBranch { channel: ChannelId(1), device: vec![0] };
    for (volume, pan) in [(-0.1, 0.0), (f64::NAN, 0.0), (f64::INFINITY, 0.0), (1.0, 1.5), (1.0, f64::NAN)] {
        let device = group(vec![Branch { volume, pan, ..Branch::new("B") }]);
        assert_eq!(errors(vec![device]), vec![bad.clone()], "{volume} {pan}");
    }
    let fine = group(vec![Branch { volume: 0.0, pan: -1.0, ..Branch::new("B") }]);
    assert_eq!(errors(vec![fine]), vec![]);
}

#[test]
fn mappings_must_resolve_and_stay_on_the_travel() {
    let bad = vec![ValidationError::BadMacroMapping { channel: ChannelId(1), device: vec![0] }];
    let with = |device: MappedDevice, min: f64, max: f64| {
        let mut g = group(vec![branch(vec![builtin("utility")])]);
        if let Some(group) = g.as_group_mut() {
            group.macros[0].mappings.push(MacroMapping {
                device,
                param: "gain".into(),
                min,
                max,
                legacy_controls: false,
            });
        }
        errors(vec![g])
    };
    let utility = MappedDevice::Nth(0);
    assert_eq!(with(utility, 0.8, 0.2), vec![], "an inverted mapping is fine");
    assert_eq!(with(MappedDevice::Nth(1), 0.0, 1.0), bad, "no device there");
    assert_eq!(with(MappedDevice::Id(DeviceId(99)), 0.0, 1.0), bad, "no device inside has the id");
    assert_eq!(with(MappedDevice::Id(DeviceId::NONE), 0.0, 1.0), bad, "no id");
    assert_eq!(with(utility, -0.1, 1.0), bad);
    assert_eq!(with(utility, 0.0, f64::NAN), bad);
}

#[test]
fn a_parameter_is_mapped_by_one_macro_only() {
    let twice = |outer_too: bool| {
        let mut inner = group(vec![branch(vec![builtin("utility")])]);
        if let Some(g) = inner.as_group_mut() {
            g.macros[0].mappings.push(MacroMapping {
                device: MappedDevice::Nth(0),
                param: "gain".into(),
                min: 0.0,
                max: 1.0,
                legacy_controls: false,
            });
        }
        let mut outer = group(vec![branch(vec![inner])]);
        if let Some(g) = outer.as_group_mut() {
            let param = if outer_too { "gain" } else { "width" };
            g.macros[2].mappings.push(MacroMapping {
                // The utility, inside the inner group.
                device: MappedDevice::Nth(1),
                param: param.into(),
                min: 0.0,
                max: 1.0,
                legacy_controls: false,
            });
            g.macros[3].mappings.push(MacroMapping {
                device: MappedDevice::Nth(0),
                param: "macro.1".into(),
                min: 0.0,
                max: 1.0,
                legacy_controls: false,
            });
        }
        errors(vec![outer])
    };
    assert_eq!(twice(false), vec![], "different parameters, and a nested group's macro");
    // The outer group is walked first, so the inner one's mapping is the second.
    let inner = vec![0, 0, 0];
    assert_eq!(twice(true), vec![ValidationError::MappedTwice { channel: ChannelId(1), device: inner }]);
}

#[test]
fn a_plugin_parameter_written_two_ways_is_one_parameter() {
    // Parameter "7" and "07", from two macros: one plug-in parameter mapped twice, but two
    // parameters of a `.sd` device, which compares its ids as text.
    let mapped = |device: Device| {
        let mut rack = group(vec![branch(vec![device])]);
        if let Some(g) = rack.as_group_mut() {
            for (m, param) in [(0, "7"), (1, "07")] {
                g.macros[m].mappings.push(MacroMapping {
                    device: MappedDevice::Nth(0),
                    param: param.into(),
                    min: 0.0,
                    max: 1.0,
                    legacy_controls: false,
                });
            }
        }
        errors(vec![rack])
    };
    let mut plugin = builtin("utility");
    plugin.kind = DeviceKind::Clap { id: "test:clap-delay".into() };
    let twice = || vec![ValidationError::MappedTwice { channel: ChannelId(1), device: vec![0] }];
    assert_eq!(mapped(plugin.clone()), twice());
    for kind in [
        DeviceKind::Au { id: "aufx/lpas/appl".into() },
        DeviceKind::Au3 { id: "au3:aufx/lpas/appl".into() },
        DeviceKind::Faust { path: "gain.dsp".into() },
    ] {
        let mut hosted = plugin.clone();
        hosted.kind = kind;
        assert_eq!(mapped(hosted), twice());
    }
    let mut sd = builtin("utility");
    sd.kind = DeviceKind::Sd;
    assert_eq!(mapped(sd), vec![]);
}

#[test]
fn a_return_device_is_inner_and_its_mapping_follows_a_copy_and_removal() {
    let mut kit =
        Device::drum_kit("Kit", (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect());
    if let DeviceKind::Group(group) = &mut kit.kind {
        let mut ret = ReturnChain::new("Fx");
        ret.devices.push(builtin("utility"));
        group.returns.push(ret);
        group.macros[0].mappings.push(MacroMapping {
            device: MappedDevice::Nth(0),
            param: "gain".into(),
            min: 0.0,
            max: 1.0,
            legacy_controls: false,
        });
    }
    let mut project = project(vec![kit]);
    project.assign_ids().unwrap();
    let kit = &project.channels[0].devices[0];
    let group = kit.as_group().unwrap();
    let return_id = group.returns[0].devices[0].id;
    assert!(return_id.is_some());
    assert_eq!(group.inner_devices()[0].0, vec![MAX_DRUM_PADS as u32, 0]);
    assert_eq!(group.mapped_path(group.macros[0].mappings[0].device), Some(vec![MAX_DRUM_PADS as u32, 0]));
    assert_eq!(project.validate(), Ok(()));
    // A copy's return device gets a new id and the copied mapping follows it.
    let copy = kit.copied();
    assert_eq!(copy.as_group().unwrap().macros[0].mappings[0].device, MappedDevice::Nth(0));
    project.channels[0].devices.push(copy);
    project.assign_ids().unwrap();
    for device in &project.channels[0].devices {
        let group = device.as_group().unwrap();
        assert_eq!(
            group.macros[0].mappings[0].device,
            MappedDevice::Id(group.returns[0].devices[0].id),
            "{:?}",
            device.id
        );
    }
    assert_eq!(project.channels[0].devices[0].as_group().unwrap().returns[0].devices[0].id, return_id);
    assert_ne!(project.channels[0].devices[1].as_group().unwrap().returns[0].devices[0].id, return_id);
    assert_eq!(project.validate(), Ok(()));
    // Removing the return device drops its mapping.
    if let DeviceKind::Group(group) = &mut project.channels[0].devices[0].kind {
        group.returns.clear();
    }
    project.drop_lost_mappings();
    assert!(project.channels[0].devices[0].as_group().unwrap().macros[0].mappings.is_empty());
    assert_eq!(project.validate(), Ok(()));
}

#[test]
fn group_parameters_are_ordinary_parameters() {
    let mut device = group(vec![branch(vec![])]);
    device.params = vec![DeviceParam::new("mix", 0.5), DeviceParam::new("macro.1", 0.4)];
    assert_eq!(errors(vec![device]), vec![]);
}

#[test]
fn mappings_follow_their_devices_through_a_copy_and_new_ids() {
    let mut g = group(vec![branch(vec![builtin("utility"), builtin("overdrive")])]);
    if let Some(group) = g.as_group_mut() {
        group.macros[0].mappings.push(MacroMapping {
            device: MappedDevice::Nth(1),
            param: "drive".into(),
            min: 0.0,
            max: 1.0,
            legacy_controls: false,
        });
    }
    let mut project = project(vec![g]);
    project.assign_ids().unwrap();
    let id_of = |d: &Device| d.as_group().unwrap().branches[0].devices[1].id;
    let mapped = |d: &Device| d.as_group().unwrap().macros[0].mappings[0].device;
    let original = project.channels[0].devices[0].clone();
    assert_eq!(mapped(&original), MappedDevice::Id(id_of(&original)));
    // A copy put before the original names its own overdrive once it has ids, and the original
    // keeps its own.
    let copy = original.copied();
    assert_eq!(mapped(&copy), MappedDevice::Nth(1));
    project.channels[0].devices.insert(0, copy);
    // A copy that kept its ids (a clone) gets new ones after the original, and its mapping too.
    project.channels[0].devices.push(original.clone());
    project.assign_ids().unwrap();
    let devices = &project.channels[0].devices;
    for d in devices {
        assert_eq!(mapped(d), MappedDevice::Id(id_of(d)), "{:?}", d.id);
    }
    assert_eq!(id_of(&devices[1]), id_of(&original), "the original keeps its ids");
    assert_ne!(id_of(&devices[0]), id_of(&devices[1]));
    assert_ne!(id_of(&devices[2]), id_of(&devices[1]));
    assert_eq!(project.validate(), Ok(()));
}

#[test]
fn a_return_refuses_instruments_and_midi_effects() {
    let returns = |devices: Vec<Device>| {
        let mut kit = Device::drum_kit(
            "Kit",
            (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect(),
        );
        if let Some(group) = kit.as_group_mut() {
            group.returns.push(ReturnChain { devices, ..ReturnChain::new("Fx") });
        }
        errors(vec![kit])
    };
    assert_eq!(
        returns(vec![builtin("sampler")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    assert_eq!(
        returns(vec![builtin("fm-synth")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    assert_eq!(
        returns(vec![builtin("drum-synth")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    assert_eq!(
        returns(vec![builtin("uni8")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    assert_eq!(
        returns(vec![builtin("violin")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    assert_eq!(
        returns(vec![builtin("pitch")]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
    let mut lost = Device::new("Lost", DeviceKind::Foreign { format: "flp".into(), id: "Lost".into() });
    lost.mark_missing_instrument();
    assert_eq!(returns(vec![lost]), vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]);
    assert_eq!(returns(vec![builtin("utility")]), vec![]);
    // Hosted effect plug-ins are effects; a hosted instrument is still refused.
    let effect = Device::new("Verb", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    assert_eq!(returns(vec![effect.clone()]), vec![]);
    let mut instrument = Device::new("Synth", DeviceKind::Clap { id: "com.example.synth".into() });
    instrument.mark_external_instrument();
    assert_eq!(
        returns(vec![instrument]),
        vec![ValidationError::GroupReturns { channel: ChannelId(1), device: vec![0] }]
    );
}
