// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina's own project file, `.suhina`: the project model (ADR 0001) as versioned JSON, so a
//! project can be saved and opened again with nothing lost, and read by people and agents
//! (ADR 0010, `docs/spec/suhina-format.md`).
//!
//! ```json
//! { "format": "suhina", "version": 3, "project": { "transport": { … }, "tracks": [ … ], … } }
//! ```
//!
//! Binary data (plug-in state, extensions) is base64. Audio files are referred to by path,
//! relative to the project file; [`rebase_audio`] moves those paths when a project is saved
//! somewhere else.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value, json};
use suhina_model::{
    Arrangement, ArrangementLane, AudioInput, AudioRegion, AutomationLane, AutomationPoint, Branch, CLIP_GAIN_MAX_DB,
    Channel, ChannelId, ChannelRole, Clip, ClipAudio, ClipContent, ClipId, ClipSwing, ContentId, ContentKinds,
    ContentLane, ControllerMapping, CrossfadeAssign, Crossfader, Device, DeviceGroup, DeviceId, DeviceInput,
    DeviceKind, DeviceParam, Extension, Extensions, FadeCurve, FadeShape, FollowAction, FollowKind, GAIN_POINT_RANGE,
    GainPoint, InputChannels, LaneData, LaneId, LaunchMode, LaunchQuantization, LaunchSettings, Launcher,
    LauncherColumn, LoopRange, MAX_CHANGE_BEAT, MAX_GAIN_POINTS, MAX_HIDDEN_PARAMS, MAX_INPUT_CHANNEL, MAX_KNOB_PARAMS,
    MAX_MAPPINGS, MAX_TEMPO_CHANGES, MAX_TIME_SIGNATURE_CHANGES, Macro, MacroMapping, MappedDevice, MappingSource,
    MappingTarget, Marker, MidiInput, MidiOutput, MidiPort, MidiTarget, ModulationMapping, Monitor, Note, Project, Rgb,
    SWING_RANGE, Scale, ScaleMode, Scene, SceneId, Send, SignalPoint, Slot, StretchMode, TakeLane, TapPoint,
    TempoPoint, TempoSource, TimeSignature, TimeSignatureChange, Track, TrackId, Transport, Vst2Inputs, WarpMarker,
    automation, max_clip_gain, valid_bpm,
};
use suhina_model::{ENVELOPE_RANGE, FORMANTS_RANGE, GRAIN_RANGE, SCATTER_RANGE, SliceAt, SliceTail, WarpSettings};
use suhina_model::{
    ExpressionKind, ExpressionPoint, MAX_CONTENT_EXPRESSION_POINTS, MAX_CURVE_POINTS, NoteExpression, Shared,
};
use suhina_model::{LaneGroup, LaneLayout, LaneRef, MAX_LAYOUT_GROUPS, MAX_LAYOUT_LANES};
use suhina_model::{MAX_PANEL_PAGE, MAX_PANEL_PAGES, PanelPage};

/// The file extension, without the dot.
pub const EXTENSION: &str = suhina_model::PROJECT_EXTENSION;
/// The `format` every file names.
const FORMAT: &str = "suhina";
/// The version every file is written as, and the newest this crate reads. It rises with every
/// change to what a file holds, so a Suhina that reads up to an older version refuses the file
/// rather than dropping what it does not know (ADR 0010 › Amendment: format versions,
/// `docs/spec/suhina-format.md` › Versions). Files of every earlier version are still read.
pub const VERSION: u64 = 37;
/// The same encoded size limit applies to opening, saving and backing up a project.
const MAX_FILE: u64 = 512 * 1024 * 1024;

/// Why a file could not be read as a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFileError(pub String);

impl fmt::Display for ProjectFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProjectFileError {}

impl From<String> for ProjectFileError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for ProjectFileError {
    fn from(message: &str) -> Self {
        Self(message.to_string())
    }
}

pub use suhina_model::{is_preset_file, is_project_file};

/// Reads a project file.
pub fn read_file(path: &Path) -> Result<Project, ProjectFileError> {
    let file = std::fs::File::open(path).map_err(|e| format!("could not open the project: {e}"))?;
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).map_err(|e| format!("could not read the project: {e}"))?;
    if text.len() as u64 > MAX_FILE {
        return Err(format!("the project is larger than {} MiB", MAX_FILE / 1024 / 1024).into());
    }
    from_json(&text)
}

/// Writes `project` to `path`: to a file beside it first, then moved over it, so a failed save
/// never leaves half a project.
pub fn write_file(path: &Path, project: &Project) -> Result<(), ProjectFileError> {
    write_file_with_limit(path, project, MAX_FILE)
}

fn write_file_with_limit(path: &Path, project: &Project, limit: u64) -> Result<(), ProjectFileError> {
    // Count the actual JSON bytes (including base64 and indentation) on the way to
    // the temporary file. Only a complete, readable-size project replaces the old one.
    suhina_fs::write_atomic_with(path, |file| {
        let mut out = CappedWriter::new(file, limit);
        serde_json::to_writer_pretty(&mut out, &project_document(project)).map_err(|e| {
            if out.over {
                std::io::Error::other(format!("the project is larger than {} MiB", limit / 1024 / 1024))
            } else {
                e.into()
            }
        })
    })
    .map_err(|e| ProjectFileError(format!("could not save {}: {e}", path.display())))
}

fn project_document(project: &Project) -> Value {
    json!({ "format": FORMAT, "version": VERSION, "project": project_value(project) })
}

/// The project as the text of a `.suhina` file.
pub fn to_json(project: &Project) -> String {
    serde_json::to_string_pretty(&project_document(project)).unwrap_or_default()
}

/// Reads the text of a `.suhina` file. The project must validate (ids unique, references
/// resolve), as an imported one must.
pub fn from_json(text: &str) -> Result<Project, ProjectFileError> {
    let root = serde_json::from_str::<Value>(text).map_err(|e| format!("the project is not JSON: {e}"))?;
    let root = root.as_object().ok_or("a project file is a JSON object")?;
    match root.get("format") {
        Some(Value::String(format)) if format == FORMAT => {}
        Some(Value::String(format)) => {
            // Named in the message, cut short: the text is the file's, so it may be anything.
            let found: String = format.chars().take(40).collect();
            return Err(format!("this is not a Suhina project: its format is \"{found}\", not \"{FORMAT}\"").into());
        }
        _ => return Err(format!("this is not a Suhina project: it does not name the format \"{FORMAT}\"").into()),
    }
    let version = root.get("version").and_then(Value::as_u64).ok_or("the project's version is missing")?;
    if version == 0 || version > VERSION {
        return Err(format!("the project is version {version}; this Suhina reads up to version {VERSION}").into());
    }
    let mut project = read_project(root.get("project").ok_or("the project is missing")?, version)?;
    if !holds_buses(version) && !from_a_bus_test_build(version, &project) {
        project.returns_last();
        project.drop_silent_sends();
    }
    check_project_returns(&project)?;
    project.validate().map_err(|errors| {
        let list: Vec<String> = errors.iter().take(5).map(ToString::to_string).collect();
        format!("the project does not hold together: {}", list.join("; "))
    })?;
    Ok(project)
}

/// Whether a file of `version` may hold buses, and with them tracks in the order they show in and
/// only the sends they were given. That came with version 37; version 30 is the one the first test
/// builds of buses wrote, and versions 31 to 36, written without them, have none of it.
fn holds_buses(version: u64) -> bool {
    version >= 37 || version == 30
}

/// Whether `project`, read from a file of `version`, was written by a test build of buses from
/// before they were merged, which called its files version 32, 33 or 35 too: only those have a
/// bus or an FX track among the others. Each was built before next's version of that number was.
fn from_a_bus_test_build(version: u64, project: &Project) -> bool {
    matches!(version, 32 | 33 | 35) && project.tracks.iter().any(|t| t.bus || t.among_tracks)
}

/// The format and key of a content's extension that names the file its audio is the reverse of
/// (`clip.reverse`): JSON with `file` and `absoluteFile`, which [`rebase_audio`] moves.
pub const REVERSED_FROM: (&str, &str) = ("suhina", "reversedFrom");

/// Where a project's audio file was read from, for [`rebase_audio`]: given the path a clip or
/// device names (relative to the folder it is moved from) and its absolute path, the file that
/// was decoded for it, or `None` when none was.
pub type FoundAudio<'a> = &'a dyn Fn(&str, Option<&str>) -> Option<PathBuf>;

/// Moves the audio file paths of `project` from `from` (the folder they are relative to now)
/// to `to` (the folder of the file it is saved in): each relative path is written relative to
/// `to` where both are on one drive, and the absolute path is kept for when it does not resolve.
///
/// Where each file is comes from `found`, the file that was decoded for it: this looks at nothing
/// on disk, so a path a project names that was never read (a network share, a device path) is
/// not touched when it is saved, or backed up while it is open (#617). A file `found` does not
/// know is moved by its name alone, its absolute path kept as the project has it.
pub fn rebase_audio(project: &mut Project, from: &Path, to: &Path, found: FoundAudio<'_>) {
    let to = project_folder(to);
    // The absolute path to write and the file to make the relative path from.
    let place = |source: &str, absolute: Option<&str>| -> (PathBuf, Option<String>) {
        match found(source, absolute) {
            Some(file) => {
                let file = normalize(&std::path::absolute(&file).unwrap_or(file));
                let text = file.display().to_string();
                (file, Some(text))
            }
            None => {
                let here = from.join(source);
                (normalize(&std::path::absolute(&here).unwrap_or(here)), absolute.map(str::to_owned))
            }
        }
    };
    // Samplers inside device groups too, each found by its path in its channel.
    for channel in &mut project.channels {
        let paths: Vec<Vec<usize>> = suhina_model::walk_devices(&channel.devices)
            .into_iter()
            .filter(|(_, device)| device.sample_file().is_some())
            .map(|(path, _)| path)
            .collect();
        for path in paths {
            let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &path) else { continue };
            let Some(source) = device.sample_file().map(str::to_owned) else { continue };
            let (file, absolute) = place(&source, device.sample_absolute_file());
            let relative = relative_to(&file, &to).map_or_else(|| source.clone(), |p| slashes(&p));
            let absolute = absolute.unwrap_or_else(|| file.display().to_string());
            device.set_sample_reference(&relative, &absolute);
        }
    }
    for content in &mut project.contents {
        // The file a reversed clip came from is moved as a clip's file is, so that an opened
        // project still finds it under the name its audio is decoded by.
        for extension in &mut content.extensions.0 {
            if (extension.format.as_str(), extension.key.as_str()) != REVERSED_FROM {
                continue;
            }
            let Ok(mut value) = serde_json::from_slice::<Value>(&extension.data) else { continue };
            let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
            let Some(source) = text("file").filter(|f| !f.is_empty()) else { continue };
            let (file, absolute) = place(&source, text("absoluteFile").as_deref());
            let Some(object) = value.as_object_mut() else { continue };
            if let Some(relative) = relative_to(&file, &to) {
                object.insert("file".into(), slashes(&relative).into());
            }
            object.insert("absoluteFile".into(), absolute.unwrap_or_else(|| file.display().to_string()).into());
            extension.data = value.to_string().into_bytes();
        }
        for lane in &mut content.lanes {
            let LaneData::Audio(region) = &mut lane.data else { continue };
            // An empty audio clip has no file yet: nothing to move.
            if region.file.is_empty() {
                continue;
            }
            let (file, absolute) = place(&region.file, region.absolute_file.as_deref());
            if let Some(relative) = relative_to(&file, &to) {
                region.file = slashes(&relative);
            }
            region.absolute_file = Some(absolute.unwrap_or_else(|| file.display().to_string()));
        }
    }
}

/// The paths of the Faust devices in `channel`, depth-first, for [`rebase_faust`] and
/// [`resolve_faust`].
fn faust_paths(channel: &Channel) -> Vec<Vec<usize>> {
    suhina_model::walk_devices(&channel.devices)
        .into_iter()
        .filter(|(_, device)| matches!(device.kind, DeviceKind::Faust { .. }))
        .map(|(path, _)| path)
        .collect()
}

/// Writes a Faust device's source path as the project is saved into `to`: an absolute path under
/// that folder becomes relative to it, so a moved or shared folder still finds it; a source
/// outside the folder stays absolute. The reverse is [`resolve_faust`].
pub fn rebase_faust(project: &mut Project, to: &Path) {
    let to = project_folder(to);
    for channel in &mut project.channels {
        for path in faust_paths(channel) {
            let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &path) else { continue };
            let DeviceKind::Faust { path: source } = &mut device.kind else { continue };
            let file = normalize(Path::new(source));
            if !file.is_absolute() {
                continue;
            }
            if file.starts_with(&to)
                && let Some(relative) = relative_to(&file, &to)
            {
                *source = slashes(&relative);
            }
        }
    }
}

/// Resolves a Faust device's relative source path against `folder` as a project opens; an
/// absolute path stays as the file has it. A relative path that climbs out of `folder` stays as
/// the file wrote it: the project opens, the device reports its source missing, and Collect
/// refuses to follow it. The reverse is [`rebase_faust`].
pub fn resolve_faust(project: &mut Project, folder: &Path) {
    let folder = project_folder(folder);
    for channel in &mut project.channels {
        for path in faust_paths(channel) {
            let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &path) else { continue };
            let DeviceKind::Faust { path: source } = &mut device.kind else { continue };
            let file = Path::new(source);
            if file.is_absolute() {
                continue;
            }
            let joined = normalize(&folder.join(file));
            if joined.starts_with(&folder) {
                *source = joined.display().to_string();
            }
        }
    }
}

// A bare project filename has an empty parent. absolute("") fails, leaving
// relative_to with no base to strip from a decoded file's absolute path.
fn project_folder(to: &Path) -> PathBuf {
    let folder = if to.as_os_str().is_empty() { Path::new(".") } else { to };
    normalize(&std::path::absolute(folder).unwrap_or_else(|_| folder.into()))
}

/// `path` with `.` and `..` resolved without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `path` relative to the folder `base`, both absolute; `None` across drives.
fn relative_to(path: &Path, base: &Path) -> Option<PathBuf> {
    let (mut a, mut b) = (path.components().peekable(), base.components().peekable());
    match (a.peek(), b.peek()) {
        (Some(Component::Prefix(x)), Some(Component::Prefix(y))) if x != y => return None,
        _ => {}
    }
    while let (Some(x), Some(y)) = (a.peek(), b.peek()) {
        if x != y {
            break;
        }
        a.next();
        b.next();
    }
    let mut relative = PathBuf::new();
    for _ in b {
        relative.push("..");
    }
    relative.extend(a);
    Some(relative)
}

/// A path written with `/`, the same on every system.
fn slashes(path: &Path) -> String {
    path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

// Writing.

fn project_value(p: &Project) -> Value {
    let mut out = Map::new();
    let mut transport = json!({
        "tempo_bpm": number(p.transport.tempo_bpm),
        "time_signature": [p.transport.time_signature.numerator, p.transport.time_signature.denominator],
    });
    // Left out when the project does not swing (#1221, version 11).
    if p.transport.swing != 0.0 {
        transport["swing"] = json!(number(p.transport.swing));
    }
    // Left out when there is no loop region, so such a project is written as before.
    if let Some(range) = p.transport.loop_range {
        transport["loop"] =
            json!({ "start": number(range.start), "end": number(range.end), "enabled": p.transport.loop_enabled });
    }
    // The changes are written only when there are some, so a project without them is saved as
    // it always was.
    if let Some(t) = transport.as_object_mut() {
        if !p.transport.tempo_changes.is_empty() {
            let changes = p.transport.tempo_changes.iter();
            t.insert(
                "tempo_changes".into(),
                changes.map(|c| json!({ "beat": number(c.beat), "bpm": number(c.bpm), "ramp": c.ramp })).collect(),
            );
        }
        if !p.transport.time_signature_changes.is_empty() {
            let changes = p.transport.time_signature_changes.iter();
            t.insert(
                "time_signature_changes".into(),
                changes
                    .map(|c| {
                        json!({ "bar": c.bar, "time_signature": [c.time_signature.numerator, c.time_signature.denominator] })
                    })
                    .collect(),
            );
        }
    }
    out.insert("transport".into(), transport);
    // Version 17: left out while the crossfader is centered.
    if p.crossfader.0 != Crossfader::CENTER {
        out.insert("crossfader".into(), json!(number(p.crossfader.0)));
    }
    out.insert("tracks".into(), p.tracks.iter().map(track_value).collect());
    out.insert("channels".into(), p.channels.iter().map(channel_value).collect());
    out.insert("contents".into(), p.contents.iter().map(content_value).collect());
    let mut arrangement = json!({ "lanes": p.arrangement.lanes.iter().map(|lane| {
        let mut out = json!({
            "name": lane.name,
            "track": lane.track.map(|t| t.0),
            "clips": lane.clips.iter().map(clip_value).collect::<Vec<_>>(),
        });
        with_id(&mut out, lane.id.0);
        out
    }).collect::<Vec<_>>() });
    // Left out when there are none, so a project without markers is written as before.
    if !p.arrangement.markers.is_empty() {
        // A marker's id lives only while the project is open, so it is not written (#763 › 1).
        arrangement["markers"] =
            p.arrangement.markers.iter().map(|m| json!({ "beat": number(m.beat), "name": m.name })).collect();
    }
    // Take lanes (#909), left out when there are none, so a project without is written as before.
    if !p.arrangement.takes.is_empty() {
        arrangement["takes"] = p
            .arrangement
            .takes
            .iter()
            .map(|t| {
                let mut take = json!({
                    "track": t.track.0,
                    "name": t.name,
                    "clips": t.clips.iter().map(clip_value).collect::<Vec<_>>(),
                });
                // A take's own color (#989), left out while it takes the palette's.
                if let Some(Rgb(r, g, b)) = t.color {
                    take["color"] = json!(format!("#{r:02X}{g:02X}{b:02X}"));
                }
                take
            })
            .collect();
    }
    out.insert("arrangement".into(), arrangement);
    let launcher = json!({
        "scenes": p.launcher.scenes.iter().map(scene_value).collect::<Vec<_>>(),
        "columns": p.launcher.columns.iter().map(|c| json!({
            "track": c.track.0,
            "slots": c.slots.iter().map(|s| json!({ "clip": s.clip.as_ref().map(clip_value), "has_stop": s.has_stop })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });
    out.insert("launcher".into(), launcher);
    // From version 9 (#1162); left out when there are none, so a project without mappings is
    // written as before. The launcher's `mappings` of earlier versions is never written again.
    if !p.controller_mappings.is_empty() {
        out.insert("controller_mappings".into(), p.controller_mappings.iter().map(mapping_value).collect());
    }
    // From version 31: LFO modulation mappings, left out when there are none.
    if !p.modulations.is_empty() {
        out.insert(
            "modulations".into(),
            Value::Array(
                p.modulations
                    .iter()
                    .map(|m| {
                        let mut value = json!({
                            "source": m.source.0,
                            "target": m.target.0,
                            "slot": m.slot,
                            "param": m.param,
                            "min": number(m.min),
                            "max": number(m.max),
                        });
                        // Bipolar is the default; only an explicit unipolar rule is written.
                        if !m.bipolar
                            && let Some(o) = value.as_object_mut()
                        {
                            o.insert("bipolar".into(), serde_json::Value::Bool(false));
                        }
                        value
                    })
                    .collect(),
            ),
        );
    }
    // From version 11 (#1322); left out when no channel's lanes were laid out.
    if !p.lane_layouts.is_empty() {
        out.insert("lane_layouts".into(), p.lane_layouts.iter().map(lane_layout_value).collect());
    }
    // From version 32; left out while every device's panel shows its first page.
    if !p.panel_pages.is_empty() {
        let pages: Vec<Value> =
            p.panel_pages.iter().map(|page| json!({ "device": page.device.0, "page": page.page })).collect();
        out.insert("panel_pages".into(), Value::Array(pages));
    }
    // From version 18 (#1082): the devices folded to a strip, by id, in order, each once; left out
    // when none is.
    if !p.collapsed_devices.is_empty() {
        let mut ids: Vec<u32> = p.collapsed_devices.iter().map(|d| d.0).collect();
        ids.sort_unstable();
        ids.dedup();
        out.insert("collapsed_devices".into(), json!(ids));
    }
    // Left out when there is none, so a project without one is written as before.
    if let Some(scale) = p.default_scale {
        out.insert("default_scale".into(), scale_value(scale));
    }
    // The counter the ids came from, so an id is never handed out twice (ADR 0025); left out
    // while nothing has an id.
    if p.next_id != 0 {
        out.insert("next_id".into(), json!(p.next_id));
    }
    with_extensions(&mut out, &p.extensions);
    Value::Object(out)
}

/// Writes an object's `id`, unless it has none yet (0): a reader gives it one then.
fn with_id(value: &mut Value, id: u32) {
    if let (Some(map), true) = (value.as_object_mut(), id != 0) {
        map.insert("id".into(), json!(id));
    }
}

/// An object's `id`, or 0 (none: [`Project::assign_ids`] gives it one) when it is missing, as in
/// a file written before ids. An id is from 1 to `u32::MAX - 1`; the largest value is never one,
/// so the counter can always name the next.
fn read_id(o: &Obj, at: &str) -> Result<u32, ProjectFileError> {
    match o.get("id") {
        None | Some(Value::Null) => Ok(0),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n != 0 && n != u32::MAX)
            .ok_or_else(|| ProjectFileError(format!("{at}.id: expected a whole number from 1 to {}", u32::MAX - 1))),
    }
}

fn track_value(t: &Track) -> Value {
    let mut out = json!({
        "id": t.id.0,
        "name": t.name,
        "color": t.color.map(|Rgb(r, g, b)| format!("#{r:02X}{g:02X}{b:02X}")),
        "notes": t.content.notes,
        "audio": t.content.audio,
        "channel": t.channel.map(|c| c.0),
        "parent": t.parent.map(|p| p.0),
    });
    // Version 17: left out while the track is off the crossfader.
    if t.crossfade_assign != CrossfadeAssign::Off {
        let assign = match t.crossfade_assign {
            CrossfadeAssign::A => "a",
            CrossfadeAssign::B => "b",
            CrossfadeAssign::Off => "off",
        };
        if let Some(map) = out.as_object_mut() {
            map.insert("crossfade_assign".into(), assign.into());
        }
    }
    if let Some(map) = out.as_object_mut() {
        // Only a presentation folder says so (#1416).
        if t.folder {
            map.insert("folder".into(), json!(true));
        }
        // Version 20: only a frozen track says so (`docs/spec/track-freeze.md`).
        if t.frozen {
            map.insert("frozen".into(), json!(true));
        }
        // Version 33: only a bus says so (`docs/spec/buses.md`).
        if t.bus {
            map.insert("bus".into(), json!(true));
        }
        // Version 33: only an FX track put among the others says so (`docs/spec/fx-tracks.md`).
        if t.among_tracks {
            map.insert("among_tracks".into(), json!(true));
        }
        // Left out while it is the default: every port, every channel.
        if t.midi_input != MidiInput::default() {
            let port = match &t.midi_input.port {
                MidiPort::All => Value::String("all".into()),
                MidiPort::Nothing => Value::String("none".into()),
                MidiPort::Named(name) => json!({ "name": name }),
            };
            let monitor = match t.midi_input.monitor {
                Monitor::Auto => "auto",
                Monitor::In => "in",
                Monitor::Off => "off",
            };
            map.insert(
                "midi_input".into(),
                json!({ "port": port, "channel": t.midi_input.channel, "monitor": monitor }),
            );
        }
        // Left out while it is the default: the notes go nowhere else.
        if t.midi_output != MidiOutput::default() {
            let target = match &t.midi_output.target {
                MidiTarget::Nothing => Value::String("none".into()),
                MidiTarget::Port(name) => json!({ "port": name }),
                MidiTarget::Track(id) => json!({ "track": id.0 }),
            };
            map.insert("midi_output".into(), json!({ "to": target, "channel": t.midi_output.channel }));
        }
        // Left out while it is the default: no input, monitored automatically.
        if t.audio_input != AudioInput::default() {
            let channels = match t.audio_input.channels {
                InputChannels::None => json!([]),
                InputChannels::Mono(c) => json!([c]),
                InputChannels::Stereo(c) => json!([c, c.saturating_add(1)]),
            };
            let monitor = match t.audio_input.monitor {
                Monitor::Auto => "auto",
                Monitor::In => "in",
                Monitor::Off => "off",
            };
            map.insert("audio_input".into(), json!({ "channels": channels, "monitor": monitor }));
        }
        with_extensions(map, &t.extensions);
    }
    out
}

fn channel_value(c: &Channel) -> Value {
    let role = match c.role {
        ChannelRole::Regular => "regular",
        ChannelRole::Master => "master",
        ChannelRole::Effect => "effect",
        ChannelRole::Submix => "submix",
    };
    let mut out = json!({
        "id": c.id.0,
        "name": c.name,
        "role": role,
        "volume": number(c.volume),
        "pan": number(c.pan),
        "mute": c.mute,
        "solo": c.solo,
        "output": c.output.map(|o| o.0),
        "sends": c.sends.iter().map(|s| json!({ "target": s.target.0, "level": number(s.level), "pre_fader": s.pre_fader })).collect::<Vec<_>>(),
        "devices": c.devices.iter().map(device_value).collect::<Vec<_>>(),
    });
    if let Some(map) = out.as_object_mut() {
        // Written only when on, so a project without a cued track reads as it did before.
        if c.cue {
            map.insert("cue".into(), json!(true));
        }
        if !c.automation.is_empty() {
            map.insert("automation".into(), lanes_value(&c.automation));
        }
        with_extensions(map, &c.extensions);
    }
    out
}

/// Automation lanes: a lane's `enabled` and a point's `curve` are written only when they are not
/// the default (on, a straight line), so files keep their shape.
fn lanes_value(lanes: &[AutomationLane]) -> Value {
    let lanes: Vec<Value> = lanes
        .iter()
        .map(|lane| {
            let points: Vec<Value> = lane
                .points
                .iter()
                .map(|p| {
                    let mut point = json!({ "beat": number(p.beat), "value": number(p.value) });
                    if !p.curve.is_straight()
                        && let Some(map) = point.as_object_mut()
                    {
                        map.insert("curve".into(), json!(p.curve.to_array().map(number)));
                    }
                    point
                })
                .collect();
            let mut out = json!({ "param": lane.param, "points": points });
            if !lane.enabled
                && let Some(map) = out.as_object_mut()
            {
                map.insert("enabled".into(), Value::Bool(false));
            }
            out
        })
        .collect();
    Value::Array(lanes)
}

fn follow_value(f: &FollowAction) -> Value {
    json!({
        "enabled": f.enabled,
        "time": number(f.time),
        "linked": f.linked,
        "a": f.action_a.name(),
        "b": f.action_b.name(),
        "chance_a": f.chance_a,
        "chance_b": f.chance_b,
    })
}

fn device_value(d: &Device) -> Value {
    let kind = match &d.kind {
        DeviceKind::Builtin(id) => json!({ "type": "builtin", "id": id }),
        DeviceKind::Sd => json!({ "type": "sd" }),
        DeviceKind::Faust { path } => json!({ "type": "faust", "path": path }),
        DeviceKind::Clap { id } => json!({ "type": "clap", "id": id }),
        DeviceKind::Vst3 { id } => json!({ "type": "vst3", "id": id }),
        // From version 34: `inputs`, the selected build, left out when it is not known.
        DeviceKind::Vst2 { id, inputs } => {
            let mut kind = json!({ "type": "vst2", "id": id });
            if let Some(inputs) = inputs {
                kind["inputs"] = json!(*inputs as u8);
            }
            kind
        }
        DeviceKind::Au { id } => json!({ "type": "au", "id": id }),
        DeviceKind::Au3 { id } => json!({ "type": "au3", "id": id }),
        DeviceKind::Foreign { format, id } => json!({ "type": "foreign", "format": format, "id": id }),
        DeviceKind::Group(group) => group_value(group),
    };
    let mut out = json!({
        "name": d.name,
        "kind": kind,
        "enabled": d.enabled,
        "state": d.state.as_ref().map(|s| BASE64.encode(s)),
        "params": d.params.iter().map(|p| json!({ "id": p.id, "value": number(p.value) })).collect::<Vec<_>>(),
    });
    if let Some(map) = out.as_object_mut() {
        if d.id.is_some() {
            map.insert("id".into(), json!(d.id.0));
        }
        // Only devices with automation say so, so files without any keep their shape.
        if !d.automation.is_empty() {
            map.insert("automation".into(), lanes_value(&d.automation));
        }
        // Only a channel's clip host says so (#990), so other devices keep their shape.
        if d.clip_host {
            map.insert("clip_host".into(), json!(true));
        }
        // Only an instrument whatever its plug-in is now says so (#1416).
        if d.instrument {
            map.insert("instrument".into(), json!(true));
        }
        // From version 29: the plug-in parameters its panel leaves out, and those it draws as
        // knobs, in order, each once; left out when it has none, so every other device keeps its
        // shape.
        for (key, ids) in [("hidden_params", &d.hidden_params), ("knob_params", &d.knob_params)] {
            if !ids.is_empty() {
                let mut ids = ids.clone();
                ids.sort_unstable();
                ids.dedup();
                map.insert(key.into(), json!(ids));
            }
        }
        // Only a device with a key (sidechain) says so, so other devices keep their shape.
        if !d.inputs.is_empty() {
            let inputs: Vec<Value> = d
                .inputs
                .iter()
                .map(|i| {
                    let mut input = json!({
                        "port": i.port,
                        "source": { "channel": i.source.channel().0, "tap": i.source.tap().name() },
                        "gain": number(i.gain),
                    });
                    // Written only when off: a key is read unless it says otherwise.
                    if !i.enabled {
                        input["enabled"] = Value::Bool(false);
                    }
                    input
                })
                .collect();
            map.insert("inputs".into(), Value::Array(inputs));
        }
        with_extensions(map, &d.extensions);
    }
    out
}

fn group_value(g: &DeviceGroup) -> Value {
    let branches: Vec<Value> = g
        .branches
        .iter()
        .map(|b| {
            let mut out = json!({
                "name": b.name,
                "volume": number(b.volume),
                "pan": number(b.pan),
                "mute": b.mute,
                "solo": b.solo,
                "devices": b.devices.iter().map(device_value).collect::<Vec<_>>(),
            });
            // From version 27; left out at the defaults every earlier file has.
            let defaults =
                (b.key_low == 0, b.key_high == 127, b.velocity_low == 1, b.velocity_high == 127, b.choke == 0);
            let (key_low, key_high, velocity_low, velocity_high, choke) = defaults;
            if let Some(map) = out.as_object_mut() {
                for (key, value, is_default) in [
                    ("key_low", b.key_low, key_low),
                    ("key_high", b.key_high, key_high),
                    ("velocity_low", b.velocity_low, velocity_low),
                    ("velocity_high", b.velocity_high, velocity_high),
                    ("choke", b.choke, choke),
                ] {
                    if !is_default {
                        map.insert(key.into(), json!(value));
                    }
                }
                if let Some(note) = b.out_note {
                    map.insert("out_note".into(), json!(note));
                }
                if b.sends.iter().any(|s| *s != 0.0) {
                    map.insert("sends".into(), json!(b.sends));
                }
                with_extensions(map, &b.extensions);
            }
            out
        })
        .collect();
    let macros: Vec<Value> = g
        .macros
        .iter()
        .map(|m| {
            let mappings: Vec<Value> = m
                .mappings
                .iter()
                .filter_map(|x| {
                    // From version 7 the device's id (#763 › 1). A device with none yet (a
                    // project built without a session) is written by its path in the group,
                    // which every version reads; a mapping whose device is gone is left out, as
                    // no reader could place it.
                    let device = match x.device {
                        MappedDevice::Id(id) => {
                            g.inner_devices().iter().any(|(_, d)| id.is_some() && d.id == id).then(|| json!(id.0))?
                        }
                        MappedDevice::Nth(n) => {
                            let inner = g.inner_devices();
                            let (path, d) = inner.get(usize::try_from(n).ok()?)?;
                            if d.id.is_some() { json!(d.id.0) } else { json!(path) }
                        }
                    };
                    let mut mapping =
                        json!({ "device": device, "param": x.param, "min": number(x.min), "max": number(x.max) });
                    if x.legacy_controls
                        && let Some(map) = mapping.as_object_mut()
                    {
                        map.insert("legacy_controls".into(), Value::Bool(true));
                    }
                    Some(mapping)
                })
                .collect();
            json!({ "name": m.name, "mappings": mappings })
        })
        .collect();
    let mut out = json!({ "type": "group", "branches": branches, "macros": macros });
    if !g.returns.is_empty()
        && let Some(map) = out.as_object_mut()
    {
        let returns: Vec<Value> = g
            .returns
            .iter()
            .map(|r| {
                let mut map = json!({
                    "name": r.name,
                    "volume": number(r.volume),
                    "mute": r.mute,
                    "devices": r.devices.iter().map(device_value).collect::<Vec<_>>(),
                });
                if let Some(m) = map.as_object_mut() {
                    with_extensions(m, &r.extensions);
                }
                map
            })
            .collect();
        map.insert("returns".into(), Value::Array(returns));
    }
    // From version 27: a drum kit; left out for an ordinary group, as every earlier file is.
    if g.drum_kit
        && let Some(map) = out.as_object_mut()
    {
        map.insert("drum_kit".into(), Value::Bool(true));
    }
    out
}

/// Refuses any device in a channel that is not an effect inside a drum kit's return.
fn check_project_returns(project: &Project) -> Result<(), ProjectFileError> {
    for channel in &project.channels {
        for (position, device) in channel.devices.iter().enumerate() {
            check_returns(device, &format!("channel {} device {position}", channel.id.0))?;
        }
    }
    Ok(())
}

/// Refuses non-effect devices inside the returns of any group in `device`, including nested
/// groups. The session checks the same roles before playback; project files and presets need it
/// while reading because returns allow effects, effect groups and effect plug-ins only.
fn check_returns(device: &Device, at: &str) -> Result<(), ProjectFileError> {
    let Some(group) = device.as_group() else { return Ok(()) };
    for (r, ret) in group.returns.iter().enumerate() {
        for (i, inner) in ret.devices.iter().enumerate() {
            let path = format!("{at}.returns[{r}].devices[{i}]");
            if !return_device_is_effect(inner) {
                return Err(format!(
                    "{path}: a drum kit return holds effects only; instruments and MIDI effects stay on pads or the track"
                )
                .into());
            }
            check_returns(inner, &path)?;
        }
    }
    for (b, branch) in group.branches.iter().enumerate() {
        for (i, inner) in branch.devices.iter().enumerate() {
            check_returns(inner, &format!("{at}.branches[{b}].devices[{i}]"))?;
        }
    }
    Ok(())
}

/// Whether `device` is an effect a return may hold: a built-in effect, an `.sd` effect, an
/// effect group, a foreign placeholder, a Faust effect or a hosted effect plug-in; instruments
/// and MIDI effects are refused.
fn return_device_is_effect(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => {
            suhina_device_registry::info(id).is_none_or(|info| info.role == suhina_device_api::Role::Effect)
        }
        DeviceKind::Sd => {
            let graph = device
                .state
                .as_deref()
                .and_then(|state| std::str::from_utf8(state).ok())
                .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok());
            graph.is_none_or(|graph| graph.role == suhina_device_sdk::DeviceRole::Effect)
        }
        DeviceKind::Group(group) => {
            !group.drum_kit
                && group.returns.is_empty()
                && group.branches.iter().flat_map(|b| &b.devices).all(return_device_is_effect)
        }
        DeviceKind::Foreign { .. }
        | DeviceKind::Faust { .. }
        | DeviceKind::Clap { .. }
        | DeviceKind::Vst3 { .. }
        | DeviceKind::Vst2 { .. }
        | DeviceKind::Au { .. }
        | DeviceKind::Au3 { .. } => !device.instrument,
    }
}

/// The format of a drum kit preset ([device groups](device-groups.md) › Presets): the group's
/// device as a project file writes it, with the kit's name outside it.
pub const GROUP_PRESET_FORMAT: &str = "suhina-device-group";
/// The version every group preset is written as, and the newest one read. Version 2 came with
/// the compact bowed-string controls: a version 1 preset holds the old articulation and harmonic
/// choices and its devices and macro mappings move onto the compact controls when read.
pub const GROUP_PRESET_VERSION: u64 = 2;
/// Most a drum kit preset may hold: the group preset cap ([device groups](device-groups.md) ›
/// Presets), large enough for 128 pads and their effects, plug-in state included.
pub const MAX_GROUP_PRESET_BYTES: usize = 16 * 1024 * 1024;

/// A drum kit as a preset file: `{ format, version: 1, name, author, tags, device }`, the device
/// written as a project writes it and without the source's ids, so loading it gives the kit new
/// ones. Only a drum kit is written today; an ordinary group keeps its project place.
pub fn group_preset_json(device: &Device, name: &str) -> Result<Vec<u8>, ProjectFileError> {
    let Some(group) = device.as_group().filter(|group| group.drum_kit) else {
        return Err("a group preset is saved from a drum kit".into());
    };
    if group.branches.len() != suhina_model::MAX_DRUM_PADS {
        return Err("a drum kit preset has 128 pads".into());
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("a preset has a name".into());
    }
    let mut device = device.copied();
    // A sidechain key names a channel of the source project; it does not travel between projects.
    suhina_model::visit_devices_mut(std::slice::from_mut(&mut device), &mut |inner| inner.inputs.clear());
    // The states' base64 alone can be larger than the whole preset. Refuse them before building
    // those strings, rather than after a second oversized allocation.
    let mut encoded_states = 0usize;
    for (_, inner) in suhina_model::walk_devices(std::slice::from_ref(&device)) {
        let Some(state) = &inner.state else { continue };
        let encoded = state
            .len()
            .checked_add(2)
            .and_then(|n| n.checked_div(3))
            .and_then(|n| n.checked_mul(4))
            .unwrap_or(usize::MAX);
        encoded_states = encoded_states.saturating_add(encoded);
        if encoded_states > MAX_GROUP_PRESET_BYTES {
            return Err(ProjectFileError(preset_size_error()));
        }
    }
    let root = json!({
        "format": GROUP_PRESET_FORMAT,
        "version": GROUP_PRESET_VERSION,
        "name": name,
        "author": "",
        "tags": [],
        "device": device_value(&device),
    });
    let mut out = CappedWriter::new(Vec::new(), MAX_GROUP_PRESET_BYTES as u64);
    serde_json::to_writer_pretty(&mut out, &root).map_err(|e| {
        if out.over {
            ProjectFileError(preset_size_error())
        } else {
            ProjectFileError(format!("the preset could not be written: {e}"))
        }
    })?;
    Ok(out.inner)
}

fn preset_size_error() -> String {
    format!("a drum kit preset is limited to {} MiB", MAX_GROUP_PRESET_BYTES / (1024 * 1024))
}

/// Enforce the encoded size limit for project files and in-memory group presets.
struct CappedWriter<W> {
    inner: W,
    remaining: u64,
    over: bool,
}

impl<W> CappedWriter<W> {
    fn new(inner: W, limit: u64) -> Self {
        Self { inner, remaining: limit, over: false }
    }
}

impl<W: std::io::Write> std::io::Write for CappedWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() as u64 > self.remaining {
            self.over = true;
            return Err(std::io::Error::other("size limit exceeded"));
        }
        let written = self.inner.write(data)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// A drum kit preset read from a file: its root name and its device.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupPreset {
    /// The preset's own name, which names a track a new one is added on.
    pub name: String,
    pub device: Device,
}

/// The drum kit preset in a file, or `None` when the file is another preset: a DX7 voice bank, a
/// device preset, or anything that is not JSON. A malformed or oversized file that names the
/// group format is refused; the device is checked as a channel's device is.
pub fn read_group_preset(data: &[u8]) -> Result<Option<GroupPreset>, ProjectFileError> {
    let json = data.iter().find(|byte| !byte.is_ascii_whitespace()).is_some_and(|byte| *byte == b'{');
    if !json {
        return Ok(None);
    }
    if data.len() > MAX_GROUP_PRESET_BYTES {
        return Err(format!("a drum kit preset is limited to {} MiB", MAX_GROUP_PRESET_BYTES / (1024 * 1024)).into());
    }
    let root: Value =
        serde_json::from_slice(data).map_err(|e| ProjectFileError(format!("the preset is not JSON: {e}")))?;
    if root.get("format").and_then(Value::as_str) != Some(GROUP_PRESET_FORMAT) {
        return Ok(None);
    }
    let version = match root.get("version").and_then(Value::as_u64) {
        Some(version) if (1..=GROUP_PRESET_VERSION).contains(&version) => version,
        Some(version) => {
            return Err(format!(
                "the preset is version {version}; this Suhina reads up to version {GROUP_PRESET_VERSION}"
            )
            .into());
        }
        None => return Err("the preset's version is missing".into()),
    };
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or("the preset has no name")?;
    let value = root.get("device").ok_or("the preset's device is missing")?;
    let mut device = read_device(value, "device")?;
    // A sidechain key names a channel of the source project; a preset carries none.
    suhina_model::visit_devices_mut(std::slice::from_mut(&mut device), &mut |inner| inner.inputs.clear());
    // Before version 2 a preset's bowed-string devices and their macro mappings hold the old
    // articulation and harmonic choices; move them onto the compact controls.
    if version < 2 {
        suhina_model::string_devices_legacy_controls(std::slice::from_mut(&mut device));
    }
    if !device.as_group().is_some_and(|group| group.drum_kit) {
        return Err("the preset's device is not a drum kit".into());
    }
    check_returns(&device, "device")?;
    // The model rules the project file checks: 128 pads, eight macros, ranges and mappings.
    let mut channel = Channel::new(ChannelId(1), "Preset");
    channel.devices.push(device.clone());
    let project = Project { channels: vec![channel], ..Project::default() };
    project.validate().map_err(|errors| {
        let text = errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
        ProjectFileError(format!("the preset does not hold together: {text}"))
    })?;
    Ok(Some(GroupPreset { name: name.to_owned(), device }))
}

fn content_value(c: &ClipContent) -> Value {
    let lanes: Vec<Value> = c
        .lanes
        .iter()
        .map(|lane| {
            let target = lane.target.map(|t| t.0);
            match &lane.data {
                LaneData::Notes(notes) => {
                    json!({ "target": target, "notes": notes.iter().map(note_value).collect::<Vec<_>>() })
                }
                LaneData::Audio(a) => json!({ "target": target, "audio": audio_value(a) }),
            }
        })
        .collect();
    let mut out = json!({ "id": c.id.0, "name": c.name, "length": number(c.length), "lanes": lanes });
    if let Some(map) = out.as_object_mut() {
        // Left out when the content has none, so a project without scales is written as before.
        if let Some(scale) = c.scale {
            map.insert("scale".into(), scale_value(scale));
        }
        // Left out unless its clips are linked copies, so other projects are written as before.
        if c.linked {
            map.insert("linked".into(), Value::Bool(true));
        }
        with_extensions(map, &c.extensions);
    }
    out
}

/// A scale as the file writes it: `{ "root": 0 to 11, "mode": "<name>" }`.
fn scale_value(scale: Scale) -> Value {
    json!({ "root": scale.root(), "mode": scale.mode.name() })
}

fn audio_value(a: &AudioRegion) -> Value {
    json!({
        "file": a.file,
        "absolute_file": a.absolute_file,
        "sample_rate": a.sample_rate,
        "channels": a.channels,
        "duration_seconds": a.duration_seconds.map(number),
        "stream": a.stream,
    })
}

/// A clip's audio state (version 10 on): gain, envelope, transpose, warp and the tempo's source.
fn clip_audio_value(a: &ClipAudio) -> Value {
    let mut out = json!({
        "gain": number(a.gain),
        "transpose": number(a.transpose),
        "warped": a.warped,
        "stretch": stretch_name(a.stretch),
        "warp_markers": a.warp_markers.iter().map(|m| json!({ "time": number(m.time), "audio_time": number(m.audio_time) })).collect::<Vec<_>>(),
    });
    if let Some(map) = out.as_object_mut() {
        if !a.ara_stages.is_empty() {
            map.insert("ara_stages".into(),Value::Array(a.ara_stages.iter().map(|stage|json!({
                "host":stage.host.0, "input":stage.input.0,"stale":stage.stale,
                "passes":stage.passes.iter().map(|[from,length,offset]|json!({"from":from,"length":length,"offset":offset})).collect::<Vec<_>>()
            })).collect()));
        }
        if !a.gain_envelope.is_empty() {
            let points = a.gain_envelope.iter().map(|p| {
                let mut point = json!({ "beat": number(p.beat), "db": number(p.db) });
                // A bent segment's curve, as an automation point's.
                if !p.curve.is_straight()
                    && let Some(map) = point.as_object_mut()
                {
                    map.insert("curve".into(), json!(p.curve.to_array().map(number)));
                }
                point
            });
            map.insert("gain_envelope".into(), Value::Array(points.collect()));
        }
        if let Some(source) = a.tempo_source {
            map.insert("tempo_source".into(), json!(source.name()));
        }
        // The stretch modes' settings, only where one differs from its default.
        // Written as the engine plays them, every number in its range, so a project built in
        // code with one outside it still saves to a file that reads back.
        let w = a.warp.held();
        if w != WarpSettings::default() {
            let mut settings = json!({
                "slice": w.slice.name(),
                "tail": w.tail.name(),
                "envelope": number(w.envelope),
                "grain": number(w.grain),
                "scatter": number(w.scatter),
            });
            if w.formants != WarpSettings::default().formants
                && let Some(map) = settings.as_object_mut()
            {
                map.insert("formants".into(), json!(number(w.formants)));
            }
            map.insert("warp_settings".into(), settings);
        }
    }
    out
}

/// The stretch modes' settings of a clip's audio (version 16 on, optional): each field may be left
/// out for its default.
fn read_warp_settings(a: &Map<String, Value>, at: &str) -> Result<WarpSettings, ProjectFileError> {
    let Some(value) = a.get("warp_settings").filter(|v| !v.is_null()) else { return Ok(WarpSettings::default()) };
    let at = format!("{at}.warp_settings");
    let w = object(value, &at)?;
    let default = WarpSettings::default();
    let name = |key: &str| -> Result<Option<&str>, ProjectFileError> {
        match w.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(name)) => Ok(Some(name.as_str())),
            Some(_) => Err(format!("{at}.{key}: expected a name").into()),
        }
    };
    let slice = match name("slice")? {
        None => default.slice,
        Some(n) => SliceAt::from_name(n).ok_or_else(|| ProjectFileError(format!("{at}.slice: {n} is not a slice")))?,
    };
    let tail = match name("tail")? {
        None => default.tail,
        Some(n) => SliceTail::from_name(n).ok_or_else(|| ProjectFileError(format!("{at}.tail: {n} is not a tail")))?,
    };
    let ranged = |key: &str, range: std::ops::RangeInclusive<f64>, fallback: f64| -> Result<f64, ProjectFileError> {
        let v = float_or(w, key, fallback, &at)?;
        if range.contains(&v) {
            Ok(v)
        } else {
            Err(format!("{at}.{key}: {v} is outside {} to {}", range.start(), range.end()).into())
        }
    };
    Ok(WarpSettings {
        slice,
        tail,
        envelope: ranged("envelope", ENVELOPE_RANGE, default.envelope)?,
        grain: ranged("grain", GRAIN_RANGE, default.grain)?,
        scatter: ranged("scatter", SCATTER_RANGE, default.scatter)?,
        formants: ranged("formants", FORMANTS_RANGE, default.formants)?,
    })
}

/// One note as the file writes it. `muted` is written only on a muted note, `velocity_range`
/// only on a note with one and `expression` only on a note with a curve, so a project without
/// them is written as before they existed.
fn note_value(n: &Note) -> Value {
    let mut out = json!({
        "time": number(n.time),
        "duration": number(n.duration),
        "key": n.key,
        "velocity": number(f64::from(n.velocity)),
        "release_velocity": number(f64::from(n.release_velocity)),
        "channel": n.channel,
    });
    if n.muted
        && let Some(map) = out.as_object_mut()
    {
        map.insert("muted".into(), Value::Bool(true));
    }
    if n.velocity_range != 0
        && let Some(map) = out.as_object_mut()
    {
        map.insert("velocity_range".into(), json!(n.velocity_range));
    }
    if let Some(expression) = n.expression()
        && let Some(map) = out.as_object_mut()
    {
        map.insert("expression".into(), expression_value(expression));
    }
    out
}

/// A note's curves: `{ "pitch": [[offset, value], …], … }`, each curve only when it has points
/// (ADR 0039 › 6).
fn expression_value(expression: &NoteExpression) -> Value {
    let mut map = Map::new();
    for kind in ExpressionKind::ALL {
        let curve = expression.curve(kind);
        if !curve.is_empty() {
            // A straight segment writes two numbers, a curved one its curvature as a third.
            let points = curve
                .iter()
                .map(|p| match p.curve {
                    0.0 => json!([number(p.offset), number(p.value)]),
                    curve => json!([number(p.offset), number(p.value), number(curve)]),
                })
                .collect();
            map.insert(kind.name().into(), Value::Array(points));
        }
    }
    if !expression.lfos.is_empty() {
        map.insert("lfos".into(), Value::Array(expression.lfos.iter().map(lfo_value).collect()));
    }
    Value::Object(map)
}

/// One LFO a note keeps: its curve's kind, its stretch, what cuts took off it (only when
/// something did) and its settings.
fn lfo_value(lfo: &suhina_model::NoteLfo) -> Value {
    let mut out = json!({
        "kind": lfo.kind.name(),
        "from": number(lfo.from),
        "to": number(lfo.to),
        "wave": lfo.lfo.wave.name(),
        "shape": number(lfo.lfo.shape),
        "period": number(lfo.lfo.period),
        "shift": number(lfo.lfo.shift),
        "amount": number(lfo.lfo.amount),
        "attack": number(lfo.lfo.attack),
        "decay": number(lfo.lfo.decay),
        "seed": lfo.lfo.seed,
    });
    if let Some(map) = out.as_object_mut() {
        if lfo.lead != 0.0 {
            map.insert("lead".into(), json!(number(lfo.lead)));
        }
        if lfo.tail != 0.0 {
            map.insert("tail".into(), json!(number(lfo.tail)));
        }
    }
    out
}

/// A note's kept LFOs (`expression.lfos`, from version 25): at most
/// [`suhina_model::MAX_NOTE_LFOS`], each checked against the note `duration` beats long.
fn read_lfos(e: &Obj, duration: f64, at: &str) -> Result<Vec<suhina_model::NoteLfo>, ProjectFileError> {
    let items = list(e, "lfos", at)?;
    if items.len() > suhina_model::MAX_NOTE_LFOS {
        return Err(format!("{at}.lfos: {} LFOs, more than {}", items.len(), suhina_model::MAX_NOTE_LFOS).into());
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}.lfos[{i}]");
        let o = object(item, &at)?;
        let kind_name = required_text(o, "kind", &at)?;
        let kind = ExpressionKind::from_name(&kind_name)
            .ok_or_else(|| ProjectFileError(format!("{at}.kind: unknown curve {kind_name:?}")))?;
        let wave_name = required_text(o, "wave", &at)?;
        let wave = suhina_model::LfoWave::from_name(&wave_name)
            .ok_or_else(|| ProjectFileError(format!("{at}.wave: unknown wave {wave_name:?}")))?;
        let lfo = suhina_model::NoteLfo {
            kind,
            from: float(o, "from", &at)?,
            to: float(o, "to", &at)?,
            lead: float_or(o, "lead", 0.0, &at)?,
            tail: float_or(o, "tail", 0.0, &at)?,
            lfo: suhina_model::Lfo {
                wave,
                shape: float_or(o, "shape", 0.0, &at)?,
                period: float(o, "period", &at)?,
                shift: float_or(o, "shift", 0.0, &at)?,
                amount: float(o, "amount", &at)?,
                base: kind.neutral(),
                attack: float_or(o, "attack", 0.0, &at)?,
                decay: float_or(o, "decay", 0.0, &at)?,
                seed: optional_whole(o, "seed", &at)?.unwrap_or(1),
            },
        };
        lfo.check(duration).map_err(|why| ProjectFileError(format!("{at}: {why}")))?;
        out.push(lfo);
    }
    Ok(out)
}

/// A note's `expression` (from version 25; missing in an earlier file, so no curves). Each
/// curve's length in the parsed document and the content's running total `points` are checked
/// against the limits before that curve's points are converted or stored. The JSON is parsed
/// whole before this runs: `read_file` caps the file's size first, while `from_json` parses
/// whatever text it is given. Every point must be two finite numbers,
/// its offset inside the note (0 to `duration`) and after the one before it, and its value inside
/// the kind's range.
fn read_expression(
    n: &Obj,
    duration: f64,
    points: &mut usize,
    at: &str,
) -> Result<Option<Shared<NoteExpression>>, ProjectFileError> {
    let at = format!("{at}.expression");
    let e = match n.get("expression") {
        None | Some(Value::Null) => return Ok(None),
        Some(value) => object(value, &at)?,
    };
    let mut expression = NoteExpression::default();
    for kind in ExpressionKind::ALL {
        let name = kind.name();
        let items = list(e, name, &at)?;
        if items.len() > MAX_CURVE_POINTS {
            return Err(format!("{at}.{name}: {} points, more than {MAX_CURVE_POINTS}", items.len()).into());
        }
        *points = points.saturating_add(items.len());
        if *points > MAX_CONTENT_EXPRESSION_POINTS {
            return Err(format!(
                "{at}.{name}: the content's notes have more than {MAX_CONTENT_EXPRESSION_POINTS} expression points"
            )
            .into());
        }
        let (low, high) = kind.range();
        let mut curve = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let at = format!("{at}.{name}[{i}]");
            let point = match item.as_array().map(Vec::as_slice) {
                Some([offset, value]) => offset.as_f64().zip(value.as_f64()).map(|(o, v)| (o, v, 0.0)),
                Some([offset, value, curve]) => {
                    offset.as_f64().zip(value.as_f64()).zip(curve.as_f64()).map(|((o, v), c)| (o, v, c))
                }
                _ => None,
            };
            let Some((offset, value, curve_of)) =
                point.filter(|(o, v, c)| o.is_finite() && v.is_finite() && c.is_finite())
            else {
                return Err(format!("{at}: expected [offset, value] or [offset, value, curvature], numbers").into());
            };
            if !(-1.0..=1.0).contains(&curve_of) {
                return Err(format!("{at}: curvature {curve_of} is outside -1 to 1").into());
            }
            if !(0.0..=duration).contains(&offset) {
                return Err(format!("{at}: offset {offset} is outside the note (0 to {duration})").into());
            }
            if !(low..=high).contains(&value) {
                return Err(format!("{at}: {name} {value} is outside {low} to {high}").into());
            }
            if curve.last().is_some_and(|last: &ExpressionPoint| offset <= last.offset) {
                return Err(format!("{at}: offset {offset} is not after the point before it").into());
            }
            curve.push(ExpressionPoint::curved(offset, value, curve_of));
        }
        *expression.curve_mut(kind) = curve;
    }
    expression.lfos = read_lfos(e, duration, &at)?;
    Ok((!expression.is_empty()).then(|| Shared::new(expression)))
}

/// A note's `velocity_range`: a whole number from -127 to 127, 0 when left out (a file from before
/// version 13 has none: ADR 0037).
fn velocity_range(o: &Obj, at: &str) -> Result<i8, ProjectFileError> {
    match o.get("velocity_range") {
        None | Some(Value::Null) => Ok(0),
        Some(v) => {
            v.as_i64().filter(|r| (-127..=127).contains(r)).and_then(|r| i8::try_from(r).ok()).ok_or_else(|| {
                ProjectFileError(format!("{at}.velocity_range: expected a whole number from -127 to 127"))
            })
        }
    }
}

fn clip_value(c: &Clip) -> Value {
    let mut out = json!({
        "content": c.content.0,
        "start": number(c.start),
        "length": number(c.length),
        "offset": number(c.offset),
        "loop": c.loop_range.map(|l| json!([number(l.start), number(l.end)])),
        "enabled": c.enabled,
        "fade_in": number(c.fade_in),
        "fade_out": number(c.fade_out),
        "fade_in_shape": c.fade_in_curve.shape.name(),
        "fade_in_curve": number(c.fade_in_curve.curve),
        "fade_out_shape": c.fade_out_curve.shape.name(),
        "fade_out_curve": number(c.fade_out_curve.curve),
    });
    with_id(&mut out, c.id.0);
    if let Some(map) = out.as_object_mut() {
        if c.follow_action != FollowAction::default() {
            map.insert("follow".into(), follow_value(&c.follow_action));
        }
        // Only a clip whose launch settings were changed carries them, so most clips (and every
        // arrangement clip that never was in a slot) stay as they were written before.
        if !c.launch.is_default() {
            map.insert("launch".into(), launch_value(&c.launch));
        }
        // Only a clip with a color of its own carries one; the others show their track's.
        if let Some(Rgb(r, g, b)) = c.color {
            map.insert("color".into(), json!(format!("#{r:02X}{g:02X}{b:02X}")));
        }
        // Only a clip edited by an ARA plug-in names it: its clip host's device id (#990, version
        // 17), or `true` for a clip from before clips named one, its channel's first clip host.
        match c.ara {
            Some(id) if id.is_some() => {
                map.insert("ara".into(), json!(id.0));
            }
            Some(_) => {
                map.insert("ara".into(), json!(true));
            }
            None => {}
        }
        // Only a clip whose audio state is not the starting one carries it: a clip of notes
        // never does.
        if c.audio != ClipAudio::default() {
            map.insert("audio".into(), clip_audio_value(&c.audio));
        }
        // Only a clip whose swing is not the starting one carries it (#1221, version 11).
        if !c.swing.is_default() {
            map.insert("swing".into(), json!({ "amount": number(c.swing.amount), "own": c.swing.own }));
        }
        with_extensions(map, &c.extensions);
    }
    out
}

/// A controller mapping: its source, and its target as the command and the parameters it fixes,
/// the scene from 0, as in the commands (version 9, #1162).
fn mapping_value(m: &ControllerMapping) -> Value {
    let mut target = Map::new();
    target.insert("command".into(), json!(m.target.command()));
    if let Some(track) = m.target.track() {
        target.insert("track".into(), json!(track.0));
    }
    if let Some(scene) = m.target.scene() {
        target.insert("scene".into(), json!(scene));
    }
    json!({ "source": m.source.name(), "target": target })
}

fn launch_value(l: &LaunchSettings) -> Value {
    json!({ "mode": l.mode.name(), "legato": l.legato, "quantization": l.quantization.name() })
}

fn with_extensions(map: &mut Map<String, Value>, extensions: &Extensions) {
    if !extensions.0.is_empty() {
        let list = extensions
            .0
            .iter()
            .map(|e| json!({ "format": e.format, "key": e.key, "data": BASE64.encode(&e.data) }))
            .collect();
        map.insert("extensions".into(), Value::Array(list));
    }
}

/// JSON has no NaN or infinity; a number that is not finite is written as 0.
fn number(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

fn stretch_name(mode: StretchMode) -> &'static str {
    match mode {
        StretchMode::Repitch => "repitch",
        StretchMode::Rhythmic => "rhythmic",
        StretchMode::Tonal => "tonal",
        StretchMode::Texture => "texture",
        StretchMode::Smooth => "smooth",
        StretchMode::HighQuality => "high_quality",
    }
}

// Reading. Every value is checked; a wrong one is an error naming where it is.

type Obj = Map<String, Value>;

fn object<'a>(value: &'a Value, at: &str) -> Result<&'a Obj, ProjectFileError> {
    value.as_object().ok_or_else(|| ProjectFileError(format!("{at}: expected an object")))
}

fn list<'a>(o: &'a Obj, key: &str, at: &str) -> Result<&'a [Value], ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(format!("{at}.{key}: expected a list").into()),
    }
}

fn float(o: &Obj, key: &str, at: &str) -> Result<f64, ProjectFileError> {
    o.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| ProjectFileError(format!("{at}.{key}: expected a number")))
}

fn float_or(o: &Obj, key: &str, default: f64, at: &str) -> Result<f64, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(_) => float(o, key, at),
    }
}

fn optional_float(o: &Obj, key: &str, at: &str) -> Result<Option<f64>, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => float(o, key, at).map(Some),
    }
}

fn whole<T: TryFrom<u64>>(o: &Obj, key: &str, at: &str) -> Result<T, ProjectFileError> {
    o.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| ProjectFileError(format!("{at}.{key}: expected a whole number in range")))
}

fn optional_whole<T: TryFrom<u64>>(o: &Obj, key: &str, at: &str) -> Result<Option<T>, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => whole(o, key, at).map(Some),
    }
}

/// A clip's `ara`: the device id of the clip host it plays through (version 28), `true` for its
/// channel's first clip host (a file from before clips named theirs), or none.
fn read_ara(c: &Obj, at: &str) -> Result<Option<DeviceId>, ProjectFileError> {
    match c.get("ara") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(DeviceId::NONE)),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n != 0 && n != u32::MAX)
            .map(|n| Some(DeviceId(n)))
            .ok_or_else(|| ProjectFileError(format!("{at}.ara: expected a device id or true"))),
    }
}

fn flag(o: &Obj, key: &str, default: bool, at: &str) -> Result<bool, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{at}.{key}: expected true or false").into()),
    }
}

fn text(o: &Obj, key: &str, at: &str) -> Result<String, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(format!("{at}.{key}: expected text").into()),
    }
}

fn required_text(o: &Obj, key: &str, at: &str) -> Result<String, ProjectFileError> {
    match o.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(format!("{at}.{key}: expected text").into()),
    }
}

fn bytes(o: &Obj, key: &str, at: &str) -> Result<Option<Vec<u8>>, ProjectFileError> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            BASE64.decode(s).map(Some).map_err(|e| ProjectFileError(format!("{at}.{key}: not base64: {e}")))
        }
        Some(_) => Err(format!("{at}.{key}: expected base64 text").into()),
    }
}

fn extensions(o: &Obj, at: &str) -> Result<Extensions, ProjectFileError> {
    let mut out = Vec::new();
    for (i, item) in list(o, "extensions", at)?.iter().enumerate() {
        let at = format!("{at}.extensions[{i}]");
        let e = object(item, &at)?;
        out.push(Extension {
            format: required_text(e, "format", &at)?,
            key: required_text(e, "key", &at)?,
            data: bytes(e, "data", &at)?.unwrap_or_default(),
        });
    }
    Ok(Extensions(out))
}

fn scene_value(s: &Scene) -> Value {
    let mut scene = json!({ "name": s.name, "tempo_bpm": s.tempo_bpm.map(number) });
    with_id(&mut scene, s.id.0);
    if let (Some(ts), Some(object)) = (s.time_signature, scene.as_object_mut()) {
        object.insert("time_signature".into(), json!([ts.numerator, ts.denominator]));
    }
    scene
}

/// A time signature written as `[numerator, denominator]`, or `None` when absent or null.
fn read_signature(value: Option<&Value>, at: &str) -> Result<Option<TimeSignature>, ProjectFileError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(pair)) if pair.len() == 2 => {
            let part = |v: &Value| v.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0);
            match (pair.first().and_then(part), pair.get(1).and_then(part)) {
                (Some(numerator), Some(denominator)) => {
                    let signature = TimeSignature { numerator, denominator };
                    if !signature.has_valid_denominator() {
                        return Err(format!("{at}: the denominator is 1, 2, 4, 8 or 16, not {denominator}").into());
                    }
                    Ok(Some(signature))
                }
                _ => Err(format!("{at}: expected two whole numbers").into()),
            }
        }
        Some(_) => Err(format!("{at}: expected [numerator, denominator]").into()),
    }
}

/// A time signature written as `[numerator, denominator]`, each a whole number from 1 to 255.
fn time_signature(value: &Value, at: &str) -> Result<TimeSignature, ProjectFileError> {
    let Value::Array(pair) = value else {
        return Err(format!("{at}: expected [numerator, denominator]").into());
    };
    let part = |v: &Value| v.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0);
    match (pair.len(), pair.first().and_then(part), pair.get(1).and_then(part)) {
        (2, Some(numerator), Some(denominator)) => Ok(TimeSignature { numerator, denominator }),
        (2, _, _) => Err(format!("{at}: expected two whole numbers").into()),
        _ => Err(format!("{at}: expected [numerator, denominator]").into()),
    }
}

/// The transport's tempo changes (`docs/spec/tempo-map.md`): each after beat 0, at a tempo from
/// 1 to 999 bpm.
fn tempo_changes(t: &Obj) -> Result<Vec<TempoPoint>, ProjectFileError> {
    let items = list(t, "tempo_changes", "project.transport")?;
    if items.len() > MAX_TEMPO_CHANGES {
        return Err(format!("project.transport.tempo_changes: more than {MAX_TEMPO_CHANGES}").into());
    }
    items
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let at = format!("project.transport.tempo_changes[{i}]");
            let c = object(v, &at)?;
            let beat = float(c, "beat", &at)?;
            if !(beat > 0.0 && beat <= MAX_CHANGE_BEAT) {
                return Err(format!("{at}.beat: {beat} is not after the start of the song").into());
            }
            let bpm = float(c, "bpm", &at)?;
            if !valid_bpm(bpm) {
                return Err(format!("{at}.bpm: {bpm} is not a tempo").into());
            }
            Ok(TempoPoint { beat, bpm, ramp: flag(c, "ramp", false, &at)? })
        })
        .collect()
}

/// The transport's time-signature changes: each at a bar after the first, with a signature a
/// project keeps.
fn time_signature_changes(t: &Obj) -> Result<Vec<TimeSignatureChange>, ProjectFileError> {
    let items = list(t, "time_signature_changes", "project.transport")?;
    if items.len() > MAX_TIME_SIGNATURE_CHANGES {
        return Err(format!("project.transport.time_signature_changes: more than {MAX_TIME_SIGNATURE_CHANGES}").into());
    }
    items
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let at = format!("project.transport.time_signature_changes[{i}]");
            let c = object(v, &at)?;
            let bar: u32 = whole(c, "bar", &at)?;
            if bar == 0 {
                return Err(format!("{at}.bar: the first bar has the start signature").into());
            }
            let value = c.get("time_signature").unwrap_or(&Value::Null);
            let time_signature = time_signature(value, &format!("{at}.time_signature"))?;
            if !time_signature.is_valid() {
                return Err(format!("{at}.time_signature: not a time signature").into());
            }
            Ok(TimeSignatureChange { bar, time_signature })
        })
        .collect()
}

/// The project of a file of `version`.
fn read_project(value: &Value, version: u64) -> Result<Project, ProjectFileError> {
    let p = object(value, "project")?;
    let transport = match p.get("transport") {
        None | Some(Value::Null) => Transport::default(),
        Some(t) => {
            let t = object(t, "project.transport")?;
            let signature = read_signature(t.get("time_signature"), "project.transport.time_signature")?
                .unwrap_or(TimeSignature { numerator: 4, denominator: 4 });
            let tempo = float_or(t, "tempo_bpm", 120.0, "project.transport")?;
            if !(1.0..=999.0).contains(&tempo) {
                return Err(format!("project.transport.tempo_bpm: {tempo} is not a tempo").into());
            }
            let (loop_range, loop_enabled) = match t.get("loop") {
                None | Some(Value::Null) => (None, false),
                Some(l) => {
                    let at = "project.transport.loop";
                    let l = object(l, at)?;
                    let range = LoopRange { start: float(l, "start", at)?, end: float(l, "end", at)? };
                    if !range.is_valid_region() {
                        return Err(format!("{at}: expected a start from 0 on and an end after it").into());
                    }
                    (Some(range), flag(l, "enabled", false, at)?)
                }
            };
            let swing = float_or(t, "swing", 0.0, "project.transport")?;
            if !SWING_RANGE.contains(&swing) {
                return Err(format!("project.transport.swing: {swing} is not 0 to 1").into());
            }
            Transport {
                tempo_bpm: tempo,
                time_signature: signature,
                loop_range,
                loop_enabled,
                tempo_changes: tempo_changes(t)?.into(),
                time_signature_changes: time_signature_changes(t)?,
                swing,
            }
        }
    };
    let mut tracks: Vec<Track> = list(p, "tracks", "project")?
        .iter()
        .enumerate()
        .map(|(i, v)| read_track(v, &format!("project.tracks[{i}]")))
        .collect::<Result<_, _>>()?;
    // A MIDI output to a track the file does not hold goes nowhere: it never reaches a track
    // added later under that id (`docs/spec/midi-output.md`).
    let ids: Vec<TrackId> = tracks.iter().map(|t| t.id).collect();
    for track in &mut tracks {
        if let MidiTarget::Track(to) = track.midi_output.target
            && !ids.contains(&to)
        {
            track.midi_output.target = MidiTarget::Nothing;
        }
    }
    let channels = list(p, "channels", "project")?
        .iter()
        .enumerate()
        .map(|(i, v)| read_channel(v, &format!("project.channels[{i}]")))
        .collect::<Result<_, _>>()?;
    let contents = list(p, "contents", "project")?
        .iter()
        .enumerate()
        .map(|(i, v)| read_content(v, &format!("project.contents[{i}]")))
        .collect::<Result<Vec<_>, _>>()?;
    // Before version 10 an audio region held the gain, transpose and warp its clips play with; each
    // clip without an audio state of its own takes its content's (ADR 0001 › Amendment: per-clip
    // audio).
    let legacy = Legacy {
        states: contents.iter().filter_map(|(c, a)| Some((c.id, a.clone()?))).collect(),
        markers_left: std::cell::Cell::new(MAX_LEGACY_MARKERS),
    };
    let contents: Vec<ClipContent> = contents.into_iter().map(|(c, _)| c).collect();
    let arrangement = match p.get("arrangement") {
        None | Some(Value::Null) => Arrangement::default(),
        Some(a) => {
            let a = object(a, "project.arrangement")?;
            let mut lanes = Vec::new();
            for (i, v) in list(a, "lanes", "project.arrangement")?.iter().enumerate() {
                let at = format!("project.arrangement.lanes[{i}]");
                let lane = object(v, &at)?;
                let clips = list(lane, "clips", &at)?
                    .iter()
                    .enumerate()
                    .map(|(j, c)| read_clip(c, &format!("{at}.clips[{j}]"), &legacy))
                    .collect::<Result<_, _>>()?;
                lanes.push(ArrangementLane {
                    id: LaneId(read_id(lane, &at)?),
                    name: text(lane, "name", &at)?,
                    track: optional_whole(lane, "track", &at)?.map(TrackId),
                    clips,
                });
            }
            let mut markers = Vec::new();
            for (i, v) in list(a, "markers", "project.arrangement")?.iter().enumerate() {
                let at = format!("project.arrangement.markers[{i}]");
                let m = object(v, &at)?;
                let beat = float(m, "beat", &at)?;
                if beat < 0.0 {
                    return Err(format!("{at}.beat: expected a beat from 0 on").into());
                }
                markers.push(Marker::new(beat, text(m, "name", &at)?));
            }
            let mut takes = Vec::new();
            for (i, v) in list(a, "takes", "project.arrangement")?.iter().enumerate() {
                let at = format!("project.arrangement.takes[{i}]");
                let take = object(v, &at)?;
                let clips = list(take, "clips", &at)?
                    .iter()
                    .enumerate()
                    .map(|(j, c)| read_clip(c, &format!("{at}.clips[{j}]"), &legacy))
                    .collect::<Result<Vec<_>, _>>()?;
                // A take's clips have no ids: commands name a take by its track and number.
                let clips = clips.into_iter().map(|c| Clip { id: ClipId::NONE, ..c }).collect();
                takes.push(TakeLane {
                    track: TrackId(whole(take, "track", &at)?),
                    name: text(take, "name", &at)?,
                    clips,
                    color: read_color(take.get("color"), &at)?,
                });
            }
            let mut arrangement = Arrangement { lanes, markers: markers.into(), takes };
            arrangement.sort_markers();
            arrangement
        }
    };
    // Before version 9 a project's mappings were the launcher's launch mappings (#1162).
    let mut older_mappings: Vec<ControllerMapping> = Vec::new();
    let mut older_sources = HashSet::new();
    let launcher = match p.get("launcher") {
        None | Some(Value::Null) => Launcher::default(),
        Some(l) => {
            let l = object(l, "project.launcher")?;
            let mut scenes = Vec::new();
            for (i, v) in list(l, "scenes", "project.launcher")?.iter().enumerate() {
                let at = format!("project.launcher.scenes[{i}]");
                let s = object(v, &at)?;
                scenes.push(Scene {
                    id: SceneId(read_id(s, &at)?),
                    name: text(s, "name", &at)?,
                    tempo_bpm: optional_float(s, "tempo_bpm", &at)?,
                    time_signature: read_signature(s.get("time_signature"), &format!("{at}.time_signature"))?,
                });
            }
            let mut columns = Vec::new();
            for (i, v) in list(l, "columns", "project.launcher")?.iter().enumerate() {
                let at = format!("project.launcher.columns[{i}]");
                let c = object(v, &at)?;
                let mut slots = Vec::new();
                for (j, s) in list(c, "slots", &at)?.iter().enumerate() {
                    let at = format!("{at}.slots[{j}]");
                    let s = object(s, &at)?;
                    let clip = match s.get("clip") {
                        None | Some(Value::Null) => None,
                        Some(clip) => Some(read_clip(clip, &format!("{at}.clip"), &legacy)?),
                    };
                    slots.push(Slot { clip, has_stop: flag(s, "has_stop", false, &at)? });
                }
                columns.push(LauncherColumn { track: TrackId(whole(c, "track", &at)?), slots });
            }
            if version < 9 {
                for (i, v) in list(l, "mappings", "project.launcher")?.iter().enumerate() {
                    let at = format!("project.launcher.mappings[{i}]");
                    push_mapping(&mut older_mappings, &mut older_sources, read_launch_mapping(v, &at, version)?, &at)?;
                }
            }
            Launcher { scenes, columns }
        }
    };
    let controller_mappings = if version < 9 {
        older_mappings
    } else {
        let mut mappings = Vec::new();
        let mut sources = HashSet::new();
        for (i, v) in list(p, "controller_mappings", "project")?.iter().enumerate() {
            let at = format!("project.controller_mappings[{i}]");
            push_mapping(&mut mappings, &mut sources, read_controller_mapping(v, &at)?, &at)?;
        }
        mappings
    };
    let crossfader = float_or(p, "crossfader", Crossfader::CENTER, "project")?;
    if !(0.0..=1.0).contains(&crossfader) {
        return Err("project.crossfader: expected a number from 0 to 1".into());
    }
    let mut project = Project {
        transport,
        crossfader: Crossfader(crossfader),
        tracks,
        channels,
        contents,
        arrangement,
        launcher,
        extensions: extensions(p, "project")?,
        default_scale: read_scale(p, "default_scale", "project")?,
        controller_mappings,
        modulations: read_modulations(p, version)?,
        lane_layouts: read_lane_layouts(p)?,
        panel_pages: read_panel_pages(p)?,
        collapsed_devices: read_collapsed_devices(p)?,
        next_id: optional_whole(p, "next_id", "project")?.unwrap_or(0),
    };
    // A file written before ids, or an object added by hand without one: the objects without an
    // id get the next ones in document order, so the same file always reads with the same ids.
    // A stale `next_id` moves past the ids in use. Markers, automation points and tempo changes
    // got new ids as their lists were built: the file holds none (#763 › 1).
    project.assign_ids().map_err(|e| ProjectFileError(format!("project: {e}")))?;
    // Before version 19 the EQ's cuts were four types of fixed steepness (Low Cut 48 and 12, High
    // Cut 12 and 48): its bands and their type lanes move onto the types as they are now and the
    // cuts' Slope, so each band sounds as it did (docs/spec/eq.md › Projects saved before the cut
    // slopes).
    if version < 19 {
        for channel in &mut project.channels {
            suhina_model::visit_devices_mut(&mut channel.devices, &mut suhina_model::eq_device_legacy_types);
        }
    }
    // Before version 33 the bowed-string devices offered the old articulation and harmonic
    // choices: their values, lanes and group macro mappings move onto the compact controls so
    // every saved sound stays the same (docs/spec/violin.md › Parameters).
    if version < 33 || (version == 33 && from_a_bus_test_build(version, &project)) {
        for channel in &mut project.channels {
            suhina_model::string_devices_legacy_controls(&mut channel.devices);
        }
    }
    // Older projects moved the formants with the pitch. Include takes, which have no clip IDs.
    if version < 35 || from_a_bus_test_build(version, &project) {
        let lanes = project.arrangement.lanes.iter_mut().flat_map(|lane| &mut lane.clips);
        let takes = project.arrangement.takes.iter_mut().flat_map(|take| &mut take.clips);
        let slots = project.launcher.columns.iter_mut().flat_map(|c| &mut c.slots).filter_map(|s| s.clip.as_mut());
        for clip in lanes.chain(takes).chain(slots) {
            clip.audio.warp.formants = 0.0;
        }
    }
    Ok(project)
}

/// A lane of a layout: `{device?, param}`, the device by its id.
fn lane_ref_value(lane: &LaneRef) -> Value {
    match lane.device {
        Some(device) => json!({ "device": device.0, "param": lane.param }),
        None => json!({ "param": lane.param }),
    }
}

/// A channel's lane layout (#1322): `{channel, lanes, groups}`, a group's `folded` and `device`
/// written only when set.
fn lane_layout_value(layout: &LaneLayout) -> Value {
    let groups: Vec<Value> = layout
        .groups
        .iter()
        .map(|g| {
            let mut group = json!({ "name": g.name, "lanes": g.lanes.iter().map(lane_ref_value).collect::<Vec<_>>() });
            if let Some(map) = group.as_object_mut() {
                if g.folded {
                    map.insert("folded".into(), json!(true));
                }
                if let Some(device) = g.device {
                    map.insert("device".into(), json!(device.0));
                }
            }
            group
        })
        .collect();
    json!({
        "channel": layout.channel.0,
        "lanes": layout.lanes.iter().map(lane_ref_value).collect::<Vec<_>>(),
        "groups": groups,
    })
}

fn read_lane_ref(value: &Value, at: &str) -> Result<LaneRef, ProjectFileError> {
    let o = object(value, at)?;
    Ok(LaneRef { device: optional_whole(o, "device", at)?.map(DeviceId), param: text(o, "param", at)? })
}

/// The project's `panel_pages` (version 32 on): `{device, page}` each, a page from 1 to 15, a
/// device once.
fn read_panel_pages(p: &Obj) -> Result<Vec<PanelPage>, ProjectFileError> {
    let listed = list(p, "panel_pages", "project")?;
    if listed.len() > MAX_PANEL_PAGES {
        return Err("project.panel_pages: too many pages".into());
    }
    let mut pages: Vec<PanelPage> = Vec::new();
    for (i, v) in listed.iter().enumerate() {
        let at = format!("project.panel_pages[{i}]");
        let o = object(v, &at)?;
        let device = DeviceId(whole(o, "device", &at)?);
        let page: u64 = whole(o, "page", &at)?;
        let page = u16::try_from(page)
            .ok()
            .filter(|page| (1..=MAX_PANEL_PAGE).contains(page))
            .ok_or_else(|| ProjectFileError(format!("{at}.page: a page from 1 to {MAX_PANEL_PAGE}")))?;
        if pages.iter().any(|p| p.device == device) {
            return Err(format!("{at}: device {} has a page twice", device.0).into());
        }
        pages.push(PanelPage { device, page });
    }
    Ok(pages)
}

/// The project's `modulations` (version 31 on): LFO modulation mappings, each whole and within
/// the model's limits.
fn read_modulations(p: &Obj, version: u64) -> Result<Vec<ModulationMapping>, ProjectFileError> {
    if version < 31 {
        return Ok(Vec::new());
    }
    let items = list(p, "modulations", "project")?;
    if items.len() > suhina_model::MAX_MODULATIONS {
        return Err("project.modulations: too many modulation mappings".into());
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, value) in items.iter().enumerate() {
        let at = format!("project.modulations[{i}]");
        let o = object(value, &at)?;
        let source = whole::<u32>(o, "source", &at)?;
        let target = whole::<u32>(o, "target", &at)?;
        if source == 0 || target == 0 {
            return Err(format!("{at}: source and target must be device ids").into());
        }
        let slot = whole::<u8>(o, "slot", &at)?;
        let param = required_text(o, "param", &at)?;
        let min = float(o, "min", &at)?;
        let max = float(o, "max", &at)?;
        // A file without the mode swings a full range bipolar around the base.
        let bipolar = flag(o, "bipolar", true, &at)?;
        if !(1..=suhina_model::MAX_LFO_MAPPINGS as u8).contains(&slot) {
            return Err(format!("{at}.slot: expected a mapping slot from 1 to 8").into());
        }
        if !(0.0..=1.0).contains(&min) || !(0.0..=1.0).contains(&max) {
            return Err(format!("{at}: min and max must be numbers from 0 to 1").into());
        }
        out.push(ModulationMapping {
            source: DeviceId(source),
            target: DeviceId(target),
            slot,
            param,
            min,
            max,
            bipolar,
        });
    }
    Ok(out)
}

/// The project's `collapsed_devices` (version 18 on): the devices folded to a strip, each a
/// device's id.
fn read_collapsed_devices(p: &Obj) -> Result<Vec<DeviceId>, ProjectFileError> {
    let listed = list(p, "collapsed_devices", "project")?;
    if listed.len() > 65_536 {
        return Err("project.collapsed_devices: too many devices".into());
    }
    listed
        .iter()
        .enumerate()
        .map(|(i, v)| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(DeviceId)
                .ok_or_else(|| ProjectFileError(format!("project.collapsed_devices[{i}]: expected a device's id")))
        })
        .collect()
}

/// A device's `hidden_params` or `knob_params` (version 29 on): plug-in parameter ids, whole
/// numbers within `max`.
fn read_plugin_param_ids(d: &Obj, at: &str, key: &str, max: usize) -> Result<Vec<u32>, ProjectFileError> {
    let listed = list(d, key, at)?;
    if listed.len() > max {
        return Err(format!("{at}.{key}: at most {max} parameters").into());
    }
    let mut ids: Vec<u32> = listed
        .iter()
        .enumerate()
        .map(|(i, v)| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| ProjectFileError(format!("{at}.{key}[{i}]: expected a parameter id")))
        })
        .collect::<Result<_, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// The project's `lane_layouts` (version 11 on): each whole, within its limits.
fn read_lane_layouts(p: &Obj) -> Result<Vec<LaneLayout>, ProjectFileError> {
    let listed = list(p, "lane_layouts", "project")?;
    if listed.len() > 65_536 {
        return Err("project.lane_layouts: too many layouts".into());
    }
    let mut layouts = Vec::new();
    for (i, v) in listed.iter().enumerate() {
        let at = format!("project.lane_layouts[{i}]");
        let o = object(v, &at)?;
        let lanes = list(o, "lanes", &at)?;
        let groups = list(o, "groups", &at)?;
        if lanes.len() > MAX_LAYOUT_LANES || groups.len() > MAX_LAYOUT_GROUPS {
            return Err(format!("{at}: more than {MAX_LAYOUT_LANES} lanes or {MAX_LAYOUT_GROUPS} groups").into());
        }
        let lanes = lanes
            .iter()
            .enumerate()
            .map(|(j, v)| read_lane_ref(v, &format!("{at}.lanes[{j}]")))
            .collect::<Result<Vec<_>, _>>()?;
        let mut read_groups = Vec::new();
        for (j, g) in groups.iter().enumerate() {
            let at = format!("{at}.groups[{j}]");
            let go = object(g, &at)?;
            let members = list(go, "lanes", &at)?;
            if members.len() > MAX_LAYOUT_LANES {
                return Err(format!("{at}.lanes: more than {MAX_LAYOUT_LANES} lanes").into());
            }
            read_groups.push(LaneGroup {
                name: text(go, "name", &at)?,
                lanes: members
                    .iter()
                    .enumerate()
                    .map(|(k, v)| read_lane_ref(v, &format!("{at}.lanes[{k}]")))
                    .collect::<Result<Vec<_>, _>>()?,
                folded: flag(go, "folded", false, &at)?,
                device: optional_whole(go, "device", &at)?.map(DeviceId),
            });
        }
        let layout = LaneLayout { channel: ChannelId(whole(o, "channel", &at)?), lanes, groups: read_groups };
        layout.check().map_err(|e| ProjectFileError(format!("{at}: {e}")))?;
        layouts.push(layout);
    }
    Ok(layouts)
}

fn read_track(value: &Value, at: &str) -> Result<Track, ProjectFileError> {
    let t = object(value, at)?;
    let color = match t.get("color") {
        None | Some(Value::Null) => None,
        Some(Value::String(hex)) => {
            let digits = hex.strip_prefix('#').unwrap_or(hex);
            let parsed = (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(digits, 16).ok())
                .flatten();
            let rgb = parsed.ok_or_else(|| ProjectFileError(format!("{at}.color: expected #RRGGBB")))?;
            Some(Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        }
        Some(_) => return Err(format!("{at}.color: expected #RRGGBB").into()),
    };
    // A presentation folder, from version 15 (#1416); before it the `suhina/folder` extension
    // (data `[1]`) said so, and it is read into the field and dropped.
    let mut extensions = extensions(t, at)?;
    let was_folder = take_extension(&mut extensions, "folder", |data| data == [1]);
    Ok(Track {
        id: TrackId(whole(t, "id", at)?),
        name: text(t, "name", at)?,
        color,
        content: ContentKinds { notes: flag(t, "notes", false, at)?, audio: flag(t, "audio", false, at)? },
        channel: optional_whole(t, "channel", at)?.map(ChannelId),
        parent: optional_whole(t, "parent", at)?.map(TrackId),
        midi_input: read_midi_input(t.get("midi_input"), at)?,
        midi_output: read_midi_output(t.get("midi_output"), at)?,
        audio_input: read_audio_input(t.get("audio_input"), at)?,
        folder: flag(t, "folder", false, at)? || was_folder,
        crossfade_assign: match t.get("crossfade_assign") {
            None | Some(Value::Null) => CrossfadeAssign::Off,
            Some(Value::String(text)) => match text.as_str() {
                "off" => CrossfadeAssign::Off,
                "a" => CrossfadeAssign::A,
                "b" => CrossfadeAssign::B,
                other => {
                    return Err(
                        format!("{at}.crossfade_assign: expected \"a\", \"b\" or \"off\", got {other:?}").into()
                    );
                }
            },
            Some(_) => return Err(format!("{at}.crossfade_assign: expected \"a\", \"b\" or \"off\"").into()),
        },
        frozen: flag(t, "frozen", false, at)?,
        bus: flag(t, "bus", false, at)?,
        among_tracks: flag(t, "among_tracks", false, at)?,
        extensions,
    })
}

/// Takes the `suhina/<key>` extension out of `extensions` when there is one whose data `fits`:
/// a Suhina state a version before 15 kept as an extension (#1416), now a field of its own.
fn take_extension(extensions: &mut Extensions, key: &str, fits: impl Fn(&[u8]) -> bool) -> bool {
    let before = extensions.0.len();
    extensions.0.retain(|e| !(e.format == "suhina" && e.key == key && fits(&e.data)));
    extensions.0.len() != before
}

/// A track's `audio_input`: `{ "channels": [] | [n] | [n, n + 1], "monitor": "auto" | "in" |
/// "off" }`, channels counted from 1; no input, monitored automatically, when it is left out.
fn read_audio_input(value: Option<&Value>, at: &str) -> Result<AudioInput, ProjectFileError> {
    let at = format!("{at}.audio_input");
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(AudioInput::default()) };
    let a = object(value, &at)?;
    let channel =
        |v: &Value| v.as_u64().and_then(|c| u16::try_from(c).ok()).filter(|c| (1..=MAX_INPUT_CHANNEL).contains(c));
    let bad = || {
        ProjectFileError(format!("{at}.channels: expected [], [n] or [n, n + 1] with n from 1 to {MAX_INPUT_CHANNEL}"))
    };
    let channels = match a.get("channels") {
        None | Some(Value::Null) => InputChannels::None,
        Some(Value::Array(list)) => match list.as_slice() {
            [] => InputChannels::None,
            [one] => InputChannels::Mono(channel(one).ok_or_else(bad)?),
            [left, right] => {
                let (left, right) = (channel(left).ok_or_else(bad)?, channel(right).ok_or_else(bad)?);
                if left.checked_add(1) != Some(right) {
                    return Err(bad());
                }
                InputChannels::Stereo(left)
            }
            _ => return Err(bad()),
        },
        Some(_) => return Err(bad()),
    };
    let monitor = match a.get("monitor").and_then(Value::as_str) {
        None if a.get("monitor").is_none_or(Value::is_null) => Monitor::Auto,
        Some("auto") => Monitor::Auto,
        Some("in") => Monitor::In,
        Some("off") => Monitor::Off,
        _ => return Err(format!("{at}.monitor: expected \"auto\", \"in\" or \"off\"").into()),
    };
    Ok(AudioInput { channels, monitor })
}

/// A track's `midi_output`: `{ "to": "none" | { "port": name } | { "track": id }, "channel":
/// 1–16 or null }`, nowhere when it is left out (`docs/spec/midi-output.md`).
fn read_midi_output(value: Option<&Value>, at: &str) -> Result<MidiOutput, ProjectFileError> {
    let at = format!("{at}.midi_output");
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(MidiOutput::default()) };
    let m = object(value, &at)?;
    let target = match m.get("to") {
        None | Some(Value::Null) => MidiTarget::Nothing,
        Some(Value::String(s)) if s == "none" => MidiTarget::Nothing,
        Some(Value::Object(to)) => {
            match (to.get("port").and_then(Value::as_str), to.get("track").and_then(Value::as_u64)) {
                (Some(name), None) if !name.trim().is_empty() => MidiTarget::Port(name.to_string()),
                (None, Some(id)) => match u32::try_from(id) {
                    Ok(id) => MidiTarget::Track(TrackId(id)),
                    Err(_) => return Err(format!("{at}.to.track: expected a track id").into()),
                },
                _ => return Err(format!("{at}.to: expected {{ \"port\": name }} or {{ \"track\": id }}").into()),
            }
        }
        Some(_) => return Err(format!("{at}.to: expected \"none\", {{ \"port\" }} or {{ \"track\" }}").into()),
    };
    let channel = match m.get("channel") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(c @ 1..=16) => u8::try_from(c).ok(),
            _ => return Err(format!("{at}.channel: expected 1 to 16 or null").into()),
        },
    };
    Ok(MidiOutput { target, channel })
}

/// A track's `midi_input`: `{ "port": "all" | "none" | { "name" }, "channel": 1–16 or null,
/// "monitor": "auto" | "in" | "off" }`, every port and channel when it is left out, and monitored
/// automatically when `monitor` is (files written before it).
fn read_midi_input(value: Option<&Value>, at: &str) -> Result<MidiInput, ProjectFileError> {
    let at = format!("{at}.midi_input");
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(MidiInput::default()) };
    let m = object(value, &at)?;
    let port = match m.get("port") {
        None | Some(Value::Null) => MidiPort::All,
        Some(Value::String(s)) if s == "all" => MidiPort::All,
        Some(Value::String(s)) if s == "none" => MidiPort::Nothing,
        Some(Value::Object(port)) => match port.get("name").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => MidiPort::Named(name.to_string()),
            _ => return Err(format!("{at}.port.name: expected a port's name").into()),
        },
        Some(_) => return Err(format!("{at}.port: expected \"all\", \"none\" or {{ \"name\" }}").into()),
    };
    let channel = match m.get("channel") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_u64() {
            Some(c @ 1..=16) => u8::try_from(c).ok(),
            _ => return Err(format!("{at}.channel: expected 1 to 16 or null").into()),
        },
    };
    let monitor = match m.get("monitor") {
        None | Some(Value::Null) => Monitor::Auto,
        Some(Value::String(s)) => match s.as_str() {
            "auto" => Monitor::Auto,
            "in" => Monitor::In,
            "off" => Monitor::Off,
            _ => return Err(format!("{at}.monitor: expected auto, in or off").into()),
        },
        Some(_) => return Err(format!("{at}.monitor: expected auto, in or off").into()),
    };
    Ok(MidiInput { port, channel, monitor })
}

fn read_channel(value: &Value, at: &str) -> Result<Channel, ProjectFileError> {
    let c = object(value, at)?;
    let role = match c.get("role").and_then(Value::as_str) {
        None | Some("regular") => ChannelRole::Regular,
        Some("master") => ChannelRole::Master,
        Some("effect") => ChannelRole::Effect,
        Some("submix") => ChannelRole::Submix,
        Some(other) => return Err(format!("{at}.role: {other} is not a channel role").into()),
    };
    let mut sends = Vec::new();
    for (i, v) in list(c, "sends", at)?.iter().enumerate() {
        let at = format!("{at}.sends[{i}]");
        let s = object(v, &at)?;
        sends.push(Send {
            target: ChannelId(whole(s, "target", &at)?),
            level: float_or(s, "level", 1.0, &at)?,
            pre_fader: flag(s, "pre_fader", false, &at)?,
        });
    }
    let devices = list(c, "devices", at)?
        .iter()
        .enumerate()
        .map(|(i, v)| read_device(v, &format!("{at}.devices[{i}]")))
        .collect::<Result<_, _>>()?;
    let volume = float_or(c, "volume", 1.0, at)?;
    let pan = float_or(c, "pan", 0.0, at)?;
    if volume < 0.0 || !(-1.0..=1.0).contains(&pan) {
        return Err(format!("{at}: volume must not be negative and pan must be from -1 to 1").into());
    }
    Ok(Channel {
        id: ChannelId(whole(c, "id", at)?),
        name: text(c, "name", at)?,
        role,
        volume,
        pan,
        mute: flag(c, "mute", false, at)?,
        solo: flag(c, "solo", false, at)?,
        cue: flag(c, "cue", false, at)?,
        output: optional_whole(c, "output", at)?.map(ChannelId),
        sends,
        devices,
        automation: read_lanes(c, at)?,
        extensions: extensions(c, at)?,
    })
}

/// The `automation` lanes of a device or channel: points in beat order (those at one beat keep
/// their order), a curve as its two control points (from version 4) or one bend from -1 to 1 (the
/// mirrored curve, as earlier versions wrote it), at most `MAX_POINTS` points a lane.
fn read_lanes(map: &Obj, at: &str) -> Result<Vec<AutomationLane>, ProjectFileError> {
    let mut automation = Vec::new();
    for (i, v) in list(map, "automation", at)?.iter().enumerate() {
        let at = format!("{at}.automation[{i}]");
        let lane = object(v, &at)?;
        let listed = list(lane, "points", &at)?;
        if listed.len() > automation::MAX_POINTS {
            return Err(format!("{at}.points: more than {} points", automation::MAX_POINTS).into());
        }
        let mut points = Vec::with_capacity(listed.len());
        for (j, p) in listed.iter().enumerate() {
            let at = format!("{at}.points[{j}]");
            let p = object(p, &at)?;
            let curve = read_curve(p, &at)?;
            let (beat, value) = (float(p, "beat", &at)?, float(p, "value", &at)?);
            points.push(AutomationPoint { beat, value, curve });
        }
        // In beat order, as the model keeps them; points at the same beat keep their order.
        points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        // Each point gets a new id: the file holds none (#763 › 1).
        automation.push(AutomationLane {
            param: required_text(lane, "param", &at)?,
            points: points.into(),
            enabled: flag(lane, "enabled", true, &at)?,
        });
    }
    Ok(automation)
}

/// A point's `curve`: four numbers (x1, y1, x2, y2), each from -0.5 to 1.5 (a split's halves can
/// lie outside 0 to 1, `automation::CONTROL_MIN`, `CONTROL_MAX`), or before version 4 one bend
/// from -1 to 1; straight when left out.
fn read_curve(p: &Obj, at: &str) -> Result<automation::Curve, ProjectFileError> {
    let bad =
        || ProjectFileError(format!("{at}.curve: expected four numbers from -0.5 to 1.5, or a number from -1 to 1"));
    match p.get("curve") {
        None | Some(Value::Null) => Ok(automation::Curve::STRAIGHT),
        Some(Value::Array(list)) => {
            let values: Option<Vec<f64>> = list.iter().map(Value::as_f64).collect();
            let values: [f64; 4] = values.and_then(|v| v.try_into().ok()).ok_or_else(bad)?;
            automation::Curve::from_array(values).ok_or_else(bad)
        }
        Some(_) => {
            let bend = float(p, "curve", at)?;
            if !(-1.0..=1.0).contains(&bend) {
                return Err(bad());
            }
            Ok(automation::Curve::bend(bend))
        }
    }
}

fn read_device(value: &Value, at: &str) -> Result<Device, ProjectFileError> {
    let d = object(value, at)?;
    let kind_at = format!("{at}.kind");
    let k = object(d.get("kind").unwrap_or(&Value::Null), &kind_at)?;
    let kind = match k.get("type").and_then(Value::as_str) {
        Some("builtin") => DeviceKind::Builtin(required_text(k, "id", &kind_at)?),
        Some("sd") => DeviceKind::Sd,
        Some("faust") => DeviceKind::Faust { path: required_text(k, "path", &kind_at)? },
        Some("clap") => DeviceKind::Clap { id: required_text(k, "id", &kind_at)? },
        Some("vst3") => DeviceKind::Vst3 { id: required_text(k, "id", &kind_at)? },
        Some("vst2") => DeviceKind::Vst2 {
            id: whole(k, "id", &kind_at)?,
            inputs: match k.get("inputs") {
                None => None,
                Some(value) => Some(match value.as_u64() {
                    Some(1) => Vst2Inputs::Mono,
                    Some(2) => Vst2Inputs::Stereo,
                    _ => return Err(format!("{kind_at}.inputs: expected 1 or 2").into()),
                }),
            },
        },
        Some("au") => DeviceKind::Au { id: required_text(k, "id", &kind_at)? },
        Some("au3") => DeviceKind::Au3 { id: required_text(k, "id", &kind_at)? },
        Some("foreign") => {
            DeviceKind::Foreign { format: required_text(k, "format", &kind_at)?, id: required_text(k, "id", &kind_at)? }
        }
        Some("group") => DeviceKind::Group(Box::new(read_group(k, &kind_at)?)),
        // Dropping a device that is not understood could drop the devices inside it.
        Some(other) => {
            return Err(format!("{kind_at}.type: this project uses a device a newer Suhina knows ({other})").into());
        }
        None => {
            return Err(
                format!("{kind_at}.type: expected builtin, sd, clap, vst3, vst2, au, au3, foreign or group").into()
            );
        }
    };
    let mut params = Vec::new();
    for (i, v) in list(d, "params", at)?.iter().enumerate() {
        let at = format!("{at}.params[{i}]");
        let p = object(v, &at)?;
        params.push(DeviceParam { id: required_text(p, "id", &at)?, value: float(p, "value", &at)? });
    }
    let automation = read_lanes(d, at)?;
    // A key (sidechain), from version 14 (`docs/spec/sidechain.md` › Project file).
    let mut inputs = Vec::new();
    for (i, v) in list(d, "inputs", at)?.iter().enumerate() {
        let at = format!("{at}.inputs[{i}]");
        let input = object(v, &at)?;
        let source_at = format!("{at}.source");
        let source = object(input.get("source").unwrap_or(&Value::Null), &source_at)?;
        let tap = match source.get("tap") {
            None | Some(Value::Null) => TapPoint::default(),
            Some(Value::String(name)) => TapPoint::from_name(name)
                .ok_or_else(|| ProjectFileError(format!("{source_at}.tap: unknown tap point {name:?}")))?,
            Some(_) => return Err(format!("{source_at}.tap: expected preFx, postFx or postFader").into()),
        };
        inputs.push(DeviceInput {
            port: text(input, "port", &at)?,
            source: SignalPoint::Channel { channel: ChannelId(whole(source, "channel", &source_at)?), tap },
            gain: float_or(input, "gain", 1.0, &at)?,
            enabled: flag(input, "enabled", true, &at)?,
        });
    }
    // An instrument whatever its plug-in is now, from version 15 (#1416); before it the
    // `suhina/instrument` and `suhina/missing-instrument` extensions said so.
    let mut extensions = extensions(d, at)?;
    let hosted = matches!(
        kind,
        DeviceKind::Clap { .. }
            | DeviceKind::Vst2 { .. }
            | DeviceKind::Vst3 { .. }
            | DeviceKind::Au { .. }
            | DeviceKind::Au3 { .. }
    );
    let placeholder = matches!(kind, DeviceKind::Foreign { .. });
    let was_instrument = (hosted && take_extension(&mut extensions, "instrument", <[u8]>::is_empty))
        | (placeholder && take_extension(&mut extensions, "missing-instrument", <[u8]>::is_empty));
    let mut device = Device {
        inputs,
        instrument: flag(d, "instrument", false, at)? || was_instrument,
        // From version 6 (#763 › 1); earlier files' devices get theirs when the project is opened.
        id: DeviceId(read_id(d, at)?),
        name: text(d, "name", at)?,
        kind,
        enabled: flag(d, "enabled", true, at)?,
        state: bytes(d, "state", at)?.map(Into::into),
        params,
        hidden_params: read_plugin_param_ids(d, at, "hidden_params", MAX_HIDDEN_PARAMS)?,
        knob_params: read_plugin_param_ids(d, at, "knob_params", MAX_KNOB_PARAMS)?,
        automation,
        clip_host: flag(d, "clip_host", false, at)?,
        extensions,
    };
    // An EQ saved with two curves and a Mode, before its 24 band slots: its values and automation
    // move onto the slots so it sounds as it did (docs/spec/eq.md › Projects saved with two
    // curves). The ids tell, so no format version marks it.
    suhina_model::eq_device_to_slots(&mut device);
    // Nor does a project hold the EQ's audition: one a file carries is dropped.
    suhina_model::eq_drop_passing(&mut device);
    Ok(device)
}

/// A device group. Its limits (branch and macro counts, depth, ranges) are checked by
/// `Project::validate` after the whole project is read; the JSON parser's own nesting limit
/// bounds how deep this recursion goes before that.
fn read_group(k: &Obj, at: &str) -> Result<DeviceGroup, ProjectFileError> {
    let mut branches = Vec::new();
    for (i, v) in list(k, "branches", at)?.iter().enumerate() {
        let at = format!("{at}.branches[{i}]");
        let b = object(v, &at)?;
        let mut devices = Vec::new();
        for (j, d) in list(b, "devices", &at)?.iter().enumerate() {
            devices.push(read_device(d, &format!("{at}.devices[{j}]"))?);
        }
        let whole_or = |key: &str, default: u8| match b.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(_) => whole::<u8>(b, key, &at),
        };
        branches.push(Branch {
            name: text(b, "name", &at)?,
            volume: float_or(b, "volume", 1.0, &at)?,
            pan: float_or(b, "pan", 0.0, &at)?,
            mute: flag(b, "mute", false, &at)?,
            solo: flag(b, "solo", false, &at)?,
            // From version 27; earlier files play every key and velocity with no choke.
            key_low: whole_or("key_low", 0)?,
            key_high: whole_or("key_high", 127)?,
            velocity_low: whole_or("velocity_low", 1)?,
            velocity_high: whole_or("velocity_high", 127)?,
            choke: whole_or("choke", 0)?,
            out_note: match b.get("out_note") {
                None | Some(Value::Null) => None,
                Some(_) => Some(whole::<u8>(b, "out_note", &at)?),
            },
            sends: match b.get("sends") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|v| {
                        v.as_f64()
                            .filter(|n| n.is_finite())
                            .ok_or_else(|| ProjectFileError(format!("{at}.sends: expected finite numbers")))
                    })
                    .collect::<Result<Vec<f64>, _>>()?,
                Some(_) => return Err(format!("{at}.sends: expected a list").into()),
            },
            devices,
            extensions: extensions(b, &at)?,
        });
    }
    let mut returns = Vec::new();
    for (i, v) in list(k, "returns", at)?.iter().enumerate() {
        let at = format!("{at}.returns[{i}]");
        let r = object(v, &at)?;
        let mut devices = Vec::new();
        for (j, d) in list(r, "devices", &at)?.iter().enumerate() {
            devices.push(read_device(d, &format!("{at}.devices[{j}]"))?);
        }
        returns.push(suhina_model::ReturnChain {
            name: text(r, "name", &at)?,
            volume: float_or(r, "volume", 1.0, &at)?,
            mute: flag(r, "mute", false, &at)?,
            devices,
            extensions: extensions(r, &at)?,
        });
    }
    let mut group = DeviceGroup { branches, returns, macros: Vec::new(), drum_kit: flag(k, "drum_kit", false, at)? };
    for (i, v) in list(k, "macros", at)?.iter().enumerate() {
        let at = format!("{at}.macros[{i}]");
        let m = object(v, &at)?;
        let entries = list(m, "mappings", &at)?;
        if entries.len() > suhina_model::MAX_MACRO_MAPPINGS {
            return Err(format!("{at}.mappings: at most {} mappings a macro", suhina_model::MAX_MACRO_MAPPINGS).into());
        }
        let mut mappings = Vec::new();
        for (j, v) in entries.iter().enumerate() {
            let at = format!("{at}.mappings[{j}]");
            let x = object(v, &at)?;
            mappings.push(MacroMapping {
                device: read_mapped_device(&group, x, &at)?,
                param: required_text(x, "param", &at)?,
                min: float_or(x, "min", 0.0, &at)?,
                max: float_or(x, "max", 1.0, &at)?,
                legacy_controls: flag(x, "legacy_controls", false, &at)?,
            });
        }
        group.macros.push(Macro { name: text(m, "name", &at)?, mappings });
    }
    Ok(group)
}

/// A macro mapping's device: its id from version 7 (#763 › 1), or before that its path relative
/// to the group (`[branch, index, …]`), read as its place among the group's devices until the
/// project gives them ids.
fn read_mapped_device(group: &DeviceGroup, x: &Obj, at: &str) -> Result<MappedDevice, ProjectFileError> {
    match x.get("device") {
        Some(Value::Number(n)) => {
            let id = n.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n != 0);
            id.map(|id| MappedDevice::Id(DeviceId(id)))
                .ok_or_else(|| format!("{at}.device: expected a device id, a whole number from 1").into())
        }
        _ => {
            let mut path = Vec::new();
            for step in list(x, "device", at)? {
                let step = step.as_u64().and_then(|n| u32::try_from(n).ok());
                path.push(step.ok_or_else(|| format!("{at}.device: expected a list of whole numbers"))?);
            }
            group.nth_at(&path).ok_or_else(|| format!("{at}.device: no device in the group at {path:?}").into())
        }
    }
}

/// A content, and for one with audio written before version 10, the audio state its region held.
fn read_content(value: &Value, at: &str) -> Result<(ClipContent, Option<ClipAudio>), ProjectFileError> {
    let c = object(value, at)?;
    let mut lanes = Vec::new();
    let mut legacy = None;
    // Expression points in all the content's notes, against MAX_CONTENT_EXPRESSION_POINTS.
    let mut expression_points = 0;
    for (i, v) in list(c, "lanes", at)?.iter().enumerate() {
        let at = format!("{at}.lanes[{i}]");
        let lane = object(v, &at)?;
        let target = optional_whole(lane, "target", &at)?.map(TrackId);
        let data = match (lane.get("notes"), lane.get("audio")) {
            (Some(_), None) => {
                let mut notes = Vec::new();
                for (j, n) in list(lane, "notes", &at)?.iter().enumerate() {
                    let at = format!("{at}.notes[{j}]");
                    let n = object(n, &at)?;
                    let key: u8 = whole(n, "key", &at)?;
                    let channel: u8 = optional_whole(n, "channel", &at)?.unwrap_or(0);
                    if key > 127 || channel > 15 {
                        return Err(format!("{at}: key must be 0 to 127 and channel 0 to 15").into());
                    }
                    let time = float(n, "time", &at)?;
                    let duration = float(n, "duration", &at)?;
                    notes.push(Note {
                        time,
                        duration,
                        key,
                        velocity: float_or(n, "velocity", 1.0, &at)?.clamp(0.0, 1.0) as f32,
                        release_velocity: float_or(n, "release_velocity", 0.0, &at)?.clamp(0.0, 1.0) as f32,
                        channel,
                        // A file from before muted notes reads every note as unmuted.
                        muted: flag(n, "muted", false, &at)?,
                        velocity_range: velocity_range(n, &at)?,
                        expression: read_expression(n, duration, &mut expression_points, &at)?,
                    });
                }
                LaneData::Notes(notes.into())
            }
            (None, Some(audio)) => {
                let (region, state) = read_audio(audio, &format!("{at}.audio"))?;
                // The clips of a content take one state: a content whose audio lanes played with
                // different ones cannot be read into it unchanged, so it is refused, not altered.
                match (&legacy, state) {
                    (None, state) => legacy = state,
                    (Some(first), Some(state)) if *first != state => {
                        return Err(format!(
                            "{at}.audio: the content's audio lanes have different gain, transpose or warp; \
                             a clip plays one, so this file of an older version cannot be read"
                        )
                        .into());
                    }
                    _ => {}
                }
                LaneData::Audio(region)
            }
            _ => return Err(format!("{at}: a lane has either notes or audio").into()),
        };
        lanes.push(ContentLane { target, data });
    }
    let content = ClipContent {
        linked: flag(c, "linked", false, at)?,
        id: ContentId(whole(c, "id", at)?),
        name: text(c, "name", at)?,
        length: float(c, "length", at)?,
        lanes: lanes.into(),
        extensions: extensions(c, at)?,
        scale: read_scale(c, "scale", at)?,
    };
    Ok((content, legacy))
}

/// An audio region, and the audio state it held when the file is older than version 10 (it has a
/// `warped`, `stretch`, `warp_markers`, `gain` or `transpose`).
fn read_audio(value: &Value, at: &str) -> Result<(AudioRegion, Option<ClipAudio>), ProjectFileError> {
    let a = object(value, at)?;
    let old = ["warped", "stretch", "warp_markers", "gain", "transpose"].iter().any(|k| a.contains_key(*k));
    let state = if old { Some(read_clip_audio(a, at)?) } else { None };
    let absolute_file = match a.get("absolute_file") {
        None | Some(Value::Null) => None,
        Some(_) => Some(required_text(a, "absolute_file", at)?),
    };
    let region = AudioRegion {
        file: required_text(a, "file", at)?,
        absolute_file,
        sample_rate: optional_whole(a, "sample_rate", at)?,
        channels: optional_whole(a, "channels", at)?,
        duration_seconds: optional_float(a, "duration_seconds", at)?,
        stream: optional_whole(a, "stream", at)?,
    };
    Ok((region, state))
}

/// A clip's audio state: the `audio` of a clip, or the fields of a region before version 10.
fn read_clip_audio(a: &Map<String, Value>, at: &str) -> Result<ClipAudio, ProjectFileError> {
    let stretch = match a.get("stretch") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.as_str()),
        Some(_) => return Err(format!("{at}.stretch: expected a stretch mode's name").into()),
    };
    let stretch = match stretch {
        Some("repitch") => StretchMode::Repitch,
        Some("rhythmic") => StretchMode::Rhythmic,
        Some("tonal") => StretchMode::Tonal,
        Some("texture") => StretchMode::Texture,
        None | Some("smooth") => StretchMode::Smooth,
        Some("high_quality") => StretchMode::HighQuality,
        Some(other) => return Err(format!("{at}.stretch: {other} is not a stretch mode").into()),
    };
    let mut warp_markers = Vec::new();
    for (i, v) in list(a, "warp_markers", at)?.iter().enumerate() {
        let at = format!("{at}.warp_markers[{i}]");
        let m = object(v, &at)?;
        warp_markers.push(WarpMarker { time: float(m, "time", &at)?, audio_time: float(m, "audio_time", &at)? });
    }
    let mut gain_envelope = Vec::new();
    for (i, v) in list(a, "gain_envelope", at)?.iter().enumerate() {
        let at = format!("{at}.gain_envelope[{i}]");
        let p = object(v, &at)?;
        let db = float(p, "db", &at)?;
        if !GAIN_POINT_RANGE.contains(&db) {
            let (low, high) = (GAIN_POINT_RANGE.start(), GAIN_POINT_RANGE.end());
            return Err(format!("{at}.db: {db} is outside {low} to +{high} dB").into());
        }
        gain_envelope.push(GainPoint { beat: float(p, "beat", &at)?, db, curve: read_curve(p, &at)? });
    }
    if gain_envelope.len() > MAX_GAIN_POINTS {
        return Err(format!("{at}.gain_envelope: more than {MAX_GAIN_POINTS} points").into());
    }
    let tempo_source = match a.get("tempo_source") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(
            TempoSource::from_name(name)
                .ok_or_else(|| ProjectFileError(format!("{at}.tempo_source: not a tempo source")))?,
        ),
        Some(_) => return Err(format!("{at}.tempo_source: expected a name").into()),
    };
    let gain = float_or(a, "gain", 1.0, at)?;
    if !(gain >= 0.0 && gain <= max_clip_gain() * (1.0 + 1e-9)) {
        return Err(format!("{at}.gain: {gain} is outside 0 to {} (+{CLIP_GAIN_MAX_DB} dB)", max_clip_gain()).into());
    }
    let mut ara_stages = Vec::new();
    for stage in list(a, "ara_stages", at)? {
        let stage = object(stage, at)?;
        let mut passes = Vec::new();
        for pass in list(stage, "passes", at)? {
            let pass = object(pass, at)?;
            passes.push([float(pass, "from", at)?, float(pass, "length", at)?, float(pass, "offset", at)?]);
        }
        ara_stages.push(suhina_model::AraStage {
            host: DeviceId(whole(stage, "host", at)?),
            input: ContentId(whole(stage, "input", at)?),
            stale: flag(stage, "stale", false, at)?,
            passes,
        });
    }
    let audio = ClipAudio {
        ara_stages,
        gain,
        gain_envelope,
        transpose: float_or(a, "transpose", 0.0, at)?,
        warped: flag(a, "warped", false, at)?,
        stretch,
        warp_markers,
        tempo_source,
        warp: read_warp_settings(a, at)?,
    };
    if !audio.ara_stages.is_empty() && !audio.is_valid() {
        return Err(format!("{at}: invalid ARA stages").into());
    }
    Ok(audio)
}

/// Most warp markers the clips of a file before version 10 are given in all, copied from their
/// contents' regions: a small file of many clips on one region with many markers would otherwise
/// copy them for every clip.
const MAX_LEGACY_MARKERS: usize = 1_000_000;

/// The audio states the regions of a file before version 10 held, by content, and how many more
/// warp markers the clips that take them may copy.
struct Legacy {
    states: HashMap<ContentId, ClipAudio>,
    markers_left: std::cell::Cell<usize>,
}

impl Legacy {
    /// The state of `content`'s region for one more clip, within the marker budget.
    fn for_clip(&self, content: ContentId, at: &str) -> Result<ClipAudio, ProjectFileError> {
        let Some(state) = self.states.get(&content) else { return Ok(ClipAudio::default()) };
        let left = self.markers_left.get().checked_sub(state.warp_markers.len()).ok_or_else(|| {
            ProjectFileError(format!(
                "{at}: more than {MAX_LEGACY_MARKERS} warp markers in all for the clips of this file"
            ))
        })?;
        self.markers_left.set(left);
        Ok(state.clone())
    }
}

/// A clip; one without an `audio` state of its own (a file older than version 10) takes the one its
/// content's region held, from `legacy`.
fn read_clip(value: &Value, at: &str, legacy: &Legacy) -> Result<Clip, ProjectFileError> {
    let c = object(value, at)?;
    let content = ContentId(whole(c, "content", at)?);
    let audio = match c.get("audio") {
        None | Some(Value::Null) => legacy.for_clip(content, at)?,
        Some(v) => {
            let at = format!("{at}.audio");
            read_clip_audio(object(v, &at)?, &at)?
        }
    };
    let loop_range = match c.get("loop") {
        None | Some(Value::Null) => None,
        Some(Value::Array(pair)) if pair.len() == 2 => {
            let at_point = |i: usize| pair.get(i).and_then(Value::as_f64).filter(|v| v.is_finite());
            match (at_point(0), at_point(1)) {
                (Some(start), Some(end)) if start <= end => Some(LoopRange { start, end }),
                _ => return Err(format!("{at}.loop: expected [start, end] with start before end").into()),
            }
        }
        Some(_) => return Err(format!("{at}.loop: expected [start, end]").into()),
    };
    Ok(Clip {
        id: ClipId(read_id(c, at)?),
        content,
        start: float(c, "start", at)?,
        length: float(c, "length", at)?,
        offset: float_or(c, "offset", 0.0, at)?,
        loop_range,
        enabled: flag(c, "enabled", true, at)?,
        fade_in: float_or(c, "fade_in", 0.0, at)?,
        fade_out: float_or(c, "fade_out", 0.0, at)?,
        fade_in_curve: fade_curve(c, "fade_in", at)?,
        fade_out_curve: fade_curve(c, "fade_out", at)?,
        follow_action: read_follow(c, at)?,
        launch: read_launch(c, at)?,
        color: read_color(c.get("color"), at)?,
        ara: read_ara(c, at)?,
        audio,
        swing: read_swing(c, at)?,
        extensions: extensions(c, at)?,
    })
}

/// A clip's `swing` (version 11 on): `{ amount, own }`, the amount 0 to 1; missing or `null` is the
/// starting one, following the project's swing.
fn read_swing(c: &Obj, at: &str) -> Result<ClipSwing, ProjectFileError> {
    match c.get("swing") {
        None | Some(Value::Null) => Ok(ClipSwing::default()),
        Some(v) => {
            let at = format!("{at}.swing");
            let s = object(v, &at)?;
            let amount = float_or(s, "amount", 0.0, &at)?;
            if !SWING_RANGE.contains(&amount) {
                return Err(format!("{at}.amount: {amount} is not 0 to 1").into());
            }
            Ok(ClipSwing { amount, own: flag(s, "own", false, &at)? })
        }
    }
}

/// A `color` field, `#RRGGBB`; missing or null is none.
fn read_color(value: Option<&Value>, at: &str) -> Result<Option<Rgb>, ProjectFileError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(hex)) => {
            let digits = hex.strip_prefix('#').unwrap_or(hex);
            let parsed = (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(digits, 16).ok())
                .flatten();
            let rgb = parsed.ok_or_else(|| ProjectFileError(format!("{at}.color: expected #RRGGBB")))?;
            Ok(Some(Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)))
        }
        Some(_) => Err(format!("{at}.color: expected #RRGGBB").into()),
    }
}

/// A clip's follow action, `follow`: off when missing (files written before follow actions).
fn read_follow(c: &Obj, at: &str) -> Result<FollowAction, ProjectFileError> {
    let at = format!("{at}.follow");
    let f = match c.get("follow") {
        None | Some(Value::Null) => return Ok(FollowAction::default()),
        Some(value) => object(value, &at)?,
    };
    let default = FollowAction::default();
    let kind = |key: &str, default: FollowKind| -> Result<FollowKind, ProjectFileError> {
        match f.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::String(name)) => FollowKind::from_name(name)
                .ok_or_else(|| ProjectFileError(format!("{at}.{key}: unknown follow action {name:?}"))),
            Some(_) => Err(format!("{at}.{key}: expected a follow action name").into()),
        }
    };
    let chance = |key: &str, default: u32| -> Result<u32, ProjectFileError> {
        match f.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(value) => value
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v <= FollowAction::MAX_CHANCE)
                .ok_or_else(|| ProjectFileError(format!("{at}.{key}: expected a whole number from 0 to 100"))),
        }
    };
    let follow = FollowAction {
        enabled: flag(f, "enabled", default.enabled, &at)?,
        time: float_or(f, "time", default.time, &at)?,
        linked: flag(f, "linked", default.linked, &at)?,
        action_a: kind("a", default.action_a)?,
        action_b: kind("b", default.action_b)?,
        chance_a: chance("chance_a", default.chance_a)?,
        chance_b: chance("chance_b", default.chance_b)?,
    };
    if !follow.is_valid() {
        return Err(format!("{at}.time: expected more than 0 and at most {} beats", FollowAction::MAX_TIME).into());
    }
    Ok(follow)
}

/// Adds `mapping` to `mappings`, refusing a source that is mapped already (a source has one
/// target at most) and a project with more than [`MAX_MAPPINGS`], so a file cannot make opening
/// it slow or leave a project that refuses every `mapping.add`.
fn push_mapping(
    mappings: &mut Vec<ControllerMapping>,
    sources: &mut HashSet<MappingSource>,
    mapping: ControllerMapping,
    at: &str,
) -> Result<(), ProjectFileError> {
    if mappings.len() >= MAX_MAPPINGS {
        return Err(ProjectFileError(format!("{at}: a project keeps at most {MAX_MAPPINGS} mappings")));
    }
    if !sources.insert(mapping.source.clone()) {
        return Err(ProjectFileError(format!("{at}: {} is mapped twice", mapping.source.name())));
    }
    mappings.push(mapping);
    Ok(())
}

/// A mapping's `source`: `key:Q`, `note:1:60`.
fn read_source(m: &Obj, at: &str) -> Result<MappingSource, ProjectFileError> {
    let name = match m.get("source") {
        Some(Value::String(name)) => name.as_str(),
        _ => return Err(ProjectFileError(format!("{at}.source: expected a key or a note"))),
    };
    MappingSource::from_name(name).ok_or_else(|| ProjectFileError(format!("{at}.source: unknown source {name:?}")))
}

/// A controller mapping (version 9, #1162): `source`, and `target` with its `command` and the
/// `track` and `scene` that command needs, the scene from 0. The track and scene need not exist:
/// a mapping whose target is gone is kept, unused.
fn read_controller_mapping(value: &Value, at: &str) -> Result<ControllerMapping, ProjectFileError> {
    let m = object(value, at)?;
    let source = read_source(m, at)?;
    let at_target = format!("{at}.target");
    let t = object(m.get("target").unwrap_or(&Value::Null), &at_target)?;
    let command = required_text(t, "command", &at_target)?;
    if let Some(takes) = MappingTarget::takes(&command)
        && let Some(key) = t.keys().find(|k| k.as_str() != "command" && !takes.contains(&k.as_str()))
    {
        return Err(ProjectFileError(format!("{at_target}: {command} takes {}, not {key:?}", takes.join(" and "))));
    }
    let track = optional_whole(t, "track", &at_target)?.map(TrackId);
    let scene = optional_whole(t, "scene", &at_target)?;
    let target = MappingTarget::from_command(&command, track, scene).ok_or_else(|| {
        ProjectFileError(format!(
            "{at_target}: expected clip.launch with a track and a scene, scene.launch with a scene, or track.stop with a track, got {command:?}"
        ))
    })?;
    Ok(ControllerMapping { source, target })
}

/// A launch mapping of a file before version 9, read as a controller mapping: `source`, `target`
/// (slot, scene or stop) and the `track` and `scene` the target needs, the scene from 0 (from
/// version 8, #763 › 1; from 1 before). The track need not exist: a mapping whose track is gone
/// is kept, unused.
fn read_launch_mapping(value: &Value, at: &str, version: u64) -> Result<ControllerMapping, ProjectFileError> {
    let m = object(value, at)?;
    let source = read_source(m, at)?;
    let scene = || -> Result<usize, ProjectFileError> {
        let number: usize = whole(m, "scene", at)?;
        if version >= 8 {
            return Ok(number);
        }
        number.checked_sub(1).ok_or_else(|| ProjectFileError(format!("{at}.scene: scenes count from 1")))
    };
    let track = || whole(m, "track", at).map(TrackId);
    let target = match m.get("target").and_then(Value::as_str) {
        Some("slot") => MappingTarget::Slot { track: track()?, scene: scene()? },
        Some("scene") => MappingTarget::Scene { scene: scene()? },
        Some("stop") => MappingTarget::Stop { track: track()? },
        _ => return Err(ProjectFileError(format!("{at}.target: expected slot, scene or stop"))),
    };
    Ok(ControllerMapping { source, target })
}

/// A clip's launch settings, `launch`: the defaults when missing (files written before launch
/// settings), and for each of its keys that is missing.
fn read_launch(c: &Obj, at: &str) -> Result<LaunchSettings, ProjectFileError> {
    let at = format!("{at}.launch");
    let l = match c.get("launch") {
        None | Some(Value::Null) => return Ok(LaunchSettings::default()),
        Some(value) => object(value, &at)?,
    };
    let name = |key: &str| match l.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => Ok(Some(name.as_str())),
        Some(_) => Err(ProjectFileError(format!("{at}.{key}: expected a name"))),
    };
    let mode = match name("mode")? {
        None => LaunchMode::default(),
        Some(text) => LaunchMode::from_name(text)
            .ok_or_else(|| ProjectFileError(format!("{at}.mode: unknown launch mode {text:?}")))?,
    };
    let quantization = match name("quantization")? {
        None => LaunchQuantization::default(),
        Some(text) => LaunchQuantization::from_name(text)
            .ok_or_else(|| ProjectFileError(format!("{at}.quantization: unknown launch quantisation {text:?}")))?,
    };
    Ok(LaunchSettings { mode, legato: flag(l, "legato", false, &at)?, quantization })
}

/// A scale, `key` in `o`: `None` when missing (files written before scales), else
/// `{ "root", "mode" }` with a root 0 to 11 and a mode the model knows; anything else is an error
/// naming where it is.
fn read_scale(o: &Obj, key: &str, at: &str) -> Result<Option<Scale>, ProjectFileError> {
    let at = format!("{at}.{key}");
    let s = match o.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(value) => object(value, &at)?,
    };
    let root = match s.get("root").and_then(Value::as_u64) {
        Some(root) if root <= 11 => root as u8,
        Some(root) => return Err(format!("{at}.root: expected 0 to 11, got {root}").into()),
        None => return Err(format!("{at}.root: expected a whole number 0 to 11").into()),
    };
    let mode = match s.get("mode") {
        Some(Value::String(name)) => ScaleMode::from_name(name)
            .ok_or_else(|| ProjectFileError(format!("{at}.mode: unknown scale mode {name:?}")))?,
        _ => return Err(format!("{at}.mode: expected a scale mode name").into()),
    };
    Scale::new(root, mode).map(Some).ok_or_else(|| ProjectFileError(format!("{at}.root: expected 0 to 11")))
}

/// A fade's shape and curve, `<fade>_shape` and `<fade>_curve`: linear and 0 when missing (files
/// written before fade shapes).
fn fade_curve(c: &Obj, fade: &str, at: &str) -> Result<FadeCurve, ProjectFileError> {
    let shape_key = format!("{fade}_shape");
    let shape = match c.get(&shape_key) {
        None | Some(Value::Null) => FadeShape::default(),
        Some(Value::String(name)) => FadeShape::from_name(name)
            .ok_or_else(|| ProjectFileError(format!("{at}.{shape_key}: unknown fade shape {name:?}")))?,
        Some(_) => return Err(format!("{at}.{shape_key}: expected a fade shape name").into()),
    };
    let curve_key = format!("{fade}_curve");
    let curve = float_or(c, &curve_key, 0.0, at)?;
    if !(-1.0..=1.0).contains(&curve) {
        return Err(format!("{at}.{curve_key}: expected -1 to 1, got {curve}").into());
    }
    Ok(FadeCurve { shape, curve })
}

#[cfg(test)]
mod tests;
