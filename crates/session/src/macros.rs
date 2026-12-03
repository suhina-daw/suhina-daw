// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device group's macros (`docs/spec/device-groups.md` › Macros): mapping parameters of the
//! devices inside a group to its eight macros, and applying a macro when it is set.
//!
//! A macro's value is the group's parameter `macro.N`, set with `device.setParam` like the mix and
//! the gain. Setting it sets every parameter the macro maps to
//! `travel⁻¹(min + (max − min) × macro)`: a built-in or `.sd` device's parameter by its knob's
//! travel, through the same path as `device.setParam` (so a playing engine hears it from the next
//! block and the project keeps the resulting value), a plug-in's over its own range as a
//! `set_param`, and a nested group's macro the same way, which applies that macro in turn. One
//! parameter is mapped by at most one macro, and `device.setParam` on a mapped parameter is
//! refused, so every value has one source.

use serde_json::{Value, json};
use suhina_model::{Device, DeviceKind, MACROS, MAX_MACRO_MAPPINGS, MacroMapping, MappedDevice, device_at};

use crate::commands::{Args, device_channel_read, track_or_main_id};
use crate::device_groups::{edit_group, group_path, path_value};
use crate::devices::{is_plugin, plugin_param_id, set_param_free};
use crate::{CommandError, ParamEdit, Session};

/// The macro (1 … 8) a group parameter id names: `macro.1` … `macro.8`.
pub(crate) fn macro_number(param: &str) -> Option<usize> {
    let n: usize = param.strip_prefix("macro.")?.parse().ok()?;
    (1..=MACROS).contains(&n).then_some(n)
}

/// Whether two parameter ids name the same parameter: the same text, or for a plug-in the same
/// number written two ways (`"7"`, `"07"`).
fn same_param(a: &str, b: &str) -> bool {
    a == b || matches!((suhina_engine::param_id(a), suhina_engine::param_id(b)), (Some(x), Some(y)) if x == y)
}

/// The macro that maps parameter `param` of the device at `path` among a channel's `devices`:
/// the path of its group, the macro (1 … 8) and the macro's and the group's names. A parameter
/// is mapped by at most one macro (`Project::validate`), so the first found is the one.
pub(crate) fn mapped_by(
    devices: &[Device],
    path: &[usize],
    param: &str,
) -> Option<(Vec<usize>, usize, String, String)> {
    // Each group the device sits in: the path up to an index on the way, every other entry.
    for end in (1..path.len()).step_by(2) {
        let (outer, inside) = path.split_at(end);
        let Some(holder) = device_at(devices, outer) else { continue };
        let Some(group) = holder.as_group() else { continue };
        let Some(relative) = inside.iter().map(|&i| u32::try_from(i).ok()).collect::<Option<Vec<u32>>>() else {
            continue;
        };
        for (m, macro_) in group.macros.iter().enumerate() {
            if macro_.mappings.iter().any(|mapping| {
                same_param(&mapping.param, param) && group.mapped_path(mapping.device).as_deref() == Some(&relative[..])
            }) {
                return Some((outer.to_vec(), m + 1, macro_.name.clone(), holder.name.clone()));
            }
        }
    }
    None
}

/// The refusal `device.setParam` gives on a parameter a macro maps, naming the macro.
pub(crate) fn refuse_mapped(session: &Session, params: &Value) -> Result<(), CommandError> {
    let Some(param) = Args::new(params).raw_str("param") else { return Ok(()) };
    let Ok(channel) = device_channel_read(session, params) else { return Ok(()) };
    let Ok(path) = crate::device_groups::device_path(&channel.devices, params, "device") else { return Ok(()) };
    match mapped_by(&channel.devices, &path, param) {
        Some((group, number, name, group_name)) => Err(format!(
            "{param} follows macro {number} ({name:?}) of the device group {group_name:?} at {}; set the macro, or macro.unmap frees the parameter",
            path_value(&group)
        )
        .into()),
        None => Ok(()),
    }
}

/// Sets every parameter macro `number` (1 … 8) of the group at `group` maps, for the macro at
/// `value` (0 … 1). Returns the messages a playing engine takes for them, or `None` when one of
/// them needs a new graph. A mapping whose parameter cannot be set (a plug-in that is not
/// running, a parameter the device lacks) does nothing and stays.
pub(crate) fn apply(
    session: &mut Session,
    params: &Value,
    group: &[usize],
    number: usize,
    value: f64,
) -> Result<Option<Vec<ParamEdit>>, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let targets: Vec<(Vec<usize>, String, f64)> = {
        let channel = device_channel_read(session, params)?;
        let holder =
            device_at(&channel.devices, group).and_then(Device::as_group).ok_or("the device is not a device group")?;
        let Some(macro_) = holder.macros.get(number - 1) else { return Ok(Some(Vec::new())) };
        macro_
            .mappings
            .iter()
            .filter_map(|mapping| {
                let relative = holder.mapped_path(mapping.device)?;
                let mut path = group.to_vec();
                path.extend(relative.iter().map(|&i| i as usize));
                Some((path, mapping.param.clone(), mapping.min + (mapping.max - mapping.min) * value))
            })
            .collect()
    };
    let mut call = params.as_object().cloned().ok_or("the parameters must be an object")?;
    for key in ["value", "normalized", "gesture"] {
        call.remove(key);
    }
    let mut messages = Vec::new();
    let mut live = true;
    for (path, param, travel) in targets {
        let travel = travel.clamp(0.0, 1.0);
        let plugin = {
            let channel = device_channel_read(session, params)?;
            device_at(&channel.devices, &path).is_some_and(|d| is_plugin(&d.kind))
        };
        call.insert("device".into(), path_value(&path));
        call.insert("param".into(), json!(param));
        if plugin {
            // A plug-in's parameter over its own range, known while it runs.
            let Ok(id) = plugin_param_id(&param) else { continue };
            let range = crate::plugin_key_at_path(&session.project, track, &path)
                .and_then(|key| session.plugins.param_range(key, id))
                .flatten();
            let Some((min, max)) = range else { continue };
            call.insert("value".into(), json!(min + travel * (max - min)));
            call.remove("normalized");
        } else {
            call.insert("normalized".into(), json!(travel));
            call.remove("value");
        }
        session.sync.param_edits.clear();
        if set_param_free(session, &Value::Object(call.clone())).is_err() {
            continue;
        }
        let sent = std::mem::take(&mut session.sync.param_edits);
        live &= !sent.is_empty();
        messages.extend(sent);
    }
    Ok(live.then_some(messages))
}

/// The `macro` parameter: 1 … 8.
fn macro_arg(params: &Value) -> Result<usize, CommandError> {
    params
        .get("macro")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=MACROS).contains(n))
        .ok_or_else(|| format!("macro must be a whole number from 1 to {MACROS}").into())
}

/// A device inside the group at `group`: `params.target` as a path relative to the group
/// (`"0/1"`, its branch 0, device 1, and so on inward) or `{"id": n}`. Its path on the track.
fn target_path(devices: &[Device], group: &[usize], params: &Value) -> Result<Vec<usize>, CommandError> {
    const HELP: &str = "target must be a device inside the group: its path relative to the group, such as \"0/1\" (branch 0, device 1), or {\"id\": its device_id}";
    let holder = device_at(devices, group).and_then(Device::as_group).ok_or("the device is not a device group")?;
    let relative: Vec<u32> = match params.get("target") {
        Some(Value::Object(named)) => {
            let id = named.get("id").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or(HELP)?;
            holder
                .inner_devices()
                .into_iter()
                .find(|(_, d)| d.id.is_some() && d.id.0 == id)
                .map(|(path, _)| path)
                .ok_or_else(|| format!("the group holds no device with device_id {id}"))?
        }
        Some(value) => {
            let path = crate::device_groups::parse_path(value).ok_or(HELP)?;
            let path: Vec<u32> = path.iter().map(|&i| u32::try_from(i).unwrap_or(u32::MAX)).collect();
            if !path.len().is_multiple_of(2) || holder.device_at(&path).is_none() {
                return Err(HELP.into());
            }
            path
        }
        None => return Err(HELP.into()),
    };
    let mut path = group.to_vec();
    path.extend(relative.iter().map(|&i| i as usize));
    Ok(path)
}

/// The id a mapping keeps for parameter `param` of `device`, checked: a built-in or `.sd`
/// device's parameter id, a group's own (`mix`, `gain`, `macro.N`), or a running plug-in's
/// number, as text.
fn mappable_param(
    session: &Session,
    params: &Value,
    path: &[usize],
    device: &Device,
    param: &str,
) -> Result<String, CommandError> {
    match &device.kind {
        DeviceKind::Builtin(id) => {
            let info =
                suhina_device_registry::info(id).ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
            info.param_index(param)
                .ok_or_else(|| format!("{} has no parameter {param:?}; device.list lists them", info.name))?;
            Ok(param.to_owned())
        }
        DeviceKind::Sd => {
            let bytes = device.state.as_deref().ok_or("the .sd graph is missing")?;
            let text = std::str::from_utf8(bytes).map_err(|_| "the .sd graph is invalid UTF-8")?;
            let graph = suhina_device_sdk::DeviceGraph::from_sd(text).map_err(|e| e.to_string())?;
            if graph.parameters.iter().any(|p| p.id == param) {
                Ok(param.to_owned())
            } else {
                Err(format!("{} has no parameter {param:?}", graph.name).into())
            }
        }
        DeviceKind::Group(_) => match suhina_engine::group_param_index(param) {
            Some(_) => Ok(param.to_owned()),
            None => {
                Err(format!("a device group has no parameter {param:?}; it has mix, gain and macro.1 to macro.8")
                    .into())
            }
        },
        kind if is_plugin(kind) => {
            let id = plugin_param_id(param)?;
            let track = track_or_main_id(&session.project, params)?;
            let key = crate::plugin_key_at_path(&session.project, track, path);
            match key.and_then(|key| session.plugins.param_range(key, id)) {
                Some(Some(_)) => Ok(id.to_string()),
                Some(None) => Err(format!("the plug-in has no parameter {id}; device.pluginParams lists them").into()),
                None => Err("the plug-in is not running: its parameters are known once it runs".into()),
            }
        }
        _ => Err("this device has no parameters Suhina can set (it is from another program)".into()),
    }
}

/// A position on a parameter's travel, `params[key]`: 0 … 1, `default` when left out.
fn travel_arg(params: &Value, key: &str, default: f64) -> Result<f64, CommandError> {
    match Args::new(params).opt_f64(key)? {
        None => Ok(default),
        Some(v) if (0.0..=1.0).contains(&v) => Ok(v),
        Some(_) => Err(format!("{key} must be from 0 to 1, a position on the parameter's travel").into()),
    }
}

/// `macro.rename {track, device, macro, name}`.
pub(crate) fn rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let number = macro_arg(params)?;
    let name = Args::new(params).text("name")?.to_owned();
    if name.chars().count() > crate::devices::MAX_DEVICE_NAME {
        return Err(format!("name must be at most {} characters", crate::devices::MAX_DEVICE_NAME).into());
    }
    edit_group(session, params, |group| {
        let macro_ = group.macros.get_mut(number - 1).ok_or("the macro is missing")?;
        macro_.name.clone_from(&name);
        Ok(json!({ "macro": number, "name": name }))
    })
}

/// `macro.map {track, device, macro, target, param, min?, max?}`: maps a parameter of a device
/// inside the group to a macro, and sets it for the macro's value now, so it follows the macro
/// from the start. Refused when any macro maps the parameter already.
pub(crate) fn map(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let number = macro_arg(params)?;
    let param = Args::new(params).text("param")?;
    let min = travel_arg(params, "min", 0.0)?;
    let max = travel_arg(params, "max", 1.0)?;
    let (group, target, param, device_id) = {
        let channel = device_channel_read(session, params)?;
        let group = group_path(&channel.devices, params)?;
        let target = target_path(&channel.devices, &group, params)?;
        let device = device_at(&channel.devices, &target).ok_or("the target is missing")?;
        let param = mappable_param(session, params, &target, device, param)?;
        if let Some((_, by, name, group_name)) = mapped_by(&channel.devices, &target, &param) {
            return Err(format!("{param} is mapped already, by macro {by} ({name:?}) of {group_name:?}").into());
        }
        (group, target, param, device.id)
    };
    let relative: Vec<u32> = target[group.len()..].iter().map(|&i| u32::try_from(i).unwrap_or(u32::MAX)).collect();
    let mapped = edit_group(session, params, |holder| {
        let device = if device_id.is_some() {
            MappedDevice::Id(device_id)
        } else {
            holder.nth_at(&relative).ok_or("the target is missing")?
        };
        let macro_ = holder.macros.get_mut(number - 1).ok_or("the macro is missing")?;
        if macro_.mappings.len() >= MAX_MACRO_MAPPINGS {
            return Err(format!("a macro maps at most {MAX_MACRO_MAPPINGS} parameters").into());
        }
        macro_.mappings.push(MacroMapping { device, param: param.clone(), min, max });
        Ok(macro_.mappings.len())
    })?;
    let value = macro_value(session, params, &group, number)?;
    session.sync.param_edits = apply(session, params, &group, number, value)?.unwrap_or_default();
    Ok(json!({
        "macro": number, "target": path_value(&target), "param": param, "min": min, "max": max, "mappings": mapped,
    }))
}

/// `macro.unmap {track, device, macro, target, param}`: removes one mapping; the parameter keeps
/// its current value.
pub(crate) fn unmap(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let number = macro_arg(params)?;
    let param = Args::new(params).text("param")?.to_owned();
    let (group, target) = {
        let channel = device_channel_read(session, params)?;
        let group = group_path(&channel.devices, params)?;
        let target = target_path(&channel.devices, &group, params)?;
        (group, target)
    };
    let relative: Vec<u32> = target[group.len()..].iter().map(|&i| u32::try_from(i).unwrap_or(u32::MAX)).collect();
    edit_group(session, params, |holder| {
        let paths: Vec<Option<Vec<u32>>> = holder
            .macros
            .get(number - 1)
            .ok_or("the macro is missing")?
            .mappings
            .iter()
            .map(|m| holder.mapped_path(m.device))
            .collect();
        let macro_ = holder.macros.get_mut(number - 1).ok_or("the macro is missing")?;
        let at = macro_
            .mappings
            .iter()
            .zip(&paths)
            .position(|(m, path)| same_param(&m.param, &param) && path.as_deref() == Some(&relative[..]))
            .ok_or_else(|| {
                format!("macro {number} does not map {param} of that device; macro.list lists its mappings")
            })?;
        macro_.mappings.remove(at);
        Ok(json!({ "macro": number, "target": path_value(&target), "param": param, "mappings": macro_.mappings.len() }))
    })
}

/// The value of macro `number` of the group at `group`: its `macro.N` parameter, 0 when unset.
fn macro_value(session: &Session, params: &Value, group: &[usize], number: usize) -> Result<f64, CommandError> {
    let channel = device_channel_read(session, params)?;
    let holder = device_at(&channel.devices, group).ok_or("the device is not a device group")?;
    let values = suhina_engine::group_param_values(&holder.params);
    Ok(values.get(number + 1).copied().unwrap_or(0.0))
}

/// The value parameter `param` of `device` has now, as the project keeps it (its default when
/// it was never set, for a built-in device or a group).
fn current_value(device: &Device, param: &str) -> Option<f64> {
    if let Some(stored) = device.params.iter().rev().find(|p| same_param(&p.id, param)) {
        return Some(stored.value);
    }
    match &device.kind {
        DeviceKind::Builtin(id) => {
            let info = suhina_device_registry::info(id)?;
            info.params.get(info.param_index(param)?).map(|p| p.default)
        }
        DeviceKind::Group(_) => {
            suhina_engine::GROUP_PARAMS.iter().find(|(id, ..)| *id == param).map(|&(.., default)| default)
        }
        _ => None,
    }
}

/// `macro.list {track, device}`: each macro's name, value and mappings, with the targets' names
/// and current values.
pub(crate) fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel_read(session, params)?;
    let group = group_path(&channel.devices, params)?;
    let holder = device_at(&channel.devices, &group).ok_or("the device is not a device group")?;
    let inner = holder.as_group().ok_or("the device is not a device group")?;
    let values = suhina_engine::group_param_values(&holder.params);
    let macros: Vec<Value> = inner
        .macros
        .iter()
        .enumerate()
        .map(|(m, macro_)| {
            let mappings: Vec<Value> = macro_
                .mappings
                .iter()
                .map(|mapping| {
                    let relative = inner.mapped_path(mapping.device);
                    let target = relative.as_deref().and_then(|r| inner.device_at(r));
                    let mut path = group.clone();
                    path.extend(relative.iter().flatten().map(|&i| i as usize));
                    json!({
                        "target": relative.as_ref().map(|r| r.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")),
                        "device": relative.as_ref().map(|_| path_value(&path)),
                        "device_id": target.map(|d| d.id.0),
                        "name": target.map(|d| d.name.clone()),
                        "param": mapping.param,
                        "min": mapping.min,
                        "max": mapping.max,
                        "value": target.and_then(|d| current_value(d, &mapping.param)),
                    })
                })
                .collect();
            json!({ "macro": m + 1, "name": macro_.name, "value": values.get(m + 2), "mappings": mappings })
        })
        .collect();
    Ok(json!({ "device": path_value(&group), "name": holder.name, "macros": macros }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use suhina_model::{Branch, Channel, ChannelId, ContentKinds, DeviceGroup, Project, Track, TrackId};

    /// A track whose chain is a group holding an overdrive, its drive on macro 1.
    fn session() -> Session {
        let branch = Branch {
            devices: vec![Device::new("Overdrive", DeviceKind::Builtin("overdrive".into()))],
            ..Branch::new("A")
        };
        let project = Project {
            tracks: vec![Track {
                content: ContentKinds { notes: false, audio: true },
                channel: Some(ChannelId(1)),
                ..Track::new(TrackId(1), "T")
            }],
            channels: vec![Channel {
                devices: vec![Device::group("G", DeviceGroup::with_branches(vec![branch]))],
                ..Channel::new(ChannelId(1), "C")
            }],
            ..Project::default()
        };
        let mut session = Session::new(project);
        let mapped = session.execute(
            "macro.map",
            &json!({ "track": 1, "device": 0, "macro": 1, "target": "0/0", "param": "drive", "min": 0.0, "max": 0.5 }),
        );
        assert!(mapped.is_ok(), "{mapped:?}");
        session
    }

    #[test]
    fn a_macro_reaches_a_playing_engine_as_messages() {
        let mut session = session();
        session.sync.param_edits.clear();
        let set = crate::devices::set_param(
            &mut session,
            &json!({ "track": 1, "device": 0, "param": "macro.1", "value": 1.0 }),
        );
        assert!(set.is_ok(), "{set:?}");
        let edits = &session.sync.param_edits;
        // The macro's own value, then the drive inside the group by the group's number.
        assert_eq!(edits.len(), 2, "{edits:?}");
        assert_eq!((edits[0].device, edits[0].param, edits[0].value), (0, 2, 1.0));
        let info = suhina_device_registry::info("overdrive").unwrap();
        let drive = info.param_index("drive").unwrap();
        let number = suhina_engine::group_number(&session.project.channels[0].devices, &[0]).unwrap();
        assert_eq!(edits[1].device, suhina_engine::MIXER_NESTED);
        assert_eq!(edits[1].param, suhina_engine::nested_param(number, 0, 0, drive));
        assert_eq!(edits[1].value, info.params[drive].from_normalized(0.5));
    }

    #[test]
    fn a_mapping_to_a_missing_parameter_does_nothing() {
        let mut session = session();
        // The mapping's parameter is gone from the device (a file from a newer version, say):
        // the macro still sets, and the mapping stays.
        let group = session.project.channels[0].devices[0].as_group_mut().unwrap();
        group.macros[0].mappings[0].param = "gone".into();
        let set = crate::devices::set_param(
            &mut session,
            &json!({ "track": 1, "device": 0, "param": "macro.1", "value": 1.0 }),
        );
        assert!(set.is_ok(), "{set:?}");
        let group = session.project.channels[0].devices[0].as_group().unwrap();
        assert_eq!(group.macros[0].mappings.len(), 1);
    }

    #[test]
    fn macro_ids_are_one_to_eight() {
        assert_eq!(macro_number("macro.1"), Some(1));
        assert_eq!(macro_number("macro.8"), Some(8));
        assert_eq!(macro_number("macro.0"), None);
        assert_eq!(macro_number("macro.9"), None);
        assert_eq!(macro_number("mix"), None);
        assert!(same_param("7", "07"));
        assert!(!same_param("drive", "tone"));
    }
}
