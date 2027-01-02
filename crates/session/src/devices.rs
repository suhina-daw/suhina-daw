// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Commands for devices on tracks (ADR 0004): listing the built-in effects and instruments, adding, removing and
//! switching them, and setting their parameters. Each edit is one undo step, and a playing
//! engine hears it at once: a chain that keeps its devices keeps playing (held notes, tails).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_device_api::{DeviceInfo, ParamKind, Role, Unit};
use suhina_engine::param_id;
use suhina_model::{AutomationLane, AutomationPoint, Device, DeviceKind, DeviceParam, Project};

use crate::clipboards::Folds;
use crate::commands::{Args, device_channel, device_channel_read, track_or_main_id, with_override};
use crate::device_groups::{device_path, path_value};
use crate::{CommandError, ParamEdit, Session};
use suhina_model::{MAX_DEVICES, device_at, device_at_mut};

fn source_tempo(path: &std::path::Path, audio: &suhina_engine::AudioData, fallback: f64) -> f64 {
    crate::files::file_tempo(path, audio)
        .map(|tempo| tempo.bpm)
        .or_else(|| suhina_media::info::tempo_from_name(&path.to_string_lossy()))
        .filter(|bpm| bpm.is_finite() && *bpm > 0. && *bpm <= 999.)
        .unwrap_or(if fallback > 0. { fallback.clamp(1., 999.) } else { 0. })
}

fn initial_sampler_tempo(session: &mut Session, params: &Value, detect: bool) -> Result<Option<f64>, CommandError> {
    let channel = device_channel_read(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("device is missing")?;
    if !matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
        || (!detect && device.params.iter().any(|p| p.id == "source_bpm"))
    {
        return Ok(None);
    }
    let Some(file) = device.sample_file().map(str::to_owned) else {
        return Ok(None);
    };
    let beats = (!detect).then(|| device.params.iter().find(|p| p.id == "warp_beats").map(|p| p.value)).flatten();
    let start = device.params.iter().find(|p| p.id == "start").map_or(0., |p| p.value);
    let end = device.params.iter().find(|p| p.id == "end").map_or(1., |p| p.value);
    let Some(audio) = session.audio().files.get(&file) else {
        return Ok(None);
    };
    let duration = audio.frames() as f64 / f64::from(audio.sample_rate.max(1));
    let bpm = beats
        .filter(|_| duration > 0. && end > start)
        .map(|beats| (beats * 60. / (duration * (end - start))).clamp(1., 999.))
        .unwrap_or_else(|| source_tempo(std::path::Path::new(&file), audio, 0.));
    Ok(Some(bpm))
}

/// Decodes and validates a sample: at least two frames, 1 to 32 channels and a sample rate
/// from 1000 to 384000 Hz. Shared by `device.loadSample` and `pad.loadSample`.
pub(crate) fn decoded_sample(
    session: &mut Session,
    path: &std::path::Path,
) -> Result<std::sync::Arc<suhina_engine::AudioData>, CommandError> {
    let audio = session.decoded_audio(path)?;
    check_sample(&audio)?;
    Ok(audio)
}

/// At least two frames, 1 to 32 channels and a sample rate from 1000 to 384000 Hz.
fn check_sample(audio: &suhina_engine::AudioData) -> Result<(), CommandError> {
    if audio.frames() < 2 || !(1..=32).contains(&audio.channels) || !(1000..=384000).contains(&audio.sample_rate) {
        return Err("sample needs at least two frames, 1..32 channels and a sample rate of 1000..384000 Hz".into());
    }
    Ok(())
}

/// Loads `path` into a Sampler as a fresh source: the sample's file and timing parameters,
/// with the slice map reset. The caller sets a new Sampler's root and one-shot playback.
/// Returns the source BPM (0 when the file has no tempo).
pub(crate) fn load_sampler_sample(
    device: &mut Device,
    path: &std::path::Path,
    audio: &suhina_engine::AudioData,
    fallback: f64,
) -> f64 {
    let file = path.display().to_string();
    let bpm = source_tempo(path, audio, 0.);
    let beats = (audio.frames() as f64 / f64::from(audio.sample_rate) * if bpm > 0. { bpm } else { fallback } / 60.)
        .clamp(0.25, 1024.);
    device.set_sample_file(&file);
    device.clear_sample_edits();
    for param in &mut device.params {
        if param.id == "first_beat"
            || param.id.strip_prefix("slice_").is_some_and(|suffix| suffix.parse::<u8>().is_ok())
        {
            param.value = if param.id == "first_beat" { 0. } else { 1. };
        }
    }
    // With no tempo found, Warp keeps the original speed at the tempo of this moment, whatever
    // the source's length or trim.
    let warp_tempo = if bpm > 0. { 0. } else { fallback.clamp(1., 999.) };
    for (id, value) in [("warp_beats", beats), ("source_bpm", bpm), ("warp_tempo", warp_tempo)] {
        if let Some(p) = device.params.iter_mut().find(|p| p.id == id) {
            p.value = value;
        } else {
            device.params.push(DeviceParam::new(id, value));
        }
    }
    bpm
}

/// Refuses loading a sample into `device` at `path` when one of the parameters the load would
/// rewrite is mapped to a macro.
pub(crate) fn refuse_mapped_sample_load(
    devices: &[Device],
    path: &[usize],
    device: &Device,
) -> Result<(), CommandError> {
    let DeviceKind::Builtin(id) = &device.kind else { return Ok(()) };
    let mut ids: Vec<&str> = Vec::new();
    match id.as_str() {
        "sampler" => {
            ids.extend(["warp_beats", "source_bpm", "warp_tempo"]);
            for param in &device.params {
                let slice = param.id.strip_prefix("slice_").is_some_and(|suffix| suffix.parse::<u8>().is_ok());
                if (param.id == "first_beat" || slice) && !ids.contains(&param.id.as_str()) {
                    ids.push(&param.id);
                }
            }
        }
        "instrument" => ids.push("source"),
        _ => return Ok(()),
    }
    crate::macros::refuse_direct_write(devices, path, &ids, "loading a sample")
}

pub(crate) fn load_sample(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Args::new(params).raw_str("path").ok_or("path must be an audio file")?;
    let path = crate::files::absolute(std::path::Path::new(path));
    let (target, sdk, instrument) = {
        let channel = device_channel_read(session, params)?;
        let target = device_path(&channel.devices, params, "device")?;
        let device = device_at(&channel.devices, &target).ok_or("device is missing")?;
        let sdk = device.kind == DeviceKind::Sd && device.sample_file().is_some();
        if !sdk && !matches!(&device.kind, DeviceKind::Builtin(id) if matches!(id.as_str(), "sampler" | "instrument")) {
            return Err("loadSample needs a Sampler, Instrument or an SDK graph with a sample binding".into());
        }
        if !sdk {
            refuse_mapped_sample_load(&channel.devices, &target, device)?;
        }
        let instrument = matches!(&device.kind, DeviceKind::Builtin(id) if id == "instrument");
        (target, sdk, instrument)
    };
    // An Instrument's source is read once, bounded, and named by its bytes.
    let (audio, source_identity) = if instrument {
        let (audio, identity) = crate::instrument_presets::chosen_source(session, &path)?;
        check_sample(&audio)?;
        (audio, Some(identity))
    } else {
        (decoded_sample(session, &path)?, None)
    };
    {
        let channel = device_channel(session, params)?;
        if let Some(device) = device_at_mut(&mut channel.devices, &target)
            && matches!(&device.kind, DeviceKind::Builtin(id) if id == "instrument")
        {
            device.set_sample_file(&path.display().to_string());
            if let Some(identity) = source_identity {
                device.set_instrument_source_identity(identity);
            }
            device.clear_sample_edits();
            // The continuation was fitted to the old recording: its join, release, model and
            // grains are that recording's. The morph target is another Instrument's and stays.
            device.clear_instrument_continuation();
            device.clear_instrument_hold_grains();
            if let Some(source) = device.params.iter_mut().find(|param| param.id == "source") {
                source.value = 1.0;
            } else {
                device.params.push(DeviceParam::new("source", 1.0));
            }
            let off = crate::automation::override_lane(&mut device.automation, |lane| lane.param == "source");
            return Ok(with_override(
                json!({"device":path_value(&target),"path":path.display().to_string(),"frames":audio.frames(),"source":"sample"}),
                off,
            ));
        }
    }
    if sdk {
        let asset =
            suhina_device_sdk::sample_resource::SampleAsset::new(audio.clone(), audio.sample_rate, audio.channels)
                .map_err(|e| e.to_string())?;
        let graph =
            sd_graph(device_at(&device_channel_read(session, params)?.devices, &target).ok_or("device is missing")?)?;
        if graph.role != suhina_device_sdk::DeviceRole::MidiEffect {
            let mut samples = suhina_device_sdk::sample_resource::PreparedSamples::default();
            samples.insert("sample", std::sync::Arc::new(asset)).map_err(|e| e.to_string())?;
            suhina_device_registry::compile_graph_with_samples(&graph, 48000., &samples).map_err(|e| e.to_string())?;
        }
        let channel = device_channel(session, params)?;
        device_at_mut(&mut channel.devices, &target)
            .ok_or("device is missing")?
            .set_sample_file(&path.display().to_string());
        return Ok(json!({"device":path_value(&target),"path":path.display().to_string(),"frames":audio.frames()}));
    }
    let fallback = session.player().map_or(session.project().transport.tempo_bpm, |p| p.monitor().tempo_bpm());
    let channel = device_channel(session, params)?;
    let device = device_at_mut(&mut channel.devices, &target).ok_or("device is missing")?;
    let bpm = load_sampler_sample(device, &path, &audio, fallback);
    Ok(json!({
        "device": path_value(&target),
        "path": path.display().to_string(),
        "frames": audio.frames(),
        "source_bpm": bpm,
    }))
}

pub(crate) fn set_sample_slices(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let values = Args::new(params)
        .value("points")
        .and_then(Value::as_array)
        .ok_or("points must be a list of normalized positions")?;
    if values.len() > suhina_model::MAX_SAMPLE_SLICES {
        return Err("slice map exceeds the input memory budget".into());
    }
    let mut points = Vec::with_capacity(values.len());
    for value in values {
        let point = value
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0. && *v < 1.)
            .ok_or("slice positions must be finite and strictly between 0 and 1")?;
        points.push(point);
    }
    points.sort_unstable_by(f64::total_cmp);
    points.dedup();
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("device is missing")?;
    if !matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler") {
        return Err("slice editing needs a Sampler instrument".into());
    }
    device.set_sample_slices(&points)?;
    if let Some(edits) = device.sample_edit_data().and_then(suhina_device_api::sample_edits::SampleEdits::decode) {
        let edits = suhina_device_api::sample_edits::SampleEdits::new(points.clone(), edits.suppressed().to_vec())?;
        device.set_sample_edit_data(edits.encode())?;
    }
    Ok(json!({"points":points}))
}

pub(crate) fn edit_sample_slice(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    use suhina_device_api::sample_edits::SampleEdits;
    let operation = Args::new(params).raw_str("operation").ok_or("operation is required")?;
    if !matches!(operation, "add" | "move" | "delete" | "regenerate") {
        return Err("unknown slice operation".into());
    }
    let position = |name: &str| -> Result<f64, CommandError> {
        params
            .get(name)
            .and_then(Value::as_f64)
            .filter(|point| point.is_finite() && *point > 0. && *point < 1.)
            .ok_or_else(|| format!("{name} must be strictly between 0 and 1").into())
    };
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    // A slice edit switches playback to Slices (`mode` 2): a `mode` a macro maps keeps the
    // macro's value, so the edit is refused unless the mode already is Slices.
    if device_at(&channel.devices, &path).is_some_and(|d| {
        matches!(&d.kind, DeviceKind::Builtin(id) if id == "sampler")
            && d.params.iter().find(|p| p.id == "mode").is_none_or(|p| p.value != 2.)
    }) {
        crate::macros::refuse_direct_write(&channel.devices, &path, &["mode"], "device.editSampleSlice")?;
    }
    let device = device_at_mut(&mut channel.devices, &path).ok_or("device is missing")?;
    if !matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler") {
        return Err("slice editing needs a Sampler instrument".into());
    }
    let value = |id: &str, default| device.params.iter().find(|p| p.id == id).map_or(default, |p| p.value);
    let method = value("slice_by", 0.) as u8;
    let trim = (value("start", 0.), value("end", 1.));
    let existing = match device.sample_edit_data() {
        Some(bytes) => SampleEdits::decode(bytes).ok_or("unsupported or malformed source corrections")?,
        None => {
            let pins = if method == 3 {
                device.sample_slices().unwrap_or_else(|| {
                    device
                        .params
                        .iter()
                        .filter(|p| {
                            p.id.strip_prefix("slice_").is_some_and(|suffix| suffix.parse::<u8>().is_ok())
                                && p.value > 0.
                                && p.value < 1.
                        })
                        .map(|p| p.value)
                        .collect()
                })
            } else {
                Vec::new()
            };
            SampleEdits::new(pins, Vec::new())?
        }
    };
    let mut pins = existing.pins().to_vec();
    let mut suppressed = existing.suppressed().to_vec();
    if operation == "regenerate" {
        pins.clear();
        suppressed.retain(|(candidate_method, _)| *candidate_method != method);
    } else {
        if matches!(operation, "move" | "delete") {
            let previous = position("previous")?;
            if let Some(identity) = Args::new(params).value("identity") {
                let identity = identity.as_i64().ok_or("candidate identity must be an integer")?;
                if method > 2 {
                    return Err("manual boundaries do not have automatic identities".into());
                }
                suppressed.push((method, identity));
            } else if !pins.contains(&previous) {
                return Err("selected boundary no longer exists".into());
            }
            pins.retain(|point| *point != previous);
        }
        if matches!(operation, "add" | "move") {
            let point = position("point")?;
            // Outside the trim it would not play, and a move would lose the boundary it replaces.
            if point <= trim.0 || point >= trim.1 {
                return Err("the boundary must be between the sample's Start and End".into());
            }
            pins.push(point);
        }
    }
    let edits = SampleEdits::new(pins, suppressed)?;
    device.set_sample_edit_data(edits.encode())?;
    if let Some(mode) = device.params.iter_mut().find(|p| p.id == "mode") {
        mode.value = 2.;
    } else {
        device.params.push(DeviceParam::new("mode", 2.));
    }
    Ok(json!({"pins":edits.pins(), "suppressed":edits.suppressed()}))
}

fn sd_role(device: &Device) -> Option<suhina_device_sdk::DeviceRole> {
    (device.kind == DeviceKind::Sd).then_some(())?;
    let bytes = device.state.as_deref()?;
    let text = std::str::from_utf8(bytes).ok()?;
    suhina_device_sdk::DeviceGraph::from_sd(text).ok().map(|graph| graph.role)
}

/// What a `.sd` graph's role is as a device role.
fn role_of_sd(role: suhina_device_sdk::DeviceRole) -> Role {
    match role {
        suhina_device_sdk::DeviceRole::Effect => Role::Effect,
        suhina_device_sdk::DeviceRole::Instrument => Role::Instrument,
        suhina_device_sdk::DeviceRole::MidiEffect => Role::MidiEffect,
    }
}

/// The role a built-in or `.sd` device plays in a chain; `None` for a plug-in or an unknown id.
fn chain_role(device: &Device) -> Option<Role> {
    match &device.kind {
        DeviceKind::Builtin(id) => suhina_device_registry::info(id).map(|info| info.role),
        DeviceKind::Sd => sd_role(device).map(role_of_sd),
        _ => None,
    }
}

/// The track's instrument (or instrument group, a plug-in one too) in its chain: where it is
/// and its name. An instrument added to the track takes its place, one undo step: a track
/// plays one instrument.
fn instrument_in(session: &Session, params: &Value) -> Result<Option<(usize, String)>, CommandError> {
    use crate::device_groups::{Kind, kind_of};
    let devices = &device_channel_read(session, params)?.devices;
    let at = devices.iter().position(|d| kind_of(session, d) == Kind::Instrument);
    Ok(at.and_then(|at| devices.get(at).map(|d| (at, d.name.clone()))))
}

/// Names each track after its instrument when that changed (#946): a track whose name is the
/// one new tracks take ("# MIDI", "# Audio") or its previous instrument's takes the new
/// instrument's name with the track's number ("# FM Synth", shown "3 FM Synth"), and the new
/// tracks' name again when it has none left. A name the user chose stays. Runs after every
/// device command, in the same undo step.
pub(crate) fn follow_instruments(session: &mut Session, before: &suhina_model::Project) {
    use crate::device_groups::{Kind, kind_of};
    let instrument = |session: &Session, devices: &[Device]| {
        devices.iter().find(|d| kind_of(session, d) == Kind::Instrument).map(|d| d.name.clone())
    };
    let mut renames = Vec::new();
    for track in &session.project.tracks {
        let now = session.project.channel_of_track(track.id).map(|c| c.devices.as_slice()).unwrap_or_default();
        let was = before.channel_of_track(track.id).map(|c| c.devices.as_slice()).unwrap_or_default();
        let (now, was) = (instrument(session, now), instrument(session, was));
        if now == was {
            continue;
        }
        let kind = if track.content.audio { "Audio" } else { "MIDI" };
        let default = suhina_model::names::new_track_name(kind);
        // The previous instrument's name, numbered or as an earlier build wrote it.
        let was_named =
            was.as_ref().is_some_and(|w| track.name == suhina_model::names::new_track_name(w) || *w == track.name);
        if track.name == default || was_named {
            renames.push((track.id, now.map_or(default, |n| suhina_model::names::new_track_name(&n))));
        }
    }
    for (track, name) in renames {
        if let Some(t) = session.project.tracks.iter_mut().find(|t| t.id == track) {
            t.name.clone_from(&name);
        }
        if let Some(channel) = session.project.channel_of_track_mut(track) {
            channel.name = name;
        }
    }
}

/// An instrument added with a preset names its track after the preset, not the device: a track
/// [`follow_instruments`] just named after the instrument ("# FM Synth") takes the preset's
/// name ("# Bass"). Runs after `device.add`, in the same undo step; a name the user chose stays.
pub(crate) fn follow_preset(session: &mut Session, params: &Value, result: &Value) {
    let (Some(preset), Some(id)) = (result["preset"].as_str(), result["id"].as_str()) else { return };
    let device_name = if id == "drum-kit" {
        let Some(name) = result["name"].as_str() else { return };
        name.to_owned()
    } else {
        let Some(info) = suhina_device_registry::info(id).filter(|i| i.role == Role::Instrument) else { return };
        info.name.to_string()
    };
    let Ok(track) = crate::commands::track_id(&session.project, params) else { return };
    let (from, to) = (suhina_model::names::new_track_name(&device_name), suhina_model::names::new_track_name(preset));
    if preset.trim().is_empty() || !session.project.track(track).is_some_and(|t| t.name == from) {
        return;
    }
    if let Some(t) = session.project.tracks.iter_mut().find(|t| t.id == track) {
        t.name.clone_from(&to);
    }
    if let Some(channel) = session.project.channel_of_track_mut(track) {
        channel.name = to;
    }
}

/// Takes the instrument `replaced` names out of `devices`; the place the new one goes.
fn take_out(devices: &mut Vec<Device>, replaced: Option<&(usize, String)>, position: usize) -> usize {
    match replaced {
        Some((at, _)) if *at < devices.len() => {
            devices.remove(*at);
            *at
        }
        _ => position,
    }
}

/// How many MIDI effects lead a chain: the instrument goes right after them.
fn midi_prefix(devices: &[Device]) -> usize {
    devices.iter().take_while(|device| chain_role(device) == Some(Role::MidiEffect)).count()
}

/// The first position an audio effect may take on the channel `params` names: after the MIDI
/// effects that lead the chain and the instrument right after them, whether or not there is one.
/// An instrument group and a plug-in instrument count as the instrument, as a built-in one does.
fn first_effect_position(session: &Session, params: &Value) -> Result<usize, CommandError> {
    use crate::device_groups::{Kind, kind_of};
    let devices = &device_channel_read(session, params)?.devices;
    let prefix = midi_prefix(devices);
    Ok(prefix + usize::from(devices.get(prefix).is_some_and(|d| kind_of(session, d) == Kind::Instrument)))
}

/// Refuses an audio effect at `position` before the track's MIDI effects or its instrument
/// (`first`, from [`first_effect_position`]), in a chain of `len` devices.
fn check_effect_position(first: usize, len: usize, position: usize) -> Result<(), CommandError> {
    if position < first {
        return Err(format!(
            "an effect goes after the track's MIDI effects and instrument (position {first} to {len})"
        )
        .into());
    }
    Ok(())
}

pub(crate) fn sd_graph(device: &Device) -> Result<suhina_device_sdk::DeviceGraph, CommandError> {
    let bytes = device.state.as_deref().ok_or("the .sd graph is missing")?;
    let text = std::str::from_utf8(bytes).map_err(|_| "the .sd graph is invalid UTF-8")?;
    suhina_device_sdk::DeviceGraph::from_sd(text).map_err(|e| e.to_string().into())
}

/// The built-in effects and instruments with their parameters.
pub(crate) fn list(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(Value::Array(suhina_device_registry::DEVICES.iter().map(|info| info_json(info)).collect()))
}

/// Discoverable SDK node contracts, available through UI/CLI/MCP's shared commands.
pub(crate) fn sd_nodes(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({
        "format": suhina_device_sdk::FORMAT,
        "version": suhina_device_sdk::VERSION,
        "roles": ["effect", "midi_effect", "instrument"],
        "signal": "audio graphs process stereo f64 at sample rate; midi_effect graphs process timestamped NoteEvent streams",
        "limits": {
            "file_bytes": suhina_device_sdk::MAX_FILE_BYTES,
            "nodes": suhina_device_sdk::MAX_NODES,
            "connections": suhina_device_sdk::MAX_CONNECTIONS,
            "parameters": suhina_device_sdk::MAX_PARAMETERS,
            "delay_frames": suhina_device_sdk::MAX_DELAY_FRAMES,
            "budget_sample_rate": 384000
        },
        "waveforms": ["sine", "triangle", "saw_up", "saw_down", "square", "random"],
        "filter_modes": ["lowpass", "highpass", "bandpass", "peak", "low_shelf", "high_shelf"],
        "custom_ui": {
            "defaults": suhina_device_sdk::ui::DeviceUi::default(),
            "drawing": ["rect", "circle", "line", "path", "arc", "text", "image", "gradient"],
            "expressions": ["parameter", "add", "multiply", "sin", "cos", "equal", "exp", "log"],
            "gestures": ["drag", "position", "toggle", "momentary", {"set": 3}, "menu"],
            "image_formats": ["png", "jpeg"],
            "image_bytes": suhina_device_sdk::ui::MAX_ASSET_BYTES,
            "total_image_bytes": suhina_device_sdk::ui::MAX_ASSETS_BYTES,
            "image_pixels": suhina_device_sdk::ui::MAX_IMAGE_PIXELS,
            "draw_commands": suhina_device_sdk::ui::MAX_DRAW_COMMANDS,
            "reference": "docs/spec/sdk-custom-ui.md"
        },
        "parameter_ui_defaults": suhina_device_sdk::ParameterUi::default(),
        "label_positions": ["left", "top", "hidden"],
        "control_shapes": ["rounded", "square", "pill"],
        "controls": ["slider", "log_slider", "integer", "toggle", "knob", "log_knob", "number", "vertical_slider", "button", "choice", "radio"],
        "nodes": suhina_device_sdk::NODE_CATALOG,
    }))
}

fn info_json(info: &DeviceInfo) -> Value {
    json!({
        "id": info.id,
        "name": info.name,
        "role": role_name(info.role),
        "params": info.params.iter().map(|p| {
            let mut v = json!({
                "id": p.id,
                "name": p.name,
                "min": p.min,
                "max": p.max,
                "default": p.default,
                "unit": unit_name(p.unit),
            });
            let kind = match &p.kind {
                ParamKind::Continuous(_) => "number",
                ParamKind::Toggle => "toggle",
                ParamKind::Integer => "integer",
                ParamKind::Choice(options) => {
                    v["options"] = json!(options.iter().collect::<Vec<_>>());
                    "choice"
                }
            };
            v["kind"] = json!(kind);
            v
        }).collect::<Vec<_>>(),
    })
}

/// A device role as commands name it: `effect`, `instrument` or `midi_effect`.
pub(crate) fn role_name(role: Role) -> &'static str {
    match role {
        Role::Effect => "effect",
        Role::Instrument => "instrument",
        Role::MidiEffect => "midi_effect",
    }
}

fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::None => "",
        Unit::Decibels => "dB",
        Unit::Hertz => "Hz",
        Unit::Seconds => "s",
        Unit::Percent => "%",
        Unit::Balance => "balance",
        Unit::Octaves => "octaves",
        Unit::Semitones => "semitones",
        Unit::ScaleDegrees => "scale degrees",
        Unit::Key => "key",
    }
}

/// The devices on a track, in order, with every parameter's value for built-in ones.
pub(crate) fn track_devices(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let devices = device_channel(session, params)?.devices.clone();
    // Plug-in reports first, by path, so the listing below can be made without the session.
    let mut reports = Vec::new();
    for (path, device) in suhina_model::walk_devices(&devices) {
        if is_plugin(&device.kind) {
            reports.push((path.clone(), plugin_json(session.plugin_report_at(track, &path))));
        }
    }
    fn listed(path: &[usize], device: &Device, reports: &[(Vec<usize>, Value)]) -> Value {
        let mut value = device_json(path, device);
        if let Some((_, report)) = reports.iter().find(|(p, _)| p == path) {
            value["plugin"] = report.clone();
        }
        if let Some(group) = device.as_group() {
            let inner = |path: &[usize], d: &Device| listed(path, d, reports);
            let fields = crate::device_groups::group_json(group, device, path, &inner);
            if let (Some(value), Value::Object(fields)) = (value.as_object_mut(), fields) {
                value.extend(fields);
            }
        }
        value
    }
    Ok(Value::Array(devices.iter().enumerate().map(|(index, d)| listed(&[index], d, &reports)).collect()))
}

/// Gives a command's result the ids of the devices it added (#763 › 1): `device_id` beside a
/// `device` path, `device_ids` beside a `devices` list, for each that names a device `before` did
/// not have. The track is the result's `track` (where a device went), else the command's.
pub(crate) fn name_new_devices(
    project: &suhina_model::Project,
    params: &Value,
    before: &suhina_model::Project,
    value: &mut Value,
) {
    let Some(result) = value.as_object_mut() else { return };
    let track = match result.get("track") {
        Some(track) => crate::commands::track_or_main_id(project, &json!({ "track": track })),
        None => track_or_main_id(project, params),
    };
    let Some(channel) = track.ok().and_then(|track| project.channel_of_track(track)) else { return };
    let old: std::collections::HashSet<_> = before.all_devices().map(|d| d.id).collect();
    let new_id = |path: &Value| {
        let device = crate::device_groups::parse_path(path).and_then(|path| device_at(&channel.devices, &path))?;
        (!old.contains(&device.id)).then_some(device.id.0)
    };
    if let Some(id) = result.get("device").and_then(new_id) {
        result.insert("device_id".into(), json!(id));
    }
    if let Some(paths) = result.get("devices").and_then(Value::as_array) {
        let ids: Option<Vec<u32>> = paths.iter().map(new_id).collect();
        if let Some(ids) = ids {
            result.insert("device_ids".into(), json!(ids));
        }
    }
}

/// The value at an `.sd` device's panel position `normalized`, 0 to 1, the inverse of
/// [`sd_normalized`].
fn sd_from_normalized(parameter: &suhina_device_sdk::Parameter, normalized: f64) -> f64 {
    use suhina_device_sdk::ParameterControl;
    let n = if normalized.is_finite() { normalized.clamp(0.0, 1.0) } else { 0.0 };
    if parameter.max <= parameter.min {
        return parameter.min;
    }
    if matches!(parameter.control, ParameterControl::LogSlider | ParameterControl::LogKnob) && parameter.min > 0.0 {
        parameter.min * (parameter.max / parameter.min).powf(n)
    } else {
        parameter.min + n * (parameter.max - parameter.min)
    }
}

/// Where an `.sd` device's parameter sits on its panel's slider or knob, 0 to 1, by its control:
/// a log slider or knob follows its logarithmic scale, anything else its range.
fn sd_normalized(parameter: &suhina_device_sdk::Parameter, value: f64) -> f64 {
    use suhina_device_sdk::ParameterControl;
    if parameter.max <= parameter.min {
        return 0.0;
    }
    let value = value.clamp(parameter.min, parameter.max);
    let position = if matches!(parameter.control, ParameterControl::LogSlider | ParameterControl::LogKnob)
        && parameter.min > 0.0
    {
        (value / parameter.min).ln() / (parameter.max / parameter.min).ln()
    } else {
        (value - parameter.min) / (parameter.max - parameter.min)
    };
    position.clamp(0.0, 1.0)
}

pub(crate) fn device_json(path: &[usize], device: &Device) -> Value {
    let (kind, id) = match &device.kind {
        DeviceKind::Builtin(id) => ("builtin", Some(id.clone())),
        DeviceKind::Sd => ("sd", None),
        DeviceKind::Faust { path } => ("faust", Some(path.clone())),
        DeviceKind::Clap { id } => ("clap", Some(id.clone())),
        DeviceKind::Vst3 { id } => ("vst3", Some(id.clone())),
        DeviceKind::Vst2 { id, .. } => ("vst2", Some(id.to_string())),
        DeviceKind::Au { id } => ("au", Some(id.clone())),
        DeviceKind::Au3 { id } => ("au3", Some(id.clone())),
        DeviceKind::Group(_) => ("group", None),
        _ => ("other", None),
    };
    let info = id.as_deref().filter(|_| kind == "builtin").and_then(suhina_device_registry::info);
    let graph = (kind == "sd")
        .then(|| {
            device
                .state
                .as_deref()
                .and_then(|state| std::str::from_utf8(state).ok())
                .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok())
        })
        .flatten();
    let params = info.map(|info| {
        info.params
            .iter()
            .map(|p| {
                // The engine takes the last value a duplicate parameter id carries (a project
                // or preset file may name one twice), so the panel shows the same. The name,
                // range and unit ride along, like the `.sd` branch below: a controller's knob
                // scales onto the unit and its ring draws the position (#1679).
                let value = device.params.iter().rev().find(|v| v.id == p.id).map_or(p.default, |v| p.clamp(v.value));
                json!({
                    "id": p.id,
                    "value": value,
                    // Where the panel's dial sits, 0 to 1: a controller's knob sends this back
                    // as `normalized` instead of a linear value, so a logarithmic dial (an
                    // envelope's attack) does not jump (#1718).
                    "normalized": p.to_normalized(value),
                    "name": p.name,
                    "group": p.group,
                    "min": p.min,
                    "max": p.max,
                    "unit": suhina_device_sdk::builtin::unit(p.unit),
                    // What a controller's knob can turn: a continuous dial or a whole-number
                    // one, not a switch or a choice (#1679).
                    "kind": match p.kind {
                        suhina_device_api::ParamKind::Continuous(_) => "continuous",
                        suhina_device_api::ParamKind::Integer => "integer",
                        suhina_device_api::ParamKind::Toggle => "toggle",
                        suhina_device_api::ParamKind::Choice(_) => "choice",
                    },
                })
            })
            .collect::<Vec<_>>()
    });
    let params = params.or_else(|| {
        graph.as_ref().map(|graph| {
            graph
                .parameters
                .iter()
                .map(|p| {
                    let value = device
                        .params
                        .iter()
                        .find(|stored| stored.id == p.id)
                        .map_or(p.default, |stored| p.clamp(stored.value));
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "value": value,
                        "normalized": sd_normalized(p, value),
                        "min": p.min,
                        "max": p.max,
                        "control": p.control,
                        "unit": p.unit,
                        "ui": p.ui,
                        "smoothing_ms": p.smoothing_ms,
                    })
                })
                .collect::<Vec<_>>()
        })
    });
    // A plug-in's: the values set on it, by parameter id (the rest are as its state says).
    let params = params.or_else(|| {
        is_plugin(&device.kind).then(|| {
            device
                .params
                .iter()
                .filter_map(|p| Some(json!({ "id": param_id(&p.id)?, "value": p.value })))
                .collect::<Vec<_>>()
        })
    });
    // The dials a controller's knobs take, in the device's compact panel, with the page and
    // operator the panel shows (the hidden parameters) and the current model; a generated panel
    // follows its parameter order. A device with a persisted parameter map uses its enabled
    // parameters in their mapped order instead.
    let map_state = device.parameter_map_state();
    let parameter_map = map_state.as_ref().map(|state| state.current.clone());
    let dials = info.map(|info| {
        let values: Vec<(String, f64)> = device.params.iter().map(|p| (p.id.clone(), p.value)).collect();
        suhina_device_registry::dials_with_map(&info.id, &values, parameter_map.as_deref())
    });
    // The panel's switches and lists, which a controller's encoders can turn too: a dial's own
    // panel draws a knob, but a switch is still a control the Launchkey's Plugin mode reaches.
    let switches = info.map(|info| {
        info.params
            .iter()
            .filter(|p| matches!(p.kind, ParamKind::Toggle | ParamKind::Choice(_)))
            // The EQ's audition controls belong to `device.audition`; the encoder would report
            // an error rather than turn one.
            .filter(|p| !(info.id == "eq" && suhina_model::EQ_PASSING.contains(&p.id.as_ref())))
            .map(|p| json!(p.id))
            .collect::<Vec<Value>>()
    });
    let mut value = json!({
        "index": path.last().copied().unwrap_or(0),
        "path": path_value(path),
        "dials": dials,
        // The device's own id (#763 › 1); `id` is what it is (a built-in's or a plug-in's).
        "device_id": device.id.0,
        "name": device.name,
        "kind": kind,
        "id": id,
        "role": graph
            .as_ref()
            .map(|graph| role_of_sd(graph.role))
            .or(info.map(|info| info.role))
            .map(role_name)
            .or_else(|| {
                matches!(&device.kind, DeviceKind::Faust { .. })
                    .then_some(if device.instrument { "instrument" } else { "effect" })
            }),
        "enabled": device.enabled,
        "known": kind != "builtin" || info.is_some(),
        "params": params,
        "switches": switches,
        "nodes": graph.as_ref().map(|graph| graph.ordered_nodes().iter().filter(|node| node.visible).map(|node| {
            let kind = node.kind.info().name;
            json!({ "id": node.id, "kind": kind })
        }).collect::<Vec<_>>()),
    });
    if let Some(points) = device.sample_slices() {
        value["sample_slices"] = json!(points);
    }
    if let Some(state) = &map_state {
        value["parameter_map"] = json!(state.current);
        if let Some(active) = &state.active {
            value["parameter_map_active"] = json!(active);
        }
        if !state.configs.is_empty() {
            value["parameter_map_configs"] = json!(
                state
                    .configs
                    .iter()
                    .map(|(name, parameters)| json!({ "name": name, "parameters": parameters }))
                    .collect::<Vec<_>>()
            );
        }
    }
    if let Some(edits) = device.sample_edit_data().and_then(suhina_device_api::sample_edits::SampleEdits::decode) {
        value["sample_edits"] = json!({"version":1,"pins":edits.pins(),"suppressed":edits.suppressed()});
    }
    // Its key (sidechain), so a panel and an agent see it without a second call.
    if let Some(input) = device.inputs.first() {
        value["key"] = json!({
            "channel": input.source.channel().0,
            "tap": input.source.tap().name(),
            "gain": gain_db(input.gain),
            "port": input.port,
            "enabled": input.enabled,
        });
    }
    if !device.automation.is_empty() {
        value["automation"] = device
            .automation
            .iter()
            .map(|lane| {
                let points: Vec<[f64; 2]> = lane.points.iter().map(|p| [p.beat, p.value]).collect();
                json!({ "param": param_id(&lane.param), "points": points })
            })
            .collect();
    }
    value
}

/// One device's entry as `project.selection` gives the selected one: `device_json` plus, for a
/// running plug-in, the parameter list its generated panel draws (#1679). A controller locked
/// to a device reads it with `device.read`, so the device section keeps its live values while
/// the selection moves elsewhere.
pub(crate) fn device_entry(session: &mut Session, track: suhina_model::TrackId, path: &[usize]) -> Option<Value> {
    let (device, previous, next) = {
        let channel = session.project.channel_of_track(track)?;
        let device = suhina_model::device_at(&channel.devices, path).cloned()?;
        let (previous, next) = crate::selection::device_neighbors(&channel.devices, path);
        (device, previous, next)
    };
    let mut entry = device_json(path, &device);
    entry["previous"] = json!(previous);
    entry["next"] = json!(next);
    if is_plugin(&device.kind) {
        session.list_plugin_params_at(track, path);
        if let Some(report) = session.plugin_report_at(track, path)
            && let Some(list) = report.params.as_deref()
        {
            let (params, dials, switches) = plugin_panel_params(&device, list);
            entry["params"] = params;
            entry["dials"] = dials;
            entry["switches"] = switches;
        }
    }
    Some(entry)
}

/// Whether `name` names a track, so an error resolving it is an ambiguity rather than a track
/// that is gone. A reading by name keeps both errors; only the missing one becomes null.
fn names_a_track(project: &Project, name: &str) -> bool {
    project.tracks.iter().any(|track| {
        project.shown_track_name(track.id) == name
            || track.name == name
            || project.shown_track_name(track.id).eq_ignore_ascii_case(name)
            || track.name.eq_ignore_ascii_case(name)
    })
}

/// `device.read {track, device}`: one device's entry, as the selection would give it, or null
/// when the track or device it names is gone. A controller locked to a device follows it with a
/// subscription, and a refused read pushes no state: null is how a removal reaches the lock.
pub(crate) fn read_device(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = match Args::new(params).value("track") {
        Some(Value::Number(n)) => {
            let id = n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("track id must be a whole number")?;
            let id = suhina_model::TrackId(id);
            if id == suhina_model::TrackId::MAIN && session.project.main_channel().is_some()
                || session.project.track(id).is_some()
            {
                id
            } else {
                return Ok(Value::Null);
            }
        }
        Some(Value::String(name)) => match track_or_main_id(&session.project, params) {
            Ok(track) => track,
            Err(error) if names_a_track(&session.project, name) => return Err(error),
            Err(_) => return Ok(Value::Null),
        },
        _ => return Err("track must be a track id or name, or \"main\" for the main channel".into()),
    };
    let Some(channel) = session.project.channel_of_track(track) else { return Ok(Value::Null) };
    let path = match Args::new(params).value("device") {
        Some(Value::Object(named)) => {
            let id = named
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("device must be a device index, a path such as \"2/1/0\", or {\"id\": a device_id}")?;
            let Some((path, _)) = suhina_model::walk_devices(&channel.devices)
                .into_iter()
                .find(|(_, device)| device.id.0 == id && device.id.is_some())
            else {
                return Ok(Value::Null);
            };
            path
        }
        Some(value) => match crate::device_groups::parse_path(value) {
            Some(path) if path.len() % 2 == 1 => path,
            Some(_) => return Ok(Value::Null),
            None => {
                return Err("device must be a device index, a path such as \"2/1/0\", or {\"id\": a device_id}".into());
            }
        },
        None => return Err("device must be a device index, a path such as \"2/1/0\", or {\"id\": a device_id}".into()),
    };
    if device_at(&channel.devices, &path).is_none() {
        return Ok(Value::Null);
    }
    Ok(device_entry(session, track, &path).unwrap_or(Value::Null))
}

/// A plug-in's parameters as its generated panel draws them (#679), with the `dials` a
/// controller's knobs turn: every parameter the panel shows, in its order, with the value the
/// project keeps for it or the one the plug-in listed. A switch is left out of `dials`, as a
/// built-in's is; a slider — stepped or a list too — is a dial, because that is what the panel
/// draws (#1679). The panel's cap of [`suhina_device_sdk::MAX_PARAMETERS`] holds here too.
pub(crate) fn plugin_panel_params(device: &Device, list: &[suhina_plugins::ParamInfo]) -> (Value, Value, Value) {
    let shown: Vec<&suhina_plugins::ParamInfo> = list
        .iter()
        .filter(|p| !p.hidden && !p.read_only && p.min < p.max && !device.hides_plugin_parameter(p.id))
        .take(suhina_device_sdk::MAX_PARAMETERS)
        .collect();
    let mut params = Vec::with_capacity(shown.len());
    let mut dials = Vec::new();
    let mut switches = Vec::new();
    for p in shown {
        // The engine keeps the last value a duplicate parameter id carries, so the reading
        // shows that one too.
        let stored = device.params.iter().rev().find(|stored| param_id(&stored.id) == Some(p.id));
        let value = stored.map_or(p.value, |stored| stored.value).clamp(p.min, p.max);
        let toggle = p.steps == 1 && p.min == 0.0 && p.max == 1.0;
        if toggle {
            switches.push(json!(p.id));
        } else {
            dials.push(json!(p.id));
        }
        params.push(json!({
            "id": p.id,
            "name": if p.name.is_empty() { p.id.to_string() } else { p.name.clone() },
            "group": p.group,
            "min": p.min,
            "max": p.max,
            "default": p.default.clamp(p.min, p.max),
            "value": value,
            // The plug-in's own text only while it stands for the value the panel shows.
            "text": if stored.is_none_or(|stored| stored.value == p.value) { p.text.clone() } else { String::new() },
            "steps": p.steps,
            "list": p.list,
            "automatable": p.automatable,
            "unit": "",
            // What the generated panel draws it as: a slider or a switch.
            "kind": if toggle { "toggle" } else { "continuous" },
        }));
    }
    (Value::Array(params), Value::Array(dials), Value::Array(switches))
}

/// A linear gain in dB, silence as -150.
fn gain_db(gain: f64) -> f64 {
    if gain > 0.0 { 20.0 * gain.log10() } else { -150.0 }
}

/// The built-in devices that read a key; a plug-in reads one through its first auxiliary input.
pub(crate) const KEYED_BUILTINS: [&str; 4] = ["compressor", "bus-compressor", "eq", "lion"];

/// Whether `device` has a sidechain input to read a key with.
pub fn reads_a_key(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => KEYED_BUILTINS.contains(&id.as_str()),
        kind => is_plugin(kind),
    }
}

/// Switches on a built-in's own external-sidechain control when it has one, so choosing a key
/// on the standard command makes the device read it. Behaves like a manual parameter edit: the
/// last stored entry is updated and an enabled automation lane for the switch is turned off.
/// Returns whether the stored parameter changed and whether an automation lane was turned off.
fn engage_sidechain_switch(device: &mut Device) -> (bool, bool) {
    let DeviceKind::Builtin(id) = &device.kind else { return (false, false) };
    let Some(info) = suhina_device_registry::info(id) else { return (false, false) };
    let Some(parameter) = info.params.iter().find(|parameter| parameter.id == "sidechainOn") else {
        return (false, false);
    };
    let value = parameter.clamp(1.0);
    let changed = match device.params.iter_mut().rev().find(|param| param.id == "sidechainOn") {
        Some(existing) if existing.value != value => {
            existing.value = value;
            true
        }
        Some(_) => false,
        None => {
            device.params.push(DeviceParam::new("sidechainOn", value));
            true
        }
    };
    let off = crate::automation::override_lane(&mut device.automation, |lane| lane.param == "sidechainOn");
    (changed, off)
}

/// `device.setKey {track, device, source, tap?, gain?, port?}`: the device reads `source`'s
/// signal at `tap` as its key (sidechain), replacing a key it had; `source` "none" removes it
/// (`docs/spec/sidechain.md` › Commands). Refused for a device without a sidechain input and for a
/// key that would close a loop. One undo step.
pub(crate) fn set_key(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if params.get("source").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("none")) {
        return clear_key(session, params);
    }
    let tap = match params.get("tap") {
        None | Some(Value::Null) => suhina_model::TapPoint::default(),
        Some(Value::String(name)) => suhina_model::TapPoint::from_name(name)
            .ok_or_else(|| format!("tap must be preFx, postFx or postFader, got {name:?}"))?,
        Some(_) => return Err("tap must be preFx, postFx or postFader".into()),
    };
    let db = match params.get("gain") {
        None | Some(Value::Null) => 0.0,
        Some(_) => Args::new(params).f64("gain")?,
    };
    if !(-150.0..=24.0).contains(&db) {
        return Err(format!("gain must be from -150 to +24 dB, got {db}").into());
    }
    let gain = if db <= -150.0 { 0.0 } else { 10f64.powf(db / 20.0) };
    let port = match params.get("port") {
        None | Some(Value::Null) => suhina_model::DeviceInput::KEY.to_owned(),
        Some(Value::String(port)) if !port.trim().is_empty() => port.trim().to_owned(),
        Some(_) => return Err("port must be a port name".into()),
    };
    let source_track = crate::commands::track_at(&session.project, params, "source")?;
    let source_name = session.project.track(source_track).map(|t| t.name.clone()).unwrap_or_default();
    let source = session
        .project
        .track(source_track)
        .and_then(|t| t.channel)
        .ok_or_else(|| format!("track {source_name:?} has no mixer channel to read a key from"))?;
    let point = suhina_model::SignalPoint::Channel { channel: source, tap };
    let reader = device_channel(session, params)?.id;
    if session.project.key_closes_loop(point, reader) {
        return Err(format!(
            "a key from {source_name:?} would close a loop: it plays into this track, or is this track after its devices"
        )
        .into());
    }
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !reads_a_key(device) {
        return Err(format!("{} has no sidechain input", device.name).into());
    }
    // The engine reads keys for a channel's own devices, not inside a device group
    // (`docs/spec/sidechain.md` › Device groups).
    if path.len() > 1 {
        return Err(format!("{} is inside a device group, where a sidechain is not read yet", device.name).into());
    }
    device.inputs = vec![suhina_model::DeviceInput { port: port.clone(), source: point, gain, enabled: true }];
    let (_, off) = engage_sidechain_switch(device);
    Ok(with_override(
        json!({
            "device": path_value(&path),
            "key": { "track": source_track.0, "channel": source.0, "tap": tap.name(), "gain": db, "port": port },
        }),
        off,
    ))
}

/// `device.clearKey {track, device}`: the device reads its own input again. One undo step.
pub(crate) fn clear_key(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let had = !device.inputs.is_empty();
    device.inputs.clear();
    Ok(json!({ "device": path_value(&path), "cleared": had }))
}

/// `device.setKeyEnabled`: switches a device's key (sidechain) on or off, keeping its source, tap
/// and gain. Off, the device hears its own input again.
pub(crate) fn set_key_enabled(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let enabled = Args::new(params).bool("enabled")?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !reads_a_key(device) {
        return Err(format!("{} has no sidechain input", device.name).into());
    }
    if path.len() > 1 {
        return Err(format!("{} is inside a device group, where a sidechain is not read yet", device.name).into());
    }
    let input_changed = {
        let input = device.inputs.first_mut().ok_or_else(|| format!("{} reads no key", device.name))?;
        let changed = input.enabled != enabled;
        input.enabled = enabled;
        changed
    };
    let (switch_changed, lane_off) = if enabled { engage_sidechain_switch(device) } else { (false, false) };
    Ok(with_override(
        json!({
            "device": path_value(&path),
            "enabled": enabled,
            "changed": input_changed || switch_changed || lane_off,
        }),
        lane_off,
    ))
}

pub(crate) fn is_plugin(kind: &DeviceKind) -> bool {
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

/// The `device` index parameter, checked against the track's devices.
pub(crate) fn device_index(len: usize, params: &Value) -> Result<usize, CommandError> {
    let index = params
        .get("device")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("device must be a device index, from 0, as in track.devices")?;
    if index >= len {
        return Err(format!("the track has no device {index}; it has {len}").into());
    }
    Ok(index)
}

pub(crate) fn add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    // A plug-in's preset file adds the plug-in it was saved from, starting on that preset.
    if let Some(path) = Args::new(params).value("preset").and_then(Value::as_str).map(std::path::Path::new)
        && suhina_media::info::kind_of(path) == Some(suhina_media::info::FileKind::PluginPreset)
    {
        let preset = plugin_of_preset(session, path)?;
        return add_plugin_preset(session, params, path, preset);
    }
    // A drum kit preset is a device group, not one built-in device: it takes the group path and
    // its own chain rules.
    if let Some(path) = Args::new(params).value("preset").and_then(Value::as_str)
        && let Some(preset) = crate::group_presets::read(std::path::Path::new(path))?
    {
        for name in ["id", "stock", "voice", "file", "sample"] {
            if Args::new(params).value(name).is_some() {
                return Err(format!("a drum kit preset takes no {name}").into());
            }
        }
        return crate::group_presets::add(session, params, preset);
    }
    let preset = match Args::new(params).value("preset") {
        None => None,
        Some(v) => {
            let path = v.as_str().ok_or("preset must be a preset file's path")?;
            let voice = match Args::new(params).value("voice") {
                None => 1,
                Some(v) => v
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n >= 1)
                    .ok_or("voice must be a whole number from 1")?,
            };
            Some(read_preset(std::path::Path::new(path), voice)?)
        }
    };
    let preset = match (preset, Args::new(params).value("stock")) {
        (preset, None | Some(Value::Null)) => preset,
        (Some(_), Some(_)) => return Err("name a preset file or a stock preset, not both".into()),
        (None, Some(v)) => {
            let key = v.as_str().ok_or("stock must be a stock preset's key")?;
            let stock = suhina_device_registry::stock_preset(key)
                .ok_or_else(|| format!("no stock preset {key:?}; library.search lists them"))?;
            Some(stock.preset.clone())
        }
    };
    let id = match (Args::new(params).raw_str("id"), &preset) {
        (Some(id), Some(p)) if id != p.device => {
            return Err(format!("the preset is for {:?}, not {id:?}", p.device).into());
        }
        (Some(id), _) => id,
        (None, Some(p)) => p.device,
        (None, None) => return Err("id must be the id of a built-in effect or instrument, from device.list".into()),
    };
    let info = suhina_device_registry::info(id)
        .ok_or_else(|| format!("no built-in effect or instrument {id:?}; device.list lists them"))?;
    let params_of_preset = preset.as_ref().map_or_else(
        || {
            suhina_device_registry::new_device_params(&info.id)
                .iter()
                .map(|(id, value)| DeviceParam::new(*id, *value))
                .collect()
        },
        |p| p.params.iter().map(|(id, value)| DeviceParam::new(*id, *value)).collect(),
    );
    // A file-backed device may start on a file ([docs/spec/nam-amp-and-cab.md]): the loaded
    // model or IR goes into the session's assets, and the device's state carries what the
    // project opens elsewhere from — a file inside the library stores relative to it
    // ([ADR 0036] › it), an outside one its absolute path — before the device lands, so one
    // undo step takes the whole add back. A preset that names a file (its own) does the same;
    // the `file` parameter wins when both are given, and a preset's file that does not load
    // leaves the device without one while the result says so.
    let mut file_missing: Option<String> = None;
    let preset_file = preset.as_ref().and_then(|p| p.file.clone());
    let state = match Args::new(params).value("file") {
        None | Some(Value::Null) => {
            preset_file.as_ref().and_then(|given| match session.load_preset_device_file(&info.id, given) {
                Ok(_) => Some(given.clone()),
                Err(error) => {
                    file_missing = Some(error);
                    None
                }
            })
        }
        Some(v) => {
            let path = v.as_str().ok_or("file must be a .nam model or a .wav IR file's path")?;
            let want_extension = suhina_device_registry::file_extension(info.id.as_ref())
                .ok_or_else(|| format!("{id:?} does not run a file"))?;
            if !path.to_lowercase().ends_with(&format!(".{want_extension}")) {
                return Err(format!("a {id} runs a .{want_extension} file").into());
            }
            let state_text = device_file_state(session, info.id.as_ref(), path);
            // The person's own choice, read wherever it is, as `device.setNamFile` reads one.
            let newly_chosen = std::path::Path::new(&state_text).is_absolute()
                && session.device_files.chosen.insert(state_text.clone());
            if let Err(e) = session.load_device_file(&info.id, &state_text) {
                if newly_chosen {
                    session.device_files.chosen.remove(&state_text);
                }
                return Err(CommandError::new(e));
            }
            Some(state_text)
        }
    };
    // A device added from a preset shows the preset's name in its header and menus; the device
    // added without one keeps its own name.
    let name = preset.as_ref().map_or_else(|| info.name.to_string(), |p| preset_device_name(&p.name, &info.name));
    let mut device = Device {
        params: params_of_preset,
        state: state.as_deref().map(|state| state.as_bytes().into()),
        ..Device::new(name.clone(), DeviceKind::Builtin(info.id.to_string()))
    };
    if preset.is_some() {
        device.set_preset_of(&info.name);
    }
    if let Some(instrument) = preset.as_ref().and_then(|p| p.instrument.as_ref()) {
        let path = Args::new(params).raw_str("preset").map(std::path::Path::new);
        file_missing = crate::instrument_presets::prepare(session, instrument, path, &mut device)?;
    }
    if let Some(base) = session.library_base().map(Path::to_path_buf) {
        load_parameter_maps_from_disk(&base, &mut device);
    }
    let with_file_result = |mut out: Value| {
        if let Some(missing) = &file_missing {
            out["file_missing"] = json!(missing);
        }
        out
    };
    if let Some(value) = crate::device_groups::insert_into_group(session, params, device.clone())? {
        return Ok(with_file_result(
            json!({ "device": value, "id": info.id, "name": name, "preset": preset.map(|p| p.name), "file": state }),
        ));
    }
    let instrument = info.role == Role::Instrument;
    let midi_effect = info.role == Role::MidiEffect;
    if instrument || midi_effect {
        let track = track_or_main_id(&session.project, params)?;
        // Main (no track of its own) and returns play no notes either.
        if !session.project.track(track).is_some_and(|t| t.content.notes) {
            let what = if instrument { "an instrument" } else { "a MIDI effect" };
            return Err(format!("{what} goes on a MIDI track").into());
        }
    }
    let replaced = if instrument { instrument_in(session, params)? } else { None };
    let first_effect = first_effect_position(session, params)?;
    let channel = device_channel(session, params)?;
    if suhina_model::count_devices(&channel.devices) >= MAX_DEVICES && replaced.is_none() {
        return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
    }
    let midi_prefix = midi_prefix(&channel.devices);
    let position = match Args::new(params).value("position") {
        None => {
            if instrument || midi_effect {
                midi_prefix
            } else {
                channel.devices.len()
            }
        }
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= channel.devices.len())
            .ok_or_else(|| format!("position must be from 0 to {}", channel.devices.len()))?,
    };
    if instrument && position != midi_prefix {
        return Err(format!("an instrument goes after the track's {midi_prefix} MIDI effects").into());
    }
    if midi_effect && position > midi_prefix {
        return Err(format!(
            "a MIDI effect goes before the instrument and the audio effects (position 0 to {midi_prefix})"
        )
        .into());
    }
    if !instrument && !midi_effect {
        check_effect_position(first_effect, channel.devices.len(), position)?;
    }
    let position = take_out(&mut channel.devices, replaced.as_ref(), position);
    channel.devices.insert(position, device);
    Ok(with_file_result(json!({
        "device": position, "id": info.id, "name": name, "preset": preset.map(|p| p.name),
        "file": state,
        "replaced": replaced.map(|(_, name)| name),
    })))
}

pub(crate) fn add_sd(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Args::new(params).raw_str("path").ok_or("path must be a .sd file path")?;
    let graph = suhina_device_sdk::DeviceGraph::read_file(std::path::Path::new(path)).map_err(|e| e.to_string())?;
    let mut samples = suhina_device_sdk::sample_resource::PreparedSamples::default();
    let sample_path =
        Args::new(params).raw_str("sample").map(|path| crate::files::absolute(std::path::Path::new(path)));
    if let Some(path) = &sample_path {
        let audio = session.decoded_audio(path)?;
        let asset =
            suhina_device_sdk::sample_resource::SampleAsset::new(audio.clone(), audio.sample_rate, audio.channels)
                .map_err(|e| e.to_string())?;
        samples.insert("sample", std::sync::Arc::new(asset)).map_err(|e| e.to_string())?;
    }
    if graph.role != suhina_device_sdk::DeviceRole::MidiEffect {
        let _prepared =
            suhina_device_registry::compile_graph_with_samples(&graph, 48000., &samples).map_err(|e| e.to_string())?;
    }
    let values: Vec<DeviceParam> =
        graph.parameters.iter().map(|parameter| DeviceParam::new(parameter.id.clone(), parameter.default)).collect();
    let state = graph.to_sd().map_err(|e| e.to_string())?.into_bytes();
    let mut device =
        Device { state: Some(state.into()), params: values, ..Device::new(graph.name.clone(), DeviceKind::Sd) };
    if let Some(path) = sample_path {
        device.set_sample_file(&path.display().to_string());
    }
    if let Some(value) = crate::device_groups::insert_into_group(session, params, device.clone())? {
        return Ok(json!({ "device": value, "id": graph.id, "name": graph.name, "kind": "sd" }));
    }
    if graph.role != suhina_device_sdk::DeviceRole::Effect {
        let track = track_or_main_id(&session.project, params)?;
        // Main (no track of its own) and returns play no notes either.
        if !session.project.track(track).is_some_and(|t| t.content.notes) {
            return Err("a MIDI effect goes on a MIDI track".into());
        }
    }
    let instrument = graph.role == suhina_device_sdk::DeviceRole::Instrument;
    let replaced = if instrument { instrument_in(session, params)? } else { None };
    let first_effect = first_effect_position(session, params)?;
    let channel = device_channel(session, params)?;
    if suhina_model::count_devices(&channel.devices) >= MAX_DEVICES && replaced.is_none() {
        return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
    }
    // A MIDI effect or an instrument goes right after the MIDI effects that lead the chain, an
    // effect at the end.
    let midi_prefix = midi_prefix(&channel.devices);
    let position = match Args::new(params).value("position") {
        None if graph.role == suhina_device_sdk::DeviceRole::Effect => channel.devices.len(),
        None => midi_prefix,
        Some(value) => value
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= channel.devices.len())
            .ok_or_else(|| format!("position must be from 0 to {}", channel.devices.len()))?,
    };
    match graph.role {
        suhina_device_sdk::DeviceRole::Instrument if position != midi_prefix => {
            return Err(format!(
                "an instrument goes after the track's {midi_prefix} MIDI effects (position {midi_prefix})"
            )
            .into());
        }
        suhina_device_sdk::DeviceRole::MidiEffect if position > midi_prefix => {
            return Err(format!(
                "a MIDI effect goes before the instrument and the audio effects (position 0 to {midi_prefix})"
            )
            .into());
        }
        suhina_device_sdk::DeviceRole::Effect => check_effect_position(first_effect, channel.devices.len(), position)?,
        _ => {}
    }
    let position = take_out(&mut channel.devices, replaced.as_ref(), position);
    channel.devices.insert(position, device);
    Ok(json!({
        "device": position, "id": graph.id, "name": graph.name, "kind": "sd",
        "replaced": replaced.map(|(_, name)| name),
    }))
}

/// A Faust source is at most this large: the commands and the host share the limit.
pub(crate) const MAX_FAUST_SOURCE_BYTES: usize = 1024 * 1024;

/// Whether a Faust source declares itself an instrument: `declare role "instrument";` in its
/// text (`docs/spec/faust-devices.md`). Comments are ignored; a file is capped at 1 MiB.
pub fn faust_instrument(path: &std::path::Path) -> Result<bool, CommandError> {
    Ok(faust_instrument_text(&faust_text(path)?))
}

/// The text of a Faust source, with the size limit the commands and the host share. The file is
/// read through the limit, not checked and then read whole: a file that grows, or is not a plain
/// file at all, cannot make this wait or read without bound.
pub(crate) fn faust_text(path: &std::path::Path) -> Result<String, CommandError> {
    let bytes = suhina_fs::read_plain(path, MAX_FAUST_SOURCE_BYTES).map_err(|error| match error {
        suhina_fs::ReadError::TooLarge(_) => "a .dsp source is at most 1 MiB".to_string(),
        other => other.message(path, MAX_FAUST_SOURCE_BYTES),
    })?;
    String::from_utf8(bytes).map_err(|_| format!("{}: the source is not UTF-8 text", path.display()).into())
}

/// The metadata a Faust source declares: the standard `declare` lines, when present.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FaustMetadata {
    pub name: String,
    pub author: String,
    pub version: String,
    pub license: String,
    pub copyright: String,
    pub description: String,
    /// Whether a `declare role` says the program is an instrument; `None` with no role.
    pub role: Option<bool>,
}

impl FaustMetadata {
    /// The metadata as the source editor shows it: absent fields are `null`.
    pub(crate) fn json(&self) -> Value {
        let value = |text: &str| if text.is_empty() { Value::Null } else { Value::String(text.to_owned()) };
        json!({
            "name": value(&self.name),
            "author": value(&self.author),
            "version": value(&self.version),
            "license": value(&self.license),
            "copyright": value(&self.copyright),
            "description": value(&self.description),
            "role": if self.role.unwrap_or(false) { "instrument" } else { "effect" },
        })
    }

    fn set(&mut self, key: &str, value: String) {
        match key {
            "name" => self.name = value,
            "author" => self.author = value,
            "version" => self.version = value,
            "license" => self.license = value,
            "copyright" => self.copyright = value,
            "description" => self.description = value,
            "role" => self.role = Some(value.eq_ignore_ascii_case("instrument")),
            _ => {}
        }
    }
}

/// One token of a Faust source, for its metadata declarations. Comments are already spaces
/// (see [`faust_without_comments`]); a string is one token, so words inside it are not declarations.
enum FaustToken<'a> {
    Word(&'a str),
    Text(&'a str),
    Punct,
}

/// The words, strings and punctuation of `code`, in order.
fn faust_tokens(code: &str) -> Vec<FaustToken<'_>> {
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < code.len() {
        let Some(ch) = code[at..].chars().next() else { break };
        if ch.is_whitespace() || ch == '\u{feff}' {
            at += ch.len_utf8();
            continue;
        }
        if ch == '"' {
            let start = at;
            at += ch.len_utf8();
            while at < code.len() {
                let Some(inner) = code[at..].chars().next() else { break };
                if inner == '\\' {
                    at += inner.len_utf8();
                    if let Some(escaped) = code[at..].chars().next() {
                        at += escaped.len_utf8();
                    }
                } else if inner == '"' {
                    at += inner.len_utf8();
                    break;
                } else {
                    at += inner.len_utf8();
                }
            }
            tokens.push(FaustToken::Text(&code[start..at]));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = at;
            while at < code.len() {
                let Some(inner) = code[at..].chars().next() else { break };
                if inner.is_ascii_alphanumeric() || inner == '_' || inner == '$' {
                    at += inner.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(FaustToken::Word(&code[start..at]));
            continue;
        }
        tokens.push(FaustToken::Punct);
        at += ch.len_utf8();
    }
    tokens
}

/// A declaration's value without its quotes and escapes.
fn faust_declaration_value(token: &str) -> String {
    let inner = token.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or(token);
    let mut value = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some(other) => value.push(other),
                None => {}
            }
        } else {
            value.push(ch);
        }
    }
    value
}

/// The standard metadata a Faust source declares. A declaration may use any whitespace between
/// its words, and may follow another statement on the same line; a string never declares one.
pub(crate) fn faust_metadata(text: &str) -> FaustMetadata {
    let code = faust_without_comments(text);
    let tokens = faust_tokens(&code);
    let mut metadata = FaustMetadata::default();
    let mut at = 0;
    while at < tokens.len() {
        if !matches!(tokens.get(at), Some(FaustToken::Word("declare"))) {
            at += 1;
            continue;
        }
        let Some(FaustToken::Word(key)) = tokens.get(at + 1) else {
            at += 1;
            continue;
        };
        let value = match tokens.get(at + 2) {
            Some(FaustToken::Word(value) | FaustToken::Text(value)) => faust_declaration_value(value),
            _ => String::new(),
        };
        if !value.is_empty() {
            metadata.set(key, value);
        }
        at += 3;
    }
    metadata
}

/// Whether `text`, a Faust source, declares itself an instrument; comments are ignored.
pub(crate) fn faust_instrument_text(text: &str) -> bool {
    faust_metadata(text).role.unwrap_or(false)
}

/// `text` with `//` and `/* ... */` comments replaced by spaces, keeping its lines. A string keeps
/// its text, so a comment marker inside one is not a comment.
fn faust_without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    out.push(escaped);
                }
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                out.push_str("  ");
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                    out.push(' ');
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                out.push_str("  ");
                let mut previous = '\0';
                for next in chars.by_ref() {
                    out.push(if next == '\n' { '\n' } else { ' ' });
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Adds a Faust device: the `.dsp` source is the device, and the plug-in host
/// compiles it when the track loads (ADR 0043). Its parameters are reported once it runs.
pub(crate) fn add_faust(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let given = Args::new(params).raw_str("path").ok_or("path must be a .dsp file")?;
    let path = std::path::Path::new(given);
    if !path.is_file() {
        return Err(format!("{}: no such file", path.display()).into());
    }
    if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dsp")) {
        return Err("a Faust device runs a .dsp file".into());
    }
    let source = faust_text(path)?;
    let metadata = faust_metadata(&source);
    let instrument = metadata.role.unwrap_or(false);
    let file_name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| "Faust".into());
    let declared = metadata.name.trim();
    let name = if declared.is_empty() { file_name } else { declared.chars().take(MAX_DEVICE_NAME).collect() };
    let path = crate::files::absolute(path);
    let device =
        Device { instrument, ..Device::new(name.clone(), DeviceKind::Faust { path: path.display().to_string() }) };
    if let Some(value) = crate::device_groups::insert_into_group(session, params, device.clone())? {
        return Ok(json!({ "device": value, "name": name, "kind": "faust", "instrument": instrument }));
    }
    if instrument {
        let track = track_or_main_id(&session.project, params)?;
        // Main (no track of its own) and returns play no notes either.
        if !session.project.track(track).is_some_and(|t| t.content.notes) {
            return Err("an instrument goes on a MIDI track".into());
        }
        let replaced = instrument_in(session, params)?;
        let channel = device_channel(session, params)?;
        if suhina_model::count_devices(&channel.devices) >= MAX_DEVICES && replaced.is_none() {
            return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
        }
        let midi_prefix = midi_prefix(&channel.devices);
        let position = match Args::new(params).value("position") {
            None => midi_prefix,
            Some(value) => value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n <= channel.devices.len())
                .ok_or_else(|| format!("position must be from 0 to {}", channel.devices.len()))?,
        };
        if position != midi_prefix {
            return Err(format!(
                "an instrument goes after the track's {midi_prefix} MIDI effects (position {midi_prefix})"
            )
            .into());
        }
        let position = take_out(&mut channel.devices, replaced.as_ref(), position);
        channel.devices.insert(position, device);
        return Ok(json!({
            "device": position, "name": name, "kind": "faust", "instrument": true,
            "replaced": replaced.map(|(_, name)| name),
        }));
    }
    let first_effect = first_effect_position(session, params)?;
    let channel = device_channel(session, params)?;
    if suhina_model::count_devices(&channel.devices) >= MAX_DEVICES {
        return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
    }
    let position = match Args::new(params).value("position") {
        None => channel.devices.len(),
        Some(value) => value
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= channel.devices.len())
            .ok_or_else(|| format!("position must be from 0 to {}", channel.devices.len()))?,
    };
    check_effect_position(first_effect, channel.devices.len(), position)?;
    channel.devices.insert(position, device);
    Ok(json!({ "device": position, "name": name, "kind": "faust", "instrument": false }))
}

/// The source of a Faust device, for the editor.
pub(crate) fn faust_source(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel_read(session, params)?;
    let at = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &at).ok_or("the device is missing")?;
    let DeviceKind::Faust { path } = &device.kind else {
        return Err("device.faustSource reads Faust devices only".into());
    };
    if !std::path::Path::new(path).is_absolute() {
        return Err("the source path is relative; remove the device and add the .dsp again".into());
    }
    let source = faust_text(std::path::Path::new(path))?;
    let metadata = faust_metadata(&source);
    Ok(json!({
        "id": device.id.0,
        "path": path,
        "source": source,
        "name": device.name,
        "metadata": metadata.json(),
    }))
}

/// Writes a Faust device's source, then restarts the running device when the plug-in host is
/// open. The role is fixed for a device's life: changing effect to instrument would change where
/// notes go, so the editor asks for the device to be added again instead.
pub(crate) fn set_faust_source(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let source = Args::new(params).raw_str("source").ok_or("source must be the .dsp text")?;
    if source.len() > MAX_FAUST_SOURCE_BYTES {
        return Err("a .dsp source is at most 1 MiB".into());
    }
    let id = match Args::new(params).value("id") {
        None => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or("id must be a device id read with the source")?,
        ),
    };
    let channel = device_channel(session, params)?;
    let at = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &at).ok_or("the device is missing")?;
    let DeviceKind::Faust { path } = &device.kind else {
        return Err("device.setFaustSource writes Faust devices only".into());
    };
    if let Some(id) = id
        && device.id.0 != id
    {
        return Err("the device changed since its source was read; reopen the source editor".into());
    }
    let device_id = device.id.0;
    let path = path.clone();
    if !std::path::Path::new(&path).is_absolute() {
        return Err("the source path is relative; remove the device and add the .dsp again".into());
    }
    let metadata = faust_metadata(source);
    if metadata.role.unwrap_or(false) != device.instrument {
        return Err("the role changed: remove the device and add the .dsp again".into());
    }
    // Saving the text the file already holds changes nothing: the running program keeps its
    // state and no restart is asked for.
    if faust_text(std::path::Path::new(&path)).is_ok_and(|current| current == source) {
        return Ok(json!({
            "id": device_id,
            "path": path,
            "saved": false,
            "restarted": false,
            "unchanged": true,
            "metadata": metadata.json(),
        }));
    }
    // Save beside the source and rename it into place: a full disk or an interrupted write
    // leaves the old source as it was. A symlinked source keeps its link.
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone().into());
    suhina_fs::write_atomic(&target, source).map_err(|e| format!("{path}: {e}"))?;
    // Every device that names this source shares the file: all of them lose the state that
    // belonged to the old text, and every running one restarts, not only the device edited.
    let same = |candidate: &str| {
        std::fs::canonicalize(candidate)
            .map_or_else(|_| std::path::Path::new(candidate) == target, |real| real == target)
    };
    for channel in &mut session.project.channels {
        let paths: Vec<Vec<usize>> = suhina_model::walk_devices(&channel.devices)
            .into_iter()
            .filter(|(_, device)| matches!(&device.kind, DeviceKind::Faust { path } if same(path)))
            .map(|(path, _)| path)
            .collect();
        for path in paths {
            if let Some(device) = device_at_mut(&mut channel.devices, &path) {
                device.state = None;
            }
        }
    }
    let keys: Vec<u64> = suhina_engine::plugin_devices(&session.project)
        .into_iter()
        .filter(|found| {
            session
                .project
                .channels
                .iter()
                .find(|channel| channel.id == found.channel)
                .and_then(|channel| device_at(&channel.devices, &found.path))
                .is_some_and(|device| matches!(&device.kind, DeviceKind::Faust { path } if same(path)))
        })
        .map(|found| found.key)
        .collect();
    let mut restarted = false;
    for key in keys {
        let _ = session.plugins.forget_state(key);
        if session.plugins.env().is_some() && session.plugins.restart(key).is_ok() {
            restarted = true;
        }
    }
    Ok(json!({
        "id": device_id,
        "path": path,
        "saved": true,
        "restarted": restarted,
        "metadata": metadata.json(),
    }))
}

pub(crate) fn update_sd(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Args::new(params).raw_str("path").ok_or("path must be the newer .sd device file")?;
    let channel = device_channel(session, params)?;
    let at = device_path(&channel.devices, params, "device")?;
    let index = path_value(&at);
    let mapped = crate::macros::mapped_params(&channel.devices, &at);
    let device = device_at_mut(&mut channel.devices, &at).ok_or("the device is missing")?;
    if device.kind != DeviceKind::Sd {
        return Err("device.updateSd only updates .sd devices".into());
    }
    let bytes = device.state.as_deref().ok_or("the .sd graph is missing")?;
    let text = std::str::from_utf8(bytes).map_err(|_| "the embedded .sd graph is invalid UTF-8")?;
    let current = suhina_device_sdk::DeviceGraph::from_sd(text).map_err(|e| e.to_string())?;
    let newer = suhina_device_sdk::DeviceGraph::read_file(std::path::Path::new(path)).map_err(|e| e.to_string())?;
    if current.id != newer.id || current.role != newer.role {
        return Err("the .sd file must have the same device id and role".into());
    }
    if newer.device_version <= current.device_version {
        return Err("the .sd file must have a newer device version".into());
    }
    let values = device.params.iter().map(|parameter| (parameter.id.clone(), parameter.value)).collect::<Vec<_>>();
    let migrated = newer.migrate_parameter_values(current.device_version, &values).map_err(|e| e.to_string())?;
    // A parameter a macro maps has the macro as its one source: a migration that renames, drops
    // or clamps it would take it from under its mapping, so the update is refused until it is
    // unmapped.
    for m in &mapped {
        let before = values.iter().find(|(id, _)| *id == m.param).map(|(_, value)| *value);
        let after = migrated.iter().find(|(id, _)| *id == m.param).map(|(_, value)| *value);
        if before.is_some() && before != after {
            return Err(format!(
                "device.updateSd would {} {}, which follows macro {} ({:?}) of the device group {:?} at {}; macro.unmap frees it",
                if after.is_some() { "change" } else { "remove" },
                m.param,
                m.number,
                m.name,
                m.group_name,
                path_value(&m.group)
            )
            .into());
        }
    }
    let state = newer.to_sd().map_err(|e| e.to_string())?.into_bytes();
    let from_version = current.device_version;
    device.name = newer.name.clone();
    device.state = Some(state.into());
    device.params = migrated.into_iter().map(|(id, value)| DeviceParam::new(id, value)).collect();
    Ok(
        json!({ "device": index, "id": newer.id, "name": newer.name, "from_version": from_version, "to_version": newer.device_version }),
    )
}

/// Reads voice `voice` of the preset file at `path`.
pub(crate) fn read_preset(
    path: &std::path::Path,
    voice: usize,
) -> Result<suhina_device_registry::Preset, CommandError> {
    let data = suhina_fs::read_plain(path, suhina_device_registry::MAX_PRESET_BYTES).map_err(|error| {
        if matches!(error, suhina_fs::ReadError::TooLarge(_)) {
            format!("{}: a preset file is at most 64 KiB", path.display())
        } else {
            error.message(path, suhina_device_registry::MAX_PRESET_BYTES)
        }
    })?;
    suhina_device_registry::preset(&data, voice).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// Removes the device at `path` from `devices`.
fn remove_at(devices: &mut Vec<Device>, path: &[usize]) -> Option<Device> {
    let (&index, parent) = path.split_last()?;
    let list = crate::device_groups::container_mut(devices, parent)?;
    (index < list.len()).then(|| list.remove(index))
}

/// Drops the printed stages owned by the removed devices from every clip, keeping the printed
/// WAVs in place: a later refresh can replace a print. The content a removed stage produced is
/// still marked as a render so a downstream editor keeps its source identity.
fn scrub_removed_hosts(project: &mut suhina_model::Project, hosts: &[suhina_model::DeviceId]) {
    let mut outputs: Vec<suhina_model::ContentId> = Vec::new();
    for clip in project.arrangement.lanes.iter_mut().flat_map(|lane| &mut lane.clips) {
        for (at, stage) in clip.audio.ara_stages.iter().enumerate() {
            if hosts.contains(&stage.host) {
                let output = clip.audio.ara_stages.get(at + 1).map_or(clip.content, |next| next.input);
                if !outputs.contains(&output) {
                    outputs.push(output);
                }
            }
        }
        clip.audio.ara_stages.retain(|stage| !hosts.contains(&stage.host));
    }
    for id in outputs {
        crate::ara::mark_render_content_id(project, id);
    }
}

pub(crate) fn remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let removed = remove_at(&mut channel.devices, &path).ok_or("the device is missing")?;
    let remaining = channel.devices.len();
    scrub_removed_hosts(&mut session.project, &[removed.id]);
    Ok(json!({ "removed": removed.name, "devices": remaining }))
}

/// The device paths `params.devices` names among `devices`, each once and none inside another
/// one named, last first (so removing them in this order keeps the others' paths).
fn device_list(devices: &[Device], params: &Value) -> Result<Vec<Vec<usize>>, CommandError> {
    let list =
        Args::new(params).value("devices").and_then(Value::as_array).ok_or("devices must be a list of device paths")?;
    let mut out: Vec<Vec<usize>> = Vec::with_capacity(list.len());
    for value in list {
        let path = crate::device_groups::parse_path(value)
            .filter(|p| p.len() % 2 == 1 && device_at(devices, p).is_some())
            .ok_or("each device must be a device index or path on the track, as in track.devices")?;
        if !out.contains(&path) {
            out.push(path);
        }
    }
    if out.is_empty() {
        return Err("devices must name at least one device".into());
    }
    let named = out.clone();
    out.retain(|p| !named.iter().any(|other| other.len() < p.len() && p.starts_with(other)));
    out.sort_unstable_by(|a, b| b.cmp(a));
    Ok(out)
}

/// `device.removeMany {track, devices}`: removes several devices of a track as one undo step.
pub(crate) fn remove_many(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel(session, params)?;
    let paths = device_list(&channel.devices, params)?;
    let mut hosts = Vec::new();
    let removed: Vec<String> = paths
        .iter()
        .filter_map(|p| remove_at(&mut channel.devices, p))
        .map(|d| {
            hosts.push(d.id);
            d.name
        })
        .collect();
    let devices = channel.devices.len();
    scrub_removed_hosts(&mut session.project, &hosts);
    Ok(json!({ "removed": removed, "devices": devices }))
}

/// `device.copy {track, devices}`: copies devices, with their parameters, automation and a
/// running plug-in's state as it is now, for `device.paste`.
pub(crate) fn copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let (heard, _) = session.heard();
    // Main has no track: its channel is found through `channel_of_track` as a track's is.
    let channel = heard.channel_of_track(track).ok_or("the track has no mixer channel")?;
    let mut paths = device_list(&channel.devices, params)?;
    paths.reverse();
    let copied: Vec<Device> = paths.iter().filter_map(|p| device_at(&channel.devices, p).cloned()).collect();
    let names: Vec<String> = copied.iter().map(|d| d.name.clone()).collect();
    session.clipboards.device_folds = copied.iter().map(|d| folds_of(&session.project, d)).collect();
    session.clipboards.devices = copied;
    Ok(json!({ "copied": names }))
}

/// `device.duplicateMany {track, devices}`: copies of several devices, in their order, right
/// after the last of them, as one undo step; a running plug-in's copy starts with its state as it
/// is now. The device clipboard stays as it was (#685). The devices must share a chain or branch.
/// The chain's rules hold for the result (one instrument, MIDI effects first); a copy that would
/// break them is refused (#803).
pub(crate) fn duplicate_many(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let mut paths = device_list(&device_channel_read(session, params)?.devices, params)?;
    paths.reverse();
    let last = paths.last().ok_or("devices must name at least one device")?;
    let (&index, parent) = last.split_last().ok_or("a device path is empty")?;
    // The copies go in one place, so the picks must share it: a copy of a top-level device does
    // not belong inside a group's branch.
    if paths.iter().any(|p| p.split_last().is_none_or(|(_, other)| other != parent)) {
        return Err("the devices must be in the same chain or branch".into());
    }
    put_copies(session, params, &paths, parent, index + 1)
}

/// Puts copies of the devices at `paths`, in that order, at `at` in the list `parent` of the same
/// track. A running plug-in's copy starts with its state as it is now.
fn put_copies(
    session: &mut Session,
    params: &Value,
    paths: &[Vec<usize>],
    parent: &[usize],
    at: usize,
) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let (heard, _) = session.heard();
    let heard_devices = heard.channel_of_track(track).map(|c| c.devices.clone());
    let own = device_channel_read(session, params)?.devices.clone();
    let copies: Vec<Device> = paths
        .iter()
        .map(|p| {
            heard_devices
                .as_deref()
                .and_then(|h| device_at(h, p))
                .or_else(|| device_at(&own, p))
                .map(Device::copied)
                .ok_or_else(|| CommandError::from("a device is missing"))
        })
        .collect::<Result<_, _>>()?;
    let count = copies.len();
    let folds: Vec<Folds> =
        paths.iter().filter_map(|p| device_at(&own, p)).map(|d| folds_of(&session.project, d)).collect();
    let channel = device_channel_read(session, params)?.id;
    let places: Vec<Vec<usize>> = (at..at + count).map(|i| [parent, &[i]].concat()).collect();
    crate::device_groups::edit_chain(session, params, |devices| {
        let list = crate::device_groups::container_mut(devices, parent).ok_or("the device is missing")?;
        if at > list.len() {
            return Err("to is past the end of the track's chain".into());
        }
        list.splice(at..at, copies);
        Ok(())
    })?;
    fold_copies(&mut session.project, channel, &places, &folds)?;
    Ok(json!({ "devices": places.iter().map(|path| path_value(path)).collect::<Vec<_>>() }))
}

/// Whether `device` is an instrument, and whether it is a MIDI effect: the two that only go on a
/// track that plays notes. A group is what its branches start with (`kind_of`); a single device is
/// its own role, or a plug-in's in the catalog.
fn needs_notes(session: &Session, device: &Device) -> (bool, bool) {
    let grouped = crate::device_groups::kind_of(session, device);
    let role = chain_role(device);
    let instrument = grouped == crate::device_groups::Kind::Instrument
        || match role {
            Some(role) => role == Role::Instrument,
            None => session
                .plugins
                .env()
                .and_then(|env| crate::device_plugin(&env.catalog, device))
                .is_some_and(|(found, _)| crate::is_instrument(found.plugin)),
        };
    let midi_effect =
        !instrument && (grouped == crate::device_groups::Kind::MidiEffect || role == Some(Role::MidiEffect));
    (instrument, midi_effect)
}

impl Session {
    /// The devices of `from` that go when its whole chain is taken to `to`, by their places in it:
    /// all but a clip host, which belongs to the track's clips, and, when `to` plays no notes, but
    /// the instrument and the MIDI effects too.
    pub fn chain_that_goes(&self, from: suhina_model::TrackId, to: suhina_model::TrackId) -> Vec<usize> {
        let notes = self.project.track(to).is_some_and(|t| t.content.notes);
        let devices = self.project.channel_of_track(from).map_or(&[][..], |c| &c.devices);
        let goes = |d: &Device| !d.clip_host && (notes || needs_notes(self, d) == (false, false));
        devices.iter().enumerate().filter(|(_, d)| goes(d)).map(|(at, _)| at).collect()
    }

    /// The effects of `track`'s chain, by their places in it: what a copy of the whole chain along
    /// itself takes, as a track holds one instrument, with its MIDI effects before it.
    pub fn chain_effects(&self, track: suhina_model::TrackId) -> Vec<usize> {
        let devices = self.project.channel_of_track(track).map_or(&[][..], |c| &c.devices);
        let effect = |d: &Device| !d.clip_host && needs_notes(self, d) == (false, false);
        devices.iter().enumerate().filter(|(_, d)| effect(d)).map(|(at, _)| at).collect()
    }
}

/// `device.moveToTrack {track, device, to_track, copy?}`: a device (a group with everything in
/// it) dragged onto another track (#688): moved there, or with `copy` copied, as one undo step.
/// It goes where its kind goes on that track: an instrument or a MIDI effect after the MIDI
/// effects that lead the chain (on a track that plays notes), an effect at the end. A running
/// plug-in's state goes with it as it is now.
pub(crate) fn move_to_track(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let Landed { track, at, copied, replaced } = land(session, params)?;
    Ok(json!({ "track": track.0, "device": at, "copied": copied, "replaced": replaced.map(|(_, name)| name) }))
}

/// Where a device came to on another track.
struct Landed {
    track: suhina_model::TrackId,
    at: usize,
    copied: bool,
    /// The instrument it took the place of: where that was in the chain, and its name.
    replaced: Option<(usize, String)>,
}

/// Takes the device of [`move_to_track`]'s `params` to its other track.
fn land(session: &mut Session, params: &Value) -> Result<Landed, CommandError> {
    let from = track_or_main_id(&session.project, params)?;
    let to = crate::commands::track_or_main_at(&session.project, params, "toTrack")?;
    if from == to {
        return Err("the device is on that track already; device.move moves it along the chain".into());
    }
    let copy = match Args::new(params).value("copy") {
        None => false,
        Some(v) => v.as_bool().ok_or("copy must be true or false")?,
    };
    let channel_of = |p: &suhina_model::Project, track| {
        p.channel_of_track(track).map(|c| c.id).ok_or("the track has no mixer channel")
    };
    let (source, target) = (channel_of(&session.project, from)?, channel_of(&session.project, to)?);
    let (heard, _) = session.heard();
    let heard_devices = heard.channel(source).map(|c| c.devices.clone());
    let devices = &session.project.channel(source).ok_or("the track's channel is missing")?.devices;
    let path = device_path(devices, params, "device")?;
    let mut device = heard_devices
        .as_deref()
        .and_then(|h| device_at(h, &path))
        .or_else(|| device_at(devices, &path))
        .cloned()
        .ok_or("the device is missing")?;
    let (instrument, midi_effect) = needs_notes(session, &device);
    let plays_notes = session.project.track(to).is_some_and(|t| t.content.notes);
    if (instrument || midi_effect) && !plays_notes {
        let what = if instrument { "an instrument" } else { "a MIDI effect" };
        return Err(format!("{what} goes on a MIDI track").into());
    }
    let replaced = if instrument { instrument_in(session, &json!({ "track": to.0 }))? } else { None };
    let chain = &session.project.channel(target).ok_or("the track's channel is missing")?.devices;
    let leaving = replaced
        .as_ref()
        .and_then(|(at, _)| chain.get(*at))
        .map_or(0, |d| suhina_model::count_devices(std::slice::from_ref(d)));
    if suhina_model::count_devices(chain) + suhina_model::count_devices(std::slice::from_ref(&device)) - leaving
        > MAX_DEVICES
    {
        return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
    }
    let position = if instrument || midi_effect { midi_prefix(chain) } else { chain.len() };
    let folds = folds_of(&session.project, &device);
    if copy {
        device.forget_ids();
    } else {
        let devices = &mut session
            .project
            .channels
            .iter_mut()
            .find(|c| c.id == source)
            .ok_or("the track's channel is missing")?
            .devices;
        remove_at(devices, &path).ok_or("the device is missing")?;
    }
    let chain = &mut session
        .project
        .channels
        .iter_mut()
        .find(|c| c.id == target)
        .ok_or("the track's channel is missing")?
        .devices;
    let position = take_out(chain, replaced.as_ref(), position);
    chain.insert(position, device);
    if copy {
        fold_copies(&mut session.project, target, &[vec![position]], &[folds])?;
    }
    Ok(Landed { track: to, at: position, copied: copy, replaced })
}

/// `device.moveMany {track, devices, toTrack?, copy?, to?}`: several devices dragged together, in
/// their order, as one undo step: to another track, each as `device.moveToTrack` takes it, or
/// before the position `to` on their own, moved there or with `copy` copied.
pub(crate) fn move_many(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let mut paths = device_list(&device_channel_read(session, params)?.devices, params)?;
    paths.reverse();
    let to = args.value("to").filter(|v| !v.is_null());
    let copy = args.value("copy").cloned().unwrap_or(Value::Bool(false));
    let copies = copy.as_bool().ok_or("copy must be true or false")?;
    let Some(to_track) = args.value("toTrack").filter(|v| !v.is_null()) else {
        let to = to.and_then(Value::as_u64).ok_or("give toTrack, or to as a position on the track")? as usize;
        let mut indexes = Vec::with_capacity(paths.len());
        for path in &paths {
            let [index] = path.as_slice() else {
                return Err("only devices on the track itself move along its chain together".into());
            };
            indexes.push(*index);
        }
        if copies {
            return put_copies(session, params, &paths, &[], to);
        }
        return crate::device_groups::edit_chain(session, params, |devices| {
            if to > devices.len() {
                return Err("to is past the end of the track's chain".into());
            }
            let first = to - indexes.iter().filter(|index| **index < to).count();
            let mut moved = Vec::with_capacity(indexes.len());
            for index in indexes.iter().rev() {
                moved.push(devices.remove(*index));
            }
            let count = moved.len();
            devices.splice(first..first, moved.into_iter().rev());
            Ok(json!({ "devices": (first..first + count).collect::<Vec<_>>() }))
        });
    };
    if to.is_some() {
        return Err("give toTrack or to, not both".into());
    }
    let track = args.value("track").cloned().unwrap_or_default();
    let to = crate::commands::track_or_main_at(&session.project, params, "toTrack")?;
    let there = session.project.channel_of_track(to).map_or(0, |c| c.devices.len());
    let had_instrument = instrument_in(session, &json!({ "track": to_track }))?.is_some();
    let mut replaced = Value::Null;
    let mut landed: Vec<usize> = Vec::with_capacity(paths.len());
    for (done, path) in paths.iter().enumerate() {
        // What has left the lists before this one moved it up.
        let mut now = path.clone();
        for gone in paths.iter().take(if copies { 0 } else { done }) {
            if let Some((index, parent)) = gone.split_last()
                && path.starts_with(parent)
                && path.get(parent.len()).is_some_and(|step| step > index)
                && let Some(step) = now.get_mut(parent.len())
            {
                *step -= 1;
            }
        }
        let one = json!({ "track": track, "device": path_value(&now), "toTrack": to_track, "copy": copies });
        let out = land(session, &one)?;
        // Those before it moved with the instrument it replaced, and with its own place.
        if let Some((gone, name)) = out.replaced {
            landed.iter_mut().filter(|at| **at > gone).for_each(|at| *at -= 1);
            replaced = Value::from(name);
        }
        landed.iter_mut().filter(|at| **at >= out.at).for_each(|at| *at += 1);
        landed.push(out.at);
    }
    landed.sort_unstable();
    // One instrument may take the place of the track's own; a second would throw away the first.
    let left = there + paths.len() - usize::from(had_instrument && !replaced.is_null());
    if session.project.channel_of_track(to).map_or(0, |c| c.devices.len()) != left {
        return Err("a track holds one instrument; move them to tracks of their own".into());
    }
    Ok(json!({
        "track": to.0, "count": paths.len(), "devices": landed, "copied": copies, "replaced": replaced,
    }))
}

/// `device.paste {track, position?}`: puts the copied devices into a track's chain at
/// `position` (the end when left out), in the order they were copied, as one undo step.
pub(crate) fn paste(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if session.clipboards.devices.is_empty() {
        return Err("no devices have been copied".into());
    }
    let copied = session.clipboards.devices.clone();
    let count = copied.len();
    let mut places = Vec::with_capacity(count);
    let pasted = crate::device_groups::edit_chain(session, params, |devices| {
        let (parent, position) = crate::device_groups::position_path(devices, params, "position")?
            .unwrap_or_else(|| (Vec::new(), devices.len()));
        let list = crate::device_groups::container_mut(devices, &parent).ok_or("the position is missing")?;
        for (offset, mut device) in copied.into_iter().enumerate() {
            device.forget_ids();
            list.insert(position + offset, device);
        }
        let pasted: Vec<Value> = (position..position + count)
            .map(|i| {
                let mut path = parent.clone();
                path.push(i);
                places.push(path);
                path_value(places.last().map_or(&[], Vec::as_slice))
            })
            .collect();
        Ok(json!({ "devices": pasted }))
    })?;
    let channel = device_channel_read(session, params)?.id;
    let folds = session.clipboards.device_folds.clone();
    fold_copies(&mut session.project, channel, &places, &folds)?;
    // The files the person chose for these devices where they were copied from run here too,
    // from the sync after this edit.
    let chosen = session.clipboards.chosen_files.clone();
    session.device_files.chosen.extend(chosen);
    Ok(pasted)
}

pub(crate) fn set_enabled(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let enabled = Args::new(params).bool("enabled")?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    device.enabled = enabled;
    Ok(json!({ "device": path_value(&path), "enabled": enabled }))
}

/// `device.setAra {track, device, on}` (ADR 0033 › Amendment: several ARA plug-ins on a track):
/// the plug-in device becomes one of its track's clip hosts, after the others and before every
/// other device, and the track's audio clips that play through no ARA plug-in play through it;
/// off, it is an insert again at the end of the chain, the clips that played through it play as
/// they are, and its ARA edits stay in its state, unbound ([`Device::ARA_INSERT`]), for when it is
/// switched on again. On is refused for a device in a group, an instrument and a plug-in that
/// cannot edit clips (neither the scan nor a running host confirmed ARA). One undo step.
pub(crate) fn set_ara(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let on = Args::new(params).bool("on")?;
    let track = track_or_main_id(&session.project, params)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let &[at] = path.as_slice() else {
        return Err("a device in a group does not edit clips; take it out of the group first".into());
    };
    let mut at = at;
    let device = channel.devices.get(at).ok_or("the device is missing")?.clone();
    // An archive-bound device from before clip hosts is bound although its mark is off: an
    // explicit `on: false` must still make it an insert (`suhina/araInsert`).
    if device.clip_host == on && (on || !crate::ara::legacy_archive_bound(&device)) {
        return Ok(json!({ "device": at, "on": on, "changed": false }));
    }
    if on {
        if channel.devices.iter().any(|d| d.clip_host && d.kind == device.kind) {
            return Err(format!("{} already edits clips on this track", device.name).into());
        }
        if !is_plugin(&device.kind) || device.instrument {
            return Err(format!("{} does not edit clips over ARA; only an effect plug-in can", device.name).into());
        }
        let env = session.plugins.env().ok_or("no plug-in catalog is open; plugin.scan looks for installed ones")?;
        let plugin = crate::plugins::device_plugin(&env.catalog, &device).map(|(found, _)| found.plugin.clone());
        let Some(plugin) = plugin else {
            return Err(format!("{} is not installed", device.name).into());
        };
        let spec = plugin.spec();
        let known = plugin.ara || session.plugins.found_to_edit_clips(&spec);
        if !known {
            return Err(format!("{} does not edit clips over ARA", device.name).into());
        }
        // A different device becomes the first explicit host beside an old archive-bound editor:
        // name that editor's clips to it first, then follow it on the track.
        if crate::clip_ara::legacy_host(session, track).is_some_and(|legacy| legacy != at) {
            crate::clip_ara::adopt_legacy_host(session, track);
            let channel = device_channel(session, params)?;
            at = channel
                .devices
                .iter()
                .position(|d| device.id.is_some() && d.id == device.id)
                .or_else(|| channel.devices.iter().position(|d| d.kind == device.kind && d.name == device.name))
                .ok_or("the device is missing")?;
            if channel.devices.iter().any(|d| d.clip_host && d.kind == device.kind && d.id != device.id) {
                return Err(format!("{} already edits clips on this track", device.name).into());
            }
        }
    }
    let channel = device_channel(session, params)?;
    let was_first_host = !on && channel.devices.iter().position(|d| d.clip_host) == Some(at);
    let mut moved = channel.devices.remove(at);
    moved.clip_host = on;
    moved.extensions.0.retain(|e| !(e.format == "suhina" && e.key == Device::ARA_INSERT));
    let to = if on {
        channel.devices.iter().filter(|d| d.clip_host).count()
    } else {
        moved.extensions.0.push(suhina_model::Extension {
            format: "suhina".into(),
            key: Device::ARA_INSERT.into(),
            data: Vec::new(),
        });
        channel.devices.len()
    };
    let id = moved.id;
    channel.devices.insert(to, moved);
    session.project.assign_ids()?;
    let id = if id.is_some() {
        id
    } else {
        session.project.channel_of_track(track).and_then(|c| c.devices.get(to)).map_or(id, |d| d.id)
    };
    let p = &session.project;
    // On: the track's audio clips that play through no ARA plug-in play through it. Off: the clips
    // that played through it play as they are.
    let changed: Vec<suhina_model::ClipId> = p
        .arrangement
        .lanes
        .iter()
        .filter(|l| l.track == Some(track))
        .flat_map(|l| &l.clips)
        .filter(|c| {
            if on {
                p.clip_host_of(track, c).is_none_or(|host| host == to)
                    && !c.audio.ara_stages.iter().any(|stage| stage.host == id)
                    && crate::clip_ara::plays_audio(p, track, c.content)
            } else {
                c.ara == Some(id) || (was_first_host && c.ara == Some(suhina_model::DeviceId::NONE))
            }
        })
        .map(|c| c.id)
        .collect();
    for clip in session
        .project
        .arrangement
        .lanes
        .iter_mut()
        .filter(|l| l.track == Some(track))
        .flat_map(|l| l.clips.iter_mut())
        .filter(|c| changed.contains(&c.id))
    {
        clip.ara = on.then_some(id);
    }
    Ok(json!({ "device": to, "on": on, "changed": true, "clips": changed.len() }))
}

/// The longest name `device.rename` takes, in characters.
pub(crate) const MAX_DEVICE_NAME: usize = 200;

/// The shown name of a device added from a preset: the preset's own name, clipped to
/// [`MAX_DEVICE_NAME`] characters, or `fallback` when the preset names none. A plain device,
/// without a preset, keeps its own name.
pub(crate) fn preset_device_name(preset: &str, fallback: &str) -> String {
    let preset = preset.trim();
    if preset.is_empty() { fallback.to_owned() } else { preset.chars().take(MAX_DEVICE_NAME).collect() }
}

/// `device.rename {track, device, name}`: the name the panel, the menus and an editor's window
/// show. A plug-in keeps its own name the first time it is renamed (`Device::plugin_name`), as
/// finding it among the installed plug-ins goes by that name. One undo step.
pub(crate) fn rename(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").map(str::trim).filter(|n| !n.is_empty());
    let name = name.ok_or("name must be a text, not empty")?.to_string();
    if name.chars().count() > MAX_DEVICE_NAME {
        return Err(format!("name must be at most {MAX_DEVICE_NAME} characters").into());
    }
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let kept = device.extensions.0.iter().any(|e| e.format == "suhina" && e.key == Device::PLUGIN_NAME);
    if is_plugin(&device.kind) && !kept && device.name != name {
        device.extensions.0.push(suhina_model::Extension {
            format: "suhina".into(),
            key: Device::PLUGIN_NAME.into(),
            data: device.name.as_bytes().to_vec(),
        });
    }
    device.name.clone_from(&name);
    Ok(json!({ "device": path_value(&path), "name": name }))
}

/// Which of `device` and the devices in it `project` shows folded to a strip.
pub(crate) fn folds_of(project: &suhina_model::Project, device: &Device) -> Folds {
    let folded = |d: &Device| d.id.is_some() && project.collapsed_devices.contains(&d.id);
    suhina_model::walk_devices(std::slice::from_ref(device)).into_iter().map(|(_, d)| folded(d)).collect()
}

/// Folds the copies as what they are copies of was: the devices at `places` (paths) on `channel`, each
/// by the [`Folds`] in the same place of `folds`. Gives the copies their ids first.
pub(crate) fn fold_copies(
    project: &mut suhina_model::Project,
    channel: suhina_model::ChannelId,
    places: &[Vec<usize>],
    folds: &[Folds],
) -> Result<(), CommandError> {
    if !folds.iter().flatten().any(|folded| *folded) {
        return Ok(());
    }
    project.assign_ids()?;
    let devices = project.channel(channel).map_or(&[][..], |c| &c.devices);
    let mut ids = Vec::new();
    for (place, folds) in places.iter().zip(folds) {
        let Some(copy) = device_at(devices, place) else { continue };
        let copies = suhina_model::walk_devices(std::slice::from_ref(copy));
        ids.extend(copies.iter().zip(folds).filter(|(_, folded)| **folded).map(|((_, d), _)| d.id));
    }
    fold(project, ids);
    Ok(())
}

/// Adds `ids` to the project's folded devices.
pub(crate) fn fold(project: &mut suhina_model::Project, ids: Vec<suhina_model::DeviceId>) {
    let folded = &mut project.collapsed_devices;
    folded.extend(ids);
    folded.sort_unstable_by_key(|d| d.0);
    folded.dedup();
}

/// `device.setCollapsed {track, device, collapsed}`: folds a device to a thin strip in its chain,
/// or opens it again (#1082). Only how the chain looks: the project's `collapsed_devices`, saved
/// with it and one undo step, the device itself and what it plays left as they are.
pub(crate) fn set_collapsed(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let collapsed = Args::new(params).bool("collapsed")?;
    let (id, path) = {
        let channel = device_channel(session, params)?;
        let path = device_path(&channel.devices, params, "device")?;
        let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
        (device.id, path)
    };
    session.project.collapsed_devices.retain(|d| *d != id);
    if collapsed {
        fold(&mut session.project, vec![id]);
    }
    Ok(json!({ "device": path_value(&path), "collapsed": collapsed }))
}

/// `device.setEnabledMany {track, devices, enabled}`: several devices of a track on or off, one
/// undo step (0 or an on/off button with several devices picked, #948).
pub(crate) fn set_enabled_many(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let enabled = Args::new(params).bool("enabled")?;
    let channel = device_channel(session, params)?;
    let paths = device_list(&channel.devices, params)?;
    for path in &paths {
        let device = device_at_mut(&mut channel.devices, path).ok_or("a device is missing")?;
        device.enabled = enabled;
    }
    Ok(json!({ "devices": paths.len(), "enabled": enabled }))
}

/// The state text a device's file path stores (`device.add {file}`, `device.setNamFile`):
/// a shipped file's key stands whole; a file inside the library documents stores relative to
/// it ([ADR 0036] › it, so the project opens on another machine that has the same pack), one
/// outside keeps its absolute path, recorded when it is all there is.
pub(crate) fn device_file_state(session: &Session, kind: &str, path: &str) -> String {
    if path.starts_with("builtin:") {
        return path.to_owned();
    }
    // A library-relative state text (a path the library's base joins to an existing file, as
    // `device.file` reads it back) stays one: a caller that hands it back to `setNamFile` or
    // `device.add` keeps the same reference ([ADR 0036] › 4). So does a relative text the
    // shipped pack stands in for ([ADR 0036] › 7): the state names the pack's own place, and
    // the load reads the pack's file of that name when the disk copy is missing — a caller
    // that read `device.file` of a project opened elsewhere keeps the same reference, where
    // the working-folder absolute this would otherwise store is a load that fails off this
    // machine. Only when the pack carries the name and the text names no file from the
    // working folder: a file of the user's own in a folder shaped like the pack's place is
    // theirs, stored by its absolute path, or it would load from nowhere (#1369). A relative
    // path that is neither is a working-folder path: its absolute text is the state.
    let given = std::path::Path::new(path);
    if !given.is_absolute()
        && (session.library_base().is_some_and(|base| base.join(path).exists())
            || (Session::pack_file(kind, path).is_some() && !crate::files::absolute(given).is_file()))
    {
        // The relative form carries forward slashes on every platform, whatever separators
        // the caller's text had ([ADR 0036] › 4, the review): the same component join the
        // absolute branch writes, so a Windows caller's `Sounds\NAM\…` stores as
        // `Sounds/NAM/…` and opens on another machine's base, and a text carrying `.` or
        // doubled separators stores its plain form.
        return given
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
    }
    let absolute = crate::files::absolute(std::path::Path::new(path));
    match session.library_base() {
        Some(base) if absolute.starts_with(base) => match absolute.strip_prefix(base) {
            // The libraries-relative form carries forward slashes on every platform, so a
            // project saved on this machine's folders opens on another's, and the stored
            // text joins a base the same way ([ADR 0036] › 4).
            Ok(relative) => relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
            Err(_) => absolute.display().to_string(),
        },
        _ => absolute.display().to_string(),
    }
}

/// `device.setNamFile`: the file a NAM Amp Modeler or a NAM Cab Loader runs. The device's state
/// becomes the file's path; the parsed model or decoded IR goes into the session's assets with
/// this command, so the playing engine hears it with the next edit. One undo step, like the
/// other device edits.
pub(crate) fn set_file(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = params
        .get("path")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .ok_or("path must be a .nam model or a .wav IR file's path")?;
    // The device's kind first, from a read; no mutation until the file has loaded.
    let kind = {
        let track = track_or_main_id(&session.project, params)?;
        let channel = session.project.channel_of_track(track).ok_or("the track has no mixer channel")?;
        let path = device_path(&channel.devices, params, "device")?;
        match device_at(&channel.devices, &path) {
            Some(device) => match &device.kind {
                DeviceKind::Builtin(id) if suhina_device_registry::is_file_device(id) => id.clone(),
                _ => return Err("the device does not run a file".into()),
            },
            None => return Err("the device is missing".into()),
        }
    };
    let want_extension = suhina_device_registry::file_extension(&kind).ok_or("the device does not run a file")?;
    if !path.to_lowercase().ends_with(&format!(".{want_extension}")) {
        return Err(format!("a {kind} runs a .{want_extension} file").into());
    }
    // A shipped file's key is its own state ([ADR 0036]): `builtin:<device id>/<file name>` —
    // the pack's bytes load through the device's loader, one undo step, the same shown names.
    // Every other path joins the project at its absolute path, as before.
    let state_text = if path.starts_with("builtin:") {
        let Some((packed_id, _)) = suhina_device_registry::builtin_file_key_parts(path) else {
            return Err("a shipped file's key is builtin:<device id>/<file name>".into());
        };
        if packed_id != kind {
            return Err(format!("{kind:?} runs a shipped file of its own kind, not {packed_id:?}").into());
        }
        let asset = session.load_device_file(&kind, path).map_err(CommandError::new)?;
        // The shown name reads the key's file stem, like the lists' rows do ([ADR 0036] › it).
        let name = suhina_device_registry::asset_name(&asset, std::path::Path::new(path)).unwrap_or_default();
        let channel = device_channel(session, params)?;
        let device_track = device_path(&channel.devices, params, "device")?;
        let device = device_at_mut(&mut channel.devices, &device_track).ok_or("the device is missing")?;
        device.state = Some(path.as_bytes().into());
        return Ok(json!({ "device": path_value(&device_track), "file": path, "name": name }));
    } else {
        device_file_state(session, &kind, path)
    };
    // The person's own choice: an absolute file is read wherever it is while the session runs
    // (a path the project names is read only from where its audio may be, #617), and runs as
    // read now, so a save trusts it even before an edit reads the devices' files again.
    let newly_chosen =
        std::path::Path::new(&state_text).is_absolute() && session.device_files.chosen.insert(state_text.clone());
    let asset = match session.load_device_file(&kind, &state_text) {
        Ok(asset) => asset,
        Err(e) => {
            if newly_chosen {
                session.device_files.chosen.remove(&state_text);
            }
            return Err(CommandError::new(e));
        }
    };
    let name = suhina_device_registry::asset_name(&asset, std::path::Path::new(&state_text)).unwrap_or_default();
    let modified = session
        .resolve_device_file(&state_text)
        .and_then(|file| std::fs::metadata(file).ok())
        .and_then(|m| m.modified().ok());
    let files = &mut session.device_files;
    files.modified.insert(state_text.clone(), modified);
    files.notes.remove(state_text.as_str());
    files.assets.set(state_text.clone(), asset);
    files.changed = true;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    // The file the device names already (one the project named where it may not be read, chosen
    // again) leaves the project as it was, so no edit carries it to a playing engine.
    let unchanged = device.state.as_deref() == Some(state_text.as_bytes());
    device.state = Some(state_text.as_bytes().into());
    if unchanged {
        session.follow_device_files();
    }
    Ok(json!({ "device": path_value(&path), "file": state_text, "name": name }))
}

/// `device.file`: the file a NAM device runs — its absolute path (empty when none is set) and
/// the shown name either reads: the model's `metadata` name or the file's own without its
/// extension, for a device panel.
pub(crate) fn device_file(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel_read(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    let kind = match &device.kind {
        DeviceKind::Builtin(id) => id.clone(),
        _ => return Err("the device does not run a file".into()),
    };
    if !suhina_device_registry::is_file_device(&kind) {
        return Err("the device does not run a file".into());
    }
    let file = device.state.as_deref().and_then(|state| std::str::from_utf8(state).ok()).unwrap_or_default();
    let name = if file.is_empty() { String::new() } else { session.device_asset_name(file).unwrap_or_default() };
    Ok(json!({ "file": file, "name": name }))
}

/// The file text a saved preset names for a device's state ([ADR 0014] › Amendment): a
/// shipped key stands; a file the library carries names its library-relative path — including
/// one the library's move carried there, whose state still names the old folder
/// ([ADR 0036] › 4), an absolute text the write would otherwise refuse although the file is
/// in the library now — and a file outside the library keeps its state, which the write
/// refuses with its reason ([ADR 0014] › Amendment, the review).
fn preset_file_state(session: &Session, kind: &str, state: &str) -> String {
    if state.starts_with("builtin:") {
        return state.to_owned();
    }
    // The file the device actually runs, as the loads resolve it: the state's own place when
    // it is there, else the move's new place for an old-form state — a kept file's old place
    // wins, for the new tree's file of that name is another file.
    let resolved = session
        .resolve_device_file(state)
        .filter(|path| path.exists())
        .or_else(|| session.legacy_device_file(kind, state).filter(|path| path.exists()));
    let (Some(resolved), Some(base)) = (resolved, session.library_base()) else { return state.to_owned() };
    match resolved.strip_prefix(base) {
        // The preset's file carries forward slashes on every platform, like every
        // library-relative text ([ADR 0036] › 4).
        Ok(relative) if !relative.as_os_str().is_empty() => relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
        _ => state.to_owned(),
    }
}

/// `device.savePreset` ([ADR 0036] › it): a built-in device's values — and, with the file it
/// selects, one file reference (`device.state`, the NAM devices') — written into the library as
/// `Presets/<device id>/<name>.<device id>.preset.suhina` ([`ADR 0014`]'s format). A preset of
/// the same name is replaced: the preset is the user's, and saving again keeps working. Nothing
/// is written before the preset's bytes are made; the library's base is the one set on the
/// session (`Session::set_library_base`).
pub(crate) fn save_preset(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    // The trimmed name is the file's name too ([ADR 0014] › 5, the review): a name typed with
    // padding writes the same file a plain typing of it replaces.
    let name = Args::new(params).text("name")?;
    let name = name.trim();
    let is_kit = {
        let channel = device_channel_read(session, params)?;
        let path = device_path(&channel.devices, params, "device")?;
        device_at(&channel.devices, &path).is_some_and(|device| device.as_group().is_some_and(|group| group.drum_kit))
    };
    if is_kit {
        if Args::new(params).flag("collect")? {
            return Err("source collection is available for Instrument presets".into());
        }
        return crate::group_presets::save(session, params);
    }
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    let snapshot = device.clone();
    let (info, state, values) = match &device.kind {
        DeviceKind::Builtin(id) => {
            let info =
                suhina_device_registry::info(id).ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
            let state = if suhina_device_registry::is_file_device(id) {
                device.state.as_deref().and_then(|state| std::str::from_utf8(state).ok()).map(str::to_owned)
            } else {
                None
            };
            let values: Vec<(&str, f64)> = info
                .params
                .iter()
                .map(|param| {
                    let value = device
                        .params
                        .iter()
                        .rev()
                        .find(|p| p.id == param.id)
                        .map_or(param.default, |p| param.clamp(p.value));
                    (&*param.id, value)
                })
                .collect();
            (info, state, values)
        }
        _ => return Err("a preset is saved from a built-in effect, instrument or MIDI effect".into()),
    };
    let collect = Args::new(params).flag("collect")?;
    if info.id == "instrument" {
        return crate::instrument_presets::save(session, &snapshot, name, &values, collect);
    }
    if collect {
        return Err("source collection is available for Instrument presets".into());
    }
    // The preset's file names the file the device runs by the form a preset carries ([ADR 0014]
    // › Amendment): a state the library's move carried reads its new place, so the save works
    // where the state's own text would be refused.
    let file = state.map(|state| preset_file_state(session, info.id.as_ref(), &state));
    let bytes = suhina_device_registry::write_preset_file(&info.id, name, file.as_deref(), &values)
        .map_err(CommandError::new)?;
    let base = session.library_base().ok_or("the library's folder is not set")?;
    let folder = base.join("Presets").join(info.id.as_ref());
    if std::fs::create_dir_all(&folder).is_err() {
        return Err(format!("the library's {} folder could not be made", folder.display()).into());
    }
    let file_name = format!("{name}.{}.preset.suhina", info.id);
    // The preset publishes whole or not at all (the unpack's publish is the same shape, one
    // shared write, [ADR 0036] › 5, the review): the bytes write beside the target first,
    // then rename into place — a write that fails (or an app that ends mid-write) never
    // truncates the preset the user saved before.
    let target = folder.join(&file_name);
    let staging = folder.join(format!("{file_name}.suhina-new"));
    crate::files::stage_and_rename(&staging, &target, &bytes)
        .map_err(|e| CommandError::new(format!("{}: {e}", target.display())))?;
    Ok(
        json!({ "preset": base.join("Presets").join(info.id.as_ref()).join(&file_name).display().to_string(), "name": name }),
    )
}

/// `device.setParam`: refused on a parameter a device group's macro maps, which follows the macro
/// (docs/spec/device-groups.md › Macros); otherwise [`set_param_free`].
pub(crate) fn set_param(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    crate::macros::refuse_mapped(session, params)?;
    set_param_free(session, params, None)
}

/// Sets a device's parameter as `device.setParam` does, a mapped one too: the path a macro sets
/// the parameters it maps through. A group's `macro.N` sets those parameters in turn.
///
/// `by` is the macro setting the parameter (its group's path and number), `None` for
/// `device.setParam`. An edit that also writes other parameters (a `.sd` device's linked pair, a
/// sampler's tempo cleared by its beats) is refused when one of those is mapped; set by a macro,
/// it sets its own parameter and leaves the mapped ones out, so each mapped parameter keeps
/// following its own mapping.
pub(crate) fn set_param_free(
    session: &mut Session,
    params: &Value,
    by: Option<(&[usize], usize)>,
) -> Result<Value, CommandError> {
    let param = Args::new(params).raw_str("param").ok_or("param must be a parameter id, from device.list")?;
    let mut value = Args::new(params).opt_f64("value")?;
    let normalized = Args::new(params).opt_f64("normalized")?;
    match (value.is_some(), normalized.is_some()) {
        (true, true) => return Err("give value or normalized, not both".into()),
        (false, false) => return Err("give value or normalized".into()),
        _ => {}
    }
    let source_tempo = match (param, value) {
        ("warp", Some(value)) if value > 0. => initial_sampler_tempo(session, params, false)?,
        _ => None,
    };
    if param == "source_bpm" && value == Some(0.) {
        value = Some(initial_sampler_tempo(session, params, true)?.unwrap_or(0.));
    }
    let track = track_or_main_id(&session.project, params)?;
    let path = {
        let channel = device_channel_read(session, params)?;
        device_path(&channel.devices, params, "device")?
    };
    let channel = device_channel(session, params)?;
    if device_at(&channel.devices, &path).is_some_and(|d| is_plugin(&d.kind)) {
        let Some(value) = value else {
            return Err("a plug-in's normalized position is not known; send value from device.pluginParams".into());
        };
        return set_plugin_param(session, params, track, &path, param, value);
    }
    let mapped = crate::macros::mapped_params(&channel.devices, &path);
    let live = LiveDevice::of(&channel.devices, &path);
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let mut edits = Vec::new();
    let (param_index, value) = match &device.kind {
        DeviceKind::Builtin(id) => {
            let info =
                suhina_device_registry::info(id).ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
            let index = info
                .param_index(param)
                .ok_or_else(|| format!("{} has no parameter {param:?}; device.list lists them", info.name))?;
            // The EQ's audition, its level and what it plays are passing state, never stored:
            // device.audition sets them.
            if id == "eq" && matches!(param, "audition" | "auditionLevel" | "auditionKind") {
                return Err("the EQ's audition is not saved: device.audition sets it while a band is held".into());
            }
            let spec = info.params.get(index).ok_or("the parameter is missing")?;
            let value = match value {
                Some(value) => spec.clamp(value),
                None => spec.from_normalized(normalized.unwrap_or(0.)),
            };
            (index, value)
        }
        DeviceKind::Sd => {
            let bytes = device.state.as_deref().ok_or("the .sd graph is missing")?;
            let text = std::str::from_utf8(bytes).map_err(|_| "the .sd graph is invalid UTF-8")?;
            let graph = suhina_device_sdk::DeviceGraph::from_sd(text).map_err(|e| e.to_string())?;
            let (index, parameter) = graph
                .parameters
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == param)
                .ok_or_else(|| format!("{} has no parameter {param:?}", graph.name))?;
            let value = match value {
                Some(value) => parameter.clamp(value),
                None => sd_from_normalized(parameter, normalized.unwrap_or(0.)),
            };
            edits = graph
                .parameter_edits(param, value, |id| {
                    device.params.iter().find(|p| p.id == id).map_or_else(
                        || graph.parameters.iter().find(|p| p.id == id).map_or(0.0, |p| p.default),
                        |p| p.value,
                    )
                })
                .into_iter()
                .filter_map(|(i, value)| graph.parameters.get(i).map(|p| (i, p.id.clone(), value)))
                .collect();
            (index, value)
        }
        DeviceKind::Group(_) => {
            let index = suhina_engine::group_param_index(param).ok_or_else(|| {
                format!("a device group has no parameter {param:?}; it has mix, gain and macro.1 to macro.8")
            })?;
            let &(_, min, max, _) = suhina_engine::GROUP_PARAMS.get(index).ok_or("the parameter is missing")?;
            let value = match value {
                Some(value) => value.clamp(min, max),
                None => min + normalized.unwrap_or(0.).clamp(0., 1.) * (max - min),
            };
            (index, value)
        }
        _ => return Err("this device has no parameters Suhina can set (it is from another program)".into()),
    };
    if edits.is_empty() {
        edits.push((param_index, param.to_string(), value));
    }
    // Leaving legacy Playback=Slices through the visible Sample button is one edit.
    // Loading an old project does not run this command, so its sound stays unchanged.
    if matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
        && param == "mode"
        && value == 0.
        && device.params.iter().any(|p| p.id == "playback" && p.value == 3.)
        && let Some(index) = suhina_device_sdk::sample_instrument::INFO.param_index("playback")
    {
        edits.push((index, "playback".into(), 0.));
    }
    if matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
        && let Some(value) = source_tempo.or((param == "warp_beats").then_some(0.))
        && let Some(index) = suhina_device_sdk::sample_instrument::INFO.param_index("source_bpm")
    {
        edits.push((index, "source_bpm".into(), value));
    }
    if param == "warp_beats"
        && matches!(&device.kind, DeviceKind::Builtin(id) if id == "sampler")
        && device.params.iter().any(|p| p.id == "warp_tempo")
        && let Some(index) = suhina_device_sdk::sample_instrument::INFO.param_index("warp_tempo")
    {
        edits.push((index, "warp_tempo".into(), 0.));
    }
    // Every other parameter the edit writes must be free. Set by hand, an edit that would also
    // write a mapped one is refused; set by a macro, it leaves each mapped one to its own mapping
    // (the same macro's too, whose value for it comes from that mapping's range).
    let mut refused = None;
    let mut left_out = Vec::new();
    edits.retain(|(index, id, _)| {
        let Some(m) = (id != param).then(|| crate::macros::find_mapped(&mapped, id, false)).flatten() else {
            return true;
        };
        left_out.push((*index, id.clone()));
        if by.is_none() && refused.is_none() {
            refused = Some(format!(
                "setting {param} also sets {id}, which follows macro {} ({:?}) of the device group {:?} at {}; macro.unmap frees it",
                m.number,
                m.name,
                m.group_name,
                path_value(&m.group)
            ));
        }
        false
    });
    if let Some(refused) = refused {
        return Err(refused.into());
    }
    let mut messages = Vec::new();
    let mut off = false;
    let mut all_live = true;
    for (param_index, id, value) in edits {
        // A project may hold duplicate ids; the reading and engine keep the last, so the edit
        // must reach that one.
        match device.params.iter_mut().rev().find(|p| p.id == id) {
            Some(stored) => stored.value = value,
            None => device.params.push(DeviceParam::new(id.clone(), value)),
        }
        off |= crate::automation::override_lane(&mut device.automation, |l| l.param == id);
        match live.and_then(|live| live.edit(track, param_index, value)) {
            Some(edit) => messages.push(edit),
            None => all_live = false,
        }
    }
    // A mapped parameter left out of the edit is still written inside a running device: the
    // sampler clears its source tempo itself when its beats change. Its stored value goes after
    // the edit, so the device a playing engine runs keeps the value its mapping gave it, as the
    // project does. A new graph sets every value in order and needs nothing more.
    for (param_index, id) in left_out {
        let stored = device.params.iter().rev().find(|p| p.id == id).map(|p| p.value);
        let value = stored.or_else(|| match &device.kind {
            DeviceKind::Builtin(kind) => {
                suhina_device_registry::info(kind).and_then(|info| info.params.get(param_index)).map(|p| p.default)
            }
            _ => None,
        });
        if let Some(value) = value {
            match live.and_then(|live| live.edit(track, param_index, value)) {
                Some(edit) => messages.push(edit),
                None => all_live = false,
            }
        }
    }
    // A playing engine takes this as messages, without a new graph, a device inside a group too
    // (through its group's number, `MIXER_NESTED`), so a band moved while it is heard alone stays
    // heard alone; one that turned a lane off needs the new graph, which holds the values too.
    // An EQ band's mode, slot or type can make it Spectral or stop it being so, which changes the
    // EQ's delay: the engine reads a delay when it builds, so these take a new graph.
    // So do its spectral way and resolution, which set the delay too. The Bus Compressor's
    // oversampling adds or removes its 31 frames of latency in the same way.
    let delay_may_change = (matches!(&device.kind, DeviceKind::Builtin(id) if id == "eq")
        && (["Mode", "InUse", "Type"].iter().any(|field| param.ends_with(field))
            || matches!(param, "spectralWay" | "spectralResolution")))
        || (matches!(&device.kind, DeviceKind::Builtin(id) if id == "bus-compressor") && param == "oversample");
    let applies_macro =
        matches!(&device.kind, DeviceKind::Group(_)).then(|| crate::macros::macro_number(param)).flatten();
    let live = !off && !delay_may_change && all_live;
    if live {
        session.sync.param_edits = messages;
    }
    // A macro sets the parameters it maps; a playing engine takes them as messages with the
    // macro's own when every one of them can be, else they all come in one new graph.
    if let Some(number) = applies_macro {
        let own = std::mem::take(&mut session.sync.param_edits);
        let mapped = crate::macros::apply(session, params, &path, number, value)?;
        session.sync.param_edits = match mapped {
            Some(mapped) if live => own.into_iter().chain(mapped).collect(),
            _ => Vec::new(),
        };
    }
    Ok(with_override(json!({ "device": path_value(&path), "param": param, "value": value }), off))
}

/// The most parameters one `device.setParams` call sets.
const MOST_PARAMS: usize = 512;

/// `device.setParams`: several parameters of one device, each set as `device.setParam` sets it,
/// in one call: one undo step, and one check of the project instead of one per value, so a drag
/// that moves several values each frame (a group of an EQ's bands, a band drawn in) stays light.
/// A playing engine takes the values as messages when every one of them could be; when any needs
/// a new graph (an EQ band's mode, a lane turned off, a device in a group), one graph holds them
/// all.
pub(crate) fn set_params(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let ids = Args::new(params).texts("ids", MOST_PARAMS)?;
    let values = Args::new(params).numbers("values", MOST_PARAMS)?;
    if ids.is_empty() || ids.len() != values.len() {
        return Err("ids and values must be lists of the same length, with at least one id".into());
    }
    let mut one = params.as_object().cloned().ok_or("the parameters must be an object")?;
    one.remove("ids");
    one.remove("values");
    let mut messages = Vec::new();
    let mut new_graph = false;
    let mut set = Vec::with_capacity(ids.len());
    for (id, value) in ids.into_iter().zip(values) {
        one.insert("param".into(), json!(id));
        one.insert("value".into(), json!(value));
        session.sync.param_edits.clear();
        set.push(set_param(session, &Value::Object(one.clone()))?);
        let sent = std::mem::take(&mut session.sync.param_edits);
        new_graph |= sent.is_empty();
        messages.extend(sent);
    }
    session.sync.param_edits = if new_graph { Vec::new() } else { messages };
    Ok(json!({ "params": set }))
}

const PARAMETER_MAPS_FOLDER: &str = "Parameter Maps";
const PARAMETER_MAPS_VERSION: u64 = 1;
const MAX_PARAMETER_MAPS_BYTES: usize = 512 * 1024;

fn parameter_maps_path(base: &Path, id: &str) -> PathBuf {
    base.join(PARAMETER_MAPS_FOLDER).join(format!("{id}.json"))
}

/// Reads a device's named parameter-map configurations from its JSON bytes. `None` when they
/// are not a valid version-1 parameter-map file for this device: more than 32 maps, invalid or
/// duplicate names, or parameter lists with unknown or repeated ids are refused whole so a save
/// never overwrites entries the reader would drop.
fn parse_parameter_maps_file(bytes: &[u8], id: &str, candidates: &[String]) -> Option<Vec<(String, Vec<String>)>> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    if value.get("version")?.as_u64()? != PARAMETER_MAPS_VERSION || value.get("device")?.as_str()? != id {
        return None;
    }
    let maps = value.get("maps")?.as_array()?;
    if maps.len() > suhina_model::MAX_PARAMETER_MAP_CONFIGS {
        return None;
    }
    let mut configs: Vec<(String, Vec<String>)> = Vec::with_capacity(maps.len());
    for map in maps {
        let name = map.get("name").and_then(Value::as_str)?;
        suhina_model::validate_parameter_map_name(name).ok()?;
        if configs.iter().any(|(saved, _)| saved == name) {
            return None;
        }
        let parameters = map.get("parameters").and_then(Value::as_array)?;
        let ids = parameters
            .iter()
            .map(|parameter| parameter.as_str().map(str::to_owned))
            .collect::<Option<Vec<String>>>()?;
        let mapped = suhina_device_registry::mapped_dials(candidates, &ids);
        if mapped.len() != ids.len() {
            return None;
        }
        configs.push((name.to_owned(), mapped));
    }
    Some(configs)
}

/// Reads a device's named parameter-map configurations from its JSON file. `None` when the file
/// is missing or not a valid version-1 parameter-map file for this device.
fn read_parameter_maps_file(path: &Path, id: &str, candidates: &[String]) -> Option<Vec<(String, Vec<String>)>> {
    let bytes = suhina_fs::read_plain(path, MAX_PARAMETER_MAPS_BYTES).ok()?;
    parse_parameter_maps_file(&bytes, id, candidates)
}

fn parameter_maps_contents(id: &str, configs: &[(String, Vec<String>)]) -> Result<Vec<u8>, CommandError> {
    let maps: Vec<Value> =
        configs.iter().map(|(name, parameters)| json!({ "name": name, "parameters": parameters })).collect();
    let mut text = serde_json::to_string_pretty(&json!({
        "version": PARAMETER_MAPS_VERSION,
        "device": id,
        "maps": maps,
    }))
    .map_err(|e| CommandError::new(e.to_string()))?;
    text.push('\n');
    Ok(text.into_bytes())
}

fn load_parameter_maps_from_disk(base: &Path, device: &mut Device) {
    let DeviceKind::Builtin(id) = &device.kind else { return };
    if !suhina_device_registry::parameter_map_supported(id) {
        return;
    }
    let id = id.clone();
    let candidates = suhina_device_registry::dial_candidates(&id);
    let path = parameter_maps_path(base, &id);
    let Some(disk) = read_parameter_maps_file(&path, &id, &candidates) else { return };
    // Library configurations win on same-name conflicts; keep configurations the project
    // carries that the library lacks, without exceeding the device's bounded list.
    let mut configs = disk;
    for (saved_name, ids) in device.parameter_map_state().map(|state| state.configs).unwrap_or_default() {
        if !configs.iter().any(|(name, _)| *name == saved_name) {
            configs.push((saved_name, ids));
        }
    }
    if configs.len() > suhina_model::MAX_PARAMETER_MAP_CONFIGS {
        return;
    }
    let _ = device.replace_parameter_map_configs(configs, &candidates);
}

/// Loads every device's named custom-dial map configurations from the library's JSON files,
/// replacing the named configuration list while keeping each device's current map.
pub(crate) fn sync_parameter_maps(session: &mut Session) {
    let Some(base) = session.library_base().map(Path::to_path_buf) else { return };
    for channel in &mut session.project.channels {
        suhina_model::visit_devices_mut(&mut channel.devices, &mut |device| {
            load_parameter_maps_from_disk(&base, device)
        });
    }
}

/// `device.setParameterMap`: replaces a built-in device's controller-dial map with the enabled
/// parameter ids in `parameters`, in that order. A parameter left out is disabled; ids are
/// validated against that device's dial candidates and duplicates are refused.
pub(crate) fn set_parameter_map(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let requested = Args::new(params).texts("parameters", suhina_model::MAX_PARAMETER_MAP)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let DeviceKind::Builtin(id) = &device.kind else { return Err("this device has no parameter map".into()) };
    let id = id.clone();
    if !suhina_device_registry::parameter_map_supported(&id) {
        return Err(format!("{} has no parameter map yet", device.name).into());
    }
    let candidates = suhina_device_registry::dial_candidates(&id);
    let mut mapped: Vec<String> = Vec::with_capacity(requested.len());
    for parameter in requested {
        if !candidates.iter().any(|candidate| candidate == parameter) {
            return Err(format!("{parameter:?} is not a controller dial of {}", device.name).into());
        }
        if mapped.iter().any(|seen| seen == parameter) {
            return Err(format!("{parameter:?} appears twice in the parameter map").into());
        }
        mapped.push(parameter.to_owned());
    }
    device.set_parameter_map(&mapped)?;
    let dials = suhina_device_registry::mapped_dials(&candidates, &mapped);
    Ok(json!({ "device": path_value(&path), "parameters": mapped, "dials": dials }))
}

/// `device.saveParameterMap`: saves the device's current controller-dial map (or the default panel
/// order when it has not been mapped yet) under `name`, overwriting any saved configuration with
/// that name, and makes that named configuration active.
pub(crate) fn save_parameter_map_config(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).text("name")?;
    if name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("custom") {
        return Err("Default and Custom are reserved parameter map configuration names".into());
    }
    if name.len() > suhina_model::MAX_PARAMETER_MAP_NAME_BYTES {
        return Err("a parameter map configuration name is at most 64 bytes".into());
    }
    suhina_model::validate_parameter_map_name(name)?;
    let base = session.library_base().ok_or("the library's folder is not set")?.to_path_buf();
    let (path_on_disk, device_path, current, dials, before, after) = {
        let channel = device_channel(session, params)?;
        let path = device_path(&channel.devices, params, "device")?;
        let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
        let DeviceKind::Builtin(id) = &device.kind else { return Err("this device has no parameter map".into()) };
        let id = id.clone();
        if !suhina_device_registry::parameter_map_supported(&id) {
            return Err(format!("{} has no parameter map yet", device.name).into());
        }
        let candidates = suhina_device_registry::dial_candidates(&id);
        let current = device.parameter_map_state().map_or_else(|| candidates.clone(), |state| state.current);
        let path_on_disk = parameter_maps_path(&base, &id);
        let before = match suhina_fs::read_plain(&path_on_disk, MAX_PARAMETER_MAPS_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(suhina_fs::ReadError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.message(&path_on_disk, MAX_PARAMETER_MAPS_BYTES).into()),
        };
        let disk = match before.as_deref() {
            None => Vec::new(),
            Some(bytes) => parse_parameter_maps_file(bytes, &id, &candidates).ok_or_else(|| {
                format!("{} is not a readable parameter map file for this device", path_on_disk.display())
            })?,
        };
        // Start from the library file so its configurations win same-name conflicts, then keep
        // configurations only the project carries; never silently drop one to fit the limit.
        let mut configs = disk;
        for (saved_name, ids) in device.parameter_map_state().map(|state| state.configs).unwrap_or_default() {
            if !configs.iter().any(|(name, _)| *name == saved_name) {
                configs.push((saved_name, ids));
            }
        }
        if configs.len() > suhina_model::MAX_PARAMETER_MAP_CONFIGS {
            return Err(format!(
                "merging the project's and {} would hold more than 32 parameter map configurations",
                path_on_disk.display()
            )
            .into());
        }
        if let Some((_, saved)) = configs.iter_mut().find(|(saved, _)| *saved == name) {
            saved.clone_from(&current);
        } else {
            if configs.len() >= suhina_model::MAX_PARAMETER_MAP_CONFIGS {
                return Err(format!("{} holds 32 parameter map configurations already", path_on_disk.display()).into());
            }
            configs.push((name.to_owned(), current.clone()));
        }
        // Validate the merged file as the reader will see it before changing the project or
        // writing the library: a project-only configuration can carry an unknown dial id or the
        // merged JSON can exceed the file limit.
        for (saved_name, ids) in &configs {
            if let Some(unknown) = ids.iter().find(|parameter| !candidates.contains(parameter)) {
                return Err(format!(
                    "the configurations merged into {} would save {unknown:?} from {saved_name:?}, which is not a controller dial of this device",
                    path_on_disk.display()
                )
                .into());
            }
        }
        let after = parameter_maps_contents(&id, &configs)?;
        if after.len() > MAX_PARAMETER_MAPS_BYTES {
            return Err(format!(
                "the merged parameter map file for {} would be {} bytes, larger than the {} byte limit",
                path_on_disk.display(),
                after.len(),
                MAX_PARAMETER_MAPS_BYTES
            )
            .into());
        }
        if parse_parameter_maps_file(&after, &id, &candidates).is_none() {
            return Err(format!(
                "the configurations merged into {} cannot be read back; the library file was left unchanged",
                path_on_disk.display()
            )
            .into());
        }
        device.replace_parameter_map_configs(configs, &candidates)?;
        device.save_parameter_map_config(name, &current)?;
        let dials = suhina_device_registry::mapped_dials(&candidates, &current);
        (path_on_disk, path_value(&path), current, dials, before, after)
    };
    session.stage_disk_change(crate::history::DiskChange { path: path_on_disk.clone(), before, after });
    Ok(json!({
        "device": device_path,
        "name": name,
        "parameters": current,
        "dials": dials,
        "file": path_on_disk.display().to_string(),
    }))
}

/// `device.deleteParameterMap`: deletes a saved controller-dial map configuration from the device
/// and its library file, keeping the current map as Custom when the deleted configuration was
/// active. Project-only configurations are removed from the device without creating a library
/// file; a library file holding only project entries is kept as a readable empty map list.
pub(crate) fn delete_parameter_map_config(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).text("name")?;
    if name.eq_ignore_ascii_case("default") || name.eq_ignore_ascii_case("custom") {
        return Err("Default and Custom are reserved parameter map configuration names".into());
    }
    if name.len() > suhina_model::MAX_PARAMETER_MAP_NAME_BYTES {
        return Err("a parameter map configuration name is at most 64 bytes".into());
    }
    suhina_model::validate_parameter_map_name(name)?;
    let base = session.library_base().ok_or("the library's folder is not set")?.to_path_buf();
    let (path_on_disk, device_path, current, dials, active, disk_change) = {
        let channel = device_channel(session, params)?;
        let path = device_path(&channel.devices, params, "device")?;
        let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
        let DeviceKind::Builtin(id) = &device.kind else { return Err("this device has no parameter map".into()) };
        let id = id.clone();
        if !suhina_device_registry::parameter_map_supported(&id) {
            return Err(format!("{} has no parameter map yet", device.name).into());
        }
        let candidates = suhina_device_registry::dial_candidates(&id);
        let has_config =
            device.parameter_map_state().is_some_and(|state| state.configs.iter().any(|(saved, _)| saved == name));
        if !has_config {
            return Err(format!("no saved parameter map configuration is named {name:?}").into());
        }
        let path_on_disk = parameter_maps_path(&base, &id);
        let before = match suhina_fs::read_plain(&path_on_disk, MAX_PARAMETER_MAPS_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(suhina_fs::ReadError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.message(&path_on_disk, MAX_PARAMETER_MAPS_BYTES).into()),
        };
        let mut disk_change = None;
        if let Some(bytes) = &before {
            let mut configs = parse_parameter_maps_file(bytes, &id, &candidates).ok_or_else(|| {
                format!("{} is not a readable parameter map file for this device", path_on_disk.display())
            })?;
            let before_len = configs.len();
            configs.retain(|(saved, _)| saved != name);
            if configs.len() != before_len {
                let after = parameter_maps_contents(&id, &configs)?;
                if after.len() > MAX_PARAMETER_MAPS_BYTES {
                    return Err(format!(
                        "the remaining parameter map configurations for {} would be {} bytes, larger than the {} byte limit",
                        path_on_disk.display(),
                        after.len(),
                        MAX_PARAMETER_MAPS_BYTES
                    )
                    .into());
                }
                if parse_parameter_maps_file(&after, &id, &candidates).is_none() {
                    return Err(format!(
                        "the remaining configurations for {} cannot be read back; the library file was left unchanged",
                        path_on_disk.display()
                    )
                    .into());
                }
                disk_change = Some((bytes.clone(), after));
            }
        }
        device.delete_parameter_map_config(name, &candidates)?;
        let state = device.parameter_map_state();
        let current = state.as_ref().map_or_else(|| candidates.clone(), |state| state.current.clone());
        let active = state.and_then(|state| state.active);
        let dials = suhina_device_registry::mapped_dials(&candidates, &current);
        (path_on_disk, path_value(&path), current, dials, active, disk_change)
    };
    if let Some((before, after)) = disk_change {
        session.stage_disk_change(crate::history::DiskChange {
            path: path_on_disk.clone(),
            before: Some(before),
            after,
        });
    }
    let mut result = json!({
        "device": device_path,
        "name": name,
        "deleted": true,
        "parameters": current,
        "dials": dials,
        "file": path_on_disk.display().to_string(),
    });
    if let Some(active) = active {
        result["parameter_map_active"] = json!(active);
    }
    Ok(result)
}

/// `device.selectParameterMap`: chooses a saved controller-dial configuration, or restores the
/// default panel order when `name` is omitted. Saved configurations stay saved.
pub(crate) fn select_parameter_map_config(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).opt_text("name")?;
    let base = session.library_base().map(Path::to_path_buf);
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let DeviceKind::Builtin(id) = &device.kind else { return Err("this device has no parameter map".into()) };
    let id = id.clone();
    if !suhina_device_registry::parameter_map_supported(&id) {
        return Err(format!("{} has no parameter map yet", device.name).into());
    }
    let candidates = suhina_device_registry::dial_candidates(&id);
    if let Some(base) = &base {
        // Refresh only the selected device from the library; unrelated frozen devices must not
        // change and reject this edit.
        load_parameter_maps_from_disk(base, device);
    }
    device.activate_parameter_map_config(name, &candidates)?;
    let state = device.parameter_map_state();
    let current = state.as_ref().map_or_else(|| candidates.clone(), |state| state.current.clone());
    let dials = suhina_device_registry::mapped_dials(&candidates, &current);
    let mut result = json!({
        "device": path_value(&path),
        "parameters": current,
        "dials": dials,
    });
    if let Some(active) = state.and_then(|state| state.active) {
        result["parameter_map_active"] = json!(active);
    }
    Ok(result)
}

/// Where a playing engine takes a device's parameter as a message: by its index on the chain's top
/// level, or inside a group through the group's number, its branch and its index there
/// (`MIXER_NESTED`). `None` for a path that names no device.
#[derive(Clone, Copy)]
enum LiveDevice {
    Top(usize),
    Nested { group: usize, branch: usize, index: usize },
}

impl LiveDevice {
    fn of(devices: &[suhina_model::Device], path: &[usize]) -> Option<Self> {
        match path {
            [index] => Some(Self::Top(*index)),
            [group @ .., branch, index] => suhina_engine::group_number(devices, group).map(|group| Self::Nested {
                group,
                branch: *branch,
                index: *index,
            }),
            [] => None,
        }
    }

    /// The message that sets parameter `param` of this device on `track` to `value`; `None` for a
    /// nested one whose numbers do not fit a `MIXER_NESTED` message's fields (a plug-in's
    /// parameter id past 16 bits, say), which then takes a new graph.
    fn edit(self, track: suhina_model::TrackId, param: usize, value: f64) -> Option<ParamEdit> {
        Some(match self {
            Self::Top(device) => ParamEdit { track, device, param, value, key: 0 },
            Self::Nested { group, branch, index }
                if group >= 1 << 20 || branch >= 1 << 12 || index >= 1 << 12 || param >= 1 << 16 =>
            {
                return None;
            }
            Self::Nested { group, branch, index } => ParamEdit {
                track,
                device: suhina_engine::MIXER_NESTED,
                param: suhina_engine::nested_param(group, branch, index, param),
                value,
                key: 0,
            },
        })
    }
}

/// `device.audition`: an EQ's band heard alone, or the whole EQ again with band 0. The value goes
/// to the playing engine only, as the EQ's `audition` parameter: the project never holds it, so
/// nothing is saved or undone, and a new graph plays the whole EQ (docs/spec/eq.md › Audition).
pub(crate) fn audition(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let band = Args::new(params).f64("band")?;
    if !(0.0..=24.0).contains(&band) || band.fract() != 0.0 {
        return Err("band must be a whole number from 0 to 24".into());
    }
    // The level the band plays at, when given: dB, held to the EQ's range.
    let level = match params.get("level") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().filter(|v| v.is_finite()).ok_or("level must be a number of dB")?),
    };
    // What it plays, when given: its range, what its detector hears, or what it removes.
    let listen = match params.get("listen") {
        None | Some(Value::Null) => None,
        Some(value) => Some(match value.as_str() {
            Some("range") => 0.0,
            Some("detector") => 1.0,
            Some("delta") => 2.0,
            _ => return Err("listen must be range, detector or delta".into()),
        }),
    };
    // Like every transport command, it is for a playing engine.
    session.player_mut()?;
    let track = track_or_main_id(&session.project, params)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    if device.kind != DeviceKind::Builtin("eq".into()) {
        return Err("only an EQ has bands to audition".into());
    }
    let info = suhina_device_registry::info("eq").ok_or("the EQ is missing")?;
    let audition = info.param_index("audition").ok_or("the EQ has no audition")?;
    let audition_level = info.param_index("auditionLevel").ok_or("the EQ has no audition level")?;
    let audition_kind = info.param_index("auditionKind").ok_or("the EQ has no audition kind")?;
    // An EQ on the chain's top level by its index; one inside a group through its group's number,
    // its branch and its index there (`MIXER_NESTED`).
    let edit = |param: usize, value: f64| -> Result<ParamEdit, CommandError> {
        Ok(match path.as_slice() {
            [index] => ParamEdit { track, device: *index, param, value, key: 0 },
            [group @ .., branch, index] => {
                let number = suhina_engine::group_number(&channel.devices, group).ok_or("the EQ's group is missing")?;
                ParamEdit {
                    track,
                    device: suhina_engine::MIXER_NESTED,
                    param: suhina_engine::nested_param(number, *branch, *index, param),
                    value,
                    key: 0,
                }
            }
            [] => return Err("the device is missing".into()),
        })
    };
    let level = level.map(|level| info.params.get(audition_level).map_or(level, |spec| spec.clamp(level)));
    let level_edit = level.map(|level| edit(audition_level, level)).transpose()?;
    let kind_edit = listen.map(|kind| edit(audition_kind, kind)).transpose()?;
    let band_edit = edit(audition, band)?;
    let player = session.player_mut()?;
    if let Some(level_edit) = level_edit {
        player.set_device_param(level_edit)?;
    }
    if let Some(kind_edit) = kind_edit {
        player.set_device_param(kind_edit)?;
    }
    player.set_device_param(band_edit)?;
    let listen = params.get("listen").cloned().unwrap_or(Value::Null);
    Ok(json!({ "device": path_value(&path), "band": band, "level": level, "listen": listen }))
}

/// The commands whose every call changes only the parameter values and automation lanes of the
/// one device it names ([`values_of`]): a call that joins the gesture its drag opened takes the
/// light path of `Session::run`, which keeps that device's values instead of the whole project.
pub const VALUE_EDITS: [&str; 2] = ["device.setParam", "device.setParams"];

/// What a [`VALUE_EDITS`] call may change: the named device's parameter values and its
/// automation lanes, and for a group macro the parameter values and automation lanes of the
/// devices its mappings touch, by path.
#[derive(Debug, PartialEq)]
pub(crate) struct DeviceValues {
    params: Vec<DeviceParam>,
    lanes: Vec<AutomationLane>,
    inside: Vec<(Vec<usize>, Vec<DeviceParam>, Vec<AutomationLane>)>,
}

/// The parameter values and automation lanes of the device `params` names, and of the devices
/// inside it that a group macro it sets can change.
pub(crate) fn values_of(session: &mut Session, params: &Value) -> Result<DeviceValues, CommandError> {
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    // Only a group macro can change parameters of the devices inside it; a group's own Mix,
    // Gain or other parameter needs only its own values kept. A macro edit touches just the
    // devices its mappings reach, not the whole group: keeping those keeps a drag's later calls
    // light on a large group.
    let mut numbers = Vec::new();
    if matches!(device.kind, DeviceKind::Group(_)) {
        if let Some(number) = Args::new(params).raw_str("param").and_then(crate::macros::macro_number) {
            numbers.push(number);
        }
        if let Some(ids) = Args::new(params).value("ids").and_then(Value::as_array) {
            for number in ids.iter().filter_map(Value::as_str).filter_map(crate::macros::macro_number) {
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
            }
        }
    }
    let inside = if numbers.is_empty() {
        Vec::new()
    } else {
        crate::macros::touched_paths(&channel.devices, &path, &numbers)
            .into_iter()
            .filter_map(|at| {
                let device = device_at(&channel.devices, &at)?;
                Some((at, device.params.clone(), device.automation.clone()))
            })
            .collect()
    };
    Ok(DeviceValues { params: device.params.clone(), lanes: device.automation.clone(), inside })
}

/// Puts back what [`values_of`] kept, after a call that failed part of the way.
pub(crate) fn restore_values(session: &mut Session, params: &Value, kept: DeviceValues) {
    let Ok(channel) = device_channel(session, params) else { return };
    let Ok(path) = device_path(&channel.devices, params, "device") else { return };
    if let Some(device) = device_at_mut(&mut channel.devices, &path) {
        device.params = kept.params;
        device.automation = kept.lanes;
    }
    for (at, params, lanes) in kept.inside {
        if let Some(device) = device_at_mut(&mut channel.devices, &at) {
            device.params = params;
            device.automation = lanes;
        }
    }
}

/// `device.randomize`: new values for a device with a randomizer, as one edit.
pub(crate) fn randomize(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let seed = match params.get("seed") {
        None => None,
        Some(v) => Some(
            v.as_u64().and_then(|s| u32::try_from(s).ok()).ok_or("seed must be a whole number from 0 to 4294967295")?,
        ),
    };
    let amount = match params.get("amount") {
        None => None,
        Some(v) => Some(v.as_f64().filter(|a| (0.0..=1.0).contains(a)).ok_or("amount must be a number from 0 to 1")?),
    };
    let track = track_or_main_id(&session.project, params)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let live = LiveDevice::of(&channel.devices, &path);
    // A parameter a macro maps follows the macro alone: the randomizer leaves it as it is.
    let free = |param: &str| crate::macros::mapped_by(&channel.devices, &path, param).is_none();
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    let DeviceKind::Builtin(id) = &device.kind else { return Err("this device has no randomizer".into()) };
    let id = id.clone();
    let info = suhina_device_registry::info(&id).ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
    let held: Vec<bool> = info.params.iter().map(|p| !free(&p.id)).collect();
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    let values: Vec<f64> = info
        .params
        .iter()
        .map(|p| device.params.iter().find(|stored| stored.id == p.id).map_or(p.default, |stored| stored.value))
        .collect();
    let mut changes = suhina_device_registry::randomize(&id, &values, seed, amount)
        .ok_or_else(|| format!("{} has no randomizer", info.name))?;
    changes.retain(|(param_index, _)| !held.get(*param_index).copied().unwrap_or(false));
    let mut messages = Vec::new();
    let mut off = false;
    let mut all_live = true;
    for (param_index, value) in changes.iter().copied() {
        let Some(spec) = info.params.get(param_index) else { continue };
        match device.params.iter_mut().find(|p| p.id == spec.id) {
            Some(stored) => stored.value = value,
            None => device.params.push(DeviceParam::new(&*spec.id, value)),
        }
        off |= crate::automation::override_lane(&mut device.automation, |l| l.param == spec.id);
        match live.and_then(|live| live.edit(track, param_index, value)) {
            Some(edit) => messages.push(edit),
            None => all_live = false,
        }
    }
    if !off && all_live {
        session.sync.param_edits = messages;
    }
    Ok(with_override(json!({ "device": path_value(&path), "changed": changes.len() }), off))
}

/// Sets parameter `param` (its id) of the plug-in device at `index` on `track`: kept in the
/// project, and heard from the next block of a playing engine.
fn set_plugin_param(
    session: &mut Session,
    params: &Value,
    track: suhina_model::TrackId,
    path: &[usize],
    param: &str,
    value: f64,
) -> Result<Value, CommandError> {
    let id = plugin_param_id(param)?;
    let value = plugin_value(session, track, path, id, value)?;
    let channel = device_channel(session, params)?;
    let live = LiveDevice::of(&channel.devices, path);
    let device = device_at_mut(&mut channel.devices, path).ok_or("the device is missing")?;
    // A project or preset may name one parameter twice; the engine keeps the last, so a set
    // updates that one rather than leaving the audible value behind.
    match device.params.iter_mut().rev().find(|p| param_id(&p.id) == Some(id)) {
        Some(stored) => {
            stored.id = id.to_string();
            stored.value = value;
        }
        None => device.params.push(DeviceParam::new(id.to_string(), value)),
    }
    let off = crate::automation::override_lane(&mut device.automation, |l| param_id(&l.param) == Some(id));
    // A plug-in's parameter goes to the engine by its id.
    let param = usize::try_from(id).map_err(|_| "the parameter id is too large")?;
    // Inside a group, an id past a `MIXER_NESTED` message's 16 bits goes by the plug-in's key
    // (`MIXER_PLUGIN`), so a macro dragging it plays without a new graph on every frame.
    let edit = live.and_then(|live| live.edit(track, param, value)).or_else(|| {
        live?;
        let key = crate::plugin_key_at_path(&session.project, track, path)?;
        Some(ParamEdit { track, device: suhina_engine::MIXER_PLUGIN, param, value, key })
    });
    if !off && let Some(edit) = edit {
        session.sync.param_edits = vec![edit];
    }
    Ok(with_override(json!({ "device": path_value(path), "param": id, "value": value }), off))
}

/// Keeps the project's plug-in parameters in step with the running plug-ins: what the host
/// reported the user moved in a plug-in's editor since the last call becomes the device's value.
/// It is no undo step of its own (the session ran no command for it) and a change since the last
/// save, so asking whether to save on close and the timed backups notice it.
///
/// A move in the editor of a parameter an enabled lane plays turns that lane off ("Off: set by
/// hand"), as a change in the parameter list does (#1205): that is an undo step, and the engine
/// follows at once. A value the lane itself sent, which some plug-ins report back, does not.
pub(crate) fn keep_plugin_params_in_step(session: &mut Session) -> bool {
    let deferred_old = std::mem::take(&mut session.deferred_plugin_edits);
    let fresh = session.plugins.take_param_edits();
    if deferred_old.is_empty() && fresh.is_empty() {
        remember_modulation_sent(session, &[], &[]);
        return false;
    }
    let mut pending: Vec<(u64, u32, f64, bool)> = Vec::with_capacity(deferred_old.len() + fresh.len());
    pending.extend(deferred_old.into_iter().map(|(key, id, value)| (key, id, value, true)));
    pending.extend(fresh.into_iter().map(|(key, id, value)| (key, id, value, false)));
    let at = session.player().map(|p| {
        let monitor = p.monitor();
        (monitor.running(), monitor.beat())
    });
    // How each parameter plays its lane: a switch or a list of choices holds each value, and so
    // do the echoes of it; a knob listed with steps echoes the step the plug-in rounded to.
    let stepped: Vec<(u64, u32, Echo)> =
        pending.iter().filter_map(|(key, id, _, _)| Some((*key, *id, session.plugins.echo(*key, *id)?))).collect();
    // The same host feedback loop can echo an LFO's effective value. Ignore reports that match
    // the monitor's live effective value for a mapped parameter, so a mapped knob's base value is
    // not overwritten by the modulation the engine itself sent while the user drags it. A report
    // read while the audio thread rewrites the table is kept for a later frame instead of being
    // misclassified as a manual edit.
    let devices = suhina_engine::plugin_devices(session.project());
    remember_modulation_sent(session, &pending, &devices);
    let (edits, deferred, manual) = {
        let project = session.project();
        let monitor = session.player().map(|p| p.meter_monitor());
        let remembered = &session.modulation_sent;
        let mut ready = Vec::with_capacity(pending.len());
        let mut deferred: Vec<(u64, u32, f64)> = Vec::new();
        let mut manual: Vec<(u64, u32)> = Vec::new();
        for (key, id, value, _was_deferred) in pending {
            let status = plugin_modulation_echo(
                project,
                &devices,
                monitor,
                remembered,
                (key, id, value),
                echo_of(&stepped, key, id),
            );
            match status {
                Some(true) => {}
                Some(false) => {
                    deferred.retain(|(k, i, _)| !(*k == key && *i == id));
                    ready.push((key, id, value));
                    manual.push((key, id));
                }
                None => {
                    if let Some(existing) = deferred.iter_mut().find(|(k, i, _)| *k == key && *i == id) {
                        existing.2 = value;
                    } else {
                        if deferred.len() >= MAX_DEFERRED_PLUGIN_EDITS {
                            deferred.remove(0);
                        }
                        deferred.push((key, id, value));
                    }
                }
            }
        }
        (ready, deferred, manual)
    };
    if !manual.is_empty() {
        session.modulation_sent.retain(|entry| !manual.iter().any(|&(key, id)| entry.key == key && entry.id == id));
    }
    // A manual move in the editor may be a preset whose values the last listing predates;
    // modulation echoes and ordinary automation-lane echoes stay ignored and do not invalidate
    // the cached listing.
    let refresh_keys: Vec<u64> = edits
        .iter()
        .filter_map(|&(key, id, value)| {
            let device = plugin_device(&session.project, &devices, key)?;
            if au3_editor_reports_by_hand(device) && stored_param_value(device, id) == Some(value) {
                return None;
            }
            let echo = !au3_editor_reports_by_hand(device)
                && playing_lane(device, id).is_some_and(|lane| lane_sent(lane, value, at, echo_of(&stepped, key, id)));
            (!echo).then_some(key)
        })
        .collect();
    for key in refresh_keys {
        session.plugins.listing_stale(key);
    }
    session.deferred_plugin_edits = deferred;
    if edits.is_empty() {
        return false;
    }
    let before = turns_lanes_off(&session.project, &edits, at, &stepped).then(|| session.project.clone());
    // The parameters moved by hand, for the window to show in their tracks' lanes.
    for touched in touched_by_hand(&session.project, &edits, at, &stepped) {
        if !session.touched.contains(&touched) && session.touched.len() < MAX_TOUCHED {
            session.touched.push(touched);
        }
    }
    // A move of a parameter a macro maps is not kept: the plug-in gets the macro's value back.
    send_macro_restores(session, &edits, &stepped);
    let (changed, off) = take_in_param_edits(&mut session.project, &edits, at, &stepped);
    if changed || off {
        session.history.changes = session.history.changes.wrapping_add(1);
    }
    // A mapped hosted parameter's base lives in the running slot as well as the project: an
    // editor move must reach the slot's base even when no lane went off and no graph is rebuilt.
    let mapped_edits = mapped_plugin_base_edits(&session.project, &edits);
    let mut mapped_sent = mapped_edits.is_empty();
    if !mapped_edits.is_empty()
        && let Some(player) = session.sync.player.as_mut()
    {
        mapped_sent = mapped_edits.iter().all(|&edit| player.set_device_param(edit).is_ok());
    }
    if off {
        if let Some(before) = before {
            session.push_undo(before);
        }
        // The lane is off in the project; the engine stops playing it now, not at the next edit.
        let _ = session.update_player(None);
    } else if !mapped_sent {
        // The message did not fit the engine's queue: a new graph from the updated project
        // carries the same base.
        let _ = session.update_player(None);
    }
    changed || off
}

/// Parameter messages carrying the new base of each edited parameter that is LFO-mapped on a
/// hosted plug-in, so a running `SlotParams` does not keep the old base beside the new project
/// value. Parameters on built-ins or unmapped plug-in parameters already go through their own
/// edit paths or graphs; mapping targets are top-level devices on a track.
fn mapped_plugin_base_edits(project: &Project, edits: &[(u64, u32, f64)]) -> Vec<ParamEdit> {
    let devices = suhina_engine::plugin_devices(project);
    let mut messages = Vec::new();
    for &(key, id, value) in edits {
        let Some(found) = devices.iter().find(|d| d.key == key) else { continue };
        let Some(track) = found.track else { continue };
        let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { continue };
        let Some(device) = device_at(&channel.devices, &found.path) else { continue };
        if !project.modulations.iter().any(|m| m.target == device.id && param_id(&m.param) == Some(id)) {
            continue;
        }
        let Ok(param) = usize::try_from(id) else { continue };
        if let Some(edit) =
            LiveDevice::of(&channel.devices, &found.path).and_then(|live| live.edit(track, param, value))
        {
            messages.push(edit);
        }
    }
    messages
}

/// Most parameters moved in plug-ins' editors kept for the window between two frames.
const MAX_TOUCHED: usize = 64;
/// Most plug-in editor reports held back while the modulation table was being rewritten.
const MAX_DEFERRED_PLUGIN_EDITS: usize = 256;

/// Whether a parameter change a plug-in reports is the user's when its lane's recent values
/// include it: the AUv3 host reports only the unit's editor moves, having already dropped the
/// engine's scheduled values and the unit's own sync, so a value inside the lane's last two
/// beats is still a move by hand there. Other hosts report their own modulation too, and their
/// values are matched against the lane.
fn au3_editor_reports_by_hand(device: &Device) -> bool {
    matches!(device.kind, DeviceKind::Au3 { .. })
}

/// The value the project keeps for parameter `id` of `device`.
fn stored_param_value(device: &Device, id: u32) -> Option<f64> {
    device.params.iter().rev().find(|p| param_id(&p.id) == Some(id)).map(|p| p.value)
}

/// The parameters of `edits` the user moved by hand (not a value a lane sent and the plug-in
/// reported back), by track, the device's place on the track's own chain and the parameter id,
/// for their lanes to show them (#1205). A plug-in inside a device group, or on no track, has
/// no lane of its own and is left out.
pub(crate) fn touched_by_hand(
    project: &Project,
    edits: &[(u64, u32, f64)],
    at: Option<(bool, f64)>,
    stepped: &[(u64, u32, Echo)],
) -> Vec<(suhina_model::TrackId, usize, u32)> {
    let devices = suhina_engine::plugin_devices(project);
    let mut touched = Vec::new();
    for (key, id, value) in edits {
        let Some(found) = devices.iter().find(|d| d.key == *key) else { continue };
        let (Some(track), [index]) = (found.track, found.path.as_slice()) else { continue };
        let Some(device) = plugin_device(project, &devices, *key) else { continue };
        if au3_editor_reports_by_hand(device) && stored_param_value(device, *id) == Some(*value) {
            continue;
        }
        let echo = !au3_editor_reports_by_hand(device)
            && playing_lane(device, *id).is_some_and(|lane| lane_sent(lane, *value, at, echo_of(stepped, *key, *id)));
        if !echo && !touched.contains(&(track, *index, *id)) {
            touched.push((track, *index, *id));
        }
    }
    touched
}

/// How a plug-in parameter plays its lane, for its reports to be matched with what the lane sent
/// ([`crate::rack::Rack::echo`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Echo {
    /// A switch or a list of choices: each value holds until the next point.
    Holds,
    /// A knob listed with steps of this size (#1482): it moves along the line and the plug-in
    /// may report the step it rounded the lane's value to.
    Step(f64),
}

/// How parameter `id` of the plug-in device `key` plays its lane, as `stepped` lists it.
fn echo_of(stepped: &[(u64, u32, Echo)], key: u64, id: u32) -> Option<Echo> {
    stepped.iter().find(|(k, i, _)| *k == key && *i == id).map(|(_, _, echo)| *echo)
}

/// The enabled lane with points that plays plug-in parameter `id` of `device`, if there is one.
fn playing_lane(device: &Device, id: u32) -> Option<&AutomationLane> {
    device.automation.iter().find(|l| param_id(&l.param) == Some(id) && l.enabled && !l.points.is_empty())
}

/// Whether `value` is one the lane sent the plug-in around the playhead `at` (whether the
/// transport runs, and the beat), reported back rather than moved by hand (#1205). Stopped, the
/// lane sends its value at the playhead; running, a report may come a little after the value it
/// echoes, so anything the lane went through in the last two beats counts. A `stepped`
/// parameter's lane holds each value until the next point, as the engine plays it.
fn lane_sent(lane: &AutomationLane, value: f64, at: Option<(bool, f64)>, echo: Option<Echo>) -> bool {
    let Some((running, beat)) = at.filter(|(_, b)| b.is_finite()) else { return false };
    let stepped = echo == Some(Echo::Holds);
    // A knob listed with steps gets the line's value and plays (and may report) a step of it.
    let step = match echo {
        Some(Echo::Step(step)) if step.is_finite() && step > 0.0 => step,
        _ => 0.0,
    };
    let played = |b: f64| lane.value_at(b.max(0.0), stepped, &suhina_model::automation::Plain);
    let near = |a: f64| (a - value).abs() <= 1e-6f64.max(a.abs() * 1e-4).max(step);
    if !running {
        return played(beat).is_some_and(near);
    }
    const STEPS: u32 = 40;
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for step in 0..=STEPS {
        if let Some(v) = played(beat - 2.0 + 2.5 * f64::from(step) / f64::from(STEPS)) {
            low = low.min(v);
            high = high.max(v);
        }
    }
    low <= high && (near(low) || near(high) || (value >= low && value <= high))
}

/// The plug-in device `key` holds in `project`, with the device itself.
fn plugin_device<'a>(project: &'a Project, devices: &[suhina_engine::PluginDevice], key: u64) -> Option<&'a Device> {
    let found = devices.iter().find(|d| d.key == key)?;
    let channel = project.channels.iter().find(|c| c.id == found.channel)?;
    suhina_model::device_at(&channel.devices, &found.path)
}

/// Recent effective values remembered for one hosted plug-in parameter after its mapping is
/// removed, so a report already in flight from the host is not mistaken for a manual edit.
#[derive(Debug, Clone)]
pub(crate) struct SentModulation {
    pub(crate) key: u64,
    pub(crate) id: u32,
    pub(crate) track: suhina_model::TrackId,
    pub(crate) device: suhina_model::DeviceId,
    pub(crate) values: Vec<f64>,
    pub(crate) idle: u32,
}

/// How many recent effective values each parameter remembers, and how many syncs after its live
/// feedback stops a removed mapping's history stays available for a late host report. Keeping the
/// grace short avoids treating an editor drag to an old effective value as an echo indefinitely.
const SENT_MODULATION_VALUES: usize = 16;
const SENT_MODULATION_IDLE: u32 = 2;

fn plugin_device_by_id<'a>(
    project: &'a Project,
    devices: &'a [suhina_engine::PluginDevice],
    target: suhina_model::DeviceId,
) -> Option<(&'a suhina_engine::PluginDevice, &'a Device)> {
    devices.iter().find_map(|found| {
        let channel = project.channels.iter().find(|c| c.id == found.channel)?;
        let device = suhina_model::device_at(&channel.devices, &found.path)?;
        (device.id == target).then_some((found, device))
    })
}

fn mapping_targets(project: &Project, device: suhina_model::DeviceId, id: u32) -> bool {
    project.modulations.iter().any(|m| m.target == device && suhina_engine::param_id(&m.param) == Some(id))
}

fn merge_sent_values(entry: &mut SentModulation, values: impl IntoIterator<Item = f64>) {
    let old = std::mem::take(&mut entry.values);
    let mut merged: Vec<f64> = Vec::with_capacity(SENT_MODULATION_VALUES);
    for value in values.into_iter().chain(old) {
        if !value.is_finite() {
            continue;
        }
        if merged.iter().any(|known| (known - value).abs() <= 1e-9f64.max(value.abs() * 1e-7).max(known.abs() * 1e-7)) {
            continue;
        }
        if merged.len() >= SENT_MODULATION_VALUES {
            break;
        }
        merged.push(value);
    }
    entry.values = merged;
}

fn remember_sent_entry(
    entries: &mut Vec<SentModulation>,
    key: u64,
    id: u32,
    track: suhina_model::TrackId,
    device: suhina_model::DeviceId,
    values: impl IntoIterator<Item = f64>,
) {
    let index = if let Some(index) = entries.iter().position(|entry| entry.key == key && entry.id == id) {
        index
    } else {
        entries.push(SentModulation { key, id, track, device, values: Vec::new(), idle: 0 });
        entries.len() - 1
    };
    let Some(entry) = entries.get_mut(index) else { return };
    entry.track = track;
    entry.device = device;
    entry.idle = 0;
    merge_sent_values(entry, values);
}

/// Keeps the latest effective values sent to active mapped hosted-plug-in parameters, refreshes
/// any removed mapping's history while the old graph still publishes it, and lets that history
/// linger for a brief grace so late host echoes stay recognizable without suppressing manual
/// edits indefinitely.
pub(crate) fn remember_modulation_sent(
    session: &mut Session,
    pending: &[(u64, u32, f64, bool)],
    devices: &[suhina_engine::PluginDevice],
) {
    if session.project.modulations.is_empty() && session.modulation_sent.is_empty() {
        return;
    }
    let Session { project, sync, modulation_sent, .. } = session;
    let monitor = sync.player.as_ref().map(|p| p.meter_monitor());
    for entry in modulation_sent.iter_mut() {
        let mut published = false;
        let mut busy = false;
        if let Some(monitor) = monitor
            && let Ok(param) = usize::try_from(entry.id)
        {
            match monitor.modulation_recent_state(entry.track, entry.device, param) {
                suhina_engine::ModulationRecent::Values { values, count } => {
                    merge_sent_values(entry, values[..count].iter().copied());
                    published = true;
                }
                suhina_engine::ModulationRecent::Busy => busy = true,
                suhina_engine::ModulationRecent::Absent => {}
            }
        }
        if published {
            entry.idle = 0;
        } else if !busy {
            // Publication stopped (for example the LFO source was disabled while the mapping
            // remains): expire the fallback like any inactive history instead of keeping it alive
            // by the mapping's presence alone.
            entry.idle = entry.idle.saturating_add(1);
        }
    }
    if !pending.is_empty() {
        let mut seen: Vec<(u64, u32)> = Vec::new();
        for &(key, id, _, _) in pending {
            if !seen.contains(&(key, id)) {
                seen.push((key, id));
            }
        }
        for (key, id) in seen {
            let Some(found) = devices.iter().find(|d| d.key == key) else { continue };
            let Some(track) = found.track else { continue };
            let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { continue };
            let Some(device) = suhina_model::device_at(&channel.devices, &found.path) else { continue };
            let mapped = mapping_targets(project, device.id, id);
            let known = modulation_sent.iter().any(|entry| entry.key == key && entry.id == id);
            if !mapped && !known {
                continue;
            }
            let Some(monitor) = monitor else { continue };
            let Ok(param) = usize::try_from(id) else { continue };
            match monitor.modulation_recent_state(track, device.id, param) {
                suhina_engine::ModulationRecent::Values { values, count } => {
                    remember_sent_entry(modulation_sent, key, id, track, device.id, values[..count].iter().copied())
                }
                suhina_engine::ModulationRecent::Busy => {
                    if let Some(entry) = modulation_sent.iter_mut().find(|entry| entry.key == key && entry.id == id) {
                        entry.idle = 0;
                    } else if mapped {
                        remember_sent_entry(modulation_sent, key, id, track, device.id, std::iter::empty());
                    }
                }
                suhina_engine::ModulationRecent::Absent => {}
            }
        }
    }
    modulation_sent.retain(|entry| entry.idle <= SENT_MODULATION_IDLE);
}

fn snapshot_mapping_echo(
    entries: &mut Vec<SentModulation>,
    monitor: Option<&suhina_engine::MeterMonitor>,
    project: &Project,
    mapping: &suhina_model::ModulationMapping,
    track_hint: Option<suhina_model::TrackId>,
) {
    let Some(id) = suhina_engine::param_id(&mapping.param) else { return };
    let devices = suhina_engine::plugin_devices(project);
    let Some((found, _device)) = plugin_device_by_id(project, &devices, mapping.target) else { return };
    let Some(track) = found.track.or(track_hint) else { return };
    let Some(monitor) = monitor else { return };
    let Ok(param) = usize::try_from(id) else { return };
    match monitor.modulation_recent_state(track, mapping.target, param) {
        suhina_engine::ModulationRecent::Values { values, count } => {
            remember_sent_entry(entries, found.key, id, track, mapping.target, values[..count].iter().copied())
        }
        suhina_engine::ModulationRecent::Busy => {
            remember_sent_entry(entries, found.key, id, track, mapping.target, std::iter::empty());
        }
        suhina_engine::ModulationRecent::Absent => {}
    }
}

/// Snapshots the recent effective values of a mapping's target before the mapping is removed.
pub(crate) fn remember_mapping_echo(
    session: &mut Session,
    track: suhina_model::TrackId,
    mapping: &suhina_model::ModulationMapping,
) {
    let Session { project, sync, modulation_sent, .. } = session;
    let monitor = sync.player.as_ref().map(|p| p.meter_monitor());
    snapshot_mapping_echo(modulation_sent, monitor, project, mapping, Some(track));
}

fn same_mapping_endpoint(a: &suhina_model::ModulationMapping, b: &suhina_model::ModulationMapping) -> bool {
    a.source == b.source
        && a.target == b.target
        && a.slot == b.slot
        && (a.param == b.param
            || (suhina_engine::param_id(&a.param).is_some()
                && suhina_engine::param_id(&a.param) == suhina_engine::param_id(&b.param)))
}

/// Snapshots the echoes of every mapping `before` had that the session no longer keeps, before
/// the old graph is replaced; covers unmapping, replacing a mapping in a slot, pruning after an
/// edit or undo, and undo/redo.
pub(crate) fn remember_removed_modulations(session: &mut Session, before: &Project) {
    if before.modulations.is_empty() {
        return;
    }
    let Session { project, sync, modulation_sent, .. } = session;
    let removed: Vec<suhina_model::ModulationMapping> = before
        .modulations
        .iter()
        .filter(|old| !project.modulations.iter().any(|new| same_mapping_endpoint(old, new)))
        .cloned()
        .collect();
    if removed.is_empty() {
        return;
    }
    let monitor = sync.player.as_ref().map(|p| p.meter_monitor());
    for mapping in &removed {
        snapshot_mapping_echo(modulation_sent, monitor, before, mapping, None);
    }
}

/// Whether `value` is an effective value the engine sent for a mapped plug-in parameter (now or
/// recently), reported back by its editor rather than moved by hand.
fn plugin_modulation_echo(
    project: &Project,
    devices: &[suhina_engine::PluginDevice],
    monitor: Option<&suhina_engine::MeterMonitor>,
    remembered: &[SentModulation],
    (key, id, value): (u64, u32, f64),
    echo: Option<Echo>,
) -> Option<bool> {
    let Some(found) = devices.iter().find(|d| d.key == key) else { return Some(false) };
    let Some(track) = found.track else { return Some(false) };
    let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { return Some(false) };
    let Some(device) = suhina_model::device_at(&channel.devices, &found.path) else { return Some(false) };
    // An AUv3 editor reports only the unit editor's moves, so its reports are manual moves
    // rather than echoes; do not defer them while the modulation table is being rewritten.
    if au3_editor_reports_by_hand(device) {
        return Some(false);
    }
    let mapped = mapping_targets(project, device.id, id);
    let mut effectives: Vec<f64> = Vec::new();
    if let Some(monitor) = monitor {
        let Ok(param) = usize::try_from(id) else { return Some(false) };
        match monitor.modulation_recent_state(track, device.id, param) {
            suhina_engine::ModulationRecent::Values { values, count } => {
                effectives.extend(values[..count].iter().copied());
            }
            suhina_engine::ModulationRecent::Absent => {}
            suhina_engine::ModulationRecent::Busy => return None,
        }
    }
    // Remembered values cover a report delayed past a graph swap that cleared the feedback table.
    // While the live table publishes the parameter, matching only its recent values keeps old
    // remembered values from suppressing a manual edit during a long mapping.
    if (!mapped || effectives.is_empty())
        && let Some(entry) =
            remembered.iter().find(|entry| entry.key == key && entry.id == id && entry.idle <= SENT_MODULATION_IDLE)
    {
        effectives.extend(entry.values.iter().copied());
    }
    Some(
        effectives
            .iter()
            .any(|&effective| plugin_value_matches_effective(project, devices, key, id, value, effective, echo)),
    )
}

/// Whether `value` reported for plug-in parameter `id` of `key` matches the live modulated
/// `effective` feedback (`monitor` already mapped to the parameter's own unit) within the
/// parameter's rounding step.
#[cfg(test)]
fn plugin_value_is_modulation_echo_any(
    project: &Project,
    devices: &[suhina_engine::PluginDevice],
    key: u64,
    id: u32,
    value: f64,
    effectives: &[f32],
    echo: Option<Echo>,
) -> bool {
    effectives
        .iter()
        .any(|&effective| plugin_value_is_modulation_echo(project, devices, key, id, value, Some(effective), echo))
}

#[cfg(test)]
fn plugin_value_is_modulation_echo(
    project: &Project,
    devices: &[suhina_engine::PluginDevice],
    key: u64,
    id: u32,
    value: f64,
    effective: Option<f32>,
    echo: Option<Echo>,
) -> bool {
    let Some(found) = devices.iter().find(|d| d.key == key) else { return false };
    let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { return false };
    let Some(device) = suhina_model::device_at(&channel.devices, &found.path) else { return false };
    if au3_editor_reports_by_hand(device) {
        return false;
    }
    if !project.modulations.iter().any(|m| m.target == device.id && param_id(&m.param) == Some(id)) {
        return false;
    }
    let Some(effective) = effective.map(f64::from) else { return false };
    plugin_value_matches_effective(project, devices, key, id, value, effective, echo)
}

fn plugin_value_matches_effective(
    project: &Project,
    devices: &[suhina_engine::PluginDevice],
    key: u64,
    id: u32,
    value: f64,
    effective: f64,
    echo: Option<Echo>,
) -> bool {
    let Some(found) = devices.iter().find(|d| d.key == key) else { return false };
    let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { return false };
    let Some(device) = suhina_model::device_at(&channel.devices, &found.path) else { return false };
    if au3_editor_reports_by_hand(device) {
        return false;
    }
    let _ = id;
    let step = match echo {
        Some(Echo::Step(step)) if step.is_finite() && step > 0.0 => step,
        _ => 0.0,
    };
    let scale = effective.abs().max(value.abs());
    let numeric = 1e-6f64.max(scale * f64::from(f32::EPSILON) * 4.0);
    // A host that rounds a stepped value to its nearest step differs from the effective value
    // by at most half a step; a larger tolerance can swallow the adjacent manual value.
    let tolerance = if step > 0.0 { step * 0.5 } else { numeric.max(scale * 1e-4) + 1e-9 };
    (effective - value).abs() <= tolerance
}

/// Whether any of `edits` would turn a lane off ([`take_in_param_edits`]).
fn turns_lanes_off(
    project: &Project,
    edits: &[(u64, u32, f64)],
    at: Option<(bool, f64)>,
    stepped: &[(u64, u32, Echo)],
) -> bool {
    let devices = suhina_engine::plugin_devices(project);
    edits.iter().any(|(key, id, value)| {
        let Some(device) = plugin_device(project, &devices, *key) else { return false };
        if au3_editor_reports_by_hand(device) && stored_param_value(device, *id) == Some(*value) {
            return false;
        }
        let Some(lane) = playing_lane(device, *id) else { return false };
        au3_editor_reports_by_hand(device) || !lane_sent(lane, *value, at, echo_of(stepped, *key, *id))
    })
}

/// Takes the editors' `edits` (device key, parameter id, value) into `project`: each becomes
/// the device's value, and one of a parameter a lane plays turns the lane off unless the lane
/// sent it around the playhead `at` (#1205), holding each value until the next point for the
/// parameters in `stepped` (device key, parameter id). Returns whether a value changed and
/// whether a lane went off.
pub(crate) fn take_in_param_edits(
    project: &mut Project,
    edits: &[(u64, u32, f64)],
    at: Option<(bool, f64)>,
    stepped: &[(u64, u32, Echo)],
) -> (bool, bool) {
    let devices = suhina_engine::plugin_devices(project);
    let mut changed = false;
    let mut off = false;
    for (key, id, value) in edits {
        let Some(device) = devices.iter().find(|d| d.key == *key) else { continue };
        let Some(channel) = project.channels.iter_mut().find(|c| c.id == device.channel) else {
            continue;
        };
        // A parameter a macro maps keeps the macro's value (`macro_restores` sends it back).
        if crate::macros::mapped_by(&channel.devices, &device.path, &id.to_string()).is_some() {
            continue;
        }
        let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &device.path) else { continue };
        let echo = echo_of(stepped, *key, *id);
        let stored = stored_param_value(device, *id);
        let by_hand = !(au3_editor_reports_by_hand(device) && stored == Some(*value))
            && playing_lane(device, *id)
                .is_some_and(|lane| au3_editor_reports_by_hand(device) || !lane_sent(lane, *value, at, echo));
        if by_hand {
            off |= crate::automation::override_lane(&mut device.automation, |l| param_id(&l.param) == Some(*id));
        }
        match device.params.iter_mut().rev().find(|p| param_id(&p.id) == Some(*id)) {
            Some(stored) if stored.value != *value => {
                stored.value = *value;
                changed = true;
            }
            Some(_) => {}
            None => {
                device.params.push(DeviceParam::new(id.to_string(), *value));
                changed = true;
            }
        }
    }
    (changed, off)
}

/// A move of a plug-in parameter a device group's macro maps away from the macro's value
/// (`macro_restores`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MacroRestore {
    /// The track whose chain holds the plug-in.
    pub track: suhina_model::TrackId,
    /// The plug-in.
    pub key: u64,
    /// The parameter.
    pub id: u32,
    /// The value the plug-in reported.
    pub reported: f64,
    /// The macro's value, which the project keeps.
    pub stored: f64,
    /// Whether the macro's value goes back to the plug-in now: not when the plug-in reports the
    /// same value again while the macro's is the same, so a plug-in that keeps a value of its own
    /// is not set every frame.
    pub send: bool,
}

/// The edits of `edits` that moved a parameter a device group's macro maps away from the value
/// the macro gave it (`docs/spec/device-groups.md` › Macros). A switch or a list of choices
/// plays the step it rounds to, so a move in the editor is not one. A stepped knob's value is
/// already rounded to its nearest step when the macro sets it, so a reported neighbour step is
/// a move too; only the floating-point rounding of the stored value is not. `restored` holds the
/// moves sent back before, as (plug-in, parameter, reported value, macro's value): the same move
/// again is kept with `send` false, so the record lasts while the plug-in keeps that value and a
/// new value, a moved macro or a removed mapping ends it.
pub(crate) fn macro_restores(
    project: &Project,
    edits: &[(u64, u32, f64)],
    stepped: &[(u64, u32, Echo)],
    restored: &[(u64, u32, f64, f64)],
) -> Vec<MacroRestore> {
    let devices = suhina_engine::plugin_devices(project);
    let mut restores = Vec::new();
    for (key, id, value) in edits {
        let Some(found) = devices.iter().find(|d| d.key == *key) else { continue };
        let Some(track) = found.track else { continue };
        let Some(channel) = project.channels.iter().find(|c| c.id == found.channel) else { continue };
        if crate::macros::mapped_by(&channel.devices, &found.path, &id.to_string()).is_none() {
            continue;
        }
        let Some(device) = device_at(&channel.devices, &found.path) else { continue };
        let Some(stored) = device.params.iter().rev().find(|p| param_id(&p.id) == Some(*id)).map(|p| p.value) else {
            continue;
        };
        if matches!(echo_of(stepped, *key, *id), Some(Echo::Holds)) {
            continue;
        }
        if (stored - value).abs() <= 1e-6f64.max(stored.abs() * 1e-4) {
            continue;
        }
        let send = !restored.iter().any(|&(k, i, v, s)| k == *key && i == *id && v == *value && s == stored);
        restores.push(MacroRestore { track, key: *key, id: *id, reported: *value, stored, send });
    }
    restores
}

/// The record of moves sent back after a poll ([`macro_restores`]): the records of parameters
/// the poll did not report stay, while their plug-in still has the parameter mapped, so a poll
/// that only holds another parameter's move does not end them; a reported parameter takes its
/// record from `restores`, or loses it. A command that maps or unmaps a parameter, and an undo
/// or a redo, clear the whole record (`Session::macro_restored`).
pub(crate) fn kept_restores(
    project: &Project,
    restored: &[(u64, u32, f64, f64)],
    edits: &[(u64, u32, f64)],
    restores: &[MacroRestore],
) -> Vec<(u64, u32, f64, f64)> {
    let devices = suhina_engine::plugin_devices(project);
    let still_mapped = |key: u64, id: u32| {
        devices.iter().find(|d| d.key == key).is_some_and(|found| {
            project.channels.iter().find(|c| c.id == found.channel).is_some_and(|channel| {
                crate::macros::mapped_by(&channel.devices, &found.path, &id.to_string()).is_some()
            })
        })
    };
    restored
        .iter()
        .filter(|&&(k, i, ..)| !edits.iter().any(|&(key, id, _)| key == k && id == i) && still_mapped(k, i))
        .copied()
        .chain(restores.iter().map(|r| (r.key, r.id, r.reported, r.stored)))
        .collect()
}

/// Sends the macro's value back to each plug-in of `edits` (as [`keep_plugin_params_in_step`]
/// takes them) that moved a parameter a macro maps ([`macro_restores`]), by the plug-in's key, so
/// a plug-in inside a group gets any parameter id, without a new graph; keeps the record of what
/// was sent. A message the engine does not take leaves no record, so the next report tries again.
pub(crate) fn send_macro_restores(session: &mut Session, edits: &[(u64, u32, f64)], stepped: &[(u64, u32, Echo)]) {
    let restores = macro_restores(&session.project, edits, stepped, &session.macro_restored);
    let mut kept = kept_restores(&session.project, &session.macro_restored, edits, &restores);
    if let Some(player) = session.sync.player.as_mut() {
        for restore in restores.iter().filter(|r| r.send) {
            if player.set_plugin_param(restore.track, restore.key, restore.id, restore.stored).is_err() {
                kept.retain(|&(k, i, ..)| (k, i) != (restore.key, restore.id));
            }
        }
    }
    session.macro_restored = kept;
}

/// Why a built-in parameter cannot be automated, if it cannot: passing state, or a parameter
/// that decides the device's delay when the graph is built. The parameter's
/// [`suhina_device_api::ParamInfo`] says whether it is automatable; this names the reason for
/// the ones that are not.
pub(crate) fn automation_refusal(id: &str, param: &str) -> Option<&'static str> {
    let info = suhina_device_registry::info(id)?;
    let parameter = info.params.iter().find(|p| p.id == param)?;
    if parameter.automatable {
        return None;
    }
    Some(match (id, param) {
        ("eq", "audition" | "auditionLevel" | "auditionKind") => {
            "the EQ's audition cannot be automated: device.audition sets it while a band is held"
        }
        ("eq", "spectralWay" | "spectralResolution") => {
            "the EQ's spectral way and resolution set its delay and cannot be automated"
        }
        ("bus-compressor", "oversample") => "the Bus Compressor's oversampling sets its delay and cannot be automated",
        _ => "this parameter cannot be automated",
    })
}

/// Most points one automation lane holds.
const MAX_POINTS: usize = 65_536;

/// Sets or removes the automation lane of one parameter of a device: a plug-in's by its id, and
/// a built-in or `.sd` device's by its stable id (#395).
pub(crate) fn set_automation(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    const POINTS: &str = "points must be a list of numbers, a beat then a value for each point: [0, 0.2, 4, 0.8]";
    let param = Args::new(params).raw_str("param").ok_or("param must be a parameter id")?;
    let numbers = Args::new(params).value("points").and_then(Value::as_array).ok_or(POINTS)?;
    if numbers.len() % 2 != 0 {
        return Err(POINTS.into());
    }
    if numbers.len() / 2 > MAX_POINTS {
        return Err(format!("a lane holds at most {MAX_POINTS} points").into());
    }
    let track = track_or_main_id(&session.project, params)?;
    let path = {
        let channel = device_channel_read(session, params)?;
        device_path(&channel.devices, params, "device")?
    };
    let channel = device_channel(session, params)?;
    let [index] = path.as_slice() else {
        return Err("automation of devices inside a device group does not play yet".into());
    };
    let index = *index;
    // A built-in device's parameter: its spec, to keep values as the device takes them.
    let device = channel.devices.get(index).ok_or("the device is missing")?;
    let (builtin, sd_graph) = match &device.kind {
        kind if is_plugin(kind) => (None, None),
        DeviceKind::Builtin(id) => {
            let info =
                suhina_device_registry::info(id).ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
            let spec = info
                .param_index(param)
                .and_then(|i| info.params.get(i))
                .ok_or_else(|| format!("{} has no parameter {param:?}; device.list lists them", info.name))?;
            if !numbers.is_empty()
                && let Some(reason) = crate::devices::automation_refusal(id, param)
            {
                return Err(reason.into());
            }
            (Some(spec), None)
        }
        DeviceKind::Sd => {
            let graph = sd_graph(device)?;
            if !graph.parameters.iter().any(|p| p.id == param) {
                return Err(format!("{} has no parameter {param:?}", graph.name).into());
            }
            (None, Some(graph))
        }
        _ => return Err("this device has no parameters Suhina can automate (it is from another program)".into()),
    };
    let plugin = builtin.is_none() && sd_graph.is_none();
    let id = if plugin { plugin_param_id(param)? } else { 0 };
    let mut points = Vec::with_capacity(numbers.len() / 2);
    for [beat, value] in numbers.as_chunks::<2>().0 {
        let number = |v: &Value| v.as_f64().filter(|n| n.is_finite());
        let (Some(beat), Some(value)) = (number(beat), number(value)) else {
            return Err(POINTS.into());
        };
        if !(0.0..=suhina_engine::MAX_START_BEAT).contains(&beat) {
            return Err(format!("a point's beat must be from 0 to {}", suhina_engine::MAX_START_BEAT).into());
        }
        let value = match builtin {
            Some(spec) => spec.clamp(value),
            None if let Some(graph) = &sd_graph => {
                graph.parameters.iter().find(|p| p.id == param).map_or(value, |p| p.clamp(value))
            }
            None => plugin_value(session, track, &[index], id, value)?,
        };
        points.push(AutomationPoint { beat, value, curve: Default::default() });
    }
    // In beat order; points given at one beat keep their order (a jump).
    points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let count = points.len();
    let channel = device_channel(session, params)?;
    let device = channel.devices.get_mut(index).ok_or("the device is missing")?;
    let name = if plugin { id.to_string() } else { param.to_string() };
    device.automation.retain(|lane| if plugin { param_id(&lane.param) != Some(id) } else { lane.param != name });
    if !points.is_empty() {
        device.automation.push(AutomationLane { param: name.clone(), points: points.into(), enabled: true });
    }
    let param = if plugin { json!(id) } else { json!(name) };
    Ok(json!({ "device": index, "param": param, "points": count }))
}

/// `device.setPluginParamShown {track, device, param, shown}`: one plug-in parameter in or out of
/// the device's generated panel, the choice saved with the project. The value and automation stay.
pub(crate) fn set_plugin_param_shown(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let shown = Args::new(params).bool("shown")?;
    let id = Args::new(params).raw_str("param").ok_or("param must be a plug-in parameter id")?;
    let id = plugin_param_id(id)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !is_plugin(&device.kind) {
        return Err(format!("{} is not a plug-in; only a plug-in's panel leaves parameters out", device.name).into());
    }
    device.set_plugin_parameter_hidden(id, !shown)?;
    Ok(json!({ "device": path_value(&path), "param": id, "shown": shown }))
}

/// `device.setPluginParamsShown {track, device, params, shown}`: several plug-in parameters in or
/// out of the device's generated panel as one undo step. Their values and automation stay.
pub(crate) fn set_plugin_params_shown(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let shown = Args::new(params).bool("shown")?;
    let mut ids = Vec::new();
    for text in Args::new(params).texts("params", suhina_model::MAX_HIDDEN_PARAMS)? {
        ids.push(plugin_param_id(text)?);
    }
    if ids.is_empty() {
        return Err("params must name at least one plug-in parameter".into());
    }
    ids.sort_unstable();
    ids.dedup();
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !is_plugin(&device.kind) {
        return Err(format!("{} is not a plug-in; only a plug-in's panel leaves parameters out", device.name).into());
    }
    for id in &ids {
        device.set_plugin_parameter_hidden(*id, !shown)?;
    }
    Ok(json!({ "device": path_value(&path), "params": ids, "shown": shown }))
}

/// `device.setPluginParamControl {track, device, param, control}`: one plug-in parameter drawn as
/// a knob (`knob`) or a slider (`slider`) in the device's generated panel. The panel's look only.
pub(crate) fn set_plugin_param_control(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let control = Args::new(params).raw_str("control").ok_or("control must be knob or slider")?;
    let knob = match control.to_ascii_lowercase().as_str() {
        "knob" => true,
        "slider" => false,
        _ => return Err(format!("control must be knob or slider, not {control:?}").into()),
    };
    let id = Args::new(params).raw_str("param").ok_or("param must be a plug-in parameter id")?;
    let id = plugin_param_id(id)?;
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !is_plugin(&device.kind) {
        return Err(format!("{} is not a plug-in; only a plug-in's panel chooses its controls", device.name).into());
    }
    device.set_plugin_parameter_knob(id, knob)?;
    Ok(json!({ "device": path_value(&path), "param": id, "control": if knob { "knob" } else { "slider" } }))
}

/// `device.showAllPluginParams {track, device}`: every parameter of a plug-in device's generated
/// panel shown again, one undo step.
pub(crate) fn show_all_plugin_params(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let channel = device_channel(session, params)?;
    let path = device_path(&channel.devices, params, "device")?;
    let device = device_at_mut(&mut channel.devices, &path).ok_or("the device is missing")?;
    if !is_plugin(&device.kind) {
        return Err(format!("{} is not a plug-in; only a plug-in's panel hides parameters", device.name).into());
    }
    let hidden = device.hidden_params.len();
    device.show_all_plugin_parameters();
    Ok(json!({ "device": path_value(&path), "shown": hidden }))
}

/// The parameters of a running plug-in device, as its plug-in lists them.
pub(crate) fn plugin_params(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let key = plugin_key(session, params)?;
    let list = session.plugin_params_for_listing_command(key)?;
    Ok(Value::Array(
        list.iter()
            .filter(|p| !p.hidden)
            .map(|p| {
                json!({
                    "id": p.id, "name": p.name, "group": p.group, "min": p.min, "max": p.max,
                    "default": p.default, "value": p.value, "text": p.text, "steps": p.steps,
                    "list": p.list, "automatable": p.automatable, "read_only": p.read_only,
                })
            })
            .collect(),
    ))
}

pub(crate) fn plugin_param_id(param: &str) -> Result<u32, CommandError> {
    param_id(param).ok_or_else(|| {
        format!("{param:?} is not a plug-in parameter id (a whole number); device.pluginParams lists them").into()
    })
}

/// `value` for parameter `id` of the plug-in device at `index` on `track`, limited to its range
/// when its parameters have been listed (`device.pluginParams`); as given otherwise.
pub(crate) fn plugin_value(
    session: &Session,
    track: suhina_model::TrackId,
    path: &[usize],
    id: u32,
    value: f64,
) -> Result<f64, CommandError> {
    let key = crate::plugin_key_at_path(&session.project, track, path);
    match key.and_then(|key| session.plugins.param_range(key, id)) {
        Some(Some((min, max))) => Ok(value.clamp(min.min(max), max.max(min))),
        Some(None) => Err(format!("the plug-in has no parameter {id}; device.pluginParams lists them").into()),
        None => Ok(value),
    }
}

/// The key of the plug-in device the `track` and `device` parameters name.
fn plugin_key(session: &Session, params: &Value) -> Result<u64, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let path = device_path(&device_channel_read(session, params)?.devices, params, "device")?;
    crate::plugin_key_at_path(&session.project, track, &path)
        .ok_or_else(|| format!("device {} on the track is not a plug-in", path_value(&path)).into())
}

/// Adds an installed plug-in from the catalog to a track.
pub(crate) fn add_plugin(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    add_plugin_with(session, params, None, None)
}

/// Identify a plug-in-specific file. The chosen plug-in determines how it is loaded.
fn own_preset(path: &std::path::Path) -> Result<Option<&'static suhina_plugins::preset_file::OwnPreset>, CommandError> {
    use suhina_plugins::preset_file;
    let Some(own) = preset_file::own(path) else { return Ok(None) };
    if !path.is_file() {
        return Err(format!("{}: no such file", path.display()).into());
    }
    Ok(Some(own))
}

/// The state representation is specific to one VST3 class. Another opener
/// chosen in the manager still receives the original file in its window.
fn own_preset_state(
    own: &suhina_plugins::preset_file::OwnPreset,
    kind: &DeviceKind,
    path: &std::path::Path,
) -> Result<Option<suhina_plugins::SavedState>, CommandError> {
    if own.extension == "SerumPreset" && matches!(kind, DeviceKind::Vst3 { id } if id.eq_ignore_ascii_case(own.vst3)) {
        let file = read_preset_file(path)?;
        return Ok(Some(suhina_plugins::serum_preset::read(&file)?));
    }
    if !suhina_plugins::preset_file::HANDS_FILES {
        return Err(format!(
            "only {} reads a .{} file, and Suhina can hand it one on Windows only; load it in the plug-in's own window",
            own.plugin, own.extension
        )
        .into());
    }
    Ok(None)
}

impl Session {
    /// Resolve a preset against the same catalog as device.add without loading the plug-in.
    pub fn plugin_preset_is_instrument(&self, path: &std::path::Path) -> Result<bool, CommandError> {
        plugin_of_preset(self, path).map(|(plugin, _)| crate::is_instrument(&plugin))
    }
}

pub(crate) type PluginPreset = (suhina_plugins::scan::PluginInfo, Option<suhina_plugins::SavedState>);

/// The installed plug-in that opens the preset file at `path`, and the state the file gives it
/// (`docs/spec/plugin-hosting.md` › Preset files); `None` for a file only the plug-in itself
/// reads, which is handed to its window ([`crate::rack::Rack::hand_file`]).
pub(crate) fn plugin_of_preset(session: &Session, path: &std::path::Path) -> Result<PluginPreset, CommandError> {
    use suhina_plugins::preset_file::PresetType;
    use suhina_plugins::vst2;
    const NO_CATALOG: &str = "no plug-in catalog is open; plugin.scan looks for installed ones";
    if let Some(own) = own_preset(path)? {
        let env = session.plugins.env().ok_or(NO_CATALOG)?;
        let plugin = env.preset_plugin(PresetType::Own(own), false).ok_or_else(|| {
            format!("the preset is for {}, which is not installed; plugin.list lists the installed ones", own.plugin)
        })?;
        let state = own_preset_state(own, &crate::rack::device_kind(plugin), path)?;
        return Ok((plugin.clone(), state));
    }
    let file = read_preset_file(path)?;
    let preset = suhina_plugins::preset_file::describe(&file)
        .ok_or_else(|| format!("{}: not a VST2 program or bank or a VST3 preset", path.display()))?;
    let env = session.plugins.env().ok_or(NO_CATALOG)?;
    let found = if preset.format == "vst3" {
        env.catalog.plugins().find(|p| p.format() == "vst3" && p.id.eq_ignore_ascii_case(&preset.plugin))
    } else {
        // Its own VST2, or a VST3 that stands in for it.
        let values = vst2::program_values(&file).is_some();
        let kind = u32::from_str_radix(&preset.plugin, 16).ok().map(PresetType::Vst2);
        kind.and_then(|kind| env.preset_plugin(kind, values))
    };
    let plugin = found
        .ok_or_else(|| {
            format!(
                "the preset is for a {} plug-in that is not installed (id {}); plugin.list lists the installed ones",
                preset.format, preset.plugin
            )
        })?
        .clone();
    let (state, _) = preset_state(&crate::rack::device_kind(&plugin), &file)?;
    Ok((plugin, Some(state)))
}

/// Adds the plug-in that opens a preset file, starting on that preset: `device.add` with a
/// plug-in's preset file as its `preset`. A file only the plug-in reads is handed to its window,
/// which opens for it as soon as the plug-in runs.
pub(crate) fn add_plugin_preset(
    session: &mut Session,
    params: &Value,
    path: &std::path::Path,
    (plugin, state): PluginPreset,
) -> Result<Value, CommandError> {
    let mut inner = params.clone();
    if let Some(map) = inner.as_object_mut() {
        map.remove("preset");
        map.remove("voice");
        map.insert("plugin".into(), json!(plugin.spec()));
    }
    let hand_over = state.is_none();
    let preset_name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned());
    let mut out = add_plugin_with(session, &inner, state, preset_name.as_deref())?;
    out["preset"] = json!(preset_name);
    if hand_over {
        // The running plug-in is known by the device's id, which it has only now.
        session.project.assign_ids()?;
        inner["device"] = out["device"].clone();
        let key = plugin_key(session, &inner)?;
        session.plugins.hand_file(key, crate::files::absolute(path))?;
        out["preset_loads"] = json!("when the plug-in's window is open");
    } else if suhina_plugins::preset_file::own(path).is_some() {
        out["read_as"] = json!("serumpreset");
    }
    Ok(out)
}

/// [`add_plugin`], with the state the new device starts on when a preset file gives one and the
/// preset's name, which the device shows in its header while `Device::plugin_name` keeps the
/// plug-in's own name for finding it among the installed ones.
fn add_plugin_with(
    session: &mut Session,
    params: &Value,
    state: Option<suhina_plugins::SavedState>,
    preset: Option<&str>,
) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("plugin").ok_or("plugin must be a plug-in name, id or file")?;
    let env = session.plugins.env().ok_or("no plug-in catalog is open; plugin.scan looks for installed ones")?;
    let plugin = env
        .catalog
        .for_insert(name)
        .ok_or_else(|| format!("no plug-in {name:?} in the catalog; plugin.list lists them"))?
        .clone();
    if params["clip_host"] == true && !env.catalog.ara_enabled(&plugin.spec()) {
        return Err("ARA is disabled for this plug-in".into());
    }
    let instrument = crate::is_instrument(&plugin);
    let shown_name = preset.map_or_else(|| plugin.name.clone(), |preset| preset_device_name(preset, &plugin.name));
    let mut device = Device { instrument, ..Device::new(shown_name.clone(), crate::rack::device_kind(&plugin)) };
    if preset.is_some() {
        device.set_preset_of(&plugin.name);
    }
    if shown_name != plugin.name {
        device.extensions.0.push(suhina_model::Extension {
            format: "suhina".into(),
            key: Device::PLUGIN_NAME.into(),
            data: plugin.name.as_bytes().to_vec(),
        });
    }
    if let Some(state) = state {
        // As a project saves it: the plug-in starts with this state (`rack::saved_state`).
        device.state = Some(state.data.as_slice().into());
        if let Some(controller) = state.controller {
            device.extensions.0.push(suhina_model::Extension {
                format: "vst3".into(),
                key: "Vst3ControllerState".into(),
                data: controller,
            });
        }
    }
    if let Some(value) = crate::device_groups::insert_into_group(session, params, device.clone())? {
        return Ok(json!({
            "device": value, "name": shown_name, "vendor": plugin.vendor, "format": plugin.format(), "instrument": instrument,
        }));
    }
    if instrument {
        let track = track_or_main_id(&session.project, params)?;
        // Main (no track of its own) and returns play no notes either.
        if !session.project.track(track).is_some_and(|t| t.content.notes) {
            return Err("an instrument goes on a MIDI track".into());
        }
    }
    let replaced = if instrument { instrument_in(session, params)? } else { None };
    let first_effect = first_effect_position(session, params)?;
    let channel = device_channel(session, params)?;
    if suhina_model::count_devices(&channel.devices) >= MAX_DEVICES && replaced.is_none() {
        return Err(format!("a track holds at most {MAX_DEVICES} devices").into());
    }
    // An instrument goes right after the MIDI effects that lead the chain, first when there are
    // none.
    let midi_prefix = midi_prefix(&channel.devices);
    let position = match Args::new(params).value("position") {
        None if instrument => midi_prefix,
        None => channel.devices.len(),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= channel.devices.len())
            .ok_or_else(|| format!("position must be from 0 to {}", channel.devices.len()))?,
    };
    if instrument && position != midi_prefix {
        return Err(format!(
            "an instrument goes after the track's {midi_prefix} MIDI effects (position {midi_prefix})"
        )
        .into());
    }
    if !instrument {
        check_effect_position(first_effect, channel.devices.len(), position)?;
    }
    // A plug-in put in a chain is an insert there, even one that supports ARA (ADR 0033,
    // amendment: an ARA plug-in in a chain is an insert). Only a clip host, which `clip.setAra`
    // adds (#990), is bound to the clips: it plays them from their files, so a device before it
    // would not be heard, and it goes after the chain's other clip hosts, before every other
    // device, wherever it was asked for (ADR 0033, amendment: several ARA plug-ins on a track).
    // A VST3 plug-in the scan
    // did not mark (`Session::ara_plugin`'s Melodyne) can be one too: the host binds it, which
    // teaches the catalog, or refuses the load with why.
    let may_edit_clips = plugin.ara || plugin.plugin_format() == suhina_plugins::scan::PluginFormat::Vst3;
    let clip_host = may_edit_clips && Args::new(params).value("clip_host").and_then(Value::as_bool) == Some(true);
    let hosts = channel.devices.iter().filter(|d| d.clip_host).count();
    if clip_host && let Some(at) = channel.devices.iter().position(|d| d.clip_host && d.kind == device.kind) {
        return Ok(json!({"device": at, "clip_host": true, "ara": plugin.ara, "changed": false}));
    }
    let moved_first = clip_host && Args::new(params).has("position") && position != hosts;
    let position = if clip_host { hosts } else { position };
    let position = take_out(&mut channel.devices, replaced.as_ref(), position);
    channel.devices.insert(position, Device { clip_host, ..device });
    let result = json!({
        "device": position,
        "name": shown_name,
        "vendor": plugin.vendor,
        "format": plugin.format(),
        "instrument": instrument,
        "ara": plugin.ara,
        "clip_host": clip_host,
        "moved_first": moved_first,
        "replaced": replaced.map(|(_, name)| name),
    });
    if clip_host && !plugin.ara {
        session.plugins.await_ara(plugin.spec());
    }
    Ok(result)
}

/// A plug-in device's state as JSON.
pub(crate) fn plugin_json(report: Option<crate::PluginReport>) -> Value {
    let Some(report) = report else { return json!({ "status": "stopped" }) };
    json!({
        "status": report.status.name(),
        "reason": report.status.reason(),
        "plugin": report.plugin.as_ref().map(|(name, vendor, how)| json!({ "name": name, "vendor": vendor, "found": how })),
        "instrument": report.instrument,
        "latency": report.latency,
        "editor_open": report.editor_open,
        "blocks": report.blocks,
        "late_blocks": report.late_blocks,
        "longest_us": report.longest_us,
        "no_time": report.no_time,
        "longest_process_us": report.longest_process_us,
        "average_process_us": report.average_process_us,
        "state_refused": report.state_refused,
        "ara": report.ara,
    })
}

pub(crate) fn plugin_status(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let key = plugin_key(session, params)?;
    Ok(plugin_json(session.plugins.report(key)))
}

pub(crate) fn open_editor(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    crate::freeze_lock::refuse(&session.project, track, "devices")?;
    let key = plugin_key(session, params)?;
    if let Some(device) = suhina_engine::plugin_devices(&session.project).iter().find(|d| d.key == key) {
        let title = crate::rack::editor_title_of(&session.project, device);
        session.plugins.name_editor(key, title);
    }
    // Over the app's window the editor opens in the background; `device.plugin` says when.
    Ok(match session.plugins.open_editor(key)? {
        Some((width, height)) => json!({ "editor_open": true, "width": width, "height": height }),
        None => json!({ "editor_open": "opening" }),
    })
}

pub(crate) fn close_editor(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let key = plugin_key(session, params)?;
    session.plugins.close_editor(key)?;
    Ok(json!({ "editor_open": false }))
}

/// Most bytes of a preset file `device.loadPreset` reads.
const MAX_PRESET_BYTES: u64 = 64 << 20;

/// The state a preset file's bytes give a plug-in device of `kind`, and what the file was read as.
fn preset_state(kind: &DeviceKind, file: &[u8]) -> Result<(suhina_plugins::SavedState, &'static str), CommandError> {
    use suhina_plugins::{SavedState, vst2, vstpreset};
    let vst2_shaped =
        || vst2::chunk(file).is_some() || vst2::program(file).is_some() || vst2::single_program(file).is_some();
    let whole = || SavedState { data: file.to_vec(), controller: None };
    match kind {
        DeviceKind::Vst3 { id } if vstpreset::preset_shaped(file) => {
            let preset = vstpreset::read(file)?;
            if !preset.is_for(id) {
                return Err(format!(
                    "the preset was saved from another plug-in (class id {}), not this one ({id})",
                    preset.class_id
                )
                .into());
            }
            let controller = preset.controller.map(<[u8]>::to_vec);
            Ok((SavedState { data: preset.component.to_vec(), controller }, "vstpreset"))
        }
        // A VST3 plug-in that stands in for a VST2 one reads its bank, so a program's chunk goes to
        // it as a bank of one; the host says when it does not take it.
        DeviceKind::Vst3 { .. } if vst2_shaped() => {
            let data = vst2::bank_of_program(file).unwrap_or_else(|| file.to_vec());
            Ok((SavedState { data, controller: None }, "vst2"))
        }
        DeviceKind::Vst3 { .. } => {
            Err("a VST3 plug-in loads a .vstpreset file, or a VST2 program or bank (.fxp, .fxb)".into())
        }
        DeviceKind::Vst2 { .. } if vst2_shaped() => Ok((whole(), "vst2")),
        DeviceKind::Vst2 { .. } => Err("a VST2 plug-in loads a program (.fxp) or a bank (.fxb)".into()),
        DeviceKind::Clap { .. } => Err("CLAP plug-ins have no preset file Suhina reads yet".into()),
        _ => Err("the device is not a plug-in".into()),
    }
}

/// A plug-in's preset file, whole: at most [`MAX_PRESET_BYTES`].
fn read_preset_file(path: &std::path::Path) -> Result<Vec<u8>, CommandError> {
    use std::io::Read as _;
    let mut file = Vec::new();
    std::fs::File::open(path)
        .and_then(|opened| opened.take(MAX_PRESET_BYTES.saturating_add(1)).read_to_end(&mut file))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if u64::try_from(file.len()).is_ok_and(|size| size > MAX_PRESET_BYTES) {
        return Err("the preset file is larger than 64 MiB".into());
    }
    Ok(file)
}

/// Loads a preset file into a running plug-in device (`docs/spec/plugin-hosting.md` › Preset files).
pub(crate) fn load_preset(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path = Args::new(params).raw_str("path").ok_or("path must be a preset file")?;
    let path = crate::files::absolute(std::path::Path::new(path));
    let track = track_or_main_id(&session.project, params)?;
    crate::freeze_lock::refuse(&session.project, track, "devices")?;
    let key = plugin_key(session, params)?;
    let devices = &device_channel_read(session, params)?.devices;
    let at = device_path(devices, params, "device")?;
    let kind = device_at(devices, &at).ok_or("device is missing")?.kind.clone();
    if let Some(own) = own_preset(&path)? {
        let openers = session.plugins.env().map(|env| {
            let kind = suhina_plugins::preset_file::PresetType::Own(own);
            env.catalog.preset_openers(kind).into_iter().map(crate::rack::device_kind).collect::<Vec<_>>()
        });
        if !openers.is_some_and(|openers| openers.contains(&kind)) {
            return Err(format!("only {} reads a .{} file, not this device", own.plugin, own.extension).into());
        }
        if let Some(state) = own_preset_state(own, &kind, &path)? {
            session.plugins.load_state(&session.project, key, state)?;
            return Ok(json!({
                "device": path_value(&at), "path": path.display().to_string(), "read_as": "serumpreset",
            }));
        }
        session.plugins.load_file(key, path.clone())?;
        return Ok(json!({
            "device": path_value(&at), "path": path.display().to_string(), "read_as": "handed to the plug-in's window",
        }));
    }
    let file = read_preset_file(&path)?;
    let (state, read_as) = preset_state(&kind, &file)?;
    session.plugins.load_state(&session.project, key, state)?;
    Ok(json!({ "device": path_value(&at), "path": path.display().to_string(), "read_as": read_as }))
}

pub(crate) fn restart(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let key = plugin_key(session, params)?;
    session.plugins.restart(key)?;
    Ok(json!({ "status": "loading" }))
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
