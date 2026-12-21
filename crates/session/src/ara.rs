// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ARA document a plug-in that edits clips is loaded with (ADR 0033): the audio clips on
//! its track's arrangement lanes as playback regions, each file they play as an audio source in
//! shared memory.
//!
//! For now a clip is described as it plays at its file's own speed: a warped clip's start and
//! end follow the song, but the plug-in reads it unstretched. A looped clip is one region for
//! each pass through its loop, all of the same modification, so an edit plays in every repeat.

use crate::CommandError;
use suhina_engine::AudioPool;
use suhina_model::{Clip, ClipAudio, ClipContent, ContentId, Device, DeviceId, LaneData, Project, TrackId};
use suhina_plugins::protocol::{AraDocument, AraNote, AraRegion, AraSource, MAX_ARA_OBJECTS};
use suhina_plugins::{AudioSource, SavedState};

/// Whether the plug-in device is loaded bound to its track's audio clips: it is the channel's
/// clip host (a clip's **Edit with**, `clip.setAra`), or its state, the saved one or the one
/// kept over a restart, holds an ARA archive, as a device bound before this rule keeps its
/// edits, unless it was switched to an insert (`device.setAra` off, [`Device::is_ara_insert`]),
/// which keeps them unbound for when it is switched on again. Any other plug-in is an insert,
/// even one that supports ARA (ADR 0033, amendment: an
/// ARA plug-in in a chain is an insert): one that crashes while bound takes the document every
/// track of it shares down with it.
pub(crate) fn binds_clips(device: &Device, state: Option<&SavedState>) -> bool {
    device.clip_host
        || (!device.is_ara_insert() && state.is_some_and(|s| suhina_plugins::protocol::carries_ara_archive(&s.data)))
}

/// An older device bound by the ARA archive in its saved state, not a clip host and not switched
/// to an insert (`device.setAra` off).
pub(crate) fn legacy_archive_bound(device: &Device) -> bool {
    !device.clip_host
        && !device.is_ara_insert()
        && device.state.as_deref().is_some_and(suhina_plugins::protocol::carries_ara_archive)
}

/// The notes an ARA plug-in found in a clip (#720), for the arrangement to draw over its
/// waveform: times in seconds from the clip's start, and the lowest and highest pitch.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipNotes {
    pub notes: std::sync::Arc<[AraNote]>,
    pub low: u8,
    pub high: u8,
}

impl ClipNotes {
    /// `None` for no notes.
    pub(crate) fn new(notes: Vec<AraNote>) -> Option<Self> {
        let low = notes.iter().map(|n| n.pitch).min()?;
        let high = notes.iter().map(|n| n.pitch).max()?;
        Some(Self { notes: notes.into(), low, high })
    }
}

/// The extension on a content whose file is a stage's printed WAV.
const ARA_RENDER: &str = "araRender";

/// Marks `content` as an ARA stage's printed WAV, so its source keeps the render identity when
/// it feeds an editor, even after an upstream stage is removed.
pub(crate) fn mark_render_content(content: &mut ClipContent) {
    if !is_render_content(content) {
        content.extensions.0.push(suhina_model::Extension {
            format: "suhina".into(),
            key: ARA_RENDER.into(),
            data: Vec::new(),
        });
    }
}

/// Whether `content` is an ARA stage's printed WAV.
pub(crate) fn is_render_content(content: &ClipContent) -> bool {
    content.extensions.0.iter().any(|e| e.format == "suhina" && e.key == ARA_RENDER)
}

/// Marks the content `id`, when the project holds it, as an ARA render print.
pub(crate) fn mark_render_content_id(project: &mut Project, id: ContentId) {
    if let Some(content) = project.contents.iter_mut().find(|c| c.id == id) {
        mark_render_content(content);
    }
}

/// What a track's document holds, without the samples: its name, the files its clips play (by
/// audio pool key) and the regions, whose `source` is an index into those files. Cheap to work
/// out, so a change in the clips can be noticed ([`Layout::of`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Layout {
    name: String,
    /// The track's place among the project's tracks.
    order: u32,
    tempo_bpm: f64,
    /// The song's tempo map and time signatures for the plug-in's musical context, so its
    /// timeline counts bars as the song does.
    tempo: Vec<(f64, f64)>,
    bars: Vec<(u32, u32, f64)>,
    files: Vec<(String, String, String)>,
    regions: Vec<AraRegion>,
}

impl Layout {
    /// The layout for the plug-in device at `device` (its index in the chain) on `track`: the
    /// enabled audio clips that play through it whose files the pool holds.
    pub(crate) fn of(project: &Project, audio: &AudioPool, track: TrackId, device: usize) -> Self {
        let name = project.shown_track_name(track);
        let order =
            project.tracks.iter().position(|t| t.id == track).map_or(0, |i| u32::try_from(i).unwrap_or(u32::MAX));
        let map = project.transport.tempo_map(1.0);
        let mut files: Vec<(String, String, String)> = Vec::new();
        let mut regions = Vec::new();
        let clips = project.arrangement.lanes.iter().filter(|l| l.track == Some(track)).flat_map(|l| &l.clips);
        // A clip host's regions are the clips that name it (#990, ADR 0033 › Amendment: several
        // ARA plug-ins on a track); on a track with no clip host, an ARA plug-in from before clips
        // named theirs (bound by its archive) has every audio clip of its track.
        let hosted = !project.clip_hosts(track).is_empty();
        let host =
            project.channel_of_track(track).and_then(|c| c.devices.get(device)).filter(|d| d.clip_host).map(|d| d.id);
        for clip in clips.filter(|c| c.enabled) {
            if regions.len() >= MAX_ARA_OBJECTS || files.len() >= MAX_ARA_OBJECTS {
                break;
            }
            let prior = clip.audio.ara_stages.iter().enumerate().find(|(_, s)| Some(s.host) == host);
            if hosted && prior.is_none() && project.clip_host_of(track, clip) != Some(device) {
                continue;
            }
            let input = prior.map_or(clip.content, |(_, stage)| stage.input);
            let Some(content) = project.content(input) else { continue };
            let lane = content.lanes.iter().find_map(|lane| match &lane.data {
                LaneData::Audio(region) if lane.target.is_none() || lane.target == Some(track) => Some(region),
                _ => None,
            });
            let Some(region) = lane else { continue };
            let key = region.pool_key().into_owned();
            if !audio.files.get(&key).is_some_and(|d| d.channels > 0 && d.sample_rate > 0) {
                continue;
            }
            let mut source = None;
            let live;
            let spans = match prior {
                Some((_, stage)) => &stage.passes,
                None => {
                    live = source_passes(clip, project.transport.tempo_bpm);
                    &live
                }
            };
            for (pass, &[from, length, offset]) in spans.iter().enumerate() {
                if regions.len() >= MAX_ARA_OBJECTS {
                    break;
                }
                let start = map.time_at(clip.start + from);
                let duration = map.time_at(clip.start + from + length) - start;
                if !(start.is_finite() && duration.is_finite() && duration > 0.0 && offset.is_finite()) {
                    continue;
                }
                let index = *source.get_or_insert_with(|| {
                    // A rendered print keeps its source identity after an upstream editor is removed:
                    // the content that came out of a render carries the mark, and an older file's
                    // later stages fall back to their place in the chain.
                    let printed = is_render_content(content)
                        || prior.is_some_and(|(index, _)| index > 0)
                        || (prior.is_none() && !clip.audio.ara_stages.is_empty());
                    let id = if printed { format!("suhina-ara-render-{}", input.0) } else { key.clone() };
                    files.iter().position(|(_, _, identity)| *identity == id).unwrap_or_else(|| {
                        files.push((key.clone(), file_name(&region.file), id));
                        files.len() - 1
                    })
                });
                // The first pass is the clip's own region (its notes, its selection); a repeat
                // of its loop is named after it.
                let id = if pass == 0 { format!("clip-{}", clip.id.0) } else { format!("clip-{}-{pass}", clip.id.0) };
                regions.push(AraRegion {
                    id,
                    name: content.name.clone(),
                    source: index,
                    modification: format!("content-{}", content.id.0),
                    start,
                    duration,
                    offset: offset.max(0.0),
                    clone_of: None,
                });
            }
        }
        let (tempo, bars) = musical_context(project);
        Self { name, order, tempo_bpm: project.transport.tempo_bpm, tempo, bars, files, regions }
    }

    /// For each region, in order, the modification its new one is a copy of, as it was in
    /// `before` (the layout the plug-in has): a clip that got its own content keeps its edits
    /// (ADR 0033 decision 5). The same clip playing another content now (its notes copied on
    /// edit) copies what it played; a new clip copies the region of the same file whose span
    /// holds its own (a paste, a split's second part), the narrowest one. `None` for a
    /// modification the plug-in has already, or with nothing to copy.
    pub(crate) fn clone_origins(&self, before: &Layout) -> Vec<Option<String>> {
        let file = |layout: &Layout, region: &AraRegion| layout.files.get(region.source).map(|(key, _, _)| key.clone());
        self.regions
            .iter()
            .map(|region| {
                if before.regions.iter().any(|r| r.modification == region.modification) {
                    return None;
                }
                let key = file(self, region)?;
                let same_file = || before.regions.iter().filter(|r| file(before, r).as_ref() == Some(&key));
                if let Some(was) = same_file().find(|r| r.id == region.id) {
                    return Some(was.modification.clone());
                }
                let end = region.offset + region.duration;
                same_file()
                    .filter(|r| r.offset <= region.offset + 1e-6 && r.offset + r.duration >= end - 1e-6)
                    .min_by(|a, b| a.duration.total_cmp(&b.duration))
                    .map(|r| r.modification.clone())
            })
            .collect()
    }

    /// Whether it has the region `id` (`clip-<id>`).
    pub(crate) fn has_region(&self, id: &str) -> bool {
        self.regions.iter().any(|r| r.id == id)
    }

    /// Whether it has no regions: the plug-in then runs without a document.
    pub(crate) fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }
    /// Whether `now` holds the same audio samples as `before` for every file this layout reads.
    pub(crate) fn same_sources(&self, before: &AudioPool, now: &AudioPool) -> bool {
        self.files.iter().all(|(key, _, _)| match (before.files.get(key), now.files.get(key)) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        })
    }

    /// The document, with each file's samples put in shared memory from `audio`. The sources
    /// must live as long as the plug-in does. `None` when there are no regions, or a file's
    /// samples cannot be shared.
    pub(crate) fn document(&self, audio: &AudioPool) -> Option<(AraDocument, Vec<(String, AudioSource)>)> {
        if self.is_empty() {
            return None;
        }
        let mut sources = Vec::with_capacity(self.files.len());
        let document = self.document_with(audio, &mut sources)?;
        Some((document, sources))
    }

    /// The document for a plug-in already bound to one, for an update: the files `kept` holds
    /// in shared memory (by audio pool key) are named as they are, and the others are put
    /// there from `audio` and added to `kept`. It may have no regions (every clip gone).
    /// `None` when a file's samples cannot be shared.
    pub(crate) fn document_with(
        &self,
        audio: &AudioPool,
        kept: &mut Vec<(String, AudioSource)>,
    ) -> Option<AraDocument> {
        let mut described = Vec::with_capacity(self.files.len());
        for (key, name, id) in &self.files {
            let address = match kept.iter().find(|(k, _)| k == key) {
                Some((_, source)) => source.address(),
                None => {
                    let data = audio.files.get(key)?;
                    let made = AudioSource::from_interleaved(
                        &data.samples,
                        u32::from(data.channels),
                        f64::from(data.sample_rate),
                    )
                    .ok()?;
                    let address = made.address();
                    kept.push((key.clone(), made));
                    address
                }
            };
            described.push(AraSource { id: id.clone(), name: name.clone(), address });
        }
        Some(AraDocument {
            name: self.name.clone(),
            document: String::new(),
            sequence: self.name.clone(),
            order: self.order,
            tempo_bpm: self.tempo_bpm,
            tempo: self.tempo.clone(),
            bars: self.bars.clone(),
            sources: described,
            regions: self.regions.clone(),
        })
    }
}

/// A bar signature for ARA: numerator, denominator, and the quarter note of the bar's start.
type BarSignature = (u32, u32, f64);

/// The song's tempo map as ARA tempo entries (seconds, quarter notes) and its time signatures
/// as bar signatures (numerator, denominator, quarter note of the bar's start). A beat is a
/// quarter note. Between two entries ARA takes the tempo as even, so a ramp gets one a beat.
fn musical_context(project: &Project) -> (Vec<(f64, f64)>, Vec<BarSignature>) {
    let transport = &project.transport;
    let map = transport.tempo_map(1.0);
    let mut changes: Vec<&suhina_model::TempoPoint> =
        transport.tempo_changes.iter().filter(|p| p.beat.is_finite() && p.beat > 0.0).collect();
    changes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut beats: Vec<f64> = vec![0.0];
    let mut ramp = false;
    for change in &changes {
        if ramp {
            let mut beat = beats.last().copied().unwrap_or(0.0).floor() + 1.0;
            while beat < change.beat && beats.len() < MAX_ARA_OBJECTS - 2 {
                beats.push(beat);
                beat += 1.0;
            }
        }
        if beats.last().is_some_and(|last| change.beat > *last) && beats.len() < MAX_ARA_OBJECTS - 1 {
            beats.push(change.beat);
        }
        ramp = change.ramp;
    }
    // One past the last, so the last tempo is known too.
    beats.push(beats.last().copied().unwrap_or(0.0) + 1.0);
    let tempo: Vec<(f64, f64)> = beats.iter().map(|&beat| (map.time_at(beat), beat)).collect();
    let tempo = if tempo.windows(2).all(|w| w[1].0 > w[0].0) && tempo.iter().all(|(s, _)| s.is_finite()) {
        tempo
    } else {
        Vec::new()
    };
    let meter = transport.meter();
    let first = transport.time_signature;
    let mut bars = vec![(u32::from(first.numerator), u32::from(first.denominator), 0.0)];
    for (_, beat, signature) in meter.changes().take(MAX_ARA_OBJECTS - 1) {
        if bars.last().is_some_and(|(_, _, at)| beat > *at) {
            bars.push((u32::from(signature.numerator), u32::from(signature.denominator), beat));
        }
    }
    (tempo, bars)
}

/// The stretches a clip plays, as the engine plays them: each as (beats from the clip's start,
/// the content beat it starts at, its length in beats). One without a loop; with one, the part
/// up to the loop's end and then a pass through the loop for each repeat, the last cut at the
/// clip's end.
fn passes(clip: &Clip) -> Vec<(f64, f64, f64)> {
    let length = clip.length;
    let looped = clip.loop_range.filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start);
    let Some(range) = looped else { return vec![(0.0, clip.offset, length)] };
    let (start, end) = (range.start, range.end);
    let mut beat = if clip.offset >= end { start } else { clip.offset };
    let mut passes = Vec::new();
    let mut from = 0.0;
    while from < length - 1e-9 && passes.len() < MAX_ARA_OBJECTS {
        let take = (end - beat).min(length - from);
        if take <= 1e-9 {
            break;
        }
        passes.push((from, beat, take));
        from += take;
        beat = start;
    }
    passes
}

/// Seconds into the file at the content's `beat`, as the engine reads it: through the warp
/// markers of a warped region that has two or more, otherwise at `tempo_bpm`.
fn file_seconds(audio: &ClipAudio, beat: f64, tempo_bpm: f64) -> f64 {
    let mut markers: Vec<(f64, f64)> = audio
        .warp_markers
        .iter()
        .filter(|m| m.time.is_finite() && m.audio_time.is_finite())
        .map(|m| (m.time, m.audio_time))
        .collect();
    markers.sort_by(|a, b| a.0.total_cmp(&b.0));
    markers.dedup_by(|a, b| a.0 == b.0);
    if audio.warped && markers.len() >= 2 {
        let i = markers.partition_point(|(b, _)| *b <= beat).clamp(1, markers.len() - 1);
        let (Some(&(b0, s0)), Some(&(b1, s1))) = (markers.get(i - 1), markers.get(i)) else { return 0.0 };
        return if b1 > b0 { s0 + (beat - b0) * (s1 - s0) / (b1 - b0) } else { s0 };
    }
    let bpm = if tempo_bpm.is_finite() && tempo_bpm > 0.0 { tempo_bpm } else { 120.0 };
    beat * 60.0 / bpm
}

fn file_name(file: &str) -> String {
    file.rsplit(['/', '\\']).next().unwrap_or(file).to_string()
}

pub(crate) fn source_passes(clip: &Clip, tempo: f64) -> Vec<[f64; 3]> {
    passes(clip)
        .into_iter()
        .map(|(from, beat, length)| [from, length, file_seconds(&clip.audio, beat, tempo).max(0.0)])
        .collect()
}

/// The contents a clip's printed stages read as their inputs, distinct and not its own content,
/// for a clipboard so a paste in another project has them.
pub(crate) fn stage_contents(project: &Project, clips: &[Clip]) -> Vec<ClipContent> {
    let mut out: Vec<ClipContent> = Vec::new();
    for clip in clips {
        for stage in &clip.audio.ara_stages {
            if stage.input == clip.content || out.iter().any(|c| c.id == stage.input) {
                continue;
            }
            if let Some(content) = project.content(stage.input) {
                out.push(content.clone());
            }
        }
    }
    out
}

/// Remaps a copied clip's stage inputs through `map`, copying any input content not yet in the
/// project (from `available`, or from the project when the copy stays in it) to a content of its
/// own. The caller puts the clip's new content id in `map` before calling, so a stage that reads
/// the clip's own content follows it.
pub(crate) fn remap_stage_inputs(
    project: &mut Project,
    clip: &mut Clip,
    available: &[ClipContent],
    map: &mut std::collections::BTreeMap<ContentId, ContentId>,
) -> Result<(), CommandError> {
    for stage in &mut clip.audio.ara_stages {
        if let Some(&id) = map.get(&stage.input) {
            stage.input = id;
            continue;
        }
        let source = available
            .iter()
            .find(|c| c.id == stage.input)
            .or_else(|| project.content(stage.input))
            .cloned()
            .ok_or("a copied clip's ARA stage input is missing")?;
        let id = crate::commands::new_content_id(project)?;
        project.contents.push(ClipContent { id, linked: false, ..source });
        map.insert(stage.input, id);
        stage.input = id;
    }
    Ok(())
}

/// The clip hosts an ARA edit names: its live owner and the hosts of its printed stages, with
/// their names and kinds so a copy on another track or project can make matching hosts there.
pub(crate) fn host_devices(project: &Project, clips: &[Clip]) -> Vec<(DeviceId, String, suhina_model::DeviceKind)> {
    let mut ids: Vec<DeviceId> = Vec::new();
    for clip in clips {
        if let Some(id) = clip.ara.filter(|id| id.is_some())
            && !ids.contains(&id)
        {
            ids.push(id);
        }
        for stage in &clip.audio.ara_stages {
            if !ids.contains(&stage.host) {
                ids.push(stage.host);
            }
        }
    }
    ids.into_iter()
        .filter_map(|id| project.all_devices().find(|d| d.id == id).map(|d| (id, d.name.clone(), d.kind.clone())))
        .collect()
}

/// Makes sure every ARA host the `clips` read exists as a clip host of `track` (reusing a host of
/// the same plug-in kind, or adding one after the track's other clip hosts), then names each
/// clip's live host and stage hosts to the destination host. Used when copied or moved clips with
/// their edits arrive on another track.
pub(crate) fn remap_hosts(
    project: &mut Project,
    track: TrackId,
    clips: &mut [Clip],
    hosts: &[(DeviceId, String, suhina_model::DeviceKind)],
) -> Result<(), CommandError> {
    let mut needed: Vec<DeviceId> = Vec::new();
    for clip in clips.iter() {
        if let Some(id) = clip.ara.filter(|id| id.is_some())
            && hosts.iter().any(|(old, ..)| *old == id)
            && !needed.contains(&id)
        {
            needed.push(id);
        }
        for stage in &clip.audio.ara_stages {
            if hosts.iter().any(|(old, ..)| *old == stage.host) && !needed.contains(&stage.host) {
                needed.push(stage.host);
            }
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let Some(channel_id) = project.track(track).and_then(|t| t.channel) else { return Ok(()) };
    let mut added = false;
    for old in &needed {
        let Some((_, name, kind)) = hosts.iter().find(|(id, ..)| id == old) else { continue };
        let Some(channel) = project.channel_mut(channel_id) else { return Ok(()) };
        if channel.devices.iter().any(|d| d.clip_host && d.kind == *kind) {
            continue;
        }
        let at = channel.devices.iter().take_while(|d| d.clip_host).count();
        let device = suhina_model::Device { clip_host: true, ..Device::new(name.clone(), kind.clone()) };
        channel.devices.insert(at, device);
        added = true;
    }
    if added {
        project.assign_ids().map_err(|e| CommandError::new(e.to_string()))?;
    }
    let channel = project.channel_of_track(track).ok_or("the track has no channel")?;
    let mut mapping: Vec<(DeviceId, DeviceId)> = Vec::new();
    for old in &needed {
        let Some((_, _, kind)) = hosts.iter().find(|(id, ..)| id == old) else { continue };
        if let Some(device) = channel.devices.iter().find(|d| d.clip_host && d.kind == *kind) {
            mapping.push((*old, device.id));
        }
    }
    let map = |id: DeviceId| mapping.iter().find(|(old, _)| *old == id).map(|(_, new)| *new);
    for clip in clips {
        if let Some(new) = clip.ara.and_then(map) {
            clip.ara = Some(new);
        }
        for stage in &mut clip.audio.ara_stages {
            if let Some(new) = map(stage.host) {
                stage.host = new;
            }
        }
    }
    Ok(())
}

/// Removes a clip's ARA editing for a copy that starts on another track without edits: its
/// source goes back to the audio before the first printed stage, and its stages and live owner
/// are dropped.
pub(crate) fn strip_edits(clip: &mut Clip) {
    if clip.ara.is_none() && clip.audio.ara_stages.is_empty() {
        return;
    }
    if let Some(first) = clip.audio.ara_stages.first() {
        clip.content = first.input;
        clip.offset = 0.0;
        clip.loop_range = None;
    }
    clip.audio.ara_stages.clear();
    clip.ara = None;
}

#[cfg(test)]
#[path = "ara_tests.rs"]
mod tests;
