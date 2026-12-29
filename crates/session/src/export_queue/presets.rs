// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A preset describes a repeatable export. Unlike a queued job it never holds
//! media, an output directory, or permission to replace a file.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use suhina_model::{ChannelRole, TrackId};

const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Library {
    version: u32,
    default: Option<String>,
    presets: BTreeMap<String, Preset>,
}

#[derive(Serialize, Deserialize)]
struct Preset {
    matrix: Value,
    sources: BTreeMap<u32, Binding>,
    single: bool,
    follow: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Binding {
    kind: String,
    name: String,
}

impl Binding {
    fn new(p: &Project, id: TrackId) -> Option<Self> {
        let kind = match p.channel_of_track(id)?.role {
            ChannelRole::Master => return None,
            ChannelRole::Effect => "Return",
            ChannelRole::Regular => "Track",
            ChannelRole::Submix if p.track(id)?.bus => "Bus",
            ChannelRole::Submix => "Group",
        };
        Some(Self { kind: kind.into(), name: p.shown_track_name(id) })
    }
}

// Replace references inside named mixes as well as cells. A preset can only be
// applied as a whole. Never silently omit a missing member from the user's mix.
fn map_tracks(
    matrix: &mut Value,
    mut visit: impl FnMut(&Value) -> Result<u32, CommandError>,
) -> Result<(), CommandError> {
    for range in matrix.get_mut("ranges").and_then(Value::as_array_mut).ok_or("missing preset ranges")? {
        for source in range.get_mut("sources").and_then(Value::as_array_mut).ok_or("missing preset sources")? {
            if source.is_object() {
                for track in source.get_mut("tracks").and_then(Value::as_array_mut).ok_or("invalid preset mix")? {
                    *track = json!(visit(track)?);
                }
            } else if source != "main" {
                *source = json!(visit(source)?);
            }
        }
    }
    Ok(())
}

impl Preset {
    fn capture(project: &Project, args: &Value) -> Result<Self, CommandError> {
        let mut matrix = args["matrix"].clone();
        if let Some(fields) = matrix.as_object_mut() {
            fields.remove("project");
            fields.remove("date");
        }
        let paths = export_preview(project, "Project", Path::new("."), &matrix)?;
        let single = args["single"] == true;
        let follow = args["followSelection"] == true;
        if single && paths.len() != 1 {
            return Err("a single file preset needs exactly one output".into());
        }
        if follow && !matrix["ranges"].as_array().is_some_and(|ranges| ranges.len() == 1) {
            return Err("following the selection needs one range".into());
        }
        let mut sources = BTreeMap::new();
        map_tracks(&mut matrix, |v| {
            let id = crate::commands::track_at(project, &json!({"source":v}), "source")?;
            sources.insert(id.0, Binding::new(project, id).ok_or("invalid preset source")?);
            Ok(id.0)
        })?;
        Ok(Self { matrix, sources, single, follow })
    }

    fn apply(&self, project: &Project, args: &Value) -> Result<Value, CommandError> {
        let mut candidates: BTreeMap<Binding, Vec<u32>> = BTreeMap::new();
        for t in &project.tracks {
            if let Some(key) = Binding::new(project, t.id) {
                candidates.entry(key).or_default().push(t.id.0);
            }
        }
        let manual = args["tracks"].as_array();
        if manual.is_some_and(|ids| ids.len() != self.sources.len()) {
            return Err("choose one track for each preset source".into());
        }
        let mut bindings = vec![];
        let mut remap = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (index, (old, source)) in self.sources.iter().enumerate() {
            let id = if let Some(ids) = manual {
                let id = ids
                    .get(index)
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or("invalid source ID")?;
                if !Binding::new(project, TrackId(id)).is_some_and(|b| b.kind == source.kind) {
                    return Err(format!("choose a {} for {}", source.kind, source.name).into());
                }
                Some(id)
            } else {
                match candidates.get(source).map(Vec::as_slice) {
                    Some([only]) => Some(*only),
                    _ => None,
                }
            };
            // Two different sources with the same name must not collapse into one.
            if let Some(t) = id {
                if !used.insert(t) {
                    if manual.is_some() {
                        return Err("choose distinct preset sources".into());
                    }
                } else {
                    remap.insert(*old, t);
                }
            }
            bindings.push(json!({"name":source.name,"kind":source.kind,"track":remap.get(old)}));
        }
        let mut result = json!({"bindings":bindings,"single":self.single,"followSelection":self.follow,"matrix":null});
        if remap.len() == self.sources.len() {
            let mut matrix = self.matrix.clone();
            map_tracks(&mut matrix, |v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .and_then(|n| remap.get(&n).copied())
                    .ok_or_else(|| "invalid preset binding".into())
            })?;
            export_preview(project, "Project", Path::new("."), &matrix)?;
            result["matrix"] = matrix;
        }
        Ok(result)
    }
}

/// Desktop entry point. The CLI and agents reach the same operation through
/// their own store. No plug-in gather is needed to edit a preset.
pub fn preset(project: &Project, id: &str, params: &Value) -> Result<Value, CommandError> {
    Store::desktop(directory()?).preset(project, id, params)
}

impl Store<'_> {
    pub(super) fn preset(&self, project: &Project, id: &str, args: &Value) -> Result<Value, CommandError> {
        let spec = COMMANDS
            .iter()
            .find(|s| s.id == id && id.starts_with("queue.preset"))
            .ok_or("unknown export preset command")?;
        check_params(id, spec.params, args)?;
        let write = matches!(id, "queue.presetSave" | "queue.presetRemove");
        let (file, _lock) = self.preset_file(write)?;
        let mut library: Library = match suhina_fs::read_plain(&file, LIMIT) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("invalid export presets: {e}"))?,
            Err(suhina_fs::ReadError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                Library { version: 1, default: None, presets: BTreeMap::new() }
            }
            Err(e) => return Err(e.message(&file, LIMIT).into()),
        };
        if library.version != 1 {
            return Err("unsupported export presets version".into());
        }
        let name = args["name"].as_str().unwrap_or_default().trim();
        if id != "queue.presets" && (name.is_empty() || name.len() > 128 || name.chars().any(char::is_control)) {
            return Err("enter a preset name up to 128 bytes".into());
        }
        let is_default = library.default.as_deref() == Some(name);
        match id {
            "queue.presetLoad" => {
                return library.presets.get(name).ok_or("unknown export preset")?.apply(project, args);
            }
            "queue.presetSave" => {
                if library.presets.contains_key(name) && args["replace"] != true {
                    return Err("that preset exists. Choose Update to replace it.".into());
                }
                library.presets.insert(name.to_owned(), Preset::capture(project, args)?);
                if args["default"] == true {
                    library.default = Some(name.to_owned());
                } else if is_default && args["default"] == false {
                    library.default = None;
                }
            }
            "queue.presetRemove" => {
                library.presets.remove(name).ok_or("unknown export preset")?;
                if is_default {
                    library.default = None;
                }
            }
            "queue.presets" => {}
            _ => return Err("unknown export preset command".into()),
        }
        if write {
            let bytes = serde_json::to_vec(&library).map_err(|e| e.to_string())?;
            if bytes.len() > LIMIT || library.presets.len() > 256 {
                return Err("the preset library is full".into());
            }
            self.atomic(&file, &bytes)?;
        }
        Ok(json!({"presets":library.presets.keys().collect::<Vec<_>>(),"default":library.default}))
    }
}
