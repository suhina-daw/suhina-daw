// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes the Suhina project model as a Live Set (`.als`): the mirror of the reader in `lib.rs`.
//! Everything the reader reads is written so that reading the set back gives the same project;
//! what a Live Set has no place for is left out and listed in [`Written::warnings`]
//! (`docs/spec/als-format.md` › Writing a Live Set).

use std::io::Write;
use std::path::Path;

use suhina_model::{
    AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipAudio, ClipContent, Device, DeviceGroup, DeviceKind,
    LaneData, MACROS, Project, StretchMode, Track, WarpMarker,
};

use crate::AlsError;
use crate::write_devices::{live_device, write_builtin};
use crate::xml::{Xml, hex};

/// The version attributes the writer puts on `<Ableton>`: those of the Live release the format
/// spec was observed with (Live 12.4.6).
const MAJOR_VERSION: &str = "5";
const MINOR_VERSION: &str = "12.0_12402";
/// The time Live gives an envelope's default event, "before everything".
const BEFORE_EVERYTHING: &str = "-63072000";
/// A send turned all the way down: Live stores "−∞" as −70 dB.
const SEND_OFF: f64 = 0.000_316_227_757_1;
/// Live's track ids start here; they only need to be unique in the set.
const FIRST_TRACK_ID: usize = 8;

/// A written Live Set and what it could not hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub xml: String,
    /// What was left out or changed, one line each, for the person who saved.
    pub warnings: Vec<String>,
}

/// Where the writer learns a sample file's length in frames and its sample rate, by the path the
/// project stores (relative to the set's folder, or absolute). A sampler's start, end and slices
/// are fractions of the file, which Live keeps in frames.
pub type SampleProbe<'a> = &'a dyn Fn(&str) -> Option<(f64, f64)>;

/// Writes `project` as Live Set XML, without knowing any sample file's length.
pub fn write_xml(project: &Project) -> Written {
    write_xml_with(project, &|_| None)
}

/// Writes `project` as Live Set XML; `probe` gives sample files' lengths.
pub fn write_xml_with(project: &Project, probe: SampleProbe) -> Written {
    let mut writer = Writer { p: project, x: Xml::at_depth(2), warnings: Warnings::default(), probe };
    let xml = writer.live_set();
    Written { xml, warnings: writer.warnings.finish() }
}

/// Writes `project` as a gzip-compressed Live Set to `out`; returns the warnings.
pub fn write_gzip(project: &Project, probe: SampleProbe, out: impl Write) -> std::io::Result<Vec<String>> {
    let written = write_xml_with(project, probe);
    let mut encoder = flate2::write::GzEncoder::new(out, flate2::Compression::default());
    encoder.write_all(written.xml.as_bytes())?;
    encoder.finish()?;
    Ok(written.warnings)
}

/// Writes `project` to the `.als` file `path`, through a temporary file beside it so a failed
/// write leaves an older file whole. Returns the warnings.
pub fn write_file(path: &Path, project: &Project, probe: SampleProbe) -> Result<Vec<String>, AlsError> {
    let name = path.file_name().ok_or_else(|| AlsError::Io(std::io::Error::other("no file name")))?;
    let mut temporary = name.to_os_string();
    temporary.push(".part");
    let temporary = path.with_file_name(temporary);
    let result = (|| {
        let file = std::fs::File::create(&temporary)?;
        let mut buffered = std::io::BufWriter::new(file);
        let warnings = write_gzip(project, probe, &mut buffered)?;
        buffered.into_inner().map_err(std::io::IntoInnerError::into_error)?.sync_all()?;
        std::fs::rename(&temporary, path)?;
        Ok(warnings)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(AlsError::Io)
}

/// Warnings, each said once with how often it came up.
#[derive(Default)]
struct Warnings(Vec<(String, usize)>);

impl Warnings {
    fn push(&mut self, message: impl Into<String>) {
        let message = message.into();
        match self.0.iter_mut().find(|(m, _)| *m == message) {
            Some((_, count)) => *count += 1,
            None => self.0.push((message, 1)),
        }
    }

    fn finish(self) -> Vec<String> {
        self.0.into_iter().map(|(m, n)| if n > 1 { format!("{m} ({n} times)") } else { m }).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Midi,
    Audio,
    Group,
    Return,
}

impl Kind {
    fn element(self) -> &'static str {
        match self {
            Self::Midi => "MidiTrack",
            Self::Audio => "AudioTrack",
            Self::Group => "GroupTrack",
            Self::Return => "ReturnTrack",
        }
    }
}

/// A track as it goes into the set: its kind there and its Live id.
struct Entry<'p> {
    track: &'p Track,
    channel: Option<&'p Channel>,
    kind: Kind,
    live_id: usize,
}

struct Writer<'p> {
    p: &'p Project,
    x: Xml,
    warnings: Warnings,
    probe: SampleProbe<'p>,
}

impl<'p> Writer<'p> {
    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message);
    }

    fn live_set(&mut self) -> String {
        let p = self.p;
        let entries = self.entries();
        let returns: Vec<ChannelId> =
            entries.iter().filter(|e| e.kind == Kind::Return).filter_map(|e| e.channel.map(|c| c.id)).collect();
        let scenes = p.launcher.scenes.len();
        self.project_losses();

        // The main track takes the lowest automation target ids, as in the sets Live makes, and
        // is put after the tracks.
        self.main_track(scenes);
        self.prehear_track();
        let main = self.x.take();
        self.x.open("Tracks", &[]);
        for entry in &entries {
            self.track(entry, &entries, &returns, scenes);
        }
        self.x.close("Tracks");
        self.x.raw(&main);
        self.sends_pre(&returns);
        self.scenes();
        self.locators();
        self.transport();

        let body = std::mem::replace(&mut self.x, Xml::new());
        let next_pointee = body.next_pointee();
        let mut head = Xml::new();
        head.raw("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        head.open(
            "Ableton",
            &[
                ("MajorVersion", MAJOR_VERSION),
                ("MinorVersion", MINOR_VERSION),
                ("SchemaChangeCount", "1"),
                ("Creator", "Suhina"),
                ("Revision", ""),
            ],
        );
        head.open("LiveSet", &[]);
        head.value("NextPointeeId", next_pointee);
        head.raw(&body.into_string());
        head.close("LiveSet");
        head.close("Ableton");
        head.into_string()
    }

    /// The tracks in the order Live lists them: every track but the returns in the project's
    /// order, then the return tracks, which Live keeps last.
    fn entries(&mut self) -> Vec<Entry<'p>> {
        let p = self.p;
        let mut entries = Vec::new();
        let mut returns = Vec::new();
        for track in &p.tracks {
            let channel = track.channel.and_then(|c| p.channel(c));
            let role = channel.map(|c| c.role);
            let kind = match role {
                Some(ChannelRole::Effect) => Kind::Return,
                Some(ChannelRole::Submix) => Kind::Group,
                Some(ChannelRole::Master) => {
                    self.warn(format!("track {}: plays as the main output; left out", track.name));
                    continue;
                }
                _ if track.folder || p.tracks.iter().any(|t| t.parent == Some(track.id)) => Kind::Group,
                _ if track.content.notes => {
                    if track.content.audio {
                        self.warn(format!(
                            "track {}: holds notes and audio; a Live track holds one, so its audio clips are left out",
                            track.name
                        ));
                    }
                    Kind::Midi
                }
                _ if track.content.audio => Kind::Audio,
                _ if channel.is_some_and(|c| c.devices.iter().any(is_instrument)) => Kind::Midi,
                _ => Kind::Audio,
            };
            if kind == Kind::Return {
                returns.push((track, channel, kind));
            } else {
                entries.push((track, channel, kind));
            }
        }
        entries
            .into_iter()
            .chain(returns)
            .enumerate()
            .map(|(i, (track, channel, kind))| Entry { track, channel, kind, live_id: FIRST_TRACK_ID + i })
            .collect()
    }

    /// The project's parts a Live Set has no place for.
    fn project_losses(&mut self) {
        let p = self.p;
        if !p.controller_mappings.is_empty() {
            self.warn("controller mappings are left out: a Live Set keeps its own MIDI and key mappings");
        }
        if !p.arrangement.takes.is_empty() {
            self.warn("take lanes (comping) are left out; the comped clips are written");
        }
        if p.crossfader.0 != suhina_model::Crossfader::default().0
            || p.tracks.iter().any(|t| t.crossfade_assign != Default::default())
        {
            self.warn("the crossfader and its A/B assigns are left out");
        }
        if p.default_scale.is_some() {
            self.warn("the project's scale is left out; clips keep their own scales");
        }
        if p.transport.swing != 0.0 {
            self.warn("the project's swing is left out");
        }
        if p.tracks.iter().any(|t| t.color.is_some()) {
            self.warn("track colors are left out");
        }
        for scene in &p.launcher.scenes {
            if scene.time_signature.is_some() {
                self.warn(format!("scene {:?}: its time signature is left out", scene.name));
            }
        }
    }

    fn track(&mut self, entry: &Entry, entries: &[Entry], returns: &[ChannelId], scenes: usize) {
        let track = entry.track;
        let element = entry.kind.element();
        self.x.open(element, &[("Id", &entry.live_id.to_string())]);
        self.x.open("Name", &[]);
        self.x.value("EffectiveName", track.name.as_str());
        self.x.value("UserName", track.name.as_str());
        self.x.close("Name");
        let parent = track.parent.and_then(|p| entries.iter().find(|e| e.track.id == p && e.kind == Kind::Group));
        if track.parent.is_some() && parent.is_none() {
            self.warn(format!("track {}: its group is not a group track in Live; moved out of it", track.name));
        }
        self.x.value("TrackGroupId", parent.map_or(-1, |p| p.live_id as i64));
        if entry.kind == Kind::Group {
            // A group track's launch buttons, one per scene (without them Live 12.4.16 crashed
            // after loading the set).
            self.x.open("Slots", &[]);
            for scene in 0..scenes {
                self.x.empty("GroupTrackSlot", &[("Id", &scene.to_string())]);
            }
            self.x.close("Slots");
        }

        self.x.open("DeviceChain", &[]);
        let group_channel = parent.and_then(|p| p.channel).map(|c| c.id);
        let output = match entry.channel.and_then(|c| c.output) {
            None => "AudioOut/Main",
            Some(out) if Some(out) == group_channel => "AudioOut/GroupTrack",
            Some(_) => {
                self.warn(format!(
                    "track {}: its output is not its group or the main output; Live gets the main output",
                    track.name
                ));
                "AudioOut/Main"
            }
        };
        self.x.open("AudioOutputRouting", &[]);
        self.x.value("Target", output);
        self.x.close("AudioOutputRouting");
        match entry.channel {
            Some(channel) => {
                let name = track.name.clone();
                self.mixer(channel, &name, returns, true);
            }
            None => {
                self.x.open("Mixer", &[]);
                self.x.close("Mixer");
            }
        }

        let columns = self.p.launcher.columns.iter().find(|c| c.track == track.id);
        if matches!(entry.kind, Kind::Midi | Kind::Audio) {
            self.x.open("MainSequencer", &[]);
            self.x.open("ClipSlotList", &[]);
            for scene in 0..scenes {
                let slot = columns.and_then(|c| c.slots.get(scene));
                self.x.open("ClipSlot", &[("Id", &scene.to_string())]);
                self.x.open("ClipSlot", &[]);
                match slot.and_then(|s| s.clip.as_ref()) {
                    Some(clip) => {
                        self.x.open("Value", &[]);
                        self.clip(clip, false, entry.kind, &track.name);
                        self.x.close("Value");
                    }
                    None => self.x.empty("Value", &[]),
                }
                self.x.close("ClipSlot");
                self.x.value("HasStop", slot.is_none_or(|s| s.has_stop));
                self.x.close("ClipSlot");
            }
            self.x.close("ClipSlotList");
            let timeable = if entry.kind == Kind::Midi { "ClipTimeable" } else { "Sample" };
            self.x.open(timeable, &[]);
            self.x.open("ArrangerAutomation", &[]);
            self.x.open("Events", &[]);
            let lanes: Vec<&Clip> =
                self.p.arrangement.lanes.iter().filter(|l| l.track == Some(track.id)).flat_map(|l| &l.clips).collect();
            let mut clips = lanes;
            clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            for clip in clips {
                self.clip(clip, true, entry.kind, &track.name);
            }
            self.x.close("Events");
            self.x.close("ArrangerAutomation");
            self.x.close(timeable);
            self.x.close("MainSequencer");
            self.x.open("FreezeSequencer", &[]);
            self.empty_slots(scenes);
            self.x.close("FreezeSequencer");
        } else if entry.kind == Kind::Return {
            // A return track holds no clips, but Live 12.4.16 crashed after loading a set whose
            // return tracks had no main sequencer: empty slots and an empty arrangement.
            self.x.open("MainSequencer", &[]);
            self.empty_slots(scenes);
            self.x.open("Sample", &[]);
            self.x.open("ArrangerAutomation", &[]);
            self.x.empty("Events", &[]);
            self.x.close("ArrangerAutomation");
            self.x.close("Sample");
            self.x.close("MainSequencer");
            self.x.open("FreezeSequencer", &[]);
            self.empty_slots(scenes);
            self.x.close("FreezeSequencer");
        }
        if !matches!(entry.kind, Kind::Midi | Kind::Audio)
            && columns.is_some_and(|c| c.slots.iter().any(|s| s.clip.is_some()))
        {
            self.warn(format!(
                "track {}: a group or return track holds no clips in Live; its clips are left out",
                track.name
            ));
        }
        if self.p.arrangement.lanes.iter().any(|l| l.track == Some(track.id) && !l.clips.is_empty())
            && !matches!(entry.kind, Kind::Midi | Kind::Audio)
        {
            self.warn(format!(
                "track {}: a group or return track holds no arrangement clips in Live; they are left out",
                track.name
            ));
        }

        self.x.open("DeviceChain", &[]);
        self.x.open("Devices", &[]);
        if let Some(channel) = entry.channel {
            let name = track.name.clone();
            self.devices(&channel.devices, entry.kind == Kind::Midi, &name, 0);
        }
        self.x.close("Devices");
        self.x.close("DeviceChain");
        self.x.close("DeviceChain");
        self.x.close(element);
    }

    fn empty_slots(&mut self, scenes: usize) {
        self.x.open("ClipSlotList", &[]);
        for scene in 0..scenes {
            self.x.open("ClipSlot", &[("Id", &scene.to_string())]);
            self.x.open("ClipSlot", &[]);
            self.x.empty("Value", &[]);
            self.x.close("ClipSlot");
            self.x.value("HasStop", true);
            self.x.close("ClipSlot");
        }
        self.x.close("ClipSlotList");
    }

    /// A channel's mixer: volume, pan, its on switch and its sends, one per return track.
    fn mixer(&mut self, channel: &Channel, name: &str, returns: &[ChannelId], sends: bool) {
        self.x.open("Mixer", &[]);
        if sends {
            self.x.open("Sends", &[]);
            for (i, target) in returns.iter().enumerate() {
                let level =
                    channel.sends.iter().find(|s| s.target == *target).map_or(SEND_OFF, |s| s.level.max(SEND_OFF));
                self.x.open("TrackSendHolder", &[("Id", &i.to_string())]);
                self.x.manual("Send", level);
                self.x.close("TrackSendHolder");
            }
            self.x.close("Sends");
            for send in &channel.sends {
                if !returns.contains(&send.target) {
                    self.warn(format!("{name}: a send to a channel that is not a return track is left out"));
                }
                if !send.pre_fader
                    && self.p.channels.iter().flat_map(|c| &c.sends).any(|s| s.target == send.target && s.pre_fader)
                {
                    self.warn(format!(
                        "{name}: Live takes all sends to one return before or after the fader; this post-fader send becomes pre-fader"
                    ));
                }
            }
        }
        self.x.manual("Speaker", !channel.mute);
        self.x.manual("Pan", channel.pan);
        self.x.manual("Volume", channel.volume);
        self.x.close("Mixer");
        if channel.solo || channel.cue {
            self.warn(format!("{name}: solo and cue are left out"));
        }
        if !channel.automation.is_empty() {
            self.warn(format!("{name}: mixer automation is left out (the Live Set reader reads none yet)"));
        }
    }

    fn main_track(&mut self, scenes: usize) {
        let p = self.p;
        let main = p.channels.iter().find(|c| c.role == ChannelRole::Master);
        let tempo_id = self.x.pointee();
        let signature_id = self.x.pointee();
        self.x.open("MainTrack", &[]);
        self.x.open("AutomationEnvelopes", &[]);
        self.x.open("Envelopes", &[]);
        self.tempo_envelope(tempo_id);
        self.signature_envelope(signature_id);
        self.x.close("Envelopes");
        self.x.close("AutomationEnvelopes");
        self.x.open("DeviceChain", &[]);
        self.x.open("Mixer", &[]);
        if let Some(main) = main {
            self.x.manual("Speaker", !main.mute);
            self.x.manual("Pan", main.pan);
            self.x.manual("Volume", main.volume);
        }
        let tempo = p.transport.tempo_bpm;
        self.parameter("Tempo", &tempo.to_string(), tempo_id, true);
        let code = signature_code(p.transport.time_signature);
        self.parameter("TimeSignature", &code.to_string(), signature_id, false);
        self.x.close("Mixer");
        // The main track's slots (its scene launch buttons) are in an audio sequencer inside
        // its freeze sequencer. Without them Live 12.4.16 refused the set ("Slot count
        // mismatch"); with them in a main sequencer instead it crashed after loading it.
        self.x.open("FreezeSequencer", &[]);
        self.x.open("AudioSequencer", &[("Id", "0")]);
        self.empty_slots(scenes);
        self.x.close("AudioSequencer");
        self.x.close("FreezeSequencer");
        self.x.open("DeviceChain", &[]);
        self.x.open("Devices", &[]);
        if let Some(main) = main {
            self.devices(&main.devices, false, "Main", 0);
            if !main.automation.is_empty() {
                self.warn("Main: mixer automation is left out (the Live Set reader reads none yet)");
            }
        }
        self.x.close("Devices");
        self.x.close("DeviceChain");
        self.x.close("DeviceChain");
        self.x.close("MainTrack");
        if p.channels
            .iter()
            .any(|c| c.role == ChannelRole::Regular && !p.tracks.iter().any(|t| t.channel == Some(c.id)))
        {
            self.warn("channels without a track are left out");
        }
    }

    /// The preview ("pre-hear") track every set has: a mixer at its defaults and no devices.
    /// Its values have no automation targets: Live 12.4.16 crashed after loading sets whose
    /// pre-hear track had none at all, and sets whose pre-hear mixer had targets of its own.
    fn prehear_track(&mut self) {
        self.x.open("PreHearTrack", &[]);
        self.x.open("DeviceChain", &[]);
        self.x.open("Mixer", &[]);
        self.x.empty("Sends", &[]);
        for (name, value) in [("Speaker", "true"), ("Pan", "0"), ("Volume", "1")] {
            self.x.open(name, &[]);
            self.x.value("Manual", value);
            self.x.close(name);
        }
        self.x.close("Mixer");
        self.x.open("DeviceChain", &[]);
        self.x.empty("Devices", &[]);
        self.x.close("DeviceChain");
        self.x.close("DeviceChain");
        self.x.close("PreHearTrack");
    }

    /// A main-track parameter with a given automation target id; a continuous one (the tempo)
    /// also gets a modulation target.
    fn parameter(&mut self, name: &str, value: &str, id: u64, continuous: bool) {
        self.x.open(name, &[]);
        self.x.value("Manual", value);
        self.x.empty("AutomationTarget", &[("Id", &id.to_string())]);
        if continuous {
            let modulation = self.x.pointee();
            self.x.empty("ModulationTarget", &[("Id", &modulation.to_string())]);
        }
        self.x.close(name);
    }

    /// The tempo envelope: the start tempo as its default event, then each change. A step is a
    /// breakpoint at the time of the one before; a ramp glides from the breakpoint before.
    fn tempo_envelope(&mut self, id: u64) {
        let t = &self.p.transport;
        self.x.open("AutomationEnvelope", &[("Id", "0")]);
        self.x.open("EnvelopeTarget", &[]);
        self.x.value("PointeeId", id);
        self.x.close("EnvelopeTarget");
        self.x.open("Automation", &[]);
        self.x.open("Events", &[]);
        let mut n = 0usize;
        let mut event = |x: &mut Xml, time: &str, bpm: f64| {
            x.with_id("FloatEvent", n, &[("Time", time), ("Value", &bpm.to_string())]);
            n += 1;
        };
        event(&mut self.x, BEFORE_EVERYTHING, t.tempo_bpm);
        let mut held = t.tempo_bpm;
        let mut last_time: Option<f64> = None;
        for change in t.tempo_changes.iter() {
            let time = change.beat.to_string();
            // A step after an earlier breakpoint: hold the tempo up to it, then jump.
            if !change.ramp && last_time.is_some_and(|l| l < change.beat) {
                event(&mut self.x, &time, held);
            }
            event(&mut self.x, &time, change.bpm);
            held = change.bpm;
            last_time = Some(change.beat);
        }
        self.x.close("Events");
        self.x.close("Automation");
        self.x.close("AutomationEnvelope");
    }

    /// The time-signature envelope: the start signature as the default event, then each change
    /// on the first beat of its bar.
    fn signature_envelope(&mut self, id: u64) {
        let t = &self.p.transport;
        let meter = t.meter();
        self.x.open("AutomationEnvelope", &[("Id", "1")]);
        self.x.open("EnvelopeTarget", &[]);
        self.x.value("PointeeId", id);
        self.x.close("EnvelopeTarget");
        self.x.open("Automation", &[]);
        self.x.open("Events", &[]);
        let start = signature_code(t.time_signature).to_string();
        self.x.with_id("EnumEvent", 0, &[("Time", BEFORE_EVERYTHING), ("Value", &start)]);
        for (i, change) in t.time_signature_changes.iter().enumerate() {
            let beat = meter.bar_start(change.bar).to_string();
            let code = signature_code(change.time_signature).to_string();
            self.x.with_id("EnumEvent", i + 1, &[("Time", &beat), ("Value", &code)]);
        }
        self.x.close("Events");
        self.x.close("Automation");
        self.x.close("AutomationEnvelope");
    }

    /// Whether each return track's sends are taken before the fader: one switch per return in
    /// Live, in return order. Live 12.4.16 crashed opening a set with return tracks and no list.
    fn sends_pre(&mut self, returns: &[ChannelId]) {
        self.x.open("SendsPre", &[]);
        for (i, target) in returns.iter().enumerate() {
            let pre = self.p.channels.iter().flat_map(|c| &c.sends).any(|s| s.target == *target && s.pre_fader);
            self.x.empty("SendPreBool", &[("Id", &i.to_string()), ("Value", if pre { "true" } else { "false" })]);
        }
        self.x.close("SendsPre");
    }

    fn scenes(&mut self) {
        self.x.open("Scenes", &[]);
        for (i, scene) in self.p.launcher.scenes.iter().enumerate() {
            self.x.open("Scene", &[("Id", &i.to_string())]);
            self.x.value("Name", scene.name.as_str());
            self.x.value("Tempo", scene.tempo_bpm.unwrap_or(self.p.transport.tempo_bpm));
            self.x.value("IsTempoEnabled", scene.tempo_bpm.is_some());
            self.x.close("Scene");
        }
        self.x.close("Scenes");
    }

    fn locators(&mut self) {
        self.x.open("Locators", &[]);
        self.x.open("Locators", &[]);
        for (i, marker) in self.p.arrangement.markers.iter().enumerate() {
            self.x.open("Locator", &[("Id", &i.to_string())]);
            self.x.value("Time", marker.beat);
            self.x.value("Name", marker.name.as_str());
            self.x.close("Locator");
        }
        self.x.close("Locators");
        self.x.close("Locators");
    }

    fn transport(&mut self) {
        let t = &self.p.transport;
        self.x.open("Transport", &[]);
        if let Some(range) = t.loop_range {
            self.x.value("LoopOn", t.loop_enabled);
            self.x.value("LoopStart", range.start);
            self.x.value("LoopLength", range.end - range.start);
        }
        self.x.close("Transport");
    }

    /// One clip: its content written into it, since every Live clip holds its own.
    fn clip(&mut self, clip: &Clip, arrangement: bool, kind: Kind, track: &str) {
        let Some(content) = self.p.content(clip.content) else {
            self.warn(format!("track {track}: a clip without content is left out"));
            return;
        };
        let wanted_notes = kind == Kind::Midi;
        let lane = content.lanes.iter().find(|l| matches!(l.data, LaneData::Notes(_)) == wanted_notes);
        let Some(lane) = lane else {
            self.warn(format!(
                "track {track}: clip {:?} holds no {} for a Live {} track; left out",
                content.name,
                if wanted_notes { "notes" } else { "audio" },
                if wanted_notes { "MIDI" } else { "audio" }
            ));
            return;
        };
        if content.lanes.len() > 1 {
            self.warn(format!("track {track}: clip {:?}: only its first lane is written", content.name));
        }
        self.clip_losses(clip, track);
        let audio = matches!(lane.data, LaneData::Audio(_));
        // An unwarped audio clip keeps its loop fields in seconds.
        let per_beat = if audio && !clip.audio.warped { 60.0 / self.p.transport.tempo_bpm } else { 1.0 };
        let (loop_on, loop_start, loop_end, start_relative) = match clip.loop_range {
            Some(range) if !(audio && !clip.audio.warped) => (true, range.start, range.end, clip.offset - range.start),
            Some(_) => {
                self.warn(format!("track {track}: an unwarped audio clip cannot loop in Live; written unlooped"));
                (false, clip.offset, clip.offset + clip.length, 0.0)
            }
            // Unlooped, the loop end is the end marker. On the arrangement the clip's extent
            // gives its length, so the marker can stay at the content's end.
            None if arrangement => (false, clip.offset, content.length.max(clip.offset + clip.length), 0.0),
            None => (false, clip.offset, clip.offset + clip.length, 0.0),
        };
        let element = if audio { "AudioClip" } else { "MidiClip" };
        let time = if arrangement { clip.start } else { 0.0 };
        self.x.open(element, &[("Id", "0"), ("Time", &time.to_string())]);
        let (current_start, current_end) =
            if arrangement { (clip.start, clip.start + clip.length) } else { (loop_start, loop_end) };
        self.x.value("CurrentStart", current_start);
        self.x.value("CurrentEnd", current_end);
        self.x.open("Loop", &[]);
        self.x.value("LoopStart", loop_start * per_beat);
        self.x.value("LoopEnd", loop_end * per_beat);
        self.x.value("StartRelative", start_relative * per_beat);
        self.x.value("LoopOn", loop_on);
        // The reader takes `OutMarker` in beats whether or not the clip is warped.
        self.x.value("OutMarker", content.length.max(loop_end));
        self.x.value("HiddenLoopStart", loop_start * per_beat);
        self.x.value("HiddenLoopEnd", loop_end * per_beat);
        self.x.close("Loop");
        self.x.value("Name", content.name.as_str());
        self.x.value("Disabled", !clip.enabled);
        match &lane.data {
            LaneData::Notes(notes) => self.notes(content, notes, track),
            LaneData::Audio(region) => self.audio(region, &clip.audio, track, &content.name),
        }
        self.x.close(element);
    }

    /// What a clip has that a Live clip does not get from this writer.
    fn clip_losses(&mut self, clip: &Clip, track: &str) {
        if clip.color.is_some() {
            self.warn(format!("track {track}: clip colors are left out"));
        }
        if clip.fade_in > 0.0 || clip.fade_out > 0.0 {
            self.warn(format!("track {track}: clip fades are left out"));
        }
        if clip.follow_action != Default::default() {
            self.warn(format!("track {track}: follow actions are left out"));
        }
        if clip.launch != Default::default() {
            self.warn(format!("track {track}: clip launch settings are left out"));
        }
        if clip.swing != Default::default() {
            self.warn(format!("track {track}: clip swing is left out"));
        }
        if clip.ara {
            self.warn(format!("track {track}: ARA editing of clips is left out"));
        }
    }

    fn notes(&mut self, content: &ClipContent, notes: &suhina_model::Notes, track: &str) {
        if let Some(scale) = content.scale
            && let Some(index) = crate::scale::live_scale_index(scale.mode)
        {
            self.x.value("IsInKey", true);
            self.x.open("ScaleInformation", &[]);
            self.x.value("Root", scale.root());
            self.x.value("Name", index);
            self.x.close("ScaleInformation");
        }
        let mut keys: Vec<u8> = notes.iter().map(|n| n.key).collect();
        keys.sort_unstable();
        keys.dedup();
        let mut lost_channels = false;
        let mut lost_ranges = false;
        self.x.open("Notes", &[]);
        self.x.open("KeyTracks", &[]);
        let mut note_id = 1usize;
        for (i, key) in keys.iter().enumerate() {
            self.x.open("KeyTrack", &[("Id", &i.to_string())]);
            self.x.open("Notes", &[]);
            let mut on_key: Vec<&suhina_model::Note> = notes.iter().filter(|n| n.key == *key).collect();
            on_key.sort_by(|a, b| a.time.total_cmp(&b.time));
            for note in on_key {
                lost_channels |= note.channel != 0;
                lost_ranges |= note.velocity_range != 0;
                let time = note.time.to_string();
                let duration = note.duration.to_string();
                let velocity = (f64::from(note.velocity) * 127.0).to_string();
                let release = (f64::from(note.release_velocity) * 127.0).to_string();
                let id = note_id.to_string();
                note_id += 1;
                let mut attrs = vec![
                    ("Time", time.as_str()),
                    ("Duration", duration.as_str()),
                    ("Velocity", velocity.as_str()),
                    ("OffVelocity", release.as_str()),
                    ("NoteId", id.as_str()),
                ];
                if note.muted {
                    attrs.push(("IsEnabled", "false"));
                }
                self.x.empty("MidiNoteEvent", &attrs);
            }
            self.x.close("Notes");
            self.x.value("MidiKey", *key);
            self.x.close("KeyTrack");
        }
        self.x.close("KeyTracks");
        self.x.close("Notes");
        if lost_channels {
            self.warn(format!("track {track}: notes' MIDI channels are left out"));
        }
        if lost_ranges {
            self.warn(format!("track {track}: notes' velocity ranges are left out"));
        }
        if content.scale.is_some_and(|s| crate::scale::live_scale_index(s.mode).is_none()) {
            self.warn(format!("track {track}: a clip scale Live does not list is left out"));
        }
    }

    fn audio(&mut self, region: &AudioRegion, audio: &ClipAudio, track: &str, name: &str) {
        self.sample_ref(region);
        let markers: Vec<WarpMarker> = if audio.warp_markers.is_empty() {
            // No markers: the file plays at its own speed from the content start.
            vec![
                WarpMarker { time: 0.0, audio_time: 0.0 },
                WarpMarker { time: self.p.transport.tempo_bpm / 60.0, audio_time: 1.0 },
            ]
        } else {
            audio.warp_markers.clone()
        };
        self.x.open("WarpMarkers", &[]);
        for (i, marker) in markers.iter().enumerate() {
            let sec = marker.audio_time.to_string();
            let beat = marker.time.to_string();
            self.x.with_id("WarpMarker", i, &[("SecTime", &sec), ("BeatTime", &beat)]);
        }
        self.x.close("WarpMarkers");
        if audio.stretch != StretchMode::Smooth && audio.warped {
            self.warn(format!(
                "track {track}: clip {name:?}: only Complex is written as a warp mode so far; the clip's {:?} mode becomes Complex",
                audio.stretch
            ));
        }
        self.x.value("WarpMode", 4);
        self.x.value("IsWarped", audio.warped);
        self.x.value("SampleVolume", audio.gain);
        let coarse = audio.transpose.trunc();
        self.x.value("PitchCoarse", coarse);
        self.x.value("PitchFine", ((audio.transpose - coarse) * 100.0 * 1e6).round() / 1e6);
        if !audio.gain_envelope.is_empty() {
            self.warn(format!("track {track}: clip gain envelopes are left out"));
        }
    }

    fn sample_ref(&mut self, region: &AudioRegion) {
        let relative = !Path::new(&region.file).is_absolute();
        self.x.open("SampleRef", &[]);
        self.x.open("FileRef", &[]);
        self.x.value("RelativePath", if relative { region.file.as_str() } else { "" });
        let absolute = region.absolute_file.as_deref().unwrap_or(if relative { "" } else { region.file.as_str() });
        self.x.value("Path", absolute);
        self.x.close("FileRef");
        let probed = if region.sample_rate.is_none() || region.duration_seconds.is_none() {
            (self.probe)(&region.file)
        } else {
            None
        };
        let rate = region.sample_rate.map(f64::from).or(probed.map(|p| p.1));
        let frames = match (region.duration_seconds, rate) {
            (Some(seconds), Some(rate)) => Some((seconds * rate).round()),
            _ => probed.map(|p| p.0),
        };
        if let Some(frames) = frames {
            self.x.value("DefaultDuration", frames);
        }
        if let Some(rate) = rate {
            self.x.value("DefaultSampleRate", rate.round());
        }
        self.x.close("SampleRef");
    }

    /// Writes the devices of one chain, `depth` racks down. `midi` says the chain is a MIDI
    /// track's, whose first plug-in is its instrument.
    fn devices(&mut self, devices: &[Device], midi: bool, track: &str, depth: usize) {
        let mut instrument_seen = false;
        for (i, device) in devices.iter().enumerate() {
            let instrument = !instrument_seen && midi && plays_notes(device);
            instrument_seen |= instrument;
            self.device(device, i, instrument, midi && !instrument_seen, track, depth);
        }
    }

    fn device(&mut self, device: &Device, index: usize, instrument: bool, midi: bool, track: &str, depth: usize) {
        let name = device.name.as_str();
        if device.clip_host {
            self.warn(format!("track {track}: the ARA plug-in {name} is left out"));
            return;
        }
        if !device.inputs.is_empty() {
            self.warn(format!("track {track}: {name}: side-chain inputs are left out"));
        }
        if !device.automation.is_empty() {
            self.warn(format!("track {track}: {name}: automation is left out (the Live Set reader reads none yet)"));
        }
        let id = index.to_string();
        match &device.kind {
            DeviceKind::Builtin(builtin) => {
                let Some(element) = live_device(builtin) else {
                    self.warn(format!("track {track}: {name} has no Live counterpart; left out"));
                    return;
                };
                self.x.open(element, &[("Id", &id)]);
                        self.on_and_name(device);
                let probe = self.probe;
                let info = device.sample_file().and_then(probe);
                let mut notes = Vec::new();
                let rest = write_builtin(&mut self.x, device, builtin, info, &mut notes);
                self.x.close(element);
                for note in notes {
                    self.warn(format!("track {track}: {note}"));
                }
                if !rest.is_empty() {
                    self.warn(format!("track {track}: {name}: values with no place in Live left out: {}", rest.join(", ")));
                }
            }
            DeviceKind::Group(group) => self.rack(device, group, &id, midi, track, depth),
            DeviceKind::Vst3 { id: uid } => self.vst3(device, uid, &id, instrument, track),
            DeviceKind::Vst2 { id: unique } => self.vst2(device, *unique, &id, track),
            DeviceKind::Clap { .. } => {
                self.warn(format!("track {track}: {name} is a CLAP plug-in, which Live does not load; left out"));
            }
            DeviceKind::Sd => self.warn(format!("track {track}: {name} is a Suhina effect graph; left out")),
            DeviceKind::Foreign { id: foreign, .. } => self.warn(format!(
                "track {track}: {name} was a placeholder for Live's {foreign}, whose settings Suhina did not keep; left out"
            )),
        }
    }

    fn on_and_name(&mut self, device: &Device) {
        self.x.manual("On", device.enabled);
        self.x.value("UserName", device.name.as_str());
    }

    /// A device group as an Audio Effect Rack, or an Instrument Rack when it plays notes.
    fn rack(&mut self, device: &Device, group: &DeviceGroup, id: &str, midi: bool, track: &str, depth: usize) {
        let instrument = midi && group.branches.iter().any(|b| b.devices.iter().any(plays_notes));
        let (element, branch_tag, inner) = if instrument {
            ("InstrumentGroupDevice", "InstrumentBranch", "MidiToAudioDeviceChain")
        } else {
            ("AudioEffectGroupDevice", "AudioEffectBranch", "AudioToAudioDeviceChain")
        };
        self.x.open(element, &[("Id", id)]);
        self.on_and_name(device);
        self.x.open("Branches", &[]);
        for (i, branch) in group.branches.iter().enumerate() {
            self.x.open(branch_tag, &[("Id", &i.to_string())]);
            self.x.open("Name", &[]);
            self.x.value("EffectiveName", branch.name.as_str());
            self.x.value("UserName", branch.name.as_str());
            self.x.close("Name");
            self.x.value("IsSoloed", branch.solo);
            self.x.open("DeviceChain", &[]);
            self.x.open(inner, &[("Id", "0")]);
            self.x.open("Devices", &[]);
            self.devices(&branch.devices, instrument, track, depth + 1);
            self.x.close("Devices");
            self.x.close(inner);
            self.x.close("DeviceChain");
            self.x.open("MixerDevice", &[]);
            self.x.manual("Speaker", !branch.mute);
            self.x.manual("Volume", branch.volume);
            self.x.manual("Panorama", branch.pan);
            self.x.close("MixerDevice");
            self.x.close(branch_tag);
        }
        self.x.close("Branches");
        let mut mapped = false;
        for (index, slot) in group.macros.iter().enumerate().take(MACROS) {
            mapped |= !slot.mappings.is_empty();
            let position = device.params.iter().find(|p| p.id == format!("macro.{}", index + 1)).map(|p| p.value);
            if let Some(position) = position {
                self.x.manual(&format!("MacroControls.{index}"), position * 127.0);
            }
            self.x.value(&format!("MacroDisplayNames.{index}"), slot.name.as_str());
        }
        self.x.close(element);
        if mapped {
            self.warn(format!("track {track}: {}: what its macros control is left out", device.name));
        }
    }

    fn vst3(&mut self, device: &Device, uid: &str, id: &str, instrument: bool, track: &str) {
        let fields: Option<Vec<i32>> = (uid.len() == 32)
            .then(|| {
                (0..4).map(|i| u32::from_str_radix(uid.get(i * 8..i * 8 + 8)?, 16).ok().map(|v| v as i32)).collect()
            })
            .flatten();
        let Some(fields) = fields else {
            self.warn(format!("track {track}: {}: its VST3 id is not 32 hex digits; left out", device.name));
            return;
        };
        self.x.open("PluginDevice", &[("Id", id)]);
        self.on_and_name(device);
        self.x.open("PluginDesc", &[]);
        self.x.open("Vst3PluginInfo", &[("Id", "0")]);
        self.x.value("Name", device.plugin_name());
        self.x.open("Uid", &[]);
        for (i, field) in fields.iter().enumerate() {
            self.x.value(&format!("Fields.{i}"), *field);
        }
        self.x.close("Uid");
        self.x.value("DeviceType", if instrument { 1 } else { 2 });
        self.x.open("Preset", &[]);
        self.x.open("Vst3Preset", &[("Id", "0")]);
        if let Some(state) = &device.state {
            self.x.text_content("ProcessorState", &hex(state));
        }
        let controller = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "Vst3ControllerState");
        if let Some(controller) = controller {
            self.x.text_content("ControllerState", &hex(&controller.data));
        }
        self.x.close("Vst3Preset");
        self.x.close("Preset");
        self.x.close("Vst3PluginInfo");
        self.x.close("PluginDesc");
        self.x.close("PluginDevice");
        self.plugin_losses(device, track);
    }

    fn vst2(&mut self, device: &Device, unique: u32, id: &str, track: &str) {
        self.x.open("PluginDevice", &[("Id", id)]);
        self.on_and_name(device);
        self.x.open("PluginDesc", &[]);
        self.x.open("VstPluginInfo", &[("Id", "0")]);
        self.x.value("PlugName", device.plugin_name());
        self.x.value("UniqueId", unique as i32);
        let path = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "VstPath");
        if let Some(path) = path {
            self.x.value("Path", String::from_utf8_lossy(&path.data).as_ref());
        }
        let unread = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "VstPresetBuffer");
        match device.state.as_deref().and_then(suhina_plugins::vst2::unbank) {
            Some((preset, buffer)) => {
                self.x.open("Preset", &[]);
                self.x.open("VstPreset", &[("Id", "0")]);
                self.x.value("Type", preset.kind as i64);
                self.x.value("ProgramCount", preset.programs);
                self.x.value("ParameterCount", preset.parameters);
                self.x.value("ProgramNumber", preset.current);
                self.x.value("PluginVersion", preset.version);
                self.x.value("ByteOrder", 2);
                self.x.value("UniqueId", unique as i32);
                self.x.text_content("Buffer", &hex(&buffer));
                self.x.close("VstPreset");
                self.x.close("Preset");
            }
            None if device.state.is_some() || unread.is_some() => {
                self.warn(format!("track {track}: {}: its VST2 state is not a standard bank; left out", device.name));
            }
            None => {}
        }
        self.x.close("VstPluginInfo");
        self.x.close("PluginDesc");
        self.x.close("PluginDevice");
        self.plugin_losses(device, track);
    }

    fn plugin_losses(&mut self, device: &Device, track: &str) {
        if !device.params.is_empty() {
            self.warn(format!(
                "track {track}: {}: parameter values set over the plug-in's state are left out; its state is written",
                device.name
            ));
        }
    }
}

/// Whether a device takes notes and makes sound (an instrument), for a MIDI track's chain.
fn plays_notes(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => is_builtin_instrument(id),
        DeviceKind::Vst2 { .. } | DeviceKind::Vst3 { .. } | DeviceKind::Clap { .. } => true,
        DeviceKind::Group(group) => group.branches.iter().any(|b| b.devices.iter().any(plays_notes)),
        DeviceKind::Foreign { .. } => device.instrument,
        DeviceKind::Sd => false,
    }
}

fn is_builtin_instrument(id: &str) -> bool {
    matches!(id, "sampler" | "fm-synth" | "instrument")
}

/// Whether a device is an instrument for choosing a track's kind.
fn is_instrument(device: &Device) -> bool {
    device.instrument || matches!(&device.kind, DeviceKind::Builtin(id) if is_builtin_instrument(id))
}

/// Live's time-signature code: `99 × log2(denominator) + numerator − 1`.
fn signature_code(signature: suhina_model::TimeSignature) -> u32 {
    let power = u32::from(signature.denominator.max(1)).ilog2();
    99 * power + u32::from(signature.numerator.max(1)) - 1
}
