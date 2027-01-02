// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Device groups on tracks (`docs/spec/device-groups.md` › Commands): device paths, grouping and
//! ungrouping, moving and duplicating devices through groups, and the branches' settings. Each
//! edit is one undo step.
//!
//! A *device path* names a device inside groups: a whole number is a device on the track (every
//! call from before groups keeps working), text such as `"2/1/0"` the device at index 2 on the
//! track (a group), its branch 1, device 0 there. A *position* path is the same with the last
//! number the place to insert before: `"2/1/3"` is branch 1 of the group at 2, before its device 3.

use std::path::Path;

use serde_json::{Value, json};
use suhina_device_api::Role;
use suhina_model::{
    Branch, Device, DeviceGroup, DeviceKind, DeviceParam, MAX_BRANCHES, MAX_CHOKE_GROUP, MAX_DRUM_PADS, device_at,
    device_at_mut,
};

use crate::commands::{Args, device_channel, device_channel_read, track_or_main_id};
use crate::{CommandError, Session};

/// The longest path a command takes: a device inside four groups.
const MAX_PATH: usize = 1 + 2 * suhina_model::MAX_DEVICE_GROUP_DEPTH;

/// A path from a parameter's value: a whole number, or text of whole numbers between `/`.
pub(crate) fn parse_path(value: &Value) -> Option<Vec<usize>> {
    if let Some(n) = value.as_u64() {
        return usize::try_from(n).ok().map(|n| vec![n]);
    }
    let text = value.as_str()?.trim();
    let path: Option<Vec<usize>> = text.split('/').map(|part| part.trim().parse::<usize>().ok()).collect();
    path.filter(|p| !p.is_empty() && p.len() <= MAX_PATH)
}

/// A device path as the commands write it: `2/1/0`; a top-level device as its number.
pub(crate) fn path_value(path: &[usize]) -> Value {
    match path {
        [index] => json!(index),
        _ => json!(path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")),
    }
}

const PATH_HELP: &str =
    "a device index from 0, or a path such as \"2/1/0\" (device 2, its branch 1, device 0 there), as in track.devices";

/// The device path in `params[key]`, checked against `devices`.
pub(crate) fn device_path(devices: &[Device], params: &Value, key: &str) -> Result<Vec<usize>, CommandError> {
    // A device named by its id, `{"id": 7}` (#763 › 1): found where it is now on the track.
    if let Some(Value::Object(named)) = Args::new(params).value(key) {
        let id = named
            .get("id")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| format!("{key} must be {PATH_HELP}, or {{\"id\": a device_id}}"))?;
        return suhina_model::walk_devices(devices)
            .into_iter()
            .find(|(_, d)| d.id.0 == id && d.id.is_some())
            .map(|(path, _)| path)
            .ok_or_else(|| format!("the track has no device with device_id {id}; track.devices lists them").into());
    }
    let path = Args::new(params).value(key).and_then(parse_path).ok_or_else(|| format!("{key} must be {PATH_HELP}"))?;
    if path.len() % 2 == 0 || device_at(devices, &path).is_none() {
        let shown = path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/");
        return Err(format!("the track has no device {shown}; track.devices lists them").into());
    }
    Ok(path)
}

/// The list of devices a path's parent names: the track's for `[]`, a group's branch for
/// `[group…, branch]`.
pub(crate) fn container_mut<'a>(devices: &'a mut Vec<Device>, parent: &[usize]) -> Option<&'a mut Vec<Device>> {
    let Some((&branch, group)) = parent.split_last() else { return Some(devices) };
    let group = device_at_mut(devices, group)?.as_group_mut()?;
    group.branch_devices_mut(branch)
}

pub(crate) fn container<'a>(devices: &'a [Device], parent: &[usize]) -> Option<&'a [Device]> {
    let Some((&branch, group)) = parent.split_last() else { return Some(devices) };
    let group = device_at(devices, group)?.as_group()?;
    group.branch_devices(branch)
}

/// A position path in `params[key]`: where to insert, as (the parent, the index in it), the
/// index at most the parent's length. `None` when the parameter is left out.
pub(crate) fn position_path(
    devices: &[Device],
    params: &Value,
    key: &str,
) -> Result<Option<(Vec<usize>, usize)>, CommandError> {
    let Some(value) = Args::new(params).value(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let path =
        parse_path(value).ok_or_else(|| format!("{key} must be a position from 0, or a path such as \"2/1/3\""))?;
    let Some((&index, parent)) = path.split_last() else { return Err(format!("{key} is empty").into()) };
    let list = (parent.len() % 2 == 0).then(|| container(devices, parent)).flatten();
    match list {
        Some(list) if index <= list.len() => Ok(Some((parent.to_vec(), index))),
        Some(list) => Err(format!("{key} must be from 0 to {} there", list.len()).into()),
        None => Err(format!("{key} does not name a place on the track or in a group's branch").into()),
    }
}

/// The group at the path `params.device` names.
pub(crate) fn group_path(devices: &[Device], params: &Value) -> Result<Vec<usize>, CommandError> {
    let path = device_path(devices, params, "device")?;
    if device_at(devices, &path).and_then(Device::as_group).is_none() {
        return Err("the device is not a device group".into());
    }
    Ok(path)
}

/// The `branch` index parameter, checked against `group`.
fn branch_index(group: &DeviceGroup, params: &Value) -> Result<usize, CommandError> {
    let index = params
        .get("branch")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("branch must be a branch index, from 0, as in track.devices")?;
    if index >= group.branches.len() {
        return Err(format!("the group has no branch {index}; it has {}", group.branches.len()).into());
    }
    Ok(index)
}

impl Session {
    /// Whether the device at `path` on `track` is an instrument (a built-in, plug-in or
    /// instrument group), or `None` when it is not there. A frontend uses this to plan a drop.
    pub fn device_is_instrument(&self, track: suhina_model::TrackId, path: &[usize]) -> Option<bool> {
        let channel = self.project.channel_of_track(track)?;
        let device = suhina_model::device_at(&channel.devices, path)?;
        Some(kind_of(self, device) == Kind::Instrument)
    }

    /// Whether the device at `path` on `track` is a MIDI effect, or `None` when it is not there.
    pub fn device_is_midi_effect(&self, track: suhina_model::TrackId, path: &[usize]) -> Option<bool> {
        let channel = self.project.channel_of_track(track)?;
        let device = suhina_model::device_at(&channel.devices, path)?;
        Some(kind_of(self, device) == Kind::MidiEffect)
    }
}

/// Whether `device` is a MIDI effect, from the model alone (no plug-in catalog needed).
pub(crate) fn device_is_midi_effect(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => suhina_device_registry::info(id).is_some_and(|info| info.role == Role::MidiEffect),
        DeviceKind::Sd => {
            crate::devices::sd_graph(device).is_ok_and(|graph| graph.role == suhina_device_sdk::DeviceRole::MidiEffect)
        }
        _ => false,
    }
}

/// Where the first non-MIDI-effect device of a pad chain is: the pad's instrument slot when the
/// chain has one, or its length for an empty chain (or a chain of MIDI effects only).
pub(crate) fn pad_instrument_index(branch: &Branch) -> usize {
    branch.devices.iter().take_while(|device| device_is_midi_effect(device)).count()
}

/// What a device is to the rules of a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Instrument,
    MidiEffect,
    Effect,
}

/// What `device` is: an instrument (a group whose branches start with one counts), a MIDI
/// effect or an effect (everything else, unknown and missing devices included).
pub(crate) fn kind_of(session: &Session, device: &Device) -> Kind {
    match &device.kind {
        DeviceKind::Builtin(id) => match suhina_device_registry::info(id).map(|info| info.role) {
            Some(Role::Instrument) => Kind::Instrument,
            Some(Role::MidiEffect) => Kind::MidiEffect,
            _ => Kind::Effect,
        },
        DeviceKind::Sd => match crate::devices::sd_graph(device).map(|g| g.role) {
            Ok(suhina_device_sdk::DeviceRole::Instrument) => Kind::Instrument,
            Ok(suhina_device_sdk::DeviceRole::MidiEffect) => Kind::MidiEffect,
            _ => Kind::Effect,
        },
        DeviceKind::Faust { .. } => {
            if device.instrument {
                Kind::Instrument
            } else {
                Kind::Effect
            }
        }
        DeviceKind::Clap { .. }
        | DeviceKind::Vst3 { .. }
        | DeviceKind::Vst2 { .. }
        | DeviceKind::Au { .. }
        | DeviceKind::Au3 { .. } => {
            if device.instrument {
                Kind::Instrument
            } else {
                let found = session.plugins.env().and_then(|env| crate::plugins::device_plugin(&env.catalog, device));
                if found.is_some_and(|(m, _)| crate::is_instrument(m.plugin)) { Kind::Instrument } else { Kind::Effect }
            }
        }
        DeviceKind::Group(group) => {
            // A drum kit is an instrument even while its pads are empty: it takes the track's
            // notes and never passes audio through as an effect group.
            if group.drum_kit {
                return Kind::Instrument;
            }
            let starts = group
                .branches
                .iter()
                .filter_map(|b| b.devices.iter().find(|d| kind_of(session, d) != Kind::MidiEffect));
            if starts.into_iter().any(|d| kind_of(session, d) == Kind::Instrument) {
                Kind::Instrument
            } else {
                Kind::Effect
            }
        }
        DeviceKind::Foreign { .. } => {
            if device.instrument {
                Kind::Instrument
            } else {
                Kind::Effect
            }
        }
    }
}

/// Checks the rules of a chain (`docs/spec/device-groups.md` › Instruments in a group): on the
/// track, MIDI effects first, then at most one instrument (a device or an instrument group),
/// then effects; in a group, either no instrument at all and effects only (an effect group), or
/// an instrument group whose branches lead with optional MIDI effects, then an instrument, then
/// effects and no further instrument.
pub(crate) fn check_chain(session: &Session, devices: &[Device], plays_notes: bool) -> Result<(), CommandError> {
    let kinds: Vec<Kind> = devices.iter().map(|d| kind_of(session, d)).collect();
    let midi = kinds.iter().take_while(|k| **k == Kind::MidiEffect).count();
    if kinds.iter().skip(midi).any(|k| *k == Kind::MidiEffect) {
        return Err("MIDI effects go first in a track's chain".into());
    }
    if !plays_notes && midi > 0 {
        return Err("a MIDI effect goes on a MIDI track".into());
    }
    let instruments: Vec<usize> =
        kinds.iter().enumerate().filter(|(_, k)| **k == Kind::Instrument).map(|(i, _)| i).collect();
    if instruments.len() > 1 {
        return Err("a track has one instrument (or one instrument group)".into());
    }
    if let Some(&at) = instruments.first() {
        if !plays_notes {
            return Err("an instrument goes on a MIDI track".into());
        }
        if at != midi {
            return Err("the instrument (or instrument group) goes first in the chain, after the MIDI effects".into());
        }
    }
    for group in devices.iter().filter_map(Device::as_group) {
        check_group(session, group)?;
    }
    Ok(())
}

/// How far `devices` is from the rules [`check_chain`] checks, zero exactly when it holds them:
/// one fault for each MIDI effect after the chain's start, each MIDI effect or instrument on a
/// track that plays no notes, each instrument after the first, each effect before the
/// instrument, and each group that breaks the group rules. A chain an earlier build left broken
/// (#1673) can then be repaired an edit at a time: an edit that leaves no more faults than there
/// were is not refused.
fn chain_faults(session: &Session, devices: &[Device], plays_notes: bool) -> usize {
    let kinds: Vec<Kind> = devices.iter().map(|d| kind_of(session, d)).collect();
    let midi = kinds.iter().take_while(|k| **k == Kind::MidiEffect).count();
    let mut faults = kinds.iter().skip(midi).filter(|k| **k == Kind::MidiEffect).count();
    let instruments: Vec<usize> =
        kinds.iter().enumerate().filter(|(_, k)| **k == Kind::Instrument).map(|(i, _)| i).collect();
    if !plays_notes {
        faults += midi + instruments.len();
    }
    faults += instruments.len().saturating_sub(1);
    if let Some(&at) = instruments.first() {
        faults += kinds.get(midi..at).map_or(0, |before| before.iter().filter(|k| **k == Kind::Effect).count());
    }
    faults + devices.iter().filter_map(Device::as_group).filter(|g| check_group(session, g).is_err()).count()
}

fn check_group(session: &Session, group: &DeviceGroup) -> Result<(), CommandError> {
    if group.drum_kit && group.branches.len() != MAX_DRUM_PADS {
        return Err(format!("a drum kit has {MAX_DRUM_PADS} pads").into());
    }
    if group.drum_kit {
        if group.returns.len() > suhina_model::MAX_RETURNS {
            return Err(format!("a drum kit has at most {} returns", suhina_model::MAX_RETURNS).into());
        }
    } else if !group.returns.is_empty() {
        return Err("only a drum kit has effect returns".into());
    }
    for ret in &group.returns {
        if !ret.volume.is_finite() || ret.volume < 0.0 {
            return Err("a return's volume must be zero or more".into());
        }
        for device in &ret.devices {
            if kind_of(session, device) != Kind::Effect {
                return Err("a return holds effects only; instruments and MIDI effects stay on pads".into());
            }
        }
    }
    for branch in &group.branches {
        if branch.sends.len() > group.returns.len() {
            return Err("a pad has more sends than the kit has returns".into());
        }
        if branch.sends.iter().any(|s| !s.is_finite() || !(0.0..=1.0).contains(s)) {
            return Err("a pad's send must be from 0 to 1".into());
        }
    }
    let instrument_group = group.drum_kit
        || group.branches.iter().flat_map(|b| &b.devices).any(|device| kind_of(session, device) == Kind::Instrument);
    for branch in &group.branches {
        let kinds: Vec<Kind> = branch.devices.iter().map(|device| kind_of(session, device)).collect();
        let midi = kinds.iter().take_while(|kind| **kind == Kind::MidiEffect).count();
        if kinds.iter().skip(midi).any(|kind| *kind == Kind::MidiEffect) {
            return Err("MIDI effects go first in a branch's chain".into());
        }
        if !instrument_group {
            if midi > 0 {
                return Err("a MIDI effect goes in an instrument group".into());
            }
            continue;
        }
        let rest = &kinds[midi..];
        if rest.is_empty() {
            if !branch.devices.is_empty() {
                return Err("an instrument goes after a branch's MIDI effects".into());
            }
            continue;
        }
        if rest[0] != Kind::Instrument {
            return Err("an instrument group has an instrument first in every branch that is not empty".into());
        }
        if rest[1..].contains(&Kind::Instrument) {
            return Err("in a device group an instrument goes first in its branch".into());
        }
    }
    for inner in group
        .branches
        .iter()
        .flat_map(|b| &b.devices)
        .chain(group.returns.iter().flat_map(|r| &r.devices))
        .filter_map(Device::as_group)
    {
        check_group(session, inner)?;
    }
    Ok(())
}

/// Whether the track the parameters name plays notes.
fn plays_notes(session: &Session, params: &Value) -> Result<bool, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    Ok(session.project.track(track).is_some_and(|t| t.content.notes))
}

/// Applies `edit` to a copy of the track's devices, checks the chain's rules on the result and
/// keeps it only when they hold, so a refused edit changes nothing.
pub(crate) fn edit_chain<T>(
    session: &mut Session,
    params: &Value,
    edit: impl FnOnce(&mut Vec<Device>) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    let notes = plays_notes(session, params)?;
    let mut devices = device_channel_read(session, params)?.devices.clone();
    // How broken the chain is before the edit: one that already breaks the rules may still be
    // edited, as long as the edit does not make it worse (#1673).
    let faults_before = chain_faults(session, &devices, notes);
    let out = edit(&mut devices)?;
    if suhina_model::count_devices(&devices) > suhina_model::MAX_DEVICES {
        return Err(
            format!("a track holds at most {} devices, counting those in groups", suhina_model::MAX_DEVICES).into()
        );
    }
    if suhina_model::device_group_depth(&devices) > suhina_model::MAX_DEVICE_GROUP_DEPTH {
        return Err(format!("device groups nest at most {} deep", suhina_model::MAX_DEVICE_GROUP_DEPTH).into());
    }
    if let Err(broken) = check_chain(session, &devices, notes)
        && (faults_before == 0 || chain_faults(session, &devices, notes) > faults_before)
    {
        return Err(broken);
    }
    device_channel(session, params)?.devices = devices;
    Ok(out)
}

/// Adds `device` at the `position` path when it is inside a group (`"2/1/3"`), with the group
/// rules checked; `None` when the position is on the track itself, which the adding command
/// handles as before.
pub(crate) fn insert_into_group(
    session: &mut Session,
    params: &Value,
    device: Device,
) -> Result<Option<Value>, CommandError> {
    if Args::new(params).value("position").and_then(parse_path).is_none_or(|p| p.len() < 2) {
        return Ok(None);
    }
    let instrument = kind_of(session, &device) == Kind::Instrument;
    edit_chain(session, params, |devices| {
        let (parent, index) = position_path(devices, params, "position")?.ok_or("position is missing")?;
        // Dropping an instrument on an untouched drum kit pad replaces its silent default
        // Sampler instead of starting a second instrument in the branch. A configured pad is
        // left to the chain rules and refused rather than losing its devices.
        if instrument
            && index == 0
            && parent.len() >= 2
            && let Some((&branch_index, group_path)) = parent.split_last()
            && device_at(devices, group_path).and_then(Device::as_group).is_some_and(|group| group.drum_kit)
            && let Some(branch) = device_at_mut(devices, group_path)
                .and_then(Device::as_group_mut)
                .and_then(|group| group.branches.get_mut(branch_index))
            && branch.is_unused_pad(branch_index)
        {
            branch.devices = vec![device];
            let mut path = parent;
            path.push(0);
            return Ok(Some(path_value(&path)));
        }
        container_mut(devices, &parent).ok_or("the position is missing")?.insert(index, device);
        let mut path = parent;
        path.push(index);
        Ok(Some(path_value(&path)))
    })
}

/// `device.group {track, device, count?, name?}`: puts `count` consecutive devices from the
/// one at `device` into a new group of one branch, in the place of the first.
pub(crate) fn group(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let count = match Args::new(params).value("count") {
        None => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n >= 1)
            .ok_or("count must be a whole number from 1")?,
    };
    let name = Args::new(params).raw_str("name").map(str::to_owned);
    edit_chain(session, params, |devices| {
        let path = device_path(devices, params, "device")?;
        let (&first, parent) = path.split_last().ok_or("the device path is empty")?;
        let list = container_mut(devices, parent).ok_or("the device is missing")?;
        if first + count > list.len() {
            return Err(format!("there are only {} devices from there", list.len() - first).into());
        }
        let moved: Vec<Device> = list.drain(first..first + count).collect();
        let name = name.unwrap_or_else(|| {
            if count == 1 { moved.first().map_or_else(String::new, |d| d.name.clone()) } else { "Group".into() }
        });
        let branch = Branch { devices: moved, ..Branch::new("Branch 1") };
        list.insert(first, Device::group(name.clone(), DeviceGroup::with_branches(vec![branch])));
        Ok(json!({ "device": path_value(&path), "name": name, "devices": count }))
    })
}

/// `device.ungroup {track, device}`: puts the devices of a group's one branch in its place.
pub(crate) fn ungroup(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_chain(session, params, |devices| {
        let path = group_path(devices, params)?;
        let (&index, parent) = path.split_last().ok_or("the device path is empty")?;
        let list = container_mut(devices, parent).ok_or("the device is missing")?;
        let group = list.get(index).and_then(Device::as_group).ok_or("the device is not a device group")?;
        if group.drum_kit {
            return Err("a drum kit cannot be ungrouped".into());
        }
        if group.branches.len() > 1 {
            return Err("only a group of one branch can be ungrouped; its branches' sum is not a serial chain".into());
        }
        let removed = list.remove(index);
        let inner: Vec<Device> = match removed.kind {
            DeviceKind::Group(group) => group.branches.into_iter().flat_map(|b| b.devices).collect(),
            _ => Vec::new(),
        };
        let count = inner.len();
        for (offset, device) in inner.into_iter().enumerate() {
            list.insert(index + offset, device);
        }
        Ok(json!({ "device": path_value(&path), "devices": count }))
    })
}

/// `device.addGroup {track, position?, name?}`: an empty effect group with one empty branch.
pub(crate) fn add_group(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").unwrap_or("Group").to_owned();
    edit_chain(session, params, |devices| {
        let (parent, index) = match position_path(devices, params, "position")? {
            Some(at) => at,
            None => (Vec::new(), devices.len()),
        };
        let list = container_mut(devices, &parent).ok_or("the position is missing")?;
        list.insert(index, Device::group(name.clone(), DeviceGroup::default()));
        let mut path = parent;
        path.push(index);
        Ok(json!({ "device": path_value(&path), "name": name }))
    })
}

/// Inserts an instrument `device` where `params.position` says, or after the MIDI effects that
/// lead the chain when left out. On the track itself it takes the track's instrument's place,
/// keeping the effects after it, as `device.add` does; inside a group's branch it is added under
/// the group rules. The chain rules and the device count are checked as for any device. Returns
/// the device's path and the name of the instrument it replaced, when there was one.
pub(crate) fn insert_instrument(
    session: &mut Session,
    params: &Value,
    device: Device,
) -> Result<(Value, Option<String>), CommandError> {
    let (middle, replaced) = {
        let devices = &device_channel_read(session, params)?.devices;
        let middle = devices.iter().take_while(|d| kind_of(session, d) == Kind::MidiEffect).count();
        let replaced = devices
            .iter()
            .enumerate()
            .find(|(_, d)| kind_of(session, d) == Kind::Instrument)
            .map(|(at, d)| (at, d.name.clone()));
        (middle, replaced)
    };
    edit_chain(session, params, |devices| {
        let (parent, index) = match position_path(devices, params, "position")? {
            Some(at) => at,
            None => (Vec::new(), middle),
        };
        if !parent.is_empty() {
            // As `insert_into_group`: an instrument dropped on an untouched pad replaces its
            // silent default Sampler instead of starting a second instrument in the branch.
            if index == 0
                && parent.len() >= 2
                && let Some((&branch_index, group_path)) = parent.split_last()
                && device_at(devices, group_path).and_then(Device::as_group).is_some_and(|group| group.drum_kit)
                && let Some(branch) = device_at_mut(devices, group_path)
                    .and_then(Device::as_group_mut)
                    .and_then(|group| group.branches.get_mut(branch_index))
                && branch.is_unused_pad(branch_index)
            {
                branch.devices = vec![device.clone()];
                let mut path = parent;
                path.push(0);
                return Ok((path_value(&path), None));
            }
            let list = container_mut(devices, &parent).ok_or("the position is missing")?;
            list.insert(index, device.clone());
            let mut path = parent;
            path.push(index);
            return Ok((path_value(&path), None));
        }
        if index != middle {
            return Err(format!("an instrument goes after the track's {middle} MIDI effects").into());
        }
        let index = match &replaced {
            Some((at, _)) if *at < devices.len() => {
                devices.remove(*at);
                *at
            }
            _ => index,
        };
        devices.insert(index, device);
        Ok((path_value(&[index]), replaced.map(|(_, name)| name)))
    })
}

/// `device.addDrumKit {track, position?, name?}`: 128 pads, one for each MIDI key from 0 up,
/// each with a Sampler at its note; a pad is silent until a sample is dropped on it.
pub(crate) fn add_drum_kit(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").unwrap_or("Drum Kit").to_owned();
    let pads = (0..MAX_DRUM_PADS)
        .map(|i| {
            let key = i as u8;
            let mut pad = Branch::pad(format!("Pad {}", i + 1), key);
            pad.devices.push(fresh_sampler(key));
            pad
        })
        .collect();
    let (at, replaced) = insert_instrument(session, params, Device::drum_kit(name.clone(), pads))?;
    Ok(json!({ "device": at, "id": "drum-kit", "name": name, "pads": MAX_DRUM_PADS, "replaced": replaced }))
}

/// `device.move {track, device, to}`: moves a device before the position `to`, along the chain,
/// between branches, into or out of a group. Macro mappings name it by its id, so they follow it
/// while it stays in its group; those whose device leaves the group go (`drop_lost_mappings`).
pub(crate) fn move_device(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_chain(session, params, |devices| {
        let from = device_path(devices, params, "device")?;
        let (to_parent, to_index) =
            position_path(devices, params, "to")?.ok_or("to must be the position to move the device before")?;
        // Into itself: a group cannot go inside its own branches.
        if to_parent.len() >= from.len() && to_parent.starts_with(&from) {
            return Err("a group cannot move into itself".into());
        }
        let (&from_index, from_parent) = from.split_last().ok_or("the device path is empty")?;
        // Where `to` lands once the device is out of its list: a place after it in the same list
        // moves up by one, and so does a path that goes through a later device of that list.
        let mut to_parent = to_parent;
        let mut to_index = to_index;
        if to_parent.as_slice() == from_parent {
            if to_index > from_index {
                to_index -= 1;
            }
        } else if to_parent.len() > from_parent.len()
            && to_parent.starts_with(from_parent)
            && let Some(step) = to_parent.get_mut(from_parent.len())
            && *step > from_index
        {
            *step -= 1;
        }
        let device = container_mut(devices, from_parent).ok_or("the device is missing")?.remove(from_index);
        let list = container_mut(devices, &to_parent).ok_or("the position is missing")?;
        let to_index = to_index.min(list.len());
        list.insert(to_index, device);
        let mut path = to_parent.clone();
        path.push(to_index);
        Ok(json!({ "device": path_value(&path) }))
    })
}

/// `device.showPage {track, device, page}`: the page the device's panel shows, kept with the
/// project outside the undo history (view state, `docs/spec/sdk-custom-ui.md` › Compact and
/// expanded panels). Whether it changed.
pub(crate) fn show_page(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let devices = &crate::commands::device_channel_read(session, params)?.devices;
    let path = device_path(devices, params, "device")?;
    let id = device_at(devices, &path).ok_or("the device is missing")?.id;
    let page = params.get("page").and_then(Value::as_u64).ok_or("page must be a whole number from 0 to 15")?;
    let page = u16::try_from(page)
        .ok()
        .filter(|page| *page <= suhina_model::MAX_PANEL_PAGE)
        .ok_or("page must be a whole number from 0 to 15")?;
    let changed = session.project.set_panel_page(id, page);
    Ok(json!({ "page": page, "changed": changed }))
}

/// `device.duplicate {track, device}`: a copy of a device (a group with everything in it) next
/// to it. A plug-in's copy starts with the state its project device has.
pub(crate) fn duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    // A running plug-in's state as it is now, as device.copy takes it.
    let (heard, _) = session.heard();
    let heard_devices = heard.channel_of_track(track).map(|c| c.devices.clone());
    let channel = device_channel_read(session, params)?;
    let (channel, path) = (channel.id, device_path(&channel.devices, params, "device")?);
    let original = device_at(&device_channel_read(session, params)?.devices, &path).ok_or("the device is missing")?;
    let folds = crate::devices::folds_of(&session.project, original);
    let mut at = path.clone();
    *at.last_mut().ok_or("the device path is empty")? += 1;
    let made = edit_chain(session, params, |devices| {
        let copy = heard_devices
            .as_deref()
            .and_then(|heard| device_at(heard, &path))
            .or_else(|| device_at(devices, &path))
            .cloned()
            .ok_or("the device is missing")?;
        let (&index, parent) = path.split_last().ok_or("the device path is empty")?;
        let list = container_mut(devices, parent).ok_or("the device is missing")?;
        list.insert(index + 1, copy);
        Ok(json!({ "device": path_value(&at) }))
    })?;
    crate::devices::fold_copies(&mut session.project, channel, &[at], &[folds])?;
    Ok(made)
}

/// Runs `edit` on the group `params.device` names and its branch list.
pub(crate) fn edit_group<T>(
    session: &mut Session,
    params: &Value,
    edit: impl FnOnce(&mut DeviceGroup) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    edit_chain(session, params, |devices| {
        let path = group_path(devices, params)?;
        let group =
            device_at_mut(devices, &path).and_then(Device::as_group_mut).ok_or("the device is not a device group")?;
        edit(group)
    })
}

/// `branch.add {track, device, position?, name?}`: an empty branch.
pub(crate) fn branch_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").map(str::to_owned);
    edit_group(session, params, |group| {
        if group.drum_kit {
            return Err("a drum kit has 128 pads; branch.add does not change them".into());
        }
        if group.branches.len() >= MAX_BRANCHES {
            return Err(format!("a device group holds at most {MAX_BRANCHES} branches").into());
        }
        let position = match Args::new(params).value("position") {
            None => group.branches.len(),
            Some(v) => v
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n <= group.branches.len())
                .ok_or_else(|| format!("position must be from 0 to {}", group.branches.len()))?,
        };
        let name = name.unwrap_or_else(|| format!("Branch {}", group.branches.len() + 1));
        group.branches.insert(position, Branch::new(name.clone()));
        Ok(json!({ "branch": position, "name": name }))
    })
}

/// `branch.remove {track, device, branch}`: removes a branch with its devices and their
/// mappings; the last branch stays.
pub(crate) fn branch_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_group(session, params, |group| {
        if group.drum_kit {
            return Err("a drum kit has 128 pads; branch.remove does not change them".into());
        }
        let index = branch_index(group, params)?;
        if group.branches.len() == 1 {
            return Err("a device group keeps at least one branch".into());
        }
        // Its devices' mappings go after the edit (`drop_lost_mappings`).
        let removed = group.branches.remove(index);
        Ok(json!({ "removed": removed.name, "branches": group.branches.len() }))
    })
}

/// Folds the devices of the branch (or pad) `to` of the group `params.device` names as those of
/// `from`, which it is a copy of, are folded.
fn fold_branch_copy(session: &mut Session, params: &Value, from: usize, to: usize) -> Result<(), CommandError> {
    session.project.assign_ids()?;
    let devices = &device_channel_read(session, params)?.devices;
    let path = group_path(devices, params)?;
    let group = device_at(devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
    let inside = |branch: usize| group.branches.get(branch).map_or(&[][..], |b| &b.devices);
    let copies = suhina_model::walk_devices(inside(from)).into_iter().zip(suhina_model::walk_devices(inside(to)));
    let folded = &session.project.collapsed_devices;
    let ids = copies.filter(|((_, d), _)| folded.contains(&d.id)).map(|(_, (_, copy))| copy.id).collect();
    crate::devices::fold(&mut session.project, ids);
    Ok(())
}

/// `branch.duplicate {track, device, branch}`: a copy of a branch next to it.
pub(crate) fn branch_duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (from, made) = edit_group(session, params, |group| {
        if group.drum_kit {
            return Err("a drum kit has 128 pads; branch.duplicate does not change them".into());
        }
        let index = branch_index(group, params)?;
        if group.branches.len() >= MAX_BRANCHES {
            return Err(format!("a device group holds at most {MAX_BRANCHES} branches").into());
        }
        let copy = group.branches.get(index).cloned().ok_or("the branch is missing")?;
        group.branches.insert(index + 1, copy);
        Ok((index, json!({ "branch": index + 1 })))
    })?;
    fold_branch_copy(session, params, from, from + 1)?;
    Ok(made)
}

/// `branch.rename {track, device, branch, name}`.
pub(crate) fn branch_rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").ok_or("name must be text")?.to_owned();
    edit_group(session, params, |group| {
        let index = branch_index(group, params)?;
        let branch = group.branches.get_mut(index).ok_or("the branch is missing")?;
        branch.name.clone_from(&name);
        Ok(json!({ "branch": index, "name": name }))
    })
}

/// The pad a `pad.*` command names, checked against `group`.
fn pad_index(group: &DeviceGroup, params: &Value) -> Result<usize, CommandError> {
    if !group.drum_kit {
        return Err("the device is not a drum kit".into());
    }
    let index = Args::new(params).index("pad", "from 0, as in track.devices")?;
    if index >= group.branches.len() {
        return Err(format!("the drum kit has no pad {index}; it has {}", group.branches.len()).into());
    }
    Ok(index)
}

/// A default silent Sampler on pad `key`, with the pad's root and one-shot playback.
fn fresh_sampler(key: u8) -> Device {
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.params = vec![DeviceParam::new("root", f64::from(key)), DeviceParam::new("playback", 1.0)];
    sampler
}

/// Every Sampler in `devices` (inside nested groups too) whose root was `old` follows the pad's
/// new note `new`, so its sample keeps its pitch.
fn follow_note_devices(devices: &mut [Device], old: u8, new: u8) {
    for device in devices {
        match &mut device.kind {
            DeviceKind::Builtin(id) if id == "sampler" => match device.params.iter_mut().find(|p| p.id == "root") {
                Some(root) if root.value == f64::from(old) => root.value = f64::from(new),
                None if old == 60 => device.params.push(DeviceParam::new("root", f64::from(new))),
                _ => {}
            },
            DeviceKind::Group(group) if !group.drum_kit => {
                for branch in &mut group.branches {
                    follow_note_devices(&mut branch.devices, old, new);
                }
                for ret in &mut group.returns {
                    follow_note_devices(&mut ret.devices, old, new);
                }
            }
            _ => {}
        }
    }
}

fn follow_pad_note(pad: &mut Branch, old: u8, new: u8) {
    follow_note_devices(&mut pad.devices, old, new);
}

/// Refuses a pad note change that would rewrite the `root` of a Sampler on `branch` while a
/// macro maps it. `path` is the group's path on the track.
fn refuse_mapped_pad_note(
    devices: &[Device],
    group_path: &[usize],
    pad: usize,
    branch: &Branch,
    old: u8,
    new: u8,
) -> Result<(), CommandError> {
    if old == new {
        return Ok(());
    }
    fn check(channel_devices: &[Device], path: &[usize], devices: &[Device], old: u8) -> Result<(), CommandError> {
        for (index, device) in devices.iter().enumerate() {
            let mut at = path.to_vec();
            at.push(index);
            match &device.kind {
                DeviceKind::Builtin(id) if id == "sampler" => {
                    let changes = match device.params.iter().find(|p| p.id == "root") {
                        Some(root) => root.value == f64::from(old),
                        None => old == 60,
                    };
                    if changes {
                        crate::macros::refuse_direct_write(channel_devices, &at, &["root"], "changing a pad's note")?;
                    }
                }
                DeviceKind::Group(group) if !group.drum_kit => {
                    for (b, branch) in group.branches.iter().enumerate() {
                        let mut branch_path = at.clone();
                        branch_path.push(b);
                        check(channel_devices, &branch_path, &branch.devices, old)?;
                    }
                    for (r, ret) in group.returns.iter().enumerate() {
                        let mut return_path = at.clone();
                        return_path.push(MAX_DRUM_PADS + r);
                        check(channel_devices, &return_path, &ret.devices, old)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    let mut prefix = group_path.to_vec();
    prefix.push(pad);
    check(devices, &prefix, &branch.devices, old)
}

/// Refuses loading a sample into the pad's Sampler while a macro maps one of the parameters the
/// load rewrites.
pub(crate) fn refuse_mapped_pad_sample(
    devices: &[Device],
    group_path: &[usize],
    pad: usize,
    branch: &Branch,
) -> Result<(), CommandError> {
    let slot = pad_instrument_index(branch);
    let Some(device) = branch.devices.get(slot) else { return Ok(()) };
    let mut path = group_path.to_vec();
    path.extend([pad, slot]);
    crate::devices::refuse_mapped_sample_load(devices, &path, device)
}

/// `pad.setNote {track, device, pad, key}`: the one note the pad plays. A Sampler on the pad
/// follows the note when its root was the old one, so its sample keeps its pitch.
pub(crate) fn pad_set_note(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let key = Args::new(params).index("key", "from 0 to 127")?;
    if key > 127 {
        return Err("key must be from 0 to 127".into());
    }
    let key = key as u8;
    {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let pad = group.branches.get(index).ok_or("the pad is missing")?;
        refuse_mapped_pad_note(&channel.devices, &path, index, pad, pad.key_low, key)?;
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let pad = group.branches.get_mut(index).ok_or("the pad is missing")?;
        let old = pad.key_low;
        pad.key_low = key;
        pad.key_high = key;
        follow_pad_note(pad, old, key);
        Ok(json!({ "pad": index, "key": key }))
    })
}

/// `pad.setVelocityRange {track, device, pad, low, high}`: the velocity range the pad plays, from 1
/// to 127.
pub(crate) fn pad_set_velocity_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let low = Args::new(params).index("low", "from 1 to 127")?;
    let high = Args::new(params).index("high", "from 1 to 127")?;
    if !(1..=127).contains(&low) {
        return Err("low must be from 1 to 127".into());
    }
    if !(1..=127).contains(&high) {
        return Err("high must be from 1 to 127".into());
    }
    if high < low {
        return Err("high must be at least low".into());
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let pad = group.branches.get_mut(index).ok_or("the pad is missing")?;
        pad.velocity_low = low as u8;
        pad.velocity_high = high as u8;
        Ok(json!({ "pad": index, "velocity_low": low, "velocity_high": high }))
    })
}

/// `pad.setChoke {track, device, pad, choke}`: 0 clears the pad's own choke group, letting its
/// instrument's declared group apply; a note on a pad in group 1 to 16 cuts the other pads in
/// the same group.
pub(crate) fn pad_set_choke(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let choke = Args::new(params).index("choke", "from 0 to 16")?;
    if choke > usize::from(MAX_CHOKE_GROUP) {
        return Err(format!("choke must be from 0 to {MAX_CHOKE_GROUP}; 0 clears the pad's own group").into());
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let pad = group.branches.get_mut(index).ok_or("the pad is missing")?;
        pad.choke = choke as u8;
        Ok(json!({ "pad": index, "choke": choke }))
    })
}

/// `pad.setOutNote {track, device, pad, note?}`: the note the pad sends to its instrument; left
/// out (or null) passes the trigger key through.
pub(crate) fn pad_set_out_note(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let note = match Args::new(params).opt_index("note", "from 0 to 127")? {
        Some(note) if note > 127 => return Err("note must be from 0 to 127".into()),
        Some(note) => Some(note as u8),
        None => None,
    };
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let pad = group.branches.get_mut(index).ok_or("the pad is missing")?;
        pad.out_note = note;
        Ok(json!({ "pad": index, "out_note": note }))
    })
}

/// `pad.loadSample {track, device, pad, path}`: loads a sample into a pad's Sampler in one
/// undo step. An empty pad first gets a Sampler with the pad's note as its root and one-shot
/// playback after any leading MIDI effects; a pad whose instrument is not a Sampler is refused.
pub(crate) fn pad_load_sample(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Args::new(params).raw_str("path").ok_or("path must be an audio file")?;
    let path = crate::files::absolute(Path::new(path));
    // Decode before the edit: a failed read changes neither the project nor the pad's undo step.
    let audio = crate::devices::decoded_sample(session, &path)?;
    let fallback = session.player().map_or(session.project().transport.tempo_bpm, |p| p.monitor().tempo_bpm());
    let track = track_or_main_id(&session.project, params)?;
    let group_path = {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let pad = group.branches.get(index).ok_or("the pad is missing")?;
        refuse_mapped_pad_sample(&channel.devices, &path, index, pad)?;
        path
    };
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let pad = group.branches.get_mut(index).ok_or("the pad is missing")?;
        let slot = pad_instrument_index(pad);
        match pad.devices.get_mut(slot) {
            None => {
                let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
                sampler.params =
                    vec![DeviceParam::new("root", f64::from(pad.key_low)), DeviceParam::new("playback", 1.0)];
                pad.devices.insert(slot, sampler);
            }
            Some(first) if matches!(&first.kind, DeviceKind::Builtin(id) if id == "sampler") => {}
            Some(_) => return Err("the pad's first instrument is not a Sampler".into()),
        }
        let device = pad.devices.get_mut(slot).ok_or("the pad has no device")?;
        let bpm = crate::devices::load_sampler_sample(device, &path, &audio, fallback);
        let mut at = group_path.clone();
        at.push(index);
        at.push(slot);
        Ok(json!({
            "track": track.0,
            "pad": index,
            "device": path_value(&at),
            "path": path.display().to_string(),
            "frames": audio.frames(),
            "source_bpm": bpm,
        }))
    })
}

/// `pad.clear {track, device, pad}`: removes every device from a pad in one undo step; its
/// note, ranges, choke group and level stay.
pub(crate) fn pad_clear(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        group.branches.get_mut(index).ok_or("the pad is missing")?.devices.clear();
        Ok(json!({ "pad": index }))
    })
}

/// The pad `to` names, checked against `group`.
fn pad_destination(group: &DeviceGroup, params: &Value) -> Result<usize, CommandError> {
    let to = Args::new(params).index("to", "from 0, as in track.devices")?;
    if to >= group.branches.len() {
        return Err(format!("the drum kit has no pad {to}; it has {}", group.branches.len()).into());
    }
    Ok(to)
}

/// The pad a move, copy or swap starts from; an empty pad has no chain to move.
fn pad_source(group: &DeviceGroup, index: usize) -> Result<&Branch, CommandError> {
    let pad = group.branches.get(index).ok_or("the pad is missing")?;
    if pad.devices.is_empty() {
        return Err("the pad has no devices to move or copy".into());
    }
    Ok(pad)
}

/// Where a pad gesture may put a chain: a cleared, untouched pad, an untouched fresh pad with
/// its Sampler, or a configured pad (which a move may only swap with).
enum PadPlace {
    EmptyUntouched,
    Unused,
    Configured,
}

fn pad_place(pad: &Branch, to: usize) -> PadPlace {
    if pad.devices.is_empty() {
        if pad.is_empty_untouched_pad(to) { PadPlace::EmptyUntouched } else { PadPlace::Configured }
    } else if pad.is_unused_pad(to) {
        PadPlace::Unused
    } else {
        PadPlace::Configured
    }
}

/// Retunes `pad` for a new slot's key range; a Sampler first on it whose root followed the old
/// note follows the destination's.
fn retune_pad(pad: &mut Branch, old_key: u8, new_key: u8) {
    follow_pad_note(pad, old_key, new_key);
    pad.key_low = new_key;
    pad.key_high = new_key;
}

/// `pad.move {track, device, pad, to}`: moves a pad's whole chain, name, level, pan, mute,
/// solo, velocity range and choke group to an empty or untouched pad in one undo step. On an
/// empty pad the source note travels; on an untouched pad the chain plays on the destination's
/// key and its Sampler root follows it. The source becomes an empty pad at its own index and
/// default note.
pub(crate) fn pad_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let destination_key = Args::new(params).opt_bool("destinationKey")?.unwrap_or(false);
    {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to != index {
            let source = pad_source(group, index)?;
            let destination = group.branches.get(to).ok_or("the pad is missing")?;
            let retunes = match pad_place(destination, to) {
                PadPlace::EmptyUntouched => destination_key,
                PadPlace::Unused => true,
                PadPlace::Configured => false,
            };
            if retunes {
                refuse_mapped_pad_note(&channel.devices, &path, index, source, source.key_low, destination.key_low)?;
            }
        }
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to == index {
            return Err("a pad cannot move to itself".into());
        }
        let source = pad_source(group, index)?.clone();
        let destination = group.branches.get(to).ok_or("the pad is missing")?.clone();
        let mut moved = source;
        let place = pad_place(&destination, to);
        match place {
            PadPlace::EmptyUntouched if !destination_key => {}
            PadPlace::EmptyUntouched | PadPlace::Unused => {
                let old = moved.key_low;
                let key = destination.key_low;
                retune_pad(&mut moved, old, key);
            }
            PadPlace::Configured => {
                return Err("the destination pad is not empty; clear it first".into());
            }
        }
        group.branches[to] = moved;
        group.branches[index] = Branch::pad(format!("Pad {}", index + 1), index as u8);
        Ok(json!({ "pad": index, "to": to }))
    })
}

/// `pad.copy {track, device, pad, to}`: copies a pad's whole chain and settings to an empty or
/// untouched pad in one undo step, giving its devices new ids. On an untouched pad the copy
/// plays on the destination's key, with its Sampler root following it; a configured pad is
/// never overwritten.
pub(crate) fn pad_copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let destination_key = Args::new(params).opt_bool("destinationKey")?.unwrap_or(false);
    {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to != index {
            let source = pad_source(group, index)?;
            let destination = group.branches.get(to).ok_or("the pad is missing")?;
            let retunes = match pad_place(destination, to) {
                PadPlace::EmptyUntouched => destination_key,
                PadPlace::Unused => true,
                PadPlace::Configured => false,
            };
            if retunes {
                refuse_mapped_pad_note(&channel.devices, &path, index, source, source.key_low, destination.key_low)?;
            }
        }
    }
    let (from, to, made) = edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to == index {
            return Err("a pad cannot copy to itself".into());
        }
        let mut source = pad_source(group, index)?.clone();
        let destination = group.branches.get(to).ok_or("the pad is missing")?.clone();
        match pad_place(&destination, to) {
            PadPlace::EmptyUntouched if !destination_key => {}
            PadPlace::EmptyUntouched | PadPlace::Unused => {
                let old = source.key_low;
                let key = destination.key_low;
                retune_pad(&mut source, old, key);
            }
            PadPlace::Configured => {
                return Err("the destination pad is not empty; clear it first".into());
            }
        }
        for device in &mut source.devices {
            device.forget_ids();
        }
        group.branches[to] = source;
        Ok((index, to, json!({ "pad": index, "to": to })))
    })?;
    fold_branch_copy(session, params, from, to)?;
    Ok(made)
}

/// `pad.layer {track, device, pad, to}`: moves the source pad's device chain into a nested
/// instrument group on the destination pad, alongside the destination's chain. The destination
/// pad keeps its key, velocity range, choke group, outgoing note, level, pan, mute, solo, name
/// and sends, which apply to every layer; the source becomes an empty pad at its own index and
/// default note.
pub(crate) fn pad_layer(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to != index {
            let source = group.branches.get(index).ok_or("the pad is missing")?;
            let destination = group.branches.get(to).ok_or("the pad is missing")?;
            if !source.devices.is_empty() && !destination.devices.is_empty() {
                refuse_mapped_pad_note(&channel.devices, &path, index, source, source.key_low, destination.key_low)?;
            }
        }
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to == index {
            return Err("a pad cannot layer onto itself".into());
        }
        let source = group.branches.get(index).ok_or("the pad is missing")?.clone();
        if source.devices.is_empty() {
            return Err("the source pad has no devices to layer".into());
        }
        let destination = group.branches.get(to).ok_or("the pad is missing")?.clone();
        if destination.devices.is_empty() {
            return Err("the destination pad is empty; move the chain there instead".into());
        }
        let mut source = source;
        let old_key = source.key_low;
        follow_pad_note(&mut source, old_key, destination.key_low);
        let source_layer = Branch { devices: source.devices, ..Branch::new(source.name.clone()) };
        let destination_devices = match destination.devices.as_slice() {
            [device]
                if device.name == "Layers"
                    && device.as_group().is_some_and(|g| !g.drum_kit && g.returns.is_empty()) =>
            {
                let mut device = device.clone();
                let layers = device.as_group_mut().ok_or("the pad's layer group is missing")?;
                if layers.branches.len() >= MAX_BRANCHES {
                    return Err(format!("a pad holds at most {MAX_BRANCHES} layers").into());
                }
                layers.branches.push(source_layer);
                vec![device]
            }
            _ => {
                let target_layer = Branch { devices: destination.devices, ..Branch::new(destination.name) };
                vec![Device::group("Layers", DeviceGroup::with_branches(vec![target_layer, source_layer]))]
            }
        };
        group.branches[to].devices = destination_devices;
        group.branches[index] = Branch::pad(format!("Pad {}", index + 1), index as u8);
        Ok(json!({ "pad": index, "to": to, "layered": true }))
    })
}

/// `pad.swap {track, device, pad, to}`: swaps the two pads' whole chains, names, levels, pans,
/// mute and solo, velocity ranges and choke groups in one undo step. Each pad keeps its slot's
/// key range, and a Sampler root that followed its old note follows the destination's key.
pub(crate) fn pad_swap(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    {
        let channel = device_channel_read(session, params)?;
        let path = group_path(&channel.devices, params)?;
        let group =
            device_at(&channel.devices, &path).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to != index {
            let from = group.branches.get(index).ok_or("the pad is missing")?;
            let into = group.branches.get(to).ok_or("the pad is missing")?;
            refuse_mapped_pad_note(&channel.devices, &path, index, from, from.key_low, into.key_low)?;
            refuse_mapped_pad_note(&channel.devices, &path, to, into, into.key_low, from.key_low)?;
        }
    }
    edit_group(session, params, |group| {
        let index = pad_index(group, params)?;
        let to = pad_destination(group, params)?;
        if to == index {
            return Err("a pad cannot swap with itself".into());
        }
        let mut from = group.branches.get(index).cloned().ok_or("the pad is missing")?;
        let mut into = group.branches.get(to).cloned().ok_or("the pad is missing")?;
        let (from_low, from_high) = (from.key_low, from.key_high);
        let (to_low, to_high) = (into.key_low, into.key_high);
        follow_pad_note(&mut from, from_low, to_low);
        follow_pad_note(&mut into, to_low, from_low);
        from.key_low = to_low;
        from.key_high = to_high;
        into.key_low = from_low;
        into.key_high = from_high;
        group.branches[index] = into;
        group.branches[to] = from;
        Ok(json!({ "pad": index, "to": to, "swapped": true }))
    })
}

/// The return `params.return_ref`? helper: a `return` index on a drum kit, checked against group.
fn return_index(group: &DeviceGroup, params: &Value) -> Result<usize, CommandError> {
    if !group.drum_kit {
        return Err("the device is not a drum kit".into());
    }
    let index = Args::new(params).index("return", "from 0, as in branch.setMute's branch")?;
    if index >= group.returns.len() {
        return Err(format!("the drum kit has no return {index}; it has {}", group.returns.len()).into());
    }
    Ok(index)
}

/// `return.add {track, device, name?}`: adds an empty shared effect return to a drum kit; every
/// pad gains a send to it at 0.
pub(crate) fn return_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").map(str::to_owned);
    edit_group(session, params, |group| {
        if !group.drum_kit {
            return Err("only a drum kit has effect returns".into());
        }
        if group.returns.len() >= suhina_model::MAX_RETURNS {
            return Err(format!("a drum kit has at most {} returns", suhina_model::MAX_RETURNS).into());
        }
        let index = group.returns.len();
        let name = name.unwrap_or_else(|| format!("Return {}", index + 1));
        group.returns.push(suhina_model::ReturnChain::new(name.clone()));
        for branch in &mut group.branches {
            if branch.sends.len() < group.returns.len() {
                branch.sends.resize(group.returns.len(), 0.0);
            }
        }
        Ok(json!({ "return": index, "name": name }))
    })
}

/// `return.remove {track, device, return}`: removes a return and drops its send from every pad.
pub(crate) fn return_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_group(session, params, |group| {
        let index = return_index(group, params)?;
        let removed = group.returns.remove(index);
        for branch in &mut group.branches {
            if branch.sends.len() > index {
                branch.sends.remove(index);
            }
        }
        Ok(json!({ "return": index, "removed": removed.name, "returns": group.returns.len() }))
    })
}

/// `return.rename {track, device, return, name}`.
pub(crate) fn return_rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").ok_or("name must be text")?.to_owned();
    edit_group(session, params, |group| {
        let index = return_index(group, params)?;
        group.returns.get_mut(index).ok_or("the return is missing")?.name.clone_from(&name);
        Ok(json!({ "return": index, "name": name }))
    })
}

/// `return.setVolume {track, device, return, db}`: the return's output gain in decibels.
pub(crate) fn return_set_volume(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = Args::new(params).f64_or_neg_infinity("db")?;
    if db > crate::commands::MAX_VOLUME_DB {
        return Err(format!("db must be at most +{}, got {db}", crate::commands::MAX_VOLUME_DB).into());
    }
    let volume = crate::commands::gain_of_db(db);
    let (index, value) = edit_group(session, params, |group| {
        let index = return_index(group, params)?;
        group.returns.get_mut(index).ok_or("the return is missing")?.volume = volume;
        Ok((index, json!({ "return": index, "volume": volume, "volume_db": crate::commands::to_db(volume) })))
    })?;
    Ok(live_branch(session, params, MAX_DRUM_PADS + index, suhina_engine::BranchValue::Volume, volume, value))
}

/// `return.setMute {track, device, return, mute}`: a muted return keeps its effects running.
pub(crate) fn return_set_mute(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mute = Args::new(params).bool("mute")?;
    let (index, value) = edit_group(session, params, |group| {
        let index = return_index(group, params)?;
        group.returns.get_mut(index).ok_or("the return is missing")?.mute = mute;
        Ok((index, json!({ "return": index, "mute": mute })))
    })?;
    Ok(live_branch(
        session,
        params,
        MAX_DRUM_PADS + index,
        suhina_engine::BranchValue::Mute,
        f64::from(u8::from(mute)),
        value,
    ))
}

/// `pad.setSend {track, device, pad, return, amount}`: the pad's post-fader send to a return,
/// 0 (dry) to 1.
pub(crate) fn pad_set_send(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let amount = Args::new(params).f64("amount")?;
    if !(0.0..=1.0).contains(&amount) {
        return Err("amount must be from 0 to 1".into());
    }
    let (pad, to, value) = edit_group(session, params, |group| {
        let pad = pad_index(group, params)?;
        let to = return_index(group, params)?;
        let branch = group.branches.get_mut(pad).ok_or("the pad is missing")?;
        if branch.sends.len() < group.returns.len() {
            branch.sends.resize(group.returns.len(), 0.0);
        }
        branch.sends[to] = amount;
        Ok((pad, to, json!({ "pad": pad, "return": to, "amount": amount })))
    })?;
    Ok(live_pad_send(session, params, pad, to, amount, value))
}

/// `branch.setVolume {track, device, branch, db}`: as `track.setVolume`, in decibels.
pub(crate) fn branch_set_volume(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = Args::new(params).f64_or_neg_infinity("db")?;
    if db > crate::commands::MAX_VOLUME_DB {
        return Err(format!("db must be at most +{}, got {db}", crate::commands::MAX_VOLUME_DB).into());
    }
    let volume = crate::commands::gain_of_db(db);
    edit_group(session, params, |group| {
        let index = branch_index(group, params)?;
        let branch = group.branches.get_mut(index).ok_or("the branch is missing")?;
        branch.volume = volume;
        Ok((index, json!({ "branch": index, "volume_db": crate::commands::to_db(volume) })))
    })
    .map(|(index, value)| live_branch(session, params, index, suhina_engine::BranchValue::Volume, volume, value))
}

/// `branch.setPan {track, device, branch, pan}`.
pub(crate) fn branch_set_pan(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let pan = Args::new(params).f64("pan")?;
    if !(-1.0..=1.0).contains(&pan) {
        return Err("pan must be from -1 to 1".into());
    }
    edit_group(session, params, |group| {
        let index = branch_index(group, params)?;
        let branch = group.branches.get_mut(index).ok_or("the branch is missing")?;
        branch.pan = pan;
        Ok((index, json!({ "branch": index, "pan": pan })))
    })
    .map(|(index, value)| live_branch(session, params, index, suhina_engine::BranchValue::Pan, pan, value))
}

/// `branch.setMute {track, device, branch, mute}`: its devices keep running.
pub(crate) fn branch_set_mute(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mute = Args::new(params).bool("mute")?;
    edit_group(session, params, |group| {
        let index = branch_index(group, params)?;
        let branch = group.branches.get_mut(index).ok_or("the branch is missing")?;
        branch.mute = mute;
        Ok((index, json!({ "branch": index, "mute": mute })))
    })
    .map(|(index, value)| {
        live_branch(session, params, index, suhina_engine::BranchValue::Mute, f64::from(u8::from(mute)), value)
    })
}

/// `branch.setSolo {track, device, branch, solo}`: solo within its group.
pub(crate) fn branch_set_solo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let solo = Args::new(params).bool("solo")?;
    edit_group(session, params, |group| {
        let index = branch_index(group, params)?;
        let branch = group.branches.get_mut(index).ok_or("the branch is missing")?;
        branch.solo = solo;
        Ok((index, json!({ "branch": index, "solo": solo })))
    })
    .map(|(index, value)| {
        live_branch(session, params, index, suhina_engine::BranchValue::Solo, f64::from(u8::from(solo)), value)
    })
}

/// After a branch's volume, pan, mute or solo changed: a playing engine takes it as a message,
/// as a track's fader is, for a group at the top of its chain or inside another (#763 › 4). The
/// message names the group by its number ([`suhina_engine::group_number`]). Hands `value`, the
/// command's result, back.
fn live_branch(
    session: &mut Session,
    params: &Value,
    branch: usize,
    what: suhina_engine::BranchValue,
    level: f64,
    value: Value,
) -> Value {
    let Ok(track) = crate::commands::track_or_main_id(&session.project, params) else { return value };
    let Some(channel) = session.project.channel_of_track(track) else { return value };
    if let Ok(path) = device_path(&channel.devices, params, "device")
        && let Some(group) = suhina_engine::group_number(&channel.devices, &path)
    {
        session.sync.mixer_edits = vec![crate::ParamEdit {
            track,
            device: suhina_engine::MIXER_BRANCH,
            param: suhina_engine::branch_param(group, branch, what),
            value: level,
            key: 0,
        }];
    }
    value
}

/// After a pad's send to a return changed: a playing engine takes it as a message, so a drag
/// updates the send without building a graph for each pointer frame. Hands `value` back.
fn live_pad_send(
    session: &mut Session,
    params: &Value,
    pad: usize,
    return_index: usize,
    amount: f64,
    value: Value,
) -> Value {
    let Ok(track) = crate::commands::track_or_main_id(&session.project, params) else { return value };
    let Some(channel) = session.project.channel_of_track(track) else { return value };
    if let Ok(path) = device_path(&channel.devices, params, "device")
        && let Some(group) = suhina_engine::group_number(&channel.devices, &path)
    {
        session.sync.mixer_edits = vec![crate::ParamEdit {
            track,
            device: suhina_engine::MIXER_PAD_SEND,
            param: suhina_engine::pad_send_param(group, pad, return_index),
            value: amount,
            key: 0,
        }];
    }
    value
}

/// A device group as `track.devices` lists it: its parameters, branches (each with its devices,
/// listed by `device_json` with their paths) and macros.
pub(crate) fn group_json(
    group: &DeviceGroup,
    device: &Device,
    path: &[usize],
    device_json: &dyn Fn(&[usize], &Device) -> Value,
) -> Value {
    let values = suhina_engine::group_param_values(&device.params);
    let params: Vec<Value> = suhina_engine::GROUP_PARAMS
        .iter()
        .zip(&values)
        .map(|(&(id, min, max, default), value)| json!({ "id": id, "value": value, "min": min, "max": max, "default": default }))
        .collect();
    let branches: Vec<Value> = group
        .branches
        .iter()
        .enumerate()
        .map(|(b, branch)| {
            let devices: Vec<Value> = branch
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let mut inner = path.to_vec();
                    inner.extend([b, i]);
                    device_json(&inner, d)
                })
                .collect();
            json!({
                "index": b, "name": branch.name, "volume": branch.volume, "pan": branch.pan,
                "mute": branch.mute, "solo": branch.solo, "devices": devices,
                "key_low": branch.key_low, "key_high": branch.key_high,
                "velocity_low": branch.velocity_low, "velocity_high": branch.velocity_high,
                "choke": branch.choke, "out_note": branch.out_note,
                "sends": (0..group.returns.len())
                    .map(|r| branch.sends.get(r).copied().unwrap_or(0.0))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    let macros: Vec<Value> = group
        .macros
        .iter()
        .enumerate()
        .map(|(m, macro_)| {
            let mappings: Vec<Value> = macro_
                .mappings
                .iter()
                .map(|x| {
                    let path = group.mapped_path(x.device).unwrap_or_default();
                    let path = path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/");
                    let id = match x.device {
                        suhina_model::MappedDevice::Id(id) => Some(id.0),
                        suhina_model::MappedDevice::Nth(_) => None,
                    };
                    json!({ "device": path, "device_id": id, "param": x.param, "min": x.min, "max": x.max })
                })
                .collect();
            json!({ "macro": m + 1, "name": macro_.name, "value": values.get(m + 2), "mappings": mappings })
        })
        .collect();
    let returns: Vec<Value> = group
        .returns
        .iter()
        .enumerate()
        .map(|(r, ret)| {
            let devices: Vec<Value> = ret
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let mut inner = path.to_vec();
                    inner.extend([suhina_model::MAX_DRUM_PADS + r, i]);
                    device_json(&inner, d)
                })
                .collect();
            json!({ "index": r, "name": ret.name, "volume": ret.volume, "mute": ret.mute, "devices": devices })
        })
        .collect();
    json!({ "params": params, "branches": branches, "returns": returns, "macros": macros, "drum_kit": group.drum_kit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_parse_from_numbers_and_text() {
        assert_eq!(parse_path(&json!(3)), Some(vec![3]));
        assert_eq!(parse_path(&json!("2/1/0")), Some(vec![2, 1, 0]));
        assert_eq!(parse_path(&json!(" 4 ")), Some(vec![4]));
        assert_eq!(parse_path(&json!("2//0")), None);
        assert_eq!(parse_path(&json!("-1")), None);
        assert_eq!(parse_path(&json!("a/b")), None);
        assert_eq!(parse_path(&json!(-1)), None);
        assert_eq!(parse_path(&json!("0/0/0/0/0/0/0/0/0/0/0")), None, "deeper than four groups");
        assert_eq!(path_value(&[2]), json!(2));
        assert_eq!(path_value(&[2, 1, 0]), json!("2/1/0"));
    }
}
