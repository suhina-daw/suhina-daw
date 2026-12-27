// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device groups: a device on a channel's chain that holds other devices in parallel branches,
//! with a mix, an output gain and eight macros (`docs/spec/device-groups.md`).
//!
//! A device inside groups is found by a *device path*: its index on the channel, then for each
//! group on the way the branch and the index in it (`[2, 1, 0]` is the first device of branch 1
//! of the group at index 2). A macro mapping names its target by the device's id, which stays
//! with the device while it moves inside its group (#763 › 1).

use crate::{ChannelId, Device, DeviceId, DeviceKind, DeviceParam, Extensions, ValidationError};

/// Most branches one ordinary device group holds.
pub const MAX_BRANCHES: usize = 16;
/// A drum kit's pads: eight banks of sixteen, one for each MIDI key from 0 to 127.
pub const MAX_DRUM_PADS: usize = 128;
/// Most choke groups a drum kit's pads share.
pub const MAX_CHOKE_GROUP: u8 = 16;
/// Most shared effect returns a drum kit holds.
pub const MAX_RETURNS: usize = 4;
/// How many macros every device group has.
pub const MACROS: usize = 8;
/// Most mappings one macro holds.
pub const MAX_MACRO_MAPPINGS: usize = 32;
/// How deep device groups nest: a group inside a group inside a group inside a group.
pub const MAX_DEVICE_GROUP_DEPTH: usize = 4;
/// Most devices a channel holds, counting every device at every depth, groups included. A drum
/// kit's 128 pads and an effect on each need much more than the old sixteen-branch cap.
pub const MAX_DEVICES: usize = 512;

/// The devices of a device group: its branches and macros. Its own values (`mix`, `gain`,
/// `macro.1` … `macro.8`) are ordinary parameters of the [`Device`] that holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceGroup {
    /// At least one, at most [`MAX_BRANCHES`]; exactly [`MAX_DRUM_PADS`] for a drum kit.
    pub branches: Vec<Branch>,
    /// Shared effect returns of a drum kit: at most [`MAX_RETURNS`] effect chains. Each pad's
    /// post-fader output feeds them through its `sends`; returns never feed one another.
    pub returns: Vec<ReturnChain>,
    /// Always [`MACROS`]; a macro without mappings is still there (its name and value are kept).
    pub macros: Vec<Macro>,
    /// A drum kit: exactly [`MAX_DRUM_PADS`] pads, an instrument even while empty, shown as a pad
    /// grid. Each branch is a pad with a key range and a choke group.
    pub drum_kit: bool,
}

/// One shared effect return of a drum kit: a serial effect chain fed by the pads' sends.
#[derive(Debug, Clone, PartialEq)]
pub struct ReturnChain {
    pub name: String,
    /// Linear gain of the return's output; 1.0 is unity.
    pub volume: f64,
    /// Muted returns keep running (their effect tails continue) and add nothing.
    pub mute: bool,
    pub devices: Vec<Device>,
    pub extensions: Extensions,
}

impl ReturnChain {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), volume: 1.0, mute: false, devices: Vec::new(), extensions: Extensions::default() }
    }
}

/// One parallel path inside a device group: a serial chain of devices with its own volume, pan,
/// mute and solo.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Linear gain; 1.0 is unity.
    pub volume: f64,
    /// -1.0 hard left … 1.0 hard right.
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// The MIDI keys this branch plays, inclusive, 0 to 127. Every branch of an ordinary group
    /// plays every key, the default.
    pub key_low: u8,
    pub key_high: u8,
    /// The velocities this branch plays, inclusive, 1 to 127.
    pub velocity_low: u8,
    pub velocity_high: u8,
    /// The choke group, 0 for off: a note on a branch cuts the other branches of its group.
    pub choke: u8,
    /// The outgoing note sent to the branch's instrument, or `None` to pass the trigger key
    /// through (the default). Trigger ranges and choke matching always use the incoming key.
    pub out_note: Option<u8>,
    /// Post-fader send levels into the kit's returns, by return index, 0 to 1. Empty means dry;
    /// a shorter list is padded with zeros.
    pub sends: Vec<f64>,
    pub devices: Vec<Device>,
    pub extensions: Extensions,
}

/// A knob of a device group that moves parameters of devices inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Macro {
    pub name: String,
    pub mappings: Vec<MacroMapping>,
}

/// A parameter a macro moves, and over which part of its travel.
#[derive(Debug, Clone, PartialEq)]
pub struct MacroMapping {
    /// The target device, inside the group at any depth.
    pub device: MappedDevice,
    /// The parameter's stable id: a built-in parameter id (ADR 0004), a plug-in parameter id as
    /// text, or `macro.N` of a nested group.
    pub param: String,
    /// Positions on the parameter's 0..1 travel; `min > max` inverts the mapping.
    pub min: f64,
    pub max: f64,
}

/// Which device a macro mapping moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappedDevice {
    /// The device with this id, inside the mapping's group at any depth.
    Id(DeviceId),
    /// The `n`th device inside the group, as [`DeviceGroup::inner_devices`] lists them: the form
    /// a copied group's mappings take while its devices have no ids ([`Device::forget_ids`]), and
    /// an older file's paths. [`crate::Project::assign_ids`] turns it into [`Self::Id`].
    Nth(u32),
}

/// Paths for one batch of macro edits or lookups. Keep this local to a single
/// operation so a moved or inserted device is always resolved in the current group.
#[derive(Default)]
pub struct MappingPaths {
    paths: Vec<Vec<u32>>,
    ids: std::collections::HashMap<DeviceId, usize>,
}

impl MappingPaths {
    pub fn get(&self, target: MappedDevice) -> Option<&[u32]> {
        let index = match target {
            MappedDevice::Id(id) => *self.ids.get(&id)?,
            MappedDevice::Nth(n) => usize::try_from(n).ok()?,
        };
        self.paths.get(index).map(Vec::as_slice)
    }
}

impl Default for DeviceGroup {
    /// One empty branch (a clean passthrough) and eight unmapped macros.
    fn default() -> Self {
        Self::with_branches(vec![Branch::new("Branch 1")])
    }
}

impl DeviceGroup {
    /// A group of `branches`, with eight unmapped macros.
    pub fn with_branches(branches: Vec<Branch>) -> Self {
        Self { branches, returns: Vec::new(), macros: (1..=MACROS).map(Macro::new).collect(), drum_kit: false }
    }

    /// A drum kit of `pads`, with eight unmapped macros and no returns.
    pub fn drum_kit(pads: Vec<Branch>) -> Self {
        Self { branches: pads, returns: Vec::new(), macros: (1..=MACROS).map(Macro::new).collect(), drum_kit: true }
    }

    /// The devices of branch `branch`: a pad or ordinary branch, or for a drum kit the return
    /// numbered `branch - MAX_DRUM_PADS`.
    pub fn branch_devices(&self, branch: usize) -> Option<&[Device]> {
        if let Some(b) = self.branches.get(branch) {
            return Some(&b.devices);
        }
        self.return_devices(branch)
    }

    /// [`Self::branch_devices`], to change.
    pub fn branch_devices_mut(&mut self, branch: usize) -> Option<&mut Vec<Device>> {
        if let Some(b) = self.branches.get_mut(branch) {
            return Some(&mut b.devices);
        }
        if !self.drum_kit {
            return None;
        }
        branch.checked_sub(MAX_DRUM_PADS).and_then(|r| self.returns.get_mut(r)).map(|r| &mut r.devices)
    }

    /// The devices of the return numbered `branch - MAX_DRUM_PADS`, when there is one.
    pub fn return_devices(&self, branch: usize) -> Option<&[Device]> {
        if !self.drum_kit {
            return None;
        }
        branch.checked_sub(MAX_DRUM_PADS).and_then(|r| self.returns.get(r)).map(|r| r.devices.as_slice())
    }

    /// The device at `path` relative to this group (`[branch, index, branch, index, …]`).
    pub fn device_at(&self, path: &[u32]) -> Option<&Device> {
        let [branch, index, rest @ ..] = path else { return None };
        let mut device =
            self.branch_devices(usize::try_from(*branch).ok()?).and_then(|d| d.get(usize::try_from(*index).ok()?))?;
        let mut rest = rest;
        while let [branch, index, more @ ..] = rest {
            let group = device.as_group()?;
            device = group.branch_devices(usize::try_from(*branch).ok()?)?.get(usize::try_from(*index).ok()?)?;
            rest = more;
        }
        rest.is_empty().then_some(device)
    }

    /// Every device inside the group with its path relative to it (`[branch, index, …]`),
    /// depth-first as [`walk_devices`] goes: a nested group before the devices in it.
    pub fn inner_devices(&self) -> Vec<(Vec<u32>, &Device)> {
        let mut out = Vec::new();
        for (b, branch) in self.branches.iter().enumerate() {
            for (path, device) in walk_devices(&branch.devices) {
                let mut relative = vec![u32::try_from(b).unwrap_or(u32::MAX)];
                relative.extend(path.iter().map(|&i| u32::try_from(i).unwrap_or(u32::MAX)));
                out.push((relative, device));
            }
        }
        for (r, ret) in self.returns.iter().enumerate() {
            for (path, device) in walk_devices(&ret.devices) {
                let mut relative = vec![u32::try_from(MAX_DRUM_PADS + r).unwrap_or(u32::MAX)];
                relative.extend(path.iter().map(|&i| u32::try_from(i).unwrap_or(u32::MAX)));
                out.push((relative, device));
            }
        }
        out
    }

    /// Index the devices once for all the group's mappings. Unmapped groups
    /// (including full drum kits) need no traversal.
    pub fn mapping_paths(&self) -> MappingPaths {
        let mut index = MappingPaths::default();
        if self.macros.iter().any(|m| !m.mappings.is_empty()) {
            for (path, device) in self.inner_devices() {
                if device.id.is_some() {
                    index.ids.entry(device.id).or_insert(index.paths.len());
                }
                index.paths.push(path);
            }
        }
        index
    }

    /// The path, relative to the group, of the device `target` names, or `None` when no device
    /// inside the group is it.
    pub fn mapped_path(&self, target: MappedDevice) -> Option<Vec<u32>> {
        let mut inner = self.inner_devices().into_iter();
        match target {
            MappedDevice::Id(id) => inner.find(|(_, d)| id.is_some() && d.id == id).map(|(path, _)| path),
            MappedDevice::Nth(n) => inner.nth(usize::try_from(n).ok()?).map(|(path, _)| path),
        }
    }

    /// The device at `path` relative to the group, as [`MappedDevice::Nth`].
    pub fn nth_at(&self, path: &[u32]) -> Option<MappedDevice> {
        let n = self.inner_devices().iter().position(|(p, _)| p.as_slice() == path)?;
        u32::try_from(n).ok().map(MappedDevice::Nth)
    }

    /// Makes every mapping name its device by its place among [`Self::inner_devices`], before a
    /// copy's devices lose their ids.
    pub(crate) fn mark_copied_mappings(&mut self) {
        let ids: Vec<DeviceId> = self.inner_devices().iter().map(|(_, d)| d.id).collect();
        for mapping in self.macros.iter_mut().flat_map(|m| &mut m.mappings) {
            if let MappedDevice::Id(id) = mapping.device
                && let Some(n) = ids.iter().position(|&d| id.is_some() && d == id).and_then(|n| u32::try_from(n).ok())
            {
                mapping.device = MappedDevice::Nth(n);
            }
        }
    }

    /// Names every mapping's device by its id again once the devices inside have theirs:
    /// [`MappedDevice::Nth`] by the device at that place, and an id that `renumbered` (old id,
    /// new id) gave a device inside the group a new one for (a copy that kept its ids) by the new.
    pub(crate) fn resolve_mappings(&mut self, renumbered: &[(DeviceId, DeviceId)]) {
        let ids: Vec<DeviceId> = self.inner_devices().iter().map(|(_, d)| d.id).collect();
        for mapping in self.macros.iter_mut().flat_map(|m| &mut m.mappings) {
            mapping.device = match mapping.device {
                MappedDevice::Nth(n) => match usize::try_from(n).ok().and_then(|n| ids.get(n)) {
                    Some(&id) => MappedDevice::Id(id),
                    None => continue,
                },
                MappedDevice::Id(id) if !ids.contains(&id) => {
                    match renumbered.iter().find(|(old, new)| *old == id && ids.contains(new)) {
                        Some(&(_, new)) => MappedDevice::Id(new),
                        None => continue,
                    }
                }
                MappedDevice::Id(_) => continue,
            };
        }
    }

    /// Drops the mappings whose device is no longer inside the group (it was removed, or moved
    /// out of it).
    pub fn drop_lost_mappings(&mut self) {
        let ids: Vec<DeviceId> = self.inner_devices().iter().map(|(_, d)| d.id).collect();
        let count = ids.len();
        for m in &mut self.macros {
            m.mappings.retain(|mapping| match mapping.device {
                MappedDevice::Id(id) => id.is_some() && ids.contains(&id),
                MappedDevice::Nth(n) => usize::try_from(n).is_ok_and(|n| n < count),
            });
        }
    }
}

impl crate::Project {
    /// [`DeviceGroup::drop_lost_mappings`] for every group in the project. The session runs it
    /// after every edit, so removing or moving a mapped device out of its group takes the
    /// mapping with it.
    pub fn drop_lost_mappings(&mut self) {
        fn walk(devices: &mut [Device]) {
            for group in devices.iter_mut().filter_map(Device::as_group_mut) {
                group.drop_lost_mappings();
                for branch in &mut group.branches {
                    walk(&mut branch.devices);
                }
                for ret in &mut group.returns {
                    walk(&mut ret.devices);
                }
            }
        }
        for channel in &mut self.channels {
            walk(&mut channel.devices);
        }
    }
}

impl Branch {
    /// An empty branch at unity, centered, playing every key and velocity.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            volume: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            key_low: 0,
            key_high: 127,
            velocity_low: 1,
            velocity_high: 127,
            choke: 0,
            out_note: None,
            sends: Vec::new(),
            devices: Vec::new(),
            extensions: Extensions::default(),
        }
    }

    /// An empty pad at unity, centered, playing exactly `key` at every velocity.
    pub fn pad(name: impl Into<String>, key: u8) -> Self {
        Self { key_low: key, key_high: key, ..Self::new(name) }
    }

    /// Whether a note at `key` and `velocity` (0 to 1) plays this branch.
    pub fn plays(&self, key: u8, velocity: f32) -> bool {
        if key < self.key_low || key > self.key_high {
            return false;
        }
        (self.velocity_low..=self.velocity_high).contains(&velocity_step(velocity))
    }

    /// Whether the pad's own settings are exactly those of a fresh pad at `index`.
    fn untouched_settings(&self, index: usize) -> Option<u8> {
        if index >= MAX_DRUM_PADS {
            return None;
        }
        let key = u8::try_from(index).ok()?;
        (self.name == format!("Pad {}", index + 1)
            && self.volume == 1.0
            && self.pan == 0.0
            && !self.mute
            && !self.solo
            && self.key_low == key
            && self.key_high == key
            && self.velocity_low == 1
            && self.velocity_high == 127
            && self.choke == 0
            && self.out_note.is_none()
            && self.sends.iter().all(|s| *s == 0.0)
            && self.extensions == Extensions::default())
        .then_some(key)
    }

    /// Whether this is pad `index` cleared and never otherwise touched: no devices, and no edited
    /// setting.
    pub fn is_empty_untouched_pad(&self, index: usize) -> bool {
        self.untouched_settings(index).is_some() && self.devices.is_empty()
    }

    /// Whether this is pad `index` exactly as a new drum kit made it: no sample, no edited
    /// setting and no effect, so a gesture may replace it without losing work. A pad the user
    /// configured, even with its silent Sampler, is not unused.
    pub fn is_unused_pad(&self, index: usize) -> bool {
        let Some(key) = self.untouched_settings(index) else { return false };
        let [device] = self.devices.as_slice() else { return false };
        matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
            && device.name == "Sampler"
            && device.enabled
            && device.state.is_none()
            && device.automation.is_empty()
            && !device.clip_host
            && device.inputs.is_empty()
            && !device.instrument
            && device.extensions == Extensions::default()
            && device.params == [DeviceParam::new("root", f64::from(key)), DeviceParam::new("playback", 1.0)]
    }
}

/// A note velocity from 0 to 1 as a MIDI step from 0 to 127: a positive velocity is at least
/// step 1, so a quiet note is never mistaken for a release. Shared by the model and the engine.
pub fn velocity_step(velocity: f32) -> u8 {
    let positive = velocity > 0.0;
    let step = (velocity * 127.0).round().clamp(0.0, 127.0);
    (if positive { step.max(1.0) } else { 0.0 }) as u8
}

impl Macro {
    /// Macro `number` (1 … 8) with its default name and no mappings.
    pub fn new(number: usize) -> Self {
        Self { name: format!("Macro {number}"), mappings: Vec::new() }
    }
}

impl Device {
    /// A device group named `name`, switched on, with its parameters at their defaults.
    pub fn group(name: impl Into<String>, group: DeviceGroup) -> Self {
        Self::new(name, DeviceKind::Group(Box::new(group)))
    }

    /// A drum kit named `name`, switched on, with its parameters at their defaults.
    pub fn drum_kit(name: impl Into<String>, pads: Vec<Branch>) -> Self {
        Self::group(name, DeviceGroup::drum_kit(pads))
    }

    /// Makes this device, and every device inside it, a new one: a copy of a device has no id
    /// until the project gives it one ([`crate::Project::assign_ids`], #763 › 1).
    pub fn forget_ids(&mut self) {
        self.id = crate::DeviceId::NONE;
        if let Some(group) = self.as_group_mut() {
            group.mark_copied_mappings();
            group.branches.iter_mut().flat_map(|b| &mut b.devices).for_each(Device::forget_ids);
            group.returns.iter_mut().flat_map(|r| &mut r.devices).for_each(Device::forget_ids);
        }
    }

    /// This device as a copy: the same, with [`Device::forget_ids`].
    pub fn copied(&self) -> Self {
        let mut copy = self.clone();
        copy.forget_ids();
        copy
    }

    /// The group this device is, if it is one.
    pub fn as_group(&self) -> Option<&DeviceGroup> {
        match &self.kind {
            DeviceKind::Group(group) => Some(group),
            _ => None,
        }
    }

    /// The group this device is, if it is one, to change.
    pub fn as_group_mut(&mut self) -> Option<&mut DeviceGroup> {
        match &mut self.kind {
            DeviceKind::Group(group) => Some(group),
            _ => None,
        }
    }
}

/// How many devices `devices` hold, counting every device at every depth, groups included.
pub fn count_devices(devices: &[Device]) -> usize {
    devices
        .iter()
        .map(|d| {
            1 + d.as_group().map_or(0, |g| {
                g.branches.iter().map(|b| count_devices(&b.devices)).sum::<usize>()
                    + g.returns.iter().map(|r| count_devices(&r.devices)).sum::<usize>()
            })
        })
        .sum()
}

/// How many levels of device groups `devices` hold: 0 with none, 1 with groups of plain devices.
pub fn group_depth(devices: &[Device]) -> usize {
    devices
        .iter()
        .filter_map(Device::as_group)
        .map(|g| {
            1 + g
                .branches
                .iter()
                .map(|b| group_depth(&b.devices))
                .chain(g.returns.iter().map(|r| group_depth(&r.devices)))
                .max()
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(0)
}

/// Whether any of `devices`, at any depth, is a device group.
pub fn has_groups(devices: &[Device]) -> bool {
    devices.iter().any(|d| d.as_group().is_some())
}

/// The device at `path` among `devices` (a channel's): its index there, then branch and index
/// for each group on the way. `None` for an empty path, one of even length (it ends at a branch)
/// or one that leaves the tree.
pub fn device_at<'a>(devices: &'a [Device], path: &[usize]) -> Option<&'a Device> {
    let (&first, mut rest) = path.split_first()?;
    let mut device = devices.get(first)?;
    while let [branch, index, more @ ..] = rest {
        device = device.as_group()?.branch_devices(*branch)?.get(*index)?;
        rest = more;
    }
    rest.is_empty().then_some(device)
}

/// The device at `path` among `devices`, to change; see [`device_at`].
pub fn device_at_mut<'a>(devices: &'a mut [Device], path: &[usize]) -> Option<&'a mut Device> {
    let (&first, mut rest) = path.split_first()?;
    let mut device = devices.get_mut(first)?;
    while let [branch, index, more @ ..] = rest {
        device = device.as_group_mut()?.branch_devices_mut(*branch)?.get_mut(*index)?;
        rest = more;
    }
    rest.is_empty().then_some(device)
}

/// Every device among `devices` with its path, depth-first: a group comes before the devices
/// in it, a branch's devices before the next branch's.
/// Calls `visit` on every device in `devices`, the ones inside device groups too, at every depth.
pub fn visit_devices_mut(devices: &mut [Device], visit: &mut dyn FnMut(&mut Device)) {
    for device in devices {
        visit(device);
        if let DeviceKind::Group(group) = &mut device.kind {
            for branch in &mut group.branches {
                visit_devices_mut(&mut branch.devices, visit);
            }
            for ret in &mut group.returns {
                visit_devices_mut(&mut ret.devices, visit);
            }
        }
    }
}

pub fn walk_devices(devices: &[Device]) -> Vec<(Vec<usize>, &Device)> {
    fn walk<'a>(devices: &'a [Device], prefix: &[usize], out: &mut Vec<(Vec<usize>, &'a Device)>) {
        for (index, device) in devices.iter().enumerate() {
            let mut path = prefix.to_vec();
            path.push(index);
            out.push((path.clone(), device));
            if let Some(group) = device.as_group() {
                for (b, branch) in group.branches.iter().enumerate() {
                    let mut inner = path.clone();
                    inner.push(b);
                    walk(&branch.devices, &inner, out);
                }
                for (r, ret) in group.returns.iter().enumerate() {
                    let mut inner = path.clone();
                    inner.push(MAX_DRUM_PADS + r);
                    walk(&ret.devices, &inner, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(devices, &[], &mut out);
    out
}

/// Whether a device is one a drum kit's return must not hold: a marked instrument, one of the
/// built-in instruments and MIDI effects, or a nested drum kit. Hosted effect plug-ins are
/// effects unless their stored role says instrument.
fn held_as_instrument(d: &Device) -> bool {
    d.instrument
        || matches!(&d.kind, DeviceKind::Builtin(id) if matches!(id.as_str(), "sampler" | "fm-synth" | "instrument" | "subtractive" | "pitch"))
        || matches!(&d.kind, DeviceKind::Group(group) if group.drum_kit)
}

/// Every problem with the device groups among `channel`'s `devices`, as validation errors.
pub(crate) fn validate_devices(channel: ChannelId, devices: &[Device], errors: &mut Vec<ValidationError>) {
    if count_devices(devices) > MAX_DEVICES {
        errors.push(ValidationError::TooManyDevices(channel));
    }
    // Every mapped parameter of the channel by its absolute path, so a parameter mapped by an
    // outer and an inner group's macro both is caught too.
    let mut mapped: Vec<(Vec<usize>, &str, bool)> = Vec::new();
    for (path, device) in walk_devices(devices) {
        let Some(group) = device.as_group() else { continue };
        let at = |error: fn(ChannelId, Vec<usize>) -> ValidationError| error(channel, path.clone());
        // A group's own depth: one for itself and one for each branch it sits in on the way.
        if path.len() / 2 + 1 > MAX_DEVICE_GROUP_DEPTH {
            errors.push(at(|c, d| ValidationError::DeviceGroupTooDeep { channel: c, device: d }));
        }
        if group.drum_kit {
            if group.branches.len() != MAX_DRUM_PADS {
                errors.push(at(|c, d| ValidationError::DrumKitPads { channel: c, device: d }));
            }
        } else if group.branches.is_empty() || group.branches.len() > MAX_BRANCHES {
            errors.push(at(|c, d| ValidationError::GroupBranches { channel: c, device: d }));
        }
        let bad_branch = |b: &Branch| {
            !b.volume.is_finite() || b.volume < 0.0 || !b.pan.is_finite() || !(-1.0..=1.0).contains(&b.pan)
        };
        if group.branches.iter().any(bad_branch) {
            errors.push(at(|c, d| ValidationError::BadBranch { channel: c, device: d }));
        }
        let bad_range = |b: &Branch| {
            b.key_low > b.key_high
                || b.key_high > 127
                || b.velocity_low < 1
                || b.velocity_low > b.velocity_high
                || b.velocity_high > 127
                || b.choke > MAX_CHOKE_GROUP
                || b.out_note.is_some_and(|note| note > 127)
        };
        if group.branches.iter().any(bad_range) {
            errors.push(at(|c, d| ValidationError::BadBranchRange { channel: c, device: d }));
        }
        let bad_returns = !group.drum_kit && !group.returns.is_empty()
            || group.returns.len() > MAX_RETURNS
            || group.returns.iter().any(|r| {
                !r.volume.is_finite()
                    || r.volume < 0.0
                    || walk_devices(&r.devices)
                        .iter()
                        .any(|(_, d)| held_as_instrument(d) || matches!(&d.kind, DeviceKind::Group(g) if g.drum_kit))
            });
        if bad_returns {
            errors.push(at(|c, d| ValidationError::GroupReturns { channel: c, device: d }));
        }
        let bad_sends = group.branches.iter().any(|b| {
            b.sends.len() > group.returns.len() || b.sends.iter().any(|s| !s.is_finite() || !(0.0..=1.0).contains(s))
        });
        if bad_sends {
            errors.push(at(|c, d| ValidationError::BadPadSend { channel: c, device: d }));
        }
        if group.macros.len() != MACROS || group.macros.iter().any(|m| m.mappings.len() > MAX_MACRO_MAPPINGS) {
            errors.push(at(|c, d| ValidationError::GroupMacros { channel: c, device: d }));
        }
        let travel = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        let mut bad_mapping = false;
        let mut twice = false;
        let paths = group.mapping_paths();
        for mapping in group.macros.iter().flat_map(|m| &m.mappings) {
            let Some(relative) = paths.get(mapping.device) else {
                bad_mapping = true;
                continue;
            };
            if !travel(mapping.min) || !travel(mapping.max) {
                bad_mapping = true;
                continue;
            }
            let plugin = group.device_at(relative).is_some_and(|d| is_plugin(&d.kind));
            let mut target = path.clone();
            target.extend(relative.iter().map(|&i| i as usize));
            if mapped.iter().any(|(p, param, _)| *p == target && same_param(param, &mapping.param, plugin)) {
                twice = true;
            } else {
                mapped.push((target, &mapping.param, plugin));
            }
        }
        if bad_mapping {
            errors.push(at(|c, d| ValidationError::BadMacroMapping { channel: c, device: d }));
        }
        if twice {
            errors.push(at(|c, d| ValidationError::MappedTwice { channel: c, device: d }));
        }
    }
}

/// Whether two mapped parameter ids of one device name one parameter: the same text, or for a
/// plug-in (`plugin`) the same number written two ways (`"7"`, `"07"`), as the session reads them.
/// A `.sd` device may name two parameters `"7"` and `"07"`, so its ids compare as text.
fn same_param(a: &str, b: &str, plugin: bool) -> bool {
    a == b || (plugin && matches!((a.trim().parse::<u32>(), b.trim().parse::<u32>()), (Ok(x), Ok(y)) if x == y))
}

/// Whether `kind` is a plug-in, whose parameters are numbers.
fn is_plugin(kind: &DeviceKind) -> bool {
    matches!(
        kind,
        DeviceKind::Clap { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
            | DeviceKind::Faust { .. }
    )
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
