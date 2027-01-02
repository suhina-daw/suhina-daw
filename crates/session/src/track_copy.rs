// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Whole tracks copied, pasted and duplicated (#919): a track with its mixer channel, devices,
//! automation, arrangement clips, take lanes and clip slots, a group with the tracks in it, and
//! the clip contents they play, each copy with contents of its own.

use std::collections::BTreeMap;

use suhina_model::{
    ArrangementLane, Channel, ChannelId, ChannelRole, ClipContent, ClipId, ContentId, LaneId, LauncherColumn,
    MidiTarget, Project, Slot, TakeLane, Track, TrackId,
};

use crate::CommandError;
use crate::files::{MAX_TRACKS, end_of_buses, insert_position, within};

/// One copied track as it was: its channel, its arrangement lane, its take lanes and its slots.
#[derive(Debug, Clone)]
struct CopiedTrack {
    track: Track,
    channel: Option<Channel>,
    lane: Option<ArrangementLane>,
    takes: Vec<TakeLane>,
    column: Option<LauncherColumn>,
}

impl CopiedTrack {
    /// A bus or an FX track ([`Project::placed_freely`]).
    fn free(&self) -> bool {
        self.track.bus || self.channel.as_ref().is_some_and(|c| c.role == ChannelRole::Effect)
    }
}

/// What `track.copy` and `track.cut` hold for `track.paste`: the tracks in project order (a
/// group followed by the tracks in it) and the clip contents their clips play.
#[derive(Debug, Clone, Default)]
pub(crate) struct TrackClipboard {
    tracks: Vec<CopiedTrack>,
    contents: Vec<ClipContent>,
    /// The buses the copied tracks play or send into, and the groups a copied bus does, that were
    /// not copied: a paste keeps those routes while the channel is there (`docs/spec/buses.md`).
    left_behind: Vec<ChannelId>,
    /// The copied tracks' devices that were folded to a strip, so the copies are too.
    folded: Vec<suhina_model::DeviceId>,
    /// LFO modulation mappings whose source and target devices are both on copied channels.
    modulations: Vec<suhina_model::ModulationMapping>,
}

impl TrackClipboard {
    /// The devices on the copied tracks' channels (top-level; a group's devices are inside it).
    pub(crate) fn devices(&self) -> impl Iterator<Item = &suhina_model::Device> {
        self.tracks.iter().filter_map(|t| t.channel.as_ref()).flat_map(|channel| &channel.devices)
    }

    /// How many tracks a paste adds.
    pub(crate) fn len(&self) -> usize {
        self.tracks.len()
    }

    /// The copied tracks no other copied track holds: the ones named, without the tracks in
    /// their groups.
    fn tops(&self) -> impl Iterator<Item = &CopiedTrack> {
        let ids: Vec<TrackId> = self.tracks.iter().map(|t| t.track.id).collect();
        self.tracks.iter().filter(move |t| !t.track.parent.is_some_and(|p| ids.contains(&p)))
    }
}

/// `tracks` of `p` and every track inside the groups among them, in project order.
pub(crate) fn with_their_tracks(p: &Project, tracks: &[TrackId]) -> Vec<TrackId> {
    p.tracks
        .iter()
        .filter(|t| tracks.contains(&t.id) || tracks.iter().any(|&group| within(p, t.id, group)))
        .map(|t| t.id)
        .collect()
}

/// Copies `tracks` (and the tracks in the groups among them). Main is not copied.
pub(crate) fn copy(p: &Project, tracks: &[TrackId]) -> Result<TrackClipboard, CommandError> {
    let ids = with_their_tracks(p, tracks);
    if ids.is_empty() {
        return Err("no track to copy".into());
    }
    let mut copied = Vec::new();
    let mut used: Vec<ContentId> = Vec::new();
    for id in ids {
        let track = p.track(id).ok_or("a track to copy is missing")?.clone();
        let channel = track.channel.and_then(|c| p.channel(c)).cloned();
        if channel.as_ref().is_some_and(|c| c.role == ChannelRole::Master) {
            return Err(format!("{:?} is the main channel, which is not copied", track.name).into());
        }
        let lane = p.arrangement.lanes.iter().find(|l| l.track == Some(id)).cloned();
        let takes: Vec<TakeLane> = p.arrangement.takes.iter().filter(|t| t.track == id).cloned().collect();
        let column = p.launcher.columns.iter().find(|c| c.track == id).cloned();
        let clips = lane
            .iter()
            .flat_map(|l| &l.clips)
            .chain(takes.iter().flat_map(|t| &t.clips))
            .chain(column.iter().flat_map(|c| c.slots.iter().filter_map(|s| s.clip.as_ref())));
        for clip in clips {
            if !used.contains(&clip.content) {
                used.push(clip.content);
            }
            for stage in &clip.audio.ara_stages {
                if !used.contains(&stage.input) {
                    used.push(stage.input);
                }
            }
        }
        copied.push(CopiedTrack { track, channel, lane, takes, column });
    }
    let contents = p.contents.iter().filter(|c| used.contains(&c.id)).cloned().collect();
    let left_behind = left_behind(p, &copied);
    let copied_channels: Vec<&Channel> = copied.iter().filter_map(|t| t.channel.as_ref()).collect();
    let modulations = p
        .modulations
        .iter()
        .filter(|m| {
            m.source.is_some()
                && m.target.is_some()
                && m.source != m.target
                && m.valid_slot()
                && m.valid_range()
                && m.valid_param()
                && copied_channels.iter().any(|channel| {
                    channel.devices.iter().any(|d| d.id == m.source) && channel.devices.iter().any(|d| d.id == m.target)
                })
        })
        .cloned()
        .collect();
    Ok(TrackClipboard { tracks: copied, contents, left_behind, folded: p.collapsed_devices.clone(), modulations })
}

/// The channels [`TrackClipboard::left_behind`] names for `copied`, the tracks copied from `p`.
fn left_behind(p: &Project, copied: &[CopiedTrack]) -> Vec<ChannelId> {
    let own: Vec<ChannelId> = copied.iter().filter_map(|t| t.channel.as_ref()).map(|c| c.id).collect();
    let mut found = Vec::new();
    for t in copied {
        let Some(channel) = &t.channel else { continue };
        for target in channel.output.into_iter().chain(channel.sends.iter().map(|s| s.target)) {
            let kept = is_bus_channel(p, target)
                || t.free() && p.channel(target).is_some_and(|c| c.role == ChannelRole::Submix);
            if kept && !own.contains(&target) && !found.contains(&target) {
                found.push(target);
            }
        }
    }
    found
}

/// Whether `channel` is a bus's.
fn is_bus_channel(p: &Project, channel: ChannelId) -> bool {
    p.tracks.iter().any(|t| t.bus && t.channel == Some(channel))
}

/// Adds the tracks of `clipboard` to `p` right after `after` (in its group), or at the end of
/// the regular tracks, with new ids, new clip contents and names as [`copy_name`] gives them.
/// Returns the new tracks no other new track holds, in order. A send to a return `p` lacks is
/// left out; a track plays into its group or bus, as copied, or into where it is pasted. A copied
/// bus or FX track goes after `after` when that is one of those, and otherwise after the last bus
/// or at the end.
pub(crate) fn paste(
    p: &mut Project,
    clipboard: &TrackClipboard,
    after: Option<TrackId>,
    suffix: Suffix,
) -> Result<Vec<TrackId>, CommandError> {
    let free = after.filter(|&t| p.track(t).is_some_and(|t| p.placed_freely(t)));
    paste_at(p, clipboard, after, free, suffix)
}

/// [`paste`], the copied buses and FX tracks after the bus or FX track `after_free`.
fn paste_at(
    p: &mut Project,
    clipboard: &TrackClipboard,
    after: Option<TrackId>,
    after_free: Option<TrackId>,
    suffix: Suffix,
) -> Result<Vec<TrackId>, CommandError> {
    if clipboard.tracks.is_empty() {
        return Err("no track has been copied; run track.copy first".into());
    }
    if p.tracks.len().saturating_add(clipboard.tracks.len()) > MAX_TRACKS {
        return Err(format!("a project holds at most {MAX_TRACKS} tracks").into());
    }
    if p.modulations.len().saturating_add(clipboard.modulations.len()) > suhina_model::MAX_MODULATIONS {
        return Err(format!("a project holds at most {} modulation mappings", suhina_model::MAX_MODULATIONS).into());
    }
    let (at, parent) = insert_position(p, after)?;
    let main = p.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
    let into = match parent {
        Some(group) => p.track(group).and_then(|t| t.channel),
        None => main,
    };
    // New ids for the tracks, their channels and the contents, from past the largest in use.
    let mut next_track = p.tracks.iter().map(|t| t.id.0).max().unwrap_or(0);
    let mut next_channel = p.channels.iter().map(|c| c.id.0).max().unwrap_or(0);
    let mut next_content = p.contents.iter().map(|c| c.id.0).max().unwrap_or(0);
    let mut tracks: BTreeMap<TrackId, TrackId> = BTreeMap::new();
    let mut channels: BTreeMap<ChannelId, ChannelId> = BTreeMap::new();
    for copied in &clipboard.tracks {
        next_track = next_track.checked_add(1).ok_or("too many tracks")?;
        tracks.insert(copied.track.id, TrackId(next_track));
        if let Some(channel) = &copied.channel {
            next_channel = next_channel.checked_add(1).ok_or("too many channels")?;
            channels.insert(channel.id, ChannelId(next_channel));
        }
    }
    let mut contents: BTreeMap<ContentId, ContentId> = BTreeMap::new();
    for content in &clipboard.contents {
        next_content = next_content.checked_add(1).ok_or("too many clips")?;
        contents.insert(content.id, ContentId(next_content));
    }
    let content_of = |id: ContentId| contents.get(&id).copied().unwrap_or(id);
    let returns: Vec<ChannelId> = p.channels.iter().filter(|c| c.role == ChannelRole::Effect).map(|c| c.id).collect();
    // The buses, and for a copied bus or FX track the groups, left behind that are still here.
    let kept: Vec<(ChannelId, bool)> = clipboard
        .left_behind
        .iter()
        .filter(|&&id| p.channel(id).is_some_and(|c| c.role == ChannelRole::Submix))
        .map(|&id| (id, is_bus_channel(p, id)))
        .collect();
    let keeps = |free: bool, target: ChannelId| kept.iter().any(|&(id, is_bus)| id == target && (is_bus || free));
    let scenes = p.launcher.scenes.len();
    let mut names: Vec<String> = p.tracks.iter().map(|t| t.name.clone()).collect();
    let mut added = Vec::new();
    let mut tops = Vec::new();
    // Each copy's devices as the copied track had them (their ids), for its clips to name the
    // copy's clip hosts in their place (`Clip::ara`, ADR 0033 › Amendment: several ARA plug-ins on
    // a track).
    let mut renamed: Vec<(TrackId, Vec<suhina_model::DeviceId>)> = Vec::new();
    for copied in &clipboard.tracks {
        let id = tracks.get(&copied.track.id).copied().ok_or("a copied track has no new id")?;
        let inner = copied.track.parent.and_then(|old| tracks.get(&old).copied());
        let kind = if copied.track.content.audio { "Audio" } else { "MIDI" };
        let name = copy_name(&copied.track.name, kind, &names, suffix);
        names.push(name.clone());
        let channel = copied.channel.as_ref().map(|c| {
            let output = match c.output.and_then(|o| channels.get(&o).copied()) {
                Some(group) => Some(group),
                None if c.output.is_some_and(|o| keeps(copied.free(), o)) => c.output,
                None if copied.free() => main,
                None if inner.is_some() => c.output,
                None => into,
            };
            // A send into a bus copied with the track goes into the copy.
            let send = |s: &suhina_model::Send| {
                let copy = channels.get(&s.target).copied();
                let stays = returns.contains(&s.target) || keeps(copied.free(), s.target);
                let target = copy.or(stays.then_some(s.target))?;
                Some(suhina_model::Send { target, ..s.clone() })
            };
            Channel {
                id: channels.get(&c.id).copied().unwrap_or(c.id),
                name: name.clone(),
                output,
                solo: false,
                sends: c.sends.iter().filter_map(send).collect(),
                // A copied track's devices are new devices (#763 › 1).
                devices: c.devices.iter().map(suhina_model::Device::copied).collect(),
                ..c.clone()
            }
        });
        // A MIDI output to a track copied with it goes to that track's copy; one to a track
        // left behind stays, while that track is there (`docs/spec/midi-output.md`).
        let mut midi_output = copied.track.midi_output.clone();
        if let MidiTarget::Track(to) = midi_output.target {
            midi_output.target = match tracks.get(&to) {
                Some(&copy) => MidiTarget::Track(copy),
                None if p.track(to).is_some() => MidiTarget::Track(to),
                None => MidiTarget::Nothing,
            };
        }
        let track = Track {
            id,
            name: name.clone(),
            channel: channel.as_ref().map(|c| c.id),
            parent: if copied.free() { inner } else { inner.or(parent) },
            midi_output,
            ..copied.track.clone()
        };
        if inner.is_none() {
            tops.push(id);
        }
        let fresh = |clip: &suhina_model::Clip| suhina_model::Clip {
            id: ClipId::NONE,
            content: content_of(clip.content),
            audio: suhina_model::ClipAudio {
                ara_stages: clip
                    .audio
                    .ara_stages
                    .iter()
                    .map(|stage| suhina_model::AraStage { input: content_of(stage.input), ..stage.clone() })
                    .collect(),
                ..clip.audio.clone()
            },
            ..clip.clone()
        };
        if let Some(lane) = &copied.lane {
            p.arrangement.lanes.push(ArrangementLane {
                id: LaneId::NONE,
                name: name.clone(),
                track: Some(id),
                clips: lane.clips.iter().map(fresh).collect(),
            });
        }
        for take in &copied.takes {
            p.arrangement.takes.push(TakeLane {
                track: id,
                clips: take.clips.iter().map(fresh).collect(),
                ..take.clone()
            });
        }
        let mut slots: Vec<Slot> = copied
            .column
            .iter()
            .flat_map(|c| &c.slots)
            .map(|s| Slot { clip: s.clip.as_ref().map(fresh), ..s.clone() })
            .take(scenes)
            .collect();
        slots.resize(scenes, Slot { clip: None, has_stop: true });
        // A bus and an FX track have no clip slots.
        if !copied.free() {
            p.launcher.columns.push(LauncherColumn { track: id, slots });
        }
        if let Some(channel) = channel {
            p.channels.push(channel);
        }
        if let Some(c) = &copied.channel {
            renamed.push((id, c.devices.iter().map(|d| d.id).collect()));
        }
        added.push(track);
    }
    for content in &clipboard.contents {
        let mut copy = content.clone();
        copy.id = content_of(content.id);
        for lane in &mut copy.lanes {
            if let Some(target) = lane.target.and_then(|t| tracks.get(&t).copied()) {
                lane.target = Some(target);
            }
        }
        p.contents.push(copy);
    }
    let at = at.min(p.tracks.len());
    // A bus or FX track in a copied folder stays in it; the others have places of their own.
    let (free, others): (Vec<Track>, Vec<Track>) =
        added.into_iter().partition(|t| t.parent.is_none() && p.placed_freely(t));
    p.tracks.splice(at..at, others);
    let beside = after_free
        .and_then(|id| p.tracks.iter().position(|t| t.id == id))
        .and_then(|at| p.tracks.get(at).map(|t| (at + 1, t.parent, t.among_tracks)));
    match beside {
        Some((at, parent, among)) => {
            let beside = |t: Track| Track { parent, among_tracks: among && !t.bus, ..t };
            p.tracks.splice(at..at, free.into_iter().map(beside));
        }
        None => {
            let free = free.into_iter().map(|t| Track { among_tracks: false, ..t });
            let (buses, returns): (Vec<Track>, Vec<Track>) = free.partition(|t| t.bus);
            let at = end_of_buses(p);
            p.tracks.splice(at..at, buses);
            p.tracks.extend(returns);
        }
    }
    p.assign_ids().map_err(|e| e.to_string())?;
    let folded: Vec<suhina_model::DeviceId> = clipboard
        .tracks
        .iter()
        .filter_map(|t| t.channel.as_ref())
        .filter_map(|c| Some((c, p.channel(*channels.get(&c.id)?)?)))
        .flat_map(|(old, new)| {
            suhina_model::walk_devices(&old.devices).into_iter().zip(suhina_model::walk_devices(&new.devices))
        })
        .filter(|((_, old), _)| clipboard.folded.contains(&old.id))
        .map(|(_, (_, new))| new.id)
        .collect();
    crate::devices::fold(p, folded);
    // LFO mappings of copied channels name the copied devices, remapped from their old ids
    // after the fresh ids are assigned.
    let mut devices: BTreeMap<suhina_model::DeviceId, suhina_model::DeviceId> = BTreeMap::new();
    for copied in &clipboard.tracks {
        let Some(old_channel) = copied.channel.as_ref() else { continue };
        let Some(&new_channel_id) = channels.get(&old_channel.id) else { continue };
        let Some(new_channel) = p.channels.iter().find(|c| c.id == new_channel_id) else { continue };
        for (old_device, new_device) in old_channel.devices.iter().zip(&new_channel.devices) {
            if old_device.id.is_some() {
                devices.insert(old_device.id, new_device.id);
            }
        }
    }
    for mapping in &clipboard.modulations {
        let (Some(&source), Some(&target)) = (devices.get(&mapping.source), devices.get(&mapping.target)) else {
            continue;
        };
        p.modulations.push(suhina_model::ModulationMapping { source, target, ..mapping.clone() });
    }
    for (track, before) in &renamed {
        let now: Vec<suhina_model::DeviceId> =
            p.channel_of_track(*track).map(|c| c.devices.iter().map(|d| d.id).collect()).unwrap_or_default();
        let rename = |clip: &mut suhina_model::Clip| {
            if let Some(id) = clip.ara.filter(|id| id.is_some()) {
                clip.ara = before.iter().position(|b| *b == id).and_then(|at| now.get(at).copied());
            }
            for stage in &mut clip.audio.ara_stages {
                if let Some(at) = before.iter().position(|b| *b == stage.host)
                    && let Some(id) = now.get(at)
                {
                    stage.host = *id;
                }
            }
        };
        p.arrangement
            .lanes
            .iter_mut()
            .filter(|l| l.track == Some(*track))
            .flat_map(|l| l.clips.iter_mut())
            .for_each(rename);
        p.arrangement.takes.iter_mut().filter(|t| t.track == *track).flat_map(|t| t.clips.iter_mut()).for_each(rename);
        p.launcher
            .columns
            .iter_mut()
            .filter(|c| c.track == *track)
            .flat_map(|c| c.slots.iter_mut())
            .filter_map(|s| s.clip.as_mut())
            .for_each(rename);
    }
    Ok(tops)
}

/// Copies `tracks` (a group with its tracks) as one block right after the last of them, in
/// their order, and returns the copies: tracks 1 and 3 give 1, 2, 3, the copy of 1, the copy
/// of 3, as a copy and a paste after track 3 do. The copies are taken from `source`, `p` with the
/// running plug-ins' states in it ([`Session::project_as_heard`](crate::Session::project_as_heard)).
pub(crate) fn duplicate(
    p: &mut Project,
    source: &Project,
    tracks: &[TrackId],
    suffix: Suffix,
) -> Result<Vec<TrackId>, CommandError> {
    let ids = with_their_tracks(p, tracks);
    // Only the named tracks that no other named track holds: a group's copy brings its tracks.
    let tops: Vec<TrackId> = ids.iter().copied().filter(|&t| !ids.iter().any(|&g| g != t && within(p, t, g))).collect();
    if tops.is_empty() {
        return Err("no track to duplicate".into());
    }
    let clipboard = copy(source, &tops)?;
    // The buses' and FX tracks' copies stand after the last of them, and the others' after the last
    // of those.
    let last = |free: bool| tops.iter().copied().rfind(|&t| p.track(t).is_some_and(|t| p.placed_freely(t)) == free);
    let (after, after_free) = (last(false), last(true));
    paste_at(p, &clipboard, after, after_free, suffix)
}

/// How a copy's name says it is a copy when the name is taken (Settings › Arrangement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Suffix {
    /// "Bass 1 (2)".
    #[default]
    Wrapped,
    /// "Bass 1 #2".
    Hash,
}

impl Suffix {
    /// The suffix named `name` ("wrapped", "hash").
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "wrapped" => Some(Self::Wrapped),
            "hash" => Some(Self::Hash),
            _ => None,
        }
    }

    fn with(self, base: &str, n: u32) -> String {
        match self {
            Self::Wrapped => format!("{base} ({n})"),
            Self::Hash => format!("{base} #{n}"),
        }
    }
}

/// The name a copy of a `kind` track ("MIDI", "Audio") named `name` takes among the tracks
/// named `taken` (#946): a name with the track's number in it ("# Bass") stays, as the number
/// tells the copies apart; a name Suhina gave a new track before names held the number ("Audio
/// 3", "3 MIDI") becomes the new tracks' name ("# MIDI"); any other name stays when it is free
/// and otherwise takes the first free suffix after its own, so a copy of "Bass (2)" is "Bass (3)"
/// rather than "Bass (2) (2)".
fn copy_name(name: &str, kind: &str, taken: &[String], suffix: Suffix) -> String {
    if suhina_model::names::has_number_mark(name) {
        return name.to_string();
    }
    if old_default_name(name) {
        return suhina_model::names::new_track_name(kind);
    }
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    let (base, own) = split_suffix(name);
    (own.map_or(2, |n| n.saturating_add(1))..)
        .map(|n| suffix.with(base, n))
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or_else(|| name.to_string())
}

/// `name` without a copy's suffix of either kind, and its number: "Bass 1 (2)" and "Bass 1 #2"
/// are "Bass 1" and 2.
fn split_suffix(name: &str) -> (&str, Option<u32>) {
    if let Some(inner) = name.strip_suffix(')')
        && let Some((base, n)) = inner.rsplit_once(" (")
        && let Ok(n) = n.parse::<u32>()
        && !base.is_empty()
    {
        return (base, Some(n));
    }
    match name.rsplit_once(" #") {
        Some((base, n)) if !base.is_empty() => match n.parse::<u32>() {
            Ok(n) => (base, Some(n)),
            Err(_) => (name, None),
        },
        _ => (name, None),
    }
}

/// Whether `name` is one new tracks were given before names held their number: "Audio 3",
/// "MIDI 12", and "3 Audio" as imported sets name them.
fn old_default_name(name: &str) -> bool {
    let Some((first, second)) = name.split_once(' ') else { return false };
    let kind = |word: &str| matches!(word, "Audio" | "MIDI");
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (kind(first) && number(second)) || (number(first) && kind(second))
}

impl TrackClipboard {
    /// Lets go of the copied tracks' MIDI outputs to tracks, and of their routes to buses, left
    /// behind that `p` no longer holds: once a destination is gone, a track added later may get its id, and a paste must
    /// not send to that one (`docs/spec/midi-output.md`). Called after every command, so no
    /// project between the copy and the paste goes unseen; the sender's copy keeps its channel.
    pub(crate) fn prune(&mut self, p: &Project) {
        let copied: Vec<TrackId> = self.tracks.iter().map(|t| t.track.id).collect();
        for track in &mut self.tracks {
            if let MidiTarget::Track(to) = track.track.midi_output.target
                && !copied.contains(&to)
                && p.track(to).is_none()
            {
                track.track.midi_output.target = MidiTarget::Nothing;
            }
        }
        let gone = |id: &ChannelId| p.channel(*id).is_none();
        if self.left_behind.iter().any(gone) {
            let gone: Vec<ChannelId> = self.left_behind.iter().copied().filter(gone).collect();
            self.forget(&gone);
        }
    }

    /// Lets go of the routes into the channels `gone`: what played into one plays into Main, or
    /// into where it is pasted.
    fn forget(&mut self, gone: &[ChannelId]) {
        self.left_behind.retain(|id| !gone.contains(id));
        for channel in self.tracks.iter_mut().filter_map(|t| t.channel.as_mut()) {
            channel.output = channel.output.filter(|o| !gone.contains(o));
            channel.sends.retain(|s| !gone.contains(&s.target));
        }
    }

    /// Lets go of every MIDI output to a track, and every route to a bus, left behind, for a paste in another project:
    /// there that id names another track, or none.
    pub(crate) fn forget_routes_left_behind(&mut self) {
        let copied: Vec<TrackId> = self.tracks.iter().map(|t| t.track.id).collect();
        for track in &mut self.tracks {
            if let MidiTarget::Track(to) = track.track.midi_output.target
                && !copied.contains(&to)
            {
                track.track.midi_output.target = MidiTarget::Nothing;
            }
        }
        let gone = std::mem::take(&mut self.left_behind);
        self.forget(&gone);
    }

    /// The names of the tracks a paste adds first, for messages.
    pub(crate) fn first_names(&self) -> Vec<String> {
        self.tops().map(|t| t.track.name.clone()).collect()
    }
}
