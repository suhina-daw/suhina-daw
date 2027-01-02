// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO modulation commands (`docs/spec/lfo.md`): mapping a slot of an LFO device to a parameter
//! of a native device (built-in or `.sd`) or a hosted plug-in on the same track, unmapping it, and
//! changing its range. Each edit is one undo step; the mapping names both devices by their stable
//! id, so it follows them along the top-level chain.

use serde_json::{Value, json};
use suhina_device_sdk::ParameterControl;
use suhina_model::{
    Channel, Device, DeviceId, DeviceKind, DeviceParam, MAX_CHANNEL_MODULATIONS, MAX_LFO_MAPPINGS, MAX_MODULATIONS,
    ModulationMapping, device_at, device_at_mut,
};

use crate::commands::{Args, device_channel_read, track_or_main_id};
use crate::device_groups::{device_path, path_value};
use crate::devices::{is_plugin, plugin_param_id};
use crate::{CommandError, Session};

fn source_device<'a>(channel: &'a Channel, params: &Value) -> Result<(Vec<usize>, &'a Device), CommandError> {
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    if !matches!(&device.kind, DeviceKind::Builtin(id) if id == "lfo") {
        return Err("the device is not an LFO; use an LFO device to map parameters".into());
    }
    if path.len() != 1 {
        return Err("the LFO must be on the track's own chain, not inside a device group".into());
    }
    Ok((path, device))
}

fn parse_slot(value: usize) -> Result<u8, CommandError> {
    if (1..=MAX_LFO_MAPPINGS).contains(&value) {
        Ok(value as u8)
    } else {
        Err(format!("slot must be from 1 to {MAX_LFO_MAPPINGS}").into())
    }
}

fn checked_travel(min: f64, max: f64) -> Result<(f64, f64), CommandError> {
    if !min.is_finite() || !max.is_finite() || !(0.0..=1.0).contains(&min) || !(0.0..=1.0).contains(&max) {
        return Err("min and max must be numbers from 0 to 1".into());
    }
    Ok((min, max))
}

fn mapping_json(
    session: &mut Session,
    track: suhina_model::TrackId,
    mapping: &ModulationMapping,
) -> Result<Value, CommandError> {
    let (path, target_name, fallback_name, plugin_param) = {
        let channel = session.project.channel_of_track(track);
        let path = channel.and_then(|c| c.devices.iter().position(|d| d.id == mapping.target));
        let device = channel.zip(path).and_then(|(c, index)| c.devices.get(index));
        let target_name = device.map(|d| d.name.clone()).unwrap_or_default();
        let mut plugin_param = None;
        let param_name = device.map_or_else(
            || mapping.param.clone(),
            |d| match &d.kind {
                DeviceKind::Builtin(id) => suhina_device_registry::info(id)
                    .and_then(|info| info.params.iter().find(|p| p.id == mapping.param))
                    .map_or_else(|| mapping.param.clone(), |p| p.name.to_string()),
                DeviceKind::Sd => crate::devices::sd_graph(d)
                    .ok()
                    .and_then(|graph| graph.parameters.iter().find(|p| p.id == mapping.param).map(|p| p.name.clone()))
                    .unwrap_or_else(|| mapping.param.clone()),
                kind if is_plugin(kind) => {
                    if let (Some(index), Ok(id)) = (path, plugin_param_id(&mapping.param)) {
                        plugin_param =
                            crate::plugin_key_at_path(&session.project, track, &[index]).map(|key| (key, id));
                    }
                    mapping.param.clone()
                }
                _ => mapping.param.clone(),
            },
        );
        (path, target_name, param_name, plugin_param)
    };
    let param_name = if let Some((key, id)) = plugin_param {
        match session.plugin_params_for_read(key) {
            Ok(list) => list.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or(fallback_name),
            Err(error) if session.plugins.listing_blocked(key) => return Err(error),
            Err(_) => fallback_name,
        }
    } else {
        fallback_name
    };
    Ok(json!({
        "slot": mapping.slot,
        "target": path.map_or(Value::Null, |index| json!(index)),
        "target_id": mapping.target.0,
        "target_name": target_name,
        "param": mapping.param,
        "param_name": param_name,
        "min": mapping.min,
        "max": mapping.max,
        "bipolar": mapping.bipolar,
    }))
}

fn native_control_modulatable(control: ParameterControl) -> bool {
    matches!(
        control,
        ParameterControl::Slider
            | ParameterControl::LogSlider
            | ParameterControl::Integer
            | ParameterControl::Knob
            | ParameterControl::LogKnob
            | ParameterControl::Number
            | ParameterControl::VerticalSlider
    )
}

fn plugin_param_modulatable(param: &suhina_plugins::ParamInfo) -> bool {
    param.min.is_finite()
        && param.max.is_finite()
        && param.min < param.max
        && param.default.is_finite()
        && param.value.is_finite()
        && !param.hidden
        && !param.read_only
        && !param.holds()
}

pub(crate) fn map(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let track = track_or_main_id(&session.project, params)?;
    let requested_param = args.text("param")?.to_owned();
    let (requested_min, requested_max) = (args.opt_f64("min")?, args.opt_f64("max")?);
    checked_travel(requested_min.unwrap_or(0.0), requested_max.unwrap_or(1.0))?;
    let requested_bipolar = args.opt_bool("bipolar")?;
    let requested_slot = args.opt_index("slot", "from 1 to 8")?;
    let (source_path, source_id, target_path, target_id, plugin_target, channel_id) = {
        let channel = device_channel_read(session, params)?;
        let (source_path, source) = source_device(channel, params)?;
        let target_path = device_path(&channel.devices, params, "target")?;
        let target = device_at(&channel.devices, &target_path).ok_or("the target device is missing")?;
        if target_path.len() != 1 {
            return Err("the mapped parameter must be on a device on the track's own chain".into());
        }
        let plugin_target = match &target.kind {
            DeviceKind::Builtin(builtin) => {
                if builtin == "lfo" {
                    return Err("an LFO cannot map another LFO's parameters".into());
                }
                let info = suhina_device_registry::info(builtin)
                    .ok_or_else(|| format!("{builtin:?} is not a device this version knows"))?;
                let spec =
                    info.param_index(&requested_param).and_then(|index| info.params.get(index)).ok_or_else(|| {
                        format!("{} has no parameter {requested_param:?}; device.list lists them", info.name)
                    })?;
                if !spec.is_modulatable() {
                    return Err(format!(
                        "{}'s {requested_param:?} is not a knob, slider or number control; only numeric parameters can be mapped",
                        info.name
                    )
                    .into());
                }
                if !spec.min.is_finite() || !spec.max.is_finite() || spec.min >= spec.max {
                    return Err(format!("{}'s {requested_param:?} has no range to modulate", info.name).into());
                }
                None
            }
            DeviceKind::Sd => {
                let graph = crate::devices::sd_graph(target)?;
                let spec = graph
                    .parameters
                    .iter()
                    .find(|p| p.id == requested_param)
                    .ok_or_else(|| format!("{} has no parameter {requested_param:?}", graph.name))?;
                if !native_control_modulatable(spec.control) {
                    return Err(format!(
                        "{}'s {requested_param:?} is not a knob, slider or number control; only numeric parameters can be mapped",
                        graph.name
                    )
                    .into());
                }
                if !spec.min.is_finite() || !spec.max.is_finite() || spec.min >= spec.max {
                    return Err(format!("{}'s {requested_param:?} has no range to modulate", graph.name).into());
                }
                None
            }
            kind if is_plugin(kind) => {
                let id = plugin_param_id(&requested_param)?;
                let key = crate::plugin_key_at_path(&session.project, track, &target_path)
                    .ok_or("the target plug-in is not running")?;
                Some((key, id, target.name.clone()))
            }
            _ => {
                return Err("the mapped parameter must belong to a built-in, .sd or hosted plug-in device".into());
            }
        };
        (source_path.clone(), source.id, target_path, target.id, plugin_target, channel.id)
    };
    let mut param = requested_param;
    let plugin_info = if let Some((key, id, name)) = plugin_target {
        param = id.to_string();
        Some((key, id, name))
    } else {
        None
    };
    if !source_id.is_some() {
        return Err("the LFO has no device id yet".into());
    }
    if !target_id.is_some() {
        return Err("the target device has no device id yet".into());
    }
    // Validate the slot and the project limit before looking up a hosted plug-in's listing, so a
    // rejected request never probes or starts a frozen track's plug-in.
    let is_plugin = plugin_info.is_some();
    let same_plugin_id = |a: &str, b: &str| {
        is_plugin && plugin_param_id(a).ok().is_some() && plugin_param_id(a).ok() == plugin_param_id(b).ok()
    };
    // One source per parameter: mapping the parameter again moves it here. One target per slot.
    let same_param =
        |m: &ModulationMapping| m.target == target_id && (m.param == param || same_plugin_id(&m.param, &param));
    // Leaving the slot out keeps a parameter already on this LFO in its slot; otherwise it takes
    // the first free one, so remapping never needs a ninth slot to stay where it is.
    let slot = match requested_slot {
        Some(slot) => parse_slot(slot)?,
        None => {
            match session.project.modulations.iter().find(|m| m.source == source_id && same_param(m)).map(|m| m.slot) {
                Some(slot) => slot,
                None => (1..=MAX_LFO_MAPPINGS as u8)
                    .find(|slot| !session.project.modulations.iter().any(|m| m.source == source_id && m.slot == *slot))
                    .ok_or("all eight LFO mapping slots are in use")?,
            }
        }
    };
    // A slot that is moved to another parameter keeps the range and polarity it was given; only
    // what the request names changes.
    let (kept_min, kept_max, kept_bipolar) = session
        .project
        .modulations
        .iter()
        .find(|m| m.source == source_id && m.slot == slot)
        .map_or((0.0, 1.0, true), |m| (m.min, m.max, m.bipolar));
    let (min, max) = checked_travel(requested_min.unwrap_or(kept_min), requested_max.unwrap_or(kept_max))?;
    let bipolar = requested_bipolar.unwrap_or(kept_bipolar);
    let already_mapped = session.project.modulations.iter().any(same_param);
    let replaces =
        already_mapped || session.project.modulations.iter().any(|m| m.source == source_id && m.slot == slot);
    if !replaces && session.project.modulations.len() >= MAX_MODULATIONS {
        return Err(format!("a project keeps at most {MAX_MODULATIONS} modulation mappings").into());
    }
    // Count the channel's resulting mappings before touching any host: a chain plays only
    // MAX_CHANNEL_MODULATIONS, so accepting another would silently leave it out of the plan.
    let on_channel = |m: &ModulationMapping| {
        session
            .project
            .channels
            .iter()
            .find(|channel| channel.id == channel_id)
            .is_some_and(|channel| channel.devices.iter().any(|d| d.id == m.source))
    };
    let channel_count = session.project.modulations.iter().filter(|m| on_channel(m)).count();
    let replaced_on_channel = session
        .project
        .modulations
        .iter()
        .filter(|m| on_channel(m) && (same_param(m) || (m.source == source_id && m.slot == slot)))
        .count();
    if channel_count.saturating_sub(replaced_on_channel) + 1 > MAX_CHANNEL_MODULATIONS {
        return Err(format!("a channel plays at most {MAX_CHANNEL_MODULATIONS} modulation mappings").into());
    }
    let mut plugin_base = None;
    if let Some((key, id, name)) = plugin_info.clone() {
        let lane_drives = session
            .project
            .channel_of_track(track)
            .and_then(|channel| device_at(&channel.devices, &target_path))
            .is_some_and(|device| {
                device.automation.iter().any(|lane| {
                    lane.enabled && !lane.points.is_empty() && suhina_engine::param_id(&lane.param) == Some(id)
                })
            });
        let stored_base = session
            .project
            .channel_of_track(track)
            .and_then(|channel| device_at(&channel.devices, &target_path))
            .is_some_and(|device| device.params.iter().any(|p| plugin_param_id(&p.id).ok() == Some(id)));
        let mapping = crate::rack::MappingKey { source: source_id, slot, param: id };
        let list = session.plugin_params_for_mapping(key, mapping, !lane_drives && !stored_base)?;
        let spec = list
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("{name} has no parameter {id}; device.pluginParams lists them"))?;
        if !plugin_param_modulatable(spec) {
            return Err(format!(
                "{name}'s {id} is not a knob, slider or number control; only numeric parameters can be mapped"
            )
            .into());
        }
        // The fresh listing can carry the value an enabled automation lane or an existing mapping
        // is currently playing; only then keep the stable listed base the rack merged from the
        // plug-in's first list. An undriven parameter takes the fresh value, so a preset loaded
        // in the plug-in (or its own editor) becomes the mapping's base.
        let base = if already_mapped || lane_drives {
            session.plugins.param_base(key, id).unwrap_or(spec.value)
        } else {
            spec.value
        };
        plugin_base = Some((id, base));
    }
    let replaced: Vec<ModulationMapping> = session
        .project
        .modulations
        .iter()
        .filter(|m| same_param(m) || (m.source == source_id && m.slot == slot))
        .cloned()
        .collect();
    for mapping in &replaced {
        crate::devices::remember_mapping_echo(session, track, mapping);
    }
    if let Some((id, value)) = plugin_base
        && value.is_finite()
        && let Some(channel) = session.project.channel_of_track_mut(track)
        && let Some(device) = device_at_mut(&mut channel.devices, &target_path)
        && !device.params.iter().any(|p| plugin_param_id(&p.id).ok() == Some(id))
    {
        device.params.push(DeviceParam::new(id.to_string(), value));
    }
    session.project.modulations.retain(|m| !same_param(m) && !(m.source == source_id && m.slot == slot));
    session.project.modulations.push(ModulationMapping {
        source: source_id,
        target: target_id,
        slot,
        param: param.clone(),
        min,
        max,
        bipolar,
    });
    Ok(json!({
        "track": track.0,
        "device": path_value(&source_path),
        "slot": slot,
        "target": path_value(&target_path),
        "param": param,
        "min": min,
        "max": max,
        "bipolar": bipolar,
    }))
}

fn find_slot(session: &Session, params: &Value) -> Result<(Vec<usize>, DeviceId, u8, usize), CommandError> {
    let args = Args::new(params);
    let slot = parse_slot(args.index("slot", "from 1 to 8")?)?;
    let channel = device_channel_read(session, params)?;
    let (path, source) = source_device(channel, params)?;
    let position = session
        .project
        .modulations
        .iter()
        .position(|m| m.source == source.id && m.slot == slot)
        .ok_or_else(|| format!("LFO mapping slot {slot} is empty"))?;
    Ok((path.clone(), source.id, slot, position))
}

pub(crate) fn unmap(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let (path, _source, slot, position) = find_slot(session, params)?;
    let removed_mapping = session.project.modulations.get(position).cloned();
    if let Some(mapping) = &removed_mapping {
        crate::devices::remember_mapping_echo(session, track, mapping);
    }
    let removed = session.project.modulations.remove(position);
    Ok(json!({
        "track": track.0,
        "device": path_value(&path),
        "slot": slot,
        "removed": {"target": removed.target.0, "param": removed.param, "min": removed.min, "max": removed.max},
    }))
}

pub(crate) fn set_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let (min, max) = checked_travel(args.f64("min")?, args.f64("max")?)?;
    let track = track_or_main_id(&session.project, params)?;
    let (path, _source, slot, position) = find_slot(session, params)?;
    let bipolar = args.opt_bool("bipolar")?;
    let mapping = session.project.modulations.get_mut(position).ok_or("the LFO mapping is missing")?;
    mapping.min = min;
    mapping.max = max;
    if let Some(bipolar) = bipolar {
        mapping.bipolar = bipolar;
    }
    let source = mapping.source;
    let bipolar = mapping.bipolar;
    session.sync.mapping_edit = Some(crate::MappingEdit { track, source, slot, min, max, bipolar });
    Ok(json!({
        "track": track.0,
        "device": path_value(&path),
        "slot": slot,
        "min": min,
        "max": max,
        "bipolar": bipolar
    }))
}

pub(crate) fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let (path, mut mappings) = {
        let channel = device_channel_read(session, params)?;
        let (path, source) = source_device(channel, params)?;
        let mut mappings: Vec<ModulationMapping> =
            session.project.modulations.iter().filter(|m| m.source == source.id).cloned().collect();
        mappings.sort_by_key(|m| m.slot);
        (path.clone(), mappings)
    };
    let listed: Vec<Value> = mappings
        .iter_mut()
        .map(|mapping| mapping_json(session, track, mapping))
        .collect::<Result<Vec<_>, CommandError>>()?;
    Ok(json!({"track": track.0, "device": path_value(&path), "mappings": listed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin_param(min: f64, max: f64, default: f64, value: f64) -> suhina_plugins::ParamInfo {
        suhina_plugins::ParamInfo {
            id: 7,
            name: "Gain".into(),
            group: String::new(),
            min,
            max,
            default,
            value,
            text: String::new(),
            steps: 0,
            list: false,
            automatable: true,
            read_only: false,
            hidden: false,
        }
    }

    #[test]
    fn plugin_parameter_mapping_requires_finite_limits_and_value() {
        let finite = plugin_param(0.0, 1.0, 0.5, 0.25);
        assert!(plugin_param_modulatable(&finite));
        for bad in [
            plugin_param(f64::NAN, 1.0, 0.5, 0.25),
            plugin_param(0.0, f64::INFINITY, 0.5, 0.25),
            plugin_param(0.0, 1.0, f64::NAN, 0.25),
            plugin_param(0.0, 1.0, 0.5, f64::INFINITY),
        ] {
            assert!(!plugin_param_modulatable(&bad));
        }
    }
}
