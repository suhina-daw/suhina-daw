// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clip on a lane: its box, its drags (move, edges, fades, gain), and how it is painted.

use super::*;

/// Where a dragged clip goes: where it started until it has moved half a grid step sideways, so a
/// clip off the grid keeps its place going to another track; on the grid from there on.
pub(super) fn drag_place(raw: f64, origin: f64, grid: TimelineGrid, free: bool) -> f64 {
    if !free && grid.snaps && (raw - origin).abs() < grid.step / 2.0 { origin } else { grid.place(raw, free, false) }
}

/// The keys held over a clip's edge drag: Alt alone lets the edge off the grid, as Alt does for
/// every other drag; Shift (or Ctrl and Alt) stretches an audio clip's audio with it (Settings ›
/// Arrangement).
pub(super) fn edge_keys(ui: &Ui) -> (bool, bool) {
    // Off the grid with Alt; a stretch with Shift (Alt and Shift: a free stretch), or Ctrl and
    // Alt as before (#833).
    ui.input(|i| {
        let stretch = i.modifiers.shift || (i.modifiers.alt && i.modifiers.command);
        (i.modifiers.alt && !i.modifiers.command, stretch)
    })
}

/// Where a clip's edges are while `drag` moves one: on the grid (free with `free`), kept at
/// least a grid step (or a 16th of a beat) long, its left edge no earlier than its content's
/// start and its right edge no later than its audio's end (none for a looping clip), as
/// `clip.trim` keeps them. A stretch (`stretch`) scales the audio to the new length, so it has
/// neither limit, only the song's start (#833).
pub(super) fn edge_extent(
    clip: &ClipBox,
    drag: EdgeDrag,
    grid: &TimelineGrid,
    free: bool,
    stretch: bool,
) -> (f64, f64) {
    let end = clip.start + clip.length;
    // A clip already shorter than a grid step keeps at least its length: a coarse grid (1 bar)
    // does not stretch a short clip just because its edge was touched.
    let least = if free || !grid.snaps { 1.0 / 16.0 } else { grid.step.min(clip.length).max(1.0 / 16.0) };
    let start_edge = if drag.grab == EdgeGrab::Left { clip.start } else { end };
    // Not moved yet (a press on the edge): nothing changes.
    if (drag.raw - start_edge).abs() < 1e-9 {
        return (clip.start, end);
    }
    let beat = grid.place(drag.raw, free, false);
    match drag.grab {
        EdgeGrab::Left if stretch => (beat.min(end - least).max(0.0), end),
        EdgeGrab::Left => (beat.max(clip.earliest_start).min(end - least).max(0.0), end),
        EdgeGrab::Right if stretch => (clip.start, beat.max(clip.start + least)),
        EdgeGrab::Right => {
            let to = beat.max(clip.start + least);
            (clip.start, clip.latest_end.map_or(to, |last| to.min(last.max(clip.start + least))))
        }
    }
}

/// Where `clip`'s edges go when another selected clip's `grab` edge is dragged `by` beats: its
/// same edge moves as far, within its own limits, as `clip.trimMany` does (#956).
pub(super) fn edge_by(clip: &ClipBox, grab: EdgeGrab, by: f64, grid: &TimelineGrid) -> (f64, f64) {
    let edge = if grab == EdgeGrab::Left { clip.start } else { clip.start + clip.length };
    let drag = EdgeDrag { key: (TrackId(0), clip.id), grab, raw: edge + by, from: edge, origin: 0.0 };
    edge_extent(clip, drag, grid, true, false)
}

/// `extent` (a clip's new start and end) kept off the other selected clips of its lane, as
/// `clip.trimMany` keeps it: an end moved on stops where the next of them begins, a start moved
/// back where the one before ends.
pub(super) fn off_the_selection(
    extent: (f64, f64),
    clip: &ClipBox,
    lane: &Lane,
    selected: &[(TrackId, ClipId)],
) -> (f64, f64) {
    let end = clip.start + clip.length;
    let others = || lane.clips.iter().filter(|c| c.id != clip.id && selected.contains(&(lane.track, c.id)));
    let next = others().filter(|c| c.start >= end - 1e-9).map(|c| c.start).fold(f64::INFINITY, f64::min);
    let previous = others()
        .filter(|c| c.start + c.length <= clip.start + 1e-9)
        .map(|c| c.start + c.length)
        .fold(f64::NEG_INFINITY, f64::max);
    let to = if extent.1 > end { extent.1.min(next.max(end)) } else { extent.1 };
    let from = if extent.0 < clip.start { extent.0.max(previous.min(clip.start)) } else { extent.0 };
    (from, to)
}

/// A fade's length after a drag of `raw` beats: its end on the grid (unless `grid` is `None`,
/// Alt held, or a grid that does not snap), and no longer than the clip leaves beside the other
/// fade. No fade and all the room
/// there is snap too, so a clip that does not start or end on the grid can still be faded over
/// its whole length.
pub(super) fn fade_length(raw: f64, edge: FadeEdge, clip: &ClipBox, other: f64, grid: Option<TimelineGrid>) -> f64 {
    if !raw.is_finite() {
        return 0.0;
    }
    let end = clip.start + clip.length;
    let room = (clip.length - other).max(0.0);
    let snapped = match grid.filter(|g| g.snaps) {
        Some(g) => {
            let on_grid = match edge {
                FadeEdge::In => g.place(clip.start + raw, false, false) - clip.start,
                FadeEdge::Out => end - g.place(end - raw, false, false),
            };
            [0.0, room].into_iter().fold(on_grid, |best, v| if (v - raw).abs() < (best - raw).abs() { v } else { best })
        }
        None => raw,
    };
    if snapped.is_finite() { snapped.clamp(0.0, room) } else { 0.0 }
}

/// The gain a clip's fades give the waveform's column at `x`, measured from the clip's true
/// `ends` on screen (`clip_ends`), `per_point` beats to a point: zoomed far in, the drawn body is
/// cut within its reach of the view, and a fade measured from the cut would start again there.
pub(super) fn column_fade(x: f32, ends: egui::Rangef, per_point: f64, shown: &Shown) -> f32 {
    let length = (f64::from(ends.max) - f64::from(ends.min) + 1.0) * per_point;
    let from_edge = (f64::from(x) - f64::from(ends.min)) * per_point;
    fade_gain(from_edge + per_point / 2.0, length, shown)
}

/// The gain a clip's fades give `beats` into a clip `length` beats long, each fade following its
/// shape and curve, 0 … 1 (`docs/spec/arrangement-editing.md` › Fades).
pub(super) fn fade_gain(beats: f64, length: f64, shown: &Shown) -> f32 {
    let fade_in = if shown.fade_in > 0.0 { shown.fade_in_curve.gain(beats / shown.fade_in) } else { 1.0 };
    let fade_out =
        if shown.fade_out > 0.0 { shown.fade_out_curve.gain((length - beats) / shown.fade_out) } else { 1.0 };
    (fade_in.clamp(0.0, 1.0) * fade_out.clamp(0.0, 1.0)) as f32
}

/// What a fade shape is called in its menu.
pub(super) fn shape_label(shape: FadeShape) -> &'static str {
    match shape {
        FadeShape::Linear => "Linear",
        FadeShape::EqualPower => "Equal power",
        FadeShape::Fast => "Fast",
        FadeShape::Slow => "Slow",
        FadeShape::SCurve => "S-curve",
        FadeShape::Cosine => "Cosine",
    }
}

/// The curve that puts a fade's curve handle at height `y` in the clip `rect`: the handle sits on
/// the fade's line half-way through it, so it follows the pointer up and down until the curve
/// reaches −1 or +1.
pub(super) fn curve_at(rect: Rect, shape: FadeShape, y: f32) -> f64 {
    let (top, bottom) = (rect.top() + 2.0, rect.bottom());
    let gain = if bottom > top { f64::from((bottom - y) / (bottom - top)) } else { f64::NAN };
    FadeCurve::through(shape, gain)
}

/// Most points a fade's line is drawn with, however wide the fade is on screen.
pub(super) const FADE_LINE_POINTS: usize = 256;

/// The points of a fade's line in the clip `rect`: from the silent bottom corner to full level
/// at the top, following `curve`, from `from` to `to` (left to right; `to` is the silent end for
/// a fade-out). Sampled every 2 points, at most [`FADE_LINE_POINTS`].
pub(super) fn fade_line(rect: Rect, edge: FadeEdge, from: f32, to: f32, curve: FadeCurve) -> Vec<Pos2> {
    fade_line_within(rect, edge, from, to, curve, egui::Rangef::EVERYTHING)
}

/// The part of [`fade_line`] inside `within` (the view, say), its shape still worked out over the
/// whole fade from `from` to `to`: a fade far wider than the view is drawn at its full detail
/// where it shows, and nothing of it where it does not.
pub(super) fn fade_line_within(
    rect: Rect,
    edge: FadeEdge,
    from: f32,
    to: f32,
    curve: FadeCurve,
    within: egui::Rangef,
) -> Vec<Pos2> {
    let (top, bottom) = (rect.top() + 2.0, rect.bottom());
    let width = (to - from).max(0.0);
    let (left, right) = (from.max(within.min), to.min(within.max));
    if right < left {
        return Vec::new();
    }
    let shown = right - left;
    let steps = ((shown / 2.0).ceil() as usize).clamp(1, FADE_LINE_POINTS - 1);
    (0..=steps)
        .map(|i| {
            let x = left + shown * i as f32 / steps as f32;
            let along = if width > 0.0 { f64::from((x - from) / width) } else { 1.0 };
            let t = if edge == FadeEdge::In { along } else { 1.0 - along };
            Pos2::new(x, bottom - curve.gain(t) as f32 * (bottom - top))
        })
        .collect()
}

/// Where a fade's curve handle sits: on its line half-way through the fade.
pub(super) fn curve_handle(rect: Rect, edge: FadeEdge, fade: f32, curve: FadeCurve) -> Pos2 {
    let (top, bottom) = (rect.top() + 2.0, rect.bottom());
    let x = match edge {
        FadeEdge::In => rect.left() + fade / 2.0,
        FadeEdge::Out => rect.right() - fade / 2.0,
    };
    Pos2::new(x, bottom - curve.gain(0.5) as f32 * (bottom - top))
}

/// The least height a stacked clip's row is drawn and hit at: on a lane too low for every row,
/// the rows overlap rather than shrink to nothing, so no clip ever leaves the lane.
pub(super) const LEAST_SUB_ROW: f32 = 2.0;

/// The part of a lane a clip in sub-row `row` of `rows` is drawn in: a share of the lane, at
/// least [`LEAST_SUB_ROW`] tall and inside the lane.
pub(super) fn sub_row(lane_time: Rect, row: usize, rows: usize) -> Rect {
    let rows = rows.max(1) as f32;
    let height = lane_time.height() / rows;
    let least = LEAST_SUB_ROW.min(lane_time.height().max(0.0));
    let top = lane_time.top() + height * row as f32;
    let last_top = (lane_time.bottom() - least).max(lane_time.top());
    let shown_top = top.round().clamp(lane_time.top(), last_top);
    let bottom = ((top + height).round() - 1.0).max(shown_top + least);
    Rect::from_x_y_ranges(lane_time.x_range(), egui::Rangef::new(shown_top, bottom))
}

pub(super) fn clip_rect(lane_time: Rect, start: f64, length: f64, x_of: &dyn Fn(f64) -> f32) -> Rect {
    // Held to a reach well past the lane's sides: zoomed in, a clip's ends are hundreds of
    // thousands of points away, and a body drawn out to them lost precision and flickered. An end
    // past the reach is far out of sight, so nothing (an edge, a handle) is seen where it is cut.
    let reach = (lane_time.left() - CLIP_REACH, lane_time.right() + CLIP_REACH);
    let left = x_of(start).round().clamp(reach.0, reach.1);
    let right = (x_of(start + length).round() - 1.0).clamp(reach.0, reach.1);
    Rect::from_min_max(Pos2::new(left, lane_time.top()), Pos2::new(right.max(left + 1.0), lane_time.bottom()))
}

/// How far past a lane's sides a clip's drawn body reaches (`clip_rect`).
const CLIP_REACH: f32 = 4000.0;

/// A clip's true ends on screen, as `clip_rect` rounds them but not held within its reach:
/// its fades and their handles are placed from these, so a fade whose clip starts (or ends)
/// far out of sight is still drawn where it is, not from where the drawn body was cut.
pub(super) fn clip_ends(start: f64, length: f64, x_of: &dyn Fn(f64) -> f32) -> egui::Rangef {
    let left = x_of(start).round();
    let right = (x_of(start + length).round() - 1.0).max(left + 1.0);
    egui::Rangef::new(left, right)
}

/// The clip `rect` with its true `ends` across: where its fades are measured from.
pub(super) fn fade_space(rect: Rect, ends: egui::Rangef) -> Rect {
    Rect::from_x_y_ranges(ends, rect.y_range())
}

/// One arrangement clip: draws it and moves it when dragged, along its lane or onto another.
/// Returns the clip and its start when it is being dragged onto another lane, to be drawn there.
#[allow(clippy::too_many_arguments)]
pub(super) fn clip_box<'a>(
    ui: &Ui,
    painter: &egui::Painter,
    row: Row,
    lane: &'a Lane,
    clip: &'a ClipBox,
    x_of: &dyn Fn(f64) -> f32,
    bar_beats: f64,
    lane_at: &dyn Fn(Pos2) -> Option<TrackId>,
    timeline: &Timeline,
    clip_order: &[ClipSpot],
    state: &mut ArrangementViewState,
    actions: &mut Vec<Action>,
) -> Option<(&'a Lane, &'a ClipBox, f64)> {
    let key = (lane.track, clip.id);
    let mine = |drag: &ClipDrag| (drag.track, drag.clip) == key;
    // A moved clip starts on a grid line, or where it is let go with Alt held.
    let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
    let free = ui.input(|i| i.modifiers.alt);
    let snapped = |raw: f64| grid.place(raw, free, false);
    let at = match state.gesture.clip().copied() {
        Some(drag) if mine(&drag) => drag_place(drag.start, drag.origin, grid, free),
        // Another clip of the selection is dragged: this one moves by as much.
        Some(drag) if state.is_selected(key) && state.is_selected((drag.track, drag.clip)) => {
            (clip.start + drag_place(drag.start, drag.origin, grid, free) - drag.origin).max(0.0)
        }
        _ => clip.start,
    };
    // Just moved or trimmed with its selection: drawn where it went until the project has it.
    let pass = ui.ctx().cumulative_pass_nr();
    state.settling.retain(|s| {
        s.key != key
            || !((clip.start - s.from).abs() < 1e-9 && (clip.start + clip.length - s.to).abs() < 1e-9 || pass > s.until)
    });
    let settled = state.settling.iter().find(|s| s.key == key).copied();
    let at = match settled {
        Some(s) if s.moved => s.from,
        _ => at,
    };
    // Where it was last frame takes the pointer; it is drawn where this frame's drag puts it.
    let space = if clip.rows > 1 { sub_row(row.time, clip.row, clip.rows) } else { row.time };
    let visible = clip_rect(space, at, clip.length, x_of).intersect(row.clip);
    if visible.width() <= 0.0 || visible.height() <= 0.0 {
        return None;
    }
    let bar = u64::from(timeline.meter.position(clip.start.max(0.0)).bar) + 1;
    let name = if clip.name.is_empty() { "clip" } else { clip.name.as_str() };
    let response = ui.interact(visible, Id::unique(("arrangement-clip", clip.id.0)), Sense::click_and_drag());
    // The cursor says what a drag does: the lower half moves the clip (a hand; with the copy key
    // held, the copy cursor), the upper half selects time (a text cursor).
    let copy_key = ui.input(|i| if state.time_select_ctrl { i.modifiers.shift } else { i.modifiers.command });
    // A click on the name bar picks the whole clip; one in the body below it sets where play
    // starts.
    let on_bar = |y: f32| clip_name_bar(visible).is_some_and(|bar| y < bar.bottom());
    // Where a plain drag selects time: the body under the name bar (the default, the name bar
    // moving the clip), or the upper half (Lower half, the lower half moving it); with Ctrl held
    // instead when that setting is on.
    let bar_moves = state.name_bar_moves && clip_name_bar(visible).is_some();
    let selects_at = |y: f32| {
        if bar_moves { !on_bar(y) } else { clip_grab_area(visible).is_some_and(|grab| y < grab.top()) }
    };
    let in_body = |y: f32| !state.time_select_ctrl && selects_at(y);
    if state.gesture.clip().copied().is_some_and(|d| mine(&d) && (d.copy || copy_key)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
    } else if response.hover_pos().is_some_and(|p| in_body(p.y)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(if copy_key { egui::CursorIcon::Copy } else { egui::CursorIcon::Grab });
    }
    let label = format!("Clip {name} on {} at bar {bar}{}", lane.name, if clip.linked { ", linked" } else { "" });
    // Selected or not, as it is drawn: a screen reader and the tests read it (#695).
    let picked = state.is_selected(key);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, &label));
    let stack = if clip.audio { state.stack_audio } else { state.stack_midi };
    // A right-click remembers the beat under the pointer, for the menu's Split here.
    if response.secondary_clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let raw = clip.start + f64::from((pointer.x - x_of(clip.start)) / state.beat_width);
        let on_grid = snapped(raw);
        let free = ui.input(|i| i.modifiers.alt) || on_grid <= clip.start || on_grid >= clip.start + clip.length;
        state.split_at = Some(if free { raw } else { on_grid });
    }
    let split_at = state.split_at;
    // The menu acts on the whole selection when this clip is part of it, else on this clip alone.
    let menu_clips: Vec<(TrackId, ClipId)> = if state.is_selected(key) { state.selected.clone() } else { vec![key] };
    // The menu stays open on a click inside: the rename's field and button live here. When it
    // is not open, its rename's draft dies: a reopen starts from the name as it is now.
    if !response.context_menu_opened() {
        ui.ctx().data_mut(|d| d.remove::<String>(Id::unique(("clip-rename", key.1.0))));
    }
    egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        // Link, when the clips play the same notes or audio but not yet one content.
        let shown: Vec<&ClipBox> = menu_clips
            .iter()
            .filter_map(|(track, id)| {
                timeline.lanes.iter().filter(|l| l.track == *track).flat_map(|l| &l.clips).find(|c| c.id == *id)
            })
            .collect();
        let linkable = shown.len() > 1
            && shown.len() == menu_clips.len()
            && shown.iter().all(|c| c.material != 0 && c.material == shown[0].material)
            && shown.iter().any(|c| c.stack_key.0 != shown[0].stack_key.0);
        let links = menus::ClipLinks { linked: clip.linked, linkable };
        menus::clip_menu(ui, lane.track, &menu_clips, stack, clip.enabled, links, &clip.name, actions);
        // Consolidate joins every clip of the menu's on this track, from the first start to the
        // last end, so two selected clips become one.
        let joined = menu_clips
            .iter()
            .filter(|(track, _)| *track == lane.track)
            .filter_map(|(_, id)| lane.clips.iter().find(|c| c.id == *id))
            .fold((clip.start, clip.start + clip.length), |(s, e), c| (s.min(c.start), e.max(c.start + c.length)));
        menus::clip_edit_menu(ui, lane.track, clip.id, (clip.start, clip.length), joined, split_at, actions);
        if let Some(view) = &clip.audio_view {
            crate::arrangement::envelope::clear_item(ui, clip.id, &view.envelope, actions);
        }
        if clip.audio {
            let audio: Vec<_> = shown.iter().filter(|c| c.audio).map(|c| c.id).collect();
            menus::reverse_item(ui, &audio, actions);
            menus::ara_menu(
                ui,
                lane.track,
                clip.id,
                &state.ara_plugins,
                &state.ara_in_use,
                clip.ara.as_deref().map(|name| (name, clip.ara_spec.as_deref())),
                actions,
            );
        }
    });
    let (shift, command) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
    let tool = state.tool;
    let paints = tool == ArrangementTool::Range || response.interact_pointer_pos().is_some_and(|p| in_body(p.y));
    // A drag that selects time rather than moving the clip: with the Range tool, from anywhere
    // on a clip; with the Select tool, with Ctrl held or from the clip's lower half on a lane
    // tall enough to have one, as the setting says (#991). The press's own place decides, so a
    // held press knows before the drag is what it is holding: a time-selection's press grabs
    // no clip.
    let press_selects_time = match tool {
        ArrangementTool::Range => ui.input(|i| i.pointer.press_origin()).is_some(),
        ArrangementTool::Select => ui
            .input(|i| i.pointer.press_origin())
            .is_some_and(|origin| if state.time_select_ctrl { command } else { selects_at(origin.y) }),
        _ => false,
    };
    let selects_time = response.drag_started_by(egui::PointerButton::Primary) && press_selects_time;
    // The Split, Erase and Mute tools act on the clip clicked, and nothing else does (#991).
    let tool_click =
        response.clicked() && matches!(tool, ArrangementTool::Split | ArrangementTool::Erase | ArrangementTool::Mute);
    if tool_click && let Some(pointer) = response.interact_pointer_pos() {
        match tool {
            ArrangementTool::Split => {
                let raw = clip.start + f64::from((pointer.x - x_of(clip.start)) / state.beat_width);
                let on_grid = snapped(raw);
                let free =
                    ui.input(|i| i.modifiers.alt) || on_grid <= clip.start || on_grid >= clip.start + clip.length;
                let at = if free { raw } else { on_grid };
                actions.push(Action::new("clip.split", json!({ "clip": clip.id.0, "at": at })));
            }
            ArrangementTool::Erase => actions.push(Action::new("clip.delete", json!({ "clip": clip.id.0 }))),
            _ => actions.push(Action::new(
                "clip.setEnabled",
                json!({ "clips": [{ "clip": clip.id.0 }], "enabled": !clip.enabled }),
            )),
        }
    }
    if response.hovered() {
        match tool {
            ArrangementTool::Split | ArrangementTool::Draw => ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair),
            ArrangementTool::Erase | ArrangementTool::Mute => ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand),
            ArrangementTool::Range => ui.ctx().set_cursor_icon(egui::CursorIcon::Text),
            ArrangementTool::Select => {}
        }
    }
    if selects_time {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            let row = (clip.rows > 1).then_some((lane.track, clip.row, clip.rows));
            state.gesture.begin(Gesture::Marquee(Marquee::new(origin, state.scroll, true, row)));
        }
    } else if response.clicked() || response.drag_started_by(egui::PointerButton::Primary) {
        // Clips picked by a click or moved: the time selection gives way to them.
        state.time_selection = None;
    }
    // With its gain envelope being edited, the body adds and moves points, not the clip
    // (`docs/spec/clip-panel.md` › Gain envelope).
    let envelope_edited = clip.audio_view.is_some() && crate::arrangement::envelope::is_editing(ui.ctx(), clip.id);
    if response.double_clicked() && !envelope_edited {
        state.clip_opened = true;
    }
    if response.clicked() && !tool_click {
        state.pick_clip(key, shift, command, clip_order);
        state.clip_clicked = true;
        // The clips drawn before this one this frame still show the old selection: one more
        // frame at once, or the old highlight stays until the pointer moves again (#695).
        ui.ctx().request_repaint();
        // A click on its name bar picks the whole clip: play starts from its start, as the
        // setting says. A click in its body also moves the play position there, on the grid
        // (Alt: free), as a click on an empty lane does, and play starts there however the clip
        // is picked; an ARA plug-in's editor follows it (#717).
        match response.interact_pointer_pos() {
            // The painting part of the clip (or the Range tool); where the clip is picked or moved,
            // it is picked whole, however its start lies on the grid.
            Some(pointer) if paints => {
                let free = ui.input(|i| i.modifiers.alt);
                let raw = f64::from((pointer.x - x_of(0.0)) / state.beat_width);
                let beat = clip_body_beat(raw, clip.start, clip.start + clip.length, grid, free);
                state.picked_whole = false;
                state.insert = Some((lane.track, beat));
                // The next start begins there; playback is not moved (#657).
                actions.push(Action::new("transport.setStart", json!({ "beats": beat })));
            }
            _ => {
                state.picked_whole = true;
                state.whole_clip_clicked = true;
                state.insert = None;
            }
        }
    } else if response.drag_started_by(egui::PointerButton::Primary) && !selects_time && !state.is_selected(key) {
        // Pressing a clip that is already selected keeps the selection, so a drag can start there.
        state.pick_clip(key, shift, command, clip_order);
        state.picked_whole = true;
        ui.ctx().request_repaint();
    }
    if response.clicked() || (response.drag_started_by(egui::PointerButton::Primary) && !selects_time) {
        // The track being worked on: a folded group shows this track while it is one of its own.
        state.targeted = Some(lane.track);
    }
    // A press held on the clip before the pointer has moved enough for the drag to be decided:
    // the view may switch under it (Tab), and the press then carries the clip like a drag. Only
    // the Select tool's press grabs: the others act on their click or paint time (#991). A
    // time-selection's press grabs nothing — its origin said so, or the modifiers say so now.
    // A press that is let go dies at the frame's start (`begin_clip_carry`), even when this
    // widget is gone by then.
    // A press Escape let go of grabs nothing for the rest of it.
    if response.is_pointer_button_down_on()
        && tool == ArrangementTool::Select
        && ui.input(|i| i.pointer.primary_down())
        && !state.gesture.cancelled()
    {
        // A time selection being painted stays one when its modifiers are let go mid-drag.
        if press_selects_time || state.gesture.marquee().is_some_and(|m| m.time) {
            // The modifiers of a time selection arrived while the button is still down: the
            // press selects time now, and its record of a grab dies here.
            if state.pressed_clip == Some(key) {
                state.pressed_clip = None;
            }
        } else {
            state.pressed_clip = Some(key);
        }
    }
    if response.drag_started_by(egui::PointerButton::Primary) && !selects_time && tool == ArrangementTool::Select {
        state.gesture.begin(Gesture::Clip(ClipDrag {
            track: lane.track,
            clip: clip.id,
            start: clip.start,
            target: lane.track,
            origin: clip.start,
            copy: copy_key,
            new_track: false,
        }));
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(drag) = state.gesture.clip_mut()
        && (drag.track, drag.clip) == key
    {
        drag.start += f64::from(response.drag_delta().x / state.beat_width);
        if let Some(pointer) = response.interact_pointer_pos() {
            match lane_at(pointer) {
                Some(target) => {
                    drag.target = target;
                    drag.new_track = false;
                }
                None => {
                    drag.new_track =
                        state.below_tracks.is_some_and(|(top, bottom)| pointer.y > top && pointer.y < bottom);
                }
            }
        }
        // Over a track of the other kind that holds clips, the drop is refused, and the pointer
        // says so; an empty one takes the clip's kind (#945).
        if let Some(target) = timeline.lanes.iter().find(|l| l.track == drag.target && l.track != lane.track) {
            let other =
                if clip.audio { !target.plays_audio && target.notes } else { !target.notes && target.plays_audio };
            let holds = !target.clips.is_empty() || timeline.takes.iter().any(|t| t.track == target.track);
            if other && holds {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
            }
        }
    }
    if response.drag_stopped_by(egui::PointerButton::Primary)
        && let Some(drag) = state.gesture.end_clip(|d| (d.track, d.clip) == key)
    {
        let start = drag_place(drag.start, drag.origin, grid, free);
        let stack = (clip.audio && state.stack_audio) || (!clip.audio && state.stack_midi);
        let moved = drag.new_track || drag.target != lane.track || (start - clip.start).abs() > 1e-9;
        // How many tracks down the drop is from this clip's own, among the tracks that hold clips:
        // a selection on several tracks moves by as many.
        let holders: Vec<TrackId> =
            timeline.lanes.iter().filter(|l| l.kind == ColumnKind::Track).map(|l| l.track).collect();
        let place = |track: TrackId| holders.iter().position(|t| *t == track).map(|i| i as i64);
        let tracks_by = place(drag.target).zip(place(lane.track)).map(|(to, from)| to - from).unwrap_or(0);
        // Copied: the clips stay, and copies (each playing a content of its own) go where they
        // were dropped; a selection is copied whole.
        let copying = drag.copy || copy_key;
        if copying {
            let chosen: Vec<(TrackId, ClipId)> =
                if state.is_selected(key) && state.selected.len() > 1 { state.selected.clone() } else { vec![key] };
            let clips: Vec<Value> = chosen.iter().map(|(_, id)| json!({ "clip": id.0 })).collect();
            let mut params = json!({ "clips": clips, "beats": start - clip.start, "copy": true });
            if drag.new_track {
                params["toNewTrack"] = json!(true);
                params["color"] = json!(hex(clip.color));
            } else if drag.target != lane.track && chosen.iter().all(|(track, _)| *track == lane.track) {
                params["toTrack"] = json!(drag.target.0);
                params["color"] = json!(hex(clip.color));
            } else if tracks_by != 0 {
                params["tracksBy"] = json!(tracks_by);
            }
            if stack {
                params["stack"] = json!(true);
            }
            if moved {
                actions.push(Action::new("clip.moveMany", params));
            }
        } else if state.selected.len() > 1 && state.is_selected(key) {
            // The whole selection moves by as much, at once: to another track when all of it is on
            // this one, by as many tracks when it is on several, or to a new track. On its own
            // tracks, each clip is drawn where it went until the project has it.
            if moved && !drag.new_track && drag.target == lane.track && tracks_by == 0 {
                let by = start - clip.start;
                let until = ui.ctx().cumulative_pass_nr() + 30;
                for &(track, id) in &state.selected {
                    if let Some(c) = timeline
                        .lanes
                        .iter()
                        .find(|l| l.track == track)
                        .and_then(|l| l.clips.iter().find(|c| c.id == id))
                    {
                        let from = (c.start + by).max(0.0);
                        state.settling.push(Settling {
                            key: (track, id),
                            from,
                            to: from + c.length,
                            moved: true,
                            until,
                        });
                    }
                }
            }
            let clips: Vec<Value> = state.selected.iter().map(|(_, id)| json!({ "clip": id.0 })).collect();
            let mut params = json!({ "clips": clips, "beats": start - clip.start });
            if drag.new_track {
                params["toNewTrack"] = json!(true);
                params["color"] = json!(hex(lane.color));
            } else if drag.target != lane.track && state.selected.iter().all(|(track, _)| *track == lane.track) {
                params["toTrack"] = json!(drag.target.0);
                params["color"] = json!(hex(lane.color));
            } else if tracks_by != 0 {
                params["tracksBy"] = json!(tracks_by);
            }
            if stack {
                params["stack"] = json!(true);
            }
            if moved {
                actions.push(Action::new("clip.moveMany", params));
            }
        } else if drag.new_track {
            let mut params = json!({
                "clips": [{ "clip": clip.id.0 }],
                "beats": start - clip.start,
                "toNewTrack": true,
                "color": hex(clip.color),
            });
            if stack {
                params["stack"] = json!(true);
            }
            actions.push(Action::new("clip.moveMany", params));
        } else {
            let mut params = json!({ "clip": clip.id.0, "start": start });
            if drag.target != lane.track {
                params["toTrack"] = json!(drag.target.0);
                params["color"] = json!(hex(clip.color));
            }
            if stack {
                params["stack"] = json!(true);
            }
            if moved {
                actions.push(Action::new("clip.move", params));
                if drag.target == lane.track {
                    let until = ui.ctx().cumulative_pass_nr() + 30;
                    state.settling.push(Settling { key, from: start, to: start + clip.length, moved: true, until });
                }
            }
        }
        // Dropped on another track: the view draws it there, as while it was dragged, until the
        // project has moved it.
        if moved && !copying && (drag.target != lane.track || drag.new_track) {
            state.landing = Some(ClipDrag { start, ..drag });
            return Some((lane, clip, start));
        }
        // Drawn where it was dropped until the project has moved it.
        let rect = clip_rect(space, start, clip.length, x_of);
        let shown = Shown::of(clip);
        paint_clip(
            &painter.with_clip_rect(row.clip),
            rect,
            clip_ends(start, clip.length, x_of),
            lane,
            clip,
            shown,
            start,
            x_of,
            state.beat_width,
            timeline,
            true,
            &state.clip_look(),
        );
        return None;
    }

    // While one of its edges is dragged the clip is drawn at the length it has so far; its gain
    // field, its edges' handles and its fade handles follow it on every frame (#698).
    // An edge let go of: drawn where it was left until the project has it.
    if state.edge_released.is_some_and(|(k, from, to, _)| {
        k == key && (clip.start - from).abs() < 1e-9 && (clip.start + clip.length - to).abs() < 1e-9
    }) {
        state.edge_released = None;
        state.stretch_released = None;
    }
    let released = state.edge_released.filter(|(k, ..)| *k == key).map(|(_, from, to, _)| (from, to));
    // Another selected clip's edge dragged: this one's same edge moves as far (#956); or it was
    // just trimmed with them and the project does not have it yet.
    let others_edge = state
        .gesture
        .edge()
        .copied()
        .filter(|d| d.key != key && state.selected.len() > 1 && state.is_selected(d.key) && state.is_selected(key))
        .map(|d| edge_by(clip, d.grab, grid.place(d.raw, edge_keys(ui).0, false) - d.from, &grid))
        .map(|extent| off_the_selection(extent, clip, lane, &state.selected))
        .or(settled.filter(|s| !s.moved).map(|s| (s.from, s.to)));
    // The clip's tempo dragged in the clip panel: it is drawn at that tempo on every frame
    // (below), and its gain, edges and fade handles go with it, not with the tempo last sent.
    let tempo_extent = ui
        .data(|d| d.get_temp::<crate::arrangement::TempoPreview>(crate::arrangement::tempo_preview_key()))
        .filter(|p| p.clip == clip.id && clip.length > 0.0)
        .and_then(|p| p.factor(clip.audio_view.as_ref()?))
        .map(|f| (clip.start, clip.start + clip.length * f));
    let released = released.or(others_edge).or(tempo_extent);
    // Copying leaves the clip where it is: its handles stay on it; moving takes them along.
    let copy_drag = state.gesture.clip().copied().is_some_and(|d| d.copy || copy_key);
    let base = if copy_drag { clip.start } else { at };
    let (live_start, live_length) = match state.gesture.edge().copied().filter(|d| d.key == key) {
        Some(edge) => {
            let stretching = edge_keys(ui).1 && state.stretch_alt && clip.audio;
            let mut extent = edge_extent(clip, edge, &grid, edge_keys(ui).0, stretching);
            // One of several selected clips: it stops at the next of them, as the command does.
            if !stretching && state.selected.len() > 1 && state.is_selected(key) {
                extent = off_the_selection(extent, clip, lane, &state.selected);
            }
            let (from, to) = extent;
            (from, to - from)
        }
        None => released.map_or((base, clip.length), |(from, to)| (from, to - from)),
    };
    // What the clip shows: the project's values, or those of a drag in progress, so the
    // waveform follows the gain and the fades while they are dragged.
    let fade_grid = (!free).then_some(grid);
    let mut shown = state.shown(key, clip, fade_grid);

    // An audio clip big enough shows its gain, which a vertical drag changes.
    let mut gain_paint = None;
    if let Some(view) = &clip.audio_view
        && state.gesture.clip().copied().is_none_or(|d| !mine(&d))
    {
        let rect = clip_rect(space, live_start, live_length, x_of);
        let field = Rect::from_min_size(
            Pos2::new(rect.right() - GAIN_FIELD_INSET - GAIN_FIELD.x, rect.top() + 3.0),
            GAIN_FIELD,
        );
        if rect.width() >= 80.0 && rect.height() >= 30.0 && field.intersects(row.clip) {
            let label = format!("Gain of {name} on {}", lane.name);
            state.value_areas.push(field.intersect(row.clip));
            let response = widgets::value_area(
                ui,
                field.intersect(row.clip),
                Id::unique(("clip-gain", clip.id.0)),
                &label,
                widgets::format_db(shown.gain_db),
            );
            let mut preview = match state.gesture.gain().copied() {
                Some((k, v)) if k == key => Some(v),
                _ => None,
            };
            let mut committed = None;
            let drag = widgets::drag_value(ui, &response, &mut preview, view.gain_db, 0.1, 1.0, CLIP_GAIN_RANGE, 0.0);
            let mine = |g: &Gesture| matches!(g, Gesture::Gain((k, _)) if *k == key);
            match state.gesture.value_frame(&response, drag, || Gesture::Gain((key, view.gain_db)), mine) {
                Drag::Moving(v) => {
                    if let Some(drag) = state.gesture.gain_mut() {
                        drag.1 = v;
                    }
                }
                Drag::Done(v) | Drag::Set(v) => {
                    committed = Some(v);
                    let db = commands::db_param(v, CLIP_GAIN_RANGE.0);
                    actions.push(Action::new("clip.setGain", json!({ "clip": clip.id.0, "db": db })));
                }
                Drag::None => {}
            }
            shown.gain_db = match state.gesture.gain().copied() {
                Some((k, v)) if k == key => v,
                _ => committed.unwrap_or(view.gain_db),
            };
            gain_paint = Some((field, shown.gain_db, widgets::hover(ui, &response)));
        }
    }

    // A clip's edges: the left or right edge dragged moves it (on the grid; Alt: free), the
    // content staying where it plays; with Ctrl and Alt an audio clip's audio stretches to the new length
    // instead (`clip.trim`, `clip.stretch`; `docs/spec/arrangement-editing.md` › Clip edges).
    // An audio clip keeps its top corners for the fade handles.
    let edge_rect = clip_rect(space, live_start, live_length, x_of);
    if state.gesture.clip().copied().is_none_or(|d| !mine(&d))
        && edge_rect.width() >= 12.0
        && tool == ArrangementTool::Select
    {
        const ZONE: f32 = 5.0;
        let top = edge_rect.top() + if clip.audio { FADE_HANDLE + 2.0 } else { 2.0 };
        let (free, stretch_held) = edge_keys(ui);
        for grab in [EdgeGrab::Left, EdgeGrab::Right] {
            let hit = match grab {
                EdgeGrab::Left => Rect::from_min_max(
                    Pos2::new(edge_rect.left(), top),
                    Pos2::new(edge_rect.left() + ZONE, edge_rect.bottom()),
                ),
                EdgeGrab::Right => Rect::from_min_max(
                    Pos2::new(edge_rect.right() - ZONE, top),
                    Pos2::new(edge_rect.right(), edge_rect.bottom()),
                ),
            }
            .intersect(row.clip);
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let id = Id::unique(("clip-edge", clip.id.0, grab as u8));
            let response = ui.interact(hit, id, Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            // An audio clip's edge says what Shift does to it, as the pointer rests on it: the drag
            // stretches the audio to the new length instead of trimming it (#1185).
            let response = if clip.audio && state.stretch_alt && state.gesture.edge().is_none() {
                response.on_hover_text("Drag to trim the clip. Shift-drag stretches its audio with the edge")
            } else {
                response
            };
            let what = match grab {
                EdgeGrab::Left => "Left edge",
                EdgeGrab::Right => "Right edge",
            };
            let label = format!("{what} of {name} on {}", lane.name);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &label));
            let mine_edge = |d: &EdgeDrag| d.key == key && d.grab == grab;
            if response.drag_started_by(egui::PointerButton::Primary) {
                let raw = if grab == EdgeGrab::Left { clip.start } else { clip.start + clip.length };
                // Where the button went down, not where the drag was recognised: summing the
                // frames' movement left out the few points before that, and the edge trailed
                // the pointer by them for the whole drag.
                let origin =
                    ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos()).map_or(0.0, |p| p.x);
                state.gesture.begin(Gesture::Edge(EdgeDrag { key, grab, raw, from: raw, origin }));
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(pointer) = response.interact_pointer_pos()
                && let Some(drag) = state.gesture.edge_mut().filter(|d| mine_edge(d))
            {
                drag.raw = drag.from + f64::from((pointer.x - drag.origin) / state.beat_width);
            }
            if response.drag_stopped_by(egui::PointerButton::Primary)
                && let Some(drag) = state.gesture.end_edge(|d| mine_edge(d))
            {
                let stretch = stretch_held && state.stretch_alt && clip.audio;
                let (from, to) = edge_extent(clip, drag, &grid, free, stretch);
                let beat = if grab == EdgeGrab::Left { from } else { to };
                let mut params = json!({ "clip": clip.id.0 });
                params[if grab == EdgeGrab::Left { "start" } else { "end" }] = json!(beat);
                if (clip.audio && state.stack_audio) || (!clip.audio && state.stack_midi) {
                    params["stack"] = json!(true);
                }
                let old = if grab == EdgeGrab::Left { clip.start } else { clip.start + clip.length };
                // Between two parts of a comp the edge is their cut: both move (#989).
                let end = clip.start + clip.length;
                let cut = clip.take.and(match grab {
                    EdgeGrab::Right => lane
                        .clips
                        .iter()
                        .any(|c| c.take.is_some() && c.id != clip.id && (c.start - end).abs() < 1e-6)
                        .then_some(clip.id),
                    EdgeGrab::Left => lane
                        .clips
                        .iter()
                        .find(|c| c.take.is_some() && c.id != clip.id && (c.start + c.length - clip.start).abs() < 1e-6)
                        .map(|c| c.id),
                });
                if (beat - old).abs() > 1e-9
                    && let Some(before) = cut.filter(|_| !stretch)
                {
                    actions.push(Action::new("take.moveCut", json!({ "clip": before.0, "to": beat })));
                    state.edge_released = Some((key, from, to, 30));
                } else if (beat - old).abs() > 1e-9 {
                    if !stretch && state.selected.len() > 1 && state.is_selected(key) {
                        // Every selected clip's same edge moves as far, in one step (#956).
                        let clips: Vec<Value> = state.selected.iter().map(|(_, id)| json!({ "clip": id.0 })).collect();
                        let edge = if grab == EdgeGrab::Left { "start" } else { "end" };
                        let mut many = json!({ "clips": clips, "edge": edge, "by": beat - old });
                        if params.get("stack").is_some() {
                            many["stack"] = json!(true);
                        }
                        actions.push(Action::new("clip.trimMany", many));
                        let until = ui.ctx().cumulative_pass_nr() + 30;
                        for &(track, id) in &state.selected {
                            if let Some(c) = timeline
                                .lanes
                                .iter()
                                .find(|l| l.track == track)
                                .and_then(|l| l.clips.iter().find(|c| c.id == id))
                            {
                                let (from, to) = match timeline.lanes.iter().find(|l| l.track == track) {
                                    Some(l) => {
                                        off_the_selection(edge_by(c, grab, beat - old, &grid), c, l, &state.selected)
                                    }
                                    None => edge_by(c, grab, beat - old, &grid),
                                };
                                state.settling.push(Settling { key: (track, id), from, to, moved: false, until });
                            }
                        }
                    } else {
                        actions.push(Action::new(if stretch { "clip.stretch" } else { "clip.trim" }, params));
                    }
                    state.edge_released = Some((key, from, to, 30));
                    state.stretch_released = stretch.then_some(grab);
                }
            }
        }
    }

    // Fade handles at the top corners of an audio clip, while it is hovered or selected: a
    // horizontal drag sets the fade (its end on the grid, free with Alt), a double-click
    // removes it, a right-click chooses its shape.
    let mut handles = Vec::new();
    let mut curves = Vec::new();
    let rect = clip_rect(space, live_start, live_length, x_of);
    // Where the fades and their handles are measured from: the clip's true ends.
    let faded = fade_space(rect, clip_ends(live_start, live_length, x_of));
    let selected = state.is_selected(key);
    // A clip picked by a click in its body (the insert marker set there) looks as one not
    // picked, as the play start is what the click chose; picked whole, it is lit.
    let lit = selected && state.picked_whole;
    // How the clip is drawn: with a selection color (Settings › Appearance › Selection color),
    // every selected clip takes it, however it was picked; with Clip's own color, only one picked
    // whole is lit.
    let drawn_selected =
        if crate::kit::selection::look().mode == crate::kit::selection::SelectionColor::Own { lit } else { selected };
    let fading = state.gesture.fade().copied().is_some_and(|d| d.key == key)
        || state.gesture.fade_curve().copied().is_some_and(|d| d.key == key);
    let pointer_in = widgets::pointer_over(ui, visible).is_some();
    let fits = rect.width() >= 3.0 * FADE_HANDLE && rect.height() >= 2.0 * FADE_HANDLE;
    // A handle's shape menu keeps the handles: the menu opens under the pointer, which then is
    // over the menu and not the clip, and a handle gone takes its menu with it.
    let menu_open = [FadeEdge::In, FadeEdge::Out]
        .into_iter()
        .any(|edge| egui::Popup::is_id_open(ui.ctx(), fade_handle_id(clip.id, edge).with("popup")));
    if clip.audio
        && fits
        && state.gesture.clip().copied().is_none_or(|d| !mine(&d))
        && (pointer_in || selected || fading || menu_open)
    {
        let grid = fade_grid;
        for edge in [FadeEdge::In, FadeEdge::Out] {
            // The crossfade over the cut has the handles there.
            if crossfades_at(timeline, clip.id, edge) {
                continue;
            }
            let (current, now, other) = match edge {
                FadeEdge::In => (clip.fade_in, shown.fade_in, shown.fade_out),
                FadeEdge::Out => (clip.fade_out, shown.fade_out, shown.fade_in),
            };
            let handle = fade_handle(faded, edge, now as f32 * state.beat_width);
            let hit = handle.expand((FADE_HANDLE_HIT - FADE_HANDLE) / 2.0).intersect(row.clip);
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let which = if edge == FadeEdge::In { "Fade-in" } else { "Fade-out" };
            let label = format!("{which} of {name} on {}", lane.name);
            let id = fade_handle_id(clip.id, edge);
            let response =
                ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, &label);
                info.value = Some(now);
                info
            });
            let mine_fade = |d: &FadeDrag| d.key == key && d.edge == edge;
            let mut done = None;
            if response.double_clicked() {
                state.gesture.end_fade(|d| mine_fade(d));
                done = Some(0.0);
            } else {
                if response.drag_started_by(egui::PointerButton::Primary) {
                    state.gesture.begin(Gesture::Fade(FadeDrag { key, edge, raw: current, from: current }));
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(drag) = state.gesture.fade_mut().filter(|d| mine_fade(d))
                {
                    let dx = f64::from(response.drag_delta().x / state.beat_width);
                    drag.raw += if edge == FadeEdge::In { dx } else { -dx };
                }
                if response.drag_stopped_by(egui::PointerButton::Primary)
                    && let Some(drag) = state.gesture.end_fade(|d| mine_fade(d))
                {
                    done = Some(fade_length(drag.raw, edge, clip, other, grid));
                }
            }
            let length = match (done, state.gesture.fade().copied()) {
                (Some(v), _) => v,
                (None, Some(d)) if mine_fade(&d) => fade_length(d.raw, edge, clip, other, grid),
                _ => now,
            };
            if let Some(v) = done
                && (v - current).abs() > 1e-9
            {
                let param = if edge == FadeEdge::In { "in" } else { "out" };
                // One of several selected clips: every selected clip's fade moves by as much,
                // each from its own (#715); a double-click still clears only this one.
                if state.is_selected(key) && state.selected.len() > 1 && response.drag_stopped() {
                    let audio = |(track, id): &(TrackId, ClipId)| {
                        timeline
                            .lanes
                            .iter()
                            .find(|l| l.track == *track)
                            .is_some_and(|l| l.clips.iter().any(|c| c.id == *id && c.audio))
                    };
                    let clips: Vec<Value> =
                        state.selected.iter().filter(|k| audio(k)).map(|(_, id)| json!({ "clip": id.0 })).collect();
                    let beats = ((v - current) * 1e6).round() / 1e6;
                    actions
                        .push(Action::new("clip.shiftFades", json!({ "clips": clips, "edge": param, "beats": beats })));
                } else {
                    let mut params = json!({ "clip": clip.id.0 });
                    params[param] = json!((v * 1e6).round() / 1e6);
                    actions.push(Action::new("clip.setFades", params));
                }
            }
            match edge {
                FadeEdge::In => shown.fade_in = length,
                FadeEdge::Out => shown.fade_out = length,
            }
            // A right-click chooses the fade's shape.
            let shape = shown.curve(edge).shape;
            response.context_menu(|ui| {
                for choice in FadeShape::ALL {
                    if crate::kit::menu::item(ui, shape_label(choice), choice == shape).clicked() {
                        let param = if edge == FadeEdge::In { "inShape" } else { "outShape" };
                        let mut params = json!({ "clip": clip.id.0 });
                        params[param] = json!(choice.name());
                        actions.push(Action::new("clip.setFades", params));
                        ui.close();
                    }
                }
                crate::kit::menu::separator(ui);
                // Back to no fade, its shape and curve the defaults.
                if crate::kit::menu::entry(ui, "Reset fade", None, true).clicked() {
                    let (length, shape, bend) = if edge == FadeEdge::In {
                        ("in", "inShape", "inCurve")
                    } else {
                        ("out", "outShape", "outCurve")
                    };
                    let mut params = json!({ "clip": clip.id.0 });
                    params[length] = json!(0.0);
                    params[shape] = json!(FadeShape::default().name());
                    params[bend] = json!(0.0);
                    actions.push(Action::new("clip.setFades", params));
                    ui.close();
                }
            });
            handles.push((edge, widgets::hover(ui, &response)));

            // The curve handle, half-way along a fade wide enough: a vertical drag bends the
            // curve, a double-click sets it back to 0.
            let fade_width = length as f32 * state.beat_width;
            if fade_width < CURVE_HANDLE_MIN_FADE || state.gesture.fade().copied().is_some_and(|d| mine_fade(&d)) {
                continue;
            }
            let current_curve = shown.curve(edge);
            let center = curve_handle(faded, edge, fade_width, current_curve);
            let hit = Rect::from_center_size(center, Vec2::splat(FADE_HANDLE_HIT)).intersect(row.clip);
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let label = format!("{which} curve of {name} on {}", lane.name);
            let id = Id::unique(("clip-fade-curve", clip.id.0, edge == FadeEdge::In));
            let response =
                ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, &label);
                info.value = Some(current_curve.curve);
                info
            });
            let mine_curve = |d: &CurveDrag| d.key == key && d.edge == edge;
            let mut done = None;
            if response.double_clicked() {
                state.gesture.end_fade_curve(|d| mine_curve(d));
                done = Some(0.0);
            } else {
                if response.drag_started_by(egui::PointerButton::Primary) {
                    // Where the button went down, not where the drag was recognised: the handle
                    // keeps its place under the pointer.
                    let pressed = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
                    let grab = pressed.map_or(0.0, |p| p.y - center.y);
                    state.gesture.begin(Gesture::FadeCurve(CurveDrag { key, edge, curve: current_curve.curve, grab }));
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(pointer) = response.interact_pointer_pos()
                    && let Some(drag) = state.gesture.fade_curve_mut().filter(|d| mine_curve(d))
                {
                    drag.curve = curve_at(rect, current_curve.shape, pointer.y - drag.grab);
                }
                if response.drag_stopped_by(egui::PointerButton::Primary)
                    && let Some(drag) = state.gesture.end_fade_curve(|d| mine_curve(d))
                {
                    done = Some(drag.curve);
                }
            }
            let stored = match edge {
                FadeEdge::In => clip.fade_in_curve.curve,
                FadeEdge::Out => clip.fade_out_curve.curve,
            };
            if let Some(v) = done {
                let v = (v * 1000.0).round() / 1000.0;
                if state.is_selected(key) && state.selected.len() > 1 && !response.double_clicked() {
                    // One of several selected clips: every selected audio clip's fade on this
                    // edge takes the curve, in one step, as their lengths do (#715).
                    let audio = |(track, id): &(TrackId, ClipId)| {
                        timeline
                            .lanes
                            .iter()
                            .find(|l| l.track == *track)
                            .is_some_and(|l| l.clips.iter().any(|c| c.id == *id && c.audio))
                    };
                    let clips: Vec<Value> =
                        state.selected.iter().filter(|k| audio(k)).map(|(_, id)| json!({ "clip": id.0 })).collect();
                    let param = if edge == FadeEdge::In { "in" } else { "out" };
                    actions.push(Action::new("clip.shiftFades", json!({ "clips": clips, "edge": param, "curve": v })));
                } else if (v - stored).abs() > 1e-9 {
                    let param = if edge == FadeEdge::In { "inCurve" } else { "outCurve" };
                    let mut params = json!({ "clip": clip.id.0 });
                    params[param] = json!(v);
                    actions.push(Action::new("clip.setFades", params));
                }
                match edge {
                    FadeEdge::In => shown.fade_in_curve.curve = v,
                    FadeEdge::Out => shown.fade_out_curve.curve = v,
                }
            }
            curves.push((edge, widgets::hover(ui, &response)));
        }
    }

    // At a cut the crossfade is drawn over it: the part plays on at full level up to there, so it
    // draws no fade of its own.
    if crossfades_at(timeline, clip.id, FadeEdge::In) {
        shown.fade_in = 0.0;
    }
    if crossfades_at(timeline, clip.id, FadeEdge::Out) {
        shown.fade_out = 0.0;
    }
    // Where the fade-in handle takes the pointer: the Edit gain envelope button gives it way.
    let fade_in_hit = (!crossfades_at(timeline, clip.id, FadeEdge::In)).then(|| {
        fade_handle(faded, FadeEdge::In, shown.fade_in as f32 * state.beat_width)
            .expand((FADE_HANDLE_HIT - FADE_HANDLE) / 2.0)
    });

    // Copying (Ctrl held): the clip stays where it is drawn, and its copy shows where it lands.
    let copying = state.gesture.clip().copied().is_some_and(|d| d.copy || copy_key) && (at - clip.start).abs() > 1e-9;
    let paint_at = |start: f64| {
        paint_clip(
            &painter.with_clip_rect(row.clip),
            clip_rect(space, start, clip.length, x_of),
            clip_ends(start, clip.length, x_of),
            lane,
            clip,
            shown,
            start,
            x_of,
            state.beat_width,
            timeline,
            drawn_selected,
            &state.clip_look_on(lane.track),
        );
    };
    let mut envelope_place = None;
    // The envelope's ink: what reads on the clip's color, as its name does.
    let envelope_ink = ink_on(motion::mix(super::panel_surface(), rgb(clip.color), 0.82));
    let result = match state.gesture.clip().copied() {
        Some(drag) if mine(&drag) && drag.target != lane.track => {
            if drag.copy || copy_key {
                paint_at(clip.start);
            }
            Some((lane, clip, drag_place(drag.start, drag.origin, grid, free)))
        }
        _ if copying => {
            paint_at(clip.start);
            paint_at(at);
            None
        }
        _ => {
            // Where the drag puts it (the dragged clip and the rest of its selection alike).
            let start = at;
            // An edge being dragged: the clip is drawn at the length it has so far, its content
            // where it plays.
            let free = edge_keys(ui).0;
            let extent = match state.gesture.edge().copied().filter(|d| d.key == key) {
                Some(edge) => {
                    let stretching = edge_keys(ui).1 && state.stretch_alt && clip.audio;
                    Some(edge_extent(clip, edge, &grid, free, stretching))
                }
                None => {
                    state.edge_released.filter(|(k, ..)| *k == key).map(|(_, from, to, _)| (from, to)).or(others_edge)
                }
            };
            // The clip's tempo dragged in the clip panel: drawn at it on every frame, stretched
            // from its start, between the few times a second the tempo is sent.
            let tempo_factor = ui
                .data(|d| d.get_temp::<crate::arrangement::TempoPreview>(crate::arrangement::tempo_preview_key()))
                .filter(|p| p.clip == clip.id && extent.is_none() && clip.length > 0.0)
                .and_then(|p| p.factor(clip.audio_view.as_ref()?));
            let extent = extent.or(tempo_factor.map(|f| (start, start + clip.length * f)));
            let (rect, clip_area) = match extent {
                Some((from, to)) => {
                    let rect = clip_rect(space, from, to - from, x_of);
                    (rect, row.clip.intersect(rect))
                }
                None => (clip_rect(space, start, clip.length, x_of), row.clip),
            };
            let ends = match extent {
                Some((from, to)) => clip_ends(from, to - from, x_of),
                None => clip_ends(start, clip.length, x_of),
            };
            // The envelope goes with the waveform: counted from the clip's own start, over the
            // span drawn now.
            envelope_place = Some(crate::arrangement::envelope::Place {
                rect: wave_area(rect),
                origin: x_of(start),
                time: timeline.playback_time(clip, start),
                beat_width: state.beat_width,
                ink: envelope_ink,
                site: "arrangement",
            });
            // An audio clip's edge dragged with Ctrl and Alt stretches its audio: drawn stretched
            // as it goes, about the edge that stays, not only once it is let go.
            // Let go of, it stays drawn stretched until the project has the new length.
            let dragged = state
                .gesture
                .edge()
                .copied()
                .filter(|d| d.key == key && clip.audio && state.stretch_alt && edge_keys(ui).1 && clip.length > 0.0)
                .map(|d| d.grab);
            let released_stretch = state
                .stretch_released
                .filter(|_| state.gesture.edge().is_none() && clip.audio && clip.length > 0.0)
                .filter(|_| state.edge_released.is_some_and(|(k, ..)| k == key));
            let stretching = dragged.or(released_stretch).or(tempo_factor.map(|_| EdgeGrab::Right)).zip(extent);
            match stretching {
                Some((grab, (from, to))) => {
                    let factor = (to - from) / clip.length;
                    let anchor = if grab == EdgeGrab::Left { clip.start + clip.length } else { clip.start };
                    let stretched = move |beat: f64| x_of(anchor + (beat - anchor) * factor);
                    envelope_place = Some(crate::arrangement::envelope::Place {
                        rect: wave_area(rect),
                        origin: stretched(start),
                        time: timeline.playback_time(clip, start),
                        beat_width: state.beat_width * factor as f32,
                        ink: envelope_ink,
                        site: "arrangement",
                    });
                    paint_clip(
                        &painter.with_clip_rect(clip_area),
                        rect,
                        ends,
                        lane,
                        clip,
                        shown,
                        // The clip's own start: `stretched` already carries it to the new edge.
                        start,
                        &stretched,
                        state.beat_width * factor as f32,
                        timeline,
                        drawn_selected,
                        &state.clip_look_on(lane.track),
                    );
                }
                None => paint_clip(
                    &painter.with_clip_rect(clip_area),
                    rect,
                    ends,
                    lane,
                    clip,
                    shown,
                    start,
                    x_of,
                    state.beat_width,
                    timeline,
                    drawn_selected,
                    &state.clip_look_on(lane.track),
                ),
            }
            None
        }
    };
    // With Clip's own color, a clip picked by a click in its body is not lit (the play start is
    // what the click chose), but outlined, so the clip the editor and the keys work on is plain to
    // see. With a selection color it is filled with it like any selected clip (above).
    if selected && !drawn_selected && state.gesture.clip().is_none() {
        let edge = Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height()));
        let body = motion::mix(super::panel_surface(), rgb(clip.color), 0.82);
        painter.with_clip_rect(row.clip).rect_filled(edge, 0.0, motion::mix(body, ink_on(body), 0.5));
        let id = clip_element_id(clip);
        // A comparison lookup, taken out of the tree again: the clip's body is drawn under the
        // same key without `[selected]`, and a second element there would leave its selected
        // style as the body's painted one (held for a transition) in the next frame.
        let outline = clip_element(&id, lane, clip, timeline, true).probe();
        painter.with_clip_rect(row.clip).rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, outline.border()),
            StrokeKind::Inside,
        );
    }
    // The gain envelope over the waveform and under the gain field: its line while Show gain
    // envelope is on, its grid and points while it is edited; the Edit gain envelope button left
    // of the name, and Free move under it while editing.
    // Not while it is carried onto another lane, where it is drawn with its envelope (unless a
    // copy is carried and the clip stays here).
    let carried_away = result.is_some() && !(copy_key || state.gesture.clip().copied().is_some_and(|d| d.copy));
    if let Some(view) = clip.audio_view.as_ref().filter(|_| !carried_away) {
        let envelope_painter = painter.with_clip_rect(row.clip);
        let edit = envelope_edited && state.gesture.clip().is_none() && state.gesture.edge().is_none();
        let place = envelope_place.unwrap_or_else(|| crate::arrangement::envelope::Place {
            rect: wave_area(rect),
            origin: rect.left(),
            time: timeline.playback_time(clip, clip.start),
            beat_width: state.beat_width,
            ink: envelope_ink,
            site: "arrangement",
        });
        // The envelope's own grid (1/16 until another is picked in the clip's menu), not the
        // Arrangement's.
        let step = crate::arrangement::envelope::grid_beats(ui.ctx(), grid.bar_beats);
        let snap = |elapsed: f64| {
            if step > 0.0 { ((clip.start + elapsed) / step).round() * step - clip.start } else { elapsed }
        };
        crate::arrangement::envelope::show(ui, &envelope_painter, place, clip.id, name, view, edit, &snap, actions);
        if let Some(bar) = clip_name_bar(rect)
            && rect.width() >= ENVELOPE_BUTTON_LEAST
        {
            let left = rect.left().max(row.clip.left()) + 4.0;
            let size = crate::arrangement::envelope::BUTTON;
            let button = Rect::from_min_size(Pos2::new(left, bar.center().y - size / 2.0), Vec2::splat(size));
            // The button takes the pointer only off the fade-in handle, which lies over its left
            // edge while the fade is short: a right-click there opens the fade's menu (#1527).
            let hit = fade_in_hit.map_or(button, |handle| beside(button, handle));
            if crate::arrangement::envelope::edit_button(
                ui,
                &envelope_painter,
                button,
                hit,
                clip.id,
                name,
                envelope_edited,
            ) {
                crate::arrangement::envelope::toggle_editing(ui.ctx(), clip.id);
            }
            if envelope_edited && rect.height() >= bar.height() + size + 6.0 {
                let free = crate::arrangement::envelope::free_move(ui.ctx());
                let under = Rect::from_min_size(Pos2::new(left, bar.bottom() + 3.0), Vec2::splat(size));
                if crate::arrangement::envelope::free_button(ui, &envelope_painter, under, clip.id, free) {
                    crate::arrangement::envelope::set_free_move(ui.ctx(), !free);
                }
            }
        }
    }
    // The gain sits on top of the clip.
    if let Some((field, db, hover)) = gain_paint {
        let gain_painter = painter.with_clip_rect(row.clip);
        // `clip-gain`: its background, border, radius and text.
        let el = crate::kit::element::CLIP_GAIN.enter();
        let (rest, hot) = crate::kit::element::CLIP_GAIN.builder().hover_ends(hover);
        let fill = motion::mix(rest.background(), hot.background(), hover);
        el.paint_with(&gain_painter, field, crate::kit::element::Native { radius: 0.0, fill });
        let text = format!("{} dB", widgets::format_db(db));
        let font =
            theme::mono_font(el.style().filter(|c| c.authored.font_size).map_or(theme::TEXT_TINY, |c| c.font_size));
        widgets::text_in(
            &gain_painter,
            field.shrink2(Vec2::new(3.0, 0.0)),
            Align2::RIGHT_CENTER,
            &text,
            font,
            el.color(),
        );
    }
    // The handles sit on top of everything on the clip, where the fades now end.
    let handle_painter = painter.with_clip_rect(row.clip);
    if suhina_plugins::trace::on() && !handles.is_empty() {
        // Which clip each drawn handle belongs to and where, for a handle seen without its clip.
        suhina_plugins::trace::state(
            &format!("fade handles of clip-{}", clip.id.0),
            format!(
                "on {} row {}/{} at beat {:.3} for {:.3}, selected {selected}, pointer in {pointer_in}",
                lane.name, clip.row, clip.rows, clip.start, clip.length
            ),
        );
    }
    for (edge, hover) in handles {
        let length = if edge == FadeEdge::In { shown.fade_in } else { shown.fade_out };
        paint_fade_handle(&handle_painter, fade_handle(faded, edge, length as f32 * state.beat_width), hover);
    }
    for (edge, hover) in curves {
        let length = if edge == FadeEdge::In { shown.fade_in } else { shown.fade_out };
        let center = curve_handle(faded, edge, length as f32 * state.beat_width, shown.curve(edge));
        let (rest, hot) = crate::kit::element::CLIP_FADE_HANDLE.attribute("kind", "curve").hover_ends(hover);
        let fill = motion::mix(rest.background(), hot.background(), hover);
        handle_painter.circle(center, CURVE_HANDLE / 2.0, fill, theme::hairline(super::window_surface()));
    }
    result
}

/// Draws a fade handle. `clip-fade-handle` gives its fill (`background-color`), border and radius,
/// or the `clip.fade-handle` artwork does.
fn paint_fade_handle(painter: &egui::Painter, handle: Rect, hover: f32) {
    let el = crate::kit::element::CLIP_FADE_HANDLE.enter();
    let (rest, hot) = crate::kit::element::CLIP_FADE_HANDLE.builder().hover_ends(hover);
    let fill = motion::mix(rest.background(), hot.background(), hover);
    let state = if hover > 0.5 { crate::kit::skin::State::Hover } else { crate::kit::skin::State::Normal };
    if crate::kit::skin::paint_as(&el, painter, handle, "clip.fade-handle", state, fill) {
        return;
    }
    let authored = el.style();
    if authored.as_ref().is_some_and(|c| c.authored.background || c.authored.border) {
        el.paint_with(painter, handle, crate::kit::element::Native { radius: 0.0, fill });
    } else {
        painter.rect_filled(handle, 0.0, fill);
        painter.rect_stroke(handle, 0.0, theme::hairline(super::window_surface()), StrokeKind::Outside);
    }
}

/// The square of a fade handle: at the clip's top corner with no fade, at the fade's end along
/// the top edge with one, `fade` points from the clip's edge; always inside the clip.
pub(super) fn fade_handle(clip: Rect, edge: FadeEdge, fade: f32) -> Rect {
    let fade = if fade.is_finite() { fade.max(0.0) } else { 0.0 };
    let left = match edge {
        FadeEdge::In => (clip.left() + fade).min(clip.right() - FADE_HANDLE),
        FadeEdge::Out => (clip.right() - fade - FADE_HANDLE).max(clip.left()),
    };
    Rect::from_min_size(Pos2::new(left.round(), clip.top()), Vec2::splat(FADE_HANDLE))
}

pub(super) fn view_rect(painter: &egui::Painter) -> Rect {
    painter.clip_rect()
}

/// Draws the notes an ARA plug-in found in an audio clip drawn at beat `start`: bars from each
/// note's start to its end, its pitch between the clip's lowest and highest (a row spare at each
/// side), more opaque the louder. Times come in seconds from the clip's start and go to beats
/// through the tempo map; only the notes in view, and in the clip, are drawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_ara_notes(
    painter: &egui::Painter,
    rect: Rect,
    marks: Rect,
    notes: &suhina_session::ClipNotes,
    tempo: &suhina_engine::model::TempoMap,
    start: f64,
    length: f64,
    x_of: &dyn Fn(f64) -> f32,
    beat_width: f32,
    ink: Color32,
) {
    let view = painter.clip_rect().intersect(rect);
    if !view.is_positive() {
        return;
    }
    let at = tempo.time_at(start);
    let beat_at_x = |x: f32| start + f64::from((x - x_of(start)) / beat_width);
    let (first, last) = (tempo.time_at(beat_at_x(view.left())) - at, tempo.time_at(beat_at_x(view.right())) - at);
    let end = tempo.time_at(start + length) - at;
    let rows = f32::from(notes.high - notes.low) + 3.0;
    let height = (marks.height() / rows).clamp(2.0, 6.0);
    let painter = painter.with_clip_rect(view);
    for note in notes.notes.iter().filter(|n| n.start + n.length >= first.max(0.0) && n.start <= last.min(end)) {
        let from = x_of(tempo.beat_at(at + note.start.max(0.0)));
        let to = x_of(tempo.beat_at(at + (note.start + note.length).min(end))).max(from + 1.0);
        let row = f32::from(note.pitch - notes.low) + 1.0;
        let y = marks.bottom() - (row + 0.5) / rows * marks.height();
        let bar = Rect::from_min_max(Pos2::new(from, y - height / 2.0), Pos2::new(to, y + height / 2.0));
        painter.rect_filled(bar, 1.0, ink.gamma_multiply(0.45 + 0.55 * note.volume));
    }
}

/// `color` more saturated and a little brighter, for a selected track.
pub(super) fn saturated(color: Color32) -> Color32 {
    let mut hsva = egui::ecolor::Hsva::from(color);
    hsva.s = (hsva.s * 1.3).min(1.0);
    hsva.v = (hsva.v * 1.12).min(1.0);
    hsva.into()
}

/// The row a clip is in for a Shift-click's rectangle: its lane's place in the view, then its own
/// row in the lane's stack (overlapping clips each on a row of their own), so a rectangle between
/// two clips of a stack's lower row takes that row only, and one across lanes takes the rows
/// between them as they are drawn.
pub(crate) fn spot_row(lane: usize, stacked: usize) -> usize {
    lane.saturating_mul(STACK_ROWS).saturating_add(stacked.min(STACK_ROWS - 1))
}

/// More rows than a lane's stack has.
const STACK_ROWS: usize = 1024;

/// A clip as a Shift-click's rectangle finds it: its key, its row ([`spot_row`]), and its span
/// in beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ClipSpot {
    pub(super) key: (TrackId, ClipId),
    pub(super) row: usize,
    pub(super) start: f64,
    pub(super) end: f64,
}

/// The id an Arrangement clip's `clip` element is entered with: its identity in the style tree,
/// so its transitions follow it however the clips around it change.
pub(super) fn clip_element_id(clip: &ClipBox) -> String {
    format!("clip-{}", clip.id.0)
}

/// The `clip` element of an Arrangement clip, with its id, its `[color]` and its states:
/// `[selected]`, `[muted]`, `[playing]` while the play position is inside it, `[recording]` while a
/// take records over it. Everything drawn of one clip (its body, the outline of a clip picked by a
/// click in its body) is looked up from this one description, so a rule for its color or one of
/// its states reaches each part.
pub(super) fn clip_element<'a>(
    id: &'a str,
    lane: &Lane,
    clip: &ClipBox,
    timeline: &Timeline,
    selected: bool,
) -> crate::kit::element::Builder<'a> {
    let kind = clip_kind(lane, clip, timeline, selected);
    crate::kit::element::CLIP
        .id(id)
        .color(kind.color)
        .attr(crate::kit::element::Selected, kind.selected)
        .attr(crate::kit::element::Muted, kind.muted)
        .attr(crate::kit::element::Playing, kind.playing)
        .attr(crate::kit::element::Recording, kind.recording)
}

/// What the `clip` element of an Arrangement clip is styled by ([`clip_element`]).
pub(super) fn clip_kind(lane: &Lane, clip: &ClipBox, timeline: &Timeline, selected: bool) -> super::state::ClipKind {
    let off = drawn_muted(lane.mute, clip.enabled);
    let end = clip.start + clip.length;
    let playing = timeline.running && !off && (clip.start..end).contains(&timeline.beat);
    let recording = timeline
        .recording_spans
        .iter()
        .any(|(track, from, to)| *track == lane.track && *from < end && *to > clip.start);
    super::state::ClipKind { color: rgb(clip.color), selected, muted: off, playing, recording, audio: clip.audio }
}

/// The looks of the parts of a clip of `kind`, inside its entered `clip` element: read for the
/// first clip of its kind this frame and kept in `look`, so the parts add no elements to the
/// style tree for each clip.
fn clip_parts(look: &super::state::ClipLook, track: TrackId, kind: super::state::ClipKind) -> super::state::ClipParts {
    let key = (track, look.in_lane, kind);
    if let Some(parts) = look.parts.borrow().get(&key) {
        return parts.clone();
    }
    use crate::kit::element::{CLIP_FADE, CLIP_NAME, CLIP_NOTES, CLIP_WAVEFORM};
    let parts = super::state::ClipParts {
        name: CLIP_NAME.probe(),
        content: if kind.audio { CLIP_WAVEFORM.probe() } else { CLIP_NOTES.probe() },
        fade: CLIP_FADE.probe(),
    };
    look.parts.borrow_mut().insert(key, parts.clone());
    parts
}

/// Draws a clip's body, color strip, name and the marks of its notes (only those in view).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_clip(
    painter: &egui::Painter,
    rect: Rect,
    ends: egui::Rangef,
    lane: &Lane,
    clip: &ClipBox,
    shown: Shown,
    start: f64,
    x_of: &dyn Fn(f64) -> f32,
    beat_width: f32,
    timeline: &Timeline,
    selected: bool,
    look: &super::state::ClipLook,
) {
    let _work_trace = crate::kit::frame_trace::WorkSpan::new("arrangement clip");
    let off = drawn_muted(lane.mute, clip.enabled);
    let id = clip_element_id(clip);
    let view = painter.clip_rect();
    if !rect.intersects(view) {
        return;
    }
    let own = clip_element(&id, lane, clip, timeline, selected).enter();
    let parts = clip_parts(look, lane.track, clip_kind(lane, clip, timeline, selected));
    // The sheet's opacity fades the whole clip, its waveform, notes and name too.
    let faded;
    let painter = match own.style().map(|style| style.opacity).filter(|o| *o < 1.0) {
        Some(opacity) => {
            let mut fade = painter.clone();
            fade.multiply_opacity(opacity.clamp(0.0, 1.0));
            faded = fade;
            &faded
        }
        None => painter,
    };
    // Everything the clip draws stays inside it: at any zoom its name and marks never spill onto
    // the lane or the clip beside it (#1198).
    let inside = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let painter = &inside;
    // Keep the clip color legible against the quiet grid. Selection changes brightness,
    // never hue; the reserved title area leaves notes and waveforms unobstructed.
    // A muted clip is the sheet's `clip[muted]` gray, not a dimmer shade of its color (#1393):
    // its own color stays only down its leading edge, and on a muted track in its name bar.
    let strength = if clip.audio { look.audio_color_strength } else { 82 };
    let surface = super::panel_surface();
    // A muted clip's gray is the computed `arrangement clip[muted]` background: the base sheet's
    // rule reads `--clip-mutedBackground`, so a theme that sets only the variable reaches it, and
    // a theme's own rule for the clip still wins.
    // A selected clip that plays has its body filled with the one selection color every selected
    // clip and header shares (Settings › Appearance › Selection color), while its name bar keeps
    // the clip's own color, as when it is not selected, and so does its leading edge. With Clip's
    // own color it keeps its color, a little brighter.
    let selection_fill = if selected && !off { crate::kit::selection::fill(&own) } else { None };
    let fallback = selection_fill.unwrap_or_else(|| clip_body(surface, rgb(clip.color), strength, off, selected));
    let body = if off { own.computed_background_or(fallback) } else { own.background_or(fallback) };
    let bar_fill = match selection_fill {
        Some(_) => {
            let own_body = clip_body(surface, rgb(clip.color), strength, false, false);
            name_bar_fill(own_body, surface, rgb(clip.color), strength, false, false)
        }
        None => name_bar_fill(body, surface, rgb(clip.color), strength, lane.mute && clip.enabled, selected),
    };
    let radius = own.radius_or(2.0);
    // A clip is content, not a background: it blends with the lane under it, so its alpha never
    // reaches the window and the desktop never shows through it.
    painter.rect_filled(rect, radius, body);
    own.paint_background(painter, rect, radius);
    let bar = clip_name_bar(rect);
    // The name bar as the sheet's `clip-name` styles it: its fill, and the ink of the name and
    // the mute mark on that fill.
    let name_look = bar.map(|bar| {
        let look = name_bar_look(&parts.name, bar_fill);
        // The bar keeps the clip's rounded top corners and reaches both its edges: inset, the
        // body showed in a strip at the right, lighter while selected (#1487 B11). The leading
        // edge is drawn over its left end.
        let top = radius.min(bar.height()).clamp(0.0, 255.0) as u8;
        painter.rect_filled(bar, egui::CornerRadius { nw: top, ne: top, sw: 0, se: 0 }, look.fill);
        look
    });
    if bar.is_none() {
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)), 0.0, body);
    }
    // The stretch of the body under the time selection, in the selection color, as a selected
    // clip's body is, its name bar kept (Settings › Appearance › Selection color; with Clip's own
    // color the time selection is lit over the clips instead).
    let time_fill = if off { None } else { look.time_lit.and_then(|_| crate::kit::selection::fill(&own)) };
    let time_lit = look.time_lit.zip(time_fill).and_then(|((from, to), fill)| {
        let x = egui::Rangef::new(x_of(from), x_of(to)).intersection(rect.x_range());
        let top = bar.map_or(rect.top(), |bar| bar.bottom());
        (x.span() > 0.0).then(|| (Rect::from_x_y_ranges(x, egui::Rangef::new(top, rect.bottom())), fill))
    });
    if let Some((lit, fill)) = time_lit {
        painter.rect_filled(lit, 0.0, fill);
    }
    crate::kit::liquid::paint(painter, rect.shrink(1.0), &own, body, crate::kit::liquid::Surface::Clip);
    let ink = ink_on(body);
    let edge_width = if selected { 4.0 } else { 3.0 };
    // A muted clip keeps its color down its leading edge, so it is still known by it.
    let line_ink = motion::mix(body, ink, 0.5);
    let edge_ink = if off || selection_fill.is_some() { rgb(clip.color) } else { line_ink };
    if let Some(bar) = bar {
        // A quiet divider ties the title to the stronger leading edge without framing the preview.
        painter.hline(
            (rect.left() + edge_width)..=rect.right(),
            bar.bottom() - 0.5,
            theme::hairline(motion::mix(body, line_ink, 0.4)),
        );
    }
    // The leading edge follows the clip's rounded left corners.
    let left = radius.clamp(0.0, 255.0) as u8;
    painter.rect_filled(
        // Inset from rounder corners, so it never stands outside them.
        Rect::from_min_size(rect.min, Vec2::new(edge_width, rect.height()))
            .shrink2(Vec2::new(0.0, (radius - edge_width).max(0.0).min(rect.height() / 2.0 - 1.0).max(0.0))),
        egui::CornerRadius { nw: left, sw: left, ne: 0, se: 0 },
        edge_ink,
    );
    // A looping clip's passes are marked by the notches and lines at their starts (below), not by
    // shades: the body is one color all along.
    // The grid shows through the body, under the waveform, the bars stronger: at 3.5 % and 7 % of
    // the clip's ink it was lost on a full clip, and placing an envelope point or an edit by eye
    // against the lanes' grid was guesswork.
    let lines = &look.grid;
    if !lines.is_empty() {
        let below = bar.map_or(rect.top() + 2.0, |bar| bar.bottom());
        let span = egui::Rangef::new(below, rect.bottom());
        let (beat_ink, bar_ink) = (motion::mix(body, ink, 0.1), motion::mix(body, ink, 0.2));
        let lit_x = time_lit.map(|(lit, _)| lit.x_range());
        for &(x, on_bar) in lines.iter().filter(|(x, _)| *x > rect.left() + 1.0 && *x < rect.right() - 1.0) {
            // Under a time selection the line is drawn for the selection color's fill.
            if lit_x.is_some_and(|lit| lit.contains(x)) {
                continue;
            }
            painter.vline(x, span, theme::hairline(if on_bar { bar_ink } else { beat_ink }));
        }
        if let Some((lit, fill)) = time_lit {
            super::grid_over(painter, Rect::from_x_y_ranges(lit.x_range(), span), lines, fill);
        }
    }
    // Notes an ARA plug-in found in an audio clip go over its waveform, which dims a little under
    // them so both read (ADR 0033, #720): dimmed to 40 % it read as an empty clip on a light body.
    let ara_notes = timeline.ara_notes.get(&clip.id).filter(|_| clip.audio).zip(timeline.tempo.as_ref());
    let appearance = look.waveform_appearance;
    // Theme: the sheet's `clip-waveform` and `clip-notes` colors, else Dark.
    let content_ink = if appearance.mode == crate::settings::view_settings::WaveformColor::Theme {
        parts.content.color_or(appearance.ink(ink))
    } else {
        appearance.ink(ink)
    };
    // Notes the theme or the clip's color chose that are lost on the body (an imported clip's own
    // color can be as dark as its notes) take the body's readable ink instead; a color the user
    // chose in Settings (Light, Dark, Custom) is kept as chosen.
    use crate::settings::view_settings::WaveformColor;
    let chosen = matches!(appearance.mode, WaveformColor::Light | WaveformColor::Dark | WaveformColor::Custom);
    let content_ink = if !clip.audio && !chosen && theme::text_contrast(content_ink, body) < 3.0 {
        theme::text_on(body)
    } else {
        content_ink
    };
    // On the selection color, which may be light or dark whatever the theme is, they take an ink
    // that reads on it where theirs does not.
    let content_ink =
        if selection_fill.is_some() { crate::kit::selection::readable(content_ink, body) } else { content_ink };
    let content_ink = match time_lit {
        Some((_, fill)) => crate::kit::selection::readable(content_ink, fill),
        None => content_ink,
    };
    // A muted clip's notes and waveform step back, so the gray reads first.
    let content_ink = if off { motion::mix(body, content_ink, 0.6) } else { content_ink };
    let wave_ink = if ara_notes.is_some() { motion::mix(body, content_ink, 0.75) } else { content_ink };
    let dim = |_: Color32| wave_ink;
    let color = ink;
    let text_color = name_look.as_ref().map_or_else(|| ink_on(body), |look| look.ink);
    // The name's place, for a rename in place (Ctrl+R).
    let strip = Rect::from_min_max(
        Pos2::new(rect.left().max(view.left()), rect.top()),
        Pos2::new(rect.right().min(view.right()), rect.top() + 18.0),
    );
    let pass = painter.ctx().cumulative_pass_nr();
    painter.ctx().data_mut(|d| {
        // The name bar's color, as it is drawn above (a hair lighter or darker than the body).
        let fill = name_look.as_ref().map_or(body, |look| look.fill);
        let size = own.font_size_or(theme::TEXT);
        let spot = crate::app::NameSpot { rect: strip, pass, fill, text: text_color, size };
        d.insert_temp(Id::unique((crate::app::NAME_RECT_CLIP, u64::from(clip.id.0))), spot);
    });
    // The name stays in view while the clip's start is scrolled off to the left; an audio clip's
    // starts after its Edit gain envelope button, which only a clip with a name bar has.
    let button = if bar.is_some() && clip.audio_view.is_some() && rect.width() >= ENVELOPE_BUTTON_LEAST {
        crate::arrangement::envelope::BUTTON + 4.0
    } else {
        0.0
    };
    let name_left = rect.left().max(view.left()) + 7.0 + button;
    // A clip turned off itself has the mute mark before its name: with it, it is never taken for
    // a clip whose color is gray, and a clip on a muted track (which has none) is told from one
    // muted on its own. A clip too low for a name bar has it too, before the name its body shows
    // (below).
    let mark = if clip.enabled { None } else { mute_mark_center(rect, bar, name_left) };
    if let (Some(bar), Some(look)) = (bar, name_look.as_ref()) {
        if let Some(center) = mark {
            paint_mute_mark(painter, center, text_color);
        }
        let left = after_mute_mark(name_left, mark);
        let name_rect =
            Rect::from_min_max(Pos2::new(left, rect.top() + 3.0), Pos2::new(rect.right() - 5.0, bar.bottom() - 3.0));
        let font = theme::ui_font(look.font_size);
        // The name in its bar is where a rename in place types on it (Ctrl+R), over the strip noted
        // above: the field lies on the name, and the name is left out while it is typed on.
        let name_key = Id::unique((crate::app::NAME_RECT_CLIP, u64::from(clip.id.0)));
        if !crate::app::renaming(painter.ctx(), name_key) {
            widgets::text_in(painter, name_rect, Align2::LEFT_CENTER, &clip.name, font, text_color);
        }
        let pass = painter.ctx().cumulative_pass_nr();
        let spot =
            crate::app::NameSpot { rect: name_rect, pass, fill: look.fill, text: text_color, size: look.font_size };
        crate::app::note_name_spot(painter.ctx(), name_key, spot, true);
    }
    let marks = wave_area(rect);
    let has_name = bar.is_some();
    // On a lane too low for a name bar the strip under the name is too thin for a waveform or
    // notes to read, so the clip shows its name there instead. On a taller lane, notes give way
    // only when their pitch rows crowd, the name staying in its bar. One or the other, never the
    // name over faint notes.
    let low = !has_name;
    let mut content_hidden = low;
    let time = timeline.playback_time(clip, start);
    if low {
        // The name only, drawn below.
    } else if let Some(view) = clip.audio_view.as_ref().filter(|_| marks.height() >= 4.0)
        && let Some(peaks) = timeline.waveforms.get(&view.file)
    {
        // One column per point in view: the stretch of the file it shows, scaled by the clip's
        // gain and its fades, drawn as `docs/spec/waveforms.md` says, inside the clip.
        let gain = if shown.gain_db.is_finite() { 10f32.powf(shown.gain_db as f32 / 20.0) } else { 0.0 };
        // The waveform zoom: drawn larger, heard the same.
        let zoom = look.waveform_zoom;
        let gain = gain * zoom;
        let from = rect.left().max(view_rect(painter).left()).floor();
        let to = rect.right().min(view_rect(painter).right()).ceil();
        let per_point = 1.0 / f64::from(beat_width);
        let count = (to - from).max(0.0) as usize;
        // The file stays where it plays in the song while an edge is dragged: `start` is the
        // clip's start, which the left edge (`rect`) has moved away from, so a trim only takes
        // away what it covers. The fades go by the edges: the clip's true ones (`ends`), not the
        // drawn body's, which zoomed far in is cut within its reach of the view, so a fade wider
        // than the reach would start again where the body was cut.
        let anchor = x_of(start);
        // Through the gain envelope as well, a point being dragged where it is now, so the
        // waveform shows what is heard while it is edited.
        let envelope = crate::arrangement::envelope::points_now(painter.ctx(), clip.id, &view.envelope);
        let mapping = crate::arrangement::envelope::Mapping::of(view);
        // Adjacent columns share a file boundary. Map it only once, even on a tempo ramp.
        let mut a = view.seconds(time.playback_beats(f64::from(from - anchor) * per_point));
        let columns: Vec<waveform::Column> = (0..count)
            .map(|i| {
                let x = from + i as f32;
                let beats = f64::from(x - anchor) * per_point;
                let mut gain = gain * column_fade(x, ends, per_point, &shown);
                if !envelope.is_empty() {
                    let middle = time.playback_beats(beats + per_point / 2.0);
                    gain *= crate::arrangement::envelope::gain_at(&envelope, &mapping, middle);
                }
                let b = view.seconds(time.playback_beats(beats + per_point));
                let column = waveform::Column { x: x + 0.5, from: a.min(b), to: a.max(b), gain };
                a = b;
                column
            })
            .collect();
        let shape = waveform::geometry(peaks, marks, &columns, waveform::scale(painter.ctx()));
        waveform::paint(
            &painter.with_clip_rect(marks.intersect(painter.clip_rect())),
            &shape,
            waveform::Colors::from(dim(color)),
        );
    } else if clip.audio {
        painter.hline(marks.x_range(), marks.center().y.round() + 0.5, theme::hairline(dim(color)));
    } else if !clip.notes.is_empty() && marks.height() >= 4.0 {
        // Marks extend past the committed edge so a resize can reveal them before release.
        let span_end = f64::from((rect.right() - x_of(start)) / beat_width);
        // A row per pitch the clip uses, lowest at the bottom: the keys between them would only
        // squeeze the rows, and the few pitches of a drum part each get a row that reads.
        // Unplayed source notes outside a non-looping clip must not crowd its visible rows.
        let keys =
            used_keys(clip.notes.iter().filter(|n| clip.loop_range.is_some() || n.start < span_end).map(|n| n.key));
        let rows = keys.len().max(1) as f32;
        // Only the notes in view are drawn; a long looped clip has thousands.
        let first = f64::from((view.left() - x_of(start)) / beat_width) - 1.0;
        let last = f64::from((view.right() - x_of(start)) / beat_width) + 1.0;
        // Dark on the clip's color, as notes read on a vivid body; light ink read as a
        // highlight and vanished on the light colors.
        let in_view = |n: &&crate::arrangement::timeline::NoteMark| {
            n.start + n.length >= first && n.start <= last && n.start < span_end
        };
        // Notes give way only when their pitches crowd: more of them than the strip under the
        // name has room for rows. However far the view zooms out in time, a part's notes stay
        // drawn (merged into a band where they run together), so a clip never looks empty.
        content_hidden = pitch_rows_crowded(keys.len(), marks.height());
        let note_ink = content_ink;
        if !content_hidden {
            // Cut to the clip's edges as drawn: the passes before its start (a looping clip's,
            // there for a drag of its left edge) show only once that edge has gone back over them.
            let right = x_of(start + span_end);
            for note in clip.notes.iter().filter(in_view) {
                let x = x_of(start + note.start);
                let end = (x + (note.length as f32 * beat_width - 1.0).max(1.0)).min(right);
                let left = x.max(rect.left());
                if end <= left {
                    continue;
                }
                let row = keys.binary_search(&note.key).unwrap_or(0) as f32;
                let y = marks.bottom() - (row + 0.5) / rows * marks.height();
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(left, y - 1.0), Vec2::new(end - left, 2.0)),
                    0.0,
                    note_ink,
                );
            }
        }
    }
    // A clip with a name bar already shows its name; a low lane's clip shows it in the body.
    if content_hidden && !has_name {
        let name = if clip.name.is_empty() { lane.name.as_str() } else { clip.name.as_str() };
        let el = &parts.name;
        let size = el.font_size_or(theme::TEXT).min((rect.height() - 2.0).max(6.0));
        let ink = el.color_or(text_color);
        // A clip turned off has its mute mark first, the name after it, as in a name bar.
        if let Some(center) = mark {
            paint_mute_mark(painter, center, ink);
        }
        let left = after_mute_mark(name_left, mark);
        let name_rect = Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(rect.right() - 5.0, rect.bottom()));
        widgets::text_in(painter, name_rect, Align2::LEFT_CENTER, name, theme::ui_font(size), ink);
    }
    if let Some((notes, tempo)) = ara_notes
        && !low
        && marks.height() >= 4.0
    {
        paint_ara_notes(painter, rect, marks, notes, tempo, start, clip.length, x_of, beat_width, content_ink);
    }
    // An ARA plug-in loading or analysing the track's audio: said on the clip, which shows no
    // notes yet and cannot be edited in it until it is done.
    if clip.audio
        && let Some((name, progress)) = timeline.ara_activity.get(&lane.track)
        && marks.height() >= 4.0
    {
        paint_ara_activity(painter, marks, body, ink, name, *progress);
    }
    // The stretch selected in time in the piano roll, lit on the clip it edits, under its name
    // bar: where those beats of the content play from the clip's start.
    if let Some((from, to)) = editor_span_in(look.editor_span, clip) {
        let x = egui::Rangef::new(x_of(start + from), x_of(start + to)).intersection(rect.x_range());
        if x.span() > 0.0 {
            let top = bar.map_or(rect.top(), |bar| bar.bottom());
            let lit = Rect::from_x_y_ranges(x, egui::Rangef::new(top, rect.bottom()));
            let look = crate::kit::element::TIME_SELECTION.attribute("kind", "editor").look();
            painter.rect_filled(lit, 0.0, look.background_or(look.color().gamma_multiply(0.45)));
        }
    }
    // Loop boundaries share the leading edge's contrast, with a small top notch so they
    // remain distinct from the grid and playhead at every lane height.
    let rate = clip.audio_view.as_ref().map_or(1.0, |audio| audio.rate);
    let span = time.playback_beats(f64::from((rect.right() - x_of(start)) / beat_width)) * rate;
    let preview_seams = (span > clip.length + 1e-6)
        .then(|| crate::arrangement::timeline::loop_seams_for_span(clip.loop_range, clip.offset, span));
    // The left edge dragged back over earlier passes: their seams too, before the start.
    let before = -time.playback_beats(f64::from((rect.left() - x_of(start)) / beat_width)) * rate;
    let earlier = if before > 1e-6 {
        crate::arrangement::timeline::loop_seams_before(clip.loop_range, clip.offset, before)
    } else {
        Vec::new()
    };
    let seams: Vec<f64> =
        earlier.into_iter().chain(preview_seams.as_deref().unwrap_or(&clip.seams).iter().copied()).collect();
    for seam in seams {
        let beat = time.project_beats(seam / rate);
        let x = x_of(start + beat).round() + 0.5;
        if x < view.left() - 4.0 || x > view.right() + 4.0 || x <= rect.left() || x >= rect.right() {
            continue;
        }
        painter.vline(x, rect.y_range(), egui::Stroke::new(1.0, motion::mix(body, line_ink, 0.5)));
        // Dense passes should not turn the top edge into a sawtooth.
        let pass_width = clip.loop_range.map_or(0.0, |range| {
            let next = time.project_beats((seam + (range.end - range.start)) / rate);
            (next - beat) as f32 * beat_width
        });
        if pass_width < 64.0 {
            continue;
        }
        let notch = 2.5_f32.min(pass_width * 0.012).min(rect.height() * 0.1);
        // Only a shallow circular segment cuts into the clip; leave the grid above intact.
        painter.with_clip_rect(painter.clip_rect().intersect(rect)).circle_filled(
            Pos2::new(x, rect.top() - notch * 0.5),
            notch,
            super::window_surface(),
        );
    }
    // A fade is a line over the waveform, from the clip's bottom corner to where it ends at
    // the top, following its shape and curve.
    if clip.audio {
        let fade_stroke = theme::hairline(parts.fade.own_color_or(dim(Color32::TRANSPARENT)));
        // Measured from the clip's true ends: the drawn body is cut within reach of the view, and
        // a fade measured from its cut end showed in the middle of a clip zoomed far in.
        let within = view_rect(painter).x_range().intersection(rect.x_range());
        if shown.fade_in > 0.0 {
            let end = (ends.min + shown.fade_in as f32 * beat_width).min(ends.max);
            let line = fade_line_within(rect, FadeEdge::In, ends.min, end, shown.fade_in_curve, within);
            if line.len() > 1 {
                painter.line(line, fade_stroke);
            }
        }
        if shown.fade_out > 0.0 {
            let from = (ends.max - shown.fade_out as f32 * beat_width).max(ends.min);
            let line = fade_line_within(rect, FadeEdge::Out, from, ends.max, shown.fade_out_curve, within);
            if line.len() > 1 {
                painter.line(line, fade_stroke);
            }
        }
    }
    if lane.frozen.is_some() {
        painter.rect_filled(rect, 0.0, crate::kit::mixer_controls::frozen_veil("clip"));
    }
    if selected {
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, motion::mix(body, ink, 0.45)), StrokeKind::Inside);
    }
    if clip.take.is_some() {
        paint_take_marker(painter, rect, ink);
    }
    if clip.linked {
        paint_link_marker(painter, rect, ink);
    }
}

/// The piano roll's time selection on `clip`, in beats from the clip's start and within it:
/// the content's beats less where the clip starts playing them. `None` on any other clip.
pub(super) fn editor_span_in(span: Option<(ClipId, f64, f64)>, clip: &ClipBox) -> Option<(f64, f64)> {
    let (id, from, to) = span?;
    if id != clip.id || clip.audio || !from.is_finite() || !to.is_finite() {
        return None;
    }
    let (from, to) = ((from - clip.offset).max(0.0), (to - clip.offset).min(clip.length));
    (to > from).then_some((from, to))
}

/// The small mark in a clip's lower left corner that says it holds takes: three stacked lines, as
/// the track header's button for the take lanes has (#1078).
fn paint_take_marker(painter: &egui::Painter, rect: Rect, ink: Color32) {
    if rect.height() < 16.0 || rect.width() < 14.0 {
        return;
    }
    let left = rect.left() + 4.0;
    stacked_lines(painter, egui::Rangef::new(left, left + 7.0), rect.bottom() - 4.0, 3.0, Stroke::new(1.0, ink));
}

/// Three stacked lines across `x`, the lowest at `bottom` and `gap` apart: the take lanes' glyph.
/// The lowest is snapped to a pixel once and the gap is whole, so the lines are evenly spaced
/// wherever `bottom` falls (#1487 B14: each line rounded on its own gave gaps of 2 and 3).
pub(super) fn stacked_lines(painter: &egui::Painter, x: egui::Rangef, bottom: f32, gap: f32, stroke: Stroke) {
    let (bottom, gap) = (bottom.round() - 0.5, gap.round().max(2.0));
    for line in 0..3 {
        painter.hline(x, bottom - line as f32 * gap, stroke);
    }
}

/// The small mark in a clip's lower right corner that says it is a linked copy: two links of a
/// chain (#1414).
fn paint_link_marker(painter: &egui::Painter, rect: Rect, ink: Color32) {
    if rect.height() < 16.0 || rect.width() < 24.0 {
        return;
    }
    let center = Pos2::new(rect.right() - 10.0, rect.bottom() - 6.0);
    let stroke = Stroke::new(1.0, ink);
    for dx in [-2.5, 2.5] {
        let link = Rect::from_center_size(center + egui::vec2(dx, 0.0), egui::vec2(6.0, 4.0));
        painter.rect_stroke(link, 2.0, stroke, StrokeKind::Inside);
    }
}

/// The part of a clip a drag moves it from: its lower half, on a lane tall enough to have an
/// upper half for painting time; `None` when the whole clip moves it.
pub(super) fn clip_grab_area(rect: Rect) -> Option<Rect> {
    (rect.height() >= CLIP_BODY_LEAST).then(|| Rect::from_min_max(Pos2::new(rect.left(), rect.center().y), rect.max))
}

/// Narrowest clip, in points, that has the Edit gain envelope button by its name.
const ENVELOPE_BUTTON_LEAST: f32 = 48.0;

/// Points a pitch row needs for a clip's notes to be drawn. A note is 2 points high, so rows under
/// 2 overlap a little, and still read as the part's shape; only under a point do they merge.
const LEAST_PITCH_ROW: f32 = 1.0;

/// What of `button` is left to take the pointer beside `handle`, which wins where they overlap:
/// the part on the side of the button where most of it is, or all of it when they do not meet.
pub(super) fn beside(button: Rect, handle: Rect) -> Rect {
    if !button.intersects(handle) {
        return button;
    }
    let (left, right) = (handle.left() - button.left(), button.right() - handle.right());
    let mut hit = button;
    if right >= left {
        hit.min.x = handle.right().min(button.right());
    } else {
        hit.max.x = handle.left().max(button.left());
    }
    hit
}

/// The id of `clip`'s fade handle at `edge`; its shape menu's popup is `.with("popup")` of it.
fn fade_handle_id(clip: ClipId, edge: FadeEdge) -> Id {
    Id::unique(("clip-fade", clip.0, edge == FadeEdge::In))
}

/// The pitches a clip's notes use, lowest first, each once: a row each in the clip.
pub(super) fn used_keys(keys: impl Iterator<Item = u8>) -> Vec<u8> {
    let mut keys: Vec<u8> = keys.collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Whether `rows` pitch rows are too many for the `height` points the notes are drawn in.
pub(super) fn pitch_rows_crowded(rows: usize, height: f32) -> bool {
    rows > 0 && height / (rows as f32) < LEAST_PITCH_ROW
}

/// Where a clip's waveform (or notes) is drawn: under its name bar, a little in from its edges.
/// Its gain envelope's 0 dB runs across the middle of it.
pub(super) fn wave_area(rect: Rect) -> Rect {
    let bar = clip_name_bar(rect);
    Rect::from_min_max(
        Pos2::new(rect.left() + 3.0, bar.map_or(rect.top() + 4.0, |bar| bar.bottom() + 3.0)),
        Pos2::new(rect.right(), rect.bottom() - 3.0),
    )
}

/// The bar along a clip's top that carries its name, on a lane tall enough to have a body under
/// it (a title bar); the drag that moves the clip takes the whole upper half.
pub(super) fn clip_name_bar(rect: Rect) -> Option<Rect> {
    (rect.height() >= CLIP_BODY_LEAST).then(|| {
        // Leave the lower-half body gesture clear even on compact two-row lanes.
        let height = CLIP_NAME_BAR.min(rect.height() * 0.5 - 1.0);
        Rect::from_min_size(rect.min, Vec2::new(rect.width(), height))
    })
}

/// An ARA plug-in loading or analysing a clip's audio, over the clip's waveform: the body dimmed,
/// `"<plug-in> loading"` or `"<plug-in> analysing N %"` in the middle of what is in view, and a
/// thin bar along the bottom that fills with the analysis.
pub(super) fn paint_ara_activity(
    painter: &egui::Painter,
    marks: Rect,
    body: Color32,
    ink: Color32,
    name: &str,
    progress: Option<f32>,
) {
    let view = marks.intersect(painter.clip_rect());
    if !view.is_positive() {
        return;
    }
    painter.rect_filled(view, 0.0, body.gamma_multiply(0.55));
    let text = match progress {
        None => format!("{name} loading\u{2026}"),
        Some(p) => format!("{name} analysing {} %", (p * 100.0).round() as u32),
    };
    if view.width() >= 60.0 && view.height() >= 12.0 {
        widgets::text_in(painter, view, Align2::CENTER_CENTER, &text, theme::ui_font(theme::TEXT_SMALL), ink);
    }
    let track = Rect::from_min_max(Pos2::new(marks.left(), marks.bottom() - 2.0), marks.right_bottom());
    painter.rect_filled(track, 0.0, motion::mix(body, ink, 0.2));
    if let Some(p) = progress {
        let done = Rect::from_min_max(track.min, Pos2::new(track.left() + track.width() * p, track.bottom()));
        painter.rect_filled(done, 0.0, crate::kit::element::PROGRESS_FILL.look().background());
    }
}

/// Whether a clip is drawn muted: turned off itself, or on a muted track.
pub(super) fn drawn_muted(track_muted: bool, enabled: bool) -> bool {
    track_muted || !enabled
}

/// A clip's body where no sheet styles it. A muted clip (turned off, or on a muted track) is the
/// base sheet's `clip[muted]` gray whatever its color, so it never reads as a darker shade
/// of a clip that plays (#1393); its color stays in the project, down its leading edge, and in
/// its name bar on a muted track. Selection lifts the brightness either way and never changes
/// the hue.
pub(super) fn clip_body(surface: Color32, color: Color32, strength: u8, muted: bool, selected: bool) -> Color32 {
    if muted {
        return muted_clip_gray(selected);
    }
    let strength = if selected { strength.saturating_add(12).min(100) } else { strength };
    color_surface(surface, color, strength)
}

/// The background the base sheet gives `arrangement clip[muted]` (`[muted][selected]` while
/// selected), with Suhina Studio's colors, worked out once: the fallback where no sheet styles the
/// window, as the sample map's kind colors are.
pub(crate) fn muted_clip_gray(selected: bool) -> Color32 {
    static GRAYS: std::sync::OnceLock<[Color32; 2]> = std::sync::OnceLock::new();
    muted_gray(&GRAYS, "clip", selected)
}

/// The background the base sheet gives `arrangement <element>[muted]` (`[muted][selected]` while
/// `selected`), worked out once into `grays`.
pub(super) fn muted_gray(grays: &std::sync::OnceLock<[Color32; 2]>, element: &str, selected: bool) -> Color32 {
    let grays = grays.get_or_init(|| {
        let of = |attributes: &[(&str, &str)]| {
            crate::kit::native_css::base_background(Some("arrangement"), element, attributes).unwrap_or(Color32::GRAY)
        };
        [of(&[("muted", "")]), of(&[("muted", ""), ("selected", "")])]
    });
    grays[usize::from(selected)]
}

/// The color of a clip's name bar: a hair off its body, or, for a clip that plays on a muted
/// track, the clip's color as an unmuted clip's body has it, so the clips of a muted track keep
/// their color in their names while their bodies are gray.
pub(super) fn name_bar_fill(
    body: Color32,
    surface: Color32,
    color: Color32,
    strength: u8,
    on_muted_track: bool,
    selected: bool,
) -> Color32 {
    if on_muted_track {
        return clip_body(surface, color, strength, false, selected);
    }
    motion::mix(body, ink_on(body), 0.045)
}

/// A clip's name bar as the sheet's `clip-name` styles it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NameBarLook {
    /// The bar's fill: the sheet's background, else the clip's own bar color.
    pub fill: Color32,
    /// The name's and the mute mark's ink: the sheet's color, else the ink that reads on `fill`.
    pub ink: Color32,
    pub font_size: f32,
}

/// The name bar of a clip whose own bar color is `bar_fill`, as the sheet styles it. The ink is
/// worked out from the fill the bar is drawn in, so a theme's dark bar gets light ink even where
/// it gives the name no color of its own.
pub(super) fn name_bar_look(name: &crate::kit::element::Look, bar_fill: Color32) -> NameBarLook {
    let fill = name.background_or(bar_fill);
    NameBarLook { fill, ink: name.color_or(ink_on(fill)), font_size: name.font_size_or(theme::TEXT) }
}

/// The size of the mute mark, in points.
const MUTE_MARK: f32 = 9.0;

/// Where the mute mark of a clip turned off goes, its name starting at `left`: before the name,
/// in the middle of the name bar or, on a clip too low for one, of the body that shows the name.
/// `None` when the clip is too small to hold it.
pub(super) fn mute_mark_center(rect: Rect, bar: Option<Rect>, left: f32) -> Option<Pos2> {
    let x = left + MUTE_MARK / 2.0;
    match bar {
        Some(bar) => Some(Pos2::new(x, bar.center().y)),
        None => (rect.height() >= MUTE_MARK + 4.0 && rect.right() - left >= MUTE_MARK + 2.0)
            .then(|| Pos2::new(x, rect.center().y)),
    }
}

/// Where a clip's name starts when it would start at `left`: after the mute mark, when the clip
/// has one there, so the mark is never drawn over the name.
pub(super) fn after_mute_mark(left: f32, mark: Option<Pos2>) -> f32 {
    if mark.is_some() { left + MUTE_MARK + 4.0 } else { left }
}

/// The mark before the name of a clip turned off: a ring crossed by a slash, in the name's ink.
fn paint_mute_mark(painter: &egui::Painter, center: Pos2, ink: Color32) {
    let radius = MUTE_MARK / 2.0 - 0.5;
    let stroke = Stroke::new(1.25, ink);
    painter.circle_stroke(center, radius, stroke);
    let reach = radius * std::f32::consts::FRAC_1_SQRT_2;
    painter.line_segment([center + Vec2::new(-reach, reach), center + Vec2::new(reach, -reach)], stroke);
}

/// A color over a theme surface at `strength` per cent, keeping its hue.
pub(super) fn color_surface(background: Color32, source: Color32, strength: u8) -> Color32 {
    motion::mix(background, source, f32::from(strength.min(100)) / 100.0)
}

/// Text and marks that read on `background`: dark on a light color, light on a dark one.
pub(super) fn ink_on(background: Color32) -> Color32 {
    let [r, g, b, _] = background.to_array();
    let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
    if light > 150.0 { Color32::from_black_alpha(200) } else { Color32::from_white_alpha(225) }
}

/// Where a track's take lanes go: the timeline's and the headers' x ranges, the top of the
/// first, the lanes' visible area, and the beats in a bar for the grid.
pub(super) struct TakeLanes {
    pub(super) time: egui::Rangef,
    pub(super) headers: egui::Rangef,
    pub(super) top: f32,
    pub(super) visible: Rect,
    pub(super) bar_beats: f64,
}

/// What is picked or painted on take lanes, `time-selection[kind="take"]`: its `background-color`
/// over the lanes and its `color` for the outlines.
fn take_selection() -> crate::kit::element::Look {
    crate::kit::element::TIME_SELECTION.attribute("kind", "take").look()
}

/// Draws `lane`'s take lanes under it (`docs/spec/recording.md` › Take lanes): each take's
/// clips dimmed in the take's own color, as they do not play. A double-click on a take's clip puts
/// the whole clip on the track, a drag across a take the part dragged over (`take.comp`), a Ctrl
/// drag paints an area across the lanes or moves pieces, and a piece's lower corners move its
/// edges; the take's name has Delete take in its menu.
#[allow(clippy::too_many_arguments)]
pub(super) fn take_lanes(
    ui: &mut Ui,
    painter: &egui::Painter,
    at: &TakeLanes,
    lane: &Lane,
    timeline: &Timeline,
    state: &mut ArrangementViewState,
    x_of: &dyn Fn(f64) -> f32,
    actions: &mut Vec<Action>,
) {
    if state.takes_hidden.contains(&lane.track) {
        return;
    }
    let free = ui.input(|i| i.modifiers.alt);
    let grid = arrangement_grid(state.grid, state.beat_width, at.bar_beats);
    let (scroll_x, beat_width) = (state.scroll.x, state.beat_width);
    let beat_of = |x: f32| ruler_beat(f64::from((x - at.time.min + scroll_x) / beat_width), grid, free);
    let raw_beat = |x: f32| f64::from((x - at.time.min + scroll_x) / beat_width);
    let ctrl = ui.input(|i| i.modifiers.command);
    // What is picked or painted on take lanes, read once for every lane.
    let take_sel = take_selection();
    // The line under each take lane, `separator[kind="row"]`.
    let line = crate::kit::element::row_line();
    // Which part of a piece moves it, as for a clip (`docs/spec/arrangement-editing.md`): the name
    // bar, or the lower half; only the name bar when Ctrl selects time, so a drag can still comp;
    // the whole piece when it is too low for either.
    let (name_bar_moves, select_ctrl) = (state.name_bar_moves, state.time_select_ctrl);
    let moves_at = |rect: Rect, y: f32| {
        if select_ctrl {
            return clip_name_bar(rect).is_none_or(|bar| y < bar.bottom());
        }
        match clip_name_bar(rect).filter(|_| name_bar_moves) {
            Some(bar) => y < bar.bottom(),
            None => clip_grab_area(rect).is_none_or(|grab| y >= grab.top()),
        }
    };
    let mut rows: Vec<(usize, Rect)> = Vec::new();
    let mut y = at.top;
    for take in timeline.takes.iter().filter(|t| t.track == lane.track) {
        let take_row = state.take_row(lane.track, take.number);
        let row = Rect::from_x_y_ranges(at.time, egui::Rangef::new(y, y + take_row));
        rows.push((take.number, row));
        let whole_header = Rect::from_x_y_ranges(at.headers, row.y_range());
        // Set in from the track's header, so a lane reads as belonging to the track above.
        let header = whole_header.with_min_x((at.headers.min + TAKE_HEADER_INDENT).min(at.headers.max));
        y += take_row + 1.0;
        // The line under a take lane resizes that lane, as a track's does; a double-click puts it
        // back to a track's height (#1078).
        let edge = Rect::from_x_y_ranges(
            egui::Rangef::new(at.time.min.min(at.headers.min), at.time.max.max(at.headers.max)),
            egui::Rangef::new(row.bottom() - 2.0, row.bottom() + 3.0),
        )
        .intersect(at.visible);
        if edge.height() > 0.0 {
            let resize = ui
                .interact(edge, Id::unique(("take-lane-edge", lane.track.0, take.number)), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeVertical);
            resize.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("Height of {}", take.name))
            });
            if resize.double_clicked() {
                state.take_heights.remove(&(lane.track, take.number));
            } else if resize.dragged() {
                let height = (take_row + resize.drag_delta().y).clamp(MIN_LANE, MAX_LANE);
                state.take_heights.insert((lane.track, take.number), height);
            }
        }
        painter.hline(
            egui::Rangef::new(at.time.min.min(at.headers.min), at.time.max.max(at.headers.max)),
            row.bottom() + 0.5,
            theme::hairline(line),
        );
        if row.bottom() < at.visible.top() || row.top() > at.visible.bottom() {
            continue;
        }
        let color = take.color;
        let params = json!({
            "track": lane.track.0,
            "take": take.number,
            "color": crate::interaction::color_picker::hex(color),
        });
        // The header in the take's color, a darker shade of it, with a strip of the color itself
        // at its inner edge, as a track's header has (#989).
        let swatch = crate::interaction::color_picker::color32(color);
        let lane_key = (lane.track, take.number);
        let picked = state.take_lanes_picked.contains(&lane_key);
        // The take's header, `take-header` with the take's `[color]`, `[selected]` while picked.
        let take_header =
            crate::kit::element::TAKE_HEADER.color(swatch).attr(crate::kit::element::Selected, picked).enter();
        // Picked, it is filled with the one selection color a selected track's header has
        // (Settings › Appearance › Selection color, else the theme's); its color stays in its strip.
        let shade = match crate::kit::selection::fill(&take_header).filter(|_| picked) {
            Some(fill) => fill,
            None => take_header.background_or(motion::mix(super::window_surface(), swatch, 0.35)),
        };
        painter.rect_filled(whole_header, 0.0, super::window_surface());
        painter.rect_filled(header, 0.0, shade);
        let strip = Rect::from_min_size(header.min, Vec2::new(4.0, header.height()));
        painter.rect_filled(strip, 0.0, swatch);
        state.take_headers.push(header.intersect(at.visible));
        if picked {
            // `take-header[selected]`'s border color, else a shade of the take's own, as a
            // selected track's header has.
            let outline = take_header.border_or(motion::mix(take_header.border(), swatch, 0.5));
            painter.rect_stroke(header, 0.0, Stroke::new(1.0, outline), StrokeKind::Inside);
        }
        // The name's ink, and its buttons' where no rule of theirs sets one: the header's text
        // color, read while it is in scope.
        let ink = take_header.color_or(ink_on(shade));
        // The lane's clips and buttons are not inside the header.
        drop(take_header);
        let name = ui.interact(
            header.intersect(at.visible),
            Id::unique(("take-name", lane.track.0, take.number)),
            Sense::click(),
        );
        name.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, take.name.clone()));
        // The piece a right-click on the lane was over, which Recolor colors alone (#989).
        let piece = state.take_piece.filter(|(t, n, _)| *t == lane.track && *n == take.number).map(|(_, _, p)| p);
        let menu = |ui: &mut Ui, state: &mut ArrangementViewState, actions: &mut Vec<Action>, piece: Option<usize>| {
            take_menu(ui, lane.track, take, piece, &params, state, actions)
        };
        // A click picks the lane, for Delete: with Ctrl it adds it or takes it out, with Shift it
        // takes the lanes from the last one picked up to it.
        if name.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            state.take_lanes_picked.retain(|k| k.0 == lane.track);
            let order: Vec<usize> = timeline.takes.iter().filter(|t| t.track == lane.track).map(|t| t.number).collect();
            let place = |number: usize| order.iter().position(|n| *n == number);
            let from = state.take_lanes_picked.last().and_then(|k| place(k.1));
            if let (true, Some(from), Some(to)) = (shift, from, place(take.number)) {
                let range = order.get(from.min(to)..=from.max(to)).unwrap_or_default();
                state.take_lanes_picked = range.iter().map(|n| (lane.track, *n)).collect();
            } else if ctrl {
                if let Some(i) = state.take_lanes_picked.iter().position(|k| *k == lane_key) {
                    state.take_lanes_picked.remove(i);
                } else {
                    state.take_lanes_picked.push(lane_key);
                }
            } else {
                state.take_lanes_picked = vec![lane_key];
            }
            state.take_selected.clear();
            state.take_area = None;
            state.clear_selected_clip();
            state.time_selection = None;
        }
        name.context_menu(|ui| menu(ui, state, actions, None));
        // Its buttons, as a track's header has (#989): delete, solo, its color, and the up arrow
        // that puts the whole take on the track.
        let button = Vec2::splat(16.0);
        let row_y = header.center().y - button.y / 2.0;
        let place = |x: f32| Rect::from_min_size(Pos2::new(x, row_y), button);
        let delete = place(header.left() + 8.0);
        let solo = place(delete.right() + 3.0);
        let color_button = place(solo.right() + 3.0);
        let promote = place(header.right() - 4.0 - button.x);
        let small = theme::ui_font(theme::TEXT_SMALL);
        let soloed = state.take_solo == Some((lane.track, take.number));
        if header.height() >= button.y + 4.0 {
            let id = |what: &str| Id::unique(("take-button", what, lane.track.0, take.number));
            let clicked = |rect: Rect, what: &str, label: String| {
                widgets::button_area(ui, rect.intersect(at.visible), id(what), label).on_hover_text(what.to_string())
            };
            let r = clicked(delete, "Delete take", format!("Delete {}", take.name));
            let el = crate::kit::element::BUTTON.id("take-delete").response(&r).enter();
            let fill = el.background_or(motion::mix(shade, el.look_hovered(true).background(), widgets::hover(ui, &r)));
            widgets::button_surface(painter, delete, &el, &r, false, fill, 2.0);
            let delete_ink = el.color_or(ink);
            drop(el);
            // A cross drawn, not a glyph: the interface font has no multiplication cross.
            let c = delete.center();
            let cross = Stroke::new(1.2, delete_ink);
            painter.line_segment([c + Vec2::new(-3.5, -3.5), c + Vec2::new(3.5, 3.5)], cross);
            painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], cross);
            if r.clicked() {
                actions.push(Action::new("take.delete", json!({ "track": params["track"], "take": params["take"] })));
            }
            let r = clicked(solo, "Solo take", format!("Solo {}", take.name));
            let (el, plain) = crate::kit::element::BUTTON
                .id("take-solo")
                .response(&r)
                .enter_against_plain(crate::kit::element::Checked, soloed);
            let off = motion::mix(shade, el.look_hovered(true).background(), widgets::hover(ui, &r));
            let (fill, _) = widgets::toggle_inks(&el, plain.as_ref(), (el.accent(), off), (ink, ink));
            let (_, text) = widgets::toggle_inks(&el, plain.as_ref(), (fill, fill), (ink_on(fill), ink));
            widgets::toggle_face(painter, solo, &el, &r, fill, widgets::toggle_image(&el, plain.as_ref(), soloed));
            widgets::text_in(painter, solo, Align2::CENTER_CENTER, "S", small.clone(), text);
            drop(el);
            if r.clicked() {
                let number = if soloed { 0 } else { take.number };
                actions.push(Action::new("take.solo", json!({ "track": lane.track.0, "take": number })));
            }
            let r = clicked(color_button, "Recolor lane", format!("Color of {}", take.name));
            painter.rect_filled(color_button.shrink(3.0), 2.0, swatch);
            egui::Popup::menu(&r).show(|ui| {
                if let Some(picked) = crate::interaction::color_picker::swatch_row(ui, Some(color)) {
                    let hex = crate::interaction::color_picker::hex(picked.color);
                    actions.push(Action::new(
                        "take.setColor",
                        json!({ "track": lane.track.0, "take": take.number, "color": hex }),
                    ));
                    picked.close_menu(ui);
                }
            });
            let r = clicked(promote, "Put the whole take on the track", format!("Put {} on the track", take.name));
            let el = crate::kit::element::BUTTON.id("take-promote").response(&r).enter();
            let fill = el.background_or(motion::mix(shade, el.look_hovered(true).background(), widgets::hover(ui, &r)));
            widgets::button_surface(painter, promote, &el, &r, false, fill, 2.0);
            let promote_ink = el.color_or(ink);
            drop(el);
            widgets::text_in(painter, promote, Align2::CENTER_CENTER, "\u{2191}", small.clone(), promote_ink);
            if r.clicked() {
                actions.push(Action::new("take.promote", json!({ "track": lane.track.0, "take": take.number })));
            }
        }
        let name_left =
            if header.height() >= button.y + 4.0 { color_button.right() + 6.0 } else { header.left() + 10.0 };
        widgets::text_in(
            painter,
            Rect::from_min_max(Pos2::new(name_left, header.top()), Pos2::new(promote.left() - 4.0, header.bottom())),
            Align2::LEFT_CENTER,
            &take.name,
            small,
            ink,
        );
        // A picked lane is tinted as a selected track's lane is, `track-lane[selected]`'s
        // background, under its pieces.
        if picked {
            let lane_el = crate::kit::element::TRACK_LANE.attr(crate::kit::element::Selected, true).enter();
            if let Some(style) = lane_el.style()
                && style.background.a() > 0
            {
                painter.rect_filled(row.intersect(at.visible), 0.0, style.background);
            }
        }
        // Each piece in its color, a dark shade of it where the comp does not use it and lit where
        // it does (#989): a take keeps its hue either way.
        for clip in &take.clips {
            let lit = Lane { mute: false, color: clip.color, ..lane.clone() };
            let rect = clip_rect(row, clip.start, clip.length, x_of);
            let ends = clip_ends(clip.start, clip.length, x_of);
            paint_clip(
                painter,
                rect,
                ends,
                &lit,
                clip,
                Shown::of(clip),
                clip.start,
                x_of,
                beat_width,
                timeline,
                false,
                &state.clip_look(),
            );
            painter.rect_filled(rect.intersect(row), 0.0, super::window_surface().gamma_multiply(0.6));
            for &(start, end) in &take.used {
                let span = Rect::from_x_y_ranges(egui::Rangef::new(x_of(start), x_of(end)), row.y_range());
                let span = span.intersect(rect).intersect(painter.clip_rect());
                if span.width() > 0.5 {
                    let used = painter.with_clip_rect(span);
                    paint_clip(
                        &used,
                        rect,
                        ends,
                        &lit,
                        clip,
                        Shown::of(clip),
                        clip.start,
                        x_of,
                        beat_width,
                        timeline,
                        false,
                        &state.clip_look(),
                    );
                }
            }
        }
        let body = ui.interact(
            row.intersect(at.visible),
            Id::unique(("take-lane", lane.track.0, take.number)),
            Sense::click_and_drag(),
        );
        body.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Comp from {}", take.name)));
        if body.secondary_clicked()
            && let Some(pointer) = body.interact_pointer_pos()
        {
            let beat = f64::from((pointer.x - at.time.min + scroll_x) / beat_width);
            state.take_piece = take
                .clips
                .iter()
                .position(|c| (c.start..c.start + c.length).contains(&beat))
                .map(|p| (lane.track, take.number, p));
        }
        body.context_menu(|ui| menu(ui, state, actions, piece));
        // A take lane selects: the pointer is the text cursor, a drag picks the part to comp, and
        // the piece a double-click would take shows under the pointer (#953, #989). With Ctrl
        // held it is the ordinary pointer: a click picks a piece, a drag paints an area or moves
        // pieces (#1078).
        for &(_, _, piece) in state.take_selected.iter().filter(|(t, n, _)| *t == lane.track && *n == take.number) {
            if let Some(clip) = take.clips.get(piece) {
                let rect = clip_rect(row, clip.start, clip.length, x_of);
                painter.rect_stroke(rect, 0.0, Stroke::new(1.5, take_sel.color()), StrokeKind::Inside);
            }
        }
        // A click picks the piece under it, the only one picked, so Delete deletes it; Ctrl and a
        // click adds a piece or takes it out of what is picked (#989), and Shift and a click
        // picks every piece from the last one picked to it, as a clip's does: the lanes between
        // them by the time from the earlier start to the later end. A click between pieces lets
        // go of them all. Either way the take lanes have the selection: the clips and the time
        // selection let go, as a click on a clip lets go of the time selection.
        if body.clicked()
            && let Some(pointer) = body.interact_pointer_pos()
        {
            state.take_area = None;
            let shift = ui.input(|i| i.modifiers.shift);
            let beat = f64::from((pointer.x - at.time.min + scroll_x) / beat_width);
            let under = take.clips.iter().position(|c| (c.start..c.start + c.length).contains(&beat));
            let anchor = state.take_selected.last().copied().filter(|(t, ..)| *t == lane.track);
            match under.map(|piece| (lane.track, take.number, piece)) {
                Some(key) if shift && anchor.is_some() => {
                    let picked = anchor.map(|from| pieces_between(timeline, from, key)).unwrap_or_default();
                    state.take_selected = picked;
                    state.take_piece = Some(key);
                }
                Some(key) if ctrl => {
                    if let Some(i) = state.take_selected.iter().position(|k| *k == key) {
                        state.take_selected.remove(i);
                    } else {
                        state.take_selected.push(key);
                    }
                    state.take_piece = Some(key);
                }
                Some(key) => {
                    state.take_selected = vec![key];
                    state.take_piece = Some(key);
                }
                None if ctrl => {}
                None => state.take_selected.clear(),
            }
            state.take_lanes_picked.clear();
            state.clear_selected_clip();
            state.time_selection = None;
        }
        if !ctrl
            && state.gesture.take().is_none()
            && let Some(pointer) = body.hover_pos()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            let beat = f64::from((pointer.x - at.time.min + scroll_x) / beat_width);
            if let Some(clip) = take.clips.iter().find(|c| (c.start..c.start + c.length).contains(&beat)) {
                let rect = clip_rect(row, clip.start, clip.length, x_of);
                if moves_at(rect, pointer.y) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                painter.rect_stroke(rect, 0.0, Stroke::new(1.0, take_sel.color()), StrokeKind::Inside);
            }
        }
        // With Ctrl a drag only paints an area, wherever it starts (#1078).
        if ctrl && state.gesture.take_area().is_none() && body.hover_pos().is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if body.drag_started()
            && let Some(pointer) = ui.input(|i| i.pointer.press_origin()).or(body.interact_pointer_pos())
        {
            let beat = raw_beat(pointer.x);
            let under = take.clips.iter().enumerate().find(|(_, c)| (c.start..c.start + c.length).contains(&beat));
            if ctrl {
                if state.gesture.begin(Gesture::TakeArea((lane.track, take.number, beat_of(pointer.x)))) {
                    state.clear_take_selection();
                }
            } else if let Some((piece, clip)) = under
                && moves_at(clip_rect(row, clip.start, clip.length, x_of), pointer.y)
            {
                // The part of a piece that moves a clip moves the piece, or those picked with it,
                // on the grid (Alt for no grid), as a clip's does.
                let key = (lane.track, take.number, piece);
                let pieces = if state.take_selected.contains(&key) {
                    let mine = state.take_selected.iter().filter(|(t, ..)| *t == lane.track);
                    mine.map(|(_, n, p)| (*n, *p)).collect()
                } else {
                    vec![(take.number, piece)]
                };
                let pieces = TakeMove { take: take.number, track: lane.track, pieces, start: clip.start, grab: beat };
                if state.gesture.begin(Gesture::TakeMove(pieces)) {
                    state.take_area = None;
                }
            }
        }
        // A piece's lower corners move its edges, bringing back the recording around it; a click
        // and a drag elsewhere stay the lane's (#1078).
        for (index, clip) in take.clips.iter().enumerate() {
            let rect = clip_rect(row, clip.start, clip.length, x_of);
            let lower = egui::Rangef::new(row.center().y, row.bottom() - 2.0);
            // A narrow piece has only its right corner, the one that brings back what was cut.
            let edges: &[bool] = if rect.width() < 16.0 { &[true] } else { &[true, false] };
            for &end in edges {
                let mine =
                    |e: &TakeEdge| e.track == lane.track && e.take == take.number && e.piece == index && e.end == end;
                let held = state.gesture.take_edge().copied().filter(|e| mine(e));
                // The edge being dragged shows where it would stop.
                if let Some(edge) = held {
                    let (from, to) = if end { (clip.start, edge.at) } else { (edge.at, clip.start + clip.length) };
                    let shown = clip_rect(row, from, (to - from).max(0.0), x_of);
                    painter.rect_filled(shown, 0.0, take_sel.background_or(take_sel.color().gamma_multiply(0.25)));
                    painter.rect_stroke(shown, 0.0, Stroke::new(1.0, take_sel.color()), StrokeKind::Inside);
                }
                let span = if end {
                    egui::Rangef::new(rect.right() - 6.0, rect.right() + 2.0)
                } else {
                    egui::Rangef::new(rect.left() - 2.0, rect.left() + 6.0)
                };
                let corner = Rect::from_x_y_ranges(span, lower).intersect(at.visible);
                if corner.width() <= 0.0 || corner.height() <= 0.0 || (ctrl && held.is_none()) {
                    continue;
                }
                let side = if end { "End" } else { "Start" };
                let id = Id::unique(("take-piece-edge", lane.track.0, take.number, index, end));
                let grip = ui.interact(corner, id, Sense::drag());
                grip.widget_info(|| {
                    let label = format!("{side} of {} piece {}", take.name, index + 1);
                    egui::WidgetInfo::labeled(egui::Role::Slider, true, label)
                });
                let grip = grip.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if grip.drag_started() {
                    let at = if end { clip.start + clip.length } else { clip.start };
                    let edge = TakeEdge { track: lane.track, take: take.number, piece: index, end, at };
                    state.gesture.begin(Gesture::TakeEdge(edge));
                }
                if grip.dragged()
                    && let Some(pointer) = ui.ctx().pointer_latest_pos()
                    && let Some(edge) = state.gesture.take_edge_mut().filter(|e| mine(e))
                {
                    let before = index.checked_sub(1).and_then(|n| take.clips.get(n));
                    let after = take.clips.get(index + 1);
                    let (low, high) = if end {
                        let last =
                            clip.latest_end.unwrap_or(f64::INFINITY).min(after.map_or(f64::INFINITY, |c| c.start));
                        (clip.start + 1.0 / 64.0, last)
                    } else {
                        let first = clip.earliest_start.max(before.map_or(0.0, |c| c.start + c.length));
                        (first.min(clip.start), clip.start + clip.length - 1.0 / 64.0)
                    };
                    edge.at = beat_of(pointer.x).clamp(low, high.max(low));
                }
                if grip.drag_stopped()
                    && let Some(edge) = state.gesture.end_take_edge(|e| mine(e))
                {
                    let was = if end { clip.start + clip.length } else { clip.start };
                    if (edge.at - was).abs() > 1e-6 {
                        let mut trim = json!({ "track": lane.track.0, "take": take.number, "piece": index });
                        trim[if end { "end" } else { "start" }] = json!(edge.at);
                        actions.push(Action::new("take.trimPiece", trim));
                    }
                }
            }
        }
        // From where the button went down, not where the drag was recognised; a press that moves
        // pieces began its drag above, and this one is refused.
        if body.drag_started()
            && !ctrl
            && let Some(pointer) = ui.input(|i| i.pointer.press_origin()).or(body.interact_pointer_pos())
            && state.gesture.begin(Gesture::Take((lane.track, take.number, beat_of(pointer.x))))
        {
            state.clear_take_selection();
        }
        if let Some((_, _, from)) = state.gesture.take().copied().filter(|d| d.0 == lane.track && d.1 == take.number)
            && let Some(pointer) = ui.ctx().pointer_latest_pos()
        {
            let to = beat_of(pointer.x);
            let (start, end) = (from.min(to), from.max(to));
            let picked = Rect::from_min_max(Pos2::new(x_of(start), row.top()), Pos2::new(x_of(end), row.bottom()));
            painter.rect_filled(picked, 0.0, take_sel.background_or(take_sel.color().gamma_multiply(0.25)));
            painter.rect_stroke(picked, 0.0, Stroke::new(1.0, take_sel.color()), StrokeKind::Inside);
            if body.drag_stopped() {
                state.gesture.end_take(|_| true);
                if end - start > 1e-6 {
                    let mut comp = params.clone();
                    comp["start"] = json!(start);
                    comp["end"] = json!(end);
                    actions.push(Action::new("take.comp", comp));
                }
            }
        }
        // A double-click takes the whole piece under it; a single click takes nothing.
        if body.double_clicked()
            && !ctrl
            && let Some(pointer) = body.interact_pointer_pos()
        {
            let beat = f64::from((pointer.x - at.time.min + scroll_x) / beat_width);
            if let Some(clip) = take.clips.iter().find(|c| (c.start..c.start + c.length).contains(&beat)) {
                let mut comp = params.clone();
                comp["start"] = json!(clip.start);
                comp["end"] = json!(clip.start + clip.length);
                actions.push(Action::new("take.comp", comp));
            }
        }
    }
    let down = ui.input(|i| i.pointer.primary_down());
    let pointer = ui.ctx().pointer_latest_pos();
    // The area being painted: from the take the drag began on to the one under the pointer, and
    // from its first beat to the pointer's (on the grid, Alt for no grid).
    if let Some((_, from_take, from)) = state.gesture.take_area().copied().filter(|d| d.0 == lane.track)
        && let Some(pointer) = pointer
    {
        let first = rows.iter().position(|(n, _)| *n == from_take).unwrap_or(0);
        let last = rows.iter().position(|(_, r)| pointer.y <= r.bottom() + 1.0).unwrap_or(rows.len().saturating_sub(1));
        let covered = rows.get(first.min(last)..=first.max(last)).unwrap_or_default();
        let to = beat_of(pointer.x);
        let (start, end) = (from.min(to), from.max(to));
        paint_take_area(painter, covered, x_of(start), x_of(end), &take_sel);
        if !down {
            state.gesture.end_take_area(|_| true);
            if end - start > 1e-6 {
                let takes: Vec<usize> = covered.iter().map(|(n, _)| *n).collect();
                // Pieces wholly inside are picked too, so a Ctrl drag from one moves them.
                state.take_selected = timeline
                    .takes
                    .iter()
                    .filter(|t| t.track == lane.track && takes.contains(&t.number))
                    .flat_map(|t| t.clips.iter().enumerate().map(move |(p, c)| (t.number, p, c)))
                    .filter(|(_, _, c)| start <= c.start + 1e-6 && c.start + c.length <= end + 1e-6)
                    .map(|(n, p, _)| (lane.track, n, p))
                    .collect();
                state.take_area = Some(TakeArea { track: lane.track, takes, start, end });
                state.clear_selected_clip();
                state.time_selection = None;
            }
        }
    }
    // The area painted, lit on the lanes it covers.
    if let Some(area) = state.take_area.as_ref().filter(|a| a.track == lane.track) {
        let covered: Vec<(usize, Rect)> = rows.iter().filter(|(n, _)| area.takes.contains(n)).copied().collect();
        paint_take_area(painter, &covered, x_of(area.start), x_of(area.end), &take_sel);
    }
    // Pieces being moved, shown where they would land: on the grid, Alt for no grid, and as many
    // lanes up or down as the pointer is from the lane the drag began on.
    if let Some(drag) = state.gesture.take_move().cloned().filter(|d| d.track == lane.track)
        && let Some(pointer) = pointer
    {
        let piece = |&(number, index): &(usize, usize)| {
            let take = timeline.takes.iter().find(|t| t.track == lane.track && t.number == number)?;
            Some((number, take.clips.get(index)?))
        };
        let earliest = drag.pieces.iter().filter_map(piece).map(|(_, c)| c.start).fold(f64::INFINITY, f64::min);
        let target = ruler_beat(drag.start + raw_beat(pointer.x) - drag.grab, grid, free);
        let by = (target - drag.start).max(-earliest);
        let lane_of = |number: usize| rows.iter().position(|(n, _)| *n == number).map(|i| i as i64);
        let under =
            rows.iter().position(|(_, r)| pointer.y <= r.bottom() + 1.0).unwrap_or(rows.len().saturating_sub(1));
        let places: Vec<i64> = drag.pieces.iter().filter_map(|(n, _)| lane_of(*n)).collect();
        let (first, last) = (places.iter().copied().min().unwrap_or(0), places.iter().copied().max().unwrap_or(0));
        // They keep their places to each other, so they stop together at the first and last lane.
        let lanes_by = (under as i64 - lane_of(drag.take).unwrap_or(0)).min(rows.len() as i64 - 1 - last).max(-first);
        for (number, clip) in drag.pieces.iter().filter_map(piece) {
            let landing_row =
                lane_of(number).and_then(|at| usize::try_from(at + lanes_by).ok()).and_then(|at| rows.get(at));
            if let Some((_, row)) = landing_row {
                let landing = clip_rect(*row, clip.start + by, clip.length, x_of);
                painter.rect_filled(landing, 0.0, take_sel.background_or(take_sel.color().gamma_multiply(0.25)));
                painter.rect_stroke(landing, 0.0, Stroke::new(1.5, take_sel.color()), StrokeKind::Inside);
            }
        }
        if !down {
            state.gesture.end_take_move(|_| true);
            if by.abs() > 1e-6 || lanes_by != 0 {
                let takes: Vec<usize> = drag.pieces.iter().map(|(n, _)| *n).collect();
                let pieces: Vec<usize> = drag.pieces.iter().map(|(_, p)| *p).collect();
                let mut params = json!({ "track": lane.track.0, "takes": takes, "pieces": pieces, "by": by });
                if lanes_by != 0 {
                    params["lanesBy"] = json!(lanes_by);
                }
                actions.push(Action::new("take.movePieces", params));
                // Their numbers in their takes change with the move: the window picks them again
                // where the move's answer says they landed.
                state.clear_take_selection();
            }
        }
    }
}

/// The take pieces a Shift-click on `to` picks after `from` (each a track, a take's number and a
/// piece's place in it): those on the lanes from `from`'s to `to`'s that touch the time from the
/// earlier start of the two to the later end, as Shift picks clips. `from` is last, so the next
/// Shift-click goes on from it.
pub(super) fn pieces_between(
    timeline: &Timeline,
    from: (TrackId, usize, usize),
    to: (TrackId, usize, usize),
) -> Vec<(TrackId, usize, usize)> {
    let takes: Vec<_> = timeline.takes.iter().filter(|t| t.track == from.0).collect();
    let row = |number: usize| takes.iter().position(|t| t.number == number);
    let span = |(_, number, piece): (TrackId, usize, usize)| {
        let clip = takes.iter().find(|t| t.number == number)?.clips.get(piece)?;
        Some((clip.start, clip.start + clip.length))
    };
    let (Some(a), Some(b), Some(first), Some(second)) = (row(from.1), row(to.1), span(from), span(to)) else {
        return vec![to];
    };
    let (start, end) = (first.0.min(second.0), first.1.max(second.1));
    let mut picked: Vec<(TrackId, usize, usize)> = takes
        .get(a.min(b)..=a.max(b))
        .unwrap_or_default()
        .iter()
        .flat_map(|t| t.clips.iter().enumerate().map(move |(p, c)| (t.number, p, c)))
        .filter(|(_, _, c)| c.start < end - 1e-9 && c.start + c.length > start + 1e-9)
        .map(|(n, p, _)| (from.0, n, p))
        .filter(|key| *key != from)
        .collect();
    if !picked.contains(&to) && to != from {
        picked.push(to);
    }
    picked.push(from);
    picked
}

/// An area across take lanes (`rows`, one after another) from `left` to `right`: one box over
/// them all, the lines between them included, in `time-selection[kind="take"]`'s background with
/// its outer edges in its color, as a range across automation lanes is drawn (#1322).
fn paint_take_area(
    painter: &egui::Painter,
    rows: &[(usize, Rect)],
    left: f32,
    right: f32,
    look: &crate::kit::element::Look,
) {
    let (Some((_, first)), Some((_, last))) = (rows.first(), rows.last()) else { return };
    let area = Rect::from_x_y_ranges(egui::Rangef::new(left.min(right), left.max(right)), first.top()..=last.bottom());
    painter.rect_filled(area, 0.0, look.background_or(look.color().gamma_multiply(0.15)));
    painter.rect_stroke(area, 0.0, theme::hairline(look.color()), StrokeKind::Inside);
}

/// How far a take lane's header is set in from its track's.
const TAKE_HEADER_INDENT: f32 = 20.0;

/// Whether `clip`'s `edge` is a cut between parts of two takes, where the crossfade stands in for
/// its fade (#1078).
fn crossfades_at(timeline: &Timeline, clip: ClipId, edge: FadeEdge) -> bool {
    timeline.comp_cuts.iter().any(|c| match edge {
        FadeEdge::In => c.right == clip,
        FadeEdge::Out => c.left == clip,
    })
}

/// The crossfade at a cut between parts of two takes on a track (#1078), in place of the parts' own
/// fades there: its two curves over the span it plays in, half of it on each side of the cut, at
/// least wide enough to see. A square handle at each top end, shown with the pointer near, sets its
/// length: the end follows the pointer and the other end mirrors it. A double-click on one puts it
/// back to the length in Settings. A round handle where the curves cross, on one wide enough, bends
/// both of them: dragged up the crossfade stays louder through the cut, down it dips. A double-click
/// on it takes the bend away.
#[allow(clippy::too_many_arguments)]
pub(super) fn comp_crossfade(
    ui: &mut Ui,
    painter: &egui::Painter,
    row: Rect,
    cut: &crate::arrangement::timeline::CompCut,
    track_name: &str,
    state: &mut ArrangementViewState,
    x_of: &dyn Fn(f64) -> f32,
    actions: &mut Vec<Action>,
) {
    let x = x_of(cut.beat);
    let held = state.gesture.comp_fade().copied().filter(|(clip, _)| *clip == cut.left);
    let length = held.map_or(cut.length, |(_, length)| length);
    let half = ((length / 2.0) as f32 * state.beat_width).max(4.0);
    let view = painter.clip_rect();
    let bending = state.gesture.comp_curve().copied().filter(|(clip, ..)| *clip == cut.left);
    let dragging = held.is_some() || bending.is_some();
    if !dragging && (x + half + FADE_HANDLE < view.left() || x - half - FADE_HANDLE > view.right()) {
        return;
    }
    let span = Rect::from_x_y_ranges(x - half..=x + half, row.y_range());
    let ms = length * 60_000.0 / cut.bpm.max(1.0);
    let mut hover = 0.0f32;
    let mut handles = Vec::new();
    for (end, handle_x) in [("start", span.left() - FADE_HANDLE), ("end", span.right())] {
        let handle = Rect::from_min_size(Pos2::new(handle_x.round(), row.top()), Vec2::splat(FADE_HANDLE));
        let hit = handle.expand((FADE_HANDLE_HIT - FADE_HANDLE) / 2.0).intersect(view);
        if hit.width() <= 0.0 || hit.height() <= 0.0 {
            continue;
        }
        let id = Id::unique(("comp-crossfade", cut.left.0, end));
        let response = ui.interact(hit, id, Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("Crossfade {end} on {track_name}"))
        });
        let response =
            response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal).on_hover_text(format!("Crossfade {ms:.0} ms"));
        if response.double_clicked() {
            state.gesture.end_comp_fade(|(clip, _)| *clip == cut.left);
            actions.push(Action::new("take.setCrossfade", json!({ "clip": cut.left.0 })));
        } else {
            if response.drag_started() {
                state.gesture.begin(Gesture::CompFade((cut.left, cut.length)));
            }
            if response.dragged()
                && let Some(pointer) = ui.ctx().pointer_latest_pos()
                && let Some(held) = state.gesture.comp_fade_mut().filter(|(clip, _)| *clip == cut.left)
            {
                // From the cut out to the handle's inner side, so the handle stays under the pointer.
                let out = ((pointer.x - x).abs() - FADE_HANDLE / 2.0).max(0.0);
                let beats = f64::from(out / state.beat_width.max(1e-3)) * 2.0;
                held.1 = beats.clamp(1e-3, cut.room.max(1e-3));
            }
        }
        if response.drag_stopped()
            && let Some((clip, length)) = state.gesture.end_comp_fade(|(clip, _)| *clip == cut.left)
        {
            actions.push(Action::new("take.setCrossfade", json!({ "clip": clip.0, "length": length })));
        }
        let this = widgets::hover(ui, &response);
        hover = hover.max(this);
        handles.push((handle, this));
    }
    let shape = FadeShape::EqualPower;
    let curve = FadeCurve { shape, curve: bending.map_or(cut.curve, |(_, curve, _)| curve) };
    let center = curve_handle(span, FadeEdge::In, span.width(), curve);
    let mut bend_handle = None;
    let hit = Rect::from_center_size(center, Vec2::splat(FADE_HANDLE_HIT)).intersect(view);
    if held.is_none() && span.width() >= CURVE_HANDLE_MIN_FADE && hit.width() > 0.0 && hit.height() > 0.0 {
        let id = Id::unique(("comp-crossfade-curve", cut.left.0));
        let response = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
        response.widget_info(|| {
            let label = format!("Crossfade curve on {track_name}");
            let mut info = egui::WidgetInfo::labeled(egui::Role::Slider, true, label);
            info.value = Some(curve.curve);
            info
        });
        let mine = |d: &(ClipId, f64, f32)| d.0 == cut.left;
        if response.double_clicked() {
            state.gesture.end_comp_curve(|d| mine(d));
            actions.push(Action::new("take.setCrossfade", json!({ "clip": cut.left.0, "curve": 0.0 })));
        } else {
            if response.drag_started_by(egui::PointerButton::Primary) {
                // Where the button went down, not where the drag was recognised: the handle keeps
                // its place under the pointer.
                let pressed = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
                let grab = pressed.map_or(0.0, |p| p.y - center.y);
                state.gesture.begin(Gesture::CompCurve((cut.left, curve.curve, grab)));
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(pointer) = response.interact_pointer_pos()
                && let Some(drag) = state.gesture.comp_curve_mut().filter(|d| mine(d))
            {
                drag.1 = curve_at(span, shape, pointer.y - drag.2);
            }
            if response.drag_stopped_by(egui::PointerButton::Primary)
                && let Some((clip, bend, _)) = state.gesture.end_comp_curve(|d| mine(d))
            {
                let bend = (bend * 1000.0).round() / 1000.0;
                actions.push(Action::new("take.setCrossfade", json!({ "clip": clip.0, "curve": bend })));
            }
        }
        let this = widgets::hover(ui, &response);
        hover = hover.max(this);
        bend_handle = Some(this);
    }
    // A comp's crossfade between two pieces, `clip-fade[kind="crossfade"]`.
    let ink = crate::kit::element::CLIP_FADE.attribute("kind", "crossfade").look().color();
    let active = if dragging { 1.0 } else { hover };
    painter.rect_filled(span, 0.0, ink.gamma_multiply(0.08 + 0.10 * active));
    let line = Stroke::new(1.0, ink.gamma_multiply(0.85));
    painter.line(fade_line(span, FadeEdge::Out, span.left(), span.right(), curve), line);
    painter.line(fade_line(span, FadeEdge::In, span.left(), span.right(), curve), line);
    if held.is_some() {
        let label = Rect::from_center_size(span.center(), Vec2::new(64.0, 14.0));
        let font = theme::mono_font(theme::TEXT_TINY);
        widgets::text_in(painter, label, Align2::CENTER_CENTER, &format!("{ms:.0} ms"), font, ink);
    }
    let near = span.expand2(Vec2::new(24.0, 0.0));
    let pointer_near = ui.ctx().pointer_latest_pos().is_some_and(|p| near.contains(p) && view.contains(p));
    if pointer_near || dragging {
        for (handle, hover) in handles {
            paint_fade_handle(painter, handle, hover);
        }
        if let Some(hover) = bend_handle {
            let (rest, hot) = crate::kit::element::CLIP_FADE_HANDLE.attribute("kind", "curve").hover_ends(hover);
            let fill = motion::mix(rest.background(), hot.background(), hover);
            painter.circle(center, CURVE_HANDLE / 2.0, fill, theme::hairline(super::window_surface()));
        }
    }
}

/// A take lane's menu (#989): Recolor lane colors the whole take and its parts on the track;
/// Recolor only the piece of it the right-click was over (`piece`, from 0) and its parts; Add take,
/// Delete take and the Arrangement's grid.
#[allow(clippy::too_many_arguments)]
fn take_menu(
    ui: &mut Ui,
    track: TrackId,
    take: &crate::arrangement::timeline::TakeRow,
    piece: Option<usize>,
    params: &serde_json::Value,
    state: &mut ArrangementViewState,
    actions: &mut Vec<Action>,
) {
    use crate::kit::menu;
    menu::submenu(ui, "Recolor lane", false, |ui| {
        if let Some(picked) = crate::interaction::color_picker::swatch_row(ui, Some(take.color)) {
            let hex = crate::interaction::color_picker::hex(picked.color);
            actions.push(Action::new("take.setColor", json!({ "track": track.0, "take": take.number, "color": hex })));
            picked.close_menu(ui);
        }
    });
    menu::Entry::new("Recolor").enabled(piece.is_some()).submenu(ui, |ui| {
        let current = piece.and_then(|p| take.clips.get(p)).map(|c| c.color);
        if let (Some(picked), Some(piece)) = (crate::interaction::color_picker::swatch_row(ui, current), piece) {
            let hex = crate::interaction::color_picker::hex(picked.color);
            let params = json!({ "track": track.0, "take": take.number, "color": hex, "piece": piece });
            actions.push(Action::new("take.setColor", params));
            picked.close_menu(ui);
        }
    });
    menu::separator(ui);
    if menu::entry(ui, "Add take", None, true).clicked() {
        actions.push(Action::new("take.add", json!({ "track": track.0 })));
        ui.close();
    }
    if menu::entry(ui, "Delete take", None, true).clicked() {
        actions.push(Action::new("take.delete", json!({ "track": params["track"], "take": params["take"] })));
        ui.close();
    }
    menu::separator(ui);
    super::lane_menu::grid_section(ui, state);
}

/// Draws a take recording into the arrangement on its track's row (#909): from where its pass
/// began to the playhead, its notes or its waveform as they come in, edged in the record color.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_live_take(
    painter: &egui::Painter,
    row: Rect,
    lane: &Lane,
    take: &suhina_session::LiveTake,
    x_of: &dyn Fn(f64) -> f32,
    beat_width: f32,
    timeline: &Timeline,
    look: &super::state::ClipLook,
) {
    let length = (take.end - take.start).max(0.0);
    let rect = clip_rect(row, take.start, length, x_of);
    let clip = ClipBox {
        id: ClipId::NONE,
        index: 0,
        start: take.start,
        length,
        name: "Recording".into(),
        enabled: true,
        audio: take.audio,
        fade_in: 0.0,
        fade_out: 0.0,
        fade_in_curve: FadeCurve::default(),
        fade_out_curve: FadeCurve::default(),
        audio_view: None,
        notes: take
            .notes
            .iter()
            .map(|&(start, length, key)| crate::arrangement::timeline::NoteMark { start, length, key })
            .collect(),
        seams: Vec::new(),
        loop_range: None,
        offset: 0.0,
        row: 0,
        rows: 1,
        earliest_start: take.start,
        latest_end: None,
        color: lane.color,
        stack_key: (0, take.start.to_bits(), 0),
        // It holds takes from its first pass on: the corner mark says so (#1078).
        take: Some(0),
        ara: None,
        ara_spec: None,
        linked: false,
        material: 0,
    };
    let ends = clip_ends(take.start, length, x_of);
    paint_clip(painter, rect, ends, lane, &clip, Shown::of(&clip), take.start, x_of, beat_width, timeline, false, look);
    // An audio take's waveform so far: a line per peak, about the middle of the clip.
    if take.audio && !take.peaks.is_empty() && take.peaks_end > take.start {
        let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 14.0), rect.max);
        let step = (take.peaks_end - take.start) / take.peaks.len() as f64;
        let ink =
            crate::kit::element::CLIP_WAVEFORM.look().own_color_or(crate::kit::element::name_ink()).gamma_multiply(0.8);
        let mut last = f32::NEG_INFINITY;
        for (i, peak) in take.peaks.iter().enumerate() {
            let x = x_of(take.start + i as f64 * step).round() + 0.5;
            // One line per pixel at most: the loudest is what shows.
            if x <= last || x < painter.clip_rect().left() || x > painter.clip_rect().right() {
                continue;
            }
            last = x;
            let half = body.height() / 2.0 * peak.clamp(0.0, 1.0);
            painter.vline(
                x,
                egui::Rangef::new(body.center().y - half, body.center().y + half.max(0.5)),
                Stroke::new(1.0, ink),
            );
        }
    }
    let edge = crate::kit::element::CLIP.attr(crate::kit::element::Recording, true).look().border();
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, edge), StrokeKind::Inside);
}
