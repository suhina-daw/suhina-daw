// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Native Instrument state through the existing preset commands.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use suhina_device_registry::{InstrumentPreset, PresetModel, PresetSample, PresetSourceScope};
use suhina_dsp::modal::model::{MODEL_MAGIC, ModelSet};
use suhina_media::verified_source::{decode_source_bytes, read_source, source_identity};
use suhina_model::{Device, InstrumentSourceIdentity};

use crate::{CommandError, Session};

fn identity(sample: &PresetSample) -> InstrumentSourceIdentity {
    InstrumentSourceIdentity { sha256: sample.sha256, bytes: sample.bytes }
}

/// A file a successfully parsed native preset reads beside itself, for caller path confinement.
pub enum InstrumentPresetReference {
    /// A source relative to the library.
    Library,
    /// A collected source or a fitted model, below the preset's folder.
    Collected(PathBuf),
}

/// The files a native Instrument preset reads: its source and its fitted model.
pub fn instrument_preset_references(path: &Path) -> Result<Vec<InstrumentPresetReference>, String> {
    let bytes = suhina_fs::read_plain(path, suhina_device_registry::MAX_PRESET_BYTES)
        .map_err(|e| e.message(path, suhina_device_registry::MAX_PRESET_BYTES))?;
    // The command reports malformed/foreign preset data. This check never interprets it as
    // another permission; only a successfully parsed native preset needs extra confinement.
    let Ok(preset) = suhina_device_registry::preset(&bytes, 1) else { return Ok(Vec::new()) };
    let Some(state) = preset.instrument else { return Ok(Vec::new()) };
    let folder = || crate::files::absolute(path).parent().map(Path::to_path_buf).ok_or("the preset has no folder");
    let mut references = Vec::new();
    if let Some(sample) = state.sample {
        references.push(match sample.scope {
            PresetSourceScope::Library => InstrumentPresetReference::Library,
            PresetSourceScope::Preset => InstrumentPresetReference::Collected(folder()?.join(sample.path)),
        });
    }
    if let Some(model) = state.model {
        references.push(InstrumentPresetReference::Collected(folder()?.join(model.path)));
    }
    Ok(references)
}

/// Whether the preset at `path` keeps its sample in a folder beside it.
pub(crate) fn is_collected(path: &Path) -> bool {
    suhina_fs::read_plain(path, suhina_device_registry::MAX_PRESET_BYTES)
        .ok()
        .and_then(|data| suhina_device_registry::preset(&data, 1).ok()?.instrument?.sample)
        .is_some_and(|sample| sample.scope == PresetSourceScope::Preset)
}

/// Installs only verified audio; a path already decoded as different bytes is not replaced
/// underneath other devices. An explicit new source should use another file or reopen.
fn install_audio(
    session: &mut Session,
    path: &Path,
    data: suhina_model::AudioData,
) -> Result<Arc<suhina_model::AudioData>, CommandError> {
    let key = path.display().to_string();
    if let Some(old) = session.audio.pool.files.get(&key) {
        if old.sample_rate != data.sample_rate || old.channels != data.channels || old.samples != data.samples {
            return Err(
                "this source path already holds different decoded audio; reload the project or choose another file"
                    .into(),
            );
        }
        return Ok(Arc::clone(old));
    }
    session.add_audio(key.clone(), data);
    session
        .audio
        .pool
        .files
        .get(&key)
        .cloned()
        .ok_or_else(|| CommandError::new("prepared source was not retained".into()))
}

/// Reads the chosen Instrument source once for both identity and decoder input.
pub(crate) fn chosen_source(
    session: &mut Session,
    path: &Path,
) -> Result<(Arc<suhina_model::AudioData>, InstrumentSourceIdentity), CommandError> {
    let bytes = read_source(path).map_err(|e| e.to_string())?;
    let identity = source_identity(&bytes);
    let data = decode_source_bytes(path, bytes, identity).map_err(|e| e.to_string())?;
    Ok((install_audio(session, path, data)?, identity))
}

/// Prepares a local scratch device before it is inserted by the normal undoable add.
pub(crate) fn prepare(
    session: &mut Session,
    preset: &InstrumentPreset,
    path: Option<&Path>,
    device: &mut Device,
) -> Result<Option<String>, CommandError> {
    if let Some(profile) = &preset.profile {
        device.set_instrument_modal_profile(&profile.encode()).map_err(|e| CommandError::new(e.into()))?;
    }
    if let Some(model) = &preset.model {
        let bytes = fitted_model(model, path)?;
        device.set_instrument_modal_profile(&bytes).map_err(|e| CommandError::new(e.into()))?;
    }
    let Some(sample) = &preset.sample else { return Ok(None) };
    let root = match sample.scope {
        PresetSourceScope::Library => session.library_base().ok_or("the library folder is not set")?.to_path_buf(),
        PresetSourceScope::Preset => crate::files::absolute(path.ok_or("a collected source needs its preset file")?)
            .parent()
            .ok_or("the preset has no folder")?
            .to_path_buf(),
    };
    let root = crate::files::absolute(&root);
    let recorded = root.join(&sample.path);
    let expected = identity(sample);
    device.set_sample_file(&recorded.display().to_string());
    device.set_instrument_source_identity(expected);
    // No fallback to another library, absolute path, network share or outside symlink.
    let Some(found) = suhina_media::locate(&sample.path, None, &root, &suhina_media::Trusted::default()) else {
        return Ok(Some(format!("Instrument source {} is missing or outside its permitted folder", sample.path)));
    };
    let data = suhina_media::verified_source::decode_verified_source(&found, expected).map_err(|e| e.to_string())?;
    install_audio(session, &found, data)?;
    device.set_sample_file(&found.display().to_string());
    Ok(None)
}

/// A preset's fitted model set, read below the preset's folder without following a link out of
/// it, checked by length and digest, and decoded before anything changes. A model is the
/// preset's sound: missing or changed, the preset is refused rather than played as another.
fn fitted_model(model: &PresetModel, preset: Option<&Path>) -> Result<Vec<u8>, CommandError> {
    let folder = crate::files::absolute(preset.ok_or("a fitted model needs its preset file")?)
        .parent()
        .ok_or("the preset has no folder")?
        .to_path_buf();
    let found = suhina_media::locate(&model.path, None, &folder, &suhina_media::Trusted::default())
        .ok_or_else(|| format!("the preset's fitted model {} is missing or outside its folder", model.path))?;
    let max = suhina_device_registry::MAX_PRESET_MODEL_BYTES as usize;
    let bytes = suhina_fs::read_plain(&found, max).map_err(|e| e.message(&found, max))?;
    let got = source_identity(&bytes);
    if got.sha256 != model.sha256 || got.bytes != model.bytes {
        return Err(format!("the preset's fitted model {} changed after the preset was saved", model.path).into());
    }
    ModelSet::decode(&bytes).map_err(|e| format!("the preset's fitted model: {e}"))?;
    Ok(bytes)
}

/// Checks every affected hashed Instrument before a relink decodes or changes a source.
pub(crate) fn verify_relink(session: &mut Session, file: &str, target: &Path) -> Result<(), CommandError> {
    let mut expected = Vec::new();
    for device in suhina_media::sampler_devices(session.project())
        .into_iter()
        .filter(|d| d.sample_file() == Some(file) || d.sample_absolute_file() == Some(file))
    {
        if let Some(identity) = device.instrument_source_identity()? {
            expected.push(identity);
        }
    }
    let Some(first) = expected.first().copied() else { return Ok(()) };
    if expected.iter().any(|other| *other != first) {
        return Err("the source is used with conflicting Instrument identities".into());
    }
    let data = suhina_media::verified_source::decode_verified_source(target, first).map_err(|e| e.to_string())?;
    install_audio(session, target, data)?;
    Ok(())
}

fn portable_path(path: &Path) -> Result<String, CommandError> {
    let text = path
        .components()
        .map(|c| c.as_os_str().to_str().ok_or("a source path must be Unicode"))
        .collect::<Result<Vec<_>, _>>()?
        .join("/");
    if !suhina_device_registry::portable_relative_path(&text) {
        return Err("this source filename is not portable; choose a file with a portable name".into());
    }
    Ok(text)
}

#[derive(Default)]
struct SavedSource {
    sample: Option<PresetSample>,
    copy: Option<(PathBuf, Vec<u8>)>,
}

fn save_source(
    session: &Session,
    device: &Device,
    folder: &Path,
    name: &str,
    collect: bool,
) -> Result<SavedSource, CommandError> {
    let Some(file) = device.sample_file() else { return Ok(SavedSource::default()) };
    let path = session
        .loaded_path(file, device.sample_absolute_file())
        .ok_or("the Instrument source is missing; locate it before saving a preset")?;
    let bytes = read_source(&path).map_err(|e| e.to_string())?;
    let got = source_identity(&bytes);
    if device.instrument_source_identity()?.is_some_and(|expected| expected != got) {
        return Err("the source changed after it was loaded; the preset was not saved".into());
    }
    // Legacy un-hashed projects also save only the audio that is actually sounding.
    let decoded = decode_source_bytes(&path, bytes.clone(), got).map_err(|e| e.to_string())?;
    if let Some(loaded) = session.audio.pool.files.get(file)
        && (loaded.sample_rate != decoded.sample_rate
            || loaded.channels != decoded.channels
            || loaded.samples != decoded.samples)
    {
        return Err("the source changed after it was decoded; the preset was not saved".into());
    }
    let digest = got.sha256.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (scope, relative, copy) = if collect {
        let owner_name = path.file_name().ok_or("the source has no filename")?;
        let relative = PathBuf::from(format!("{name}.assets")).join(digest).join(owner_name);
        let copy = folder.join(&relative);
        (PresetSourceScope::Preset, portable_path(&relative)?, Some((copy, bytes)))
    } else {
        let base =
            session.library_base().ok_or("the library folder is not set")?.canonicalize().map_err(|e| e.to_string())?;
        let canonical = path.canonicalize().map_err(|e| e.to_string())?;
        let relative = canonical
            .strip_prefix(&base)
            .map_err(|_| "the source is outside the library; select Collect source with preset")?;
        (PresetSourceScope::Library, portable_path(relative)?, None)
    };
    Ok(SavedSource { sample: Some(PresetSample { scope, path: relative, sha256: got.sha256, bytes: got.bytes }), copy })
}

/// Adds the complete payload and publishes the preset last, after any verified collected asset.
pub(crate) fn save(
    session: &Session,
    device: &Device,
    name: &str,
    values: &[(&str, f64)],
    collect: bool,
    params: &Value,
) -> Result<Value, CommandError> {
    // Validate the name and declared controls before deriving any filesystem destination.
    suhina_device_registry::write_preset_file("instrument", name, None, values).map_err(CommandError::new)?;
    let base = session.library_base().ok_or("the library folder is not set")?;
    let file_name = format!("{name}.instrument.preset.suhina");
    let details =
        crate::preset_folders::details_to_save(base, "instrument", &file_name, &session.preset_author, params)?;
    let folder = base.join("Presets").join("instrument").join(crate::preset_folders::USER_FOLDER);
    let ModelState { profile, model } = model_state(device, name)?;
    let reference = model.as_ref().map(|(reference, _)| reference.clone());
    let revision = device.params.iter().rev().find(|p| p.id == "model_revision").map_or(1.0, |p| p.value);
    InstrumentPreset { profile, sample: None, model: reference.clone() }
        .validate(revision)
        .map_err(CommandError::new)?;
    let SavedSource { sample, copy } = save_source(session, device, &folder, name, collect)?;
    let payload = InstrumentPreset { profile, sample, model: reference };
    let encoded = suhina_device_registry::write_instrument_preset(name, values, &payload).map_err(CommandError::new)?;
    let encoded = crate::preset_folders::with_details(&encoded, &details).map_err(CommandError::new)?;
    if let Some((target, bytes)) = copy {
        // A collected source keeps its owner's name. Hash directories make reuse explicit.
        publish_asset(base, &target, &bytes, "the collected source")?;
    }
    if let Some((reference, bytes)) = &model {
        publish_asset(base, &folder.join(&reference.path), bytes, "the fitted model")?;
    }
    let target = folder.join(file_name);
    checked_destination(base, &target)?;
    checked_destination(base, &suhina_fs::beside(&target))?;
    crate::preset_folders::allow_replacing(&target);
    suhina_fs::write_atomic(&target, encoded).map_err(|e| e.to_string())?;
    Ok(json!({"preset":target.display().to_string(),"name":name,"collected":collect}))
}

/// The device's model state for a preset: a modal profile in the document, or a fitted model set
/// (too large for the document) as an asset `<name>.assets/<sha256>/fitted-model.bin` beside it,
/// whether or not the source is collected.
fn model_state(device: &Device, name: &str) -> Result<ModelState, CommandError> {
    let Some(bytes) = device.instrument_modal_profile() else { return Ok(ModelState::default()) };
    if !bytes.starts_with(MODEL_MAGIC) {
        return Ok(ModelState { profile: Some(decode_profile(bytes)?), model: None });
    }
    ModelSet::decode(bytes).map_err(|e| format!("the Instrument's fitted model: {e}"))?;
    let identity = source_identity(bytes);
    let digest = identity.sha256.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let relative = PathBuf::from(format!("{name}.assets")).join(digest).join(suhina_device_registry::PRESET_MODEL_FILE);
    let reference = PresetModel { path: portable_path(&relative)?, sha256: identity.sha256, bytes: identity.bytes };
    Ok(ModelState { profile: None, model: Some((reference, bytes.to_vec())) })
}

/// What a preset keeps of an Instrument's model: a profile, or a fitted model set's reference
/// with the bytes its asset holds.
#[derive(Default)]
struct ModelState {
    profile: Option<suhina_device_registry::ModalProfile>,
    model: Option<(PresetModel, Vec<u8>)>,
}

/// Publishes one asset below the library before the preset that names it. An asset already
/// there with the same bytes is reused; one with other bytes is never replaced.
fn publish_asset(base: &Path, target: &Path, bytes: &[u8], what: &str) -> Result<(), CommandError> {
    checked_destination(base, target)?;
    checked_destination(base, &suhina_fs::beside(target))?;
    if target.exists() {
        let found = read_source(target).map_err(|e| e.to_string())?;
        if found != bytes {
            return Err(format!("{what}'s destination holds different bytes").into());
        }
    } else {
        // Refuse a pre-existing link anywhere below the library before writing.
        suhina_fs::write_atomic(target, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn decode_profile(bytes: &[u8]) -> Result<suhina_device_registry::ModalProfile, CommandError> {
    suhina_device_registry::ModalProfile::decode(bytes).map_err(|e| CommandError::new(e.to_string()))
}

fn checked_destination(base: &Path, target: &Path) -> Result<(), CommandError> {
    let relative = target.strip_prefix(base).map_err(|_| "preset destination leaves the library")?;
    let mut current = base.to_path_buf();
    for part in relative.components() {
        current.push(part);
        if std::fs::read_link(&current).is_ok() {
            return Err("a preset destination must not follow a symbolic link or junction".into());
        }
    }
    Ok(())
}
