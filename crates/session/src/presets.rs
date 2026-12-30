// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which preset a device holds and whether it has been changed since, and saving a device as one
//! of the person's own presets (docs/spec/presets.md, docs/decisions/0046-preset-collections.md).

use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use suhina_model::{Device, DeviceKind, TrackId, device_at, device_at_mut};

use crate::commands::{Args, device_channel_read, track_or_main_id};
use crate::device_groups::device_path;
use crate::{CommandError, Session};

/// The most a device's record of its preset may take, so a project's is never read unbounded.
const MAX_RECORD_BYTES: usize = 8 * 1024;

/// The device folder of a drum kit's presets, and the id its presets name.
pub(crate) const DRUM_KIT: &str = "drum-kit";

/// Where a preset is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PresetSource {
    /// A preset that ships with Suhina, by its key.
    Stock(String),
    /// A preset file in the library, by its place below `Presets/`, with forward slashes.
    Library(String),
    /// A preset file somewhere else, by its path.
    File(PathBuf),
}

impl PresetSource {
    /// The preset file at `path`: by its place in the library at `base` when it is there.
    pub(crate) fn of_file(base: Option<&Path>, path: &Path) -> Self {
        let path = crate::files::absolute(path);
        match base.and_then(|base| preset_place(base, &path)) {
            Some(place) => Self::Library(place),
            None => Self::File(path),
        }
    }

    /// The preset's file, for one that is a file. A place that leads out of `Presets/` has none.
    pub fn path(&self, base: Option<&Path>) -> Option<PathBuf> {
        match self {
            Self::Stock(_) => None,
            Self::Library(place) => place_path(base?, place),
            Self::File(path) => Some(path.clone()),
        }
    }
}

/// `path`'s place below the `Presets` folder of the library at `base`, with forward slashes.
pub(crate) fn preset_place(base: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(base.join("Presets")).ok()?;
    let parts: Option<Vec<&str>> = relative
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    parts.filter(|parts| !parts.is_empty()).map(|parts| parts.join("/"))
}

/// The file a `place` below `Presets/` names; `None` for a place that is no plain relative path,
/// so nothing a file says can lead out of the folder.
pub(crate) fn place_path(base: &Path, place: &str) -> Option<PathBuf> {
    let mut path = base.join("Presets");
    for part in place.split('/') {
        // A backslash or a colon would mean something else on Windows than here.
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':', '\0']) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// What a device keeps about the preset it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) source: PresetSource,
    pub(crate) name: String,
    /// The device's [`fingerprint`] when it took the preset.
    pub(crate) sound: String,
}

impl Record {
    /// What `device` recorded; `None` when it holds no preset or the record cannot be read.
    pub(crate) fn of(device: &Device) -> Option<Self> {
        let data = device.preset_data().filter(|data| data.len() <= MAX_RECORD_BYTES)?;
        let value: Value = serde_json::from_slice(data).ok()?;
        let text = |key: &str| value[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let source = match (text("stock"), text("preset"), text("file")) {
            (Some(key), None, None) => PresetSource::Stock(key),
            (None, Some(place), None) => PresetSource::Library(place),
            (None, None, Some(path)) => PresetSource::File(path.into()),
            _ => return None,
        };
        Some(Self { source, name: text("name")?, sound: text("sound")? })
    }

    fn write(&self) -> Option<Vec<u8>> {
        let (key, place) = match &self.source {
            PresetSource::Stock(key) => ("stock", key.clone()),
            PresetSource::Library(place) => ("preset", place.clone()),
            PresetSource::File(path) => ("file", path.to_str()?.to_owned()),
        };
        let bytes = serde_json::to_vec(&json!({ key: place, "name": self.name, "sound": self.sound })).ok()?;
        (bytes.len() <= MAX_RECORD_BYTES).then_some(bytes)
    }
}

/// Records on `device` that it holds the preset `name` from `source`, as it sounds now.
pub(crate) fn remember(device: &mut Device, source: PresetSource, name: &str) {
    let data = fingerprint(device).and_then(|sound| Record { source, name: name.trim().to_owned(), sound }.write());
    device.set_preset_data(data);
}

/// Records the preset a `device.add` or `track.add` call names on the `device` it made.
pub(crate) fn remember_added(session: &Session, params: &Value, device: &mut Device, name: &str) {
    let args = Args::new(params);
    let source = match (args.raw_str("stock"), args.raw_str("preset")) {
        (Some(key), _) => PresetSource::Stock(key.to_owned()),
        // A voice of a bank is not a file of its own.
        (None, Some(path)) if !path.to_lowercase().ends_with(".syx") => {
            PresetSource::of_file(session.library_base(), Path::new(path))
        }
        _ => return,
    };
    remember(device, source, name);
}

/// The preset id of the devices a preset can be saved from: a built-in device's own, or the drum
/// kit's.
pub(crate) fn preset_device_id(device: &Device) -> Option<&str> {
    match &device.kind {
        DeviceKind::Builtin(id) => Some(id),
        _ if device.as_group().is_some_and(|group| group.drum_kit) => Some(DRUM_KIT),
        _ => None,
    }
}

/// What a preset of `device` would hold, as a digest: two devices with the same one sound the same.
/// Only values that differ from the device's defaults count, so a parameter added to a device
/// later does not make it look changed. `None` for a device no preset is saved from.
pub(crate) fn fingerprint(device: &Device) -> Option<String> {
    let mut hash = Sha256::new();
    match &device.kind {
        DeviceKind::Builtin(id) => {
            let info = suhina_device_registry::info(id)?;
            hash.update(id.as_bytes());
            let mut values: Vec<(&str, f64)> = info
                .params
                .iter()
                .filter_map(|param| {
                    let set = device.params.iter().rev().find(|p| p.id == param.id)?;
                    let value = param.clamp(set.value);
                    (value != param.default).then_some((&*param.id, value))
                })
                .collect();
            values.sort_by_key(|(id, _)| *id);
            for (id, value) in values {
                hash.update([0]);
                hash.update(id.as_bytes());
                hash.update([0]);
                hash.update(value.to_le_bytes());
            }
            // The file a device runs, by its name: where it lies is this computer's.
            if suhina_device_registry::is_file_device(id)
                && let Some(file) = device.state.as_deref().and_then(|state| std::str::from_utf8(state).ok())
            {
                hash.update([1]);
                hash.update(file_name(file).as_bytes());
            }
            // An Instrument preset holds its model and which source it plays, not where that is.
            if id == "instrument" {
                for extension in device.extensions.0.iter().filter(|e| !is_bookkeeping(e)) {
                    hash.update([2]);
                    hash.update(extension.key.as_bytes());
                    hash.update([0]);
                    hash.update(&extension.data);
                }
            }
        }
        _ if device.as_group().is_some_and(|group| group.drum_kit) => {
            let mut plain = device.copied();
            plain.name = "Drum Kit".into();
            suhina_model::visit_devices_mut(std::slice::from_mut(&mut plain), &mut |inner| {
                inner.extensions.0.retain(|e| !is_bookkeeping(e));
                if let Some(name) = inner.sample_file().map(|file| file_name(file).to_owned()) {
                    inner.set_sample_file(&name);
                }
            });
            hash.update(suhina_project_file::group_preset_json(&plain, "Drum Kit").ok()?);
        }
        _ => return None,
    }
    Some(hash.finalize().iter().take(16).map(|byte| format!("{byte:02x}")).collect())
}

/// Whether an extension of a device says something about the device rather than its sound.
fn is_bookkeeping(extension: &suhina_model::Extension) -> bool {
    extension.format == "suhina"
        && [Device::PRESET, Device::PRESET_OF, Device::PARAMETER_MAP].contains(&extension.key.as_str())
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The preset a device holds, as its header shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldPreset {
    pub source: PresetSource,
    pub name: String,
    /// The device sounds other than the preset it took.
    pub changed: bool,
    /// It is one of the person's own presets and its file is there, so it can be updated.
    pub own: bool,
}

impl Session {
    /// The preset the device at `path` on `track` holds, if it holds one. Looks at the preset's
    /// file, so a view asks when something changed rather than every frame.
    pub fn held_preset(&self, track: TrackId, path: &[usize]) -> Option<HeldPreset> {
        let device = device_at(&self.project.channel_of_track(track)?.devices, path)?;
        self.held_preset_of(device)
    }

    /// [`Session::held_preset`] of a device at hand.
    pub fn held_preset_of(&self, device: &Device) -> Option<HeldPreset> {
        let Record { source, name, sound } = Record::of(device)?;
        let changed = fingerprint(device).is_none_or(|now| now != sound);
        let own = self.own_preset(&source).is_some_and(|preset| Some(preset.device) == preset_device_id(device));
        Some(HeldPreset { source, name, changed, own })
    }

    /// Lets the devices that hold the preset `old` hold `new`, its file's new place. Not an edit:
    /// the devices are as they were.
    pub(crate) fn follow_preset_file(&mut self, old: &PresetSource, new: &PresetSource) {
        let mut followed = false;
        for channel in &mut self.project.channels {
            suhina_model::visit_devices_mut(&mut channel.devices, &mut |device| {
                let Some(mut record) = Record::of(device).filter(|record| record.source == *old) else { return };
                record.source = new.clone();
                if let Some(path) = new.path(Some(Path::new(""))) {
                    let name = shown(&path);
                    if device.name == record.name {
                        device.name.clone_from(&name);
                    }
                    record.name = name;
                }
                device.set_preset_data(record.write());
                followed = true;
            });
        }
        // Unsaved, and no undo step: the devices sound as they did.
        if followed {
            self.history.changes = self.history.changes.wrapping_add(1);
        }
    }

    /// The person's own preset `source` names, when its file is there.
    fn own_preset(&self, source: &PresetSource) -> Option<crate::UserPreset> {
        let base = self.library_base()?;
        matches!(source, PresetSource::Library(_)).then_some(())?;
        crate::user_preset(base, &source.path(Some(base))?).ok()
    }

    /// The name of the own preset for `device` that has `name` already.
    pub fn own_preset_called(&self, device: &Device, name: &str) -> Option<String> {
        self.own_preset_named(preset_device_id(device)?, name).map(|path| shown(&path))
    }

    /// The own preset of the device `id` called `name`, whatever the case of its letters: the
    /// file systems of Windows and macOS keep one file for both.
    pub fn own_preset_named(&self, id: &str, name: &str) -> Option<PathBuf> {
        let name = name.trim().to_lowercase();
        crate::user_presets(self.library_base()?)
            .into_iter()
            .find(|(device, _, stem)| *device == id && stem.to_lowercase() == name)
            .map(|(_, path, _)| path)
    }
}

/// The device a command names, with the track it is on and its place there.
fn named_device(session: &Session, params: &Value) -> Result<(TrackId, Vec<usize>, Device), CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let devices = &device_channel_read(session, params)?.devices;
    let path = device_path(devices, params, "device")?;
    let device = device_at(devices, &path).ok_or("the device is missing")?.clone();
    Ok((track, path, device))
}

/// `device.savePreset`: saves the device as one of the person's own presets, which it holds from
/// then on. A name in use is refused unless `replace`. Not an undo step: stepping the project back
/// must not take a saved preset away.
pub(crate) fn save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = suhina_device_registry::check_preset_name(Args::new(params).text("name")?)?.to_owned();
    crate::preset_trial::keep_if_named(session, params)?;
    let (track, path, device) = named_device(session, params)?;
    let id = preset_device_id(&device).ok_or("a preset is saved from a built-in device or a drum kit")?;
    let taken = session.own_preset_named(id, &name);
    if let Some(taken) = &taken
        && !Args::new(params).flag("replace")?
    {
        return Err(
            format!("you already have a preset called {}; give another name or replace it", shown(taken)).into()
        );
    }
    write(session, params, &track, &path, taken.as_deref())
}

/// `device.updatePreset`: writes the device's sound into the own preset it holds, and keeps what
/// the preset says about itself.
pub(crate) fn update(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    crate::preset_trial::keep_if_named(session, params)?;
    let (track, path, device) = named_device(session, params)?;
    let held = session.held_preset_of(&device).ok_or("the device holds no preset")?;
    if !held.own {
        return Err(match held.source {
            PresetSource::Stock(_) => format!("{} ships with Suhina and is not changed; save it as new", held.name),
            _ => format!("{} is not one of your presets, or its file is missing; save it as new", held.name),
        }
        .into());
    }
    let target = held.source.path(session.library_base()).ok_or("the preset's file is missing")?;
    write(session, params, &track, &path, Some(&target))
}

/// Writes the device at `path` as a preset, over `target` when there is one, whose details are
/// kept, and records on the device that it holds it.
fn write(
    session: &mut Session,
    params: &Value,
    track: &TrackId,
    path: &[usize],
    target: Option<&Path>,
) -> Result<Value, CommandError> {
    let mut params = params.clone();
    if let Some(target) = target {
        params["name"] = json!(shown(target));
    }
    let mut saved = crate::devices::save_preset(session, &params, target)?;
    let file = PathBuf::from(saved["preset"].as_str().ok_or("the preset was not saved")?);
    let name = saved["name"].as_str().unwrap_or_default().to_owned();
    let source = PresetSource::of_file(session.library_base(), &file);
    let channel = session.project.channel_of_track_mut(*track).ok_or("the track has no mixer channel")?;
    let device = device_at_mut(&mut channel.devices, path).ok_or("the device is missing")?;
    if device.preset_of().is_none() {
        let own = match &device.kind {
            DeviceKind::Builtin(id) => suhina_device_registry::info(id).map(|info| info.name.to_string()),
            _ => Some("Drum Kit".to_owned()),
        };
        device.set_preset_of(&own.unwrap_or_default());
    }
    device.name = crate::devices::preset_device_name(&name, &device.name);
    remember(device, source, &name);
    session.history.changes = session.history.changes.wrapping_add(1);
    saved["replaced"] = json!(target.is_some());
    Ok(saved)
}

/// What a preset says about itself besides its name, by its field in the file.
const DETAILS: [&str; 4] = ["author", "artist", "description", "tags"];

/// The preset file `bytes` with the details of the preset at `over`, which it replaces.
pub(crate) fn with_details_of(bytes: Vec<u8>, over: Option<&Path>) -> Result<Vec<u8>, CommandError> {
    let Some(over) = over else { return Ok(bytes) };
    let unread = |why: String| CommandError::new(format!("the preset to replace could not be read: {why}"));
    let max = suhina_project_file::MAX_GROUP_PRESET_BYTES;
    let old = suhina_fs::read_plain(over, max).map_err(|e| unread(e.message(over, max)))?;
    let old: Value = serde_json::from_slice(&old).map_err(|e| unread(e.to_string()))?;
    let mut new: Value = serde_json::from_slice(&bytes).map_err(|e| CommandError::new(e.to_string()))?;
    for field in DETAILS {
        if let Some(value) = old.get(field) {
            new[field] = value.clone();
        }
    }
    let mut bytes = serde_json::to_vec_pretty(&new).map_err(|e| CommandError::new(e.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// A preset file's name as the browser shows it: what is before `.<device>.preset.suhina`.
pub(crate) fn shown(path: &Path) -> String {
    let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = file.strip_suffix(".preset.suhina").unwrap_or(&file);
    stem.rsplit_once('.').map_or(stem, |(name, _)| name).trim().to_owned()
}

/// `device.presetState`: the preset the device holds.
pub(crate) fn state(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (_, _, device) = named_device(session, params)?;
    let can_save = preset_device_id(&device).is_some();
    Ok(match session.held_preset_of(&device) {
        None => json!({ "name": Value::Null, "changed": false, "can_update": false, "can_save": can_save }),
        Some(held) => {
            let mut out = json!({
                "name": held.name, "changed": held.changed, "can_update": held.own && held.changed,
                "can_save": can_save,
            });
            match &held.source {
                PresetSource::Stock(key) => out["stock"] = json!(key),
                source => {
                    out["preset"] = json!(source.path(session.library_base()).map(|path| path.display().to_string()));
                }
            }
            out
        }
    })
}
