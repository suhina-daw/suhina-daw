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
use crate::device_groups;
use crate::preset_folders;
use crate::{CommandError, Session};

/// The folder of kit presets under the library: `Presets/drum-kit`.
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
pub(crate) fn read(path: &Path) -> Result<Option<suhina_project_file::GroupPreset>, CommandError> {
    let cap = suhina_project_file::MAX_GROUP_PRESET_BYTES as u64;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(cap + 1).read_to_end(&mut data))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    suhina_project_file::read_group_preset(&data).map_err(|e| CommandError::new(format!("{}: {e}", path.display())))
}

/// The files a Sampler's stored reference and absolute reference name, ordered with the absolute
/// reference first and made absolute as the add reads them. The decoder tries them in this order
/// and may open any of them, so confinement and drop preparation must see all of them too.
fn sample_candidates(inner: &Device) -> Vec<PathBuf> {
    let Some(stored) = inner.sample_file() else { return Vec::new() };
    let mut out = Vec::new();
    for file in inner.sample_absolute_file().into_iter().chain(std::iter::once(stored)) {
        let path = crate::files::absolute(Path::new(file));
        if !out.contains(&path) {
            out.push(path);
        }
    }
    // An asset of a preset that moved into the User folder since the kit was saved.
    for moved in out.iter().filter_map(|path| suhina_media::moved_preset_asset(path)).collect::<Vec<_>>() {
        if !out.contains(&moved) {
            out.push(moved);
        }
    }
    out
}

/// Fills `out` with the files a pad's Sampler reads: every candidate the decoder may try, in the
/// order it tries them.
fn sample_files(device: &Device, out: &mut Vec<PathBuf>) {
    for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(device)) {
        for file in sample_candidates(inner) {
            if !out.contains(&file) {
                out.push(file);
            }
        }
    }
}

/// The audio files and Faust sources a drum kit preset reads from disk, or an empty list for
/// another preset: its pads' samples and Faust sources, made absolute as the add reads them.
/// The automation server confines these paths to an agent's read root before `device.add` or
/// `track.add` runs them; the desktop user's own commands do not pass through that check.
pub fn group_preset_audio_files(path: &Path) -> Result<Vec<PathBuf>, CommandError> {
    let Some(preset) = read(path)? else { return Ok(Vec::new()) };
    let mut files = Vec::new();
    sample_files(&preset.device, &mut files);
    for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(&preset.device)) {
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
    let Some(preset) = read(path)? else { return Ok(Vec::new()) };
    let mut files = Vec::new();
    sample_files(&preset.device, &mut files);
    files.retain(|file| file.is_file());
    files.sort();
    files.dedup();
    Ok(files)
}

/// A missing plug-in at the start of a pad (or of an instrument-leading group inside one) was
/// an instrument when the preset was saved: the pad's chain rule requires an instrument first.
/// Keep that role on the loaded device so the kit can load without the plug-in.
fn mark_missing_pad_instruments(device: &mut Device, session: &Session) {
    fn mark_branch(devices: &mut [Device], session: &Session) {
        let Some(slot) = devices.iter().position(|device| !crate::device_groups::device_is_midi_effect(device)) else {
            return;
        };
        let Some(first) = devices.get_mut(slot) else { return };
        if matches!(
            first.kind,
            DeviceKind::Clap { .. }
                | DeviceKind::Vst3 { .. }
                | DeviceKind::Vst2 { .. }
                | DeviceKind::Au { .. }
                | DeviceKind::Au3 { .. }
        ) {
            let installed =
                session.plugins.env().is_some_and(|env| crate::plugins::device_plugin(&env.catalog, first).is_some());
            if !installed {
                first.instrument = true;
            }
        } else if let Some(group) = first.as_group_mut() {
            for branch in &mut group.branches {
                mark_branch(&mut branch.devices, session);
            }
        }
    }
    if let Some(group) = device.as_group_mut() {
        for branch in &mut group.branches {
            mark_branch(&mut branch.devices, session);
        }
    }
}

impl Session {
    /// The files a drum kit preset's file-backed built-in devices read (a NAM model or a cab
    /// IR), resolved as [`Session::sync_device_files`] resolves them: a library-relative path
    /// joins the library, a project-relative one the project, a shipped key names no file. The
    /// automation server confines these paths, which are not in the preset's sample list, to an
    /// agent's read root.
    pub fn group_preset_device_files(&self, path: &Path) -> Result<Vec<PathBuf>, CommandError> {
        let Some(preset) = read(path)? else { return Ok(Vec::new()) };
        let mut files = Vec::new();
        for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(&preset.device)) {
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
/// `Presets/drum-kit/User/<name>.drum-kit.preset.suhina`, publishing the whole file at once as a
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
        // Keep a hosted instrument's role in the preset even when the open project did not
        // record it, so loading on a machine without the plug-in still knows it is an instrument.
        if session.plugins.env().is_some_and(|env| {
            crate::plugins::device_plugin(&env.catalog, inner)
                .is_some_and(|(found, _)| crate::is_instrument(found.plugin))
        }) {
            inner.instrument = true;
        }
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
    let file_name = preset_file_name(&name);
    let details = preset_folders::details_to_save(base, KIT_PRESET_FOLDER, &file_name, &session.preset_author, params)?;
    let bytes = preset_folders::with_details(&bytes, &details).map_err(CommandError::new)?;
    let folder = preset_folders::ready_user_folder(base, KIT_PRESET_FOLDER).map_err(CommandError::new)?;
    let target = folder.join(&file_name);
    let staging = folder.join(format!("{file_name}.suhina-new"));
    preset_folders::allow_replacing(&target);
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
        let mut found = None;
        for path in sample_candidates(inner) {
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

/// Adds the kit `preset` where `device.add`'s `position` says, or after the MIDI effects that
/// lead the chain, replacing the track's instrument when added on the track itself; the chain
/// rules and the device count are checked as for any device. The kit's samples are decoded, and
/// those that could not be read are named.
pub(crate) fn add(
    session: &mut Session,
    params: &Value,
    preset: suhina_project_file::GroupPreset,
) -> Result<Value, CommandError> {
    let suhina_project_file::GroupPreset { name: preset_name, mut device } = preset;
    device.name = crate::devices::preset_device_name(&preset_name, "Drum Kit");
    device.set_preset_of("Drum Kit");
    let name = device.name.clone();
    device = device.copied();
    mark_missing_pad_instruments(&mut device, session);
    let missing = resolve_samples(session, &mut device);
    crate::presets::remember_added(session, params, &mut device, &preset_name);
    let (at, replaced) = device_groups::insert_instrument(session, params, device.clone())?;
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
        "id": "drum-kit",
        "name": name,
        "preset": preset_name,
        "replaced": replaced,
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
        let bytes = std::fs::read(dir.join("Presets/drum-kit/User/Kit.drum-kit.preset.suhina")).unwrap();
        let saved = suhina_project_file::read_group_preset(&bytes).unwrap().unwrap().device;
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
