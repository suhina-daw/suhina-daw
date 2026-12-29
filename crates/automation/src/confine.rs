// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Path confinement for the commands an agent runs. `params` for every command is checked
//! here before it runs, so a file whose path an agent can name may only be one the
//! [`Workspace`] lets that agent at ([`docs/spec/browser.md`](../docs/spec/browser.md) ›
//! Commands): files read are inside a read root and made real, files written inside the write
//! root. Every caller of [`Session::execute`](suhina_session::Session::execute) under this crate's servers runs [`confine`] on
//! the params first: the MCP tools alone once, and a launch script's steps when its caller has
//! a workspace to confine with.

use std::path::Path;

use serde_json::{Value, json};

use suhina_session::{ParamType, PathKind};

use crate::workspace::{Workspace, display_path};

/// `params` with every path a command reads checked against the read root and made real
/// (`docs/spec/browser.md` › Commands), found by the type of each parameter
/// ([`ParamType::Path`]): files, folders, library items and places. The files and folders a
/// command writes are checked against the write root by that command's own rule
/// ([`confine_save`], [`confine_export`], [`confine_autosave`], [`confine_collect`],
/// [`confine_reverse`]); `source` is
/// the file the project was opened from or last saved to.
pub fn confine(workspace: &Workspace, id: &str, mut params: Value, source: Option<&Path>) -> Result<Value, String> {
    match id {
        "project.save" => confine_save(workspace, &mut params, source)?,
        "project.export" => confine_export(workspace, &mut params)?,
        "queue.add" | "queue.edit" | "queue.duplicate" => {
            if let Some(text) = params.get("path").and_then(Value::as_str) {
                params["path"] = json!(display_path(&workspace.writable_new_folder(text)?));
            }
        }
        "project.autosave" => confine_autosave(workspace, &params, source)?,
        "project.collect" => confine_collect(workspace, &mut params, source)?,
        "clip.reverse" => confine_reverse(workspace, source)?,
        // Copies are written only into a folder below the write root (#865); the files they read
        // are its `items`, checked below like any other.
        "library.copyTo" => {
            let folder = params.get("folder").and_then(Value::as_str).ok_or("folder must be a folder")?;
            params["folder"] = json!(display_path(&workspace.writable_folder(Path::new(folder))?));
        }
        // A move writes where the files go and takes them from where they are (#943): both the
        // folder and the folder of every item are below the write root.
        "library.moveTo" => {
            let folder = params.get("folder").and_then(Value::as_str).ok_or("folder must be a folder")?;
            params["folder"] = json!(display_path(&workspace.writable_folder(Path::new(folder))?));
            let items = params.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            for item in items {
                let path = Path::new(item.as_str().ok_or("items must be a list of file paths")?);
                workspace.writable_folder(path.parent().ok_or("an item has no folder")?)?;
            }
        }
        _ => {}
    }
    for param in suhina_session::params_of(id).unwrap_or_default() {
        let ParamType::Path(kind) = param.ty else { continue };
        let name = param.name;
        match kind {
            PathKind::File => confine_one_file(workspace, &mut params, name)?,
            PathKind::Files => {
                if let Some(paths) = params.get_mut(name).and_then(Value::as_array_mut) {
                    for path in paths.iter_mut() {
                        let given = path.as_str().ok_or_else(|| format!("{name} must be a list of file paths"))?;
                        *path = json!(display_path(&workspace.readable(given)?));
                    }
                }
            }
            PathKind::Folder => {
                if let Some(folder) = params.get(name).and_then(Value::as_str) {
                    params[name] = json!(display_path(&workspace.readable_folder(folder)?));
                }
            }
            PathKind::Place => confine_place(workspace, &mut params, name)?,
            PathKind::LibraryItem => confine_item(workspace, &mut params, name)?,
            // Checked by the command's own rule above.
            PathKind::WriteFile | PathKind::WriteFolder => {}
        }
    }
    if matches!(id, "device.add" | "track.add")
        && let Some(preset) = params.get("preset").and_then(Value::as_str)
    {
        for reference in suhina_session::instrument_preset_references(Path::new(preset))? {
            match reference {
                suhina_session::InstrumentPresetReference::Library => {
                    return Err("an agent cannot load a library-referenced Instrument source through a preset; use a collected preset inside the read root".into());
                }
                // A collected source or a fitted model beside the preset.
                suhina_session::InstrumentPresetReference::Collected(file) => {
                    workspace.readable(file.to_str().ok_or("a file the preset reads has no Unicode path")?)?;
                }
            }
        }
        // A drum kit preset carries the files its pads read; they are not command parameters,
        // so the path loop above cannot see them. Check every one that exists against the same root.
        for file in suhina_session::group_preset_audio_files(Path::new(preset)).map_err(|e| e.to_string())? {
            if file.exists() {
                workspace.readable(&file.display().to_string())?;
            }
        }
    }
    if id == "instrument.fitFolder"
        && let Some(folder) = params.get("path").and_then(Value::as_str)
    {
        // The folder is below the read root, but a link inside it can lead out of it, and the fit
        // reads every audio file the folder lists. Each must be below the read root too.
        for file in suhina_session::folder_audio_files(Path::new(folder))? {
            workspace
                .readable(&file.display().to_string())
                .map_err(|_| format!("{} leads outside the read root", file.display()))?;
        }
    }
    Ok(params)
}

/// A library item is a file, maybe a voice in a bank (`bank.syx#4`), unless it names a device, a
/// plug-in or a stock preset, which are not on disk.
fn confine_item(workspace: &Workspace, params: &mut Value, name: &str) -> Result<(), String> {
    if let Some(item) = params.get(name).and_then(Value::as_str)
        && !item.starts_with("device:")
        && !item.starts_with("plugin:")
        && !item.starts_with("stock:")
    {
        let (file, voice) = match item.rsplit_once('#') {
            Some((file, voice)) if voice.parse::<usize>().is_ok() => (file, Some(voice.to_string())),
            _ => (item, None),
        };
        let file = display_path(&workspace.readable(file)?);
        params[name] = json!(voice.map_or(file.clone(), |v| format!("{file}#{v}")));
    }
    Ok(())
}

/// `project.export` writes the audio file `path` (or `output`, the same thing) names, below
/// the write root only, an existing one replaced only with `overwrite: true` — the rules of
/// [`Workspace::writable`], the same as `project.render`'s file. The checked path goes back
/// in both aliases, so the command sees the one that was checked.
///
/// The alias is resolved as `project.export` itself resolves it in
/// [`suhina_session::export_from`]: the first of `path` and `output` that is a non-null
/// string decides, and nothing is trimmed — the checks see exactly what the command will use,
/// so no shape of input can have confinement resolve a different file than the command writes.
/// A value the command refuses on its own (a non-null non-text `path`, or nothing at all) is
/// left for the command to refuse with its own text.
fn confine_export(workspace: &Workspace, params: &mut Value) -> Result<(), String> {
    let overwrite = match params.get("overwrite") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("overwrite must be true or false".into()),
    };
    let resolved = params
        .get("path")
        .filter(|value| !value.is_null())
        .or_else(|| params.get("output").filter(|value| !value.is_null()))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(text) = resolved else {
        // The command itself asks for a path, or refuses what was given.
        return Ok(());
    };
    let target = if params.get("matrix").is_some_and(Value::is_object) {
        workspace.writable_new_folder(text)?
    } else {
        workspace.writable(text, overwrite)?
    };
    let shown = json!(display_path(&target));
    params["path"] = shown.clone();
    params["output"] = shown;
    Ok(())
}

/// `project.save` writes below the write root only. Its `path` must be there, with the extension
/// the format picks (`.suhina`, or `.dawproject` for a DAWproject copy); without a path it saves
/// over the project's own `.suhina` file, which must be there too. Either way an existing file is
/// replaced only with `overwrite: true`, an MCP parameter that is taken out before the command
/// runs.
fn confine_save(workspace: &Workspace, params: &mut Value, source: Option<&Path>) -> Result<(), String> {
    let overwrite = match params.get("overwrite") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("overwrite must be true or false".into()),
    };
    if let Some(object) = params.as_object_mut() {
        object.remove("overwrite");
    }
    let path = match params.get("path") {
        Some(Value::String(path)) if !path.trim().is_empty() => Some(path.as_str()),
        Some(Value::String(_)) | None | Some(Value::Null) => None,
        Some(_) => return Err("path must be text".into()),
    };
    let format = match params.get("format") {
        Some(Value::String(format)) => Some(format.as_str()),
        None | Some(Value::Null) => None,
        Some(_) => return Err("format must be text".into()),
    };
    if path.is_none() && source.is_none_or(|source| !suhina_session::is_project_file(source)) {
        // The command itself says it needs a path.
        return Ok(());
    }
    // The same destination the command resolves, after the format picks the extension, so the
    // file checked here is exactly the file the writer replaces.
    let (path, _) = suhina_session::save_destination(source, path, format)?;
    let text = path.to_str().ok_or("the path is not valid text")?;
    let target = if params.get("matrix").is_some_and(Value::is_object) {
        workspace.writable_new_folder(text)?
    } else {
        workspace.writable(text, overwrite)?
    };
    params["path"] = json!(display_path(&target));
    Ok(())
}

/// `project.autosave` writes a backup into `.backup` beside the project's file
/// (`docs/spec/backups.md`), so `now: true` needs that folder below the write root; backups before
/// critical operations would write there unasked, so agents cannot choose them.
fn confine_autosave(workspace: &Workspace, params: &Value, source: Option<&Path>) -> Result<(), String> {
    if params.get("interval").and_then(Value::as_str).is_some_and(|i| i.trim() == "critical") {
        return Err("agents cannot choose backups before critical operations; use now: true".into());
    }
    if params.get("now") == Some(&Value::Bool(true)) {
        let source = source.ok_or("over MCP only a project with a file below the write root can be backed up")?;
        let folder = source.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
        workspace.writable_folder(folder)?;
        let backups = folder.join(suhina_session::backup::FOLDER);
        if std::fs::symlink_metadata(&backups).is_ok() {
            workspace.writable_folder(&backups)?;
        }
    }
    Ok(())
}

/// `clip.reverse` writes the reversed audio into `Reversed` beside the project's file, a path the
/// command takes from the project rather than from a parameter: that folder is below the write
/// root, and so is a `Reversed` that is there already, so a symlink there cannot lead out.
fn confine_reverse(workspace: &Workspace, source: Option<&Path>) -> Result<(), String> {
    let source = source.ok_or("over MCP only a project with a file below the write root can have audio reversed")?;
    let folder = source.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    workspace.writable_folder(folder)?;
    let reversed = folder.join(suhina_session::REVERSED_FOLDER);
    if std::fs::symlink_metadata(&reversed).is_ok() {
        workspace.writable_folder(&reversed)?;
    }
    Ok(())
}

/// `project.collect` copies files into `Samples/Collected` of its folder, so that folder is below
/// the write root: the given `folder`, which may be new, or without one the folder of the
/// project's own file. A `Samples` or `Collected` that is there already must be below it too, so
/// a symlink there cannot lead the copies out.
fn confine_collect(workspace: &Workspace, params: &mut Value, source: Option<&Path>) -> Result<(), String> {
    let folder = match params.get("folder") {
        Some(Value::String(folder)) if !folder.trim().is_empty() => workspace.writable_new_folder(folder.trim())?,
        // The command would read a blank folder as the working folder, which nothing checked.
        Some(Value::String(_)) => return Err("folder must not be blank".into()),
        None | Some(Value::Null) => match source {
            Some(source) => {
                let folder = source.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                workspace.writable_folder(folder)?
            }
            // The command itself says it needs a folder.
            None => return Ok(()),
        },
        Some(_) => return Err("folder must be text".into()),
    };
    let mut inside = folder.clone();
    for part in suhina_session::COLLECTED {
        inside = inside.join(part);
        if std::fs::symlink_metadata(&inside).is_ok() {
            workspace.writable_folder(&inside)?;
        }
    }
    params["folder"] = json!(display_path(&folder));
    Ok(())
}

/// A folder `place` must be below the read root; `pinned`, `recent:…` and `tag:…` are the
/// library's own, no matter where the settings folder is.
fn confine_place(workspace: &Workspace, params: &mut Value, name: &str) -> Result<(), String> {
    if let Some(place) = params.get(name).and_then(Value::as_str)
        && place != "pinned"
        && !place.starts_with("recent:")
        && !place.starts_with("tag:")
    {
        params[name] = json!(display_path(&workspace.readable_folder(place)?));
    }
    Ok(())
}

fn confine_one_file(workspace: &Workspace, params: &mut Value, name: &str) -> Result<(), String> {
    if let Some(given) = params.get(name).and_then(Value::as_str) {
        let path = workspace.readable(given)?;
        params[name] = json!(display_path(&path));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A read root, a write root below it, and a folder outside both, in a temp folder.
    fn roots(name: &str) -> (std::path::PathBuf, Workspace) {
        let dir = std::env::temp_dir().join(format!("suhina-confine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        let workspace = Workspace::new(Some(&dir.join("in")), Some(&dir.join("in"))).unwrap();
        (dir, workspace)
    }

    /// The alias resolution matches `project.export`'s own ([`suhina_session`]'s `export_from`):
    /// the first of `path` and `output` that is a non-null non-empty text decides, untrimmed, so
    /// no input shape has confinement resolve a different file than the command writes.
    #[test]
    fn project_export_writes_only_what_was_checked_by_either_alias() {
        let (dir, workspace) = roots("export-alias");
        let confine_export = |params: Value| confine(&workspace, "project.export", params, None);
        // A null `path` with an `output` outside the root: confined through `output`.
        let outside = dir.join("elsewhere").join("mix.wav").display().to_string();
        assert!(confine_export(json!({ "path": Value::Null, "output": outside })).is_err());
        // A value in one alias that the command refuses leaves the command to refuse it: a
        // non-null non-text `path` is the one the command reads, whatever `output` says. Those
        // go through unchanged, to fail at the command with its own text.
        for params in [
            json!({}),
            json!({ "path": Value::Null, "output": Value::Null }),
            json!({ "path": 5, "output": "mix.wav" }),
            json!({ "path": true }),
            json!({ "path": "" }),
        ] {
            assert_eq!(confine_export(params.clone()).unwrap_or_default(), params, "{params}");
        }
        // The checked destination is put in both aliases, so neither names what was not checked.
        let ok = confine_export(json!({ "path": Value::Null, "output": "mix.wav" })).unwrap();
        assert!(Path::new(ok["path"].as_str().unwrap()).is_absolute());
        assert!(Path::new(ok["output"].as_str().unwrap()).is_absolute());
        assert_eq!(ok["output"], ok["path"]);
        // A name of spaces stays a name all the same — nothing is trimmed before the check —
        // and joins the write root like any relative path.
        let spaced = confine_export(json!({ "path": "  " })).unwrap();
        assert!(Path::new(spaced["path"].as_str().unwrap()).is_absolute(), "{spaced}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
#[path = "confine_tests.rs"]
mod from_the_tool_lists;
