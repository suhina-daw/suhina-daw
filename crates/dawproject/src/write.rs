// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes the model as a DAWproject package: `project.xml`, `metadata.xml`, embedded audio and
//! plug-in state. See `docs/spec/dawproject-model-mapping.md` for the mapping and what is left
//! out.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use suhina_model::{
    AudioRegion, AutomationLane, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, Device, DeviceKind,
    LaneData, Note, Project, StretchMode, Track, TrackId, Transport,
};

use crate::DawProjectError;
use crate::state::{state_extension, vst3_join};

/// A larger container than this is not written.
const MAX_WRITTEN: u64 = 8 * 1024 * 1024 * 1024;
/// The most notes one unrolled content may hold; a longer loop keeps its loop points instead.
const MAX_UNROLLED_NOTES: usize = 1_000_000;

/// What a written package holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    /// Write the launcher's scenes beside the arrangement. Hosts with a session view use them;
    /// a host without one, such as Cubase, reads the arrangement and is confused by scenes.
    pub scenes: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self { scenes: true }
    }
}

/// Writes `project` as a DAWproject file at `path` and returns what was left out. Audio paths are
/// resolved against `audio_base` first, as the session's project folder; a file that cannot be
/// found is written as an external reference.
pub fn write_file(path: &Path, project: &Project, audio_base: Option<&Path>) -> Result<Vec<String>, DawProjectError> {
    write_file_with(path, project, audio_base, WriteOptions::default())
}

/// [`write_file`] with the parts the caller chooses.
pub fn write_file_with(
    path: &Path,
    project: &Project,
    audio_base: Option<&Path>,
    options: WriteOptions,
) -> Result<Vec<String>, DawProjectError> {
    let base = audio_base.map(Path::to_path_buf).unwrap_or_default();
    let mut writer = Writer::new(project, base, path, options);
    let xml = writer.project();
    let warnings = std::mem::take(&mut writer.warnings);
    writer.finish(path, &xml)?;
    Ok(warnings)
}

/// The package being built.
struct Writer<'a> {
    project: &'a Project,
    audio_base: PathBuf,
    out_folder: PathBuf,
    /// Whether the launcher's scenes are written beside the arrangement.
    scenes: bool,
    xml: Xml,
    warnings: Vec<String>,
    /// Embedded audio as `(path inside the package, file on disk)`.
    audio: Vec<(String, PathBuf)>,
    audio_seen: HashMap<PathBuf, String>,
    /// Embedded plug-in state.
    states: Vec<(String, Vec<u8>)>,
    next_audio: u32,
    next_state: u32,
    next_id: u32,
    track_ids: HashMap<TrackId, String>,
    channel_ids: HashMap<ChannelId, String>,
    content_ids: HashMap<ContentId, String>,
    written_contents: HashSet<ContentId>,
    /// The parameter element ids, for automation.
    mixer_ids: HashMap<(ChannelId, &'static str), String>,
    device_ids: HashMap<(ChannelId, usize, String), String>,
    device_units: HashMap<(ChannelId, usize), &'static str>,
    tempo_id: String,
    signature_id: String,
}

impl<'a> Writer<'a> {
    fn new(project: &'a Project, audio_base: PathBuf, path: &Path, options: WriteOptions) -> Self {
        let out_folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut writer = Self {
            project,
            audio_base,
            out_folder,
            scenes: options.scenes,
            xml: Xml::default(),
            warnings: Vec::new(),
            audio: Vec::new(),
            audio_seen: HashMap::new(),
            states: Vec::new(),
            next_audio: 0,
            next_state: 0,
            next_id: 0,
            track_ids: HashMap::new(),
            channel_ids: HashMap::new(),
            content_ids: HashMap::new(),
            written_contents: HashSet::new(),
            mixer_ids: HashMap::new(),
            device_ids: HashMap::new(),
            device_units: HashMap::new(),
            tempo_id: String::new(),
            signature_id: String::new(),
        };
        writer.tempo_id = writer.id();
        writer.signature_id = writer.id();
        for track in &project.tracks {
            let id = writer.id();
            writer.track_ids.insert(track.id, id);
        }
        for channel in &project.channels {
            let id = writer.id();
            writer.channel_ids.insert(channel.id, id);
        }
        // Every content a clip plays gets its id up front, so a clip written earlier can be
        // referenced by one written later.
        let mut seen = HashSet::new();
        for clip in project.all_clips() {
            if seen.insert(clip.content) && project.contents.iter().any(|c| c.id == clip.content) {
                let id = writer.id();
                writer.content_ids.insert(clip.content, id);
            }
        }
        writer
    }

    fn id(&mut self) -> String {
        let id = format!("id{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    fn project(&mut self) -> String {
        let project = self.project;
        self.xml.declaration();
        self.xml.open("Project", &[("version", "1.0")]);
        self.xml.empty("Application", &[("name", "Suhina"), ("version", env!("CARGO_PKG_VERSION"))]);
        self.transport(&project.transport);
        self.structure();
        self.arrangement();
        if self.scenes {
            self.scenes();
        }
        self.xml.close("Project");
        std::mem::take(&mut self.xml.out)
    }

    fn transport(&mut self, transport: &Transport) {
        self.xml.open("Transport", &[]);
        self.xml.empty(
            "Tempo",
            &[
                ("max", "999"),
                ("min", "1"),
                ("unit", "bpm"),
                ("value", &num(transport.tempo_bpm)),
                ("id", &self.tempo_id.clone()),
                ("name", "Tempo"),
            ],
        );
        self.xml.empty(
            "TimeSignature",
            &[
                ("denominator", &transport.time_signature.denominator.to_string()),
                ("numerator", &transport.time_signature.numerator.to_string()),
                ("id", &self.signature_id.clone()),
                ("name", "Time Signature"),
            ],
        );
        self.xml.close("Transport");
    }

    fn structure(&mut self) {
        let project = self.project;
        self.xml.open("Structure", &[]);
        let mut children: HashMap<Option<TrackId>, Vec<&Track>> = HashMap::new();
        for track in &project.tracks {
            children.entry(track.parent).or_default().push(track);
        }
        let mut roots: Vec<&Track> =
            std::iter::once(None).flat_map(|parent| children.get(&parent).cloned().unwrap_or_default()).collect();
        // Tracks whose parent is not in the project are written at the top level too.
        let known: HashSet<TrackId> = project.tracks.iter().map(|t| t.id).collect();
        for track in &project.tracks {
            if track.parent.is_some_and(|p| !known.contains(&p)) && !roots.iter().any(|r| r.id == track.id) {
                roots.push(track);
            }
        }
        let mut written = HashSet::new();
        for track in roots {
            self.track(track, &children, &mut written, 0);
        }
        // The master channel is not a track of its own, unless a track plays through it.
        let master = project.channels.iter().find(|c| c.role == ChannelRole::Master);
        if let Some(master) = master
            && !project.tracks.iter().any(|t| t.channel == Some(master.id))
        {
            let track_id = self.fresh_track_id();
            self.xml.open(
                "Track",
                &[
                    ("contentType", "audio notes"),
                    ("loaded", "true"),
                    ("id", &track_id),
                    ("name", &master.name.clone()),
                ],
            );
            self.channel(master);
            self.xml.close("Track");
        }
        // A channel on no track at all still needs its element.
        for channel in &project.channels {
            let on_track =
                channel.role == ChannelRole::Master || project.tracks.iter().any(|t| t.channel == Some(channel.id));
            if !on_track {
                self.channel(channel);
            }
        }
        self.xml.close("Structure");
    }

    fn fresh_track_id(&mut self) -> String {
        self.id()
    }

    fn track(
        &mut self,
        track: &Track,
        children: &HashMap<Option<TrackId>, Vec<&Track>>,
        written: &mut HashSet<TrackId>,
        depth: usize,
    ) {
        if !written.insert(track.id) || depth > 64 {
            return;
        }
        let id = self.track_ids.get(&track.id).cloned().unwrap_or_default();
        let mut content = Vec::new();
        if track.content.notes {
            content.push("notes");
        }
        if track.content.audio {
            content.push("audio");
        }
        if children.get(&Some(track.id)).is_some_and(|c| !c.is_empty()) {
            content.push("tracks");
        }
        let content = content.join(" ");
        let color = track.color.map(color);
        let mut attrs = vec![("contentType", content.as_str()), ("loaded", "true"), ("id", id.as_str())];
        if color.is_some() {
            attrs.push(("color", color.as_deref().unwrap_or_default()));
        }
        if !track.name.is_empty() {
            attrs.push(("name", track.name.as_str()));
        }
        self.xml.open("Track", &attrs);
        if let Some(channel) = track.channel.and_then(|c| self.project.channel(c)) {
            self.channel(channel);
        }
        let nested: Vec<&Track> = children.get(&Some(track.id)).cloned().unwrap_or_default();
        for child in nested {
            self.track(child, children, written, depth + 1);
        }
        self.xml.close("Track");
    }

    fn channel(&mut self, channel: &Channel) {
        let project = self.project;
        let id = self.channel_ids.get(&channel.id).cloned().unwrap_or_default();
        let destination = channel.output.and_then(|o| self.channel_ids.get(&o).cloned()).or_else(|| {
            project
                .channels
                .iter()
                .find(|c| c.role == ChannelRole::Master)
                .and_then(|c| self.channel_ids.get(&c.id).cloned())
        });
        let role = match channel.role {
            ChannelRole::Regular => "regular",
            ChannelRole::Master => "master",
            ChannelRole::Effect => "effect",
            ChannelRole::Submix => "submix",
        };
        let mut attrs = vec![
            ("audioChannels", "2"),
            ("role", role),
            ("solo", if channel.solo { "true" } else { "false" }),
            ("id", id.as_str()),
        ];
        if let Some(destination) = destination.as_deref()
            && channel.role != ChannelRole::Master
        {
            attrs.push(("destination", destination));
        }
        self.xml.open("Channel", &attrs);

        if !channel.devices.is_empty() {
            self.xml.open("Devices", &[]);
            for (index, device) in channel.devices.iter().enumerate() {
                self.device(channel.id, index, device);
            }
            self.xml.close("Devices");
        }
        let mute_id = self.param_id(channel.id, "mute");
        self.xml.empty("Mute", &[("value", if channel.mute { "true" } else { "false" }), ("id", &mute_id)]);
        let pan_id = self.param_id(channel.id, "pan");
        self.xml.empty(
            "Pan",
            &[
                ("max", "1"),
                ("min", "0"),
                ("unit", "normalized"),
                ("value", &num((channel.pan + 1.0) / 2.0)),
                ("id", &pan_id),
                ("name", "Pan"),
            ],
        );
        if !channel.sends.is_empty() {
            self.xml.open("Sends", &[]);
            for send in &channel.sends {
                let Some(destination) = self.channel_ids.get(&send.target).cloned() else {
                    self.warn(format!("channel {}: a send to a channel that is not written skipped", channel.name));
                    continue;
                };
                self.xml.open(
                    "Send",
                    &[("destination", &destination), ("type", if send.pre_fader { "pre" } else { "post" })],
                );
                self.xml.open("Volume", &[("unit", "linear"), ("value", &num(send.level)), ("name", "Volume")]);
                self.xml.close("Volume");
                self.xml.close("Send");
            }
            self.xml.close("Sends");
        }
        let volume_id = self.param_id(channel.id, "volume");
        self.xml.empty(
            "Volume",
            &[
                ("max", "4"),
                ("min", "0"),
                ("unit", "linear"),
                ("value", &num(channel.volume)),
                ("id", &volume_id),
                ("name", "Volume"),
            ],
        );
        self.xml.close("Channel");
    }

    fn param_id(&mut self, channel: ChannelId, param: &'static str) -> String {
        if let Some(id) = self.mixer_ids.get(&(channel, param)) {
            return id.clone();
        }
        let id = self.id();
        self.mixer_ids.insert((channel, param), id.clone());
        id
    }

    fn device(&mut self, channel: ChannelId, index: usize, device: &Device) {
        let tag = match &device.kind {
            DeviceKind::Vst2 { .. } => "Vst2Plugin",
            DeviceKind::Vst3 { .. } => "Vst3Plugin",
            DeviceKind::Clap { .. } => "ClapPlugin",
            DeviceKind::Foreign { .. } => {
                self.warn(format!("device {}: a placeholder has no DAWproject element; left out", device.name));
                return;
            }
            DeviceKind::Builtin(_) | DeviceKind::Sd | DeviceKind::Group(_) => {
                self.warn(format!(
                    "device {}: Suhina's own devices and groups have no DAWproject element; left out",
                    device.name
                ));
                return;
            }
        };
        let id = self.id();
        let plugin_id = match &device.kind {
            DeviceKind::Vst2 { id } => id.to_string(),
            DeviceKind::Vst3 { id } => vst3_uuid(id),
            DeviceKind::Clap { id } => id.clone(),
            _ => String::new(),
        };
        let role = if device.instrument { "instrument" } else { "audioFX" };
        let plugin_name = device.plugin_name().to_string();
        let mut attrs = vec![
            ("deviceID", plugin_id.as_str()),
            ("deviceName", plugin_name.as_str()),
            ("deviceRole", role),
            ("loaded", "true"),
            ("id", id.as_str()),
        ];
        if !device.name.is_empty() {
            attrs.push(("name", device.name.as_str()));
        }
        self.xml.open(tag, &attrs);

        let unit = match &device.kind {
            DeviceKind::Clap { .. } => "linear",
            _ => "normalized",
        };
        self.device_units.insert((channel, index), unit);
        let mut params: Vec<(String, f64)> =
            device.params.iter().filter_map(|p| p.id.parse::<u32>().ok().map(|_| (p.id.clone(), p.value))).collect();
        for lane in &device.automation {
            if lane.param.parse::<u32>().is_ok() && !params.iter().any(|(id, _)| *id == lane.param) {
                params.push((lane.param.clone(), 0.0));
            }
        }
        if !params.is_empty() {
            self.xml.open("Parameters", &[]);
            for (parameter, value) in params {
                let parameter_id = parameter.clone();
                let xml_id = self.id();
                self.device_ids.insert((channel, index, parameter_id.clone()), xml_id.clone());
                self.xml.empty(
                    "RealParameter",
                    &[
                        ("parameterID", &parameter_id),
                        ("value", &num(value)),
                        ("unit", unit),
                        ("id", &xml_id),
                        ("name", &parameter_id),
                    ],
                );
            }
            self.xml.close("Parameters");
        }
        self.xml.empty("Enabled", &[("value", if device.enabled { "true" } else { "false" })]);
        if let Some(state) = &device.state {
            let bytes = match &device.kind {
                DeviceKind::Vst3 { id } => {
                    // The DAWproject reader keeps the controller as `vst3-controller`; a
                    // project's own extension and the session call it `Vst3ControllerState`.
                    let controller = device
                        .extensions
                        .0
                        .iter()
                        .find(|e| matches!(e.key.as_str(), "vst3-controller" | "Vst3ControllerState"))
                        .map(|e| e.data.as_slice());
                    match vst3_join(id, state, controller) {
                        Some(bytes) => bytes,
                        None => {
                            self.warn(format!(
                                "device {}: VST3 class id is not 32 hex digits; state left out",
                                device.name
                            ));
                            self.xml.close(tag);
                            return;
                        }
                    }
                }
                _ => state.to_vec(),
            };
            self.next_state = self.next_state.saturating_add(1);
            let path = format!("state/{}.{}", self.next_state, state_extension(&device.kind));
            self.states.push((path.clone(), bytes));
            self.xml.empty("State", &[("path", &path)]);
        }
        self.xml.close(tag);
    }

    fn arrangement(&mut self) {
        let project = self.project;
        let arrangement_id = self.id();
        self.xml.open("Arrangement", &[("id", &arrangement_id)]);
        let lanes_id = self.id();
        self.xml.open("Lanes", &[("timeUnit", "beats"), ("id", &lanes_id)]);
        let mut track_channels: Vec<(TrackId, ChannelId)> = Vec::new();
        for lane in &project.arrangement.lanes {
            if lane.clips.is_empty() {
                continue;
            }
            let lane_id = self.id();
            let track = lane.track.and_then(|t| self.track_ids.get(&t).cloned());
            match track.as_deref() {
                Some(track) => self.xml.open("Lanes", &[("track", track), ("id", &lane_id)]),
                None => self.xml.open("Lanes", &[("id", &lane_id)]),
            }
            let clips_id = self.id();
            self.xml.open("Clips", &[("timeUnit", "beats"), ("id", &clips_id)]);
            for clip in &lane.clips {
                self.clip(clip);
            }
            self.xml.close("Clips");
            self.xml.close("Lanes");
            if let Some(track) = lane.track
                && let Some(channel) = project.track(track).and_then(|t| t.channel)
                && !track_channels.contains(&(track, channel))
            {
                track_channels.push((track, channel));
            }
        }
        // Automation of tracks that have no arrangement lane of their own, then the channels
        // without a track (the master, and bare channels).
        let mut done: HashSet<ChannelId> = HashSet::new();
        for (track, channel) in track_channels {
            if let Some(xml_track) = self.track_ids.get(&track).cloned()
                && let Some(channel_ref) = project.channel(channel)
            {
                self.automation(Some(&xml_track), channel_ref);
                done.insert(channel);
            }
        }
        for channel in &project.channels {
            if !done.contains(&channel.id) && has_automation(channel) {
                self.automation(None, channel);
            }
        }
        self.xml.close("Lanes");

        if !project.arrangement.markers.is_empty() {
            self.xml.open("Markers", &[("timeUnit", "beats")]);
            for marker in project.arrangement.markers.iter() {
                self.xml.empty("Marker", &[("time", &num(marker.beat)), ("name", &marker.name)]);
            }
            self.xml.close("Markers");
        }
        if !project.transport.tempo_changes.is_empty() {
            self.xml.open("TempoAutomation", &[("timeUnit", "beats")]);
            self.xml.empty("Target", &[("parameter", &self.tempo_id.clone())]);
            self.tempo_points(&project.transport);
            self.xml.close("TempoAutomation");
        }
        if !project.transport.time_signature_changes.is_empty() {
            self.xml.open("TimeSignatureAutomation", &[("timeUnit", "beats")]);
            self.xml.empty("Target", &[("parameter", &self.signature_id.clone())]);
            let meter = project.transport.meter();
            for change in &project.transport.time_signature_changes {
                self.xml.empty(
                    "TimeSignaturePoint",
                    &[
                        ("time", &num(meter.bar_start(change.bar))),
                        ("numerator", &change.time_signature.numerator.to_string()),
                        ("denominator", &change.time_signature.denominator.to_string()),
                    ],
                );
            }
            self.xml.close("TimeSignatureAutomation");
        }
        self.xml.close("Arrangement");
    }

    fn tempo_points(&mut self, transport: &Transport) {
        let changes = &transport.tempo_changes;
        let interpolation = |ramp: bool| if ramp { "linear" } else { "hold" };
        self.xml.empty(
            "RealPoint",
            &[
                ("time", "0"),
                ("value", &num(transport.tempo_bpm)),
                ("interpolation", interpolation(changes.first().is_some_and(|c| c.ramp))),
            ],
        );
        for (index, change) in changes.iter().enumerate() {
            let next_ramps = changes.get(index + 1).is_some_and(|next| next.ramp);
            self.xml.empty(
                "RealPoint",
                &[
                    ("time", &num(change.beat)),
                    ("value", &num(change.bpm)),
                    ("interpolation", if next_ramps { "linear" } else { "hold" }),
                ],
            );
        }
    }

    fn automation(&mut self, track: Option<&str>, channel: &Channel) {
        let mut blocks: Vec<(String, &'static str, &'static str, &AutomationLane)> = Vec::new();
        for lane in &channel.automation {
            let param = param_name(&lane.param);
            let Some(id) = self.mixer_ids.get(&(channel.id, param)).cloned() else { continue };
            let unit = if param == "volume" { "linear" } else { "normalized" };
            blocks.push((id, param, unit, lane));
        }
        for (index, device) in channel.devices.iter().enumerate() {
            let unit = self.device_units.get(&(channel.id, index)).copied().unwrap_or("normalized");
            for lane in &device.automation {
                let Some(id) = self.device_ids.get(&(channel.id, index, lane.param.clone())).cloned() else { continue };
                blocks.push((id, "device", unit, lane));
            }
        }
        if blocks.is_empty() {
            return;
        }
        match track {
            Some(track) => self.xml.open("Lanes", &[("track", track)]),
            None => self.xml.open("Lanes", &[]),
        }
        for (target, kind, unit, lane) in blocks {
            if lane.points.iter().any(|p| !p.curve.is_straight()) {
                self.warn("an automation curve is bent; DAWproject writes it straight".to_string());
            }
            self.xml.open("Points", &[("timeUnit", "beats"), ("unit", unit)]);
            self.xml.empty("Target", &[("parameter", &target)]);
            if kind == "mute" {
                for point in lane.points.iter() {
                    self.xml.empty(
                        "BoolPoint",
                        &[("time", &num(point.beat)), ("value", if point.value >= 0.5 { "true" } else { "false" })],
                    );
                }
            } else {
                for point in lane.points.iter() {
                    let value = if kind == "pan" { (point.value + 1.0) / 2.0 } else { point.value };
                    self.xml.empty(
                        "RealPoint",
                        &[("time", &num(point.beat)), ("value", &num(value)), ("interpolation", "linear")],
                    );
                }
            }
            self.xml.close("Points");
        }
        self.xml.close("Lanes");
    }

    fn scenes(&mut self) {
        let project = self.project;
        if project.launcher.scenes.is_empty() && project.launcher.columns.is_empty() {
            return;
        }
        self.xml.open("Scenes", &[]);
        for (index, scene) in project.launcher.scenes.iter().enumerate() {
            let id = self.scene_id(index);
            let mut attrs = vec![("id", id.as_str())];
            if !scene.name.is_empty() {
                attrs.push(("name", scene.name.as_str()));
            }
            self.xml.open("Scene", &attrs);
            self.xml.open("Lanes", &[]);
            for column in &project.launcher.columns {
                let Some(slot) = column.slots.get(index) else { continue };
                let Some(track) = self.track_ids.get(&column.track).cloned() else { continue };
                if slot.clip.is_none() && !slot.has_stop {
                    continue;
                }
                self.xml
                    .open("ClipSlot", &[("track", &track), ("hasStop", if slot.has_stop { "true" } else { "false" })]);
                if let Some(clip) = &slot.clip {
                    self.clip(clip);
                }
                self.xml.close("ClipSlot");
            }
            self.xml.close("Lanes");
            self.xml.close("Scene");
        }
        self.xml.close("Scenes");
    }

    fn scene_id(&mut self, index: usize) -> String {
        let _ = index;
        self.id()
    }

    fn clip(&mut self, clip: &Clip) {
        let project = self.project;
        let Some(content) = project.content(clip.content) else {
            self.warn(format!("a clip plays content {} that does not exist; skipped", clip.content.0));
            return;
        };
        // Cubase imports only a MIDI clip's content window and does not repeat loop points, so
        // a looped notes clip is written unrolled into one pass on the clip's own timeline.
        let unroll = can_unroll(content, clip);
        let first = !self.written_contents.contains(&clip.content);
        let reference = if unroll { None } else { self.content_ids.get(&clip.content).cloned() };
        let mut attrs = vec![("time", num(clip.start)), ("duration", num(clip.length))];
        // Written even at zero: Cubase reads the clip's content window from this.
        attrs.push(("playStart", num(if unroll { 0.0 } else { clip.offset })));
        attrs.push(("enable", if clip.enabled { "true".to_string() } else { "false".to_string() }));
        if let Some(loop_range) = clip.loop_range
            && !unroll
        {
            attrs.push(("loopStart", num(loop_range.start)));
            attrs.push(("loopEnd", num(loop_range.end)));
        }
        attrs.push(("contentTimeUnit", "beats".to_string()));
        attrs.push(("fadeTimeUnit", "beats".to_string()));
        attrs.push(("fadeInTime", num(clip.fade_in)));
        attrs.push(("fadeOutTime", num(clip.fade_out)));
        if !content.name.is_empty() {
            attrs.push(("name", content.name.clone()));
        }
        if let Some(color) = clip.color {
            attrs.push(("color", color_string(color)));
        }
        if !unroll
            && !first
            && let Some(reference) = reference.as_deref()
        {
            attrs.push(("reference", reference.to_string()));
        }
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.xml.open("Clip", &attrs);
        if unroll {
            self.content_element(content, clip, None);
        } else if first {
            self.written_contents.insert(clip.content);
            self.content_element(content, clip, reference.as_deref());
        }
        self.xml.close("Clip");
    }

    fn content_element(&mut self, content: &ClipContent, clip: &Clip, id: Option<&str>) {
        if content.extensions.0.iter().any(|e| e.format == "dawproject" && e.key == "note-expression") {
            self.warn(format!("clip {:?}: note expressions are kept in the project but not written yet", content.name));
        }
        let lanes: &[suhina_model::ContentLane] = content.lanes.as_slice();
        let shared = lanes.len() > 1 || lanes.iter().any(|l| l.target.is_some());
        if shared {
            match id {
                Some(id) => self.xml.open("Lanes", &[("timeUnit", "beats"), ("id", id)]),
                None => self.xml.open("Lanes", &[("timeUnit", "beats")]),
            }
            for lane in lanes {
                let track = lane.target.and_then(|t| self.track_ids.get(&t).cloned());
                self.lane(content, clip, lane, track.as_deref(), None);
            }
            self.xml.close("Lanes");
        } else if let Some(lane) = lanes.first() {
            self.lane(content, clip, lane, None, id);
        }
    }

    fn lane(
        &mut self,
        content: &ClipContent,
        clip: &Clip,
        lane: &suhina_model::ContentLane,
        track: Option<&str>,
        id: Option<&str>,
    ) {
        let mut attrs: Vec<(&str, &str)> = vec![("timeUnit", "beats")];
        if let Some(track) = track {
            attrs.push(("track", track));
        }
        if let Some(id) = id {
            attrs.push(("id", id));
        }
        match &lane.data {
            LaneData::Notes(notes) => {
                // The loop is unrolled for a host that does not repeat MIDI loop points; the
                // written notes already cover the clip's whole length.
                let played = can_unroll(content, clip).then(|| unrolled_notes(notes, clip));
                let notes: &[Note] = played.as_deref().unwrap_or(notes);
                self.xml.open("Notes", &attrs);
                for note in notes {
                    self.xml.empty(
                        "Note",
                        &[
                            ("time", &num(note.time)),
                            ("duration", &num(note.duration)),
                            ("channel", &note.channel.to_string()),
                            ("key", &note.key.to_string()),
                            ("vel", &num(f64::from(note.velocity))),
                            ("rel", &num(f64::from(note.release_velocity))),
                        ],
                    );
                }
                self.xml.close("Notes");
            }
            LaneData::Audio(region) => {
                let mut warps = attrs;
                warps.push(("contentTimeUnit", "seconds"));
                self.xml.open("Warps", &warps);
                self.audio(region, clip, content.length);
                self.xml.close("Warps");
            }
        }
    }

    fn audio(&mut self, region: &AudioRegion, clip: &Clip, content_length: f64) {
        let (path, embedded) = self.audio_file(region);
        let duration = region.duration_seconds.unwrap_or_else(|| {
            let bpm = self.project.transport.tempo_map(1.0).bpm_at(clip.start);
            content_length * 60.0 / bpm
        });
        let rate = region.sample_rate.unwrap_or(48_000);
        let channels = region.channels.unwrap_or(2);
        let algorithm = match clip.audio.stretch {
            StretchMode::Repitch => "repitch",
            StretchMode::Rhythmic => "rhythmic",
            StretchMode::Tonal => "tonal",
            StretchMode::Texture => "texture",
            StretchMode::Smooth => "stretch",
            StretchMode::HighQuality => "highquality",
        };
        self.xml.open(
            "Audio",
            &[
                ("duration", &num(duration)),
                ("channels", &channels.to_string()),
                ("sampleRate", &rate.to_string()),
                ("algorithm", algorithm),
            ],
        );
        if embedded {
            self.xml.empty("File", &[("path", &path)]);
        } else {
            self.xml.empty("File", &[("path", &path), ("external", "true")]);
        }
        self.xml.close("Audio");
        let markers = &clip.audio.warp_markers;
        if markers.is_empty() {
            self.xml.empty("Warp", &[("time", "0"), ("contentTime", "0")]);
            self.xml.empty("Warp", &[("time", &num(content_length)), ("contentTime", &num(duration))]);
        } else {
            for marker in markers {
                self.xml.empty("Warp", &[("time", &num(marker.time)), ("contentTime", &num(marker.audio_time))]);
            }
        }
        if !clip.audio.warped {
            // DAWproject maps audio onto the timeline through its warps; a clip Suhina plays
            // unwarped is written with the proportion the tempo gives it.
            let _ = clip;
        }
    }

    /// The path written for an audio region, embedding the file when it can be found.
    fn audio_file(&mut self, region: &AudioRegion) -> (String, bool) {
        let Some(found) = self.find_audio(region) else {
            let path = region.absolute_file.clone().unwrap_or_else(|| region.file.clone());
            self.warn(format!("audio file {:?} was not found; written as an external reference", region.file));
            return (path, false);
        };
        if let Some(path) = self.audio_seen.get(&found) {
            return (path.clone(), true);
        }
        self.next_audio = self.next_audio.saturating_add(1);
        let name = found
            .file_name()
            .map(|n| {
                n.to_string_lossy()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
                    .collect::<String>()
            })
            .filter(|n: &String| !n.is_empty())
            .unwrap_or_else(|| "audio".into());
        let path = format!("audio/{}-{name}", self.next_audio);
        self.audio.push((path.clone(), found.clone()));
        self.audio_seen.insert(found, path.clone());
        (path, true)
    }

    fn find_audio(&self, region: &AudioRegion) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(absolute) = &region.absolute_file {
            candidates.push(PathBuf::from(absolute));
        }
        let file = Path::new(&region.file);
        if file.is_absolute() {
            candidates.push(file.to_path_buf());
        }
        if !self.audio_base.as_os_str().is_empty() {
            candidates.push(self.audio_base.join(file));
        }
        if !self.out_folder.as_os_str().is_empty() {
            candidates.push(self.out_folder.join(file));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    fn finish(&mut self, path: &Path, xml: &str) -> Result<(), DawProjectError> {
        // The same file-beside-then-rename the rest of Suhina saves with: a failed write leaves
        // the old file whole and nothing beside it (`suhina_fs`).
        let partial = suhina_fs::beside(path);
        let written =
            self.package(&partial, xml).and_then(|()| std::fs::rename(&partial, path).map_err(DawProjectError::Io));
        written.inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
    }

    fn package(&mut self, partial: &Path, xml: &str) -> Result<(), DawProjectError> {
        {
            let file = std::fs::File::create(partial)?;
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o644);
            zip.start_file("project.xml", options).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            zip.write_all(xml.as_bytes()).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            let metadata = self
                .project
                .extensions
                .0
                .iter()
                .find(|e| e.format == "dawproject" && e.key == "metadata.xml")
                .map(|e| e.data.as_slice())
                .unwrap_or(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<MetaData/>\n");
            zip.start_file("metadata.xml", options).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            zip.write_all(metadata).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            for (name, bytes) in std::mem::take(&mut self.states) {
                zip.start_file(&name, options).map_err(|e| DawProjectError::Zip(e.to_string()))?;
                zip.write_all(&bytes).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            }
            let mut total = 0u64;
            for (name, file) in std::mem::take(&mut self.audio) {
                let size = std::fs::metadata(&file)?.len();
                total = total.saturating_add(size);
                if total > MAX_WRITTEN {
                    return Err(DawProjectError::TooLarge);
                }
                zip.start_file(&name, options).map_err(|e| DawProjectError::Zip(e.to_string()))?;
                let mut source = std::fs::File::open(&file)?;
                std::io::copy(&mut source, &mut zip).map_err(|e| DawProjectError::Zip(e.to_string()))?;
            }
            zip.finish().map_err(|e| DawProjectError::Zip(e.to_string()))?;
        }
        Ok(())
    }
}

fn has_automation(channel: &Channel) -> bool {
    !channel.automation.is_empty() || channel.devices.iter().any(|d| !d.automation.is_empty())
}

fn param_name(param: &str) -> &'static str {
    match param {
        "volume" => "volume",
        "pan" => "pan",
        _ => "mute",
    }
}

fn color(rgb: suhina_model::Rgb) -> String {
    color_string(rgb)
}

fn color_string(rgb: suhina_model::Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// A number as DAWproject writes it: the shortest decimal that reads back exactly.
fn num(value: f64) -> String {
    if value.is_nan() { "0".into() } else { format!("{value}") }
}

/// A VST3 class id from the model's 32 hex digits, as the canonical 8-4-4-4-12 UUID.
/// Whether a looped notes clip can be written as one unrolled pass. Only a loop that starts
/// where the clip starts is unrolled; a clip that starts inside its loop keeps the loop points.
fn can_unroll(content: &ClipContent, clip: &Clip) -> bool {
    let Some(range) = clip.loop_range else { return false };
    let loop_len = range.end - range.start;
    if !(loop_len.is_finite() && loop_len > 0.0)
        || clip.offset != range.start
        || !(clip.length.is_finite() && clip.length > 0.0)
    {
        return false;
    }
    if !content.lanes.iter().all(|lane| matches!(lane.data, LaneData::Notes(_))) {
        return false;
    }
    let notes: usize = content
        .lanes
        .iter()
        .map(|lane| match &lane.data {
            LaneData::Notes(notes) => notes.len(),
            LaneData::Audio(_) => 0,
        })
        .sum();
    let repeats = (clip.length / loop_len).ceil();
    repeats.is_finite() && repeats > 0.0 && (repeats as usize).saturating_mul(notes) <= MAX_UNROLLED_NOTES
}

/// `notes` repeated across `clip`'s length, starting at 0, with no loop points needed. Only
/// called for a clip [`can_unroll`] accepts.
fn unrolled_notes(notes: &[Note], clip: &Clip) -> Vec<Note> {
    let Some(range) = clip.loop_range else { return Vec::new() };
    let loop_len = range.end - range.start;
    if !(loop_len.is_finite() && loop_len > 0.0) || !(clip.length.is_finite() && clip.length > 0.0) {
        return Vec::new();
    }
    let in_loop: Vec<&Note> = notes.iter().filter(|note| note.time >= range.start && note.time < range.end).collect();
    if in_loop.is_empty() {
        return Vec::new();
    }
    let repeats = (clip.length / loop_len).ceil();
    if !repeats.is_finite() || repeats <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for pass in 0..=repeats as u64 {
        let offset = pass as f64 * loop_len;
        if offset >= clip.length {
            break;
        }
        for note in &in_loop {
            let start = note.time - range.start + offset;
            if start < 0.0 || start >= clip.length {
                continue;
            }
            let duration = note.duration.min(range.end - note.time).min(clip.length - start);
            if !duration.is_finite() || duration <= 0.0 {
                continue;
            }
            let mut played = **note;
            played.time = start;
            played.duration = duration;
            out.push(played);
        }
    }
    out
}

/// The VST3 class id as its FUID text: 32 hex digits, no dashes. Bitwig writes it this way and
/// Cubase's plug-in cache compares the same text; the schema's canonical-UUID note is the one
/// thing real files do not follow.
fn vst3_uuid(id: &str) -> String {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    if hex.len() == 32 { hex.to_ascii_uppercase() } else { id.to_string() }
}

/// A small XML writer: elements in order, text and attribute values escaped.
#[derive(Default)]
struct Xml {
    out: String,
}

impl Xml {
    fn declaration(&mut self) {
        self.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    }

    fn open(&mut self, tag: &str, attrs: &[(&str, &str)]) {
        self.out.push('<');
        self.out.push_str(tag);
        self.write_attrs(attrs);
        self.out.push('>');
    }

    fn empty(&mut self, tag: &str, attrs: &[(&str, &str)]) {
        self.out.push('<');
        self.out.push_str(tag);
        self.write_attrs(attrs);
        self.out.push_str("/>");
    }

    fn close(&mut self, tag: &str) {
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    fn write_attrs(&mut self, attrs: &[(&str, &str)]) {
        for (name, value) in attrs {
            self.out.push(' ');
            self.out.push_str(name);
            self.out.push_str("=\"");
            escape_into(&mut self.out, value, true);
            self.out.push('"');
        }
    }
}

fn escape_into(out: &mut String, text: &str, attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\'' if attribute => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn numbers_keep_their_value() {
        assert_eq!(num(120.0), "120");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(1.0 / 3.0).parse::<f64>().unwrap(), 1.0 / 3.0);
        assert_eq!(num(f64::INFINITY), "inf");
    }

    #[test]
    fn attributes_are_escaped() {
        let mut xml = Xml::default();
        xml.empty("T", &[("name", "a\"b<c>&d")]);
        assert_eq!(xml.out, "<T name=\"a&quot;b&lt;c&gt;&amp;d\"/>");
    }

    #[test]
    fn vst3_ids_are_written_as_fuid_text() {
        assert_eq!(vst3_uuid("0123456789ABCDEF0123456789ABCDEF"), "0123456789ABCDEF0123456789ABCDEF");
        assert_eq!(vst3_uuid("01234567-89AB-CDEF-0123-456789ABCDEF"), "0123456789ABCDEF0123456789ABCDEF");
    }
}
