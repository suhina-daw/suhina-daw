// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing a time selection in the arrangement: a span of beats over some tracks, as the
//! selection rectangle makes it. The commands act on the material inside the span, not on whole
//! clips: a clip that crosses an edge is split there first, as is usual with
//! a time selection (`docs/spec/arrangement-editing.md` › Time selection). Each is one undo step.

use serde_json::{Value, json};
use suhina_model::{ArrangementLane, Clip, ClipContent, Project, TrackId};

use crate::commands::{Args, clip_list, make_room, new_content_id, track_at, track_list};
use crate::editing::{content_rate, split_with};
use crate::{CommandError, Session};

/// The span a command names: `tracks`, `start` before `end`, both at least 0, and the clips it
/// keeps to.
fn span(p: &Project, params: &Value) -> Result<(Vec<TrackId>, f64, f64, Only), CommandError> {
    let tracks = track_list(p, params)?;
    let (start, end) = (Args::new(params).f64("start")?, Args::new(params).f64("end")?);
    if !(start >= 0.0 && end > start && end.is_finite()) {
        return Err(format!("start and end must be beats with 0 ≤ start < end, got {start} and {end}").into());
    }
    Ok((tracks, start, end, Only(Args::new(params).opt_ids("clips")?)))
}

/// The clips a command acts on: those named in `clips` (one row of a stack, #701), or all.
#[derive(Debug, Clone, Default)]
struct Only(Option<Vec<u32>>);

impl Only {
    fn holds(&self, clip: &Clip) -> bool {
        self.0.as_ref().is_none_or(|ids| ids.contains(&clip.id.0))
    }

    /// Clears `from..to` of `clips` as `make_room` does, for the clips held alone: the others
    /// (another row of a stack) stay as they are.
    fn make_room(&self, p: &Project, clips: &mut Vec<Clip>, from: f64, to: f64) {
        let (mut held, others): (Vec<Clip>, Vec<Clip>) = clips.drain(..).partition(|c| self.holds(c));
        make_room(p, &mut held, from, to);
        *clips = others;
        clips.append(&mut held);
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }

    /// A part split off a held clip is held too.
    fn add(&mut self, clip: &Clip) {
        if let Some(ids) = &mut self.0 {
            ids.push(clip.id.0);
        }
    }
}

/// The arrangement lane of `track`, made (with an id of its own) when it has none.
fn lane_of(p: &mut Project, track: TrackId) -> Result<usize, CommandError> {
    if let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) {
        return Ok(lane);
    }
    let name = p.shown_track_name(track);
    let id = p.new_lane_id()?;
    p.arrangement.lanes.push(ArrangementLane { id, name, track: Some(track), clips: Vec::new() });
    Ok(p.arrangement.lanes.len() - 1)
}

/// Splits every clip of lane `lane` that `only` holds and that crosses `at`; each second part is
/// a new clip with an id of its own (ADR 0025), held as its clip was.
fn split_lane_at(p: &mut Project, lane: usize, at: f64, only: &mut Only) -> Result<(), CommandError> {
    let clips: Vec<Clip> = p.arrangement.lanes.get(lane).map(|l| l.clips.clone()).unwrap_or_default();
    let mut out = Vec::with_capacity(clips.len() + 1);
    for clip in clips {
        if only.holds(&clip) && clip.start + 1e-6 < at && at < clip.start + clip.length - 1e-6 {
            let rate = content_rate(p, &clip);
            let (first, mut second) = split_with(&clip, at, rate, p);
            second.id = p.new_clip_id()?;
            only.add(&second);
            out.push(first);
            out.push(second);
        } else {
            out.push(clip);
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    if let Some(l) = p.arrangement.lanes.get_mut(lane) {
        l.clips = out;
    }
    Ok(())
}

/// The clips of the span that `only` holds, each cut to it, with their contents and tracks: what
/// a copy holds.
fn pieces(p: &Project, tracks: &[TrackId], start: f64, end: f64, only: &Only) -> Vec<(TrackId, Clip, ClipContent)> {
    let mut out = Vec::new();
    for &track in tracks {
        let Some(lane) = p.arrangement.lanes.iter().find(|l| l.track == Some(track)) else { continue };
        let held = lane.clips.iter().filter(|c| only.holds(c));
        out.extend(held.filter_map(|c| cut_to_span(p, c, start, end)).map(|(c, cc)| (track, c, cc)));
    }
    out
}

/// `clip` cut to the span and its content, when it has something inside the span.
fn cut_to_span(p: &Project, clip: &Clip, start: f64, end: f64) -> Option<(Clip, ClipContent)> {
    let (s, e) = (clip.start, clip.start + clip.length);
    if e <= start + 1e-9 || s >= end - 1e-9 {
        return None;
    }
    let content = p.content(clip.content).cloned()?;
    let from = s.max(start);
    let rate = content_rate(p, clip);
    let mut piece = clip.clone();
    if from > s {
        piece = split_with(&piece, from, rate, p).1;
    }
    if e > end {
        piece = split_with(&piece, end, rate, p).0;
    }
    Some((piece, content))
}

/// Places copies of `pieces` (each on its own track), moved by `offset` beats, replacing what
/// they cover unless `stack`, of the clips `row` holds alone (one row of a stack, #701; over a
/// take, all); each copy plays content of its own. Returns where they went.
fn place(
    p: &mut Project,
    pieces: Vec<(TrackId, Clip, ClipContent)>,
    offset: f64,
    stack: bool,
    row: &Only,
    ara_contents: &[ClipContent],
    ara_hosts: &[(suhina_model::DeviceId, String, suhina_model::DeviceKind)],
) -> Result<Vec<Value>, CommandError> {
    let mut placed = Vec::with_capacity(pieces.len());
    let mut spans = Vec::new();
    let mut content_map = std::collections::BTreeMap::new();
    for (track, clip, content) in pieces {
        // A part of a take in this project stays one, and takes its takes along (#1078); what came
        // from another project does not know them.
        let span = if p.content(clip.content) == Some(&content) {
            crate::take_carry::span_of_part(p, track, track, &clip, offset)
        } else {
            None
        };
        spans.extend(span);
        let id = if span.is_some() {
            clip.content
        } else {
            let id = new_content_id(p)?;
            p.contents.push(ClipContent { id, linked: false, ..content });
            id
        };
        content_map.insert(clip.content, id);
        let at = clip.start + offset;
        let mut copy = Clip { id: p.new_clip_id()?, content: id, start: at, ..clip };
        crate::ara::remap_stage_inputs(p, &mut copy, ara_contents, &mut content_map)?;
        crate::ara::remap_hosts(p, track, std::slice::from_mut(&mut copy), ara_hosts)?;
        copy.fit_fades();
        let over_takes = p.takes_cover(track, at, at + copy.length);
        let lane = lane_of(p, track)?;
        let mut clips = std::mem::take(&mut p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips);
        if over_takes {
            make_room(p, &mut clips, at, at + copy.length);
        } else if !stack {
            row.make_room(p, &mut clips, at, at + copy.length);
        }
        clips.push(copy.clone());
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        let index = clips.iter().position(|c| c.id == copy.id).unwrap_or_default();
        p.arrangement.lanes.get_mut(lane).ok_or("the lane is missing")?.clips = clips;
        placed.push(json!({ "clip": copy.id.0, "track": track.0, "index": index, "start": at }));
    }
    crate::take_carry::carry(p, &spans, true);
    Ok(placed)
}

/// The clips `only` holds lying inside the span after a split, as `{clip, track, index}`.
fn inside(p: &Project, tracks: &[TrackId], start: f64, end: f64, only: &Only) -> Vec<Value> {
    let mut out = Vec::new();
    for &track in tracks {
        let Some(lane) = p.arrangement.lanes.iter().find(|l| l.track == Some(track)) else { continue };
        for (index, clip) in lane.clips.iter().enumerate() {
            if only.holds(clip) && clip.start >= start - 1e-6 && clip.start + clip.length <= end + 1e-6 {
                out.push(json!({ "clip": clip.id.0, "track": track.0, "index": index }));
            }
        }
    }
    out
}

/// `range.split {tracks, start, end}`: the clips crossing either edge are cut there, so the span
/// is clips of its own; answers with the clips inside it.
/// `range.insertTime {start, end}` (#713): empty time as long as the span, at its start.
pub(crate) fn insert_time(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let start = Args::new(params).f64("start")?;
    let end = Args::new(params).f64("end")?;
    if start < 0.0 || end <= start + 1e-6 || end > suhina_engine::MAX_START_BEAT {
        return Err(
            format!("start and end must be from 0 to {}, end after start", suhina_engine::MAX_START_BEAT).into()
        );
    }
    let length = end - start;
    let after = |beat: f64| beat >= start - 1e-9;
    let p = &mut session.project;
    let last = p
        .arrangement
        .lanes
        .iter()
        .flat_map(|l| &l.clips)
        .map(|c| c.start)
        .chain(p.arrangement.markers.iter().map(|m| m.beat))
        .fold(0.0, f64::max);
    // The rest that moves later too: tempo changes, automation points and the loop's end, which
    // `transport.setLoop` and the automation commands also keep within the song's last beat.
    let automation: Vec<f64> = p
        .channels
        .iter()
        .flat_map(|channel| {
            let devices = suhina_model::walk_devices(&channel.devices);
            let device_lanes = devices.into_iter().flat_map(|(_, device)| &device.automation);
            channel.automation.iter().chain(device_lanes).flat_map(|lane| lane.points.iter().map(|pt| pt.beat))
        })
        .collect();
    let loop_end = p.transport.loop_range.as_ref().filter(|r| after(r.start) || r.end > start + 1e-9).map(|r| r.end);
    let last = p
        .transport
        .tempo_changes
        .iter()
        .map(|change| change.beat)
        .chain(automation)
        .filter(|beat| after(*beat))
        .chain(loop_end)
        .fold(last, f64::max);
    if last + length > suhina_engine::MAX_START_BEAT {
        return Err(format!("the song would run past beat {}", suhina_engine::MAX_START_BEAT).into());
    }
    // Clips crossing the start are split there; what starts from it on moves later.
    for lane in 0..p.arrangement.lanes.len() {
        split_lane_at(p, lane, start, &mut Only::default())?;
    }
    for clip in p.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips) {
        if after(clip.start) {
            clip.start += length;
        }
    }
    for marker in &mut p.arrangement.markers {
        if after(marker.beat) {
            marker.beat += length;
        }
    }
    let mut shift = |lanes: &mut Vec<suhina_model::AutomationLane>| {
        for point in lanes.iter_mut().flat_map(|l| &mut l.points) {
            if after(point.beat) {
                point.beat += length;
            }
        }
    };
    for channel in &mut p.channels {
        shift(&mut channel.automation);
        let paths: Vec<Vec<usize>> =
            suhina_model::walk_devices(&channel.devices).into_iter().map(|(path, _)| path).collect();
        for path in paths {
            if let Some(device) = suhina_model::device_at_mut(&mut channel.devices, &path) {
                crate::rack::renew_marks_after_shift(device, &mut shift);
            }
        }
    }
    for change in &mut p.transport.tempo_changes {
        if after(change.beat) && change.beat > 0.0 {
            change.beat += length;
        }
    }
    // Time-signature changes are on bars: moved when the length is whole bars of the meter there.
    let position = p.transport.meter().position(start);
    let bars = length / position.bar_beats;
    if position.bar_beats > 0.0 && (bars - bars.round()).abs() < 1e-6 && bars >= 1.0 {
        let on_bar = (position.bar_start - start).abs() < 1e-6;
        let first = if on_bar { position.bar } else { position.bar + 1 };
        let by = bars.round() as u32;
        for change in &mut p.transport.time_signature_changes {
            if change.bar >= first {
                change.bar = change.bar.saturating_add(by);
            }
        }
    }
    if let Some(range) = p.transport.loop_range.as_mut() {
        if after(range.start) {
            range.start += length;
            range.end += length;
        } else if range.end > start + 1e-9 {
            range.end += length;
        }
    }
    Ok(json!({ "start": start, "length": length }))
}

pub(crate) fn split_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, mut only) = span(&session.project, params)?;
    let p = &mut session.project;
    for &track in &tracks {
        let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) else { continue };
        split_lane_at(p, lane, start, &mut only)?;
        split_lane_at(p, lane, end, &mut only)?;
    }
    Ok(json!({ "clips": inside(p, &tracks, start, end, &only) }))
}

/// `range.delete {tracks, start, end, clips?}`: what plays inside the span goes; the clips
/// crossing an edge keep their parts outside it, and the gap stays.
pub(crate) fn delete_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let mut removed = 0usize;
    for &track in &tracks {
        let p = &mut session.project;
        if let Some(lane) = p.arrangement.lanes.iter().position(|l| l.track == Some(track)) {
            let mut clips = std::mem::take(&mut p.arrangement.lanes[lane].clips);
            let before = clips.len();
            only.make_room(p, &mut clips, start, end);
            removed += before.saturating_sub(clips.len());
            p.arrangement.lanes[lane].clips = clips;
        }
        // The track's automation inside the span goes too, clips or none; the values at its
        // edges stay, so the envelope outside it does not change (#1205). A selection of one row
        // of a stack (`clips`) leaves the automation alone, as its other rows still play over it.
        if only.0.is_none() {
            let lanes = crate::automation_range::under(session, track, start, end);
            crate::automation_range::clear_under(session, track, start, end, &lanes)?;
        }
    }
    Ok(
        json!({ "start": start, "end": end, "tracks": tracks.iter().map(|t| t.0).collect::<Vec<_>>(), "removed": removed }),
    )
}

/// Each of `tracks`' automation lanes with a point inside the span, from its start (#1205).
fn span_automation(session: &Session, tracks: &[TrackId], start: f64, end: f64) -> crate::clipboards::SpanAutomation {
    let lanes = tracks
        .iter()
        .map(|track| (*track, crate::automation_range::under(session, *track, start, end)))
        .filter(|(_, lanes)| !lanes.is_empty())
        .collect();
    crate::clipboards::SpanAutomation { start, lanes }
}

/// `range.copy {tracks, start, end}`: copies what plays inside the span, cut to it, for
/// `clip.paste`; a paste with no track puts each part back on its own track.
pub(crate) fn copy_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let parts = pieces(&session.project, &tracks, start, end, &only);
    // The selection's automation goes with it, over the whole span, clips or none (#1205); one
    // row of a stack (`clips`) takes the automation under its clips only.
    let automation = if only.0.is_none() {
        span_automation(session, &tracks, start, end)
    } else {
        crate::clipboards::SpanAutomation { start, lanes: Vec::new() }
    };
    if parts.is_empty() && automation.lanes.is_empty() {
        return Err("nothing plays in the selection".into());
    }
    let count = copy_parts(session, parts);
    // The span's automation, laid once by a paste back on the copied tracks; a paste on a track
    // of its own choosing lays the automation under each clip instead (one row of a stack keeps
    // only that).
    if only.0.is_none() {
        session.clipboards.span = Some(automation);
    }
    Ok(json!({ "copied": count, "start": start, "end": end }))
}

/// Puts `parts` on the clip clipboard, with the automation under each, as `clip.paste` takes them.
fn copy_parts(session: &mut Session, parts: Vec<(TrackId, Clip, ClipContent)>) -> usize {
    let count = parts.len();
    session.clipboards.under = parts
        .iter()
        .map(|(track, clip, _)| crate::automation_range::under(session, *track, clip.start, clip.start + clip.length))
        .collect();
    session.clipboards.tracks = parts.iter().map(|(track, _, _)| *track).collect();
    let clips: Vec<Clip> = parts.iter().map(|(_, clip, _)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(&session.project, &clips);
    let ara_hosts = crate::ara::host_devices(&session.project, &clips);
    session.clipboards.clips = parts.into_iter().map(|(_, clip, content)| (clip, content)).collect();
    session.clipboards.span = None;
    session.clipboards.slots = Vec::new();
    session.clipboards.ara_contents = ara_contents;
    session.clipboards.ara_hosts = ara_hosts;
    count
}

/// What the take lanes `takes` (indices in `arrangement.takes`) of `track` hold inside the span,
/// cut to it, copied for `clip.paste` as `range.copy` copies a track's clips; answers how many.
pub(crate) fn copy_take_span(session: &mut Session, track: TrackId, takes: &[usize], start: f64, end: f64) -> usize {
    let p = &session.project;
    let parts: Vec<_> = takes
        .iter()
        .filter_map(|&index| p.arrangement.takes.get(index))
        .flat_map(|take| &take.clips)
        .filter_map(|clip| cut_to_span(p, clip, start, end))
        .map(|(clip, content)| (track, clip, content))
        .collect();
    copy_parts(session, parts)
}

/// `range.cut {tracks, start, end}`: `range.copy`, then `range.delete`, as one undo step.
pub(crate) fn cut_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let copied = copy_range(session, params)?;
    delete_range(session, params)?;
    Ok(copied)
}

/// `range.duplicate {tracks, start, end, clips?, stack?}`: a copy of the span goes right after
/// it, on the same tracks; with `clips`, of those clips, replacing only them (one row of a stack,
/// #701); answers with the copies.
pub(crate) fn duplicate_range(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (tracks, start, end, only) = span(&session.project, params)?;
    let stack = Args::new(params).flag("stack")?;
    let parts = pieces(&session.project, &tracks, start, end, &only);
    // The selection's automation goes right after it too, over the whole span, clips or none:
    // under each clip's copy and wherever else it has points (#916, #1205). One row of a stack
    // (`clips`) carries the automation under its clips only.
    let automation = if only.0.is_none() {
        span_automation(session, &tracks, start, end)
    } else {
        crate::clipboards::SpanAutomation { start, lanes: Vec::new() }
    };
    if parts.is_empty() && automation.lanes.is_empty() {
        return Err("nothing plays in the selection".into());
    }
    let carried: Vec<_> = if only.0.is_none() {
        Vec::new()
    } else {
        parts
            .iter()
            .map(|(track, clip, _)| {
                let lanes = crate::automation_range::under(session, *track, clip.start, clip.start + clip.length);
                (*track, clip.start + (end - start), lanes)
            })
            .collect()
    };
    let clips: Vec<Clip> = parts.iter().map(|(_, clip, _)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(&session.project, &clips);
    let ara_hosts = crate::ara::host_devices(&session.project, &clips);
    let placed = if parts.is_empty() {
        Vec::new()
    } else {
        place(&mut session.project, parts, end - start, stack, &only, &ara_contents, &ara_hosts)?
    };
    for (track, lanes) in &automation.lanes {
        crate::automation_range::lay_under(session, *track, end, lanes, true)?;
    }
    for (track, at, lanes) in &carried {
        crate::automation_range::lay_under(session, *track, *at, lanes, true)?;
    }
    Ok(json!({ "clips": placed, "start": end, "end": end + (end - start) }))
}

/// `clip.paste {start, stack?}` with no track, after a copy that knows its tracks: each copied
/// clip goes back to the track it came from, the earliest at `start`.
pub(crate) fn paste_to_sources(session: &mut Session, start: f64, stack: bool) -> Result<Value, CommandError> {
    let span = session.clipboards.span.clone();
    if session.clipboards.tracks.len() != session.clipboards.clips.len()
        || (session.clipboards.clips.is_empty() && span.is_none())
    {
        return Err("give a track: the copied clips do not know their tracks".into());
    }
    // A copied time selection's start lands where the paste starts; else the earliest clip's.
    let earliest = match &span {
        Some(span) => span.start,
        None => session.clipboards.clips.iter().map(|(clip, _)| clip.start).fold(f64::INFINITY, f64::min),
    };
    let offset = if earliest.is_finite() { start - earliest } else { 0.0 };
    let parts: Vec<(TrackId, Clip, ClipContent)> = session
        .clipboards
        .tracks
        .iter()
        .zip(session.clipboards.clips.iter())
        .map(|(track, (clip, content))| (*track, clip.clone(), content.clone()))
        .collect();
    let starts: Vec<(TrackId, f64)> = parts.iter().map(|(track, clip, _)| (*track, clip.start + offset)).collect();
    let ara_contents = session.clipboards.ara_contents.clone();
    let ara_hosts = session.clipboards.ara_hosts.clone();
    let placed = if parts.is_empty() {
        Vec::new()
    } else {
        place(&mut session.project, parts, offset, stack, &Only::default(), &ara_contents, &ara_hosts)?
    };
    // A copied time selection's automation, on its own tracks from where the paste starts.
    if let Some(span) = &span {
        for (track, lanes) in &span.lanes {
            crate::automation_range::lay_under(session, *track, span.start + offset, lanes, true)?;
        }
    }
    // The automation that was under each clip, under its copy on the same track: the span's
    // automation holds it already when a time selection was copied.
    let under = if span.is_some() { Vec::new() } else { session.clipboards.under.clone() };
    for ((track, at), lanes) in starts.iter().zip(&under) {
        crate::automation_range::lay_under(session, *track, *at, lanes, true)?;
    }
    Ok(json!({ "clips": placed }))
}

/// What edits a clip about to move (ADR 0033 step 6): the key and device of the plug-in on its
/// track, its content and its audio (the pool key); `None` for a clip no plug-in edits.
type Edited = Option<(u64, usize, suhina_model::ContentId, String)>;

/// `clip.moveMany {clips, beats, toTrack?, tracksBy?, toNewTrack?, stack?}`: moves several
/// arrangement clips by the same number of beats at once, so none replaces another on the way;
/// `toTrack` takes them to another track when they are all on one, `tracksBy` takes each that
/// many tracks down (up when negative) from its own, and `toNewTrack` to a new track after the
/// last, of the clips' kind, made in the same step.
pub(crate) fn move_clips(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let chosen = clip_list(&session.project, params)?;
    let beats = Args::new(params).f64("beats")?;
    let stack = Args::new(params).flag("stack")?;
    let copy = Args::new(params).flag("copy")?;
    let by = match Args::new(params).value("tracksBy") {
        None => None,
        Some(v) => Some(v.as_i64().ok_or("tracksBy must be a whole number of tracks")?),
    };
    let new_track = Args::new(params).flag("toNewTrack")?;
    // A clip a plug-in edits (ADR 0033), going to another track: its edits go along, the
    // plug-in added there when it has none (`keep`), or it starts there without them (`new`).
    let keep_edits = match Args::new(params).value("araEdits") {
        None => false,
        Some(v) => match v.as_str() {
            Some("keep") => true,
            Some("new") => false,
            _ => return Err("araEdits must be keep or new".into()),
        },
    };
    // Each chosen clip's plug-in that edits it (its key and device), content and audio (the
    // pool key), before it moves.
    let edited: Vec<Edited> = chosen
        .iter()
        .map(|(track, index)| {
            if !keep_edits {
                return None;
            }
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let clip = lane.clips.get(*index)?;
            let device = session.project.clip_host_of(*track, clip)?;
            let key = crate::plugin_key_at(&session.project, *track, device)?;
            let content = session.project.content(clip.content)?;
            let source = content.lanes.iter().find_map(|l| match &l.data {
                suhina_model::LaneData::Audio(region) => Some(region.pool_key().into_owned()),
                suhina_model::LaneData::Notes(_) => None,
            })?;
            Some((key, device, clip.content, source))
        })
        .collect();
    if [Args::new(params).has("toTrack"), by.is_some(), new_track].iter().filter(|b| **b).count() > 1 {
        return Err("give one of toTrack, tracksBy and toNewTrack".into());
    }
    // Each clip's track after the move, by its own: the tracks that hold clips, in the order the
    // tracks are shown (a track added after another has its lane at the end of the lanes).
    let holders: Vec<TrackId> = session
        .project
        .tracks
        .iter()
        .filter(|t| t.content.notes || t.content.audio)
        .filter(|t| session.project.arrangement.lanes.iter().any(|l| l.track == Some(t.id)))
        .map(|t| t.id)
        .collect();
    let moved_by = |track: TrackId| -> Result<TrackId, CommandError> {
        let Some(by) = by else { return Ok(track) };
        let at = holders.iter().position(|t| *t == track).ok_or("the clip's track holds no clips")?;
        let to = i64::try_from(at).unwrap_or(i64::MAX).saturating_add(by);
        usize::try_from(to)
            .ok()
            .and_then(|to| holders.get(to).copied())
            .ok_or_else(|| "there is no track that far".into())
    };
    for (track, _) in &chosen {
        moved_by(*track)?;
    }
    let to = if new_track {
        // The clips' kind: audio clips make an audio track, MIDI clips a MIDI track.
        let audio = chosen.iter().any(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track));
            let clip = lane.and_then(|l| l.clips.get(*index));
            clip.and_then(|c| session.project.content(c.content))
                .is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Audio(_))))
        });
        let added = crate::files::add_track(session, &json!({ "kind": if audio { "audio" } else { "midi" } }))?;
        let id = added["track"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("the new track has no id")?;
        Some(TrackId(id))
    } else {
        match Args::new(params).value("toTrack") {
            Some(v) if !v.is_null() => Some(track_at(&session.project, params, "toTrack")?),
            _ => None,
        }
    };
    let keep = match Args::new(params).value("color") {
        None => None,
        Some(_) => crate::clip_color::parse_color(params, "color")?,
    };
    if to.is_some() && !new_track && chosen.iter().any(|(track, _)| *track != chosen[0].0) {
        return Err("toTrack moves clips of one track; these are on several".into());
    }
    // An empty track of the other kind takes the clips' kind (#945).
    if let Some(target) = to.filter(|t| !new_track && chosen.iter().all(|(track, _)| track != t))
        && let Some(content) = chosen.first().and_then(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track));
            lane.and_then(|l| l.clips.get(*index)).map(|c| c.content)
        })
    {
        crate::track_kind::fit_empty_for(session, target, content)?;
    }
    // The automation under each clip, taken along (#916): from where it was (left there for a
    // copy) to where the clip lands.
    let carried: Vec<(TrackId, f64, f64, Vec<crate::automation_range::Under>)> = chosen
        .iter()
        .filter_map(|(track, index)| {
            let lane = session.project.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let clip = lane.clips.get(*index)?;
            let end = clip.start + clip.length;
            Some((*track, clip.start, end, crate::automation_range::under(session, *track, clip.start, end)))
        })
        .collect();
    // The hosts each chosen clip reads (its live owner and its printed stages), with their kinds,
    // so a clip moved with its edits names the destination track's hosts.
    let host_sets: Vec<Vec<(suhina_model::DeviceId, String, suhina_model::DeviceKind)>> = chosen
        .iter()
        .map(|(track, index)| {
            let p = &session.project;
            let clip =
                p.arrangement.lanes.iter().find(|l| l.track == Some(*track)).and_then(|l| l.clips.get(*index)).cloned();
            clip.map_or_else(Vec::new, |clip| crate::ara::host_devices(p, &[clip]))
        })
        .collect();
    let p = &mut session.project;
    // Taken out first, the highest index of each lane first so the others keep theirs.
    let mut taken: Vec<(TrackId, Clip)> = Vec::with_capacity(chosen.len());
    // Where each taken clip came from and what edited it there, in the same order, and the plug-in
    // it played through.
    let mut came: Vec<(TrackId, Edited)> = Vec::new();
    let mut kinds: Vec<Vec<(suhina_model::DeviceId, String, suhina_model::DeviceKind)>> = Vec::new();
    let mut order = chosen.clone();
    order.sort_by_key(|c| std::cmp::Reverse(c.1));
    for (track, index) in order {
        let at = chosen.iter().position(|c| *c == (track, index));
        came.push((track, at.and_then(|at| edited.get(at).cloned().flatten())));
        kinds.push(at.and_then(|at| host_sets.get(at).cloned()).unwrap_or_default());
        let lane = p.arrangement.lanes.iter_mut().find(|l| l.track == Some(track)).ok_or("the track has no lane")?;
        // Copied, the clip stays where it is; its copy plays a content of its own.
        let clip =
            if copy { lane.clips.get(index).cloned().ok_or("the clip is missing")? } else { lane.clips.remove(index) };
        if clip.start + beats < -1e-9 {
            return Err(format!("a clip would start at beat {}, before the start", clip.start + beats).into());
        }
        let mut clip = clip;
        let goes = to.unwrap_or(moved_by(track)?);
        if goes != track && clip.color.is_none() {
            clip.color = keep;
        }
        if goes != track && !keep_edits {
            crate::ara::strip_edits(&mut clip);
        }
        taken.push((goes, clip));
    }
    for (goes, clip) in &taken {
        {
            let target = p.track(*goes).ok_or("the target track is missing")?;
            let kinds = p.content(clip.content).map_or((false, false), |c| {
                (
                    c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Notes(_))),
                    c.lanes.iter().any(|l| matches!(l.data, suhina_model::LaneData::Audio(_))),
                )
            });
            if (kinds.0 && !target.content.notes) || (kinds.1 && !target.content.audio) {
                return Err(format!("track {:?} cannot hold these clips", target.name).into());
            }
        }
    }
    // Parts of a comp take what their takes hold under them along (#1078).
    let mut take_spans: Vec<crate::take_carry::Span> = Vec::new();
    for ((goes, clip), (from, _)) in taken.iter().zip(&came) {
        take_spans.extend(crate::take_carry::span_of_part(p, *from, *goes, clip, beats));
    }
    if copy {
        for (_, clip) in &mut taken {
            // A part keeps playing its take's content, so it stays a part of that take; editing it
            // gives it a content of its own then (copy on write, ADR 0001).
            let mut map = std::collections::BTreeMap::new();
            let old_content = clip.content;
            if !take_spans.iter().any(|s| s.is_of(clip)) {
                let id = new_content_id(p)?;
                let content = p.content(clip.content).cloned().ok_or("the clip's content is missing")?;
                p.contents.push(ClipContent { id, linked: false, ..content });
                clip.content = id;
            }
            map.insert(old_content, clip.content);
            crate::ara::remap_stage_inputs(p, clip, &[], &mut map)?;
            // A copy is a new clip (ADR 0025); a moved clip keeps its id.
            clip.id = p.new_clip_id()?;
        }
    }
    let mut placed = Vec::with_capacity(taken.len());
    came.reverse();
    kinds.reverse();
    for (index, ((track, mut clip), hosts)) in taken.into_iter().rev().zip(kinds.iter()).enumerate() {
        clip.start = (clip.start + beats).max(0.0);
        if keep_edits && came.get(index).is_some_and(|(from_track, _)| *from_track != track) {
            crate::ara::remap_hosts(p, track, std::slice::from_mut(&mut clip), hosts)?;
        }
        let stack = stack && !p.takes_cover(track, clip.start, clip.start + clip.length);
        let lane = lane_of(p, track)?;
        let mut clips = std::mem::take(&mut p.arrangement.lanes[lane].clips);
        if !stack {
            make_room(p, &mut clips, clip.start, clip.start + clip.length);
        }
        clips.push(clip.clone());
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        p.arrangement.lanes[lane].clips = clips;
        placed.push((track, clip));
    }
    crate::take_carry::carry(p, &take_spans, copy);
    if !copy {
        for (track, start, end, lanes) in &carried {
            crate::automation_range::clear_under(session, *track, *start, *end, lanes)?;
        }
    }
    for (track, start, _, lanes) in &carried {
        let goes = to.unwrap_or(moved_by(*track)?);
        crate::automation_range::lay_under(session, goes, (start + beats).max(0.0), lanes, goes == *track)?;
    }
    // The edits of clips that left their plug-in's track go along (ADR 0033 step 6).
    let mut carried = 0;
    for ((track, clip), (from_track, origin)) in placed.iter().zip(&came) {
        let Some((key, device, content, source)) = origin else { continue };
        if *track == *from_track {
            continue;
        }
        add_editor_like(&mut session.project, *from_track, *device, *track)?;
        session.plugins.carry(
            *key,
            *track,
            (format!("content-{}", content.0), format!("content-{}", clip.content.0)),
            source.clone(),
            format!("clip-{}", clip.id.0),
        );
        carried += 1;
    }
    session.project.assign_ids()?;
    let p = &session.project;
    let clips: Vec<Value> = placed
        .iter()
        .filter_map(|(track, clip)| {
            let lane = p.arrangement.lanes.iter().find(|l| l.track == Some(*track))?;
            let index = lane.clips.iter().position(|c| c.id == clip.id)?;
            Some(json!({ "clip": clip.id.0, "track": track.0, "index": index, "start": clip.start }))
        })
        .collect();
    Ok(json!({ "clips": clips, "edits_carried": carried }))
}

/// Puts on `to`'s channel, after its existing clip hosts, the plug-in that edits clips on `from` (device `device`) as its
/// clip host, when `to` has no clip host of that plug-in yet: a clip moved there with its edits
/// kept is edited there by the same plug-in (ADR 0033 step 6). An insert of the same plug-in on
/// `to` is not one: a plug-in in a chain is an insert and edits no clip (ADR 0033, amendment). It
/// starts without the other's state; the edits come by the carry.
fn add_editor_like(
    p: &mut suhina_model::Project,
    from: TrackId,
    device: usize,
    to: TrackId,
) -> Result<(), CommandError> {
    let channel_of = |p: &suhina_model::Project, track: TrackId| p.track(track)?.channel;
    let source = channel_of(p, from)
        .and_then(|c| p.channel(c))
        .and_then(|c| c.devices.get(device))
        .map(|d| (d.name.clone(), d.kind.clone()))
        .ok_or("the plug-in that edits the clip is missing")?;
    let target = channel_of(p, to).ok_or("the track has no channel")?;
    let channel = p.channel_mut(target).ok_or("the track has no channel")?;
    if channel.devices.iter().any(|d| d.clip_host && d.kind == source.1) {
        return Ok(());
    }
    let mut host = suhina_model::Device::new(source.0, source.1);
    host.clip_host = true;
    let at = channel.devices.iter().take_while(|d| d.clip_host).count();
    channel.devices.insert(at, host);
    Ok(())
}

#[cfg(test)]
#[path = "range_tests.rs"]
mod tests;
