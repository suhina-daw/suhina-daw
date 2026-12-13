// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum kit presets: a kit's device group saved into the library and added back as a kit
//! (`docs/spec/drum-kit.md` › Presets). The file is the group preset format of
//! `docs/spec/device-groups.md`, written without the source's ids; loading it gives the kit new
//! ones. The samples are written by the file each pad plays from and decoded as the kit is
//! added; a missing one leaves its pad silent and is named in the result.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_model::{Device, DeviceKind, TrackId, device_at};

use crate::commands::{Args, device_channel_read, track_or_main_id};
use crate::device_groups::{self, Kind, container_mut, path_value, position_path};
use crate::{CommandError, Session};

/// The folder a saved kit goes into under the library: `Presets/drum-kit`.
const KIT_PRESET_FOLDER: &str = "drum-kit";
/// The end of a kit preset's file name, after the preset's name.
const KIT_PRESET_SUFFIX: &str = ".drum-kit.preset.suhina";

/// A kit preset's file name: `<name>.drum-kit.preset.suhina`.
pub(crate) fn preset_file_name(name: &str) -> String {
    format!("{name}{KIT_PRESET_SUFFIX}")
}

/// Reads the drum kit preset at `path`, or `None` when the file is another kind of preset. A
/// malformed or oversized group preset is refused before the project changes; at most the cap
/// and one byte are read, so a large file of another kind is left to its own reader.
pub(crate) fn read(path: &Path) -> Result<Option<Device>, CommandError> {
    let cap = suhina_project_file::MAX_GROUP_PRESET_BYTES as u64;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(cap + 1).read_to_end(&mut data))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    suhina_project_file::read_group_preset(&data).map_err(|e| CommandError::new(format!("{}: {e}", path.display())))
}

/// Fills `out` with the files a pad's Sampler reads: the file the preset stores, or its own
/// relative name when an older file has no absolute one, made absolute as the add reads it.
fn sample_files(device: &Device, out: &mut Vec<PathBuf>) {
    for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(device)) {
        if let Some(file) = inner
            .sample_absolute_file()
            .map(|file| crate::files::absolute(Path::new(file)))
            .or_else(|| inner.sample_file().map(|file| crate::files::absolute(Path::new(file))))
        {
            out.push(file);
        }
    }
}

/// The audio files and Faust sources a drum kit preset reads from disk, or an empty list for
/// another preset: its pads' samples and Faust sources, made absolute as the add reads them.
/// The automation server confines these paths to an agent's read root before `device.add` or
/// `track.add` runs them; the desktop user's own commands do not pass through that check.
pub fn group_preset_audio_files(path: &Path) -> Result<Vec<PathBuf>, CommandError> {
    let Some(device) = read(path)? else { return Ok(Vec::new()) };
    let mut files = Vec::new();
    sample_files(&device, &mut files);
    for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(&device)) {
        if let DeviceKind::Faust { path } = &inner.kind {
            files.push(crate::files::absolute(Path::new(path)));
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// The regular sample files a drum kit preset reads, for a frontend that decodes them on a
/// worker before `device.add`; a missing or non-regular path is left to the add's missing list.
pub fn group_preset_sample_files(path: &Path) -> Result<Vec<PathBuf>, CommandError> {
    let Some(device) = read(path)? else { return Ok(Vec::new()) };
    let mut files = Vec::new();
    sample_files(&device, &mut files);
    files.retain(|file| file.is_file());
    files.sort();
    files.dedup();
    Ok(files)
}

impl Session {
    /// The files a drum kit preset's file-backed built-in devices read (a NAM model or a cab
    /// IR), resolved as [`Session::sync_device_files`] resolves them: a library-relative path
    /// joins the library, a project-relative one the project, a shipped key names no file. The
    /// automation server confines these paths, which are not in the preset's sample list, to an
    /// agent's read root.
    pub fn group_preset_device_files(&self, path: &Path) -> Result<Vec<PathBuf>, CommandError> {
        let Some(device) = read(path)? else { return Ok(Vec::new()) };
        let mut files = Vec::new();
        for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(&device)) {
            let Some((path, kind)) = crate::device_files::named_file(inner) else { continue };
            if path.starts_with("builtin:") {
                continue;
            }
            if let Some(file) = self.resolve_device_file(path) {
                files.push(file);
            }
            if let Some(legacy) = self.legacy_device_file(kind, path) {
                files.push(legacy);
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }
}

/// `device.savePreset` for a drum kit: writes the kit's device group into
/// `Presets/drum-kit/<name>.drum-kit.preset.suhina`, publishing the whole file at once as a
/// device preset does. The samples are referenced, not copied.
pub(crate) fn save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).text("name")?;
    let name = suhina_device_registry::check_preset_name(name).map_err(CommandError::new)?.to_owned();
    let track = track_or_main_id(&session.project, params)?;
    let (channel_id, path) = {
        let channel = device_channel_read(session, params)?;
        (channel.id, device_groups::device_path(&channel.devices, params, "device")?)
    };
    // A plug-in's editor changes its live state, not the open project's `Device::state`: save
    // the kit from the project as it is heard, so the preset restores the sound the user hears
    // now. The snapshot is a copy; the open project stays as it is.
    let snapshot =
        if track == TrackId::MAIN { session.project_as_heard() } else { session.project_as_heard_on(&[track]) };
    let channel = snapshot.channel(channel_id).ok_or("the track has no mixer channel")?;
    let device = device_at(&channel.devices, &path).ok_or("the device is missing")?;
    if !device.as_group().is_some_and(|group| group.drum_kit) {
        return Err("a kit preset is saved from a drum kit".into());
    }
    // Each pad's sample is written by the file it plays from now, so a sample a project names
    // relative to itself still opens from another project ([`Session::loaded_path`]).
    let mut saved = device.copied();
    suhina_model::visit_devices_mut(std::slice::from_mut(&mut saved), &mut |inner| {
        // A key names a channel of the source project; it does not travel between projects.
        // Leaving it in would make the saved kit fail to load elsewhere.
        inner.inputs.clear();
        let Some(file) = inner.sample_file().map(str::to_owned) else { return };
        if let Some(path) = session.loaded_path(&file, inner.sample_absolute_file()) {
            inner.set_sample_file(&path.display().to_string());
        }
    });
    let bytes = suhina_project_file::group_preset_json(&saved, &name).map_err(|e| CommandError::new(e.to_string()))?;
    let base = session.library_base().ok_or("the library's folder is not set")?;
    let folder = base.join("Presets").join(KIT_PRESET_FOLDER);
    if std::fs::create_dir_all(&folder).is_err() {
        return Err(format!("the library's {} folder could not be made", folder.display()).into());
    }
    let file_name = preset_file_name(&name);
    let target = folder.join(&file_name);
    let staging = folder.join(format!("{file_name}.suhina-new"));
    crate::files::stage_and_rename(&staging, &target, &bytes)
        .map_err(|e| CommandError::new(format!("{}: {e}", target.display())))?;
    Ok(json!({ "preset": target.display().to_string(), "name": name }))
}

/// Resolves each pad Sampler's sample against its stored path and absolute fallback, and points
/// a found sample at the absolute file the engine and decoder both name. A sample neither path
/// finds, or a path that is not a regular decodable file, is returned as the *stored* path so
/// `project.relinkFiles` can match it. The source project and the preset file are unchanged.
fn resolve_samples(session: &mut Session, device: &mut Device) -> Vec<String> {
    let mut missing = Vec::new();
    suhina_model::visit_devices_mut(std::slice::from_mut(device), &mut |inner| {
        let Some(stored) = inner.sample_file().map(str::to_owned) else { return };
        let paths =
            inner.sample_absolute_file().map(PathBuf::from).into_iter().chain(std::iter::once(PathBuf::from(&stored)));
        let mut found = None;
        for path in paths {
            let path = crate::files::absolute(&path);
            // A FIFO or a device would block or read beyond the audio the preset should name.
            if path.is_file() && session.decoded_audio(&path).is_ok() {
                found = Some(path);
                break;
            }
        }
        match found {
            Some(path) if path.display().to_string() != stored => inner.set_sample_file(&path.display().to_string()),
            Some(_) => {}
            None => missing.push(stored),
        }
    });
    missing.sort();
    missing.dedup();
    missing
}

/// Adds the kit `device` where `device.add`'s `position` says, or after the MIDI effects that
/// lead the chain; the chain rules and the device count are checked as for any device. The
/// kit's samples are decoded, and those that could not be read are named.
pub(crate) fn add(
    session: &mut Session,
    params: &Value,
    preset_path: &str,
    mut device: Device,
) -> Result<Value, CommandError> {
    let name = device.name.clone();
    device = device.copied();
    let missing = resolve_samples(session, &mut device);
    let at = if let Some(at) = device_groups::insert_into_group(session, params, device.clone())? {
        at
    } else {
        let default = if Args::new(params).value("position").is_none() {
            let devices = &device_channel_read(session, params)?.devices;
            Some(devices.iter().take_while(|d| device_groups::kind_of(session, d) == Kind::MidiEffect).count())
        } else {
            None
        };
        device_groups::edit_chain(session, params, |devices| {
            let (parent, index) = match position_path(devices, params, "position")? {
                Some(at) => at,
                None => (Vec::new(), default.unwrap_or(devices.len())),
            };
            let list = container_mut(devices, &parent).ok_or("the position is missing")?;
            list.insert(index, device.clone());
            let mut path = parent;
            path.push(index);
            Ok(path_value(&path))
        })?
    };
    let mut missing_plugins: Vec<String> = suhina_model::walk_devices(std::slice::from_ref(&device))
        .into_iter()
        .filter_map(|(_, inner)| {
            if !matches!(
                inner.kind,
                DeviceKind::Clap { .. }
                    | DeviceKind::Vst3 { .. }
                    | DeviceKind::Vst2 { .. }
                    | DeviceKind::Au { .. }
                    | DeviceKind::Au3 { .. }
            ) {
                return None;
            }
            let installed =
                session.plugins.env().is_some_and(|env| crate::plugins::device_plugin(&env.catalog, inner).is_some());
            (!installed).then(|| inner.plugin_name().to_owned())
        })
        .collect();
    missing_plugins.sort();
    missing_plugins.dedup();
    Ok(json!({
        "device": at,
        "name": name,
        "preset": preset_path,
        "missing": missing,
        "missing_plugins": missing_plugins,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use suhina_model::{Branch, ChannelId, DeviceInput, MAX_DRUM_PADS, SignalPoint, TapPoint, TrackId};
    use suhina_plugins::SavedState;

    #[test]
    fn a_kit_preset_saves_the_plugins_state_heard_now() {
        let mut project = crate::blank_project();
        let channel_id = project.track(TrackId(1)).and_then(|track| track.channel).unwrap();
        let mut pad = Branch::pad("Pad 1", 0);
        let mut plugin = Device::new("Plug", DeviceKind::Vst3 { id: "0123456789abcdef0123456789abcdef".into() });
        plugin.state = Some(vec![1].into());
        plugin.inputs = vec![DeviceInput {
            port: DeviceInput::KEY.to_owned(),
            source: SignalPoint::Channel { channel: ChannelId(2), tap: TapPoint::PostFx },
            gain: 1.0,
            enabled: true,
        }];
        pad.devices.push(plugin);
        let pads = (0..MAX_DRUM_PADS)
            .map(|i| if i == 0 { pad.clone() } else { Branch::pad(format!("Pad {}", i + 1), i as u8) })
            .collect();
        project
            .channels
            .iter_mut()
            .find(|channel| channel.id == channel_id)
            .unwrap()
            .devices
            .push(Device::drum_kit("Kit", pads));
        project.assign_ids().unwrap();
        let key = suhina_engine::plugin_devices(&project).first().unwrap().key;
        let mut session = Session::new(project);
        session.plugins.set_state_for_test(key, SavedState::from(vec![2]));
        let dir = std::env::temp_dir().join(format!("suhina-kit-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        session.set_library_base(dir.clone());
        session.execute("device.savePreset", &json!({ "track": 1, "device": 0, "name": "Kit" })).unwrap();
        let bytes = std::fs::read(dir.join("Presets/drum-kit/Kit.drum-kit.preset.suhina")).unwrap();
        let saved = suhina_project_file::read_group_preset(&bytes).unwrap().unwrap();
        let plugin = suhina_model::walk_devices(std::slice::from_ref(&saved))
            .into_iter()
            .find(|(_, device)| matches!(device.kind, DeviceKind::Vst3 { .. }))
            .unwrap()
            .1;
        assert_eq!(plugin.state.as_deref(), Some(&[2u8][..]), "the editor's state, not the old project state");
        assert!(plugin.inputs.is_empty(), "a source-project key is not saved into the kit");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
