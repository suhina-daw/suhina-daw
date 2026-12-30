// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Trying a preset on a track (docs/spec/presets.md › Trying a preset): the engine plays the
//! track with the preset, while the project, its undo history and what is saved keep the old
//! sound. Keeping it is one undo step.

use std::sync::Arc;

use serde_json::{Value, json};
use suhina_model::{Device, DeviceId, Project, TrackId, device_at, device_at_mut, walk_devices};

use crate::commands::{Args, track_or_main_id};
use crate::device_groups::{Kind, device_path, kind_of};
use crate::presets::{PresetSource, Record, preset_device_id};
use crate::{CommandError, Session};

/// Where the tried preset plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In this device, which is the same kind of device: its sound changes, and its automation,
    /// key input and place stay.
    In(DeviceId),
    /// In place of the track's instrument.
    Instead(DeviceId),
    /// Added after the track's MIDI effects: an instrument on a track without one, or a MIDI
    /// effect.
    AfterMidiEffects,
    /// Added at the end of the chain.
    Last,
}

/// A preset being tried.
#[derive(Debug, Clone)]
pub(crate) struct PresetTrial {
    track: TrackId,
    place: Place,
    device: Arc<Device>,
    source: PresetSource,
    name: String,
}

/// The preset being tried, as a view reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriedPreset {
    pub track: TrackId,
    /// Where the tried device is in the chain as it is heard.
    pub path: Vec<usize>,
    pub source: PresetSource,
    pub name: String,
}

fn find(devices: &[Device], id: DeviceId) -> Option<Vec<usize>> {
    walk_devices(devices).into_iter().find(|(_, device)| device.id == id && id.is_some()).map(|(path, _)| path)
}

/// Gives `device` the sound of `new`, a device of the same kind, and leaves what is the track's:
/// its id, place, automation, key input and whether it is on.
fn take_sound(device: &mut Device, new: &Device) {
    let map = device.extensions.0.iter().find(|e| e.format == "suhina" && e.key == Device::PARAMETER_MAP).cloned();
    device.name.clone_from(&new.name);
    device.kind.clone_from(&new.kind);
    device.state.clone_from(&new.state);
    device.params.clone_from(&new.params);
    device.extensions.clone_from(&new.extensions);
    if let Some(map) = map {
        device.extensions.0.retain(|e| !(e.format == "suhina" && e.key == Device::PARAMETER_MAP));
        device.extensions.0.push(map);
    }
}

impl PresetTrial {
    /// Puts the tried preset into `project`; where it is then, or `None` when the track or the
    /// device it plays in is gone.
    fn put(&self, project: &mut Project, midi_effects: usize) -> Option<Vec<usize>> {
        let devices = &mut project.channel_of_track_mut(self.track)?.devices;
        match self.place {
            Place::In(id) => {
                let path = find(devices, id)?;
                let device =
                    device_at_mut(devices, &path).filter(|d| preset_device_id(d) == preset_device_id(&self.device))?;
                take_sound(device, &self.device);
                Some(path)
            }
            Place::Instead(id) => {
                let at = devices.iter().position(|device| device.id == id)?;
                *devices.get_mut(at)? = (*self.device).clone();
                Some(vec![at])
            }
            Place::AfterMidiEffects => {
                let at = midi_effects.min(devices.len());
                devices.insert(at, (*self.device).clone());
                Some(vec![at])
            }
            Place::Last => {
                devices.push((*self.device).clone());
                devices.len().checked_sub(1).map(|at| vec![at])
            }
        }
    }

    /// The device whose file the engine loads for the trial.
    pub(crate) fn device(&self) -> &Device {
        &self.device
    }
}

impl Session {
    fn midi_effects_on(&self, track: TrackId) -> usize {
        self.project.channel_of_track(track).map_or(0, |channel| {
            channel.devices.iter().take_while(|device| kind_of(self, device) == Kind::MidiEffect).count()
        })
    }

    /// Puts the preset being tried into `heard`, a copy of the project.
    pub(crate) fn hear_trial(&self, heard: &mut Project) {
        if let Some(trial) = &self.preset_trial {
            let _ = trial.put(heard, self.midi_effects_on(trial.track));
        }
    }

    /// The devices of `track` as they are heard while a preset is tried there; `None` otherwise.
    /// A view shows these in place of the project's.
    pub fn devices_with_trial(&self, track: TrackId) -> Option<Vec<Device>> {
        self.preset_trial.as_ref().filter(|trial| trial.track == track)?;
        self.project_with_trial()?.channel_of_track(track).map(|channel| channel.devices.clone())
    }

    /// The project as a track's devices are shown while a preset is tried on it; `None` otherwise.
    pub fn project_with_trial(&self) -> Option<Project> {
        let trial = self.preset_trial.as_ref()?;
        let mut heard = self.project.clone();
        trial.put(&mut heard, self.midi_effects_on(trial.track))?;
        Some(heard)
    }

    /// Counts what changes the devices shown: edits, undo, saved presets and trials.
    pub fn shown_changes(&self) -> (u64, u64) {
        (self.history.changes, self.preset_trials)
    }

    /// The preset being tried, if its place is still there.
    pub fn tried_preset(&self) -> Option<TriedPreset> {
        let trial = self.preset_trial.as_ref()?;
        let devices = &self.project.channel_of_track(trial.track)?.devices;
        let path = match trial.place {
            Place::In(id) | Place::Instead(id) => find(devices, id)?,
            Place::AfterMidiEffects => vec![self.midi_effects_on(trial.track)],
            Place::Last => vec![devices.len()],
        };
        Some(TriedPreset { track: trial.track, path, source: trial.source.clone(), name: trial.name.clone() })
    }

    /// Ends the trial without telling the player: for a project that stops playing.
    pub(crate) fn drop_trial(&mut self) {
        if self.preset_trial.take().is_some() {
            self.preset_trials = self.preset_trials.wrapping_add(1);
        }
    }

    /// Ends a trial whose track or device an edit took away.
    pub(crate) fn prune_trial(&mut self) {
        if self.preset_trial.is_some() && self.tried_preset().is_none() {
            self.preset_trial = None;
            self.preset_trials = self.preset_trials.wrapping_add(1);
        }
    }

    /// Whether the preset `source`, for the device `id`, can be tried on `track` and would be heard
    /// there: an instrument or a MIDI effect plays on a MIDI track only, a frozen track plays its
    /// file, and a device that holds the preset already sounds the same.
    pub fn can_try(&self, track: TrackId, device: Option<&[usize]>, id: &str, source: &PresetSource) -> bool {
        use suhina_device_api::Role;
        let plays_notes = id == crate::presets::DRUM_KIT
            || suhina_device_registry::info(id).is_some_and(|info| info.role != Role::Effect);
        let fits = self.project.track(track).is_none_or(|t| !t.frozen && (t.content.notes || !plays_notes));
        fits && self.trial_changes(track, device, id, source)
    }

    /// Where the library item `item` is, and the device its preset is for; `None` for an item that
    /// is no preset of a built-in device or a drum kit.
    pub fn preset_item(&self, item: &suhina_library::Item) -> Option<(PresetSource, String)> {
        match item {
            suhina_library::Item::Stock(key) => {
                let device = suhina_device_registry::stock_preset(key)?.preset.device;
                Some((PresetSource::Stock(key.clone()), device.to_owned()))
            }
            suhina_library::Item::File(path) => {
                let name = path.file_name()?.to_str()?;
                let device = name.strip_suffix(".preset.suhina")?.rsplit_once('.')?.1.to_owned();
                Some((PresetSource::of_file(self.library_base(), path), device))
            }
            _ => None,
        }
    }

    /// Whether trying the preset on `track` would change anything: `false` when the device it
    /// would play in holds it unchanged already.
    pub fn trial_changes(&self, track: TrackId, device: Option<&[usize]>, id: &str, source: &PresetSource) -> bool {
        let Some(channel) = self.project.channel_of_track(track) else { return false };
        let Some(path) = same_device(&channel.devices, device, id) else { return true };
        let held = device_at(&channel.devices, &path).and_then(|device| self.held_preset_of(device));
        held.is_none_or(|held| held.changed || held.source != *source)
    }
}

/// The device a preset for the device `id` plays in: the selected one when it is that device, else
/// the first such on the track.
fn same_device(devices: &[Device], selected: Option<&[usize]>, id: &str) -> Option<Vec<usize>> {
    let is = |path: &[usize]| device_at(devices, path).is_some_and(|device| preset_device_id(device) == Some(id));
    if let Some(path) = selected.filter(|path| is(path)) {
        return Some(path.to_vec());
    }
    walk_devices(devices).into_iter().find(|(_, device)| preset_device_id(device) == Some(id)).map(|(path, _)| path)
}

/// `preset.try {track, device?, preset?, stock?}`: plays a preset on a track without changing the
/// project. While one is being tried, moves the trial to this preset.
pub(crate) fn begin(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let track = track_or_main_id(&session.project, params)?;
    crate::freeze_lock::refuse(&session.project, track, "devices")?;
    let selected = match args.value("device") {
        None => None,
        Some(_) => {
            let channel = session.project.channel_of_track(track).ok_or("the track has no mixer channel")?;
            Some(device_path(&channel.devices, params, "device")?)
        }
    };
    let mut added = json!({ "track": track.0 });
    let source = match (args.opt_text("preset")?, args.opt_text("stock")?) {
        (Some(path), None) => {
            if !path.to_lowercase().ends_with(".preset.suhina") {
                return Err("preset must be a .preset.suhina file".into());
            }
            added["preset"] = json!(path);
            PresetSource::of_file(session.library_base(), std::path::Path::new(path))
        }
        (None, Some(key)) => {
            added["stock"] = json!(key);
            PresetSource::Stock(key.to_owned())
        }
        _ => return Err("name a preset file or a stock preset".into()),
    };

    // The preset is added as `device.add` adds it, on a copy: the same checks refuse it, the same
    // files are read, and the project is put back as it was.
    let before = session.project.clone();
    let made = crate::devices::add(session, &added).and_then(|value| {
        session.project.assign_ids()?;
        let old: std::collections::HashSet<DeviceId> =
            before.channel_of_track(track).map(|c| c.devices.iter().map(|d| d.id).collect()).unwrap_or_default();
        let devices = &session.project.channel_of_track(track).ok_or("the track has no mixer channel")?.devices;
        let device = devices.iter().find(|device| !old.contains(&device.id)).cloned();
        device.map(|device| (device, value)).ok_or_else(|| "the preset made no device".into())
    });
    let counter = session.project.next_id;
    session.project = before;
    let (device, value) = made?;
    // The tried device's ids stay used, so nothing added meanwhile gets the same one.
    session.project.next_id = session.project.next_id.max(counter);

    let id = preset_device_id(&device).ok_or("only a built-in device's or a drum kit's preset can be tried")?;
    let devices = &session.project.channel_of_track(track).ok_or("the track has no mixer channel")?.devices;
    let place = match same_device(devices, selected.as_deref(), id).and_then(|path| device_at(devices, &path)) {
        Some(same) => Place::In(same.id),
        None => match kind_of(session, &device) {
            Kind::Instrument => devices
                .iter()
                .find(|device| kind_of(session, device) == Kind::Instrument)
                .map_or(Place::AfterMidiEffects, |instrument| Place::Instead(instrument.id)),
            Kind::MidiEffect => Place::AfterMidiEffects,
            _ => Place::Last,
        },
    };
    let name = Record::of(&device).map_or_else(|| device.name.clone(), |record| record.name);
    let last = session.preset_trial.replace(PresetTrial { track, place, device: Arc::new(device), source, name });
    if let Err(error) = session.update_player(None) {
        session.preset_trial = last;
        return Err(error);
    }
    session.preset_trials = session.preset_trials.wrapping_add(1);
    let mut out = answer(session);
    if let Some(missing) = value.get("file_missing") {
        out["file_missing"] = missing.clone();
    }
    Ok(out)
}

/// `preset.keep`: puts the preset being tried on the track, as one undo step.
pub(crate) fn keep(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let trial = session.preset_trial.clone().ok_or("no preset is being tried")?;
    crate::freeze_lock::refuse(&session.project, trial.track, "devices")?;
    let before = session.project.clone();
    let midi_effects = session.midi_effects_on(trial.track);
    let kept = trial
        .put(&mut session.project, midi_effects)
        .ok_or_else(|| CommandError::from("the track or the device the preset was tried on is gone"))
        .and_then(|path| {
            crate::devices::follow_instruments(session, &before);
            session.project.assign_ids()?;
            session.project.drop_lost_mappings();
            session.project.validate().map_err(|errors| {
                CommandError::new(format!("keeping the preset would leave an invalid project: {errors:?}"))
            })?;
            Ok(path)
        });
    let path = match kept {
        Ok(path) => path,
        Err(error) => {
            session.project = before;
            return Err(error);
        }
    };
    session.preset_trial = None;
    session.preset_trials = session.preset_trials.wrapping_add(1);
    crate::devices::remember_removed_modulations(session, &before);
    session.push_undo(before);
    session.history.changes = session.history.changes.wrapping_add(1);
    session.update_player(None)?;
    Ok(json!({ "kept": true, "track": trial.track.0, "device": shown_path(&path), "name": trial.name }))
}

/// `preset.endTry`: ends the trial; the track sounds as it did.
pub(crate) fn end(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let ended = session.preset_trial.take().is_some();
    if ended {
        session.preset_trials = session.preset_trials.wrapping_add(1);
        session.update_player(None)?;
    }
    Ok(json!({ "ended": ended }))
}

/// `preset.tryState`: the preset being tried.
pub(crate) fn state(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(answer(session))
}

fn answer(session: &Session) -> Value {
    let Some(tried) = session.tried_preset() else { return json!({ "active": false }) };
    let mut out = json!({
        "active": true, "track": tried.track.0, "device": shown_path(&tried.path), "name": tried.name,
    });
    match &tried.source {
        PresetSource::Stock(key) => out["stock"] = json!(key),
        source => out["preset"] = json!(source.path(session.library_base()).map(|path| path.display().to_string())),
    }
    out
}

/// A device's place as commands take it: its index, or a path through groups as text.
fn shown_path(path: &[usize]) -> Value {
    match path {
        [index] => json!(index),
        path => json!(path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")),
    }
}

/// Keeps the preset being tried when a command names the device it plays in: changing a value of
/// what is heard changes that, so it is put on the track first, in an undo step of its own.
pub(crate) fn keep_if_named(session: &mut Session, params: &Value) -> Result<(), CommandError> {
    let Some(tried) = session.tried_preset() else { return Ok(()) };
    if track_or_main_id(&session.project, params).ok() != Some(tried.track) {
        return Ok(());
    }
    let Some(devices) = session.devices_with_trial(tried.track) else { return Ok(()) };
    if device_path(&devices, params, "device").is_ok_and(|path| path.starts_with(&tried.path)) {
        keep(session, &Value::Null)?;
    }
    Ok(())
}
