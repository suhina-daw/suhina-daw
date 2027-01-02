// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The clip the piano roll edits, and where it plays: on an arrangement lane or in a slot.

use super::*;
use suhina_engine::model::{Device, DeviceKind};

/// A MIDI clip as the piano roll shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PianoClip {
    /// The params that name the clip in a `note.*` command: `track` and `index` or `scene`.
    pub address: Value,
    pub notes: Notes,
    /// Where the part of the content the clip plays ends, in beats (its loop's end when it
    /// loops): the grid past it is shaded.
    pub length: f64,
    pub color: Color32,
    /// Beats in a bar.
    pub bar_beats: f64,
    /// The fixed grid step in beats (the piano roll's own value or the control bar's); 0 is none
    /// or an adaptive grid, whose step [`grid_menu`](Self::grid_menu) gives at each zoom.
    pub grid: f64,
    /// Where the clip is on the arrangement, to find the playhead in its content.
    pub placement: Placement,
    /// The grid value as the toolbar's grid menu shows it and ticks it, and whether things snap.
    pub grid_menu: PianoGrid,
    /// The clip's start marker, length and loop, as the ruler shows and changes them.
    pub shape: ClipShape,
    /// The notes of other clips drawn faintly behind this clip's own, and the clips the ghost
    /// menu offers (› Ghost notes); the window fills them in.
    pub ghosts: Ghosts,
    /// The scale of the clip's content, whose keys the rows mark (› Scale and key).
    pub scale: Option<Scale>,
    /// A drum kit track's playable pads, each tied to its trigger key and named by its sound:
    /// the rows the piano roll shows in place of the keyboard's 128 keys. `None` on other tracks.
    pub drum_rows: Option<Vec<(u8, String)>>,
    /// Where the first note of the content's other lanes starts (a pattern's notes for other
    /// tracks), which `clip.setOrigin` checks as it checks this clip's own notes.
    pub others_first: Option<f64>,
    /// Whether the clip plays with swing (its own or the project's), so that `clip.setOrigin`
    /// takes only a first beat on an eighth.
    pub swings: bool,
}

impl PianoClip {
    /// The sound name of the drum kit row at `key`, when this clip is on a drum kit track.
    pub fn drum_row_label(&self, key: u8) -> Option<&str> {
        let rows = self.drum_rows.as_ref()?;
        rows.iter().find(|(at, _)| *at == key).map(|(_, name)| name.as_str())
    }
}

/// Where a clip plays its content on the arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placement {
    /// The arrangement beat it starts at, and how long it is.
    pub start: f64,
    pub length: f64,
    /// Where in the content it starts playing, and the part it loops (start, end), if any.
    pub offset: f64,
    pub loop_range: Option<(f64, f64)>,
}

impl Placement {
    /// The content beat played at arrangement beat `at`; `None` outside the clip.
    pub fn content_beat(&self, at: f64) -> Option<f64> {
        let elapsed = at - self.start;
        if !(elapsed >= 0.0 && elapsed < self.length) {
            return None;
        }
        let mut beat = self.offset + elapsed;
        if let Some((start, end)) = self.loop_range
            && end > start
            && beat >= end
        {
            beat = start + (beat - start) % (end - start);
        }
        beat.is_finite().then_some(beat.max(0.0))
    }

    /// The arrangement beat that plays content beat `beat`; `None` when the clip never plays it.
    /// The inverse of [`Placement::content_beat`], used to play from the point under the pointer.
    pub fn arrangement_beat(&self, beat: f64) -> Option<f64> {
        if !(beat.is_finite() && self.start.is_finite() && self.length.is_finite() && self.offset.is_finite()) {
            return None;
        }
        let content = beat.max(0.0);
        // Past the loop's end the content never plays: playback turns back to the loop's start
        // there (a stretch's last moment, just before the end, is still played).
        if let Some((start, end)) = self.loop_range
            && end > start
            && content >= end
        {
            return None;
        }
        // Where playback starts in the content: a start marker at or past the loop's end turns
        // into the loop at once, as `content_beat` (and the engine) wrap it.
        let offset = suhina_engine::model::played_from(self.offset, self.loop_range);
        let mut elapsed = content - offset;
        if elapsed < 0.0 {
            // A beat before the offset is first played when the loop comes round to it: after the
            // stretch from the offset to the loop's end. Without a loop the clip never plays it.
            match self.loop_range {
                Some((start, end)) if end > start && content >= start && offset < end => {
                    elapsed = (end - offset) + (content - start);
                }
                _ => return None,
            }
        }
        // One past the clip's end lands on the end.
        let at = self.start + elapsed;
        (at < self.start + self.length).then_some(at.max(self.start))
    }
}

/// The piano roll for the arrangement clip `id` on `track`; `None` when the clip is missing or
/// plays audio.
pub fn arrangement_clip(project: &Project, track: TrackId, id: ClipId) -> Option<PianoClip> {
    let lane = project.arrangement.lanes.iter().find(|l| l.track == Some(track))?;
    let clip = lane.clips.iter().find(|c| c.id == id)?;
    let mut piano = piano_clip_from(project, track, clip)?;
    // The note commands name the clip by its id; the track is there for what reads it.
    piano.address = json!({ "track": track.0, "clip": id.0 });
    // Up to the next clip on the lane, as `clip.setLength` allows.
    let next =
        lane.clips.iter().filter(|c| c.id != id && c.start > clip.start).map(|c| c.start).fold(f64::INFINITY, f64::min);
    piano.shape.room = next.is_finite().then_some(next - clip.start);
    Some(piano)
}

/// The piano roll for a launcher slot's clip: `scene` is 0-based, as the session's selection
/// carries it; the `note.*` commands name the clip by `scene` (from 0). A slot's clip plays
/// from its launch, not from an arrangement position: its placement starts at the launch and
/// never ends, so the beats since the launch map through it — the playhead and paste at the
/// playhead take those beats.
pub fn launcher_clip(project: &Project, track: TrackId, scene: usize) -> Option<PianoClip> {
    let clip = project.launcher.columns.iter().find(|c| c.track == track)?.slots.get(scene)?.clip.as_ref()?;
    let mut piano = piano_clip_from(project, track, clip)?;
    piano.placement = Placement {
        start: 0.0,
        length: f64::INFINITY,
        offset: clip.offset,
        loop_range: clip.loop_range.map(|l| (l.start, l.end)),
    };
    piano.address = json!({ "track": track.0, "scene": scene });
    Some(piano)
}

/// What `arrangement_clip` and `launcher_clip` share: the content's notes and shape as the
/// piano roll shows them.
pub(super) fn piano_clip_from(project: &Project, track: TrackId, clip: &Clip) -> Option<PianoClip> {
    let content = project.content(clip.content)?;
    let mut notes = None;
    for lane in content.lanes.iter().filter(|l| l.target.is_none_or(|t| t == track)) {
        match &lane.data {
            LaneData::Audio(_) => return None,
            LaneData::Notes(n) if notes.is_none() => notes = Some(n.clone()),
            LaneData::Notes(_) => {}
        }
    }
    if content.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))) {
        return None;
    }
    // The other lanes' notes: a pattern's for other tracks, which a new first beat moves too.
    let mut own = true;
    let others_first = content
        .lanes
        .iter()
        .filter(|l| {
            let mine = own && l.target.is_none_or(|t| t == track) && matches!(l.data, LaneData::Notes(_));
            own &= !mine;
            !mine
        })
        .filter_map(|l| match &l.data {
            LaneData::Notes(n) => n.iter().map(|n| n.time).reduce(f64::min),
            LaneData::Audio(_) => None,
        })
        .reduce(f64::min);
    let position = project.tracks.iter().position(|t| t.id == track)?;
    let color =
        project.tracks.get(position).map(|track| track_color(track, position)).unwrap_or(suhina_session::colors::MIDI);
    let ts = project.transport.time_signature;
    let bar_beats =
        if ts.denominator == 0 { 4.0 } else { f64::from(ts.numerator.max(1)) * 4.0 / f64::from(ts.denominator) };
    Some(PianoClip {
        address: json!({ "track": track.0 }),
        notes: notes.unwrap_or_default(),
        length: content_end(clip.loop_range.map(|l| l.end), clip.offset, clip.length, content.length),
        color: Color32::from_rgb(color.0, color.1, color.2),
        bar_beats,
        grid: PianoGrid::default().fixed_step(bar_beats),
        placement: Placement {
            start: clip.start,
            length: clip.length,
            offset: clip.offset,
            loop_range: clip.loop_range.map(|l| (l.start, l.end)),
        },
        grid_menu: PianoGrid::default(),
        shape: ClipShape {
            offset: clip.offset,
            length: clip.length,
            loop_range: clip.loop_range.map(|l| (l.start, l.end)),
            room: None,
        },
        ghosts: Ghosts::default(),
        scale: content.scale,
        drum_rows: drum_kit_rows(project, track),
        others_first,
        swings: clip.swing.effective(project.transport.swing) > 0.0,
    })
}

/// The rows a drum kit track shows in its piano roll: each populated pad's trigger keys, named
/// by its sound. `None` when the track's instrument is not a drum kit.
fn drum_kit_rows(project: &Project, track: TrackId) -> Option<Vec<(u8, String)>> {
    let channel = project.channel_of_track(track)?;
    let group = channel.devices.iter().find_map(|device| device.as_group().filter(|group| group.drum_kit))?;
    let mut rows: Vec<(u8, String)> = Vec::new();
    for branch in &group.branches {
        let Some(name) = drum_pad_sound(branch) else { continue };
        for key in branch.key_low..=branch.key_high {
            if let Some((_, label)) = rows.iter_mut().find(|(at, _)| *at == key) {
                if !label.split(" + ").any(|already| already == name) {
                    label.push_str(" + ");
                    label.push_str(&name);
                }
            } else {
                rows.push((key, name.clone()));
            }
        }
    }
    rows.sort_unstable_by_key(|(key, _)| *key);
    Some(rows)
}

/// Whether `device` is a MIDI effect, from the model alone (no session or plug-in catalog needed).
fn device_is_midi_effect(device: &Device) -> bool {
    match &device.kind {
        DeviceKind::Builtin(id) => {
            suhina_device_registry::info(id).is_some_and(|info| info.role == suhina_device_api::Role::MidiEffect)
        }
        DeviceKind::Sd => device
            .state
            .as_deref()
            .and_then(|state| std::str::from_utf8(state).ok())
            .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok())
            .is_some_and(|graph| graph.role == suhina_device_sdk::DeviceRole::MidiEffect),
        _ => false,
    }
}

/// The name a pad's sound shows in the piano roll's row, or `None` when the pad has no playable
/// instrument (an empty chain, leading MIDI effects only, or a Sampler without a sample).
fn drum_pad_sound(branch: &suhina_engine::model::Branch) -> Option<String> {
    let first = branch.devices.iter().find(|device| !device_is_midi_effect(device))?;
    match &first.kind {
        DeviceKind::Builtin(id) if id == "sampler" => {
            let file = first.sample_file()?;
            let path = std::path::Path::new(file);
            let name = path.file_stem().or_else(|| path.file_name()).map(|stem| stem.to_string_lossy().into_owned())?;
            (!name.is_empty()).then_some(name)
        }
        DeviceKind::Builtin(id) => suhina_device_registry::info(id)
            .is_some_and(|info| info.role == suhina_device_api::Role::Instrument)
            .then(|| drum_device_name(first)),
        DeviceKind::Sd => {
            let instrument = first
                .state
                .as_deref()
                .and_then(|state| std::str::from_utf8(state).ok())
                .and_then(|text| suhina_device_sdk::DeviceGraph::from_sd(text).ok())
                .is_some_and(|graph| graph.role == suhina_device_sdk::DeviceRole::Instrument);
            instrument.then(|| drum_device_name(first))
        }
        DeviceKind::Group(group) => Some(match (first.name.as_str(), group.branches.len()) {
            ("Layers", 1) if !group.drum_kit => "1 layer".to_string(),
            ("Layers", count) if !group.drum_kit => format!("{count} layers"),
            _ => drum_device_name(first),
        }),
        DeviceKind::Faust { .. } | DeviceKind::Foreign { .. } => first.instrument.then(|| drum_device_name(first)),
        DeviceKind::Clap { .. }
        | DeviceKind::Vst2 { .. }
        | DeviceKind::Vst3 { .. }
        | DeviceKind::Au { .. }
        | DeviceKind::Au3 { .. } => Some(drum_device_name(first)),
    }
}

fn drum_device_name(device: &Device) -> String {
    device.name.rsplit(" · ").next().unwrap_or(&device.name).to_string()
}

/// Where the part of the content a clip plays ends, in content beats: its loop's end when it
/// loops, else its offset and length; at least a beat.
pub(super) fn content_end(loop_end: Option<f64>, offset: f64, length: f64, content_length: f64) -> f64 {
    let end = loop_end.unwrap_or(offset + length);
    let end = if end.is_finite() && end > 0.0 { end } else { content_length };
    if end.is_finite() { end.clamp(1.0, f64::from(BEAT_LIMIT)) } else { 4.0 }
}
