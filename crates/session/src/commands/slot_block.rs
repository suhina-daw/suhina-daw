// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Several clip slots at once (#1317): the list form of `clip.copy`, `clip.delete`,
//! `clip.moveSlot` and the block `clip.paste` lays down. A block keeps its shape: each clip's
//! place relative to the others, across the tracks as the Launcher view shows them (the project's
//! track order) and down the scenes, empty slots inside it included.

use super::*;

/// The most slots one command takes: far more than a launcher shows, well under what a malformed
/// request could make the session walk.
const MAX_SLOTS: usize = 16_384;

/// The `slots` parameter: the slots acted on, each `{track, scene}`.
pub(super) const SLOTS: Param = optional(
    "slots",
    ParamType::Items,
    "several clip slots at once, each {\"track\": id or name, \"scene\": its number from 0 or {\"id\": n}}; \
     their clips keep their places relative to each other, across the tracks in project order and down the scenes",
);

/// The `columns` parameter: the tracks a block is counted across.
pub(super) const COLUMNS: Param = optional(
    "columns",
    ParamType::Items,
    "with slots (or a copied block), the tracks a block is counted across, left to right, as the window shows      them (id or name each; a track folded away in a group or a group's own column left out); default: every      track with clip slots, in project order",
);

/// The launcher's columns as the Launcher view shows them: in the project's track order.
pub(crate) fn view_columns(p: &Project) -> Vec<usize> {
    p.tracks.iter().filter_map(|t| p.launcher.columns.iter().position(|c| c.track == t.id)).collect()
}

/// The columns a block is counted across: the tracks `params.columns` names, in its order, or
/// every track with clip slots ([`view_columns`]). A track the window hides (folded in a group) is
/// left out of the list it sends, so a block never counts, moves into or lands on one it cannot see.
pub(super) fn block_columns(p: &Project, params: &Value) -> Result<Vec<usize>, CommandError> {
    let Some(list) = Args::new(params).value("columns") else { return Ok(view_columns(p)) };
    let list = list.as_array().ok_or("columns must be a list of tracks")?;
    if list.len() > MAX_SLOTS {
        return Err(format!("columns names {} tracks, more than {MAX_SLOTS}", list.len()).into());
    }
    let mut order = Vec::with_capacity(list.len());
    for item in list {
        let track = track_at(p, &json!({ "track": item }), "track")?;
        let column = p
            .launcher
            .columns
            .iter()
            .position(|c| c.track == track)
            .ok_or("each of columns must be a track with clip slots")?;
        if !order.contains(&column) {
            order.push(column);
        }
    }
    Ok(order)
}

/// The slots `params.slots` names, as (column, scene), each once, in the order given.
pub(super) fn slot_list(p: &Project, params: &Value) -> Result<Vec<(usize, usize)>, CommandError> {
    let list = Args::new(params)
        .value("slots")
        .and_then(Value::as_array)
        .ok_or("slots must be a list of {\"track\", \"scene\"}")?;
    if list.is_empty() {
        return Err("slots is empty: give at least one {\"track\", \"scene\"}".into());
    }
    if list.len() > MAX_SLOTS {
        return Err(format!("slots names {} slots, more than {MAX_SLOTS}", list.len()).into());
    }
    let mut slots: Vec<(usize, usize)> = Vec::with_capacity(list.len());
    for item in list {
        if !item.is_object() {
            return Err("each of slots must be {\"track\", \"scene\"}".into());
        }
        let slot = (column_index(p, item)?, scene_index(p, item)?);
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    Ok(slots)
}

/// Whether `track` plays what `clip` holds: notes on a track that takes notes, audio on one that
/// takes audio; an error naming the track when it does not.
fn fits(p: &Project, track: TrackId, clip: &Clip) -> Result<(), CommandError> {
    let (notes, audio) = p.content(clip.content).map_or((false, false), |c| {
        (
            c.lanes.iter().any(|l| matches!(l.data, LaneData::Notes(_))),
            c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))),
        )
    });
    let target = p.track(track).ok_or("the target track is missing")?;
    if (notes && !target.content.notes) || (audio && !target.content.audio) {
        let what = if audio { "an audio clip" } else { "a MIDI clip" };
        return Err(format!("track {:?} cannot hold {what}", target.name).into());
    }
    Ok(())
}

/// A copy of `clip` with `content` in the slot at `column` and `scene`, replacing what is there:
/// a content and a clip id of its own, its fades fitted, as `clip.paste` places one.
fn place_copy(
    p: &mut Project,
    column: usize,
    scene: usize,
    clip: Clip,
    content: ClipContent,
    ara_contents: &[ClipContent],
    ara_hosts: &[(suhina_model::DeviceId, String, suhina_model::DeviceKind)],
) -> Result<(), CommandError> {
    let id = new_content_id(p)?;
    p.contents.push(ClipContent { id, linked: false, ..content });
    let mut placed = Clip { id: p.new_clip_id()?, content: id, start: 0.0, ..clip };
    let mut map = std::collections::BTreeMap::new();
    map.insert(clip.content, id);
    crate::ara::remap_stage_inputs(p, &mut placed, ara_contents, &mut map)?;
    let track = p.launcher.columns.get(column).map(|c| c.track).ok_or("the slot is missing")?;
    crate::ara::remap_hosts(p, track, std::slice::from_mut(&mut placed), ara_hosts)?;
    placed.fit_fades();
    let slot = p.launcher.columns.get_mut(column).and_then(|c| c.slots.get_mut(scene)).ok_or("the slot is missing")?;
    slot.clip = Some(placed);
    Ok(())
}

/// Where a block moved by `by` (places across, scenes down) puts the slot at `column` and
/// `scene`, or an error when it would leave the launcher.
fn moved(
    p: &Project,
    order: &[usize],
    column: usize,
    scene: usize,
    by: (i64, i64),
) -> Result<(usize, usize), CommandError> {
    let at = order.iter().position(|c| *c == column).ok_or("the slot's track is not shown")?;
    let place = i64::try_from(at).ok().and_then(|a| a.checked_add(by.0)).and_then(|a| usize::try_from(a).ok());
    let row = i64::try_from(scene).ok().and_then(|s| s.checked_add(by.1)).and_then(|s| usize::try_from(s).ok());
    let column = place.and_then(|place| order.get(place).copied()).ok_or("the clips would go past the last track")?;
    let scene = row.filter(|s| *s < p.launcher.scenes.len()).ok_or("the clips would go past the last scene")?;
    Ok((column, scene))
}

/// `clip.copy` with `slots`: the slots' clips, each with its place in the block (from its
/// top-left slot, empty slots counted), for a block `clip.paste`.
pub(super) fn copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &session.project;
    let slots = slot_list(p, params)?;
    let order = block_columns(p, params)?;
    let place = |column: usize| order.iter().position(|c| *c == column);
    let left = slots.iter().filter_map(|(c, _)| place(*c)).min().ok_or("the slots' tracks are not shown")?;
    let top = slots.iter().map(|(_, s)| *s).min().unwrap_or(0);
    let mut ordered = slots.clone();
    ordered.sort_by_key(|(c, s)| (place(*c), *s));
    let mut copied = Vec::new();
    let mut offsets = Vec::new();
    for (column, scene) in ordered {
        let Some(clip) = p.launcher.columns.get(column).and_then(|c| c.slots.get(scene)).and_then(|s| s.clip.clone())
        else {
            continue;
        };
        let content = p.content(clip.content).cloned().ok_or("a clip's content is missing")?;
        copied.push((clip, content));
        offsets.push((place(column).unwrap_or(left) - left, scene - top));
    }
    if copied.is_empty() {
        return Err("the slots are empty".into());
    }
    let names: Vec<String> = copied.iter().map(|(_, content)| content.name.clone()).collect();
    let clips: Vec<Clip> = copied.iter().map(|(clip, _)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(p, &clips);
    let ara_hosts = crate::ara::host_devices(p, &clips);
    session.clipboards.clips = copied;
    session.clipboards.tracks = Vec::new();
    session.clipboards.under = Vec::new();
    session.clipboards.span = None;
    session.clipboards.slots = offsets;
    session.clipboards.ara_contents = ara_contents;
    session.clipboards.ara_hosts = ara_hosts;
    Ok(json!({ "copied": names }))
}

/// `clip.paste` of a copied block on a slot: the block's top-left on `column` and `scene`, each
/// clip a copy in its place, replacing the clips there; refused, with nothing placed, when part of
/// it would leave the launcher or land on a track that cannot play it.
pub(super) fn paste(session: &mut Session, params: &Value, column: usize, scene: usize) -> Result<Value, CommandError> {
    let p = &session.project;
    let order = block_columns(p, params)?;
    let anchor = order.iter().position(|c| *c == column).ok_or("the track's slots are not shown")?;
    let copied = session.clipboards.clips.clone();
    let offsets = session.clipboards.slots.clone();
    if copied.len() != offsets.len() {
        return Err("the copied clips are not a block of slots".into());
    }
    let mut targets = Vec::with_capacity(copied.len());
    for ((_, content), (across, down)) in copied.iter().zip(&offsets) {
        let target = order.get(anchor + across).copied().ok_or("the clips would go past the last track")?;
        let row = scene + down;
        if row >= p.launcher.scenes.len() {
            return Err("the clips would go past the last scene".into());
        }
        let track = p.launcher.columns.get(target).map(|c| c.track).ok_or("the slot is missing")?;
        // The copy's content is the clipboard's, not yet in the project: checked against it.
        let notes = content.lanes.iter().any(|l| matches!(l.data, LaneData::Notes(_)));
        let audio = content.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_)));
        let target_track = p.track(track).ok_or("the target track is missing")?;
        if (notes && !target_track.content.notes) || (audio && !target_track.content.audio) {
            let what = if audio { "an audio clip" } else { "a MIDI clip" };
            return Err(format!("track {:?} cannot hold {what}", target_track.name).into());
        }
        targets.push((target, row));
    }
    let ara_contents = session.clipboards.ara_contents.clone();
    let ara_hosts = session.clipboards.ara_hosts.clone();
    let p = &mut session.project;
    for ((clip, content), (target, row)) in copied.into_iter().zip(targets) {
        place_copy(p, target, row, clip, content, &ara_contents, &ara_hosts)?;
    }
    Ok(json!({ "pasted": offsets.len() }))
}

/// `clip.delete` with `slots`: every listed slot's clip; empty slots are passed over.
pub(super) fn delete(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let slots = slot_list(&session.project, params)?;
    let mut deleted = 0;
    for (column, scene) in slots {
        if let Some(slot) = session.project.launcher.columns.get_mut(column).and_then(|c| c.slots.get_mut(scene))
            && slot.clip.take().is_some()
        {
            deleted += 1;
        }
    }
    if deleted == 0 {
        return Err("the slots are empty".into());
    }
    Ok(json!({ "deleted": deleted }))
}

/// `clip.moveSlot` with `slots`: the block moved (or with `copy`, copied) so the slot `track`
/// and `scene` name lands on `toTrack` and `toScene`, the others keeping their places relative
/// to it, replacing the clips where they land; refused, with nothing moved, when part of it would
/// leave the launcher or land on a track that cannot play it.
pub(super) fn move_block(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &session.project;
    let mut slots = slot_list(p, params)?;
    let grabbed = (column_index(p, params)?, scene_index(p, params)?);
    if !slots.contains(&grabbed) {
        slots.push(grabbed);
    }
    let order = block_columns(p, params)?;
    let to_column = match Args::new(params).value("toTrack") {
        None => grabbed.0,
        Some(_) => {
            let track = track_at(p, params, "toTrack")?;
            p.launcher.columns.iter().position(|c| c.track == track).ok_or("the target track has no clip slots")?
        }
    };
    let to_scene = opt_scene_at(p, params, "toScene")?.unwrap_or(grabbed.1);
    let place = |column: usize| order.iter().position(|c| *c == column).and_then(|i| i64::try_from(i).ok());
    let across = place(to_column).zip(place(grabbed.0)).map(|(to, from)| to - from).ok_or("a track is not shown")?;
    let down = i64::try_from(to_scene).ok().zip(i64::try_from(grabbed.1).ok()).map(|(to, from)| to - from);
    let by = (across, down.ok_or("the scene is out of range")?);
    let copy = match Args::new(params).value("copy") {
        None => false,
        Some(v) => v.as_bool().ok_or("copy must be true or false")?,
    };
    if by == (0, 0) && !copy {
        return Ok(json!({ "moved": 0 }));
    }
    // Every clip's place and fit first, so a refusal leaves the launcher as it was.
    let mut moves = Vec::new();
    for (column, scene) in slots {
        let Some(clip) = p.launcher.columns.get(column).and_then(|c| c.slots.get(scene)).and_then(|s| s.clip.clone())
        else {
            continue;
        };
        let target = moved(p, &order, column, scene, by)?;
        let track = p.launcher.columns.get(target.0).map(|c| c.track).ok_or("the slot is missing")?;
        fits(p, track, &clip)?;
        moves.push(((column, scene), target, clip));
    }
    if moves.is_empty() {
        return Err("the slots are empty".into());
    }
    let count = moves.len();
    let clips: Vec<Clip> = moves.iter().map(|(_, _, clip)| clip.clone()).collect();
    let ara_contents = crate::ara::stage_contents(&session.project, &clips);
    let ara_hosts = crate::ara::host_devices(&session.project, &clips);
    let p = &mut session.project;
    if copy {
        for (_, (column, scene), clip) in moves {
            let content = p.content(clip.content).cloned().ok_or("a clip's content is missing")?;
            place_copy(p, column, scene, clip, content, &ara_contents, &ara_hosts)?;
        }
        return Ok(json!({ "copied": count }));
    }
    // Lifted out first, so a clip landing where another of the block was is not taken with it.
    for ((column, scene), _, _) in &moves {
        if let Some(slot) = p.launcher.columns.get_mut(*column).and_then(|c| c.slots.get_mut(*scene)) {
            slot.clip = None;
        }
    }
    for (_, (column, scene), clip) in moves {
        let slot =
            p.launcher.columns.get_mut(column).and_then(|c| c.slots.get_mut(scene)).ok_or("the slot is missing")?;
        slot.clip = Some(clip);
    }
    Ok(json!({ "moved": count }))
}
