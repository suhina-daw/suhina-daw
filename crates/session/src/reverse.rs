// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reversing audio clips (`docs/spec/arrangement-editing.md` › Reverse). The audio is written
//! backwards to a new file next to the project and the clip plays that file, so playback, warping,
//! drawing and export need nothing of their own for it; the source file is never changed. What the
//! clip has on its content's beats (warp markers, gain envelope, loop and start marker) is mirrored
//! with the audio, so the clip plays the same part backwards.

use std::path::Path;
use std::sync::{Arc, Weak};
use suhina_engine::AudioData;

use serde_json::{Value, json};
use suhina_model::{
    AudioRegion, Clip, ContentId, Extension, GainPoint, LaneData, LoopRange, Project, TrackId, WarpMarker,
};
use suhina_project_file::REVERSED_FROM;

use crate::audio_timing::{Mapping, region_on};
use crate::commands::Args;
use crate::editing::{free_path, sanitized};
use crate::notes::{ClipAt, clip_at, clip_mut, locate};
use crate::{CommandError, Session, freeze_lock};

/// The folder next to the project file that reversed audio is written to.
pub const REVERSED_FOLDER: &str = "Reversed";
/// Shortest a clip or loop is left by a reverse, in beats.
const SHORTEST: f64 = 1.0 / 64.0;
/// How far a marker may be past another by rounding, in beats.
const ROUNDING: f64 = 1e-6;

/// Whether the content plays a reversed copy of another file.
pub fn is_reversed(project: &Project, content: ContentId) -> bool {
    original(project, content).is_some()
}

/// The region `content` was reversed from.
fn original(project: &Project, content: ContentId) -> Option<AudioRegion> {
    let extensions = &project.content(content)?.extensions.0;
    let data = &extensions.iter().find(|e| (e.format.as_str(), e.key.as_str()) == REVERSED_FROM)?.data;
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
    Extension { format: REVERSED_FROM.0.into(), key: REVERSED_FROM.1.into(), data: v.to_string().into_bytes() }
}

/// A render is reusable only with the same decoded inputs and output, beside this
/// project, and while the file we wrote is still there and unchanged.
pub(crate) struct ReversedFile {
    source: Weak<AudioData>,
    output: Weak<AudioData>,
    region: AudioRegion,
    stamp: (u64, std::time::SystemTime),
}

fn file_stamp(region: &AudioRegion) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::symlink_metadata(&region.file).ok()?;
    meta.is_file().then_some((meta.len(), meta.modified().ok()?))
}

fn cached(session: &Session, source: &AudioRegion, data: &Arc<AudioData>) -> Option<AudioRegion> {
    let entry = session.audio.reversed.get(source.pool_key().as_ref())?;
    let file = &entry.region.file;
    let folder = crate::files::absolute(&session.source()?.parent()?.join(REVERSED_FOLDER));
    if Path::new(file).parent()? != folder
        || !Arc::ptr_eq(&entry.source.upgrade()?, data)
        || !Arc::ptr_eq(&entry.output.upgrade()?, session.audio().files.get(file)?)
        || file_stamp(&entry.region)? != entry.stamp
    {
        return None;
    }
    Some(entry.region.clone())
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
    let tempo = session.project.transport.tempo_map(1.0);

    // Every clip is checked and worked out before any file is written or anything changes.
    for group in &groups {
        refuse_frozen(&session.project, group)?;
    }
    let mut regions = Vec::with_capacity(groups.len());
    for group in &mut groups {
        // An older project can have an unreadable (for example oversized) reversed
        // file. Switching it off only needs the original. If that is missing, reverse
        // the current audio a second time instead.
        let came_from = original(&session.project, group.content);
        let restoring = came_from.is_some();
        let back = came_from.filter(|r| session.load_region(r));
        let source = back.as_ref().unwrap_or(&group.source);
        let data =
            session.audio().files.get(source.pool_key().as_ref()).cloned().ok_or("the clip's audio file is missing")?;
        if data.frames() == 0 || data.sample_rate == 0 {
            return Err("the clip's audio file is empty".into());
        }
        suhina_media::project_sample_count(data.sample_rate, data.channels.min(2), data.frames())
            .map_err(|e| e.to_string())?;
        let seconds = data.frames() as f64 / f64::from(data.sample_rate);
        for (at, clip) in &mut group.clips {
            mirror(clip, *at, seconds, &tempo)?;
        }
        regions.push((data, back, restoring));
    }

    // What each group plays next, and whether that is the file it was reversed from.
    let mut written: Vec<(AudioRegion, AudioRegion)> = Vec::new();
    let mut plays = Vec::with_capacity(groups.len());
    for (group, (data, back, restoring)) in groups.iter().zip(regions) {
        let known = back
            .or_else(|| written.iter().find(|w| w.0 == group.source).map(|w| w.1.clone()))
            .or_else(|| cached(session, &group.source, &data));
        let region = match known {
            Some(region) => region,
            None => match write_reversed(session, &group.source, &data) {
                Ok(region) => {
                    written.push((group.source.clone(), region.clone()));
                    region
                }
                Err(error) => {
                    // A later group's failure leaves no file of an earlier one behind.
                    for (_, region) in &written {
                        let _ = std::fs::remove_file(&region.file);
                        session.drop_audio(&region.file);
                    }
                    return Err(error);
                }
            },
        };
        plays.push((region, restoring));
    }

    let mut ids = Vec::new();
    let mut files = Vec::new();
    for (group, (region, restoring)) in groups.into_iter().zip(plays) {
        files.push(region.file.clone());

        let p = &mut session.project;
        // Keep the ID when every placement moves together. A take or a printed ARA
        // stage can still depend on this input even with a single visible placement.
        let uses = || p.all_clips().chain(p.arrangement.takes.iter().flat_map(|lane| &lane.clips));
        let shared = uses().filter(|c| c.content == group.content).count() > group.clips.len()
            || uses().any(|c| c.audio.ara_stages.iter().any(|stage| stage.input == group.content));
        let id = if shared {
            let mut copy = p.content(group.content).cloned().ok_or("the clip's content is missing")?;
            let id =
                ContentId(p.contents.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many clips")?);
            copy.id = id;
            p.contents.push(copy);
            id
        } else {
            group.content
        };
        let content = p.contents.iter_mut().find(|c| c.id == id).ok_or("the clip's content is missing")?;
        content.extensions.0.retain(|e| (e.format.as_str(), e.key.as_str()) != REVERSED_FROM);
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

        for (at, mut clip) in group.clips {
            clip.content = id;
            ids.push(clip.id.0);
            *clip_mut(p, at).ok_or("the clip is missing")? = clip;
        }
    }
    Ok(json!({ "clips": ids, "files": files }))
}

/// Refuses a group with a clip on a frozen track, or one that plays on a frozen track, here
/// rather than by the lock after the edit, so that no file is written first.
fn refuse_frozen(p: &Project, group: &Group) -> Result<(), CommandError> {
    for (at, _) in &group.clips {
        freeze_lock::refuse(p, track_of(p, *at).unwrap_or(group.track), "clips")?;
    }
    for target in p.content(group.content).iter().flat_map(|c| &c.lanes).filter_map(|l| l.target) {
        freeze_lock::refuse(p, target, "clips")?;
    }
    Ok(())
}

/// The track the clip at `at` is on.
fn track_of(p: &Project, at: ClipAt) -> Option<TrackId> {
    match at {
        ClipAt::Arrangement(lane, _) => p.arrangement.lanes.get(lane)?.track,
        ClipAt::Slot(column, _) => p.launcher.columns.get(column).map(|c| c.track),
    }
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
                if !group.clips.iter().any(|(a, _)| *a == at) {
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
            // Each copy's own track says which plug-in it plays through.
            let track = track_of(p, at).unwrap_or(group.track);
            if p.clip_host_of(track, clip).is_some() || !clip.audio.ara_stages.is_empty() {
                return Err("a linked copy is edited by an ARA plug-in and cannot be reversed".into());
            }
            if !group.clips.iter().any(|(a, _)| *a == at) {
                group.clips.push((at, clip.clone()));
            }
        }
    }
    Ok(groups)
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
fn mirror(clip: &mut Clip, at: ClipAt, seconds: f64, map: &suhina_model::TempoMap) -> Result<(), CommandError> {
    let tempo = map.start_bpm();
    let time = crate::audio_timing::PlaybackTime::new(clip, map, matches!(at, ClipAt::Arrangement(..)));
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

    // One loop cannot say either of these backwards, so they are refused.
    let looped = clip.loop_range.filter(|r| r.end > r.start);
    if let Some(r) = looped {
        if clip.offset < r.start - ROUNDING {
            return Err("the clip starts before its loop: move its start marker into the loop to reverse it".into());
        }
        if r.end > end + ROUNDING {
            return Err("the clip's loop runs past the end of its audio: shorten the loop to reverse it".into());
        }
    }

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
    let points = up_to(clip.audio.envelope_points(), end);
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
    let from = match looped {
        Some(r) if clip.offset >= r.end => r.start,
        _ => clip.offset,
    };
    let mut to = from + time.elapsed(clip.start + clip.length) * rate;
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
            let trim = time.position(-offset / rate) - clip.start;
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

/// The envelope of `points` (sorted by beat) up to beat `end`, the file's end: a point past it
/// would come before beat 0 once turned round, so the segment that leads there is cut at `end`,
/// at the level and with the shape it has there.
fn up_to(mut points: Vec<GainPoint>, end: f64) -> Vec<GainPoint> {
    let kept = points.partition_point(|p| p.beat <= end);
    let Some(&past) = points.get(kept) else { return points };
    points.truncate(kept);
    let Some(last) = points.last_mut() else {
        // Every point is past the end: the first one's level holds over the whole file.
        return vec![GainPoint::new(end, past.db)];
    };
    let t = (end - last.beat) / (past.beat - last.beat);
    if t > 0.0 {
        let (share, curve) = match last.curve.split(t) {
            Some(split) => (split.share, split.before),
            None => (last.curve.shape(t), last.curve),
        };
        let db = last.db + (past.db - last.db) * share;
        last.curve = curve;
        points.push(GainPoint::new(end, db));
    }
    points
}

/// Writes `data` backwards to a new WAV file in the project's folder, and returns the region that
/// plays it. The audio joins the session's pool.
fn write_reversed(
    session: &mut Session,
    source: &AudioRegion,
    data: &Arc<AudioData>,
) -> Result<AudioRegion, CommandError> {
    let folder = session
        .source()
        .and_then(Path::parent)
        .map(|f| f.join(REVERSED_FOLDER))
        .ok_or("save the project first: reversed audio is written to a folder next to the project file")?;
    let channels = data.channels.min(2);
    let count =
        suhina_media::project_sample_count(data.sample_rate, channels, data.frames()).map_err(|e| e.to_string())?;
    let mut samples = Vec::new();
    samples.try_reserve_exact(count).map_err(|_| "cannot allocate reversed audio")?;
    // The engine plays the first two channels of multichannel audio. Keep mono mono.
    for frame in data.samples.chunks_exact(usize::from(data.channels)).rev() {
        samples.extend_from_slice(&frame[..usize::from(channels)]);
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    let stem = Path::new(&source.file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = match source.stream {
        None => sanitized(&stem),
        Some(stream) => format!("{} stem {stream}", sanitized(&stem)),
    };
    let path = free_path(&folder, &format!("{stem} reversed"))?;
    suhina_media::write::write_project_wav(&path, &samples, data.sample_rate, channels)
        .map_err(|e| format!("could not write {e}"))?;
    let key = crate::files::absolute(&path).display().to_string();
    let rate = data.sample_rate;
    let seconds = data.frames() as f64 / f64::from(rate);
    session.add_audio(key.clone(), suhina_engine::AudioData { sample_rate: rate, channels, samples });
    let region = AudioRegion {
        file: key.clone(),
        absolute_file: Some(key),
        sample_rate: Some(rate),
        channels: Some(channels),
        duration_seconds: Some(seconds),
        stream: None,
    };
    if let Some(stamp) = file_stamp(&region)
        && let Some(output) = session.audio().files.get(&region.file)
    {
        let entry = ReversedFile {
            source: Arc::downgrade(data),
            output: Arc::downgrade(output),
            region: region.clone(),
            stamp,
        };
        session.audio.reversed.insert(source.pool_key().into_owned(), entry);
    }
    Ok(region)
}
