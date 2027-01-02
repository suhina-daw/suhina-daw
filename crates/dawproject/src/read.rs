// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads `project.xml` and the files it names into the model. See
//! `docs/spec/dawproject-model-mapping.md` for the mapping.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use roxmltree::Node;
use suhina_model::{
    Arrangement, ArrangementLane, AudioRegion, AutomationLane, AutomationPoint, Bytes, Channel, ChannelId, ChannelRole,
    Clip, ClipAudio, ClipContent, ContentId, ContentKinds, ContentLane, Device, DeviceKind, DeviceParam, Extensions,
    LaneData, LaneId, Launcher, LauncherColumn, LoopRange, MAX_CHANGE_BEAT, MAX_TEMPO_CHANGES,
    MAX_TIME_SIGNATURE_CHANGES, Marker, Note, Project, Scene, SceneId, Send, Slot, StretchMode, TempoPoint,
    TimeSignature, TimeSignatureChange, Track, TrackId, Transport, WarpMarker, automation, db_to_gain, valid_bpm,
};

use crate::state::{MAX_STATE_BYTES, vst2_bank, vst3_parts};
use crate::{Container, DawProjectError, Import, MAX_STATE_TOTAL, MAX_XML};

/// Caps on what one file may add, so a hostile package cannot exhaust memory. A song is far
/// below every one of them.
const MAX_NOTES: usize = 1_000_000;
const MAX_CLIPS: usize = 1_000_000;
const MAX_CONTENTS: usize = 1_000_000;
const MAX_POINTS: usize = 200_000;
const MAX_SCENES: usize = 10_000;
/// Content and launcher lanes nest; a hostile file cannot recurse without bound.
const MAX_NESTING: usize = 64;
/// Tracks are the model's groups, which refuse more than this many levels.
const MAX_TRACK_NESTING: usize = suhina_model::MAX_GROUP_DEPTH;
/// The most launcher slots one import builds: a dense grid of tracks times scenes.
const MAX_LAUNCHER_SLOTS: usize = 1_000_000;

/// Reads a `.dawproject` file from disk.
pub fn read_file(path: &Path) -> Result<Import, DawProjectError> {
    let mut archive = crate::open_container(path)?;
    let Some(xml) =
        crate::entry_bytes(&mut archive, "project.xml", MAX_XML as u64).map_err(DawProjectError::Package)?
    else {
        return Err(DawProjectError::MissingProject);
    };
    let text = String::from_utf8(xml).map_err(|_| DawProjectError::NotUtf8)?;
    let doc = roxmltree::Document::parse(&text).map_err(DawProjectError::Xml)?;
    let root = doc.root_element();
    if !root.has_tag_name("Project") {
        return Err(DawProjectError::MissingProject);
    }
    let version = root.attribute("version").unwrap_or_default();
    // Some programs still write their files, of the published format, as version 0.1.
    if !version.starts_with("1.0") && version != "0.1" {
        return Err(DawProjectError::UnsupportedVersion(version.to_string()));
    }

    let mut container = Container::new(path, archive);
    let metadata = container.entry("metadata.xml", MAX_XML as u64).map_err(DawProjectError::Package)?;
    let mut reader = Reader::new(&mut container);
    let mut project = reader.project(root)?;
    let mut warnings = std::mem::take(&mut reader.warnings);
    drop(reader);
    if let Some(metadata) = metadata {
        project.extensions.0.push(suhina_model::Extension {
            format: "dawproject".into(),
            key: "metadata.xml".into(),
            data: metadata,
        });
    }
    warnings.append(&mut container.warnings);
    let media = std::mem::take(&mut container.extracted_files);
    mark_buses(&mut project);
    project.drop_silent_sends();
    project.assign_ids().map_err(|_| DawProjectError::TooLarge)?;
    project.validate().map_err(DawProjectError::Invalid)?;
    Ok(Import { project, warnings, media })
}

/// Makes every track outside the groups on a submix channel that holds no tracks and no clips a bus
/// (`docs/spec/buses.md` › In the project file); one that holds tracks is a group.
fn mark_buses(project: &mut Project) {
    let buses: Vec<TrackId> = project.tracks.iter().filter(|t| project.fits_a_bus(t)).map(|t| t.id).collect();
    for track in project.tracks.iter_mut().filter(|t| buses.contains(&t.id)) {
        track.bus = true;
        track.content = ContentKinds::default();
    }
    // A bus has no clip slots.
    project.launcher.columns.retain(|c| !buses.contains(&c.track));
}

/// A unit a real parameter is written in.
#[derive(Debug, Clone, PartialEq)]
enum Unit {
    Linear,
    Normalized,
    Decibel,
    Percent,
    Other(String),
}

impl Unit {
    fn read(text: Option<&str>) -> Self {
        match text.unwrap_or("linear") {
            "linear" => Self::Linear,
            "normalized" => Self::Normalized,
            "decibel" => Self::Decibel,
            "percent" => Self::Percent,
            other => Self::Other(other.to_string()),
        }
    }
}

/// Which parameter a `Points` timeline automates.
#[derive(Debug, Clone)]
enum ParamOwner {
    Mixer {
        channel: ChannelId,
        param: String,
        /// The mixer element's own unit, the fallback when a Points timeline omits one.
        unit: Unit,
        min: Option<f64>,
        max: Option<f64>,
    },
    Device {
        channel: ChannelId,
        index: usize,
        param: String,
        unit: Unit,
        min: Option<f64>,
        max: Option<f64>,
        /// CLAP keeps a parameter's plain value; every other format keeps a normalized one.
        plain: bool,
    },
}

/// A `Points` timeline read from the arrangement, applied after the structure it targets is known.
struct PendingPoints {
    target: String,
    /// The unit the timeline declares, which wins over the target parameter's own unit.
    unit: Option<Unit>,
    /// The beat and value of each point, with `hold` segments already written as a jump.
    points: Vec<(f64, f64)>,
}

/// Where a timeline counts time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Time {
    Beats,
    Seconds,
}

impl Time {
    fn read(text: Option<&str>) -> Self {
        match text {
            Some("seconds") => Self::Seconds,
            _ => Self::Beats,
        }
    }
}

struct Reader<'c> {
    container: &'c mut Container,
    warnings: Vec<String>,
    contents: Vec<ClipContent>,
    /// Where each defined content sits in `contents`, for duplicate and reference checks.
    content_indices: HashMap<ContentId, usize>,
    content_audio: HashMap<ContentId, ClipAudio>,
    track_ids: HashMap<String, TrackId>,
    channel_ids: HashMap<String, ChannelId>,
    content_ids: HashMap<String, ContentId>,
    /// Contents a clip named before its definition was read, and contents several clips share.
    referenced: HashSet<ContentId>,
    shared: HashSet<ContentId>,
    param_owners: HashMap<String, ParamOwner>,
    destinations: Vec<(ChannelId, String)>,
    pending_sends: Vec<(ChannelId, String, f64, bool)>,
    column_tracks: Vec<TrackId>,
    clips_read: usize,
    pending: Vec<PendingPoints>,
    /// The XML of content Suhina cannot play, kept so a later export can write it back.
    extensions: Extensions,
    state_bytes: u64,
    next_track: u32,
    next_channel: u32,
    next_content: u32,
    transport: Transport,
}

impl<'c> Reader<'c> {
    fn new(container: &'c mut Container) -> Self {
        Self {
            container,
            warnings: Vec::new(),
            contents: Vec::new(),
            content_indices: HashMap::new(),
            content_audio: HashMap::new(),
            track_ids: HashMap::new(),
            channel_ids: HashMap::new(),
            content_ids: HashMap::new(),
            referenced: HashSet::new(),
            shared: HashSet::new(),
            param_owners: HashMap::new(),
            destinations: Vec::new(),
            pending_sends: Vec::new(),
            column_tracks: Vec::new(),
            clips_read: 0,
            pending: Vec::new(),
            extensions: Extensions::default(),
            state_bytes: 0,
            next_track: 0,
            next_channel: 0,
            next_content: 0,
            transport: Transport::default(),
        }
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    fn track_id(&mut self) -> TrackId {
        self.next_track = self.next_track.saturating_add(1);
        TrackId(self.next_track)
    }

    fn channel_id(&mut self) -> ChannelId {
        self.next_channel = self.next_channel.saturating_add(1);
        ChannelId(self.next_channel)
    }

    fn content_id(&mut self) -> ContentId {
        self.next_content = self.next_content.saturating_add(1);
        ContentId(self.next_content)
    }

    fn project(&mut self, root: Node) -> Result<Project, DawProjectError> {
        self.transport = self.transport(root);
        let map = self.transport.tempo_map(1.0);

        let structure = child(root, "Structure");
        let mut tracks = Vec::new();
        let mut channels = vec![self.main_channel(structure)];
        if let Some(structure) = structure {
            for node in structure.children().filter(Node::is_element) {
                match node.tag_name().name() {
                    "Track" => {
                        // The track that holds the master channel is the main output, not a track.
                        if node.children().any(|c| c.has_tag_name("Channel") && c.attribute("role") == Some("master")) {
                            for inner in node.children().filter(|n| n.has_tag_name("Track")) {
                                self.read_track(inner, None, &mut tracks, &mut channels, 0);
                            }
                        } else {
                            self.read_track(node, None, &mut tracks, &mut channels, 0);
                        }
                    }
                    "Channel" => self.bare_channel(node, &mut tracks, &mut channels),
                    other => self.warn(format!("skipped unknown structure element {other}")),
                }
            }
        }
        self.resolve_destinations(&mut channels);

        let mut arrangement = self.arrangement(root, &map);
        let mut launcher = self.scenes(root, &map);
        self.resolve_content_references(&mut arrangement, &mut launcher);
        self.apply_points(&mut channels);

        Ok(Project {
            crossfader: Default::default(),
            modulations: Vec::new(),
            transport: self.transport.clone(),
            tracks,
            channels,
            contents: std::mem::take(&mut self.contents),
            arrangement,
            launcher,
            extensions: std::mem::take(&mut self.extensions),
            default_scale: None,
            controller_mappings: Vec::new(),
            lane_layouts: Vec::new(),
            panel_pages: Vec::new(),
            collapsed_devices: Vec::new(),
            next_id: 0,
        })
    }

    /// The transport, with its tempo and time-signature automation. Tempo automation defines
    /// the beats-to-seconds conversion, so it is read before anything in seconds.
    fn transport(&mut self, root: Node) -> Transport {
        let mut transport = Transport::default();
        let transport_node = child(root, "Transport");
        if let Some(tempo) = transport_node.and_then(|t| child(t, "Tempo"))
            && let Some(value) = number(tempo, "value").filter(|bpm| valid_bpm(*bpm))
        {
            transport.tempo_bpm = value;
        }
        if let Some(signature) = transport_node.and_then(|t| child(t, "TimeSignature"))
            && let Some((numerator, denominator)) = signature_of(signature)
        {
            transport.time_signature = TimeSignature { numerator, denominator };
        }

        let Some(arrangement) = child(root, "Arrangement") else { return transport };
        if let Some(points) = child(arrangement, "TempoAutomation") {
            let mut previous_linear = false;
            for (beat, value, linear) in self.tempo_points(points, &transport) {
                if beat <= 0.0 {
                    if valid_bpm(value) {
                        transport.tempo_bpm = value;
                    } else {
                        self.warn(format!("tempo {value} at beat {beat} is out of range; left out"));
                    }
                    previous_linear = linear;
                    continue;
                }
                let Some(bpm) = Some(value).filter(|v| valid_bpm(*v)) else {
                    self.warn(format!("tempo {value} at beat {beat} is out of range; left out"));
                    continue;
                };
                if beat > MAX_CHANGE_BEAT || transport.tempo_changes.len() >= MAX_TEMPO_CHANGES {
                    self.warn(format!("tempo change at beat {beat} is past what a project keeps; left out"));
                    continue;
                }
                transport.tempo_changes.push(TempoPoint { beat, bpm, ramp: previous_linear });
                previous_linear = linear;
            }
        }
        if let Some(points) = child(arrangement, "TimeSignatureAutomation") {
            let initial = transport.tempo_map(1.0);
            for (beat, signature) in self.time_signature_points(points, &initial) {
                if beat <= 0.0 {
                    transport.time_signature = signature;
                    continue;
                }
                let meter = transport.meter();
                let mut at = meter.position(beat);
                if (at.bar_start - beat).abs() > 1e-6 || at.bar == 0 {
                    let next = at.bar_start + at.bar_beats;
                    self.warn(format!(
                        "time signature change at beat {beat} is not on a bar line; moved to the next bar"
                    ));
                    at = meter.position(next);
                }
                if transport.time_signature_changes.len() >= MAX_TIME_SIGNATURE_CHANGES {
                    self.warn("more time signature changes than a project keeps; the rest are left out");
                    break;
                }
                transport.time_signature_changes.retain(|c| c.bar != at.bar);
                transport.time_signature_changes.push(TimeSignatureChange { bar: at.bar, time_signature: signature });
            }
        }
        transport
    }

    /// The time-signature points, with their beats.
    fn time_signature_points(&mut self, points: Node, tempo: &suhina_model::TempoMap) -> Vec<(f64, TimeSignature)> {
        let unit = Time::read(points.attribute("timeUnit"));
        let mut found = Vec::new();
        for node in points.children().filter(Node::is_element) {
            if !node.has_tag_name("TimeSignaturePoint") {
                continue;
            }
            let Some(beat) = number(node, "time").map(|t| position(t, unit, tempo)) else { continue };
            let Some((numerator, denominator)) = signature_of(node) else {
                self.warn(format!("a time signature change at beat {beat} is not usable; left out"));
                continue;
            };
            found.push((beat, TimeSignature { numerator, denominator }));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found
    }

    /// The main channel: the first `Channel` with `role="master"`, or a default one.
    fn main_channel(&mut self, structure: Option<Node>) -> Channel {
        let id = self.channel_id();
        let mut channel = Channel::new(id, "Main");
        channel.role = ChannelRole::Master;
        if let Some(master) = structure.and_then(find_master) {
            channel.name = master.attribute("name").filter(|n| !n.is_empty()).unwrap_or("Main").to_string();
            if let Some(volume) = child(master, "Volume")
                && let Some(value) = self.real_value(volume)
            {
                channel.volume = value.max(0.0);
            }
            if let Some(pan) = child(master, "Pan")
                && let Some(value) = self.pan_value(pan)
            {
                channel.pan = value;
            }
            if let Some(mute) = child(master, "Mute") {
                channel.mute = bool_of(mute).unwrap_or(false);
            }
            channel.solo = master.attribute("solo").and_then(xml_bool).unwrap_or(false);
            if let Some(devices) = child(master, "Devices") {
                channel.devices = self.devices(devices, id);
            }
            self.record_mixer_params(master, id);
            self.record_sends(master, id);
            if let Some(dawn) = master.attribute("id") {
                self.channel_ids.insert(dawn.to_string(), channel.id);
            }
        }
        channel
    }

    fn read_track(
        &mut self,
        node: Node,
        parent: Option<TrackId>,
        tracks: &mut Vec<Track>,
        channels: &mut Vec<Channel>,
        depth: usize,
    ) {
        if depth > MAX_TRACK_NESTING {
            let name = node.attribute("name").unwrap_or("a track");
            self.warn(format!("track {name}: nested deeper than {MAX_TRACK_NESTING} tracks; left out"));
            return;
        }
        let id = self.track_id();
        if let Some(dawn) = node.attribute("id") {
            self.track_ids.insert(dawn.to_string(), id);
        }
        let name =
            node.attribute("name").filter(|n| !n.is_empty()).map_or_else(|| format!("Track {}", id.0), str::to_string);
        let content = node.attribute("contentType").unwrap_or_default();
        let kinds = ContentKinds {
            notes: content.split([',', ' ', '\t']).any(|k| k.eq_ignore_ascii_case("notes")),
            audio: content.split([',', ' ', '\t']).any(|k| k.eq_ignore_ascii_case("audio")),
        };
        let children: Vec<Node> = node.children().filter(|n| n.has_tag_name("Track")).collect();
        let channel_node = child(node, "Channel");
        let folder = channel_node.is_none() && !children.is_empty();
        if node.attribute("loaded").and_then(xml_bool) == Some(false) {
            self.warn(format!("track {name}: saved unloaded; imported loaded"));
        }
        let channel = channel_node.map(|c| self.read_channel(c, &name, channels));
        if channel.is_some()
            && channels.last().is_some_and(|c| matches!(c.role, ChannelRole::Regular | ChannelRole::Submix))
        {
            self.column_tracks.push(id);
        }
        tracks.push(Track {
            id,
            name,
            color: node.attribute("color").and_then(parse_color),
            content: kinds,
            channel,
            parent,
            midi_input: Default::default(),
            midi_output: Default::default(),
            audio_input: Default::default(),
            folder,
            crossfade_assign: Default::default(),
            // DAWproject has no frozen-track state; an imported track runs its devices.
            frozen: false,
            bus: false,
            among_tracks: false,
            extensions: Extensions::default(),
        });
        for child in children {
            self.read_track(child, Some(id), tracks, channels, depth + 1);
        }
    }

    fn bare_channel(&mut self, node: Node, tracks: &mut Vec<Track>, channels: &mut Vec<Channel>) {
        if node.attribute("role") == Some("master") {
            return;
        }
        let id = self.channel_id();
        let name = node
            .attribute("name")
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("Channel {}", id.0), str::to_string);
        let channel = self.read_channel(node, &name, channels);
        tracks.push(Track {
            id: self.track_id(),
            name,
            color: None,
            content: ContentKinds::default(),
            channel: Some(channel),
            parent: None,
            midi_input: Default::default(),
            midi_output: Default::default(),
            audio_input: Default::default(),
            folder: false,
            crossfade_assign: Default::default(),
            frozen: false,
            bus: false,
            among_tracks: false,
            extensions: Extensions::default(),
        });
    }

    fn read_channel(&mut self, node: Node, fallback: &str, channels: &mut Vec<Channel>) -> ChannelId {
        let id = self.channel_id();
        if let Some(dawn) = node.attribute("id") {
            self.channel_ids.insert(dawn.to_string(), id);
        }
        let name = node.attribute("name").filter(|n| !n.is_empty()).unwrap_or(fallback);
        let role = match node.attribute("role").unwrap_or("regular") {
            "regular" => ChannelRole::Regular,
            "effect" => ChannelRole::Effect,
            "submix" => ChannelRole::Submix,
            "master" => {
                self.warn(format!("channel {name}: a second master channel imported as a regular channel"));
                ChannelRole::Regular
            }
            "vca" => {
                self.warn(format!("channel {name}: a VCA channel imported as a regular channel"));
                ChannelRole::Regular
            }
            other => {
                self.warn(format!("channel {name}: unknown role {other}; imported as a regular channel"));
                ChannelRole::Regular
            }
        };
        let mut channel = Channel::new(id, name);
        channel.role = role;
        // Other programs write `solo` on an effect channel that stays heard while tracks are soloed,
        // as every FX track here does: taken as a solo it would silence the tracks that send it nothing.
        let program = child(node.document().root_element(), "Application").and_then(|a| a.attribute("name"));
        channel.solo = node.attribute("solo").and_then(xml_bool).unwrap_or(false)
            && (role != ChannelRole::Effect || program == Some("Suhina"));
        if let Some(volume) = child(node, "Volume")
            && let Some(value) = self.real_value(volume)
        {
            channel.volume = value.max(0.0);
        }
        if let Some(pan) = child(node, "Pan")
            && let Some(value) = self.pan_value(pan)
        {
            channel.pan = value;
        }
        if let Some(mute) = child(node, "Mute") {
            channel.mute = bool_of(mute).unwrap_or(false);
        }
        if let Some(devices) = child(node, "Devices") {
            channel.devices = self.devices(devices, id);
        }
        self.record_mixer_params(node, id);
        channels.push(channel);
        self.record_sends(node, id);
        if let Some(destination) = node.attribute("destination") {
            self.destinations.push((id, destination.to_string()));
        }
        id
    }

    fn record_mixer_params(&mut self, channel_node: Node, channel: ChannelId) {
        for (element, param) in [("Volume", "volume"), ("Pan", "pan"), ("Mute", "mute")] {
            if let Some(node) = child(channel_node, element)
                && let Some(dawn) = node.attribute("id")
            {
                self.param_owners.insert(
                    dawn.to_string(),
                    ParamOwner::Mixer {
                        channel,
                        param: param.to_string(),
                        unit: Unit::read(node.attribute("unit")),
                        min: number(node, "min"),
                        max: number(node, "max"),
                    },
                );
            }
        }
    }

    fn record_sends(&mut self, channel_node: Node, channel: ChannelId) {
        let Some(sends) = child(channel_node, "Sends") else { return };
        for send in sends.children().filter(|n| n.has_tag_name("Send")) {
            let Some(destination) = send.attribute("destination") else {
                self.warn("a send without a destination skipped");
                continue;
            };
            let level = child(send, "Volume").and_then(|v| self.real_value(v)).unwrap_or(0.0).max(0.0);
            let enabled = child(send, "Enable").and_then(bool_of).unwrap_or(true);
            let pre = send.attribute("type") == Some("pre");
            if !enabled {
                // The model has no turned-off send: keeping it as a live route would change the
                // mix. Keep its XML with the project instead.
                self.warn(format!("channel {}: a turned-off send is not imported as a live route", channel.0));
                let text = send.document().input_text();
                self.extensions.0.push(suhina_model::Extension {
                    format: "dawproject".into(),
                    key: "send".into(),
                    data: text.get(send.range()).unwrap_or_default().as_bytes().to_vec(),
                });
                continue;
            }
            self.pending_sends.push((channel, destination.to_string(), level, pre));
        }
    }

    fn resolve_destinations(&mut self, channels: &mut [Channel]) {
        let pending = std::mem::take(&mut self.destinations);
        let sends = std::mem::take(&mut self.pending_sends);
        let main = channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
        for (channel, destination) in pending {
            let Some(target) = self.channel_ids.get(&destination).copied() else {
                self.warn(format!("channel {}: output {destination} not found; using the main output", channel.0));
                continue;
            };
            if Some(target) == main {
                continue;
            }
            if let Some(found) = channels.iter_mut().find(|c| c.id == channel) {
                found.output = Some(target);
            }
        }
        for (channel, destination, level, pre_fader) in sends {
            let Some(target) = self.channel_ids.get(&destination).copied() else {
                self.warn(format!("channel {}: a send to an unknown channel skipped", channel.0));
                continue;
            };
            if let Some(found) = channels.iter_mut().find(|c| c.id == channel) {
                found.sends.push(Send { target, level, pre_fader });
            }
        }
    }

    fn devices(&mut self, devices: Node, channel: ChannelId) -> Vec<Device> {
        let mut chain = Vec::new();
        for node in devices.children().filter(Node::is_element) {
            if chain.len() >= suhina_model::MAX_DEVICES {
                self.warn(format!(
                    "channel {}: more than {} devices; the rest are left out",
                    channel.0,
                    suhina_model::MAX_DEVICES
                ));
                break;
            }
            let index = chain.len();
            if let Some(device) = self.device(node, channel, index) {
                chain.push(device);
            }
        }
        chain
    }

    fn device(&mut self, node: Node, channel: ChannelId, index: usize) -> Option<Device> {
        let tag = node.tag_name().name();
        let name = node
            .attribute("name")
            .filter(|n| !n.is_empty())
            .or_else(|| node.attribute("deviceName"))
            .unwrap_or(tag)
            .to_string();
        let instrument = node.attribute("deviceRole") == Some("instrument");
        let enabled = child(node, "Enabled").and_then(bool_of).unwrap_or(true);
        let mut extensions = Extensions::default();
        let kind = match tag {
            "Vst2Plugin" => {
                let Some(id) = node.attribute("deviceID").and_then(|id| id.parse::<u32>().ok()) else {
                    self.warn(format!("device {name}: VST2 plug-in without a decimal id skipped"));
                    return None;
                };
                DeviceKind::Vst2 { id, inputs: None }
            }
            "Vst3Plugin" => {
                let Some(id) = node.attribute("deviceID").map(vst3_id).filter(|id| id.len() == 32) else {
                    self.warn(format!("device {name}: VST3 plug-in without a valid id skipped"));
                    return None;
                };
                DeviceKind::Vst3 { id }
            }
            "ClapPlugin" => {
                let Some(id) = node.attribute("deviceID").filter(|id| !id.is_empty()) else {
                    self.warn(format!("device {name}: CLAP plug-in without an id skipped"));
                    return None;
                };
                DeviceKind::Clap { id: id.to_string() }
            }
            "AuPlugin" | "BuiltinDevice" | "Equalizer" | "Compressor" | "NoiseGate" | "Limiter" => {
                self.warn(format!("device {name}: {tag} imported as a placeholder"));
                let text = node.document().input_text();
                let range = node.range();
                extensions.0.push(suhina_model::Extension {
                    format: "dawproject".into(),
                    key: "device".into(),
                    data: text.get(range).unwrap_or_default().as_bytes().to_vec(),
                });
                DeviceKind::Foreign { format: "dawproject".into(), id: tag.into() }
            }
            other => {
                self.warn(format!("device {name}: unknown device type {other} skipped"));
                return None;
            }
        };
        let state = match &kind {
            DeviceKind::Vst2 { .. } => match self.device_state(node, &name) {
                Some(bytes) => {
                    let converted = vst2_bank(&bytes);
                    let retained = converted.as_ref().map_or(bytes.len(), Vec::len);
                    if !self.charge_state(&name, retained) {
                        None
                    } else {
                        if converted.is_none() {
                            self.warn(format!("device {name}: VST2 state is not a bank or program; kept as it is"));
                        }
                        Some(Bytes::from(converted.unwrap_or(bytes)))
                    }
                }
                None => None,
            },
            DeviceKind::Vst3 { id } => match self.device_state(node, &name) {
                Some(bytes) => match vst3_parts(&bytes) {
                    Some(parts) => {
                        if vst3_id(&parts.class) != vst3_id(id) {
                            if !self.charge_state(&name, bytes.len()) {
                                None
                            } else {
                                self.warn(format!(
                                    "device {name}: its preset names VST3 class {}, not the XML's {id}; kept as uninterpreted state",
                                    parts.class
                                ));
                                extensions.0.push(suhina_model::Extension {
                                    format: "dawproject".into(),
                                    key: "VstPresetBuffer".into(),
                                    data: bytes,
                                });
                                None
                            }
                        } else {
                            let retained = parts.component.len() + parts.controller.map_or(0, <[u8]>::len);
                            if !self.charge_state(&name, retained) {
                                None
                            } else {
                                if let Some(controller) = parts.controller {
                                    extensions.0.push(suhina_model::Extension {
                                        format: "dawproject".into(),
                                        // The key the session restores a controller from; the
                                        // other importers use it too.
                                        key: "Vst3ControllerState".into(),
                                        data: controller.to_vec(),
                                    });
                                }
                                Some(Bytes::from(parts.component))
                            }
                        }
                    }
                    None => {
                        if self.charge_state(&name, bytes.len()) {
                            self.warn(format!("device {name}: VST3 state is not a .vstpreset; kept as it is"));
                            Some(Bytes::from(bytes))
                        } else {
                            None
                        }
                    }
                },
                None => None,
            },
            DeviceKind::Clap { .. } => match self.device_state(node, &name) {
                Some(bytes) => {
                    if self.charge_state(&name, bytes.len()) {
                        Some(Bytes::from(bytes))
                    } else {
                        None
                    }
                }
                None => None,
            },
            _ => None,
        };
        let mut device = Device {
            id: Default::default(),
            name,
            kind,
            enabled,
            state,
            params: Vec::new(),
            hidden_params: Vec::new(),
            knob_params: Vec::new(),
            automation: Vec::new(),
            clip_host: false,
            inputs: Vec::new(),
            instrument,
            extensions,
        };
        if let Some(parameters) = child(node, "Parameters") {
            self.device_parameters(parameters, channel, index, &mut device);
        }
        Some(device)
    }

    fn device_state(&mut self, node: Node, name: &str) -> Option<Vec<u8>> {
        let state = child(node, "State")?;
        let path = state.attribute("path").filter(|p| !p.is_empty())?;
        if state.attribute("external").and_then(xml_bool) == Some(true) {
            self.warn(format!("device {name}: state stored outside the package; left out"));
            return None;
        }
        // The per-file cap bounds one state; the budget that is left bounds all of them,
        // including the copies several devices keep of one entry. Checking the declared size
        // before reading keeps a large one from being collected only to be refused.
        let left = MAX_STATE_TOTAL.saturating_sub(self.state_bytes);
        let max = left.min(MAX_STATE_BYTES as u64);
        match self.container.entry(path, max) {
            Ok(Some(bytes)) => Some(bytes),
            Ok(None) => {
                self.warn(format!("device {name}: state file {path:?} is missing; left out"));
                None
            }
            Err(why) => {
                self.warn(format!("device {name}: {why}"));
                None
            }
        }
    }

    /// Charges what a state conversion will retain, not the source entry it was read from.
    fn charge_state(&mut self, name: &str, retained: usize) -> bool {
        if retained as u64 > MAX_STATE_TOTAL.saturating_sub(self.state_bytes) {
            self.warn(format!(
                "device {name}: the plug-in states of the package exceed {} MiB; this one is left out",
                MAX_STATE_TOTAL >> 20
            ));
            false
        } else {
            self.state_bytes += retained as u64;
            true
        }
    }

    fn device_parameters(&mut self, parameters: Node, channel: ChannelId, index: usize, device: &mut Device) {
        let plain = matches!(device.kind, DeviceKind::Clap { .. });
        for node in parameters.children().filter(Node::is_element) {
            let Some(id) = node.attribute("parameterID").and_then(|id| id.parse::<u32>().ok()) else {
                continue;
            };
            let Some(value) = node.attribute("value").and_then(parameter_value) else { continue };
            let unit = Unit::read(node.attribute("unit"));
            let min = number(node, "min");
            let max = number(node, "max");
            let stored = match &device.kind {
                DeviceKind::Clap { .. } => value,
                _ => match (min, max) {
                    (Some(min), Some(max)) if max > min => (value - min) / (max - min),
                    _ => value,
                },
            };
            device.params.push(DeviceParam::new(id.to_string(), stored));
            if let Some(dawn) = node.attribute("id") {
                self.param_owners.insert(
                    dawn.to_string(),
                    ParamOwner::Device { channel, index, param: id.to_string(), unit, min, max, plain },
                );
            }
        }
    }

    fn arrangement(&mut self, root: Node, tempo: &suhina_model::TempoMap) -> Arrangement {
        let mut arrangement = Arrangement::default();
        let Some(node) = child(root, "Arrangement") else { return arrangement };
        if let Some(markers) = child(node, "Markers") {
            let unit = Time::read(markers.attribute("timeUnit"));
            for marker in markers.children().filter(|n| n.has_tag_name("Marker")) {
                let name = marker.attribute("name").unwrap_or_default().to_string();
                let Some(beat) = number(marker, "time").map(|t| position(t, unit, tempo)) else {
                    self.warn(format!("marker {name:?} has no time; left out"));
                    continue;
                };
                if beat < 0.0 || !beat.is_finite() {
                    self.warn(format!("marker {name:?} is before the start; left out"));
                    continue;
                }
                arrangement.insert_marker(Marker::new(beat, name));
            }
        }
        if let Some(lanes) = child(node, "Lanes") {
            self.lanes(lanes, Time::Beats, None, 0, tempo, &mut arrangement);
        }
        arrangement
    }

    fn lanes(
        &mut self,
        lanes: Node,
        inherited: Time,
        inherited_track: Option<TrackId>,
        depth: usize,
        tempo: &suhina_model::TempoMap,
        arrangement: &mut Arrangement,
    ) {
        if depth > MAX_NESTING {
            self.warn(format!("arrangement lanes nested deeper than {MAX_NESTING}; left out"));
            return;
        }
        let unit = time_unit(lanes, inherited);
        // A lane without a track of its own plays on the track its parent lane named; an
        // explicit track overrides it.
        let track = match lanes.attribute("track") {
            Some(id) => self.track_ids.get(id).copied(),
            None => inherited_track,
        };
        let mut clips = Vec::new();
        for node in lanes.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "Clips" => {
                    let clips_unit = time_unit(node, unit);
                    for clip in node.children().filter(|n| n.has_tag_name("Clip")) {
                        if let Some(clip) = self.clip(clip, clips_unit, track, tempo) {
                            clips.push(clip);
                        }
                    }
                }
                "Points" => self.points(node, tempo, unit),
                "Lanes" => self.lanes(node, unit, track, depth + 1, tempo, arrangement),
                "Notes" | "Warps" | "Audio" | "ClipSlot" | "Markers" | "Video" | "Timeline" => {
                    self.warn(format!("arrangement timeline {} is not imported yet", node.tag_name().name()));
                    retain_xml(node, "arrangement-timeline", &mut self.extensions);
                }
                other => {
                    self.warn(format!("unknown arrangement element {other} skipped"));
                    retain_xml(node, "arrangement-timeline", &mut self.extensions);
                }
            }
        }
        if !clips.is_empty() {
            arrangement.lanes.push(ArrangementLane { id: LaneId::NONE, name: String::new(), track, clips });
        }
    }

    fn clip(
        &mut self,
        node: Node,
        parent: Time,
        _track: Option<TrackId>,
        tempo: &suhina_model::TempoMap,
    ) -> Option<Clip> {
        if self.clips_read >= MAX_CLIPS {
            self.warn(format!("more than {MAX_CLIPS} clips; the rest are left out"));
            return None;
        }
        let name = node.attribute("name").unwrap_or_default().to_string();
        // `time` and `duration` are on the parent timeline; the content positions playStart,
        // playStop, loopStart and loopEnd are in the clip's `contentTimeUnit`.
        let time = content_unit(node, parent);
        let start = number(node, "time").map(|t| position(t, parent, tempo)).unwrap_or(0.0);
        let play = number(node, "playStart").map(|t| position(t, time, tempo)).unwrap_or(0.0);
        let stop = number(node, "playStop").map(|t| position(t, time, tempo));
        let loop_start = number(node, "loopStart").map(|t| position(t, time, tempo));
        let loop_end = number(node, "loopEnd").map(|t| position(t, time, tempo));
        let loop_range = match (loop_start, loop_end) {
            (Some(start), Some(end)) if end > start => Some(LoopRange { start, end }),
            _ => None,
        };
        let length = number(node, "duration")
            .map(|t| length_in_beats(t, parent, tempo, start))
            .or_else(|| stop.map(|stop| (stop - play).max(0.0)))
            .or_else(|| loop_range.map(|r| r.end - r.start))
            .unwrap_or(0.0);
        if !(length.is_finite() && length > 0.0) {
            self.warn(format!("clip {name:?} has no length; skipped"));
            return None;
        }
        let fade_unit = fade_unit(node, parent);
        let fade_in = number(node, "fadeInTime").map(|t| length_in_beats(t, fade_unit, tempo, start)).unwrap_or(0.0);
        // A fade-out is measured backward from the clip's end, where its tempo applies.
        let fade_out = number(node, "fadeOutTime")
            .map(|t| length_in_beats_before(t, fade_unit, tempo, start + length))
            .unwrap_or(0.0);
        if fade_in < 0.0 {
            self.warn(format!("clip {name:?}: a negative fade-in (a crossfade) is clipped to 0"));
        }
        if fade_out < 0.0 {
            self.warn(format!("clip {name:?}: a negative fade-out is clipped to 0"));
        }
        let content = if let Some(reference) = node.attribute("reference") {
            match self.content_reference(reference) {
                Some(id) => id,
                None => {
                    self.warn(format!("clip {name:?} references {reference:?}, which is not in the file; skipped"));
                    return None;
                }
            }
        } else {
            let content = node.children().find(Node::is_element)?;
            self.content(content, node, time, tempo, length, 0)?
        };
        let mut clip = Clip::new(content, start, length);
        clip.offset = play;
        clip.loop_range = loop_range;
        clip.enabled = node.attribute("enable").and_then(xml_bool).unwrap_or(true);
        clip.fade_in = fade_in.max(0.0);
        clip.fade_out = fade_out.max(0.0);
        clip.fit_fades();
        clip.color = node.attribute("color").and_then(parse_color);
        clip.audio = self.content_audio.get(&content).cloned().unwrap_or_default();
        self.clips_read += 1;
        Some(clip)
    }

    fn content(
        &mut self,
        node: Node,
        clip: Node,
        time: Time,
        tempo: &suhina_model::TempoMap,
        fallback: f64,
        depth: usize,
    ) -> Option<ContentId> {
        if depth > MAX_NESTING {
            self.warn("clip content is nested deeper than the importer reads; left out");
            return None;
        }
        let name = clip.attribute("name").unwrap_or_default().to_string();
        let mut lanes = Vec::new();
        let mut audio = ClipAudio::default();
        let mut length = fallback;
        let mut extensions = Extensions::default();
        match node.tag_name().name() {
            "Notes" => {
                // A Notes timeline's own `timeUnit` wins over the clip's content unit.
                let unit = time_unit(node, time);
                let notes = self.notes(node, tempo, unit);
                length = length.max(notes.iter().map(|n| n.time + n.duration).fold(0.0, f64::max));
                lanes.push(ContentLane { target: lane_target(node, &self.track_ids), data: LaneData::Notes(notes) });
                self.note_expressions(node, &mut extensions);
            }
            "Warps" | "Audio" => {
                let (region, state, media_length) = self.audio(node, tempo, time)?;
                audio = state;
                length = length.max(media_length);
                lanes.push(ContentLane { target: lane_target(node, &self.track_ids), data: LaneData::Audio(region) });
            }
            "Clips" => {
                let nested: Vec<Node> = node.children().filter(|n| n.has_tag_name("Clip")).collect();
                if nested.len() > 1 {
                    self.warn(format!("clip {name:?} holds {} nested clips; only the first is imported", nested.len()));
                }
                let first = *nested.first()?;
                let nested_start = number(first, "time").map(|start| position(start, time, tempo));
                let nested_length = number(first, "duration")
                    .map(|length| length_in_beats(length, time, tempo, nested_start.unwrap_or(0.0)));
                if nested_start.is_some_and(|start| start.abs() > 1e-9)
                    || nested_length.is_some_and(|length| length < fallback - 1e-6)
                    || number(first, "playStart").is_some_and(|play| play.abs() > 1e-9)
                {
                    self.warn(format!(
                        "clip {name:?}: a nested event's start or length is approximated by the outer clip"
                    ));
                }
                if let Some(reference) = first.attribute("reference") {
                    return self.content_reference(reference);
                }
                let inner = first.children().find(Node::is_element)?;
                // The nested clip places its content; the content's own positions use its
                // `contentTimeUnit`.
                let inner_time = content_unit(first, time);
                return self.content(inner, first, inner_time, tempo, fallback, depth + 1);
            }
            "Lanes" => {
                let scope = node.attribute("track").and_then(|id| self.track_ids.get(id).copied());
                let mut audio_lanes = 0usize;
                for child in node.children().filter(Node::is_element) {
                    let child_time = time_unit(child, time);
                    match child.tag_name().name() {
                        "Notes" => {
                            let notes = self.notes(child, tempo, child_time);
                            length = length.max(notes.iter().map(|n| n.time + n.duration).fold(0.0, f64::max));
                            lanes.push(ContentLane {
                                target: lane_target(child, &self.track_ids).or(scope),
                                data: LaneData::Notes(notes),
                            });
                            self.note_expressions(child, &mut extensions);
                        }
                        "Warps" | "Audio" => {
                            if let Some((region, state, media_length)) = self.audio(child, tempo, child_time) {
                                if audio_lanes > 0 && state != audio {
                                    self.warn(format!(
                                        "clip {name:?}: an audio lane has its own warp map, which Suhina keeps once per clip; the first map is used"
                                    ));
                                    retain_xml(child, "content-lane", &mut extensions);
                                }
                                if audio_lanes == 0 {
                                    audio = state;
                                }
                                audio_lanes += 1;
                                length = length.max(media_length);
                                lanes.push(ContentLane {
                                    target: lane_target(child, &self.track_ids).or(scope),
                                    data: LaneData::Audio(region),
                                });
                            }
                        }
                        other => {
                            self.warn(format!("clip {name:?}: content lane {other} is not imported yet"));
                            retain_xml(child, "content-lane", &mut extensions);
                        }
                    }
                }
            }
            other => {
                self.warn(format!("clip {name:?}: content {other} is not imported yet"));
                // The placement cannot be played, but its clip and content stay with the project
                // so a later export can write them back.
                retain_xml(clip, "clip", &mut extensions);
            }
        }
        if lanes.is_empty() && extensions.0.is_empty() {
            self.warn(format!("clip {name:?} has no content; skipped"));
            return None;
        }
        if self.contents.len() >= MAX_CONTENTS {
            self.warn(format!("more than {MAX_CONTENTS} clip contents; the rest are left out"));
            return None;
        }
        let id = match node.attribute("id") {
            Some(dawn) => self.content_definition(dawn)?,
            None => {
                if self.content_ids.len() >= MAX_CONTENTS {
                    self.warn(format!("more than {MAX_CONTENTS} clip contents; the rest are left out"));
                    return None;
                }
                self.content_id()
            }
        };
        // A second definition of one content id is the same content; the first one stays.
        if self.content_indices.contains_key(&id) {
            self.mark_shared(id);
            return Some(id);
        }
        self.content_audio.insert(id, audio);
        let linked = self.shared.contains(&id);
        self.content_indices.insert(id, self.contents.len());
        self.contents.push(ClipContent {
            id,
            name,
            length: length.max(0.0),
            lanes: lanes.into(),
            extensions,
            scale: None,
            linked,
        });
        Some(id)
    }

    /// The id a clip's `reference` names, assigned now even when the content is defined later.
    fn content_reference(&mut self, dawn: &str) -> Option<ContentId> {
        if let Some(id) = self.content_ids.get(dawn).copied() {
            self.mark_shared(id);
            return Some(id);
        }
        if self.content_ids.len() >= MAX_CONTENTS {
            self.warn(format!("more than {MAX_CONTENTS} clip contents; the rest are left out"));
            return None;
        }
        let id = self.content_id();
        self.content_ids.insert(dawn.to_string(), id);
        self.referenced.insert(id);
        self.mark_shared(id);
        Some(id)
    }

    /// The id an inline content's own `id` names, assigned now or when it was first referenced.
    fn content_definition(&mut self, dawn: &str) -> Option<ContentId> {
        if let Some(id) = self.content_ids.get(dawn).copied() {
            return Some(id);
        }
        if self.content_ids.len() >= MAX_CONTENTS {
            self.warn(format!("more than {MAX_CONTENTS} clip contents; the rest are left out"));
            return None;
        }
        let id = self.content_id();
        self.content_ids.insert(dawn.to_string(), id);
        Some(id)
    }

    fn mark_shared(&mut self, id: ContentId) {
        self.shared.insert(id);
        if let Some(index) = self.content_indices.get(&id).copied()
            && let Some(content) = self.contents.get_mut(index)
        {
            content.linked = true;
        }
    }

    /// A note's expression timelines are not modeled; their XML is kept so a later exporter can
    /// write them back (ADR 0001 §2).
    fn note_expressions(&self, node: Node, extensions: &mut Extensions) {
        let text = node.document().input_text();
        for note in node.children().filter(|n| n.has_tag_name("Note")) {
            if note.children().any(|n| n.is_element()) {
                extensions.0.push(suhina_model::Extension {
                    format: "dawproject".into(),
                    key: "note-expression".into(),
                    data: text.get(note.range()).unwrap_or_default().as_bytes().to_vec(),
                });
            }
        }
    }

    /// Drops clips whose `reference` names a content the file never defines, and gives every
    /// remaining clip the warp map its content was read with (a reference may precede it).
    fn resolve_content_references(&mut self, arrangement: &mut Arrangement, launcher: &mut Launcher) {
        let missing: HashSet<ContentId> =
            self.referenced.iter().copied().filter(|id| !self.content_indices.contains_key(id)).collect();
        for id in &missing {
            self.warn(format!("content {} is referenced but not defined; the clips playing it are left out", id.0));
        }
        if !missing.is_empty() {
            for lane in &mut arrangement.lanes {
                lane.clips.retain(|clip| !missing.contains(&clip.content));
            }
            arrangement.lanes.retain(|lane| !lane.clips.is_empty());
            for column in &mut launcher.columns {
                for slot in &mut column.slots {
                    if slot.clip.as_ref().is_some_and(|clip| missing.contains(&clip.content)) {
                        slot.clip = None;
                    }
                }
            }
        }
        for clip in arrangement.lanes.iter_mut().flat_map(|lane| &mut lane.clips) {
            clip.audio = self.content_audio.get(&clip.content).cloned().unwrap_or_default();
        }
        for clip in
            launcher.columns.iter_mut().flat_map(|column| &mut column.slots).filter_map(|slot| slot.clip.as_mut())
        {
            clip.audio = self.content_audio.get(&clip.content).cloned().unwrap_or_default();
        }
    }

    fn notes(&mut self, node: Node, tempo: &suhina_model::TempoMap, time: Time) -> suhina_model::Notes {
        let mut notes = Vec::new();
        let mut skipped = 0usize;
        let mut expressions = 0usize;
        for note in node.children().filter(|n| n.has_tag_name("Note")) {
            if notes.len() >= MAX_NOTES {
                self.warn(format!("more than {MAX_NOTES} notes in a clip; the rest are left out"));
                break;
            }
            if note.children().any(|n| n.is_element()) {
                expressions += 1;
            }
            let Some(at) = number(note, "time").map(|t| position(t, time, tempo)) else {
                skipped += 1;
                continue;
            };
            let Some(length) = number(note, "duration").map(|d| length_in_beats(d, time, tempo, at)) else {
                skipped += 1;
                continue;
            };
            let Some(key) = note.attribute("key").and_then(|k| k.parse::<u8>().ok()).filter(|k| *k <= 127) else {
                skipped += 1;
                continue;
            };
            let channel =
                note.attribute("channel").and_then(|c| c.parse::<u8>().ok()).filter(|c| *c <= 15).unwrap_or(0);
            let velocity = note.attribute("vel").and_then(parse_number).unwrap_or(100.0 / 127.0).clamp(0.0, 1.0);
            let release = note.attribute("rel").and_then(parse_number).unwrap_or(0.0).clamp(0.0, 1.0);
            notes.push(Note {
                time: at,
                duration: length.max(0.0),
                key,
                velocity: velocity as f32,
                release_velocity: release as f32,
                channel,
                muted: false,
                velocity_range: 0,
                expression: None,
            });
        }
        if skipped > 0 {
            self.warn(format!("{skipped} notes with no time, length or key skipped"));
        }
        if expressions > 0 {
            self.warn(format!("{expressions} notes carry note expressions, which are not imported yet"));
        }
        notes.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.key.cmp(&b.key)));
        notes.into()
    }

    fn audio(
        &mut self,
        node: Node,
        tempo: &suhina_model::TempoMap,
        time: Time,
    ) -> Option<(AudioRegion, ClipAudio, f64)> {
        let warps = node.has_tag_name("Warps").then_some(node);
        let audio =
            if node.has_tag_name("Audio") { node } else { node.children().find(|n| n.has_tag_name("Audio"))? };
        let file = child(audio, "File")?;
        let path = file.attribute("path").filter(|p| !p.is_empty())?;
        let external = file.attribute("external").and_then(xml_bool) == Some(true);
        let (file_path, absolute) = if external {
            (path.to_string(), Some(self.container.external(path)))
        } else {
            // An embedded file is the package's own: its identity is the extracted path, so a
            // same-named file beside the package is never mistaken for it.
            match self.container.media(path) {
                Some(extracted) => {
                    let extracted = extracted.to_string_lossy().into_owned();
                    (extracted.clone(), Some(extracted))
                }
                None => {
                    // A failed extraction must not resolve to a same-named file beside the
                    // package: keep an absolute, never-written cache path as its identity.
                    let unresolved = self.container.unresolved(path).to_string_lossy().into_owned();
                    (unresolved, None)
                }
            }
        };
        let sample_rate =
            audio.attribute("sampleRate").and_then(|r| r.parse::<u32>().ok()).filter(|r| (1..=1_000_000).contains(r));
        let channels = audio.attribute("channels").and_then(|c| c.parse::<u16>().ok()).filter(|c| *c > 0);
        let duration_seconds = number(audio, "duration").filter(|d| *d >= 0.0);
        let mut state = ClipAudio::default();
        let mut media_length: f64 = 0.0;
        if let Some(warps) = warps {
            state.warped = true;
            let outer = time_unit(warps, time);
            let inner = warps.attribute("contentTimeUnit").map(|u| Time::read(Some(u))).unwrap_or(Time::Seconds);
            for warp in warps.children().filter(|n| n.has_tag_name("Warp")) {
                let (Some(at), Some(content)) = (number(warp, "time"), number(warp, "contentTime")) else {
                    continue;
                };
                let at = position(at, outer, tempo);
                let content = match inner {
                    Time::Seconds => content,
                    Time::Beats => length_in_beats(content, Time::Beats, tempo, at),
                };
                state.warp_markers.push(WarpMarker { time: at, audio_time: content });
                media_length = media_length.max(at);
            }
            state.warp_markers.sort_by(|a, b| a.time.total_cmp(&b.time));
            if let Some(algorithm) = audio.attribute("algorithm") {
                state.stretch = match algorithm.to_ascii_lowercase().as_str() {
                    "stretch" | "smooth" | "complex" | "elastique" => StretchMode::Smooth,
                    "repitch" | "resample" => StretchMode::Repitch,
                    "tonal" | "monophonic" => StretchMode::Tonal,
                    "rhythmic" | "beats" => StretchMode::Rhythmic,
                    "texture" | "complexpro" => StretchMode::Texture,
                    "highquality" | "high-quality" => StretchMode::HighQuality,
                    other => {
                        self.warn(format!("audio algorithm {other:?} is not mapped; using Smooth"));
                        StretchMode::Smooth
                    }
                };
            }
        }
        if media_length == 0.0
            && let Some(seconds) = duration_seconds
        {
            media_length = length_in_beats(seconds, Time::Seconds, tempo, 0.0);
        }
        let region = AudioRegion {
            file: file_path,
            absolute_file: absolute,
            sample_rate,
            channels,
            duration_seconds,
            stream: None,
        };
        Some((region, state, media_length))
    }

    fn scenes(&mut self, root: Node, tempo: &suhina_model::TempoMap) -> Launcher {
        let mut launcher = Launcher::default();
        let Some(scenes) = child(root, "Scenes") else { return launcher };
        let mut scene_nodes: Vec<Node> = scenes.children().filter(|n| n.has_tag_name("Scene")).collect();
        if scene_nodes.len() > MAX_SCENES {
            self.warn(format!("more than {MAX_SCENES} scenes; the rest are left out"));
            scene_nodes.truncate(MAX_SCENES);
        }
        // The launcher is a dense grid: one slot per track per scene. Bound the product before
        // allocating any of it, not just each side.
        let most_scenes = launcher_scene_limit(self.column_tracks.len());
        if scene_nodes.len() > most_scenes {
            self.warn(format!(
                "the launcher would have more than {MAX_LAUNCHER_SLOTS} slots; only its first {most_scenes} scenes are imported"
            ));
            scene_nodes.truncate(most_scenes);
        }
        for scene in &scene_nodes {
            launcher.scenes.push(Scene {
                id: SceneId::NONE,
                name: scene.attribute("name").unwrap_or_default().to_string(),
                tempo_bpm: None,
                time_signature: None,
            });
        }
        for track in &self.column_tracks {
            if launcher.columns.len().saturating_add(1).saturating_mul(scene_nodes.len()) > MAX_LAUNCHER_SLOTS {
                self.warn(format!(
                    "the launcher would have more than {MAX_LAUNCHER_SLOTS} slots; extra tracks are left out"
                ));
                break;
            }
            launcher.columns.push(LauncherColumn { track: *track, slots: vec![Slot::default(); scene_nodes.len()] });
        }
        for (index, scene) in scene_nodes.iter().enumerate() {
            let lanes = child(*scene, "Lanes");
            // A Scene may hold its slots directly or inside a Lanes; both mean the same thing.
            let units = lanes.map(|lanes| time_unit(lanes, Time::Beats)).unwrap_or(Time::Beats);
            let slots = scene
                .children()
                .filter(|n| n.has_tag_name("ClipSlot"))
                .chain(lanes.into_iter().flat_map(|lanes| lanes.children().filter(|n| n.has_tag_name("ClipSlot"))));
            for slot in slots {
                let Some(track) = slot.attribute("track").and_then(|id| self.track_ids.get(id).copied()) else {
                    self.warn("a clip slot names no known track; skipped");
                    continue;
                };
                if !launcher.columns.iter().any(|c| c.track == track) {
                    if launcher.columns.len().saturating_add(1).saturating_mul(scene_nodes.len()) > MAX_LAUNCHER_SLOTS {
                        self.warn(format!(
                            "the launcher would have more than {MAX_LAUNCHER_SLOTS} slots; a clip slot is left out"
                        ));
                        continue;
                    }
                    launcher.columns.push(LauncherColumn { track, slots: vec![Slot::default(); scene_nodes.len()] });
                }
                let Some(column) = launcher.columns.iter_mut().find(|c| c.track == track) else { continue };
                let Some(target) = column.slots.get_mut(index) else { continue };
                target.has_stop = slot.attribute("hasStop").and_then(xml_bool).unwrap_or(false);
                if let Some(clip) = child(slot, "Clip") {
                    let unit = time_unit(slot, units);
                    target.clip = self.clip(clip, unit, Some(track), tempo);
                }
            }
        }
        launcher
    }

    /// Tempo points in time order. A point in seconds is converted with the tempo segments
    /// before it, not with the start tempo alone, so a change after another change lands on the
    /// beat its time names.
    fn tempo_points(&mut self, points: Node, base: &Transport) -> Vec<(f64, f64, bool)> {
        let unit = Time::read(points.attribute("timeUnit"));
        let mut raw = Vec::new();
        for node in points.children().filter(Node::is_element) {
            if raw.len() >= MAX_POINTS {
                self.warn(format!("more than {MAX_POINTS} tempo points; the rest are left out"));
                break;
            }
            if !matches!(node.tag_name().name(), "RealPoint" | "Point") {
                continue;
            }
            let (Some(time), Some(value)) = (number(node, "time"), number(node, "value")) else { continue };
            raw.push((time, value, node.attribute("interpolation") == Some("linear")));
        }
        raw.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut probe = base.clone();
        let mut converted = Vec::with_capacity(raw.len());
        let mut previous_linear = false;
        for (time, value, linear) in raw {
            let beat = position(time, unit, &probe.tempo_map(1.0));
            converted.push((beat, value, linear));
            if beat <= 0.0 {
                if valid_bpm(value) {
                    probe.tempo_bpm = value;
                }
                previous_linear = linear;
            } else if valid_bpm(value) {
                probe.tempo_changes.push(TempoPoint { beat, bpm: value, ramp: previous_linear });
                previous_linear = linear;
            }
        }
        converted
    }

    /// Every point of a `Points` timeline, in time order, as `(beat, value, interpolation was
    /// linear)`.
    fn sorted_points(&mut self, points: Node, tempo: &suhina_model::TempoMap, time: Time) -> Vec<(f64, f64, bool)> {
        let unit = time_unit(points, time);
        let mut raw = Vec::new();
        for node in points.children().filter(Node::is_element) {
            if raw.len() >= MAX_POINTS {
                self.warn(format!("more than {MAX_POINTS} automation points in a timeline; the rest are left out"));
                break;
            }
            let Some(at) = number(node, "time").map(|t| position(t, unit, tempo)) else { continue };
            let value = match node.tag_name().name() {
                "RealPoint" | "Point" => number(node, "value"),
                "BoolPoint" | "EnumPoint" | "IntegerPoint" => node.attribute("value").and_then(parameter_value),
                other => {
                    self.warn(format!("automation point {other} is not understood; left out"));
                    None
                }
            };
            let Some(value) = value else { continue };
            let linear = node.attribute("interpolation") == Some("linear");
            raw.push((at, value, linear));
        }
        raw.sort_by(|a, b| a.0.total_cmp(&b.0));
        raw
    }

    fn points(&mut self, node: Node, tempo: &suhina_model::TempoMap, time: Time) {
        let Some(target) = child(node, "Target") else { return };
        let Some(parameter) = target.attribute("parameter") else {
            if target.attribute("expression").is_some() {
                self.warn("note expression automation is not imported yet");
            }
            return;
        };
        let raw = self.sorted_points(node, tempo, time);
        if raw.is_empty() {
            return;
        }
        let unit = node.attribute("unit").map(|unit| Unit::read(Some(unit)));
        let mut points = Vec::with_capacity(raw.len());
        for (index, (at, value, _)) in raw.iter().enumerate() {
            if index > 0
                && !raw[index - 1].2
                && let Some((_, previous, _)) = raw.get(index - 1)
            {
                points.push((*at, *previous));
            }
            points.push((*at, *value));
        }
        self.pending.push(PendingPoints { target: parameter.to_string(), unit, points });
    }

    fn apply_points(&mut self, channels: &mut [Channel]) {
        let pending = std::mem::take(&mut self.pending);
        for block in pending {
            let Some(owner) = self.param_owners.get(&block.target).cloned() else {
                self.warn(format!("automation for unknown parameter {:?} skipped", block.target));
                continue;
            };
            let mut points: Vec<AutomationPoint> = match &owner {
                ParamOwner::Mixer { param, unit, min, max, .. } => {
                    let unit = block.unit.as_ref().unwrap_or(unit);
                    block
                        .points
                        .iter()
                        .map(|(beat, value)| AutomationPoint {
                            beat: *beat,
                            value: match param.as_str() {
                                "pan" => pan_from_value(*value, unit, *min, *max),
                                "volume" => linear_value(*value, unit, *min, *max),
                                "mute" => {
                                    if *value != 0.0 {
                                        1.0
                                    } else {
                                        0.0
                                    }
                                }
                                _ => *value,
                            },
                            curve: automation::Curve::STRAIGHT,
                        })
                        .collect()
                }
                ParamOwner::Device { unit, min, max, plain, .. } => {
                    // A timeline's explicit unit wins over the parameter element's unit; the
                    // element's unit is the fallback for a timeline that does not name one.
                    let unit = block.unit.as_ref().unwrap_or(unit);
                    block
                        .points
                        .iter()
                        .map(|(beat, value)| AutomationPoint {
                            beat: *beat,
                            value: if *plain { *value } else { device_value(*value, unit, *min, *max) },
                            curve: automation::Curve::STRAIGHT,
                        })
                        .collect()
                }
            };
            if points.len() > automation::MAX_POINTS {
                self.warn(format!(
                    "automation for {:?} has more than {} points; the rest are left out",
                    block.target,
                    automation::MAX_POINTS
                ));
                points.truncate(automation::MAX_POINTS);
            }
            match owner {
                ParamOwner::Mixer { channel, param, .. } => {
                    if let Some(found) = channels.iter_mut().find(|c| c.id == channel) {
                        push_lane(&mut found.automation, param, points);
                    }
                }
                ParamOwner::Device { channel, index, param, .. } => {
                    if let Some(found) = channels.iter_mut().find(|c| c.id == channel)
                        && let Some(device) = found.devices.get_mut(index)
                    {
                        push_lane(&mut device.automation, param, points);
                    }
                }
            }
        }
    }
}

impl<'c> Reader<'c> {
    fn real_value(&mut self, node: Node) -> Option<f64> {
        Some(linear_value(
            number(node, "value")?,
            &Unit::read(node.attribute("unit")),
            number(node, "min"),
            number(node, "max"),
        ))
    }

    fn pan_value(&mut self, node: Node) -> Option<f64> {
        let value = number(node, "value")?;
        let unit = Unit::read(node.attribute("unit"));
        Some(pan_from_value(value, &unit, number(node, "min"), number(node, "max")))
    }
}

fn pan_from_value(value: f64, unit: &Unit, min: Option<f64>, max: Option<f64>) -> f64 {
    match unit {
        // The writer's normalized pan puts the center at 0.5; the model's center is 0.
        Unit::Normalized => {
            let min = min.unwrap_or(0.0);
            let max = max.unwrap_or(1.0);
            let share = if max > min { (value - min) / (max - min) } else { value };
            (share * 2.0 - 1.0).clamp(-1.0, 1.0)
        }
        _ => value.clamp(-1.0, 1.0),
    }
}

fn push_lane(lanes: &mut Vec<AutomationLane>, param: String, points: Vec<AutomationPoint>) {
    lanes.retain(|lane| lane.param != param);
    lanes.push(AutomationLane { param, points: points.into(), enabled: true });
}

fn device_value(value: f64, unit: &Unit, min: Option<f64>, max: Option<f64>) -> f64 {
    match (unit, min, max) {
        (Unit::Normalized, _, _) => value,
        (_, Some(min), Some(max)) if max > min => (value - min) / (max - min),
        _ => value,
    }
}

/// A real value in linear terms.
fn linear_value(value: f64, unit: &Unit, min: Option<f64>, max: Option<f64>) -> f64 {
    match unit {
        Unit::Linear => value,
        Unit::Decibel => db_to_gain(value),
        Unit::Percent => value / 100.0,
        Unit::Normalized => {
            let min = min.unwrap_or(0.0);
            let max = max.unwrap_or(1.0);
            min + value * (max - min)
        }
        Unit::Other(_) => value,
    }
}

fn parameter_value(text: &str) -> Option<f64> {
    match text {
        "true" => Some(1.0),
        "false" => Some(0.0),
        other => parse_number(other),
    }
}

/// Where a position in `unit` is in beats.
fn position(value: f64, unit: Time, tempo: &suhina_model::TempoMap) -> f64 {
    match unit {
        Time::Beats => value,
        Time::Seconds => tempo.beat_at(value),
    }
}

/// Where a length in `unit` beginning at `at` beats ends, in beats.
fn length_in_beats(value: f64, unit: Time, tempo: &suhina_model::TempoMap, at: f64) -> f64 {
    match unit {
        Time::Beats => value,
        Time::Seconds => tempo.beat_at(tempo.time_at(at) + value) - at,
    }
}

/// The length in beats of a span in `unit` ending at `at` beats, converted backward.
fn length_in_beats_before(value: f64, unit: Time, tempo: &suhina_model::TempoMap, at: f64) -> f64 {
    match unit {
        Time::Beats => value,
        Time::Seconds => at - tempo.beat_at(tempo.time_at(at) - value),
    }
}

/// Keeps an element Suhina cannot play, so a native save does not lose it.
fn retain_xml(node: Node, key: &str, extensions: &mut Extensions) {
    let text = node.document().input_text();
    extensions.0.push(suhina_model::Extension {
        format: "dawproject".into(),
        key: key.into(),
        data: text.get(node.range()).unwrap_or_default().as_bytes().to_vec(),
    });
}

fn time_unit(node: Node, inherited: Time) -> Time {
    node.attribute("timeUnit").map(|u| Time::read(Some(u))).unwrap_or(inherited)
}

/// The unit of a clip's content positions (`playStart`, `playStop`, `loopStart`, `loopEnd`).
fn content_unit(node: Node, inherited: Time) -> Time {
    node.attribute("contentTimeUnit").map(|u| Time::read(Some(u))).unwrap_or(inherited)
}

/// The unit of a clip's fades, which may differ from both its placement and its content.
fn fade_unit(node: Node, inherited: Time) -> Time {
    node.attribute("fadeTimeUnit").map(|u| Time::read(Some(u))).unwrap_or(inherited)
}

fn lane_target(node: Node, tracks: &HashMap<String, TrackId>) -> Option<TrackId> {
    node.attribute("track").and_then(|id| tracks.get(id).copied())
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|n| n.has_tag_name(name))
}

fn number(node: Node, attribute: &str) -> Option<f64> {
    node.attribute(attribute).and_then(parse_number)
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

fn bool_of(node: Node) -> Option<bool> {
    node.attribute("value").and_then(xml_bool)
}

/// An XML Schema boolean: `true`/`false` and the numeric `1`/`0` spellings.
fn xml_bool(text: &str) -> Option<bool> {
    match text.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn signature_of(node: Node) -> Option<(u8, u8)> {
    let numerator = node.attribute("numerator")?.parse::<u8>().ok()?;
    let denominator = node.attribute("denominator")?.parse::<u8>().ok()?;
    let signature = TimeSignature { numerator, denominator };
    signature.is_valid().then_some((numerator, denominator))
}

fn parse_color(text: &str) -> Option<suhina_model::Rgb> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some(suhina_model::Rgb(channel(0)?, channel(2)?, channel(4)?))
}

/// The most scenes a launcher of `columns` tracks may keep within the slot cap.
fn launcher_scene_limit(columns: usize) -> usize {
    (MAX_LAUNCHER_SLOTS / columns.max(1)).max(1)
}

/// A VST3 class id as the 32 upper-case hex digits the model stores.
fn vst3_id(text: &str) -> String {
    text.chars().filter(|c| *c != '-').collect::<String>().to_ascii_uppercase()
}

fn find_master<'a, 'input>(structure: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    structure.children().filter(|n| n.is_element()).find_map(|node| match node.tag_name().name() {
        "Track" => node.children().find(|c| c.has_tag_name("Channel") && c.attribute("role") == Some("master")),
        "Channel" if node.attribute("role") == Some("master") => Some(node),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launcher_scene_limit_bounds_the_grid() {
        assert_eq!(launcher_scene_limit(0), MAX_LAUNCHER_SLOTS);
        assert_eq!(launcher_scene_limit(1), MAX_LAUNCHER_SLOTS);
        assert_eq!(launcher_scene_limit(10_000), 100);
        assert!(launcher_scene_limit(10_000).saturating_mul(10_000) <= MAX_LAUNCHER_SLOTS);
    }
}
