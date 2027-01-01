// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Presets and collections as files for others, and opening such a file
//! (docs/spec/presets.md › Export and import, docs/decisions/0046-preset-collections.md).
//! A file from outside is read whole and checked before anything of it is written.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_device_registry::{MAX_SHARED_PRESET_BYTES, check_shared_preset};

use crate::collections::{
    Collection, ENDING, IMPORTED, MAX_COLLECTION_PRESETS, PRESET_ENDING, is_plain_file, library_preset, named,
};
use crate::commands::{Args, CommandKind, CommandSpec, Effect, ParamType, Target, optional, param};
use crate::preset_folders::ready_folder;
use crate::presets::{place_path, shown};
use crate::{Agents, CommandError, PathKind, Policy, Projects};

/// What an exported collection's file ends in.
pub(crate) const ZIP_ENDING: &str = ".collection.zip";
/// The most an exported collection takes, packed and unpacked.
const MAX_ZIP_BYTES: usize = 16 * 1024 * 1024;
const MAX_COLLECTION_BYTES: usize = 256 * 1024;

/// A file of an exported collection: its name and what it holds.
type PresetFile = (String, Vec<u8>);

/// Something that keeps a preset or a collection from being exported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFault {
    /// The preset it is about; `None` for the collection itself.
    pub preset: Option<PathBuf>,
    /// The preset's name, for a collection's preset.
    pub name: String,
    /// The field that is wrong, or `file` for the whole.
    pub field: &'static str,
    pub reason: String,
}

impl std::fmt::Display for ExportFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} {}", self.name, self.field, self.reason)
    }
}

/// The preset file at `path`, when it can be shared, or what is wrong with it.
fn shared(path: &Path, name: &str, author: &str) -> Result<Vec<u8>, Vec<ExportFault>> {
    let fault = |field, reason| ExportFault { preset: Some(path.to_path_buf()), name: name.to_owned(), field, reason };
    // A file over the limit is not a missing one: the kit presets of a drum kit can be large.
    let data = match suhina_fs::read_plain(path, MAX_SHARED_PRESET_BYTES) {
        Ok(data) => data,
        Err(suhina_fs::ReadError::TooLarge(_)) => {
            return Err(vec![fault("file", format!("is over {MAX_SHARED_PRESET_BYTES} bytes"))]);
        }
        Err(_) => return Err(vec![fault("file", "is missing".into())]),
    };
    let data = suhina_device_registry::with_default_author(&data, author).unwrap_or(data);
    let faults = check_shared_preset(&data);
    if faults.is_empty() {
        return Ok(data);
    }
    Err(faults.into_iter().map(|found| fault(found.field, found.reason)).collect())
}

/// The files of an exported collection, or everything that keeps it from being exported.
fn collected(base: &Path, collection: &Collection) -> Result<Vec<PresetFile>, Vec<ExportFault>> {
    let mut faults = Vec::new();
    let mut packed = collection.clone();
    let mut files: Vec<PresetFile> = Vec::new();
    let root = base.join("Presets");
    for preset in &mut packed.presets {
        let path = place_path(base, &preset.place).filter(|path| is_plain_file(&root, path));
        let Some(path) = path else {
            faults.push(ExportFault {
                preset: place_path(base, &preset.place),
                name: preset.name.clone(),
                field: "file",
                reason: "is missing; take it out of the collection or put its file back".into(),
            });
            continue;
        };
        let file = preset.place.rsplit('/').next().unwrap_or_default().to_owned();
        if files.iter().any(|(other, _)| other.to_lowercase() == file.to_lowercase()) {
            faults.push(ExportFault {
                preset: Some(path),
                name: preset.name.clone(),
                field: "name",
                reason: "is another preset's of the same device in the collection; rename one of them".into(),
            });
            continue;
        }
        match shared(&path, &preset.name, &collection.author) {
            Ok(data) => {
                preset.place.clone_from(&file);
                files.push((file, data));
            }
            Err(found) => faults.extend(found),
        }
    }
    let of_collection = |field, reason: &str| ExportFault {
        preset: None,
        name: collection.name.clone(),
        field,
        reason: reason.to_owned(),
    };
    if collection.presets.is_empty() {
        faults.push(of_collection("presets", "is empty; put a preset in the collection first"));
    }
    match packed.write() {
        Ok(bytes) => files.insert(0, (format!("{}{ENDING}", collection.name), bytes)),
        Err(error) => faults.push(of_collection("file", &error)),
    }
    if faults.is_empty() { Ok(files) } else { Err(faults) }
}

fn pack(files: &[PresetFile]) -> Result<Vec<u8>, String> {
    let failed = |e: &dyn std::fmt::Display| format!("the collection could not be packed: {e}");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        zip.start_file(name.as_str(), options).map_err(|e| failed(&e))?;
        zip.write_all(bytes).map_err(|e| failed(&e))?;
    }
    let bytes = zip.finish().map_err(|e| failed(&e))?.into_inner();
    if bytes.len() > MAX_ZIP_BYTES {
        return Err(format!("the collection is over {} MiB", MAX_ZIP_BYTES / (1024 * 1024)));
    }
    Ok(bytes)
}

/// An exported collection's collection file and presets, each with its file's name.
fn unpack(data: &[u8]) -> Result<(Collection, Vec<PresetFile>), String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| format!("not a collection: {e}"))?;
    if zip.len() > MAX_COLLECTION_PRESETS + 1 {
        return Err(format!("a collection holds at most {MAX_COLLECTION_PRESETS} presets"));
    }
    let mut collection = None;
    let mut files: Vec<PresetFile> = Vec::new();
    let mut total = 0usize;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| format!("not a collection: {e}"))?;
        let name = entry.name().map_err(|e| format!("not a collection: {e}"))?.into_owned();
        let plain = entry.is_file() && !entry.is_symlink() && !name.contains(['/', '\\', ':', '\0']);
        let most = match () {
            () if !plain => return Err("the collection has a file that is not a preset of its own".into()),
            () if name.ends_with(ENDING) => MAX_COLLECTION_BYTES,
            () if name.ends_with(PRESET_ENDING) => MAX_SHARED_PRESET_BYTES,
            () => return Err("the collection has a file that is not a preset".into()),
        };
        // What is read is capped, not what the zip says of itself.
        let mut bytes = Vec::new();
        entry.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("the collection is damaged: {e}"))?;
        total = total.saturating_add(bytes.len());
        if bytes.len() > most || total > MAX_ZIP_BYTES {
            return Err("the collection has a file that is too large".into());
        }
        if name.ends_with(ENDING) {
            if collection.replace(Collection::read(&bytes)?).is_some() {
                return Err("the file holds more than one collection".into());
            }
        } else if files.iter().any(|(other, _)| other.to_lowercase() == name.to_lowercase()) {
            return Err("the collection has two files of the same name".into());
        } else {
            files.push((name, bytes));
        }
    }
    let collection = collection.ok_or("the file holds no collection")?;
    let listed = collection.presets.iter().all(|preset| files.iter().any(|(name, _)| *name == preset.place));
    if !listed || collection.presets.len() != files.len() {
        return Err("the collection's list and its preset files are not the same".into());
    }
    for (file, bytes) in &files {
        check(file, bytes)?;
    }
    Ok((collection, files))
}

/// Refuses a preset file from outside that a shared preset could not be, or whose file's name is
/// not its own.
fn check(file: &str, data: &[u8]) -> Result<String, String> {
    if let Some(fault) = check_shared_preset(data).first() {
        return Err(format!("{}: {} {}", suhina_device_registry::printable(file), fault.field, fault.reason));
    }
    let preset = suhina_device_registry::preset(data, 1)?;
    let own = format!("{}.{}{PRESET_ENDING}", preset.name.trim(), preset.device);
    // A copy the system numbered while downloading is still that preset.
    if !file.to_lowercase().ends_with(&format!(".{}{PRESET_ENDING}", preset.device)) {
        return Err(format!(
            "{} is not named as a preset of {}",
            suhina_device_registry::printable(file),
            preset.device
        ));
    }
    Ok(own)
}

/// `name`, or the first numbered one that `taken` does not have.
fn free(name: &str, ending: &str, taken: impl Fn(&str) -> bool) -> Result<String, String> {
    std::iter::once(format!("{name}{ending}"))
        .chain((2..1000).map(|n| format!("{name} {n}{ending}")))
        .find(|name| !taken(name))
        .ok_or_else(|| format!("there are too many called {name}"))
}

/// A new, empty folder in `root` for files being written: made by this call, so taking it away
/// again takes nothing else.
fn staging_folder(root: &Path) -> std::io::Result<PathBuf> {
    for n in 0..1000 {
        let folder = root.join(format!(".suhina-new-{n}"));
        match std::fs::create_dir(&folder) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| folder),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "too many unfinished imports are left there"))
}

/// A single preset can be exported from a collection's row. Check membership again when
/// writing, as the collection may have changed while the save dialog was open.
fn default_author(base: &Path, params: &Value, path: &Path) -> Result<String, CommandError> {
    if !Args::new(params).has("collection") {
        return Ok(String::new());
    }
    let (_, _, collection, _) = named(base, params)?;
    if !collection.presets.iter().any(|entry| entry.path(base).as_deref() == Some(path)) {
        return Err("the preset is not in this collection".into());
    }
    Ok(collection.author)
}

fn faults_of(projects: &Projects, params: &Value) -> Result<Vec<ExportFault>, CommandError> {
    let base = projects.library_base().ok_or("the library's folder is not set")?;
    let args = Args::new(params);
    if args.has("collection") && !args.has("preset") {
        let (_, _, collection, _) = named(base, params)?;
        return Ok(collected(base, &collection).err().unwrap_or_default());
    }
    let path = PathBuf::from(args.text("preset")?);
    library_preset(base, &path).map_err(CommandError::new)?;
    let author = default_author(base, params, &path)?;
    Ok(shared(&path, &shown(&path), &author).err().unwrap_or_default())
}

impl Projects {
    /// What keeps the preset file or the collection `path` from being exported; empty when it can
    /// be.
    pub fn export_faults(&self, path: &Path, from_collection: Option<&Path>) -> Result<Vec<ExportFault>, CommandError> {
        let key = if path.to_string_lossy().ends_with(ENDING) { "collection" } else { "preset" };
        let mut params = json!({ key: path.display().to_string() });
        if let Some(collection) = from_collection {
            params["collection"] = json!(collection.display().to_string());
        }
        faults_of(self, &params)
    }
}

fn check_export(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let faults: Vec<Value> = faults_of(projects, params)?
        .iter()
        .map(|fault| {
            json!({
                "preset": fault.preset.as_ref().map(|path| path.display().to_string()), "name": fault.name,
                "field": fault.field, "reason": fault.reason,
            })
        })
        .collect();
    Ok(json!({ "ok": faults.is_empty(), "faults": faults }))
}

fn refuse(faults: &[ExportFault]) -> CommandError {
    let first = faults.first().map(ToString::to_string).unwrap_or_default();
    match faults.len() {
        0 | 1 => first.into(),
        n => format!("{first} (and {} more; preset.check lists them)", n - 1).into(),
    }
}

fn target(params: &Value, ending: &str) -> Result<PathBuf, CommandError> {
    let path = PathBuf::from(Args::new(params).text("path")?);
    let named = path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_lowercase();
        name.len() > ending.len() && name.ends_with(ending)
    });
    if named { Ok(path) } else { Err(format!("path must end in {ending}").into()) }
}

fn export_preset(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.library_base().ok_or("the library's folder is not set")?;
    let path = PathBuf::from(Args::new(params).text("preset")?);
    let preset = library_preset(base, &path).map_err(CommandError::new)?;
    let to = target(params, &format!(".{}{PRESET_ENDING}", preset.device))?;
    let author = default_author(base, params, &path)?;
    if !author.is_empty()
        && let Ok(dest) = to.canonicalize()
        && path.canonicalize().is_ok_and(|src| src == dest)
    {
        return Err("choose another file for the copy with the collection's author".into());
    }
    let data = shared(&path, &preset.name, &author).map_err(|faults| refuse(&faults))?;
    suhina_fs::write_atomic(&to, data).map_err(|e| CommandError::new(format!("{}: {e}", to.display())))?;
    Ok(json!({ "path": to.display().to_string(), "name": preset.name }))
}

fn export_collection(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.library_base().ok_or("the library's folder is not set")?;
    let (_, _, collection, _) = named(base, params)?;
    let to = target(params, ZIP_ENDING)?;
    let files = collected(base, &collection).map_err(|faults| refuse(&faults))?;
    let packed = pack(&files).map_err(CommandError::new)?;
    suhina_fs::write_atomic(&to, packed).map_err(|e| CommandError::new(format!("{}: {e}", to.display())))?;
    Ok(json!({
        "path": to.display().to_string(), "name": collection.name, "presets": collection.presets.len(),
    }))
}

/// `preset.import`: the presets of a preset file or an exported collection, in a folder of their
/// own below `Presets/Imported`.
fn import(projects: &mut Projects, params: &Value) -> Result<Value, CommandError> {
    let base = projects.library_base().ok_or("the library's folder is not set")?.to_path_buf();
    let path = PathBuf::from(Args::new(params).text("path")?);
    let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let read = |max| suhina_fs::read_plain(&path, max).map_err(|e| CommandError::new(e.message(&path, max)));
    let root = base.join("Presets").join(IMPORTED);
    let made = |e: std::io::Error| CommandError::new(format!("the library's {} folder: {e}", root.display()));
    let out = if file.to_lowercase().ends_with(".zip") {
        let (mut collection, files) = unpack(&read(MAX_ZIP_BYTES)?).map_err(CommandError::new)?;
        ready_folder(&base, &[IMPORTED]).map_err(CommandError::new)?;
        let folder = free(&collection.name, "", |name| root.join(name).exists()).map_err(CommandError::new)?;
        for preset in &mut collection.presets {
            preset.place = format!("{IMPORTED}/{folder}/{}", preset.place);
        }
        // Written beside its place first, so a write that fails leaves no half collection.
        let (staging, folder) = (staging_folder(&root).map_err(made)?, root.join(&folder));
        let write = || -> Result<(), String> {
            for (name, bytes) in &files {
                std::fs::write(staging.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
            }
            let list = staging.join(format!("{}{ENDING}", collection.name));
            std::fs::write(list, collection.write()?).map_err(|e| e.to_string())?;
            std::fs::rename(&staging, &folder).map_err(|e| e.to_string())
        };
        if let Err(error) = write() {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(CommandError::new(format!("the collection was not added: {error}")));
        }
        json!({
            "name": collection.name,
            "collection": folder.join(format!("{}{ENDING}", collection.name)).display().to_string(),
            "presets": files.iter().map(|(name, _)| folder.join(name).display().to_string()).collect::<Vec<_>>(),
        })
    } else if file.to_lowercase().ends_with(PRESET_ENDING) {
        let data = read(MAX_SHARED_PRESET_BYTES)?;
        let own = check(&file, &data).map_err(CommandError::new)?;
        ready_folder(&base, &[IMPORTED]).map_err(CommandError::new)?;
        let same = suhina_fs::read_plain(&root.join(&own), MAX_SHARED_PRESET_BYTES).is_ok_and(|there| there == data);
        let (name, ending) = own
            .strip_suffix(PRESET_ENDING)
            .and_then(|stem| stem.rsplit_once('.'))
            .map(|(name, device)| (name.to_owned(), format!(".{device}{PRESET_ENDING}")))
            .ok_or("the preset has no name")?;
        let to = if same { own } else { free(&name, &ending, |file| root.join(file).exists())? };
        let to = root.join(to);
        if !same {
            suhina_fs::write_atomic(&to, data).map_err(made)?;
        }
        json!({ "name": shown(&to), "collection": Value::Null, "presets": [to.display().to_string()] })
    } else {
        return Err(format!("path must be a preset ({PRESET_ENDING}) or a collection ({ZIP_ENDING})").into());
    };
    projects.presets_added(&root)?;
    Ok(out)
}

const CHANGE: CommandKind = CommandKind::on(Target::Library, Effect::Change);
const POLICY: Policy =
    Policy { heard: false, agents: Agents::Denied("the user keeps their library's presets"), ..Policy::DEFAULT };
const PRESET: crate::commands::Param =
    param("preset", ParamType::Path(PathKind::LibraryItem), "a preset's file in the library");
const COLLECTION: crate::commands::Param =
    param("collection", ParamType::Path(PathKind::LibraryItem), "a collection's file, as collection.list gives it");

pub(crate) static COMMANDS: &[CommandSpec<Projects>] = &[
    CommandSpec {
        id: "preset.check",
        label: "Check whether a preset or a collection can be exported: every fault with the preset and the field it is in",
        params: &[
            optional("preset", ParamType::Path(PathKind::LibraryItem), "a preset's file in the library"),
            optional(
                "collection",
                ParamType::Path(PathKind::LibraryItem),
                "a collection to check, or the collection to take the preset's default author from",
            ),
        ],
        kind: CommandKind::on(Target::Library, Effect::Read),
        run: check_export,
        policy: Policy { heard: false, ..Policy::DEFAULT },
    },
    CommandSpec {
        id: "preset.export",
        label: "Check a preset and write it as a file for others",
        params: &[
            PRESET,
            optional(
                "collection",
                ParamType::Path(PathKind::LibraryItem),
                "the collection to take a missing author from",
            ),
            param(
                "path",
                ParamType::Path(PathKind::WriteFile),
                "the file, ending in .<device>.preset.suhina as the preset's own",
            ),
        ],
        kind: CHANGE,
        run: export_preset,
        policy: POLICY,
    },
    CommandSpec {
        id: "collection.export",
        label: "Check a collection and write it with its presets as one file for others",
        params: &[
            COLLECTION,
            param("path", ParamType::Path(PathKind::WriteFile), "the file, ending in .collection.zip"),
        ],
        kind: CHANGE,
        run: export_collection,
        policy: POLICY,
    },
    CommandSpec {
        id: "preset.import",
        label: "Add the presets of a preset file or an exported collection to the library, in a folder of their own",
        params: &[param("path", ParamType::Path(PathKind::File), "a .preset.suhina or .collection.zip file")],
        kind: CHANGE,
        run: import,
        policy: POLICY,
    },
];
