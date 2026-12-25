// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reversing audio clips (`docs/spec/arrangement-editing.md` › Reverse). The audio is written
//! backwards to a new file next to the project and the clip plays that file, so playback, warping,
//! drawing and export need nothing of their own for it; the source file is never changed. What the
//! clip has on its content's beats (warp markers, gain envelope, loop and start marker) is mirrored
//! with the audio, so the clip plays the same part backwards.

use std::path::Path;

use serde_json::{Value, json};
use suhina_model::{
    AudioRegion, Clip, ContentId, Extension, GainPoint, LaneData, LoopRange, Project, TrackId, WarpMarker,
};

use crate::audio_timing::{Mapping, region_on};
use crate::commands::Args;
use crate::editing::{free_path, sanitized};
use crate::notes::{ClipAt, clip_at, clip_mut, locate};
use crate::{CommandError, Session};

/// The folder next to the project file that reversed audio is written to.
const REVERSED_FOLDER: &str = "Reversed";
/// The content's note of the file it is the reverse of, so reversing again goes back to it.
const EXTENSION: (&str, &str) = ("suhina", "reversedFrom");
/// Shortest a clip or loop is left by a reverse, in beats.
const SHORTEST: f64 = 1.0 / 64.0;

/// Whether the content plays a reversed copy of another file.
pub fn is_reversed(project: &Project, content: ContentId) -> bool {
    original(project, content).is_some()
}

/// The region `content` was reversed from.
fn original(project: &Project, content: ContentId) -> Option<AudioRegion> {
    let extensions = &project.content(content)?.extensions.0;
    let data = &extensions.iter().find(|e| (e.format.as_str(), e.key.as_str()) == EXTENSION)?.data;
    let v: Value = serde_json::from_slice(data).ok()?;
    let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let whole = |key: &str| v.get(key).and_then(Value::as_u64);
    Some(AudioRegion {
        file: text("file")?,
        absolute_file: text("absoluteFile"),
        sample_rate: whole("sampleRate").and_then(|n| u32::try_from(n).ok()),
        channels: whole("channels").and_then(|n| u16::try_from(n).ok()),
        duration_seconds: v.get("seconds").and_then(Value::as_f64),
        stream: whole("stream").and_then(|n| u16::try_from(n).ok()),
    })
}

fn remembered(region: &AudioRegion) -> Extension {
    let v = json!({
        "file": region.file,
        "absoluteFile": region.absolute_file,
        "sampleRate": region.sample_rate,
        "channels": region.channels,
        "seconds": region.duration_seconds,
        "stream": region.stream,
    });
    Extension { format: EXTENSION.0.into(), key: EXTENSION.1.into(), data: v.to_string().into_bytes() }
}

/// The clips that share one content, which get one reversed file between them.
struct Group {
    content: ContentId,
    track: TrackId,
    source: AudioRegion,
    clips: Vec<(ClipAt, Clip)>,
}

/// `clip.reverse`: plays each named audio clip backwards, or forwards again when it is reversed;
/// with `reversed`, only the clips that are not already that way turn. Linked copies turn
/// together. Nothing changes when any of the clips cannot be reversed.
pub(crate) fn reverse(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let wanted = Args::new(params).opt_bool("reversed")?;
    let mut groups = groups(session, params)?;
    groups.retain(|g| wanted != Some(is_reversed(&session.project, g.content)));
    let tempo = session.project.transport.tempo_bpm;

    // Every clip is worked out before any file is written or anything changes.
    let mut regions = Vec::with_capacity(groups.len());
    for group in &mut groups {
        let data = session
            .audio()
            .files
            .get(group.source.pool_key().as_ref())
            .cloned()
            .ok_or("the clip's audio file is missing")?;
        if data.frames() == 0 || data.sample_rate == 0 {
            return Err("the clip's audio file is empty".into());
        }
        let seconds = data.frames() as f64 / f64::from(data.sample_rate);
        for (at, clip) in &mut group.clips {
            mirror(clip, *at, seconds, tempo)?;
        }
        regions.push(data);
    }

    let mut written: Vec<(AudioRegion, AudioRegion)> = Vec::new();
    let mut ids = Vec::new();
    let mut files = Vec::new();
    for (group, data) in groups.into_iter().zip(regions) {
        // A reversed clip goes back to the file it came from; with that file not loaded, the
        // reversed one is reversed, which plays forwards all the same.
        let came_from = original(&session.project, group.content);
        let restoring = came_from.is_some();
        let back = came_from.filter(|r| session.audio().files.contains_key(r.pool_key().as_ref()));
        let region = match back.or_else(|| written.iter().find(|w| w.0 == group.source).map(|w| w.1.clone())) {
            Some(region) => region,
            None => {
                let region = write_reversed(session, &group.source, &data)?;
                written.push((group.source.clone(), region.clone()));
                region
            }
        };
        files.push(region.file.clone());

        let p = &mut session.project;
        let mut content = p.content(group.content).cloned().ok_or("the clip's content is missing")?;
        content.id =
            ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?);
        content.extensions.0.retain(|e| (e.format.as_str(), e.key.as_str()) != EXTENSION);
        if !restoring {
            content.extensions.0.push(remembered(&group.source));
        }
        let lanes: &mut Vec<_> = &mut content.lanes;
        for lane in lanes {
            if let LaneData::Audio(audio) = &mut lane.data
                && *audio == group.source
            {
                *audio = region.clone();
            }
        }
        let id = content.id;
        p.contents.push(content);
        for (at, mut clip) in group.clips {
            clip.content = id;
            ids.push(clip.id.0);
            *clip_mut(p, at).ok_or("the clip is missing")? = clip;
        }
    }
    Ok(json!({ "clips": ids, "files": files }))
}

/// The clips `params` names (`clips`, or one clip by itself), and the linked copies of each,
/// grouped by content.
fn groups(session: &Session, params: &Value) -> Result<Vec<Group>, CommandError> {
    let p = &session.project;
    let named: Vec<Value> = match Args::new(params).value("clips") {
        None => vec![params.clone()],
        Some(Value::Array(list)) if !list.is_empty() => list.clone(),
        Some(_) => return Err("clips must be a list of at least one clip".into()),
    };
    let mut groups: Vec<Group> = Vec::new();
    for entry in &named {
        let (at, content, track) = locate(p, entry)?;
        let clip = clip_at(p, at).ok_or("the clip is missing")?;
        let source = region_on(p, content, track).cloned().ok_or("only an audio clip can be reversed")?;
        if p.clip_host_of(track, clip).is_some() || !clip.audio.ara_stages.is_empty() {
            return Err("a clip edited by an ARA plug-in cannot be reversed; consolidate it first".into());
        }
        match groups.iter_mut().find(|g| g.content == content) {
            Some(group) => {
                if !group.clips.iter().any(|(a, _)| same(*a, at)) {
                    group.clips.push((at, clip.clone()));
                }
            }
            None => groups.push(Group { content, track, source, clips: vec![(at, clip.clone())] }),
        }
    }
    for group in &mut groups {
        if !p.content(group.content).is_some_and(|c| c.linked) {
            continue;
        }
        for (at, clip) in linked_clips(p, group.content) {
            if p.clip_host_of(group.track, clip).is_some() || !clip.audio.ara_stages.is_empty() {
                return Err("a linked copy is edited by an ARA plug-in and cannot be reversed".into());
            }
            if !group.clips.iter().any(|(a, _)| same(*a, at)) {
                group.clips.push((at, clip.clone()));
            }
        }
    }
    Ok(groups)
}

fn same(a: ClipAt, b: ClipAt) -> bool {
    match (a, b) {
        (ClipAt::Arrangement(a, b), ClipAt::Arrangement(c, d)) | (ClipAt::Slot(a, b), ClipAt::Slot(c, d)) => {
            (a, b) == (c, d)
        }
        _ => false,
    }
}

fn linked_clips(p: &Project, content: ContentId) -> Vec<(ClipAt, &Clip)> {
    let arranged =
        p.arrangement.lanes.iter().enumerate().flat_map(|(l, lane)| {
            lane.clips.iter().enumerate().map(move |(i, clip)| (ClipAt::Arrangement(l, i), clip))
        });
    let launched = p.launcher.columns.iter().enumerate().flat_map(|(c, column)| {
        column.slots.iter().enumerate().filter_map(move |(s, slot)| Some((ClipAt::Slot(c, s), slot.clip.as_ref()?)))
    });
    arranged.chain(launched).filter(|(_, clip)| clip.content == content).collect()
}

/// Turns what `clip` has on its content's beats round with its audio of `seconds`: a beat `b`
/// becomes `end - b`, where `end` is the sum of the beats of the file's first and last moment.
fn mirror(clip: &mut Clip, at: ClipAt, seconds: f64, tempo: f64) -> Result<(), CommandError> {
    let cannot = "the clip's warp markers run backwards: reset its warp (Reset warp) first";
    let mapping = Mapping::of(&clip.audio, tempo).ok_or(cannot)?;
    let end = mapping.beat(0.0) + mapping.beat(seconds);
    if !end.is_finite() {
        return Err("the clip's warp is not usable: reset it first".into());
    }
    let rate = match mapping {
        Mapping::Linear { rate, .. } => rate,
        Mapping::Warp(_) => 1.0,
    };

    // Markers an unwarped clip keeps for when it is warped again turn round on their own beats.
    let mut kept = clip.audio.clone();
    kept.warped = true;
    let marker_end = match Mapping::of(&kept, tempo) {
        Some(m @ Mapping::Warp(_)) => m.beat(0.0) + m.beat(seconds),
        _ => end,
    };
    clip.audio.warp_markers = clip
        .audio
        .warp_markers
        .iter()
        .rev()
        .map(|m| WarpMarker { time: marker_end - m.time, audio_time: seconds - m.audio_time })
        .collect();
    clip.audio.warp_markers.sort_by(|a, b| a.time.total_cmp(&b.time));

    // Each segment's curve goes with it, seen from its other end.
    let points = &clip.audio.gain_envelope;
    let mirrored: Vec<GainPoint> = (0..points.len())
        .rev()
        .filter_map(|i| {
            let point = points.get(i)?;
            let mut turned = GainPoint::new((end - point.beat).max(0.0), point.db);
            if let Some(before) = i.checked_sub(1).and_then(|j| points.get(j)) {
                let c = before.curve;
                (turned.curve.x1, turned.curve.y1) = (1.0 - c.x2, 1.0 - c.y2);
                (turned.curve.x2, turned.curve.y2) = (1.0 - c.x1, 1.0 - c.y1);
            }
            Some(turned)
        })
        .collect();
    clip.audio.gain_envelope = mirrored;

    // The part played: from the start marker, round the loop, to the clip's end.
    let looped = clip.loop_range.filter(|r| r.end > r.start);
    let from = match looped {
        Some(r) if clip.offset >= r.end => r.start,
        _ => clip.offset,
    };
    let mut to = from + clip.length * rate;
    if let Some(r) = looped
        && to > r.end
    {
        let over = (to - r.start).rem_euclid(r.end - r.start);
        to = if over < 1e-9 { r.end } else { r.start + over };
    }
    let mut offset = end - to;
    if let Some(r) = looped {
        let start = (end - r.end).max(0.0);
        clip.loop_range = Some(LoopRange { start, end: (end - r.start).max(start + SHORTEST) });
    } else if offset < 0.0 {
        // The clip ran past the file's end: that silence would now come first, so an
        // arrangement clip starts where the sound does and a slot's clip starts on it.
        if let ClipAt::Arrangement(..) = at {
            let trim = -offset / rate;
            if clip.length - trim < SHORTEST {
                return Err("the clip plays past the end of its audio: there is nothing to reverse".into());
            }
            clip.start += trim;
            clip.length -= trim;
            clip.fit_fades();
        }
    }
    offset = offset.max(0.0);
    clip.offset = offset;
    Ok(())
}

/// Writes `data` backwards to a new WAV file in the project's folder, and returns the region that
/// plays it. The audio joins the session's pool.
fn write_reversed(
    session: &mut Session,
    source: &AudioRegion,
    data: &suhina_engine::AudioData,
) -> Result<AudioRegion, CommandError> {
    use suhina_media::write::{AudioFileSpec, WriteMode, write_audio_file};

    let folder = session
        .source()
        .and_then(Path::parent)
        .map(|f| f.join(REVERSED_FOLDER))
        .ok_or("save the project first: reversed audio is written to a folder next to the project file")?;
    let mut samples = Vec::with_capacity(data.frames().saturating_mul(2));
    for frame in (0..data.frames()).rev() {
        let (left, right) = data.frame_at(frame as f64);
        samples.push(left);
        samples.push(right);
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    let stem = Path::new(&source.file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = match source.stream {
        None => sanitized(&stem),
        Some(stream) => format!("{} stem {stream}", sanitized(&stem)),
    };
    let path = free_path(&folder, &format!("{stem} reversed"))?;
    write_audio_file(&path, &samples, &AudioFileSpec::float_wav(data.sample_rate), WriteMode::Replace)
        .map_err(|e| format!("could not write {e}"))?;
    let key = crate::files::absolute(&path).display().to_string();
    let rate = data.sample_rate;
    let seconds = data.frames() as f64 / f64::from(rate);
    session.add_audio(key.clone(), suhina_engine::AudioData { sample_rate: rate, channels: 2, samples });
    Ok(AudioRegion {
        file: key.clone(),
        absolute_file: Some(key),
        sample_rate: Some(rate),
        channels: Some(2),
        duration_seconds: Some(seconds),
        stream: None,
    })
}
