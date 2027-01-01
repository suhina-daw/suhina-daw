// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Trying a preset on a track (docs/spec/presets.md › Trying a preset): the engine plays the
//! track with the preset, while the project, its undo history and what is saved keep the old
//! sound. Keeping it is one undo step.

use std::sync::Arc;

use serde_json::{Value, json};
use suhina_model::{Device, DeviceId, Project, TrackId, device_at, device_at_mut, walk_devices};

use crate::commands::{Args, track_or_main_id};
use crate::device_groups::{Kind, device_path, kind_of, position_path};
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
    /// The devices of the trial that are folded, where the project has none of that id.
    folded: Vec<DeviceId>,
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
        let path = self.place_in(project, midi_effects)?;
        project.collapsed_devices.extend(&self.folded);
        project.collapsed_devices.sort_unstable_by_key(|device| device.0);
        Some(path)
    }

    fn place_in(&self, project: &mut Project, midi_effects: usize) -> Option<Vec<usize>> {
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
    pub fn devices_with_trial(&self, track: TrackId) -> Option<Vec<Device>> {
        self.preset_trial.as_ref().filter(|trial| trial.track == track)?;
        self.project_with_trial()?.channel_of_track(track).map(|channel| channel.devices.clone())
    }

    /// The project as a view shows it while a preset is tried: with the tried device, except where
    /// it is heard before devices of the project. It is not shown there until it is kept, so each
    /// device shown has the place it has in the project, wherever it is named by it.
    pub fn shown_with_trial(&self) -> Option<Project> {
        let tried = self.tried_preset()?;
        let own = self.project.channel_of_track(tried.track)?.devices.len();
        let adds = matches!(self.preset_trial.as_ref()?.place, Place::AfterMidiEffects);
        if adds && tried.path.first().is_some_and(|at| *at < own) { None } else { self.project_with_trial() }
    }

    /// The project as it is heard while a preset is tried on it; `None` otherwise.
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

    /// Offer a second position only when a normal trial would replace an existing effect.
    pub fn can_try_another(&self, track: TrackId, id: &str) -> bool {
        self.project.track(track).is_none_or(|t| !t.frozen)
            && suhina_device_registry::info(id).is_some_and(|info| info.role == suhina_device_api::Role::Effect)
            && self
                .project
                .channel_of_track(track)
                .is_some_and(|channel| same_device(&channel.devices, None, id).is_some())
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

/// `preset.try {track, device?, append?, preset?, stock?}`: plays a preset on a track without changing the
/// project. While one is being tried, moves the trial to this preset.
pub(crate) fn begin(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let track = track_or_main_id(&session.project, params)?;
    crate::freeze_lock::refuse(&session.project, track, "devices")?;
    let append = args.flag("append")?;
    if append && args.has("device") {
        return Err("choose either an existing device or append".into());
    }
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
    // Its ids are ones no tried preset had, so the engine never takes one device for another. The
    // project's own counter is left alone: it is saved.
    session.project.next_id = before.next_id.max(session.trial_ids);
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
    session.trial_ids = session.trial_ids.max(counter);

    let id = preset_device_id(&device).ok_or("only a built-in device's or a drum kit's preset can be tried")?;
    let devices = &session.project.channel_of_track(track).ok_or("the track has no mixer channel")?.devices;
    let place = if append {
        if kind_of(session, &device) != Kind::Effect {
            return Err("only audio effects can be tried at the end of the chain".into());
        }
        Place::Last
    } else if let Some(same) = same_device(devices, selected.as_deref(), id).and_then(|path| device_at(devices, &path))
    {
        Place::In(same.id)
    } else {
        match kind_of(session, &device) {
            Kind::Instrument => devices
                .iter()
                .find(|device| kind_of(session, device) == Kind::Instrument)
                .map_or(Place::AfterMidiEffects, |instrument| Place::Instead(instrument.id)),
            Kind::MidiEffect => Place::AfterMidiEffects,
            Kind::Effect => Place::Last,
        }
    };
    let name = Record::of(&device).map_or_else(|| device.name.clone(), |record| record.name);
    let last = session.preset_trial.replace(PresetTrial {
        track,
        place,
        device: Arc::new(device),
        source,
        name,
        folded: Vec::new(),
    });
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

/// A tried preset put on the track for a command that changes it, until it is known whether the
/// command goes through.
pub(crate) struct Kept {
    before: Project,
    trial: PresetTrial,
}

/// Puts the tried preset on the track; where it is then. No undo step is made and the player is
/// not told: [`Kept::settle`] or [`Kept::take_back`] ends it.
fn put(session: &mut Session) -> Result<(Kept, Vec<usize>), CommandError> {
    let trial = session.preset_trial.clone().ok_or("no preset is being tried")?;
    crate::freeze_lock::refuse(&session.project, trial.track, "devices")?;
    let before = session.project.clone();
    let midi_effects = session.midi_effects_on(trial.track);
    let path = trial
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
    match path {
        Ok(path) => {
            session.preset_trial = None;
            session.preset_trials = session.preset_trials.wrapping_add(1);
            Ok((Kept { before, trial }, path))
        }
        Err(error) => {
            session.project = before;
            Err(error)
        }
    }
}

impl Kept {
    /// Makes keeping the preset an undo step of its own. The caller tells the player.
    pub(crate) fn settle(self, session: &mut Session) {
        crate::devices::remember_removed_modulations(session, &self.before);
        session.push_undo(self.before);
        session.history.changes = session.history.changes.wrapping_add(1);
    }

    /// The command was refused or changed nothing: the preset is tried on, and the project is as
    /// it was.
    pub(crate) fn take_back(self, session: &mut Session) {
        session.project = self.before;
        session.preset_trial = Some(self.trial);
        session.preset_trials = session.preset_trials.wrapping_add(1);
    }
}

/// `preset.keep`: puts the preset being tried on the track, as one undo step.
pub(crate) fn keep(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let (kept, path) = put(session)?;
    let (track, name) = (kept.trial.track, kept.trial.name.clone());
    kept.settle(session);
    session.update_player(None)?;
    Ok(json!({ "kept": true, "track": track.0, "device": shown_path(&path), "name": name }))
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
    let heard = session.devices_with_trial(tried.track).unwrap_or_default();
    if let Some(device) = device_at(&heard, &tried.path) {
        out["device_id"] = json!(device.id.0);
    }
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

/// Whether a command's parameters name the device being tried, or one in it.
///
/// An index names the project's own device, as `track.devices` gives it, even while a tried
/// instrument stands before it; the tried device is named by its id there. Where the project has
/// no such device, an index is the one heard.
fn names_tried(session: &Session, params: &Value) -> bool {
    let Some(tried) = session.tried_preset() else { return false };
    if track_or_main_id(&session.project, params).ok() != Some(tried.track) {
        return false;
    }
    let Some(own) = session.project.channel_of_track(tried.track).map(|channel| &channel.devices) else { return false };
    let Some(heard) = session.devices_with_trial(tried.track) else { return false };
    let shifted = session.preset_trial.as_ref().is_some_and(|trial| trial.place == Place::AfterMidiEffects);
    let device = |value: &Value| {
        let named = json!({ "device": value });
        !(shifted && device_path(own, &named, "device").is_ok())
            && [&heard, own]
                .into_iter()
                .any(|devices| device_path(devices, &named, "device").is_ok_and(|path| path.starts_with(&tried.path)))
    };
    // A place in the tried device: a branch of a kit.
    let place = |key: &str| {
        let inside = |(parent, _): (Vec<usize>, usize)| parent.starts_with(&tried.path);
        !(shifted && matches!(position_path(own, params, key), Ok(Some(_))))
            && position_path(&heard, params, key).is_ok_and(|place| place.is_some_and(inside))
    };
    params.get("device").is_some_and(device)
        || params.get("devices").and_then(Value::as_array).is_some_and(|devices| devices.iter().any(device))
        || ["position", "to"].into_iter().any(place)
}

/// What an edit that names the tried device does with the trial.
pub(crate) enum Edit {
    /// It runs on the project as it is.
    Runs,
    /// It changes what is heard, so the preset is put on the track for it.
    Keeps(Box<Kept>),
    /// It was about the tried device alone, and is done.
    Done(Value),
}

/// A removal's parameters with a tried instrument, named by the id it is tried with, named as the
/// project's instrument it plays in place of; `None` when there is nothing to say otherwise.
pub(crate) fn removes_original(session: &Session, id: &str, params: &Value) -> Option<Value> {
    if !matches!(id, "device.remove" | "device.removeMany") {
        return None;
    }
    let trial = session.preset_trial.as_ref()?;
    let Place::Instead(original) = trial.place else { return None };
    if track_or_main_id(&session.project, params).ok() != Some(trial.track) {
        return None;
    }
    let mut out = params.clone();
    let one = |value: &mut Value| {
        if value["id"].as_u64() == Some(u64::from(trial.device.id.0)) {
            *value = json!({ "id": original.0 });
        }
    };
    out.get_mut("device").into_iter().for_each(one);
    out.get_mut("devices").and_then(Value::as_array_mut).into_iter().flatten().for_each(one);
    (out != *params).then_some(out)
}

/// Before the edit `id` runs: one that changes the tried device keeps the preset, since what is
/// heard is what the person changes. Folding its panel does not, and taking it away takes away
/// the device of the project that it plays in.
pub(crate) fn before_edit(session: &mut Session, id: &str, params: &Value) -> Result<Edit, CommandError> {
    if !names_tried(session, params) {
        return Ok(Edit::Runs);
    }
    let place = session.preset_trial.as_ref().map(|trial| trial.place);
    let removes = matches!(id, "device.remove" | "device.removeMany");
    match (id, place) {
        // The project's own device is there under the same name: undoing brings that one back.
        (_, Some(Place::In(_) | Place::Instead(_))) if removes && names_own(session, params) => Ok(Edit::Runs),
        // The project has no such device: the trial is all there is to take away.
        (_, Some(Place::AfterMidiEffects | Place::Last)) if removes && names_only_top(session, params) => {
            let name = session.tried_preset().map(|tried| tried.name);
            end(session, &Value::Null)?;
            Ok(Edit::Done(json!({ "removed": name })))
        }
        ("device.setCollapsed", Some(_)) => fold(session, params),
        // The project has no such device: the trial is all there is to take away or fold.
        _ => Ok(Edit::Keeps(Box::new(put(session)?.0))),
    }
}

/// `device.setCollapsed` of the tried device, or of one in it: a device the project has is folded
/// there, and one that is only heard is folded in the trial.
fn fold(session: &mut Session, params: &Value) -> Result<Edit, CommandError> {
    let collapsed = Args::new(params).bool("collapsed")?;
    let track = track_or_main_id(&session.project, params)?;
    let heard = session.devices_with_trial(track).unwrap_or_default();
    let path = device_path(&heard, params, "device")?;
    let id = device_at(&heard, &path).ok_or("the device is missing")?.id;
    if session.project.device_place(id).is_some() {
        return Ok(Edit::Runs);
    }
    if let Some(trial) = &mut session.preset_trial {
        trial.folded.retain(|folded| *folded != id);
        if collapsed {
            trial.folded.push(id);
        }
    }
    session.preset_trials = session.preset_trials.wrapping_add(1);
    Ok(Edit::Done(json!({ "device": shown_path(&path), "collapsed": collapsed })))
}

/// The places `params.device` or `params.devices` name in `devices`.
fn named_paths(devices: &[Device], params: &Value) -> Option<Vec<Vec<usize>>> {
    let one = params.get("device").into_iter();
    let named = one.chain(params.get("devices").and_then(Value::as_array).into_iter().flatten());
    named.map(|value| device_path(devices, &json!({ "device": value }), "device").ok()).collect()
}

/// Whether every device named is one the project has too, and none is inside the tried one.
fn names_own(session: &Session, params: &Value) -> bool {
    let Some(tried) = session.tried_preset() else { return false };
    let own = session.project.channel_of_track(tried.track).and_then(|c| named_paths(&c.devices, params));
    own.is_some_and(|paths| paths.iter().all(|path| *path == tried.path || !path.starts_with(&tried.path)))
}

/// Whether the tried device itself is all that is named.
fn names_only_top(session: &Session, params: &Value) -> bool {
    let Some(tried) = session.tried_preset() else { return false };
    let heard = session.devices_with_trial(tried.track).and_then(|devices| named_paths(&devices, params));
    heard.is_some_and(|paths| paths.iter().all(|path| *path == tried.path))
}

/// Runs `save`, which writes the device `params` name as a preset, with the tried preset on the
/// track when that is the device; it stays there only when the save went through.
pub(crate) fn kept_for(
    session: &mut Session,
    params: &Value,
    save: impl FnOnce(&mut Session) -> Result<Value, CommandError>,
) -> Result<Value, CommandError> {
    if !names_tried(session, params) {
        return save(session);
    }
    let (kept, _) = put(session)?;
    match save(session) {
        Ok(saved) => {
            kept.settle(session);
            session.update_player(None)?;
            Ok(saved)
        }
        Err(error) => {
            kept.take_back(session);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use suhina_model::{Branch, DeviceKind, MAX_DRUM_PADS};

    use super::*;

    /// The amp or cabinet on a pad is heard while the kit is tried, not only once it is kept.
    #[test]
    fn a_tried_kits_own_files_are_loaded() {
        let dir = std::env::temp_dir().join(format!("suhina-trial-kit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sounds")).unwrap();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(dir.join("Sounds/cab.wav"), spec).unwrap();
        (0..64).for_each(|i| wav.write_sample(if i == 0 { 9000i16 } else { 0 }).unwrap());
        wav.finalize().unwrap();
        let mut cab = Device::new("Cab", DeviceKind::Builtin("nam-cab-loader".into()));
        cab.state = Some(b"Sounds/cab.wav".to_vec().into());
        let mut pads: Vec<Branch> =
            (0..MAX_DRUM_PADS).map(|i| Branch::pad(format!("Pad {}", i + 1), i as u8)).collect();
        let sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
        pads[0].devices = vec![sampler, cab];
        let preset = dir.join("Kit.drum-kit.preset.suhina");
        let kit = suhina_project_file::group_preset_json(&Device::drum_kit("Kit", pads), "Kit").unwrap();
        std::fs::write(&preset, kit).unwrap();

        let mut session = Session::new(crate::blank_project());
        session.set_library_base(dir.clone());
        assert!(session.device_file_paths().is_empty());
        session.execute("preset.try", &json!({ "track": 1, "preset": preset.display().to_string() })).unwrap();
        let tried = session.device_file_paths();
        assert_eq!(tried.keys().collect::<Vec<_>>(), ["Sounds/cab.wav"]);
        session.execute("preset.keep", &json!({})).unwrap();
        assert_eq!(session.device_file_paths(), tried, "keeping it loads nothing more");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
