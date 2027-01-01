// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The folders of the library's presets ([ADR 0036] › Amendment: the preset folders Suhina and
//! User): `Presets/<device>/User/` holds the person's own and `Presets/<device>/Suhina/` a copy of
//! the ones that ship with Suhina. What a preset file says about itself ([ADR 0014] › Amendment:
//! preset version 4) is read and written here too, for device presets and drum kit presets alike.
//!
//! [ADR 0014]: ../../../docs/decisions/0014-stock-presets.md
//! [ADR 0036]: ../../../docs/decisions/0036-library-and-shipped-content.md

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::{Value, json};
use suhina_device_registry::{MAX_PRESET_TAGS, PresetDetails};
use suhina_library::Library;

use crate::CommandError;
use crate::commands::Args;
use crate::library::user_preset;

/// The folder below `Presets/<device>/` that the person's own presets are saved in.
pub const USER_FOLDER: &str = suhina_media::USER_PRESETS_FOLDER;
/// The folder below `Presets/<device>/` that the presets that ship with Suhina are copied to.
pub const SHIPPED_FOLDER: &str = "Suhina";

/// The library's folder `Presets/<below>`, made when it is not there. A link at any part of it is
/// refused: what lies behind it is not listed (`user_preset`), and may be another place's.
pub(crate) fn ready_folder(base: &Path, below: &[&str]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(base).map_err(|e| format!("{} could not be made: {e}", base.display()))?;
    let mut folder = base.to_path_buf();
    for part in std::iter::once(&"Presets").chain(below) {
        folder.push(part);
        if std::fs::symlink_metadata(&folder).is_err() {
            std::fs::create_dir(&folder)
                .map_err(|e| format!("the library's {} folder could not be made: {e}", folder.display()))?;
        }
        if !std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.file_type().is_dir()) {
            return Err(format!("{} is a link or a file, not a folder", folder.display()));
        }
    }
    Ok(folder)
}

/// The folder the person's own presets of `device` go to.
pub(crate) fn ready_user_folder(base: &Path, device: &str) -> Result<PathBuf, String> {
    ready_folder(base, &[device, USER_FOLDER])
}

/// Whether `path`, below the library's `Presets`, is `<device>/<file>`: where presets were saved
/// before the `User` folder.
fn in_old_place(base: &Path, path: &Path) -> bool {
    path.strip_prefix(base.join("Presets")).is_ok_and(|rel| {
        let mut parts = rel.components();
        matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(Component::Normal(_)), Some(Component::Normal(_)), None)
        )
    })
}

/// Moves the presets saved before the `User` folder into it, and what the browser keeps for each
/// (its pin, recent places and tags) to its new path. Called at the app's start, before the
/// browser reads the folders. A preset that cannot move stays where it is, whole, and is listed
/// there. The returned lines go to the start-up warnings.
pub fn move_old_presets(base: &Path, library: &mut Library) -> Vec<String> {
    let mut moved = 0usize;
    let mut warnings = Vec::new();
    for (_, path, name) in crate::library::user_presets(base) {
        if !in_old_place(base, &path) {
            continue;
        }
        match move_to_user(base, &path) {
            Ok(()) => moved += 1,
            Err(why) => warnings.push(format!("the preset {name} stays in {}: {why}", shown_folder(&path))),
        }
    }
    // Asked of every record, not only of what moved now: a start that ended after the files moved
    // and before this was written is put right by the next one.
    let followed = library.relocate_all(|old| {
        let new = old.parent()?.join(USER_FOLDER).join(old.file_name()?);
        (in_old_place(base, old) && std::fs::symlink_metadata(old).is_err() && user_preset(base, &new).is_ok())
            .then_some(new)
    });
    if let Err(e) = followed {
        warnings.push(format!("your presets' pins and tags do not show yet; the next start tries again: {e}"));
    }
    if moved > 0 {
        warnings.push(format!("moved {moved} of your own presets into the {USER_FOLDER} folders of the library"));
    }
    warnings
}

fn shown_folder(path: &Path) -> String {
    path.parent().unwrap_or(path).display().to_string()
}

/// Moves one preset file and the `<name>.assets` folder beside it. Nothing is written over, and a
/// file that cannot follow its assets brings them back.
fn move_to_user(base: &Path, path: &Path) -> Result<(), String> {
    let preset = user_preset(base, path)?;
    let folder = ready_user_folder(base, preset.device)?;
    let file = path.file_name().ok_or("it has no file name")?;
    let assets = preset.assets.file_name().ok_or("it has no name")?;
    let (to, assets_to) = (folder.join(file), folder.join(assets));
    let there = |path: &Path| std::fs::symlink_metadata(path).is_ok();
    let has_assets = there(&preset.assets);
    if there(&to) || (has_assets && there(&assets_to)) {
        return Err(format!("the {USER_FOLDER} folder has one of that name; rename or delete one of them"));
    }
    if has_assets {
        std::fs::rename(&preset.assets, &assets_to).map_err(|e| format!("its assets could not be moved: {e}"))?;
    }
    std::fs::rename(path, &to).map_err(|e| {
        let back = if has_assets { std::fs::rename(&assets_to, &preset.assets) } else { Ok(()) };
        match back {
            Ok(()) => format!("it could not be moved: {e}"),
            Err(back) => format!("it could not be moved: {e}; its assets are now in {}: {back}", folder.display()),
        }
    })
}

/// Writes the presets that ship with Suhina into the library's `Suhina` folders as read-only files:
/// they are not the person's to change, and saving one from the app makes a preset in `User`. A
/// read-only file that differs is an earlier Suhina's and gets the corrected preset. One that can be
/// written is not as Suhina left it, so it is somebody's and stays. The app lists and adds these
/// presets from the executable, so a failure costs only the copy. Returns how many were written.
pub fn unpack_stock_presets(base: &Path) -> usize {
    let mut written = 0;
    for (device, name, bytes) in suhina_device_registry::stock_preset_files() {
        let Ok(folder) = ready_folder(base, &[device, SHIPPED_FOLDER]) else { continue };
        let target = folder.join(name);
        if let Ok(meta) = std::fs::symlink_metadata(&target) {
            let ours = meta.file_type().is_file() && meta.permissions().readonly();
            if !ours || std::fs::read(&target).is_ok_and(|there| there == bytes) {
                continue;
            }
        }
        allow_replacing(&target);
        if suhina_fs::write_atomic(&target, bytes).is_ok() {
            written += 1;
        }
        // Also after a write that failed: the earlier copy is still there and still Suhina's.
        if let Ok(meta) = std::fs::metadata(&target) {
            let mut permissions = meta.permissions();
            permissions.set_readonly(true);
            let _ = std::fs::set_permissions(&target, permissions);
        }
    }
    written
}

/// Lets a preset file be replaced where it is read only, as a copy made of a shipped one is.
/// Windows refuses to rename over such a file; elsewhere the folder's permissions decide.
pub(crate) fn allow_replacing(path: &Path) {
    #[cfg(windows)]
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_file()
        && meta.permissions().readonly()
    {
        let mut permissions = meta.permissions();
        // On Windows this clears the read-only attribute and gives nobody any right.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(path, permissions);
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// The parts of a preset file that say what it is, read without building the rest: a drum kit
/// preset can hold 16 MiB of plug-in state.
#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    format: Value,
    #[serde(default)]
    author: Value,
    #[serde(default)]
    artist: Value,
    #[serde(default)]
    description: Value,
    #[serde(default)]
    tags: Value,
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let max = suhina_project_file::MAX_GROUP_PRESET_BYTES;
    suhina_fs::read_plain(path, max).map_err(|e| e.message(path, max))
}

/// Whether a preset file's data is a drum kit preset, and its details then.
fn kit_details(data: &[u8]) -> Option<PresetDetails> {
    let head: Head = serde_json::from_slice(data).ok()?;
    (head.format == suhina_project_file::GROUP_PRESET_FORMAT).then(|| {
        PresetDetails::read(&json!({
            "author": head.author, "artist": head.artist, "description": head.description, "tags": head.tags,
        }))
    })
}

/// Who made the preset in the file at `path` and what it is for.
pub fn preset_file_details(path: &Path) -> Result<PresetDetails, String> {
    details_of(&read_file(path)?)
}

/// What the preset file `data` says about the preset; an error for bytes that are no preset.
pub(crate) fn details_of(data: &[u8]) -> Result<PresetDetails, String> {
    match kit_details(data) {
        Some(details) => Ok(details),
        None => suhina_device_registry::preset_details(data),
    }
}

/// `data`, a device preset's or a drum kit preset's file, with `details` in it.
pub(crate) fn with_details(data: &[u8], details: &PresetDetails) -> Result<Vec<u8>, String> {
    if kit_details(data).is_some() {
        suhina_project_file::set_group_preset_details(data, details).map_err(|e| e.to_string())
    } else {
        suhina_device_registry::set_preset_details(data, details)
    }
}

/// The details a save writes for the preset `file_name` of `device`: the ones the command gives,
/// and for those it leaves out the ones the preset of that name has now, so saving a sound again
/// keeps what was written about it. A preset of a new name gets `author`, the one the person last
/// gave a preset.
pub(crate) fn details_to_save(
    base: &Path,
    device: &str,
    file_name: &str,
    author: &str,
    params: &Value,
) -> Result<PresetDetails, CommandError> {
    let folder = base.join("Presets").join(device);
    let had = [folder.join(USER_FOLDER).join(file_name), folder.join(file_name)]
        .iter()
        .find_map(|path| preset_file_details(path).ok())
        .unwrap_or_else(|| PresetDetails { author: author.to_owned(), ..PresetDetails::default() });
    given_details(params, had)
}

/// `had` with the details a command's parameters give in their place, checked. An empty text or
/// list takes a detail away.
pub(crate) fn given_details(params: &Value, had: PresetDetails) -> Result<PresetDetails, CommandError> {
    let args = Args::new(params);
    let text = |name: &str, had: String| -> Result<String, CommandError> {
        match args.value(name) {
            None => Ok(had),
            Some(given) => Ok(given.as_str().ok_or_else(|| format!("{name} must be a text"))?.to_owned()),
        }
    };
    let tags = if args.has("tags") {
        // Room for the empty and repeated ones `checked` takes out before it counts.
        args.texts("tags", MAX_PRESET_TAGS * 4)?.into_iter().map(str::to_owned).collect()
    } else {
        had.tags
    };
    let details = PresetDetails {
        author: text("author", had.author)?,
        artist: text("artist", had.artist)?,
        description: text("description", had.description)?,
        tags,
    };
    details.checked().map_err(CommandError::new)
}

/// A preset's details as a command gives them back.
pub(crate) fn details_json(details: &PresetDetails) -> Value {
    json!({
        "author": details.author,
        "artist": details.artist,
        "description": details.description,
        "tags": details.tags,
    })
}

/// What was read from one preset file.
#[derive(Debug, Default)]
struct Known {
    /// The file's time and size when it was read.
    stamp: (Option<SystemTime>, u64),
    details: PresetDetails,
    /// The key of the stock preset it is the same as: the same name, device, values and file.
    /// What the two say about themselves may differ.
    twin: Option<&'static str>,
}

/// The stock preset that is the same as the device preset in the file at `path`.
fn stock_twin(path: &Path) -> Option<&'static str> {
    let file = path.file_name()?.to_str()?;
    // Only a file named as one that ships can be one; the rest are not read for it.
    suhina_device_registry::stock_preset_files().find(|(_, name, _)| *name == file)?;
    let own = suhina_device_registry::preset(&read_file(path).ok()?, 1).ok()?;
    suhina_device_registry::stock_presets().iter().find(|stock| stock.preset == own).map(|stock| stock.key)
}

/// The details of the preset files seen, so a search does not read them all at each letter typed.
/// A file changed on disk since is read again.
#[derive(Debug, Default)]
pub(crate) struct DetailsCache {
    read: HashMap<PathBuf, Known>,
}

impl DetailsCache {
    /// The details in the file at `path`; none for one that does not read.
    pub(crate) fn of(&mut self, path: &Path) -> &PresetDetails {
        &self.known(path).details
    }

    /// The key of the stock preset the file at `path` is the same as.
    pub(crate) fn twin(&mut self, path: &Path) -> Option<&'static str> {
        self.known(path).twin
    }

    fn known(&mut self, path: &Path) -> &Known {
        let stamp = std::fs::metadata(path).map_or((None, 0), |meta| (meta.modified().ok(), meta.len()));
        let known = self.read.entry(path.to_owned()).or_default();
        if stamp.0.is_none() || known.stamp != stamp {
            *known = Known { stamp, details: preset_file_details(path).unwrap_or_default(), twin: stock_twin(path) };
        }
        known
    }

    /// Forgets everything: a command wrote a preset, perhaps within the clock's resolution.
    pub(crate) fn clear(&mut self) {
        self.read.clear();
    }
}

#[cfg(test)]
#[path = "preset_folders_tests.rs"]
mod tests;
