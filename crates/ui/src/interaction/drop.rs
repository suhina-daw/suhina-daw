// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Dragging from the browser, or files from the system, into the project
//! (`docs/spec/browser.md` › Dragging into the project): what is dragged, where it can land,
//! and the commands a drop runs. The views say which target is under the pointer; this module
//! turns a drop on it into `clip.addFiles`, `track.add` and `device.add`/`device.addPlugin`, so
//! a drop is the same commands agents use.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_engine::model::TrackId;
use suhina_library::Item;
use suhina_media::info::FileKind;

/// What a dragged browser item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Folder,
    Sample,
    Midi,
    /// A preset file (its first voice) or one voice of a bank.
    Preset,
    Project,
    Instrument,
    Effect,
    AudioEffect,
    /// A built-in MIDI effect: it goes before a MIDI track's instrument.
    MidiEffect,
    /// A heading in the tree (Instruments, Plug-ins, a vendor).
    Heading,
}

impl ItemKind {
    /// Whether it becomes a clip.
    pub fn is_file_clip(self) -> bool {
        matches!(self, Self::Sample | Self::Midi)
    }

    /// Whether it becomes a device on a track.
    pub fn is_device(self) -> bool {
        matches!(self, Self::Instrument | Self::Effect | Self::AudioEffect | Self::MidiEffect | Self::Preset)
    }
}

/// Where a device carried from a chain or a strip's list started (#688): the panel or row puts
/// its track and index here as the drag starts, and the window takes it from there.
pub const DEVICE_CARRY: &str = "device-carry-start";

/// Says that a drag of the top-level device `index` on `track` started this frame.
pub fn start_device_carry(ctx: &egui::Context, track: suhina_engine::model::TrackId, index: usize) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(DEVICE_CARRY), (track, index)));
}

/// The index a carry started with [`start_chain_carry`] has in place of one device's.
pub const WHOLE_CHAIN: usize = usize::MAX;

/// Says that a drag of every device of `track` started this frame, by the heading of its list.
pub fn start_chain_carry(ctx: &egui::Context, track: suhina_engine::model::TrackId) {
    start_device_carry(ctx, track, WHOLE_CHAIN);
}

/// Where the shown chain's top-level devices are this frame: the track, the chain's area and
/// each device's index and panel, left to right. A device carried and let go over it moves to
/// the place under the pointer (`device.move`).
pub const DEVICE_SLOTS: &str = "device-slots";

/// The device being carried, set by the window every frame while it is, so the chain can show
/// where it would go.
pub const DEVICE_CARRYING: &str = "device-carrying";

/// One shown list of a track's top-level devices: the detail area's chain (left to right) or a
/// mixer strip's list (top to bottom), drawn in frame `pass`.
#[derive(Debug, Clone)]
pub struct DeviceSlots {
    pub track: suhina_engine::model::TrackId,
    pub area: egui::Rect,
    pub slots: Vec<(usize, egui::Rect)>,
    pub vertical: bool,
    pub pass: u64,
    /// The index after the last clip host when the list shows only them (the ARA tab): a device
    /// carried from outside them stays after the hosts, as `device.move` and `keep_hosts_first`
    /// place it.
    pub host_floor: Option<usize>,
}

impl DeviceSlots {
    /// Where a device let go at `pointer` goes along this list ([`device_slot_at`]).
    pub fn at(&self, pointer: egui::Pos2) -> Option<usize> {
        device_slot_at(&self.slots, if self.vertical { pointer.y } else { pointer.x }, self.vertical)
    }

    /// Where the device carried from `from` let go at `pointer` goes along this list.
    pub fn at_from(&self, pointer: egui::Pos2, from: usize) -> Option<usize> {
        self.at(pointer).map(|to| clamp_device_slot(to, from, self.host_floor))
    }
}

impl DeviceSlots {
    /// Where the device carried from `from` ([`WHOLE_CHAIN`] for all of them) goes along its own list
    /// when it is let go at `pointer`, moved or with `copy` copied; `None` where it stays as it is.
    pub fn place(&self, pointer: egui::Pos2, from: usize, copy: bool) -> Option<usize> {
        // All of them have no other place to move to.
        let moves = |to: &usize| from != WHOLE_CHAIN && *to != from && *to != from + 1;
        self.at_from(pointer, from).filter(|to| copy || moves(to))
    }

    /// Where the line for that place is drawn: across the list, at the edge of the device after it.
    pub fn line(&self, to: usize) -> Option<f32> {
        let edge = |r: &egui::Rect| if self.vertical { (r.top(), r.bottom()) } else { (r.left(), r.right()) };
        let after = self.slots.iter().find(|(index, _)| *index == to).map(|(_, r)| edge(r).0);
        after.or_else(|| self.slots.last().map(|(_, r)| edge(r).1))
    }
}

/// Where the line goes that shows the place in `list` of the device being carried over it, if one of
/// its own is; Ctrl copies it there.
pub fn carried_line(ui: &egui::Ui, list: &DeviceSlots) -> Option<f32> {
    let carried = ui.data(|d| d.get_temp::<(TrackId, usize)>(egui::Id::unique(DEVICE_CARRYING)));
    let (_, from) = carried.filter(|(track, _)| *track == list.track)?;
    let pointer = ui.ctx().pointer_latest_pos().filter(|p| list.area.contains(*p))?;
    list.line(list.place(pointer, from, ui.input(|i| i.modifiers.command))?)
}

/// Where a carried device `from` let go at a `to` before a clip host lands: in the ARA tab
/// (`host_floor` = its leading host count), a device that is not a host stays after the hosts, as
/// `device.move` followed by `keep_hosts_first` puts it; a host may still move among them.
pub fn clamp_device_slot(to: usize, from: usize, host_floor: Option<usize>) -> usize {
    match host_floor {
        Some(floor) if from >= floor => to.max(floor),
        _ => to,
    }
}

/// Adds `list` to this frame's device lists (the lists of earlier frames go).
pub fn note_device_slots(ctx: &egui::Context, list: DeviceSlots) {
    ctx.data_mut(|d| {
        let lists = d.get_temp_mut_or_default::<Vec<DeviceSlots>>(egui::Id::unique(DEVICE_SLOTS));
        lists.retain(|l| l.pass == list.pass && !(l.track == list.track && l.area == list.area));
        lists.push(list);
    });
}

/// This frame's or the last frame's device list of `track` under `pointer`, if one is.
pub fn device_slots_under(
    ctx: &egui::Context,
    track: suhina_engine::model::TrackId,
    pointer: egui::Pos2,
) -> Option<DeviceSlots> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Vec<DeviceSlots>>(egui::Id::unique(DEVICE_SLOTS)))?
        .into_iter()
        .find(|l| l.track == track && l.pass + 1 >= pass && l.area.contains(pointer))
}

/// Where in `slots` a device let go at `at` (x along a chain, y down a list) goes: the index of
/// the device it lands before, as `device.move` takes it (the first whose middle is past `at`,
/// or after the last).
pub fn device_slot_at(slots: &[(usize, egui::Rect)], at: f32, vertical: bool) -> Option<usize> {
    let last = slots.last()?;
    let middle = |r: &egui::Rect| if vertical { r.center().y } else { r.center().x };
    Some(slots.iter().find(|(_, r)| at < middle(r)).map_or(last.0 + 1, |(i, _)| *i))
}

/// An item in the browser's results, as it is dragged.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowserItem {
    /// The item's key (`docs/spec/browser.md` › Terms).
    pub key: String,
    pub name: String,
    pub kind: ItemKind,
    /// A plug-in rather than a built-in effect or instrument.
    pub plugin: bool,
}

impl BrowserItem {
    pub fn item(&self) -> Option<Item> {
        Item::parse(&self.key)
    }

    /// The file it is, for a file item.
    pub fn path(&self) -> Option<PathBuf> {
        match self.item()? {
            Item::File(path) | Item::Voice(path, _) => Some(path),
            _ => None,
        }
    }
}

/// A file dragged from the system as the browser item it would be, when a track takes it:
/// a sample, a Stems file, a MIDI file or a plug-in's preset file. Projects, themes and folders have drops of their own.
pub fn system_file(path: &Path) -> Option<BrowserItem> {
    // A Faust source is a device, not an audio file: the media kinds do not know it.
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dsp")) {
        let name = path.file_name()?.to_string_lossy().into_owned();
        return Some(BrowserItem {
            key: Item::File(path.to_path_buf()).key(),
            name,
            kind: ItemKind::AudioEffect,
            plugin: false,
        });
    }
    let kind = match suhina_media::info::kind_of(path)? {
        FileKind::Sample | FileKind::Stems => ItemKind::Sample,
        FileKind::Midi => ItemKind::Midi,
        FileKind::PluginPreset => ItemKind::Preset,
        FileKind::Preset | FileKind::Project | FileKind::Effect => return None,
    };
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(BrowserItem { key: Item::File(path.to_path_buf()).key(), name, kind, plugin: false })
}

/// Where a drag from the browser can land, as the view under the pointer says.
#[derive(Debug, Clone, PartialEq)]
pub enum DropTarget {
    /// Replace a sampler source, without creating a clip or a track. `device` is its path on the
    /// track: a Sampler inside a group is named by the path, as the device commands name it.
    Sampler { track: TrackId, device: Vec<usize> },
    /// Fit several samples into an Instrument's model (`instrument.fitFiles`), loading none.
    InstrumentFit { track: TrackId, device: usize },
    /// A drum kit's pad on the track: a sample dropped there fills its Sampler (adding one to
    /// an empty pad). A kit inside a group is filled from the Sampler panel its pad shows.
    Pad { track: TrackId, device: usize, pad: usize },
    /// An arrangement lane, at a beat (already snapped).
    Lane { track: TrackId, beat: f64 },
    /// A clip slot (scene from 0).
    Slot { track: TrackId, scene: usize },
    /// A track as a whole: its header.
    Track(TrackId),
    /// The detail area showing a track's devices: a sample dropped there on a MIDI track with no
    /// devices becomes a Sampler playing it; elsewhere it is a clip.
    Chain(TrackId),
    /// A gap between top-level panels or mixer rows, before the device at this index.
    Insert { track: TrackId, position: usize },
    /// The empty space after the tracks: new tracks, at a beat (Arrangement) or from a scene
    /// (Session).
    NewTracks { beat: Option<f64>, scene: Option<usize> },
}

/// What the views know about a drag in progress, and the target they found under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub struct DropProbe {
    pub pointer: egui::Pos2,
    /// The drag holds samples or MIDI files.
    pub files: bool,
    /// The drag holds devices, presets or plug-ins.
    pub devices: bool,
    /// The drag is a clip carried from a slot or the arrangement: it lands only in a slot or on
    /// a lane (`docs/spec/ui-session-view.md` › Between the views).
    pub clip: bool,
    pub target: Option<DropTarget>,
    /// The target's area, outlined while dragging.
    pub area: Option<egui::Rect>,
    /// The files go onto one track each (Ctrl held, or the setting): the new tracks after the
    /// first are shown too, below the tracks.
    pub separate: bool,
    /// The samples and MIDI files carried, in their order, with their lengths where known: the
    /// Arrangement draws each where it will land, at its length (› [`ghost_layout`]). A MIDI file
    /// of several tracks is one entry per track, as it becomes one clip per track.
    pub dropped: Vec<DroppedFile>,
    /// The tracks a drop turns to the kind of its first file, as they hold no clip
    /// (`suhina_session::takes_any_kind`).
    pub empty_tracks: Vec<TrackId>,
    /// Still hit-test incompatible tracks to explain a refusal, without painting a destination.
    pub refused_tracks: Vec<TrackId>,
}

/// A Stems file creates its own group. It never needs a clip on the target track.
pub fn is_stems(item: &BrowserItem) -> bool {
    item.kind == ItemKind::Sample && item.path().is_some_and(|p| suhina_media::stems::is_stems_path(&p))
}

/// A held clip keeps its track's kind (#945). A mixed selection is refused
/// as a whole if any file would need the occupied track to change kind.
pub fn incompatible_files(kinds: suhina_engine::model::ContentKinds, samples: bool, midi: bool) -> bool {
    (samples && !kinds.audio && kinds.notes) || (midi && !kinds.notes && kinds.audio)
}

/// The kind (`true` audio) a track of kind `audio` has for a drop of `files`: an `empty` one takes
/// the first file's kind, as `clip.addFiles` turns it.
pub fn target_kind(audio: bool, empty: bool, files: &[DroppedFile]) -> bool {
    match files.first() {
        Some(first) if empty => first.audio,
        _ => audio,
    }
}

/// A sample or MIDI file carried onto the Arrangement: its kind, its name and its length in
/// beats as the clip it becomes will have it (`None` until the browser has read the file).
#[derive(Debug, Clone, PartialEq)]
pub struct DroppedFile {
    pub audio: bool,
    pub name: String,
    pub beats: Option<f64>,
}

impl DroppedFile {
    /// The clip length `clip.addFiles` gives the file: a sample over its tempo (the file's own
    /// when known, else the project's), a MIDI file whole bars of its notes.
    pub fn new(
        audio: bool,
        name: String,
        seconds: Option<f64>,
        file_bpm: Option<f64>,
        beats: f64,
        project: (f64, f64),
    ) -> Self {
        let (project_bpm, bar) = project;
        let beats = if audio {
            seconds.map(|s| s * file_bpm.unwrap_or(project_bpm) / 60.0)
        } else {
            (beats > 0.0).then(|| (beats / bar).ceil().max(1.0) * bar)
        };
        Self { audio, name, beats: beats.filter(|b| b.is_finite() && *b > 0.0) }
    }
}

/// Where a carried file lands: `row` 0 is the track it is dropped on, 1 and on the new tracks
/// after it; from `start`, for `length` beats.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostClip {
    pub row: usize,
    pub start: f64,
    pub length: f64,
    pub audio: bool,
    pub name: String,
}

/// The clips a drop of `files` at `start` makes, laid out as `clip.addFiles` lays them out:
/// `target` is the kind of the track dropped on (`Some(true)` audio), `None` for the empty space
/// under the tracks. The files of the track's kind go on it, end to end, or with `separate` the
/// first on it and each of the others on a new track; the rest go on new tracks, one each with
/// `separate`, else one for each kind, end to end. A file whose length is not known yet takes
/// `fallback` beats.
pub fn ghost_layout(
    files: &[DroppedFile],
    target: Option<bool>,
    separate: bool,
    start: f64,
    fallback: f64,
) -> Vec<GhostClip> {
    let (fits, rest): (Vec<&DroppedFile>, Vec<&DroppedFile>) =
        files.iter().partition(|f| target.is_some_and(|audio| audio == f.audio));
    let mut groups: Vec<Vec<&DroppedFile>> = Vec::new();
    let mut on_target: Vec<&DroppedFile> = Vec::new();
    if separate {
        let mut fits = fits.into_iter();
        on_target.extend(fits.next());
        groups.extend(fits.map(|f| vec![f]));
        groups.extend(rest.into_iter().map(|f| vec![f]));
    } else {
        on_target = fits;
        let (audio, midi): (Vec<&DroppedFile>, Vec<&DroppedFile>) = rest.into_iter().partition(|f| f.audio);
        groups.extend([audio, midi].into_iter().filter(|g| !g.is_empty()));
    }
    let lay = |row: usize, list: &[&DroppedFile], out: &mut Vec<GhostClip>| {
        let mut at = start;
        for file in list {
            let length = file.beats.unwrap_or(fallback).max(0.0);
            out.push(GhostClip { row, start: at, length, audio: file.audio, name: file.name.clone() });
            at += length;
        }
    };
    let mut ghosts = Vec::new();
    lay(0, &on_target, &mut ghosts);
    for (i, group) in groups.iter().enumerate() {
        lay(i + 1, group, &mut ghosts);
    }
    ghosts
}

impl DropProbe {
    /// A device carried from a chain or a strip's list onto another track (#688): it lands on a
    /// track as a dropped device does.
    pub fn for_device(pointer: egui::Pos2) -> Self {
        Self {
            pointer,
            files: false,
            devices: true,
            clip: false,
            target: None,
            area: None,
            separate: false,
            dropped: Vec::new(),
            empty_tracks: Vec::new(),
            refused_tracks: Vec::new(),
        }
    }

    pub fn new(pointer: egui::Pos2, items: &[BrowserItem]) -> Self {
        Self {
            pointer,
            files: items.iter().any(|i| i.kind.is_file_clip()),
            devices: items.iter().any(|i| i.kind.is_device()),
            clip: false,
            target: None,
            area: None,
            separate: false,
            dropped: Vec::new(),
            empty_tracks: Vec::new(),
            refused_tracks: Vec::new(),
        }
    }

    /// A probe for a clip carried between the views.
    pub fn for_clip(pointer: egui::Pos2) -> Self {
        Self {
            pointer,
            files: true,
            devices: false,
            clip: true,
            target: None,
            area: None,
            separate: false,
            dropped: Vec::new(),
            empty_tracks: Vec::new(),
            refused_tracks: Vec::new(),
        }
    }

    /// Takes `target` when the pointer is in `area` and nothing took it yet.
    pub fn offer(&mut self, area: egui::Rect, target: DropTarget) -> bool {
        if self.target.is_none() && area.contains(self.pointer) {
            let refused = match &target {
                DropTarget::Track(t) | DropTarget::Lane { track: t, .. } | DropTarget::Slot { track: t, .. } => {
                    self.refused_tracks.contains(t)
                }
                _ => false,
            };
            self.target = Some(target);
            self.area = (!refused).then_some(area);
            return true;
        }
        false
    }
}

/// What the window does for a drop, besides the commands.
#[derive(Debug, Clone, PartialEq)]
pub struct DropPlan {
    /// Commands to run in order; `clip.addFiles` is one of them when files were dropped.
    pub commands: Vec<(&'static str, Value)>,
    /// The samples that will be decoded before the commands run.
    pub samples: Vec<PathBuf>,
    /// What the label beside the pointer says.
    pub label: String,
}

/// What a drop of `files` files on a track says: onto that track, or with `separate` (one track
/// each) the first there and the others on as many new tracks after it.
fn spread(count: &str, files: usize, separate: bool, track: &str) -> String {
    match files {
        2.. if separate => {
            let more = files - 1;
            format!("Add {count}, one track each: {track} and {more} new track{}", if more == 1 { "" } else { "s" })
        }
        _ => format!("Add {count} to {track}"),
    }
}

/// The commands a drop of `items` on `target` runs. `separate` is Ctrl held, already flipped
/// by the setting; `warp` the stretch mode for samples with a tempo; `stack` whether
/// arrangement clips may stack. `None` when nothing can land there.
/// A device path as the device commands take it: a top-level index as a number, a nested one as
/// text such as `"2/1/0"`.
fn device_param(path: &[usize]) -> Value {
    match path {
        [index] => json!(index),
        _ => json!(path.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")),
    }
}

pub fn plan(
    items: &[BrowserItem],
    target: DropTarget,
    separate: bool,
    warp: &str,
    stack: bool,
    track_name: &dyn Fn(TrackId) -> String,
) -> Option<DropPlan> {
    if let DropTarget::InstrumentFit { track, device } = &target {
        let paths: Vec<String> = items
            .iter()
            .filter(|i| i.kind == ItemKind::Sample)
            .filter_map(|i| i.path())
            .map(|p| p.display().to_string())
            .collect();
        if paths.len() < 2 || paths.len() != items.len() {
            return None;
        }
        let label = format!("Fit {} samples into one model", paths.len());
        return Some(DropPlan {
            commands: vec![("instrument.fitFiles", json!({"track": track.0, "device": device, "paths": paths}))],
            samples: Vec::new(),
            label,
        });
    }
    // A drum kit's pad is filled by `app::plan_drop`, which knows whether it holds a Sampler.
    if matches!(&target, DropTarget::Pad { .. }) {
        return None;
    }
    if let DropTarget::Sampler { track, device } = &target {
        let [sample] = items else { return None };
        if sample.kind != ItemKind::Sample {
            return None;
        }
        let path = sample.path()?;
        return Some(DropPlan {
            commands: vec![(
                "device.loadSample",
                json!({"track": track.0, "device": device_param(device), "path": path.display().to_string()}),
            )],
            samples: vec![path],
            label: "Replace sampler source".into(),
        });
    }
    let files: Vec<&BrowserItem> = items.iter().filter(|i| i.kind.is_file_clip()).collect();
    let devices: Vec<&BrowserItem> = items.iter().filter(|i| i.kind.is_device()).collect();
    if files.is_empty() && devices.is_empty() {
        return None;
    }
    let mut commands = Vec::new();
    let mut label = Vec::new();
    let samples: Vec<PathBuf> = files.iter().filter(|i| i.kind == ItemKind::Sample).filter_map(|i| i.path()).collect();
    if !files.is_empty() {
        let paths: Vec<String> = files.iter().filter_map(|i| i.path()).map(|p| p.display().to_string()).collect();
        let mut params = json!({ "paths": paths, "separate": separate, "warp": warp });
        let count = if files.len() == 1 { "a clip".to_string() } else { format!("{} clips", files.len()) };
        match &target {
            DropTarget::Lane { track, beat } => {
                params["track"] = json!(track.0);
                params["start"] = json!(beat);
                params["stack"] = json!(stack);
                label.push(spread(&count, files.len(), separate, &track_name(*track)));
            }
            DropTarget::Slot { track, scene } => {
                params["track"] = json!(track.0);
                params["scene"] = json!(scene);
                label.push(spread(&count, files.len(), separate, &track_name(*track)));
            }
            DropTarget::Track(_)
            | DropTarget::Insert { .. }
            | DropTarget::Chain(_)
            | DropTarget::Sampler { .. }
            | DropTarget::Pad { .. }
            | DropTarget::InstrumentFit { .. } => {
                return None;
            }
            DropTarget::NewTracks { beat, scene } => {
                match (beat, scene) {
                    (_, Some(scene)) => params["scene"] = json!(scene),
                    (beat, None) => params["start"] = json!(beat.unwrap_or(0.0)),
                }
                let kinds =
                    [files.iter().any(|f| f.kind == ItemKind::Sample), files.iter().any(|f| f.kind == ItemKind::Midi)];
                label.push(match (separate && files.len() > 1, kinds) {
                    (true, _) => format!("{} new tracks", files.len()),
                    (false, [true, true]) => "New audio and MIDI tracks".into(),
                    (false, [false, true]) => "New MIDI track".into(),
                    _ => "New audio track".into(),
                });
            }
        }
        commands.push(("clip.addFiles", params));
    }
    for (offset, device) in devices.into_iter().enumerate() {
        let item = device.item()?;
        let mut params = json!({});
        let id: &'static str = match (&item, &target) {
            (Item::Voice(path, voice), _) => {
                params["preset"] = json!(path.display().to_string());
                params["voice"] = json!(voice);
                "device.add"
            }
            (Item::File(path), _) => {
                if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sd")) {
                    params["path"] = json!(path.display().to_string());
                    "device.addSd"
                } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dsp")) {
                    params["path"] = json!(path.display().to_string());
                    "device.addFaust"
                } else {
                    params["preset"] = json!(path.display().to_string());
                    "device.add"
                }
            }
            (Item::Device(id), _) if id.as_str() == "drum-kit" => "device.addDrumKit",
            (Item::Device(id), _) => {
                params["id"] = json!(id);
                "device.add"
            }
            (Item::Plugin(spec), _) => {
                params["plugin"] = json!(spec);
                "device.addPlugin"
            }
            (Item::Stock(key), _) => {
                params["stock"] = json!(key);
                "device.add"
            }
        };
        match &target {
            DropTarget::Lane { track, .. }
            | DropTarget::Slot { track, .. }
            | DropTarget::Track(track)
            | DropTarget::Insert { track, .. }
            | DropTarget::Chain(track)
            | DropTarget::Sampler { track, .. }
            | DropTarget::Pad { track, .. }
            | DropTarget::InstrumentFit { track, .. } => {
                params["track"] = json!(track.0);
                if let DropTarget::Insert { position, .. } = &target {
                    params["position"] = json!(position + offset);
                }
                commands.push((id, params));
                label.push(format!("Add {} to {}", device.name, track_name(*track)));
            }
            DropTarget::NewTracks { .. } => {
                // A new track with the kit: `track.add` makes the MIDI track and its default
                // kit when `device` names `drum-kit`.
                if id == "device.addDrumKit" {
                    commands.push(("track.add", json!({ "device": "drum-kit" })));
                    label.push("New MIDI track with Drum Kit".into());
                    continue;
                }
                // A new track with the device: `track.add` takes the same names.
                let mut add = json!({});
                if let Some(path) = params.get("path") {
                    if id == "device.addFaust" {
                        add["faust"] = path.clone();
                    } else {
                        add["sd"] = path.clone();
                    }
                } else if let Some(preset) = params.get("preset") {
                    add["preset"] = preset.clone();
                    if let Some(voice) = params.get("voice") {
                        add["voice"] = voice.clone();
                    }
                } else if let Some(stock) = params.get("stock") {
                    add["stock"] = stock.clone();
                } else if let Some(id) = params.get("id").or_else(|| params.get("plugin")) {
                    add["device"] = id.clone();
                }
                commands.push(("track.add", add));
                // A `.dsp`'s role decides whether `track.add` makes an audio or a MIDI track,
                // so its preview names no kind.
                if id == "device.addFaust" {
                    label.push(format!("New track with {}", device.name));
                } else {
                    let kind =
                        if matches!(device.kind, ItemKind::Effect | ItemKind::AudioEffect) { "audio" } else { "MIDI" };
                    label.push(format!("New {kind} track with {}", device.name));
                }
            }
        }
    }
    Some(DropPlan { commands, samples, label: label.join(", ") })
}

#[cfg(test)]
#[path = "drop_tests.rs"]
mod tests;
