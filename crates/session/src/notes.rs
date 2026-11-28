// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing the notes of a MIDI clip: the `note.*` commands the piano roll, the CLI and MCP run
//! (`docs/spec/ui-clip-editor.md` › Commands).
//!
//! A clip is named by `clip`, its id, or (deprecated) by `track` and `index` (an arrangement clip)
//! or `scene` (a launcher slot), and found by [`locate`]; its
//! notes by their index in the content's note lane, or by `{"id": n}` with their id (#1182), which
//! names a note wherever it is now, after other writers have added, deleted or moved notes. Edits
//! keep the notes' order, so the indices of notes an edit did not delete stay valid for the next
//! edit, and a note changed or moved in place keeps its id; a note an edit makes (add, paste,
//! duplicate, a split's second half) has a new one, which the result gives.

use serde_json::{Map, Value, json};
use suhina_engine::{MAX_START_BEAT, Quantization};
use suhina_model::ExpressionKind;
use suhina_model::{Clip, ClipContent, ContentId, ContentLane, LaneData, Note, NoteId, Notes, Project, TrackId};

use crate::commands::{Args, named_clip, opt_scene_at, parse_quantization, track_id};
use crate::named::{Miss, Named};
use crate::{CommandError, Session};

/// The most notes one command may name or add.
pub const MAX_NOTES_PER_COMMAND: usize = 10_000;
/// The most notes a clip may hold.
pub const MAX_NOTES_PER_CLIP: usize = 100_000;
/// The latest start and the longest length of a note, in beats: the engine's furthest start.
pub(crate) const MAX_BEAT: f64 = MAX_START_BEAT;
/// The velocity a note gets when `note.add` gives none, and the release velocity of every new
/// note (the MIDI default, 64).
const DEFAULT_VELOCITY: f64 = 100.0;
const RELEASE_VELOCITY: f32 = 64.0 / 127.0;
/// Beats this close below 0 are 0: a move by the distance to the start lands on it, however the
/// distance was rounded on the way (a ten-thousandth of a beat is far below what can be heard).
const START_SLACK: f64 = 1e-4;
const EPSILON: f64 = 1e-9;

/// Where a clip is: an arrangement lane and the clip's index in it, or a launcher column and
/// the slot's index in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipAt {
    Arrangement(usize, usize),
    Slot(usize, usize),
}

/// The clip a command names: where it is, its content and the track it plays on.
pub(crate) fn locate(p: &Project, params: &Value) -> Result<(ClipAt, ContentId, TrackId), CommandError> {
    if let Some(named) = named_clip(p, params)? {
        let clip = clip_at(p, named.at).ok_or("the clip is missing")?;
        return Ok((named.at, clip.content, named.track));
    }
    let track = track_id(p, params)?;
    let whole = |key: &str| -> Result<Option<u64>, CommandError> {
        match Args::new(params).value(key) {
            None => Ok(None),
            Some(v) => v.as_u64().map(Some).ok_or_else(|| format!("{key} must be a whole number").into()),
        }
    };
    let scene = opt_scene_at(p, params, "scene")?;
    let (at, clip) = match (whole("index")?, scene) {
        (Some(_), Some(_)) => return Err("give index or scene, not both".into()),
        (None, None) => return Err("give index (an arrangement clip) or scene (a launcher clip)".into()),
        (Some(index), None) => {
            let (l, lane) = p
                .arrangement
                .lanes
                .iter()
                .enumerate()
                .find(|(_, l)| l.track == Some(track))
                .ok_or("the track has no arrangement lane")?;
            let missing =
                || format!("clip index {index} does not exist; the track has {} arrangement clips", lane.clips.len());
            let i = usize::try_from(index).map_err(|_| missing())?;
            (ClipAt::Arrangement(l, i), lane.clips.get(i).ok_or_else(missing)?)
        }
        (None, Some(scene)) => {
            let (c, column) = p
                .launcher
                .columns
                .iter()
                .enumerate()
                .find(|(_, c)| c.track == track)
                .ok_or("the track has no clip slots")?;
            let missing = || format!("scene {scene} does not exist; the track has {} slots", column.slots.len());
            let s = scene;
            let slot = column.slots.get(s).ok_or_else(missing)?;
            let clip = slot.clip.as_ref().ok_or_else(|| format!("the slot of scene {scene} is empty"))?;
            (ClipAt::Slot(c, s), clip)
        }
    };
    Ok((at, clip.content, track))
}

/// The clip at `at`.
pub(crate) fn clip_at(p: &Project, at: ClipAt) -> Option<&Clip> {
    match at {
        ClipAt::Arrangement(lane, index) => p.arrangement.lanes.get(lane)?.clips.get(index),
        ClipAt::Slot(column, slot) => p.launcher.columns.get(column)?.slots.get(slot)?.clip.as_ref(),
    }
}

/// The clip at `at`, to change.
pub(crate) fn clip_mut(p: &mut Project, at: ClipAt) -> Option<&mut Clip> {
    match at {
        ClipAt::Arrangement(lane, index) => p.arrangement.lanes.get_mut(lane)?.clips.get_mut(index),
        ClipAt::Slot(column, slot) => p.launcher.columns.get_mut(column)?.slots.get_mut(slot)?.clip.as_mut(),
    }
}

/// Whether `params` asks that the notes a command places replace what is under them.
pub(crate) fn replaces(params: &Value) -> bool {
    params.get("replace").and_then(Value::as_bool) == Some(true)
}

/// Whether `params` asks that a note covered from its start by placed notes go whole (`covered`
/// "delete"), rather than keep what runs on past them (the default).
pub(crate) fn covered_go(params: &Value) -> bool {
    params.get("covered").and_then(Value::as_str) == Some("delete")
}

/// Makes room for the notes at `placed`, so no two notes of a key overlap where they are: a note
/// covered whole is removed, one that starts before a placed note ends where that note starts,
/// and one that runs on past a placed note starts where that note ends, or, with `whole`
/// (`covered` "delete"), is removed too. Placed notes overlapping each other are treated the same
/// way, the later one winning. Returns the removed notes' indices as they were, in rising order;
/// later notes close up, so the caller moves its indices with [`after_removal`].
pub(crate) fn replace_under(notes: &mut Notes, placed: &[usize], whole: bool) -> Vec<usize> {
    let mut removed = Vec::new();
    let mut sorted: Vec<usize> = placed.iter().copied().filter(|i| *i < notes.len()).collect();
    sorted.sort_unstable();
    // Each key's placed notes in time order, as (start, end, index), not overlapping each other.
    let mut by_key: Vec<Vec<(f64, f64, usize)>> = vec![Vec::new(); 128];
    let mut order = sorted.clone();
    order.sort_by(|a, b| notes[*a].time.total_cmp(&notes[*b].time).then(a.cmp(b)));
    for index in order {
        let (key, time, duration) = (notes[index].key, notes[index].time, notes[index].duration);
        let note = Placed { key, time, duration };
        let Some(row) = by_key.get_mut(usize::from(note.key)) else { continue };
        if let Some(last) = row.last_mut().filter(|last| last.1 > note.time + EPSILON) {
            if last.0 >= note.time - EPSILON {
                removed.push(last.2);
                row.pop();
            } else {
                last.1 = note.time;
                let shortened = last.2;
                let length = note.time - notes[shortened].time;
                set_duration_cropping(&mut notes[shortened], length);
            }
        }
        row.push((note.time, note.time + note.duration, index));
    }
    for (index, note) in notes.iter_mut().enumerate() {
        if sorted.binary_search(&index).is_ok() {
            continue;
        }
        let Some(row) = by_key.get(usize::from(note.key)) else { continue };
        let end = note.time + note.duration;
        let mut start = note.time;
        let mut head = None;
        let first = row.partition_point(|p| p.1 <= start + EPSILON);
        for p in row.get(first..).unwrap_or(&[]) {
            if p.0 >= end - EPSILON {
                break;
            }
            if start < p.0 - EPSILON {
                // It starts first: it keeps what comes before the placed note.
                head = Some(p.0);
                break;
            }
            // Covered from its start: what runs on past the placed note is what is left.
            start = p.1;
        }
        if let Some(cut) = head {
            *note = split_piece(note, start, cut);
        } else if start >= end - EPSILON || (whole && start != note.time) {
            removed.push(index);
        } else if start != note.time {
            *note = split_piece(note, start, end);
        }
    }
    removed.sort_unstable();
    removed.dedup();
    let mut index = 0;
    notes.retain(|_| {
        let keep = removed.binary_search(&index).is_err();
        index += 1;
        keep
    });
    removed
}

/// A command's `result`, with the notes it `replaced` when it was asked to replace any.
pub(crate) fn with_replaced(params: &Value, mut result: Value, replaced: &[usize]) -> Value {
    if replaces(params) {
        result["replaced"] = json!(replaced);
    }
    result
}

/// Where the notes at `indices` are once the notes at `removed` have gone; a removed note has no
/// place.
pub(crate) fn after_removal(indices: &[usize], removed: &[usize]) -> Vec<usize> {
    indices
        .iter()
        .filter(|i| removed.binary_search(i).is_err())
        .map(|i| i - removed.partition_point(|r| r < i))
        .collect()
}

/// How many clips, on the arrangement and in the launcher, play `content`.
pub(crate) fn placements(p: &Project, content: ContentId) -> usize {
    let arranged = p.arrangement.lanes.iter().flat_map(|l| &l.clips).filter(|c| c.content == content).count();
    let launched = p
        .launcher
        .columns
        .iter()
        .flat_map(|c| &c.slots)
        .filter(|s| s.clip.as_ref().is_some_and(|c| c.content == content))
        .count();
    arranged.saturating_add(launched)
}

/// Runs `edit` on the notes of the clip `params` names. When other clips also play the clip's
/// content (a duplicate) and the edit changes it, the clip gets its own copy of the content
/// with the edit, and the other clips keep the content as it was (copy on write, ADR 0001). A
/// shared pattern, a content with lanes for named tracks, stays shared: its placements are one
/// pattern on purpose; so do linked copies (`ClipContent::linked`), whose edit reaches them all.
/// The copy is part of the same command, so one undo takes back both.
pub(crate) fn edit_notes(
    p: &mut Project,
    params: &Value,
    edit: impl FnOnce(&mut Notes) -> Result<Value, CommandError>,
) -> Result<Value, CommandError> {
    copy_on_write(p, params, |p| edit(notes_mut(p, params)?))
}

/// Runs `edit`, which changes the content of the clip `params` names, with the copy on write
/// [`edit_notes`] describes: a content other clips also play is copied for this clip when the edit
/// changes it, and a shared pattern stays shared.
pub(crate) fn copy_on_write(
    p: &mut Project,
    params: &Value,
    edit: impl FnOnce(&mut Project) -> Result<Value, CommandError>,
) -> Result<Value, CommandError> {
    let (at, id, _) = locate(p, params)?;
    let original = p
        .content(id)
        .filter(|c| !c.linked && c.lanes.iter().all(|l| l.target.is_none()) && placements(p, id) > 1)
        .cloned();
    let value = edit(p)?;
    let Some(original) = original else { return Ok(value) };
    let new_id = p
        .contents
        .iter()
        .map(|c| c.id.0)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .map(ContentId)
        .ok_or("the project has too many clip contents")?;
    let content = p.contents.iter_mut().find(|c| c.id == id).ok_or("the clip's content is missing")?;
    if *content == original {
        return Ok(value);
    }
    let edited = std::mem::replace(content, original);
    p.contents.push(ClipContent { id: new_id, ..edited });
    clip_mut(p, at).ok_or("the clip is missing")?.content = new_id;
    Ok(value)
}

/// Whether a content lane plays on `track`: its own lane, or a shared pattern's lane for it.
fn plays_on(lane: &ContentLane, track: TrackId) -> bool {
    lane.target.is_none_or(|t| t == track)
}

pub(crate) fn check_midi(p: &Project, content: ContentId) -> Result<(), CommandError> {
    let content = p.content(content).ok_or("the clip's content is missing")?;
    if content.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))) {
        return Err("an audio clip has no notes; give a MIDI clip".into());
    }
    Ok(())
}

/// The notes of an empty MIDI clip.
static NO_NOTES: Notes = Notes::new();

/// The notes of the clip `params` names (none for an empty MIDI clip).
pub(crate) fn notes_of<'a>(p: &'a Project, params: &Value) -> Result<&'a Notes, CommandError> {
    let (_, content, track) = locate(p, params)?;
    check_midi(p, content)?;
    let content = p.content(content).ok_or("the clip's content is missing")?;
    Ok(content
        .lanes
        .iter()
        .filter(|l| plays_on(l, track))
        .find_map(|l| match &l.data {
            LaneData::Notes(notes) => Some(notes),
            LaneData::Audio(_) => None,
        })
        .unwrap_or(&NO_NOTES))
}

/// The notes of the clip `params` names, to change; an empty MIDI clip gets a note lane.
pub(crate) fn notes_mut<'a>(p: &'a mut Project, params: &Value) -> Result<&'a mut Notes, CommandError> {
    let (_, id, track) = locate(p, params)?;
    check_midi(p, id)?;
    let content = p.contents.iter_mut().find(|c| c.id == id).ok_or("the clip's content is missing")?;
    let has_lane = content.lanes.iter().any(|l| plays_on(l, track) && matches!(l.data, LaneData::Notes(_)));
    if !has_lane {
        if !content.lanes.is_empty() {
            return Err("the clip is a pattern with no notes for this track".into());
        }
        content.lanes.push(ContentLane { target: None, data: LaneData::Notes(Notes::new()) });
    }
    content
        .lanes
        .iter_mut()
        .filter(|l| plays_on(l, track))
        .find_map(|l| match &mut l.data {
            LaneData::Notes(notes) => Some(notes),
            LaneData::Audio(_) => None,
        })
        .ok_or_else(|| "the clip has no notes".into())
}

/// What a note that was not found says.
pub(crate) fn note_miss(miss: Miss) -> CommandError {
    match miss {
        Miss::Id(id) => format!("the clip has no note with id {id}; note.list gives the ids").into(),
        Miss::NotANumber => {
            "each note must be a whole number, its index from 0 as in note.list, or {\"id\": n} with its id".into()
        }
        Miss::Range { index, count } => format!("note {index} does not exist; the clip has {count} notes").into(),
    }
}

/// The notes `params.notes` names, by index or by id, each once, as indices in rising order;
/// every one must exist.
pub(crate) fn indices(params: &Value, notes: &Notes) -> Result<Vec<usize>, CommandError> {
    let list = Args::new(params)
        .value("notes")
        .and_then(Value::as_array)
        .ok_or("notes must be a list of note indices or {\"id\": n}")?;
    if list.is_empty() {
        return Err("notes is empty; give the indices or ids of the notes, from note.list".into());
    }
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} notes in one command, got {}", list.len()).into());
    }
    let mut named = Named::new(notes, NoteId);
    let mut out = list.iter().map(|item| named.at(item).map_err(note_miss)).collect::<Result<Vec<_>, _>>()?;
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The ids of the notes at `at`.
pub(crate) fn ids_at(notes: &Notes, at: &[usize]) -> Vec<u64> {
    at.iter().filter_map(|&i| notes.id(i)).map(|id| id.0).collect()
}

/// MIDI velocity 1 … 127 to the model's 0 … 1.
pub(crate) fn velocity_of(midi: f64) -> f32 {
    (midi.clamp(1.0, 127.0) / 127.0) as f32
}

/// The model's 0 … 1 velocity as MIDI 1 … 127.
pub fn midi_velocity(velocity: f32) -> u8 {
    if velocity.is_finite() { (f64::from(velocity) * 127.0).round().clamp(1.0, 127.0) as u8 } else { 1 }
}

fn note_json(index: usize, id: NoteId, note: &Note) -> Value {
    let mut out = json!({
        "index": index,
        "id": id.0,
        "time": note.time,
        "length": note.duration,
        "key": note.key,
        "velocity": midi_velocity(note.velocity),
        "muted": note.muted,
    });
    // Only a note that has one lists its velocity range (ADR 0037).
    if note.velocity_range != 0 {
        out["velocityRange"] = json!(note.velocity_range);
    }
    out
}

pub(crate) fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let notes = notes_of(&session.project, params)?;
    Ok(Value::Array(notes.entries().enumerate().map(|(i, (id, n))| note_json(i, id, n)).collect()))
}

/// One note `note.add` reads: `{time, length, key, velocity?}`.
fn new_note(value: &Value, at: usize) -> Result<Note, CommandError> {
    let object: &Map<String, Value> = value.as_object().ok_or_else(|| format!("note {at} must be an object"))?;
    if let Some(unknown) =
        object.keys().find(|k| !matches!(k.as_str(), "time" | "length" | "key" | "velocity" | "velocityRange"))
    {
        return Err(format!(
            "note {at}: unknown field {unknown:?}; expected time, length, key, velocity, velocityRange"
        )
        .into());
    }
    let number = |key: &str| object.get(key).and_then(Value::as_f64).filter(|n| n.is_finite());
    let time = number("time").ok_or_else(|| format!("note {at}: time must be a number of beats"))?;
    if !(0.0..=MAX_BEAT).contains(&time) {
        return Err(format!("note {at}: time must be 0 to {MAX_BEAT} beats, got {time}").into());
    }
    let length = number("length").ok_or_else(|| format!("note {at}: length must be a number of beats"))?;
    if !(length > 0.0 && length <= MAX_BEAT) {
        return Err(format!("note {at}: length must be above 0 and at most {MAX_BEAT} beats, got {length}").into());
    }
    let key = object
        .get("key")
        .and_then(Value::as_u64)
        .and_then(|k| u8::try_from(k).ok())
        .filter(|k| *k <= 127)
        .ok_or_else(|| format!("note {at}: key must be a whole number from 0 to 127"))?;
    let velocity = match object.get("velocity") {
        None | Some(Value::Null) => DEFAULT_VELOCITY,
        Some(v) => v
            .as_f64()
            .filter(|v| (1.0..=127.0).contains(v))
            .ok_or_else(|| format!("note {at}: velocity must be 1 to 127"))?,
    };
    // As `note.list` gives it, so a note read and written back keeps how its velocity rolls.
    let velocity_range = match object.get("velocityRange") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_i64()
            .and_then(|r| i8::try_from(r).ok())
            .filter(|r| *r >= -127)
            .ok_or_else(|| format!("note {at}: velocityRange must be a whole number from -127 to 127"))?,
    };
    Ok(Note {
        time,
        duration: length,
        key,
        velocity: velocity_of(velocity),
        release_velocity: RELEASE_VELOCITY,
        channel: 0,
        muted: false,
        velocity_range,
        expression: None,
    })
}

pub(crate) fn add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let list = Args::new(params)
        .value("notes")
        .and_then(Value::as_array)
        .ok_or("notes must be a list of {time, length, key}")?;
    if list.is_empty() {
        return Err("notes is empty; give at least one {time, length, key}".into());
    }
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} notes in one command, got {}", list.len()).into());
    }
    let added = list.iter().enumerate().map(|(i, v)| new_note(v, i)).collect::<Result<Vec<_>, _>>()?;
    append(session, params, added)
}

pub(crate) fn delete(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    edit_notes(&mut session.project, params, |notes| {
        let gone = indices(params, notes)?;
        let ids = ids_at(notes, &gone);
        // Removed from the back, so the indices still to remove stay where they are.
        for &index in gone.iter().rev() {
            notes.remove(index);
        }
        Ok(json!({ "deleted": gone, "ids": ids, "count": notes.len() }))
    })
}

pub(crate) fn move_notes(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beats = Args::new(params).opt_f64("beats")?.unwrap_or(0.0);
    let semitones = match Args::new(params).value("semitones") {
        None => 0,
        Some(v) => {
            v.as_i64().filter(|s| (-127..=127).contains(s)).ok_or("semitones must be a whole number, -127 to 127")?
        }
    };
    let keys = key_list(params)?;
    if keys.is_some() && Args::new(params).has("semitones") {
        return Err("give semitones or keys, not both".into());
    }
    if !Args::new(params).has("beats") && !Args::new(params).has("semitones") && keys.is_none() {
        return Err("give beats (in time), semitones (in pitch) or keys (a key for each note)".into());
    }
    if beats.abs() > MAX_BEAT {
        return Err(format!("beats must be within ±{MAX_BEAT}").into());
    }
    edit_notes(&mut session.project, params, |notes| {
        let moved = indices(params, notes)?;
        let key_of = keys_by_note(params, notes, keys.as_deref())?;
        let mut changed = Vec::with_capacity(moved.len());
        for &index in &moved {
            let note = notes.get(index).ok_or("a note is missing")?;
            let mut time = note.time + beats;
            if (-START_SLACK..0.0).contains(&time) {
                time = 0.0;
            }
            if !(0.0..=MAX_BEAT).contains(&time) {
                return Err(format!("note {index} would start at beat {time}, outside 0 to {MAX_BEAT}").into());
            }
            let key = match key_of.get(&index) {
                Some(key) => *key,
                None => u8::try_from(i64::from(note.key) + semitones)
                    .ok()
                    .filter(|k| *k <= 127)
                    .ok_or_else(|| format!("note {index} would leave the keys 0 to 127"))?,
            };
            changed.push((index, Note { time, key, ..note.clone() }));
        }
        for (index, note) in changed {
            if let Some(slot) = notes.get_mut(index) {
                *slot = note;
            }
        }
        // Moved notes replace what they land on; a move of nothing replaces nothing.
        let replaced = if replaces(params) && (beats.abs() >= EPSILON || semitones != 0 || keys.is_some()) {
            replace_under(notes, &moved, covered_go(params))
        } else {
            Vec::new()
        };
        let now = after_removal(&moved, &replaced);
        Ok(json!({ "notes": now, "ids": ids_at(notes, &now), "replaced": replaced }))
    })
}

pub(crate) fn resize(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (length, by, start_by) =
        (Args::new(params).opt_f64("length")?, Args::new(params).opt_f64("by")?, Args::new(params).opt_f64("startBy")?);
    let each = length_list(params)?;
    if [length.is_some(), by.is_some(), start_by.is_some(), each.is_some()].iter().filter(|given| **given).count() != 1
    {
        return Err(
            "give length (beats), by (beats to add), startBy (beats to move the starts by) or lengths (one per note), \
             one of them"
                .into(),
        );
    }
    if start_by.is_some_and(|b| b.abs() > MAX_BEAT) {
        return Err(format!("startBy must be within ±{MAX_BEAT}").into());
    }
    edit_notes(&mut session.project, params, |notes| {
        let resized = indices(params, notes)?;
        // One value per entry of `notes`, in the order given; a repeated index takes its last.
        let mut lengths = std::collections::BTreeMap::new();
        if let Some(each) = &each {
            let named = Args::new(params)
                .value("notes")
                .and_then(Value::as_array)
                .ok_or("notes must be a list of note indices or {\"id\": n}")?;
            if each.len() != named.len() {
                return Err(format!(
                    "lengths must have one value per note: {} notes, {} lengths",
                    named.len(),
                    each.len()
                )
                .into());
            }
            let mut finder = Named::new(notes, NoteId);
            for (value, new) in named.iter().zip(each) {
                lengths.insert(finder.at(value).map_err(note_miss)?, *new);
            }
        }
        let mut changes = Vec::with_capacity(resized.len());
        for &index in &resized {
            let note = notes.get(index).ok_or("a note is missing")?;
            // `startBy` moves the start and keeps the end: the length changes the other way.
            let mut time = note.time + start_by.unwrap_or(0.0);
            if (-START_SLACK..0.0).contains(&time) {
                time = 0.0;
            }
            if !(0.0..=MAX_BEAT).contains(&time) {
                return Err(format!("note {index} would start at beat {time}, outside 0 to {MAX_BEAT}").into());
            }
            let new = match (lengths.get(&index), length, start_by) {
                (Some(each), _, _) => *each,
                (None, Some(length), _) => length,
                (None, None, Some(_)) => note.time + note.duration - time,
                (None, None, None) => note.duration + by.unwrap_or(0.0),
            };
            if !(new > 0.0 && new <= MAX_BEAT) {
                return Err(format!(
                    "note {index} would be {new} beats long; a length is above 0 and at most {MAX_BEAT}"
                )
                .into());
            }
            changes.push((index, time, new));
        }
        // A resize that changes nothing replaces nothing, as a move of nothing does.
        let mut changed = Vec::new();
        for (index, time, new) in changes {
            if let Some(note) = notes.get_mut(index) {
                if (note.time - time).abs() >= EPSILON || (note.duration - new).abs() >= EPSILON {
                    changed.push(index);
                }
                // The left edge rebases the curves; the right edge crops them (spec mpe.md › Note
                // curves and editing).
                if time != note.time && note.expression().is_some() {
                    let delta = time - note.time;
                    note.expression_mut().move_start(delta);
                }
                note.time = time;
                set_duration_cropping(note, new);
            }
        }
        let replaced = if replaces(params) && !changed.is_empty() {
            replace_under(notes, &changed, covered_go(params))
        } else {
            Vec::new()
        };
        Ok(with_replaced(params, json!({ "notes": after_removal(&resized, &replaced) }), &replaced))
    })
}

/// `params.lengths`: one length in beats per entry of `notes`; `None` when left out.
fn length_list(params: &Value) -> Result<Option<Vec<f64>>, CommandError> {
    let list = match params.get("lengths") {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v.as_array().ok_or("lengths must be a list of lengths in beats, one per note")?,
    };
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} lengths in one command, got {}", list.len()).into());
    }
    list.iter()
        .map(|v| {
            v.as_f64()
                .filter(|v| *v > 0.0 && *v <= MAX_BEAT)
                .ok_or_else(|| CommandError::from(format!("each of lengths must be above 0 and at most {MAX_BEAT}")))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

pub(crate) fn set_velocity(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (velocity, by) = (Args::new(params).opt_f64("velocity")?, Args::new(params).opt_f64("by")?);
    let each = velocity_list(params)?;
    match (velocity, by, &each) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) | (_, Some(_), Some(_)) | (None, None, None) => {
            return Err("give velocity (1 to 127), by (to add) or velocities (one per note), one of them".into());
        }
        (Some(v), None, None) if !(1.0..=127.0).contains(&v) => {
            return Err(format!("velocity must be 1 to 127, got {v}").into());
        }
        (None, Some(b), None) if b.abs() > 127.0 => return Err(format!("by must be within ±127, got {b}").into()),
        _ => {}
    }
    edit_notes(&mut session.project, params, |notes| {
        let changed = indices(params, notes)?;
        if let Some(each) = &each {
            // One value per entry of `notes`, in the order given; a repeated index takes its last.
            let given = Args::new(params).value("notes").and_then(Value::as_array).map_or(0, Vec::len);
            if each.len() != given {
                return Err(format!(
                    "velocities must have one value per note: {given} notes, {} velocities",
                    each.len()
                )
                .into());
            }
            let named = Args::new(params)
                .value("notes")
                .and_then(Value::as_array)
                .ok_or("notes must be a list of note indices")?;
            let mut finder = Named::new(notes, NoteId);
            let found = named.iter().map(|value| finder.at(value).map_err(note_miss)).collect::<Result<Vec<_>, _>>()?;
            for (index, midi) in found.into_iter().zip(each) {
                if let Some(note) = notes.get_mut(index) {
                    note.velocity = velocity_of(midi.round());
                }
            }
            return Ok(json!({ "notes": changed }));
        }
        for &index in &changed {
            if let Some(note) = notes.get_mut(index) {
                let midi = velocity.unwrap_or_else(|| f64::from(midi_velocity(note.velocity)) + by.unwrap_or(0.0));
                note.velocity = velocity_of(midi.round());
            }
        }
        Ok(json!({ "notes": changed }))
    })
}

/// The key each note of `keys` goes to, by its index: one key per entry of `params.notes`, in the
/// order given (a repeated index takes its last); empty when there are no `keys`. Shared by
/// `note.move` and `note.duplicate`, the piano roll's moves and copies through folded rows.
fn keys_by_note(
    params: &Value,
    notes: &Notes,
    keys: Option<&[u8]>,
) -> Result<std::collections::HashMap<usize, u8>, CommandError> {
    per_note(params, notes, keys, "keys")
}

/// The entry of the list `name` (`list`) for each note, by its index: one entry per entry of
/// `params.notes`, in the order given (a repeated index takes its last); empty when there is no
/// list.
fn per_note<T: Copy>(
    params: &Value,
    notes: &Notes,
    list: Option<&[T]>,
    name: &str,
) -> Result<std::collections::HashMap<usize, T>, CommandError> {
    let mut of = std::collections::HashMap::new();
    let Some(list) = list else { return Ok(of) };
    let named = Args::new(params)
        .value("notes")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("notes must be a list of note indices to give {name}"))?;
    if list.len() != named.len() {
        return Err(format!("{name} must have one entry per note: {} notes, {} {name}", named.len(), list.len()).into());
    }
    let mut finder = Named::new(notes, NoteId);
    for (value, entry) in named.iter().zip(list) {
        of.insert(finder.at(value).map_err(note_miss)?, *entry);
    }
    Ok(of)
}

/// `params[name]`: a list of beats, one per entry of `notes`; `None` when left out.
fn number_list(params: &Value, name: &str) -> Result<Option<Vec<f64>>, CommandError> {
    let list = match Args::new(params).value(name) {
        None => return Ok(None),
        Some(v) => v.as_array().ok_or_else(|| format!("{name} must be a list of beats, one per note"))?,
    };
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} {name} in one command, got {}", list.len()).into());
    }
    list.iter()
        .map(|v| {
            v.as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| CommandError::from(format!("each of {name} must be a number")))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// `params.keys` of `note.move` and `note.duplicate`: one key, 0 to 127, per entry of `notes`;
/// `None` when left out.
fn key_list(params: &Value) -> Result<Option<Vec<u8>>, CommandError> {
    let list = match Args::new(params).value("keys") {
        None => return Ok(None),
        Some(v) => v.as_array().ok_or("keys must be a list of keys, 0 to 127, one per note")?,
    };
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} keys in one command, got {}", list.len()).into());
    }
    list.iter()
        .map(|v| {
            v.as_u64()
                .and_then(|k| u8::try_from(k).ok())
                .filter(|k| *k <= 127)
                .ok_or_else(|| CommandError::from("each of keys must be a whole number from 0 to 127"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// `params.velocities`: one velocity, 1 to 127, per entry of `notes`; `None` when left out.
fn velocity_list(params: &Value) -> Result<Option<Vec<f64>>, CommandError> {
    let list = match Args::new(params).value("velocities") {
        None => return Ok(None),
        Some(v) => v.as_array().ok_or("velocities must be a list of velocities, 1 to 127, one per note")?,
    };
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} velocities in one command, got {}", list.len()).into());
    }
    list.iter()
        .map(|v| {
            v.as_f64()
                .filter(|v| (1.0..=127.0).contains(v))
                .ok_or_else(|| CommandError::from("each of velocities must be a number from 1 to 127"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The quantise grid `params.grid` names, in beats: a value as `launcher.setQuantization` takes it,
/// with bars as long as the project's time signature makes them.
pub(crate) fn quantize_step(p: &Project, params: &Value) -> Result<f64, CommandError> {
    let text = Args::new(params).raw_str("grid").ok_or("grid must be a text such as \"1/16\" or \"1/8T\"")?;
    let step = match parse_quantization(text)? {
        Quantization::None => return Err("grid none has no lines to quantise to; give a value such as \"1/16\"".into()),
        Quantization::Bars(bars) => {
            let ts = p.transport.time_signature;
            let bar = if ts.denominator == 0 {
                4.0
            } else {
                f64::from(ts.numerator.max(1)) * 4.0 / f64::from(ts.denominator)
            };
            f64::from(bars) * bar
        }
        Quantization::Beats(beats) => beats,
    };
    if step.is_finite() && step > 0.0 { Ok(step) } else { Err(format!("grid {text:?} has no step").into()) }
}

/// The grid line nearest to `beat`; `beat` itself when it is already on one, so a note on the grid
/// keeps its exact value.
fn nearest_line(beat: f64, step: f64) -> f64 {
    let line = (beat / step).round() * step;
    if (line - beat).abs() <= EPSILON { beat } else { line }
}

/// `from` moved towards `to` by `amount` (0 … 1); `to` itself at 1.
fn towards(from: f64, to: f64, amount: f64) -> f64 {
    if amount >= 1.0 { to } else { from + (to - from) * amount }
}

pub(crate) fn quantize(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let step = quantize_step(&session.project, params)?;
    let amount = Args::new(params).opt_f64("amount")?.unwrap_or(100.0);
    if !(0.0..=100.0).contains(&amount) {
        return Err(format!("amount must be 0 to 100 percent, got {amount}").into());
    }
    let amount = amount / 100.0;
    let ends = match Args::new(params).value("ends") {
        None => false,
        Some(v) => v.as_bool().ok_or("ends must be true or false")?,
    };
    let all = !Args::new(params).has("notes");
    // Every note of an empty clip is none: nothing to change, and no note lane to add.
    if all && notes_of(&session.project, params)?.is_empty() {
        return Ok(json!({ "notes": [], "moved": 0 }));
    }
    // Through `edit_notes`, so quantising a duplicate gives it its own content (#352).
    edit_notes(&mut session.project, params, |notes| {
        let chosen = if all { (0..notes.len()).collect() } else { indices(params, notes)? };
        let mut changed = Vec::with_capacity(chosen.len());
        for &index in &chosen {
            let note = notes.get(index).ok_or("a note is missing")?;
            let start = nearest_line(note.time, step);
            let time = towards(note.time, start, amount).max(0.0);
            if time > MAX_BEAT {
                return Err(format!("note {index} would start at beat {time}, after {MAX_BEAT}").into());
            }
            let duration = if ends {
                let end = note.time + note.duration;
                let mut line = nearest_line(end, step);
                if line <= start + EPSILON {
                    // On or before its quantised start: the end goes to the first line after it.
                    line = ((start / step + EPSILON).floor() + 1.0) * step;
                }
                towards(end, line, amount) - time
            } else {
                note.duration
            };
            if !(duration > 0.0 && duration <= MAX_BEAT) {
                return Err(format!("note {index} would be {duration} beats long").into());
            }
            if time != note.time || duration != note.duration {
                changed.push((index, time, duration));
            }
        }
        let moved = changed.len();
        for (index, time, duration) in changed {
            if let Some(note) = notes.get_mut(index) {
                // A start moves the curves with the note; a quantised end stretches them.
                if duration != note.duration && note.expression().is_some() {
                    let factor = duration / note.duration;
                    note.expression_mut().stretch(factor);
                }
                note.time = time;
                // The stretched end can round a hair past the new length: the crop brings it back.
                set_duration_cropping(note, duration);
            }
        }
        let replaced =
            if replaces(params) && moved > 0 { replace_under(notes, &chosen, covered_go(params)) } else { Vec::new() };
        Ok(with_replaced(params, json!({ "notes": after_removal(&chosen, &replaced), "moved": moved }), &replaced))
    })
}

/// Notes copied for `note.paste`: their times from the earliest start (the first is at 0), where
/// that start was, and how long they span (from the earliest start to the latest end).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NoteClipboard {
    notes: Vec<Note>,
    from: f64,
    span: f64,
}

impl NoteClipboard {
    pub(crate) fn len(&self) -> usize {
        self.notes.len()
    }
}

/// The notes `chosen` names, with their times from the earliest start.
fn clipboard_of(notes: &[Note], chosen: &[usize]) -> Result<NoteClipboard, CommandError> {
    let picked: Vec<Note> =
        chosen.iter().map(|&i| notes.get(i).cloned().ok_or("a note is missing")).collect::<Result<_, _>>()?;
    let from = picked.iter().map(|n| n.time).fold(f64::INFINITY, f64::min);
    let end = picked.iter().map(|n| n.time + n.duration).fold(f64::NEG_INFINITY, f64::max);
    if !(from.is_finite() && end.is_finite()) {
        return Err("no notes to copy".into());
    }
    let notes = picked.into_iter().map(|n| Note { time: n.time - from, ..n }).collect();
    Ok(NoteClipboard { notes, from, span: end - from })
}

/// The clipboard's notes placed from `time`, each checked against the limits.
fn placed(clipboard: &NoteClipboard, time: f64) -> Result<Vec<Note>, CommandError> {
    clipboard
        .notes
        .iter()
        .map(|n| {
            let at = time + n.time;
            if (0.0..=MAX_BEAT).contains(&at) {
                Ok(Note { time: at, ..n.clone() })
            } else {
                Err(format!("a note would start at beat {at}, outside 0 to {MAX_BEAT}").into())
            }
        })
        .collect()
}

/// Appends `added` to the clip `params` names and says where they went: their indices, and their
/// ids, new ones (#1182).
/// Through `edit_notes`, so adding to a duplicate gives it its own content (#352).
fn append(session: &mut Session, params: &Value, added: Vec<Note>) -> Result<Value, CommandError> {
    edit_notes(&mut session.project, params, |notes| {
        let total = notes.len().saturating_add(added.len());
        if total > MAX_NOTES_PER_CLIP {
            return Err(format!("a clip holds at most {MAX_NOTES_PER_CLIP} notes; this would make {total}").into());
        }
        let first = notes.len();
        notes.extend(added);
        let new: Vec<usize> = (first..notes.len()).collect();
        let replaced = if replaces(params) { replace_under(notes, &new, covered_go(params)) } else { Vec::new() };
        let at = after_removal(&new, &replaced);
        Ok(with_replaced(params, json!({ "added": at, "ids": ids_at(notes, &at), "count": notes.len() }), &replaced))
    })
}

pub(crate) fn copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let notes = notes_of(&session.project, params)?;
    let chosen = indices(params, notes)?;
    let clipboard = clipboard_of(notes, &chosen)?;
    let result = json!({ "copied": clipboard.len(), "span": clipboard.span });
    session.clipboards.notes = Some(clipboard);
    Ok(result)
}

pub(crate) fn cut(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let notes = notes_of(&session.project, params)?;
    let chosen = indices(params, notes)?;
    let clipboard = clipboard_of(notes, &chosen)?;
    let result = delete(session, params)?;
    session.clipboards.notes = Some(clipboard);
    Ok(result)
}

pub(crate) fn paste(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let clipboard = session.clipboards.notes.as_ref().ok_or("no notes have been copied; run note.copy first")?;
    let time = match Args::new(params).opt_f64("time")? {
        Some(time) if !(0.0..=MAX_BEAT).contains(&time) => {
            return Err(format!("time must be 0 to {MAX_BEAT} beats, got {time}").into());
        }
        Some(time) => time,
        None => clipboard.from + clipboard.span,
    };
    let added = placed(clipboard, time)?;
    // Pasted where they were copied from, the copies lie on their originals, to be moved off
    // them: they replace nothing there, or the originals would go.
    if (time - clipboard.from).abs() < EPSILON && replaces(params) {
        let mut kept = params.clone();
        if let Some(map) = kept.as_object_mut() {
            map.remove("replace");
        }
        return append(session, &kept, added);
    }
    append(session, params, added)
}

pub(crate) fn duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beats = Args::new(params).opt_f64("beats")?;
    let semitones = match Args::new(params).value("semitones") {
        None => None,
        Some(v) => Some(
            v.as_i64().filter(|s| (-127..=127).contains(s)).ok_or("semitones must be a whole number, -127 to 127")?,
        ),
    };
    if beats.is_some_and(|b| b.abs() > MAX_BEAT) {
        return Err(format!("beats must be within ±{MAX_BEAT}").into());
    }
    let keys = key_list(params)?;
    if keys.is_some() && semitones.is_some() {
        return Err("give semitones or keys, not both".into());
    }
    let notes = notes_of(&session.project, params)?;
    let chosen = indices(params, notes)?;
    let key_of = keys_by_note(params, notes, keys.as_deref())?;
    let clipboard = clipboard_of(notes, &chosen)?;
    if beats.is_none() && semitones.is_none() && keys.is_none() {
        let added = placed(&clipboard, clipboard.from + clipboard.span)?;
        return append(session, params, added);
    }
    // Copies `beats` and `semitones` away from the originals: a copy made by dragging.
    let (beats, semitones) = (beats.unwrap_or(0.0), semitones.unwrap_or(0));
    let mut time = clipboard.from + beats;
    if (-START_SLACK..0.0).contains(&time) {
        time = 0.0;
    }
    let mut added = placed(&clipboard, time)?;
    // The copies are in the order of `chosen`; with `keys` each goes to its original's key.
    for (note, index) in added.iter_mut().zip(&chosen) {
        note.key = match key_of.get(index) {
            Some(key) => *key,
            None => u8::try_from(i64::from(note.key) + semitones)
                .ok()
                .filter(|k| *k <= 127)
                .ok_or("a copy would leave the keys 0 to 127")?,
        };
    }
    append(session, params, added)
}

/// `note.makeRoom`: the notes `notes` names keep their places and the notes of their keys under
/// them make room, as `replace` does (a note covered whole goes, one partly covered is cut). The
/// piano roll sends it when notes edited while selected are let go, so a move through other notes
/// erases nothing on the way. A named note no longer in the clip (deleted since) is left out.
pub(crate) fn make_room(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let list = Args::new(params)
        .value("notes")
        .and_then(Value::as_array)
        .ok_or("notes must be a list of note indices or {\"id\": n}")?;
    if list.len() > MAX_NOTES_PER_COMMAND {
        return Err(format!("at most {MAX_NOTES_PER_COMMAND} notes in one command, got {}", list.len()).into());
    }
    edit_notes(&mut session.project, params, |notes| {
        let mut finder = Named::new(notes, NoteId);
        let placed: Vec<usize> = list.iter().filter_map(|item| finder.at(item).ok()).collect();
        let replaced = replace_under(notes, &placed, covered_go(params));
        Ok(json!({ "replaced": replaced }))
    })
}

/// Whether the note `note` spans the beat `at`: it starts before and ends after it, so a note
/// that starts or ends exactly at `at` is already cut there.
fn spans(note: &Note, at: f64) -> bool {
    note.time < at - EPSILON && note.time + note.duration > at + EPSILON
}

/// `note.split`: splits each named note that spans its beat (`at` for all of them, or its own
/// entry of `times`, a slanted cut) into two there, the first keeping its start and id and the
/// second its end, as a new note; with `ats` each is cut at every one of those beats it spans,
/// into as many pieces. With `keepLonger` only the longer piece of each is kept (the
/// first when they are as long), in the note's place, so nothing is added. One command, one undo
/// step; the second halves are appended, so the indices of the notes the command did not split
/// stay valid.
pub(crate) fn split(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let at = args.opt_f64("at")?;
    let times = number_list(params, "times")?;
    let ats = number_list(params, "ats")?;
    match [at.is_some(), times.is_some(), ats.is_some()].iter().filter(|g| **g).count() {
        0 => return Err("at must be given: the beat to split the notes at (or times, one beat per note)".into()),
        1 => {}
        _ => return Err("give one of at, times and ats".into()),
    }
    for beat in at.iter().chain(times.iter().flatten()).chain(ats.iter().flatten()) {
        if !(0.0..=MAX_BEAT).contains(beat) {
            let name = if at.is_some() {
                "at"
            } else if times.is_some() {
                "each of times"
            } else {
                "each of ats"
            };
            return Err(format!("{name} must be 0 to {MAX_BEAT} beats, got {beat}").into());
        }
    }
    let keep_longer = args.flag("keepLonger")?;
    if keep_longer && ats.is_some() {
        return Err("keepLonger takes at or times, not ats".into());
    }
    if let Some(ats) = ats {
        return split_at_many(session, params, ats);
    }
    edit_notes(&mut session.project, params, |notes| {
        let chosen = indices(params, notes)?;
        let at_of = per_note(params, notes, times.as_deref(), "times")?;
        // The first halves are made from the notes as they are; the second halves are appended
        // once every one of them is known, so an index always means the same note.
        let mut firsts: Vec<(usize, f64)> = Vec::new();
        let mut seconds = Vec::new();
        let mut later: Vec<(usize, Note)> = Vec::new();
        for &index in &chosen {
            let note = notes.get(index).ok_or("a note is missing")?;
            let Some(at) = at_of.get(&index).copied().or(at) else { continue };
            if !spans(note, at) {
                continue;
            }
            let (first, second) = (at - note.time, split_piece(note, at, note.time + note.duration));
            match keep_longer {
                false => {
                    firsts.push((index, first));
                    seconds.push(second);
                }
                true if first >= second.duration => firsts.push((index, first)),
                true => later.push((index, second)),
            }
        }
        let total = notes.len().saturating_add(seconds.len());
        if total > MAX_NOTES_PER_CLIP {
            return Err(format!("a clip holds at most {MAX_NOTES_PER_CLIP} notes; this would make {total}").into());
        }
        let mut trimmed: Vec<usize> = firsts.iter().map(|(index, _)| *index).collect();
        for (index, duration) in firsts {
            if let Some(note) = notes.get_mut(index) {
                set_duration_cropping(note, duration);
            }
        }
        for (index, piece) in later {
            if let Some(note) = notes.get_mut(index) {
                *note = piece;
                trimmed.push(index);
            }
        }
        let first_new = notes.len();
        notes.extend(seconds);
        let made: Vec<usize> = (first_new..notes.len()).collect();
        let mut out = json!({ "notes": made, "ids": ids_at(notes, &made), "count": made.len() });
        if keep_longer {
            trimmed.sort_unstable();
            out["trimmed"] = json!(trimmed);
        }
        Ok(out)
    })
}

/// `note.split` with `ats`: each named note cut at every one of `ats` it spans, the first piece
/// keeping its start and id, the others appended in time order. One undo step.
fn split_at_many(session: &mut Session, params: &Value, mut ats: Vec<f64>) -> Result<Value, CommandError> {
    ats.sort_by(f64::total_cmp);
    ats.dedup_by(|a, b| (*a - *b).abs() <= EPSILON);
    edit_notes(&mut session.project, params, |notes| {
        let chosen = indices(params, notes)?;
        let mut firsts: Vec<(usize, f64)> = Vec::new();
        let mut pieces = Vec::new();
        for &index in &chosen {
            let note = notes.get(index).ok_or("a note is missing")?.clone();
            let cuts: Vec<f64> = ats.iter().copied().filter(|at| spans(&note, *at)).collect();
            let Some(&first) = cuts.first() else { continue };
            firsts.push((index, first - note.time));
            let end = note.time + note.duration;
            for (n, &from) in cuts.iter().enumerate() {
                let to = cuts.get(n + 1).copied().unwrap_or(end);
                pieces.push(split_piece(&note, from, to));
            }
        }
        let total = notes.len().saturating_add(pieces.len());
        if total > MAX_NOTES_PER_CLIP {
            return Err(format!("a clip holds at most {MAX_NOTES_PER_CLIP} notes; this would make {total}").into());
        }
        for (index, duration) in firsts {
            if let Some(note) = notes.get_mut(index) {
                set_duration_cropping(note, duration);
            }
        }
        let first_new = notes.len();
        notes.extend(pieces);
        let made: Vec<usize> = (first_new..notes.len()).collect();
        Ok(json!({ "notes": made, "ids": ids_at(notes, &made), "count": made.len() }))
    })
}

/// The part of `note` from `from` to `to` (beats in the clip), its curves cut to that part with
/// the value at each cut kept at both sides (spec mpe.md › Note curves and editing: split).
pub(crate) fn split_piece(note: &Note, from: f64, to: f64) -> Note {
    let mut piece = Note { time: from, duration: to - from, ..note.clone() };
    if let Some(expression) = note.expression() {
        let mut curves = expression.clone();
        let start = from - note.time;
        if start > 0.0 {
            curves = curves.split(start).1;
        }
        curves.crop_end(to - from);
        piece.expression = Some(suhina_model::Shared::new(curves));
        piece.tidy_expression();
    }
    piece
}

/// Sets a note's duration, cropping its curves and the LFOs it keeps at a shorter end; a longer
/// note holds the last value, so its curves and LFOs stay as they are.
pub(crate) fn set_duration_cropping(note: &mut Note, duration: f64) {
    if note.expression().is_some_and(|e| {
        ExpressionKind::ALL.iter().any(|k| e.curve(*k).last().is_some_and(|p| p.offset > duration))
            || e.lfos.iter().any(|lfo| lfo.to > duration)
    }) {
        note.expression_mut().crop_end(duration);
    }
    note.duration = duration;
}

/// A placed note's key and span, read before the list changes.
struct Placed {
    key: u8,
    time: f64,
    duration: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velocities_round_trip_through_midi_values() {
        for midi in 1..=127u8 {
            assert_eq!(midi_velocity(velocity_of(f64::from(midi))), midi);
        }
        assert_eq!(midi_velocity(f32::NAN), 1);
        assert_eq!(midi_velocity(0.0), 1);
        assert_eq!(midi_velocity(2.0), 127);
    }
}
