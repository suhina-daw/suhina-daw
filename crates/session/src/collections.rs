// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Collections of presets, and changing what several presets say about themselves
//! (docs/spec/presets.md, docs/decisions/0046-preset-collections.md). Every change to these files
//! can be taken back with `preset.undo`: they are no part of a project, so its undo history does
//! not hold them.

use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use suhina_device_registry::{
    MAX_PRESET_DESCRIPTION, MAX_PRESET_NAME, MAX_PRESET_TAG, MAX_PRESET_TAGS, PresetDetails, check_preset_name,
    preset_text_fault,
};

use crate::commands::{Args, CommandKind, CommandSpec, Effect, ParamType, Target, optional, param};
use crate::history::{DiskChange, apply_disk_changes};
use crate::preset_folders::{SHIPPED_FOLDER, allow_replacing, preset_file_details, with_details};
use crate::presets::{PresetSource, place_path, preset_place, shown};
use crate::{Agents, CommandError, PathKind, Policy, Projects};

/// The folder below `Presets/` that the person's collections are in.
pub(crate) const FOLDER: &str = "Collections";
/// The folder below `Presets/` that presets from elsewhere go into.
pub(crate) const IMPORTED: &str = "Imported";
pub(crate) const ENDING: &str = ".collection.suhina";
pub(crate) const PRESET_ENDING: &str = ".preset.suhina";
const FORMAT: &str = "suhina-preset-collection";
const VERSION: u64 = 1;

/// The most presets one collection holds.
pub const MAX_COLLECTION_PRESETS: usize = 256;
const MAX_COLLECTION_BYTES: usize = 256 * 1024;
/// The most collection files listed.
const MAX_COLLECTIONS: usize = 1000;
/// The most presets changed at once.
const MAX_EDITED: usize = 1000;
/// The steps `preset.undo` can go back.
const MAX_STEPS: usize = 100;

/// The longest texts, in characters: the limits of a shared preset (docs/spec/preset-rules.md).
const MAX_ARTIST: usize = MAX_PRESET_NAME;
const MAX_DESCRIPTION: usize = MAX_PRESET_DESCRIPTION;

/// A preset in a collection: where it is, and what to call it when it is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionPreset {
    /// Its place below `Presets/`, with forward slashes; in an exported collection, its file's name.
    pub place: String,
    pub name: String,
    pub device: String,
}

impl CollectionPreset {
    /// The preset's file in the library at `base`, there or not.
    pub fn path(&self, base: &Path) -> Option<PathBuf> {
        place_path(base, &self.place)
    }
}

/// The presets of the library at `base` that came as single files from elsewhere, by name.
pub fn imported_presets(base: &Path) -> Vec<(PathBuf, String)> {
    let mut presets: Vec<(PathBuf, String)> = std::fs::read_dir(base.join("Presets").join(IMPORTED))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(PRESET_ENDING)))
        .map(|path| {
            let name = shown(&path);
            (path, name)
        })
        .collect();
    presets.sort_by_key(|(_, name)| name.to_lowercase());
    presets
}

/// What a collection's file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub presets: Vec<CollectionPreset>,
}

/// A collection in the library, or why its file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedCollection {
    pub path: PathBuf,
    /// It came from elsewhere, and is not changed.
    pub imported: bool,
    pub collection: Result<Collection, String>,
}

impl Collection {
    pub(crate) fn read(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_COLLECTION_BYTES {
            return Err(format!("a collection file is at most {} KiB", MAX_COLLECTION_BYTES / 1024));
        }
        let file: Value = serde_json::from_slice(data).map_err(|e| format!("not a collection file: {e}"))?;
        if file["format"] != FORMAT {
            return Err("not a collection file".into());
        }
        if !file["version"].as_u64().is_some_and(|version| (1..=VERSION).contains(&version)) {
            return Err("the collection is from a newer Suhina".into());
        }
        let text = |value: &Value, field: &str, most: usize| match &value[field] {
            Value::Null => Ok(String::new()),
            Value::String(text) => check_text(field, text, most),
            _ => Err(format!("{field} is not text")),
        };
        let name = check_preset_name(&text(&file, "name", MAX_ARTIST)?)?.to_owned();
        let listed = match &file["presets"] {
            Value::Null => &Vec::new(),
            Value::Array(listed) if listed.len() <= MAX_COLLECTION_PRESETS => listed,
            Value::Array(_) => return Err(format!("a collection holds at most {MAX_COLLECTION_PRESETS} presets")),
            _ => return Err("presets is not a list".into()),
        };
        let mut presets: Vec<CollectionPreset> = Vec::with_capacity(listed.len());
        for entry in listed {
            let place = entry["preset"].as_str().ok_or("a preset in the collection has no place")?;
            if !place.ends_with(PRESET_ENDING) || place_path(Path::new(""), place).is_none() {
                return Err("a preset in the collection has a place that is not below Presets".into());
            }
            if presets.iter().any(|preset| preset.place == place) {
                return Err("a preset is in the collection twice".into());
            }
            presets.push(CollectionPreset {
                place: place.to_owned(),
                name: text(entry, "name", MAX_ARTIST * 4)?,
                device: text(entry, "device", MAX_ARTIST)?,
            });
        }
        Ok(Self {
            name,
            author: text(&file, "author", MAX_ARTIST)?,
            artist: text(&file, "artist", MAX_ARTIST)?,
            description: text(&file, "description", MAX_DESCRIPTION)?,
            presets,
        })
    }

    pub(crate) fn write(&self) -> Result<Vec<u8>, String> {
        let presets: Vec<Value> = self
            .presets
            .iter()
            .map(|preset| json!({ "preset": preset.place, "name": preset.name, "device": preset.device }))
            .collect();
        let file = json!({
            "format": FORMAT, "version": VERSION, "name": self.name, "author": self.author, "artist": self.artist,
            "description": self.description, "presets": presets,
        });
        let mut bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        if bytes.len() > MAX_COLLECTION_BYTES {
            return Err(format!("a collection file is at most {} KiB", MAX_COLLECTION_BYTES / 1024));
        }
        Ok(bytes)
    }
}

/// A text people read, trimmed, when it is at most `most` characters and has none that are hidden.
fn check_text(field: &str, text: &str, most: usize) -> Result<String, String> {
    let text = text.trim();
    match preset_text_fault(text, most) {
        Some(fault) => Err(format!("{field} {fault}")),
        None => Ok(text.to_owned()),
    }
}

/// The tags of `values`, trimmed, each once whatever the case of its letters.
fn check_tags(values: Vec<&str>) -> Result<Vec<String>, String> {
    let mut tags: Vec<String> = Vec::new();
    for value in values {
        let tag = check_text("a tag", value, MAX_PRESET_TAG)?;
        if !tag.is_empty() && !has_tag(&tags, &tag) {
            tags.push(tag);
        }
    }
    Ok(tags)
}

fn has_tag(tags: &[String], tag: &str) -> bool {
    tags.iter().any(|other| other.to_lowercase() == tag.to_lowercase())
}

/// One change to the presets' files, as `preset.undo` takes it back.
struct Step {
    /// What it did, for the status line.
    label: String,
    files: Vec<DiskChange>,
    /// Files that moved, so pins, tags and the open projects follow.
    moved: Vec<(PathBuf, PathBuf)>,
}

/// The changes to presets and collections that can be taken back.
#[derive(Default)]
pub(crate) struct PresetHistory {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Counts every change, taken back or made again too.
    revision: u64,
    /// Counts the changes made, not the ones taken back or made again.
    made: u64,
}

impl Projects {
    /// Counts the changes to presets and collections: a view reads them again when it moves.
    pub fn preset_revision(&self) -> u64 {
        self.browser.preset_history.revision
    }

    /// Counts the changes `preset.undo` was given to take back, as `Session::undo_steps` does.
    pub fn preset_changes_made(&self) -> u64 {
        self.browser.preset_history.made
    }

    /// What `preset.undo` would take back, and what `preset.redo` would make again.
    pub fn preset_steps(&self) -> (Option<&str>, Option<&str>) {
        let history = &self.browser.preset_history;
        (history.undo.last().map(|step| &*step.label), history.redo.last().map(|step| &*step.label))
    }

    /// The collections of the library, the person's own first, each by name.
    pub fn collections(&self) -> Vec<ListedCollection> {
        self.library_base().map(listed).unwrap_or_default()
    }

    /// Writes one preset's details, as `device.setPresetDetails` gives them, in a step of its own.
    pub(crate) fn change_preset(
        &mut self,
        path: &Path,
        was: &PresetDetails,
        now: &PresetDetails,
        (before, after): (Vec<u8>, Vec<u8>),
    ) -> Result<(), CommandError> {
        let changed = [
            ("Author", was.author != now.author),
            ("Artist", was.artist != now.artist),
            ("Description", was.description != now.description),
            ("Tags", was.tags != now.tags),
        ];
        let what = match changed.iter().filter(|(_, changed)| *changed).collect::<Vec<_>>()[..] {
            [(field, _)] => *field,
            _ => "Details",
        };
        let change = DiskChange { path: path.to_path_buf(), before: Some(before), after: Some(after) };
        self.change_presets(format!("{what} changed on {}", shown(path)), vec![change], Vec::new())
    }

    fn change_presets(
        &mut self,
        label: String,
        files: Vec<DiskChange>,
        moved: Vec<(PathBuf, PathBuf)>,
    ) -> Result<(), CommandError> {
        if files.is_empty() {
            return Ok(());
        }
        files.iter().for_each(|file| allow_replacing(&file.path));
        apply_disk_changes(&files, true).map_err(CommandError::new)?;
        self.browser.preset_details.clear();
        self.follow(&moved, false);
        let history = &mut self.browser.preset_history;
        history.redo.clear();
        if history.undo.len() >= MAX_STEPS {
            history.undo.remove(0);
        }
        history.undo.push(Step { label, files, moved });
        history.made = history.made.wrapping_add(1);
        history.revision = history.revision.wrapping_add(1);
        Ok(())
    }

    /// Lets pins, recent items, tags and the devices of the open projects follow files that moved.
    fn follow(&mut self, moved: &[(PathBuf, PathBuf)], back: bool) {
        for (from, to) in moved {
            let (from, to) = if back { (to, from) } else { (from, to) };
            // The files are where they should be: a pin that did not follow is no reason to stop.
            let _ = self.file_library_mut().relocate(from, to);
            let base = self.library_base().map(Path::to_path_buf);
            let (old, new) = (PresetSource::of_file(base.as_deref(), from), PresetSource::of_file(base.as_deref(), to));
            for session in self.sessions_mut() {
                session.follow_preset_file(&old, &new);
            }
        }
    }

    /// After a preset's sound was saved over in Suhina: the steps that changed what the preset says
    /// about itself go on standing for that alone, so they can still be taken back and leave the
    /// new sound. Nothing is done when the file was not as the history knows it, or the save
    /// changed more than the sound.
    pub(crate) fn follow_new_sound(&mut self, path: &Path, old: &[u8], new: &[u8]) {
        let same_details = match (details_in(old), details_in(new)) {
            (Some(was), Some(now)) => was == now,
            _ => false,
        };
        if same_details {
            let history = &mut self.browser.preset_history;
            resound(history.undo.iter_mut().rev(), path, old, new, true);
            resound(history.redo.iter_mut().rev(), path, old, new, false);
        }
    }

    /// Forgets the steps about the preset `path`, which went to the Trash: they cannot be taken
    /// back, and another preset of its name is another preset.
    pub(crate) fn forget_preset_steps(&mut self, path: &Path) {
        let history = &mut self.browser.preset_history;
        let about = |step: &Step| step.files.iter().any(|file| file.path == path);
        history.undo.retain(|step| !about(step));
        history.redo.retain(|step| !about(step));
        history.revision = history.revision.wrapping_add(1);
    }

    /// How many steps `preset.undo` and `preset.redo` have.
    pub fn preset_step_counts(&self) -> (usize, usize) {
        (self.browser.preset_history.undo.len(), self.browser.preset_history.redo.len())
    }

    /// How many steps were made after the last change to the preset `path`, when that was one to
    /// its details alone: the one `preset.undo` takes back for it, since the later ones are about
    /// other files.
    pub fn details_step_of(&self, path: &Path) -> Option<usize> {
        let steps = &self.browser.preset_history.undo;
        let after = steps.iter().rev().position(|step| step.files.iter().any(|file| file.path == path))?;
        let step = steps.iter().rev().nth(after)?;
        let details = matches!(&step.files[..], [file] if file.before.is_some() && file.after.is_some());
        details.then_some(after)
    }

    /// Takes the last step back, or makes the last one taken back again; `after` is how many
    /// later steps are left as they are.
    fn step_presets(&mut self, back: bool, after: usize) -> Result<Option<String>, CommandError> {
        let history = &mut self.browser.preset_history;
        let from = if back { &mut history.undo } else { &mut history.redo };
        let Some(at) = from.len().checked_sub(after + 1) else { return Ok(None) };
        let step = from.remove(at);
        step.files.iter().for_each(|file| allow_replacing(&file.path));
        let applied = apply_disk_changes(&step.files, !back);
        self.browser.preset_details.clear();
        if applied.is_ok() {
            self.follow(&step.moved, back);
        }
        let label = step.label.clone();
        let history = &mut self.browser.preset_history;
        // A step that could not be made stays where it was.
        match (applied.is_ok(), back) {
            (true, true) => history.redo.push(step),
            (true, false) => history.undo.push(step),
            (false, true) => history.undo.insert(at, step),
            (false, false) => history.redo.insert(at, step),
        }
        applied.map_err(CommandError::new)?;
        history.revision = history.revision.wrapping_add(1);
        Ok(Some(label))
    }

    /// Reads the folders that hold `root` again after presets were added there.
    pub(crate) fn presets_added(&mut self, root: &Path) -> Result<(), CommandError> {
        let history = &mut self.browser.preset_history;
        history.revision = history.revision.wrapping_add(1);
        let library = self.file_library_mut();
        let folders: Vec<PathBuf> =
            library.folders().into_iter().map(|folder| folder.path).filter(|folder| root.starts_with(folder)).collect();
        for folder in folders {
            library.refresh(Some(&folder)).map_err(CommandError::new)?;
        }
        Ok(())
    }

    fn preset_base(&self) -> Result<PathBuf, CommandError> {
        self.library_base().map(Path::to_path_buf).ok_or_else(|| "the library's folder is not set".into())
    }
}

/// What a preset file's bytes say about the preset.
fn details_in(data: &[u8]) -> Option<PresetDetails> {
    crate::preset_folders::details_of(data).ok()
}

/// Gives the preset at `path` its `new` sound in every one of `steps`, the nearest first, as far
/// as they lead on from the file as it was, `old`. `back` for the steps to undo.
fn resound<'a>(steps: impl Iterator<Item = &'a mut Step>, path: &Path, old: &[u8], new: &[u8], back: bool) {
    let mut path = path.to_path_buf();
    let mut stands = old.to_vec();
    for step in steps {
        let moved = step.moved.iter().find(|(from, to)| path == *if back { to } else { from }).cloned();
        let Some(file) = step.files.iter_mut().find(|file| file.path == path) else { continue };
        let (near, far) = if back { (&mut file.after, &mut file.before) } else { (&mut file.before, &mut file.after) };
        if near.as_ref() != Some(&stands) {
            return;
        }
        let Some(sounding) = with_sound(&stands, new) else { return };
        *near = Some(sounding);
        let next = match moved {
            None => far,
            Some((from, to)) => {
                path = if back { from } else { to };
                let Some(file) = step.files.iter_mut().find(|file| file.path == path) else { return };
                if back { &mut file.before } else { &mut file.after }
            }
        };
        let Some(bytes) = next.take() else { return };
        *next = Some(with_sound(&bytes, new).unwrap_or_else(|| bytes.clone()));
        stands = bytes;
    }
}

/// The preset `data` with the sound of `new`: its name and what it says about itself stay.
fn with_sound(data: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let name = serde_json::from_slice::<Value>(data).ok()?.get("name")?.as_str()?.to_owned();
    let same = serde_json::from_slice::<Value>(new).ok()?.get("name")?.as_str() == Some(&name);
    if same && details_in(data) == details_in(new) {
        return Some(new.to_vec());
    }
    let named = if same { new.to_vec() } else { renamed(new, &name).ok()? };
    with_details(&named, &details_in(data)?).ok()
}

/// The preset file `data` under another name.
fn renamed(data: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut file: Value = serde_json::from_slice(data).map_err(|e| format!("not a preset file: {e}"))?;
    file.as_object_mut().ok_or("not a preset file")?.insert("name".into(), json!(name));
    let mut bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The collection files directly in `folder`.
fn collection_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(ENDING)))
        .take(MAX_COLLECTIONS)
        .collect();
    files.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    files
}

/// The folders of `Presets/Imported`, each one import's.
fn imported_folders(base: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(base.join("Presets").join(IMPORTED))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .take(MAX_COLLECTIONS)
        .collect();
    folders.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    folders
}

fn read_file(path: &Path) -> Result<(Vec<u8>, Collection), String> {
    let data = suhina_fs::read_plain(path, MAX_COLLECTION_BYTES).map_err(|e| e.message(path, MAX_COLLECTION_BYTES))?;
    let collection = Collection::read(&data)?;
    Ok((data, collection))
}

fn listed(base: &Path) -> Vec<ListedCollection> {
    let own = collection_files(&base.join("Presets").join(FOLDER)).into_iter().map(|path| (path, false));
    let imported =
        imported_folders(base).into_iter().flat_map(|folder| collection_files(&folder)).map(|path| (path, true));
    own.chain(imported)
        .map(|(path, imported)| {
            let collection = read_file(&path).map(|(_, collection)| collection);
            ListedCollection { path, imported, collection }
        })
        .collect()
}

/// A preset file of the library that a collection may hold: a plain file below `Presets/`, not one
/// that ships with Suhina.
pub(crate) fn library_preset(base: &Path, path: &Path) -> Result<CollectionPreset, String> {
    let shown_path = path.display();
    let place =
        preset_place(base, path).ok_or_else(|| format!("{shown_path} is not in the library's Presets folder"))?;
    let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let device = file
        .strip_suffix(PRESET_ENDING)
        .and_then(|stem| stem.rsplit_once('.'))
        .map(|(_, device)| device.to_owned())
        .ok_or_else(|| format!("{shown_path} is not a preset file"))?;
    if place.split('/').nth(1) == Some(SHIPPED_FOLDER) {
        return Err(format!("{} ships with Suhina; a collection holds presets of your own", shown(path)));
    }
    if !is_plain_file(&base.join("Presets"), path) {
        return Err(format!("{shown_path} is not there"));
    }
    Ok(CollectionPreset { place, name: shown(path), device })
}

/// Whether `path` is a file below `root` with no link on the way.
pub(crate) fn is_plain_file(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else { return false };
    let mut at = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else { return false };
        at.push(name);
        let Ok(meta) = std::fs::symlink_metadata(&at) else { return false };
        let right = if parts.peek().is_some() { meta.file_type().is_dir() } else { meta.file_type().is_file() };
        if !right {
            return false;
        }
    }
    at != root
}

/// The collection file a command names, with its bytes and whether it was imported.
pub(crate) fn named(base: &Path, params: &Value) -> Result<(PathBuf, Vec<u8>, Collection, bool), CommandError> {
    let path = PathBuf::from(Args::new(params).text("collection")?);
    let place = preset_place(base, &path).ok_or("the collection is not in the library's Presets folder")?;
    let imported = match place.split('/').collect::<Vec<_>>()[..] {
        [FOLDER, _] => false,
        [IMPORTED, _, _] => true,
        _ => return Err("the collection is not in the library's Presets folder".into()),
    };
    if !place.ends_with(ENDING) || !is_plain_file(&base.join("Presets"), &path) {
        return Err("there is no such collection; collection.list lists them".into());
    }
    let (data, collection) = read_file(&path).map_err(CommandError::new)?;
    Ok((path, data, collection, imported))
}

fn own(base: &Path, params: &Value) -> Result<(PathBuf, Vec<u8>, Collection), CommandError> {
    let (path, data, collection, imported) = named(base, params)?;
    if imported {
        return Err(format!("{} came from elsewhere and is not changed", collection.name).into());
    }
    Ok((path, data, collection))
}

/// Where a collection called `name` goes; refused when another one has the name.
fn free_place(base: &Path, name: &str, besides: Option<&Path>) -> Result<PathBuf, CommandError> {
    let folder = base.join("Presets").join(FOLDER);
    let file = format!("{name}{ENDING}");
    let taken = collection_files(&folder).into_iter().any(|path| {
        Some(path.as_path()) != besides
            && path.file_name().is_some_and(|other| other.to_string_lossy().to_lowercase() == file.to_lowercase())
    });
    if taken {
        return Err(format!("you already have a collection called {name}").into());
    }
    Ok(folder.join(file))
}

/// The files in `presets`: at least one.
fn given_presets(params: &Value, most: usize) -> Result<Vec<&str>, CommandError> {
    let given = Args::new(params).texts("presets", most)?;
    if given.is_empty() { Err("presets must name at least one preset".into()) } else { Ok(given) }
}

fn presets_of(base: &Path, params: &Value) -> Result<Vec<CollectionPreset>, CommandError> {
    given_presets(params, MAX_COLLECTION_PRESETS)?
        .into_iter()
        .map(|path| library_preset(base, Path::new(path)).map_err(CommandError::new))
        .collect()
}

fn answer(base: &Path, listed: &ListedCollection) -> Value {
    let mut out = json!({ "collection": listed.path.display().to_string(), "imported": listed.imported });
    match &listed.collection {
        Ok(collection) => {
            out["name"] = json!(collection.name);
            out["author"] = json!(collection.author);
            out["artist"] = json!(collection.artist);
            out["description"] = json!(collection.description);
            out["presets"] = collection
                .presets
                .iter()
                .map(|preset| {
                    let path = place_path(base, &preset.place);
                    let there = path.as_deref().is_some_and(|path| is_plain_file(&base.join("Presets"), path));
                    json!({
                        "preset": path.map(|path| path.display().to_string()), "name": preset.name,
                        "device": preset.device, "missing": !there,
                    })
                })
                .collect();
        }
        Err(error) => out["error"] = json!(error),
    }
    out
}

fn list(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    Ok(json!({ "collections": listed(&base).iter().map(|found| answer(&base, found)).collect::<Vec<_>>() }))
}

fn one(base: &Path, path: PathBuf, collection: Collection) -> Value {
    answer(base, &ListedCollection { path, imported: false, collection: Ok(collection) })
}

fn create(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let args = Args::new(params);
    let name = check_text("name", args.text("name")?, MAX_ARTIST)?;
    let name = check_preset_name(&name)?.to_owned();
    let mut presets: Vec<CollectionPreset> = Vec::new();
    if args.has("presets") {
        for preset in presets_of(&base, params)? {
            if !presets.contains(&preset) {
                presets.push(preset);
            }
        }
    }
    let author = check_text("author", args.raw_str("author").unwrap_or_default(), MAX_ARTIST)?;
    let path = free_place(&base, &name, None)?;
    crate::preset_folders::ready_folder(&base, &[FOLDER]).map_err(CommandError::new)?;
    let collection = Collection { name: name.clone(), author, presets, ..Collection::default() };
    let change = DiskChange { path: path.clone(), before: None, after: Some(collection.write()?) };
    projects.change_presets(format!("Collection {name} added"), vec![change], Vec::new())?;
    Ok(one(&base, path, collection))
}

fn edit(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let (path, data, was) = own(&base, params)?;
    let args = Args::new(params);
    let mut now = was.clone();
    if let Some(name) = args.opt_text("name")? {
        now.name = check_preset_name(&check_text("name", name, MAX_ARTIST)?)?.to_owned();
    }
    if let Some(author) = args.raw_str("author") {
        now.author = check_text("author", author, MAX_ARTIST)?;
    }
    if let Some(artist) = args.raw_str("artist") {
        now.artist = check_text("artist", artist, MAX_ARTIST)?;
    }
    if let Some(description) = args.raw_str("description") {
        now.description = check_text("description", description, MAX_DESCRIPTION)?;
    }
    let place = free_place(&base, &now.name, Some(&path))?;
    // Only the case of the letters changed: two of the systems hold one file for both names.
    let place = if place.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase() {
        path.clone()
    } else {
        place
    };
    let label = if now.name != was.name {
        format!("Collection {} renamed to {}", was.name, now.name)
    } else {
        format!("Details of {} changed", now.name)
    };
    replace(projects, label, (&path, data), &place, &was, &now)?;
    Ok(one(&base, place, now))
}

/// Writes a collection over the file it was read from, or in its new place.
fn replace(
    projects: &mut Projects,
    label: String,
    (path, data): (&Path, Vec<u8>),
    place: &Path,
    was: &Collection,
    now: &Collection,
) -> Result<(), CommandError> {
    if was == now {
        return Ok(());
    }
    let after = Some(now.write()?);
    let files = if place == path {
        vec![DiskChange { path: path.to_path_buf(), before: Some(data), after }]
    } else {
        vec![
            DiskChange { path: place.to_path_buf(), before: None, after },
            DiskChange { path: path.to_path_buf(), before: Some(data), after: None },
        ]
    };
    projects.change_presets(label, files, Vec::new())
}

fn add(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let (path, data, was) = own(&base, params)?;
    let mut now = was.clone();
    for preset in presets_of(&base, params)? {
        if !now.presets.iter().any(|other| other.place == preset.place) {
            now.presets.push(preset);
        }
    }
    if now.presets.len() > MAX_COLLECTION_PRESETS {
        return Err(format!("a collection holds at most {MAX_COLLECTION_PRESETS} presets").into());
    }
    let added = now.presets.len() - was.presets.len();
    replace(projects, format!("{} added to {}", counted(added), now.name), (&path, data), &path, &was, &now)?;
    let mut out = one(&base, path, now);
    out["added"] = json!(added);
    Ok(out)
}

fn remove(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let (path, data, was) = own(&base, params)?;
    // By their places, so one that is missing can be taken out too.
    let places: Vec<String> = given_presets(params, MAX_COLLECTION_PRESETS)?
        .into_iter()
        .map(|path| preset_place(&base, Path::new(path)).ok_or_else(|| format!("{path} is not in the collection")))
        .collect::<Result<_, _>>()?;
    let mut now = was.clone();
    now.presets.retain(|preset| !places.contains(&preset.place));
    let removed = was.presets.len() - now.presets.len();
    replace(projects, format!("{} taken out of {}", counted(removed), now.name), (&path, data), &path, &was, &now)?;
    let mut out = one(&base, path, now);
    out["removed"] = json!(removed);
    Ok(out)
}

fn delete(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let (path, data, collection, imported) = named(&base, params)?;
    if imported {
        // Its presets came with it and lie in its own folder, which goes to the Trash whole.
        let folder = path.parent().ok_or("the collection has no folder")?.to_path_buf();
        projects.trash_preset_paths(&[folder]).map_err(CommandError::new)?;
        let history = &mut projects.browser.preset_history;
        history.revision = history.revision.wrapping_add(1);
    } else {
        let change = DiskChange { path: path.clone(), before: Some(data), after: None };
        projects.change_presets(format!("Collection {} deleted", collection.name), vec![change], Vec::new())?;
    }
    Ok(json!({ "deleted": path.display().to_string(), "name": collection.name, "imported": imported }))
}

fn counted(presets: usize) -> String {
    if presets == 1 { "1 preset".into() } else { format!("{presets} presets") }
}

/// `preset.editMany`: the artist and tags of several own presets, in one step.
fn edit_many(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let args = Args::new(params);
    let artist = args.raw_str("artist").map(|text| check_text("artist", text, MAX_ARTIST)).transpose()?;
    let tags = |name: &str| match args.has(name) {
        true => check_tags(args.texts(name, MAX_PRESET_TAGS)?).map_err(CommandError::new),
        false => Ok(Vec::new()),
    };
    let (add, remove) = (tags("addTags")?, tags("removeTags")?);
    if artist.is_none() && add.is_empty() && remove.is_empty() {
        return Err("give an artist, addTags or removeTags".into());
    }
    let mut files: Vec<DiskChange> = Vec::new();
    let mut given: Vec<PathBuf> = Vec::new();
    for path in given_presets(params, MAX_EDITED)? {
        let path = PathBuf::from(path);
        if given.contains(&path) {
            continue;
        }
        let preset = crate::user_preset(&base, &path).map_err(CommandError::new)?;
        let max = suhina_project_file::MAX_GROUP_PRESET_BYTES;
        let before = suhina_fs::read_plain(&path, max).map_err(|e| CommandError::new(e.message(&path, max)))?;
        let was = preset_file_details(&path).map_err(|e| CommandError::new(format!("{}: {e}", preset.name)))?;
        let mut now = was.clone();
        if let Some(artist) = &artist {
            now.artist.clone_from(artist);
        }
        now.tags.retain(|tag| !has_tag(&remove, tag));
        for tag in &add {
            if !has_tag(&now.tags, tag) {
                now.tags.push(tag.clone());
            }
        }
        if now.tags.len() > MAX_PRESET_TAGS {
            return Err(format!("{} would have more than {MAX_PRESET_TAGS} tags", preset.name).into());
        }
        given.push(path.clone());
        if now != was {
            let after = with_details(&before, &now).map_err(CommandError::new)?;
            files.push(DiskChange { path, before: Some(before), after: Some(after) });
        }
    }
    let changed: Vec<String> = files.iter().map(|file| file.path.display().to_string()).collect();
    let what = match (&artist, add.is_empty() && remove.is_empty()) {
        (Some(_), true) => "Artist",
        (None, _) => "Tags",
        (Some(_), false) => "Artist and tags",
    };
    projects.change_presets(format!("{what} changed on {}", counted(changed.len())), files, Vec::new())?;
    Ok(json!({ "changed": changed }))
}

/// `preset.rename`: gives an own preset another name. Its collections, pins, tags and the devices
/// that hold it follow.
fn rename(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.preset_base()?;
    let args = Args::new(params);
    let path = PathBuf::from(args.text("preset")?);
    let preset = crate::user_preset(&base, &path).map_err(CommandError::new)?;
    let name = check_preset_name(&check_text("name", args.text("name")?, MAX_ARTIST)?)?.to_owned();
    if name == preset.name {
        return Ok(json!({ "preset": path.display().to_string(), "name": name }));
    }
    if preset.assets.is_dir() {
        return Err(format!(
            "{} keeps its sample in a folder named after it; save it under a new name from the device instead",
            preset.name
        )
        .into());
    }
    let to = path.with_file_name(format!("{name}.{}{PRESET_ENDING}", preset.device));
    let case_only = to.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    let taken = crate::user_presets(&base).iter().any(|(device, other, stem)| {
        *device == preset.device && *other != path && stem.to_lowercase() == name.to_lowercase()
    });
    if taken || case_only {
        let why = if taken { "you already have a preset called" } else { "only the case of the letters differs from" };
        return Err(format!("{why} {name}").into());
    }
    let max = suhina_project_file::MAX_GROUP_PRESET_BYTES;
    let before = suhina_fs::read_plain(&path, max).map_err(|e| CommandError::new(e.message(&path, max)))?;
    // A damaged file is refused as it is, not written again.
    let whole = match preset.device == crate::presets::DRUM_KIT {
        true => match suhina_project_file::read_group_preset(&before) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err("not a drum kit preset".to_owned()),
            Err(e) => Err(e.to_string()),
        },
        false => crate::preset_folders::details_of(&before).map(drop),
    };
    whole.map_err(|e| CommandError::new(format!("{}: {e}", preset.name)))?;
    let after = renamed(&before, &name).map_err(CommandError::new)?;
    let mut files = vec![
        DiskChange { path: to.clone(), before: None, after: Some(after) },
        DiskChange { path: path.clone(), before: Some(before), after: None },
    ];
    let (old, new) = (preset_place(&base, &path), preset_place(&base, &to).ok_or("the new name has no place")?);
    for found in collection_files(&base.join("Presets").join(FOLDER)) {
        let Ok((data, mut collection)) = read_file(&found) else { continue };
        let holds = |place: Option<&String>| collection.presets.iter().any(|entry| Some(&entry.place) == place);
        // The missing one may come back; one place for both would make the collection unreadable.
        if holds(old.as_ref()) && holds(Some(&new)) {
            let why = format!("the collection {} has a missing preset called {name}", collection.name);
            return Err(format!("{why}; take it out of the collection first, or give another name").into());
        }
        let Some(entry) = collection.presets.iter_mut().find(|entry| Some(&entry.place) == old.as_ref()) else {
            continue;
        };
        entry.place.clone_from(&new);
        entry.name.clone_from(&name);
        files.push(DiskChange { path: found, before: Some(data), after: Some(collection.write()?) });
    }
    let label = format!("{} renamed to {name}", preset.name);
    projects.change_presets(label, files, vec![(path, to.clone())])?;
    Ok(json!({ "preset": to.display().to_string(), "name": name }))
}

fn undo(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let after = match Args::new(params).opt_text("preset")? {
        None => 0,
        Some(path) => match projects.details_step_of(Path::new(path)) {
            Some(after) => after,
            None => return Ok(json!({ "undone": Value::Null })),
        },
    };
    Ok(json!({ "undone": projects.step_presets(true, after)? }))
}

fn redo(projects: &mut Projects, _: &Value) -> Result<Value, CommandError> {
    Ok(json!({ "redone": projects.step_presets(false, 0)? }))
}

const CHANGE: CommandKind = CommandKind::on(Target::Library, Effect::Change);
const POLICY: Policy =
    Policy { heard: false, agents: Agents::Denied("the user keeps their library's presets"), ..Policy::DEFAULT };
const COLLECTION: crate::commands::Param =
    param("collection", ParamType::Path(PathKind::LibraryItem), "a collection's file, as collection.list gives it");

pub(crate) static COMMANDS: &[CommandSpec<Projects>] = &[
    CommandSpec {
        id: "collection.list",
        label: "List the preset collections: their name, author, artist, description and presets, with the presets that have gone missing marked",
        params: &[],
        kind: CommandKind::on(Target::Library, Effect::Read),
        run: list,
        policy: Policy { heard: false, ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "collection.create",
        label: "Add a preset collection",
        params: &[
            param("name", ParamType::Text, "the collection's name"),
            optional("author", ParamType::Text, "default author for presets without one"),
            optional("presets", ParamType::Path(PathKind::Files), "preset files of the library to put in it"),
        ],
        kind: CHANGE,
        run: create,
        policy: POLICY,
    },
    CommandSpec {
        id: "collection.edit",
        label: "Change a collection's name, author, artist or description; what is left out stays, and an empty text takes it away",
        params: &[
            COLLECTION,
            optional("name", ParamType::Text, "its name"),
            optional("author", ParamType::Text, "default author for presets without one"),
            optional("artist", ParamType::Text, "who made it, at most 64 characters"),
            optional("description", ParamType::Text, "what it is for, at most 500 characters"),
        ],
        kind: CHANGE,
        run: edit,
        policy: POLICY,
    },
    CommandSpec {
        id: "collection.add",
        label: "Put presets in a collection; they stay in their own folders, and one that is there already is passed over",
        params: &[COLLECTION, param("presets", ParamType::Path(PathKind::Files), "preset files of the library")],
        kind: CHANGE,
        run: add,
        policy: POLICY,
    },
    CommandSpec {
        id: "collection.remove",
        label: "Take presets out of a collection, missing ones too; the presets stay",
        params: &[
            COLLECTION,
            param("presets", ParamType::Path(PathKind::Files), "the presets, as collection.list gives them"),
        ],
        kind: CHANGE,
        run: remove,
        policy: POLICY,
    },
    CommandSpec {
        id: "collection.delete",
        label: "Delete a collection; its presets stay. One that came from elsewhere goes to the system's Trash with its presets",
        params: &[COLLECTION],
        kind: CHANGE,
        run: delete,
        policy: POLICY,
    },
    CommandSpec {
        id: "preset.editMany",
        label: "Change the artist and tags of several of your own presets, as one step preset.undo takes back",
        params: &[
            param("presets", ParamType::Path(PathKind::Files), "the presets' files, at most 1000"),
            optional("artist", ParamType::Text, "the artist for all of them; an empty text takes it away"),
            optional("addTags", ParamType::Texts, "tags every one of them gets, at most 8"),
            optional("removeTags", ParamType::Texts, "tags taken from every one of them"),
        ],
        kind: CHANGE,
        run: edit_many,
        policy: POLICY,
    },
    CommandSpec {
        id: "preset.rename",
        label: "Rename one of your own presets; its collections, pins, tags and the devices that hold it follow",
        params: &[
            param("preset", ParamType::Path(PathKind::LibraryItem), "the preset's file"),
            param("name", ParamType::Text, "its new name"),
        ],
        kind: CHANGE,
        run: rename,
        policy: POLICY,
    },
    CommandSpec {
        id: "preset.undo",
        label: "Take back the last change to presets' details or to collections, or the last one to one preset's details",
        params: &[optional(
            "preset",
            ParamType::Path(PathKind::LibraryItem),
            "take back the last change to this preset's details, whatever was changed after it",
        )],
        kind: CHANGE,
        run: undo,
        policy: POLICY,
    },
    CommandSpec {
        id: "preset.redo",
        label: "Make the change preset.undo took back again",
        params: &[],
        kind: CHANGE,
        run: redo,
        policy: POLICY,
    },
];
